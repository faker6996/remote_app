//! Host side of remote input: injects the viewer's events and never leaves a key or button stuck.

use std::sync::Arc;
use std::time::Duration;

use rd_core::domain::models::{InputEvent, KeyCode, MouseButton};
use rd_core::domain::ports::InputInjector;
use tokio::sync::Mutex;
use tracing::error;

type SharedInjector = Arc<Mutex<dyn InputInjector>>;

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
pub const HOLD_TIMEOUT: Duration = Duration::from_secs(3);

/// One session's input. Dropping it releases everything the viewer still holds down.
pub struct SessionInput {
    injector: SharedInjector,
    held: Vec<Held>,
}

impl SessionInput {
    /// More than anyone can press at once; further presses are ignored.
    const MAX_HELD: usize = 32;

    pub fn new(injector: SharedInjector) -> Self {
        Self { injector, held: Vec::new() }
    }

    pub async fn inject(&mut self, event: InputEvent) {
        if self.track(&event) {
            inject(&self.injector, event).await;
        }
    }

    pub fn is_holding(&self) -> bool {
        !self.held.is_empty()
    }

    pub async fn release_all(&mut self) {
        while let Some(item) = self.held.pop() {
            inject(&self.injector, item.release()).await;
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

impl Drop for SessionInput {
    fn drop(&mut self) {
        let held = std::mem::take(&mut self.held);
        if held.is_empty() {
            return;
        }
        let injector = self.injector.clone();
        if let Ok(runtime) = tokio::runtime::Handle::try_current() {
            runtime.spawn(async move {
                for item in held.into_iter().rev() {
                    inject(&injector, item.release()).await;
                }
            });
        }
    }
}

async fn inject(injector: &SharedInjector, event: InputEvent) {
    if let Err(e) = injector.lock().await.inject(event).await {
        error!("Failed to inject input event: {}", e);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use rd_core::domain::error::InjectionError;
    use std::sync::Mutex as StdMutex;

    struct Recorder(Arc<StdMutex<Vec<String>>>);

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

    fn session() -> (SessionInput, Arc<StdMutex<Vec<String>>>) {
        let log = Arc::new(StdMutex::new(Vec::new()));
        (SessionInput::new(Arc::new(Mutex::new(Recorder(log.clone())))), log)
    }

    fn key(code: u32, pressed: bool) -> InputEvent {
        InputEvent::KeyPress { key: KeyCode(code), pressed }
    }

    #[tokio::test]
    async fn held_input_is_released_when_the_session_task_is_aborted() {
        let (mut input, log) = session();
        let (ready_tx, ready_rx) = tokio::sync::oneshot::channel();
        let task = tokio::spawn(async move {
            input.inject(key(29, true)).await;
            input.inject(key(46, true)).await;
            input.inject(key(46, false)).await;
            input.inject(InputEvent::MouseButton { button: MouseButton::Left, pressed: true }).await;
            let _ = ready_tx.send(());
            std::future::pending::<()>().await;
        });
        ready_rx.await.unwrap();
        task.abort();
        let _ = task.await;
        for _ in 0..10 {
            tokio::task::yield_now().await;
        }
        assert_eq!(*log.lock().unwrap(), ["+29", "+46", "-46", "+Left", "-Left", "-29"]);
    }

    #[tokio::test]
    async fn ignores_releases_of_keys_the_viewer_did_not_press_and_too_many_presses() {
        let (mut input, log) = session();
        input.inject(key(30, false)).await;
        assert!(log.lock().unwrap().is_empty());
        for code in 0..100 {
            input.inject(key(code, true)).await;
        }
        assert_eq!(log.lock().unwrap().len(), SessionInput::MAX_HELD);
    }

    #[tokio::test]
    async fn release_all_lets_go_once_and_keepalives_are_not_injected() {
        let (mut input, log) = session();
        input.inject(key(29, true)).await;
        input.inject(InputEvent::MouseScroll { delta_x: 0, delta_y: 0 }).await;
        assert!(input.is_holding());
        input.release_all().await;
        assert!(!input.is_holding());
        input.inject(key(29, false)).await;
        assert_eq!(*log.lock().unwrap(), ["+29", "-29"]);
    }

    #[cfg(target_os = "linux")]
    #[tokio::test]
    async fn linux_hosts_repeat_held_keys_themselves() {
        let (mut input, log) = session();
        for _ in 0..3 {
            input.inject(key(30, true)).await;
        }
        assert_eq!(*log.lock().unwrap(), ["+30"]);
    }
}
