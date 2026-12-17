//! Typed commands for the remaining app sections: projects, worktrees, backups, history,
//! settings, schedules, hooks, integrations and the Windows login item. Every argv is built
//! in Rust from validated, typed inputs; `--yes` for state-changing requests is added here
//! after the UI's confirmation, never accepted from the renderer.

use crate::cli::{
    backups_ls_args, backups_prune_args, backups_restore_args, config_list_args,
    config_set_batch_args, config_set_args, config_show_args, history_args, hooks_install_args,
    hooks_log_args, hooks_status_args, hooks_uninstall_args, integration_install_args,
    integration_status_args, integration_uninstall_args, project_set_args, projects_ls_args,
    roots_add_args, roots_ls_args, roots_rm_args, rule_toggle_args, rules_ls_args,
    schedule_add_guard_args, schedule_add_preset_args, schedule_disable_args,
    schedule_enable_args, schedule_install_args, schedule_log_args, schedule_ls_args,
    schedule_presets_args, schedule_rm_args, schedule_run_args, schedule_uninstall_args,
    setup_done_args, update_check_args, validate_folder_arg, worktrees_args, HookAgent,
    IntegrationAgent, Policy, PooError, PooOutput, SafetyList, SchedulePreset, SettingKey,
};
use crate::commands::{run_guarded_cli, run_typed_cli, AppState};
use crate::paths::home_dir_from;
use serde::{Deserialize, Serialize};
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
    if !enabled {
        let ls = run_typed_cli(app.clone(), &state, schedule_ls_args(), LIST_TIMEOUT).await?;
        let Some(disable) = guard_disable_args(&ls)? else {
            return Ok(ls);
        };
        return run_typed_cli(app, &state, disable, ACTION_TIMEOUT).await;
    }
    let args = schedule_add_guard_args(&when_free_below, &target_free)?;
    run_typed_cli(app, &state, args, ACTION_TIMEOUT).await
}

fn schedule_list_contains(out: &PooOutput, id: &str) -> Result<bool, PooError> {
    let value = out
        .parsed
        .clone()
        .or_else(|| serde_json::from_str::<serde_json::Value>(out.stdout.trim()).ok())
        .ok_or_else(|| PooError::new("error", "Could not read the schedule list."))?;
    let schedules = value
        .get("schedules")
        .and_then(|v| v.as_array())
        .ok_or_else(|| PooError::new("error", "The schedule list has an unexpected shape."))?;
    Ok(schedules.iter().any(|entry| {
        entry
            .get("schedule")
            .and_then(|s| s.get("id"))
            .and_then(|id| id.as_str())
            == Some(id)
    }))
}

fn guard_disable_args(list: &PooOutput) -> Result<Option<Vec<String>>, PooError> {
    if !schedule_list_contains(list, "guard")? {
        return Ok(None);
    }
    Ok(Some(schedule_disable_args("guard")?))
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
    run_id: Option<String>,
) -> Result<PooOutput, PooError> {
    let args = schedule_run_args(&id, dry_run.unwrap_or(false))?;
    run_guarded_cli(app, &state, args, LONG_TIMEOUT, run_id).await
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

#[derive(Debug, Clone, Deserialize)]
pub struct SettingUpdate {
    pub key: SettingKey,
    pub value: String,
}

#[tauri::command]
pub async fn poo_set_config_batch(
    app: AppHandle,
    state: State<'_, AppState>,
    updates: Vec<SettingUpdate>,
) -> Result<PooOutput, PooError> {
    let pairs: Vec<(SettingKey, String)> =
        updates.into_iter().map(|update| (update.key, update.value)).collect();
    let all_args = config_set_batch_args(&pairs)?;
    let mut last = None;
    for args in all_args {
        last = Some(run_typed_cli(app.clone(), &state, args, ACTION_TIMEOUT).await?);
    }
    last.ok_or_else(|| PooError::new("usage", "No settings to save."))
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

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum LoginItemState {
    Enabled,
    Disabled,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct LoginItemStatus {
    pub state: LoginItemState,
    pub enabled: bool,
    pub command: Option<String>,
}

impl LoginItemStatus {
    fn from_command(command: Option<String>) -> Self {
        match command {
            Some(command) => Self {
                state: LoginItemState::Enabled,
                enabled: true,
                command: Some(command),
            },
            None => Self {
                state: LoginItemState::Disabled,
                enabled: false,
                command: None,
            },
        }
    }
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
    use windows::core::{PCWSTR, PWSTR};
    use windows::Win32::Foundation::LPARAM;
    use windows::Win32::System::Com::{
        CoInitializeEx, CoTaskMemFree, CoUninitialize, COINIT_APARTMENTTHREADED, COINIT_DISABLE_OLE1DDE,
    };
    use windows::Win32::UI::Shell::{
        SHBrowseForFolderW, SHGetPathFromIDListW, BROWSEINFOW, BIF_NEWDIALOGSTYLE, BIF_RETURNONLYFSDIRS,
    };

    pub fn pick(title: Option<&str>) -> Result<Option<String>, PooError> {
        unsafe {
            let init = CoInitializeEx(None, COINIT_APARTMENTTHREADED | COINIT_DISABLE_OLE1DDE);
            let initialized = init.is_ok();
            let title_wide: Option<Vec<u16>> = title
                .filter(|t| !t.is_empty())
                .map(|t| t.encode_utf16().chain(std::iter::once(0)).collect());
            let mut display = [0u16; 260];
            let bi = BROWSEINFOW {
                hwndOwner: Default::default(),
                pidlRoot: std::ptr::null_mut(),
                pszDisplayName: PWSTR(display.as_mut_ptr()),
                lpszTitle: title_wide.as_ref().map_or(PCWSTR::null(), |w| PCWSTR(w.as_ptr())),
                ulFlags: BIF_RETURNONLYFSDIRS | BIF_NEWDIALOGSTYLE,
                lpfn: None,
                lParam: LPARAM(0),
                iImage: 0,
            };
            let pidl = SHBrowseForFolderW(&bi);
            let result = if pidl.is_null() {
                Ok(None)
            } else {
                let mut path = [0u16; 260];
                let ok = SHGetPathFromIDListW(pidl, &mut path);
                CoTaskMemFree(Some(pidl as *const core::ffi::c_void));
                if ok.as_bool() {
                    let end = path.iter().position(|c| *c == 0).unwrap_or(path.len());
                    let text = String::from_utf16_lossy(&path[..end]);
                    crate::commands::validate_open_path(&text)
                        .map(|p| Some(p.display().to_string()))
                        .map_err(|_| PooError::new("error", "Could not open the folder picker: that folder has no filesystem path."))
                } else {
                    Err(PooError::new("error", "Could not open the folder picker: that folder has no filesystem path."))
                }
            };
            drop(title_wide);
            if initialized {
                CoUninitialize();
            }
            result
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

#[derive(Debug, Clone, Serialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct TerminalCliStatus {
    pub state: String,
    pub path: Option<String>,
}

#[cfg(windows)]
mod terminal_cli {
    use super::{PooError, TerminalCliStatus};
    use std::ffi::{OsStr, OsString};
    use std::path::{Path, PathBuf};
    use windows::core::PCWSTR;
    use windows::Win32::Foundation::{
        ERROR_FILE_NOT_FOUND, ERROR_PATH_NOT_FOUND, ERROR_SUCCESS, LPARAM, WPARAM,
    };
    use windows::Win32::System::Registry::{
        RegCloseKey, RegOpenKeyExW, RegQueryValueExW, RegSetValueExW, HKEY, HKEY_CURRENT_USER,
        KEY_QUERY_VALUE, KEY_SET_VALUE, REG_EXPAND_SZ, REG_VALUE_TYPE,
    };
    use windows::Win32::UI::WindowsAndMessaging::{
        SendMessageTimeoutW, HWND_BROADCAST, SMTO_ABORTIFHUNG, WM_SETTINGCHANGE,
    };

    const ENV_KEY: &str = "Environment";
    const PATH_VALUE: &str = "Path";
    const POO_NAMES: [&str; 3] = ["poo.exe", "poo.cmd", "poo.bat"];

    #[cfg(test)]
    thread_local! {
        static TEST_ENV: std::cell::RefCell<Option<(String, String, OsString)>> = std::cell::RefCell::new(None);
    }

    fn env_location() -> (String, String) {
        #[cfg(test)]
        if let Some((key, value, _)) = TEST_ENV.with(|cell| cell.borrow().clone()) {
            return (key, value);
        }
        (ENV_KEY.to_string(), PATH_VALUE.to_string())
    }

    fn process_path() -> OsString {
        #[cfg(test)]
        if let Some((_, _, path)) = TEST_ENV.with(|cell| cell.borrow().clone()) {
            return path;
        }
        std::env::var_os("PATH").unwrap_or_default()
    }

    fn wide(text: &str) -> Vec<u16> {
        text.encode_utf16().chain(std::iter::once(0)).collect()
    }

    fn registry_error(action: &str, status: windows::Win32::Foundation::WIN32_ERROR) -> PooError {
        PooError::new(
            "error",
            format!("Could not {action} the user PATH (Win32 error 0x{:08X}).", status.0),
        )
    }

    fn read_path_value(
        subkey: &str,
        value: &str,
    ) -> Result<Option<(String, REG_VALUE_TYPE)>, PooError> {
        let subkey_w = wide(subkey);
        let value_w = wide(value);
        let mut hkey = HKEY::default();
        let status = unsafe {
            RegOpenKeyExW(
                HKEY_CURRENT_USER,
                PCWSTR(subkey_w.as_ptr()),
                None,
                KEY_QUERY_VALUE,
                &mut hkey,
            )
        };
        if status == ERROR_FILE_NOT_FOUND || status == ERROR_PATH_NOT_FOUND {
            return Ok(None);
        }
        if status != ERROR_SUCCESS {
            return Err(registry_error("read", status));
        }
        let mut kind = REG_VALUE_TYPE::default();
        let mut size = 0u32;
        let status = unsafe {
            RegQueryValueExW(
                hkey,
                PCWSTR(value_w.as_ptr()),
                None,
                Some(&mut kind),
                None,
                Some(&mut size),
            )
        };
        if status == ERROR_FILE_NOT_FOUND || status == ERROR_PATH_NOT_FOUND {
            unsafe {
                let _ = RegCloseKey(hkey);
            }
            return Ok(None);
        }
        if status != ERROR_SUCCESS {
            unsafe {
                let _ = RegCloseKey(hkey);
            }
            return Err(registry_error("read", status));
        }
        let mut buffer = vec![0u8; size as usize];
        let status = unsafe {
            RegQueryValueExW(
                hkey,
                PCWSTR(value_w.as_ptr()),
                None,
                Some(&mut kind),
                Some(buffer.as_mut_ptr()),
                Some(&mut size),
            )
        };
        let closed = unsafe { RegCloseKey(hkey) };
        if status != ERROR_SUCCESS {
            return Err(registry_error("read", status));
        }
        if closed != ERROR_SUCCESS {
            return Err(registry_error("close", closed));
        }
        if kind != windows::Win32::System::Registry::REG_SZ && kind != REG_EXPAND_SZ {
            return Err(PooError::new(
                "error",
                "The user PATH has an unsupported registry value type.",
            ));
        }
        let units: Vec<u16> = buffer
            .chunks_exact(2)
            .map(|b| u16::from_le_bytes([b[0], b[1]]))
            .collect();
        let end = units.iter().position(|&c| c == 0).unwrap_or(units.len());
        Ok(Some((String::from_utf16_lossy(&units[..end]), kind)))
    }

    fn write_path_value(
        subkey: &str,
        value: &str,
        data: &str,
        kind: REG_VALUE_TYPE,
    ) -> Result<(), PooError> {
        let subkey_w = wide(subkey);
        let value_w = wide(value);
        let mut hkey = HKEY::default();
        let status = unsafe {
            RegOpenKeyExW(
                HKEY_CURRENT_USER,
                PCWSTR(subkey_w.as_ptr()),
                None,
                KEY_SET_VALUE,
                &mut hkey,
            )
        };
        if status != ERROR_SUCCESS {
            return Err(registry_error("write", status));
        }
        let data_w: Vec<u16> = data.encode_utf16().chain(std::iter::once(0)).collect();
        let bytes: Vec<u8> = data_w.iter().flat_map(|u| u.to_le_bytes()).collect();
        let status = unsafe {
            RegSetValueExW(
                hkey,
                PCWSTR(value_w.as_ptr()),
                None,
                kind,
                Some(&bytes),
            )
        };
        let closed = unsafe { RegCloseKey(hkey) };
        if status != ERROR_SUCCESS {
            return Err(registry_error("write", status));
        }
        if closed != ERROR_SUCCESS {
            return Err(registry_error("close", closed));
        }
        Ok(())
    }

    #[cfg_attr(test, allow(dead_code))]
    fn broadcast_environment_change() {
        let environment = wide("Environment");
        unsafe {
            let _ = SendMessageTimeoutW(
                HWND_BROADCAST,
                WM_SETTINGCHANGE,
                WPARAM(0),
                LPARAM(environment.as_ptr() as isize),
                SMTO_ABORTIFHUNG,
                1000,
                None,
            );
        }
    }

    fn expand_environment(raw: &str) -> String {
        let mut out = String::new();
        let mut chars = raw.chars().peekable();
        while let Some(ch) = chars.next() {
            if ch != '%' {
                out.push(ch);
                continue;
            }
            let mut name = String::new();
            let mut closed = false;
            while let Some(&next) = chars.peek() {
                chars.next();
                if next == '%' {
                    closed = true;
                    break;
                }
                name.push(next);
            }
            if closed && !name.is_empty() {
                match std::env::var(&name) {
                    Ok(value) => out.push_str(&value),
                    Err(_) => {
                        out.push('%');
                        out.push_str(&name);
                        out.push('%');
                    }
                }
            } else {
                out.push('%');
                out.push_str(&name);
                if closed {
                    out.push('%');
                }
            }
        }
        out
    }

    fn native_path(path: &str) -> String {
        let raw = path.trim();
        if let Some(rest) = raw.strip_prefix(r"\\?\UNC\") {
            format!(r"\\{rest}")
        } else if let Some(rest) = raw.strip_prefix(r"\\?\") {
            rest.to_string()
        } else {
            raw.to_string()
        }
    }

    fn comparable(path: &str) -> String {
        let trimmed = path.trim().trim_matches('"');
        native_path(trimmed)
            .trim_end_matches(['\\', '/'])
            .replace('/', "\\")
            .to_lowercase()
    }

    pub fn path_has_dir(raw_path: &str, dir: &Path) -> bool {
        let target = comparable(&dir.display().to_string());
        raw_path.split(';').any(|entry| comparable(&expand_environment(entry)) == target)
    }

    pub fn append_user_path(raw_path: &str, dir: &Path) -> String {
        if path_has_dir(raw_path, dir) {
            return raw_path.to_string();
        }
        let entry = native_path(&dir.display().to_string());
        let trimmed = raw_path.trim_end();
        if trimmed.is_empty() {
            entry
        } else if trimmed.ends_with(';') {
            format!("{trimmed}{entry}")
        } else {
            format!("{trimmed};{entry}")
        }
    }

    fn find_poo(search_path: &OsStr, exists: &dyn Fn(&Path) -> bool) -> Option<PathBuf> {
        for dir in std::env::split_paths(search_path) {
            let dir_text = dir.to_string_lossy();
            let dir_text = dir_text.trim().trim_matches('"');
            if dir_text.is_empty() {
                continue;
            }
            for name in POO_NAMES {
                let candidate = Path::new(dir_text).join(name);
                if exists(&candidate) {
                    return Some(candidate);
                }
            }
        }
        None
    }

    pub fn status_with(
        bundled: Option<&Path>,
        search_path: &OsStr,
        exists: &dyn Fn(&Path) -> bool,
    ) -> TerminalCliStatus {
        let found = find_poo(search_path, exists);
        match (found, bundled) {
            (Some(found), Some(bundled))
                if comparable(&found.display().to_string())
                    == comparable(&bundled.display().to_string()) =>
            {
                TerminalCliStatus {
                    state: "installed".into(),
                    path: Some(native_path(&bundled.display().to_string())),
                }
            }
            (Some(found), _) => TerminalCliStatus {
                state: "separate".into(),
                path: Some(native_path(&found.display().to_string())),
            },
            (None, Some(bundled)) => TerminalCliStatus {
                state: "not_installed".into(),
                path: Some(native_path(&bundled.display().to_string())),
            },
            (None, None) => TerminalCliStatus {
                state: "unavailable".into(),
                path: None,
            },
        }
    }

    fn combined_search_path(process_path: &OsStr, user_path: &str) -> OsString {
        let mut combined = process_path.to_os_string();
        if !user_path.is_empty() {
            if !combined.is_empty() {
                combined.push(";");
            }
            combined.push(user_path);
        }
        combined
    }

    pub fn status(bundled: Option<&Path>) -> Result<TerminalCliStatus, PooError> {
        let process_path = process_path();
        let (key, value) = env_location();
        let raw_user_path = read_path_value(&key, &value)?
            .map(|(value, _)| value)
            .unwrap_or_default();
        let search = combined_search_path(&process_path, &expand_environment(&raw_user_path));
        Ok(status_with(bundled, &search, &|p| p.is_file()))
    }

    pub fn install(bundled: Option<&Path>) -> Result<TerminalCliStatus, PooError> {
        let Some(bundled) = bundled else {
            return Err(PooError::new("error", "This build has no bundled CLI."));
        };
        let before = status(Some(bundled))?;
        if before.state != "not_installed" {
            return Ok(before);
        }
        let dir = bundled
            .parent()
            .ok_or_else(|| PooError::new("error", "The bundled CLI has no folder."))?;
        let (key, value) = env_location();
        let (raw, kind) = read_path_value(&key, &value)?
            .unwrap_or_else(|| (String::new(), REG_EXPAND_SZ));
        let updated = append_user_path(&raw, dir);
        if updated != raw {
            write_path_value(&key, &value, &updated, kind)?;
            #[cfg(not(test))]
            broadcast_environment_change();
        }
        status(Some(bundled))
    }

    #[cfg(test)]
    mod tests {
        use super::*;
        use std::ffi::OsString;
        use std::path::PathBuf;

        struct RegCleanup {
            reg: PathBuf,
            full_key: String,
        }
        impl Drop for RegCleanup {
            fn drop(&mut self) {
                let _ = super::super::login_item::test_reg(&self.reg, &["delete", &self.full_key, "/f"]);
            }
        }

        struct TestOverride;
        impl Drop for TestOverride {
            fn drop(&mut self) {
                TEST_ENV.with(|cell| *cell.borrow_mut() = None);
            }
        }
        fn use_test_env(key: &str, value: &str, path: &str) -> TestOverride {
            TEST_ENV.with(|cell| {
                *cell.borrow_mut() = Some((key.to_string(), value.to_string(), OsString::from(path)));
            });
            TestOverride
        }

        fn c(path: &str) -> String {
            comparable(path)
        }

        #[test]
        fn status_classifies_the_bundled_cli_and_a_separate_install() {
            let bundled = Path::new(r"C:\Users\me\AppData\Local\Programs\Poo\bin\poo.exe");
            let path = OsString::from(r"C:\Windows;C:\Users\me\AppData\Local\Programs\Poo\bin");
            let installed = status_with(Some(bundled), &path, &|p| {
                c(&p.display().to_string()) == c(&bundled.display().to_string())
            });
            assert_eq!(installed.state, "installed");
            assert_eq!(installed.path.as_deref(), Some(bundled.display().to_string().as_str()));

            let separate = r"C:\Tools\poo-cli\bin\poo.exe";
            let path = OsString::from(r"C:\Tools\poo-cli\bin;C:\Windows");
            let state = status_with(Some(bundled), &path, &|p| {
                c(&p.display().to_string()) == c(separate)
            });
            assert_eq!(state.state, "separate");
            assert_eq!(state.path.as_deref(), Some(separate));

            let none = status_with(Some(bundled), &OsString::from(r"C:\Windows"), &|_| false);
            assert_eq!(none.state, "not_installed");
            assert_eq!(none.path.as_deref(), Some(bundled.display().to_string().as_str()));
        }

        #[test]
        fn missing_bundled_cli_is_unavailable() {
            let state = status_with(None, &OsString::from(r"C:\Windows"), &|_| false);
            assert_eq!(state.state, "unavailable");
            assert_eq!(state.path, None);
        }

        #[test]
        fn append_user_path_is_idempotent_and_preserves_existing_entries() {
            let dir = Path::new(r"C:\Users\me\AppData\Local\Programs\Poo\bin");
            let entry = dir.display().to_string();
            assert_eq!(append_user_path("", dir), entry);
            assert_eq!(
                append_user_path(r"C:\Windows;C:\Tools", dir),
                format!(r"C:\Windows;C:\Tools;{entry}")
            );
            assert_eq!(
                append_user_path(r"C:\Windows\;", dir),
                format!(r"C:\Windows\;{entry}")
            );
            let already = format!(r"C:\Windows;c:\users\me\appdata\local\programs\poo\bin\");
            assert_eq!(append_user_path(&already, dir), already);
            let verbatim = Path::new(r"\\?\C:\Users\me\AppData\Local\Programs\Poo\bin\poo.exe");
            assert_eq!(
                append_user_path(r"C:\Windows", verbatim.parent().unwrap()),
                format!(r"C:\Windows;{entry}")
            );
            let quoted = format!(r#""C:\Windows";"C:\Users\me\AppData\Local\Programs\Poo\bin""#);
            assert_eq!(append_user_path(&quoted, dir), quoted);
        }

        #[test]
        fn registry_path_round_trips_in_a_throwaway_key() {
            let reg = super::super::login_item::test_reg_exe();
            let key = format!(r"Software\poo-test-terminal-cli-{}", std::process::id());
            let full_key = format!(r"HKCU\{key}");
            let _reg_cleanup = RegCleanup { reg: reg.clone(), full_key: full_key.clone() };
            let _ = super::super::login_item::test_reg(&reg, &["delete", &full_key, "/f"]);
            assert!(super::super::login_item::test_reg(&reg, &["add", &full_key, "/f"])
                .unwrap()
                .status
                .success());
            let initial = r"%USERPROFILE%\Tools;D:\Dev";
            assert!(super::super::login_item::test_reg(
                &reg,
                &["add", &full_key, "/v", "Path", "/t", "REG_EXPAND_SZ", "/d", initial, "/f"]
            )
            .unwrap()
            .status
            .success());
            let (value, kind) = read_path_value(&key, "Path").unwrap().unwrap();
            assert_eq!(value, initial);
            assert_eq!(kind, REG_EXPAND_SZ);

            let dir = Path::new(r"C:\Users\me\AppData\Local\Programs\Poo\bin");
            let updated = append_user_path(&value, dir);
            write_path_value(&key, "Path", &updated, kind).unwrap();
            let (round_trip, kind_after) = read_path_value(&key, "Path").unwrap().unwrap();
            assert_eq!(round_trip, updated);
            assert_eq!(kind_after, kind);
        }

        #[test]
        fn expand_environment_expands_known_variables_and_keeps_unknown() {
            std::env::set_var("POO_TEST_EXPAND", "Value");
            let expanded = expand_environment(r"%POO_TEST_EXPAND%\bin;%POO_TEST_MISSING%");
            std::env::remove_var("POO_TEST_EXPAND");
            assert_eq!(expanded, r"Value\bin;%POO_TEST_MISSING%");
        }

        #[test]
        fn install_appends_the_bundled_cli_once_and_reports_installed() {
            let reg = super::super::login_item::test_reg_exe();
            let key = format!(r"Software\poo-test-terminal-install-{}", std::process::id());
            let full_key = format!(r"HKCU\{key}");
            let _reg_cleanup = RegCleanup { reg: reg.clone(), full_key: full_key.clone() };
            let _ = super::super::login_item::test_reg(&reg, &["delete", &full_key, "/f"]);
            assert!(super::super::login_item::test_reg(&reg, &["add", &full_key, "/f"])
                .unwrap()
                .status
                .success());

            let base = std::env::temp_dir().join(format!("poo-terminal-install-{}", std::process::id()));
            let _ = std::fs::remove_dir_all(&base);
            let bin = base.join("bin");
            std::fs::create_dir_all(&bin).unwrap();
            let bundled = bin.join("poo.exe");
            std::fs::write(&bundled, b"MZ").unwrap();
            let _override = use_test_env(&key, "Path", r"C:\Windows");

            let first = install(Some(&bundled)).unwrap();
            assert_eq!(first.state, "installed");
            assert_eq!(first.path.as_deref(), Some(bundled.display().to_string().as_str()));
            let (raw, kind) = read_path_value(&key, "Path").unwrap().unwrap();
            assert_eq!(kind, REG_EXPAND_SZ);
            assert!(path_has_dir(&raw, &bin), "{raw}");

            let second = install(Some(&bundled)).unwrap();
            assert_eq!(second.state, "installed");
            let (raw_after, _) = read_path_value(&key, "Path").unwrap().unwrap();
            assert_eq!(raw_after, raw, "second install must not duplicate the entry");
            let _ = std::fs::remove_dir_all(&base);
        }
    }
}

#[cfg(not(windows))]
mod terminal_cli {
    use super::{PooError, TerminalCliStatus};
    use std::path::Path;

    pub fn status(_bundled: Option<&Path>) -> Result<TerminalCliStatus, PooError> {
        Ok(TerminalCliStatus { state: "unavailable".into(), path: None })
    }

    pub fn install(_bundled: Option<&Path>) -> Result<TerminalCliStatus, PooError> {
        Err(PooError::new("unsupported", "The terminal CLI installer is only implemented on Windows."))
    }
}

#[tauri::command]
pub async fn poo_terminal_cli_status(
    state: State<'_, AppState>,
) -> Result<TerminalCliStatus, PooError> {
    let inner = state.shared();
    tauri::async_runtime::spawn_blocking(move || {
        let bundled = crate::commands::bundled_cli(&inner);
        terminal_cli::status(bundled.as_deref())
    })
    .await
    .map_err(|e| PooError::new("error", format!("Could not read the terminal tool status: {e}")))?
}

#[tauri::command]
pub async fn poo_terminal_cli_install(
    state: State<'_, AppState>,
) -> Result<TerminalCliStatus, PooError> {
    let inner = state.shared();
    tauri::async_runtime::spawn_blocking(move || {
        let bundled = crate::commands::bundled_cli(&inner);
        terminal_cli::install(bundled.as_deref())
    })
    .await
    .map_err(|e| PooError::new("error", format!("Could not install the terminal tool: {e}")))?
}

#[cfg(windows)]
mod login_item {
    use super::LoginItemStatus;
    use crate::cli::PooError;
    use std::ffi::OsString;
    use std::os::windows::ffi::OsStringExt;
    use std::os::windows::process::CommandExt;
    use std::path::{Path, PathBuf};
    use std::process::Command;
    use windows::core::PCWSTR;
    use windows::Win32::Foundation::{
        ERROR_FILE_NOT_FOUND, ERROR_PATH_NOT_FOUND, ERROR_SUCCESS,
    };
    use windows::Win32::System::Registry::{
        RegCloseKey, RegOpenKeyExW, RegQueryValueExW, HKEY, HKEY_CURRENT_USER, KEY_QUERY_VALUE,
        REG_VALUE_TYPE,
    };
    use windows::Win32::System::SystemInformation::GetSystemDirectoryW;

    const RUN_KEY: &str = r"HKCU\Software\Microsoft\Windows\CurrentVersion\Run";
    const VALUE: &str = "Poo";
    const CREATE_NO_WINDOW: u32 = 0x0800_0000;

    fn reg_exe() -> Result<PathBuf, PooError> {
        let mut buffer = vec![0u16; 260];
        loop {
            let len = unsafe { GetSystemDirectoryW(Some(&mut buffer)) } as usize;
            if len == 0 {
                return Err(PooError::new(
                    "error",
                    "Could not locate the Windows system directory for reg.exe.",
                ));
            }
            if len <= buffer.len() {
                let end = buffer.iter().position(|&c| c == 0).unwrap_or(len);
                let dir = PathBuf::from(OsString::from_wide(&buffer[..end]));
                let exe = dir.join("reg.exe");
                if !exe.is_absolute() || !exe.is_file() {
                    return Err(PooError::new(
                        "error",
                        "Could not find reg.exe in the Windows system directory.",
                    ));
                }
                return Ok(exe);
            }
            buffer.resize(len, 0);
        }
    }

    fn reg(reg_exe: &Path, args: &[&str]) -> Result<std::process::Output, PooError> {
        let mut cmd = Command::new(reg_exe);
        cmd.args(args).stdin(std::process::Stdio::null());
        cmd.creation_flags(CREATE_NO_WINDOW);
        cmd.output()
            .map_err(|e| PooError::new("error", format!("Could not start reg.exe: {e}")))
    }

    /// Parses `reg query` output: a line `    Poo    REG_SZ    "C:\...\poo-app.exe"` or
    /// `    Poo    REG_EXPAND_SZ    %LOCALAPPDATA%\Poo\poo-app.exe`.
    pub fn parse_query(output: &str, value: &str) -> Option<String> {
        for line in output.lines() {
            let line = line.trim();
            let Some(rest) = line.strip_prefix(value) else {
                continue;
            };
            if !rest.chars().next().is_some_and(char::is_whitespace) {
                continue;
            }
            let rest = rest.trim_start();
            let mut parts = rest.splitn(2, char::is_whitespace);
            let Some(kind) = parts.next() else {
                continue;
            };
            if kind != "REG_SZ" && kind != "REG_EXPAND_SZ" {
                continue;
            }
            let Some(data) = parts.next() else {
                continue;
            };
            let data = data.trim();
            if !data.is_empty() {
                return Some(data.to_string());
            }
        }
        None
    }

    #[derive(Debug, Clone, Copy, PartialEq, Eq)]
    enum Presence {
        Present,
        Missing,
    }

    fn registry_error(action: &str, status: windows::Win32::Foundation::WIN32_ERROR) -> PooError {
        PooError::new(
            "error",
            format!("Could not {action} the login item (Win32 error 0x{:08X}).", status.0),
        )
    }

    fn value_presence(key: &str, value: &str) -> Result<Presence, PooError> {
        let subkey = key
            .strip_prefix(r"HKCU\")
            .or_else(|| key.strip_prefix(r"HKEY_CURRENT_USER\"))
            .ok_or_else(|| PooError::new("error", "Unsupported registry key for the login item."))?;
        let subkey_w: Vec<u16> = subkey.encode_utf16().chain(std::iter::once(0)).collect();
        let mut hkey = HKEY::default();
        let status = unsafe {
            RegOpenKeyExW(
                HKEY_CURRENT_USER,
                PCWSTR(subkey_w.as_ptr()),
                None,
                KEY_QUERY_VALUE,
                &mut hkey,
            )
        };
        if status == ERROR_FILE_NOT_FOUND || status == ERROR_PATH_NOT_FOUND {
            return Ok(Presence::Missing);
        }
        if status != ERROR_SUCCESS {
            return Err(registry_error("read", status));
        }
        let value_w: Vec<u16> = value.encode_utf16().chain(std::iter::once(0)).collect();
        let mut kind = REG_VALUE_TYPE::default();
        let mut size = 0u32;
        let status = unsafe {
            RegQueryValueExW(
                hkey,
                PCWSTR(value_w.as_ptr()),
                None,
                Some(&mut kind),
                None,
                Some(&mut size),
            )
        };
        let closed = unsafe { RegCloseKey(hkey) };
        if closed != ERROR_SUCCESS {
            return Err(registry_error("close", closed));
        }
        if status == ERROR_FILE_NOT_FOUND || status == ERROR_PATH_NOT_FOUND {
            return Ok(Presence::Missing);
        }
        if status != ERROR_SUCCESS {
            return Err(registry_error("read", status));
        }
        Ok(Presence::Present)
    }

    fn query(reg_exe: &Path, key: &str, value: &str) -> Result<Option<String>, PooError> {
        let out = reg(reg_exe, &["query", key, "/v", value])?;
        if out.status.success() {
            let stdout = String::from_utf8_lossy(&out.stdout);
            if let Some(command) = parse_query(&stdout, value) {
                return Ok(Some(command));
            }
            return match value_presence(key, value)? {
                Presence::Missing => Ok(None),
                Presence::Present => Err(PooError::new(
                    "error",
                    "The login item has an unsupported registry value type.",
                )),
            };
        }
        match value_presence(key, value)? {
            Presence::Missing => Ok(None),
            Presence::Present => {
                let stderr = String::from_utf8_lossy(&out.stderr);
                let message = stderr.trim();
                Err(PooError::new(
                    "error",
                    if message.is_empty() {
                        "Could not read the login item.".to_string()
                    } else {
                        format!("Could not read the login item: {message}")
                    },
                ))
            }
        }
    }

    fn set_value(
        reg_exe: &Path,
        key: &str,
        name: &str,
        enabled: bool,
        exe: Option<&Path>,
    ) -> Result<(), PooError> {
        if enabled {
            let exe = exe.ok_or_else(|| PooError::new("error", "Could not locate this app."))?;
            if !exe.is_absolute() {
                return Err(PooError::new("error", "This app path is not absolute."));
            }
            let data = format!("\"{}\"", exe.display());
            let out = reg(
                reg_exe,
                &["add", key, "/v", name, "/t", "REG_SZ", "/d", &data, "/f"],
            )?;
            if !out.status.success() {
                return Err(PooError::new(
                    "error",
                    format!(
                        "Could not update the login item: {}",
                        String::from_utf8_lossy(&out.stderr).trim()
                    ),
                ));
            }
            match query(reg_exe, key, name)? {
                Some(actual) if actual == data => Ok(()),
                Some(_) => Err(PooError::new("error", "The login item could not be verified.")),
                None => Err(PooError::new("error", "The login item was not written.")),
            }
        } else {
            if query(reg_exe, key, name)?.is_none() {
                return Ok(());
            }
            let out = reg(reg_exe, &["delete", key, "/v", name, "/f"])?;
            let delete_failed = !out.status.success();
            match query(reg_exe, key, name) {
                Ok(None) => Ok(()),
                Ok(Some(_)) => Err(PooError::new(
                    "error",
                    if delete_failed {
                        format!(
                            "Could not update the login item: {}",
                            String::from_utf8_lossy(&out.stderr).trim()
                        )
                    } else {
                        "The login item is still present after removal.".to_string()
                    },
                )),
                Err(e) => Err(e),
            }
        }
    }

    fn get_with(reg_exe: &Path, key: &str, name: &str) -> Result<Option<String>, PooError> {
        query(reg_exe, key, name)
    }

    fn set_with(
        reg_exe: &Path,
        key: &str,
        name: &str,
        enabled: bool,
        exe: Option<&Path>,
    ) -> Result<Option<String>, PooError> {
        set_value(reg_exe, key, name, enabled, exe)?;
        get_with(reg_exe, key, name)
    }

    pub fn get() -> Result<LoginItemStatus, PooError> {
        let reg_exe = reg_exe()?;
        Ok(LoginItemStatus::from_command(get_with(&reg_exe, RUN_KEY, VALUE)?))
    }

    pub fn set(enabled: bool) -> Result<LoginItemStatus, PooError> {
        let reg_exe = reg_exe()?;
        let exe = if enabled {
            Some(
                std::env::current_exe()
                    .map_err(|e| PooError::new("error", format!("Could not locate this app: {e}")))?,
            )
        } else {
            None
        };
        Ok(LoginItemStatus::from_command(set_with(
            &reg_exe,
            RUN_KEY,
            VALUE,
            enabled,
            exe.as_deref(),
        )?))
    }

    #[cfg(test)]
    pub(super) fn test_reg_exe() -> PathBuf {
        reg_exe().unwrap()
    }

    #[cfg(test)]
    pub(super) fn test_query(
        reg_exe: &Path,
        key: &str,
        name: &str,
    ) -> Result<Option<String>, PooError> {
        get_with(reg_exe, key, name)
    }

    #[cfg(test)]
    pub(super) fn test_set(
        reg_exe: &Path,
        key: &str,
        name: &str,
        enabled: bool,
        exe: Option<&Path>,
    ) -> Result<Option<String>, PooError> {
        set_with(reg_exe, key, name, enabled, exe)
    }

    #[cfg(test)]
    pub(super) fn test_reg(
        reg_exe: &Path,
        args: &[&str],
    ) -> Result<std::process::Output, PooError> {
        reg(reg_exe, args)
    }
}

#[cfg(not(windows))]
mod login_item {
    use super::LoginItemStatus;
    use crate::cli::PooError;

    pub fn get() -> Result<LoginItemStatus, PooError> {
        Ok(LoginItemStatus::from_command(None))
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
        backups_prune_args, backups_restore_args, config_list_args, config_set_batch_args,
        config_set_args, history_args, hooks_install_args, integration_install_args,
        integration_uninstall_args, project_set_args, roots_add_args, roots_rm_args,
        rule_toggle_args, schedule_add_guard_args, schedule_add_preset_args,
        schedule_disable_args, schedule_enable_args, schedule_log_args, schedule_rm_args,
        schedule_run_args, validate_folder_arg, validate_safety_entry, validate_setting_value,
        IntegrationAgent, SettingKey,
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
        let cleared = project_set_args(r"C:\Users\me\app", Policy::Auto, Some(String::new())).unwrap();
        assert_eq!(
            cleared,
            v(&["projects", "set", r"C:\Users\me\app", "auto", "--note=", "--yes", "--json"])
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
    fn config_batch_validates_every_value_before_building_commands() {
        assert!(config_set_batch_args(&[]).is_err());
        assert!(config_set_batch_args(&[
            (SettingKey::ScanHotMinutes, "30".into()),
            (SettingKey::ScanWarmDays, "0".into()),
        ])
        .is_err());
        let args = config_set_batch_args(&[
            (SettingKey::ScanHotMinutes, "30".into()),
            (SettingKey::ScanWarmDays, "7".into()),
        ])
        .unwrap();
        assert_eq!(
            args,
            vec![
                v(&["config", "set", "scan.hot_minutes", "30", "--yes", "--json"]),
                v(&["config", "set", "scan.warm_days", "7", "--yes", "--json"]),
            ]
        );
    }

    #[test]
    fn disabling_a_missing_guard_is_a_noop_and_bad_lists_are_errors() {
        let out = |value: serde_json::Value| PooOutput {
            run_id: "test".into(),
            code: 0,
            stdout: value.to_string(),
            parsed: Some(value),
        };
        assert_eq!(
            guard_disable_args(&out(serde_json::json!({ "schedules": [] }))).unwrap(),
            None
        );
        assert_eq!(
            guard_disable_args(&out(serde_json::json!({
                "schedules": [{ "schedule": { "id": "guard" } }]
            })))
            .unwrap(),
            Some(v(&["schedule", "disable", "guard", "--json"]))
        );
        assert!(guard_disable_args(&out(serde_json::json!({ "oops": [] }))).is_err());
        assert!(guard_disable_args(&PooOutput {
            run_id: "test".into(),
            code: 0,
            stdout: "not json".into(),
            parsed: None,
        })
        .is_err());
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
    fn login_item_query_parser_handles_sz_and_expand_sz() {
        let parsed = login_item::parse_query(
            "HKEY_CURRENT_USER\\Software\\Microsoft\\Windows\\CurrentVersion\\Run\r\n    Poo    REG_SZ    \"C:\\Program Files\\Poo\\poo-app.exe\"\r\n",
            "Poo",
        );
        assert_eq!(parsed.as_deref(), Some("\"C:\\Program Files\\Poo\\poo-app.exe\""));
        let expand = login_item::parse_query(
            "    Poo    REG_EXPAND_SZ    %LOCALAPPDATA%\\Poo\\poo-app.exe\r\n",
            "Poo",
        );
        assert_eq!(expand.as_deref(), Some("%LOCALAPPDATA%\\Poo\\poo-app.exe"));
        assert_eq!(
            login_item::parse_query("    Other    REG_SZ    x\r\n", "Poo"),
            None
        );
        assert_eq!(
            login_item::parse_query("    Poo    REG_DWORD    0x1\r\n", "Poo"),
            None
        );
        assert_eq!(
            login_item::parse_query("    PooOther    REG_SZ    x\r\n", "Poo"),
            None
        );
    }

    #[cfg(windows)]
    fn throwaway_key(tag: &str) -> String {
        format!(r"HKCU\Software\poo-test-{}-{tag}", std::process::id())
    }

    #[cfg(windows)]
    fn cleanup_key(reg: &std::path::Path, key: &str) {
        let _ = login_item::test_reg(reg, &["delete", key, "/f"]);
    }

    #[cfg(windows)]
    #[test]
    fn login_item_round_trips_in_a_throwaway_registry_key_without_touching_siblings() {
        let reg = login_item::test_reg_exe();
        assert!(reg.is_absolute());
        assert_eq!(
            reg.file_name().unwrap().to_string_lossy().to_ascii_lowercase(),
            "reg.exe"
        );
        assert_eq!(
            reg.parent().unwrap().file_name().unwrap().to_string_lossy().to_ascii_lowercase(),
            "system32"
        );
        let key = throwaway_key("roundtrip");
        cleanup_key(&reg, &key);
        assert!(login_item::test_reg(&reg, &["add", &key, "/f"]).unwrap().status.success());
        assert!(login_item::test_reg(
            &reg,
            &["add", &key, "/v", "Other", "/t", "REG_SZ", "/d", "keep", "/f"]
        )
        .unwrap()
        .status
        .success());

        let exe = std::path::Path::new(r"C:\Program Files\Poo\poo-app.exe");
        let stored = login_item::test_set(&reg, &key, "Poo", true, Some(exe)).unwrap();
        assert_eq!(stored.as_deref(), Some("\"C:\\Program Files\\Poo\\poo-app.exe\""));
        assert_eq!(login_item::test_query(&reg, &key, "Poo").unwrap(), stored);

        assert_eq!(login_item::test_set(&reg, &key, "Poo", false, None).unwrap(), None);
        let sibling = login_item::test_reg(&reg, &["query", &key, "/v", "Other"]).unwrap();
        assert!(sibling.status.success());
        assert!(login_item::test_set(&reg, &key, "Poo", false, None).is_ok());

        let status = LoginItemStatus::from_command(stored.clone());
        assert_eq!(status.state, LoginItemState::Enabled);
        assert!(status.enabled);
        let off = LoginItemStatus::from_command(None);
        assert_eq!(off.state, LoginItemState::Disabled);
        assert!(!off.enabled);

        assert!(login_item::test_reg(
            &reg,
            &["add", &key, "/v", "Poo", "/t", "REG_EXPAND_SZ", "/d", "%USERPROFILE%\\poo.exe", "/f"]
        )
        .unwrap()
        .status
        .success());
        assert_eq!(
            login_item::test_query(&reg, &key, "Poo").unwrap().as_deref(),
            Some("%USERPROFILE%\\poo.exe")
        );
        cleanup_key(&reg, &key);
    }

    #[cfg(windows)]
    #[test]
    fn login_item_missing_key_is_disabled_and_failures_are_errors() {
        let reg = login_item::test_reg_exe();
        let missing = throwaway_key("missing");
        cleanup_key(&reg, &missing);
        assert_eq!(login_item::test_query(&reg, &missing, "Poo").unwrap(), None);

        assert!(login_item::test_query(&reg, r"HKLM\Software\poo-test-unsupported", "Poo").is_err());
        let no_reg = std::path::Path::new(r"C:\poo-test-missing-reg\reg.exe");
        assert!(login_item::test_query(no_reg, &missing, "Poo").is_err());

        let key = throwaway_key("wrongtype");
        cleanup_key(&reg, &key);
        assert!(login_item::test_reg(&reg, &["add", &key, "/f"]).unwrap().status.success());
        assert!(login_item::test_reg(
            &reg,
            &["add", &key, "/v", "Poo", "/t", "REG_BINARY", "/d", "00", "/f"]
        )
        .unwrap()
        .status
        .success());
        assert!(login_item::test_query(&reg, &key, "Poo").is_err());
        cleanup_key(&reg, &key);
    }
}

#[cfg(all(test, windows))]
mod picker_tests {
    use super::folder_picker;
    use windows::core::PCWSTR;
    use windows::Win32::UI::WindowsAndMessaging::{FindWindowW, PostMessageW, WM_CLOSE};

    #[test]
    #[ignore = "opens the real folder picker"]
    fn picker_cancels_without_crashing() {
        let closer = std::thread::spawn(|| {
            std::thread::sleep(std::time::Duration::from_millis(1200));
            let class: Vec<u16> = "#32770\0".encode_utf16().collect();
            for _ in 0..50 {
                if let Ok(hwnd) = unsafe { FindWindowW(PCWSTR(class.as_ptr()), PCWSTR(std::ptr::null())) } {
                    unsafe {
                        let _ = PostMessageW(Some(hwnd), WM_CLOSE, windows::Win32::Foundation::WPARAM(0), windows::Win32::Foundation::LPARAM(0));
                    }
                    return;
                }
                std::thread::sleep(std::time::Duration::from_millis(100));
            }
        });
        let res = folder_picker::pick(Some("Poo picker test"));
        closer.join().unwrap();
        assert!(res.is_ok(), "{:?}", res.err());
    }
}
