//! Replay daemon: owns portal sessions, pipelines, the D-Bus API and the global
//! shortcut. Runs as a systemd user service.
//!
//! It takes the bus name first (single instance, ADR 0001), then starts
//! capture (ADR 0006). A capture failure leaves it serving in `error`;
//! `Start` and `Stop` pause and resume (ADR 0014). Once the app has owned
//! its bus name, the daemon stops and exits when that name goes away.

#![forbid(unsafe_code)]
#![warn(clippy::pedantic)]

use std::process::ExitCode;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, OnceLock};
use std::time::Duration;

use furikaerukoto_capture::portal::{Registered, run_save_shortcut};
use furikaerukoto_capture::wake_phrase::{self, LoadError};
use furikaerukoto_core::locations::{config_path, load, resolve_clip_dir};
use furikaerukoto_core::recorder::Recorder;
use furikaerukoto_core::wake_phrase::models_dir;
use furikaerukoto_daemon::recorder::{CaptureRecorder, Setup, Sources};
use furikaerukoto_daemon::token::token_path;
use furikaerukoto_daemon::{
    POPUP_BUS_NAME, follow_name, popup_present, refresh, save_and_signal, serve, set_notifications,
    wait_for_app_quit,
};
use zbus::connection::Builder;

/// How often recorder snapshots are turned into `PropertiesChanged`.
const REFRESH_INTERVAL: Duration = Duration::from_secs(1);

fn main() -> ExitCode {
    // The setup needs the connection (notifications), which needs the
    // recorder: it is filled in right after `serve`. A start can come
    // before that: when a `Start` call activates the daemon, the bus
    // delivers it as soon as `serve` owns the name. Such a start waits.
    let bus: Arc<OnceLock<zbus::Connection>> = Arc::default();
    let setup_bus = Arc::clone(&bus);
    let recorder = Arc::new(CaptureRecorder::new(move || setup(setup_bus.wait())));
    let conn = match zbus::block_on(serve(Builder::session(), Arc::clone(&recorder))) {
        Ok(conn) => conn,
        Err(e) => {
            eprintln!("furikaerukoto-daemon: {e}");
            return ExitCode::FAILURE;
        }
    };
    let _ = bus.set(conn.clone());

    follow_popup(&conn);
    follow_app(&conn, &recorder);
    bind_shortcut_after_start(&conn, &recorder);
    listen_for_wake_phrase(&conn, &recorder);

    // Returns at once; the portal dialog runs on a thread of its own while
    // this one keeps the properties current.
    recorder.start();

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

/// Saves for `what`, with the same signals as a `Save` call, on a thread of
/// its own, so the caller keeps noticing presses and phrases.
fn save_in_background(conn: &zbus::Connection, what: &'static str) {
    let conn = conn.clone();
    std::thread::spawn(
        move || match zbus::block_on(save_and_signal::<CaptureRecorder>(&conn)) {
            Ok(path) => eprintln!("furikaerukoto-daemon: {what} saved {path}"),
            Err(e) => eprintln!("furikaerukoto-daemon: {what} save failed: {e}"),
        },
    );
}

/// Saves on every wake phrase (#110, ADR 0025), if the config asks for it.
/// The window downloads the models; the daemon only reads them.
fn listen_for_wake_phrase(conn: &zbus::Connection, recorder: &CaptureRecorder) {
    let conn = conn.clone();
    recorder.listen_with(
        |phrase| {
            let dir = models_dir(std::env::var_os("XDG_DATA_HOME"), std::env::var_os("HOME"))
                .ok_or_else(|| LoadError::NoModel("HOME is not set".into()))?;
            wake_phrase::load(&dir, phrase)
        },
        move || save_in_background(&conn, "wake phrase"),
    );
}

/// Binds the global shortcut (#11) and saves on every press, with the same
/// signals as a `Save` call. Runs until the portal session ends; without the
/// portal the daemon keeps working for the CLI.
fn save_shortcut(registered: Registered, conn: &zbus::Connection) {
    let result = run_save_shortcut(registered, || {
        save_in_background(conn, "hotkey");
    });
    if let Err(e) = result {
        eprintln!("furikaerukoto-daemon: {e}");
    }
}

/// Binds the global shortcut after the first successful start, and again
/// after a start if its portal session has ended (the dialog was
/// cancelled). It stays bound while recording is stopped (ADR 0014).
fn bind_shortcut_after_start(conn: &zbus::Connection, recorder: &CaptureRecorder) {
    let bound = Arc::new(AtomicBool::new(false));
    let conn = conn.clone();
    recorder.on_started(move |registered| {
        let Some(registered) = registered else { return };
        if bound.swap(true, Ordering::SeqCst) {
            return;
        }
        let bound = Arc::clone(&bound);
        let conn = conn.clone();
        std::thread::spawn(move || {
            save_shortcut(registered, &conn);
            bound.store(false, Ordering::SeqCst);
        });
    });
}

/// How long running saves may hold up the exit: as long as the app waits for
/// an answer to `Save`.
const SAVES_LIMIT: Duration = Duration::from_secs(60);

/// Recording follows the app (ADR 0014): when the app's bus name had an
/// owner and loses it, stop capture, let running saves finish (#163) and
/// exit with status 0, so systemd does not restart the daemon. If following
/// fails, the daemon keeps running, as it would without the app.
fn follow_app(conn: &zbus::Connection, recorder: &Arc<CaptureRecorder>) {
    let conn = conn.clone();
    let recorder = Arc::clone(recorder);
    std::thread::spawn(move || {
        let quit = wait_for_app_quit(&conn, || {
            eprintln!("furikaerukoto-daemon: the app quit; stopping");
            recorder.stop_and_wait();
            if !recorder.wait_for_saves(SAVES_LIMIT) {
                eprintln!("furikaerukoto-daemon: a save did not finish in time; it is lost");
            }
        });
        match quit {
            Ok(true) => std::process::exit(0),
            Ok(false) => {}
            Err(e) => eprintln!("furikaerukoto-daemon: cannot follow the app: {e}"),
        }
    });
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

/// Loads the config and resolves the clip directory for one start. Turns
/// notifications on first, so a config failure is notified too; the
/// config can then switch them off.
fn setup(conn: &zbus::Connection) -> Result<Setup, String> {
    set_notify(conn, true);
    let path = config_path(
        std::env::var_os("XDG_CONFIG_HOME"),
        std::env::var_os("HOME"),
    )
    .ok_or("cannot find the config directory: HOME is unset or not absolute")?;
    let config = load(&path).map_err(|e| e.to_string())?;
    set_notify(conn, config.notifications.enabled);
    let clip_dir = resolve_clip_dir(config.clips.directory.as_deref())
        .map_err(|e| format!("cannot find the clip directory: {e}"))?;
    eprintln!(
        "furikaerukoto-daemon: config {}, clips in {}",
        path.display(),
        clip_dir.display()
    );
    Ok(Setup {
        config,
        clip_dir,
        sources: Sources::Desktop,
        token_file: token_path(std::env::var_os("XDG_STATE_HOME"), std::env::var_os("HOME")),
    })
}
