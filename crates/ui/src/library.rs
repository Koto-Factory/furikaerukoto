//! What the clip library shows (#67): clips grouped by local day, newest
//! first, with every text already formatted. No Qt and no I/O here: the
//! backend (#69) fills [`ClipInfo`]s, the bridge copies the [`DayGroup`]s out.

use std::path::Path;

use furikaerukoto_core::naming::{LocalDateTime, parse_clip_file_name};

/// A calendar date in local time.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub struct Date {
    /// Year.
    pub year: i16,
    /// Month, 1..=12.
    pub month: u8,
    /// Date of month, 1..=31.
    pub day: u8,
}

impl Date {
    /// The day `time` falls on.
    #[must_use]
    pub fn of(time: LocalDateTime) -> Self {
        Self {
            year: time.year,
            month: time.month,
            day: time.day,
        }
    }

    /// Days since 1970-01-01 (proleptic Gregorian; negative before).
    #[must_use]
    pub fn number(self) -> i64 {
        // Howard Hinnant's `days_from_civil`.
        let (m, d) = (i64::from(self.month), i64::from(self.day));
        let y = i64::from(self.year) - i64::from(m <= 2);
        let era = y.div_euclid(400);
        let yoe = y - era * 400;
        let doy = (153 * (m + if m > 2 { -3 } else { 9 }) + 2) / 5 + d - 1;
        let doe = yoe * 365 + yoe / 4 - yoe / 100 + doy;
        era * 146_097 + doe - 719_468
    }

    /// 0 = Monday … 6 = Sunday.
    #[must_use]
    pub fn weekday(self) -> usize {
        // 1970-01-01 was a Thursday (3). The result is in 0..7.
        usize::try_from((self.number() + 3).rem_euclid(7)).unwrap_or(0)
    }
}

/// Video stream of a clip.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct VideoInfo {
    /// Codec name, such as `HEVC` or `H.264`.
    pub codec: String,
    /// Height in pixels.
    pub height: u32,
    /// Frames per second.
    pub fps: u32,
}

/// One clip file, as the backend read it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ClipInfo {
    /// Absolute path of the file.
    pub path: String,
    /// When it was saved, in local time.
    pub saved: LocalDateTime,
    /// Length in milliseconds.
    pub duration_ms: u64,
    /// File size in bytes.
    pub size_bytes: u64,
    /// The video stream, if known.
    pub video: Option<VideoInfo>,
    /// Audio track titles in file order (ADR 0007, 0020: `System`, `Microphone`, `Mixed`).
    pub audio_tracks: Vec<String>,
}

/// One clip card and its details panel.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ClipCard {
    /// Absolute path; identifies the clip.
    pub path: String,
    /// The name, or `no name yet` for a timestamp name.
    pub name: String,
    /// Whether the user gave it a name.
    pub named: bool,
    /// Length, `m:ss` or `h:mm:ss`.
    pub length: String,
    /// Save time, `hh:mm`.
    pub time: String,
    /// Save time, `hh:mm:ss`.
    pub saved: String,
    /// File size, `48 mb`.
    pub size: String,
    /// `hevc · 1440p60`, or `unknown`.
    pub video: String,
    /// `game + mic`, or `none`.
    pub audio: String,
    /// A label per audio track, in file order: `game`, `mic`.
    pub tracks: Vec<String>,
}

/// The clips of one day.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DayGroup {
    /// `today`, `yesterday`, a weekday, or a date.
    pub heading: String,
    /// The date and the clip count, `mon 14 dec · 3 clips`.
    pub subtitle: String,
    /// Newest first.
    pub clips: Vec<ClipCard>,
}

const WEEKDAYS: [&str; 7] = [
    "monday",
    "tuesday",
    "wednesday",
    "thursday",
    "friday",
    "saturday",
    "sunday",
];
const MONTHS: [&str; 12] = [
    "jan", "feb", "mar", "apr", "may", "jun", "jul", "aug", "sep", "oct", "nov", "dec",
];

/// The library as the window shows it, for the given local day `today`.
#[must_use]
pub fn library_view(clips: &[ClipInfo], today: Date) -> Vec<DayGroup> {
    let mut sorted: Vec<&ClipInfo> = clips.iter().collect();
    sorted.sort_by(|a, b| b.saved.cmp(&a.saved).then_with(|| b.path.cmp(&a.path)));

    let mut days: Vec<(Date, Vec<ClipCard>)> = Vec::new();
    for clip in sorted {
        let day = Date::of(clip.saved);
        match days.last_mut() {
            Some((d, cards)) if *d == day => cards.push(card(clip)),
            _ => days.push((day, vec![card(clip)])),
        }
    }
    days.into_iter()
        .map(|(day, clips)| {
            let (heading, date) = day_heading(day, today);
            let count = match clips.len() {
                1 => "1 clip".to_owned(),
                n => format!("{n} clips"),
            };
            DayGroup {
                heading,
                subtitle: format!("{date} · {count}"),
                clips,
            }
        })
        .collect()
}

/// The grid as shown, `columns` wide: every day starts a new row.
fn rows(days: &[DayGroup], columns: usize) -> Vec<&[ClipCard]> {
    days.iter()
        .flat_map(|d| d.clips.chunks(columns.max(1)))
        .collect()
}

/// The row and column of the clip at `path`.
fn cell(rows: &[&[ClipCard]], path: &str) -> Option<(usize, usize)> {
    rows.iter()
        .zip(0..)
        .find_map(|(row, r)| Some((r, row.iter().position(|c| c.path == path)?)))
}

/// Moves the selection with Up and Down. It stays in the column the first
/// press started in, also past a shorter row.
#[derive(Debug, Default)]
pub struct RowCursor(Option<Landed>);

/// Where the last Up or Down left the selection.
#[derive(Debug)]
struct Landed {
    path: String,
    columns: usize,
    /// The column of the clip at `path`.
    at: usize,
    /// The column to go on in.
    kept: usize,
}

impl RowCursor {
    /// The clip that Up or Down (`down`) selects from the one at `path` in a
    /// grid of `columns`: the one in the next row, or that row's last if it is
    /// shorter. In the first and last row the selection stays; if `path` is
    /// not listed, it is the first clip. `None` without clips.
    pub fn step<'a>(
        &mut self,
        days: &'a [DayGroup],
        columns: usize,
        path: &str,
        down: bool,
    ) -> Option<&'a str> {
        let rows = rows(days, columns);
        let Some((row, at)) = cell(&rows, path) else {
            return Some(&rows.first()?.first()?.path);
        };
        let kept = match &self.0 {
            // Not if clips came or went and moved this one sideways.
            Some(l) if l.path == path && l.columns == columns && l.at == at => l.kept,
            _ => at,
        };
        let next = if down {
            rows.get(row + 1)
        } else {
            row.checked_sub(1).map(|r| &rows[r])
        };
        let (at, clip) = match next {
            Some(next) => {
                let at = kept.min(next.len() - 1);
                (at, &next[at])
            }
            None => (at, &rows[row][at]),
        };
        self.0 = Some(Landed {
            path: clip.path.clone(),
            columns,
            at,
            kept,
        });
        Some(&clip.path)
    }

    /// The user selected a clip in another way: its own column counts.
    pub fn forget(&mut self) {
        self.0 = None;
    }
}

/// The heading of `day` and the date shown next to it.
fn day_heading(day: Date, today: Date) -> (String, String) {
    let weekday = WEEKDAYS[day.weekday()];
    let short = &weekday[..3];
    let month = MONTHS[usize::from(day.month.clamp(1, 12)) - 1];
    let date = format!("{} {month}", day.day);
    match today.number() - day.number() {
        0 => ("today".to_owned(), format!("{short} {date}")),
        1 => ("yesterday".to_owned(), format!("{short} {date}")),
        2..=6 => (weekday.to_owned(), date),
        _ if day.year == today.year => (date, short.to_owned()),
        _ => (format!("{date} {}", day.year), short.to_owned()),
    }
}

fn card(clip: &ClipInfo) -> ClipCard {
    let file = Path::new(&clip.path);
    let file_name = file
        .file_name()
        .map_or_else(String::new, |n| n.to_string_lossy().into_owned());
    let named = parse_clip_file_name(&file_name).is_none();
    let name = if named {
        file.file_stem()
            .map_or_else(String::new, |s| s.to_string_lossy().into_owned())
    } else {
        "no name yet".to_owned()
    };
    let t = &clip.saved;
    ClipCard {
        path: clip.path.clone(),
        name,
        named,
        length: format_length(clip.duration_ms),
        time: format!("{:02}:{:02}", t.hour, t.minute),
        saved: format!("{:02}:{:02}:{:02}", t.hour, t.minute, t.second),
        size: format_size(clip.size_bytes),
        video: clip.video.as_ref().map_or_else(
            || "unknown".to_owned(),
            |v| format!("{} · {}p{}", v.codec.to_lowercase(), v.height, v.fps),
        ),
        audio: format_audio(&clip.audio_tracks),
        tracks: track_labels(&clip.audio_tracks),
    }
}

/// Length rounded to the nearest second: `0:30`, `12:05`, `1:02:03`.
#[must_use]
pub fn format_length(ms: u64) -> String {
    let s = (ms + 500) / 1000;
    let (h, m, s) = (s / 3600, s / 60 % 60, s % 60);
    if h > 0 {
        format!("{h}:{m:02}:{s:02}")
    } else {
        format!("{m}:{s:02}")
    }
}

/// Size in decimal units, lower case: `48 mb`, one decimal below 10
/// (`9.5 mb`), plain bytes below 1 kb.
#[must_use]
pub fn format_size(bytes: u64) -> String {
    const UNITS: [&str; 4] = ["kb", "mb", "gb", "tb"];
    if bytes < 1000 {
        return format!("{bytes} b");
    }
    #[allow(clippy::cast_precision_loss)] // display only
    let mut value = bytes as f64 / 1000.0;
    let mut unit = 0;
    while value >= 999.5 && unit < UNITS.len() - 1 {
        value /= 1000.0;
        unit += 1;
    }
    if value < 9.95 {
        format!("{value:.1} {}", UNITS[unit])
    } else {
        format!("{value:.0} {}", UNITS[unit])
    }
}

/// `game + mic` from the track titles; `none` without audio.
#[must_use]
pub fn format_audio(tracks: &[String]) -> String {
    if tracks.is_empty() {
        return "none".to_owned();
    }
    track_labels(tracks).join(" + ")
}

/// A label per track from its title (ADR 0007, 0020); unknown titles in lower
/// case, `track 2` for one without a title.
#[must_use]
pub fn track_labels(tracks: &[String]) -> Vec<String> {
    (1..)
        .zip(tracks)
        .map(|(n, title)| match title.as_str() {
            "System" => "game".to_owned(),
            "Microphone" => "mic".to_owned(),
            "Mixed" => "game + mic".to_owned(),
            "" => format!("track {n}"),
            other => other.to_lowercase(),
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn at(year: i16, month: u8, day: u8, hour: u8, minute: u8, second: u8) -> LocalDateTime {
        LocalDateTime {
            year,
            month,
            day,
            hour,
            minute,
            second,
        }
    }

    fn day(year: i16, month: u8, day: u8) -> Date {
        Date { year, month, day }
    }

    fn clip(path: &str, saved: LocalDateTime) -> ClipInfo {
        ClipInfo {
            path: path.to_owned(),
            saved,
            duration_ms: 30_000,
            size_bytes: 48_000_000,
            video: Some(VideoInfo {
                codec: "HEVC".to_owned(),
                height: 1440,
                fps: 60,
            }),
            audio_tracks: vec!["System".to_owned(), "Microphone".to_owned()],
        }
    }

    const TODAY: Date = Date {
        year: 2026,
        month: 12,
        day: 14,
    };

    #[test]
    fn day_numbers_and_weekdays() {
        assert_eq!(day(1970, 1, 1).number(), 0);
        assert_eq!(day(1969, 12, 31).number(), -1);
        assert_eq!(day(2000, 3, 1).number() - day(2000, 2, 28).number(), 2);
        assert_eq!(day(2100, 3, 1).number() - day(2100, 2, 28).number(), 1);
        assert_eq!(day(2026, 12, 14).weekday(), 0, "monday");
        assert_eq!(day(2026, 12, 13).weekday(), 6, "sunday");
        assert_eq!(day(1970, 1, 1).weekday(), 3, "thursday");
        assert_eq!(day(1969, 12, 29).weekday(), 0, "monday");
    }

    #[test]
    fn empty_library_has_no_groups() {
        assert_eq!(library_view(&[], TODAY), []);
    }

    #[test]
    fn groups_by_day_newest_first() {
        let clips = [
            clip("/c/a.mp4", at(2026, 12, 12, 17, 40, 0)),
            clip("/c/b.mp4", at(2026, 12, 14, 20, 55, 0)),
            clip("/c/c.mp4", at(2026, 12, 14, 21, 42, 7)),
            clip("/c/d.mp4", at(2026, 12, 12, 18, 3, 0)),
        ];
        let view = library_view(&clips, TODAY);
        let paths: Vec<Vec<&str>> = view
            .iter()
            .map(|g| g.clips.iter().map(|c| c.path.as_str()).collect())
            .collect();
        assert_eq!(
            paths,
            [vec!["/c/c.mp4", "/c/b.mp4"], vec!["/c/d.mp4", "/c/a.mp4"]]
        );
    }

    #[test]
    fn same_time_orders_by_path_descending() {
        let t = at(2026, 12, 14, 10, 0, 0);
        let view = library_view(&[clip("/c/a.mp4", t), clip("/c/b.mp4", t)], TODAY);
        assert_eq!(view[0].clips[0].path, "/c/b.mp4");
    }

    #[test]
    fn headings_today_yesterday_weekday_date() {
        let cases = [
            (at(2026, 12, 14, 9, 0, 0), "today", "mon 14 dec · 1 clip"),
            (
                at(2026, 12, 13, 9, 0, 0),
                "yesterday",
                "sun 13 dec · 1 clip",
            ),
            (at(2026, 12, 12, 9, 0, 0), "saturday", "12 dec · 1 clip"),
            (at(2026, 12, 8, 9, 0, 0), "tuesday", "8 dec · 1 clip"),
            (at(2026, 12, 7, 9, 0, 0), "7 dec", "mon · 1 clip"),
            (at(2025, 12, 31, 9, 0, 0), "31 dec 2025", "wed · 1 clip"),
            (at(2026, 12, 20, 9, 0, 0), "20 dec", "sun · 1 clip"),
        ];
        for (saved, heading, subtitle) in cases {
            let view = library_view(&[clip("/c/x.mp4", saved)], TODAY);
            assert_eq!(view[0].heading, heading, "{saved:?}");
            assert_eq!(view[0].subtitle, subtitle, "{saved:?}");
        }
    }

    #[test]
    fn subtitle_counts_clips() {
        let clips = [
            clip("/c/a.mp4", at(2026, 12, 14, 1, 0, 0)),
            clip("/c/b.mp4", at(2026, 12, 14, 2, 0, 0)),
            clip("/c/c.mp4", at(2026, 12, 14, 3, 0, 0)),
        ];
        assert_eq!(
            library_view(&clips, TODAY)[0].subtitle,
            "mon 14 dec · 3 clips"
        );
    }

    #[test]
    fn card_texts() {
        let c = &library_view(
            &[clip(
                "/home/u/Videos/Clips/the dodge.mp4",
                at(2026, 12, 14, 21, 42, 7),
            )],
            TODAY,
        )[0]
        .clips[0];
        assert_eq!(c.name, "the dodge");
        assert!(c.named);
        assert_eq!(c.length, "0:30");
        assert_eq!(c.time, "21:42");
        assert_eq!(c.saved, "21:42:07");
        assert_eq!(c.size, "48 mb");
        assert_eq!(c.video, "hevc · 1440p60");
        assert_eq!(c.audio, "game + mic");
        assert_eq!(c.tracks, ["game", "mic"]);
    }

    #[test]
    fn timestamp_names_have_no_name_yet() {
        let c = &library_view(
            &[clip(
                "/c/Clip_2026-12-14_20-55-00_02.mp4",
                at(2026, 12, 14, 20, 55, 0),
            )],
            TODAY,
        )[0]
        .clips[0];
        assert_eq!(c.name, "no name yet");
        assert!(!c.named);
    }

    #[test]
    fn unknown_video_and_no_audio() {
        let mut info = clip("/c/a.mp4", at(2026, 12, 14, 1, 0, 0));
        info.video = None;
        info.audio_tracks.clear();
        let c = &library_view(&[info], TODAY)[0].clips[0];
        assert_eq!(c.video, "unknown");
        assert_eq!(c.audio, "none");
    }

    #[test]
    fn lengths() {
        assert_eq!(format_length(0), "0:00");
        assert_eq!(format_length(29_600), "0:30");
        assert_eq!(format_length(29_400), "0:29");
        assert_eq!(format_length(120_000), "2:00");
        assert_eq!(format_length(725_000), "12:05");
        assert_eq!(format_length(3_723_000), "1:02:03");
    }

    #[test]
    fn sizes() {
        assert_eq!(format_size(0), "0 b");
        assert_eq!(format_size(999), "999 b");
        assert_eq!(format_size(1000), "1.0 kb");
        assert_eq!(format_size(9_500_000), "9.5 mb");
        assert_eq!(format_size(9_960_000), "10 mb");
        assert_eq!(format_size(48_000_000), "48 mb");
        assert_eq!(format_size(999_400_000), "999 mb");
        assert_eq!(format_size(999_600_000), "1.0 gb");
        assert_eq!(format_size(2_500_000_000_000_000), "2500 tb");
    }

    #[test]
    fn audio_labels() {
        let s = |v: &[&str]| v.iter().map(|&t| t.to_owned()).collect::<Vec<_>>();
        assert_eq!(format_audio(&s(&["System"])), "game");
        assert_eq!(format_audio(&s(&["Microphone"])), "mic");
        assert_eq!(format_audio(&s(&["Mixed"])), "game + mic");
        assert_eq!(format_audio(&s(&["System", "Microphone"])), "game + mic");
        assert_eq!(format_audio(&s(&["Commentary"])), "commentary");
    }

    #[test]
    fn track_labels_keep_the_file_order_and_name_untitled_tracks() {
        let s = |v: &[&str]| v.iter().map(|&t| t.to_owned()).collect::<Vec<_>>();
        assert_eq!(track_labels(&s(&["System", "Microphone"])), ["game", "mic"]);
        assert_eq!(track_labels(&s(&["Mixed"])), ["game + mic"]);
        assert_eq!(track_labels(&s(&["System", ""])), ["game", "track 2"]);
        assert_eq!(track_labels(&[]), Vec::<String>::new());
    }

    /// One day per entry of `counts`, newest first, with that many clips
    /// named `a`, `b`, … through all days.
    fn days(counts: &[u8]) -> Vec<DayGroup> {
        let mut names = 'a'..;
        let clips: Vec<ClipInfo> = (1u8..)
            .zip(counts)
            .flat_map(|(back, &n)| (0..n).map(move |i| at(2026, 12, 31 - back, 12, 59 - i, 0)))
            .map(|saved| clip(&names.next().unwrap().to_string(), saved))
            .collect();
        library_view(&clips, TODAY)
    }

    /// Presses Down or Up `times` times from `path`.
    fn press(days: &[DayGroup], columns: usize, path: &str, down: bool, times: usize) -> String {
        let mut cursor = RowCursor::default();
        (0..times).fold(path.to_owned(), |path, _| {
            cursor.step(days, columns, &path, down).unwrap().to_owned()
        })
    }

    #[test]
    fn up_and_down_keep_the_column_across_days() {
        // a b c
        // d e
        // -----
        // f g h
        let days = days(&[5, 3]);
        for (from, down, to) in [
            ("a", true, "d"),
            ("b", true, "e"),
            ("d", true, "f"),
            ("e", true, "g"),
            ("f", false, "d"),
            ("g", false, "e"),
            ("d", false, "a"),
            ("e", false, "b"),
        ] {
            assert_eq!(press(&days, 3, from, down, 1), to, "{from} down: {down}");
        }
    }

    #[test]
    fn a_shorter_row_gives_its_last_clip_and_the_column_comes_back() {
        // a b c
        // -----
        // d
        // -----
        // e f g
        let days = days(&[3, 1, 3]);
        assert_eq!(press(&days, 3, "c", true, 1), "d");
        assert_eq!(press(&days, 3, "c", true, 2), "g");
        assert_eq!(press(&days, 3, "f", false, 1), "d");
        assert_eq!(press(&days, 3, "f", false, 2), "b");
    }

    #[test]
    fn the_first_and_last_row_are_the_end() {
        // a b c
        // -----
        // d e
        let days = days(&[3, 2]);
        assert_eq!(press(&days, 3, "c", false, 1), "c");
        assert_eq!(press(&days, 3, "d", true, 1), "d");
        assert_eq!(press(&days, 3, "c", true, 1), "e");
    }

    #[test]
    fn one_column_goes_through_every_clip() {
        let days = days(&[2, 1]);
        assert_eq!(press(&days, 1, "a", true, 1), "b");
        assert_eq!(press(&days, 1, "a", true, 2), "c");
        assert_eq!(press(&days, 1, "c", false, 2), "a");
        // Never less than one column.
        assert_eq!(press(&days, 0, "a", true, 1), "b");
    }

    #[test]
    fn without_a_selection_the_first_clip() {
        let days = days(&[2, 1]);
        let mut cursor = RowCursor::default();
        assert_eq!(cursor.step(&days, 3, "gone", true), Some("a"));
        assert_eq!(cursor.step(&[], 3, "", true), None);
    }

    #[test]
    fn a_clip_moved_to_another_column_goes_on_from_there() {
        // a b c      new a b
        // d      ->  c   d
        let (before, mut after) = (days(&[4]), days(&[5]));
        for (clip, name) in after[0].clips.iter_mut().zip(["new", "a", "b", "c", "d"]) {
            clip.path = name.to_owned();
        }
        let mut cursor = RowCursor::default();
        assert_eq!(cursor.step(&before, 3, "a", false), Some("a"));
        assert_eq!(cursor.step(&after, 3, "a", true), Some("d"));
    }

    #[test]
    fn a_clip_still_in_its_column_keeps_the_other_one() {
        // a b c
        // -----
        // d
        // -----
        // e f g
        let days = days(&[3, 1, 3]);
        let mut cursor = RowCursor::default();
        assert_eq!(cursor.step(&days, 3, "c", true), Some("d"));
        // Only the rows above changed.
        assert_eq!(cursor.step(&days[1..], 3, "d", true), Some("g"));
    }

    #[test]
    fn another_grid_or_selection_forgets_the_column() {
        // a b c
        // -----
        // d
        // -----
        // e f g
        let days = days(&[3, 1, 3]);
        let mut cursor = RowCursor::default();
        assert_eq!(cursor.step(&days, 3, "c", true), Some("d"));
        assert_eq!(cursor.step(&days, 2, "d", true), Some("e"), "two columns");

        assert_eq!(cursor.step(&days, 3, "c", true), Some("d"));
        cursor.forget();
        assert_eq!(cursor.step(&days, 3, "d", true), Some("e"), "clicked");
    }
}
