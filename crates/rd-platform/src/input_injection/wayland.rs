use async_trait::async_trait;
use ashpd::desktop::remote_desktop::{DeviceType, KeyState, RemoteDesktop};
use ashpd::desktop::PersistMode;
use rd_core::domain::{
    error::InjectionError,
    models::{InputEvent, MouseButton},
    ports::InputInjector,
};
use super::scroll;
use tokio::sync::mpsc;
use tracing::{error, info, warn};

/// Wayland input injector using the XDG Desktop Portal RemoteDesktop interface
pub struct WaylandInputInjector {
    tx: mpsc::Sender<InputEvent>,
}

fn to_evdev_button(btn: MouseButton) -> i32 {
    match btn {
        MouseButton::Left => 0x110,   // BTN_LEFT (272)
        MouseButton::Right => 0x111,  // BTN_RIGHT (273)
        MouseButton::Middle => 0x112, // BTN_MIDDLE (274)
        MouseButton::X1 => 0x113,     // BTN_SIDE (275)
        MouseButton::X2 => 0x114,     // BTN_EXTRA (276)
    }
}

impl WaylandInputInjector {
    pub fn new() -> Result<Self, InjectionError> {
        info!("Initializing Wayland Input Injector (XDG Desktop Portal RemoteDesktop)");
        let (tx, mut rx) = mpsc::channel::<InputEvent>(128);

        tokio::spawn(async move {
            let proxy = match RemoteDesktop::new().await {
                Ok(p) => p,
                Err(e) => {
                    error!("Failed to create RemoteDesktop portal proxy: {}", e);
                    return;
                }
            };

            let session = match proxy.create_session().await {
                Ok(s) => s,
                Err(e) => {
                    error!("Failed to create RemoteDesktop portal session: {}", e);
                    return;
                }
            };

            if let Err(e) = proxy
                .select_devices(
                    &session,
                    DeviceType::Keyboard | DeviceType::Pointer,
                    None,
                    PersistMode::DoNot,
                )
                .await
            {
                error!("Failed to select devices on RemoteDesktop portal: {}", e);
                return;
            }

            match proxy.start(&session, None).await {
                Ok(res) => {
                    info!("RemoteDesktop portal session started: {:?}", res.response());
                }
                Err(e) => {
                    warn!("RemoteDesktop portal start prompt dismissed or failed: {}", e);
                    return;
                }
            }

            let mut last_x = 0.0;
            let mut last_y = 0.0;

            while let Some(event) = rx.recv().await {
                match event {
                    InputEvent::MouseMove { x, y } => {
                        let cur_x = x as f64;
                        let cur_y = y as f64;
                        let dx = cur_x - last_x;
                        let dy = cur_y - last_y;
                        last_x = cur_x;
                        last_y = cur_y;

                        // Try absolute pointer motion first, fall back to relative
                        if proxy.notify_pointer_motion_absolute(&session, 0, cur_x, cur_y).await.is_err() {
                            let _ = proxy.notify_pointer_motion(&session, dx, dy).await;
                        }
                    }
                    InputEvent::MouseButton { button, pressed } => {
                        let btn_code = to_evdev_button(button);
                        let state = if pressed {
                            KeyState::Pressed
                        } else {
                            KeyState::Released
                        };
                        let _ = proxy.notify_pointer_button(&session, btn_code, state).await;
                    }
                    InputEvent::MouseScroll { delta_x, delta_y } => {
                        // The portal counts in pixels; toolkits use about 15 per wheel notch
                        const PIXELS_PER_UNIT: f64 = 15.0 / 120.0;
                        let dx = scroll::clamp(delta_x) as f64 * PIXELS_PER_UNIT;
                        let dy = scroll::clamp(delta_y) as f64 * PIXELS_PER_UNIT;
                        let _ = proxy.notify_pointer_axis(&session, dx, dy, false).await;
                    }
                    InputEvent::KeyPress { key, pressed } => {
                        // The portal takes evdev codes, as sent by the viewer
                        let Ok(code) = i32::try_from(key.0) else { continue };
                        let state = if pressed {
                            KeyState::Pressed
                        } else {
                            KeyState::Released
                        };
                        let _ = proxy.notify_keyboard_keycode(&session, code, state).await;
                    }
                }
            }
        });

        Ok(Self { tx })
    }
}

#[async_trait]
impl InputInjector for WaylandInputInjector {
    async fn inject(&mut self, event: InputEvent) -> Result<(), InjectionError> {
        self.tx
            .send(event)
            .await
            .map_err(|e| InjectionError::InjectionFailed(e.to_string()))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[tokio::test]
    async fn test_wayland_input_injector_lifecycle() {
        let mut injector = WaylandInputInjector::new().expect("Failed to create WaylandInputInjector");
        let res = injector
            .inject(InputEvent::MouseMove { x: 100, y: 150 })
            .await;
        assert!(res.is_ok());

        let res_btn = injector
            .inject(InputEvent::MouseButton {
                button: MouseButton::Left,
                pressed: true,
            })
            .await;
        assert!(res_btn.is_ok());
    }
}
