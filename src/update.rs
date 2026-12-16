//! Self-update from GitHub releases through a `latest.json` manifest that the
//! install script reads too. Package-manager installs are left to their manager.

use crate::config::state_dir;
use crate::util::now;
#[cfg(unix)]
use crate::util::sha256_hex;
use crate::{REPO, VERSION};
use anyhow::{bail, Context, Result};
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Manifest {
    pub version: String,
    #[serde(default)]
    pub notes: String,
    #[serde(default)]
    pub assets: BTreeMap<String, String>,
    #[serde(default)]
    pub sha256: BTreeMap<String, String>,
}

#[derive(Debug, Clone, Serialize)]
pub struct Check {
    pub current: String,
    pub latest: String,
    pub update_available: bool,
    pub managed_by: Option<String>,
    pub notes: String,
}

pub fn manifest_url() -> String {
    std::env::var("POO_RELEASES_URL")
        .unwrap_or_else(|_| format!("https://github.com/{}/releases/latest/download/latest.json", REPO))
}

pub fn target_key() -> String {
    let arch = std::env::consts::ARCH;
    let os = match std::env::consts::OS {
        "macos" => "apple-darwin",
        "linux" => "unknown-linux-gnu",
        "windows" => "pc-windows-msvc",
        o => o,
    };
    format!("cli-{}-{}", arch, os)
}

fn parse_ver(v: &str) -> Vec<u64> {
    v.trim_start_matches('v')
        .split(|c| c == '.' || c == '-')
        .map(|p| p.parse().unwrap_or(0))
        .collect()
}

pub fn newer(latest: &str, current: &str) -> bool {
    parse_ver(latest) > parse_ver(current)
}

/// Which package manager owns this binary, if any.
pub fn managed_by(exe: &Path) -> Option<String> {
    let s = exe.to_string_lossy();
    // Before Homebrew: the cask links the app's bundled CLI into the brew prefix.
    if s.contains(".app/Contents/") {
        return Some("the Poo app: Sparkle updates the app and its bundled CLI together (Poo > Check for Updates…)".into());
    }
    if s.contains("/Cellar/") || s.contains("/Caskroom/") || s.contains("/homebrew/") || s.contains("/linuxbrew/") {
        return Some("brew upgrade poo".into());
    }
    if s.contains("/nix/store/") {
        return Some("your Nix configuration".into());
    }
    if s.contains("/mise/installs/") {
        return Some("mise upgrade poo".into());
    }
    let lower = s.to_ascii_lowercase();
    if lower.contains("\\scoop\\apps\\") {
        return Some("scoop update poo".into());
    }
    if lower.contains("\\microsoft\\winget\\packages\\") {
        return Some("winget upgrade poo".into());
    }
    if lower.contains("\\chocolatey\\") {
        return Some("choco upgrade poo".into());
    }
    if lower.contains("\\programs\\poo\\") {
        return Some("the Poo app: its updates replace the app and its bundled CLI together".into());
    }
    // A cargo build is a developer's binary: replacing it with a release would hide their changes.
    if is_cargo_build(&s) {
        return Some("cargo build (this is a development binary)".into());
    }
    None
}

/// A binary built by the release workflow, which sets POO_RELEASE_BUILD at compile time.
/// Anything else (cargo build, a copied dev binary, CARGO_TARGET_DIR elsewhere, the
/// unstamped 0.1.0 in Cargo.toml) is a developer's binary: never replaced by a release.
pub fn is_release_build() -> bool {
    option_env!("POO_RELEASE_BUILD").is_some_and(|v| v == "1") && VERSION != "0.1.0"
}

const DEV_BUILD: &str = "a new build: this is a development build of poo, so it does not update itself";

/// Who updates the running binary: its package manager, or nobody for a development build.
pub fn manager() -> Option<String> {
    managed_by(&current_exe()).or_else(|| (!is_release_build()).then(|| DEV_BUILD.to_string()))
}

fn current_exe() -> PathBuf {
    std::env::current_exe().map(|p| std::fs::canonicalize(&p).unwrap_or(p)).unwrap_or_default()
}

fn fetch(url: &str) -> Result<Vec<u8>> {
    let agent = ureq::Agent::config_builder()
        .timeout_global(Some(std::time::Duration::from_secs(60)))
        .user_agent(format!("poo/{}", VERSION))
        .build()
        .new_agent();
    let mut resp = agent.get(url).call().with_context(|| format!("GET {}", url))?;
    let body = resp.body_mut().with_config().limit(200 * 1024 * 1024).read_to_vec()?;
    Ok(body)
}

pub fn fetch_manifest() -> Result<Manifest> {
    let data = fetch(&manifest_url())?;
    serde_json::from_slice(&data).context("release manifest is not valid JSON")
}

pub fn check() -> Result<Check> {
    let m = fetch_manifest()?;
    let exe = current_exe();
    let _ = record_check(&m.version);
    Ok(Check {
        current: VERSION.into(),
        update_available: newer(&m.version, VERSION),
        latest: m.version,
        managed_by: managed_by(&exe).or_else(|| (!is_release_build()).then(|| DEV_BUILD.to_string())),
        notes: m.notes,
    })
}

/// Downloads, verifies and swaps in the new binary. Returns the new version.
pub fn run(force: bool) -> Result<String> {
    let m = fetch_manifest()?;
    install(&m, force)
}

fn install(m: &Manifest, force: bool) -> Result<String> {
    if !force && !newer(&m.version, VERSION) {
        return Ok(VERSION.into());
    }
    let exe = std::fs::canonicalize(std::env::current_exe()?)?;
    if let Some(mgr) = managed_by(&exe) {
        bail!("poo is not updated in place here; it is managed by {}", mgr);
    }
    if !is_release_build() {
        bail!("{} is a development build of poo; it does not replace itself with a release. Build it again, or install a release (see the README)", exe.display());
    }
    #[cfg(windows)]
    {
        install_windows(m, &exe)
    }
    #[cfg(unix)]
    {
        let key = target_key();
        let url = m.assets.get(&key).with_context(|| format!("no release asset for {}", key))?;
        let want = m.sha256.get(&key).with_context(|| format!("no checksum for {}", key))?;
        let data = fetch(url)?;
        let got = sha256_hex(&data);
        if !got.eq_ignore_ascii_case(want) {
            bail!("checksum mismatch for {} (expected {}, got {})", key, want, got);
        }
        let dir = exe.parent().context("binary has no parent folder")?;
        let staging = dir.join(format!(".poo-update-{}", std::process::id()));
        // Staged next to the binary so the final rename is atomic; removed on every path.
        let res = (|| -> Result<()> {
            std::fs::create_dir_all(&staging).context("could not write next to the poo binary (try `sudo poo update`)")?;
            let tarball = staging.join("poo.tar.gz");
            std::fs::write(&tarball, &data)?;
            let st = std::process::Command::new("tar")
                .args(["-xzf", &tarball.to_string_lossy(), "-C", &staging.to_string_lossy()])
                .status()?;
            if !st.success() {
                bail!("could not unpack the update");
            }
            let new_bin = find_binary(&staging).context("update archive has no poo binary")?;
            use std::os::unix::fs::PermissionsExt;
            std::fs::set_permissions(&new_bin, std::fs::Permissions::from_mode(0o755))?;
            std::fs::rename(&new_bin, &exe).context("could not replace the poo binary (permissions?)")?;
            Ok(())
        })();
        let _ = std::fs::remove_dir_all(&staging);
        res?;
        let _ = write_stamp(&Stamp { checked_at: now(), latest: m.version.clone(), updated_from: Some(VERSION.into()) });
        Ok(m.version.clone())
    }
}

/// Downloads and swaps the Windows CLI. The running executable is renamed aside first; the
/// new copy takes its place, and a detached copy of the new binary deletes the old one once
/// this process has exited.
#[cfg(windows)]
fn install_windows(m: &Manifest, exe: &Path) -> Result<String> {
    let key = target_key();
    let url = m.assets.get(&key).with_context(|| format!("no release asset for {}", key))?;
    let want = m.sha256.get(&key).with_context(|| format!("no checksum for {}", key))?;
    let data = fetch(url)?;
    let got = crate::util::sha256_hex(&data);
    if !got.eq_ignore_ascii_case(want) {
        bail!("checksum mismatch for {} (expected {}, got {})", key, want, got);
    }
    let dir = exe.parent().context("binary has no parent folder")?;
    let staging = dir.join(format!(".poo-update-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&staging);
    let res = (|| -> Result<()> {
        std::fs::create_dir_all(&staging).context("could not write next to the poo binary")?;
        let new_bin = staging.join("poo.exe");
        extract_poo_exe(&data, &new_bin)?;
        let old = staging.join("old-poo.exe");
        std::fs::rename(exe, &old).context("could not move the running poo aside (permissions?)")?;
        if let Err(e) = std::fs::rename(&new_bin, exe) {
            let _ = std::fs::rename(&old, exe);
            return Err(e).context("could not replace the poo binary");
        }
        spawn_cleanup(&old, &staging);
        Ok(())
    })();
    if res.is_err() {
        let _ = std::fs::remove_dir_all(&staging);
    }
    res?;
    let _ = write_stamp(&Stamp { checked_at: now(), latest: m.version.clone(), updated_from: Some(VERSION.into()) });
    Ok(m.version.clone())
}

#[cfg(windows)]
fn spawn_cleanup(old: &Path, staging: &Path) {
    let Ok(current) = std::env::current_exe() else { return };
    let mut cmd = std::process::Command::new(current);
    cmd.arg("__update-cleanup")
        .arg(std::process::id().to_string())
        .arg(old)
        .arg(staging)
        .env("POO_NO_UPDATE_CHECK", "1")
        .stdin(std::process::Stdio::null())
        .stdout(std::process::Stdio::null())
        .stderr(std::process::Stdio::null());
    detach(&mut cmd);
    let _ = cmd.spawn();
}

/// Removes the previous binary and the update folder once the process that ran it is gone.
#[cfg(windows)]
pub fn cleanup_old_from_args() {
    let args: Vec<String> = std::env::args().skip(2).collect();
    if args.len() != 3 {
        return;
    }
    let Ok(pid) = args[0].parse::<u32>() else { return };
    wait_for_exit(pid, std::time::Duration::from_secs(60));
    for _ in 0..20 {
        if std::fs::remove_file(&args[1]).is_ok() || !Path::new(&args[1]).exists() {
            break;
        }
        std::thread::sleep(std::time::Duration::from_millis(200));
    }
    let _ = std::fs::remove_dir_all(&args[2]);
}

#[cfg(not(windows))]
pub fn cleanup_old_from_args() {}

#[cfg(windows)]
fn wait_for_exit(pid: u32, limit: std::time::Duration) {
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
        std::thread::sleep(limit.min(std::time::Duration::from_secs(2)));
    }
}

#[cfg(windows)]
fn extract_poo_exe(data: &[u8], dest: &Path) -> Result<()> {
    use std::io::Cursor;
    let mut zip = zip::ZipArchive::new(Cursor::new(data)).context("update archive is not a zip")?;
    let idx = (0..zip.len())
        .find(|&i| zip.by_index(i).ok().is_some_and(|e| entry_is_poo_exe(e.name())))
        .context("update archive has no poo.exe")?;
    let mut entry = zip.by_index(idx)?;
    if entry.size() > 300 * 1024 * 1024 {
        bail!("update archive's poo.exe is too large");
    }
    let mut out = std::fs::File::create(dest)?;
    std::io::copy(&mut entry, &mut out)?;
    drop(out);
    Ok(())
}

#[cfg(windows)]
fn entry_is_poo_exe(name: &str) -> bool {
    name.replace('\\', "/").rsplit('/').next().is_some_and(|n| n.eq_ignore_ascii_case("poo.exe"))
}

#[cfg(unix)]
fn find_binary(dir: &Path) -> Option<PathBuf> {
    for e in walk(dir) {
        if e.file_name().map(|n| n == "poo").unwrap_or(false) && e.is_file() {
            return Some(e);
        }
    }
    None
}

#[cfg(unix)]
fn walk(dir: &Path) -> Vec<PathBuf> {
    let mut out = vec![];
    if let Ok(rd) = std::fs::read_dir(dir) {
        for e in rd.flatten() {
            let p = e.path();
            if p.is_dir() {
                out.extend(walk(&p));
            } else {
                out.push(p);
            }
        }
    }
    out
}

#[derive(Serialize, Deserialize, Default)]
struct Stamp {
    checked_at: i64,
    latest: String,
    /// Set when poo replaced itself: the version it replaced, said once by the next command.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    updated_from: Option<String>,
}

const DAY: i64 = 86400;

/// The last update check on record (no network): when it ran and the latest version it saw.
pub fn last_check() -> Option<(i64, String)> {
    let st = read_stamp();
    (st.checked_at > 0 && !st.latest.is_empty()).then_some((st.checked_at, st.latest))
}

fn stamp_path() -> PathBuf {
    state_dir().join("update-check.json")
}

fn read_stamp() -> Stamp {
    std::fs::read(stamp_path()).ok().and_then(|d| serde_json::from_slice(&d).ok()).unwrap_or_default()
}

fn write_stamp(st: &Stamp) -> Result<()> {
    let p = stamp_path();
    std::fs::create_dir_all(p.parent().unwrap())?;
    let tmp = p.with_extension(format!("tmp{}", std::process::id()));
    std::fs::write(&tmp, serde_json::to_vec(st)?)?;
    std::fs::rename(tmp, p)?;
    Ok(())
}

fn record_check(latest: &str) -> Result<()> {
    let old = read_stamp();
    write_stamp(&Stamp { checked_at: now(), latest: latest.into(), updated_from: old.updated_from })
}

/// Whether this run may look for updates on its own: a person at a terminal, not CI,
/// not a test, not the copy inside Poo.app (Sparkle owns that one).
/// Agents and scripts count too: a CLI only an agent runs still updates itself.
pub fn background_allowed() -> bool {
    if ["CI", "POO_NO_UPDATE_CHECK"].iter().any(|k| std::env::var_os(k).is_some_and(|v| !v.is_empty())) {
        return false;
    }
    let exe = current_exe().to_string_lossy().to_string();
    !exe.contains(".app/Contents/") && !is_cargo_build(&exe) && is_release_build()
}

/// A binary inside a cargo target folder (`target/debug/poo`, `target/<triple>/release/poo`).
fn is_cargo_build(path: &str) -> bool {
    let p = path.replace('\\', "/");
    p.contains("/target/") && (p.contains("/debug/") || p.contains("/release/"))
}

/// Called at the start of a command. Costs one small file read: when the last check is
/// a day old it spawns `poo update --background` detached and returns at once. Returns a
/// one-line hint when a newer version is known and will not be installed on its own.
pub fn background(auto: bool) -> Option<String> {
    let mut st = read_stamp();
    // The background run replaced this binary since the last command: say so once.
    if let Some(from) = st.updated_from.take() {
        let _ = write_stamp(&st);
        if from != VERSION && st.latest == VERSION {
            return Some(format!("Updated poo {} → {}.", from, VERSION));
        }
    }
    if now() - st.checked_at > DAY {
        // Claim today's check first so parallel commands do not all spawn one.
        st.checked_at = now();
        if write_stamp(&st).is_ok() {
            spawn_background();
        }
    }
    if st.latest.is_empty() || !newer(&st.latest, VERSION) {
        return None;
    }
    let exe = current_exe();
    match managed_by(&exe) {
        Some(mgr) => Some(format!("poo {} is available (you have {}). Update with {}.", st.latest, VERSION, mgr)),
        // The background run installs it, unless it can't write next to the binary.
        None if auto && exe.parent().is_some_and(writable) => None,
        None if auto => Some(format!("poo {} is available (you have {}). {}", st.latest, VERSION, update_hint(true))),
        None => Some(format!("poo {} is available (you have {}). {}", st.latest, VERSION, update_hint(false))),
    }
}

/// How to get a newer poo where it cannot replace itself.
fn update_hint(auto: bool) -> &'static str {
    if auto && !cfg!(windows) {
        "Run `sudo poo update`."
    } else {
        "Run `poo update`."
    }
}

fn writable(dir: &Path) -> bool {
    let probe = dir.join(format!(".poo-write-{}", std::process::id()));
    let ok = std::fs::write(&probe, b"").is_ok();
    let _ = std::fs::remove_file(&probe);
    ok
}

fn spawn_background() {
    let Ok(exe) = std::env::current_exe() else { return };
    let mut cmd = std::process::Command::new(exe);
    cmd.args(["update", "--background"])
        .env("POO_NO_UPDATE_CHECK", "1")
        .stdin(std::process::Stdio::null())
        .stdout(std::process::Stdio::null())
        .stderr(std::process::Stdio::null());
    detach(&mut cmd);
    let _ = cmd.spawn();
}

/// Starts the updater apart from this process and console.
#[cfg(unix)]
fn detach(cmd: &mut std::process::Command) {
    use std::os::unix::process::CommandExt;
    // Its own process group: Ctrl-C in the terminal does not reach it.
    cmd.process_group(0);
}

#[cfg(windows)]
fn detach(cmd: &mut std::process::Command) {
    use std::os::windows::process::CommandExt;
    const CREATE_NO_WINDOW: u32 = 0x0800_0000;
    const DETACHED_PROCESS: u32 = 0x0000_0008;
    cmd.creation_flags(CREATE_NO_WINDOW | DETACHED_PROCESS);
}

/// What `poo update --background` does: record the latest version and, when allowed,
/// install it. Never prints; failures wait for tomorrow's check.
pub fn background_run(auto: bool) -> Result<Option<String>> {
    let m = fetch_manifest()?;
    record_check(&m.version)?;
    if !auto || !newer(&m.version, VERSION) || manager().is_some() {
        return Ok(None);
    }
    install(&m, false).map(Some)
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn versions() {
        assert!(newer("0.2.0", "0.1.9"));
        assert!(newer("v1.0.0", "0.9.9"));
        assert!(!newer("0.1.0", "0.1.0"));
        assert!(!newer("0.1.0", "0.2.0"));
        assert!(newer("0.1.10", "0.1.9"));
    }

    #[test]
    fn target_keys_name_the_platform() {
        #[cfg(all(windows, target_arch = "x86_64"))]
        assert_eq!(target_key(), "cli-x86_64-pc-windows-msvc");
        #[cfg(all(target_os = "macos", target_arch = "aarch64"))]
        assert_eq!(target_key(), "cli-aarch64-apple-darwin");
        assert!(target_key().starts_with("cli-"));
    }

    #[test]
    fn dev_builds_never_replace_themselves() {
        // Tests are built without POO_RELEASE_BUILD, like any developer's binary.
        assert!(!is_release_build());
        assert!(manager().is_some());
        assert!(!background_allowed());
    }

    #[test]
    fn managed() {
        assert!(managed_by(Path::new("/Applications/Poo.app/Contents/Resources/bin/poo")).unwrap().contains("Sparkle"));
        assert!(managed_by(Path::new("/opt/homebrew/Cellar/poo/0.1.3/bin/poo")).unwrap().contains("brew"));
        assert!(managed_by(Path::new("/Users/me/.local/bin/poo")).is_none());
        assert!(managed_by(Path::new("/Users/me/dev/poo/target/debug/poo")).unwrap().contains("cargo"));
        assert!(managed_by(Path::new("/Users/me/dev/poo/target/aarch64-apple-darwin/release/poo")).unwrap().contains("cargo"));
        assert!(managed_by(Path::new(r"C:\Users\me\dev\poo\target\debug\poo.exe")).unwrap().contains("cargo"));
        assert!(managed_by(Path::new(r"C:\Users\me\scoop\apps\poo\current\poo.exe")).unwrap().contains("scoop"));
        assert!(managed_by(Path::new(r"C:\Users\me\AppData\Local\Microsoft\WinGet\Packages\poo\poo.exe")).unwrap().contains("winget"));
        assert!(managed_by(Path::new(r"C:\Users\me\AppData\Local\Programs\Poo\bin\poo.exe")).unwrap().contains("Poo app"));
    }

    #[cfg(windows)]
    #[test]
    fn update_zip_extracts_only_the_poo_binary() {
        use std::io::{Cursor, Write};
        use zip::write::SimpleFileOptions;

        assert!(entry_is_poo_exe("poo/poo.exe"));
        assert!(entry_is_poo_exe("poo\\POO.EXE"));
        assert!(!entry_is_poo_exe("poo/README.md"));
        assert!(!entry_is_poo_exe("poo/notpoo.exe"));

        let mut buf = Cursor::new(Vec::new());
        {
            let mut w = zip::ZipWriter::new(&mut buf);
            let opts = SimpleFileOptions::default();
            w.start_file("poo/README.md", opts).unwrap();
            w.write_all(b"readme").unwrap();
            w.start_file("poo/poo.exe", opts).unwrap();
            w.write_all(b"MZ-new-binary").unwrap();
            w.finish().unwrap();
        }
        let dir = std::env::temp_dir().join(format!("poo-update-test-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let dest = dir.join("poo.exe");
        extract_poo_exe(buf.get_ref(), &dest).unwrap();
        assert_eq!(std::fs::read(&dest).unwrap(), b"MZ-new-binary");

        let mut empty = Cursor::new(Vec::new());
        {
            let mut w = zip::ZipWriter::new(&mut empty);
            w.start_file("poo/README.md", SimpleFileOptions::default()).unwrap();
            w.write_all(b"readme").unwrap();
            w.finish().unwrap();
        }
        assert!(extract_poo_exe(empty.get_ref(), &dest).is_err());
        let _ = std::fs::remove_dir_all(&dir);
    }
}
