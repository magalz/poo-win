#![cfg(windows)]

use poo::delete::{self, Staging};
use std::ffi::OsString;
use std::fs::{self, OpenOptions};
use std::os::windows::ffi::OsStrExt;
use std::os::windows::fs::{MetadataExt, OpenOptionsExt};
use std::os::windows::process::CommandExt;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Mutex, MutexGuard};
use windows_sys::Win32::Foundation::INVALID_HANDLE_VALUE;
use windows_sys::Win32::Storage::FileSystem::{
    CreateFileW, MoveFileExW, FILE_READ_ATTRIBUTES, FILE_SHARE_DELETE, FILE_SHARE_READ, FILE_SHARE_WRITE,
    OPEN_EXISTING,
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
            "poo-win-delete-{}-{}-{}",
            std::process::id(),
            name,
            COUNTER.fetch_add(1, Ordering::Relaxed)
        ));
        force_remove(&base);
        fs::create_dir_all(&base).unwrap();
        let keys = [
            "POO_HOME",
            "POO_STATE_DIR",
            "POO_CONFIG_DIR",
            "POO_CANCEL_FILE",
            "POO_CLEAN_ONLY_UNDER",
            "POO_NO_TELEMETRY",
            "POO_READ_ONLY",
        ];
        let old: Vec<_> = keys.iter().map(|k| (*k, std::env::var_os(k))).collect();
        std::env::set_var("POO_HOME", base.join("poo-home"));
        std::env::remove_var("POO_STATE_DIR");
        std::env::remove_var("POO_CONFIG_DIR");
        std::env::remove_var("POO_CANCEL_FILE");
        std::env::remove_var("POO_CLEAN_ONLY_UNDER");
        std::env::set_var("POO_NO_TELEMETRY", "1");
        std::env::remove_var("POO_READ_ONLY");
        Self { _lock: lock, old, base }
    }

    fn path(&self, rel: &str) -> PathBuf {
        self.base.join(rel)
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

fn make_junction(link: &Path, target: &Path) {
    let line = format!("mklink /J \"{}\" \"{}\"", link.display(), target.display());
    let out = Command::new("cmd").arg("/C").raw_arg(line).output().expect("run cmd mklink /J");
    assert!(
        out.status.success(),
        "mklink /J failed: {}{}",
        String::from_utf8_lossy(&out.stdout),
        String::from_utf8_lossy(&out.stderr)
    );
}

fn path_len(p: &Path) -> usize {
    p.as_os_str().encode_wide().count()
}

fn long_path_exact(base: &Path, total: usize, leaf_prefix: &str) -> PathBuf {
    let mut parent = base.to_path_buf();
    let mut i = 0u32;
    while path_len(&parent) + 1 + 80 < total {
        parent.push(format!("dir-{i:03}-{}", "x".repeat(35)));
        i += 1;
    }
    let leaf_len = total - path_len(&parent) - 1;
    assert!(leaf_len >= leaf_prefix.len(), "long path leaf too short: {leaf_len}");
    let leaf = format!("{leaf_prefix}{}", "y".repeat(leaf_len - leaf_prefix.len()));
    let path = parent.join(leaf);
    assert_eq!(path_len(&path), total, "{path:?}");
    path
}

fn staging_dirs() -> Vec<PathBuf> {
    let Ok(rd) = fs::read_dir(delete::graveyard()) else { return vec![] };
    rd.flatten()
        .filter(|e| e.file_name().to_string_lossy().starts_with(".staging-"))
        .map(|e| e.path())
        .collect()
}

fn dead_pid() -> u32 {
    let mut child = Command::new("cmd").args(["/C", "exit", "0"]).spawn().unwrap();
    let pid = child.id();
    let _ = child.wait();
    drop(child);
    pid
}

#[test]
fn erase_removes_tree_counts_and_keeps_parent() {
    let sb = Sandbox::new("erase-tree");
    let parent = sb.path("parent");
    let root = parent.join("tree");
    fs::create_dir_all(root.join("a/b")).unwrap();
    fs::create_dir_all(root.join("empty")).unwrap();
    fs::write(root.join("f1.txt"), b"hello").unwrap();
    fs::write(root.join("a/f2.txt"), vec![0u8; 8192]).unwrap();
    let ro = root.join("a/b/readonly.txt");
    fs::write(&ro, b"locked").unwrap();
    let mut perms = fs::metadata(&ro).unwrap().permissions();
    perms.set_readonly(true);
    fs::set_permissions(&ro, perms).unwrap();
    let ro_dir = root.join("readonly-dir");
    fs::create_dir_all(&ro_dir).unwrap();
    fs::write(ro_dir.join("inside.txt"), b"inside").unwrap();
    let mut perms = fs::metadata(&ro_dir).unwrap().permissions();
    perms.set_readonly(true);
    fs::set_permissions(&ro_dir, perms).unwrap();

    let e = delete::erase(&root, true).unwrap();
    assert!(!root.exists());
    assert!(parent.exists(), "parent remains");
    assert_eq!(e.files, 4, "{e:?}");
    assert_eq!(e.dirs, 5, "{e:?}");
    assert!(e.bytes > 0, "{e:?}");

    let single = parent.join("single.txt");
    fs::write(&single, b"abc").unwrap();
    let e = delete::erase(&single, false).unwrap();
    assert_eq!(e, delete::Erased { files: 1, dirs: 0, bytes: 0 });
    assert!(!single.exists());

    assert_eq!(delete::erase(&parent.join("nothing"), false), Ok(Default::default()));
    assert_eq!(delete::erase(&sb.path("missing-parent/x"), false), Ok(Default::default()));
}

#[test]
fn junction_inside_tree_is_removed_as_link_only() {
    let sb = Sandbox::new("junction");
    let outside = sb.path("outside");
    fs::create_dir_all(outside.join("sub")).unwrap();
    fs::write(outside.join("keep.txt"), b"keep").unwrap();
    fs::write(outside.join("sub/also.txt"), b"also").unwrap();

    let root = sb.path("parent/tree");
    fs::create_dir_all(root.join("inside")).unwrap();
    fs::write(root.join("top.txt"), b"top").unwrap();
    fs::write(root.join("inside/nested.txt"), b"nested").unwrap();
    let link = root.join("link");
    make_junction(&link, &outside);

    let e = delete::erase(&root, true).unwrap();
    assert!(!root.exists());
    assert!(fs::symlink_metadata(&link).is_err(), "link entry removed");
    assert_eq!(e.files, 3, "{e:?}");
    assert_eq!(e.dirs, 2, "{e:?}");
    assert_eq!(fs::read_to_string(outside.join("keep.txt")).unwrap(), "keep");
    assert_eq!(fs::read_to_string(outside.join("sub/also.txt")).unwrap(), "also");
}

#[test]
fn top_level_reparse_is_refused() {
    let sb = Sandbox::new("reparse-root");
    let outside = sb.path("outside");
    fs::create_dir_all(&outside).unwrap();
    fs::write(outside.join("keep.txt"), b"keep").unwrap();
    let link = sb.path("link");
    make_junction(&link, &outside);
    let err = delete::erase(&link, true).unwrap_err();
    assert!(err.contains("reparse"), "{err}");
    assert!(fs::symlink_metadata(&link).is_ok(), "link must remain");
    assert_eq!(fs::read_to_string(outside.join("keep.txt")).unwrap(), "keep");
}

#[test]
fn open_file_without_share_delete_fails_item_and_cleans_siblings() {
    let sb = Sandbox::new("sharing");
    let root = sb.path("parent/tree");
    fs::create_dir_all(root.join("sub")).unwrap();
    let locked = root.join("locked.txt");
    let sibling = root.join("sibling.txt");
    let other = root.join("sub/other.txt");
    fs::write(&locked, b"locked").unwrap();
    fs::write(&sibling, b"sib").unwrap();
    fs::write(&other, b"other").unwrap();
    let held = OpenOptions::new().read(true).share_mode(3).open(&locked).unwrap();

    let err = delete::erase(&root, false).unwrap_err();
    assert!(err.contains("could not erase"), "{err}");
    assert!(locked.exists(), "held file remains");
    assert!(!sibling.exists(), "sibling cleaned");
    assert!(!other.exists(), "sibling in subfolder cleaned");
    assert!(root.exists(), "failed item remains");

    drop(held);
    let e = delete::erase(&root, false).unwrap();
    assert!(!root.exists());
    assert_eq!(e.files, 1, "{e:?}");
    assert_eq!(e.dirs, 1, "{e:?}");
}

#[test]
fn bury_then_reap_and_failed_entries_stay() {
    let sb = Sandbox::new("bury-reap");
    let folder = sb.path("parent/folder");
    fs::create_dir_all(folder.join("sub")).unwrap();
    fs::write(folder.join("a.bin"), vec![0u8; 4096]).unwrap();
    fs::write(folder.join("sub/b.bin"), vec![0u8; 8192]).unwrap();
    let grave = delete::bury(&folder, Some(12345)).unwrap();
    assert!(!folder.exists());
    assert!(grave.starts_with(delete::graveyard()));
    assert!(grave.exists());
    assert_eq!(delete::pending(), vec![grave.clone()]);

    let measured = sb.path("parent/measured");
    fs::create_dir_all(&measured).unwrap();
    fs::write(measured.join("c.bin"), vec![0u8; 4096]).unwrap();
    delete::bury(&measured, None).unwrap();
    assert_eq!(delete::pending().len(), 2);

    let freed = poo::clean::empty_graveyard();
    assert!(freed > 12345, "{freed}");
    assert!(delete::pending().is_empty());

    let held_folder = sb.path("parent/held");
    fs::create_dir_all(&held_folder).unwrap();
    fs::write(held_folder.join("locked.bin"), b"x").unwrap();
    let grave2 = delete::bury(&held_folder, Some(777)).unwrap();
    let held = OpenOptions::new().read(true).share_mode(3).open(grave2.join("locked.bin")).unwrap();
    let r = delete::reap();
    assert_eq!(r.entries, 0, "{r:?}");
    assert_eq!(r.failed, 1, "{r:?}");
    assert_eq!(r.freed, 0, "{r:?}");
    assert!(grave2.exists(), "failed entry stays for later");
    assert!(delete::pending().contains(&grave2));

    drop(held);
    let r = delete::reap();
    assert_eq!(r.failed, 0, "{r:?}");
    assert_eq!(r.entries, 1, "{r:?}");
    assert_eq!(r.freed, 777, "{r:?}");
    assert!(delete::pending().is_empty());
}

#[test]
fn concurrent_reapers_take_turns_without_fighting() {
    let sb = Sandbox::new("reap-race");
    let mut expected = 0;
    for (i, bytes) in [(0, 100), (1, 200)] {
        let d = sb.path(&format!("work/d{i}"));
        fs::create_dir_all(&d).unwrap();
        fs::write(d.join("f"), b"x").unwrap();
        delete::bury(&d, Some(bytes)).unwrap();
        expected += bytes;
    }
    let a = std::thread::spawn(delete::reap);
    let b = std::thread::spawn(delete::reap);
    let a = a.join().unwrap();
    let b = b.join().unwrap();
    assert_eq!(a.entries + b.entries, 2, "{a:?} {b:?}");
    assert_eq!(a.failed + b.failed, 0);
    assert_eq!(a.freed + b.freed, expected);
    assert!(delete::pending().is_empty());
}

#[test]
fn staging_moves_undoes_commits_and_recovers() {
    let sb = Sandbox::new("staging");
    let a = sb.path("work/a");
    let b = sb.path("work/b");
    fs::create_dir_all(a.join("sub")).unwrap();
    fs::write(a.join("sub/f"), b"a").unwrap();
    fs::create_dir_all(&b).unwrap();
    fs::write(b.join("g"), b"b").unwrap();

    let mut s = Staging::new(&sb.path("work/wt")).unwrap();
    assert!(s.is_empty());
    s.take(&a).unwrap();
    assert!(!a.exists());
    assert!(!s.is_empty());
    s.undo().unwrap();
    assert_eq!(fs::read_to_string(a.join("sub/f")).unwrap(), "a");
    assert!(b.exists());
    assert!(staging_dirs().is_empty(), "no partial staging after undo");

    let mut s = Staging::new(&sb.path("work/wt")).unwrap();
    s.take(&a).unwrap();
    s.take(&b).unwrap();
    let grave = s.commit(Some(999)).unwrap();
    assert!(!a.exists() && !b.exists());
    assert!(!grave.file_name().unwrap().to_string_lossy().starts_with('.'));
    assert!(staging_dirs().is_empty(), "no partial staging after commit");
    assert_eq!(delete::pending(), vec![grave]);
    let r = delete::reap();
    assert_eq!(r.freed, 999);
    assert_eq!(r.entries, 1);
    assert_eq!(r.failed, 0);

    let holder = sb.path("work/holder");
    fs::create_dir_all(&holder).unwrap();
    let e1 = holder.join("e1");
    let e2 = holder.join("e2");
    fs::create_dir_all(&e1).unwrap();
    fs::write(e1.join("f"), b"1").unwrap();
    fs::write(&e2, b"2").unwrap();
    let mut g = Staging::grave(&holder, Some(500)).unwrap();
    g.take(&e1).unwrap();
    g.take(&e2).unwrap();
    assert!(!e1.exists() && !e2.exists());
    let buried = g.commit(None).unwrap();
    assert_eq!(delete::pending(), vec![buried]);
    let r = delete::reap();
    assert_eq!(r.freed, 500);
    assert_eq!(r.entries, 1);
    assert_eq!(r.failed, 0);

    let kept = sb.path("dev/wt/node_modules");
    let gone = sb.path("dev/removed/node_modules");
    fs::create_dir_all(kept.join("pkg")).unwrap();
    fs::write(kept.join("pkg/index.js"), b"1").unwrap();
    fs::create_dir_all(gone.join("pkg")).unwrap();
    fs::write(gone.join("pkg/index.js"), b"2").unwrap();
    let mut s = Staging::new(&sb.path("dev/wt")).unwrap();
    s.take(&kept).unwrap();
    s.take(&gone).unwrap();
    assert!(!kept.exists() && !gone.exists());
    std::mem::forget(s);
    fs::remove_dir(sb.path("dev/removed")).unwrap();

    let dirs = staging_dirs();
    assert_eq!(dirs.len(), 1);
    assert_eq!(delete::recover_staging().restored, 0);
    assert!(delete::staging_leftovers().is_empty());
    assert!(!kept.exists());

    let manifest = dirs[0].join("poo-staging.json");
    let mut m: serde_json::Value = serde_json::from_slice(&fs::read(&manifest).unwrap()).unwrap();
    m["pid"] = dead_pid().into();
    fs::write(&manifest, serde_json::to_vec(&m).unwrap()).unwrap();
    assert_eq!(delete::staging_leftovers(), dirs);
    let rec = delete::recover_staging();
    assert_eq!(rec.restored, 1, "still-present worktree restored");
    assert_eq!(rec.buried, 1, "removed worktree buried");
    assert_eq!(fs::read_to_string(kept.join("pkg/index.js")).unwrap(), "1");
    assert!(!sb.path("dev/removed").exists());
    assert!(staging_dirs().is_empty(), "staging folder cleaned up");
    assert_eq!(delete::pending().len(), 1, "buried folder waits for reaper");
    let r = delete::reap();
    assert_eq!(r.entries, 1);
    assert_eq!(r.failed, 0);
    assert!(delete::pending().is_empty());

    let odd = delete::graveyard().join(".staging-odd");
    fs::create_dir_all(odd.join("0")).unwrap();
    let r = delete::reap();
    assert_eq!(r.entries, 0);
    assert_eq!(r.failed, 0);
    assert!(odd.join("0").exists(), "staging without manifest is left alone");
    assert_eq!(delete::staging_leftovers(), vec![odd]);
}

#[test]
fn spawn_reaper_is_gated_for_non_poo_binaries() {
    let sb = Sandbox::new("spawn");
    assert!(!delete::spawn_reaper());
    let folder = sb.path("work/folder");
    fs::create_dir_all(&folder).unwrap();
    fs::write(folder.join("f"), b"x").unwrap();
    delete::bury(&folder, Some(1)).unwrap();
    assert!(!delete::spawn_reaper(), "test harness must never spawn a reaper");
}

#[test]
fn open_directory_without_share_delete_fails_item_and_cleans_siblings() {
    let sb = Sandbox::new("dir-sharing");
    let root = sb.path("parent/tree");
    let locked_dir = root.join("locked-dir");
    let sibling = root.join("sibling.txt");
    let other_dir = root.join("other-dir");
    fs::create_dir_all(&locked_dir).unwrap();
    fs::create_dir_all(&other_dir).unwrap();
    fs::write(locked_dir.join("inside.txt"), b"locked").unwrap();
    fs::write(&sibling, b"sib").unwrap();
    fs::write(other_dir.join("other.txt"), b"other").unwrap();
    let held = OpenOptions::new()
        .read(true)
        .share_mode(3)
        .custom_flags(0x0200_0000)
        .open(&locked_dir)
        .expect("open directory handle without FILE_SHARE_DELETE");

    let err = delete::erase(&root, false).unwrap_err();
    assert!(err.contains("could not erase"), "{err}");
    assert!(locked_dir.join("inside.txt").exists(), "directory behind held handle remains");
    assert!(!sibling.exists(), "sibling cleaned");
    assert!(!other_dir.exists(), "other sibling folder cleaned");
    assert!(root.exists(), "failed item remains");

    drop(held);
    let e = delete::erase(&root, false).unwrap();
    assert!(!root.exists());
    assert_eq!(e.files, 1, "{e:?}");
    assert_eq!(e.dirs, 2, "{e:?}");
}

#[test]
fn bury_refuses_top_level_reparse() {
    let sb = Sandbox::new("bury-reparse");
    let outside = sb.path("outside");
    fs::create_dir_all(&outside).unwrap();
    fs::write(outside.join("keep.txt"), b"keep").unwrap();
    let link = sb.path("parent/link");
    fs::create_dir_all(link.parent().unwrap()).unwrap();
    make_junction(&link, &outside);

    let err = delete::bury(&link, None).unwrap_err();
    assert!(err.to_string().contains("reparse"), "{err}");
    assert!(fs::symlink_metadata(&link).is_ok(), "link remains");
    assert_eq!(fs::read_to_string(outside.join("keep.txt")).unwrap(), "keep");
    assert!(delete::pending().is_empty(), "nothing was moved into the graveyard");
}

#[test]
fn malformed_staging_manifest_names_are_rejected_by_recover() {
    let sb = Sandbox::new("bad-manifest");
    let restore_parent = sb.path("restore");
    fs::create_dir_all(&restore_parent).unwrap();
    let victim = delete::graveyard().join("victim");
    fs::create_dir_all(victim.join("inner")).unwrap();
    fs::write(victim.join("inner/data"), b"keep").unwrap();
    let from = restore_parent.join("victim");
    let staging = delete::graveyard().join(".staging-malformed");
    fs::create_dir_all(&staging).unwrap();
    let manifest = staging.join("poo-staging.json");
    let bad = serde_json::json!({
        "pid": dead_pid(),
        "moved": [
            [from.to_string_lossy(), "../victim"],
            [restore_parent.join("x").to_string_lossy(), r"..\victim"],
            [restore_parent.join("y").to_string_lossy(), ".."],
            [restore_parent.join("z").to_string_lossy(), "sub/evil"],
            [restore_parent.join("empty").to_string_lossy(), ""],
        ],
    });
    fs::write(&manifest, serde_json::to_vec(&bad).unwrap()).unwrap();

    let rec = delete::recover_staging();
    assert_eq!(rec.restored, 0);
    assert_eq!(rec.buried, 0);
    assert_eq!(fs::read_to_string(victim.join("inner/data")).unwrap(), "keep");
    assert!(!from.exists());
    assert!(!restore_parent.join("x").exists());
    assert!(!restore_parent.join("y").exists());
    assert!(!restore_parent.join("z").exists());
    assert!(!restore_parent.join("empty").exists());
    assert!(staging_dirs().is_empty());
}

#[test]
fn interrupted_take_manifest_leaves_source_and_cleans_up() {
    let sb = Sandbox::new("interrupted-take");
    let outside = sb.path("outside");
    fs::create_dir_all(&outside).unwrap();
    fs::write(outside.join("keep.txt"), b"keep").unwrap();
    let wt = sb.path("worktree");
    fs::create_dir_all(&wt).unwrap();
    let link = wt.join("link");
    make_junction(&link, &outside);

    let mut s = Staging::new(&wt).unwrap();
    let err = s.take(&link).unwrap_err();
    assert!(err.to_string().contains("reparse"), "{err}");
    assert!(s.is_empty());
    assert!(fs::symlink_metadata(&link).is_ok());
    let dirs = staging_dirs();
    assert_eq!(dirs.len(), 1);
    let manifest = dirs[0].join("poo-staging.json");
    let mut m: serde_json::Value = serde_json::from_slice(&fs::read(&manifest).unwrap()).unwrap();
    assert_eq!(m["moved"].as_array().unwrap().len(), 1, "manifest was written before the move: {m}");
    assert!(!dirs[0].join("0").exists(), "the interrupted move never happened");
    m["pid"] = dead_pid().into();
    fs::write(&manifest, serde_json::to_vec(&m).unwrap()).unwrap();
    std::mem::forget(s);

    let rec = delete::recover_staging();
    assert_eq!(rec.restored, 0);
    assert_eq!(rec.buried, 0);
    assert!(fs::symlink_metadata(&link).is_ok(), "source stays untouched");
    assert_eq!(fs::read_to_string(outside.join("keep.txt")).unwrap(), "keep");
    assert!(staging_dirs().is_empty());
    assert!(delete::pending().is_empty());
}

#[test]
fn graveyard_failure_leaves_source_intact() {
    let sb = Sandbox::new("bury-failure");
    let folder = sb.path("work/folder");
    fs::create_dir_all(folder.join("sub")).unwrap();
    fs::write(folder.join("keep.txt"), b"keep").unwrap();
    let blocker = sb.path("blocker");
    fs::write(&blocker, b"not a folder").unwrap();
    std::env::set_var("POO_STATE_DIR", blocker.join("state"));

    let err = delete::bury(&folder, Some(10)).unwrap_err();
    assert!(err.raw_os_error().is_some(), "{err:?}");
    assert_eq!(fs::read_to_string(folder.join("keep.txt")).unwrap(), "keep");
    assert!(folder.join("sub").exists(), "source tree untouched");
    assert!(Staging::new(&sb.path("work")).is_err());
    assert_eq!(fs::read_to_string(folder.join("keep.txt")).unwrap(), "keep");

    std::env::remove_var("POO_STATE_DIR");
    let grave = delete::bury(&folder, Some(10)).unwrap();
    assert!(!folder.exists());
    let r = delete::reap();
    assert_eq!(r.entries, 1, "{r:?}");
    assert_eq!(r.freed, 10, "{r:?}");
    assert!(delete::pending().is_empty());
    assert!(!grave.exists());
}

#[test]
fn long_paths_work_for_erase_bury_reap_and_staging() {
    let sb = Sandbox::new("long");
    let long_dir = long_path_exact(&sb.base, 320, "longdir");
    fs::create_dir_all(&long_dir).unwrap();
    assert!(path_len(&long_dir) > 260);
    std::env::set_var("POO_STATE_DIR", long_dir.join("state"));

    let raw_file = long_path_exact(&sb.base, 406, "raw");
    fs::create_dir_all(raw_file.parent().unwrap()).unwrap();
    fs::write(&raw_file, b"raw").unwrap();
    assert_eq!(fs::read(&raw_file).unwrap(), b"raw");
    let raw_wide: Vec<u16> = raw_file.as_os_str().encode_wide().chain(Some(0)).collect();
    let h = unsafe {
        CreateFileW(
            raw_wide.as_ptr(),
            FILE_READ_ATTRIBUTES,
            FILE_SHARE_READ | FILE_SHARE_WRITE | FILE_SHARE_DELETE,
            std::ptr::null(),
            OPEN_EXISTING,
            0,
            std::ptr::null_mut(),
        )
    };
    assert_eq!(h, INVALID_HANDLE_VALUE, "raw CreateFileW accepted a 406-char path");
    assert!(std::io::Error::last_os_error().raw_os_error().is_some());
    let raw_moved = raw_file.parent().unwrap().join("moved-raw");
    let moved_wide: Vec<u16> = raw_moved.as_os_str().encode_wide().chain(Some(0)).collect();
    assert_eq!(
        unsafe { MoveFileExW(raw_wide.as_ptr(), moved_wide.as_ptr(), 0) },
        0,
        "raw MoveFileExW accepted a 406-char path"
    );
    assert!(std::io::Error::last_os_error().raw_os_error().is_some());
    assert!(raw_file.exists());

    let e = delete::erase(&raw_file, true).unwrap();
    assert_eq!(e.files, 1, "{e:?}");
    assert!(!raw_file.exists());

    let folder = long_dir.join("buried");
    fs::create_dir_all(folder.join("sub")).unwrap();
    fs::write(folder.join("f"), vec![0u8; 128]).unwrap();
    let grave = delete::bury(&folder, Some(4242)).unwrap();
    assert!(!folder.exists());
    assert!(grave.exists() && path_len(&grave) > 260, "{grave:?}");
    assert_eq!(delete::pending(), vec![grave]);
    let r = delete::reap();
    assert_eq!(r.entries, 1, "{r:?}");
    assert_eq!(r.failed, 0, "{r:?}");
    assert_eq!(r.freed, 4242, "{r:?}");
    assert!(delete::pending().is_empty());

    let tree = long_dir.join("tree");
    fs::create_dir_all(tree.join("a/b")).unwrap();
    fs::write(tree.join("a/f1"), b"1").unwrap();
    fs::write(tree.join("a/b/f2"), b"2").unwrap();
    let e = delete::erase(&tree, true).unwrap();
    assert!(!tree.exists());
    assert_eq!(e.files, 2, "{e:?}");
    assert_eq!(e.dirs, 3, "{e:?}");

    let staged = long_dir.join("staged");
    fs::create_dir_all(&staged).unwrap();
    fs::write(staged.join("g"), b"g").unwrap();
    let mut s = Staging::new(&long_dir).unwrap();
    s.take(&staged).unwrap();
    assert!(!staged.exists());
    let grave = s.commit(Some(77)).unwrap();
    assert!(grave.exists());
    let r = delete::reap();
    assert_eq!(r.entries, 1, "{r:?}");
    assert_eq!(r.freed, 77, "{r:?}");
    assert_eq!(r.failed, 0, "{r:?}");

    let wt = long_dir.join("worktree");
    let node_modules = wt.join("node_modules");
    fs::create_dir_all(node_modules.join("pkg")).unwrap();
    fs::write(node_modules.join("pkg/index.js"), b"1").unwrap();
    let mut s = Staging::new(&wt).unwrap();
    s.take(&node_modules).unwrap();
    assert!(!node_modules.exists());
    std::mem::forget(s);
    let dirs = staging_dirs();
    assert_eq!(dirs.len(), 1);
    let manifest = dirs[0].join("poo-staging.json");
    let mut m: serde_json::Value = serde_json::from_slice(&fs::read(&manifest).unwrap()).unwrap();
    m["pid"] = dead_pid().into();
    fs::write(&manifest, serde_json::to_vec(&m).unwrap()).unwrap();
    let rec = delete::recover_staging();
    assert_eq!(rec.restored, 1, "long-path worktree folder must be restored");
    assert_eq!(rec.buried, 0, "recovery must not bury a folder when the restore path is long");
    assert_eq!(fs::read_to_string(node_modules.join("pkg/index.js")).unwrap(), "1");
    assert!(delete::pending().is_empty());
    assert!(staging_dirs().is_empty());
}
