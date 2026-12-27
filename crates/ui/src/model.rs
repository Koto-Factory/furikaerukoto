//! What the window shows, derived from what the daemon reported. No Qt and no
//! D-Bus here: the bridge feeds [`Event`]s in and copies the [`View`] out.

use furikaerukoto_core::source::Source;
use furikaerukoto_core::status::State;

/// The daemon's `State`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum DaemonState {
    /// One that is known here.
    Known(State),
    /// The name of one that only a newer daemon knows. It must not look as
    /// if something were recorded.
    Unknown(String),
}

impl From<&str> for DaemonState {
    /// From the name on D-Bus.
    fn from(name: &str) -> Self {
        State::from_name(name).map_or_else(|| Self::Unknown(name.to_owned()), Self::Known)
    }
}

/// The daemon's properties (`docs/dbus.md`).
#[derive(Debug, Clone, PartialEq)]
pub struct Status {
    /// `State`
    pub state: DaemonState,
    /// `BufferedSeconds`
    pub buffered_seconds: f64,
    /// `BufferedBytes`
    pub buffered_bytes: u64,
    /// `LastError`
    pub last_error: String,
    /// `WakePhrase`: `off`, `listening` or why it is not listened for.
    pub wake_phrase: String,
    /// `WakePhraseModel`: ID and version of the model it listens with.
    pub wake_phrase_model: String,
    /// `Source`: what is recorded; `None` unless recording.
    pub source: Option<Source>,
}

/// The properties a `PropertiesChanged` signal carried; `None` for those it
/// did not.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct PropertyUpdate {
    /// `State`
    pub state: Option<DaemonState>,
    /// `BufferedSeconds`
    pub buffered_seconds: Option<f64>,
    /// `BufferedBytes`
    pub buffered_bytes: Option<u64>,
    /// `LastError`
    pub last_error: Option<String>,
    /// `WakePhrase`
    pub wake_phrase: Option<String>,
    /// `WakePhraseModel`
    pub wake_phrase_model: Option<String>,
    /// `Source`; the inner `None` says that nothing is recorded.
    #[allow(clippy::option_option)] // not mentioned, or nothing recorded
    pub source: Option<Option<Source>>,
}

impl Status {
    /// Takes the values the update carries and keeps the others.
    pub fn apply(&mut self, update: PropertyUpdate) {
        if let Some(state) = update.state {
            self.state = state;
        }
        if let Some(seconds) = update.buffered_seconds {
            self.buffered_seconds = seconds;
        }
        if let Some(bytes) = update.buffered_bytes {
            self.buffered_bytes = bytes;
        }
        if let Some(error) = update.last_error {
            self.last_error = error;
        }
        if let Some(wake_phrase) = update.wake_phrase {
            self.wake_phrase = wake_phrase;
        }
        if let Some(model) = update.wake_phrase_model {
            self.wake_phrase_model = model;
        }
        if let Some(source) = update.source {
            self.source = source;
        }
    }
}

/// What the window knows about the daemon.
#[derive(Debug, Clone, PartialEq, Default)]
pub enum Daemon {
    /// Nothing read yet.
    #[default]
    Connecting,
    /// Nobody owns the bus name.
    NotRunning,
    /// The bus or the daemon could not be read; the reason.
    Unreachable(String),
    /// The daemon's last known properties.
    Running(Status),
}

impl Daemon {
    /// Whether something is recorded, as far as is known.
    #[must_use]
    pub fn is_recording(&self) -> bool {
        match self {
            Self::Running(status) => match status.state {
                DaemonState::Known(State::Recording) => true,
                DaemonState::Known(State::Idle | State::Starting | State::Error)
                | DaemonState::Unknown(_) => false,
            },
            Self::Connecting | Self::NotRunning | Self::Unreachable(_) => false,
        }
    }
}

/// The outcome of the last save, from any client.
#[derive(Debug, Clone, PartialEq)]
pub enum SaveOutcome {
    /// The clip's path.
    Saved(String),
    /// Why it failed.
    Failed(String),
}

/// Something that changes what the window shows.
#[derive(Debug, Clone, PartialEq)]
pub enum Event {
    /// All properties, read with `GetAll`.
    Snapshot(Status),
    /// A `PropertiesChanged` signal.
    Changed(PropertyUpdate),
    /// The daemon is not on the bus (or just left it).
    DaemonGone,
    /// The bus or the daemon could not be read.
    Unreachable(String),
    /// A `ClipSaved` signal.
    ClipSaved(String),
    /// A `SaveFailed` signal.
    SaveFailed(String),
    /// A `SourceChangeFailed` signal, or the call itself failed.
    SourceChangeFailed(String),
    /// The user pressed "change screen".
    SourceChangeAsked,
    /// The user pressed "Save clip".
    SaveStarted,
    /// The window's own `Save` call returned.
    SaveReturned(Result<String, String>),
}

/// Everything the window holds.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct UiState {
    /// What we know about the daemon.
    pub daemon: Daemon,
    /// A `Save` call from this window is in flight.
    pub saving: bool,
    /// The last save's outcome, if any was seen.
    pub outcome: Option<SaveOutcome>,
    /// Why the last change of the screen failed; empty if it did not, or if
    /// something newer happened.
    pub change_error: String,
}

impl Event {
    /// The recorded source, if this event says what it is.
    #[must_use]
    #[allow(clippy::option_option)] // as in `PropertyUpdate`
    pub fn source(&self) -> Option<Option<&Source>> {
        match self {
            Self::Snapshot(status) => Some(status.source.as_ref()),
            Self::Changed(update) => update.source.as_ref().map(Option::as_ref),
            _ => None,
        }
    }
}

impl UiState {
    /// Applies one event.
    pub fn apply(&mut self, event: Event) {
        if matches!(
            event,
            Event::ClipSaved(_)
                | Event::SaveFailed(_)
                | Event::SaveStarted
                | Event::SourceChangeAsked
        ) {
            self.change_error.clear();
        }
        match event {
            Event::Snapshot(status) => self.daemon = Daemon::Running(status),
            Event::Changed(update) => {
                // Without a snapshot there is nothing to merge into; the
                // snapshot that follows the daemon's start brings it all.
                if let Daemon::Running(status) = &mut self.daemon {
                    status.apply(update);
                }
            }
            Event::DaemonGone => self.daemon = Daemon::NotRunning,
            Event::Unreachable(reason) => self.daemon = Daemon::Unreachable(reason),
            Event::ClipSaved(path) => self.outcome = Some(SaveOutcome::Saved(path)),
            Event::SaveFailed(reason) => self.outcome = Some(SaveOutcome::Failed(reason)),
            Event::SourceChangeFailed(reason) => self.change_error = reason,
            Event::SourceChangeAsked => {}
            Event::SaveStarted => self.saving = true,
            Event::SaveReturned(result) => {
                self.saving = false;
                self.outcome = Some(match result {
                    Ok(path) => SaveOutcome::Saved(path),
                    Err(reason) => SaveOutcome::Failed(reason),
                });
            }
        }
    }
}

/// What is known about the daemon, without the details.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum StateKind {
    /// Nothing read yet.
    #[default]
    Connecting,
    /// Nobody owns the bus name.
    NotRunning,
    /// The bus or the daemon could not be read.
    Unreachable,
    /// The daemon's state.
    Daemon(State),
    /// The daemon has a state that is not known here.
    Unknown,
}

impl StateKind {
    /// The name QML knows it by.
    #[must_use]
    pub fn name(self) -> &'static str {
        match self {
            Self::Connecting => "connecting",
            Self::NotRunning => "not-running",
            Self::Unreachable => "unreachable",
            Self::Daemon(state) => state.as_str(),
            Self::Unknown => "unknown",
        }
    }

    /// The one with this [`name`](Self::name).
    #[must_use]
    pub fn from_name(name: &str) -> Option<Self> {
        [
            Self::Connecting,
            Self::NotRunning,
            Self::Unreachable,
            Self::Unknown,
        ]
        .into_iter()
        .chain(State::ALL.map(Self::Daemon))
        .find(|kind| kind.name() == name)
    }
}

/// Texts and flags the QML binds to.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct View {
    /// The state for the code; QML gets its name.
    pub state_kind: StateKind,
    /// `WakePhrase`; empty when the daemon is not running.
    pub wake_phrase: String,
    /// `WakePhraseModel`; empty when the daemon is not running.
    pub wake_phrase_model: String,
    /// The tray menu's status line (ADR 0014): `Recording · 58 s`,
    /// `Paused`, `Error: …`.
    pub tray_text: String,
    /// Recording is on or starting: the tray offers "Pause recording";
    /// otherwise "Resume recording".
    pub active: bool,
    /// "Save clip" in the tray can work.
    pub can_save: bool,
}

/// The view for a state.
#[must_use]
pub fn view(state: &UiState) -> View {
    let mut view = View {
        can_save: state.daemon.is_recording() && !state.saving,
        ..View::default()
    };
    match &state.daemon {
        Daemon::Connecting => view.state_kind = StateKind::Connecting,
        Daemon::NotRunning => view.state_kind = StateKind::NotRunning,
        Daemon::Unreachable(_) => view.state_kind = StateKind::Unreachable,
        Daemon::Running(status) => {
            view.state_kind = match status.state {
                DaemonState::Known(state) => StateKind::Daemon(state),
                DaemonState::Unknown(_) => StateKind::Unknown,
            };
            view.wake_phrase.clone_from(&status.wake_phrase);
            view.wake_phrase_model.clone_from(&status.wake_phrase_model);
        }
    }
    (view.tray_text, view.active) = tray_line(&state.daemon);
    view
}

fn unknown_state(name: &str) -> String {
    format!("Unknown state “{name}”")
}

/// Longest error shown in the tray menu, in characters.
const TRAY_ERROR_CHARS: usize = 80;

/// The tray's status line and whether recording is on or starting. In an
/// unknown state the tray offers to start: that does nothing if it is.
fn tray_line(daemon: &Daemon) -> (String, bool) {
    match daemon {
        Daemon::Connecting => ("Connecting…".into(), false),
        Daemon::NotRunning => ("Not running".into(), false),
        Daemon::Unreachable(_) => ("Cannot reach the recorder".into(), false),
        Daemon::Running(status) => match &status.state {
            DaemonState::Known(State::Recording) => {
                // Whole seconds: the tray updates once a second anyway.
                #[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)]
                let seconds = status.buffered_seconds.max(0.0) as u64;
                (format!("Recording · {seconds} s"), true)
            }
            DaemonState::Known(State::Starting) => ("Starting…".into(), true),
            DaemonState::Known(State::Idle) => ("Paused".into(), false),
            DaemonState::Known(State::Error) => {
                let first = status.last_error.split(';').next().unwrap_or_default();
                let mut text: String = first.chars().take(TRAY_ERROR_CHARS).collect();
                if first.chars().count() > TRAY_ERROR_CHARS {
                    text.pop();
                    text.push('…');
                }
                (format!("Error: {text}"), false)
            }
            DaemonState::Unknown(name) => (unknown_state(name), false),
        },
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn recording() -> Status {
        Status {
            state: "recording".into(),
            buffered_seconds: 30.04,
            buffered_bytes: 432_340_000,
            last_error: String::new(),
            wake_phrase: "off".into(),
            wake_phrase_model: String::new(),
            source: None,
        }
    }

    fn after(events: impl IntoIterator<Item = Event>) -> UiState {
        let mut state = UiState::default();
        for event in events {
            state.apply(event);
        }
        state
    }

    fn known(state: State) -> DaemonState {
        DaemonState::Known(state)
    }

    fn running(state: &str, seconds: f64, error: &str) -> UiState {
        after([Event::Snapshot(Status {
            state: state.into(),
            buffered_seconds: seconds,
            buffered_bytes: 1,
            last_error: error.into(),
            wake_phrase: "off".into(),
            wake_phrase_model: String::new(),
            source: None,
        })])
    }

    #[test]
    fn tray_line_while_recording_counts_whole_seconds() {
        let v = view(&running("recording", 58.9, ""));
        assert_eq!(v.tray_text, "Recording · 58 s");
        assert!(v.active);
    }

    #[test]
    fn tray_line_for_each_state() {
        let cases = [
            (running("idle", 0.0, ""), "Paused", false),
            (running("starting", 0.0, ""), "Starting…", true),
            (after([]), "Connecting…", false),
            (after([Event::DaemonGone]), "Not running", false),
            (
                after([Event::Unreachable("no bus".into())]),
                "Cannot reach the recorder",
                false,
            ),
        ];
        for (state, text, active) in cases {
            let v = view(&state);
            assert_eq!(v.tray_text, text, "{state:?}");
            assert_eq!(v.active, active, "{state:?}");
        }
    }

    /// Whatever else a newer daemon reports, the tray must not say that
    /// something is recorded.
    #[test]
    fn the_tray_in_an_unknown_state_offers_to_start() {
        for error in ["", "boom"] {
            let ui = running("paused", 58.9, error);
            let v = view(&ui);
            assert_eq!(v.tray_text, "Unknown state “paused”");
            assert!(!v.active && !v.can_save);
            assert!(!ui.daemon.is_recording());
        }
    }

    #[test]
    fn a_clip_can_be_saved_only_while_recording() {
        let mut ui = running("recording", 5.0, "");
        assert!(view(&ui).can_save);
        ui.apply(Event::SaveStarted);
        assert!(!view(&ui).can_save, "one at a time");
        for state in ["idle", "starting", "error"] {
            assert!(!view(&running(state, 5.0, "")).can_save, "{state}");
        }
        for ui in [after([]), after([Event::DaemonGone])] {
            assert!(!view(&ui).can_save);
        }
    }

    #[test]
    fn a_state_is_known_or_keeps_its_name() {
        for state in State::ALL {
            assert_eq!(DaemonState::from(state.as_str()), known(state));
        }
        assert_eq!(
            DaemonState::from("paused"),
            DaemonState::Unknown("paused".into())
        );
    }

    /// QML hands the kind on by its name.
    #[test]
    fn a_kind_can_be_read_from_its_name() {
        let own = [
            (StateKind::Connecting, "connecting"),
            (StateKind::NotRunning, "not-running"),
            (StateKind::Unreachable, "unreachable"),
            (StateKind::Unknown, "unknown"),
        ];
        let daemon = State::ALL.map(|s| (StateKind::Daemon(s), s.as_str()));
        for (kind, name) in own.into_iter().chain(daemon) {
            // A new kind does not compile here; it belongs in `own` too.
            match kind {
                StateKind::Connecting
                | StateKind::NotRunning
                | StateKind::Unreachable
                | StateKind::Unknown
                | StateKind::Daemon(_) => {}
            }
            assert_eq!(kind.name(), name);
            assert_eq!(StateKind::from_name(name), Some(kind));
        }
        assert_eq!(StateKind::from_name("paused"), None);
    }

    /// The error's first clause only: the hint after `;` is for the CLI.
    #[test]
    fn tray_line_for_an_error_is_short() {
        let v = view(&running(
            "error",
            0.0,
            "cannot register app id fyi.yoroi.Furikaerukoto with the portal; start recording again to retry",
        ));
        assert_eq!(
            v.tray_text,
            "Error: cannot register app id fyi.yoroi.Furikaerukoto with the portal"
        );
        assert!(!v.active);
    }

    #[test]
    fn long_errors_are_cut_in_the_tray() {
        let long = "x".repeat(200);
        let v = view(&running("error", 0.0, &long));
        assert_eq!(
            v.tray_text.chars().count(),
            "Error: ".len() + TRAY_ERROR_CHARS
        );
        assert!(v.tray_text.ends_with('…'));
    }

    #[test]
    fn the_wake_phrase_is_known_only_while_the_daemon_is() {
        let mut state = after([Event::Snapshot(recording())]);
        assert_eq!(view(&state).wake_phrase, "off");
        state.apply(Event::Changed(PropertyUpdate {
            wake_phrase: Some("no_model".into()),
            wake_phrase_model: Some("hey_jarvis-2.2.0".into()),
            ..PropertyUpdate::default()
        }));
        assert_eq!(view(&state).wake_phrase, "no_model");
        assert_eq!(view(&state).wake_phrase_model, "hey_jarvis-2.2.0");
        state.apply(Event::DaemonGone);
        assert_eq!(view(&state).wake_phrase, "");
        assert_eq!(view(&state).wake_phrase_model, "");
    }

    #[test]
    fn an_update_changes_only_what_it_carries() {
        let mut status = recording();
        status.apply(PropertyUpdate {
            buffered_seconds: Some(31.0),
            ..PropertyUpdate::default()
        });
        assert_eq!(status.buffered_seconds, 31.0);
        assert_eq!(status.state, known(State::Recording));
        assert_eq!(status.buffered_bytes, 432_340_000);

        status.apply(PropertyUpdate {
            state: Some("error".into()),
            buffered_bytes: Some(0),
            last_error: Some("portal refused".into()),
            ..PropertyUpdate::default()
        });
        assert_eq!(status.state, known(State::Error));
        assert_eq!(status.buffered_bytes, 0);
        assert_eq!(status.last_error, "portal refused");
        assert_eq!(status.buffered_seconds, 31.0);
    }

    #[test]
    fn starts_out_connecting() {
        let view = view(&UiState::default());
        assert_eq!(view.state_kind, StateKind::Connecting);
    }

    #[test]
    fn names_every_daemon_state() {
        for (state, kind) in [
            ("idle", "idle"),
            ("starting", "starting"),
            ("recording", "recording"),
            ("error", "error"),
            ("paused", "unknown"),
        ] {
            let status = Status {
                state: state.into(),
                ..recording()
            };
            let view = view(&after([Event::Snapshot(status)]));
            assert_eq!(view.state_kind.name(), kind, "{state}");
        }
    }

    #[test]
    fn a_missing_daemon_is_not_running() {
        let view = view(&after([Event::Snapshot(recording()), Event::DaemonGone]));
        assert_eq!(view.state_kind, StateKind::NotRunning);
    }

    #[test]
    fn an_unreachable_bus_is_unreachable() {
        let view = view(&after([Event::Unreachable("no session bus".into())]));
        assert_eq!(view.state_kind, StateKind::Unreachable);
    }

    #[test]
    fn property_changes_update_a_running_daemon() {
        let state = after([
            Event::Snapshot(recording()),
            Event::Changed(PropertyUpdate {
                buffered_seconds: Some(45.0),
                ..PropertyUpdate::default()
            }),
        ]);
        assert_eq!(view(&state).tray_text, "Recording · 45 s");
    }

    #[test]
    fn property_changes_without_a_snapshot_are_ignored() {
        let state = after([
            Event::DaemonGone,
            Event::Changed(PropertyUpdate {
                state: Some("recording".into()),
                ..PropertyUpdate::default()
            }),
        ]);
        assert_eq!(state.daemon, Daemon::NotRunning);
    }

    #[test]
    fn a_save_in_flight_is_shown_until_it_returns() {
        let state = after([Event::Snapshot(recording()), Event::SaveStarted]);
        assert!(state.saving);

        let state = after([
            Event::Snapshot(recording()),
            Event::SaveStarted,
            Event::SaveReturned(Ok("/clips/a.mp4".into())),
        ]);
        assert!(!state.saving);
        assert_eq!(
            state.outcome,
            Some(SaveOutcome::Saved("/clips/a.mp4".into()))
        );
    }

    #[test]
    fn a_failed_save_replaces_the_last_clip() {
        let state = after([
            Event::ClipSaved("/clips/a.mp4".into()),
            Event::SaveStarted,
            Event::SaveReturned(Err("recording is not running".into())),
        ]);
        assert!(!state.saving);
        assert_eq!(
            state.outcome,
            Some(SaveOutcome::Failed("recording is not running".into()))
        );
    }

    #[test]
    fn saves_from_other_clients_are_shown() {
        let state = after([Event::SaveFailed("disk full".into())]);
        assert_eq!(state.outcome, Some(SaveOutcome::Failed("disk full".into())));

        let state = after([
            Event::SaveFailed("disk full".into()),
            Event::ClipSaved("/clips/b.mp4".into()),
        ]);
        assert_eq!(
            state.outcome,
            Some(SaveOutcome::Saved("/clips/b.mp4".into()))
        );
    }

    #[test]
    fn signals_do_not_end_a_save_in_flight() {
        // Another client's save finishing must not re-enable our button early.
        let state = after([
            Event::SaveStarted,
            Event::ClipSaved("/clips/other.mp4".into()),
        ]);
        assert!(state.saving);
    }

    #[test]
    fn the_daemon_leaving_keeps_the_last_save() {
        let state = after([Event::ClipSaved("/clips/a.mp4".into()), Event::DaemonGone]);
        assert_eq!(
            state.outcome,
            Some(SaveOutcome::Saved("/clips/a.mp4".into()))
        );
    }
}
