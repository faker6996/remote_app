use std::ffi::c_void;
use std::mem::size_of;

use async_trait::async_trait;
use rd_core::{CaptureError, Cursor, CursorShape, DisplayInfo, PixelFormat, ScreenCapture, ScreenFrame};
use windows::core::BOOL;
use windows::Win32::Foundation::{LPARAM, RECT, TRUE};
use windows::Win32::Graphics::Gdi::{
    BitBlt, CreateCompatibleDC, CreateDIBSection, DeleteDC, DeleteObject, EnumDisplayMonitors, GdiFlush, GetDC,
    GetDIBits, GetMonitorInfoW, GetObjectW, ReleaseDC, SelectObject, BITMAP, BITMAPINFO, BITMAPINFOHEADER, BI_RGB,
    DIB_RGB_COLORS, HBITMAP, HDC, HGDIOBJ, HMONITOR, MONITORINFO, MONITORINFOEXW, SRCCOPY,
};
use windows::Win32::UI::WindowsAndMessaging::{
    GetCursorInfo, GetIconInfo, CURSORINFO, CURSOR_SHOWING, HCURSOR, HICON, ICONINFO, MONITORINFOF_PRIMARY,
};

/// Captures one monitor with GDI
pub struct WindowsScreenCapture {
    /// `None` until the viewer picks one; means the primary monitor
    selected: Option<u32>,
    canvas: Option<Canvas>,
    /// Left and top of the captured monitor
    origin: (i32, i32),
    /// The last pointer shape
    cursor: Option<HCURSOR>,
}

// SAFETY: the handles are not tied to a thread, and `&mut self` keeps their use apart
unsafe impl Send for WindowsScreenCapture {}
unsafe impl Sync for WindowsScreenCapture {}

impl WindowsScreenCapture {
    pub fn new() -> Result<Self, CaptureError> {
        Ok(Self { selected: None, canvas: None, origin: (0, 0), cursor: None })
    }

    fn target(&self) -> Result<DisplayInfo, CaptureError> {
        let displays = monitors();
        displays
            .iter()
            .find(|d| Some(d.id) == self.selected)
            .or_else(|| displays.iter().find(|d| d.is_primary))
            .or(displays.first())
            .cloned()
            .ok_or(CaptureError::DisplayNotFound(0))
    }
}

#[async_trait]
impl ScreenCapture for WindowsScreenCapture {
    async fn capture_into(&mut self, frame: &mut ScreenFrame) -> Result<(), CaptureError> {
        let target = self.target()?;
        self.origin = (target.x, target.y);
        let canvas = match self.canvas.take() {
            Some(canvas) if (canvas.width, canvas.height) == (target.width, target.height) => canvas,
            _ => Canvas::new(target.width, target.height)?,
        };
        // A canvas that fails is dropped, because the desktop may be another one now (UAC, lock screen)
        canvas.copy(target.x, target.y, &mut frame.data)?;
        self.canvas = Some(canvas);
        (frame.width, frame.height, frame.format) = (target.width, target.height, PixelFormat::Bgra);
        Ok(())
    }

    async fn get_displays(&self) -> Result<Vec<DisplayInfo>, CaptureError> {
        Ok(monitors())
    }

    async fn set_target_display(&mut self, display_id: u32) -> Result<(), CaptureError> {
        if !monitors().iter().any(|d| d.id == display_id) {
            return Err(CaptureError::DisplayNotFound(display_id));
        }
        self.selected = Some(display_id);
        Ok(())
    }

    fn cursor(&mut self) -> Option<Cursor> {
        let mut info = CURSORINFO { cbSize: size_of::<CURSORINFO>() as u32, ..Default::default() };
        // SAFETY: `info` is a valid structure with its size set
        unsafe { GetCursorInfo(&mut info) }.ok()?;
        let shown = if info.flags.0 & CURSOR_SHOWING.0 != 0 { info.hCursor } else { HCURSOR::default() };
        let is_new = self.cursor.replace(shown) != Some(shown);
        let shape = is_new.then(|| if shown.is_invalid() { None } else { cursor_shape(shown) }.unwrap_or_default());
        Some(Cursor { x: info.ptScreenPos.x - self.origin.0, y: info.ptScreenPos.y - self.origin.1, shape })
    }
}

fn monitors() -> Vec<DisplayInfo> {
    unsafe extern "system" fn add(monitor: HMONITOR, _: HDC, _: *mut RECT, list: LPARAM) -> BOOL {
        // SAFETY: `list` is the vector below, which outlives the enumeration
        let list = unsafe { &mut *(list.0 as *mut Vec<DisplayInfo>) };
        let mut info = MONITORINFOEXW::default();
        info.monitorInfo.cbSize = size_of::<MONITORINFOEXW>() as u32;
        // SAFETY: the size tells Windows that this is the longer structure
        if unsafe { GetMonitorInfoW(monitor, &mut info as *mut _ as *mut MONITORINFO) }.as_bool() {
            // Such as \\.\DISPLAY1
            let device = String::from_utf16_lossy(&info.szDevice);
            let digits: String = device.chars().filter(char::is_ascii_digit).collect();
            let id = digits.parse().unwrap_or(list.len() as u32 + 1);
            let area = info.monitorInfo.rcMonitor;
            list.push(DisplayInfo {
                id,
                name: format!("Display {id}"),
                width: (area.right - area.left).max(0) as u32,
                height: (area.bottom - area.top).max(0) as u32,
                x: area.left,
                y: area.top,
                is_primary: info.monitorInfo.dwFlags & MONITORINFOF_PRIMARY != 0,
            });
        }
        TRUE
    }

    let mut list = Vec::new();
    // SAFETY: `add` only runs during this call
    let _ = unsafe { EnumDisplayMonitors(None, None, Some(add), LPARAM(&mut list as *mut _ as isize)) };
    list
}

/// A bitmap in memory that Windows can draw into and that we can read
struct Canvas {
    screen: HDC,
    memory: HDC,
    bitmap: HBITMAP,
    previous: HGDIOBJ,
    pixels: *const u8,
    width: u32,
    height: u32,
}

impl Canvas {
    fn new(width: u32, height: u32) -> Result<Self, CaptureError> {
        let failed = |what: &str| CaptureError::InitializationFailed(format!("{what} failed"));
        if width == 0 || height == 0 {
            return Err(failed("Measuring the monitor"));
        }
        // SAFETY: every handle is checked, and `Drop` releases those that exist if a later step fails
        unsafe {
            let screen = GetDC(None);
            if screen.is_invalid() {
                return Err(failed("GetDC"));
            }
            let mut canvas = Self {
                screen,
                memory: CreateCompatibleDC(Some(screen)),
                bitmap: HBITMAP::default(),
                previous: HGDIOBJ::default(),
                pixels: std::ptr::null(),
                width,
                height,
            };
            if canvas.memory.is_invalid() {
                return Err(failed("CreateCompatibleDC"));
            }
            let mut pixels: *mut c_void = std::ptr::null_mut();
            let format = bitmap_format(width as i32, height as i32);
            canvas.bitmap = CreateDIBSection(Some(screen), &format, DIB_RGB_COLORS, &mut pixels, None, 0)
                .map_err(|e| failed(&format!("CreateDIBSection ({e})")))?;
            if pixels.is_null() {
                return Err(failed("CreateDIBSection"));
            }
            canvas.pixels = pixels as *const u8;
            canvas.previous = SelectObject(canvas.memory, canvas.bitmap.into());
            Ok(canvas)
        }
    }

    /// Read the part of the desktop at `x`, `y`
    fn copy(&self, x: i32, y: i32, data: &mut Vec<u8>) -> Result<(), CaptureError> {
        let (width, height) = (self.width as i32, self.height as i32);
        // SAFETY: the bitmap holds width x height pixels of 4 bytes, and GDI is done with it after the flush
        unsafe {
            BitBlt(self.memory, 0, 0, width, height, Some(self.screen), x, y, SRCCOPY)
                .map_err(|e| CaptureError::CaptureFailed(format!("BitBlt failed: {e}")))?;
            let _ = GdiFlush();
            let size = self.width as usize * self.height as usize * 4;
            data.clear();
            data.extend_from_slice(std::slice::from_raw_parts(self.pixels, size));
        }
        Ok(())
    }
}

impl Drop for Canvas {
    fn drop(&mut self) {
        // SAFETY: the handles belong to this value
        unsafe {
            if !self.previous.is_invalid() {
                SelectObject(self.memory, self.previous);
            }
            if !self.bitmap.is_invalid() {
                let _ = DeleteObject(self.bitmap.into());
            }
            if !self.memory.is_invalid() {
                let _ = DeleteDC(self.memory);
            }
            ReleaseDC(None, self.screen);
        }
    }
}

/// 32 bits per pixel, first row at the top
fn bitmap_format(width: i32, height: i32) -> BITMAPINFO {
    BITMAPINFO {
        bmiHeader: BITMAPINFOHEADER {
            biSize: size_of::<BITMAPINFOHEADER>() as u32,
            biWidth: width,
            biHeight: -height,
            biPlanes: 1,
            biBitCount: 32,
            biCompression: BI_RGB.0,
            ..Default::default()
        },
        ..Default::default()
    }
}

/// `None` if Windows does not tell or it is too large
fn cursor_shape(cursor: HCURSOR) -> Option<CursorShape> {
    let mut icon = ICONINFO::default();
    // SAFETY: `icon` receives two bitmaps, which are released below
    unsafe { GetIconInfo(HICON(cursor.0), &mut icon) }.ok()?;
    let shape = read_icon(&icon);
    // SAFETY: nothing uses the bitmaps any more
    unsafe {
        let _ = DeleteObject(icon.hbmMask.into());
        let _ = DeleteObject(icon.hbmColor.into());
    }
    shape.filter(CursorShape::is_valid)
}

fn read_icon(icon: &ICONINFO) -> Option<CursorShape> {
    let (width, mask_height, mask) = read_bitmap(icon.hbmMask)?;
    let masked = |pixel: &[u8]| pixel[0] != 0;
    let mut rgba = Vec::with_capacity(mask.len());
    let height = if icon.hbmColor.is_invalid() {
        // The upper half says where to keep the background, the lower half what to draw
        let (keep, draw) = mask.split_at(mask.len() / 2);
        for (keep, draw) in keep.chunks_exact(4).zip(draw.chunks_exact(4)) {
            rgba.extend(match (masked(keep), masked(draw)) {
                (false, white) => {
                    [if white { 255 } else { 0 }, if white { 255 } else { 0 }, if white { 255 } else { 0 }, 255]
                }
                (true, false) => [0; 4],
                // Inverts the background, which a picture cannot do
                (true, true) => [0, 0, 0, 255],
            });
        }
        mask_height / 2
    } else {
        let (color_width, height, color) = read_bitmap(icon.hbmColor)?;
        if (color_width, height) != (width, mask_height) {
            return None;
        }
        let has_alpha = color.chunks_exact(4).any(|pixel| pixel[3] != 0);
        for (pixel, mask) in color.chunks_exact(4).zip(mask.chunks_exact(4)) {
            let alpha = match has_alpha {
                true => pixel[3],
                false if masked(mask) => 0,
                false => 255,
            };
            rgba.extend([pixel[2], pixel[1], pixel[0], alpha]);
        }
        height
    };
    if rgba.chunks_exact(4).all(|pixel| pixel[3] == 0) {
        rgba.clear();
    }
    Some(CursorShape {
        width: width.try_into().ok()?,
        height: height.try_into().ok()?,
        hot_x: icon.xHotspot.try_into().ok()?,
        hot_y: icon.yHotspot.try_into().ok()?,
        rgba,
    })
}

/// Width, height and BGRA pixels
fn read_bitmap(bitmap: HBITMAP) -> Option<(u32, u32, Vec<u8>)> {
    let mut info = BITMAP::default();
    // SAFETY: the size matches the structure
    let size =
        unsafe { GetObjectW(bitmap.into(), size_of::<BITMAP>() as i32, Some(&mut info as *mut _ as *mut c_void)) };
    let (width, height) = (info.bmWidth, info.bmHeight);
    if size == 0 || !(1..=512).contains(&width) || !(1..=1024).contains(&height) {
        return None;
    }
    let mut pixels = vec![0; width as usize * height as usize * 4];
    let mut format = bitmap_format(width, height);
    // SAFETY: the buffer has room for `height` rows in this format
    let rows = unsafe {
        let screen = GetDC(None);
        let buffer = Some(pixels.as_mut_ptr() as *mut c_void);
        let rows = GetDIBits(screen, bitmap, 0, height as u32, buffer, &mut format, DIB_RGB_COLORS);
        ReleaseDC(None, screen);
        rows
    };
    (rows == height).then_some((width as u32, height as u32, pixels))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::input_injection::WindowsInputInjector;
    use rd_core::{InputEvent, InputInjector};

    #[test]
    fn system_pointers_have_a_shape() {
        use windows::Win32::UI::WindowsAndMessaging::{LoadCursorW, IDC_ARROW, IDC_HAND, IDC_IBEAM};
        for id in [IDC_ARROW, IDC_HAND, IDC_IBEAM] {
            // SAFETY: these pointers are part of Windows
            let shape = cursor_shape(unsafe { LoadCursorW(None, id) }.unwrap()).unwrap();
            let visible = shape.rgba.chunks_exact(4).filter(|pixel| pixel[3] > 0).count();
            assert!(shape.is_valid() && (10..2000).contains(&visible), "{visible} visible pixels");
        }
    }

    #[tokio::test]
    #[ignore = "moves the mouse"]
    async fn captures_the_screen_and_the_pointer() {
        let mut capture = WindowsScreenCapture::new().unwrap();
        let displays = capture.get_displays().await.unwrap();
        println!("{displays:?}");
        assert_eq!(displays.iter().filter(|d| d.is_primary).count(), 1);
        let mut frame = ScreenFrame::default();
        for display in &displays {
            capture.set_target_display(display.id).await.unwrap();
            capture.capture_into(&mut frame).await.unwrap();
            assert!(frame.is_valid());
            assert_eq!((frame.width, frame.height), (display.width, display.height));
        }
        assert!(capture.set_target_display(99).await.is_err());

        let mut injector = WindowsInputInjector::new().unwrap();
        for (x, y) in [(0, 0), (123, 45), (600, 399)] {
            injector.inject(InputEvent::MouseMove { x, y }).await.unwrap();
            std::thread::sleep(std::time::Duration::from_millis(50));
            let cursor = capture.cursor().unwrap();
            assert_eq!((cursor.x + capture.origin.0, cursor.y + capture.origin.1), (x, y));
        }
        let mut capture = WindowsScreenCapture::new().unwrap();
        let shape = capture.cursor().unwrap().shape.unwrap();
        println!("{}x{} hot {},{} {} bytes", shape.width, shape.height, shape.hot_x, shape.hot_y, shape.rgba.len());
        assert!(shape.is_valid());
        assert_eq!(capture.cursor().unwrap().shape, None, "unchanged");
    }
}
