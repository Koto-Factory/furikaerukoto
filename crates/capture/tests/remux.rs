//! Remux to MP4 (#10), end to end with real encoded packets.

mod common;

use common::{FPS, TempDir, audio, probe, video};
use furikaerukoto_capture::gst;
use furikaerukoto_capture::remux::{Clip, GstPacket, Track, save_clip};
use furikaerukoto_core::packet::{Nanos, SECOND};

const MS: Nanos = 1_000_000;

/// 2.5 s of video (keyframes at 0, 1, 2 s) and two audio tracks with their
/// own offsets, cut like a selection would: from the keyframe at 1 s, audio
/// from the first packet at or after it.
fn clip() -> Clip {
    let video = video(FPS * 5 / 2);
    let start = video.packets[usize::try_from(FPS).unwrap()].pts;
    assert_eq!(start, SECOND);
    let cut = |t: Track| Track {
        packets: t.packets.into_iter().filter(|p| p.pts >= start).collect(),
        ..t
    };
    Clip {
        start,
        video: cut(video),
        system: Some(cut(audio(120, 5 * MS))),
        microphone: Some(cut(audio(120, 12 * MS))),
    }
}

fn tracks(clip: &Clip) -> Vec<&Track> {
    [
        Some(&clip.video),
        clip.system.as_ref(),
        clip.microphone.as_ref(),
    ]
    .into_iter()
    .flatten()
    .collect()
}

fn bytes(p: &GstPacket) -> Vec<u8> {
    p.payload.0.map_readable().unwrap().to_vec()
}

#[test]
fn writes_three_tracks_with_codecs_titles_and_duration() {
    let dir = TempDir::new("tracks");
    let path = dir.path().join("clip.mp4");
    let clip = clip();
    let end = tracks(&clip)
        .iter()
        .map(|t| t.packets.last().unwrap().end())
        .max()
        .unwrap();
    let expected = end - clip.start;

    let saved = save_clip(clip, &path).unwrap();

    assert_eq!(saved.path, path);
    assert_eq!(saved.bytes, std::fs::metadata(&path).unwrap().len());
    assert_eq!(dir.entries(), ["clip.mp4"]);
    let probe = probe(&path);
    let codecs: Vec<String> = probe.tracks.iter().map(common::Demuxed::codec).collect();
    assert_eq!(codecs, ["video/x-h265", "audio/mpeg", "audio/mpeg"]);
    let titles: Vec<Option<&str>> = probe.tracks.iter().map(|t| t.title.as_deref()).collect();
    assert_eq!(titles[1..], [Some("System"), Some("Microphone")]);
    assert!(
        probe.duration.abs_diff(expected) < MS,
        "duration {} ns, expected {expected} ns",
        probe.duration
    );
}

#[test]
fn passes_payloads_through_and_rebases_timestamps_to_the_clip_start() {
    let dir = TempDir::new("payloads");
    let path = dir.path().join("clip.mp4");
    let clip = clip();
    let expected: Vec<Vec<(Nanos, bool, Vec<u8>)>> = tracks(&clip)
        .iter()
        .map(|t| {
            t.packets
                .iter()
                .map(|p| (p.pts - clip.start, p.keyframe, bytes(p)))
                .collect()
        })
        .collect();

    save_clip(clip, &path).unwrap();

    let probe = probe(&path);
    assert_eq!(probe.tracks.len(), expected.len());
    for (i, (got, want)) in probe.tracks.iter().zip(&expected).enumerate() {
        assert_eq!(got.buffers.len(), want.len(), "track {i}: packet count");
        for (j, ((g_pts, g_key, g_bytes), (w_pts, w_key, w_bytes))) in
            got.buffers.iter().zip(want).enumerate()
        {
            // MP4 stores times in track timescale units: allow rounding.
            assert!(
                g_pts.abs_diff(*w_pts) < 100_000,
                "track {i} packet {j}: pts {g_pts} vs {w_pts}"
            );
            assert_eq!(g_key, w_key, "track {i} packet {j}: keyframe");
            assert!(g_bytes == w_bytes, "track {i} packet {j}: bytes differ");
        }
    }
    // Video starts at 0; audio keeps its offset to video (5 ms and 12 ms
    // plus the first AAC frame boundary after 1 s).
    assert_eq!(probe.tracks[0].buffers[0].0, 0);
    assert!(probe.tracks[1].buffers[0].0 > 5 * MS);
    assert!(probe.tracks[2].buffers[0].0 > 12 * MS);
}

#[test]
fn overwrites_raw_buffer_timestamps() {
    // The encoder's raw PTS is 1000 h ahead of running time (ADR 0004); only
    // the packet's PTS may count.
    let dir = TempDir::new("raw-pts");
    let path = dir.path().join("clip.mp4");
    let mut clip = clip();
    clip.system = None;
    clip.microphone = None;
    let raw = gst::ClockTime::from_seconds(3_600_000);
    for p in &mut clip.video.packets {
        let b = p.payload.0.make_mut();
        b.set_pts(raw + gst::ClockTime::from_nseconds(p.pts));
        b.set_dts(raw + gst::ClockTime::from_nseconds(p.pts));
    }

    save_clip(clip, &path).unwrap();

    let probe = probe(&path);
    assert_eq!(probe.tracks.len(), 1);
    assert_eq!(probe.tracks[0].buffers[0].0, 0);
    assert!(probe.duration < 2 * SECOND);
}
