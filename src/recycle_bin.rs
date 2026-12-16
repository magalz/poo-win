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
    Ok(())
}

#[cfg(windows)]
mod imp {
    use super::check_trash_path;
    use std::os::windows::ffi::OsStrExt;
    use std::path::Path;
    use windows::core::{Error, PCWSTR};
    use windows::Win32::System::Com::{
        CoCreateInstance, CoInitializeEx, CoUninitialize, CLSCTX_ALL, COINIT_APARTMENTTHREADED,
    };
    use windows::Win32::UI::Shell::{
        FileOperation, IFileOperation, IShellItem, SHCreateItemFromParsingName, FOFX_RECYCLEONDELETE,
        FOF_ALLOWUNDO, FOF_NOCONFIRMATION, FOF_NOCONFIRMMKDIR, FOF_NOERRORUI, FOF_SILENT,
    };

    fn wide(s: &std::ffi::OsStr) -> Vec<u16> {
        s.encode_wide().chain(std::iter::once(0)).collect()
    }

    fn recycle_inner(path: &Path) -> Result<(), String> {
        let path = std::fs::canonicalize(path).map_err(|e| format!("could not find it: {}", e))?;
        let text = path.to_string_lossy();
        let text = text.strip_prefix(r"\\?\UNC\").map(|r| format!(r"\\{}", r)).unwrap_or_else(|| {
            text.strip_prefix(r"\\?\").unwrap_or(&text).to_string()
        });
        let w = wide(std::ffi::OsStr::new(&text));
        let hr = unsafe { CoInitializeEx(None, COINIT_APARTMENTTHREADED) };
        if hr.is_err() {
            return Err(format!("could not start COM ({:?})", hr));
        }
        let res = (|| -> Result<(), String> {
            let op: IFileOperation = unsafe { CoCreateInstance(&FileOperation, None, CLSCTX_ALL) }
                .map_err(|e| format!("could not open the shell operation: {}", e))?;
            let flags = FOF_ALLOWUNDO | FOF_NOCONFIRMATION | FOF_NOCONFIRMMKDIR | FOF_NOERRORUI | FOF_SILENT | FOFX_RECYCLEONDELETE;
            unsafe { op.SetOperationFlags(flags) }.map_err(|e| format!("could not set shell flags: {}", e))?;
            unsafe { op.SetOwnerWindow(windows::Win32::Foundation::HWND::default()) }
                .map_err(|e| format!("could not hide the shell window: {}", e))?;
            let item: IShellItem = unsafe { SHCreateItemFromParsingName(PCWSTR(w.as_ptr()), None) }
                .map_err(|e| format!("could not open it for the Recycle Bin: {}", e))?;
            unsafe { op.DeleteItem(&item, None) }.map_err(|e| format!("could not add it to the Recycle Bin: {}", e))?;
            unsafe { op.PerformOperations() }.map_err(|e| format!("could not move it to the Recycle Bin: {}", e))?;
            let aborted = unsafe { op.GetAnyOperationsAborted() }.map_err(|e| format!("could not read the shell result: {}", e))?;
            if aborted.as_bool() {
                return Err("the Recycle Bin operation was cancelled".into());
            }
            Ok(())
        })();
        unsafe { CoUninitialize() };
        res
    }

    /// Moves `path` to the Recycle Bin. A volume without a working Recycle Bin fails instead of
    /// deleting the item permanently, because `FOFX_RECYCLEONDELETE` is set.
    pub fn recycle(path: &Path) -> Result<(), String> {
        check_trash_path(path)?;
        let p = path.to_path_buf();
        std::thread::spawn(move || recycle_inner(&p))
            .join()
            .map_err(|_| "the Recycle Bin operation failed".to_string())?
    }

    #[allow(dead_code)]
    fn _error_message(e: Error) -> String {
        format!("{}", e)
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

    #[test]
    fn trash_paths_must_be_absolute_and_never_parent_traversal() {
        assert!(check_trash_path(Path::new("relative/cache")).is_err());
        assert!(check_trash_path(Path::new("/tmp/../etc")).is_err());
        let absolute = std::env::temp_dir().join("poo-recycle-check");
        assert!(check_trash_path(&absolute).is_ok());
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
        recycle(&dir).expect("folder goes to the Recycle Bin");
        assert!(!dir.exists(), "the original path is gone");
    }
}
