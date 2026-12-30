use cpal::traits::{DeviceTrait, HostTrait, StreamTrait};
use tokio::sync::mpsc;
use tracing::{info, warn};

/// 16-bit little-endian samples, interleaved
#[derive(Debug, Clone)]
pub struct AudioChunk {
    pub sample_rate: u32,
    pub channels: u16,
    pub data: Vec<u8>,
}

/// Records the default input device until dropped
pub struct AudioCapture {
    _stop: std::sync::mpsc::Sender<()>,
}

/// About a second of sound; what does not fit is lost rather than delayed.
const QUEUE: usize = 100;

impl AudioCapture {
    /// The receiver ends right away if there is no usable device.
    pub fn start() -> (Self, mpsc::Receiver<AudioChunk>) {
        let (tx, rx) = mpsc::channel(QUEUE);
        let (stop, stopped) = std::sync::mpsc::channel::<()>();
        // The stream cannot move between threads, so it stays on this one
        std::thread::spawn(move || match open_stream(tx) {
            Ok(stream) => {
                info!("Audio capture started");
                let _ = stopped.recv();
                drop(stream);
                info!("Audio capture stopped");
            }
            Err(e) => warn!("No audio capture: {}", e),
        });
        (Self { _stop: stop }, rx)
    }
}

fn open_stream(tx: mpsc::Sender<AudioChunk>) -> Result<cpal::Stream, Box<dyn std::error::Error>> {
    let device = cpal::default_host().default_input_device().ok_or("no input device")?;
    let supported = device.default_input_config()?;
    let format = supported.sample_format();
    let config: cpal::StreamConfig = supported.into();
    let (sample_rate, channels) = (config.sample_rate.0, config.channels);
    let send = move |data: Vec<u8>| {
        let _ = tx.try_send(AudioChunk { sample_rate, channels, data });
    };
    let on_error = |e| warn!("Audio stream error: {}", e);
    let stream = match format {
        cpal::SampleFormat::F32 => device.build_input_stream(
            &config,
            move |samples: &[f32], _: &_| {
                send(samples.iter().flat_map(|s| ((s.clamp(-1.0, 1.0) * 32767.0) as i16).to_le_bytes()).collect())
            },
            on_error,
            None,
        )?,
        cpal::SampleFormat::I16 => device.build_input_stream(
            &config,
            move |samples: &[i16], _: &_| send(samples.iter().flat_map(|s| s.to_le_bytes()).collect()),
            on_error,
            None,
        )?,
        other => return Err(format!("unsupported sample format {other:?}").into()),
    };
    stream.play()?;
    Ok(stream)
}
