//! Signed Tauri updater commands. Updates replace the app package (including the bundled
//! `resources/bin/poo.exe` sidecar); the bundled CLI never self-updates.

use crate::commands::{self, AppState};
use serde::Serialize;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::Arc;
use std::time::Duration;
use tauri::{AppHandle, Emitter, State};
use tauri_plugin_updater::{Update, Updater, UpdaterExt};
use url::Url;

pub const EVENT_UPDATE_PROGRESS: &str = "poo://update-progress";
pub const PLACEHOLDER_PUBKEY: &str = "POO_UPDATER_PUBKEY_NOT_CONFIGURED";
const UPDATE_URL_ENV: &str = "POO_APP_UPDATE_URL";
const UPDATE_CHECK_TIMEOUT: Duration = Duration::from_secs(30);
const UPDATE_DOWNLOAD_TIMEOUT: Duration = Duration::from_secs(10 * 60);

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub enum UpdateStatus {
    Available,
    UpToDate,
    NotConfigured,
    Error,
}

#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct AppUpdateState {
    pub status: UpdateStatus,
    pub current_version: String,
    pub version: Option<String>,
    pub notes: Option<String>,
    pub message: Option<String>,
}

#[derive(Debug, Clone, PartialEq)]
pub enum CheckOutcome {
    Available { version: String, notes: Option<String> },
    UpToDate,
    NotConfigured,
    Error(String),
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct UpdateProgress {
    pub downloaded: u64,
    pub total: Option<u64>,
    pub done: bool,
}

pub fn classify_update(current: &str, outcome: CheckOutcome) -> AppUpdateState {
    match outcome {
        CheckOutcome::Available { version, notes } => AppUpdateState {
            status: UpdateStatus::Available,
            current_version: current.to_string(),
            version: Some(version),
            notes,
            message: None,
        },
        CheckOutcome::UpToDate => AppUpdateState {
            status: UpdateStatus::UpToDate,
            current_version: current.to_string(),
            version: None,
            notes: None,
            message: None,
        },
        CheckOutcome::NotConfigured => AppUpdateState {
            status: UpdateStatus::NotConfigured,
            current_version: current.to_string(),
            version: None,
            notes: None,
            message: Some(
                "This build is not configured for automatic updates. Download the latest installer from the releases page."
                    .to_string(),
            ),
        },
        CheckOutcome::Error(message) => AppUpdateState {
            status: UpdateStatus::Error,
            current_version: current.to_string(),
            version: None,
            notes: None,
            message: Some(message),
        },
    }
}

pub fn is_configured_pubkey(pubkey: &str) -> bool {
    let trimmed = pubkey.trim();
    !trimmed.is_empty() && trimmed != PLACEHOLDER_PUBKEY
}

pub fn validate_update_url(raw: &str) -> Result<Url, crate::cli::PooError> {
    let url = Url::parse(raw.trim())
        .map_err(|e| crate::cli::PooError::new("invalid", format!("Invalid update URL: {e}")))?;
    if url.scheme() != "https" || url.host_str().is_none() {
        return Err(crate::cli::PooError::new("invalid", "The update URL must be an https URL."));
    }
    if !url.username().is_empty() || url.password().is_some() {
        return Err(crate::cli::PooError::new(
            "invalid",
            "The update URL must not contain credentials.",
        ));
    }
    Ok(url)
}

/// The `POO_APP_UPDATE_URL` override is only honoured by debug builds and never by release
/// builds (including builds compiled with `POO_RELEASE_BUILD=1`).
pub fn update_url_override_allowed(debug_build: bool, release_build_flag: Option<&str>) -> bool {
    debug_build && release_build_flag != Some("1")
}

pub fn resolve_update_url_override(
    raw: Option<String>,
    allow: bool,
) -> Result<Option<Url>, crate::cli::PooError> {
    if !allow {
        return Ok(None);
    }
    match raw {
        Some(raw) if !raw.trim().is_empty() => validate_update_url(&raw).map(Some),
        _ => Ok(None),
    }
}

fn not_configured_error() -> crate::cli::PooError {
    crate::cli::PooError::new(
        "unavailable",
        "This build is not configured for automatic updates.",
    )
    .with_hint("Download the latest installer from the releases page.")
}

/// Refuses an install while a clean, scan, guard or update is active, or when this build has no
/// updater key configured. The UI asks for explicit confirmation before calling.
pub fn install_block_reason(busy: bool, configured: bool) -> Option<crate::cli::PooError> {
    if !configured {
        return Some(not_configured_error());
    }
    if busy {
        return Some(crate::cli::PooError::new(
            "busy",
            "A clean, scan, guard or update is running. Wait for it to finish, then install the update.",
        ));
    }
    None
}

pub fn updater_pubkey(app: &AppHandle) -> String {
    app.config()
        .plugins
        .0
        .get("updater")
        .and_then(|v| v.get("pubkey"))
        .and_then(|v| v.as_str())
        .unwrap_or("")
        .trim()
        .to_string()
}

fn configured_update_url() -> Result<Option<Url>, crate::cli::PooError> {
    let allow =
        update_url_override_allowed(cfg!(debug_assertions), option_env!("POO_RELEASE_BUILD"));
    resolve_update_url_override(std::env::var(UPDATE_URL_ENV).ok(), allow)
}

fn build_updater(
    app: &AppHandle,
    timeout: Duration,
) -> Result<Updater, crate::cli::PooError> {
    let pubkey = updater_pubkey(app);
    if !is_configured_pubkey(&pubkey) {
        return Err(not_configured_error());
    }
    let mut builder = app
        .updater_builder()
        .pubkey(pubkey)
        .timeout(timeout)
        .restart_after_install(true);
    if let Some(url) = configured_update_url()? {
        builder = builder
            .endpoints(vec![url])
            .map_err(|e| crate::cli::PooError::new("error", format!("Invalid update endpoint: {e}")))?;
    }
    builder.build().map_err(|e| {
        crate::cli::PooError::new("error", format!("The updater could not be prepared: {e}"))
    })
}

async fn check_outcome(app: &AppHandle) -> CheckOutcome {
    let updater = match build_updater(app, UPDATE_CHECK_TIMEOUT) {
        Ok(updater) => updater,
        Err(e) if e.kind == "unavailable" => return CheckOutcome::NotConfigured,
        Err(e) => return CheckOutcome::Error(e.message),
    };
    match updater.check().await {
        Ok(Some(update)) => CheckOutcome::Available {
            version: update.version.clone(),
            notes: update.body.clone(),
        },
        Ok(None) => CheckOutcome::UpToDate,
        Err(e) => CheckOutcome::Error(format!("Could not check for an update: {e}")),
    }
}

/// Checks for a signed app update without downloading anything. Never fails: missing updater
/// keys and network errors are reported as typed states the UI can explain.
#[tauri::command]
pub async fn check_app_update(app: AppHandle) -> Result<AppUpdateState, crate::cli::PooError> {
    let current = app.package_info().version.to_string();
    let outcome = check_outcome(&app).await;
    Ok(classify_update(&current, outcome))
}

/// Downloads, verifies and installs the pending signed update. The updater only proceeds when
/// no clean, scan or guard run is active; the update lock is held across the download and
/// installation and busy activity is rechecked right before launching the installer. In this
/// updater plugin the builder timeout bounds the check request; the download is bounded by
/// `UPDATE_DOWNLOAD_TIMEOUT`. After installation the NSIS updater restarts the app.
#[tauri::command]
pub async fn install_app_update(
    app: AppHandle,
    state: State<'_, AppState>,
) -> Result<AppUpdateState, crate::cli::PooError> {
    let inner = state.shared();
    let configured = is_configured_pubkey(&updater_pubkey(&app));
    if let Some(blocked) = install_block_reason(inner.is_busy(), configured) {
        return Err(blocked);
    }
    let _update_guard = commands::try_begin_update(&inner)?;
    let updater = build_updater(&app, UPDATE_CHECK_TIMEOUT)?;
    let update: Update = updater
        .check()
        .await
        .map_err(|e| crate::cli::PooError::new("error", format!("Could not check for an update: {e}")))?
        .ok_or_else(|| crate::cli::PooError::new("up-to-date", "Poo is already up to date."))?;
    let downloaded = Arc::new(AtomicU64::new(0));
    let chunk_bytes = downloaded.clone();
    let chunk_app = app.clone();
    let finish_bytes = downloaded.clone();
    let finish_app = app.clone();
    let bytes = tokio::time::timeout(
        UPDATE_DOWNLOAD_TIMEOUT,
        update.download(
            move |chunk, total| {
                let done = chunk_bytes.fetch_add(chunk as u64, Ordering::Relaxed) + chunk as u64;
                let _ = chunk_app.emit(
                    EVENT_UPDATE_PROGRESS,
                    UpdateProgress { downloaded: done, total, done: false },
                );
            },
            move || {
                let done = finish_bytes.load(Ordering::Relaxed);
                let _ = finish_app.emit(
                    EVENT_UPDATE_PROGRESS,
                    UpdateProgress { downloaded: done, total: Some(done), done: true },
                );
            },
        ),
    )
    .await
    .map_err(|_| {
        crate::cli::PooError::new(
            "timeout",
            "The update download timed out. Check your connection and try again.",
        )
    })?
    .map_err(|e| {
        crate::cli::PooError::new(
            "error",
            format!("The update could not be downloaded: {e}"),
        )
    })?;
    if let Some(blocked) = commands::install_recheck_reason(&inner) {
        return Err(blocked);
    }
    update.install(&bytes).map_err(|e| {
        crate::cli::PooError::new("error", format!("The update could not be installed: {e}"))
    })?;
    let _ = app.emit(
        EVENT_UPDATE_PROGRESS,
        UpdateProgress {
            downloaded: downloaded.load(Ordering::Relaxed),
            total: None,
            done: true,
        },
    );
    app.restart()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn update_check_maps_available_up_to_date_not_configured_and_error() {
        let available = classify_update(
            "1.0.0",
            CheckOutcome::Available { version: "1.2.0".into(), notes: Some("Fixes".into()) },
        );
        assert_eq!(available.status, UpdateStatus::Available);
        assert_eq!(available.current_version, "1.0.0");
        assert_eq!(available.version.as_deref(), Some("1.2.0"));
        assert_eq!(available.notes.as_deref(), Some("Fixes"));
        assert!(available.message.is_none());
        assert_eq!(serde_json::to_value(&available).unwrap()["status"], "available");

        let latest = classify_update("1.0.0", CheckOutcome::UpToDate);
        assert_eq!(latest.status, UpdateStatus::UpToDate);
        assert!(latest.version.is_none());

        let missing = classify_update("1.0.0", CheckOutcome::NotConfigured);
        assert_eq!(missing.status, UpdateStatus::NotConfigured);
        assert_eq!(serde_json::to_value(&missing).unwrap()["status"], "notConfigured");
        assert!(missing.message.unwrap().contains("not configured"));

        let failed = classify_update("1.0.0", CheckOutcome::Error("offline".into()));
        assert_eq!(failed.status, UpdateStatus::Error);
        assert_eq!(failed.message.as_deref(), Some("offline"));
    }

    #[test]
    fn placeholder_and_empty_pubkeys_are_not_configured() {
        assert!(!is_configured_pubkey(""));
        assert!(!is_configured_pubkey("   "));
        assert!(!is_configured_pubkey(PLACEHOLDER_PUBKEY));
        assert!(is_configured_pubkey("RWQf6LRCGA9i53mlYecO4IzT51TGPpvWucNSCh1CBM0QTaLn73Y7GFO3"));
    }

    #[test]
    fn install_is_refused_while_busy_or_unconfigured() {
        let busy = install_block_reason(true, true).unwrap();
        assert_eq!(busy.kind, "busy");
        assert!(busy.message.contains("clean, scan, guard or update"));
        assert!(install_block_reason(false, false).unwrap().message.contains("not configured"));
        assert_eq!(install_block_reason(true, false).unwrap().kind, "unavailable");
        assert!(install_block_reason(false, true).is_none());
    }

    #[test]
    fn update_url_override_requires_https_without_credentials() {
        assert_eq!(
            validate_update_url("https://example.test/latest-win.json").unwrap().as_str(),
            "https://example.test/latest-win.json"
        );
        for bad in [
            "",
            "http://example.test/latest-win.json",
            "file:///C:/latest-win.json",
            "https://user:pass@example.test/latest-win.json",
            "not a url",
        ] {
            assert!(validate_update_url(bad).is_err(), "{bad:?}");
        }
    }

    #[test]
    fn update_url_override_is_debug_only_and_ignored_in_release_builds() {
        assert!(update_url_override_allowed(true, None));
        assert!(update_url_override_allowed(true, Some("0")));
        assert!(!update_url_override_allowed(true, Some("1")));
        assert!(!update_url_override_allowed(false, None));
        assert!(!update_url_override_allowed(false, Some("0")));
        let url = "https://example.test/latest-win.json".to_string();
        assert!(resolve_update_url_override(Some(url.clone()), true).unwrap().is_some());
        assert!(resolve_update_url_override(Some(url.clone()), false).unwrap().is_none());
        assert!(resolve_update_url_override(Some("http://insecure.test".into()), false).unwrap().is_none());
        assert!(resolve_update_url_override(Some("http://insecure.test".into()), true).is_err());
        assert!(resolve_update_url_override(None, true).unwrap().is_none());
    }

    #[test]
    fn progress_payload_serializes_in_camel_case() {
        let v = serde_json::to_value(UpdateProgress { downloaded: 10, total: Some(100), done: false }).unwrap();
        assert_eq!(v["downloaded"], 10);
        assert_eq!(v["total"], 100);
        assert_eq!(v["done"], false);
    }
}
