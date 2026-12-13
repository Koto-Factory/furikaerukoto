//! Finds `config.toml` (issue #16). Parsing and validation live in
//! `furikaerukoto_core::config`; this module does the I/O around it.

use std::ffi::OsString;
use std::path::PathBuf;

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

#[cfg(test)]
mod tests {
    use super::*;

    #[expect(clippy::unnecessary_wraps, reason = "reads like the env values it stands for")]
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
}
