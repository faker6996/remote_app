//! Host side of remote input: injects the viewer's events and never leaves a key or button stuck.

use std::time::Duration;

use rd_core::{InputEvent, InputInjector, KeyCode, MouseButton};
use tokio::sync::mpsc;
use tokio::time::Instant;
use tracing::{error, warn};

#[derive(Clone, Copy, PartialEq, Debug)]
enum Held {
    Key(KeyCode),
    Button(MouseButton),
}

impl Held {
    fn release(self) -> InputEvent {
        match self {
            Held::Key(key) => InputEvent::KeyPress { key, pressed: false },
            Held::Button(button) => InputEvent::MouseButton { button, pressed: false },
        }
    }
}

/// While something is held down, the viewer sends an event at least every second. After this long
/// without any, the connection is probably lost, long before it times out.
const HOLD_TIMEOUT: Duration = Duration::from_secs(3);

/// Inject events until the session drops the sender, then release everything still held down.
pub async fn run(injector: Box<dyn InputInjector>, mut events: mpsc::Receiver<InputEvent>) {
    let mut input = SessionInput { injector, held: Vec::new() };
    let mut last_event = Instant::now();
    loop {
        let event = if input.held.is_empty() {
            events.recv().await
        } else {
            match tokio::time::timeout_at(last_event + HOLD_TIMEOUT, events.recv()).await {
                Ok(event) => event,
                Err(_) => {
                    warn!("Viewer went silent while holding keys or buttons; releasing them");
                    input.release_all().await;
                    continue;
                }
            }
        };
        let Some(event) = event else { break };
        last_event = Instant::now();
        input.inject(event).await;
    }
    input.release_all().await;
}

struct SessionInput {
    injector: Box<dyn InputInjector>,
    held: Vec<Held>,
}

impl SessionInput {
    /// More than anyone can press at once; further presses are ignored.
    const MAX_HELD: usize = 32;

    async fn inject(&mut self, event: InputEvent) {
        if self.track(&event) {
            self.inject_now(event).await;
        }
    }

    async fn release_all(&mut self) {
        while let Some(item) = self.held.pop() {
            self.inject_now(item.release()).await;
        }
    }

    async fn inject_now(&mut self, event: InputEvent) {
        if let Err(e) = self.injector.inject(event).await {
            error!("Failed to inject input event: {}", e);
        }
    }

    /// Update the held keys and buttons. Returns whether the event should be injected.
    fn track(&mut self, event: &InputEvent) -> bool {
        let (item, pressed) = match *event {
            InputEvent::KeyPress { key, pressed } => (Held::Key(key), pressed),
            InputEvent::MouseButton { button, pressed } => (Held::Button(button), pressed),
            // Only says that the viewer is still there
            InputEvent::MouseScroll { delta_x: 0, delta_y: 0 } => return false,
            InputEvent::MouseMove { .. } | InputEvent::MouseScroll { .. } => return true,
        };
        let position = self.held.iter().position(|held| *held == item);
        match (pressed, position) {
            // Key repeat: Linux repeats held keys by itself, other systems do not for injected ones
            (true, Some(_)) => matches!(item, Held::Key(_)) && !cfg!(target_os = "linux"),
            (true, None) => {
                let has_room = self.held.len() < Self::MAX_HELD;
                if has_room {
                    self.held.push(item);
                }
                has_room
            }
            (false, Some(position)) => {
                self.held.remove(position);
                true
            }
            // Not pressed by the viewer, so possibly by the person at the host
            (false, None) => false,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use rd_core::InjectionError;
    use std::sync::{Arc, Mutex};

    struct Recorder(Arc<Mutex<Vec<String>>>);

    #[async_trait::async_trait]
    impl InputInjector for Recorder {
        async fn inject(&mut self, event: InputEvent) -> Result<(), InjectionError> {
            self.0.lock().unwrap().push(match event {
                InputEvent::KeyPress { key, pressed } => format!("{}{}", if pressed { '+' } else { '-' }, key.0),
                InputEvent::MouseButton { button, pressed } => {
                    format!("{}{:?}", if pressed { '+' } else { '-' }, button)
                }
                other => format!("{:?}", other),
            });
            Ok(())
        }
    }

    fn key(code: u32, pressed: bool) -> InputEvent {
        InputEvent::KeyPress { key: KeyCode(code), pressed }
    }

    const KEEP_ALIVE: InputEvent = InputEvent::MouseScroll { delta_x: 0, delta_y: 0 };

    /// What gets injected for these events, until the session ends
    async fn injected(events: impl IntoIterator<Item = InputEvent>) -> Vec<String> {
        let log = Arc::new(Mutex::new(Vec::new()));
        let (tx, rx) = mpsc::channel(200);
        for event in events {
            tx.try_send(event).unwrap();
        }
        drop(tx);
        run(Box::new(Recorder(log.clone())), rx).await;
        let log = log.lock().unwrap().clone();
        log
    }

    #[tokio::test]
    async fn held_input_is_released_when_the_session_ends() {
        let button = InputEvent::MouseButton { button: MouseButton::Left, pressed: true };
        let log = injected([key(29, true), key(46, true), key(46, false), KEEP_ALIVE, button]).await;
        assert_eq!(log, ["+29", "+46", "-46", "+Left", "-Left", "-29"]);
    }

    #[tokio::test]
    async fn ignores_releases_of_keys_the_viewer_did_not_press_and_too_many_presses() {
        assert!(injected([key(30, false)]).await.is_empty());
        let log = injected((0..100).map(|code| key(code, true))).await;
        assert_eq!(log.iter().filter(|e| e.starts_with('+')).count(), SessionInput::MAX_HELD);
    }

    #[tokio::test(start_paused = true)]
    async fn silence_releases_held_keys_but_keep_alives_do_not() {
        let log = Arc::new(Mutex::new(Vec::new()));
        let (tx, rx) = mpsc::channel(10);
        let task = tokio::spawn(run(Box::new(Recorder(log.clone())), rx));
        tx.send(key(29, true)).await.unwrap();
        for _ in 0..5 {
            tokio::time::sleep(Duration::from_secs(2)).await;
            tx.send(KEEP_ALIVE).await.unwrap();
        }
        assert_eq!(*log.lock().unwrap(), ["+29"]);
        tokio::time::sleep(Duration::from_secs(4)).await;
        assert_eq!(*log.lock().unwrap(), ["+29", "-29"]);
        // The late key-up is not injected a second time
        tx.send(key(29, false)).await.unwrap();
        drop(tx);
        task.await.unwrap();
        assert_eq!(*log.lock().unwrap(), ["+29", "-29"]);
    }

    #[cfg(target_os = "linux")]
    #[tokio::test]
    async fn linux_hosts_repeat_held_keys_themselves() {
        assert_eq!(injected((0..3).map(|_| key(30, true))).await, ["+30", "-30"]);
    }
}
