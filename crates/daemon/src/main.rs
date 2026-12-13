//! Replay daemon: owns portal sessions, pipelines, the D-Bus API and the global
//! shortcut. Runs as a systemd user service.
//!
//! For now it serves the D-Bus interface with [`IdleRecorder`]; capture (#9)
//! and save (#10) replace the recorder.

#![forbid(unsafe_code)]
#![warn(clippy::pedantic)]

use std::process::ExitCode;
use std::sync::Arc;
use std::time::Duration;

use furikaerukoto_daemon::{IdleRecorder, refresh, serve};
use zbus::connection::Builder;

/// How often recorder snapshots are turned into `PropertiesChanged`.
const REFRESH_INTERVAL: Duration = Duration::from_secs(1);

fn main() -> ExitCode {
    let conn = match zbus::block_on(serve(Builder::session(), Arc::new(IdleRecorder))) {
        Ok(conn) => conn,
        Err(e) => {
            eprintln!("furikaerukoto-daemon: {e}");
            return ExitCode::FAILURE;
        }
    };

    // zbus 6 has no public timer: sleep on this thread and run each refresh
    // in its own `block_on`. Between calls, zbus's helper thread keeps
    // serving the connection.
    loop {
        std::thread::sleep(REFRESH_INTERVAL);
        if let Err(e) = zbus::block_on(refresh::<IdleRecorder>(&conn)) {
            eprintln!("furikaerukoto-daemon: {e}");
            return ExitCode::FAILURE;
        }
    }
}
