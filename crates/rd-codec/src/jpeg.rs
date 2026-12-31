use jpeg_encoder::{ColorType, Encoder, SamplingFactor};
use rd_core::{CodecError, PixelFormat, ScreenFrame};

use crate::Rect;

/// Colours keep their full resolution from this quality on
const FULL_COLOUR: u8 = 80;

/// Encode the whole frame. `quality` goes from 1 to 100.
pub fn encode_frame(frame: &ScreenFrame, quality: u8) -> Result<Vec<u8>, CodecError> {
    if !frame.is_valid() {
        return Err(CodecError::EncodingFailed("invalid frame".into()));
    }
    encode(&frame.data, frame.width, frame.height, frame.format, quality)
}

/// Encode one part of the frame. `scratch` is a buffer to reuse between calls.
pub fn encode_tile(frame: &ScreenFrame, tile: Rect, quality: u8, scratch: &mut Vec<u8>) -> Result<Vec<u8>, CodecError> {
    if !frame.is_valid() || tile.x + tile.width > frame.width || tile.y + tile.height > frame.height {
        return Err(CodecError::EncodingFailed("invalid tile".into()));
    }
    let stride = frame.width as usize * 4;
    let columns = tile.x as usize * 4..(tile.x + tile.width) as usize * 4;
    scratch.clear();
    for row in frame.data.chunks_exact(stride).skip(tile.y as usize).take(tile.height as usize) {
        scratch.extend_from_slice(&row[columns.clone()]);
    }
    encode(scratch, tile.width, tile.height, frame.format, quality)
}

fn encode(data: &[u8], width: u32, height: u32, format: PixelFormat, quality: u8) -> Result<Vec<u8>, CodecError> {
    let too_large = |_| CodecError::EncodingFailed("picture is too large for JPEG".into());
    let (width, height) = (u16::try_from(width).map_err(too_large)?, u16::try_from(height).map_err(too_large)?);
    let color = match format {
        PixelFormat::Bgra => ColorType::Bgra,
        PixelFormat::Rgba => ColorType::Rgba,
    };
    let mut out = Vec::with_capacity(data.len() / 16);
    let mut encoder = Encoder::new(&mut out, quality);
    // Half the colour resolution saves a quarter of the data, but blurs coloured text
    encoder.set_sampling_factor(if quality < FULL_COLOUR { SamplingFactor::F_2_2 } else { SamplingFactor::F_1_1 });
    encoder.encode(data, width, height, color).map_err(|e| CodecError::EncodingFailed(e.to_string()))?;
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn tile_keeps_its_colours() {
        // Blue frame with a red tile, in BGRA
        let (width, height) = (320u32, 200u32);
        let tile = Rect { x: 128, y: 128, width: 128, height: 72 };
        let mut data = Vec::new();
        for y in 0..height {
            for x in 0..width {
                let red = x >= tile.x && x < tile.x + tile.width && y >= tile.y;
                data.extend_from_slice(if red { &[0, 0, 255, 255] } else { &[255, 0, 0, 255] });
            }
        }
        let frame = ScreenFrame { data, width, height, format: PixelFormat::Bgra };

        let jpeg = encode_tile(&frame, tile, 90, &mut Vec::new()).unwrap();
        let decoded = image::load_from_memory(&jpeg).unwrap().to_rgb8();
        assert_eq!(decoded.dimensions(), (128, 72));
        for pixel in decoded.pixels() {
            assert!(pixel[0] > 240 && pixel[1] < 15 && pixel[2] < 15, "{pixel:?}");
        }

        let whole = image::load_from_memory(&encode_frame(&frame, 90).unwrap()).unwrap().to_rgb8();
        assert!(whole.get_pixel(5, 5)[2] > 240);
        assert!(encode_tile(&frame, Rect { x: 300, ..tile }, 90, &mut Vec::new()).is_err());
    }
}
