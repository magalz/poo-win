//! Moving an item to the Windows Recycle Bin through the shell's file operation.

use std::path::Path;

/// The reason a path cannot be handed to the shell's Recycle Bin operation.
pub fn check_trash_path(path: &Path) -> Result<(), String> {
    if !path.is_absolute() {
        return Err("path is not absolute".into());
    }
    if path.components().any(|c| matches!(c, std::path::Component::ParentDir)) {
        return Err("path contains `..`".into());
    }
    if path.file_name().is_none() {
        return Err("that is a drive root, not an item".into());
    }
    #[cfg(windows)]
    {
        use std::path::{Component, Prefix};
        let mut components = path.components();
        match (components.next(), components.next()) {
            (Some(Component::Prefix(prefix)), Some(Component::RootDir)) => match prefix.kind() {
                Prefix::Disk(_) => {}
                _ => return Err("network and device paths cannot be recycled".into()),
            },
            (Some(Component::Prefix(prefix)), _) => match prefix.kind() {
                Prefix::Disk(_) => {}
                _ => return Err("network and device paths cannot be recycled".into()),
            },
            _ => return Err("path must be on a local drive".into()),
        }
        if crate::floor_windows::reparse_ancestor(path).is_some() {
            return Err("a folder above it is a symlink, junction or reparse point".into());
        }
        if crate::platform::is_reparse_or_cloud(path) {
            return Err("is a symlink, junction, cloud placeholder or reparse point".into());
        }
    }
    Ok(())
}

#[cfg(windows)]
mod imp {
    use super::check_trash_path;
    use std::os::windows::ffi::OsStrExt;
    use std::path::{Component, Path, PathBuf, Prefix};
    use std::sync::atomic::{AtomicU8, Ordering};
    use std::sync::Arc;
    use windows::core::{IUnknown, IUnknown_Vtbl, Interface, HRESULT, PCWSTR};
    use windows::Win32::Foundation::{E_FAIL, E_NOINTERFACE, E_POINTER, HWND, S_OK};
    use windows::Win32::System::Com::{
        CoCreateInstance, CoInitializeEx, CoUninitialize, CLSCTX_ALL, COINIT_APARTMENTTHREADED,
    };
    use windows::Win32::UI::Shell::{
        FileOperation, IFileOperation, IFileOperationProgressSink, IFileOperationProgressSink_Vtbl, IShellItem,
        SHCreateItemFromParsingName, SHQueryRecycleBinW, SHQUERYRBINFO, FOF_ALLOWUNDO, FOF_NOCONFIRMATION,
        FOF_NOCONFIRMMKDIR, FOF_NOERRORUI, FOF_SILENT, TSF_DELETE_RECYCLE_IF_POSSIBLE,
    };
    use windows_sys::Win32::Foundation::{ERROR_FILE_NOT_FOUND, ERROR_PATH_NOT_FOUND, ERROR_SUCCESS};
    use windows_sys::Win32::Storage::FileSystem::GetVolumeNameForVolumeMountPointW;
    use windows_sys::Win32::System::Registry::{
        RegCloseKey, RegOpenKeyExW, RegQueryValueExW, HKEY, HKEY_CURRENT_USER, HKEY_LOCAL_MACHINE,
        KEY_READ, KEY_WOW64_64KEY, REG_DWORD,
    };

    fn wide(s: &std::ffi::OsStr) -> Vec<u16> {
        s.encode_wide().chain(std::iter::once(0)).collect()
    }

    fn display_path(path: &Path) -> String {
        let text = path.to_string_lossy();
        if let Some(rest) = text.strip_prefix(r"\\?\UNC\") {
            format!(r"\\{}", rest)
        } else {
            text.strip_prefix(r"\\?\").unwrap_or(&text).to_string()
        }
    }

    fn volume_root(path: &Path) -> Option<PathBuf> {
        let display = display_path(path);
        let p = Path::new(&display);
        let mut components = p.components();
        match (components.next(), components.next()) {
            (Some(Component::Prefix(prefix)), Some(Component::RootDir)) => match prefix.kind() {
                Prefix::Disk(_) => Some(PathBuf::from(format!(r"{}\", prefix.as_os_str().to_string_lossy()))),
                _ => None,
            },
            _ => None,
        }
    }

    fn query_bin(root: &Path) -> Result<(), String> {
        let w = wide(root.as_os_str());
        let mut info = SHQUERYRBINFO {
            cbSize: std::mem::size_of::<SHQUERYRBINFO>() as u32,
            i64Size: 0,
            i64NumItems: 0,
        };
        unsafe { SHQueryRecycleBinW(PCWSTR(w.as_ptr()), &mut info) }
            .map(|_| ())
            .map_err(|e| format!("the Recycle Bin is not available on this drive: {}", e))
    }

    fn reg_dword(root: HKEY, subkey: &str, value: &str) -> Result<Option<u32>, String> {
        let subkey_w = wide(std::ffi::OsStr::new(subkey));
        let value_w = wide(std::ffi::OsStr::new(value));
        let mut attempts = [KEY_READ | KEY_WOW64_64KEY, KEY_READ];
        let mut opened: Option<HKEY> = None;
        let mut last_error = 0u32;
        for access in attempts.iter_mut() {
            let mut key: HKEY = std::ptr::null_mut();
            let err = unsafe { RegOpenKeyExW(root, subkey_w.as_ptr(), 0, *access, &mut key) };
            if err == ERROR_SUCCESS {
                opened = Some(key);
                break;
            }
            last_error = err;
            if err != ERROR_FILE_NOT_FOUND && err != ERROR_PATH_NOT_FOUND {
                continue;
            }
            return Ok(None);
        }
        let Some(key) = opened else {
            return Err(format!("could not read Recycle Bin settings (error {})", last_error));
        };
        let mut kind = 0u32;
        let mut data = [0u8; 4];
        let mut len = data.len() as u32;
        let err = unsafe {
            RegQueryValueExW(key, value_w.as_ptr(), std::ptr::null(), &mut kind, data.as_mut_ptr(), &mut len)
        };
        unsafe { RegCloseKey(key) };
        if err == ERROR_SUCCESS && kind == REG_DWORD && len >= 4 {
            return Ok(Some(u32::from_ne_bytes(data)));
        }
        if err == ERROR_FILE_NOT_FOUND || err == ERROR_SUCCESS {
            return Ok(None);
        }
        Err(format!("could not read Recycle Bin setting `{}` (error {})", value, err))
    }

    fn volume_key(root: &Path) -> Result<String, String> {
        let w = wide(root.as_os_str());
        let mut buf = vec![0u16; 1024];
        let ok = unsafe { GetVolumeNameForVolumeMountPointW(w.as_ptr(), buf.as_mut_ptr(), buf.len() as u32) };
        if ok == 0 {
            return Err("this drive has no volume identity and cannot use the Recycle Bin; nothing was deleted".into());
        }
        let len = buf.iter().position(|&c| c == 0).unwrap_or(buf.len());
        let text = String::from_utf16_lossy(&buf[..len]);
        let suffix = text
            .strip_prefix(r"\\?\Volume")
            .or_else(|| text.strip_prefix(r"\\?\VOLUME"))
            .ok_or_else(|| "could not identify this drive's Recycle Bin".to_string())?;
        let guid = suffix.trim_end_matches('\\');
        if guid.is_empty() {
            return Err("could not identify this drive's Recycle Bin".into());
        }
        Ok(format!(r"Software\Microsoft\Windows\CurrentVersion\Explorer\BitBucket\Volume\{}", guid))
    }

    pub(super) const GIB: u64 = 1024 * 1024 * 1024;
    pub(super) const BIN_FIRST_TIER: u64 = 40 * GIB;

    pub(super) fn default_capacity_for_total(total: u64) -> u64 {
        let first = total.min(BIN_FIRST_TIER);
        let rest = total.saturating_sub(BIN_FIRST_TIER);
        first / 10 + rest / 100 * 5 + (rest % 100) * 5 / 100
    }

    fn default_capacity_bytes(root: &Path) -> Result<u64, String> {
        let (total, _) = crate::platform::disk_space(root)
            .ok_or_else(|| "could not read this drive's size to check the Recycle Bin capacity".to_string())?;
        Ok(default_capacity_for_total(total))
    }

    pub(super) fn check_bin_settings(
        item_bytes: u64,
        max_capacity_mb: Option<u32>,
        nuke_on_delete: Option<u32>,
        policy_no_recycle: bool,
        default_capacity_bytes: u64,
    ) -> Result<(), String> {
        if nuke_on_delete.is_some_and(|v| v != 0) {
            return Err("the Recycle Bin is turned off for this drive; nothing was deleted".into());
        }
        if policy_no_recycle {
            return Err("Recycle Bin use is disabled by policy; nothing was deleted".into());
        }
        let capacity = match max_capacity_mb {
            Some(mb) => (mb as u64).saturating_mul(1024 * 1024),
            None => default_capacity_bytes,
        };
        if capacity == 0 || item_bytes > capacity {
            return Err(format!(
                "the item is larger than this drive's Recycle Bin can hold ({} of {}); nothing was deleted",
                crate::util::bytes(item_bytes),
                crate::util::bytes(capacity)
            ));
        }
        Ok(())
    }

    fn preflight(root: &Path, item_bytes: u64) -> Result<(), String> {
        let no_recycle = [
            (HKEY_LOCAL_MACHINE, r"SOFTWARE\Policies\Microsoft\Windows\Explorer"),
            (HKEY_CURRENT_USER, r"Software\Microsoft\Windows\CurrentVersion\Policies\Explorer"),
        ]
        .iter()
        .map(|(root, key)| reg_dword(*root, key, "NoRecycleFiles").map(|v| v.is_some_and(|x| x != 0)))
        .collect::<Result<Vec<_>, _>>()?
        .into_iter()
        .any(|v| v);
        let key = volume_key(root)?;
        let nuke = reg_dword(HKEY_CURRENT_USER, &key, "NukeOnDelete")?;
        let max_mb = reg_dword(HKEY_CURRENT_USER, &key, "MaxCapacity")?;
        let default_capacity = default_capacity_bytes(root)?;
        check_bin_settings(item_bytes, max_mb, nuke, no_recycle, default_capacity)
    }

    #[repr(C)]
    struct RecycleSink {
        vtbl: *const IFileOperationProgressSink_Vtbl,
        refs: std::sync::atomic::AtomicU32,
        failure: Arc<AtomicU8>,
    }

    unsafe fn sink_ref(this: *mut std::ffi::c_void) -> &'static RecycleSink {
        unsafe { &*(this as *const RecycleSink) }
    }

    unsafe extern "system" fn sink_query_interface(
        this: *mut std::ffi::c_void,
        iid: *const windows::core::GUID,
        out: *mut *mut std::ffi::c_void,
    ) -> HRESULT {
        if out.is_null() || iid.is_null() {
            return E_POINTER;
        }
        let iid = unsafe { *iid };
        if iid == IUnknown::IID || iid == IFileOperationProgressSink::IID {
            unsafe { sink_add_ref(this) };
            unsafe { *out = this };
            S_OK
        } else {
            unsafe { *out = std::ptr::null_mut() };
            E_NOINTERFACE
        }
    }

    unsafe extern "system" fn sink_add_ref(this: *mut std::ffi::c_void) -> u32 {
        unsafe { sink_ref(this).refs.fetch_add(1, Ordering::SeqCst) + 1 }
    }

    unsafe extern "system" fn sink_release(this: *mut std::ffi::c_void) -> u32 {
        let sink = unsafe { sink_ref(this) };
        let left = sink.refs.fetch_sub(1, Ordering::SeqCst) - 1;
        if left == 0 {
            unsafe { drop(Box::from_raw(this as *mut RecycleSink)) };
        }
        left
    }

    unsafe extern "system" fn sink_ok(_this: *mut std::ffi::c_void) -> HRESULT {
        S_OK
    }

    unsafe extern "system" fn sink_pre_delete(this: *mut std::ffi::c_void, dwflags: u32, _item: *mut std::ffi::c_void) -> HRESULT {
        if dwflags & TSF_DELETE_RECYCLE_IF_POSSIBLE.0 as u32 == 0 {
            unsafe { sink_ref(this).failure.store(1, Ordering::SeqCst) };
            return E_FAIL;
        }
        S_OK
    }

    unsafe extern "system" fn sink_post_delete(
        this: *mut std::ffi::c_void,
        _dwflags: u32,
        _item: *mut std::ffi::c_void,
        hrdelete: HRESULT,
        created: *mut std::ffi::c_void,
    ) -> HRESULT {
        if !hrdelete.is_ok() {
            unsafe { sink_ref(this).failure.store(3, Ordering::SeqCst) };
            return hrdelete;
        }
        if created.is_null() {
            unsafe { sink_ref(this).failure.store(2, Ordering::SeqCst) };
            return E_FAIL;
        }
        S_OK
    }

    static SINK_VTBL: IFileOperationProgressSink_Vtbl = IFileOperationProgressSink_Vtbl {
        base__: IUnknown_Vtbl {
            QueryInterface: sink_query_interface,
            AddRef: sink_add_ref,
            Release: sink_release,
        },
        StartOperations: sink_ok,
        FinishOperations: sink_finish_operations,
        PreRenameItem: sink_pre_rename,
        PostRenameItem: sink_post_rename,
        PreMoveItem: sink_pre_move,
        PostMoveItem: sink_post_move,
        PreCopyItem: sink_pre_copy,
        PostCopyItem: sink_post_copy,
        PreDeleteItem: sink_pre_delete,
        PostDeleteItem: sink_post_delete,
        PreNewItem: sink_pre_new,
        PostNewItem: sink_post_new,
        UpdateProgress: sink_update_progress,
        ResetTimer: sink_ok,
        PauseTimer: sink_ok,
        ResumeTimer: sink_ok,
    };

    unsafe extern "system" fn sink_finish_operations(_this: *mut std::ffi::c_void, _hr: HRESULT) -> HRESULT {
        S_OK
    }
    unsafe extern "system" fn sink_pre_rename(
        _this: *mut std::ffi::c_void,
        _flags: u32,
        _item: *mut std::ffi::c_void,
        _name: PCWSTR,
    ) -> HRESULT {
        S_OK
    }
    unsafe extern "system" fn sink_post_rename(
        _this: *mut std::ffi::c_void,
        _flags: u32,
        _item: *mut std::ffi::c_void,
        _name: PCWSTR,
        _hr: HRESULT,
        _created: *mut std::ffi::c_void,
    ) -> HRESULT {
        S_OK
    }
    unsafe extern "system" fn sink_pre_move(
        _this: *mut std::ffi::c_void,
        _flags: u32,
        _item: *mut std::ffi::c_void,
        _dest: *mut std::ffi::c_void,
        _name: PCWSTR,
    ) -> HRESULT {
        S_OK
    }
    unsafe extern "system" fn sink_post_move(
        _this: *mut std::ffi::c_void,
        _flags: u32,
        _item: *mut std::ffi::c_void,
        _dest: *mut std::ffi::c_void,
        _name: PCWSTR,
        _hr: HRESULT,
        _created: *mut std::ffi::c_void,
    ) -> HRESULT {
        S_OK
    }
    unsafe extern "system" fn sink_pre_copy(
        _this: *mut std::ffi::c_void,
        _flags: u32,
        _item: *mut std::ffi::c_void,
        _dest: *mut std::ffi::c_void,
        _name: PCWSTR,
    ) -> HRESULT {
        S_OK
    }
    unsafe extern "system" fn sink_post_copy(
        _this: *mut std::ffi::c_void,
        _flags: u32,
        _item: *mut std::ffi::c_void,
        _dest: *mut std::ffi::c_void,
        _name: PCWSTR,
        _hr: HRESULT,
        _created: *mut std::ffi::c_void,
    ) -> HRESULT {
        S_OK
    }
    unsafe extern "system" fn sink_pre_new(
        _this: *mut std::ffi::c_void,
        _flags: u32,
        _dest: *mut std::ffi::c_void,
        _name: PCWSTR,
    ) -> HRESULT {
        S_OK
    }
    unsafe extern "system" fn sink_post_new(
        _this: *mut std::ffi::c_void,
        _flags: u32,
        _dest: *mut std::ffi::c_void,
        _name: PCWSTR,
        _template: PCWSTR,
        _attrs: u32,
        _hr: HRESULT,
        _created: *mut std::ffi::c_void,
    ) -> HRESULT {
        S_OK
    }
    unsafe extern "system" fn sink_update_progress(_this: *mut std::ffi::c_void, _total: u32, _sofar: u32) -> HRESULT {
        S_OK
    }

    fn item_bytes(path: &Path) -> u64 {
        match std::fs::symlink_metadata(path) {
            Ok(md) if md.is_dir() => crate::fsutil::SizeCtx::default()
                .size_path(path, &Default::default())
                .map(|(s, _)| s.bytes)
                .unwrap_or(u64::MAX),
            Ok(md) => md.len(),
            Err(_) => u64::MAX,
        }
    }

    fn validate_leaf(resolved: &Path) -> Result<(), String> {
        match std::fs::symlink_metadata(resolved) {
            Ok(md) => {
                if md.file_type().is_symlink() || crate::platform::is_reparse_or_cloud(resolved) {
                    return Err("is a symlink, junction, cloud placeholder or reparse point".into());
                }
                Ok(())
            }
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => Err("no longer exists".into()),
            Err(e) => Err(format!("could not inspect it: {}", e)),
        }
    }

    fn recycle_inner(original: &Path) -> Result<(), String> {
        check_trash_path(original)?;
        let name = original.file_name().ok_or_else(|| "that is a drive root, not an item".to_string())?;
        let parent = original.parent().ok_or_else(|| "path has no parent folder".to_string())?;
        let parent = match std::fs::canonicalize(parent) {
            Ok(p) => p,
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Err("no longer exists".into()),
            Err(e) => return Err(format!("could not find it: {}", e)),
        };
        let resolved = parent.join(name);
        validate_leaf(&resolved)?;
        check_trash_path(original)?;
        let root = volume_root(original).ok_or_else(|| "the Recycle Bin only works on a local drive".to_string())?;
        let text = display_path(&resolved);
        if text.encode_utf16().count() >= 260 {
            return Err("the path is too long for the Recycle Bin; nothing was deleted".into());
        }
        preflight(&root, item_bytes(&resolved))?;
        query_bin(&root)?;
        let w = wide(std::ffi::OsStr::new(&text));
        let hr = unsafe { CoInitializeEx(None, COINIT_APARTMENTTHREADED) };
        if hr.is_err() {
            return Err(format!("could not start COM ({:?})", hr));
        }
        let failure = Arc::new(AtomicU8::new(0));
        let result = (|| -> Result<(), String> {
            check_trash_path(original)?;
            validate_leaf(&resolved)?;
            let op: IFileOperation = unsafe { CoCreateInstance(&FileOperation, None, CLSCTX_ALL) }
                .map_err(|e| format!("could not open the shell operation: {}", e))?;
            let flags = FOF_ALLOWUNDO | FOF_NOCONFIRMATION | FOF_NOCONFIRMMKDIR | FOF_NOERRORUI | FOF_SILENT;
            unsafe { op.SetOperationFlags(flags) }.map_err(|e| format!("could not set shell flags: {}", e))?;
            unsafe { op.SetOwnerWindow(HWND::default()) }
                .map_err(|e| format!("could not hide the shell window: {}", e))?;
            let item: IShellItem = unsafe { SHCreateItemFromParsingName(PCWSTR(w.as_ptr()), None) }
                .map_err(|e| format!("could not open it for the Recycle Bin: {}", e))?;
            let raw_sink = Box::into_raw(Box::new(RecycleSink {
                vtbl: &SINK_VTBL,
                refs: std::sync::atomic::AtomicU32::new(1),
                failure: failure.clone(),
            })) as *mut std::ffi::c_void;
            let sink: IFileOperationProgressSink = unsafe { IFileOperationProgressSink::from_raw(raw_sink) };
            check_trash_path(original)?;
            validate_leaf(&resolved)?;
            unsafe { op.DeleteItem(&item, &sink) }.map_err(|e| format!("could not add it to the Recycle Bin: {}", e))?;
            unsafe { op.PerformOperations() }.map_err(|e| format!("could not move it to the Recycle Bin: {}", e))?;
            let aborted = unsafe { op.GetAnyOperationsAborted() }
                .map_err(|e| format!("could not read the shell result: {}", e))?;
            if aborted.as_bool() {
                return Err("the Recycle Bin operation was aborted; the item was not deleted".into());
            }
            match failure.load(Ordering::SeqCst) {
                1 => return Err("this drive cannot recycle the item, so it was not deleted".into()),
                2 => return Err("the shell deleted the item instead of recycling it".into()),
                3 => return Err("the shell could not recycle the item".into()),
                _ => {}
            }
            if std::fs::symlink_metadata(&resolved).is_ok() {
                return Err("the Recycle Bin operation reported success but the item is still in place".into());
            }
            Ok(())
        })();
        unsafe { CoUninitialize() };
        if let Err(e) = result {
            let reason = match failure.load(Ordering::SeqCst) {
                1 => "this drive cannot recycle the item, so it was not deleted".to_string(),
                2 => "the shell deleted the item instead of recycling it".to_string(),
                3 => "the shell could not recycle the item".to_string(),
                _ => e,
            };
            if std::fs::symlink_metadata(&resolved).is_err() {
                return Err(format!("{}; the item is no longer at its original path", reason));
            }
            return Err(reason);
        }
        Ok(())
    }

    /// Moves `path` to the Recycle Bin. The shell is asked to recycle and to abort if the
    /// volume cannot recycle; the item is never deleted permanently.
    pub fn recycle(path: &Path) -> Result<(), String> {
        check_trash_path(path)?;
        let p = path.to_path_buf();
        std::thread::spawn(move || recycle_inner(&p))
            .join()
            .map_err(|_| "the Recycle Bin operation failed".to_string())?
    }
}

#[cfg(windows)]
pub use imp::recycle;

#[cfg(not(windows))]
pub fn recycle(_: &Path) -> Result<(), String> {
    Err("the Recycle Bin is only available on Windows".into())
}

#[cfg(test)]
mod tests {
    use super::*;
    #[cfg(windows)]
    use std::path::PathBuf;

    #[test]
    fn trash_paths_must_be_absolute_and_never_parent_traversal() {
        assert!(check_trash_path(Path::new("relative/cache")).is_err());
        assert!(check_trash_path(Path::new("/tmp/../etc")).is_err());
        let absolute = std::env::temp_dir().join("poo-recycle-check");
        assert!(check_trash_path(&absolute).is_ok());
    }

    #[cfg(windows)]
    #[test]
    fn trash_paths_reject_windows_traversal_unc_and_device_paths() {
        for bad in [
            r"C:\Users\..\Windows\System32",
            r"\\server\share\file.txt",
            r"\\?\C:\Users\me\file.txt",
            r"\\.\C:\Users\me\file.txt",
            r"C:relative\file.txt",
        ] {
            assert!(check_trash_path(Path::new(bad)).is_err(), "{}", bad);
        }
    }

    #[cfg(windows)]
    #[test]
    fn bin_settings_refuse_disabled_or_too_small_bins() {
        use super::imp::check_bin_settings;
        let mb = 1024 * 1024;
        assert!(check_bin_settings(10, Some(1), Some(0), false, 100).is_ok());
        assert!(check_bin_settings(10, Some(1), None, false, 100).is_ok());
        assert!(check_bin_settings(2 * mb + 1, Some(1), Some(0), false, 100).is_err());
        assert!(check_bin_settings(10, Some(1), Some(1), false, 100).is_err());
        assert!(check_bin_settings(10, Some(1), None, true, 100).is_err());
        assert!(check_bin_settings(10, Some(0), Some(0), false, 100).is_err());
        assert!(check_bin_settings(50, None, None, false, 100).is_ok());
        assert!(check_bin_settings(101, None, None, false, 100).is_err());
    }

    #[cfg(windows)]
    #[test]
    fn default_capacity_is_ten_percent_of_first_40gib_plus_five_percent_of_rest() {
        use super::imp::{default_capacity_for_total, BIN_FIRST_TIER};
        let g = 1024u64 * 1024 * 1024;
        assert_eq!(default_capacity_for_total(0), 0);
        assert_eq!(default_capacity_for_total(10 * g), g);
        assert_eq!(default_capacity_for_total(BIN_FIRST_TIER), 4 * g);
        assert_eq!(default_capacity_for_total(BIN_FIRST_TIER + 20 * g), 4 * g + g);
        let boundaries = [BIN_FIRST_TIER - 1, BIN_FIRST_TIER, BIN_FIRST_TIER + 1, BIN_FIRST_TIER + 100];
        for total in boundaries {
            let first = total.min(BIN_FIRST_TIER);
            let rest = total.saturating_sub(BIN_FIRST_TIER);
            let expected = ((first as u128) / 10 + (rest as u128) * 5 / 100) as u64;
            assert_eq!(default_capacity_for_total(total), expected, "total {}", total);
        }
        let c_drive = 523_238_240_256u64;
        let expected = ((BIN_FIRST_TIER as u128) / 10 + ((c_drive - BIN_FIRST_TIER) as u128) * 5 / 100) as u64;
        assert_eq!(default_capacity_for_total(c_drive), expected);
        assert_eq!(expected / (1024 * 1024), 26997, "the real C: registry MaxCapacity");
        assert!(expected < 30 * g && expected > 26 * g, "about 26.4 GiB: {}", expected);
        let huge = u64::MAX;
        let expected_huge =
            ((BIN_FIRST_TIER as u128) / 10 + ((huge - BIN_FIRST_TIER) as u128) * 5 / 100) as u64;
        assert_eq!(default_capacity_for_total(huge), expected_huge);
        assert!(default_capacity_for_total(huge) <= huge);
    }

    #[cfg(windows)]
    fn drive_root(path: &Path) -> PathBuf {
        match path.components().next() {
            Some(std::path::Component::Prefix(p)) => PathBuf::from(format!(r"{}\", p.as_os_str().to_string_lossy())),
            _ => PathBuf::from(r"C:\"),
        }
    }

    #[cfg(windows)]
    fn bin_stats(root: &Path) -> (i64, i64) {
        use windows::core::PCWSTR;
        use windows::Win32::UI::Shell::{SHQueryRecycleBinW, SHQUERYRBINFO};
        let wide: Vec<u16> = {
            use std::os::windows::ffi::OsStrExt;
            root.as_os_str().encode_wide().chain(std::iter::once(0)).collect()
        };
        let mut info = SHQUERYRBINFO {
            cbSize: std::mem::size_of::<SHQUERYRBINFO>() as u32,
            i64Size: 0,
            i64NumItems: 0,
        };
        unsafe { SHQueryRecycleBinW(PCWSTR(wide.as_ptr()), &mut info) }.expect("SHQueryRecycleBinW");
        (info.i64NumItems, info.i64Size)
    }

    #[cfg(windows)]
    #[test]
    fn locked_file_is_not_recycled_and_stays_intact() {
        use std::os::windows::fs::OpenOptionsExt;
        let dir = std::env::temp_dir().join(format!("poo-recycle-locked-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let file = dir.join("locked.txt");
        std::fs::write(&file, b"locked content").unwrap();
        let held = std::fs::OpenOptions::new()
            .read(true)
            .write(true)
            .share_mode(0x1 | 0x2)
            .open(&file)
            .unwrap();
        let root = drive_root(&file);
        let before = bin_stats(&root);
        let result = recycle(&file);
        assert!(result.is_err(), "a file held open without share-delete must fail: {:?}", result);
        assert!(file.is_file(), "the locked file stays");
        assert_eq!(std::fs::read(&file).unwrap(), b"locked content");
        let after = bin_stats(&root);
        assert_eq!(after, before, "nothing was added to the Recycle Bin");
        drop(held);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[cfg(windows)]
    struct SubstDrive {
        letter: char,
        root: PathBuf,
    }

    #[cfg(windows)]
    impl Drop for SubstDrive {
        fn drop(&mut self) {
            let _ = std::process::Command::new(crate::util::system_exe("subst.exe"))
                .args([&format!("{}:", self.letter), "/D"])
                .stdout(std::process::Stdio::null())
                .stderr(std::process::Stdio::null())
                .status();
        }
    }

    #[cfg(windows)]
    fn make_subst(target: &Path) -> Option<SubstDrive> {
        use windows_sys::Win32::Storage::FileSystem::GetLogicalDrives;
        let mask = unsafe { GetLogicalDrives() };
        let subst = crate::util::system_exe("subst.exe");
        if !subst.is_file() {
            return None;
        }
        for letter in ('D'..='Z').rev() {
            let bit = 1u32 << (letter as u32 - 'A' as u32);
            if mask & bit != 0 {
                continue;
            }
            let letter_arg = format!("{}:", letter);
            let target_arg = target.to_string_lossy().into_owned();
            let status = std::process::Command::new(&subst)
                .args([letter_arg.as_str(), target_arg.as_str()])
                .stdout(std::process::Stdio::null())
                .stderr(std::process::Stdio::null())
                .status()
                .ok()?;
            if status.success() {
                return Some(SubstDrive { letter, root: PathBuf::from(format!("{}:\\", letter)) });
            }
        }
        None
    }

    #[cfg(windows)]
    #[test]
    fn subst_drive_recycle_refuses_and_keeps_the_item() {
        let dir = std::env::temp_dir().join(format!("poo-recycle-subst-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let Some(subst) = make_subst(&dir) else {
            let _ = std::fs::remove_dir_all(&dir);
            return;
        };
        let item = subst.root.join("recycle-me");
        let _ = std::fs::create_dir_all(&item);
        std::fs::write(item.join("file.txt"), b"poo subst recycle test").unwrap();
        let result = recycle(&item);
        assert!(result.is_err(), "a subst drive has no working Recycle Bin: {:?}", result);
        assert!(item.is_dir(), "the item must stay when it cannot be recycled");
        assert_eq!(std::fs::read(item.join("file.txt")).unwrap(), b"poo subst recycle test");
        drop(subst);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[cfg(windows)]
    fn make_junction(link: &Path, target: &Path) -> bool {
        use std::os::windows::process::CommandExt;
        let mut c = std::process::Command::new(crate::util::cmd_exe());
        let line = format!(
            "/d /c mklink /J {} {}",
            crate::util::windows_batch_script_arg(&link.to_string_lossy()).unwrap(),
            crate::util::windows_batch_script_arg(&target.to_string_lossy()).unwrap()
        );
        c.raw_arg(line);
        c.stdout(std::process::Stdio::null()).stderr(std::process::Stdio::null()).status().is_ok_and(|s| s.success())
            && link.exists()
    }

    #[cfg(windows)]
    #[test]
    fn recycle_rejects_a_junction_without_touching_its_target() {
        let dir = std::env::temp_dir().join(format!("poo-recycle-junction-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let target = dir.join("target");
        let link = dir.join("link");
        std::fs::create_dir_all(&target).unwrap();
        std::fs::write(target.join("keep.txt"), b"keep").unwrap();
        if !make_junction(&link, &target) {
            let _ = std::fs::remove_dir_all(&dir);
            return;
        }
        assert!(check_trash_path(&link).is_err());
        assert!(recycle(&link).is_err());
        assert!(target.join("keep.txt").exists(), "the junction target is untouched");
        assert!(std::fs::symlink_metadata(&link).is_ok(), "the junction itself stays");
        let _ = std::fs::remove_dir(&link);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[cfg(windows)]
    #[test]
    fn recycle_moves_a_temp_folder_to_the_bin_when_opted_in() {
        if std::env::var("POO_TEST_RECYCLE_BIN").as_deref() != Ok("1") {
            return;
        }
        let dir = std::env::temp_dir().join(format!("poo-recycle-optin-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(dir.join("file.txt"), b"poo recycle bin test").unwrap();
        let root = drive_root(&dir);
        let before = bin_stats(&root);
        recycle(&dir).expect("folder goes to the Recycle Bin");
        assert!(!dir.exists(), "the original path is gone");
        let after = bin_stats(&root);
        assert!(
            after.0 > before.0 && after.1 > before.1,
            "the item must be in the Recycle Bin (items {} -> {}, bytes {} -> {})",
            before.0,
            after.0,
            before.1,
            after.1
        );
    }
}
