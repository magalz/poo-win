//! Routine cleanups. One launchd agent wakes poo every 15 minutes; poo runs whichever
//! `[[schedule]]` entries are due. Scheduled runs rescan first and only ever clean in
//! standard mode: no forced or dangerous items without a person.

use crate::catalog::Catalog;
use crate::clean::{self, CleanOptions};
use crate::config::{state_dir, Config, Schedule};
use crate::model::{RiskLevel, Tier};
use crate::ops::Ctx;
use crate::plan::Filter;
use crate::scan::ScanOptions;
use crate::util::{bytes, now, parse_bytes};
use anyhow::{anyhow, bail, Context, Result};
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
use std::io::{Seek, Write};
#[cfg(any(unix, test))]
use std::path::Path;
use std::path::PathBuf;

pub const LABEL: &str = "com.morajabi.poo.scheduler";

/// How often launchd wakes the scheduler (the agent's `StartInterval`).
pub const TICK_SECS: i64 = 900;

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct RunRecord {
    pub at: i64,
    pub status: String,
    pub freed_bytes: u64,
    pub cleaned: usize,
    pub skipped: usize,
    pub failed: usize,
    pub free_after: u64,
    #[serde(default)]
    pub message: String,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct ScheduleState {
    #[serde(default)]
    pub last_run: BTreeMap<String, RunRecord>,
    #[serde(default)]
    pub last_tick: i64,
    /// When the scheduler first saw each enabled schedule that has not run yet, so a schedule
    /// with `at` runs at the first HH:MM after it was added, even if that tick came late.
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub first_seen: BTreeMap<String, i64>,
}

fn state_path() -> PathBuf {
    state_dir().join("schedules.json")
}

pub fn load_state() -> ScheduleState {
    std::fs::read(state_path()).ok().and_then(|d| serde_json::from_slice(&d).ok()).unwrap_or_default()
}

fn save_state(s: &ScheduleState) {
    let p = state_path();
    let _ = std::fs::create_dir_all(p.parent().unwrap());
    let tmp = p.with_extension(format!("json.tmp-{}", std::process::id()));
    if std::fs::write(&tmp, serde_json::to_vec_pretty(s).unwrap_or_default()).is_ok() {
        let _ = std::fs::rename(&tmp, &p);
    }
}

pub fn parse_every(s: &str) -> Result<i64> {
    let s = s.trim();
    let (num, unit) = s.split_at(s.find(|c: char| c.is_ascii_alphabetic()).ok_or_else(|| anyhow!("`{}`: use 30m, 6h, 1d or 7d", s))?);
    let n: i64 = num.trim().parse().map_err(|_| anyhow!("`{}`: use 30m, 6h, 1d or 7d", s))?;
    let secs = match unit {
        "m" | "min" => n * 60,
        "h" => n * 3600,
        "d" => n * 86400,
        "w" => n * 7 * 86400,
        _ => bail!("`{}`: use 30m, 6h, 1d or 7d", s),
    };
    if secs < 15 * 60 {
        bail!("schedules run at most every 15 minutes");
    }
    Ok(secs)
}

/// "50G" or "15%" of the disk, in bytes.
pub fn parse_amount(s: &str, disk_total: u64) -> Result<u64> {
    let t = s.trim();
    if let Some(p) = t.strip_suffix('%') {
        let pct: f64 = p.trim().parse().map_err(|_| anyhow!("bad percentage `{}`", s))?;
        return Ok((disk_total as f64 * pct / 100.0) as u64);
    }
    parse_bytes(t).ok_or_else(|| anyhow!("bad size `{}`", s))
}

fn parse_at(s: &str) -> Result<(i64, i64)> {
    let (h, m) = s.split_once(':').ok_or_else(|| anyhow!("`{}`: use HH:MM", s))?;
    let h: i64 = h.parse().map_err(|_| anyhow!("`{}`: use HH:MM", s))?;
    let m: i64 = m.parse().map_err(|_| anyhow!("`{}`: use HH:MM", s))?;
    if !(0..24).contains(&h) || !(0..60).contains(&m) {
        bail!("`{}`: use HH:MM", s);
    }
    Ok((h, m))
}

/// Unix time of HH:MM local time, `days` after the local day of `t`.
#[cfg(unix)]
fn local_at(t: i64, days: i64, h: i64, m: i64) -> i64 {
    let t = t as libc::time_t;
    let mut tm: libc::tm = unsafe { std::mem::zeroed() };
    unsafe { libc::localtime_r(&t, &mut tm) };
    tm.tm_mday += days as i32;
    tm.tm_hour = h as i32;
    tm.tm_min = m as i32;
    tm.tm_sec = 0;
    // Let mktime work out daylight saving for the new day.
    tm.tm_isdst = -1;
    unsafe { libc::mktime(&mut tm) as i64 }
}

/// Unix time of HH:MM local time, `days` after the local day of `t`.
#[cfg(windows)]
fn local_at(t: i64, days: i64, h: i64, m: i64) -> i64 {
    extern "C" {
        #[link_name = "_localtime64_s"]
        fn localtime64_s(dest: *mut libc::tm, src: *const i64) -> i32;
        #[link_name = "_mktime64"]
        fn mktime64(tm: *mut libc::tm) -> i64;
    }
    let mut tm: libc::tm = unsafe { std::mem::zeroed() };
    if unsafe { localtime64_s(&mut tm, &t) } != 0 {
        return t;
    }
    tm.tm_mday += days as i32;
    tm.tm_hour = h as i32;
    tm.tm_min = m as i32;
    tm.tm_sec = 0;
    tm.tm_isdst = -1;
    unsafe { mktime64(&mut tm) }
}

/// The first HH:MM at or after `t`.
fn slot_from(t: i64, h: i64, m: i64) -> i64 {
    let s = local_at(t, 0, h, m);
    if s >= t {
        s
    } else {
        local_at(t, 1, h, m)
    }
}

/// The last HH:MM at or before `t`.
fn slot_before(t: i64, h: i64, m: i64) -> i64 {
    let s = local_at(t, 0, h, m);
    if s <= t {
        s
    } else {
        local_at(t, -1, h, m)
    }
}

pub fn validate(s: &Schedule, cat: &Catalog) -> Result<()> {
    if s.id.is_empty() || !s.id.chars().all(|c| c.is_ascii_alphanumeric() || c == '-' || c == '_') {
        bail!("schedule ids use letters, digits, - and _");
    }
    if cat.plan(&s.plan).is_none() {
        bail!("unknown plan `{}`; plans: {}", s.plan, cat.plans.iter().map(|p| p.id.as_str()).collect::<Vec<_>>().join(", "));
    }
    parse_every(&s.every)?;
    if let Some(a) = &s.at {
        parse_at(a)?;
    }
    for v in [&s.when_free_below, &s.target_free, &s.max_bytes].into_iter().flatten() {
        parse_amount(v, 1_000_000_000_000)?;
    }
    Ok(())
}

/// When a schedule is due (unix time); a tick at or after it runs the schedule. `last` is its
/// last recorded run and `since` when the scheduler first saw it (for one that never ran).
///
/// A schedule with `at` is due at the first HH:MM after its last run's slot plus `every`.
/// The scheduler only wakes every 15 minutes and not at all while the Mac sleeps, so the
/// slot stays due until a tick catches it: 03:30 runs at the 03:33 tick, or on wake.
pub fn due_at(s: &Schedule, last: Option<i64>, since: i64, now: i64) -> i64 {
    let every = parse_every(&s.every).unwrap_or(86400);
    let Some((h, m)) = s.at.as_deref().and_then(|a| parse_at(a).ok()) else {
        return last.map_or(now, |l| l + every);
    };
    let from = match last {
        // Counted from the slot the last run served, so a late run (the Mac slept through
        // 03:30 and ran at 09:00) does not push the next night out. The hour of slack keeps
        // a daylight saving change from skipping a day.
        Some(l) => slot_before(l, h, m) + every - 3600,
        None => since,
    };
    slot_from(from, h, m)
}

/// When a schedule runs next, for display: when it is due, but never before the
/// scheduler's next wake. Overdue schedules run at that wake.
pub fn next_run(s: &Schedule, state: &ScheduleState) -> i64 {
    let t = now();
    let last = state.last_run.get(&s.id).map(|r| r.at);
    let since = state.first_seen.get(&s.id).copied().unwrap_or(t);
    let next_tick = if state.last_tick > 0 { state.last_tick + TICK_SECS } else { t };
    due_at(s, last, since, t).max(next_tick).max(t)
}

/// Whether a run's record replaces the stored one. Busy runs keep the last real run so the
/// schedule tries again on the next tick; a not-needed check does not count as a run, but
/// it does replace an old error, which would otherwise show as the schedule's state forever.
pub fn records(prev: Option<&RunRecord>, rec: &RunRecord) -> bool {
    match rec.status.as_str() {
        "busy" => false,
        "not-needed" => prev.is_none_or(|p| p.status == "error"),
        _ => true,
    }
}

pub fn presets() -> Vec<(&'static str, &'static str, Schedule)> {
    let mk = |id: &str, plan: &str, every: &str, at: Option<&str>, below: Option<&str>, target: Option<&str>| Schedule {
        id: id.into(),
        plan: plan.into(),
        every: every.into(),
        at: at.map(String::from),
        when_free_below: below.map(String::from),
        target_free: target.map(String::from),
        max_bytes: None,
        buckets: vec![],
        exclude_buckets: vec![],
        tags: vec![],
        exclude_tags: vec![],
        enabled: true,
        notify: true,
    };
    vec![
        ("nightly", "Every night at 03:30, clean everything nothing is using (plan `stale`).", mk("nightly", "stale", "1d", Some("03:30"), None, None)),
        ("quick", "Every 6 hours, clean junk only: logs, temp, crash reports.", mk("quick", "quick", "6h", None, None, None)),
        ("guard", "Low-disk guard: every 15 minutes, if free space drops below 5 GB, clean what is not in use until 20 GB are free; only if that cannot get it back above 5 GB, also items in use, least regret first. Never removes items marked check first or kept.", mk("guard", "emergency", "15m", None, Some("5G"), Some("20G"))),
        ("weekly", "Every Sunday-ish, a weekly `stale` run for machines that sleep at night.", mk("weekly", "stale", "7d", Some("12:00"), None, None)),
    ]
}

#[cfg(unix)]
fn plist_path() -> PathBuf {
    crate::util::home().join("Library/LaunchAgents").join(format!("{}.plist", LABEL))
}

#[cfg(unix)]
fn uid() -> u32 {
    unsafe { libc::getuid() }
}

#[cfg(unix)]
pub fn agent_installed() -> bool {
    plist_path().exists()
}

#[cfg(windows)]
pub fn agent_installed() -> bool {
    false
}

#[cfg(unix)]
pub fn agent_loaded() -> bool {
    crate::util::run_capture(&["launchctl", "print", &format!("gui/{}/{}", uid(), LABEL)], 5).is_some()
}

#[cfg(windows)]
pub fn agent_loaded() -> bool {
    false
}

#[cfg(unix)]
const HOME_VARS: [&str; 5] = ["POO_HOME", "POO_CONFIG_DIR", "POO_STATE_DIR", "XDG_CONFIG_HOME", "XDG_STATE_HOME"];

/// The variables that pick which config and state a poo run uses.
#[cfg(unix)]
fn home_vars() -> Vec<(&'static str, String)> {
    HOME_VARS.iter().filter_map(|v| std::env::var(v).ok().map(|x| (*v, x))).collect()
}

/// The same variables as written into an installed agent's plist.
#[cfg(unix)]
fn plist_home_vars(text: &str) -> Vec<(&'static str, String)> {
    HOME_VARS
        .iter()
        .filter_map(|v| {
            let key = format!("<key>{}</key><string>", v);
            let rest = &text[text.find(&key)? + key.len()..];
            let val = &rest[..rest.find("</string>")?];
            Some((*v, val.replace("&lt;", "<").replace("&gt;", ">").replace("&amp;", "&")))
        })
        .collect()
}

/// What to do with the user's scheduler agent: there is one per user, and a run with another
/// config (a test sandbox under POO_HOME, say) must not replace or remove the agent the real
/// config installed, nor install one that would clean the real disk on a throwaway config.
#[cfg(any(unix, test))]
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum AgentPlan {
    Install,
    Uninstall,
    None,
    Refuse(&'static str),
}

#[cfg(any(unix, test))]
const OTHER_PROFILE: &str = "the scheduler agent belongs to another poo config; not touched";
#[cfg(any(unix, test))]
const TEMP_PROFILE: &str = "config lives in a temporary folder; launchd agent not touched";

#[cfg(any(unix, test))]
fn is_throwaway(ours: &[(&'static str, String)], tmp: &Path) -> bool {
    ours.iter().any(|(_, v)| {
        let p = Path::new(v);
        p.starts_with(tmp) || p.starts_with("/tmp") || p.starts_with("/private/tmp") || p.starts_with("/private/var/folders")
    })
}

#[cfg(any(unix, test))]
fn plan_agent(
    ours: &[(&'static str, String)],
    installed_env: Option<&[(&'static str, String)]>,
    agent_installed: bool,
    any_enabled: bool,
    tmp: &Path,
) -> AgentPlan {
    if installed_env.is_some_and(|installed| installed != ours) {
        return AgentPlan::Refuse(OTHER_PROFILE);
    }
    if is_throwaway(ours, tmp) {
        return AgentPlan::Refuse(TEMP_PROFILE);
    }
    if any_enabled {
        AgentPlan::Install
    } else if agent_installed {
        AgentPlan::Uninstall
    } else {
        AgentPlan::None
    }
}

/// Whether the plist exists, and the config profile it was written for.
#[cfg(unix)]
fn agent_state() -> (bool, Option<Vec<(&'static str, String)>>) {
    let installed = plist_path().exists();
    let env = std::fs::read_to_string(plist_path()).ok().map(|text| plist_home_vars(&text));
    (installed, env)
}

/// Installs (or refreshes) the launchd agent that runs `poo schedule tick`.
#[cfg(unix)]
pub fn install_agent() -> Result<PathBuf> {
    if crate::clean::read_only() {
        bail!("POO_READ_ONLY set: the launchd agent was not installed");
    }
    let (installed, env) = agent_state();
    if let AgentPlan::Refuse(why) = plan_agent(&home_vars(), env.as_deref(), installed, true, &std::env::temp_dir()) {
        bail!("{}", why);
    }
    let bin = std::fs::canonicalize(std::env::current_exe()?)?;
    let log = state_dir().join("scheduler.log");
    std::fs::create_dir_all(state_dir())?;
    let path = std::env::var("PATH").unwrap_or_default();
    let path = format!("{}:/opt/homebrew/bin:/usr/local/bin:/usr/bin:/bin:/usr/sbin:/sbin", path);
    let esc = |s: &str| s.replace('&', "&amp;").replace('<', "&lt;").replace('>', "&gt;");
    let mut env = format!("<key>PATH</key><string>{}</string><key>HOME</key><string>{}</string>", esc(&path), esc(&crate::util::home().to_string_lossy()));
    for (var, v) in home_vars() {
        env.push_str(&format!("<key>{}</key><string>{}</string>", var, esc(&v)));
    }
    let plist = format!(
        r#"<?xml version="1.0" encoding="UTF-8"?>
<!DOCTYPE plist PUBLIC "-//Apple//DTD PLIST 1.0//EN" "http://www.apple.com/DTDs/PropertyList-1.0.dtd">
<plist version="1.0">
<dict>
  <key>Label</key><string>{label}</string>
  <key>ProgramArguments</key><array><string>{bin}</string><string>schedule</string><string>tick</string></array>
  <key>StartInterval</key><integer>900</integer>
  <key>RunAtLoad</key><true/>
  <key>ProcessType</key><string>Background</string>
  <key>LowPriorityIO</key><true/>
  <key>Nice</key><integer>10</integer>
  <key>EnvironmentVariables</key><dict>{env}</dict>
  <key>StandardOutPath</key><string>{log}</string>
  <key>StandardErrorPath</key><string>{log}</string>
</dict>
</plist>
"#,
        label = LABEL,
        bin = esc(&bin.to_string_lossy()),
        env = env,
        log = esc(&log.to_string_lossy()),
    );
    let p = plist_path();
    std::fs::create_dir_all(p.parent().unwrap())?;
    std::fs::write(&p, plist)?;
    let domain = format!("gui/{}", uid());
    let _ = std::process::Command::new("launchctl").args(["bootout", &format!("{}/{}", domain, LABEL)]).output();
    let out = std::process::Command::new("launchctl").args(["bootstrap", &domain, &p.to_string_lossy()]).output()?;
    if !out.status.success() {
        bail!("launchctl bootstrap failed: {}", String::from_utf8_lossy(&out.stderr).trim());
    }
    Ok(p)
}

#[cfg(windows)]
pub fn install_agent() -> Result<PathBuf> {
    bail!("the scheduler is not available on Windows yet")
}

#[cfg(unix)]
pub fn uninstall_agent() -> Result<()> {
    if crate::clean::read_only() {
        bail!("POO_READ_ONLY set: the launchd agent was not touched");
    }
    let (installed, env) = agent_state();
    if let AgentPlan::Refuse(why) = plan_agent(&home_vars(), env.as_deref(), installed, false, &std::env::temp_dir()) {
        bail!("{}", why);
    }
    let _ = std::process::Command::new("launchctl").args(["bootout", &format!("gui/{}/{}", uid(), LABEL)]).output();
    let p = plist_path();
    if p.exists() {
        std::fs::remove_file(p)?;
    }
    Ok(())
}

#[cfg(windows)]
pub fn uninstall_agent() -> Result<()> {
    bail!("the scheduler is not available on Windows yet")
}

/// Keeps the launchd agent in step with config: installed while any schedule is enabled.
#[cfg(unix)]
pub fn sync_agent(cfg: &Config) -> Result<Option<String>> {
    if crate::clean::read_only() {
        return Ok(Some("POO_READ_ONLY set; launchd agent not touched (schedules saved to config only)".into()));
    }
    if std::env::var_os("POO_NO_LAUNCHD").is_some() {
        return Ok(Some("POO_NO_LAUNCHD set; launchd agent not touched".into()));
    }
    let any = cfg.schedule.iter().any(|s| s.enabled);
    let (installed, env) = agent_state();
    match plan_agent(&home_vars(), env.as_deref(), installed, any, &std::env::temp_dir()) {
        AgentPlan::Refuse(why) => Ok(Some(why.into())),
        AgentPlan::Install => {
            let p = install_agent()?;
            Ok(Some(format!("scheduler agent active ({})", crate::util::tilde(&p))))
        }
        AgentPlan::Uninstall => {
            uninstall_agent()?;
            Ok(Some("no enabled schedules; scheduler agent removed".into()))
        }
        AgentPlan::None => Ok(None),
    }
}

#[cfg(windows)]
pub fn sync_agent(_cfg: &Config) -> Result<Option<String>> {
    Ok(Some("the scheduler is not available on Windows yet; schedules are saved to the config only".into()))
}

#[cfg(unix)]
pub fn notify(title: &str, body: &str) {
    let script = format!(
        "display notification \"{}\" with title \"{}\"",
        body.replace('\\', "").replace('"', "'"),
        title.replace('"', "'")
    );
    let _ = std::process::Command::new("osascript").args(["-e", &script]).output();
}

#[cfg(windows)]
pub fn notify(_title: &str, _body: &str) {}

fn log_line(line: &str) {
    let p = state_dir().join("scheduler.log");
    if let Ok(mut f) = std::fs::OpenOptions::new().create(true).append(true).open(p) {
        let _ = writeln!(f, "{} {}", crate::util::iso8601(now()), line);
    }
}

/// One exclusive runner at a time (scheduler, app and CLI cleans). The holder writes who it
/// is into the lock file, so a clean that has to wait can say what it is waiting for.
pub struct RunLock(#[allow(dead_code)] std::fs::File);

/// Who holds the run lock, as its holder wrote it.
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct Holder {
    pub pid: u32,
    pub actor: String,
    pub since: i64,
}

impl Holder {
    /// "a scheduled clean (guard)", "a clean from an agent"...
    pub fn describe(&self) -> String {
        let (kind, rest) = self.actor.split_once(':').unwrap_or((self.actor.as_str(), ""));
        let what = match kind {
            "schedule" => format!("the scheduled clean `{}`", rest),
            "hook" => format!("the {} agent hook", rest),
            "mcp" => "a clean an agent started".to_string(),
            "tui" => "a clean in poo's terminal UI".to_string(),
            "app" => "a clean in the Poo app".to_string(),
            _ => "another poo clean".to_string(),
        };
        let secs = (now() - self.since).max(0);
        if self.since > 0 && secs >= 5 {
            format!("{} (running for {})", what, crate::util::ago_secs(secs))
        } else {
            what
        }
    }
}

fn run_lock_path() -> PathBuf {
    state_dir().join("run.lock")
}

/// Writes the holder note into an already locked file, so a waiting clean can say who runs.
fn write_holder(f: &mut std::fs::File, actor: &str) {
    let h = Holder { pid: std::process::id(), actor: actor.to_string(), since: now() };
    if f.set_len(0).is_ok() && f.rewind().is_ok() {
        let _ = f.write_all(serde_json::to_string(&h).unwrap_or_default().as_bytes());
    }
}

/// Opens run.lock exclusively: while a clean holds it a second open fails, and the system
/// releases it when that process exits.
#[cfg(windows)]
fn open_run_lock() -> std::io::Result<std::fs::File> {
    use std::os::windows::fs::OpenOptionsExt;
    const FILE_SHARE_READ: u32 = 1;
    std::fs::OpenOptions::new().create(true).truncate(false).read(true).write(true).share_mode(FILE_SHARE_READ).open(run_lock_path())
}

impl RunLock {
    /// Takes the lock if nobody holds it.
    #[cfg(unix)]
    pub fn try_acquire(actor: &str) -> Option<RunLock> {
        use std::os::unix::io::AsRawFd;
        let _ = std::fs::create_dir_all(state_dir());
        let mut f = std::fs::OpenOptions::new().create(true).truncate(false).read(true).write(true).open(run_lock_path()).ok()?;
        if unsafe { libc::flock(f.as_raw_fd(), libc::LOCK_EX | libc::LOCK_NB) } != 0 {
            return None;
        }
        write_holder(&mut f, actor);
        Some(RunLock(f))
    }

    /// Takes the lock if nobody holds it.
    #[cfg(windows)]
    pub fn try_acquire(actor: &str) -> Option<RunLock> {
        let _ = std::fs::create_dir_all(state_dir());
        let mut f = open_run_lock().ok()?;
        write_holder(&mut f, actor);
        Some(RunLock(f))
    }

    /// Waits up to `timeout` for the lock, calling `waiting` with the holder about once a
    /// second. Gives up early when `stop` says so (cancel pressed while waiting).
    pub fn acquire_wait(actor: &str, timeout: std::time::Duration, waiting: &dyn Fn(&Holder), stop: &dyn Fn() -> bool) -> Result<RunLock, Busy> {
        let start = std::time::Instant::now();
        let mut last_note: Option<std::time::Instant> = None;
        loop {
            if let Some(l) = Self::try_acquire(actor) {
                return Ok(l);
            }
            let h = holder().unwrap_or_default();
            if stop() {
                return Err(Busy { holder: h, waited: start.elapsed().as_secs(), cancelled: true });
            }
            if start.elapsed() >= timeout {
                return Err(Busy { holder: h, waited: start.elapsed().as_secs(), cancelled: false });
            }
            if last_note.is_none_or(|t| t.elapsed() >= std::time::Duration::from_secs(1)) {
                waiting(&h);
                last_note = Some(std::time::Instant::now());
            }
            std::thread::sleep(std::time::Duration::from_millis(200));
        }
    }
}

/// The holder note is cleared while the lock is still held, so the next reader of run.lock
/// can tell a clean is running without touching the lock itself.
impl Drop for RunLock {
    fn drop(&mut self) {
        let _ = self.0.set_len(0);
    }
}

/// Whether a clean holds the run lock now, read without taking it (taking it, even for an
/// instant, could make a scheduled clean find it busy and skip). A note left by a process
/// that has exited does not count.
#[cfg(unix)]
pub fn clean_running() -> bool {
    holder().is_some_and(|h| h.pid != 0 && h.pid != std::process::id() && unsafe { libc::kill(h.pid as libc::pid_t, 0) } == 0)
}

/// Whether a clean holds the run lock now, read without taking it.
#[cfg(windows)]
pub fn clean_running() -> bool {
    let held = std::fs::OpenOptions::new().write(true).open(run_lock_path()).is_err();
    held && holder().is_some_and(|h| h.pid != 0 && h.pid != std::process::id())
}

/// The current holder of the run lock, if any. Only meaningful while the lock is held.
pub fn holder() -> Option<Holder> {
    let text = std::fs::read_to_string(run_lock_path()).ok()?;
    serde_json::from_str(text.trim()).ok()
}

/// Why a clean could not take the run lock.
#[derive(Debug, Clone)]
pub struct Busy {
    pub holder: Holder,
    pub waited: u64,
    pub cancelled: bool,
}

impl Busy {
    pub fn message(&self) -> String {
        if self.cancelled {
            format!("cancelled while waiting for {} to finish", self.holder.describe())
        } else if self.waited > 0 {
            format!("waited {} for {} to finish; it is still running", crate::util::ago_secs(self.waited as i64), self.holder.describe())
        } else {
            format!("{} is in progress", self.holder.describe())
        }
    }
}

/// The message for a run that found the lock taken and did not wait.
pub fn busy_message() -> String {
    Busy { holder: holder().unwrap_or_default(), waited: 0, cancelled: false }.message()
}

/// Runs one schedule now. `dry_run` previews without deleting.
pub fn run(ctx: &Ctx, s: &Schedule, dry_run: bool) -> Result<RunRecord> {
    let dry_run = dry_run || crate::clean::read_only();
    let disk = crate::fsutil::disk_info(&crate::util::home());
    if let Some(b) = &s.when_free_below {
        let threshold = parse_amount(b, disk.total)?;
        if disk.free >= threshold {
            return Ok(RunRecord {
                at: now(),
                status: "not-needed".into(),
                free_after: disk.free,
                message: format!("{} free, above {}", bytes(disk.free), b),
                ..Default::default()
            });
        }
    }
    // Not needed is decided without the lock; a busy lock is retried on the next tick.
    let Some(_lock) = RunLock::try_acquire(&format!("schedule:{}", s.id)) else {
        return Ok(RunRecord { at: now(), status: "busy".into(), free_after: disk.free, message: busy_message(), ..Default::default() });
    };
    // Always rescan (from the journal when possible): never act on an old picture of the disk.
    let report = crate::scan::scan_auto_saved(&ctx.cfg, &ctx.cat, &ScanOptions::default())?;
    let target = match &s.target_free {
        Some(t) => Some(parse_amount(t, disk.total)?.saturating_sub(report.disk.free)),
        None => None,
    };
    let filter = Filter {
        buckets: s.buckets.clone(),
        exclude_buckets: s.exclude_buckets.clone(),
        tags: s.tags.clone(),
        exclude_tags: s.exclude_tags.clone(),
        ..Default::default()
    };
    // Schedules and the guard clean no further than `safety.auto_max_tier`, whatever the plan
    // says: what nothing is using goes first, and items in use stay.
    let mut cap = ctx.cfg.safety.auto_tier();
    let adm = |t: Tier| crate::plan::Admission { mode: RiskLevel::Standard, max_tier: Some(t), ..Default::default() };
    let mut plan = crate::ops::make_plan(ctx, &report, &s.plan, target, &filter, adm(cap))?;
    // Unless that is not enough: a guard still below its trigger after cleaning everything up
    // to the cap is a disk about to fill, and builds failing for lack of space cost more than
    // rebuilding caches. Then the plan goes on, least regret first, as far as it allows.
    let mut escalated = false;
    if let (Some(below), true) = (&s.when_free_below, cap.rank() < Tier::Warm.rank()) {
        let threshold = parse_amount(below, disk.total)?;
        if report.disk.free + plan.bytes < threshold {
            let wider = crate::ops::make_plan(ctx, &report, &s.plan, target, &filter, adm(Tier::Warm))?;
            if wider.bytes > plan.bytes {
                plan = wider;
                cap = Tier::Warm;
                escalated = true;
            }
        }
    }
    if let Some(m) = &s.max_bytes {
        let cap = parse_amount(m, disk.total)?;
        let mut sum = 0;
        plan.items.retain(|i| {
            if sum + i.total_bytes > cap {
                return false;
            }
            sum += i.total_bytes;
            true
        });
    }
    let mut opts = CleanOptions::from_config(&ctx.cfg, RiskLevel::Standard, dry_run, &format!("schedule:{}", s.id));
    opts.max_tier = Some(cap);
    let res = clean::clean(&plan.items, &ctx.cat, &opts);
    let mut report = report;
    if !dry_run {
        crate::ops::forget_cleaned(ctx, &mut report, &res);
    }
    let rec = RunRecord {
        at: now(),
        status: if dry_run { "dry-run".into() } else { "ran".into() },
        freed_bytes: res.freed_bytes,
        cleaned: res.cleaned,
        skipped: res.skipped,
        failed: res.failed,
        free_after: res.disk_free_after,
        message: res.read_only.clone().or_else(|| res.snapshot_note.clone()).unwrap_or_else(|| {
            if escalated {
                format!("still below {} after cleaning what nothing uses, so it also cleaned items in use", s.when_free_below.as_deref().unwrap_or_default())
            } else {
                String::new()
            }
        }),
    };
    Ok(rec)
}

/// Called by launchd: runs whatever is due.
pub fn tick() -> Result<Vec<(String, RunRecord)>> {
    let ctx = Ctx::load().context("loading config")?;
    let mut state = load_state();
    let t = now();
    state.last_tick = t;
    // Only enabled schedules that have not run yet keep a first-seen time.
    let waiting: Vec<&str> = ctx.cfg.schedule.iter().filter(|s| s.enabled && !state.last_run.contains_key(&s.id)).map(|s| s.id.as_str()).collect();
    state.first_seen.retain(|id, _| waiting.contains(&id.as_str()));
    let mut done = vec![];
    for s in ctx.cfg.schedule.iter().filter(|s| s.enabled) {
        let prev = state.last_run.get(&s.id).cloned();
        let last = prev.as_ref().map(|r| r.at);
        let since = if last.is_none() { *state.first_seen.entry(s.id.clone()).or_insert(t) } else { t };
        if t < due_at(s, last, since, t) {
            continue;
        }
        match run(&ctx, s, false) {
            Ok(rec) if rec.status == "busy" => {
                log_line(&format!("{}: {}; trying again next tick", s.id, rec.message));
                done.push((s.id.clone(), rec));
            }
            Ok(rec) => {
                log_line(&format!("{}: {} freed {} ({} cleaned, {} skipped, {} failed)", s.id, rec.status, bytes(rec.freed_bytes), rec.cleaned, rec.skipped, rec.failed));
                if s.notify && ctx.cfg.app.notify_cleans && rec.status == "ran" && rec.freed_bytes > 0 {
                    notify("poo", &format!("{} freed {}. {} free now.", s.id, bytes(rec.freed_bytes), bytes(rec.free_after)));
                }
                if records(prev.as_ref(), &rec) {
                    state.last_run.insert(s.id.clone(), rec.clone());
                    state.first_seen.remove(&s.id);
                }
                done.push((s.id.clone(), rec));
            }
            Err(e) => {
                log_line(&format!("{}: failed: {:#}", s.id, e));
                crate::telemetry::schedule_failed(&s.id, &format!("{:#}", e));
                state.last_run.insert(s.id.clone(), RunRecord { at: now(), status: "error".into(), message: format!("{:#}", e), ..Default::default() });
                state.first_seen.remove(&s.id);
            }
        }
    }
    save_state(&state);
    Ok(done)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sched(every: &str, at: Option<&str>) -> Schedule {
        Schedule {
            id: "t".into(),
            plan: "quick".into(),
            every: every.into(),
            at: at.map(String::from),
            when_free_below: None,
            target_free: None,
            max_bytes: None,
            buckets: vec![],
            exclude_buckets: vec![],
            tags: vec![],
            exclude_tags: vec![],
            enabled: true,
            notify: true,
        }
    }

    #[test]
    fn every_parses_units_and_refuses_fast_ones() {
        assert_eq!(parse_every("30m").unwrap(), 1800);
        assert_eq!(parse_every(" 6h ").unwrap(), 6 * 3600);
        assert_eq!(parse_every("1d").unwrap(), 86400);
        assert_eq!(parse_every("2w").unwrap(), 14 * 86400);
        assert!(parse_every("14m").is_err());
        assert!(parse_every("6").is_err());
        assert!(parse_every("6s").is_err());
    }

    #[test]
    fn at_is_a_wall_clock_time() {
        assert_eq!(parse_at("03:30").unwrap(), (3, 30));
        assert_eq!(parse_at("0:00").unwrap(), (0, 0));
        assert!(parse_at("24:00").is_err());
        assert!(parse_at("3:60").is_err());
        assert!(parse_at("0330").is_err());
    }

    #[test]
    fn a_schedule_without_at_is_due_every_interval() {
        let s = sched("6h", None);
        assert_eq!(due_at(&s, Some(1_000), 0, 5_000), 1_000 + 6 * 3600);
        assert_eq!(due_at(&s, None, 0, 5_000), 5_000);
    }

    #[test]
    fn a_slot_keeps_its_wall_clock_across_days() {
        let t = 1_780_000_000;
        let slot = local_at(t, 0, 3, 30);
        assert_eq!(local_at(slot, 0, 3, 30), slot);
        assert!(slot_from(t, 3, 30) >= t);
        assert!(slot_before(t, 3, 30) <= t);
        assert!(local_at(t, 1, 3, 30) > slot);
        assert!(local_at(t, -1, 3, 30) < slot);
    }

    #[test]
    fn an_at_schedule_is_due_at_its_next_slot() {
        let s = sched("1d", Some("03:30"));
        let from = 1_780_000_000;
        assert_eq!(due_at(&s, None, from, from), slot_from(from, 3, 30));
        let last = local_at(from, 0, 3, 30);
        let next = due_at(&s, Some(last), from, last);
        assert!(next > last);
        assert!(next >= last + 22 * 3600, "next slot {} s after the run", next - last);
    }

    #[test]
    fn a_busy_or_not_needed_run_leaves_the_last_run_in_place() {
        let ran = RunRecord { status: "ran".into(), ..Default::default() };
        let failed = RunRecord { status: "error".into(), ..Default::default() };
        let busy = RunRecord { status: "busy".into(), ..Default::default() };
        let not_needed = RunRecord { status: "not-needed".into(), ..Default::default() };
        assert!(!records(Some(&ran), &busy));
        assert!(!records(None, &busy));
        assert!(records(Some(&ran), &failed));
        assert!(!records(Some(&ran), &not_needed));
        assert!(records(Some(&failed), &not_needed));
        assert!(records(None, &not_needed));
    }

    fn env_of(pairs: &[(&'static str, &str)]) -> Vec<(&'static str, String)> {
        pairs.iter().map(|(k, v)| (*k, (*v).to_string())).collect()
    }

    #[test]
    fn a_temporary_profile_never_touches_the_agent() {
        let under_tmp = env_of(&[("POO_HOME", "/tmp/poo-test")]);
        let under_sandbox = env_of(&[("POO_HOME", "/sandbox/poo")]);
        assert_eq!(plan_agent(&under_tmp, None, false, true, Path::new("/tmp")), AgentPlan::Refuse(TEMP_PROFILE));
        assert_eq!(plan_agent(&under_tmp, None, false, false, Path::new("/tmp")), AgentPlan::Refuse(TEMP_PROFILE));
        assert_eq!(plan_agent(&under_sandbox, None, false, true, Path::new("/sandbox")), AgentPlan::Refuse(TEMP_PROFILE));
    }

    #[test]
    fn another_profiles_agent_is_refused_for_install_and_removal() {
        let ours = env_of(&[("POO_HOME", "/home/me/.config/poo")]);
        let theirs = env_of(&[("POO_HOME", "/home/me/.poo-dev")]);
        assert_eq!(plan_agent(&ours, Some(theirs.as_slice()), true, true, Path::new("/tmp")), AgentPlan::Refuse(OTHER_PROFILE));
        assert_eq!(plan_agent(&ours, Some(theirs.as_slice()), true, false, Path::new("/tmp")), AgentPlan::Refuse(OTHER_PROFILE));
    }

    #[test]
    fn the_matching_profile_installs() {
        let ours = env_of(&[("POO_HOME", "/home/me/.config/poo"), ("XDG_STATE_HOME", "/home/me/.local/state")]);
        assert_eq!(plan_agent(&ours, None, false, true, Path::new("/tmp")), AgentPlan::Install);
        assert_eq!(plan_agent(&ours, Some(ours.as_slice()), true, true, Path::new("/tmp")), AgentPlan::Install);
    }

    #[test]
    fn the_matching_profile_uninstalls() {
        let ours = env_of(&[("POO_HOME", "/home/me/.config/poo")]);
        assert_eq!(plan_agent(&ours, Some(ours.as_slice()), true, false, Path::new("/tmp")), AgentPlan::Uninstall);
    }

    #[test]
    fn nothing_installed_and_no_schedules_does_nothing() {
        let ours = env_of(&[("POO_HOME", "/home/me/.config/poo")]);
        assert_eq!(plan_agent(&ours, None, false, false, Path::new("/tmp")), AgentPlan::None);
    }

    #[cfg(windows)]
    #[test]
    fn the_scheduler_is_not_installed_on_windows() {
        assert!(!agent_installed());
        assert!(!agent_loaded());
        assert!(install_agent().unwrap_err().to_string().contains("not available on Windows"));
        assert!(uninstall_agent().unwrap_err().to_string().contains("not available on Windows"));
        assert!(sync_agent(&Config::default()).unwrap().unwrap().contains("not available on Windows"));
    }
}
