use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct DisplayInfo {
    pub id: u32,
    pub name: String,
    pub width: u32,
    pub height: u32,
    pub x: i32,
    pub y: i32,
    pub is_primary: bool,
}

/// What the host lets the viewer do during one session. The host's backend enforces it.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct SessionPermissions {
    pub input: bool,
    pub clipboard: bool,
    pub files: bool,
    /// Streams the default input device, i.e. usually the microphone.
    pub audio: bool,
}

/// Uncompressed picture of a screen. Rows are packed: `data` holds `width * height * 4` bytes.
#[derive(Debug, Clone, Default)]
pub struct ScreenFrame {
    pub data: Vec<u8>,
    pub width: u32,
    pub height: u32,
    pub format: PixelFormat,
}

impl ScreenFrame {
    pub fn is_valid(&self) -> bool {
        self.width > 0 && self.height > 0 && self.data.len() == self.width as usize * self.height as usize * 4
    }

    /// Like `clone_from`, but keeps the buffer
    pub fn copy_from(&mut self, other: &Self) {
        self.data.clear();
        self.data.extend_from_slice(&other.data);
        (self.width, self.height, self.format) = (other.width, other.height, other.format);
    }
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub enum PixelFormat {
    #[default]
    Bgra,
    Rgba,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum CodecType {
    Jpeg,
    H264,
}

/// Trade-off between sharpness and bandwidth, chosen by the viewer
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum StreamQuality {
    Speed,
    #[default]
    Balanced,
    Best,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub enum InputEvent {
    MouseMove {
        x: i32,
        y: i32,
    },
    MouseButton {
        button: MouseButton,
        pressed: bool,
    },
    /// Positive is right/down; one notch of a mouse wheel is 120
    MouseScroll {
        delta_x: i32,
        delta_y: i32,
    },
    KeyPress {
        key: KeyCode,
        pressed: bool,
    },
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum MouseButton {
    Left,
    Right,
    Middle,
    X1,
    X2,
}

/// Physical key as a Linux evdev code (`KEY_*`). Hosts translate it to their own codes.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct KeyCode(pub u32);

/// What the mouse pointer looks like
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct CursorShape {
    pub width: u16,
    pub height: u16,
    /// The pixel that points at things
    pub hot_x: u16,
    pub hot_y: u16,
    /// Not premultiplied. Empty if the pointer is hidden.
    #[serde(with = "super::bytes")]
    pub rgba: Vec<u8>,
}

impl CursorShape {
    /// Browsers ignore larger ones
    pub const MAX_SIZE: u16 = 128;

    pub fn is_valid(&self) -> bool {
        self.rgba.is_empty()
            || (self.width <= Self::MAX_SIZE
                && self.height <= Self::MAX_SIZE
                && self.hot_x < self.width
                && self.hot_y < self.height
                && self.rgba.len() == usize::from(self.width) * usize::from(self.height) * 4)
    }
}

/// The mouse pointer, for systems that leave it out of the captured picture
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Cursor {
    /// In pixels of the captured monitor; may be outside
    pub x: i32,
    pub y: i32,
    /// Only if it changed since the last call
    pub shape: Option<CursorShape>,
}
