//! Changing one key in the text of `config.toml` (#96, ADR 0019). Comments,
//! order and every other key stay as they are, and the result is always a
//! file [`Config::from_toml`] accepts. No file system here.

use toml::de::DeTable;
use toml_edit::{DocumentMut, Item, Table, Value};

use crate::config::{Config, ConfigError};

/// A value to write.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Setting {
    /// A number.
    Integer(u32),
    /// On or off.
    Boolean(bool),
    /// A string.
    Text(String),
}

/// `text` with `table.key` set to `value`, or without it for `None` (the
/// key's default applies then).
///
/// # Errors
/// `text` is not a valid configuration, or would not be one with `value`.
pub fn edit(
    text: &str,
    table: &str,
    key: &str,
    value: Option<&Setting>,
) -> Result<String, ConfigError> {
    // An invalid file is the user's to repair: never guess at it.
    Config::from_toml(text)?;
    let edited = match value {
        Some(value) => set(text, table, key, value)?,
        None => unset(text, table, key)?,
    };
    Config::from_toml(&edited)?;
    Ok(edited)
}

fn parse(text: &str) -> Result<DocumentMut, ConfigError> {
    // `from_toml` accepted the text, so this is not expected to fail.
    text.parse().map_err(|e: toml_edit::TomlError| ConfigError {
        key: None,
        line: None,
        reason: format!("cannot edit the file: {}", e.message()),
    })
}

fn set(text: &str, table: &str, key: &str, value: &Setting) -> Result<String, ConfigError> {
    let mut doc = parse(text)?;
    if doc.get(table).is_none() {
        let mut new = Table::new();
        if !text.is_empty() {
            new.decor_mut().set_prefix("\n");
        }
        doc.insert(table, Item::Table(new));
    }
    let Some(entries) = doc[table].as_table_like_mut() else {
        unreachable!("from_toml accepts only tables");
    };
    match entries.get_mut(key).and_then(Item::as_value_mut) {
        Some(old) if same(old, value) => return Ok(text.to_owned()),
        Some(old) => {
            let decor = old.decor().clone();
            *old = to_toml(value);
            *old.decor_mut() = decor;
        }
        None => {
            entries.insert(key, Item::Value(to_toml(value)));
        }
    }
    Ok(doc.to_string())
}

fn unset(text: &str, table: &str, key: &str) -> Result<String, ConfigError> {
    if let Some(line) = own_line(text, table, key) {
        return Ok(format!("{}{}", &text[..line.start], &text[line.end..]));
    }
    let mut doc = parse(text)?;
    let removed = doc
        .get_mut(table)
        .and_then(Item::as_table_like_mut)
        .and_then(|entries| entries.remove(key));
    Ok(match removed {
        Some(_) => doc.to_string(),
        None => text.to_owned(),
    })
}

/// The bytes of the line(s) `table.key` has to itself, with the comment
/// behind it. `None` for inline and dotted tables, or without the key.
/// `toml_edit` counts the comments above a key as part of it and would
/// remove them too; cutting the line keeps them.
fn own_line(text: &str, table: &str, key: &str) -> Option<std::ops::Range<usize>> {
    let root = DeTable::parse(text).ok()?;
    let entries = root.get_ref().get(table)?.get_ref().as_table()?;
    let (name, value) = entries.get_key_value(key)?;
    let start = text[..name.span().start].rfind('\n').map_or(0, |i| i + 1);
    let after = value.span().end;
    let end = text[after..]
        .find('\n')
        .map_or(text.len(), |i| after + i + 1);
    let before = text[start..name.span().start].trim();
    let behind = text[after..end].trim();
    (before.is_empty() && (behind.is_empty() || behind.starts_with('#'))).then_some(start..end)
}

fn same(old: &Value, new: &Setting) -> bool {
    match new {
        Setting::Integer(n) => old.as_integer() == Some(i64::from(*n)),
        Setting::Boolean(b) => old.as_bool() == Some(*b),
        Setting::Text(s) => old.as_str() == Some(s),
    }
}

fn to_toml(value: &Setting) -> Value {
    match value {
        Setting::Integer(n) => i64::from(*n).into(),
        Setting::Boolean(b) => (*b).into(),
        Setting::Text(s) => s.as_str().into(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn int(text: &str, table: &str, key: &str, n: u32) -> String {
        edit(text, table, key, Some(&Setting::Integer(n))).unwrap()
    }

    fn unset(text: &str, table: &str, key: &str) -> String {
        edit(text, table, key, None).unwrap()
    }

    #[test]
    fn an_empty_file_gets_only_the_key() {
        assert_eq!(
            int("", "video", "framerate", 30),
            "[video]\nframerate = 30\n"
        );
    }

    #[test]
    fn every_kind_of_value() {
        let set = |t, k, v| edit("", t, k, Some(&v)).unwrap();
        assert_eq!(
            set("audio", "system", Setting::Boolean(false)),
            "[audio]\nsystem = false\n"
        );
        assert_eq!(
            set("video", "codec", Setting::Text("h264".into())),
            "[video]\ncodec = \"h264\"\n"
        );
        assert_eq!(
            set("video", "encoder", Setting::Text("software".into())),
            "[video]\nencoder = \"software\"\n"
        );
        let odd = "/clips/a \"b\" \\ ü";
        let text = set("clips", "directory", Setting::Text(odd.into()));
        let dir = Config::from_toml(&text).unwrap().clips.directory;
        assert_eq!(dir.as_deref(), Some(std::path::Path::new(odd)));
    }

    #[test]
    fn only_the_value_changes() {
        let text = "# mine\n\n[video]  # encoder\n  framerate = 60   # smooth\ncodec = 'h264'\n\n# sound\n[audio]\nsystem = true\n# end\n";
        assert_eq!(
            int(text, "video", "framerate", 30),
            text.replace("60 ", "30 ")
        );
    }

    #[test]
    fn a_new_key_joins_its_table() {
        let text = "[video]\nframerate = 60\n\n[audio]\nsystem = true\n";
        assert_eq!(
            int(text, "video", "bitrate_kbps", 8000),
            "[video]\nframerate = 60\nbitrate_kbps = 8000\n\n[audio]\nsystem = true\n"
        );
    }

    #[test]
    fn a_new_table_goes_to_the_end() {
        let text = "# mine\n[video]\nframerate = 60\n";
        assert_eq!(
            int(text, "buffer", "seconds", 30),
            "# mine\n[video]\nframerate = 60\n\n[buffer]\nseconds = 30\n"
        );
    }

    #[test]
    fn a_file_of_comments_keeps_them() {
        let got = int("# notes\n", "buffer", "seconds", 30);
        assert!(got.contains("# notes\n"), "{got}");
        assert!(got.contains("[buffer]\nseconds = 30\n"), "{got}");
    }

    #[test]
    fn inline_and_dotted_tables_keep_their_form() {
        let text = "audio = { system = false }\nvideo.framerate = 60\n";
        let got = edit(text, "audio", "microphone", Some(&Setting::Boolean(false))).unwrap();
        let got = int(&got, "video", "bitrate_kbps", 8000);
        let config = Config::from_toml(&got).unwrap();
        assert!(!config.audio.system && !config.audio.microphone, "{got}");
        assert_eq!(config.video.bitrate_kbps, 8000, "{got}");
        assert_eq!(config.video.framerate, 60, "{got}");
        assert!(!got.contains('['), "{got}");
    }

    #[test]
    fn the_same_value_changes_nothing() {
        // Not rewritten as 40000.
        let text = "[video]\nbitrate_kbps = 40_000\n";
        assert_eq!(int(text, "video", "bitrate_kbps", 40_000), text);
    }

    #[test]
    fn removing_a_key_keeps_the_comments_above_it() {
        let text = "[buffer]\n# my limits\nmemory_cap_mb = 500 # MB\n\n[video]\nframerate = 60\n";
        assert_eq!(
            unset(text, "buffer", "memory_cap_mb"),
            "[buffer]\n# my limits\n\n[video]\nframerate = 60\n"
        );
        // Without a final newline.
        assert_eq!(
            unset(
                "[buffer]\n# x\nmemory_cap_mb = 500",
                "buffer",
                "memory_cap_mb"
            ),
            "[buffer]\n# x\n"
        );
    }

    #[test]
    fn removing_from_inline_and_dotted_tables() {
        for text in [
            "buffer = { seconds = 30, memory_cap_mb = 500 }\n",
            "buffer.seconds = 30\nbuffer.memory_cap_mb = 500\n",
        ] {
            let got = unset(text, "buffer", "memory_cap_mb");
            let buffer = Config::from_toml(&got).unwrap().buffer;
            assert_eq!((buffer.seconds, buffer.memory_cap_mb), (30, None), "{got}");
        }
    }

    #[test]
    fn removing_a_missing_key_changes_nothing() {
        for text in ["", "# x\n", "[buffer]\nseconds = 30\n"] {
            assert_eq!(unset(text, "buffer", "memory_cap_mb"), text);
        }
    }

    #[test]
    fn a_value_the_daemon_would_reject_is_an_error() {
        let e = edit("", "video", "framerate", Some(&Setting::Integer(500))).unwrap_err();
        assert_eq!(e.key.as_deref(), Some("video.framerate"));
        assert_eq!(e.reason, "must be between 1 and 240, got 500");
        let relative = Setting::Text("Videos".into());
        let e = edit("", "clips", "directory", Some(&relative)).unwrap_err();
        assert_eq!(e.key.as_deref(), Some("clips.directory"));
        assert!(edit("", "video", "nope", Some(&Setting::Integer(1))).is_err());
    }

    #[test]
    fn an_invalid_file_is_an_error_even_if_the_edit_would_fix_it() {
        let text = "[video]\nframerate = 500\n";
        let e = edit(text, "video", "framerate", Some(&Setting::Integer(60))).unwrap_err();
        assert_eq!(
            (e.key.as_deref(), e.line),
            (Some("video.framerate"), Some(2))
        );
    }
}
