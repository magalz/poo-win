#![cfg(windows)]

use poo::catalog::{self, Catalog};
use poo::config::Config;
use poo::model::{Cost, RuleKind, Tier};
use poo::providers::{app_leftovers, git, installed_bundle_ids, leftover_matches_installed, tokens_from_app_info};
use std::collections::HashSet;
use std::ffi::OsString;
use std::fs;
use std::os::windows::fs::MetadataExt;
use std::os::windows::process::CommandExt;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::{Mutex, MutexGuard};
use windows_sys::Win32::Storage::FileSystem::{FILE_ATTRIBUTE_READONLY, FILE_ATTRIBUTE_REPARSE_POINT};

static ENV_LOCK: Mutex<()> = Mutex::new(());

fn env_lock() -> MutexGuard<'static, ()> {
    ENV_LOCK.lock().unwrap_or_else(|e| e.into_inner())
}

struct TestEnv {
    base: PathBuf,
    previous: Vec<(&'static str, Option<OsString>)>,
}

impl TestEnv {
    fn new(name: &str) -> Self {
        let base = std::env::temp_dir().join(format!("poo-windows-providers-{}-{}", name, std::process::id()));
        force_remove(&base);
        fs::create_dir_all(base.join("config/mods")).unwrap();
        fs::create_dir_all(base.join("state")).unwrap();
        let vars = ["POO_HOME", "POO_CONFIG_DIR", "POO_STATE_DIR", "POO_CORE_DIR", "POO_CANCEL_FILE", "POO_CLEAN_ONLY_UNDER"];
        let previous = vars.iter().map(|name| (*name, std::env::var_os(name))).collect();
        std::env::set_var("POO_HOME", &base);
        std::env::set_var("POO_CONFIG_DIR", base.join("config"));
        std::env::set_var("POO_STATE_DIR", base.join("state"));
        std::env::remove_var("POO_CORE_DIR");
        std::env::remove_var("POO_CANCEL_FILE");
        std::env::remove_var("POO_CLEAN_ONLY_UNDER");
        Self { base, previous }
    }
}

impl Drop for TestEnv {
    fn drop(&mut self) {
        for (name, value) in &self.previous {
            match value {
                Some(value) => std::env::set_var(name, value),
                None => std::env::remove_var(name),
            }
        }
        force_remove(&self.base);
    }
}

/// Removes a test sandbox without following reparse points. Temp cleanup only.
fn force_remove(path: &Path) {
    let Ok(md) = fs::symlink_metadata(path) else { return };
    let attrs = md.file_attributes();
    if attrs & FILE_ATTRIBUTE_REPARSE_POINT != 0 {
        if fs::remove_file(path).is_err() {
            let _ = fs::remove_dir(path);
        }
        return;
    }
    if md.is_dir() {
        if let Ok(rd) = fs::read_dir(path) {
            for entry in rd.flatten() {
                force_remove(&entry.path());
            }
        }
        if attrs & FILE_ATTRIBUTE_READONLY != 0 {
            if let Ok(md) = fs::metadata(path) {
                let mut perms = md.permissions();
                perms.set_readonly(false);
                let _ = fs::set_permissions(path, perms);
            }
        }
        let _ = fs::remove_dir(path);
    } else {
        if attrs & FILE_ATTRIBUTE_READONLY != 0 {
            if let Ok(md) = fs::metadata(path) {
                let mut perms = md.permissions();
                perms.set_readonly(false);
                let _ = fs::set_permissions(path, perms);
            }
        }
        let _ = fs::remove_file(path);
    }
}

struct TempDir(PathBuf);

impl TempDir {
    fn new(name: &str) -> Self {
        let p = std::env::temp_dir().join(format!("poo-windows-providers-sandbox-{}-{}", name, std::process::id()));
        force_remove(&p);
        fs::create_dir_all(&p).unwrap();
        Self(p)
    }
}

impl Drop for TempDir {
    fn drop(&mut self) {
        force_remove(&self.0);
    }
}

fn load_clean() -> Catalog {
    let _lock = env_lock();
    let _env = TestEnv::new("catalog");
    catalog::load(&Config::default())
}

fn make_junction(link: &Path, target: &Path) -> bool {
    let line = format!("mklink /J \"{}\" \"{}\"", link.display(), target.display());
    Command::new("cmd")
        .arg("/C")
        .raw_arg(line)
        .output()
        .map(|o| o.status.success())
        .unwrap_or(false)
}

#[test]
fn installed_tokens_match_app_names_words_publishers_and_install_folders() {
    let firefox = tokens_from_app_info("Mozilla Firefox", "Mozilla", r"C:\Program Files\Mozilla Firefox");
    for expected in ["mozilla", "firefox", "mozilla firefox"] {
        assert!(firefox.contains(&expected.to_string()), "missing {expected}: {firefox:?}");
    }
    assert!(leftover_matches_installed("Mozilla Firefox", &firefox));
    assert!(leftover_matches_installed("Firefox", &firefox));
    assert!(leftover_matches_installed("MOZILLA", &firefox));
    assert!(leftover_matches_installed("mozillafirefox", &firefox));
    assert!(!leftover_matches_installed("ZetaApp", &firefox));

    let chrome = tokens_from_app_info("Google Chrome", "Google LLC", r"C:\Program Files\Google\Chrome\Application");
    for expected in ["google", "chrome", "google chrome"] {
        assert!(chrome.contains(&expected.to_string()), "missing {expected}: {chrome:?}");
    }
    assert!(leftover_matches_installed("Google", &chrome));
    assert!(leftover_matches_installed("Chrome", &chrome));
    assert!(leftover_matches_installed("Google Chrome", &chrome));
    assert!(!leftover_matches_installed("Chromium", &chrome));

    let claude = tokens_from_app_info("Claude", "Anthropic", r"C:\Users\me\AppData\Local\Programs\Claude");
    assert!(claude.contains(&"claude".to_string()), "{claude:?}");
    assert!(leftover_matches_installed("Claude", &claude));

    let vscode = tokens_from_app_info("Microsoft Visual Studio Code", "Microsoft Corporation", r"C:\Program Files\Microsoft VS Code");
    for expected in ["microsoft", "visual studio code", "vscode"] {
        assert!(vscode.contains(&expected.to_string()), "missing {expected}: {vscode:?}");
    }
    assert!(leftover_matches_installed("VSCode", &vscode));
    assert!(leftover_matches_installed("Code", &vscode));
    assert!(!leftover_matches_installed("", &firefox));
    assert!(!leftover_matches_installed("ZetaApp", Vec::<String>::new()));
}

#[test]
fn app_leftovers_returns_only_unclaimed_direct_child_folders() {
    let cat = load_clean();
    let base_rule = cat.rule("windows.leftovers-local").expect("windows.leftovers-local rule");
    assert_eq!(base_rule.provider.as_deref(), Some("app-leftovers"));

    let sandbox = TempDir::new("leftovers");
    let local = sandbox.0.join("Local");
    let outside = sandbox.0.join("outside");
    fs::create_dir_all(&local).unwrap();
    fs::create_dir_all(&outside).unwrap();
    fs::write(outside.join("keep.txt"), "keep").unwrap();
    for name in ["ZetaApp", "WombatApp", "Microsoft", "Temp", "Packages", "Google", "1Password", "OneDrive", "NestedParent"] {
        fs::create_dir_all(local.join(name)).unwrap();
    }
    fs::create_dir_all(local.join("NestedParent").join("NestedChild")).unwrap();
    fs::write(local.join("FileOnlyApp"), "file").unwrap();
    let junction = local.join("JunctionApp");
    let made_junction = make_junction(&junction, &outside);
    assert!(made_junction, "could not create the junction under test");

    let mut rule = base_rule.clone();
    rule.params.insert(
        "locations".into(),
        toml::Value::Array(vec![toml::Value::String(local.to_string_lossy().to_string())]),
    );

    let installed: HashSet<String> = tokens_from_app_info("WombatApp", "Wombat Corp", r"C:\Program Files\WombatApp")
        .into_iter()
        .collect();
    let raws = app_leftovers(&rule, &installed);
    let mut names: Vec<String> = raws
        .iter()
        .filter_map(|r| r.path.file_name().map(|n| n.to_string_lossy().to_string()))
        .collect();
    names.sort();
    assert_eq!(names, vec!["NestedParent".to_string(), "ZetaApp".to_string()], "{raws:?}");
    assert!(raws.iter().all(|r| r.path.parent() == Some(local.as_path())), "{raws:?}");
    assert!(raws.iter().all(|r| r.rule == "windows.leftovers-local"), "{raws:?}");
    assert!(raws.iter().all(|r| r.path != junction), "junction returned: {raws:?}");
    assert!(!names.contains(&"JunctionApp".to_string()));

    let empty = HashSet::new();
    let all = app_leftovers(&rule, &empty);
    let all_names: Vec<String> = all
        .iter()
        .filter_map(|r| r.path.file_name().map(|n| n.to_string_lossy().to_string()))
        .collect();
    assert!(all_names.contains(&"WombatApp".to_string()), "{all_names:?}");
    for hidden in ["Microsoft", "Temp", "Packages", "Google", "1Password", "OneDrive", "FileOnlyApp", "NestedChild", "JunctionApp"] {
        assert!(!all_names.contains(&hidden.to_string()), "{hidden} returned: {all_names:?}");
    }
}

#[test]
fn windows_leftover_rules_are_review_only_under_local_appdata() {
    let cat = load_clean();
    assert!(cat.errors.is_empty(), "{:?}", cat.errors);
    let rules: Vec<_> = cat
        .rules
        .iter()
        .filter(|r| r.kind == RuleKind::Provider && r.provider.as_deref() == Some("app-leftovers"))
        .collect();
    assert!(
        rules.iter().any(|r| r.id == "windows.leftovers-local"),
        "{:?}",
        rules.iter().map(|r| &r.id).collect::<Vec<_>>()
    );
    for r in &rules {
        assert_eq!(r.tier, Some(Tier::Review), "{} must be review tier", r.id);
        assert_eq!(r.cost, Cost::None, "{} must cost none", r.id);
        let locations = r.param_list("locations");
        assert!(!locations.is_empty(), "{} has no locations", r.id);
        for loc in &locations {
            let lower = loc.to_ascii_lowercase();
            assert!(lower.starts_with("~/appdata/local"), "{} location {} is not under Local", r.id, loc);
            assert!(!lower.contains("roaming"), "{} location {} uses Roaming", r.id, loc);
            assert!(!lower.contains("packages"), "{} location {} uses Packages", r.id, loc);
        }
        let excludes = r.exclude.raw.join(" ").to_ascii_lowercase();
        for needed in [
            "microsoft", "packages", "temp", "docker", "poo", "onedrive", "1password", "bitwarden", "credential", "windows",
            "chrome", "firefox",
        ] {
            assert!(excludes.contains(needed), "{} excludes miss `{}`", r.id, needed);
        }
    }
}

#[test]
fn installed_apps_enumeration_returns_tokens_without_error() {
    let tokens = installed_bundle_ids();
    assert!(tokens.iter().all(|t| !t.is_empty()));
}

#[test]
fn git_worktree_paths_and_status_work_on_windows() {
    if poo::util::which("git").is_none() {
        return;
    }
    let sandbox = TempDir::new("git");
    let repo = sandbox.0.join("repo");
    fs::create_dir_all(&repo).unwrap();
    let run = |args: &[&str]| assert!(git::git(&repo, args, 15).is_some(), "git {:?} failed", args);
    run(&["init", "--quiet"]);
    fs::write(repo.join("readme.txt"), "one\r\n").unwrap();
    run(&["add", "."]);
    run(&["-c", "user.name=t", "-c", "user.email=t@t", "commit", "--quiet", "-m", "init"]);

    let linked = sandbox.0.join("linked worktree");
    let linked_text = linked.to_string_lossy().to_string();
    let add = ["worktree", "add", "-b", "feature", linked_text.as_str()];
    run(&add);
    assert!(git::git_dir(&linked).is_some(), ".git file of the linked worktree was not resolved");

    let list = git::worktrees(&repo);
    assert!(list.len() >= 2, "{list:?}");
    let main = list.iter().find(|w| w.is_main).expect("main worktree");
    assert!(main.branch.as_deref().is_some_and(|b| !b.is_empty()), "{main:?}");
    let found = list
        .iter()
        .find(|w| w.path.file_name().and_then(|n| n.to_str()) == Some("linked worktree"))
        .expect("linked worktree path missing from git output");
    assert!(found.path.exists(), "{found:?}");
    assert!(!found.is_main);
    assert_eq!(found.branch.as_deref(), Some("feature"));

    fs::write(repo.join("readme.txt"), "two\r\n").unwrap();
    fs::write(repo.join("notes file.txt"), "a\r\nb\r\n").unwrap();
    let dirty = git::dirty_state(&repo, &[]).expect("dirty state");
    assert!(dirty.modified.iter().any(|m| m == &OsString::from("readme.txt")), "{:?}", dirty.modified);
    assert!(dirty.untracked.iter().any(|u| u == &OsString::from("notes file.txt")), "{:?}", dirty.untracked);
}
