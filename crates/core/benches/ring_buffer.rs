//! Ring buffer benchmarks for #7 at the reference load: 1440p60 HEVC at
//! 40 Mbit/s (1 s GOP) plus two 160 kbit/s AAC tracks, 60 s window.
//!
//! Payloads only carry a size, so these measure the buffer's own work, not
//! allocation. Peak memory with real payloads: `examples/memory.rs`.

use std::hint::black_box;

use criterion::{BatchSize, Criterion, criterion_group, criterion_main};
use furikaerukoto_core::packet::{Nanos, Packet, Payload, SECOND};
use furikaerukoto_core::replay::{ReplayBuffer, ReplayConfig};

const VIDEO_BYTES: usize = 40_000_000 / 8 / 60;
const AUDIO_BYTES: usize = 160_000 / 8 * 1024 / 48_000;

#[derive(Clone)]
struct Size(usize);

impl Payload for Size {
    fn size(&self) -> usize {
        self.0
    }
}

/// Exact time of tick `i` at `den / num` ticks per second; u128 because the
/// push benchmark runs for days of stream time.
fn tick(i: u64, num: u64, den: u64) -> Nanos {
    let t = u128::from(i) * u128::from(num) * u128::from(SECOND) / u128::from(den);
    Nanos::try_from(t).expect("fits in u64 ns")
}

fn vpkt(i: u64) -> Packet<Size> {
    let pts = tick(i, 1, 60);
    Packet {
        pts,
        duration: tick(i + 1, 1, 60) - pts,
        keyframe: i.is_multiple_of(60),
        payload: Size(VIDEO_BYTES),
    }
}

fn apkt(i: u64) -> Packet<Size> {
    let pts = tick(i, 1024, 48_000);
    Packet {
        pts,
        duration: tick(i + 1, 1024, 48_000) - pts,
        keyframe: true,
        payload: Size(AUDIO_BYTES),
    }
}

/// Feeds video frames `from..to` with interleaved audio; returns the next
/// audio index.
fn feed(b: &mut ReplayBuffer<Size>, from: u64, to: u64, mut a: u64) -> u64 {
    for i in from..to {
        let v = vpkt(i);
        while tick(a + 1, 1024, 48_000) <= v.end() {
            for t in 0..2 {
                let p = apkt(a);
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

/// A buffer in steady state: 90 s fed, 60 s held. Returns it, the next video
/// frame and the next audio index.
fn full() -> (ReplayBuffer<Size>, u64, u64) {
    let config = ReplayConfig::for_bitrate(60 * SECOND, 40_000_000 + 2 * 160_000);
    let mut b = ReplayBuffer::new(config, 2);
    let a = feed(&mut b, 0, 90 * 60, 0);
    (b, 90 * 60, a)
}

fn push(c: &mut Criterion) {
    let mut g = c.benchmark_group("push");
    // One video frame plus its ~1.6 audio packets per track, on a full buffer;
    // includes eviction (one GOP every 60th frame).
    let (mut b, mut i, mut a) = full();
    g.bench_function("frame_full_buffer", |bench| {
        bench.iter(|| {
            a = feed(&mut b, i, i + 1, a);
            i += 1;
        });
    });
    g.finish();
}

fn evict(c: &mut Criterion) {
    let mut g = c.benchmark_group("evict");
    let (b, i, _) = full();
    let now: Nanos = vpkt(i).pts;
    // Advancing "now" by 1 s drops exactly one GOP and its audio.
    g.bench_function("one_gop", |bench| {
        bench.iter_batched_ref(
            || b.clone(),
            |b| b.evict(black_box(now + SECOND)),
            BatchSize::LargeInput,
        );
    });
    // Advancing by the whole window drops 58 GOPs (keyframe floor).
    g.bench_function("whole_window", |bench| {
        bench.iter_batched_ref(
            || b.clone(),
            |b| b.evict(black_box(now + 60 * SECOND)),
            BatchSize::LargeInput,
        );
    });
    g.finish();
}

fn lookup(c: &mut Criterion) {
    let (b, i, _) = full();
    let start = b.video().first_pts().unwrap();
    let end = vpkt(i).pts;
    let mut t = start;
    c.bench_function("keyframe_at_or_before/full_buffer", |bench| {
        bench.iter(|| {
            // Walk through the buffer in prime steps so lookups vary.
            t = start + (t - start + 7_919_000) % (end - start);
            black_box(b.video().keyframe_at_or_before(black_box(t)))
        });
    });
}

fn select(c: &mut Criterion) {
    let (b, i, _) = full();
    let now = vpkt(i - 1).end();
    c.bench_function("select/full_buffer", |bench| {
        bench.iter(|| black_box(b.select(black_box(now))));
    });
}

criterion_group!(benches, push, evict, lookup, select);
criterion_main!(benches);
