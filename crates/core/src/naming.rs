//! File names for saved clips (#15) and the temporary files of a save (#140).
//!
//! Names are `Clip_YYYY-MM-DD_HH-MM-SS.mp4` in local time. Further clips in
//! the same second get a zero-padded counter: `…_02.mp4`, `…_03.mp4`. Byte-wise
//! name order equals save order (`.` sorts before `_`).

/// A local wall-clock time, to the second. The caller converts from its clock.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct LocalDateTime {
    /// Year; sort order holds for 0..=9999.
    pub year: i16,
    /// Month, 1..=12.
    pub month: u8,
    /// Day of month, 1..=31.
    pub day: u8,
    /// Hour, 0..=23.
    pub hour: u8,
    /// Minute, 0..=59.
    pub minute: u8,
    /// Second, 0..=59.
    pub second: u8,
}

/// Name of the `n`-th clip saved at `time`: `n` 0 or 1 gives the base name,
/// `n` >= 2 adds a `_NN` suffix (at least two digits).
#[must_use]
pub fn clip_file_name(time: &LocalDateTime, n: u32) -> String {
    let LocalDateTime {
        year,
        month,
        day,
        hour,
        minute,
        second,
    } = *time;
    let base = format!("Clip_{year:04}-{month:02}-{day:02}_{hour:02}-{minute:02}-{second:02}");
    if n < 2 {
        format!("{base}.mp4")
    } else {
        format!("{base}_{n:02}.mp4")
    }
}

/// Candidate names for a clip saved at `time`: the base name, then `_02`,
/// `_03`, … without end. Take the first one that is free.
pub fn clip_file_names(time: LocalDateTime) -> impl Iterator<Item = String> {
    (1..).map(move |n| clip_file_name(&time, n))
}

/// The save time in a name [`clip_file_name`] made, with or without the
/// `.mp4` extension; `None` for any other name, such as a clip the user
/// renamed (ADR 0008).
#[must_use]
pub fn parse_clip_file_name(name: &str) -> Option<LocalDateTime> {
    let stem = name.strip_suffix(".mp4").unwrap_or(name);
    let rest = stem.strip_prefix("Clip_")?;
    // `YYYY-MM-DD_HH-MM-SS` is 19 bytes; a counter follows as `_NN…`.
    let (stamp, counter) = rest.split_at_checked(19)?;
    if !counter.is_empty() {
        let digits = counter.strip_prefix('_')?;
        if digits.is_empty() || !digits.bytes().all(|b| b.is_ascii_digit()) {
            return None;
        }
    }
    let b = stamp.as_bytes();
    let separators = [(4, b'-'), (7, b'-'), (10, b'_'), (13, b'-'), (16, b'-')];
    if separators.iter().any(|&(i, c)| b[i] != c) {
        return None;
    }
    let num = |range: std::ops::Range<usize>| -> Option<u16> {
        let digits = &stamp[range];
        if digits.bytes().all(|b| b.is_ascii_digit()) {
            digits.parse().ok()
        } else {
            None
        }
    };
    let time = LocalDateTime {
        year: i16::try_from(num(0..4)?).ok()?,
        month: u8::try_from(num(5..7)?).ok()?,
        day: u8::try_from(num(8..10)?).ok()?,
        hour: u8::try_from(num(11..13)?).ok()?,
        minute: u8::try_from(num(14..16)?).ok()?,
        second: u8::try_from(num(17..19)?).ok()?,
    };
    let valid = (1..=12).contains(&time.month)
        && (1..=31).contains(&time.day)
        && time.hour < 24
        && time.minute < 60
        && time.second < 60;
    valid.then_some(time)
}

/// Which temporary file: the `n`-th one of process `pid`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct TempId {
    /// The process that writes it.
    pub pid: u32,
    /// Counts up from 0 in that process.
    pub n: u64,
}

/// Hidden name of a clip that is written but has no final name yet.
#[must_use]
pub fn saving_file_name(id: TempId) -> String {
    let TempId { pid, n } = id;
    format!(".saving-{pid}-{n}.mp4")
}

/// Hidden name under which the remux writes the file `target`.
#[must_use]
pub fn part_file_name(target: &str, id: TempId) -> String {
    let TempId { pid, n } = id;
    format!(".{target}.{pid}-{n}.part")
}

/// The save a temporary file belongs to: the id in a [`saving_file_name`],
/// alone or as the target of a [`part_file_name`]. `None` for any other name.
#[must_use]
pub fn parse_saving_file_name(name: &str) -> Option<TempId> {
    let parse_id = |id: &str| {
        let (pid, n) = id.split_once('-')?;
        Some(TempId {
            pid: pid.parse().ok()?,
            n: n.parse().ok()?,
        })
    };
    let saving = if let Some(part) = name.strip_suffix(".part") {
        let (target, id) = part.strip_prefix('.')?.rsplit_once('.')?;
        parse_id(id)?;
        target
    } else {
        name
    };
    parse_id(saving.strip_prefix(".saving-")?.strip_suffix(".mp4")?)
}

/// Why a name cannot be a clip's file name.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum NameError {
    /// Nothing but spaces.
    Empty,
    /// Starts with a dot: the file would be hidden.
    Hidden,
    /// Contains `/`, a NUL or another control character.
    InvalidCharacter,
    /// Longer than a file name may be (255 bytes with `.mp4`).
    TooLong,
}

impl std::fmt::Display for NameError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(match self {
            Self::Empty => "the name is empty",
            Self::Hidden => "the name cannot start with a dot",
            Self::InvalidCharacter => "the name cannot contain / or control characters",
            Self::TooLong => "the name is too long",
        })
    }
}

impl std::error::Error for NameError {}

/// The file name for a clip the user names `name` (ADR 0008: the name lives
/// in the file name): trimmed, with `.mp4` appended unless it already ends
/// in it (any case).
///
/// # Errors
/// [`NameError`] if the result is not a usable, visible file name.
pub fn clip_file_name_for(name: &str) -> Result<String, NameError> {
    let name = name.trim();
    if name.is_empty() {
        return Err(NameError::Empty);
    }
    if name.starts_with('.') {
        return Err(NameError::Hidden);
    }
    if name.chars().any(|c| c == '/' || c.is_control()) {
        return Err(NameError::InvalidCharacter);
    }
    let has_extension = name.len() > 4
        && name.is_char_boundary(name.len() - 4)
        && name[name.len() - 4..].eq_ignore_ascii_case(".mp4");
    let file = if has_extension {
        name.to_owned()
    } else {
        format!("{name}.mp4")
    };
    if file.len() > 255 {
        return Err(NameError::TooLong);
    }
    Ok(file)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn t(year: i16, month: u8, day: u8, hour: u8, minute: u8, second: u8) -> LocalDateTime {
        LocalDateTime {
            year,
            month,
            day,
            hour,
            minute,
            second,
        }
    }

    #[test]
    fn base_name_is_zero_padded_local_time() {
        assert_eq!(
            clip_file_name(&t(2026, 12, 13, 14, 5, 9), 1),
            "Clip_2026-12-13_14-05-09.mp4"
        );
        assert_eq!(
            clip_file_name(&t(2027, 1, 2, 3, 4, 5), 1),
            "Clip_2027-01-02_03-04-05.mp4"
        );
    }

    #[test]
    fn zero_also_gives_base_name() {
        let time = t(2026, 12, 13, 14, 5, 9);
        assert_eq!(clip_file_name(&time, 0), clip_file_name(&time, 1));
    }

    #[test]
    fn later_clips_in_same_second_get_padded_counter() {
        let time = t(2026, 12, 13, 14, 5, 9);
        assert_eq!(clip_file_name(&time, 2), "Clip_2026-12-13_14-05-09_02.mp4");
        assert_eq!(clip_file_name(&time, 99), "Clip_2026-12-13_14-05-09_99.mp4");
        assert_eq!(
            clip_file_name(&time, 100),
            "Clip_2026-12-13_14-05-09_100.mp4"
        );
    }

    #[test]
    fn candidates_start_with_base_name_and_are_distinct() {
        let names: Vec<String> = clip_file_names(t(2026, 12, 13, 14, 5, 9))
            .take(150)
            .collect();
        assert_eq!(names[0], "Clip_2026-12-13_14-05-09.mp4");
        assert_eq!(names[1], "Clip_2026-12-13_14-05-09_02.mp4");
        let unique: std::collections::HashSet<_> = names.iter().collect();
        assert_eq!(unique.len(), names.len());
    }

    #[test]
    fn byte_order_of_names_is_save_order() {
        // In save order: across years, months, days, hours, minutes,
        // seconds, and up to 99 clips within one second.
        let mut saved = Vec::new();
        for time in [
            t(999, 12, 31, 23, 59, 59),
            t(2026, 9, 30, 23, 59, 59),
            t(2026, 10, 1, 0, 0, 0),
            t(2026, 10, 1, 9, 59, 59),
            t(2026, 10, 1, 10, 0, 0),
            t(2026, 10, 1, 10, 0, 1),
            t(2026, 10, 1, 10, 1, 0),
            t(2026, 10, 2, 0, 0, 0),
            t(2027, 1, 1, 0, 0, 0),
        ] {
            saved.extend(clip_file_names(time).take(99));
        }
        let mut sorted = saved.clone();
        sorted.reverse();
        sorted.sort();
        assert_eq!(sorted, saved);
    }

    #[test]
    fn parses_names_it_generates() {
        for (time, n) in [
            (t(2026, 12, 13, 14, 5, 9), 1),
            (t(2027, 1, 2, 3, 4, 5), 2),
            (t(999, 12, 31, 23, 59, 59), 100),
        ] {
            let name = clip_file_name(&time, n);
            assert_eq!(parse_clip_file_name(&name), Some(time), "{name}");
        }
    }

    #[test]
    fn parses_stem_without_extension() {
        assert_eq!(
            parse_clip_file_name("Clip_2026-12-13_14-05-09"),
            Some(t(2026, 12, 13, 14, 5, 9))
        );
        assert_eq!(
            parse_clip_file_name("Clip_2026-12-13_14-05-09_03"),
            Some(t(2026, 12, 13, 14, 5, 9))
        );
    }

    #[test]
    fn renamed_or_foreign_names_are_not_clip_names() {
        for name in [
            "the dodge.mp4",
            "Clip_2026-12-13_14-05-09 the dodge.mp4",
            "Clip_2026-12-13_14-05.mp4",
            "Clip_2026-13-13_14-05-09.mp4",
            "Clip_2026-12-32_14-05-09.mp4",
            "Clip_2026-12-13_24-05-09.mp4",
            "Clip_2026-12-13_14-60-09.mp4",
            "Clip_2026-12-13_14-05-60.mp4",
            "Clip_2026-12-13_14-05-09_.mp4",
            "Clip_2026-12-13_14-05-09_x2.mp4",
            "Clip_2026-12-13_14-05-09.mkv",
            "clip_2026-12-13_14-05-09.mp4",
            "Clip_+026-12-13_14-05-09.mp4",
            "",
        ] {
            assert_eq!(parse_clip_file_name(name), None, "{name}");
        }
    }

    #[test]
    fn names_have_no_characters_invalid_on_fat_or_windows() {
        let name = clip_file_name(&t(2026, 12, 13, 14, 5, 9), 7);
        assert!(
            !name.contains(['/', '\\', ':', '*', '?', '"', '<', '>', '|', ' ']),
            "{name}"
        );
    }

    #[test]
    fn user_names_become_mp4_file_names() {
        assert_eq!(
            clip_file_name_for("boss fight"),
            Ok("boss fight.mp4".into())
        );
        assert_eq!(
            clip_file_name_for("  the dodge  "),
            Ok("the dodge.mp4".into())
        );
        assert_eq!(clip_file_name_for("clutch.mp4"), Ok("clutch.mp4".into()));
        assert_eq!(clip_file_name_for("clutch.MP4"), Ok("clutch.MP4".into()));
        assert_eq!(clip_file_name_for("ボス戦"), Ok("ボス戦.mp4".into()));
        assert_eq!(clip_file_name_for("v1.2 test"), Ok("v1.2 test.mp4".into()));
    }

    #[test]
    fn unusable_names_are_refused() {
        assert_eq!(clip_file_name_for(""), Err(NameError::Empty));
        assert_eq!(clip_file_name_for("   "), Err(NameError::Empty));
        assert_eq!(clip_file_name_for(".mp4"), Err(NameError::Hidden));
        assert_eq!(clip_file_name_for(".secret"), Err(NameError::Hidden));
        assert_eq!(clip_file_name_for(".."), Err(NameError::Hidden));
        assert_eq!(clip_file_name_for("a/b"), Err(NameError::InvalidCharacter));
        assert_eq!(clip_file_name_for("a\0b"), Err(NameError::InvalidCharacter));
        assert_eq!(clip_file_name_for("a\nb"), Err(NameError::InvalidCharacter));
    }

    #[test]
    fn the_whole_file_name_must_fit_in_255_bytes() {
        assert_eq!(clip_file_name_for(&"a".repeat(251)).unwrap().len(), 255);
        assert_eq!(
            clip_file_name_for(&"a".repeat(252)),
            Err(NameError::TooLong)
        );
        // 3 bytes each in UTF-8.
        assert_eq!(
            clip_file_name_for(&"ビ".repeat(84)),
            Err(NameError::TooLong)
        );
    }

    #[test]
    fn a_save_is_found_in_both_of_its_temporary_names() {
        let id = TempId { pid: 123, n: 4 };
        let saving = saving_file_name(id);
        assert_eq!(saving, ".saving-123-4.mp4");
        assert_eq!(parse_saving_file_name(&saving), Some(id));
        // The remux counts its files on its own.
        let part = part_file_name(&saving, TempId { pid: 123, n: 9 });
        assert_eq!(part, "..saving-123-4.mp4.123-9.part");
        assert_eq!(parse_saving_file_name(&part), Some(id));
    }

    #[test]
    fn other_names_are_no_save() {
        let part_of_a_clip = part_file_name("Clip_x.mp4", TempId { pid: 1, n: 0 });
        for name in [
            "Clip_2026-12-13_10-00-00.mp4",
            part_of_a_clip.as_str(),
            "saving-1-0.mp4",
            ".saving-1-0",
            ".saving-1.mp4",
            ".saving-a-0.mp4",
            ".saving-1-0.mp4.part",
            "..saving-1-0.mp4",
            "..saving-1-0.mp4.part",
            ".hidden",
            "",
        ] {
            assert_eq!(parse_saving_file_name(name), None, "{name}");
        }
    }
}
