//! Decides, frame by frame, what is sent as video and what as sharp tiles.
//!
//! H.264 keeps large changes smooth, but it stores colours at half the resolution, so coloured text
//! never gets sharp, however long the picture stands still. Small changes therefore travel as JPEG
//! tiles in full colour, and once a larger movement is over, tiles replace the whole video picture.

use std::collections::VecDeque;
use std::time::{Duration, Instant};

use rd_codec::{all_tiles, Changes, Rect};

/// Unchanged frames after which a movement is over; a film has shorter gaps than that
const SETTLED: u32 = 4;
/// More tiles than this are a larger change
const SMALL_CHANGE: usize = 16;
/// Typical size of a tile full of text, in bytes
const TILE_BYTES: f64 = 10_000.0;
const BUSY_CHECK: Duration = Duration::from_secs(1);

#[derive(Debug, PartialEq)]
pub enum Step {
    Nothing,
    Video,
    /// These tiles, and as many `next_blurred` ones as the network takes
    Tiles(Vec<Rect>),
}

/// Small changes come so quickly that video is cheaper
struct Busy {
    since: Instant,
    tiles: usize,
}

#[derive(Default)]
pub struct Sharpener {
    /// Tiles that the viewer only knows from the video
    blurred: VecDeque<Rect>,
    /// Frames since the last larger change
    calm: u32,
    /// Bytes that may be spent on small changes
    credit: f64,
    busy: Option<Busy>,
    last: Option<Instant>,
}

impl Sharpener {
    /// `bitrate` is the one the video would use now.
    pub fn plan(&mut self, changes: &Changes, bitrate: u32, now: Instant) -> Step {
        // Twice the rate of the video, because typing and blinking come in short bursts
        let rate = f64::from(bitrate) / 8.0 * 2.0;
        let passed = self.last.replace(now).map_or(1.0, |last| now.duration_since(last).as_secs_f64());
        self.credit = (self.credit + rate * passed).min(rate / 2.0);

        let tiles = match changes {
            Changes::None => {
                self.calm = self.calm.saturating_add(1);
                if self.is_settled() {
                    self.busy = None;
                }
                return match (self.blurred.is_empty(), self.is_settled()) {
                    (true, _) => Step::Nothing,
                    // Better video first, it needs the least data
                    (false, false) => Step::Video,
                    (false, true) => Step::Tiles(Vec::new()),
                };
            }
            Changes::Tiles(tiles) if tiles.len() <= SMALL_CHANGE => tiles,
            Changes::Tiles(_) | Changes::Everything => {
                self.calm = 0;
                if let Some(busy) = &mut self.busy {
                    busy.tiles += SMALL_CHANGE;
                }
                return Step::Video;
            }
        };

        if let Some(busy) = &mut self.busy {
            busy.tiles += tiles.len();
            let time = now.duration_since(busy.since);
            if time < BUSY_CHECK {
                self.calm = 0;
                return Step::Video;
            }
            // Leave a margin, otherwise the picture would switch back and forth
            let needed = busy.tiles as f64 * TILE_BYTES / time.as_secs_f64();
            if needed > rate / 2.0 {
                self.busy = Some(Busy { since: now, tiles: 0 });
                self.calm = 0;
                return Step::Video;
            }
            self.busy = None;
        } else if self.credit <= 0.0 {
            self.busy = Some(Busy { since: now, tiles: 0 });
            self.calm = 0;
            return Step::Video;
        }
        self.calm = self.calm.saturating_add(1);
        self.blurred.retain(|blurred| !tiles.contains(blurred));
        Step::Tiles(tiles.clone())
    }

    /// The viewer now sees video everywhere
    pub fn sent_video(&mut self, width: u32, height: u32) {
        self.blurred = all_tiles(width, height).collect();
    }

    /// Small changes were sent as tiles
    pub fn sent_changes(&mut self, bytes: usize) {
        self.credit -= bytes as f64;
    }

    /// The next tile to replace, once nothing large is moving
    pub fn next_blurred(&mut self) -> Option<Rect> {
        if !self.is_settled() {
            return None;
        }
        self.blurred.pop_front()
    }

    pub fn is_done(&self) -> bool {
        self.blurred.is_empty()
    }

    fn is_settled(&self) -> bool {
        self.calm > SETTLED
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const BITRATE: u32 = 6_000_000;

    struct Run {
        sharpener: Sharpener,
        now: Instant,
    }

    impl Run {
        /// Like the video thread, with tiles of 10 kB and ten sharpened tiles per frame
        fn frame(&mut self, changes: &Changes) -> Step {
            self.now += Duration::from_millis(33);
            let step = self.sharpener.plan(changes, BITRATE, self.now);
            match &step {
                Step::Nothing => {}
                Step::Video => self.sharpener.sent_video(1920, 1080),
                Step::Tiles(tiles) => {
                    self.sharpener.sent_changes(tiles.len() * 10_000);
                    for _ in 0..10 {
                        self.sharpener.next_blurred();
                    }
                }
            }
            step
        }

        fn frames(&mut self, count: usize, changes: &Changes) -> Vec<Step> {
            (0..count).map(|_| self.frame(changes)).collect()
        }
    }

    fn start() -> Run {
        Run { sharpener: Sharpener::default(), now: Instant::now() }
    }

    fn some_tiles(count: usize) -> Changes {
        Changes::Tiles(all_tiles(1920, 1080).take(count).collect())
    }

    #[test]
    fn a_still_picture_becomes_sharp_and_then_costs_nothing() {
        let mut run = start();
        assert_eq!(run.frame(&Changes::Everything), Step::Video);
        let steps = run.frames(60, &Changes::None);
        assert!(steps[..SETTLED as usize].iter().all(|s| *s == Step::Video));
        assert_eq!(steps[SETTLED as usize], Step::Tiles(Vec::new()));
        assert!(run.sharpener.is_done());
        assert_eq!(steps[59], Step::Nothing);
    }

    #[test]
    fn typing_stays_sharp() {
        let mut run = start();
        run.frame(&Changes::Everything);
        run.frames(60, &Changes::None);
        for _ in 0..100 {
            assert!(matches!(run.frame(&some_tiles(2)), Step::Tiles(tiles) if tiles.len() == 2));
            run.frames(2, &Changes::None);
        }
        assert!(run.sharpener.is_done());
    }

    #[test]
    fn a_small_animation_does_not_keep_the_rest_blurred() {
        let mut run = start();
        run.frame(&Changes::Everything);
        run.frames(60, &some_tiles(1));
        assert!(run.sharpener.is_done());
    }

    #[test]
    fn a_film_in_a_small_window_is_video_without_switching_back() {
        let mut run = start();
        let steps = run.frames(300, &some_tiles(12));
        let switched = steps.iter().position(|s| *s == Step::Video).unwrap();
        assert!(switched < 15);
        assert!(steps[switched..].iter().all(|s| *s == Step::Video));
        // It is over
        run.frames(60, &Changes::None);
        assert!(run.sharpener.is_done());
    }

    #[test]
    fn the_end_of_a_film_is_noticed_while_something_small_still_moves() {
        let mut run = start();
        run.frames(100, &some_tiles(12));
        run.frames(100, &some_tiles(1));
        assert!(run.sharpener.is_done());
    }
}
