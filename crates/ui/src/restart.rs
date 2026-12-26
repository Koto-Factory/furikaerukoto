//! When the settings page offers to restart recording (#96, ADR 0019). The
//! daemon reads the config on every start of recording and at no other time.

use furikaerukoto_core::config::Config;
use furikaerukoto_core::status::State;

use crate::model::StateKind;

/// What the page can do to apply a change.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Offer {
    /// Nothing to apply, or the next start does it anyway.
    None,
    /// `Stop`, then `Start`; clears the buffer.
    Restart,
    /// Recording failed: only `Start`.
    Start,
}

/// Follows this window's changes and the daemon's state.
#[derive(Debug, Default)]
pub struct Restart {
    /// The config before the first change the daemon has not read.
    before: Option<Config>,
    state: StateKind,
}

impl Restart {
    /// This window changed the file, which said `old` until now.
    pub fn changed(&mut self, old: Config) {
        self.before.get_or_insert(old);
    }

    /// The daemon's state is now `state`.
    pub fn state(&mut self, state: StateKind) {
        if state == self.state {
            return;
        }
        // Any new start reads the file. A start may be too short to be seen
        // as `starting`; one that was seen may have read the file before
        // the change, so its end proves nothing.
        let may_be_unread = match state {
            StateKind::Daemon(State::Error) => true,
            StateKind::Daemon(State::Recording) => self.state == StateKind::Daemon(State::Starting),
            StateKind::Daemon(State::Idle | State::Starting)
            | StateKind::Unknown
            | StateKind::Connecting
            | StateKind::NotRunning
            | StateKind::Unreachable => false,
        };
        if !may_be_unread {
            self.before = None;
        }
        self.state = state;
    }

    /// Recording was started again from here.
    pub fn applied(&mut self) {
        self.before = None;
    }

    /// What to offer while the file says `now`.
    #[must_use]
    pub fn offer(&self, now: &Config) -> Offer {
        // The popup and the colours follow the file by themselves.
        let differs = self.before.as_ref().is_some_and(|before| {
            let before = Config {
                popup: now.popup,
                appearance: now.appearance,
                ..before.clone()
            };
            before != *now
        });
        if !differs {
            return Offer::None;
        }
        match self.state {
            StateKind::Daemon(State::Recording) => Offer::Restart,
            StateKind::Daemon(State::Error) => Offer::Start,
            StateKind::Daemon(State::Idle | State::Starting)
            | StateKind::Unknown
            | StateKind::Connecting
            | StateKind::NotRunning
            | StateKind::Unreachable => Offer::None,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use furikaerukoto_core::config::ColorScheme;

    fn fps(framerate: u32) -> Config {
        let mut config = Config::default();
        config.video.framerate = framerate;
        config
    }

    fn kind(name: &str) -> StateKind {
        StateKind::from_name(name).unwrap()
    }

    fn after(states: &[&str]) -> Restart {
        let mut restart = Restart::default();
        for state in states {
            restart.state(kind(state));
        }
        restart
    }

    #[test]
    fn a_change_while_recording_offers_a_restart() {
        let mut r = after(&["connecting", "recording"]);
        assert_eq!(r.offer(&fps(60)), Offer::None);
        r.changed(fps(60));
        assert_eq!(r.offer(&fps(30)), Offer::Restart);
        r.applied();
        assert_eq!(r.offer(&fps(30)), Offer::None);
    }

    #[test]
    fn changing_it_back_withdraws_the_offer() {
        let mut r = after(&["recording"]);
        r.changed(fps(60));
        r.changed(fps(30));
        assert_eq!(r.offer(&fps(60)), Offer::None);
    }

    #[test]
    fn the_popup_needs_no_restart() {
        let mut r = after(&["recording"]);
        r.changed(Config::default());
        let mut now = Config::default();
        now.popup.enabled = false;
        assert_eq!(r.offer(&now), Offer::None);
    }

    #[test]
    fn the_appearance_needs_no_restart() {
        let mut r = after(&["recording"]);
        r.changed(Config::default());
        let mut now = Config::default();
        now.appearance.color_scheme = ColorScheme::Mono;
        now.appearance.background_pattern = false;
        assert_eq!(r.offer(&now), Offer::None);
    }

    #[test]
    fn paused_or_stopped_offers_nothing_and_resuming_applies_it() {
        for state in ["idle", "not-running"] {
            let mut r = after(&["recording", state]);
            r.changed(fps(60));
            assert_eq!(r.offer(&fps(30)), Offer::None);
            // `starting` can be too short to be seen.
            r.state(kind("recording"));
            assert_eq!(r.offer(&fps(30)), Offer::None);
        }
    }

    #[test]
    fn a_change_during_a_start_may_have_come_too_late() {
        let mut r = after(&["idle", "starting"]);
        r.changed(fps(60));
        assert_eq!(r.offer(&fps(30)), Offer::None);
        r.state(kind("recording"));
        assert_eq!(r.offer(&fps(30)), Offer::Restart);
    }

    #[test]
    fn after_an_error_only_a_start_is_needed() {
        let mut r = after(&["starting", "error"]);
        r.changed(fps(60));
        assert_eq!(r.offer(&fps(30)), Offer::Start);
        r.state(kind("starting"));
        r.state(kind("recording"));
        assert_eq!(r.offer(&fps(30)), Offer::None);
    }

    /// Nothing says that anything is recorded, or with which settings.
    #[test]
    fn an_unknown_state_offers_nothing_and_ends_the_offer() {
        for next in ["recording", "error"] {
            let mut r = after(&["recording"]);
            r.changed(fps(60));
            assert_eq!(r.offer(&fps(30)), Offer::Restart);
            r.state(StateKind::Unknown);
            assert_eq!(r.offer(&fps(30)), Offer::None);
            r.state(kind(next));
            assert_eq!(r.offer(&fps(30)), Offer::None, "{next}");
        }
    }

    #[test]
    fn a_change_in_an_unknown_state_offers_nothing() {
        let mut r = after(&["recording"]);
        r.state(StateKind::Unknown);
        r.changed(fps(60));
        assert_eq!(r.offer(&fps(30)), Offer::None);
    }
}
