//! Poo's native shell for Windows: tray icon, hide-to-tray main window and the allowlisted
//! CLI commands. All scanning and cleaning happens inside `poo.exe`.

mod cli;
mod commands;
mod paths;
mod process;

use commands::AppState;
use std::time::{Duration, Instant};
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
/// finishes and history stays consistent. The CLI is never killed; if a run outlives the
/// grace period it keeps running to completion on its own.
fn quit(app: &AppHandle) {
    let inner = app.state::<AppState>().shared();
    commands::request_cancel_all(&inner);
    let app = app.clone();
    std::thread::spawn(move || {
        let deadline = Instant::now() + Duration::from_secs(10);
        while commands::active_run_count(&inner) > 0 && Instant::now() < deadline {
            std::thread::sleep(Duration::from_millis(100));
        }
        app.exit(0);
    });
}

fn setup_tray(app: &AppHandle) -> tauri::Result<()> {
    let show = MenuItem::with_id(app, "show", "Show Poo", true, None::<&str>)?;
    let scan = MenuItem::with_id(app, "scan", "Scan Now", true, None::<&str>)?;
    let separator = PredefinedMenuItem::separator(app)?;
    let quit_item = MenuItem::with_id(app, "quit", "Quit", true, None::<&str>)?;
    let menu = Menu::with_items(app, &[&show, &scan, &separator, &quit_item])?;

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
        .setup(|app| {
            let handle = app.handle().clone();
            let state = AppState::new(&handle);
            app.manage(state);
            setup_tray(&handle)?;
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
            commands::poo_run,
            commands::poo_cancel,
            commands::poo_read_report,
            commands::poo_open_path,
        ])
        .run(tauri::generate_context!())
        .expect("error while running Poo");
}
