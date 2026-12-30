use super::{keymap, scroll};
use async_trait::async_trait;
use rd_core::domain::{error::InjectionError, models::*, ports::InputInjector};
use tracing::debug;

use windows::Win32::UI::Input::KeyboardAndMouse::{
    SendInput, INPUT, INPUT_0, INPUT_KEYBOARD, INPUT_MOUSE, KEYBDINPUT, KEYBD_EVENT_FLAGS, KEYEVENTF_EXTENDEDKEY,
    KEYEVENTF_KEYUP, KEYEVENTF_SCANCODE, MOUSEEVENTF_ABSOLUTE, MOUSEEVENTF_HWHEEL, MOUSEEVENTF_LEFTDOWN,
    MOUSEEVENTF_LEFTUP, MOUSEEVENTF_MIDDLEDOWN, MOUSEEVENTF_MIDDLEUP, MOUSEEVENTF_MOVE, MOUSEEVENTF_RIGHTDOWN,
    MOUSEEVENTF_RIGHTUP, MOUSEEVENTF_VIRTUALDESK, MOUSEEVENTF_WHEEL, MOUSEEVENTF_XDOWN, MOUSEEVENTF_XUP, MOUSEINPUT,
    VIRTUAL_KEY,
};
use windows::Win32::UI::WindowsAndMessaging::{
    GetSystemMetrics, SM_CXVIRTUALSCREEN, SM_CYVIRTUALSCREEN, SM_XVIRTUALSCREEN, SM_YVIRTUALSCREEN,
};

/// Windows input injection using Win32 SendInput API
pub struct WindowsInputInjector;

impl WindowsInputInjector {
    pub fn new() -> Result<Self, InjectionError> {
        debug!("Initializing Windows input injector");
        Ok(Self)
    }

    fn send_input_raw(&self, input: INPUT) -> Result<(), InjectionError> {
        let sent = unsafe { SendInput(&[input], std::mem::size_of::<INPUT>() as i32) };
        if sent != 1 {
            return Err(InjectionError::InjectionFailed("Windows SendInput returned 0 events sent".to_string()));
        }
        Ok(())
    }
}

/// `SendInput` counts 65536 steps across all monitors. Rounding up makes it land on the pixel.
fn absolute(position: i32, start: i32, size: i32) -> i32 {
    let size = i64::from(size.max(1));
    let offset = (i64::from(position) - i64::from(start)).clamp(0, size - 1);
    ((offset * 65536 + size - 1) / size) as i32
}

#[async_trait]
impl InputInjector for WindowsInputInjector {
    async fn inject(&mut self, event: InputEvent) -> Result<(), InjectionError> {
        match event {
            InputEvent::MouseMove { x, y } => {
                // Asked every time, because monitors come and go
                let [left, top, width, height] =
                    [SM_XVIRTUALSCREEN, SM_YVIRTUALSCREEN, SM_CXVIRTUALSCREEN, SM_CYVIRTUALSCREEN]
                        .map(|metric| unsafe { GetSystemMetrics(metric) });

                let input = INPUT {
                    r#type: INPUT_MOUSE,
                    Anonymous: INPUT_0 {
                        mi: MOUSEINPUT {
                            dx: absolute(x, left, width),
                            dy: absolute(y, top, height),
                            mouseData: 0,
                            dwFlags: MOUSEEVENTF_MOVE | MOUSEEVENTF_ABSOLUTE | MOUSEEVENTF_VIRTUALDESK,
                            time: 0,
                            dwExtraInfo: 0,
                        },
                    },
                };
                self.send_input_raw(input)
            }

            InputEvent::MouseButton { button, pressed } => {
                let flags = match (button, pressed) {
                    (MouseButton::Left, true) => MOUSEEVENTF_LEFTDOWN,
                    (MouseButton::Left, false) => MOUSEEVENTF_LEFTUP,
                    (MouseButton::Right, true) => MOUSEEVENTF_RIGHTDOWN,
                    (MouseButton::Right, false) => MOUSEEVENTF_RIGHTUP,
                    (MouseButton::Middle, true) => MOUSEEVENTF_MIDDLEDOWN,
                    (MouseButton::Middle, false) => MOUSEEVENTF_MIDDLEUP,
                    (MouseButton::X1 | MouseButton::X2, true) => MOUSEEVENTF_XDOWN,
                    (MouseButton::X1 | MouseButton::X2, false) => MOUSEEVENTF_XUP,
                };
                let x_button = match button {
                    MouseButton::X1 => 1,
                    MouseButton::X2 => 2,
                    _ => 0,
                };

                let input = INPUT {
                    r#type: INPUT_MOUSE,
                    Anonymous: INPUT_0 {
                        mi: MOUSEINPUT { dx: 0, dy: 0, mouseData: x_button, dwFlags: flags, time: 0, dwExtraInfo: 0 },
                    },
                };
                self.send_input_raw(input)
            }

            InputEvent::MouseScroll { delta_x, delta_y } => {
                // Windows counts up and right as positive, with 120 per notch
                for (flags, amount) in
                    [(MOUSEEVENTF_WHEEL, -scroll::clamp(delta_y)), (MOUSEEVENTF_HWHEEL, scroll::clamp(delta_x))]
                {
                    if amount == 0 {
                        continue;
                    }
                    self.send_input_raw(INPUT {
                        r#type: INPUT_MOUSE,
                        Anonymous: INPUT_0 {
                            mi: MOUSEINPUT {
                                dx: 0,
                                dy: 0,
                                mouseData: amount as u32,
                                dwFlags: flags,
                                time: 0,
                                dwExtraInfo: 0,
                            },
                        },
                    })?;
                }
                Ok(())
            }

            InputEvent::KeyPress { key, pressed } => {
                let Some(key) = keymap::to_windows(key.0) else {
                    return Ok(());
                };
                let mut flags = KEYBD_EVENT_FLAGS(0);
                if key.vk == 0 {
                    flags |= KEYEVENTF_SCANCODE;
                }
                if key.extended {
                    flags |= KEYEVENTF_EXTENDEDKEY;
                }
                if !pressed {
                    flags |= KEYEVENTF_KEYUP;
                }

                let input = INPUT {
                    r#type: INPUT_KEYBOARD,
                    Anonymous: INPUT_0 {
                        ki: KEYBDINPUT {
                            wVk: VIRTUAL_KEY(key.vk),
                            wScan: key.scan,
                            dwFlags: flags,
                            time: 0,
                            dwExtraInfo: 0,
                        },
                    },
                };
                self.send_input_raw(input)
            }
        }
    }
}
