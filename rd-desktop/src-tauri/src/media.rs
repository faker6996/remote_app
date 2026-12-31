//! Video and audio on their way from the network to the UI.
//!
//! The UI takes everything that is waiting, plays it, then asks again. If it falls behind, outdated
//! pictures are dropped here, so memory stays bounded.
//!
//! A batch is a sequence of records, all numbers little-endian: kind (u8), full (u8), zero (u16),
//! five values (u32), length of the data (u32), data, padding to a multiple of 4. The values are:
//! frame number, x, y, width, height for pictures; sample rate and channels for audio.

use std::collections::VecDeque;
use std::sync::Mutex;
use std::time::Duration;

use rd_core::CodecType;
use tokio::sync::Notify;

use crate::auth::lock;

#[derive(Clone, Copy, Debug, PartialEq)]
enum Kind {
    Jpeg = 1,
    H264 = 2,
    Audio = 3,
}

struct Record {
    kind: Kind,
    /// Covers the whole screen, and so defines its size
    full: bool,
    values: [u32; 5],
    data: Vec<u8>,
}

impl Record {
    fn is_video(&self) -> bool {
        self.kind != Kind::Audio
    }

    fn position(&self) -> (u32, u32) {
        (self.values[1], self.values[2])
    }

    fn write(&self, out: &mut Vec<u8>) {
        out.extend_from_slice(&[self.kind as u8, self.full.into(), 0, 0]);
        for value in self.values.iter().copied().chain([self.data.len() as u32]) {
            out.extend_from_slice(&value.to_le_bytes());
        }
        out.extend_from_slice(&self.data);
        out.resize(out.len().next_multiple_of(4), 0);
    }
}

#[derive(Default)]
struct Queue {
    records: VecDeque<Record>,
    bytes: usize,
    /// Pictures were dropped, so nothing can be shown before the next complete one
    broken: bool,
    /// Ask the host for a complete picture once the UI is ready for it
    needs_refresh: bool,
}

impl Queue {
    fn retain(&mut self, keep: impl Fn(&Record) -> bool) {
        self.records.retain(keep);
        self.bytes = self.records.iter().map(|r| r.data.len()).sum();
    }

    fn push(&mut self, record: Record) {
        self.bytes += record.data.len();
        self.records.push_back(record);
    }
}

#[derive(Default)]
pub struct MediaQueue {
    queue: Mutex<Queue>,
    changed: Notify,
}

pub struct Batch {
    pub data: Vec<u8>,
    /// The host has to send a complete picture
    pub needs_refresh: bool,
}

impl MediaQueue {
    const MAX_VIDEO_BYTES: usize = 32 * 1024 * 1024;
    /// 4 seconds of video at 30 FPS; the tiles of an 8K screen
    const MAX_VIDEO_RECORDS: usize = 120;
    const MAX_TILES: usize = 4096;
    const MAX_AUDIO_RECORDS: usize = 50;

    pub fn push_frame(&self, sequence: u64, width: u32, height: u32, codec: CodecType, data: Vec<u8>) {
        let values = [sequence as u32, 0, 0, width, height];
        let mut queue = lock(&self.queue);
        match codec {
            CodecType::Jpeg => {
                queue.retain(|r| !r.is_video());
                queue.broken = false;
                queue.push(Record { kind: Kind::Jpeg, full: true, values, data });
            }
            CodecType::H264 => {
                // Keyframes start with a sequence parameter set (NAL type 7)
                let full = data.get(4).is_some_and(|b| data.starts_with(&[0, 0, 0, 1]) && b & 0x1F == 7);
                queue.broken &= !full;
                let count = queue.records.iter().filter(|r| r.kind == Kind::H264).count();
                if !queue.broken && (count >= Self::MAX_VIDEO_RECORDS || queue.bytes > Self::MAX_VIDEO_BYTES) {
                    queue.retain(|r| !r.is_video());
                    queue.broken = true;
                    queue.needs_refresh = true;
                }
                if !queue.broken {
                    queue.push(Record { kind: Kind::H264, full, values, data });
                }
            }
        }
        drop(queue);
        self.changed.notify_one();
    }

    pub fn push_tile(&self, sequence: u64, [x, y, width, height]: [u32; 4], data: Vec<u8>) {
        let mut queue = lock(&self.queue);
        // Tiles lie on a fixed grid, so the same corner means the same tile
        queue.retain(|old| !old.is_video() || old.full || old.position() != (x, y));
        if queue.broken || queue.records.len() >= Self::MAX_TILES || queue.bytes > Self::MAX_VIDEO_BYTES {
            return;
        }
        queue.push(Record { kind: Kind::Jpeg, full: false, values: [sequence as u32, x, y, width, height], data });
        drop(queue);
        self.changed.notify_one();
    }

    pub fn push_audio(&self, sample_rate: u32, channels: u16, data: Vec<u8>) {
        let mut queue = lock(&self.queue);
        if queue.records.iter().filter(|r| !r.is_video()).count() >= Self::MAX_AUDIO_RECORDS {
            queue.retain(Record::is_video);
        }
        let values = [sample_rate, channels.into(), 0, 0, 0];
        queue.push(Record { kind: Kind::Audio, full: false, values, data });
        drop(queue);
        self.changed.notify_one();
    }

    /// Everything waiting, oldest first. Waits up to `wait` for the first record.
    pub async fn take(&self, wait: Duration) -> Batch {
        let _ = tokio::time::timeout(wait, async {
            loop {
                {
                    let queue = lock(&self.queue);
                    if !queue.records.is_empty() || queue.needs_refresh {
                        break;
                    }
                }
                self.changed.notified().await;
            }
        })
        .await;
        let queue = std::mem::take(&mut *lock(&self.queue));
        lock(&self.queue).broken |= queue.broken;
        let mut data = Vec::with_capacity(queue.bytes + queue.records.len() * 32);
        queue.records.iter().for_each(|record| record.write(&mut data));
        Batch { data, needs_refresh: queue.needs_refresh }
    }

    pub fn clear(&self) {
        *lock(&self.queue) = Queue::default();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const SOON: Duration = Duration::from_millis(10);

    /// Kind, frame number and data of each record
    fn parse(mut batch: &[u8]) -> Vec<(u8, u32, String)> {
        let mut records = Vec::new();
        while !batch.is_empty() {
            let number = |i: usize| u32::from_le_bytes(batch[4 * i..4 * i + 4].try_into().unwrap());
            let length = number(6) as usize;
            let text = String::from_utf8_lossy(&batch[28..28 + length]).into_owned();
            records.push((batch[0], number(1), text));
            batch = &batch[(28 + length).next_multiple_of(4)..];
        }
        records
    }

    fn tile(queue: &MediaQueue, sequence: u64, x: u32, data: &str) {
        queue.push_tile(sequence, [x, 0, 128, 128], data.into());
    }

    #[tokio::test]
    async fn outdated_images_are_dropped() {
        let queue = MediaQueue::default();
        tile(&queue, 0, 0, "before full");
        queue.push_audio(48000, 2, "sound".into());
        queue.push_frame(1, 256, 128, CodecType::Jpeg, "full".into());
        tile(&queue, 2, 0, "old tile");
        tile(&queue, 2, 128, "other tile");
        tile(&queue, 3, 0, "new tile");
        let expected = [(3, 48000, "sound"), (1, 1, "full"), (1, 2, "other tile"), (1, 3, "new tile")];
        assert_eq!(parse(&queue.take(SOON).await.data), expected.map(|(k, n, d)| (k, n, d.to_string())));
        assert!(queue.take(SOON).await.data.is_empty());
    }

    #[tokio::test]
    async fn a_stalled_ui_restarts_with_a_keyframe() {
        let queue = MediaQueue::default();
        let key = b"\0\0\0\x01\x67key".to_vec();
        let delta = b"\0\0\0\x01\x61delta".to_vec();
        queue.push_frame(0, 1, 1, CodecType::H264, key.clone());
        for i in 1..1000 {
            queue.push_frame(i, 1, 1, CodecType::H264, delta.clone());
        }
        let batch = queue.take(SOON).await;
        assert!(batch.needs_refresh && batch.data.is_empty());
        // Still on its way when the UI asked again
        queue.push_frame(1000, 1, 1, CodecType::H264, delta.clone());
        queue.push_frame(1001, 1, 1, CodecType::H264, key);
        queue.push_frame(1002, 1, 1, CodecType::H264, delta);
        let batch = queue.take(SOON).await;
        assert!(!batch.needs_refresh);
        assert_eq!(parse(&batch.data).iter().map(|r| r.1).collect::<Vec<_>>(), [1001, 1002]);
    }

    #[tokio::test]
    async fn take_wakes_up_for_new_data() {
        let queue = std::sync::Arc::new(MediaQueue::default());
        let waiting = tokio::spawn({
            let queue = queue.clone();
            async move { queue.take(Duration::from_secs(5)).await }
        });
        tokio::task::yield_now().await;
        queue.push_frame(0, 1, 1, CodecType::Jpeg, vec![1]);
        assert_eq!(waiting.await.unwrap().data.len(), 32);
    }
}
