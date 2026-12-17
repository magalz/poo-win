use super::{FileMeta, WaitOutcome};
use std::borrow::Cow;
use std::ffi::{c_void, OsStr, OsString};
use std::fs::Metadata;
use std::os::windows::ffi::OsStrExt;
use std::os::windows::io::AsRawHandle;
use std::os::windows::process::CommandExt;
use std::path::{Path, PathBuf};
use std::process::{Child, Command};
use std::time::{Duration, Instant};
use windows_sys::Win32::Foundation::{CloseHandle, FILETIME, INVALID_HANDLE_VALUE, SYSTEMTIME};
use windows_sys::Win32::Storage::FileSystem::{
    CreateFileW, FileStandardInfo, FileTimeToLocalFileTime, GetDiskFreeSpaceExW, GetFileInformationByHandle,
    GetFileInformationByHandleEx, GetFileType, LockFileEx, BY_HANDLE_FILE_INFORMATION, FILE_ATTRIBUTE_OFFLINE,
    FILE_ATTRIBUTE_RECALL_ON_DATA_ACCESS, FILE_ATTRIBUTE_RECALL_ON_OPEN, FILE_ATTRIBUTE_REPARSE_POINT,
    FILE_FLAG_BACKUP_SEMANTICS, FILE_FLAG_OPEN_REPARSE_POINT, FILE_READ_ATTRIBUTES, FILE_SHARE_DELETE,
    FILE_SHARE_READ, FILE_SHARE_WRITE, FILE_STANDARD_INFO, FILE_TYPE_PIPE, LOCKFILE_EXCLUSIVE_LOCK,
    LOCKFILE_FAIL_IMMEDIATELY, OPEN_EXISTING,
};
use windows_sys::Win32::System::Console::{
    GetConsoleMode, GetStdHandle, STD_ERROR_HANDLE, STD_INPUT_HANDLE, STD_OUTPUT_HANDLE,
};
use windows_sys::Win32::System::IO::OVERLAPPED;
use windows_sys::Win32::System::JobObjects::{AssignProcessToJobObject, CreateJobObjectW, TerminateJobObject};
use windows_sys::Win32::System::Threading::{
    OpenProcess, CREATE_NO_WINDOW, DETACHED_PROCESS, PROCESS_SET_QUOTA, PROCESS_TERMINATE,
};
use windows::core::PCWSTR;
use windows::Win32::UI::Shell::ShellExecuteW;
use windows::Win32::UI::WindowsAndMessaging::SW_SHOWNORMAL;
use windows_sys::Win32::System::Time::FileTimeToSystemTime;

pub fn home() -> PathBuf {
    home_from(&|k| std::env::var_os(k))
}

pub fn home_from(get: &dyn Fn(&str) -> Option<OsString>) -> PathBuf {
    if let Some(p) = get("USERPROFILE").filter(|p| !p.is_empty()) {
        return PathBuf::from(p);
    }
    if let (Some(drive), Some(path)) = (
        get("HOMEDRIVE").filter(|p| !p.is_empty()),
        get("HOMEPATH").filter(|p| !p.is_empty()),
    ) {
        let mut s = drive;
        s.push(path);
        if !s.is_empty() {
            return PathBuf::from(s);
        }
    }
    if let Some(p) = get("HOME").filter(|p| !p.is_empty()) {
        return PathBuf::from(p);
    }
    std::env::temp_dir()
}

pub fn is_tty(fd: i32) -> bool {
    let which = match fd {
        0 => STD_INPUT_HANDLE,
        1 => STD_OUTPUT_HANDLE,
        2 => STD_ERROR_HANDLE,
        _ => return false,
    };
    let h = unsafe { GetStdHandle(which) };
    if h.is_null() || h == INVALID_HANDLE_VALUE {
        return false;
    }
    let mut mode = 0u32;
    unsafe { GetConsoleMode(h, &mut mode) != 0 }
}

pub fn stdin_is_pipe() -> bool {
    let h = unsafe { GetStdHandle(STD_INPUT_HANDLE) };
    if h.is_null() || h == INVALID_HANDLE_VALUE {
        return false;
    }
    unsafe { GetFileType(h) == FILE_TYPE_PIPE }
}

pub fn parent_pid() -> u32 {
    0
}

pub fn parent_exited(_parent: u32) -> bool {
    false
}

pub fn local_hms(secs: i64) -> (u32, u32, u32) {
    let ticks = (secs.max(-11_644_473_600) + 11_644_473_600) as u64 * 10_000_000;
    let ft = FILETIME { dwLowDateTime: ticks as u32, dwHighDateTime: (ticks >> 32) as u32 };
    let mut local = FILETIME { dwLowDateTime: 0, dwHighDateTime: 0 };
    let mut st = SYSTEMTIME::default();
    let ok = unsafe { FileTimeToLocalFileTime(&ft, &mut local) != 0 && FileTimeToSystemTime(&local, &mut st) != 0 };
    if !ok {
        return (0, 0, 0);
    }
    (st.wHour as u32, st.wMinute as u32, st.wSecond as u32)
}

pub fn file_meta(path: &Path, md: &Metadata) -> FileMeta {
    let (mtime, mtime_nsec) = mtime_pair(md);
    let mut meta = FileMeta { alloc: md.len(), mtime, mtime_nsec, dev: 0, ino: 0, nlink: 1 };
    let wide = wide(path.as_os_str());
    let h = unsafe {
        CreateFileW(
            wide.as_ptr(),
            FILE_READ_ATTRIBUTES,
            FILE_SHARE_READ | FILE_SHARE_WRITE | FILE_SHARE_DELETE,
            std::ptr::null(),
            OPEN_EXISTING,
            FILE_FLAG_BACKUP_SEMANTICS | FILE_FLAG_OPEN_REPARSE_POINT,
            std::ptr::null_mut(),
        )
    };
    if h == INVALID_HANDLE_VALUE || h.is_null() {
        return meta;
    }
    let mut std_info = FILE_STANDARD_INFO::default();
    let ok = unsafe {
        GetFileInformationByHandleEx(
            h,
            FileStandardInfo,
            &mut std_info as *mut _ as *mut c_void,
            std::mem::size_of::<FILE_STANDARD_INFO>() as u32,
        )
    };
    if ok != 0 {
        meta.alloc = std_info.AllocationSize.max(0) as u64;
        meta.nlink = std_info.NumberOfLinks.max(1) as u64;
    }
    let mut bh = BY_HANDLE_FILE_INFORMATION::default();
    if unsafe { GetFileInformationByHandle(h, &mut bh) } != 0 {
        meta.dev = bh.dwVolumeSerialNumber as u64;
        meta.ino = ((bh.nFileIndexHigh as u64) << 32) | bh.nFileIndexLow as u64;
        meta.nlink = bh.nNumberOfLinks.max(1) as u64;
    }
    unsafe { CloseHandle(h) };
    meta
}

pub fn mtime_pair(md: &Metadata) -> (i64, i64) {
    match md.modified().ok().and_then(|t| t.duration_since(std::time::UNIX_EPOCH).ok()) {
        Some(d) => (d.as_secs() as i64, d.subsec_nanos() as i64),
        None => (0, 0),
    }
}

fn wide(s: &OsStr) -> Vec<u16> {
    s.encode_wide().chain(std::iter::once(0)).collect()
}

pub fn disk_space(path: &Path) -> Option<(u64, u64)> {
    let wide = wide(path.as_os_str());
    let mut available = 0u64;
    let mut total = 0u64;
    let mut free = 0u64;
    let ok = unsafe { GetDiskFreeSpaceExW(wide.as_ptr(), &mut available, &mut total, &mut free) };
    (ok != 0).then_some((total, available))
}

pub fn os_from_bytes(bytes: &[u8]) -> OsString {
    OsString::from(String::from_utf8_lossy(bytes).into_owned())
}

pub fn os_str_bytes(s: &OsStr) -> Cow<'_, [u8]> {
    Cow::Owned(s.to_string_lossy().into_owned().into_bytes())
}

/// Restricts a folder to the current user (plus SYSTEM and Administrators), like 0700.
/// Uses icacls with explicit grants so inherited users or groups cannot read backups.
pub fn restrict_dir_to_current_user(path: &Path) -> std::io::Result<()> {
    let root = std::env::var_os("SystemRoot")
        .map(std::path::PathBuf::from)
        .unwrap_or_else(|| std::path::PathBuf::from(r"C:\Windows"));
    let icacls = root.join("System32").join("icacls.exe");
    let user = std::env::var("USERNAME")
        .ok()
        .filter(|v| !v.trim().is_empty())
        .ok_or_else(|| std::io::Error::new(std::io::ErrorKind::Other, "USERNAME is not set"))?;
    let account = match std::env::var("USERDOMAIN").ok().filter(|v| !v.trim().is_empty()) {
        Some(domain) => format!("{domain}\\{user}"),
        None => user,
    };
    let grants = [
        format!("{account}:(OI)(CI)F"),
        "*S-1-5-18:(OI)(CI)F".to_string(),
        "*S-1-5-32-544:(OI)(CI)F".to_string(),
    ];
    let output = Command::new(&icacls)
        .arg(path)
        .arg("/inheritance:r")
        .args(grants.iter().flat_map(|g| ["/grant:r".to_string(), g.clone()]))
        .creation_flags(CREATE_NO_WINDOW)
        .output()?;
    if !output.status.success() {
        return Err(std::io::Error::new(
            std::io::ErrorKind::PermissionDenied,
            format!("icacls failed: {}", String::from_utf8_lossy(&output.stderr).trim()),
        ));
    }
    Ok(())
}

pub fn configure_capture(cmd: &mut Command) {
    cmd.creation_flags(CREATE_NO_WINDOW);
}

pub fn configure_detached(cmd: &mut Command) {
    cmd.creation_flags(CREATE_NO_WINDOW | DETACHED_PROCESS);
}

struct JobHandle(windows_sys::Win32::Foundation::HANDLE);

impl Drop for JobHandle {
    fn drop(&mut self) {
        unsafe {
            CloseHandle(self.0);
        }
    }
}

/// Associates the child with a job object so a timeout can terminate everything it started.
/// Assignment happens just after spawn; processes that escaped before it are still killed by
/// the direct-child fallback.
fn job_for_child(child: &Child) -> Option<JobHandle> {
    unsafe {
        let raw = CreateJobObjectW(std::ptr::null(), std::ptr::null());
        if raw.is_null() {
            return None;
        }
        let job = JobHandle(raw);
        let process = OpenProcess(PROCESS_SET_QUOTA | PROCESS_TERMINATE, 0, child.id());
        if process.is_null() {
            return None;
        }
        let assigned = AssignProcessToJobObject(job.0, process) != 0;
        CloseHandle(process);
        assigned.then_some(job)
    }
}

pub fn wait_until(child: &mut Child, deadline: Instant) -> WaitOutcome {
    let job = job_for_child(child);
    loop {
        match child.try_wait() {
            Ok(Some(status)) => return WaitOutcome::Exited(status),
            Ok(None) if Instant::now() < deadline => std::thread::sleep(Duration::from_millis(5)),
            Ok(None) => {
                if let Some(job) = &job {
                    unsafe {
                        TerminateJobObject(job.0, 1);
                    }
                }
                let _ = child.kill();
                let _ = child.wait();
                return WaitOutcome::TimedOut;
            }
            Err(e) => {
                if let Some(job) = &job {
                    unsafe {
                        TerminateJobObject(job.0, 1);
                    }
                }
                let _ = child.kill();
                let _ = child.wait();
                return WaitOutcome::Failed(e.to_string());
            }
        }
    }
}

pub fn kill_group(_pid: u32) {}

pub fn try_lock_exclusive(file: &std::fs::File) -> bool {
    let mut ov: OVERLAPPED = unsafe { std::mem::zeroed() };
    unsafe {
        LockFileEx(
            file.as_raw_handle(),
            LOCKFILE_EXCLUSIVE_LOCK | LOCKFILE_FAIL_IMMEDIATELY,
            0,
            1,
            0,
            &mut ov,
        ) != 0
    }
}

/// Whether `path` is a reparse point or cloud placeholder (symlink, junction, mount point,
/// placeholder) without following it. Missing paths are not reparse points.
pub fn is_reparse_or_cloud(path: &Path) -> bool {
    let w = wide(path.as_os_str());
    let h = unsafe {
        CreateFileW(
            w.as_ptr(),
            FILE_READ_ATTRIBUTES,
            FILE_SHARE_READ | FILE_SHARE_WRITE | FILE_SHARE_DELETE,
            std::ptr::null(),
            OPEN_EXISTING,
            FILE_FLAG_BACKUP_SEMANTICS | FILE_FLAG_OPEN_REPARSE_POINT,
            std::ptr::null_mut(),
        )
    };
    if h == INVALID_HANDLE_VALUE || h.is_null() {
        return false;
    }
    let mut info = BY_HANDLE_FILE_INFORMATION::default();
    let ok = unsafe { GetFileInformationByHandle(h, &mut info) } != 0;
    unsafe { CloseHandle(h) };
    if !ok {
        return false;
    }
    let attrs = info.dwFileAttributes;
    attrs
        & (FILE_ATTRIBUTE_REPARSE_POINT
            | FILE_ATTRIBUTE_RECALL_ON_DATA_ACCESS
            | FILE_ATTRIBUTE_RECALL_ON_OPEN
            | FILE_ATTRIBUTE_OFFLINE)
        != 0
}

/// What one ShellExecuteW call opens.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ShellRequest {
    pub verb: String,
    pub file: OsString,
    pub params: Option<OsString>,
}

/// Opens `url` with its registered handler; the verb, target and parameters reach
/// `ShellExecuteW` without a shell parsing them, so `&`, quotes and spaces stay literal.
pub fn open_url_request(url: &str) -> ShellRequest {
    ShellRequest { verb: "open".into(), file: OsString::from(url), params: None }
}

/// Opens `path` with `app`, passing the path as a separate parameter.
pub fn open_with_request(app: &str, path: &Path) -> ShellRequest {
    ShellRequest { verb: "open".into(), file: OsString::from(app), params: Some(path.as_os_str().to_os_string()) }
}

fn run_shell(request: &ShellRequest) -> std::io::Result<bool> {
    let verb = wide(OsStr::new(&request.verb));
    let file = wide(&request.file);
    let params = request.params.as_ref().map(|p| wide(p));
    let params = match &params {
        Some(p) => PCWSTR(p.as_ptr()),
        None => PCWSTR::null(),
    };
    let result = unsafe {
        ShellExecuteW(
            None,
            PCWSTR(verb.as_ptr()),
            PCWSTR(file.as_ptr()),
            params,
            PCWSTR::null(),
            SW_SHOWNORMAL,
        )
    };
    Ok(result.0 as isize > 32)
}

pub fn open_url(url: &str) -> std::io::Result<bool> {
    run_shell(&open_url_request(url))
}

pub fn open_with(app: &str, path: &Path) -> std::io::Result<bool> {
    run_shell(&open_with_request(app, path))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn job_for_child_assigns_the_spawned_process() {
        let mut cmd = Command::new("cmd.exe");
        cmd.args(["/C", "ping", "-n", "2", "127.0.0.1"])
            .stdin(std::process::Stdio::null())
            .stdout(std::process::Stdio::null())
            .stderr(std::process::Stdio::null());
        configure_capture(&mut cmd);
        let mut child = cmd.spawn().unwrap();
        let assigned = job_for_child(&child).is_some();
        let _ = child.kill();
        let _ = child.wait();
        assert!(assigned, "Windows job object assignment failed");
    }
}
