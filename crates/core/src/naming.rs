//! File names for saved clips (#15).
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
    fn names_have_no_characters_invalid_on_fat_or_windows() {
        let name = clip_file_name(&t(2026, 12, 13, 14, 5, 9), 7);
        assert!(
            !name.contains(['/', '\\', ':', '*', '?', '"', '<', '>', '|', ' ']),
            "{name}"
        );
    }
}
