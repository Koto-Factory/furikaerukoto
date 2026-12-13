//! The daemon's real recorder (#48) with test sources: capture → ring
//! buffer → selection → remux → clip file. No portal, no GPU.

#[path = "../../capture/tests/common/mod.rs"]
mod common;

use std::path::{Path, PathBuf};
use std::thread::sleep;
use std::time::{Duration, Instant};

use common::{TempDir, probe};
use furikaerukoto_core::config::{Codec, Config, Resolution};
use furikaerukoto_core::recorder::{Recorder, SaveError};
use furikaerukoto_core::status::State;
use furikaerukoto_daemon::recorder::{CaptureRecorder, Setup, Sources};

const TEST_SOURCES: Sources = Sources::Test {
    width: 320,
    height: 180,
    frames: None,
};

fn small_config() -> Config {
    let mut config = Config::default();
    config.buffer.seconds = 5;
    config.video.bitrate_kbps = 1000;
    config
}

fn started(config: Config, clip_dir: &Path) -> CaptureRecorder {
    started_with(config, clip_dir, TEST_SOURCES)
}

fn started_with(config: Config, clip_dir: &Path, sources: Sources) -> CaptureRecorder {
    let recorder = CaptureRecorder::new();
    recorder.start(Setup {
        config,
        clip_dir: clip_dir.to_owned(),
        sources,
        token_file: None,
    });
    recorder
}

/// Waits until the buffer holds at least `seconds`.
fn wait_for_buffer(recorder: &CaptureRecorder, seconds: f64) {
    let deadline = Instant::now() + Duration::from_secs(15);
    while recorder.status().buffered.as_secs_f64() < seconds {
        assert_eq!(recorder.status().status.state(), State::Recording);
        assert!(
            Instant::now() < deadline,
            "buffer never reached {seconds} s"
        );
        sleep(Duration::from_millis(100));
    }
}

fn save(recorder: &CaptureRecorder) -> Result<PathBuf, SaveError> {
    zbus::block_on(recorder.save())
}

#[test]
fn new_recorder_is_idle_and_cannot_save() {
    let recorder = CaptureRecorder::new();
    let status = recorder.status();
    assert_eq!(status.status.state(), State::Idle);
    assert_eq!(status.buffered_bytes, 0);
    assert_eq!(save(&recorder), Err(SaveError::NotRecording));
}

#[test]
fn records_and_saves_a_clip_with_three_titled_tracks() {
    let dir = TempDir::new("daemon-recorder-save");
    let recorder = started(small_config(), dir.path());
    let status = recorder.status();
    assert_eq!(status.status.state(), State::Recording, "{status:?}");
    assert_eq!(status.status.last_error(), "");

    wait_for_buffer(&recorder, 2.0);
    assert!(recorder.status().buffered_bytes > 0);
    let path = save(&recorder).unwrap();

    assert_eq!(path.parent(), Some(dir.path()));
    let name = path.file_name().unwrap().to_string_lossy().into_owned();
    assert!(
        name.starts_with("Clip_") && name.ends_with(".mp4"),
        "{name}"
    );
    // Only the clip: no temporary files left behind.
    assert_eq!(dir.entries(), [name]);
    let p = probe(&path);
    let codecs: Vec<String> = p.tracks.iter().map(common::Demuxed::codec).collect();
    assert_eq!(codecs, ["video/x-h265", "audio/mpeg", "audio/mpeg"]);
    let titles: Vec<Option<&str>> = p.tracks.iter().map(|t| t.title.as_deref()).collect();
    assert_eq!(titles[1..], [Some("System"), Some("Microphone")]);
    assert!(p.tracks[0].buffers[0].1, "clip starts on a keyframe");
    assert!(
        p.duration >= 2_000_000_000 - 50_000_000,
        "{} ns",
        p.duration
    );
    // Still recording after a save.
    assert_eq!(recorder.status().status.state(), State::Recording);
}

#[test]
fn config_picks_codec_size_and_audio_tracks() {
    let dir = TempDir::new("daemon-recorder-config");
    let mut config = small_config();
    config.video.codec = Codec::H264;
    config.video.resolution = Resolution::Scaled {
        width: 160,
        height: 90,
    };
    config.video.framerate = 30;
    config.audio.system = false;
    let recorder = started(config, dir.path());
    wait_for_buffer(&recorder, 1.0);

    let p = probe(&save(&recorder).unwrap());
    let codecs: Vec<String> = p.tracks.iter().map(common::Demuxed::codec).collect();
    assert_eq!(codecs, ["video/x-h264", "audio/mpeg"]);
    assert_eq!(p.tracks[1].title.as_deref(), Some("Microphone"));
    let caps = p.tracks[0].caps.as_ref().unwrap();
    let s = caps.structure(0).unwrap();
    assert_eq!(s.get::<i32>("width").unwrap(), 160);
    assert_eq!(s.get::<i32>("height").unwrap(), 90);
    // 30 fps: frames 1/30 s apart.
    let pts: Vec<u64> = p.tracks[0].buffers.iter().map(|b| b.0).take(3).collect();
    assert_eq!(pts[1] - pts[0], 1_000_000_000 / 30);
}

#[test]
fn no_audio_gives_a_video_only_clip() {
    let dir = TempDir::new("daemon-recorder-no-audio");
    let mut config = small_config();
    config.audio.system = false;
    config.audio.microphone = false;
    let recorder = started(config, dir.path());
    wait_for_buffer(&recorder, 1.0);
    let p = probe(&save(&recorder).unwrap());
    assert_eq!(p.tracks.len(), 1);
}

#[test]
fn concurrent_saves_get_their_own_files() {
    let dir = TempDir::new("daemon-recorder-concurrent");
    let recorder = std::sync::Arc::new(started(small_config(), dir.path()));
    wait_for_buffer(&recorder, 1.0);
    let threads: Vec<_> = (0..3)
        .map(|_| {
            let r = std::sync::Arc::clone(&recorder);
            std::thread::spawn(move || save(&r))
        })
        .collect();
    let mut paths: Vec<PathBuf> = threads
        .into_iter()
        .map(|t| t.join().unwrap().unwrap())
        .collect();
    paths.sort();
    paths.dedup();
    assert_eq!(paths.len(), 3);
    assert_eq!(dir.entries().len(), 3);
}

#[test]
fn capture_that_dies_puts_the_recorder_in_error() {
    let dir = TempDir::new("daemon-recorder-dies");
    let recorder = started_with(
        small_config(),
        dir.path(),
        Sources::Test {
            width: 320,
            height: 180,
            frames: Some(30),
        },
    );
    let deadline = Instant::now() + Duration::from_secs(10);
    while recorder.status().status.state() != State::Error {
        assert!(Instant::now() < deadline, "never went to error");
        sleep(Duration::from_millis(100));
    }
    let status = recorder.status();
    assert!(
        status
            .status
            .last_error()
            .starts_with("capture failed: the capture stream ended"),
        "{}",
        status.status.last_error()
    );
    assert_eq!(status.buffered_bytes, 0, "the dead buffer is dropped");
    assert_eq!(save(&recorder), Err(SaveError::NotRecording));
}

#[test]
fn leftovers_of_interrupted_saves_are_removed_at_start() {
    let dir = TempDir::new("daemon-recorder-leftovers");
    for name in [
        ".saving-1-0.mp4",
        "..saving-1-0.mp4.1-0.part",
        "Clip_2026-12-13_10-00-00.mp4",
        ".hidden-other",
    ] {
        std::fs::write(dir.path().join(name), "x").unwrap();
    }
    let _recorder = started(small_config(), dir.path());
    assert_eq!(
        dir.entries(),
        [".hidden-other", "Clip_2026-12-13_10-00-00.mp4"]
    );
}

#[test]
fn missing_clip_dir_is_created() {
    let root = TempDir::new("daemon-recorder-mkdir");
    let dir = root.path().join("Videos/Clips");
    let recorder = started(small_config(), &dir);
    wait_for_buffer(&recorder, 1.0);
    let path = save(&recorder).unwrap();
    assert_eq!(path.parent(), Some(dir.as_path()));
}

#[test]
fn unusable_clip_dir_fails_the_save_but_keeps_recording() {
    let root = TempDir::new("daemon-recorder-bad-dir");
    let dir = root.path().join("Clips");
    std::fs::write(&dir, "a file where the directory should be").unwrap();
    let recorder = started(small_config(), &dir);
    wait_for_buffer(&recorder, 1.0);
    match save(&recorder) {
        Err(SaveError::Failed(reason)) => {
            assert!(reason.contains(&dir.display().to_string()), "{reason}");
        }
        other => panic!("expected a failed save, got {other:?}"),
    }
    assert_eq!(recorder.status().status.state(), State::Recording);
}

#[test]
fn failed_start_reports_error_and_how_to_recover() {
    let recorder = CaptureRecorder::new();
    recorder.fail_start("config.toml: video.framerate (line 2): must be between 1 and 240");
    let status = recorder.status();
    assert_eq!(status.status.state(), State::Error);
    assert!(
        status
            .status
            .last_error()
            .starts_with("config.toml: video.framerate (line 2)"),
        "{}",
        status.status.last_error()
    );
    assert!(
        status.status.last_error().contains("restart"),
        "LastError must say how to recover (ADR 0006): {}",
        status.status.last_error()
    );
    assert_eq!(save(&recorder), Err(SaveError::NotRecording));
}
