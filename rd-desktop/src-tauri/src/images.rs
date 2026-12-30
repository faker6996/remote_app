//! JPEG images on their way from the network to the UI.
//!
//! The UI takes everything that is waiting, draws it, then asks again. If it falls behind, outdated
//! images are dropped here, so memory stays bounded and full frames and tiles keep their order.

use std::sync::Mutex as StdMutex;
use std::time::Duration;

use tokio::sync::Notify;

use crate::auth::lock;

#[derive(serde::Serialize, Clone, Debug, PartialEq)]
pub struct ScreenImage {
    /// Images of the same captured frame share this number
    pub sequence: u64,
    pub x: u32,
    pub y: u32,
    pub width: u32,
    pub height: u32,
    /// Covers the whole screen, and so defines its size
    pub full: bool,
    pub jpeg_base64: String,
}

#[derive(Default)]
pub struct ImageQueue {
    images: StdMutex<Vec<ScreenImage>>,
    changed: Notify,
}

impl ImageQueue {
    /// Far more than the tiles of an 8K screen; only a misbehaving host gets there.
    const MAX_IMAGES: usize = 4096;

    pub fn push(&self, image: ScreenImage) {
        {
            let mut images = lock(&self.images);
            if image.full {
                images.clear();
            } else {
                // Tiles lie on a fixed grid, so the same corner means the same tile
                images.retain(|old| old.full || (old.x, old.y) != (image.x, image.y));
                if images.len() >= Self::MAX_IMAGES {
                    return;
                }
            }
            images.push(image);
        }
        self.changed.notify_one();
    }

    /// Everything waiting, oldest first. Waits up to `wait` for the first image.
    pub async fn take(&self, wait: Duration) -> Vec<ScreenImage> {
        let _ = tokio::time::timeout(wait, async {
            while lock(&self.images).is_empty() {
                self.changed.notified().await;
            }
        })
        .await;
        std::mem::take(&mut *lock(&self.images))
    }

    pub fn clear(&self) {
        lock(&self.images).clear();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn image(x: u32, full: bool, name: &str) -> ScreenImage {
        ScreenImage { sequence: 0, x, y: 0, width: 128, height: 128, full, jpeg_base64: name.into() }
    }

    async fn names(queue: &ImageQueue) -> Vec<String> {
        queue.take(Duration::from_millis(10)).await.into_iter().map(|i| i.jpeg_base64).collect()
    }

    #[tokio::test]
    async fn keeps_order_and_drops_outdated_images() {
        let queue = ImageQueue::default();
        queue.push(image(0, false, "before full"));
        queue.push(image(0, true, "full"));
        queue.push(image(0, false, "old tile"));
        queue.push(image(128, false, "other tile"));
        queue.push(image(0, false, "new tile"));
        assert_eq!(names(&queue).await, ["full", "other tile", "new tile"]);
        assert!(names(&queue).await.is_empty());
    }

    #[tokio::test]
    async fn take_wakes_up_for_a_new_image() {
        let queue = std::sync::Arc::new(ImageQueue::default());
        let waiting = tokio::spawn({
            let queue = queue.clone();
            async move { queue.take(Duration::from_secs(5)).await }
        });
        tokio::task::yield_now().await;
        queue.push(image(0, true, "full"));
        assert_eq!(waiting.await.unwrap().len(), 1);
    }
}
