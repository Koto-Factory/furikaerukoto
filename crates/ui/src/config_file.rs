//! Writes one changed key into `config.toml` (#96, ADR 0019); how the text
//! changes is [`furikaerukoto_core::config_edit`]'s business.

use std::ffi::OsString;
use std::io::Write;
use std::path::{Path, PathBuf};
use std::{fs, io};

use furikaerukoto_core::config_edit::{Setting, edit};

/// Sets `table.key` in the file at `path`, or removes it for `None`. Reads
/// the file again first, so nothing written since is lost. No file: one with
/// only this key.
///
/// # Errors
/// Why nothing was changed, for the user.
pub fn change(path: &Path, table: &str, key: &str, value: Option<&Setting>) -> Result<(), String> {
    let cannot = |what: &str, e: &io::Error| format!("cannot {what} {}: {e}", path.display());
    let target = target(path).map_err(|e| cannot("open", &e))?;
    let old = match fs::read_to_string(&target) {
        Ok(text) => text,
        Err(e) if e.kind() == io::ErrorKind::NotFound => String::new(),
        Err(e) => return Err(cannot("read", &e)),
    };
    let new = edit(&old, table, key, value).map_err(|e| {
        // The line is one of a text nobody has seen.
        if e.key.as_deref() == Some(format!("{table}.{key}").as_str()) {
            e.reason
        } else {
            e.to_string()
        }
    })?;
    if new == old {
        return Ok(());
    }
    replace(&target, &new).map_err(|e| cannot("write", &e))
}

/// The file behind `path`: a symlink (dotfiles) stays, and what it points to
/// is replaced.
fn target(path: &Path) -> io::Result<PathBuf> {
    match fs::symlink_metadata(path) {
        Ok(meta) if meta.is_symlink() => fs::canonicalize(path),
        _ => Ok(path.to_owned()),
    }
}

/// Replaces the file in one step, keeping its permissions: nobody reads half
/// a file.
fn replace(path: &Path, text: &str) -> io::Result<()> {
    if let Some(dir) = path.parent() {
        fs::create_dir_all(dir)?;
    }
    let mut name = OsString::from(".");
    name.push(path.file_name().unwrap_or_default());
    name.push(".part");
    let part = path.with_file_name(name);
    let write = || {
        let mut file = fs::File::create(&part)?;
        if let Ok(meta) = fs::metadata(path) {
            file.set_permissions(meta.permissions())?;
        }
        file.write_all(text.as_bytes())?;
        file.sync_all()?;
        fs::rename(&part, path)
    };
    write().inspect_err(|_| {
        let _ = fs::remove_file(&part);
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::os::unix::fs::{PermissionsExt, symlink};
    use std::sync::atomic::{AtomicU32, Ordering};

    /// A fresh directory under the system temp dir, removed on drop.
    struct TempDir(PathBuf);

    impl TempDir {
        fn new() -> Self {
            static NEXT: AtomicU32 = AtomicU32::new(0);
            let dir = std::env::temp_dir().join(format!(
                "furikaerukoto-config-{}-{}",
                std::process::id(),
                NEXT.fetch_add(1, Ordering::Relaxed)
            ));
            fs::create_dir_all(&dir).unwrap();
            Self(dir)
        }
    }

    impl Drop for TempDir {
        fn drop(&mut self) {
            let _ = fs::remove_dir_all(&self.0);
        }
    }

    fn fps(path: &Path, n: u32) -> Result<(), String> {
        change(path, "video", "framerate", Some(&Setting::Integer(n)))
    }

    #[test]
    fn creates_the_folder_and_the_file() {
        let dir = TempDir::new();
        let path = dir.0.join("furikaerukoto/config.toml");
        fps(&path, 30).unwrap();
        assert_eq!(
            fs::read_to_string(&path).unwrap(),
            "[video]\nframerate = 30\n"
        );
        // No temporary file is left.
        assert_eq!(fs::read_dir(path.parent().unwrap()).unwrap().count(), 1);
    }

    #[test]
    fn removing_a_key_creates_no_file() {
        let dir = TempDir::new();
        let path = dir.0.join("config.toml");
        change(&path, "clips", "directory", None).unwrap();
        assert!(!path.exists());
    }

    #[test]
    fn keeps_permissions_and_symlinks() {
        let dir = TempDir::new();
        let (real, link) = (dir.0.join("dotfile"), dir.0.join("config.toml"));
        fs::write(&real, "# mine\n[video]\nframerate = 60\n").unwrap();
        fs::set_permissions(&real, fs::Permissions::from_mode(0o600)).unwrap();
        symlink("dotfile", &link).unwrap();
        fps(&link, 30).unwrap();
        assert!(fs::symlink_metadata(&link).unwrap().is_symlink());
        assert_eq!(
            fs::read_to_string(&real).unwrap(),
            "# mine\n[video]\nframerate = 30\n"
        );
        let mode = fs::metadata(&real).unwrap().permissions().mode();
        assert_eq!(mode & 0o777, 0o600);
    }

    #[test]
    fn a_dangling_symlink_is_an_error_and_stays() {
        let dir = TempDir::new();
        let link = dir.0.join("config.toml");
        symlink("gone", &link).unwrap();
        assert!(fps(&link, 30).unwrap_err().starts_with("cannot open"));
        assert!(fs::symlink_metadata(&link).unwrap().is_symlink());
    }

    #[test]
    fn a_rejected_value_gives_the_reason_and_changes_nothing() {
        let dir = TempDir::new();
        let path = dir.0.join("config.toml");
        fs::write(&path, "[video]\nframerate = 60\n").unwrap();
        assert_eq!(
            fps(&path, 500).unwrap_err(),
            "must be between 1 and 240, got 500"
        );
        assert_eq!(
            fs::read_to_string(&path).unwrap(),
            "[video]\nframerate = 60\n"
        );
    }

    #[test]
    fn an_invalid_file_is_left_alone() {
        let dir = TempDir::new();
        let path = dir.0.join("config.toml");
        fs::write(&path, "[audio]\nsystem = 1\n").unwrap();
        let e = fps(&path, 30).unwrap_err();
        assert!(e.starts_with("audio.system (line 2)"), "{e}");
        assert_eq!(fs::read_to_string(&path).unwrap(), "[audio]\nsystem = 1\n");
    }

    #[test]
    fn a_failed_write_is_an_error() {
        let dir = TempDir::new();
        // A file where the folder should be.
        fs::write(dir.0.join("furikaerukoto"), "").unwrap();
        assert!(fps(&dir.0.join("furikaerukoto/config.toml"), 30).is_err());
    }
}
