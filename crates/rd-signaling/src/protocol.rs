use serde::{Deserialize, Serialize};

/// Messages between a device and this server (must match rd-transport)
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(tag = "type")]
pub enum SignalMessage {
    Register {
        peer_id: String,
        /// Secret that lets the same device reclaim this ID after losing its connection
        #[serde(default)]
        token: String,
    },
    Registered {
        peer_id: String,
        #[serde(default)]
        ice_servers: Vec<IceServer>,
    },
    /// `peer_id` is the target on the way in and the verified sender on the way out, also below
    Offer {
        peer_id: String,
        sdp: String,
        /// Filled in by the server for the device that answers
        #[serde(default)]
        ice_servers: Vec<IceServer>,
    },
    Answer {
        peer_id: String,
        sdp: String,
    },
    IceCandidate {
        peer_id: String,
        candidate: String,
        sdp_mid: Option<String>,
        sdp_mline_index: Option<u16>,
    },
    Error {
        #[serde(default)]
        code: ErrorCode,
        message: String,
    },
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct IceServer {
    pub urls: Vec<String>,
    #[serde(default)]
    pub username: String,
    #[serde(default)]
    pub credential: String,
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
pub enum ErrorCode {
    #[default]
    Other,
    /// The ID is in use by another device
    IdTaken,
    /// The target of an offer is not online
    PeerNotFound,
    /// Too many offers to IDs that are not online
    TooManyRequests,
}
