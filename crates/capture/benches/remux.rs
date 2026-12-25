//! Save latency for #10 at the reference load (ADR 0002): 60 s of 1440p60
//! HEVC at 40 Mbit/s with a 1 s GOP, plus two 160 kbit/s AAC tracks
//! (≈ 300 MB).
//!
//! Caps come from a real `x265enc` (2560×1440) and `avenc_aac` encode.
//! Payloads are synthetic bytes of realistic sizes: a remux does not parse
//! them, and a 60 s software encode at 1440p is not practical here.
//!
//! Measured: snapshot (cloning the packet references out of the buffer, as
//! the daemon does under its lock) to the rename, written under `target/`
//! (disk, not tmpfs). The file is deleted outside the timed section.

#[path = "../tests/common/mod.rs"]
mod common;

use std::collections::VecDeque;
use std::time::{Duration, Instant};

use criterion::{Criterion, criterion_group, criterion_main};
use furikaerukoto_capture::gst;
use furikaerukoto_capture::remux::{Clip, GstPacket, GstPayload, Track, save_clip};
use furikaerukoto_core::packet::{Nanos, SECOND};

const SECONDS: u64 = 60;
const FPS: u64 = 60;
const VIDEO_BITS_PER_SECOND: u64 = 40_000_000;
/// A keyframe is about four times the size of a P-frame.
const KEY_WEIGHT: u64 = 4;
const AAC_FRAME: u64 = 1024;
const RATE: u64 = 48_000;
const AUDIO_BITS_PER_SECOND: u64 = 160_000;

fn time(i: u64, num: u64, den: u64) -> Nanos {
    i * num * SECOND / den
}

fn payload(bytes: u64, seed: u64) -> GstPayload {
    let len = usize::try_from(bytes).unwrap();
    // Distinct, non-zero bytes per packet so nothing is shared or sparse.
    let fill = u8::try_from(seed % 251).unwrap() + 1;
    GstPayload(gst::Buffer::from_slice(vec![fill; len]))
}

/// The buffer contents as the ring buffer would hold them: one deque per
/// stream.
fn buffers() -> (Vec<gst::Caps>, Vec<VecDeque<GstPacket>>) {
    let caps = vec![
        hevc_1440p_caps(),
        common::audio(2, 0).caps,
        common::audio(2, 0).caps,
    ];

    let gop_bytes = VIDEO_BITS_PER_SECOND / 8;
    let p_bytes = gop_bytes / (FPS - 1 + KEY_WEIGHT);
    let video = (0..SECONDS * FPS)
        .map(|i| {
            let key = i % FPS == 0;
            GstPacket {
                pts: time(i, 1, FPS),
                duration: time(i + 1, 1, FPS) - time(i, 1, FPS),
                keyframe: key,
                payload: payload(if key { p_bytes * KEY_WEIGHT } else { p_bytes }, i),
            }
        })
        .collect();

    let aac_bytes = AUDIO_BITS_PER_SECOND / 8 * AAC_FRAME / RATE;
    let audio = |offset: Nanos| -> VecDeque<GstPacket> {
        (0..SECONDS * RATE / AAC_FRAME)
            .map(|i| GstPacket {
                pts: offset + time(i, AAC_FRAME, RATE),
                duration: time(i + 1, AAC_FRAME, RATE) - time(i, AAC_FRAME, RATE),
                keyframe: true,
                payload: payload(aac_bytes, i),
            })
            .collect()
    };
    (caps, vec![video, audio(1_500_000), audio(16_700_000)])
}

/// Caps (with `codec_data`) of a real 2560×1440 `x265enc` stream.
fn hevc_1440p_caps() -> gst::Caps {
    use furikaerukoto_capture::gst::prelude::*;
    furikaerukoto_capture::init().unwrap();
    let pipeline = gst::parse::launch(
        "videotestsrc num-buffers=1 ! video/x-raw,width=2560,height=1440,framerate=60/1 \
         ! x265enc speed-preset=ultrafast tune=zerolatency \
         ! h265parse ! video/x-h265,stream-format=hvc1,alignment=au \
         ! appsink name=sink sync=false",
    )
    .unwrap()
    .downcast::<gst::Pipeline>()
    .unwrap();
    let sink = pipeline
        .by_name("sink")
        .unwrap()
        .downcast::<furikaerukoto_capture::gst_app::AppSink>()
        .unwrap();
    pipeline.set_state(gst::State::Playing).unwrap();
    let caps = sink.pull_sample().unwrap().caps_owned().unwrap();
    pipeline.set_state(gst::State::Null).unwrap();
    caps
}

/// What the daemon does on a save: clone the packet references out of the
/// buffer, then remux.
fn snapshot(caps: &[gst::Caps], streams: &[VecDeque<GstPacket>]) -> Clip {
    let track = |i: usize| Track {
        caps: caps[i].clone(),
        packets: streams[i].iter().cloned().collect(),
    };
    Clip {
        start: streams[0][0].pts,
        video: track(0),
        system: Some(track(1)),
        microphone: Some(track(2)),
        mixed: None,
    }
}

fn save(c: &mut Criterion) {
    let (caps, streams) = buffers();
    let bytes: usize = streams.iter().flatten().map(|p| p.payload.0.size()).sum();
    eprintln!("buffer: {:.1} MB", bytes as f64 / 1e6);
    let dir = common::TempDir::new("bench");
    let path = dir.path().join("clip.mp4");

    let mut group = c.benchmark_group("remux");
    group.sample_size(10);
    group.warm_up_time(Duration::from_secs(1));
    group.measurement_time(Duration::from_secs(10));
    group.bench_function("save_60s_1440p60_40mbps_2xaac", |b| {
        b.iter_custom(|iters| {
            let mut total = Duration::ZERO;
            for _ in 0..iters {
                let t = Instant::now();
                let clip = snapshot(&caps, &streams);
                let saved = save_clip(clip, &path).unwrap();
                total += t.elapsed();
                assert!(saved.bytes > 290_000_000);
                std::fs::remove_file(&path).unwrap();
            }
            total
        });
    });
    group.finish();
}

criterion_group!(benches, save);
criterion_main!(benches);
