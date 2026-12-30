//! The wake phrases' models on disk (#110, ADRs 0024 and 0025): a download is
//! written next to the final place and moved there only once size and
//! checksum are right, so what lies there is always a whole model.

use std::io::Write;
use std::path::{Path, PathBuf};
use std::{fs, io};

use furikaerukoto_core::log_line;
use furikaerukoto_core::wake_phrase::{Model, Phrase, Version};
use gstreamer::glib::{Checksum, ChecksumType};

fn sha256() -> Checksum {
    Checksum::new(ChecksumType::Sha256).expect("GLib has SHA-256")
}

/// The names of the files in `dir`; none if it cannot be read.
fn names(dir: &Path) -> Vec<String> {
    let files = fs::read_dir(dir).into_iter().flatten();
    files
        .filter_map(|file| file.ok()?.file_name().into_string().ok())
        .collect()
}

/// The newest usable model for `phrase` in `dir`, as the daemon would find
/// it. Reads all of the file.
#[must_use]
pub fn installed(dir: &Path, phrase: Phrase) -> Option<Version> {
    let names = names(dir);
    let stored = phrase.stored(names.iter().map(String::as_str));
    let usable = stored.into_iter().find(|model| {
        fs::read(dir.join(&model.file)).is_ok_and(|bytes| {
            let mut sum = sha256();
            sum.update(&bytes);
            sum.string().is_some_and(|sum| sum == model.sha256)
        })
    });
    usable.map(|model| model.version)
}

/// Deletes the models for `phrase` in `dir`; it is fine if there are none.
///
/// # Errors
/// Why one is still there, for the user.
pub fn remove(dir: &Path, phrase: Phrase) -> Result<(), String> {
    remove_except(dir, phrase, None)
}

fn remove_except(dir: &Path, phrase: Phrase, keep: Option<&str>) -> Result<(), String> {
    let names = names(dir);
    for model in phrase.stored(names.iter().map(String::as_str)) {
        if keep == Some(model.file.as_str()) {
            continue;
        }
        let path = dir.join(&model.file);
        match fs::remove_file(&path) {
            Err(e) if e.kind() != io::ErrorKind::NotFound => {
                return Err(format!("cannot delete {}: {e}", path.display()));
            }
            _ => {}
        }
    }
    Ok(())
}

/// Where the download for `file` is written.
fn part_name(file: &str) -> String {
    format!(".{file}.part")
}

/// Deletes what a download for `phrase` that was killed left behind.
pub fn remove_leftovers(dir: &Path, phrase: Phrase) {
    for name in names(dir) {
        let file = name.strip_prefix('.').and_then(|n| n.strip_suffix(".part"));
        if file.is_some_and(|file| !phrase.stored([file]).is_empty()) {
            let _ = fs::remove_file(dir.join(name));
        }
    }
}

/// A download in progress. Dropping it deletes what has arrived.
pub struct Partial {
    model: Model,
    dir: PathBuf,
    file: fs::File,
    part: PathBuf,
    sum: Checksum,
    size: u64,
}

impl Partial {
    /// Starts an empty one for `model` in `dir`, creating the folder.
    ///
    /// # Errors
    /// Why it cannot be written, for the user.
    pub fn create(dir: &Path, model: &Model) -> Result<Self, String> {
        let part = dir.join(part_name(&model.file()));
        let file = fs::create_dir_all(dir)
            .and_then(|()| fs::File::create(&part))
            .map_err(|e| format!("cannot write {}: {e}", part.display()))?;
        Ok(Self {
            model: model.clone(),
            dir: dir.to_owned(),
            file,
            part,
            sum: sha256(),
            size: 0,
        })
    }

    /// Exact size of the whole model in bytes.
    #[must_use]
    pub fn expected(&self) -> u64 {
        self.model.size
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

    /// Moves the file into place if it is the model, and then deletes older
    /// ones. Returns the version that is there now.
    ///
    /// # Errors
    /// What is wrong, for the user; what was there before stays.
    pub fn finish(mut self) -> Result<Version, String> {
        let sum = std::mem::replace(&mut self.sum, sha256());
        self.model
            .check(self.size, &sum.string().unwrap_or_default())?;
        let name = self.model.file();
        let target = self.dir.join(&name);
        self.file
            .sync_all()
            .and_then(|()| fs::rename(&self.part, &target))
            .map_err(|e| format!("cannot write {}: {e}", target.display()))?;
        // The newest one counts, so an old one that stays does no harm.
        if let Err(e) = remove_except(&self.dir, self.model.phrase, Some(&name)) {
            log_line!("furikaerukoto-ui: wake phrase: {e}");
        }
        Ok(self.model.version)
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

    const SHA: &str = "ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad";

    fn v(text: &str) -> Version {
        Version::parse(text).unwrap()
    }

    /// A model with the content `abc`.
    fn abc(version: &str) -> Model {
        Model {
            phrase: Phrase::HeyClipThat,
            version: v(version),
            size: 3,
            sha256: SHA.into(),
        }
    }

    fn name(version: &str) -> String {
        format!("hey_clip_that-{version}-{SHA}.onnx")
    }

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

        fn models(&self) -> PathBuf {
            self.0.join("models")
        }

        fn download(&self, version: &str) {
            let model = abc(version);
            let mut partial = Partial::create(&self.models(), &model).unwrap();
            partial.write(b"abc").unwrap();
            partial.finish().unwrap();
        }

        fn files(&self) -> Vec<String> {
            let mut names: Vec<_> = fs::read_dir(self.models())
                .unwrap()
                .map(|e| e.unwrap().file_name().to_string_lossy().into_owned())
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

    const PHRASE: Phrase = Phrase::HeyClipThat;

    #[test]
    fn a_complete_download_is_put_in_place() {
        let dir = TempDir::new();
        let mut partial = Partial::create(&dir.models(), &abc("0.0.1")).unwrap();
        assert_eq!(partial.write(b"a"), Ok(1));
        assert_eq!(installed(&dir.models(), PHRASE), None, "not complete");
        assert_eq!(partial.write(b"bc"), Ok(3));
        assert_eq!(partial.finish(), Ok(v("0.0.1")));
        assert_eq!(dir.files(), [name("0.0.1")]);
        assert_eq!(installed(&dir.models(), PHRASE), Some(v("0.0.1")));
    }

    #[test]
    fn a_wrong_or_short_download_leaves_only_the_old_model() {
        let dir = TempDir::new();
        dir.download("0.0.1");
        for (data, why) in [(b"abd".as_slice(), "checksum"), (b"ab", "2 bytes")] {
            let mut partial = Partial::create(&dir.models(), &abc("0.0.2")).unwrap();
            partial.write(data).unwrap();
            let e = partial.finish().unwrap_err();
            assert!(e.contains(why), "{e}");
            assert_eq!(dir.files(), [name("0.0.1")]);
        }
    }

    #[test]
    fn an_update_replaces_the_old_model_and_no_other() {
        let dir = TempDir::new();
        dir.download("0.0.1");
        fs::write(dir.models().join("hey_jarvis.onnx"), "other").unwrap();
        fs::write(dir.models().join("notes.txt"), "mine").unwrap();
        let mut partial = Partial::create(&dir.models(), &abc("0.0.2")).unwrap();
        partial.write(b"abc").unwrap();
        assert_eq!(installed(&dir.models(), PHRASE), Some(v("0.0.1")));
        partial.finish().unwrap();
        assert_eq!(
            dir.files(),
            [
                name("0.0.2"),
                "hey_jarvis.onnx".to_owned(),
                "notes.txt".to_owned()
            ]
        );
    }

    #[test]
    fn a_dropped_download_leaves_nothing() {
        let dir = TempDir::new();
        let mut partial = Partial::create(&dir.models(), &abc("0.0.1")).unwrap();
        partial.write(b"ab").unwrap();
        assert_eq!(dir.files(), [format!(".{}.part", name("0.0.1"))]);
        drop(partial);
        assert_eq!(dir.files(), [""; 0]);
    }

    #[test]
    fn a_killed_download_is_cleared_and_never_usable() {
        let dir = TempDir::new();
        let mut partial = Partial::create(&dir.models(), &abc("0.0.1")).unwrap();
        partial.write(b"abc").unwrap();
        std::mem::forget(partial);
        assert_eq!(installed(&dir.models(), PHRASE), None);
        remove_leftovers(&dir.models(), Phrase::VideoAufzeichnen);
        assert_eq!(dir.files().len(), 1, "another phrase's may be running");
        remove_leftovers(&dir.models(), PHRASE);
        assert_eq!(dir.files(), [""; 0]);
    }

    #[test]
    fn a_changed_file_is_not_usable() {
        let dir = TempDir::new();
        dir.download("0.0.2");
        fs::write(dir.models().join(name("0.0.3")), "abd").unwrap();
        assert_eq!(installed(&dir.models(), PHRASE), Some(v("0.0.2")));
        fs::write(dir.models().join(name("0.0.2")), "").unwrap();
        assert_eq!(installed(&dir.models(), PHRASE), None);
    }

    #[test]
    fn removing_deletes_every_version_of_that_phrase_only() {
        let dir = TempDir::new();
        assert_eq!(remove(&dir.models(), PHRASE), Ok(()), "nothing there");
        dir.download("0.0.1");
        fs::write(dir.models().join(name("0.0.0")), "old").unwrap();
        fs::write(dir.models().join("hey_jarvis.onnx"), "other").unwrap();
        assert_eq!(remove(&dir.models(), PHRASE), Ok(()));
        assert_eq!(dir.files(), ["hey_jarvis.onnx"]);
    }

    #[test]
    fn a_folder_that_cannot_be_written_is_reported() {
        let dir = TempDir::new();
        fs::write(dir.models(), "a file, not a folder").unwrap();
        let e = Partial::create(&dir.models(), &abc("0.0.1")).err().unwrap();
        assert!(e.starts_with("cannot write"), "{e}");
    }
}
