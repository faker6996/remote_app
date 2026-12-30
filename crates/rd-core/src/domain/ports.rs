use async_trait::async_trait;

use super::error::{CaptureError, InjectionError, TransportError};
use super::models::{Cursor, DisplayInfo, InputEvent, ScreenFrame};
use super::protocol::ProtocolMessage;

/// Captures the screen
#[async_trait]
pub trait ScreenCapture: Send + Sync {
    /// Capture the current picture into `frame`, reusing its buffer
    async fn capture_into(&mut self, frame: &mut ScreenFrame) -> Result<(), CaptureError>;

    async fn get_displays(&self) -> Result<Vec<DisplayInfo>, CaptureError>;

    async fn set_target_display(&mut self, display_id: u32) -> Result<(), CaptureError>;

    /// The mouse pointer. `None` if it is part of the picture or not known.
    fn cursor(&mut self) -> Option<Cursor> {
        None
    }
}

/// Injects input events into the operating system
#[async_trait]
pub trait InputInjector: Send + Sync {
    async fn inject(&mut self, event: InputEvent) -> Result<(), InjectionError>;
}

/// An ordered, reliable message channel to the other device
#[async_trait]
pub trait Transport: Send + Sync {
    async fn send(&mut self, message: ProtocolMessage) -> Result<(), TransportError>;

    async fn receive(&mut self) -> Result<ProtocolMessage, TransportError>;
}
