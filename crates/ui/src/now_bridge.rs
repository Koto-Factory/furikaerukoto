//! `LiveBuffer` in the QML module: the "now" tab (ADR 0022). It follows the
//! daemon like [`crate::bridge`], and while the page is on screen and
//! something is recorded, a thread asks for the levels twice a second.
//! Otherwise that thread sleeps. `--demo` shows a sample buffer instead.

// cxx-qt generates `unsafe` FFI glue; see `bridge.rs`. No hand-written
// unsafe code here.
#![allow(unsafe_code)]
// The generated constructor boxes the (small) Rust struct.
#![allow(clippy::unnecessary_box_returns)]

use std::pin::Pin;
use std::sync::mpsc::{self, Receiver, RecvTimeoutError, Sender};
use std::time::Duration;

use cxx_qt::{CxxQtThread, CxxQtType, Threading};
use cxx_qt_lib::{QList, QMap, QMapPair_QString_QVariant, QString, QVariant};

use crate::app_bus;
use crate::demo::{Mode, sample_live, sample_screens, sample_status};
use crate::live;
use crate::model::{Daemon, Event, UiState};
use crate::now::{Input, Live, NowView, SHORT_SECONDS, bars, keep_from, now_view};
use crate::recorded::Recorded;
use crate::screens_bridge::screens;
use crate::watch;

/// How often the levels are read while the page is on screen.
const POLL: Duration = Duration::from_millis(500);

#[cxx_qt::bridge]
pub mod qobject {
    unsafe extern "C++" {
        include!("cxx-qt-lib/qvariant.h");
        type QVariant = cxx_qt_lib::QVariant;
        include!("cxx-qt-lib/qlist.h");
        type QList_f64 = cxx_qt_lib::QList<f64>;
    }

    #[auto_cxx_name]
    extern "RustQt" {
        #[qobject]
        #[qml_element]
        #[qproperty(QVariant, view, READ, NOTIFY)]
        #[qproperty(QList_f64, game_bars, READ, NOTIFY)]
        #[qproperty(QList_f64, mic_bars, READ, NOTIFY)]
        #[qproperty(i32, keep_from, READ, NOTIFY)]
        type LiveBuffer = super::LiveBufferRust;

        /// Whether the page is on screen.
        #[qinvokable]
        fn set_active(self: Pin<&mut LiveBuffer>, active: bool);

        /// How many waveform bars fit.
        #[qinvokable]
        fn set_bar_count(self: Pin<&mut LiveBuffer>, count: i32);

        /// Saves the last 30 seconds.
        #[qinvokable]
        fn save_short(self: Pin<&mut LiveBuffer>);

        /// Saves the whole buffer.
        #[qinvokable]
        fn save_all(self: Pin<&mut LiveBuffer>);

        /// Starts recording again after a pause or an error.
        #[qinvokable]
        fn start_recording(self: Pin<&mut LiveBuffer>);

        /// Opens the desktop's picker for another screen to record.
        #[qinvokable]
        fn change_screen(self: Pin<&mut LiveBuffer>);
    }

    impl cxx_qt::Threading for LiveBuffer {}
    impl cxx_qt::Initialize for LiveBuffer {}
}

/// Backing data of [`qobject::LiveBuffer`].
#[derive(Default)]
pub struct LiveBufferRust {
    view: QVariant,
    game_bars: QList<f64>,
    mic_bars: QList<f64>,
    keep_from: i32,
    ui: UiState,
    live: Option<Live>,
    recorded: Recorded,
    start_error: String,
    active: bool,
    bar_count: usize,
    home: Option<String>,
    /// Tells the polling thread whether to ask; gone with the object, which
    /// ends the thread.
    polling: Option<Sender<bool>>,
}

/// Sets a read-only property and emits its `…Changed` signal if the value
/// changed (as in [`crate::bridge`]).
macro_rules! set {
    ($obj:ident, $field:ident, $changed:ident, $value:expr) => {{
        let value = $value;
        if $obj.rust().$field != value {
            $obj.as_mut().rust_mut().$field = value;
            $obj.as_mut().$changed();
        }
    }};
}

impl cxx_qt::Initialize for qobject::LiveBuffer {
    fn initialize(mut self: Pin<&mut Self>) {
        self.as_mut().rust_mut().home = std::env::var("HOME").ok();
        if Mode::current().demo {
            self.as_mut().rust_mut().live = Some(sample_live("~/Videos/Clips"));
            self.apply(Event::Snapshot(sample_status()));
            return;
        }
        self.as_mut().render();

        let (sender, receiver) = mpsc::channel();
        self.as_mut().rust_mut().polling = Some(sender);
        let thread = self.qt_thread();
        std::thread::spawn(move || poll(&receiver, &thread));

        let thread = self.qt_thread();
        std::thread::spawn(move || {
            let reason = zbus::block_on(async {
                let conn = match zbus::Connection::session().await {
                    Ok(conn) => conn,
                    Err(e) => return format!("cannot connect to the session bus: {e}"),
                };
                let queue = |event: Event| thread.queue(move |obj| obj.apply(event)).is_ok();
                match watch::watch(&conn, queue).await {
                    Ok(()) => "the session bus connection closed".to_owned(),
                    Err(e) => format!("cannot watch the daemon: {e}"),
                }
            });
            // Fails only if the window is gone.
            let _ = thread.queue(move |obj| obj.apply(Event::Unreachable(reason)));
        });
    }
}

/// Reads the live buffer every [`POLL`] while the last message was `true`;
/// waits for the next message otherwise. Ends with the object.
fn poll(messages: &Receiver<bool>, thread: &CxxQtThread<qobject::LiveBuffer>) {
    let mut conn = None;
    let mut last_error = String::new();
    let mut on = false;
    loop {
        let message = if on {
            messages.recv_timeout(POLL)
        } else {
            messages.recv().map_err(|_| RecvTimeoutError::Disconnected)
        };
        match message {
            Ok(wanted) => on = wanted,
            Err(RecvTimeoutError::Timeout) => {}
            Err(RecvTimeoutError::Disconnected) => return,
        }
        if !on {
            continue;
        }
        let reply = zbus::block_on(async {
            let conn = match &mut conn {
                Some(conn) => conn,
                none => none.insert(live::connect().await?),
            };
            live::live_buffer(conn).await
        });
        match reply {
            Ok(live) => {
                last_error.clear();
                if thread.queue(move |obj| obj.received(live)).is_err() {
                    return;
                }
            }
            // The page's state comes from `watch`; this is for the log.
            Err(e) if e != last_error => {
                eprintln!("furikaerukoto-ui: cannot read the live buffer: {e}");
                last_error = e;
            }
            Err(_) => {}
        }
    }
}

impl qobject::LiveBuffer {
    fn is_recording(&self) -> bool {
        matches!(&self.rust().ui.daemon, Daemon::Running(s) if s.state == "recording")
    }

    fn set_active(mut self: Pin<&mut Self>, active: bool) {
        if self.rust().active != active {
            self.as_mut().rust_mut().active = active;
            self.update_polling();
        }
    }

    fn update_polling(&self) {
        if let Some(polling) = &self.rust().polling {
            let _ = polling.send(self.rust().active && self.is_recording());
        }
    }

    fn set_bar_count(mut self: Pin<&mut Self>, count: i32) {
        let count = usize::try_from(count).unwrap_or(0);
        if self.rust().bar_count != count {
            self.as_mut().rust_mut().bar_count = count;
            self.render_bars();
        }
    }

    fn save_short(self: Pin<&mut Self>) {
        self.save(|| zbus::block_on(live::save_last_on_session_bus(SHORT_SECONDS)));
    }

    fn save_all(self: Pin<&mut Self>) {
        self.save(|| zbus::block_on(watch::save_on_session_bus()));
    }

    fn save(
        mut self: Pin<&mut Self>,
        call: impl FnOnce() -> Result<String, String> + Send + 'static,
    ) {
        if self.rust().ui.saving || Mode::current().demo {
            return;
        }
        self.as_mut().apply(Event::SaveStarted);
        let thread = self.qt_thread();
        std::thread::spawn(move || {
            let result = call();
            let _ = thread.queue(move |obj| obj.apply(Event::SaveReturned(result)));
        });
    }

    fn start_recording(mut self: Pin<&mut Self>) {
        self.as_mut().rust_mut().start_error.clear();
        self.as_mut().render();
        let thread = self.qt_thread();
        std::thread::spawn(move || {
            let started = zbus::block_on(async {
                let conn = zbus::Connection::session().await?;
                app_bus::start_recording(&conn).await
            });
            if let Err(e) = started {
                let _ = thread.queue(move |mut obj| {
                    obj.as_mut().rust_mut().start_error = e.to_string();
                    obj.render();
                });
            }
        });
    }

    fn change_screen(mut self: Pin<&mut Self>) {
        if Mode::current().demo {
            return;
        }
        self.as_mut().rust_mut().start_error.clear();
        self.as_mut().apply(Event::SourceChangeAsked);
        let thread = self.qt_thread();
        std::thread::spawn(move || {
            if let Err(e) = zbus::block_on(live::change_source_on_session_bus()) {
                let _ = thread.queue(move |obj| obj.apply(Event::SourceChangeFailed(e)));
            }
        });
    }

    fn apply(mut self: Pin<&mut Self>, event: Event) {
        let was_recording = self.is_recording();
        if let Some(source) = event.source() {
            let screens = if Mode::current().demo {
                sample_screens
            } else {
                screens
            };
            let recorded = &mut self.as_mut().rust_mut().recorded;
            recorded.follow(source, screens);
        }
        self.as_mut().rust_mut().ui.apply(event);
        let recording = self.is_recording();
        if recording != was_recording {
            if recording {
                self.as_mut().rust_mut().start_error.clear();
            } else {
                // The next recording may have another setup.
                self.as_mut().rust_mut().live = None;
            }
            self.update_polling();
        }
        self.render();
    }

    /// A `LiveBuffer` reply; late ones, after recording ended, are dropped.
    fn received(mut self: Pin<&mut Self>, live: Option<Live>) {
        if self.is_recording() {
            self.as_mut().rust_mut().live = live;
            self.render();
        }
    }

    fn render(mut self: Pin<&mut Self>) {
        let rust = self.rust();
        let view = view_variant(&now_view(Input {
            ui: &rust.ui,
            live: rust.live.as_ref(),
            start_error: &rust.start_error,
            screen: &rust.recorded.name_and_model(),
            home: rust.home.as_deref(),
        }));
        set!(self, view, view_changed, view);
        self.render_bars();
    }

    fn render_bars(mut self: Pin<&mut Self>) {
        let rust = self.rust();
        let count = rust.bar_count;
        let row = |levels: fn(&Live) -> Option<&Vec<u8>>| {
            let mut list = QList::<f64>::default();
            if let Some(live) = &rust.live
                && let Some(levels) = levels(live)
            {
                for bar in bars(live, levels, count) {
                    list.append(bar);
                }
            }
            list
        };
        let game = row(|l| l.system.as_ref());
        let mic = row(|l| l.microphone.as_ref());
        let window = rust.live.as_ref().map_or(0, |l| l.window_seconds);
        let keep = i32::try_from(keep_from(count, window)).unwrap_or(0);
        set!(self, game_bars, game_bars_changed, game);
        set!(self, mic_bars, mic_bars_changed, mic);
        set!(self, keep_from, keep_from_changed, keep);
    }
}

/// Not `QHash`: QML in Qt 6.8 (Debian 13) cannot read a `QVariantHash`.
type Map = QMap<QMapPair_QString_QVariant>;

/// A string for [`map`].
pub(crate) fn text(s: &str) -> QVariant {
    QVariant::from(&QString::from(s))
}

/// An object for QML.
pub(crate) fn map(entries: &[(&str, QVariant)]) -> QVariant {
    let mut m = Map::default();
    for (key, value) in entries {
        m.insert(QString::from(*key), value.clone());
    }
    QVariant::from(&m)
}

/// The view as a map QML reads directly.
fn view_variant(v: &NowView) -> QVariant {
    let mut ticks = QList::<QVariant>::default();
    for tick in &v.ticks {
        ticks.append(map(&[
            ("at", QVariant::from(&tick.at)),
            ("label", text(&tick.label)),
        ]));
    }
    map(&[
        ("caption", text(&v.caption)),
        ("hero", text(&v.hero)),
        ("detail", text(&v.detail)),
        ("failed", QVariant::from(&v.failed)),
        ("changeLabel", text(&v.change_label)),
        ("changeHint", text(&v.change_hint)),
        ("startLabel", text(&v.start_label)),
        ("timeline", QVariant::from(&v.timeline)),
        ("heading", text(&v.heading)),
        ("ticks", QVariant::from(&ticks)),
        ("legend", text(&v.legend)),
        ("silence", text(&v.silence)),
        ("showSave", QVariant::from(&v.show_save)),
        ("shortLabel", text(&v.short_label)),
        ("shortSpoken", text(&v.short_spoken)),
        ("canSaveShort", QVariant::from(&v.can_save_short)),
        ("allLabel", text(&v.all_label)),
        ("allSpoken", text(&v.all_spoken)),
        ("canSaveAll", QVariant::from(&v.can_save_all)),
        ("notice", text(&v.notice)),
        ("noticeFailed", QVariant::from(&v.notice_failed)),
        ("footer", text(&v.footer)),
    ])
}
