//! File transfer state for one session.
//!
//! Everything received from the peer (name, size, chunks) is untrusted. An incoming file is only
//! written after the local user accepts it, always lands directly inside the download directory,
//! and never replaces an existing file.

use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::time::Duration;

use tokio::fs::{File, OpenOptions};
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::sync::{mpsc, Mutex};
use tokio::time::timeout;

use rd_core::{Channel, ProtocolMessage};
use rd_transport::WebRTCTransport;

/// Largest file we agree to receive.
pub const MAX_FILE_SIZE: u64 = 64 * 1024 * 1024 * 1024;
/// Largest chunk we accept
const MAX_CHUNK_SIZE: usize = 64 * 1024;
/// Chunks we send. They fit into one packet.
const CHUNK_SIZE: usize = 32_000;
/// Data waiting in the network queue. More would delay input that goes the same way.
const MAX_QUEUED: usize = 128 * 1024;
/// Offers waiting for an answer plus files being received, per session.
const MAX_INCOMING: usize = 8;
const MAX_TRANSFER_ID_LEN: usize = 64;
/// Leaves room for " (n)" and ".part" under the usual 255-byte limit.
const MAX_NAME_BYTES: usize = 200;

/// What the peer told us about a file we are sending.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum OutgoingEvent {
    Accepted,
    Rejected,
    Saved,
}

#[derive(Debug, PartialEq, Eq)]
pub struct Progress {
    pub file_name: String,
    pub percent: u32,
}

#[derive(Debug, PartialEq, Eq)]
pub struct SavedFile {
    pub file_name: String,
    pub path: PathBuf,
    pub size: u64,
}

/// A transfer that was dropped, with the reason to show the user.
#[derive(Debug, PartialEq, Eq)]
pub struct Failure {
    pub file_name: String,
    pub reason: String,
}

/// Partially received file; deleted on drop unless it was completed.
struct PartFile {
    file: File,
    path: PathBuf,
    written: u64,
    /// Last reported progress
    percent: Option<u32>,
    finished: bool,
}

impl Drop for PartFile {
    fn drop(&mut self) {
        if !self.finished {
            let _ = std::fs::remove_file(&self.path);
        }
    }
}

struct Incoming {
    file_name: String,
    size: u64,
    /// `None` until the local user accepts.
    part: Option<PartFile>,
}

pub struct FileTransfers {
    dir: PathBuf,
    incoming: Mutex<HashMap<String, Incoming>>,
    outgoing: Mutex<HashMap<String, mpsc::UnboundedSender<OutgoingEvent>>>,
}

impl FileTransfers {
    pub fn new(dir: PathBuf) -> Self {
        Self {
            dir,
            incoming: Mutex::new(HashMap::new()),
            outgoing: Mutex::new(HashMap::new()),
        }
    }

    // --- Receiving ---------------------------------------------------------

    /// Register a file offered by the peer. Returns the cleaned name to show the user.
    pub async fn offer(&self, id: &str, name: &str, size: u64) -> Result<String, String> {
        if id.is_empty() || id.len() > MAX_TRANSFER_ID_LEN {
            return Err("invalid transfer id".into());
        }
        if size > MAX_FILE_SIZE {
            return Err("file is too large".into());
        }
        let file_name = sanitize_file_name(name).ok_or("invalid file name")?;

        let mut incoming = self.incoming.lock().await;
        if incoming.contains_key(id) {
            return Err("duplicate transfer id".into());
        }
        if incoming.len() >= MAX_INCOMING {
            return Err("too many pending transfers".into());
        }
        incoming.insert(
            id.to_string(),
            Incoming { file_name: file_name.clone(), size, part: None },
        );
        Ok(file_name)
    }

    /// Apply the local user's answer to an offer.
    pub async fn respond(&self, id: &str, accepted: bool) -> Result<(), String> {
        let mut incoming = self.incoming.lock().await;
        let entry = incoming.get_mut(id).ok_or("This file offer has expired")?;
        if entry.part.is_some() {
            return Err("This file was already accepted".into());
        }
        if !accepted {
            incoming.remove(id);
            return Ok(());
        }
        match create_unique(&self.dir, &format!("{}.part", entry.file_name)).await {
            Ok((file, path)) => {
                entry.part = Some(PartFile { file, path, written: 0, percent: None, finished: false });
                Ok(())
            }
            Err(e) => {
                incoming.remove(id);
                Err(format!("Cannot create file: {e}"))
            }
        }
    }

    /// Append a chunk. Returns the progress if there is any to show.
    pub async fn chunk(&self, id: &str, data: &[u8]) -> Result<Option<Progress>, Failure> {
        let mut incoming = self.incoming.lock().await;
        // Unknown transfers were dropped before
        let Some(entry) = incoming.get_mut(id) else {
            return Ok(None);
        };
        match write_chunk(entry, data).await {
            Ok(percent) => Ok(percent.map(|percent| Progress { file_name: entry.file_name.clone(), percent })),
            Err(reason) => {
                let file_name = entry.file_name.clone();
                incoming.remove(id);
                Err(Failure { file_name, reason })
            }
        }
    }

    /// Finish a transfer and move the file to its final name.
    pub async fn complete(&self, id: &str) -> Result<Option<SavedFile>, Failure> {
        let Some(entry) = self.incoming.lock().await.remove(id) else {
            return Ok(None);
        };
        let file_name = entry.file_name.clone();
        finish(&self.dir, entry)
            .await
            .map(Some)
            .map_err(|reason| Failure { file_name, reason })
    }

    // --- Sending -----------------------------------------------------------

    /// Start listening for the peer's answers about a file we send.
    pub async fn track_outgoing(&self, id: &str) -> mpsc::UnboundedReceiver<OutgoingEvent> {
        let (tx, rx) = mpsc::unbounded_channel();
        self.outgoing.lock().await.insert(id.to_string(), tx);
        rx
    }

    /// Returns false if we are not sending a file with this id.
    pub async fn notify_outgoing(&self, id: &str, event: OutgoingEvent) -> bool {
        match self.outgoing.lock().await.get(id) {
            Some(tx) => {
                let _ = tx.send(event);
                true
            }
            None => false,
        }
    }

    pub async fn untrack_outgoing(&self, id: &str) {
        self.outgoing.lock().await.remove(id);
    }

    /// Session is over: delete partial files and wake up senders.
    pub async fn cancel_all(&self) {
        self.incoming.lock().await.clear();
        self.outgoing.lock().await.clear();
    }
}

/// Returns the new percentage if it changed.
async fn write_chunk(entry: &mut Incoming, data: &[u8]) -> Result<Option<u32>, String> {
    let part = entry.part.as_mut().ok_or("data sent before the file was accepted")?;
    if data.is_empty() || data.len() > MAX_CHUNK_SIZE {
        return Err("invalid chunk size".into());
    }
    if part.written + data.len() as u64 > entry.size {
        return Err("more data than announced".into());
    }
    part.file.write_all(data).await.map_err(|e| format!("write failed: {e}"))?;
    part.written += data.len() as u64;
    let percent = Some((part.written * 100 / entry.size) as u32);
    Ok((std::mem::replace(&mut part.percent, percent) != percent).then_some(percent).flatten())
}

/// Send a file from disk. Returns once the other device has saved it.
pub async fn send(
    transport: &WebRTCTransport,
    files: &FileTransfers,
    path: &Path,
    mut on_progress: impl FnMut(&str, u32),
) -> Result<(), String> {
    let id = format!("{:016x}", rand::random::<u64>());
    let mut events = files.track_outgoing(&id).await;
    let result = send_contents(transport, &id, path, &mut events, |percent| on_progress(&id, percent)).await;
    files.untrack_outgoing(&id).await;
    result
}

async fn send_contents(
    transport: &WebRTCTransport,
    id: &str,
    path: &Path,
    events: &mut mpsc::UnboundedReceiver<OutgoingEvent>,
    mut on_progress: impl FnMut(u32),
) -> Result<(), String> {
    const ANSWER_TIMEOUT: Duration = Duration::from_secs(60);
    const DISCONNECTED: &str = "The connection was closed";
    let transfer_id = || id.to_string();
    let send = |message| async move { transport.send_msg(&message).await.map_err(|_| DISCONNECTED.to_string()) };
    let cannot_read = |e: std::io::Error| format!("Cannot read the file: {e}");

    let mut file = File::open(path).await.map_err(cannot_read)?;
    let metadata = file.metadata().await.map_err(cannot_read)?;
    if !metadata.is_file() {
        return Err("This is not a file".into());
    }
    let size = metadata.len();
    if size > MAX_FILE_SIZE {
        return Err("The file is too large".into());
    }
    let file_name = path.file_name().map_or_else(String::new, |n| n.to_string_lossy().into_owned());
    send(ProtocolMessage::FileTransferRequest { transfer_id: transfer_id(), file_name, file_size: size }).await?;

    match timeout(ANSWER_TIMEOUT, events.recv()).await {
        Ok(Some(OutgoingEvent::Accepted)) => {}
        Ok(Some(_)) => return Err("The other device declined the file".into()),
        Ok(None) => return Err(DISCONNECTED.into()),
        Err(_) => {
            // Ending an unanswered offer withdraws it, which closes the prompt on the other side.
            let _ = send(ProtocolMessage::FileTransferComplete { transfer_id: transfer_id() }).await;
            return Err("The other device did not answer".into());
        }
    }

    let mut sent = 0;
    let mut shown = None;
    while sent < size {
        while transport.queued(Channel::Files).await > MAX_QUEUED {
            tokio::time::sleep(Duration::from_millis(2)).await;
        }
        // Nothing is expected while sending, so any event or a closed channel means "stop".
        match events.try_recv() {
            Err(mpsc::error::TryRecvError::Empty) => {}
            Ok(_) => return Err("The other device stopped the transfer".into()),
            Err(_) => return Err(DISCONNECTED.into()),
        }
        let mut data = vec![0; CHUNK_SIZE.min((size - sent) as usize)];
        if let Err(e) = file.read_exact(&mut data).await {
            // Too little data makes the receiver drop the file
            let _ = send(ProtocolMessage::FileTransferComplete { transfer_id: transfer_id() }).await;
            return Err(cannot_read(e));
        }
        sent += data.len() as u64;
        send(ProtocolMessage::FileChunk { transfer_id: transfer_id(), data }).await?;
        let percent = (sent * 100 / size) as u32;
        if shown.replace(percent) != Some(percent) {
            on_progress(percent);
        }
    }
    send(ProtocolMessage::FileTransferComplete { transfer_id: transfer_id() }).await?;

    // Little is queued at this point, but the other disk may be slow
    match timeout(Duration::from_secs(120), events.recv()).await {
        Ok(Some(OutgoingEvent::Saved)) => Ok(()),
        Ok(Some(_)) => Err("The other device could not save the file".into()),
        Ok(None) => Err(DISCONNECTED.into()),
        Err(_) => Err("The other device did not confirm the file".into()),
    }
}

async fn finish(dir: &Path, mut entry: Incoming) -> Result<SavedFile, String> {
    let mut part = entry.part.take().ok_or("cancelled by the sender")?;
    if part.written != entry.size {
        return Err("file is incomplete".into());
    }
    part.file.flush().await.map_err(|e| format!("write failed: {e}"))?;

    // Reserve a free name first, then replace our own empty placeholder with the data.
    let (placeholder, path) = create_unique(dir, &entry.file_name)
        .await
        .map_err(|e| format!("cannot create file: {e}"))?;
    drop(placeholder);
    if let Err(e) = tokio::fs::rename(&part.path, &path).await {
        let _ = tokio::fs::remove_file(&path).await;
        return Err(format!("cannot save file: {e}"));
    }
    part.finished = true;

    let file_name = path
        .file_name()
        .map_or(entry.file_name, |n| n.to_string_lossy().into_owned());
    Ok(SavedFile { file_name, path, size: entry.size })
}

/// Create a new file in `dir`, appending " (n)" while the name is taken. Never opens an existing
/// file or follows an existing symlink.
async fn create_unique(dir: &Path, name: &str) -> std::io::Result<(File, PathBuf)> {
    let (stem, ext) = split_extension(name);
    for n in 0..1000 {
        let candidate = if n == 0 { name.to_string() } else { format!("{stem} ({n}){ext}") };
        let path = dir.join(candidate);
        match OpenOptions::new().write(true).create_new(true).open(&path).await {
            Ok(file) => return Ok((file, path)),
            Err(e) if e.kind() == std::io::ErrorKind::AlreadyExists => continue,
            Err(e) => return Err(e),
        }
    }
    Err(std::io::Error::new(std::io::ErrorKind::AlreadyExists, "no free file name"))
}

/// Split "a.txt" into ("a", ".txt"); dotfiles have no extension.
fn split_extension(name: &str) -> (&str, &str) {
    match name.rfind('.') {
        Some(i) if i > 0 => name.split_at(i),
        _ => (name, ""),
    }
}

/// Reduce a peer-supplied name to a plain file name that is valid on every platform.
fn sanitize_file_name(name: &str) -> Option<String> {
    let last = name.rsplit(['/', '\\']).next()?;
    let cleaned: String = last
        .chars()
        .filter(|c| !c.is_control() && !is_bidi_control(*c))
        .map(|c| if matches!(c, ':' | '*' | '?' | '"' | '<' | '>' | '|') { '_' } else { c })
        .collect();
    // Windows silently drops trailing dots and spaces; this also rejects "." and "..".
    let cleaned = cleaned.trim_start().trim_end_matches(['.', ' ']);
    if cleaned.is_empty() {
        return None;
    }

    let base = cleaned.split('.').next().unwrap_or("").trim_end();
    let named = if is_windows_device(base) { format!("_{cleaned}") } else { cleaned.to_string() };
    Some(truncate_name(&named))
}

/// Characters that can disguise an extension, e.g. showing "exe.pdf" for "fdp.exe".
fn is_bidi_control(c: char) -> bool {
    matches!(c, '\u{200E}' | '\u{200F}' | '\u{202A}'..='\u{202E}' | '\u{2066}'..='\u{2069}')
}

fn is_windows_device(base: &str) -> bool {
    let upper = base.to_uppercase();
    if matches!(upper.as_str(), "CON" | "PRN" | "AUX" | "NUL") {
        return true;
    }
    ["COM", "LPT"].iter().any(|p| {
        upper.strip_prefix(p).is_some_and(|rest| {
            rest.chars().count() == 1 && rest.chars().all(|c| matches!(c, '0'..='9' | '¹' | '²' | '³'))
        })
    })
}

fn truncate_name(name: &str) -> String {
    if name.len() <= MAX_NAME_BYTES {
        return name.to_string();
    }
    let (stem, ext) = split_extension(name);
    let ext = if ext.len() <= 32 { ext } else { "" };
    let mut end = (MAX_NAME_BYTES - ext.len()).min(stem.len());
    while !stem.is_char_boundary(end) {
        end -= 1;
    }
    format!("{}{}", &stem[..end], ext)
}

#[cfg(test)]
mod tests {
    use super::*;

    struct TempDir(PathBuf);
    impl TempDir {
        fn new() -> Self {
            use std::sync::atomic::{AtomicU32, Ordering};
            static NEXT: AtomicU32 = AtomicU32::new(0);
            let dir = std::env::temp_dir().join(format!(
                "rd-files-test-{}-{}",
                std::process::id(),
                NEXT.fetch_add(1, Ordering::Relaxed)
            ));
            std::fs::create_dir(&dir).unwrap();
            Self(dir)
        }
        fn names(&self) -> Vec<String> {
            let mut v: Vec<_> = std::fs::read_dir(&self.0)
                .unwrap()
                .map(|e| e.unwrap().file_name().into_string().unwrap())
                .collect();
            v.sort();
            v
        }
    }
    impl Drop for TempDir {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.0);
        }
    }

    #[test]
    fn names_cannot_leave_the_directory() {
        for (input, expected) in [
            ("report.pdf", Some("report.pdf")),
            ("Báo cáo tháng 12.docx", Some("Báo cáo tháng 12.docx")),
            ("../../.bashrc", Some(".bashrc")),
            ("/etc/passwd", Some("passwd")),
            ("C:\\Windows\\evil.dll", Some("evil.dll")),
            ("..\\..\\a.txt", Some("a.txt")),
            ("a.txt:stream", Some("a.txt_stream")),
            ("C:evil.txt", Some("C_evil.txt")),
            ("nul.txt", Some("_nul.txt")),
            ("NUL .txt", Some("_NUL .txt")),
            ("com1", Some("_com1")),
            ("common.txt", Some("common.txt")),
            ("a\u{202E}fdp.exe", Some("afdp.exe")),
            ("a.txt. . ", Some("a.txt")),
            ("..", None),
            ("dir/", None),
            ("dir/..", None),
            (" . ", None),
            ("\0\n", None),
            ("", None),
        ] {
            assert_eq!(sanitize_file_name(input).as_deref(), expected, "input {input:?}");
        }
    }

    #[test]
    fn long_names_keep_their_extension() {
        let name = sanitize_file_name(&format!("{}.pdf", "ế".repeat(300))).unwrap();
        assert!(name.len() <= MAX_NAME_BYTES);
        assert!(name.ends_with(".pdf"));
    }

    #[tokio::test]
    async fn saves_without_overwriting() {
        let dir = TempDir::new();
        std::fs::write(dir.0.join("a.txt"), "original").unwrap();
        let t = FileTransfers::new(dir.0.clone());

        assert_eq!(t.offer("1", "../a.txt", 5).await.unwrap(), "a.txt");
        t.respond("1", true).await.unwrap();
        assert_eq!(t.chunk("1", b"hel").await.unwrap().unwrap().percent, 60);
        assert_eq!(t.chunk("1", b"lo").await.unwrap().unwrap().percent, 100);
        let saved = t.complete("1").await.unwrap().unwrap();

        assert_eq!(saved.path, dir.0.join("a (1).txt"));
        assert_eq!(std::fs::read(&saved.path).unwrap(), b"hello");
        assert_eq!(std::fs::read(dir.0.join("a.txt")).unwrap(), b"original");
        assert_eq!(dir.names(), ["a (1).txt", "a.txt"]);
    }

    #[tokio::test]
    async fn empty_file_is_saved() {
        let dir = TempDir::new();
        let t = FileTransfers::new(dir.0.clone());
        t.offer("1", "empty", 0).await.unwrap();
        t.respond("1", true).await.unwrap();
        assert_eq!(t.complete("1").await.unwrap().unwrap().size, 0);
        assert_eq!(dir.names(), ["empty"]);
    }

    #[tokio::test]
    async fn nothing_is_written_without_consent() {
        let dir = TempDir::new();
        let t = FileTransfers::new(dir.0.clone());

        t.offer("early", "a", 1).await.unwrap();
        assert!(t.chunk("early", b"x").await.is_err());

        t.offer("declined", "b", 1).await.unwrap();
        t.respond("declined", false).await.unwrap();
        assert_eq!(t.chunk("declined", b"x").await, Ok(None));

        t.offer("cancelled", "c", 0).await.unwrap();
        assert!(t.complete("cancelled").await.is_err());
        assert!(t.respond("cancelled", true).await.is_err());

        assert!(dir.names().is_empty());
    }

    #[tokio::test]
    async fn bad_streams_are_dropped_and_cleaned_up() {
        let dir = TempDir::new();
        let t = FileTransfers::new(dir.0.clone());
        let big = vec![0u8; MAX_CHUNK_SIZE + 1];
        for (id, data) in [("overflow", &b"too long"[..]), ("empty", b""), ("big", &big)] {
            let size = if id == "big" { 1 << 20 } else { 4 };
            t.offer(id, id, size).await.unwrap();
            t.respond(id, true).await.unwrap();
            assert!(t.chunk(id, data).await.is_err(), "{id}");
        }
        t.offer("short", "short", 4).await.unwrap();
        t.respond("short", true).await.unwrap();
        t.chunk("short", b"ab").await.unwrap();
        assert!(t.complete("short").await.is_err());
        assert!(dir.names().is_empty());
    }

    #[tokio::test]
    async fn offers_are_limited() {
        let dir = TempDir::new();
        let t = FileTransfers::new(dir.0.clone());
        assert!(t.offer("huge", "a", MAX_FILE_SIZE + 1).await.is_err());
        assert!(t.offer(&"x".repeat(65), "a", 1).await.is_err());
        for i in 0..MAX_INCOMING {
            t.offer(&i.to_string(), "a", 1).await.unwrap();
        }
        assert!(t.offer("one more", "a", 1).await.is_err());
    }

    #[tokio::test]
    async fn cancel_removes_partial_files_and_wakes_senders() {
        let dir = TempDir::new();
        let t = FileTransfers::new(dir.0.clone());
        t.offer("in", "a", 4).await.unwrap();
        t.respond("in", true).await.unwrap();
        t.chunk("in", b"ab").await.unwrap();
        assert_eq!(dir.names(), ["a.part"]);
        let mut rx = t.track_outgoing("out").await;
        assert!(t.notify_outgoing("out", OutgoingEvent::Accepted).await);
        assert!(!t.notify_outgoing("other", OutgoingEvent::Accepted).await);

        t.cancel_all().await;
        assert_eq!(rx.recv().await, Some(OutgoingEvent::Accepted));
        assert_eq!(rx.recv().await, None);
        assert!(dir.names().is_empty());
    }
}
