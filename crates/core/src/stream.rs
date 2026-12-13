//! Packet buffer of a single stream, with a keyframe index (ADR 0002).

use std::collections::VecDeque;
use std::fmt;

use crate::packet::{Nanos, Packet, Payload};

/// What kind of stream a buffer holds.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum StreamKind {
    /// Must start on a keyframe; keyframes are indexed.
    Video,
    /// Every packet is independently decodable (AAC); the keyframe flag is
    /// ignored.
    Audio,
}

/// Result of a successful push.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Pushed {
    /// The packet is in the buffer.
    Stored,
    /// The packet was discarded: a video buffer must begin on a keyframe.
    DroppedBeforeKeyframe,
}

/// A packet that the buffer refuses.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PushError {
    /// PTS must strictly increase within a stream (no B-frames, ADR 0004).
    NonMonotonic {
        /// PTS of the newest stored packet.
        last: Nanos,
        /// PTS of the refused packet.
        got: Nanos,
    },
    /// The audio track index does not exist.
    UnknownTrack(usize),
}

impl fmt::Display for PushError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::NonMonotonic { last, got } => {
                write!(f, "packet PTS {got} ns is not after the previous {last} ns")
            }
            Self::UnknownTrack(i) => write!(f, "no audio track {i}"),
        }
    }
}

impl std::error::Error for PushError {}

/// A keyframe found by [`StreamBuffer::keyframe_at_or_before`].
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct KeyframeRef {
    /// PTS of the keyframe.
    pub pts: Nanos,
    /// Position of the keyframe in the buffer (0 = oldest packet).
    pub index: usize,
}

/// Packets of one stream in PTS order, oldest first.
#[derive(Debug, Clone)]
pub struct StreamBuffer<P> {
    kind: StreamKind,
    packets: VecDeque<Packet<P>>,
    /// `(pts, sequence number)` of every stored keyframe, oldest first.
    keyframes: VecDeque<(Nanos, u64)>,
    /// Sequence number of `packets[0]`; increases by one per evicted packet.
    front_seq: u64,
    bytes: usize,
}

impl<P: Payload> StreamBuffer<P> {
    /// An empty buffer for a stream of the given kind.
    #[must_use]
    pub fn new(kind: StreamKind) -> Self {
        Self {
            kind,
            packets: VecDeque::new(),
            keyframes: VecDeque::new(),
            front_seq: 0,
            bytes: 0,
        }
    }

    /// Kind of stream this buffer holds.
    #[must_use]
    pub fn kind(&self) -> StreamKind {
        self.kind
    }

    /// Appends a packet.
    ///
    /// # Errors
    /// [`PushError::NonMonotonic`] if its PTS is not after the newest packet's.
    pub fn push(&mut self, packet: Packet<P>) -> Result<Pushed, PushError> {
        if let Some(last) = self.packets.back()
            && packet.pts <= last.pts
        {
            return Err(PushError::NonMonotonic {
                last: last.pts,
                got: packet.pts,
            });
        }
        let video = self.kind == StreamKind::Video;
        if video && self.packets.is_empty() && !packet.keyframe {
            return Ok(Pushed::DroppedBeforeKeyframe);
        }
        if video && packet.keyframe {
            let seq = self.front_seq + self.packets.len() as u64;
            self.keyframes.push_back((packet.pts, seq));
        }
        self.bytes += packet.payload.size();
        self.packets.push_back(packet);
        Ok(Pushed::Stored)
    }

    /// Number of stored packets.
    #[must_use]
    pub fn len(&self) -> usize {
        self.packets.len()
    }

    /// Whether no packet is stored.
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.packets.is_empty()
    }

    /// Payload bytes of all stored packets.
    #[must_use]
    pub fn bytes(&self) -> usize {
        self.bytes
    }

    /// PTS of the oldest packet.
    #[must_use]
    pub fn first_pts(&self) -> Option<Nanos> {
        self.packets.front().map(|p| p.pts)
    }

    /// End (`pts + duration`) of the newest packet.
    #[must_use]
    pub fn end(&self) -> Option<Nanos> {
        self.packets.back().map(Packet::end)
    }

    /// Time covered, from the oldest packet's PTS to the newest packet's end.
    #[must_use]
    pub fn span(&self) -> Nanos {
        match (self.first_pts(), self.end()) {
            (Some(first), Some(end)) => end - first,
            _ => 0,
        }
    }

    /// Stored packets, oldest first.
    pub fn packets(&self) -> impl ExactSizeIterator<Item = &Packet<P>> {
        self.packets.iter()
    }

    /// Packet at `index` (0 = oldest).
    #[must_use]
    pub fn get(&self, index: usize) -> Option<&Packet<P>> {
        self.packets.get(index)
    }

    /// Number of stored keyframes (always 0 for audio).
    #[must_use]
    pub fn keyframe_count(&self) -> usize {
        self.keyframes.len()
    }

    /// PTS of the `n`-th stored keyframe (0 = oldest).
    #[must_use]
    pub fn keyframe_pts(&self, n: usize) -> Option<Nanos> {
        self.keyframes.get(n).map(|&(pts, _)| pts)
    }

    /// The newest keyframe with PTS at or before `t`. O(log k) in the number
    /// of keyframes.
    #[must_use]
    pub fn keyframe_at_or_before(&self, t: Nanos) -> Option<KeyframeRef> {
        let n = self.keyframes.partition_point(|&(pts, _)| pts <= t);
        let &(pts, seq) = self.keyframes.get(n.checked_sub(1)?)?;
        // Cannot fail: the index is below `self.packets.len()`.
        let index = usize::try_from(seq - self.front_seq).ok()?;
        Some(KeyframeRef { pts, index })
    }

    /// Index of the first packet with PTS at or after `t` (`len()` if none).
    /// O(log n).
    #[must_use]
    pub fn index_at_or_after(&self, t: Nanos) -> usize {
        self.packets.partition_point(|p| p.pts < t)
    }

    /// Number of packets, from the front, that end (`pts + duration`) at or
    /// before `t`. O(log n).
    #[must_use]
    pub fn count_ending_by(&self, t: Nanos) -> usize {
        self.packets.partition_point(|p| p.end() <= t)
    }

    /// Removes the oldest GOP: the front packet and everything up to the next
    /// keyframe. Returns the number of packets removed.
    pub fn pop_gop(&mut self) -> usize {
        if self.pop_front().is_none() {
            return 0;
        }
        let mut removed = 1;
        while self.packets.front().is_some_and(|p| !p.keyframe) {
            self.pop_front();
            removed += 1;
        }
        removed
    }

    /// Removes every packet with PTS before `t`. Meant for audio; on video
    /// the buffer may then begin on a delta frame.
    pub fn drop_before(&mut self, t: Nanos) -> usize {
        let mut removed = 0;
        while self.packets.front().is_some_and(|p| p.pts < t) {
            self.pop_front();
            removed += 1;
        }
        removed
    }

    /// Removes everything (pipeline restart, ADR 0004).
    pub fn clear(&mut self) {
        self.front_seq += self.packets.len() as u64;
        self.packets.clear();
        self.keyframes.clear();
        self.bytes = 0;
    }
    fn pop_front(&mut self) -> Option<Packet<P>> {
        let packet = self.packets.pop_front()?;
        if self
            .keyframes
            .front()
            .is_some_and(|&(_, seq)| seq == self.front_seq)
        {
            self.keyframes.pop_front();
        }
        self.front_seq += 1;
        self.bytes -= packet.payload.size();
        Some(packet)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::packet::SECOND;

    const FRAME: Nanos = SECOND / 60;

    fn pkt(pts: Nanos, keyframe: bool, size: usize) -> Packet<Vec<u8>> {
        Packet {
            pts,
            duration: FRAME,
            keyframe,
            payload: vec![0; size],
        }
    }

    /// Video at 60 fps with a keyframe every `gop` frames, `size` bytes each.
    fn video(frames: u64, gop: u64, size: usize) -> StreamBuffer<Vec<u8>> {
        let mut b = StreamBuffer::new(StreamKind::Video);
        for i in 0..frames {
            b.push(pkt(i * FRAME, i % gop == 0, size)).unwrap();
        }
        b
    }

    #[test]
    fn new_buffer_is_empty() {
        let b = StreamBuffer::<Vec<u8>>::new(StreamKind::Video);
        assert!(b.is_empty());
        assert_eq!(b.len(), 0);
        assert_eq!(b.bytes(), 0);
        assert_eq!(b.first_pts(), None);
        assert_eq!(b.end(), None);
        assert_eq!(b.span(), 0);
        assert_eq!(b.keyframe_count(), 0);
    }

    #[test]
    fn push_stores_packet_and_counts_bytes() {
        let mut b = StreamBuffer::new(StreamKind::Video);
        assert_eq!(b.push(pkt(0, true, 100)), Ok(Pushed::Stored));
        assert_eq!(b.push(pkt(FRAME, false, 50)), Ok(Pushed::Stored));
        assert_eq!(b.len(), 2);
        assert_eq!(b.bytes(), 150);
        assert_eq!(b.first_pts(), Some(0));
        assert_eq!(b.end(), Some(2 * FRAME));
        assert_eq!(b.span(), 2 * FRAME);
    }

    #[test]
    fn video_drops_delta_frames_before_first_keyframe() {
        let mut b = StreamBuffer::new(StreamKind::Video);
        assert_eq!(b.push(pkt(0, false, 10)), Ok(Pushed::DroppedBeforeKeyframe));
        assert_eq!(
            b.push(pkt(FRAME, false, 10)),
            Ok(Pushed::DroppedBeforeKeyframe)
        );
        assert!(b.is_empty());
        assert_eq!(b.push(pkt(2 * FRAME, true, 10)), Ok(Pushed::Stored));
        assert_eq!(b.first_pts(), Some(2 * FRAME));
    }

    #[test]
    fn audio_ignores_keyframe_flag() {
        let mut b = StreamBuffer::new(StreamKind::Audio);
        assert_eq!(b.push(pkt(0, false, 10)), Ok(Pushed::Stored));
        assert_eq!(b.push(pkt(FRAME, true, 10)), Ok(Pushed::Stored));
        assert_eq!(b.len(), 2);
        assert_eq!(b.keyframe_count(), 0);
    }

    #[test]
    fn push_rejects_pts_that_does_not_increase() {
        let mut b = StreamBuffer::new(StreamKind::Audio);
        b.push(pkt(FRAME, true, 10)).unwrap();
        let err = PushError::NonMonotonic {
            last: FRAME,
            got: FRAME,
        };
        assert_eq!(b.push(pkt(FRAME, true, 10)), Err(err));
        assert_eq!(
            b.push(pkt(0, true, 10)),
            Err(PushError::NonMonotonic {
                last: FRAME,
                got: 0
            })
        );
        assert_eq!(b.len(), 1);
    }

    #[test]
    fn keyframes_are_indexed() {
        let b = video(150, 60, 1);
        assert_eq!(b.keyframe_count(), 3);
        assert_eq!(b.keyframe_pts(0), Some(0));
        assert_eq!(b.keyframe_pts(1), Some(60 * FRAME));
        assert_eq!(b.keyframe_pts(2), Some(120 * FRAME));
        assert_eq!(b.keyframe_pts(3), None);
    }

    #[test]
    fn keyframe_lookup() {
        let b = video(150, 60, 1);
        let at = |pts, index| Some(KeyframeRef { pts, index });
        assert_eq!(b.keyframe_at_or_before(0), at(0, 0));
        assert_eq!(b.keyframe_at_or_before(59 * FRAME), at(0, 0));
        assert_eq!(b.keyframe_at_or_before(60 * FRAME), at(60 * FRAME, 60));
        assert_eq!(b.keyframe_at_or_before(60 * FRAME + 1), at(60 * FRAME, 60));
        assert_eq!(b.keyframe_at_or_before(Nanos::MAX), at(120 * FRAME, 120));
    }

    #[test]
    fn keyframe_lookup_before_first_keyframe_is_none() {
        let mut b = StreamBuffer::new(StreamKind::Video);
        b.push(pkt(SECOND, true, 1)).unwrap();
        assert_eq!(b.keyframe_at_or_before(SECOND - 1), None);
    }

    #[test]
    fn pop_gop_removes_one_gop_and_keeps_index_valid() {
        let mut b = video(150, 60, 10);
        assert_eq!(b.pop_gop(), 60);
        assert_eq!(b.len(), 90);
        assert_eq!(b.bytes(), 900);
        assert_eq!(b.first_pts(), Some(60 * FRAME));
        assert_eq!(b.keyframe_count(), 2);
        assert_eq!(
            b.keyframe_at_or_before(130 * FRAME),
            Some(KeyframeRef {
                pts: 120 * FRAME,
                index: 60
            })
        );
        assert!(b.get(0).unwrap().keyframe);
    }

    #[test]
    fn pop_gop_on_last_gop_empties_buffer() {
        let mut b = video(30, 60, 1);
        assert_eq!(b.pop_gop(), 30);
        assert!(b.is_empty());
        assert_eq!(b.keyframe_count(), 0);
        assert_eq!(b.pop_gop(), 0);
    }

    #[test]
    fn push_after_emptying_needs_a_keyframe_again() {
        let mut b = video(30, 60, 1);
        b.pop_gop();
        assert_eq!(
            b.push(pkt(30 * FRAME, false, 1)),
            Ok(Pushed::DroppedBeforeKeyframe)
        );
    }

    #[test]
    fn drop_before_trims_front() {
        let mut b = StreamBuffer::new(StreamKind::Audio);
        for i in 0..10 {
            b.push(pkt(i * FRAME, true, 4)).unwrap();
        }
        assert_eq!(b.drop_before(3 * FRAME), 3);
        assert_eq!(b.first_pts(), Some(3 * FRAME));
        assert_eq!(b.bytes(), 28);
        assert_eq!(b.drop_before(3 * FRAME), 0);
    }

    #[test]
    fn drop_before_keeps_keyframe_index_in_step() {
        let mut b = video(150, 60, 1);
        b.drop_before(61 * FRAME);
        assert_eq!(b.keyframe_count(), 1);
        assert_eq!(b.keyframe_pts(0), Some(120 * FRAME));
        assert_eq!(
            b.keyframe_at_or_before(Nanos::MAX),
            Some(KeyframeRef {
                pts: 120 * FRAME,
                index: 59
            })
        );
    }

    #[test]
    fn index_at_or_after() {
        let b = video(10, 60, 1);
        assert_eq!(b.index_at_or_after(0), 0);
        assert_eq!(b.index_at_or_after(1), 1);
        assert_eq!(b.index_at_or_after(FRAME), 1);
        assert_eq!(b.index_at_or_after(9 * FRAME), 9);
        assert_eq!(b.index_at_or_after(9 * FRAME + 1), 10);
        assert_eq!(
            StreamBuffer::<Vec<u8>>::new(StreamKind::Audio).index_at_or_after(0),
            0
        );
    }

    #[test]
    fn count_ending_by() {
        let b = video(10, 60, 1);
        assert_eq!(b.count_ending_by(0), 0);
        assert_eq!(b.count_ending_by(FRAME - 1), 0);
        assert_eq!(b.count_ending_by(FRAME), 1);
        assert_eq!(b.count_ending_by(10 * FRAME), 10);
        assert_eq!(b.count_ending_by(Nanos::MAX), 10);
    }

    #[test]
    fn index_helpers_after_eviction() {
        let mut b = video(150, 60, 1);
        b.pop_gop();
        assert_eq!(b.index_at_or_after(60 * FRAME), 0);
        assert_eq!(b.count_ending_by(61 * FRAME), 1);
    }

    #[test]
    fn clear_empties_everything() {
        let mut b = video(150, 60, 1);
        b.clear();
        assert!(b.is_empty());
        assert_eq!(b.bytes(), 0);
        assert_eq!(b.keyframe_count(), 0);
        assert_eq!(b.push(pkt(0, true, 1)), Ok(Pushed::Stored));
    }
}
