//! Peer connection with one data channel per kind of traffic (see [`Channel`]).

use std::collections::HashMap;
use std::sync::{Arc, Mutex as StdMutex, PoisonError};
use std::time::Duration;

use async_trait::async_trait;
use rd_core::{Channel, ProtocolMessage, Transport, TransportError};
use sha2::{Digest, Sha256};
use tokio::sync::{mpsc, Mutex};
use tokio::time::{timeout, Instant};
use tracing::{debug, info, warn};
use webrtc::{
    api::APIBuilder,
    data_channel::{
        data_channel_init::RTCDataChannelInit, data_channel_message::DataChannelMessage,
        data_channel_state::RTCDataChannelState, RTCDataChannel,
    },
    ice_transport::{
        ice_candidate::RTCIceCandidateInit, ice_gathering_state::RTCIceGatheringState, ice_server::RTCIceServer,
    },
    peer_connection::{
        configuration::RTCConfiguration, peer_connection_state::RTCPeerConnectionState,
        sdp::session_description::RTCSessionDescription, RTCPeerConnection,
    },
};

use crate::fragment::{self, Assembler};
use crate::signaling::{ConnectError, IceServer, SignalMessage, SignalSender, SignalingClient};
use crate::AbortOnDrop;

const ANSWER_TIMEOUT: Duration = Duration::from_secs(10);
const OPEN_TIMEOUT: Duration = Duration::from_secs(20);
/// Candidates kept while the remote description is not set yet
const MAX_EARLY_CANDIDATES: usize = 64;
/// Received messages waiting to be handled, per channel. The sender has to wait beyond that.
const INBOX_SIZE: usize = 64;

type Channels = [Arc<RTCDataChannel>; Channel::ALL.len()];

/// Connection to another device; cheap to clone. Call `close` when done with it.
#[derive(Clone)]
pub struct WebRTCTransport(Arc<Inner>);

struct Inner {
    peer_connection: Arc<RTCPeerConnection>,
    channels: Channels,
    /// One sender at a time, or the packets of two messages would mix
    sending: [Mutex<()>; Channel::ALL.len()],
    inboxes: [Mutex<mpsc::Receiver<ProtocolMessage>>; Channel::ALL.len()],
    outlets: Outlets,
    remote_peer_id: String,
    channel_binding: [u8; 32],
    /// Applies late ICE candidates
    _candidates: AbortOnDrop,
}

/// Where received messages go. Closing makes `recv` return `Closed` once the inboxes are drained.
#[derive(Clone)]
struct Outlets(Arc<StdMutex<Option<[mpsc::Sender<ProtocolMessage>; Channel::ALL.len()]>>>);

impl Outlets {
    fn new() -> (Self, [mpsc::Receiver<ProtocolMessage>; Channel::ALL.len()]) {
        let [(a, ra), (b, rb), (c, rc), (d, rd)] = Channel::ALL.map(|_| mpsc::channel(INBOX_SIZE));
        (Self(Arc::new(StdMutex::new(Some([a, b, c, d])))), [ra, rb, rc, rd])
    }

    fn sender(&self, channel: Channel) -> Option<mpsc::Sender<ProtocolMessage>> {
        let senders = self.0.lock().unwrap_or_else(PoisonError::into_inner);
        senders.as_ref().map(|s| s[channel as usize].clone())
    }

    fn close(&self) {
        self.0.lock().unwrap_or_else(PoisonError::into_inner).take();
    }

    /// Receive everything that arrives on a data channel
    fn attach(&self, dc: &RTCDataChannel, channel: Channel) {
        let outlets = self.clone();
        // Packets are delivered one after another, so this lock is never contended
        let assembler = Arc::new(StdMutex::new(Assembler::new(channel.max_message_size())));
        dc.on_message(Box::new(move |packet: DataChannelMessage| {
            let received = {
                let mut assembler = assembler.lock().unwrap_or_else(PoisonError::into_inner);
                assembler.push(&packet.data)
            };
            let outlets = outlets.clone();
            Box::pin(async move {
                let message = match received {
                    Ok(None) => return,
                    Ok(Some(data)) => postcard::from_bytes::<ProtocolMessage>(&data).ok(),
                    Err(fragment::Malformed) => None,
                };
                match message {
                    Some(message) if message.channel() == channel => {
                        if let Some(sender) = outlets.sender(channel) {
                            let _ = sender.send(message).await;
                        }
                    }
                    _ => {
                        warn!("Closing the connection: invalid data on channel {:?}", channel);
                        outlets.close();
                    }
                }
            })
        }));
        let outlets = self.clone();
        dc.on_close(Box::new(move || {
            outlets.close();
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

/// A host registered with the signaling server, waiting for viewers
pub struct HostListener {
    signaling: SignalingClient,
    /// Candidates of viewers that are connecting. They may overtake the offer.
    candidates: HashMap<String, Candidates>,
}

struct Candidates {
    tx: mpsc::Sender<RTCIceCandidateInit>,
    /// Until the offer arrives
    rx: Option<mpsc::Receiver<RTCIceCandidateInit>>,
}

impl Candidates {
    fn new() -> Self {
        let (tx, rx) = mpsc::channel(MAX_EARLY_CANDIDATES);
        Self { tx, rx: Some(rx) }
    }
}

impl HostListener {
    const MAX_VIEWERS: usize = 64;

    /// Register `local_peer_id`. Reuse the same secret `token` to reclaim the ID later.
    pub async fn register(signaling_url: &str, local_peer_id: &str, token: &str) -> Result<Self, ConnectError> {
        let signaling = SignalingClient::connect(signaling_url, local_peer_id, token).await?;
        Ok(Self { signaling, candidates: HashMap::new() })
    }

    /// Wait for the next viewer. Keep calling this while viewers connect: it also passes on their
    /// ICE candidates.
    pub async fn next(&mut self) -> Result<Offer, ConnectError> {
        loop {
            match self.signaling.recv().await {
                Ok(SignalMessage::Offer { peer_id, sdp, ice_servers }) => {
                    let candidates = self.candidates_from(&peer_id).rx.take();
                    let candidates = candidates.unwrap_or_else(|| {
                        // Another offer from the same viewer
                        let mut fresh = Candidates::new();
                        let rx = fresh.rx.take();
                        self.candidates.insert(peer_id.clone(), fresh);
                        rx.expect("just created")
                    });
                    info!("Received offer from {}", peer_id);
                    return Ok(Offer {
                        remote: peer_id,
                        sdp,
                        ice_servers,
                        signals: self.signaling.sender(),
                        candidates,
                    });
                }
                Ok(SignalMessage::IceCandidate { peer_id, candidate, sdp_mid, sdp_mline_index }) => {
                    let init = candidate_init(candidate, sdp_mid, sdp_mline_index);
                    let _ = self.candidates_from(&peer_id).tx.try_send(init);
                }
                Ok(other) => debug!("Ignored signal: {:?}", other),
                Err(ConnectError::ServerLost) => return Err(ConnectError::ServerLost),
                Err(e) => debug!("Signaling error: {}", e),
            }
        }
    }

    fn candidates_from(&mut self, peer: &str) -> &mut Candidates {
        if self.candidates.len() >= Self::MAX_VIEWERS && !self.candidates.contains_key(peer) {
            self.candidates.retain(|_, c| !c.tx.is_closed() && c.rx.is_none());
            if self.candidates.len() >= Self::MAX_VIEWERS {
                self.candidates.clear();
            }
        }
        self.candidates.entry(peer.to_string()).or_insert_with(Candidates::new)
    }
}

/// A viewer that wants to connect
pub struct Offer {
    remote: String,
    sdp: String,
    ice_servers: Vec<IceServer>,
    signals: SignalSender,
    candidates: mpsc::Receiver<RTCIceCandidateInit>,
}

impl Offer {
    pub async fn accept(self) -> Result<WebRTCTransport, anyhow::Error> {
        let (pc, outlets, inboxes) = new_peer_connection(&self.ice_servers).await?;
        let remote = self.remote.clone();
        let result = answer_offer(&pc, &outlets, self).await;
        WebRTCTransport::finish(pc, outlets, inboxes, remote, Role::Callee, result).await
    }
}

async fn answer_offer(
    pc: &Arc<RTCPeerConnection>,
    outlets: &Outlets,
    offer: Offer,
) -> Result<(Channels, AbortOnDrop), anyhow::Error> {
    let (dc_tx, mut dc_rx) = mpsc::unbounded_channel();
    let seen = StdMutex::new([false; Channel::ALL.len()]);
    let outlets = outlets.clone();
    pc.on_data_channel(Box::new(move |dc| {
        let channel = Channel::ALL.into_iter().find(|c| c.label() == dc.label());
        if let Some(channel) = channel {
            let mut seen = seen.lock().unwrap_or_else(PoisonError::into_inner);
            if !std::mem::replace(&mut seen[channel as usize], true) {
                outlets.attach(&dc, channel);
                let _ = dc_tx.send((channel, dc));
            }
        }
        Box::pin(async {})
    }));

    let Offer { remote, sdp, signals, mut candidates, .. } = offer;
    send_local_candidates(pc, signals.clone(), &remote);
    pc.set_remote_description(RTCSessionDescription::offer(sdp)?).await?;
    let answer = pc.create_answer(None).await?;
    pc.set_local_description(answer.clone()).await?;
    signals.send(SignalMessage::Answer { peer_id: remote, sdp: answer.sdp }).await?;

    let pc = pc.clone();
    let apply_candidates = AbortOnDrop(tokio::spawn(async move {
        while let Some(candidate) = candidates.recv().await {
            let _ = pc.add_ice_candidate(candidate).await;
        }
    }));

    let all_channels = async {
        let mut channels = Channel::ALL.map(|_| None);
        while channels.iter().any(Option::is_none) {
            let (channel, dc) = dc_rx.recv().await?;
            channels[channel as usize] = Some(dc);
        }
        Some(channels.map(|c| c.expect("checked above")))
    };
    let channels = timeout(OPEN_TIMEOUT, all_channels).await.ok().flatten().ok_or(ConnectError::NoRoute)?;
    Ok((channels, apply_candidates))
}

async fn send_offer(
    pc: &Arc<RTCPeerConnection>,
    outlets: &Outlets,
    mut signaling: SignalingClient,
    remote: &str,
) -> Result<(Channels, AbortOnDrop), anyhow::Error> {
    let mut channels = Vec::new();
    for channel in Channel::ALL {
        // Late sound is worse than a gap
        let options = (channel == Channel::Audio).then(|| RTCDataChannelInit {
            ordered: Some(false),
            max_retransmits: Some(0),
            ..Default::default()
        });
        let dc = pc.create_data_channel(channel.label(), options).await?;
        outlets.attach(&dc, channel);
        channels.push(dc);
    }
    let channels = Channels::try_from(channels).ok().expect("one per channel");

    send_local_candidates(pc, signaling.sender(), remote);
    let offer = pc.create_offer(None).await?;
    pc.set_local_description(offer.clone()).await?;
    signaling
        .sender()
        .send(SignalMessage::Offer { peer_id: remote.to_string(), sdp: offer.sdp, ice_servers: Vec::new() })
        .await?;
    info!("Sent offer to {}, waiting for answer...", remote);

    let mut early = Vec::new();
    let wait_answer = async {
        loop {
            match signaling.recv().await? {
                SignalMessage::Answer { peer_id, sdp } if peer_id == remote => return Ok::<_, ConnectError>(sdp),
                SignalMessage::IceCandidate { peer_id, candidate, sdp_mid, sdp_mline_index }
                    if peer_id == remote && early.len() < MAX_EARLY_CANDIDATES =>
                {
                    early.push(candidate_init(candidate, sdp_mid, sdp_mline_index));
                }
                _ => {}
            }
        }
    };
    let sdp = timeout(ANSWER_TIMEOUT, wait_answer).await.map_err(|_| ConnectError::NoAnswer)??;

    pc.set_remote_description(RTCSessionDescription::answer(sdp)?).await?;
    for candidate in early {
        let _ = pc.add_ice_candidate(candidate).await;
    }
    Ok((channels, receive_candidates(pc.clone(), signaling, remote.to_string())))
}

async fn new_peer_connection(
    ice_servers: &[IceServer],
) -> Result<(Arc<RTCPeerConnection>, Outlets, [mpsc::Receiver<ProtocolMessage>; Channel::ALL.len()]), anyhow::Error> {
    let _ = rustls::crypto::aws_lc_rs::default_provider().install_default();
    let config = RTCConfiguration { ice_servers: rtc_ice_servers(ice_servers), ..Default::default() };
    let pc = Arc::new(APIBuilder::new().build().new_peer_connection(config).await?);

    let (outlets, inboxes) = Outlets::new();
    let outlets_for_state = outlets.clone();
    pc.on_peer_connection_state_change(Box::new(move |state| {
        info!("Peer connection state: {}", state);
        if matches!(state, RTCPeerConnectionState::Failed | RTCPeerConnectionState::Closed) {
            outlets_for_state.close();
        }
        Box::pin(async {})
    }));
    Ok((pc, outlets, inboxes))
}

/// Forward local ICE candidates to the remote peer
fn send_local_candidates(pc: &RTCPeerConnection, signaling: SignalSender, remote: &str) {
    let remote = remote.to_string();
    pc.on_ice_candidate(Box::new(move |candidate| {
        let signaling = signaling.clone();
        let peer_id = remote.clone();
        Box::pin(async move {
            if let Some(Ok(json)) = candidate.map(|c| c.to_json()) {
                let _ = signaling
                    .send(SignalMessage::IceCandidate {
                        peer_id,
                        candidate: json.candidate,
                        sdp_mid: json.sdp_mid,
                        sdp_mline_index: json.sdp_mline_index,
                    })
                    .await;
            }
        })
    }));
}

/// Apply ICE candidates from the remote peer for as long as the returned guard lives
fn receive_candidates(pc: Arc<RTCPeerConnection>, mut signaling: SignalingClient, remote: String) -> AbortOnDrop {
    AbortOnDrop(tokio::spawn(async move {
        loop {
            match signaling.recv().await {
                Ok(SignalMessage::IceCandidate { peer_id, candidate, sdp_mid, sdp_mline_index })
                    if peer_id == remote =>
                {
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

/// Local addresses found after closing would keep their sockets and tasks forever (webrtc-ice 0.11),
/// so a connection that is still looking for some is closed later, in the background.
async fn close_connection(pc: Arc<RTCPeerConnection>) {
    const GATHERING_LIMIT: Duration = Duration::from_secs(15);

    let close = |pc: Arc<RTCPeerConnection>| async move {
        if let Err(e) = pc.close().await {
            debug!("Closing the connection: {}", e);
        }
    };
    if pc.ice_gathering_state() != RTCIceGatheringState::Gathering {
        return close(pc).await;
    }
    tokio::spawn(async move {
        let start = Instant::now();
        while pc.ice_gathering_state() == RTCIceGatheringState::Gathering && start.elapsed() < GATHERING_LIMIT {
            tokio::time::sleep(Duration::from_millis(100)).await;
        }
        close(pc).await;
    });
}

async fn wait_open(channels: &Channels) -> Result<(), ConnectError> {
    let all_open = async {
        while channels.iter().any(|dc| dc.ready_state() != RTCDataChannelState::Open) {
            tokio::time::sleep(Duration::from_millis(20)).await;
        }
    };
    timeout(OPEN_TIMEOUT, all_open).await.map_err(|_| ConnectError::NoRoute)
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
    let remote = Sha256::digest(&certificate).iter().map(|b| format!("{b:02x}")).collect::<Vec<_>>().join(":");

    let (caller, callee) = match role {
        Role::Caller => (local, remote),
        Role::Callee => (remote, local),
    };
    Ok(Sha256::digest(format!("rd-channel-binding-v1|{caller}|{callee}")).into())
}

/// What the signaling server offers, or public STUN servers if it has none
fn rtc_ice_servers(offered: &[IceServer]) -> Vec<RTCIceServer> {
    if offered.is_empty() {
        let urls = vec!["stun:stun.l.google.com:19302".into(), "stun:stun1.l.google.com:19302".into()];
        return vec![RTCIceServer { urls, ..Default::default() }];
    }
    let convert = |s: &IceServer| RTCIceServer {
        urls: s.urls.clone(),
        username: s.username.clone(),
        credential: s.credential.clone(),
        ..Default::default()
    };
    offered.iter().map(convert).collect()
}

impl WebRTCTransport {
    /// Connect to a host as the viewer
    pub async fn connect(
        signaling_url: &str,
        local_peer_id: &str,
        remote_peer_id: &str,
    ) -> Result<Self, anyhow::Error> {
        // A caller never needs its ID back, so its token is not kept
        let token = format!("{:032x}", rand::random::<u128>());
        let signaling = SignalingClient::connect(signaling_url, local_peer_id, &token).await?;
        let (pc, outlets, inboxes) = new_peer_connection(signaling.ice_servers()).await?;
        let result = send_offer(&pc, &outlets, signaling, remote_peer_id).await;
        Self::finish(pc, outlets, inboxes, remote_peer_id.to_string(), Role::Caller, result).await
    }

    /// Wait for the channels to open; closes the peer connection on any failure
    async fn finish(
        peer_connection: Arc<RTCPeerConnection>,
        outlets: Outlets,
        inboxes: [mpsc::Receiver<ProtocolMessage>; Channel::ALL.len()],
        remote_peer_id: String,
        role: Role,
        result: Result<(Channels, AbortOnDrop), anyhow::Error>,
    ) -> Result<Self, anyhow::Error> {
        let opened = async {
            let (channels, candidates) = result?;
            wait_open(&channels).await?;
            let binding = channel_binding(&peer_connection, role).await?;
            Ok::<_, anyhow::Error>((channels, candidates, binding))
        };
        match opened.await {
            Ok((channels, candidates, channel_binding)) => {
                info!("Connected to {}", remote_peer_id);
                Ok(Self(Arc::new(Inner {
                    peer_connection,
                    channels,
                    sending: Default::default(),
                    inboxes: inboxes.map(Mutex::new),
                    outlets,
                    remote_peer_id,
                    channel_binding,
                    _candidates: candidates,
                })))
            }
            Err(e) => {
                close_connection(peer_connection).await;
                Err(e)
            }
        }
    }

    pub fn remote_peer_id(&self) -> &str {
        &self.0.remote_peer_id
    }

    /// Identical on both ends unless the connection is intercepted
    pub fn channel_binding(&self) -> &[u8; 32] {
        &self.0.channel_binding
    }

    /// Send a message on its channel. Waits while the network is far behind.
    ///
    /// Not cancel safe: a long message cut off halfway breaks its channel, so only cancel this
    /// when the connection is given up as well.
    pub async fn send_msg(&self, message: &ProtocolMessage) -> Result<(), TransportError> {
        let data = postcard::to_stdvec(message).map_err(|e| TransportError::SendFailed(e.to_string()))?;
        let channel = message.channel();
        if data.len() > channel.max_message_size() {
            return Err(TransportError::SendFailed("message is too large".into()));
        }
        let dc = &self.0.channels[channel as usize];
        let _turn = self.0.sending[channel as usize].lock().await;
        for packet in fragment::split(&data) {
            dc.send(&packet).await.map_err(|e| TransportError::SendFailed(e.to_string()))?;
        }
        Ok(())
    }

    /// Next message on a channel. Cancel safe.
    pub async fn recv(&self, channel: Channel) -> Result<ProtocolMessage, TransportError> {
        self.0.inboxes[channel as usize].lock().await.recv().await.ok_or(TransportError::Closed)
    }

    /// Bytes sent on a channel that the other device has not received yet
    pub async fn queued(&self, channel: Channel) -> usize {
        self.0.channels[channel as usize].buffered_amount().await
    }

    pub async fn close(&self) {
        self.0.outlets.close();
        close_connection(self.0.peer_connection.clone()).await;
    }

    /// Close once control messages are delivered, so the peer learns why (waits at most 1 second)
    pub async fn close_after_flush(&self) {
        let start = Instant::now();
        while self.0.peer_connection.connection_state() == RTCPeerConnectionState::Connected
            && self.queued(Channel::Control).await > 0
            && start.elapsed() < Duration::from_secs(1)
        {
            tokio::time::sleep(Duration::from_millis(20)).await;
        }
        self.close().await;
    }
}

/// The control channel, as needed for authentication
#[async_trait]
impl Transport for WebRTCTransport {
    async fn send(&mut self, message: ProtocolMessage) -> Result<(), TransportError> {
        self.send_msg(&message).await
    }

    async fn receive(&mut self) -> Result<ProtocolMessage, TransportError> {
        self.recv(Channel::Control).await
    }
}
