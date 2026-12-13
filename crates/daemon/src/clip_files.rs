//! Where clips go and under which name (#15): the I/O around
//! `furikaerukoto_core::naming` and `furikaerukoto_core::user_dirs`.
//!
//! Save path (ADR 0003): [`prepare_clip_dir`], then the remux writes a
//! temporary file inside that directory, then [`publish_clip`] gives it its
//! final name without ever overwriting an existing file.

use std::fs;
use std::io;
use std::path::{Path, PathBuf};

use furikaerukoto_core::naming::{self, LocalDateTime};
use furikaerukoto_core::user_dirs;

/// The current local time, from the system time zone.
#[must_use]
pub fn local_now() -> LocalDateTime {
    let now = jiff::ZonedDateTime::now();
    // jiff's civil fields are never negative.
    LocalDateTime {
        year: now.year(),
        month: now.month().unsigned_abs(),
        day: now.day().unsigned_abs(),
        hour: now.hour().unsigned_abs(),
        minute: now.minute().unsigned_abs(),
        second: now.second().unsigned_abs(),
    }
}

/// The clip directory: `configured` if given, else `$XDG_VIDEOS_DIR/Clips`
/// with `~/Videos/Clips` as fallback. Reads `HOME`, `XDG_CONFIG_HOME` and
/// `user-dirs.dirs`.
///
/// # Errors
/// `NotFound` if nothing is configured and `HOME` is unset or not absolute.
pub fn resolve_clip_dir(configured: Option<&Path>) -> io::Result<PathBuf> {
    resolve_clip_dir_in(
        configured,
        std::env::var_os("HOME").map(PathBuf::from),
        std::env::var_os("XDG_CONFIG_HOME").map(PathBuf::from),
    )
}

/// [`resolve_clip_dir`] with the environment passed in.
fn resolve_clip_dir_in(
    configured: Option<&Path>,
    home: Option<PathBuf>,
    config_home: Option<PathBuf>,
) -> io::Result<PathBuf> {
    if let Some(dir) = configured {
        return Ok(dir.to_path_buf());
    }
    let home = home
        .filter(|h| h.is_absolute())
        .ok_or_else(|| io::Error::new(io::ErrorKind::NotFound, "HOME is unset or not absolute"))?;
    // XDG base dir spec: relative values are invalid and ignored.
    let config_home = config_home
        .filter(|c| c.is_absolute())
        .unwrap_or_else(|| home.join(".config"));
    // A missing or unreadable file means "not set", as in xdg-user-dirs.
    let videos = fs::read_to_string(config_home.join("user-dirs.dirs"))
        .ok()
        .and_then(|contents| user_dirs::parse_videos_dir(&contents, &home));
    Ok(user_dirs::default_clip_dir(videos, &home))
}

/// Creates the clip directory and its parents if missing.
///
/// # Errors
/// Any error from creating the directory, e.g. a file in its place.
pub fn prepare_clip_dir(dir: &Path) -> io::Result<()> {
    fs::create_dir_all(dir)
}

/// Moves the finished `temp` file (inside `dir`) to the first free clip name
/// for `time` and returns the final path. Never overwrites a file.
///
/// # Errors
/// Any I/O error other than a taken name; `temp` is left in place then.
pub fn publish_clip(temp: &Path, dir: &Path, time: LocalDateTime) -> io::Result<PathBuf> {
    for name in naming::clip_file_names(time) {
        let target = dir.join(name);
        // link(2) fails atomically if the name exists, so concurrent saves
        // cannot take the same name.
        match fs::hard_link(temp, &target) {
            Ok(()) => {
                fs::remove_file(temp)?;
                return Ok(target);
            }
            Err(e) if e.kind() == io::ErrorKind::AlreadyExists => {}
            // No hard links (FAT/exFAT: EPERM, others: EOPNOTSUPP). A real
            // permission problem fails the rename too.
            Err(e)
                if matches!(
                    e.kind(),
                    io::ErrorKind::PermissionDenied | io::ErrorKind::Unsupported
                ) =>
            {
                if rename_if_free(temp, &target)? {
                    return Ok(target);
                }
            }
            Err(e) => return Err(e),
        }
    }
    unreachable!("clip_file_names never ends")
}

/// Fallback without hard links: renames `temp` to `target` unless something
/// (even a dangling symlink) has that name. Check and rename are not atomic;
/// the daemon serialises saves, so only another program can race it.
fn rename_if_free(temp: &Path, target: &Path) -> io::Result<bool> {
    match fs::symlink_metadata(target) {
        Ok(_) => Ok(false),
        Err(e) if e.kind() == io::ErrorKind::NotFound => {
            fs::rename(temp, target)?;
            Ok(true)
        }
        Err(e) => Err(e),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::atomic::{AtomicU32, Ordering};

    /// A fresh, empty directory under the system temp dir, removed on drop.
    struct TestDir(PathBuf);

    impl TestDir {
        fn new() -> Self {
            static NEXT: AtomicU32 = AtomicU32::new(0);
            let n = NEXT.fetch_add(1, Ordering::Relaxed);
            let path = std::env::temp_dir().join(format!(
                "furikaerukoto-clip-files-{}-{n}",
                std::process::id()
            ));
            let _ = fs::remove_dir_all(&path);
            fs::create_dir_all(&path).unwrap();
            Self(path)
        }
    }

    impl Drop for TestDir {
        fn drop(&mut self) {
            let _ = fs::remove_dir_all(&self.0);
        }
    }

    const TIME: LocalDateTime = LocalDateTime {
        year: 2026,
        month: 12,
        day: 13,
        hour: 14,
        minute: 5,
        second: 9,
    };

    fn write_temp(dir: &Path, contents: &str) -> PathBuf {
        let temp = dir.join(".clip.part");
        fs::write(&temp, contents).unwrap();
        temp
    }

    #[test]
    fn local_now_is_a_plausible_time() {
        let now = local_now();
        assert!(now.year >= 2026);
        assert!((1..=12).contains(&now.month));
        assert!((1..=31).contains(&now.day));
        assert!(now.hour < 24 && now.minute < 60 && now.second < 60);
    }

    #[test]
    fn configured_dir_is_used_verbatim() {
        let dir = resolve_clip_dir_in(Some(Path::new("/srv/clips")), None, None).unwrap();
        assert_eq!(dir, PathBuf::from("/srv/clips"));
    }

    #[test]
    fn videos_dir_from_user_dirs_file() {
        let config = TestDir::new();
        fs::write(
            config.0.join("user-dirs.dirs"),
            "XDG_VIDEOS_DIR=\"$HOME/Filme\"\n",
        )
        .unwrap();
        let dir =
            resolve_clip_dir_in(None, Some("/home/d".into()), Some(config.0.clone())).unwrap();
        assert_eq!(dir, PathBuf::from("/home/d/Filme/Clips"));
    }

    #[test]
    fn config_home_defaults_to_dot_config() {
        let home = TestDir::new();
        fs::create_dir(home.0.join(".config")).unwrap();
        fs::write(
            home.0.join(".config/user-dirs.dirs"),
            "XDG_VIDEOS_DIR=\"/mnt/v\"\n",
        )
        .unwrap();
        let dir = resolve_clip_dir_in(None, Some(home.0.clone()), None).unwrap();
        assert_eq!(dir, PathBuf::from("/mnt/v/Clips"));
    }

    #[test]
    fn relative_config_home_is_ignored() {
        let home = TestDir::new();
        let dir = resolve_clip_dir_in(None, Some(home.0.clone()), Some("rel".into())).unwrap();
        assert_eq!(dir, home.0.join("Videos/Clips"));
    }

    #[test]
    fn missing_user_dirs_file_falls_back_to_home_videos() {
        let home = TestDir::new();
        let dir = resolve_clip_dir_in(None, Some(home.0.clone()), None).unwrap();
        assert_eq!(dir, home.0.join("Videos/Clips"));
    }

    #[test]
    fn missing_or_relative_home_is_an_error() {
        for home in [None, Some(PathBuf::new()), Some(PathBuf::from("rel"))] {
            let err = resolve_clip_dir_in(None, home, None).unwrap_err();
            assert_eq!(err.kind(), io::ErrorKind::NotFound);
        }
    }

    #[test]
    fn prepare_creates_missing_nested_dir() {
        let root = TestDir::new();
        let dir = root.0.join("Videos/Clips");
        prepare_clip_dir(&dir).unwrap();
        assert!(dir.is_dir());
        prepare_clip_dir(&dir).unwrap();
    }

    #[test]
    fn prepare_fails_if_a_file_is_in_the_way() {
        let root = TestDir::new();
        let dir = root.0.join("Clips");
        fs::write(&dir, "").unwrap();
        assert!(prepare_clip_dir(&dir).is_err());
    }

    #[test]
    fn publish_moves_temp_to_base_name() {
        let dir = TestDir::new();
        let temp = write_temp(&dir.0, "a");
        let path = publish_clip(&temp, &dir.0, TIME).unwrap();
        assert_eq!(path, dir.0.join("Clip_2026-12-13_14-05-09.mp4"));
        assert_eq!(fs::read_to_string(&path).unwrap(), "a");
        assert!(!temp.exists());
    }

    #[test]
    fn publish_in_same_second_never_overwrites() {
        let dir = TestDir::new();
        let mut paths = Vec::new();
        for contents in ["a", "b", "c"] {
            let temp = write_temp(&dir.0, contents);
            paths.push(publish_clip(&temp, &dir.0, TIME).unwrap());
        }
        assert_eq!(
            paths,
            [
                dir.0.join("Clip_2026-12-13_14-05-09.mp4"),
                dir.0.join("Clip_2026-12-13_14-05-09_02.mp4"),
                dir.0.join("Clip_2026-12-13_14-05-09_03.mp4"),
            ]
        );
        for (path, contents) in paths.iter().zip(["a", "b", "c"]) {
            assert_eq!(fs::read_to_string(path).unwrap(), contents);
        }
    }

    #[test]
    fn publish_skips_names_taken_by_directories() {
        let dir = TestDir::new();
        fs::create_dir(dir.0.join("Clip_2026-12-13_14-05-09.mp4")).unwrap();
        let temp = write_temp(&dir.0, "a");
        let path = publish_clip(&temp, &dir.0, TIME).unwrap();
        assert_eq!(path, dir.0.join("Clip_2026-12-13_14-05-09_02.mp4"));
    }

    #[test]
    fn rename_fallback_takes_free_name() {
        let dir = TestDir::new();
        let temp = write_temp(&dir.0, "a");
        let target = dir.0.join("x.mp4");
        assert!(rename_if_free(&temp, &target).unwrap());
        assert_eq!(fs::read_to_string(&target).unwrap(), "a");
        assert!(!temp.exists());
    }

    #[test]
    fn rename_fallback_never_overwrites() {
        let dir = TestDir::new();
        let temp = write_temp(&dir.0, "new");
        let target = dir.0.join("x.mp4");
        fs::write(&target, "old").unwrap();
        assert!(!rename_if_free(&temp, &target).unwrap());
        assert_eq!(fs::read_to_string(&target).unwrap(), "old");

        let dangling = dir.0.join("link.mp4");
        std::os::unix::fs::symlink(dir.0.join("nowhere"), &dangling).unwrap();
        assert!(!rename_if_free(&temp, &dangling).unwrap());
        assert!(temp.exists());
    }

    #[test]
    fn publish_of_missing_temp_fails_and_creates_nothing() {
        let dir = TestDir::new();
        let err = publish_clip(&dir.0.join("missing"), &dir.0, TIME).unwrap_err();
        assert_eq!(err.kind(), io::ErrorKind::NotFound);
        assert_eq!(fs::read_dir(&dir.0).unwrap().count(), 0);
    }
}
