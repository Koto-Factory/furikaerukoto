//! Throwaway prototype for spike #6: portal -> PipeWire -> VA-API HEVC -> in-memory
//! packet ring -> remux to MP4 on hotkey. Never merged.
//!
//! Usage: spike-capture [--source monitor|virtual] [--scale WxH] [--fps 60]
//!        [--bitrate 40000] [--seconds 60] [--copy] [--no-audio] [--register-app]
//!        [--out DIR] [--stats FILE] [--token FILE] [--run-for SECS] [--save-at SECS,...] [--fifo PATH]
//! Save triggers: the portal global shortcut, a line on --fifo, or --save-at timers.

use std::collections::VecDeque;
use std::fs;
use std::io::Write as _;
use std::os::fd::{AsRawFd, OwnedFd};
use std::path::PathBuf;
use std::sync::{Arc, Mutex};
use std::time::Instant;

use ashpd::desktop::global_shortcuts::{GlobalShortcuts, NewShortcut};
use ashpd::desktop::screencast::{CursorMode, Screencast, SelectSourcesOptions, SourceType};
use ashpd::desktop::{CreateSessionOptions, PersistMode};
use ashpd::zbus::export::futures_core::Stream;
use gst::glib;
use gst::prelude::*;
use gstreamer as gst;
use gstreamer_app as gst_app;

const APP_ID: &str = "fyi.yoroi.Furikaerukoto";

#[derive(Clone)]
struct Opts {
    source: SourceType,
    scale: Option<(u32, u32)>,
    fps: u32,
    kbps: u32,
    seconds: u64,
    copy: bool,
    audio: bool,
    register_app: bool,
    out: PathBuf,
    stats: Option<PathBuf>,
    token: PathBuf,
    run_for: Option<u64>,
    save_at: Vec<u64>,
    fifo: Option<PathBuf>,
}

fn parse_opts() -> Opts {
    let state = std::env::var_os("XDG_STATE_HOME")
        .map(PathBuf::from)
        .unwrap_or_else(|| PathBuf::from(std::env::var("HOME").unwrap()).join(".local/state"));
    let mut o = Opts {
        source: SourceType::MONITOR,
        scale: None,
        fps: 60,
        kbps: 40_000,
        seconds: 60,
        copy: false,
        audio: true,
        register_app: false,
        out: PathBuf::from("clips"),
        stats: None,
        token: state.join("furikaerukoto-spike/screencast-token"),
        run_for: None,
        save_at: vec![],
        fifo: None,
    };
    let mut a = std::env::args().skip(1);
    while let Some(k) = a.next() {
        let mut v = || a.next().expect("missing value");
        match k.as_str() {
            "--source" => {
                o.source = match v().as_str() {
                    "virtual" => SourceType::VIRTUAL,
                    _ => SourceType::MONITOR,
                }
            }
            "--scale" => {
                let s = v();
                let (w, h) = s.split_once('x').expect("WxH");
                o.scale = Some((w.parse().unwrap(), h.parse().unwrap()));
            }
            "--fps" => o.fps = v().parse().unwrap(),
            "--bitrate" => o.kbps = v().parse().unwrap(),
            "--seconds" => o.seconds = v().parse().unwrap(),
            "--copy" => o.copy = true,
            "--no-audio" => o.audio = false,
            "--register-app" => o.register_app = true,
            "--out" => o.out = v().into(),
            "--stats" => o.stats = Some(v().into()),
            "--token" => o.token = v().into(),
            "--run-for" => o.run_for = Some(v().parse().unwrap()),
            "--fifo" => o.fifo = Some(v().into()),
            "--save-at" => o.save_at = v().split(',').map(|x| x.parse().unwrap()).collect(),
            _ => panic!("unknown arg {k}"),
        }
    }
    o
}

fn log(msg: impl AsRef<str>) {
    let t = gst::SystemClock::obtain().time().nseconds() as f64 / 1e9;
    println!("[{t:.3}] {}", msg.as_ref());
}

// ---------------------------------------------------------------- ring buffer

#[derive(Default)]
struct Track {
    caps: Option<gst::Caps>,
    packets: VecDeque<gst::Buffer>,
    bytes: usize,
}

impl Track {
    fn push(&mut self, b: gst::Buffer) {
        self.bytes += b.size();
        self.packets.push_back(b);
    }
    fn pop(&mut self) {
        if let Some(b) = self.packets.pop_front() {
            self.bytes -= b.size();
        }
    }
}

fn is_key(b: &gst::BufferRef) -> bool {
    !b.flags().contains(gst::BufferFlags::DELTA_UNIT)
}

#[derive(Default)]
struct Ring {
    video: Track,
    audio: Vec<Track>,
}

impl Ring {
    /// ADR 0002: drop whole GOPs while the *next* keyframe is still at or before now - N.
    fn evict(&mut self, window: gst::ClockTime) {
        let Some(now) = self.video.packets.back().and_then(|b| b.pts()) else { return };
        let Some(limit) = now.checked_sub(window) else { return };
        loop {
            let next_key = self
                .video
                .packets
                .iter()
                .skip(1)
                .position(|b| is_key(b))
                .map(|i| i + 1);
            match next_key {
                Some(i) if self.video.packets[i].pts().is_some_and(|p| p <= limit) => {
                    for _ in 0..i {
                        self.video.pop();
                    }
                }
                _ => break,
            }
        }
        let start = self.video.packets.front().and_then(|b| b.pts());
        for t in &mut self.audio {
            while let (Some(s), Some(p)) = (start, t.packets.front().and_then(|b| b.pts())) {
                if p < s {
                    t.pop();
                } else {
                    break;
                }
            }
        }
    }
    fn bytes(&self) -> usize {
        self.video.bytes + self.audio.iter().map(|t| t.bytes).sum::<usize>()
    }
    fn span(&self) -> f64 {
        match (
            self.video.packets.front().and_then(|b| b.pts()),
            self.video.packets.back().and_then(|b| b.pts()),
        ) {
            (Some(a), Some(b)) => (b - a).nseconds() as f64 / 1e9,
            _ => 0.0,
        }
    }
}

// ---------------------------------------------------------------- portal

struct CastInfo {
    fd: OwnedFd,
    node: u32,
    size: Option<(i32, i32)>,
}

async fn poll_next<S: Stream + Unpin>(s: &mut S) -> Option<S::Item> {
    std::future::poll_fn(|cx| std::pin::Pin::new(&mut *s).poll_next(cx)).await
}

fn portal_thread(opts: Opts, cast_tx: std::sync::mpsc::Sender<Result<CastInfo, String>>) {
    let ctx = glib::MainContext::new();
    ctx.block_on(async move {
        let res: Result<(), ashpd::Error> = async {
            if opts.register_app {
                match ashpd::register_host_app(APP_ID.parse().unwrap()).await {
                    Ok(()) => log(format!("registry: registered host app id {APP_ID}")),
                    Err(e) => log(format!("registry: register failed: {e}")),
                }
            }
            let sc = Screencast::new().await?;
            log(format!("portal: ScreenCast v{}", sc.version()));
            let session = sc.create_session(CreateSessionOptions::default()).await?;
            let token = fs::read_to_string(&opts.token).ok();
            log(format!("portal: restore token on disk: {}", token.is_some()));
            let t0 = Instant::now();
            sc.select_sources(
                &session,
                SelectSourcesOptions::default()
                    .set_cursor_mode(CursorMode::EMBEDDED)
                    .set_sources(opts.source)
                    .set_multiple(false)
                    .set_persist_mode(PersistMode::ExplicitlyRevoked)
                    .set_restore_token(token.as_deref()),
            )
            .await?
            .response()?;
            let streams = sc.start(&session, None, Default::default()).await?.response()?;
            log(format!(
                "portal: started in {:.0} ms (dialog shown if long)",
                t0.elapsed().as_secs_f64() * 1e3
            ));
            match streams.restore_token() {
                Some(t) => {
                    fs::create_dir_all(opts.token.parent().unwrap()).ok();
                    let tmp = opts.token.with_extension("tmp");
                    fs::write(&tmp, t).unwrap();
                    fs::rename(&tmp, &opts.token).unwrap();
                    log(format!(
                        "portal: new restore token saved (changed: {})",
                        token.as_deref() != Some(t)
                    ));
                }
                None => log("portal: NO restore token returned"),
            }
            let s = streams.streams().first().expect("no stream");
            let fd = sc.open_pipe_wire_remote(&session, Default::default()).await?;
            let _ = cast_tx.send(Ok(CastInfo {
                fd,
                node: s.pipe_wire_node_id(),
                size: s.size(),
            }));

            // Global shortcut
            let gs = GlobalShortcuts::new().await?;
            log(format!("portal: GlobalShortcuts v{}", gs.version()));
            let gsess = gs.create_session(Default::default()).await?;
            let bound = gs
                .bind_shortcuts(
                    &gsess,
                    &[NewShortcut::new("save-replay", "Save replay clip")
                        .preferred_trigger("CTRL+SHIFT+F9")],
                    None,
                    Default::default(),
                )
                .await?
                .response()?;
            for s in bound.shortcuts() {
                log(format!(
                    "portal: shortcut '{}' bound to '{}'",
                    s.id(),
                    s.trigger_description()
                ));
            }
            let mut act = Box::pin(gs.receive_activated().await?);
            while let Some(a) = poll_next(&mut act).await {
                let at = Instant::now();
                log(format!(
                    "hotkey: '{}' activated, event timestamp {} ms, our monotonic {} ms",
                    a.shortcut_id(),
                    a.timestamp().as_millis(),
                    gst::SystemClock::obtain().time().mseconds()
                ));
                glib::MainContext::default().invoke(move || trigger_save(at, "hotkey"));
            }
            drop(session);
            Ok(())
        }
        .await;
        if let Err(e) = res {
            let _ = cast_tx.send(Err(e.to_string()));
            log(format!("portal error: {e}"));
        }
    });
}

// ---------------------------------------------------------------- capture

thread_local! {
    static STATE: std::cell::RefCell<Option<(Arc<Mutex<Ring>>, Opts)>> = const { std::cell::RefCell::new(None) };
}

fn capture_pipeline(o: &Opts, cast: &CastInfo) -> String {
    let scale = o
        .scale
        .map(|(w, h)| format!(",width={w},height={h}"))
        .unwrap_or_default();
    let mem = if o.copy {
        "video/x-raw"
    } else {
        "video/x-raw(memory:DMABuf)"
    };
    let mut p = format!(
        "pipewiresrc name=vsrc fd={fd} path={node} do-timestamp=true keepalive-time=1000 \
         ! {mem} ! videorate skip-to-first=true ! {mem},framerate={fps}/1 \
         ! vapostproc ! video/x-raw(memory:VAMemory),format=NV12{scale} \
         ! vah265enc name=venc key-int-max={fps} b-frames=0 rate-control=cbr bitrate={kbps} \
         ! h265parse ! video/x-h265,stream-format=hvc1,alignment=au ! appsink name=vsink sync=false",
        fd = cast.fd.as_raw_fd(),
        node = cast.node,
        fps = o.fps,
        kbps = o.kbps
    );
    if o.audio {
        let enc = "audioconvert ! audioresample ! audio/x-raw,rate=48000,channels=2 \
                   ! avenc_aac bitrate=160000 ! aacparse";
        p += &format!(
            " pipewiresrc name=sysaudio do-timestamp=true \
               stream-properties=\"props,stream.capture.sink=true,media.category=Capture,media.role=Music\" \
               ! audio/x-raw ! queue ! {enc} ! appsink name=asink0 sync=false \
             pipewiresrc name=mic do-timestamp=true \
               stream-properties=\"props,media.category=Capture,media.role=Communication\" \
               ! audio/x-raw ! queue ! {enc} ! appsink name=asink1 sync=false"
        );
    }
    p
}

fn hook_sink(pipeline: &gst::Bin, name: &str, ring: Arc<Mutex<Ring>>, idx: Option<usize>, window: gst::ClockTime) {
    let sink = pipeline
        .by_name(name)
        .unwrap()
        .downcast::<gst_app::AppSink>()
        .unwrap();
    sink.set_callbacks(
        gst_app::AppSinkCallbacks::builder()
            .new_sample(move |s| {
                let sample = s.pull_sample().map_err(|_| gst::FlowError::Eos)?;
                let src = sample.buffer().ok_or(gst::FlowError::Error)?;
                // Own the bytes (like core's ring buffer will), keep metadata.
                let map = src.map_readable().map_err(|_| gst::FlowError::Error)?;
                let mut b = gst::Buffer::from_mut_slice(map.to_vec());
                // Store running time (pipeline clock), not raw PTS: encoders shift their
                // segment (vah265enc starts at 1000 h), audio does not.
                let seg = sample
                    .segment()
                    .and_then(|s| s.downcast_ref::<gst::ClockTime>().cloned())
                    .ok_or(gst::FlowError::Error)?;
                let rt = |t: Option<gst::ClockTime>| t.and_then(|t| seg.to_running_time(t));
                {
                    let bm = b.get_mut().unwrap();
                    bm.set_pts(rt(src.pts()));
                    bm.set_dts(rt(src.dts()));
                    bm.set_duration(src.duration());
                    bm.set_flags(src.flags());
                }
                let mut r = ring.lock().unwrap();
                let t = match idx {
                    None => &mut r.video,
                    Some(i) => &mut r.audio[i],
                };
                if t.caps.is_none() {
                    t.caps = sample.caps_owned();
                }
                t.push(b);
                if idx.is_none() {
                    r.evict(window);
                }
                Ok(gst::FlowSuccess::Ok)
            })
            .build(),
    );
}

fn dump_caps(pipeline: &gst::Pipeline) {
    let mut it = pipeline.iterate_recurse();
    let mut lines = vec![];
    while let Ok(Some(e)) = it.next() {
        for pad in e.src_pads() {
            if let Some(c) = pad.current_caps() {
                let s = c.to_string();
                let short: String = s.chars().take(160).collect();
                lines.push(format!("  {}.{}: {}", e.name(), pad.name(), short));
            }
        }
    }
    lines.reverse();
    log(format!("negotiated caps:\n{}", lines.join("\n")));
}

// ---------------------------------------------------------------- save

fn trigger_save(t_trigger: Instant, why: &'static str) {
    STATE.with(|st| {
        let st = st.borrow();
        let (ring, opts) = st.as_ref().unwrap();
        let t0 = Instant::now();
        // Snapshot: clone refcounted buffers under the lock (cheap).
        let (video, audio) = {
            let r = ring.lock().unwrap();
            (
                (r.video.caps.clone(), r.video.packets.iter().cloned().collect::<Vec<_>>()),
                r.audio
                    .iter()
                    .map(|t| (t.caps.clone(), t.packets.iter().cloned().collect::<Vec<_>>()))
                    .collect::<Vec<_>>(),
            )
        };
        let snap_ms = t0.elapsed().as_secs_f64() * 1e3;
        let out = opts.out.clone();
        let window = gst::ClockTime::from_seconds(opts.seconds);
        std::thread::spawn(move || {
            match mux(&out, window, video, audio) {
                Ok((path, bytes, dur)) => log(format!(
                    "save[{why}]: {} ({:.1} MB, {:.2} s) snapshot {:.2} ms, trigger->file {:.1} ms",
                    path.display(),
                    bytes as f64 / 1e6,
                    dur,
                    snap_ms,
                    t_trigger.elapsed().as_secs_f64() * 1e3
                )),
                Err(e) => log(format!("save[{why}] FAILED: {e}")),
            }
        });
    });
}

type Snap = (Option<gst::Caps>, Vec<gst::Buffer>);

fn mux(out: &std::path::Path, window: gst::ClockTime, video: Snap, audio: Vec<Snap>) -> Result<(PathBuf, u64, f64), String> {
    let (vcaps, vbufs) = video;
    let vcaps = vcaps.ok_or("no video yet")?;
    let end = vbufs.last().and_then(|b| b.pts()).ok_or("empty")?;
    // ADR 0002: last keyframe at or before end - N, else the oldest keyframe.
    let limit = end.saturating_sub(window);
    let keys: Vec<usize> = (0..vbufs.len()).filter(|&i| is_key(&vbufs[i])).collect();
    let start_i = keys
        .iter()
        .rev()
        .find(|&&i| vbufs[i].pts().unwrap() <= limit)
        .or(keys.first())
        .copied()
        .ok_or("no keyframe")?;
    let start = vbufs[start_i].pts().unwrap();

    fs::create_dir_all(out).map_err(|e| e.to_string())?;
    let name = glib::DateTime::now_local()
        .unwrap()
        .format("replay_%Y-%m-%d_%H-%M-%S")
        .unwrap();
    let final_path = out.join(format!("{name}.mp4"));
    let tmp = out.join(format!(".{name}.mp4.part"));

    let pipeline = gst::Pipeline::new();
    let mux = gst::ElementFactory::make("mp4mux").build().unwrap();
    let sink = gst::ElementFactory::make("filesink")
        .property("location", tmp.to_str().unwrap())
        .build()
        .unwrap();
    pipeline.add_many([&mux, &sink]).unwrap();
    mux.link(&sink).unwrap();

    let mut feeds: Vec<(gst_app::AppSrc, Vec<gst::Buffer>, &'static str)> = vec![];
    let rebase = |bufs: Vec<gst::Buffer>| -> Vec<gst::Buffer> {
        bufs.into_iter()
            .filter(|b| b.pts().is_some_and(|p| p >= start))
            .map(|mut b| {
                let bm = b.make_mut();
                bm.set_pts(bm.pts().map(|p| p - start));
                bm.set_dts(bm.dts().map(|d| d.saturating_sub(start)));
                b
            })
            .collect()
    };
    feeds.push((appsrc(&pipeline, &mux, &vcaps, "video_%u"), rebase(vbufs[start_i..].to_vec()), "Video"));
    for (i, (caps, bufs)) in audio.into_iter().enumerate() {
        let Some(caps) = caps else { continue };
        feeds.push((
            appsrc(&pipeline, &mux, &caps, "audio_%u"),
            rebase(bufs),
            if i == 0 { "System" } else { "Microphone" },
        ));
    }
    let bus = pipeline.bus().unwrap();
    pipeline.set_state(gst::State::Playing).map_err(|e| e.to_string())?;
    let mut dur = 0.0;
    for (src, bufs, title) in feeds {
        let mut tags = gst::TagList::new();
        tags.get_mut()
            .unwrap()
            .add::<gst::tags::Title>(&title, gst::TagMergeMode::Replace);
        src.send_event(gst::event::Tag::new(tags));
        for b in bufs {
            if let Some(p) = b.pts() {
                dur = f64::max(dur, p.nseconds() as f64 / 1e9);
            }
            src.push_buffer(b).map_err(|e| format!("{e:?}"))?;
        }
        src.end_of_stream().map_err(|e| format!("{e:?}"))?;
    }
    for msg in bus.iter_timed(gst::ClockTime::from_seconds(30)) {
        match msg.view() {
            gst::MessageView::Eos(..) => break,
            gst::MessageView::Error(e) => {
                pipeline.set_state(gst::State::Null).ok();
                return Err(format!("{} ({:?})", e.error(), e.debug()));
            }
            _ => {}
        }
    }
    pipeline.set_state(gst::State::Null).map_err(|e| e.to_string())?;
    fs::rename(&tmp, &final_path).map_err(|e| e.to_string())?;
    let bytes = fs::metadata(&final_path).map(|m| m.len()).unwrap_or(0);
    Ok((final_path, bytes, dur))
}

fn appsrc(p: &gst::Pipeline, mux: &gst::Element, caps: &gst::Caps, tmpl: &str) -> gst_app::AppSrc {
    let src = gst_app::AppSrc::builder()
        .caps(caps)
        .format(gst::Format::Time)
        .is_live(false)
        .max_bytes(0)
        .build();
    p.add(&src).unwrap();
    let pad = mux.request_pad_simple(tmpl).unwrap();
    src.static_pad("src").unwrap().link(&pad).unwrap();
    src.sync_state_with_parent().ok();
    src
}

// ---------------------------------------------------------------- stats

fn proc_ticks(pid: &str) -> Option<u64> {
    let s = fs::read_to_string(format!("/proc/{pid}/stat")).ok()?;
    let rest = &s[s.rfind(')')? + 2..];
    let f: Vec<&str> = rest.split_whitespace().collect();
    Some(f[11].parse::<u64>().ok()? + f[12].parse::<u64>().ok()?)
}

fn pids_named(names: &[&str]) -> Vec<(String, String)> {
    let mut v = vec![];
    for e in fs::read_dir("/proc").unwrap().flatten() {
        let pid = e.file_name().to_string_lossy().to_string();
        if !pid.chars().all(|c| c.is_ascii_digit()) {
            continue;
        }
        if let Ok(c) = fs::read_to_string(format!("/proc/{pid}/comm")) {
            let c = c.trim().to_string();
            if names.contains(&c.as_str()) {
                v.push((c, pid));
            }
        }
    }
    v
}

fn sysfs(f: &str) -> String {
    fs::read_to_string(format!("/sys/class/drm/card1/device/{f}"))
        .map(|s| s.trim().to_string())
        .unwrap_or_default()
}

fn rss_mb() -> f64 {
    let s = fs::read_to_string("/proc/self/statm").unwrap_or_default();
    let pages: f64 = s.split_whitespace().nth(1).and_then(|x| x.parse().ok()).unwrap_or(0.0);
    pages * 4096.0 / 1e6
}

// ---------------------------------------------------------------- main

fn main() {
    let opts = parse_opts();
    gst::init().unwrap();
    log(format!("GStreamer {}", gst::version_string()));

    let (tx, rx) = std::sync::mpsc::channel();
    {
        let o = opts.clone();
        std::thread::spawn(move || portal_thread(o, tx));
    }
    let cast = match rx.recv() {
        Ok(Ok(c)) => c,
        Ok(Err(e)) => panic!("portal failed: {e}"),
        Err(_) => panic!("portal thread died"),
    };
    log(format!("portal: node {} size {:?}", cast.node, cast.size));

    let ring = Arc::new(Mutex::new(Ring {
        audio: if opts.audio { vec![Track::default(), Track::default()] } else { vec![] },
        ..Default::default()
    }));
    let desc = capture_pipeline(&opts, &cast);
    log(format!("pipeline: {desc}"));
    let pipeline = gst::parse::launch(&desc)
        .unwrap()
        .downcast::<gst::Pipeline>()
        .unwrap();
    // ADR 0002: one monotonic clock for everything.
    pipeline.use_clock(Some(&gst::SystemClock::obtain()));
    let window = gst::ClockTime::from_seconds(opts.seconds);
    hook_sink(pipeline.upcast_ref(), "vsink", ring.clone(), None, window);
    if opts.audio {
        hook_sink(pipeline.upcast_ref(), "asink0", ring.clone(), Some(0), window);
        hook_sink(pipeline.upcast_ref(), "asink1", ring.clone(), Some(1), window);
    }
    STATE.with(|s| *s.borrow_mut() = Some((ring.clone(), opts.clone())));

    let main_loop = glib::MainLoop::new(None, false);
    let bus = pipeline.bus().unwrap();
    let _watch = {
        let ml = main_loop.clone();
        bus.add_watch_local(move |_, msg| {
            match msg.view() {
                gst::MessageView::Error(e) => {
                    log(format!(
                        "ERROR from {:?}: {} ({:?})",
                        e.src().map(|s| s.path_string()),
                        e.error(),
                        e.debug()
                    ));
                    ml.quit();
                }
                gst::MessageView::Warning(w) => log(format!("WARN: {} ({:?})", w.error(), w.debug())),
                _ => {}
            }
            glib::ControlFlow::Continue
        })
        .unwrap()
    };
    // Trigger FIFO (stands in for `furikaerukoto save`): any line written saves.
    if let Some(fifo) = opts.fifo.clone() {
        std::thread::spawn(move || loop {
            let Ok(f) = fs::File::open(&fifo) else { return };
            use std::io::BufRead as _;
            for _ in std::io::BufReader::new(f).lines() {
                let at = Instant::now();
                glib::MainContext::default().invoke(move || trigger_save(at, "fifo"));
            }
        });
    }

    pipeline.set_state(gst::State::Playing).expect("PLAYING failed");
    {
        let p = pipeline.clone();
        glib::timeout_add_seconds_local_once(3, move || dump_caps(&p));
    }
    for s in opts.save_at.clone() {
        glib::timeout_add_seconds_local_once(s as u32, move || trigger_save(Instant::now(), "timer"));
    }
    if let Some(s) = opts.run_for {
        let ml = main_loop.clone();
        glib::timeout_add_seconds_local_once(s as u32, move || ml.quit());
    }

    // Stats once per second: CPU% of one core for us and the compositor/pipewire.
    let mut csv = opts.stats.as_ref().map(|p| {
        let mut f = fs::File::create(p).unwrap();
        writeln!(f, "t,self_cpu,kwin_cpu,pipewire_cpu,portal_cpu,self_rss_mb,gpu_busy,vcn_busy,ring_mb,ring_s").unwrap();
        f
    });
    let watch = pids_named(&["kwin_wayland", "pipewire", "xdg-desktop-por"]);
    let mut last: Vec<u64> = std::iter::once("self".to_string())
        .chain(watch.iter().map(|(_, p)| p.clone()))
        .map(|p| proc_ticks(&p).unwrap_or(0))
        .collect();
    let started = Instant::now();
    let mut last_t = Instant::now();
    {
        let ring = ring.clone();
        glib::timeout_add_seconds_local(1, move || {
            let dt = last_t.elapsed().as_secs_f64();
            last_t = Instant::now();
            let now: Vec<u64> = std::iter::once("self".to_string())
                .chain(watch.iter().map(|(_, p)| p.clone()))
                .map(|p| proc_ticks(&p).unwrap_or(0))
                .collect();
            let pct = |i: usize| (now[i].saturating_sub(last[i])) as f64 / dt; // ticks are 1/100 s
            let mut kwin = 0.0;
            let mut pw = 0.0;
            let mut portal = 0.0;
            for (i, (n, _)) in watch.iter().enumerate() {
                match n.as_str() {
                    "kwin_wayland" => kwin += pct(i + 1),
                    "pipewire" => pw += pct(i + 1),
                    _ => portal += pct(i + 1),
                }
            }
            let (rb, rs) = {
                let r = ring.lock().unwrap();
                let f = |t: &Track| format!("n={} first={:?} last={:?}", t.packets.len(),
                    t.packets.front().and_then(|b| b.pts()), t.packets.back().and_then(|b| b.pts()));
                if std::env::var_os("SPIKE_DEBUG").is_some() {
                    log(format!("ring video {} | {}", f(&r.video),
                        r.audio.iter().map(|t| f(t)).collect::<Vec<_>>().join(" | ")));
                }
                (r.bytes() as f64 / 1e6, r.span())
            };
            let line = format!(
                "{:.0},{:.1},{:.1},{:.1},{:.1},{:.0},{},{},{:.1},{:.1}",
                started.elapsed().as_secs_f64(),
                pct(0),
                kwin,
                pw,
                portal,
                rss_mb(),
                sysfs("gpu_busy_percent"),
                sysfs("vcn_busy_percent"),
                rb,
                rs
            );
            if let Some(f) = csv.as_mut() {
                writeln!(f, "{line}").unwrap();
            }
            log(format!("stats {line}"));
            last = now;
            glib::ControlFlow::Continue
        });
    }

    main_loop.run();
    pipeline.set_state(gst::State::Null).ok();
    log("bye");
}

