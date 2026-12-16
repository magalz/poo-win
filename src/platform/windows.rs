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
    GetFileInformationByHandleEx, GetFileType, LockFileEx, BY_HANDLE_FILE_INFORMATION, FILE_FLAG_BACKUP_SEMANTICS,
    FILE_FLAG_OPEN_REPARSE_POINT, FILE_READ_ATTRIBUTES, FILE_SHARE_DELETE, FILE_SHARE_READ, FILE_SHARE_WRITE,
    FILE_STANDARD_INFO, FILE_TYPE_PIPE, LOCKFILE_EXCLUSIVE_LOCK, LOCKFILE_FAIL_IMMEDIATELY, OPEN_EXISTING,
};
use windows_sys::Win32::System::Console::{
    GetConsoleMode, GetStdHandle, STD_ERROR_HANDLE, STD_INPUT_HANDLE, STD_OUTPUT_HANDLE,
};
use windows_sys::Win32::System::IO::OVERLAPPED;
use windows_sys::Win32::System::Threading::{CREATE_NO_WINDOW, DETACHED_PROCESS};
use windows_sys::Win32::System::Time::FileTimeToSystemTime;

pub fn home() -> PathBuf {
    home_from(&|k| std::env::var_os(k))
}

pub fn home_from(get: &dyn Fn(&str) -> Option<OsString>) -> PathBuf {
    if let Some(p) = get("USERPROFILE").filter(|p| !p.is_empty()) {
        return PathBuf::from(p);
    }
    if let (Some(drive), Some(path)) = (get("HOMEDRIVE"), get("HOMEPATH")) {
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

pub fn configure_capture(cmd: &mut Command) {
    cmd.creation_flags(CREATE_NO_WINDOW);
}

pub fn configure_detached(cmd: &mut Command) {
    cmd.creation_flags(CREATE_NO_WINDOW | DETACHED_PROCESS);
}

pub fn wait_until(child: &mut Child, deadline: Instant) -> WaitOutcome {
    loop {
        match child.try_wait() {
            Ok(Some(status)) => return WaitOutcome::Exited(status),
            Ok(None) if Instant::now() < deadline => std::thread::sleep(Duration::from_millis(5)),
            Ok(None) => {
                let _ = child.kill();
                let _ = child.wait();
                return WaitOutcome::TimedOut;
            }
            Err(e) => {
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

fn start(target: &OsStr) -> std::io::Result<bool> {
    Ok(Command::new("cmd").args(["/C", "start", ""]).arg(target).status()?.success())
}

pub fn open_url(url: &str) -> std::io::Result<bool> {
    start(OsStr::new(url))
}

pub fn open_with(app: &str, path: &Path) -> std::io::Result<bool> {
    Ok(Command::new("cmd").args(["/C", "start", ""]).arg(app).arg(path).status()?.success())
}
