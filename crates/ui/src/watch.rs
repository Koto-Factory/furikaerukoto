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

    use zbus::Variant;
    use zbus::object_server::SignalEmitter;

    use super::*;
    use crate::dbus::INTERFACE;
    use crate::model::{PropertyUpdate, Status};
    use crate::test_bus::PrivateBus;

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

    /// A stand-in for the daemon with the same interface.
    struct FakeDaemon {
        status: Status,
    }

    #[zbus::interface(name = "fyi.yoroi.Furikaerukoto1")]
    impl FakeDaemon {
        #[zbus(property)]
        fn state(&self) -> String {
            self.status.state.clone()
        }
        #[zbus(property)]
        fn buffered_seconds(&self) -> f64 {
            self.status.buffered_seconds
        }
        #[zbus(property)]
        fn buffered_bytes(&self) -> u64 {
            self.status.buffered_bytes
        }
        #[zbus(property)]
        fn last_error(&self) -> String {
            self.status.last_error.clone()
        }
        #[zbus(property)]
        fn wake_phrase(&self) -> String {
            self.status.wake_phrase.clone()
        }
        #[zbus(property)]
        fn wake_phrase_model(&self) -> String {
            self.status.wake_phrase_model.clone()
        }
        #[zbus(signal)]
        async fn clip_saved(emitter: &SignalEmitter<'_>, path: &str) -> zbus::Result<()>;
    }

    fn starting() -> Status {
        Status {
            state: "starting".into(),
            buffered_seconds: 12.5,
            buffered_bytes: 2048,
            last_error: String::new(),
            wake_phrase: "off".into(),
            wake_phrase_model: String::new(),
            source: None,
        }
    }

    fn start_fake(bus: &PrivateBus) -> Connection {
        zbus::block_on(
            zbus::connection::Builder::address(bus.address.as_str())
                .name(BUS_NAME)
                .serve_at(OBJECT_PATH, FakeDaemon { status: starting() })
                .build(),
        )
        .expect("start fake daemon")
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

    #[test]
    fn follows_the_daemon_coming_changing_and_going() {
        let Some(bus) = PrivateBus::start() else {
            return;
        };
        let client = bus.connect();
        let (tx, rx) = mpsc::channel();
        std::thread::spawn(move || {
            let _ = zbus::block_on(watch(&client, |event| tx.send(event).is_ok()));
        });
        let next = || rx.recv_timeout(TIMEOUT).expect("an event");

        assert_eq!(next(), Event::DaemonGone);

        let daemon = start_fake(&bus);
        assert_eq!(next(), Event::Snapshot(starting()));

        zbus::block_on(async {
            let iface = daemon
                .object_server()
                .interface::<_, FakeDaemon>(OBJECT_PATH)
                .await
                .expect("served");
            iface.get_mut().await.status.state = "recording".into();
            iface
                .get()
                .await
                .state_changed(iface.signal_emitter())
                .await
                .expect("emit PropertiesChanged");
            FakeDaemon::clip_saved(iface.signal_emitter(), "/clips/a.mp4")
                .await
                .expect("emit ClipSaved");
        });
        assert_eq!(
            next(),
            Event::Changed(PropertyUpdate {
                state: Some("recording".into()),
                ..PropertyUpdate::default()
            })
        );
        assert_eq!(next(), Event::ClipSaved("/clips/a.mp4".into()));

        zbus::block_on(daemon.close()).expect("close fake daemon");
        assert_eq!(next(), Event::DaemonGone);
        assert!(!bus.activated().exists(), "the window activated the daemon");
    }

    /// A daemon that owns the name and hangs: calls to it are only answered
    /// when the test does it.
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

    fn snapshot(state: &str) -> Event {
        Event::Snapshot(Status {
            state: state.into(),
            ..starting()
        })
    }

    /// Follows the daemon on `bus`, waiting `read_timeout` for each read.
    fn events(bus: &PrivateBus, read_timeout: Duration) -> mpsc::Receiver<Event> {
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
        let rx = events(&bus, read_timeout);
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
        let rx = events(&bus, Duration::from_millis(200));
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
