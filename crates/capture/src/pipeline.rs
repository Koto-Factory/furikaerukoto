//! The capture pipeline description (ADR 0002, 0003, 0004, 0017).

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
    /// A portal `ScreenCast` stream: `PipeWire` remote fd and node id. Frames stay
    /// DMA-BUFs (zero-copy) when the stream offers ones the GPU imports, and
    /// are copied from shared memory otherwise (ADR 0017).
    PipeWire {
        /// Fd from `OpenPipeWireRemote`; must stay open while capturing.
        fd: RawFd,
        /// `PipeWire` node id of the stream.
        node: u32,
    },
}

/// Video encoder: VA-API, or `x264enc` if the user chose software (ADR 0023);
/// the others are for tests and CI without a GPU. None emits B-frames
/// (ADR 0004).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Encoder {
    /// VA-API HEVC (`vah265enc`), production default.
    VaH265,
    /// VA-API H.264 (`vah264enc`), production.
    VaH264,
    /// Software H.264 (`x264enc`), production without a GPU encoder.
    X264,
    /// Software HEVC (`x265enc`), tests and CI.
    X265,
    /// Software H.264 (`openh264enc`), tests and CI.
    OpenH264,
}

impl Encoder {
    /// Whether the encoder produces H.264 (else HEVC).
    #[must_use]
    pub fn is_h264(self) -> bool {
        matches!(self, Self::VaH264 | Self::X264 | Self::OpenH264)
    }

    /// The `GStreamer` element.
    #[must_use]
    pub fn element(self) -> &'static str {
        match self {
            Self::VaH265 => "vah265enc",
            Self::VaH264 => "vah264enc",
            Self::X264 => "x264enc",
            Self::X265 => "x265enc",
            Self::OpenH264 => "openh264enc",
        }
    }
}

/// Why `encoder` cannot be used, in words the tray can show, if it is one the
/// user can choose and `available` doesn't know its element (ADR 0023).
/// `VA-API` elements only exist when the GPU and its driver offer them.
#[must_use]
pub fn missing_encoder(encoder: Encoder, available: impl Fn(&str) -> bool) -> Option<String> {
    let (name, other, other_codec) = match encoder {
        Encoder::VaH265 => ("HEVC", Encoder::VaH264, "h264"),
        Encoder::VaH264 => ("H.264", Encoder::VaH265, "hevc"),
        Encoder::X264 => {
            return (!available(encoder.element())).then(|| {
                "encoding on the CPU needs GStreamer's x264enc; install \
                 gst-plugins-ugly (Arch) or gstreamer1.0-plugins-ugly (Debian)"
                    .to_owned()
            });
        }
        Encoder::X265 | Encoder::OpenH264 => return None,
    };
    if available(encoder.element()) {
        None
    } else if available(other.element()) {
        Some(format!(
            "this GPU or its driver offers no {name} encoder; \
             try codec = \"{other_codec}\" or encoder = \"software\" \
             under [video] in config.toml"
        ))
    } else {
        Some(
            "this GPU or its driver offers neither HEVC nor H.264 encoding, \
             or GStreamer's VA-API plugin is not installed; \
             encoder = \"software\" under [video] in config.toml uses the CPU"
                .to_owned(),
        )
    }
}

/// What an audio track holds; decides its place and title in the clip
/// (ADR 0007, ADR 0020).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum AudioRole {
    /// What you hear.
    System,
    /// Your voice.
    Microphone,
    /// Every source in one track. No [`AudioSource`] has this role.
    Mixed,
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
    /// Any `gst-launch` source, for tests of ones that fail.
    #[cfg(test)]
    Custom(&'static str, AudioRole),
}

impl AudioSource {
    /// The track this source feeds.
    #[must_use]
    pub fn role(self) -> AudioRole {
        match self {
            Self::Test { role, .. } => role,
            Self::SystemMonitor => AudioRole::System,
            Self::Microphone => AudioRole::Microphone,
            #[cfg(test)]
            Self::Custom(_, role) => role,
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
    /// Audio sources in clip order (system, microphone).
    pub audio: Vec<AudioSource>,
    /// Mix the sources into one track (ADR 0020). A single source is never
    /// mixed: it keeps its own track and title.
    pub mix: bool,
}

impl PipelineSpec {
    /// Whether the pipeline has a mixer.
    #[must_use]
    pub fn mixes(&self) -> bool {
        self.mix && self.audio.len() > 1
    }

    /// What each audio track of the capture holds, in clip order.
    #[must_use]
    pub fn audio_tracks(&self) -> Vec<AudioRole> {
        if self.mixes() {
            vec![AudioRole::Mixed]
        } else {
            self.audio.iter().map(|a| a.role()).collect()
        }
    }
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

/// Name of audio track `i`'s encoder.
#[must_use]
pub fn audio_encoder(i: usize) -> String {
    format!("aenc{i}")
}

/// Name of the bin of audio source `i` (ADR 0021): source to `appsink`, or
/// up to the mixer (ADR 0020).
#[must_use]
pub fn audio_bin(i: usize) -> String {
    format!("abin{i}")
}

/// Name of the last element of source `i` before the mixer (ADR 0020).
#[must_use]
pub fn audio_out(i: usize) -> String {
    format!("aout{i}")
}

/// Name of the bin with the mixer, its encoder and `appsink` (ADR 0020).
pub const MIX_BIN: &str = "abinmix";

/// How long the mixer waits for a source that is late before it goes on
/// without it. Must exceed the longest `PipeWire` period (8192 samples,
/// 171 ms), or a slow but healthy source would lose samples. Costs nothing
/// while every source delivers.
const MIX_LATENCY_NS: u64 = 200_000_000;

/// Caps a `PipeWire` video stream may have: DMA-BUF first (zero-copy into
/// VA-API), system memory second, for streams whose DMA-BUFs the GPU can't
/// import (ADR 0017). With `fps`, both alternatives are fixed to that rate.
#[must_use]
pub fn pipewire_caps(fps: Option<u32>) -> String {
    let rate = fps.map_or(String::new(), |f| format!(",framerate={f}/1"));
    format!("video/x-raw(memory:DMABuf){rate};video/x-raw{rate}")
}

/// The same for software mode: system memory only, as the CPU reads the
/// frames (ADR 0023).
#[must_use]
pub fn pipewire_system_caps(fps: Option<u32>) -> String {
    let rate = fps.map_or(String::new(), |f| format!(",framerate={f}/1"));
    format!("video/x-raw{rate}")
}

/// `caps` as a `gst-launch` element: a caps list with alternatives can't
/// stand bare between two `!`.
fn capsfilter(caps: &str) -> String {
    format!("capsfilter caps=\"{caps}\"")
}

/// [`pipewire_caps`] as a `gst-launch` element.
#[must_use]
pub fn pipewire_capsfilter(fps: Option<u32>) -> String {
    capsfilter(&pipewire_caps(fps))
}

/// Between `videorate` and a software encoder: drops the oldest frame when
/// the encoder falls behind (ADR 0023). Without it the encoder blocks the
/// source, and `videorate` fills the gap with duplicates that have to be
/// encoded too, so it falls behind for good.
const DROP_OLD_FRAMES: &str = "queue name=vqueue leaky=downstream max-size-buffers=2 \
     max-size-bytes=0 max-size-time=0";

/// `gst-launch` style description of the whole pipeline.
#[must_use]
#[allow(clippy::too_many_lines)] // one description, in the order of the pipeline
#[allow(clippy::format_push_string)] // `write!` returns a `Result` that cannot fail here
pub fn describe(spec: &PipelineSpec) -> String {
    let fps = spec.fps;
    let pipewire = |fps| {
        capsfilter(&if spec.encoder == Encoder::X264 {
            pipewire_system_caps(fps)
        } else {
            pipewire_caps(fps)
        })
    };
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
             ! {}",
            pipewire(None)
        ),
    };
    let rate = match spec.video {
        VideoSource::Test { .. } => format!("video/x-raw,framerate={fps}/1"),
        VideoSource::PipeWire { .. } => pipewire(Some(fps)),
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
    let cpu_scale = if spec.scale.is_some() {
        format!("videoscale{borders} ! video/x-raw{size} ! ")
    } else {
        String::new()
    };
    let encode = match spec.encoder {
        Encoder::VaH265 | Encoder::VaH264 => format!(
            "vapostproc{borders} ! video/x-raw(memory:VAMemory),format=NV12{size} \
             ! {} name=venc rate-control=cbr bitrate={kbps} b-frames=0 key-int-max={gop}",
            spec.encoder.element()
        ),
        // Converted first: I420 is less than half of BGRx to scale.
        Encoder::X264 => format!(
            "{DROP_OLD_FRAMES} ! videoconvert ! video/x-raw,format=I420 ! {cpu_scale}x264enc \
             name=venc speed-preset=ultrafast tune=zerolatency bframes=0 bitrate={kbps} \
             key-int-max={gop}"
        ),
        Encoder::X265 | Encoder::OpenH264 => {
            if spec.encoder == Encoder::OpenH264 {
                format!(
                    "{cpu_scale}openh264enc name=venc rate-control=bitrate bitrate={} gop-size={gop}",
                    u64::from(kbps) * 1000
                )
            } else {
                format!(
                    "{cpu_scale}x265enc name=venc speed-preset=ultrafast tune=zerolatency \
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
            #[cfg(test)]
            AudioSource::Custom(source, _) => (*source).to_owned(),
        };
        d += &if spec.mixes() {
            format!(
                " ( name={} {source} ! queue ! {AUDIO_NORMALISE} \
                 ! capsfilter name={} caps=audio/x-raw,format=F32LE )",
                audio_bin(i),
                audio_out(i)
            )
        } else {
            format!(
                " ( name={} {source} ! queue ! {} )",
                audio_bin(i),
                audio_encode_chain(i)
            )
        };
    }
    if spec.mixes() {
        // force-live and the latency keep a source that delivers nothing
        // from holding up the others. The output starts with the first
        // sample of any source, not at running time zero.
        d += &format!(
            " ( name={MIX_BIN} audiomixer name=amix force-live=true latency={MIX_LATENCY_NS} \
             start-time-selection=first ! audio/x-raw,format=F32LE,rate=48000,channels=2 \
             ! audioconvert ! {} )",
            audio_encode(0)
        );
        for i in 0..spec.audio.len() {
            d += &format!(" {}. ! amix.", audio_out(i));
        }
    }
    d
}

/// Raw audio as every source is brought to: 48 kHz stereo, gaps filled with
/// silence. A gap (default device switched, source stalled) would otherwise
/// become a hole in the AAC timestamps, and MP4 players play AAC samples
/// back to back, so everything after it would be out of sync (#13). Drift
/// between timestamps and sample count is corrected once it reaches 10 ms,
/// under one AAC frame (ADR 0002); `PipeWire`'s timestamps stayed within
/// 0.05 ms of the sample count over 20 s here, so jitter doesn't trigger it;
/// clock drift does, every few minutes at tens of ppm, by 10 ms each time.
const AUDIO_NORMALISE: &str = "audioconvert ! audioresample ! audio/x-raw,rate=48000,channels=2 \
     ! audiorate tolerance=10000000 skip-to-first=true";

/// AAC encoder of track `i` to its `appsink`.
fn audio_encode(i: usize) -> String {
    format!(
        "avenc_aac name={} bitrate={AAC_BITRATE} ! aacparse ! appsink name={} sync=false",
        audio_encoder(i),
        audio_sink(i)
    )
}

/// Raw audio of track `i` to its `appsink`, without a mixer.
#[must_use]
pub fn audio_encode_chain(i: usize) -> String {
    format!("{AUDIO_NORMALISE} ! {}", audio_encode(i))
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
            mix: false,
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
            mix: false,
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
    fn production_video_chain_is_vaapi() {
        let d = describe(&production_spec());
        for part in [
            "pipewiresrc name=vsrc fd=42 path=7 do-timestamp=true keepalive-time=1000",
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

    fn software_spec() -> PipelineSpec {
        PipelineSpec {
            encoder: Encoder::X264,
            ..production_spec()
        }
    }

    #[test]
    fn software_mode_encodes_h264_on_the_cpu() {
        let d = describe(&software_spec());
        assert!(
            d.contains(
                "videoconvert ! video/x-raw,format=I420 \
                 ! x264enc name=venc speed-preset=ultrafast tune=zerolatency bframes=0 \
                 bitrate=40000 key-int-max=60 \
                 ! h264parse ! video/x-h264,stream-format=avc,alignment=au"
            ),
            "{d}"
        );
        for gpu in ["vapostproc", "VAMemory", "vah26"] {
            assert!(!d.contains(gpu), "{gpu} in {d}");
        }
        build(&PipelineSpec {
            encoder: Encoder::X264,
            ..test_spec()
        });
    }

    #[test]
    fn software_mode_asks_for_system_memory_only() {
        let d = describe(&software_spec());
        assert!(!d.contains("DMABuf"), "{d}");
        assert!(
            d.contains(
                "keepalive-time=1000 ! capsfilter caps=\"video/x-raw\" \
                 ! videorate name=vrate skip-to-first=true \
                 ! capsfilter caps=\"video/x-raw,framerate=60/1\""
            ),
            "{d}"
        );
    }

    #[test]
    fn software_mode_drops_old_frames_after_videorate() {
        // ADR 0023: before videorate, it would fill the gaps again.
        let d = describe(&software_spec());
        let queue = d
            .find(
                "queue name=vqueue leaky=downstream max-size-buffers=2 \
                 max-size-bytes=0 max-size-time=0",
            )
            .expect("queue");
        assert!(d.find("videorate").unwrap() < queue, "{d}");
        assert!(queue < d.find("videoconvert").unwrap(), "{d}");
    }

    #[test]
    fn the_gpu_chain_never_drops_frames() {
        for encoder in [Encoder::VaH265, Encoder::VaH264] {
            let d = describe(&PipelineSpec {
                encoder,
                ..production_spec()
            });
            assert!(!d.contains("vqueue"), "{d}");
            assert!(!d.contains("leaky"), "{d}");
        }
    }

    #[test]
    fn software_mode_scales_on_the_cpu() {
        let scaled = |spec| PipelineSpec {
            scale: Some((160, 90)),
            ..spec
        };
        let d = describe(&scaled(software_spec()));
        assert!(
            d.contains(
                "videoscale add-borders=true \
                 ! video/x-raw,width=160,height=90,pixel-aspect-ratio=1/1 ! x264enc"
            ),
            "{d}"
        );
        build(&PipelineSpec {
            encoder: Encoder::X264,
            ..scaled(test_spec())
        });
    }

    #[test]
    fn missing_software_encoder_names_the_package() {
        let reason = missing_encoder(Encoder::X264, |_| false).expect("missing");
        for part in ["x264enc", "gst-plugins-ugly", "gstreamer1.0-plugins-ugly"] {
            assert!(reason.contains(part), "{reason}");
        }
        assert_eq!(missing_encoder(Encoder::X264, |e| e == "x264enc"), None);
    }

    #[test]
    fn missing_gpu_encoder_suggests_the_other_codec() {
        assert_eq!(
            missing_encoder(Encoder::VaH265, |e| e == "vah264enc").as_deref(),
            Some(
                "this GPU or its driver offers no HEVC encoder; \
                 try codec = \"h264\" or encoder = \"software\" under [video] in config.toml"
            )
        );
        assert_eq!(
            missing_encoder(Encoder::VaH264, |e| e == "vah265enc").as_deref(),
            Some(
                "this GPU or its driver offers no H.264 encoder; \
                 try codec = \"hevc\" or encoder = \"software\" under [video] in config.toml"
            )
        );
    }

    #[test]
    fn no_gpu_encoder_at_all_suggests_no_codec() {
        for encoder in [Encoder::VaH265, Encoder::VaH264] {
            let reason = missing_encoder(encoder, |_| false).expect("missing");
            assert!(reason.contains("neither HEVC nor H.264"), "{reason}");
            assert!(!reason.contains("codec ="), "{reason}");
            assert!(reason.contains("encoder = \"software\""), "{reason}");
        }
    }

    #[test]
    fn an_encoder_that_is_there_is_not_missing() {
        assert_eq!(missing_encoder(Encoder::VaH265, |e| e == "vah265enc"), None);
        assert_eq!(missing_encoder(Encoder::VaH264, |e| e == "vah264enc"), None);
        // Not the GPU's fault: these keep GStreamer's own message.
        for encoder in [Encoder::X265, Encoder::OpenH264] {
            assert_eq!(missing_encoder(encoder, |_| false), None);
        }
    }

    #[test]
    fn encoder_codecs() {
        assert!(Encoder::VaH264.is_h264());
        assert!(Encoder::X264.is_h264());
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

    fn parse_caps(s: &str) -> gst::Caps {
        crate::init().unwrap();
        s.parse()
            .unwrap_or_else(|e| panic!("`{s}` is not caps: {e}"))
    }

    fn is_dmabuf(caps: &gst::Caps, i: usize) -> bool {
        caps.features(i)
            .is_some_and(|f| f.contains("memory:DMABuf"))
    }

    #[test]
    fn pipewire_video_prefers_dmabuf_then_system_memory() {
        // ADR 0017: zero-copy when the stream offers importable DMA-BUFs,
        // shared memory otherwise.
        for (s, rate) in [
            (pipewire_caps(None), None),
            (pipewire_caps(Some(60)), Some(60)),
        ] {
            let caps = parse_caps(&s);
            assert_eq!(caps.size(), 2, "{s}");
            assert!(is_dmabuf(&caps, 0), "DMA-BUF must come first: {s}");
            assert!(!is_dmabuf(&caps, 1), "second must be system memory: {s}");
            for st in caps.iter() {
                assert_eq!(st.name(), "video/x-raw");
                assert_eq!(
                    st.get::<gst::Fraction>("framerate").ok(),
                    rate.map(|r| gst::Fraction::new(r, 1)),
                    "{s}"
                );
            }
        }
    }

    #[test]
    fn production_video_accepts_both_memory_paths() {
        let d = describe(&production_spec());
        assert!(
            d.contains(&format!(
                "pipewiresrc name=vsrc fd=42 path=7 do-timestamp=true keepalive-time=1000 ! {}",
                pipewire_capsfilter(None)
            )),
            "{d}"
        );
        assert!(
            d.contains(&format!(
                "videorate name=vrate skip-to-first=true ! {}",
                pipewire_capsfilter(Some(60))
            )),
            "{d}"
        );
    }

    #[test]
    fn system_memory_frames_pass_the_pipewire_caps() {
        // videotestsrc only produces system memory: it stands in for a
        // stream without importable DMA-BUFs (#93).
        crate::init().unwrap();
        let p = gst::parse::launch(&format!(
            "videotestsrc num-buffers=3 ! video/x-raw,format=BGRx,width=64,height=36 \
             ! {} ! videorate ! {} ! fakesink name=sink",
            pipewire_capsfilter(None),
            pipewire_capsfilter(Some(60))
        ))
        .unwrap()
        .downcast::<gst::Pipeline>()
        .unwrap();
        p.set_state(gst::State::Playing).unwrap();
        let msg = p
            .bus()
            .unwrap()
            .timed_pop_filtered(
                gst::ClockTime::from_seconds(10),
                &[gst::MessageType::Eos, gst::MessageType::Error],
            )
            .expect("pipeline finished");
        let sink_caps = p
            .by_name("sink")
            .unwrap()
            .static_pad("sink")
            .unwrap()
            .current_caps();
        p.set_state(gst::State::Null).unwrap();
        assert!(matches!(msg.view(), gst::MessageView::Eos(_)), "{msg:?}");
        let caps = sink_caps.expect("negotiated");
        assert!(!is_dmabuf(&caps, 0), "{caps}");
    }

    #[test]
    fn audio_drift_is_corrected_below_one_aac_frame() {
        // ADR 0002: drift < 1 AAC frame (21.3 ms); audiorate's default
        // tolerance of 40 ms would let it reach 40 ms.
        assert!(audio_encode_chain(0).contains("audiorate tolerance=10000000 skip-to-first=true"));
    }

    fn mixed(spec: PipelineSpec) -> PipelineSpec {
        PipelineSpec { mix: true, ..spec }
    }

    #[test]
    fn two_sources_mix_into_one_track() {
        let spec = mixed(test_spec());
        assert_eq!(spec.audio_tracks(), [AudioRole::Mixed]);
        let p = build(&spec);
        assert!(p.by_name("audio0").is_some());
        assert!(p.by_name("audio1").is_none(), "one encoder, one sink");
        assert!(p.by_name("aenc1").is_none());
        let mixer = p.by_name("amix").unwrap();
        assert_eq!(mixer.sink_pads().len(), 2);
        assert!(mixer.sink_pads().iter().all(gst::Pad::is_linked));
        assert!(mixer.property::<bool>("force-live"));
        // While a source stalls the mix is this late, and a clip saved then
        // has its sound end this early.
        assert!(mixer.property::<u64>("latency") < 500_000_000);
    }

    #[test]
    fn sources_are_not_mixed_when_separate_or_alone() {
        assert_eq!(
            test_spec().audio_tracks(),
            [AudioRole::System, AudioRole::Microphone]
        );
        let mut alone = mixed(test_spec());
        alone.audio.remove(0);
        assert_eq!(alone.audio_tracks(), [AudioRole::Microphone]);
        // Exactly the pipeline of a separate track.
        let separate = PipelineSpec {
            mix: false,
            ..alone.clone()
        };
        assert_eq!(describe(&alone), describe(&separate));
        assert!(build(&alone).by_name("amix").is_none());
        let none = PipelineSpec {
            audio: vec![],
            ..mixed(test_spec())
        };
        assert_eq!(none.audio_tracks(), []);
    }

    #[test]
    fn mixed_gaps_are_filled_per_source() {
        let d = describe(&mixed(production_spec()));
        let mixer = d.find("audiomixer").unwrap();
        let rates: Vec<_> = d.match_indices("audiorate").map(|(i, _)| i).collect();
        assert_eq!(rates.len(), 2);
        assert!(rates.iter().all(|&i| i < mixer), "{d}");
    }
}
