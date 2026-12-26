//! "move to trash" (#69): the freedesktop.org Trash specification 1.0, so
//! Dolphin, Nautilus and `gio trash --list` see and restore what the window
//! trashed. Deleting for good is in `clip_ops` (ADR 0030).

use std::ffi::OsString;
use std::fs;
use std::io;
use std::os::unix::fs::{DirBuilderExt as _, MetadataExt as _, OpenOptionsExt as _};
use std::path::{Path, PathBuf};

use furikaerukoto_core::naming::LocalDateTime;

use crate::file_manager::percent_encode;

/// The home trash, `$XDG_DATA_HOME/Trash`, falling back to
/// `$HOME/.local/share` when `XDG_DATA_HOME` is unset, empty or relative.
#[must_use]
pub fn home_trash(xdg_data_home: Option<OsString>, home: Option<OsString>) -> Option<PathBuf> {
    let absolute = |dir: Option<OsString>| dir.map(PathBuf::from).filter(|p| p.is_absolute());
    let base =
        absolute(xdg_data_home).or_else(|| absolute(home).map(|h| h.join(".local/share")))?;
    Some(base.join("Trash"))
}

/// Moves `file` to the trash it belongs in and returns its path there: the
/// home trash if it is on the same file system, else the trash at the top
/// of the file's own file system. `now` is the deletion date, local time.
///
/// # Errors
/// Any I/O error; the file stays where it was then.
pub fn trash_file(file: &Path, home_trash: &Path, now: LocalDateTime) -> io::Result<PathBuf> {
    let device = fs::symlink_metadata(file)?.dev();
    let home_device = home_trash
        .ancestors()
        .find_map(|dir| fs::metadata(dir).ok())
        .map(|m| m.dev());
    let (trash, info_path) = if home_device == Some(device) {
        (home_trash.to_path_buf(), file.to_path_buf())
    } else {
        let top = mount_point(file)?;
        let relative = file
            .strip_prefix(&top)
            .map_err(|_| io::Error::from(io::ErrorKind::InvalidInput))?
            .to_path_buf();
        (
            topdir_trash(&top, fs::metadata("/proc/self")?.uid()),
            relative,
        )
    };
    let (files, info) = (trash.join("files"), trash.join("info"));
    for dir in [&files, &info] {
        fs::DirBuilder::new()
            .recursive(true)
            .mode(0o700)
            .create(dir)?;
    }

    let name = file
        .file_name()
        .ok_or_else(|| io::Error::from(io::ErrorKind::InvalidInput))?;
    let contents = trash_info(&info_path, now);
    for candidate in candidates(Path::new(name)) {
        let info_file = info.join(format!("{}.trashinfo", candidate.display()));
        // The info file is created first and exclusively: it reserves the
        // name (spec, "Contents of a trash directory").
        let mut options = fs::OpenOptions::new();
        options.write(true).create_new(true).mode(0o600);
        match options.open(&info_file) {
            Ok(mut f) => {
                let target = files.join(&candidate);
                let moved = if target.exists() {
                    None
                } else {
                    Some(
                        io::Write::write_all(&mut f, contents.as_bytes())
                            .and_then(|()| fs::rename(file, &target)),
                    )
                };
                match moved {
                    Some(Ok(())) => return Ok(target),
                    Some(Err(e)) => {
                        let _ = fs::remove_file(&info_file);
                        return Err(e);
                    }
                    // A stray file without info: try the next name.
                    None => {
                        let _ = fs::remove_file(&info_file);
                    }
                }
            }
            Err(e) if e.kind() == io::ErrorKind::AlreadyExists => {}
            Err(e) => return Err(e),
        }
    }
    unreachable!("candidates never ends")
}

/// `a.mp4`, `a (2).mp4`, `a (3).mp4`, …
fn candidates(name: &Path) -> impl Iterator<Item = PathBuf> + '_ {
    let stem = name
        .file_stem()
        .unwrap_or(name.as_os_str())
        .to_string_lossy();
    let ext = name
        .extension()
        .map_or_else(String::new, |e| format!(".{}", e.to_string_lossy()));
    std::iter::once(name.to_path_buf())
        .chain((2u32..).map(move |n| PathBuf::from(format!("{stem} ({n}){ext}"))))
}

/// The `.trashinfo` contents for a file at `path` (absolute for the home
/// trash, relative to the top directory otherwise).
fn trash_info(path: &Path, now: LocalDateTime) -> String {
    let LocalDateTime {
        year,
        month,
        day,
        hour,
        minute,
        second,
    } = now;
    format!(
        "[Trash Info]\nPath={}\nDeletionDate={year:04}-{month:02}-{day:02}T{hour:02}:{minute:02}:{second:02}\n",
        percent_encode(path)
    )
}

/// The trash directory to use on the file system mounted at `topdir`:
/// `$topdir/.Trash/$uid` if `$topdir/.Trash` is a sticky directory and not a
/// symbolic link, else `$topdir/.Trash-$uid`.
fn topdir_trash(topdir: &Path, uid: u32) -> PathBuf {
    let shared = topdir.join(".Trash");
    let usable = fs::symlink_metadata(&shared).is_ok_and(|m| m.is_dir() && m.mode() & 0o1000 != 0);
    if usable {
        shared.join(uid.to_string())
    } else {
        topdir.join(format!(".Trash-{uid}"))
    }
}

/// The mount point of the file system `path` is on: its highest ancestor on
/// the same device.
fn mount_point(path: &Path) -> io::Result<PathBuf> {
    let device = fs::symlink_metadata(path)?.dev();
    let mut top = path.to_path_buf();
    for dir in path.ancestors().skip(1) {
        if dir.as_os_str().is_empty() || fs::metadata(dir)?.dev() != device {
            break;
        }
        top = dir.to_path_buf();
    }
    Ok(top)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::os::unix::fs::PermissionsExt as _;
    use std::sync::atomic::{AtomicU32, Ordering};

    /// A fresh directory under the system temp dir, removed on drop.
    struct TempDir(PathBuf);

    impl TempDir {
        fn new() -> Self {
            static NEXT: AtomicU32 = AtomicU32::new(0);
            let n = NEXT.fetch_add(1, Ordering::Relaxed);
            let dir = std::env::temp_dir()
                .join(format!("furikaerukoto-trash-{}-{n}", std::process::id()));
            let _ = fs::remove_dir_all(&dir);
            fs::create_dir_all(&dir).unwrap();
            Self(dir)
        }
    }

    impl Drop for TempDir {
        fn drop(&mut self) {
            let _ = fs::remove_dir_all(&self.0);
        }
    }

    #[allow(clippy::unnecessary_wraps)] // reads like the env values it stands for
    fn os(s: &str) -> Option<OsString> {
        Some(s.into())
    }

    const NOW: LocalDateTime = LocalDateTime {
        year: 2026,
        month: 12,
        day: 14,
        hour: 18,
        minute: 5,
        second: 9,
    };

    fn mode(path: &Path) -> u32 {
        fs::metadata(path).unwrap().permissions().mode() & 0o7777
    }

    #[test]
    fn home_trash_under_xdg_data_home_or_home() {
        assert_eq!(
            home_trash(os("/x/data"), os("/home/d")),
            Some(PathBuf::from("/x/data/Trash"))
        );
        let fallback = Some(PathBuf::from("/home/d/.local/share/Trash"));
        assert_eq!(home_trash(None, os("/home/d")), fallback);
        assert_eq!(home_trash(os(""), os("/home/d")), fallback);
        assert_eq!(home_trash(os("rel"), os("/home/d")), fallback);
        assert_eq!(home_trash(None, None), None);
    }

    #[test]
    fn trash_info_format() {
        assert_eq!(
            trash_info(Path::new("/c/boss fight.mp4"), NOW),
            "[Trash Info]\nPath=/c/boss%20fight.mp4\nDeletionDate=2026-12-14T18:05:09\n"
        );
        assert_eq!(
            trash_info(Path::new("Videos/a.mp4"), NOW),
            "[Trash Info]\nPath=Videos/a.mp4\nDeletionDate=2026-12-14T18:05:09\n"
        );
    }

    #[test]
    fn moves_into_the_home_trash_with_its_info() {
        let dir = TempDir::new();
        let clip = dir.0.join("boss fight.mp4");
        fs::write(&clip, "video").unwrap();
        let trash = dir.0.join("data/Trash");

        let trashed = trash_file(&clip, &trash, NOW).unwrap();

        assert_eq!(trashed, trash.join("files/boss fight.mp4"));
        assert!(!clip.exists());
        assert_eq!(fs::read_to_string(&trashed).unwrap(), "video");
        assert_eq!(
            fs::read_to_string(trash.join("info/boss fight.mp4.trashinfo")).unwrap(),
            trash_info(&clip, NOW)
        );
        assert_eq!(mode(&trash), 0o700);
    }

    #[test]
    fn same_names_get_numbered() {
        let dir = TempDir::new();
        let trash = dir.0.join("Trash");
        for i in 1..=3 {
            let clip = dir.0.join("a.mp4");
            fs::write(&clip, i.to_string()).unwrap();
            trash_file(&clip, &trash, NOW).unwrap();
        }
        let files = |sub| {
            let mut names: Vec<String> = fs::read_dir(trash.join(sub))
                .unwrap()
                .map(|e| e.unwrap().file_name().into_string().unwrap())
                .collect();
            names.sort();
            names
        };
        assert_eq!(files("files"), ["a (2).mp4", "a (3).mp4", "a.mp4"]);
        assert_eq!(
            files("info"),
            [
                "a (2).mp4.trashinfo",
                "a (3).mp4.trashinfo",
                "a.mp4.trashinfo"
            ]
        );
        assert_eq!(
            fs::read_to_string(trash.join("files/a (3).mp4")).unwrap(),
            "3"
        );
    }

    #[test]
    fn a_missing_file_is_an_error_and_leaves_no_info() {
        let dir = TempDir::new();
        let trash = dir.0.join("Trash");
        let e = trash_file(&dir.0.join("gone.mp4"), &trash, NOW).unwrap_err();
        assert_eq!(e.kind(), io::ErrorKind::NotFound);
        assert!(fs::read_dir(trash.join("info")).map_or(true, |mut d| d.next().is_none()));
    }

    #[test]
    fn topdir_trash_prefers_a_sticky_shared_trash() {
        let top = TempDir::new();
        assert_eq!(topdir_trash(&top.0, 1000), top.0.join(".Trash-1000"));

        fs::create_dir(top.0.join(".Trash")).unwrap();
        assert_eq!(
            topdir_trash(&top.0, 1000),
            top.0.join(".Trash-1000"),
            "not sticky: must not be used"
        );
        fs::set_permissions(top.0.join(".Trash"), fs::Permissions::from_mode(0o1777)).unwrap();
        assert_eq!(topdir_trash(&top.0, 1000), top.0.join(".Trash/1000"));
    }

    #[test]
    fn topdir_trash_ignores_a_symlinked_shared_trash() {
        let top = TempDir::new();
        let real = top.0.join("real");
        fs::create_dir(&real).unwrap();
        fs::set_permissions(&real, fs::Permissions::from_mode(0o1777)).unwrap();
        std::os::unix::fs::symlink(&real, top.0.join(".Trash")).unwrap();
        assert_eq!(topdir_trash(&top.0, 1000), top.0.join(".Trash-1000"));
    }

    #[test]
    fn mount_point_is_the_highest_ancestor_on_the_same_device() {
        let dir = TempDir::new();
        let file = dir.0.join("a.mp4");
        fs::write(&file, "").unwrap();
        let top = mount_point(&file).unwrap();
        let dev = fs::metadata(&file).unwrap().dev();
        assert_eq!(fs::metadata(&top).unwrap().dev(), dev);
        assert!(file.starts_with(&top));
        if let Some(parent) = top.parent() {
            assert_ne!(fs::metadata(parent).unwrap().dev(), dev);
        }
    }
}
