//! The scripted recorder behind the real D-Bus service in tests. The UI's
//! tests include this file too (`crates/ui/src/test_daemon.rs`).

#![allow(dead_code)] // each test binary uses a different part

use std::path::PathBuf;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Mutex, mpsc};
use std::time::Duration;

use furikaerukoto_core::recorder::{LiveBuffer, Recorder, RecorderStatus, SaveError};
use furikaerukoto_core::source::Source;
use furikaerukoto_core::status::Event;

/// A recorder whose snapshot and save result the test sets. `start` and
/// `stop` are counted and change the state as the real one does at once.
#[derive(Default)]
pub struct FakeRecorder {
    pub status: Mutex<RecorderStatus>,
    pub save_result: Mutex<Option<Result<PathBuf, SaveError>>>,
    /// The spans `save_last` was called with.
    pub spans: Mutex<Vec<Duration>>,
    pub live: Mutex<Option<LiveBuffer>>,
    pub starts: AtomicUsize,
    pub stops: AtomicUsize,
    /// What `change_source` waits for: the picker's result.
    pub pick: Mutex<Option<mpsc::Receiver<Result<(), String>>>>,
    /// While a save runs, the screen changes to this one.
    pub change_during_save: Mutex<Option<Source>>,
}

impl FakeRecorder {
    pub fn recording(seconds: f64, bytes: u64) -> Self {
        let r = Self::default();
        r.update(|s| {
            s.status.apply(Event::StartRequested).unwrap();
            s.status.apply(Event::CaptureStarted).unwrap();
            s.buffered = Duration::from_secs_f64(seconds);
            s.buffered_bytes = bytes;
        });
        r
    }

    pub fn update(&self, f: impl FnOnce(&mut RecorderStatus)) {
        f(&mut self.status.lock().unwrap());
    }

    pub fn will_save(&self, result: Result<PathBuf, SaveError>) {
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
