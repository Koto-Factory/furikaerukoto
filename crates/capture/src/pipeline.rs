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
        /// End of stream after this many frames; `None` runs forever.
        /// Lets tests end a capture the way a closed screen cast does.
        frames: Option<u32>,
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

/// Video encoder. VA-API in production; software encoders for tests and CI
/// without a GPU. None emits B-frames (ADR 0004).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Encoder {
    /// VA-API HEVC (`vah265enc`), production default.
    VaH265,
    /// VA-API H.264 (`vah264enc`), production.
    VaH264,
    /// Software HEVC (`x265enc`), tests and CI.
    X265,
    /// Software H.264 (`openh264enc`), tests and CI.
    OpenH264,
}

impl Encoder {
    /// Whether the encoder produces H.264 (else HEVC).
    #[must_use]
    pub fn is_h264(self) -> bool {
        matches!(self, Self::VaH264 | Self::OpenH264)
    }
}

/// What an audio track holds; decides its place and title in the clip
/// (ADR 0003: track 2 "System", track 3 "Microphone").
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum AudioRole {
    /// What you hear.
    System,
    /// Your voice.
    Microphone,
}

/// Where an audio track comes from.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum AudioSource {
    /// `audiotestsrc` sine at the given frequency, standing in for `role`.
    Test {
        /// Frequency in Hz.
        freq: u32,
        /// The track it stands in for.
        role: AudioRole,
    },
    /// Monitor of the default output (what you hear).
    SystemMonitor,
    /// Default input (microphone).
    Microphone,
}

impl AudioSource {
    /// The track this source feeds.
    #[must_use]
    pub fn role(self) -> AudioRole {
        match self {
            Self::Test { role, .. } => role,
            Self::SystemMonitor => AudioRole::System,
            Self::Microphone => AudioRole::Microphone,
        }
    }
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
    /// Output size; `None` keeps the captured size. Scaling keeps the
    /// aspect ratio and adds black borders if needed.
    pub scale: Option<(u32, u32)>,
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
        VideoSource::Test {
            width,
            height,
            frames,
        } => format!(
            "videotestsrc name=vsrc {}is-live=true pattern=ball \
             ! video/x-raw,width={width},height={height} ! videoconvert ! video/x-raw,format=I420",
            frames.map_or(String::new(), |n| format!("num-buffers={n} "))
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
    let size = spec.scale.map_or(String::new(), |(w, h)| {
        format!(",width={w},height={h},pixel-aspect-ratio=1/1")
    });
    let borders = if spec.scale.is_some() {
        " add-borders=true"
    } else {
        ""
    };
    let (gop, kbps) = (spec.gop_frames, spec.bitrate_kbps);
    let encode = match spec.encoder {
        Encoder::VaH265 | Encoder::VaH264 => format!(
            "vapostproc{borders} ! video/x-raw(memory:VAMemory),format=NV12{size} \
             ! {} name=venc rate-control=cbr bitrate={kbps} b-frames=0 key-int-max={gop}",
            if spec.encoder == Encoder::VaH264 {
                "vah264enc"
            } else {
                "vah265enc"
            }
        ),
        Encoder::X265 | Encoder::OpenH264 => {
            let scale = if spec.scale.is_some() {
                format!("videoscale{borders} ! video/x-raw{size} ! ")
            } else {
                String::new()
            };
            if spec.encoder == Encoder::OpenH264 {
                format!(
                    "{scale}openh264enc name=venc rate-control=bitrate bitrate={} gop-size={gop}",
                    u64::from(kbps) * 1000
                )
            } else {
                format!(
                    "{scale}x265enc name=venc speed-preset=ultrafast tune=zerolatency \
                     bitrate={kbps} key-int-max={gop} option-string=bframes=0"
                )
            }
        }
    };
    let parse = if spec.encoder.is_h264() {
        "h264parse ! video/x-h264,stream-format=avc,alignment=au"
    } else {
        "h265parse ! video/x-h265,stream-format=hvc1,alignment=au"
    };
    let mut d = format!(
        "{source} ! videorate name=vrate skip-to-first=true ! {rate} ! {encode} \
         ! {parse} ! appsink name={VIDEO_SINK} sync=false"
    );
    for (i, audio) in spec.audio.iter().enumerate() {
        let source = match audio {
            AudioSource::Test { freq, .. } => {
                format!("audiotestsrc name=asrc{i} is-live=true wave=sine freq={freq}")
            }
            AudioSource::SystemMonitor => format!(
                "pipewiresrc name=asrc{i} do-timestamp=true stream-properties=\"props,\
                 stream.capture.sink=true,media.category=Capture,media.role=Music,\
                 node.dont-reconnect=false\""
            ),
            AudioSource::Microphone => format!(
                "pipewiresrc name=asrc{i} do-timestamp=true stream-properties=\"props,\
                 media.category=Capture,node.dont-reconnect=false\""
            ),
        };
        d += &format!(" {source} ! queue ! {}", audio_encode_chain(i));
    }
    d
}

/// Raw audio of track `i` to its `appsink`: 48 kHz stereo, gaps filled
/// with silence, AAC. A gap (default device switched, source stalled)
/// would otherwise become a hole in the AAC timestamps, and MP4 players
/// play AAC samples back to back, so everything after it would be out of
/// sync (#13). Drift between timestamps and sample count is corrected once
/// it reaches 10 ms, under one AAC frame (ADR 0002); `PipeWire`'s
/// timestamps stayed within 0.05 ms of the sample count over 20 s here, so
/// jitter doesn't trigger it; clock drift does, every few minutes at tens
/// of ppm, by 10 ms each time.
#[must_use]
pub fn audio_encode_chain(i: usize) -> String {
    format!(
        "audioconvert ! audioresample ! audio/x-raw,rate=48000,channels=2 \
         ! audiorate tolerance=10000000 skip-to-first=true ! avenc_aac name=aenc{i} bitrate={AAC_BITRATE} \
         ! aacparse ! appsink name={} sync=false",
        audio_sink(i)
    )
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
                frames: None,
            },
            encoder: Encoder::X265,
            fps: 60,
            gop_frames: 60,
            bitrate_kbps: 2000,
            scale: None,
            audio: vec![
                AudioSource::Test {
                    freq: 440,
                    role: AudioRole::System,
                },
                AudioSource::Test {
                    freq: 880,
                    role: AudioRole::Microphone,
                },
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
            scale: None,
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
        let mic = d.find("pipewiresrc name=asrc1").expect("mic source");
        assert!(
            !d.contains("media.role=Communication"),
            "may prefer a Bluetooth HFP node"
        );
        assert!(monitor < mic, "system audio must be track 0");
        assert!(d.contains("appsink name=audio1 sync=false"));
    }

    #[test]
    fn software_h264_test_encoder() {
        let spec = PipelineSpec {
            encoder: Encoder::OpenH264,
            ..test_spec()
        };
        let p = build(&spec);
        let enc = p.by_name("venc").unwrap();
        assert_eq!(enc.factory().unwrap().name(), "openh264enc");
        assert_eq!(enc.property::<u32>("bitrate"), 2_000_000);
        assert_eq!(enc.property::<u32>("gop-size"), 60);
        let d = describe(&spec);
        assert!(
            d.contains("h264parse ! video/x-h264,stream-format=avc,alignment=au"),
            "{d}"
        );
        assert!(!d.contains("h265"), "{d}");
    }

    #[test]
    fn production_h264_is_vaapi_without_b_frames() {
        let spec = PipelineSpec {
            encoder: Encoder::VaH264,
            ..production_spec()
        };
        let d = describe(&spec);
        assert!(
            d.contains(
                "vah264enc name=venc rate-control=cbr bitrate=40000 b-frames=0 key-int-max=60"
            ),
            "{d}"
        );
        assert!(d.contains("video/x-raw(memory:VAMemory),format=NV12"));
        assert!(d.contains("h264parse ! video/x-h264,stream-format=avc,alignment=au"));
    }

    #[test]
    fn encoder_codecs() {
        assert!(Encoder::VaH264.is_h264());
        assert!(Encoder::OpenH264.is_h264());
        assert!(!Encoder::VaH265.is_h264());
        assert!(!Encoder::X265.is_h264());
    }

    #[test]
    fn test_video_is_scaled_in_software() {
        let spec = PipelineSpec {
            scale: Some((160, 90)),
            ..test_spec()
        };
        build(&spec);
        let d = describe(&spec);
        assert!(
            d.contains("videoscale add-borders=true ! video/x-raw,width=160,height=90,pixel-aspect-ratio=1/1"),
            "{d}"
        );
    }

    #[test]
    fn production_video_is_scaled_on_the_gpu() {
        let spec = PipelineSpec {
            scale: Some((2560, 1440)),
            ..production_spec()
        };
        let d = describe(&spec);
        assert!(
            d.contains(
                "vapostproc add-borders=true ! video/x-raw(memory:VAMemory),format=NV12,\
                 width=2560,height=1440,pixel-aspect-ratio=1/1"
            ),
            "{d}"
        );
        assert!(!d.contains("videoscale"), "{d}");
    }

    #[test]
    fn native_size_is_not_scaled() {
        assert!(!describe(&test_spec()).contains("videoscale"));
        assert!(!describe(&production_spec()).contains("width="));
    }

    #[test]
    fn audio_roles() {
        assert_eq!(AudioSource::SystemMonitor.role(), AudioRole::System);
        assert_eq!(AudioSource::Microphone.role(), AudioRole::Microphone);
        assert_eq!(
            AudioSource::Test {
                freq: 1,
                role: AudioRole::Microphone
            }
            .role(),
            AudioRole::Microphone
        );
    }

    #[test]
    fn test_video_can_end_after_n_frames() {
        let spec = PipelineSpec {
            video: VideoSource::Test {
                width: 320,
                height: 180,
                frames: Some(30),
            },
            ..test_spec()
        };
        build(&spec);
        assert!(describe(&spec).contains("videotestsrc name=vsrc num-buffers=30 "));
        assert!(!describe(&test_spec()).contains("num-buffers"));
    }

    #[test]
    fn audio_gaps_are_filled_before_the_encoder() {
        let chain = audio_encode_chain(0);
        let rate = chain.find("audiorate ").expect("audiorate");
        assert!(rate < chain.find("avenc_aac").unwrap());
        assert!(describe(&test_spec()).contains(&audio_encode_chain(1)));
    }

    #[test]
    fn audio_sources_follow_the_default_device() {
        // pipewiresrc connects with DONT_RECONNECT, so WirePlumber would
        // leave the stream on the old device and destroy it when that
        // device goes away (#13). Both sources opt back in.
        let d = describe(&production_spec());
        assert!(!d.contains("target-object"), "{d}");
        assert_eq!(d.matches("node.dont-reconnect=false").count(), 2, "{d}");
    }

    #[test]
    fn audio_drift_is_corrected_below_one_aac_frame() {
        // ADR 0002: drift < 1 AAC frame (21.3 ms); audiorate's default
        // tolerance of 40 ms would let it reach 40 ms.
        assert!(audio_encode_chain(0).contains("audiorate tolerance=10000000 skip-to-first=true"));
    }
}
