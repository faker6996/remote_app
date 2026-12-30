//! Signaling client for WebRTC connection establishment
//!
//! Connects to the signaling server via WebSocket to exchange
//! SDP offers/answers and ICE candidates.

use std::time::Duration;

use futures_util::{SinkExt, StreamExt};
use serde::{Deserialize, Serialize};
use tokio::sync::mpsc;
use tokio::time::timeout;
use tokio_tungstenite::{connect_async, tungstenite::Message};
use tracing::{debug, error, info, warn};
use url::Url;

use super::AbortOnDrop;

const CONNECT_TIMEOUT: Duration = Duration::from_secs(5);
/// The server pings every 20 seconds; a longer silence means the connection is dead.
const SERVER_TIMEOUT: Duration = Duration::from_secs(60);

/// Signaling message types (must match rd-signaling)
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(tag = "type")]
pub enum SignalMessage {
    Register { peer_id: String, token: String },
    Offer {
        peer_id: String,
        sdp: String,
        /// For the device that receives the offer; the server fills it in
        #[serde(default)]
        ice_servers: Vec<IceServer>,
    },
    Answer { peer_id: String, sdp: String },
    IceCandidate { 
        peer_id: String, 
        candidate: String,
        sdp_mid: Option<String>,
        sdp_mline_index: Option<u16>,
    },
    Registered {
        peer_id: String,
        #[serde(default)]
        ice_servers: Vec<IceServer>,
    },
    Error {
        #[serde(default)]
        code: ErrorCode,
        message: String,
    },
}

/// STUN or TURN server to use, with credentials that expire
#[derive(Clone, Serialize, Deserialize)]
pub struct IceServer {
    pub urls: Vec<String>,
    #[serde(default)]
    pub username: String,
    #[serde(default)]
    pub credential: String,
}

impl std::fmt::Debug for IceServer {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "IceServer({:?})", self.urls)
    }
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
pub enum ErrorCode {
    #[default]
    Other,
    IdTaken,
    PeerNotFound,
    TooManyRequests,
}

/// Failures the user can act on
#[derive(Debug, thiserror::Error)]
pub enum ConnectError {
    #[error("Cannot reach the signaling server: {0}")]
    ServerUnreachable(String),
    #[error("Lost connection to the signaling server")]
    ServerLost,
    #[error("This ID is in use by another device")]
    IdTaken,
    #[error("No device with this ID is online")]
    PeerNotFound,
    #[error("Too many attempts. Wait a few minutes and try again")]
    TooManyRequests,
    #[error("The signaling server reported: {0}")]
    Server(String),
    #[error("The other device did not answer")]
    NoAnswer,
    #[error("Could not open a direct connection to the other device")]
    NoRoute,
}

/// Sends signals; cheap to clone.
#[derive(Clone)]
pub struct SignalSender(mpsc::Sender<SignalMessage>);

impl SignalSender {
    pub async fn send(&self, msg: SignalMessage) -> Result<(), ConnectError> {
        self.0.send(msg).await.map_err(|_| ConnectError::ServerLost)
    }
}

/// Signaling client for WebRTC setup. Dropping it closes the connection.
pub struct SignalingClient {
    tx: SignalSender,
    rx: mpsc::Receiver<SignalMessage>,
    ice_servers: Vec<IceServer>,
    _io: AbortOnDrop,
}

impl SignalingClient {
    /// Connect to signaling server and register `peer_id`. The secret `token` lets this device
    /// reclaim the ID if the server still holds an earlier connection.
    pub async fn connect(signaling_url: &str, peer_id: &str, token: &str) -> Result<Self, ConnectError> {
        let url = Url::parse(&format!("{}/ws", signaling_url.trim_end_matches('/')))
            .map_err(|e| ConnectError::ServerUnreachable(e.to_string()))?;
        info!("Connecting to signaling server: {}", url);
        
        let (ws_stream, _) = timeout(CONNECT_TIMEOUT, connect_async(url))
            .await
            .map_err(|_| ConnectError::ServerUnreachable("timed out".into()))?
            .map_err(|e| ConnectError::ServerUnreachable(e.to_string()))?;
        let (mut ws_tx, mut ws_rx) = ws_stream.split();
        
        // Channels for message passing
        let (outgoing_tx, mut outgoing_rx) = mpsc::channel::<SignalMessage>(64);
        let (incoming_tx, incoming_rx) = mpsc::channel::<SignalMessage>(64);
        
        // Spawn task to handle WebSocket I/O
        let io = tokio::spawn(async move {
            loop {
                tokio::select! {
                    // Forward outgoing messages to WebSocket
                    Some(msg) = outgoing_rx.recv() => {
                        if let Ok(json) = serde_json::to_string(&msg) {
                            if ws_tx.send(Message::Text(json)).await.is_err() {
                                break;
                            }
                        }
                    }
                    
                    // Receive from WebSocket and forward. Pings are answered by the library.
                    msg = timeout(SERVER_TIMEOUT, ws_rx.next()) => {
                        match msg {
                            Ok(Some(Ok(Message::Text(text)))) => {
                                if let Ok(signal) = serde_json::from_str::<SignalMessage>(&text) {
                                    debug!("Received signal");
                                    if incoming_tx.send(signal).await.is_err() {
                                        break;
                                    }
                                }
                            }
                            Ok(Some(Ok(Message::Close(_)))) | Ok(None) => break,
                            Ok(Some(Err(e))) => {
                                error!("WebSocket error: {}", e);
                                break;
                            }
                            Err(_) => {
                                warn!("Signaling server stopped responding");
                                break;
                            }
                            Ok(Some(Ok(_))) => {}
                        }
                    }
                }
            }
            warn!("Signaling connection closed");
        });
        
        let mut client = Self {
            tx: SignalSender(outgoing_tx),
            rx: incoming_rx,
            ice_servers: Vec::new(),
            _io: AbortOnDrop(io),
        };
        client.tx.send(SignalMessage::Register {
            peer_id: peer_id.to_string(),
            token: token.to_string(),
        }).await?;
        
        match timeout(CONNECT_TIMEOUT, client.recv()).await {
            Ok(Ok(SignalMessage::Registered { ice_servers, .. })) => {
                client.ice_servers = ice_servers;
                Ok(client)
            }
            Ok(Ok(other)) => Err(ConnectError::Server(format!("unexpected reply {:?}", other))),
            Ok(Err(e)) => Err(e),
            Err(_) => Err(ConnectError::ServerUnreachable("timed out".into())),
        }
    }
    
    /// Servers for a connection made right after registering
    pub fn ice_servers(&self) -> &[IceServer] {
        &self.ice_servers
    }
    
    pub fn sender(&self) -> SignalSender {
        self.tx.clone()
    }
    
    /// Receive next signal message. Errors from the server are returned as errors.
    pub async fn recv(&mut self) -> Result<SignalMessage, ConnectError> {
        match self.rx.recv().await {
            Some(SignalMessage::Error { code: ErrorCode::IdTaken, .. }) => Err(ConnectError::IdTaken),
            Some(SignalMessage::Error { code: ErrorCode::PeerNotFound, .. }) => Err(ConnectError::PeerNotFound),
            Some(SignalMessage::Error { code: ErrorCode::TooManyRequests, .. }) => Err(ConnectError::TooManyRequests),
            Some(SignalMessage::Error { message, .. }) => Err(ConnectError::Server(message)),
            Some(msg) => Ok(msg),
            None => Err(ConnectError::ServerLost),
        }
    }
}
