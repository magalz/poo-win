use sha2::{Digest, Sha256};
use std::ffi::{OsStr, OsString};
use std::path::{Path, PathBuf};
use std::time::{SystemTime, UNIX_EPOCH};

/// "1 item", "3 items".
pub fn plural(n: u64, one: &str) -> String {
    format!("{} {}{}", n, one, if n == 1 { "" } else { "s" })
}

pub fn home() -> PathBuf {
    crate::platform::home()
}

/// The running executable's path as a normal display/spawn path (without Windows'
/// `\\?\` verbatim prefix), falling back to `poo` when it cannot be read.
pub fn current_exe_path() -> String {
    let fallback = if cfg!(windows) { "poo.exe" } else { "poo" };
    std::env::current_exe()
        .ok()
        .and_then(|p| std::fs::canonicalize(p).ok())
        .map(|p| {
            let s = p.to_string_lossy().into_owned();
            #[cfg(windows)]
            {
                if let Some(rest) = s.strip_prefix(r"\\?\UNC\") {
                    return format!(r"\\{}", rest);
                }
                if let Some(rest) = s.strip_prefix(r"\\?\") {
                    return rest.to_string();
                }
            }
            s
        })
        .unwrap_or_else(|| fallback.to_string())
}

/// Folders only Full Disk Access can list, in the order they are tried. macOS 27 no longer
/// has the per-user TCC folder, so the ones after it carry the check there.
pub const FULL_DISK_ACCESS_PROBES: [&str; 4] =
    ["Library/Application Support/com.apple.TCC", "Library/Safari", "Library/Mail", "Library/Messages"];

/// Whether this process has Full Disk Access: the first probe folder that exists decides,
/// since the grant covers all of them at once. Never prompts.
pub fn has_full_disk_access() -> bool {
    #[cfg(windows)]
    {
        true
    }
    #[cfg(not(windows))]
    {
        full_disk_access_in(&home())
    }
}

#[cfg(not(windows))]
fn full_disk_access_in(home: &Path) -> bool {
    for rel in FULL_DISK_ACCESS_PROBES {
        match std::fs::read_dir(home.join(rel)) {
            Ok(_) => return true,
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => continue,
            Err(_) => return false,
        }
    }
    false
}

#[cfg(all(test, not(windows)))]
#[test]
fn full_disk_access_skips_missing_probe_folders() {
    let home = std::env::temp_dir().join(format!("poo-fda-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&home);
    std::fs::create_dir_all(&home).unwrap();
    assert!(!full_disk_access_in(&home));
    // No TCC folder (macOS 27), but a readable Safari folder still answers.
    std::fs::create_dir_all(home.join("Library/Safari")).unwrap();
    assert!(full_disk_access_in(&home));
    std::fs::remove_dir_all(&home).unwrap();
}

/// The per-user cache folder macOS keeps next to $TMPDIR (/var/folders/../C).
pub fn darwin_user_cache_dir() -> Option<PathBuf> {
    let tmp = std::env::var("TMPDIR").ok()?;
    darwin_user_cache_from(&tmp)
}

fn darwin_user_cache_from(tmp: &str) -> Option<PathBuf> {
    let t = PathBuf::from(tmp.trim_end_matches('/'));
    if t.file_name()? != "T" {
        return None;
    }
    let c = t.parent()?.join("C");
    c.is_dir().then_some(c)
}

/// Expands the leading environment token in a path.
pub fn expand(path: &str) -> PathBuf {
    expand_with(path, &|k| std::env::var_os(k))
}

/// Like [`expand`], with the environment supplied by `get`.
pub fn expand_with(path: &str, get: &dyn Fn(&str) -> Option<OsString>) -> PathBuf {
    #[cfg(not(windows))]
    {
        let home = crate::platform::home_from(get);
        if let Some(rest) = path.strip_prefix("$DARWIN_USER_CACHE_DIR") {
            if let Some(c) = get("TMPDIR").and_then(|v| v.into_string().ok()).and_then(|t| darwin_user_cache_from(&t)) {
                return PathBuf::from(format!("{}{}", c.display(), rest));
            }
            return PathBuf::from("/nonexistent-darwin-user-cache-dir");
        }
        let tmp = get("TMPDIR").and_then(|v| v.into_string().ok()).unwrap_or_else(|| "/tmp".into());
        let tmp = tmp.trim_end_matches('/').to_string();
        if path == "~" {
            return home;
        }
        if let Some(rest) = path.strip_prefix("~/") {
            return home.join(rest);
        }
        if let Some(rest) = path.strip_prefix("$HOME") {
            return PathBuf::from(format!("{}{}", home.display(), rest));
        }
        if let Some(rest) = path.strip_prefix("$TMPDIR") {
            return PathBuf::from(format!("{}{}", tmp, rest));
        }
        PathBuf::from(path)
    }
    #[cfg(windows)]
    {
        let home = crate::platform::home_from(get);
        if path == "~" {
            return home;
        }
        if let Some(rest) = path.strip_prefix("~/").or_else(|| path.strip_prefix("~\\")) {
            return home.join(rest);
        }
        for tok in ["$HOME", "$TEMP", "$TMP", "$TMPDIR", "$DARWIN_USER_CACHE_DIR"] {
            if let Some(rest) = path.strip_prefix(tok) {
                let found = match tok {
                    "$HOME" => get("USERPROFILE").or_else(|| get("HOME")).filter(|v| !v.is_empty()),
                    "$TEMP" | "$TMP" | "$TMPDIR" => get("TEMP").or_else(|| get("TMP")).filter(|v| !v.is_empty()),
                    _ => None,
                };
                return match found {
                    Some(v) => crate::platform::join_prefix(PathBuf::from(v), rest),
                    None => crate::platform::unresolved_path(rest),
                };
            }
        }
        if let Some(rest) = path.strip_prefix('%') {
            if let Some(end) = rest.find('%') {
                let name = rest[..end].to_ascii_uppercase();
                let tail = &rest[end + 1..];
                let names: &[&str] = match name.as_str() {
                    "LOCALAPPDATA" => &["LOCALAPPDATA"],
                    "APPDATA" => &["APPDATA"],
                    "TEMP" | "TMP" => &["TEMP", "TMP"],
                    "USERPROFILE" => &["USERPROFILE"],
                    "PROGRAMDATA" => &["PROGRAMDATA"],
                    "PROGRAMFILES" => &["PROGRAMFILES"],
                    "PROGRAMFILES(X86)" => &["PROGRAMFILES(X86)", "ProgramFiles(x86)"],
                    "SYSTEMROOT" | "WINDIR" => &["SYSTEMROOT", "SystemRoot", "WINDIR"],
                    _ => &[],
                };
                return match names.iter().find_map(|k| get(k).filter(|v| !v.is_empty())) {
                    Some(v) => crate::platform::join_prefix(PathBuf::from(v), tail),
                    None => crate::platform::unresolved_path(tail),
                };
            }
        }
        PathBuf::from(path)
    }
}

/// Windows canonical paths carry a `\\?\` prefix; display and JSON use the native form.
pub fn strip_verbatim_prefix(s: &str) -> String {
    if let Some(rest) = s.strip_prefix(r"\\?\") {
        if let Some(unc) = rest.strip_prefix("UNC\\") {
            return format!(r"\\{}", unc);
        }
        let b = rest.as_bytes();
        if b.len() >= 3 && b[0].is_ascii_alphabetic() && b[1] == b':' && (b[2] == b'\\' || b[2] == b'/') {
            return rest.to_string();
        }
    }
    s.to_string()
}

pub fn display_path(path: &Path) -> String {
    strip_verbatim_prefix(&path.to_string_lossy())
}

pub fn strip_verbatim_path(path: &Path) -> PathBuf {
    PathBuf::from(display_path(path))
}

/// Shortens a path for display by replacing the home prefix with `~`.
pub fn tilde(path: &Path) -> String {
    let path = strip_verbatim_path(path);
    let h = strip_verbatim_path(&home());
    if let Ok(rest) = path.strip_prefix(&h) {
        if rest.as_os_str().is_empty() {
            return "~".into();
        }
        return format!("~/{}", rest.display());
    }
    path.display().to_string()
}

pub fn now() -> i64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_secs() as i64)
        .unwrap_or(0)
}

pub fn system_time_secs(t: SystemTime) -> i64 {
    t.duration_since(UNIX_EPOCH)
        .map(|d| d.as_secs() as i64)
        .unwrap_or(0)
}

/// Decimal units, matching Finder and `df -H`.
pub fn bytes(n: u64) -> String {
    const UNITS: [&str; 5] = ["B", "KB", "MB", "GB", "TB"];
    let mut v = n as f64;
    let mut i = 0;
    while v >= 1000.0 && i < UNITS.len() - 1 {
        v /= 1000.0;
        i += 1;
    }
    if i == 0 {
        format!("{} B", n)
    } else if v >= 100.0 {
        format!("{:.0} {}", v, UNITS[i])
    } else if v >= 10.0 {
        format!("{:.1} {}", v, UNITS[i])
    } else {
        format!("{:.2} {}", v, UNITS[i])
    }
}

/// Parses sizes like `20G`, `1.5GB`, `500M`, `2048` (bytes).
pub fn parse_bytes(s: &str) -> Option<u64> {
    let s = s.trim().to_ascii_uppercase().replace(' ', "");
    let (num, unit): (String, String) = s.chars().partition(|c| c.is_ascii_digit() || *c == '.');
    let n: f64 = num.parse().ok()?;
    let mult: f64 = match unit.trim_end_matches('B').trim_end_matches('I') {
        "" => 1.0,
        "K" => 1e3,
        "M" => 1e6,
        "G" => 1e9,
        "T" => 1e12,
        _ => return None,
    };
    Some((n * mult) as u64)
}

/// What to type instead of a bad size.
pub const SIZE_HINT: &str = "try 20G or 500M";

/// A size a person or agent typed (`poo free 20G`, `--min 500M`). A bare number is refused:
/// `20` would be read as 20 bytes, which nobody means.
pub fn parse_size(s: &str) -> std::result::Result<u64, String> {
    let t = s.trim();
    if !t.is_empty() && t.chars().all(|c| c.is_ascii_digit() || c == '.') {
        return Err(format!("`{}` needs a unit", t));
    }
    parse_bytes(t).ok_or_else(|| format!("`{}` is not a size", t))
}

pub fn age(secs: i64) -> String {
    let d = (now() - secs).max(0);
    if d < 60 {
        "just now".into()
    } else if d < 3600 {
        format!("{}m ago", d / 60)
    } else if d < 86400 {
        format!("{}h ago", d / 3600)
    } else if d < 86400 * 60 {
        format!("{}d ago", d / 86400)
    } else if d < 86400 * 730 {
        format!("{}mo ago", d / (86400 * 30))
    } else {
        format!("{}y ago", d / (86400 * 365))
    }
}

/// A rough duration: 40 minutes, 5 hours, 3 days.
pub fn span(d: i64) -> String {
    let d = d.max(0);
    let (n, unit) = if d < 3600 { ((d / 60).max(1), "minute") } else if d < 2 * 86400 { (d / 3600, "hour") } else { (d / 86400, "day") };
    format!("{} {}{}", n, unit, if n == 1 { "" } else { "s" })
}

/// A short duration: 45s, 3m, 2h 5m.
pub fn ago_secs(d: i64) -> String {
    let d = d.max(0);
    if d < 60 {
        format!("{}s", d)
    } else if d < 3600 {
        format!("{}m", d / 60)
    } else {
        format!("{}h {}m", d / 3600, (d % 3600) / 60)
    }
}

pub fn days_since(secs: i64) -> i64 {
    ((now() - secs).max(0)) / 86400
}

/// RFC 3339 UTC timestamp without external crates.
pub fn iso8601(secs: i64) -> String {
    let days = secs.div_euclid(86400);
    let rem = secs.rem_euclid(86400);
    let (y, m, d) = civil_from_days(days);
    format!(
        "{:04}-{:02}-{:02}T{:02}:{:02}:{:02}Z",
        y,
        m,
        d,
        rem / 3600,
        (rem % 3600) / 60,
        rem % 60
    )
}

fn civil_from_days(z: i64) -> (i64, u32, u32) {
    let z = z + 719468;
    let era = if z >= 0 { z } else { z - 146096 } / 146097;
    let doe = (z - era * 146097) as u64;
    let yoe = (doe - doe / 1460 + doe / 36524 - doe / 146096) / 365;
    let y = yoe as i64 + era * 400;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = (doy - (153 * mp + 2) / 5 + 1) as u32;
    let m = if mp < 10 { mp + 3 } else { mp - 9 } as u32;
    (if m <= 2 { y + 1 } else { y }, m, d)
}

pub fn short_hash(s: &str) -> String {
    let digest = Sha256::digest(s.as_bytes());
    digest[..6].iter().map(|b| format!("{:02x}", b)).collect()
}

pub fn sha256_hex(data: &[u8]) -> String {
    Sha256::digest(data).iter().map(|b| format!("{:02x}", b)).collect()
}

pub fn is_tty(fd: i32) -> bool {
    crate::platform::is_tty(fd)
}

/// Color for human output: off when NO_COLOR is set to anything non-empty (no-color.org),
/// for TERM=dumb, and when stdout is not a terminal unless CLICOLOR_FORCE asks for it.
pub fn color_enabled() -> bool {
    if no_color() {
        return false;
    }
    let forced = std::env::var("CLICOLOR_FORCE").is_ok_and(|v| !v.is_empty() && v != "0");
    forced || is_tty(1)
}

pub fn no_color() -> bool {
    std::env::var("NO_COLOR").is_ok_and(|v| !v.is_empty()) || std::env::var("TERM").is_ok_and(|t| t == "dumb")
}

/// Runs a command with a timeout and returns stdout on success.
pub fn run_capture(cmd: &[&str], timeout_secs: u64) -> Option<String> {
    run_capture_bytes(cmd, timeout_secs).map(|out| String::from_utf8_lossy(&out).into_owned())
}

/// Background scans running now: while there is one, what poo starts runs at background
/// priority too.
static BACKGROUND_SCANS: std::sync::atomic::AtomicUsize = std::sync::atomic::AtomicUsize::new(0);

/// Held while a scan runs at background priority; the commands started meanwhile (git, gh,
/// the providers' tools) run there too. Dropped, even by a panic, it stops.
pub struct BackgroundChildren(());

impl BackgroundChildren {
    pub fn start() -> Self {
        BACKGROUND_SCANS.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
        BackgroundChildren(())
    }
}

impl Drop for BackgroundChildren {
    fn drop(&mut self) {
        BACKGROUND_SCANS.fetch_sub(1, std::sync::atomic::Ordering::Relaxed);
    }
}

/// Puts the calling thread at background priority: lowest CPU priority, the efficiency cores,
/// throttled disk and network I/O (`PRIO_DARWIN_BG`). Only that thread: the interface and the
/// rest of the process keep their priority. Does nothing off macOS.
pub fn lower_thread_priority() {
    #[cfg(target_os = "macos")]
    // SAFETY: setpriority takes plain integers; `who` 0 is the calling thread.
    unsafe {
        libc::setpriority(libc::PRIO_DARWIN_THREAD, 0, libc::PRIO_DARWIN_BG);
    }
}

/// Puts a child that just started at background priority while a background scan runs. Set
/// after the spawn, from here: a `pre_exec` hook would make every start a fork instead of a
/// posix_spawn. A child does not take it from the thread that started it, but what the child
/// starts afterwards does take it from the child.
fn background_child(pid: u32) {
    if BACKGROUND_SCANS.load(std::sync::atomic::Ordering::Relaxed) == 0 {
        return;
    }
    #[cfg(target_os = "macos")]
    // SAFETY: setpriority takes plain integers; a child that already exited is just an error.
    unsafe {
        libc::setpriority(libc::PRIO_DARWIN_PROCESS, pid as libc::id_t, libc::PRIO_DARWIN_BG);
    }
    #[cfg(not(target_os = "macos"))]
    let _ = pid;
}

pub(crate) fn run_capture_bytes(cmd: &[&str], timeout_secs: u64) -> Option<Vec<u8>> {
    let argv: Vec<String> = cmd.iter().map(|s| s.to_string()).collect();
    let first = cmd.first()?;
    let program = which(first).map(|p| p.to_string_lossy().into_owned()).unwrap_or_else(|| first.to_string());
    let mut command = build_command(&argv).ok()?;
    command.env("PATH", tool_path(&program));
    match run_command(command, timeout_secs)? {
        (status, out) if status.success() => Some(out),
        _ => None,
    }
}

/// Runs a prepared command with a timeout: its exit status and stdout, whatever the status.
/// None when it could not start, timed out or its output could not be read.
pub(crate) fn run_command(command: std::process::Command, timeout_secs: u64) -> Option<(std::process::ExitStatus, Vec<u8>)> {
    run_reading(command, timeout_secs, false).map(|(status, out, _)| (status, out))
}

/// `run_command`, with what the command wrote to stderr as well.
pub(crate) fn run_command_with_stderr(command: std::process::Command, timeout_secs: u64) -> Option<(std::process::ExitStatus, Vec<u8>, Vec<u8>)> {
    run_reading(command, timeout_secs, true)
}

fn run_reading(mut command: std::process::Command, timeout_secs: u64, stderr: bool) -> Option<(std::process::ExitStatus, Vec<u8>, Vec<u8>)> {
    use std::io::Read;
    use std::process::Stdio;
    // Its own process group, so a timeout also stops what it started.
    command
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(if stderr { Stdio::piped() } else { Stdio::null() });
    crate::platform::configure_capture(&mut command);
    let mut child = crate::platform::spawn_captured(&mut command).ok()?;
    background_child(child.id());
    // Each pipe is read on its own thread, so a full one never blocks the child.
    fn read(mut r: impl Read + Send + 'static) -> std::sync::mpsc::Receiver<Option<Vec<u8>>> {
        let (tx, rx) = std::sync::mpsc::channel();
        std::thread::spawn(move || {
            let mut buf = Vec::new();
            let _ = tx.send(r.read_to_end(&mut buf).ok().map(|_| buf));
        });
        rx
    }
    let Some(stdout) = child.stdout.take() else {
        crate::platform::kill_group(child.id());
        let _ = child.kill();
        let _ = child.wait();
        return None;
    };
    let out_rx = read(stdout);
    let err_rx = child.stderr.take().map(read);
    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(timeout_secs);
    match crate::platform::wait_until(&mut child, deadline) {
        crate::platform::WaitOutcome::Exited(status) => {
            let out = finish_reading(&child, &out_rx, deadline);
            let err = match err_rx {
                Some(rx) => finish_reading(&child, &rx, deadline),
                None => Some(vec![]),
            };
            crate::platform::release_group(child.id());
            Some((status, out?, err?))
        }
        crate::platform::WaitOutcome::TimedOut | crate::platform::WaitOutcome::Failed(_) => None,
    }
}

/// Waits for a reader thread after the child exited. Something it started may still hold
/// the pipe open: past the deadline, that is killed (the group outlives its exited leader
/// while members remain) and whatever was read so far is kept.
fn finish_reading<T>(child: &std::process::Child, rx: &std::sync::mpsc::Receiver<T>, deadline: std::time::Instant) -> T
where
    T: Default,
{
    let left = deadline.saturating_duration_since(std::time::Instant::now());
    if let Ok(v) = rx.recv_timeout(left) {
        return v;
    }
    crate::platform::kill_group(child.id());
    rx.recv_timeout(std::time::Duration::from_millis(500)).unwrap_or_default()
}

/// The answer of a probe or guard command. Anything but a clean yes means skip.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Probe {
    /// Exited 0.
    Yes,
    /// Ran and said no (non-zero exit), with what it printed.
    No(String),
    /// Could not tell: missing tool, spawn error or timeout.
    Unknown(String),
}

/// Runs a probe with a timeout, optionally feeding stdin. Never through a shell.
pub fn run_probe(argv: &[String], stdin: Option<&[u8]>, timeout_secs: u64) -> Probe {
    use std::io::{Read, Write};
    use std::process::Stdio;
    let Some(bin) = argv.first() else { return Probe::Unknown("empty command".into()) };
    // The same tool, wherever poo was started from: a full PATH, and the home folder as the
    // working folder (the app and launchd start in /, where pnpm looks for a store on the
    // read-only system volume).
    let name = Path::new(bin).file_name().map(|n| n.to_string_lossy().to_string()).unwrap_or_else(|| bin.clone());
    // The scan keeps the full path; a tool that moved since (nvm or fnm switched versions)
    // is looked up again by name.
    let moved = Path::new(bin).is_absolute() && !Path::new(bin).is_file();
    let found = which(bin).or_else(|| moved.then(|| which(&name)).flatten());
    if moved && found.is_none() {
        return Probe::Unknown(format!("`{}` is no longer where the scan found it, and is not installed elsewhere; scan again", name));
    }
    let program = found.map(|p| p.to_string_lossy().to_string()).unwrap_or_else(|| bin.clone());
    let mut resolved_argv = argv.to_vec();
    resolved_argv[0] = program.clone();
    let mut c = match build_command(&resolved_argv) {
        Ok(c) => c,
        Err(e) => return Probe::Unknown(e),
    };
    c.env("PATH", tool_path(&program))
        .current_dir(home())
        .stdin(if stdin.is_some() { Stdio::piped() } else { Stdio::null() })
        .stdout(Stdio::piped())
        .stderr(Stdio::piped());
    crate::platform::configure_capture(&mut c);
    let spawned = crate::platform::spawn_captured(&mut c);
    let mut child = match spawned {
        Ok(c) => c,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Probe::Unknown(format!("`{}` is not installed", name)),
        Err(e) => return Probe::Unknown(format!("`{}` did not start: {}", name, e)),
    };
    if let (Some(data), Some(mut s)) = (stdin, child.stdin.take()) {
        let data = data.to_vec();
        std::thread::spawn(move || {
            let _ = s.write_all(&data);
        });
    }
    fn drain<R: Read + Send + 'static>(r: Option<R>) -> std::thread::JoinHandle<String> {
        std::thread::spawn(move || {
            let mut s = String::new();
            if let Some(mut r) = r {
                let _ = r.read_to_string(&mut s);
            }
            s
        })
    }
    let out = drain(child.stdout.take());
    let err = drain(child.stderr.take());
    let (tx, rx) = std::sync::mpsc::channel();
    std::thread::spawn(move || {
        let (a, b) = (out.join().unwrap_or_default(), err.join().unwrap_or_default());
        let _ = tx.send((a, b));
    });
    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(timeout_secs.max(1));
    match crate::platform::wait_until(&mut child, deadline) {
        crate::platform::WaitOutcome::Exited(status) => {
            let (out, err) = finish_reading(&child, &rx, deadline);
            crate::platform::release_group(child.id());
            // A failing tool says why on stderr, usually last ("Removing: ..." on stdout is
            // progress, not the reason). Only a tool silent on stderr is quoted from stdout.
            let last = |t: &str| t.lines().rev().map(str::trim).find(|l| !l.is_empty()).map(String::from);
            let line = last(&err).or_else(|| last(&out)).unwrap_or_default().chars().take(300).collect::<String>();
            if status.success() { Probe::Yes } else { Probe::No(line) }
        }
        crate::platform::WaitOutcome::TimedOut => Probe::Unknown(format!("`{}` did not answer within {}s", shown_command(argv), timeout_secs.max(1))),
        crate::platform::WaitOutcome::Failed(e) => Probe::Unknown(e),
    }
}

/// Where developer tools live besides PATH. The app and launchd start poo with a minimal
/// PATH (/usr/bin:/bin:...), so a tool the user's shell finds must still be found here.
pub fn tool_dirs() -> Vec<PathBuf> {
    #[cfg(not(windows))]
    {
    let h = home();
    let mut v: Vec<PathBuf> = [
        ".cargo/bin", ".local/bin", ".bun/bin", ".volta/bin", ".deno/bin", "go/bin", "Library/pnpm",
        ".local/share/pnpm", ".local/share/mise/shims", ".asdf/shims", ".pyenv/shims", ".rbenv/shims",
        ".nix-profile/bin", ".orbstack/bin", ".docker/bin", ".ghcup/bin", ".juliaup/bin", ".nodenv/shims",
        ".local/share/fnm/aliases/default/bin", "Library/Application Support/fnm/aliases/default/bin",
    ]
    .iter()
    .map(|d| h.join(d))
    .collect();
    v.extend(nvm_default_bin(&h));
    v.extend(
        ["/opt/homebrew/bin", "/opt/homebrew/sbin", "/usr/local/bin", "/nix/var/nix/profiles/default/bin", "/usr/bin", "/bin", "/usr/sbin", "/sbin"]
            .iter()
            .map(PathBuf::from),
    );
    v
    }
    #[cfg(windows)]
    {
        let h = home();
        let mut v: Vec<PathBuf> = [".cargo/bin", ".local/bin", ".bun/bin", ".volta/bin", ".deno/bin", "go/bin", ".dotnet/tools"]
            .iter()
            .map(|d| h.join(d))
            .collect();
        if let Some(appdata) = std::env::var_os("APPDATA").filter(|v| !v.is_empty()) {
            v.push(PathBuf::from(appdata).join("npm"));
        }
        if let Some(local) = std::env::var_os("LOCALAPPDATA").filter(|v| !v.is_empty()) {
            let local = PathBuf::from(local);
            v.push(local.join("pnpm").join("bin"));
            v.push(local.join("Microsoft").join("WindowsApps"));
            v.push(local.join("agy").join("bin"));
        }
        v
    }
}

/// The `bin` folder of nvm's default node: the version `~/.nvm/alias/default` names when it
/// is installed as such, else the newest installed one. nvm adds it to PATH only in a shell.
#[cfg(not(windows))]
fn nvm_default_bin(home: &Path) -> Option<PathBuf> {
    let versions = home.join(".nvm/versions/node");
    let named = std::fs::read_to_string(home.join(".nvm/alias/default")).ok().map(|s| s.trim().to_string());
    let key = |n: &str| n.trim_start_matches('v').split('.').map(|x| x.parse::<u64>().unwrap_or(0)).collect::<Vec<_>>();
    let installed: Vec<String> = std::fs::read_dir(&versions)
        .ok()?
        .flatten()
        .map(|e| e.file_name().to_string_lossy().to_string())
        .filter(|n| versions.join(n).join("bin/node").is_file())
        .collect();
    // "18.20.0", "v18.20.0" or "20" (the newest 20.x); anything else (lts/*, node) or nothing
    // installed that matches: the newest version.
    let want = named.map(|n| n.trim_start_matches('v').to_string()).filter(|n| !n.is_empty() && n.chars().all(|c| c.is_ascii_digit() || c == '.'));
    let matching = |n: &&String| want.as_ref().is_none_or(|w| {
        let v = n.trim_start_matches('v');
        v == w || v.starts_with(&format!("{}.", w))
    });
    let pick = installed.iter().filter(matching).max_by_key(|n| key(n)).or_else(|| installed.iter().max_by_key(|n| key(n)))?;
    Some(versions.join(pick).join("bin"))
}

/// A command for messages: the tool's name, not the full path the scan found it at.
pub fn shown_command(argv: &[String]) -> String {
    let mut v = argv.to_vec();
    if let Some(first) = v.first_mut() {
        if let Some(n) = Path::new(first.as_str()).file_name() {
            *first = n.to_string_lossy().to_string();
        }
    }
    v.join(" ")
}

pub fn which(bin: &str) -> Option<PathBuf> {
    #[cfg(windows)]
    {
        let path = std::env::var_os("PATH").unwrap_or_default();
        let pathext = std::env::var("PATHEXT").unwrap_or_default();
        return which_windows_in(bin, &path, &pathext, &tool_dirs());
    }
    #[cfg(not(windows))]
    {
        if bin.contains('/') {
            let p = PathBuf::from(bin);
            return p.is_file().then_some(p);
        }
        let path = std::env::var_os("PATH").unwrap_or_default();
        std::env::split_paths(&path).chain(tool_dirs()).map(|d| d.join(bin)).find(|p| p.is_file())
    }
}

/// Whether `path` names a Windows batch shim (`.cmd` or `.bat`, in any case).
pub fn is_batch_shim(path: &Path) -> bool {
    matches!(
        path.extension().and_then(|e| e.to_str()).map(|e| e.to_ascii_lowercase()).as_deref(),
        Some("cmd") | Some("bat")
    )
}

fn has_extension(path: &Path, ext: &str) -> bool {
    path.extension().and_then(|e| e.to_str()).is_some_and(|e| e.eq_ignore_ascii_case(ext))
}

fn windows_runnable_ext(ext: &str) -> bool {
    matches!(ext.to_ascii_lowercase().as_str(), ".com" | ".exe" | ".bat" | ".cmd")
}

fn windows_pathext(pathext: &str) -> Vec<String> {
    let raw = if pathext.trim().is_empty() { ".COM;.EXE;.BAT;.CMD" } else { pathext };
    let mut out = Vec::new();
    for part in raw.split(';') {
        let mut ext = part.trim().trim_matches('"').to_ascii_lowercase();
        if ext.is_empty() {
            continue;
        }
        if !ext.starts_with('.') {
            ext.insert(0, '.');
        }
        if windows_runnable_ext(&ext) && !out.contains(&ext) {
            out.push(ext);
        }
    }
    out
}

fn find_file_case_insensitive(dir: &Path, name: &str) -> Option<PathBuf> {
    let direct = dir.join(name);
    if direct.is_file() {
        return Some(direct);
    }
    let entries = std::fs::read_dir(dir).ok()?;
    for entry in entries.flatten() {
        if entry.file_name().to_string_lossy().eq_ignore_ascii_case(name) {
            let p = entry.path();
            if p.is_file() {
                return Some(p);
            }
        }
    }
    None
}

fn has_path_separator(bin: &str) -> bool {
    bin.contains('/') || bin.contains('\\') || (bin.len() >= 2 && bin.as_bytes()[1] == b':')
}

/// Resolves a tool the way Windows shells do: names with a separator are checked as
/// paths (trying `PATHEXT` when no runnable extension is given); bare names are looked up
/// in `path` then `extra_dirs`, appending each runnable extension from `pathext`
/// (`.COM`, `.EXE`, `.BAT`, `.CMD`) and matching file names case-insensitively.
pub fn which_windows_in(bin: &str, path: &OsStr, pathext: &str, extra_dirs: &[PathBuf]) -> Option<PathBuf> {
    if bin.is_empty() {
        return None;
    }
    let exts = windows_pathext(pathext);
    let has_runnable_ext = ["cmd", "bat", "exe", "com"].iter().any(|e| has_extension(Path::new(bin), e));
    if has_path_separator(bin) {
        let p = Path::new(bin);
        let name = p.file_name()?.to_string_lossy().to_string();
        let dir = p.parent().filter(|d| !d.as_os_str().is_empty()).unwrap_or_else(|| Path::new("."));
        if has_extension(Path::new(&name), "ps1") {
            return None;
        }
        if has_runnable_ext {
            return find_file_case_insensitive(dir, &name);
        }
        return exts.iter().find_map(|ext| find_file_case_insensitive(dir, &format!("{}{}", name, ext)));
    }
    let names: Vec<String> = if has_runnable_ext {
        vec![bin.to_string()]
    } else {
        exts.iter().map(|e| format!("{}{}", bin, e)).collect()
    };
    let dirs = std::env::split_paths(path)
        .filter(|d| !d.as_os_str().is_empty() && d.is_absolute())
        .chain(extra_dirs.iter().filter(|d| d.is_absolute()).cloned());
    for dir in dirs {
        for name in &names {
            if let Some(p) = find_file_case_insensitive(&dir, name) {
                return Some(p);
            }
        }
    }
    None
}

fn ps1_names(bin: &str) -> Vec<String> {
    if has_extension(Path::new(bin), "ps1") {
        vec![bin.to_string()]
    } else {
        vec![format!("{}.ps1", bin)]
    }
}

/// Finds a PowerShell script that would be the only match for `bin`, without running it.
pub fn ps1_only_windows_in(bin: &str, path: &OsStr, extra_dirs: &[PathBuf]) -> Option<PathBuf> {
    if bin.is_empty() {
        return None;
    }
    if has_path_separator(bin) {
        let p = Path::new(bin);
        let name = p.file_name()?.to_string_lossy().to_string();
        let dir = p.parent().filter(|d| !d.as_os_str().is_empty()).unwrap_or_else(|| Path::new("."));
        let name = if has_extension(Path::new(&name), "ps1") { name } else { format!("{}.ps1", name) };
        return find_file_case_insensitive(dir, &name);
    }
    let names = ps1_names(bin);
    let dirs = std::env::split_paths(path)
        .filter(|d| !d.as_os_str().is_empty() && d.is_absolute())
        .chain(extra_dirs.iter().filter(|d| d.is_absolute()).cloned());
    for dir in dirs {
        for name in &names {
            if let Some(p) = find_file_case_insensitive(&dir, name) {
                return Some(p);
            }
        }
    }
    None
}

/// A clear error when `bin` resolves only to a PowerShell script, which poo never runs
/// through a shell. `None` when nothing with that name exists.
pub fn unsupported_tool_reason(bin: &str) -> Option<String> {
    let path = std::env::var_os("PATH").unwrap_or_default();
    ps1_only_windows_in(bin, &path, &tool_dirs()).map(|p| {
        format!(
            "`{}` is only available as the PowerShell script {}; poo does not run .ps1 scripts through a shell",
            bin,
            p.display()
        )
    })
}

fn crt_quote(arg: &str) -> String {
    let trailing = arg.chars().rev().take_while(|&c| c == '\\').count();
    let mut out = String::with_capacity(arg.len() + trailing + 2);
    out.push('"');
    out.push_str(arg);
    for _ in 0..trailing {
        out.push('\\');
    }
    out.push('"');
    out
}

/// Quotes one argument for a Windows command line run through `cmd.exe`. Double quotes,
/// percent signs and CR/LF/NUL cannot be passed safely through cmd's batch parsing and
/// are refused with an error; spaces, `&`, `|`, parentheses, `!` and `^` are literal
/// inside the quotes (delayed expansion is disabled by the caller).
pub fn windows_cmd_arg(arg: &str) -> Result<String, String> {
    if let Some(c) = arg.chars().find(|c| matches!(c, '"' | '%' | '\0' | '\r' | '\n')) {
        return Err(format!(
            "argument contains {:?}, which cannot be passed safely through cmd.exe: {:?}",
            c, arg
        ));
    }
    Ok(crt_quote(arg))
}

/// Quotes one argument inside a `.cmd` file. Like [`windows_cmd_arg`], but `%` is doubled
/// so the batch parser leaves it literal, and CR/LF/NUL and double quotes are refused.
pub fn windows_batch_script_arg(arg: &str) -> Result<String, String> {
    if let Some(c) = arg.chars().find(|c| matches!(c, '"' | '\0' | '\r' | '\n')) {
        return Err(format!(
            "argument contains {:?}, which cannot be passed safely through a batch script: {:?}",
            c, arg
        ));
    }
    Ok(crt_quote(&arg.replace('%', "%%")))
}

/// Builds the raw `cmd.exe` argument list (`/d /v:off /s /c ...`) that runs the batch
/// shim `script` with `args`. Returns an error when any argument cannot be quoted safely.
pub fn windows_batch_cmdline(script: &Path, args: &[String]) -> Result<String, String> {
    let mut inner = windows_cmd_arg(&script.to_string_lossy())?;
    for arg in args {
        inner.push(' ');
        inner.push_str(&windows_cmd_arg(arg)?);
    }
    Ok(format!("/d /v:off /s /c \"{}\"", inner))
}

/// Builds a command for `argv`, resolving `argv[0]` through [`which`]. On Windows a
/// `.cmd`/`.bat` target runs through `cmd.exe /d /v:off /s /c` with cmd-safe quoting;
/// PowerShell scripts and arguments that cannot be quoted safely return a clear error.
pub fn build_command(argv: &[String]) -> Result<std::process::Command, String> {
    use std::process::Command;
    let (program, args) = argv.split_first().ok_or_else(|| "empty command".to_string())?;
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        if let Some(path) = which(program) {
            if is_batch_shim(&path) {
                let line = windows_batch_cmdline(&path, args)?;
                let mut c = Command::new(cmd_exe());
                c.raw_arg(line);
                return Ok(c);
            }
            let mut c = Command::new(&path);
            c.args(args);
            return Ok(c);
        }
        if let Some(reason) = unsupported_tool_reason(program) {
            return Err(reason);
        }
        Err(format!("`{}` is not installed", program))
    }
    #[cfg(not(windows))]
    {
        let resolved = which(program).map(|p| p.to_string_lossy().into_owned()).unwrap_or_else(|| program.clone());
        let mut c = Command::new(resolved);
        c.args(args);
        Ok(c)
    }
}

#[cfg(windows)]
pub fn windows_dir() -> PathBuf {
    use std::os::windows::ffi::OsStringExt;
    use windows_sys::Win32::System::SystemInformation::GetWindowsDirectoryW;
    let mut buf = vec![0u16; 520];
    let n = unsafe { GetWindowsDirectoryW(buf.as_mut_ptr(), buf.len() as u32) } as usize;
    if n > 0 && n < buf.len() {
        buf.truncate(n);
        return PathBuf::from(OsString::from_wide(&buf));
    }
    std::env::var_os("SystemRoot")
        .or_else(|| std::env::var_os("WINDIR"))
        .filter(|v| !v.is_empty())
        .map(PathBuf::from)
        .unwrap_or_else(|| PathBuf::from(r"C:\Windows"))
}

/// The Windows system directory (`System32`), from the OS rather than the environment.
#[cfg(windows)]
pub fn system32_dir() -> PathBuf {
    use std::os::windows::ffi::OsStringExt;
    use windows_sys::Win32::System::SystemInformation::GetSystemDirectoryW;
    let mut buf = vec![0u16; 520];
    let n = unsafe { GetSystemDirectoryW(buf.as_mut_ptr(), buf.len() as u32) } as usize;
    if n > 0 && n < buf.len() {
        buf.truncate(n);
        return PathBuf::from(OsString::from_wide(&buf));
    }
    windows_dir().join("System32")
}

#[cfg(windows)]
pub fn system_exe(name: &str) -> PathBuf {
    system32_dir().join(name)
}

#[cfg(windows)]
pub fn windows_exe(name: &str) -> PathBuf {
    windows_dir().join(name)
}

#[cfg(windows)]
pub fn cmd_exe() -> PathBuf {
    system_exe("cmd.exe")
}

/// The Windows PowerShell executable, preferring the OS install path over PATH.
#[cfg(windows)]
pub fn powershell_exe() -> PathBuf {
    let system = system_exe("WindowsPowerShell").join("v1.0").join("powershell.exe");
    if system.is_file() {
        return system;
    }
    which("powershell").unwrap_or_else(|| PathBuf::from("powershell.exe"))
}

/// Whether `path` currently has more than one hard link.
#[cfg(unix)]
pub fn hard_linked(path: &Path) -> bool {
    use std::os::unix::fs::MetadataExt;
    std::fs::metadata(path).ok().is_some_and(|md| md.nlink() > 1)
}

#[cfg(windows)]
pub fn hard_linked(path: &Path) -> bool {
    use std::os::windows::ffi::OsStrExt;
    use windows_sys::Win32::Foundation::{CloseHandle, INVALID_HANDLE_VALUE};
    use windows_sys::Win32::Storage::FileSystem::{
        CreateFileW, GetFileInformationByHandle, BY_HANDLE_FILE_INFORMATION, FILE_READ_ATTRIBUTES,
        FILE_SHARE_DELETE, FILE_SHARE_READ, FILE_SHARE_WRITE, OPEN_EXISTING,
    };
    let w: Vec<u16> = path.as_os_str().encode_wide().chain(std::iter::once(0)).collect();
    let h = unsafe {
        CreateFileW(
            w.as_ptr(),
            FILE_READ_ATTRIBUTES,
            FILE_SHARE_READ | FILE_SHARE_WRITE | FILE_SHARE_DELETE,
            std::ptr::null(),
            OPEN_EXISTING,
            0,
            std::ptr::null_mut(),
        )
    };
    if h == INVALID_HANDLE_VALUE || h.is_null() {
        return false;
    }
    let mut info = BY_HANDLE_FILE_INFORMATION::default();
    let ok = unsafe { GetFileInformationByHandle(h, &mut info) } != 0;
    unsafe { CloseHandle(h) };
    ok && info.nNumberOfLinks > 1
}

/// PATH for a tool poo runs: the tool's own folder first (a `#!/usr/bin/env node` script
/// finds the node installed beside it), then poo's PATH, then the usual tool folders.
pub fn tool_path(program: &str) -> std::ffi::OsString {
    let mut dirs: Vec<PathBuf> = vec![];
    if let Some(dir) = Path::new(program).parent().filter(|d| d.is_absolute()) {
        dirs.push(dir.to_path_buf());
    }
    // A tool linked from elsewhere into a node install (<prefix>/lib/node_modules/...) runs
    // with that install's node, as it does in the shell that installed it.
    // Only a full path: a bare name would resolve against the folder poo was started in,
    // where anyone could place a link.
    if let Some(real) = Some(Path::new(program)).filter(|p| p.is_absolute()).and_then(|p| std::fs::canonicalize(p).ok()) {
        let real = real.to_string_lossy().to_string();
        if let Some((prefix, _)) = real.split_once("/lib/node_modules/") {
            dirs.push(PathBuf::from(prefix).join("bin"));
        }
    }
    dirs.extend(std::env::split_paths(&std::env::var_os("PATH").unwrap_or_default()));
    dirs.extend(tool_dirs());
    let mut seen = std::collections::HashSet::new();
    dirs.retain(|d| !d.as_os_str().is_empty() && seen.insert(d.clone()));
    std::env::join_paths(dirs).unwrap_or_default()
}

/// A command for a tool found the way `which` finds it, run with `tool_path`: the app and
/// launchd start poo with only the system folders on PATH, so a bare name would not start a
/// tool that lives in ~/.local/bin or Homebrew. None when the tool is not installed.
pub fn tool_command(bin: &str) -> Option<std::process::Command> {
    let program = which(bin)?;
    let mut cmd = std::process::Command::new(&program);
    cmd.env("PATH", tool_path(&program.to_string_lossy()));
    Some(cmd)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_sizes() {
        assert_eq!(parse_bytes("20G"), Some(20_000_000_000));
        assert_eq!(parse_bytes("1.5gb"), Some(1_500_000_000));
        assert_eq!(parse_bytes("500 MB"), Some(500_000_000));
        assert_eq!(parse_bytes("12"), Some(12));
        assert_eq!(parse_bytes("x"), None);
    }

    #[test]
    fn formats_sizes() {
        assert_eq!(bytes(999), "999 B");
        assert_eq!(bytes(1_500_000), "1.50 MB");
        assert_eq!(bytes(25_300_000_000), "25.3 GB");
    }

    /// A grandchild that keeps stdout open must not hang the caller past its timeout,
    /// and what the command printed before exiting is kept.
    #[cfg(unix)]
    #[test]
    fn capture_does_not_wait_for_a_grandchild_holding_stdout() {
        let t0 = std::time::Instant::now();
        let out = run_capture(&["/bin/sh", "-c", "echo hi; sleep 30 &"], 1);
        assert!(t0.elapsed() < std::time::Duration::from_secs(5), "took {:?}", t0.elapsed());
        assert_eq!(out.as_deref(), Some("hi\n"));
        let t0 = std::time::Instant::now();
        let p = run_probe(&["/bin/sh".into(), "-c".into(), "echo yes; sleep 30 &".into()], None, 1);
        assert!(t0.elapsed() < std::time::Duration::from_secs(5), "took {:?}", t0.elapsed());
        assert_eq!(p, Probe::Yes);
    }

    /// A timeout kills the whole group, not only the direct child.
    #[cfg(unix)]
    #[test]
    fn quick_commands_return_without_waiting_for_a_poll() {
        // A 20 ms poll made 50 runs of `true` take at least a second.
        let t = std::time::Instant::now();
        for _ in 0..50 {
            assert_eq!(run_probe(&["/usr/bin/true".into()], None, 5), Probe::Yes);
            assert!(run_capture(&["/bin/echo", "x"], 5).is_some());
        }
        assert!(t.elapsed() < std::time::Duration::from_millis(900), "{:?}", t.elapsed());
        assert_eq!(run_probe(&["/usr/bin/false".into()], None, 5), Probe::No(String::new()));
    }

    /// Tools run the same from the app or launchd as from a shell: a `#!/usr/bin/env node`
    /// script finds the interpreter installed beside it, in the home folder (Sentry POO-10,
    /// POO-6: `env: node: No such file`, pnpm picking a store on the read-only /).
    #[cfg(unix)]
    #[test]
    fn tools_run_with_their_folder_on_path_and_home_as_cwd() {
        use std::os::unix::fs::PermissionsExt;
        let dir = std::env::temp_dir().join(format!("poo-util-env-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let write = |name: &str, body: &str| {
            let p = dir.join(name);
            std::fs::write(&p, body).unwrap();
            std::fs::set_permissions(&p, std::fs::Permissions::from_mode(0o755)).unwrap();
            p
        };
        write("poofakenode", "#!/bin/sh\nexec /bin/sh \"$@\"\n");
        let tool = write("poofaketool", "#!/usr/bin/env poofakenode\n[ \"$(pwd -P)\" = \"$(cd \"$HOME\" && pwd -P)\" ]\n");
        assert_eq!(run_probe(&[tool.to_string_lossy().to_string()], None, 5), Probe::Yes);
        // A failure is quoted from what the tool said on stderr, not its stdout progress.
        let fails = write("poofakefail", "#!/bin/sh\necho 'Removing: a.tar.gz'\necho 'Error: Permission denied' >&2\nexit 1\n");
        assert_eq!(run_probe(&[fails.to_string_lossy().to_string()], None, 5), Probe::No("Error: Permission denied".into()));
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[cfg(unix)]
    #[test]
    fn timeout_kills_grandchildren() {
        let dir = std::env::temp_dir().join(format!("poo-util-pg-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let pidf = dir.join("pid");
        let script = format!("sleep 60 & echo $! > '{}'; wait", pidf.display());
        let t0 = std::time::Instant::now();
        assert_eq!(run_capture(&["/bin/sh", "-c", &script], 1), None);
        assert!(t0.elapsed() < std::time::Duration::from_secs(5));
        let pid: i32 = std::fs::read_to_string(&pidf).unwrap().trim().parse().unwrap();
        let gone = (0..50).any(|_| {
            let alive = unsafe { libc::kill(pid, 0) } == 0;
            if alive {
                std::thread::sleep(std::time::Duration::from_millis(20));
            }
            !alive
        });
        assert!(gone, "grandchild {pid} still running");
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn iso() {
        assert_eq!(iso8601(0), "1970-01-01T00:00:00Z");
        assert_eq!(iso8601(1_700_000_000), "2023-11-14T22:13:20Z");
    }

    fn env<'a>(pairs: &'a [(&'a str, &'a str)]) -> impl Fn(&str) -> Option<OsString> + 'a {
        move |k| pairs.iter().find(|(n, _)| *n == k).map(|(_, v)| OsString::from(*v))
    }

    #[test]
    fn expand_leaves_plain_paths_alone() {
        let none = env(&[]);
        assert_eq!(expand_with("some/plain/path", &none), PathBuf::from("some/plain/path"));
    }

    #[cfg(unix)]
    #[test]
    fn expand_resolves_unix_tokens() {
        let get = env(&[("HOME", "/home/me"), ("TMPDIR", "/var/tmp/")]);
        assert_eq!(expand_with("~", &get), PathBuf::from("/home/me"));
        assert_eq!(expand_with("~/dev", &get), PathBuf::from("/home/me/dev"));
        assert_eq!(expand_with("$HOME/dev", &get), PathBuf::from("/home/me/dev"));
        assert_eq!(expand_with("$TMPDIR/x", &get), PathBuf::from("/var/tmp/x"));
        assert_eq!(
            expand_with("$DARWIN_USER_CACHE_DIR/x", &get),
            PathBuf::from("/nonexistent-darwin-user-cache-dir")
        );
        let no_home = env(&[]);
        assert_eq!(expand_with("~", &no_home), PathBuf::from("/"));
    }

    #[cfg(windows)]
    #[test]
    fn expand_resolves_windows_tokens_case_insensitively() {
        let get = env(&[
            ("USERPROFILE", r"C:\Users\me"),
            ("LOCALAPPDATA", r"C:\Users\me\AppData\Local"),
            ("APPDATA", r"C:\Users\me\AppData\Roaming"),
            ("TEMP", r"C:\Users\me\AppData\Local\Temp"),
            ("PROGRAMDATA", r"C:\ProgramData"),
            ("PROGRAMFILES", r"C:\Program Files"),
            ("PROGRAMFILES(X86)", r"C:\Program Files (x86)"),
            ("SYSTEMROOT", r"C:\Windows"),
        ]);
        assert_eq!(expand_with("~", &get), PathBuf::from(r"C:\Users\me"));
        assert_eq!(expand_with(r"~\dev", &get), PathBuf::from(r"C:\Users\me\dev"));
        assert_eq!(expand_with(r"$HOME\dev", &get), PathBuf::from(r"C:\Users\me\dev"));
        assert_eq!(expand_with(r"$TEMP\x", &get), PathBuf::from(r"C:\Users\me\AppData\Local\Temp\x"));
        assert_eq!(expand_with(r"%localappdata%\poo", &get), PathBuf::from(r"C:\Users\me\AppData\Local\poo"));
        assert_eq!(expand_with(r"%APPDATA%\poo", &get), PathBuf::from(r"C:\Users\me\AppData\Roaming\poo"));
        assert_eq!(expand_with(r"%TEMP%\x", &get), PathBuf::from(r"C:\Users\me\AppData\Local\Temp\x"));
        assert_eq!(expand_with(r"%USERPROFILE%\x", &get), PathBuf::from(r"C:\Users\me\x"));
        assert_eq!(expand_with(r"%PROGRAMDATA%\x", &get), PathBuf::from(r"C:\ProgramData\x"));
        assert_eq!(expand_with(r"%PROGRAMFILES%\x", &get), PathBuf::from(r"C:\Program Files\x"));
        assert_eq!(expand_with(r"%programfiles(x86)%\x", &get), PathBuf::from(r"C:\Program Files (x86)\x"));
        assert_eq!(expand_with(r"%systemroot%\x", &get), PathBuf::from(r"C:\Windows\x"));
    }

    #[cfg(windows)]
    #[test]
    fn unresolved_windows_tokens_never_match() {
        let none = env(&[]);
        for p in [r"%LOCALAPPDATA%\poo", r"%APPDATA%\poo", r"$TEMP\x", r"$HOME\x", r"%NOT_A_VAR%\x"] {
            let out = expand_with(p, &none);
            let text = out.to_string_lossy();
            assert!(!text.contains('%'), "{p} -> {out:?}");
            assert!(!text.starts_with("$"), "{p} -> {out:?}");
            assert!(!out.exists(), "{p} -> {out:?}");
        }
    }

    #[cfg(windows)]
    #[test]
    fn capture_and_probe_run_windows_commands() {
        let out = run_capture(&["cmd", "/C", "echo hi"], 5);
        assert_eq!(out.as_deref().map(str::trim), Some("hi"));
        assert_eq!(run_probe(&["cmd".into(), "/C".into(), "exit 0".into()], None, 5), Probe::Yes);
        assert!(matches!(
            run_probe(&["cmd".into(), "/C".into(), "exit 3".into()], None, 5),
            Probe::No(_)
        ));
    }

    #[test]
    fn windows_which_honours_pathext_and_case() {
        let root = std::env::temp_dir().join(format!("poo-which-win-{}", std::process::id()));
        let a = root.join("a");
        let b = root.join("b");
        let _ = std::fs::remove_dir_all(&root);
        std::fs::create_dir_all(&a).unwrap();
        std::fs::create_dir_all(&b).unwrap();
        std::fs::write(a.join("Tool.CMD"), "@echo off\r\n").unwrap();
        std::fs::write(a.join("pick.COM"), "").unwrap();
        std::fs::write(a.join("pick.EXE"), "").unwrap();
        std::fs::write(b.join("only-here.EXE"), "").unwrap();
        std::fs::write(b.join("script-only.ps1"), "").unwrap();
        let path = std::env::join_paths([&a, &b]).unwrap();
        let found = which_windows_in("tool", &path, ".COM;.EXE;.BAT;.CMD", &[]).expect("tool.cmd");
        assert!(found.is_file(), "{found:?}");
        assert!(found.parent() == Some(a.as_path()), "{found:?}");
        assert!(found.file_name().unwrap().to_string_lossy().eq_ignore_ascii_case("tool.cmd"), "{found:?}");
        let found = which_windows_in("only-here", &path, ".COM;.EXE;.BAT;.CMD", &[]).expect("only-here.exe");
        assert!(found.parent() == Some(b.as_path()), "{found:?}");
        let pick = which_windows_in("pick", &path, ".COM;.EXE", &[]).expect("pick.com");
        assert!(pick.file_name().unwrap().to_string_lossy().eq_ignore_ascii_case("pick.com"), "{pick:?}");
        let pick = which_windows_in("pick", &path, ".EXE;.COM", &[]).expect("pick.exe");
        assert!(pick.file_name().unwrap().to_string_lossy().eq_ignore_ascii_case("pick.exe"), "{pick:?}");
        // A .ps1 is never treated as runnable, and is reported separately.
        assert_eq!(which_windows_in("script-only", &path, ".COM;.EXE;.BAT;.CMD", &[]), None);
        let ps1 = ps1_only_windows_in("script-only", &path, &[]).expect("ps1");
        assert!(ps1.ends_with("script-only.ps1"));
        // Explicit paths try PATHEXT and keep runnable extensions.
        for found in [
            which_windows_in(&a.join("tool").to_string_lossy(), &path, ".CMD", &[]).expect("tool path"),
            which_windows_in(&a.join("tool.cmd").to_string_lossy(), &path, ".EXE", &[]).expect("tool.cmd path"),
        ] {
            assert!(found.is_file() && found.parent() == Some(a.as_path()), "{found:?}");
            assert!(found.file_name().unwrap().to_string_lossy().eq_ignore_ascii_case("tool.cmd"), "{found:?}");
        }
        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn windows_cmd_quoting_is_safe() {
        assert_eq!(windows_cmd_arg("hello world").unwrap(), "\"hello world\"");
        assert_eq!(windows_cmd_arg("a&b | (c) !d! ^e").unwrap(), "\"a&b | (c) !d! ^e\"");
        assert_eq!(windows_cmd_arg(r"C:\dir\").unwrap(), "\"C:\\dir\\\\\"");
        for bad in ["say \"hi\"", "100%", "%PATH%", "a\nb", "a\rb"] {
            assert!(windows_cmd_arg(bad).is_err(), "{bad:?} should be refused");
        }
        assert_eq!(windows_batch_script_arg("100% PATH").unwrap(), "\"100%% PATH\"");
        assert!(windows_batch_script_arg("a \"b\"").is_err());
        assert!(windows_batch_script_arg("a\nb").is_err());
        let cmdline = windows_batch_cmdline(
            Path::new(r"C:\Program Files\Agent\agent.cmd"),
            &["two words".into(), "a&b".into()],
        )
        .unwrap();
        assert_eq!(cmdline, r#"/d /v:off /s /c ""C:\Program Files\Agent\agent.cmd" "two words" "a&b"""#);
        assert!(windows_batch_cmdline(Path::new(r"C:\agent.cmd"), &["100%".into()]).is_err());
        assert!(is_batch_shim(Path::new(r"C:\x\CLAUDE.CMD")));
        assert!(is_batch_shim(Path::new(r"C:\x\run.bat")));
        assert!(!is_batch_shim(Path::new(r"C:\x\claude.exe")));
    }

    #[cfg(windows)]
    #[test]
    fn windows_batch_shim_runs_through_which_and_path() {
        static PATH_LOCK: std::sync::Mutex<()> = std::sync::Mutex::new(());
        let _guard = PATH_LOCK.lock().unwrap();
        let dir = std::env::temp_dir().join(format!("poo-cmd-shim-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let shim = dir.join("poo-test-shim.cmd");
        std::fs::write(&shim, "@echo off\r\necho shim-got=%~1\r\n").unwrap();
        let ps1 = dir.join("poo-test-ps1only.ps1");
        std::fs::write(&ps1, "Write-Output nope\r\n").unwrap();
        let old = std::env::var_os("PATH").unwrap_or_default();
        let mut dirs: Vec<PathBuf> = vec![dir.clone()];
        dirs.extend(std::env::split_paths(&old));
        let joined = std::env::join_paths(dirs).unwrap();
        std::env::set_var("PATH", &joined);

        let found = which("poo-test-shim").expect("shim on PATH");
        assert_eq!(found, shim);
        assert_eq!(run_capture(&["poo-test-shim", "hello world"], 5).as_deref().map(str::trim), Some("shim-got=hello world"));
        assert_eq!(
            run_probe(&["poo-test-shim".into(), "two words".into()], None, 5),
            Probe::Yes
        );
        let argv = vec!["poo-test-shim".to_string(), "x".to_string()];
        let mut cmd = build_command(&argv).expect("batch command");
        let out = cmd.output().expect("run shim");
        assert!(String::from_utf8_lossy(&out.stdout).contains("shim-got=x"));
        assert!(windows_cmd_arg("100%").is_err());
        // A PowerShell-only tool is refused with a clear message, never run through a shell.
        assert_eq!(which("poo-test-ps1only"), None);
        match run_probe(&["poo-test-ps1only".into()], None, 5) {
            Probe::Unknown(msg) => assert!(msg.contains("PowerShell") && msg.contains(".ps1"), "{msg}"),
            other => panic!("expected unsupported error, got {other:?}"),
        }
        assert!(run_capture(&["poo-test-ps1only"], 5).is_none());
        match run_probe(&["poo-test-shim".into(), "100%".into()], None, 5) {
            Probe::Unknown(msg) => assert!(msg.contains("cmd.exe") && msg.contains('%'), "{msg}"),
            other => panic!("expected a quoting error, got {other:?}"),
        }
        assert!(run_capture(&["poo-test-shim", "100%"], 5).is_none());

        std::env::set_var("PATH", old);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn windows_verbatim_prefix_is_hidden_in_display_paths() {
        assert_eq!(strip_verbatim_prefix(r"\\?\C:\Users\me\Projects"), r"C:\Users\me\Projects");
        assert_eq!(strip_verbatim_prefix(r"\\?\UNC\server\share\dev"), r"\\server\share\dev");
        assert_eq!(strip_verbatim_prefix(r"C:\Users\me\Projects"), r"C:\Users\me\Projects");
    }
}
