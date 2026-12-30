use std::sync::mpsc::{self, RecvTimeoutError};
use std::time::Duration;

use tracing::{debug, warn};

const POLL_INTERVAL: Duration = Duration::from_millis(400);
/// Longer texts are not synchronised
pub const MAX_TEXT_BYTES: usize = 1024 * 1024;

type Callback = Box<dyn Fn(String) + Send>;

enum Command {
    SetText(String),
    /// Report text copied on this device from now on
    Watch(Option<Callback>),
}

/// The system clipboard, handled by a thread of its own.
///
/// It lives as long as the app: on X11 a copied text only exists while the program that copied it
/// still runs and answers for it.
#[derive(Clone)]
pub struct ClipboardService(mpsc::Sender<Command>);

impl ClipboardService {
    pub fn start() -> Self {
        let (tx, rx) = mpsc::channel();
        let spawned = std::thread::Builder::new().name("clipboard".into()).spawn(move || run(rx));
        if let Err(e) = spawned {
            warn!("Clipboard sharing is unavailable: {}", e);
        }
        Self(tx)
    }

    /// Put text from the other device on the clipboard. It is not reported back.
    pub fn set_text(&self, text: String) {
        if text.len() <= MAX_TEXT_BYTES {
            let _ = self.0.send(Command::SetText(text));
        }
    }

    /// Call `on_text` whenever the user copies something. What is on the clipboard already is not
    /// reported: it may be private and was not copied for this session.
    pub fn watch(&self, on_text: impl Fn(String) + Send + 'static) {
        let _ = self.0.send(Command::Watch(Some(Box::new(on_text))));
    }

    pub fn unwatch(&self) {
        let _ = self.0.send(Command::Watch(None));
    }
}

fn run(commands: mpsc::Receiver<Command>) {
    let mut clipboard = None;
    let mut known = String::new();
    let mut watcher: Option<Callback> = None;
    loop {
        let command = if watcher.is_some() {
            commands.recv_timeout(POLL_INTERVAL)
        } else {
            commands.recv().map_err(|_| RecvTimeoutError::Disconnected)
        };
        if clipboard.is_none() {
            clipboard = arboard::Clipboard::new().inspect_err(|e| debug!("No clipboard: {}", e)).ok();
        }
        let Some(board) = &mut clipboard else {
            if matches!(command, Err(RecvTimeoutError::Disconnected)) {
                return;
            }
            continue;
        };
        match command {
            Ok(Command::SetText(text)) => {
                if let Err(e) = board.set_text(&text) {
                    warn!("Cannot write to the clipboard: {}", e);
                }
                known = text;
            }
            Ok(Command::Watch(callback)) => {
                known = board.get_text().unwrap_or_default();
                watcher = callback;
            }
            Err(RecvTimeoutError::Timeout) => {
                let Ok(text) = board.get_text() else { continue };
                if text != known {
                    known = text.clone();
                    if let (Some(report), false) = (&watcher, text.is_empty() || text.len() > MAX_TEXT_BYTES) {
                        report(text);
                    }
                }
            }
            Err(RecvTimeoutError::Disconnected) => return,
        }
    }
}
