//! Tauri commands. This is the app's whole native surface: typed scan, plan preview and
//! confirmed clean commands, cached report reading, cooperative cancel, status and reveal.

use crate::cli::{
    clean_args, plan_preview_args, scan_args, validate_run_id, CleanMode, PooError, PooOutput,
};
use crate::paths::{config_dir_from, home_dir_from, report_path_from, state_dir_from};
use crate::process::{cli_version_with_timeout, run_process_with_timeout, RunOutcome, RunSpec};
use serde::Serialize;
use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};
use tauri::{AppHandle, Emitter, Manager, State};

pub const EVENT_STDERR: &str = "poo://stderr";
pub const EVENT_EXIT: &str = "poo://exit";
pub const EVENT_REPORT_CHANGED: &str = "poo://report-changed";

static RUN_COUNTER: AtomicU64 = AtomicU64::new(0);

const VERSION_TIMEOUT: Duration = Duration::from_secs(5);
const PREVIEW_TIMEOUT: Duration = Duration::from_secs(60);
const SCAN_TIMEOUT: Duration = Duration::from_secs(30 * 60);
const CLEAN_TIMEOUT: Duration = Duration::from_secs(6 * 60 * 60);

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
struct StderrPayload {
    run_id: String,
    line: String,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
struct ExitPayload {
    run_id: String,
    code: i32,
}

#[derive(Debug, Clone)]
struct ActiveRun {
    path: PathBuf,
    token: u64,
}

/// Status the background low-disk guard publishes for the UI and tray tooltip.
#[derive(Debug, Clone, Default, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct GuardSnapshot {
    pub free_bytes: u64,
    pub total_bytes: u64,
    pub low_disk: bool,
    pub last_run_at: Option<i64>,
    pub last_freed_bytes: Option<u64>,
    pub last_status: Option<String>,
}

pub struct Inner {
    /// Cancel-file path of each running clean, keyed by run id, with a generation token.
    active: Mutex<HashMap<String, ActiveRun>>,
    /// Serializes transitions between update, scan, guard and clean admission.
    admission: Mutex<()>,
    cancel_dir: PathBuf,
    next_token: AtomicU64,
    quitting: AtomicBool,
    scanning: Arc<AtomicBool>,
    guard_running: Arc<AtomicBool>,
    updating: Arc<AtomicBool>,
    guard: Mutex<GuardSnapshot>,
    notification_strings: Mutex<HashMap<String, String>>,
    resource_dir: Option<PathBuf>,
    exe_dir: Option<PathBuf>,
    cwd: Option<PathBuf>,
}

impl Inner {
    fn cancel_path(&self, run_id: &str) -> PathBuf {
        self.cancel_dir.join(format!("{run_id}.cancel"))
    }

    pub fn is_updating(&self) -> bool {
        self.updating.load(Ordering::SeqCst)
    }

    /// True while a clean, scan or guard run is active, excluding the update lock itself.
    pub fn is_busy_without_update(&self) -> bool {
        lock_active(self).len() > 0
            || self.scanning.load(Ordering::SeqCst)
            || self.guard_running.load(Ordering::SeqCst)
    }

    /// True while a clean, scan, guard or update is active.
    pub fn is_busy(&self) -> bool {
        self.is_busy_without_update() || self.is_updating()
    }

    pub fn guard_snapshot(&self) -> GuardSnapshot {
        self.guard.lock().unwrap_or_else(|e| e.into_inner()).clone()
    }

    pub fn set_guard_snapshot(&self, snapshot: GuardSnapshot) {
        *self.guard.lock().unwrap_or_else(|e| e.into_inner()) = snapshot;
    }

    pub fn notification_strings(&self) -> HashMap<String, String> {
        self.notification_strings.lock().unwrap_or_else(|e| e.into_inner()).clone()
    }

    pub fn set_notification_strings(&self, strings: HashMap<String, String>) {
        *self.notification_strings.lock().unwrap_or_else(|e| e.into_inner()) = strings;
    }
}

fn lock_admission(inner: &Inner) -> std::sync::MutexGuard<'_, ()> {
    inner.admission.lock().unwrap_or_else(|e| e.into_inner())
}

pub(crate) fn update_busy_error() -> PooError {
    PooError::new("busy", "An update is downloading or installing. Wait for it to finish.")
}

pub(crate) fn activity_busy_error() -> PooError {
    PooError::new(
        "busy",
        "A clean, scan, guard or update is running. Wait for it to finish, then try again.",
    )
}

pub(crate) fn guard_busy_error() -> PooError {
    PooError::new(
        "busy",
        "The low-disk guard is running. Wait for it to finish, then try again.",
    )
}

/// Holds the exclusive update lock across download and install. Dropping it (including on
/// panic) releases the lock.
pub struct UpdateGuard {
    inner: Arc<Inner>,
}

impl Drop for UpdateGuard {
    fn drop(&mut self) {
        self.inner.updating.store(false, Ordering::SeqCst);
    }
}

/// Atomically rejects other activity and takes the update lock.
pub fn try_begin_update(inner: &Arc<Inner>) -> Result<UpdateGuard, PooError> {
    let _admission = lock_admission(inner);
    if inner.is_updating() {
        return Err(update_busy_error());
    }
    if inner.is_busy_without_update() {
        return Err(activity_busy_error());
    }
    inner.updating.store(true, Ordering::SeqCst);
    Ok(UpdateGuard { inner: inner.clone() })
}

/// Rechecks for other activity right before launching the installer, while the update lock is
/// still held.
pub fn install_recheck_reason(inner: &Inner) -> Option<PooError> {
    if inner.is_busy_without_update() {
        Some(activity_busy_error())
    } else {
        None
    }
}

/// Marks an activity flag while held and clears it on every return path.
pub struct BusyFlag(Arc<AtomicBool>);

impl BusyFlag {
    pub fn acquire(flag: &Arc<AtomicBool>) -> Self {
        flag.store(true, Ordering::SeqCst);
        Self(flag.clone())
    }
}

impl Drop for BusyFlag {
    fn drop(&mut self) {
        self.0.store(false, Ordering::SeqCst);
    }
}

pub struct AppState {
    inner: Arc<Inner>,
}

impl AppState {
    pub fn shared(&self) -> Arc<Inner> {
        self.inner.clone()
    }

    pub fn new(app: &AppHandle) -> Self {
        let exe_dir =
            std::env::current_exe().ok().and_then(|p| p.parent().map(|d| d.to_path_buf()));
        let resource_dir = app.path().resource_dir().ok();
        let cwd = std::env::current_dir().ok();
        Self {
            inner: Arc::new(Inner {
                active: Mutex::new(HashMap::new()),
                admission: Mutex::new(()),
                cancel_dir: std::env::temp_dir().join("poo-app-cancel"),
                next_token: AtomicU64::new(0),
                quitting: AtomicBool::new(false),
                scanning: Arc::new(AtomicBool::new(false)),
                guard_running: Arc::new(AtomicBool::new(false)),
                updating: Arc::new(AtomicBool::new(false)),
                guard: Mutex::new(GuardSnapshot::default()),
                notification_strings: Mutex::new(HashMap::new()),
                resource_dir,
                exe_dir,
                cwd,
            }),
        }
    }
}

fn env_nonempty(key: &str) -> Option<std::ffi::OsString> {
    std::env::var_os(key).filter(|v| !v.is_empty())
}

/// Written by `build.rs` during development when no real sidecar is present.
pub const PLACEHOLDER_MARKER: &[u8] = b"POO_SIDECAR_PLACEHOLDER";

/// True when `head` is the development placeholder rather than a real executable.
pub fn is_placeholder_head(head: &[u8]) -> bool {
    head.starts_with(PLACEHOLDER_MARKER)
}

/// A candidate counts only when it is a regular file that is not the build-time placeholder.
pub fn is_usable_cli(path: &std::path::Path) -> bool {
    use std::io::Read;
    if !std::fs::metadata(path).map(|m| m.is_file()).unwrap_or(false) {
        return false;
    }
    let mut head = [0u8; 32];
    match std::fs::File::open(path).and_then(|mut f| f.read(&mut head)) {
        Ok(n) => !is_placeholder_head(&head[..n]),
        Err(_) => false,
    }
}

/// Finds the CLI using `POO_BIN`, the bundled sidecar, the dev build, the working directory and
/// finally `PATH`. Returns `None` when nothing is found; the caller turns that into a `missing`
/// error rather than failing at startup.
pub fn resolve_cli(inner: &Inner) -> Option<PathBuf> {
    let search = crate::cli::CliSearch {
        poo_bin: env_nonempty("POO_BIN").map(PathBuf::from),
        resource_dir: inner.resource_dir.clone(),
        exe_dir: inner.exe_dir.clone(),
        cwd: inner.cwd.clone(),
        path_env: std::env::var_os("PATH"),
    };
    crate::cli::find_cli(&search, &|p| is_usable_cli(p))
}

/// The CLI shipped inside the installed app. Unlike `resolve_cli`, this never falls back to a
/// standalone install from PATH: the terminal-tool action exposes the app's own sidecar.
pub fn bundled_cli(inner: &Inner) -> Option<PathBuf> {
    let mut candidates = Vec::new();
    if let Some(dir) = &inner.resource_dir {
        candidates.push(dir.join("bin").join("poo.exe"));
        candidates.push(dir.join("bin").join("poo"));
    }
    if let Some(dir) = &inner.exe_dir {
        candidates.push(dir.join("bin").join("poo.exe"));
        candidates.push(dir.join("bin").join("poo"));
    }
    candidates.into_iter().find(|p| is_usable_cli(p))
}

fn lock_active(inner: &Inner) -> std::sync::MutexGuard<'_, HashMap<String, ActiveRun>> {
    inner.active.lock().unwrap_or_else(|e| e.into_inner())
}

/// Removes the active entry and cancel file it owns. The generation token keeps an older
/// guard from touching a newer run with the same id.
pub struct CleanRunGuard {
    inner: Arc<Inner>,
    run_id: String,
    token: u64,
    path: PathBuf,
}

impl CleanRunGuard {
    pub fn cancel_path(&self) -> &Path {
        &self.path
    }
}

impl Drop for CleanRunGuard {
    fn drop(&mut self) {
        let mut active = lock_active(&self.inner);
        if active.get(&self.run_id).is_some_and(|run| run.token == self.token) {
            let _ = std::fs::remove_file(&self.path);
            active.remove(&self.run_id);
        }
    }
}

fn begin_clean_run_inner(
    inner: &Arc<Inner>,
    run_id: &str,
    allow_guard: bool,
) -> Result<CleanRunGuard, PooError> {
    validate_run_id(run_id)?;
    let _admission = lock_admission(inner);
    if inner.is_updating() {
        return Err(update_busy_error());
    }
    if !allow_guard && inner.guard_running.load(Ordering::SeqCst) {
        return Err(guard_busy_error());
    }
    let mut active = lock_active(inner);
    if active.contains_key(run_id) {
        return Err(PooError::new("usage", "A clean with this run id is already active."));
    }
    let path = inner.cancel_path(run_id);
    if let Some(parent) = path.parent() {
        std::fs::create_dir_all(parent).map_err(|e| {
            PooError::new("error", format!("Could not prepare cancellation: {e}"))
        })?;
    }
    match std::fs::remove_file(&path) {
        Ok(()) => {}
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => {}
        Err(e) => {
            return Err(PooError::new("error", format!("Could not prepare cancellation: {e}")));
        }
    }
    let token = inner.next_token.fetch_add(1, Ordering::Relaxed);
    active.insert(run_id.to_string(), ActiveRun { path: path.clone(), token });
    Ok(CleanRunGuard { inner: inner.clone(), run_id: run_id.to_string(), token, path })
}

/// Registers a clean run under the lock, rejecting duplicate ids before touching any file.
pub fn begin_clean_run(inner: &Arc<Inner>, run_id: &str) -> Result<CleanRunGuard, PooError> {
    begin_clean_run_inner(inner, run_id, false)
}

fn begin_guard_clean_run(inner: &Arc<Inner>, run_id: &str) -> Result<CleanRunGuard, PooError> {
    begin_clean_run_inner(inner, run_id, true)
}

/// Atomically takes the scanning flag, refusing while an update is active.
pub fn begin_scan(inner: &Arc<Inner>) -> Result<BusyFlag, PooError> {
    let _admission = lock_admission(inner);
    if inner.is_updating() {
        return Err(update_busy_error());
    }
    if inner.scanning.load(Ordering::SeqCst) {
        return Err(PooError::new("usage", "A scan is already running."));
    }
    Ok(BusyFlag::acquire(&inner.scanning))
}

/// Atomically takes the guard flag when nothing else is running, including an update.
pub fn try_begin_guard(inner: &Arc<Inner>) -> Option<BusyFlag> {
    let _admission = lock_admission(inner);
    if inner.is_busy() {
        return None;
    }
    Some(BusyFlag::acquire(&inner.guard_running))
}

pub(crate) fn missing_cli() -> PooError {
    PooError::new("missing", "The poo command-line tool was not found.")
        .with_hint("Reinstall Poo, or set POO_BIN to a poo.exe for development.")
}

pub(crate) fn base_env() -> Vec<(String, String)> {
    vec![
        ("POO_CLIENT".to_string(), "app".to_string()),
        ("POO_AGENT".to_string(), "0".to_string()),
    ]
}

fn resolve_run_id(run_id: Option<String>) -> Result<String, PooError> {
    match run_id {
        Some(id) => {
            validate_run_id(&id)?;
            Ok(id)
        }
        None => Ok(format!(
            "run-{}-{}",
            std::process::id(),
            RUN_COUNTER.fetch_add(1, Ordering::Relaxed)
        )),
    }
}

async fn execute_cli(
    app: Option<AppHandle>,
    program: PathBuf,
    args: Vec<String>,
    env: Vec<(String, String)>,
    timeout: Duration,
    run_id: String,
    guard: Option<CleanRunGuard>,
) -> Result<RunOutcome, PooError> {
    let spec = RunSpec { program, args, env };
    let app_line = app.clone();
    let app_exit = app.clone();
    let rid_line = run_id.clone();
    let rid_exit = run_id;
    tauri::async_runtime::spawn_blocking(move || {
        let _guard = guard;
        run_process_with_timeout(
            &spec,
            Some(timeout),
            move |line| {
                if let Some(app) = &app_line {
                    let _ = app.emit(
                        EVENT_STDERR,
                        StderrPayload { run_id: rid_line.clone(), line: line.to_string() },
                    );
                }
            },
            move |code| {
                if let Some(app) = &app_exit {
                    let _ = app.emit(EVENT_EXIT, ExitPayload { run_id: rid_exit.clone(), code });
                }
            },
        )
    })
    .await
    .map_err(|e| PooError::new("error", format!("The poo command could not be completed: {e}")))?
}

fn output_from(run_id: String, outcome: RunOutcome) -> Result<PooOutput, PooError> {
    if let Some(failure) = outcome.failure {
        return Err(failure.with_output(outcome.stdout));
    }
    let parsed = serde_json::from_str::<serde_json::Value>(outcome.stdout.trim()).ok();
    Ok(PooOutput { run_id, code: outcome.code, stdout: outcome.stdout, parsed })
}

/// Runs a typed CLI invocation built by the Rust builders in `cli.rs` and returns its parsed
/// JSON output. No caller-supplied argv reaches this function.
pub(crate) async fn run_typed_cli(
    app: AppHandle,
    state: &State<'_, AppState>,
    args: Vec<String>,
    timeout: Duration,
) -> Result<PooOutput, PooError> {
    run_cli_inner(app, state.inner.clone(), args, timeout).await
}

/// Same as `run_typed_cli` for callers that hold the shared inner state (the guard thread)
/// instead of a Tauri `State`.
pub(crate) async fn run_cli_inner(
    app: AppHandle,
    inner: Arc<Inner>,
    args: Vec<String>,
    timeout: Duration,
) -> Result<PooOutput, PooError> {
    let run_id = resolve_run_id(None)?;
    let Some(program) = resolve_cli(&inner) else {
        return Err(missing_cli());
    };
    let outcome =
        execute_cli(Some(app), program, args, base_env(), timeout, run_id.clone(), None).await?;
    output_from(run_id, outcome)
}

/// Runs a typed CLI invocation that may clean (schedule runs and the background guard),
/// registering it in the active-run map before spawning, exporting its cancel file through
/// `POO_CANCEL_FILE`, and removing both through the RAII guard on every exit path.
async fn run_guarded_process(
    app: Option<AppHandle>,
    inner: Arc<Inner>,
    program: PathBuf,
    args: Vec<String>,
    timeout: Duration,
    run_id: String,
) -> Result<PooOutput, PooError> {
    run_guarded_process_with(app, inner, program, args, timeout, run_id, false).await
}

async fn run_guarded_process_with(
    app: Option<AppHandle>,
    inner: Arc<Inner>,
    program: PathBuf,
    args: Vec<String>,
    timeout: Duration,
    run_id: String,
    allow_guard: bool,
) -> Result<PooOutput, PooError> {
    let guard = if allow_guard {
        begin_guard_clean_run(&inner, &run_id)?
    } else {
        begin_clean_run(&inner, &run_id)?
    };
    let mut env = base_env();
    env.push((
        "POO_CANCEL_FILE".to_string(),
        guard.cancel_path().to_string_lossy().into_owned(),
    ));
    let outcome =
        execute_cli(app, program, args, env, timeout, run_id.clone(), Some(guard)).await?;
    output_from(run_id, outcome)
}

pub(crate) async fn run_guarded_cli(
    app: AppHandle,
    state: &State<'_, AppState>,
    args: Vec<String>,
    timeout: Duration,
    run_id: Option<String>,
) -> Result<PooOutput, PooError> {
    run_guarded_cli_inner(app, state.inner.clone(), args, timeout, run_id).await
}

pub(crate) async fn run_guarded_cli_inner(
    app: AppHandle,
    inner: Arc<Inner>,
    args: Vec<String>,
    timeout: Duration,
    run_id: Option<String>,
) -> Result<PooOutput, PooError> {
    let run_id = resolve_run_id(run_id)?;
    let Some(program) = resolve_cli(&inner) else {
        return Err(missing_cli());
    };
    run_guarded_process(Some(app), inner, program, args, timeout, run_id).await
}

async fn run_scan_process(
    app: Option<AppHandle>,
    inner: Arc<Inner>,
    program: PathBuf,
    full: bool,
    run_id: String,
) -> Result<PooOutput, PooError> {
    let args = scan_args(full);
    let _busy = begin_scan(&inner)?;
    let outcome =
        execute_cli(app, program, args, base_env(), SCAN_TIMEOUT, run_id.clone(), None).await?;
    output_from(run_id, outcome)
}

async fn run_scan_inner(
    app: AppHandle,
    inner: Arc<Inner>,
    full: bool,
    run_id: String,
) -> Result<PooOutput, PooError> {
    let Some(program) = resolve_cli(&inner) else {
        return Err(missing_cli());
    };
    run_scan_process(Some(app), inner, program, full, run_id).await
}

/// Runs a guard clean and then rescans so the cached report reflects what was freed. The
/// caller holds the guard flag across both steps.
pub(crate) async fn run_guard_with_refresh_process(
    app: Option<AppHandle>,
    inner: Arc<Inner>,
    program: PathBuf,
    args: Vec<String>,
    timeout: Duration,
    run_id: String,
) -> Result<(PooOutput, bool), PooError> {
    let out = run_guarded_process_with(
        app.clone(),
        inner.clone(),
        program.clone(),
        args,
        timeout,
        run_id.clone(),
        true,
    )
    .await?;
    let scan_id = format!("{run_id}-rescan");
    let rescanned = run_scan_process(app, inner, program, false, scan_id).await.is_ok();
    Ok((out, rescanned))
}

pub(crate) async fn run_guard_with_refresh_cli(
    app: AppHandle,
    inner: Arc<Inner>,
    args: Vec<String>,
    timeout: Duration,
) -> Result<(PooOutput, bool), PooError> {
    let run_id = resolve_run_id(None)?;
    let Some(program) = resolve_cli(&inner) else {
        return Err(missing_cli());
    };
    run_guard_with_refresh_process(Some(app), inner, program, args, timeout, run_id).await
}

/// Runs `poo scan --progress --json` (with `--full` when asked) and streams progress events.
/// No arbitrary roots or flags are accepted.
#[tauri::command]
pub async fn run_scan(
    app: AppHandle,
    state: State<'_, AppState>,
    full: Option<bool>,
    run_id: Option<String>,
) -> Result<PooOutput, PooError> {
    let run_id = resolve_run_id(run_id)?;
    let inner = state.inner.clone();
    run_scan_inner(app, inner, full.unwrap_or(false), run_id).await
}

/// Runs `poo plan <plan> [mode flag] --json` for a known plan and typed mode.
#[tauri::command]
pub async fn run_plan_preview(
    app: AppHandle,
    state: State<'_, AppState>,
    plan: String,
    mode: Option<CleanMode>,
) -> Result<PooOutput, PooError> {
    let args = plan_preview_args(&plan, mode.unwrap_or(CleanMode::Safe))?;
    let run_id = resolve_run_id(None)?;
    let inner = state.inner.clone();
    let Some(program) = resolve_cli(&inner) else {
        return Err(missing_cli());
    };
    let outcome = execute_cli(Some(app), program, args, base_env(), PREVIEW_TIMEOUT, run_id.clone(), None).await?;
    output_from(run_id, outcome)
}

/// Runs a confirmed clean. `--yes` is added only by the Rust builder for real cleans, and the
/// mode flags only come from the typed `mode`. A cancel file is registered atomically under the
/// run lock and cleaned up through an RAII guard on every exit path.
#[tauri::command]
pub async fn run_clean_confirmed(
    app: AppHandle,
    state: State<'_, AppState>,
    plan: Option<String>,
    ids: Option<Vec<String>>,
    mode: CleanMode,
    dry_run: bool,
    trash: Option<bool>,
    run_id: Option<String>,
) -> Result<PooOutput, PooError> {
    let ids = ids.unwrap_or_default();
    let args = clean_args(plan.as_deref(), &ids, mode, dry_run, trash.unwrap_or(false))?;
    let run_id = resolve_run_id(run_id)?;
    let inner = state.inner.clone();
    let Some(program) = resolve_cli(&inner) else {
        return Err(missing_cli());
    };
    run_guarded_process(Some(app), inner, program, args, CLEAN_TIMEOUT, run_id).await
}

/// Creates the cancel file of a running clean. The CLI checks it between items, finishes the
/// current item, marks the rest canceled and records the outcome in history. Returns false when
/// no matching run is active.
#[tauri::command]
pub fn poo_cancel(run_id: String, state: State<'_, AppState>) -> Result<bool, PooError> {
    cancel_run(&state.inner, &run_id)
}

pub fn cancel_run(inner: &Inner, run_id: &str) -> Result<bool, PooError> {
    validate_run_id(run_id)?;
    let active = lock_active(inner);
    let Some(run) = active.get(run_id) else {
        return Ok(false);
    };
    write_cancel_file(&run.path)
        .map_err(|e| PooError::new("error", format!("Could not write the cancel file: {e}")))?;
    Ok(true)
}

/// Creates the app-managed cancel file. The CLI checks its existence between items; writing it
/// twice is harmless and the run's cleanup removes it afterwards.
pub fn write_cancel_file(path: &std::path::Path) -> std::io::Result<()> {
    if let Some(parent) = path.parent() {
        std::fs::create_dir_all(parent)?;
    }
    std::fs::write(path, b"cancel\n")
}

/// Requests cooperative cancellation for every active run. Used by the tray's Quit item so a
/// clean finishes its current item instead of being killed with the app.
pub fn request_cancel_all(inner: &Inner) -> usize {
    let active = lock_active(inner);
    let mut written = 0;
    for run in active.values() {
        if write_cancel_file(&run.path).is_ok() {
            written += 1;
        }
    }
    written
}

/// Marks the quit flow as started, so repeated tray clicks do not spawn duplicate waiters.
pub fn begin_quit(inner: &Inner) -> bool {
    !inner.quitting.swap(true, Ordering::SeqCst)
}

/// Whether any cancelable run is still active (used while quitting).
pub fn active_run_count(inner: &Inner) -> usize {
    lock_active(inner).len()
}

/// Waits until no clean run is active, or returns false when `max_wait` elapses.
pub fn wait_for_no_active_runs(inner: &Inner, poll: Duration, max_wait: Option<Duration>) -> bool {
    let started = Instant::now();
    while active_run_count(inner) > 0 || inner.is_updating() {
        if max_wait.is_some_and(|limit| started.elapsed() >= limit) {
            return false;
        }
        std::thread::sleep(poll);
    }
    true
}

/// Reads the cached `report.json` the CLI wrote, read-only. Returns null when there is no
/// report yet.
#[tauri::command]
pub fn poo_read_report() -> Result<Option<serde_json::Value>, PooError> {
    let path = report_path_from(&|k| std::env::var_os(k));
    match std::fs::read_to_string(&path) {
        Ok(text) => serde_json::from_str::<serde_json::Value>(&text).map(Some).map_err(|e| {
            PooError::new("error", format!("The cached report could not be read: {e}"))
                .with_hint(path.display().to_string())
        }),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(None),
        Err(e) => Err(PooError::new("error", format!("The cached report could not be read: {e}"))
            .with_hint(path.display().to_string())),
    }
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct PooStatus {
    pub cli_found: bool,
    pub cli_path: Option<String>,
    pub cli_version: Option<String>,
    pub app_version: String,
    pub config_dir: String,
    pub state_dir: String,
    pub report_path: String,
    pub home_dir: String,
    pub platform: String,
}

/// App and CLI versions plus the resolved directories. Never fails when the CLI is missing:
/// the UI shows what was found and explains how to fix it. The version probe has a timeout so
/// a hung CLI cannot block the first frame.
#[tauri::command]
pub async fn poo_status(state: State<'_, AppState>) -> Result<PooStatus, PooError> {
    let inner = state.inner.clone();
    tauri::async_runtime::spawn_blocking(move || {
        let get = |k: &str| std::env::var_os(k);
        let cli = resolve_cli(&inner);
        let cli_version =
            cli.as_deref().and_then(|p| cli_version_with_timeout(p, VERSION_TIMEOUT));
        let state_dir = state_dir_from(&get);
        let report_path = state_dir.join("report.json");
        PooStatus {
            cli_found: cli.is_some(),
            cli_path: cli.map(|p| p.display().to_string()),
            cli_version,
            app_version: env!("CARGO_PKG_VERSION").to_string(),
            config_dir: config_dir_from(&get).display().to_string(),
            state_dir: state_dir.display().to_string(),
            report_path: report_path.display().to_string(),
            home_dir: home_dir_from(&get).display().to_string(),
            platform: std::env::consts::OS.to_string(),
        }
    })
    .await
    .map_err(|e| PooError::new("error", format!("Status could not be read: {e}")))
}

fn invalid_open_path() -> PooError {
    PooError::new("invalid", "That item has no folder to show.")
}

/// Validates a local drive absolute path and returns its normalized form: `C:\...`, with a
/// local `\\?\C:\...` prefix stripped, forward slashes normalized and trailing separators
/// removed. UNC paths, device paths, other schemes, quotes, control characters, `..`
/// components and characters outside the local filesystem are refused.
pub fn validate_open_path(path: &str) -> Result<PathBuf, PooError> {
    let trimmed = path.trim();
    if trimmed.is_empty()
        || trimmed.contains("://")
        || trimmed.chars().any(|c| c.is_control() || c == '"')
    {
        return Err(invalid_open_path());
    }
    let rest = if let Some(r) = trimmed.strip_prefix(r"\\?\") {
        if r.len() >= 4 && r[..4].eq_ignore_ascii_case("UNC\\") {
            return Err(invalid_open_path());
        }
        r
    } else {
        trimmed
    };
    let bytes = rest.as_bytes();
    if bytes.len() < 3
        || !bytes[0].is_ascii_alphabetic()
        || bytes[1] != b':'
        || (bytes[2] != b'\\' && bytes[2] != b'/')
    {
        return Err(invalid_open_path());
    }
    let drive = (bytes[0] as char).to_ascii_uppercase();
    let mut parts: Vec<&str> = Vec::new();
    for part in rest[3..].split(['\\', '/']) {
        if part.is_empty() || part == "." {
            continue;
        }
        if part == ".." {
            return Err(invalid_open_path());
        }
        if part.chars().any(|c| {
            c.is_control() || matches!(c, '"' | '*' | '?' | '<' | '>' | '|' | ':')
        }) {
            return Err(invalid_open_path());
        }
        parts.push(part);
    }
    let mut out = format!("{drive}:\\");
    out.push_str(&parts.join("\\"));
    Ok(PathBuf::from(out))
}

#[cfg(windows)]
mod shell {
    use std::ffi::c_void;
    use std::os::windows::ffi::OsStrExt;
    use std::path::Path;

    #[repr(C)]
    struct ItemIdList {
        _private: [u8; 0],
    }

    #[link(name = "shell32")]
    extern "system" {
        fn SHOpenFolderAndSelectItems(
            pidl_folder: *const ItemIdList,
            cidl: u32,
            apidl: *const *const ItemIdList,
            flags: u32,
        ) -> i32;
        fn ILCreateFromPathW(path: *const u16) -> *mut ItemIdList;
        fn ILFree(pidl: *mut ItemIdList);
        fn ILFindLastID(pidl: *const ItemIdList) -> *const ItemIdList;
    }

    #[link(name = "ole32")]
    extern "system" {
        fn CoInitializeEx(reserved: *mut c_void, co_init: u32) -> i32;
        fn CoUninitialize();
    }

    const COINIT_APARTMENTTHREADED: u32 = 0x2;
    const RPC_E_CHANGED_MODE: i32 = -2147417850;

    fn wide(path: &Path) -> Vec<u16> {
        path.as_os_str().encode_wide().chain(std::iter::once(0)).collect()
    }

    pub fn open_in_explorer(target: &Path, is_dir: bool) -> Result<(), String> {
        let init = unsafe { CoInitializeEx(std::ptr::null_mut(), COINIT_APARTMENTTHREADED) };
        let initialized = init >= 0;
        if init < 0 && init != RPC_E_CHANGED_MODE {
            return Err(format!("COM initialization failed (0x{:08X})", init as u32));
        }
        let result = (|| -> Result<(), String> {
            let full_w = wide(target);
            let full = unsafe { ILCreateFromPathW(full_w.as_ptr()) };
            if full.is_null() {
                return Err("the path could not be resolved".to_string());
            }
            let outcome = unsafe {
                if is_dir {
                    let hr = SHOpenFolderAndSelectItems(full, 0, std::ptr::null(), 0);
                    if hr >= 0 {
                        Ok(())
                    } else {
                        Err(format!("Explorer returned 0x{:08X}", hr as u32))
                    }
                } else {
                    let Some(parent) = target.parent() else {
                        ILFree(full);
                        return Err("the item has no parent folder".to_string());
                    };
                    let parent_w = wide(parent);
                    let parent_pidl = ILCreateFromPathW(parent_w.as_ptr());
                    if parent_pidl.is_null() {
                        ILFree(full);
                        return Err("the folder could not be resolved".to_string());
                    }
                    let child = ILFindLastID(full);
                    let children = [child];
                    let hr = SHOpenFolderAndSelectItems(parent_pidl, 1, children.as_ptr(), 0);
                    ILFree(parent_pidl);
                    if hr >= 0 {
                        Ok(())
                    } else {
                        Err(format!("Explorer returned 0x{:08X}", hr as u32))
                    }
                }
            };
            unsafe { ILFree(full) };
            outcome
        })();
        if initialized {
            unsafe { CoUninitialize() };
        }
        result
    }
}

/// Opens Explorer at the item's folder, selecting the item when it is a file. The path must be
/// a validated local drive path and still exist. Explorer is invoked through the Shell API, so
/// no path text is ever placed in a command line.
#[tauri::command]
pub async fn poo_open_path(path: String) -> Result<(), PooError> {
    let target = validate_open_path(&path)?;
    tauri::async_runtime::spawn_blocking(move || -> Result<(), PooError> {
        let meta = std::fs::metadata(&target)
            .map_err(|_| PooError::new("not_found", "That folder no longer exists."))?;
        #[cfg(windows)]
        {
            shell::open_in_explorer(&target, meta.is_dir())
                .map_err(|e| PooError::new("error", format!("Could not open Explorer: {e}")))
        }
        #[cfg(not(windows))]
        {
            let _ = meta;
            Err(PooError::new("unsupported", "Opening folders is only implemented on Windows."))
        }
    })
    .await
    .map_err(|e| PooError::new("error", format!("Could not open Explorer: {e}")))?
}

#[cfg(test)]
mod tests {
    use super::*;

    fn temp_test_dir(tag: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!("poo-app-test-{}-{}", std::process::id(), tag));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        dir
    }

    impl Inner {
        fn test(cancel_dir: PathBuf) -> Arc<Inner> {
            Arc::new(Inner {
                active: Mutex::new(HashMap::new()),
                admission: Mutex::new(()),
                cancel_dir,
                next_token: AtomicU64::new(0),
                quitting: AtomicBool::new(false),
                scanning: Arc::new(AtomicBool::new(false)),
                guard_running: Arc::new(AtomicBool::new(false)),
                updating: Arc::new(AtomicBool::new(false)),
                guard: Mutex::new(GuardSnapshot::default()),
                notification_strings: Mutex::new(HashMap::new()),
                resource_dir: None,
                exe_dir: None,
                cwd: None,
            })
        }
    }

    #[test]
    fn cancel_file_creation_writes_the_marker_and_creates_parents() {
        let dir = temp_test_dir("cancel");
        let path = dir.join("nested").join("run-1.cancel");
        assert!(!path.exists());
        write_cancel_file(&path).unwrap();
        assert_eq!(std::fs::read_to_string(&path).unwrap(), "cancel\n");
        write_cancel_file(&path).unwrap();
        assert!(path.exists());
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn usable_cli_check_rejects_placeholders_and_accepts_real_files() {
        let dir = temp_test_dir("cli");
        let placeholder = dir.join("placeholder.exe");
        std::fs::write(&placeholder, b"POO_SIDECAR_PLACEHOLDER\n").unwrap();
        assert!(!is_usable_cli(&placeholder));
        let real = dir.join("real.exe");
        std::fs::write(&real, b"MZ\x90\x00fake executable head").unwrap();
        assert!(is_usable_cli(&real));
        assert!(!is_usable_cli(&dir));
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn placeholder_sidecar_is_not_a_usable_cli() {
        assert!(is_placeholder_head(b"POO_SIDECAR_PLACEHOLDER\n"));
        assert!(is_placeholder_head(PLACEHOLDER_MARKER));
        assert!(!is_placeholder_head(b"MZ\x90\x00"));
        assert!(!is_usable_cli(std::path::Path::new("poo-definitely-missing-xyz.exe")));
    }

    #[test]
    fn open_paths_accept_local_drive_paths_and_local_verbatim_prefixes() {
        assert_eq!(
            validate_open_path(r"C:\Users\me\proj").unwrap(),
            PathBuf::from(r"C:\Users\me\proj")
        );
        assert_eq!(
            validate_open_path(r"\\?\C:\Users\me\proj").unwrap(),
            PathBuf::from(r"C:\Users\me\proj")
        );
        assert_eq!(
            validate_open_path(r"c:/Users/me/My Folder").unwrap(),
            PathBuf::from(r"C:\Users\me\My Folder")
        );
        assert_eq!(validate_open_path(r"C:\Users\me\a&b(1)%20").unwrap(), PathBuf::from(r"C:\Users\me\a&b(1)%20"));
        assert_eq!(validate_open_path(r"C:\Users\me\proj\").unwrap(), PathBuf::from(r"C:\Users\me\proj"));
        assert_eq!(validate_open_path(r"C:\").unwrap(), PathBuf::from(r"C:\"));
    }

    #[test]
    fn open_paths_reject_unc_device_relative_quotes_controls_and_traversal() {
        let cases = [
            "",
            "   ",
            "app://simulator",
            "https://example.com",
            "relative\\path",
            "C:relative",
            r"\rooted",
            r"\\server\share\dir",
            r"//server/share/dir",
            r"\\?\UNC\server\share\dir",
            r"\\?\Volume{1234}\dir",
            r"\\.\PhysicalDrive0",
            r"\\.\C:\Users",
            r"C:\Users\me\proj\..\secret",
            r"C:\Users\me\a\..\b",
            "C:\\Users\\me\\a\"b",
            "C:\\bad\0name",
            "C:\\bad\nname",
            "C:\\bad\tname",
            "C:\\bad*name",
            "C:\\bad?name",
            "C:\\bad<name",
            "C:\\bad|name",
            "C:\\bad:stream",
        ];
        for bad in cases {
            let err = validate_open_path(bad).unwrap_err();
            assert_eq!(err.kind, "invalid", "path {bad:?}");
        }
        assert_eq!(validate_open_path("app://simulator").unwrap_err().kind, "invalid");
    }

    #[test]
    fn duplicate_clean_run_is_rejected_without_touching_the_cancel_marker() {
        let dir = temp_test_dir("duplicate");
        let inner = Inner::test(dir.clone());
        let guard = begin_clean_run(&inner, "run-1").unwrap();
        assert_eq!(active_run_count(&inner), 1);
        assert!(!guard.cancel_path().exists());
        assert!(cancel_run(&inner, "run-1").unwrap());
        assert!(guard.cancel_path().exists());

        let err = begin_clean_run(&inner, "run-1").err().unwrap();
        assert_eq!(err.kind, "usage");
        assert!(guard.cancel_path().exists(), "duplicate start must not delete the pending cancel marker");
        assert_eq!(active_run_count(&inner), 1);

        drop(guard);
        assert_eq!(active_run_count(&inner), 0);
        assert!(!inner.cancel_path("run-1").exists());
        assert_eq!(cancel_run(&inner, "run-1").unwrap(), false);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn old_guard_cleanup_does_not_remove_a_newer_runs_cancel_file() {
        let dir = temp_test_dir("token");
        let inner = Inner::test(dir.clone());
        let old = begin_clean_run(&inner, "run-2").unwrap();
        inner.active.lock().unwrap().remove("run-2");
        let new = begin_clean_run(&inner, "run-2").unwrap();
        assert!(cancel_run(&inner, "run-2").unwrap());
        assert!(new.cancel_path().exists());
        drop(old);
        assert!(new.cancel_path().exists(), "old cleanup must leave the new run's marker alone");
        assert_eq!(active_run_count(&inner), 1);
        drop(new);
        assert!(!inner.cancel_path("run-2").exists());
        assert_eq!(active_run_count(&inner), 0);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn concurrent_duplicate_starts_create_exactly_one_active_run() {
        let dir = temp_test_dir("concurrent");
        let inner = Inner::test(dir.clone());
        let barrier = std::sync::Arc::new(std::sync::Barrier::new(8));
        let mut handles = Vec::new();
        for _ in 0..8 {
            let inner = inner.clone();
            let barrier = barrier.clone();
            handles.push(std::thread::spawn(move || {
                barrier.wait();
                begin_clean_run(&inner, "same-run")
            }));
        }
        let mut ok = 0;
        let mut errors = 0;
        let mut guard = None;
        for handle in handles {
            match handle.join().unwrap() {
                Ok(g) => {
                    ok += 1;
                    guard = Some(g);
                }
                Err(e) => {
                    assert_eq!(e.kind, "usage");
                    errors += 1;
                }
            }
        }
        assert_eq!(ok, 1);
        assert_eq!(errors, 7);
        assert_eq!(active_run_count(&inner), 1);
        assert!(!inner.cancel_path("same-run").exists());
        drop(guard);
        assert_eq!(active_run_count(&inner), 0);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn panic_drops_the_guard_and_clears_the_active_run() {
        let dir = temp_test_dir("panic");
        let inner = Inner::test(dir.clone());
        let inner_p = inner.clone();
        let joined = std::thread::spawn(move || {
            let _guard = begin_clean_run(&inner_p, "panic-run").unwrap();
            panic!("simulated panic while a clean is active");
        })
        .join();
        assert!(joined.is_err());
        assert_eq!(active_run_count(&inner), 0);
        assert!(!inner.cancel_path("panic-run").exists());
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn concurrent_cancel_and_cleanup_leave_no_orphan_marker() {
        let dir = temp_test_dir("cancel-race");
        let inner = Inner::test(dir.clone());
        for i in 0..40 {
            let id = format!("race-{i}");
            let guard = begin_clean_run(&inner, &id).unwrap();
            let cancel_inner = inner.clone();
            let cancel_id = id.clone();
            let canceller = std::thread::spawn(move || {
                let _ = cancel_run(&cancel_inner, &cancel_id);
            });
            drop(guard);
            canceller.join().unwrap();
            assert!(!inner.cancel_path(&id).exists(), "orphan cancel marker for {id}");
            assert_eq!(active_run_count(&inner), 0);
        }
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn quit_waiter_waits_for_the_active_run_to_finish() {
        let dir = temp_test_dir("quit");
        let inner = Inner::test(dir.clone());
        let guard = begin_clean_run(&inner, "quit-run").unwrap();
        let finisher = std::thread::spawn(move || {
            std::thread::sleep(Duration::from_millis(40));
            drop(guard);
        });
        assert!(wait_for_no_active_runs(&inner, Duration::from_millis(5), Some(Duration::from_secs(2))));
        assert_eq!(active_run_count(&inner), 0);
        finisher.join().unwrap();
        assert!(wait_for_no_active_runs(&inner, Duration::from_millis(1), Some(Duration::from_millis(1))));
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn busy_state_tracks_cleans_scans_and_guard_runs() {
        let dir = temp_test_dir("busy");
        let inner = Inner::test(dir.clone());
        assert!(!inner.is_busy());
        {
            let _scan = BusyFlag::acquire(&inner.scanning);
            assert!(inner.is_busy());
        }
        assert!(!inner.is_busy());
        {
            let _guard = BusyFlag::acquire(&inner.guard_running);
            assert!(inner.is_busy());
        }
        assert!(!inner.is_busy());
        let clean = begin_clean_run(&inner, "busy-run").unwrap();
        assert!(inner.is_busy());
        drop(clean);
        assert!(!inner.is_busy());
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn update_lock_excludes_clean_scan_guard_and_other_updates() {
        let dir = temp_test_dir("update-lock");
        let inner = Inner::test(dir.clone());
        assert!(!inner.is_updating());
        let update = try_begin_update(&inner).unwrap();
        assert!(inner.is_updating());
        assert!(inner.is_busy());
        assert_eq!(try_begin_update(&inner).err().unwrap().kind, "busy");
        assert_eq!(begin_scan(&inner).err().unwrap().kind, "busy");
        assert_eq!(begin_clean_run(&inner, "while-update").err().unwrap().kind, "busy");
        assert!(try_begin_guard(&inner).is_none());
        assert!(install_recheck_reason(&inner).is_none());
        drop(update);
        assert!(!inner.is_updating());
        assert!(!inner.is_busy());
        assert!(install_recheck_reason(&inner).is_none());
        let scan = begin_scan(&inner).unwrap();
        drop(scan);
        let clean = begin_clean_run(&inner, "after-update").unwrap();
        drop(clean);
        let guard = try_begin_guard(&inner).unwrap();
        drop(guard);
        assert_eq!(active_run_count(&inner), 0);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn update_lock_is_refused_while_other_work_is_active() {
        let dir = temp_test_dir("update-busy");
        let inner = Inner::test(dir.clone());
        {
            let _scan = begin_scan(&inner).unwrap();
            assert_eq!(try_begin_update(&inner).err().unwrap().kind, "busy");
        }
        {
            let _guard = try_begin_guard(&inner).unwrap();
            assert_eq!(try_begin_update(&inner).err().unwrap().kind, "busy");
        }
        {
            let _clean = begin_clean_run(&inner, "busy-clean").unwrap();
            assert_eq!(try_begin_update(&inner).err().unwrap().kind, "busy");
        }
        assert!(try_begin_update(&inner).is_ok());
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn install_recheck_detects_activity_started_during_download() {
        let dir = temp_test_dir("update-recheck");
        let inner = Inner::test(dir.clone());
        let _update = try_begin_update(&inner).unwrap();
        assert!(install_recheck_reason(&inner).is_none());
        inner.scanning.store(true, Ordering::SeqCst);
        let reason = install_recheck_reason(&inner).unwrap();
        assert_eq!(reason.kind, "busy");
        assert!(reason.message.contains("clean, scan, guard or update"));
        inner.scanning.store(false, Ordering::SeqCst);
        inner.guard_running.store(true, Ordering::SeqCst);
        assert_eq!(install_recheck_reason(&inner).unwrap().kind, "busy");
        inner.guard_running.store(false, Ordering::SeqCst);
        inner.active.lock().unwrap().insert(
            "late-clean".to_string(),
            ActiveRun { path: inner.cancel_path("late-clean"), token: 99 },
        );
        assert_eq!(install_recheck_reason(&inner).unwrap().kind, "busy");
        inner.active.lock().unwrap().remove("late-clean");
        assert!(install_recheck_reason(&inner).is_none());
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn update_guard_releases_on_panic() {
        let dir = temp_test_dir("update-panic");
        let inner = Inner::test(dir.clone());
        let inner_p = inner.clone();
        let joined = std::thread::spawn(move || {
            let _update = try_begin_update(&inner_p).unwrap();
            panic!("simulated panic while an update is active");
        })
        .join();
        assert!(joined.is_err());
        assert!(!inner.is_updating());
        assert!(!inner.is_busy());
        assert!(try_begin_update(&inner).is_ok());
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn clean_runs_are_rejected_while_the_guard_is_running_but_guard_runs_are_allowed() {
        let dir = temp_test_dir("guard-clean");
        let inner = Inner::test(dir.clone());
        let guard_flag = try_begin_guard(&inner).unwrap();
        let err = begin_clean_run(&inner, "user-clean").err().unwrap();
        assert_eq!(err.kind, "busy");
        assert!(err.message.contains("guard"));
        let own = begin_guard_clean_run(&inner, "guard-clean").unwrap();
        assert_eq!(active_run_count(&inner), 1);
        drop(own);
        drop(guard_flag);
        assert!(begin_clean_run(&inner, "user-clean").is_ok());
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn quit_waiter_waits_for_an_active_update_to_release() {
        let dir = temp_test_dir("quit-update");
        let inner = Inner::test(dir.clone());
        let update = try_begin_update(&inner).unwrap();
        let finisher = std::thread::spawn(move || {
            std::thread::sleep(Duration::from_millis(40));
            drop(update);
        });
        assert!(wait_for_no_active_runs(
            &inner,
            Duration::from_millis(5),
            Some(Duration::from_secs(2))
        ));
        finisher.join().unwrap();
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[cfg(windows)]
    #[test]
    fn guard_run_rescans_and_refreshes_the_report_after_cleaning() {
        let dir = temp_test_dir("guard-refresh");
        let inner = Inner::test(dir.join("cancel"));
        let log = dir.join("calls.log");
        let log_escaped = log.to_string_lossy().replace('\'', "''");
        let fake = dir.join("poo-fake.cmd");
        std::fs::write(
            &fake,
            format!(
                "@echo off\r\necho %*>>\"{}\"\r\necho {{\"status\":\"ran\",\"freed_bytes\":10}}\r\n",
                log_escaped
            ),
        )
        .unwrap();
        let inner_run = inner.clone();
        let fake_run = fake.clone();
        let handle = std::thread::spawn(move || {
            tauri::async_runtime::block_on(run_guard_with_refresh_process(
                None,
                inner_run,
                fake_run,
                vec!["schedule".into(), "run".into(), "guard".into(), "--json".into()],
                Duration::from_secs(10),
                "guard-refresh-run".into(),
            ))
        });
        let (out, rescanned) = handle.join().unwrap().unwrap();
        assert_eq!(out.parsed.as_ref().unwrap()["status"], "ran");
        assert!(rescanned, "guard run must rescan after cleaning");
        let calls = std::fs::read_to_string(&log).unwrap();
        let lines: Vec<&str> = calls.lines().collect();
        assert_eq!(lines.len(), 2, "calls: {lines:?}");
        assert!(lines[0].contains("schedule run guard"), "{:?}", lines[0]);
        assert!(lines[1].contains("scan --progress --json"), "{:?}", lines[1]);
        assert_eq!(active_run_count(&inner), 0);
        assert!(!inner.is_busy());
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn begin_quit_is_idempotent_and_cancel_all_writes_each_marker() {
        let dir = temp_test_dir("quitflag");
        let inner = Inner::test(dir.clone());
        let a = begin_clean_run(&inner, "a").unwrap();
        let b = begin_clean_run(&inner, "b").unwrap();
        assert_eq!(request_cancel_all(&inner), 2);
        assert!(a.cancel_path().exists());
        assert!(b.cancel_path().exists());
        assert!(begin_quit(&inner));
        assert!(!begin_quit(&inner));
        drop(a);
        drop(b);
        assert_eq!(active_run_count(&inner), 0);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[cfg(windows)]
    #[test]
    fn guarded_schedule_run_uses_cancel_file_and_quit_waits_for_it() {
        let dir = temp_test_dir("schedule-guard");
        let inner = Inner::test(dir.join("cancel"));
        let fake = dir.join("poo-fake.cmd");
        std::fs::write(
            &fake,
            "@echo off\r\n:loop\r\nif exist \"%POO_CANCEL_FILE%\" goto done\r\nping -n 1 127.0.0.1 >nul\r\ngoto loop\r\n:done\r\necho {\"status\":\"ran\",\"cancelled\":true}\r\n",
        )
        .unwrap();
        let inner_run = inner.clone();
        let fake_run = fake.clone();
        let handle = std::thread::spawn(move || {
            tauri::async_runtime::block_on(run_guarded_process(
                None,
                inner_run,
                fake_run,
                vec!["schedule".into(), "run".into(), "nightly".into(), "--json".into()],
                Duration::from_secs(10),
                "schedule-run-1".into(),
            ))
        });
        let deadline = Instant::now() + Duration::from_secs(5);
        while active_run_count(&inner) == 0 {
            assert!(Instant::now() < deadline, "schedule run was never registered");
            std::thread::sleep(Duration::from_millis(5));
        }
        let marker = inner.cancel_path("schedule-run-1");
        assert!(!marker.exists());
        assert!(inner.is_busy());
        assert!(!wait_for_no_active_runs(
            &inner,
            Duration::from_millis(5),
            Some(Duration::from_millis(20))
        ));
        assert!(cancel_run(&inner, "schedule-run-1").unwrap());
        assert!(marker.exists());
        assert!(wait_for_no_active_runs(
            &inner,
            Duration::from_millis(5),
            Some(Duration::from_secs(5))
        ));
        let out = handle.join().unwrap().unwrap();
        assert_eq!(out.parsed.as_ref().unwrap()["status"], "ran");
        assert_eq!(active_run_count(&inner), 0);
        assert!(!marker.exists());
        assert!(!cancel_run(&inner, "schedule-run-1").unwrap());
        assert!(!inner.is_busy());
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[cfg(windows)]
    #[test]
    fn request_cancel_all_reaches_a_guarded_schedule_run() {
        let dir = temp_test_dir("schedule-quit");
        let inner = Inner::test(dir.join("cancel"));
        let fake = dir.join("poo-fake.cmd");
        std::fs::write(
            &fake,
            "@echo off\r\n:loop\r\nif exist \"%POO_CANCEL_FILE%\" goto done\r\nping -n 1 127.0.0.1 >nul\r\ngoto loop\r\n:done\r\necho {\"status\":\"ran\"}\r\n",
        )
        .unwrap();
        let inner_run = inner.clone();
        let handle = std::thread::spawn(move || {
            tauri::async_runtime::block_on(run_guarded_process(
                None,
                inner_run,
                fake,
                vec!["schedule".into(), "run".into(), "guard".into(), "--json".into()],
                Duration::from_secs(10),
                "schedule-run-2".into(),
            ))
        });
        let deadline = Instant::now() + Duration::from_secs(5);
        while active_run_count(&inner) == 0 {
            assert!(Instant::now() < deadline, "schedule run was never registered");
            std::thread::sleep(Duration::from_millis(5));
        }
        assert_eq!(request_cancel_all(&inner), 1);
        assert!(inner.cancel_path("schedule-run-2").exists());
        assert!(wait_for_no_active_runs(
            &inner,
            Duration::from_millis(5),
            Some(Duration::from_secs(5))
        ));
        handle.join().unwrap().unwrap();
        assert_eq!(active_run_count(&inner), 0);
        let _ = std::fs::remove_dir_all(&dir);
    }
}
