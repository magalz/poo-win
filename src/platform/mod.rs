//! Platform-specific primitives for the portable engine.

use std::path::PathBuf;
use std::process::ExitStatus;

/// Portable metadata used for sizing, sorting and identity checks.
#[derive(Debug, Clone, Copy, Default)]
pub struct FileMeta {
    pub alloc: u64,
    pub mtime: i64,
    pub mtime_nsec: i64,
    pub dev: u64,
    pub ino: u64,
    pub nlink: u64,
}

pub enum WaitOutcome {
    Exited(ExitStatus),
    TimedOut,
    Failed(String),
}

#[cfg(unix)]
mod unix;
#[cfg(unix)]
pub use unix::*;

#[cfg(windows)]
mod windows;
#[cfg(windows)]
pub use windows::*;

/// A path that cannot exist, used when an environment token cannot be resolved.
#[cfg(windows)]
pub(crate) fn unresolved_path(rest: &str) -> PathBuf {
    let mut s = std::ffi::OsString::from(r"\\.\poo-unresolved-env-token");
    s.push(rest);
    PathBuf::from(s)
}

#[cfg(windows)]
pub(crate) fn join_prefix(base: PathBuf, rest: &str) -> PathBuf {
    let mut s = base.into_os_string();
    s.push(rest);
    PathBuf::from(s)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn temp_dir(name: &str) -> PathBuf {
        let d = std::env::temp_dir().join(format!("poo-platform-{}-{}", name, std::process::id()));
        let _ = std::fs::remove_dir_all(&d);
        std::fs::create_dir_all(&d).unwrap();
        d
    }

    #[test]
    fn file_identity_is_stable_across_paths_and_differs_between_files() {
        let d = temp_dir("identity");
        let a = d.join("a.txt");
        let b = d.join("b.txt");
        std::fs::write(&a, b"one").unwrap();
        std::fs::write(&b, b"two").unwrap();
        let md = std::fs::symlink_metadata(&a).unwrap();
        let ma = file_meta(&a, &md);
        let mb = file_meta(&b, &std::fs::symlink_metadata(&b).unwrap());
        assert!(ma.ino != 0 || ma.dev != 0, "identity should be available");
        assert!(ma.ino != mb.ino || ma.dev != mb.dev);
        let link = d.join("link.txt");
        if std::fs::hard_link(&a, &link).is_ok() {
            let ml = file_meta(&link, &std::fs::symlink_metadata(&link).unwrap());
            assert_eq!((ma.dev, ma.ino), (ml.dev, ml.ino));
            assert!(ml.nlink >= 2);
        }
        std::fs::remove_dir_all(&d).unwrap();
    }

    #[test]
    fn disk_space_reports_capacity_for_temp_dir() {
        let d = temp_dir("disk");
        let (total, free) = disk_space(&d).expect("disk space");
        assert!(total > 0);
        assert!(free <= total);
        assert!(free > 0);
        std::fs::remove_dir_all(&d).unwrap();
    }

    #[cfg(windows)]
    #[test]
    fn windows_home_uses_userprofile_and_never_slash() {
        let get = |k: &str| (k == "USERPROFILE").then(|| std::ffi::OsString::from(r"C:\Users\me"));
        assert_eq!(home_from(&get), PathBuf::from(r"C:\Users\me"));
        let none = |_: &str| None;
        let fallback = home_from(&none);
        assert_ne!(fallback, PathBuf::from("/"));
        assert!(fallback.is_absolute(), "{fallback:?}");
    }

    #[test]
    fn symlink_metadata_is_not_followed_for_sizing() {
        let d = temp_dir("symlink");
        let target = d.join("target.bin");
        std::fs::write(&target, vec![0u8; 8192]).unwrap();
        let link = d.join("link");
        #[cfg(unix)]
        let made = std::os::unix::fs::symlink(&target, &link).is_ok();
        #[cfg(windows)]
        let made = std::os::windows::fs::symlink_file(&target, &link).is_ok();
        if made {
            let md = std::fs::symlink_metadata(&link).unwrap();
            assert!(md.file_type().is_symlink());
            let fm = file_meta(&link, &md);
            assert!(fm.alloc < 8192, "symlink should not report its target's size");
        }
        std::fs::remove_dir_all(&d).unwrap();
    }

    #[cfg(windows)]
    #[test]
    fn windows_backup_folder_acl_runs() {
        let d = temp_dir("acl");
        restrict_dir_to_current_user(&d).unwrap();
        let root = std::env::var_os("SystemRoot").unwrap_or_else(|| r"C:\Windows".into());
        let icacls = PathBuf::from(root).join("System32").join("icacls.exe");
        let out = std::process::Command::new(icacls).arg(&d).output().unwrap();
        assert!(out.status.success(), "{}", String::from_utf8_lossy(&out.stderr));
        assert!(
            !String::from_utf8_lossy(&out.stdout).contains("(I)"),
            "inherited ACEs remain: {}",
            String::from_utf8_lossy(&out.stdout)
        );
        std::fs::remove_dir_all(&d).unwrap();
    }

}
