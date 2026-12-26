//! What the app's save popup (ADR 0013, in the app since ADR 0014) does with each event. No Qt
//! and no D-Bus here: the bridge feeds events in and carries out what comes
//! back.

use std::path::Path;

use crate::model::Event;
use crate::popup::SaveResult;

/// The popup for a daemon event, if it is a save result. `facts` reads the
/// clip's length and size (`scan::clip_facts`); either may be unknown.
pub fn save_result(
    event: &Event,
    facts: impl FnOnce(&Path) -> (Option<u64>, Option<u64>),
) -> Option<SaveResult> {
    match event {
        Event::ClipSaved(path) => {
            let (duration_ms, size_bytes) = facts(Path::new(path));
            Some(SaveResult::Saved {
                path: path.clone(),
                duration_ms,
                size_bytes,
            })
        }
        Event::SaveFailed(reason) => Some(SaveResult::Failed {
            reason: reason.clone(),
        }),
        _ => None,
    }
}

/// What to do with the bus name `fyi.yoroi.Furikaerukoto.Popup`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum NameChange {
    /// Own it: the popup reports saves, the daemon skips notifications.
    Take,
    /// Give it up: the daemon notifies again.
    Release,
}

/// Whether the popup shows saves: it is on (`[popup] enabled`) and hears of
/// them.
#[derive(Debug, Default)]
pub struct Host {
    /// `None` until the first config was read.
    enabled: Option<bool>,
    /// Whether the daemon is followed.
    following: bool,
}

impl Host {
    /// The config was read (at start or after a change event). `None` means
    /// it could not be read or is invalid: the setting stays as it was (on,
    /// before the first good read). Returns the name change, if any.
    pub fn config(&mut self, enabled: Option<bool>) -> Option<NameChange> {
        let shown = self.shows();
        self.enabled = Some(enabled.or(self.enabled).unwrap_or(true));
        self.name_change(shown)
    }

    /// The daemon is followed from now on, or no longer. Returns the name
    /// change, if any.
    pub fn following(&mut self, following: bool) -> Option<NameChange> {
        let shown = self.shows();
        self.following = following;
        self.name_change(shown)
    }

    /// The name is owned exactly while saves are shown.
    fn name_change(&self, shown: bool) -> Option<NameChange> {
        match (shown, self.shows()) {
            (false, true) => Some(NameChange::Take),
            (true, false) => Some(NameChange::Release),
            _ => None,
        }
    }

    /// Whether a save result is shown now.
    #[must_use]
    pub fn shows(&self) -> bool {
        self.following && self.enabled == Some(true)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_saved_clip_carries_its_facts() {
        let result = save_result(&Event::ClipSaved("/c/a.mp4".into()), |p| {
            assert_eq!(p, Path::new("/c/a.mp4"));
            (Some(30_000), Some(48_000_000))
        });
        assert_eq!(
            result,
            Some(SaveResult::Saved {
                path: "/c/a.mp4".into(),
                duration_ms: Some(30_000),
                size_bytes: Some(48_000_000),
            })
        );
    }

    #[test]
    fn a_failed_save_carries_its_reason() {
        assert_eq!(
            save_result(&Event::SaveFailed("disk full".into()), |_| panic!(
                "no file"
            )),
            Some(SaveResult::Failed {
                reason: "disk full".into()
            })
        );
    }

    #[test]
    fn other_events_show_nothing() {
        for event in [
            Event::DaemonGone,
            Event::SaveStarted,
            Event::Unreachable("x".into()),
        ] {
            assert_eq!(save_result(&event, |_| panic!("no file")), None);
        }
    }

    #[test]
    fn on_at_start_takes_the_name() {
        let mut host = Host::default();
        assert!(!host.shows(), "nothing before the config is read");
        assert_eq!(host.config(Some(true)), None);
        assert!(!host.shows(), "nothing before the daemon is followed");
        assert_eq!(host.following(true), Some(NameChange::Take));
        assert!(host.shows());
    }

    #[test]
    fn off_at_start_takes_nothing() {
        let mut host = Host::default();
        assert_eq!(host.config(Some(false)), None);
        assert_eq!(host.following(true), None);
        assert!(!host.shows());
    }

    #[test]
    fn unreadable_config_at_start_means_on() {
        let mut host = Host::default();
        assert_eq!(host.config(None), None);
        assert_eq!(host.following(true), Some(NameChange::Take));
        assert!(host.shows());
    }

    #[test]
    fn changes_toggle_the_name_once() {
        let mut host = Host::default();
        host.config(Some(true));
        host.following(true);
        assert_eq!(host.config(Some(true)), None);
        assert_eq!(host.config(Some(false)), Some(NameChange::Release));
        assert!(!host.shows());
        assert_eq!(host.config(Some(false)), None);
        assert_eq!(host.config(Some(true)), Some(NameChange::Take));
    }

    #[test]
    fn an_invalid_config_keeps_the_setting() {
        let mut host = Host::default();
        host.following(true);
        host.config(Some(false));
        assert_eq!(host.config(None), None);
        assert!(!host.shows());
    }

    #[test]
    fn losing_the_daemon_gives_the_name_up_for_good() {
        let mut host = Host::default();
        host.config(Some(true));
        host.following(true);
        assert_eq!(host.following(false), Some(NameChange::Release));
        assert!(!host.shows());
        // The setting no longer matters: the popup would show nothing.
        assert_eq!(host.config(Some(false)), None);
        assert_eq!(host.config(Some(true)), None);
        assert!(!host.shows());
    }

    #[test]
    fn never_following_never_takes_the_name() {
        let mut host = Host::default();
        assert_eq!(host.config(Some(true)), None);
        assert_eq!(host.following(false), None);
        assert!(!host.shows());
    }
}
