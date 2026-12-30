use openh264::encoder::{
    BitRate, Complexity, Encoder, EncoderConfig, FrameRate, RateControlMode, UsageType, VuiConfig,
};
use openh264::formats::YUVSlices;
use openh264::{OpenH264API, Timestamp};
use openh264_sys2::{SBitrateInfo, ENCODER_OPTION_BITRATE, SPATIAL_LAYER_ALL};
use rd_core::{CodecError, PixelFormat, ScreenFrame};
use yuv::{BufferStoreMut, YuvConversionMode, YuvPlanarImageMut, YuvRange, YuvStandardMatrix};

/// Software H.264 encoder for screen content.
///
/// Keyframes are only made on request (and for a new picture size): the stream travels over a
/// reliable channel, and regular keyframes would cause regular bursts.
pub struct H264Encoder {
    encoder: Encoder,
    bitrate: u32,
    /// Bitrate that still has to be passed to the encoder
    new_bitrate: Option<u32>,
    want_keyframe: bool,
    size: (usize, usize),
    /// Reused I420 buffer
    yuv: Vec<u8>,
}

impl H264Encoder {
    pub fn new(bitrate: u32, max_fps: f32) -> Result<Self, CodecError> {
        let config = EncoderConfig::new()
            // For scrolling text this needs a seventh of the bandwidth of the camera mode
            .usage_type(UsageType::ScreenContentRealTime)
            .rate_control_mode(RateControlMode::Bitrate)
            .bitrate(BitRate::from_bps(bitrate))
            .max_frame_rate(FrameRate::from_hz(max_fps))
            .complexity(Complexity::Low)
            // Without this, decoders guess the colour matrix from the picture size
            .vui(VuiConfig::bt709())
            // Frames are skipped before encoding, when the network falls behind
            .skip_frames(false)
            // Not available for screen content
            .adaptive_quantization(false)
            .background_detection(false)
            // More threads do not make the screen content mode faster
            .num_threads(1);
        let encoder = Encoder::with_api_config(OpenH264API::from_source(), config).map_err(encoding_error)?;
        Ok(Self { encoder, bitrate, new_bitrate: None, want_keyframe: false, size: (0, 0), yuv: Vec::new() })
    }

    pub fn bitrate(&self) -> u32 {
        self.bitrate
    }

    /// In bits per second; applies from the next frame.
    pub fn set_bitrate(&mut self, bitrate: u32) {
        if bitrate != self.bitrate {
            self.bitrate = bitrate;
            self.new_bitrate = Some(bitrate);
        }
    }

    /// Make the next frame a keyframe, so a decoder can start from it
    pub fn request_keyframe(&mut self) {
        self.want_keyframe = true;
    }

    /// Returns an Annex B access unit. An odd last row or column is cut off, as 4:2:0 needs even sizes.
    pub fn encode(&mut self, frame: &ScreenFrame) -> Result<Vec<u8>, CodecError> {
        let (width, height) = (frame.width as usize & !1, frame.height as usize & !1);
        if !frame.is_valid() || width == 0 || height == 0 {
            return Err(CodecError::EncodingFailed("invalid frame".into()));
        }
        self.convert(frame, width, height)?;

        if self.size != (width, height) {
            // The encoder starts over with a keyframe, using the bitrate from its configuration
            self.size = (width, height);
            self.new_bitrate = Some(self.bitrate);
        } else {
            if self.want_keyframe {
                self.encoder.force_intra_frame();
            }
            if let Some(bitrate) = self.new_bitrate.take() {
                self.apply_bitrate(bitrate);
            }
        }
        self.want_keyframe = false;

        let (y, chroma) = self.yuv.split_at(width * height);
        let (u, v) = chroma.split_at(width * height / 4);
        let source = YUVSlices::new((y, u, v), (width, height), (width, width / 2, width / 2));
        let stream = self.encoder.encode_at(&source, Timestamp::ZERO).map_err(encoding_error)?;
        Ok(stream.to_vec())
    }

    fn apply_bitrate(&mut self, bitrate: u32) {
        let mut info = SBitrateInfo { iLayer: SPATIAL_LAYER_ALL, iBitrate: bitrate.min(i32::MAX as u32) as i32 };
        // SAFETY: the option takes a pointer to this struct and copies it. The encoder exists since
        // the first `encode`, which always runs before this.
        let result = unsafe {
            self.encoder.raw_api().set_option(ENCODER_OPTION_BITRATE, std::ptr::addr_of_mut!(info).cast())
        };
        if result != 0 {
            tracing::warn!("H.264 encoder refused a bitrate of {} (code {})", bitrate, result);
        }
    }

    fn convert(&mut self, frame: &ScreenFrame, width: usize, height: usize) -> Result<(), CodecError> {
        self.yuv.resize(width * height * 3 / 2, 0);
        let (y, chroma) = self.yuv.split_at_mut(width * height);
        let (u, v) = chroma.split_at_mut(width * height / 4);
        let mut planes = YuvPlanarImageMut {
            y_plane: BufferStoreMut::Borrowed(y),
            y_stride: width as u32,
            u_plane: BufferStoreMut::Borrowed(u),
            u_stride: width as u32 / 2,
            v_plane: BufferStoreMut::Borrowed(v),
            v_stride: width as u32 / 2,
            width: width as u32,
            height: height as u32,
        };
        let convert = match frame.format {
            PixelFormat::Bgra => yuv::bgra_to_yuv420,
            PixelFormat::Rgba => yuv::rgba_to_yuv420,
        };
        convert(
            &mut planes,
            &frame.data,
            frame.width * 4,
            YuvRange::Limited,
            YuvStandardMatrix::Bt709,
            YuvConversionMode::Balanced,
        )
        .map_err(encoding_error)
    }
}

fn encoding_error(error: impl std::fmt::Display) -> CodecError {
    CodecError::EncodingFailed(error.to_string())
}

#[cfg(test)]
mod tests {
    use super::*;
    use openh264::decoder::Decoder;
    use openh264::formats::YUVSource;

    fn picture(width: u32, height: u32, bgr: [u8; 3]) -> ScreenFrame {
        let data = [bgr[0], bgr[1], bgr[2], 255].repeat((width * height) as usize);
        ScreenFrame { data, width, height, format: PixelFormat::Bgra }
    }

    /// The viewer starts decoding at an SPS (NAL type 7) and reads the codec level from it
    fn is_keyframe(data: &[u8]) -> bool {
        data.starts_with(&[0, 0, 0, 1]) && data[4] & 0x1F == 7
    }

    #[test]
    fn colours_survive_and_odd_sizes_are_cropped() {
        for (width, height) in [(64, 64), (65, 67)] {
            let mut encoder = H264Encoder::new(2_000_000, 30.0).unwrap();
            let data = encoder.encode(&picture(width, height, [30, 60, 200])).unwrap();
            let mut decoder = Decoder::new().unwrap();
            let decoded = decoder.decode(&data).unwrap().expect("a picture");
            let (w, h) = decoded.dimensions();
            assert_eq!((w, h), (width as usize & !1, height as usize & !1));
            // Red 200, green 60, blue 30 in limited-range BT.709
            for (plane, expected) in [(decoded.y(), 91), (decoded.u(), 101), (decoded.v(), 191)] {
                assert!(plane[0].abs_diff(expected) <= 3, "{} instead of {expected}", plane[0]);
            }
        }
    }

    #[test]
    fn keyframes_only_at_the_start_on_request_and_for_new_sizes() {
        let mut encoder = H264Encoder::new(2_000_000, 30.0).unwrap();
        let small = picture(64, 64, [90, 90, 90]);
        assert!(is_keyframe(&encoder.encode(&small).unwrap()));
        for _ in 0..100 {
            assert!(!is_keyframe(&encoder.encode(&small).unwrap()));
        }
        encoder.request_keyframe();
        assert!(is_keyframe(&encoder.encode(&small).unwrap()));
        assert!(is_keyframe(&encoder.encode(&picture(128, 64, [90, 90, 90])).unwrap()));
    }

    #[test]
    fn bitrate_changes_take_effect() {
        let mut encoder = H264Encoder::new(8_000_000, 30.0).unwrap();
        // Noise moves every frame, so the rate control has to work
        let mut seed = 1u32;
        let mut noise = |encoder: &mut H264Encoder| {
            let mut frame = picture(640, 480, [0, 0, 0]);
            for byte in &mut frame.data {
                seed = seed.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
                *byte = (seed >> 26) as u8;
            }
            encoder.encode(&frame).unwrap().len()
        };
        let mut total = |encoder: &mut H264Encoder| (0..40).map(|_| noise(encoder)).sum::<usize>();
        let high = total(&mut encoder);
        encoder.set_bitrate(500_000);
        total(&mut encoder);
        let low = total(&mut encoder);
        assert!(low * 2 < high, "high {high}, low {low}");
    }
}
