//! Test support: a private `dbus-daemon`, a peer-to-peer fallback, and small
//! async helpers. Nothing here touches the user's session bus.

#![allow(dead_code)] // each test binary uses a different part

use std::future::{Future, poll_fn};
use std::io::{BufRead, BufReader};
use std::path::PathBuf;
use std::pin::Pin;
use std::process::{Child, Command, Stdio};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::mpsc;
use std::time::Duration;

use zbus::export::futures_core::Stream;

/// How long any single test may run before it is failed.
pub const TEST_TIMEOUT: Duration = Duration::from_secs(20);

/// A `dbus-daemon` with its own config and socket in a temporary directory.
/// No service directories are configured, so nothing can be activated.
pub struct PrivateBus {
    child: Child,
    dir: PathBuf,
    address: String,
}

impl PrivateBus {
    /// Starts a private bus, or returns `None` if `dbus-daemon` is not
    /// installed.
    pub fn start() -> Option<Self> {
        Self::start_with(None)
    }

    /// A private bus on which `fyi.yoroi.Furikaerukoto` is activatable: an
    /// activation runs `exec` (a command line, as in a `.service` file).
    pub fn with_activation(exec: &str) -> Self {
        Self::start_with(Some(exec)).expect("dbus-daemon not found: install the `dbus` package")
    }

    fn start_with(exec: Option<&str>) -> Option<Self> {
        static COUNTER: AtomicUsize = AtomicUsize::new(0);
        let dir = std::env::temp_dir().join(format!(
            "furikaerukoto-test-bus-{}-{}",
            std::process::id(),
            COUNTER.fetch_add(1, Ordering::Relaxed)
        ));
        std::fs::create_dir_all(&dir).expect("create bus dir");
        let config = dir.join("bus.conf");
        let servicedir = match exec {
            Some(exec) => {
                let services = dir.join("services");
                std::fs::create_dir_all(&services).expect("create service dir");
                std::fs::write(
                    services.join("fyi.yoroi.Furikaerukoto.service"),
                    format!("[D-BUS Service]\nName=fyi.yoroi.Furikaerukoto\nExec={exec}\n"),
                )
                .expect("write service file");
                format!("<servicedir>{}</servicedir>", services.display())
            }
            None => String::new(),
        };
        std::fs::write(
            &config,
            format!(
                r#"<!DOCTYPE busconfig PUBLIC "-//freedesktop//DTD D-Bus Bus Configuration 1.0//EN"
 "http://www.freedesktop.org/standards/dbus/1.0/busconfig.dtd">
<busconfig>
  <type>session</type>
  <listen>unix:dir={}</listen>
  {servicedir}
  <auth>EXTERNAL</auth>
  <policy context="default">
    <allow send_destination="*" eavesdrop="true"/>
    <allow eavesdrop="true"/>
    <allow own="*"/>
  </policy>
</busconfig>
"#,
                dir.display()
            ),
        )
        .expect("write bus config");

        let mut child = match Command::new("dbus-daemon")
            .arg(format!("--config-file={}", config.display()))
            .args(["--nofork", "--nopidfile", "--print-address=1"])
            .env_remove("DBUS_SESSION_BUS_ADDRESS")
            .stdin(Stdio::null())
            .stdout(Stdio::piped())
            .stderr(Stdio::inherit())
            .spawn()
        {
            Ok(child) => child,
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => {
                let _ = std::fs::remove_dir_all(&dir);
                return None;
            }
            Err(e) => panic!("cannot start dbus-daemon: {e}"),
        };
        let mut line = String::new();
        BufReader::new(child.stdout.take().expect("stdout"))
            .read_line(&mut line)
            .expect("read bus address");
        let address = line.trim().to_owned();
        assert!(!address.is_empty(), "dbus-daemon printed no address");
        Some(Self {
            child,
            dir,
            address,
        })
    }

    /// Starts a private bus and panics with a clear message if
    /// `dbus-daemon` is missing.
    pub fn require() -> Self {
        Self::start().expect(
            "dbus-daemon not found: install the `dbus` package to run the bus tests (see docs/dependencies.md)",
        )
    }

    pub fn address(&self) -> &str {
        &self.address
    }

    /// A new client connection to this bus.
    pub async fn connect(&self) -> zbus::Connection {
        zbus::connection::Builder::address(self.address())
            .build()
            .await
            .expect("connect to private bus")
    }
}

impl Drop for PrivateBus {
    fn drop(&mut self) {
        let _ = self.child.kill();
        let _ = self.child.wait();
        let _ = std::fs::remove_dir_all(&self.dir);
    }
}

/// Runs `test` on its own thread inside `zbus::block_on` and fails if it
/// takes longer than [`TEST_TIMEOUT`], so a missing signal fails the test
/// instead of hanging it.
pub fn run<F, Fut>(test: F)
where
    F: FnOnce() -> Fut + Send + 'static,
    Fut: Future<Output = ()>,
{
    let (tx, rx) = mpsc::channel();
    let handle = std::thread::spawn(move || {
        zbus::block_on(test());
        let _ = tx.send(());
    });
    match rx.recv_timeout(TEST_TIMEOUT) {
        Ok(()) => handle.join().expect("test thread"),
        Err(mpsc::RecvTimeoutError::Disconnected) => {
            // The test panicked: re-raise its panic.
            if let Err(panic) = handle.join() {
                std::panic::resume_unwind(panic);
            }
        }
        Err(mpsc::RecvTimeoutError::Timeout) => panic!("test timed out after {TEST_TIMEOUT:?}"),
    }
}

/// The next item of a stream.
pub async fn next<S: Stream + Unpin>(stream: &mut S) -> Option<S::Item> {
    poll_fn(|cx| Pin::new(&mut *stream).poll_next(cx)).await
}
