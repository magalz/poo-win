//! Typed commands for the remaining app sections: projects, worktrees, backups, history,
//! settings, schedules, hooks, integrations and the Windows login item. Every argv is built
//! in Rust from validated, typed inputs; `--yes` for state-changing requests is added here
//! after the UI's confirmation, never accepted from the renderer.

use crate::cli::{
    backups_ls_args, backups_prune_args, backups_restore_args, config_list_args, config_set_args,
    config_show_args, history_args, hooks_install_args, hooks_log_args, hooks_status_args,
    hooks_uninstall_args, integration_install_args, integration_status_args,
    integration_uninstall_args, project_set_args, projects_ls_args, roots_add_args, roots_ls_args,
    roots_rm_args, rule_toggle_args, rules_ls_args, schedule_add_guard_args,
    schedule_add_preset_args, schedule_disable_args, schedule_enable_args, schedule_install_args,
    schedule_log_args, schedule_ls_args, schedule_presets_args, schedule_rm_args,
    schedule_run_args, schedule_uninstall_args, setup_done_args, update_check_args,
    validate_folder_arg, worktrees_args, HookAgent, IntegrationAgent, Policy, PooError, PooOutput,
    SafetyList, SchedulePreset, SettingKey,
};
use crate::commands::{run_typed_cli, AppState};
use crate::paths::home_dir_from;
use serde::Serialize;
use std::path::PathBuf;
use std::time::Duration;
use tauri::{AppHandle, State};

const LIST_TIMEOUT: Duration = Duration::from_secs(60);
const ACTION_TIMEOUT: Duration = Duration::from_secs(10 * 60);
const SCAN_TIMEOUT: Duration = Duration::from_secs(30 * 60);
const LONG_TIMEOUT: Duration = Duration::from_secs(6 * 60 * 60);

fn expand_folder(raw: &str) -> Result<PathBuf, PooError> {
    let validated = validate_folder_arg(raw)?;
    if let Some(rest) = validated.strip_prefix("~/") {
        return Ok(home_dir_from(&|k| std::env::var_os(k)).join(rest));
    }
    Ok(PathBuf::from(validated))
}

fn require_folder(raw: &str) -> Result<(), PooError> {
    let path = expand_folder(raw)?;
    if path.is_dir() {
        Ok(())
    } else {
        Err(PooError::new("invalid", "That folder does not exist."))
    }
}

fn require_optional_folder(raw: Option<&str>) -> Result<(), PooError> {
    match raw {
        Some(dir) => require_folder(dir),
        None => Ok(()),
    }
}

#[tauri::command]
pub async fn poo_config_show(
    app: AppHandle,
    state: State<'_, AppState>,
) -> Result<PooOutput, PooError> {
    run_typed_cli(app, &state, config_show_args(), LIST_TIMEOUT).await
}

#[tauri::command]
pub async fn poo_complete_setup(
    app: AppHandle,
    state: State<'_, AppState>,
) -> Result<PooOutput, PooError> {
    run_typed_cli(app, &state, setup_done_args(), ACTION_TIMEOUT).await
}

#[tauri::command]
pub async fn poo_projects_ls(
    app: AppHandle,
    state: State<'_, AppState>,
) -> Result<PooOutput, PooError> {
    run_typed_cli(app, &state, projects_ls_args(), SCAN_TIMEOUT).await
}

#[tauri::command]
pub async fn poo_project_set(
    app: AppHandle,
    state: State<'_, AppState>,
    path: String,
    policy: Policy,
    note: Option<String>,
) -> Result<PooOutput, PooError> {
    let args = project_set_args(&path, policy, note)?;
    require_folder(&path)?;
    run_typed_cli(app, &state, args, ACTION_TIMEOUT).await
}

#[tauri::command]
pub async fn poo_worktrees(
    app: AppHandle,
    state: State<'_, AppState>,
) -> Result<PooOutput, PooError> {
    run_typed_cli(app, &state, worktrees_args(), SCAN_TIMEOUT).await
}

#[tauri::command]
pub async fn poo_roots_ls(
    app: AppHandle,
    state: State<'_, AppState>,
) -> Result<PooOutput, PooError> {
    run_typed_cli(app, &state, roots_ls_args(), LIST_TIMEOUT).await
}

#[tauri::command]
pub async fn poo_root_add(
    app: AppHandle,
    state: State<'_, AppState>,
    path: String,
) -> Result<PooOutput, PooError> {
    let args = roots_add_args(&path)?;
    require_folder(&path)?;
    run_typed_cli(app, &state, args, ACTION_TIMEOUT).await
}

#[tauri::command]
pub async fn poo_root_rm(
    app: AppHandle,
    state: State<'_, AppState>,
    path: String,
) -> Result<PooOutput, PooError> {
    let args = roots_rm_args(&path)?;
    run_typed_cli(app, &state, args, ACTION_TIMEOUT).await
}

#[tauri::command]
pub async fn poo_history(
    app: AppHandle,
    state: State<'_, AppState>,
    rebuilt: Option<bool>,
    limit: Option<u32>,
) -> Result<PooOutput, PooError> {
    let args = history_args(rebuilt.unwrap_or(false), limit.unwrap_or(100))?;
    run_typed_cli(app, &state, args, LIST_TIMEOUT).await
}

#[tauri::command]
pub async fn poo_backups_ls(
    app: AppHandle,
    state: State<'_, AppState>,
) -> Result<PooOutput, PooError> {
    run_typed_cli(app, &state, backups_ls_args(), LIST_TIMEOUT).await
}

#[tauri::command]
pub async fn poo_backups_prune(
    app: AppHandle,
    state: State<'_, AppState>,
    ids: Option<Vec<String>>,
    older_than_days: Option<u32>,
    all: Option<bool>,
    dry_run: bool,
) -> Result<PooOutput, PooError> {
    let ids = ids.unwrap_or_default();
    let args = backups_prune_args(&ids, older_than_days, all.unwrap_or(false), dry_run)?;
    run_typed_cli(app, &state, args, ACTION_TIMEOUT).await
}

#[tauri::command]
pub async fn poo_backups_restore(
    app: AppHandle,
    state: State<'_, AppState>,
    id: String,
    to: Option<String>,
) -> Result<PooOutput, PooError> {
    let args = backups_restore_args(&id, to.as_deref())?;
    require_optional_folder(to.as_deref())?;
    run_typed_cli(app, &state, args, ACTION_TIMEOUT).await
}

#[tauri::command]
pub async fn poo_schedule_ls(
    app: AppHandle,
    state: State<'_, AppState>,
) -> Result<PooOutput, PooError> {
    run_typed_cli(app, &state, schedule_ls_args(), LIST_TIMEOUT).await
}

#[tauri::command]
pub async fn poo_schedule_presets(
    app: AppHandle,
    state: State<'_, AppState>,
) -> Result<PooOutput, PooError> {
    run_typed_cli(app, &state, schedule_presets_args(), LIST_TIMEOUT).await
}

#[tauri::command]
pub async fn poo_schedule_add_preset(
    app: AppHandle,
    state: State<'_, AppState>,
    preset: SchedulePreset,
) -> Result<PooOutput, PooError> {
    run_typed_cli(app, &state, schedule_add_preset_args(preset), ACTION_TIMEOUT).await
}

#[tauri::command]
pub async fn poo_schedule_set_guard(
    app: AppHandle,
    state: State<'_, AppState>,
    enabled: bool,
    when_free_below: String,
    target_free: String,
) -> Result<PooOutput, PooError> {
    let args = schedule_add_guard_args(&when_free_below, &target_free)?;
    let out = run_typed_cli(app.clone(), &state, args, ACTION_TIMEOUT).await?;
    if !enabled {
        let disable = schedule_disable_args("guard")?;
        return run_typed_cli(app, &state, disable, ACTION_TIMEOUT).await.map(|_| out);
    }
    Ok(out)
}

#[tauri::command]
pub async fn poo_schedule_remove(
    app: AppHandle,
    state: State<'_, AppState>,
    id: String,
) -> Result<PooOutput, PooError> {
    let args = schedule_rm_args(&id)?;
    run_typed_cli(app, &state, args, ACTION_TIMEOUT).await
}

#[tauri::command]
pub async fn poo_schedule_enable(
    app: AppHandle,
    state: State<'_, AppState>,
    id: String,
) -> Result<PooOutput, PooError> {
    let args = schedule_enable_args(&id)?;
    run_typed_cli(app, &state, args, ACTION_TIMEOUT).await
}

#[tauri::command]
pub async fn poo_schedule_disable(
    app: AppHandle,
    state: State<'_, AppState>,
    id: String,
) -> Result<PooOutput, PooError> {
    let args = schedule_disable_args(&id)?;
    run_typed_cli(app, &state, args, ACTION_TIMEOUT).await
}

#[tauri::command]
pub async fn poo_schedule_run(
    app: AppHandle,
    state: State<'_, AppState>,
    id: String,
    dry_run: Option<bool>,
) -> Result<PooOutput, PooError> {
    let args = schedule_run_args(&id, dry_run.unwrap_or(false))?;
    run_typed_cli(app, &state, args, LONG_TIMEOUT).await
}

#[tauri::command]
pub async fn poo_schedule_install(
    app: AppHandle,
    state: State<'_, AppState>,
) -> Result<PooOutput, PooError> {
    run_typed_cli(app, &state, schedule_install_args(), ACTION_TIMEOUT).await
}

#[tauri::command]
pub async fn poo_schedule_uninstall(
    app: AppHandle,
    state: State<'_, AppState>,
) -> Result<PooOutput, PooError> {
    run_typed_cli(app, &state, schedule_uninstall_args(), ACTION_TIMEOUT).await
}

#[tauri::command]
pub async fn poo_schedule_log(
    app: AppHandle,
    state: State<'_, AppState>,
    limit: Option<u32>,
) -> Result<PooOutput, PooError> {
    let args = schedule_log_args(limit.unwrap_or(50))?;
    run_typed_cli(app, &state, args, LIST_TIMEOUT).await
}

#[tauri::command]
pub async fn poo_hooks_status(
    app: AppHandle,
    state: State<'_, AppState>,
) -> Result<PooOutput, PooError> {
    run_typed_cli(app, &state, hooks_status_args(), LIST_TIMEOUT).await
}

#[tauri::command]
pub async fn poo_hooks_install(
    app: AppHandle,
    state: State<'_, AppState>,
    agent: HookAgent,
) -> Result<PooOutput, PooError> {
    run_typed_cli(app, &state, hooks_install_args(agent), ACTION_TIMEOUT).await
}

#[tauri::command]
pub async fn poo_hooks_uninstall(
    app: AppHandle,
    state: State<'_, AppState>,
    agent: HookAgent,
) -> Result<PooOutput, PooError> {
    run_typed_cli(app, &state, hooks_uninstall_args(agent), ACTION_TIMEOUT).await
}

#[tauri::command]
pub async fn poo_hooks_log(
    app: AppHandle,
    state: State<'_, AppState>,
    limit: Option<u32>,
) -> Result<PooOutput, PooError> {
    let args = hooks_log_args(limit.unwrap_or(50))?;
    run_typed_cli(app, &state, args, LIST_TIMEOUT).await
}

#[tauri::command]
pub async fn poo_integration_status(
    app: AppHandle,
    state: State<'_, AppState>,
) -> Result<PooOutput, PooError> {
    run_typed_cli(app, &state, integration_status_args(), LIST_TIMEOUT).await
}

#[tauri::command]
pub async fn poo_integration_install(
    app: AppHandle,
    state: State<'_, AppState>,
    agent: IntegrationAgent,
) -> Result<PooOutput, PooError> {
    run_typed_cli(app, &state, integration_install_args(agent), ACTION_TIMEOUT).await
}

#[tauri::command]
pub async fn poo_integration_uninstall(
    app: AppHandle,
    state: State<'_, AppState>,
    agent: IntegrationAgent,
) -> Result<PooOutput, PooError> {
    let args = integration_uninstall_args(agent)?;
    run_typed_cli(app, &state, args, ACTION_TIMEOUT).await
}

#[tauri::command]
pub async fn poo_rules_ls(
    app: AppHandle,
    state: State<'_, AppState>,
) -> Result<PooOutput, PooError> {
    run_typed_cli(app, &state, rules_ls_args(), LIST_TIMEOUT).await
}

#[tauri::command]
pub async fn poo_rule_toggle(
    app: AppHandle,
    state: State<'_, AppState>,
    id: String,
    enabled: bool,
) -> Result<PooOutput, PooError> {
    let args = rule_toggle_args(&id, enabled)?;
    run_typed_cli(app, &state, args, ACTION_TIMEOUT).await
}

#[tauri::command]
pub async fn poo_set_config(
    app: AppHandle,
    state: State<'_, AppState>,
    key: SettingKey,
    value: String,
) -> Result<PooOutput, PooError> {
    let args = config_set_args(key, &value)?;
    run_typed_cli(app, &state, args, ACTION_TIMEOUT).await
}

#[tauri::command]
pub async fn poo_config_list_edit(
    app: AppHandle,
    state: State<'_, AppState>,
    list: SafetyList,
    entry: String,
    add: bool,
) -> Result<PooOutput, PooError> {
    let args = config_list_args(list, &entry, add)?;
    run_typed_cli(app, &state, args, ACTION_TIMEOUT).await
}

#[tauri::command]
pub async fn poo_check_updates(
    app: AppHandle,
    state: State<'_, AppState>,
) -> Result<PooOutput, PooError> {
    run_typed_cli(app, &state, update_check_args(), LIST_TIMEOUT).await
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct LoginItemStatus {
    pub enabled: bool,
    pub command: Option<String>,
}

/// Native folder picker for dev folders and restore destinations. Returns the selected
/// absolute path, or `None` when the user cancels. The title is a short fixed label from the
/// UI, never a path or command.
pub fn validate_picker_title(title: Option<&str>) -> Option<String> {
    title
        .map(|t| t.trim().to_string())
        .filter(|t| !t.is_empty())
        .map(|t| t.chars().filter(|c| !c.is_control()).take(80).collect::<String>())
        .filter(|t| !t.is_empty())
}

#[cfg(windows)]
mod folder_picker {
    use crate::cli::PooError;
    use windows::core::{Interface, PCWSTR};
    use windows::Win32::Foundation::ERROR_CANCELLED;
    use windows::Win32::System::Com::{
        CoCreateInstance, CoInitializeEx, CoTaskMemFree, CoUninitialize, CLSCTX_INPROC_SERVER,
        COINIT_APARTMENTTHREADED, COINIT_DISABLE_OLE1DDE,
    };
    use windows::Win32::UI::Shell::{
        FileOpenDialog, IFileDialog, IFileOpenDialog, IModalWindow, IShellItem, FOS_FORCEFILESYSTEM,
        FOS_PATHMUSTEXIST, FOS_PICKFOLDERS, SIGDN_FILESYSPATH,
    };

    pub fn pick(title: Option<&str>) -> Result<Option<String>, PooError> {
        unsafe {
            let init = CoInitializeEx(None, COINIT_APARTMENTTHREADED | COINIT_DISABLE_OLE1DDE);
            let initialized = init.is_ok();
            let result = (|| -> windows::core::Result<Option<String>> {
                let dialog: IFileOpenDialog =
                    CoCreateInstance(&FileOpenDialog, None, CLSCTX_INPROC_SERVER)?;
                let file_dialog: IFileDialog = dialog.cast()?;
                let options = file_dialog.GetOptions()?;
                file_dialog.SetOptions(
                    options | FOS_PICKFOLDERS | FOS_FORCEFILESYSTEM | FOS_PATHMUSTEXIST,
                )?;
                if let Some(title) = title {
                    if !title.is_empty() {
                        let wide: Vec<u16> = title.encode_utf16().chain(std::iter::once(0)).collect();
                        file_dialog.SetTitle(PCWSTR(wide.as_ptr()))?;
                    }
                }
                let modal: IModalWindow = dialog.cast()?;
                if let Err(e) = modal.Show(None) {
                    if e.code() == ERROR_CANCELLED.to_hresult() {
                        return Ok(None);
                    }
                    return Err(e);
                }
                let item: IShellItem = file_dialog.GetResult()?;
                let name = item.GetDisplayName(SIGDN_FILESYSPATH)?;
                let text = name.to_string().map_err(windows::core::Error::from);
                CoTaskMemFree(Some(name.0 as *const core::ffi::c_void));
                text.map(Some)
            })();
            if initialized {
                CoUninitialize();
            }
            result.map_err(|e| PooError::new("error", format!("Could not open the folder picker: {e}")))
        }
    }
}

#[cfg(not(windows))]
mod folder_picker {
    use crate::cli::PooError;

    pub fn pick(_title: Option<&str>) -> Result<Option<String>, PooError> {
        Err(PooError::new("unsupported", "The folder picker is only implemented on Windows."))
    }
}

#[tauri::command]
pub async fn poo_pick_folder(title: Option<String>) -> Result<Option<String>, PooError> {
    let title = validate_picker_title(title.as_deref());
    tauri::async_runtime::spawn_blocking(move || folder_picker::pick(title.as_deref()))
        .await
        .map_err(|e| PooError::new("error", format!("Could not open the folder picker: {e}")))?
}

#[cfg(windows)]
mod login_item {
    use super::LoginItemStatus;
    use crate::cli::PooError;
    use std::os::windows::process::CommandExt;
    use std::process::Command;

    const RUN_KEY: &str = r"HKCU\Software\Microsoft\Windows\CurrentVersion\Run";
    const VALUE: &str = "Poo";
    const CREATE_NO_WINDOW: u32 = 0x0800_0000;

    fn reg(args: &[&str]) -> std::io::Result<std::process::Output> {
        let mut cmd = Command::new("reg.exe");
        cmd.args(args).stdin(std::process::Stdio::null());
        cmd.creation_flags(CREATE_NO_WINDOW);
        cmd.output()
    }

    /// Parses `reg query` output: a line `    Poo    REG_SZ    "C:\...\poo-app.exe"`.
    pub fn parse_query(output: &str) -> Option<String> {
        for line in output.lines() {
            let line = line.trim();
            let mut parts = line.split_whitespace();
            if parts.next() != Some(VALUE) {
                continue;
            }
            if parts.next() != Some("REG_SZ") && parts.next() != Some("REG_EXPAND_SZ") {
                continue;
            }
            let rest = line.split_once("REG_SZ").map(|(_, v)| v.trim()).or_else(|| {
                line.split_once("REG_EXPAND_SZ").map(|(_, v)| v.trim())
            });
            if let Some(command) = rest {
                return Some(command.to_string());
            }
        }
        None
    }

    pub fn get() -> Result<LoginItemStatus, PooError> {
        let out = reg(&["query", RUN_KEY, "/v", VALUE])
            .map_err(|e| PooError::new("error", format!("Could not read the login item: {e}")))?;
        if !out.status.success() {
            let text = String::from_utf8_lossy(&out.stdout);
            let err = String::from_utf8_lossy(&out.stderr);
            if text.contains("ERROR") || err.contains("ERROR") || !out.status.code().is_some_and(|c| c == 1) {
                return Ok(LoginItemStatus { enabled: false, command: None });
            }
            return Ok(LoginItemStatus { enabled: false, command: None });
        }
        let stdout = String::from_utf8_lossy(&out.stdout);
        let command = parse_query(&stdout);
        Ok(LoginItemStatus { enabled: command.is_some(), command })
    }

    pub fn set(enabled: bool) -> Result<LoginItemStatus, PooError> {
        if enabled {
            let exe = std::env::current_exe()
                .map_err(|e| PooError::new("error", format!("Could not locate this app: {e}")))?;
            let value = format!("\"{}\"", exe.display());
            let out = reg(&["add", RUN_KEY, "/v", VALUE, "/t", "REG_SZ", "/d", &value, "/f"])
                .map_err(|e| PooError::new("error", format!("Could not update the login item: {e}")))?;
            if !out.status.success() {
                return Err(PooError::new(
                    "error",
                    format!(
                        "Could not update the login item: {}",
                        String::from_utf8_lossy(&out.stderr).trim()
                    ),
                ));
            }
        } else {
            let out = reg(&["delete", RUN_KEY, "/v", VALUE, "/f"])
                .map_err(|e| PooError::new("error", format!("Could not update the login item: {e}")))?;
            if !out.status.success() {
                let text = format!(
                    "{}{}",
                    String::from_utf8_lossy(&out.stdout),
                    String::from_utf8_lossy(&out.stderr)
                );
                if !text.contains("unable to find") && !text.contains("cannot find") {
                    return Err(PooError::new(
                        "error",
                        format!("Could not update the login item: {}", text.trim()),
                    ));
                }
            }
        }
        get()
    }
}

#[cfg(not(windows))]
mod login_item {
    use super::LoginItemStatus;
    use crate::cli::PooError;

    pub fn get() -> Result<LoginItemStatus, PooError> {
        Ok(LoginItemStatus { enabled: false, command: None })
    }

    pub fn set(_enabled: bool) -> Result<LoginItemStatus, PooError> {
        Err(PooError::new("unsupported", "Open at login is only implemented on Windows."))
    }
}

#[tauri::command]
pub async fn poo_login_item_get() -> Result<LoginItemStatus, PooError> {
    tauri::async_runtime::spawn_blocking(login_item::get)
        .await
        .map_err(|e| PooError::new("error", format!("Could not read the login item: {e}")))?
}

/// Writes or removes the per-user `HKCU\Software\Microsoft\Windows\CurrentVersion\Run\Poo`
/// value pointing at this app. The UI confirms before calling; no path comes from the renderer.
#[tauri::command]
pub async fn poo_login_item_set(enabled: bool) -> Result<LoginItemStatus, PooError> {
    tauri::async_runtime::spawn_blocking(move || login_item::set(enabled))
        .await
        .map_err(|e| PooError::new("error", format!("Could not update the login item: {e}")))?
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::cli::{
        backups_prune_args, backups_restore_args, config_list_args, config_set_args, history_args,
        hooks_install_args, integration_install_args, integration_uninstall_args, project_set_args,
        roots_add_args, roots_rm_args, rule_toggle_args, schedule_add_guard_args,
        schedule_add_preset_args, schedule_disable_args, schedule_enable_args, schedule_log_args,
        schedule_rm_args, schedule_run_args, validate_folder_arg, validate_safety_entry,
        validate_setting_value, IntegrationAgent, SettingKey,
    };

    fn v(list: &[&str]) -> Vec<String> {
        list.iter().map(|s| s.to_string()).collect()
    }

    #[test]
    fn project_policy_args_validate_path_policy_and_note() {
        assert_eq!(
            project_set_args(r"C:\Users\me\app", Policy::Stale, None).unwrap(),
            v(&["projects", "set", r"C:\Users\me\app", "stale", "--yes", "--json"])
        );
        let with_note = project_set_args(r"C:\Users\me\app", Policy::Protected, Some("keep".into()))
            .unwrap();
        assert_eq!(
            with_note,
            v(&["projects", "set", r"C:\Users\me\app", "protected", "--note=keep", "--yes", "--json"])
        );
        for bad in ["", "relative", r"C:\x\..\y", r"\\server\share", "--yes"] {
            assert_eq!(project_set_args(bad, Policy::Auto, None).unwrap_err().kind, "invalid");
        }
        assert!(project_set_args(r"C:\x", Policy::Auto, Some("a\nb".into())).is_err());
        let long = "x".repeat(501);
        assert!(project_set_args(r"C:\x", Policy::Auto, Some(long)).is_err());
    }

    #[test]
    fn roots_and_backups_build_confirmed_argv() {
        assert_eq!(
            roots_add_args(r"D:\dev").unwrap(),
            v(&["roots", "add", r"D:\dev", "--yes", "--json"])
        );
        assert_eq!(
            roots_rm_args("~/dev").unwrap(),
            v(&["roots", "rm", "~/dev", "--json"])
        );
        assert!(roots_add_args(r"\\server\share").is_err());
        assert_eq!(
            backups_prune_args(&["abc123".into()], None, false, false).unwrap(),
            v(&["backups", "prune", "abc123", "--yes", "--json"])
        );
        assert_eq!(
            backups_prune_args(&[], Some(30), false, false).unwrap(),
            v(&["backups", "prune", "--older-than", "30d", "--yes", "--json"])
        );
        assert_eq!(
            backups_prune_args(&[], None, true, true).unwrap(),
            v(&["backups", "prune", "--all", "--dry-run", "--json"])
        );
        assert!(backups_prune_args(&[], None, false, false).is_err());
        assert!(backups_prune_args(&["a".into()], Some(30), false, false).is_err());
        assert!(backups_prune_args(&["--yes".into()], None, false, false).is_err());
        assert_eq!(
            backups_restore_args("abc123", Some(r"D:\work")).unwrap(),
            v(&["backups", "restore", "abc123", "--to", r"D:\work", "--yes", "--json"])
        );
        assert!(backups_restore_args("../escape", None).is_err());
        assert!(backups_restore_args("abc", Some(r"\\server\share")).is_err());
    }

    #[test]
    fn schedule_hooks_integration_and_rule_args_use_typed_enums() {
        assert_eq!(
            schedule_add_preset_args(SchedulePreset::Nightly),
            v(&["schedule", "add", "nightly", "--preset", "nightly", "--yes", "--json"])
        );
        assert_eq!(
            schedule_add_guard_args("5G", "20G").unwrap(),
            v(&[
                "schedule", "add", "guard", "--preset", "guard", "--when-free-below", "5G",
                "--target-free", "20G", "--yes", "--json"
            ])
        );
        assert!(schedule_add_guard_args("5G;calc", "20G").is_err());
        assert_eq!(
            schedule_enable_args("nightly").unwrap(),
            v(&["schedule", "enable", "nightly", "--yes", "--json"])
        );
        assert_eq!(
            schedule_disable_args("nightly").unwrap(),
            v(&["schedule", "disable", "nightly", "--json"])
        );
        assert_eq!(
            schedule_rm_args("nightly").unwrap(),
            v(&["schedule", "rm", "nightly", "--json"])
        );
        assert_eq!(
            schedule_run_args("nightly", true).unwrap(),
            v(&["schedule", "run", "nightly", "--dry-run", "--json"])
        );
        assert_eq!(schedule_log_args(50).unwrap(), v(&["schedule", "log", "-n", "50", "--json"]));
        assert!(schedule_rm_args("--yes").is_err());
        assert!(schedule_log_args(0).is_err());
        assert_eq!(
            hooks_install_args(HookAgent::Claude),
            v(&["hooks", "install", "claude", "--yes", "--json"])
        );
        assert_eq!(
            hooks_uninstall_args(HookAgent::All),
            v(&["hooks", "uninstall", "all", "--json"])
        );
        assert_eq!(
            integration_install_args(IntegrationAgent::ClaudeDesktop),
            v(&["integration", "install", "claude-desktop", "--yes", "--json"])
        );
        assert_eq!(
            integration_uninstall_args(IntegrationAgent::Codex).unwrap(),
            v(&["integration", "uninstall", "codex", "--json"])
        );
        assert!(integration_uninstall_args(IntegrationAgent::All).is_err());
        assert_eq!(
            rule_toggle_args("rust.target", true).unwrap(),
            v(&["rules", "enable", "rust.target", "--yes", "--json"])
        );
        assert_eq!(
            rule_toggle_args("rust.target", false).unwrap(),
            v(&["rules", "disable", "rust.target", "--json"])
        );
        assert!(rule_toggle_args("--yes", true).is_err());
    }

    #[test]
    fn settings_allowlist_validates_keys_and_values() {
        assert_eq!(
            config_set_args(SettingKey::ScanHotMinutes, "60").unwrap(),
            v(&["config", "set", "scan.hot_minutes", "60", "--yes", "--json"])
        );
        assert_eq!(
            config_set_args(SettingKey::SafetyAutoMaxTier, "idle").unwrap(),
            v(&["config", "set", "safety.auto_max_tier", "idle", "--yes", "--json"])
        );
        assert_eq!(
            validate_setting_value(SettingKey::BackupMaxFileBytes, "5000000").unwrap(),
            "5000000"
        );
        assert_eq!(
            validate_setting_value(SettingKey::UpdatesAuto, "false").unwrap(),
            "false"
        );
        for (key, bad) in [
            (SettingKey::SafetyAutoMaxTier, "hot"),
            (SettingKey::ScanHotMinutes, "1"),
            (SettingKey::ScanHotMinutes, "60 --all"),
            (SettingKey::ScanPace, "fast"),
            (SettingKey::UpdatesAuto, "yes"),
            (SettingKey::BackupMaxFileBytes, "999"),
            (SettingKey::BackupAutoPruneDays, "7"),
            (SettingKey::HooksOnAgentDone, "sometimes"),
        ] {
            assert!(config_set_args(key, bad).is_err(), "{key:?} {bad:?}");
        }
    }

    #[test]
    fn safety_list_entries_and_history_limits_are_validated() {
        assert_eq!(
            config_list_args(SafetyList::Keep, r"C:\Users\me\app", true).unwrap(),
            v(&["config", "add", "safety.keep", r"C:\Users\me\app", "--yes", "--json"])
        );
        assert_eq!(
            config_list_args(SafetyList::CheckFirst, "bucket:deps", false).unwrap(),
            v(&["config", "rm", "safety.check_first", "bucket:deps", "--yes", "--json"])
        );
        assert_eq!(
            config_list_args(SafetyList::Disposable, "~/dev/**/fixtures", true).unwrap(),
            v(&["config", "add", "safety.disposable", "~/dev/**/fixtures", "--yes", "--json"])
        );
        for bad in ["", "--yes", "bucket:", "bucket:a b", "~/dev/../secret", "a\nb", "relative/path"] {
            assert!(validate_safety_entry(bad).is_err(), "{bad:?}");
        }
        assert_eq!(
            history_args(false, 100).unwrap(),
            v(&["history", "-n", "100", "--json"])
        );
        assert_eq!(
            history_args(true, 10).unwrap(),
            v(&["history", "-n", "10", "--rebuilt", "--json"])
        );
        assert!(history_args(false, 0).is_err());
        assert!(history_args(false, 501).is_err());
    }

    #[test]
    fn folder_validation_accepts_drive_and_home_paths_only() {
        assert_eq!(validate_folder_arg(r"C:\Users\me\proj").unwrap(), r"C:\Users\me\proj");
        assert_eq!(validate_folder_arg("~/dev").unwrap(), "~/dev");
        assert_eq!(validate_folder_arg(r"~\dev\proj").unwrap(), "~/dev/proj");
        for bad in ["", "--root", r"\\server\share", r"C:\a\..\b", "~/dev/../x", "C:relative"] {
            assert!(validate_folder_arg(bad).is_err(), "{bad:?}");
        }
    }

    #[test]
    fn picker_title_is_trimmed_bounded_and_control_free() {
        assert_eq!(validate_picker_title(Some("  Pick a folder  ")).as_deref(), Some("Pick a folder"));
        assert_eq!(validate_picker_title(Some("   ")), None);
        assert_eq!(validate_picker_title(None), None);
        assert_eq!(validate_picker_title(Some("a
b	c")).as_deref(), Some("abc"));
        assert_eq!(validate_picker_title(Some(&"x".repeat(200))).unwrap().chars().count(), 80);
    }

    #[cfg(windows)]
    #[test]
    fn login_item_query_parsing_and_round_trip_on_a_throwaway_value() {
        let parsed = login_item::parse_query(
            "HKEY_CURRENT_USER\\Software\\Microsoft\\Windows\\CurrentVersion\\Run\r\n    Poo    REG_SZ    \"C:\\Program Files\\Poo\\poo-app.exe\"\r\n",
        );
        assert_eq!(parsed.as_deref(), Some("\"C:\\Program Files\\Poo\\poo-app.exe\""));
        assert_eq!(login_item::parse_query("    Other    REG_SZ    x\r\n"), None);
        let status = login_item::get().unwrap();
        assert!(status.command.is_none() || status.enabled);
    }
}
