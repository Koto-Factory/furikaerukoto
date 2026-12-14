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

/// [`Status`] plus the start generation.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct Lifecycle {
    status: Status,
    generation: u64,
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
    /// invalidates any pending start and returns `true`. In `idle` it does
    /// nothing and returns `false`.
    pub fn stop(&mut self) -> bool {
        if self.status.apply(Event::Stopped).is_err() {
            return false;
        }
        // A start still waiting for the portal can no longer finish.
        self.generation += 1;
        true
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
