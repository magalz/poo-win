//! Tauri commands. This is the app's whole native surface: run an allowlisted `poo` command,
//! read the cached report, request cooperative cancel, report status and reveal a folder.

use crate::cli::{
    build_args, find_cli, is_valid_run_id, CliSearch, PooError, PooOutput,
};
use crate::paths::{config_dir_from, home_dir_from, report_path_from, state_dir_from};
use crate::process::{cli_version, run_process, RunSpec};
use serde::Serialize;
use std::collections::HashMap;
use std::path::PathBuf;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex};
use tauri::{AppHandle, Emitter, Manager, State};

pub const EVENT_STDERR: &str = "poo://stderr";
pub const EVENT_EXIT: &str = "poo://exit";

static RUN_COUNTER: AtomicU64 = AtomicU64::new(0);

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

pub struct Inner {
    /// Cancel-file path of each running cancelable command, keyed by run id.
    active: Mutex<HashMap<String, PathBuf>>,
    resource_dir: Option<PathBuf>,
    exe_dir: Option<PathBuf>,
    cwd: Option<PathBuf>,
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
    let search = CliSearch {
        poo_bin: env_nonempty("POO_BIN").map(PathBuf::from),
        resource_dir: inner.resource_dir.clone(),
        exe_dir: inner.exe_dir.clone(),
        cwd: inner.cwd.clone(),
        path_env: std::env::var_os("PATH"),
    };
    find_cli(&search, &|p| is_usable_cli(p))
}

fn cancel_path(run_id: &str) -> PathBuf {
    std::env::temp_dir().join("poo-app-cancel").join(format!("{run_id}.cancel"))
}

fn prepare_cancel_file(run_id: &str) -> Result<PathBuf, PooError> {
    let path = cancel_path(run_id);
    if let Some(parent) = path.parent() {
        std::fs::create_dir_all(parent).map_err(|e| {
            PooError::new("error", format!("Could not prepare cancellation: {e}"))
        })?;
    }
    let _ = std::fs::remove_file(&path);
    Ok(path)
}

fn cleanup_run(inner: &Inner, run_id: &str, cancel: Option<&PathBuf>) {
    if let Some(cancel) = cancel {
        if let Ok(mut active) = inner.active.lock() {
            active.remove(run_id);
        }
        let _ = std::fs::remove_file(cancel);
    }
}

fn missing_cli() -> PooError {
    PooError::new("missing", "The poo command-line tool was not found.")
        .with_hint("Reinstall Poo, or set POO_BIN to a poo.exe for development.")
}

/// Runs an allowlisted `poo` subcommand with `--json` (unless `json` is false or the caller
/// passed `--text`), streams stderr lines as `poo://stderr` and the exit as `poo://exit`.
/// Clean commands get a fresh app-managed `POO_CANCEL_FILE` so `poo_cancel` can ask the CLI to
/// stop between items; the process is never killed.
#[tauri::command]
pub async fn poo_run(
    app: AppHandle,
    state: State<'_, AppState>,
    args: Vec<String>,
    json: Option<bool>,
    run_id: Option<String>,
) -> Result<PooOutput, PooError> {
    let want_json = json.unwrap_or(true);
    let final_args = build_args(&args, want_json)?;
    let parse_json = want_json && !final_args.iter().any(|a| a == "--text");

    let run_id = match run_id {
        Some(id) => {
            if !is_valid_run_id(&id) {
                return Err(PooError::new("usage", "Invalid run id."));
            }
            id
        }
        None => format!("run-{}-{}", std::process::id(), RUN_COUNTER.fetch_add(1, Ordering::Relaxed)),
    };

    let inner = state.inner.clone();
    let Some(program) = resolve_cli(&inner) else {
        return Err(missing_cli());
    };

    let cancelable = final_args.first().map(String::as_str) == Some("clean");
    let cancel = if cancelable {
        let path = prepare_cancel_file(&run_id)?;
        let mut active = inner.active.lock().map_err(|_| {
            PooError::new("error", "The app's run table is unavailable.")
        })?;
        if active.contains_key(&run_id) {
            return Err(PooError::new("usage", "A run with this id is already active."));
        }
        active.insert(run_id.clone(), path.clone());
        Some(path)
    } else {
        None
    };

    let mut env = vec![
        ("POO_CLIENT".to_string(), "app".to_string()),
        ("POO_AGENT".to_string(), "0".to_string()),
    ];
    if let Some(path) = &cancel {
        env.push(("POO_CANCEL_FILE".to_string(), path.to_string_lossy().into_owned()));
    }

    let spec = RunSpec { program, args: final_args, env };
    let app_line = app.clone();
    let app_exit = app.clone();
    let rid_line = run_id.clone();
    let rid_exit = run_id.clone();
    let task_inner = inner.clone();
    let task_rid = run_id.clone();

    let joined = tauri::async_runtime::spawn_blocking(move || {
        let result = run_process(
            &spec,
            move |line| {
                let _ = app_line.emit(
                    EVENT_STDERR,
                    StderrPayload { run_id: rid_line.clone(), line: line.to_string() },
                );
            },
            move |code| {
                let _ = app_exit.emit(EVENT_EXIT, ExitPayload { run_id: rid_exit.clone(), code });
            },
        );
        cleanup_run(&task_inner, &task_rid, cancel.as_ref());
        result
    })
    .await
    .map_err(|e| PooError::new("error", format!("The poo command could not be completed: {e}")))?;

    let outcome = joined?;
    if let Some(failure) = outcome.failure {
        return Err(failure.with_output(outcome.stdout));
    }
    let parsed = if parse_json {
        serde_json::from_str::<serde_json::Value>(outcome.stdout.trim()).ok()
    } else {
        None
    };
    Ok(PooOutput { run_id, code: outcome.code, stdout: outcome.stdout, parsed })
}

/// Creates the cancel file of a running cancelable command. The CLI checks it between items,
/// finishes the current item, marks the rest canceled and records the outcome in history.
/// Returns false when no matching run is active.
#[tauri::command]
pub fn poo_cancel(run_id: String, state: State<'_, AppState>) -> Result<bool, PooError> {
    if !is_valid_run_id(&run_id) {
        return Err(PooError::new("usage", "Invalid run id."));
    }
    let path = {
        let active = state.inner.active.lock().map_err(|_| {
            PooError::new("error", "The app's run table is unavailable.")
        })?;
        match active.get(&run_id) {
            Some(path) => path.clone(),
            None => return Ok(false),
        }
    };
    write_cancel_file(&path)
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
    let paths: Vec<PathBuf> = inner
        .active
        .lock()
        .map(|active| active.values().cloned().collect())
        .unwrap_or_default();
    let mut written = 0;
    for path in paths {
        if write_cancel_file(&path).is_ok() {
            written += 1;
        }
    }
    written
}

/// Whether any cancelable run is still active (used while quitting).
pub fn active_run_count(inner: &Inner) -> usize {
    inner.active.lock().map(|active| active.len()).unwrap_or(0)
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
/// the UI shows what was found and explains how to fix it.
#[tauri::command]
pub async fn poo_status(state: State<'_, AppState>) -> Result<PooStatus, PooError> {
    let inner = state.inner.clone();
    tauri::async_runtime::spawn_blocking(move || {
        let get = |k: &str| std::env::var_os(k);
        let cli = resolve_cli(&inner);
        let cli_version = cli.as_deref().and_then(cli_version);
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

/// Validates an item path before revealing it in Explorer. Virtual items (`scheme://...`) and
/// relative paths are refused; the app only ever opens the local filesystem.
pub fn validate_open_path(path: &str) -> Result<PathBuf, PooError> {
    let trimmed = path.trim();
    if trimmed.is_empty() || trimmed.contains("://") || trimmed.contains('\0') {
        return Err(PooError::new("invalid", "That item has no folder to show."));
    }
    let p = PathBuf::from(trimmed);
    if !p.is_absolute() {
        return Err(PooError::new("invalid", "That item has no folder to show."));
    }
    Ok(p)
}

/// Strips the verbatim prefix Windows APIs add (`\\?\C:\...`), which Explorer does not accept.
pub fn strip_verbatim(path: &str) -> String {
    if let Some(rest) = path.strip_prefix(r"\\?\UNC\") {
        format!(r"\\{rest}")
    } else if let Some(rest) = path.strip_prefix(r"\\?\") {
        rest.to_string()
    } else {
        path.to_string()
    }
}

#[cfg(windows)]
fn reveal_in_explorer(target: &std::path::Path, is_dir: bool) -> std::io::Result<()> {
    use std::os::windows::process::CommandExt;
    let stripped = strip_verbatim(&target.to_string_lossy());
    let arg = if is_dir {
        format!("\"{stripped}\"")
    } else {
        format!("/select,\"{stripped}\"")
    };
    std::process::Command::new("explorer.exe").raw_arg(arg).spawn().map(|_| ())
}

/// Opens Explorer at the item's folder, selecting the item when it is a file. The path must be
/// absolute and still exist.
#[tauri::command]
pub fn poo_open_path(path: String) -> Result<(), PooError> {
    let target = validate_open_path(&path)?;
    let meta = std::fs::metadata(&target).map_err(|_| {
        PooError::new("not_found", "That folder no longer exists.")
    })?;
    #[cfg(windows)]
    {
        reveal_in_explorer(&target, meta.is_dir()).map_err(|e| {
            PooError::new("error", format!("Could not open Explorer: {e}"))
        })
    }
    #[cfg(not(windows))]
    {
        let _ = meta;
        Err(PooError::new("unsupported", "Opening folders is only implemented on Windows."))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn cancel_path_is_inside_the_app_temp_folder() {
        let p = cancel_path("abc-123");
        assert!(p.ends_with("poo-app-cancel/abc-123.cancel") || p.ends_with(r"poo-app-cancel\abc-123.cancel"));
        assert!(p.starts_with(std::env::temp_dir()));
    }

    fn temp_test_dir(tag: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!("poo-app-test-{}-{}", std::process::id(), tag));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        dir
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
    fn invalid_open_paths_are_refused() {
        for bad in ["", "   ", "app://simulator", "https://example.com", "relative\\path", "C:\\bad\0name"] {
            let err = validate_open_path(bad).unwrap_err();
            assert_eq!(err.kind, "invalid", "path {bad:?}");
        }
    }

    #[cfg(windows)]
    #[test]
    fn strip_verbatim_handles_drive_and_unc_paths() {
        assert_eq!(strip_verbatim(r"\\?\C:\Users\me\proj"), r"C:\Users\me\proj");
        assert_eq!(strip_verbatim(r"\\?\UNC\server\share\dir"), r"\\server\share\dir");
        assert_eq!(strip_verbatim(r"C:\Users\me\proj"), r"C:\Users\me\proj");
    }

    #[cfg(windows)]
    #[test]
    fn absolute_windows_paths_are_accepted() {
        assert_eq!(validate_open_path(r"C:\Users\me\proj").unwrap(), PathBuf::from(r"C:\Users\me\proj"));
        assert_eq!(validate_open_path(r"\\?\C:\Users\me\proj").unwrap(), PathBuf::from(r"\\?\C:\Users\me\proj"));
    }
}
