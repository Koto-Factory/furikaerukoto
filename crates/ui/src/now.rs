//! What the "now" tab shows (ADR 0022): the state of the live buffer in
//! words, the time axis and the waveform bars. No Qt and no D-Bus here:
//! [`crate::now_bridge`] feeds it and copies the [`NowView`] out.

use std::path::Path;

use furikaerukoto_core::status::{RETRY_HINT, State};

use crate::library::{format_length, format_size};
use crate::model::{Daemon, DaemonState, SaveOutcome, Status, UiState};

/// Length of the short clip, in seconds.
pub const SHORT_SECONDS: u32 = 30;

const CHANGE_SCREEN: &str = "change screen";

/// The daemon's `LiveBuffer` reply: the setup in use and the loudness of the
/// buffered audio.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct Live {
    /// Configured length of the buffer, in seconds.
    pub window_seconds: u32,
    /// `hevc` or `h264`.
    pub codec: String,
    /// Encoded height in pixels, once known.
    pub height: Option<u32>,
    /// Frames per second.
    pub framerate: u32,
    /// The clip folder.
    pub directory: String,
    /// Number of the first level, counted from the start of the capture.
    pub level_start: u64,
    /// Time one level covers.
    pub level_milliseconds: u32,
    /// Levels of the system audio (0–255), oldest first; `None` if the track
    /// is off or has no sound source.
    pub system: Option<Vec<u8>>,
    /// Levels of the microphone.
    pub microphone: Option<Vec<u8>>,
}

/// Everything the page is made from.
#[derive(Debug, Clone, Copy)]
pub struct Input<'a> {
    /// The daemon's state and the saves.
    pub ui: &'a UiState,
    /// The last `LiveBuffer` reply of this recording, if any.
    pub live: Option<&'a Live>,
    /// Why the last "resume" failed; empty if it did not.
    pub start_error: &'a str,
    /// The recorded screen, as [`crate::recorded::Recorded`] names it.
    pub screen: &'a str,
    /// The user's home, shown as `~`.
    pub home: Option<&'a str>,
}

/// A label on the time axis.
#[derive(Debug, Clone, PartialEq)]
pub struct Tick {
    /// Position from the left edge, 0 to 1.
    pub at: f64,
    /// `−0:30` or `now`.
    pub label: String,
}

/// Texts and flags of the page.
#[derive(Debug, Clone, PartialEq, Default)]
#[allow(clippy::struct_excessive_bools)] // independent flags for QML
pub struct NowView {
    /// Above the big text.
    pub caption: String,
    /// The big text: how much is buffered, or the state.
    pub hero: String,
    /// Below the big text.
    pub detail: String,
    /// `detail` says what went wrong.
    pub failed: bool,
    /// Label of the button that opens the screen picker; empty: no such
    /// button.
    pub change_label: String,
    /// Next to it: what picking a screen does.
    pub change_hint: String,
    /// Label of the button that starts recording; empty: no such button.
    pub start_label: String,
    /// The time axis and waveforms can be shown.
    pub timeline: bool,
    /// Heading of the panel.
    pub heading: String,
    /// The time axis.
    pub ticks: Vec<Tick>,
    /// What the marked box is; empty: no box.
    pub legend: String,
    /// In place of the waveforms when there are none.
    pub silence: String,
    /// The save buttons are shown.
    pub show_save: bool,
    /// Label of the short save button; empty: no such button.
    pub short_label: String,
    /// Its accessible name.
    pub short_spoken: String,
    /// The short save can work.
    pub can_save_short: bool,
    /// Label of the button that saves everything.
    pub all_label: String,
    /// Its accessible name.
    pub all_spoken: String,
    /// Saving everything can work.
    pub can_save_all: bool,
    /// How the last save went, or that one is running.
    pub notice: String,
    /// `notice` is a failure.
    pub notice_failed: bool,
    /// The setup in use; empty while unknown.
    pub footer: String,
}

/// The page for `input`.
#[must_use]
pub fn now_view(input: Input<'_>) -> NowView {
    let mut view = match &input.ui.daemon {
        Daemon::Connecting => state("one moment…", "looking for the recorder"),
        Daemon::NotRunning => state(
            "not running",
            "nothing is recorded · resume recording from the tray icon",
        ),
        Daemon::Unreachable(reason) => NowView {
            failed: true,
            ..state("no answer", reason)
        },
        Daemon::Running(status) => match &status.state {
            DaemonState::Known(State::Recording) => recording(status, input),
            DaemonState::Known(State::Starting) => NowView {
                show_save: true,
                all_label: "save all".into(),
                all_spoken: "save the whole buffer".into(),
                ..state("starting…", "your desktop may ask which screen to record")
            },
            DaemonState::Known(State::Idle) => NowView {
                change_label: CHANGE_SCREEN.into(),
                change_hint: "starts recording it".into(),
                start_label: "resume recording".into(),
                ..state("paused", "nothing is recorded or held in memory")
            },
            DaemonState::Known(State::Error) => NowView {
                failed: true,
                change_label: CHANGE_SCREEN.into(),
                change_hint: "starts recording it".into(),
                start_label: "try again".into(),
                ..state("stopped", without_hint(&status.last_error))
            },
            DaemonState::Unknown(name) => state("unknown", &format!("the recorder says “{name}”")),
        },
    };
    (view.notice, view.notice_failed) = notice(input);
    view
}

/// A page without a buffer.
fn state(hero: &str, detail: &str) -> NowView {
    NowView {
        caption: "live buffer".into(),
        hero: hero.into(),
        detail: detail.into(),
        ..NowView::default()
    }
}

fn recording(status: &Status, input: Input<'_>) -> NowView {
    let window = input.live.map(|l| l.window_seconds);
    let held = held_seconds(status.buffered_seconds, window);
    let idle = !input.ui.saving;
    let mut view = NowView {
        caption: "held in memory".into(),
        hero: clock(held),
        detail: format!("recording {}", input.screen),
        change_label: CHANGE_SCREEN.into(),
        change_hint: "the buffer starts again from zero".into(),
        show_save: true,
        all_label: format!("save all {}", clock(held)),
        all_spoken: format!("save the whole buffer, {held} seconds"),
        can_save_all: idle && held > 0,
        ..NowView::default()
    };
    let Some(live) = input.live else {
        return view;
    };
    let window = live.window_seconds;
    view.detail = format!("of a {} buffer · recording {}", clock(window), input.screen);
    view.timeline = true;
    view.heading = heading(window);
    view.ticks = ticks(window);
    if live.system.is_none() && live.microphone.is_none() {
        view.silence = "no sound is being recorded".into();
    }
    if window > SHORT_SECONDS {
        view.short_label = format!("save {}", clock(SHORT_SECONDS));
        view.short_spoken = format!("save the last {SHORT_SECONDS} seconds");
        // Up to here both buttons would save the same.
        if held > SHORT_SECONDS {
            view.can_save_short = idle;
            view.legend = format!("kept by “{}”", view.short_label);
        }
    }
    view.footer = footer(live, status.buffered_bytes, input.home);
    view
}

/// Whole seconds in the buffer. It may hold up to a keyframe interval more
/// than its configured length (ADR 0002), which is not shown.
fn held_seconds(buffered: f64, window: Option<u32>) -> u32 {
    // In range after the clamp; NaN becomes 0.
    #[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)]
    let held = buffered.clamp(0.0, f64::from(u32::MAX)) as u32;
    window.map_or(held, |w| held.min(w))
}

/// `0:30`, `2:00`.
fn clock(seconds: u32) -> String {
    format_length(u64::from(seconds) * 1000)
}

/// The daemon's reason without its "start again" hint: the page has a button
/// for it.
fn without_hint(error: &str) -> &str {
    error.strip_suffix(RETRY_HINT).unwrap_or(error)
}

/// `the last two minutes`, `the last 45 seconds`, `the last 2:30`.
#[must_use]
pub fn heading(window: u32) -> String {
    const WORDS: [&str; 11] = [
        "two", "three", "four", "five", "six", "seven", "eight", "nine", "ten", "eleven", "twelve",
    ];
    match (window / 60, window % 60) {
        (1, 0) => "the last minute".into(),
        (m, 0) if m > 1 => WORDS.get(m as usize - 2).map_or_else(
            || format!("the last {m} minutes"),
            |word| format!("the last {word} minutes"),
        ),
        (0, s) => format!("the last {s} seconds"),
        _ => format!("the last {}", clock(window)),
    }
}

/// The time axis: the buffer's length, round steps, and now.
#[must_use]
pub fn ticks(window: u32) -> Vec<Tick> {
    const STEPS: [u32; 10] = [1, 2, 5, 10, 15, 30, 60, 120, 300, 600];
    if window == 0 {
        return Vec::new();
    }
    let step = STEPS
        .into_iter()
        .find(|step| window / step <= 5)
        .unwrap_or(window);
    let tick = |back: u32| Tick {
        at: 1.0 - f64::from(back) / f64::from(window),
        label: if back == 0 {
            "now".into()
        } else {
            format!("−{}", clock(back))
        },
    };
    // A step right next to the start would run into its label.
    std::iter::once(window)
        .chain(
            (0..window.div_ceil(step))
                .rev()
                .map(|i| i * step)
                .filter(|back| (window - back) * 2 > step),
        )
        .map(tick)
        .collect()
}

/// The first of `count` bars that a clip of [`SHORT_SECONDS`] keeps.
#[must_use]
pub fn keep_from(count: usize, window: u32) -> usize {
    let short = count * SHORT_SECONDS as usize;
    count - ((short + window as usize / 2) / (window.max(1) as usize)).min(count)
}

/// `count` bars over the buffer's configured length, oldest first, each the
/// loudest level (0 to 1) of its time, or −1 where nothing is buffered yet.
///
/// The bars stand on a fixed grid in capture time: from one reply to the
/// next they move left as a whole and keep their heights.
#[must_use]
#[allow(
    clippy::cast_precision_loss,
    clippy::cast_possible_truncation,
    clippy::cast_possible_wrap,
    clippy::cast_sign_loss
)] // small, non-negative numbers
pub fn bars(live: &Live, levels: &[u8], count: usize) -> Vec<f64> {
    let window = f64::from(live.window_seconds) * 1000.0;
    if count == 0 || window <= 0.0 || live.level_milliseconds == 0 {
        return Vec::new();
    }
    // Everything below in units of levels since the start of the capture.
    let per_bar = window / f64::from(live.level_milliseconds) / count as f64;
    let end = live.level_start + levels.len() as u64;
    // One past the bar that "now" falls into.
    let next = (end as f64 / per_bar).ceil() as i64;
    (0..count)
        .map(|k| {
            let bar = next - count as i64 + k as i64;
            if bar < 0 {
                return -1.0;
            }
            let from = (bar as f64 * per_bar).floor() as u64;
            let to = (((bar + 1) as f64 * per_bar).ceil() as u64).min(end);
            let from = from.max(live.level_start);
            if from >= to {
                return -1.0;
            }
            let at = |level: u64| (level - live.level_start) as usize;
            let loudest = levels[at(from)..at(to)].iter().copied().max();
            loudest.map_or(-1.0, |l| f64::from(l) / 255.0)
        })
        .collect()
}

/// `hevc · 1440p60 · 300 mb in ram · saves to ~/Videos/Clips`.
fn footer(live: &Live, bytes: u64, home: Option<&str>) -> String {
    let video = live.height.map_or_else(
        || format!("{} fps", live.framerate),
        |h| format!("{h}p{}", live.framerate),
    );
    format!(
        "{} · {video} · {} in ram · saves to {}",
        live.codec,
        format_size(bytes),
        short_path(&live.directory, home)
    )
}

/// `path` with the home directory as `~`.
fn short_path(path: &str, home: Option<&str>) -> String {
    home.filter(|h| Path::new(h).is_absolute() && *h != "/")
        .and_then(|h| Path::new(path).strip_prefix(h).ok())
        .map_or_else(
            || path.to_owned(),
            |rest| {
                if rest.as_os_str().is_empty() {
                    "~".to_owned()
                } else {
                    format!("~/{}", rest.display())
                }
            },
        )
}

/// The line below the buttons, and whether it is a failure.
fn notice(input: Input<'_>) -> (String, bool) {
    if input.ui.saving {
        return ("saving…".into(), false);
    }
    if !input.start_error.is_empty() {
        return (format!("cannot start: {}", input.start_error), true);
    }
    if !input.ui.change_error.is_empty() {
        let reason = &input.ui.change_error;
        return (format!("cannot change the screen: {reason}"), true);
    }
    match &input.ui.outcome {
        None => (String::new(), false),
        Some(SaveOutcome::Saved(path)) => {
            let name = Path::new(path)
                .file_name()
                .map_or_else(|| path.clone(), |n| n.to_string_lossy().into_owned());
            (format!("saved {name}"), false)
        }
        Some(SaveOutcome::Failed(reason)) => (format!("not saved: {reason}"), true),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::Event;

    fn live() -> Live {
        Live {
            window_seconds: 60,
            codec: "hevc".into(),
            height: Some(1440),
            framerate: 60,
            directory: "/home/d/Videos/Clips".into(),
            level_start: 0,
            level_milliseconds: 100,
            system: Some(vec![255; 600]),
            microphone: None,
        }
    }

    fn running(state: &str, seconds: f64, error: &str) -> UiState {
        UiState {
            daemon: Daemon::Running(Status {
                state: state.into(),
                buffered_seconds: seconds,
                buffered_bytes: 300_000_000,
                last_error: error.into(),
                wake_phrase: "off".into(),
                wake_phrase_model: String::new(),
                source: None,
            }),
            ..UiState::default()
        }
    }

    fn show(ui: &UiState, live: Option<&Live>) -> NowView {
        now_view(Input {
            ui,
            live,
            start_error: "",
            screen: "DP-1 (24E4)",
            home: Some("/home/d"),
        })
    }

    #[test]
    fn the_screen_can_be_changed_unless_a_start_is_under_way() {
        let of = |state: &str| {
            let v = show(&running(state, 5.0, ""), None);
            (v.change_label, v.change_hint)
        };
        let label = "change screen".to_owned();
        assert_eq!(
            of("recording"),
            (label.clone(), "the buffer starts again from zero".into())
        );
        for state in ["idle", "error"] {
            assert_eq!(of(state), (label.clone(), "starts recording it".into()));
        }
        for state in ["starting", "something new"] {
            assert_eq!(of(state), (String::new(), String::new()));
        }
        let gone = show(&UiState::default(), None);
        assert_eq!(gone.change_label, "");
    }

    #[test]
    fn a_failed_change_shows_until_something_newer_happens() {
        let mut ui = running("recording", 5.0, "");
        ui.apply(Event::ClipSaved("/c/a.mp4".into()));
        ui.apply(Event::SourceChangeFailed("no portal".into()));
        let v = show(&ui, None);
        assert_eq!(v.notice, "cannot change the screen: no portal");
        assert!(v.notice_failed);
        ui.apply(Event::SourceChangeAsked);
        assert_eq!(show(&ui, None).notice, "saved a.mp4");
        ui.apply(Event::SourceChangeFailed("no portal".into()));
        ui.apply(Event::ClipSaved("/c/b.mp4".into()));
        assert_eq!(show(&ui, None).notice, "saved b.mp4");
    }

    #[test]
    fn a_full_buffer() {
        let v = show(&running("recording", 60.7, ""), Some(&live()));
        assert_eq!(v.caption, "held in memory");
        assert_eq!(v.hero, "1:00");
        assert_eq!(v.detail, "of a 1:00 buffer · recording DP-1 (24E4)");
        assert!(v.timeline && !v.failed);
        assert_eq!(v.heading, "the last minute");
        assert_eq!(v.legend, "kept by “save 0:30”");
        assert_eq!(v.short_label, "save 0:30");
        assert_eq!(v.short_spoken, "save the last 30 seconds");
        assert_eq!(v.all_label, "save all 1:00");
        assert!(v.show_save && v.can_save_short && v.can_save_all);
        assert_eq!(v.start_label, "");
        assert_eq!(v.silence, "");
        assert_eq!(
            v.footer,
            "hevc · 1440p60 · 300 mb in ram · saves to ~/Videos/Clips"
        );
    }

    /// Below 30 s both buttons would save the same, so only "all" works.
    #[test]
    fn a_filling_buffer_offers_only_what_it_holds() {
        let v = show(&running("recording", 12.9, ""), Some(&live()));
        assert_eq!(v.hero, "0:12");
        assert_eq!(v.all_label, "save all 0:12");
        assert_eq!(v.short_label, "save 0:30");
        assert!(v.can_save_all && !v.can_save_short);
        assert_eq!(v.legend, "", "nothing to tell apart yet");

        let v = show(&running("recording", 0.4, ""), Some(&live()));
        assert!(!v.can_save_all);
    }

    #[test]
    fn a_short_buffer_has_no_short_save() {
        for seconds in [5, 30] {
            let live = Live {
                window_seconds: seconds,
                ..live()
            };
            let v = show(&running("recording", 31.0, ""), Some(&live));
            assert_eq!((v.short_label.as_str(), v.legend.as_str()), ("", ""));
            assert!(v.can_save_all && !v.can_save_short);
        }
    }

    #[test]
    fn before_the_first_reply_nothing_is_guessed() {
        let v = show(&running("recording", 8.0, ""), None);
        assert_eq!(v.hero, "0:08");
        assert_eq!(v.detail, "recording DP-1 (24E4)");
        assert!(!v.timeline);
        assert_eq!((v.short_label.as_str(), v.footer.as_str()), ("", ""));
        assert!(v.can_save_all);
    }

    #[test]
    fn no_audio_says_so() {
        let live = Live {
            system: None,
            ..live()
        };
        let v = show(&running("recording", 8.0, ""), Some(&live));
        assert_eq!(v.silence, "no sound is being recorded");
    }

    #[test]
    fn states_without_a_buffer() {
        let error = "cannot open the portal; it said no; start recording again to retry";
        let cases = [
            (running("starting", 0.0, ""), "starting…", "", false),
            (
                running("idle", 0.0, ""),
                "paused",
                "resume recording",
                false,
            ),
            (running("error", 0.0, error), "stopped", "try again", true),
            (running("odd", 0.0, ""), "unknown", "", false),
            (UiState::default(), "one moment…", "", false),
        ];
        for (ui, hero, start, failed) in cases {
            // A stale reply must not bring a timeline back.
            let v = show(&ui, Some(&live()));
            assert_eq!(v.hero, hero);
            assert_eq!(v.start_label, start, "{hero}");
            assert_eq!(v.failed, failed, "{hero}");
            assert!(
                !v.timeline && !v.can_save_all && !v.can_save_short,
                "{hero}"
            );
            assert_eq!(v.footer, "", "{hero}");
        }
        let v = show(&running("error", 0.0, error), None);
        assert_eq!(v.detail, "cannot open the portal; it said no");
    }

    /// Whatever else a newer daemon reports, the page must not say that
    /// something is recorded.
    #[test]
    fn an_unknown_state_is_named_and_offers_nothing() {
        for error in ["", "boom"] {
            let v = show(&running("switching", 31.0, error), Some(&live()));
            let expected = NowView {
                caption: "live buffer".into(),
                hero: "unknown".into(),
                detail: "the recorder says “switching”".into(),
                ..NowView::default()
            };
            assert_eq!(v, expected);
        }
    }

    #[test]
    fn a_missing_and_an_unreachable_daemon() {
        let mut ui = UiState::default();
        ui.apply(Event::DaemonGone);
        let v = show(&ui, None);
        assert_eq!(v.hero, "not running");
        assert!(v.detail.contains("tray"));
        assert!(!v.show_save && v.start_label.is_empty());

        ui.apply(Event::Unreachable("no session bus".into()));
        let v = show(&ui, None);
        assert_eq!((v.hero.as_str(), v.failed), ("no answer", true));
        assert_eq!(v.detail, "no session bus");
    }

    #[test]
    fn saving_blocks_the_buttons_and_the_result_is_shown() {
        let mut ui = running("recording", 60.0, "");
        ui.apply(Event::SaveStarted);
        let v = show(&ui, Some(&live()));
        assert_eq!((v.notice.as_str(), v.notice_failed), ("saving…", false));
        assert!(!v.can_save_all && !v.can_save_short);
        assert_ne!(v.legend, "", "the box stays while saving");

        ui.apply(Event::SaveReturned(Ok("/clips/a.mp4".into())));
        let v = show(&ui, Some(&live()));
        assert_eq!((v.notice.as_str(), v.notice_failed), ("saved a.mp4", false));
        assert!(v.can_save_all);

        ui.apply(Event::SaveFailed("disk full".into()));
        let v = show(&ui, Some(&live()));
        assert_eq!(
            (v.notice.as_str(), v.notice_failed),
            ("not saved: disk full", true)
        );
    }

    #[test]
    fn a_failed_resume_is_shown() {
        let v = now_view(Input {
            ui: &running("idle", 0.0, ""),
            live: None,
            start_error: "no bus",
            screen: "DP-1",
            home: None,
        });
        assert_eq!(v.notice, "cannot start: no bus");
        assert!(v.notice_failed);
    }

    #[test]
    fn headings_follow_the_length() {
        for (seconds, text) in [
            (5, "the last 5 seconds"),
            (45, "the last 45 seconds"),
            (60, "the last minute"),
            (120, "the last two minutes"),
            (150, "the last 2:30"),
            (720, "the last twelve minutes"),
            (1800, "the last 30 minutes"),
        ] {
            assert_eq!(heading(seconds), text);
        }
    }

    fn labels(window: u32) -> Vec<String> {
        ticks(window).into_iter().map(|t| t.label).collect()
    }

    #[test]
    fn ticks_follow_the_length() {
        assert_eq!(labels(120), ["−2:00", "−1:30", "−1:00", "−0:30", "now"]);
        assert_eq!(labels(60), ["−1:00", "−0:45", "−0:30", "−0:15", "now"]);
        assert_eq!(labels(45), ["−0:45", "−0:30", "−0:20", "−0:10", "now"]);
        assert_eq!(labels(1800), ["−30:00", "−20:00", "−10:00", "now"]);
        let at: Vec<f64> = ticks(120).iter().map(|t| t.at).collect();
        assert_eq!(at, [0.0, 0.25, 0.5, 0.75, 1.0]);
        assert_eq!(ticks(0), []);
    }

    /// Any configurable length: few labels, in order, none crowded.
    #[test]
    fn ticks_never_crowd() {
        for window in 5..=1800 {
            let ticks = ticks(window);
            assert!((3..=7).contains(&ticks.len()), "{window}: {ticks:?}");
            assert_eq!(ticks[0].at, 0.0);
            assert_eq!(ticks.last().unwrap().label, "now");
            for pair in ticks.windows(2) {
                assert!(pair[1].at - pair[0].at > 0.08, "{window}: {ticks:?}");
            }
        }
    }

    #[test]
    fn the_box_covers_the_last_30_seconds() {
        assert_eq!(keep_from(94, 120), 70); // 23.5 bars, rounded up
        assert_eq!(keep_from(94, 60), 47);
        assert_eq!(keep_from(94, 30), 0);
        assert_eq!(keep_from(94, 10), 0);
        assert_eq!(keep_from(0, 60), 0);
    }

    fn with_levels(window_seconds: u32, level_start: u64) -> Live {
        Live {
            window_seconds,
            level_start,
            ..live()
        }
    }

    #[test]
    fn bars_take_the_loudest_level_of_their_time() {
        // 10 s in 10 bars: ten levels each.
        let mut levels = vec![0; 100];
        levels[37] = 255;
        levels[99] = 51;
        let b = bars(&with_levels(10, 0), &levels, 10);
        assert_eq!(b, [0.0, 0.0, 0.0, 1.0, 0.0, 0.0, 0.0, 0.0, 0.0, 0.2]);
    }

    #[test]
    fn bars_are_missing_where_nothing_is_buffered() {
        let b = bars(&with_levels(10, 0), &[255; 25], 10);
        assert_eq!(b[..7], [-1.0; 7]);
        assert_eq!(b[7..], [1.0; 3]);
        assert_eq!(bars(&with_levels(10, 0), &[], 4), [-1.0; 4]);
        // A buffer that starts late in the capture (its old end was cut).
        let b = bars(&with_levels(10, 950), &[255; 50], 10);
        assert_eq!(b[..5], [-1.0; 5]);
        assert_eq!(b[5..], [1.0; 5]);
    }

    /// Consecutive replies move the bars, they don't reshape them.
    #[test]
    fn bars_keep_their_heights_while_moving() {
        let sound = |i: u64| u8::try_from(i * 7919 % 256).unwrap();
        let reply = |end: u64| -> Vec<f64> {
            let start = end - 600;
            let levels: Vec<u8> = (start..end).map(sound).collect();
            bars(&with_levels(60, start), &levels, 94)
        };
        // 94 bars of 6.38 levels each: 3 replies, half a second apart.
        let (a, b) = (reply(3000), reply(3300));
        // 300 levels are exactly 47 bars.
        assert_eq!(a[48..93], b[1..46]);
    }

    #[test]
    fn more_bars_than_levels_leave_no_holes() {
        let b = bars(&with_levels(5, 0), &[255; 50], 200);
        assert_eq!(b, [1.0; 200]);
    }

    #[test]
    fn bars_need_a_length() {
        assert_eq!(bars(&with_levels(0, 0), &[1], 10), [0.0; 0]);
        assert_eq!(bars(&with_levels(10, 0), &[1], 0), [0.0; 0]);
    }

    #[test]
    fn home_is_shortened_only_as_a_whole_folder() {
        assert_eq!(short_path("/home/d/a", Some("/home/d")), "~/a");
        assert_eq!(short_path("/home/d", Some("/home/d")), "~");
        assert_eq!(short_path("/home/dan/a", Some("/home/d")), "/home/dan/a");
        assert_eq!(short_path("/srv/a", None), "/srv/a");
        assert_eq!(short_path("/srv/a", Some("/")), "/srv/a");
    }

    #[test]
    fn the_footer_without_a_known_size() {
        let live = Live {
            height: None,
            codec: "h264".into(),
            ..live()
        };
        assert_eq!(
            footer(&live, 0, None),
            "h264 · 60 fps · 0 b in ram · saves to /home/d/Videos/Clips"
        );
    }
}
