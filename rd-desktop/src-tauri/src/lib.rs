mod app;
mod auth;
mod background;
mod commands;
mod files;
mod host;
mod input;
mod logging;
mod media;
mod session;
mod sharpen;
mod video;
mod viewer;

use std::path::PathBuf;
use std::sync::Arc;

use tauri::Manager;
use tracing::{info, warn};

use app::App;
use auth::lock;

/// The user's download folder, or the temporary folder if there is none
pub(crate) fn download_dir() -> PathBuf {
    let home = if cfg!(windows) { "USERPROFILE" } else { "HOME" };
    std::env::var_os(home)
        .map(|home| PathBuf::from(home).join("Downloads"))
        .filter(|path| path.is_dir())
        .unwrap_or_else(std::env::temp_dir)
}

/// Restore the password verifier saved by an earlier run. Blocks on the keychain.
fn load_unattended_password(app: &App) {
    match auth::storage::load() {
        Ok(Some(verifier)) => {
            let mut unattended = lock(&app.unattended);
            if !unattended.changed {
                unattended.verifier = Some(Arc::new(verifier));
                info!("Password access restored from the keychain");
                app.emit("password_enabled", true);
            }
        }
        Ok(None) => {}
        Err(e) => warn!("Cannot read the password from the keychain: {}", e),
    }
}

/// The NVIDIA decoders of GStreamer refuse the stream, and the WebView does not try another one.
/// Rank 0 leaves them out, so it takes a decoder that works.
#[cfg(target_os = "linux")]
fn avoid_broken_decoders() {
    const VARIABLE: &str = "GST_PLUGIN_FEATURE_RANK";
    const RANKS: &str = "nvh264dec:0,nvh264sldec:0";
    let ranks = match std::env::var(VARIABLE) {
        // What the user chose comes last and wins
        Ok(chosen) if !chosen.is_empty() => format!("{RANKS},{chosen}"),
        _ => RANKS.to_string(),
    };
    std::env::set_var(VARIABLE, ranks);
}

#[cfg_attr(mobile, tauri::mobile_entry_point)]
pub fn run() {
    // Before there are other threads; the WebView inherits it
    #[cfg(target_os = "linux")]
    avoid_broken_decoders();
    let _ = rustls::crypto::aws_lc_rs::default_provider().install_default();

    tauri::Builder::default()
        // Must come first: a second start only brings back the window of the first one
        .plugin(tauri_plugin_single_instance::init(|handle, _, _| background::show_window(handle)))
        .plugin(tauri_plugin_autostart::Builder::new().arg(background::HIDDEN).build())
        .plugin(tauri_plugin_dialog::init())
        .plugin(tauri_plugin_opener::Builder::new().open_js_links_on_click(false).build())
        .manage(background::KeepRunning::default())
        .on_window_event(background::on_window_event)
        .setup(|tauri_app| {
            let handle = tauri_app.handle().clone();
            logging::init(&handle.path().app_log_dir().unwrap_or_else(|_| std::env::temp_dir()));
            info!("Remote Desktop {} started", handle.package_info().version);
            let app = App::new(handle);
            tauri_app.manage(app.clone());
            if !std::env::args().any(|arg| arg == background::HIDDEN) {
                background::show_window(tauri_app.handle());
            }
            tauri::async_runtime::spawn_blocking(move || load_unattended_password(&app));
            Ok(())
        })
        .invoke_handler(tauri::generate_handler![
            commands::get_status,
            commands::start_host,
            commands::stop_host,
            commands::respond_connection_request,
            commands::set_unattended_password,
            commands::connect_peer,
            commands::stop_session,
            commands::next_media,
            commands::send_input,
            commands::set_video_codec,
            commands::set_stream_quality,
            commands::select_display,
            commands::get_remote_screen,
            commands::set_audio_muted,
            commands::send_file,
            commands::respond_file_transfer,
            commands::check_permissions,
            commands::open_accessibility_settings,
            commands::is_from_apt,
            commands::open_downloads,
            background::set_background,
            background::get_autostart,
            background::set_autostart,
        ])
        .run(tauri::generate_context!())
        .expect("error while running tauri application");
}
