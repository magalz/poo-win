//! FSEvents: the macOS file-change journal. Replaying it ("which folders changed since
//! event N?") lets a rescan re-measure only what changed, even across reboots.

use serde::{Deserialize, Serialize};
use std::path::PathBuf;

/// Where the file-change journal stood. macOS keeps the FSEvents id in `event_id`;
/// Windows keeps one USN cursor per volume.
#[derive(Clone, Debug, Serialize, Deserialize, Default, PartialEq, Eq)]
pub struct Cursor {
    #[serde(default)]
    pub event_id: u64,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub volumes: Vec<VolumeCursor>,
}

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Eq)]
pub struct VolumeCursor {
    pub volume: String,
    pub journal_id: u64,
    pub next_usn: i64,
}

pub struct Changes {
    /// Folders whose contents changed.
    pub paths: Vec<PathBuf>,
    /// Folders the journal says to rescan entirely.
    pub rescan_dirs: Vec<PathBuf>,
    /// The journal lost events (dropped, wrapped, root moved): do a full scan.
    pub lost: bool,
    /// Position to resume from next time.
    pub cursor: Option<Cursor>,
}

#[cfg(target_os = "macos")]
mod imp {
    #![allow(non_upper_case_globals, non_snake_case, non_camel_case_types)]
    use super::{Changes, Cursor};
    use std::ffi::{c_char, c_void, CStr, CString};
    use std::path::PathBuf;
    use std::sync::mpsc::Sender;
    use std::time::{Duration, Instant};

    type CFRef = *const c_void;
    type FSEventStreamRef = *mut c_void;

    #[repr(C)]
    struct FSEventStreamContext {
        version: isize,
        info: *mut c_void,
        retain: *const c_void,
        release: *const c_void,
        copy_description: *const c_void,
    }

    type Callback = extern "C" fn(FSEventStreamRef, *mut c_void, usize, *mut c_void, *const u32, *const u64);

    #[link(name = "CoreServices", kind = "framework")]
    extern "C" {
        fn FSEventStreamCreate(alloc: CFRef, cb: Callback, ctx: *const FSEventStreamContext, paths: CFRef, since: u64, latency: f64, flags: u32) -> FSEventStreamRef;
        fn FSEventStreamScheduleWithRunLoop(s: FSEventStreamRef, rl: CFRef, mode: CFRef);
        fn FSEventStreamStart(s: FSEventStreamRef) -> u8;
        fn FSEventStreamStop(s: FSEventStreamRef);
        fn FSEventStreamInvalidate(s: FSEventStreamRef);
        fn FSEventStreamRelease(s: FSEventStreamRef);
        fn FSEventsGetCurrentEventId() -> u64;
    }

    #[link(name = "CoreFoundation", kind = "framework")]
    extern "C" {
        static kCFRunLoopDefaultMode: CFRef;
        static kCFTypeArrayCallBacks: c_void;
        fn CFStringCreateWithCString(alloc: CFRef, s: *const c_char, enc: u32) -> CFRef;
        fn CFArrayCreate(alloc: CFRef, values: *const CFRef, n: isize, cb: *const c_void) -> CFRef;
        fn CFRunLoopGetCurrent() -> CFRef;
        fn CFRunLoopRunInMode(mode: CFRef, seconds: f64, return_after: u8) -> i32;
        fn CFRunLoopStop(rl: CFRef);
        fn CFRelease(cf: CFRef);
    }

    const UTF8: u32 = 0x0800_0100;
    const NO_DEFER: u32 = 0x02;
    const SINCE_NOW: u64 = u64::MAX;
    const MUST_SCAN_SUBDIRS: u32 = 0x01;
    const USER_DROPPED: u32 = 0x02;
    const KERNEL_DROPPED: u32 = 0x04;
    const IDS_WRAPPED: u32 = 0x08;
    const HISTORY_DONE: u32 = 0x10;
    const ROOT_CHANGED: u32 = 0x20;

    pub fn current_id() -> u64 {
        unsafe { FSEventsGetCurrentEventId() }
    }

    struct State {
        paths: Vec<PathBuf>,
        rescan_dirs: Vec<PathBuf>,
        lost: bool,
        done: bool,
        /// Events after this id are left for the next replay: see `changes_since`.
        until: u64,
        sender: Option<Sender<Vec<PathBuf>>>,
    }

    extern "C" fn callback(_s: FSEventStreamRef, info: *mut c_void, n: usize, paths: *mut c_void, flags: *const u32, ids: *const u64) {
        let st = unsafe { &mut *(info as *mut State) };
        let paths = paths as *const *const c_char;
        let mut batch = Vec::with_capacity(n);
        for i in 0..n {
            let f = unsafe { *flags.add(i) };
            let p = unsafe { CStr::from_ptr(*paths.add(i)) }.to_string_lossy().to_string();
            let p = PathBuf::from(p.trim_end_matches('/'));
            if f & HISTORY_DONE != 0 {
                st.done = true;
                unsafe { CFRunLoopStop(CFRunLoopGetCurrent()) };
                continue;
            }
            if unsafe { *ids.add(i) } > st.until {
                continue;
            }
            if f & (USER_DROPPED | KERNEL_DROPPED | IDS_WRAPPED | ROOT_CHANGED) != 0 {
                st.lost = true;
            }
            if f & MUST_SCAN_SUBDIRS != 0 {
                st.rescan_dirs.push(p.clone());
            }
            batch.push(p);
        }
        if let Some(tx) = &st.sender {
            if !batch.is_empty() {
                let _ = tx.send(batch);
            }
        } else {
            st.paths.extend(batch);
        }
    }

    fn make_stream(roots: &[PathBuf], since: u64, latency: f64, st: *mut State) -> Option<FSEventStreamRef> {
        unsafe {
            let cstrs: Vec<CString> = roots.iter().filter_map(|r| CString::new(r.to_string_lossy().as_bytes()).ok()).collect();
            let cfs: Vec<CFRef> = cstrs.iter().map(|c| CFStringCreateWithCString(std::ptr::null(), c.as_ptr(), UTF8)).collect();
            let arr = CFArrayCreate(std::ptr::null(), cfs.as_ptr(), cfs.len() as isize, &kCFTypeArrayCallBacks as *const c_void);
            for c in &cfs {
                CFRelease(*c);
            }
            let ctx = FSEventStreamContext {
                version: 0,
                info: st as *mut c_void,
                retain: std::ptr::null(),
                release: std::ptr::null(),
                copy_description: std::ptr::null(),
            };
            let s = FSEventStreamCreate(std::ptr::null(), callback, &ctx, arr, since, latency, NO_DEFER);
            CFRelease(arr);
            (!s.is_null()).then_some(s)
        }
    }

    /// Changed folders under `roots` between events `since` and `until`. None when the
    /// replay does not finish in time. Live events past `until` are skipped: the caller
    /// replays from `until` next time, and a burst of them (the reaper erasing the
    /// graveyard right after a clean) overflows the stream with drop markers that would
    /// otherwise force a full scan.
    pub fn changes_since(roots: &[PathBuf], since: u64, until: u64, timeout: Duration) -> Option<Changes> {
        let mut st = State { paths: vec![], rescan_dirs: vec![], lost: false, done: false, until, sender: None };
        let s = make_stream(roots, since, 0.0, &mut st as *mut State)?;
        unsafe {
            FSEventStreamScheduleWithRunLoop(s, CFRunLoopGetCurrent(), kCFRunLoopDefaultMode);
            FSEventStreamStart(s);
            let start = Instant::now();
            while !st.done && start.elapsed() < timeout {
                CFRunLoopRunInMode(kCFRunLoopDefaultMode, 0.25, 0);
            }
            FSEventStreamStop(s);
            FSEventStreamInvalidate(s);
            FSEventStreamRelease(s);
        }
        if !st.done {
            return None;
        }
        st.paths.sort();
        st.paths.dedup();
        Some(Changes {
            paths: st.paths,
            rescan_dirs: st.rescan_dirs,
            lost: st.lost,
            cursor: Some(Cursor { event_id: until, volumes: vec![] }),
        })
    }

    /// Streams batches of changed folders forever (until the process exits).
    pub fn watch(roots: &[PathBuf], latency: f64, tx: Sender<Vec<PathBuf>>) -> bool {
        let st = Box::into_raw(Box::new(State { paths: vec![], rescan_dirs: vec![], lost: false, done: false, until: u64::MAX, sender: Some(tx) }));
        let Some(s) = make_stream(roots, SINCE_NOW, latency, st) else { return false };
        unsafe {
            FSEventStreamScheduleWithRunLoop(s, CFRunLoopGetCurrent(), kCFRunLoopDefaultMode);
            FSEventStreamStart(s);
            loop {
                CFRunLoopRunInMode(kCFRunLoopDefaultMode, 60.0, 0);
            }
        }
    }
}

#[cfg(target_os = "macos")]
pub use imp::{changes_since, current_id, watch};

#[cfg(target_os = "macos")]
pub fn snapshot(_roots: &[PathBuf]) -> Option<Cursor> {
    Some(Cursor { event_id: current_id(), volumes: vec![] })
}

#[cfg(target_os = "macos")]
pub fn changes_since_cursor(roots: &[PathBuf], cursor: &Cursor, timeout: std::time::Duration) -> Option<Changes> {
    let until = current_id();
    changes_since(roots, cursor.event_id, until, timeout)
}

#[cfg(target_os = "macos")]
pub fn legacy_cursor(event_id: u64) -> Option<Cursor> {
    Some(Cursor { event_id, volumes: vec![] })
}

#[cfg(not(target_os = "macos"))]
pub fn current_id() -> u64 {
    0
}

#[cfg(not(target_os = "macos"))]
pub fn changes_since(_: &[std::path::PathBuf], _: u64, _: u64, _: std::time::Duration) -> Option<Changes> {
    None
}

#[cfg(not(target_os = "macos"))]
pub fn legacy_cursor(_: u64) -> Option<Cursor> {
    None
}

#[cfg(all(not(target_os = "macos"), not(windows)))]
pub fn snapshot(_: &[PathBuf]) -> Option<Cursor> {
    None
}

#[cfg(all(not(target_os = "macos"), not(windows)))]
pub fn changes_since_cursor(_: &[PathBuf], _: &Cursor, _: std::time::Duration) -> Option<Changes> {
    None
}

#[cfg(all(not(target_os = "macos"), not(windows)))]
pub fn watch(_: &[std::path::PathBuf], _: f64, _: std::sync::mpsc::Sender<Vec<std::path::PathBuf>>) -> bool {
    false
}

#[cfg(windows)]
mod win {
    use super::{Changes, Cursor};
    use std::ffi::{c_void, OsString};
    use std::os::windows::ffi::{OsStrExt, OsStringExt};
    use std::path::{Path, PathBuf};
    use std::sync::mpsc::Sender;
    use std::sync::atomic::{AtomicBool, Ordering};
    use std::sync::Arc;
    use std::thread::JoinHandle;
    use std::time::Duration;
    use windows_sys::Win32::Foundation::{
        CloseHandle, GetLastError, ERROR_NOTIFY_ENUM_DIR, HANDLE, INVALID_HANDLE_VALUE, WAIT_OBJECT_0, WAIT_TIMEOUT,
    };
    use windows_sys::Win32::Storage::FileSystem::{
        CreateFileW, ReadDirectoryChangesW, FILE_FLAG_BACKUP_SEMANTICS, FILE_LIST_DIRECTORY, FILE_NOTIFY_CHANGE_CREATION,
        FILE_NOTIFY_CHANGE_DIR_NAME, FILE_NOTIFY_CHANGE_FILE_NAME, FILE_NOTIFY_CHANGE_LAST_WRITE, FILE_NOTIFY_CHANGE_SECURITY,
        FILE_NOTIFY_CHANGE_SIZE, FILE_FLAG_OVERLAPPED, FILE_SHARE_DELETE, FILE_SHARE_READ, FILE_SHARE_WRITE, OPEN_EXISTING,
    };
    use windows_sys::Win32::System::IO::{CancelIoEx, GetOverlappedResult, OVERLAPPED};
    use windows_sys::Win32::System::Threading::{
        CreateEventW, ResetEvent, WaitForSingleObject,
    };

    const BUFFER_BYTES: usize = 64 * 1024;
    const FILTER: u32 = FILE_NOTIFY_CHANGE_FILE_NAME
        | FILE_NOTIFY_CHANGE_DIR_NAME
        | FILE_NOTIFY_CHANGE_LAST_WRITE
        | FILE_NOTIFY_CHANGE_SIZE
        | FILE_NOTIFY_CHANGE_CREATION
        | FILE_NOTIFY_CHANGE_SECURITY;

    pub fn snapshot(roots: &[PathBuf]) -> Option<Cursor> {
        crate::usn::snapshot(roots)
    }

    pub fn changes_since_cursor(roots: &[PathBuf], cursor: &Cursor, timeout: Duration) -> Option<Changes> {
        crate::usn::changes_since(roots, cursor, timeout)
    }

    fn dedupe_roots(roots: &[PathBuf]) -> Vec<PathBuf> {
        let mut sorted = roots.to_vec();
        sorted.sort_by_key(|p| p.components().count());
        let mut out: Vec<(String, PathBuf)> = Vec::new();
        for r in sorted {
            let c = crate::scan::path_key(&r);
            if out.iter().any(|(o, _)| crate::scan::key_under(&c, o)) {
                continue;
            }
            out.push((c, r));
        }
        out.into_iter().map(|(_, p)| p).collect()
    }

    fn open_dir(path: &Path) -> Option<HANDLE> {
        let w: Vec<u16> = path.as_os_str().encode_wide().chain(std::iter::once(0)).collect();
        let h = unsafe {
            CreateFileW(
                w.as_ptr(),
                FILE_LIST_DIRECTORY,
                FILE_SHARE_READ | FILE_SHARE_WRITE | FILE_SHARE_DELETE,
                std::ptr::null(),
                OPEN_EXISTING,
                FILE_FLAG_BACKUP_SEMANTICS | FILE_FLAG_OVERLAPPED,
                std::ptr::null_mut(),
            )
        };
        (!h.is_null() && h != INVALID_HANDLE_VALUE).then_some(h)
    }

    struct DirHandle(HANDLE);
    unsafe impl Send for DirHandle {}

    impl Drop for DirHandle {
        fn drop(&mut self) {
            if !self.0.is_null() && self.0 != INVALID_HANDLE_VALUE {
                unsafe { CloseHandle(self.0) };
            }
        }
    }

    fn parse_notifications(buf: &[u8], root: &Path, out: &mut Vec<PathBuf>) {
        let mut off = 0usize;
        while off + 12 <= buf.len() {
            let next = u32::from_ne_bytes(buf[off..off + 4].try_into().unwrap()) as usize;
            let name_len = u32::from_ne_bytes(buf[off + 8..off + 12].try_into().unwrap()) as usize;
            let name_start = off + 12;
            let Some(name_end) = name_start.checked_add(name_len) else { break };
            if name_len % 2 != 0 || name_end > buf.len() {
                break;
            }
            let units: Vec<u16> = buf[name_start..name_end].chunks_exact(2).map(|b| u16::from_ne_bytes([b[0], b[1]])).collect();
            if !units.is_empty() {
                let name = OsString::from_wide(&units);
                out.push(root.join(name));
            }
            if next == 0 {
                break;
            }
            match off.checked_add(next) {
                Some(n) if n > off && n < buf.len() => off = n,
                _ => break,
            }
        }
    }

    enum ReadDecision {
        Done(Vec<PathBuf>),
        Overflow,
        Failed,
    }

    fn read_decision(ok: i32, returned: u32, last_error: u32, buf: &[u8], root: &Path) -> ReadDecision {
        if ok != 0 {
            if returned == 0 {
                return ReadDecision::Overflow;
            }
            let n = (returned as usize).min(buf.len());
            let mut batch = Vec::new();
            parse_notifications(&buf[..n], root, &mut batch);
            ReadDecision::Done(batch)
        } else if last_error == ERROR_NOTIFY_ENUM_DIR {
            ReadDecision::Overflow
        } else {
            ReadDecision::Failed
        }
    }

    fn watch_buffer() -> Vec<u32> {
        vec![0u32; BUFFER_BYTES / 4]
    }

    fn watch_root(root: PathBuf, handle: DirHandle, tx: Sender<Vec<PathBuf>>, halt: Arc<AtomicBool>) {
        let h = handle.0;
        let event = unsafe { CreateEventW(std::ptr::null(), 1, 0, std::ptr::null()) };
        if event.is_null() {
            return;
        }
        let mut buf = watch_buffer();
        'outer: loop {
            if halt.load(Ordering::Relaxed) {
                break;
            }
            unsafe { ResetEvent(event) };
            let mut ov: OVERLAPPED = unsafe { std::mem::zeroed() };
            ov.hEvent = event;
            let ok = unsafe {
                ReadDirectoryChangesW(
                    h,
                    buf.as_mut_ptr() as *mut c_void,
                    BUFFER_BYTES as u32,
                    1,
                    FILTER,
                    std::ptr::null_mut(),
                    &mut ov,
                    None,
                )
            };
            if ok == 0 {
                let code = unsafe { GetLastError() };
                match read_decision(0, 0, code, &[], &root) {
                    ReadDecision::Overflow => {
                        if tx.send(vec![root.clone()]).is_err() {
                            break;
                        }
                        continue;
                    }
                    _ => break,
                }
            }
            let mut completed = false;
            let mut cancelled = false;
            let mut transferred = 0u32;
            let mut result_ok = 0i32;
            let mut result_err = 0u32;
            loop {
                let w = unsafe { WaitForSingleObject(event, 100) };
                if w == WAIT_OBJECT_0 {
                    let mut got = 0u32;
                    let gok = unsafe { GetOverlappedResult(h, &ov, &mut got, 1) };
                    result_ok = gok;
                    result_err = if gok == 0 { unsafe { GetLastError() } } else { 0 };
                    transferred = got;
                    completed = true;
                    break;
                } else if w == WAIT_TIMEOUT {
                    if halt.load(Ordering::Relaxed) {
                        cancelled = true;
                        break;
                    }
                } else {
                    cancelled = true;
                    break;
                }
            }
            if cancelled {
                unsafe { CancelIoEx(h, &ov) };
                unsafe {
                    let _ = WaitForSingleObject(event, 5000);
                    let mut got = 0u32;
                    let _ = GetOverlappedResult(h, &ov, &mut got, 1);
                }
                break;
            }
            if !completed {
                break;
            }
            let bytes = if result_ok != 0 { transferred } else { 0 };
            let n = (bytes as usize).min(BUFFER_BYTES);
            let slice = unsafe { std::slice::from_raw_parts(buf.as_ptr() as *const u8, n) };
            match read_decision(result_ok, bytes, result_err, slice, &root) {
                ReadDecision::Done(batch) => {
                    if !batch.is_empty() && tx.send(batch).is_err() {
                        break 'outer;
                    }
                }
                ReadDecision::Overflow => {
                    if tx.send(vec![root.clone()]).is_err() {
                        break 'outer;
                    }
                }
                ReadDecision::Failed => break,
            }
        }
        unsafe { CloseHandle(event) };
    }

    pub struct Watch {
        halt: Arc<AtomicBool>,
        threads: Vec<JoinHandle<()>>,
        opened: Vec<PathBuf>,
        failed: Vec<PathBuf>,
    }

    impl Watch {
        pub fn start(roots: &[PathBuf], _latency: f64, tx: Sender<Vec<PathBuf>>) -> Watch {
            let halt = Arc::new(AtomicBool::new(false));
            let mut opened = Vec::new();
            let mut failed = Vec::new();
            let mut threads = Vec::new();
            for root in dedupe_roots(roots) {
                let Some(h) = open_dir(&root) else {
                    failed.push(root);
                    continue;
                };
                let tx = tx.clone();
                let halt = halt.clone();
                let thread_root = root.clone();
                let dir = DirHandle(h);
                match std::thread::Builder::new().name("poo-watch".into()).spawn(move || watch_root(thread_root, dir, tx, halt)) {
                    Ok(t) => {
                        opened.push(root);
                        threads.push(t);
                    }
                    Err(_) => {
                        failed.push(root);
                    }
                }
            }
            drop(tx);
            Watch { halt, threads, opened, failed }
        }

        pub fn opened(&self) -> &[PathBuf] {
            &self.opened
        }

        pub fn failed(&self) -> &[PathBuf] {
            &self.failed
        }

        fn join(&mut self) {
            for t in self.threads.drain(..) {
                let _ = t.join();
            }
        }

        pub fn stop(mut self) {
            self.halt.store(true, Ordering::SeqCst);
            self.join();
        }
    }

    impl Drop for Watch {
        fn drop(&mut self) {
            self.halt.store(true, Ordering::SeqCst);
            self.join();
        }
    }

    pub fn watch(roots: &[PathBuf], latency: f64, tx: Sender<Vec<PathBuf>>) -> bool {
        let mut w = Watch::start(roots, latency, tx);
        let ok = !w.opened.is_empty();
        w.join();
        ok
    }

    #[cfg(test)]
    mod win_tests {
        use super::*;

        fn notification(units: &[u16]) -> Vec<u8> {
            let mut b = vec![0u8; 12 + units.len() * 2];
            b[0..4].copy_from_slice(&0u32.to_le_bytes());
            b[4..8].copy_from_slice(&1u32.to_le_bytes());
            b[8..12].copy_from_slice(&((units.len() * 2) as u32).to_le_bytes());
            for (i, u) in units.iter().enumerate() {
                b[12 + 2 * i..14 + 2 * i].copy_from_slice(&u.to_le_bytes());
            }
            b
        }

        #[test]
        fn zero_return_and_overflow_are_overflow() {
            let root = Path::new(r"C:\root");
            assert!(matches!(read_decision(1, 0, 0, &[], root), ReadDecision::Overflow));
            assert!(matches!(read_decision(0, 0, ERROR_NOTIFY_ENUM_DIR, &[], root), ReadDecision::Overflow));
            assert!(matches!(read_decision(0, 0, 5, &[], root), ReadDecision::Failed));
            assert!(matches!(read_decision(1, 0, 0, &[0u8; 16], root), ReadDecision::Overflow));
        }

        #[test]
        fn zero_byte_and_malformed_buffers_parse_to_nothing() {
            let root = Path::new(r"C:\root");
            let mut out = Vec::new();
            parse_notifications(&[], root, &mut out);
            assert!(out.is_empty());
            parse_notifications(&[0u8; 16], root, &mut out);
            assert!(out.is_empty());
            let mut truncated = notification(&[b'a' as u16]);
            truncated.truncate(13);
            parse_notifications(&truncated, root, &mut out);
            assert!(out.is_empty());
        }

        #[test]
        fn parses_notifications_and_keeps_unpaired_surrogates() {
            let root = Path::new(r"C:\root");
            let units: Vec<u16> = "a.txt".encode_utf16().collect();
            let mut out = Vec::new();
            parse_notifications(&notification(&units), root, &mut out);
            assert_eq!(out, vec![root.join("a.txt")]);
            use std::os::windows::ffi::OsStrExt;
            out.clear();
            let rogue = [b'a' as u16, 0xD800, b'b' as u16];
            parse_notifications(&notification(&rogue), root, &mut out);
            assert_eq!(out.len(), 1);
            let got: Vec<u16> = out[0].file_name().unwrap().encode_wide().collect();
            assert_eq!(got, rogue);
        }

        #[test]
        fn buffer_is_dword_aligned() {
            let b = watch_buffer();
            assert_eq!(b.len() * 4, BUFFER_BYTES);
            assert_eq!(b.as_ptr() as usize % 4, 0);
        }
    }

}

#[cfg(windows)]
pub use win::{changes_since_cursor, snapshot, watch, Watch};
