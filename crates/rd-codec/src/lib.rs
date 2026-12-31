//! Video compression: H.264 for movement, JPEG for sharp tiles and as the fallback.

mod changes;
mod h264;
mod jpeg;

pub use changes::{all_tiles, find_changes, Changes, Rect};
pub use h264::H264Encoder;
pub use jpeg::{encode_frame as encode_jpeg, encode_tile as encode_jpeg_tile};
