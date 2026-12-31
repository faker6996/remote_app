//! What the UI can ask for.

use std::sync::atomic::Ordering;
use std::sync::Arc;
use std::time::Duration;

use rd_core::{CodecType, InputEvent, ProtocolMessage, SessionPermissions, StreamQuality};
use tauri::{State, WebviewWindow};
use tauri_plugin_dialog::DialogExt;
use tauri_plugin_opener::OpenerExt;
use tokio_util::sync::CancellationToken;
use tracing::{info, warn};

use crate::app::{App, HostStatus, RemoteScreen, SessionStatus, Unattended};
use crate::auth::{self, lock, PasswordVerifier};
use crate::{files, host, session, viewer};

#[derive(serde::Serialize)]
pub struct Status {
    session: SessionStatus,
    host: HostStatus,
    password_enabled: bool,
}

/// Everything the UI needs when it starts; events report changes from then on
#[tauri::command]
pub fn get_status(app: State<App>) -> Status {
    Status {
        session: app.session_status(),
        host: app.host_status(),
        password_enabled: lock(&app.unattended).verifier.is_some(),
    }
}

// --- Sharing this device ---------------------------------------------------------

/// Make this device reachable. Also used to switch to another signaling server.
#[tauri::command]
pub async fn start_host(signaling_url: String, app: State<'_, App>) -> Result<(), String> {
    let cancel = CancellationToken::new();
    app.replace_host_task(Some(cancel.clone()));
    tokio::spawn(host::run(app.inner().clone(), signaling_url, cancel));
    Ok(())
}

/// Stop accepting viewers. A running session goes on.
#[tauri::command]
pub fn stop_host(app: State<App>) {
    app.replace_host_task(None);
    app.set_host_status(HostStatus::default());
}

/// Accept or decline a connection request
#[tauri::command]
pub fn respond_connection_request(accepted: bool, permissions: SessionPermissions, app: State<App>) {
    app.answer_request(accepted.then_some(permissions));
}

#[derive(serde::Serialize)]
pub struct UnattendedStatus {
    enabled: bool,
    /// Why the keychain could not be updated, if it failed
    storage_error: Option<String>,
}

/// Set the password for access without confirmation; an empty one turns this off
#[tauri::command]
pub async fn set_unattended_password(password: String, app: State<'_, App>) -> Result<UnattendedStatus, String> {
    let password = password.trim().to_string();
    if !password.is_empty() && password.chars().count() < auth::MIN_PASSWORD_CHARS {
        return Err(format!("Use at least {} characters", auth::MIN_PASSWORD_CHARS));
    }
    let app = app.inner().clone();
    tokio::task::spawn_blocking(move || {
        let verifier = match password.as_str() {
            "" => None,
            password => Some(Arc::new(PasswordVerifier::create(password)?)),
        };
        // Takes effect now, even if the keychain is unavailable
        *lock(&app.unattended) = Unattended { verifier: verifier.clone(), changed: true };
        lock(&app.throttle).succeeded();
        let stored = match &verifier {
            Some(verifier) => auth::storage::save(verifier),
            None => auth::storage::delete(),
        };
        if let Err(e) = &stored {
            warn!("Keychain update failed: {}", e);
        }
        info!("Password access {}", if verifier.is_some() { "enabled" } else { "disabled" });
        Ok(UnattendedStatus { enabled: verifier.is_some(), storage_error: stored.err() })
    })
    .await
    .map_err(|e| e.to_string())?
}

// --- Session ---------------------------------------------------------------------

/// Start viewing another device. `session_status` events report how it goes.
#[tauri::command]
pub async fn connect_peer(
    signaling_url: String,
    remote_peer_id: String,
    password: Option<String>,
    app: State<'_, App>,
) -> Result<(), String> {
    let peer = remote_peer_id.trim().to_string();
    if app.host_status().peer_id.as_deref() == Some(peer.as_str()) {
        return Err("This is the ID of this device".into());
    }
    let slot = app.begin(SessionStatus::Connecting { peer: peer.clone() }).ok_or("A session is already active")?;
    let password = password.map(|p| p.trim().to_string()).filter(|p| !p.is_empty());
    tokio::spawn(viewer::run(app.inner().clone(), slot, signaling_url, peer, password));
    Ok(())
}

#[tauri::command]
pub fn stop_session(app: State<App>) {
    app.stop_session();
}

/// Video and audio to play, see media.rs for the format. Waits a moment if there is nothing yet,
/// so the UI can ask in a loop.
#[tauri::command]
pub async fn next_media(app: State<'_, App>) -> Result<tauri::ipc::Response, String> {
    let batch = app.media.take(Duration::from_secs(1)).await;
    if batch.needs_refresh {
        let codec = lock(&app.video).codec;
        if let Ok(session) = app.session() {
            let _ = session.send(ProtocolMessage::SelectCodec { codec }).await;
        }
    }
    Ok(tauri::ipc::Response::new(batch.data))
}

/// Forward a mouse or keyboard event to the host
#[tauri::command]
pub async fn send_input(event: InputEvent, app: State<'_, App>) -> Result<(), String> {
    app.session()?.send(ProtocolMessage::InputEvent(event)).await
}

/// The host answers with a complete picture, so asking for the current codec again restarts a
/// broken stream.
#[tauri::command]
pub async fn set_video_codec(codec: CodecType, app: State<'_, App>) -> Result<(), String> {
    lock(&app.video).codec = codec;
    match app.session() {
        Ok(session) => session.send(ProtocolMessage::SelectCodec { codec }).await,
        Err(_) => Ok(()),
    }
}

#[tauri::command]
pub async fn set_stream_quality(quality: StreamQuality, app: State<'_, App>) -> Result<(), String> {
    lock(&app.video).quality = quality;
    match app.session() {
        Ok(session) => session.send(ProtocolMessage::SetQuality { quality }).await,
        Err(_) => Ok(()),
    }
}

/// Monitors and pointer of the host, as far as they are known
#[tauri::command]
pub fn get_remote_screen(app: State<App>) -> RemoteScreen {
    lock(&app.remote_screen).clone()
}

/// Show another monitor of the host
#[tauri::command]
pub async fn select_display(display_id: u32, app: State<'_, App>) -> Result<(), String> {
    lock(&app.video).display = Some(display_id);
    app.session()?.send(ProtocolMessage::SelectDisplay { display_id }).await
}

#[tauri::command]
pub fn set_audio_muted(muted: bool, app: State<App>) {
    app.audio_muted.store(muted, Ordering::Relaxed);
}

// --- Files -----------------------------------------------------------------------

/// Let the user pick a file and send it. Returns once the other device has saved it, with `false`
/// if the user picked none.
#[tauri::command]
pub async fn send_file(app: State<'_, App>, window: WebviewWindow) -> Result<bool, String> {
    /// Held while the user chooses a file, so that a second click does not open a second dialog
    static CHOOSING: tokio::sync::Mutex<()> = tokio::sync::Mutex::const_new(());

    let session = app.session()?;
    if !session.permissions.files {
        return Err("Files are not allowed in this session".into());
    }
    let file = {
        let Ok(_choosing) = CHOOSING.try_lock() else { return Ok(false) };
        let (tx, rx) = tokio::sync::oneshot::channel();
        app.handle.dialog().file().set_parent(&window).pick_file(move |file| {
            let _ = tx.send(file);
        });
        rx.await.ok().flatten()
    };
    let Some(file) = file else { return Ok(false) };
    let path = file.into_path().map_err(|e| e.to_string())?;
    let name = path.file_name().map_or_else(String::new, |n| n.to_string_lossy().into_owned());
    files::send(&session.transport, &session.files, &path, |id, percent| {
        session::report_progress(&app, id, &name, percent, true);
    })
    .await
    .map_err(|e| format!("{name}: {e}"))?;
    Ok(true)
}

/// Accept or decline a file offered by the other device
#[tauri::command]
pub async fn respond_file_transfer(transfer_id: String, accepted: bool, app: State<'_, App>) -> Result<(), String> {
    let session = app.session()?;
    let result = session.files.respond(&transfer_id, accepted).await;
    let accepted = accepted && result.is_ok();
    session.send(ProtocolMessage::FileTransferResponse { transfer_id, accepted }).await?;
    result
}

// --- System ----------------------------------------------------------------------

#[derive(serde::Serialize)]
pub struct SystemPermissions {
    screen_recording: bool,
    accessibility: bool,
}

#[tauri::command]
pub fn check_permissions() -> SystemPermissions {
    let (screen_recording, accessibility) = rd_platform::check_system_permissions();
    SystemPermissions { screen_recording, accessibility }
}

#[tauri::command]
pub fn open_accessibility_settings() {
    rd_platform::open_accessibility_settings();
}

/// Whether the APT repository from the README is set up, so that `apt` installs updates
#[tauri::command]
pub fn is_from_apt() -> bool {
    cfg!(target_os = "linux") && std::path::Path::new("/etc/apt/sources.list.d/remote-desktop.list").exists()
}

/// Show the latest version in the browser
#[tauri::command]
pub fn open_downloads(app: State<App>) -> Result<(), String> {
    const PAGE: &str = "https://github.com/faker6996/remote_app/releases/latest";
    app.handle.opener().open_url(PAGE, None::<&str>).map_err(|e| e.to_string())
}
