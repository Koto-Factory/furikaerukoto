//! Loudness history of one audio track, for the waveforms of the "now" tab
//! (ADR 0022): one peak per 100 ms, as far back as the replay window.

use std::collections::VecDeque;

use crate::packet::{Nanos, SECOND};

/// Length of one entry of the history.
pub const BUCKET: Nanos = SECOND / 10;

/// Entries kept beyond the window: the reader's "now" is a little later than
/// the moment it reads, and sources deliver slightly ahead or behind.
const SPARE: u64 = 10;

/// The quietest level told apart from silence, in dBFS.
const FLOOR_DB: f32 = -60.0;

/// The largest magnitude among little-endian `f32` samples (interleaved or
/// planar). Samples that are not finite are skipped.
#[must_use]
pub fn peak_f32le(samples: &[u8]) -> f32 {
    const MAGNITUDE: u32 = 0x7fff_ffff;
    let bits = || {
        let (samples, _) = samples.as_chunks::<4>();
        samples.iter().map(|b| u32::from_le_bytes(*b) & MAGNITUDE)
    };
    // The bits of non-negative floats sort like the floats, and an integer
    // maximum is vectorised where `f32::max` is not.
    let peak = f32::from_bits(bits().fold(0, u32::max));
    if peak.is_finite() {
        return peak;
    }
    bits()
        .map(f32::from_bits)
        .filter(|v| v.is_finite())
        .fold(0.0, f32::max)
}

/// A peak magnitude as a level: decibels, from 0 (−60 dBFS or less) to 255
/// (0 dBFS or more).
#[must_use]
pub fn level(peak: f32) -> u8 {
    let db = 20.0 * peak.log10(); // -inf for silence
    let level = (1.0 - db / FLOOR_DB).clamp(0.0, 1.0) * 255.0;
    // In 0..=255 after the clamp.
    #[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)]
    let level = level.round() as u8;
    level
}

/// The bucket `time` (running time) falls into.
#[must_use]
pub fn bucket(time: Nanos) -> u64 {
    time / BUCKET
}

/// The loudest level of every [`BUCKET`] of running time, for the last
/// replay window. Memory is bounded by the window.
#[derive(Debug, Clone)]
pub struct LevelHistory {
    /// Bucket of `levels[0]`.
    first: u64,
    levels: VecDeque<u8>,
    capacity: usize,
}

impl LevelHistory {
    /// An empty history that keeps at least `window`.
    #[must_use]
    pub fn new(window: Nanos) -> Self {
        let buckets = window.div_ceil(BUCKET).saturating_add(SPARE);
        Self {
            first: 0,
            levels: VecDeque::new(),
            capacity: usize::try_from(buckets).unwrap_or(usize::MAX),
        }
    }

    /// Records `level` for the audio from `start` to `end`. Time nothing was
    /// recorded for counts as silent; audio older than the history is
    /// ignored.
    pub fn push(&mut self, start: Nanos, end: Nanos, level: u8) {
        let from = bucket(start);
        let to = end.div_ceil(BUCKET).max(from + 1);
        let next = self.first + self.levels.len() as u64;
        // Nothing kept so far would survive: start over at `from`.
        if self.levels.is_empty() || from >= next + self.capacity as u64 {
            self.levels.clear();
            self.first = from;
        }
        for b in from.max(self.first)..to {
            let i = usize::try_from(b - self.first).unwrap_or(usize::MAX);
            while self.levels.len() <= i {
                self.levels.push_back(0);
            }
            self.levels[i] = self.levels[i].max(level);
        }
        while self.levels.len() > self.capacity {
            self.levels.pop_front();
            self.first += 1;
        }
    }

    /// The levels of buckets `from..to`, silent where nothing was recorded.
    /// `None` if the history has nothing in that range at all.
    #[must_use]
    pub fn range(&self, from: u64, to: u64) -> Option<Vec<u8>> {
        let next = self.first + self.levels.len() as u64;
        if from.max(self.first) >= to.min(next) {
            return None;
        }
        let at = |b: u64| {
            let i = usize::try_from(b.checked_sub(self.first)?).ok()?;
            self.levels.get(i).copied()
        };
        Some((from..to).map(|b| at(b).unwrap_or(0)).collect())
    }

    /// Number of buckets held.
    #[must_use]
    pub fn len(&self) -> usize {
        self.levels.len()
    }

    /// Whether nothing was recorded yet.
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.levels.is_empty()
    }
}

/// The levels of every audio track over one stretch of the buffer.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct Levels {
    /// Number of the first bucket, counted from the start of the capture.
    /// Every track starts there and has the same length; the last bucket is
    /// "now".
    pub first: u64,
    /// Track role (`system`, `microphone`) and its levels, one per
    /// [`BUCKET`], oldest first. A track that is off or has delivered
    /// nothing is missing.
    pub tracks: Vec<(&'static str, Vec<u8>)>,
}

#[cfg(test)]
mod tests {
    use super::*;

    const MS: Nanos = SECOND / 1000;

    fn bytes(samples: &[f32]) -> Vec<u8> {
        samples.iter().flat_map(|s| s.to_le_bytes()).collect()
    }

    #[test]
    fn peak_is_the_largest_magnitude() {
        assert_eq!(peak_f32le(&bytes(&[])), 0.0);
        assert_eq!(peak_f32le(&bytes(&[0.0, -0.0])), 0.0);
        assert_eq!(peak_f32le(&bytes(&[0.1, -0.75, 0.5])), 0.75);
    }

    #[test]
    fn peak_skips_samples_that_are_not_numbers() {
        let b = bytes(&[f32::NAN, 0.25, f32::NEG_INFINITY, -0.5]);
        assert_eq!(peak_f32le(&b), 0.5);
        assert_eq!(peak_f32le(&bytes(&[f32::NAN])), 0.0);
    }

    #[test]
    fn levels_are_decibels_over_60_db() {
        assert_eq!(level(0.0), 0);
        assert_eq!(level(0.001), 0); // -60 dBFS
        assert_eq!(level(0.000_1), 0);
        assert_eq!(level(1.0), 255);
        assert_eq!(level(4.0), 255);
        assert_eq!(level(0.031_622_776), 128); // -30 dBFS
        assert!(level(0.1) > level(0.05));
    }

    #[test]
    fn a_bucket_holds_the_loudest_level_in_it() {
        let mut h = LevelHistory::new(10 * SECOND);
        h.push(0, 20 * MS, 10);
        h.push(20 * MS, 40 * MS, 200);
        h.push(40 * MS, 60 * MS, 30);
        assert_eq!(h.range(0, 1), Some(vec![200]));
    }

    #[test]
    fn a_push_over_a_boundary_counts_in_both_buckets() {
        let mut h = LevelHistory::new(10 * SECOND);
        h.push(90 * MS, 110 * MS, 50);
        assert_eq!(h.range(0, 2), Some(vec![50, 50]));
        // Ending exactly on a boundary does not reach the next bucket.
        h.push(190 * MS, 200 * MS, 70);
        assert_eq!(h.range(0, 3), Some(vec![50, 70, 0]));
    }

    #[test]
    fn gaps_and_the_future_are_silent() {
        let mut h = LevelHistory::new(10 * SECOND);
        h.push(0, 100 * MS, 9);
        h.push(300 * MS, 400 * MS, 8);
        assert_eq!(h.range(0, 6), Some(vec![9, 0, 0, 8, 0, 0]));
    }

    #[test]
    fn a_range_without_data_is_none() {
        let mut h = LevelHistory::new(10 * SECOND);
        assert_eq!(h.range(0, 5), None);
        h.push(0, 100 * MS, 9);
        assert_eq!(h.range(1, 5), None);
        assert_eq!(h.range(3, 3), None);
        // Before the first data: silent, as the clip is.
        h.push(500 * MS, 600 * MS, 7);
        assert_eq!(h.range(4, 6), Some(vec![0, 7]));
    }

    #[test]
    fn memory_is_bounded_by_the_window() {
        let window = 5 * SECOND;
        let mut h = LevelHistory::new(window);
        for i in 0..100_000 {
            h.push(i * 20 * MS, (i + 1) * 20 * MS, 1);
        }
        let end = 100_000 * 20 / 100;
        assert!(h.len() >= 50 && h.len() < 100, "{}", h.len());
        assert_eq!(h.range(end - 50, end), Some(vec![1; 50]));
    }

    #[test]
    fn a_long_gap_costs_no_memory_and_drops_the_old_levels() {
        let mut h = LevelHistory::new(5 * SECOND);
        h.push(0, 100 * MS, 1);
        let later = 3_000_000 * SECOND;
        h.push(later, later + 100 * MS, 2);
        assert!(h.len() < 100, "{}", h.len());
        assert_eq!(h.range(0, 10), None);
        let b = later / BUCKET;
        assert_eq!(h.range(b - 1, b + 1), Some(vec![0, 2]));
    }

    #[test]
    fn late_data_never_moves_the_history_back() {
        let mut h = LevelHistory::new(5 * SECOND);
        h.push(60 * SECOND, 60 * SECOND + 100 * MS, 5);
        h.push(0, 100 * MS, 9);
        assert_eq!(h.range(0, 1), None);
        assert_eq!(h.range(600, 601), Some(vec![5]));
    }
}
