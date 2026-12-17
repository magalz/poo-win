//! NTFS USN Change Journal parsing and cursor rules. On Windows the journal is
//! read best-effort without elevation; when it is unavailable, wrapped or the
//! volume is not NTFS, callers fall back to a full walk.

use crate::fsevents::VolumeCursor;
use std::ffi::OsString;
use std::path::Path;

pub const USN_REASON_DATA_OVERWRITE: u32 = 0x0000_0001;
pub const USN_REASON_DATA_EXTEND: u32 = 0x0000_0002;
pub const USN_REASON_DATA_TRUNCATION: u32 = 0x0000_0004;
pub const USN_REASON_NAMED_DATA_OVERWRITE: u32 = 0x0000_0010;
pub const USN_REASON_NAMED_DATA_EXTEND: u32 = 0x0000_0020;
pub const USN_REASON_NAMED_DATA_TRUNCATION: u32 = 0x0000_0040;
pub const USN_REASON_FILE_CREATE: u32 = 0x0000_0100;
pub const USN_REASON_FILE_DELETE: u32 = 0x0000_0200;
pub const USN_REASON_EA_CHANGE: u32 = 0x0000_0400;
pub const USN_REASON_SECURITY_CHANGE: u32 = 0x0000_0800;
pub const USN_REASON_RENAME_OLD_NAME: u32 = 0x0000_1000;
pub const USN_REASON_RENAME_NEW_NAME: u32 = 0x0000_2000;
pub const USN_REASON_INDEXABLE_CHANGE: u32 = 0x0000_4000;
pub const USN_REASON_BASIC_INFO_CHANGE: u32 = 0x0000_8000;
pub const USN_REASON_HARD_LINK_CHANGE: u32 = 0x0001_0000;
pub const USN_REASON_COMPRESSION_CHANGE: u32 = 0x0002_0000;
pub const USN_REASON_ENCRYPTION_CHANGE: u32 = 0x0004_0000;
pub const USN_REASON_OBJECT_ID_CHANGE: u32 = 0x0008_0000;
pub const USN_REASON_REPARSE_POINT_CHANGE: u32 = 0x0010_0000;
pub const USN_REASON_STREAM_CHANGE: u32 = 0x0020_0000;
pub const USN_REASON_TRANSACTED_CHANGE: u32 = 0x0040_0000;
pub const USN_REASON_INTEGRITY_CHANGE: u32 = 0x0080_0000;
pub const USN_REASON_DESIRED_STORAGE_CLASS_CHANGE: u32 = 0x0100_0000;
pub const USN_REASON_CLOSE: u32 = 0x8000_0000;

/// Any reason except a bare close counts as a change.
pub fn relevant_reason(reason: u32) -> bool {
    reason & !USN_REASON_CLOSE != 0
}

#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub enum FileId {
    Id64(u64),
    Id128([u8; 16]),
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct UsnRecord {
    pub major: u16,
    pub minor: u16,
    pub file_id: FileId,
    pub parent_id: FileId,
    pub usn: i64,
    pub timestamp: i64,
    pub reason: u32,
    pub source_info: u32,
    pub security_id: u32,
    pub attributes: u32,
    pub name: OsString,
    pub record_len: usize,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct UsnBatch {
    pub next_usn: i64,
    pub records: Vec<UsnRecord>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum ParseError {
    TooShort,
    MalformedLength,
    MalformedRecord,
    UnsupportedVersion(u16),
    InvalidName,
}

impl std::fmt::Display for ParseError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            ParseError::TooShort => write!(f, "USN buffer too short"),
            ParseError::MalformedLength => write!(f, "malformed USN record length"),
            ParseError::MalformedRecord => write!(f, "malformed USN record"),
            ParseError::UnsupportedVersion(v) => write!(f, "unsupported USN record version {}", v),
            ParseError::InvalidName => write!(f, "invalid USN record name"),
        }
    }
}

impl std::error::Error for ParseError {}

const V2_HEADER_LEN: usize = 60;
const V3_HEADER_LEN: usize = 76;
const RECORD_ALIGN: usize = 8;

fn u16_at(buf: &[u8], off: usize) -> Option<u16> {
    Some(u16::from_le_bytes(buf.get(off..off + 2)?.try_into().ok()?))
}

fn u32_at(buf: &[u8], off: usize) -> Option<u32> {
    Some(u32::from_le_bytes(buf.get(off..off + 4)?.try_into().ok()?))
}

fn u64_at(buf: &[u8], off: usize) -> Option<u64> {
    Some(u64::from_le_bytes(buf.get(off..off + 8)?.try_into().ok()?))
}

fn i64_at(buf: &[u8], off: usize) -> Option<i64> {
    Some(i64::from_le_bytes(buf.get(off..off + 8)?.try_into().ok()?))
}

fn file_id_128(buf: &[u8], off: usize) -> Option<FileId> {
    let bytes: [u8; 16] = buf.get(off..off + 16)?.try_into().ok()?;
    Some(FileId::Id128(bytes))
}

fn validate_name(units: &[u16]) -> Result<(), ParseError> {
    let dot = b'.' as u16;
    let slash = b'/' as u16;
    let backslash = b'\\' as u16;
    if units.is_empty() || units == [dot] || units == [dot, dot] {
        return Err(ParseError::InvalidName);
    }
    if units[0] == slash || units[0] == backslash {
        return Err(ParseError::InvalidName);
    }
    if units.iter().any(|&u| u == 0 || u == slash || u == backslash) {
        return Err(ParseError::InvalidName);
    }
    if units.len() >= 2 && units[1] == b':' as u16 && units[0] < 128 && (units[0] as u8 as char).is_ascii_alphabetic() {
        return Err(ParseError::InvalidName);
    }
    Ok(())
}

#[cfg(windows)]
fn decode_name(units: &[u16]) -> Result<OsString, ParseError> {
    use std::os::windows::ffi::OsStringExt;
    validate_name(units)?;
    Ok(OsString::from_wide(units))
}

#[cfg(not(windows))]
fn decode_name(units: &[u16]) -> Result<OsString, ParseError> {
    validate_name(units)?;
    String::from_utf16(units).map(OsString::from).map_err(|_| ParseError::InvalidName)
}

fn lexical_key(path: &Path) -> Option<String> {
    if path.components().any(|c| matches!(c, std::path::Component::ParentDir)) {
        return None;
    }
    Some(crate::scan::path_key(path))
}

fn under_root_keys(path: &Path, roots: &[String]) -> bool {
    let Some(p) = lexical_key(path) else { return false };
    roots.iter().any(|r| crate::scan::key_under(&p, r))
}

/// Parses the output of `FSCTL_READ_USN_JOURNAL`: an 8-byte next-USN header
/// followed by aligned `USN_RECORD` entries.
pub fn parse_usn_buffer(buf: &[u8]) -> Result<UsnBatch, ParseError> {
    if buf.len() < 8 {
        return Err(ParseError::TooShort);
    }
    let next_usn = i64_at(buf, 0).ok_or(ParseError::TooShort)?;
    let records = parse_usn_records(&buf[8..])?;
    Ok(UsnBatch { next_usn, records })
}

/// Parses a sequence of `USN_RECORD_V2` / `USN_RECORD_V3` entries.
pub fn parse_usn_records(buf: &[u8]) -> Result<Vec<UsnRecord>, ParseError> {
    let mut out = Vec::new();
    let mut off = 0usize;
    while off < buf.len() {
        let remaining = buf.len() - off;
        if remaining < 8 {
            if buf[off..].iter().all(|b| *b == 0) {
                break;
            }
            return Err(ParseError::MalformedLength);
        }
        let rec_len = u32_at(buf, off).ok_or(ParseError::MalformedLength)? as usize;
        if rec_len == 0 {
            if buf[off..].iter().all(|b| *b == 0) {
                break;
            }
            return Err(ParseError::MalformedLength);
        }
        if rec_len % RECORD_ALIGN != 0 || rec_len > remaining {
            return Err(ParseError::MalformedLength);
        }
        let rec = &buf[off..off + rec_len];
        let major = u16_at(rec, 4).ok_or(ParseError::MalformedLength)?;
        let minor = u16_at(rec, 6).ok_or(ParseError::MalformedLength)?;
        let (header_len, file_id, parent_id, usn, timestamp, reason, source_info, security_id, attributes, name_len_off, name_off_off) = match major {
            2 => {
                if rec_len < V2_HEADER_LEN {
                    return Err(ParseError::MalformedRecord);
                }
                (
                    V2_HEADER_LEN,
                    FileId::Id64(u64_at(rec, 8).ok_or(ParseError::MalformedRecord)?),
                    FileId::Id64(u64_at(rec, 16).ok_or(ParseError::MalformedRecord)?),
                    i64_at(rec, 24).ok_or(ParseError::MalformedRecord)?,
                    i64_at(rec, 32).ok_or(ParseError::MalformedRecord)?,
                    u32_at(rec, 40).ok_or(ParseError::MalformedRecord)?,
                    u32_at(rec, 44).ok_or(ParseError::MalformedRecord)?,
                    u32_at(rec, 48).ok_or(ParseError::MalformedRecord)?,
                    u32_at(rec, 52).ok_or(ParseError::MalformedRecord)?,
                    56usize,
                    58usize,
                )
            }
            3 => {
                if rec_len < V3_HEADER_LEN {
                    return Err(ParseError::MalformedRecord);
                }
                (
                    V3_HEADER_LEN,
                    file_id_128(rec, 8).ok_or(ParseError::MalformedRecord)?,
                    file_id_128(rec, 24).ok_or(ParseError::MalformedRecord)?,
                    i64_at(rec, 40).ok_or(ParseError::MalformedRecord)?,
                    i64_at(rec, 48).ok_or(ParseError::MalformedRecord)?,
                    u32_at(rec, 56).ok_or(ParseError::MalformedRecord)?,
                    u32_at(rec, 60).ok_or(ParseError::MalformedRecord)?,
                    u32_at(rec, 64).ok_or(ParseError::MalformedRecord)?,
                    u32_at(rec, 68).ok_or(ParseError::MalformedRecord)?,
                    72usize,
                    74usize,
                )
            }
            other => return Err(ParseError::UnsupportedVersion(other)),
        };
        let name_len = u16_at(rec, name_len_off).ok_or(ParseError::MalformedRecord)? as usize;
        let name_off = u16_at(rec, name_off_off).ok_or(ParseError::MalformedRecord)? as usize;
        if name_len % 2 != 0 || name_off < header_len || name_off.checked_add(name_len).map_or(true, |end| end > rec_len) {
            return Err(ParseError::MalformedRecord);
        }
        let units: Vec<u16> = rec[name_off..name_off + name_len]
            .chunks_exact(2)
            .map(|c| u16::from_le_bytes([c[0], c[1]]))
            .collect();
        let name = decode_name(&units)?;
        out.push(UsnRecord {
            major,
            minor,
            file_id,
            parent_id,
            usn,
            timestamp,
            reason,
            source_info,
            security_id,
            attributes,
            name,
            record_len: rec_len,
        });
        off += rec_len;
    }
    Ok(out)
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct JournalInfo {
    pub journal_id: u64,
    pub first_usn: i64,
    pub next_usn: i64,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum ReadPlan {
    Read { start_usn: i64, until_usn: i64 },
    Lost(&'static str),
}

/// Decides whether an existing cursor can be replayed against a journal.
/// Any mismatch, wrap or truncation is `Lost` so the caller does a full walk.
pub fn plan_read(journal: Option<&JournalInfo>, cursor: Option<&VolumeCursor>) -> ReadPlan {
    let Some(j) = journal else {
        return ReadPlan::Lost("journal unavailable");
    };
    let Some(c) = cursor else {
        return ReadPlan::Lost("no cursor");
    };
    if c.journal_id != j.journal_id {
        return ReadPlan::Lost("journal changed");
    }
    if j.first_usn < 0 || j.next_usn < 0 || j.first_usn > j.next_usn {
        return ReadPlan::Lost("journal bounds invalid");
    }
    if c.next_usn < j.first_usn {
        return ReadPlan::Lost("journal wrapped");
    }
    if c.next_usn > j.next_usn {
        return ReadPlan::Lost("checkpoint out of range");
    }
    ReadPlan::Read { start_usn: c.next_usn, until_usn: j.next_usn }
}

/// Builds a snapshot cursor only when every volume has a usable journal.
pub fn snapshot_volumes(journals: &[(String, Option<JournalInfo>)]) -> Option<Vec<VolumeCursor>> {
    let mut out = Vec::with_capacity(journals.len());
    for (volume, info) in journals {
        let info = info.as_ref()?;
        out.push(VolumeCursor { volume: volume.clone(), journal_id: info.journal_id, next_usn: info.next_usn });
    }
    Some(out)
}

#[cfg(windows)]
mod win {
    use super::*;
    use crate::fsevents::{Changes, Cursor};
    use std::collections::HashMap;
    use std::ffi::{c_void, OsString};
    use std::os::windows::ffi::{OsStrExt, OsStringExt};
    use std::path::{Path, PathBuf};
    use std::time::{Duration, Instant};
    use windows_sys::Win32::Foundation::{CloseHandle, GENERIC_READ, HANDLE, INVALID_HANDLE_VALUE};
    use windows_sys::Win32::Storage::FileSystem::{
        CreateFileW, GetFinalPathNameByHandleW, GetVolumeNameForVolumeMountPointW, GetVolumePathNameW, OpenFileById,
        FILE_FLAG_BACKUP_SEMANTICS, FILE_ID_DESCRIPTOR, FILE_ID_DESCRIPTOR_0, FILE_ID_128, FILE_NAME_NORMALIZED, FILE_READ_ATTRIBUTES,
        FILE_READ_DATA, FILE_SHARE_DELETE, FILE_SHARE_READ, FILE_SHARE_WRITE, OPEN_EXISTING, VOLUME_NAME_DOS,
    };
    use windows_sys::Win32::System::Ioctl::{
        FSCTL_QUERY_USN_JOURNAL, FSCTL_READ_USN_JOURNAL, READ_USN_JOURNAL_DATA_V0, USN_JOURNAL_DATA_V0,
    };
    use windows_sys::Win32::System::IO::DeviceIoControl;

    const READ_BUFFER_BYTES: usize = 64 * 1024;
    const MAX_READ_ROUNDS: usize = 100_000;
    const MAX_CHANGED_PATHS: usize = 500_000;

    struct Volume {
        handle: HANDLE,
    }

    impl Drop for Volume {
        fn drop(&mut self) {
            if !self.handle.is_null() && self.handle != INVALID_HANDLE_VALUE {
                unsafe { CloseHandle(self.handle) };
            }
        }
    }

    struct OwnedHandle(HANDLE);

    impl Drop for OwnedHandle {
        fn drop(&mut self) {
            if !self.0.is_null() && self.0 != INVALID_HANDLE_VALUE {
                unsafe { CloseHandle(self.0) };
            }
        }
    }

    fn wide(s: &str) -> Vec<u16> {
        std::ffi::OsStr::new(s).encode_wide().chain(std::iter::once(0)).collect()
    }

    fn mount_root_key(mount: &str) -> Option<String> {
        let b = mount.as_bytes();
        if b.len() == 3 && b[0].is_ascii_alphabetic() && b[1] == b':' && (b[2] == b'\\' || b[2] == b'/') {
            Some(format!("{}:", (b[0] as char).to_ascii_uppercase()))
        } else {
            None
        }
    }

    fn guid_key(name: &str) -> Option<String> {
        let s = name.trim_end_matches('\0').trim_end_matches('\\');
        if s.is_empty() {
            None
        } else {
            Some(s.to_string())
        }
    }

    fn volume_open_path(key: &str) -> String {
        let b = key.as_bytes();
        if b.len() == 2 && b[1] == b':' && b[0].is_ascii_alphabetic() {
            format!(r"\\.\{}", key)
        } else if key.starts_with(r"\\?\") {
            if key.ends_with('\\') {
                key.to_string()
            } else {
                format!("{}\\", key)
            }
        } else {
            key.to_string()
        }
    }

    fn mount_volume_key(path: &Path) -> Option<String> {
        let w = wide(&path.to_string_lossy());
        let mut buf = vec![0u16; 1024];
        let ok = unsafe { GetVolumePathNameW(w.as_ptr(), buf.as_mut_ptr(), buf.len() as u32) };
        if ok == 0 {
            return None;
        }
        let end = buf.iter().position(|c| *c == 0).unwrap_or(buf.len());
        let mut mount = OsString::from_wide(&buf[..end]).to_string_lossy().to_string();
        if let Some(rest) = mount.strip_prefix(r"\\?\UNC\") {
            mount = format!(r"\\{}", rest);
        } else if let Some(rest) = mount.strip_prefix(r"\\?\") {
            mount = rest.to_string();
        }
        if let Some(key) = mount_root_key(&mount) {
            return Some(key);
        }
        let mut mp = mount;
        if !mp.ends_with('\\') && !mp.ends_with('/') {
            mp.push('\\');
        }
        let wm = wide(&mp);
        let mut name = vec![0u16; 1024];
        let ok = unsafe { GetVolumeNameForVolumeMountPointW(wm.as_ptr(), name.as_mut_ptr(), name.len() as u32) };
        if ok == 0 {
            return None;
        }
        let end = name.iter().position(|c| *c == 0).unwrap_or(name.len());
        let guid = OsString::from_wide(&name[..end]).to_string_lossy().to_string();
        guid_key(&guid)
    }

    fn volume_key_for_root(root: &Path) -> Option<String> {
        let s = root.to_string_lossy();
        let stripped = s.strip_prefix(r"\\?\").unwrap_or(&s);
        if stripped.starts_with(r"\\") || stripped.starts_with("UNC\\") {
            return None;
        }
        if let Some(key) = mount_volume_key(root) {
            return Some(key);
        }
        mount_volume_key(Path::new(stripped))
    }

    fn open_volume(key: &str) -> Option<Volume> {
        let open = volume_open_path(key);
        let w = wide(&open);
        let share = FILE_SHARE_READ | FILE_SHARE_WRITE | FILE_SHARE_DELETE;
        let access = [GENERIC_READ, FILE_READ_DATA | FILE_READ_ATTRIBUTES];
        for a in access {
            let h = unsafe { CreateFileW(w.as_ptr(), a, share, std::ptr::null(), OPEN_EXISTING, 0, std::ptr::null_mut()) };
            if !h.is_null() && h != INVALID_HANDLE_VALUE {
                return Some(Volume { handle: h });
            }
        }
        None
    }

    fn query_journal(volume: &Volume) -> Option<JournalInfo> {
        let mut data = USN_JOURNAL_DATA_V0::default();
        let mut returned = 0u32;
        let ok = unsafe {
            DeviceIoControl(
                volume.handle,
                FSCTL_QUERY_USN_JOURNAL,
                std::ptr::null(),
                0,
                &mut data as *mut _ as *mut c_void,
                std::mem::size_of::<USN_JOURNAL_DATA_V0>() as u32,
                &mut returned,
                std::ptr::null_mut(),
            )
        };
        if ok == 0 || (returned as usize) < 40 {
            return None;
        }
        Some(JournalInfo { journal_id: data.UsnJournalID, first_usn: data.FirstUsn, next_usn: data.NextUsn })
    }

    fn group_roots(roots: &[PathBuf]) -> Option<Vec<(String, Vec<PathBuf>, Vec<String>)>> {
        let mut groups: Vec<(String, Vec<PathBuf>, Vec<String>)> = Vec::new();
        for root in roots {
            let canonical = std::fs::canonicalize(root).unwrap_or_else(|_| root.clone());
            let key = volume_key_for_root(&canonical).or_else(|| volume_key_for_root(root))?;
            let comp = lexical_key(&canonical)?;
            if let Some(g) = groups.iter_mut().find(|g| g.0 == key) {
                g.1.push(canonical);
                g.2.push(comp);
            } else {
                groups.push((key, vec![canonical], vec![comp]));
            }
        }
        Some(groups)
    }

    pub fn snapshot(roots: &[PathBuf]) -> Option<Cursor> {
        let groups = group_roots(roots)?;
        let mut infos: Vec<(String, Option<JournalInfo>)> = Vec::with_capacity(groups.len());
        for (key, _, _) in &groups {
            let info = open_volume(key).and_then(|v| query_journal(&v));
            infos.push((key.clone(), info));
        }
        let volumes = snapshot_volumes(&infos)?;
        Some(Cursor { event_id: 0, volumes })
    }

    fn open_by_id(volume: &Volume, id: &FileId) -> Option<OwnedHandle> {
        let mut desc = FILE_ID_DESCRIPTOR { dwSize: std::mem::size_of::<FILE_ID_DESCRIPTOR>() as u32, ..Default::default() };
        match id {
            FileId::Id64(v) => {
                desc.Type = windows_sys::Win32::Storage::FileSystem::FileIdType;
                desc.Anonymous = FILE_ID_DESCRIPTOR_0 { FileId: *v as i64 };
            }
            FileId::Id128(bytes) => {
                desc.Type = windows_sys::Win32::Storage::FileSystem::ExtendedFileIdType;
                desc.Anonymous = FILE_ID_DESCRIPTOR_0 { ExtendedFileId: FILE_ID_128 { Identifier: *bytes } };
            }
        }
        let h = unsafe {
            OpenFileById(
                volume.handle,
                &desc,
                FILE_READ_ATTRIBUTES,
                FILE_SHARE_READ | FILE_SHARE_WRITE | FILE_SHARE_DELETE,
                std::ptr::null(),
                FILE_FLAG_BACKUP_SEMANTICS,
            )
        };
        (!h.is_null() && h != INVALID_HANDLE_VALUE).then_some(OwnedHandle(h))
    }

    fn handle_path(h: HANDLE) -> Option<PathBuf> {
        let mut buf = vec![0u16; 512];
        loop {
            let n = unsafe { GetFinalPathNameByHandleW(h, buf.as_mut_ptr(), buf.len() as u32, FILE_NAME_NORMALIZED | VOLUME_NAME_DOS) };
            if n == 0 {
                return None;
            }
            if (n as usize) < buf.len() {
                let s = OsString::from_wide(&buf[..n as usize]);
                return Some(PathBuf::from(s));
            }
            buf.resize(n as usize + 1, 0);
        }
    }

    struct Resolver<'a> {
        volume: &'a Volume,
        parents: HashMap<FileId, Option<PathBuf>>,
    }

    impl<'a> Resolver<'a> {
        fn new(volume: &'a Volume) -> Self {
            Resolver { volume, parents: HashMap::new() }
        }

        fn parent_path(&mut self, id: &FileId) -> Option<PathBuf> {
            if let Some(p) = self.parents.get(id) {
                return p.clone();
            }
            let p = open_by_id(self.volume, id).and_then(|h| handle_path(h.0));
            self.parents.insert(id.clone(), p.clone());
            p
        }

        fn path_for(&mut self, rec: &UsnRecord) -> Option<PathBuf> {
            let mut p = self.parent_path(&rec.parent_id)?;
            p.push(&rec.name);
            if p.components().any(|c| matches!(c, std::path::Component::ParentDir)) {
                return None;
            }
            Some(p)
        }
    }

    enum ReadOutcome {
        Done,
        Lost,
        Timeout,
    }

    #[allow(clippy::too_many_arguments)]
    fn read_volume(
        volume: &Volume,
        journal_id: u64,
        start_usn: i64,
        until_usn: i64,
        roots: &[String],
        paths: &mut Vec<PathBuf>,
        started: Instant,
        timeout: Duration,
    ) -> ReadOutcome {
        let mut resolver = Resolver::new(volume);
        let mut pos = start_usn;
        let mut out = vec![0u8; READ_BUFFER_BYTES];
        let mut rounds = 0usize;
        while pos < until_usn {
            if started.elapsed() > timeout {
                return ReadOutcome::Timeout;
            }
            rounds += 1;
            if rounds > MAX_READ_ROUNDS {
                return ReadOutcome::Timeout;
            }
            let input = READ_USN_JOURNAL_DATA_V0 {
                StartUsn: pos,
                ReasonMask: u32::MAX,
                ReturnOnlyOnClose: 0,
                Timeout: 0,
                BytesToWaitFor: 0,
                UsnJournalID: journal_id,
            };
            let mut returned = 0u32;
            let ok = unsafe {
                DeviceIoControl(
                    volume.handle,
                    FSCTL_READ_USN_JOURNAL,
                    &input as *const _ as *const c_void,
                    std::mem::size_of::<READ_USN_JOURNAL_DATA_V0>() as u32,
                    out.as_mut_ptr() as *mut c_void,
                    out.len() as u32,
                    &mut returned,
                    std::ptr::null_mut(),
                )
            };
            if ok == 0 {
                return ReadOutcome::Lost;
            }
            let got = returned as usize;
            if got < 8 || got > out.len() {
                return ReadOutcome::Lost;
            }
            let batch = match parse_usn_buffer(&out[..got]) {
                Ok(b) => b,
                Err(_) => return ReadOutcome::Lost,
            };
            for rec in &batch.records {
                if rec.usn >= until_usn {
                    continue;
                }
                if rec.usn < pos {
                    continue;
                }
                if !relevant_reason(rec.reason) {
                    continue;
                }
                let Some(path) = resolver.path_for(rec) else {
                    return ReadOutcome::Lost;
                };
                if under_root_keys(&path, roots) {
                    paths.push(path);
                    if paths.len() > MAX_CHANGED_PATHS {
                        return ReadOutcome::Timeout;
                    }
                }
            }
            if batch.next_usn <= pos {
                return ReadOutcome::Lost;
            }
            pos = batch.next_usn.min(until_usn);
        }
        ReadOutcome::Done
    }

    pub fn changes_since(roots: &[PathBuf], cursor: &Cursor, timeout: Duration) -> Option<Changes> {
        let started = Instant::now();
        let Some(groups) = group_roots(roots) else {
            return Some(Changes { paths: vec![], rescan_dirs: vec![], lost: true, cursor: None });
        };
        let mut new_volumes: Vec<VolumeCursor> = Vec::with_capacity(groups.len());
        let mut paths: Vec<PathBuf> = Vec::new();
        for (key, _, comp_roots) in groups {
            let Some(vc) = cursor.volumes.iter().find(|v| v.volume == key) else {
                return Some(Changes { paths: vec![], rescan_dirs: vec![], lost: true, cursor: None });
            };
            let Some(volume) = open_volume(&key) else {
                return Some(Changes { paths: vec![], rescan_dirs: vec![], lost: true, cursor: None });
            };
            let Some(journal) = query_journal(&volume) else {
                return Some(Changes { paths: vec![], rescan_dirs: vec![], lost: true, cursor: None });
            };
            match plan_read(Some(&journal), Some(vc)) {
                ReadPlan::Lost(_) => return Some(Changes { paths: vec![], rescan_dirs: vec![], lost: true, cursor: None }),
                ReadPlan::Read { start_usn, until_usn } => {
                    if start_usn < until_usn {
                        match read_volume(&volume, journal.journal_id, start_usn, until_usn, &comp_roots, &mut paths, started, timeout) {
                            ReadOutcome::Done => {}
                            ReadOutcome::Lost => return Some(Changes { paths: vec![], rescan_dirs: vec![], lost: true, cursor: None }),
                            ReadOutcome::Timeout => return None,
                        }
                    }
                    new_volumes.push(VolumeCursor { volume: key, journal_id: journal.journal_id, next_usn: until_usn });
                }
            }
        }
        paths.sort();
        paths.dedup();
        Some(Changes {
            paths,
            rescan_dirs: vec![],
            lost: false,
            cursor: Some(Cursor { event_id: 0, volumes: new_volumes }),
        })
    }

    #[cfg(test)]
    mod win_tests {
        use super::*;

        #[test]
        fn volume_key_conversion() {
            assert_eq!(mount_root_key(r"C:\"), Some("C:".into()));
            assert_eq!(mount_root_key(r"d:\"), Some("D:".into()));
            assert_eq!(mount_root_key(r"C:/"), Some("C:".into()));
            assert_eq!(mount_root_key(r"C:\mnt\"), None);
            assert_eq!(mount_root_key(r"C:\mnt"), None);
            assert_eq!(mount_root_key(r"\\server\share\"), None);
            let guid = r"\\?\Volume{01234567-89ab-cdef-0123-456789abcdef}";
            assert_eq!(guid_key(&format!("{}\\", guid)), Some(guid.to_string()));
            assert_eq!(guid_key(&format!("{}\0\0", guid)), Some(guid.to_string()));
            assert_eq!(guid_key(r"\\?\Volume{x}\"), Some(r"\\?\Volume{x}".into()));
            assert_eq!(guid_key(""), None);
        }

        #[test]
        fn volume_open_path_shapes() {
            assert_eq!(volume_open_path("C:"), r"\\.\C:");
            let guid = r"\\?\Volume{01234567-89ab-cdef-0123-456789abcdef}";
            assert_eq!(volume_open_path(guid), format!("{}\\", guid));
            assert_eq!(volume_open_path(&format!("{}\\", guid)), format!("{}\\", guid));
        }

        #[test]
        fn mount_path_for_drive_root() {
            assert_eq!(mount_volume_key(Path::new(r"C:\")), Some("C:".into()));
            assert_eq!(volume_key_for_root(Path::new(r"\\?\C:\")), Some("C:".into()));
        }
    }
}

#[cfg(windows)]
pub use win::{changes_since, snapshot};

#[cfg(test)]
mod tests {
    use super::*;
    use crate::fsevents::Cursor;

    fn v2_record_units(file_id: u64, parent_id: u64, usn: i64, reason: u32, units: &[u16]) -> Vec<u8> {
        let name_len = units.len() * 2;
        let raw = V2_HEADER_LEN + name_len;
        let len = (raw + 7) & !7;
        let mut b = vec![0u8; len];
        b[0..4].copy_from_slice(&(len as u32).to_le_bytes());
        b[4..6].copy_from_slice(&2u16.to_le_bytes());
        b[6..8].copy_from_slice(&0u16.to_le_bytes());
        b[8..16].copy_from_slice(&file_id.to_le_bytes());
        b[16..24].copy_from_slice(&parent_id.to_le_bytes());
        b[24..32].copy_from_slice(&usn.to_le_bytes());
        b[32..40].copy_from_slice(&133_000_000_000_000_000i64.to_le_bytes());
        b[40..44].copy_from_slice(&reason.to_le_bytes());
        b[44..48].copy_from_slice(&7u32.to_le_bytes());
        b[48..52].copy_from_slice(&9u32.to_le_bytes());
        b[52..56].copy_from_slice(&0x20u32.to_le_bytes());
        b[56..58].copy_from_slice(&(name_len as u16).to_le_bytes());
        b[58..60].copy_from_slice(&(V2_HEADER_LEN as u16).to_le_bytes());
        for (i, u) in units.iter().enumerate() {
            b[60 + 2 * i..62 + 2 * i].copy_from_slice(&u.to_le_bytes());
        }
        b
    }

    fn v2_record(file_id: u64, parent_id: u64, usn: i64, reason: u32, name: &str) -> Vec<u8> {
        let units: Vec<u16> = name.encode_utf16().collect();
        v2_record_units(file_id, parent_id, usn, reason, &units)
    }

    fn v3_record(file_id: [u8; 16], parent_id: [u8; 16], usn: i64, reason: u32, name: &str) -> Vec<u8> {
        let units: Vec<u16> = name.encode_utf16().collect();
        let name_len = units.len() * 2;
        let raw = V3_HEADER_LEN + name_len;
        let len = (raw + 7) & !7;
        let mut b = vec![0u8; len];
        b[0..4].copy_from_slice(&(len as u32).to_le_bytes());
        b[4..6].copy_from_slice(&3u16.to_le_bytes());
        b[6..8].copy_from_slice(&0u16.to_le_bytes());
        b[8..24].copy_from_slice(&file_id);
        b[24..40].copy_from_slice(&parent_id);
        b[40..48].copy_from_slice(&usn.to_le_bytes());
        b[48..56].copy_from_slice(&42i64.to_le_bytes());
        b[56..60].copy_from_slice(&reason.to_le_bytes());
        b[60..64].copy_from_slice(&11u32.to_le_bytes());
        b[64..68].copy_from_slice(&12u32.to_le_bytes());
        b[68..72].copy_from_slice(&0x10u32.to_le_bytes());
        b[72..74].copy_from_slice(&(name_len as u16).to_le_bytes());
        b[74..76].copy_from_slice(&(V3_HEADER_LEN as u16).to_le_bytes());
        for (i, u) in units.iter().enumerate() {
            b[76 + 2 * i..78 + 2 * i].copy_from_slice(&u.to_le_bytes());
        }
        b
    }

    fn buffer(next_usn: i64, records: &[Vec<u8>]) -> Vec<u8> {
        let mut b = next_usn.to_le_bytes().to_vec();
        for r in records {
            b.extend_from_slice(r);
        }
        b
    }

    #[test]
    fn parses_v2_buffer() {
        let r1 = v2_record(0x1234_5678_9abc_def0, 0x0000_0000_0000_0005, 100, USN_REASON_FILE_CREATE | USN_REASON_CLOSE, "hello.txt");
        let r2 = v2_record(0x2222, 0x0000_0000_0000_0005, 200, USN_REASON_RENAME_NEW_NAME, "renamed-with-longer-name.txt");
        let buf = buffer(300, &[r1.clone(), r2.clone()]);
        let batch = parse_usn_buffer(&buf).unwrap();
        assert_eq!(batch.next_usn, 300);
        assert_eq!(batch.records.len(), 2);
        let a = &batch.records[0];
        assert_eq!(a.major, 2);
        assert_eq!(a.file_id, FileId::Id64(0x1234_5678_9abc_def0));
        assert_eq!(a.parent_id, FileId::Id64(5));
        assert_eq!(a.usn, 100);
        assert_eq!(a.reason, USN_REASON_FILE_CREATE | USN_REASON_CLOSE);
        assert_eq!(a.name, "hello.txt");
        assert_eq!(a.record_len % 8, 0);
        assert_eq!(a.record_len, r1.len());
        let b = &batch.records[1];
        assert_eq!(b.usn, 200);
        assert_eq!(b.name, "renamed-with-longer-name.txt");
        assert_eq!(b.reason, USN_REASON_RENAME_NEW_NAME);
    }

    #[test]
    fn parses_v3_buffer_and_alignment() {
        let id = [9u8; 16];
        let parent = [3u8; 16];
        let mut r = v3_record(id, parent, 512, USN_REASON_DATA_EXTEND | USN_REASON_CLOSE, "a.dat");
        let padded = r.len();
        r.extend_from_slice(&[0u8; 7]);
        let buf = buffer(1024, &[r]);
        let batch = parse_usn_buffer(&buf).unwrap();
        assert_eq!(batch.next_usn, 1024);
        assert_eq!(batch.records.len(), 1);
        let rec = &batch.records[0];
        assert_eq!(rec.major, 3);
        assert_eq!(rec.file_id, FileId::Id128(id));
        assert_eq!(rec.parent_id, FileId::Id128(parent));
        assert_eq!(rec.usn, 512);
        assert_eq!(rec.name, "a.dat");
        assert_eq!(rec.record_len, padded);
    }

    #[test]
    fn ignores_zero_padding_tail() {
        let r = v2_record(1, 5, 10, USN_REASON_FILE_CREATE, "x");
        let mut buf = buffer(20, &[r]);
        buf.extend_from_slice(&[0u8; 4]);
        assert_eq!(parse_usn_buffer(&buf).unwrap().records.len(), 1);
        buf.extend_from_slice(&[0u8; 8]);
        assert_eq!(parse_usn_buffer(&buf).unwrap().records.len(), 1);
    }

    #[test]
    fn rejects_malformed_lengths_and_unknown_versions() {
        assert_eq!(parse_usn_buffer(&[0u8; 7]), Err(ParseError::TooShort));

        let mut wrong_align = v2_record(1, 5, 10, USN_REASON_FILE_CREATE, "x");
        assert_eq!(wrong_align.len() % 8, 0);
        let bad_len = (wrong_align.len() - 1) as u32;
        wrong_align[0..4].copy_from_slice(&bad_len.to_le_bytes());
        assert_eq!(parse_usn_records(&wrong_align), Err(ParseError::MalformedLength));

        let mut too_long = v2_record(1, 5, 10, USN_REASON_FILE_CREATE, "x");
        let too_long_len = (too_long.len() + 8) as u32;
        too_long[0..4].copy_from_slice(&too_long_len.to_le_bytes());
        assert_eq!(parse_usn_records(&too_long), Err(ParseError::MalformedLength));

        let mut with_junk = vec![0u8; 16];
        with_junk.extend_from_slice(&[1, 2, 3, 4]);
        assert_eq!(parse_usn_records(&with_junk), Err(ParseError::MalformedLength));

        let mut bad_name = v2_record(1, 5, 10, USN_REASON_FILE_CREATE, "x");
        bad_name[56..58].copy_from_slice(&3u16.to_le_bytes());
        assert_eq!(parse_usn_records(&bad_name), Err(ParseError::MalformedRecord));

        let mut bad_offset = v2_record(1, 5, 10, USN_REASON_FILE_CREATE, "x");
        bad_offset[58..60].copy_from_slice(&200u16.to_le_bytes());
        assert_eq!(parse_usn_records(&bad_offset), Err(ParseError::MalformedRecord));

        let mut bad_version = v2_record(1, 5, 10, USN_REASON_FILE_CREATE, "x");
        bad_version[4..6].copy_from_slice(&4u16.to_le_bytes());
        assert_eq!(parse_usn_records(&bad_version), Err(ParseError::UnsupportedVersion(4)));

        let r = v2_record(1, 5, 10, USN_REASON_FILE_CREATE, "x");
        let truncated = r[..r.len() - 4].to_vec();
        assert_eq!(parse_usn_records(&truncated), Err(ParseError::MalformedLength));
    }

    #[test]
    fn reason_flags() {
        assert!(!relevant_reason(0));
        assert!(!relevant_reason(USN_REASON_CLOSE));
        assert!(relevant_reason(USN_REASON_CLOSE | USN_REASON_FILE_CREATE));
        for r in [
            USN_REASON_DATA_OVERWRITE,
            USN_REASON_DATA_EXTEND,
            USN_REASON_DATA_TRUNCATION,
            USN_REASON_NAMED_DATA_OVERWRITE,
            USN_REASON_NAMED_DATA_EXTEND,
            USN_REASON_NAMED_DATA_TRUNCATION,
            USN_REASON_FILE_CREATE,
            USN_REASON_FILE_DELETE,
            USN_REASON_EA_CHANGE,
            USN_REASON_SECURITY_CHANGE,
            USN_REASON_RENAME_OLD_NAME,
            USN_REASON_RENAME_NEW_NAME,
            USN_REASON_BASIC_INFO_CHANGE,
            USN_REASON_HARD_LINK_CHANGE,
            USN_REASON_COMPRESSION_CHANGE,
            USN_REASON_ENCRYPTION_CHANGE,
            USN_REASON_OBJECT_ID_CHANGE,
            USN_REASON_REPARSE_POINT_CHANGE,
            USN_REASON_STREAM_CHANGE,
            USN_REASON_TRANSACTED_CHANGE,
            USN_REASON_INTEGRITY_CHANGE,
        ] {
            assert!(relevant_reason(r), "reason {:#x}", r);
        }
    }

    #[test]
    fn rejects_malicious_record_names() {
        let bad: Vec<Vec<u16>> = vec![
            vec![],
            ".".encode_utf16().collect(),
            "..".encode_utf16().collect(),
            "a/b".encode_utf16().collect(),
            "a\\b".encode_utf16().collect(),
            vec![b'a' as u16, 0, b'b' as u16],
            "C:evil".encode_utf16().collect(),
            "\\evil".encode_utf16().collect(),
            "/evil".encode_utf16().collect(),
        ];
        for units in bad {
            let r = v2_record_units(1, 5, 10, USN_REASON_FILE_CREATE, &units);
            assert_eq!(parse_usn_records(&r), Err(ParseError::InvalidName), "units {:?}", units);
        }
        for good in [".hidden", "..data", "a b", "target"] {
            let r = v2_record(1, 5, 10, USN_REASON_FILE_CREATE, good);
            let batch = parse_usn_records(&r).unwrap();
            assert_eq!(batch[0].name, OsString::from(good));
        }
    }

    #[test]
    fn preserves_unpaired_surrogates_or_rejects() {
        let units = [b'a' as u16, 0xD800, b'b' as u16];
        let r = v2_record_units(1, 5, 10, USN_REASON_FILE_CREATE, &units);
        #[cfg(windows)]
        {
            use std::os::windows::ffi::OsStrExt;
            let batch = parse_usn_records(&r).unwrap();
            let got: Vec<u16> = batch[0].name.encode_wide().collect();
            assert_eq!(got, units);
        }
        #[cfg(not(windows))]
        {
            assert_eq!(parse_usn_records(&r), Err(ParseError::InvalidName));
        }
    }

    #[cfg(windows)]
    #[test]
    fn roots_check_normalizes_and_rejects_parent_components() {
        let roots = vec![crate::scan::path_key(Path::new(r"C:\Users\Dev\proj"))];
        assert!(under_root_keys(Path::new(r"\\?\C:\Users\Dev\proj\target\debug\a.bin"), &roots));
        assert!(under_root_keys(Path::new(r"c:\users\dev\PROJ"), &roots));
        assert!(!under_root_keys(Path::new(r"C:\Users\Dev\proj2\x"), &roots));
        assert!(!under_root_keys(Path::new(r"C:\Users\Dev\proj\..\..\secret"), &roots));
        let verbatim = vec![crate::scan::path_key(Path::new(r"\\?\C:\Users\Dev\proj"))];
        assert!(under_root_keys(Path::new(r"C:\Users\Dev\proj\a"), &verbatim));
        assert!(!under_root_keys(Path::new(r"C:\Users\Dev\proj\..\other"), &verbatim));
    }

    fn vc(volume: &str, journal_id: u64, next_usn: i64) -> VolumeCursor {
        VolumeCursor { volume: volume.into(), journal_id, next_usn }
    }

    #[test]
    fn plan_read_validates_cursor_and_journal() {
        let j = JournalInfo { journal_id: 7, first_usn: 100, next_usn: 500 };
        assert_eq!(plan_read(Some(&j), Some(&vc("C:", 7, 100))), ReadPlan::Read { start_usn: 100, until_usn: 500 });
        assert_eq!(plan_read(Some(&j), Some(&vc("C:", 7, 500))), ReadPlan::Read { start_usn: 500, until_usn: 500 });
        assert_eq!(plan_read(Some(&j), Some(&vc("C:", 8, 100))), ReadPlan::Lost("journal changed"));
        assert_eq!(plan_read(Some(&j), Some(&vc("C:", 7, 99))), ReadPlan::Lost("journal wrapped"));
        assert_eq!(plan_read(Some(&j), Some(&vc("C:", 7, 501))), ReadPlan::Lost("checkpoint out of range"));
        assert_eq!(plan_read(None, Some(&vc("C:", 7, 100))), ReadPlan::Lost("journal unavailable"));
        assert_eq!(plan_read(Some(&j), None), ReadPlan::Lost("no cursor"));
        let bad = JournalInfo { journal_id: 7, first_usn: 600, next_usn: 500 };
        assert_eq!(plan_read(Some(&bad), Some(&vc("C:", 7, 550))), ReadPlan::Lost("journal bounds invalid"));
    }

    #[test]
    fn snapshot_requires_every_volume_journal() {
        let info = JournalInfo { journal_id: 1, first_usn: 0, next_usn: 42 };
        let ok = snapshot_volumes(&[("C:".into(), Some(info)), ("D:".into(), Some(JournalInfo { journal_id: 2, first_usn: 5, next_usn: 9 }))]).unwrap();
        assert_eq!(ok, vec![vc("C:", 1, 42), vc("D:", 2, 9)]);
        assert_eq!(snapshot_volumes(&[("C:".into(), Some(info)), ("E:".into(), None)]), None);
        assert_eq!(snapshot_volumes(&[]), Some(vec![]));
    }

    #[test]
    fn cursor_serde_is_backward_compatible() {
        let c: Cursor = serde_json::from_str(r#"{"event_id":123}"#).unwrap();
        assert_eq!(c, Cursor { event_id: 123, volumes: vec![] });
        let c = Cursor { event_id: 0, volumes: vec![vc("C:", 7, 99)] };
        let s = serde_json::to_string(&c).unwrap();
        assert!(s.contains("\"volumes\""));
        assert_eq!(serde_json::from_str::<Cursor>(&s).unwrap(), c);
    }
}
