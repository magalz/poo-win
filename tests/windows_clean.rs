//! End-to-end Windows clean behaviour: sandbox clean, graveyard failure, staging/state failure,
//! single read-only file deletion, and Windows volume identity for staging.
#![cfg(windows)]

use poo::catalog;
use poo::clean::{self, CleanOptions};
use poo::config::Config;
use poo::model::*;
use std::ffi::OsString;
use std::fs::{self, OpenOptions};
use std::os::windows::process::CommandExt;
use std::os::windows::fs::{MetadataExt, OpenOptionsExt};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Mutex, MutexGuard};
use std::time::Duration;
use std::os::windows::ffi::OsStrExt;
use windows_sys::Win32::Foundation::{CloseHandle, HANDLE, INVALID_HANDLE_VALUE};
use windows_sys::Win32::Storage::FileSystem::{
    CreateFileW, FILE_FLAG_BACKUP_SEMANTICS, FILE_LIST_DIRECTORY, FILE_READ_ATTRIBUTES, FILE_SHARE_READ,
    FILE_SHARE_WRITE, OPEN_EXISTING,
};

const FILE_ATTRIBUTE_READONLY: u32 = 0x1;
const FILE_ATTRIBUTE_REPARSE_POINT: u32 = 0x400;

static ENV_LOCK: Mutex<()> = Mutex::new(());
static COUNTER: AtomicUsize = AtomicUsize::new(0);

struct Sandbox {
    _lock: MutexGuard<'static, ()>,
    old: Vec<(&'static str, Option<OsString>)>,
    base: PathBuf,
}

impl Sandbox {
    fn new(name: &str) -> Self {
        let lock = ENV_LOCK.lock().unwrap_or_else(|e| e.into_inner());
        let base = std::env::temp_dir().join(format!(
            "poo-win-clean-{}-{}-{}",
            std::process::id(),
            name,
            COUNTER.fetch_add(1, Ordering::Relaxed)
        ));
        force_remove(&base);
        fs::create_dir_all(base.join("poo-home/config/mods")).unwrap();
        fs::write(
            base.join("poo-home/config/mods/fake.toml"),
            r#"
[[rule]]
id = "fake.cache"
name = "Fake cache"
bucket = "caches"
kind = "path"
paths = ["~/tools/cache"]
cost = "none"

[[rule]]
id = "fake.flat"
name = "Fake flat cache"
bucket = "caches"
kind = "path"
paths = ["~/tools/flat"]
contents = true
cost = "none"
"#,
        )
        .unwrap();
        let keys = [
            "POO_HOME",
            "POO_STATE_DIR",
            "POO_CONFIG_DIR",
            "POO_CANCEL_FILE",
            "POO_NO_TELEMETRY",
            "POO_READ_ONLY",
            "POO_CLEAN_ONLY_UNDER",
        ];
        let old: Vec<_> = keys.iter().map(|k| (*k, std::env::var_os(k))).collect();
        std::env::set_var("POO_HOME", base.join("poo-home"));
        std::env::set_var("POO_STATE_DIR", base.join("poo-state"));
        std::env::remove_var("POO_CONFIG_DIR");
        std::env::remove_var("POO_CANCEL_FILE");
        std::env::set_var("POO_NO_TELEMETRY", "1");
        std::env::remove_var("POO_READ_ONLY");
        std::env::remove_var("POO_CLEAN_ONLY_UNDER");
        Self { _lock: lock, old, base }
    }

    fn path(&self, rel: &str) -> PathBuf {
        self.base.join(rel)
    }

    fn catalog(&self) -> catalog::Catalog {
        let cat = catalog::load(&Config::load().unwrap());
        assert!(cat.errors.is_empty(), "{:?}", cat.errors);
        cat
    }
}

impl Drop for Sandbox {
    fn drop(&mut self) {
        for (k, v) in &self.old {
            match v {
                Some(v) => std::env::set_var(k, v),
                None => std::env::remove_var(k),
            }
        }
        force_remove(&self.base);
    }
}

/// Removes a test sandbox without following reparse points and clears read-only bits.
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

fn item(path: &Path, rule: &str, bytes: u64) -> Item {
    serde_json::from_value(serde_json::json!({
        "id": poo::util::short_hash(&path.to_string_lossy()),
        "path": path,
        "name": path.file_name().unwrap().to_string_lossy(),
        "rule": rule,
        "bucket": "caches",
        "group": "G",
        "bytes": bytes,
        "total_bytes": bytes,
        "files": 1,
        "tier": "cold",
        "cost": "rebuild",
        "reasons": [],
        "action": {"kind": "delete"},
    }))
    .unwrap()
}

fn opts() -> CleanOptions {
    CleanOptions { mode: RiskLevel::Standard, ..Default::default() }
}

fn clean_retrying_procs_unknown(items: &[Item], cat: &catalog::Catalog, opts: &CleanOptions) -> clean::CleanResult {
    for _ in 0..5 {
        let res = clean::clean(items, cat, opts);
        let unknown = !res.results.is_empty()
            && res.results.iter().all(|r| {
                r.status == "skipped"
                    && r.reason.as_deref().is_some_and(|e| e.contains("running processes"))
            });
        if !unknown {
            return res;
        }
        std::thread::sleep(Duration::from_millis(150));
    }
    clean::clean(items, cat, opts)
}

struct HeldDir {
    handle: HANDLE,
}

impl HeldDir {
    fn open_without_sharing(path: &Path) -> Self {
        let wide: Vec<u16> = path.as_os_str().encode_wide().chain(std::iter::once(0)).collect();
        let handle = unsafe {
            CreateFileW(
                wide.as_ptr(),
                FILE_LIST_DIRECTORY | FILE_READ_ATTRIBUTES,
                0,
                std::ptr::null(),
                OPEN_EXISTING,
                FILE_FLAG_BACKUP_SEMANTICS,
                std::ptr::null_mut(),
            )
        };
        assert!(handle != INVALID_HANDLE_VALUE && !handle.is_null(), "open held directory failed");
        Self { handle }
    }
}

impl Drop for HeldDir {
    fn drop(&mut self) {
        unsafe { CloseHandle(self.handle) };
    }
}

#[test]
fn cleans_sandbox_folder_and_leaves_sibling_intact() {
    let sb = Sandbox::new("normal");
    let target = sb.path("work/cache");
    fs::create_dir_all(target.join("sub")).unwrap();
    fs::write(target.join("a.bin"), vec![0u8; 4096]).unwrap();
    fs::write(target.join("sub/b.bin"), b"b").unwrap();
    let sibling = sb.path("work/keep.txt");
    fs::write(&sibling, b"keep").unwrap();
    let cat = sb.catalog();

    let res = clean::clean(&[item(&target, "fake.cache", 5000)], &cat, &opts());
    let r = &res.results[0];
    assert_eq!(r.status, "cleaned", "{:?}", r);
    assert_eq!(res.failed, 0);
    assert!(!target.exists(), "target removed");
    assert!(sibling.exists(), "sibling untouched");
    assert_eq!(fs::read(&sibling).unwrap(), b"keep");
    assert!(poo::delete::pending().is_empty(), "no graveyard entry left behind");
}

/// Holding the target directory open without FILE_SHARE_DELETE makes the graveyard rename fail
/// with a non-ERROR_NOT_SAME_DEVICE error; clean must fail the item and leave the target intact
/// instead of falling back to erase-in-place.
#[test]
fn graveyard_failure_leaves_target_intact_and_reports_failed() {
    let sb = Sandbox::new("bury-failure");
    let target = sb.path("work/cache");
    fs::create_dir_all(target.join("sub")).unwrap();
    fs::write(target.join("keep.txt"), b"keep").unwrap();
    let cat = sb.catalog();
    let held = HeldDir::open_without_sharing(&target);

    let res = clean::clean(&[item(&target, "fake.cache", 100)], &cat, &opts());
    let r = &res.results[0];
    assert_eq!(r.status, "failed", "{:?}", r);
    assert!(r.reason.as_deref().is_some_and(|e| e.contains("graveyard")), "{:?}", r);
    assert!(target.join("keep.txt").exists(), "target contents must stay");
    assert!(target.exists(), "target must stay");

    drop(held);
    let res = clean::clean(&[item(&target, "fake.cache", 100)], &cat, &opts());
    assert_eq!(res.results[0].status, "cleaned", "{:?}", res.results[0]);
    assert!(!target.exists());
}

/// A state directory that cannot be created must fail before moving or erasing any entry for
/// both contents mode (staging) and whole-folder deletion (graveyard).
#[test]
fn staging_and_state_failure_leave_entries_intact() {
    let sb = Sandbox::new("state-failure");
    let flat = sb.path("work/flat");
    fs::create_dir_all(flat.join("sub")).unwrap();
    fs::write(flat.join("one.txt"), b"one").unwrap();
    fs::write(flat.join("sub/two.txt"), b"two").unwrap();
    let folder = sb.path("work/folder");
    fs::create_dir_all(&folder).unwrap();
    fs::write(folder.join("inside.txt"), b"inside").unwrap();
    let blocker = sb.path("state-blocker");
    fs::write(&blocker, b"not a directory").unwrap();
    std::env::set_var("POO_STATE_DIR", blocker.join("state"));
    let cat = sb.catalog();

    let mut flat_item = item(&flat, "fake.flat", 500);
    flat_item.meta.insert("contents".into(), true.into());
    let res = clean::clean(&[flat_item, item(&folder, "fake.cache", 500)], &cat, &opts());
    let flat_res = res.results.iter().find(|r| r.path == flat.to_string_lossy()).unwrap();
    assert_eq!(flat_res.status, "failed", "{:?}", flat_res);
    assert!(flat_res.reason.as_deref().unwrap_or("").contains("staging area"), "{:?}", flat_res);
    assert!(flat.exists() && flat.join("one.txt").exists() && flat.join("sub/two.txt").exists(), "contents intact");

    let folder_res = res.results.iter().find(|r| r.path == folder.to_string_lossy()).unwrap();
    assert_eq!(folder_res.status, "failed", "{:?}", folder_res);
    assert!(folder_res.reason.as_deref().is_some_and(|e| e.contains("graveyard")), "{:?}", folder_res);
    assert!(folder.exists() && folder.join("inside.txt").exists(), "folder intact");
    assert_eq!(res.freed_bytes, 0);
}

#[test]
fn single_read_only_file_is_cleaned_and_locked_file_fails_intact() {
    let sb = Sandbox::new("single-file");
    let file = sb.path("work/cache/readonly.txt");
    fs::create_dir_all(file.parent().unwrap()).unwrap();
    fs::write(&file, b"locked").unwrap();
    let mut perms = fs::metadata(&file).unwrap().permissions();
    perms.set_readonly(true);
    fs::set_permissions(&file, perms).unwrap();
    let cat = sb.catalog();

    let res = clean::clean(&[item(&file, "fake.cache", 6)], &cat, &opts());
    let r = &res.results[0];
    assert_eq!(r.status, "cleaned", "{:?}", r);
    assert!(!file.exists(), "read-only file removed");

    let held_file = sb.path("work/cache/held.txt");
    fs::write(&held_file, b"held").unwrap();
    let held = OpenOptions::new()
        .read(true)
        .share_mode(FILE_SHARE_READ | FILE_SHARE_WRITE)
        .open(&held_file)
        .unwrap();
    let res = clean::clean(&[item(&held_file, "fake.cache", 4)], &cat, &opts());
    let r = &res.results[0];
    assert_eq!(r.status, "failed", "{:?}", r);
    assert!(r.reason.as_deref().is_some_and(|e| !e.is_empty()), "{:?}", r);
    assert!(held_file.exists(), "locked file remains");
    drop(held);
}

#[test]
fn device_of_reports_same_volume_for_files_on_temp_volume() {
    let sb = Sandbox::new("device-of");
    let a = sb.path("a.txt");
    let b = sb.path("dir/b.txt");
    fs::create_dir_all(b.parent().unwrap()).unwrap();
    fs::write(&a, b"a").unwrap();
    fs::write(&b, b"b").unwrap();
    let da = clean::device_of(&a).expect("device id for a");
    let db = clean::device_of(&b).expect("device id for b");
    assert_eq!(da, db, "two files on the temp volume share a volume identity");
    assert_eq!(da, poo::fsutil::dev_of(&a).expect("fsutil device id"));
}

#[test]
fn cancel_file_stops_before_the_next_item_and_leaves_it_intact() {
    let sb = Sandbox::new("cancel");
    let first = sb.path("work-one/cache");
    let second = sb.path("work-two/cache");
    fs::create_dir_all(&first).unwrap();
    fs::create_dir_all(&second).unwrap();
    fs::write(first.join("a.bin"), vec![0u8; 1024]).unwrap();
    fs::write(second.join("b.bin"), vec![0u8; 1024]).unwrap();
    let cat = sb.catalog();
    let cancel = sb.path("cancel.cancel");
    fs::write(&cancel, b"stop").unwrap();
    std::env::set_var("POO_CANCEL_FILE", &cancel);

    let res = clean::clean(
        &[item(&first, "fake.cache", 1024), item(&second, "fake.cache", 1024)],
        &cat,
        &opts(),
    );
    assert!(res.cancelled);
    assert_eq!(res.cleaned, 0);
    assert!(first.exists() && second.exists(), "no item may be touched once cancel was requested");

    fs::remove_file(&cancel).unwrap();
    let res = clean::clean(&[item(&first, "fake.cache", 1024)], &cat, &opts());
    assert!(!res.cancelled);
    assert_eq!(res.cleaned, 1);
    assert!(!first.exists());
}

#[test]
fn cancel_file_ignores_bad_names_relative_paths_and_directories() {
    let sb = Sandbox::new("cancel-validation");
    let target = sb.path("work/cache");
    fs::create_dir_all(&target).unwrap();
    fs::write(target.join("a.bin"), vec![0u8; 1024]).unwrap();
    let cat = sb.catalog();
    let make = |sb: &Sandbox| {
        let target = sb.path("work/cache");
        fs::create_dir_all(&target).unwrap();
        fs::write(target.join("a.bin"), vec![0u8; 1024]).unwrap();
        item(&target, "fake.cache", 1024)
    };
    assert!(poo::clean::validate_cancel_path(Path::new("relative.cancel")).is_err());
    assert!(poo::clean::validate_cancel_path(Path::new("/tmp/../cancel.cancel")).is_err());
    assert!(poo::clean::validate_cancel_path(&sb.path("run.cancel")).is_ok());
    assert!(poo::clean::validate_cancel_path(&sb.path("cancel.request")).is_err());

    let wrong = sb.path("cancel.request");
    fs::write(&wrong, b"stop").unwrap();
    std::env::set_var("POO_CANCEL_FILE", &wrong);
    let it = make(&sb);
    let res = clean_retrying_procs_unknown(&[it], &cat, &opts());
    assert!(!res.cancelled, "a non-.cancel file must not cancel a clean");
    assert_eq!(res.cleaned, 1);

    let dir_cancel = sb.path("folder.cancel");
    fs::create_dir_all(&dir_cancel).unwrap();
    std::env::set_var("POO_CANCEL_FILE", &dir_cancel);
    let it = make(&sb);
    assert!(it.path.contains("cache"));
    let res = clean_retrying_procs_unknown(&[it], &cat, &opts());
    assert!(!res.cancelled, "a directory named *.cancel must not cancel a clean");
    assert_eq!(res.cleaned, 1, "the item was cleaned");

    std::env::set_var("POO_CANCEL_FILE", "relative.cancel");
    let it = make(&sb);
    let res = clean_retrying_procs_unknown(&[it], &cat, &opts());
    assert!(!res.cancelled, "a relative cancel path must be ignored");
    assert_eq!(res.cleaned, 1);
}

#[test]
fn cancel_file_created_by_a_command_stops_the_next_item() {
    let sb = Sandbox::new("cancel-midrun");
    let first = sb.path("work/one-command-cache-directory");
    let second = sb.path("work/two");
    fs::create_dir_all(&first).unwrap();
    fs::create_dir_all(&second).unwrap();
    fs::write(first.join("a.bin"), b"a").unwrap();
    fs::write(second.join("b.bin"), b"b").unwrap();
    let cat = sb.catalog();
    let cancel = sb.path("run.cancel");
    let helper = sb.path("bin/trigger.cmd");
    fs::create_dir_all(helper.parent().unwrap()).unwrap();
    let cancel_text = cancel.to_string_lossy().replace('%', "%%");
    fs::write(&helper, format!("@echo off\r\necho stop>\"{}\"\r\nexit /b 0\r\n", cancel_text)).unwrap();
    std::env::set_var("POO_CANCEL_FILE", &cancel);
    let mut cmd_item = item(&first, "fake.cache", 1);
    cmd_item.action = Action { kind: ActionKind::Command, command: Some(vec![helper.to_string_lossy().into_owned()]) };
    let before = fs::metadata(&second).unwrap().file_attributes();
    let res = clean_retrying_procs_unknown(&[cmd_item, item(&second, "fake.cache", 1)], &cat, &opts());
    assert!(res.cancelled, "the clean must stop after the first item: {:?}", res.results);
    assert_eq!(res.results.len(), 1, "{:?}", res.results);
    assert_eq!(res.results[0].path, first.to_string_lossy());
    assert_eq!(res.results[0].status, "cleaned", "{:?}", res.results[0]);
    assert!(first.exists(), "the command item itself is not deleted");
    assert!(second.exists() && second.join("b.bin").exists(), "the second item stays intact");
    assert_eq!(fs::metadata(&second).unwrap().file_attributes(), before);
    assert!(cancel.is_file());
}

#[test]
fn trash_contents_does_not_follow_a_junction_child() {
    let sb = Sandbox::new("junction-trash");
    let target = sb.path("outside-target");
    fs::create_dir_all(&target).unwrap();
    fs::write(target.join("victim.txt"), b"victim").unwrap();
    fs::write(target.join("keep.txt"), b"keep").unwrap();
    let parent = sb.path("work/container");
    fs::create_dir_all(&parent).unwrap();
    let link = parent.join("link");
    if !make_junction(&link, &target) {
        return;
    }
    let mut it = item(&parent, "fake.flat", 1);
    it.action = Action { kind: ActionKind::Trash, command: None };
    it.meta.insert("inner".into(), serde_json::json!([link.join("keep.txt").to_string_lossy()]));
    let cat = sb.catalog();
    let res = clean_retrying_procs_unknown(&[it], &cat, &CleanOptions { trash: true, ..opts() });
    let r = &res.results[0];
    assert_eq!(r.status, "failed", "{:?}", r);
    let reason = r.reason.as_deref().unwrap_or("");
    assert!(reason.contains("reparse") || reason.contains("junction") || reason.contains("symlink"), "{}", reason);
    assert!(target.join("victim.txt").exists(), "the junction target must not be followed or trashed");
    assert!(target.join("keep.txt").exists());
    assert!(fs::symlink_metadata(&link).is_ok(), "the junction itself stays");
}

#[test]
fn trash_option_moves_a_sandbox_folder_to_the_recycle_bin_when_opted_in() {
    if std::env::var("POO_TEST_RECYCLE_BIN").as_deref() != Ok("1") {
        return;
    }
    let sb = Sandbox::new("trash");
    let target = sb.path("work/cache");
    fs::create_dir_all(&target).unwrap();
    fs::write(target.join("a.bin"), b"recycle me").unwrap();
    let cat = sb.catalog();
    let root = PathBuf::from(r"C:\");
    let before = bin_stats(&root).expect("Recycle Bin query");
    let res = clean::clean(&[item(&target, "fake.cache", 10)], &cat, &CleanOptions { trash: true, ..opts() });
    assert_eq!(res.results[0].status, "cleaned", "{:?}", res.results[0]);
    assert!(!target.exists());
    let after = bin_stats(&root).expect("Recycle Bin query");
    assert!(
        after.0 > before.0 && after.1 > before.1,
        "the item must be in the Recycle Bin (items {} -> {}, bytes {} -> {})",
        before.0,
        after.0,
        before.1,
        after.1
    );
}

fn make_junction(link: &Path, target: &Path) -> bool {
    let mut c = std::process::Command::new(poo::util::cmd_exe());
    let line = format!(
        "/d /c mklink /J {} {}",
        poo::util::windows_batch_script_arg(&link.to_string_lossy()).unwrap(),
        poo::util::windows_batch_script_arg(&target.to_string_lossy()).unwrap()
    );
    c.raw_arg(line);
    c.stdout(std::process::Stdio::null()).stderr(std::process::Stdio::null()).status().is_ok_and(|s| s.success())
        && fs::symlink_metadata(link).is_ok()
}

fn bin_stats(root: &Path) -> Result<(i64, i64), String> {
    use windows::core::PCWSTR;
    use windows::Win32::UI::Shell::{SHQueryRecycleBinW, SHQUERYRBINFO};
    let wide: Vec<u16> = root.as_os_str().encode_wide().chain(std::iter::once(0)).collect();
    let mut info = SHQUERYRBINFO {
        cbSize: std::mem::size_of::<SHQUERYRBINFO>() as u32,
        i64Size: 0,
        i64NumItems: 0,
    };
    unsafe { SHQueryRecycleBinW(PCWSTR(wide.as_ptr()), &mut info) }.map_err(|e| e.to_string())?;
    Ok((info.i64NumItems, info.i64Size))
}
