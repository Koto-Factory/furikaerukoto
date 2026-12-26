//! The daemon's real D-Bus service with a scripted recorder, for tests of the
//! code that reads and calls it: a change of the interface fails them (#144).
//! Fakes are only for what the real service cannot do.

#[allow(clippy::unused_async_trait_impl)] // pedantic, which the daemon's tests are not
#[path = "../../daemon/tests/support/fake_recorder.rs"]
mod fake_recorder;

use std::sync::{Arc, mpsc};

use furikaerukoto_core::recorder::RecorderStatus;
use zbus::Connection;
use zbus::connection::Builder;

use crate::model::Event;
use crate::test_bus::PrivateBus;
use crate::watch::watch;

pub use fake_recorder::FakeRecorder;

/// The service on a private bus.
pub struct TestDaemon {
    pub recorder: Arc<FakeRecorder>,
    conn: Connection,
}

impl TestDaemon {
    pub fn serve(bus: &PrivateBus, recorder: FakeRecorder) -> Self {
        let recorder = Arc::new(recorder);
        let builder = Builder::address(bus.address.as_str());
        let conn = zbus::block_on(furikaerukoto_daemon::serve(builder, Arc::clone(&recorder)))
            .expect("serve on private bus");
        Self { recorder, conn }
    }

    /// Changes what the recorder reports and signals it, as the daemon does
    /// once a second.
    pub fn change(&self, change: impl FnOnce(&mut RecorderStatus)) {
        self.recorder.update(change);
        zbus::block_on(furikaerukoto_daemon::refresh::<FakeRecorder>(&self.conn))
            .expect("signal the changes");
    }

    /// Leaves the bus.
    pub fn close(self) {
        zbus::block_on(self.conn.close()).expect("close the daemon's connection");
    }
}

/// What [`watch`] tells the window about the daemon on `bus`.
pub fn events(bus: &PrivateBus) -> mpsc::Receiver<Event> {
    let conn = bus.connect();
    let (tx, rx) = mpsc::channel();
    std::thread::spawn(move || {
        let _ = zbus::block_on(watch(&conn, |event| tx.send(event).is_ok()));
    });
    rx
}
