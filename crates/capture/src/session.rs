//! A running capture: pipeline, appsinks and the shared ring buffer.

use std::fmt;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex, PoisonError, Weak};
use std::time::{Duration, Instant};

use furikaerukoto_core::keyframes::KeyframeTimer;
use furikaerukoto_core::levels::Levels;
use furikaerukoto_core::packet::Nanos;
use furikaerukoto_core::replay::{ReplayBuffer, ReplayConfig};

use crate::audio_branch::AudioBranch;
use crate::gst;
use crate::gst::prelude::*;
use crate::gst_app;
use crate::levels::Meters;
use crate::packet::{GstPayload, sample_to_packet};
use crate::pipeline::{
    AudioRole, Encoder, MIX_BIN, PipelineSpec, VIDEO_SINK, VideoSource, audio_bin, audio_encoder,
    audio_out, audio_sink, describe, missing_encoder,
};
use crate::remux::{Clip, Track};
use crate::wake_phrase::{self, Detector, Listener, LoadError};

/// A stream of the capture.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Stream {
    /// The video stream.
    Video,
    /// Audio track `n` (ADR 0003 order).
    Audio(usize),
}

/// Why a capture could not be started.
#[derive(Debug)]
pub enum CaptureError {
    /// GStreamer could not be initialised or the pipeline not built.
    Build(String),
    /// The chosen encoder is missing; the text tells the user (ADR 0023).
    NoEncoder(String),
    /// The pipeline refused to start.
    Start(String),
}

impl fmt::Display for CaptureError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Build(e) => write!(f, "cannot build capture pipeline: {e}"),
            Self::NoEncoder(e) => f.write_str(e),
            Self::Start(e) => write!(f, "cannot start capture pipeline: {e}"),
        }
    }
}

impl std::error::Error for CaptureError {}

/// Why no clip can be taken from the buffer.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SnapshotError {
    /// No complete video from a keyframe on yet.
    NoVideo,
    /// A stream has packets but its caps were never seen.
    MissingCaps(Stream),
}

impl fmt::Display for SnapshotError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::NoVideo => f.write_str("no video buffered yet"),
            Self::MissingCaps(stream) => write!(f, "no caps for {stream:?}"),
        }
    }
}

impl std::error::Error for SnapshotError {}

/// The ring buffer shared between the appsinks and the saver.
pub type SharedBuffer = Arc<Mutex<ReplayBuffer<GstPayload>>>;

/// A running capture pipeline feeding a [`ReplayBuffer`].
pub struct Capture {
    spec: PipelineSpec,
    pipeline: gst::Pipeline,
    audio: Vec<Arc<AudioBranch>>,
    shared: Arc<Shared>,
    stall_timeout: Duration,
}

impl Capture {
    /// Builds the pipeline for `spec` and starts it.
    ///
    /// # Errors
    /// If the pipeline cannot be built or does not start.
    pub fn start(spec: PipelineSpec, buffer: ReplayConfig) -> Result<Self, CaptureError> {
        crate::init().map_err(|e| CaptureError::Build(e.to_string()))?;
        let tracks = spec.audio_tracks().len();
        let shared = Arc::new(Shared {
            buffer: Arc::new(Mutex::new(ReplayBuffer::new(buffer, tracks))),
            caps: Mutex::new(vec![None; tracks + 1]),
            dropped: AtomicU64::new(0),
            error: Mutex::new(None),
            last_video: Mutex::new(None),
            started: Mutex::new(Instant::now()),
            meters: Meters::default(),
        });
        let (pipeline, audio) = build(&spec, &shared)?;
        play(&pipeline, &audio, &shared)?;
        Ok(Self {
            spec,
            pipeline,
            audio,
            shared,
            stall_timeout: STALL_TIMEOUT,
        })
    }

    /// What the pipeline was built from.
    #[must_use]
    pub fn spec(&self) -> &PipelineSpec {
        &self.spec
    }

    /// Loudness of the audio in the buffer at `now` (running time), at most
    /// the configured window. Empty while there is no video.
    #[must_use]
    pub fn levels(&self, now: Nanos) -> Levels {
        let start = {
            let buffer = lock(&self.shared.buffer);
            let window = now.saturating_sub(buffer.config().window);
            buffer.video().first_pts().map(|pts| pts.max(window))
        };
        start.map_or_else(Levels::default, |start| self.shared.meters.read(start, now))
    }

    /// Listens to the microphone, and to nothing else, with the detector
    /// `make` gives and calls `on_phrase` for every utterance (ADR 0024).
    /// Returns at once; the detector is made and runs on its own thread.
    /// `None` if this capture has no microphone. Ends with the pipeline, so
    /// also at [`Capture::restart`].
    #[must_use]
    pub fn listen(
        &self,
        make: impl FnOnce() -> Result<Box<dyn Detector>, LoadError> + Send + 'static,
        on_phrase: impl Fn() + Send + 'static,
    ) -> Option<Listener> {
        let mut roles = self.spec.audio.iter().map(|a| a.role());
        let i = roles.position(|role| role == AudioRole::Microphone)?;
        let element = self.pipeline.by_name(&metered(&self.spec, i))?;
        Some(Listener::start(
            wake_phrase::tap(&element)?,
            make,
            on_phrase,
        ))
    }

    /// The ring buffer.
    #[must_use]
    pub fn buffer(&self) -> SharedBuffer {
        Arc::clone(&self.shared.buffer)
    }

    /// Latest caps of `stream` (with `codec_data`, for the remux).
    #[must_use]
    pub fn caps(&self, stream: Stream) -> Option<gst::Caps> {
        lock(&self.shared.caps).get(index(stream))?.clone()
    }

    /// Samples not stored: no running time, or out of order.
    #[must_use]
    pub fn dropped(&self) -> u64 {
        self.shared.dropped.load(Ordering::Relaxed)
    }

    /// The first error the pipeline reported, if any, or
    /// [`STREAM_STALLED`] if no video packet arrived for the stall timeout
    /// (a `PipeWire` stream can stop without any message; `keepalive-time`
    /// guarantees a frame a second while it is alive, ADR 0004).
    #[must_use]
    pub fn error(&self) -> Option<String> {
        if let Some(e) = lock(&self.shared.error).clone() {
            return Some(e);
        }
        let stalled = match *lock(&self.shared.last_video) {
            Some(last) => last.elapsed() > self.stall_timeout,
            None => {
                lock(&self.shared.started).elapsed() > FIRST_FRAME_TIMEOUT.max(self.stall_timeout)
            }
        };
        stalled.then(|| STREAM_STALLED.to_owned())
    }

    /// The audio sources that failed since the (re)start, with the reason;
    /// also [`AudioRole::Mixed`] once a mixed track ended, with its last
    /// source or because the mixer failed (ADR 0020).
    /// They don't end the capture (ADR 0021): clips have such a track up to
    /// the failure, or not at all; a mixed one goes on with the other source.
    #[must_use]
    pub fn lost_audio(&self) -> Vec<(AudioRole, String)> {
        self.audio
            .iter()
            .filter_map(|b| Some((b.role(), b.failure()?)))
            .collect()
    }

    /// How long without a video packet counts as a stall (default
    /// [`STALL_TIMEOUT`]).
    pub fn set_stall_timeout(&mut self, timeout: Duration) {
        self.stall_timeout = timeout;
    }

    /// Current running time of the pipeline ("now" for `core`).
    #[must_use]
    pub fn running_time(&self) -> Option<Nanos> {
        self.pipeline
            .current_running_time()
            .map(gst::ClockTime::nseconds)
    }

    /// The clip to save at `now` (running time): ADR 0002's selection, with
    /// the packets cloned out of the buffer (refcounts only, no bytes) so
    /// the lock is held for the copy of the references alone. Audio tracks
    /// go to the clip's slots by their role.
    ///
    /// # Errors
    /// [`SnapshotError`] if there is nothing to save yet.
    pub fn snapshot(&self, now: Nanos) -> Result<Clip, SnapshotError> {
        self.snapshot_last(now, Nanos::MAX)
    }

    /// [`Capture::snapshot`] of the last `span` only (ADR 0022).
    ///
    /// # Errors
    /// As [`Capture::snapshot`].
    pub fn snapshot_last(&self, now: Nanos, span: Nanos) -> Result<Clip, SnapshotError> {
        let (selection, video, audio) = {
            let buffer = lock(&self.shared.buffer);
            let selection = buffer
                .select_last(now, span)
                .map_err(|_| SnapshotError::NoVideo)?;
            let video: Vec<_> = selection
                .video
                .clone()
                .filter_map(|i| buffer.video().get(i).cloned())
                .collect();
            let audio: Vec<Vec<_>> = selection
                .audio
                .iter()
                .enumerate()
                .map(|(t, range)| {
                    let track = buffer.audio(t).expect("selection has one range per track");
                    range
                        .clone()
                        .filter_map(|i| track.get(i).cloned())
                        .collect()
                })
                .collect();
            (selection, video, audio)
        };
        let track = |stream: Stream, packets| {
            let caps = self
                .caps(stream)
                .ok_or(SnapshotError::MissingCaps(stream))?;
            Ok(Track { caps, packets })
        };
        let mut clip = Clip {
            start: selection.start,
            video: track(Stream::Video, video)?,
            system: None,
            microphone: None,
            mixed: None,
        };
        let roles = self.spec.audio_tracks();
        for (i, packets) in audio.into_iter().enumerate() {
            if packets.is_empty() {
                continue;
            }
            let slot = match roles[i] {
                AudioRole::System => &mut clip.system,
                AudioRole::Microphone => &mut clip.microphone,
                AudioRole::Mixed => &mut clip.mixed,
            };
            *slot = Some(track(Stream::Audio(i), packets)?);
        }
        Ok(clip)
    }

    /// Rebuilds the pipeline. The buffer is cleared, because running time
    /// starts again at zero (ADR 0004).
    ///
    /// # Errors
    /// As [`Capture::start`].
    pub fn restart(&mut self) -> Result<(), CaptureError> {
        self.stop();
        lock(&self.shared.buffer).clear();
        lock(&self.shared.caps).fill(None);
        *lock(&self.shared.error) = None;
        *lock(&self.shared.last_video) = None;
        *lock(&self.shared.started) = Instant::now();
        (self.pipeline, self.audio) = build(&self.spec, &self.shared)?;
        play(&self.pipeline, &self.audio, &self.shared)
    }

    fn stop(&self) {
        AudioBranch::stop_all(&self.audio, &self.pipeline);
        let _ = self.pipeline.set_state(gst::State::Null);
    }
}

impl Drop for Capture {
    fn drop(&mut self) {
        self.stop();
    }
}

/// [`Capture::error`] when the pipeline reached end of stream, for example
/// because the screen-cast session was closed.
pub const STREAM_ENDED: &str = "the capture stream ended";

/// Start of [`Capture::error`] when the video source failed before it
/// negotiated a format: the stream offers nothing the pipeline accepts
/// (#93, ADR 0017).
pub const NO_USABLE_FORMAT: &str = "the screen-cast stream offers no video format capture can use";

/// [`Capture::error`] when video stopped arriving.
pub const STREAM_STALLED: &str = "no video frames for several seconds";

/// Default stall timeout: ten keepalive periods (ADR 0004). A stall ends
/// the capture for good (ADR 0006), so a short pause (screen lock, resume
/// from suspend) must not count; on a 60 s buffer 10 s is cheap.
pub const STALL_TIMEOUT: Duration = Duration::from_secs(10);

/// How long the first video frame may take (encoder start-up, slow CI).
const FIRST_FRAME_TIMEOUT: Duration = Duration::from_secs(15);

/// State written by GStreamer threads.
struct Shared {
    buffer: SharedBuffer,
    /// Index 0: video; 1..: audio tracks.
    caps: Mutex<Vec<Option<gst::Caps>>>,
    dropped: AtomicU64,
    error: Mutex<Option<String>>,
    /// When the last video packet was stored.
    last_video: Mutex<Option<Instant>>,
    /// When the pipeline was (re)started.
    started: Mutex<Instant>,
    /// Loudness of the audio tracks (ADR 0022).
    meters: Meters,
}

fn lock<T>(m: &Mutex<T>) -> std::sync::MutexGuard<'_, T> {
    m.lock().unwrap_or_else(PoisonError::into_inner)
}

fn index(stream: Stream) -> usize {
    match stream {
        Stream::Video => 0,
        Stream::Audio(i) => i + 1,
    }
}

/// Parses the description, forces the monotonic system clock (ADR 0002),
/// connects the appsinks and records the first bus error. An error inside
/// an audio branch ends only that branch (ADR 0021).
fn build(
    spec: &PipelineSpec,
    shared: &Arc<Shared>,
) -> Result<(gst::Pipeline, Vec<Arc<AudioBranch>>), CaptureError> {
    let installed = |name: &str| gst::ElementFactory::find(name).is_some();
    if let Some(reason) = missing_encoder(spec.encoder, installed) {
        return Err(CaptureError::NoEncoder(reason));
    }
    let pipeline = gst::parse::launch(&describe(spec))
        .map_err(|e| CaptureError::Build(e.to_string()))?
        .downcast::<gst::Pipeline>()
        .map_err(|_| CaptureError::Build("description is not a pipeline".into()))?;
    pipeline.use_clock(Some(&gst::SystemClock::obtain()));
    connect(&pipeline, VIDEO_SINK, Stream::Video, shared, None)?;
    if spec.encoder == Encoder::X264 {
        time_keyframes(&pipeline, spec)?;
    }
    let branch = |name: &str, role| {
        let bin = pipeline
            .by_name(name)
            .ok_or_else(|| CaptureError::Build(format!("no bin named {name}")))?;
        Ok(AudioBranch::new(bin, role))
    };
    let mut audio = Vec::new();
    for (i, source) in spec.audio.iter().enumerate() {
        audio.push(branch(&audio_bin(i), source.role())?);
        // Per source, so a mix keeps a waveform for each (ADR 0020, 0022).
        if let Some(element) = pipeline.by_name(&metered(spec, i)) {
            let window = lock(&shared.buffer).config().window;
            shared.meters.attach(&element, source.role(), window);
        }
    }
    if spec.mixes() {
        let mixer = branch(MIX_BIN, AudioRole::Mixed)?;
        mixer.mix(&audio);
        for (i, source) in audio.iter().enumerate() {
            end_with_its_stream(&pipeline, &audio_out(i), source)?;
        }
        // First, so it is also stopped first: a source may be waiting in it.
        audio.insert(0, mixer);
    }
    // Without a mixer every branch has its own track; with one, only the
    // mixer does.
    for (i, branch) in audio.iter().take(spec.audio_tracks().len()).enumerate() {
        let stream = Stream::Audio(i);
        connect(&pipeline, &audio_sink(i), stream, shared, Some(branch))?;
    }
    let vsrc = pipeline
        .by_name("vsrc")
        .ok_or_else(|| CaptureError::Build("no video source named vsrc".into()))?;
    let vsrc_pad = vsrc
        .static_pad("src")
        .ok_or_else(|| CaptureError::Build("video source has no src pad".into()))?;
    if matches!(spec.video, VideoSource::PipeWire { .. }) {
        let encoder = spec.encoder;
        // ADR 0017: say which memory path the stream negotiated, so a CPU
        // copy is never silent.
        vsrc_pad.connect_notify(Some("caps"), move |pad, _| {
            if let Some(caps) = pad.current_caps() {
                eprintln!("furikaerukoto: {}", describe_video_input(&caps, encoder));
            }
        });
    }
    let bus = pipeline
        .bus()
        .ok_or_else(|| CaptureError::Build("pipeline has no bus".into()))?;
    let weak = Arc::downgrade(shared);
    let vsrc = vsrc.downgrade();
    let vsrc_pad = vsrc_pad.downgrade();
    let branches: Vec<_> = audio.iter().map(Arc::downgrade).collect();
    bus.set_sync_handler(move |_, message| {
        let reason = match message.view() {
            gst::MessageView::Error(e) => {
                let debug = e.debug().map(|d| format!(" ({d})")).unwrap_or_default();
                let reason = format!("{}{debug}", e.error());
                let branch = message.src().and_then(|src| {
                    let mut live = branches.iter().filter_map(Weak::upgrade);
                    live.find(|b| b.contains(src))
                });
                if let Some(branch) = branch {
                    branch.fail(&reason);
                    return gst::BusSyncReply::Drop;
                }
                let from_vsrc = vsrc
                    .upgrade()
                    .is_some_and(|v| message.src() == Some(v.upcast_ref::<gst::Object>()));
                Some(if from_vsrc {
                    let negotiated = vsrc_pad
                        .upgrade()
                        .is_some_and(|pad| pad.current_caps().is_some());
                    video_error(&reason, negotiated)
                } else {
                    reason
                })
            }
            // A live capture never ends on its own: the stream is gone.
            gst::MessageView::Eos(_) => Some(STREAM_ENDED.to_owned()),
            _ => None,
        };
        if let Some(reason) = reason
            && let Some(shared) = weak.upgrade()
        {
            lock(&shared.error).get_or_insert(reason);
        }
        gst::BusSyncReply::Drop
    });
    Ok((pipeline, audio))
}

/// Forces a keyframe whenever a GOP's time is up: software mode may drop
/// frames, and the encoder only counts the ones it gets (ADR 0023).
fn time_keyframes(pipeline: &gst::Pipeline, spec: &PipelineSpec) -> Result<(), CaptureError> {
    let pads = pipeline
        .by_name("venc")
        .and_then(|e| Some((e.static_pad("sink")?, e.static_pad("src")?)));
    let (sink, src) =
        pads.ok_or_else(|| CaptureError::Build("no video encoder named venc".into()))?;
    let src = src.downgrade();
    let timer = Mutex::new(KeyframeTimer::new(spec.gop_frames, spec.fps));
    sink.add_probe(gst::PadProbeType::BUFFER, move |_, info| {
        // Before the encoder sees the frame, so it applies to this one. Its
        // PTS is running time: videorate's segment starts at zero.
        if let Some(pts) = info.buffer().and_then(|b| b.pts())
            && lock(&timer).due(pts.nseconds())
            && let Some(src) = src.upgrade()
        {
            // As GstVideo's force-key-unit event; without a time it means
            // the next frame.
            let request = gst::Structure::builder("GstForceKeyUnit")
                .field("all-headers", true)
                .build();
            src.send_event(gst::event::CustomUpstream::new(request));
        }
        gst::PadProbeReturn::Ok
    });
    Ok(())
}

/// The element where the raw audio of source `i` arrives on its own, ahead of
/// the mixer or its encoder.
fn metered(spec: &PipelineSpec, i: usize) -> String {
    if spec.mixes() {
        audio_out(i)
    } else {
        audio_encoder(i)
    }
}

/// Ends `source` when the element `name`, its last one, passes on an end of
/// stream. The mixer runs on without a word then, unlike an appsink.
fn end_with_its_stream(
    pipeline: &gst::Pipeline,
    name: &str,
    source: &Arc<AudioBranch>,
) -> Result<(), CaptureError> {
    let pad = pipeline
        .by_name(name)
        .and_then(|e| e.static_pad("src"))
        .ok_or_else(|| CaptureError::Build(format!("no audio output named {name}")))?;
    let source = Arc::downgrade(source);
    pad.add_probe(gst::PadProbeType::EVENT_DOWNSTREAM, move |_, info| {
        if info
            .event()
            .is_some_and(|e| e.type_() == gst::EventType::Eos)
            && let Some(source) = source.upgrade()
        {
            source.fail("the audio stream ended");
        }
        gst::PadProbeReturn::Ok
    });
    Ok(())
}

/// One log line on the video input's memory path (ADR 0017).
#[must_use]
pub fn describe_video_input(caps: &gst::Caps, encoder: Encoder) -> String {
    let field = |name: &str| {
        caps.structure(0)
            .and_then(|s| s.get::<String>(name).ok())
            .unwrap_or_else(|| "unknown format".to_owned())
    };
    let dmabuf = caps
        .features(0)
        .is_some_and(|f| f.contains("memory:DMABuf"));
    if dmabuf {
        let format = caps
            .structure(0)
            .and_then(|s| s.get::<String>("drm-format").ok())
            .unwrap_or_else(|| field("format"));
        format!("capturing via DMA-BUF ({format})")
    } else {
        let use_ = if encoder == Encoder::X264 {
            "encoded on the CPU"
        } else {
            "copied to the GPU"
        };
        format!(
            "capturing via shared memory ({}); frames are {use_}",
            field("format")
        )
    }
}

/// The error to report for `reason`, posted by the video source. Before
/// the source negotiated caps, the stream and the pipeline had no format in
/// common; [`NO_USABLE_FORMAT`] says so in words the tray can show, with the
/// raw reason kept for the journal.
#[must_use]
pub fn video_error(reason: &str, negotiated: bool) -> String {
    if negotiated {
        reason.to_owned()
    } else {
        format!("{NO_USABLE_FORMAT} ({reason})")
    }
}

/// Sets video PLAYING and waits until it is reached or failed, then starts
/// the audio branches without waiting for them. Their first packets may be a
/// fraction of a second younger than the video's.
fn play(
    pipeline: &gst::Pipeline,
    audio: &[Arc<AudioBranch>],
    shared: &Shared,
) -> Result<(), CaptureError> {
    let failed = |what: String| {
        let _ = pipeline.set_state(gst::State::Null);
        CaptureError::Start(lock(&shared.error).clone().unwrap_or(what))
    };
    pipeline
        .set_state(gst::State::Playing)
        .map_err(|e| failed(e.to_string()))?;
    let (result, _, _) = pipeline.state(gst::ClockTime::from_seconds(5));
    result.map_err(|e| failed(e.to_string()))?;
    // Not earlier, so a failed start leaves no branch behind.
    audio.iter().for_each(|b| b.start(pipeline));
    Ok(())
}

/// Pushes every sample of the appsink `name` into the ring buffer, for an
/// audio stream as long as its `branch` is live.
fn connect(
    pipeline: &gst::Pipeline,
    name: &str,
    stream: Stream,
    shared: &Arc<Shared>,
    branch: Option<&Arc<AudioBranch>>,
) -> Result<(), CaptureError> {
    let sink = pipeline
        .by_name(name)
        .and_then(|e| e.downcast::<gst_app::AppSink>().ok())
        .ok_or_else(|| CaptureError::Build(format!("no appsink named {name}")))?;
    if branch.is_some() {
        // No preroll: it would take the playing pipeline back to PAUSED.
        sink.set_property("async", false);
    }
    let ended = Arc::downgrade(shared);
    // Weak: a branch still starting when the capture is dropped must not
    // keep the buffer.
    let shared = ended.clone();
    let branch = branch.map(Arc::downgrade);
    let ended_branch = branch.clone();
    let idx = index(stream);
    sink.set_callbacks(
        gst_app::AppSinkCallbacks::builder()
            .new_sample(move |sink| {
                let sample = sink.pull_sample().map_err(|_| gst::FlowError::Eos)?;
                let shared = shared.upgrade().ok_or(gst::FlowError::Eos)?;
                if let Some(caps) = sample.caps() {
                    lock(&shared.caps)[idx] = Some(caps.to_owned());
                }
                let Some(packet) = sample_to_packet(&sample) else {
                    shared.dropped.fetch_add(1, Ordering::Relaxed);
                    return Ok(gst::FlowSuccess::Ok);
                };
                let now = sink
                    .current_running_time()
                    .map_or(packet.end(), gst::ClockTime::nseconds);
                let mut buffer = lock(&shared.buffer);
                // Checked under the lock: `restart` clears the buffer after
                // it stopped the branches.
                if let Some(branch) = &branch
                    && !branch.upgrade().is_some_and(|b| b.is_live())
                {
                    return Err(gst::FlowError::Eos);
                }
                let pushed = match stream {
                    Stream::Video => {
                        *lock(&shared.last_video) = Some(Instant::now());
                        buffer.push_video(packet, now)
                    }
                    Stream::Audio(i) => buffer.push_audio(i, packet, now),
                };
                if pushed.is_err() {
                    shared.dropped.fetch_add(1, Ordering::Relaxed);
                }
                Ok(gst::FlowSuccess::Ok)
            })
            .eos(move |_| {
                // The pipeline posts EOS only once every sink has it; the
                // video stream ending alone already ends the capture.
                if let Some(branch) = &ended_branch {
                    if let Some(branch) = branch.upgrade() {
                        branch.fail("the audio stream ended");
                    }
                } else if let Some(shared) = ended.upgrade() {
                    lock(&shared.error).get_or_insert_with(|| STREAM_ENDED.to_owned());
                }
            })
            .build(),
    );
    Ok(())
}

#[cfg(test)]
mod tests {
    use std::thread::sleep;

    use furikaerukoto_core::packet::{Nanos, SECOND};

    use super::*;
    use crate::pipeline::{AudioRole, AudioSource, Encoder, VideoSource};

    fn spec(audio: usize) -> PipelineSpec {
        PipelineSpec {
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
            audio: [AudioRole::System, AudioRole::Microphone]
                .into_iter()
                .take(audio)
                .enumerate()
                .map(|(i, role)| AudioSource::Test {
                    freq: 440 * (u32::try_from(i).unwrap() + 1),
                    role,
                })
                .collect(),
            mix: false,
        }
    }

    fn config() -> ReplayConfig {
        ReplayConfig {
            window: 60 * SECOND,
            memory_cap: usize::MAX,
        }
    }

    #[test]
    fn live_run_fills_buffer_with_running_time_packets() {
        let capture = Capture::start(spec(2), config()).unwrap();
        sleep(Duration::from_millis(3200));
        assert_eq!(capture.error(), None);
        assert_eq!(capture.dropped(), 0);
        let buffer = capture.buffer();
        let b = buffer.lock().unwrap();
        let video = b.video();
        assert!(video.len() > 100, "{} video packets", video.len());
        assert!(video.get(0).unwrap().keyframe);
        // CFR and frame-counted GOP: keyframes exactly 1 s apart.
        assert!(video.keyframe_count() >= 2);
        assert_eq!(
            video.keyframe_pts(1).unwrap() - video.keyframe_pts(0).unwrap(),
            SECOND
        );
        // Running time, not the encoder's 1000 h segment.
        assert!(video.end().unwrap() < 10 * SECOND);
        let vstart = video.first_pts().unwrap();
        for t in 0..2 {
            let audio = b.audio(t).unwrap();
            assert!(audio.len() > 50, "track {t}: {} packets", audio.len());
            assert!(audio.end().unwrap() < 10 * SECOND);
            let astart = audio.first_pts().unwrap();
            // Audio starts once the encoder delivered its first frame.
            assert!(
                astart >= vstart && astart - vstart < SECOND,
                "track {t}: audio from {astart}, video from {vstart}"
            );
        }
    }

    #[test]
    fn audio_shares_the_base_time_of_video() {
        // ADR 0004: running times are only comparable with one base time.
        let capture = Capture::start(spec(2), config()).unwrap();
        sleep(Duration::from_millis(800));
        let base = capture.pipeline.base_time();
        assert!(base.is_some());
        for name in ["venc", "asrc0", "aenc0", "asrc1", "aenc1"] {
            let element = capture.pipeline.by_name(name).unwrap();
            assert_eq!(element.base_time(), base, "{name}");
        }
    }

    #[test]
    fn levels_follow_the_buffer_by_role() {
        let capture = Capture::start(spec(2), config()).unwrap();
        sleep(Duration::from_millis(2200));
        let now = capture.running_time().unwrap();
        let levels = capture.levels(now);
        let first = capture.buffer().lock().unwrap().video().first_pts();
        assert_eq!(levels.first, first.unwrap() / (SECOND / 10));
        let roles: Vec<_> = levels.tracks.iter().map(|t| t.0).collect();
        assert_eq!(roles, ["system", "microphone"]);
        for (role, track) in &levels.tracks {
            let buckets = now / (SECOND / 10) + 1 - levels.first;
            assert_eq!(track.len() as u64, buckets, "{role}");
            // audiotestsrc's sine is at 0.8 of full scale (-1.9 dB); the
            // newest buckets may still be on their way.
            let settled = &track[1..track.len() - 5];
            assert!(settled.iter().all(|&l| l > 235), "{role}: {track:?}");
        }
    }

    #[test]
    fn levels_show_silence_where_it_was_silent() {
        // audiotestsrc's ticks: a 10 ms beep every 500 ms, silence between.
        let mut s = spec(1);
        s.audio = vec![AudioSource::Test {
            freq: 440,
            role: AudioRole::Microphone,
        }];
        let capture = Capture::start(s, config()).unwrap();
        let source = capture.pipeline.by_name("asrc0").unwrap();
        source.set_property_from_str("wave", "ticks");
        source.set_property("tick-interval", SECOND / 2);
        source.set_property("sine-periods-per-tick", 4_u32);
        sleep(Duration::from_millis(3200));
        let levels = capture.levels(capture.running_time().unwrap());
        assert_eq!(levels.tracks.len(), 1);
        let (role, track) = &levels.tracks[0];
        assert_eq!(*role, "microphone");
        let settled = &track[5..track.len() - 5];
        let loud = settled.iter().filter(|&&l| l > 200).count();
        let silent = settled.iter().filter(|&&l| l == 0).count();
        assert!((3..=10).contains(&loud), "{track:?}");
        assert!(silent >= settled.len() / 2, "{track:?}");
    }

    #[test]
    fn no_audio_has_no_levels_and_a_restart_forgets_them() {
        let capture = Capture::start(spec(0), config()).unwrap();
        sleep(Duration::from_millis(600));
        assert!(capture.levels(SECOND).tracks.is_empty());

        let mut capture = Capture::start(spec(1), config()).unwrap();
        sleep(Duration::from_millis(1500));
        assert!(!capture.levels(SECOND).tracks.is_empty());
        capture.restart().unwrap();
        let now = capture.running_time().unwrap();
        let held = capture.levels(now).tracks.first().map_or(0, |t| t.1.len());
        assert!(held < 5, "{held} buckets right after a restart");
    }

    #[test]
    fn snapshot_last_keeps_whole_gops_of_the_span() {
        let capture = Capture::start(spec(1), config()).unwrap();
        sleep(Duration::from_millis(4500));
        let now = capture.running_time().unwrap();
        let clip = capture.snapshot_last(now, 2 * SECOND).unwrap();
        let first = &clip.video.packets[0];
        assert!(first.keyframe);
        assert!(first.pts <= now - 2 * SECOND && first.pts > now - 3 * SECOND - SECOND / 10);
        let all = capture.snapshot(now).unwrap();
        assert!(all.video.packets.len() > clip.video.packets.len());
        assert_eq!(
            clip.system.unwrap().packets[0].pts / SECOND,
            first.pts / SECOND
        );
    }

    #[test]
    fn caps_carry_codec_data() {
        let capture = Capture::start(spec(1), config()).unwrap();
        sleep(Duration::from_millis(1500));
        for stream in [Stream::Video, Stream::Audio(0)] {
            let caps = capture.caps(stream).unwrap_or_else(|| panic!("{stream:?}"));
            let s = caps.structure(0).unwrap();
            assert!(s.has_field("codec_data"), "{stream:?}: {caps}");
        }
        assert!(capture.caps(Stream::Audio(1)).is_none());
    }

    #[test]
    fn running_time_advances() {
        let capture = Capture::start(spec(0), config()).unwrap();
        let a = capture.running_time().unwrap();
        sleep(Duration::from_millis(300));
        let b = capture.running_time().unwrap();
        assert!(b > a);
    }

    #[test]
    fn restart_clears_and_refills_buffer() {
        let mut capture = Capture::start(spec(1), config()).unwrap();
        sleep(Duration::from_millis(1500));
        assert!(capture.buffer().lock().unwrap().bytes() > 0);
        capture.restart().unwrap();
        assert!(capture.buffer().lock().unwrap().bytes() < 4096);
        sleep(Duration::from_millis(1500));
        let buffer = capture.buffer();
        let b = buffer.lock().unwrap();
        assert!(b.video().len() > 30);
        assert!(
            b.video().end().unwrap() < 3 * SECOND,
            "running time restarted"
        );
    }

    #[test]
    fn pipeline_error_is_reported() {
        // Width 0 cannot be negotiated.
        let mut s = spec(0);
        s.video = VideoSource::Test {
            width: 0,
            height: 180,
            frames: None,
        };
        match Capture::start(s, config()) {
            Err(_) => {}
            Ok(capture) => {
                sleep(Duration::from_millis(1000));
                assert!(capture.error().is_some());
            }
        }
    }

    #[test]
    fn end_of_stream_is_reported_as_an_error() {
        let capture = Capture::start(spec(0), config()).unwrap();
        sleep(Duration::from_millis(300));
        assert_eq!(capture.error(), None);
        capture.pipeline.send_event(gst::event::Eos::new());
        sleep(Duration::from_millis(500));
        assert_eq!(capture.error().as_deref(), Some(STREAM_ENDED));
    }

    #[test]
    fn stalled_video_is_reported_as_an_error() {
        let mut capture = Capture::start(spec(0), config()).unwrap();
        capture.set_stall_timeout(Duration::from_millis(800));
        sleep(Duration::from_millis(400));
        assert_eq!(capture.error(), None);
        // From now on no frame reaches the encoder, as when a PipeWire
        // stream stops without an error.
        let rate = capture.pipeline.by_name("vrate").unwrap();
        rate.static_pad("sink")
            .unwrap()
            .add_probe(gst::PadProbeType::BUFFER, |_, _| gst::PadProbeReturn::Drop);
        sleep(Duration::from_millis(1500));
        assert_eq!(capture.error().as_deref(), Some(STREAM_STALLED));
    }

    #[test]
    fn test_source_that_ends_is_reported() {
        let mut s = spec(0);
        s.video = VideoSource::Test {
            width: 320,
            height: 180,
            frames: Some(20),
        };
        let capture = Capture::start(s, config()).unwrap();
        sleep(Duration::from_millis(1500));
        assert_eq!(capture.error().as_deref(), Some(STREAM_ENDED));
    }

    /// Fails when it is started.
    const NO_SOURCE: &str = "filesrc location=/nonexistent/furikaerukoto";
    /// Fails after 30 buffers (0.7 s).
    const DYING_SOURCE: &str = "audiotestsrc is-live=true ! identity error-after=30";

    /// System audio works, the microphone is `source`.
    fn spec_with_mic(source: &'static str) -> PipelineSpec {
        let mut s = spec(1);
        s.audio
            .push(AudioSource::Custom(source, AudioRole::Microphone));
        s
    }

    /// Video and system audio reach the present, no matter what happened to
    /// the microphone.
    fn assert_still_capturing(capture: &Capture) {
        assert_eq!(capture.error(), None);
        let now = capture.running_time().unwrap();
        let buffer = capture.buffer();
        let b = buffer.lock().unwrap();
        let (video, system) = (b.video().end().unwrap(), b.audio(0).unwrap().end().unwrap());
        assert!(now < video + SECOND / 2, "video at {video}, now {now}");
        assert!(now < system + SECOND / 2, "system at {system}, now {now}");
    }

    #[test]
    fn audio_source_failing_at_start_costs_only_its_track() {
        let capture = Capture::start(spec_with_mic(NO_SOURCE), config()).unwrap();
        sleep(Duration::from_millis(2000));
        assert_still_capturing(&capture);
        let lost = capture.lost_audio();
        assert_eq!(lost.len(), 1, "{lost:?}");
        assert_eq!(lost[0].0, AudioRole::Microphone);
        assert!(lost[0].1.contains("/nonexistent/furikaerukoto"), "{lost:?}");
        let clip = capture.snapshot(capture.running_time().unwrap()).unwrap();
        assert!(clip.system.is_some());
        assert!(clip.microphone.is_none());
    }

    #[test]
    fn capture_starts_when_every_audio_source_fails() {
        let mut s = spec_with_mic(NO_SOURCE);
        s.audio[0] = AudioSource::Custom(NO_SOURCE, AudioRole::System);
        let capture = Capture::start(s, config()).unwrap();
        sleep(Duration::from_millis(1500));
        assert_eq!(capture.error(), None);
        assert_eq!(capture.lost_audio().len(), 2);
        let clip = capture.snapshot(capture.running_time().unwrap()).unwrap();
        assert!(clip.system.is_none() && clip.microphone.is_none());
    }

    #[test]
    fn audio_source_failing_later_keeps_its_track_up_to_then() {
        let capture = Capture::start(spec_with_mic(DYING_SOURCE), config()).unwrap();
        sleep(Duration::from_millis(3000));
        assert_still_capturing(&capture);
        let lost = capture.lost_audio();
        assert_eq!(lost.len(), 1, "{lost:?}");
        assert!(lost[0].1.contains("Failed after iterations"), "{lost:?}");
        let clip = capture.snapshot(capture.running_time().unwrap()).unwrap();
        let mic = clip.microphone.expect("the part before the failure");
        let end = mic.packets.last().unwrap().end();
        assert!((SECOND / 4..SECOND * 3 / 2).contains(&end), "ends at {end}");
    }

    #[test]
    fn audio_source_that_hangs_delays_neither_start_nor_stop() {
        hanging_microphone("separate", spec_with_mic, assert_still_capturing);
    }

    #[test]
    fn mix_does_not_wait_for_a_source_that_hangs() {
        hanging_microphone("mixed", mixed_with, |capture| {
            assert_mix_goes_on(capture);
        });
    }

    fn hanging_microphone(name: &str, spec: fn(&'static str) -> PipelineSpec, check: fn(&Capture)) {
        // Opening a FIFO nobody writes to blocks, as pipewiresrc does for
        // 30 s when nothing links it.
        let dir =
            std::env::temp_dir().join(format!("furikaerukoto-fifo-{name}-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let fifo = dir.join("mic");
        let made = std::process::Command::new("mkfifo").arg(&fifo).status();
        assert!(made.unwrap().success());
        let source = format!("filesrc location={}", fifo.display());

        // On a thread, so a hang fails the test instead of blocking it.
        let (tx, rx) = std::sync::mpsc::channel();
        std::thread::spawn(move || {
            let capture = Capture::start(spec(source.leak()), config()).unwrap();
            tx.send("started").unwrap();
            sleep(Duration::from_millis(1500));
            check(&capture);
            tx.send("captured").unwrap();
            drop(capture);
            tx.send("stopped").unwrap();
        });
        let steps: Vec<_> = (0..3)
            .map_while(|_| rx.recv_timeout(Duration::from_secs(5)).ok())
            .collect();
        // Lets the blocked open() return.
        let _ = std::fs::OpenOptions::new()
            .read(true)
            .write(true)
            .open(&fifo);
        let _ = std::fs::remove_dir_all(&dir);
        assert_eq!(steps, ["started", "captured", "stopped"]);
    }

    #[test]
    fn video_failure_is_reported_even_if_audio_fails_too() {
        let mut s = spec_with_mic(NO_SOURCE);
        // Width 0 cannot be negotiated.
        s.video = VideoSource::Test {
            width: 0,
            height: 180,
            frames: None,
        };
        let reason = match Capture::start(s, config()) {
            Err(e) => e.to_string(),
            Ok(capture) => {
                sleep(Duration::from_millis(1000));
                capture.error().expect("video failed")
            }
        };
        assert!(!reason.contains("/nonexistent"), "{reason}");
    }

    /// 440 Hz as system audio mixed with `source` as the microphone.
    fn mixed_with(source: &'static str) -> PipelineSpec {
        PipelineSpec {
            mix: true,
            ..spec_with_mic(source)
        }
    }

    /// A healthy microphone at 880 Hz. Quiet, so that the mix with system
    /// audio (0.8) stays below full scale: above it, `FFmpeg` 7's AAC encoder
    /// (Debian 13) turns the whole mix down, newer ones don't.
    const MIC: &str = "audiotestsrc name=mic is-live=true freq=880 volume=0.1";

    /// Left channel of `track` at 48 kHz.
    fn decode(track: &Track) -> Vec<f32> {
        let p = gst::parse::launch(
            "appsrc name=in format=time ! avdec_aac ! audioconvert \
             ! audio/x-raw,format=F32LE,channels=2,layout=interleaved ! appsink name=out sync=false",
        )
        .unwrap()
        .downcast::<gst::Pipeline>()
        .unwrap();
        let src: gst_app::AppSrc = p.by_name("in").unwrap().downcast().unwrap();
        src.set_max_bytes(0);
        src.set_caps(Some(&track.caps));
        p.set_state(gst::State::Playing).unwrap();
        for packet in &track.packets {
            // A new buffer, without the encoder's clipping metadata: with
            // GStreamer 1.28.10 it makes avdec_aac skip everything. mp4mux
            // doesn't store it.
            let bytes = packet.payload.0.map_readable().unwrap().to_vec();
            let mut buffer = gst::Buffer::from_slice(bytes);
            let b = buffer.get_mut().unwrap();
            b.set_pts(gst::ClockTime::from_nseconds(packet.pts));
            b.set_duration(gst::ClockTime::from_nseconds(packet.duration));
            src.push_buffer(buffer).unwrap();
        }
        src.end_of_stream().unwrap();
        let out: gst_app::AppSink = p.by_name("out").unwrap().downcast().unwrap();
        let mut samples = Vec::new();
        while let Ok(sample) = out.pull_sample() {
            let map = sample.buffer().unwrap().map_readable().unwrap();
            samples.extend(
                map.as_chunks::<8>()
                    .0
                    .iter()
                    .map(|f| f32::from_le_bytes([f[0], f[1], f[2], f[3]])),
            );
        }
        p.set_state(gst::State::Null).unwrap();
        samples
    }

    /// Amplitude of `freq` in each 100 ms of `samples`.
    #[allow(clippy::cast_precision_loss)]
    fn tone(samples: &[f32], freq: f32) -> Vec<f32> {
        samples
            .as_chunks::<4800>()
            .0
            .iter()
            .map(|chunk| {
                let (mut re, mut im) = (0.0, 0.0);
                for (n, s) in chunk.iter().enumerate() {
                    let a = std::f32::consts::TAU * freq * n as f32 / 48_000.0;
                    re += s * a.cos();
                    im += s * a.sin();
                }
                2.0 * re.hypot(im) / 4800.0
            })
            .collect()
    }

    fn present(amplitude: f32) -> bool {
        (0.7..0.9).contains(&amplitude)
    }

    /// Like `present`, for the quieter microphone.
    fn mic_present(amplitude: f32) -> bool {
        (0.08..0.12).contains(&amplitude)
    }

    fn mixed_clip(capture: &Capture) -> Track {
        let clip = capture.snapshot(capture.running_time().unwrap()).unwrap();
        assert!(clip.system.is_none() && clip.microphone.is_none());
        clip.mixed.expect("a mixed track")
    }

    /// AAC packets back to back, as MP4 players play them.
    fn assert_no_holes(track: &Track) {
        for w in track.packets.windows(2) {
            let gap = w[1].pts.abs_diff(w[0].end());
            assert!(gap < 1_000_000, "{gap} ns between packets");
        }
    }

    /// The mix reaches the present and has system audio throughout.
    fn assert_mix_goes_on(capture: &Capture) -> Vec<f32> {
        assert_eq!(capture.error(), None);
        let now = capture.running_time().unwrap();
        let track = mixed_clip(capture);
        let end = track.packets.last().unwrap().end();
        assert!(now < end + SECOND / 2, "mix at {end}, now {now}");
        assert_no_holes(&track);
        let samples = decode(&track);
        let system = tone(&samples, 440.0);
        let inner = &system[2..system.len() - 1];
        assert!(inner.iter().all(|&a| present(a)), "{system:?}");
        samples
    }

    #[test]
    fn mix_has_both_sources_in_one_track() {
        let capture = Capture::start(mixed_with(MIC), config()).unwrap();
        sleep(Duration::from_millis(2500));
        assert_eq!(capture.buffer().lock().unwrap().audio_tracks(), 1);
        assert_eq!(capture.lost_audio(), []);
        assert_eq!(capture.dropped(), 0);
        let mic = tone(&assert_mix_goes_on(&capture), 880.0);
        assert!(mic.len() > 15);
        let inner = &mic[3..mic.len() - 1];
        assert!(inner.iter().all(|&a| mic_present(a)), "{mic:?}");
        // As close to the first video frame as an unmixed track.
        let buffer = capture.buffer();
        let b = buffer.lock().unwrap();
        let (video, audio) = (
            b.video().first_pts().unwrap(),
            b.audio(0).unwrap().first_pts().unwrap(),
        );
        assert!(
            audio >= video && audio - video < SECOND,
            "{audio} vs {video}"
        );
    }

    /// When a click made every second is heard, by the timestamps of the
    /// track, relative to when the source made it.
    fn click_delay(mix: bool) -> f64 {
        let capture = Capture::start(
            PipelineSpec {
                mix,
                ..spec_with_mic("audiotestsrc name=mic is-live=true wave=silence")
            },
            config(),
        )
        .unwrap();
        let source = capture.pipeline.by_name("asrc0").unwrap();
        source.set_property_from_str("wave", "ticks");
        let first = Arc::new(Mutex::new(None));
        let seen = Arc::clone(&first);
        let pad = source.static_pad("src").unwrap();
        pad.add_probe(gst::PadProbeType::BUFFER, move |_, info| {
            // Ticks fall on whole seconds since the first sample.
            if let Some(b) = info.buffer() {
                lock(&seen).get_or_insert_with(|| b.pts().unwrap().nseconds());
            }
            gst::PadProbeReturn::Ok
        });
        sleep(Duration::from_millis(3200));
        let clip = capture.snapshot(capture.running_time().unwrap()).unwrap();
        let track = if mix { clip.mixed } else { clip.system }.unwrap();
        let samples = decode(&track);
        // Skip the start: the wave was still a sine there.
        let from = 48_000;
        let click = from + samples[from..].iter().position(|s| s.abs() > 0.2).unwrap();
        #[allow(clippy::cast_precision_loss)]
        let heard = track.packets[0].pts as f64 / 1e9 + click as f64 / 48_000.0;
        #[allow(clippy::cast_precision_loss)]
        let made = lock(&first).unwrap() as f64 / 1e9;
        (heard - made).rem_euclid(1.0)
    }

    #[test]
    fn mixing_does_not_shift_the_audio() {
        let (separate, mixed) = (click_delay(false), click_delay(true));
        eprintln!("click delay: separate {separate:.4} s, mixed {mixed:.4} s");
        assert!((separate - mixed).abs() < 0.010, "{separate} {mixed}");
    }

    #[test]
    fn mix_survives_a_source_that_fails_at_start() {
        let capture = Capture::start(mixed_with(NO_SOURCE), config()).unwrap();
        sleep(Duration::from_millis(2500));
        assert_mix_goes_on(&capture);
        let lost = capture.lost_audio();
        assert_eq!(lost.len(), 1, "{lost:?}");
        assert_eq!(lost[0].0, AudioRole::Microphone);
    }

    #[test]
    fn mix_survives_a_source_that_fails_later() {
        let capture = Capture::start(
            mixed_with("audiotestsrc is-live=true freq=880 volume=0.1 ! identity error-after=60"),
            config(),
        )
        .unwrap();
        sleep(Duration::from_millis(4000));
        let mic = tone(&assert_mix_goes_on(&capture), 880.0);
        assert!(mic_present(mic[5]), "{mic:?}");
        assert!(mic[mic.len() - 3] < 0.01, "{mic:?}");
        assert_eq!(capture.lost_audio().len(), 1);
    }

    #[test]
    fn mix_goes_on_while_a_source_stalls_and_takes_it_back() {
        let capture = Capture::start(mixed_with(MIC), config()).unwrap();
        sleep(Duration::from_millis(1500));
        let pad = capture.pipeline.by_name("mic").unwrap();
        let pad = pad.static_pad("src").unwrap();
        let stall = pad
            .add_probe(gst::PadProbeType::BUFFER, |_, _| gst::PadProbeReturn::Drop)
            .unwrap();
        sleep(Duration::from_millis(1500));
        assert_mix_goes_on(&capture);
        pad.remove_probe(stall);
        sleep(Duration::from_millis(1500));
        assert_eq!(capture.lost_audio(), []);
        let mic = tone(&assert_mix_goes_on(&capture), 880.0);
        let silent = mic.iter().filter(|&&a| a < 0.01).count();
        assert!((12..=17).contains(&silent), "{mic:?}");
        assert!(
            mic_present(mic[5]) && mic_present(mic[mic.len() - 3]),
            "{mic:?}"
        );
    }

    #[test]
    fn mix_without_any_source_is_no_track() {
        let mut s = mixed_with(NO_SOURCE);
        s.audio[0] = AudioSource::Custom(NO_SOURCE, AudioRole::System);
        let capture = Capture::start(s, config()).unwrap();
        sleep(Duration::from_millis(1500));
        assert_eq!(capture.error(), None);
        let clip = capture.snapshot(capture.running_time().unwrap()).unwrap();
        assert!(clip.mixed.is_none());
    }

    #[test]
    fn mix_ends_with_its_last_source() {
        let mut s = mixed_with(DYING_SOURCE);
        s.audio[0] = AudioSource::Custom(DYING_SOURCE, AudioRole::System);
        let capture = Capture::start(s, config()).unwrap();
        sleep(Duration::from_millis(3000));
        assert_eq!(capture.error(), None);
        let roles: Vec<_> = capture.lost_audio().into_iter().map(|l| l.0).collect();
        assert_eq!(
            roles,
            [AudioRole::Mixed, AudioRole::System, AudioRole::Microphone]
        );
        // The part before is kept; no silence is recorded after it.
        let end = mixed_clip(&capture).packets.last().unwrap().end();
        assert!(end < 2 * SECOND, "ends at {end}");
    }

    #[test]
    fn mix_has_levels_for_each_source() {
        let capture = Capture::start(
            mixed_with("audiotestsrc is-live=true wave=silence"),
            config(),
        )
        .unwrap();
        sleep(Duration::from_millis(2000));
        let levels = capture.levels(capture.running_time().unwrap());
        let roles: Vec<_> = levels.tracks.iter().map(|t| t.0).collect();
        assert_eq!(roles, ["system", "microphone"]);
        let settled = |i: usize| {
            let track = &levels.tracks[i].1;
            track[5..track.len() - 5].to_vec()
        };
        assert!(settled(0).iter().all(|&l| l > 235), "{levels:?}");
        assert!(settled(1).iter().all(|&l| l == 0), "{levels:?}");
    }

    #[test]
    fn mix_notices_sources_that_end() {
        const ENDING: &str = "audiotestsrc is-live=true freq=880 volume=0.1 num-buffers=30";
        let capture = Capture::start(mixed_with(ENDING), config()).unwrap();
        sleep(Duration::from_millis(2500));
        assert_mix_goes_on(&capture);
        let ended = "the audio stream ended".to_owned();
        assert_eq!(capture.lost_audio(), [(AudioRole::Microphone, ended)]);

        let mut s = mixed_with(ENDING);
        s.audio[0] = AudioSource::Custom(ENDING, AudioRole::System);
        let capture = Capture::start(s, config()).unwrap();
        sleep(Duration::from_millis(2500));
        assert_eq!(capture.lost_audio().len(), 3);
        let end = mixed_clip(&capture).packets.last().unwrap().end();
        assert!(end < 2 * SECOND, "ends at {end}");
    }

    #[test]
    fn stopping_and_restarting_a_mix_loses_no_source() {
        let mut capture = Capture::start(mixed_with(MIC), config()).unwrap();
        for _ in 0..5 {
            sleep(Duration::from_millis(400));
            let branches = capture.audio.clone();
            capture.restart().unwrap();
            assert!(branches.iter().all(|b| b.failure().is_none()));
        }
        sleep(Duration::from_millis(2000));
        assert_eq!(capture.lost_audio(), []);
        let mic = tone(&assert_mix_goes_on(&capture), 880.0);
        assert!(mic_present(mic[mic.len() - 3]), "{mic:?}");
    }

    #[test]
    fn restart_brings_a_lost_audio_track_back() {
        let mut capture = Capture::start(spec_with_mic(DYING_SOURCE), config()).unwrap();
        sleep(Duration::from_millis(1500));
        assert_eq!(capture.lost_audio().len(), 1);
        capture.restart().unwrap();
        assert_eq!(capture.lost_audio(), []);
        sleep(Duration::from_millis(500));
        let buffer = capture.buffer();
        assert!(buffer.lock().unwrap().audio(1).unwrap().len() > 5);
    }

    /// ADR 0023: with an encoder slower than the frame rate, software mode
    /// drops frames; delay, sync and the GOP length hold, and it recovers.
    #[test]
    fn a_slow_software_encoder_drops_frames_and_recovers() {
        /// What a picture's timestamp may be off by: one AAC frame.
        const AAC_FRAME: Nanos = 1024 * SECOND / 48_000;
        let mut s = spec(1);
        s.encoder = Encoder::X264;
        let capture = Capture::start(s, config()).unwrap();
        let by_name = |name: &str| capture.pipeline.by_name(name).unwrap();
        // Each picture carries the time it was made at.
        let vrate = by_name("vrate").static_pad("sink").unwrap();
        vrate.add_probe(gst::PadProbeType::BUFFER, |_, info| {
            let buffer = info.buffer_mut().unwrap().make_mut();
            let pts = buffer.pts().unwrap().nseconds();
            buffer.copy_from_slice(0, &pts.to_le_bytes()).unwrap();
            gst::PadProbeReturn::Ok
        });
        // The slow encoder: a wait per frame, so the test needs no CPU load.
        let delay_ms = Arc::new(AtomicU64::new(50));
        let worst_sync = Arc::new(AtomicU64::new(0));
        let (delay, worst) = (Arc::clone(&delay_ms), Arc::clone(&worst_sync));
        let venc = by_name("venc").static_pad("sink").unwrap();
        venc.add_probe(gst::PadProbeType::BUFFER, move |_, info| {
            let buffer = info.buffer().unwrap();
            let mut made = [0; 8];
            buffer.copy_to_slice(0, &mut made).unwrap();
            let made = u64::from_le_bytes(made);
            // The first frames may have passed before the stamp was in.
            if made < 60 * SECOND {
                let off = buffer.pts().unwrap().nseconds().abs_diff(made);
                worst.fetch_max(off, Ordering::Relaxed);
            }
            sleep(Duration::from_millis(delay.load(Ordering::Relaxed)));
            gst::PadProbeReturn::Ok
        });
        sleep(Duration::from_millis(500));
        let from = capture.running_time().unwrap();
        sleep(Duration::from_secs(4));

        let slow_end = capture.running_time().unwrap();
        assert_eq!(capture.error(), None);
        {
            let buffer = capture.buffer();
            let b = buffer.lock().unwrap();
            let video = b.video();
            let late = slow_end - video.end().unwrap();
            assert!(late < SECOND / 2, "video is {late} ns behind");
            let frames = (0..video.len())
                .filter(|&i| video.get(i).unwrap().pts >= from)
                .count();
            // 4 s at 60 fps are 240 frames; 50 ms each allow 80.
            assert!((20..=85).contains(&frames), "{frames} frames");
            for i in 1..video.keyframe_count() {
                let gop = video.keyframe_pts(i).unwrap() - video.keyframe_pts(i - 1).unwrap();
                assert!(gop < SECOND * 5 / 4, "GOP {i} lasts {gop} ns");
            }
            assert!(video.keyframe_count() >= 4);
            let audio = b.audio(0).unwrap();
            for i in 1..audio.len() {
                let gap = audio.get(i).unwrap().pts - audio.get(i - 1).unwrap().pts;
                assert!(gap.abs_diff(AAC_FRAME) < SECOND / 1000, "audio gap {gap}");
            }
            let late = slow_end - audio.end().unwrap();
            assert!(late < SECOND / 2, "audio is {late} ns behind");
        }

        delay_ms.store(0, Ordering::Relaxed);
        sleep(Duration::from_millis(2500));
        assert_eq!(capture.error(), None);
        let buffer = capture.buffer();
        let b = buffer.lock().unwrap();
        let video = b.video();
        let end = video.end().unwrap();
        let last_second = (0..video.len())
            .filter(|&i| video.get(i).unwrap().pts >= end - SECOND)
            .count();
        assert!(last_second >= 50, "{last_second} frames in the last second");
        let off = worst_sync.load(Ordering::Relaxed);
        assert!(off < AAC_FRAME, "a picture is {off} ns off its time");
        assert_eq!(capture.dropped(), 0);
    }

    #[test]
    fn software_mode_keeps_one_keyframe_a_second_at_full_speed() {
        let mut s = spec(0);
        s.encoder = Encoder::X264;
        let capture = Capture::start(s, config()).unwrap();
        sleep(Duration::from_millis(3500));
        let buffer = capture.buffer();
        let b = buffer.lock().unwrap();
        let keys: Vec<_> = (0..b.video().keyframe_count())
            .map(|i| b.video().keyframe_pts(i).unwrap())
            .collect();
        assert!(keys.len() >= 3, "{keys:?}");
        // Forced and frame-counted keyframes coincide, not one next to the
        // other. A busy machine may drop the exact frame.
        for pair in keys.windows(2) {
            let gop = pair[1] - pair[0];
            assert!(gop.abs_diff(SECOND) < SECOND / 10, "{keys:?}");
        }
    }

    /// Dev system only (needs a VA-API GPU): `cargo test -- --ignored`.
    #[test]
    #[ignore = "needs a VA-API GPU"]
    fn vaapi_encoder_feeds_the_buffer() {
        let mut s = spec(0);
        s.encoder = Encoder::VaH265;
        let capture = Capture::start(s, config()).unwrap();
        sleep(Duration::from_millis(2500));
        assert_eq!(capture.error(), None);
        let buffer = capture.buffer();
        let b = buffer.lock().unwrap();
        assert!(b.video().len() > 60);
        assert_eq!(
            b.video().keyframe_pts(1).unwrap() - b.video().keyframe_pts(0).unwrap(),
            SECOND
        );
    }

    fn caps(s: &str) -> gst::Caps {
        crate::init().unwrap();
        s.parse().unwrap()
    }

    #[test]
    fn dmabuf_input_is_described_with_its_modifier() {
        let c = caps(
            "video/x-raw(memory:DMABuf),format=DMA_DRM,drm-format=AR24:0x0200000018601b04,\
             width=1920,height=1080",
        );
        assert_eq!(
            describe_video_input(&c, Encoder::VaH265),
            "capturing via DMA-BUF (AR24:0x0200000018601b04)"
        );
    }

    #[test]
    fn system_memory_input_says_frames_are_copied() {
        // ADR 0017: the fallback must never be silent.
        let c = caps("video/x-raw,format=BGRx,width=1920,height=1080");
        assert_eq!(
            describe_video_input(&c, Encoder::VaH265),
            "capturing via shared memory (BGRx); frames are copied to the GPU"
        );
        assert_eq!(
            describe_video_input(&c, Encoder::X264),
            "capturing via shared memory (BGRx); frames are encoded on the CPU"
        );
    }

    #[test]
    fn video_error_before_negotiation_names_the_format_problem() {
        let raw = "stream error: no more input formats (gstpipewiresrc.c(933))";
        assert_eq!(
            video_error(raw, false),
            format!("{NO_USABLE_FORMAT} ({raw})")
        );
    }

    #[test]
    fn video_error_after_negotiation_is_kept() {
        let raw = "stream error: connection lost";
        assert_eq!(video_error(raw, true), raw);
    }
}
