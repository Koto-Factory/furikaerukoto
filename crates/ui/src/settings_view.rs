//! What the settings page says and offers where that depends on the config
//! or on what the daemon does. No Qt here: [`crate::config_bridge`] copies
//! it out. The wake phrase is in [`crate::wake_view`].

use furikaerukoto_core::config::{Codec, EncoderKind, Resolution, VideoConfig};

use crate::restart::Offer;

/// One pill of a `ChoicePills`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Choice {
    /// What it says.
    pub text: String,
    /// What a click on it reports.
    pub value: String,
}

impl Choice {
    /// A pill saying `text` that stands for `value`.
    #[must_use]
    pub fn new(text: &str, value: &str) -> Self {
        Self {
            text: text.to_owned(),
            value: value.to_owned(),
        }
    }
}

/// The note on the memory limit: `cap` is the limit in MB, `None` for
/// automatic, which comes to `automatic`.
#[must_use]
pub fn memory_note(cap: Option<u32>, automatic: u32) -> String {
    match cap {
        None => format!("Up to {automatic} MB, from length and bitrate."),
        Some(_) => format!(
            "The replay gets shorter if it does not fit. Automatic would be {automatic} MB."
        ),
    }
}

/// What the video settings offer.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct VideoView {
    /// Below "Codec".
    pub codec_note: &'static str,
    /// The codecs to choose from.
    pub codecs: Vec<Choice>,
    /// The one in use, whatever the file says (ADR 0023).
    pub codec: Codec,
    /// Below "Resolution"; may be empty.
    pub resolution_note: &'static str,
    /// The sizes to choose from.
    pub resolutions: Vec<Choice>,
}

/// The video settings for `video`.
#[must_use]
pub fn video_view(video: &VideoConfig) -> VideoView {
    let choices = |codecs: &[Codec]| {
        let choice = |codec: &Codec| Choice::new(codec_label(*codec), &codec.to_string());
        codecs.iter().map(choice).collect()
    };
    let resolutions = resolutions(video.resolution);
    match video.encoder {
        EncoderKind::Gpu => VideoView {
            codec_note: "HEVC looks better at the same size; H.264 plays everywhere.",
            codecs: choices(&[Codec::Hevc, Codec::H264]),
            codec: video.codec,
            resolution_note: "",
            resolutions,
        },
        EncoderKind::Software => VideoView {
            codec_note: "The CPU always encodes H.264.",
            codecs: choices(&[Codec::H264]),
            codec: Codec::H264,
            resolution_note: "With the CPU, 1080p at most is recommended.",
            resolutions,
        },
    }
}

fn codec_label(codec: Codec) -> &'static str {
    match codec {
        Codec::Hevc => "HEVC",
        Codec::H264 => "H.264",
    }
}

/// The usual sizes; another one from the file gets a pill of its own.
fn resolutions(current: Resolution) -> Vec<Choice> {
    let mut all = vec![
        Choice::new("screen", "native"),
        Choice::new("1440p", "2560x1440"),
        Choice::new("1080p", "1920x1080"),
        Choice::new("720p", "1280x720"),
    ];
    let current = current.to_string();
    if all.iter().all(|choice| choice.value != current) {
        all.push(Choice::new(&current, &current));
    }
    all
}

/// The banner that offers to apply the changes.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct OfferView {
    /// What is the matter.
    pub text: String,
    /// What the button does.
    pub note: &'static str,
    /// Label of the button.
    pub action: &'static str,
}

/// The banner for `offer`; `error` says why the last try failed and is empty
/// if it did not.
#[must_use]
pub fn offer_view(offer: Offer, error: &str) -> OfferView {
    let (text, note, action) = match offer {
        Offer::Start => (
            "Recording has stopped",
            "Start it again with the new settings.",
            "start recording",
        ),
        Offer::None if !error.is_empty() => (
            error,
            "Check recording on the “now” page and resume there.",
            "",
        ),
        // The offer may go away while recording restarts.
        Offer::Restart | Offer::None => (
            "Recording still uses the old settings",
            "Restarting clears the replay buffer. Save a clip first if you need it.",
            "restart recording",
        ),
    };
    OfferView {
        text: if error.is_empty() { text } else { error }.to_owned(),
        note,
        action,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use furikaerukoto_core::config::Config;

    fn video(encoder: EncoderKind, codec: Codec) -> VideoView {
        video_view(&VideoConfig {
            encoder,
            codec,
            ..Config::default().video
        })
    }

    fn pills(choices: &[Choice]) -> Vec<(&str, &str)> {
        choices
            .iter()
            .map(|c| (c.text.as_str(), c.value.as_str()))
            .collect()
    }

    #[test]
    fn the_memory_note_names_the_automatic_limit() {
        assert_eq!(
            memory_note(None, 380),
            "Up to 380 MB, from length and bitrate."
        );
        assert_eq!(
            memory_note(Some(200), 380),
            "The replay gets shorter if it does not fit. Automatic would be 380 MB."
        );
    }

    #[test]
    fn the_gpu_offers_both_codecs() {
        for codec in [Codec::Hevc, Codec::H264] {
            let v = video(EncoderKind::Gpu, codec);
            assert_eq!(v.codec, codec);
            assert_eq!(pills(&v.codecs), [("HEVC", "hevc"), ("H.264", "h264")]);
            assert_eq!(
                v.codec_note,
                "HEVC looks better at the same size; H.264 plays everywhere."
            );
            assert_eq!(v.resolution_note, "");
        }
    }

    #[test]
    fn the_cpu_always_encodes_h264() {
        for codec in [Codec::Hevc, Codec::H264] {
            let v = video(EncoderKind::Software, codec);
            assert_eq!(v.codec, Codec::H264, "the file says {codec}");
            assert_eq!(pills(&v.codecs), [("H.264", "h264")]);
            assert_eq!(v.codec_note, "The CPU always encodes H.264.");
            assert_eq!(
                v.resolution_note,
                "With the CPU, 1080p at most is recommended."
            );
        }
    }

    #[test]
    fn an_unusual_size_gets_a_pill_of_its_own() {
        const USUAL: [(&str, &str); 4] = [
            ("screen", "native"),
            ("1440p", "2560x1440"),
            ("1080p", "1920x1080"),
            ("720p", "1280x720"),
        ];
        let scaled = |width, height| Resolution::Scaled { width, height };
        for usual in [
            Resolution::Native,
            scaled(2560, 1440),
            scaled(1920, 1080),
            scaled(1280, 720),
        ] {
            assert_eq!(pills(&resolutions(usual)), USUAL, "{usual}");
        }
        let all = resolutions(scaled(1600, 900));
        assert_eq!(pills(&all[..4]), USUAL);
        assert_eq!(pills(&all[4..]), [("1600x900", "1600x900")]);
    }

    #[test]
    fn the_banner_offers_what_applies_the_change() {
        let restart = offer_view(Offer::Restart, "");
        assert_eq!(restart.text, "Recording still uses the old settings");
        assert_eq!(
            restart.note,
            "Restarting clears the replay buffer. Save a clip first if you need it."
        );
        assert_eq!(restart.action, "restart recording");
        assert_eq!(offer_view(Offer::None, ""), restart, "while it restarts");

        let start = offer_view(Offer::Start, "");
        assert_eq!(start.text, "Recording has stopped");
        assert_eq!(start.note, "Start it again with the new settings.");
        assert_eq!(start.action, "start recording");
    }

    #[test]
    fn a_restart_failure_after_stop_points_to_now() {
        let v = offer_view(Offer::None, "Start failed");
        assert_eq!(v.text, "Start failed");
        assert!(v.note.contains("now"));
        assert_eq!(v.action, "");
    }

    #[test]
    fn a_failed_restart_says_why_and_keeps_the_button() {
        for offer in [Offer::Restart, Offer::Start] {
            let failed = offer_view(offer, "Cannot restart recording: no");
            assert_eq!(failed.text, "Cannot restart recording: no");
            let plain = offer_view(offer, "");
            assert_eq!((failed.note, failed.action), (plain.note, plain.action));
        }
    }
}
