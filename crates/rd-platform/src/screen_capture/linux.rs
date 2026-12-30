use std::time::{Duration, Instant};

use async_trait::async_trait;
use memmap2::MmapMut;
use rd_core::{CaptureError, DisplayInfo, PixelFormat, ScreenCapture, ScreenFrame};
use tracing::{debug, info};
use x11rb::connection::Connection;
use x11rb::protocol::randr::ConnectionExt as _;
use x11rb::protocol::shm::ConnectionExt as _;
use x11rb::protocol::xproto::{ConnectionExt as _, ImageFormat, Window};
use x11rb::rust_connection::RustConnection;

/// How often to look for changed monitors and resolutions
const LAYOUT_INTERVAL: Duration = Duration::from_secs(1);

/// Captures one X11 monitor, through shared memory if the server is on this machine
pub struct LinuxScreenCapture {
    conn: RustConnection,
    root: Window,
    /// `None` until the viewer picks one; means the primary monitor
    selected: Option<u32>,
    monitor: Option<DisplayInfo>,
    layout_checked: Instant,
    shm: Shm,
}

enum Shm {
    Untested,
    Unavailable,
    Ready(Segment),
}

struct Segment {
    id: u32,
    memory: MmapMut,
}

impl LinuxScreenCapture {
    pub fn new() -> Result<Self, CaptureError> {
        let (conn, screen) = x11rb::connect(None)
            .map_err(|e| CaptureError::InitializationFailed(format!("Failed to connect to X11: {e}")))?;
        let root = conn.setup().roots[screen].root;
        Ok(Self {
            conn,
            root,
            selected: None,
            monitor: None,
            layout_checked: Instant::now(),
            shm: Shm::Untested,
        })
    }

    fn monitors(&self) -> Result<Vec<DisplayInfo>, Box<dyn std::error::Error>> {
        let reply = self.conn.randr_get_monitors(self.root, true)?.reply()?;
        let mut displays = Vec::new();
        for monitor in reply.monitors {
            let name = self.conn.get_atom_name(monitor.name)?.reply()?.name;
            displays.push(DisplayInfo {
                // The atom of the connector name stays the same while other monitors come and go
                id: monitor.name,
                name: String::from_utf8_lossy(&name).into_owned(),
                width: monitor.width.into(),
                height: monitor.height.into(),
                x: monitor.x.into(),
                y: monitor.y.into(),
                is_primary: monitor.primary,
            });
        }
        if !displays.iter().any(|d| d.is_primary) {
            if let Some(first) = displays.first_mut() {
                first.is_primary = true;
            }
        }
        Ok(displays)
    }

    /// The monitors, or the whole screen if the server does not know about monitors
    fn displays(&self) -> Result<Vec<DisplayInfo>, CaptureError> {
        match self.monitors() {
            Ok(displays) if !displays.is_empty() => return Ok(displays),
            Ok(_) => {}
            Err(e) => debug!("RandR is not usable: {}", e),
        }
        let geometry = self.conn.get_geometry(self.root).map_err(failed)?.reply().map_err(failed)?;
        Ok(vec![DisplayInfo {
            id: 0,
            name: "Screen".into(),
            width: geometry.width.into(),
            height: geometry.height.into(),
            x: 0,
            y: 0,
            is_primary: true,
        }])
    }

    fn target(&mut self) -> Result<DisplayInfo, CaptureError> {
        if let Some(monitor) = &self.monitor {
            if self.layout_checked.elapsed() < LAYOUT_INTERVAL {
                return Ok(monitor.clone());
            }
        }
        let displays = self.displays()?;
        let monitor = displays
            .iter()
            .find(|d| Some(d.id) == self.selected)
            .or_else(|| displays.iter().find(|d| d.is_primary))
            .ok_or(CaptureError::DisplayNotFound(0))?
            .clone();
        self.layout_checked = Instant::now();
        self.monitor = Some(monitor.clone());
        Ok(monitor)
    }

    fn capture_shm(&mut self, target: &DisplayInfo, data: &mut Vec<u8>) -> bool {
        let size = target.width as usize * target.height as usize * 4;
        if !matches!(&self.shm, Shm::Ready(segment) if segment.memory.len() >= size) {
            if matches!(self.shm, Shm::Unavailable) {
                return false;
            }
            self.release_segment();
            match self.create_segment(size) {
                Ok(segment) => self.shm = Shm::Ready(segment),
                Err(e) => {
                    info!("Capturing without shared memory: {}", e);
                    self.shm = Shm::Unavailable;
                    return false;
                }
            }
        }
        let Shm::Ready(segment) = &self.shm else { return false };
        let (x, y, width, height) = (target.x as i16, target.y as i16, target.width as u16, target.height as u16);
        let reply = self
            .conn
            .shm_get_image(self.root, x, y, width, height, !0, ImageFormat::Z_PIXMAP.into(), segment.id, 0)
            .ok()
            .and_then(|cookie| cookie.reply().ok());
        // Other depths have other layouts
        if reply.is_none_or(|r| r.size as usize != size) {
            return false;
        }
        data.clear();
        data.extend_from_slice(&segment.memory[..size]);
        true
    }

    fn create_segment(&self, size: usize) -> Result<Segment, Box<dyn std::error::Error>> {
        // Version 1.2 lets the server allocate, so there is no System V segment to leak
        let version = self.conn.shm_query_version()?.reply()?;
        if (version.major_version, version.minor_version) < (1, 2) {
            return Err("MIT-SHM is too old".into());
        }
        let id = self.conn.generate_id()?;
        let reply = self.conn.shm_create_segment(id, size as u32, false)?.reply()?;
        let file = std::fs::File::from(reply.shm_fd);
        // SAFETY: only the X server writes here, and only while we wait for its reply. The file is
        // unnamed and the server does not shrink it.
        let memory = unsafe { MmapMut::map_mut(&file)? };
        Ok(Segment { id, memory })
    }

    fn release_segment(&mut self) {
        if let Shm::Ready(segment) = std::mem::replace(&mut self.shm, Shm::Untested) {
            let _ = self.conn.shm_detach(segment.id);
        }
    }

    fn capture_plain(&self, target: &DisplayInfo) -> Result<Vec<u8>, CaptureError> {
        let (x, y, width, height) = (target.x as i16, target.y as i16, target.width as u16, target.height as u16);
        let image = self
            .conn
            .get_image(ImageFormat::Z_PIXMAP, self.root, x, y, width, height, !0)
            .map_err(failed)?
            .reply()
            .map_err(failed)?;
        Ok(image.data)
    }
}

#[async_trait]
impl ScreenCapture for LinuxScreenCapture {
    async fn capture_into(&mut self, frame: &mut ScreenFrame) -> Result<(), CaptureError> {
        let target = self.target()?;
        if !self.capture_shm(&target, &mut frame.data) {
            frame.data = self.capture_plain(&target).inspect_err(|_| self.monitor = None)?;
        }
        (frame.width, frame.height, frame.format) = (target.width, target.height, PixelFormat::Bgra);
        if !frame.is_valid() {
            return Err(CaptureError::CaptureFailed("the screen does not use 32 bits per pixel".into()));
        }
        Ok(())
    }

    async fn get_displays(&self) -> Result<Vec<DisplayInfo>, CaptureError> {
        self.displays()
    }

    async fn set_target_display(&mut self, display_id: u32) -> Result<(), CaptureError> {
        if !self.displays()?.iter().any(|d| d.id == display_id) {
            return Err(CaptureError::DisplayNotFound(display_id));
        }
        self.selected = Some(display_id);
        self.monitor = None;
        Ok(())
    }
}

fn failed(error: impl std::fmt::Display) -> CaptureError {
    CaptureError::CaptureFailed(error.to_string())
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Needs an X server, e.g. `xvfb-run cargo test -p rd-platform -- --ignored`
    #[tokio::test]
    #[ignore = "needs an X server"]
    async fn both_ways_of_capturing_agree() {
        let mut capture = LinuxScreenCapture::new().unwrap();
        let target = capture.target().unwrap();
        let mut shared = Vec::new();
        assert!(capture.capture_shm(&target, &mut shared));
        let plain = capture.capture_plain(&target).unwrap();
        assert_eq!(shared.len(), (target.width * target.height * 4) as usize);
        assert!(shared == plain);

        let mut frame = ScreenFrame::default();
        capture.capture_into(&mut frame).await.unwrap();
        assert!(frame.is_valid());
        assert!(capture.set_target_display(u32::MAX).await.is_err());
        capture.set_target_display(target.id).await.unwrap();
    }
}
