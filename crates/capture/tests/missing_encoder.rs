//! A start without a GPU encoder says so in plain words (ADR 0023). In its own
//! file, so its own process: it takes the encoders out of the registry.

use furikaerukoto_capture::gst;
use furikaerukoto_capture::pipeline::{Encoder, PipelineSpec, VideoSource};
use furikaerukoto_capture::session::Capture;
use furikaerukoto_core::replay::ReplayConfig;

#[test]
fn start_without_a_gpu_encoder_names_the_problem() {
    furikaerukoto_capture::init().unwrap();
    let registry = gst::Registry::get();
    for name in ["vah265enc", "vah264enc"] {
        if let Some(factory) = gst::ElementFactory::find(name) {
            registry.remove_feature(&factory);
        }
    }
    let spec = PipelineSpec {
        video: VideoSource::Test {
            width: 320,
            height: 180,
            frames: None,
        },
        encoder: Encoder::VaH265,
        fps: 60,
        gop_frames: 60,
        bitrate_kbps: 2000,
        scale: None,
        audio: vec![],
        mix: false,
    };
    let Err(error) = Capture::start(spec, ReplayConfig::for_bitrate(1_000_000_000, 2_000_000))
    else {
        panic!("started without an encoder");
    };
    let error = error.to_string();
    assert!(
        error.starts_with("this GPU or its driver offers neither HEVC nor H.264"),
        "{error}"
    );
}
