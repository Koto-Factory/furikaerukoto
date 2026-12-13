//! Default clip directory: `$XDG_VIDEOS_DIR/Clips` (#15).
//!
//! The caller reads `user-dirs.dirs` and passes its contents in; parsing
//! follows xdg-user-dirs: `KEY="value"` lines, value `$HOME/…` or absolute,
//! `\"` and `\\` escapes, `#` comments, last assignment wins.

use std::path::{Path, PathBuf};

const VIDEOS_KEY: &str = "XDG_VIDEOS_DIR";

/// `XDG_VIDEOS_DIR` from the contents of `user-dirs.dirs`, if set to a
/// usable value.
#[must_use]
pub fn parse_videos_dir(contents: &str, home: &Path) -> Option<PathBuf> {
    contents
        .lines()
        .rev()
        .find_map(|line| parse_line(line, home))
}

/// The path of one `XDG_VIDEOS_DIR="…"` line, or `None` for any other or
/// invalid line.
fn parse_line(line: &str, home: &Path) -> Option<PathBuf> {
    let rest = line.trim_start().strip_prefix(VIDEOS_KEY)?;
    let rest = rest.trim_start().strip_prefix('=')?;
    let quoted = rest.trim().strip_prefix('"')?;
    let value = unquote(quoted)?;
    if let Some(relative) = value.strip_prefix("$HOME") {
        if relative.is_empty() {
            return Some(home.to_path_buf());
        }
        let relative = relative.strip_prefix('/')?;
        Some(home.join(relative))
    } else if value.starts_with('/') {
        Some(PathBuf::from(value))
    } else {
        None
    }
}

/// Text up to the closing quote, unescaped; `None` if the quote is missing
/// or followed by anything.
fn unquote(quoted: &str) -> Option<String> {
    let mut value = String::new();
    let mut chars = quoted.chars();
    while let Some(c) = chars.next() {
        match c {
            '\\' => value.push(chars.next()?),
            '"' => return chars.as_str().is_empty().then_some(value),
            _ => value.push(c),
        }
    }
    None
}

/// `<videos>/Clips`, where `videos` falls back to `<home>/Videos`.
#[must_use]
pub fn default_clip_dir(videos: Option<PathBuf>, home: &Path) -> PathBuf {
    videos.unwrap_or_else(|| home.join("Videos")).join("Clips")
}

#[cfg(test)]
mod tests {
    use super::*;

    const HOME: &str = "/home/daniel";

    fn parse(contents: &str) -> Option<PathBuf> {
        parse_videos_dir(contents, Path::new(HOME))
    }

    #[test]
    fn reads_home_relative_value() {
        let file = "\
# This file is written by xdg-user-dirs-update
XDG_DESKTOP_DIR=\"$HOME/Desktop\"
XDG_VIDEOS_DIR=\"$HOME/Videos\"
";
        assert_eq!(parse(file), Some(PathBuf::from("/home/daniel/Videos")));
    }

    #[test]
    fn reads_absolute_value() {
        assert_eq!(
            parse("XDG_VIDEOS_DIR=\"/mnt/media/Videos\"\n"),
            Some(PathBuf::from("/mnt/media/Videos"))
        );
    }

    #[test]
    fn localized_and_non_ascii_names_are_kept() {
        assert_eq!(
            parse("XDG_VIDEOS_DIR=\"$HOME/ビデオ\""),
            Some(PathBuf::from("/home/daniel/ビデオ"))
        );
    }

    #[test]
    fn bare_home_means_home() {
        assert_eq!(parse("XDG_VIDEOS_DIR=\"$HOME\""), Some(PathBuf::from(HOME)));
        assert_eq!(
            parse("XDG_VIDEOS_DIR=\"$HOME/\""),
            Some(PathBuf::from(HOME))
        );
    }

    #[test]
    fn missing_key_or_empty_file_gives_none() {
        assert_eq!(parse(""), None);
        assert_eq!(parse("XDG_MUSIC_DIR=\"$HOME/Music\"\n"), None);
    }

    #[test]
    fn comments_and_similar_keys_are_ignored() {
        assert_eq!(parse("# XDG_VIDEOS_DIR=\"/nope\""), None);
        assert_eq!(parse("MY_XDG_VIDEOS_DIR=\"/nope\""), None);
        assert_eq!(parse("XDG_VIDEOS_DIRS=\"/nope\""), None);
    }

    #[test]
    fn surrounding_whitespace_is_tolerated() {
        assert_eq!(
            parse("  XDG_VIDEOS_DIR = \"$HOME/Videos\"  \n"),
            Some(PathBuf::from("/home/daniel/Videos"))
        );
    }

    #[test]
    fn last_assignment_wins() {
        let file = "XDG_VIDEOS_DIR=\"$HOME/A\"\nXDG_VIDEOS_DIR=\"$HOME/B\"\n";
        assert_eq!(parse(file), Some(PathBuf::from("/home/daniel/B")));
    }

    #[test]
    fn invalid_line_is_skipped_and_keeps_earlier_value() {
        // As in xdg-user-dirs' reference lookup: invalid lines are skipped.
        let file = "XDG_VIDEOS_DIR=\"$HOME/A\"\nXDG_VIDEOS_DIR=relative\n";
        assert_eq!(parse(file), Some(PathBuf::from("/home/daniel/A")));
    }

    #[test]
    fn unquoted_relative_or_unterminated_values_are_rejected() {
        assert_eq!(parse("XDG_VIDEOS_DIR=$HOME/Videos"), None);
        assert_eq!(parse("XDG_VIDEOS_DIR=\"Videos\""), None);
        assert_eq!(parse("XDG_VIDEOS_DIR=\"$HOMEVideos\""), None);
        assert_eq!(parse("XDG_VIDEOS_DIR=\"$HOME/Videos"), None);
        assert_eq!(parse("XDG_VIDEOS_DIR=\"\""), None);
        assert_eq!(parse("XDG_VIDEOS_DIR=\"/a\" trailing"), None);
    }

    #[test]
    fn escapes_are_unescaped() {
        assert_eq!(
            parse(r#"XDG_VIDEOS_DIR="$HOME/My \"Clips\" \\ x""#),
            Some(PathBuf::from(r#"/home/daniel/My "Clips" \ x"#))
        );
    }

    #[test]
    fn default_dir_is_clips_under_videos() {
        assert_eq!(
            default_clip_dir(Some(PathBuf::from("/mnt/Videos")), Path::new(HOME)),
            PathBuf::from("/mnt/Videos/Clips")
        );
    }

    #[test]
    fn default_dir_falls_back_to_home_videos() {
        assert_eq!(
            default_clip_dir(None, Path::new(HOME)),
            PathBuf::from("/home/daniel/Videos/Clips")
        );
    }
}
