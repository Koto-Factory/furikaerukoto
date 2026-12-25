//! Audio metering benchmarks (ADR 0020). `meter_buffer` is the work added
//! to the capture path: once per raw audio buffer and track, about 47 times
//! a second for 1024 frames of 48 kHz stereo.

use std::hint::black_box;

use criterion::{Criterion, criterion_group, criterion_main};
use furikaerukoto_core::levels::{LevelHistory, level, peak_f32le};
use furikaerukoto_core::packet::SECOND;

fn meter(c: &mut Criterion) {
    #[allow(clippy::cast_precision_loss)]
    let samples: Vec<u8> = (0..2048)
        .flat_map(|i| ((i as f32 * 0.05).sin() * 0.8).to_le_bytes())
        .collect();
    let mut history = LevelHistory::new(60 * SECOND);
    let mut i = 0;
    c.bench_function("levels/meter_buffer", |bench| {
        bench.iter(|| {
            let start = i * 1024 * SECOND / 48_000;
            let end = (i + 1) * 1024 * SECOND / 48_000;
            history.push(start, end, level(peak_f32le(black_box(&samples))));
            i = (i + 1) % 100_000_000;
        });
    });
}

fn read(c: &mut Criterion) {
    let mut history = LevelHistory::new(60 * SECOND);
    for i in 0..900 {
        history.push(i * SECOND / 10, (i + 1) * SECOND / 10, 100);
    }
    c.bench_function("levels/read_60_s", |bench| {
        bench.iter(|| black_box(history.range(black_box(300), black_box(900))));
    });
}

criterion_group!(benches, meter, read);
criterion_main!(benches);
