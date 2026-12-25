//! Which packets go into a clip (ADR 0002, "Clip selection").

use std::fmt;
use std::ops::Range;

use crate::packet::{Nanos, Packet, Payload};
use crate::replay::ReplayBuffer;

/// The packets of a clip, as index ranges into the buffer's streams.
///
/// Ranges are only valid for the buffer state they were computed from: take
/// the packets (for example by cloning refcounted payloads) before the next
/// push.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ClipSelection {
    /// PTS of the first video packet, a keyframe. The remux uses it as time
    /// zero for every stream, so audio keeps its offset to video.
    pub start: Nanos,
    /// End of the last video packet.
    pub end: Nanos,
    /// Video packets.
    pub video: Range<usize>,
    /// Packets of each audio track, in track order; may be empty.
    pub audio: Vec<Range<usize>>,
}

impl ClipSelection {
    /// Length of the clip (video).
    #[must_use]
    pub fn duration(&self) -> Nanos {
        self.end - self.start
    }
}

/// Why nothing can be selected.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SelectError {
    /// No complete video packet from a keyframe on, at `now`.
    NoVideo,
}

impl fmt::Display for SelectError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::NoVideo => f.write_str("no video buffered yet"),
        }
    }
}

impl std::error::Error for SelectError {}

impl<P: Payload> ReplayBuffer<P> {
    /// Selects the clip to save at `now` (running time):
    /// - video from the last keyframe at or before `now − window` (or the
    ///   oldest keyframe if the buffer is shorter) to the last packet that is
    ///   complete at `now`;
    /// - for each audio track, the packets with PTS at or after the video
    ///   start that end by the video end.
    ///
    /// # Errors
    /// [`SelectError::NoVideo`] if there is no complete video packet yet.
    pub fn select(&self, now: Nanos) -> Result<ClipSelection, SelectError> {
        self.select_last(now, self.config().window)
    }

    /// Like [`ReplayBuffer::select`], for a clip of the last `span` only
    /// (ADR 0022): it starts at the last keyframe at or before `now − span`.
    /// A `span` longer than the window selects the window.
    ///
    /// # Errors
    /// As [`ReplayBuffer::select`].
    pub fn select_last(&self, now: Nanos, span: Nanos) -> Result<ClipSelection, SelectError> {
        let video = self.video();
        let key = now
            .checked_sub(span.min(self.config().window))
            .and_then(|t| video.keyframe_at_or_before(t))
            .or_else(|| video.keyframe_at_or_before(video.first_pts()?))
            .ok_or(SelectError::NoVideo)?;
        let video_end = video.count_ending_by(now);
        if video_end <= key.index {
            return Err(SelectError::NoVideo);
        }
        let end = video
            .get(video_end - 1)
            .map(Packet::end)
            .ok_or(SelectError::NoVideo)?;
        let audio = (0..self.audio_tracks())
            .filter_map(|t| self.audio(t))
            .map(|track| {
                let from = track.index_at_or_after(key.pts);
                from..track.count_ending_by(end).max(from)
            })
            .collect();
        Ok(ClipSelection {
            start: key.pts,
            end,
            video: key.index..video_end,
            audio,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::packet::SECOND;
    use crate::testutil::*;

    const GOP: Nanos = SECOND;

    #[test]
    fn empty_buffer_has_no_clip() {
        let b = ReplayBuffer::<Size>::new(config(60, usize::MAX), 2);
        assert_eq!(b.select(SECOND), Err(SelectError::NoVideo));
    }

    #[test]
    fn audio_without_video_has_no_clip() {
        let mut b = ReplayBuffer::new(config(60, usize::MAX), 1);
        b.push_audio(0, apkt(0, 1), AAC).unwrap();
        assert_eq!(b.select(SECOND), Err(SelectError::NoVideo));
    }

    #[test]
    fn no_keyframe_yet_has_no_clip() {
        let mut b = ReplayBuffer::new(config(60, usize::MAX), 0);
        // Frames 1..59 are delta frames; the buffer drops them.
        for i in 1..60 {
            let p = vpkt(i, 1);
            let now = p.end();
            b.push_video(p, now).unwrap();
        }
        assert_eq!(b.select(SECOND), Err(SelectError::NoVideo));
    }

    #[test]
    fn incomplete_packet_is_not_selected() {
        let mut b = ReplayBuffer::new(config(60, usize::MAX), 0);
        let p = vpkt(0, 1);
        let half = p.duration / 2;
        b.push_video(p, half).unwrap();
        assert_eq!(b.select(half), Err(SelectError::NoVideo));
    }

    #[test]
    fn shorter_than_window_selects_everything() {
        let mut b = ReplayBuffer::new(config(60, usize::MAX), 0);
        feed(&mut b, 20, 1, 0);
        let s = b.select(20 * SECOND).unwrap();
        assert_eq!(s.start, 0);
        assert_eq!(s.end, 20 * SECOND);
        assert_eq!(s.video, 0..20 * 60);
    }

    #[test]
    fn full_buffer_selects_window_from_keyframe() {
        let mut b = ReplayBuffer::new(config(60, usize::MAX), 0);
        feed(&mut b, 70, 1, 0);
        let s = b.select(70 * SECOND).unwrap();
        assert_eq!(s.start, 10 * SECOND);
        assert_eq!(s.duration(), 60 * SECOND);
        let first = b.video().get(s.video.start).unwrap();
        assert!(first.keyframe);
        assert_eq!(first.pts, s.start);
        assert_eq!(s.video.end, b.video().len());
    }

    #[test]
    fn clip_length_is_between_window_and_window_plus_gop() {
        let window = 60 * SECOND;
        let mut b = ReplayBuffer::new(config(60, usize::MAX), 0);
        let mut a = feed_frames(&mut b, 0, 60 * 60, 0, 1, 0);
        for i in 60 * 60..80 * 60 {
            a = feed_frames(&mut b, i, i + 1, a, 1, 0);
            let now = vpkt(i, 1).end();
            let s = b.select(now).unwrap();
            assert!(s.duration() >= window, "frame {i}: {}", s.duration());
            assert!(s.duration() < window + GOP, "frame {i}: {}", s.duration());
            assert!(b.video().get(s.video.start).unwrap().keyframe);
        }
    }

    #[test]
    fn selection_ignores_packets_after_now() {
        let mut b = ReplayBuffer::new(config(60, usize::MAX), 0);
        feed(&mut b, 20, 1, 0);
        // A save requested slightly in the past.
        let now = 19 * SECOND + SECOND / 2;
        let s = b.select(now).unwrap();
        assert!(s.end <= now);
        assert!(now - s.end < SECOND / 60);
    }

    #[test]
    fn audio_is_aligned_to_video_within_one_frame() {
        let mut b = ReplayBuffer::new(config(60, usize::MAX), 2);
        feed(&mut b, 70, 1, 1);
        let s = b.select(70 * SECOND).unwrap();
        assert_eq!(s.audio.len(), 2);
        for (t, range) in s.audio.iter().enumerate() {
            let track = b.audio(t).unwrap();
            let first = track.get(range.start).unwrap();
            let last = track.get(range.end - 1).unwrap();
            assert!(
                first.pts >= s.start && first.pts - s.start < AAC,
                "track {t} start"
            );
            assert!(
                last.end() <= s.end && s.end - last.end() < AAC,
                "track {t} end"
            );
            // The range is contiguous and complete inside [start, end].
            if range.start > 0 {
                assert!(track.get(range.start - 1).unwrap().pts < s.start);
            }
            if let Some(next) = track.get(range.end) {
                assert!(next.end() > s.end);
            }
        }
    }

    #[test]
    fn audio_track_without_packets_in_clip_is_empty() {
        let mut b = ReplayBuffer::new(config(60, usize::MAX), 1);
        for i in 0..5 * 60 {
            let p = vpkt(i, 1);
            let now = p.end();
            b.push_video(p, now).unwrap();
        }
        let s = b.select(5 * SECOND).unwrap();
        assert_eq!(s.audio.len(), 1);
        assert!(s.audio[0].is_empty());
    }

    #[test]
    fn select_last_starts_at_the_keyframe_before_the_span() {
        let mut b = ReplayBuffer::new(config(60, usize::MAX), 1);
        feed(&mut b, 70, 1, 1);
        // 30 s before 70 s is exactly the keyframe at 40 s.
        let s = b.select_last(70 * SECOND, 30 * SECOND).unwrap();
        assert_eq!((s.start, s.end), (40 * SECOND, 70 * SECOND));
        assert!(b.video().get(s.video.start).unwrap().keyframe);
        let first = b.audio(0).unwrap().get(s.audio[0].start).unwrap();
        assert!(first.pts >= s.start && first.pts - s.start < AAC);

        // Between keyframes: the one before, so at least the span is kept.
        let now = 69 * SECOND + SECOND / 2;
        let s = b.select_last(now, 30 * SECOND).unwrap();
        assert_eq!(s.start, 39 * SECOND);
        assert!(s.duration() >= 30 * SECOND && s.duration() < 30 * SECOND + GOP);
    }

    #[test]
    fn select_last_of_a_shorter_buffer_takes_everything() {
        let mut b = ReplayBuffer::new(config(60, usize::MAX), 0);
        feed(&mut b, 12, 1, 0);
        let now = 12 * SECOND;
        assert_eq!(b.select_last(now, 30 * SECOND), b.select(now));
        assert_eq!(b.select(now).unwrap().start, 0);
    }

    #[test]
    fn select_last_never_exceeds_the_window() {
        let mut b = ReplayBuffer::new(config(60, usize::MAX), 0);
        feed(&mut b, 70, 1, 0);
        let now = 70 * SECOND;
        assert_eq!(b.select_last(now, Nanos::MAX), b.select(now));
        assert_eq!(b.select_last(now, 61 * SECOND), b.select(now));
    }
}
