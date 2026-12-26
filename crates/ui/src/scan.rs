//! Reads the clip folder into [`ClipInfo`]s (#69, ADR 0009). Only visible
//! `*.mp4` files are clips; the daemon's half-written `.saving-*` files and
//! every other dot file are skipped.

use std::fs;
use std::io;
use std::path::{Path, PathBuf};
use std::time::UNIX_EPOCH;

use furikaerukoto_core::mp4;
use furikaerukoto_core::naming::LocalDateTime;

use crate::library::{ClipInfo, VideoInfo};

/// What [`scan`] found.
#[derive(Debug, Default, PartialEq, Eq)]
pub struct Scan {
    /// The clips, in no particular order.
    pub clips: Vec<ClipInfo>,
    /// Why entries were skipped, one message each: there may be more clips.
    pub skipped: Vec<String>,
}

/// The clips in `dir`. A missing folder has no clips
/// (the daemon creates it with the first save). `local` turns Unix seconds
/// into local time.
///
/// The save time is the MP4's creation time, which survives copies and
/// renames; files without one use their modification time. A file that is
/// not a readable MP4 is still listed, with length 0 and no streams, so it
/// can be played or deleted. An entry that cannot be read at all is skipped.
///
/// # Errors
/// Any error listing `dir` other than its absence.
pub fn scan(dir: &Path, local: &dyn Fn(i64) -> Option<LocalDateTime>) -> io::Result<Scan> {
    let entries = match fs::read_dir(dir) {
        Ok(entries) => entries,
        Err(e) if e.kind() == io::ErrorKind::NotFound => return Ok(Scan::default()),
        Err(e) => return Err(e),
    };
    Ok(read_entries(entries.map(|e| e.map(|e| e.path())), local))
}

fn read_entries(
    entries: impl Iterator<Item = io::Result<PathBuf>>,
    local: &dyn Fn(i64) -> Option<LocalDateTime>,
) -> Scan {
    let mut scan = Scan::default();
    for entry in entries {
        let path = match entry {
            Ok(path) => path,
            Err(e) => {
                scan.skipped.push(e.to_string());
                continue;
            }
        };
        if !is_clip_name(&path) {
            continue;
        }
        match read_clip(&path, local) {
            Ok(clip) => scan.clips.extend(clip),
            Err(e) => scan.skipped.push(format!("{}: {e}", path.display())),
        }
    }
    scan
}

/// A visible file name ending in `.mp4` (any case), valid UTF-8: QML and the
/// actions pass paths as strings.
fn is_clip_name(path: &Path) -> bool {
    let Some(name) = path.file_name().and_then(|n| n.to_str()) else {
        return false;
    };
    !name.starts_with('.')
        && path
            .extension()
            .is_some_and(|ext| ext.eq_ignore_ascii_case("mp4"))
        && path.to_str().is_some()
}

/// One clip, or `None` if it is not a regular file (or vanished meanwhile).
fn read_clip(
    path: &Path,
    local: &dyn Fn(i64) -> Option<LocalDateTime>,
) -> io::Result<Option<ClipInfo>> {
    match fs::metadata(path) {
        Ok(meta) if meta.is_file() => Ok(clip_info(path, &meta, local)),
        Ok(_) => Ok(None),
        Err(e) if e.kind() == io::ErrorKind::NotFound => Ok(None),
        Err(e) => Err(e),
    }
}

/// `None` if no local time can be told for the clip.
fn clip_info(
    path: &Path,
    meta: &fs::Metadata,
    local: &dyn Fn(i64) -> Option<LocalDateTime>,
) -> Option<ClipInfo> {
    let mtime = meta
        .modified()
        .ok()
        .and_then(|t| t.duration_since(UNIX_EPOCH).ok())
        .and_then(|d| i64::try_from(d.as_secs()).ok());
    let info = fs::File::open(path)
        .ok()
        .and_then(|mut file| mp4::read_info(&mut file).ok());
    let created = info.as_ref().and_then(|i| i.created_unix);
    let saved = created.and_then(local).or_else(|| mtime.and_then(local))?;
    let (duration_ms, video, audio_tracks) = match info {
        Some(i) => (
            i.duration_ms,
            i.video.map(|v| VideoInfo {
                codec: v.codec,
                height: v.height,
                fps: v.fps,
            }),
            i.audio_titles,
        ),
        None => (0, None, Vec::new()),
    };
    Some(ClipInfo {
        path: path.to_str()?.to_owned(),
        saved,
        duration_ms,
        size_bytes: meta.len(),
        video,
        audio_tracks,
    })
}

/// A just-saved clip's length and size, for the save popup (#70). Either is
/// `None` if it cannot be read.
#[must_use]
pub fn clip_facts(path: &Path) -> (Option<u64>, Option<u64>) {
    let size = fs::metadata(path).ok().map(|m| m.len());
    let duration = fs::File::open(path)
        .ok()
        .and_then(|mut file| mp4::read_info(&mut file).ok())
        .map(|i| i.duration_ms);
    (duration, size)
}

/// The directory to watch for `dir`: itself if it exists, else its nearest
/// existing ancestor, so the window notices when the daemon creates it with
/// the first save. `None` if no ancestor is a directory.
#[must_use]
pub fn watch_target(dir: &Path) -> Option<PathBuf> {
    if !dir.is_absolute() {
        return None;
    }
    dir.ancestors().find(|d| d.is_dir()).map(Path::to_path_buf)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::atomic::{AtomicU32, Ordering};
    use std::time::{Duration, SystemTime};

    /// A fresh directory under the system temp dir, removed on drop.
    struct TempDir(std::path::PathBuf);

    impl TempDir {
        fn new() -> Self {
            static NEXT: AtomicU32 = AtomicU32::new(0);
            let n = NEXT.fetch_add(1, Ordering::Relaxed);
            let dir =
                std::env::temp_dir().join(format!("furikaerukoto-scan-{}-{n}", std::process::id()));
            let _ = fs::remove_dir_all(&dir);
            fs::create_dir_all(&dir).unwrap();
            Self(dir)
        }

        fn write(&self, name: &str, bytes: &[u8], mtime_unix: u64) -> String {
            let path = self.0.join(name);
            fs::write(&path, bytes).unwrap();
            let file = fs::File::options().write(true).open(&path).unwrap();
            file.set_modified(SystemTime::UNIX_EPOCH + Duration::from_secs(mtime_unix))
                .unwrap();
            path.to_str().unwrap().to_owned()
        }
    }

    impl Drop for TempDir {
        fn drop(&mut self) {
            let _ = fs::remove_dir_all(&self.0);
        }
    }

    fn bx(kind: &[u8], body: &[u8]) -> Vec<u8> {
        let size = u32::try_from(8 + body.len()).unwrap();
        [&size.to_be_bytes()[..], kind, body].concat()
    }

    /// An MP4 with only `ftyp`, `mdat` and `moov/mvhd` (version 0).
    fn mp4(created_unix: u64, duration_ms: u32) -> Vec<u8> {
        let created = if created_unix == 0 {
            0
        } else {
            u32::try_from(created_unix + 2_082_844_800).unwrap()
        };
        let mut mvhd = vec![0; 4];
        mvhd.extend(created.to_be_bytes());
        mvhd.extend(created.to_be_bytes());
        mvhd.extend(1000u32.to_be_bytes());
        mvhd.extend(duration_ms.to_be_bytes());
        mvhd.extend([0; 80]);
        [
            bx(b"ftyp", b"isom"),
            bx(b"mdat", &[0; 100]),
            bx(b"moov", &bx(b"mvhd", &mvhd)),
        ]
        .concat()
    }

    /// Unix seconds as a fake local time: day = days since the epoch + 1,
    /// second = seconds of the day / 1000, so tests can tell sources apart.
    #[allow(clippy::unnecessary_wraps)] // matches `scan`'s parameter
    fn fake_local(unix: i64) -> Option<LocalDateTime> {
        Some(LocalDateTime {
            year: 2026,
            month: 1,
            day: u8::try_from(unix / 86_400 + 1).unwrap(),
            hour: 0,
            minute: 0,
            second: u8::try_from(unix % 86_400 / 1000).unwrap(),
        })
    }

    fn scan_sorted(dir: &Path) -> Vec<ClipInfo> {
        let Scan { mut clips, skipped } = scan(dir, &fake_local).unwrap();
        assert_eq!(skipped, Vec::<String>::new());
        clips.sort_by(|a, b| a.path.cmp(&b.path));
        clips
    }

    const DAY: u64 = 86_400;

    #[test]
    fn facts_of_a_saved_clip() {
        let dir = TempDir::new();
        let bytes = mp4(5 * DAY, 30_500);
        let path = dir.write("a.mp4", &bytes, 0);
        assert_eq!(
            clip_facts(Path::new(&path)),
            (Some(30_500), Some(bytes.len() as u64))
        );
    }

    #[test]
    fn facts_of_an_unreadable_or_missing_clip() {
        let dir = TempDir::new();
        let path = dir.write("broken.mp4", b"not an mp4", 0);
        assert_eq!(clip_facts(Path::new(&path)), (None, Some(10)));
        assert_eq!(clip_facts(&dir.0.join("gone.mp4")), (None, None));
    }

    #[test]
    fn missing_folder_has_no_clips() {
        let dir = TempDir::new();
        assert_eq!(
            scan(&dir.0.join("Clips"), &fake_local).unwrap(),
            Scan::default()
        );
    }

    #[test]
    fn an_unreadable_entry_does_not_hide_the_other_clips() {
        let dir = TempDir::new();
        let a = dir.write("a.mp4", &mp4(DAY, 1000), DAY);
        let b = dir.write("b.mp4", &mp4(DAY, 1000), DAY);
        let entries = [
            Ok(PathBuf::from(&a)),
            Err(io::Error::other("bad sector")),
            Ok(PathBuf::from(&b)),
        ];
        let scan = read_entries(entries.into_iter(), &fake_local);
        let paths: Vec<String> = scan.clips.into_iter().map(|c| c.path).collect();
        assert_eq!(paths, [a, b]);
        assert_eq!(scan.skipped, ["bad sector"]);
    }

    #[test]
    fn a_clip_that_cannot_be_looked_at_is_skipped_with_its_name() {
        let dir = TempDir::new();
        let a = dir.write("a.mp4", &mp4(DAY, 1000), DAY);
        // A link to itself: looking at it fails, for root too.
        let looped = dir.0.join("loop.mp4");
        std::os::unix::fs::symlink(&looped, &looped).unwrap();
        // Dangling, as if the clip had just been deleted: nothing to report.
        std::os::unix::fs::symlink(dir.0.join("gone"), dir.0.join("gone.mp4")).unwrap();
        let scan = scan(&dir.0, &fake_local).unwrap();
        let paths: Vec<String> = scan.clips.into_iter().map(|c| c.path).collect();
        assert_eq!(paths, [a]);
        assert_eq!(scan.skipped.len(), 1);
        assert!(scan.skipped[0].starts_with(looped.to_str().unwrap()));
    }

    #[test]
    fn only_visible_mp4_files_are_clips() {
        let dir = TempDir::new();
        let a = dir.write("Clip_2026-01-02_00-00-00.mp4", &mp4(DAY, 1000), DAY);
        let b = dir.write("boss fight.MP4", &mp4(DAY, 1000), DAY);
        dir.write(".saving-123.mp4", &mp4(DAY, 1000), DAY);
        dir.write(".hidden.mp4", &mp4(DAY, 1000), DAY);
        dir.write("notes.txt", b"hi", DAY);
        dir.write("mp4", b"no extension", DAY);
        fs::create_dir(dir.0.join("folder.mp4")).unwrap();
        let paths: Vec<String> = scan_sorted(&dir.0).into_iter().map(|c| c.path).collect();
        assert_eq!(paths, [a, b]);
    }

    #[test]
    fn reads_metadata_and_size() {
        let dir = TempDir::new();
        let bytes = mp4(2 * DAY + 5000, 30_500);
        let path = dir.write("a.mp4", &bytes, 9 * DAY);
        assert_eq!(
            scan_sorted(&dir.0),
            [ClipInfo {
                path,
                saved: fake_local(i64::try_from(2 * DAY + 5000).unwrap()).unwrap(),
                duration_ms: 30_500,
                size_bytes: u64::try_from(bytes.len()).unwrap(),
                video: None,
                audio_tracks: Vec::new(),
            }]
        );
    }

    #[test]
    fn modification_time_without_a_creation_time() {
        let dir = TempDir::new();
        dir.write("a.mp4", &mp4(0, 1000), 4 * DAY + 7000);
        let clips = scan_sorted(&dir.0);
        assert_eq!(
            clips[0].saved,
            fake_local(i64::try_from(4 * DAY + 7000).unwrap()).unwrap()
        );
    }

    #[test]
    fn unreadable_mp4_is_listed_without_streams() {
        let dir = TempDir::new();
        let path = dir.write("broken.mp4", b"not an mp4", 3 * DAY);
        assert_eq!(
            scan_sorted(&dir.0),
            [ClipInfo {
                path,
                saved: fake_local(i64::try_from(3 * DAY).unwrap()).unwrap(),
                duration_ms: 0,
                size_bytes: 10,
                video: None::<VideoInfo>,
                audio_tracks: Vec::new(),
            }]
        );
    }

    #[test]
    fn watches_the_folder_or_its_nearest_existing_ancestor() {
        let dir = TempDir::new();
        assert_eq!(watch_target(&dir.0), Some(dir.0.clone()));
        assert_eq!(
            watch_target(&dir.0.join("Videos/Clips")),
            Some(dir.0.clone())
        );
        fs::create_dir(dir.0.join("Videos")).unwrap();
        assert_eq!(
            watch_target(&dir.0.join("Videos/Clips")),
            Some(dir.0.join("Videos"))
        );
        // A file where a directory should be is skipped over.
        fs::write(dir.0.join("file"), "").unwrap();
        assert_eq!(watch_target(&dir.0.join("file/Clips")), Some(dir.0.clone()));
        assert_eq!(watch_target(Path::new("relative/Clips")), None);
    }

    #[test]
    fn a_file_in_place_of_the_folder_is_an_error() {
        let dir = TempDir::new();
        dir.write("Clips", b"", DAY);
        assert!(scan(&dir.0.join("Clips"), &fake_local).is_err());
    }
}
