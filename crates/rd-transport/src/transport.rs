//! Peer connection with one data channel per kind of traffic (see [`Channel`]).

use std::collections::HashMap;
use std::sync::{Arc, Mutex as StdMutex, PoisonError};
use std::time::Duration;

use async_trait::async_trait;
use rd_core::{Channel, ProtocolMessage, Transport, TransportError};
use sha2::{Digest, Sha256};
use tokio::sync::{mpsc, Mutex};
use tokio::time::{timeout, Instant};
use tokio_util::sync::CancellationToken;
use tracing::{debug, info, warn};
use webrtc::data_channel::{DataChannel, DataChannelEvent, RTCDataChannelInit, RTCDataChannelState};
use webrtc::peer_connection::{
    PeerConnection, PeerConnectionBuilder, PeerConnectionEventHandler, RTCConfigurationBuilder, RTCIceCandidateInit,
    RTCIceServer, RTCIceTransportPolicy, RTCPeerConnectionIceEvent, RTCPeerConnectionState, RTCSessionDescription,
    SettingEngine, SettingEngineBuilder,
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

type Channels = [OpenChannel; Channel::ALL.len()];
type Inboxes = [mpsc::Receiver<ProtocolMessage>; Channel::ALL.len()];

/// Connection to another device; cheap to clone. Call `close` when done with it.
#[derive(Clone)]
pub struct WebRTCTransport(Arc<Inner>);

struct Inner {
    peer_connection: Arc<dyn PeerConnection>,
    channels: Channels,
    /// One sender at a time, or the packets of two messages would mix
    sending: [Mutex<()>; Channel::ALL.len()],
    inboxes: [Mutex<mpsc::Receiver<ProtocolMessage>>; Channel::ALL.len()],
    closed: CancellationToken,
    remote_peer_id: String,
    channel_binding: [u8; 32],
    /// Applies late ICE candidates
    _candidates: AbortOnDrop,
}

struct OpenChannel {
    dc: Arc<dyn DataChannel>,
    /// Receives what arrives on it
    _reader: AbortOnDrop,
}

impl OpenChannel {
    /// Pass on messages until the channel closes, which also closes the `inbox`
    fn new(
        dc: Arc<dyn DataChannel>,
        channel: Channel,
        inbox: mpsc::Sender<ProtocolMessage>,
        closed: CancellationToken,
    ) -> Self {
        let (source, stop) = (dc.clone(), closed.clone());
        let read = async move {
            let mut assembler = Assembler::new(channel.max_message_size());
            while let Some(event) = source.poll().await {
                let packet = match event {
                    DataChannelEvent::OnMessage(packet) => packet,
                    DataChannelEvent::OnClose => return,
                    _ => continue,
                };
                let message = match assembler.push(&packet.data) {
                    Ok(None) => continue,
                    Ok(Some(data)) => postcard::from_bytes::<ProtocolMessage>(&data).ok(),
                    Err(fragment::Malformed) => None,
                };
                match message {
                    // The other device has to wait while the inbox is full
                    Some(message) if message.channel() == channel => {
                        if inbox.send(message).await.is_err() {
                            return;
                        }
                    }
                    _ => {
                        warn!("Closing the connection: invalid data on channel {:?}", channel);
                        closed.cancel();
                    }
                }
            }
        };
        let reader = tokio::spawn(async move {
            tokio::select! {
                _ = read => {}
                _ = stop.cancelled() => {}
            }
        });
        Self { dc, _reader: AbortOnDrop(reader) }
    }
}

/// Reacts to what the peer connection reports
struct Handler {
    signaling: SignalSender,
    remote: String,
    closed: CancellationToken,
    /// For channels opened by the other device; empty for those opened here
    outlets: StdMutex<[Option<mpsc::Sender<ProtocolMessage>>; Channel::ALL.len()]>,
    opened: mpsc::UnboundedSender<(Channel, OpenChannel)>,
}

#[async_trait]
impl PeerConnectionEventHandler for Handler {
    /// Forward local ICE candidates to the remote peer
    async fn on_ice_candidate(&self, event: RTCPeerConnectionIceEvent) {
        let Ok(RTCIceCandidateInit { candidate, sdp_mid, sdp_mline_index, .. }) = event.candidate.to_json() else {
            return;
        };
        let peer_id = self.remote.clone();
        let _ = self.signaling.send(SignalMessage::IceCandidate { peer_id, candidate, sdp_mid, sdp_mline_index }).await;
    }

    async fn on_connection_state_change(&self, state: RTCPeerConnectionState) {
        info!("Peer connection state: {}", state);
        // After an orderly end the channels close by themselves, once everything is read
        if state == RTCPeerConnectionState::Failed {
            self.closed.cancel();
        }
    }

    async fn on_data_channel(&self, dc: Arc<dyn DataChannel>) {
        let Ok(label) = dc.label().await else { return };
        let Some(channel) = Channel::ALL.into_iter().find(|c| c.label() == label) else { return };
        let outlet = self.outlets.lock().unwrap_or_else(PoisonError::into_inner)[channel as usize].take();
        if let Some(outlet) = outlet {
            let _ = self.opened.send((channel, OpenChannel::new(dc, channel, outlet, self.closed.clone())));
        }
    }
}

/// A peer connection whose channels are not open yet
struct Connecting {
    pc: Arc<dyn PeerConnection>,
    closed: CancellationToken,
    remote: String,
    inboxes: Inboxes,
    /// Channels that the other device opened
    opened: mpsc::UnboundedReceiver<(Channel, OpenChannel)>,
    /// For the channels that are opened here
    outlets: Option<[mpsc::Sender<ProtocolMessage>; Channel::ALL.len()]>,
}

impl Connecting {
    async fn new(
        ice_servers: &[IceServer],
        signaling: SignalSender,
        remote: String,
        role: Role,
    ) -> Result<Self, anyhow::Error> {
        let [(a, ra), (b, rb), (c, rc), (d, rd)] = Channel::ALL.map(|_| mpsc::channel(INBOX_SIZE));
        let outlets = [a, b, c, d];
        let (outlets, remote_outlets) = match role {
            Role::Caller => (Some(outlets), Default::default()),
            Role::Callee => (None, outlets.map(Some)),
        };
        let closed = CancellationToken::new();
        let (opened_tx, opened) = mpsc::unbounded_channel();
        let handler = Arc::new(Handler {
            signaling,
            remote: remote.clone(),
            closed: closed.clone(),
            outlets: StdMutex::new(remote_outlets),
            opened: opened_tx,
        });
        let build = |addresses: Vec<&'static str>| {
            let mut config = RTCConfigurationBuilder::new().with_ice_servers(rtc_ice_servers(ice_servers));
            // For checking that the TURN server works
            if std::env::var_os("RD_RELAY_ONLY").is_some() {
                config = config.with_ice_transport_policy(RTCIceTransportPolicy::Relay);
            }
            let config = config.build();
            PeerConnectionBuilder::new()
                .with_configuration(config)
                .with_setting_engine(settings())
                .with_handler(handler.clone())
                .with_udp_addrs(addresses)
                .build()
        };
        let pc: Arc<dyn PeerConnection> = match build(vec!["0.0.0.0:0", "[::]:0"]).await {
            Ok(pc) => Arc::new(pc),
            Err(e) => {
                debug!("Trying again without IPv6: {}", e);
                Arc::new(build(vec!["0.0.0.0:0"]).await?)
            }
        };
        Ok(Self { pc, closed, remote, inboxes: [ra, rb, rc, rd], opened, outlets })
    }

    /// Wait for the channels to open; closes the peer connection on any failure
    async fn finish(
        self,
        role: Role,
        result: Result<(Channels, AbortOnDrop), anyhow::Error>,
    ) -> Result<WebRTCTransport, anyhow::Error> {
        let opened = async {
            let (channels, candidates) = result?;
            wait_open(&channels).await?;
            let binding = channel_binding(&*self.pc, role).await?;
            Ok::<_, anyhow::Error>((channels, candidates, binding))
        };
        match opened.await {
            Ok((channels, candidates, channel_binding)) => {
                info!("Connected to {}", self.remote);
                Ok(WebRTCTransport(Arc::new(Inner {
                    peer_connection: self.pc,
                    channels,
                    sending: Default::default(),
                    inboxes: self.inboxes.map(Mutex::new),
                    closed: self.closed,
                    remote_peer_id: self.remote,
                    channel_binding,
                    _candidates: candidates,
                })))
            }
            Err(e) => {
                close_connection(&*self.pc).await;
                Err(e)
            }
        }
    }
}

/// Keeps the mouse and the keyboard quick on networks that lose packets or are busy with a file
fn settings() -> SettingEngine {
    SettingEngineBuilder::new()
        // Notice lost packets by time. Otherwise the last ones wait for the timeout below.
        .with_sctp_rack_tlp(true)
        // At least one second by default. It has to stay above the 200 ms that an answer may take.
        .with_sctp_rto(Duration::from_millis(500), Duration::from_millis(300), Duration::from_secs(2))
        // The channels take turns, so that input does not queue behind a file or a picture
        .with_sctp_weighted_fair_queueing(true)
        .build()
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
        let signaling = self.signals.clone();
        let mut connecting = Connecting::new(&self.ice_servers, signaling, self.remote.clone(), Role::Callee).await?;
        let result = answer_offer(&mut connecting, self).await;
        connecting.finish(Role::Callee, result).await
    }
}

async fn answer_offer(connecting: &mut Connecting, offer: Offer) -> Result<(Channels, AbortOnDrop), anyhow::Error> {
    let Offer { remote, sdp, signals, mut candidates, .. } = offer;
    let pc = connecting.pc.clone();
    pc.set_remote_description(RTCSessionDescription::offer(sdp)?).await?;
    let answer = pc.create_answer(None).await?;
    pc.set_local_description(answer.clone()).await?;
    signals.send(SignalMessage::Answer { peer_id: remote, sdp: answer.sdp }).await?;

    let apply_candidates = AbortOnDrop(tokio::spawn(async move {
        while let Some(candidate) = candidates.recv().await {
            let _ = pc.add_ice_candidate(candidate).await;
        }
    }));

    let all_channels = async {
        let mut channels = Channel::ALL.map(|_| None);
        while channels.iter().any(Option::is_none) {
            let (channel, open) = connecting.opened.recv().await?;
            channels[channel as usize] = Some(open);
        }
        Some(channels.map(|c| c.expect("checked above")))
    };
    let channels = timeout(OPEN_TIMEOUT, all_channels).await.ok().flatten().ok_or(ConnectError::NoRoute)?;
    Ok((channels, apply_candidates))
}

async fn send_offer(
    connecting: &mut Connecting,
    mut signaling: SignalingClient,
) -> Result<(Channels, AbortOnDrop), anyhow::Error> {
    let (pc, remote) = (&connecting.pc, connecting.remote.as_str());
    let mut channels = Vec::new();
    for (channel, outlet) in Channel::ALL.into_iter().zip(connecting.outlets.take().into_iter().flatten()) {
        // Late sound is worse than a gap
        let options = (channel == Channel::Audio).then(|| RTCDataChannelInit {
            ordered: false,
            max_retransmits: Some(0),
            ..Default::default()
        });
        let dc = pc.create_data_channel(channel.label(), options).await?;
        channels.push(OpenChannel::new(dc, channel, outlet, connecting.closed.clone()));
    }
    let channels = Channels::try_from(channels).ok().expect("one per channel");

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

/// Apply ICE candidates from the remote peer for as long as the returned guard lives
fn receive_candidates(pc: Arc<dyn PeerConnection>, mut signaling: SignalingClient, remote: String) -> AbortOnDrop {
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

async fn close_connection(pc: &dyn PeerConnection) {
    if let Err(e) = pc.close().await {
        debug!("Closing the connection: {}", e);
    }
}

async fn wait_open(channels: &Channels) -> Result<(), ConnectError> {
    let all_open = async {
        for channel in channels {
            while !matches!(channel.dc.ready_state().await, Ok(RTCDataChannelState::Open)) {
                tokio::time::sleep(Duration::from_millis(20)).await;
            }
        }
    };
    timeout(OPEN_TIMEOUT, all_open).await.map_err(|_| ConnectError::NoRoute)
}

/// Hash of the certificates both ends really use for DTLS. The two peers compute the same value
/// only if nobody sits in between, so it is what authentication must be tied to. The remote part
/// comes from the handshake, not from the SDP, which the signaling server could have changed.
async fn channel_binding(pc: &dyn PeerConnection, role: Role) -> Result<[u8; 32], anyhow::Error> {
    let description = pc.local_description().await.ok_or_else(|| anyhow::anyhow!("no local description"))?;
    let local = description
        .sdp
        .lines()
        .find_map(|line| line.trim().strip_prefix("a=fingerprint:sha-256 "))
        .ok_or_else(|| anyhow::anyhow!("no local certificate"))?
        .to_lowercase();
    let sctp = pc.sctp().await.ok_or_else(|| anyhow::anyhow!("no transport for data channels"))?;
    let certificates = sctp.transport().get_remote_certificates().await?;
    // The first one is what the other end has the key for
    let certificate = certificates.first().ok_or_else(|| anyhow::anyhow!("no remote certificate"))?;
    let remote = Sha256::digest(certificate).iter().map(|b| format!("{b:02x}")).collect::<Vec<_>>().join(":");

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
        let sender = signaling.sender();
        let mut connecting =
            Connecting::new(signaling.ice_servers(), sender, remote_peer_id.to_string(), Role::Caller).await?;
        let result = send_offer(&mut connecting, signaling).await;
        connecting.finish(Role::Caller, result).await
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
        let dc = &self.0.channels[channel as usize].dc;
        let _turn = self.0.sending[channel as usize].lock().await;
        for packet in fragment::split(&data) {
            dc.send(packet).await.map_err(|e| TransportError::SendFailed(e.to_string()))?;
        }
        Ok(())
    }

    /// Next message on a channel. Cancel safe.
    pub async fn recv(&self, channel: Channel) -> Result<ProtocolMessage, TransportError> {
        self.0.inboxes[channel as usize].lock().await.recv().await.ok_or(TransportError::Closed)
    }

    /// Bytes sent on a channel that the other device has not received yet
    pub async fn queued(&self, channel: Channel) -> usize {
        self.0.channels[channel as usize].dc.outstanding_bytes().await.unwrap_or(0)
    }

    pub async fn close(&self) {
        self.0.closed.cancel();
        close_connection(&*self.0.peer_connection).await;
    }

    /// Close once control messages are delivered, so the peer learns why (waits at most 1 second)
    pub async fn close_after_flush(&self) {
        let start = Instant::now();
        while !self.0.closed.is_cancelled()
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
