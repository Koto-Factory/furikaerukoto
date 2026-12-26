//! Spike #165, not for merge: runs a pipeline description to EOS inside the
//! AppImage, so the bundled GStreamer is tested without portal or daemon.
//!
//! `appimage_probe 'videotestsrc num-buffers=60 ! vapostproc ! vah265enc ! fakesink'`
//! `appimage_probe --find vah265enc pipewiresrc …`

use gstreamer as gst;
use gstreamer::prelude::*;

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let start = std::time::Instant::now();
    gst::init()?;
    println!("{} (init {:?})", gst::version_string(), start.elapsed());
    let args: Vec<String> = std::env::args().skip(1).collect();
    if args.first().is_some_and(|a| a == "--find") {
        let mut missing = false;
        for name in &args[1..] {
            let found = gst::ElementFactory::find(name);
            missing |= found.is_none();
            println!("{name}: {}", if found.is_some() { "ok" } else { "MISSING" });
        }
        std::process::exit(i32::from(missing));
    }
    let pipeline = gst::parse::launch(&args.join(" "))?;
    let bus = pipeline.bus().ok_or("no bus")?;
    let started = pipeline.set_state(gst::State::Playing);
    let mut result = Err("no end of stream within 60 s".to_owned());
    for msg in bus.iter_timed(gst::ClockTime::from_seconds(60)) {
        match msg.view() {
            gst::MessageView::Eos(_) => {
                result = Ok(());
                break;
            }
            gst::MessageView::Error(e) => {
                result = Err(format!("{} ({:?})", e.error(), e.debug()));
                break;
            }
            _ => {}
        }
    }
    pipeline.set_state(gst::State::Null)?;
    started?;
    result?;
    println!("end of stream after {:?}", start.elapsed());
    Ok(())
}
