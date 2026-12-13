//! A live capture from test sources, snapshotted and saved (#48): the path
//! the daemon takes from the ring buffer to a clip file.

mod common;

use std::thread::sleep;
use std::time::Duration;

use common::{TempDir, probe};
use furikaerukoto_capture::pipeline::{AudioRole, AudioSource, Encoder, PipelineSpec, VideoSource};
use furikaerukoto_capture::remux::save_clip;
use furikaerukoto_capture::session::{Capture, SnapshotError};
use furikaerukoto_core::packet::SECOND;
use furikaerukoto_core::replay::ReplayConfig;

fn spec(encoder: Encoder, audio: &[AudioRole]) -> PipelineSpec {
    PipelineSpec {
        video: VideoSource::Test {
            width: 320,
            height: 180,
            frames: None,
        },
        encoder,
        fps: 60,
        gop_frames: 60,
        bitrate_kbps: 1000,
        scale: None,
        audio: audio
            .iter()
            .map(|&role| AudioSource::Test { freq: 440, role })
            .collect(),
    }
}

fn config(window_seconds: u64) -> ReplayConfig {
    ReplayConfig {
        window: window_seconds * SECOND,
        memory_cap: usize::MAX,
    }
}

#[test]
fn snapshot_saves_as_a_clip_with_titled_tracks() {
    let capture = Capture::start(
        spec(Encoder::X265, &[AudioRole::System, AudioRole::Microphone]),
        config(2),
    )
    .unwrap();
    sleep(Duration::from_millis(3500));
    assert_eq!(capture.error(), None);

    let now = capture.running_time().unwrap();
    let clip = capture.snapshot(now).unwrap();
    assert!(clip.video.packets[0].keyframe);
    assert_eq!(clip.start, clip.video.packets[0].pts);
    // Window 2 s: from the keyframe at or before now − 2 s.
    let span = clip.video.packets.last().unwrap().end() - clip.start;
    assert!((2 * SECOND..3 * SECOND).contains(&span), "{span} ns");
    let system = clip.system.as_ref().expect("system track");
    let mic = clip.microphone.as_ref().expect("microphone track");
    assert!(system.packets.len() > 50 && mic.packets.len() > 50);

    let dir = TempDir::new("session-snapshot");
    let path = dir.path().join("clip.mp4");
    save_clip(clip, &path).unwrap();
    let p = probe(&path);
    let codecs: Vec<String> = p.tracks.iter().map(common::Demuxed::codec).collect();
    assert_eq!(codecs, ["video/x-h265", "audio/mpeg", "audio/mpeg"]);
    let titles: Vec<Option<&str>> = p.tracks.iter().map(|t| t.title.as_deref()).collect();
    assert_eq!(titles[1..], [Some("System"), Some("Microphone")]);
}

#[test]
fn snapshot_maps_a_lone_microphone_to_its_track() {
    let capture = Capture::start(
        spec(Encoder::OpenH264, &[AudioRole::Microphone]),
        config(60),
    )
    .unwrap();
    sleep(Duration::from_millis(1500));
    let clip = capture.snapshot(capture.running_time().unwrap()).unwrap();
    assert!(clip.system.is_none());
    assert!(!clip.microphone.unwrap().packets.is_empty());
    let caps = clip.video.caps.structure(0).unwrap().name().to_string();
    assert_eq!(caps, "video/x-h264");
}

#[test]
fn snapshot_without_video_fails() {
    let capture = Capture::start(spec(Encoder::X265, &[]), config(60)).unwrap();
    assert_eq!(capture.snapshot(0).unwrap_err(), SnapshotError::NoVideo);
}
