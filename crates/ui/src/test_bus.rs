//! A private `dbus-daemon` for tests, so they never touch the user's session
//! bus. Its service directory activates `fyi.yoroi.Furikaerukoto` by
//! touching a file, which tests use to prove reads never start the daemon.

use std::io::{BufRead, BufReader};
use std::path::PathBuf;
use std::process::{Child, Command, Stdio};
use std::sync::atomic::{AtomicUsize, Ordering};

use zbus::Connection;

use crate::dbus::BUS_NAME;

/// A private `dbus-daemon`, removed on drop.
pub struct PrivateBus {
    child: Child,
    dir: PathBuf,
    /// Its address.
    pub address: String,
}

impl PrivateBus {
    /// A private bus whose service directory activates `fyi.yoroi.Furikaerukoto`
    /// by touching `activated` in its directory, or `None` without
    /// `dbus-daemon`.
    pub fn start() -> Option<Self> {
        Self::start_with("")
    }

    /// A bus that refuses every match rule, so nothing can be followed on it.
    pub fn without_match_rules() -> Option<Self> {
        Self::start_with(r#"<limit name="max_match_rules_per_connection">0</limit>"#)
    }

    /// [`Self::start`] with `extra` in the bus's configuration.
    fn start_with(extra: &str) -> Option<Self> {
        static COUNTER: AtomicUsize = AtomicUsize::new(0);
        let dir = std::env::temp_dir().join(format!(
            "furikaerukoto-ui-test-bus-{}-{}",
            std::process::id(),
            COUNTER.fetch_add(1, Ordering::Relaxed)
        ));
        let services = dir.join("services");
        std::fs::create_dir_all(&services).expect("create bus dir");
        std::fs::write(
            services.join(format!("{BUS_NAME}.service")),
            format!(
                "[D-BUS Service]\nName={BUS_NAME}\nExec=/bin/sh -c \"touch '{}'; exit 1\"\n",
                dir.join("activated").display()
            ),
        )
        .expect("write activation file");
        let config = dir.join("bus.conf");
        std::fs::write(
            &config,
            format!(
                r#"<!DOCTYPE busconfig PUBLIC "-//freedesktop//DTD D-Bus Bus Configuration 1.0//EN"
 "http://www.freedesktop.org/standards/dbus/1.0/busconfig.dtd">
<busconfig>
  <type>session</type>
  <listen>unix:dir={dir}</listen>
  <auth>EXTERNAL</auth>
  <servicedir>{services}</servicedir>
  <policy context="default">
<allow send_destination="*" eavesdrop="true"/>
<allow eavesdrop="true"/>
<allow own="*"/>
  </policy>
  {extra}
</busconfig>
"#,
                dir = dir.display(),
                services = services.display()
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
                eprintln!("dbus-daemon not found: skipping (install the `dbus` package)");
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

    pub fn activated(&self) -> PathBuf {
        self.dir.join("activated")
    }

    pub fn connect(&self) -> Connection {
        zbus::block_on(zbus::connection::Builder::address(self.address.as_str()).build())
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
