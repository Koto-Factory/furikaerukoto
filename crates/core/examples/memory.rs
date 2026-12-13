//! Peak memory of the replay buffer with real payloads (#7).
//!
//! Fills a 60 s buffer at the reference load (1440p60 HEVC at 40 Mbit/s,
//! 1 s GOP, two 160 kbit/s AAC tracks) with `Vec<u8>` payloads for 90 s of
//! input and prints payload bytes next to the process's peak RSS.
//!
//! Run: `cargo run --release -p furikaerukoto-core --example memory`

use std::fs;

use furikaerukoto_core::packet::{Packet, SECOND};
use furikaerukoto_core::replay::{ReplayBuffer, ReplayConfig};

const VIDEO_BYTES: usize = 40_000_000 / 8 / 60;
const AUDIO_BYTES: usize = 160_000 / 8 * 1024 / 48_000;

fn status_kb(field: &str) -> u64 {
    fs::read_to_string("/proc/self/status")
        .expect("read /proc/self/status")
        .lines()
        .find_map(|l| l.strip_prefix(field))
        .and_then(|v| v.split_whitespace().next()?.parse().ok())
        .expect("field in /proc/self/status")
}

fn main() {
    let base = status_kb("VmRSS:");
    let config = ReplayConfig::for_bitrate(60 * SECOND, 40_000_000 + 2 * 160_000);
    let mut b = ReplayBuffer::new(config, 2);
    let mut a: u64 = 0;
    for i in 0..90 * 60_u64 {
        let pts = i * SECOND / 60;
        let v = Packet {
            pts,
            duration: (i + 1) * SECOND / 60 - pts,
            keyframe: i.is_multiple_of(60),
            // Non-zero bytes so every page is really touched.
            payload: vec![0xA5; VIDEO_BYTES],
        };
        while (a + 1) * 1024 * SECOND / 48_000 <= v.end() {
            for t in 0..2 {
                let apts = a * 1024 * SECOND / 48_000;
                let p = Packet {
                    pts: apts,
                    duration: (a + 1) * 1024 * SECOND / 48_000 - apts,
                    keyframe: true,
                    payload: vec![0x5A; AUDIO_BYTES],
                };
                let now = p.end();
                b.push_audio(t, p, now).unwrap();
            }
            a += 1;
        }
        let now = v.end();
        b.push_video(v, now).unwrap();
    }
    let mb = |kb: u64| kb / 1000;
    let payload_mb = b.bytes() / 1_000_000;
    let peak = status_kb("VmHWM:");
    let rss = status_kb("VmRSS:");
    println!("buffered:     {:.2} s", b.buffered() as f64 / SECOND as f64);
    println!("payload:      {payload_mb} MB");
    println!("RSS at start: {} MB", mb(base));
    println!("RSS now:      {} MB", mb(rss));
    println!("peak RSS:     {} MB", mb(peak));
    println!(
        "overhead:     {} MB over payload (peak − start − payload)",
        mb(peak)
            .saturating_sub(mb(base))
            .saturating_sub(payload_mb as u64)
    );
}
