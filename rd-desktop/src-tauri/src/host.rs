//! Sharing this device: wait for viewers, let them in, and serve one session at a time.

use std::fs::File;
use std::io::{Read, Seek, Write};
use std::path::PathBuf;
use std::sync::Arc;
use std::time::Duration;

use rd_core::{Channel, InputEvent, ProtocolMessage, SessionPermissions, Transport};
use rd_transport::{ConnectError, HostListener, Offer, WebRTCTransport};
use serde::{Deserialize, Serialize};
use tauri::Manager;
use tokio::sync::{mpsc, Semaphore};
use tokio_util::sync::CancellationToken;
use tracing::{error, info, warn};

use crate::app::{App, HostStatus, ResumePoint, Role, SessionStatus, Slot};
use crate::auth::{self, lock, HostAuth, HostPolicy};
use crate::session::{self, End, Session, Tasks};
use crate::{input, video};

/// Granted when the viewer proves the unattended password. The microphone is never included.
const UNATTENDED: SessionPermissions =
    SessionPermissions { input: true, clipboard: true, files: true, audio: false };
/// How long a viewer may take to come back after the connection broke
pub const RESUME_TIMEOUT: Duration = Duration::from_secs(60);
const MAX_RETRY_DELAY: Duration = Duration::from_secs(30);
/// Viewers connecting or proving who they are at the same time
const MAX_CANDIDATES: usize = 4;

// --- Identity ------------------------------------------------------------------

/// ID under which others find this device, and the secret that keeps it ours
#[derive(Serialize, Deserialize)]
struct Identity {
    peer_id: String,
    token: String,
}

impl Identity {
    fn new() -> Self {
        Self { peer_id: random_peer_id(), token: format!("{:032x}", rand::random::<u128>()) }
    }
}

/// Six hexadecimal digits, e.g. "8F2A1C"
pub fn random_peer_id() -> String {
    format!("{:06X}", rand::random::<u32>() & 0xFF_FFFF)
}

/// Where the identity is kept. The first running copy of the app locks it; others use a temporary
/// identity, or they would take the ID from each other.
struct IdentityFile(Option<File>);

impl IdentityFile {
    fn open(path: PathBuf) -> (Self, Identity) {
        let opened = (|| {
            if let Some(directory) = path.parent() {
                std::fs::create_dir_all(directory)?;
            }
            let mut options = File::options();
            options.read(true).write(true).create(true).truncate(false);
            #[cfg(unix)]
            std::os::unix::fs::OpenOptionsExt::mode(&mut options, 0o600);
            let file = options.open(path)?;
            file.try_lock().map_err(|_| std::io::Error::other("in use by another copy of the app"))?;
            Ok::<_, std::io::Error>(file)
        })();
        let mut file = match opened {
            Ok(file) => file,
            Err(e) => {
                warn!("Using a temporary ID: {}", e);
                return (Self(None), Identity::new());
            }
        };
        let mut text = String::new();
        let stored = file.read_to_string(&mut text).ok().and_then(|_| serde_json::from_str(&text).ok());
        let mut this = Self(Some(file));
        let identity = stored.unwrap_or_else(|| {
            let identity = Identity::new();
            this.save(&identity);
            identity
        });
        (this, identity)
    }

    fn save(&mut self, identity: &Identity) {
        let Some(file) = &mut self.0 else { return };
        let result = (|| {
            file.rewind()?;
            file.set_len(0)?;
            file.write_all(serde_json::to_string(identity)?.as_bytes())
        })();
        if let Err(e) = result {
            warn!("Cannot save the device ID: {}", e);
        }
    }
}

// --- Waiting for viewers ---------------------------------------------------------

/// Stay registered with the signaling server and handle viewers until cancelled.
pub async fn run(app: App, signaling_url: String, cancel: CancellationToken) {
    let status = |peer_id: Option<&str>, error: Option<String>| {
        if !cancel.is_cancelled() {
            app.set_host_status(HostStatus { sharing: true, peer_id: peer_id.map(Into::into), error });
        }
    };
    status(None, None);
    let path = app.handle.path().app_config_dir().unwrap_or_else(|_| std::env::temp_dir()).join("device.json");
    let (mut file, mut identity) = open_identity(path, &cancel).await;
    let candidates = Arc::new(Semaphore::new(MAX_CANDIDATES));
    let mut retry_delay = Duration::from_secs(1);

    loop {
        let registered = tokio::select! {
            registered = HostListener::register(&signaling_url, &identity.peer_id, &identity.token) => registered,
            _ = cancel.cancelled() => return,
        };
        let mut listener = match registered {
            Ok(listener) => listener,
            Err(ConnectError::IdTaken) => {
                identity.peer_id = random_peer_id();
                file.save(&identity);
                continue;
            }
            Err(e) => {
                warn!("Cannot register: {}", e);
                status(None, Some(e.to_string()));
                tokio::select! {
                    _ = tokio::time::sleep(retry_delay) => {}
                    _ = cancel.cancelled() => return,
                }
                retry_delay = (retry_delay * 2).min(MAX_RETRY_DELAY);
                continue;
            }
        };
        retry_delay = Duration::from_secs(1);
        info!("Registered as {}", identity.peer_id);
        status(Some(&identity.peer_id), None);

        loop {
            let offer = tokio::select! {
                offer = listener.next() => offer,
                _ = cancel.cancelled() => return,
            };
            let Ok(offer) = offer else { break };
            match candidates.clone().try_acquire_owned() {
                Ok(permit) => {
                    let app = app.clone();
                    tokio::spawn(async move {
                        let served = async {
                            let transport = offer.accept_or_log().await?;
                            admit(&app, transport).await
                        };
                        let admitted = served.await;
                        drop(permit);
                        if let Some((slot, transport, permissions)) = admitted {
                            serve(&app, slot, transport, permissions).await;
                        }
                    });
                }
                Err(_) => warn!("Ignored a viewer: too many are connecting"),
            }
        }
        status(None, Some(ConnectError::ServerLost.to_string()));
    }
}

/// A previous host task that was just cancelled may still hold the file for a moment
async fn open_identity(path: PathBuf, cancel: &CancellationToken) -> (IdentityFile, Identity) {
    for _ in 0..10 {
        let opened = IdentityFile::open(path.clone());
        if opened.0 .0.is_some() || cancel.is_cancelled() {
            return opened;
        }
        tokio::time::sleep(Duration::from_millis(50)).await;
    }
    IdentityFile::open(path)
}

trait AcceptOrLog {
    async fn accept_or_log(self) -> Option<WebRTCTransport>;
}

impl AcceptOrLog for Offer {
    async fn accept_or_log(self) -> Option<WebRTCTransport> {
        self.accept().await.inspect_err(|e| warn!("Viewer could not connect: {}", e)).ok()
    }
}

/// Find out whether a connected viewer may have a session. Closes the connection if not.
async fn admit(app: &App, mut transport: WebRTCTransport) -> Option<(Slot, WebRTCTransport, SessionPermissions)> {
    let peer = transport.remote_peer_id().to_string();
    let binding = *transport.channel_binding();
    let policy = HostPolicy {
        verifier: lock(&app.unattended).verifier.clone(),
        throttle: &app.throttle,
        resume_key: app.resume_key(),
        busy: app.is_busy(),
    };
    let admitted = match auth::authenticate_viewer(&mut transport, &binding, policy).await {
        Err(_) => None,
        Ok(HostAuth::Resumed) => match app.resume(transport) {
            Ok(()) => return None,
            Err(rejected) => {
                transport = rejected;
                auth::refuse(&mut transport, "The session has ended").await;
                None
            }
        },
        Ok(HostAuth::Password) => match app.begin(SessionStatus::Connecting { peer }) {
            Some(slot) => Some((slot, UNATTENDED)),
            None => {
                auth::refuse(&mut transport, auth::BUSY).await;
                None
            }
        },
        Ok(HostAuth::NeedsApproval { code }) => {
            match app.begin(SessionStatus::Connecting { peer: peer.clone() }) {
                Some(slot) => {
                    let answer = slot.request(peer, code);
                    let permissions = auth::wait_for_approval(&mut transport, answer).await;
                    permissions.map(|permissions| (slot, permissions))
                }
                None => {
                    auth::refuse(&mut transport, auth::BUSY).await;
                    None
                }
            }
        }
    };
    match admitted {
        Some((slot, permissions)) => Some((slot, transport, permissions)),
        None => {
            transport.close_after_flush().await;
            None
        }
    }
}

// --- Session -----------------------------------------------------------------------

/// Serve an admitted viewer to the end, across lost connections.
async fn serve(app: &App, slot: Slot, mut transport: WebRTCTransport, permissions: SessionPermissions) {
    info!("Session with {} started: {:?}", transport.remote_peer_id(), permissions);
    let resume_key = auth::new_resume_key();
    let (connections, mut resumed) = mpsc::channel(1);
    slot.allow_resume(ResumePoint { key: resume_key, connections });

    let message = loop {
        let started = ProtocolMessage::SessionStarted { permissions, resume_key };
        let _ = transport.send(started).await;
        let peer = transport.remote_peer_id().to_string();
        let session = Session::new(transport, permissions);
        slot.activate(session.clone(), Role::Host);
        match run_session(app, &session, &slot.cancel, &mut resumed).await {
            End::Local => break None,
            End::Ended(reason) => break Some(reason),
            End::Replaced(next) => transport = next,
            End::Lost => {
                info!("Lost the connection to {}, waiting for it to come back", peer);
                slot.set(SessionStatus::Reconnecting { peer, role: Role::Host });
                let next = tokio::select! {
                    next = tokio::time::timeout(RESUME_TIMEOUT, resumed.recv()) => next.ok().flatten(),
                    _ = slot.cancel.cancelled() => break None,
                };
                match next {
                    Some(next) => transport = next,
                    None => break Some("The connection was lost".into()),
                }
            }
        }
    };
    info!("Session ended");
    slot.finish(message);
}

async fn run_session(
    app: &App,
    session: &Arc<Session>,
    cancel: &CancellationToken,
    resumed: &mut mpsc::Receiver<WebRTCTransport>,
) -> End {
    let mut tasks = Tasks::new();
    let (video, failed) = video::start(session.clone());
    tasks.spawn(async move {
        // An error means that the thread stopped because the session did
        let reason = failed.await.ok()?;
        Some(End::Ended(reason))
    });
    if session.permissions.audio {
        tasks.spawn(send_audio(session.clone()));
    }

    // Dropping the sender releases everything the viewer still holds down
    let input = session.permissions.input.then(|| match rd_platform::create_input_injector() {
        Ok(injector) => {
            let (tx, rx) = mpsc::channel(64);
            tokio::spawn(input::run(injector, rx));
            Some(tx)
        }
        Err(e) => {
            error!("Remote input is unavailable: {}", e);
            None
        }
    });
    let (control_tx, control) = mpsc::channel(64);
    tasks.spawn(handle_control(control, video, input.flatten()));

    let replacement = async {
        match resumed.recv().await {
            Some(transport) => transport,
            None => std::future::pending().await,
        }
    };
    session::run(app, session, tasks, control_tx, cancel, replacement).await
}

async fn handle_control(
    mut control: mpsc::Receiver<ProtocolMessage>,
    video: video::Control,
    input: Option<mpsc::Sender<InputEvent>>,
) -> Option<End> {
    while let Some(message) = control.recv().await {
        match message {
            ProtocolMessage::InputEvent(event) => {
                let Some(input) = &input else { continue };
                // The viewer's picture shows one monitor; input needs a position on the whole desktop
                let event = match event {
                    InputEvent::MouseMove { x, y } => {
                        let (left, top) = video.origin();
                        InputEvent::MouseMove { x: x.saturating_add(left), y: y.saturating_add(top) }
                    }
                    other => other,
                };
                let _ = input.send(event).await;
                video.send(video::Command::Wake);
            }
            ProtocolMessage::SelectDisplay { display_id } => video.send(video::Command::Display(display_id)),
            ProtocolMessage::SelectCodec { codec } => video.send(video::Command::Codec(codec)),
            ProtocolMessage::SetQuality { quality } => video.send(video::Command::Quality(quality)),
            _ => {}
        }
    }
    None
}

/// Stream the microphone. The session goes on without it if there is none.
async fn send_audio(session: Arc<Session>) -> Option<End> {
    /// About 25 ms of stereo sound
    const PACKET: usize = 4800;
    const MAX_QUEUED: usize = 64 * 1024;

    let (_capture, mut chunks) = rd_platform::AudioCapture::start();
    let mut buffer = Vec::new();
    while let Some(chunk) = chunks.recv().await {
        buffer.extend_from_slice(&chunk.data);
        if buffer.len() < PACKET {
            continue;
        }
        let data = std::mem::take(&mut buffer);
        if session.transport.queued(Channel::Audio).await > MAX_QUEUED {
            continue;
        }
        for part in data.chunks(PACKET * 8) {
            let frame = ProtocolMessage::AudioFrame {
                sample_rate: chunk.sample_rate,
                channels: chunk.channels,
                data: part.to_vec(),
            };
            session.send(frame).await.ok()?;
        }
    }
    None
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_id_is_kept_but_never_shared() {
        let path = std::env::temp_dir().join(format!("rd-id-test-{}", std::process::id())).join("device.json");
        let (mut first, mut identity) = IdentityFile::open(path.clone());
        let (second, other) = IdentityFile::open(path.clone());
        assert!(second.0.is_none());
        assert_ne!(identity.token, other.token);

        identity.peer_id = "ABC123".into();
        first.save(&identity);
        drop(first);
        let (_file, restored) = IdentityFile::open(path.clone());
        assert_eq!((restored.peer_id, restored.token), (identity.peer_id, identity.token));
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            assert_eq!(path.metadata().unwrap().permissions().mode() & 0o777, 0o600);
        }
        std::fs::remove_dir_all(path.parent().unwrap()).unwrap();
    }
}
