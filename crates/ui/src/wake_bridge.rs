//! `WakePhrases` and `WakeModel` in the QML module: which wake phrases there
//! are, whether our releases have newer models, and each one's model on this
//! computer, downloaded, updated or removed when the user asks (#110, #122,
//! ADRs 0024 and 0025). The only place in furikaerukoto that uses the
//! network. What the page says about it comes from [`crate::wake_view`].

// cxx-qt generates `unsafe` FFI glue; see `bridge.rs`. No hand-written
// unsafe code here.
#![allow(unsafe_code)]
// The generated constructor boxes the (small) Rust struct.
#![allow(clippy::unnecessary_box_returns)]

use std::path::PathBuf;
use std::pin::Pin;
use std::sync::{Mutex, PoisonError};

use cxx_qt::{CxxQtType, Threading};
use cxx_qt_lib::{QByteArray, QString, QStringList, QVariant};

use furikaerukoto_core::wake_phrase::{
    Asset, Listening, Model, ModelState, OnDisk, Phrase, RELEASES_URL, Version, models_dir,
};

use crate::config_bridge::choices;
use crate::model_file::{self, Partial};
use crate::wake_view::{
    Loaded, RowInput, SwitchInput, UpdatesInput, look_first, news, ours_here, row_view,
    switch_view, updates_view,
};

#[cxx_qt::bridge]
pub mod qobject {
    unsafe extern "C++" {
        include!("cxx-qt-lib/qstring.h");
        type QString = cxx_qt_lib::QString;
        include!("cxx-qt-lib/qstringlist.h");
        type QStringList = cxx_qt_lib::QStringList;
        include!("cxx-qt-lib/qbytearray.h");
        type QByteArray = cxx_qt_lib::QByteArray;
        include!("cxx-qt-lib/qvariant.h");
        type QVariant = cxx_qt_lib::QVariant;
    }

    #[auto_cxx_name]
    extern "RustQt" {
        #[qobject]
        #[qml_element]
        #[qproperty(QStringList, ids, READ, CONSTANT)]
        // What the section knows, see `SwitchInput` and `UpdatesInput`.
        #[qproperty(bool, enabled)]
        #[qproperty(QString, chosen)]
        #[qproperty(bool, microphone)]
        #[qproperty(QString, listening)]
        #[qproperty(QString, loaded)]
        #[qproperty(QStringList, ready)]
        #[qproperty(QStringList, updatable)]
        // What it shows.
        #[qproperty(QString, status, READ, NOTIFY)]
        #[qproperty(bool, usable, READ, NOTIFY)]
        #[qproperty(bool, can_turn_on, READ, NOTIFY)]
        #[qproperty(bool, ours_here, READ, NOTIFY)]
        #[qproperty(bool, checking, READ, NOTIFY)]
        #[qproperty(QString, updates_note, READ, NOTIFY)]
        #[qproperty(QString, updates_error, READ, NOTIFY)]
        type WakePhrases = super::WakePhrasesRust;

        /// What to say for the phrase `id`; empty if there is none.
        #[qinvokable]
        fn words(self: &WakePhrases, id: &QString) -> QString;
        /// The language to say it in.
        #[qinvokable]
        fn language(self: &WakePhrases, id: &QString) -> QString;
        /// Whether to `check` before its model is downloaded.
        #[qinvokable]
        fn look_first(self: &WakePhrases, id: &QString) -> bool;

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

    impl cxx_qt::Initialize for WakePhrases {}

    #[auto_cxx_name]
    extern "RustQt" {
        #[qobject]
        #[qml_element]
        #[qproperty(QString, phrase_id)]
        // What the row knows, see `RowInput`.
        #[qproperty(bool, waiting)]
        #[qproperty(bool, chosen)]
        #[qproperty(QString, choice_error)]
        #[qproperty(QString, loaded)]
        // What it shows, see `RowView`.
        #[qproperty(QString, note, READ, NOTIFY)]
        #[qproperty(QString, problem, READ, NOTIFY)]
        #[qproperty(QString, badge, READ, NOTIFY)]
        #[qproperty(bool, in_use, READ, NOTIFY)]
        #[qproperty(bool, usable, READ, NOTIFY)]
        #[qproperty(QVariant, actions, READ, NOTIFY)]
        #[qproperty(bool, ready, READ, NOTIFY)]
        #[qproperty(bool, updatable, READ, NOTIFY)]
        #[qproperty(bool, running, READ, NOTIFY)]
        #[qproperty(i32, total, READ, NOTIFY)]
        #[qproperty(i32, received, READ, NOTIFY)]
        type WakeModel = super::WakeModelRust;

        /// The model got into another state; the properties show it already.
        #[qsignal]
        fn state_changed(self: Pin<&mut WakeModel>);
        /// What a screen reader is told about the state; empty: nothing.
        /// `asked`: the download was started here.
        #[qinvokable]
        fn news(self: &WakeModel, asked: bool) -> QString;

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
    impl cxx_qt::Initialize for WakeModel {}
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

/// The phrases with these IDs.
fn phrases(ids: &QStringList) -> Vec<Phrase> {
    ids.iter().filter_map(phrase).collect()
}

/// Backing data of [`qobject::WakePhrases`].
#[allow(clippy::struct_excessive_bools)] // independent properties
pub struct WakePhrasesRust {
    /// [`Phrase::id`] of all of them.
    ids: QStringList,
    /// `[wake_phrase] enabled`
    enabled: bool,
    /// `[wake_phrase] model`; empty until the file was read.
    chosen: QString,
    /// Whether the microphone is recorded.
    microphone: bool,
    /// The daemon's `WakePhrase`; empty if it is not running.
    listening: QString,
    /// The daemon's `WakePhraseModel`.
    loaded: QString,
    /// IDs of the phrases with a usable model.
    ready: QStringList,
    /// IDs of the phrases with a newer model.
    updatable: QStringList,
    status: QString,
    usable: bool,
    can_turn_on: bool,
    ours_here: bool,
    checking: bool,
    updates_note: QString,
    updates_error: QString,
    /// GitHub has answered in this window.
    asked: bool,
    /// Why the last check failed; empty otherwise.
    failure: String,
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
            enabled: false,
            chosen: QString::default(),
            microphone: false,
            listening: QString::default(),
            loaded: QString::default(),
            ready: QStringList::default(),
            updatable: QStringList::default(),
            status: QString::default(),
            usable: false,
            can_turn_on: false,
            ours_here: false,
            checking: false,
            updates_note: QString::default(),
            updates_error: QString::default(),
            asked: false,
            failure: String::new(),
            found: Vec::new(),
        }
    }
}

impl cxx_qt::Initialize for qobject::WakePhrases {
    fn initialize(mut self: Pin<&mut Self>) {
        self.as_mut().on_enabled_changed(Self::show).release();
        self.as_mut().on_chosen_changed(Self::show).release();
        self.as_mut().on_microphone_changed(Self::show).release();
        self.as_mut().on_listening_changed(Self::show).release();
        self.as_mut().on_loaded_changed(Self::show).release();
        self.as_mut().on_ready_changed(Self::show).release();
        self.as_mut().on_updatable_changed(Self::show).release();
        self.show();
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

    fn look_first(&self, id: &QString) -> bool {
        phrase(id).is_some_and(|phrase| look_first(phrase, self.rust().asked))
    }

    /// Copies the views to the properties.
    fn show(mut self: Pin<&mut Self>) {
        let rust = self.rust();
        let ready = phrases(&rust.ready);
        let updatable = phrases(&rust.updatable);
        let switch = switch_view(SwitchInput {
            enabled: rust.enabled,
            chosen: phrase(&rust.chosen),
            microphone: rust.microphone,
            listening: Listening::from_name(&rust.listening.to_string()),
            loaded: Loaded::parse(&rust.loaded.to_string()),
            ready: &ready,
        });
        let updates = updates_view(UpdatesInput {
            checking: rust.checking,
            asked: rust.asked,
            failure: &rust.failure,
            ready: &ready,
            updatable: &updatable,
        });
        set!(self, status, status_changed, QString::from(&switch.status));
        set!(self, usable, usable_changed, switch.usable);
        set!(self, can_turn_on, can_turn_on_changed, switch.can_turn_on);
        let note = QString::from(updates.note);
        set!(self, updates_note, updates_note_changed, note);
        let error = QString::from(&updates.error);
        set!(self, updates_error, updates_error_changed, error);
        // Last: it may start a check.
        set!(self, ours_here, ours_here_changed, ours_here(&ready));
    }

    fn check(mut self: Pin<&mut Self>) {
        if self.rust().checking {
            return;
        }
        self.as_mut().rust_mut().found.clear();
        set!(self, checking, checking_changed, true);
        self.as_mut().show();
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
            self.as_mut().rust_mut().asked = true;
        } else {
            eprintln!("furikaerukoto-ui: wake phrase: no look for new models: {error}");
        }
        self.as_mut().rust_mut().failure = error.to_string();
        set!(self, checking, checking_changed, false);
        self.as_mut().show();
        self.finished();
    }
}

/// Backing data of [`qobject::WakeModel`].
#[allow(clippy::struct_excessive_bools)] // independent properties
pub struct WakeModelRust {
    /// [`Phrase::id`]; set once.
    phrase_id: QString,
    /// A download waits for the answer which model is the newest.
    waiting: bool,
    /// The config file says this phrase.
    chosen: bool,
    /// Why the phrase could not be chosen; empty otherwise.
    choice_error: QString,
    /// The daemon's `WakePhraseModel`, perhaps of another phrase.
    loaded: QString,
    note: QString,
    problem: QString,
    badge: QString,
    in_use: bool,
    usable: bool,
    actions: QVariant,
    /// A usable model is there, also while an update runs or has failed.
    ready: bool,
    updatable: bool,
    running: bool,
    /// Size in bytes of the model that can be downloaded.
    total: i32,
    /// Bytes so far.
    received: i32,
    /// The state last shown.
    state: ModelState,
    /// Why the last download failed, or the model cannot be removed.
    failure: String,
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
            waiting: false,
            chosen: false,
            choice_error: QString::default(),
            loaded: QString::default(),
            note: QString::default(),
            problem: QString::default(),
            badge: QString::default(),
            in_use: false,
            usable: false,
            actions: QVariant::default(),
            ready: false,
            updatable: false,
            running: false,
            total: 0,
            received: 0,
            state: on_disk.state(),
            failure: String::new(),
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

impl cxx_qt::Initialize for qobject::WakeModel {
    fn initialize(mut self: Pin<&mut Self>) {
        self.as_mut().on_phrase_id_changed(Self::show_row).release();
        self.as_mut().on_waiting_changed(Self::show_row).release();
        self.as_mut().on_chosen_changed(Self::show_row).release();
        self.as_mut()
            .on_choice_error_changed(Self::show_row)
            .release();
        self.as_mut().on_loaded_changed(Self::show_row).release();
    }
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
                self.as_mut().rust_mut().failure = e;
                self.show_row();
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

    fn news(&self, asked: bool) -> QString {
        let rust = self.rust();
        let news = self
            .phrase()
            .map(|phrase| news(phrase, rust.state, &rust.failure, asked));
        QString::from(&news.unwrap_or_default())
    }

    /// Shows the model, and says so if its state is another one.
    fn show(mut self: Pin<&mut Self>) {
        let on_disk = &self.rust().on_disk;
        let state = on_disk.state();
        let received = int(on_disk.received());
        let ready = on_disk.installed().is_some();
        self.as_mut().rust_mut().failure = self.rust().on_disk.failure().to_owned();
        set!(self, received, received_changed, received);
        self.as_mut().show_row();
        set!(self, ready, ready_changed, ready);
        let updatable = state == ModelState::Update;
        set!(self, updatable, updatable_changed, updatable);
        set!(self, running, running_changed, state == ModelState::Running);
        if self.rust().state != state {
            self.as_mut().rust_mut().state = state;
            self.state_changed();
        }
    }

    /// Copies the view of the row to the properties.
    fn show_row(mut self: Pin<&mut Self>) {
        let Some(phrase) = self.phrase() else { return };
        let rust = self.rust();
        let view = row_view(RowInput {
            phrase,
            on_disk: &rust.on_disk,
            size: u64::try_from(rust.total).unwrap_or(0),
            failure: &rust.failure,
            waiting: rust.waiting,
            chosen: rust.chosen,
            choice_error: &rust.choice_error.to_string(),
            loaded: Loaded::parse(&rust.loaded.to_string()),
        });
        set!(self, note, note_changed, QString::from(&view.note));
        set!(self, problem, problem_changed, QString::from(&view.problem));
        set!(self, badge, badge_changed, QString::from(view.badge));
        set!(self, in_use, in_use_changed, view.in_use);
        set!(self, usable, usable_changed, view.usable);
        set!(self, actions, actions_changed, choices(&view.actions));
    }
}
