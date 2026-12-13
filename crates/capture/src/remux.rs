//! Save a snapshot of the replay buffer as an MP4 by remuxing (#10).
//!
//! `appsrc` per track → `mp4mux` → `filesink` into a temp file in the target
//! directory, then `rename` into place (ADR 0003). Payloads are passed through
//! untouched: no decoder, parser or encoder is involved.

use std::fmt;
use std::io;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};

use furikaerukoto_core::packet::{Nanos, Packet, Payload};

use crate::gst::prelude::*;
use crate::{gst, gst_app};

/// Payload stored in the ring buffer: a refcounted `GStreamer` buffer.
///
/// A newtype because both `core`'s [`Payload`] trait and [`gst::Buffer`] are
/// foreign to this crate. Cloning bumps a refcount; the bytes are shared.
#[derive(Clone, Debug)]
pub struct GstPayload(pub gst::Buffer);

impl Payload for GstPayload {
    fn size(&self) -> usize {
        self.0.size()
    }
}

/// A packet as `capture` stores it.
pub type GstPacket = Packet<GstPayload>;

/// One track to write: its caps (codec headers) and its packets in PTS order.
#[derive(Clone, Debug)]
pub struct Track {
    /// Caps as negotiated on the capture appsink, including `codec_data`.
    pub caps: gst::Caps,
    /// Packets with running-time PTS (ADR 0004), in PTS order.
    pub packets: Vec<GstPacket>,
}

/// What to save: up to three tracks and the time that becomes t = 0.
#[derive(Clone, Debug)]
pub struct Clip {
    /// Running time that becomes t = 0 in the file: the first video
    /// keyframe's PTS.
    pub start: Nanos,
    /// Track 1.
    pub video: Track,
    /// Track 2, titled "System".
    pub system: Option<Track>,
    /// Track 3, titled "Microphone".
    pub microphone: Option<Track>,
}

/// A clip that was written and renamed into place.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SavedClip {
    /// The final path.
    pub path: PathBuf,
    /// File size in bytes.
    pub bytes: u64,
}

/// Why a clip's input is invalid. Checked before any file is touched.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum InvalidClip {
    /// The video track has no packets.
    NoVideo,
    /// The first video packet is not a keyframe.
    FirstVideoNotKeyframe,
    /// A packet's PTS lies before the clip start.
    BeforeStart {
        /// Track name ("video", "system", "microphone").
        track: &'static str,
        /// Index of the packet within the track.
        index: usize,
    },
    /// A packet's PTS is smaller than its predecessor's.
    OutOfOrder {
        /// Track name ("video", "system", "microphone").
        track: &'static str,
        /// Index of the packet within the track.
        index: usize,
    },
}

/// Why a save failed. In every case neither the final file nor a temp file
/// is left behind.
#[derive(Debug)]
#[non_exhaustive]
pub enum SaveError {
    /// The input was rejected before any I/O.
    InvalidClip(InvalidClip),
    /// Creating, writing or renaming a file failed.
    Io {
        /// The path the operation was on.
        path: PathBuf,
        /// The underlying error.
        source: io::Error,
    },
    /// Building or running the pipeline failed.
    Pipeline(String),
    /// The muxer did not finish in time.
    Timeout,
}

impl fmt::Display for SaveError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::InvalidClip(e) => write!(f, "invalid clip: {e:?}"),
            Self::Io { path, source } => write!(f, "{}: {source}", path.display()),
            Self::Pipeline(msg) => write!(f, "remux pipeline: {msg}"),
            Self::Timeout => write!(f, "remux pipeline timed out"),
        }
    }
}

impl std::error::Error for SaveError {
    fn source(&self) -> Option<&(dyn std::error::Error + 'static)> {
        match self {
            Self::Io { source, .. } => Some(source),
            _ => None,
        }
    }
}

/// Writes `clip` to `path` (temp file, then rename). Blocks until the file is
/// in place.
///
/// # Errors
/// See [`SaveError`]. On error nothing is left at `path` or in its directory.
pub fn save_clip(clip: Clip, path: &Path) -> Result<SavedClip, SaveError> {
    let temp = TempFile::create(path)?;
    mux(clip, temp.path())?;
    let bytes = temp.persist(path)?;
    Ok(SavedClip {
        path: path.to_owned(),
        bytes,
    })
}

/// How long the muxer may take before the save is abandoned.
const TIMEOUT: gst::ClockTime = gst::ClockTime::from_seconds(30);

/// Runs `appsrc` ×N → `mp4mux` → `filesink` to EOS.
fn mux(clip: Clip, out: &Path) -> Result<(), SaveError> {
    let start = clip.start;
    let feeds = [
        ("video_%u", None, Some(clip.video)),
        ("audio_%u", Some("System"), clip.system),
        ("audio_%u", Some("Microphone"), clip.microphone),
    ];

    let pipeline = gst::Pipeline::new();
    let _null = NullOnDrop(pipeline.clone());
    let mux = make("mp4mux")?;
    let sink = gst::ElementFactory::make("filesink")
        .property("location", out.to_str().ok_or_else(|| non_utf8(out))?)
        .build()
        .map_err(|e| pipeline_error("filesink", e))?;
    pipeline
        .add_many([&mux, &sink])
        .and_then(|()| mux.link(&sink).map_err(Into::into))
        .map_err(|e| pipeline_error("mp4mux ! filesink", e))?;

    let mut sources = Vec::new();
    for (template, title, track) in feeds {
        let Some(track) = track.filter(|t| !t.packets.is_empty()) else {
            continue;
        };
        let src = gst_app::AppSrc::builder()
            .caps(&track.caps)
            .format(gst::Format::Time)
            .is_live(false)
            .max_bytes(0)
            .build();
        pipeline
            .add(&src)
            .map_err(|e| pipeline_error("appsrc", e))?;
        let pad = mux
            .request_pad_simple(template)
            .ok_or_else(|| SaveError::Pipeline(format!("mp4mux has no {template} pad")))?;
        src.static_pad("src")
            .expect("appsrc has a src pad")
            .link(&pad)
            .map_err(|e| pipeline_error("appsrc ! mp4mux", e))?;
        sources.push((src, title, track.packets));
    }

    pipeline
        .set_state(gst::State::Playing)
        .map_err(|e| pipeline_error("start", e))?;
    for (src, title, packets) in sources {
        if let Some(title) = title {
            let mut tags = gst::TagList::new();
            tags.get_mut()
                .expect("new tag list is writable")
                .add::<gst::tags::Title>(&title, gst::TagMergeMode::Replace);
            src.send_event(gst::event::Tag::new(tags));
        }
        for packet in packets {
            src.push_buffer(rebase(packet, start))
                .map_err(|e| pipeline_error("push", e))?;
        }
        src.end_of_stream()
            .map_err(|e| pipeline_error("end of stream", e))?;
    }

    let bus = pipeline.bus().expect("pipeline has a bus");
    let deadline = std::time::Instant::now() + std::time::Duration::from(TIMEOUT);
    loop {
        let left = deadline.saturating_duration_since(std::time::Instant::now());
        let Some(msg) = bus.timed_pop_filtered(
            gst::ClockTime::try_from(left).unwrap_or(gst::ClockTime::ZERO),
            &[gst::MessageType::Eos, gst::MessageType::Error],
        ) else {
            return Err(SaveError::Timeout);
        };
        match msg.view() {
            gst::MessageView::Eos(..) => break,
            gst::MessageView::Error(e) => {
                return Err(SaveError::Pipeline(format!(
                    "{}: {}",
                    e.src().map(|s| s.name().to_string()).unwrap_or_default(),
                    e.error()
                )));
            }
            _ => {}
        }
    }
    pipeline
        .set_state(gst::State::Null)
        .map_err(|e| pipeline_error("stop", e))?;
    Ok(())
}

/// The packet's buffer with PTS = DTS = `pts − start`, its duration and
/// keyframe flag. The buffer's own timestamps are raw (for example shifted
/// by 1000 h by the encoder) and are overwritten. Copies only buffer
/// metadata; the bytes stay shared.
fn rebase(packet: GstPacket, start: Nanos) -> gst::Buffer {
    let mut buffer = packet.payload.0;
    let b = buffer.make_mut();
    let pts = gst::ClockTime::from_nseconds(packet.pts - start);
    b.set_pts(pts);
    b.set_dts(pts);
    b.set_duration(gst::ClockTime::from_nseconds(packet.duration));
    if packet.keyframe {
        b.unset_flags(gst::BufferFlags::DELTA_UNIT);
    } else {
        b.set_flags(gst::BufferFlags::DELTA_UNIT);
    }
    buffer
}

fn make(factory: &str) -> Result<gst::Element, SaveError> {
    gst::ElementFactory::make(factory)
        .build()
        .map_err(|e| pipeline_error(factory, e))
}

fn pipeline_error(what: &str, e: impl fmt::Display) -> SaveError {
    SaveError::Pipeline(format!("{what}: {e}"))
}

fn non_utf8(path: &Path) -> SaveError {
    SaveError::Io {
        path: path.to_owned(),
        source: io::Error::new(io::ErrorKind::InvalidInput, "path is not UTF-8"),
    }
}

/// Sets the pipeline to `Null` when dropped, so `filesink` closes the file
/// on every exit path.
struct NullOnDrop(gst::Pipeline);

impl Drop for NullOnDrop {
    fn drop(&mut self) {
        let _ = self.0.set_state(gst::State::Null);
    }
}

/// A temp file next to the final path, removed on drop unless persisted.
struct TempFile {
    path: PathBuf,
    persisted: bool,
}

impl TempFile {
    /// Creates `.<name>.<pid>-<n>.part` in the final path's directory: same
    /// filesystem, so the rename is atomic; unique per save. Creating it here
    /// (not in `filesink`) turns a missing or unwritable directory into a
    /// plain I/O error before any pipeline exists.
    fn create(target: &Path) -> Result<Self, SaveError> {
        static COUNTER: AtomicU64 = AtomicU64::new(0);
        let n = COUNTER.fetch_add(1, Ordering::Relaxed);
        let name = target.file_name().unwrap_or_default().to_string_lossy();
        let path = target.with_file_name(format!(".{name}.{}-{n}.part", std::process::id()));
        std::fs::File::create_new(&path).map_err(|source| SaveError::Io {
            path: path.clone(),
            source,
        })?;
        Ok(Self {
            path,
            persisted: false,
        })
    }

    fn path(&self) -> &Path {
        &self.path
    }

    /// Renames into place and returns the file size.
    fn persist(mut self, target: &Path) -> Result<u64, SaveError> {
        let bytes = std::fs::metadata(&self.path)
            .map_err(|source| SaveError::Io {
                path: self.path.clone(),
                source,
            })?
            .len();
        std::fs::rename(&self.path, target).map_err(|source| SaveError::Io {
            path: target.to_owned(),
            source,
        })?;
        self.persisted = true;
        Ok(bytes)
    }
}

impl Drop for TempFile {
    fn drop(&mut self) {
        if !self.persisted {
            let _ = std::fs::remove_file(&self.path);
        }
    }
}
