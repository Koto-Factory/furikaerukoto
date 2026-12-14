//! Sample data for `--demo` and `--demo-popup`, so the views can be looked at
//! without real clips or saves. Never used without those flags.

use std::sync::OnceLock;

use furikaerukoto_core::naming::LocalDateTime;

use crate::library::{ClipInfo, Date, VideoInfo};
use crate::popup::SaveResult;

/// How the window was started.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
#[allow(clippy::struct_excessive_bools)] // command-line flags
pub struct Mode {
    /// `--demo`: the library shows sample clips.
    pub demo: bool,
    /// `--demo-popup`: show the save popup preview instead of the window.
    pub demo_popup: bool,
    /// `--background`: the app starts in the tray, without its window
    /// (autostart, ADR 0014).
    pub background: bool,
    /// `--window`: this process is the window, started by the app
    /// (ADR 0015).
    pub window: bool,
    /// `--screenshot PATH`: render, save a PNG to `PATH` and quit (run with
    /// `QT_QPA_PLATFORM=offscreen` to need no display).
    pub screenshot: Option<String>,
}

/// What a process of `furikaerukoto-ui` is (ADRs 0014 and 0015).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Role {
    /// The resident app: tray, save popup, single-instance name.
    App {
        /// Open the window right away (not for autostart).
        show_window: bool,
    },
    /// The window process. Also every demo and screenshot run, which
    /// stand alone.
    Window,
    /// `--demo-popup`: the popup preview.
    PopupPreview,
}

static MODE: OnceLock<Mode> = OnceLock::new();

impl Mode {
    /// Reads the flags; unknown arguments are an error.
    ///
    /// # Errors
    /// The first argument that is not a known flag.
    pub fn from_args(args: impl IntoIterator<Item = String>) -> Result<Self, String> {
        let mut mode = Self::default();
        let mut args = args.into_iter();
        while let Some(arg) = args.next() {
            match arg.as_str() {
                "--demo" => mode.demo = true,
                "--demo-popup" => mode.demo_popup = true,
                "--background" => mode.background = true,
                "--window" => mode.window = true,
                "--screenshot" => mode.screenshot = Some(args.next().ok_or(arg)?),
                _ => return Err(arg),
            }
        }
        Ok(mode)
    }

    /// Sets the mode for this process; the first call wins.
    pub fn install(self) {
        let _ = MODE.set(self);
    }

    /// What this process is.
    #[must_use]
    pub fn role(&self) -> Role {
        if self.demo_popup {
            Role::PopupPreview
        } else if self.window || self.demo || self.screenshot.is_some() {
            Role::Window
        } else {
            Role::App {
                show_window: !self.background,
            }
        }
    }

    /// The mode [`Mode::install`] set, or the default.
    #[must_use]
    pub fn current() -> Self {
        MODE.get().cloned().unwrap_or_default()
    }
}

/// Sample clips: three today, one yesterday, two four days ago, one older.
#[must_use]
pub fn sample_clips(today: Date, clip_dir: &str) -> Vec<ClipInfo> {
    let shift = |days_back: i64, hour, minute, second| {
        let day = day_from_number(today.number() - days_back);
        LocalDateTime {
            year: day.year,
            month: day.month,
            day: day.day,
            hour,
            minute,
            second,
        }
    };
    let clip = |name: &str, saved: LocalDateTime, secs: u64, mic: bool| ClipInfo {
        path: format!("{clip_dir}/{name}.mp4"),
        saved,
        duration_ms: secs * 1000,
        size_bytes: secs * 1_600_000,
        video: Some(VideoInfo {
            codec: "HEVC".to_owned(),
            height: 1440,
            fps: 60,
        }),
        audio_tracks: if mic {
            vec!["System".to_owned(), "Microphone".to_owned()]
        } else {
            vec!["System".to_owned()]
        },
    };
    let stamp = |t: LocalDateTime| {
        format!(
            "Clip_{:04}-{:02}-{:02}_{:02}-{:02}-{:02}",
            t.year, t.month, t.day, t.hour, t.minute, t.second
        )
    };
    let unnamed_today = shift(0, 20, 55, 12);
    let unnamed_old = shift(4, 17, 40, 3);
    vec![
        clip("the dodge", shift(0, 21, 42, 7), 30, true),
        clip("whole boss fight", shift(0, 21, 10, 44), 120, true),
        clip(&stamp(unnamed_today), unnamed_today, 30, true),
        clip("parry into the ledge", shift(1, 23, 4, 51), 45, false),
        clip("clutch at 1 hp", shift(4, 18, 3, 20), 45, true),
        clip(&stamp(unnamed_old), unnamed_old, 30, true),
        clip(
            "a very long name that will not fit on the card at all",
            shift(19, 14, 12, 0),
            60,
            true,
        ),
    ]
}

/// Sample save results for the popup preview, in the order it cycles.
#[must_use]
pub fn sample_results(clip_dir: &str) -> Vec<SaveResult> {
    vec![
        SaveResult::Saved {
            path: format!("{clip_dir}/Clip_2026-12-14_21-42-07.mp4"),
            duration_ms: Some(30_000),
            size_bytes: Some(48_000_000),
        },
        SaveResult::Failed {
            reason: "recording is not running".to_owned(),
        },
    ]
}

/// Inverse of [`Date::number`] (Howard Hinnant's `civil_from_days`).
fn day_from_number(z: i64) -> Date {
    let z = z + 719_468;
    let era = z.div_euclid(146_097);
    let doe = z - era * 146_097;
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let day = doy - (153 * mp + 2) / 5 + 1;
    let month = if mp < 10 { mp + 3 } else { mp - 9 };
    let year = yoe + era * 400 + i64::from(month <= 2);
    Date {
        year: i16::try_from(year).unwrap_or(i16::MAX),
        month: u8::try_from(month).unwrap_or(1),
        day: u8::try_from(day).unwrap_or(1),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn day_from_number_inverts_number() {
        for n in [-800_000, -1, 0, 1, 10_957, 20_801, 20_802, 2_000_000] {
            assert_eq!(day_from_number(n).number(), n, "{n}");
        }
        assert_eq!(
            day_from_number(0),
            Date {
                year: 1970,
                month: 1,
                day: 1
            }
        );
    }

    #[test]
    fn roles() {
        let role = |a: &[&str]| {
            Mode::from_args(a.iter().map(|&s| s.to_owned()))
                .unwrap()
                .role()
        };
        assert_eq!(role(&[]), Role::App { show_window: true });
        assert_eq!(role(&["--background"]), Role::App { show_window: false });
        assert_eq!(role(&["--window"]), Role::Window);
        // Demos and screenshots stand alone: no tray, no daemon start.
        assert_eq!(role(&["--demo"]), Role::Window);
        assert_eq!(role(&["--screenshot", "/tmp/a.png"]), Role::Window);
        assert_eq!(role(&["--demo-popup"]), Role::PopupPreview);
    }

    #[test]
    fn flags() {
        let args = |a: &[&str]| Mode::from_args(a.iter().map(|&s| s.to_owned()));
        assert_eq!(args(&[]), Ok(Mode::default()));
        assert_eq!(
            args(&["--demo", "--demo-popup"]),
            Ok(Mode {
                demo: true,
                demo_popup: true,
                ..Mode::default()
            })
        );
        assert_eq!(
            args(&["--background"]),
            Ok(Mode {
                background: true,
                ..Mode::default()
            })
        );
        assert_eq!(
            args(&["--window"]),
            Ok(Mode {
                window: true,
                ..Mode::default()
            })
        );
        // The popup process is gone (ADR 0014).
        assert_eq!(args(&["--popup"]), Err("--popup".to_owned()));
        assert_eq!(args(&["--demo", "-x"]), Err("-x".to_owned()));
        assert_eq!(
            args(&["--screenshot", "/tmp/a.png", "--demo"]),
            Ok(Mode {
                demo: true,
                screenshot: Some("/tmp/a.png".to_owned()),
                ..Mode::default()
            })
        );
        assert_eq!(args(&["--screenshot"]), Err("--screenshot".to_owned()));
    }

    #[test]
    fn samples_span_today_and_earlier_days() {
        let today = Date {
            year: 2026,
            month: 3,
            day: 2,
        };
        let clips = sample_clips(today, "/c");
        assert_eq!(clips.len(), 7);
        let view = crate::library::library_view(&clips, today);
        let headings: Vec<&str> = view.iter().map(|g| g.heading.as_str()).collect();
        assert_eq!(headings, ["today", "yesterday", "thursday", "11 feb"]);
        assert_eq!(view[0].clips[2].name, "no name yet");
    }
}
