//! Direct connection between two devices over WebRTC data channels.

mod fragment;
mod signaling;
mod transport;

pub use signaling::{ConnectError, SignalingClient};
pub use transport::{HostListener, Offer, WebRTCTransport};

/// Aborts the task when dropped.
struct AbortOnDrop(tokio::task::JoinHandle<()>);

impl Drop for AbortOnDrop {
    fn drop(&mut self) {
        self.0.abort();
    }
}
