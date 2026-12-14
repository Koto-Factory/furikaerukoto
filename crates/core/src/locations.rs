//! Where the config file and the clip folder are (#15, #16; ADR 0009). The
//! daemon and the window call these same functions, so they agree on the
//! folder. This module, unlike the rest of the crate, reads two small files:
//! `config.toml` and `user-dirs.dirs`.

use std::ffi::OsString;
use std::path::{Path, PathBuf};
use std::{fmt, fs, io};

use crate::config::{Config, ConfigError};
use crate::user_dirs;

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
            use std::sync::atomic::{AtomicU32, Ordering};
            static NEXT: AtomicU32 = AtomicU32::new(0);
            let n = NEXT.fetch_add(1, Ordering::Relaxed);
            let dir = std::env::temp_dir().join(format!(
                "furikaerukoto-locations-{}-{name}-{n}",
                std::process::id()
            ));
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

    #[test]
    fn configured_dir_is_used_verbatim() {
        let dir = resolve_clip_dir_in(Some(Path::new("/srv/clips")), None, None).unwrap();
        assert_eq!(dir, PathBuf::from("/srv/clips"));
    }

    #[test]
    fn videos_dir_from_user_dirs_file() {
        let config = TempDir::new("resolve");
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
        let home = TempDir::new("resolve");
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
        let home = TempDir::new("resolve");
        let dir = resolve_clip_dir_in(None, Some(home.0.clone()), Some("rel".into())).unwrap();
        assert_eq!(dir, home.0.join("Videos/Clips"));
    }

    #[test]
    fn missing_user_dirs_file_falls_back_to_home_videos() {
        let home = TempDir::new("resolve");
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
}
