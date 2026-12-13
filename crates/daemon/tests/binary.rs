//! The `furikaerukoto-daemon` binary on a private bus: it owns the name, and
//! a second instance exits with an error. Every child gets an explicit
//! `DBUS_SESSION_BUS_ADDRESS`, so none can fall back to the user's session
//! bus.

mod support;

use std::process::{Child, Command, Output, Stdio};
use std::time::{Duration, Instant};

use furikaerukoto_daemon::{BUS_NAME, INTERFACE, OBJECT_PATH};
use support::{PrivateBus, run};
use zbus::fdo;
use zbus::names::BusName;

const DAEMON: &str = env!("CARGO_BIN_EXE_furikaerukoto-daemon");

fn daemon(address: &str) -> Command {
    let mut cmd = Command::new(DAEMON);
    cmd.env("DBUS_SESSION_BUS_ADDRESS", address)
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped());
    cmd
}

/// Kills the daemon when the test ends, pass or fail.
struct Running(Child);

impl Drop for Running {
    fn drop(&mut self) {
        let _ = self.0.kill();
        let _ = self.0.wait();
    }
}

async fn wait_for_name(dbus: &fdo::DBusProxy<'_>, daemon: &mut Running) {
    let name = BusName::try_from(BUS_NAME).unwrap();
    let deadline = Instant::now() + Duration::from_secs(10);
    while !dbus.name_has_owner(name.clone()).await.unwrap() {
        if let Some(status) = daemon.0.try_wait().unwrap() {
            panic!("daemon exited early with {status}");
        }
        assert!(Instant::now() < deadline, "daemon never took {BUS_NAME}");
        std::thread::sleep(Duration::from_millis(20));
    }
}

/// Runs `cmd` to completion, killing it if it takes longer than 10 s.
fn output_within_10s(cmd: &mut Command) -> Output {
    let mut child = cmd.spawn().unwrap();
    let deadline = Instant::now() + Duration::from_secs(10);
    while child.try_wait().unwrap().is_none() {
        if Instant::now() > deadline {
            let _ = child.kill();
            let out = child.wait_with_output().unwrap();
            panic!("still running after 10 s; stderr: {}", stderr(&out));
        }
        std::thread::sleep(Duration::from_millis(20));
    }
    child.wait_with_output().unwrap()
}

fn stderr(out: &Output) -> String {
    String::from_utf8_lossy(&out.stderr).into_owned()
}

#[test]
fn daemon_owns_the_name_and_reports_idle() {
    run(|| async {
        let bus = PrivateBus::require();
        let mut first = Running(daemon(bus.address()).spawn().unwrap());
        let client = bus.connect().await;
        let dbus = fdo::DBusProxy::new(&client).await.unwrap();
        wait_for_name(&dbus, &mut first).await;

        let props = fdo::PropertiesProxy::builder(&client)
            .destination(BUS_NAME)
            .path(OBJECT_PATH)
            .build()
            .await
            .unwrap();
        let state = props
            .get(INTERFACE.try_into().unwrap(), "State")
            .await
            .unwrap();
        assert_eq!(String::try_from(state).unwrap(), "idle");
    });
}

#[test]
fn second_instance_exits_non_zero_with_a_clear_message() {
    run(|| async {
        let bus = PrivateBus::require();
        let mut first = Running(daemon(bus.address()).spawn().unwrap());
        let client = bus.connect().await;
        let dbus = fdo::DBusProxy::new(&client).await.unwrap();
        wait_for_name(&dbus, &mut first).await;
        let name = BusName::try_from(BUS_NAME).unwrap();
        let owner = dbus.get_name_owner(name.clone()).await.unwrap();

        let second = output_within_10s(&mut daemon(bus.address()));
        assert_eq!(second.status.code(), Some(1), "{}", stderr(&second));
        assert_eq!(
            stderr(&second).trim_end(),
            "furikaerukoto-daemon: another instance already owns fyi.yoroi.Furikaerukoto on the session bus"
        );

        // The first instance still runs and still owns the name.
        assert!(first.0.try_wait().unwrap().is_none());
        assert_eq!(dbus.get_name_owner(name).await.unwrap(), owner);
    });
}

#[test]
fn no_bus_exits_non_zero_with_a_message() {
    let dir = std::env::temp_dir().join(format!("furikaerukoto-no-bus-{}", std::process::id()));
    let out = output_within_10s(&mut daemon(&format!(
        "unix:path={}",
        dir.join("missing").display()
    )));
    assert_eq!(out.status.code(), Some(1), "{}", stderr(&out));
    assert!(
        stderr(&out).starts_with("furikaerukoto-daemon: cannot serve fyi.yoroi.Furikaerukoto: "),
        "{}",
        stderr(&out)
    );
}
