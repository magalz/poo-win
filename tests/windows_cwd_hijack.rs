//! A tool planted in the current folder must not run: Windows resolves every program poo
//! starts by absolute path, and the built-ins come from the OS folders.
#![cfg(windows)]

use std::ffi::OsString;
use std::path::PathBuf;
use std::sync::atomic::{AtomicUsize, Ordering};

static COUNTER: AtomicUsize = AtomicUsize::new(0);

struct CwdGuard(PathBuf);

impl Drop for CwdGuard {
    fn drop(&mut self) {
        let _ = std::env::set_current_dir(&self.0);
    }
}

fn temp_dir(name: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!(
        "poo-cwd-hijack-{}-{}-{}",
        name,
        std::process::id(),
        COUNTER.fetch_add(1, Ordering::Relaxed)
    ));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    dir
}

#[test]
fn cwd_executables_are_never_resolved_or_run() {
    let root = temp_dir("main");
    let fake_dir = root.join("fake");
    let empty_path = root.join("empty");
    std::fs::create_dir_all(&fake_dir).unwrap();
    std::fs::create_dir_all(&empty_path).unwrap();
    std::fs::copy(poo::util::system_exe("cmd.exe"), fake_dir.join("git.exe")).unwrap();
    std::fs::copy(poo::util::system_exe("cmd.exe"), fake_dir.join("cmd.exe")).unwrap();

    let old = std::env::current_dir().unwrap();
    let _guard = CwdGuard(old);
    std::env::set_current_dir(&fake_dir).unwrap();

    let empty = OsString::from(empty_path.as_os_str());
    assert_eq!(
        poo::util::which_windows_in("git", &empty, ".COM;.EXE;.CMD", &[]),
        None,
        "a bare name is not looked up in the current folder"
    );
    assert_eq!(
        poo::util::which_windows_in("cmd", &empty, ".COM;.EXE;.CMD", &[]),
        None,
        "a built-in name is not looked up in the current folder"
    );
    let key = |p: &str| p.replace('/', "\\").trim_end_matches('\\').to_ascii_lowercase();
    let real_git = poo::util::which("git").expect("git on PATH");
    assert!(
        !key(&real_git.to_string_lossy()).starts_with(&key(&fake_dir.to_string_lossy())),
        "resolved git must not be the planted one: {}",
        real_git.display()
    );
    assert!(real_git.is_absolute(), "resolved tools are absolute: {}", real_git.display());

    let mut c = poo::util::build_command(&["git".into(), "--version".into()]).expect("build git command");
    let out = c.output().expect("run git");
    let text = String::from_utf8_lossy(&out.stdout);
    assert!(out.status.success(), "git --version failed: {}", text);
    assert!(text.to_lowercase().contains("git version"), "real git did not run: {}", text);
    assert!(!text.contains("Microsoft Windows"), "a planted executable ran: {}", text);

    for name in ["notepad.exe", "rundll32.exe", "cmd.exe"] {
        let p = poo::util::system_exe(name);
        assert!(p.is_absolute() && p.is_file(), "{} should be an absolute OS file: {}", name, p.display());
        assert!(!p.starts_with(&fake_dir), "{} resolved into the planted folder", name);
    }
    let explorer = poo::util::windows_exe("explorer.exe");
    assert!(explorer.is_absolute() && explorer.is_file(), "{}", explorer.display());
    let ps = poo::util::powershell_exe();
    assert!(ps.is_absolute() && ps.is_file(), "{}", ps.display());

    let log = root.join("explicit.txt");
    let script = root.join("explicit.cmd");
    let log_text = log.to_string_lossy().replace('%', "%%");
    std::fs::write(&script, format!("@echo off\r\necho explicit-ok>\"{}\"\r\n", log_text)).unwrap();
    let mut cmd = poo::util::build_command(&[script.to_string_lossy().into_owned(), "arg".into()]).expect("explicit path command");
    let status = cmd.status().expect("run explicit script");
    assert!(status.success());
    assert_eq!(std::fs::read_to_string(&log).unwrap().trim(), "explicit-ok");

    drop(_guard);
    let _ = std::fs::remove_dir_all(&root);
}

#[test]
fn shell_open_requests_keep_urls_and_paths_literal() {
    let url = "https://example.com/search?q=a&b=two words";
    let open = poo::platform::open_url_request(url);
    assert_eq!(open.verb, "open");
    assert_eq!(open.file, OsString::from(url));
    assert!(open.params.is_none(), "the URL is passed as the target, never through cmd");

    let path = PathBuf::from(r"C:\Users\me\My Files\a & b.txt");
    let with = poo::platform::open_with_request("notepad.exe", &path);
    assert_eq!(with.verb, "open");
    assert_eq!(with.file, OsString::from("notepad.exe"));
    assert_eq!(with.params, Some(path.as_os_str().to_os_string()));
    assert!(!path.to_string_lossy().contains('"'));
}
