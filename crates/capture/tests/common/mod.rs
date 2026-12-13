//! Test fixtures: real encoded packets from test sources (no GPU, no portal)
//! and an MP4 reader built on `qtdemux`.
//!
//! Shared by the integration tests and the remux benchmark.

#![allow(dead_code)]

use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};

use furikaerukoto_capture::gst;
use furikaerukoto_capture::gst::prelude::*;
use furikaerukoto_capture::gst_app;
use furikaerukoto_capture::remux::{GstPacket, GstPayload, Track};
use furikaerukoto_core::packet::Nanos;

/// Frames per second of the test video.
pub const FPS: u64 = 60;

/// Runs `launch` (ending in `appsink name=sink`) to EOS and returns the caps
/// and packets, with PTS converted to running time as the capture pipeline
/// does (ADR 0004) and shifted by `offset`.
fn pull(launch: &str, offset: Nanos) -> Track {
    furikaerukoto_capture::init().unwrap();
    let pipeline = gst::parse::launch(launch)
        .unwrap()
        .downcast::<gst::Pipeline>()
        .unwrap();
    let sink = pipeline
        .by_name("sink")
        .unwrap()
        .downcast::<gst_app::AppSink>()
        .unwrap();
    pipeline.set_state(gst::State::Playing).unwrap();
    let mut caps = None;
    let mut packets = Vec::new();
    while let Ok(sample) = sink.pull_sample() {
        if caps.is_none() {
            caps = sample.caps_owned();
        }
        let segment = sample
            .segment()
            .unwrap()
            .downcast_ref::<gst::ClockTime>()
            .unwrap();
        let buffer = sample.buffer_owned().unwrap();
        let pts = segment.to_running_time(buffer.pts()).unwrap().nseconds();
        packets.push(GstPacket {
            pts: pts + offset,
            duration: buffer.duration().unwrap().nseconds(),
            keyframe: !buffer.flags().contains(gst::BufferFlags::DELTA_UNIT),
            payload: GstPayload(buffer),
        });
    }
    pipeline.set_state(gst::State::Null).unwrap();
    Track {
        caps: caps.unwrap(),
        packets,
    }
}

/// `frames` of HEVC (`hvc1`, access units) at 60 fps with a 1 s GOP, as
/// `vah265enc` delivers them, encoded by `x265enc`.
pub fn video(frames: u64) -> Track {
    pull(
        &format!(
            "videotestsrc num-buffers={frames} pattern=ball \
             ! video/x-raw,width=320,height=180,framerate={FPS}/1 \
             ! x265enc speed-preset=ultrafast tune=zerolatency key-int-max={FPS} \
             ! h265parse ! video/x-h265,stream-format=hvc1,alignment=au \
             ! appsink name=sink sync=false"
        ),
        0,
    )
}

/// `frames` AAC-LC frames (1024 samples, 48 kHz stereo), PTS shifted by
/// `offset`.
pub fn audio(frames: u64, offset: Nanos) -> Track {
    pull(
        &format!(
            "audiotestsrc num-buffers={frames} samplesperbuffer=1024 \
             ! audio/x-raw,rate=48000,channels=2 \
             ! avenc_aac bitrate=160000 ! aacparse \
             ! appsink name=sink sync=false"
        ),
        offset,
    )
}

/// A track as read back from an MP4 by `qtdemux`.
#[derive(Debug, Default)]
pub struct Demuxed {
    pub caps: Option<gst::Caps>,
    pub title: Option<String>,
    /// (running time, keyframe, bytes) per buffer.
    pub buffers: Vec<(Nanos, bool, Vec<u8>)>,
}

impl Demuxed {
    pub fn codec(&self) -> String {
        self.caps
            .as_ref()
            .unwrap()
            .structure(0)
            .unwrap()
            .name()
            .to_string()
    }
}

/// What `qtdemux` finds in a file.
#[derive(Debug)]
pub struct Probe {
    pub tracks: Vec<Demuxed>,
    pub duration: Nanos,
}

/// Demuxes `path` completely.
pub fn probe(path: &Path) -> Probe {
    furikaerukoto_capture::init().unwrap();
    let pipeline = gst::Pipeline::new();
    let src = gst::ElementFactory::make("filesrc")
        .property("location", path.to_str().unwrap())
        .build()
        .unwrap();
    let demux = gst::ElementFactory::make("qtdemux").build().unwrap();
    pipeline.add_many([&src, &demux]).unwrap();
    src.link(&demux).unwrap();

    let tracks: Arc<Mutex<Vec<Arc<Mutex<Demuxed>>>>> = Arc::default();
    let pipeline_weak = pipeline.downgrade();
    let tracks_pads = Arc::clone(&tracks);
    demux.connect_pad_added(move |_, pad| {
        let track = Arc::new(Mutex::new(Demuxed::default()));
        tracks_pads.lock().unwrap().push(Arc::clone(&track));
        let events = Arc::clone(&track);
        pad.add_probe(gst::PadProbeType::EVENT_DOWNSTREAM, move |_, info| {
            if let Some(gst::PadProbeData::Event(event)) = &info.data
                && let gst::EventView::Tag(tag) = event.view()
                && let Some(title) = tag.tag().get::<gst::tags::Title>()
            {
                events.lock().unwrap().title = Some(title.get().to_string());
            }
            gst::PadProbeReturn::Ok
        });
        let sink = gst_app::AppSink::builder().sync(false).build();
        // Added while the pipeline is already starting: no preroll wait.
        sink.set_property("async", false);
        let samples = Arc::clone(&track);
        sink.set_callbacks(
            gst_app::AppSinkCallbacks::builder()
                .new_sample(move |sink| {
                    let sample = sink.pull_sample().map_err(|_| gst::FlowError::Eos)?;
                    let mut t = samples.lock().unwrap();
                    if t.caps.is_none() {
                        t.caps = sample.caps_owned();
                    }
                    let b = sample.buffer().unwrap();
                    // qtdemux maps edit lists to the segment: running time
                    // is what players show.
                    let segment = sample.segment().unwrap();
                    let segment = segment.downcast_ref::<gst::ClockTime>().unwrap();
                    t.buffers.push((
                        segment.to_running_time(b.pts()).unwrap().nseconds(),
                        !b.flags().contains(gst::BufferFlags::DELTA_UNIT),
                        b.map_readable().unwrap().to_vec(),
                    ));
                    Ok(gst::FlowSuccess::Ok)
                })
                .build(),
        );
        let pipeline = pipeline_weak.upgrade().unwrap();
        pipeline.add(&sink).unwrap();
        sink.sync_state_with_parent().unwrap();
        pad.link(&sink.static_pad("sink").unwrap()).unwrap();
    });

    pipeline.set_state(gst::State::Playing).unwrap();
    let bus = pipeline.bus().unwrap();
    for msg in bus.iter_timed(gst::ClockTime::from_seconds(30)) {
        match msg.view() {
            gst::MessageView::Eos(..) => break,
            gst::MessageView::Error(e) => panic!("demux {}: {}", path.display(), e.error()),
            _ => {}
        }
    }
    let duration = pipeline
        .query_duration::<gst::ClockTime>()
        .unwrap()
        .nseconds();
    pipeline.set_state(gst::State::Null).unwrap();
    let tracks = std::mem::take(&mut *tracks.lock().unwrap())
        .into_iter()
        .map(|t| std::mem::take(&mut *t.lock().unwrap()))
        .collect();
    Probe { tracks, duration }
}

/// A fresh, empty directory under the cargo target dir, removed on drop.
pub struct TempDir(PathBuf);

impl TempDir {
    pub fn new(name: &str) -> Self {
        let dir = Path::new(env!("CARGO_TARGET_TMPDIR"))
            .join(format!("remux-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        Self(dir)
    }

    pub fn path(&self) -> &Path {
        &self.0
    }

    /// Names of all entries, sorted.
    pub fn entries(&self) -> Vec<String> {
        let mut names: Vec<String> = std::fs::read_dir(&self.0)
            .unwrap()
            .map(|e| e.unwrap().file_name().to_string_lossy().into_owned())
            .collect();
        names.sort();
        names
    }
}

impl Drop for TempDir {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}
