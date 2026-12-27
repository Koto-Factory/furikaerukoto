//! The `ScreenCast` restore token (#14, ADR 0001 as amended by 0005): kept in
//! `$XDG_STATE_HOME/furikaerukoto/screencast-token`, written whenever the
//! portal returns one with a screen that will be recorded, before the capture
//! starts, atomically and readable only by the user.

use std::ffi::OsString;
use std::fs;
use std::io::{self, Write};
use std::os::unix::fs::{DirBuilderExt, OpenOptionsExt, PermissionsExt};

use std::path::{Path, PathBuf};

/// `$XDG_STATE_HOME/furikaerukoto/screencast-token`, falling back to
/// `$HOME/.local/state` when `XDG_STATE_HOME` is unset, empty or relative
/// (XDG Base Directory spec). `None` without an absolute base.
#[must_use]
pub fn token_path(xdg_state_home: Option<OsString>, home: Option<OsString>) -> Option<PathBuf> {
    let absolute = |dir: Option<OsString>| dir.map(PathBuf::from).filter(|p| p.is_absolute());
    let base = absolute(xdg_state_home)
        .or_else(|| absolute(home).map(|h| h.join(".local").join("state")))?;
    Some(base.join("furikaerukoto").join("screencast-token"))
}

/// The stored token, or `None` if there is none (missing or empty file).
///
/// # Errors
/// Any read error other than a missing file.
pub fn load(path: &Path) -> io::Result<Option<String>> {
    match fs::read_to_string(path) {
        Ok(text) => {
            let token = text.trim();
            Ok((!token.is_empty()).then(|| token.to_owned()))
        }
        Err(e) if e.kind() == io::ErrorKind::NotFound => Ok(None),
        Err(e) => Err(e),
    }
}

/// Replaces the stored token: a temp file with mode 0600 in the same
/// directory, then `rename`, so a crash leaves the old or the new token,
/// never half of one. Creates the directory (mode 0700) if needed.
///
/// # Errors
/// Any error creating, writing or renaming the file.
pub fn store(path: &Path, token: &str) -> io::Result<()> {
    let dir = path
        .parent()
        .ok_or_else(|| io::Error::new(io::ErrorKind::InvalidInput, "token path has no parent"))?;
    fs::DirBuilder::new()
        .recursive(true)
        .mode(0o700)
        .create(dir)?;
    // A symlinked directory could point anywhere; an existing one may be
    // looser than 0700. Chmod fails if the directory isn't ours.
    if fs::symlink_metadata(dir)?.file_type().is_symlink() {
        return Err(io::Error::other(format!(
            "{} is a symlink; refusing to store the token there",
            dir.display()
        )));
    }
    fs::set_permissions(dir, fs::Permissions::from_mode(0o700))?;
    let temp = dir.join(format!(".screencast-token.{}.tmp", std::process::id()));
    let result = (|| {
        let mut file = create_new(&temp).or_else(|e| {
            // A leftover of a crashed run with the same pid: remove it (a
            // symlink is removed, never followed) and try once more.
            if e.kind() != io::ErrorKind::AlreadyExists {
                return Err(e);
            }
            fs::remove_file(&temp)?;
            create_new(&temp)
        })?;
        file.write_all(token.as_bytes())?;
        file.write_all(b"\n")?;
        file.sync_all()?;
        fs::rename(&temp, path)?;
        // Make the rename itself survive a power loss.
        fs::File::open(dir)?.sync_all()
    })();
    if result.is_err() {
        let _ = fs::remove_file(&temp);
    }
    result
}

/// A new file with mode 0600; fails if anything, even a dangling symlink,
/// has the name (`O_EXCL` never follows symlinks).
fn create_new(path: &Path) -> io::Result<fs::File> {
    fs::OpenOptions::new()
        .write(true)
        .create_new(true)
        .mode(0o600)
        .open(path)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::atomic::{AtomicU32, Ordering};

    struct TestDir(PathBuf);

    impl TestDir {
        fn new() -> Self {
            static NEXT: AtomicU32 = AtomicU32::new(0);
            let path = std::env::temp_dir().join(format!(
                "furikaerukoto-token-{}-{}",
                std::process::id(),
                NEXT.fetch_add(1, Ordering::Relaxed)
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

    #[expect(clippy::unnecessary_wraps, reason = "reads like the env value")]
    fn os(s: &str) -> Option<OsString> {
        Some(s.into())
    }

    #[test]
    fn path_uses_xdg_state_home() {
        assert_eq!(
            token_path(os("/x/state"), os("/home/d")),
            Some(PathBuf::from("/x/state/furikaerukoto/screencast-token"))
        );
    }

    #[test]
    fn path_falls_back_to_home_local_state() {
        let want = Some(PathBuf::from(
            "/home/d/.local/state/furikaerukoto/screencast-token",
        ));
        assert_eq!(token_path(None, os("/home/d")), want);
        assert_eq!(token_path(os(""), os("/home/d")), want);
        assert_eq!(token_path(os("rel"), os("/home/d")), want);
        assert_eq!(token_path(None, None), None);
        assert_eq!(token_path(None, os("rel")), None);
    }

    #[test]
    fn missing_or_empty_file_is_no_token() {
        let dir = TestDir::new();
        let path = dir.0.join("screencast-token");
        assert_eq!(load(&path).unwrap(), None);
        fs::write(&path, "  \n").unwrap();
        assert_eq!(load(&path).unwrap(), None);
    }

    #[test]
    fn store_then_load_round_trips_and_replaces() {
        let dir = TestDir::new();
        let path = dir.0.join("state/furikaerukoto/screencast-token");
        store(&path, "abc-123").unwrap();
        assert_eq!(load(&path).unwrap().as_deref(), Some("abc-123"));
        store(&path, "def").unwrap();
        assert_eq!(load(&path).unwrap().as_deref(), Some("def"));
        // Only the token file: no temp files left.
        let names: Vec<_> = fs::read_dir(path.parent().unwrap())
            .unwrap()
            .map(|e| e.unwrap().file_name())
            .collect();
        assert_eq!(names, ["screencast-token"]);
    }

    #[test]
    fn token_is_private_to_the_user() {
        let dir = TestDir::new();
        let path = dir.0.join("new/screencast-token");
        store(&path, "secret").unwrap();
        let mode = |p: &Path| fs::metadata(p).unwrap().permissions().mode() & 0o777;
        assert_eq!(mode(&path), 0o600);
        assert_eq!(mode(path.parent().unwrap()), 0o700);
    }

    #[test]
    fn unreadable_token_is_an_error() {
        let dir = TestDir::new();
        let path = dir.0.join("screencast-token");
        fs::create_dir(&path).unwrap();
        assert!(load(&path).is_err());
    }

    #[test]
    fn failed_store_leaves_no_temp_file() {
        let dir = TestDir::new();
        // A directory where the token file should be: rename fails.
        let path = dir.0.join("screencast-token");
        fs::create_dir(&path).unwrap();
        fs::write(path.join("keep"), "").unwrap();
        assert!(store(&path, "x").is_err());
        let names: Vec<_> = fs::read_dir(&dir.0)
            .unwrap()
            .map(|e| e.unwrap().file_name())
            .collect();
        assert_eq!(names, ["screencast-token"]);
    }

    #[test]
    fn existing_loose_dir_and_file_are_tightened() {
        let dir = TestDir::new();
        let state = dir.0.join("furikaerukoto");
        fs::create_dir(&state).unwrap();
        fs::set_permissions(&state, fs::Permissions::from_mode(0o775)).unwrap();
        let path = state.join("screencast-token");
        fs::write(&path, "old").unwrap();
        fs::set_permissions(&path, fs::Permissions::from_mode(0o644)).unwrap();
        store(&path, "new").unwrap();
        let mode = |p: &Path| fs::metadata(p).unwrap().permissions().mode() & 0o777;
        assert_eq!(mode(&state), 0o700);
        assert_eq!(mode(&path), 0o600);
    }

    #[test]
    fn planted_temp_symlink_is_not_followed() {
        let dir = TestDir::new();
        let victim = dir.0.join("victim");
        fs::write(&victim, "keep me").unwrap();
        let path = dir.0.join("state/screencast-token");
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        let temp = path
            .parent()
            .unwrap()
            .join(format!(".screencast-token.{}.tmp", std::process::id()));
        std::os::unix::fs::symlink(&victim, &temp).unwrap();
        store(&path, "token").unwrap();
        assert_eq!(fs::read_to_string(&victim).unwrap(), "keep me");
        assert_eq!(load(&path).unwrap().as_deref(), Some("token"));
    }

    #[test]
    fn symlinked_state_dir_is_refused() {
        let dir = TestDir::new();
        let real = dir.0.join("real");
        fs::create_dir(&real).unwrap();
        std::os::unix::fs::symlink(&real, dir.0.join("link")).unwrap();
        assert!(store(&dir.0.join("link/screencast-token"), "t").is_err());
        assert_eq!(fs::read_dir(&real).unwrap().count(), 0);
    }
}
