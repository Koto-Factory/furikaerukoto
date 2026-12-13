//! Finds `config.toml` (issue #16). Parsing and validation live in
//! `furikaerukoto_core::config`; this module does the I/O around it.

use std::ffi::OsString;
use std::path::{Path, PathBuf};
use std::{fmt, fs, io};

use furikaerukoto_core::config::{Config, ConfigError};

/// `$XDG_CONFIG_HOME/furikaerukoto/config.toml`, falling back to
/// `$HOME/.config` when `XDG_CONFIG_HOME` is unset, empty or relative (the XDG
/// Base Directory spec says relative paths are to be ignored). `None` if
/// neither gives an absolute directory.
#[must_use]
pub fn config_path(xdg_config_home: Option<OsString>, home: Option<OsString>) -> Option<PathBuf> {
    let absolute = |dir: Option<OsString>| dir.map(PathBuf::from).filter(|p| p.is_absolute());
    let base = absolute(xdg_config_home).or_else(|| absolute(home).map(|h| h.join(".config")))?;
    Some(base.join("furikaerukoto").join("config.toml"))
}

/// Why the config file could not be used.
#[derive(Debug)]
pub enum LoadError {
    /// The file exists but could not be read (permissions, not UTF-8, …).
    Read {
        /// The config file.
        path: PathBuf,
        /// What the OS said.
        source: io::Error,
    },
    /// The file was read but is not a valid configuration.
    Invalid {
        /// The config file.
        path: PathBuf,
        /// Which key and why.
        source: ConfigError,
    },
}

impl fmt::Display for LoadError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Read { path, source } => write!(f, "{}: {source}", path.display()),
            Self::Invalid { path, source } => write!(f, "{}: {source}", path.display()),
        }
    }
}

impl std::error::Error for LoadError {
    fn source(&self) -> Option<&(dyn std::error::Error + 'static)> {
        match self {
            Self::Read { source, .. } => Some(source),
            Self::Invalid { source, .. } => Some(source),
        }
    }
}

/// Reads and validates the config at `path`. A missing file gives the
/// defaults.
///
/// # Errors
/// [`LoadError`] if the file exists but cannot be read or is invalid.
pub fn load(path: &Path) -> Result<Config, LoadError> {
    let text = match fs::read_to_string(path) {
        Ok(text) => text,
        Err(e) if e.kind() == io::ErrorKind::NotFound => return Ok(Config::default()),
        Err(source) => {
            return Err(LoadError::Read {
                path: path.to_owned(),
                source,
            });
        }
    };
    Config::from_toml(&text).map_err(|source| LoadError::Invalid {
        path: path.to_owned(),
        source,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[expect(
        clippy::unnecessary_wraps,
        reason = "reads like the env values it stands for"
    )]
    fn os(s: &str) -> Option<OsString> {
        Some(s.into())
    }

    #[test]
    fn uses_xdg_config_home() {
        assert_eq!(
            config_path(os("/x/cfg"), os("/home/d")),
            Some(PathBuf::from("/x/cfg/furikaerukoto/config.toml"))
        );
    }

    #[test]
    fn falls_back_to_home_dot_config() {
        let want = Some(PathBuf::from("/home/d/.config/furikaerukoto/config.toml"));
        assert_eq!(config_path(None, os("/home/d")), want);
        assert_eq!(config_path(os(""), os("/home/d")), want);
        assert_eq!(config_path(os("relative/cfg"), os("/home/d")), want);
    }

    #[test]
    fn none_without_an_absolute_base() {
        assert_eq!(config_path(None, None), None);
        assert_eq!(config_path(os(""), os("")), None);
        assert_eq!(config_path(None, os("home")), None);
    }

    /// A fresh directory under the system temp dir, removed on drop.
    struct TempDir(PathBuf);

    impl TempDir {
        fn new(name: &str) -> Self {
            let dir = std::env::temp_dir()
                .join(format!("furikaerukoto-test-{}-{name}", std::process::id()));
            let _ = fs::remove_dir_all(&dir);
            fs::create_dir_all(&dir).unwrap();
            Self(dir)
        }

        fn file(&self, text: &str) -> PathBuf {
            let path = self.0.join("config.toml");
            fs::write(&path, text).unwrap();
            path
        }
    }

    impl Drop for TempDir {
        fn drop(&mut self) {
            let _ = fs::remove_dir_all(&self.0);
        }
    }

    #[test]
    fn missing_file_gives_defaults() {
        let dir = TempDir::new("missing");
        let config = load(&dir.0.join("config.toml")).unwrap();
        assert_eq!(config, Config::default());
    }

    #[test]
    fn reads_the_file() {
        let dir = TempDir::new("reads");
        let config = load(&dir.file("[video]\nframerate = 30\n")).unwrap();
        assert_eq!(config.video.framerate, 30);
    }

    #[test]
    fn invalid_file_error_names_path_and_key() {
        let dir = TempDir::new("invalid");
        let path = dir.file("[video]\nframerate = 500\n");
        let e = load(&path).unwrap_err();
        assert!(matches!(e, LoadError::Invalid { .. }), "{e:?}");
        assert_eq!(
            e.to_string(),
            format!(
                "{}: video.framerate (line 2): must be between 1 and 240, got 500",
                path.display()
            )
        );
    }

    #[test]
    fn unreadable_file_is_an_error_not_defaults() {
        let dir = TempDir::new("unreadable");
        // A directory where the file should be: exists, but cannot be read.
        let path = dir.0.join("config.toml");
        fs::create_dir(&path).unwrap();
        let e = load(&path).unwrap_err();
        assert!(matches!(e, LoadError::Read { .. }), "{e:?}");
        assert!(
            e.to_string().starts_with(&format!("{}: ", path.display())),
            "{e}"
        );
    }

    #[test]
    fn non_utf8_file_is_a_read_error() {
        let dir = TempDir::new("utf8");
        let path = dir.0.join("config.toml");
        fs::write(&path, [0xff, 0xfe]).unwrap();
        assert!(matches!(load(&path), Err(LoadError::Read { .. })));
    }
}
