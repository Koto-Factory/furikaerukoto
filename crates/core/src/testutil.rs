//! Test fixture: 60 fps video with a 1 s GOP and 48 kHz AAC audio, with exact
//! timestamps and size-only payloads.

use crate::packet::{Nanos, Packet, Payload, SECOND};
use crate::replay::{ReplayBuffer, ReplayConfig};

/// One AAC frame (1024 samples at 48 kHz), rounded up.
pub const AAC: Nanos = 1024 * SECOND / 48_000 + 1;

/// Payload that only has a size, so large buffers cost no memory.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Size(pub usize);

impl Payload for Size {
    fn size(&self) -> usize {
        self.0
    }
}

/// Exact time of tick `i` at `den / num` ticks per second.
pub fn tick(i: u64, num: u64, den: u64) -> Nanos {
    i * num * SECOND / den
}

/// Video frame `i`; every 60th frame is a keyframe.
pub fn vpkt(i: u64, size: usize) -> Packet<Size> {
    let pts = tick(i, 1, 60);
    Packet {
        pts,
        duration: tick(i + 1, 1, 60) - pts,
        keyframe: i.is_multiple_of(60),
        payload: Size(size),
    }
}

/// AAC frame `i`.
pub fn apkt(i: u64, size: usize) -> Packet<Size> {
    let pts = tick(i, 1024, 48_000);
    Packet {
        pts,
        duration: tick(i + 1, 1024, 48_000) - pts,
        keyframe: true,
        payload: Size(size),
    }
}

/// Window in seconds and memory cap in bytes.
pub fn config(window_s: u64, cap: usize) -> ReplayConfig {
    ReplayConfig {
        window: window_s * SECOND,
        memory_cap: cap,
    }
}

/// Pushes video frames `from..to` and, before each, the audio packets (all
/// tracks) that end by that frame's end, starting at audio index `a`. `now`
/// is the end of each pushed packet. Returns the next audio index.
pub fn feed_frames(
    b: &mut ReplayBuffer<Size>,
    from: u64,
    to: u64,
    mut a: u64,
    vsize: usize,
    asize: usize,
) -> u64 {
    for i in from..to {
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
    a
}

/// Pushes the first `secs` seconds of the stream.
pub fn feed(b: &mut ReplayBuffer<Size>, secs: u64, vsize: usize, asize: usize) {
    feed_frames(b, 0, secs * 60, 0, vsize, asize);
}
