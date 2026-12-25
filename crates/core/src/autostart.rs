//! "Start with the desktop" (#84, ADR 0014): the XDG autostart entry
//! `~/.config/autostart/fyi.yoroi.Furikaerukoto.desktop`. Where it is, what
//! it says and whether an existing one is on. The window reads and writes
//! the file.

use std::ffi::OsString;
use std::path::{Path, PathBuf};

/// The entry's file name: the app ID, so desktops match it to the menu entry.
pub const FILE_NAME: &str = "fyi.yoroi.Furikaerukoto.desktop";

/// `$XDG_CONFIG_HOME/autostart/<FILE_NAME>`, with the same fallbacks as
/// [`crate::locations::config_path`]. `None` without an absolute directory.
#[must_use]
pub fn path(xdg_config_home: Option<OsString>, home: Option<OsString>) -> Option<PathBuf> {
    let absolute = |dir: Option<OsString>| dir.map(PathBuf::from).filter(|p| p.is_absolute());
    let base = absolute(xdg_config_home).or_else(|| absolute(home).map(|h| h.join(".config")))?;
    Some(base.join("autostart").join(FILE_NAME))
}

/// The entry that starts `program` in the tray, without its window.
///
/// `None` if a desktop entry cannot name `program`: it is not absolute, not
/// UTF-8, or has a control character or `=` in it.
#[must_use]
pub fn entry(program: &Path) -> Option<String> {
    let program = program.to_str().filter(|_| program.is_absolute())?;
    if program.contains(|c: char| c.is_control() || c == '=') {
        return None;
    }
    // A string value: only the backslash is special.
    let string = |s: &str| s.replace('\\', r"\\");
    // Inside the quotes of an `Exec` argument.
    let mut quoted = String::with_capacity(program.len());
    for c in program.chars() {
        match c {
            '"' | '`' | '$' | '\\' => quoted.extend(['\\', c]),
            '%' => quoted.push_str("%%"),
            c => quoted.push(c),
        }
    }
    Some(format!(
        "[Desktop Entry]\n\
         Type=Application\n\
         Name=furikaerukoto\n\
         Comment=Instant replay, started in the tray\n\
         Exec=\"{}\" --background\n\
         TryExec={}\n\
         Icon=fyi.yoroi.Furikaerukoto\n\
         Terminal=false\n",
        string(&quoted),
        string(program),
    ))
}

/// Whether an existing entry starts the app. Desktops can turn one off
/// without deleting it: `Hidden=true` (the autostart spec) or
/// `X-GNOME-Autostart-enabled=false`.
#[must_use]
pub fn is_on(entry: &str) -> bool {
    let mut in_group = false;
    let mut seen = false;
    for line in entry.lines().map(str::trim) {
        if line.starts_with('[') {
            in_group = line == "[Desktop Entry]";
            seen |= in_group;
        } else if in_group && let Some((key, value)) = line.split_once('=') {
            match (key.trim_end(), value.trim_start()) {
                ("Hidden", "true") | ("X-GNOME-Autostart-enabled", "false") => return false,
                _ => {}
            }
        }
    }
    seen
}

#[cfg(test)]
mod tests {
    use super::*;

    fn value<'a>(entry: &'a str, key: &str) -> &'a str {
        let mut found = entry
            .lines()
            .filter_map(|l| l.split_once('='))
            .filter(|(k, _)| *k == key);
        let (_, value) = found.next().unwrap_or_else(|| panic!("no {key}"));
        assert!(found.next().is_none(), "{key} twice");
        value
    }

    fn exec(program: &str) -> String {
        value(&entry(Path::new(program)).unwrap(), "Exec").to_owned()
    }

    #[test]
    fn lives_in_the_autostart_folder() {
        assert_eq!(
            path(Some("/x/cfg".into()), Some("/home/d".into())),
            Some("/x/cfg/autostart/fyi.yoroi.Furikaerukoto.desktop".into())
        );
        let home = Some("/home/d/.config/autostart/fyi.yoroi.Furikaerukoto.desktop".into());
        assert_eq!(path(None, Some("/home/d".into())), home);
        assert_eq!(path(Some("rel".into()), Some("/home/d".into())), home);
        assert_eq!(path(None, None), None);
    }

    #[test]
    fn starts_in_the_background() {
        assert_eq!(
            exec("/usr/bin/furikaerukoto-ui"),
            "\"/usr/bin/furikaerukoto-ui\" --background"
        );
    }

    #[test]
    fn is_a_named_application_entry() {
        let entry = entry(Path::new("/usr/bin/furikaerukoto-ui")).unwrap();
        assert!(entry.starts_with("[Desktop Entry]\n"), "{entry}");
        assert!(entry.ends_with('\n'));
        assert_eq!(value(&entry, "Type"), "Application");
        assert_eq!(value(&entry, "Name"), "furikaerukoto");
        assert_eq!(value(&entry, "Icon"), "fyi.yoroi.Furikaerukoto");
    }

    /// After an uninstall the entry stays in the user's home; `TryExec`
    /// makes desktops skip it.
    #[test]
    fn is_skipped_once_the_program_is_gone() {
        let entry = entry(Path::new("/usr/bin/furikaerukoto-ui")).unwrap();
        assert_eq!(value(&entry, "TryExec"), "/usr/bin/furikaerukoto-ui");
    }

    /// The spec escapes twice: `Exec` quoting, then the string value.
    #[test]
    fn quotes_special_characters() {
        assert_eq!(exec("/a b/ui"), r#""/a b/ui" --background"#);
        assert_eq!(exec("/100%/ui"), r#""/100%%/ui" --background"#);
        assert_eq!(exec("/a$b/ui"), r#""/a\\$b/ui" --background"#);
        assert_eq!(exec("/a`b/ui"), r#""/a\\`b/ui" --background"#);
        assert_eq!(exec("/a\"b/ui"), r#""/a\\"b/ui" --background"#);
        assert_eq!(exec("/a\\b/ui"), r#""/a\\\\b/ui" --background"#);
        let entry = entry(Path::new("/a\\b %/ui")).unwrap();
        assert_eq!(value(&entry, "TryExec"), r"/a\\b %/ui");
    }

    #[test]
    fn refuses_programs_an_entry_cannot_name() {
        use std::os::unix::ffi::OsStrExt;
        for bad in [
            "furikaerukoto-ui",
            "",
            "/a\nHidden=x/ui",
            "/a\tb",
            "/a=b/ui",
        ] {
            assert_eq!(entry(Path::new(bad)), None, "{bad:?}");
        }
        let bytes = std::ffi::OsStr::from_bytes(b"/a\xff/ui");
        assert_eq!(entry(Path::new(bytes)), None);
    }

    #[test]
    fn our_own_entry_is_on() {
        assert!(is_on(
            &entry(Path::new("/usr/bin/furikaerukoto-ui")).unwrap()
        ));
    }

    #[test]
    fn desktops_can_turn_it_off() {
        assert!(!is_on("[Desktop Entry]\nExec=x\nHidden=true\n"));
        assert!(!is_on("[Desktop Entry]\nExec=x\n Hidden = true \n"));
        assert!(!is_on("[Desktop Entry]\nX-GNOME-Autostart-enabled=false\n"));
        assert!(is_on(
            "[Desktop Entry]\nHidden=false\nX-GNOME-Autostart-enabled=true\n"
        ));
    }

    #[test]
    fn only_the_desktop_entry_group_counts() {
        assert!(is_on(
            "# Hidden=true\n[Desktop Entry]\nExec=x\n[Desktop Action a]\nHidden=true\n"
        ));
        assert!(!is_on(""), "an empty file starts nothing");
        assert!(!is_on("Hidden=false\n"));
    }
}
