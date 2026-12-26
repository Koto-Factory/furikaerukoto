//! What the save popup shows (#68). No Qt here: the bridge feeds a
//! [`SaveResult`] in and copies the [`PopupView`] out.

use std::path::Path;

use crate::library::{format_length, format_size};

/// The outcome of a save, from any source (hotkey, CLI, window).
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum SaveResult {
    /// The clip is in place.
    Saved {
        /// Absolute path of the clip.
        path: String,
        /// Length, once the backend knows it.
        duration_ms: Option<u64>,
        /// File size, once the backend knows it.
        size_bytes: Option<u64>,
    },
    /// The save failed.
    Failed {
        /// The daemon's reason.
        reason: String,
    },
}

/// The popup's texts.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct PopupView {
    /// Whether this is the failure variant.
    pub failed: bool,
    /// `saved!` or `not saved`.
    pub title: String,
    /// `0:30 · 48 mb · DP-1`, or the reason a save failed.
    pub detail: String,
    /// The clip's folder, home shortened to `~`; empty on failure.
    pub place: String,
}

/// The popup for `result`; `screen` is the one the clip shows, `home` is
/// `$HOME`, if set.
#[must_use]
pub fn popup_view(result: &SaveResult, screen: &str, home: Option<&str>) -> PopupView {
    match result {
        SaveResult::Saved {
            path,
            duration_ms,
            size_bytes,
        } => {
            let file = Path::new(path);
            let mut parts = Vec::new();
            if let Some(ms) = duration_ms {
                parts.push(format_length(*ms));
            }
            if let Some(bytes) = size_bytes {
                parts.push(format_size(*bytes));
            }
            if parts.is_empty() {
                parts.extend(file.file_name().map(|n| n.to_string_lossy().into_owned()));
            }
            parts.push(screen.to_owned());
            let detail = parts.join(" · ");
            let folder = file.parent().unwrap_or(Path::new("/"));
            PopupView {
                failed: false,
                title: "saved!".to_owned(),
                detail,
                place: shorten_home(folder, home),
            }
        }
        SaveResult::Failed { reason } => {
            let line = reason.trim().lines().next().unwrap_or("").trim();
            PopupView {
                failed: true,
                title: "not saved".to_owned(),
                detail: if line.is_empty() {
                    "unknown error".to_owned()
                } else {
                    line.to_owned()
                },
                place: String::new(),
            }
        }
    }
}

/// `folder` with a leading `home` replaced by `~`, matching whole path
/// components only.
fn shorten_home(folder: &Path, home: Option<&str>) -> String {
    let shown = folder.to_string_lossy().into_owned();
    let Some(home) = home.map(Path::new) else {
        return shown;
    };
    if home == Path::new("/") {
        return shown;
    }
    match folder.strip_prefix(home) {
        Ok(rest) if rest.as_os_str().is_empty() => "~".to_owned(),
        Ok(rest) => format!("~/{}", rest.to_string_lossy()),
        Err(_) => shown,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn saved(path: &str, duration_ms: Option<u64>, size_bytes: Option<u64>) -> SaveResult {
        SaveResult::Saved {
            path: path.to_owned(),
            duration_ms,
            size_bytes,
        }
    }

    #[test]
    fn saved_shows_length_size_and_folder() {
        let v = popup_view(
            &saved(
                "/home/u/Videos/Clips/Clip_2026-12-14_21-42-07.mp4",
                Some(30_000),
                Some(48_000_000),
            ),
            "DP-1",
            Some("/home/u"),
        );
        assert_eq!(
            v,
            PopupView {
                failed: false,
                title: "saved!".to_owned(),
                detail: "0:30 · 48 mb · DP-1".to_owned(),
                place: "~/Videos/Clips".to_owned(),
            }
        );
    }

    #[test]
    fn unknown_parts_are_left_out() {
        let p = "/home/u/Videos/Clips/x.mp4";
        let home = Some("/home/u");
        assert_eq!(
            popup_view(&saved(p, Some(30_000), None), "DP-1", home).detail,
            "0:30 · DP-1"
        );
        assert_eq!(
            popup_view(&saved(p, None, Some(48_000_000)), "DP-1", home).detail,
            "48 mb · DP-1"
        );
        assert_eq!(
            popup_view(&saved(p, None, None), "DP-1", home).detail,
            "x.mp4 · DP-1"
        );
    }

    #[test]
    fn home_is_shortened_only_as_a_whole_component() {
        let place = |path: &str, home: Option<&str>| {
            popup_view(&saved(path, None, None), "DP-1", home).place
        };
        assert_eq!(place("/home/u/Clips/a.mp4", Some("/home/u")), "~/Clips");
        assert_eq!(place("/home/u/Clips/a.mp4", Some("/home/u/")), "~/Clips");
        assert_eq!(place("/home/u/a.mp4", Some("/home/u")), "~");
        assert_eq!(
            place("/home/user2/Clips/a.mp4", Some("/home/u")),
            "/home/user2/Clips"
        );
        assert_eq!(place("/srv/Clips/a.mp4", Some("/home/u")), "/srv/Clips");
        assert_eq!(place("/srv/Clips/a.mp4", None), "/srv/Clips");
        assert_eq!(place("/a.mp4", Some("/")), "/");
    }

    #[test]
    fn failure_shows_first_line_of_reason() {
        let v = popup_view(
            &SaveResult::Failed {
                reason: "  recording is not running\nmore detail ".to_owned(),
            },
            "DP-1",
            Some("/home/u"),
        );
        assert_eq!(
            v,
            PopupView {
                failed: true,
                title: "not saved".to_owned(),
                detail: "recording is not running".to_owned(),
                place: String::new(),
            }
        );
    }

    #[test]
    fn failure_without_reason() {
        let v = popup_view(
            &SaveResult::Failed {
                reason: " ".to_owned(),
            },
            "DP-1",
            None,
        );
        assert_eq!(v.detail, "unknown error");
    }
}
