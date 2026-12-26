//! The real recorder (#48): portal → capture pipeline → ring buffer, and
//! saves through clip selection, remux and [`publish_clip`].
//!
//! Capture starts at launch (ADR 0006) and can be stopped and started again
//! (ADR 0014): every start reads the setup again (config, clip directory)
//! and opens a new screen cast. Another screen can be picked while the old
//! one is still recorded (ADR 0029). A failure leaves the recorder in `error`
//! with the reason until the next start.

use std::future::{Future, poll_fn};
use std::os::fd::AsRawFd;
use std::panic::AssertUnwindSafe;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Condvar, Mutex, MutexGuard, PoisonError};
use std::task::{Poll, Waker};
use std::time::{Duration, Instant};

use furikaerukoto_capture::audio_devices;
use furikaerukoto_capture::pipeline::{AudioRole, AudioSource, Encoder, PipelineSpec, VideoSource};
use furikaerukoto_capture::portal::{self, PortalError, ScreenCast};
use furikaerukoto_capture::remux::{self, Clip};
use furikaerukoto_capture::session::{Capture, Stream};
use furikaerukoto_capture::wake_phrase::{Detector, Listener, LoadError};
use furikaerukoto_core::audio_plan::{self, AudioPlan};
use furikaerukoto_core::config::{
    AudioConfig, AudioTracks, Codec, Config, EncoderKind, Resolution,
};
use furikaerukoto_core::lifecycle::{Change, Lifecycle, Ticket};
use furikaerukoto_core::naming::{LocalDateTime, TempId, parse_saving_file_name, saving_file_name};
use furikaerukoto_core::recorder::{LiveBuffer, Recorder, RecorderStatus, SaveError};
use furikaerukoto_core::source::Source;
use furikaerukoto_core::status::{State, Status};
use furikaerukoto_core::wake_phrase::{Listening, Phrase};

use crate::clip_files::{local_now, prepare_clip_dir, publish_clip};
use crate::token;

/// Appended to every failure: how to try again (ADR 0014).
pub const RESTART_HINT: &str = "start recording again to retry";

/// How long a teardown waits for the wake phrase detector to end.
const LISTENER_END: Duration = Duration::from_secs(1);

/// GOP length in seconds (ADR 0002 default; not configurable yet).
const GOP_SECONDS: u32 = 1;

/// Where audio and video come from.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Sources {
    /// The `ScreenCast` portal (one monitor) and the default `PipeWire` sink
    /// monitor and source, encoded as configured. Production.
    Desktop,
    /// Test patterns and sine tones, encoded in software. Tests and CI.
    Test {
        /// Width of the test video.
        width: u32,
        /// Height of the test video.
        height: u32,
        /// End the stream after this many frames (tests of a dying
        /// capture); `None` runs forever.
        frames: Option<u32>,
    },
}

/// Everything a start needs; read again for every start.
#[derive(Debug, Clone)]
pub struct Setup {
    /// The validated configuration.
    pub config: Config,
    /// Where clips go (already resolved, may not exist yet).
    pub clip_dir: PathBuf,
    /// Real or test sources.
    pub sources: Sources,
    /// Where the `ScreenCast` restore token is kept (#14); `None` asks every
    /// time. Only used with [`Sources::Desktop`].
    pub token_file: Option<PathBuf>,
}

/// The pipeline for `config` with `video` as input. A test video source
/// gets software encoders and test tones; a `PipeWire` one the configured
/// encoder and the default `PipeWire` devices.
#[must_use]
pub fn pipeline_spec(config: &Config, video: VideoSource) -> PipelineSpec {
    let test = matches!(video, VideoSource::Test { .. });
    let encoder = match (config.video.codec, test) {
        // Always H.264 (ADR 0023).
        _ if config.video.encoder == EncoderKind::Software => Encoder::X264,
        (Codec::Hevc, false) => Encoder::VaH265,
        (Codec::H264, false) => Encoder::VaH264,
        (Codec::Hevc, true) => Encoder::X265,
        (Codec::H264, true) => Encoder::OpenH264,
    };
    let mut audio = Vec::new();
    for (enabled, source, freq) in [
        (config.audio.system, AudioSource::SystemMonitor, 440),
        (config.audio.microphone, AudioSource::Microphone, 880),
    ] {
        if enabled {
            let role = source.role();
            audio.push(if test {
                AudioSource::Test { freq, role }
            } else {
                source
            });
        }
    }
    PipelineSpec {
        video,
        encoder,
        fps: config.video.framerate,
        gop_frames: config.video.framerate * GOP_SECONDS,
        bitrate_kbps: config.video.bitrate_kbps,
        scale: match config.video.resolution {
            Resolution::Native => None,
            Resolution::Scaled { width, height } => Some((width, height)),
        },
        audio,
        mix: config.audio.tracks == AudioTracks::Mixed,
    }
}

/// Reads the setup for one start; an `Err` is the reason the start fails.
type SetupFn = dyn Fn() -> Result<Setup, String> + Send + Sync;
/// Runs after every successful start, with the portal registration (none
/// with test sources).
type StartedFn = dyn Fn(Option<portal::Registered>) + Send + Sync;

/// A screen the user picked (ADR 0029).
pub struct Picked {
    /// Its open screen cast; none with test sources.
    pub cast: Option<ScreenCast>,
    /// What it shows.
    pub source: Source,
}

/// Why no screen was picked.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum PickError {
    /// The user closed the picker.
    Cancelled,
    /// The picker could not be shown, and why.
    Failed(String),
}

/// Shows the picker and waits for the user.
type PickFn = dyn Fn() -> Result<Picked, PickError> + Send + Sync;

/// The portal's picker. Without a restore token it always shows.
fn pick_with_portal() -> Result<Picked, PickError> {
    match portal::open_screencast(None) {
        Ok(cast) => Ok(Picked {
            source: cast.source.clone(),
            cast: Some(cast),
        }),
        Err(PortalError::Cancelled) => Err(PickError::Cancelled),
        Err(e) => Err(PickError::Failed(e.to_string())),
    }
}

/// Makes a detector for one start.
type MakeDetector = dyn Fn(Phrase) -> Result<Box<dyn Detector>, LoadError> + Send + Sync;

/// See [`CaptureRecorder::listen_with`].
#[derive(Clone)]
struct WakeHooks {
    make: Arc<MakeDetector>,
    on_phrase: Arc<dyn Fn() + Send + Sync>,
}

/// The recorder the daemon serves. Cheap to clone; clones share state.
#[derive(Clone)]
pub struct CaptureRecorder {
    shared: Arc<Shared>,
}

struct Shared {
    inner: Mutex<Inner>,
    /// Serialises saves, so two never race for a clip name or the disk.
    saves: Arc<Mutex<()>>,
    pending: Arc<PendingSaves>,
    /// The number of the next save, for its temporary file.
    next_save: AtomicU64,
    setup: Box<SetupFn>,
    started: Mutex<Option<Arc<StartedFn>>>,
    wake: Mutex<Option<WakeHooks>>,
    pick: Mutex<Arc<PickFn>>,
}

/// Counts the saves that are running or waiting for their turn (#163).
#[derive(Default)]
struct PendingSaves {
    count: Mutex<usize>,
    finished: Condvar,
}

/// One save in [`PendingSaves`], until it is dropped.
struct PendingSave(Arc<PendingSaves>);

impl PendingSave {
    fn new(pending: &Arc<PendingSaves>) -> Self {
        *lock(&pending.count) += 1;
        Self(Arc::clone(pending))
    }
}

impl Drop for PendingSave {
    fn drop(&mut self) {
        *lock(&self.0.count) -= 1;
        self.0.finished.notify_all();
    }
}

#[derive(Default)]
struct Inner {
    lifecycle: Lifecycle,
    capture: Option<Arc<Capture>>,
    clip_dir: PathBuf,
    /// Kept open while capturing: closing it ends the stream.
    cast: Option<ScreenCast>,
    /// What the running capture shows.
    source: Source,
    wake: Wake,
}

/// The wake phrase in the running capture (ADR 0024).
#[derive(Default)]
enum Wake {
    /// Not switched on.
    #[default]
    Off,
    /// There is no microphone to listen to, and why.
    Deaf(Listening),
    On(Listener),
}

impl Wake {
    fn state(&self, capture: &Capture) -> Listening {
        match self {
            Self::Off => Listening::Off,
            Self::Deaf(why) => *why,
            // The microphone can fail while recording goes on (ADR 0021).
            Self::On(_) if lost_microphone(capture) => Listening::NoMicrophone,
            Self::On(listener) => listener.state(),
        }
    }

    /// The model it listens with; empty unless it does.
    fn model(&self, capture: &Capture) -> String {
        match self {
            Self::On(listener) if !lost_microphone(capture) => listener.model(),
            _ => String::new(),
        }
    }
}

fn lost_microphone(capture: &Capture) -> bool {
    let lost = capture.lost_audio();
    lost.iter().any(|(role, _)| *role == AudioRole::Microphone)
}

impl CaptureRecorder {
    /// An idle recorder; every start calls `setup` first.
    pub fn new(setup: impl Fn() -> Result<Setup, String> + Send + Sync + 'static) -> Self {
        Self {
            shared: Arc::new(Shared {
                inner: Mutex::new(Inner::default()),
                saves: Arc::new(Mutex::new(())),
                pending: Arc::default(),
                next_save: AtomicU64::new(0),
                setup: Box::new(setup),
                started: Mutex::new(None),
                wake: Mutex::new(None),
                pick: Mutex::new(Arc::new(pick_with_portal)),
            }),
        }
    }

    /// Runs `f` after every successful start (the global shortcut binds
    /// itself there, #11). Replaces an earlier hook.
    pub fn on_started(&self, f: impl Fn(Option<portal::Registered>) + Send + Sync + 'static) {
        *lock(&self.shared.started) = Some(Arc::new(f));
    }

    /// How to listen for the wake phrase (#110, ADR 0024): every start with
    /// `[wake_phrase] enabled` calls `make` for a detector of the phrase
    /// chosen there, on the
    /// detection thread, and `on_phrase` runs there for every utterance.
    /// Replaces an earlier one; without it nothing listens.
    pub fn listen_with(
        &self,
        make: impl Fn(Phrase) -> Result<Box<dyn Detector>, LoadError> + Send + Sync + 'static,
        on_phrase: impl Fn() + Send + Sync + 'static,
    ) {
        *lock(&self.shared.wake) = Some(WakeHooks {
            make: Arc::new(make),
            on_phrase: Arc::new(on_phrase),
        });
    }

    /// How [`Recorder::change_source`] lets the user pick a screen, instead
    /// of the portal's picker. For tests.
    pub fn pick_with(&self, pick: impl Fn() -> Result<Picked, PickError> + Send + Sync + 'static) {
        *lock(&self.shared.pick) = Arc::new(pick);
    }

    /// Like [`Recorder::start`], but runs the start on this thread and
    /// returns when it has finished (or failed). Blocks while the portal
    /// dialog is open.
    pub fn start_and_wait(&self) {
        if let Some(ticket) = self.request_start() {
            self.run_start(ticket, None);
        }
    }

    /// Like [`Recorder::stop`], but returns once the pipeline is stopped and
    /// the screen cast is closed. Used before the daemon exits.
    pub fn stop_and_wait(&self) {
        if let Some(teardown) = self.take_for_stop() {
            teardown.run_here();
        }
    }

    /// Waits until every save requested so far is finished, at most `limit`.
    /// `false` if some are not.
    #[must_use]
    pub fn wait_for_saves(&self, limit: Duration) -> bool {
        let PendingSaves { count, finished } = &*self.shared.pending;
        let (count, _) = finished
            .wait_timeout_while(lock(count), limit, |count| *count > 0)
            .unwrap_or_else(PoisonError::into_inner);
        *count == 0
    }

    /// Proof of portal registration while a screen cast is open; `None`
    /// with test sources or after a failure.
    #[must_use]
    pub fn registered(&self) -> Option<portal::Registered> {
        lock(&self.shared.inner).cast.as_ref().map(|c| c.registered)
    }

    fn request_start(&self) -> Option<Ticket> {
        let mut inner = lock(&self.shared.inner);
        let ticket = inner.lifecycle.request_start();
        if ticket.is_some() {
            log_status(inner.lifecycle.status());
        }
        ticket
    }

    /// Runs the start for `ticket`, on the `picked` screen or the stored
    /// one. A panic in it (a bug) fails the start
    /// with its message instead of leaving the recorder `starting`.
    fn run_start(&self, ticket: Ticket, picked: Option<Picked>) {
        if let Err(message) = catch_panic(|| self.try_start(ticket, picked)) {
            self.start_failed(ticket, &format!("the start crashed: {message}"));
        }
    }

    /// Reads the setup, opens the sources and finishes the start for
    /// `ticket`. A start that a stop overtook tears its capture down.
    fn try_start(&self, ticket: Ticket, picked: Option<Picked>) {
        let setup = match (self.shared.setup)() {
            Ok(setup) => setup,
            Err(reason) => {
                discard(picked);
                return self.start_failed(ticket, &reason);
            }
        };
        remove_leftovers(&setup.clip_dir, &self.shared.next_save);
        let Opened {
            capture,
            cast,
            source,
            bluetooth_left_out,
        } = match open(&setup, picked) {
            Ok(opened) => opened,
            Err(reason) => return self.start_failed(ticket, &reason),
        };
        let stale = {
            let mut inner = lock(&self.shared.inner);
            if inner.lifecycle.started(ticket) {
                if setup.config.wake_phrase.enabled {
                    inner.wake =
                        self.listen(&capture, setup.config.wake_phrase.model, bluetooth_left_out);
                }
                inner.capture = Some(Arc::new(capture));
                inner.cast = cast;
                inner.source = source;
                inner.clip_dir = setup.clip_dir;
                log_status(inner.lifecycle.status());
                None
            } else {
                Some(Teardown {
                    capture: Some(Arc::new(capture)),
                    cast,
                    wake: Wake::Off,
                })
            }
        };
        if let Some(teardown) = stale {
            eprintln!("furikaerukoto-daemon: stopped while starting; discarding the new capture");
            teardown.run();
            return;
        }
        let hook = lock(&self.shared.started).clone();
        if let Some(hook) = hook {
            hook(self.registered());
        }
    }

    /// Starts listening for the wake phrase; returns at once.
    fn listen(&self, capture: &Capture, phrase: Phrase, bluetooth_left_out: bool) -> Wake {
        let Some(WakeHooks { make, on_phrase }) = lock(&self.shared.wake).clone() else {
            return Wake::Off;
        };
        if let Some(listener) = capture.listen(move || make(phrase), move || on_phrase()) {
            return Wake::On(listener);
        }
        let why = if bluetooth_left_out {
            Listening::Bluetooth
        } else {
            Listening::NoMicrophone
        };
        eprintln!("furikaerukoto-daemon: not listening for the wake phrase: {why}");
        Wake::Deaf(why)
    }

    fn start_failed(&self, ticket: Ticket, reason: &str) {
        let mut inner = lock(&self.shared.inner);
        if inner.lifecycle.start_failed(ticket, with_hint(reason)) {
            log_status(inner.lifecycle.status());
        }
    }

    /// Goes `idle` and takes the capture and the screen cast out, for a
    /// teardown after the lock is released. `None` if already idle.
    fn take_for_stop(&self) -> Option<Teardown> {
        let mut inner = lock(&self.shared.inner);
        if !inner.lifecycle.stop() {
            return None;
        }
        log_status(inner.lifecycle.status());
        Some(take_capture(&mut inner))
    }
}

/// Closes the screen cast of a screen that will not be recorded.
fn discard(picked: Option<Picked>) {
    if let Some(cast) = picked.and_then(|p| p.cast) {
        cast.close();
    }
}

/// Runs `f`; a panic in it becomes an error with its message.
fn catch_panic<T>(f: impl FnOnce() -> T) -> Result<T, String> {
    std::panic::catch_unwind(AssertUnwindSafe(f)).map_err(|panic| {
        panic
            .downcast_ref::<&str>()
            .map(|s| (*s).to_owned())
            .or_else(|| panic.downcast_ref::<String>().cloned())
            .unwrap_or_else(|| "unknown panic".to_owned())
    })
}

/// A capture that has just been started.
struct Opened {
    capture: Capture,
    cast: Option<ScreenCast>,
    source: Source,
    /// See [`AudioPlan::bluetooth_left_out`].
    bluetooth_left_out: bool,
}

/// Opens the sources, with the `picked` screen or else the stored one, and
/// starts the pipeline.
fn open(setup: &Setup, picked: Option<Picked>) -> Result<Opened, String> {
    let (video, cast, source) = match setup.sources {
        Sources::Test {
            width,
            height,
            frames,
        } => (
            VideoSource::Test {
                width,
                height,
                frames,
            },
            None,
            picked.map_or_default(|p| p.source),
        ),
        Sources::Desktop => {
            let cast = if let Some(cast) = picked.and_then(|p| p.cast) {
                cast
            } else {
                let token = setup.token_file.as_deref().and_then(restore_token);
                let cast = portal::open_screencast(token.as_deref()).map_err(|e| e.to_string())?;
                keep_token_of(setup, &cast);
                cast
            };
            let video = VideoSource::PipeWire {
                fd: cast.fd.as_raw_fd(),
                node: cast.node,
            };
            let source = cast.source.clone();
            (video, Some(cast), source)
        }
    };
    let mut config = setup.config.clone();
    let mut bluetooth_left_out = false;
    if setup.sources == Sources::Desktop {
        let plan = available_audio(config.audio);
        config.audio = plan.audio;
        bluetooth_left_out = plan.bluetooth_left_out;
    }
    let spec = pipeline_spec(&config, video);
    match Capture::start(spec, config.replay_config()) {
        Ok(capture) => Ok(Opened {
            capture,
            cast,
            source,
            bluetooth_left_out,
        }),
        Err(e) => {
            // Ends the portal session, so the sharing indicator goes off.
            if let Some(cast) = cast {
                cast.close();
            }
            Err(e.to_string())
        }
    }
}

/// The sources of `audio` to record with the devices there are now
/// (ADR 0021); says why for each one left out.
fn available_audio(audio: AudioConfig) -> AudioPlan {
    let devices = if audio.system || audio.microphone {
        audio_devices::list(audio_devices::TIMEOUT)
    } else {
        None
    };
    let plan = audio_plan::plan(audio, devices.as_deref());
    for note in &plan.notes {
        eprintln!("furikaerukoto-daemon: {note}");
    }
    plan
}

/// The stored token; a token that can't be read is logged and treated as
/// none (the portal then asks once and a new one is stored).
fn restore_token(path: &Path) -> Option<String> {
    match token::load(path) {
        Ok(token) => token,
        Err(e) => {
            eprintln!(
                "furikaerukoto-daemon: ignoring restore token {}: {e}",
                path.display()
            );
            None
        }
    }
}

/// Stores the token of `cast` where `setup` wants it.
fn keep_token_of(setup: &Setup, cast: &ScreenCast) {
    if let Some(path) = &setup.token_file {
        keep_token(path, cast.restore_token.as_deref());
    }
}

/// Stores the token the portal returned after a successful start (it may
/// be a new one every time, ADR 0005). No token keeps the stored one. A
/// failed write is logged, not fatal: capture runs, the next start asks.
fn keep_token(path: &Path, token: Option<&str>) {
    let Some(token) = token else { return };
    if let Err(e) = token::store(path, token) {
        eprintln!(
            "furikaerukoto-daemon: cannot store restore token {}: {e}; the next start will show the screen picker",
            path.display()
        );
    }
}

/// `reason` with how to recover.
fn with_hint(reason: &str) -> String {
    format!("{reason}; {RESTART_HINT}")
}

/// Logs a new state, with the error if there is one.
fn log_status(status: &Status) {
    let error = status.last_error();
    if error.is_empty() {
        eprintln!("furikaerukoto-daemon: {}", status.state());
    } else {
        eprintln!("furikaerukoto-daemon: {}: {error}", status.state());
    }
}

fn lock<T>(m: &Mutex<T>) -> MutexGuard<'_, T> {
    m.lock().unwrap_or_else(PoisonError::into_inner)
}

impl Recorder for CaptureRecorder {
    fn status(&self) -> RecorderStatus {
        let (status, teardown) = {
            let mut inner = lock(&self.shared.inner);
            let teardown = check_capture(&mut inner);
            let (buffered, buffered_bytes) = inner.capture.as_ref().map_or((0, 0), |c| {
                let buffer = c.buffer();
                let b = lock(&buffer);
                (b.buffered(), b.bytes())
            });
            let status = RecorderStatus {
                status: inner.lifecycle.status().clone(),
                buffered: Duration::from_nanos(buffered),
                buffered_bytes: buffered_bytes as u64,
                wake_phrase: inner
                    .capture
                    .as_ref()
                    .map_or(Listening::Off, |c| inner.wake.state(c)),
                wake_phrase_model: inner
                    .capture
                    .as_ref()
                    .map_or_else(String::new, |c| inner.wake.model(c)),
                source: (inner.lifecycle.status().state() == State::Recording)
                    .then(|| inner.source.clone()),
            };
            (status, teardown)
        };
        if let Some(teardown) = teardown {
            teardown.run();
        }
        status
    }

    fn save(&self) -> impl Future<Output = Result<PathBuf, SaveError>> + Send {
        self.save_last(Duration::MAX)
    }

    fn save_last(&self, span: Duration) -> impl Future<Output = Result<PathBuf, SaveError>> + Send {
        let time = local_now();
        // Before the snapshot: a stop from here on waits for this save.
        let pending = PendingSave::new(&self.shared.pending);
        let write = self
            .snapshot(span)
            .map(|(clip, dir)| self.write_in_turn(pending, clip, dir, time));
        async move { write?.await }
    }

    fn live_buffer(&self) -> Option<LiveBuffer> {
        // Held to the end instead of cloning the capture out: the last
        // reference must be dropped by the teardown, which then trims (#82).
        let inner = lock(&self.shared.inner);
        if inner.lifecycle.status().state() != State::Recording {
            return None;
        }
        let capture = inner.capture.as_ref()?;
        let window = lock(&capture.buffer()).config().window;
        let spec = capture.spec();
        let size = capture.caps(Stream::Video).and_then(|caps| {
            let s = caps.structure(0)?;
            let side = |name| u32::try_from(s.get::<i32>(name).ok()?).ok();
            Some((side("width")?, side("height")?))
        });
        Some(LiveBuffer {
            window: Duration::from_nanos(window),
            codec: if spec.encoder.is_h264() {
                Codec::H264
            } else {
                Codec::Hevc
            },
            size,
            framerate: spec.fps,
            clip_dir: inner.clip_dir.clone(),
            levels: capture
                .running_time()
                .map_or_default(|now| capture.levels(now)),
        })
    }

    fn start(&self) {
        let Some(ticket) = self.request_start() else {
            return;
        };
        // The portal dialog may stay open for minutes.
        let recorder = self.clone();
        std::thread::spawn(move || recorder.run_start(ticket, None));
    }

    fn stop(&self) {
        if let Some(teardown) = self.take_for_stop() {
            teardown.run();
        }
    }

    fn change_source(&self) -> Result<(), String> {
        let Some(change) = lock(&self.shared.inner).lifecycle.request_change() else {
            return Ok(());
        };
        // Read before the picker shows: with an invalid config the new
        // recording could not start, and the old one would be lost for it.
        let pick = lock(&self.shared.pick).clone();
        let picked = catch_panic(|| {
            let setup = (self.shared.setup)().map_err(PickError::Failed)?;
            Ok((setup, pick()?))
        })
        .unwrap_or_else(|message| Err(PickError::Failed(format!("it crashed: {message}"))));
        let (setup, picked) = match picked {
            Ok(picked) => picked,
            Err(e) => {
                let wanted = lock(&self.shared.inner).lifecycle.not_picked(change);
                return match e {
                    PickError::Failed(reason) if wanted => {
                        eprintln!("furikaerukoto-daemon: cannot change the screen: {reason}");
                        Err(reason)
                    }
                    _ => Ok(()),
                };
            }
        };
        let Some((ticket, old)) = self.take_for_change(change) else {
            eprintln!("furikaerukoto-daemon: stopped while picking; discarding the screen");
            discard(Some(picked));
            return Ok(());
        };
        eprintln!("furikaerukoto-daemon: changing the screen");
        if let Some(cast) = &picked.cast {
            keep_token_of(&setup, cast);
        }
        // Here, not in the background: two encoders and two buffers at once
        // could be too much.
        old.run_here();
        self.run_start(ticket, Some(picked));
        Ok(())
    }
}

impl CaptureRecorder {
    /// Goes `starting` for a picked screen, once running saves are done, and
    /// takes the old capture out. `None` if a stop came in between.
    fn take_for_change(&self, change: Change) -> Option<(Ticket, Teardown)> {
        let _saves = lock(&self.shared.saves);
        let mut inner = lock(&self.shared.inner);
        let ticket = inner.lifecycle.picked(change)?;
        log_status(inner.lifecycle.status());
        Some((ticket, take_capture(&mut inner)))
    }

    /// Writes `clip` into `dir` on a thread of its own, after the saves
    /// before it.
    fn write_in_turn(
        &self,
        pending: PendingSave,
        clip: Clip,
        dir: PathBuf,
        time: LocalDateTime,
    ) -> impl Future<Output = Result<PathBuf, SaveError>> + Send + use<> {
        let id = TempId {
            pid: std::process::id(),
            n: self.shared.next_save.fetch_add(1, Ordering::Relaxed),
        };
        let saves = Arc::clone(&self.shared.saves);
        async move {
            run_blocking(move || {
                let _pending = pending;
                let _serial = lock(&saves);
                write_clip(clip, &dir, time, id)
            })
            .await
        }
    }

    /// Takes the clip of the last `span` at this moment, so the save covers
    /// the time of the request, not of the write.
    fn snapshot(&self, span: Duration) -> Result<(Clip, PathBuf), SaveError> {
        let (prepared, teardown) = {
            let mut inner = lock(&self.shared.inner);
            let teardown = check_capture(&mut inner);
            let prepared = match (&inner.capture, inner.lifecycle.status().state()) {
                (Some(c), State::Recording) => Some((Arc::clone(c), inner.clip_dir.clone())),
                _ => None,
            };
            (prepared, teardown)
        };
        if let Some(teardown) = teardown {
            teardown.run();
        }
        let (capture, dir) = prepared.ok_or(SaveError::NotRecording)?;
        let now = capture
            .running_time()
            .ok_or_else(|| SaveError::Failed("the capture pipeline has no clock".into()))?;
        let clip = capture
            .snapshot_last(now, u64::try_from(span.as_nanos()).unwrap_or(u64::MAX))
            .map_err(|e| SaveError::Failed(e.to_string()))?;
        Ok((clip, dir))
    }
}

/// If the running capture reported an error: moves to `error` and takes the
/// dead capture and the portal session out, for [`Teardown::run`] after the
/// lock is released. Stopping a broken pipeline may block.
fn check_capture(inner: &mut Inner) -> Option<Teardown> {
    if inner.lifecycle.status().state() != State::Recording {
        return None;
    }
    let e = inner.capture.as_ref()?.error()?;
    // The pipeline is dead; its buffer can't be saved (ADR 0006).
    if inner
        .lifecycle
        .capture_failed(with_hint(&format!("capture failed: {e}")))
    {
        log_status(inner.lifecycle.status());
    }
    Some(take_capture(inner))
}

/// Takes the capture and everything that ends with it out of `inner`.
fn take_capture(inner: &mut Inner) -> Teardown {
    Teardown {
        capture: inner.capture.take(),
        cast: inner.cast.take(),
        wake: std::mem::take(&mut inner.wake),
    }
}

/// A stopped or failed capture and its portal session, to be torn down.
struct Teardown {
    capture: Option<Arc<Capture>>,
    cast: Option<ScreenCast>,
    wake: Wake,
}

impl Teardown {
    /// Stops the pipeline and closes the portal session (the screen-sharing
    /// indicator goes off) on a thread of its own, so a hanging teardown
    /// never blocks D-Bus.
    fn run(self) {
        std::thread::spawn(move || self.run_here());
    }

    /// The same, on this thread, then gives the freed memory back to the
    /// system (#82). A save that still holds the capture keeps its buffer
    /// until it finishes; that memory goes back with the next teardown.
    fn run_here(self) {
        drop(self.capture);
        if let Some(cast) = self.cast {
            cast.close();
        }
        // It ends with the capture and then frees the model.
        if let Wake::On(listener) = self.wake {
            listener.wait_ended(LISTENER_END);
        }
        crate::trim::release_free_memory();
    }
}

/// Removes the hidden files of saves that a crash or kill interrupted.
/// Never touches anything else; errors are ignored, the directory may not
/// exist yet.
///
/// Saves of this process outlive a stop and clean up after themselves, so
/// their files stay (#140). Their numbers are below `next_save`; any other
/// number with this pid is from a dead daemon that had the same pid.
fn remove_leftovers(dir: &Path, next_save: &AtomicU64) {
    let Ok(entries) = std::fs::read_dir(dir) else {
        return;
    };
    for entry in entries.flatten() {
        let Some(id) = parse_saving_file_name(&entry.file_name().to_string_lossy()) else {
            continue;
        };
        let ours = id.pid == std::process::id() && id.n < next_save.load(Ordering::Relaxed);
        if !ours {
            let _ = std::fs::remove_file(entry.path());
        }
    }
}

/// Remuxes `clip` into `dir`, as the save `id`, and gives it its final name.
fn write_clip(
    clip: Clip,
    dir: &Path,
    time: LocalDateTime,
    id: TempId,
) -> Result<PathBuf, SaveError> {
    let started = Instant::now();
    let fail = |what: &str, e: &dyn std::fmt::Display| {
        let reason = format!("{what}: {e}");
        eprintln!("furikaerukoto-daemon: save failed: {reason}");
        SaveError::Failed(reason)
    };
    prepare_clip_dir(dir).map_err(|e| fail(&format!("cannot create {}", dir.display()), &e))?;
    let written = dir.join(saving_file_name(id));
    let saved = remux::save_clip(clip, &written).map_err(|e| fail("cannot write clip", &e))?;
    let path = publish_clip(&written, dir, time).map_err(|e| {
        let _ = std::fs::remove_file(&written);
        fail(&format!("cannot name clip in {}", dir.display()), &e)
    })?;
    eprintln!(
        "furikaerukoto-daemon: saved {} ({} kB) in {} ms",
        path.display(),
        saved.bytes / 1000,
        started.elapsed().as_millis()
    );
    Ok(path)
}

/// Runs `f` on its own thread; the future resolves with its result. A
/// panic becomes a failed save instead of a future that never resolves.
fn run_blocking(
    f: impl FnOnce() -> Result<PathBuf, SaveError> + Send + 'static,
) -> impl Future<Output = Result<PathBuf, SaveError>> + Send {
    type Slot = (Option<Result<PathBuf, SaveError>>, Option<Waker>);
    let slot: Arc<Mutex<Slot>> = Arc::default();
    let writer = Arc::clone(&slot);
    std::thread::spawn(move || {
        let result = std::panic::catch_unwind(AssertUnwindSafe(f))
            .unwrap_or_else(|_| Err(SaveError::Failed("the save thread panicked".into())));
        let mut slot = lock(&writer);
        slot.0 = Some(result);
        if let Some(waker) = slot.1.take() {
            waker.wake();
        }
    });
    poll_fn(move |cx| {
        let mut slot = lock(&slot);
        if let Some(result) = slot.0.take() {
            Poll::Ready(result)
        } else {
            slot.1 = Some(cx.waker().clone());
            Poll::Pending
        }
    })
}

#[cfg(test)]
mod tests {
    use std::sync::mpsc;

    use furikaerukoto_capture::gst;
    use furikaerukoto_capture::pipeline::AudioRole;

    use super::*;
    use crate::support::PrivateBus;
    use crate::{APP_BUS_NAME, follow_app};

    const TEST: VideoSource = VideoSource::Test {
        width: 320,
        height: 180,
        frames: None,
    };
    const SCREEN: VideoSource = VideoSource::PipeWire { fd: 3, node: 42 };

    #[test]
    fn defaults_give_the_default_pipeline() {
        let spec = pipeline_spec(&Config::default(), SCREEN);
        assert_eq!(
            spec,
            PipelineSpec {
                video: SCREEN,
                encoder: Encoder::VaH265,
                fps: 60,
                gop_frames: 60,
                bitrate_kbps: 5000,
                scale: None,
                audio: vec![AudioSource::SystemMonitor, AudioSource::Microphone],
                mix: true,
            }
        );
    }

    #[test]
    fn separate_tracks_are_not_mixed() {
        let mut config = Config::default();
        config.audio.tracks = AudioTracks::Separate;
        let spec = pipeline_spec(&config, SCREEN);
        assert_eq!(
            spec.audio_tracks(),
            [AudioRole::System, AudioRole::Microphone]
        );
    }

    #[test]
    fn codec_picks_the_encoder() {
        let mut config = Config::default();
        config.video.codec = Codec::H264;
        assert_eq!(pipeline_spec(&config, SCREEN).encoder, Encoder::VaH264);
        assert_eq!(pipeline_spec(&config, TEST).encoder, Encoder::OpenH264);
        config.video.codec = Codec::Hevc;
        assert_eq!(pipeline_spec(&config, TEST).encoder, Encoder::X265);
    }

    #[test]
    fn software_is_always_x264_whatever_the_codec() {
        let mut config = Config::default();
        config.video.encoder = EncoderKind::Software;
        for codec in [Codec::Hevc, Codec::H264] {
            config.video.codec = codec;
            assert_eq!(pipeline_spec(&config, SCREEN).encoder, Encoder::X264);
            assert_eq!(pipeline_spec(&config, TEST).encoder, Encoder::X264);
        }
    }

    #[test]
    fn gop_is_one_second_of_frames() {
        let mut config = Config::default();
        config.video.framerate = 144;
        let spec = pipeline_spec(&config, SCREEN);
        assert_eq!((spec.fps, spec.gop_frames), (144, 144));
    }

    #[test]
    fn scaled_resolution_is_passed_on() {
        let mut config = Config::default();
        config.video.resolution = Resolution::Scaled {
            width: 1920,
            height: 1080,
        };
        assert_eq!(pipeline_spec(&config, SCREEN).scale, Some((1920, 1080)));
    }

    #[test]
    fn disabled_audio_sources_are_left_out_in_order() {
        let mut config = Config::default();
        config.audio.system = false;
        assert_eq!(
            pipeline_spec(&config, SCREEN).audio,
            [AudioSource::Microphone]
        );
        config.audio.system = true;
        config.audio.microphone = false;
        assert_eq!(
            pipeline_spec(&config, SCREEN).audio,
            [AudioSource::SystemMonitor]
        );
        config.audio.system = false;
        assert_eq!(pipeline_spec(&config, SCREEN).audio, []);
    }

    #[test]
    fn test_sources_get_tones_in_their_roles() {
        let audio = pipeline_spec(&Config::default(), TEST).audio;
        assert_eq!(
            audio,
            [
                AudioSource::Test {
                    freq: 440,
                    role: AudioRole::System
                },
                AudioSource::Test {
                    freq: 880,
                    role: AudioRole::Microphone
                },
            ]
        );
    }

    #[test]
    fn failures_say_how_to_recover() {
        assert_eq!(
            with_hint("portal cancelled"),
            "portal cancelled; start recording again to retry"
        );
    }

    #[test]
    fn panicking_save_fails_instead_of_hanging() {
        let result = zbus::block_on(run_blocking(|| panic!("boom")));
        assert_eq!(
            result,
            Err(SaveError::Failed("the save thread panicked".into()))
        );
    }

    /// A fresh, empty directory under the system temp dir, removed on drop.
    struct TestDir(PathBuf);

    impl TestDir {
        fn new(name: &str) -> Self {
            let path =
                std::env::temp_dir().join(format!("furikaerukoto-{name}-{}", std::process::id()));
            let _ = std::fs::remove_dir_all(&path);
            std::fs::create_dir_all(&path).unwrap();
            Self(path)
        }
    }

    impl Drop for TestDir {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.0);
        }
    }

    /// Encoded bytes that block whoever frees them. The remux frees a packet
    /// once it is written, so a clip with one of these is a save that runs
    /// for as long as the test wants.
    struct Blocking {
        bytes: Vec<u8>,
        reached: mpsc::Sender<()>,
        release: mpsc::Receiver<()>,
    }

    impl AsRef<[u8]> for Blocking {
        fn as_ref(&self) -> &[u8] {
            &self.bytes
        }
    }

    impl Drop for Blocking {
        fn drop(&mut self) {
            let _ = self.reached.send(());
            // Also returns when the test has failed and dropped the sender.
            let _ = self.release.recv();
        }
    }

    fn wait_until(what: &str, done: impl Fn() -> bool) {
        let deadline = Instant::now() + Duration::from_secs(15);
        while !done() {
            assert!(Instant::now() < deadline, "never happened: {what}");
            std::thread::sleep(Duration::from_millis(20));
        }
    }

    fn file_names(dir: &Path) -> Vec<String> {
        let mut names: Vec<String> = std::fs::read_dir(dir)
            .unwrap()
            .map(|e| e.unwrap().file_name().into_string().unwrap())
            .collect();
        names.sort();
        names
    }

    /// A recorder with a second of test video in its buffer.
    fn recording_in(dir: &TestDir) -> CaptureRecorder {
        let mut config = Config::default();
        config.video.bitrate_kbps = 1000;
        let setup = Setup {
            config,
            clip_dir: dir.0.clone(),
            sources: Sources::Test {
                width: 320,
                height: 180,
                frames: None,
            },
            token_file: None,
        };
        let recorder = CaptureRecorder::new(move || Ok(setup.clone()));
        recorder.start_and_wait();
        wait_until("a second in the buffer", || {
            recorder.status().buffered >= Duration::from_secs(1)
        });
        recorder
    }

    /// A save of the buffer, a receiver that hears when it is under way, and
    /// a sender that lets it finish.
    fn blocking_save(
        recorder: &CaptureRecorder,
    ) -> (
        impl Future<Output = Result<PathBuf, SaveError>> + Send + use<>,
        mpsc::Receiver<()>,
        mpsc::Sender<()>,
    ) {
        let (mut clip, dir) = recorder.snapshot(Duration::MAX).unwrap();
        let (reached, blocked) = mpsc::channel();
        let (release, released) = mpsc::channel();
        let payload = &mut clip.video.packets[0].payload.0;
        let bytes = payload.map_readable().unwrap().to_vec();
        *payload = gst::Buffer::from_slice(Blocking {
            bytes,
            reached,
            release: released,
        });
        let pending = PendingSave::new(&recorder.shared.pending);
        let write = recorder.write_in_turn(pending, clip, dir, local_now());
        (write, blocked, release)
    }

    /// #140: the buffer is gone after a stop, so the running save is all
    /// there is of the clip.
    #[test]
    fn a_start_during_a_save_keeps_its_files_and_does_not_wait_for_it() {
        let dir = TestDir::new("restart");
        let recorder = recording_in(&dir);

        // A failed assertion drops `release`, which ends the save; the scope
        // then waits for the threads before `dir` is removed.
        std::thread::scope(|scope| {
            let (write, blocked, release) = blocking_save(&recorder);
            let save = scope.spawn(|| zbus::block_on(write));
            blocked.recv_timeout(Duration::from_secs(15)).unwrap();
            let written = file_names(&dir.0);
            assert_eq!(written.len(), 1, "{written:?}");
            assert!(parse_saving_file_name(&written[0]).is_some());

            // Not on this thread: only this one can end the save, should the
            // restart wait for it.
            let restart = scope.spawn(|| {
                recorder.stop();
                recorder.start_and_wait();
            });
            wait_until("a restart during the save", || restart.is_finished());
            assert_eq!(recorder.status().status.state(), State::Recording);
            assert!(!save.is_finished());
            assert_eq!(file_names(&dir.0), written, "the running save's file");

            release.send(()).unwrap();
            let path = save.join().unwrap().unwrap();
            assert_eq!(
                file_names(&dir.0),
                [path.file_name().unwrap().to_str().unwrap()]
            );
        });
    }

    /// #163: the daemon exits after this wait, so no save may be left.
    #[test]
    fn waiting_for_saves_covers_the_running_and_the_queued_ones() {
        let dir = TestDir::new("quit");
        let recorder = recording_in(&dir);
        let second = Duration::from_secs(1);
        assert!(recorder.wait_for_saves(Duration::ZERO), "nothing to save");

        std::thread::scope(|scope| {
            let (write, blocked, release) = blocking_save(&recorder);
            let running = scope.spawn(|| zbus::block_on(write));
            blocked.recv_timeout(Duration::from_secs(15)).unwrap();
            let queued = recorder.save();
            let queued = scope.spawn(|| zbus::block_on(queued));

            recorder.stop_and_wait();
            assert_eq!(recorder.status().status.state(), State::Idle);
            assert!(!recorder.wait_for_saves(second / 10), "gives up in time");

            release.send(()).unwrap();
            assert!(recorder.wait_for_saves(15 * second));
            // Both are in place now, not only once their callers have heard.
            let names = file_names(&dir.0);
            assert_eq!(names.len(), 2, "{names:?}");
            assert!(names.iter().all(|n| n.starts_with("Clip_")), "{names:?}");
            running.join().unwrap().unwrap();
            queued.join().unwrap().unwrap();
        });
    }

    /// #163, with the app's name on a private bus and a save held open.
    #[test]
    fn the_app_quits_during_a_save() {
        let bus = PrivateBus::require();
        let dir = TestDir::new("app-quit");
        let recorder = Arc::new(recording_in(&dir));
        let state = || recorder.status().status.state();
        let app = || {
            zbus::block_on(async {
                let app = bus.connect().await;
                app.request_name(APP_BUS_NAME).await.unwrap();
                app
            })
        };
        let (exit, exits) = mpsc::channel();
        let conn = zbus::block_on(bus.connect());
        let (followed, path) = (Arc::clone(&recorder), dir.0.clone());
        let limit = Duration::from_secs(60);
        std::thread::spawn(move || {
            // What is there when the process would end.
            follow_app(&conn, &followed, limit, move || {
                let _ = exit.send(file_names(&path));
            })
        });
        let first = app();
        // Until the daemon has seen it.
        std::thread::sleep(Duration::from_millis(500));

        std::thread::scope(|scope| {
            let (write, blocked, release) = blocking_save(&recorder);
            let save = scope.spawn(|| zbus::block_on(write));
            blocked.recv_timeout(Duration::from_secs(15)).unwrap();
            drop(first);
            wait_until("a stop at the quit", || state() == State::Idle);

            // Back and gone again during the same save: stops at once too.
            let second = app();
            recorder.start_and_wait();
            assert_eq!(state(), State::Recording);
            drop(second);
            wait_until("a stop at the second quit", || state() == State::Idle);

            // Back once more when the save ends: the daemon stays.
            let third = app();
            recorder.start_and_wait();
            assert!(!save.is_finished());
            release.send(()).unwrap();
            save.join().unwrap().unwrap();
            let early = exits.recv_timeout(Duration::from_secs(1));
            assert!(early.is_err(), "exited under the app");
            assert_eq!(state(), State::Recording);

            // The last quit, during another save: exits once it is in place.
            let (write, blocked, release) = blocking_save(&recorder);
            let save = scope.spawn(|| zbus::block_on(write));
            blocked.recv_timeout(Duration::from_secs(15)).unwrap();
            drop(third);
            wait_until("a stop at the last quit", || state() == State::Idle);
            let early = exits.recv_timeout(Duration::from_millis(300));
            assert!(early.is_err(), "exited during the save: {early:?}");
            release.send(()).unwrap();
            let names = exits.recv_timeout(Duration::from_secs(15)).unwrap();
            assert_eq!(names.len(), 2, "{names:?}");
            assert!(names.iter().all(|n| n.starts_with("Clip_")), "{names:?}");
            save.join().unwrap().unwrap();
        });
    }

    /// A caller that goes away before its save began leaves nothing to
    /// wait for.
    #[test]
    fn a_save_that_never_began_is_not_waited_for() {
        let dir = TestDir::new("dropped-save");
        let recorder = recording_in(&dir);
        drop(recorder.save());
        assert!(recorder.wait_for_saves(Duration::ZERO));
    }

    #[test]
    fn returned_token_replaces_the_stored_one() {
        let dir = std::env::temp_dir().join(format!("furikaerukoto-keep-{}", std::process::id()));
        let path = dir.join("screencast-token");
        keep_token(&path, Some("first"));
        assert_eq!(restore_token(&path).as_deref(), Some("first"));
        keep_token(&path, Some("second"));
        assert_eq!(restore_token(&path).as_deref(), Some("second"));
        // No token returned: keep what we have.
        keep_token(&path, None);
        assert_eq!(restore_token(&path).as_deref(), Some("second"));
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn unreadable_token_is_treated_as_none() {
        let dir =
            std::env::temp_dir().join(format!("furikaerukoto-bad-token-{}", std::process::id()));
        std::fs::create_dir_all(dir.join("screencast-token")).unwrap();
        assert_eq!(restore_token(&dir.join("screencast-token")), None);
        let _ = std::fs::remove_dir_all(&dir);
    }
}
