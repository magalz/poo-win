//! Windows self-update support: Authenticode verification, rollback-safe binary
//! replacement, and cleanup of the previous binary and staging folder.

use anyhow::{anyhow, bail, Result};
use std::path::{Path, PathBuf};
use std::time::{Duration, SystemTime};

pub(super) const NEW_BINARY: &str = "new-poo.exe";
pub(super) const OLD_BINARY: &str = "old-poo.exe";
const STAGING_PREFIX: &str = ".poo-update-";
const STALE_AFTER: Duration = Duration::from_secs(3600);

fn normalize_thumbprint(raw: &str) -> Option<String> {
    let clean: String = raw
        .chars()
        .filter(|c| !c.is_whitespace() && *c != ':')
        .collect::<String>()
        .to_ascii_uppercase();
    (clean.len() == 40 && clean.chars().all(|c| c.is_ascii_hexdigit())).then_some(clean)
}

fn expected_signer_thumbprint() -> Option<String> {
    option_env!("POO_WINDOWS_SIGNER_SHA1").and_then(normalize_thumbprint)
}

fn check_signer(actual: &str, expected: Option<&str>) -> std::result::Result<(), String> {
    match expected {
        Some(want) if want.eq_ignore_ascii_case(actual) => Ok(()),
        Some(want) => Err(format!(
            "the update is signed by {}, but this build expects {}; refusing to install it",
            actual, want
        )),
        None => Err(
            "this release build was compiled without a pinned Windows signing certificate \
             (POO_WINDOWS_SIGNER_SHA1), so it will not replace itself automatically; download \
             the release from GitHub and install it manually"
                .into(),
        ),
    }
}

pub(super) fn verify_signer(path: &Path) -> Result<()> {
    let actual = signer_thumbprint(path)?;
    check_signer(&actual, expected_signer_thumbprint().as_deref()).map_err(|e| anyhow!(e))
}

fn hex_upper(bytes: &[u8]) -> String {
    bytes.iter().map(|b| format!("{:02X}", b)).collect()
}

fn verify_status_text(status: i32) -> String {
    use windows_sys::Win32::Foundation::{
        CERT_E_EXPIRED, CERT_E_REVOKED, CERT_E_UNTRUSTEDROOT, TRUST_E_BAD_DIGEST, TRUST_E_EXPLICIT_DISTRUST,
        TRUST_E_NOSIGNATURE, TRUST_E_SUBJECT_FORM_UNKNOWN,
    };
    let what = match status {
        TRUST_E_NOSIGNATURE => "the file is not signed",
        TRUST_E_BAD_DIGEST => "the signature does not match the file",
        TRUST_E_SUBJECT_FORM_UNKNOWN => "the file cannot carry an Authenticode signature",
        CERT_E_UNTRUSTEDROOT => "the signing certificate is not trusted",
        CERT_E_EXPIRED => "the signing certificate has expired",
        CERT_E_REVOKED => "the signing certificate has been revoked",
        TRUST_E_EXPLICIT_DISTRUST => "the signing certificate is explicitly distrusted",
        _ => "signature verification failed",
    };
    format!("{} (0x{:08X})", what, status as u32)
}

pub(super) fn signer_thumbprint(path: &Path) -> Result<String> {
    use std::os::windows::ffi::OsStrExt;
    use windows_sys::Win32::Security::WinTrust::{
        WinVerifyTrust, WINTRUST_ACTION_GENERIC_VERIFY_V2, WINTRUST_DATA, WINTRUST_DATA_0, WINTRUST_FILE_INFO,
        WTD_CHOICE_FILE, WTD_REVOKE_NONE, WTD_STATEACTION_CLOSE, WTD_STATEACTION_VERIFY, WTD_UI_NONE,
    };

    let wide: Vec<u16> = path.as_os_str().encode_wide().chain(std::iter::once(0)).collect();
    let mut file_info = WINTRUST_FILE_INFO {
        cbStruct: std::mem::size_of::<WINTRUST_FILE_INFO>() as u32,
        pcwszFilePath: wide.as_ptr(),
        hFile: std::ptr::null_mut(),
        pgKnownSubject: std::ptr::null_mut(),
    };
    let mut data = WINTRUST_DATA {
        cbStruct: std::mem::size_of::<WINTRUST_DATA>() as u32,
        pPolicyCallbackData: std::ptr::null_mut(),
        pSIPClientData: std::ptr::null_mut(),
        dwUIChoice: WTD_UI_NONE,
        fdwRevocationChecks: WTD_REVOKE_NONE,
        dwUnionChoice: WTD_CHOICE_FILE,
        Anonymous: WINTRUST_DATA_0 { pFile: &mut file_info },
        dwStateAction: WTD_STATEACTION_VERIFY,
        hWVTStateData: std::ptr::null_mut(),
        pwszURLReference: std::ptr::null_mut(),
        dwProvFlags: 0,
        dwUIContext: 0,
        pSignatureSettings: std::ptr::null_mut(),
    };
    let mut action = WINTRUST_ACTION_GENERIC_VERIFY_V2;
    let status = unsafe {
        WinVerifyTrust(
            std::ptr::null_mut(),
            &mut action,
            &mut data as *mut WINTRUST_DATA as *mut std::ffi::c_void,
        )
    };

    let result = if status != 0 {
        Err(anyhow!(
            "Authenticode signature check failed for {}: {}",
            path.display(),
            verify_status_text(status)
        ))
    } else {
        extract_signer_thumbprint(&data, path)
    };

    data.dwStateAction = WTD_STATEACTION_CLOSE;
    unsafe {
        WinVerifyTrust(
            std::ptr::null_mut(),
            &mut action,
            &mut data as *mut WINTRUST_DATA as *mut std::ffi::c_void,
        );
    }
    result
}

fn extract_signer_thumbprint(
    data: &windows_sys::Win32::Security::WinTrust::WINTRUST_DATA,
    path: &Path,
) -> Result<String> {
    use windows_sys::Win32::Security::Cryptography::{CertGetCertificateContextProperty, CERT_SHA1_HASH_PROP_ID};
    use windows_sys::Win32::Security::WinTrust::{
        WTHelperGetProvCertFromChain, WTHelperGetProvSignerFromChain, WTHelperProvDataFromStateData,
    };

    let (ok, len, hash) = unsafe {
        let provider = WTHelperProvDataFromStateData(data.hWVTStateData as windows_sys::Win32::Foundation::HANDLE);
        if provider.is_null() {
            bail!("Authenticode signer details for {} are unavailable", path.display());
        }
        let signer = WTHelperGetProvSignerFromChain(provider, 0, 0, 0);
        if signer.is_null() {
            bail!("Authenticode signer for {} is unavailable", path.display());
        }
        let provider_cert = WTHelperGetProvCertFromChain(signer, 0);
        if provider_cert.is_null() || (*provider_cert).pCert.is_null() {
            bail!("Authenticode certificate for {} is unavailable", path.display());
        }
        let mut hash = [0u8; 20];
        let mut len = hash.len() as u32;
        let ok = CertGetCertificateContextProperty(
            (*provider_cert).pCert,
            CERT_SHA1_HASH_PROP_ID,
            hash.as_mut_ptr() as *mut std::ffi::c_void,
            &mut len,
        );
        (ok, len, hash)
    };
    if ok == 0 || len as usize != hash.len() {
        bail!("could not read the Authenticode signer thumbprint of {}", path.display());
    }
    Ok(hex_upper(&hash))
}

pub(super) struct SwapError {
    pub error: anyhow::Error,
    pub keep_staging: bool,
}

pub(super) fn swap_binary(exe: &Path, new_bin: &Path, old_bin: &Path) -> std::result::Result<(), SwapError> {
    swap_binary_with(exe, new_bin, old_bin, |from, to| std::fs::rename(from, to))
}

pub(super) fn swap_binary_with<R>(
    exe: &Path,
    new_bin: &Path,
    old_bin: &Path,
    mut rename: R,
) -> std::result::Result<(), SwapError>
where
    R: FnMut(&Path, &Path) -> std::io::Result<()>,
{
    if let Err(e) = rename(exe, old_bin) {
        return Err(SwapError {
            error: anyhow::Error::new(e).context(format!(
                "could not move the running poo aside to {} (permissions?)",
                old_bin.display()
            )),
            keep_staging: false,
        });
    }
    match rename(new_bin, exe) {
        Ok(()) => Ok(()),
        Err(e) => match rename(old_bin, exe) {
            Ok(()) => Err(SwapError {
                error: anyhow::Error::new(e)
                    .context(format!("could not replace {}; the previous binary was restored", exe.display())),
                keep_staging: false,
            }),
            Err(restore) => Err(SwapError {
                error: anyhow!(
                    "could not replace {} ({}), and the previous binary could not be restored ({}). \
                     The previous binary is kept at {}; move it back to {} manually.",
                    exe.display(),
                    e,
                    restore,
                    old_bin.display(),
                    exe.display()
                ),
                keep_staging: true,
            }),
        },
    }
}

fn is_staging_name(name: &str) -> bool {
    let Some(rest) = name.strip_prefix(STAGING_PREFIX) else { return false };
    rest.as_bytes().first().is_some_and(|b| b.is_ascii_digit())
        && rest.chars().all(|c| c.is_ascii_digit() || c == '-')
}

fn same_dir(a: &Path, b: &Path) -> bool {
    a == b || a.to_string_lossy().eq_ignore_ascii_case(&b.to_string_lossy())
}

fn is_plain_dir(meta: &std::fs::Metadata) -> bool {
    use std::os::windows::fs::MetadataExt;
    use windows_sys::Win32::Storage::FileSystem::FILE_ATTRIBUTE_REPARSE_POINT;
    meta.is_dir() && (meta.file_attributes() & FILE_ATTRIBUTE_REPARSE_POINT) == 0
}

pub(super) fn remove_staging_dir(staging: &Path) -> bool {
    let Some(name) = staging.file_name().and_then(|n| n.to_str()) else { return false };
    if !is_staging_name(name) {
        return false;
    }
    let Ok(meta) = std::fs::symlink_metadata(staging) else { return false };
    if !is_plain_dir(&meta) {
        return false;
    }
    std::fs::remove_dir_all(staging).is_ok()
}

pub(super) struct CleanupTarget {
    pub pid: u32,
    pub old: PathBuf,
    pub staging: PathBuf,
}

pub(super) fn parse_cleanup_args(args: &[String], exe_dir: &Path) -> Option<CleanupTarget> {
    if args.len() != 2 {
        return None;
    }
    let pid: u32 = args[0].parse().ok()?;
    if pid == 0 {
        return None;
    }
    let old = PathBuf::from(&args[1]);
    if !old.is_absolute() {
        return None;
    }
    if old.file_name()?.to_str()? != OLD_BINARY {
        return None;
    }
    let staging = old.parent()?.to_path_buf();
    if !staging.is_absolute() {
        return None;
    }
    let staging_name = staging.file_name()?.to_str()?;
    if !is_staging_name(staging_name) {
        return None;
    }
    if !same_dir(staging.parent()?, exe_dir) {
        return None;
    }
    Some(CleanupTarget { pid, old, staging })
}

pub(super) fn new_staging_dir(exe_dir: &Path) -> Result<PathBuf> {
    let pid = std::process::id();
    let millis = SystemTime::now()
        .duration_since(SystemTime::UNIX_EPOCH)
        .map(|d| d.as_millis())
        .unwrap_or(0);
    for attempt in 0..1000u32 {
        let name = if attempt == 0 {
            format!("{}{}-{}", STAGING_PREFIX, pid, millis)
        } else {
            format!("{}{}-{}-{}", STAGING_PREFIX, pid, millis, attempt)
        };
        let path = exe_dir.join(name);
        match std::fs::create_dir(&path) {
            Ok(()) => return Ok(path),
            Err(e) if e.kind() == std::io::ErrorKind::AlreadyExists => continue,
            Err(e) => {
                return Err(anyhow::Error::new(e).context("could not write next to the poo binary (permissions?)"))
            }
        }
    }
    bail!("could not create an update folder next to the poo binary")
}

pub(super) fn stale_staging_removable(
    name: &str,
    modified: SystemTime,
    now: SystemTime,
    exe_exists: bool,
    has_new: bool,
    has_old: bool,
) -> bool {
    if !exe_exists || !is_staging_name(name) || (has_new && has_old) {
        return false;
    }
    now.duration_since(modified).is_ok_and(|age| age >= STALE_AFTER)
}

pub(super) fn sweep_stale_staging(exe: &Path, now: SystemTime) {
    let Some(exe_dir) = exe.parent() else { return };
    let exe_exists = exe.is_file();
    let Ok(rd) = std::fs::read_dir(exe_dir) else { return };
    for entry in rd.flatten() {
        let file_name = entry.file_name();
        let Some(name) = file_name.to_str() else { continue };
        if !is_staging_name(name) {
            continue;
        }
        let path = entry.path();
        let Ok(meta) = std::fs::symlink_metadata(&path) else { continue };
        if !is_plain_dir(&meta) {
            continue;
        }
        let Ok(modified) = meta.modified() else { continue };
        let has_new = path.join(NEW_BINARY).is_file();
        let has_old = path.join(OLD_BINARY).is_file();
        if stale_staging_removable(name, modified, now, exe_exists, has_new, has_old) {
            let _ = remove_staging_dir(&path);
        }
    }
}

fn wait_for_exit(pid: u32, limit: Duration) {
    use windows_sys::Win32::Foundation::{CloseHandle, WAIT_OBJECT_0};
    use windows_sys::Win32::Storage::FileSystem::SYNCHRONIZE;
    use windows_sys::Win32::System::Threading::{OpenProcess, WaitForSingleObject};
    let h = unsafe { OpenProcess(SYNCHRONIZE, 0, pid) };
    if h.is_null() {
        return;
    }
    let ms = limit.as_millis().min(u32::MAX as u128) as u32;
    let r = unsafe { WaitForSingleObject(h, ms) };
    unsafe { CloseHandle(h) };
    if r != WAIT_OBJECT_0 {
        std::thread::sleep(limit.min(Duration::from_secs(2)));
    }
}

fn cleanup_target(args: &[String]) -> Option<CleanupTarget> {
    let current = std::env::current_exe().ok()?;
    let current = std::fs::canonicalize(&current).unwrap_or(current);
    let exe_dir = current.parent()?;
    parse_cleanup_args(args, exe_dir)
}

pub(super) fn cleanup_old_from_args() {
    let args: Vec<String> = std::env::args().skip(2).collect();
    let Some(target) = cleanup_target(&args) else { return };
    let Ok(meta) = std::fs::symlink_metadata(&target.staging) else { return };
    if !is_plain_dir(&meta) {
        return;
    }
    wait_for_exit(target.pid, Duration::from_secs(60));
    let mut removed = false;
    for _ in 0..50 {
        if std::fs::remove_file(&target.old).is_ok() || !target.old.exists() {
            removed = true;
            break;
        }
        std::thread::sleep(Duration::from_millis(200));
    }
    if removed {
        remove_staging_dir(&target.staging);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn temp_dir(name: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!(
            "poo-update-windows-{}-{}-{}",
            name,
            std::process::id(),
            SystemTime::now().duration_since(SystemTime::UNIX_EPOCH).unwrap().as_nanos()
        ));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        dir
    }

    #[test]
    fn thumbprints_are_normalized_and_validated() {
        let raw = "ab:cd:ef:01:23:45:67:89:ab:cd:ef:01:23:45:67:89:ab:cd:ef:01";
        assert_eq!(normalize_thumbprint(raw).unwrap(), raw.replace(':', "").to_ascii_uppercase());
        assert_eq!(normalize_thumbprint(" ab cd ef 01 23 45 67 89 ab cd ef 01 23 45 67 89 ab cd ef 01 ").unwrap(), raw.replace(':', "").to_ascii_uppercase());
        assert!(normalize_thumbprint("not-a-thumbprint").is_none());
        assert!(normalize_thumbprint("").is_none());
        assert!(normalize_thumbprint(&"G".repeat(40)).is_none());
    }

    #[test]
    fn signer_policy_requires_a_pinned_publisher() {
        let actual = "AB".repeat(20);
        let expected = "ab".repeat(20);
        assert!(check_signer(&actual, Some(&expected)).is_ok());
        let err = check_signer(&actual, Some(&"CD".repeat(20))).unwrap_err();
        assert!(err.contains("expects"), "{}", err);
        let err = check_signer(&actual, None).unwrap_err();
        assert!(err.contains("POO_WINDOWS_SIGNER_SHA1"), "{}", err);
    }

    #[test]
    fn unsigned_files_are_rejected_by_authenticode() {
        let dir = temp_dir("unsigned");
        let file = dir.join("poo.exe");
        std::fs::write(&file, b"MZ not a signed binary").unwrap();
        let err = signer_thumbprint(&file).unwrap_err().to_string();
        assert!(err.contains("Authenticode"), "{}", err);
        assert!(verify_signer(&file).is_err());
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn signed_system_binary_verifies_and_yields_its_thumbprint() {
        let signed = std::env::var_os("PATH")
            .iter()
            .flat_map(|p| std::env::split_paths(p))
            .map(|dir| dir.join("git.exe"))
            .find(|p| p.is_file());
        let Some(path) = signed else { return };
        let thumb = signer_thumbprint(&path).unwrap_or_else(|e| panic!("{}: {}", path.display(), e));
        assert_eq!(thumb.len(), 40, "{}", thumb);
        assert!(thumb.chars().all(|c| c.is_ascii_hexdigit()), "{}", thumb);
        if expected_signer_thumbprint().is_none() {
            let err = verify_signer(&path).unwrap_err().to_string();
            assert!(err.contains("POO_WINDOWS_SIGNER_SHA1"), "{}", err);
        }
    }

    #[test]
    fn swap_success_moves_old_aside_and_puts_new_in_place() {
        let dir = temp_dir("swap-ok");
        let exe = dir.join("poo.exe");
        let new_bin = dir.join(NEW_BINARY);
        let old_bin = dir.join(OLD_BINARY);
        std::fs::write(&exe, b"old").unwrap();
        std::fs::write(&new_bin, b"new").unwrap();
        swap_binary(&exe, &new_bin, &old_bin).ok().unwrap();
        assert_eq!(std::fs::read(&exe).unwrap(), b"new");
        assert_eq!(std::fs::read(&old_bin).unwrap(), b"old");
        assert!(!new_bin.exists());
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn failed_replace_restores_the_old_binary() {
        let dir = temp_dir("swap-restore");
        let exe = dir.join("poo.exe");
        let new_bin = dir.join(NEW_BINARY);
        let old_bin = dir.join(OLD_BINARY);
        std::fs::write(&exe, b"old").unwrap();
        std::fs::write(&new_bin, b"new").unwrap();
        let mut calls = 0;
        let err = swap_binary_with(&exe, &new_bin, &old_bin, |from, to| {
            calls += 1;
            if calls == 2 {
                return Err(std::io::Error::new(std::io::ErrorKind::Other, "replace failed"));
            }
            std::fs::rename(from, to)
        })
        .err()
        .unwrap();
        assert!(!err.keep_staging);
        assert!(err.error.to_string().contains("restored"), "{}", err.error);
        assert_eq!(std::fs::read(&exe).unwrap(), b"old");
        assert!(!old_bin.exists());
        assert_eq!(std::fs::read(&new_bin).unwrap(), b"new");
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn failed_rollback_keeps_the_staging_folder() {
        let dir = temp_dir("swap-keep");
        let exe = dir.join("poo.exe");
        let new_bin = dir.join(NEW_BINARY);
        let old_bin = dir.join(OLD_BINARY);
        std::fs::write(&exe, b"old").unwrap();
        std::fs::write(&new_bin, b"new").unwrap();
        let mut calls = 0;
        let err = swap_binary_with(&exe, &new_bin, &old_bin, |from, to| {
            calls += 1;
            if calls >= 2 {
                return Err(std::io::Error::new(
                    std::io::ErrorKind::Other,
                    if calls == 2 { "replace failed" } else { "restore failed" },
                ));
            }
            std::fs::rename(from, to)
        })
        .err()
        .unwrap();
        assert!(err.keep_staging);
        let message = err.error.to_string();
        assert!(message.contains(&old_bin.display().to_string()), "{}", message);
        assert!(old_bin.exists());
        assert_eq!(std::fs::read(&old_bin).unwrap(), b"old");
        assert!(!exe.exists());
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn failed_first_move_does_not_keep_staging() {
        let dir = temp_dir("swap-nomove");
        let exe = dir.join("poo.exe");
        let new_bin = dir.join(NEW_BINARY);
        let old_bin = dir.join(OLD_BINARY);
        std::fs::write(&exe, b"old").unwrap();
        std::fs::write(&new_bin, b"new").unwrap();
        let err = swap_binary_with(&exe, &new_bin, &old_bin, |_, _| {
            Err(std::io::Error::new(std::io::ErrorKind::PermissionDenied, "locked"))
        })
        .err()
        .unwrap();
        assert!(!err.keep_staging);
        assert_eq!(std::fs::read(&exe).unwrap(), b"old");
        assert_eq!(std::fs::read(&new_bin).unwrap(), b"new");
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn cleanup_args_only_accept_poo_staging_next_to_the_exe() {
        let exe_dir = temp_dir("cleanup");
        let staging = exe_dir.join(".poo-update-42-123");
        let old = staging.join(OLD_BINARY);
        let good = vec!["42".to_string(), old.display().to_string()];
        let parsed = parse_cleanup_args(&good, &exe_dir).unwrap();
        assert_eq!(parsed.pid, 42);
        assert_eq!(parsed.old, old);
        assert_eq!(parsed.staging, staging);

        assert!(parse_cleanup_args(&[], &exe_dir).is_none());
        assert!(parse_cleanup_args(&good[..1], &exe_dir).is_none());
        assert!(parse_cleanup_args(&["0".into(), old.display().to_string()], &exe_dir).is_none());
        assert!(parse_cleanup_args(&["-1".into(), old.display().to_string()], &exe_dir).is_none());
        assert!(parse_cleanup_args(&["42".into(), "old-poo.exe".into()], &exe_dir).is_none());
        assert!(parse_cleanup_args(
            &["42".into(), exe_dir.join("poo.exe").display().to_string()],
            &exe_dir
        )
        .is_none());
        assert!(parse_cleanup_args(
            &["42".into(), exe_dir.join(OLD_BINARY).display().to_string()],
            &exe_dir
        )
        .is_none());
        let elsewhere = exe_dir.join("other");
        std::fs::create_dir_all(elsewhere.join(".poo-update-42-1")).unwrap();
        let outside = elsewhere.join(".poo-update-42-1").join(OLD_BINARY);
        assert!(parse_cleanup_args(&["42".into(), outside.display().to_string()], &exe_dir).is_none());
        let bad_name = exe_dir.join(".poo-update-x").join(OLD_BINARY);
        assert!(parse_cleanup_args(&["42".into(), bad_name.display().to_string()], &exe_dir).is_none());
        let wrong_file = exe_dir.join(".poo-update-42-1").join("other.exe");
        assert!(parse_cleanup_args(&["42".into(), wrong_file.display().to_string()], &exe_dir).is_none());
        let _ = std::fs::remove_dir_all(&exe_dir);
    }

    #[test]
    fn staging_names_are_ours_only() {
        assert!(is_staging_name(".poo-update-1"));
        assert!(is_staging_name(".poo-update-42-1700000000000"));
        assert!(!is_staging_name(".poo-update-"));
        assert!(!is_staging_name(".poo-update-abc"));
        assert!(!is_staging_name(".poo-update-1x"));
        assert!(!is_staging_name("poo-update-1"));
        assert!(!is_staging_name(".poo-update-../x"));
    }

    #[test]
    fn stale_staging_decision_is_conservative() {
        let now = SystemTime::UNIX_EPOCH + Duration::from_secs(10_000);
        let old = now - Duration::from_secs(3_600);
        let fresh = now - Duration::from_secs(600);
        assert!(stale_staging_removable(".poo-update-1-2", old, now, true, false, true));
        assert!(stale_staging_removable(".poo-update-1-2", old, now, true, true, false));
        assert!(!stale_staging_removable(".poo-update-1-2", fresh, now, true, false, true));
        assert!(!stale_staging_removable(".poo-update-1-2", old, now, false, false, true));
        assert!(!stale_staging_removable(".poo-update-1-2", old, now, true, true, true));
        assert!(!stale_staging_removable(".poo-other", old, now, true, false, false));
    }

    #[test]
    fn sweep_leaves_fresh_staging_and_foreign_folders_alone() {
        let exe_dir = temp_dir("sweep");
        let exe = exe_dir.join("poo.exe");
        std::fs::write(&exe, b"exe").unwrap();
        let fresh = exe_dir.join(".poo-update-7-99");
        std::fs::create_dir_all(&fresh).unwrap();
        std::fs::write(fresh.join(OLD_BINARY), b"old").unwrap();
        let foreign = exe_dir.join("not-poo");
        std::fs::create_dir_all(&foreign).unwrap();
        std::fs::write(foreign.join(OLD_BINARY), b"keep").unwrap();
        sweep_stale_staging(&exe, SystemTime::now());
        assert!(fresh.exists());
        assert!(foreign.join(OLD_BINARY).exists());
        let _ = std::fs::remove_dir_all(&exe_dir);
    }

    #[test]
    fn new_staging_dir_is_unique_and_removable() {
        let exe_dir = temp_dir("staging");
        let a = new_staging_dir(&exe_dir).unwrap();
        let b = new_staging_dir(&exe_dir).unwrap();
        assert_ne!(a, b);
        assert!(is_staging_name(a.file_name().unwrap().to_str().unwrap()));
        assert!(remove_staging_dir(&a));
        assert!(!a.exists());
        assert!(!remove_staging_dir(&exe_dir));
        assert!(exe_dir.exists());
        let _ = std::fs::remove_dir_all(&exe_dir);
    }
}
