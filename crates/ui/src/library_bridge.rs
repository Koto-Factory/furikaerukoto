//! `ClipLibrary` in the QML module: the library's day groups as a list of
//! maps QML reads directly (#67). Until the backend exists (#69) it holds
//! sample clips under `--demo` and nothing otherwise, and its actions only
//! log.

// cxx-qt generates `unsafe` FFI glue; see `bridge.rs`. No hand-written
// unsafe code here.
#![allow(unsafe_code)]
// The generated constructor boxes the (small) Rust struct.
#![allow(clippy::unnecessary_box_returns)]

use std::pin::Pin;

use cxx_qt::CxxQtType;

use cxx_qt_lib::{QHash, QHashPair_QString_QVariant, QList, QString, QVariant};

use crate::demo::{Mode, sample_clips};
use crate::library::{ClipCard, DayGroup, library_view};
use crate::time::today;

#[cxx_qt::bridge]
pub mod qobject {
    unsafe extern "C++" {
        include!("cxx-qt-lib/qstring.h");
        type QString = cxx_qt_lib::QString;
        include!("cxx-qt-lib/qvariant.h");
        type QVariant = cxx_qt_lib::QVariant;
    }

    #[auto_cxx_name]
    extern "RustQt" {
        #[qobject]
        #[qml_element]
        #[qproperty(QVariant, groups, READ, NOTIFY)]
        #[qproperty(i32, count, READ, NOTIFY)]
        type ClipLibrary = super::ClipLibraryRust;

        /// Reads the clips again (and the date, for the headings).
        #[qinvokable]
        fn refresh(self: Pin<&mut ClipLibrary>);

        /// Opens the clip in the default player.
        #[qinvokable]
        fn play(self: &ClipLibrary, path: &QString);

        /// Puts the file on the clipboard.
        #[qinvokable]
        fn copy_file(self: &ClipLibrary, path: &QString);

        /// Shows the file in the file manager.
        #[qinvokable]
        fn show_in_folder(self: &ClipLibrary, path: &QString);

        /// Opens the trim editor.
        #[qinvokable]
        fn trim(self: &ClipLibrary, path: &QString);
    }

    impl cxx_qt::Initialize for ClipLibrary {}
}

/// Backing data of [`qobject::ClipLibrary`].
#[derive(Default)]
pub struct ClipLibraryRust {
    groups: QVariant,
    count: i32,
}

impl cxx_qt::Initialize for qobject::ClipLibrary {
    fn initialize(self: Pin<&mut Self>) {
        self.refresh();
    }
}

impl qobject::ClipLibrary {
    fn refresh(mut self: Pin<&mut Self>) {
        let today = today();
        let clips = if Mode::current().demo {
            sample_clips(today, "~/Videos/Clips")
        } else {
            Vec::new()
        };
        let view = library_view(&clips, today);
        let count = i32::try_from(clips.len()).unwrap_or(i32::MAX);
        self.as_mut().rust_mut().groups = groups_variant(&view);
        self.as_mut().groups_changed();
        if self.rust().count != count {
            self.as_mut().rust_mut().count = count;
            self.as_mut().count_changed();
        }
    }

    #[allow(clippy::unused_self)]
    fn play(&self, path: &QString) {
        not_yet("play", path);
    }

    #[allow(clippy::unused_self)]
    fn copy_file(&self, path: &QString) {
        not_yet("copy file", path);
    }

    #[allow(clippy::unused_self)]
    fn show_in_folder(&self, path: &QString) {
        not_yet("show in folder", path);
    }

    #[allow(clippy::unused_self)]
    fn trim(&self, path: &QString) {
        not_yet("trim", path);
    }
}

fn not_yet(action: &str, path: &QString) {
    eprintln!("furikaerukoto-ui: {action} is not implemented yet (#69, #21): {path}");
}

type Map = QHash<QHashPair_QString_QVariant>;

fn map(entries: &[(&str, QVariant)]) -> QVariant {
    let mut m = Map::default();
    for (key, value) in entries {
        m.insert(QString::from(*key), value.clone());
    }
    QVariant::from(&m)
}

fn text(s: &str) -> QVariant {
    QVariant::from(&QString::from(s))
}

fn card_variant(c: &ClipCard) -> QVariant {
    map(&[
        ("path", text(&c.path)),
        ("name", text(&c.name)),
        ("named", QVariant::from(&c.named)),
        ("length", text(&c.length)),
        ("time", text(&c.time)),
        ("saved", text(&c.saved)),
        ("size", text(&c.size)),
        ("video", text(&c.video)),
        ("audio", text(&c.audio)),
    ])
}

/// `[{heading, subtitle, clips: [{path, name, …}]}]` for QML.
fn groups_variant(groups: &[DayGroup]) -> QVariant {
    let mut list = QList::<QVariant>::default();
    for g in groups {
        let mut clips = QList::<QVariant>::default();
        for c in &g.clips {
            clips.append(card_variant(c));
        }
        list.append(map(&[
            ("heading", text(&g.heading)),
            ("subtitle", text(&g.subtitle)),
            ("clips", QVariant::from(&clips)),
        ]));
    }
    QVariant::from(&list)
}
