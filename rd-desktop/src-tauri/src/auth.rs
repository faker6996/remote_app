//! Session authentication.
//!
//! Three ways in, all tied to the DTLS certificates in use (`channel_binding`), so a hostile
//! signaling server cannot sit in the middle:
//!
//! * **Password** (unattended): OPAQUE. The password never leaves the viewer, and an observer or
//!   a fake host learns nothing it could replay. Each connection allows one online guess.
//! * **Approval** (attended): both screens show a 6-digit code. The viewer commits to its nonce
//!   before seeing the host's, so an interceptor gets a single 1-in-a-million try instead of
//!   being able to search for certificates that produce matching codes.
//! * **Resume**: after a lost connection, both ends prove that they know the key the host handed out
//!   when the session started.

use std::future::Future;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use hmac::{Hmac, Mac};
use opaque_ke::argon2::Argon2;
use opaque_ke::rand::{rngs::OsRng, RngCore};
use opaque_ke::{
    CipherSuite, ClientLogin, ClientLoginFinishParameters, ClientRegistration,
    ClientRegistrationFinishParameters, CredentialFinalization, CredentialRequest,
    CredentialResponse, ServerLogin, ServerLoginParameters, ServerRegistration, ServerSetup,
};
use rd_core::{ProtocolMessage, SessionPermissions, Transport, PROTOCOL_VERSION};
use sha2::{Digest, Sha256};
use tracing::{info, warn};

pub const MIN_PASSWORD_CHARS: usize = 8;

/// Limit for each handshake message.
const STEP_TIMEOUT: Duration = Duration::from_secs(15);
/// How long the host user has to answer the prompt.
pub const APPROVAL_TIMEOUT: Duration = Duration::from_secs(60);

const CREDENTIAL_ID: &[u8] = b"unattended-access";

struct Suite;

impl CipherSuite for Suite {
    type OprfCs = opaque_ke::Ristretto255;
    type KeyExchange = opaque_ke::TripleDh<opaque_ke::Ristretto255, sha2::Sha512>;
    type Ksf = Argon2<'static>;
}

// --- Password ----------------------------------------------------------------

/// What the host stores instead of the password.
pub struct PasswordVerifier {
    setup: ServerSetup<Suite>,
    registration: ServerRegistration<Suite>,
}

impl PasswordVerifier {
    /// Slow on purpose (Argon2); call it from a blocking thread.
    pub fn create(password: &str) -> Result<Self, String> {
        let err = |e| format!("Cannot process password: {e:?}");
        let setup = ServerSetup::<Suite>::new(&mut OsRng);
        let client = ClientRegistration::<Suite>::start(&mut OsRng, password.as_bytes()).map_err(err)?;
        let server = ServerRegistration::<Suite>::start(&setup, client.message, CREDENTIAL_ID).map_err(err)?;
        let upload = client
            .state
            .finish(
                &mut OsRng,
                password.as_bytes(),
                server.message,
                ClientRegistrationFinishParameters::default(),
            )
            .map_err(err)?;
        Ok(Self { setup, registration: ServerRegistration::finish(upload.message) })
    }

    pub fn to_bytes(&self) -> Vec<u8> {
        let setup = self.setup.serialize();
        let mut out = vec![STORAGE_VERSION];
        out.extend_from_slice(&(setup.len() as u16).to_be_bytes());
        out.extend_from_slice(&setup);
        out.extend_from_slice(&self.registration.serialize());
        out
    }

    pub fn from_bytes(bytes: &[u8]) -> Option<Self> {
        let (header, rest) = bytes.split_at_checked(3)?;
        if header[0] != STORAGE_VERSION {
            return None;
        }
        let (setup, registration) = rest.split_at_checked(u16::from_be_bytes([header[1], header[2]]) as usize)?;
        Some(Self {
            setup: ServerSetup::deserialize(setup).ok()?,
            registration: ServerRegistration::deserialize(registration).ok()?,
        })
    }

    fn start(&self, request: &[u8], binding: &[u8]) -> Option<(ServerLogin<Suite>, Vec<u8>)> {
        let result = ServerLogin::start(
            &mut OsRng,
            &self.setup,
            Some(self.registration.clone()),
            CredentialRequest::deserialize(request).ok()?,
            CREDENTIAL_ID,
            server_parameters(binding),
        )
        .ok()?;
        Some((result.state, result.message.serialize().to_vec()))
    }
}

const STORAGE_VERSION: u8 = 1;

fn server_parameters(binding: &[u8]) -> ServerLoginParameters<'_, '_> {
    ServerLoginParameters { context: Some(binding), ..Default::default() }
}

/// Counts password attempts for this device. Peer IDs are free to change, so it is not per peer.
#[derive(Default)]
pub struct Throttle {
    failures: u32,
    locked_until: Option<Instant>,
}

impl Throttle {
    const FREE_ATTEMPTS: u32 = 5;
    const FIRST_LOCK: Duration = Duration::from_secs(30);
    const MAX_LOCK: Duration = Duration::from_secs(3600);

    /// Count an attempt as failed before answering it: the viewer can tell from our answer
    /// whether its guess was right and simply hang up. `succeeded` clears the count.
    fn begin(&mut self, now: Instant) -> Result<(), Duration> {
        if let Some(wait) = self.locked_until.and_then(|t| t.checked_duration_since(now)).filter(|d| !d.is_zero()) {
            return Err(wait);
        }
        self.failures = self.failures.saturating_add(1);
        if self.failures >= Self::FREE_ATTEMPTS {
            let doublings = (self.failures - Self::FREE_ATTEMPTS).min(16);
            self.locked_until = Some(now + (Self::FIRST_LOCK * (1 << doublings)).min(Self::MAX_LOCK));
        }
        Ok(())
    }

    pub fn succeeded(&mut self) {
        *self = Self::default();
    }
}

// --- Verification code -------------------------------------------------------

type Nonce = [u8; 32];

fn random_nonce() -> Nonce {
    let mut nonce = Nonce::default();
    OsRng.fill_bytes(&mut nonce);
    nonce
}

fn commitment(viewer_nonce: &Nonce) -> [u8; 32] {
    Sha256::new().chain_update(b"rd-verify-commit-v1").chain_update(viewer_nonce).finalize().into()
}

fn verification_code(binding: &[u8; 32], viewer_nonce: &Nonce, host_nonce: &Nonce) -> String {
    let hash = Sha256::new()
        .chain_update(b"rd-verify-code-v1")
        .chain_update(binding)
        .chain_update(viewer_nonce)
        .chain_update(host_nonce)
        .finalize();
    let n = u64::from_be_bytes(hash[..8].try_into().expect("8 bytes")) % 1_000_000;
    format!("{:03} {:03}", n / 1000, n % 1000)
}

// --- Resuming ----------------------------------------------------------------

pub type ResumeKey = [u8; 32];

pub fn new_resume_key() -> ResumeKey {
    random_nonce()
}

/// The certificates, and so `binding`, are new for each connection: a proof works only once. The
/// role keeps one side from echoing the other's proof.
fn resume_mac(key: &ResumeKey, role: &str, binding: &[u8; 32]) -> Hmac<Sha256> {
    let mut mac = Hmac::<Sha256>::new_from_slice(key).expect("any key length works");
    mac.update(b"rd-resume-v1");
    mac.update(role.as_bytes());
    mac.update(binding);
    mac
}

// --- Handshake ---------------------------------------------------------------

#[derive(Debug, PartialEq, Eq)]
pub enum HostAuth {
    /// The viewer proved it knows the password.
    Password,
    /// The local user must decide; show them this code.
    NeedsApproval { code: String },
    /// The viewer of the current session is back on a new connection.
    Resumed,
}

/// What the host accepts right now
pub struct HostPolicy<'a> {
    pub verifier: Option<Arc<PasswordVerifier>>,
    pub throttle: &'a Mutex<Throttle>,
    /// Key of the session that may be resumed
    pub resume_key: Option<ResumeKey>,
    /// No new session is possible
    pub busy: bool,
}

pub const BUSY: &str = "The other device is already in a session";

/// Host side. On error the viewer has been told why and the connection should be closed.
pub async fn authenticate_viewer<T: Transport>(
    transport: &mut T,
    binding: &[u8; 32],
    policy: HostPolicy<'_>,
) -> Result<HostAuth, String> {
    let result = host_handshake(transport, binding, policy).await;
    if let Err(reason) = &result {
        warn!("Viewer not authenticated: {}", reason);
        refuse(transport, reason).await;
    }
    result
}

async fn host_handshake<T: Transport>(
    transport: &mut T,
    binding: &[u8; 32],
    policy: HostPolicy<'_>,
) -> Result<HostAuth, String> {
    check_version(transport).await?;
    match receive(transport).await? {
        ProtocolMessage::Resume { proof } => {
            let key = policy.resume_key.ok_or(SESSION_OVER)?;
            resume_mac(&key, "viewer", binding).verify_slice(&proof).map_err(|_| SESSION_OVER)?;
            let proof = resume_mac(&key, "host", binding).finalize().into_bytes().into();
            send(transport, ProtocolMessage::ResumeAccepted { proof }).await?;
            Ok(HostAuth::Resumed)
        }
        _ if policy.busy => Err(BUSY.into()),
        ProtocolMessage::PasswordStart { message } => {
            let verifier = policy.verifier.ok_or("Password access is not enabled on the other device")?;
            lock(policy.throttle).begin(Instant::now()).map_err(|wait| {
                format!("Too many password attempts. Try again in {} seconds", wait.as_secs() + 1)
            })?;
            let (state, challenge) = verifier.start(&message, binding).ok_or("Invalid password request")?;
            send(transport, ProtocolMessage::PasswordChallenge { message: challenge }).await?;

            let ProtocolMessage::PasswordFinish { message } = receive(transport).await? else {
                return Err("Wrong password".into());
            };
            CredentialFinalization::deserialize(&message)
                .and_then(|m| state.finish(m, server_parameters(binding)))
                .map_err(|_| "Wrong password")?;
            lock(policy.throttle).succeeded();
            info!("Viewer authenticated by password");
            Ok(HostAuth::Password)
        }
        ProtocolMessage::VerifyCommit { commitment: committed } => {
            let host_nonce = random_nonce();
            send(transport, ProtocolMessage::VerifyNonce { nonce: host_nonce }).await?;
            let ProtocolMessage::VerifyNonce { nonce: viewer_nonce } = receive(transport).await? else {
                return Err("Unexpected message".into());
            };
            if commitment(&viewer_nonce) != committed {
                return Err("Verification failed".into());
            }
            Ok(HostAuth::NeedsApproval { code: verification_code(binding, &viewer_nonce, &host_nonce) })
        }
        _ => Err("Unexpected message".into()),
    }
}

const SESSION_OVER: &str = "The session has ended";

/// Both sides begin with this, so that different versions fail with a clear message.
async fn check_version<T: Transport>(transport: &mut T) -> Result<(), String> {
    send(transport, ProtocolMessage::Hello { version: PROTOCOL_VERSION }).await?;
    match receive(transport).await? {
        ProtocolMessage::Hello { version: PROTOCOL_VERSION } => Ok(()),
        ProtocolMessage::Hello { .. } => {
            Err("The two devices run different versions of the app. Update both and try again".into())
        }
        other => Err(refusal(other)),
    }
}

/// Wait for the local user's answer. Gives up early if the viewer leaves, since the viewer has
/// nothing to say until it is let in.
pub async fn wait_for_approval<T: Transport, A>(
    transport: &mut T,
    answer: impl Future<Output = Option<A>>,
) -> Option<A> {
    let answer = tokio::select! {
        answer = tokio::time::timeout(APPROVAL_TIMEOUT, answer) => answer.ok().flatten(),
        _ = transport.receive() => return None,
    };
    if answer.is_none() {
        refuse(transport, "The connection was declined").await;
    }
    answer
}

/// How the viewer gets in
#[derive(Clone)]
pub enum Credentials {
    Password(String),
    /// The host user decides
    Approval,
    Resume(ResumeKey),
}

#[derive(Debug, PartialEq, Eq)]
pub struct Admission {
    pub permissions: SessionPermissions,
    pub resume_key: ResumeKey,
}

/// Viewer side: returns once the host has let us in. `on_code` receives the code to display
/// while the host user decides.
pub async fn authenticate_to_host<T: Transport>(
    transport: &mut T,
    binding: &[u8; 32],
    credentials: Credentials,
    on_code: impl FnOnce(String),
) -> Result<Admission, String> {
    check_version(transport).await?;
    let mut wait = STEP_TIMEOUT;
    match credentials {
        Credentials::Password(password) => prove_password(transport, binding, password).await?,
        Credentials::Approval => {
            let nonce = random_nonce();
            send(transport, ProtocolMessage::VerifyCommit { commitment: commitment(&nonce) }).await?;
            let host_nonce = match receive(transport).await? {
                ProtocolMessage::VerifyNonce { nonce } => nonce,
                other => return Err(refusal(other)),
            };
            send(transport, ProtocolMessage::VerifyNonce { nonce }).await?;
            on_code(verification_code(binding, &nonce, &host_nonce));
            wait += APPROVAL_TIMEOUT;
        }
        Credentials::Resume(key) => {
            let proof = resume_mac(&key, "viewer", binding).finalize().into_bytes().into();
            send(transport, ProtocolMessage::Resume { proof }).await?;
            match receive(transport).await? {
                ProtocolMessage::ResumeAccepted { proof } => resume_mac(&key, "host", binding)
                    .verify_slice(&proof)
                    .map_err(|_| "The other device could not prove its identity")?,
                other => return Err(refusal(other)),
            }
        }
    }
    match receive_within(transport, wait).await? {
        ProtocolMessage::SessionStarted { permissions, resume_key } => Ok(Admission { permissions, resume_key }),
        other => Err(refusal(other)),
    }
}

async fn prove_password<T: Transport>(transport: &mut T, binding: &[u8; 32], password: String) -> Result<(), String> {
    let login = ClientLogin::<Suite>::start(&mut OsRng, password.as_bytes())
        .map_err(|e| format!("Cannot process password: {e:?}"))?;
    send(transport, ProtocolMessage::PasswordStart { message: login.message.serialize().to_vec() }).await?;
    let challenge = match receive(transport).await? {
        ProtocolMessage::PasswordChallenge { message } => message,
        other => return Err(refusal(other)),
    };

    let binding = *binding;
    let state = login.state;
    let finished = tokio::task::spawn_blocking(move || {
        let params = ClientLoginFinishParameters::new(Some(&binding), Default::default(), None);
        let response = CredentialResponse::deserialize(&challenge).ok()?;
        let result = state.finish(&mut OsRng, password.as_bytes(), response, params).ok()?;
        Some(result.message.serialize().to_vec())
    })
    .await
    .map_err(|e| e.to_string())?;

    match finished {
        Some(message) => send(transport, ProtocolMessage::PasswordFinish { message }).await,
        None => {
            // Also the result when someone intercepts the connection
            refuse(transport, "Wrong password").await;
            Err("Wrong password".into())
        }
    }
}

fn refusal(message: ProtocolMessage) -> String {
    match message {
        ProtocolMessage::SessionEnd { reason } => reason,
        _ => "Unexpected answer from the other device".into(),
    }
}

async fn send<T: Transport>(transport: &mut T, message: ProtocolMessage) -> Result<(), String> {
    transport.send(message).await.map_err(|e| format!("Connection lost: {e}"))
}

async fn receive<T: Transport>(transport: &mut T) -> Result<ProtocolMessage, String> {
    receive_within(transport, STEP_TIMEOUT).await
}

async fn receive_within<T: Transport>(transport: &mut T, limit: Duration) -> Result<ProtocolMessage, String> {
    match tokio::time::timeout(limit, transport.receive()).await {
        Ok(result) => result.map_err(|e| format!("Connection lost: {e}")),
        Err(_) => Err("The other device did not answer".into()),
    }
}

/// Tell the other device why the connection ends
pub async fn refuse<T: Transport>(transport: &mut T, reason: &str) {
    let _ = transport.send(ProtocolMessage::SessionEnd { reason: reason.into() }).await;
}

pub fn lock<T>(mutex: &Mutex<T>) -> std::sync::MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(|e| e.into_inner())
}

// --- Storage -----------------------------------------------------------------

/// The verifier lives in the OS keychain. These calls can block on an unlock dialog, so run them
/// on a blocking thread.
pub mod storage {
    use super::PasswordVerifier;

    const SERVICE: &str = "com.bachtv.rd";
    const USER: &str = "unattended-access";

    pub fn load() -> Result<Option<PasswordVerifier>, String> {
        match keyring::Entry::new(SERVICE, USER).and_then(|e| e.get_secret()) {
            Ok(bytes) => PasswordVerifier::from_bytes(&bytes).map(Some).ok_or("stored data is damaged".into()),
            Err(keyring::Error::NoEntry) => Ok(None),
            Err(e) => Err(e.to_string()),
        }
    }

    pub fn save(verifier: &PasswordVerifier) -> Result<(), String> {
        keyring::Entry::new(SERVICE, USER)
            .and_then(|e| e.set_secret(&verifier.to_bytes()))
            .map_err(|e| e.to_string())
    }

    pub fn delete() -> Result<(), String> {
        match keyring::Entry::new(SERVICE, USER).and_then(|e| e.delete_credential()) {
            Ok(()) | Err(keyring::Error::NoEntry) => Ok(()),
            Err(e) => Err(e.to_string()),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use rd_core::TransportError;
    use std::sync::LazyLock;
    use tokio::sync::mpsc;

    const BINDING: [u8; 32] = [7; 32];
    static VERIFIER: LazyLock<Arc<PasswordVerifier>> =
        LazyLock::new(|| Arc::new(PasswordVerifier::create("correct horse").unwrap()));

    struct Pipe {
        tx: mpsc::UnboundedSender<ProtocolMessage>,
        rx: mpsc::UnboundedReceiver<ProtocolMessage>,
    }

    fn pipe() -> (Pipe, Pipe) {
        let (a, ra) = mpsc::unbounded_channel();
        let (b, rb) = mpsc::unbounded_channel();
        (Pipe { tx: a, rx: rb }, Pipe { tx: b, rx: ra })
    }

    #[async_trait::async_trait]
    impl Transport for Pipe {
        async fn send(&mut self, message: ProtocolMessage) -> Result<(), TransportError> {
            self.tx.send(message).map_err(|_| TransportError::Closed)
        }
        async fn receive(&mut self) -> Result<ProtocolMessage, TransportError> {
            self.rx.recv().await.ok_or(TransportError::Closed)
        }
    }

    const ADMISSION: Admission = Admission {
        permissions: SessionPermissions { input: true, clipboard: true, files: true, audio: false },
        resume_key: [5; 32],
    };

    fn policy(verifier: Option<Arc<PasswordVerifier>>, throttle: &Mutex<Throttle>) -> HostPolicy<'_> {
        HostPolicy { verifier, throttle, resume_key: None, busy: false }
    }

    fn password(password: &str) -> Credentials {
        Credentials::Password(password.into())
    }

    /// Run both sides; the host accepts whatever passes authentication.
    async fn run(
        credentials: Credentials,
        policy: HostPolicy<'_>,
        viewer_binding: [u8; 32],
    ) -> (Result<HostAuth, String>, Result<Admission, String>, Option<String>) {
        let (mut host, mut viewer) = pipe();
        let mut shown = None;
        let host_side = async {
            let result = authenticate_viewer(&mut host, &BINDING, policy).await;
            if result.is_ok() {
                let Admission { permissions, resume_key } = ADMISSION;
                send(&mut host, ProtocolMessage::SessionStarted { permissions, resume_key }).await.unwrap();
            }
            result
        };
        let viewer_side =
            authenticate_to_host(&mut viewer, &viewer_binding, credentials, |code| shown = Some(code));
        let (h, v) = tokio::join!(host_side, viewer_side);
        (h, v, shown)
    }

    async fn hello(pipe: &mut Pipe) {
        pipe.send(ProtocolMessage::Hello { version: PROTOCOL_VERSION }).await.unwrap();
    }

    #[tokio::test]
    async fn password_login() {
        let throttle = Mutex::default();
        let (h, v, _) = run(password("correct horse"), policy(Some(VERIFIER.clone()), &throttle), BINDING).await;
        assert_eq!((h, v), (Ok(HostAuth::Password), Ok(ADMISSION)));

        let (h, v, _) = run(password("wrong horse"), policy(Some(VERIFIER.clone()), &throttle), BINDING).await;
        assert!(h.is_err());
        assert_eq!(v, Err("Wrong password".into()));

        let (h, v, _) = run(password("correct horse"), policy(None, &throttle), BINDING).await;
        assert!(h.is_err());
        assert!(v.unwrap_err().contains("not enabled"));
    }

    #[tokio::test]
    async fn correct_password_fails_when_intercepted() {
        // Different certificates on the two legs give the two ends different bindings
        let (h, v, _) = run(password("correct horse"), policy(Some(VERIFIER.clone()), &Mutex::default()), [8; 32]).await;
        assert!(h.is_err() && v.is_err());
    }

    #[tokio::test]
    async fn verifier_survives_storage() {
        let bytes = VERIFIER.to_bytes();
        let restored = Arc::new(PasswordVerifier::from_bytes(&bytes).unwrap());
        let (h, ..) = run(password("correct horse"), policy(Some(restored), &Mutex::default()), BINDING).await;
        assert_eq!(h, Ok(HostAuth::Password));
        for bad in [&b""[..], &bytes[..2], &bytes[..bytes.len() - 1], &[2, 0, 0]] {
            assert!(PasswordVerifier::from_bytes(bad).is_none());
        }
        // Fits the smallest keychain limit (Windows: 2560 bytes)
        assert!(bytes.len() < 2560);
    }

    #[tokio::test]
    async fn hanging_up_after_the_challenge_still_counts() {
        let throttle = Mutex::default();
        for _ in 0..Throttle::FREE_ATTEMPTS {
            let (mut host, mut viewer) = pipe();
            hello(&mut viewer).await;
            let start = ClientLogin::<Suite>::start(&mut OsRng, b"guess").unwrap().message.serialize().to_vec();
            viewer.send(ProtocolMessage::PasswordStart { message: start }).await.unwrap();
            drop(viewer.tx);
            assert!(authenticate_viewer(&mut host, &BINDING, policy(Some(VERIFIER.clone()), &throttle)).await.is_err());
        }
        // Even the right password has to wait now
        let (h, v, _) = run(password("correct horse"), policy(Some(VERIFIER.clone()), &throttle), BINDING).await;
        assert!(h.is_err());
        assert!(v.unwrap_err().contains("Too many"));
    }

    #[test]
    fn throttle_backs_off_and_recovers() {
        let mut t = Throttle::default();
        let mut now = Instant::now();
        for _ in 0..5 {
            t.begin(now).unwrap();
        }
        let mut waits = vec![];
        for _ in 0..9 {
            let wait = t.begin(now).unwrap_err();
            waits.push(wait.as_secs());
            now += wait;
            t.begin(now).unwrap();
        }
        assert_eq!(waits, [30, 60, 120, 240, 480, 960, 1920, 3600, 3600]);
        t.succeeded();
        assert!(t.begin(now).is_ok());
    }

    #[tokio::test]
    async fn codes_match_only_without_interception() {
        let (h, v, code) = run(Credentials::Approval, policy(None, &Mutex::default()), BINDING).await;
        assert_eq!(v, Ok(ADMISSION));
        assert_eq!(h, Ok(HostAuth::NeedsApproval { code: code.clone().unwrap() }));
        assert_eq!(code.unwrap().len(), 7);

        let (h, _, code) = run(Credentials::Approval, policy(None, &Mutex::default()), [8; 32]).await;
        assert_ne!(h, Ok(HostAuth::NeedsApproval { code: code.unwrap() }));
    }

    #[tokio::test]
    async fn viewer_cannot_change_its_nonce_after_committing() {
        let (mut host, mut viewer) = pipe();
        hello(&mut viewer).await;
        viewer.send(ProtocolMessage::VerifyCommit { commitment: commitment(&[1; 32]) }).await.unwrap();
        viewer.send(ProtocolMessage::VerifyNonce { nonce: [2; 32] }).await.unwrap();
        assert!(authenticate_viewer(&mut host, &BINDING, policy(None, &Mutex::default())).await.is_err());
    }

    #[tokio::test]
    async fn prompt_closes_when_the_viewer_leaves() {
        let (mut host, viewer) = pipe();
        drop(viewer);
        let never = std::future::pending::<Option<()>>();
        let answer = tokio::time::timeout(Duration::from_secs(1), wait_for_approval(&mut host, never)).await;
        assert_eq!(answer, Ok(None));
    }

    #[tokio::test]
    async fn skipping_authentication_is_refused() {
        for first in [
            ProtocolMessage::SelectDisplay { display_id: 0 },
            ProtocolMessage::Resume { proof: [0; 32] },
            ProtocolMessage::ClipboardSync { text: "x".into() },
            ProtocolMessage::PasswordFinish { message: vec![] },
            ProtocolMessage::PasswordStart { message: vec![1, 2, 3] },
        ] {
            let (mut host, mut viewer) = pipe();
            hello(&mut viewer).await;
            viewer.send(first).await.unwrap();
            assert!(authenticate_viewer(&mut host, &BINDING, policy(Some(VERIFIER.clone()), &Mutex::default())).await.is_err());
            assert!(matches!(viewer.receive().await, Ok(ProtocolMessage::Hello { .. })));
            assert!(matches!(viewer.receive().await, Ok(ProtocolMessage::SessionEnd { .. })));
        }
    }

    #[tokio::test]
    async fn sessions_resume_only_with_the_right_key_on_the_same_connection() {
        let throttle = Mutex::default();
        let resumable = |key| HostPolicy { resume_key: key, busy: true, ..policy(None, &throttle) };
        let (h, v, _) = run(Credentials::Resume([5; 32]), resumable(Some([5; 32])), BINDING).await;
        assert_eq!((h, v), (Ok(HostAuth::Resumed), Ok(ADMISSION)));

        for (key, binding) in [(Some([6; 32]), BINDING), (None, BINDING), (Some([5; 32]), [8; 32])] {
            let (h, v, _) = run(Credentials::Resume([5; 32]), resumable(key), binding).await;
            assert!(h.is_err() && v.is_err());
        }

        // A host that does not know the key cannot pretend to
        let (mut host, mut viewer) = pipe();
        hello(&mut host).await;
        host.send(ProtocolMessage::ResumeAccepted { proof: [0; 32] }).await.unwrap();
        let result = authenticate_to_host(&mut viewer, &BINDING, Credentials::Resume([5; 32]), |_| ()).await;
        assert!(result.is_err());
    }

    #[tokio::test]
    async fn busy_hosts_and_other_versions_say_so() {
        let throttle = Mutex::default();
        let busy = HostPolicy { busy: true, ..policy(Some(VERIFIER.clone()), &throttle) };
        let (_, v, _) = run(password("correct horse"), busy, BINDING).await;
        assert_eq!(v, Err(BUSY.into()));
        assert_eq!(lock(&throttle).failures, 0);

        let (mut host, mut viewer) = pipe();
        host.send(ProtocolMessage::Hello { version: PROTOCOL_VERSION + 1 }).await.unwrap();
        let result = authenticate_to_host(&mut viewer, &BINDING, Credentials::Approval, |_| ()).await;
        assert!(result.unwrap_err().contains("different versions"));
    }
}
