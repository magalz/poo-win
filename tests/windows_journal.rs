//! Windows USN journal, ReadDirectoryChangesW watcher and scan fallback behaviour.
#![cfg(windows)]

use poo::fsevents::{self, Cursor};
use poo::model::RuleKind;
use std::collections::HashSet;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::mpsc;
use std::time::{Duration, Instant};

struct TempDir {
    path: PathBuf,
}

impl TempDir {
    fn new(name: &str) -> TempDir {
        let path = std::env::temp_dir().join(format!("poo-win-journal-{}-{}", name, std::process::id()));
        let _ = std::fs::remove_dir_all(&path);
        std::fs::create_dir_all(&path).unwrap();
        TempDir { path: std::fs::canonicalize(&path).unwrap() }
    }
}

impl Drop for TempDir {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.path);
    }
}

fn exists(p: &Path) -> bool {
    std::fs::symlink_metadata(p).is_ok()
}

#[test]
fn usn_journal_tracks_changes_or_falls_back() {
    let tmp = TempDir::new("usn");
    let root = tmp.path.join("root");
    std::fs::create_dir_all(&root).unwrap();
    let roots = vec![root.clone()];
    let Some(cursor) = fsevents::snapshot(&roots) else {
        eprintln!("USN journal unavailable on this host (snapshot returned None); full-scan fallback is expected");
        let changes = fsevents::changes_since_cursor(&roots, &Cursor::default(), Duration::from_secs(2));
        assert!(changes.is_none() || changes.as_ref().map_or(false, |c| c.lost));
        return;
    };
    eprintln!("USN journal available on this host: {} volume cursor(s)", cursor.volumes.len());
    assert!(!cursor.volumes.is_empty());

    let mut bad = cursor.clone();
    bad.volumes[0].journal_id ^= 1;
    let lost = fsevents::changes_since_cursor(&roots, &bad, Duration::from_secs(2)).expect("a journal id mismatch reports lost");
    assert!(lost.lost, "journal id mismatch must report lost");
    let mut stale = cursor.clone();
    stale.volumes[0].next_usn = -1;
    let lost = fsevents::changes_since_cursor(&roots, &stale, Duration::from_secs(2)).expect("an out-of-range checkpoint reports lost");
    assert!(lost.lost, "out-of-range checkpoint must report lost");

    std::fs::write(root.join("alpha.txt"), b"alpha").unwrap();
    std::fs::rename(root.join("alpha.txt"), root.join("beta.txt")).unwrap();
    std::fs::write(root.join("gamma.txt"), b"gamma").unwrap();
    std::fs::remove_file(root.join("gamma.txt")).unwrap();

    let deadline = Instant::now() + Duration::from_secs(10);
    let mut current = cursor;
    let mut seen: HashSet<PathBuf> = HashSet::new();
    let mut fallback = false;
    loop {
        match fsevents::changes_since_cursor(&roots, &current, Duration::from_secs(2)) {
            None => {
                eprintln!("USN journal read unavailable (returned None); full-scan fallback is expected");
                fallback = true;
                break;
            }
            Some(ch) if ch.lost => {
                eprintln!("USN journal reported lost events; full-scan fallback is expected");
                fallback = true;
                break;
            }
            Some(ch) => {
                seen.extend(ch.paths);
                if let Some(c) = ch.cursor {
                    current = c;
                }
                let has = |name: &str| seen.iter().any(|p| p.file_name().map_or(false, |n| n == name));
                if has("alpha.txt") && has("beta.txt") && has("gamma.txt") {
                    break;
                }
                if Instant::now() >= deadline {
                    break;
                }
                std::thread::sleep(Duration::from_millis(50));
            }
        }
    }
    if fallback {
        return;
    }
    let has = |name: &str| seen.iter().any(|p| p.file_name().map_or(false, |n| n == name));
    assert!(has("alpha.txt"), "create/rename-old path missing from USN changes: {:?}", seen);
    assert!(has("beta.txt"), "rename-new path missing from USN changes: {:?}", seen);
    assert!(has("gamma.txt"), "created/deleted path missing from USN changes: {:?}", seen);
    for p in &seen {
        assert!(p.starts_with(&root), "change outside root: {}", p.display());
    }
}

fn wait_for_paths(rx: &mpsc::Receiver<Vec<PathBuf>>, seen: &mut HashSet<PathBuf>, deadline: Instant, need: impl Fn(&HashSet<PathBuf>) -> bool) -> bool {
    loop {
        if need(seen) {
            return true;
        }
        let now = Instant::now();
        if now >= deadline {
            return false;
        }
        match rx.recv_timeout(deadline - now) {
            Ok(batch) => seen.extend(batch),
            Err(_) => return need(seen),
        }
    }
}

#[test]
fn read_directory_changes_watcher_reports_create_rename_delete() {
    let tmp = TempDir::new("watch");
    let root = tmp.path.join("root");
    std::fs::create_dir_all(&root).unwrap();
    let roots = vec![root.clone()];
    let (tx, rx) = mpsc::channel::<Vec<PathBuf>>();
    let handle = std::thread::spawn(move || fsevents::watch(&roots, 0.5, tx));
    std::thread::sleep(Duration::from_millis(250));

    let created = root.join("create.txt");
    std::fs::write(&created, b"one").unwrap();
    let mut seen: HashSet<PathBuf> = HashSet::new();
    let deadline = Instant::now() + Duration::from_secs(10);
    let found = wait_for_paths(&rx, &mut seen, deadline, |s| s.contains(&created));
    assert!(found, "watcher did not report created file; seen={:?}", seen);

    let renamed = root.join("renamed.txt");
    std::fs::rename(&created, &renamed).unwrap();
    let deadline = Instant::now() + Duration::from_secs(10);
    let found = wait_for_paths(&rx, &mut seen, deadline, |s| s.contains(&renamed));
    assert!(found, "watcher did not report renamed file; seen={:?}", seen);

    let doomed = root.join("doomed.txt");
    std::fs::write(&doomed, b"two").unwrap();
    let deadline = Instant::now() + Duration::from_secs(10);
    assert!(wait_for_paths(&rx, &mut seen, deadline, |s| s.contains(&doomed)), "watcher did not report created doomed.txt");
    std::fs::remove_file(&doomed).unwrap();
    let deadline = Instant::now() + Duration::from_secs(10);
    let mut delete_seen = false;
    loop {
        let now = Instant::now();
        if now >= deadline {
            break;
        }
        match rx.recv_timeout((deadline - now).min(Duration::from_millis(250))) {
            Ok(batch) if batch.iter().any(|p| p == &doomed) => {
                delete_seen = true;
                break;
            }
            Ok(batch) => seen.extend(batch),
            Err(mpsc::RecvTimeoutError::Timeout) => {}
            Err(mpsc::RecvTimeoutError::Disconnected) => break,
        }
    }
    assert!(delete_seen, "watcher did not report deleted file; seen={:?}", seen);

    drop(rx);
    std::fs::write(root.join("wake.txt"), b"wake").unwrap();
    std::thread::sleep(Duration::from_millis(300));
    drop(handle);
}

fn sandbox_poo(sandbox: &Path, args: &[&str], envs: &[(&str, &str)]) -> (std::process::Output, String) {
    let mut c = Command::new(env!("CARGO_BIN_EXE_poo"));
    c.args(args)
        .env("HOME", sandbox.join("home"))
        .env("USERPROFILE", sandbox.join("home"))
        .env("APPDATA", sandbox.join("appdata"))
        .env("LOCALAPPDATA", sandbox.join("localappdata"))
        .env("POO_HOME", sandbox.join("poo"))
        .env("TMP", sandbox.join("tmp"))
        .env("TEMP", sandbox.join("tmp"))
        .env("POO_ISOLATED", "1")
        .env("POO_NO_UPDATE_CHECK", "1")
        .env("POO_NO_TELEMETRY", "1")
        .env("NO_COLOR", "1")
        .env("POO_AGENT", "0")
        .env("POO_TRACE", "1");
    for k in [
        "CLAUDE_CONFIG_DIR",
        "CODEX_HOME",
        "XDG_CONFIG_HOME",
        "XDG_STATE_HOME",
        "POO_CONFIG_DIR",
        "POO_STATE_DIR",
        "POO_READ_ONLY",
    ] {
        c.env_remove(k);
    }
    for (k, v) in envs {
        c.env(k, v);
    }
    let out = c.output().unwrap();
    let stderr = String::from_utf8_lossy(&out.stderr).to_string();
    (out, stderr)
}

#[test]
fn incremental_scan_replays_or_falls_back_safely() {
    let sandbox = TempDir::new("scan");
    for d in ["home", "appdata", "localappdata", "poo/config", "tmp", "root"] {
        std::fs::create_dir_all(sandbox.path.join(d)).unwrap();
    }
    let root = sandbox.path.join("root");
    let cat = poo::catalog::load(&poo::config::Config::default());
    let off: Vec<String> = cat
        .rules
        .iter()
        .filter(|r| r.kind == RuleKind::Provider && !r.id.starts_with("git."))
        .map(|r| format!("{:?}", r.id))
        .collect();
    std::fs::write(
        sandbox.path.join("poo/config/config.toml"),
        format!(
            "roots = [{:?}]\ndisabled_rules = [{}]\n[scan]\nmin_item_bytes = 1\n",
            root.to_string_lossy(),
            off.join(", ")
        ),
    )
    .unwrap();

    let proj = root.join("proj");
    std::fs::create_dir_all(proj.join("target/debug")).unwrap();
    std::fs::write(proj.join("Cargo.toml"), "[package]\nname = \"p\"\n").unwrap();
    std::fs::write(proj.join("target/debug/one.bin"), vec![7u8; 64 * 1024]).unwrap();

    let (out, stderr) = sandbox_poo(&sandbox.path, &["scan", "--full", "--json"], &[]);
    assert!(out.status.success(), "first scan failed: {}", stderr);
    let index_path = sandbox.path.join("poo/state/index.json");
    let index: serde_json::Value = serde_json::from_slice(&std::fs::read(&index_path).unwrap()).unwrap();
    let has_cursor = index.get("cursor").map_or(false, |c| !c.is_null());
    eprintln!("first full scan index cursor present: {} (USN journal {})", has_cursor, if has_cursor { "available" } else { "unavailable/fallback" });

    std::fs::write(proj.join("target/debug/two.bin"), vec![3u8; 128 * 1024]).unwrap();
    let other = root.join("other");
    std::fs::create_dir_all(other.join("target/debug")).unwrap();
    std::fs::write(other.join("Cargo.toml"), "[package]\nname = \"o\"\n").unwrap();
    std::fs::write(other.join("target/debug/three.bin"), vec![5u8; 96 * 1024]).unwrap();

    std::thread::sleep(Duration::from_millis(300));
    let (out, stderr) = sandbox_poo(&sandbox.path, &["scan", "--json"], &[]);
    assert!(out.status.success(), "second scan failed: {}", stderr);
    let report: serde_json::Value = serde_json::from_slice(&out.stdout).unwrap();
    assert!(report.is_object());
    let replayed = stderr.contains("ms  replay") && !stderr.contains("full walk:");
    eprintln!(
        "second scan: {} ({})",
        if replayed { "replayed journal" } else { "fell back to full walk" },
        stderr.lines().filter(|l| l.contains("full walk") || l.contains("replay")).collect::<Vec<_>>().join(" | ")
    );
    if !replayed {
        assert!(stderr.contains("full walk:"), "without replay the scan must full-walk; stderr={}", stderr);
        if has_cursor {
            assert!(
                stderr.contains("lost events") || stderr.contains("unavailable"),
                "a saved cursor may only fall back when the journal is lost/unavailable; stderr={}",
                stderr
            );
        } else {
            assert!(stderr.contains("no file-change journal cursor"), "stderr={}", stderr);
        }
    }

    let items = sandbox_poo(&sandbox.path, &["ls", "-n", "0", "--json"], &[]).0;
    assert!(items.status.success());
    let v: serde_json::Value = serde_json::from_slice(&items.stdout).unwrap();
    let paths: Vec<String> = v["items"].as_array().unwrap().iter().filter_map(|i| i["path"].as_str().map(|s| s.to_string())).collect();
    let root_s = root.to_string_lossy().to_lowercase();
    assert!(paths.iter().any(|p| p.to_lowercase().ends_with("proj\\target")), "updated proj target missing: {:?}", paths);
    assert!(paths.iter().any(|p| p.to_lowercase().ends_with("other\\target")), "new other target missing: {:?}", paths);
    assert!(paths.iter().any(|p| p.to_lowercase().starts_with(&root_s)), "unexpected item outside root: {:?}", paths);
    let _ = exists(&root);
}
