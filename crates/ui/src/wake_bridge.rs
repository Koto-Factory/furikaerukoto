//! `WakePhrases` and `WakeModel` in the QML module: which wake phrases there
//! are, whether our releases have newer models, and each one's model on this
//! computer, downloaded, updated or removed when the user asks (#110, #122,
//! ADRs 0024 and 0025). The only place in furikaerukoto that uses the
//! network.

// cxx-qt generates `unsafe` FFI glue; see `bridge.rs`. No hand-written
// unsafe code here.
#![allow(unsafe_code)]
// The generated constructor boxes the (small) Rust struct.
#![allow(clippy::unnecessary_box_returns)]

use std::path::PathBuf;
use std::pin::Pin;
use std::sync::{Mutex, PoisonError};

use cxx_qt::{CxxQtType, Threading};
use cxx_qt_lib::{QByteArray, QString, QStringList};

use furikaerukoto_core::wake_phrase::{
    Asset, Model, OnDisk, Phrase, RELEASES_URL, Version, models_dir,
};

use crate::model_file::{self, Partial};

#[cxx_qt::bridge]
pub mod qobject {
    unsafe extern "C++" {
        include!("cxx-qt-lib/qstring.h");
        type QString = cxx_qt_lib::QString;
        include!("cxx-qt-lib/qstringlist.h");
        type QStringList = cxx_qt_lib::QStringList;
        include!("cxx-qt-lib/qbytearray.h");
        type QByteArray = cxx_qt_lib::QByteArray;
    }

    #[auto_cxx_name]
    extern "RustQt" {
        #[qobject]
        #[qml_element]
        #[qproperty(QStringList, ids, READ, CONSTANT)]
        #[qproperty(bool, checking, READ, NOTIFY)]
        #[qproperty(bool, asked, READ, NOTIFY)]
        #[qproperty(QString, failure, READ, NOTIFY)]
        type WakePhrases = super::WakePhrasesRust;

        /// What to say for the phrase `id`; empty if there is none.
        #[qinvokable]
        fn words(self: &WakePhrases, id: &QString) -> QString;
        /// The language to say it in.
        #[qinvokable]
        fn language(self: &WakePhrases, id: &QString) -> QString;
        /// Whether our releases may have a newer model for it.
        #[qinvokable]
        fn ours(self: &WakePhrases, id: &QString) -> bool;

        /// Asks GitHub for newer models, unless it is being asked already.
        /// `finished` follows.
        #[qinvokable]
        fn check(self: Pin<&mut WakePhrases>);
        /// The answer is there, or `failure` says why not.
        #[qsignal]
        fn finished(self: Pin<&mut WakePhrases>);

        /// From `model_download.cpp`: a file of one of our releases.
        #[qinvokable]
        fn asset(
            self: Pin<&mut WakePhrases>,
            tag: &QString,
            preview: bool,
            name: &QString,
            size: i64,
            digest: &QString,
        );
        /// From `model_download.cpp`: the end, with the reason if it failed.
        #[qinvokable]
        fn checked(self: Pin<&mut WakePhrases>, error: &QString);
    }

    #[auto_cxx_name]
    extern "RustQt" {
        #[qobject]
        #[qml_element]
        #[qproperty(QString, phrase_id)]
        #[qproperty(QString, state, READ, NOTIFY)]
        #[qproperty(QString, version, READ, NOTIFY)]
        #[qproperty(QString, offered, READ, NOTIFY)]
        #[qproperty(i32, total, READ, NOTIFY)]
        #[qproperty(i32, received, READ, NOTIFY)]
        #[qproperty(QString, failure, READ, NOTIFY)]
        type WakeModel = super::WakeModelRust;

        /// Looks which model is there and which could be.
        #[qinvokable]
        fn refresh(self: Pin<&mut WakeModel>);
        /// Starts the download, unless one runs or none is needed.
        #[qinvokable]
        fn download(self: Pin<&mut WakeModel>);
        /// Stops the download and deletes what has arrived.
        #[qinvokable]
        fn cancel(self: Pin<&mut WakeModel>);
        /// Deletes the model.
        #[qinvokable]
        fn remove(self: Pin<&mut WakeModel>);

        /// From `model_download.cpp`: the next bytes.
        #[qinvokable]
        fn arrived(self: Pin<&mut WakeModel>, data: &QByteArray);
        /// From `model_download.cpp`: the end, with the reason if it failed.
        #[qinvokable]
        fn ended(self: Pin<&mut WakeModel>, error: &QString);
    }

    unsafe extern "C++" {
        include!("furikaerukoto-ui/cpp/model_download.h");
        /// Gets `url` and reports to `arrived` and `ended` on the Qt thread.
        fn start_model_download(model: Pin<&mut WakeModel>, url: &QString);
        /// Stops it; nothing is reported any more.
        fn stop_model_download(model: Pin<&mut WakeModel>);
        /// Gets the releases at `url` and reports to `asset` and `checked`
        /// on the Qt thread.
        fn start_release_check(phrases: Pin<&mut WakePhrases>, url: &QString);
    }

    impl cxx_qt::Threading for WakeModel {}
}

/// The files of our releases, as last heard from GitHub.
static RELEASED: Mutex<Vec<Asset>> = Mutex::new(Vec::new());

/// The newest model for `phrase` that is known.
fn newest(phrase: Phrase) -> Model {
    phrase.newest(&RELEASED.lock().unwrap_or_else(PoisonError::into_inner))
}

fn phrase(id: &QString) -> Option<Phrase> {
    Phrase::from_id(&id.to_string())
}

macro_rules! set {
    ($obj:ident, $field:ident, $changed:ident, $value:expr) => {{
        let value = $value;
        if $obj.rust().$field != value {
            $obj.as_mut().rust_mut().$field = value;
            $obj.as_mut().$changed();
        }
    }};
}

/// Backing data of [`qobject::WakePhrases`].
pub struct WakePhrasesRust {
    /// [`Phrase::id`] of all of them.
    ids: QStringList,
    checking: bool,
    /// GitHub has answered in this window.
    asked: bool,
    /// Why the last check failed; empty otherwise.
    failure: QString,
    /// What has been reported by the running check.
    found: Vec<Asset>,
}

impl Default for WakePhrasesRust {
    fn default() -> Self {
        let mut ids = QStringList::default();
        for phrase in Phrase::ALL {
            ids.append(QString::from(phrase.id()));
        }
        Self {
            ids,
            checking: false,
            asked: false,
            failure: QString::default(),
            found: Vec::new(),
        }
    }
}

#[allow(clippy::unused_self)] // QML can only call methods of an object
impl qobject::WakePhrases {
    fn words(&self, id: &QString) -> QString {
        QString::from(phrase(id).map_or("", Phrase::words))
    }

    fn language(&self, id: &QString) -> QString {
        QString::from(phrase(id).map_or("", Phrase::language))
    }

    fn ours(&self, id: &QString) -> bool {
        phrase(id).is_some_and(Phrase::ours)
    }

    fn check(mut self: Pin<&mut Self>) {
        if self.rust().checking {
            return;
        }
        self.as_mut().rust_mut().found.clear();
        set!(self, checking, checking_changed, true);
        qobject::start_release_check(self, &QString::from(RELEASES_URL));
    }

    fn asset(
        mut self: Pin<&mut Self>,
        tag: &QString,
        preview: bool,
        name: &QString,
        size: i64,
        digest: &QString,
    ) {
        self.as_mut().rust_mut().found.push(Asset {
            tag: tag.to_string(),
            prerelease: preview,
            name: name.to_string(),
            size: u64::try_from(size).unwrap_or(0),
            digest: digest.to_string(),
        });
    }

    fn checked(mut self: Pin<&mut Self>, error: &QString) {
        if error.is_empty() {
            let found = std::mem::take(&mut self.as_mut().rust_mut().found);
            *RELEASED.lock().unwrap_or_else(PoisonError::into_inner) = found;
            set!(self, asked, asked_changed, true);
        } else {
            eprintln!("furikaerukoto-ui: wake phrase: no look for new models: {error}");
        }
        set!(self, failure, failure_changed, error.clone());
        set!(self, checking, checking_changed, false);
        self.finished();
    }
}

/// Backing data of [`qobject::WakeModel`].
pub struct WakeModelRust {
    /// [`Phrase::id`]; set once.
    phrase_id: QString,
    /// [`OnDisk::kind`]
    state: QString,
    /// The installed version; empty if there is none.
    version: QString,
    /// The newest version that can be downloaded.
    offered: QString,
    /// Size of that one in bytes.
    total: i32,
    /// Bytes so far.
    received: i32,
    /// Why the last download failed, or the model cannot be removed.
    failure: QString,
    on_disk: OnDisk,
    partial: Option<Partial>,
    /// Counts what changes the files or looks at them, so that a slow look
    /// never overrules something newer.
    looks: u32,
}

/// A model is far below 2 GB.
fn int(bytes: u64) -> i32 {
    i32::try_from(bytes).unwrap_or(i32::MAX)
}

impl Default for WakeModelRust {
    fn default() -> Self {
        let on_disk = OnDisk::default();
        Self {
            phrase_id: QString::default(),
            state: QString::from(on_disk.kind()),
            version: QString::default(),
            offered: QString::default(),
            total: 0,
            received: 0,
            failure: QString::default(),
            on_disk,
            partial: None,
            looks: 0,
        }
    }
}

fn dir() -> Result<PathBuf, String> {
    models_dir(std::env::var_os("XDG_DATA_HOME"), std::env::var_os("HOME"))
        .ok_or_else(|| "cannot find the data folder: HOME is not set".to_owned())
}

impl qobject::WakeModel {
    fn phrase(&self) -> Option<Phrase> {
        phrase(&self.rust().phrase_id)
    }

    fn refresh(mut self: Pin<&mut Self>) {
        let (Some(phrase), Ok(dir)) = (self.phrase(), dir()) else {
            return;
        };
        self.as_mut().offer(&newest(phrase));
        if self.rust().partial.is_none() {
            model_file::remove_leftovers(&dir, phrase);
        }
        let look = self.as_mut().next_look();
        // Checking the whole file would hold up the window.
        let thread = self.qt_thread();
        std::thread::spawn(move || {
            let found = model_file::installed(&dir, phrase);
            // Fails only if the window is gone.
            let _ = thread.queue(move |mut model| {
                if model.rust().looks == look {
                    model.as_mut().rust_mut().on_disk.found(found);
                    model.show();
                }
            });
        });
    }

    fn next_look(mut self: Pin<&mut Self>) -> u32 {
        let mut rust = self.as_mut().rust_mut();
        rust.looks = rust.looks.wrapping_add(1);
        rust.looks
    }

    /// Shows `model` as what can be downloaded, unless something is.
    fn offer(mut self: Pin<&mut Self>, model: &Model) {
        if self.rust().partial.is_some() {
            return;
        }
        self.as_mut().rust_mut().on_disk.offer(model.version);
        set!(self, total, total_changed, int(model.size));
        let version = QString::from(&model.version.to_string());
        set!(self, offered, offered_changed, version);
        self.show();
    }

    fn download(mut self: Pin<&mut Self>) {
        let Some(phrase) = self.phrase() else { return };
        let model = newest(phrase);
        self.as_mut().offer(&model);
        if !self.as_mut().rust_mut().on_disk.start() {
            return;
        }
        match dir().and_then(|dir| Partial::create(&dir, &model)) {
            Ok(partial) => {
                self.as_mut().rust_mut().partial = Some(partial);
                self.as_mut().show();
                qobject::start_model_download(self, &QString::from(&model.url()));
            }
            Err(e) => self.finish(Err(e)),
        }
    }

    fn cancel(mut self: Pin<&mut Self>) {
        if self.as_mut().rust_mut().on_disk.cancel() {
            qobject::stop_model_download(self.as_mut());
            self.as_mut().rust_mut().partial = None;
            self.show();
        }
    }

    fn remove(mut self: Pin<&mut Self>) {
        let Some(phrase) = self.phrase() else { return };
        self.as_mut().cancel();
        self.as_mut().next_look();
        match dir().and_then(|dir| model_file::remove(&dir, phrase)) {
            Ok(()) => {
                self.as_mut().rust_mut().on_disk = OnDisk::default();
                self.offer(&newest(phrase));
            }
            Err(e) => {
                eprintln!("furikaerukoto-ui: wake phrase: {e}");
                set!(self, failure, failure_changed, QString::from(&e));
            }
        }
    }

    fn arrived(mut self: Pin<&mut Self>, data: &QByteArray) {
        let written = {
            let mut rust = self.as_mut().rust_mut();
            let rust = &mut *rust;
            let Some(partial) = &mut rust.partial else {
                return;
            };
            partial.write(data.as_slice()).and_then(|total| {
                if rust.on_disk.arrived(total, partial.expected()) {
                    Ok(())
                } else {
                    Err("the file is larger than expected".to_owned())
                }
            })
        };
        match written {
            Ok(()) => self.show(),
            Err(e) => {
                qobject::stop_model_download(self.as_mut());
                self.finish(Err(e));
            }
        }
    }

    fn ended(mut self: Pin<&mut Self>, error: &QString) {
        let partial = self.as_mut().rust_mut().partial.take();
        let result = match partial {
            Some(partial) if error.is_empty() => partial.finish(),
            _ => Err(error.to_string()),
        };
        self.finish(result);
    }

    fn finish(mut self: Pin<&mut Self>, result: Result<Version, String>) {
        if let Err(e) = &result {
            eprintln!("furikaerukoto-ui: wake phrase: the download failed: {e}");
        }
        self.as_mut().next_look();
        self.as_mut().rust_mut().partial = None;
        self.as_mut().rust_mut().on_disk.finished(result);
        self.show();
    }

    /// Copies the state to the properties, the state itself last.
    fn show(mut self: Pin<&mut Self>) {
        let on_disk = self.rust().on_disk.clone();
        set!(self, received, received_changed, int(on_disk.received()));
        let failure = QString::from(on_disk.failure());
        set!(self, failure, failure_changed, failure);
        let version = on_disk.installed().map(|v| v.to_string());
        let version = QString::from(&version.unwrap_or_default());
        set!(self, version, version_changed, version);
        let state = QString::from(on_disk.kind());
        set!(self, state, state_changed, state);
    }
}
