//! Listening for the wake phrase (#110, ADRs 0024 and 0025): a pad probe hands the raw
//! microphone audio to a detector on a thread of its own.
//!
//! The probe never waits. When the detector is behind, audio is dropped, so
//! nothing here can delay or stop the recording (ADR 0021).

use std::panic::AssertUnwindSafe;
use std::path::Path;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::mpsc::{Receiver, TrySendError, sync_channel};
use std::sync::{Arc, Mutex, OnceLock, PoisonError};
use std::time::{Duration, Instant};
use std::{fmt, fs, io};

use furikaerukoto_core::log_line;
use furikaerukoto_core::wake_phrase::{Listening, Phrase, Stored, Trigger};
use livekit_wakeword::WakeWordModel;

use crate::gst;
use crate::gst::glib::{Checksum, ChecksumType};
use crate::gst::prelude::*;

/// Sample rate the detector is fed with: what every source is brought to
/// (`pipeline`).
pub const RATE: u32 = 48_000;

/// Audio buffers that may wait for the detector: over a second.
const QUEUE: usize = 64;

/// Finds the phrase in a stream of 48 kHz mono samples.
pub trait Detector {
    /// Takes the next samples; the highest score they completed, 0 to 1.
    ///
    /// # Errors
    /// Why detection cannot go on.
    fn feed(&mut self, samples: &[i16]) -> Result<f32, String>;

    /// Forgets what was heard so far.
    ///
    /// # Errors
    /// Why detection cannot go on.
    fn reset(&mut self) -> Result<(), String>;

    /// Which model it uses ([`Stored::name`]).
    fn name(&self) -> String {
        String::new()
    }
}

/// Why there is no detector.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum LoadError {
    /// The model is missing or not the expected file.
    NoModel(String),
    /// The model is there but does not work.
    Failed(String),
}

impl fmt::Display for LoadError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::NoModel(reason) | Self::Failed(reason) => f.write_str(reason),
        }
    }
}

impl std::error::Error for LoadError {}

struct LiveKit {
    model: WakeWordModel,
    name: String,
}

impl Detector for LiveKit {
    fn feed(&mut self, samples: &[i16]) -> Result<f32, String> {
        let scores = self.model.predict(samples).map_err(|e| e.to_string())?;
        Ok(scores.into_values().fold(0.0, f32::max))
    }

    fn reset(&mut self) -> Result<(), String> {
        self.model.reset().map_err(|e| e.to_string())
    }

    fn name(&self) -> String {
        self.name.clone()
    }
}

/// The newest usable model for `phrase` in the folder `dir`, and its bytes.
/// Only a file whose content has the checksum in its name counts.
///
/// # Errors
/// [`LoadError::NoModel`]
pub fn find(dir: &Path, phrase: Phrase) -> Result<(Stored, Vec<u8>), LoadError> {
    let no_model = |reason: &str| {
        let (words, dir) = (phrase.words(), dir.display());
        LoadError::NoModel(format!("\"{words}\" in {dir}: {reason}"))
    };
    let names: Vec<String> = match fs::read_dir(dir) {
        Ok(files) => files
            .filter_map(|file| file.ok()?.file_name().into_string().ok())
            .collect(),
        Err(e) if e.kind() == io::ErrorKind::NotFound => Vec::new(),
        Err(e) => return Err(no_model(&e.to_string())),
    };
    let mut reason = "the model is not downloaded".to_owned();
    for stored in phrase.stored(names.iter().map(String::as_str)) {
        match fs::read(dir.join(&stored.file)) {
            Ok(bytes) if sha256(&bytes) == stored.sha256 => return Ok((stored, bytes)),
            Ok(_) => reason = format!("{} is damaged (its checksum differs)", stored.file),
            Err(e) => reason = format!("{}: {e}", stored.file),
        }
    }
    Err(no_model(&reason))
}

/// The detector for `phrase`, from the folder `dir`. The file is checked
/// first ([`find`]).
///
/// # Errors
/// [`LoadError`]
pub fn load(dir: &Path, phrase: Phrase) -> Result<Box<dyn Detector>, LoadError> {
    let (stored, _) = find(dir, phrase)?;
    let model = WakeWordModel::new(&[dir.join(&stored.file)], RATE)
        .map_err(|e| LoadError::Failed(e.to_string()))?;
    Ok(Box::new(LiveKit {
        model,
        name: stored.name(),
    }))
}

fn sha256(bytes: &[u8]) -> String {
    let mut sum = Checksum::new(ChecksumType::Sha256).expect("GLib has SHA-256");
    sum.update(bytes);
    sum.string().unwrap_or_default()
}

/// Mono samples of one audio buffer, or `None` if it had another format than
/// the tap reads.
type Piece = Option<Vec<i16>>;

/// The receiving end of a tap. The sending end lives in the pipeline, so
/// the audio ends when the pipeline is gone.
pub(crate) struct Tap {
    audio: Receiver<Piece>,
    dropped: Arc<AtomicU64>,
}

/// Taps the audio arriving at `element`.
pub(crate) fn tap(element: &gst::Element) -> Option<Tap> {
    let pad = element.static_pad("sink")?;
    let (send, audio) = sync_channel(QUEUE);
    let dropped = Arc::new(AtomicU64::new(0));
    let lost = Arc::clone(&dropped);
    pad.add_probe(gst::PadProbeType::BUFFER, move |pad, info| {
        let Some(buffer) = info.buffer() else {
            return gst::PadProbeReturn::Ok;
        };
        match send.try_send(mono(pad, buffer)) {
            Ok(()) => gst::PadProbeReturn::Ok,
            Err(TrySendError::Full(_)) => {
                lost.fetch_add(1, Ordering::Relaxed);
                gst::PadProbeReturn::Ok
            }
            // Nobody listens any more.
            Err(TrySendError::Disconnected(_)) => gst::PadProbeReturn::Remove,
        }
    });
    Some(Tap { audio, dropped })
}

/// Interleaved stereo `F32LE` at [`RATE`] as mono; `None` for others.
fn mono(pad: &gst::Pad, buffer: &gst::BufferRef) -> Piece {
    let caps = pad.current_caps()?;
    let s = caps.structure(0)?;
    if s.get::<&str>("format") != Ok("F32LE")
        || s.get::<&str>("layout") != Ok("interleaved")
        || s.get::<i32>("channels") != Ok(2)
        || s.get::<i32>("rate") != Ok(RATE.cast_signed())
    {
        return None;
    }
    let bytes = buffer.map_readable().ok()?;
    Some(downmix(&bytes))
}

#[allow(clippy::cast_possible_truncation)] // within i16 after the clamp
fn downmix(bytes: &[u8]) -> Vec<i16> {
    let sample = |b: &[u8]| f32::from_le_bytes([b[0], b[1], b[2], b[3]]);
    bytes
        .as_chunks::<8>()
        .0
        .iter()
        .map(|f| {
            let mid = f32::midpoint(sample(&f[..4]), sample(&f[4..]));
            (mid.clamp(-1.0, 1.0) * f32::from(i16::MAX)) as i16
        })
        .collect()
}

/// A detector at work. It ends with the capture it listens to; dropping
/// this only forgets about it.
#[derive(Debug, Clone)]
pub struct Listener {
    state: Arc<Mutex<Listening>>,
    /// The detector's name, once there is one.
    model: Arc<OnceLock<String>>,
    /// Set once the thread is done and the model freed.
    ended: Arc<AtomicBool>,
}

impl Listener {
    /// Waits until detection has ended and its memory is free, at most
    /// `timeout`: a detector that hangs cannot be stopped.
    #[allow(clippy::must_use_candidate)] // the daemon waits and goes on either way
    pub fn wait_ended(&self, timeout: Duration) -> bool {
        let deadline = Instant::now() + timeout;
        while !self.ended.load(Ordering::Acquire) {
            if Instant::now() >= deadline {
                return false;
            }
            std::thread::sleep(Duration::from_millis(5));
        }
        true
    }

    /// Whether it listens, and why not. [`Listening::Off`] until the model
    /// is loaded and after the capture has ended.
    #[must_use]
    pub fn state(&self) -> Listening {
        *self.state.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// The model it listens with; empty while [`Listener::state`] is not
    /// [`Listening::Listening`].
    #[must_use]
    pub fn model(&self) -> String {
        match self.state() {
            Listening::Listening => self.model.get().cloned().unwrap_or_default(),
            _ => String::new(),
        }
    }

    fn set(&self, state: Listening) {
        *self.state.lock().unwrap_or_else(PoisonError::into_inner) = state;
    }

    /// Runs `make`'s detector on `tap` and calls `on_phrase` for every
    /// utterance, all on a new thread.
    pub(crate) fn start(
        tap: Tap,
        make: impl FnOnce() -> Result<Box<dyn Detector>, LoadError> + Send + 'static,
        on_phrase: impl Fn() + Send + 'static,
    ) -> Self {
        let listener = Self {
            state: Arc::default(),
            model: Arc::default(),
            ended: Arc::default(),
        };
        let shared = listener.clone();
        std::thread::spawn(move || {
            let run = AssertUnwindSafe(|| shared.run(&tap, make, on_phrase));
            let end = std::panic::catch_unwind(run)
                .unwrap_or_else(|_| Err(LoadError::Failed("detection crashed".into())));
            shared.set(match &end {
                Ok(()) => Listening::Off,
                Err(LoadError::NoModel(_)) => Listening::NoModel,
                Err(LoadError::Failed(_)) => Listening::Failed,
            });
            if let Err(e) = end {
                log_line!("furikaerukoto: not listening for the wake phrase: {e}");
            }
            shared.ended.store(true, Ordering::Release);
        });
        listener
    }

    /// Listens until the capture ends (`Ok`) or detection cannot go on.
    fn run(
        &self,
        tap: &Tap,
        make: impl FnOnce() -> Result<Box<dyn Detector>, LoadError>,
        on_phrase: impl Fn(),
    ) -> Result<(), LoadError> {
        let mut detector = make()?;
        let name = detector.name();
        log_line!("furikaerukoto: listening for the wake phrase ({name})");
        let _ = self.model.set(name);
        self.set(Listening::Listening);
        let started = Instant::now();
        let mut trigger = Trigger::default();
        let mut behind = false;
        while let Ok(piece) = tap.audio.recv() {
            if !behind && tap.dropped.load(Ordering::Relaxed) > 0 {
                behind = true;
                log_line!(
                    "furikaerukoto: listening for the wake phrase is too slow at times; \
                     skipping audio (the recording has all of it)"
                );
            }
            let samples =
                piece.ok_or_else(|| LoadError::Failed("unexpected audio format".into()))?;
            let score = detector.feed(&samples).map_err(LoadError::Failed)?;
            if trigger.hear(score, started.elapsed()) {
                log_line!("furikaerukoto: heard the wake phrase");
                on_phrase();
                detector.reset().map_err(LoadError::Failed)?;
            }
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn stereo_becomes_the_mean_and_is_clipped() {
        let frames: Vec<u8> = [0.5f32, -0.5, 1.0, 1.0, 3.0, 3.0, -3.0, -3.0]
            .iter()
            .flat_map(|v| v.to_le_bytes())
            .collect();
        assert_eq!(downmix(&frames), [0, 32767, 32767, -32767]);
    }

    #[test]
    fn sha256_is_the_usual_one() {
        assert_eq!(
            sha256(b"abc"),
            "ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad"
        );
    }
}
