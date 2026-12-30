mod auth;
mod files;

use std::sync::atomic::{AtomicU8, Ordering};
use std::sync::{Arc, Mutex as StdMutex};
use std::time::Duration;
use tauri::Emitter;
use tokio::sync::{oneshot, Mutex};
use tracing::{debug, error, info, warn};

use rd_client::RemoteSession;
use rd_codec::Encoder;
use rd_core::domain::models::{CodecType, EncoderConfig, FrameFormat, InputEvent, KeyCode, MouseButton, SessionId};
use rd_core::domain::ports::ProtocolMessage;
use rd_transport::quic::QuicClient;
use rd_transport::webrtc::{ConnectError, HostListener, WebRTCTransport};

use auth::{lock, HostAuth, PasswordVerifier, Throttle};
use files::{FileTransfers, OutgoingEvent};

/// Connection mode for the app
#[derive(Clone, PartialEq, Debug)]
enum ConnectionMode {
    None,
    Host,   // Sharing screen
    Viewer, // Viewing remote screen
}

#[derive(serde::Serialize, Clone, Debug)]
pub struct FrameResponse {
    pub width: u32,
    pub height: u32,
    pub jpeg_base64: String,
}

/// What the host lets the viewer do during one session. Enforced in this backend.
#[derive(serde::Deserialize, Clone, Copy, Debug, PartialEq, Eq)]
pub struct SessionPermissions {
    pub input: bool,
    pub clipboard: bool,
    pub files: bool,
    /// Streams the default input device, i.e. usually the microphone.
    pub audio: bool,
}

impl SessionPermissions {
    /// Granted when the viewer proves the unattended password. The microphone is never included.
    const UNATTENDED: Self = Self { input: true, clipboard: true, files: true, audio: false };
}

/// Aborts the task when dropped, so ending a session also ends its child tasks.
struct AbortOnDrop(tokio::task::JoinHandle<()>);

impl Drop for AbortOnDrop {
    fn drop(&mut self) {
        self.0.abort();
    }
}

// State to hold the active remote session and WebRTC workers
/// Password access to this device.
#[derive(Default)]
struct Unattended {
    verifier: Option<Arc<PasswordVerifier>>,
    /// Set once the user changes the password, so a slow keychain read cannot undo that.
    changed: bool,
}

struct AppState {
    session: Option<Arc<Mutex<RemoteSession>>>,
    webrtc_transport: Option<WebRTCTransport>,
    mode: ConnectionMode,
    peer_id: String,
    remote_peer_id: String,
    latest_frame: Arc<Mutex<Option<FrameResponse>>>,
    host_task: Option<tokio::task::JoinHandle<()>>,
    viewer_task: Option<tokio::task::JoinHandle<()>>,
    pending_auth_tx: Option<oneshot::Sender<Option<SessionPermissions>>>, // None = declined
    files: Arc<FileTransfers>,
    stream_quality: Arc<AtomicU8>,
    video_codec: Arc<Mutex<CodecType>>,
    unattended: Arc<StdMutex<Unattended>>,
    password_throttle: Arc<StdMutex<Throttle>>,
}

impl AppState {
    fn new() -> Self {
        Self {
            session: None,
            webrtc_transport: None,
            mode: ConnectionMode::None,
            peer_id: String::new(),
            remote_peer_id: String::new(),
            latest_frame: Arc::new(Mutex::new(None)),
            host_task: None,
            viewer_task: None,
            pending_auth_tx: None,
            files: Arc::new(FileTransfers::new(get_download_dir())),
            stream_quality: Arc::new(AtomicU8::new(70)),
            video_codec: Arc::new(Mutex::new(CodecType::H264)),
            unattended: Arc::default(),
            password_throttle: Arc::default(),
        }
    }

    /// Drop the previous session's file transfers and start with a clean set.
    async fn reset_files(&mut self) -> Arc<FileTransfers> {
        self.files.cancel_all().await;
        self.files = Arc::new(FileTransfers::new(get_download_dir()));
        self.files.clone()
    }
}

/// Helper to get local Downloads folder across macOS, Windows, Linux
fn get_download_dir() -> std::path::PathBuf {
    #[cfg(target_os = "windows")]
    {
        if let Ok(user_profile) = std::env::var("USERPROFILE") {
            let p = std::path::PathBuf::from(user_profile).join("Downloads");
            if p.exists() {
                return p;
            }
        }
    }
    #[cfg(not(target_os = "windows"))]
    {
        if let Ok(home) = std::env::var("HOME") {
            let p = std::path::PathBuf::from(home).join("Downloads");
            if p.exists() {
                return p;
            }
        }
    }
    std::env::temp_dir()
}

fn rand_id() -> u32 {
    use std::time::{SystemTime, UNIX_EPOCH};
    SystemTime::now().duration_since(UNIX_EPOCH).unwrap().subsec_nanos()
}

/// Handle clipboard and file messages from the peer. Returns the reply to send, if any.
async fn handle_file_and_clipboard_msg(
    msg: &ProtocolMessage,
    allow_clipboard: bool,
    allow_files: bool,
    files: &FileTransfers,
    clip_mgr: &rd_platform::ClipboardManager,
    app_handle: &tauri::AppHandle,
) -> Option<ProtocolMessage> {
    let reject = |transfer_id: &String| ProtocolMessage::FileTransferResponse {
        transfer_id: transfer_id.clone(),
        accepted: false,
    };
    let emit_failure = |transfer_id: &String, failure: &files::Failure| {
        error!("File transfer {:?} failed: {}", failure.file_name, failure.reason);
        let _ = app_handle.emit("file_transfer_failed", serde_json::json!({
            "transfer_id": transfer_id,
            "file_name": failure.file_name,
            "reason": failure.reason,
        }));
    };

    match msg {
        ProtocolMessage::ClipboardSync { text } if allow_clipboard => {
            clip_mgr.set_synced(text).await;
            let _ = rd_platform::ClipboardManager::write_text(text);
            let _ = app_handle.emit("clipboard_synced", text);
        }
        ProtocolMessage::FileTransferRequest { transfer_id, .. } if !allow_files => {
            info!("File transfer refused: not permitted in this session");
            return Some(reject(transfer_id));
        }
        ProtocolMessage::FileTransferRequest { transfer_id, file_name, file_size } => {
            match files.offer(transfer_id, file_name, *file_size).await {
                Ok(name) => {
                    info!("Peer offers file {:?} ({} bytes)", name, file_size);
                    let _ = app_handle.emit("file_transfer_request", serde_json::json!({
                        "transfer_id": transfer_id,
                        "file_name": name,
                        "file_size": file_size,
                    }));
                }
                Err(e) => {
                    error!("File offer refused: {}", e);
                    return Some(reject(transfer_id));
                }
            }
        }
        ProtocolMessage::FileTransferResponse { transfer_id, accepted } => {
            let event = if *accepted { OutgoingEvent::Accepted } else { OutgoingEvent::Rejected };
            files.notify_outgoing(transfer_id, event).await;
        }
        ProtocolMessage::FileChunk { transfer_id, chunk_index, data, .. } => {
            match files.chunk(transfer_id, *chunk_index, data).await {
                Ok(Some(progress)) => {
                    let _ = app_handle.emit("file_transfer_progress", serde_json::json!({
                        "transfer_id": transfer_id,
                        "file_name": progress.file_name,
                        "percent": progress.percent,
                        "is_sender": false,
                    }));
                }
                Ok(None) => {}
                Err(failure) => {
                    emit_failure(transfer_id, &failure);
                    return Some(reject(transfer_id));
                }
            }
        }
        ProtocolMessage::FileTransferComplete { transfer_id } => {
            // The receiver echoes this message once the file is on disk.
            if files.notify_outgoing(transfer_id, OutgoingEvent::Saved).await {
                return None;
            }
            match files.complete(transfer_id).await {
                Ok(Some(saved)) => {
                    info!("File saved to {:?}", saved.path);
                    let _ = app_handle.emit("file_transfer_complete", serde_json::json!({
                        "transfer_id": transfer_id,
                        "file_name": saved.file_name,
                        "saved_path": saved.path.to_string_lossy(),
                        "file_size": saved.size,
                    }));
                    return Some(ProtocolMessage::FileTransferComplete { transfer_id: transfer_id.clone() });
                }
                Ok(None) => {}
                Err(failure) => {
                    emit_failure(transfer_id, &failure);
                    return Some(reject(transfer_id));
                }
            }
        }
        _ => {}
    }
    None
}

/// Generate a random 6-character peer ID (e.g. "8F2A1C")
fn generate_peer_id() -> String {
    format!("{:06X}", rand::random::<u32>() & 0xFF_FFFF)
}

/// Start hosting (share screen). Emits `host_ready` with the peer ID once registered.
#[tauri::command]
async fn start_host(
    signaling_url: String,
    state: tauri::State<'_, Arc<Mutex<AppState>>>,
    app_handle: tauri::AppHandle,
) -> Result<(), String> {
    
    // Stop any existing session
    {
        let mut app_state = state.lock().await;
        if let Some(h) = app_state.host_task.take() {
            h.abort();
        }
        if let Some(h) = app_state.viewer_task.take() {
            h.abort();
        }
        if let Some(transport) = app_state.webrtc_transport.take() {
            let _ = transport.close().await;
        }
        *app_state.latest_frame.lock().await = None;
        app_state.mode = ConnectionMode::Host;
        app_state.peer_id.clear();
        app_state.remote_peer_id.clear();
        app_state.pending_auth_tx = None;
        app_state.reset_files().await;
        // Stored under the same lock, so concurrent calls cannot leave a second host running
        app_state.host_task = Some(tokio::spawn(run_host(signaling_url, state.inner().clone(), app_handle)));
    }
    Ok(())
}

/// Serve one viewer after another under the same peer ID until aborted.
async fn run_host(signaling_url: String, state: Arc<Mutex<AppState>>, app_handle: tauri::AppHandle) {
    const MAX_RETRY_DELAY: Duration = Duration::from_secs(30);
    
    // Lets us reclaim the ID if the server still holds our previous connection
    let token = format!("{:032x}", rand::random::<u128>());
    let mut peer_id = generate_peer_id();
    let mut retry_delay = Duration::from_secs(1);
    
    loop {
        let listener = match HostListener::register(&signaling_url, &peer_id, &token).await {
            Ok(listener) => listener,
            Err(ConnectError::IdTaken) => {
                peer_id = generate_peer_id();
                continue;
            }
            Err(e) => {
                error!("Cannot register host: {}", e);
                let _ = app_handle.emit("host_status", format!("{}. Retrying...", e));
                tokio::time::sleep(retry_delay).await;
                retry_delay = (retry_delay * 2).min(MAX_RETRY_DELAY);
                continue;
            }
        };
        retry_delay = Duration::from_secs(1);
        state.lock().await.peer_id = peer_id.clone();
        let _ = app_handle.emit("host_ready", &peer_id);
        
        match listener.accept().await {
            Ok(transport) => {
                serve_viewer(&transport, &state, &app_handle).await;
                transport.close_after_flush().await;
                {
                    let mut app_state = state.lock().await;
                    app_state.webrtc_transport = None;
                    app_state.remote_peer_id.clear();
                    app_state.pending_auth_tx = None;
                    app_state.reset_files().await;
                }
                let _ = app_handle.emit("peer_disconnected", ());
            }
            Err(e) => {
                error!("Viewer could not connect: {}", e);
                // Avoid a busy loop if every attempt fails immediately
                tokio::time::sleep(Duration::from_secs(1)).await;
            }
        }
    }
}

/// Authenticate a connected viewer and run its session to the end.
async fn serve_viewer(transport: &WebRTCTransport, state: &Arc<Mutex<AppState>>, app_handle: &tauri::AppHandle) {
    let remote_peer = transport.remote_peer_id().to_string();
    info!("Viewer connected via WebRTC: {}", remote_peer);
    
    let (files, verifier, throttle) = {
        let mut app_state = state.lock().await;
        app_state.webrtc_transport = Some(transport.clone());
        app_state.remote_peer_id = remote_peer.clone();
        let verifier = lock(&app_state.unattended).verifier.clone();
        (app_state.files.clone(), verifier, app_state.password_throttle.clone())
    };
    
    let mut channel = transport.clone();
    let binding = transport.channel_binding();
    let permissions = match auth::authenticate_viewer(&mut channel, binding, verifier, &throttle).await {
        Ok(HostAuth::Password) => Some(SessionPermissions::UNATTENDED),
        Ok(HostAuth::NeedsApproval { code }) => {
            let (tx, rx) = oneshot::channel();
            state.lock().await.pending_auth_tx = Some(tx);
            let _ = app_handle.emit("connection_request", serde_json::json!({
                "remote_peer_id": remote_peer,
                "code": code,
            }));
            auth::wait_for_approval(&mut channel, async { rx.await.ok().flatten() }).await
        }
        Err(_) => None,
    };
    let Some(permissions) = permissions else {
        info!("Viewer {} was not let in", remote_peer);
        return;
    };
    run_host_session(transport.clone(), permissions, files, state.clone(), app_handle.clone()).await;
}

/// Stream the screen and handle messages from an authorized viewer until it disconnects.
async fn run_host_session(
    transport: WebRTCTransport,
    permissions: SessionPermissions,
    files: Arc<FileTransfers>,
    state_clone: Arc<Mutex<AppState>>,
    app_handle_clone: tauri::AppHandle,
) {
    let remote_peer = transport.remote_peer_id().to_string();
    info!("Connection accepted by host: {:?}", permissions);
    
    // Send SessionCreated to confirm acceptance
    let _ = transport.send_msg(ProtocolMessage::SessionCreated {
        session_id: SessionId::new(),
        endpoint: "p2p".into(),
    }).await;
    
    let _ = app_handle_clone.emit("peer_connected", serde_json::json!({
        "remote_peer_id": remote_peer
    }));
    
    // 1. Screen capture & video encode task
    let transport_send = transport.clone();
    let quality_ref = {
        let s = state_clone.lock().await;
        s.stream_quality.clone()
    };
    let codec_ref = {
        let s = state_clone.lock().await;
        s.video_codec.clone()
    };
    let codec_for_recv = codec_ref.clone();
    
    let capture = match rd_platform::create_screen_capture() {
        Ok(c) => c,
        Err(e) => {
            error!("Failed to create screen capture: {}", e);
            return;
        }
    };

    // Send display list to viewer for multi-monitor support
    if let Ok(displays) = capture.lock().await.get_displays().await {
        let _ = transport.send_msg(ProtocolMessage::DisplayListResponse { displays }).await;
    }

    let capture_for_task = capture.clone();
    let capture_for_select = capture.clone();

    let mut capture_task = AbortOnDrop(tokio::spawn(async move {
        let mut encoder = rd_codec::JpegEncoder::with_quality(quality_ref.load(Ordering::Relaxed));
        let mut h264_encoder = rd_codec::H264Encoder::with_bitrate(2500).ok();
        let mut ticker = tokio::time::interval(tokio::time::Duration::from_millis(33)); // ~30 FPS
        ticker.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Skip);
        let mut seq = 0u64;
        let mut current_q = quality_ref.load(Ordering::Relaxed);
        let mut tile_mgr = rd_codec::TileManager::new(128);
        let mut idle_ticks: u32 = 0;
        
        info!("Screen capture loop started (target: 30 FPS)");
        loop {
            ticker.tick().await;
            
            let active_codec = *codec_ref.lock().await;

            // Update encoder quality if user changed setting
            let new_q = quality_ref.load(Ordering::Relaxed);
            if new_q != current_q {
                current_q = new_q;
                let _ = encoder.set_config(EncoderConfig {
                    codec: CodecType::Jpeg,
                    quality: current_q,
                    target_fps: 30,
                    bitrate: None,
                });
            }
            
            let frame = match capture_for_task.lock().await.capture().await {
                Ok(f) => f,
                Err(e) => {
                    debug!("Screen capture frame dropped: {}", e);
                    continue;
                }
            };

            // H.264 video stream encoding path
            if active_codec == CodecType::H264 {
                if let Some(ref mut h264_enc) = h264_encoder {
                    match h264_enc.encode(&frame).await {
                        Ok(h264_bytes) => {
                            if !h264_bytes.is_empty() {
                                const MAX_CHUNK_SIZE: usize = 50_000;
                                if h264_bytes.len() <= MAX_CHUNK_SIZE {
                                    let msg = ProtocolMessage::ScreenFrame {
                                        sequence: seq,
                                        timestamp: frame.timestamp,
                                        data: h264_bytes,
                                        width: frame.width,
                                        height: frame.height,
                                        format: FrameFormat::H264,
                                    };
                                    if let Err(e) = transport_send.send_msg(msg).await {
                                        error!("Failed to send H264 frame: {}", e);
                                        break;
                                    }
                                } else {
                                    let total_chunks = ((h264_bytes.len() + MAX_CHUNK_SIZE - 1) / MAX_CHUNK_SIZE) as u32;
                                    let mut send_failed = false;
                                    for (chunk_idx, chunk_data) in h264_bytes.chunks(MAX_CHUNK_SIZE).enumerate() {
                                        let msg = ProtocolMessage::FrameChunk {
                                            sequence: seq,
                                            timestamp: frame.timestamp,
                                            chunk_index: chunk_idx as u32,
                                            total_chunks,
                                            data: chunk_data.to_vec(),
                                            width: frame.width,
                                            height: frame.height,
                                            format: FrameFormat::H264,
                                        };
                                        if let Err(e) = transport_send.send_msg(msg).await {
                                            error!("Failed to send H264 chunk: {}", e);
                                            send_failed = true;
                                            break;
                                        }
                                    }
                                    if send_failed {
                                        break;
                                    }
                                }
                                seq += 1;
                                continue;
                            }
                        }
                        Err(e) => {
                            error!("H.264 encode error: {}", e);
                        }
                    }
                }
            }

            // Tile-based dirty rectangle detection
            let dirty_opt = tile_mgr.detect_dirty_tiles(&frame);
            match dirty_opt {
                Some(dirty_tiles) => {
                    if dirty_tiles.is_empty() {
                        idle_ticks += 1;
                        // When screen is static, throttle to 1 keepalive frame per second
                        if idle_ticks % 30 != 0 {
                            continue;
                        }
                    } else {
                        idle_ticks = 0;
                        let mut tile_send_failed = false;
                        for tile in dirty_tiles {
                            if let Ok(tile_jpeg) = rd_codec::JpegEncoder::encode_bgra_subimage(
                                tile.width, tile.height, &tile.bgra_data, current_q
                            ) {
                                let msg = ProtocolMessage::ScreenTile {
                                    sequence: seq,
                                    timestamp: frame.timestamp,
                                    x: tile.x,
                                    y: tile.y,
                                    width: tile.width,
                                    height: tile.height,
                                    data: tile_jpeg,
                                    format: FrameFormat::Jpeg,
                                };
                                if let Err(e) = transport_send.send_msg(msg).await {
                                    error!("Failed to send tile over WebRTC: {}", e);
                                    tile_send_failed = true;
                                    break;
                                }
                            }
                        }
                        if tile_send_failed {
                            break;
                        }
                        seq += 1;
                        continue;
                    }
                }
                None => {
                    idle_ticks = 0;
                }
            }
            
            let jpeg_bytes = match encoder.encode(&frame).await {
                Ok(bytes) => bytes,
                Err(e) => {
                    error!("Frame encode error: {}", e);
                    continue;
                }
            };
            
            const MAX_CHUNK_SIZE: usize = 50_000;
            if jpeg_bytes.len() <= MAX_CHUNK_SIZE {
                let msg = ProtocolMessage::ScreenFrame {
                    sequence: seq,
                    timestamp: frame.timestamp,
                    data: jpeg_bytes,
                    width: frame.width,
                    height: frame.height,
                    format: FrameFormat::Jpeg,
                };
                
                if let Err(e) = transport_send.send_msg(msg).await {
                    error!("Failed to send frame over WebRTC: {}", e);
                    break;
                }
            } else {
                let total_chunks = ((jpeg_bytes.len() + MAX_CHUNK_SIZE - 1) / MAX_CHUNK_SIZE) as u32;
                let mut send_failed = false;
                for (chunk_idx, chunk_data) in jpeg_bytes.chunks(MAX_CHUNK_SIZE).enumerate() {
                    let msg = ProtocolMessage::FrameChunk {
                        sequence: seq,
                        timestamp: frame.timestamp,
                        chunk_index: chunk_idx as u32,
                        total_chunks,
                        data: chunk_data.to_vec(),
                        width: frame.width,
                        height: frame.height,
                        format: FrameFormat::Jpeg,
                    };
                    if let Err(e) = transport_send.send_msg(msg).await {
                        error!("Failed to send frame chunk {}/{} over WebRTC: {}", chunk_idx + 1, total_chunks, e);
                        send_failed = true;
                        break;
                    }
                }
                if send_failed {
                    break;
                }
            }
            seq += 1;
        }
    }));
    
    // 2. Audio capture & streaming task. This opens the microphone, so only with explicit consent.
    let transport_audio = transport.clone();
    let (_audio_service, audio_rx) = if permissions.audio {
        let (service, rx) = rd_platform::AudioCaptureService::start_capture();
        (Some(service), rx)
    } else {
        (None, None)
    };
    let _audio_task = AbortOnDrop(tokio::spawn(async move {
        if let Some(mut rx) = audio_rx {
            let mut a_seq = 0u64;
            let mut buffer = Vec::with_capacity(9600);
            while let Some(pcm) = rx.recv().await {
                buffer.extend_from_slice(&pcm);
                if buffer.len() >= 4800 {
                    let to_send = std::mem::take(&mut buffer);
                    let now = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap_or_default().as_millis() as u64;
                    let msg = ProtocolMessage::AudioFrame {
                        sequence: a_seq,
                        timestamp: now,
                        sample_rate: 48000,
                        channels: 2,
                        data: to_send,
                    };
                    if let Err(_) = transport_audio.send_msg(msg).await {
                        break;
                    }
                    a_seq += 1;
                }
            }
            info!("Audio streaming stopped; the session continues without it");
        }
    }));

    // 3. Local clipboard monitor & sync task
    let transport_clip = transport.clone();
    let clip_mgr_host = Arc::new(rd_platform::ClipboardManager::new());
    let clip_mgr_clone = clip_mgr_host.clone();
    let _clipboard_task = AbortOnDrop(tokio::spawn(async move {
        if !permissions.clipboard {
            return;
        }
        let mut interval = tokio::time::interval(tokio::time::Duration::from_millis(400));
        loop {
            interval.tick().await;
            if let Some(text) = clip_mgr_clone.get_new_text_if_changed().await {
                let _ = transport_clip.send_msg(ProtocolMessage::ClipboardSync { text }).await;
            }
        }
    }));

    // 4. Remote message receiver task (input injection, clipboard, file transfer, multi-monitor, codec switch)
    let transport_recv = transport.clone();
    let app_handle_for_recv = app_handle_clone.clone();
    let clip_mgr_for_recv = clip_mgr_host.clone();
    let capture_for_select_recv = capture_for_select.clone();
    let codec_for_recv_task = codec_for_recv.clone();
    let files_for_recv = files.clone();
    let mut receiver_task = AbortOnDrop(tokio::spawn(async move {
        let injector = if permissions.input {
            rd_platform::create_input_injector().ok()
        } else {
            None
        };
        
        info!("Host remote message receiver started");
        loop {
            let msg = match transport_recv.recv_msg().await {
                Ok(m) => m,
                Err(e) => {
                    info!("Host input receiver stopped: {}", e);
                    break;
                }
            };
            
            match &msg {
                ProtocolMessage::SessionEnd { reason, .. } => {
                    info!("Remote viewer ended session: {}", reason);
                    break;
                }
                ProtocolMessage::SelectDisplay { display_id } => {
                    info!("Remote viewer requested switch to display ID: {}", display_id);
                    if let Err(e) = capture_for_select_recv.lock().await.set_target_display(*display_id).await {
                        error!("Failed to switch display to {}: {}", display_id, e);
                    }
                }
                ProtocolMessage::SelectCodec { codec } => {
                    info!("Remote viewer requested switch to video codec: {:?}", codec);
                    let mut c = codec_for_recv_task.lock().await;
                    *c = *codec;
                }
                ProtocolMessage::InputEvent { event, .. } => {
                    if let Some(ref inj) = injector {
                        if let Err(e) = inj.lock().await.inject(event.clone()).await {
                            error!("Failed to inject input event: {}", e);
                        }
                    }
                }
                _ => {
                    let reply = handle_file_and_clipboard_msg(
                        &msg,
                        permissions.clipboard,
                        permissions.files,
                        &files_for_recv,
                        &clip_mgr_for_recv,
                        &app_handle_for_recv,
                    ).await;
                    if let Some(reply) = reply {
                        let _ = transport_recv.send_msg(reply).await;
                    }
                }
            }
        }
    }));
    
    // Wait until connection drops or stop_connection is called. Audio and clipboard are
    // optional: losing them (e.g. no microphone) must not end the session.
    tokio::select! {
        _ = &mut capture_task.0 => {},
        _ = &mut receiver_task.0 => {},
    }
    files.cancel_all().await;
    
    info!("Host session ended");
}

/// Accept or decline an incoming connection request on Host
#[tauri::command]
async fn respond_connection_request(
    accepted: bool,
    permissions: SessionPermissions,
    state: tauri::State<'_, Arc<Mutex<AppState>>>,
) -> Result<(), String> {
    let mut app_state = state.lock().await;
    if let Some(tx) = app_state.pending_auth_tx.take() {
        let _ = tx.send(accepted.then_some(permissions));
    }
    Ok(())
}

#[derive(serde::Serialize)]
struct UnattendedStatus {
    enabled: bool,
    /// Why the keychain could not be updated, if it failed
    storage_error: Option<String>,
}

#[tauri::command]
async fn get_unattended_status(state: tauri::State<'_, Arc<Mutex<AppState>>>) -> Result<bool, String> {
    let unattended = state.lock().await.unattended.clone();
    let enabled = lock(&unattended).verifier.is_some();
    Ok(enabled)
}

/// Configure unattended access password on Host (empty password disables it)
#[tauri::command]
async fn set_unattended_password(
    password: String,
    state: tauri::State<'_, Arc<Mutex<AppState>>>,
) -> Result<UnattendedStatus, String> {
    let password = password.trim().to_string();
    if !password.is_empty() && password.chars().count() < auth::MIN_PASSWORD_CHARS {
        return Err(format!("Use at least {} characters", auth::MIN_PASSWORD_CHARS));
    }
    let (unattended, throttle) = {
        let app_state = state.lock().await;
        (app_state.unattended.clone(), app_state.password_throttle.clone())
    };
    
    tokio::task::spawn_blocking(move || {
        let verifier = match password.as_str() {
            "" => None,
            password => Some(Arc::new(PasswordVerifier::create(password)?)),
        };
        // Takes effect now, even if the keychain is unavailable
        *lock(&unattended) = Unattended { verifier: verifier.clone(), changed: true };
        lock(&throttle).succeeded();
        let stored = match &verifier {
            Some(verifier) => auth::storage::save(verifier),
            None => auth::storage::delete(),
        };
        if let Err(e) = &stored {
            warn!("Keychain update failed: {}", e);
        }
        info!("Unattended access {}", if verifier.is_some() { "enabled" } else { "disabled" });
        Ok(UnattendedStatus { enabled: verifier.is_some(), storage_error: stored.err() })
    })
    .await
    .map_err(|e| e.to_string())?
}

/// Restore the password verifier saved by an earlier run. Blocks on the keychain.
fn load_unattended_password(unattended: &StdMutex<Unattended>, app_handle: &tauri::AppHandle) {
    match auth::storage::load() {
        Ok(Some(verifier)) => {
            let mut unattended = lock(unattended);
            if !unattended.changed {
                unattended.verifier = Some(Arc::new(verifier));
                info!("Unattended access restored from keychain");
                let _ = app_handle.emit("unattended_status", true);
            }
        }
        Ok(None) => {}
        Err(e) => warn!("Cannot read unattended password from keychain: {}", e),
    }
}

/// Adjust streaming quality dynamically (30 - 95)
#[tauri::command]
async fn set_stream_quality(
    quality: u8,
    state: tauri::State<'_, Arc<Mutex<AppState>>>,
) -> Result<(), String> {
    let app_state = state.lock().await;
    app_state.stream_quality.store(quality.clamp(30, 95), Ordering::Relaxed);
    Ok(())
}

/// Connect as viewer to a remote peer - initiates session request with optional password
#[tauri::command]
async fn connect_peer(
    signaling_url: String,
    remote_peer_id: String,
    password: Option<String>,
    state: tauri::State<'_, Arc<Mutex<AppState>>>,
    app_handle: tauri::AppHandle,
) -> Result<String, String> {
    let local_peer_id = generate_peer_id();
    
    // Stop any existing session
    let files = {
        let mut app_state = state.lock().await;
        if let Some(h) = app_state.host_task.take() {
            h.abort();
        }
        if let Some(h) = app_state.viewer_task.take() {
            h.abort();
        }
        if let Some(transport) = app_state.webrtc_transport.take() {
            let _ = transport.close().await;
        }
        *app_state.latest_frame.lock().await = None;
        app_state.mode = ConnectionMode::Viewer;
        app_state.peer_id = local_peer_id.clone();
        app_state.remote_peer_id = remote_peer_id.clone();
        app_state.reset_files().await
    };
    
    // Start WebRTC connection as caller
    let transport = WebRTCTransport::new_as_caller(&signaling_url, &local_peer_id, &remote_peer_id)
        .await
        .map_err(|e| e.to_string())?;
    
    // Prove the password, or show the verification code and wait for the host user
    let mut channel = transport.clone();
    let password = password.map(|p| p.trim().to_string()).filter(|p| !p.is_empty());
    let authenticated = auth::authenticate_to_host(&mut channel, transport.channel_binding(), password, |code| {
        let _ = app_handle.emit("verification_code", code);
    }).await;
    if let Err(reason) = authenticated {
        transport.close_after_flush().await;
        return Err(reason);
    }
    info!("Session accepted by remote host {}", remote_peer_id);
    
    // Synchronize viewer's preferred video codec with host
    let preferred_codec = {
        let app_state = state.lock().await;
        let c = app_state.video_codec.lock().await;
        *c
    };
    let _ = transport.send_msg(ProtocolMessage::SelectCodec { codec: preferred_codec }).await;
    
    // Spawn background receiver task to decode incoming frames and handle messages
    let transport_recv = transport.clone();
    let latest_frame = {
        let app_state = state.lock().await;
        app_state.latest_frame.clone()
    };
    let app_handle_clone = app_handle.clone();
    
    // Viewer local clipboard monitor & sync task
    let transport_clip = transport.clone();
    let clip_mgr_viewer = Arc::new(rd_platform::ClipboardManager::new());
    let clip_mgr_clone = clip_mgr_viewer.clone();
    let viewer_clip_task = AbortOnDrop(tokio::spawn(async move {
        let mut interval = tokio::time::interval(tokio::time::Duration::from_millis(400));
        loop {
            interval.tick().await;
            if let Some(text) = clip_mgr_clone.get_new_text_if_changed().await {
                let _ = transport_clip.send_msg(ProtocolMessage::ClipboardSync { text }).await;
            }
        }
    }));
    
    let clip_mgr_for_viewer = clip_mgr_viewer.clone();
    let mut viewer_frame_task = AbortOnDrop(tokio::spawn(async move {
        info!("Viewer frame receiver task started");
        
        struct PendingChunkedFrame {
            sequence: u64,
            total_chunks: u32,
            chunks: Vec<Option<Vec<u8>>>,
            received_count: u32,
            width: u32,
            height: u32,
            format: FrameFormat,
        }
        
        let mut pending_frame: Option<PendingChunkedFrame> = None;
        
        loop {
            let msg = match transport_recv.recv_msg().await {
                Ok(m) => m,
                Err(e) => {
                    info!("Viewer receiver stream ended: {}", e);
                    break;
                }
            };
            
            match msg {
                ProtocolMessage::ScreenFrame { data, width, height, format, sequence, timestamp } => {
                    // Reset any pending chunked frame on complete frame arrival
                    pending_frame = None;
                    if format == FrameFormat::H264 {
                        use base64::prelude::*;
                        let h264_b64 = BASE64_STANDARD.encode(&data);
                        let _ = app_handle_clone.emit("h264_frame", serde_json::json!({
                            "sequence": sequence,
                            "timestamp": timestamp,
                            "width": width,
                            "height": height,
                            "data_base64": h264_b64,
                        }));
                    } else {
                        use base64::prelude::*;
                        let jpeg_b64 = BASE64_STANDARD.encode(&data);
                        
                        let mut slot = latest_frame.lock().await;
                        *slot = Some(FrameResponse {
                            width,
                            height,
                            jpeg_base64: jpeg_b64,
                        });
                    }
                }
                ProtocolMessage::FrameChunk {
                    sequence,
                    chunk_index,
                    total_chunks,
                    data,
                    width,
                    height,
                    format,
                    ..
                } => {
                    // If chunk belongs to an older frame than currently assembling, ignore
                    if let Some(ref pf) = pending_frame {
                        if sequence < pf.sequence {
                            continue;
                        }
                    }
                    
                    // Largest plausible frame; the count sizes an allocation below
                    const MAX_FRAME_CHUNKS: u32 = 4096;
                    if total_chunks == 0 || total_chunks > MAX_FRAME_CHUNKS {
                        continue;
                    }
                    
                    // Reset if this chunk belongs to a newer frame
                    let should_reset = match &pending_frame {
                        Some(pf) => pf.sequence != sequence,
                        None => true,
                    };
                    
                    if should_reset {
                        pending_frame = Some(PendingChunkedFrame {
                            sequence,
                            total_chunks,
                            chunks: vec![None; total_chunks as usize],
                            received_count: 0,
                            width,
                            height,
                            format,
                        });
                    }
                    
                    if let Some(ref mut pf) = pending_frame {
                        let idx = chunk_index as usize;
                        if idx < pf.chunks.len() && pf.chunks[idx].is_none() {
                            pf.chunks[idx] = Some(data);
                            pf.received_count += 1;
                        }
                        
                        // Check if all chunks for this frame have arrived
                        if pf.received_count == pf.total_chunks {
                            let total_bytes: usize = pf.chunks.iter().map(|c| c.as_ref().map(|v| v.len()).unwrap_or(0)).sum();
                            let mut full_data = Vec::with_capacity(total_bytes);
                            for chunk in pf.chunks.iter() {
                                if let Some(bytes) = chunk {
                                    full_data.extend_from_slice(bytes);
                                }
                            }
                            let w = pf.width;
                            let h = pf.height;
                            let is_h264 = pf.format == FrameFormat::H264;
                            let seq = pf.sequence;
                            pending_frame = None; // Reset for next frame
                            
                            if is_h264 {
                                use base64::prelude::*;
                                let h264_b64 = BASE64_STANDARD.encode(&full_data);
                                let _ = app_handle_clone.emit("h264_frame", serde_json::json!({
                                    "sequence": seq,
                                    "timestamp": 0,
                                    "width": w,
                                    "height": h,
                                    "data_base64": h264_b64,
                                }));
                            } else {
                                use base64::prelude::*;
                                let jpeg_b64 = BASE64_STANDARD.encode(&full_data);
                                
                                let mut slot = latest_frame.lock().await;
                                *slot = Some(FrameResponse {
                                    width: w,
                                    height: h,
                                    jpeg_base64: jpeg_b64,
                                });
                            }
                        }
                    }
                }
                ProtocolMessage::ScreenTile { x, y, width, height, data, .. } => {
                    use base64::prelude::*;
                    let jpeg_b64 = BASE64_STANDARD.encode(&data);
                    let _ = app_handle_clone.emit("screen_tile", serde_json::json!({
                        "x": x,
                        "y": y,
                        "width": width,
                        "height": height,
                        "jpeg_base64": jpeg_b64,
                    }));
                }
                ProtocolMessage::DisplayListResponse { displays } => {
                    info!("Received display list from host: {} displays", displays.len());
                    let _ = app_handle_clone.emit("display_list", displays);
                }
                ProtocolMessage::AudioFrame { sample_rate, channels, data, .. } => {
                    let _ = app_handle_clone.emit("remote_audio_frame", serde_json::json!({
                        "sample_rate": sample_rate,
                        "channels": channels,
                        "data": data,
                    }));
                }
                ProtocolMessage::SessionEnd { reason, .. } => {
                    info!("Remote host ended session: {}", reason);
                    break;
                }
                other => {
                    let reply = handle_file_and_clipboard_msg(
                        &other,
                        true,
                        true,
                        &files,
                        &clip_mgr_for_viewer,
                        &app_handle_clone,
                    ).await;
                    if let Some(reply) = reply {
                        let _ = transport_recv.send_msg(reply).await;
                    }
                }
            }
        }
        
        info!("Viewer session ended");
        files.cancel_all().await;
        let _ = app_handle_clone.emit("peer_disconnected", ());
    }));
    
    let handle = tokio::spawn(async move {
        let _clip_task = viewer_clip_task;
        let _ = (&mut viewer_frame_task.0).await;
    });
    
    {
        let mut app_state = state.lock().await;
        app_state.webrtc_transport = Some(transport);
        app_state.viewer_task = Some(handle);
    }
    
    Ok(format!("Connected to peer {}", remote_peer_id))
}

/// Send a file to connected remote peer (works from either Host or Viewer).
/// Returns once the peer has accepted the file and confirmed it was saved.
#[tauri::command]
async fn send_file(
    file_name: String,
    file_data: Vec<u8>,
    state: tauri::State<'_, Arc<Mutex<AppState>>>,
    app_handle: tauri::AppHandle,
) -> Result<String, String> {
    let (transport, files) = {
        let app_state = state.lock().await;
        let transport = app_state.webrtc_transport.clone().ok_or("No active connection")?;
        (transport, app_state.files.clone())
    };
    if file_data.len() as u64 > files::MAX_FILE_SIZE {
        return Err("File is too large".into());
    }
    
    let transfer_id = format!("{:08x}", rand_id());
    let mut events = files.track_outgoing(&transfer_id).await;
    let result = send_file_data(&transport, &transfer_id, &file_name, &file_data, &mut events, &app_handle).await;
    files.untrack_outgoing(&transfer_id).await;
    
    result?;
    info!("File sent successfully ({} bytes)", file_data.len());
    Ok(format!("Sent file {}", file_name))
}

async fn send_file_data(
    transport: &WebRTCTransport,
    transfer_id: &str,
    file_name: &str,
    file_data: &[u8],
    events: &mut tokio::sync::mpsc::UnboundedReceiver<OutgoingEvent>,
    app_handle: &tauri::AppHandle,
) -> Result<(), String> {
    use tokio::time::{timeout, Duration};
    const CHUNK_SIZE: usize = 32_000;
    const ANSWER_TIMEOUT: Duration = Duration::from_secs(60);
    let end = || ProtocolMessage::FileTransferComplete { transfer_id: transfer_id.to_string() };
    
    transport.send_msg(ProtocolMessage::FileTransferRequest {
        transfer_id: transfer_id.to_string(),
        file_name: file_name.to_string(),
        file_size: file_data.len() as u64,
    }).await.map_err(|e| format!("Failed to send file transfer request: {}", e))?;
    
    match timeout(ANSWER_TIMEOUT, events.recv()).await {
        Ok(Some(OutgoingEvent::Accepted)) => {}
        Ok(Some(_)) => return Err("The other device declined the file".into()),
        Ok(None) => return Err("Disconnected".into()),
        Err(_) => {
            // Ending an unanswered offer withdraws it, which closes the prompt on the other side.
            let _ = transport.send_msg(end()).await;
            return Err("The other device did not answer".into());
        }
    }
    
    let total_chunks = file_data.len().div_ceil(CHUNK_SIZE) as u32;
    for (i, chunk) in file_data.chunks(CHUNK_SIZE).enumerate() {
        // Nothing is expected while sending, so any event or a closed channel means "stop".
        match events.try_recv() {
            Err(tokio::sync::mpsc::error::TryRecvError::Empty) => {}
            Ok(_) => return Err("The other device stopped the transfer".into()),
            Err(_) => return Err("Disconnected".into()),
        }
        transport.send_msg(ProtocolMessage::FileChunk {
            transfer_id: transfer_id.to_string(),
            chunk_index: i as u32,
            total_chunks,
            data: chunk.to_vec(),
        }).await.map_err(|e| format!("Failed to send file chunk: {}", e))?;
        
        let _ = app_handle.emit("file_transfer_progress", serde_json::json!({
            "transfer_id": transfer_id,
            "file_name": file_name,
            "percent": (i as u64 + 1) * 100 / total_chunks as u64,
            "is_sender": true,
        }));
    }
    transport.send_msg(end()).await
        .map_err(|e| format!("Failed to complete file transfer: {}", e))?;
    
    // Chunks may still be queued locally, so allow for a slow link (100 KB/s).
    let save_timeout = Duration::from_secs(60 + file_data.len() as u64 / 100_000);
    match timeout(save_timeout, events.recv()).await {
        Ok(Some(OutgoingEvent::Saved)) => Ok(()),
        Ok(Some(_)) => Err("The other device could not save the file".into()),
        Ok(None) => Err("Disconnected".into()),
        Err(_) => Err("The other device did not confirm the file".into()),
    }
}

/// Accept or decline a file offered by the peer
#[tauri::command]
async fn respond_file_transfer(
    transfer_id: String,
    accepted: bool,
    state: tauri::State<'_, Arc<Mutex<AppState>>>,
) -> Result<(), String> {
    let (transport, files) = {
        let app_state = state.lock().await;
        let transport = app_state.webrtc_transport.clone().ok_or("No active connection")?;
        (transport, app_state.files.clone())
    };
    let result = files.respond(&transfer_id, accepted).await;
    transport.send_msg(ProtocolMessage::FileTransferResponse {
        transfer_id,
        accepted: accepted && result.is_ok(),
    }).await.map_err(|e| format!("Failed to answer file transfer: {}", e))?;
    result
}

/// Stop hosting or disconnect from remote peer
#[tauri::command]
async fn stop_connection(
    state: tauri::State<'_, Arc<Mutex<AppState>>>,
    app_handle: tauri::AppHandle,
) -> Result<String, String> {
    info!("stop_connection called");
    
    // 1. Extract resources and release app_state lock IMMEDIATELY (no async inside lock!)
    let (host_task, viewer_task, transport, latest_frame) = {
        let mut app_state = state.lock().await;
        let ht = app_state.host_task.take();
        let vt = app_state.viewer_task.take();
        let tr = app_state.webrtc_transport.take();
        let lf = app_state.latest_frame.clone();
        app_state.session = None;
        app_state.mode = ConnectionMode::None;
        app_state.remote_peer_id.clear();
        app_state.pending_auth_tx = None;
        app_state.reset_files().await;
        (ht, vt, tr, lf)
    };
    
    // 2. Clear latest frame
    *latest_frame.lock().await = None;
    
    // 3. Abort background worker tasks
    if let Some(h) = host_task {
        h.abort();
    }
    if let Some(h) = viewer_task {
        h.abort();
    }
    
    // 4. Send SessionEnd message and close transport asynchronously in background
    // with a strict 800ms timeout so it NEVER blocks the caller!
    if let Some(tr) = transport {
        tokio::spawn(async move {
            let _ = tr.send_msg(ProtocolMessage::SessionEnd {
                session_id: SessionId::new(),
                reason: "User requested disconnect".to_string(),
            }).await;
            let _ = tokio::time::timeout(tokio::time::Duration::from_millis(800), tr.close()).await;
        });
    }
    
    // 5. Emit peer_disconnected event locally so UI updates instantly
    let _ = app_handle.emit("peer_disconnected", ());
    
    Ok("Disconnected".to_string())
}

/// Get the latest screen frame for UI canvas rendering
#[tauri::command]
async fn get_frame(state: tauri::State<'_, Arc<Mutex<AppState>>>) -> Result<Option<FrameResponse>, String> {
    let app_state = state.lock().await;
    
    // 1. WebRTC P2P session
    {
        let frame = app_state.latest_frame.lock().await.take();
        if frame.is_some() {
            return Ok(frame);
        }
    }
    
    // 2. Legacy QUIC session fallback
    if let Some(session) = &app_state.session {
        let mut session = session.lock().await;
        if let Some(frame) = session.receive_frame().await {
            use base64::prelude::*;
            let jpeg_b64 = BASE64_STANDARD.encode(&frame.data);
            return Ok(Some(FrameResponse {
                width: frame.width,
                height: frame.height,
                jpeg_base64: jpeg_b64,
            }));
        }
    }
    
    Ok(None)
}

/// Forward mouse input event to remote host
#[tauri::command]
async fn send_input(
    event_type: String,
    x: i32,
    y: i32,
    state: tauri::State<'_, Arc<Mutex<AppState>>>,
) -> Result<(), String> {
    let app_state = state.lock().await;
    
    let event = match event_type.as_str() {
        "mouse_move" => InputEvent::MouseMove { x, y },
        "mouse_down" => InputEvent::MouseButton {
            button: MouseButton::Left,
            pressed: true,
        },
        "mouse_up" => InputEvent::MouseButton {
            button: MouseButton::Left,
            pressed: false,
        },
        "right_mouse_down" => InputEvent::MouseButton {
            button: MouseButton::Right,
            pressed: true,
        },
        "right_mouse_up" => InputEvent::MouseButton {
            button: MouseButton::Right,
            pressed: false,
        },
        "mouse_scroll" => InputEvent::MouseScroll {
            delta_x: x,
            delta_y: y,
        },
        _ => return Err(format!("Unknown event type: {}", event_type)),
    };
    
    // Send over WebRTC DataChannel if active
    if let Some(transport) = &app_state.webrtc_transport {
        let now = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap_or_default()
            .as_millis() as u64;

        // When mouse button is clicked, first position cursor at exact (x, y) coordinates
        if event_type == "mouse_down" || event_type == "right_mouse_down" {
            let _ = transport.send_msg(ProtocolMessage::InputEvent {
                timestamp: now,
                event: InputEvent::MouseMove { x, y },
            }).await;
        }

        let msg = ProtocolMessage::InputEvent {
            timestamp: now,
            event: event.clone(),
        };
        if let Err(e) = transport.send_msg(msg).await {
            error!("Failed to send mouse input over WebRTC: {}", e);
        }
    }
    
    // Legacy QUIC session fallback
    if let Some(session) = &app_state.session {
        let mut session = session.lock().await;
        session.send_input(event).await.map_err(|e| e.to_string())?;
    }
    
    Ok(())
}

/// Forward keyboard key press/release event to remote host
#[tauri::command]
async fn send_key(
    key_code: u32,
    pressed: bool,
    state: tauri::State<'_, Arc<Mutex<AppState>>>,
) -> Result<(), String> {
    let app_state = state.lock().await;
    
    if let Some(transport) = &app_state.webrtc_transport {
        let now = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap_or_default()
            .as_millis() as u64;
        let msg = ProtocolMessage::InputEvent {
            timestamp: now,
            event: InputEvent::KeyPress {
                key: KeyCode(key_code),
                pressed,
            },
        };
        if let Err(e) = transport.send_msg(msg).await {
            error!("Failed to send key input over WebRTC: {}", e);
        }
    }
    
    Ok(())
}

/// Select target display for remote host screen capture (multi-monitor)
#[tauri::command]
async fn select_display(
    display_id: u32,
    state: tauri::State<'_, Arc<Mutex<AppState>>>,
) -> Result<(), String> {
    let app_state = state.lock().await;
    if let Some(transport) = &app_state.webrtc_transport {
        let msg = ProtocolMessage::SelectDisplay { display_id };
        transport.send_msg(msg).await.map_err(|e| format!("Failed to send SelectDisplay: {}", e))?;
        info!("Sent SelectDisplay to remote host: {}", display_id);
    }
    Ok(())
}

/// Adjust video codec dynamically ("jpeg" or "h264")
#[tauri::command]
async fn set_video_codec(
    codec: String,
    state: tauri::State<'_, Arc<Mutex<AppState>>>,
) -> Result<String, String> {
    let app_state = state.lock().await;
    let selected_codec = match codec.to_lowercase().as_str() {
        "h264" => CodecType::H264,
        _ => CodecType::Jpeg,
    };
    
    {
        let mut codec_lock = app_state.video_codec.lock().await;
        *codec_lock = selected_codec;
    }

    if let Some(transport) = &app_state.webrtc_transport {
        let msg = ProtocolMessage::SelectCodec { codec: selected_codec };
        let _ = transport.send_msg(msg).await;
        info!("Sent SelectCodec {:?} to peer", selected_codec);
    }
    
    Ok(codec)
}

// Legacy QUIC connection (kept for CLI & compatibility)
#[tauri::command]
async fn connect_agent(
    server_addr: String,
    agent_id: String,
    state: tauri::State<'_, Arc<Mutex<AppState>>>,
) -> Result<String, String> {
    let _ = rustls::crypto::aws_lc_rs::default_provider().install_default();
    
    let client = QuicClient::new().map_err(|e| e.to_string())?;
    let connection = client
        .connect(server_addr.parse().map_err(|e: std::net::AddrParseError| e.to_string())?)
        .await
        .map_err(|e| e.to_string())?;
    
    let transport = rd_transport::QuicTransport::new(connection)
        .await
        .map_err(|e| e.to_string())?;
    
    let mut session = RemoteSession::new(Arc::new(Mutex::new(transport)))
        .await
        .map_err(|e| e.to_string())?;
    
    let session_id = session
        .connect(agent_id.clone())
        .await
        .map_err(|e| e.to_string())?;
    
    let mut app_state = state.lock().await;
    app_state.session = Some(Arc::new(Mutex::new(session)));
    
    Ok(format!("Connected to agent {} with session {}", agent_id, session_id))
}

#[tauri::command]
async fn disconnect(state: tauri::State<'_, Arc<Mutex<AppState>>>) -> Result<String, String> {
    let mut app_state = state.lock().await;
    
    if let Some(session) = &app_state.session {
        session.lock().await.disconnect().await.map_err(|e| e.to_string())?;
        app_state.session = None;
        Ok("Disconnected".to_string())
    } else {
        Err("No active session".to_string())
    }
}

#[derive(serde::Serialize)]
pub struct SystemPermissions {
    pub screen_recording: bool,
    pub accessibility: bool,
}

#[tauri::command]
fn check_permissions() -> SystemPermissions {
    let (screen, a11y) = rd_platform::check_system_permissions();
    SystemPermissions {
        screen_recording: screen,
        accessibility: a11y,
    }
}

#[tauri::command]
fn open_accessibility_settings() {
    rd_platform::open_accessibility_settings();
}

#[cfg_attr(mobile, tauri::mobile_entry_point)]
pub fn run() {
    let _ = rustls::crypto::aws_lc_rs::default_provider().install_default();
    let app_state = Arc::new(Mutex::new(AppState::new()));
    
    tauri::Builder::default()
        .plugin(tauri_plugin_opener::init())
        .manage(app_state.clone())
        .setup(move |app| {
            let app_handle = app.handle().clone();
            tauri::async_runtime::spawn(async move {
                let unattended = app_state.lock().await.unattended.clone();
                let load = move || load_unattended_password(&unattended, &app_handle);
                let _ = tokio::task::spawn_blocking(load).await;
            });
            Ok(())
        })
        .invoke_handler(tauri::generate_handler![
            // P2P WebRTC commands
            start_host,
            connect_peer,
            stop_connection,
            respond_connection_request,
            set_stream_quality,
            set_unattended_password,
            get_unattended_status,
            select_display,
            set_video_codec,
            send_key,
            send_file,
            respond_file_transfer,
            check_permissions,
            open_accessibility_settings,
            // Legacy QUIC commands
            connect_agent,
            disconnect,
            get_frame,
            send_input
        ])
        .run(tauri::generate_context!())
        .expect("error while running tauri application");
}
