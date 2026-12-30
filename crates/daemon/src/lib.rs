//! Replay daemon library: the D-Bus service `fyi.yoroi.Furikaerukoto1` at
//! `/fyi/yoroi/Furikaerukoto` on the bus name `fyi.yoroi.Furikaerukoto`
//! (ADR 0001, `docs/dbus.md`), plus the clip-file and config helpers.

// `deny`, not `forbid`: `trim` needs one `allow` for its glibc call.
#![deny(unsafe_code)]
#![warn(clippy::pedantic)]

pub mod clip_files;
pub mod notify;
mod pending;
pub mod recorder;
pub mod token;
pub mod trim;

use std::collections::HashMap;
use std::fmt;
use std::future::Future;
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::{Arc, Mutex, mpsc};
use std::time::Duration;

use furikaerukoto_core::config::Codec;
use furikaerukoto_core::levels::BUCKET;
use furikaerukoto_core::log_line;
use furikaerukoto_core::recorder::{LiveBuffer, Recorder, RecorderStatus, SaveError};
use furikaerukoto_core::source::Source;
use furikaerukoto_core::status::State;
use notify::Notice;
use pending::PendingSaves;
use recorder::CaptureRecorder;
use zbus::connection::Builder;
use zbus::export::futures_core::Stream;
use zbus::object_server::SignalEmitter;
use zbus::{Connection, OwnedVariant, Variant, interface};

/// Well-known bus name; owning it is the single-instance guarantee.
pub const BUS_NAME: &str = "fyi.yoroi.Furikaerukoto";
/// Object path of the service.
pub const OBJECT_PATH: &str = "/fyi/yoroi/Furikaerukoto";
/// Interface name, major version included.
pub const INTERFACE: &str = "fyi.yoroi.Furikaerukoto1";
/// Owned by the popup process while it can show the save popup (ADR 0013).
/// A marker only: nothing is served under it.
pub const POPUP_BUS_NAME: &str = "fyi.yoroi.Furikaerukoto.Popup";

/// Errors returned by the interface's methods.
#[derive(Debug, zbus::DBusError)]
#[zbus(prefix = "fyi.yoroi.Furikaerukoto1.Error")]
pub enum ServiceError {
    /// A D-Bus error.
    #[zbus(error)]
    ZBus(zbus::Error),
    /// `Save` while not recording.
    NotRecording(String),
    /// The recorder failed to save.
    SaveFailed(String),
}

impl From<SaveError> for ServiceError {
    fn from(e: SaveError) -> Self {
        let message = e.to_string();
        match e {
            SaveError::NotRecording => Self::NotRecording(message),
            SaveError::Failed(_) => Self::SaveFailed(message),
        }
    }
}

/// A recorder that never records: always idle, `save` fails with
/// [`SaveError::NotRecording`], `start` and `stop` do nothing. For tests.
#[derive(Debug, Clone, Copy, Default)]
pub struct IdleRecorder;

impl Recorder for IdleRecorder {
    fn status(&self) -> RecorderStatus {
        RecorderStatus::default()
    }

    fn save(&self) -> impl Future<Output = Result<PathBuf, SaveError>> + Send {
        std::future::ready(Err(SaveError::NotRecording))
    }

    fn save_last(&self, _: Duration) -> impl Future<Output = Result<PathBuf, SaveError>> + Send {
        self.save()
    }

    fn live_buffer(&self) -> Option<LiveBuffer> {
        None
    }

    fn start(&self) {}

    fn stop(&self) {}

    fn change_source(&self) -> Result<(), String> {
        Ok(())
    }
}

/// How long a notification server that does not answer may hold up the exit.
const NOTIFY_LIMIT: Duration = Duration::from_secs(3);

/// The served object. Property values come from the last snapshot taken by
/// [`refresh`] (or at creation), so `PropertiesChanged` and `Get` agree.
pub struct Service<R: Recorder> {
    recorder: Arc<R>,
    reported: Mutex<RecorderStatus>,
    /// Desktop notifications (#19); off until the daemon turns them on
    /// (at start, then per `[notifications] enabled`).
    notifications: AtomicBool,
    /// The popup process owns [`POPUP_BUS_NAME`]: it reports saves, so
    /// save notifications are skipped (ADR 0013).
    popup_present: Arc<AtomicBool>,
    /// Save results being signalled right now; `Source` stays put meanwhile.
    reporting: AtomicUsize,
    /// Saves from the request until the result is out, notification included.
    saves: Arc<PendingSaves>,
}

impl<R: Recorder> Service<R> {
    /// Wraps `recorder`, taking its first snapshot.
    pub fn new(recorder: Arc<R>) -> Self {
        let reported = Mutex::new(recorder.status());
        Self {
            recorder,
            reported,
            notifications: AtomicBool::new(false),
            popup_present: Arc::new(AtomicBool::new(false)),
            reporting: AtomicUsize::new(0),
            saves: Arc::default(),
        }
    }

    fn reported(&self) -> RecorderStatus {
        self.reported.lock().expect("snapshot lock").clone()
    }

    /// Saves, refreshes the properties and emits `ClipSaved` or
    /// `SaveFailed`. Shared by the `Save` method and the hotkey.
    async fn save_and_signal(&self, emitter: &SignalEmitter<'_>) -> Result<String, ServiceError> {
        let _pending = self.saves.add();
        let source = self.recorder.status().source;
        let result = self.recorder.save().await;
        self.report_save(result, source, emitter).await
    }

    /// What every save does with its result, whoever asked for it. `source`
    /// is what was recorded when the save was asked for: `Source` says so
    /// when the result is signalled, even if the screen has changed since
    /// (ADR 0029).
    async fn report_save(
        &self,
        result: Result<PathBuf, SaveError>,
        source: Option<Source>,
        emitter: &SignalEmitter<'_>,
    ) -> Result<String, ServiceError> {
        // The save may have changed the buffer or the state.
        let mut now = self.recorder.status();
        now.source = source;
        self.reporting.fetch_add(1, Ordering::SeqCst);
        let reported = match self.report(now, emitter).await {
            Ok(()) => self.signal_save(result, emitter).await,
            Err(e) => Err(e.into()),
        };
        self.reporting.fetch_sub(1, Ordering::SeqCst);
        self.update(emitter).await?;
        reported
    }

    /// Emits `ClipSaved` or `SaveFailed` and notifies.
    async fn signal_save(
        &self,
        result: Result<PathBuf, SaveError>,
        emitter: &SignalEmitter<'_>,
    ) -> Result<String, ServiceError> {
        match result {
            Ok(path) => {
                let path = path.to_string_lossy().into_owned();
                self.notify(emitter, Notice::Saved(path.clone()));
                Self::clip_saved(emitter, &path).await?;
                Ok(path)
            }
            Err(e) => {
                self.notify(emitter, Notice::SaveFailed(e.to_string()));
                Self::save_failed(emitter, &e.to_string()).await?;
                Err(e.into())
            }
        }
    }

    /// Sends `notice` if notifications are on, on a thread of its own: a
    /// slow or missing notification server never delays a save or a
    /// property update. Failures are logged.
    fn notify(&self, emitter: &SignalEmitter<'_>, notice: Notice) {
        if !self.notifications.load(Ordering::Relaxed) {
            return;
        }
        let save_result = matches!(notice, Notice::Saved(_) | Notice::SaveFailed(_));
        if save_result && self.popup_present.load(Ordering::Relaxed) {
            return;
        }
        let conn = emitter.connection().clone();
        let (answered, answer) = mpsc::channel();
        std::thread::spawn(move || {
            if let Err(e) = zbus::block_on(notify::send(&conn, &notice)) {
                log_line!("furikaerukoto-daemon: cannot show a notification: {e}");
            }
            let _ = answered.send(());
        });
        if save_result {
            let pending = self.saves.add();
            std::thread::spawn(move || {
                let _ = answer.recv_timeout(NOTIFY_LIMIT);
                drop(pending);
            });
        }
    }

    /// Takes a new snapshot and emits `PropertiesChanged` for what changed.
    async fn update(&self, emitter: &SignalEmitter<'_>) -> zbus::Result<()> {
        let mut newer = self.recorder.status();
        if self.reporting.load(Ordering::SeqCst) > 0 {
            // A save result is about to go out with the source it belongs to.
            newer.source = self.reported().source;
        }
        self.report(newer, emitter).await
    }

    /// Makes `newer` the reported snapshot and emits `PropertiesChanged` for
    /// what differs.
    async fn report(&self, newer: RecorderStatus, emitter: &SignalEmitter<'_>) -> zbus::Result<()> {
        let (changes, stopped) = {
            let mut reported = self.reported.lock().expect("snapshot lock");
            let changes = reported.changes(&newer);
            let stopped = changes.state && newer.status.state() == State::Error;
            let reason = newer.status.last_error().to_owned();
            *reported = newer;
            (changes, stopped.then_some(reason))
        };
        if let Some(reason) = stopped {
            self.notify(emitter, Notice::CaptureStopped(reason));
        }
        if changes.state {
            self.state_changed(emitter).await?;
        }
        if changes.last_error {
            self.last_error_changed(emitter).await?;
        }
        if changes.buffered_seconds {
            self.buffered_seconds_changed(emitter).await?;
        }
        if changes.buffered_bytes {
            self.buffered_bytes_changed(emitter).await?;
        }
        if changes.wake_phrase {
            self.wake_phrase_changed(emitter).await?;
        }
        if changes.wake_phrase_model {
            self.wake_phrase_model_changed(emitter).await?;
        }
        if changes.source {
            self.source_changed(emitter).await?;
        }
        Ok(())
    }
}

#[interface(name = "fyi.yoroi.Furikaerukoto1")]
impl<R: Recorder> Service<R> {
    /// Saves the buffer as a clip and returns its path.
    async fn save(
        &self,
        #[zbus(signal_emitter)] emitter: SignalEmitter<'_>,
    ) -> Result<String, ServiceError> {
        self.save_and_signal(&emitter).await
    }

    /// Saves only the last `seconds` of the buffer (ADR 0022); otherwise
    /// like `Save`.
    async fn save_last(
        &self,
        seconds: u32,
        #[zbus(signal_emitter)] emitter: SignalEmitter<'_>,
    ) -> Result<String, ServiceError> {
        let _pending = self.saves.add();
        let source = self.recorder.status().source;
        let result = if seconds == 0 {
            Err(SaveError::Failed("cannot save the last 0 seconds".into()))
        } else {
            let span = Duration::from_secs(seconds.into());
            self.recorder.save_last(span).await
        };
        self.report_save(result, source, &emitter).await
    }

    /// The running capture for the "now" tab (ADR 0022); empty unless
    /// recording. Answered on request only, never signalled.
    fn live_buffer(&self) -> HashMap<String, OwnedVariant> {
        self.recorder.live_buffer().map_or_default(live_dict)
    }

    /// Starts recording from `idle` or `error` (ADR 0014); a no-op while
    /// starting or recording. Returns once the start is under way.
    async fn start(
        &self,
        #[zbus(signal_emitter)] emitter: SignalEmitter<'_>,
    ) -> zbus::fdo::Result<()> {
        self.recorder.start();
        self.update(&emitter).await?;
        Ok(())
    }

    /// Stops recording: ends the screen cast and drops the buffer. A no-op
    /// while idle.
    async fn stop(
        &self,
        #[zbus(signal_emitter)] emitter: SignalEmitter<'_>,
    ) -> zbus::fdo::Result<()> {
        self.recorder.stop();
        self.update(&emitter).await?;
        Ok(())
    }

    /// Lets the user pick another screen to record (ADR 0029). Returns at
    /// once; the state stays as it is until a screen is picked. A no-op while
    /// a picker is open or a start is under way.
    #[allow(clippy::needless_pass_by_value)] // as zbus passes it
    fn change_source(&self, #[zbus(signal_emitter)] emitter: SignalEmitter<'_>) {
        let recorder = Arc::clone(&self.recorder);
        let emitter = emitter.to_owned();
        // The picker may stay open for minutes.
        std::thread::spawn(move || {
            let result = recorder.change_source();
            let sent = zbus::block_on(async {
                if let Err(reason) = result {
                    Self::source_change_failed(&emitter, &reason).await?;
                }
                refresh::<R>(emitter.connection()).await
            });
            if let Err(e) = sent {
                log_line!("furikaerukoto-daemon: cannot report the screen change: {e}");
            }
        });
    }

    /// What is recorded (ADR 0029): `type`, `position`, `size` and
    /// `mapping_id`, as far as the portal reports them; empty unless
    /// recording.
    #[zbus(property)]
    fn source(&self) -> HashMap<String, OwnedVariant> {
        self.reported().source.map_or_default(source_dict)
    }

    /// `idle`, `starting`, `recording` or `error`.
    #[zbus(property)]
    fn state(&self) -> String {
        self.reported().status.state().as_str().to_owned()
    }

    /// Span of the buffer, in seconds.
    #[zbus(property)]
    fn buffered_seconds(&self) -> f64 {
        self.reported().buffered.as_secs_f64()
    }

    /// Bytes held by the buffer.
    #[zbus(property)]
    fn buffered_bytes(&self) -> u64 {
        self.reported().buffered_bytes
    }

    /// Why the state is `error`; empty otherwise.
    #[zbus(property)]
    fn last_error(&self) -> String {
        self.reported().status.last_error().to_owned()
    }

    /// Whether the daemon listens for the wake phrase, and why not
    /// (ADR 0024): `off`, `listening`, `no_model`, `no_microphone`,
    /// `bluetooth` or `failed`.
    #[zbus(property)]
    fn wake_phrase(&self) -> String {
        self.reported().wake_phrase.to_string()
    }

    /// The model the daemon listens with (ADR 0025), for example
    /// `hey_clip_that-0.0.1`; empty unless it is listening.
    #[zbus(property)]
    fn wake_phrase_model(&self) -> String {
        self.reported().wake_phrase_model
    }

    /// A clip was saved to `path`.
    #[zbus(signal)]
    async fn clip_saved(emitter: &SignalEmitter<'_>, path: &str) -> zbus::Result<()>;

    /// A save failed.
    #[zbus(signal)]
    async fn save_failed(emitter: &SignalEmitter<'_>, reason: &str) -> zbus::Result<()>;

    /// The screen picker could not be shown. Not sent when the user cancels.
    #[zbus(signal)]
    async fn source_change_failed(emitter: &SignalEmitter<'_>, reason: &str) -> zbus::Result<()>;
}

/// The value of `Source` (`docs/dbus.md`).
fn source_dict(source: Source) -> HashMap<String, OwnedVariant> {
    let mut entries: Vec<(&str, Variant<'_>)> = vec![("type", "monitor".into())];
    if let Some(position) = source.position {
        entries.push(("position", position.into()));
    }
    if let Some(size) = source.size {
        entries.push(("size", size.into()));
    }
    if let Some(id) = source.mapping_id {
        entries.push(("mapping_id", id.into()));
    }
    owned(entries)
}

/// `entries` as an `a{sv}`.
fn owned(entries: Vec<(&str, Variant<'_>)>) -> HashMap<String, OwnedVariant> {
    entries
        .into_iter()
        // Fails only for file descriptors; there are none.
        .filter_map(|(key, value)| Some((key.to_owned(), OwnedVariant::try_from(value).ok()?)))
        .collect()
}

/// The reply of `LiveBuffer` (`docs/dbus.md`).
fn live_dict(live: LiveBuffer) -> HashMap<String, OwnedVariant> {
    let seconds = u32::try_from(live.window.as_secs()).unwrap_or(u32::MAX);
    let codec = match live.codec {
        Codec::Hevc => "hevc",
        Codec::H264 => "h264",
    };
    let levels: HashMap<&str, Vec<u8>> = live.levels.tracks.into_iter().collect();
    let mut entries: Vec<(&str, Variant<'_>)> = vec![
        ("window_seconds", seconds.into()),
        ("codec", codec.into()),
        ("framerate", live.framerate.into()),
        (
            "directory",
            live.clip_dir.to_string_lossy().into_owned().into(),
        ),
        ("level_start", live.levels.first.into()),
        ("level_milliseconds", LEVEL_MILLISECONDS.into()),
        ("levels", levels.into()),
    ];
    if let Some((width, height)) = live.size {
        entries.push(("width", width.into()));
        entries.push(("height", height.into()));
    }
    owned(entries)
}

/// [`BUCKET`] in milliseconds.
#[allow(clippy::cast_possible_truncation)] // 100
const LEVEL_MILLISECONDS: u32 = (BUCKET / 1_000_000) as u32;

/// Why the service could not start.
#[derive(Debug)]
pub enum StartError {
    /// Another process owns [`BUS_NAME`].
    AlreadyRunning,
    /// Any other bus error, such as no session bus.
    Bus(zbus::Error),
}

impl fmt::Display for StartError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::AlreadyRunning => {
                write!(
                    f,
                    "another instance already owns {BUS_NAME} on the session bus"
                )
            }
            Self::Bus(e) => write!(f, "cannot serve {BUS_NAME}: {e}"),
        }
    }
}

impl std::error::Error for StartError {}

/// Builds the connection from `builder`, serves the interface for
/// `recorder` and takes [`BUS_NAME`] (never queued, never replacing).
///
/// # Errors
///
/// [`StartError::AlreadyRunning`] if the name is owned by someone else,
/// [`StartError::Bus`] for any other failure.
pub async fn serve<R: Recorder>(
    builder: Builder<'_>,
    recorder: Arc<R>,
) -> Result<Connection, StartError> {
    // zbus defaults to ALLOW_REPLACEMENT | REPLACE_EXISTING: a second
    // instance would silently take the name from the first.
    builder
        .name(BUS_NAME)
        .allow_name_replacements(false)
        .replace_existing_names(false)
        .serve_at(OBJECT_PATH, Service::new(recorder))
        .build()
        .await
        .map_err(|e| match e {
            zbus::Error::NameTaken => StartError::AlreadyRunning,
            e => StartError::Bus(e),
        })
}

/// Takes a new recorder snapshot and emits `PropertiesChanged` for the
/// values that changed since the last one.
///
/// # Errors
///
/// If the service is not served on `conn` or a signal cannot be sent.
pub async fn refresh<R: Recorder>(conn: &Connection) -> zbus::Result<()> {
    let iface = conn
        .object_server()
        .interface::<_, Service<R>>(OBJECT_PATH)
        .await?;
    iface.get().await.update(iface.signal_emitter()).await
}

/// Saves a clip from inside the daemon (the global shortcut, #11), with
/// the same signals as a `Save` call, so clients see hotkey saves too.
///
/// # Errors
/// The reason, as `SaveFailed` carries it, or a bus error.
pub async fn save_and_signal<R: Recorder>(conn: &Connection) -> Result<String, String> {
    let iface = conn
        .object_server()
        .interface::<_, Service<R>>(OBJECT_PATH)
        .await
        .map_err(|e| e.to_string())?;
    let service = iface.get().await;
    service
        .save_and_signal(iface.signal_emitter())
        .await
        .map_err(|e| match e {
            ServiceError::NotRecording(m) | ServiceError::SaveFailed(m) => m,
            ServiceError::ZBus(e) => e.to_string(),
        })
}

/// Turns desktop notifications on or off (`[notifications] enabled`, #19).
///
/// # Errors
/// If the service is not served on `conn`.
pub async fn set_notifications<R: Recorder>(conn: &Connection, enabled: bool) -> zbus::Result<()> {
    let iface = conn
        .object_server()
        .interface::<_, Service<R>>(OBJECT_PATH)
        .await?;
    iface
        .get()
        .await
        .notifications
        .store(enabled, Ordering::Relaxed);
    Ok(())
}

/// The flag that says whether the popup process owns [`POPUP_BUS_NAME`]
/// (ADR 0013); while it is set, save notifications are skipped. Kept
/// current by [`follow_name`] in the daemon.
///
/// # Errors
/// If the service is not served on `conn`.
pub async fn popup_present<R: Recorder>(conn: &Connection) -> zbus::Result<Arc<AtomicBool>> {
    let iface = conn
        .object_server()
        .interface::<_, Service<R>>(OBJECT_PATH)
        .await?;
    Ok(Arc::clone(&iface.get().await.popup_present))
}

/// Follows whether `name` has an owner: calls `on_change` with the current
/// answer once, then on every change, driven by `NameOwnerChanged` (no
/// polling). Returns when `on_change` returns `false` or the connection
/// closes.
///
/// # Errors
/// If the match rule cannot be added or the first `NameHasOwner` fails.
pub async fn follow_name(
    conn: &Connection,
    name: &str,
    mut on_change: impl FnMut(bool) -> bool,
) -> zbus::Result<()> {
    let dbus = zbus::fdo::DBusProxy::new(conn).await?;
    // Subscribed before the first read, so no change in between is missed.
    let mut changes = dbus
        .receive_name_owner_changed_with_args(&[(0, name)])
        .await?;
    let well_known = zbus::names::BusName::try_from(name)?;
    let mut owned = dbus.name_has_owner(well_known).await?;
    if !on_change(owned) {
        return Ok(());
    }
    while let Some(signal) =
        std::future::poll_fn(|cx| std::pin::Pin::new(&mut changes).poll_next(cx)).await
    {
        let now = signal.args()?.new_owner().is_some();
        if now != owned {
            owned = now;
            if !on_change(owned) {
                return Ok(());
            }
        }
    }
    Ok(())
}

/// Owned by the app (the tray process, ADR 0014) while it runs.
pub const APP_BUS_NAME: &str = "fyi.yoroi.Furikaerukoto.App";

/// Recording follows the app (ADR 0014): once [`APP_BUS_NAME`] has had an
/// owner, losing it (Quit or a crash) means the daemon should stop and
/// exit. A daemon that never saw the app (CLI only, `systemctl`) keeps
/// running.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct AppWatch {
    seen: bool,
}

impl AppWatch {
    /// Feeds whether the app's name has an owner now; `true` means the app
    /// is gone and the daemon should exit.
    pub fn app_gone(&mut self, owned: bool) -> bool {
        let gone = self.seen && !owned;
        self.seen |= owned;
        gone
    }
}

/// Recording follows the app (ADRs 0014, 0032): each time it quits, stops
/// `recorder` at once, waits until the results of the saves it has begun are
/// out, at most `limit`, and calls `exit`, unless the app is back by then.
/// Blocks until the connection closes.
///
/// # Errors
/// If the service is not served on `conn` or the app's name cannot be
/// followed.
pub fn follow_app(
    conn: &Connection,
    recorder: &Arc<CaptureRecorder>,
    limit: Duration,
    exit: impl Fn() + Send + Sync + 'static,
) -> zbus::Result<()> {
    let saves = zbus::block_on(async {
        let server = conn.object_server();
        let iface = server
            .interface::<_, Service<CaptureRecorder>>(OBJECT_PATH)
            .await?;
        zbus::Result::Ok(Arc::clone(&iface.get().await.saves))
    })?;
    let exit = Arc::new(exit);
    let changes = Arc::new(AtomicUsize::new(0));
    let mut watch = AppWatch::default();
    zbus::block_on(follow_name(conn, APP_BUS_NAME, |owned| {
        let change = changes.fetch_add(1, Ordering::SeqCst) + 1;
        if watch.app_gone(owned) {
            let (conn, recorder) = (conn.clone(), Arc::clone(recorder));
            let (saves, exit) = (Arc::clone(&saves), Arc::clone(&exit));
            let changes = Arc::clone(&changes);
            // Otherwise the app is back, or its next quit sees to it.
            let still_gone = move || changes.load(Ordering::SeqCst) == change;
            // Not here: that would hold up the connection, and a second
            // quit during the wait has to stop at once too.
            std::thread::spawn(move || {
                if !still_gone() {
                    return;
                }
                log_line!("furikaerukoto-daemon: the app quit; stopping");
                recorder.stop_and_wait();
                // Gives calls from before the quit time to begin.
                round_trip(&conn);
                if !saves.wait(limit) {
                    log_line!("furikaerukoto-daemon: a save did not finish in time");
                }
                // A reply goes out just after its save stops counting.
                round_trip(&conn);
                if still_gone() {
                    exit();
                }
            });
        }
        true
    }))
}

/// Asks the bus something and waits for the answer, so the connection gets to
/// what it had to handle or send before.
fn round_trip(conn: &Connection) {
    let _ = zbus::block_on(conn.call_method(
        Some("org.freedesktop.DBus"),
        "/org/freedesktop/DBus",
        Some("org.freedesktop.DBus"),
        "GetId",
        &(),
    ));
}

// For the tests in `recorder`, which need its private parts and a bus.
#[cfg(test)]
#[allow(clippy::pedantic)] // like the integration tests it belongs to
#[path = "../tests/support/mod.rs"]
mod support;

#[cfg(test)]
mod tests {
    use super::AppWatch;

    #[test]
    fn never_seen_is_never_gone() {
        let mut w = AppWatch::default();
        assert!(!w.app_gone(false));
        assert!(!w.app_gone(false));
    }

    #[test]
    fn gone_after_the_owner_leaves() {
        let mut w = AppWatch::default();
        assert!(!w.app_gone(true));
        assert!(w.app_gone(false));
    }

    #[test]
    fn present_at_start_then_gone() {
        let mut w = AppWatch::default();
        assert!(!w.app_gone(false), "not there yet");
        assert!(!w.app_gone(true));
        assert!(!w.app_gone(true));
        assert!(w.app_gone(false));
    }
}
