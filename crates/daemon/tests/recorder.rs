//! The daemon's real recorder (#48) with test sources: capture → ring
//! buffer → selection → remux → clip file. No portal, no GPU.

#[path = "../../capture/tests/common/mod.rs"]
mod common;

use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Mutex, mpsc};
use std::thread::sleep;
use std::time::{Duration, Instant};

use common::{TempDir, probe};
use furikaerukoto_capture::wake_phrase::{Detector, LoadError};
use furikaerukoto_core::config::{AudioTracks, Codec, Config, EncoderKind, Resolution};
use furikaerukoto_core::naming::{TempId, part_file_name, saving_file_name};
use furikaerukoto_core::recorder::{Recorder, SaveError};
use furikaerukoto_core::source::Source;
use furikaerukoto_core::status::State;
use furikaerukoto_core::wake_phrase::{COOLDOWN, Listening, Phrase};
use furikaerukoto_daemon::recorder::{CaptureRecorder, PickError, Picked, Setup, Sources};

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

fn setup(config: Config, clip_dir: &Path, sources: Sources) -> Setup {
    Setup {
        config,
        clip_dir: clip_dir.to_owned(),
        sources,
        token_file: None,
    }
}

/// A recorder whose every start uses `setup`.
fn recorder_for(setup: Setup) -> CaptureRecorder {
    CaptureRecorder::new(move || Ok(setup.clone()))
}

fn started_with(config: Config, clip_dir: &Path, sources: Sources) -> CaptureRecorder {
    let recorder = recorder_for(setup(config, clip_dir, sources));
    recorder.start_and_wait();
    recorder
}

/// Waits until the recorder is in `state`.
fn wait_for_state(recorder: &CaptureRecorder, state: State) {
    let deadline = Instant::now() + Duration::from_secs(15);
    while recorder.status().status.state() != state {
        assert!(
            Instant::now() < deadline,
            "never reached {state}: {:?}",
            recorder.status()
        );
        sleep(Duration::from_millis(50));
    }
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
    let recorder = CaptureRecorder::new(|| Err("never started".into()));
    let status = recorder.status();
    assert_eq!(status.status.state(), State::Idle);
    assert_eq!(status.buffered_bytes, 0);
    assert_eq!(save(&recorder), Err(SaveError::NotRecording));
}

#[test]
fn separate_tracks_give_a_clip_with_three_titled_tracks() {
    let dir = TempDir::new("daemon-recorder-save");
    let mut config = small_config();
    config.audio.tracks = AudioTracks::Separate;
    let recorder = started(config, dir.path());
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

/// ADR 0022: the last N seconds, from the keyframe before them.
#[test]
fn save_last_writes_only_the_end_of_the_buffer() {
    let dir = TempDir::new("daemon-recorder-save-last");
    let recorder = started(small_config(), dir.path());
    wait_for_buffer(&recorder, 4.0);
    let path = zbus::block_on(recorder.save_last(Duration::from_secs(2))).unwrap();
    let p = probe(&path);
    assert!(p.tracks[0].buffers[0].1, "clip starts on a keyframe");
    let seconds = Duration::from_nanos(p.duration).as_secs_f64();
    assert!((1.9..3.1).contains(&seconds), "{seconds} s");
    assert_eq!(p.tracks.len(), 2);
}

/// The live buffer shows the setup in use and only the tracks that are on.
#[test]
fn live_buffer_reports_the_setup_in_use_while_recording() {
    let dir = TempDir::new("daemon-recorder-live");
    let mut config = small_config();
    config.audio.system = false;
    config.video.framerate = 30;
    let recorder = recorder_for(setup(config, dir.path(), TEST_SOURCES));
    assert_eq!(recorder.live_buffer(), None);
    recorder.start_and_wait();
    wait_for_buffer(&recorder, 1.0);

    let live = recorder.live_buffer().unwrap();
    assert_eq!(live.window, Duration::from_secs(5));
    assert_eq!(live.codec, Codec::Hevc);
    assert_eq!(live.size, Some((320, 180)));
    assert_eq!(live.framerate, 30);
    assert_eq!(live.clip_dir, dir.path());
    let roles: Vec<_> = live.levels.tracks.iter().map(|t| t.0).collect();
    assert_eq!(roles, ["microphone"]);

    recorder.stop();
    assert_eq!(recorder.live_buffer(), None);
}

#[test]
fn by_default_a_clip_has_one_mixed_audio_track() {
    let dir = TempDir::new("daemon-recorder-mixed");
    let recorder = started(small_config(), dir.path());
    wait_for_buffer(&recorder, 2.0);
    let p = probe(&save(&recorder).unwrap());
    let codecs: Vec<String> = p.tracks.iter().map(common::Demuxed::codec).collect();
    assert_eq!(codecs, ["video/x-h265", "audio/mpeg"]);
    assert_eq!(p.tracks[1].title.as_deref(), Some("Mixed"));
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

/// ADR 0023: software mode ignores `codec`, and says which one is in use.
#[test]
fn software_mode_saves_h264_and_reports_it() {
    let dir = TempDir::new("daemon-recorder-software");
    let mut config = small_config();
    config.video.encoder = EncoderKind::Software;
    assert_eq!(config.video.codec, Codec::Hevc);
    let recorder = started(config, dir.path());
    wait_for_buffer(&recorder, 2.0);
    assert_eq!(recorder.live_buffer().unwrap().codec, Codec::H264);
    let p = probe(&save(&recorder).unwrap());
    let codecs: Vec<String> = p.tracks.iter().map(common::Demuxed::codec).collect();
    assert_eq!(codecs, ["video/x-h264", "audio/mpeg"]);
    assert!(p.tracks[0].buffers[0].1, "clip starts on a keyframe");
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
    let mut names = vec![
        "Clip_2026-12-13_10-00-00.mp4".to_owned(),
        ".hidden-other".to_owned(),
    ];
    // A pid can come again, so the dead daemon may have had ours.
    for pid in [1, std::process::id()] {
        let id = TempId { pid, n: 0 };
        let saving = saving_file_name(id);
        names.extend([part_file_name(&saving, id), saving]);
    }
    for name in names {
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
    let recorder = CaptureRecorder::new(|| {
        Err("config.toml: video.framerate (line 2): must be between 1 and 240".into())
    });
    recorder.start_and_wait();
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
        status.status.last_error().contains("start recording again"),
        "LastError must say how to recover (ADR 0014): {}",
        status.status.last_error()
    );
    assert_eq!(save(&recorder), Err(SaveError::NotRecording));
}

/// A start that panics (a bug) ends in `error` with a message, not in
/// `starting` for good, and the next start runs.
#[test]
fn a_start_that_panics_ends_in_error_and_can_be_retried() {
    let calls = std::sync::Arc::new(std::sync::atomic::AtomicUsize::new(0));
    let counted = std::sync::Arc::clone(&calls);
    let recorder = CaptureRecorder::new(move || {
        if counted.fetch_add(1, std::sync::atomic::Ordering::SeqCst) == 0 {
            panic!("setup exploded");
        }
        Err("second start ran".into())
    });
    recorder.start();
    wait_for_state(&recorder, State::Error);
    let error = recorder.status().status.last_error().to_owned();
    assert!(error.contains("setup exploded"), "{error}");
    assert!(error.contains("start recording again"), "{error}");

    recorder.start();
    let deadline = Instant::now() + Duration::from_secs(15);
    while !recorder
        .status()
        .status
        .last_error()
        .starts_with("second start ran")
    {
        assert!(Instant::now() < deadline, "{:?}", recorder.status());
        sleep(Duration::from_millis(50));
    }
}

/// ADR 0014: Stop drops the buffer at once; Start records into a new one.
#[test]
fn stop_drops_the_buffer_and_start_records_again() {
    let dir = TempDir::new("daemon-recorder-stop-start");
    let recorder = started(small_config(), dir.path());
    wait_for_buffer(&recorder, 1.0);

    recorder.stop();
    let status = recorder.status();
    assert_eq!(status.status.state(), State::Idle);
    assert_eq!(status.buffered_bytes, 0);
    assert_eq!(save(&recorder), Err(SaveError::NotRecording));

    recorder.start();
    wait_for_state(&recorder, State::Recording);
    wait_for_buffer(&recorder, 1.0);
    let p = probe(&save(&recorder).unwrap());
    assert_eq!(p.tracks.len(), 2);
}

#[test]
fn start_while_recording_keeps_the_buffer() {
    let dir = TempDir::new("daemon-recorder-start-twice");
    let recorder = started(small_config(), dir.path());
    wait_for_buffer(&recorder, 1.5);
    recorder.start();
    assert_eq!(recorder.status().status.state(), State::Recording);
    assert!(recorder.status().buffered.as_secs_f64() >= 1.5);
}

#[test]
fn stop_while_idle_does_nothing() {
    let recorder = CaptureRecorder::new(|| Err("never started".into()));
    recorder.stop();
    assert_eq!(recorder.status().status.state(), State::Idle);
    assert_eq!(recorder.status().status.last_error(), "");
}

/// The setup (config, clip directory) is read on every start, so a resume
/// picks up a changed `config.toml`.
#[test]
fn every_start_reads_the_setup_again() {
    let dir = TempDir::new("daemon-recorder-reread");
    let calls = std::sync::Arc::new(std::sync::atomic::AtomicUsize::new(0));
    let counted = std::sync::Arc::clone(&calls);
    let s = setup(small_config(), dir.path(), TEST_SOURCES);
    let recorder = CaptureRecorder::new(move || {
        counted.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
        Ok(s.clone())
    });
    recorder.start_and_wait();
    recorder.stop();
    recorder.start_and_wait();
    assert_eq!(calls.load(std::sync::atomic::Ordering::SeqCst), 2);
    assert_eq!(recorder.status().status.state(), State::Recording);
}

/// A Stop while the start still waits (for the portal dialog, here a
/// channel) wins: the capture that comes up afterwards is torn down.
#[test]
fn stop_during_a_start_discards_the_late_capture() {
    let dir = TempDir::new("daemon-recorder-stop-while-starting");
    let s = setup(small_config(), dir.path(), TEST_SOURCES);
    let (go, wait) = std::sync::mpsc::channel::<()>();
    let wait = std::sync::Mutex::new(wait);
    let recorder = CaptureRecorder::new(move || {
        wait.lock().unwrap().recv().unwrap();
        Ok(s.clone())
    });
    recorder.start();
    assert_eq!(recorder.status().status.state(), State::Starting);
    recorder.stop();
    assert_eq!(recorder.status().status.state(), State::Idle);
    go.send(()).unwrap();

    // Long enough for the late capture to come up and buffer something.
    sleep(Duration::from_secs(2));
    let status = recorder.status();
    assert_eq!(status.status.state(), State::Idle);
    assert_eq!(status.buffered_bytes, 0);
    assert_eq!(save(&recorder), Err(SaveError::NotRecording));
}

#[test]
fn start_returns_at_once_and_reaches_recording() {
    let dir = TempDir::new("daemon-recorder-background-start");
    let recorder = recorder_for(setup(small_config(), dir.path(), TEST_SOURCES));
    recorder.start();
    assert_ne!(recorder.status().status.state(), State::Idle);
    wait_for_state(&recorder, State::Recording);
}

#[test]
fn started_hook_runs_after_each_successful_start() {
    let dir = TempDir::new("daemon-recorder-hook");
    let hits = std::sync::Arc::new(std::sync::atomic::AtomicUsize::new(0));
    let counted = std::sync::Arc::clone(&hits);
    let recorder = recorder_for(setup(small_config(), dir.path(), TEST_SOURCES));
    recorder.on_started(move |_registered| {
        counted.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
    });
    recorder.start_and_wait();
    recorder.stop();
    recorder.start_and_wait();
    assert_eq!(hits.load(std::sync::atomic::Ordering::SeqCst), 2);
}

#[test]
fn twenty_pause_resume_cycles() {
    let dir = TempDir::new("daemon-recorder-cycles");
    let recorder = recorder_for(setup(small_config(), dir.path(), TEST_SOURCES));
    for _ in 0..20 {
        recorder.start_and_wait();
        assert_eq!(recorder.status().status.state(), State::Recording);
        recorder.stop_and_wait();
        assert_eq!(recorder.status().status.state(), State::Idle);
    }
}

/// Hears the phrase in everything.
struct Eager;

impl Detector for Eager {
    fn feed(&mut self, _: &[i16]) -> Result<f32, String> {
        Ok(1.0)
    }
    fn reset(&mut self) -> Result<(), String> {
        Ok(())
    }
}

/// Hears nothing, but has a name.
struct Named(&'static str);

impl Detector for Named {
    fn feed(&mut self, _: &[i16]) -> Result<f32, String> {
        Ok(0.0)
    }

    fn reset(&mut self) -> Result<(), String> {
        Ok(())
    }

    fn name(&self) -> String {
        self.0.into()
    }
}

/// A recorder with test sources and an [`Eager`] detector, how often that
/// was made, and how often the phrase was heard.
fn listening(config: Config, clip_dir: &Path) -> (CaptureRecorder, [Arc<AtomicUsize>; 2]) {
    let recorder = recorder_for(setup(config, clip_dir, TEST_SOURCES));
    let (made, heard) = (Arc::<AtomicUsize>::default(), Arc::<AtomicUsize>::default());
    let counts = [Arc::clone(&made), Arc::clone(&heard)];
    recorder.listen_with(
        move |_| {
            made.fetch_add(1, Ordering::SeqCst);
            Ok(Box::new(Eager))
        },
        move || {
            heard.fetch_add(1, Ordering::SeqCst);
        },
    );
    (recorder, counts)
}

fn with_wake_phrase() -> Config {
    let mut config = small_config();
    config.wake_phrase.enabled = true;
    config
}

fn wait_for_wake_phrase(recorder: &CaptureRecorder, want: Listening) {
    let deadline = Instant::now() + Duration::from_secs(10);
    while recorder.status().wake_phrase != want {
        assert!(Instant::now() < deadline, "{:?}", recorder.status());
        sleep(Duration::from_millis(20));
    }
}

fn wait_until(what: &str, done: impl Fn() -> bool) {
    let deadline = Instant::now() + Duration::from_secs(10);
    while !done() {
        assert!(Instant::now() < deadline, "timed out waiting for {what}");
        sleep(Duration::from_millis(20));
    }
}

/// #110: opt-in; without it nothing is loaded.
#[test]
fn the_wake_phrase_is_off_unless_enabled() {
    let dir = TempDir::new("daemon-recorder-wake-off");
    let (recorder, [made, heard]) = listening(small_config(), dir.path());
    recorder.start_and_wait();
    wait_for_buffer(&recorder, 1.0);
    assert_eq!(recorder.status().wake_phrase, Listening::Off);
    assert_eq!(made.load(Ordering::SeqCst), 0);
    assert_eq!(heard.load(Ordering::SeqCst), 0);
}

#[test]
fn the_wake_phrase_is_heard_while_recording_only() {
    let dir = TempDir::new("daemon-recorder-wake-on");
    let (recorder, [made, heard]) = listening(with_wake_phrase(), dir.path());
    assert_eq!(recorder.status().wake_phrase, Listening::Off);
    recorder.start_and_wait();
    wait_for_wake_phrase(&recorder, Listening::Listening);
    // How often depends on how long this takes: once per `COOLDOWN`.
    wait_until("the phrase", || heard.load(Ordering::SeqCst) > 0);

    recorder.stop_and_wait();
    assert_eq!(recorder.status().wake_phrase, Listening::Off);
    let before = heard.load(Ordering::SeqCst);
    // Whoever still listened would hear it again by then.
    sleep(COOLDOWN + Duration::from_millis(500));
    assert_eq!(heard.load(Ordering::SeqCst), before, "heard after the stop");

    recorder.start_and_wait();
    wait_for_wake_phrase(&recorder, Listening::Listening);
    wait_until("it again", || heard.load(Ordering::SeqCst) > before);
    assert_eq!(made.load(Ordering::SeqCst), 2, "once per start");
}

#[test]
fn without_a_microphone_recording_goes_on_and_says_so() {
    let dir = TempDir::new("daemon-recorder-wake-no-mic");
    let mut config = with_wake_phrase();
    config.audio.microphone = false;
    let (recorder, [made, _]) = listening(config, dir.path());
    recorder.start_and_wait();
    let status = recorder.status();
    assert_eq!(status.status.state(), State::Recording);
    assert_eq!(status.wake_phrase, Listening::NoMicrophone);
    assert_eq!(made.load(Ordering::SeqCst), 0);
}

#[test]
fn without_the_model_recording_goes_on_and_says_so() {
    let dir = TempDir::new("daemon-recorder-wake-no-model");
    let recorder = recorder_for(setup(with_wake_phrase(), dir.path(), TEST_SOURCES));
    recorder.listen_with(|_| Err(LoadError::NoModel("gone".into())), || {});
    recorder.start_and_wait();
    wait_for_wake_phrase(&recorder, Listening::NoModel);
    wait_for_buffer(&recorder, 1.0);
    save(&recorder).unwrap();
}

/// ADR 0025: every start asks for the phrase the config names then, and the
/// status says which model listens.
#[test]
fn the_chosen_phrase_is_listened_for_and_reported() {
    let dir = TempDir::new("daemon-recorder-wake-choice");
    let mut config = with_wake_phrase();
    config.wake_phrase.model = Phrase::VideoAufzeichnen;
    let recorder = recorder_for(setup(config, dir.path(), TEST_SOURCES));
    recorder.listen_with(|phrase| Ok(Box::new(Named(phrase.id()))), || {});
    assert_eq!(recorder.status().wake_phrase_model, "");
    recorder.start_and_wait();
    wait_for_wake_phrase(&recorder, Listening::Listening);
    assert_eq!(recorder.status().wake_phrase_model, "video_aufzeichnen");
    recorder.stop_and_wait();
    assert_eq!(recorder.status().wake_phrase_model, "");
}

/// A picker that shows a screen at `x`, as test sources can't.
fn screen_at(x: i32) -> Source {
    Source {
        position: Some((x, 0)),
        size: Some((320, 180)),
        mapping_id: Some(format!("SCREEN-{x}")),
    }
}

/// Answers an open picker.
type Answer = mpsc::Sender<Result<Picked, PickError>>;
/// A running `change_source`.
type Changing = std::thread::JoinHandle<Result<(), String>>;

/// `change_source` on a thread of its own, with a picker the test answers.
fn open_picker(recorder: &CaptureRecorder) -> (Answer, Changing) {
    let (answer, answers) = mpsc::channel();
    let (shown, wait_shown) = mpsc::channel();
    let answers = Mutex::new(answers);
    recorder.pick_with(move || {
        shown.send(()).unwrap();
        answers.lock().unwrap().recv().unwrap()
    });
    let changing = recorder.clone();
    let thread = std::thread::spawn(move || changing.change_source());
    wait_shown.recv_timeout(Duration::from_secs(5)).unwrap();
    (answer, thread)
}

fn picked(x: i32) -> Result<Picked, PickError> {
    Ok(Picked {
        cast: None,
        source: screen_at(x),
    })
}

#[test]
fn a_picked_screen_is_recorded_with_an_empty_buffer() {
    let dir = TempDir::new("daemon-recorder-change");
    let recorder = started(small_config(), dir.path());
    assert_eq!(recorder.status().source, Some(Source::default()));
    wait_for_buffer(&recorder, 3.0);

    let (answer, change) = open_picker(&recorder);
    // Recording goes on while the picker is open, and saves work.
    assert_eq!(recorder.status().status.state(), State::Recording);
    save(&recorder).unwrap();
    assert!(recorder.status().buffered.as_secs_f64() >= 3.0);

    answer.send(picked(1920)).unwrap();
    assert_eq!(change.join().unwrap(), Ok(()));
    let status = recorder.status();
    assert_eq!(status.status.state(), State::Recording);
    assert_eq!(status.source, Some(screen_at(1920)));
    assert!(status.buffered.as_secs_f64() < 2.0, "{status:?}");
    wait_for_buffer(&recorder, 1.0);
    save(&recorder).unwrap();

    recorder.stop();
    assert_eq!(recorder.status().source, None);
}

#[test]
fn a_cancelled_picker_changes_nothing() {
    let dir = TempDir::new("daemon-recorder-change-cancel");
    let recorder = started(small_config(), dir.path());
    wait_for_buffer(&recorder, 2.0);
    let (answer, change) = open_picker(&recorder);
    answer.send(Err(PickError::Cancelled)).unwrap();
    assert_eq!(change.join().unwrap(), Ok(()));
    let status = recorder.status();
    assert_eq!(status.status.state(), State::Recording);
    assert_eq!(status.source, Some(Source::default()));
    assert!(status.buffered.as_secs_f64() >= 2.0, "the buffer survives");
}

#[test]
fn a_picker_that_fails_says_why_and_the_recording_goes_on() {
    let dir = TempDir::new("daemon-recorder-change-fail");
    let recorder = started(small_config(), dir.path());
    recorder.pick_with(|| Err(PickError::Failed("no portal".into())));
    assert_eq!(recorder.change_source(), Err("no portal".into()));
    recorder.pick_with(|| panic!("a bug"));
    assert_eq!(recorder.change_source(), Err("it crashed: a bug".into()));
    assert_eq!(recorder.status().status.state(), State::Recording);
    // Neither left the picker marked as open.
    recorder.pick_with(|| picked(7));
    assert_eq!(recorder.change_source(), Ok(()));
    assert_eq!(recorder.status().source, Some(screen_at(7)));
}

/// The old recording is not given up for one that can't start.
#[test]
fn an_invalid_config_fails_the_change_before_the_picker_shows() {
    let dir = TempDir::new("daemon-recorder-change-config");
    let good = setup(small_config(), dir.path(), TEST_SOURCES);
    let calls = AtomicUsize::new(0);
    let recorder = CaptureRecorder::new(move || match calls.fetch_add(1, Ordering::SeqCst) {
        0 => Ok(good.clone()),
        _ => Err("invalid config".into()),
    });
    recorder.start_and_wait();
    recorder.pick_with(|| panic!("must not show"));
    assert_eq!(recorder.change_source(), Err("invalid config".into()));
    assert_eq!(recorder.status().status.state(), State::Recording);
}

#[test]
fn a_picked_screen_starts_an_idle_recorder() {
    let dir = TempDir::new("daemon-recorder-change-idle");
    let recorder = recorder_for(setup(small_config(), dir.path(), TEST_SOURCES));
    let (answer, change) = open_picker(&recorder);
    assert_eq!(recorder.status().status.state(), State::Idle);
    answer.send(picked(5)).unwrap();
    change.join().unwrap().unwrap();
    assert_eq!(recorder.status().status.state(), State::Recording);
    assert_eq!(recorder.status().source, Some(screen_at(5)));
}

#[test]
fn a_stop_while_the_picker_is_open_wins() {
    let dir = TempDir::new("daemon-recorder-change-stop");
    let recorder = started(small_config(), dir.path());
    let (answer, change) = open_picker(&recorder);
    recorder.stop();
    answer.send(picked(1920)).unwrap();
    assert_eq!(change.join().unwrap(), Ok(()));
    let status = recorder.status();
    assert_eq!(status.status.state(), State::Idle);
    assert_eq!(status.source, None);
}
