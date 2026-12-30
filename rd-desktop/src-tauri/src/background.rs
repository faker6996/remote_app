//! Running without a window, so that this device stays reachable.

use std::sync::Mutex;

use tauri::menu::{Menu, MenuItem};
use tauri::tray::{MouseButton, MouseButtonState, TrayIconBuilder, TrayIconEvent};
use tauri::{AppHandle, Manager, Window, WindowEvent};
use tauri_plugin_autostart::ManagerExt;
use tracing::warn;

use crate::app::App;
use crate::auth::lock;

/// Argument for a start without a window
pub const HIDDEN: &str = "--hidden";
const TRAY: &str = "main";

/// Whether closing the window leaves the app running
#[derive(Default)]
pub struct KeepRunning(Mutex<bool>);

pub fn show_window(handle: &AppHandle) {
    if let Some(window) = handle.get_webview_window("main") {
        let _ = window.show();
        let _ = window.unminimize();
        let _ = window.set_focus();
    }
}

pub fn on_window_event(window: &Window, event: &WindowEvent) {
    let WindowEvent::CloseRequested { api, .. } = event else { return };
    if *lock(&window.state::<KeepRunning>().0) {
        api.prevent_close();
        let _ = window.hide();
        // Nobody looks at the remote screen any more. A viewer of this screen may stay.
        window.state::<App>().stop_viewing();
    }
}

/// Keep the app running in the background, or stop doing so. The labels are for the tray menu.
#[tauri::command]
pub fn set_background(keep_running: bool, show_label: String, quit_label: String, handle: AppHandle) {
    *lock(&handle.state::<KeepRunning>().0) = keep_running;
    let _ = handle.remove_tray_by_id(TRAY);
    if !keep_running {
        return;
    }
    // The Linux library for tray icons may be missing, which it reports with a panic. Then there is
    // no icon, and starting the app again brings the window back.
    let added = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| add_tray(&handle, &show_label, &quit_label)));
    match added {
        Ok(Ok(())) => {}
        Ok(Err(e)) => warn!("No tray icon: {}", e),
        Err(_) => warn!("No tray icon: this system does not support it"),
    }
}

fn add_tray(handle: &AppHandle, show_label: &str, quit_label: &str) -> tauri::Result<()> {
    let show = MenuItem::with_id(handle, "show", show_label, true, None::<&str>)?;
    let quit = MenuItem::with_id(handle, "quit", quit_label, true, None::<&str>)?;
    let mut tray = TrayIconBuilder::with_id(TRAY)
        .tooltip("Remote Desktop")
        .menu(&Menu::with_items(handle, &[&show, &quit])?)
        .show_menu_on_left_click(false)
        .on_menu_event(|handle, event| match event.id().as_ref() {
            "show" => show_window(handle),
            "quit" => handle.exit(0),
            _ => {}
        })
        .on_tray_icon_event(|tray, event| {
            if let TrayIconEvent::Click { button: MouseButton::Left, button_state: MouseButtonState::Up, .. } = event {
                show_window(tray.app_handle());
            }
        });
    if let Some(icon) = handle.default_window_icon() {
        tray = tray.icon(icon.clone());
    }
    tray.build(handle).map(|_| ())
}

#[tauri::command]
pub fn get_autostart(handle: AppHandle) -> bool {
    handle.autolaunch().is_enabled().unwrap_or(false)
}

#[tauri::command]
pub fn set_autostart(enabled: bool, handle: AppHandle) -> Result<(), String> {
    let autostart = handle.autolaunch();
    if enabled { autostart.enable() } else { autostart.disable() }.map_err(|e| e.to_string())
}
