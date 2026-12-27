//! The user's configuration model (`config.toml`, issue #16): defaults,
//! validation and the [`ReplayConfig`] it implies.
//!
//! This module never touches the file system; the daemon reads the file and
//! hands the text over.

use std::fmt;
use std::ops::RangeInclusive;
use std::path::{Path, PathBuf};

use toml::Spanned;
use toml::de::{DeString, DeTable, DeValue};

use crate::packet::SECOND;
use crate::replay::ReplayConfig;
use crate::wake_phrase::Phrase;

/// Bit rate of one AAC audio track in bit/s (ADR 0003). Not configurable.
pub const AUDIO_BITRATE: u64 = 160_000;

/// Allowed `buffer.seconds`.
pub const SECONDS: RangeInclusive<u32> = 5..=1800;
/// Allowed `buffer.memory_cap_mb`.
pub const MEMORY_CAP_MB: RangeInclusive<u32> = 16..=65_536;
/// Allowed `video.framerate`.
pub const FRAMERATE: RangeInclusive<u32> = 1..=240;
/// Allowed `video.bitrate_kbps`.
pub const BITRATE_KBPS: RangeInclusive<u32> = 1000..=200_000;

/// Video codec of the encoder and the clip.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Codec {
    /// H.265 / HEVC (default).
    Hevc,
    /// H.264 / AVC.
    H264,
}

impl fmt::Display for Codec {
    /// As in the file.
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(match self {
            Self::Hevc => "hevc",
            Self::H264 => "h264",
        })
    }
}

/// What encodes the video (ADR 0023).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum EncoderKind {
    /// `"gpu"`: the GPU's encoder, through VA-API.
    #[default]
    Gpu,
    /// `"software"`: the CPU, always H.264.
    Software,
}

impl fmt::Display for EncoderKind {
    /// As in the file.
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(match self {
            Self::Gpu => "gpu",
            Self::Software => "software",
        })
    }
}

/// Output resolution of the video stream.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Resolution {
    /// The captured size, no scaling (default).
    Native,
    /// Scaled to exactly this size.
    Scaled {
        /// Width in pixels; even.
        width: u32,
        /// Height in pixels; even.
        height: u32,
    },
}

impl fmt::Display for Resolution {
    /// As in the file.
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Native => f.write_str("native"),
            Self::Scaled { width, height } => write!(f, "{width}x{height}"),
        }
    }
}

/// The whole configuration file. Every field has a default.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct Config {
    /// `[buffer]`
    pub buffer: BufferConfig,
    /// `[video]`
    pub video: VideoConfig,
    /// `[audio]`
    pub audio: AudioConfig,
    /// `[clips]`
    pub clips: ClipsConfig,
    /// `[notifications]`
    pub notifications: NotificationsConfig,
    /// `[popup]`
    pub popup: PopupConfig,
    /// `[wake_phrase]`
    pub wake_phrase: WakePhraseConfig,
    /// `[appearance]`
    pub appearance: AppearanceConfig,
}

/// `[buffer]`: how much history is kept and how much memory it may use.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct BufferConfig {
    /// Replay window N in seconds (ADR 0002).
    pub seconds: u32,
    /// Explicit memory cap in MB (10^6 bytes); `None` derives it from the
    /// bit rates.
    pub memory_cap_mb: Option<u32>,
}

/// `[video]`: encoder settings.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct VideoConfig {
    /// GPU or CPU.
    pub encoder: EncoderKind,
    /// Codec of the GPU encoder; ignored in software (ADR 0023).
    pub codec: Codec,
    /// Output size.
    pub resolution: Resolution,
    /// Constant frame rate in fps (ADR 0004).
    pub framerate: u32,
    /// Target bit rate in kbit/s.
    pub bitrate_kbps: u32,
}

/// How the recorded audio sources are stored in a clip (ADR 0020).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum AudioTracks {
    /// `"mixed"`: one track with every source in it.
    #[default]
    Mixed,
    /// `"separate"`: one track per source.
    Separate,
}

/// `[audio]`: which sources are recorded (acted on by #13), and how they
/// are stored.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct AudioConfig {
    /// System audio.
    pub system: bool,
    /// Microphone.
    pub microphone: bool,
    /// Record the microphone even if it is a Bluetooth headset's, which
    /// switches the headset to its low-quality profile (ADR 0021).
    pub bluetooth_microphone: bool,
    /// One track for all sources, or one each (ADR 0020).
    pub tracks: AudioTracks,
}

impl AudioConfig {
    /// How many audio tracks this records.
    #[must_use]
    pub fn track_count(&self) -> u32 {
        let sources = u32::from(self.system) + u32::from(self.microphone);
        match self.tracks {
            AudioTracks::Mixed => sources.min(1),
            AudioTracks::Separate => sources,
        }
    }
}

/// `[clips]`: where clips go (acted on by #15).
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct ClipsConfig {
    /// Absolute clip directory; `None` means #15's default.
    pub directory: Option<PathBuf>,
}

/// `[notifications]`: desktop notifications on save and failure (#19).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct NotificationsConfig {
    /// Whether the daemon sends any.
    pub enabled: bool,
}

impl Default for NotificationsConfig {
    fn default() -> Self {
        Self { enabled: true }
    }
}

/// `[popup]`: the save popup overlay (#70, ADR 0013).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct PopupConfig {
    /// Whether the popup process shows it.
    pub enabled: bool,
}

impl Default for PopupConfig {
    fn default() -> Self {
        Self { enabled: true }
    }
}

/// `[wake_phrase]`: saving a clip by voice (#110, ADR 0024). Off unless the
/// user asks for it.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct WakePhraseConfig {
    /// Whether the daemon listens for the phrase.
    pub enabled: bool,
    /// Which phrase it listens for (ADR 0025).
    pub model: Phrase,
}

/// The colours of the app and its icon (ADR 0028).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum ColorScheme {
    /// `"indigo"`: the design concept's blue and purple.
    #[default]
    Indigo,
    /// `"mono"`: greys. Was `"monochrome"` in 0.3.0 (ADR 0031).
    Mono,
    /// `"forest"`: greens and amber (#139).
    Forest,
}

impl ColorScheme {
    /// Every scheme, in the order they are offered.
    pub const ALL: [Self; 3] = [Self::Indigo, Self::Mono, Self::Forest];

    /// The scheme called `id` in the file, by its old name too.
    #[must_use]
    pub fn from_id(id: &str) -> Option<Self> {
        if id == "monochrome" {
            return Some(Self::Mono);
        }
        Self::ALL.into_iter().find(|scheme| scheme.id() == id)
    }

    /// As in the file.
    #[must_use]
    pub fn id(self) -> &'static str {
        match self {
            Self::Indigo => "indigo",
            Self::Mono => "mono",
            Self::Forest => "forest",
        }
    }
}

impl fmt::Display for ColorScheme {
    /// As in the file.
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.id())
    }
}

/// `[appearance]`: how the app looks (#129, ADR 0028).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct AppearanceConfig {
    /// The colours of the window, the save popup and the icon.
    pub color_scheme: ColorScheme,
    /// Whether the window shows the scheme's pattern (#157, ADR 0031).
    pub background_pattern: bool,
}

impl Default for AppearanceConfig {
    fn default() -> Self {
        Self {
            color_scheme: ColorScheme::default(),
            background_pattern: true,
        }
    }
}

impl Default for BufferConfig {
    fn default() -> Self {
        Self {
            seconds: 60,
            memory_cap_mb: None,
        }
    }
}

impl Default for VideoConfig {
    /// The spike's setup (HEVC, native size, 60 fps), but at 5 Mbit/s, not 40.
    fn default() -> Self {
        Self {
            encoder: EncoderKind::Gpu,
            codec: Codec::Hevc,
            resolution: Resolution::Native,
            framerate: 60,
            bitrate_kbps: 5000,
        }
    }
}

impl Default for AudioConfig {
    fn default() -> Self {
        Self {
            system: true,
            microphone: true,
            bluetooth_microphone: false,
            tracks: AudioTracks::Mixed,
        }
    }
}

impl Config {
    /// The buffer limits this configuration implies: the window, and either
    /// the explicit cap or (video + audio tracks) bit rate × window ×
    /// 1.25 (ADR 0002).
    #[must_use]
    pub fn replay_config(&self) -> ReplayConfig {
        let window = u64::from(self.buffer.seconds) * SECOND;
        if let Some(mb) = self.buffer.memory_cap_mb {
            return ReplayConfig {
                window,
                memory_cap: usize::try_from(u64::from(mb) * 1_000_000).unwrap_or(usize::MAX),
            };
        }
        let tracks = u64::from(self.audio.track_count());
        let bits = u64::from(self.video.bitrate_kbps) * 1000 + tracks * AUDIO_BITRATE;
        ReplayConfig::for_bitrate(window, bits)
    }
}

/// Why a configuration was rejected: which key, on which line, and why.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ConfigError {
    /// Dotted key, e.g. `video.framerate`; `None` for syntax errors.
    pub key: Option<String>,
    /// 1-based line in the file, when known.
    pub line: Option<usize>,
    /// What is wrong, e.g. `must be between 1 and 240, got 500`.
    pub reason: String,
}

impl fmt::Display for ConfigError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match (&self.key, self.line) {
            (Some(key), Some(line)) => write!(f, "{key} (line {line}): ")?,
            (Some(key), None) => write!(f, "{key}: ")?,
            (None, Some(line)) => write!(f, "line {line}: ")?,
            (None, None) => {}
        }
        f.write_str(&self.reason)
    }
}

impl std::error::Error for ConfigError {}

/// A TOML value as the validators see it, independent of the parser.
#[derive(Debug, Clone, Copy, PartialEq)]
pub(crate) enum Value<'a> {
    /// `None` if it does not fit an `i64`.
    Integer(Option<i64>),
    Float,
    String(&'a str),
    Boolean(bool),
    Datetime,
    Array,
    Table,
}

impl<'a> Value<'a> {
    /// With article, for "expected …, got {}".
    fn type_name(self) -> &'static str {
        match self {
            Value::Integer(_) => "an integer",
            Value::Float => "a float",
            Value::String(_) => "a string",
            Value::Boolean(_) => "a boolean",
            Value::Datetime => "a datetime",
            Value::Array => "an array",
            Value::Table => "a table",
        }
    }

    fn expected(self, what: &str) -> String {
        format!("expected {what}, got {}", self.type_name())
    }

    fn string(self) -> Result<&'a str, String> {
        match self {
            Value::String(s) => Ok(s),
            other => Err(other.expected("a string")),
        }
    }
}

/// An integer in `allowed`.
fn integer(v: Value<'_>, allowed: &RangeInclusive<u32>) -> Result<u32, String> {
    let Value::Integer(n) = v else {
        return Err(v.expected("an integer"));
    };
    let range = format!(
        "must be between {} and {}, got",
        allowed.start(),
        allowed.end()
    );
    let Some(n) = n else {
        return Err(format!("{range} a number outside 64 bits"));
    };
    u32::try_from(n)
        .ok()
        .filter(|n| allowed.contains(n))
        .ok_or_else(|| format!("{range} {n}"))
}

fn boolean(v: Value<'_>) -> Result<bool, String> {
    match v {
        Value::Boolean(b) => Ok(b),
        other => Err(other.expected("a boolean")),
    }
}

fn codec(v: Value<'_>) -> Result<Codec, String> {
    match v.string()? {
        "hevc" => Ok(Codec::Hevc),
        "h264" => Ok(Codec::H264),
        other => Err(format!(r#"must be "hevc" or "h264", got "{other}""#)),
    }
}

fn phrase(v: Value<'_>) -> Result<Phrase, String> {
    let id = v.string()?;
    Phrase::from_id(id).ok_or_else(|| {
        let known = Phrase::ALL.map(|phrase| format!(r#""{}""#, phrase.id()));
        format!(r#"must be one of {}, got "{id}""#, known.join(", "))
    })
}

fn color_scheme(v: Value<'_>) -> Result<ColorScheme, String> {
    let id = v.string()?;
    ColorScheme::from_id(id).ok_or_else(|| {
        let known = ColorScheme::ALL.map(|scheme| format!(r#""{scheme}""#));
        format!(r#"must be one of {}, got "{id}""#, known.join(", "))
    })
}

fn encoder(v: Value<'_>) -> Result<EncoderKind, String> {
    match v.string()? {
        "gpu" => Ok(EncoderKind::Gpu),
        "software" => Ok(EncoderKind::Software),
        other => Err(format!(r#"must be "gpu" or "software", got "{other}""#)),
    }
}

fn audio_tracks(v: Value<'_>) -> Result<AudioTracks, String> {
    match v.string()? {
        "mixed" => Ok(AudioTracks::Mixed),
        "separate" => Ok(AudioTracks::Separate),
        other => Err(format!(r#"must be "mixed" or "separate", got "{other}""#)),
    }
}

/// Smallest and largest side of a scaled resolution.
const SIDE: (u32, u32) = (64, 8192);

fn resolution(v: Value<'_>) -> Result<Resolution, String> {
    let text = v.string()?;
    if text == "native" {
        return Ok(Resolution::Native);
    }
    let side = |s: &str| {
        s.parse::<u32>()
            .ok()
            .filter(|n| n % 2 == 0 && (SIDE.0..=SIDE.1).contains(n))
    };
    text.split_once('x')
        .and_then(|(w, h)| Some((side(w)?, side(h)?)))
        .map(|(width, height)| Resolution::Scaled { width, height })
        .ok_or_else(|| {
            format!(
                r#"must be "native" or WIDTHxHEIGHT with even sides between {} and {}, got "{text}""#,
                SIDE.0, SIDE.1
            )
        })
}

fn directory(v: Value<'_>) -> Result<PathBuf, String> {
    let text = v.string()?;
    if Path::new(text).is_absolute() {
        Ok(PathBuf::from(text))
    } else {
        Err(format!(r#"must be an absolute path, got "{text}""#))
    }
}

/// The reason given for a key the format does not know.
const UNKNOWN: &str = "unknown key";

/// Top-level tables of the file.
const TABLES: [&str; 8] = [
    "buffer",
    "video",
    "audio",
    "clips",
    "notifications",
    "popup",
    "wake_phrase",
    "appearance",
];

/// Checks a top-level entry: it must be one of [`TABLES`] and a table.
fn table(name: &str, v: Value<'_>) -> Result<(), String> {
    if !TABLES.contains(&name) {
        return Err(UNKNOWN.into());
    }
    match v {
        Value::Table => Ok(()),
        other => Err(other.expected("a table")),
    }
}

impl Config {
    /// Parses and validates `config.toml` text. Missing keys keep their
    /// defaults; the first problem in file order is returned.
    ///
    /// # Errors
    /// A [`ConfigError`] naming the key, its line and the reason, or the line
    /// of a TOML syntax error.
    pub fn from_toml(text: &str) -> Result<Self, ConfigError> {
        let root = DeTable::parse(text).map_err(|e| ConfigError {
            key: None,
            line: e.span().map(|s| line_at(text, s.start)),
            reason: format!("invalid TOML: {}", e.message().trim_end()),
        })?;
        let fail = |key: String, at: &Spanned<DeString<'_>>| {
            let line = Some(line_at(text, at.span().start));
            move |reason| ConfigError {
                key: Some(key),
                line,
                reason,
            }
        };
        let mut config = Self::default();
        for (name, value) in in_file_order(root.get_ref()) {
            table(name.get_ref(), view(value.get_ref())).map_err(fail(name.to_string(), name))?;
            let DeValue::Table(entries) = value.get_ref() else {
                unreachable!("table() accepts only tables");
            };
            for (key, v) in in_file_order(entries) {
                config
                    .set(name.get_ref(), key.get_ref(), view(v.get_ref()))
                    .map_err(fail(format!("{}.{}", name.get_ref(), key.get_ref()), key))?;
            }
        }
        Ok(config)
    }

    /// Sets `table.key` from `v`, or says why not.
    fn set(&mut self, table: &str, key: &str, v: Value<'_>) -> Result<(), String> {
        let (b, video) = (&mut self.buffer, &mut self.video);
        match (table, key) {
            ("buffer", "seconds") => b.seconds = integer(v, &SECONDS)?,
            ("buffer", "memory_cap_mb") => b.memory_cap_mb = Some(integer(v, &MEMORY_CAP_MB)?),
            ("video", "encoder") => video.encoder = encoder(v)?,
            ("video", "codec") => video.codec = codec(v)?,
            ("video", "resolution") => video.resolution = resolution(v)?,
            ("video", "framerate") => video.framerate = integer(v, &FRAMERATE)?,
            ("video", "bitrate_kbps") => video.bitrate_kbps = integer(v, &BITRATE_KBPS)?,
            ("audio", "system") => self.audio.system = boolean(v)?,
            ("audio", "microphone") => self.audio.microphone = boolean(v)?,
            ("audio", "bluetooth_microphone") => self.audio.bluetooth_microphone = boolean(v)?,
            ("audio", "tracks") => self.audio.tracks = audio_tracks(v)?,
            ("clips", "directory") => self.clips.directory = Some(directory(v)?),
            ("notifications", "enabled") => self.notifications.enabled = boolean(v)?,
            ("popup", "enabled") => self.popup.enabled = boolean(v)?,
            ("wake_phrase", "enabled") => self.wake_phrase.enabled = boolean(v)?,
            ("wake_phrase", "model") => self.wake_phrase.model = phrase(v)?,
            ("appearance", "color_scheme") => self.appearance.color_scheme = color_scheme(v)?,
            ("appearance", "background_pattern") => {
                self.appearance.background_pattern = boolean(v)?;
            }
            _ => return Err(UNKNOWN.into()),
        }
        Ok(())
    }
}

/// 1-based line of byte `offset` in `text`.
fn line_at(text: &str, offset: usize) -> usize {
    text.get(..offset).unwrap_or(text).matches('\n').count() + 1
}

/// The entries of `table` in the order they appear in the file (the parser's
/// map is sorted by key).
fn in_file_order<'t, 'i>(
    table: &'t DeTable<'i>,
) -> Vec<(&'t Spanned<DeString<'i>>, &'t Spanned<DeValue<'i>>)> {
    let mut entries: Vec<_> = table.iter().collect();
    entries.sort_by_key(|(key, _)| key.span().start);
    entries
}

/// The validators' view of a parsed value.
fn view<'a>(v: &'a DeValue<'_>) -> Value<'a> {
    match v {
        DeValue::Integer(n) => Value::Integer(i64::from_str_radix(n.as_str(), n.radix()).ok()),
        DeValue::Float(_) => Value::Float,
        DeValue::String(s) => Value::String(s),
        DeValue::Boolean(b) => Value::Boolean(*b),
        DeValue::Datetime(_) => Value::Datetime,
        DeValue::Array(_) => Value::Array,
        DeValue::Table(_) => Value::Table,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Every key of the file with its value in `c`. A new field doesn't
    /// compile until it is listed, and a listed key must be in
    /// [`FULL_DEFAULTS`] and [`EVERY_KEY`].
    #[deny(unused_variables)]
    fn keys(c: &Config) -> Vec<(&'static str, String)> {
        let Config {
            buffer:
                BufferConfig {
                    seconds,
                    memory_cap_mb,
                },
            video:
                VideoConfig {
                    encoder,
                    codec,
                    resolution,
                    framerate,
                    bitrate_kbps,
                },
            audio:
                AudioConfig {
                    system,
                    microphone,
                    bluetooth_microphone,
                    tracks,
                },
            clips: ClipsConfig { directory },
            notifications:
                NotificationsConfig {
                    enabled: notifications,
                },
            popup: PopupConfig { enabled: popup },
            wake_phrase:
                WakePhraseConfig {
                    enabled: wake_phrase,
                    model,
                },
            appearance:
                AppearanceConfig {
                    color_scheme,
                    background_pattern,
                },
        } = c;
        let keys: &[(&'static str, &dyn fmt::Debug)] = &[
            ("buffer.seconds", seconds),
            ("buffer.memory_cap_mb", memory_cap_mb),
            ("video.encoder", encoder),
            ("video.codec", codec),
            ("video.resolution", resolution),
            ("video.framerate", framerate),
            ("video.bitrate_kbps", bitrate_kbps),
            ("audio.system", system),
            ("audio.microphone", microphone),
            ("audio.bluetooth_microphone", bluetooth_microphone),
            ("audio.tracks", tracks),
            ("clips.directory", directory),
            ("notifications.enabled", notifications),
            ("popup.enabled", popup),
            ("wake_phrase.enabled", wake_phrase),
            ("wake_phrase.model", model),
            ("appearance.color_scheme", color_scheme),
            ("appearance.background_pattern", background_pattern),
        ];
        keys.iter().map(|(k, v)| (*k, format!("{v:?}"))).collect()
    }

    #[test]
    fn defaults_are_the_documented_ones() {
        assert_eq!(
            Config::default(),
            Config {
                buffer: BufferConfig {
                    seconds: 60,
                    memory_cap_mb: None,
                },
                video: VideoConfig {
                    encoder: EncoderKind::Gpu,
                    codec: Codec::Hevc,
                    resolution: Resolution::Native,
                    framerate: 60,
                    bitrate_kbps: 5000,
                },
                audio: AudioConfig {
                    system: true,
                    microphone: true,
                    bluetooth_microphone: false,
                    tracks: AudioTracks::Mixed,
                },
                clips: ClipsConfig { directory: None },
                notifications: NotificationsConfig { enabled: true },
                popup: PopupConfig { enabled: true },
                wake_phrase: WakePhraseConfig {
                    enabled: false,
                    model: Phrase::HeyJarvis,
                },
                appearance: AppearanceConfig {
                    color_scheme: ColorScheme::Indigo,
                    background_pattern: true,
                },
            }
        );
    }

    #[test]
    fn default_cap_counts_video_and_the_mixed_audio_track() {
        let r = Config::default().replay_config();
        assert_eq!(r.window, 60 * SECOND);
        // (5 Mbit/s + 160 kbit/s) × 60 s / 8 × 1.25 = 48.4 MB.
        assert_eq!(r, ReplayConfig::for_bitrate(60 * SECOND, 5_160_000));
    }

    #[test]
    fn separate_audio_tracks_count_each() {
        let mut c = Config::default();
        c.audio.tracks = AudioTracks::Separate;
        let r = c.replay_config();
        assert_eq!(r, ReplayConfig::for_bitrate(60 * SECOND, 5_320_000));
        assert_eq!(r.memory_cap, 49_875_000);
    }

    #[test]
    fn disabled_audio_tracks_do_not_count() {
        let mut c = Config::default();
        c.audio.tracks = AudioTracks::Separate;
        c.audio.microphone = false;
        assert_eq!(
            c.replay_config(),
            ReplayConfig::for_bitrate(60 * SECOND, 5_160_000)
        );
    }

    #[test]
    fn explicit_cap_overrides_derived_one() {
        let mut c = Config::default();
        c.buffer.seconds = 30;
        c.buffer.memory_cap_mb = Some(500);
        let r = c.replay_config();
        assert_eq!(r.window, 30 * SECOND);
        assert_eq!(r.memory_cap, 500_000_000);
    }

    #[test]
    fn error_display_names_key_and_line() {
        let e = ConfigError {
            key: Some("video.framerate".into()),
            line: Some(7),
            reason: "must be between 1 and 240, got 500".into(),
        };
        assert_eq!(
            e.to_string(),
            "video.framerate (line 7): must be between 1 and 240, got 500"
        );
    }

    #[test]
    fn error_display_without_key_or_line() {
        let syntax = ConfigError {
            key: None,
            line: Some(3),
            reason: "invalid TOML: expected `=`".into(),
        };
        assert_eq!(syntax.to_string(), "line 3: invalid TOML: expected `=`");
        let keyonly = ConfigError {
            key: Some("buffer".into()),
            line: None,
            reason: "x".into(),
        };
        assert_eq!(keyonly.to_string(), "buffer: x");
    }

    #[test]
    fn integer_in_range() {
        assert_eq!(integer(Value::Integer(Some(1)), &FRAMERATE), Ok(1));
        assert_eq!(integer(Value::Integer(Some(240)), &FRAMERATE), Ok(240));
    }

    #[test]
    fn integer_out_of_range() {
        let want = Err("must be between 1 and 240, got 500".to_string());
        assert_eq!(integer(Value::Integer(Some(500)), &FRAMERATE), want);
        let want = Err("must be between 1 and 240, got -3".to_string());
        assert_eq!(integer(Value::Integer(Some(-3)), &FRAMERATE), want);
        let want = Err("must be between 1 and 240, got a number outside 64 bits".to_string());
        assert_eq!(integer(Value::Integer(None), &FRAMERATE), want);
    }

    #[test]
    fn integer_wrong_type() {
        let s = Value::String("60");
        assert_eq!(
            integer(s, &FRAMERATE),
            Err("expected an integer, got a string".into())
        );
        assert_eq!(
            integer(Value::Float, &FRAMERATE),
            Err("expected an integer, got a float".into())
        );
    }

    #[test]
    fn boolean_values() {
        assert_eq!(boolean(Value::Boolean(false)), Ok(false));
        assert_eq!(
            boolean(Value::Integer(Some(1))),
            Err("expected a boolean, got an integer".into())
        );
    }

    #[test]
    fn audio_tracks_values() {
        assert_eq!(audio_tracks(Value::String("mixed")), Ok(AudioTracks::Mixed));
        assert_eq!(
            audio_tracks(Value::String("separate")),
            Ok(AudioTracks::Separate)
        );
        assert_eq!(
            audio_tracks(Value::String("both")),
            Err(r#"must be "mixed" or "separate", got "both""#.into())
        );
        assert_eq!(
            audio_tracks(Value::Integer(Some(2))),
            Err("expected a string, got an integer".into())
        );
    }

    #[test]
    fn audio_tracks_is_read_from_the_file() {
        let c = Config::from_toml("[audio]\ntracks = \"separate\"\n").unwrap();
        assert_eq!(c.audio.tracks, AudioTracks::Separate);
        // Files from before ADR 0020 don't have the key.
        let c = Config::from_toml("[audio]\nmicrophone = true\n").unwrap();
        assert_eq!(c.audio.tracks, AudioTracks::Mixed);
        let e = Config::from_toml("[audio]\nsystem = true\ntracks = \"both\"\n").unwrap_err();
        assert_eq!(e.key.as_deref(), Some("audio.tracks"));
        assert_eq!(e.line, Some(3));
    }

    #[test]
    fn track_count_follows_sources_and_layout() {
        let count = |system, microphone, tracks| {
            AudioConfig {
                system,
                microphone,
                tracks,
                ..AudioConfig::default()
            }
            .track_count()
        };
        assert_eq!(count(true, true, AudioTracks::Mixed), 1);
        assert_eq!(count(true, false, AudioTracks::Mixed), 1);
        assert_eq!(count(false, false, AudioTracks::Mixed), 0);
        assert_eq!(count(true, true, AudioTracks::Separate), 2);
        assert_eq!(count(false, true, AudioTracks::Separate), 1);
        assert_eq!(count(false, false, AudioTracks::Separate), 0);
    }

    #[test]
    fn codec_values() {
        assert_eq!(codec(Value::String("hevc")), Ok(Codec::Hevc));
        assert_eq!(codec(Value::String("h264")), Ok(Codec::H264));
        assert_eq!(
            codec(Value::String("av1")),
            Err(r#"must be "hevc" or "h264", got "av1""#.into())
        );
        assert_eq!(
            codec(Value::String("HEVC")),
            Err(r#"must be "hevc" or "h264", got "HEVC""#.into())
        );
        assert_eq!(
            codec(Value::Boolean(true)),
            Err("expected a string, got a boolean".into())
        );
    }

    #[test]
    fn encoder_values() {
        assert_eq!(encoder(Value::String("gpu")), Ok(EncoderKind::Gpu));
        assert_eq!(
            encoder(Value::String("software")),
            Ok(EncoderKind::Software)
        );
        assert_eq!(
            encoder(Value::String("cpu")),
            Err(r#"must be "gpu" or "software", got "cpu""#.into())
        );
        assert_eq!(
            encoder(Value::Boolean(true)),
            Err("expected a string, got a boolean".into())
        );
    }

    #[test]
    fn the_gpu_encodes_unless_told_otherwise() {
        assert_eq!(Config::default().video.encoder, EncoderKind::Gpu);
        let c = Config::from_toml("[video]\ncodec = \"h264\"\n").unwrap();
        assert_eq!(c.video.encoder, EncoderKind::Gpu);
    }

    #[test]
    fn resolution_values() {
        assert_eq!(resolution(Value::String("native")), Ok(Resolution::Native));
        assert_eq!(
            resolution(Value::String("1920x1080")),
            Ok(Resolution::Scaled {
                width: 1920,
                height: 1080
            })
        );
        assert_eq!(
            resolution(Value::String("64x8192")),
            Ok(Resolution::Scaled {
                width: 64,
                height: 8192
            })
        );
    }

    #[test]
    fn names_are_the_ones_the_file_uses() {
        for name in ["hevc", "h264"] {
            assert_eq!(codec(Value::String(name)).unwrap().to_string(), name);
        }
        for name in ["gpu", "software"] {
            assert_eq!(encoder(Value::String(name)).unwrap().to_string(), name);
        }
        for name in ["native", "1920x1080"] {
            assert_eq!(resolution(Value::String(name)).unwrap().to_string(), name);
        }
    }

    #[test]
    fn resolution_rejects_bad_sizes() {
        for bad in [
            "1921x1080",
            "1920x1081",
            "62x100",
            "100x8194",
            "1920",
            "1920x",
            "x1080",
            "1920X1080",
            "0x0",
            "-2x2",
            "1920x1080x1",
            "auto",
            "",
        ] {
            assert_eq!(
                resolution(Value::String(bad)),
                Err(format!(
                    r#"must be "native" or WIDTHxHEIGHT with even sides between 64 and 8192, got "{bad}""#
                )),
                "{bad}"
            );
        }
        assert_eq!(
            resolution(Value::Integer(Some(1080))),
            Err("expected a string, got an integer".into())
        );
    }

    #[test]
    fn directory_values() {
        assert_eq!(
            directory(Value::String("/home/d/Videos/Clips")),
            Ok(PathBuf::from("/home/d/Videos/Clips"))
        );
        assert_eq!(
            directory(Value::String("~/Videos")),
            Err(r#"must be an absolute path, got "~/Videos""#.into())
        );
        assert_eq!(
            directory(Value::String("Videos")),
            Err(r#"must be an absolute path, got "Videos""#.into())
        );
        assert_eq!(
            directory(Value::String("")),
            Err(r#"must be an absolute path, got """#.into())
        );
        assert_eq!(
            directory(Value::Array),
            Err("expected a string, got an array".into())
        );
    }

    #[test]
    fn known_tables_only() {
        for t in TABLES {
            assert_eq!(table(t, Value::Table), Ok(()));
        }
        assert_eq!(table("vidoe", Value::Table), Err(UNKNOWN.into()));
        assert_eq!(
            table("seconds", Value::Integer(Some(60))),
            Err(UNKNOWN.into())
        );
        assert_eq!(
            table("video", Value::Integer(Some(60))),
            Err("expected a table, got an integer".into())
        );
    }

    #[test]
    fn set_applies_ranges() {
        let mut c = Config::default();
        let int = |n| Value::Integer(Some(n));
        for (t, k, lo, hi) in [
            ("buffer", "seconds", 5, 1800),
            ("buffer", "memory_cap_mb", 16, 65_536),
            ("video", "framerate", 1, 240),
            ("video", "bitrate_kbps", 1000, 200_000),
        ] {
            assert_eq!(c.set(t, k, int(lo)), Ok(()), "{t}.{k}");
            assert_eq!(c.set(t, k, int(hi)), Ok(()), "{t}.{k}");
            let want = Err(format!("must be between {lo} and {hi}, got {}", lo - 1));
            assert_eq!(c.set(t, k, int(lo - 1)), want, "{t}.{k}");
            let want = Err(format!("must be between {lo} and {hi}, got {}", hi + 1));
            assert_eq!(c.set(t, k, int(hi + 1)), want, "{t}.{k}");
        }
    }

    #[test]
    fn set_rejects_unknown_keys() {
        let mut c = Config::default();
        let v = Value::Integer(Some(30));
        assert_eq!(c.set("video", "framerte", v), Err(UNKNOWN.into()));
        assert_eq!(c.set("audio", "seconds", v), Err(UNKNOWN.into()));
        assert_eq!(c.set("vidoe", "framerate", v), Err(UNKNOWN.into()));
        assert_eq!(c, Config::default());
    }

    /// The full file from the spec on #16, every value at its default.
    const FULL_DEFAULTS: &str = r#"
[buffer]
seconds = 60
# memory_cap_mb = 49

[video]
encoder = "gpu"
codec = "hevc"
resolution = "native"
framerate = 60
bitrate_kbps = 5000

[audio]
system = true
microphone = true
bluetooth_microphone = false
tracks = "mixed"

[clips]
# directory = "/home/you/Videos/Clips"

[notifications]
enabled = true

[popup]
enabled = true

[wake_phrase]
enabled = false
model = "hey_jarvis"

[appearance]
color_scheme = "indigo"
background_pattern = true
"#;

    /// Every key at another value than its default.
    const EVERY_KEY: &str = r#"
[buffer]
seconds = 30
memory_cap_mb = 500
[video]
encoder = "software"
codec = "h264"
resolution = "1280x720"
framerate = 30
bitrate_kbps = 8_000
[audio]
system = false
microphone = false
bluetooth_microphone = true
tracks = "separate"
[clips]
directory = "/clips"
[notifications]
enabled = false
[popup]
enabled = false
[wake_phrase]
enabled = true
model = "hey_clip_that"
[appearance]
color_scheme = "mono"
background_pattern = false
"#;

    fn err(text: &str) -> ConfigError {
        Config::from_toml(text).unwrap_err()
    }

    #[test]
    fn empty_file_gives_defaults() {
        assert_eq!(Config::from_toml(""), Ok(Config::default()));
        assert_eq!(Config::from_toml("# nothing\n"), Ok(Config::default()));
    }

    #[test]
    fn full_file_with_defaults_parses_to_defaults() {
        assert_eq!(Config::from_toml(FULL_DEFAULTS), Ok(Config::default()));
    }

    #[test]
    fn full_file_has_every_key() {
        // Keys without a default are commented out.
        let text = FULL_DEFAULTS.replace("\n# ", "\n");
        let root = DeTable::parse(&text).unwrap();
        let mut in_file = Vec::new();
        for (table, entries) in in_file_order(root.get_ref()) {
            let DeValue::Table(entries) = entries.get_ref() else {
                panic!("{table:?} is not a table");
            };
            for (key, _) in in_file_order(entries) {
                in_file.push(format!("{}.{}", table.get_ref(), key.get_ref()));
            }
        }
        let known: Vec<_> = keys(&Config::default()).iter().map(|k| k.0).collect();
        assert_eq!(in_file, known);
    }

    #[test]
    fn partial_file_keeps_other_defaults() {
        let c = Config::from_toml("[video]\nframerate = 30\n").unwrap();
        let mut want = Config::default();
        want.video.framerate = 30;
        assert_eq!(c, want);
    }

    #[test]
    fn every_key_parses() {
        let c = Config::from_toml(EVERY_KEY).unwrap();
        assert_eq!(
            c,
            Config {
                buffer: BufferConfig {
                    seconds: 30,
                    memory_cap_mb: Some(500)
                },
                video: VideoConfig {
                    encoder: EncoderKind::Software,
                    codec: Codec::H264,
                    resolution: Resolution::Scaled {
                        width: 1280,
                        height: 720
                    },
                    framerate: 30,
                    bitrate_kbps: 8000
                },
                audio: AudioConfig {
                    system: false,
                    microphone: false,
                    bluetooth_microphone: true,
                    tracks: AudioTracks::Separate
                },
                clips: ClipsConfig {
                    directory: Some(PathBuf::from("/clips"))
                },
                notifications: NotificationsConfig { enabled: false },
                popup: PopupConfig { enabled: false },
                wake_phrase: WakePhraseConfig {
                    enabled: true,
                    model: Phrase::HeyClipThat
                },
                appearance: AppearanceConfig {
                    color_scheme: ColorScheme::Mono,
                    background_pattern: false,
                },
            }
        );
        for ((key, value), (_, default)) in keys(&c).iter().zip(keys(&Config::default())) {
            assert_ne!(*value, default, "{key} is not in EVERY_KEY");
        }
    }

    #[test]
    fn the_colour_scheme_is_indigo_unless_chosen() {
        assert_eq!(
            Config::default().appearance.color_scheme,
            ColorScheme::Indigo
        );
        for scheme in ColorScheme::ALL {
            let text = format!("[appearance]\ncolor_scheme = \"{scheme}\"\n");
            let config = Config::from_toml(&text).unwrap();
            assert_eq!(config.appearance.color_scheme, scheme);
        }
        assert_eq!(ColorScheme::Mono.to_string(), "mono");
        assert_eq!(
            ColorScheme::from_id("forest").map(ColorScheme::id),
            Some("forest")
        );
        let e = err("[appearance]\ncolor_scheme = \"pink\"\n");
        assert_eq!(e.key.as_deref(), Some("appearance.color_scheme"));
        assert_eq!(e.line, Some(2));
        assert_eq!(
            e.reason,
            r#"must be one of "indigo", "mono", "forest", got "pink""#
        );
    }

    #[test]
    fn the_name_mono_had_in_0_3_is_still_read() {
        let old = Config::from_toml("[appearance]\ncolor_scheme = \"monochrome\"\n").unwrap();
        assert_eq!(old.appearance.color_scheme.id(), "mono");
    }

    #[test]
    fn the_background_pattern_is_on_unless_turned_off() {
        assert!(Config::default().appearance.background_pattern);
        let config = |value: &str| {
            Config::from_toml(&format!("[appearance]\nbackground_pattern = {value}\n")).unwrap()
        };
        assert!(!config("false").appearance.background_pattern);
        assert!(config("true").appearance.background_pattern);
        let e = err("[appearance]\nbackground_pattern = \"stars\"\n");
        assert_eq!(e.key.as_deref(), Some("appearance.background_pattern"));
    }

    #[test]
    fn the_wake_phrase_is_opt_in() {
        assert!(!Config::default().wake_phrase.enabled);
        assert!(
            !Config::from_toml("[wake_phrase]\n")
                .unwrap()
                .wake_phrase
                .enabled
        );
        let on = Config::from_toml("[wake_phrase]\nenabled = true\n").unwrap();
        assert!(on.wake_phrase.enabled);
        let e = err("[wake_phrase]\nenabled = \"yes\"\n");
        assert_eq!(e.key.as_deref(), Some("wake_phrase.enabled"));
    }

    /// Setups from before there was a choice go on as they were (ADR 0025).
    #[test]
    fn the_wake_phrase_model_is_hey_jarvis_unless_chosen() {
        let old = Config::from_toml("[wake_phrase]\nenabled = true\n").unwrap();
        assert_eq!(old.wake_phrase.model, Phrase::HeyJarvis);
        let new = Config::from_toml("[wake_phrase]\nmodel = \"video_aufzeichnen\"\n").unwrap();
        assert_eq!(new.wake_phrase.model, Phrase::VideoAufzeichnen);
        let e = err("[wake_phrase]\nmodel = \"hey_siri\"\n");
        assert_eq!(e.key.as_deref(), Some("wake_phrase.model"));
        assert_eq!(e.line, Some(2));
        let e = e.to_string();
        assert!(e.contains("hey_clip_that") && e.contains("hey_siri"), "{e}");
    }

    #[test]
    fn popup_is_on_by_default() {
        assert!(Config::default().popup.enabled);
        assert!(Config::from_toml("").unwrap().popup.enabled);
    }

    #[test]
    fn popup_enabled_must_be_a_boolean() {
        let e = Config::from_toml("[popup]\nenabled = \"no\"\n").unwrap_err();
        assert_eq!(e.key.as_deref(), Some("popup.enabled"));
        assert_eq!(e.line, Some(2));
    }

    #[test]
    fn notifications_are_on_by_default() {
        assert!(Config::default().notifications.enabled);
        assert!(Config::from_toml("").unwrap().notifications.enabled);
    }

    #[test]
    fn notifications_enabled_must_be_a_boolean() {
        let e = Config::from_toml("[notifications]\nenabled = 1\n").unwrap_err();
        assert_eq!(e.key.as_deref(), Some("notifications.enabled"));
        assert_eq!(e.line, Some(2));
    }

    #[test]
    fn bluetooth_microphone_must_be_a_boolean() {
        let e = err("[audio]\nbluetooth_microphone = \"yes\"\n");
        assert_eq!(
            e.to_string(),
            "audio.bluetooth_microphone (line 2): expected a boolean, got a string"
        );
    }

    #[test]
    fn dotted_and_inline_forms_work() {
        let c = Config::from_toml("video.framerate = 30\naudio = { system = false }\n").unwrap();
        assert_eq!(c.video.framerate, 30);
        assert!(!c.audio.system);
    }

    #[test]
    fn invalid_value_names_key_and_line() {
        let e = err(
            "[buffer]\nseconds = 60\n\n[video]\ncodec = \"hevc\"\nresolution = \"native\"\nframerate = 500\n",
        );
        assert_eq!(e.key.as_deref(), Some("video.framerate"));
        assert_eq!(e.line, Some(7));
        assert_eq!(
            e.to_string(),
            "video.framerate (line 7): must be between 1 and 240, got 500"
        );
    }

    #[test]
    fn unknown_key_is_rejected() {
        let e = err("[video]\nframerte = 30\n");
        assert_eq!(e.to_string(), "video.framerte (line 2): unknown key");
    }

    #[test]
    fn unknown_table_is_rejected() {
        let e = err("[buffer]\nseconds = 60\n[vidoe]\nframerate = 30\n");
        assert_eq!(e.to_string(), "vidoe (line 3): unknown key");
        let e = err("seconds = 60\n");
        assert_eq!(e.to_string(), "seconds (line 1): unknown key");
        let e = err("[video.extra]\nx = 1\n");
        assert_eq!(e.to_string(), "video.extra (line 1): unknown key");
    }

    #[test]
    fn wrong_types_are_rejected() {
        let e = err("[buffer]\nseconds = \"60\"\n");
        assert_eq!(
            e.to_string(),
            "buffer.seconds (line 2): expected an integer, got a string"
        );
        let e = err("[buffer]\nseconds = 60.0\n");
        assert_eq!(
            e.to_string(),
            "buffer.seconds (line 2): expected an integer, got a float"
        );
        let e = err("video = 1\n");
        assert_eq!(
            e.to_string(),
            "video (line 1): expected a table, got an integer"
        );
        let e = err("[[video]]\nframerate = 30\n");
        assert_eq!(
            e.to_string(),
            "video (line 1): expected a table, got an array"
        );
    }

    #[test]
    fn first_error_in_file_order_wins() {
        // Alphabetically `bitrate_kbps` < `codec`, but `codec` comes first.
        let e = err("[video]\ncodec = \"av1\"\nbitrate_kbps = 1\n");
        assert_eq!(e.key.as_deref(), Some("video.codec"));
        let e = err("[video]\nframerate = 0\n[audio]\nsystem = 1\n");
        assert_eq!(e.key.as_deref(), Some("video.framerate"));
        let e = err("[video]\nframerate = 30\n[audio]\nsystem = 1\n[buffer]\nseconds = 1\n");
        assert_eq!(e.key.as_deref(), Some("audio.system"));
    }

    #[test]
    fn negative_and_hex_integers() {
        let e = err("[video]\nframerate = -1\n");
        assert_eq!(e.reason, "must be between 1 and 240, got -1");
        assert_eq!(
            Config::from_toml("[video]\nframerate = 0x1e\n")
                .unwrap()
                .video
                .framerate,
            30
        );
        let e = err("[video]\nframerate = 99999999999999999999\n");
        assert_eq!(
            e.to_string(),
            "video.framerate (line 2): must be between 1 and 240, got a number outside 64 bits"
        );
    }

    #[test]
    fn syntax_error_has_line_and_no_key() {
        let e = err("[video]\nframerate = \n");
        assert_eq!(e.key, None);
        assert_eq!(e.line, Some(2));
        assert!(e.to_string().starts_with("line 2: invalid TOML: "), "{e}");
        let e = err("[video]\nframerate = 30\nframerate = 60\n");
        assert_eq!(e.key, None);
        assert_eq!(e.line, Some(3));
    }
}
