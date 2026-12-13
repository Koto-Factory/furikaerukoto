//! The user's configuration model (`config.toml`, issue #16): defaults,
//! validation and the [`ReplayConfig`] it implies.
//!
//! This module never touches the file system; the daemon reads the file and
//! hands the text over.

use std::path::PathBuf;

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
}
