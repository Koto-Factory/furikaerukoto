//! The D-Bus side of the window: follows the daemon and calls `Save`.
//!
//! Reads never start the daemon: `GetAll` goes out with `NO_AUTO_START`
//! (ADR 0006), and a missing daemon becomes [`Event::DaemonGone`]. Changes
//! arrive as signals; the only re-reads are after the daemon (re)appears on
//! the bus, invalidates a property, or changes one while the window has no
//! snapshot, for instance because it did not answer in time. [`Follower`]
//! decides; this module only does the I/O and the waiting.

use std::future::poll_fn;
use std::num::NonZeroU32;
use std::pin::Pin;
use std::task::Poll;
use std::time::Duration;

use zbus::export::futures_core::Stream;
use zbus::message::Type;
use zbus::proxy::CacheProperties;
use zbus::{Connection, MatchRule, Message, MessageStream, fdo, proxy};

use crate::dbus::{
    BUS, BUS_NAME, BUS_PATH, OBJECT_PATH, SAVE_TIMEOUT, describe_save_error, get_all_call,
};
use crate::follow::{Action, Follower};
use crate::model::Event;
use crate::read_timer::ReadTimer;

/// How long the daemon may take to answer a read before the window shows it
/// as unreachable: D-Bus's usual timeout for a method call.
const READ_TIMEOUT: Duration = Duration::from_secs(25);

#[proxy(
    interface = "fyi.yoroi.Furikaerukoto1",
    default_service = "fyi.yoroi.Furikaerukoto",
    default_path = "/fyi/yoroi/Furikaerukoto"
)]
trait Furikaerukoto {
    fn save(&self) -> zbus::Result<String>;
}

/// Calls `Save` on the session bus and returns the clip's path. Unlike the
/// reads, this call may start the daemon through D-Bus activation, as
/// `furikaerukoto save` does. It fails after [`SAVE_TIMEOUT`].
///
/// # Errors
///
/// A message for the user.
pub async fn save_on_session_bus() -> Result<String, String> {
    let conn = zbus::connection::Builder::session()
        .method_timeout(SAVE_TIMEOUT)
        .build()
        .await
        .map_err(|e| format!("cannot connect to the session bus: {e}"))?;
    save(&conn).await
}

/// Calls `Save` on `conn`; see [`save_on_session_bus`].
///
/// # Errors
///
/// A message for the user.
pub async fn save(conn: &Connection) -> Result<String, String> {
    let proxy = FurikaerukotoProxy::builder(conn)
        .cache_properties(CacheProperties::No)
        .build()
        .await
        .map_err(|e| describe_save_error(&e))?;
    proxy.save().await.map_err(|e| describe_save_error(&e))
}

/// Follows the daemon until `send` returns `false` (the window is gone) or
/// the connection closes. Every change is passed to `send` as an [`Event`].
///
/// `GetAll` is sent as a plain message and its reply read from the same
/// stream as the signals, so [`Follower`] sees them in the order the bus
/// delivered them. Without a reply within [`READ_TIMEOUT`] the daemon counts
/// as unreachable.
///
/// # Errors
///
/// If the match rules cannot be added or `GetAll` cannot be sent.
pub async fn watch(conn: &Connection, send: impl FnMut(Event) -> bool) -> zbus::Result<()> {
    watch_with(conn, READ_TIMEOUT, send).await
}

/// [`watch`] with the time a read may take passed in.
async fn watch_with(
    conn: &Connection,
    read_timeout: Duration,
    mut send: impl FnMut(Event) -> bool,
) -> zbus::Result<()> {
    // The stream exists before the rules and the first read, so nothing is
    // missed in between.
    let mut stream = MessageStream::from(conn);
    let dbus = fdo::DBusProxy::new(conn).await?;
    dbus.add_match_rule(
        MatchRule::builder()
            .msg_type(Type::Signal)
            .sender(BUS)
            .path(BUS_PATH)
            .interface(BUS)
            .member("NameOwnerChanged")
            .arg(0, BUS_NAME)
            .build()?,
    )
    .await?;
    // `sender` with the well-known name: the bus routes broadcasts from the
    // name's current owner only. Signals sent straight to the window bypass
    // match rules; `classify` ignores those.
    dbus.add_match_rule(
        MatchRule::builder()
            .msg_type(Type::Signal)
            .sender(BUS_NAME)
            .path(OBJECT_PATH)
            .build()?,
    )
    .await?;

    let mut follower = Follower::default();
    let mut timer = ReadTimer::new()?;
    let mut action = Some(Action::Read);
    loop {
        match action {
            None => {}
            Some(Action::Emit(event)) => {
                if !send(event) {
                    return Ok(());
                }
            }
            Some(Action::Read) => {
                let serial = read(conn, &mut follower).await?;
                timer.start(serial, read_timeout);
            }
        }
        if !follower.is_reading() {
            timer.stop();
        }
        // Messages first: a reply that is already here beats the timeout.
        let input = poll_fn(|cx| match Pin::new(&mut stream).poll_next(cx) {
            Poll::Ready(message) => Poll::Ready(Input::Message(message)),
            Poll::Pending => timer.poll_expired(cx).map(Input::TimedOut),
        });
        action = match input.await {
            Input::Message(None) => return Ok(()),
            Input::Message(Some(Err(_))) => None,
            Input::Message(Some(Ok(message))) => follower.handle(&message),
            Input::TimedOut(serial) => follower.timed_out(serial, read_timeout),
        };
    }
}

/// What [`watch`] waits for.
enum Input {
    /// The next message; `None` once the connection is closed.
    Message(Option<zbus::Result<Message>>),
    /// The read with this serial ran out of time.
    TimedOut(NonZeroU32),
}

/// Sends a `GetAll` (with `NO_AUTO_START`), tells `follower` its serial and
/// returns it.
async fn read(conn: &Connection, follower: &mut Follower) -> zbus::Result<NonZeroU32> {
    let call = get_all_call()?;
    let serial = call.primary_header().serial_num();
    follower.reading(serial);
    conn.send(&call).await?;
    Ok(serial)
}

#[cfg(test)]
mod tests {
    //! Against a private `dbus-daemon`, never the user's session bus. Skipped
    //! with a note when `dbus-daemon` is missing (package `dbus`).

    use std::collections::HashMap;
    use std::path::Path;
    use std::sync::mpsc;

    use furikaerukoto_core::recorder::SaveError;
    use furikaerukoto_core::source::Source;
    use furikaerukoto_core::status;
    use furikaerukoto_core::wake_phrase::Listening;
    use zbus::Variant;

    use super::*;
    use crate::dbus::INTERFACE;
    use crate::model::{PropertyUpdate, Status};
    use crate::test_bus::PrivateBus;
    use crate::test_daemon::{FakeRecorder, TestDaemon, events};

    const TIMEOUT: Duration = Duration::from_secs(10);

    /// Waits up to [`TIMEOUT`] for `path` to exist.
    fn wait_for(path: &Path) -> bool {
        let deadline = std::time::Instant::now() + TIMEOUT;
        while std::time::Instant::now() < deadline {
            if path.exists() {
                return true;
            }
            std::thread::sleep(Duration::from_millis(20));
        }
        false
    }

    #[test]
    fn reading_the_status_never_starts_the_daemon() {
        let Some(bus) = PrivateBus::start() else {
            return;
        };
        let conn = bus.connect();
        let watcher = conn.clone();
        let (tx, rx) = mpsc::channel();
        std::thread::spawn(move || {
            let _ = zbus::block_on(watch(&watcher, |event| tx.send(event).is_ok()));
        });
        assert_eq!(
            rx.recv_timeout(TIMEOUT).expect("an event"),
            Event::DaemonGone
        );
        std::thread::sleep(Duration::from_millis(300));
        assert!(!bus.activated().exists(), "GetAll activated the daemon");

        // Control: the same call without NO_AUTO_START does activate, so the
        // check above can see an activation.
        let _ = zbus::block_on(conn.call_method(
            Some(BUS_NAME),
            OBJECT_PATH,
            Some("org.freedesktop.DBus.Properties"),
            "GetAll",
            &(INTERFACE,),
        ));
        assert!(
            wait_for(&bus.activated()),
            "the control call did not activate"
        );
    }

    /// Every property with a value the window does not fall back to.
    fn recording() -> FakeRecorder {
        let recorder = FakeRecorder::recording(12.5, 2048);
        recorder.update(|s| {
            s.wake_phrase = Listening::Listening;
            s.wake_phrase_model = "hey_jarvis-2.2.0".into();
            s.source = Some(screen());
        });
        recorder
    }

    fn screen() -> Source {
        Source {
            position: Some((1920, 0)),
            size: Some((2560, 1440)),
            mapping_id: Some("DP-2".into()),
        }
    }

    #[test]
    fn follows_the_daemon_coming_changing_and_going() {
        let Some(bus) = PrivateBus::start() else {
            return;
        };
        let rx = events(&bus);
        let next = || rx.recv_timeout(TIMEOUT).expect("an event");

        assert_eq!(next(), Event::DaemonGone);

        let daemon = TestDaemon::serve(&bus, recording());
        assert_eq!(
            next(),
            Event::Snapshot(Status {
                state: "recording".into(),
                buffered_seconds: 12.5,
                buffered_bytes: 2048,
                last_error: String::new(),
                wake_phrase: "listening".into(),
                wake_phrase_model: "hey_jarvis-2.2.0".into(),
                source: Some(screen()),
            })
        );

        let changed = |update| assert_eq!(next(), Event::Changed(update));
        let none = PropertyUpdate::default;
        daemon.change(|s| s.buffered = Duration::from_millis(13_500));
        changed(PropertyUpdate {
            buffered_seconds: Some(13.5),
            ..none()
        });
        daemon.change(|s| s.buffered_bytes = 4096);
        changed(PropertyUpdate {
            buffered_bytes: Some(4096),
            ..none()
        });
        daemon.change(|s| s.wake_phrase = Listening::Failed);
        changed(PropertyUpdate {
            wake_phrase: Some("failed".into()),
            ..none()
        });
        daemon.change(|s| s.wake_phrase_model.clear());
        changed(PropertyUpdate {
            wake_phrase_model: Some(String::new()),
            ..none()
        });
        let other = Source {
            mapping_id: Some("DP-3".into()),
            ..screen()
        };
        // Another screen, one the portal says nothing about, and none.
        for source in [Some(other), Some(Source::default()), None] {
            daemon.change(|s| s.source.clone_from(&source));
            changed(PropertyUpdate {
                source: Some(source),
                ..none()
            });
        }
        daemon.change(|s| {
            s.status
                .apply(status::Event::Failed("pipewire gone".into()))
                .unwrap();
        });
        changed(PropertyUpdate {
            state: Some("error".into()),
            ..none()
        });
        changed(PropertyUpdate {
            last_error: Some("pipewire gone".into()),
            ..none()
        });

        daemon.close();
        assert_eq!(next(), Event::DaemonGone);
        assert!(!bus.activated().exists(), "the window activated the daemon");
    }

    #[test]
    fn saves_and_hears_of_the_result() {
        let Some(bus) = PrivateBus::start() else {
            return;
        };
        let daemon = TestDaemon::serve(&bus, recording());
        let rx = events(&bus);
        let next = || rx.recv_timeout(TIMEOUT).expect("an event");
        let first = next();
        assert!(matches!(first, Event::Snapshot(_)), "{first:?}");

        let client = bus.connect();
        daemon.recorder.will_save(Ok("/clips/a.mp4".into()));
        assert_eq!(zbus::block_on(save(&client)), Ok("/clips/a.mp4".to_owned()));
        assert_eq!(next(), Event::ClipSaved("/clips/a.mp4".into()));

        daemon.recorder.will_save(Err(SaveError::NotRecording));
        let reason = "recording is not running";
        assert_eq!(zbus::block_on(save(&client)), Err(reason.to_owned()));
        assert_eq!(next(), Event::SaveFailed(reason.into()));
    }

    /// A daemon that owns the name and hangs, which the real service cannot
    /// do on demand: calls are only answered when the test does it.
    struct HungDaemon {
        conn: Connection,
        calls: MessageStream,
    }

    impl HungDaemon {
        fn start(bus: &PrivateBus) -> Self {
            let conn = bus.connect();
            let calls = MessageStream::from(&conn);
            zbus::block_on(conn.request_name(BUS_NAME)).expect("own the name");
            Self { conn, calls }
        }

        /// The next `GetAll` the window sent.
        fn next_read(&mut self) -> Message {
            zbus::block_on(async {
                loop {
                    let message = poll_fn(|cx| Pin::new(&mut self.calls).poll_next(cx))
                        .await
                        .expect("connected")
                        .expect("a message");
                    let header = message.header();
                    if header.message_type() == Type::MethodCall
                        && header.member().is_some_and(|m| m == "GetAll")
                    {
                        return message;
                    }
                }
            })
        }

        fn answer(&self, call: &Message, state: &str) {
            let all: HashMap<&str, Variant<'_>> = HashMap::from([
                ("State", state.into()),
                ("BufferedSeconds", 12.5_f64.into()),
                ("BufferedBytes", 2048_u64.into()),
                ("LastError", "".into()),
            ]);
            let reply = Message::method_return(&call.header())
                .build(&(all,))
                .expect("build the reply");
            zbus::block_on(self.conn.send(&reply)).expect("send the reply");
        }

        fn change_state(&self, state: &str) {
            let changed: HashMap<&str, Variant<'_>> = HashMap::from([("State", state.into())]);
            zbus::block_on(self.conn.emit_signal(
                None::<&str>,
                OBJECT_PATH,
                "org.freedesktop.DBus.Properties",
                "PropertiesChanged",
                &(INTERFACE, changed, Vec::<&str>::new()),
            ))
            .expect("emit PropertiesChanged");
        }
    }

    /// What the window makes of [`HungDaemon::answer`].
    fn snapshot(state: &str) -> Event {
        Event::Snapshot(Status {
            state: state.into(),
            buffered_seconds: 12.5,
            buffered_bytes: 2048,
            last_error: String::new(),
            wake_phrase: "off".into(),
            wake_phrase_model: String::new(),
            source: None,
        })
    }

    /// Follows the daemon on `bus`, waiting `read_timeout` for each read.
    fn events_within(bus: &PrivateBus, read_timeout: Duration) -> mpsc::Receiver<Event> {
        let conn = bus.connect();
        let (tx, rx) = mpsc::channel();
        std::thread::spawn(move || {
            let _ = zbus::block_on(watch_with(&conn, read_timeout, |event| {
                tx.send(event).is_ok()
            }));
        });
        rx
    }

    #[test]
    fn a_hung_daemon_is_unreachable_until_it_answers_again() {
        let Some(bus) = PrivateBus::start() else {
            return;
        };
        let mut daemon = HungDaemon::start(&bus);
        let read_timeout = Duration::from_secs(1);
        let rx = events_within(&bus, read_timeout);
        let next = || rx.recv_timeout(TIMEOUT).expect("an event");

        let first = daemon.next_read();
        assert_eq!(
            next(),
            Event::Unreachable("the daemon did not answer within 1 s".into())
        );

        // It recovers: a change reads again, and the answer to the first
        // read no longer counts.
        daemon.change_state("recording");
        let second = daemon.next_read();
        daemon.answer(&first, "starting");
        daemon.answer(&second, "recording");
        assert_eq!(next(), snapshot("recording"));

        // No timeout is left over from an answered read.
        assert_eq!(
            rx.recv_timeout(read_timeout * 2),
            Err(mpsc::RecvTimeoutError::Timeout)
        );
        daemon.change_state("idle");
        assert_eq!(
            next(),
            Event::Changed(PropertyUpdate {
                state: Some("idle".into()),
                ..PropertyUpdate::default()
            })
        );
    }

    #[test]
    fn a_late_answer_ends_unreachable_without_a_change() {
        let Some(bus) = PrivateBus::start() else {
            return;
        };
        let mut daemon = HungDaemon::start(&bus);
        let rx = events_within(&bus, Duration::from_millis(200));
        let next = || rx.recv_timeout(TIMEOUT).expect("an event");

        let call = daemon.next_read();
        assert_eq!(
            next(),
            Event::Unreachable("the daemon did not answer within 0.2 s".into())
        );
        daemon.answer(&call, "idle");
        assert_eq!(next(), snapshot("idle"));
    }
}
