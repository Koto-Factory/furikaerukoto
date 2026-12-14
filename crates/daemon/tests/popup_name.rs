//! ADR 0013: the daemon follows the popup process's bus name through
//! `NameOwnerChanged` (no polling), on a private bus.

mod support;

use std::sync::mpsc;
use std::time::Duration;

use furikaerukoto_daemon::{POPUP_BUS_NAME, follow_name};
use support::{PrivateBus, run};

const WAIT: Duration = Duration::from_secs(5);

/// Runs [`follow_name`] on its own connection and thread; every answer
/// arrives on the returned channel.
fn follow(bus: &PrivateBus) -> mpsc::Receiver<bool> {
    let address = bus.address().to_owned();
    let (tx, rx) = mpsc::channel();
    std::thread::spawn(move || {
        zbus::block_on(async move {
            let daemon = zbus::connection::Builder::address(address.as_str())
                .build()
                .await
                .expect("connect");
            follow_name(&daemon, POPUP_BUS_NAME, |owned| tx.send(owned).is_ok())
                .await
                .expect("follow_name");
        });
    });
    rx
}

#[test]
fn reports_the_initial_owner_then_every_change() {
    run(|| async {
        let bus = PrivateBus::require();
        let rx = follow(&bus);
        assert_eq!(rx.recv_timeout(WAIT), Ok(false), "nobody owns it yet");

        let popup = bus.connect().await;
        popup.request_name(POPUP_BUS_NAME).await.unwrap();
        assert_eq!(rx.recv_timeout(WAIT), Ok(true));

        popup.release_name(POPUP_BUS_NAME).await.unwrap();
        assert_eq!(rx.recv_timeout(WAIT), Ok(false));

        popup.request_name(POPUP_BUS_NAME).await.unwrap();
        assert_eq!(rx.recv_timeout(WAIT), Ok(true));
        // The process going away releases the name too.
        drop(popup);
        assert_eq!(rx.recv_timeout(WAIT), Ok(false));
    });
}

#[test]
fn an_owner_present_at_start_is_reported() {
    run(|| async {
        let bus = PrivateBus::require();
        let popup = bus.connect().await;
        popup.request_name(POPUP_BUS_NAME).await.unwrap();
        let rx = follow(&bus);
        assert_eq!(rx.recv_timeout(WAIT), Ok(true));
    });
}
