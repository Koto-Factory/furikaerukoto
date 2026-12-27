//! Clip thumbnails (#69): one decoded frame per clip, scaled and stored as
//! JPEG under `$XDG_CACHE_HOME/furikaerukoto/thumbnails/`. The cache name
//! changes with the clip's path, size and modification time, so an edited
//! or replaced file gets a new thumbnail and a renamed one is made again.

use std::collections::HashSet;
use std::ffi::OsString;
use std::fs;
use std::io::{self, Write as _};
use std::os::unix::fs::MetadataExt as _;
use std::path::{Path, PathBuf};
use std::time::{SystemTime, UNIX_EPOCH};

use gstreamer as gst;
use gstreamer::prelude::*;
use gstreamer_app as gst_app;

/// Width of a thumbnail in pixels: twice the largest place it is shown
/// (the details panel), for `HiDPI` screens.
pub const WIDTH: u32 = 640;

/// `$XDG_CACHE_HOME/furikaerukoto/thumbnails`, falling back to
/// `$HOME/.cache` when `XDG_CACHE_HOME` is unset, empty or relative (XDG Base
/// Directory spec). `None` without an absolute base.
#[must_use]
pub fn cache_dir(xdg_cache_home: Option<OsString>, home: Option<OsString>) -> Option<PathBuf> {
    let absolute = |dir: Option<OsString>| dir.map(PathBuf::from).filter(|p| p.is_absolute());
    let base = absolute(xdg_cache_home).or_else(|| absolute(home).map(|h| h.join(".cache")))?;
    Some(base.join("furikaerukoto").join("thumbnails"))
}

/// The cache file name for a clip: a hash of path, size and modification
/// time, as 16 hex digits plus `.jpg`.
#[must_use]
pub fn cache_name(path: &str, size: u64, modified: Option<SystemTime>) -> String {
    let modified = modified
        .and_then(|t| t.duration_since(UNIX_EPOCH).ok())
        .map_or_else(|| "-".to_owned(), |d| d.as_nanos().to_string());
    let key = format!("{path}\0{size}\0{modified}");
    format!("{:016x}.jpg", fnv1a64(key.as_bytes()))
}

/// 64-bit FNV-1a.
fn fnv1a64(bytes: &[u8]) -> u64 {
    bytes.iter().fold(0xcbf2_9ce4_8422_2325, |hash, &b| {
        (hash ^ u64::from(b)).wrapping_mul(0x0000_0100_0000_01b3)
    })
}

/// Where in a clip of `duration_ms` the thumbnail frame is taken: 3 s before
/// the end, because a replay is saved right after the moment it is about;
/// the middle of clips shorter than 6 s.
#[must_use]
pub fn frame_at_ms(duration_ms: u64) -> u64 {
    if duration_ms >= 6_000 {
        duration_ms - 3_000
    } else {
        duration_ms / 2
    }
}

/// Decodes the frame at `at_ms` of the video in `clip`, scales it to
/// [`WIDTH`] and writes it to `out` as JPEG. Writes a temporary file next to
/// `out` and renames it, so a reader never sees half a thumbnail; creates
/// `out`'s folder if needed. Only the video track is decoded.
///
/// # Errors
/// A message if the file cannot be decoded or the thumbnail not written;
/// nothing is left behind then.
pub fn generate(clip: &Path, at_ms: u64, out: &Path) -> Result<(), String> {
    let dir = out.parent().ok_or("the thumbnail path has no folder")?;
    fs::create_dir_all(dir).map_err(|e| format!("cannot create {}: {e}", dir.display()))?;
    let jpeg = decode_frame(clip, at_ms)?;
    let name = out
        .file_name()
        .ok_or("the thumbnail path has no file name")?;
    let temp = dir.join(part_name(&name.to_string_lossy(), std::process::id()));
    let written = create_part(&temp).and_then(|mut part| {
        part.write_all(&jpeg)?;
        fs::rename(&temp, out)
    });
    written.map_err(|e| {
        let _ = fs::remove_file(&temp);
        format!("cannot write {}: {e}", out.display())
    })
}

/// The name of the half-written thumbnail `name` of process `pid`.
fn part_name(name: &str, pid: u32) -> String {
    format!(".{name}.{pid}.part")
}

/// Whether `name` is one [`part_name`] gives.
fn is_part_name(name: &str) -> bool {
    name.strip_prefix('.')
        .and_then(|n| n.strip_suffix(".part"))
        .and_then(|n| n.rsplit_once('.'))
        .is_some_and(|(jpg, pid)| jpg.strip_suffix(".jpg").is_some() && pid.parse::<u32>().is_ok())
}

/// Creates a half-written thumbnail, locked while the returned file is open.
/// The kernel drops the lock with the process, so [`remove_stale_part`] can
/// tell; the process id cannot, it may be in use again.
fn create_part(path: &Path) -> io::Result<fs::File> {
    loop {
        let part = fs::File::create(path)?;
        // Without locks on this file system, part files are never removed.
        let _ = part.lock();
        // Removed between the two steps above: make it again.
        if path.exists() {
            return Ok(part);
        }
    }
}

/// Removes the part file at `path` unless a process is still writing it.
fn remove_stale_part(path: &Path) {
    if let Ok(part) = fs::File::options().write(true).open(path) {
        remove_if_stale(&part, path);
    }
}

/// `part` is the file that was at `path` when it was opened. Another prune may
/// have removed it since, and a writer made a new one.
fn remove_if_stale(part: &fs::File, path: &Path) {
    let id = |meta: fs::Metadata| (meta.dev(), meta.ino());
    if part.try_lock().is_ok()
        && let (Ok(opened), Ok(there)) = (part.metadata(), fs::symlink_metadata(path))
        && id(opened) == id(there)
    {
        // Still locked here, so `create_part` sees that it is gone.
        let _ = fs::remove_file(path);
    }
}

/// The cache file for the clip at `clip` (by its size and modification
/// time); `None` if the clip cannot be read.
#[must_use]
pub fn cache_file(cache: &Path, clip: &Path) -> Option<PathBuf> {
    let meta = fs::metadata(clip).ok()?;
    Some(cache.join(cache_name(clip.to_str()?, meta.len(), meta.modified().ok())))
}

/// Removes every thumbnail in `cache` whose name is not in `keep`: the clips
/// were deleted, renamed or changed. Also removes the part files of processes
/// that ended while writing one. Other files are left alone.
pub fn prune(cache: &Path, keep: &HashSet<PathBuf>) {
    let Ok(entries) = fs::read_dir(cache) else {
        return;
    };
    for path in entries.filter_map(|e| e.ok().map(|e| e.path())) {
        let name = path.file_name().unwrap_or_default().to_string_lossy();
        if is_part_name(&name) {
            remove_stale_part(&path);
            continue;
        }
        let ours = path.extension().is_some_and(|e| e == "jpg") && !name.starts_with('.');
        if ours && !keep.contains(&path) {
            let _ = fs::remove_file(&path);
        }
    }
}

/// How long the pipeline may be silent before its thumbnail is given up: the
/// wait starts again with every bus message.
const TIMEOUT: gst::ClockTime = gst::ClockTime::from_seconds(15);

/// The JPEG of the frame at `at_ms` (or the last one, past the end).
fn decode_frame(clip: &Path, at_ms: u64) -> Result<Vec<u8>, String> {
    gst::init().map_err(|e| format!("cannot start GStreamer: {e}"))?;
    let pipeline = gst::Pipeline::new();
    let result = run(&pipeline, clip, at_ms);
    let _ = pipeline.set_state(gst::State::Null);
    result.map_err(|e| format!("{}: {e}", clip.display()))
}

fn element(factory: &str) -> Result<gst::Element, String> {
    gst::ElementFactory::make(factory)
        .build()
        .map_err(|_| format!("GStreamer element {factory} is missing"))
}

fn run(pipeline: &gst::Pipeline, clip: &Path, at_ms: u64) -> Result<Vec<u8>, String> {
    let src = gst::ElementFactory::make("filesrc")
        .property("location", clip.to_str().ok_or("path is not UTF-8")?)
        .build()
        .map_err(|_| "GStreamer element filesrc is missing".to_owned())?;
    let demux = element("qtdemux")?;
    let decode = element("decodebin")?;
    let convert = element("videoconvert")?;
    let scale = element("videoscale")?;
    let caps = gst::ElementFactory::make("capsfilter")
        .property(
            "caps",
            gst::Caps::builder("video/x-raw")
                .field("width", i32::try_from(WIDTH).unwrap_or(i32::MAX))
                .field("pixel-aspect-ratio", gst::Fraction::new(1, 1))
                .build(),
        )
        .build()
        .map_err(|_| "GStreamer element capsfilter is missing".to_owned())?;
    let encode = gst::ElementFactory::make("jpegenc")
        .property("quality", 85i32)
        .build()
        .map_err(|_| "GStreamer element jpegenc is missing".to_owned())?;
    let sink = gst_app::AppSink::builder().sync(false).build();
    pipeline
        .add_many([
            &src,
            &demux,
            &decode,
            &convert,
            &scale,
            &caps,
            &encode,
            sink.upcast_ref(),
        ])
        .map_err(|e| e.to_string())?;
    src.link(&demux).map_err(|e| e.to_string())?;
    gst::Element::link_many([&convert, &scale, &caps, &encode, sink.upcast_ref()])
        .map_err(|e| e.to_string())?;

    // Only the first video track is decoded; audio pads stay unlinked.
    let decode_sink = decode
        .static_pad("sink")
        .ok_or("decodebin has no sink pad")?;
    demux.connect_pad_added(move |_, pad| {
        if pad.name().starts_with("video_") && !decode_sink.is_linked() {
            let _ = pad.link(&decode_sink);
        }
    });
    let convert_sink = convert
        .static_pad("sink")
        .ok_or("videoconvert has no sink pad")?;
    decode.connect_pad_added(move |_, pad| {
        let is_video = pad
            .current_caps()
            .and_then(|c| c.structure(0).map(|s| s.name().starts_with("video/")))
            .unwrap_or(false);
        if is_video && !convert_sink.is_linked() {
            let _ = pad.link(&convert_sink);
        }
    });

    let bus = pipeline.bus().ok_or("pipeline has no bus")?;
    pipeline
        .set_state(gst::State::Paused)
        .map_err(|_| "cannot be opened".to_owned())?;
    wait_for_preroll(&bus).map_err(Preroll::into_message)?;

    // The movie can outlast the video by a few audio packets, so a frame at
    // or past the video's end prerolls on EOS and has no sample: fall back
    // to the keyframe before it, then to the first frame.
    let at = gst::ClockTime::from_mseconds(at_ms);
    let attempts = [
        (gst::SeekFlags::FLUSH | gst::SeekFlags::ACCURATE, at),
        (
            gst::SeekFlags::FLUSH | gst::SeekFlags::KEY_UNIT | gst::SeekFlags::SNAP_BEFORE,
            at,
        ),
        (gst::SeekFlags::FLUSH, gst::ClockTime::ZERO),
    ];
    for (flags, target) in attempts {
        pipeline
            .seek_simple(flags, target)
            .map_err(|e| format!("cannot seek: {e}"))?;
        match wait_for_preroll(&bus) {
            Ok(()) | Err(Preroll::Eos) => {}
            Err(Preroll::Failed(e)) => return Err(e),
        }
        if let Ok(sample) = sink.pull_preroll() {
            let buffer = sample.buffer().ok_or("no video frame")?;
            let map = buffer.map_readable().map_err(|e| e.to_string())?;
            return Ok(map.as_slice().to_vec());
        }
    }
    Err("no video frame".into())
}

/// Why the pipeline did not preroll.
enum Preroll {
    /// No frame at that position.
    Eos,
    /// An error, or no answer in time.
    Failed(String),
}

impl Preroll {
    fn into_message(self) -> String {
        match self {
            Self::Eos => "no video frame".into(),
            Self::Failed(e) => e,
        }
    }
}

/// Waits until the pipeline has prerolled.
fn wait_for_preroll(bus: &gst::Bus) -> Result<(), Preroll> {
    for msg in bus.iter_timed(TIMEOUT) {
        match msg.view() {
            gst::MessageView::AsyncDone(..) => return Ok(()),
            gst::MessageView::Error(e) => return Err(Preroll::Failed(e.error().to_string())),
            gst::MessageView::Eos(..) => return Err(Preroll::Eos),
            _ => {}
        }
    }
    Err(Preroll::Failed("timed out".into()))
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::Duration;

    #[allow(clippy::unnecessary_wraps)] // reads like the env values it stands for
    fn os(s: &str) -> Option<OsString> {
        Some(s.into())
    }

    #[test]
    fn cache_dir_under_xdg_cache_home_or_home_dot_cache() {
        assert_eq!(
            cache_dir(os("/x/cache"), os("/home/d")),
            Some(PathBuf::from("/x/cache/furikaerukoto/thumbnails"))
        );
        let fallback = Some(PathBuf::from("/home/d/.cache/furikaerukoto/thumbnails"));
        assert_eq!(cache_dir(None, os("/home/d")), fallback);
        assert_eq!(cache_dir(os(""), os("/home/d")), fallback);
        assert_eq!(cache_dir(os("rel"), os("/home/d")), fallback);
        assert_eq!(cache_dir(None, None), None);
        assert_eq!(cache_dir(os("rel"), os("home")), None);
    }

    #[test]
    fn cache_name_is_stable_and_changes_with_path_size_and_time() {
        let t = |s| Some(SystemTime::UNIX_EPOCH + Duration::from_nanos(s));
        let name = cache_name("/c/a.mp4", 100, t(5));
        assert_eq!(name.len(), 20);
        assert_eq!(&name[16..], ".jpg");
        assert!(name[..16].chars().all(|c| c.is_ascii_hexdigit()));
        assert_eq!(name, cache_name("/c/a.mp4", 100, t(5)));
        let others = [
            cache_name("/c/b.mp4", 100, t(5)),
            cache_name("/c/a.mp4", 101, t(5)),
            cache_name("/c/a.mp4", 100, t(6)),
            cache_name("/c/a.mp4", 100, None),
        ];
        for other in &others {
            assert_ne!(&name, other);
        }
    }

    #[test]
    fn hash_is_fnv1a_64_not_seeded_per_process() {
        // Reference vectors from the FNV spec: the cache outlives runs and
        // Rust versions, so std's seeded hashers would not do.
        assert_eq!(fnv1a64(b""), 0xcbf2_9ce4_8422_2325);
        assert_eq!(fnv1a64(b"a"), 0xaf63_dc4c_8601_ec8c);
        assert_eq!(fnv1a64(b"foobar"), 0x8594_4171_f739_67e8);
    }

    #[test]
    fn frame_three_seconds_before_the_end_or_the_middle() {
        assert_eq!(frame_at_ms(30_000), 27_000);
        assert_eq!(frame_at_ms(6_000), 3_000);
        assert_eq!(frame_at_ms(5_000), 2_500);
        assert_eq!(frame_at_ms(1_000), 500);
        assert_eq!(frame_at_ms(0), 0);
    }

    mod gstreamer {
        use super::*;
        use std::sync::atomic::{AtomicU32, Ordering};

        /// A fresh directory under the system temp dir, removed on drop.
        struct TempDir(PathBuf);

        impl TempDir {
            fn new() -> Self {
                static NEXT: AtomicU32 = AtomicU32::new(0);
                let n = NEXT.fetch_add(1, Ordering::Relaxed);
                let dir = std::env::temp_dir()
                    .join(format!("furikaerukoto-thumbs-{}-{n}", std::process::id()));
                let _ = fs::remove_dir_all(&dir);
                fs::create_dir_all(&dir).unwrap();
                Self(dir)
            }
        }

        impl Drop for TempDir {
            fn drop(&mut self) {
                let _ = fs::remove_dir_all(&self.0);
            }
        }

        /// A 2 s 1280x720 HEVC clip at 60 fps with an AAC track, muxed like
        /// ours.
        fn clip(dir: &Path) -> PathBuf {
            let path = dir.join("clip.mp4");
            gst::init().unwrap();
            let pipeline = gst::parse::launch(&format!(
                "videotestsrc pattern=ball num-buffers=120 \
                 ! video/x-raw,width=1280,height=720,framerate=60/1 \
                 ! x265enc speed-preset=ultrafast key-int-max=60 ! h265parse \
                 ! mp4mux name=mux ! filesink location={} \
                 audiotestsrc num-buffers=90 ! audioconvert ! avenc_aac ! aacparse ! mux.",
                path.display()
            ))
            .unwrap();
            pipeline.set_state(gst::State::Playing).unwrap();
            let bus = pipeline.bus().unwrap();
            for msg in bus.iter_timed(gst::ClockTime::from_seconds(60)) {
                match msg.view() {
                    gst::MessageView::Eos(..) => break,
                    gst::MessageView::Error(e) => panic!("{}", e.error()),
                    _ => {}
                }
            }
            pipeline.set_state(gst::State::Null).unwrap();
            path
        }

        /// Width and height from a JPEG's start-of-frame marker.
        fn jpeg_size(bytes: &[u8]) -> (u32, u32) {
            assert_eq!(&bytes[..2], [0xff, 0xd8], "not a JPEG");
            let mut i = 2;
            loop {
                assert_eq!(bytes[i], 0xff);
                let marker = bytes[i + 1];
                let len = usize::from(u16::from_be_bytes([bytes[i + 2], bytes[i + 3]]));
                if (0xc0..=0xc3).contains(&marker) {
                    let h = u16::from_be_bytes([bytes[i + 5], bytes[i + 6]]);
                    let w = u16::from_be_bytes([bytes[i + 7], bytes[i + 8]]);
                    return (u32::from(w), u32::from(h));
                }
                i += 2 + len;
            }
        }

        fn entries(dir: &Path) -> Vec<String> {
            let mut names: Vec<String> = fs::read_dir(dir)
                .unwrap()
                .map(|e| e.unwrap().file_name().into_string().unwrap())
                .collect();
            names.sort();
            names
        }

        #[test]
        fn writes_a_scaled_jpeg_near_the_end() {
            let dir = TempDir::new();
            let clip = clip(&dir.0);
            let out = dir.0.join("cache/thumbnails/a.jpg");
            generate(&clip, frame_at_ms(2_000), &out).unwrap();
            assert_eq!(jpeg_size(&fs::read(&out).unwrap()), (WIDTH, 360));
            assert_eq!(entries(&dir.0.join("cache/thumbnails")), ["a.jpg"]);
        }

        #[test]
        fn cache_file_follows_size_and_modification_time() {
            let dir = TempDir::new();
            let clip = dir.0.join("a.mp4");
            fs::write(&clip, b"abc").unwrap();
            let file = fs::File::options().write(true).open(&clip).unwrap();
            file.set_modified(SystemTime::UNIX_EPOCH + Duration::from_secs(7))
                .unwrap();
            let cache = dir.0.join("cache");
            let name = cache_name(
                clip.to_str().unwrap(),
                3,
                Some(SystemTime::UNIX_EPOCH + Duration::from_secs(7)),
            );
            assert_eq!(cache_file(&cache, &clip), Some(cache.join(name)));
            assert_eq!(cache_file(&cache, &dir.0.join("gone.mp4")), None);
        }

        #[test]
        fn prune_keeps_listed_thumbnails_and_foreign_files() {
            let dir = TempDir::new();
            for name in [
                "keep.jpg",
                "old.jpg",
                "notes.txt",
                ".x.part",
                ".x.jpg.y.part",
            ] {
                fs::write(dir.0.join(name), b"").unwrap();
            }
            prune(&dir.0, &HashSet::from([dir.0.join("keep.jpg")]));
            let foreign = [".x.jpg.y.part", ".x.part"];
            assert_eq!(
                entries(&dir.0),
                [&foreign[..], &["keep.jpg", "notes.txt"]].concat()
            );
            prune(&dir.0.join("missing"), &HashSet::new()); // no panic
        }

        #[test]
        fn prune_removes_part_files_nobody_writes_any_more() {
            let dir = TempDir::new();
            // Ours too: a process id can be used again after a crash.
            for pid in [1, std::process::id(), u32::MAX] {
                fs::write(dir.0.join(part_name("a.jpg", pid)), b"half").unwrap();
            }
            prune(&dir.0, &HashSet::new());
            assert_eq!(entries(&dir.0), Vec::<String>::new());
        }

        #[test]
        fn prune_keeps_a_part_file_that_is_being_written() {
            let dir = TempDir::new();
            // The other process's id does not matter, only that it writes.
            let name = part_name("a.jpg", u32::MAX);
            let part = create_part(&dir.0.join(&name)).unwrap();
            prune(&dir.0, &HashSet::new());
            assert_eq!(entries(&dir.0), [name]);
            drop(part); // as when the process is killed
            prune(&dir.0, &HashSet::new());
            assert_eq!(entries(&dir.0), Vec::<String>::new());
        }

        #[test]
        fn a_part_file_made_after_another_prune_is_kept() {
            let dir = TempDir::new();
            let path = dir.0.join(part_name("a.jpg", 1));
            // Two prunes open the stale file, the other one removes it.
            let stale = fs::File::create(&path).unwrap();
            fs::remove_file(&path).unwrap();
            let _part = create_part(&path).unwrap();
            remove_if_stale(&stale, &path);
            assert!(path.exists());
        }

        #[test]
        fn a_part_file_removed_before_its_lock_is_made_again() {
            let dir = TempDir::new();
            let path = dir.0.join(part_name("a.jpg", 1));
            // Another process prunes: it holds the lock while it removes.
            let pruning = fs::File::create(&path).unwrap();
            pruning.lock().unwrap();
            let writer = {
                let path = path.clone();
                std::thread::spawn(move || create_part(&path).map(|_part| path.exists()))
            };
            std::thread::sleep(Duration::from_millis(100));
            fs::remove_file(&path).unwrap();
            drop(pruning);
            assert!(writer.join().unwrap().unwrap());
        }

        #[test]
        fn the_frame_comes_from_the_requested_time() {
            let dir = TempDir::new();
            let clip = clip(&dir.0);
            let (start, later) = (dir.0.join("0.jpg"), dir.0.join("1500.jpg"));
            generate(&clip, 0, &start).unwrap();
            generate(&clip, 1_500, &later).unwrap();
            assert_ne!(fs::read(&start).unwrap(), fs::read(&later).unwrap());
        }

        #[test]
        fn a_frame_past_the_end_still_gives_a_thumbnail() {
            let dir = TempDir::new();
            let clip = clip(&dir.0);
            let out = dir.0.join("b.jpg");
            generate(&clip, 60_000, &out).unwrap();
            assert_eq!(jpeg_size(&fs::read(&out).unwrap()).0, WIDTH);
        }

        #[test]
        fn a_broken_file_is_an_error_and_leaves_nothing() {
            let dir = TempDir::new();
            let clip = dir.0.join("broken.mp4");
            fs::write(&clip, b"not a video").unwrap();
            let out = dir.0.join("thumbs/c.jpg");
            assert!(generate(&clip, 0, &out).is_err());
            assert!(!out.exists());
            assert_eq!(entries(&dir.0.join("thumbs")), Vec::<String>::new());
        }
    }
}
