//! GStreamer pipelines: portal/PipeWire video and audio, VA-API encode, appsink
//! into the core ring buffer, and remux-to-file on save.

pub use gstreamer as gst;
pub use gstreamer_app as gst_app;

mod audio_branch;
pub mod audio_devices;
pub mod levels;
pub mod packet;
pub mod pipeline;
pub mod portal;
pub mod remux;
pub mod session;
pub mod wake_phrase;

/// Elements the CI test pipelines rely on (no GPU, no portal).
pub const TEST_ELEMENTS: &[&str] = &[
    "videotestsrc",
    "audiotestsrc",
    "videorate",
    "videoconvert",
    "audioconvert",
    "audioresample",
    "audiorate",
    "audiomixer",
    "x264enc",
    "x265enc",
    "h265parse",
    "avenc_aac",
    "aacparse",
    "appsink",
    "appsrc",
    "mp4mux",
];

/// Elements the production pipeline needs on top (ADR 0004 video chain).
pub const RUNTIME_ELEMENTS: &[&str] = &["pipewiresrc", "vapostproc", "vah265enc"];

/// Initialises GStreamer once per process.
///
/// # Errors
/// If GStreamer cannot be initialised.
pub fn init() -> Result<(), gst::glib::Error> {
    gst::init()
}

/// Names from `elements` that are not installed.
#[must_use]
pub fn missing_elements<'a>(elements: &[&'a str]) -> Vec<&'a str> {
    elements
        .iter()
        .copied()
        .filter(|name| gst::ElementFactory::find(name).is_none())
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_elements_are_installed() {
        init().unwrap();
        assert_eq!(missing_elements(TEST_ELEMENTS), Vec::<&str>::new());
    }

    #[test]
    fn missing_elements_reports_unknown_names() {
        init().unwrap();
        assert_eq!(
            missing_elements(&["appsink", "no-such-element"]),
            vec!["no-such-element"]
        );
    }
}
