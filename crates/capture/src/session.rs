//! A running capture: pipeline, appsinks and the shared ring buffer.

use std::fmt;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex, PoisonError};
use std::time::{Duration, Instant};

use furikaerukoto_core::packet::Nanos;
use furikaerukoto_core::replay::{ReplayBuffer, ReplayConfig};

use crate::gst;
use crate::gst::prelude::*;
use crate::gst_app;
use crate::packet::{GstPayload, sample_to_packet};
use crate::pipeline::{AudioRole, PipelineSpec, VIDEO_SINK, audio_sink, describe};
use crate::remux::{Clip, Track};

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
    /// The pipeline refused to start.
    Start(String),
}

impl fmt::Display for CaptureError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Build(e) => write!(f, "cannot build capture pipeline: {e}"),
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
        let tracks = spec.audio.len();
        let shared = Arc::new(Shared {
            buffer: Arc::new(Mutex::new(ReplayBuffer::new(buffer, tracks))),
            caps: Mutex::new(vec![None; tracks + 1]),
            dropped: AtomicU64::new(0),
            error: Mutex::new(None),
            audio_errors: Mutex::new(Vec::new()),
            last_video: Mutex::new(None),
            started: Mutex::new(Instant::now()),
        });
        let pipeline = build(&spec, &shared)?;
        play(&pipeline, &shared)?;
        Ok(Self {
            spec,
            pipeline,
            shared,
            stall_timeout: STALL_TIMEOUT,
        })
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

    /// Audio sources that failed (each loses its track; capture goes on).
    #[must_use]
    pub fn audio_errors(&self) -> Vec<String> {
        lock(&self.shared.audio_errors).clone()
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
    /// go to the clip's System and Microphone slots by their role.
    ///
    /// # Errors
    /// [`SnapshotError`] if there is nothing to save yet.
    pub fn snapshot(&self, now: Nanos) -> Result<Clip, SnapshotError> {
        let (selection, video, audio) = {
            let buffer = lock(&self.shared.buffer);
            let selection = buffer.select(now).map_err(|_| SnapshotError::NoVideo)?;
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
        };
        for (i, packets) in audio.into_iter().enumerate() {
            if packets.is_empty() {
                continue;
            }
            let slot = match self.spec.audio[i].role() {
                AudioRole::System => &mut clip.system,
                AudioRole::Microphone => &mut clip.microphone,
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
        let _ = self.pipeline.set_state(gst::State::Null);
        lock(&self.shared.buffer).clear();
        lock(&self.shared.caps).fill(None);
        *lock(&self.shared.error) = None;
        *lock(&self.shared.last_video) = None;
        *lock(&self.shared.started) = Instant::now();
        self.pipeline = build(&self.spec, &self.shared)?;
        play(&self.pipeline, &self.shared)
    }
}

impl Drop for Capture {
    fn drop(&mut self) {
        let _ = self.pipeline.set_state(gst::State::Null);
    }
}

/// [`Capture::error`] when the pipeline reached end of stream, for example
/// because the screen-cast session was closed.
pub const STREAM_ENDED: &str = "the capture stream ended";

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
    /// Failures of single audio sources; not fatal.
    audio_errors: Mutex<Vec<String>>,
    /// When the last video packet was stored.
    last_video: Mutex<Option<Instant>>,
    /// When the pipeline was (re)started.
    started: Mutex<Instant>,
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
/// connects the appsinks and records the first bus error.
fn build(spec: &PipelineSpec, shared: &Arc<Shared>) -> Result<gst::Pipeline, CaptureError> {
    let pipeline = gst::parse::launch(&describe(spec))
        .map_err(|e| CaptureError::Build(e.to_string()))?
        .downcast::<gst::Pipeline>()
        .map_err(|_| CaptureError::Build("description is not a pipeline".into()))?;
    pipeline.use_clock(Some(&gst::SystemClock::obtain()));
    connect(&pipeline, VIDEO_SINK, Stream::Video, shared)?;
    for i in 0..spec.audio.len() {
        connect(&pipeline, &audio_sink(i), Stream::Audio(i), shared)?;
    }
    let bus = pipeline
        .bus()
        .ok_or_else(|| CaptureError::Build("pipeline has no bus".into()))?;
    let weak = Arc::downgrade(shared);
    bus.set_sync_handler(move |_, message| {
        let reason = match message.view() {
            gst::MessageView::Error(e) => {
                let debug = e.debug().map(|d| format!(" ({d})")).unwrap_or_default();
                let reason = format!("{}{debug}", e.error());
                // An audio source that fails (no microphone, device gone)
                // loses its track only; video and the other track go on
                // (ADR 0007: an absent track is left out).
                let src = message
                    .src()
                    .map(|s| s.name().to_string())
                    .unwrap_or_default();
                if src.starts_with("asrc") {
                    eprintln!(
                        "furikaerukoto: audio source {src} failed, its track stays empty: {reason}"
                    );
                    if let Some(shared) = weak.upgrade() {
                        lock(&shared.audio_errors).push(format!("{src}: {reason}"));
                    }
                    None
                } else {
                    Some(reason)
                }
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
    Ok(pipeline)
}

/// Sets PLAYING and waits until it is reached or failed.
fn play(pipeline: &gst::Pipeline, shared: &Shared) -> Result<(), CaptureError> {
    let failed = |what: String| {
        let _ = pipeline.set_state(gst::State::Null);
        CaptureError::Start(lock(&shared.error).clone().unwrap_or(what))
    };
    pipeline
        .set_state(gst::State::Playing)
        .map_err(|e| failed(e.to_string()))?;
    let (result, _, _) = pipeline.state(gst::ClockTime::from_seconds(5));
    result.map_err(|e| failed(e.to_string()))?;
    Ok(())
}

/// Pushes every sample of the appsink `name` into the ring buffer.
fn connect(
    pipeline: &gst::Pipeline,
    name: &str,
    stream: Stream,
    shared: &Arc<Shared>,
) -> Result<(), CaptureError> {
    let sink = pipeline
        .by_name(name)
        .and_then(|e| e.downcast::<gst_app::AppSink>().ok())
        .ok_or_else(|| CaptureError::Build(format!("no appsink named {name}")))?;
    let ended = Arc::downgrade(shared);
    let shared = Arc::clone(shared);
    let idx = index(stream);
    sink.set_callbacks(
        gst_app::AppSinkCallbacks::builder()
            .new_sample(move |sink| {
                let sample = sink.pull_sample().map_err(|_| gst::FlowError::Eos)?;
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
                if stream != Stream::Video {
                    // Clips keep working without this track; say so.
                    eprintln!(
                        "furikaerukoto: audio stream {stream:?} ended; clips lose that track"
                    );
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

    use furikaerukoto_core::packet::SECOND;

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
            assert!(
                astart >= vstart && astart - vstart < SECOND / 10,
                "track {t}"
            );
        }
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

    #[test]
    fn audio_source_errors_are_not_fatal() {
        let capture = Capture::start(spec(2), config()).unwrap();
        sleep(Duration::from_millis(300));
        let mic = capture.pipeline.by_name("asrc1").unwrap();
        let error =
            gst::message::Error::builder(gst::ResourceError::NotFound, "no target node available")
                .src(&mic)
                .build();
        capture.pipeline.bus().unwrap().post(error).unwrap();
        sleep(Duration::from_millis(300));
        assert_eq!(capture.error(), None, "video and the other track go on");
        assert_eq!(capture.audio_errors().len(), 1);
        assert!(capture.audio_errors()[0].contains("no target node available"));
        // Video still flows.
        let before = capture.buffer().lock().unwrap().video().len();
        sleep(Duration::from_millis(300));
        assert!(capture.buffer().lock().unwrap().video().len() > before);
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
}
