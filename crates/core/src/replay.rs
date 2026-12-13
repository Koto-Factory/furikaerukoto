//! The replay buffer: one video and several audio streams, evicted by time
//! window and memory cap (ADR 0002, amended by ADR 0004).

use crate::packet::{Nanos, Packet, Payload, SECOND};
use crate::stream::{PushError, Pushed, StreamBuffer, StreamKind};

/// Eviction never leaves fewer keyframes than this (ADR 0004).
pub const KEYFRAME_FLOOR: usize = 2;

/// Size limits of the replay buffer.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ReplayConfig {
    /// How much history to keep (N in ADR 0002).
    pub window: Nanos,
    /// Payload bytes across all streams. May be exceeded only to keep
    /// [`KEYFRAME_FLOOR`] keyframes.
    pub memory_cap: usize,
}

impl ReplayConfig {
    /// The default cap of ADR 0002: total bitrate × window × 1.25.
    #[must_use]
    pub fn for_bitrate(window: Nanos, bits_per_second: u64) -> Self {
        // bits/s × window / 8 bits / 1 s × 5/4, in u128 so nothing overflows.
        let bytes =
            u128::from(bits_per_second) * u128::from(window) * 5 / (8 * u128::from(SECOND) * 4);
        Self {
            window,
            memory_cap: usize::try_from(bytes).unwrap_or(usize::MAX),
        }
    }
}

/// Encoded packets of the last [`ReplayConfig::window`] of one capture.
#[derive(Debug, Clone)]
pub struct ReplayBuffer<P> {
    config: ReplayConfig,
    video: StreamBuffer<P>,
    audio: Vec<StreamBuffer<P>>,
}

impl<P: Payload> ReplayBuffer<P> {
    /// An empty buffer with one video stream and `audio_tracks` audio streams.
    #[must_use]
    pub fn new(config: ReplayConfig, audio_tracks: usize) -> Self {
        Self {
            config,
            video: StreamBuffer::new(StreamKind::Video),
            audio: (0..audio_tracks)
                .map(|_| StreamBuffer::new(StreamKind::Audio))
                .collect(),
        }
    }

    /// The configured limits.
    #[must_use]
    pub fn config(&self) -> ReplayConfig {
        self.config
    }

    /// Appends a video packet, then evicts for `now` (running time).
    ///
    /// # Errors
    /// See [`StreamBuffer::push`].
    pub fn push_video(&mut self, packet: Packet<P>, now: Nanos) -> Result<Pushed, PushError> {
        let pushed = self.video.push(packet)?;
        self.evict(now);
        Ok(pushed)
    }

    /// Appends a packet to audio track `track`, then evicts for `now`.
    ///
    /// # Errors
    /// [`PushError::UnknownTrack`], or see [`StreamBuffer::push`].
    pub fn push_audio(
        &mut self,
        track: usize,
        packet: Packet<P>,
        now: Nanos,
    ) -> Result<Pushed, PushError> {
        let pushed = self
            .audio
            .get_mut(track)
            .ok_or(PushError::UnknownTrack(track))?
            .push(packet)?;
        self.evict(now);
        Ok(pushed)
    }

    /// Drops what is no longer needed at `now`:
    /// 1. whole video GOPs while the next keyframe is at or before
    ///    `now − window`;
    /// 2. whole video GOPs while the payload exceeds the memory cap;
    /// 3. audio before the first video packet (or before `now − window` while
    ///    there is no video).
    ///
    /// Steps 1 and 2 never go below [`KEYFRAME_FLOOR`] keyframes.
    pub fn evict(&mut self, now: Nanos) {
        let limit = now.checked_sub(self.config.window);
        if let Some(limit) = limit {
            while self.video.keyframe_count() > KEYFRAME_FLOOR
                && self.video.keyframe_pts(1).is_some_and(|k| k <= limit)
            {
                self.video.pop_gop();
            }
        }
        self.trim_audio(limit);
        while self.bytes() > self.config.memory_cap && self.video.keyframe_count() > KEYFRAME_FLOOR
        {
            self.video.pop_gop();
            self.trim_audio(limit);
        }
    }

    /// Video stream.
    #[must_use]
    pub fn video(&self) -> &StreamBuffer<P> {
        &self.video
    }

    /// Audio stream `track`.
    #[must_use]
    pub fn audio(&self, track: usize) -> Option<&StreamBuffer<P>> {
        self.audio.get(track)
    }

    /// Number of audio tracks.
    #[must_use]
    pub fn audio_tracks(&self) -> usize {
        self.audio.len()
    }

    /// Payload bytes across all streams (`BufferedBytes`).
    #[must_use]
    pub fn bytes(&self) -> usize {
        self.video.bytes() + self.audio.iter().map(StreamBuffer::bytes).sum::<usize>()
    }

    /// Video time held (`BufferedSeconds`, in nanoseconds).
    #[must_use]
    pub fn buffered(&self) -> Nanos {
        self.video.span()
    }

    /// Removes everything (pipeline restart, ADR 0004).
    pub fn clear(&mut self) {
        self.video.clear();
        self.audio.iter_mut().for_each(StreamBuffer::clear);
    }
    /// Audio starts at the video's first packet; with no video, at the window.
    fn trim_audio(&mut self, limit: Option<Nanos>) {
        if let Some(start) = self.video.first_pts().or(limit) {
            for track in &mut self.audio {
                track.drop_before(start);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// One AAC frame (1024 samples at 48 kHz), rounded up.
    const AAC: Nanos = 1024 * SECOND / 48_000 + 1;

    /// Payload that only has a size, so large buffers cost no memory.
    #[derive(Debug, Clone, PartialEq, Eq)]
    struct Size(usize);

    impl Payload for Size {
        fn size(&self) -> usize {
            self.0
        }
    }

    /// Exact timestamp of tick `i` at `rate` ticks per second.
    fn tick(i: u64, num: u64, den: u64) -> Nanos {
        i * num * SECOND / den
    }

    fn vpkt(i: u64, size: usize) -> Packet<Size> {
        let pts = tick(i, 1, 60);
        Packet {
            pts,
            duration: tick(i + 1, 1, 60) - pts,
            keyframe: i.is_multiple_of(60),
            payload: Size(size),
        }
    }

    fn apkt(i: u64, size: usize) -> Packet<Size> {
        let pts = tick(i, 1024, 48_000);
        Packet {
            pts,
            duration: tick(i + 1, 1024, 48_000) - pts,
            keyframe: true,
            payload: Size(size),
        }
    }

    fn config(window_s: u64, cap: usize) -> ReplayConfig {
        ReplayConfig {
            window: window_s * SECOND,
            memory_cap: cap,
        }
    }

    /// Pushes `secs` of 60 fps video (1 s GOP) and `tracks` audio tracks in
    /// timestamp order; `now` is the end of each packet.
    fn feed(b: &mut ReplayBuffer<Size>, secs: u64, vsize: usize, asize: usize) {
        let frames = secs * 60;
        let mut a = 0;
        for i in 0..frames {
            let v = vpkt(i, vsize);
            while tick(a + 1, 1024, 48_000) <= v.end() {
                for t in 0..b.audio_tracks() {
                    let p = apkt(a, asize);
                    let now = p.end();
                    b.push_audio(t, p, now).unwrap();
                }
                a += 1;
            }
            let now = v.end();
            b.push_video(v, now).unwrap();
        }
    }

    #[test]
    fn for_bitrate_derives_cap() {
        // 40 Mbit/s for 60 s = 300 MB; × 1.25 = 375 MB.
        let c = ReplayConfig::for_bitrate(60 * SECOND, 40_000_000);
        assert_eq!(c.window, 60 * SECOND);
        assert_eq!(c.memory_cap, 375_000_000);
    }

    #[test]
    fn keeps_exactly_window_when_keyframes_align() {
        let mut b = ReplayBuffer::new(config(60, usize::MAX), 0);
        feed(&mut b, 70, 1, 0);
        // now = 70 s, limit = 10 s, keyframe at 10 s qualifies.
        assert_eq!(b.video().first_pts(), Some(10 * SECOND));
        assert_eq!(b.buffered(), 60 * SECOND);
        assert!(b.video().get(0).unwrap().keyframe);
    }

    #[test]
    fn keeps_gop_until_next_keyframe_is_old_enough() {
        let mut b = ReplayBuffer::new(config(60, usize::MAX), 0);
        feed(&mut b, 70, 1, 0);
        // One more frame would not move the start; buffer covers >= window.
        let v = vpkt(70 * 60, 1);
        let now = v.end();
        b.push_video(v, now).unwrap();
        assert_eq!(b.video().first_pts(), Some(10 * SECOND));
        assert!(b.buffered() >= 60 * SECOND);
    }

    #[test]
    fn shorter_than_window_keeps_everything() {
        let mut b = ReplayBuffer::new(config(60, usize::MAX), 0);
        feed(&mut b, 20, 1, 0);
        assert_eq!(b.video().first_pts(), Some(0));
        assert_eq!(b.buffered(), 20 * SECOND);
    }

    #[test]
    fn window_never_goes_below_keyframe_floor() {
        let mut b = ReplayBuffer::new(config(0, usize::MAX), 0);
        feed(&mut b, 10, 1, 0);
        assert_eq!(b.video().keyframe_count(), KEYFRAME_FLOOR);
        assert_eq!(b.video().first_pts(), Some(8 * SECOND));
    }

    #[test]
    fn memory_cap_drops_gops_inside_window() {
        // 1000 bytes per frame = 60 kB per GOP; cap at 30 GOPs.
        let mut b = ReplayBuffer::new(config(60, 30 * 60_000), 0);
        feed(&mut b, 70, 1000, 0);
        assert!(b.bytes() <= 30 * 60_000);
        assert_eq!(b.buffered(), 30 * SECOND);
        assert!(b.video().get(0).unwrap().keyframe);
    }

    #[test]
    fn keyframe_floor_wins_over_memory_cap() {
        let mut b = ReplayBuffer::new(config(60, 1), 0);
        feed(&mut b, 10, 1000, 0);
        assert_eq!(b.video().keyframe_count(), KEYFRAME_FLOOR);
        assert_eq!(b.bytes(), 2 * 60_000);
    }

    #[test]
    fn audio_is_trimmed_to_video_start() {
        let mut b = ReplayBuffer::new(config(60, usize::MAX), 2);
        feed(&mut b, 70, 1, 1);
        let vstart = b.video().first_pts().unwrap();
        for t in 0..2 {
            let astart = b.audio(t).unwrap().first_pts().unwrap();
            assert!(astart >= vstart);
            assert!(astart - vstart < AAC, "gap must be under one AAC frame");
        }
    }

    #[test]
    fn audio_without_video_is_evicted_by_window() {
        let mut b = ReplayBuffer::new(config(1, usize::MAX), 1);
        for i in 0..200 {
            let p = apkt(i, 1);
            let now = p.end();
            b.push_audio(0, p, now).unwrap();
        }
        let a = b.audio(0).unwrap();
        let now = tick(200, 1024, 48_000);
        assert!(a.first_pts().unwrap() >= now - SECOND);
        assert!(a.first_pts().unwrap() < now - SECOND + AAC);
    }

    #[test]
    fn audio_before_window_without_video_is_kept() {
        let mut b = ReplayBuffer::new(config(60, usize::MAX), 1);
        b.push_audio(0, apkt(0, 1), SECOND).unwrap();
        assert_eq!(b.audio(0).unwrap().len(), 1);
    }

    #[test]
    fn unknown_audio_track_is_an_error() {
        let mut b = ReplayBuffer::new(config(60, usize::MAX), 2);
        assert_eq!(
            b.push_audio(2, apkt(0, 1), SECOND),
            Err(PushError::UnknownTrack(2))
        );
    }

    #[test]
    fn bytes_include_all_streams() {
        let mut b = ReplayBuffer::new(config(60, usize::MAX), 2);
        feed(&mut b, 1, 100, 10);
        let audio: usize = (0..2).map(|t| b.audio(t).unwrap().bytes()).sum();
        assert_eq!(b.bytes(), 60 * 100 + audio);
        assert!(audio > 0);
    }

    #[test]
    fn memory_cap_counts_audio() {
        // Video 60 kB per GOP plus two tracks of ~47 packets × 1000 B per second.
        let mut b = ReplayBuffer::new(config(60, 10 * 60_000), 2);
        feed(&mut b, 30, 1000, 1000);
        assert!(b.bytes() <= 10 * 60_000);
        assert!(b.buffered() < 10 * SECOND);
    }

    #[test]
    fn clear_empties_all_streams() {
        let mut b = ReplayBuffer::new(config(60, usize::MAX), 2);
        feed(&mut b, 5, 10, 10);
        b.clear();
        assert_eq!(b.bytes(), 0);
        assert_eq!(b.buffered(), 0);
        assert!(b.video().is_empty());
        assert!(b.audio(0).unwrap().is_empty());
        assert!(b.audio(1).unwrap().is_empty());
    }

    /// Issue #7 reference load: 60 s of 1440p60 HEVC at 40 Mbit/s plus two
    /// 160 kbit/s AAC tracks stays ≈ 300 MB.
    #[test]
    fn reference_load_is_about_300_mb() {
        let vsize = 40_000_000 / 8 / 60; // 83 333 B per frame
        let asize = 160_000 / 8 * 1024 / 48_000; // 426 B per AAC frame
        let c = ReplayConfig::for_bitrate(60 * SECOND, 40_000_000 + 2 * 160_000);
        let mut b = ReplayBuffer::new(c, 2);
        feed(&mut b, 90, vsize, asize);
        let mb = b.bytes() / 1_000_000;
        assert!((300..=310).contains(&mb), "{mb} MB");
        assert!(b.buffered() >= 60 * SECOND);
        assert!(b.buffered() < 61 * SECOND);
    }
}
