//! Viewing another device: connect, and reconnect when the network drops out.

use std::sync::atomic::Ordering;
use std::sync::Arc;
use std::time::Duration;

use rd_core::{Channel, ProtocolMessage};
use rd_transport::WebRTCTransport;
use serde_json::json;
use tokio::sync::mpsc;
use tokio::time::Instant;
use tokio_util::sync::CancellationToken;
use tracing::{info, warn};

use crate::app::{App, DisplayList, RemoteScreen, Role, SessionStatus, Slot};
use crate::auth::{self, lock, Admission, Credentials};
use crate::host::{random_peer_id, RESUME_TIMEOUT};
use crate::session::{self, End, Session, Tasks};

const RETRY_DELAY: Duration = Duration::from_secs(1);

/// Why there is no connection
enum Failure {
    Cancelled,
    /// Might work later
    NoConnection(String),
    Refused(String),
}

/// View `peer` until the session ends.
pub async fn run(app: App, slot: Slot, signaling_url: String, peer: String, password: Option<String>) {
    let credentials = password.map_or(Credentials::Approval, Credentials::Password);
    let mut connection = match connect(&slot, &signaling_url, &peer, credentials).await {
        Ok(connection) => connection,
        Err(Failure::Cancelled) => return,
        Err(Failure::NoConnection(reason) | Failure::Refused(reason)) => {
            warn!("Cannot connect: {}", reason);
            return slot.finish(Some(reason));
        }
    };
    info!("Session with {} started", peer);
    lock(&app.video).display = None;

    let message = loop {
        let (transport, Admission { permissions, resume_key }) = connection;
        let session = Session::new(transport, permissions);
        app.media.clear();
        *lock(&app.remote_screen) = RemoteScreen::default();
        slot.activate(session.clone(), Role::Viewer);
        match run_session(&app, &session, &slot.cancel).await {
            End::Local | End::Replaced(_) => break None,
            End::Ended(reason) => break Some(reason),
            End::Lost => {
                info!("Lost the connection to {}, trying again", peer);
                slot.set(SessionStatus::Reconnecting { peer: peer.clone(), role: Role::Viewer });
                match reconnect(&slot, &signaling_url, &peer, Credentials::Resume(resume_key)).await {
                    Ok(resumed) => connection = resumed,
                    Err(Failure::Cancelled) => break None,
                    Err(Failure::NoConnection(_)) => break Some("The connection was lost".into()),
                    Err(Failure::Refused(reason)) => break Some(reason),
                }
            }
        }
    };
    info!("Session ended");
    app.media.clear();
    slot.finish(message);
}

async fn reconnect(
    slot: &Slot,
    signaling_url: &str,
    peer: &str,
    credentials: Credentials,
) -> Result<(WebRTCTransport, Admission), Failure> {
    let deadline = Instant::now() + RESUME_TIMEOUT;
    loop {
        match connect(slot, signaling_url, peer, credentials.clone()).await {
            Err(Failure::NoConnection(reason)) if Instant::now() < deadline => {
                info!("Not connected yet: {}", reason);
                tokio::select! {
                    _ = tokio::time::sleep(RETRY_DELAY) => {}
                    _ = slot.cancel.cancelled() => return Err(Failure::Cancelled),
                }
            }
            other => return other,
        }
    }
}

async fn connect(
    slot: &Slot,
    signaling_url: &str,
    peer: &str,
    credentials: Credentials,
) -> Result<(WebRTCTransport, Admission), Failure> {
    let mut attempt = tokio::spawn({
        let (url, peer) = (signaling_url.to_string(), peer.to_string());
        async move { WebRTCTransport::connect(&url, &random_peer_id(), &peer).await }
    });
    let mut transport = tokio::select! {
        result = &mut attempt => match result {
            Ok(Ok(transport)) => transport,
            Ok(Err(e)) => return Err(Failure::NoConnection(e.to_string())),
            Err(e) => return Err(Failure::NoConnection(e.to_string())),
        },
        _ = slot.cancel.cancelled() => {
            // A connection has to be closed properly, so wait for it in the background
            tokio::spawn(async move {
                if let Ok(Ok(transport)) = attempt.await {
                    transport.close().await;
                }
            });
            return Err(Failure::Cancelled);
        }
    };

    let binding = *transport.channel_binding();
    let on_code = |code| slot.set(SessionStatus::Verifying { peer: peer.to_string(), code });
    let admitted = tokio::select! {
        result = auth::authenticate_to_host(&mut transport, &binding, credentials, on_code) => {
            result.map_err(Failure::Refused)
        }
        _ = slot.cancel.cancelled() => Err(Failure::Cancelled),
    };
    match admitted {
        Ok(admission) => Ok((transport, admission)),
        Err(failure) => {
            tokio::spawn(async move { transport.close_after_flush().await });
            Err(failure)
        }
    }
}

async fn run_session(app: &App, session: &Arc<Session>, cancel: &CancellationToken) -> End {
    let settings = *lock(&app.video);
    let wanted = [
        settings.display.map(|display_id| ProtocolMessage::SelectDisplay { display_id }),
        Some(ProtocolMessage::SetQuality { quality: settings.quality }),
        Some(ProtocolMessage::SelectCodec { codec: settings.codec }),
    ];
    for message in wanted.into_iter().flatten() {
        let _ = session.send(message).await;
    }

    let mut tasks = Tasks::new();
    tasks.spawn(receive_video(app.clone(), session.clone()));
    tasks.spawn(receive_audio(app.clone(), session.clone()));
    let (control_tx, control) = mpsc::channel(16);
    tasks.spawn(handle_control(app.clone(), control));
    session::run(app, session, tasks, control_tx, cancel, std::future::pending()).await
}

async fn receive_video(app: App, session: Arc<Session>) -> Option<End> {
    while let Some(message) = session.recv(Channel::Video).await {
        match message {
            ProtocolMessage::ScreenFrame { sequence, width, height, codec, data } => {
                app.media.push_frame(sequence, width, height, codec, data);
            }
            ProtocolMessage::ScreenTile { sequence, x, y, width, height, data } => {
                app.media.push_tile(sequence, [x, y, width, height], data);
            }
            _ => {}
        }
    }
    Some(End::Lost)
}

async fn receive_audio(app: App, session: Arc<Session>) -> Option<End> {
    while let Some(message) = session.recv(Channel::Audio).await {
        if let ProtocolMessage::AudioFrame { sample_rate, channels, data } = message {
            if !app.audio_muted.load(Ordering::Relaxed) {
                app.media.push_audio(sample_rate, channels, data);
            }
        }
    }
    Some(End::Lost)
}

async fn handle_control(app: App, mut control: mpsc::Receiver<ProtocolMessage>) -> Option<End> {
    while let Some(message) = control.recv().await {
        match message {
            ProtocolMessage::DisplayList { displays, selected } => {
                let sizes: Vec<_> = displays.iter().map(|d| format!("{}x{}", d.width, d.height)).collect();
                info!("Monitors of the other device: {}", sizes.join(", "));
                let list = DisplayList { displays, selected };
                lock(&app.remote_screen).displays = Some(list.clone());
                app.emit("display_list", list);
            }
            ProtocolMessage::CursorShape(shape) if shape.is_valid() => {
                lock(&app.remote_screen).cursor = Some(shape.clone());
                app.emit("cursor_shape", shape);
            }
            ProtocolMessage::CursorPosition { x, y } => app.emit("cursor_position", json!({ "x": x, "y": y })),
            _ => {}
        }
    }
    None
}
