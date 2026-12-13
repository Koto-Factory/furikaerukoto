//! The user's configuration model (`config.toml`, issue #16): defaults,
//! validation and the [`ReplayConfig`] it implies.
//!
//! This module never touches the file system; the daemon reads the file and
//! hands the text over.

use std::fmt;
use std::path::{Path, PathBuf};

use crate::packet::SECOND;
use crate::replay::ReplayConfig;

/// Bit rate of one AAC audio track in bit/s (ADR 0003). Not configurable.
pub const AUDIO_BITRATE: u64 = 160_000;

/// Video codec of the encoder and the clip.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Codec {
    /// H.265 / HEVC (default).
    Hevc,
    /// H.264 / AVC.
    H264,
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
    /// Encoder codec.
    pub codec: Codec,
    /// Output size.
    pub resolution: Resolution,
    /// Constant frame rate in fps (ADR 0004).
    pub framerate: u32,
    /// Target bit rate in kbit/s.
    pub bitrate_kbps: u32,
}

/// `[audio]`: which sources are recorded (acted on by #13).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct AudioConfig {
    /// System audio (track 2, ADR 0003).
    pub system: bool,
    /// Microphone (track 3, ADR 0003).
    pub microphone: bool,
}

/// `[clips]`: where clips go (acted on by #15).
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct ClipsConfig {
    /// Absolute clip directory; `None` means #15's default.
    pub directory: Option<PathBuf>,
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
    /// The spike's measured setup: HEVC, native size, 60 fps, 40 Mbit/s.
    fn default() -> Self {
        Self {
            codec: Codec::Hevc,
            resolution: Resolution::Native,
            framerate: 60,
            bitrate_kbps: 40_000,
        }
    }
}

impl Default for AudioConfig {
    fn default() -> Self {
        Self {
            system: true,
            microphone: true,
        }
    }
}

impl Config {
    /// The buffer limits this configuration implies: the window, and either
    /// the explicit cap or (video + enabled audio tracks) bit rate × window ×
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
        let tracks = u64::from(self.audio.system) + u64::from(self.audio.microphone);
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

/// An integer in `min..=max`.
fn integer(v: Value<'_>, min: u32, max: u32) -> Result<u32, String> {
    let Value::Integer(n) = v else {
        return Err(v.expected("an integer"));
    };
    let range = format!("must be between {min} and {max}, got");
    let Some(n) = n else {
        return Err(format!("{range} a number outside 64 bits"));
    };
    u32::try_from(n)
        .ok()
        .filter(|n| (min..=max).contains(n))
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
const TABLES: [&str; 4] = ["buffer", "video", "audio", "clips"];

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
    /// Sets `table.key` from `v`, or says why not.
    fn set(&mut self, table: &str, key: &str, v: Value<'_>) -> Result<(), String> {
        let (b, video) = (&mut self.buffer, &mut self.video);
        match (table, key) {
            ("buffer", "seconds") => b.seconds = integer(v, 5, 1800)?,
            ("buffer", "memory_cap_mb") => b.memory_cap_mb = Some(integer(v, 16, 65_536)?),
            ("video", "codec") => video.codec = codec(v)?,
            ("video", "resolution") => video.resolution = resolution(v)?,
            ("video", "framerate") => video.framerate = integer(v, 1, 240)?,
            ("video", "bitrate_kbps") => video.bitrate_kbps = integer(v, 1000, 200_000)?,
            ("audio", "system") => self.audio.system = boolean(v)?,
            ("audio", "microphone") => self.audio.microphone = boolean(v)?,
            ("clips", "directory") => self.clips.directory = Some(directory(v)?),
            _ => return Err(UNKNOWN.into()),
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn defaults_match_the_spike() {
        let c = Config::default();
        assert_eq!(c.buffer.seconds, 60);
        assert_eq!(c.buffer.memory_cap_mb, None);
        assert_eq!(c.video.codec, Codec::Hevc);
        assert_eq!(c.video.resolution, Resolution::Native);
        assert_eq!(c.video.framerate, 60);
        assert_eq!(c.video.bitrate_kbps, 40_000);
        assert!(c.audio.system);
        assert!(c.audio.microphone);
        assert_eq!(c.clips.directory, None);
    }

    #[test]
    fn default_cap_counts_video_and_both_audio_tracks() {
        let r = Config::default().replay_config();
        assert_eq!(r.window, 60 * SECOND);
        // (40 Mbit/s + 2 × 160 kbit/s) × 60 s / 8 × 1.25 = 377.4 MB.
        assert_eq!(r, ReplayConfig::for_bitrate(60 * SECOND, 40_320_000));
        assert_eq!(r.memory_cap, 378_000_000);
    }

    #[test]
    fn disabled_audio_tracks_do_not_count() {
        let mut c = Config::default();
        c.audio.microphone = false;
        assert_eq!(
            c.replay_config(),
            ReplayConfig::for_bitrate(60 * SECOND, 40_160_000)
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
        assert_eq!(integer(Value::Integer(Some(1)), 1, 240), Ok(1));
        assert_eq!(integer(Value::Integer(Some(240)), 1, 240), Ok(240));
    }

    #[test]
    fn integer_out_of_range() {
        let want = Err("must be between 1 and 240, got 500".to_string());
        assert_eq!(integer(Value::Integer(Some(500)), 1, 240), want);
        let want = Err("must be between 1 and 240, got -3".to_string());
        assert_eq!(integer(Value::Integer(Some(-3)), 1, 240), want);
        let want = Err("must be between 1 and 240, got a number outside 64 bits".to_string());
        assert_eq!(integer(Value::Integer(None), 1, 240), want);
    }

    #[test]
    fn integer_wrong_type() {
        let s = Value::String("60");
        assert_eq!(
            integer(s, 1, 240),
            Err("expected an integer, got a string".into())
        );
        assert_eq!(
            integer(Value::Float, 1, 240),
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
    fn set_every_key() {
        let mut c = Config::default();
        let set = |c: &mut Config, t, k, v| c.set(t, k, v).unwrap();
        set(&mut c, "buffer", "seconds", Value::Integer(Some(30)));
        set(&mut c, "buffer", "memory_cap_mb", Value::Integer(Some(500)));
        set(&mut c, "video", "codec", Value::String("h264"));
        set(&mut c, "video", "resolution", Value::String("1280x720"));
        set(&mut c, "video", "framerate", Value::Integer(Some(30)));
        set(&mut c, "video", "bitrate_kbps", Value::Integer(Some(8000)));
        set(&mut c, "audio", "system", Value::Boolean(false));
        set(&mut c, "audio", "microphone", Value::Boolean(false));
        set(&mut c, "clips", "directory", Value::String("/clips"));
        assert_eq!(
            c,
            Config {
                buffer: BufferConfig {
                    seconds: 30,
                    memory_cap_mb: Some(500)
                },
                video: VideoConfig {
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
                    microphone: false
                },
                clips: ClipsConfig {
                    directory: Some(PathBuf::from("/clips"))
                },
            }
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
}
