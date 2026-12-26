//! Listening to the microphone of a live capture from test sources (#110).
//! The detectors are stand-ins: the real model is not in the repository.

mod common;

use std::mem::ManuallyDrop;
use std::path::Path;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};
use std::thread::sleep;
use std::time::{Duration, Instant};

use common::TempDir;
use furikaerukoto_capture::pipeline::{AudioRole, AudioSource, Encoder, PipelineSpec, VideoSource};
use furikaerukoto_capture::session::Capture;
use furikaerukoto_capture::wake_phrase::{Detector, Listener, LoadError, find, load};
use furikaerukoto_core::packet::SECOND;
use furikaerukoto_core::replay::ReplayConfig;
use furikaerukoto_core::wake_phrase::{Listening, Phrase};

const SYSTEM_HZ: u32 = 440;
const MICROPHONE_HZ: u32 = 1000;

fn capture(mix: bool, microphone: bool) -> Capture {
    let mut audio = vec![AudioSource::Test {
        freq: SYSTEM_HZ,
        role: AudioRole::System,
    }];
    if microphone {
        audio.push(AudioSource::Test {
            freq: MICROPHONE_HZ,
            role: AudioRole::Microphone,
        });
    }
    let spec = PipelineSpec {
        video: VideoSource::Test {
            width: 320,
            height: 180,
            frames: None,
        },
        encoder: Encoder::X265,
        fps: 60,
        gop_frames: 60,
        bitrate_kbps: 1000,
        scale: None,
        audio,
        mix,
    };
    let config = ReplayConfig {
        window: 30 * SECOND,
        memory_cap: usize::MAX,
    };
    Capture::start(spec, config).unwrap()
}

/// A detector made of a function from samples to a score.
struct Fake<F>(F);

impl<F: FnMut(&[i16]) -> Result<f32, String>> Detector for Fake<F> {
    fn feed(&mut self, samples: &[i16]) -> Result<f32, String> {
        self.0(samples)
    }
    fn reset(&mut self) -> Result<(), String> {
        Ok(())
    }
}

fn fake(
    f: impl FnMut(&[i16]) -> Result<f32, String> + Send + 'static,
) -> impl FnOnce() -> Result<Box<dyn Detector>, LoadError> + Send + 'static {
    move || Ok(Box::new(Fake(f)))
}

fn wait_for(what: &str, mut done: impl FnMut() -> bool) {
    let deadline = Instant::now() + Duration::from_secs(30);
    while !done() {
        assert!(Instant::now() < deadline, "timed out waiting for {what}");
        sleep(Duration::from_millis(20));
    }
}

fn wait_for_state(listener: &Listener, state: Listening) {
    wait_for(&state.to_string(), || listener.state() == state);
}

/// Frequency of a sine from its rising zero crossings.
#[allow(clippy::cast_precision_loss)]
fn frequency(samples: &[i16]) -> f64 {
    let rising = samples.windows(2).filter(|w| w[0] < 0 && w[1] >= 0);
    rising.count() as f64 * 48_000.0 / samples.len() as f64
}

fn hears_only_the_microphone(mix: bool) {
    let capture = capture(mix, true);
    let heard = Arc::new(Mutex::new(Vec::new()));
    let sink = Arc::clone(&heard);
    let detector = fake(move |samples| {
        sink.lock().unwrap().extend_from_slice(samples);
        Ok(0.0)
    });
    let listener = capture.listen(detector, || {}).unwrap();
    wait_for("a second of audio", || heard.lock().unwrap().len() > 48_000);
    assert_eq!(listener.state(), Listening::Listening);
    let hz = frequency(&heard.lock().unwrap());
    assert!((hz - f64::from(MICROPHONE_HZ)).abs() < 10.0, "{hz} Hz");
}

#[test]
fn a_mixed_capture_is_heard_before_the_mixer() {
    hears_only_the_microphone(true);
}

#[test]
fn with_separate_tracks_only_the_microphone_is_heard() {
    hears_only_the_microphone(false);
}

#[test]
fn without_a_microphone_nothing_listens() {
    let listener = capture(true, false).listen(fake(|_| Ok(1.0)), || {});
    assert!(listener.is_none());
}

#[test]
fn a_phrase_is_reported_once_per_utterance() {
    let capture = capture(true, true);
    let phrases = Arc::new(AtomicUsize::new(0));
    let count = Arc::clone(&phrases);
    // Sure about every single piece: one long utterance.
    let _listener = capture.listen(fake(|_| Ok(1.0)), move || {
        count.fetch_add(1, Ordering::SeqCst);
    });
    wait_for("the phrase", || phrases.load(Ordering::SeqCst) == 1);
    sleep(Duration::from_millis(1000));
    assert_eq!(phrases.load(Ordering::SeqCst), 1);
}

fn hanging_detector_costs_nothing(mix: bool) {
    // Not dropped by a failure: a pipeline the detector blocks can't stop.
    let capture = ManuallyDrop::new(capture(mix, true));
    let hang = fake(|_| {
        sleep(Duration::from_secs(3600));
        Ok(0.0)
    });
    let _listener = capture.listen(hang, || {}).unwrap();
    // What is recorded while the detector hangs, by timestamps: a busy
    // machine starts the tracks and encodes them late.
    let recorded = |from| {
        let b = capture.buffer();
        let b = b.lock().unwrap();
        let audio = (0..b.audio_tracks()).map(|t| b.audio(t).unwrap());
        std::iter::once(b.video())
            .chain(audio)
            .map(|stream| {
                let packets = stream.packets().map(|p| (p.pts, p.end()));
                packets.filter(move |p| p.1 > from).collect::<Vec<_>>()
            })
            .collect::<Vec<_>>()
    };
    wait_for("every track", || recorded(0).iter().all(|r| !r.is_empty()));
    let from = capture.running_time().unwrap();
    // Longer than the queue lasts.
    let to = from + 4 * SECOND;
    wait_for("the next seconds of every track", || {
        recorded(from)
            .iter()
            .all(|r| r.last().is_some_and(|p| p.1 >= to))
    });
    assert_eq!(capture.error(), None);
    assert!(capture.lost_audio().is_empty());
    assert_eq!(capture.dropped(), 0);
    let tracks = recorded(from);
    assert_eq!(tracks.len(), if mix { 2 } else { 3 });
    for packets in tracks {
        assert!(packets[0].0 <= from, "nothing at {from}");
        for pair in packets.windows(2) {
            let gap = pair[1].0.abs_diff(pair[0].1);
            assert!(gap < SECOND / 1000, "gap of {gap} ns at {}", pair[1].0);
        }
    }
    drop(ManuallyDrop::into_inner(capture));
}

#[test]
fn a_detector_that_hangs_costs_the_recording_nothing() {
    hanging_detector_costs_nothing(true);
}

/// The microphone's own track shows what a mix would hide.
#[test]
fn a_detector_that_hangs_costs_the_microphone_nothing() {
    hanging_detector_costs_nothing(false);
}

#[test]
fn a_detector_that_fails_ends_only_the_listening() {
    let capture = capture(true, true);
    let failing = capture.listen(fake(|_| Err("no idea".into())), || {});
    wait_for_state(&failing.unwrap(), Listening::Failed);
    let crashing = capture.listen(fake(|_| panic!("a bug")), || {});
    wait_for_state(&crashing.unwrap(), Listening::Failed);
    let missing = capture.listen(|| Err(LoadError::NoModel("gone".into())), || {});
    wait_for_state(&missing.unwrap(), Listening::NoModel);
    sleep(Duration::from_millis(300));
    assert_eq!(capture.error(), None);
    assert!(capture.lost_audio().is_empty());
}

#[test]
fn listening_ends_with_the_capture() {
    let capture = capture(true, true);
    let listener = capture.listen(fake(|_| Ok(0.0)), || {}).unwrap();
    wait_for_state(&listener, Listening::Listening);
    assert!(!listener.wait_ended(Duration::ZERO));
    drop(capture);
    assert!(listener.wait_ended(Duration::from_secs(5)));
    assert_eq!(listener.state(), Listening::Off);
}

/// `abc` and its SHA-256.
const ABC: &str = "ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad";

fn no_model(dir: &Path, phrase: Phrase) -> String {
    match load(dir, phrase) {
        Err(LoadError::NoModel(reason)) => reason,
        Err(other) => panic!("{other:?}"),
        Ok(_) => panic!("loaded"),
    }
}

#[test]
fn only_the_real_model_is_loaded() {
    let dir = TempDir::new("wake-phrase");
    let missing = dir.path().join("nowhere");
    for path in [dir.path(), &missing] {
        assert!(no_model(path, Phrase::HeyJarvis).contains("not downloaded"));
    }
    std::fs::write(dir.path().join("hey_jarvis.onnx"), b"something else").unwrap();
    assert!(no_model(dir.path(), Phrase::HeyJarvis).contains("checksum"));
}

/// ADR 0025: another phrase's model is never used instead.
#[test]
fn only_the_chosen_phrase_is_loaded() {
    let dir = TempDir::new("wake-phrase-other");
    let name = format!("video_aufzeichnen-0.0.1-{ABC}.onnx");
    std::fs::write(dir.path().join(name), b"abc").unwrap();
    assert!(no_model(dir.path(), Phrase::HeyClipThat).contains("not downloaded"));
    let (found, bytes) = find(dir.path(), Phrase::VideoAufzeichnen).unwrap();
    assert_eq!(found.name(), "video_aufzeichnen-0.0.1");
    assert_eq!(bytes, b"abc");
    // The right file, but no model.
    assert!(matches!(
        load(dir.path(), Phrase::VideoAufzeichnen),
        Err(LoadError::Failed(_))
    ));
}

#[test]
fn the_newest_undamaged_model_is_found() {
    let dir = TempDir::new("wake-phrase-newest");
    for (version, content) in [("0.0.2", "abc"), ("0.0.9", "abc"), ("0.0.10", "damaged")] {
        let name = format!("hey_clip_that-{version}-{ABC}.onnx");
        std::fs::write(dir.path().join(name), content).unwrap();
    }
    let (found, _) = find(dir.path(), Phrase::HeyClipThat).unwrap();
    assert_eq!(found.name(), "hey_clip_that-0.0.9");
}
