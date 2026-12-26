//! The D-Bus interface, served with a fake recorder on a private bus (or a
//! peer-to-peer connection if `dbus-daemon` is missing).

mod support;

use std::collections::HashMap;
use std::path::PathBuf;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Mutex, mpsc};
use std::time::Duration;

use furikaerukoto_core::config::Codec;
use furikaerukoto_core::levels::Levels;
use furikaerukoto_core::recorder::{LiveBuffer, Recorder, RecorderStatus, SaveError};
use furikaerukoto_core::source::Source;
use furikaerukoto_core::status::Event;
use furikaerukoto_core::wake_phrase::Listening;
use furikaerukoto_daemon::{
    BUS_NAME, IdleRecorder, OBJECT_PATH, Service, popup_present, refresh, save_and_signal, serve,
    set_notifications,
};
use support::{FakeNotifications, PrivateBus, next, run};
use zbus::connection::Builder;
use zbus::proxy::CacheProperties;
use zbus::{Connection, OwnedVariant, fdo};

#[zbus::proxy(
    interface = "fyi.yoroi.Furikaerukoto1",
    default_service = "fyi.yoroi.Furikaerukoto",
    default_path = "/fyi/yoroi/Furikaerukoto"
)]
trait Furikaerukoto {
    fn save(&self) -> zbus::Result<String>;
    fn save_last(&self, seconds: u32) -> zbus::Result<String>;
    fn live_buffer(&self) -> zbus::Result<HashMap<String, OwnedVariant>>;
    fn start(&self) -> zbus::Result<()>;
    fn stop(&self) -> zbus::Result<()>;
    fn change_source(&self) -> zbus::Result<()>;
    #[zbus(property)]
    fn source(&self) -> zbus::Result<HashMap<String, OwnedVariant>>;
    #[zbus(property)]
    fn state(&self) -> zbus::Result<String>;
    #[zbus(property)]
    fn buffered_seconds(&self) -> zbus::Result<f64>;
    #[zbus(property)]
    fn buffered_bytes(&self) -> zbus::Result<u64>;
    #[zbus(property)]
    fn last_error(&self) -> zbus::Result<String>;
    #[zbus(property)]
    fn wake_phrase(&self) -> zbus::Result<String>;
    #[zbus(property)]
    fn wake_phrase_model(&self) -> zbus::Result<String>;
    #[zbus(signal)]
    fn clip_saved(&self, path: String) -> zbus::Result<()>;
    #[zbus(signal)]
    fn save_failed(&self, reason: String) -> zbus::Result<()>;
    #[zbus(signal)]
    fn source_change_failed(&self, reason: String) -> zbus::Result<()>;
}

/// A recorder whose snapshot and save result the test sets. `start` and
/// `stop` are counted and change the state as the real one does at once.
#[derive(Default)]
struct FakeRecorder {
    status: Mutex<RecorderStatus>,
    save_result: Mutex<Option<Result<PathBuf, SaveError>>>,
    /// The spans `save_last` was called with.
    spans: Mutex<Vec<Duration>>,
    live: Mutex<Option<LiveBuffer>>,
    starts: AtomicUsize,
    stops: AtomicUsize,
    /// What `change_source` waits for: the picker's result.
    pick: Mutex<Option<mpsc::Receiver<Result<(), String>>>>,
    /// While a save runs, the screen changes to this one.
    change_during_save: Mutex<Option<Source>>,
}

impl FakeRecorder {
    fn recording(seconds: f64, bytes: u64) -> Self {
        let r = Self::default();
        r.update(|s| {
            s.status.apply(Event::StartRequested).unwrap();
            s.status.apply(Event::CaptureStarted).unwrap();
            s.buffered = Duration::from_secs_f64(seconds);
            s.buffered_bytes = bytes;
        });
        r
    }

    fn update(&self, f: impl FnOnce(&mut RecorderStatus)) {
        f(&mut self.status.lock().unwrap());
    }

    fn will_save(&self, result: Result<PathBuf, SaveError>) {
        *self.save_result.lock().unwrap() = Some(result);
    }
}

impl Recorder for FakeRecorder {
    fn status(&self) -> RecorderStatus {
        self.status.lock().unwrap().clone()
    }

    async fn save(&self) -> Result<PathBuf, SaveError> {
        if let Some(source) = self.change_during_save.lock().unwrap().take() {
            self.update(|s| s.source = Some(source));
        }
        self.save_result
            .lock()
            .unwrap()
            .clone()
            .expect("test did not set a save result")
    }

    async fn save_last(&self, span: Duration) -> Result<PathBuf, SaveError> {
        self.spans.lock().unwrap().push(span);
        self.save().await
    }

    fn live_buffer(&self) -> Option<LiveBuffer> {
        self.live.lock().unwrap().clone()
    }

    fn start(&self) {
        self.starts.fetch_add(1, Ordering::SeqCst);
        let _ = self
            .status
            .lock()
            .unwrap()
            .status
            .apply(Event::StartRequested);
    }

    fn stop(&self) {
        self.stops.fetch_add(1, Ordering::SeqCst);
        self.update(|s| {
            let _ = s.status.apply(Event::Stopped);
            s.buffered = Duration::ZERO;
            s.buffered_bytes = 0;
        });
    }

    fn change_source(&self) -> Result<(), String> {
        let pick = self.pick.lock().unwrap().take();
        pick.map_or(Ok(()), |pick| pick.recv().unwrap())
    }
}

/// The service on one connection, a client on another.
struct Fixture {
    server: Connection,
    client: Connection,
    _bus: Option<PrivateBus>,
}

impl Fixture {
    async fn new<R: Recorder>(recorder: Arc<R>) -> Self {
        if let Some(bus) = PrivateBus::start() {
            let server = serve(Builder::address(bus.address()), recorder)
                .await
                .expect("serve on private bus");
            let client = bus.connect().await;
            Self {
                server,
                client,
                _bus: Some(bus),
            }
        } else {
            eprintln!("dbus-daemon not found: using a peer-to-peer connection");
            let (a, b) = std::os::unix::net::UnixStream::pair().expect("socket pair");
            let server = std::thread::spawn(move || {
                zbus::block_on(async move {
                    Builder::unix_stream(a)
                        .server(zbus::Guid::generate())
                        .p2p()
                        .serve_at(OBJECT_PATH, Service::new(recorder))
                        .build()
                        .await
                        .expect("p2p server")
                })
            });
            let client = Builder::unix_stream(b)
                .p2p()
                .build()
                .await
                .expect("p2p client");
            let server = server.join().expect("server thread");
            Self {
                server,
                client,
                _bus: None,
            }
        }
    }

    async fn proxy(&self) -> FurikaerukotoProxy<'static> {
        FurikaerukotoProxy::builder(&self.client)
            .cache_properties(CacheProperties::No)
            .build()
            .await
            .expect("proxy")
    }

    async fn refresh<R: Recorder>(&self) {
        refresh::<R>(&self.server).await.expect("refresh");
    }
}

fn method_error_name(e: &zbus::Error) -> &str {
    match e {
        zbus::Error::MethodError(name, _, _) => name.as_str(),
        other => panic!("expected a method error, got {other:?}"),
    }
}

#[test]
fn introspection_shows_the_interface() {
    run(|| async {
        let f = Fixture::new(Arc::new(IdleRecorder)).await;
        let xml = fdo::IntrospectableProxy::builder(&f.client)
            .destination(BUS_NAME)
            .path(OBJECT_PATH)
            .build()
            .await
            .unwrap()
            .introspect()
            .await
            .unwrap();
        assert!(xml.contains(r#"<interface name="fyi.yoroi.Furikaerukoto1">"#));
        for member in [
            r#"<method name="Save">"#,
            r#"<method name="SaveLast">"#,
            r#"<method name="LiveBuffer">"#,
            r#"<method name="Start">"#,
            r#"<method name="Stop">"#,
            r#"<method name="ChangeSource">"#,
            r#"<property name="Source" type="a{sv}" access="read""#,
            r#"<signal name="SourceChangeFailed">"#,
            r#"<property name="State" type="s" access="read""#,
            r#"<property name="BufferedSeconds" type="d" access="read""#,
            r#"<property name="BufferedBytes" type="t" access="read""#,
            r#"<property name="LastError" type="s" access="read""#,
            r#"<property name="WakePhrase" type="s" access="read""#,
            r#"<property name="WakePhraseModel" type="s" access="read""#,
            r#"<signal name="ClipSaved">"#,
            r#"<signal name="SaveFailed">"#,
        ] {
            assert!(xml.contains(member), "missing {member} in\n{xml}");
        }
    });
}

#[test]
fn idle_recorder_reports_idle_and_empty_buffer() {
    run(|| async {
        let f = Fixture::new(Arc::new(IdleRecorder)).await;
        let p = f.proxy().await;
        assert_eq!(p.state().await.unwrap(), "idle");
        assert_eq!(p.buffered_seconds().await.unwrap(), 0.0);
        assert_eq!(p.buffered_bytes().await.unwrap(), 0);
        assert_eq!(p.last_error().await.unwrap(), "");
    });
}

#[test]
fn properties_show_the_recorder_snapshot() {
    run(|| async {
        let f = Fixture::new(Arc::new(FakeRecorder::recording(12.5, 4096))).await;
        let p = f.proxy().await;
        assert_eq!(p.state().await.unwrap(), "recording");
        assert_eq!(p.buffered_seconds().await.unwrap(), 12.5);
        assert_eq!(p.buffered_bytes().await.unwrap(), 4096);
        assert_eq!(p.last_error().await.unwrap(), "");
    });
}

/// #110: whether the daemon listens, and why not.
#[test]
fn wake_phrase_is_reported_and_signalled() {
    run(|| async {
        let rec = Arc::new(FakeRecorder::recording(1.0, 1));
        let f = Fixture::new(Arc::clone(&rec)).await;
        let p = f.proxy().await;
        assert_eq!(p.wake_phrase().await.unwrap(), "off");

        let props = fdo::PropertiesProxy::builder(&f.client)
            .destination(BUS_NAME)
            .path(OBJECT_PATH)
            .build()
            .await
            .unwrap();
        let mut changed = props.receive_properties_changed().await.unwrap();
        rec.update(|s| s.wake_phrase = Listening::NoModel);
        f.refresh::<FakeRecorder>().await;
        let signal = next(&mut changed).await.expect("PropertiesChanged");
        let args = signal.args().unwrap();
        let names: Vec<&str> = args.changed_properties().keys().map(|k| &**k).collect();
        assert_eq!(names, ["WakePhrase"]);
        assert_eq!(p.wake_phrase().await.unwrap(), "no_model");

        assert_eq!(p.wake_phrase_model().await.unwrap(), "");
        rec.update(|s| s.wake_phrase_model = "hey_clip_that-0.0.1".into());
        f.refresh::<FakeRecorder>().await;
        let signal = next(&mut changed).await.expect("PropertiesChanged");
        let args = signal.args().unwrap();
        let names: Vec<&str> = args.changed_properties().keys().map(|k| &**k).collect();
        assert_eq!(names, ["WakePhraseModel"]);
        assert_eq!(p.wake_phrase_model().await.unwrap(), "hey_clip_that-0.0.1");
    });
}

#[test]
fn save_returns_the_path_and_emits_clip_saved() {
    run(|| async {
        let rec = Arc::new(FakeRecorder::recording(30.0, 1));
        rec.will_save(Ok(PathBuf::from("/clips/a.mp4")));
        let f = Fixture::new(rec).await;
        let p = f.proxy().await;
        let mut saved = p.receive_clip_saved().await.unwrap();

        assert_eq!(p.save().await.unwrap(), "/clips/a.mp4");
        let signal = next(&mut saved).await.expect("ClipSaved");
        assert_eq!(signal.args().unwrap().path, "/clips/a.mp4");
    });
}

/// ADR 0022: `SaveLast` is `Save` with a length, down to the signals.
#[test]
fn save_last_passes_the_seconds_and_reports_like_save() {
    run(|| async {
        let rec = Arc::new(FakeRecorder::recording(60.0, 1));
        rec.will_save(Ok(PathBuf::from("/clips/short.mp4")));
        let f = Fixture::new(Arc::clone(&rec)).await;
        let p = f.proxy().await;
        let mut saved = p.receive_clip_saved().await.unwrap();
        let mut failed = p.receive_save_failed().await.unwrap();

        assert_eq!(p.save_last(30).await.unwrap(), "/clips/short.mp4");
        assert_eq!(*rec.spans.lock().unwrap(), [Duration::from_secs(30)]);
        let signal = next(&mut saved).await.expect("ClipSaved");
        assert_eq!(signal.args().unwrap().path, "/clips/short.mp4");

        rec.will_save(Err(SaveError::NotRecording));
        let err = p.save_last(30).await.unwrap_err();
        assert_eq!(
            method_error_name(&err),
            "fyi.yoroi.Furikaerukoto1.Error.NotRecording"
        );
        let signal = next(&mut failed).await.expect("SaveFailed");
        assert_eq!(signal.args().unwrap().reason, "recording is not running");
    });
}

#[test]
fn save_last_of_zero_seconds_fails() {
    run(|| async {
        let rec = Arc::new(FakeRecorder::recording(60.0, 1));
        let f = Fixture::new(Arc::clone(&rec)).await;
        let err = f.proxy().await.save_last(0).await.unwrap_err();
        assert_eq!(
            method_error_name(&err),
            "fyi.yoroi.Furikaerukoto1.Error.SaveFailed"
        );
        assert!(rec.spans.lock().unwrap().is_empty());
    });
}

fn entry<T: TryFrom<OwnedVariant>>(live: &HashMap<String, OwnedVariant>, key: &str) -> T {
    let value = live
        .get(key)
        .unwrap_or_else(|| panic!("no {key} in {live:?}"));
    T::try_from(value.try_clone().unwrap())
        .unwrap_or_else(|_| panic!("{key} has the wrong type: {value:?}"))
}

#[test]
fn live_buffer_describes_the_capture_and_is_empty_without_one() {
    run(|| async {
        let rec = Arc::new(FakeRecorder::recording(60.0, 1));
        let f = Fixture::new(Arc::clone(&rec)).await;
        let p = f.proxy().await;
        assert!(p.live_buffer().await.unwrap().is_empty());

        let live = LiveBuffer {
            window: Duration::from_secs(60),
            codec: Codec::Hevc,
            size: Some((2560, 1440)),
            framerate: 60,
            clip_dir: PathBuf::from("/clips"),
            levels: Levels {
                first: 7,
                tracks: vec![("system", vec![0, 128, 255])],
            },
        };
        *rec.live.lock().unwrap() = Some(live.clone());
        let d = p.live_buffer().await.unwrap();
        assert_eq!(entry::<u32>(&d, "window_seconds"), 60);
        assert_eq!(entry::<String>(&d, "codec"), "hevc");
        assert_eq!(entry::<u32>(&d, "width"), 2560);
        assert_eq!(entry::<u32>(&d, "height"), 1440);
        assert_eq!(entry::<u32>(&d, "framerate"), 60);
        assert_eq!(entry::<String>(&d, "directory"), "/clips");
        assert_eq!(entry::<u64>(&d, "level_start"), 7);
        assert_eq!(entry::<u32>(&d, "level_milliseconds"), 100);
        let levels: HashMap<String, Vec<u8>> = entry(&d, "levels");
        assert_eq!(
            levels,
            HashMap::from([("system".to_owned(), vec![0, 128, 255])])
        );

        // The size is left out until the encoder has reported it.
        *rec.live.lock().unwrap() = Some(LiveBuffer { size: None, ..live });
        let d = p.live_buffer().await.unwrap();
        assert!(!d.contains_key("width") && !d.contains_key("height"));
    });
}

#[test]
fn save_while_idle_fails_with_not_recording_and_emits_save_failed() {
    run(|| async {
        let f = Fixture::new(Arc::new(IdleRecorder)).await;
        let p = f.proxy().await;
        let mut failed = p.receive_save_failed().await.unwrap();

        let err = p.save().await.unwrap_err();
        assert_eq!(
            method_error_name(&err),
            "fyi.yoroi.Furikaerukoto1.Error.NotRecording"
        );
        assert!(
            err.to_string().contains("recording is not running"),
            "{err}"
        );
        let signal = next(&mut failed).await.expect("SaveFailed");
        assert_eq!(signal.args().unwrap().reason, "recording is not running");
    });
}

#[test]
fn failed_save_returns_save_failed_with_the_reason() {
    run(|| async {
        let rec = Arc::new(FakeRecorder::recording(30.0, 1));
        rec.will_save(Err(SaveError::Failed("disk full".into())));
        let f = Fixture::new(rec).await;
        let p = f.proxy().await;
        let mut failed = p.receive_save_failed().await.unwrap();

        let err = p.save().await.unwrap_err();
        assert_eq!(
            method_error_name(&err),
            "fyi.yoroi.Furikaerukoto1.Error.SaveFailed"
        );
        assert!(err.to_string().contains("disk full"), "{err}");
        let signal = next(&mut failed).await.expect("SaveFailed");
        assert_eq!(signal.args().unwrap().reason, "disk full");
    });
}

#[test]
fn refresh_emits_properties_changed_for_changed_values_only() {
    run(|| async {
        let rec = Arc::new(FakeRecorder::recording(1.0, 100));
        let f = Fixture::new(Arc::clone(&rec)).await;
        let props = fdo::PropertiesProxy::builder(&f.client)
            .destination(BUS_NAME)
            .path(OBJECT_PATH)
            .build()
            .await
            .unwrap();
        let mut changed = props.receive_properties_changed().await.unwrap();

        // Nothing changed: no signal. Then only the buffer fill changes.
        f.refresh::<FakeRecorder>().await;
        rec.update(|s| s.buffered_bytes = 200);
        f.refresh::<FakeRecorder>().await;

        let signal = next(&mut changed).await.expect("PropertiesChanged");
        let args = signal.args().unwrap();
        assert_eq!(args.interface_name.as_str(), "fyi.yoroi.Furikaerukoto1");
        let names: Vec<&str> = args.changed_properties.keys().copied().collect();
        assert_eq!(names, ["BufferedBytes"]);

        // A failure changes State and LastError.
        rec.update(|s| {
            s.status
                .apply(Event::Failed("pipewire gone".into()))
                .unwrap();
        });
        f.refresh::<FakeRecorder>().await;
        let mut names = Vec::new();
        while names.len() < 2 {
            let signal = next(&mut changed).await.expect("PropertiesChanged");
            names.extend(
                signal
                    .args()
                    .unwrap()
                    .changed_properties
                    .keys()
                    .map(|k| (*k).to_owned()),
            );
        }
        names.sort();
        assert_eq!(names, ["LastError", "State"]);

        let p = f.proxy().await;
        assert_eq!(p.state().await.unwrap(), "error");
        assert_eq!(p.last_error().await.unwrap(), "pipewire gone");
    });
}

/// The hotkey (#11) saves from inside the daemon: clients see the same
/// `ClipSaved` / `SaveFailed` signals as for a `Save` call.
#[test]
fn save_from_inside_the_daemon_emits_clip_saved() {
    run(|| async {
        let rec = Arc::new(FakeRecorder::recording(5.0, 1));
        rec.will_save(Ok(PathBuf::from("/clips/hotkey.mp4")));
        let f = Fixture::new(rec).await;
        let p = f.proxy().await;
        let mut saved = p.receive_clip_saved().await.unwrap();

        let path = save_and_signal::<FakeRecorder>(&f.server).await.unwrap();
        assert_eq!(path, "/clips/hotkey.mp4");
        let signal = next(&mut saved).await.expect("ClipSaved");
        assert_eq!(signal.args().unwrap().path, "/clips/hotkey.mp4");
    });
}

#[test]
fn failed_save_from_inside_the_daemon_emits_save_failed() {
    run(|| async {
        let f = Fixture::new(Arc::new(IdleRecorder)).await;
        let p = f.proxy().await;
        let mut failed = p.receive_save_failed().await.unwrap();

        let err = save_and_signal::<IdleRecorder>(&f.server)
            .await
            .unwrap_err();
        assert_eq!(err, "recording is not running");
        let signal = next(&mut failed).await.expect("SaveFailed");
        assert_eq!(signal.args().unwrap().reason, "recording is not running");
    });
}

/// #19: with notifications on, every save and a drop into `error` notify;
/// with them off (the default until the config says so), nothing does.
#[test]
fn saves_and_capture_failure_notify_when_enabled() {
    run(|| async {
        let Some(bus) = PrivateBus::start() else {
            eprintln!("dbus-daemon not found: skipping");
            return;
        };
        let notes = FakeNotifications::serve(&bus).await;
        let rec = Arc::new(FakeRecorder::recording(5.0, 1));
        rec.will_save(Ok(PathBuf::from("/clips/n.mp4")));
        let server = serve(Builder::address(bus.address()), Arc::clone(&rec))
            .await
            .unwrap();

        save_and_signal::<FakeRecorder>(&server).await.unwrap();
        std::thread::sleep(Duration::from_millis(300));
        assert!(notes.calls().is_empty(), "notifications are off by default");

        set_notifications::<FakeRecorder>(&server, true)
            .await
            .unwrap();
        save_and_signal::<FakeRecorder>(&server).await.unwrap();
        rec.will_save(Err(SaveError::Failed("disk full".into())));
        let _ = save_and_signal::<FakeRecorder>(&server).await;
        rec.update(|s| {
            s.status
                .apply(Event::Failed("stream ended".into()))
                .map(|_| ())
                .unwrap()
        });
        refresh::<FakeRecorder>(&server).await.unwrap();
        // Still in error: no second "stopped".
        refresh::<FakeRecorder>(&server).await.unwrap();

        notes.wait_for(3);
        std::thread::sleep(Duration::from_millis(300));
        let calls = notes.calls();
        let texts: Vec<(&str, &str)> = calls.iter().map(|c| (c.2.as_str(), c.3.as_str())).collect();
        assert_eq!(texts.len(), 3, "{texts:?}");
        assert!(texts.contains(&("Clip saved", "/clips/n.mp4")), "{texts:?}");
        assert!(
            texts.contains(&("Saving the clip failed", "disk full")),
            "{texts:?}"
        );
        assert!(
            texts.contains(&("Replay recording stopped", "stream ended")),
            "{texts:?}"
        );
    });
}

/// ADR 0013: while the popup process owns its name, saves are reported by
/// the popup, not by a notification; capture stopping still notifies.
#[test]
fn save_notifications_are_skipped_while_the_popup_is_present() {
    run(|| async {
        let Some(bus) = PrivateBus::start() else {
            eprintln!("dbus-daemon not found: skipping");
            return;
        };
        let notes = FakeNotifications::serve(&bus).await;
        let rec = Arc::new(FakeRecorder::recording(5.0, 1));
        let server = serve(Builder::address(bus.address()), Arc::clone(&rec))
            .await
            .unwrap();
        set_notifications::<FakeRecorder>(&server, true)
            .await
            .unwrap();

        let popup = popup_present::<FakeRecorder>(&server).await.unwrap();
        popup.store(true, Ordering::Relaxed);
        rec.will_save(Ok(PathBuf::from("/clips/popup.mp4")));
        save_and_signal::<FakeRecorder>(&server).await.unwrap();
        rec.will_save(Err(SaveError::Failed("disk full".into())));
        let _ = save_and_signal::<FakeRecorder>(&server).await;
        rec.update(|s| {
            s.status
                .apply(Event::Failed("stream ended".into()))
                .map(|_| ())
                .unwrap()
        });
        refresh::<FakeRecorder>(&server).await.unwrap();

        popup.store(false, Ordering::Relaxed);
        rec.will_save(Ok(PathBuf::from("/clips/notified.mp4")));
        let _ = save_and_signal::<FakeRecorder>(&server).await;

        // Skipped notices are never sent at all, so once the two expected
        // ones are in, no other can follow.
        let calls = notes.wait_for(2);
        let texts: Vec<(&str, &str)> = calls.iter().map(|c| (c.2.as_str(), c.3.as_str())).collect();
        assert_eq!(texts.len(), 2, "{texts:?}");
        assert!(
            texts.contains(&("Replay recording stopped", "stream ended")),
            "{texts:?}"
        );
        assert!(
            texts.contains(&("Clip saved", "/clips/notified.mp4")),
            "{texts:?}"
        );
    });
}

/// ADR 0014: `Start` asks the recorder to start and returns at once; the
/// new state is reported before the call returns.
#[test]
fn start_asks_the_recorder_and_reports_starting() {
    run(|| async {
        let rec = Arc::new(FakeRecorder::default());
        let f = Fixture::new(Arc::clone(&rec)).await;
        let p = f.proxy().await;

        p.start().await.unwrap();
        assert_eq!(rec.starts.load(Ordering::SeqCst), 1);
        assert_eq!(p.state().await.unwrap(), "starting");
    });
}

/// `Stop` stops the recorder; the state and the emptied buffer are
/// reported before the call returns.
#[test]
fn stop_asks_the_recorder_and_reports_idle_and_an_empty_buffer() {
    run(|| async {
        let rec = Arc::new(FakeRecorder::recording(30.0, 4096));
        let f = Fixture::new(Arc::clone(&rec)).await;
        let p = f.proxy().await;

        p.stop().await.unwrap();
        assert_eq!(rec.stops.load(Ordering::SeqCst), 1);
        assert_eq!(p.state().await.unwrap(), "idle");
        assert_eq!(p.buffered_bytes().await.unwrap(), 0);
        assert_eq!(p.buffered_seconds().await.unwrap(), 0.0);
    });
}

/// Start while recording and Stop while idle are no-ops, never errors.
#[test]
fn start_and_stop_never_fail() {
    run(|| async {
        let f = Fixture::new(Arc::new(IdleRecorder)).await;
        let p = f.proxy().await;
        p.stop().await.unwrap();
        p.start().await.unwrap();
        p.start().await.unwrap();
        assert_eq!(p.state().await.unwrap(), "idle");
    });
}

fn screen(x: i32, name: &str) -> Source {
    Source {
        position: Some((x, 0)),
        size: Some((1920, 1080)),
        mapping_id: Some(name.into()),
    }
}

#[test]
fn source_describes_the_screen_and_is_empty_without_one() {
    run(|| async {
        let recorder = Arc::new(FakeRecorder::recording(1.0, 1));
        recorder.update(|s| s.source = Some(screen(1920, "DP-2")));
        let f = Fixture::new(Arc::clone(&recorder)).await;
        let proxy = f.proxy().await;
        let source = proxy.source().await.unwrap();
        assert_eq!(source.len(), 4);
        assert_eq!(entry::<String>(&source, "type"), "monitor");
        assert_eq!(entry::<(i32, i32)>(&source, "position"), (1920, 0));
        assert_eq!(entry::<(i32, i32)>(&source, "size"), (1920, 1080));
        assert_eq!(entry::<String>(&source, "mapping_id"), "DP-2");

        // A portal that says nothing.
        recorder.update(|s| s.source = Some(Source::default()));
        f.refresh::<FakeRecorder>().await;
        let source = proxy.source().await.unwrap();
        assert_eq!(source.keys().collect::<Vec<_>>(), ["type"]);

        recorder.update(|s| s.source = None);
        f.refresh::<FakeRecorder>().await;
        assert!(proxy.source().await.unwrap().is_empty());
    });
}

#[test]
fn change_source_returns_while_the_picker_is_open_and_reports_a_failure() {
    run(|| async {
        let recorder = Arc::new(FakeRecorder::recording(1.0, 1));
        let (picker, pick) = mpsc::channel();
        *recorder.pick.lock().unwrap() = Some(pick);
        let f = Fixture::new(Arc::clone(&recorder)).await;
        let proxy = f.proxy().await;
        let mut failures = proxy.receive_source_change_failed().await.unwrap();
        proxy.change_source().await.unwrap();
        // The picker is still open, and everything else works.
        assert_eq!(proxy.state().await.unwrap(), "recording");
        picker.send(Err("no portal".into())).unwrap();
        let failure = next(&mut failures).await.unwrap();
        assert_eq!(failure.args().unwrap().reason, "no portal");
    });
}

/// `(member, mapping_id or path)` of the next source change or clip.
async fn next_source_or_clip(stream: &mut zbus::MessageStream) -> (String, String) {
    loop {
        let message = next(stream).await.unwrap().unwrap();
        let header = message.header();
        match header.member().map(|m| m.as_str()) {
            Some("ClipSaved") => {
                let (path,): (String,) = message.body().deserialize().unwrap();
                return ("ClipSaved".into(), path);
            }
            Some("PropertiesChanged") => {
                let (_, mut changed, _): (String, HashMap<String, OwnedVariant>, Vec<String>) =
                    message.body().deserialize().unwrap();
                if let Some(source) = changed.remove("Source") {
                    let source = HashMap::<String, OwnedVariant>::try_from(source).unwrap();
                    return ("Source".into(), entry(&source, "mapping_id"));
                }
            }
            _ => {}
        }
    }
}

/// ADR 0029: the last `Source` before a `ClipSaved` is the clip's.
#[test]
fn a_clip_is_signalled_between_its_own_source_and_the_next() {
    run(|| async {
        let recorder = Arc::new(FakeRecorder::recording(1.0, 1));
        recorder.update(|s| s.source = Some(screen(0, "DP-1")));
        recorder.will_save(Ok("/clips/old.mp4".into()));
        let f = Fixture::new(Arc::clone(&recorder)).await;
        let proxy = f.proxy().await;
        // Subscribes this client to everything the daemon signals.
        let _clips = proxy.receive_clip_saved().await.unwrap();
        let _changes = zbus::fdo::PropertiesProxy::builder(&f.client)
            .destination(BUS_NAME)
            .path(OBJECT_PATH)
            .build()
            .await
            .unwrap()
            .receive_properties_changed()
            .await
            .unwrap();
        let mut stream = zbus::MessageStream::from(&f.client);
        let expect = |a: &str, b: &str| (a.to_owned(), b.to_owned());

        // The screen changes while the save runs: the clip comes first.
        *recorder.change_during_save.lock().unwrap() = Some(screen(1920, "DP-2"));
        proxy.save().await.unwrap();
        assert_eq!(
            next_source_or_clip(&mut stream).await,
            expect("ClipSaved", "/clips/old.mp4")
        );
        assert_eq!(
            next_source_or_clip(&mut stream).await,
            expect("Source", "DP-2")
        );

        // It changed just before the save, not signalled yet: it comes first.
        recorder.update(|s| s.source = Some(screen(0, "DP-3")));
        recorder.will_save(Ok("/clips/new.mp4".into()));
        proxy.save().await.unwrap();
        assert_eq!(
            next_source_or_clip(&mut stream).await,
            expect("Source", "DP-3")
        );
        assert_eq!(
            next_source_or_clip(&mut stream).await,
            expect("ClipSaved", "/clips/new.mp4")
        );
    });
}
