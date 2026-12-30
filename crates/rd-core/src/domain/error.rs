use thiserror::Error;

#[derive(Debug, Error)]
pub enum CaptureError {
    #[error("Display not found: {0}")]
    DisplayNotFound(u32),
    #[error("Screen capture failed: {0}")]
    CaptureFailed(String),
    #[error("Unsupported platform")]
    UnsupportedPlatform,
    #[error("Permission denied")]
    PermissionDenied,
    #[error("Initialization failed: {0}")]
    InitializationFailed(String),
}

#[derive(Debug, Error)]
pub enum InjectionError {
    #[error("Input injection failed: {0}")]
    InjectionFailed(String),
    #[error("Unsupported platform")]
    UnsupportedPlatform,
    #[error("Initialization failed: {0}")]
    InitializationFailed(String),
    #[error("Unsupported event type")]
    UnsupportedEvent,
}

#[derive(Debug, Error)]
pub enum CodecError {
    #[error("Encoding failed: {0}")]
    EncodingFailed(String),
    #[error("Decoding failed: {0}")]
    DecodingFailed(String),
}

#[derive(Debug, Error)]
pub enum TransportError {
    #[error("Connection closed")]
    Closed,
    #[error("Send failed: {0}")]
    SendFailed(String),
    #[error("Invalid message: {0}")]
    InvalidMessage(String),
}
