//! State of the running app: at most one session, as host or as viewer, and whether this device
//! is shared. The UI only mirrors what is reported from here.

use std::sync::{Arc, Mutex};

use rd_core::{CodecType, CursorShape, DisplayInfo, SessionPermissions, StreamQuality};
use rd_platform::ClipboardService;
use rd_transport::WebRTCTransport;
use serde::Serialize;
use tauri::Emitter;
use tokio::sync::{mpsc, oneshot};
use tokio_util::sync::CancellationToken;

use crate::auth::{lock, PasswordVerifier, ResumeKey, Throttle};
use crate::media::MediaQueue;
use crate::session::Session;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum Role {
    Host,
    Viewer,
}

/// Mirrored by SessionStatus in rd-desktop/src/backend.ts
#[derive(Clone, Debug, PartialEq, Serialize)]
#[serde(tag = "state", rename_all = "lowercase")]
pub enum SessionStatus {
    Idle {
        /// Why the last session or attempt ended, unless the user here ended it
        message: Option<String>,
    },
    Connecting {
        peer: String,
    },
    /// Viewer: the host user has to compare the code and accept
    Verifying {
        peer: String,
        code: String,
    },
    /// Host: the user here has to compare the code and accept
    Requested {
        peer: String,
        code: String,
    },
    Active {
        peer: String,
        role: Role,
        permissions: SessionPermissions,
    },
    Reconnecting {
        peer: String,
        role: Role,
    },
}

#[derive(Clone, Debug, Default, Serialize)]
pub struct HostStatus {
    pub sharing: bool,
    /// Others can only connect while the signaling server knows this device
    pub peer_id: Option<String>,
    pub error: Option<String>,
}

/// What this device asks for as the viewer; kept when a session reconnects
#[derive(Clone, Copy)]
pub struct VideoSettings {
    pub codec: CodecType,
    pub quality: StreamQuality,
    pub display: Option<u32>,
}

/// The monitors of the other device
#[derive(Clone, Serialize)]
pub struct DisplayList {
    pub displays: Vec<DisplayInfo>,
    pub selected: u32,
}

/// What the host said about its screen. It does so once, maybe before the UI listens.
#[derive(Clone, Default, Serialize)]
pub struct RemoteScreen {
    pub displays: Option<DisplayList>,
    pub cursor: Option<CursorShape>,
}

/// Password access to this device
#[derive(Default)]
pub struct Unattended {
    pub verifier: Option<Arc<PasswordVerifier>>,
    /// Set once the user changes the password, so a slow keychain read cannot undo that.
    pub changed: bool,
}

/// Lets the viewer of the current host session come back on a new connection
pub struct ResumePoint {
    pub key: ResumeKey,
    pub connections: mpsc::Sender<WebRTCTransport>,
}

struct Current {
    /// Ends the session or the attempt; `None` when idle
    cancel: Option<CancellationToken>,
    status: SessionStatus,
    session: Option<Arc<Session>>,
    /// Answer to `SessionStatus::Requested`
    answer: Option<oneshot::Sender<Option<SessionPermissions>>>,
    resume: Option<ResumePoint>,
}

pub struct Inner {
    pub handle: tauri::AppHandle,
    pub clipboard: ClipboardService,
    pub media: MediaQueue,
    pub video: Mutex<VideoSettings>,
    pub remote_screen: Mutex<RemoteScreen>,
    pub audio_muted: std::sync::atomic::AtomicBool,
    pub unattended: Mutex<Unattended>,
    pub throttle: Mutex<Throttle>,
    current: Mutex<Current>,
    host_status: Mutex<HostStatus>,
    host_task: Mutex<Option<CancellationToken>>,
}

#[derive(Clone)]
pub struct App(Arc<Inner>);

impl std::ops::Deref for App {
    type Target = Inner;

    fn deref(&self) -> &Inner {
        &self.0
    }
}

impl App {
    pub fn new(handle: tauri::AppHandle) -> Self {
        Self(Arc::new(Inner {
            handle,
            clipboard: ClipboardService::start(),
            media: MediaQueue::default(),
            video: Mutex::new(VideoSettings {
                codec: CodecType::H264,
                quality: StreamQuality::default(),
                display: None,
            }),
            remote_screen: Mutex::default(),
            audio_muted: true.into(),
            unattended: Mutex::default(),
            throttle: Mutex::default(),
            current: Mutex::new(Current {
                cancel: None,
                status: SessionStatus::Idle { message: None },
                session: None,
                answer: None,
                resume: None,
            }),
            host_status: Mutex::default(),
            host_task: Mutex::default(),
        }))
    }

    pub fn emit(&self, event: &str, payload: impl Serialize + Clone) {
        if let Err(e) = self.handle.emit(event, payload) {
            tracing::warn!("Cannot emit {}: {}", event, e);
        }
    }

    // --- Session -----------------------------------------------------------

    /// Reserve the only session. `None` if there is one already.
    pub fn begin(&self, status: SessionStatus) -> Option<Slot> {
        let mut current = lock(&self.current);
        if current.cancel.is_some() {
            return None;
        }
        let cancel = CancellationToken::new();
        current.cancel = Some(cancel.clone());
        self.report(&mut current, status);
        Some(Slot { app: self.clone(), cancel, message: None })
    }

    pub fn is_busy(&self) -> bool {
        lock(&self.current).cancel.is_some()
    }

    /// End the current session or attempt, if any
    pub fn stop_session(&self) {
        if let Some(cancel) = &lock(&self.current).cancel {
            cancel.cancel();
        }
    }

    /// End the session if this device is the viewer
    pub fn stop_viewing(&self) {
        let is_host = match self.session_status() {
            SessionStatus::Idle { .. } | SessionStatus::Requested { .. } => true,
            SessionStatus::Active { role, .. } | SessionStatus::Reconnecting { role, .. } => role == Role::Host,
            SessionStatus::Connecting { .. } | SessionStatus::Verifying { .. } => false,
        };
        if !is_host {
            self.stop_session();
        }
    }

    pub fn session(&self) -> Result<Arc<Session>, String> {
        lock(&self.current).session.clone().ok_or_else(|| "There is no active session".to_string())
    }

    pub fn session_status(&self) -> SessionStatus {
        lock(&self.current).status.clone()
    }

    /// The user's answer to a connection request; `None` declines it
    pub fn answer_request(&self, permissions: Option<SessionPermissions>) {
        if let Some(answer) = lock(&self.current).answer.take() {
            let _ = answer.send(permissions);
        }
    }

    pub fn resume_key(&self) -> Option<ResumeKey> {
        lock(&self.current).resume.as_ref().map(|r| r.key)
    }

    /// Continue the current session on a new connection. Gives it back if the session just ended.
    pub fn resume(&self, transport: WebRTCTransport) -> Result<(), WebRTCTransport> {
        match &lock(&self.current).resume {
            Some(resume) => resume.connections.try_send(transport).map_err(|e| e.into_inner()),
            None => Err(transport),
        }
    }

    fn report(&self, current: &mut Current, status: SessionStatus) {
        // Whoever sits here must notice that someone wants to see the screen, or does so already
        if matches!(status, SessionStatus::Requested { .. } | SessionStatus::Active { role: Role::Host, .. }) {
            crate::background::show_window(&self.handle);
        }
        // Emitting under the lock keeps the events in order
        self.emit("session_status", status.clone());
        current.status = status;
    }

    // --- Sharing this device -------------------------------------------------

    pub fn host_status(&self) -> HostStatus {
        lock(&self.host_status).clone()
    }

    pub fn set_host_status(&self, status: HostStatus) {
        let mut current = lock(&self.host_status);
        self.emit("host_status", status.clone());
        *current = status;
    }

    /// Replace the task that waits for viewers; cancels the previous one
    pub fn replace_host_task(&self, task: Option<CancellationToken>) {
        if let Some(previous) = std::mem::replace(&mut *lock(&self.host_task), task) {
            previous.cancel();
        }
    }
}

/// The right to run the session. The app is idle again once this is dropped.
pub struct Slot {
    app: App,
    pub cancel: CancellationToken,
    message: Option<String>,
}

impl Slot {
    pub fn set(&self, status: SessionStatus) {
        let mut current = lock(&self.app.current);
        current.session = None;
        current.answer = None;
        self.app.report(&mut current, status);
    }

    pub fn activate(&self, session: Arc<Session>, role: Role) {
        let status = SessionStatus::Active {
            peer: session.transport.remote_peer_id().to_string(),
            role,
            permissions: session.permissions,
        };
        let mut current = lock(&self.app.current);
        current.session = Some(session);
        current.answer = None;
        self.app.report(&mut current, status);
    }

    /// Ask the user. Resolves to `None` if they decline or end the attempt.
    pub async fn request(&self, peer: String, code: String) -> Option<SessionPermissions> {
        let (tx, rx) = oneshot::channel();
        {
            let mut current = lock(&self.app.current);
            current.answer = Some(tx);
            self.app.report(&mut current, SessionStatus::Requested { peer, code });
        }
        tokio::select! {
            answer = rx => answer.ok().flatten(),
            _ = self.cancel.cancelled() => None,
        }
    }

    pub fn allow_resume(&self, point: ResumePoint) {
        lock(&self.app.current).resume = Some(point);
    }

    /// Release the slot and tell the user why the session ended
    pub fn finish(mut self, message: Option<String>) {
        self.message = message;
    }
}

impl Drop for Slot {
    fn drop(&mut self) {
        let mut current = lock(&self.app.current);
        current.cancel = None;
        current.session = None;
        current.answer = None;
        current.resume = None;
        let message = self.message.take();
        self.app.report(&mut current, SessionStatus::Idle { message });
    }
}
