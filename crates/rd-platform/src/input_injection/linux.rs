use async_trait::async_trait;
use rd_core::domain::{
    models::*,
    ports::InputInjector,
    error::InjectionError,
};
use super::{keymap, scroll::Steps};
use tracing::debug;
use x11rb::connection::Connection;
use x11rb::protocol::xproto;
use x11rb::protocol::xtest::ConnectionExt as _;
use x11rb::rust_connection::RustConnection;

/// Linux input injection using XTest extension
pub struct LinuxInputInjector {
    conn: RustConnection,
    root: xproto::Window,
    scroll_x: Steps<120>,
    scroll_y: Steps<120>,
}

impl LinuxInputInjector {
    pub fn new() -> Result<Self, InjectionError> {
        debug!("Initializing Linux input injector (XTest)");
        
        let (conn, screen_num) = x11rb::connect(None)
            .map_err(|e| InjectionError::InitializationFailed(format!("Failed to connect to X11: {}", e)))?;
            
        let root = conn.setup().roots.get(screen_num)
            .ok_or_else(|| InjectionError::InitializationFailed("Screen index not found".to_string()))?
            .root;
            
        Ok(Self {
            conn,
            root,
            scroll_x: Steps::default(),
            scroll_y: Steps::default(),
        })
    }
}

impl Drop for LinuxInputInjector {
    fn drop(&mut self) {
        // The X server discards requests it has not read when the connection closes, which would
        // lose the last key releases. A round trip makes sure they are done.
        let _ = x11rb::wrapper::ConnectionExt::sync(&self.conn);
    }
}

#[async_trait]
impl InputInjector for LinuxInputInjector {
    async fn inject(&mut self, event: InputEvent) -> Result<(), InjectionError> {
        match event {
            InputEvent::MouseMove { x, y } => {
                // MOTION_NOTIFY_EVENT = 6
                self.conn.xtest_fake_input(
                    xproto::MOTION_NOTIFY_EVENT,
                    0,
                    0,
                    self.root,
                    x.clamp(0, i16::MAX as i32) as i16,
                    y.clamp(0, i16::MAX as i32) as i16,
                    0,
                ).map_err(|e| InjectionError::InjectionFailed(e.to_string()))?;
            }
            
            InputEvent::MouseButton { button, pressed } => {
                let type_ = if pressed {
                    xproto::BUTTON_PRESS_EVENT
                } else {
                    xproto::BUTTON_RELEASE_EVENT
                };
                
                let detail: u8 = match button {
                    MouseButton::Left => 1,
                    MouseButton::Middle => 2,
                    MouseButton::Right => 3,
                    MouseButton::X1 => 8,
                    MouseButton::X2 => 9,
                };
                
                self.conn.xtest_fake_input(
                    type_,
                    detail,
                    0,
                    self.root,
                    0,
                    0,
                    0,
                ).map_err(|e| InjectionError::InjectionFailed(e.to_string()))?;
            }
            
            InputEvent::MouseScroll { delta_x, delta_y } => {
                // X11 scrolls by clicking buttons: 4 up, 5 down, 6 left, 7 right
                for (steps, back, forward) in [(self.scroll_y.take(delta_y), 4, 5), (self.scroll_x.take(delta_x), 6, 7)] {
                    let button = if steps < 0 { back } else { forward };
                    for _ in 0..steps.abs() {
                        for type_ in [xproto::BUTTON_PRESS_EVENT, xproto::BUTTON_RELEASE_EVENT] {
                            self.conn.xtest_fake_input(type_, button, 0, self.root, 0, 0, 0)
                                .map_err(|e| InjectionError::InjectionFailed(e.to_string()))?;
                        }
                    }
                }
            }
            
            InputEvent::KeyPress { key, pressed } => {
                let Some(keycode) = keymap::to_x11(key.0) else {
                    debug!("Ignoring unknown key {}", key.0);
                    return Ok(());
                };
                let type_ = if pressed {
                    xproto::KEY_PRESS_EVENT
                } else {
                    xproto::KEY_RELEASE_EVENT
                };
                
                self.conn.xtest_fake_input(
                    type_,
                    keycode,
                    0,
                    self.root,
                    0,
                    0,
                    0,
                ).map_err(|e| InjectionError::InjectionFailed(e.to_string()))?;
            }
        }
        
        // Flush commands to X server
        self.conn.flush().map_err(|e| InjectionError::InjectionFailed(e.to_string()))?;
        Ok(())
    }
}
