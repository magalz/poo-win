//! Deleting fast without giving up safety on Windows.
//!
//! Once `clean` has re-checked an item, its folder is renamed into the graveyard: one
//! handle-based rename on the same volume, so the item is gone from where it was at once. A detached
//! reaper (`poo gc`) then erases the graveyard in parallel, survives the clean returning, and
//! picks up whatever an earlier reaper left when it was interrupted.
//!
//! Erasing opens every child relative to its verified parent handle with
//! `FILE_OPEN_REPARSE_POINT` and `OBJ_DONT_REPARSE`, so a reparse point is opened as the link
//! entry itself and is never followed. Deletion is handle-based through
//! `SetFileInformationByHandle`, and read-only attributes are cleared through the handle; no
//! path is looked up twice and SYSTEM attributes are never cleared.

use crate::config::state_dir;
use rayon::prelude::*;
use std::collections::HashSet;
use std::ffi::{c_void, OsStr, OsString};
use std::io;
use std::mem::size_of;
use std::os::windows::ffi::{OsStrExt, OsStringExt};
use std::os::windows::io::AsRawHandle;
use std::path::{Component, Path, PathBuf, Prefix};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Mutex, OnceLock};
use windows_sys::Win32::Foundation::{
    CloseHandle, RtlNtStatusToDosError, ERROR_ACCESS_DENIED, ERROR_CALL_NOT_IMPLEMENTED, ERROR_FILE_NOT_FOUND,
    ERROR_INVALID_FUNCTION, ERROR_INVALID_LEVEL, ERROR_INVALID_PARAMETER, ERROR_NO_MORE_FILES, ERROR_NOT_SUPPORTED,
    ERROR_PATH_NOT_FOUND, HANDLE, INVALID_HANDLE_VALUE, NTSTATUS, STATUS_DELETE_PENDING, STATUS_NO_SUCH_FILE,
    STATUS_OBJECT_NAME_NOT_FOUND, STATUS_OBJECT_PATH_NOT_FOUND, STATUS_REPARSE_POINT_NOT_RESOLVED, UNICODE_STRING,
    WAIT_TIMEOUT,
};
use windows_sys::Win32::Storage::FileSystem::{
    CreateFileW, FileAttributeTagInfo, FileBasicInfo, FileDispositionInfo, FileDispositionInfoEx,
    FileFullDirectoryInfo, FileRenameInfo, FileStandardInfo, GetFileInformationByHandle,
    GetFileInformationByHandleEx, LockFileEx, MoveFileExW, SetFileInformationByHandle, UnlockFileEx,
    BY_HANDLE_FILE_INFORMATION, DELETE,
    FILE_ATTRIBUTE_NORMAL, FILE_ATTRIBUTE_READONLY, FILE_ATTRIBUTE_REPARSE_POINT, FILE_ATTRIBUTE_TAG_INFO,
    FILE_BASIC_INFO, FILE_DISPOSITION_FLAG_DELETE, FILE_DISPOSITION_FLAG_IGNORE_READONLY_ATTRIBUTE,
    FILE_DISPOSITION_FLAG_POSIX_SEMANTICS, FILE_DISPOSITION_INFO, FILE_DISPOSITION_INFO_EX, FILE_FLAG_BACKUP_SEMANTICS,
    FILE_FLAG_OPEN_NO_RECALL, FILE_FULL_DIR_INFO, FILE_LIST_DIRECTORY, FILE_READ_ATTRIBUTES, FILE_SHARE_DELETE,
    FILE_RENAME_INFO, FILE_SHARE_READ, FILE_SHARE_WRITE, FILE_STANDARD_INFO, FILE_WRITE_ATTRIBUTES,
    LOCKFILE_EXCLUSIVE_LOCK, MOVEFILE_REPLACE_EXISTING, OPEN_EXISTING, SYNCHRONIZE,
};
use windows_sys::Win32::System::IO::{IO_STATUS_BLOCK, OVERLAPPED};
use windows_sys::Win32::System::Threading::{OpenProcess, WaitForSingleObject, PROCESS_QUERY_LIMITED_INFORMATION};
use windows_sys::Wdk::Foundation::OBJECT_ATTRIBUTES;
use windows_sys::Wdk::Storage::FileSystem::{
    NtCreateFile, FILE_OPEN, FILE_OPEN_FOR_BACKUP_INTENT, FILE_OPEN_NO_RECALL,
    FILE_OPEN_REPARSE_POINT, FILE_SYNCHRONOUS_IO_NONALERT,
};
use windows_sys::Win32::Foundation::{OBJ_CASE_INSENSITIVE, OBJ_DONT_REPARSE};

/// Where deleted folders wait to be erased.
pub fn graveyard() -> PathBuf {
    state_dir().join("graveyard")
}

/// What erasing a tree removed.
#[derive(Debug, Default, Clone, Copy, PartialEq, Eq)]
pub struct Erased {
    pub files: u64,
    pub dirs: u64,
    /// Allocated bytes of the files, when asked to measure.
    pub bytes: u64,
}

struct Handle(HANDLE);

unsafe impl Send for Handle {}
unsafe impl Sync for Handle {}

impl Drop for Handle {
    fn drop(&mut self) {
        if !self.0.is_null() && self.0 != INVALID_HANDLE_VALUE {
            unsafe { CloseHandle(self.0) };
        }
    }
}

const PRIMARY_ACCESS: u32 = DELETE | FILE_READ_ATTRIBUTES | FILE_WRITE_ATTRIBUTES | SYNCHRONIZE;
const PRIMARY_OPTIONS: u32 = FILE_OPEN_REPARSE_POINT
    | FILE_OPEN_NO_RECALL
    | FILE_OPEN_FOR_BACKUP_INTENT
    | FILE_SYNCHRONOUS_IO_NONALERT;
const LIST_ACCESS: u32 = FILE_LIST_DIRECTORY | FILE_READ_ATTRIBUTES | SYNCHRONIZE;
const LIST_OPTIONS: u32 = FILE_OPEN_REPARSE_POINT
    | FILE_OPEN_NO_RECALL
    | FILE_OPEN_FOR_BACKUP_INTENT
    | FILE_SYNCHRONOUS_IO_NONALERT;

fn invalid_input(msg: impl Into<String>) -> io::Error {
    io::Error::new(io::ErrorKind::InvalidInput, msg.into())
}

fn validate_name(name: &OsStr) -> io::Result<Vec<u16>> {
    let wide: Vec<u16> = name.encode_wide().collect();
    if wide.is_empty() {
        return Err(invalid_input("empty entry name"));
    }
    if wide.contains(&0) {
        return Err(invalid_input("entry name contains a NUL character"));
    }
    if wide.iter().any(|&c| c == b'/' as u16 || c == b'\\' as u16 || c == b':' as u16) {
        return Err(invalid_input("entry name must be a single path component"));
    }
    if wide == [b'.' as u16] || wide == [b'.' as u16, b'.' as u16] {
        return Err(invalid_input("entry name must not be . or .."));
    }
    if wide.len().checked_mul(2).and_then(|n| u16::try_from(n).ok()).is_none() {
        return Err(invalid_input("entry name is too long"));
    }
    Ok(wide)
}

fn verbatim_wide(path: &Path) -> io::Result<Vec<u16>> {
    if path.as_os_str().encode_wide().any(|c| c == 0) {
        return Err(invalid_input("path contains a NUL character"));
    }
    let joined;
    let path = if path.is_absolute() {
        path
    } else {
        joined = std::env::current_dir()?.join(path);
        &joined
    };
    let mut comps = path.components();
    let Some(Component::Prefix(prefix)) = comps.next() else {
        return Err(invalid_input(format!("path must be absolute: {}", path.display())));
    };
    let kind = prefix.kind();
    if !matches!(comps.next(), Some(Component::RootDir)) {
        return Err(invalid_input(format!("path must be absolute: {}", path.display())));
    }
    let mut out: Vec<u16> = Vec::new();
    match kind {
        Prefix::VerbatimDisk(_) | Prefix::VerbatimUNC(_, _) | Prefix::Verbatim(_) => {
            out.extend(path.as_os_str().encode_wide());
            out.push(0);
            return Ok(out);
        }
        Prefix::DeviceNS(_) => {
            return Err(invalid_input(format!("unsupported path: {}", path.display())));
        }
        Prefix::Disk(letter) => {
            out.extend(r"\\?\".encode_utf16());
            out.push(letter as u16);
            out.push(b':' as u16);
        }
        Prefix::UNC(server, share) => {
            out.extend(r"\\?\UNC\".encode_utf16());
            out.extend(server.encode_wide());
            out.push(b'\\' as u16);
            out.extend(share.encode_wide());
        }
    }
    let mut stack: Vec<OsString> = Vec::new();
    for comp in comps {
        match comp {
            Component::Normal(part) => stack.push(part.to_os_string()),
            Component::CurDir => {}
            Component::ParentDir => {
                stack.pop();
            }
            Component::Prefix(_) | Component::RootDir => {
                return Err(invalid_input(format!("unsupported path: {}", path.display())));
            }
        }
    }
    if stack.is_empty() {
        out.push(b'\\' as u16);
    } else {
        for part in stack {
            out.push(b'\\' as u16);
            out.extend(part.encode_wide());
        }
    }
    out.push(0);
    Ok(out)
}

fn split_parent_name(path: &Path) -> io::Result<(PathBuf, OsString)> {
    let joined;
    let path = if path.is_absolute() {
        path
    } else {
        joined = std::env::current_dir()?.join(path);
        &joined
    };
    let name = path
        .file_name()
        .filter(|n| !n.is_empty())
        .ok_or_else(|| invalid_input(format!("path has no file name: {}", path.display())))?
        .to_os_string();
    let parent = path
        .parent()
        .filter(|p| !p.as_os_str().is_empty())
        .ok_or_else(|| invalid_input(format!("path has no parent: {}", path.display())))?
        .to_path_buf();
    Ok((parent, name))
}

fn nt_error(status: NTSTATUS) -> io::Error {
    let code = unsafe { RtlNtStatusToDosError(status) };
    io::Error::from_raw_os_error(code as i32)
}

fn status_missing(status: NTSTATUS) -> bool {
    status == STATUS_OBJECT_NAME_NOT_FOUND
        || status == STATUS_NO_SUCH_FILE
        || status == STATUS_OBJECT_PATH_NOT_FOUND
        || status == STATUS_DELETE_PENDING
}

fn error_missing(e: &io::Error) -> bool {
    matches!(e.raw_os_error(), Some(c) if c == ERROR_FILE_NOT_FOUND as i32 || c == ERROR_PATH_NOT_FOUND as i32)
}

fn open_at(parent: &Handle, name: &OsStr, access: u32, options: u32) -> Result<Option<Handle>, io::Error> {
    let mut wide = validate_name(name)?;
    let byte_len = (wide.len() * 2) as u16;
    let us = UNICODE_STRING { Length: byte_len, MaximumLength: byte_len, Buffer: wide.as_mut_ptr() };
    let attempt = |obj_flags: u32| -> (NTSTATUS, HANDLE) {
        let mut oa = OBJECT_ATTRIBUTES::default();
        oa.Length = size_of::<OBJECT_ATTRIBUTES>() as u32;
        oa.RootDirectory = parent.0;
        oa.ObjectName = &us as *const UNICODE_STRING;
        oa.Attributes = OBJ_CASE_INSENSITIVE | obj_flags;
        let mut handle: HANDLE = std::ptr::null_mut();
        let mut iosb = IO_STATUS_BLOCK::default();
        let status = unsafe {
            NtCreateFile(
                &mut handle,
                access,
                &oa,
                &mut iosb,
                std::ptr::null(),
                FILE_ATTRIBUTE_NORMAL,
                FILE_SHARE_READ | FILE_SHARE_WRITE | FILE_SHARE_DELETE,
                FILE_OPEN,
                options,
                std::ptr::null(),
                0,
            )
        };
        (status, handle)
    };
    let (mut status, mut handle) = attempt(OBJ_DONT_REPARSE);
    if status == STATUS_REPARSE_POINT_NOT_RESOLVED {
        (status, handle) = attempt(0);
    }
    if status >= 0 {
        Ok(Some(Handle(handle)))
    } else if status_missing(status) {
        Ok(None)
    } else {
        Err(nt_error(status))
    }
}

fn open_dir_by_path(path: &Path) -> Result<Handle, io::Error> {
    let wide = verbatim_wide(path)?;
    let h = unsafe {
        CreateFileW(
            wide.as_ptr(),
            FILE_LIST_DIRECTORY | FILE_READ_ATTRIBUTES | SYNCHRONIZE,
            FILE_SHARE_READ | FILE_SHARE_WRITE | FILE_SHARE_DELETE,
            std::ptr::null(),
            OPEN_EXISTING,
            FILE_FLAG_BACKUP_SEMANTICS | FILE_FLAG_OPEN_NO_RECALL,
            std::ptr::null_mut(),
        )
    };
    if h == INVALID_HANDLE_VALUE || h.is_null() {
        return Err(io::Error::last_os_error());
    }
    Ok(Handle(h))
}

fn identity(h: &Handle) -> io::Result<(u32, u64)> {
    let mut bh = BY_HANDLE_FILE_INFORMATION::default();
    if unsafe { GetFileInformationByHandle(h.0, &mut bh) } == 0 {
        return Err(io::Error::last_os_error());
    }
    Ok((bh.dwVolumeSerialNumber, ((bh.nFileIndexHigh as u64) << 32) | bh.nFileIndexLow as u64))
}

struct Entry {
    handle: Handle,
    attr: u32,
    reparse: bool,
    is_dir: bool,
    bytes: u64,
    volume: u32,
    index: u64,
}

fn inspect(handle: Handle) -> io::Result<Entry> {
    let mut tag = FILE_ATTRIBUTE_TAG_INFO::default();
    if unsafe {
        GetFileInformationByHandleEx(
            handle.0,
            FileAttributeTagInfo,
            &mut tag as *mut _ as *mut c_void,
            size_of::<FILE_ATTRIBUTE_TAG_INFO>() as u32,
        )
    } == 0
    {
        return Err(io::Error::last_os_error());
    }
    let mut info = FILE_STANDARD_INFO::default();
    if unsafe {
        GetFileInformationByHandleEx(
            handle.0,
            FileStandardInfo,
            &mut info as *mut _ as *mut c_void,
            size_of::<FILE_STANDARD_INFO>() as u32,
        )
    } == 0
    {
        return Err(io::Error::last_os_error());
    }
    let mut bh = BY_HANDLE_FILE_INFORMATION::default();
    if unsafe { GetFileInformationByHandle(handle.0, &mut bh) } == 0 {
        return Err(io::Error::last_os_error());
    }
    Ok(Entry {
        handle,
        attr: tag.FileAttributes,
        reparse: tag.FileAttributes & FILE_ATTRIBUTE_REPARSE_POINT != 0,
        is_dir: info.Directory,
        bytes: info.AllocationSize.max(0) as u64,
        volume: bh.dwVolumeSerialNumber,
        index: ((bh.nFileIndexHigh as u64) << 32) | bh.nFileIndexLow as u64,
    })
}

fn open_child(parent: &Handle, name: &OsStr) -> io::Result<Option<Entry>> {
    let Some(handle) = open_at(parent, name, PRIMARY_ACCESS, PRIMARY_OPTIONS)? else { return Ok(None) };
    inspect(handle).map(Some)
}

fn open_list(parent: &Handle, name: &OsStr) -> io::Result<Option<Handle>> {
    open_at(parent, name, LIST_ACCESS, LIST_OPTIONS)
}

fn list_dir(h: &Handle) -> io::Result<Vec<OsString>> {
    let mut buf: Vec<u64> = vec![0; 8192];
    let mut out = Vec::new();
    loop {
        let ok = unsafe {
            GetFileInformationByHandleEx(
                h.0,
                FileFullDirectoryInfo,
                buf.as_mut_ptr() as *mut c_void,
                (buf.len() * size_of::<u64>()) as u32,
            )
        };
        if ok == 0 {
            let e = io::Error::last_os_error();
            if e.raw_os_error() == Some(ERROR_NO_MORE_FILES as i32) {
                break;
            }
            return Err(e);
        }
        let base = buf.as_ptr() as *const u8;
        let mut offset = 0usize;
        loop {
            let entry = unsafe { base.add(offset) as *const FILE_FULL_DIR_INFO };
            let info = unsafe { &*entry };
            let name_len = info.FileNameLength as usize / 2;
            if name_len == 0 {
                break;
            }
            let name_ptr = unsafe { std::ptr::addr_of!((*entry).FileName) as *const u16 };
            let name = unsafe { std::slice::from_raw_parts(name_ptr, name_len) };
            if name != [0x2e] && name != [0x2e, 0x2e] {
                out.push(OsString::from_wide(name));
            }
            if info.NextEntryOffset == 0 {
                break;
            }
            offset += info.NextEntryOffset as usize;
            if offset >= buf.len() * size_of::<u64>() {
                break;
            }
        }
    }
    Ok(out)
}

fn unsupported_error(e: &io::Error) -> bool {
    matches!(
        e.raw_os_error(),
        Some(c)
            if c == ERROR_INVALID_PARAMETER as i32
                || c == ERROR_INVALID_FUNCTION as i32
                || c == ERROR_NOT_SUPPORTED as i32
                || c == ERROR_CALL_NOT_IMPLEMENTED as i32
                || c == ERROR_INVALID_LEVEL as i32
    )
}

fn clear_readonly(handle: &Handle, attr: u32) -> io::Result<()> {
    let mut attrs = attr & !FILE_ATTRIBUTE_READONLY;
    if attrs == 0 {
        attrs = FILE_ATTRIBUTE_NORMAL;
    }
    let basic = FILE_BASIC_INFO { FileAttributes: attrs, ..Default::default() };
    if unsafe {
        SetFileInformationByHandle(
            handle.0,
            FileBasicInfo,
            &basic as *const _ as *const c_void,
            size_of::<FILE_BASIC_INFO>() as u32,
        )
    } == 0
    {
        return Err(io::Error::last_os_error());
    }
    Ok(())
}

/// Marks the handle's entry for deletion. The primary path uses POSIX semantics, which unlinks
/// the entry at disposition. The legacy delete-on-close fallback completes only when the last
/// handle closes, so an entry still held delete-pending may be counted as removed.
fn dispose(handle: &Handle, attr: u32) -> io::Result<()> {
    let mut ex = FILE_DISPOSITION_INFO_EX {
        Flags: FILE_DISPOSITION_FLAG_DELETE
            | FILE_DISPOSITION_FLAG_POSIX_SEMANTICS
            | FILE_DISPOSITION_FLAG_IGNORE_READONLY_ATTRIBUTE,
    };
    if unsafe {
        SetFileInformationByHandle(
            handle.0,
            FileDispositionInfoEx,
            &ex as *const _ as *const c_void,
            size_of::<FILE_DISPOSITION_INFO_EX>() as u32,
        )
    } != 0
    {
        return Ok(());
    }
    let err = io::Error::last_os_error();
    if !unsupported_error(&err) {
        return Err(err);
    }
    if attr & FILE_ATTRIBUTE_READONLY != 0 {
        clear_readonly(handle, attr)?;
    }
    ex.Flags = FILE_DISPOSITION_FLAG_DELETE | FILE_DISPOSITION_FLAG_POSIX_SEMANTICS;
    if unsafe {
        SetFileInformationByHandle(
            handle.0,
            FileDispositionInfoEx,
            &ex as *const _ as *const c_void,
            size_of::<FILE_DISPOSITION_INFO_EX>() as u32,
        )
    } != 0
    {
        return Ok(());
    }
    let err = io::Error::last_os_error();
    if !unsupported_error(&err) {
        return Err(err);
    }
    let legacy = FILE_DISPOSITION_INFO { DeleteFile: true };
    if unsafe {
        SetFileInformationByHandle(
            handle.0,
            FileDispositionInfo,
            &legacy as *const _ as *const c_void,
            size_of::<FILE_DISPOSITION_INFO>() as u32,
        )
    } != 0
    {
        return Ok(());
    }
    Err(io::Error::last_os_error())
}

#[derive(Default)]
struct Tally {
    files: AtomicU64,
    dirs: AtomicU64,
    bytes: AtomicU64,
    errors: AtomicU64,
    first_error: Mutex<Option<String>>,
}

impl Tally {
    fn fail(&self, name: &OsStr, what: String) {
        self.errors.fetch_add(1, Ordering::Relaxed);
        let mut first = self.first_error.lock().unwrap_or_else(|e| e.into_inner());
        if first.is_none() {
            *first = Some(format!("{}: {}", name.to_string_lossy(), what));
        }
    }
}

const ERASE_THREADS: usize = 4;

fn pool() -> &'static rayon::ThreadPool {
    static POOL: OnceLock<rayon::ThreadPool> = OnceLock::new();
    POOL.get_or_init(|| {
        let n = std::thread::available_parallelism().map_or(4, |n| n.get()).clamp(2, ERASE_THREADS);
        rayon::ThreadPoolBuilder::new()
            .num_threads(n)
            .stack_size(64 << 20)
            .thread_name(|i| format!("poo-erase-{}", i))
            .build()
            .expect("erase thread pool")
    })
}

fn clear(dir: &Handle, volume: u32, t: &Tally, measure: bool) {
    let entries = match list_dir(dir) {
        Ok(v) => v,
        Err(e) => return t.fail(OsStr::new("."), format!("could not list a folder: {}", e)),
    };
    entries.par_iter().for_each(|name| remove_entry(dir, name, volume, t, measure));
}

fn remove_entry(parent: &Handle, name: &OsStr, volume: u32, t: &Tally, measure: bool) {
    match open_child(parent, name) {
        Ok(Some(entry)) => remove_opened(parent, name, entry, volume, t, measure),
        Ok(None) => {}
        Err(e) => t.fail(name, e.to_string()),
    }
}

fn remove_opened(parent: &Handle, name: &OsStr, entry: Entry, volume: u32, t: &Tally, measure: bool) {
    if entry.volume != volume {
        return t.fail(name, "another volume is mounted here; left it".into());
    }
    if entry.reparse {
        let bytes = entry.bytes;
        let result = dispose(&entry.handle, entry.attr);
        drop(entry);
        return match result {
            Ok(()) => {
                t.files.fetch_add(1, Ordering::Relaxed);
                if measure {
                    t.bytes.fetch_add(bytes, Ordering::Relaxed);
                }
            }
            Err(e) => t.fail(name, e.to_string()),
        };
    }
    if entry.is_dir {
        let list = match open_list(parent, name) {
            Ok(Some(h)) => h,
            Ok(None) => return t.fail(name, "disappeared while erasing".into()),
            Err(e) => return t.fail(name, e.to_string()),
        };
        match identity(&list) {
            Ok(id) if id == (entry.volume, entry.index) => {}
            Ok(_) => return t.fail(name, "changed while erasing".into()),
            Err(e) => return t.fail(name, e.to_string()),
        }
        clear(&list, volume, t, measure);
        drop(list);
        let result = dispose(&entry.handle, entry.attr);
        drop(entry);
        return match result {
            Ok(()) => {
                t.dirs.fetch_add(1, Ordering::Relaxed);
            }
            Err(e) => t.fail(name, e.to_string()),
        };
    }
    let bytes = entry.bytes;
    let attr = entry.attr;
    let result = dispose(&entry.handle, attr);
    drop(entry);
    match result {
        Ok(()) => {
            t.files.fetch_add(1, Ordering::Relaxed);
            if measure {
                t.bytes.fetch_add(bytes, Ordering::Relaxed);
            }
        }
        Err(e) => t.fail(name, e.to_string()),
    }
}

/// Erases `path` (a folder tree or a single entry) in parallel. The last component is never
/// followed: a reparse point there is refused. Folders above it are trusted, so callers pass
/// paths they have checked (the clean floor) or own (the graveyard). Errors do not stop the
/// rest; the first one is reported with a count.
pub fn erase(path: &Path, measure: bool) -> Result<Erased, String> {
    let (Some(parent_path), Some(name)) = (path.parent(), path.file_name()) else {
        return Err(format!("cannot erase {}", path.display()));
    };
    let parent_path = if parent_path.as_os_str().is_empty() { Path::new(".") } else { parent_path };
    let parent = match open_dir_by_path(parent_path) {
        Ok(h) => h,
        Err(e) if error_missing(&e) => return Ok(Erased::default()),
        Err(e) => return Err(format!("{}: {}", parent_path.display(), e)),
    };
    let volume = match identity(&parent) {
        Ok((v, _)) => v,
        Err(e) => return Err(e.to_string()),
    };
    let t = Tally::default();
    pool().install(|| match open_child(&parent, name) {
        Ok(None) => {}
        Ok(Some(entry)) if entry.reparse => t.fail(name, "refusing to erase a reparse point".into()),
        Ok(Some(entry)) => remove_opened(&parent, name, entry, volume, &t, measure),
        Err(e) => t.fail(name, e.to_string()),
    });
    let done = Erased {
        files: t.files.load(Ordering::Relaxed),
        dirs: t.dirs.load(Ordering::Relaxed),
        bytes: t.bytes.load(Ordering::Relaxed),
    };
    match t.errors.load(Ordering::Relaxed) {
        0 => Ok(done),
        n => {
            let first = t.first_error.lock().unwrap_or_else(|e| e.into_inner()).take().unwrap_or_default();
            Err(if n == 1 {
                format!("could not erase {}", first)
            } else {
                format!("could not erase {} entries (first: {})", n, first)
            })
        }
    }
}

static SEQ: AtomicU64 = AtomicU64::new(0);

/// A fresh graveyard name; it carries the item's size so the reaper can report it freed
/// without measuring the tree again.
fn grave_name(p: &Path, bytes: Option<u64>) -> String {
    let base = format!(
        "{}-{}-{}-{}",
        crate::util::now(),
        crate::util::short_hash(&p.to_string_lossy()),
        std::process::id(),
        SEQ.fetch_add(1, Ordering::Relaxed)
    );
    match bytes {
        Some(b) => format!("{}-b{}", base, b),
        None => base,
    }
}

/// The size a graveyard entry was buried with.
fn grave_bytes(name: &str) -> Option<u64> {
    name.rsplit_once("-b").and_then(|(_, b)| b.parse().ok())
}

const MOVE_ACCESS: u32 = DELETE | FILE_READ_ATTRIBUTES | FILE_WRITE_ATTRIBUTES | SYNCHRONIZE;
const MOVE_OPTIONS: u32 = PRIMARY_OPTIONS;

/// Renames without ever replacing what is already at `to`. The source is opened as the link
/// itself and refused if it is a reparse point, and the move is done through its handle
/// with a verbatim destination path.
fn rename_new(from: &Path, to: &Path) -> io::Result<()> {
    let (from_parent, from_name) = split_parent_name(from)?;
    let (_, to_name) = split_parent_name(to)?;
    validate_name(&to_name)?;
    let from_dir = open_dir_by_path(&from_parent)?;
    let source = open_at(&from_dir, &from_name, MOVE_ACCESS, MOVE_OPTIONS)?
        .ok_or_else(|| io::Error::from_raw_os_error(ERROR_FILE_NOT_FOUND as i32))?;
    let mut tag = FILE_ATTRIBUTE_TAG_INFO::default();
    if unsafe {
        GetFileInformationByHandleEx(
            source.0,
            FileAttributeTagInfo,
            &mut tag as *mut _ as *mut c_void,
            size_of::<FILE_ATTRIBUTE_TAG_INFO>() as u32,
        )
    } == 0
    {
        return Err(io::Error::last_os_error());
    }
    if tag.FileAttributes & FILE_ATTRIBUTE_REPARSE_POINT != 0 {
        return Err(invalid_input(format!("refusing to move a reparse point: {}", from.display())));
    }
    let full = verbatim_wide(to)?;
    let full = &full[..full.len() - 1];
    let name_bytes = full.len() * 2;
    let header = std::mem::offset_of!(FILE_RENAME_INFO, FileName);
    let total = size_of::<FILE_RENAME_INFO>() + name_bytes;
    let mut buf: Vec<u64> = vec![0; total.div_ceil(size_of::<u64>())];
    let base = buf.as_mut_ptr() as *mut u8;
    let root_off = std::mem::offset_of!(FILE_RENAME_INFO, RootDirectory);
    let len_off = std::mem::offset_of!(FILE_RENAME_INFO, FileNameLength);
    unsafe {
        std::ptr::write_unaligned(base.add(root_off) as *mut HANDLE, std::ptr::null_mut());
        std::ptr::write_unaligned(base.add(len_off) as *mut u32, name_bytes as u32);
        std::ptr::copy_nonoverlapping(full.as_ptr(), base.add(header) as *mut u16, full.len());
    }
    if unsafe {
        SetFileInformationByHandle(source.0, FileRenameInfo, base as *const c_void, total as u32)
    } == 0
    {
        return Err(io::Error::last_os_error());
    }
    Ok(())
}

fn replace_file(from: &Path, to: &Path) -> io::Result<()> {
    let f = verbatim_wide(from)?;
    let t = verbatim_wide(to)?;
    if unsafe { MoveFileExW(f.as_ptr(), t.as_ptr(), MOVEFILE_REPLACE_EXISTING) } == 0 {
        return Err(io::Error::last_os_error());
    }
    Ok(())
}

/// Moves `p` into the graveyard in one rename. Fails without touching `p` when that cannot
/// be done, for example when `p` is on another volume.
pub fn bury(p: &Path, bytes: Option<u64>) -> io::Result<PathBuf> {
    let g = graveyard();
    std::fs::create_dir_all(&g)?;
    let to = g.join(grave_name(p, bytes));
    rename_new(p, &to)?;
    Ok(to)
}

/// A folder in the graveyard the reaper leaves alone (its name starts with a dot) until it is
/// committed, for moves that may have to be undone.
pub struct Staging {
    dir: PathBuf,
    moved: Vec<(PathBuf, PathBuf)>,
    reapable: bool,
}

/// Written into a staging folder before each move: which process staged what from where, so
/// the next clean or `poo gc` can put things back after that process died mid-way.
#[derive(serde::Serialize, serde::Deserialize, Default)]
struct Manifest {
    pid: u32,
    /// (original path, name inside the staging folder)
    moved: Vec<(PathBuf, String)>,
}

const MANIFEST: &str = "poo-staging.json";

fn write_manifest(dir: &Path, moved: &[(PathBuf, PathBuf)]) -> io::Result<()> {
    let m = Manifest {
        pid: std::process::id(),
        moved: moved
            .iter()
            .map(|(from, to)| (from.clone(), to.file_name().map(|n| n.to_string_lossy().to_string()).unwrap_or_default()))
            .collect(),
    };
    let data = serde_json::to_vec(&m).map_err(io::Error::other)?;
    let tmp = dir.join(format!("{}.tmp", MANIFEST));
    std::fs::write(&tmp, data)?;
    replace_file(&tmp, &dir.join(MANIFEST))
}

fn pid_alive(pid: u32) -> bool {
    if pid == 0 {
        return false;
    }
    let h = unsafe { OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION | SYNCHRONIZE, 0, pid) };
    if h.is_null() {
        return io::Error::last_os_error().raw_os_error() == Some(ERROR_ACCESS_DENIED as i32);
    }
    let state = unsafe { WaitForSingleObject(h, 0) };
    unsafe { CloseHandle(h) };
    state == WAIT_TIMEOUT
}

impl Staging {
    /// A staging folder the reaper leaves alone until `commit`.
    pub fn new(label: &Path) -> io::Result<Self> {
        let g = graveyard();
        std::fs::create_dir_all(&g)?;
        let dir = g.join(format!(".staging-{}", grave_name(label, None)));
        std::fs::create_dir(&dir)?;
        if let Err(e) = write_manifest(&dir, &[]) {
            let _ = std::fs::remove_file(dir.join(format!("{}.tmp", MANIFEST)));
            let _ = std::fs::remove_file(dir.join(MANIFEST));
            let _ = std::fs::remove_dir(&dir);
            return Err(e);
        }
        Ok(Self { dir, moved: vec![], reapable: false })
    }

    /// A graveyard entry that is filled in place: a running reaper may start on it at once.
    pub fn grave(label: &Path, bytes: Option<u64>) -> io::Result<Self> {
        let g = graveyard();
        std::fs::create_dir_all(&g)?;
        let dir = g.join(grave_name(label, bytes));
        std::fs::create_dir(&dir)?;
        Ok(Self { dir, moved: vec![], reapable: true })
    }

    /// Moves `p` in, or fails without touching it.
    pub fn take(&mut self, p: &Path) -> io::Result<()> {
        let to = self.dir.join(self.moved.len().to_string());
        if !self.reapable {
            // Recorded before the move: a move the manifest does not name could not go back.
            let mut planned = self.moved.clone();
            planned.push((p.to_path_buf(), to.clone()));
            write_manifest(&self.dir, &planned)?;
        }
        rename_new(p, &to)?;
        self.moved.push((p.to_path_buf(), to));
        Ok(())
    }

    pub fn is_empty(&self) -> bool {
        self.moved.is_empty()
    }

    /// Hands everything to the reaper.
    pub fn commit(self, bytes: Option<u64>) -> io::Result<PathBuf> {
        if self.reapable {
            return Ok(self.dir);
        }
        let to = graveyard().join(grave_name(&self.dir, bytes));
        rename_new(&self.dir, &to)?;
        Ok(to)
    }

    /// Puts everything back. What cannot go back stays in the staging folder, which the
    /// reaper never erases; the error says where.
    pub fn undo(self) -> Result<(), String> {
        let mut stuck = 0;
        for (from, to) in self.moved.iter().rev() {
            if rename_new(to, from).is_err() {
                stuck += 1;
            }
        }
        if stuck == 0 {
            let _ = std::fs::remove_file(self.dir.join(MANIFEST));
            let _ = std::fs::remove_dir(&self.dir);
            Ok(())
        } else {
            Err(format!("{} could not be put back and wait in {}", crate::util::plural(stuck, "folder"), self.dir.display()))
        }
    }
}

/// What a reaper pass erased.
#[derive(Debug, Default, Clone, Copy)]
pub struct Reaped {
    pub freed: u64,
    pub entries: usize,
    pub failed: usize,
}

fn starts_with_dot(name: &OsStr) -> bool {
    name.encode_wide().next() == Some(0x2e)
}

/// Graveyard entries waiting to be erased (staging folders and the lock are not).
pub fn pending() -> Vec<PathBuf> {
    let Ok(rd) = std::fs::read_dir(graveyard()) else { return vec![] };
    rd.flatten().filter(|e| !starts_with_dot(&e.file_name())).map(|e| e.path()).collect()
}

fn staging_dirs() -> Vec<PathBuf> {
    let Ok(rd) = std::fs::read_dir(graveyard()) else { return vec![] };
    rd.flatten()
        .filter(|e| e.file_name().to_string_lossy().starts_with(".staging-"))
        .map(|e| e.path())
        .collect()
}

fn read_manifest(dir: &Path) -> Option<Manifest> {
    serde_json::from_slice(&std::fs::read(dir.join(MANIFEST)).ok()?).ok()
}

/// What `recover_staging` did with staging folders an interrupted clean left behind.
#[derive(Debug, Default, Clone)]
pub struct Recovered {
    /// Folders put back where they were.
    pub restored: usize,
    /// Folders whose place is gone (the worktree was removed), handed to the reaper.
    pub buried: usize,
}

fn staged_name_ok(name: &str) -> bool {
    let mut comps = Path::new(name).components();
    matches!((comps.next(), comps.next()), (Some(Component::Normal(_)), None))
}

/// Staging folders whose clean died before it committed or undid them (a worktree's ignored
/// folders, moved aside before `git worktree remove`): each folder goes back when the folder
/// it came from is still there and nothing took its name, otherwise to the reaper. Staging
/// folders of a running clean, and ones without a manifest, are left alone.
pub fn recover_staging() -> Recovered {
    let mut out = Recovered::default();
    for dir in staging_dirs() {
        let Some(m) = read_manifest(&dir) else { continue };
        if pid_alive(m.pid) {
            continue;
        }
        let mut stuck = 0;
        for (from, name) in &m.moved {
            if !staged_name_ok(name) {
                continue;
            }
            let staged = dir.join(name);
            if std::fs::symlink_metadata(&staged).is_err() {
                continue;
            }
            let home_there = from.parent().is_some_and(|p| std::fs::symlink_metadata(p).is_ok_and(|md| md.is_dir()));
            if home_there && std::fs::symlink_metadata(from).is_err() && rename_new(&staged, from).is_ok() {
                out.restored += 1;
            } else if rename_new(&staged, &graveyard().join(grave_name(from, None))).is_ok() {
                out.buried += 1;
            } else {
                stuck += 1;
            }
        }
        if stuck == 0 {
            let _ = std::fs::remove_file(dir.join(MANIFEST));
            let _ = std::fs::remove_dir(&dir);
        }
    }
    out
}

/// Staging folders nothing will deal with on its own: no manifest, or ones whose clean died
/// and whose folders could not be put back or buried. `poo doctor` lists them.
pub fn staging_leftovers() -> Vec<PathBuf> {
    staging_dirs().into_iter().filter(|d| read_manifest(d).is_none_or(|m| !pid_alive(m.pid))).collect()
}

fn lock_path() -> PathBuf {
    state_dir().join("graveyard.lock")
}

fn open_lock_file_at(path: &Path) -> io::Result<std::fs::File> {
    if let Some(parent) = path.parent() {
        std::fs::create_dir_all(parent)?;
    }
    std::fs::OpenOptions::new().read(true).write(true).create(true).open(path)
}

/// Holds the reaper lock until dropped. One reaper erases at a time; another waits its turn.
struct ReaperLock(std::fs::File);

impl Drop for ReaperLock {
    fn drop(&mut self) {
        let mut ov: OVERLAPPED = unsafe { std::mem::zeroed() };
        unsafe { UnlockFileEx(self.0.as_raw_handle(), 0, 1, 0, &mut ov) };
    }
}

fn reaper_lock_at(path: &Path) -> Option<ReaperLock> {
    let file = open_lock_file_at(path).ok()?;
    let mut ov: OVERLAPPED = unsafe { std::mem::zeroed() };
    if unsafe { LockFileEx(file.as_raw_handle(), LOCKFILE_EXCLUSIVE_LOCK, 0, 1, 0, &mut ov) } == 0 {
        return None;
    }
    Some(ReaperLock(file))
}

fn reaper_lock() -> Option<ReaperLock> {
    reaper_lock_at(&lock_path())
}

fn reaper_running() -> bool {
    let Ok(file) = open_lock_file_at(&lock_path()) else { return false };
    !crate::platform::try_lock_exclusive(&file)
}

/// Erases everything in the graveyard, entries in parallel, until it stays empty. Entries that
/// fail are left for a later run.
pub fn reap() -> Reaped {
    let mut out = Reaped::default();
    let Some(_lock) = reaper_lock() else { return out };
    // What an interrupted clean left staged goes back, or joins what this pass erases.
    recover_staging();
    let mut failed: HashSet<PathBuf> = HashSet::new();
    loop {
        let todo: Vec<PathBuf> = pending().into_iter().filter(|p| !failed.contains(p)).collect();
        if todo.is_empty() {
            break;
        }
        let done: Vec<(PathBuf, Result<u64, String>)> = pool().install(|| {
            todo.par_iter()
                .map(|p| {
                    let known = p.file_name().and_then(|n| grave_bytes(&n.to_string_lossy()));
                    (p.clone(), erase(p, known.is_none()).map(|e| known.unwrap_or(e.bytes)))
                })
                .collect()
        });
        for (p, r) in done {
            match r {
                Ok(b) => {
                    out.freed += b;
                    out.entries += 1;
                }
                Err(e) => {
                    if out.failed == 0 {
                        crate::telemetry::warning("gc", &format!("erasing a graveyard entry failed: {}", e), &[]);
                    }
                    out.failed += 1;
                    failed.insert(p);
                }
            }
        }
    }
    out
}

/// Starts a detached `poo gc` when the graveyard has work. It runs without a console, so
/// the clean returning, ^C in the terminal or the app quitting does not stop it. Only a
/// binary named `poo` spawns one (never a test harness).
pub fn spawn_reaper() -> bool {
    if pending().is_empty() || reaper_running() {
        return false;
    }
    let Ok(exe) = std::env::current_exe() else { return false };
    if exe.file_stem().is_none_or(|n| !poo_stem(n)) {
        return false;
    }
    let mut cmd = std::process::Command::new(exe);
    cmd.args(["gc", "--json"])
        .stdin(std::process::Stdio::null())
        .stdout(std::process::Stdio::null())
        .stderr(std::process::Stdio::null());
    crate::platform::configure_detached(&mut cmd);
    cmd.spawn().is_ok()
}

fn poo_stem(stem: &OsStr) -> bool {
    stem.to_string_lossy().eq_ignore_ascii_case("poo")
}

#[cfg(test)]
mod tests {
    use super::*;

    fn temp_base(name: &str) -> PathBuf {
        let d = std::env::temp_dir().join(format!(
            "poo-delete-unit-{}-{}-{}",
            name,
            std::process::id(),
            SEQ.fetch_add(1, Ordering::Relaxed)
        ));
        std::fs::create_dir_all(&d).unwrap();
        d
    }

    #[test]
    fn grave_names_carry_sizes() {
        let n = grave_name(Path::new(r"C:\a\b"), Some(1234));
        assert_eq!(grave_bytes(&n), Some(1234));
        assert_eq!(grave_bytes(&grave_name(Path::new(r"C:\a\b-b9"), None)), None);
    }

    #[test]
    fn rename_new_never_overwrites_and_propagates_raw_errors() {
        let base = temp_base("rename");
        let src = base.join("src");
        let dst = base.join("dst");
        std::fs::write(&src, b"source").unwrap();
        std::fs::write(&dst, b"destination").unwrap();
        let e = rename_new(&src, &dst).unwrap_err();
        assert!(e.raw_os_error().is_some(), "raw OS error is kept: {e:?}");
        assert_eq!(std::fs::read(&src).unwrap(), b"source");
        assert_eq!(std::fs::read(&dst).unwrap(), b"destination");

        let missing_parent = base.join("no-such-dir").join("dst");
        let e = rename_new(&src, &missing_parent).unwrap_err();
        assert!(matches!(
            e.raw_os_error(),
            Some(c) if c == ERROR_PATH_NOT_FOUND as i32 || c == ERROR_FILE_NOT_FOUND as i32
        ));
        assert_eq!(std::fs::read(&src).unwrap(), b"source");

        let moved = base.join("moved");
        rename_new(&src, &moved).unwrap();
        assert!(!src.exists());
        assert_eq!(std::fs::read(&moved).unwrap(), b"source");
        let _ = std::fs::remove_file(&src);
        let _ = std::fs::remove_file(&dst);
        let _ = std::fs::remove_file(&moved);
        std::fs::remove_dir(&base).unwrap();
    }

    #[test]
    fn reaper_lock_excludes_another_holder() {
        let base = temp_base("lock");
        let path = base.join("state").join("graveyard.lock");
        let lock = reaper_lock_at(&path).expect("first lock");
        let second = open_lock_file_at(&path).unwrap();
        assert!(!crate::platform::try_lock_exclusive(&second), "second handle must not lock");
        drop(lock);
        assert!(crate::platform::try_lock_exclusive(&second), "released lock can be taken");
        drop(second);
        let _ = std::fs::remove_file(&path);
        std::fs::remove_dir(path.parent().unwrap()).unwrap();
        std::fs::remove_dir(&base).unwrap();
    }

    #[test]
    fn staged_names_must_be_one_component() {
        assert!(staged_name_ok("0"));
        assert!(!staged_name_ok(""));
        assert!(!staged_name_ok(".."));
        assert!(!staged_name_ok(r"a\b"));
        assert!(!staged_name_ok("a/b"));
        assert!(!staged_name_ok(r"C:\x"));
    }

    #[test]
    fn entry_names_must_be_one_normal_component() {
        assert!(validate_name(OsStr::new("ok")).is_ok());
        for bad in ["", ".", "..", "a/b", r"a\b", "a:b", "a\0b"] {
            assert!(validate_name(OsStr::new(bad)).is_err(), "{bad:?}");
        }
        let max = "x".repeat(u16::MAX as usize / 2);
        assert!(validate_name(OsStr::new(&max)).is_ok());
        let too_long = "x".repeat(u16::MAX as usize / 2 + 1);
        assert!(validate_name(OsStr::new(&too_long)).is_err());
    }

    fn wide_text(w: &[u16]) -> String {
        assert_eq!(w.last(), Some(&0));
        String::from_utf16_lossy(&w[..w.len() - 1])
    }

    #[test]
    fn win32_paths_are_converted_to_verbatim_form() {
        assert_eq!(wide_text(&verbatim_wide(Path::new(r"C:\a\b")).unwrap()), r"\\?\C:\a\b");
        assert_eq!(wide_text(&verbatim_wide(Path::new(r"C:\")).unwrap()), r"\\?\C:\");
        assert_eq!(
            wide_text(&verbatim_wide(Path::new(r"\\server\share\a\b")).unwrap()),
            r"\\?\UNC\server\share\a\b"
        );
        assert_eq!(wide_text(&verbatim_wide(Path::new(r"\\?\C:\a\b")).unwrap()), r"\\?\C:\a\b");
        assert_eq!(
            wide_text(&verbatim_wide(Path::new(r"\\?\UNC\server\share\a")).unwrap()),
            r"\\?\UNC\server\share\a"
        );
        assert_eq!(wide_text(&verbatim_wide(Path::new(r"C:\a\b\..\c")).unwrap()), r"\\?\C:\a\c");
        assert!(verbatim_wide(Path::new(r"C:relative")).is_err());
        assert!(verbatim_wide(Path::new("bad\0name")).is_err());
        let rel = wide_text(&verbatim_wide(Path::new("relative-name")).unwrap());
        assert!(rel.starts_with(r"\\?\") && rel.ends_with(r"\relative-name"), "{rel}");
    }

    #[test]
    fn reaper_binary_stem_is_exactly_poo() {
        assert!(poo_stem(OsStr::new("poo")));
        assert!(poo_stem(OsStr::new("POO")));
        assert!(!poo_stem(OsStr::new("poo2")));
        assert!(!poo_stem(OsStr::new("poo-debug")));
        assert!(!poo_stem(OsStr::new("windows_delete-abc")));
    }
}
