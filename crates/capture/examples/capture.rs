//! Manual check of the production capture chain (#9): portal → PipeWire
//! DMA-BUF → VA-API HEVC → ring buffer, plus system audio and microphone.
//! Prints CPU (% of one core), peak RSS and buffer fill, to compare with
//! spike 0001.
//!
//! Needs `fyi.yoroi.Furikaerukoto.desktop` installed (ADR 0005). The first
//! run shows the portal dialog; later runs reuse the token in `--token`.
//!
//! `cargo run --release -p furikaerukoto-capture --example capture -- \
//!     [--seconds 60] [--bitrate 40000] [--fps 60] [--no-audio] [--separate] [--token FILE]`

use std::fs;
use std::os::fd::AsRawFd;
use std::path::PathBuf;
use std::thread::sleep;
use std::time::{Duration, Instant};

use furikaerukoto_capture::pipeline::{AudioSource, Encoder, PipelineSpec, VideoSource};
use furikaerukoto_capture::portal::open_screencast;
use furikaerukoto_capture::session::Capture;
use furikaerukoto_core::packet::SECOND;
use furikaerukoto_core::replay::ReplayConfig;

struct Args {
    seconds: u64,
    bitrate: u32,
    fps: u32,
    audio: bool,
    mix: bool,
    token: PathBuf,
}

fn args() -> Args {
    let mut a = Args {
        seconds: 60,
        bitrate: 40_000,
        fps: 60,
        audio: true,
        mix: true,
        token: std::env::temp_dir().join("furikaerukoto-capture-example.token"),
    };
    let mut it = std::env::args().skip(1);
    while let Some(arg) = it.next() {
        let mut value = || it.next().expect("missing value");
        match arg.as_str() {
            "--seconds" => a.seconds = value().parse().expect("seconds"),
            "--bitrate" => a.bitrate = value().parse().expect("bitrate"),
            "--fps" => a.fps = value().parse().expect("fps"),
            "--no-audio" => a.audio = false,
            "--separate" => a.mix = false,
            "--token" => a.token = value().into(),
            other => panic!("unknown argument {other}"),
        }
    }
    a
}

/// CPU time of the whole process (all threads) in nanoseconds, from
/// `utime + stime` in `/proc/self/stat` (clock ticks of 10 ms on Linux).
fn cpu_ns() -> u64 {
    let stat = fs::read_to_string("/proc/self/stat").unwrap_or_default();
    // Fields after the parenthesised command name; utime and stime are
    // fields 14 and 15 of the whole line, i.e. 12 and 13 after ") ".
    let rest = stat.rsplit_once(") ").map_or("", |(_, r)| r);
    let ticks: u64 = rest
        .split_whitespace()
        .skip(11)
        .take(2)
        .filter_map(|v| v.parse::<u64>().ok())
        .sum();
    ticks * 10_000_000
}

fn status_mb(field: &str) -> u64 {
    fs::read_to_string("/proc/self/status")
        .ok()
        .and_then(|s| {
            s.lines()
                .find_map(|l| l.strip_prefix(field))?
                .split_whitespace()
                .next()?
                .parse::<u64>()
                .ok()
        })
        .map_or(0, |kb| kb / 1000)
}

fn main() {
    let a = args();
    let token = fs::read_to_string(&a.token).ok();
    let t0 = Instant::now();
    let cast = open_screencast(token.as_deref()).unwrap_or_else(|e| panic!("{e}"));
    println!(
        "portal: {:?} node {} in {} ms (restore token {})",
        cast.source,
        cast.node,
        t0.elapsed().as_millis(),
        if token.is_some() { "offered" } else { "none" }
    );
    if let Some(t) = &cast.restore_token {
        fs::write(&a.token, t).expect("write token");
    }
    let spec = PipelineSpec {
        video: VideoSource::PipeWire {
            fd: cast.fd.as_raw_fd(),
            node: cast.node,
        },
        encoder: Encoder::VaH265,
        fps: a.fps,
        gop_frames: a.fps,
        bitrate_kbps: a.bitrate,
        scale: None,
        audio: if a.audio {
            vec![AudioSource::SystemMonitor, AudioSource::Microphone]
        } else {
            vec![]
        },
        mix: a.mix,
    };
    let audio_bps = spec.audio_tracks().len() as u64 * 160_000;
    let config = ReplayConfig::for_bitrate(60 * SECOND, u64::from(a.bitrate) * 1000 + audio_bps);
    let capture = Capture::start(spec, config).unwrap_or_else(|e| panic!("{e}"));
    let warmup = Duration::from_secs(5);
    sleep(warmup);
    let (cpu0, wall0) = (cpu_ns(), Instant::now());
    for s in 1..=a.seconds {
        sleep(Duration::from_secs(1));
        if s % 10 == 0 {
            let b = capture.buffer();
            let b = b.lock().unwrap();
            println!(
                "{s:>4} s: buffer {:.1} s / {} MB, RSS {} MB",
                b.buffered() as f64 / SECOND as f64,
                b.bytes() / 1_000_000,
                status_mb("VmRSS:")
            );
        }
        if let Some(e) = capture.error() {
            panic!("capture error: {e}");
        }
    }
    let cpu = (cpu_ns() - cpu0) as f64 / wall0.elapsed().as_nanos() as f64 * 100.0;
    let b = capture.buffer();
    let b = b.lock().unwrap();
    let buffer_mb = b.bytes() / 1_000_000;
    let peak = status_mb("VmHWM:");
    println!("--");
    println!(
        "CPU (one core, after {} s warm-up): {cpu:.1} %",
        warmup.as_secs()
    );
    println!(
        "buffer: {:.1} s, {buffer_mb} MB; video {} packets, keyframes {}",
        b.buffered() as f64 / SECOND as f64,
        b.video().len(),
        b.video().keyframe_count()
    );
    for t in 0..b.audio_tracks() {
        println!("audio {t}: {} packets", b.audio(t).unwrap().len());
    }
    println!(
        "peak RSS {peak} MB = buffer + {} MB",
        peak.saturating_sub(buffer_mb as u64)
    );
    println!("dropped samples: {}", capture.dropped());
    drop(b);
    drop(capture);
    cast.close(Duration::from_secs(2));
}
