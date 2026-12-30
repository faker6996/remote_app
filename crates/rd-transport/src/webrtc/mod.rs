//! WebRTC Transport Module
//! 
//! Provides P2P transport using WebRTC DataChannels for direct
//! peer-to-peer communication without relay server.

mod transport;
mod signaling;

pub use transport::{HostListener, WebRTCTransport};
pub use signaling::{ConnectError, SignalingClient};

/// Aborts the task when dropped.
struct AbortOnDrop(tokio::task::JoinHandle<()>);

impl Drop for AbortOnDrop {
    fn drop(&mut self) {
        self.0.abort();
    }
}
