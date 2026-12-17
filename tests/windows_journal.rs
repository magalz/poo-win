//! Windows USN journal, ReadDirectoryChangesW watcher and scan fallback behaviour.
#![cfg(windows)]

use poo::fsevents::{self, Cursor};
use poo::model::RuleKind;
use std::collections::HashSet;
use std::ffi::OsString;
use std::io::{BufRead, BufReader};
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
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
    let watcher = fsevents::Watch::start(&roots, 0.5, tx);
    assert_eq!(watcher.opened().len(), 1, "failed roots: {:?}", watcher.failed());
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
    let stop_started = Instant::now();
    watcher.stop();
    assert!(stop_started.elapsed() < Duration::from_secs(3), "watcher did not stop after receiver dropped");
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
        "POO_CANCEL_FILE",
        "POO_CLEAN_ONLY_UNDER",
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

fn plain(p: &Path) -> String {
    let s = p.to_string_lossy();
    if let Some(rest) = s.strip_prefix(r"\\?\UNC\") {
        format!(r"\\{}", rest)
    } else if let Some(rest) = s.strip_prefix(r"\\?\") {
        rest.to_string()
    } else {
        s.into_owned()
    }
}

#[test]
fn windows_path_forms_and_keys_mix_verbatim_and_plain() {
    let verbatim = PathBuf::from(r"\\?\C:\Users\Dev\proj");
    let plain_path = PathBuf::from(r"C:\Users\Dev\proj");
    assert!(poo::scan::path_forms(&verbatim).iter().any(|p| p == &plain_path));
    assert!(poo::scan::path_forms(&plain_path).iter().any(|p| p == &verbatim));
    assert_eq!(poo::scan::path_key(Path::new(r"\\?\C:\Users\Dev\")), poo::scan::path_key(Path::new(r"c:/users/dev/")));
    assert_eq!(poo::scan::path_key(Path::new(r"\\?\UNC\server\share\Dir\")), poo::scan::path_key(Path::new(r"\\SERVER\share\dir")));
    let known: HashSet<PathBuf> = [verbatim.clone()].into_iter().collect();
    assert_eq!(poo::scan::nearest_known(Path::new(r"c:\users\dev\PROJ\target\debug\x"), &known), Some(verbatim.clone()));
    let known_plain: HashSet<PathBuf> = [plain_path.clone()].into_iter().collect();
    assert_eq!(poo::scan::nearest_known(Path::new(r"\\?\C:\Users\Dev\proj\target"), &known_plain), Some(plain_path.clone()));
    assert!(poo::scan::path_under(Path::new(r"c:\users\dev\proj\target\debug"), Path::new(r"\\?\C:\Users\Dev\proj")));
    assert!(poo::scan::path_under(Path::new(r"\\?\C:\Users\Dev\proj\target"), Path::new(r"C:\Users\Dev\proj")));
    let state = Path::new(r"C:\Users\Dev\AppData\Local\poo\state");
    assert!(poo::scan::path_under(Path::new(r"\\?\C:\Users\Dev\AppData\Local\poo\state\index.json"), state));
    assert!(!poo::scan::path_under(Path::new(r"C:\Users\Dev\AppData\Local\poo\stateful\index.json"), state));
}

#[test]
fn watcher_reports_failed_roots_and_stops_cleanly() {
    let tmp = TempDir::new("watch-partial");
    let root = tmp.path.join("root");
    std::fs::create_dir_all(&root).unwrap();
    let missing = tmp.path.join("missing");
    let (tx, rx) = mpsc::channel::<Vec<PathBuf>>();
    let watcher = fsevents::Watch::start(&[root.clone(), missing.clone()], 0.5, tx);
    assert_eq!(watcher.opened().len(), 1, "opened={:?} failed={:?}", watcher.opened(), watcher.failed());
    assert!(watcher.opened().iter().any(|p| p == &root));
    assert!(watcher.failed().iter().any(|p| p == &missing));
    drop(rx);
    let started = Instant::now();
    watcher.stop();
    assert!(started.elapsed() < Duration::from_secs(3), "watcher stop hung: {:?}", started.elapsed());

    let (tx, _rx) = mpsc::channel::<Vec<PathBuf>>();
    let watcher = fsevents::Watch::start(&[missing.clone()], 0.5, tx);
    assert!(watcher.opened().is_empty());
    assert!(watcher.failed().iter().any(|p| p == &missing));
    let started = Instant::now();
    watcher.stop();
    assert!(started.elapsed() < Duration::from_secs(1));
    assert!(!fsevents::watch(&[missing], 0.5, mpsc::channel::<Vec<PathBuf>>().0));
}

struct EnvGuard {
    saved: Vec<(&'static str, Option<OsString>)>,
}

impl EnvGuard {
    fn set(vars: &[(&'static str, String)]) -> EnvGuard {
        let mut saved = Vec::with_capacity(vars.len());
        for (k, v) in vars {
            saved.push((*k, std::env::var_os(k)));
            std::env::set_var(k, v);
        }
        EnvGuard { saved }
    }
}

impl Drop for EnvGuard {
    fn drop(&mut self) {
        for (k, v) in self.saved.drain(..) {
            match v {
                Some(v) => std::env::set_var(k, v),
                None => std::env::remove_var(k),
            }
        }
    }
}

static ENV_LOCK: std::sync::Mutex<()> = std::sync::Mutex::new(());

#[test]
fn incremental_scan_discovers_new_artifact_folder_from_journal_change() {
    let _lock = ENV_LOCK.lock().unwrap_or_else(|e| e.into_inner());
    let sandbox = TempDir::new("inject");
    for d in ["home", "appdata", "localappdata", "poo/config", "tmp", "root"] {
        std::fs::create_dir_all(sandbox.path.join(d)).unwrap();
    }
    let root = std::fs::canonicalize(sandbox.path.join("root")).unwrap();
    let _env = EnvGuard::set(&[
        ("HOME", plain(&sandbox.path.join("home"))),
        ("USERPROFILE", plain(&sandbox.path.join("home"))),
        ("APPDATA", plain(&sandbox.path.join("appdata"))),
        ("LOCALAPPDATA", plain(&sandbox.path.join("localappdata"))),
        ("POO_HOME", plain(&sandbox.path.join("poo"))),
        ("POO_CONFIG_DIR", plain(&sandbox.path.join("poo/config"))),
        ("POO_STATE_DIR", plain(&sandbox.path.join("poo/state"))),
        ("TMPDIR", plain(&sandbox.path.join("tmp"))),
        ("POO_ISOLATED", "1".into()),
    ]);
    let base = poo::config::Config::default();
    let base_cat = poo::catalog::load(&base);
    let off: Vec<String> = base_cat
        .rules
        .iter()
        .filter(|r| r.kind == RuleKind::Provider && !r.id.starts_with("git."))
        .map(|r| format!("{:?}", r.id))
        .collect();
    let mut cfg = poo::config::Config::default();
    cfg.roots = vec![root.to_string_lossy().into_owned()];
    cfg.disabled_rules = off;
    cfg.scan.min_item_bytes = 1;
    let cat = poo::catalog::load(&cfg);

    let proj = root.join("proj");
    std::fs::create_dir_all(&proj).unwrap();
    std::fs::write(proj.join("Cargo.toml"), "[package]\nname = \"proj\"\n").unwrap();
    let plain_root = PathBuf::from(plain(&root));
    let proj2 = plain_root.join("proj2");
    std::fs::create_dir_all(&proj2).unwrap();
    std::fs::write(proj2.join("Cargo.toml"), "[package]\nname = \"proj2\"\n").unwrap();

    let full = poo::scan::scan(&cfg, &cat, &poo::scan::ScanOptions { full: true, ..Default::default() });
    assert!(
        !full.items.iter().any(|i| i.path.to_lowercase().ends_with("proj\\target") || i.path.to_lowercase().ends_with("proj2\\target")),
        "full scan must start without target items: {:?}",
        full.items.iter().map(|i| &i.path).collect::<Vec<_>>()
    );

    std::fs::create_dir_all(proj.join("target/debug")).unwrap();
    std::fs::write(proj.join("target/debug/a.bin"), vec![7u8; 64 * 1024]).unwrap();
    std::fs::create_dir_all(proj2.join("target/debug")).unwrap();
    std::fs::write(proj2.join("target/debug/b.bin"), vec![5u8; 64 * 1024]).unwrap();

    let changes = poo::fsevents::Changes {
        paths: vec![proj.join("target"), proj2.join("target")],
        rescan_dirs: vec![],
        lost: false,
        cursor: None,
    };
    let inc = poo::scan::scan_incremental_with_changes(&cfg, &cat, &poo::scan::ScanOptions::default(), changes)
        .expect("injected journal changes should take the incremental path");
    let paths: Vec<&str> = inc.items.iter().map(|i| i.path.as_str()).collect();
    assert!(
        inc.items.iter().any(|i| i.rule == "rust.target" && i.path.to_lowercase().ends_with("proj\\target")),
        "new artifact folder under a verbatim project root was missed: {:?}",
        paths
    );
    assert!(
        inc.items.iter().any(|i| i.rule == "rust.target" && i.path.to_lowercase().ends_with("proj2\\target")),
        "new artifact folder under a plain project path was missed: {:?}",
        paths
    );
    assert!(inc.items.iter().filter(|i| i.rule == "rust.target").all(|i| i.bytes > 0));
}

fn spawn_watch(sandbox: &Path) -> (Child, mpsc::Receiver<String>, mpsc::Receiver<String>, std::thread::JoinHandle<()>, std::thread::JoinHandle<()>) {
    let home = plain(&sandbox.join("home"));
    let mut c = Command::new(env!("CARGO_BIN_EXE_poo"));
    c.args(["watch", "--json", "--debounce", "0.2", "--every", "30"])
        .env("HOME", &home)
        .env("USERPROFILE", &home)
        .env("APPDATA", plain(&sandbox.join("appdata")))
        .env("LOCALAPPDATA", plain(&sandbox.join("localappdata")))
        .env("POO_HOME", plain(&sandbox.join("poo")))
        .env("POO_CONFIG_DIR", plain(&sandbox.join("poo/config")))
        .env("POO_STATE_DIR", plain(&sandbox.join("poo/state")))
        .env("TMP", plain(&sandbox.join("tmp")))
        .env("TEMP", plain(&sandbox.join("tmp")))
        .env("TMPDIR", plain(&sandbox.join("tmp")))
        .env("POO_ISOLATED", "1")
        .env("POO_NO_UPDATE_CHECK", "1")
        .env("POO_NO_TELEMETRY", "1")
        .env("NO_COLOR", "1")
        .env("POO_AGENT", "0")
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped());
    for k in ["CLAUDE_CONFIG_DIR", "CODEX_HOME", "XDG_CONFIG_HOME", "XDG_STATE_HOME", "POO_READ_ONLY"] {
        c.env_remove(k);
    }
    let mut child = c.spawn().unwrap();
    let stdout = child.stdout.take().unwrap();
    let stderr = child.stderr.take().unwrap();
    let (tx, rx) = mpsc::channel();
    let out_thread = std::thread::spawn(move || {
        for line in BufReader::new(stdout).lines().map_while(Result::ok) {
            let _ = tx.send(line);
        }
    });
    let (etx, erx) = mpsc::channel();
    let err_thread = std::thread::spawn(move || {
        for line in BufReader::new(stderr).lines().map_while(Result::ok) {
            let _ = etx.send(line);
        }
    });
    (child, rx, erx, out_thread, err_thread)
}

#[test]
fn watch_under_home_reports_changes_and_reports_for_default_dev_root() {
    let sandbox = TempDir::new("watch-home");
    for d in ["home/dev/proj/target/debug", "appdata", "localappdata", "poo/config", "tmp"] {
        std::fs::create_dir_all(sandbox.path.join(d)).unwrap();
    }
    let proj = sandbox.path.join("home/dev/proj");
    std::fs::write(proj.join("Cargo.toml"), "[package]\nname = \"proj\"\n").unwrap();
    std::fs::write(proj.join("target/debug/a.bin"), vec![1u8; 2_000_000]).unwrap();

    let (mut child, rx, erx, out_thread, err_thread) = spawn_watch(&sandbox.path);
    let deadline = Instant::now() + Duration::from_secs(30);
    let mut ready = false;
    let mut reports = 0usize;
    let mut first_total: Option<u64> = None;
    let mut changed_seen = false;
    let mut written = false;
    let mut success = false;
    let mut warnings: Vec<String> = Vec::new();
    while Instant::now() < deadline {
        if ready && reports >= 1 && !written {
            std::fs::write(proj.join("target/debug/b.bin"), vec![2u8; 2_000_000]).unwrap();
            written = true;
        }
        let wait = deadline.saturating_duration_since(Instant::now()).min(Duration::from_millis(250));
        match rx.recv_timeout(wait) {
            Ok(line) => {
                let v: serde_json::Value = match serde_json::from_str(&line) {
                    Ok(v) => v,
                    Err(_) => continue,
                };
                match v["event"].as_str() {
                    Some("ready") => {
                        ready = true;
                        let watching: Vec<String> = v["watching"].as_array().map(|a| a.iter().filter_map(|x| x.as_str().map(String::from)).collect()).unwrap_or_default();
                        assert!(!watching.is_empty(), "watch ready with no watched folders: {}", line);
                    }
                    Some("report") => {
                        reports += 1;
                        if reports == 1 {
                            first_total = v["total_bytes"].as_u64();
                        } else if written && changed_seen {
                            let total = v["total_bytes"].as_u64().unwrap_or(0);
                            if first_total.map_or(true, |f| total > f) {
                                success = true;
                                break;
                            }
                        }
                    }
                    Some("changed") => {
                        if written {
                            changed_seen = true;
                        }
                    }
                    Some("warn") | Some("error") => {
                        warnings.push(line.clone());
                    }
                    _ => {}
                }
            }
            Err(mpsc::RecvTimeoutError::Timeout) => {}
            Err(mpsc::RecvTimeoutError::Disconnected) => break,
        }
    }
    let _ = child.kill();
    let _ = child.wait();
    let mut stderr = String::new();
    while let Ok(l) = erx.recv_timeout(Duration::from_millis(500)) {
        stderr.push_str(&l);
        stderr.push('\n');
    }
    let _ = out_thread.join();
    let _ = err_thread.join();
    if !success {
        let mut tail = String::new();
        while let Ok(l) = rx.recv_timeout(Duration::from_millis(100)) {
            tail.push_str(&l);
            tail.push('\n');
        }
        panic!(
            "watch under home did not report change/report after write (ready={}, reports={}, changed={}, written={}); warnings={:?}; stdout_tail={}; stderr={}",
            ready, reports, changed_seen, written, warnings, tail, stderr
        );
    }
}
