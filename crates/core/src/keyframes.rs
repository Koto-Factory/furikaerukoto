//! When the encoder must start a new GOP by time (ADR 0023): with frames
//! dropped, an interval counted in frames is no longer a fixed time.

use crate::packet::{Nanos, SECOND};

/// Says which frames must be keyframes so that one GOP lasts `period`.
#[derive(Debug, Clone, Copy)]
pub struct KeyframeTimer {
    period: Nanos,
    /// Half a frame, so rounded timestamps don't miss their GOP.
    tolerance: Nanos,
    /// The first frame; GOPs start at multiples of `period` after it.
    origin: Option<Nanos>,
    /// GOPs begun since `origin`.
    begun: u64,
}

impl KeyframeTimer {
    /// A timer for GOPs of `gop_frames` at `fps`. Both must be above zero.
    #[must_use]
    pub fn new(gop_frames: u32, fps: u32) -> Self {
        let fps = Nanos::from(fps);
        Self {
            period: Nanos::from(gop_frames) * SECOND / fps,
            tolerance: SECOND / fps / 2,
            origin: None,
            begun: 0,
        }
    }

    /// Whether the frame at `pts` must be forced to be a keyframe. Never the
    /// first one: every encoder starts with a keyframe.
    pub fn due(&mut self, pts: Nanos) -> bool {
        let origin = *self.origin.get_or_insert(pts);
        let gop = (pts.saturating_sub(origin) + self.tolerance) / self.period;
        let due = gop > self.begun;
        self.begun = self.begun.max(gop);
        due
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Forced frames among `frames` (numbers at 60 fps), as their numbers.
    fn forced(origin: Nanos, frames: impl IntoIterator<Item = u64>) -> Vec<u64> {
        let mut timer = KeyframeTimer::new(60, 60);
        frames
            .into_iter()
            .filter(|n| timer.due(origin + n * SECOND / 60))
            .collect()
    }

    #[test]
    fn full_frame_rate_gives_one_keyframe_a_second() {
        assert_eq!(forced(0, 0..200), [60, 120, 180]);
    }

    #[test]
    fn gops_count_from_the_first_frame() {
        // Rounding of the timestamps must not shift a keyframe by a frame,
        // or the encoder's own interval would add a second one next to it.
        assert_eq!(forced(16_666_667, 0..200), [60, 120, 180]);
        assert_eq!(forced(333_333_334, 0..200), [60, 120, 180]);
    }

    #[test]
    fn dropped_frames_do_not_stretch_the_gop() {
        // 20 fps out of 60, never exactly on a full second.
        assert_eq!(forced(0, (0..200).step_by(3)), [60, 120, 180]);
        assert_eq!(forced(0, (0..250).step_by(7)), [63, 126, 182, 245]);
    }

    #[test]
    fn a_long_gap_forces_one_keyframe_not_several() {
        assert_eq!(forced(0, [0, 1, 200, 201, 239, 240, 241]), [200, 240]);
    }

    #[test]
    fn other_rates_and_intervals() {
        let mut timer = KeyframeTimer::new(60, 30);
        let forced: Vec<u64> = (0..130).filter(|n| timer.due(n * SECOND / 30)).collect();
        assert_eq!(forced, [60, 120]);
    }
}
