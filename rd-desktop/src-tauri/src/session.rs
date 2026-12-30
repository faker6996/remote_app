//! What both ends of a session do: keep the connection under watch, share the clipboard, transfer
//! files. The host and the viewer add their own tasks.

use std::future::Future;
use std::sync::atomic::{AtomicU32, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use rd_core::{Channel, ProtocolMessage, SessionPermissions};
use rd_transport::WebRTCTransport;
use serde::Serialize;
use serde_json::json;
use tokio::sync::mpsc;
use tokio::task::JoinSet;
use tokio_util::sync::CancellationToken;
use tracing::{error, info};

use crate::app::App;
use crate::auth::lock;
use crate::files::{FileTransfers, OutgoingEvent};

const PING_INTERVAL: Duration = Duration::from_secs(1);
/// Tell the user that the connection has trouble
const UNSTABLE_AFTER: Duration = Duration::from_secs(3);
/// Give up this connection and try a new one
const LOST_AFTER: Duration = Duration::from_secs(8);

pub struct Session {
    pub transport: WebRTCTransport,
    pub files: FileTransfers,
    pub permissions: SessionPermissions,
    pub link: Link,
}

impl Session {
    pub fn new(transport: WebRTCTransport, permissions: SessionPermissions) -> Arc<Self> {
        Arc::new(Self {
            transport,
            files: FileTransfers::new(crate::download_dir()),
            permissions,
            link: Link { started: Instant::now(), last_heard: Mutex::new(Instant::now()), rtt_ms: AtomicU32::new(0) },
        })
    }

    pub async fn send(&self, message: ProtocolMessage) -> Result<(), String> {
        self.transport.send_msg(&message).await.map_err(|e| e.to_string())
    }

    pub async fn recv(&self, channel: Channel) -> Option<ProtocolMessage> {
        let message = self.transport.recv(channel).await.ok()?;
        *lock(&self.link.last_heard) = Instant::now();
        Some(message)
    }
}

/// Health of the connection
pub struct Link {
    started: Instant,
    last_heard: Mutex<Instant>,
    rtt_ms: AtomicU32,
}

impl Link {
    /// Time for a message to the other device and back; zero until known
    pub fn rtt(&self) -> Duration {
        Duration::from_millis(self.rtt_ms.load(Ordering::Relaxed).into())
    }

    fn now(&self) -> u64 {
        self.started.elapsed().as_millis() as u64
    }

    fn pong(&self, sent: u64) {
        let rtt = self.now().saturating_sub(sent).min(60_000) as u32;
        self.rtt_ms.store(rtt, Ordering::Relaxed);
    }

    fn silence(&self) -> Duration {
        lock(&self.last_heard).elapsed()
    }
}

/// Mirrored by LinkStatus in rd-desktop/src/backend.ts
#[derive(Clone, Serialize)]
struct LinkStatus {
    rtt_ms: u128,
    unstable: bool,
}

/// Why a session is over
pub enum End {
    /// The user here ended it
    Local,
    /// The other side ended it, or it cannot go on
    Ended(String),
    /// The connection broke
    Lost,
    /// The viewer is back on a new connection
    Replaced(WebRTCTransport),
}

/// Tasks of a session. The first one that returns an `End` ends the session.
pub type Tasks = JoinSet<Option<End>>;

/// Run the session until it ends, then clean up. Control messages that are not handled here go to
/// `control`. Messages from the peer are untrusted.
pub async fn run(
    app: &App,
    session: &Arc<Session>,
    mut tasks: Tasks,
    control: mpsc::Sender<ProtocolMessage>,
    cancel: &CancellationToken,
    replacement: impl Future<Output = WebRTCTransport>,
) -> End {
    tasks.spawn(receive_control(app.clone(), session.clone(), control));
    tasks.spawn(receive_files(app.clone(), session.clone()));
    tasks.spawn(send_pings(session.clone()));
    tasks.spawn(watch_link(app.clone(), session.clone()));
    if session.permissions.clipboard {
        share_clipboard(app, session);
    }

    let end = tokio::select! {
        end = first_end(&mut tasks) => end,
        _ = cancel.cancelled() => End::Local,
        transport = replacement => End::Replaced(transport),
    };

    app.clipboard.unwatch();
    tasks.shutdown().await;
    session.files.cancel_all().await;
    // Telling the other side can take a moment; nobody needs to wait for it
    let transport = session.transport.clone();
    let reason = match &end {
        End::Local => Some("The other person ended the session".to_string()),
        End::Ended(reason) => Some(reason.clone()),
        End::Lost | End::Replaced(_) => None,
    };
    tokio::spawn(async move {
        if let Some(reason) = reason {
            let goodbye = ProtocolMessage::SessionEnd { reason };
            let _ = tokio::time::timeout(Duration::from_secs(1), transport.send_msg(&goodbye)).await;
        }
        transport.close_after_flush().await;
        drop(transport);
        // Let the last tasks of the connection finish first
        tokio::time::sleep(Duration::from_secs(2)).await;
        let _ = tokio::task::spawn_blocking(release_memory).await;
    });
    end
}

/// Give the memory of the video and network buffers back to the system. By itself, glibc keeps tens
/// of megabytes for later, which an app that waits for days does not need.
fn release_memory() {
    #[cfg(all(target_os = "linux", target_env = "gnu"))]
    // SAFETY: may be called at any time from any thread
    unsafe {
        libc::malloc_trim(0);
    }
}

async fn first_end(tasks: &mut Tasks) -> End {
    while let Some(result) = tasks.join_next().await {
        match result {
            Ok(Some(end)) => return end,
            Ok(None) => {}
            Err(e) => error!("A session task failed: {}", e),
        }
    }
    End::Lost
}

async fn send_pings(session: Arc<Session>) -> Option<End> {
    loop {
        let ping = ProtocolMessage::Ping { nonce: session.link.now() };
        if session.send(ping).await.is_err() {
            return Some(End::Lost);
        }
        tokio::time::sleep(PING_INTERVAL).await;
    }
}

async fn watch_link(app: App, session: Arc<Session>) -> Option<End> {
    loop {
        tokio::time::sleep(PING_INTERVAL).await;
        let silence = session.link.silence();
        if silence > LOST_AFTER {
            info!("Heard nothing for {:?}, giving up the connection", silence);
            return Some(End::Lost);
        }
        let status = LinkStatus { rtt_ms: session.link.rtt().as_millis(), unstable: silence > UNSTABLE_AFTER };
        app.emit("link_status", status);
    }
}

fn share_clipboard(app: &App, session: &Arc<Session>) {
    let session = Arc::downgrade(session);
    let runtime = tokio::runtime::Handle::current();
    app.clipboard.watch(move |text| {
        if let Some(session) = session.upgrade() {
            runtime.spawn(async move { session.send(ProtocolMessage::ClipboardSync { text }).await });
        }
    });
}

async fn receive_control(app: App, session: Arc<Session>, control: mpsc::Sender<ProtocolMessage>) -> Option<End> {
    while let Some(message) = session.recv(Channel::Control).await {
        match message {
            ProtocolMessage::Ping { nonce } => {
                if session.send(ProtocolMessage::Pong { nonce }).await.is_err() {
                    break;
                }
            }
            ProtocolMessage::Pong { nonce } => session.link.pong(nonce),
            ProtocolMessage::SessionEnd { reason } => {
                info!("The other device ended the session: {}", reason);
                return Some(End::Ended(reason));
            }
            ProtocolMessage::ClipboardSync { text } => {
                if session.permissions.clipboard {
                    app.clipboard.set_text(text);
                    app.emit("clipboard_synced", ());
                }
            }
            other => {
                if control.send(other).await.is_err() {
                    break;
                }
            }
        }
    }
    Some(End::Lost)
}

async fn receive_files(app: App, session: Arc<Session>) -> Option<End> {
    while let Some(message) = session.recv(Channel::Files).await {
        if let Some(reply) = handle_file_message(&app, &session, message).await {
            if session.send(reply).await.is_err() {
                break;
            }
        }
    }
    Some(End::Lost)
}

/// Returns the reply to send, if any.
async fn handle_file_message(app: &App, session: &Session, message: ProtocolMessage) -> Option<ProtocolMessage> {
    let files = &session.files;
    let reject = |transfer_id| Some(ProtocolMessage::FileTransferResponse { transfer_id, accepted: false });
    let report_failure = |transfer_id: &str, failure: crate::files::Failure| {
        error!("File transfer failed: {}", failure.reason);
        app.emit(
            "file_transfer_failed",
            json!({ "transfer_id": transfer_id, "file_name": failure.file_name, "reason": failure.reason }),
        );
    };

    match message {
        ProtocolMessage::FileTransferRequest { transfer_id, .. } if !session.permissions.files => {
            info!("File transfer refused: not permitted in this session");
            return reject(transfer_id);
        }
        ProtocolMessage::FileTransferRequest { transfer_id, file_name, file_size } => {
            match files.offer(&transfer_id, &file_name, file_size).await {
                Ok(name) => app.emit(
                    "file_transfer_request",
                    json!({ "transfer_id": transfer_id, "file_name": name, "file_size": file_size }),
                ),
                Err(e) => {
                    error!("File offer refused: {}", e);
                    return reject(transfer_id);
                }
            }
        }
        ProtocolMessage::FileTransferResponse { transfer_id, accepted } => {
            let event = if accepted { OutgoingEvent::Accepted } else { OutgoingEvent::Rejected };
            files.notify_outgoing(&transfer_id, event).await;
        }
        ProtocolMessage::FileChunk { transfer_id, data } => match files.chunk(&transfer_id, &data).await {
            Ok(Some(progress)) => report_progress(app, &transfer_id, &progress.file_name, progress.percent, false),
            Ok(None) => {}
            Err(failure) => {
                report_failure(&transfer_id, failure);
                return reject(transfer_id);
            }
        },
        ProtocolMessage::FileTransferComplete { transfer_id } => {
            // The receiver echoes this message once the file is on disk.
            if files.notify_outgoing(&transfer_id, OutgoingEvent::Saved).await {
                return None;
            }
            match files.complete(&transfer_id).await {
                Ok(Some(saved)) => {
                    info!("Received a file of {} bytes", saved.size);
                    app.emit(
                        "file_transfer_complete",
                        json!({ "transfer_id": transfer_id, "file_name": saved.file_name, "saved_path": saved.path }),
                    );
                    return Some(ProtocolMessage::FileTransferComplete { transfer_id });
                }
                Ok(None) => {}
                Err(failure) => {
                    report_failure(&transfer_id, failure);
                    return reject(transfer_id);
                }
            }
        }
        _ => {}
    }
    None
}

pub fn report_progress(app: &App, transfer_id: &str, file_name: &str, percent: u32, is_sender: bool) {
    app.emit(
        "file_transfer_progress",
        json!({ "transfer_id": transfer_id, "file_name": file_name, "percent": percent, "is_sender": is_sender }),
    );
}
