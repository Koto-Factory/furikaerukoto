//! When capture may start and stop (ADR 0014, amending 0006): `Start` and
//! `Stop` on D-Bus, the pause in the tray, and a start that is still waiting
//! for the portal while a `Stop` arrives.
//!
//! [`Lifecycle`] wraps [`Status`]. Every start gets a [`Ticket`]; a stop
//! invalidates it, so a start that finishes after a stop is recognised as
//! stale and its capture is torn down instead of recording unseen.

use crate::status::{Event, State, Status};

/// Proof of one start request. Only the newest ticket can finish a start.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Ticket(u64);

/// Proof that the desktop's picker is open for a change of the recorded
/// screen (ADR 0029). There is only one at a time; it ends with
/// [`Lifecycle::picked`] or [`Lifecycle::not_picked`].
#[derive(Debug, PartialEq, Eq)]
#[must_use]
pub struct Change(());

/// An open picker.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Picker {
    /// A picked screen will be recorded.
    Wanted,
    /// A stop came in between: a picked screen is discarded.
    Overtaken,
}

/// [`Status`] plus the start generation and the open picker.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct Lifecycle {
    status: Status,
    generation: u64,
    picker: Option<Picker>,
}

impl Lifecycle {
    /// Idle, no error.
    #[must_use]
    pub fn new() -> Self {
        Self::default()
    }

    /// State and last error, as reported on D-Bus.
    #[must_use]
    pub fn status(&self) -> &Status {
        &self.status
    }

    /// Asks to start: from `idle` or `error`, goes `starting` and returns
    /// the ticket the start must finish with. `None` while already starting
    /// or recording: nothing to do.
    pub fn request_start(&mut self) -> Option<Ticket> {
        self.status.apply(Event::StartRequested).ok()?;
        self.generation += 1;
        Some(Ticket(self.generation))
    }

    /// The capture for `ticket` is running. Returns `false` if the ticket is
    /// stale (a stop came in between): the caller must tear the capture
    /// down; the state is unchanged.
    pub fn started(&mut self, ticket: Ticket) -> bool {
        self.is_pending(ticket) && self.status.apply(Event::CaptureStarted).is_ok()
    }

    /// The start for `ticket` failed with `reason`: goes `error`. A stale
    /// ticket changes nothing and returns `false`.
    pub fn start_failed(&mut self, ticket: Ticket, reason: String) -> bool {
        self.is_pending(ticket) && self.status.apply(Event::Failed(reason)).is_ok()
    }

    /// A running capture failed: from `recording`, goes `error` and returns
    /// `true`; otherwise nothing changes.
    pub fn capture_failed(&mut self, reason: String) -> bool {
        self.status.state() == State::Recording && self.status.apply(Event::Failed(reason)).is_ok()
    }

    /// Asks to stop: from `starting`, `recording` or `error`, goes `idle`,
    /// invalidates any pending start and returns `true`. In `idle` it changes
    /// no state and returns `false`. Either way, a screen picked afterwards
    /// is discarded.
    pub fn stop(&mut self) -> bool {
        if self.picker.is_some() {
            self.picker = Some(Picker::Overtaken);
        }
        if self.status.apply(Event::Stopped).is_err() {
            return false;
        }
        // A start still waiting for the portal can no longer finish.
        self.generation += 1;
        true
    }

    /// Asks to change the recorded screen: the caller opens the picker. The
    /// state stays as it is until a screen is picked. `None` while a start
    /// is under way or a picker is already open; one that a stop had
    /// overtaken counts again.
    pub fn request_change(&mut self) -> Option<Change> {
        if self.picker.is_some() {
            self.picker = Some(Picker::Wanted);
            return None;
        }
        if self.status.state() == State::Starting {
            return None;
        }
        self.picker = Some(Picker::Wanted);
        Some(Change(()))
    }

    /// A screen was picked: goes `starting` from any state and returns the
    /// ticket the new start must finish with. The caller tears the old
    /// capture down; a start still under way becomes stale. `None` if a stop
    /// came in between: the caller must discard the picked screen.
    pub fn picked(&mut self, change: Change) -> Option<Ticket> {
        if !self.not_picked(change) {
            return None;
        }
        // From `starting` and `recording`, a start needs the stop first.
        // Nobody sees `idle` in between.
        let _ = self.status.apply(Event::Stopped);
        self.request_start()
    }

    /// The picker closed without a screen; the state is unchanged. Returns
    /// whether anyone still wanted one, so a failure is worth reporting.
    #[allow(clippy::needless_pass_by_value)] // the picker is over
    pub fn not_picked(&mut self, _change: Change) -> bool {
        self.picker.take() == Some(Picker::Wanted)
    }

    /// `ticket` is the newest one and its start has not finished.
    fn is_pending(&self, ticket: Ticket) -> bool {
        ticket.0 == self.generation && self.status.state() == State::Starting
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn recording() -> Lifecycle {
        let mut l = Lifecycle::new();
        let t = l.request_start().unwrap();
        assert!(l.started(t));
        l
    }

    fn in_error() -> Lifecycle {
        let mut l = Lifecycle::new();
        let t = l.request_start().unwrap();
        assert!(l.start_failed(t, "picker cancelled".into()));
        l
    }

    #[test]
    fn starts_idle() {
        let l = Lifecycle::new();
        assert_eq!(l.status().state(), State::Idle);
        assert_eq!(l.status().last_error(), "");
    }

    #[test]
    fn start_from_idle_goes_starting_then_recording() {
        let mut l = Lifecycle::new();
        let t = l.request_start().expect("a ticket");
        assert_eq!(l.status().state(), State::Starting);
        assert!(l.started(t));
        assert_eq!(l.status().state(), State::Recording);
    }

    #[test]
    fn start_while_starting_or_recording_does_nothing() {
        let mut l = Lifecycle::new();
        let t = l.request_start().unwrap();
        let before = l.clone();
        assert_eq!(l.request_start(), None);
        assert_eq!(l, before);
        // The first start still finishes.
        assert!(l.started(t));

        let before = l.clone();
        assert_eq!(l.request_start(), None);
        assert_eq!(l, before);
    }

    #[test]
    fn failed_start_goes_error_with_the_reason() {
        let l = in_error();
        assert_eq!(l.status().state(), State::Error);
        assert_eq!(l.status().last_error(), "picker cancelled");
    }

    #[test]
    fn start_from_error_retries_and_clears_the_error() {
        let mut l = in_error();
        let t = l.request_start().expect("retry");
        assert_eq!(l.status().state(), State::Starting);
        assert_eq!(l.status().last_error(), "");
        assert!(l.started(t));
    }

    #[test]
    fn stop_while_recording_goes_idle() {
        let mut l = recording();
        assert!(l.stop());
        assert_eq!(l.status().state(), State::Idle);
    }

    #[test]
    fn stop_in_error_goes_idle_and_clears_the_error() {
        let mut l = in_error();
        assert!(l.stop());
        assert_eq!(l.status().state(), State::Idle);
        assert_eq!(l.status().last_error(), "");
    }

    #[test]
    fn stop_while_idle_does_nothing() {
        let mut l = Lifecycle::new();
        assert!(!l.stop());
        assert_eq!(l, Lifecycle::new());
    }

    #[test]
    fn a_start_that_finishes_after_a_stop_is_stale() {
        let mut l = Lifecycle::new();
        let t = l.request_start().unwrap();
        assert!(l.stop());
        assert!(!l.started(t), "the caller must tear the capture down");
        assert_eq!(l.status().state(), State::Idle);
    }

    #[test]
    fn a_stale_failure_changes_nothing() {
        let mut l = Lifecycle::new();
        let t = l.request_start().unwrap();
        assert!(l.stop());
        assert!(!l.start_failed(t, "too late".into()));
        assert_eq!(l.status().state(), State::Idle);
        assert_eq!(l.status().last_error(), "");
    }

    #[test]
    fn only_the_newest_ticket_finishes_a_start() {
        let mut l = Lifecycle::new();
        let old = l.request_start().unwrap();
        assert!(l.stop());
        let new = l.request_start().unwrap();
        assert!(!l.started(old));
        assert_eq!(l.status().state(), State::Starting);
        assert!(l.started(new));
        assert_eq!(l.status().state(), State::Recording);
    }

    #[test]
    fn a_ticket_finishes_only_once() {
        let mut l = Lifecycle::new();
        let t = l.request_start().unwrap();
        assert!(l.started(t));
        assert!(!l.started(t));
        assert!(!l.start_failed(t, "late".into()));
        assert_eq!(l.status().state(), State::Recording);
    }

    #[test]
    fn capture_failure_while_recording_goes_error() {
        let mut l = recording();
        assert!(l.capture_failed("pipewire gone".into()));
        assert_eq!(l.status().state(), State::Error);
        assert_eq!(l.status().last_error(), "pipewire gone");
    }

    #[test]
    fn capture_failure_outside_recording_changes_nothing() {
        let mut idle = Lifecycle::new();
        assert!(!idle.capture_failed("x".into()));
        assert_eq!(idle, Lifecycle::new());

        let mut starting = Lifecycle::new();
        starting.request_start().unwrap();
        let before = starting.clone();
        assert!(!starting.capture_failed("x".into()));
        assert_eq!(starting, before);
    }

    #[test]
    fn empty_reasons_become_unknown_error() {
        let mut l = Lifecycle::new();
        let t = l.request_start().unwrap();
        l.start_failed(t, String::new());
        assert_eq!(l.status().last_error(), crate::status::UNKNOWN_ERROR);
    }

    #[test]
    fn pause_and_resume_cycles() {
        let mut l = Lifecycle::new();
        for _ in 0..20 {
            let t = l.request_start().unwrap();
            assert!(l.started(t));
            assert!(l.stop());
        }
        assert_eq!(l.status().state(), State::Idle);
    }

    #[test]
    fn an_open_picker_changes_no_state() {
        for mut l in [Lifecycle::new(), recording(), in_error()] {
            let before = l.status().clone();
            let change = l.request_change().expect("a picker");
            assert_eq!(l.status(), &before);
            assert!(l.not_picked(change), "cancelled while still wanted");
            assert_eq!(l.status(), &before);
            // And the next one can open.
            assert!(l.request_change().is_some());
        }
    }

    #[test]
    fn a_picked_screen_starts_from_every_state() {
        for mut l in [Lifecycle::new(), recording(), in_error()] {
            let change = l.request_change().unwrap();
            let t = l.picked(change).expect("a ticket");
            assert_eq!(l.status().state(), State::Starting);
            assert_eq!(l.status().last_error(), "");
            assert!(l.started(t));
            assert_eq!(l.status().state(), State::Recording);
        }
    }

    #[test]
    fn a_new_screen_that_fails_to_start_goes_error() {
        let mut l = recording();
        let change = l.request_change().unwrap();
        let t = l.picked(change).unwrap();
        assert!(l.start_failed(t, "no encoder".into()));
        assert_eq!(l.status().state(), State::Error);
    }

    #[test]
    fn only_one_picker_at_a_time() {
        let mut l = recording();
        let change = l.request_change().unwrap();
        assert_eq!(l.request_change(), None);
        assert!(l.picked(change).is_some());
    }

    #[test]
    fn no_picker_while_starting() {
        let mut l = Lifecycle::new();
        let t = l.request_start().unwrap();
        assert_eq!(l.request_change(), None);
        assert!(l.started(t));
        assert!(l.request_change().is_some());
    }

    #[test]
    fn a_stop_discards_the_screen_picked_afterwards() {
        for mut l in [Lifecycle::new(), recording(), in_error()] {
            let change = l.request_change().unwrap();
            l.stop();
            assert_eq!(l.picked(change), None);
            assert_eq!(l.status().state(), State::Idle);
            assert!(l.request_change().is_some(), "the next one works");
        }
    }

    #[test]
    fn a_picker_that_fails_after_a_stop_is_not_reported() {
        let mut l = recording();
        let change = l.request_change().unwrap();
        assert!(l.stop());
        assert!(!l.not_picked(change));
    }

    #[test]
    fn asking_again_after_a_stop_revives_the_open_picker() {
        let mut l = recording();
        let change = l.request_change().unwrap();
        assert!(l.stop());
        assert_eq!(l.request_change(), None, "it is still open");
        let t = l.picked(change).expect("wanted again");
        assert!(l.started(t));
    }

    #[test]
    fn start_works_while_a_picker_is_open() {
        let mut l = Lifecycle::new();
        let change = l.request_change().unwrap();
        let t = l.request_start().expect("as usual");
        assert!(l.started(t));
        assert!(l.picked(change).is_some());
        assert_eq!(l.status().state(), State::Starting);
    }

    #[test]
    fn a_pick_overtakes_a_start_under_way() {
        let mut l = Lifecycle::new();
        let change = l.request_change().unwrap();
        let old = l.request_start().unwrap();
        let new = l.picked(change).unwrap();
        assert!(!l.started(old), "its capture must be torn down");
        assert!(!l.start_failed(old, "late".into()));
        assert!(l.started(new));
    }

    // Keeps the event names used above honest: every transition goes
    // through `Status::apply`.
    #[test]
    fn status_matches_applying_the_same_events() {
        let mut expected = Status::new();
        expected.apply(Event::StartRequested).unwrap();
        expected.apply(Event::CaptureStarted).unwrap();
        assert_eq!(recording().status(), &expected);
    }
}
