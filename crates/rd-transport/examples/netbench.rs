//! Measures how a session feels on the current network: video from the host, input from the viewer,
//! and a file if `FILE` is set. `scripts/weak-network.sh` runs it on simulated networks.

#[path = "../tests/common/mod.rs"]
mod common;

use std::time::{Duration, Instant};

use common::{connect, signaling_server};
use rd_core::{Channel, CodecType, InputEvent, ProtocolMessage};
use rd_transport::{HostListener, WebRTCTransport};
use tokio::time::{interval, sleep, timeout, MissedTickBehavior};

/// Until the connection knows its speed
const WARM_UP: Duration = Duration::from_secs(4);
const DURATION: Duration = Duration::from_secs(16);
const FULL_BITRATE: f64 = 6e6;

/// Both peers run here, so one clock is enough. The time travels inside the messages.
#[derive(Clone, Copy)]
struct Clock(Instant);

impl Clock {
    fn now(self) -> u64 {
        self.0.elapsed().as_micros() as u64
    }

    fn is_over(self) -> bool {
        self.0.elapsed() > WARM_UP + DURATION
    }

    /// Milliseconds since then, without the warm-up
    fn delay(self, sent: u64) -> Option<f64> {
        (u128::from(sent) > WARM_UP.as_micros()).then(|| (self.now() - sent) as f64 / 1000.0)
    }
}

/// Adapts to the network like video.rs in the app
async fn send_video(host: WebRTCTransport, clock: Clock) {
    let round_trip = std::env::var("RTT").ok().and_then(|v| v.parse().ok()).unwrap_or(0.0);
    let (mut factor, mut behind, mut total, mut since) = (1.0f64, 0u32, 0u32, Instant::now());
    let mut frames = interval(Duration::from_micros(33_333));
    frames.set_missed_tick_behavior(MissedTickBehavior::Delay);
    while !clock.is_over() {
        frames.tick().await;
        loop {
            let bitrate = (FULL_BITRATE * factor).max(300_000.0);
            let limit = (bitrate / 8.0 * (round_trip + 100.0) / 1000.0).max(16.0 * 1024.0);
            let is_behind = host.queued(Channel::Video).await as f64 > limit;
            total += 1;
            behind += u32::from(is_behind);
            if since.elapsed() >= Duration::from_secs(1) {
                if f64::from(behind) / f64::from(total) > 0.2 {
                    factor = (factor * 0.75).max(0.05);
                } else if behind == 0 {
                    factor = (factor * 1.08).min(1.0);
                }
                (behind, total, since) = (0, 0, Instant::now());
            }
            if !is_behind {
                let data = vec![7; (bitrate / 8.0 / 30.0) as usize];
                let frame = ProtocolMessage::ScreenFrame {
                    sequence: clock.now(),
                    width: 1,
                    height: 1,
                    codec: CodecType::H264,
                    data,
                };
                let _ = host.send_msg(&frame).await;
                break;
            }
            sleep(Duration::from_millis(5)).await;
        }
    }
}

async fn send_input(viewer: WebRTCTransport, clock: Clock) {
    while !clock.is_over() {
        let event = InputEvent::MouseMove { x: clock.now() as i32, y: 0 };
        let _ = viewer.send_msg(&ProtocolMessage::InputEvent(event)).await;
        sleep(Duration::from_millis(16)).await;
    }
}

/// Like files.rs in the app
async fn send_file(viewer: WebRTCTransport, clock: Clock) {
    while !clock.is_over() {
        while viewer.queued(Channel::Files).await > 128 * 1024 {
            sleep(Duration::from_millis(2)).await;
        }
        let chunk = ProtocolMessage::FileChunk { transfer_id: "1".into(), data: vec![1; 32_000] };
        let _ = viewer.send_msg(&chunk).await;
    }
}

/// Pass every message of the channel to `handle` until the time is over
async fn receive(from: WebRTCTransport, channel: Channel, clock: Clock, mut handle: impl FnMut(ProtocolMessage)) {
    while !clock.is_over() {
        if let Ok(Ok(message)) = timeout(Duration::from_millis(200), from.recv(channel)).await {
            handle(message);
        }
    }
}

/// Median, 95th percentile and largest value
fn summary(mut values: Vec<f64>) -> String {
    values.sort_by(f64::total_cmp);
    let at = |share: f64| values.get((values.len().saturating_sub(1) as f64 * share) as usize).unwrap_or(&f64::NAN);
    format!("{:5.0} {:5.0} {:5.0}", at(0.5), at(0.95), at(1.0))
}

#[tokio::main]
async fn main() {
    let url = signaling_server().await;
    let mut listener = HostListener::register(&url, "HOST", "token").await.expect("signaling server");
    let (host, viewer) = connect(&url, &mut listener, "VIEWER").await;
    let clock = Clock(Instant::now());

    tokio::spawn(send_video(host.clone(), clock));
    tokio::spawn(send_input(viewer.clone(), clock));
    if std::env::var_os("FILE").is_some() {
        tokio::spawn(send_file(viewer.clone(), clock));
    }

    let (mut pictures, mut inputs) = (Vec::new(), Vec::new());
    let (mut video_bytes, mut file_bytes) = (0, 0);
    let video = receive(viewer.clone(), Channel::Video, clock, |message| {
        let ProtocolMessage::ScreenFrame { sequence, data, .. } = message else { return };
        if let Some(delay) = clock.delay(sequence) {
            pictures.push(delay);
            video_bytes += data.len();
        }
    });
    let input = receive(host.clone(), Channel::Control, clock, |message| {
        if let ProtocolMessage::InputEvent(InputEvent::MouseMove { x, .. }) = message {
            inputs.extend(clock.delay(x as u64));
        }
    });
    let file = receive(host.clone(), Channel::Files, clock, |message| {
        if let ProtocolMessage::FileChunk { data, .. } = message {
            file_bytes += data.len();
        }
    });
    tokio::join!(video, input, file);

    let mbps = |bytes: usize, time: Duration| bytes as f64 * 8e-6 / time.as_secs_f64();
    println!(
        "{:4.0} FPS {:5.1} Mbit/s | picture {} ms | input {} ms | file {:6.1} Mbit/s",
        pictures.len() as f64 / DURATION.as_secs_f64(),
        mbps(video_bytes, DURATION),
        summary(pictures),
        summary(inputs),
        mbps(file_bytes, WARM_UP + DURATION),
    );
    std::process::exit(0);
}
