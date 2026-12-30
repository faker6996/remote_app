//! Messages between viewer and host. See docs/protocol.md.

use serde::{Deserialize, Serialize};

use super::models::{CodecType, CursorShape, DisplayInfo, InputEvent, SessionPermissions, StreamQuality};

/// Devices only talk to each other if they have the same version. Raise it whenever an existing
/// message changes.
pub const PROTOCOL_VERSION: u32 = 4;

/// Separate streams, so that a lost packet or a large file on one does not hold up the others.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Channel {
    /// Session control, input and clipboard
    Control,
    Video,
    /// May lose messages
    Audio,
    Files,
}

impl Channel {
    pub const ALL: [Self; 4] = [Self::Control, Self::Video, Self::Audio, Self::Files];

    pub fn label(self) -> &'static str {
        match self {
            Self::Control => "control",
            Self::Video => "video",
            Self::Audio => "audio",
            Self::Files => "files",
        }
    }

    /// Largest message accepted from the other device
    pub fn max_message_size(self) -> usize {
        match self {
            Self::Control => 2 * 1024 * 1024,
            Self::Video => 64 * 1024 * 1024,
            Self::Audio | Self::Files => 60 * 1024,
        }
    }
}

/// Postcard identifies variants by position, so new ones go at the end.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub enum ProtocolMessage {
    /// First message in both directions. Its layout must never change.
    Hello {
        version: u32,
    },

    // Authentication. The viewer sends either `PasswordStart` or `VerifyCommit` first.
    /// Viewer -> host: OPAQUE credential request
    PasswordStart {
        message: Vec<u8>,
    },
    /// Host -> viewer: OPAQUE credential response
    PasswordChallenge {
        message: Vec<u8>,
    },
    /// Viewer -> host: OPAQUE credential finalization
    PasswordFinish {
        message: Vec<u8>,
    },
    /// Viewer -> host: hash of the viewer's nonce for the verification code
    VerifyCommit {
        commitment: [u8; 32],
    },
    /// Host -> viewer, then viewer -> host: nonces for the verification code
    VerifyNonce {
        nonce: [u8; 32],
    },
    /// Viewer -> host: continue a session whose connection was lost, proving knowledge of its key
    Resume {
        proof: [u8; 32],
    },
    /// Host -> viewer: proves that the host knows the key as well
    ResumeAccepted {
        proof: [u8; 32],
    },
    /// Host -> viewer: the session starts. A refusal is a `SessionEnd` instead.
    SessionStarted {
        permissions: SessionPermissions,
        /// Secret for `Resume`
        resume_key: [u8; 32],
    },

    // Session
    SessionEnd {
        reason: String,
    },
    /// Both ways, about once a second. The other side returns `nonce` in a `Pong`.
    Ping {
        nonce: u64,
    },
    Pong {
        nonce: u64,
    },

    // Video
    /// Host -> viewer: the whole screen
    ScreenFrame {
        sequence: u64,
        width: u32,
        height: u32,
        codec: CodecType,
        #[serde(with = "super::bytes")]
        data: Vec<u8>,
    },
    /// Host -> viewer: a changed part of the screen, as JPEG
    ScreenTile {
        sequence: u64,
        x: u32,
        y: u32,
        width: u32,
        height: u32,
        #[serde(with = "super::bytes")]
        data: Vec<u8>,
    },
    DisplayList {
        displays: Vec<DisplayInfo>,
        /// The one on screen
        selected: u32,
    },
    SelectDisplay {
        display_id: u32,
    },
    /// Viewer -> host. The next frame is complete, so this also restarts a broken stream.
    SelectCodec {
        codec: CodecType,
    },
    SetQuality {
        quality: StreamQuality,
    },

    InputEvent(InputEvent),

    ClipboardSync {
        text: String,
    },

    // Files
    FileTransferRequest {
        transfer_id: String,
        file_name: String,
        file_size: u64,
    },
    FileTransferResponse {
        transfer_id: String,
        accepted: bool,
    },
    FileChunk {
        transfer_id: String,
        #[serde(with = "super::bytes")]
        data: Vec<u8>,
    },
    FileTransferComplete {
        transfer_id: String,
    },

    /// 16-bit little-endian PCM, interleaved
    AudioFrame {
        sample_rate: u32,
        channels: u16,
        #[serde(with = "super::bytes")]
        data: Vec<u8>,
    },

    /// Host -> viewer, only from systems that capture the screen without the pointer
    CursorShape(CursorShape),
    CursorPosition {
        x: i32,
        y: i32,
    },
}

impl ProtocolMessage {
    /// The channel this message travels on. Receivers ignore it anywhere else.
    pub fn channel(&self) -> Channel {
        match self {
            Self::ScreenFrame { .. } | Self::ScreenTile { .. } => Channel::Video,
            Self::AudioFrame { .. } => Channel::Audio,
            Self::FileTransferRequest { .. }
            | Self::FileTransferResponse { .. }
            | Self::FileChunk { .. }
            | Self::FileTransferComplete { .. } => Channel::Files,
            _ => Channel::Control,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Data from the other device must never crash this one, whatever it contains
    #[test]
    fn damaged_messages_are_refused() {
        let messages = [
            ProtocolMessage::Hello { version: PROTOCOL_VERSION },
            ProtocolMessage::SessionEnd { reason: "đã kết thúc".into() },
            ProtocolMessage::ScreenTile { sequence: 9, x: 1, y: 2, width: 64, height: 64, data: vec![7; 300] },
            ProtocolMessage::FileTransferRequest { transfer_id: "a".into(), file_name: "b".into(), file_size: 1 << 40 },
            ProtocolMessage::InputEvent(InputEvent::MouseScroll { delta_x: -120, delta_y: 120 }),
        ];
        // xorshift, so that a failure can be repeated
        let mut seed = 0x9E37_79B9_7F4A_7C15_u64;
        let mut random = move || {
            seed ^= seed << 13;
            seed ^= seed >> 7;
            seed ^= seed << 17;
            seed as usize
        };
        for message in &messages {
            let bytes = postcard::to_stdvec(message).unwrap();
            assert_eq!(&postcard::from_bytes::<ProtocolMessage>(&bytes).unwrap(), message);
            for end in 0..bytes.len() {
                assert!(postcard::from_bytes::<ProtocolMessage>(&bytes[..end]).is_err(), "cut at {end}");
            }
            for _ in 0..50_000 {
                let mut damaged = bytes.clone();
                for _ in 0..=random() % 4 {
                    let at = random() % damaged.len();
                    damaged[at] = random() as u8;
                }
                let _ = postcard::from_bytes::<ProtocolMessage>(&damaged);
            }
        }
        for _ in 0..200_000 {
            let noise: Vec<u8> = (0..random() % 64).map(|_| random() as u8).collect();
            let _ = postcard::from_bytes::<ProtocolMessage>(&noise);
        }
    }
}
