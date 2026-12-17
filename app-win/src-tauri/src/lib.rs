//! Poo's native shell for Windows: tray icon, hide-to-tray main window and the allowlisted
//! CLI commands. All scanning and cleaning happens inside `poo.exe`.

mod cli;
mod commands;
mod extra;
mod guard;
mod paths;
mod process;
mod update;

use commands::AppState;
use std::time::Duration;
use tauri::{
    menu::{Menu, MenuItem, PredefinedMenuItem},
    tray::{MouseButton, MouseButtonState, TrayIconBuilder, TrayIconEvent},
    AppHandle, Emitter, Manager, WindowEvent,
};

const EVENT_SCAN_NOW: &str = "poo://scan-now";

fn show_main(app: &AppHandle) {
    if let Some(window) = app.get_webview_window("main") {
        let _ = window.show();
        let _ = window.unminimize();
        let _ = window.set_focus();
    }
}

/// Quits, but asks every running clean to stop cooperatively first so the current item
/// finishes and history stays consistent. The CLI is never killed and its stdout/stderr pipes
/// stay open: the hidden app waits for the active clean to end before exiting.
fn quit(app: &AppHandle) {
    let inner = app.state::<AppState>().shared();
    if !commands::begin_quit(&inner) {
        return;
    }
    commands::request_cancel_all(&inner);
    if let Some(window) = app.get_webview_window("main") {
        let _ = window.hide();
    }
    let app = app.clone();
    std::thread::spawn(move || {
        commands::wait_for_no_active_runs(&inner, Duration::from_millis(100), None);
        app.exit(0);
    });
}

fn tray_menu(
    app: &AppHandle,
    strings: &guard::GuardStrings,
) -> tauri::Result<Menu<tauri::Wry>> {
    let show = MenuItem::with_id(app, "show", strings.template(guard::STRING_TRAY_SHOW), true, None::<&str>)?;
    let scan = MenuItem::with_id(app, "scan", strings.template(guard::STRING_TRAY_SCAN), true, None::<&str>)?;
    let separator = PredefinedMenuItem::separator(app)?;
    let quit_item = MenuItem::with_id(app, "quit", strings.template(guard::STRING_TRAY_QUIT), true, None::<&str>)?;
    Menu::with_items(app, &[&show, &scan, &separator, &quit_item])
}

pub(crate) fn update_tray_menu(app: &AppHandle, strings: &guard::GuardStrings) -> tauri::Result<()> {
    if let Some(tray) = app.tray_by_id("poo-tray") {
        let menu = tray_menu(app, strings)?;
        tray.set_menu(Some(menu))?;
    }
    Ok(())
}

fn setup_tray(app: &AppHandle) -> tauri::Result<()> {
    let menu = tray_menu(app, &guard::GuardStrings::default())?;

    let builder = TrayIconBuilder::with_id("poo-tray")
        .tooltip("Poo")
        .menu(&menu)
        .show_menu_on_left_click(false)
        .on_menu_event(|app, event| match event.id().as_ref() {
            "show" => show_main(app),
            "scan" => {
                show_main(app);
                let _ = app.emit(EVENT_SCAN_NOW, ());
            }
            "quit" => quit(app),
            _ => {}
        })
        .on_tray_icon_event(|tray, event| match event {
            TrayIconEvent::Click {
                button: MouseButton::Left,
                button_state: MouseButtonState::Up,
                ..
            }
            | TrayIconEvent::DoubleClick { button: MouseButton::Left, .. } => {
                show_main(tray.app_handle());
            }
            _ => {}
        });

    if let Some(icon) = app.default_window_icon() {
        builder.icon(icon.clone()).build(app)?;
    } else {
        builder.build(app)?;
    }
    Ok(())
}

pub fn run() {
    tauri::Builder::default()
        .plugin(tauri_plugin_single_instance::init(|app, _args, _cwd| {
            show_main(app);
        }))
        .plugin(tauri_plugin_updater::Builder::new().build())
        .plugin(tauri_plugin_notification::init())
        .setup(|app| {
            let handle = app.handle().clone();
            let state = AppState::new(&handle);
            app.manage(state);
            setup_tray(&handle)?;
            guard::spawn(handle.clone());
            Ok(())
        })
        .on_window_event(|window, event| {
            if let WindowEvent::CloseRequested { api, .. } = event {
                if window.label() == "main" {
                    api.prevent_close();
                    let _ = window.hide();
                }
            }
        })
        .invoke_handler(tauri::generate_handler![
            commands::poo_status,
            commands::run_scan,
            commands::run_plan_preview,
            commands::run_clean_confirmed,
            commands::poo_cancel,
            commands::poo_read_report,
            commands::poo_open_path,
            extra::poo_config_show,
            extra::poo_complete_setup,
            extra::poo_projects_ls,
            extra::poo_project_set,
            extra::poo_worktrees,
            extra::poo_roots_ls,
            extra::poo_root_add,
            extra::poo_root_rm,
            extra::poo_history,
            extra::poo_backups_ls,
            extra::poo_backups_prune,
            extra::poo_backups_restore,
            extra::poo_schedule_ls,
            extra::poo_schedule_presets,
            extra::poo_schedule_add_preset,
            extra::poo_schedule_set_guard,
            extra::poo_schedule_remove,
            extra::poo_schedule_enable,
            extra::poo_schedule_disable,
            extra::poo_schedule_run,
            extra::poo_schedule_install,
            extra::poo_schedule_uninstall,
            extra::poo_schedule_log,
            extra::poo_hooks_status,
            extra::poo_hooks_install,
            extra::poo_hooks_uninstall,
            extra::poo_hooks_log,
            extra::poo_integration_status,
            extra::poo_integration_install,
            extra::poo_integration_uninstall,
            extra::poo_rules_ls,
            extra::poo_rule_toggle,
            extra::poo_set_config,
            extra::poo_set_config_batch,
            extra::poo_config_list_edit,
            extra::poo_check_updates,
            extra::poo_login_item_get,
            extra::poo_login_item_set,
            extra::poo_pick_folder,
            extra::poo_terminal_cli_status,
            extra::poo_terminal_cli_install,
            update::check_app_update,
            update::install_app_update,
            guard::poo_guard_status,
            guard::poo_set_notification_strings,
        ])
        .run(tauri::generate_context!())
        .expect("error while running Poo");
}
