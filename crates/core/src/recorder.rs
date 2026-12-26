//! The interface between the daemon's D-Bus service and the recorder
//! (capture #9, save #10). Defined here so the crates that implement it do
//! not depend on the daemon.

use std::fmt;
use std::future::Future;
use std::path::PathBuf;
use std::time::Duration;

use crate::config::Codec;
use crate::levels::Levels;
use crate::source::Source;
use crate::status::{Changes, Status};
use crate::wake_phrase::Listening;

/// A snapshot of what the recorder reports on D-Bus.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct RecorderStatus {
    /// `State` and `LastError`.
    pub status: Status,
    /// Span of the buffer (`BufferedSeconds`).
    pub buffered: Duration,
    /// Bytes held by the buffer (`BufferedBytes`).
    pub buffered_bytes: u64,
    /// Whether the wake phrase is listened for (`WakePhrase`).
    pub wake_phrase: Listening,
    /// The model it is listened for with (`WakePhraseModel`); empty unless
    /// listening.
    pub wake_phrase_model: String,
    /// What is recorded (`Source`); `None` unless recording.
    pub source: Option<Source>,
}

impl RecorderStatus {
    /// Which reported values differ between `self` and `newer`.
    #[must_use]
    pub fn changes(&self, newer: &Self) -> Changes {
        Changes {
            state: self.status.state() != newer.status.state(),
            last_error: self.status.last_error() != newer.status.last_error(),
            buffered_seconds: self.buffered != newer.buffered,
            buffered_bytes: self.buffered_bytes != newer.buffered_bytes,
            wake_phrase: self.wake_phrase != newer.wake_phrase,
            wake_phrase_model: self.wake_phrase_model != newer.wake_phrase_model,
            source: self.source != newer.source,
        }
    }
}

/// Why a save failed.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum SaveError {
    /// Nothing is being recorded, so there is nothing to save.
    NotRecording,
    /// The recorder tried and failed, with the reason.
    Failed(String),
}

impl fmt::Display for SaveError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::NotRecording => f.write_str("recording is not running"),
            Self::Failed(reason) => f.write_str(reason),
        }
    }
}

impl std::error::Error for SaveError {}

/// The running capture as the "now" tab shows it (`LiveBuffer`, ADR 0022):
/// the setup actually in use, which `config.toml` may have moved on from.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LiveBuffer {
    /// Configured length of the buffer.
    pub window: Duration,
    /// Codec of the encoder.
    pub codec: Codec,
    /// Encoded width and height; `None` until the encoder has reported it.
    pub size: Option<(u32, u32)>,
    /// Frames per second.
    pub framerate: u32,
    /// Where clips go.
    pub clip_dir: PathBuf,
    /// Loudness of the buffered audio.
    pub levels: Levels,
}

/// What the D-Bus service needs from the recorder.
pub trait Recorder: Send + Sync + 'static {
    /// The current snapshot. Cheap; called about once a second.
    fn status(&self) -> RecorderStatus;

    /// Saves the current buffer as a clip and returns its path once the file
    /// is in place.
    fn save(&self) -> impl Future<Output = Result<PathBuf, SaveError>> + Send;

    /// Like [`Recorder::save`], but keeps only the last `span` (rounded up
    /// to the keyframe before it, ADR 0002).
    fn save_last(&self, span: Duration) -> impl Future<Output = Result<PathBuf, SaveError>> + Send;

    /// The running capture; `None` unless recording. Copies the levels, so
    /// it is only called on request.
    fn live_buffer(&self) -> Option<LiveBuffer>;

    /// Starts capture from `idle` or `error` (ADR 0014); a no-op while
    /// starting or recording. Returns at once: the state shows the progress,
    /// because the portal may keep a dialog open for minutes.
    fn start(&self);

    /// Stops capture, ends the screen cast and drops the buffer; `idle`
    /// right away. A no-op while idle. The pipeline is torn down in the
    /// background.
    fn stop(&self);

    /// Lets the user pick another screen (ADR 0029) and records it, with an
    /// empty buffer. Blocks until the picker has closed and the new
    /// recording has started or failed, so call it on a thread of its own.
    /// A no-op while a picker is open or a start is under way.
    ///
    /// # Errors
    /// Why the picker could not be shown. Cancelling it is not an error, and
    /// a recording that fails to start is reported by the state.
    fn change_source(&self) -> Result<(), String>;
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::status::Event;

    #[test]
    fn identical_snapshots_have_no_changes() {
        let a = RecorderStatus::default();
        assert_eq!(a.changes(&a.clone()), Changes::default());
    }

    #[test]
    fn each_field_is_reported_on_its_own() {
        let a = RecorderStatus::default();

        let mut b = a.clone();
        b.buffered = Duration::from_millis(1500);
        assert_eq!(
            a.changes(&b),
            Changes {
                buffered_seconds: true,
                ..Changes::default()
            }
        );

        let mut b = a.clone();
        b.buffered_bytes = 42;
        assert_eq!(
            a.changes(&b),
            Changes {
                buffered_bytes: true,
                ..Changes::default()
            }
        );

        let mut b = a.clone();
        b.wake_phrase = Listening::NoModel;
        let changes = a.changes(&b);
        assert_eq!(
            changes,
            Changes {
                wake_phrase: true,
                ..Changes::default()
            }
        );
        assert!(changes.any());

        let mut b = a.clone();
        b.wake_phrase_model = "hey_jarvis-2.2.0".into();
        let changes = a.changes(&b);
        assert_eq!(
            changes,
            Changes {
                wake_phrase_model: true,
                ..Changes::default()
            }
        );
        assert!(changes.any());

        let mut b = a.clone();
        b.status.apply(Event::StartRequested).unwrap();
        assert_eq!(
            a.changes(&b),
            Changes {
                state: true,
                ..Changes::default()
            }
        );
    }

    #[test]
    fn another_source_is_a_change() {
        let source = |x| {
            Some(Source {
                position: Some((x, 0)),
                ..Source::default()
            })
        };
        let a = RecorderStatus {
            source: source(0),
            ..RecorderStatus::default()
        };
        let b = RecorderStatus {
            source: source(1920),
            ..a.clone()
        };
        let changes = a.changes(&b);
        assert_eq!(
            changes,
            Changes {
                source: true,
                ..Changes::default()
            }
        );
        assert!(changes.any());
    }

    #[test]
    fn state_and_error_change_together_on_failure() {
        let mut a = RecorderStatus::default();
        a.status.apply(Event::StartRequested).unwrap();
        let mut b = a.clone();
        b.status.apply(Event::Failed("boom".into())).unwrap();
        assert_eq!(
            a.changes(&b),
            Changes {
                state: true,
                last_error: true,
                ..Changes::default()
            }
        );
    }

    #[test]
    fn save_error_messages() {
        assert_eq!(
            SaveError::NotRecording.to_string(),
            "recording is not running"
        );
        assert_eq!(
            SaveError::Failed("disk full".into()).to_string(),
            "disk full"
        );
    }
}
