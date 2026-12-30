//! Scroll distances. `InputEvent::MouseScroll` is positive when scrolling down or right, and one
//! notch of a mouse wheel is 120. Touchpads send smaller steps.
#![allow(dead_code)]

/// Limit for a single event, so a bad value cannot flood the host.
const MAX_DELTA: i32 = 120 * 30;

pub fn clamp(delta: i32) -> i32 {
    delta.clamp(-MAX_DELTA, MAX_DELTA)
}

/// Converts distances to whole steps of `UNIT` and carries the rest to the next event.
#[derive(Default)]
pub struct Steps<const UNIT: i32> {
    rest: i32,
}

impl<const UNIT: i32> Steps<UNIT> {
    pub fn take(&mut self, delta: i32) -> i32 {
        // A leftover from the other direction would delay the turn
        if delta.signum() == -self.rest.signum() {
            self.rest = 0;
        }
        let total = self.rest + clamp(delta);
        self.rest = total % UNIT;
        total / UNIT
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn steps_accumulate_and_turn_at_once() {
        let mut steps = Steps::<120>::default();
        assert_eq!(steps.take(120), 1);
        assert_eq!(steps.take(-240), -2);
        assert_eq!((steps.take(50), steps.take(50), steps.take(50)), (0, 0, 1));
        assert_eq!(steps.take(0), 0);
        assert_eq!(steps.take(-120), -1); // the leftover 30 is dropped
    }

    #[test]
    fn extreme_values_are_limited() {
        let mut steps = Steps::<120>::default();
        assert_eq!(steps.take(i32::MAX), 30);
        assert_eq!(steps.take(i32::MIN), -30);
    }
}
