//! WebRTC Transport Implementation
//! 
//! Implements the Transport trait using WebRTC DataChannels for P2P
//! communication between peers.

use std::sync::{Arc, Mutex as StdMutex};
use std::time::Duration;

use async_trait::async_trait;
use rd_core::domain::{
    error::TransportError,
    ports::{ProtocolMessage, Transport},
};
use sha2::{Digest, Sha256};
use tokio::sync::{mpsc, Mutex};
use tokio::time::{timeout, Instant};
use tracing::{debug, info};
use webrtc::{
    api::APIBuilder,
    data_channel::{
        data_channel_message::DataChannelMessage,
        data_channel_state::RTCDataChannelState,
        RTCDataChannel,
    },
    ice_transport::{ice_candidate::RTCIceCandidateInit, ice_server::RTCIceServer},
    peer_connection::{
        configuration::RTCConfiguration,
        peer_connection_state::RTCPeerConnectionState,
        sdp::session_description::RTCSessionDescription,
        RTCPeerConnection,
    },
};

use super::signaling::{ConnectError, SignalMessage, SignalSender, SignalingClient};
use super::AbortOnDrop;

const ANSWER_TIMEOUT: Duration = Duration::from_secs(15);
const OPEN_TIMEOUT: Duration = Duration::from_secs(20);
/// Candidates kept while the remote description is not set yet
const MAX_EARLY_CANDIDATES: usize = 64;

/// WebRTC-based P2P transport
#[derive(Clone)]
pub struct WebRTCTransport {
    peer_connection: Arc<RTCPeerConnection>,
    data_channel: Arc<RTCDataChannel>,
    rx: Arc<Mutex<mpsc::Receiver<Vec<u8>>>>,
    inbox: Inbox,
    remote_peer_id: String,
    channel_binding: [u8; 32],
    /// Applies late ICE candidates; also keeps the signaling connection open
    _signaling: Arc<AbortOnDrop>,
}

/// Queue of received messages. Closing it makes `recv_msg` return `Closed` once it is drained.
#[derive(Clone)]
struct Inbox(Arc<StdMutex<Option<mpsc::Sender<Vec<u8>>>>>);

impl Inbox {
    fn new() -> (Self, mpsc::Receiver<Vec<u8>>) {
        let (tx, rx) = mpsc::channel(64);
        (Self(Arc::new(StdMutex::new(Some(tx)))), rx)
    }
    
    fn sender(&self) -> Option<mpsc::Sender<Vec<u8>>> {
        self.0.lock().unwrap_or_else(|e| e.into_inner()).clone()
    }
    
    fn close(&self) {
        self.0.lock().unwrap_or_else(|e| e.into_inner()).take();
    }
    
    /// Receive everything that arrives on a data channel
    fn attach(&self, dc: &RTCDataChannel) {
        let inbox = self.clone();
        dc.on_message(Box::new(move |msg: DataChannelMessage| {
            let tx = inbox.sender();
            Box::pin(async move {
                if let Some(tx) = tx {
                    let _ = tx.send(msg.data.to_vec()).await;
                }
            })
        }));
        let inbox = self.clone();
        dc.on_close(Box::new(move || {
            inbox.close();
            Box::pin(async {})
        }));
    }
}

/// Order of the two certificates in the channel binding
#[derive(Clone, Copy)]
enum Role {
    Caller,
    Callee,
}

/// A host registered with the signaling server, waiting for a viewer
pub struct HostListener {
    signaling: SignalingClient,
}

impl HostListener {
    /// Register `local_peer_id`. Reuse the same secret `token` to reclaim the ID later.
    pub async fn register(signaling_url: &str, local_peer_id: &str, token: &str) -> Result<Self, ConnectError> {
        let signaling = SignalingClient::connect(signaling_url, local_peer_id, token).await?;
        Ok(Self { signaling })
    }
    
    /// Wait for a viewer and connect to it. Waiting for the offer has no time limit; everything
    /// after it does.
    pub async fn accept(mut self) -> Result<WebRTCTransport, anyhow::Error> {
        let mut early = Vec::new();
        let (remote, sdp) = loop {
            match self.signaling.recv().await? {
                SignalMessage::Offer { peer_id, sdp } => break (peer_id, sdp),
                // Candidates may overtake the offer
                SignalMessage::IceCandidate { peer_id, candidate, sdp_mid, sdp_mline_index }
                    if early.len() < MAX_EARLY_CANDIDATES =>
                {
                    early.push((peer_id, candidate_init(candidate, sdp_mid, sdp_mline_index)));
                }
                _ => {}
            }
        };
        info!("Received offer from {}", remote);
        
        let (pc, inbox, rx) = new_peer_connection().await?;
        let result = answer_offer(&pc, &inbox, self.signaling, &remote, sdp, early).await;
        WebRTCTransport::finish(pc, inbox, rx, remote, Role::Callee, result).await
    }
}

async fn answer_offer(
    pc: &Arc<RTCPeerConnection>,
    inbox: &Inbox,
    signaling: SignalingClient,
    remote: &str,
    sdp: String,
    early: Vec<(String, RTCIceCandidateInit)>,
) -> Result<(Arc<RTCDataChannel>, AbortOnDrop), anyhow::Error> {
    let (dc_tx, mut dc_rx) = mpsc::channel(1);
    let inbox = inbox.clone();
    pc.on_data_channel(Box::new(move |dc| {
        info!("Data channel established: {}", dc.label());
        // Only the first channel is used
        if dc_tx.try_send(dc.clone()).is_ok() {
            inbox.attach(&dc);
        }
        Box::pin(async {})
    }));
    
    send_local_candidates(pc, signaling.sender(), remote);
    pc.set_remote_description(RTCSessionDescription::offer(sdp)?).await?;
    for (peer, candidate) in early {
        if peer == remote {
            let _ = pc.add_ice_candidate(candidate).await;
        }
    }
    let answer = pc.create_answer(None).await?;
    pc.set_local_description(answer.clone()).await?;
    signaling.sender().send(SignalMessage::Answer { peer_id: remote.to_string(), sdp: answer.sdp }).await?;
    
    let ice = receive_candidates(pc.clone(), signaling, remote.to_string());
    let dc = timeout(OPEN_TIMEOUT, dc_rx.recv())
        .await
        .ok()
        .flatten()
        .ok_or(ConnectError::NoRoute)?;
    Ok((dc, ice))
}

async fn send_offer(
    pc: &Arc<RTCPeerConnection>,
    inbox: &Inbox,
    mut signaling: SignalingClient,
    remote: &str,
) -> Result<(Arc<RTCDataChannel>, AbortOnDrop), anyhow::Error> {
    let dc = pc.create_data_channel("remote-desktop", None).await?;
    inbox.attach(&dc);
    
    send_local_candidates(pc, signaling.sender(), remote);
    let offer = pc.create_offer(None).await?;
    pc.set_local_description(offer.clone()).await?;
    signaling.sender().send(SignalMessage::Offer { peer_id: remote.to_string(), sdp: offer.sdp }).await?;
    info!("Sent offer to {}, waiting for answer...", remote);
    
    let mut early = Vec::new();
    let wait_answer = async {
        loop {
            match signaling.recv().await? {
                SignalMessage::Answer { peer_id, sdp } if peer_id == remote => return Ok(sdp),
                SignalMessage::IceCandidate { peer_id, candidate, sdp_mid, sdp_mline_index }
                    if peer_id == remote && early.len() < MAX_EARLY_CANDIDATES =>
                {
                    early.push(candidate_init(candidate, sdp_mid, sdp_mline_index));
                }
                _ => {}
            }
        }
    };
    let sdp = match timeout(ANSWER_TIMEOUT, wait_answer).await {
        Ok(result) => result.map_err(|e: ConnectError| e)?,
        Err(_) => return Err(ConnectError::NoAnswer.into()),
    };
    
    pc.set_remote_description(RTCSessionDescription::answer(sdp)?).await?;
    for candidate in early {
        let _ = pc.add_ice_candidate(candidate).await;
    }
    Ok((dc, receive_candidates(pc.clone(), signaling, remote.to_string())))
}

async fn new_peer_connection() -> Result<(Arc<RTCPeerConnection>, Inbox, mpsc::Receiver<Vec<u8>>), anyhow::Error> {
    let _ = rustls::crypto::aws_lc_rs::default_provider().install_default();
    let config = RTCConfiguration {
        ice_servers: build_ice_servers(),
        ..Default::default()
    };
    let pc = Arc::new(APIBuilder::new().build().new_peer_connection(config).await?);
    
    let (inbox, rx) = Inbox::new();
    let inbox_for_state = inbox.clone();
    pc.on_peer_connection_state_change(Box::new(move |state| {
        info!("Peer connection state: {}", state);
        if matches!(state, RTCPeerConnectionState::Failed | RTCPeerConnectionState::Closed) {
            inbox_for_state.close();
        }
        Box::pin(async {})
    }));
    Ok((pc, inbox, rx))
}

/// Forward local ICE candidates to the remote peer
fn send_local_candidates(pc: &RTCPeerConnection, signaling: SignalSender, remote: &str) {
    let remote = remote.to_string();
    pc.on_ice_candidate(Box::new(move |candidate| {
        let signaling = signaling.clone();
        let peer_id = remote.clone();
        Box::pin(async move {
            if let Some(Ok(json)) = candidate.map(|c| c.to_json()) {
                let _ = signaling.send(SignalMessage::IceCandidate {
                    peer_id,
                    candidate: json.candidate,
                    sdp_mid: json.sdp_mid,
                    sdp_mline_index: json.sdp_mline_index,
                }).await;
            }
        })
    }));
}

/// Apply ICE candidates from the remote peer for as long as the returned guard lives
fn receive_candidates(pc: Arc<RTCPeerConnection>, mut signaling: SignalingClient, remote: String) -> AbortOnDrop {
    AbortOnDrop(tokio::spawn(async move {
        loop {
            match signaling.recv().await {
                Ok(SignalMessage::IceCandidate { peer_id, candidate, sdp_mid, sdp_mline_index }) if peer_id == remote => {
                    let _ = pc.add_ice_candidate(candidate_init(candidate, sdp_mid, sdp_mline_index)).await;
                }
                Err(ConnectError::ServerLost) => break,
                other => debug!("Ignored signal: {:?}", other),
            }
        }
    }))
}

fn candidate_init(candidate: String, sdp_mid: Option<String>, sdp_mline_index: Option<u16>) -> RTCIceCandidateInit {
    RTCIceCandidateInit { candidate, sdp_mid, sdp_mline_index, ..Default::default() }
}

async fn wait_open(dc: &RTCDataChannel) -> Result<(), ConnectError> {
    let start = Instant::now();
    while dc.ready_state() != RTCDataChannelState::Open {
        if start.elapsed() > OPEN_TIMEOUT {
            return Err(ConnectError::NoRoute);
        }
        tokio::time::sleep(Duration::from_millis(20)).await;
    }
    Ok(())
}

/// Hash of the certificates both ends really use for DTLS. The two peers compute the same value
/// only if nobody sits in between, so it is what authentication must be tied to. The remote part
/// comes from the handshake, not from the SDP, which the signaling server could have changed.
async fn channel_binding(pc: &RTCPeerConnection, role: Role) -> Result<[u8; 32], anyhow::Error> {
    let dtls = pc.sctp().transport();
    let local = dtls
        .get_local_parameters()?
        .fingerprints
        .into_iter()
        .find(|f| f.algorithm == "sha-256")
        .ok_or_else(|| anyhow::anyhow!("no local certificate"))?
        .value
        .to_lowercase();
    let certificate = dtls.get_remote_certificate().await;
    if certificate.is_empty() {
        anyhow::bail!("no remote certificate");
    }
    let remote = Sha256::digest(&certificate)
        .iter()
        .map(|b| format!("{b:02x}"))
        .collect::<Vec<_>>()
        .join(":");
    
    let (caller, callee) = match role {
        Role::Caller => (local, remote),
        Role::Callee => (remote, local),
    };
    Ok(Sha256::digest(format!("rd-channel-binding-v1|{caller}|{callee}")).into())
}

/// Constructs default STUN servers and optional TURN fallback from environment
fn build_ice_servers() -> Vec<RTCIceServer> {
    let mut servers = vec![
        RTCIceServer {
            urls: vec![
                "stun:stun.l.google.com:19302".to_string(),
                "stun:stun1.l.google.com:19302".to_string(),
            ],
            ..Default::default()
        }
    ];

    if let Ok(turn_url) = std::env::var("RD_TURN_SERVER") {
        if !turn_url.trim().is_empty() {
            let username = std::env::var("RD_TURN_USERNAME").unwrap_or_default();
            let credential = std::env::var("RD_TURN_PASSWORD").unwrap_or_default();
            info!("Configured TURN relay server: {}", turn_url);
            servers.push(RTCIceServer {
                urls: vec![turn_url],
                username,
                credential,
                ..Default::default()
            });
        }
    }

    servers
}

impl WebRTCTransport {
    /// Create a new WebRTC transport as the initiator (caller)
    pub async fn new_as_caller(
        signaling_url: &str,
        local_peer_id: &str,
        remote_peer_id: &str,
    ) -> Result<Self, anyhow::Error> {
        // A caller never needs its ID back, so its token is not kept
        let token = format!("{:032x}", rand::random::<u128>());
        let signaling = SignalingClient::connect(signaling_url, local_peer_id, &token).await?;
        let (pc, inbox, rx) = new_peer_connection().await?;
        let result = send_offer(&pc, &inbox, signaling, remote_peer_id).await;
        Self::finish(pc, inbox, rx, remote_peer_id.to_string(), Role::Caller, result).await
    }
    
    /// Wait for the channel to open; closes the peer connection on any failure
    async fn finish(
        peer_connection: Arc<RTCPeerConnection>,
        inbox: Inbox,
        rx: mpsc::Receiver<Vec<u8>>,
        remote_peer_id: String,
        role: Role,
        result: Result<(Arc<RTCDataChannel>, AbortOnDrop), anyhow::Error>,
    ) -> Result<Self, anyhow::Error> {
        let opened = async {
            let (data_channel, signaling) = result?;
            wait_open(&data_channel).await?;
            let binding = channel_binding(&peer_connection, role).await?;
            Ok::<_, anyhow::Error>((data_channel, signaling, binding))
        };
        match opened.await {
            Ok((data_channel, signaling, channel_binding)) => {
                info!("DataChannel to {} is open", remote_peer_id);
                Ok(Self {
                    peer_connection,
                    data_channel,
                    rx: Arc::new(Mutex::new(rx)),
                    inbox,
                    remote_peer_id,
                    channel_binding,
                    _signaling: Arc::new(signaling),
                })
            }
            Err(e) => {
                let _ = peer_connection.close().await;
                Err(e)
            }
        }
    }
    
    /// Identical on both ends unless the connection is intercepted
    pub fn channel_binding(&self) -> &[u8; 32] {
        &self.channel_binding
    }

    /// Send a protocol message over the WebRTC data channel (non-blocking to receiver)
    pub async fn send_msg(&self, message: ProtocolMessage) -> Result<(), TransportError> {
        let data = bincode::serialize(&message)
            .map_err(|e| TransportError::SerializationError(format!("Serialize error: {}", e)))?;
        
        let start = Instant::now();
        while self.data_channel.ready_state() != RTCDataChannelState::Open {
            if start.elapsed() > Duration::from_secs(5) {
                return Err(TransportError::ProtocolError("DataChannel is not opened".to_string()));
            }
            tokio::time::sleep(Duration::from_millis(50)).await;
        }

        self.data_channel.send(&bytes::Bytes::from(data)).await
            .map_err(|e| TransportError::ProtocolError(format!("Send error: {}", e)))?;
        
        Ok(())
    }
    
    /// Receive a protocol message from the WebRTC data channel
    pub async fn recv_msg(&self) -> Result<ProtocolMessage, TransportError> {
        let mut rx = self.rx.lock().await;
        let data = rx.recv().await
            .ok_or(TransportError::Closed)?;
        
        let message: ProtocolMessage = bincode::deserialize(&data)
            .map_err(|e| TransportError::SerializationError(format!("Deserialize error: {}", e)))?;
        
        Ok(message)
    }

    /// Check if peer connection is active
    pub fn is_connected(&self) -> bool {
        self.peer_connection.connection_state() == RTCPeerConnectionState::Connected
    }

    /// Close the peer connection
    pub async fn close(&self) -> Result<(), TransportError> {
        self.inbox.close();
        self.peer_connection.close().await
            .map_err(|e| TransportError::ProtocolError(format!("Close error: {}", e)))?;
        Ok(())
    }

    /// Close once queued messages are delivered, so the peer learns why (waits at most 1 second)
    pub async fn close_after_flush(&self) {
        let start = Instant::now();
        while self.is_connected()
            && self.data_channel.buffered_amount().await > 0
            && start.elapsed() < Duration::from_secs(1)
        {
            tokio::time::sleep(Duration::from_millis(20)).await;
        }
        let _ = WebRTCTransport::close(self).await;
    }

    pub fn remote_peer_id(&self) -> &str {
        &self.remote_peer_id
    }
}

#[async_trait]
impl Transport for WebRTCTransport {
    async fn send(&mut self, message: ProtocolMessage) -> Result<(), TransportError> {
        self.send_msg(message).await
    }
    
    async fn receive(&mut self) -> Result<ProtocolMessage, TransportError> {
        self.recv_msg().await
    }
    
    async fn close(&mut self) -> Result<(), TransportError> {
        WebRTCTransport::close(self).await
    }
    
    fn is_connected(&self) -> bool {
        WebRTCTransport::is_connected(self)
    }
}
