//! The wake phrases (#110, #122, ADRs 0024 and 0025): which ones there are,
//! where their models come from and how the files are named, when a score
//! counts, and what a model's download is up to. No audio, no network and no
//! file system here.

use std::ffi::OsString;
use std::fmt;
use std::path::PathBuf;
use std::time::Duration;

/// Tags of our model releases start with this; the version follows.
const TAG_PREFIX: &str = "wakeword-models-";

/// Where the files of our releases are.
const OUR_DOWNLOADS: &str = "https://github.com/Koto-Factory/furikaerukoto/releases/download/";

/// GitHub's API for our releases, newest first.
pub const RELEASES_URL: &str =
    "https://api.github.com/repos/Koto-Factory/furikaerukoto/releases?per_page=100";

/// No model is larger than this, in bytes. Ours have 7.4 MB.
pub const MAX_SIZE: u64 = 100_000_000;

/// The version of a model: three numbers, as in `wakeword-models-0.0.1`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub struct Version(u32, u32, u32);

impl Version {
    /// Reads `1.2.3`; `None` for anything else.
    #[must_use]
    pub fn parse(text: &str) -> Option<Self> {
        let mut parts = text.split('.').map(|part| {
            let plain = part.bytes().all(|b| b.is_ascii_digit());
            let padded = part.len() > 1 && part.starts_with('0');
            part.parse().ok().filter(|_| plain && !padded)
        });
        let version = Self(parts.next()??, parts.next()??, parts.next()??);
        parts.next().is_none().then_some(version)
    }
}

impl fmt::Display for Version {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}.{}.{}", self.0, self.1, self.2)
    }
}

/// A phrase that can be listened for (`[wake_phrase] model`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum Phrase {
    /// "hey clip that", our model.
    HeyClipThat,
    /// "video aufzeichnen", our model.
    VideoAufzeichnen,
    /// "hey jarvis", `LiveKit`'s ready-made model (Apache-2.0). The default,
    /// because it was the only one at first.
    #[default]
    HeyJarvis,
}

impl Phrase {
    /// All of them, in the order the settings page shows them.
    pub const ALL: [Self; 3] = [Self::HeyClipThat, Self::VideoAufzeichnen, Self::HeyJarvis];

    /// Its name in `config.toml`, on D-Bus and in file names.
    #[must_use]
    pub fn id(self) -> &'static str {
        match self {
            Self::HeyClipThat => "hey_clip_that",
            Self::VideoAufzeichnen => "video_aufzeichnen",
            Self::HeyJarvis => "hey_jarvis",
        }
    }

    /// The phrase with this [`Phrase::id`].
    #[must_use]
    pub fn from_id(id: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|phrase| phrase.id() == id)
    }

    /// What to say.
    #[must_use]
    pub fn words(self) -> &'static str {
        match self {
            Self::HeyClipThat => "hey clip that",
            Self::VideoAufzeichnen => "video aufzeichnen",
            Self::HeyJarvis => "hey jarvis",
        }
    }

    /// The language to say it in.
    #[must_use]
    pub fn language(self) -> &'static str {
        match self {
            Self::VideoAufzeichnen => "German",
            Self::HeyClipThat | Self::HeyJarvis => "English",
        }
    }

    /// Whether we make its model, so that our releases may have a newer one.
    #[must_use]
    pub fn ours(self) -> bool {
        self != Self::HeyJarvis
    }

    /// The model known without asking anyone.
    #[must_use]
    pub fn built_in(self) -> Model {
        let (version, size, sha256) = match self {
            Self::HeyClipThat => (
                Version(0, 0, 1),
                7_406_180,
                "c94055ce7ae6a3b60b557aeb56b8da51fc52847210cdf8eb78f8083d071ffe2b",
            ),
            Self::VideoAufzeichnen => (
                Version(0, 0, 1),
                7_406_184,
                "36cbe81174d177fcf88c8494eb9cd5bbdbc0f754e0c4715fb853c43ab7d6284b",
            ),
            Self::HeyJarvis => (
                Version(2, 2, 0),
                7_406_177,
                "8b554c50809888ac14f67fa21acc3bd85e58f5678ee4f2be5d0041f9a2e62843",
            ),
        };
        Model {
            phrase: self,
            version,
            size,
            sha256: sha256.to_owned(),
        }
    }

    /// The newest model for it among `assets`, or the built-in one if none is
    /// newer.
    #[must_use]
    pub fn newest(self, assets: &[Asset]) -> Model {
        let built_in = self.built_in();
        assets
            .iter()
            .filter_map(|asset| asset.model(self))
            .filter(|model| model.version > built_in.version)
            .max_by_key(|model| model.version)
            .unwrap_or(built_in)
    }

    /// Its models among the `names` of the files in [`models_dir`], newest
    /// first. The names only say what the files should be.
    pub fn stored<'a>(self, names: impl IntoIterator<Item = &'a str>) -> Vec<Stored> {
        let mut found: Vec<_> = names
            .into_iter()
            .filter_map(|name| self.stored_as(name))
            .collect();
        found.sort_by_key(|model| std::cmp::Reverse(model.version));
        found
    }

    fn stored_as(self, name: &str) -> Option<Stored> {
        let (version, sha256) = if self.ours() {
            let rest = name.strip_prefix(self.id())?.strip_prefix('-')?;
            let (version, sha256) = rest.strip_suffix(".onnx")?.split_once('-')?;
            let sha256 = Some(sha256).filter(|sum| is_sha256(sum))?;
            (Version::parse(version)?, sha256.to_owned())
        } else {
            let model = self.built_in();
            (name == model.file()).then_some((model.version, model.sha256))?
        };
        Some(Stored {
            phrase: self,
            version,
            file: name.to_owned(),
            sha256,
        })
    }
}

/// SHA-256 in lower-case hex.
fn is_sha256(text: &str) -> bool {
    let hex = |b: u8| b.is_ascii_digit() || (b'a'..=b'f').contains(&b);
    text.len() == 64 && text.bytes().all(hex)
}

/// A file of one of our releases, as GitHub's API describes it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Asset {
    /// Tag of the release.
    pub tag: String,
    /// Whether the release is only a preview.
    pub prerelease: bool,
    /// File name.
    pub name: String,
    /// Size in bytes.
    pub size: u64,
    /// `sha256:` and the checksum.
    pub digest: String,
}

impl Asset {
    /// The model for `phrase`, if that is what this file is.
    fn model(&self, phrase: Phrase) -> Option<Model> {
        let fits = phrase.ours()
            && !self.prerelease
            && self.name.strip_suffix(".onnx") == Some(phrase.id())
            && (1..=MAX_SIZE).contains(&self.size);
        let sha256 = self.digest.strip_prefix("sha256:")?;
        (fits && is_sha256(sha256)).then_some(Model {
            phrase,
            version: Version::parse(self.tag.strip_prefix(TAG_PREFIX)?)?,
            size: self.size,
            sha256: sha256.to_owned(),
        })
    }
}

/// A detection model that can be downloaded.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Model {
    /// What it hears.
    pub phrase: Phrase,
    /// Its version.
    pub version: Version,
    /// Exact size in bytes.
    pub size: u64,
    /// SHA-256 in lower-case hex.
    pub sha256: String,
}

impl Model {
    /// Where it is downloaded from.
    #[must_use]
    pub fn url(&self) -> String {
        let (id, version) = (self.phrase.id(), self.version);
        if self.phrase.ours() {
            format!("{OUR_DOWNLOADS}{TAG_PREFIX}{version}/{id}.onnx")
        } else {
            format!(
                "https://github.com/livekit/livekit-wakeword/releases/download/v{version}/{id}.onnx"
            )
        }
    }

    /// Its file name in [`models_dir`]. It carries version and checksum, so
    /// a file says itself what it must be.
    #[must_use]
    pub fn file(&self) -> String {
        let id = self.phrase.id();
        if self.phrase.ours() {
            format!("{id}-{}-{}.onnx", self.version, self.sha256)
        } else {
            format!("{id}.onnx")
        }
    }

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

/// A model's file on this computer, going by its name.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Stored {
    /// What it hears.
    pub phrase: Phrase,
    /// Its version.
    pub version: Version,
    /// File name in [`models_dir`].
    pub file: String,
    /// The SHA-256 its content must have.
    pub sha256: String,
}

impl Stored {
    /// ID and version, as in `WakePhraseModel` on D-Bus.
    #[must_use]
    pub fn name(&self) -> String {
        format!("{}-{}", self.phrase.id(), self.version)
    }
}

/// `$XDG_DATA_HOME/furikaerukoto/models`, falling back to
/// `$HOME/.local/share` when `XDG_DATA_HOME` is unset, empty or relative.
/// `None` if neither gives an absolute directory.
#[must_use]
pub fn models_dir(xdg_data_home: Option<OsString>, home: Option<OsString>) -> Option<PathBuf> {
    let absolute = |dir: Option<OsString>| dir.map(PathBuf::from).filter(|p| p.is_absolute());
    let base =
        absolute(xdg_data_home).or_else(|| absolute(home).map(|h| h.join(".local/share")))?;
    Some(base.join("furikaerukoto/models"))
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

impl Listening {
    /// All of them.
    pub const ALL: [Self; 6] = [
        Self::Off,
        Self::Listening,
        Self::NoModel,
        Self::NoMicrophone,
        Self::Bluetooth,
        Self::Failed,
    ];

    /// The one with this name on D-Bus; `None` for one that only a newer
    /// daemon knows.
    #[must_use]
    pub fn from_name(name: &str) -> Option<Self> {
        Self::ALL
            .into_iter()
            .find(|state| state.to_string() == name)
    }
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

/// What a download is up to.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
enum Download {
    #[default]
    Idle,
    /// On its way, with the bytes so far.
    Running(u64),
    /// The last one failed, and why.
    Failed(String),
}

/// What the settings page says about a phrase's model.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ModelState {
    /// Not there.
    Missing,
    /// Being downloaded, also as an update.
    Running,
    /// The last download failed; an older version may be there.
    Failed,
    /// There, and a newer one can be downloaded.
    Update,
    /// The newest one is there.
    Ready,
}

/// One phrase's model on this computer, as the settings page shows it.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct OnDisk {
    /// The usable model that is there. Stays usable during an update.
    installed: Option<Version>,
    /// The newest one that can be downloaded.
    offered: Option<Version>,
    download: Download,
}

impl OnDisk {
    /// What to say about it.
    #[must_use]
    pub fn state(&self) -> ModelState {
        match (&self.download, self.installed) {
            (Download::Running(_), _) => ModelState::Running,
            (Download::Failed(_), _) => ModelState::Failed,
            (Download::Idle, None) => ModelState::Missing,
            (Download::Idle, Some(_)) if self.wanted() => ModelState::Update,
            (Download::Idle, Some(_)) => ModelState::Ready,
        }
    }

    /// The version that is there and usable.
    #[must_use]
    pub fn installed(&self) -> Option<Version> {
        self.installed
    }

    /// The newest version that can be downloaded, once known.
    #[must_use]
    pub fn offered(&self) -> Option<Version> {
        self.offered
    }

    /// Bytes so far; 0 unless running.
    #[must_use]
    pub fn received(&self) -> u64 {
        match self.download {
            Download::Running(bytes) => bytes,
            _ => 0,
        }
    }

    /// Why the last download failed; empty otherwise.
    #[must_use]
    pub fn failure(&self) -> &str {
        match &self.download {
            Download::Failed(reason) => reason,
            _ => "",
        }
    }

    /// Whether there is something to download.
    fn wanted(&self) -> bool {
        self.installed.is_none() || self.offered > self.installed
    }

    /// Forgets a failure that no longer matters.
    fn settle(&mut self) {
        if !self.wanted() && matches!(self.download, Download::Failed(_)) {
            self.download = Download::Idle;
        }
    }

    /// What a look at the disk found. Leaves a running download alone, and
    /// keeps the reason of a failed one while it is still needed.
    pub fn found(&mut self, installed: Option<Version>) {
        self.installed = installed;
        self.settle();
    }

    /// `version` is the newest that can be downloaded.
    pub fn offer(&mut self, version: Version) {
        self.offered = Some(version);
        self.settle();
    }

    /// Starts a download; `false` if one is running or none is needed.
    pub fn start(&mut self) -> bool {
        let startable = self.wanted() && !matches!(self.download, Download::Running(_));
        if startable {
            self.download = Download::Running(0);
        }
        startable
    }

    /// `total` bytes have arrived. `false`: more than the `size` of the
    /// model, so this is not the model and the download must stop.
    pub fn arrived(&mut self, total: u64, size: u64) -> bool {
        let expected = matches!(self.download, Download::Running(_)) && total <= size;
        if expected {
            self.download = Download::Running(total);
        }
        expected
    }

    /// The download is over: the checked file of this version is in place,
    /// or why not.
    pub fn finished(&mut self, result: Result<Version, String>) {
        if !matches!(self.download, Download::Running(_)) {
            return;
        }
        self.download = match result {
            Ok(version) => {
                self.installed = Some(version);
                Download::Idle
            }
            Err(reason) => Download::Failed(reason),
        };
    }

    /// The user cancelled; `false` if nothing was running.
    pub fn cancel(&mut self) -> bool {
        let running = matches!(self.download, Download::Running(_));
        if running {
            self.download = Download::Idle;
        }
        running
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const SHA: &str = "ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad";

    fn v(text: &str) -> Version {
        Version::parse(text).unwrap()
    }

    fn asset(tag: &str, name: &str) -> Asset {
        Asset {
            tag: tag.into(),
            prerelease: false,
            name: name.into(),
            size: 7_000_000,
            digest: format!("sha256:{SHA}"),
        }
    }

    fn at(ms: u64) -> Duration {
        Duration::from_millis(ms)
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
            assert_eq!(Listening::from_name(name), Some(listening));
        }
        for unknown in ["", "Off", "napping"] {
            assert_eq!(Listening::from_name(unknown), None, "{unknown:?}");
        }
        assert_eq!(Listening::default(), Listening::Off);
    }

    /// One that is missing in `ALL` could not be read from D-Bus.
    #[test]
    fn all_has_every_state_of_listening() {
        // A new state does not compile here; it belongs in `ALL` too.
        let place = |state| match state {
            Listening::Off => 0,
            Listening::Listening => 1,
            Listening::NoModel => 2,
            Listening::NoMicrophone => 3,
            Listening::Bluetooth => 4,
            Listening::Failed => 5,
        };
        assert_eq!(Listening::ALL.map(place), [0, 1, 2, 3, 4, 5]);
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
    fn versions_are_three_numbers_and_ordered_as_such() {
        assert!(v("0.0.10") > v("0.0.9"));
        assert!(v("1.0.0") > v("0.9.9"));
        assert_eq!(v("0.12.3").to_string(), "0.12.3");
        for wrong in [
            "",
            "1",
            "1.2",
            "1.2.3.4",
            "1.2.x",
            "v1.2.3",
            "1.2.-3",
            "+1.2.3",
            "01.2.3",
            "1.2.3-rc1",
            "1..3",
            "99999999999.0.0",
        ] {
            assert_eq!(Version::parse(wrong), None, "{wrong:?}");
        }
    }

    #[test]
    fn every_phrase_has_an_id_and_a_built_in_model() {
        for phrase in Phrase::ALL {
            assert_eq!(Phrase::from_id(phrase.id()), Some(phrase));
            let model = phrase.built_in();
            assert_eq!(model.phrase, phrase);
            assert!(model.url().starts_with("https://github.com/"));
            assert!(model.url().ends_with(&format!("/{}.onnx", phrase.id())));
            assert!(is_sha256(&model.sha256));
        }
        assert_eq!(Phrase::from_id("hey_siri"), None);
        assert_eq!(Phrase::default(), Phrase::HeyJarvis);
        assert_eq!(Phrase::HeyClipThat.words(), "hey clip that");
    }

    #[test]
    fn the_newest_release_with_the_file_wins() {
        let assets = [
            asset("wakeword-models-0.0.9", "hey_clip_that.onnx"),
            asset("wakeword-models-0.0.10", "hey_clip_that.onnx"),
            asset("wakeword-models-0.0.11", "video_aufzeichnen.onnx"),
        ];
        let model = Phrase::HeyClipThat.newest(&assets);
        assert_eq!(model.version, v("0.0.10"));
        assert_eq!(model.size, 7_000_000);
        assert_eq!(model.sha256, SHA);
        assert_eq!(
            model.url(),
            "https://github.com/Koto-Factory/furikaerukoto/releases/download/\
             wakeword-models-0.0.10/hey_clip_that.onnx"
        );
        let other = Phrase::VideoAufzeichnen.newest(&assets);
        assert_eq!(other.version, v("0.0.11"));
    }

    #[test]
    fn without_a_newer_release_the_built_in_model_is_taken() {
        let phrase = Phrase::HeyClipThat;
        assert_eq!(phrase.newest(&[]), phrase.built_in());
        let same = asset("wakeword-models-0.0.1", "hey_clip_that.onnx");
        assert_eq!(phrase.newest(&[same]), phrase.built_in());
    }

    #[test]
    fn releases_that_do_not_fit_are_skipped() {
        let good = asset("wakeword-models-9.0.0", "hey_clip_that.onnx");
        let wrong = [
            Asset {
                tag: "v9.0.0".into(),
                ..good.clone()
            },
            Asset {
                tag: "wakeword-models-9".into(),
                ..good.clone()
            },
            Asset {
                prerelease: true,
                ..good.clone()
            },
            Asset {
                name: "hey_clip_that.onnx.sig".into(),
                ..good.clone()
            },
            Asset {
                size: 0,
                ..good.clone()
            },
            Asset {
                size: MAX_SIZE + 1,
                ..good.clone()
            },
            Asset {
                digest: String::new(),
                ..good.clone()
            },
            Asset {
                digest: "sha256:../../x".into(),
                ..good.clone()
            },
            Asset {
                digest: format!("sha512:{SHA}"),
                ..good.clone()
            },
        ];
        let phrase = Phrase::HeyClipThat;
        for asset in wrong {
            let model = phrase.newest(std::slice::from_ref(&asset));
            assert_eq!(model, phrase.built_in(), "{asset:?}");
        }
        assert_eq!(phrase.newest(&[good]).version, v("9.0.0"));
    }

    #[test]
    fn hey_jarvis_is_pinned() {
        let assets = [asset("wakeword-models-9.0.0", "hey_jarvis.onnx")];
        let phrase = Phrase::HeyJarvis;
        assert_eq!(phrase.newest(&assets), phrase.built_in());
        assert!(!phrase.ours());
    }

    #[test]
    fn only_the_right_file_passes_the_check() {
        let model = Phrase::HeyJarvis.built_in();
        assert_eq!(model.check(model.size, &model.sha256), Ok(()));
        let short = model.check(1000, &model.sha256).unwrap_err();
        assert!(
            short.contains("1000") && short.contains("7406177"),
            "{short}"
        );
        let other = model.check(model.size, &"0".repeat(64)).unwrap_err();
        assert!(other.contains("checksum"), "{other}");
    }

    #[test]
    fn models_live_in_the_data_folder() {
        let os = |s: &str| Some(OsString::from(s));
        let want = |base: &str| Some(PathBuf::from(format!("{base}/furikaerukoto/models")));
        assert_eq!(models_dir(os("/data"), os("/home/d")), want("/data"));
        for unusable in [None, os(""), os("relative")] {
            assert_eq!(
                models_dir(unusable, os("/home/d")),
                want("/home/d/.local/share")
            );
        }
        assert_eq!(models_dir(None, None), None);
        assert_eq!(models_dir(None, os("relative")), None);
    }

    /// Files from before there was a choice stay valid.
    #[test]
    fn hey_jarvis_keeps_its_file_name() {
        let model = Phrase::HeyJarvis.built_in();
        assert_eq!(model.file(), "hey_jarvis.onnx");
        let found = Phrase::HeyJarvis.stored(["hey_jarvis.onnx"]);
        assert_eq!(found.len(), 1);
        assert_eq!(found[0].sha256, model.sha256);
        assert_eq!(found[0].name(), "hey_jarvis-2.2.0");
    }

    #[test]
    fn stored_models_are_known_by_their_name_newest_first() {
        let model = Phrase::HeyClipThat.built_in();
        assert_eq!(
            model.file(),
            format!("hey_clip_that-0.0.1-{}.onnx", model.sha256)
        );
        let newer = format!("hey_clip_that-0.0.10-{SHA}.onnx");
        let names = [
            model.file(),
            newer.clone(),
            format!(".{newer}.part"),
            format!("video_aufzeichnen-3.0.0-{SHA}.onnx"),
            "hey_clip_that.onnx".into(),
            "hey_clip_that-0.0.2.onnx".into(),
            "hey_clip_that-0.0.2-abc.onnx".into(),
            "hey_jarvis.onnx".into(),
        ];
        let found = Phrase::HeyClipThat.stored(names.iter().map(String::as_str));
        let files: Vec<_> = found.iter().map(|m| m.file.as_str()).collect();
        assert_eq!(files, [newer.as_str(), &model.file()]);
        assert_eq!(found[0].sha256, SHA);
        assert_eq!(found[0].name(), "hey_clip_that-0.0.10");
    }

    #[test]
    fn a_download_runs_and_ends_ready() {
        let mut m = OnDisk::default();
        m.offer(v("0.0.1"));
        assert_eq!((m.state(), m.received()), (ModelState::Missing, 0));
        assert!(m.start());
        assert_eq!((m.state(), m.received()), (ModelState::Running, 0));
        assert!(m.arrived(5000, 6000));
        assert_eq!(m.received(), 5000);
        assert!(!m.start(), "a second one");
        assert!(m.arrived(6000, 6000));
        m.finished(Ok(v("0.0.1")));
        assert_eq!((m.state(), m.received()), (ModelState::Ready, 0));
        assert_eq!(m.installed(), Some(v("0.0.1")));
        assert!(!m.start(), "it is there");
    }

    #[test]
    fn a_newer_version_is_an_update() {
        let mut m = OnDisk::default();
        m.found(Some(v("0.0.1")));
        m.offer(v("0.0.1"));
        assert_eq!(m.state(), ModelState::Ready);
        m.offer(v("0.0.2"));
        assert_eq!(m.state(), ModelState::Update);
        assert!(m.start());
        assert_eq!(m.state(), ModelState::Running);
        assert_eq!(m.installed(), Some(v("0.0.1")), "usable all the time");
        m.finished(Ok(v("0.0.2")));
        assert_eq!(
            (m.state(), m.installed()),
            (ModelState::Ready, Some(v("0.0.2")))
        );
        m.offer(v("0.0.1"));
        assert_eq!(m.state(), ModelState::Ready, "never back to an older one");
    }

    #[test]
    fn a_failed_or_cancelled_update_leaves_the_old_model() {
        let mut m = OnDisk::default();
        m.found(Some(v("0.0.1")));
        m.offer(v("0.0.2"));
        m.start();
        m.finished(Err("no network".into()));
        assert_eq!((m.state(), m.failure()), (ModelState::Failed, "no network"));
        assert_eq!(m.installed(), Some(v("0.0.1")));
        assert!(m.start());
        assert!(m.cancel());
        assert_eq!(
            (m.state(), m.installed()),
            (ModelState::Update, Some(v("0.0.1")))
        );
    }

    #[test]
    fn a_failed_download_says_why_and_can_be_tried_again() {
        let mut m = OnDisk::default();
        m.start();
        m.finished(Err("no network".into()));
        assert_eq!((m.state(), m.failure()), (ModelState::Failed, "no network"));
        m.found(None);
        assert_eq!(m.state(), ModelState::Failed, "the reason stays");
        assert!(m.start());
        assert_eq!((m.state(), m.failure()), (ModelState::Running, ""));
    }

    #[test]
    fn a_failure_is_forgotten_once_the_newest_model_is_there() {
        let mut m = OnDisk::default();
        m.offer(v("0.0.1"));
        m.start();
        m.finished(Err("no network".into()));
        m.found(Some(v("0.0.1")));
        assert_eq!((m.state(), m.failure()), (ModelState::Ready, ""));
    }

    #[test]
    fn a_file_that_is_too_large_is_refused() {
        let mut m = OnDisk::default();
        m.start();
        assert!(!m.arrived(6001, 6000));
    }

    #[test]
    fn cancelling_goes_back_to_missing() {
        let mut m = OnDisk::default();
        assert!(!m.cancel());
        m.start();
        m.arrived(5000, 6000);
        assert!(m.cancel());
        assert_eq!(m.state(), ModelState::Missing);
        // What the network still reports afterwards changes nothing.
        assert!(!m.arrived(5500, 6000));
        m.finished(Err("aborted".into()));
        m.finished(Ok(v("0.0.1")));
        assert_eq!(m.state(), ModelState::Missing);
    }

    #[test]
    fn the_disk_decides_unless_a_download_runs() {
        let mut m = OnDisk::default();
        m.found(Some(v("0.0.1")));
        assert_eq!(m.state(), ModelState::Ready);
        m.found(None);
        assert_eq!(m.state(), ModelState::Missing);
        m.start();
        m.found(None);
        assert_eq!(m.state(), ModelState::Running);
    }
}
