//! `ClipLibrary` in the QML module: the library's day groups as a list of
//! maps QML reads directly (#67). It reads the clip folder itself (#69,
//! ADR 0009) on a worker thread, again after every `ClipSaved` from the
//! daemon and whenever the folder changes (`QFileSystemWatcher`, which uses
//! inotify: events, no polling); `--demo` shows sample clips instead.

// cxx-qt generates `unsafe` FFI glue; see `bridge.rs`. No hand-written
// unsafe code here.
#![allow(unsafe_code)]
// The generated constructor boxes the (small) Rust struct.
#![allow(clippy::unnecessary_box_returns)]

use std::path::PathBuf;
use std::pin::Pin;

use cxx_qt::{CxxQtType, Threading};

use cxx_qt_lib::{QHash, QHashPair_QString_QVariant, QList, QString, QVariant};

use furikaerukoto_core::config::Config;
use furikaerukoto_core::locations::{config_path, load, resolve_clip_dir};

use crate::demo::{Mode, sample_clips};
use crate::library::{ClipCard, ClipInfo, DayGroup, library_view};
use crate::model::Event;
use crate::scan::{scan, watch_target};
use crate::time::{local_time, today};
use crate::watch;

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

    unsafe extern "C++" {
        include!("furikaerukoto-ui/cpp/folder_watcher.h");
        /// Watches `path` (only it; empty: nothing) and calls `refresh` on
        /// the Qt thread whenever entries in it are added, removed or
        /// renamed. The watcher is a child of `library`.
        fn watch_folder(library: Pin<&mut ClipLibrary>, path: &QString);
    }

    impl cxx_qt::Threading for ClipLibrary {}
    impl cxx_qt::Initialize for ClipLibrary {}
}

/// Backing data of [`qobject::ClipLibrary`].
#[derive(Default)]
pub struct ClipLibraryRust {
    groups: QVariant,
    count: i32,
    /// Counts refreshes, so a slow scan never overwrites a newer one.
    generation: u64,
}

impl cxx_qt::Initialize for qobject::ClipLibrary {
    fn initialize(self: Pin<&mut Self>) {
        if !Mode::current().demo {
            self.follow_clip_saved();
        }
        self.refresh();
    }
}

/// The clip folder by the daemon's rule (ADR 0009). An invalid config is
/// reported and treated as empty, so the window still shows the default
/// folder; the daemon refuses to start with it and says why.
fn clip_folder() -> Option<PathBuf> {
    let config = match config_path(
        std::env::var_os("XDG_CONFIG_HOME"),
        std::env::var_os("HOME"),
    ) {
        Some(path) => load(&path).unwrap_or_else(|e| {
            eprintln!("furikaerukoto-ui: {e}; showing the default clip folder");
            Config::default()
        }),
        None => Config::default(),
    };
    resolve_clip_dir(config.clips.directory.as_deref())
        .map_err(|e| eprintln!("furikaerukoto-ui: cannot find the clip folder: {e}"))
        .ok()
}

impl qobject::ClipLibrary {
    fn refresh(mut self: Pin<&mut Self>) {
        if Mode::current().demo {
            let today = today();
            self.show(&sample_clips(today, "~/Videos/Clips"));
            return;
        }
        let folder = clip_folder();
        // Re-aimed on every refresh: the config may name another folder now,
        // and the folder may have been created or deleted meanwhile.
        let target = folder.as_deref().and_then(watch_target);
        let target = target.as_deref().and_then(|t| t.to_str()).unwrap_or("");
        qobject::watch_folder(self.as_mut(), &QString::from(target));
        self.as_mut().rust_mut().generation += 1;
        let generation = self.rust().generation;
        let thread = self.qt_thread();
        std::thread::spawn(move || {
            let clips = folder.map_or_else(Vec::new, |dir| {
                scan(&dir, &local_time).unwrap_or_else(|e| {
                    eprintln!("furikaerukoto-ui: cannot read {}: {e}", dir.display());
                    Vec::new()
                })
            });
            // Fails only if the window is gone.
            let _ = thread.queue(move |obj| obj.scanned(generation, &clips));
        });
    }

    /// A scan finished; shown unless a newer one was started meanwhile.
    fn scanned(self: Pin<&mut Self>, generation: u64, clips: &[ClipInfo]) {
        if generation == self.rust().generation {
            self.show(clips);
        }
    }

    /// Refreshes on every `ClipSaved` from the daemon. Reads never start the
    /// daemon (ADR 0006); without it the folder poll still sees changes.
    fn follow_clip_saved(&self) {
        let thread = self.qt_thread();
        std::thread::spawn(move || {
            let result = zbus::block_on(async {
                let conn = zbus::Connection::session().await?;
                watch::watch(&conn, |event| match event {
                    Event::ClipSaved(_) => thread.queue(qobject::ClipLibrary::refresh).is_ok(),
                    _ => true,
                })
                .await
            });
            if let Err(e) = result {
                eprintln!("furikaerukoto-ui: the library does not hear about new clips: {e}");
            }
        });
    }

    fn show(mut self: Pin<&mut Self>, clips: &[ClipInfo]) {
        let view = library_view(clips, today());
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
