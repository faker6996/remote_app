//! Introduces devices to each other: passes on SDP offers, answers and ICE candidates until they
//! have a direct connection.
//!
//! A peer ID belongs to the first connection that registers it. Only a connection that presents
//! the same secret token can replace it, so nobody can take over the ID of an online device.

mod config;
mod ice;
mod limits;
mod protocol;

use std::net::{IpAddr, SocketAddr};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::Arc;
use std::time::Duration;

use axum::{
    body::Bytes,
    extract::{
        ws::{CloseFrame, Message, WebSocket, WebSocketUpgrade},
        ConnectInfo, State,
    },
    http::{HeaderMap, StatusCode},
    response::{IntoResponse, Response},
    routing::get,
    Router,
};
use dashmap::{mapref::entry::Entry, DashMap};
use tokio::sync::mpsc;
use tokio::time::Instant;
use tokio_util::sync::CancellationToken;
use tracing::{debug, info, warn};

pub use config::Config;
pub use protocol::{ErrorCode, IceServer, SignalMessage};

use limits::{Admission, Bucket, Clients};

/// An SDP for data channels is about 1 KB.
const MAX_MESSAGE_SIZE: usize = 64 * 1024;
/// The default of 128 KB for each device would take most of the memory. Larger messages still fit.
const READ_BUFFER_SIZE: usize = 4 * 1024;
const MAX_ID_LEN: usize = 32;
const MAX_TOKEN_LEN: usize = 128;
/// Messages queued for one peer before new ones are dropped.
const OUTBOX_SIZE: usize = 256;
const PING_INTERVAL: Duration = Duration::from_secs(20);
/// A peer that stays silent this long (it must at least answer pings) is gone.
const PEER_TIMEOUT: Duration = Duration::from_secs(60);
const REGISTER_TIMEOUT: Duration = Duration::from_secs(10);
const CLEAN_UP_INTERVAL: Duration = Duration::from_secs(60);

struct PeerInfo {
    /// Distinguishes this connection from an earlier one with the same ID
    connection: u64,
    token: String,
    tx: mpsc::Sender<SignalMessage>,
}

#[derive(Default)]
struct Metrics {
    connections: AtomicU64,
    refused: AtomicU64,
    offers: AtomicU64,
    misses: AtomicU64,
}

#[derive(Clone)]
pub struct AppState {
    config: Arc<Config>,
    peers: Arc<DashMap<String, PeerInfo>>,
    clients: Clients,
    metrics: Arc<Metrics>,
    /// Closes all connections
    pub stop: CancellationToken,
}

impl AppState {
    pub fn new(config: Config) -> Self {
        Self {
            clients: Clients::new(config.max_connections_per_ip),
            config: Arc::new(config),
            peers: Arc::default(),
            metrics: Arc::default(),
            stop: CancellationToken::new(),
        }
    }

    fn owns(&self, peer_id: &str, connection: u64) -> bool {
        self.peers.get(peer_id).is_some_and(|p| p.connection == connection)
    }
}

/// The caller must serve this with `ConnectInfo<SocketAddr>` and inside a Tokio runtime
pub fn router(state: AppState) -> Router {
    let (clients, stop) = (state.clients.clone(), state.stop.clone());
    tokio::spawn(stop.run_until_cancelled_owned(async move {
        loop {
            tokio::time::sleep(CLEAN_UP_INTERVAL).await;
            clients.clean_up();
        }
    }));
    Router::new()
        .route("/ws", get(ws_handler))
        .route("/health", get(|| async { "ok" }))
        .route("/metrics", get(metrics))
        .with_state(state)
}

/// Prometheus text format
async fn metrics(State(state): State<AppState>) -> String {
    let m = &state.metrics;
    let mut out = format!("# TYPE rd_peers_online gauge\nrd_peers_online {}\n", state.peers.len());
    for (name, counter) in [
        ("rd_connections_total", &m.connections),
        ("rd_connections_refused_total", &m.refused),
        ("rd_offers_total", &m.offers),
        ("rd_offers_to_offline_peers_total", &m.misses),
    ] {
        out += &format!("# TYPE {name} counter\n{name} {}\n", counter.load(Ordering::Relaxed));
    }
    out
}

async fn ws_handler(
    ws: WebSocketUpgrade,
    ConnectInfo(address): ConnectInfo<SocketAddr>,
    headers: HeaderMap,
    State(state): State<AppState>,
) -> Response {
    let ip = client_ip(address.ip(), &headers, state.config.trust_proxy);
    let Some(admission) = state.clients.connect(ip) else {
        state.metrics.refused.fetch_add(1, Ordering::Relaxed);
        return StatusCode::TOO_MANY_REQUESTS.into_response();
    };
    ws.max_message_size(MAX_MESSAGE_SIZE)
        .read_buffer_size(READ_BUFFER_SIZE)
        .on_upgrade(move |socket| handle_socket(socket, state, admission))
}

/// The proxy adds the address it sees at the end; everything before it comes from the client
fn client_ip(peer: IpAddr, headers: &HeaderMap, trust_proxy: bool) -> IpAddr {
    let forwarded = || {
        headers.get_all("x-forwarded-for").iter().next_back()?.to_str().ok()?.rsplit(',').next()?.trim().parse().ok()
    };
    trust_proxy.then(forwarded).flatten().unwrap_or(peer)
}

/// One WebSocket connection
struct Connection {
    id: u64,
    /// Set once registered
    peer_id: Option<String>,
    tx: mpsc::Sender<SignalMessage>,
    admission: Admission,
}

async fn handle_socket(mut socket: WebSocket, state: AppState, admission: Admission) {
    let (tx, mut rx) = mpsc::channel::<SignalMessage>(OUTBOX_SIZE);
    let id = state.metrics.connections.fetch_add(1, Ordering::Relaxed);
    let mut conn = Connection { id, peer_id: None, tx, admission };
    let mut ping = tokio::time::interval(PING_INTERVAL);
    let register_by = tokio::time::sleep(REGISTER_TIMEOUT);
    tokio::pin!(register_by);
    let mut last_seen = Instant::now();
    // A connection attempt takes about 20 messages
    let mut messages = Bucket::new(200, 20.0);

    let goodbye = loop {
        let outgoing = tokio::select! {
            msg = socket.recv() => {
                last_seen = Instant::now();
                if !messages.take() {
                    warn!("Closing a connection that sends too much");
                    break Some("Too many messages");
                }
                match msg {
                    Some(Ok(Message::Text(text))) => match serde_json::from_str(&text) {
                        Ok(signal) => handle_signal(&state, &mut conn, signal),
                        Err(_) => Some(error(ErrorCode::Other, "Invalid message")),
                    },
                    Some(Ok(Message::Close(_))) | Some(Err(_)) | None => break None,
                    Some(Ok(_)) => None,
                }
            }

            // Messages from other peers. The channel stays open: `conn` holds a sender.
            msg = rx.recv() => msg,

            _ = ping.tick() => {
                if last_seen.elapsed() > PEER_TIMEOUT || socket.send(Message::Ping(Bytes::new())).await.is_err() {
                    break None;
                }
                // Stop serving a connection whose ID was reclaimed by a newer one
                if conn.peer_id.as_ref().is_some_and(|id| !state.owns(id, conn.id)) {
                    break Some("Replaced by a newer connection");
                }
                None
            }

            _ = &mut register_by, if conn.peer_id.is_none() => break Some("Register first"),
            _ = state.stop.cancelled() => break Some("The server is restarting"),
        };

        if let Some(signal) = outgoing {
            let Ok(text) = serde_json::to_string(&signal) else { continue };
            if socket.send(Message::Text(text.into())).await.is_err() {
                break None;
            }
        }
    };

    // Only remove our own registration, not one that replaced it
    if let Some(id) = conn.peer_id {
        if state.peers.remove_if(&id, |_, p| p.connection == conn.id).is_some() {
            info!("Peer {} disconnected", id);
        }
    }
    if let Some(reason) = goodbye {
        let close = Message::Close(Some(CloseFrame { code: 1001, reason: reason.into() }));
        let _ = tokio::time::timeout(Duration::from_secs(1), socket.send(close)).await;
    }
}

fn error(code: ErrorCode, message: impl Into<String>) -> SignalMessage {
    SignalMessage::Error { code, message: message.into() }
}

/// Process a message from a client. Returns the reply for that client, if any.
fn handle_signal(state: &AppState, conn: &mut Connection, signal: SignalMessage) -> Option<SignalMessage> {
    if let SignalMessage::Register { peer_id, token } = signal {
        return Some(register(state, conn, peer_id, token));
    }

    let Some(sender) = conn.peer_id.clone().filter(|id| state.owns(id, conn.id)) else {
        return Some(error(ErrorCode::Other, "Register first"));
    };

    let is_offer = matches!(signal, SignalMessage::Offer { .. });
    if is_offer {
        state.metrics.offers.fetch_add(1, Ordering::Relaxed);
        // Online IDs get the same answer, or this would still tell which ones exist
        if conn.admission.is_guessing() {
            return Some(error(ErrorCode::TooManyRequests, "Too many attempts, try again later"));
        }
    }
    let (target, msg) = match signal {
        SignalMessage::Offer { peer_id, sdp, .. } => {
            let ice_servers = ice::servers(&state.config, &peer_id);
            (peer_id, SignalMessage::Offer { peer_id: sender, sdp, ice_servers })
        }
        SignalMessage::Answer { peer_id, sdp } => (peer_id, SignalMessage::Answer { peer_id: sender, sdp }),
        SignalMessage::IceCandidate { peer_id, candidate, sdp_mid, sdp_mline_index } => {
            (peer_id, SignalMessage::IceCandidate { peer_id: sender, candidate, sdp_mid, sdp_mline_index })
        }
        _ => return Some(error(ErrorCode::Other, "Unexpected message")),
    };

    let delivered = state.peers.get(&target).is_some_and(|p| p.tx.try_send(msg).is_ok());
    if delivered || !is_offer {
        return None;
    }
    // The caller is waiting for an answer, so tell it right away
    debug!("Peer {:?} is not reachable", target);
    state.metrics.misses.fetch_add(1, Ordering::Relaxed);
    conn.admission.missed();
    Some(error(ErrorCode::PeerNotFound, "This device is not online"))
}

fn register(state: &AppState, conn: &mut Connection, peer_id: String, token: String) -> SignalMessage {
    if conn.peer_id.is_some() {
        return error(ErrorCode::Other, "Already registered");
    }
    let valid_id = (1..=MAX_ID_LEN).contains(&peer_id.len()) && peer_id.bytes().all(|b| b.is_ascii_alphanumeric());
    if !valid_id || token.len() > MAX_TOKEN_LEN {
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
    SignalMessage::Registered { ice_servers: ice::servers(&state.config, &peer_id), peer_id }
}

/// Compare without leaking the position of the first difference
fn same_token(a: &str, b: &str) -> bool {
    a.len() == b.len() && a.bytes().zip(b.bytes()).fold(0, |acc, (x, y)| acc | (x ^ y)) == 0
}
