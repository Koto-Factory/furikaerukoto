//! Following the daemon on one ordered message stream: the window sends
//! `GetAll` itself and reads its reply from the same stream as the signals,
//! so it knows exactly which property changes the snapshot already holds.
//!
//! D-Bus delivers one sender's messages in order. A `PropertiesChanged`
//! before the `GetAll` reply is older than the snapshot and dropped; one
//! after it is newer and applied.

use std::num::NonZeroU32;
use std::time::Duration;

use zbus::Message;
use zbus::message::Type;

use crate::dbus::{Incoming, classify, describe, is_not_running, status_from_all};
use crate::model::Event;

/// What the watcher has to do for a message.
#[derive(Debug, Clone, PartialEq)]
pub enum Action {
    /// Pass this to the window.
    Emit(Event),
    /// Send a new `GetAll` and tell [`Follower::reading`] its serial.
    Read,
}

/// Keeps track of the outstanding `GetAll` and whether the window has a
/// snapshot to apply changes to.
#[derive(Debug, Default)]
pub struct Follower {
    pending: Option<NonZeroU32>,
    /// The `GetAll` that timed out, while no other was sent since. Its reply
    /// is still in order with the signals, so it counts if it comes: a daemon
    /// that recovers while idle sends no change to read again for.
    overdue: Option<NonZeroU32>,
    have_snapshot: bool,
    /// Replies from the daemon's current owner that could not be parsed.
    unreadable: u8,
}

/// So many unreadable replies from one owner, and it is not read again: the
/// first read and one more. The same daemon would only repeat itself, about
/// once a second.
const MAX_UNREADABLE: u8 = 2;

impl Follower {
    /// A `GetAll` with this serial was sent. A reply to an earlier one is
    /// ignored from now on.
    pub fn reading(&mut self, serial: NonZeroU32) {
        self.pending = Some(serial);
        self.overdue = None;
    }

    /// The `GetAll` with this serial got no reply for `waited`: the window
    /// shows the daemon as unreachable, and the next change reads again.
    /// `None` if that read is over or was superseded.
    pub fn timed_out(&mut self, serial: NonZeroU32, waited: Duration) -> Option<Action> {
        if self.pending != Some(serial) {
            return None;
        }
        self.pending = None;
        self.overdue = Some(serial);
        self.have_snapshot = false;
        Some(Action::Emit(Event::Unreachable(format!(
            "the daemon did not answer within {} s",
            waited.as_secs_f64()
        ))))
    }

    /// A `GetAll` is waiting for its reply.
    pub fn is_reading(&self) -> bool {
        self.pending.is_some()
    }

    /// What to do for `message`; `None` if it doesn't matter.
    pub fn handle(&mut self, message: &Message) -> Option<Action> {
        match message.message_type() {
            Type::MethodReturn | Type::Error => return self.reply(message),
            Type::Signal => {}
            Type::MethodCall => return None,
        }
        match classify(message)? {
            Incoming::OwnerChanged { running: true } => {
                self.unreadable = 0;
                Some(Action::Read)
            }
            Incoming::OwnerChanged { running: false } => {
                // A reply still on its way came from the daemon that left.
                self.pending = None;
                self.overdue = None;
                self.have_snapshot = false;
                self.unreadable = 0;
                Some(Action::Emit(Event::DaemonGone))
            }
            Incoming::PropertiesChanged { .. } if self.pending.is_some() => None,
            Incoming::PropertiesChanged {
                update,
                invalidated,
            } => {
                if self.have_snapshot && !invalidated {
                    Some(Action::Emit(Event::Changed(update)))
                } else if !self.have_snapshot && self.unreadable >= MAX_UNREADABLE {
                    // The window keeps showing why, until a new owner.
                    None
                } else {
                    Some(Action::Read)
                }
            }
            Incoming::ClipSaved(path) => Some(Action::Emit(Event::ClipSaved(path))),
            Incoming::SaveFailed(reason) => Some(Action::Emit(Event::SaveFailed(reason))),
            Incoming::SourceChangeFailed(reason) => {
                Some(Action::Emit(Event::SourceChangeFailed(reason)))
            }
        }
    }

    fn reply(&mut self, message: &Message) -> Option<Action> {
        let serial = message.header().reply_serial()?;
        if self.pending != Some(serial) && self.overdue != Some(serial) {
            return None;
        }
        self.pending = None;
        self.overdue = None;
        let event = if message.message_type() == Type::Error {
            let e = zbus::Error::from(message.clone());
            if is_not_running(&e) {
                Event::DaemonGone
            } else {
                Event::Unreachable(describe(&e))
            }
        } else {
            let status = match message.body().deserialize() {
                Ok((all,)) => status_from_all(all),
                Err(e) => Err(format!("the daemon sent unreadable properties: {e}")),
            };
            match status {
                Ok(status) => Event::Snapshot(status),
                Err(reason) => {
                    self.unreadable = self.unreadable.saturating_add(1);
                    Event::Unreachable(reason)
                }
            }
        };
        self.have_snapshot = matches!(event, Event::Snapshot(_));
        Some(Action::Emit(event))
    }
}

#[cfg(test)]
mod tests {
    //! With messages built by hand: the real service cannot be made to send
    //! them in a chosen order. `watch` is tested against it.

    use std::collections::HashMap;

    use zbus::{OwnedVariant, Variant};

    use super::*;
    use crate::dbus::{BUS, BUS_NAME, BUS_PATH, INTERFACE, OBJECT_PATH, get_all_call};
    use crate::model::{PropertyUpdate, Status};

    const PROPERTIES: &str = "org.freedesktop.DBus.Properties";

    fn value<'a>(v: impl Into<Variant<'a>>) -> OwnedVariant {
        OwnedVariant::try_from(v.into()).unwrap()
    }

    fn status(state: &str) -> Status {
        Status {
            state: state.into(),
            buffered_seconds: 1.0,
            buffered_bytes: 10,
            last_error: String::new(),
            wake_phrase: "off".into(),
            wake_phrase_model: String::new(),
            source: None,
        }
    }

    fn all(state: &str) -> HashMap<String, OwnedVariant> {
        HashMap::from([
            ("State".to_owned(), value(state)),
            ("BufferedSeconds".to_owned(), value(1.0_f64)),
            ("BufferedBytes".to_owned(), value(10_u64)),
            ("LastError".to_owned(), value("")),
        ])
    }

    fn changed(state: &str) -> Message {
        let changed = HashMap::from([("State".to_owned(), value(state))]);
        Message::signal(OBJECT_PATH, PROPERTIES, "PropertiesChanged")
            .build(&(INTERFACE, changed, Vec::<String>::new()))
            .unwrap()
    }

    fn invalidated() -> Message {
        Message::signal(OBJECT_PATH, PROPERTIES, "PropertiesChanged")
            .build(&(
                INTERFACE,
                HashMap::<String, OwnedVariant>::new(),
                vec!["State".to_owned()],
            ))
            .unwrap()
    }

    fn state_update(state: &str) -> Event {
        Event::Changed(PropertyUpdate {
            state: Some(state.into()),
            ..PropertyUpdate::default()
        })
    }

    fn owner(new: &str) -> Message {
        Message::signal(BUS_PATH, BUS, "NameOwnerChanged")
            .build(&(BUS_NAME, "", new))
            .unwrap()
    }

    fn clip_saved(path: &str) -> Message {
        Message::signal(OBJECT_PATH, INTERFACE, "ClipSaved")
            .build(&(path,))
            .unwrap()
    }

    /// Sends a `GetAll` and returns the call.
    fn read(follower: &mut Follower) -> Message {
        let call = get_all_call().unwrap();
        follower.reading(call.primary_header().serial_num());
        call
    }

    fn reply(call: &Message, state: &str) -> Message {
        Message::method_return(&call.header())
            .build(&(all(state),))
            .unwrap()
    }

    fn error_reply(call: &Message, name: &str) -> Message {
        Message::error(&call.header(), name)
            .build(&("no",))
            .unwrap()
    }

    #[test]
    fn drops_changes_before_the_reply_and_applies_those_after() {
        let mut f = Follower::default();
        let call = read(&mut f);
        assert_eq!(f.handle(&changed("starting")), None);
        assert_eq!(
            f.handle(&reply(&call, "starting")),
            Some(Action::Emit(Event::Snapshot(status("starting"))))
        );
        assert_eq!(
            f.handle(&changed("recording")),
            Some(Action::Emit(state_update("recording")))
        );
    }

    #[test]
    fn keeps_save_signals_while_reading() {
        let mut f = Follower::default();
        let _call = read(&mut f);
        assert_eq!(
            f.handle(&clip_saved("/clips/a.mp4")),
            Some(Action::Emit(Event::ClipSaved("/clips/a.mp4".into())))
        );
    }

    #[test]
    fn a_missing_daemon_is_not_running() {
        let mut f = Follower::default();
        let call = read(&mut f);
        assert_eq!(
            f.handle(&error_reply(
                &call,
                "org.freedesktop.DBus.Error.ServiceUnknown"
            )),
            Some(Action::Emit(Event::DaemonGone))
        );
    }

    #[test]
    fn other_read_errors_are_shown() {
        let mut f = Follower::default();
        let call = read(&mut f);
        assert_eq!(
            f.handle(&error_reply(
                &call,
                "org.freedesktop.DBus.Error.AccessDenied"
            )),
            Some(Action::Emit(Event::Unreachable(
                "org.freedesktop.DBus.Error.AccessDenied: no".into()
            )))
        );
    }

    #[test]
    fn the_daemon_appearing_means_reading_again() {
        let mut f = Follower::default();
        let call = read(&mut f);
        assert_eq!(
            f.handle(&error_reply(
                &call,
                "org.freedesktop.DBus.Error.ServiceUnknown"
            )),
            Some(Action::Emit(Event::DaemonGone))
        );
        assert_eq!(f.handle(&owner(":1.42")), Some(Action::Read));
    }

    #[test]
    fn the_daemon_leaving_is_not_running_and_drops_a_pending_reply() {
        let mut f = Follower::default();
        let call = read(&mut f);
        assert_eq!(f.handle(&owner("")), Some(Action::Emit(Event::DaemonGone)));
        assert_eq!(f.handle(&reply(&call, "recording")), None);
    }

    #[test]
    fn only_the_latest_read_counts() {
        let mut f = Follower::default();
        let first = read(&mut f);
        let second = read(&mut f);
        assert_eq!(f.handle(&reply(&first, "starting")), None);
        assert_eq!(
            f.handle(&reply(&second, "recording")),
            Some(Action::Emit(Event::Snapshot(status("recording"))))
        );
    }

    #[test]
    fn changes_without_a_snapshot_mean_reading_again() {
        // After a failed read (or before any), a change shows the daemon is
        // there: read again instead of staying stale.
        let mut f = Follower::default();
        let call = read(&mut f);
        assert_eq!(
            f.handle(&error_reply(&call, "org.freedesktop.DBus.Error.NoReply")),
            Some(Action::Emit(Event::Unreachable(
                "org.freedesktop.DBus.Error.NoReply: no".into()
            )))
        );
        assert_eq!(f.handle(&changed("recording")), Some(Action::Read));
    }

    /// A reply that lacks every property.
    fn unreadable_reply(call: &Message) -> Message {
        Message::method_return(&call.header())
            .build(&(HashMap::<String, OwnedVariant>::new(),))
            .unwrap()
    }

    fn unreadable() -> Action {
        Action::Emit(Event::Unreachable("the daemon did not report State".into()))
    }

    /// Two unreadable replies in a row: the first read and its re-read.
    fn given_up() -> Follower {
        let mut f = Follower::default();
        let call = read(&mut f);
        assert_eq!(f.handle(&unreadable_reply(&call)), Some(unreadable()));
        assert_eq!(f.handle(&changed("recording")), Some(Action::Read));
        let call = read(&mut f);
        assert_eq!(f.handle(&unreadable_reply(&call)), Some(unreadable()));
        f
    }

    #[test]
    fn an_unreadable_reply_is_read_again_only_once() {
        let mut f = given_up();
        assert_eq!(f.handle(&changed("recording")), None);
        assert_eq!(f.handle(&invalidated()), None);
        // Saves still show.
        assert_eq!(
            f.handle(&clip_saved("/clips/a.mp4")),
            Some(Action::Emit(Event::ClipSaved("/clips/a.mp4".into())))
        );
    }

    fn time_out(f: &mut Follower, call: &Message) -> Option<Action> {
        f.timed_out(call.primary_header().serial_num(), Duration::from_secs(25))
    }

    fn no_answer() -> Action {
        Action::Emit(Event::Unreachable(
            "the daemon did not answer within 25 s".into(),
        ))
    }

    #[test]
    fn an_unanswered_read_is_unreachable_and_the_next_change_reads_again() {
        let mut f = Follower::default();
        let first = read(&mut f);
        assert_eq!(f.handle(&changed("starting")), None);
        assert!(f.is_reading());
        assert_eq!(time_out(&mut f, &first), Some(no_answer()));
        assert!(!f.is_reading());
        assert_eq!(f.handle(&changed("recording")), Some(Action::Read));

        // The first answer is out of date once another read is on its way.
        let second = read(&mut f);
        assert_eq!(f.handle(&reply(&first, "starting")), None);
        assert!(f.is_reading());
        assert_eq!(
            f.handle(&reply(&second, "recording")),
            Some(Action::Emit(Event::Snapshot(status("recording"))))
        );
    }

    #[test]
    fn a_late_reply_nothing_superseded_is_used() {
        // An idle daemon sends no changes: without this, the window would
        // stay unreachable although the daemon answers again.
        let mut f = Follower::default();
        let call = read(&mut f);
        time_out(&mut f, &call);
        assert_eq!(
            f.handle(&reply(&call, "idle")),
            Some(Action::Emit(Event::Snapshot(status("idle"))))
        );
        assert_eq!(
            f.handle(&changed("starting")),
            Some(Action::Emit(state_update("starting")))
        );
        assert_eq!(f.handle(&reply(&call, "idle")), None, "used only once");
    }

    #[test]
    fn a_late_reply_from_a_daemon_that_left_is_ignored() {
        let mut f = Follower::default();
        let call = read(&mut f);
        time_out(&mut f, &call);
        assert_eq!(f.handle(&owner("")), Some(Action::Emit(Event::DaemonGone)));
        assert_eq!(f.handle(&reply(&call, "recording")), None);
    }

    #[test]
    fn a_timeout_of_a_finished_or_superseded_read_is_ignored() {
        let mut f = Follower::default();
        let first = read(&mut f);
        let second = read(&mut f);
        assert_eq!(time_out(&mut f, &first), None);
        assert!(f.is_reading());
        f.handle(&reply(&second, "recording"));
        assert_eq!(time_out(&mut f, &second), None);
        assert_eq!(
            f.handle(&changed("idle")),
            Some(Action::Emit(state_update("idle")))
        );
    }

    #[test]
    fn a_timeout_after_a_snapshot_drops_the_snapshot() {
        let mut f = Follower::default();
        let call = read(&mut f);
        f.handle(&reply(&call, "recording"));
        assert_eq!(f.handle(&invalidated()), Some(Action::Read));
        let call = read(&mut f);
        assert_eq!(time_out(&mut f, &call), Some(no_answer()));
        // The window has nothing to apply the change to any more.
        assert_eq!(f.handle(&changed("idle")), Some(Action::Read));
    }

    #[test]
    fn a_timeout_does_not_count_as_an_unreadable_reply() {
        let mut f = Follower::default();
        for _ in 0..3 {
            let call = read(&mut f);
            assert_eq!(time_out(&mut f, &call), Some(no_answer()));
            assert_eq!(f.handle(&changed("recording")), Some(Action::Read));
        }
        // Nor does it renew the one re-read.
        let call = read(&mut f);
        assert_eq!(f.handle(&unreadable_reply(&call)), Some(unreadable()));
        assert_eq!(f.handle(&changed("recording")), Some(Action::Read));
        let call = read(&mut f);
        assert_eq!(time_out(&mut f, &call), Some(no_answer()));
        assert_eq!(f.handle(&unreadable_reply(&call)), Some(unreadable()));
        assert_eq!(f.handle(&changed("recording")), None);
    }

    #[test]
    fn a_new_owner_may_be_read_again_after_an_unreadable_reply() {
        // With and without the name being free in between.
        for left in [true, false] {
            let mut f = given_up();
            if left {
                f.handle(&owner(""));
            }
            assert_eq!(f.handle(&owner(":1.43")), Some(Action::Read));
            let call = read(&mut f);
            assert_eq!(f.handle(&unreadable_reply(&call)), Some(unreadable()));
            assert_eq!(f.handle(&changed("recording")), Some(Action::Read));
        }
    }

    #[test]
    fn a_readable_reply_does_not_renew_the_re_read() {
        let mut f = Follower::default();
        let call = read(&mut f);
        f.handle(&unreadable_reply(&call));
        let call = read(&mut f);
        f.handle(&reply(&call, "recording"));
        // The snapshot is out of date now, so this read is needed.
        assert_eq!(f.handle(&invalidated()), Some(Action::Read));
        let call = read(&mut f);
        assert_eq!(f.handle(&unreadable_reply(&call)), Some(unreadable()));
        assert_eq!(f.handle(&changed("recording")), None);
    }

    #[test]
    fn invalidated_properties_mean_reading_again() {
        let mut f = Follower::default();
        let call = read(&mut f);
        f.handle(&reply(&call, "recording"));
        assert_eq!(f.handle(&invalidated()), Some(Action::Read));
    }

    #[test]
    fn replies_to_other_calls_are_ignored() {
        let mut f = Follower::default();
        let _call = read(&mut f);
        let other = Message::method_call(OBJECT_PATH, "Save")
            .build(&())
            .unwrap();
        assert_eq!(f.handle(&reply(&other, "recording")), None);
    }
}
