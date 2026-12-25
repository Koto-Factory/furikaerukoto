//! Reads and writes the autostart entry (#84); what it says is
//! [`furikaerukoto_core::autostart`]'s business.

use std::path::{Path, PathBuf};
use std::{fs, io};

use furikaerukoto_core::autostart::{entry, is_on};

/// Whether the entry at `path` starts the app. No file: no.
///
/// # Errors
/// The file exists but cannot be read.
pub fn read(path: &Path) -> io::Result<bool> {
    match fs::read(path) {
        Ok(bytes) => Ok(is_on(&String::from_utf8_lossy(&bytes))),
        Err(e) if e.kind() == io::ErrorKind::NotFound => Ok(false),
        Err(e) => Err(e),
    }
}

/// Writes the entry that starts `program`, replacing any other, in one step:
/// nobody sees half a file.
///
/// # Errors
/// The entry cannot name `program`, or the file cannot be written.
pub fn turn_on(path: &Path, program: &Path) -> io::Result<()> {
    let text = entry(program).ok_or_else(|| {
        io::Error::new(
            io::ErrorKind::InvalidInput,
            format!("cannot start {} from an autostart entry", program.display()),
        )
    })?;
    if let Some(dir) = path.parent() {
        fs::create_dir_all(dir)?;
    }
    // Not `*.desktop`, so no desktop takes it for an entry.
    let part = path.with_extension("desktop.part");
    fs::write(&part, text)
        .and_then(|()| fs::rename(&part, path))
        .inspect_err(|_| {
            let _ = fs::remove_file(&part);
        })
}

/// Removes the entry; none there is fine.
///
/// # Errors
/// The file cannot be removed.
pub fn turn_off(path: &Path) -> io::Result<()> {
    match fs::remove_file(path) {
        Err(e) if e.kind() != io::ErrorKind::NotFound => Err(e),
        _ => Ok(()),
    }
}

/// The program at `exe` (`/proc/self/exe`). After an upgrade replaced a
/// running program, Linux reports its old path with ` (deleted)` appended;
/// the new one is at the path without it.
#[must_use]
pub fn installed_program(exe: PathBuf) -> PathBuf {
    match exe.to_str().and_then(|p| p.strip_suffix(" (deleted)")) {
        Some(path) => path.into(),
        None => exe,
    }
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
            let dir = std::env::temp_dir().join(format!(
                "furikaerukoto-autostart-{}-{}",
                std::process::id(),
                NEXT.fetch_add(1, Ordering::Relaxed)
            ));
            fs::create_dir_all(&dir).unwrap();
            Self(dir)
        }

        /// In a folder that does not exist yet.
        fn entry(&self) -> PathBuf {
            self.0.join("autostart/app.desktop")
        }
    }

    impl Drop for TempDir {
        fn drop(&mut self) {
            let _ = fs::remove_dir_all(&self.0);
        }
    }

    const PROGRAM: &str = "/usr/bin/furikaerukoto-ui";

    #[test]
    fn on_and_off_again() {
        let dir = TempDir::new();
        let path = dir.entry();
        assert!(!read(&path).unwrap());
        turn_on(&path, Path::new(PROGRAM)).unwrap();
        assert!(read(&path).unwrap());
        // Only the entry itself is left in the folder.
        assert_eq!(fs::read_dir(path.parent().unwrap()).unwrap().count(), 1);
        turn_off(&path).unwrap();
        assert!(!path.exists());
        assert!(!read(&path).unwrap());
        turn_off(&path).unwrap();
    }

    #[test]
    fn turning_on_replaces_a_disabled_entry() {
        let dir = TempDir::new();
        let path = dir.entry();
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        fs::write(&path, "[Desktop Entry]\nHidden=true\n").unwrap();
        assert!(!read(&path).unwrap());
        turn_on(&path, Path::new(PROGRAM)).unwrap();
        assert!(read(&path).unwrap());
    }

    #[test]
    fn a_program_no_entry_can_name_changes_nothing() {
        let dir = TempDir::new();
        let e = turn_on(&dir.entry(), Path::new("/a=b/ui")).unwrap_err();
        assert_eq!(e.kind(), io::ErrorKind::InvalidInput);
        assert!(!dir.entry().exists());
    }

    #[test]
    fn a_failed_write_is_an_error_and_leaves_nothing() {
        let dir = TempDir::new();
        let path = dir.entry();
        fs::create_dir_all(path.join("in the way")).unwrap();
        assert!(turn_on(&path, Path::new(PROGRAM)).is_err());
        assert!(turn_off(&path).is_err());
        assert!(read(&path).is_err());
        assert_eq!(fs::read_dir(path.parent().unwrap()).unwrap().count(), 1);
    }

    #[test]
    fn a_program_replaced_by_an_upgrade_keeps_its_path() {
        let program = |p: &str| installed_program(p.into());
        assert_eq!(program(PROGRAM), Path::new(PROGRAM));
        assert_eq!(
            program("/usr/bin/furikaerukoto-ui (deleted)"),
            Path::new(PROGRAM)
        );
    }
}
