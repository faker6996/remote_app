//! Video compression: H.264 for the whole screen, JPEG for tiles and as the fallback.

mod changes;
mod h264;
mod jpeg;

pub use changes::{find_changes, Changes, Rect};
pub use h264::H264Encoder;
pub use jpeg::{encode_frame as encode_jpeg, encode_tile as encode_jpeg_tile};
