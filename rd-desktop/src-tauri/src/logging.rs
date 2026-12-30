//! Log file for support: `<app log folder>/rd-desktop.log`, plus one older file.
//!
//! Never log passwords, keys, clipboard contents or typed keys.

use std::fs::{File, OpenOptions};
use std::io::Write;
use std::path::{Path, PathBuf};
use std::sync::Mutex;

use tracing_subscriber::layer::SubscriberExt;
use tracing_subscriber::util::SubscriberInitExt;
use tracing_subscriber::{fmt, EnvFilter};

const MAX_SIZE: u64 = 5 * 1024 * 1024;

pub fn init(directory: &Path) {
    // The WebRTC crates report every lost packet and unreachable address
    let filter = EnvFilter::try_from_default_env().unwrap_or_else(|_| EnvFilter::new("info,webrtc=off,rtc=error"));
    let file = RotatingFile::open(directory.join("rd-desktop.log"), MAX_SIZE);
    let error = file.as_ref().err().map(ToString::to_string);
    let file = file.ok().map(|file| fmt::layer().with_ansi(false).with_writer(Mutex::new(file)));
    let console = cfg!(debug_assertions).then(|| fmt::layer().with_writer(std::io::stderr));
    if tracing_subscriber::registry().with(filter).with(file).with(console).try_init().is_err() {
        return;
    }
    if let Some(e) = error {
        tracing::warn!("No log file: {}", e);
    }

    let default_hook = std::panic::take_hook();
    std::panic::set_hook(Box::new(move |panic| {
        tracing::error!("{}\n{}", panic, std::backtrace::Backtrace::force_capture());
        default_hook(panic);
    }));
}

struct RotatingFile {
    path: PathBuf,
    file: File,
    size: u64,
    max_size: u64,
}

impl RotatingFile {
    fn open(path: PathBuf, max_size: u64) -> std::io::Result<Self> {
        if let Some(directory) = path.parent() {
            std::fs::create_dir_all(directory)?;
        }
        let file = OpenOptions::new().create(true).append(true).open(&path)?;
        let size = file.metadata()?.len();
        Ok(Self { path, file, size, max_size })
    }
}

impl Write for RotatingFile {
    fn write(&mut self, data: &[u8]) -> std::io::Result<usize> {
        if self.size > 0 && self.size + data.len() as u64 > self.max_size {
            std::fs::rename(&self.path, self.path.with_extension("old.log"))?;
            *self = Self::open(self.path.clone(), self.max_size)?;
        }
        let written = self.file.write(data)?;
        self.size += written as u64;
        Ok(written)
    }

    fn flush(&mut self) -> std::io::Result<()> {
        self.file.flush()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn keeps_at_most_two_files_of_limited_size() {
        let directory = std::env::temp_dir().join(format!("rd-log-test-{}", std::process::id()));
        let path = directory.join("test.log");
        for _ in 0..2 {
            // The second round continues the existing file
            let mut file = RotatingFile::open(path.clone(), 100).unwrap();
            for i in 0..17 {
                writeln!(file, "line number {i:3}").unwrap();
            }
        }
        let read = |name: &str| std::fs::read_to_string(directory.join(name)).unwrap();
        assert!(read("test.log").ends_with("line number  16\n"));
        assert!(read("test.log").len() <= 100 && read("test.old.log").len() <= 100);
        assert_eq!(std::fs::read_dir(&directory).unwrap().count(), 2);
        std::fs::remove_dir_all(&directory).unwrap();
    }
}
