use super::{FileMeta, WaitOutcome};
use std::borrow::Cow;
use std::ffi::{OsStr, OsString};
use std::fs::Metadata;
use std::os::unix::ffi::{OsStrExt, OsStringExt};
use std::os::unix::fs::MetadataExt;
use std::os::unix::io::AsRawFd;
use std::os::unix::process::CommandExt;
use std::path::{Path, PathBuf};
use std::process::{Child, Command, ExitStatus};
use std::time::{Duration, Instant};

pub fn home() -> PathBuf {
    home_from(&|k| std::env::var_os(k))
}

pub fn home_from(get: &dyn Fn(&str) -> Option<OsString>) -> PathBuf {
    get("HOME").map(PathBuf::from).unwrap_or_else(|| PathBuf::from("/"))
}

pub fn is_tty(fd: i32) -> bool {
    unsafe { libc::isatty(fd) == 1 }
}

pub fn stdin_is_pipe() -> bool {
    let mut st: libc::stat = unsafe { std::mem::zeroed() };
    unsafe { libc::fstat(0, &mut st) == 0 && (st.st_mode & libc::S_IFMT) == libc::S_IFIFO }
}

pub fn parent_pid() -> u32 {
    unsafe { libc::getppid() as u32 }
}

pub fn parent_exited(parent: u32) -> bool {
    parent != 1 && unsafe { libc::getppid() as u32 } == 1
}

pub fn local_hms(secs: i64) -> (u32, u32, u32) {
    let t = secs as libc::time_t;
    let mut tm: libc::tm = unsafe { std::mem::zeroed() };
    unsafe { libc::localtime_r(&t, &mut tm) };
    (tm.tm_hour as u32, tm.tm_min as u32, tm.tm_sec as u32)
}

pub fn file_meta(_path: &Path, md: &Metadata) -> FileMeta {
    let (mtime, mtime_nsec) = mtime_pair(md);
    FileMeta {
        alloc: md.blocks().saturating_mul(512),
        mtime,
        mtime_nsec,
        dev: md.dev(),
        ino: md.ino(),
        nlink: md.nlink(),
    }
}

pub fn mtime_pair(md: &Metadata) -> (i64, i64) {
    (md.mtime(), md.mtime_nsec())
}

pub fn disk_space(path: &Path) -> Option<(u64, u64)> {
    use std::ffi::CString;
    let c = CString::new(path.as_os_str().to_string_lossy().as_bytes()).ok()?;
    let mut s: libc::statfs = unsafe { std::mem::zeroed() };
    if unsafe { libc::statfs(c.as_ptr(), &mut s) } != 0 {
        return None;
    }
    let bsize = s.f_bsize as u64;
    let total = s.f_blocks as u64 * bsize;
    let free = s.f_bavail as u64 * bsize;
    Some((total, free))
}

pub fn os_from_bytes(bytes: &[u8]) -> OsString {
    OsString::from_vec(bytes.to_vec())
}

pub fn os_str_bytes(s: &OsStr) -> Cow<'_, [u8]> {
    Cow::Borrowed(s.as_bytes())
}

pub fn configure_capture(cmd: &mut Command) {
    cmd.process_group(0);
}

pub fn configure_detached(cmd: &mut Command) {
    cmd.process_group(0);
}

pub fn spawn_captured(command: &mut Command) -> std::io::Result<Child> {
    command.spawn()
}

pub fn wait_until(child: &mut Child, deadline: Instant) -> WaitOutcome {
    let pid = child.id();
    let (tx, rx) = std::sync::mpsc::channel();
    std::thread::spawn(move || {
        let mut info: libc::siginfo_t = unsafe { std::mem::zeroed() };
        loop {
            let r = unsafe { libc::waitid(libc::P_PID, pid as libc::id_t, &mut info, libc::WEXITED | libc::WNOWAIT) };
            if r == 0 {
                let _ = tx.send(true);
                return;
            }
            if std::io::Error::last_os_error().kind() != std::io::ErrorKind::Interrupted {
                let _ = tx.send(false);
                return;
            }
        }
    });
    let left = deadline.saturating_duration_since(Instant::now());
    match rx.recv_timeout(left) {
        Ok(true) => {}
        Ok(false) => loop {
            match child.try_wait() {
                Ok(Some(status)) => return WaitOutcome::Exited(status),
                Ok(None) if Instant::now() < deadline => std::thread::sleep(Duration::from_millis(5)),
                Ok(None) => {
                    stop_group(child);
                    return WaitOutcome::TimedOut;
                }
                Err(e) => {
                    stop_group(child);
                    return WaitOutcome::Failed(e.to_string());
                }
            }
        },
        Err(_) => {
            stop_group(child);
            let _ = rx.recv_timeout(Duration::from_secs(1));
            return WaitOutcome::TimedOut;
        }
    }
    match child.wait() {
        Ok(status) => WaitOutcome::Exited(status),
        Err(e) => {
            stop_group(child);
            WaitOutcome::Failed(e.to_string())
        }
    }
}

fn stop_group(child: &mut Child) {
    unsafe { libc::killpg(child.id() as libc::pid_t, libc::SIGKILL) };
    let _ = child.kill();
    let _ = child.wait();
}

pub fn release_group(_pid: u32) {}

pub fn kill_group(pid: u32) {
    unsafe { libc::killpg(pid as libc::pid_t, libc::SIGKILL) };
}

pub fn try_lock_exclusive(file: &std::fs::File) -> bool {
    unsafe { libc::flock(file.as_raw_fd(), libc::LOCK_EX | libc::LOCK_NB) == 0 }
}

pub fn open_url(url: &str) -> std::io::Result<bool> {
    Ok(Command::new("open").arg(url).status()?.success())
}

pub fn open_with(app: &str, path: &Path) -> std::io::Result<bool> {
    Ok(Command::new("open").args(["-a", app]).arg(path).status()?.success())
}

#[allow(dead_code)]
fn _exit_status(_: ExitStatus) {}
