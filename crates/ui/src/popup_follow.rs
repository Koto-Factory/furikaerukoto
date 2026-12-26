//! The D-Bus side of the app's save popup (ADRs 0013 and 0014): follows the
//! daemon and owns the popup's bus name. No Qt here; `popup_bridge` runs it
//! off the Qt thread.

use std::sync::mpsc::Receiver;

use zbus::Connection;
use zbus::fdo::{RequestNameFlags, RequestNameReply};

use crate::model::Event;
use crate::popup_host::NameChange;
use crate::watch;

/// Owned while the popup can show; the daemon then skips save
/// notifications (ADR 0013).
const POPUP_BUS_NAME: &str = "fyi.yoroi.Furikaerukoto.Popup";

/// What [`follow`] passes on.
#[derive(Debug)]
pub enum Heard {
    /// The daemon is followed from now on; comes once, before any event.
    Following,
    Event(Event),
}

/// Connects and follows the daemon until `hear` returns `false` (the popup
/// is gone). Meanwhile, and after an error, `names` says when to take and
/// give up the popup's bus name.
///
/// # Errors
/// Why the popup hears of no more saves.
pub async fn follow(
    connect: impl Future<Output = zbus::Result<Connection>>,
    names: Receiver<NameChange>,
    mut hear: impl FnMut(Heard) -> bool,
) -> Result<(), String> {
    let conn = connect
        .await
        .map_err(|e| format!("cannot connect to the session bus: {e}"))?;
    let keeper = conn.clone();
    std::thread::spawn(move || keep_name(&keeper, &names));

    let mut following = false;
    let mut listening = true;
    let watched = watch::watch(&conn, |event| {
        // The first event proves that the signals are subscribed to.
        listening = (following || hear(Heard::Following)) && hear(Heard::Event(event));
        following = true;
        listening
    })
    .await;
    match watched {
        Ok(()) if !listening => Ok(()),
        Ok(()) => Err("the session bus connection closed".to_owned()),
        Err(e) => Err(format!("cannot watch the daemon: {e}")),
    }
}

/// Carries out `names` in order, until its sender is gone.
fn keep_name(conn: &Connection, names: &Receiver<NameChange>) {
    for change in names {
        match change {
            NameChange::Take => zbus::block_on(take_name(conn)),
            NameChange::Release => {
                if let Err(e) = zbus::block_on(conn.release_name(POPUP_BUS_NAME)) {
                    eprintln!("furikaerukoto-ui: popup: cannot release {POPUP_BUS_NAME}: {e}");
                }
            }
        }
    }
}

/// Takes the popup's bus name. Another owner (an old popup process left
/// from before ADR 0014) shows popups too; that is only logged, so a save
/// then shows two.
async fn take_name(conn: &Connection) {
    match conn
        .request_name_with_flags(POPUP_BUS_NAME, RequestNameFlags::DO_NOT_QUEUE)
        .await
    {
        Ok(RequestNameReply::PrimaryOwner | RequestNameReply::AlreadyOwner) => {
            eprintln!("furikaerukoto-ui: popup on");
        }
        Ok(_) | Err(zbus::Error::NameTaken) => {
            eprintln!(
                "furikaerukoto-ui: popup: another process owns {POPUP_BUS_NAME} (an old furikaerukoto-popup.service?); it shows the popups"
            );
        }
        Err(e) => {
            // Without the name the daemon keeps notifying: both report.
            eprintln!("furikaerukoto-ui: popup: cannot own {POPUP_BUS_NAME}: {e}");
        }
    }
}

#[cfg(test)]
mod tests {
    //! Against a private `dbus-daemon`; see `test_bus`.

    use std::sync::mpsc;
    use std::time::{Duration, Instant};

    use super::*;
    use crate::test_bus::PrivateBus;

    const TIMEOUT: Duration = Duration::from_secs(10);

    /// [`follow`] on its own thread, as the bridge runs it.
    struct Running {
        names: mpsc::Sender<NameChange>,
        heard: mpsc::Receiver<Heard>,
        ended: mpsc::Receiver<Result<(), String>>,
    }

    fn run(address: &str) -> Running {
        let address = address.to_owned();
        let (names, changes) = mpsc::channel();
        let (hear, heard) = mpsc::channel();
        let (end, ended) = mpsc::channel();
        std::thread::spawn(move || {
            let connect = async {
                zbus::connection::Builder::address(address.as_str())
                    .build()
                    .await
            };
            let result = zbus::block_on(follow(connect, changes, |h| hear.send(h).is_ok()));
            let _ = end.send(result);
        });
        Running {
            names,
            heard,
            ended,
        }
    }

    /// Waits until the popup's name has an owner, or has none.
    fn owned_becomes(conn: &Connection, owned: bool) -> bool {
        let dbus = zbus::block_on(zbus::fdo::DBusProxy::new(conn)).unwrap();
        let name = zbus::names::BusName::try_from(POPUP_BUS_NAME).unwrap();
        let deadline = Instant::now() + TIMEOUT;
        while Instant::now() < deadline {
            if zbus::block_on(dbus.name_has_owner(name.clone())).unwrap() == owned {
                return true;
            }
            std::thread::sleep(Duration::from_millis(20));
        }
        false
    }

    #[test]
    fn follows_first_then_takes_and_gives_up_the_name() {
        let Some(bus) = PrivateBus::start() else {
            return;
        };
        let popup = run(&bus.address);
        let first = popup.heard.recv_timeout(TIMEOUT).unwrap();
        assert!(matches!(first, Heard::Following), "{first:?}");
        let second = popup.heard.recv_timeout(TIMEOUT).unwrap();
        assert!(
            matches!(second, Heard::Event(Event::DaemonGone)),
            "{second:?}"
        );
        let other = bus.connect();
        assert!(owned_becomes(&other, false));
        popup.names.send(NameChange::Take).unwrap();
        assert!(owned_becomes(&other, true));
        popup.names.send(NameChange::Release).unwrap();
        assert!(owned_becomes(&other, false));
        assert!(!bus.activated().exists(), "the popup started the daemon");
    }

    #[test]
    fn no_bus_is_an_error_and_nothing_is_followed() {
        let popup = run("unix:path=/nonexistent/furikaerukoto-bus");
        let reason = popup.ended.recv_timeout(TIMEOUT).unwrap().unwrap_err();
        assert!(reason.contains("session bus"), "{reason}");
        assert!(popup.heard.try_recv().is_err());
    }

    #[test]
    fn a_daemon_that_cannot_be_watched_is_never_followed() {
        let Some(bus) = PrivateBus::without_match_rules() else {
            return;
        };
        let popup = run(&bus.address);
        let reason = popup.ended.recv_timeout(TIMEOUT).unwrap().unwrap_err();
        assert!(reason.contains("cannot watch the daemon"), "{reason}");
        let heard: Vec<_> = popup.heard.try_iter().collect();
        assert!(heard.is_empty(), "{heard:?}");
    }

    #[test]
    fn a_closed_connection_is_an_error() {
        let Some(bus) = PrivateBus::start() else {
            return;
        };
        let popup = run(&bus.address);
        popup.heard.recv_timeout(TIMEOUT).unwrap();
        popup.heard.recv_timeout(TIMEOUT).unwrap();
        drop(bus);
        let reason = popup.ended.recv_timeout(TIMEOUT).unwrap().unwrap_err();
        assert!(reason.contains("closed"), "{reason}");
    }

    #[test]
    fn ends_quietly_once_nobody_listens() {
        let Some(bus) = PrivateBus::start() else {
            return;
        };
        let popup = run(&bus.address);
        drop(popup.heard);
        // Another event, if the first ones got through before the drop.
        let daemon = bus.connect();
        zbus::block_on(daemon.request_name(crate::dbus::BUS_NAME)).unwrap();
        zbus::block_on(daemon.release_name(crate::dbus::BUS_NAME)).unwrap();
        assert_eq!(popup.ended.recv_timeout(TIMEOUT).unwrap(), Ok(()));
    }

    /// The daemon skips its notifications while this name is owned.
    #[test]
    fn the_daemon_looks_for_the_name_the_popup_owns() {
        assert_eq!(POPUP_BUS_NAME, furikaerukoto_daemon::POPUP_BUS_NAME);
    }
}
