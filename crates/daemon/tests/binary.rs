//! The `furikaerukoto-daemon` binary on a private bus: it owns the name, and
//! a second instance exits with an error. Every child gets an explicit
//! `DBUS_SESSION_BUS_ADDRESS`, so none can fall back to the user's session
//! bus, and its own `HOME` and XDG directories, so it never reads the
//! user's config or writes to their clip folder.
//!
//! The private bus has no portal, so the daemon's capture start fails at
//! `Registry.Register` (ADR 0005), as it would without the `.desktop` file.

mod support;

use std::process::{Child, Command, Output, Stdio};
use std::sync::mpsc;
use std::time::{Duration, Instant};

use furikaerukoto_daemon::{APP_BUS_NAME, BUS_NAME, INTERFACE, OBJECT_PATH, wait_for_app_quit};
use support::{PrivateBus, run};
use zbus::fdo;
use zbus::names::BusName;

const DAEMON: &str = env!("CARGO_BIN_EXE_furikaerukoto-daemon");

const LIMIT: Duration = Duration::from_secs(10);

fn daemon(address: &str) -> Command {
    let home =
        std::env::temp_dir().join(format!("furikaerukoto-binary-home-{}", std::process::id()));
    let mut cmd = Command::new(DAEMON);
    cmd.env("DBUS_SESSION_BUS_ADDRESS", address)
        .env("HOME", &home)
        .env("XDG_CONFIG_HOME", home.join("config"))
        .env("XDG_STATE_HOME", home.join("state"))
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

/// Reads a string property of the daemon's interface.
async fn property(client: &zbus::Connection, name: &str) -> String {
    let props = fdo::PropertiesProxy::builder(client)
        .destination(BUS_NAME)
        .path(OBJECT_PATH)
        .cache_properties(zbus::proxy::CacheProperties::No)
        .build()
        .await
        .unwrap();
    let value = props
        .get(INTERFACE.try_into().unwrap(), name)
        .await
        .unwrap();
    String::try_from(value).unwrap()
}

#[test]
fn without_a_portal_the_daemon_keeps_serving_in_error() {
    run(|| async {
        let bus = PrivateBus::require();
        let mut first = Running(daemon(bus.address()).spawn().unwrap());
        let client = bus.connect().await;
        let dbus = fdo::DBusProxy::new(&client).await.unwrap();
        wait_for_name(&dbus, &mut first).await;

        // Capture starts at launch (ADR 0006) and fails at Register.
        let deadline = Instant::now() + Duration::from_secs(10);
        loop {
            let state = property(&client, "State").await;
            if state == "error" {
                break;
            }
            assert!(
                ["idle", "starting"].contains(&state.as_str()),
                "unexpected state {state}"
            );
            assert!(Instant::now() < deadline, "still {state} after 10 s");
            std::thread::sleep(Duration::from_millis(50));
        }
        let error = property(&client, "LastError").await;
        assert!(
            error.starts_with("cannot register app id fyi.yoroi.Furikaerukoto with the portal"),
            "{error}"
        );
        assert!(error.ends_with("start recording again to retry"), "{error}");
        // Still running and serving.
        assert!(first.0.try_wait().unwrap().is_none());
        assert_eq!(property(&client, "State").await, "error");
    });
}

#[test]
fn invalid_config_is_reported_on_the_bus() {
    run(|| async {
        let bus = PrivateBus::require();
        let mut cmd = daemon(bus.address());
        let config = std::env::temp_dir().join(format!(
            "furikaerukoto-binary-config-{}",
            std::process::id()
        ));
        std::fs::create_dir_all(config.join("furikaerukoto")).unwrap();
        std::fs::write(
            config.join("furikaerukoto/config.toml"),
            "[video]\nframerate = 500\n",
        )
        .unwrap();
        cmd.env("XDG_CONFIG_HOME", &config);
        let mut first = Running(cmd.spawn().unwrap());
        let client = bus.connect().await;
        let dbus = fdo::DBusProxy::new(&client).await.unwrap();
        wait_for_name(&dbus, &mut first).await;

        let deadline = Instant::now() + Duration::from_secs(10);
        while property(&client, "State").await != "error" {
            assert!(Instant::now() < deadline, "never reached error");
            std::thread::sleep(Duration::from_millis(50));
        }
        let error = property(&client, "LastError").await;
        let _ = std::fs::remove_dir_all(&config);
        assert!(
            error.contains("config.toml: video.framerate (line 2): must be between 1 and 240"),
            "{error}"
        );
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

/// ADR 0005: the portal only accepts the app ID if GLib can load the
/// `.desktop` file, which needs `Exec` to name an existing program. The
/// template gets an absolute path at install time.
#[test]
fn desktop_template_execs_an_absolute_installed_binary() {
    let template = std::fs::read_to_string(concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/../../data/fyi.yoroi.Furikaerukoto.desktop.in"
    ))
    .unwrap();
    let exec: Vec<&str> = template
        .lines()
        .filter_map(|l| l.strip_prefix("Exec="))
        .collect();
    // Quoted, so an install path with spaces still loads. The menu entry
    // opens the window (#17); the package always builds it (ADR 0010).
    assert_eq!(exec, ["\"@bindir@/furikaerukoto-ui\""]);
    assert!(!template.contains("NoDisplay"));
}

/// Waits up to 10 s for the daemon to exit and returns its exit code.
fn exit_code_within_10s(daemon: &mut Running) -> Option<i32> {
    let deadline = Instant::now() + Duration::from_secs(10);
    loop {
        if let Some(status) = daemon.0.try_wait().unwrap() {
            return status.code();
        }
        assert!(Instant::now() < deadline, "daemon still running after 10 s");
        std::thread::sleep(Duration::from_millis(20));
    }
}

/// ADR 0014: recording follows the app. Once the app's name has had an
/// owner, its going away (Quit or a crash) ends the daemon with status 0,
/// so systemd does not restart it.
#[test]
fn exits_with_status_0_when_the_app_goes_away() {
    run(|| async {
        let bus = PrivateBus::require();
        let mut d = Running(daemon(bus.address()).spawn().unwrap());
        let client = bus.connect().await;
        let dbus = fdo::DBusProxy::new(&client).await.unwrap();
        wait_for_name(&dbus, &mut d).await;

        let app = bus.connect().await;
        app.request_name(APP_BUS_NAME).await.unwrap();
        std::thread::sleep(Duration::from_millis(300));
        assert!(
            d.0.try_wait().unwrap().is_none(),
            "exited while the app runs"
        );

        drop(app);
        assert_eq!(exit_code_within_10s(&mut d), Some(0));
    });
}

/// #163: stopping waits for running saves. An app started meanwhile records
/// with this daemon, which then has to stay until that app quits as well.
#[test]
fn an_app_that_is_back_after_the_stop_keeps_the_daemon() {
    let bus = PrivateBus::require();
    let claim = || {
        zbus::block_on(async {
            let app = bus.connect().await;
            app.request_name(APP_BUS_NAME).await.unwrap();
            app
        })
    };
    let app = claim();
    let conn = zbus::block_on(bus.connect());
    let (stopping, stops) = mpsc::channel();
    let (go_on, stopped) = mpsc::channel::<()>();
    let (end, ended) = mpsc::channel();
    std::thread::spawn(move || {
        let quit = wait_for_app_quit(&conn, || {
            stopping.send(()).unwrap();
            let _ = stopped.recv();
        });
        let _ = end.send(quit);
    });
    // Until it has seen the app.
    std::thread::sleep(Duration::from_millis(500));

    drop(app);
    stops.recv_timeout(LIMIT).expect("no stop after the quit");
    let app = claim();
    go_on.send(()).unwrap();
    let early = ended.recv_timeout(Duration::from_secs(1));
    assert!(early.is_err(), "exited under the new app");

    drop(app);
    let second = stops.recv_timeout(LIMIT);
    second.expect("no stop after the second quit");
    go_on.send(()).unwrap();
    assert_eq!(ended.recv_timeout(LIMIT).unwrap(), Ok(true));
}

/// A daemon that never saw the app (CLI only, `systemctl`) keeps running.
#[test]
fn keeps_running_without_ever_seeing_the_app() {
    run(|| async {
        let bus = PrivateBus::require();
        let mut d = Running(daemon(bus.address()).spawn().unwrap());
        let client = bus.connect().await;
        let dbus = fdo::DBusProxy::new(&client).await.unwrap();
        wait_for_name(&dbus, &mut d).await;
        std::thread::sleep(Duration::from_secs(1));
        assert!(d.0.try_wait().unwrap().is_none());
    });
}

/// Ends the activated daemon (not our child) when the test ends.
struct Activated(Option<u32>);

impl Drop for Activated {
    fn drop(&mut self) {
        if let Some(pid) = self.0 {
            let _ = Command::new("kill").arg(pid.to_string()).status();
        }
    }
}

/// The app launches the daemon by calling `Start` (ADR 0014). The bus
/// delivers that call as soon as the daemon owns its name, which once came
/// before the daemon had its connection for the setup: the start panicked
/// and the daemon stayed `starting` for good. Without a portal it must end
/// in `error`, like a launch without the call.
#[test]
fn a_start_call_that_activates_the_daemon_runs_the_start() {
    run(|| async {
        let home = std::env::temp_dir().join(format!(
            "furikaerukoto-activated-home-{}",
            std::process::id()
        ));
        let bus = PrivateBus::with_activation(&format!(
            "/usr/bin/env HOME={h} XDG_CONFIG_HOME={h}/config XDG_STATE_HOME={h}/state {DAEMON}",
            h = home.display()
        ));
        let client = bus.connect().await;
        let proxy = zbus::Proxy::new(&client, BUS_NAME, OBJECT_PATH, INTERFACE)
            .await
            .unwrap();
        // Activates the daemon; the call is its first message.
        proxy.call_method("Start", &()).await.unwrap();

        let dbus = fdo::DBusProxy::new(&client).await.unwrap();
        let pid = dbus
            .get_connection_unix_process_id(BusName::try_from(BUS_NAME).unwrap())
            .await
            .ok();
        let _daemon = Activated(pid);

        let deadline = Instant::now() + Duration::from_secs(10);
        loop {
            let state = property(&client, "State").await;
            if state == "error" {
                break;
            }
            assert!(Instant::now() < deadline, "still {state} after 10 s");
            std::thread::sleep(Duration::from_millis(50));
        }
        let error = property(&client, "LastError").await;
        assert!(
            error.starts_with("cannot register app id fyi.yoroi.Furikaerukoto with the portal"),
            "{error}"
        );
        let _ = std::fs::remove_dir_all(&home);
    });
}
