//! Save a snapshot of the replay buffer as an MP4 by remuxing (#10).
//!
//! `appsrc` per track → `mp4mux` → `filesink` into a temp file in the target
//! directory, then `rename` into place (ADR 0003). Payloads are passed through
//! untouched: no decoder, parser or encoder is involved.

use std::fmt;
use std::io;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};

use furikaerukoto_core::naming::{TempId, part_file_name};
use furikaerukoto_core::packet::{Nanos, Packet};

pub use crate::packet::GstPayload;

use crate::gst::prelude::*;
use crate::{gst, gst_app};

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

/// What to save: video, its audio tracks and the time that becomes t = 0.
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
    /// All sources in one track, titled "Mixed" (ADR 0020); then the other
    /// two are `None`.
    pub mixed: Option<Track>,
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
        /// Track name ("video", "system", "microphone", "mixed").
        track: &'static str,
        /// Index of the packet within the track.
        index: usize,
    },
    /// A packet's PTS is smaller than its predecessor's.
    OutOfOrder {
        /// Track name ("video", "system", "microphone", "mixed").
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
    validate(&clip).map_err(SaveError::InvalidClip)?;
    let temp = TempFile::create(path)?;
    build(clip, temp.path())?.run()?;
    let bytes = temp.persist(path)?;
    Ok(SavedClip {
        path: path.to_owned(),
        bytes,
    })
}

/// How long the muxer may take before the save is abandoned.
const TIMEOUT: gst::ClockTime = gst::ClockTime::from_seconds(30);

/// Checks what `mp4mux` would choke on, or what would indicate a selection
/// bug, before any file is touched.
fn validate(clip: &Clip) -> Result<(), InvalidClip> {
    let first = clip.video.packets.first().ok_or(InvalidClip::NoVideo)?;
    if !first.keyframe {
        return Err(InvalidClip::FirstVideoNotKeyframe);
    }
    let tracks = [
        ("video", Some(&clip.video)),
        ("system", clip.system.as_ref()),
        ("microphone", clip.microphone.as_ref()),
        ("mixed", clip.mixed.as_ref()),
    ];
    for (track, packets) in tracks {
        let Some(packets) = packets.map(|t| &t.packets) else {
            continue;
        };
        let mut previous = clip.start;
        for (index, packet) in packets.iter().enumerate() {
            if packet.pts < clip.start {
                return Err(InvalidClip::BeforeStart { track, index });
            }
            if packet.pts < previous {
                return Err(InvalidClip::OutOfOrder { track, index });
            }
            previous = packet.pts;
        }
    }
    Ok(())
}

/// A built, not yet started remux pipeline. Set to `Null` on drop, so
/// `filesink` closes the file on every exit path.
struct Remux {
    pipeline: gst::Pipeline,
    start: Nanos,
    sources: Vec<(gst_app::AppSrc, Option<&'static str>, Vec<GstPacket>)>,
}

impl Drop for Remux {
    fn drop(&mut self) {
        let _ = self.pipeline.set_state(gst::State::Null);
    }
}

/// `appsrc` per non-empty track (video, then audio) → `mp4mux` →
/// `filesink location=out`.
fn build(clip: Clip, out: &Path) -> Result<Remux, SaveError> {
    let feeds = [
        ("video_%u", None, Some(clip.video)),
        ("audio_%u", Some("System"), clip.system),
        ("audio_%u", Some("Microphone"), clip.microphone),
        ("audio_%u", Some("Mixed"), clip.mixed),
    ];
    let mut remux = Remux {
        pipeline: gst::Pipeline::new(),
        start: clip.start,
        sources: Vec::new(),
    };
    let mux = make("mp4mux")?;
    let sink = gst::ElementFactory::make("filesink")
        .property("location", out.to_str().ok_or_else(|| non_utf8(out))?)
        .build()
        .map_err(|e| pipeline_error("filesink", e))?;
    remux
        .pipeline
        .add_many([&mux, &sink])
        .and_then(|()| mux.link(&sink))
        .map_err(|e| pipeline_error("mp4mux ! filesink", e))?;

    for (template, title, track) in feeds {
        let Some(track) = track.filter(|t| !t.packets.is_empty()) else {
            continue;
        };
        let src = make("appsrc")?
            .downcast::<gst_app::AppSrc>()
            .expect("appsrc is an AppSrc");
        src.set_caps(Some(&track.caps));
        src.set_format(gst::Format::Time);
        src.set_is_live(false);
        // Unbounded: the queued buffers are references to the snapshot.
        src.set_max_bytes(0);
        remux
            .pipeline
            .add(&src)
            .map_err(|e| pipeline_error("appsrc", e))?;
        let pad = mux
            .request_pad_simple(template)
            .ok_or_else(|| SaveError::Pipeline(format!("mp4mux has no {template} pad")))?;
        src.static_pad("src")
            .expect("appsrc has a src pad")
            .link(&pad)
            .map_err(|e| pipeline_error("appsrc ! mp4mux", e))?;
        remux.sources.push((src, title, track.packets));
    }
    Ok(remux)
}

impl Remux {
    /// Feeds every packet and waits for EOS (the index is written then).
    fn run(mut self) -> Result<(), SaveError> {
        if let Err(e) = self.pipeline.set_state(gst::State::Playing) {
            return Err(self
                .bus_error()
                .unwrap_or_else(|| pipeline_error("start", e)));
        }
        for (src, title, packets) in std::mem::take(&mut self.sources) {
            if let Some(title) = title {
                let mut tags = gst::TagList::new();
                tags.get_mut()
                    .expect("new tag list is writable")
                    .add::<gst::tags::Title>(&title, gst::TagMergeMode::Replace);
                src.send_event(gst::event::Tag::new(tags));
            }
            for packet in packets {
                if let Err(e) = src.push_buffer(rebase(packet, self.start)) {
                    return Err(self
                        .bus_error()
                        .unwrap_or_else(|| pipeline_error("push", e)));
                }
            }
            src.end_of_stream()
                .map_err(|e| pipeline_error("end of stream", e))?;
        }

        let bus = self.pipeline.bus().expect("pipeline has a bus");
        let msg = bus
            .timed_pop_filtered(TIMEOUT, &[gst::MessageType::Eos, gst::MessageType::Error])
            .ok_or(SaveError::Timeout)?;
        if let gst::MessageView::Error(e) = msg.view() {
            return Err(error_message(e));
        }
        self.pipeline
            .set_state(gst::State::Null)
            .map_err(|e| pipeline_error("stop", e))?;
        Ok(())
    }

    /// The first error already posted on the bus, if any.
    fn bus_error(&self) -> Option<SaveError> {
        let msg = self
            .pipeline
            .bus()?
            .pop_filtered(&[gst::MessageType::Error])?;
        match msg.view() {
            gst::MessageView::Error(e) => Some(error_message(e)),
            _ => None,
        }
    }
}

fn error_message(e: &gst::message::Error) -> SaveError {
    let src = e.src().map(|s| s.name().to_string()).unwrap_or_default();
    SaveError::Pipeline(format!("{src}: {}", e.error()))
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

/// A temp file next to the final path, removed on drop unless persisted.
struct TempFile {
    path: PathBuf,
    persisted: bool,
}

impl TempFile {
    /// Creates a [`part_file_name`] in the final path's directory: same
    /// filesystem, so the rename is atomic; unique per save. Creating it here
    /// (not in `filesink`) turns a missing or unwritable directory into a
    /// plain I/O error before any pipeline exists.
    fn create(target: &Path) -> Result<Self, SaveError> {
        static COUNTER: AtomicU64 = AtomicU64::new(0);
        let id = TempId {
            pid: std::process::id(),
            n: COUNTER.fetch_add(1, Ordering::Relaxed),
        };
        let name = target.file_name().unwrap_or_default().to_string_lossy();
        let path = target.with_file_name(part_file_name(&name, id));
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

#[cfg(test)]
mod tests {
    use super::*;

    fn packet(pts: Nanos, keyframe: bool) -> GstPacket {
        GstPacket {
            pts,
            duration: 10,
            keyframe,
            payload: GstPayload(gst::Buffer::from_slice(vec![0u8; 4])),
        }
    }

    fn track(packets: Vec<GstPacket>) -> Track {
        Track {
            caps: gst::Caps::new_empty_simple("audio/mpeg"),
            packets,
        }
    }

    fn clip(video: Vec<GstPacket>) -> Clip {
        Clip {
            start: 100,
            video: track(video),
            system: Some(track(vec![packet(105, true), packet(115, true)])),
            microphone: None,
            mixed: None,
        }
    }

    fn invalid(clip: &Clip) -> Option<InvalidClip> {
        validate(clip).err()
    }

    #[test]
    fn accepts_a_well_formed_clip() {
        crate::init().unwrap();
        assert_eq!(
            invalid(&clip(vec![packet(100, true), packet(110, false)])),
            None
        );
    }

    #[test]
    fn rejects_empty_video() {
        crate::init().unwrap();
        assert_eq!(invalid(&clip(vec![])), Some(InvalidClip::NoVideo));
    }

    #[test]
    fn rejects_video_not_starting_on_a_keyframe() {
        crate::init().unwrap();
        assert_eq!(
            invalid(&clip(vec![packet(100, false), packet(110, true)])),
            Some(InvalidClip::FirstVideoNotKeyframe)
        );
    }

    #[test]
    fn rejects_packets_before_the_start() {
        crate::init().unwrap();
        let mut c = clip(vec![packet(100, true)]);
        c.system = Some(track(vec![packet(105, true), packet(99, true)]));
        c.microphone = Some(track(vec![packet(95, true)]));
        assert_eq!(
            invalid(&c),
            Some(InvalidClip::BeforeStart {
                track: "system",
                index: 1
            })
        );
        c.system = None;
        assert_eq!(
            invalid(&c),
            Some(InvalidClip::BeforeStart {
                track: "microphone",
                index: 0
            })
        );
    }

    #[test]
    fn rejects_decreasing_pts() {
        crate::init().unwrap();
        assert_eq!(
            invalid(&clip(vec![
                packet(100, true),
                packet(120, false),
                packet(110, false)
            ])),
            Some(InvalidClip::OutOfOrder {
                track: "video",
                index: 2
            })
        );
    }

    #[test]
    fn validates_before_touching_the_filesystem() {
        crate::init().unwrap();
        let err = save_clip(clip(vec![]), Path::new("/nonexistent/dir/clip.mp4")).unwrap_err();
        assert!(
            matches!(err, SaveError::InvalidClip(InvalidClip::NoVideo)),
            "{err:?}"
        );
    }

    #[test]
    fn pipeline_holds_only_appsrc_mp4mux_and_filesink() {
        crate::init().unwrap();
        let mut c = clip(vec![packet(100, true)]);
        c.microphone = Some(track(vec![]));
        let remux = build(c, Path::new("/dev/null")).unwrap();
        let mut factories: Vec<String> = remux
            .pipeline
            .iterate_elements()
            .into_iter()
            .map(|e| e.unwrap().factory().unwrap().name().to_string())
            .collect();
        factories.sort();
        // Video and system audio; the empty microphone track is skipped.
        assert_eq!(factories, ["appsrc", "appsrc", "filesink", "mp4mux"]);
    }
}
