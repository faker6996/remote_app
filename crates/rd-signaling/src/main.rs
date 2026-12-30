//! WebRTC Signaling Server
//! 
//! Lightweight server for exchanging SDP offers/answers and ICE candidates
//! between peers to establish WebRTC P2P connections.
//!
//! A peer ID belongs to the first connection that registers it. Only a connection that presents
//! the same secret token can replace it, so nobody can take over the ID of an online device.

use axum::{
    extract::{
        ws::{Message, WebSocket, WebSocketUpgrade},
        Path, State,
    },
    response::IntoResponse,
    routing::get,
    Json, Router,
};
use dashmap::{mapref::entry::Entry, DashMap};
use serde::{Deserialize, Serialize};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::Arc;
use std::time::Duration;
use tokio::sync::mpsc;
use tokio::time::Instant;
use tracing::{debug, info, warn};

/// An SDP for a single data channel is about 1 KB.
const MAX_MESSAGE_SIZE: usize = 64 * 1024;
const MAX_ID_LEN: usize = 32;
const MAX_TOKEN_LEN: usize = 128;
/// Messages queued for one peer before new ones are dropped.
const OUTBOX_SIZE: usize = 256;
const PING_INTERVAL: Duration = Duration::from_secs(20);
/// A peer that stays silent this long (it must at least answer pings) is gone.
const PEER_TIMEOUT: Duration = Duration::from_secs(60);

/// Signaling message types (must match rd-transport)
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(tag = "type")]
pub enum SignalMessage {
    /// Register as a peer
    Register {
        peer_id: String,
        /// Secret that lets the same device reclaim this ID after losing its connection
        #[serde(default)]
        token: String,
    },
    
    /// SDP Offer from caller
    Offer { peer_id: String, sdp: String },
    
    /// SDP Answer from callee
    Answer { peer_id: String, sdp: String },
    
    /// ICE Candidate
    IceCandidate { 
        peer_id: String, 
        candidate: String,
        sdp_mid: Option<String>,
        sdp_mline_index: Option<u16>,
    },
    
    /// Peer registered successfully
    Registered { peer_id: String },
    
    /// Error message
    Error {
        #[serde(default)]
        code: ErrorCode,
        message: String,
    },
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
pub enum ErrorCode {
    #[default]
    Other,
    /// The ID is in use by another device
    IdTaken,
    /// The target of an offer is not online
    PeerNotFound,
}

/// Connected peer info
struct PeerInfo {
    /// Distinguishes this connection from an earlier one with the same ID
    connection: u64,
    token: String,
    tx: mpsc::Sender<SignalMessage>,
}

/// Shared application state
#[derive(Clone, Default)]
struct AppState {
    /// Map of peer_id -> PeerInfo
    peers: Arc<DashMap<String, PeerInfo>>,
    next_connection: Arc<AtomicU64>,
}

/// Generate a short peer ID (like AnyDesk)
fn generate_peer_id() -> String {
    use rand::Rng;
    let mut rng = rand::thread_rng();
    let id: u32 = rng.gen_range(100_000..999_999);
    format!("{}", id)
}

/// REST endpoint to get a new peer ID
async fn get_peer_id() -> Json<serde_json::Value> {
    let peer_id = generate_peer_id();
    Json(serde_json::json!({ "peer_id": peer_id }))
}

/// REST endpoint to check if peer exists
async fn check_peer(
    State(state): State<AppState>,
    Path(peer_id): Path<String>,
) -> Json<serde_json::Value> {
    let exists = state.peers.contains_key(&peer_id);
    Json(serde_json::json!({ "exists": exists }))
}

/// WebSocket handler for signaling
async fn ws_handler(
    ws: WebSocketUpgrade,
    State(state): State<AppState>,
) -> impl IntoResponse {
    ws.max_message_size(MAX_MESSAGE_SIZE).on_upgrade(move |socket| handle_socket(socket, state))
}

/// One WebSocket connection
struct Connection {
    id: u64,
    /// Set once registered
    peer_id: Option<String>,
    tx: mpsc::Sender<SignalMessage>,
}

async fn handle_socket(mut socket: WebSocket, state: AppState) {
    let (tx, mut rx) = mpsc::channel::<SignalMessage>(OUTBOX_SIZE);
    let mut conn = Connection {
        id: state.next_connection.fetch_add(1, Ordering::Relaxed),
        peer_id: None,
        tx,
    };
    let mut ping = tokio::time::interval(PING_INTERVAL);
    let mut last_seen = Instant::now();
    
    loop {
        let outgoing = tokio::select! {
            msg = socket.recv() => {
                last_seen = Instant::now();
                match msg {
                    Some(Ok(Message::Text(text))) => match serde_json::from_str(&text) {
                        Ok(signal) => handle_signal(&state, &mut conn, signal),
                        Err(e) => Some(error(ErrorCode::Other, format!("Invalid message: {}", e))),
                    },
                    Some(Ok(Message::Close(_))) | Some(Err(_)) | None => break,
                    Some(Ok(_)) => None,
                }
            }
            
            // Messages from other peers. The channel stays open: `conn` holds a sender.
            msg = rx.recv() => msg,
            
            _ = ping.tick() => {
                if last_seen.elapsed() > PEER_TIMEOUT || socket.send(Message::Ping(Vec::new())).await.is_err() {
                    break;
                }
                // Stop serving a connection whose ID was reclaimed by a newer one
                if conn.peer_id.as_ref().is_some_and(|id| !owns(&state, id, conn.id)) {
                    break;
                }
                None
            }
        };
        
        if let Some(signal) = outgoing {
            let Ok(text) = serde_json::to_string(&signal) else { continue };
            if socket.send(Message::Text(text)).await.is_err() {
                break;
            }
        }
    }
    
    // Only remove our own registration, not one that replaced it
    if let Some(id) = conn.peer_id {
        if state.peers.remove_if(&id, |_, p| p.connection == conn.id).is_some() {
            info!("Peer {} disconnected", id);
        }
    }
}

fn owns(state: &AppState, peer_id: &str, connection: u64) -> bool {
    state.peers.get(peer_id).is_some_and(|p| p.connection == connection)
}

fn error(code: ErrorCode, message: impl Into<String>) -> SignalMessage {
    SignalMessage::Error { code, message: message.into() }
}

/// Process a message from a client. Returns the reply for that client, if any.
fn handle_signal(state: &AppState, conn: &mut Connection, signal: SignalMessage) -> Option<SignalMessage> {
    if let SignalMessage::Register { peer_id, token } = signal {
        return Some(register(state, conn, peer_id, token));
    }
    
    let Some(sender) = conn.peer_id.clone().filter(|id| owns(state, id, conn.id)) else {
        return Some(error(ErrorCode::Other, "Register first"));
    };
    
    // `peer_id` is the target on the way in and the sender on the way out
    let is_offer = matches!(signal, SignalMessage::Offer { .. });
    let (target, msg) = match signal {
        SignalMessage::Offer { peer_id, sdp } => (peer_id, SignalMessage::Offer { peer_id: sender, sdp }),
        SignalMessage::Answer { peer_id, sdp } => (peer_id, SignalMessage::Answer { peer_id: sender, sdp }),
        SignalMessage::IceCandidate { peer_id, candidate, sdp_mid, sdp_mline_index } => (
            peer_id,
            SignalMessage::IceCandidate { peer_id: sender, candidate, sdp_mid, sdp_mline_index },
        ),
        _ => return Some(error(ErrorCode::Other, "Unexpected message")),
    };
    
    let delivered = state.peers.get(&target).is_some_and(|p| p.tx.try_send(msg).is_ok());
    if !delivered {
        debug!("Peer {:?} is not reachable", target);
    }
    // The caller is waiting for an answer, so tell it right away
    (is_offer && !delivered).then(|| error(ErrorCode::PeerNotFound, format!("{} is not online", target)))
}

fn register(state: &AppState, conn: &mut Connection, peer_id: String, token: String) -> SignalMessage {
    if conn.peer_id.is_some() {
        return error(ErrorCode::Other, "Already registered");
    }
    if peer_id.is_empty() || peer_id.len() > MAX_ID_LEN || token.len() > MAX_TOKEN_LEN {
        return error(ErrorCode::Other, "Invalid registration");
    }
    
    let info = PeerInfo { connection: conn.id, token, tx: conn.tx.clone() };
    match state.peers.entry(peer_id.clone()) {
        Entry::Vacant(e) => {
            e.insert(info);
        }
        Entry::Occupied(mut e) => {
            // An empty token never matches: such a registration cannot be reclaimed
            if info.token.is_empty() || !same_token(&e.get().token, &info.token) {
                warn!("Refused registration: ID {} is in use", peer_id);
                return error(ErrorCode::IdTaken, "This ID is in use by another device");
            }
            e.insert(info);
        }
    }
    
    info!("Peer {} registered", peer_id);
    conn.peer_id = Some(peer_id.clone());
    SignalMessage::Registered { peer_id }
}

/// Compare without leaking the position of the first difference
fn same_token(a: &str, b: &str) -> bool {
    a.len() == b.len() && a.bytes().zip(b.bytes()).fold(0, |acc, (x, y)| acc | (x ^ y)) == 0
}

fn router(state: AppState) -> Router {
    Router::new()
        .route("/peer-id", get(get_peer_id))
        .route("/peer/:peer_id", get(check_peer))
        .route("/ws", get(ws_handler))
        .with_state(state)
}

#[tokio::main]
async fn main() {
    // Initialize tracing
    tracing_subscriber::fmt()
        .with_env_filter(
            tracing_subscriber::EnvFilter::from_default_env()
                .add_directive("rd_signaling=info".parse().unwrap())
        )
        .init();

    let app = router(AppState::default());

    let addr = "0.0.0.0:3030";
    info!("🚀 Signaling server running on {}", addr);
    info!("   WebSocket: ws://{}/ws", addr);
    info!("   REST: http://{}/peer-id", addr);

    let listener = tokio::net::TcpListener::bind(addr).await.unwrap();
    axum::serve(listener, app).await.unwrap();
}

#[cfg(test)]
mod tests {
    use super::*;
    use futures_util::{SinkExt, StreamExt};
    use tokio_tungstenite::{connect_async, tungstenite::Message as WsMessage, MaybeTlsStream, WebSocketStream};

    struct Client(WebSocketStream<MaybeTlsStream<tokio::net::TcpStream>>);

    impl Client {
        async fn connect(url: &str) -> Self {
            Self(connect_async(url).await.unwrap().0)
        }
        async fn send(&mut self, msg: SignalMessage) {
            self.0.send(WsMessage::Text(serde_json::to_string(&msg).unwrap())).await.unwrap();
        }
        async fn recv(&mut self) -> SignalMessage {
            let next = async {
                loop {
                    if let WsMessage::Text(text) = self.0.next().await.unwrap().unwrap() {
                        return serde_json::from_str(&text).unwrap();
                    }
                }
            };
            tokio::time::timeout(Duration::from_secs(5), next).await.expect("no reply")
        }
        async fn register(&mut self, id: &str, token: &str) -> SignalMessage {
            self.send(SignalMessage::Register { peer_id: id.into(), token: token.into() }).await;
            self.recv().await
        }
        async fn offer(&mut self, target: &str) {
            self.send(SignalMessage::Offer { peer_id: target.into(), sdp: "sdp".into() }).await;
        }
    }

    async fn serve() -> (String, AppState) {
        let state = AppState::default();
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let url = format!("ws://{}/ws", listener.local_addr().unwrap());
        let app = router(state.clone());
        tokio::spawn(async move { axum::serve(listener, app).await.unwrap() });
        (url, state)
    }

    fn code(msg: &SignalMessage) -> Option<ErrorCode> {
        match msg {
            SignalMessage::Error { code, .. } => Some(*code),
            _ => None,
        }
    }

    #[tokio::test]
    async fn online_id_cannot_be_taken_over() {
        let (url, _) = serve().await;
        let mut host = Client::connect(&url).await;
        let mut thief = Client::connect(&url).await;
        let mut viewer = Client::connect(&url).await;
        assert_eq!(code(&host.register("HOST", "secret").await), None);
        for token in ["", "guess!", "secret2"] {
            assert_eq!(code(&thief.register("HOST", token).await), Some(ErrorCode::IdTaken));
        }

        // Offers still reach the real host, with the verified sender ID
        viewer.register("VIEWER", "x").await;
        viewer.offer("HOST").await;
        assert!(matches!(host.recv().await, SignalMessage::Offer { peer_id, .. } if peer_id == "VIEWER"));
    }

    #[tokio::test]
    async fn registration_without_token_is_protected_too() {
        let (url, _) = serve().await;
        let mut host = Client::connect(&url).await;
        let mut thief = Client::connect(&url).await;
        assert_eq!(code(&host.register("HOST", "").await), None);
        assert_eq!(code(&thief.register("HOST", "").await), Some(ErrorCode::IdTaken));
    }

    #[tokio::test]
    async fn owner_reclaims_id_and_old_connection_cannot_remove_it() {
        let (url, state) = serve().await;
        let mut old = Client::connect(&url).await;
        let mut new = Client::connect(&url).await;
        let mut viewer = Client::connect(&url).await;
        old.register("HOST", "secret").await;
        assert_eq!(code(&new.register("HOST", "secret").await), None);
        viewer.register("VIEWER", "x").await;

        // The replaced connection can neither act as HOST nor unregister it by closing
        old.offer("VIEWER").await;
        assert_eq!(code(&old.recv().await), Some(ErrorCode::Other));
        old.0.close(None).await.unwrap();
        tokio::time::sleep(Duration::from_millis(100)).await;
        assert!(state.peers.contains_key("HOST"));
        viewer.offer("HOST").await;
        assert!(matches!(new.recv().await, SignalMessage::Offer { .. }));

        new.0.close(None).await.unwrap();
        tokio::time::sleep(Duration::from_millis(100)).await;
        assert!(!state.peers.contains_key("HOST"));
    }

    #[tokio::test]
    async fn offline_target_and_unregistered_sender_are_reported() {
        let (url, _) = serve().await;
        let mut viewer = Client::connect(&url).await;
        viewer.offer("HOST").await;
        assert_eq!(code(&viewer.recv().await), Some(ErrorCode::Other));
        viewer.register("VIEWER", "x").await;
        viewer.offer("HOST").await;
        assert_eq!(code(&viewer.recv().await), Some(ErrorCode::PeerNotFound));
    }
}
