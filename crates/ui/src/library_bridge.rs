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

use std::collections::{HashMap, HashSet};
use std::path::Path;
use std::path::PathBuf;
use std::pin::Pin;
use std::sync::mpsc;

use cxx_qt::{CxxQtType, Threading};

use cxx_qt_lib::{QList, QMap, QMapPair_QString_QVariant, QString, QUrl, QVariant};

use furikaerukoto_core::config::Config;
use furikaerukoto_core::locations::{config_path, load, resolve_clip_dir};

use crate::clip_ops::{delete_clip, rename_clip};
use crate::demo::{Mode, sample_clips};
use crate::file_manager;
use crate::library::{ClipCard, ClipInfo, DayGroup, clip_in_next_row, column_of, library_view};
use crate::model::Event;
use crate::scan::{Scan, scan, watch_target};
use crate::thumbs::{self, cache_file, frame_at_ms, prune};
use crate::time::{local_time, local_time_now, today};
use crate::trash::{home_trash, trash_file};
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
        #[qproperty(QString, action_error, READ, NOTIFY)]
        type ClipLibrary = super::ClipLibraryRust;

        /// Reads the clips again (and the date, for the headings).
        #[qinvokable]
        fn refresh(self: Pin<&mut ClipLibrary>);

        /// The column of the clip in a grid of `columns`; -1 if it is not
        /// listed.
        #[qinvokable]
        fn column_of(self: &ClipLibrary, path: &QString, columns: i32) -> i32;

        /// The clip Up or Down selects from the one at `path`: in `column`
        /// of the next row, or that row's last. Empty without clips.
        #[qinvokable]
        fn clip_in_next_row(
            self: &ClipLibrary,
            path: &QString,
            columns: i32,
            column: i32,
            down: bool,
        ) -> QString;

        /// Opens the clip in the default player.
        #[qinvokable]
        fn open_external(self: &ClipLibrary, path: &QString);

        /// Puts the file on the clipboard.
        #[qinvokable]
        fn copy_file(self: &ClipLibrary, path: &QString);

        /// Shows the file in the file manager.
        #[qinvokable]
        fn show_in_folder(self: &ClipLibrary, path: &QString);

        /// Renames the clip to `name` (its file name, ADR 0008). Returns the
        /// new path, or an empty string and sets `actionError`.
        #[qinvokable]
        fn rename(self: Pin<&mut ClipLibrary>, path: &QString, name: &QString) -> QString;

        /// Moves the clip to the trash. `false` and `actionError` on failure.
        #[qinvokable]
        fn trash(self: Pin<&mut ClipLibrary>, path: &QString) -> bool;

        /// Deletes the clip for good; the user has confirmed it (ADR 0030).
        /// `false` and `actionError` on failure.
        #[qinvokable]
        fn delete_forever(self: Pin<&mut ClipLibrary>, path: &QString) -> bool;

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

        include!("furikaerukoto-ui/cpp/desktop.h");
        /// Opens a local file or folder in its default application.
        fn open_local_file(path: &QString) -> bool;
        /// Puts a local file on the clipboard as `text/uri-list`.
        fn copy_file_to_clipboard(path: &QString);
    }

    impl cxx_qt::Threading for ClipLibrary {}
    impl cxx_qt::Initialize for ClipLibrary {}
}

/// Backing data of [`qobject::ClipLibrary`].
#[derive(Default)]
pub struct ClipLibraryRust {
    groups: QVariant,
    count: i32,
    action_error: QString,
    /// Counts refreshes, so a slow scan never overwrites a newer one.
    generation: u64,
    /// The clips shown.
    clips: Vec<ClipInfo>,
    /// The same clips by day, as published in `groups`.
    days: Vec<DayGroup>,
    /// Clip path → its finished thumbnail.
    thumbnails: HashMap<String, PathBuf>,
    /// Thumbnails already handed to the thumbnailer (made or failed): each
    /// is tried once per run.
    requested: HashSet<PathBuf>,
    /// Queue of the thumbnail thread.
    jobs: Option<mpsc::Sender<ThumbJob>>,
}

/// One thumbnail to make.
struct ThumbJob {
    clip: String,
    at_ms: u64,
    out: PathBuf,
}

/// What a scan found: the clips, each clip's thumbnail file (if there is a
/// cache), and whether that file is already there.
struct Scanned {
    clips: Vec<ClipInfo>,
    thumbnails: Vec<Option<PathBuf>>,
    ready: Vec<bool>,
}

impl cxx_qt::Initialize for qobject::ClipLibrary {
    fn initialize(mut self: Pin<&mut Self>) {
        if !Mode::current().demo {
            self.follow_clip_saved();
            self.as_mut().start_thumbnailer();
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
            self.as_mut().rust_mut().clips = sample_clips(today, "~/Videos/Clips");
            self.render();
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
        let cache = thumbs::cache_dir(std::env::var_os("XDG_CACHE_HOME"), std::env::var_os("HOME"));
        std::thread::spawn(move || {
            let scanned = scan_with_thumbnails(folder.as_deref(), cache.as_deref());
            // Fails only if the window is gone.
            let _ = thread.queue(move |obj| obj.scanned(generation, scanned));
        });
    }

    /// A scan finished; shown unless a newer one was started meanwhile.
    /// Missing thumbnails go to the thumbnail thread.
    fn scanned(mut self: Pin<&mut Self>, generation: u64, scanned: Scanned) {
        if generation != self.rust().generation {
            return;
        }
        let mut ready = HashMap::new();
        let mut jobs = Vec::new();
        for ((clip, thumbnail), is_ready) in scanned
            .clips
            .iter()
            .zip(scanned.thumbnails)
            .zip(scanned.ready)
        {
            let Some(thumbnail) = thumbnail else { continue };
            if is_ready {
                ready.insert(clip.path.clone(), thumbnail);
            } else if self.as_mut().rust_mut().requested.insert(thumbnail.clone()) {
                jobs.push(ThumbJob {
                    clip: clip.path.clone(),
                    at_ms: frame_at_ms(clip.duration_ms),
                    out: thumbnail,
                });
            }
        }
        if let Some(sender) = &self.rust().jobs {
            for job in jobs {
                let _ = sender.send(job);
            }
        }
        let mut rust = self.as_mut().rust_mut();
        rust.clips = scanned.clips;
        rust.thumbnails = ready;
        self.render();
    }

    /// Makes thumbnails one after another on its own thread (one `GStreamer`
    /// pipeline at a time) and reports each finished one.
    fn start_thumbnailer(mut self: Pin<&mut Self>) {
        let (sender, jobs) = mpsc::channel::<ThumbJob>();
        self.as_mut().rust_mut().jobs = Some(sender);
        let thread = self.qt_thread();
        std::thread::spawn(move || {
            for job in jobs {
                if !job.out.exists()
                    && let Err(e) = thumbs::generate(Path::new(&job.clip), job.at_ms, &job.out)
                {
                    eprintln!("furikaerukoto-ui: no thumbnail: {e}");
                    continue;
                }
                let ThumbJob { clip, out, .. } = job;
                if thread
                    .queue(move |obj| obj.thumbnail_ready(clip, out))
                    .is_err()
                {
                    return; // the window is gone
                }
            }
        });
    }

    /// A thumbnail is ready; shown if its clip is still listed.
    fn thumbnail_ready(mut self: Pin<&mut Self>, clip: String, out: PathBuf) {
        if self.rust().clips.iter().any(|c| c.path == clip) {
            self.as_mut().rust_mut().thumbnails.insert(clip, out);
            self.render();
        }
    }

    /// Refreshes on every `ClipSaved` from the daemon. Reads never start the
    /// daemon (ADR 0006); without it the folder watcher still sees changes.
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

    /// Publishes the clips and thumbnails held to QML.
    fn render(mut self: Pin<&mut Self>) {
        let days = library_view(&self.rust().clips, today());
        let count = i32::try_from(self.rust().clips.len()).unwrap_or(i32::MAX);
        let groups = groups_variant(&days, &self.rust().thumbnails);
        self.as_mut().rust_mut().days = days;
        self.as_mut().rust_mut().groups = groups;
        self.as_mut().groups_changed();
        if self.rust().count != count {
            self.as_mut().rust_mut().count = count;
            self.as_mut().count_changed();
        }
    }

    fn column_of(&self, path: &QString, columns: i32) -> i32 {
        let columns = usize::try_from(columns).unwrap_or(0);
        column_of(&self.rust().days, columns, &path.to_string())
            .and_then(|column| i32::try_from(column).ok())
            .unwrap_or(-1)
    }

    fn clip_in_next_row(&self, path: &QString, columns: i32, column: i32, down: bool) -> QString {
        let columns = usize::try_from(columns).unwrap_or(0);
        let column = usize::try_from(column).unwrap_or(0);
        clip_in_next_row(&self.rust().days, columns, &path.to_string(), column, down)
            .map_or_else(QString::default, QString::from)
    }

    /// Opens the clip in the default player (ADR 0027).
    #[allow(clippy::unused_self)]
    fn open_external(&self, path: &QString) {
        if !qobject::open_local_file(path) {
            eprintln!("furikaerukoto-ui: no application opened {path}");
        }
    }

    #[allow(clippy::unused_self)]
    fn copy_file(&self, path: &QString) {
        qobject::copy_file_to_clipboard(path);
    }

    /// Shows the clip selected in the file manager; if none offers
    /// `FileManager1`, opens its folder instead.
    fn show_in_folder(&self, path: &QString) {
        let clip = PathBuf::from(path.to_string());
        let thread = self.qt_thread();
        std::thread::spawn(move || {
            let shown = zbus::block_on(async {
                let conn = zbus::Connection::session().await?;
                file_manager::show_item(&conn, &clip).await
            });
            if let Err(e) = shown {
                eprintln!("furikaerukoto-ui: no file manager answered ({e}); opening the folder");
                let folder = clip.parent().map(|p| p.to_string_lossy().into_owned());
                let _ = thread.queue(move |_| {
                    if let Some(folder) = folder {
                        qobject::open_local_file(&QString::from(folder.as_str()));
                    }
                });
            }
        });
    }

    fn rename(mut self: Pin<&mut Self>, path: &QString, name: &QString) -> QString {
        let result = rename_clip(Path::new(&path.to_string()), &name.to_string());
        match result {
            Ok(renamed) => {
                self.as_mut().set_action_error("");
                self.refresh();
                QString::from(renamed.to_string_lossy().as_ref())
            }
            Err(e) => {
                self.set_action_error(&format!("cannot rename: {e}"));
                QString::default()
            }
        }
    }

    fn trash(mut self: Pin<&mut Self>, path: &QString) -> bool {
        let result = home_trash(std::env::var_os("XDG_DATA_HOME"), std::env::var_os("HOME"))
            .ok_or_else(|| "cannot find the trash: HOME is unset".to_owned())
            .and_then(|trash| {
                trash_file(Path::new(&path.to_string()), &trash, local_time_now())
                    .map_err(|e| e.to_string())
            });
        match result {
            Ok(_) => {
                self.as_mut().set_action_error("");
                self.refresh();
                true
            }
            Err(e) => {
                self.set_action_error(&format!("cannot move to the trash: {e}"));
                false
            }
        }
    }

    fn delete_forever(mut self: Pin<&mut Self>, path: &QString) -> bool {
        match delete_clip(Path::new(&path.to_string())) {
            Ok(()) => {
                self.as_mut().set_action_error("");
                self.refresh();
                true
            }
            Err(e) => {
                self.set_action_error(&format!("cannot delete: {e}"));
                false
            }
        }
    }

    fn set_action_error(mut self: Pin<&mut Self>, message: &str) {
        let message = QString::from(message);
        if self.rust().action_error != message {
            self.as_mut().rust_mut().action_error = message;
            self.as_mut().action_error_changed();
        }
    }

    #[allow(clippy::unused_self)]
    fn trim(&self, path: &QString) {
        not_yet("trim", path);
    }
}

fn not_yet(action: &str, path: &QString) {
    eprintln!("furikaerukoto-ui: {action} is not implemented yet (#69, #21): {path}");
}

/// Not `QHash`: QML in Qt 6.8 (Debian 13) cannot read a `QVariantHash`.
type Map = QMap<QMapPair_QString_QVariant>;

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

fn texts(all: &[String]) -> QVariant {
    let mut list = QList::<QVariant>::default();
    for s in all {
        list.append(text(s));
    }
    QVariant::from(&list)
}

fn card_variant(c: &ClipCard, thumbnails: &HashMap<String, PathBuf>) -> QVariant {
    let thumbnail = thumbnails
        .get(&c.path)
        .and_then(|p| p.to_str())
        .map_or_else(QUrl::default, |p| QUrl::from_local_file(&QString::from(p)));
    map(&[
        ("thumbnail", QVariant::from(&thumbnail)),
        ("path", text(&c.path)),
        ("name", text(&c.name)),
        ("named", QVariant::from(&c.named)),
        ("length", text(&c.length)),
        ("time", text(&c.time)),
        ("saved", text(&c.saved)),
        ("size", text(&c.size)),
        ("video", text(&c.video)),
        ("audio", text(&c.audio)),
        ("tracks", texts(&c.tracks)),
    ])
}

/// `[{heading, subtitle, clips: [{path, name, …}]}]` for QML.
fn groups_variant(groups: &[DayGroup], thumbnails: &HashMap<String, PathBuf>) -> QVariant {
    let mut list = QList::<QVariant>::default();
    for g in groups {
        let mut clips = QList::<QVariant>::default();
        for c in &g.clips {
            clips.append(card_variant(c, thumbnails));
        }
        list.append(map(&[
            ("heading", text(&g.heading)),
            ("subtitle", text(&g.subtitle)),
            ("clips", QVariant::from(&clips)),
        ]));
    }
    QVariant::from(&list)
}

/// Scans `folder` and finds each clip's thumbnail file in `cache`. After a
/// complete scan, thumbnails of clips that are gone are removed.
fn scan_with_thumbnails(folder: Option<&Path>, cache: Option<&Path>) -> Scanned {
    let scan = folder.and_then(|dir| {
        scan(dir, &local_time)
            .map_err(|e| eprintln!("furikaerukoto-ui: cannot read {}: {e}", dir.display()))
            .ok()
    });
    // A skipped clip may still be there and needs its thumbnail.
    let complete = scan.as_ref().is_some_and(|s| s.skipped.is_empty());
    let Scan { clips, skipped } = scan.unwrap_or_default();
    for reason in &skipped {
        eprintln!("furikaerukoto-ui: skipped an entry of the clip folder: {reason}");
    }
    let thumbnails: Vec<Option<PathBuf>> = clips
        .iter()
        .map(|c| cache.and_then(|cache| cache_file(cache, Path::new(&c.path))))
        .collect();
    if complete && let Some(cache) = cache {
        prune(cache, &thumbnails.iter().flatten().cloned().collect());
    }
    let ready = thumbnails
        .iter()
        .map(|t| t.as_ref().is_some_and(|t| t.exists()))
        .collect();
    Scanned {
        clips,
        thumbnails,
        ready,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;

    #[test]
    fn an_incomplete_scan_removes_no_thumbnails() {
        let dir =
            std::env::temp_dir().join(format!("furikaerukoto-library-{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        let (folder, cache) = (dir.join("Clips"), dir.join("cache"));
        fs::create_dir_all(&folder).unwrap();
        fs::create_dir_all(&cache).unwrap();
        let thumbnail = cache.join("0123456789abcdef.jpg");
        fs::write(&thumbnail, "").unwrap();
        let looped = folder.join("loop.mp4");
        std::os::unix::fs::symlink(&looped, &looped).unwrap();

        scan_with_thumbnails(Some(&folder), Some(&cache));
        let kept = thumbnail.exists();
        fs::remove_file(&looped).unwrap();
        scan_with_thumbnails(Some(&folder), Some(&cache));
        let removed = !thumbnail.exists();

        let _ = fs::remove_dir_all(&dir);
        assert!(kept, "the skipped clip may be the thumbnail's");
        assert!(removed, "the clip is gone");
    }
}
