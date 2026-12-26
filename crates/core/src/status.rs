//! Recorder state as the daemon reports it on D-Bus (`State`, `LastError`;
//! ADR 0001), and the transitions between states.

use std::fmt;

/// What the recorder is doing.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum State {
    /// Not capturing; nothing is being buffered.
    #[default]
    Idle,
    /// Capture was requested and is being set up (portal, pipelines).
    Starting,
    /// Capturing into the ring buffer.
    Recording,
    /// Capture failed; `LastError` says why.
    Error,
}

impl State {
    /// All of them.
    pub const ALL: [Self; 4] = [Self::Idle, Self::Starting, Self::Recording, Self::Error];

    /// The one with this name on D-Bus; `None` for one that only a newer
    /// daemon knows.
    #[must_use]
    pub fn from_name(name: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|state| state.as_str() == name)
    }

    /// The value of the D-Bus `State` property.
    #[must_use]
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Idle => "idle",
            Self::Starting => "starting",
            Self::Recording => "recording",
            Self::Error => "error",
        }
    }
}

impl fmt::Display for State {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.as_str())
    }
}

/// Something that happened to the recorder.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Event {
    /// Capture was asked to start.
    StartRequested,
    /// Capture is running.
    CaptureStarted,
    /// Capture failed, with the reason.
    Failed(String),
    /// Capture was stopped.
    Stopped,
}

/// The event does not apply to the current state; nothing changed.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct InvalidTransition {
    /// State the event was applied to.
    pub from: State,
    /// The event.
    pub event: Event,
}

impl fmt::Display for InvalidTransition {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{:?} is not valid in state {}", self.event, self.from)
    }
}

impl std::error::Error for InvalidTransition {}

/// Which reported values an update changed.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
#[allow(clippy::struct_excessive_bools)]
pub struct Changes {
    /// `State` changed.
    pub state: bool,
    /// `LastError` changed.
    pub last_error: bool,
    /// `BufferedSeconds` changed.
    pub buffered_seconds: bool,
    /// `BufferedBytes` changed.
    pub buffered_bytes: bool,
    /// `WakePhrase` changed.
    pub wake_phrase: bool,
    /// `WakePhraseModel` changed.
    pub wake_phrase_model: bool,
    /// `Source` changed.
    pub source: bool,
}

impl Changes {
    /// Whether anything changed.
    #[must_use]
    pub fn any(self) -> bool {
        self.state
            || self.last_error
            || self.buffered_seconds
            || self.buffered_bytes
            || self.wake_phrase
            || self.wake_phrase_model
            || self.source
    }
}

/// Reason used when a failure gives none, so `LastError` is never empty in
/// [`State::Error`].
pub const UNKNOWN_ERROR: &str = "unknown error";

/// How every reason the daemon reports in `LastError` ends: how to try again
/// (ADR 0014).
pub const RETRY_HINT: &str = "; start recording again to retry";

/// State plus the last error; starts idle and healthy.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct Status {
    state: State,
    last_error: String,
}

impl Status {
    /// Idle, no error.
    #[must_use]
    pub fn new() -> Self {
        Self::default()
    }

    /// Current state.
    #[must_use]
    pub fn state(&self) -> State {
        self.state
    }

    /// The value of the D-Bus `LastError` property: empty unless the state
    /// is [`State::Error`].
    #[must_use]
    pub fn last_error(&self) -> &str {
        &self.last_error
    }

    /// Applies `event` and returns which of state and error changed.
    ///
    /// # Errors
    ///
    /// [`InvalidTransition`] if the event does not apply to the current
    /// state; the status is left unchanged.
    pub fn apply(&mut self, event: Event) -> Result<Changes, InvalidTransition> {
        let (state, last_error) = match (self.state, &event) {
            (State::Idle | State::Error, Event::StartRequested) => (State::Starting, String::new()),
            (State::Starting, Event::CaptureStarted) => (State::Recording, String::new()),
            (State::Starting | State::Recording, Event::Failed(reason)) => {
                let reason = if reason.is_empty() {
                    UNKNOWN_ERROR.to_owned()
                } else {
                    reason.clone()
                };
                (State::Error, reason)
            }
            (State::Starting | State::Recording | State::Error, Event::Stopped) => {
                (State::Idle, String::new())
            }
            (from, _) => return Err(InvalidTransition { from, event }),
        };
        let changes = Changes {
            state: state != self.state,
            last_error: last_error != self.last_error,
            ..Changes::default()
        };
        self.state = state;
        self.last_error = last_error;
        Ok(changes)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn status_in(state: State) -> Status {
        let mut s = Status::new();
        let path: &[Event] = match state {
            State::Idle => &[],
            State::Starting => &[Event::StartRequested],
            State::Recording => &[Event::StartRequested, Event::CaptureStarted],
            State::Error => &[Event::StartRequested, Event::Failed("boom".into())],
        };
        for e in path {
            s.apply(e.clone()).unwrap();
        }
        assert_eq!(s.state(), state);
        s
    }

    fn only_state() -> Changes {
        Changes {
            state: true,
            ..Changes::default()
        }
    }

    fn state_and_error() -> Changes {
        Changes {
            state: true,
            last_error: true,
            ..Changes::default()
        }
    }

    #[test]
    fn states_have_the_names_of_the_bus() {
        for (state, name) in [
            (State::Idle, "idle"),
            (State::Starting, "starting"),
            (State::Recording, "recording"),
            (State::Error, "error"),
        ] {
            assert_eq!(state.as_str(), name);
            assert_eq!(State::from_name(name), Some(state));
        }
        for unknown in ["", "Recording", "recording ", "paused"] {
            assert_eq!(State::from_name(unknown), None, "{unknown:?}");
        }
    }

    /// One that is missing in `ALL` could not be read from D-Bus.
    #[test]
    fn all_has_every_state() {
        // A new state does not compile here; it belongs in `ALL` too.
        let place = |state| match state {
            State::Idle => 0,
            State::Starting => 1,
            State::Recording => 2,
            State::Error => 3,
        };
        assert_eq!(State::ALL.map(place), [0, 1, 2, 3]);
    }

    #[test]
    fn starts_idle_without_error() {
        let s = Status::new();
        assert_eq!(s.state(), State::Idle);
        assert_eq!(s.last_error(), "");
    }

    #[test]
    fn idle_start_requested_goes_starting() {
        let mut s = status_in(State::Idle);
        assert_eq!(s.apply(Event::StartRequested), Ok(only_state()));
        assert_eq!(s.state(), State::Starting);
    }

    #[test]
    fn starting_capture_started_goes_recording() {
        let mut s = status_in(State::Starting);
        assert_eq!(s.apply(Event::CaptureStarted), Ok(only_state()));
        assert_eq!(s.state(), State::Recording);
        assert_eq!(s.last_error(), "");
    }

    #[test]
    fn starting_failed_goes_error_with_reason() {
        let mut s = status_in(State::Starting);
        assert_eq!(
            s.apply(Event::Failed("no .desktop file".into())),
            Ok(state_and_error())
        );
        assert_eq!(s.state(), State::Error);
        assert_eq!(s.last_error(), "no .desktop file");
    }

    #[test]
    fn recording_failed_goes_error_with_reason() {
        let mut s = status_in(State::Recording);
        assert_eq!(
            s.apply(Event::Failed("pipewire gone".into())),
            Ok(state_and_error())
        );
        assert_eq!(s.state(), State::Error);
        assert_eq!(s.last_error(), "pipewire gone");
    }

    #[test]
    fn empty_failure_reason_becomes_unknown_error() {
        let mut s = status_in(State::Recording);
        s.apply(Event::Failed(String::new())).unwrap();
        assert_eq!(s.last_error(), UNKNOWN_ERROR);
    }

    #[test]
    fn error_start_requested_retries_and_clears_error() {
        let mut s = status_in(State::Error);
        assert_eq!(s.apply(Event::StartRequested), Ok(state_and_error()));
        assert_eq!(s.state(), State::Starting);
        assert_eq!(s.last_error(), "");
    }

    #[test]
    fn stopped_goes_idle_from_starting_and_recording() {
        for from in [State::Starting, State::Recording] {
            let mut s = status_in(from);
            assert_eq!(s.apply(Event::Stopped), Ok(only_state()), "from {from}");
            assert_eq!(s.state(), State::Idle);
        }
    }

    #[test]
    fn stopped_from_error_goes_idle_and_clears_error() {
        let mut s = status_in(State::Error);
        assert_eq!(s.apply(Event::Stopped), Ok(state_and_error()));
        assert_eq!(s.state(), State::Idle);
        assert_eq!(s.last_error(), "");
    }

    #[test]
    fn invalid_transitions_change_nothing() {
        let invalid = [
            (State::Idle, Event::CaptureStarted),
            (State::Idle, Event::Failed("x".into())),
            (State::Idle, Event::Stopped),
            (State::Starting, Event::StartRequested),
            (State::Recording, Event::StartRequested),
            (State::Recording, Event::CaptureStarted),
            (State::Error, Event::CaptureStarted),
            (State::Error, Event::Failed("x".into())),
        ];
        for (from, event) in invalid {
            let mut s = status_in(from);
            let before = s.clone();
            assert_eq!(
                s.apply(event.clone()),
                Err(InvalidTransition {
                    from,
                    event: event.clone()
                }),
                "{event:?} from {from}"
            );
            assert_eq!(s, before);
        }
    }

    #[test]
    fn changes_any() {
        assert!(!Changes::default().any());
        assert!(only_state().any());
    }
}
