//! Low-disk guard while the app runs in the tray. Every 60 seconds it reads free space on the
//! user profile volume, and when the enabled `guard` schedule's threshold is crossed it runs
//! `poo schedule run guard --json` (at most every 15 minutes, never while a clean/scan runs),
//! refreshes the cached report and posts a Windows notification. It mirrors `LowDiskGuard.swift`.

use crate::cli::{config_show_args, schedule_ls_args, schedule_run_args, PooOutput};
use crate::commands::{
    self, AppState, BusyFlag, GuardSnapshot, EVENT_REPORT_CHANGED,
};
use crate::paths::{home_dir_from, report_path_from};
use serde_json::Value;
use std::sync::Arc;
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};
use tauri::{AppHandle, Emitter, Manager, State};
use tauri_plugin_notification::NotificationExt;

pub const EVENT_GUARD_STATUS: &str = "poo://guard-status";
pub const GUARD_TICK: Duration = Duration::from_secs(60);
pub const GUARD_MIN_INTERVAL: Duration = Duration::from_secs(15 * 60);
const LIST_TIMEOUT: Duration = Duration::from_secs(60);
const RUN_TIMEOUT: Duration = Duration::from_secs(30 * 60);
const REARM_SLACK_BYTES: u64 = 2_000_000_000;
pub const LOW_SPACE_TITLE: &str = "Space is getting low";

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct GuardSchedule {
    pub enabled: bool,
    pub when_free_below: Option<String>,
    pub notify: bool,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AppSettings {
    pub notify_cleans: bool,
    pub menubar_notify: bool,
    pub warn_below: String,
}

impl Default for AppSettings {
    fn default() -> Self {
        Self { notify_cleans: true, menubar_notify: false, warn_below: "10%".to_string() }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct GuardRunSummary {
    pub status: String,
    pub freed_bytes: u64,
    pub free_after: u64,
    pub message: String,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct LowNotifyDecision {
    pub notify: bool,
    pub armed_low: bool,
}

pub fn parse_guard_schedule(ls: &Value) -> Option<GuardSchedule> {
    let list = ls.get("schedules")?.as_array()?;
    for entry in list {
        let s = entry.get("schedule")?;
        if s.get("id").and_then(Value::as_str) != Some("guard") {
            continue;
        }
        return Some(GuardSchedule {
            enabled: s.get("enabled").and_then(Value::as_bool).unwrap_or(true),
            when_free_below: s
                .get("when_free_below")
                .and_then(Value::as_str)
                .map(str::to_string),
            notify: s.get("notify").and_then(Value::as_bool).unwrap_or(true),
        });
    }
    None
}

pub fn parse_settings(config: &Value) -> AppSettings {
    let app = config.get("app");
    let menubar = config.get("menubar");
    AppSettings {
        notify_cleans: app
            .and_then(|a| a.get("notify_cleans"))
            .and_then(Value::as_bool)
            .unwrap_or(true),
        menubar_notify: menubar
            .and_then(|m| m.get("notify"))
            .and_then(Value::as_bool)
            .unwrap_or(false),
        warn_below: menubar
            .and_then(|m| m.get("warn_below"))
            .and_then(Value::as_str)
            .unwrap_or("10%")
            .to_string(),
    }
}

/// Parses "20G", "500M", "1.5T", "10%" of `total` or a bare byte count into bytes.
pub fn parse_threshold(raw: &str, total: u64) -> Option<u64> {
    let mut t = raw.trim().to_uppercase();
    if t.is_empty() {
        return None;
    }
    if let Some(p) = t.strip_suffix('%') {
        let pct: f64 = p.trim().parse().ok()?;
        if !pct.is_finite() || pct < 0.0 {
            return None;
        }
        return Some((total as f64 * pct / 100.0) as u64);
    }
    if t.ends_with('B') {
        t.pop();
    }
    if t.ends_with('I') {
        t.pop();
    }
    let units: [(char, f64); 4] = [('K', 1e3), ('M', 1e6), ('G', 1e9), ('T', 1e12)];
    let mut mult = 1.0;
    if let Some(last) = t.chars().last() {
        if let Some((_, m)) = units.iter().find(|(c, _)| *c == last) {
            mult = *m;
            t.pop();
        }
    }
    let n: f64 = t.trim().parse().ok()?;
    if !n.is_finite() || n < 0.0 {
        return None;
    }
    Some((n * mult) as u64)
}

/// The guard may run again once the minimum interval since its last run has passed.
pub fn guard_due(now: Instant, last_run: Option<Instant>, min_interval: Duration) -> bool {
    last_run.is_none_or(|last| now.saturating_duration_since(last) >= min_interval)
}

/// Whether the guard should run the CLI now: enabled schedule with a threshold, free space
/// below it, nothing busy, and the 15-minute interval elapsed.
pub fn should_run_guard(
    guard: &GuardSchedule,
    free: u64,
    total: u64,
    busy: bool,
    due: bool,
) -> bool {
    if !guard.enabled || busy || !due {
        return false;
    }
    let Some(below) = guard.when_free_below.as_deref() else {
        return false;
    };
    let Some(threshold) = parse_threshold(below, total) else {
        return false;
    };
    free < threshold
}

/// One calm low-space notification per crossing below the threshold; re-arms once free space
/// recovers above the threshold plus a 2 GB margin.
pub fn low_space_crossing(free: u64, total: u64, threshold_raw: &str, was_low: bool) -> LowNotifyDecision {
    let Some(threshold) = parse_threshold(threshold_raw, total) else {
        return LowNotifyDecision { notify: false, armed_low: was_low };
    };
    if free < threshold {
        LowNotifyDecision { notify: !was_low, armed_low: true }
    } else if free > threshold.saturating_add(REARM_SLACK_BYTES) {
        LowNotifyDecision { notify: false, armed_low: false }
    } else {
        LowNotifyDecision { notify: false, armed_low: was_low }
    }
}

pub fn format_bytes(n: u64) -> String {
    if n < 1000 {
        return format!("{n} B");
    }
    let units = ["B", "KB", "MB", "GB", "TB", "PB"];
    let mut unit = ((n as f64).log10() / 3.0).floor() as usize;
    unit = unit.min(units.len() - 1);
    let mut value = n as f64 / 1000f64.powi(unit as i32);
    let mut rounded = (value * 100.0).round() / 100.0;
    if rounded >= 1000.0 && unit < units.len() - 1 {
        unit += 1;
        value = n as f64 / 1000f64.powi(unit as i32);
        rounded = (value * 100.0).round() / 100.0;
    }
    format!("{rounded} {}", units[unit])
}

pub fn freed_title(freed: u64) -> String {
    format!("Freed {}", format_bytes(freed))
}

pub fn freed_body(free: u64, message: &str) -> String {
    let mut body = format!("{} free now.", format_bytes(free));
    if message.contains("items in use") {
        body.push_str(
            " Space was still low, so it also cleaned builds you use. They come back when you rebuild.",
        );
    }
    body
}

pub fn low_space_body(free: u64, safe_bytes: u64) -> String {
    if safe_bytes > 0 {
        format!(
            "{} free. {} of builds and caches nothing is using can go safely.",
            format_bytes(free),
            format_bytes(safe_bytes)
        )
    } else {
        format!("{} free. Nothing Poo tracks is safe to clean right now.", format_bytes(free))
    }
}

pub fn parse_run_summary(parsed: &Value) -> Option<GuardRunSummary> {
    if !parsed.is_object() {
        return None;
    }
    Some(GuardRunSummary {
        status: parsed.get("status").and_then(Value::as_str).unwrap_or("").to_string(),
        freed_bytes: parsed.get("freed_bytes").and_then(Value::as_u64).unwrap_or(0),
        free_after: parsed.get("free_after").and_then(Value::as_u64).unwrap_or(0),
        message: parsed.get("message").and_then(Value::as_str).unwrap_or("").to_string(),
    })
}

pub fn safe_bytes_from_report(report: &Value) -> u64 {
    report
        .get("plans")
        .and_then(Value::as_array)
        .and_then(|plans| {
            plans.iter().find(|p| p.get("id").and_then(Value::as_str) == Some("stale"))
        })
        .and_then(|p| p.get("bytes").and_then(Value::as_u64))
        .unwrap_or(0)
}

#[cfg(windows)]
pub fn free_space(path: &std::path::Path) -> Option<(u64, u64)> {
    use std::os::windows::ffi::OsStrExt;
    use windows_sys::Win32::Storage::FileSystem::GetDiskFreeSpaceExW;
    let wide: Vec<u16> = path.as_os_str().encode_wide().chain(std::iter::once(0)).collect();
    let mut free_to_caller: u64 = 0;
    let mut total: u64 = 0;
    let mut total_free: u64 = 0;
    let ok = unsafe {
        GetDiskFreeSpaceExW(wide.as_ptr(), &mut free_to_caller, &mut total, &mut total_free)
    };
    if ok != 0 {
        Some((free_to_caller, total))
    } else {
        None
    }
}

#[cfg(not(windows))]
pub fn free_space(_path: &std::path::Path) -> Option<(u64, u64)> {
    None
}

struct Tracker {
    last_run: Option<Instant>,
    low_notified: bool,
}

fn now_unix() -> i64 {
    SystemTime::now().duration_since(UNIX_EPOCH).map(|d| d.as_secs() as i64).unwrap_or(0)
}

fn cli_json(
    app: &AppHandle,
    inner: &Arc<commands::Inner>,
    args: Vec<String>,
    timeout: Duration,
) -> Option<Value> {
    let out: PooOutput =
        tauri::async_runtime::block_on(commands::run_cli_inner(app.clone(), inner.clone(), args, timeout))
            .ok()?;
    out.parsed
}

fn fetch_settings(app: &AppHandle, inner: &Arc<commands::Inner>) -> AppSettings {
    match cli_json(app, inner, config_show_args(), LIST_TIMEOUT) {
        Some(v) => parse_settings(&v),
        None => AppSettings::default(),
    }
}

fn fetch_guard(app: &AppHandle, inner: &Arc<commands::Inner>) -> Option<GuardSchedule> {
    cli_json(app, inner, schedule_ls_args(), LIST_TIMEOUT).and_then(|v| parse_guard_schedule(&v))
}

fn cached_safe_bytes() -> u64 {
    let path = report_path_from(&|k| std::env::var_os(k));
    std::fs::read_to_string(path)
        .ok()
        .and_then(|text| serde_json::from_str::<Value>(&text).ok())
        .map(|report| safe_bytes_from_report(&report))
        .unwrap_or(0)
}

fn notify(app: &AppHandle, title: &str, body: &str) {
    if let Err(e) = app.notification().builder().title(title).body(body).show() {
        if let Some(tray) = app.tray_by_id("poo-tray") {
            let _ = tray.set_tooltip(Some(format!("Poo: {title} - {body}")));
        }
        let _ = app.emit(EVENT_GUARD_STATUS, ());
        eprintln!("poo: notification could not be shown: {e}");
    }
}

fn set_tray_tooltip(app: &AppHandle, low_disk: bool) {
    let snapshot = app.state::<AppState>().shared().guard_snapshot();
    if snapshot.total_bytes == 0 {
        return;
    }
    let text = if low_disk {
        format!("Poo - {} free (low on space)", format_bytes(snapshot.free_bytes))
    } else {
        format!("Poo - {} free", format_bytes(snapshot.free_bytes))
    };
    if let Some(tray) = app.tray_by_id("poo-tray") {
        let _ = tray.set_tooltip(Some(text));
    }
}

fn tick(app: &AppHandle, tracker: &mut Tracker) {
    let inner = app.state::<AppState>().shared();
    let home = home_dir_from(&|k| std::env::var_os(k));
    let Some((free, total)) = free_space(&home) else {
        return;
    };
    let now = Instant::now();
    let settings = fetch_settings(app, &inner);
    let guard = fetch_guard(app, &inner);
    let busy = inner.is_busy();

    let guard_threshold = guard
        .as_ref()
        .filter(|g| g.enabled)
        .and_then(|g| g.when_free_below.as_deref());
    let low_disk = guard_threshold
        .and_then(|below| parse_threshold(below, total))
        .is_some_and(|threshold| free < threshold);

    if settings.menubar_notify {
        let decision = low_space_crossing(free, total, &settings.warn_below, tracker.low_notified);
        tracker.low_notified = decision.armed_low;
        if decision.notify {
            notify(app, LOW_SPACE_TITLE, &low_space_body(free, cached_safe_bytes()));
        }
    }

    let due = guard_due(now, tracker.last_run, GUARD_MIN_INTERVAL);
    let run = guard
        .as_ref()
        .is_some_and(|g| should_run_guard(g, free, total, busy, due));
    let mut snapshot = inner.guard_snapshot();
    snapshot.free_bytes = free;
    snapshot.total_bytes = total;
    snapshot.low_disk = low_disk;

    if run {
        let Some(guard_schedule) = guard.as_ref() else {
            return;
        };
        tracker.last_run = Some(now);
        snapshot.last_run_at = Some(now_unix());
        inner.set_guard_snapshot(snapshot.clone());
        let args = match schedule_run_args("guard", false) {
            Ok(args) => args,
            Err(_) => return,
        };
        let flag = inner.guard_running_flag();
        let _busy = BusyFlag::acquire(&flag);
        match tauri::async_runtime::block_on(commands::run_guarded_cli_inner(
            app.clone(),
            inner.clone(),
            args,
            RUN_TIMEOUT,
            None,
        )) {
            Ok(out) => {
                let summary = out.parsed.as_ref().and_then(parse_run_summary);
                snapshot = inner.guard_snapshot();
                snapshot.free_bytes = free_space(&home).map(|(f, _)| f).unwrap_or(free);
                snapshot.total_bytes = total;
                if let Some(s) = &summary {
                    snapshot.last_status = Some(s.status.clone());
                    snapshot.last_freed_bytes = Some(s.freed_bytes);
                }
                inner.set_guard_snapshot(snapshot);
                let _ = app.emit(EVENT_REPORT_CHANGED, ());
                let _ = app.emit(EVENT_GUARD_STATUS, ());
                if let Some(s) = summary {
                    let notify_ok = s.status == "ran"
                        && s.freed_bytes > 0
                        && settings.notify_cleans
                        && guard_schedule.notify;
                    if notify_ok {
                        let after = free_space(&home).map(|(f, _)| f).unwrap_or(s.free_after);
                        notify(app, &freed_title(s.freed_bytes), &freed_body(after, &s.message));
                    }
                }
            }
            Err(e) => {
                snapshot = inner.guard_snapshot();
                snapshot.last_status = Some("error".to_string());
                inner.set_guard_snapshot(snapshot);
                let _ = e;
            }
        }
    } else {
        inner.set_guard_snapshot(snapshot);
    }
    set_tray_tooltip(app, low_disk);
}

/// Starts the background guard loop unless `POO_NO_GUARD` is set. The thread runs for the
/// lifetime of the tray app.
pub fn spawn(app: AppHandle) {
    if std::env::var_os("POO_NO_GUARD").is_some_and(|v| !v.is_empty()) {
        return;
    }
    let _ = std::thread::Builder::new().name("poo-low-disk-guard".into()).spawn(move || {
        let mut tracker = Tracker { last_run: None, low_notified: false };
        loop {
            tick(&app, &mut tracker);
            std::thread::sleep(GUARD_TICK);
        }
    });
}

#[tauri::command]
pub fn poo_guard_status(state: State<'_, AppState>) -> GuardSnapshot {
    state.shared().guard_snapshot()
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn parses_size_and_percent_thresholds() {
        assert_eq!(parse_threshold("20G", 1_000_000_000_000), Some(20_000_000_000));
        assert_eq!(parse_threshold("500M", 0), Some(500_000_000));
        assert_eq!(parse_threshold("1.5T", 0), Some(1_500_000_000_000));
        assert_eq!(parse_threshold("10%", 512_000_000_000), Some(51_200_000_000));
        assert_eq!(parse_threshold("10GB", 0), Some(10_000_000_000));
        assert_eq!(parse_threshold("10GiB", 0), Some(10_000_000_000));
        assert_eq!(parse_threshold("1024", 0), Some(1024));
        for bad in ["", "  ", "abc", "-5G", "10%%", "G"] {
            assert_eq!(parse_threshold(bad, 1000), None, "{bad:?}");
        }
    }

    #[test]
    fn guard_runs_only_when_enabled_below_threshold_idle_and_due() {
        let guard = GuardSchedule {
            enabled: true,
            when_free_below: Some("5G".into()),
            notify: true,
        };
        assert!(should_run_guard(&guard, 4_000_000_000, 100_000_000_000, false, true));
        assert!(!should_run_guard(&guard, 6_000_000_000, 100_000_000_000, false, true));
        assert!(!should_run_guard(&guard, 4_000_000_000, 100_000_000_000, true, true));
        assert!(!should_run_guard(&guard, 4_000_000_000, 100_000_000_000, false, false));
        let disabled = GuardSchedule { enabled: false, ..guard.clone() };
        assert!(!should_run_guard(&disabled, 4_000_000_000, 100_000_000_000, false, true));
        let no_threshold = GuardSchedule { when_free_below: None, ..guard };
        assert!(!should_run_guard(&no_threshold, 4_000_000_000, 100_000_000_000, false, true));
    }

    #[test]
    fn due_interval_is_fifteen_minutes() {
        let start = Instant::now();
        assert!(guard_due(start, None, GUARD_MIN_INTERVAL));
        assert!(!guard_due(start, Some(start), GUARD_MIN_INTERVAL));
        assert!(!guard_due(
            start + Duration::from_secs(14 * 60),
            Some(start),
            GUARD_MIN_INTERVAL
        ));
        assert!(guard_due(
            start + Duration::from_secs(15 * 60),
            Some(start),
            GUARD_MIN_INTERVAL
        ));
    }

    #[test]
    fn parses_guard_schedule_and_settings_from_cli_json() {
        let ls = json!({
            "schedules": [
                {"schedule": {"id": "nightly", "enabled": true, "notify": true}},
                {"schedule": {"id": "guard", "enabled": true, "when_free_below": "5G", "notify": false}}
            ]
        });
        let guard = parse_guard_schedule(&ls).unwrap();
        assert!(guard.enabled);
        assert_eq!(guard.when_free_below.as_deref(), Some("5G"));
        assert!(!guard.notify);
        assert!(parse_guard_schedule(&json!({"schedules": []})).is_none());
        assert!(parse_guard_schedule(&json!({"schedules": [{"schedule": {"id": "nightly"}}]})).is_none());

        let defaults = parse_settings(&json!({}));
        assert!(defaults.notify_cleans);
        assert!(!defaults.menubar_notify);
        assert_eq!(defaults.warn_below, "10%");
        let custom = parse_settings(&json!({
            "app": {"notify_cleans": false},
            "menubar": {"notify": true, "warn_below": "20G"}
        }));
        assert!(!custom.notify_cleans);
        assert!(custom.menubar_notify);
        assert_eq!(custom.warn_below, "20G");
    }

    #[test]
    fn low_space_notification_fires_once_per_crossing_and_rearms_after_recovery() {
        let total = 100_000_000_000;
        let first = low_space_crossing(8_000_000_000, total, "10%", false);
        assert!(first.notify);
        assert!(first.armed_low);
        let again = low_space_crossing(7_000_000_000, total, "10%", true);
        assert!(!again.notify);
        assert!(again.armed_low);
        let near = low_space_crossing(10_500_000_000, total, "10%", true);
        assert!(!near.notify);
        assert!(near.armed_low);
        let recovered = low_space_crossing(13_000_000_000, total, "10%", true);
        assert!(!recovered.notify);
        assert!(!recovered.armed_low);
        let rearmed = low_space_crossing(9_000_000_000, total, "10%", false);
        assert!(rearmed.notify);
        let invalid = low_space_crossing(1, total, "nonsense", false);
        assert!(!invalid.notify);
    }

    #[test]
    fn notification_bodies_are_human_readable_and_mention_escalation() {
        assert_eq!(format_bytes(20_000_000_000), "20 GB");
        assert_eq!(format_bytes(500), "500 B");
        assert_eq!(format_bytes(1_500_000_000), "1.5 GB");
        assert_eq!(
            freed_body(20_000_000_000, ""),
            "20 GB free now."
        );
        assert_eq!(
            freed_body(20_000_000_000, "still below 5G after cleaning what nothing uses, so it also cleaned items in use"),
            "20 GB free now. Space was still low, so it also cleaned builds you use. They come back when you rebuild."
        );
        assert_eq!(
            low_space_body(4_000_000_000, 12_000_000_000),
            "4 GB free. 12 GB of builds and caches nothing is using can go safely."
        );
        assert_eq!(
            low_space_body(4_000_000_000, 0),
            "4 GB free. Nothing Poo tracks is safe to clean right now."
        );
        assert_eq!(freed_title(1_200_000_000), "Freed 1.2 GB");
        assert_eq!(LOW_SPACE_TITLE, "Space is getting low");
    }

    #[test]
    fn parses_run_summary_and_safe_bytes() {
        let run = json!({"at": 1, "status": "ran", "freed_bytes": 42, "free_after": 100, "message": "ok"});
        let s = parse_run_summary(&run).unwrap();
        assert_eq!(s.status, "ran");
        assert_eq!(s.freed_bytes, 42);
        assert_eq!(s.free_after, 100);
        assert_eq!(s.message, "ok");
        assert!(parse_run_summary(&json!(null)).is_none());
        let report = json!({"plans": [{"id": "quick", "bytes": 1}, {"id": "stale", "bytes": 99}]});
        assert_eq!(safe_bytes_from_report(&report), 99);
        assert_eq!(safe_bytes_from_report(&json!({})), 0);
    }

    #[cfg(windows)]
    #[test]
    fn reads_positive_free_space_from_the_profile_volume() {
        let home = home_dir_from(&|k| std::env::var_os(k));
        let (free, total) = free_space(&home).expect("GetDiskFreeSpaceExW on the profile volume");
        assert!(total > 0, "total {total}");
        assert!(free > 0, "free {free}");
        assert!(free <= total, "free {free} total {total}");
        assert!(free_space(std::path::Path::new(r"Z:\poo-no-such-volume")).is_none());
    }
}
