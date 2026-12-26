//! The grey or green app icon for everything that looks the icon up by name: the
//! application menu, notifications (#129, #139, ADR 0028). It lies in the user's
//! icon folder, which hides the packaged one.

use std::ffi::OsString;
use std::path::{Path, PathBuf};
use std::{fs, io};

use furikaerukoto_core::config::ColorScheme;

/// The icon in greys, as it is written.
const MONOCHROME: &str = include_str!("../icons/monochrome.svg");

/// The icon in greens, as it is written.
const FOREST: &str = include_str!("../icons/forest.svg");

/// Every icon a release has written, so an old one is still known as ours.
/// When one of the files changes, its old content belongs here too.
const OURS: [&str; 2] = [MONOCHROME, FOREST];

/// Where the user's own icon for the app is looked up. `None` without an
/// absolute `XDG_DATA_HOME` or `HOME`.
#[must_use]
pub fn icon_path(xdg_data_home: Option<OsString>, home: Option<OsString>) -> Option<PathBuf> {
    let absolute = |dir: Option<OsString>| dir.map(PathBuf::from).filter(|p| p.is_absolute());
    let base =
        absolute(xdg_data_home).or_else(|| absolute(home).map(|h| h.join(".local/share")))?;
    Some(base.join("icons/hicolor/scalable/apps/fyi.yoroi.Furikaerukoto.svg"))
}

/// Puts the icon at `path` for `scheme`, or takes it away. A file that is
/// not ours stays as it is. Returns whether anything changed.
///
/// # Errors
/// The file cannot be read, written or removed.
pub fn sync(path: &Path, scheme: ColorScheme) -> io::Result<bool> {
    let ours = match fs::symlink_metadata(path) {
        Err(e) if e.kind() == io::ErrorKind::NotFound => None,
        Err(e) => return Err(e),
        // A link or a folder is the user's.
        Ok(meta) if !meta.is_file() => return Ok(false),
        Ok(_) => {
            let found = fs::read(path)?;
            match OURS.iter().find(|icon| icon.as_bytes() == found) {
                Some(icon) => Some(*icon),
                None => return Ok(false),
            }
        }
    };
    let wanted = match scheme {
        ColorScheme::Indigo => None,
        ColorScheme::Monochrome => Some(MONOCHROME),
        ColorScheme::Forest => Some(FOREST),
    };
    if ours == wanted {
        return Ok(false);
    }
    match wanted {
        None => fs::remove_file(path)?,
        Some(icon) => write(path, icon)?,
    }
    Ok(true)
}

/// In one step: nobody sees half an icon.
fn write(path: &Path, icon: &str) -> io::Result<()> {
    if let Some(dir) = path.parent() {
        fs::create_dir_all(dir)?;
    }
    // Not `*.svg`, so no desktop takes it for an icon.
    let part = path.with_extension("svg.part");
    fs::write(&part, icon)
        .and_then(|()| fs::rename(&part, path))
        .inspect_err(|_| {
            let _ = fs::remove_file(&part);
        })
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::atomic::{AtomicU32, Ordering};

    use ColorScheme::{Forest, Indigo, Monochrome};

    /// A fresh directory under the system temp dir, removed on drop.
    struct TempDir(PathBuf);

    impl TempDir {
        fn new() -> Self {
            static NEXT: AtomicU32 = AtomicU32::new(0);
            let dir = std::env::temp_dir().join(format!(
                "furikaerukoto-icon-{}-{}",
                std::process::id(),
                NEXT.fetch_add(1, Ordering::Relaxed)
            ));
            fs::create_dir_all(&dir).unwrap();
            Self(dir)
        }

        /// In a folder that does not exist yet.
        fn icon(&self) -> PathBuf {
            self.0.join("apps/app.svg")
        }
    }

    impl Drop for TempDir {
        fn drop(&mut self) {
            let _ = fs::remove_dir_all(&self.0);
        }
    }

    #[test]
    fn it_comes_with_monochrome_and_goes_with_indigo() {
        let dir = TempDir::new();
        let path = dir.icon();
        assert!(!sync(&path, Indigo).unwrap());
        assert!(!path.parent().unwrap().exists());
        assert!(sync(&path, Monochrome).unwrap());
        assert_eq!(fs::read_to_string(&path).unwrap(), MONOCHROME);
        assert!(!sync(&path, Monochrome).unwrap());
        // Nothing else is left in the folder.
        assert_eq!(fs::read_dir(path.parent().unwrap()).unwrap().count(), 1);
        assert!(sync(&path, Indigo).unwrap());
        assert!(!path.exists());
    }

    #[test]
    fn each_scheme_replaces_the_icon_of_the_other() {
        let dir = TempDir::new();
        let path = dir.icon();
        for (scheme, icon) in [(Forest, FOREST), (Monochrome, MONOCHROME), (Forest, FOREST)] {
            assert!(sync(&path, scheme).unwrap());
            assert_eq!(fs::read_to_string(&path).unwrap(), icon);
            assert!(!sync(&path, scheme).unwrap());
        }
        assert!(sync(&path, Indigo).unwrap());
        assert!(!path.exists());
    }

    #[test]
    fn the_users_own_icon_stays() {
        let dir = TempDir::new();
        let path = dir.icon();
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        fs::write(&path, "<svg>mine</svg>").unwrap();
        for scheme in ColorScheme::ALL {
            assert!(!sync(&path, scheme).unwrap());
            assert_eq!(fs::read_to_string(&path).unwrap(), "<svg>mine</svg>");
        }
    }

    #[test]
    fn a_link_is_the_users_even_to_the_same_icon() {
        let dir = TempDir::new();
        let path = dir.icon();
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        let target = dir.0.join("mine.svg");
        fs::write(&target, MONOCHROME).unwrap();
        std::os::unix::fs::symlink(&target, &path).unwrap();
        assert!(!sync(&path, Indigo).unwrap());
        assert!(path.is_symlink() && target.exists());
    }

    #[test]
    fn a_failed_write_is_an_error() {
        let dir = TempDir::new();
        fs::write(dir.0.join("apps"), "in the way").unwrap();
        assert!(sync(&dir.icon(), Monochrome).is_err());
    }

    #[test]
    fn the_folder_follows_the_xdg_rules() {
        let icon = "icons/hicolor/scalable/apps/fyi.yoroi.Furikaerukoto.svg";
        let path = |data: Option<&str>, home: Option<&str>| {
            icon_path(data.map(Into::into), home.map(Into::into))
        };
        assert_eq!(
            path(Some("/d"), Some("/h")),
            Some(Path::new("/d").join(icon))
        );
        let fallback = Some(Path::new("/h/.local/share").join(icon));
        assert_eq!(path(None, Some("/h")), fallback);
        assert_eq!(path(Some("relative"), Some("/h")), fallback);
        assert_eq!(path(None, None), None);
    }

    /// The drawing without its colours, and the colours.
    fn split(svg: &str) -> (String, Vec<String>) {
        let mut parts = svg.split("fill=\"#");
        let mut shapes = parts.next().unwrap().to_owned();
        let mut colours = Vec::new();
        for part in parts {
            colours.push(part[..6].to_owned());
            shapes.push_str(&part[6..]);
        }
        (shapes, colours)
    }

    #[test]
    fn every_icon_has_the_shapes_of_the_packaged_one() {
        let packaged =
            include_str!("../../../data/icons/hicolor/scalable/apps/fyi.yoroi.Furikaerukoto.svg");
        for icon in OURS {
            let (shapes, colours) = split(icon);
            assert_eq!(shapes, split(packaged).0);
            assert_eq!(colours.len(), 4);
        }
    }

    #[test]
    fn the_monochrome_icon_has_no_colour_but_greys() {
        let (_, colours) = split(MONOCHROME);
        for c in colours {
            assert!(c[..2] == c[2..4] && c[2..4] == c[4..], "#{c} is not grey");
        }
    }
}
