#![cfg(windows)]

use poo::clean::floor_check;
use poo::floor_windows::{configured_roots_with, floor_check_env, WinEnv};
use poo::model::*;
use std::collections::BTreeMap;
use std::ffi::OsString;
use std::path::{Path, PathBuf};
use std::sync::{Mutex, MutexGuard, OnceLock};

fn lock() -> MutexGuard<'static, ()> {
    static LOCK: OnceLock<Mutex<()>> = OnceLock::new();
    LOCK.get_or_init(|| Mutex::new(())).lock().unwrap_or_else(|e| e.into_inner())
}

fn sandbox(name: &str) -> PathBuf {
    let base = std::env::temp_dir().join(format!("poo-windows-safety-{}-{}", std::process::id(), name));
    let _ = std::fs::remove_dir_all(&base);
    std::fs::create_dir_all(&base).unwrap();
    base
}

fn item(path: impl ToString) -> Item {
    Item {
        id: "x".into(),
        path: path.to_string(),
        name: "x".into(),
        rule: "rust.target".into(),
        bucket: "build".into(),
        group: "Rust".into(),
        tags: vec![],
        bytes: 1,
        total_bytes: 1,
        files: 1,
        last_used: None,
        tier: Tier::Cold,
        cost: Cost::Rebuild,
        reasons: vec![],
        rebuild: None,
        project: None,
        repo: None,
        agent: None,
        action: Action { kind: ActionKind::Delete, command: None },
        risks: vec![],
        safeguards: vec![],
        children: vec![],
        meta: BTreeMap::new(),
        frees: 0,
        report_only: false,
        recommend: None,
    }
}

fn env_from<'a>(pairs: &'a [(&'a str, String)]) -> impl Fn(&str) -> Option<OsString> + 'a {
    move |k| pairs.iter().find(|(n, _)| n.eq_ignore_ascii_case(k)).map(|(_, v)| OsString::from(v))
}

fn base_env(base: &Path) -> Vec<(&'static str, String)> {
    let home = base.join("home");
    vec![
        ("USERPROFILE", home.to_string_lossy().into_owned()),
        ("TEMP", base.join("temp").to_string_lossy().into_owned()),
        ("TMP", base.join("temp").to_string_lossy().into_owned()),
        ("LOCALAPPDATA", home.join("AppData/Local").to_string_lossy().into_owned()),
        ("APPDATA", home.join("AppData/Roaming").to_string_lossy().into_owned()),
        ("SystemRoot", r"C:\Windows".into()),
        ("ProgramFiles", r"C:\Program Files".into()),
        ("ProgramFiles(x86)", r"C:\Program Files (x86)".into()),
        ("ProgramData", r"C:\ProgramData".into()),
        ("POO_HOME", base.join("poohome").to_string_lossy().into_owned()),
    ]
}

struct VarGuard {
    key: &'static str,
    prev: Option<OsString>,
}

impl VarGuard {
    fn new(key: &'static str) -> Self {
        let prev = std::env::var_os(key);
        Self { key, prev }
    }

    fn set(&self, value: &std::ffi::OsStr) {
        std::env::set_var(self.key, value);
    }

    fn restore(&self) {
        match &self.prev {
            Some(v) => std::env::set_var(self.key, v),
            None => std::env::remove_var(self.key),
        }
    }
}

impl Drop for VarGuard {
    fn drop(&mut self) {
        self.restore();
    }
}

#[test]
fn nested_paths_use_windows_separators_in_plans() {
    let wt_path = PathBuf::from(r"C:\Users\me\work\repo-wt");
    let nested = wt_path.join("target");
    let mut wt = item(wt_path.to_string_lossy());
    wt.rule = "git.worktrees".into();
    wt.action = Action { kind: ActionKind::WorktreeRemove, command: None };
    let nested_item = item(nested.to_string_lossy());
    let sibling = item(r"C:\Users\me\work\repo-wt2\target");
    let remaining = poo::plan::drop_nested(vec![nested_item, wt.clone(), sibling.clone()]);
    let paths: Vec<&str> = remaining.iter().map(|i| i.path.as_str()).collect();
    assert_eq!(paths, vec![wt.path.as_str(), sibling.path.as_str()]);
}

#[test]
fn temp_home_and_protected_paths_follow_the_windows_floor() {
    let _lock = lock();
    std::env::remove_var("POO_CLEAN_ONLY_UNDER");
    let base = sandbox("floor");
    let home = base.join("home");
    let temp = base.join("temp");
    let temp_target = temp.join("tools/app/target");
    let home_target = home.join("work/app/target");
    for d in [&temp_target, &home_target] {
        std::fs::create_dir_all(d).unwrap();
    }
    let mut pairs = base_env(&base);
    pairs.extend([
        ("OneDrive", base.join("cloud").to_string_lossy().into_owned()),
        ("OneDriveCommercial", base.join("cloud-co").to_string_lossy().into_owned()),
        ("OneDriveConsumer", base.join("cloud-me").to_string_lossy().into_owned()),
    ]);
    let get = env_from(&pairs);
    let env = WinEnv::from_get(&get);
    let check = |p: &Path, mode, kind, system, roots: &[PathBuf]| {
        floor_check_env(&item(p.to_string_lossy()), kind, system, mode, roots, &env)
    };

    assert_eq!(check(&temp_target, RiskLevel::Standard, Some(RuleKind::Artifact), false, &[]), Ok(vec![]));
    assert_eq!(check(&home_target, RiskLevel::Standard, Some(RuleKind::Artifact), false, &[]), Ok(vec![]));

    for mode in [RiskLevel::Standard, RiskLevel::Danger] {
        assert!(check(&temp, mode, Some(RuleKind::Path), false, &[]).is_err(), "temp itself");
        assert!(check(&home, mode, Some(RuleKind::Path), false, &[]).is_err(), "home itself");
        assert!(check(&home.join("work"), mode, Some(RuleKind::Path), false, &[]).is_err(), "one level under home");
        assert!(check(&base, mode, Some(RuleKind::Path), false, &[]).is_err(), "ancestor of home");
        assert!(check(Path::new(r"C:\"), mode, Some(RuleKind::Path), false, &[]).is_err(), "volume root");
    }

    let outside = base.join("storage/other/app/target");
    let e = check(&outside, RiskLevel::Standard, Some(RuleKind::Artifact), false, &[]).unwrap_err();
    assert!(e.contains("outside your home and temp folders"), "{}", e);
    std::fs::create_dir_all(&outside).unwrap();
    let warnings = check(&outside, RiskLevel::Danger, Some(RuleKind::Artifact), false, &[]).unwrap();
    assert!(warnings.iter().any(|w| w.contains("outside your home folder")), "{:?}", warnings);

    let protected = [
        PathBuf::from(r"C:\Windows\System32\drivers\cache"),
        PathBuf::from(r"C:\Program Files\App\cache"),
        PathBuf::from(r"C:\Program Files (x86)\App\cache"),
        PathBuf::from(r"C:\ProgramData\App\cache"),
        home.join("Desktop/cache"),
        home.join("Documents/cache"),
        home.join("Downloads/cache"),
        home.join("Pictures/cache"),
        home.join("Videos/cache"),
        home.join("Music/cache"),
        home.join("Contacts/cache"),
        home.join("Favorites/cache"),
        home.join("Links/cache"),
        home.join("Saved Games/cache"),
        home.join("Searches/cache"),
        home.join("AppData/Roaming/backup"),
        home.join("AppData/Local/Packages/CanonicalGroupLimited.Ubuntu/LocalState"),
        home.join("AppData/Local/Docker/wsl/data"),
        base.join("cloud/file"),
        base.join("cloud-co/file"),
        base.join("cloud-me/file"),
        home.join("proj/.ssh/keys"),
        home.join("proj/.gnupg/keys"),
        home.join("proj/.aws/credentials"),
        home.join("proj/.kube/config"),
        home.join("proj/.azure/accessTokens.json"),
        home.join("proj/Credentials/x"),
        home.join("AppData/Local/Microsoft/Protect/x"),
        home.join("AppData/Local/Microsoft/Credentials/x"),
        home.join("backup/NTUSER.DAT"),
        home.join("backup/ntuser.ini"),
        base.join("poohome/config/config.toml"),
        base.join("poohome/state/state.json"),
        home.join(".poo/config.toml"),
        PathBuf::from(r"\\wsl$\Ubuntu\home"),
        PathBuf::from(r"\\wsl.localhost\Ubuntu\home"),
    ];
    for p in &protected {
        let e = check(p, RiskLevel::Danger, Some(RuleKind::Path), false, &[]);
        assert!(e.is_err(), "allowed protected {}", p.display());
    }
    assert!(check(&home.join("proj/.env.local"), RiskLevel::Danger, Some(RuleKind::Path), false, &[]).unwrap_err().contains("env file"));

    assert!(check(&home_target, RiskLevel::Standard, Some(RuleKind::Path), true, &[]).is_ok(), "system rule under home");
    assert!(check(&outside, RiskLevel::Standard, Some(RuleKind::Path), true, &[]).is_ok(), "system rule outside home");
    assert!(
        check(Path::new(r"C:\Windows\System32\drivers\cache"), RiskLevel::Standard, Some(RuleKind::Path), true, &[]).is_err(),
        "rule_system never lifts system dirs"
    );
    assert!(
        check(Path::new(r"C:\ProgramData\App\cache"), RiskLevel::Danger, Some(RuleKind::Path), true, &[]).is_err(),
        "rule_system never lifts protected dirs"
    );

    let _ = std::fs::remove_dir_all(&base);
}

#[test]
fn configured_roots_need_non_boot_local_volume_and_depth() {
    let _lock = lock();
    std::env::remove_var("POO_CLEAN_ONLY_UNDER");
    let base = sandbox("roots");
    let home = base.join("home");
    let temp = base.join("temp");
    let root = base.join("Storage/dev");
    let target = root.join("app/target");
    let one_level = root.join("app");
    let home_root = home.join("Storage/dev");
    let temp_root = temp.join("Storage/dev");
    let system_root = base.join("Windows/System32/dev");
    for d in [&target, &one_level, &home_root, &temp_root, &system_root] {
        std::fs::create_dir_all(d).unwrap();
    }
    let raw_root = root.to_string_lossy().into_owned();
    let volume_c = PathBuf::from(r"C:\");
    let volume_q = PathBuf::from(r"Q:\");

    let non_boot = configured_roots_with(&[raw_root.clone()], &home, &[temp.clone()], &volume_q, &|_| Some(volume_c.clone()), &|_| true);
    assert_eq!(non_boot, vec![root.clone()]);
    let boot = configured_roots_with(&[raw_root.clone()], &home, &[temp.clone()], &volume_c, &|_| Some(volume_c.clone()), &|_| true);
    assert!(boot.is_empty(), "boot volume root accepted: {:?}", boot);
    let remote = configured_roots_with(&[raw_root.clone()], &home, &[temp.clone()], &volume_q, &|_| Some(volume_c.clone()), &|_| false);
    assert!(remote.is_empty(), "remote volume root accepted: {:?}", remote);
    for bad in [home_root.to_string_lossy().into_owned(), temp_root.to_string_lossy().into_owned(), system_root.to_string_lossy().into_owned()] {
        let roots = configured_roots_with(&[bad.clone()], &home, &[temp.clone()], &volume_q, &|_| Some(volume_c.clone()), &|_| true);
        assert!(roots.is_empty(), "root `{}` accepted: {:?}", bad, roots);
    }
    let missing = base.join("Storage/missing");
    let roots = configured_roots_with(&[missing.to_string_lossy().into_owned()], &home, &[temp.clone()], &volume_q, &|_| Some(volume_c.clone()), &|_| true);
    assert!(roots.is_empty());

    let mut pairs = base_env(&base);
    pairs.push(("OneDrive", base.join("cloud").to_string_lossy().into_owned()));
    let get = env_from(&pairs);
    let env = WinEnv::from_get(&get);
    let check = |p: &Path, mode, roots: &[PathBuf]| {
        floor_check_env(&item(p.to_string_lossy()), Some(RuleKind::Artifact), false, mode, roots, &env)
    };
    let e = check(&target, RiskLevel::Standard, &[]).unwrap_err();
    assert!(e.contains("outside your home and temp folders"), "{}", e);
    assert_eq!(check(&target, RiskLevel::Standard, &[root.clone()]), Ok(vec![]));
    for mode in [RiskLevel::Standard, RiskLevel::Danger] {
        for p in [&root, &one_level] {
            let e = check(p, mode, &[root.clone()]).unwrap_err();
            assert!(e.contains("configured dev root"), "{}: {}", p.display(), e);
        }
    }
    assert!(check(&target, RiskLevel::Standard, &boot).is_err(), "boot root must not allow standard cleaning");
    let real = poo::clean::safe_configured_roots(&[raw_root]);
    assert!(real.is_empty(), "real boot-volume root accepted: {:?}", real);
    assert!(check(Path::new(r"C:\Windows\System32\x"), RiskLevel::Standard, &[root.clone()]).is_err());
    assert!(
        floor_check_env(&item(r"C:\Windows\System32\x"), Some(RuleKind::Path), true, RiskLevel::Standard, &[root.clone()], &env).is_err()
    );

    let _ = std::fs::remove_dir_all(&base);
}

fn make_junction(target: &Path, link: &Path) -> bool {
    use std::os::windows::process::CommandExt;
    let line = format!("mklink /J \"{}\" \"{}\"", link.display(), target.display());
    let out = std::process::Command::new("cmd").arg("/C").raw_arg(line).output();
    if out.is_ok_and(|o| o.status.success()) && std::fs::symlink_metadata(link).is_ok() {
        return true;
    }
    std::os::windows::fs::symlink_dir(target, link).is_ok() && std::fs::symlink_metadata(link).is_ok()
}

fn remove_link(link: &Path) {
    if std::fs::remove_dir(link).is_err() {
        let _ = std::process::Command::new("cmd").args(["/C", "rmdir"]).arg(link).status();
    }
}

#[test]
fn junctions_are_refused_without_following() {
    let _lock = lock();
    std::env::remove_var("POO_CLEAN_ONLY_UNDER");
    let base = sandbox("reparse");
    let home = base.join("home");
    let temp = base.join("temp");
    let outside = base.join("outside/data");
    let sub = outside.join("sub");
    for d in [&home.join("work"), &temp, &sub] {
        std::fs::create_dir_all(d).unwrap();
    }
    std::fs::write(sub.join("keep.txt"), b"keep").unwrap();
    let top = home.join("work/toplink");
    let ancestor = home.join("work/ancestor_link");
    let ok = make_junction(&outside, &top) && make_junction(&outside, &ancestor);
    if !ok {
        remove_link(&top);
        remove_link(&ancestor);
        let _ = std::fs::remove_dir_all(&base);
        eprintln!("skipping junction test: neither mklink /J nor symlink_dir could create a link");
        return;
    }
    let pairs = base_env(&base);
    let get = env_from(&pairs);
    let env = WinEnv::from_get(&get);

    let e = floor_check_env(&item(top.to_string_lossy()), Some(RuleKind::Path), false, RiskLevel::Standard, &[], &env).unwrap_err();
    assert!(e.contains("symlink") || e.contains("junction") || e.contains("reparse"), "{}", e);
    let nested = ancestor.join("sub");
    let e = floor_check_env(&item(nested.to_string_lossy()), Some(RuleKind::Path), false, RiskLevel::Standard, &[], &env).unwrap_err();
    assert!(
        e.contains("above it") || e.contains("symlink") || e.contains("junction") || e.contains("reparse"),
        "{}",
        e
    );
    assert_eq!(std::fs::read(sub.join("keep.txt")).unwrap(), b"keep");

    remove_link(&top);
    remove_link(&ancestor);
    let _ = std::fs::remove_dir_all(&base);
}

#[test]
fn shell_and_cloud_env_values_are_protected_without_existing_paths() {
    let _lock = lock();
    std::env::remove_var("POO_CLEAN_ONLY_UNDER");
    let pairs = [
        ("USERPROFILE", r"C:\PooFake\me".to_string()),
        ("TEMP", r"C:\PooFake\me\AppData\Local\Temp".to_string()),
        ("TMP", r"C:\PooFake\me\AppData\Local\Temp".to_string()),
        ("APPDATA", r"C:\PooFake\me\AppData\Roaming".to_string()),
        ("LOCALAPPDATA", r"C:\PooFake\me\AppData\Local".to_string()),
        ("SystemRoot", r"C:\Windows".to_string()),
        ("OneDrive", r"D:\CloudOne".to_string()),
        ("OneDriveCommercial", r"E:\CloudCo".to_string()),
        ("OneDriveConsumer", r"F:\CloudMe".to_string()),
    ];
    let get = env_from(&pairs);
    let env = WinEnv::from_get(&get);
    let check = |p: &str| floor_check_env(&item(p), Some(RuleKind::Path), false, RiskLevel::Danger, &[], &env);
    assert!(!Path::new(r"C:\PooFake").exists());

    for p in [
        r"C:\PooFake\me\Desktop\cache",
        r"C:\PooFake\me\Documents\cache",
        r"C:\PooFake\me\Downloads\cache",
        r"C:\PooFake\me\Pictures\cache",
        r"C:\PooFake\me\Videos\cache",
        r"C:\PooFake\me\Music\cache",
        r"C:\PooFake\me\Contacts\cache",
        r"C:\PooFake\me\Favorites\cache",
        r"C:\PooFake\me\Links\cache",
        r"C:\PooFake\me\Saved Games\cache",
        r"C:\PooFake\me\Searches\cache",
        r"D:\Desktop\cache",
        r"C:\PooFake\me\OneDrive\file",
        r"D:\CloudOne\file",
        r"E:\CloudCo\x",
        r"F:\CloudMe\x",
        r"C:\PooFake\me\AppData\Roaming\x",
        r"C:\PooFake\me\AppData\Local\Packages\foo",
        r"C:\PooFake\me\AppData\Local\Docker\wsl\data",
        r"C:\PooFake\me\proj\.ssh\id_rsa",
        r"C:\PooFake\me\proj\.gnupg\key",
        r"C:\PooFake\me\proj\.aws\credentials",
        r"C:\PooFake\me\proj\.kube\config",
        r"C:\PooFake\me\proj\.azure\token",
        r"C:\PooFake\me\proj\Credentials\x",
        r"C:\PooFake\me\AppData\Local\Microsoft\Protect\x",
        r"C:\PooFake\me\AppData\Local\Microsoft\Credentials\x",
        r"C:\PooFake\me\backup\NTUSER.DAT",
        r"C:\PooFake\me\backup\ntuser.ini",
    ] {
        assert!(check(p).is_err(), "allowed protected {}", p);
    }
    assert!(floor_check_env(&item(r"C:\Windows\System32\x"), Some(RuleKind::Path), true, RiskLevel::Danger, &[], &env).is_err());
}

#[test]
fn clean_only_under_is_case_insensitive_and_refuses_missing() {
    let _lock = lock();
    std::env::remove_var("POO_CLEAN_ONLY_UNDER");
    let base = sandbox("only-under");
    let allowed = base.join("allowed");
    let inside = allowed.join("sub/cache");
    let outside = base.join("outside/cache");
    let file = base.join("file");
    for d in [&inside, &outside] {
        std::fs::create_dir_all(d).unwrap();
    }
    std::fs::write(&file, b"x").unwrap();
    let guard = VarGuard::new("POO_CLEAN_ONLY_UNDER");
    let check = |p: &str| floor_check(&item(p), Some(RuleKind::Path), false, RiskLevel::Danger);

    assert!(check(&inside.to_string_lossy()).is_ok());
    assert!(check(&outside.to_string_lossy()).is_ok());

    guard.set(allowed.as_os_str());
    assert!(check(&inside.to_string_lossy()).is_ok());
    assert!(check(&inside.to_string_lossy().to_uppercase()).is_ok(), "case-insensitive comparison");
    assert!(check(&outside.to_string_lossy()).unwrap_err().contains("POO_CLEAN_ONLY_UNDER"));
    assert!(check(&allowed.to_string_lossy()).unwrap_err().contains("POO_CLEAN_ONLY_UNDER"));
    assert!(
        floor_check(&item("docker://images"), Some(RuleKind::Path), false, RiskLevel::Danger)
            .unwrap_err()
            .contains("POO_CLEAN_ONLY_UNDER")
    );

    guard.set(base.join("missing").as_os_str());
    assert!(check(&inside.to_string_lossy()).is_err(), "missing dir refuses everything");
    guard.set(file.as_os_str());
    assert!(check(&inside.to_string_lossy()).is_err(), "a file refuses everything");
    drop(guard);
    let _ = std::fs::remove_dir_all(&base);
}
