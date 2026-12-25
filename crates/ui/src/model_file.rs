//! The wake phrase's model on disk (#110, ADR 0024): a download is written
//! next to the final place and moved there only once size and checksum are
//! right, so what lies there is always the whole model.

use std::ffi::OsString;
use std::io::Write;
use std::path::{Path, PathBuf};
use std::{fs, io};

use furikaerukoto_core::wake_phrase::Model;
use gstreamer::glib::{Checksum, ChecksumType};

fn sha256() -> Checksum {
    Checksum::new(ChecksumType::Sha256).expect("GLib has SHA-256")
}

/// Whether the file at `path` is `model`. Reads all of it.
#[must_use]
pub fn usable(path: &Path, model: &Model) -> bool {
    let right_size = fs::metadata(path).is_ok_and(|m| m.is_file() && m.len() == model.size);
    right_size
        && fs::read(path).is_ok_and(|bytes| {
            let mut sum = sha256();
            sum.update(&bytes);
            let sum = sum.string().unwrap_or_default();
            model.check(bytes.len() as u64, &sum).is_ok()
        })
}

/// Deletes the file; one that is not there is fine.
///
/// # Errors
/// Why it is still there, for the user.
pub fn remove(path: &Path) -> Result<(), String> {
    match fs::remove_file(path) {
        Err(e) if e.kind() != io::ErrorKind::NotFound => {
            Err(format!("cannot delete {}: {e}", path.display()))
        }
        _ => Ok(()),
    }
}

/// Where the download for `target` is written.
fn part_path(target: &Path) -> PathBuf {
    let mut name = OsString::from(".");
    name.push(target.file_name().unwrap_or_default());
    name.push(".part");
    target.with_file_name(name)
}

/// Deletes what a download that was killed left behind.
pub fn remove_leftover(target: &Path) {
    let _ = fs::remove_file(part_path(target));
}

/// A download in progress. Dropping it deletes what has arrived.
pub struct Partial {
    file: fs::File,
    part: PathBuf,
    target: PathBuf,
    sum: Checksum,
    size: u64,
}

impl Partial {
    /// Starts an empty one for `target`, creating its folder.
    ///
    /// # Errors
    /// Why it cannot be written, for the user.
    pub fn create(target: &Path) -> Result<Self, String> {
        let part = part_path(target);
        let create = || {
            if let Some(dir) = target.parent() {
                fs::create_dir_all(dir)?;
            }
            fs::File::create(&part)
        };
        let file = create().map_err(|e| format!("cannot write {}: {e}", part.display()))?;
        Ok(Self {
            file,
            part,
            target: target.to_owned(),
            sum: sha256(),
            size: 0,
        })
    }

    /// Appends `data`; returns the bytes so far.
    ///
    /// # Errors
    /// Why it cannot be written, for the user.
    pub fn write(&mut self, data: &[u8]) -> Result<u64, String> {
        self.file
            .write_all(data)
            .map_err(|e| format!("cannot write {}: {e}", self.part.display()))?;
        self.sum.update(data);
        self.size += data.len() as u64;
        Ok(self.size)
    }

    /// Moves the file into place if it is `model`.
    ///
    /// # Errors
    /// What is wrong, for the user; nothing is left on disk then.
    pub fn finish(mut self, model: &Model) -> Result<(), String> {
        let sum = std::mem::replace(&mut self.sum, sha256());
        model.check(self.size, &sum.string().unwrap_or_default())?;
        self.file
            .sync_all()
            .and_then(|()| fs::rename(&self.part, &self.target))
            .map_err(|e| format!("cannot write {}: {e}", self.target.display()))
    }
}

impl Drop for Partial {
    fn drop(&mut self) {
        // Gone already after a successful `finish`.
        let _ = fs::remove_file(&self.part);
    }
}

#[cfg(test)]
mod tests {
    use std::sync::atomic::{AtomicU32, Ordering};

    use super::*;

    const ABC: Model = Model {
        phrase: "abc",
        file: "abc.onnx",
        url: "https://example.org/abc.onnx",
        size: 3,
        sha256: "ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad",
    };

    /// A fresh directory under the system temp dir, removed on drop.
    struct TempDir(PathBuf);

    impl TempDir {
        fn new() -> Self {
            static NEXT: AtomicU32 = AtomicU32::new(0);
            let dir = std::env::temp_dir().join(format!(
                "furikaerukoto-model-{}-{}",
                std::process::id(),
                NEXT.fetch_add(1, Ordering::Relaxed)
            ));
            fs::create_dir_all(&dir).unwrap();
            Self(dir)
        }

        fn target(&self) -> PathBuf {
            self.0.join("models/abc.onnx")
        }

        fn files(&self) -> Vec<String> {
            fs::read_dir(self.0.join("models"))
                .unwrap()
                .map(|e| e.unwrap().file_name().to_string_lossy().into_owned())
                .collect()
        }
    }

    impl Drop for TempDir {
        fn drop(&mut self) {
            let _ = fs::remove_dir_all(&self.0);
        }
    }

    #[test]
    fn a_complete_download_is_put_in_place() {
        let dir = TempDir::new();
        let mut partial = Partial::create(&dir.target()).unwrap();
        assert_eq!(partial.write(b"a"), Ok(1));
        assert!(!dir.target().exists(), "not before it is complete");
        assert_eq!(partial.write(b"bc"), Ok(3));
        partial.finish(&ABC).unwrap();
        assert_eq!(dir.files(), ["abc.onnx"]);
        assert!(usable(&dir.target(), &ABC));
    }

    #[test]
    fn a_wrong_or_short_download_leaves_nothing() {
        let dir = TempDir::new();
        for (data, why) in [(b"abd".as_slice(), "checksum"), (b"ab", "2 bytes")] {
            let mut partial = Partial::create(&dir.target()).unwrap();
            partial.write(data).unwrap();
            let e = partial.finish(&ABC).unwrap_err();
            assert!(e.contains(why), "{e}");
            assert_eq!(dir.files(), [""; 0]);
        }
    }

    #[test]
    fn a_dropped_download_leaves_nothing() {
        let dir = TempDir::new();
        let mut partial = Partial::create(&dir.target()).unwrap();
        partial.write(b"ab").unwrap();
        assert_eq!(dir.files(), [".abc.onnx.part"]);
        drop(partial);
        assert_eq!(dir.files(), [""; 0]);
    }

    #[test]
    fn a_killed_download_is_cleared_and_never_usable() {
        let dir = TempDir::new();
        let mut partial = Partial::create(&dir.target()).unwrap();
        partial.write(b"abc").unwrap();
        std::mem::forget(partial);
        assert!(!usable(&dir.target(), &ABC));
        remove_leftover(&dir.target());
        assert_eq!(dir.files(), [""; 0]);
    }

    #[test]
    fn a_changed_file_is_not_usable() {
        let dir = TempDir::new();
        fs::create_dir_all(dir.target().parent().unwrap()).unwrap();
        for wrong in ["abd", "abcd", ""] {
            fs::write(dir.target(), wrong).unwrap();
            assert!(!usable(&dir.target(), &ABC), "{wrong:?}");
        }
    }

    #[test]
    fn removing_works_with_and_without_the_file() {
        let dir = TempDir::new();
        assert_eq!(remove(&dir.target()), Ok(()));
        let mut partial = Partial::create(&dir.target()).unwrap();
        partial.write(b"abc").unwrap();
        partial.finish(&ABC).unwrap();
        assert_eq!(remove(&dir.target()), Ok(()));
        assert!(!usable(&dir.target(), &ABC));
    }

    #[test]
    fn a_folder_that_cannot_be_written_is_reported() {
        let dir = TempDir::new();
        fs::write(dir.0.join("models"), "a file, not a folder").unwrap();
        let e = Partial::create(&dir.target()).err().unwrap();
        assert!(e.starts_with("cannot write"), "{e}");
    }
}
