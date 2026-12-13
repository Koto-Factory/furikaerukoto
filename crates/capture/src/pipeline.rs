//! The capture pipeline description (ADR 0002, 0003, 0004).

use std::os::fd::RawFd;

/// Where video comes from.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum VideoSource {
    /// `videotestsrc` in system memory, for tests and CI.
    Test {
        /// Width in pixels.
        width: u32,
        /// Height in pixels.
        height: u32,
    },
    /// A portal ScreenCast stream: PipeWire remote fd and node id. Frames stay
    /// DMA-BUFs (zero-copy).
    PipeWire {
        /// Fd from `OpenPipeWireRemote`; must stay open while capturing.
        fd: RawFd,
        /// PipeWire node id of the stream.
        node: u32,
    },
}

/// HEVC encoder.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Encoder {
    /// VA-API (`vah265enc`), production.
    VaH265,
    /// Software (`x265enc`), tests and CI without a GPU.
    X265,
}

/// Where an audio track comes from.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum AudioSource {
    /// `audiotestsrc` sine at the given frequency.
    Test {
        /// Frequency in Hz.
        freq: u32,
    },
    /// Monitor of the default output (what you hear).
    SystemMonitor,
    /// Default input (microphone).
    Microphone,
}

/// Everything needed to build the pipeline.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PipelineSpec {
    /// Video input.
    pub video: VideoSource,
    /// Video encoder.
    pub encoder: Encoder,
    /// Constant output frame rate (ADR 0004).
    pub fps: u32,
    /// Keyframe interval in frames (`fps` × GOP seconds).
    pub gop_frames: u32,
    /// Video bitrate in kbit/s.
    pub bitrate_kbps: u32,
    /// Audio tracks in clip order (ADR 0003: system, microphone).
    pub audio: Vec<AudioSource>,
}

/// AAC bitrate per track (ADR 0003).
pub const AAC_BITRATE: u32 = 160_000;

/// Name of the video `appsink`.
pub const VIDEO_SINK: &str = "video";

/// Name of audio track `i`'s `appsink`.
#[must_use]
pub fn audio_sink(i: usize) -> String {
    format!("audio{i}")
}

/// `gst-launch` style description of the whole pipeline.
#[must_use]
pub fn describe(spec: &PipelineSpec) -> String {
    let fps = spec.fps;
    let source = match spec.video {
        VideoSource::Test { width, height } => format!(
            "videotestsrc name=vsrc is-live=true pattern=ball \
             ! video/x-raw,width={width},height={height} ! videoconvert ! video/x-raw,format=I420"
        ),
        VideoSource::PipeWire { fd, node } => format!(
            "pipewiresrc name=vsrc fd={fd} path={node} do-timestamp=true keepalive-time=1000 \
             ! video/x-raw(memory:DMABuf)"
        ),
    };
    let rate = match spec.video {
        VideoSource::Test { .. } => format!("video/x-raw,framerate={fps}/1"),
        VideoSource::PipeWire { .. } => format!("video/x-raw(memory:DMABuf),framerate={fps}/1"),
    };
    let encode = match spec.encoder {
        Encoder::VaH265 => format!(
            "vapostproc ! video/x-raw(memory:VAMemory),format=NV12 \
             ! vah265enc name=venc rate-control=cbr bitrate={} b-frames=0 key-int-max={}",
            spec.bitrate_kbps, spec.gop_frames
        ),
        Encoder::X265 => format!(
            "x265enc name=venc speed-preset=ultrafast tune=zerolatency bitrate={} key-int-max={} \
             option-string=bframes=0",
            spec.bitrate_kbps, spec.gop_frames
        ),
    };
    let mut d = format!(
        "{source} ! videorate name=vrate skip-to-first=true ! {rate} ! {encode} \
         ! h265parse ! video/x-h265,stream-format=hvc1,alignment=au \
         ! appsink name={VIDEO_SINK} sync=false"
    );
    for (i, audio) in spec.audio.iter().enumerate() {
        let source = match audio {
            AudioSource::Test { freq } => {
                format!("audiotestsrc name=asrc{i} is-live=true wave=sine freq={freq}")
            }
            AudioSource::SystemMonitor => format!(
                "pipewiresrc name=asrc{i} do-timestamp=true stream-properties=\"props,\
                 stream.capture.sink=true,media.category=Capture,media.role=Music\""
            ),
            AudioSource::Microphone => format!(
                "pipewiresrc name=asrc{i} do-timestamp=true stream-properties=\"props,\
                 media.category=Capture,media.role=Communication\""
            ),
        };
        d += &format!(
            " {source} ! queue ! audioconvert ! audioresample \
             ! audio/x-raw,rate=48000,channels=2 ! avenc_aac name=aenc{i} bitrate={AAC_BITRATE} \
             ! aacparse ! appsink name={} sync=false",
            audio_sink(i)
        );
    }
    d
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::gst;
    use crate::gst::prelude::*;

    fn test_spec() -> PipelineSpec {
        PipelineSpec {
            video: VideoSource::Test {
                width: 320,
                height: 180,
            },
            encoder: Encoder::X265,
            fps: 60,
            gop_frames: 60,
            bitrate_kbps: 2000,
            audio: vec![
                AudioSource::Test { freq: 440 },
                AudioSource::Test { freq: 880 },
            ],
        }
    }

    fn production_spec() -> PipelineSpec {
        PipelineSpec {
            video: VideoSource::PipeWire { fd: 42, node: 7 },
            encoder: Encoder::VaH265,
            fps: 60,
            gop_frames: 60,
            bitrate_kbps: 40_000,
            audio: vec![AudioSource::SystemMonitor, AudioSource::Microphone],
        }
    }

    fn build(spec: &PipelineSpec) -> gst::Pipeline {
        crate::init().unwrap();
        gst::parse::launch(&describe(spec))
            .unwrap()
            .downcast::<gst::Pipeline>()
            .unwrap()
    }

    #[test]
    fn test_pipeline_builds_with_named_sinks() {
        let p = build(&test_spec());
        for name in [VIDEO_SINK, "audio0", "audio1"] {
            let sink = p.by_name(name).unwrap_or_else(|| panic!("no {name}"));
            assert_eq!(sink.factory().unwrap().name(), "appsink");
            assert!(!sink.property::<bool>("sync"));
        }
    }

    #[test]
    fn test_encoder_has_gop_bitrate_and_no_b_frames() {
        let p = build(&test_spec());
        let enc = p.by_name("venc").unwrap();
        assert_eq!(enc.factory().unwrap().name(), "x265enc");
        assert_eq!(enc.property::<i32>("key-int-max"), 60);
        assert_eq!(enc.property::<u32>("bitrate"), 2000);
        assert!(
            enc.property::<String>("option-string")
                .contains("bframes=0")
        );
    }

    #[test]
    fn video_is_made_constant_frame_rate() {
        let p = build(&test_spec());
        let rate = p.by_name("vrate").unwrap();
        assert_eq!(rate.factory().unwrap().name(), "videorate");
        assert!(rate.property::<bool>("skip-to-first"));
        assert!(describe(&test_spec()).contains("framerate=60/1"));
    }

    #[test]
    fn audio_is_aac_at_48k_stereo() {
        let p = build(&test_spec());
        let enc = p.by_name("aenc0").unwrap();
        assert_eq!(enc.factory().unwrap().name(), "avenc_aac");
        assert_eq!(enc.property::<i32>("bitrate"), 160_000);
        assert!(describe(&test_spec()).contains("audio/x-raw,rate=48000,channels=2"));
    }

    #[test]
    fn no_audio_means_no_audio_sinks() {
        let spec = PipelineSpec {
            audio: vec![],
            ..test_spec()
        };
        let p = build(&spec);
        assert!(p.by_name("audio0").is_none());
    }

    #[test]
    fn production_video_chain_is_zero_copy_vaapi() {
        let d = describe(&production_spec());
        for part in [
            "pipewiresrc name=vsrc fd=42 path=7 do-timestamp=true keepalive-time=1000",
            "video/x-raw(memory:DMABuf)",
            "videorate name=vrate skip-to-first=true",
            "framerate=60/1",
            "vapostproc",
            "video/x-raw(memory:VAMemory),format=NV12",
            "vah265enc name=venc rate-control=cbr bitrate=40000 b-frames=0 key-int-max=60",
            "h265parse ! video/x-h265,stream-format=hvc1,alignment=au",
            "appsink name=video sync=false",
        ] {
            assert!(d.contains(part), "missing `{part}` in:\n{d}");
        }
        assert!(!d.contains("videotestsrc"));
    }

    #[test]
    fn production_audio_uses_monitor_then_mic() {
        let d = describe(&production_spec());
        let monitor = d.find("stream.capture.sink=true").expect("monitor source");
        let mic = d.find("media.role=Communication").expect("mic source");
        assert!(monitor < mic, "system audio must be track 0");
        assert!(d.contains("appsink name=audio1 sync=false"));
    }
}
