//! Host side of the video: a thread that captures, compresses and sends the screen.
//!
//! It never works ahead of the network, sends nothing while the picture stays the same, and then
//! looks at the screen less often. What travels as video and what as tiles: see sharpen.rs.

use std::sync::atomic::{AtomicI32, Ordering};
use std::sync::mpsc::{self, RecvTimeoutError};
use std::sync::Arc;
use std::time::{Duration, Instant};

use rd_codec::{encode_jpeg, encode_jpeg_tile, find_changes, Changes, H264Encoder, Rect};
use rd_core::{
    CaptureError, Channel, CodecType, DisplayInfo, ProtocolMessage, ScreenCapture, ScreenFrame, StreamQuality,
};
use tokio::runtime::Handle;
use tokio::sync::oneshot;
use tracing::{info, warn};

use crate::session::Session;
use crate::sharpen::{Sharpener, Step};

const MAX_FPS: u32 = 30;
const FRAME_TIME: Duration = Duration::from_nanos(1_000_000_000 / MAX_FPS as u64);
/// How often to look for changes once nothing has moved for a while
const IDLE_TIME: Duration = Duration::from_millis(100);
const FRAMES_UNTIL_IDLE: u32 = 10;
/// H.264 frames sent after the last change when no tiles follow; they improve the picture
const REFINING_FRAMES: u32 = 15;
/// Sharp tiles may take this many times the bitrate of the video, as they are sent only once
const SHARPENING_SPEED: usize = 4;
/// Small ones hardly need data, but the viewer has to draw them all
const TILES_PER_FRAME: usize = 40;
/// While the network catches up
const BACKLOG_WAIT: Duration = Duration::from_millis(5);
const DISPLAY_CHECK: Duration = Duration::from_secs(5);
/// Give up if the screen cannot be captured for this long
const CAPTURE_TIMEOUT: Duration = Duration::from_secs(20);
const REPORT_INTERVAL: Duration = Duration::from_secs(60);

pub enum Command {
    /// Also starts over with a complete picture
    Codec(CodecType),
    Quality(StreamQuality),
    Display(u32),
    /// The viewer did something, so the picture is about to change
    Wake,
}

#[derive(Default)]
struct Origin(AtomicI32, AtomicI32);

/// Controls the thread, which stops once this is dropped.
pub struct Control {
    commands: mpsc::Sender<Command>,
    origin: Arc<Origin>,
}

impl Control {
    pub fn send(&self, command: Command) {
        let _ = self.commands.send(command);
    }

    /// Position of the shown monitor on the desktop
    pub fn origin(&self) -> (i32, i32) {
        (self.origin.0.load(Ordering::Relaxed), self.origin.1.load(Ordering::Relaxed))
    }
}

/// The receiver gets the reason if the screen cannot be shown, and an error when the thread just stops.
pub fn start(session: Arc<Session>) -> (Control, oneshot::Receiver<String>) {
    let (commands, receiver) = mpsc::channel();
    let origin = Arc::new(Origin::default());
    let (failed_tx, failed) = oneshot::channel();
    let control = Control { commands, origin: origin.clone() };
    let runtime = Handle::current();
    let spawned = std::thread::Builder::new().name("video".into()).spawn(move || {
        let mut stream = match Stream::new(session, origin, runtime) {
            Ok(stream) => stream,
            Err(e) => {
                warn!("Cannot capture the screen: {}", e);
                let _ = failed_tx.send("The other device cannot capture its screen".to_string());
                return;
            }
        };
        if let Err(e) = stream.run(receiver) {
            warn!("Screen capture failed: {}", e);
            let _ = failed_tx.send("The other device can no longer capture its screen".to_string());
        }
    });
    if let Err(e) = spawned {
        warn!("Cannot start the video thread: {}", e);
    }
    (control, failed)
}

struct Stream {
    session: Arc<Session>,
    origin: Arc<Origin>,
    runtime: Handle,
    capture: Box<dyn ScreenCapture>,
    displays: Vec<DisplayInfo>,
    selected: Option<u32>,
    displays_checked: Instant,

    codec: CodecType,
    quality: StreamQuality,
    /// Only exists while H.264 is in use
    encoder: Option<H264Encoder>,
    sharpener: Sharpener,
    /// Lowers the bitrate when the network is slower than that
    pace: Pace,
    current: ScreenFrame,
    previous: ScreenFrame,
    tile: Vec<u8>,
    /// Send the next picture completely
    refresh: bool,
    unchanged: u32,
    /// Last position sent
    cursor: Option<(i32, i32)>,
    sequence: u64,
    stats: Stats,
}

/// The session is over
struct Stopped;

impl Stream {
    fn new(session: Arc<Session>, origin: Arc<Origin>, runtime: Handle) -> Result<Self, CaptureError> {
        let _guard = runtime.enter();
        Ok(Self {
            session,
            origin,
            capture: rd_platform::create_screen_capture()?,
            displays: Vec::new(),
            selected: None,
            displays_checked: Instant::now(),
            codec: CodecType::H264,
            quality: StreamQuality::default(),
            encoder: None,
            sharpener: Sharpener::default(),
            pace: Pace::default(),
            current: ScreenFrame::default(),
            previous: ScreenFrame::default(),
            tile: Vec::new(),
            refresh: true,
            unchanged: 0,
            cursor: None,
            sequence: 0,
            stats: Stats::default(),
            runtime: runtime.clone(),
        })
    }

    fn run(&mut self, commands: mpsc::Receiver<Command>) -> Result<(), CaptureError> {
        if self.update_displays().is_err() {
            return Ok(());
        }
        let mut last_frame = Instant::now();
        let mut next_frame = last_frame;
        let mut last_success = last_frame;
        loop {
            let command = match next_frame.checked_duration_since(Instant::now()) {
                Some(wait) => commands.recv_timeout(wait),
                None => commands.try_recv().map_err(|e| match e {
                    mpsc::TryRecvError::Empty => RecvTimeoutError::Timeout,
                    mpsc::TryRecvError::Disconnected => RecvTimeoutError::Disconnected,
                }),
            };
            match command {
                Err(RecvTimeoutError::Disconnected) => return Ok(()),
                Ok(command) => {
                    if self.apply(command).is_err() {
                        return Ok(());
                    }
                    self.unchanged = 0;
                    next_frame = next_frame.min(last_frame + FRAME_TIME);
                    continue;
                }
                Err(RecvTimeoutError::Timeout) => {}
            }

            let now = Instant::now();
            self.report(now);
            if self.is_behind(now) {
                next_frame = now + BACKLOG_WAIT;
                continue;
            }
            last_frame = now;
            next_frame = now + FRAME_TIME;

            if let Err(e) = self.capture_frame() {
                if last_success.elapsed() > CAPTURE_TIMEOUT {
                    return Err(e);
                }
                tracing::debug!("No picture: {}", e);
                next_frame = now + IDLE_TIME;
                continue;
            }
            last_success = now;
            if self.send_cursor().is_err() || self.send_changes().is_err() {
                return Ok(());
            }
            if self.unchanged > FRAMES_UNTIL_IDLE + REFINING_FRAMES && !self.is_sharpening() {
                next_frame = now + IDLE_TIME;
            }
        }
    }

    fn apply(&mut self, command: Command) -> Result<(), Stopped> {
        match command {
            Command::Codec(codec) => {
                info!("Viewer selected {:?}", codec);
                self.codec = codec;
                self.refresh = true;
                if codec != CodecType::H264 {
                    self.encoder = None;
                }
            }
            Command::Quality(quality) => {
                self.quality = quality;
                self.pace = Pace::default();
                // Let a still picture change its quality, too
                match self.codec {
                    CodecType::Jpeg => self.refresh = true,
                    CodecType::H264 => self.sharpener.sent_video(self.previous.width, self.previous.height),
                }
            }
            Command::Display(id) => {
                match self.runtime.block_on(self.capture.set_target_display(id)) {
                    Ok(()) => self.selected = Some(id),
                    Err(e) => warn!("Cannot show display {}: {}", id, e),
                }
                return self.update_displays();
            }
            Command::Wake => {}
        }
        Ok(())
    }

    /// Tell the viewer about the monitors if they changed
    fn update_displays(&mut self) -> Result<(), Stopped> {
        self.displays_checked = Instant::now();
        let displays = match self.runtime.block_on(self.capture.get_displays()) {
            Ok(displays) => displays,
            Err(e) => {
                warn!("Cannot list the displays: {}", e);
                return Ok(());
            }
        };
        let shown = displays
            .iter()
            .find(|d| Some(d.id) == self.selected)
            .or_else(|| displays.iter().find(|d| d.is_primary))
            .or(displays.first());
        let Some(shown) = shown else { return Ok(()) };
        self.origin.0.store(shown.x, Ordering::Relaxed);
        self.origin.1.store(shown.y, Ordering::Relaxed);
        if displays == self.displays && self.selected == Some(shown.id) {
            return Ok(());
        }
        self.selected = Some(shown.id);
        let message = ProtocolMessage::DisplayList { displays: displays.clone(), selected: shown.id };
        self.displays = displays;
        self.send(message)
    }

    fn send(&self, message: ProtocolMessage) -> Result<(), Stopped> {
        self.runtime.block_on(self.session.send(message)).map_err(|_| Stopped)
    }

    /// Whether the network still has to deliver earlier frames
    fn is_behind(&mut self, now: Instant) -> bool {
        // More would only add delay on slow networks. A frame is always sent whole.
        const MIN_QUEUE: u64 = 16 * 1024;
        const JPEG_QUEUE: u64 = 64 * 1024;
        /// Longer ones come from waiting in the queue, and must not make it even longer
        const MAX_ROUND_TRIP: Duration = Duration::from_millis(400);
        let queued = self.runtime.block_on(self.session.transport.queued(Channel::Video)) as u64;
        let limit = match &self.encoder {
            // What the target rate allows to be on its way, plus a little to wait
            Some(encoder) => {
                let time = self.session.link.rtt().min(MAX_ROUND_TRIP).as_millis() as u64 + 100;
                (u64::from(encoder.bitrate()) / 8 * time / 1000).max(MIN_QUEUE)
            }
            None => JPEG_QUEUE,
        };
        let behind = queued > limit;
        self.pace.observe(behind, now);
        behind
    }

    fn capture_frame(&mut self) -> Result<(), CaptureError> {
        if self.displays_checked.elapsed() > DISPLAY_CHECK {
            // A failure to send shows up with the next frame
            let _ = self.update_displays();
        }
        let start = Instant::now();
        self.runtime.block_on(self.capture.capture_into(&mut self.current))?;
        self.stats.captured(start.elapsed());
        if !self.current.is_valid() {
            return Err(CaptureError::CaptureFailed("empty picture".into()));
        }
        Ok(())
    }

    fn send_cursor(&mut self) -> Result<(), Stopped> {
        let Some(cursor) = self.capture.cursor() else { return Ok(()) };
        if let Some(shape) = cursor.shape {
            // Too large a shape would be refused; an invisible pointer would be worse than a plain one
            if shape.is_valid() {
                self.send(ProtocolMessage::CursorShape(shape))?;
            }
        }
        let position = (cursor.x, cursor.y);
        if self.cursor.replace(position) != Some(position) {
            self.send(ProtocolMessage::CursorPosition { x: position.0, y: position.1 })?;
            // Somebody is working at the screen
            self.unchanged = self.unchanged.min(FRAMES_UNTIL_IDLE + REFINING_FRAMES);
        }
        Ok(())
    }

    fn send_changes(&mut self) -> Result<(), Stopped> {
        let refresh = std::mem::take(&mut self.refresh);
        let changes = if refresh { Changes::Everything } else { find_changes(&self.previous, &self.current) };
        if matches!(changes, Changes::None) {
            self.unchanged = self.unchanged.saturating_add(1);
        } else {
            self.unchanged = 0;
        }

        let messages = match self.codec {
            CodecType::H264 => match self.encode_mixed(&changes, refresh) {
                Ok(messages) => messages,
                Err(e) => {
                    warn!("Switching to JPEG: {}", e);
                    self.codec = CodecType::Jpeg;
                    self.encoder = None;
                    self.encode_jpegs(Changes::Everything)
                }
            },
            CodecType::Jpeg => self.encode_jpegs(changes),
        };
        std::mem::swap(&mut self.current, &mut self.previous);
        if messages.is_empty() {
            return Ok(());
        }
        self.sequence += 1;
        messages.into_iter().try_for_each(|message| self.send(message))
    }

    fn is_sharpening(&self) -> bool {
        self.codec == CodecType::H264 && tile_quality(self.quality).is_some() && !self.sharpener.is_done()
    }

    /// Video, sharp tiles, or nothing
    fn encode_mixed(&mut self, changes: &Changes, refresh: bool) -> Result<Vec<ProtocolMessage>, rd_core::CodecError> {
        let Some(quality) = tile_quality(self.quality) else {
            if self.unchanged > REFINING_FRAMES {
                return Ok(Vec::new());
            }
            return Ok(self.encode_h264(refresh)?.into_iter().collect());
        };
        let bitrate = self.pace.bitrate(target_bitrate(self.quality, &self.current));
        let tiles = match self.sharpener.plan(changes, bitrate, Instant::now()) {
            Step::Nothing => return Ok(Vec::new()),
            Step::Video => {
                let message = self.encode_h264(refresh)?;
                self.sharpener.sent_video(self.current.width, self.current.height);
                return Ok(message.into_iter().collect());
            }
            Step::Tiles(tiles) => tiles,
        };
        let start = Instant::now();
        let mut bytes = 0;
        let mut messages = Vec::new();
        for tile in tiles {
            messages.push(self.encode_tile(tile, quality, &mut bytes)?);
        }
        self.sharpener.sent_changes(bytes);
        let limit = bitrate as usize / 8 / MAX_FPS as usize * SHARPENING_SPEED;
        while bytes < limit && messages.len() < TILES_PER_FRAME {
            let Some(tile) = self.sharpener.next_blurred() else { break };
            messages.push(self.encode_tile(tile, quality, &mut bytes)?);
        }
        if !messages.is_empty() {
            self.stats.encoded(start.elapsed(), bytes);
        }
        Ok(messages)
    }

    fn encode_tile(
        &mut self,
        tile: Rect,
        quality: u8,
        bytes: &mut usize,
    ) -> Result<ProtocolMessage, rd_core::CodecError> {
        let data = encode_jpeg_tile(&self.current, tile, quality, &mut self.tile)?;
        *bytes += data.len();
        let Rect { x, y, width, height } = tile;
        Ok(ProtocolMessage::ScreenTile { sequence: self.sequence, x, y, width, height, data })
    }

    fn encode_h264(&mut self, refresh: bool) -> Result<Option<ProtocolMessage>, rd_core::CodecError> {
        let bitrate = self.pace.bitrate(target_bitrate(self.quality, &self.current));
        let encoder = match &mut self.encoder {
            Some(encoder) => encoder,
            None => self.encoder.insert(H264Encoder::new(bitrate, MAX_FPS as f32)?),
        };
        encoder.set_bitrate(bitrate);
        if refresh {
            encoder.request_keyframe();
        }
        let start = Instant::now();
        let data = encoder.encode(&self.current)?;
        self.stats.encoded(start.elapsed(), data.len());
        // The encoder may decide to skip a frame
        Ok((!data.is_empty()).then(|| self.whole_frame(CodecType::H264, data)))
    }

    fn whole_frame(&self, codec: CodecType, data: Vec<u8>) -> ProtocolMessage {
        let (width, height) = (self.current.width, self.current.height);
        ProtocolMessage::ScreenFrame { sequence: self.sequence, width, height, codec, data }
    }

    fn encode_jpegs(&mut self, changes: Changes) -> Vec<ProtocolMessage> {
        let quality = match self.quality {
            StreamQuality::Speed => 50,
            StreamQuality::Balanced => 80,
            StreamQuality::Best => 92,
        };
        let start = Instant::now();
        let mut bytes = 0;
        let encoded: Result<Vec<_>, _> = match changes {
            Changes::None => return Vec::new(),
            Changes::Everything => encode_jpeg(&self.current, quality).map(|data| {
                bytes = data.len();
                vec![self.whole_frame(CodecType::Jpeg, data)]
            }),
            Changes::Tiles(tiles) => {
                tiles.into_iter().map(|tile| self.encode_tile(tile, quality, &mut bytes)).collect()
            }
        };
        match encoded {
            Ok(messages) => {
                self.stats.encoded(start.elapsed(), bytes);
                messages
            }
            Err(e) => {
                warn!("Cannot compress the picture: {}", e);
                self.refresh = true;
                Vec::new()
            }
        }
    }

    fn report(&mut self, now: Instant) {
        if now.duration_since(self.stats.since) >= REPORT_INTERVAL {
            let stats = std::mem::take(&mut self.stats);
            info!(
                "Video {}x{} {:?}: {}, target {}%, round trip {:?}",
                self.previous.width,
                self.previous.height,
                self.codec,
                stats,
                (self.pace.factor * 100.0) as u32,
                self.session.link.rtt()
            );
        }
    }
}

/// JPEG quality of the tiles that replace the video picture, if any
fn tile_quality(quality: StreamQuality) -> Option<u8> {
    match quality {
        StreamQuality::Speed => None,
        StreamQuality::Balanced => Some(90),
        StreamQuality::Best => Some(95),
    }
}

/// Bits per second that look good for this picture size
fn target_bitrate(quality: StreamQuality, frame: &ScreenFrame) -> u32 {
    let full_hd: f64 = match quality {
        StreamQuality::Speed => 2_500_000.0,
        StreamQuality::Balanced => 6_000_000.0,
        StreamQuality::Best => 14_000_000.0,
    };
    let size = f64::from(frame.width) * f64::from(frame.height) / (1920.0 * 1080.0);
    (full_hd * size.clamp(0.3, 3.0)) as u32
}

/// Finds the share of the target bitrate that the network can take.
struct Pace {
    factor: f64,
    behind: u32,
    total: u32,
    since: Option<Instant>,
}

impl Default for Pace {
    fn default() -> Self {
        Self { factor: 1.0, behind: 0, total: 0, since: None }
    }
}

impl Pace {
    const INTERVAL: Duration = Duration::from_secs(1);
    const MIN_FACTOR: f64 = 0.05;
    const MIN_BITRATE: u32 = 300_000;

    fn observe(&mut self, behind: bool, now: Instant) {
        self.total += 1;
        self.behind += u32::from(behind);
        let since = *self.since.get_or_insert(now);
        if now.duration_since(since) < Self::INTERVAL {
            return;
        }
        let share = f64::from(self.behind) / f64::from(self.total);
        if share > 0.2 {
            self.factor = (self.factor * 0.75).max(Self::MIN_FACTOR);
        } else if self.behind == 0 {
            self.factor = (self.factor * 1.08).min(1.0);
        }
        (self.behind, self.total, self.since) = (0, 0, Some(now));
    }

    fn bitrate(&self, target: u32) -> u32 {
        ((f64::from(target) * self.factor) as u32).max(Self::MIN_BITRATE)
    }
}

/// Numbers for the log
struct Stats {
    since: Instant,
    captures: u32,
    capture_time: Duration,
    frames: u32,
    encode_time: Duration,
    slowest: Duration,
    bytes: usize,
}

impl Default for Stats {
    fn default() -> Self {
        Self {
            since: Instant::now(),
            captures: 0,
            capture_time: Duration::ZERO,
            frames: 0,
            encode_time: Duration::ZERO,
            slowest: Duration::ZERO,
            bytes: 0,
        }
    }
}

impl Stats {
    fn captured(&mut self, time: Duration) {
        self.captures += 1;
        self.capture_time += time;
    }

    fn encoded(&mut self, time: Duration, bytes: usize) {
        self.frames += 1;
        self.encode_time += time;
        self.slowest = self.slowest.max(time);
        self.bytes += bytes;
    }
}

impl std::fmt::Display for Stats {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        let seconds = self.since.elapsed().as_secs_f64().max(0.001);
        write!(
            f,
            "{:.1} captures/s of {:.1?}, {:.1} frames/s of {:.1?} (max {:.1?}), {:.0} kbit/s",
            f64::from(self.captures) / seconds,
            self.capture_time / self.captures.max(1),
            f64::from(self.frames) / seconds,
            self.encode_time / self.frames.max(1),
            self.slowest,
            self.bytes as f64 * 8.0 / 1000.0 / seconds,
        )
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_bitrate_follows_the_network() {
        let mut pace = Pace::default();
        let mut now = Instant::now();
        let mut run = |pace: &mut Pace, seconds: u32, behind: bool| {
            for _ in 0..seconds * 30 {
                now += FRAME_TIME;
                pace.observe(behind, now);
            }
        };
        run(&mut pace, 5, false);
        assert_eq!(pace.bitrate(6_000_000), 6_000_000);
        run(&mut pace, 5, true);
        assert!(pace.bitrate(6_000_000) < 2_000_000);
        run(&mut pace, 60, true);
        assert_eq!(pace.bitrate(6_000_000), Pace::MIN_BITRATE);
        run(&mut pace, 60, false);
        assert_eq!(pace.bitrate(6_000_000), 6_000_000);
    }
}
