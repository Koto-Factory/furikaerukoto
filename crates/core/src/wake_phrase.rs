//! The wake phrase (#110, ADR 0024): which model listens for it, when a score
//! counts, and what the model's download is up to. No audio, no network and
//! no file system here.

use std::ffi::OsString;
use std::fmt;
use std::path::PathBuf;
use std::time::Duration;

/// A detection model that is downloaded on request.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Model {
    /// What to say.
    pub phrase: &'static str,
    /// Its file name on disk.
    pub file: &'static str,
    /// Where it is downloaded from.
    pub url: &'static str,
    /// Exact size in bytes.
    pub size: u64,
    /// SHA-256 in lower-case hex.
    pub sha256: &'static str,
}

/// `LiveKit`'s ready-made model (Apache-2.0).
pub const MODEL: Model = Model {
    phrase: "hey jarvis",
    file: "hey_jarvis.onnx",
    url: "https://github.com/livekit/livekit-wakeword/releases/download/v2.2.0/hey_jarvis.onnx",
    size: 7_406_177,
    sha256: "8b554c50809888ac14f67fa21acc3bd85e58f5678ee4f2be5d0041f9a2e62843",
};

impl Model {
    /// Whether a file of `size` bytes with this SHA-256 is the model.
    ///
    /// # Errors
    /// What is wrong with it, for the user.
    pub fn check(&self, size: u64, sha256: &str) -> Result<(), String> {
        if size != self.size {
            return Err(format!(
                "the file has {size} bytes instead of {}",
                self.size
            ));
        }
        if sha256 != self.sha256 {
            return Err("the file is not the expected one (its checksum differs)".into());
        }
        Ok(())
    }
}

/// `$XDG_DATA_HOME/furikaerukoto/models/` and the model's file name, falling
/// back to `$HOME/.local/share` when `XDG_DATA_HOME` is unset, empty or
/// relative. `None` if neither gives an absolute directory.
#[must_use]
pub fn model_path(xdg_data_home: Option<OsString>, home: Option<OsString>) -> Option<PathBuf> {
    let absolute = |dir: Option<OsString>| dir.map(PathBuf::from).filter(|p| p.is_absolute());
    let base =
        absolute(xdg_data_home).or_else(|| absolute(home).map(|h| h.join(".local/share")))?;
    Some(base.join("furikaerukoto/models").join(MODEL.file))
}

/// Whether the daemon listens for the phrase, and why not (`WakePhrase` on
/// D-Bus).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum Listening {
    /// Switched off, or nothing is being recorded.
    #[default]
    Off,
    /// The microphone is being listened to.
    Listening,
    /// The model is missing or not the right file.
    NoModel,
    /// The microphone is not recorded, so there is nothing to listen to.
    NoMicrophone,
    /// The microphone was left out because it is a Bluetooth one (ADR 0021).
    Bluetooth,
    /// Detection failed; the log says why.
    Failed,
}

impl fmt::Display for Listening {
    /// As on D-Bus.
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(match self {
            Self::Off => "off",
            Self::Listening => "listening",
            Self::NoModel => "no_model",
            Self::NoMicrophone => "no_microphone",
            Self::Bluetooth => "bluetooth",
            Self::Failed => "failed",
        })
    }
}

/// Scores from here on count as the phrase: what `LiveKit` calibrates its
/// models for.
pub const THRESHOLD: f32 = 0.5;

/// How long after a detection further ones are ignored.
pub const COOLDOWN: Duration = Duration::from_secs(2);

/// Turns scores into detections, one per utterance.
#[derive(Debug, Clone, Copy, Default)]
pub struct Trigger {
    last: Option<Duration>,
}

impl Trigger {
    /// Whether `score`, at `now` on any steady clock, is a new detection.
    pub fn hear(&mut self, score: f32, now: Duration) -> bool {
        let rested = self
            .last
            .is_none_or(|last| now.saturating_sub(last) >= COOLDOWN);
        let heard = rested && score >= THRESHOLD;
        if heard {
            self.last = Some(now);
        }
        heard
    }
}

/// The model on this computer, as the settings page shows it.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub enum Download {
    /// Not there.
    #[default]
    Missing,
    /// On its way, with the bytes so far.
    Running(u64),
    /// The last download failed, and why.
    Failed(String),
    /// There and usable.
    Ready,
}

impl Download {
    /// Short key for the page: `missing`, `running`, `failed` or `ready`.
    #[must_use]
    pub fn kind(&self) -> &'static str {
        match self {
            Self::Missing => "missing",
            Self::Running(_) => "running",
            Self::Failed(_) => "failed",
            Self::Ready => "ready",
        }
    }

    /// Bytes so far; 0 unless running.
    #[must_use]
    pub fn received(&self) -> u64 {
        match self {
            Self::Running(bytes) => *bytes,
            _ => 0,
        }
    }

    /// What a look at the disk found. Leaves a running download alone, and
    /// keeps the reason of a failed one while there is still no model.
    pub fn found(&mut self, usable: bool) {
        match (&self, usable) {
            (Self::Running(_), _) | (Self::Failed(_), false) => {}
            (_, true) => *self = Self::Ready,
            (_, false) => *self = Self::Missing,
        }
    }

    /// Starts a download; `false` if one is running or none is needed.
    pub fn start(&mut self) -> bool {
        let startable = matches!(self, Self::Missing | Self::Failed(_));
        if startable {
            *self = Self::Running(0);
        }
        startable
    }

    /// `total` bytes have arrived. `false`: more than `model` has, so this is
    /// not the model and the download must stop.
    pub fn arrived(&mut self, total: u64, model: &Model) -> bool {
        let expected = matches!(self, Self::Running(_)) && total <= model.size;
        if expected {
            *self = Self::Running(total);
        }
        expected
    }

    /// The download is over: the checked file is in place, or why not.
    pub fn finished(&mut self, result: Result<(), String>) {
        if matches!(self, Self::Running(_)) {
            *self = result.map_or_else(Self::Failed, |()| Self::Ready);
        }
    }

    /// The user cancelled; `false` if nothing was running.
    pub fn cancel(&mut self) -> bool {
        let running = matches!(self, Self::Running(_));
        if running {
            *self = Self::Missing;
        }
        running
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn at(ms: u64) -> Duration {
        Duration::from_millis(ms)
    }

    #[test]
    fn the_model_comes_over_https_and_has_a_real_checksum() {
        assert!(MODEL.url.starts_with("https://"));
        assert!(MODEL.url.ends_with(MODEL.file));
        assert_eq!(MODEL.sha256.len(), 64);
        let hex = |c: char| c.is_ascii_digit() || ('a'..='f').contains(&c);
        assert!(MODEL.sha256.chars().all(hex));
    }

    #[test]
    fn only_the_right_file_passes_the_check() {
        assert_eq!(MODEL.check(MODEL.size, MODEL.sha256), Ok(()));
        let short = MODEL.check(1000, MODEL.sha256).unwrap_err();
        assert!(
            short.contains("1000") && short.contains("7406177"),
            "{short}"
        );
        let other = MODEL.check(MODEL.size, &"0".repeat(64)).unwrap_err();
        assert!(other.contains("checksum"), "{other}");
    }

    #[test]
    fn the_model_lives_in_the_data_folder() {
        let os = |s: &str| Some(OsString::from(s));
        let want = |base: &str| {
            Some(PathBuf::from(format!(
                "{base}/furikaerukoto/models/hey_jarvis.onnx"
            )))
        };
        assert_eq!(model_path(os("/data"), os("/home/d")), want("/data"));
        for unusable in [None, os(""), os("relative")] {
            assert_eq!(
                model_path(unusable, os("/home/d")),
                want("/home/d/.local/share")
            );
        }
        assert_eq!(model_path(None, None), None);
        assert_eq!(model_path(None, os("relative")), None);
    }

    #[test]
    fn listening_has_the_names_of_the_bus() {
        for (listening, name) in [
            (Listening::Off, "off"),
            (Listening::Listening, "listening"),
            (Listening::NoModel, "no_model"),
            (Listening::NoMicrophone, "no_microphone"),
            (Listening::Bluetooth, "bluetooth"),
            (Listening::Failed, "failed"),
        ] {
            assert_eq!(listening.to_string(), name);
        }
        assert_eq!(Listening::default(), Listening::Off);
    }

    #[test]
    fn a_score_at_the_threshold_is_a_detection() {
        assert!(!Trigger::default().hear(0.49, at(0)));
        assert!(Trigger::default().hear(0.5, at(0)));
        assert!(!Trigger::default().hear(f32::NAN, at(0)));
    }

    #[test]
    fn one_utterance_counts_once() {
        let mut t = Trigger::default();
        assert!(t.hear(0.9, at(1000)));
        assert!(!t.hear(0.95, at(1080)));
        assert!(!t.hear(0.9, at(2999)));
        assert!(t.hear(0.9, at(3000)));
        // An ignored score does not make the wait longer.
        assert!(!t.hear(0.9, at(4999)));
        assert!(t.hear(0.9, at(5000)));
    }

    #[test]
    fn a_download_runs_and_ends_ready() {
        let mut d = Download::default();
        assert_eq!((d.kind(), d.received()), ("missing", 0));
        assert!(d.start());
        assert_eq!((d.kind(), d.received()), ("running", 0));
        assert!(d.arrived(5000, &MODEL));
        assert_eq!(d.received(), 5000);
        assert!(!d.start(), "a second one");
        assert!(d.arrived(MODEL.size, &MODEL));
        d.finished(Ok(()));
        assert_eq!((d.kind(), d.received()), ("ready", 0));
        assert!(!d.start(), "it is there");
    }

    #[test]
    fn a_failed_download_says_why_and_can_be_tried_again() {
        let mut d = Download::default();
        d.start();
        d.finished(Err("no network".into()));
        assert_eq!(d, Download::Failed("no network".into()));
        assert_eq!(d.kind(), "failed");
        d.found(false);
        assert_eq!(d.kind(), "failed", "the reason stays");
        assert!(d.start());
        assert_eq!(d, Download::Running(0));
    }

    #[test]
    fn a_file_that_is_too_large_is_refused() {
        let mut d = Download::default();
        d.start();
        assert!(!d.arrived(MODEL.size + 1, &MODEL));
    }

    #[test]
    fn cancelling_goes_back_to_missing() {
        let mut d = Download::default();
        assert!(!d.cancel());
        d.start();
        d.arrived(5000, &MODEL);
        assert!(d.cancel());
        assert_eq!(d, Download::Missing);
        // What the network still reports afterwards changes nothing.
        assert!(!d.arrived(6000, &MODEL));
        d.finished(Err("aborted".into()));
        assert_eq!(d, Download::Missing);
        d.finished(Ok(()));
        assert_eq!(d, Download::Missing);
    }

    #[test]
    fn the_disk_decides_unless_a_download_runs() {
        let mut d = Download::default();
        d.found(true);
        assert_eq!(d, Download::Ready);
        d.found(false);
        assert_eq!(d, Download::Missing);
        d.start();
        d.found(false);
        assert_eq!(d, Download::Running(0));
        let mut d = Download::Failed("no network".into());
        d.found(true);
        assert_eq!(d, Download::Ready);
    }
}
