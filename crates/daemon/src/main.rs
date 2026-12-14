//! Replay daemon: owns portal sessions, pipelines, the D-Bus API and the global
//! shortcut. Runs as a systemd user service.
//!
//! It takes the bus name first (single instance, ADR 0001), then starts
//! capture (ADR 0006). A capture failure leaves it serving in `error`.

#![forbid(unsafe_code)]
#![warn(clippy::pedantic)]

use std::process::ExitCode;
use std::sync::Arc;
use std::time::Duration;

use furikaerukoto_capture::portal::{Registered, run_save_shortcut};
use furikaerukoto_core::locations::{config_path, load, resolve_clip_dir};
use furikaerukoto_core::recorder::Recorder;
use furikaerukoto_core::status::State;
use furikaerukoto_daemon::recorder::{CaptureRecorder, Setup, Sources};
use furikaerukoto_daemon::token::token_path;
use furikaerukoto_daemon::{
    POPUP_BUS_NAME, follow_name, popup_present, refresh, save_and_signal, serve, set_notifications,
};
use zbus::connection::Builder;

/// How often recorder snapshots are turned into `PropertiesChanged`.
const REFRESH_INTERVAL: Duration = Duration::from_secs(1);

fn main() -> ExitCode {
    let recorder = Arc::new(CaptureRecorder::new());
    let conn = match zbus::block_on(serve(Builder::session(), Arc::clone(&recorder))) {
        Ok(conn) => conn,
        Err(e) => {
            eprintln!("furikaerukoto-daemon: {e}");
            return ExitCode::FAILURE;
        }
    };

    follow_popup(&conn);

    // The portal dialog may stay open for minutes: start on its own thread
    // while this one keeps the properties current.
    let shortcut_conn = conn.clone();
    std::thread::spawn(move || {
        start(&recorder, &shortcut_conn);
        if recorder.status().status.state() == State::Recording
            && let Some(registered) = recorder.registered()
        {
            save_shortcut(registered, &shortcut_conn);
        }
    });

    // zbus 6 has no public timer: sleep on this thread and run each refresh
    // in its own `block_on`. Between calls, zbus's helper thread keeps
    // serving the connection.
    loop {
        std::thread::sleep(REFRESH_INTERVAL);
        if let Err(e) = zbus::block_on(refresh::<CaptureRecorder>(&conn)) {
            eprintln!("furikaerukoto-daemon: {e}");
            return ExitCode::FAILURE;
        }
    }
}

/// Binds the global shortcut (#11) and saves on every press, with the same
/// signals as a `Save` call. Runs until the portal session ends; without the
/// portal the daemon keeps working for the CLI.
fn save_shortcut(registered: Registered, conn: &zbus::Connection) {
    let result = run_save_shortcut(registered, || {
        let conn = conn.clone();
        // Saves run on their own thread, so presses keep arriving.
        std::thread::spawn(move || {
            match zbus::block_on(save_and_signal::<CaptureRecorder>(&conn)) {
                Ok(path) => eprintln!("furikaerukoto-daemon: hotkey saved {path}"),
                Err(e) => eprintln!("furikaerukoto-daemon: hotkey save failed: {e}"),
            }
        });
    });
    if let Err(e) = result {
        eprintln!("furikaerukoto-daemon: {e}");
    }
}

/// Keeps the popup flag current from `NameOwnerChanged` on a thread of its
/// own (ADR 0013). If following fails, the flag stays unset and every save
/// is notified, which is the safe side.
fn follow_popup(conn: &zbus::Connection) {
    let conn = conn.clone();
    std::thread::spawn(move || {
        let result = zbus::block_on(async {
            let flag = popup_present::<CaptureRecorder>(&conn).await?;
            follow_name(&conn, POPUP_BUS_NAME, |present| {
                flag.store(present, std::sync::atomic::Ordering::Relaxed);
                true
            })
            .await
        });
        if let Err(e) = result {
            eprintln!("furikaerukoto-daemon: cannot follow the save popup: {e}");
        }
    });
}

/// Turns desktop notifications on or off (#19); a failure is logged.
fn set_notify(conn: &zbus::Connection, enabled: bool) {
    if let Err(e) = zbus::block_on(set_notifications::<CaptureRecorder>(conn, enabled)) {
        eprintln!("furikaerukoto-daemon: {e}");
    }
}

/// Loads the config, resolves the clip directory and starts capture.
fn start(recorder: &CaptureRecorder, conn: &zbus::Connection) {
    // On by default, so a config or capture failure is seen too; the
    // config can switch them off below.
    set_notify(conn, true);
    let Some(path) = config_path(
        std::env::var_os("XDG_CONFIG_HOME"),
        std::env::var_os("HOME"),
    ) else {
        recorder.fail_start("cannot find the config directory: HOME is unset or not absolute");
        return;
    };
    let config = match load(&path) {
        Ok(config) => config,
        Err(e) => return recorder.fail_start(&e.to_string()),
    };
    set_notify(conn, config.notifications.enabled);
    let clip_dir = match resolve_clip_dir(config.clips.directory.as_deref()) {
        Ok(dir) => dir,
        Err(e) => return recorder.fail_start(&format!("cannot find the clip directory: {e}")),
    };
    eprintln!(
        "furikaerukoto-daemon: config {}, clips in {}",
        path.display(),
        clip_dir.display()
    );
    recorder.start(Setup {
        config,
        clip_dir,
        sources: Sources::Desktop,
        token_file: token_path(std::env::var_os("XDG_STATE_HOME"), std::env::var_os("HOME")),
    });
}
