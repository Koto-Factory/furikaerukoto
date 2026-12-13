//! Where the daemon reads its settings. The window only shows the path and
//! opens the file; it never reads or writes it (decision on #17).

use std::ffi::OsString;
use std::path::PathBuf;

/// `$XDG_CONFIG_HOME/furikaerukoto/config.toml`, falling back to
/// `$HOME/.config` when `XDG_CONFIG_HOME` is unset, empty or relative. Same
/// rule as the daemon (`crates/daemon/src/config.rs`). `None` if neither gives
/// an absolute directory.
#[must_use]
pub fn config_path(xdg_config_home: Option<OsString>, home: Option<OsString>) -> Option<PathBuf> {
    let absolute = |dir: Option<OsString>| dir.map(PathBuf::from).filter(|p| p.is_absolute());
    let base = absolute(xdg_config_home).or_else(|| absolute(home).map(|h| h.join(".config")))?;
    Some(base.join("furikaerukoto").join("config.toml"))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[allow(clippy::unnecessary_wraps)] // reads better at the call sites
    fn os(s: &str) -> Option<OsString> {
        Some(OsString::from(s))
    }

    #[test]
    fn uses_xdg_config_home() {
        assert_eq!(
            config_path(os("/x/cfg"), os("/home/d")),
            Some(PathBuf::from("/x/cfg/furikaerukoto/config.toml"))
        );
    }

    #[test]
    fn falls_back_to_home_when_xdg_is_unset_empty_or_relative() {
        let want = Some(PathBuf::from("/home/d/.config/furikaerukoto/config.toml"));
        assert_eq!(config_path(None, os("/home/d")), want);
        assert_eq!(config_path(os(""), os("/home/d")), want);
        assert_eq!(config_path(os("cfg"), os("/home/d")), want);
    }

    #[test]
    fn none_without_an_absolute_directory() {
        assert_eq!(config_path(None, None), None);
        assert_eq!(config_path(os("cfg"), os("home")), None);
    }
}
