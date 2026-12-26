//! What the user does to a clip file (#69, ADR 0009): rename it, which is
//! how a clip gets its name (ADR 0008), or delete it for good (ADR 0030).
//! Moving to the trash is in `trash`.

use std::fmt;
use std::fs;
use std::io;
use std::path::{Path, PathBuf};

use furikaerukoto_core::naming::{NameError, clip_file_name_for};

/// Why a clip could not be renamed.
#[derive(Debug)]
pub enum RenameError {
    /// The new name is not usable.
    Name(NameError),
    /// Another file already has that name.
    Exists(String),
    /// The file system refused.
    Io(io::Error),
}

impl fmt::Display for RenameError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Name(e) => write!(f, "{e}"),
            Self::Exists(name) => write!(f, "{name} already exists"),
            Self::Io(e) => write!(f, "{e}"),
        }
    }
}

/// Renames the clip at `clip` to the file name for `name`, in the same
/// folder, and returns the new path. Never replaces another file.
///
/// # Errors
/// [`RenameError`]; the clip keeps its old name then.
pub fn rename_clip(clip: &Path, name: &str) -> Result<PathBuf, RenameError> {
    let file_name = clip_file_name_for(name).map_err(RenameError::Name)?;
    let folder = clip
        .parent()
        .ok_or_else(|| RenameError::Io(io::Error::from(io::ErrorKind::InvalidInput)))?;
    let target = folder.join(&file_name);
    if target == clip {
        return Ok(target);
    }
    let exists = || RenameError::Exists(file_name.clone());
    // link(2) fails atomically if the name is taken, so nothing is replaced
    // even if another program creates the name meanwhile.
    match fs::hard_link(clip, &target) {
        Ok(()) => {
            if let Err(e) = fs::remove_file(clip) {
                let _ = fs::remove_file(&target);
                return Err(RenameError::Io(e));
            }
            Ok(target)
        }
        Err(e) if e.kind() == io::ErrorKind::AlreadyExists => Err(exists()),
        // No hard links (FAT/exFAT, some network file systems): check, then
        // rename. Not atomic, as in a file manager.
        Err(e)
            if matches!(
                e.kind(),
                io::ErrorKind::PermissionDenied | io::ErrorKind::Unsupported
            ) =>
        {
            match fs::symlink_metadata(&target) {
                Ok(_) => Err(exists()),
                Err(e) if e.kind() == io::ErrorKind::NotFound => {
                    fs::rename(clip, &target).map_err(RenameError::Io)?;
                    Ok(target)
                }
                Err(e) => Err(RenameError::Io(e)),
            }
        }
        Err(e) => Err(RenameError::Io(e)),
    }
}

/// Deletes the clip at `clip` for good. The caller has asked the user.
///
/// # Errors
/// Any I/O error, also if `clip` is a folder or no longer there.
pub fn delete_clip(clip: &Path) -> io::Result<()> {
    // unlink(2) refuses folders, and removes a link, not its target.
    fs::remove_file(clip)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::atomic::{AtomicU32, Ordering};

    /// A fresh directory under the system temp dir, removed on drop.
    struct TempDir(PathBuf);

    impl TempDir {
        fn new() -> Self {
            static NEXT: AtomicU32 = AtomicU32::new(0);
            let n = NEXT.fetch_add(1, Ordering::Relaxed);
            let dir = std::env::temp_dir()
                .join(format!("furikaerukoto-clip-ops-{}-{n}", std::process::id()));
            let _ = fs::remove_dir_all(&dir);
            fs::create_dir_all(&dir).unwrap();
            Self(dir)
        }

        fn file(&self, name: &str, contents: &str) -> PathBuf {
            let path = self.0.join(name);
            fs::write(&path, contents).unwrap();
            path
        }

        fn entries(&self) -> Vec<String> {
            let mut names: Vec<String> = fs::read_dir(&self.0)
                .unwrap()
                .map(|e| e.unwrap().file_name().into_string().unwrap())
                .collect();
            names.sort();
            names
        }
    }

    impl Drop for TempDir {
        fn drop(&mut self) {
            let _ = fs::remove_dir_all(&self.0);
        }
    }

    #[test]
    fn deletes_only_that_clip() {
        let dir = TempDir::new();
        let clip = dir.file("a.mp4", "a");
        dir.file("b.mp4", "b");
        delete_clip(&clip).unwrap();
        assert_eq!(dir.entries(), ["b.mp4"]);
    }

    #[test]
    fn deleting_a_missing_clip_is_an_error() {
        let dir = TempDir::new();
        let e = delete_clip(&dir.0.join("gone.mp4")).unwrap_err();
        assert_eq!(e.kind(), io::ErrorKind::NotFound);
    }

    #[test]
    fn never_deletes_a_folder() {
        let dir = TempDir::new();
        let folder = dir.0.join("folder.mp4");
        fs::create_dir(&folder).unwrap();
        delete_clip(&folder).unwrap_err();
        assert_eq!(dir.entries(), ["folder.mp4"]);
    }

    #[test]
    fn deleting_a_link_keeps_its_target() {
        let dir = TempDir::new();
        let target = dir.file("a.mp4", "a");
        let link = dir.0.join("link.mp4");
        std::os::unix::fs::symlink(&target, &link).unwrap();
        delete_clip(&link).unwrap();
        assert_eq!(dir.entries(), ["a.mp4"]);
    }

    #[test]
    fn renames_within_the_folder() {
        let dir = TempDir::new();
        let clip = dir.file("Clip_2026-12-14_18-20-01.mp4", "video");
        let renamed = rename_clip(&clip, " boss fight ").unwrap();
        assert_eq!(renamed, dir.0.join("boss fight.mp4"));
        assert_eq!(dir.entries(), ["boss fight.mp4"]);
        assert_eq!(fs::read_to_string(&renamed).unwrap(), "video");
    }

    #[test]
    fn never_replaces_another_file() {
        let dir = TempDir::new();
        let clip = dir.file("a.mp4", "a");
        dir.file("b.mp4", "b");
        let e = rename_clip(&clip, "b").unwrap_err();
        assert!(
            matches!(e, RenameError::Exists(ref n) if n == "b.mp4"),
            "{e:?}"
        );
        assert_eq!(e.to_string(), "b.mp4 already exists");
        assert_eq!(dir.entries(), ["a.mp4", "b.mp4"]);
        assert_eq!(fs::read_to_string(dir.0.join("b.mp4")).unwrap(), "b");
    }

    #[test]
    fn the_same_name_is_a_no_op() {
        let dir = TempDir::new();
        let clip = dir.file("a.mp4", "a");
        assert_eq!(rename_clip(&clip, "a").unwrap(), clip);
        assert_eq!(dir.entries(), ["a.mp4"]);
    }

    #[test]
    fn invalid_names_are_refused_before_touching_files() {
        let dir = TempDir::new();
        let clip = dir.file("a.mp4", "a");
        for name in ["", ".hidden", "x/y"] {
            assert!(matches!(
                rename_clip(&clip, name),
                Err(RenameError::Name(_))
            ));
        }
        assert_eq!(dir.entries(), ["a.mp4"]);
    }

    #[test]
    fn a_vanished_clip_is_an_error() {
        let dir = TempDir::new();
        let e = rename_clip(&dir.0.join("gone.mp4"), "x").unwrap_err();
        assert!(matches!(e, RenameError::Io(ref io) if io.kind() == io::ErrorKind::NotFound));
        assert_eq!(dir.entries(), Vec::<String>::new());
    }
}
