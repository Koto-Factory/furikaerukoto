//! Audio metering for the "now" tab (ADR 0022): a pad probe on each source,
//! in front of its AAC encoder or the mixer (ADR 0020), notes the peak of
//! every raw buffer. The packets themselves
//! are not touched.

use std::sync::{Arc, Mutex, PoisonError};

use furikaerukoto_core::levels::{LevelHistory, Levels, bucket, level, peak_f32le};
use furikaerukoto_core::packet::Nanos;

use crate::gst;
use crate::gst::prelude::*;
use crate::pipeline::AudioRole;

/// Key of `role`'s levels in [`Levels`].
#[must_use]
pub fn role_key(role: AudioRole) -> &'static str {
    match role {
        AudioRole::System => "system",
        AudioRole::Microphone => "microphone",
        // Sources are metered, never the mix; here for completeness.
        AudioRole::Mixed => "mixed",
    }
}

type Track = (AudioRole, Arc<Mutex<LevelHistory>>);

/// The level histories of one capture, by the role of the track.
#[derive(Debug, Default)]
pub struct Meters {
    tracks: Mutex<Vec<Track>>,
}

impl Meters {
    /// Meters the raw audio arriving at `element` as `role`, keeping
    /// `window`. Replaces an earlier meter of the same role, so a rebuilt
    /// pipeline starts with an empty history.
    pub fn attach(&self, element: &gst::Element, role: AudioRole, window: Nanos) {
        let history = Arc::new(Mutex::new(LevelHistory::new(window)));
        {
            let mut tracks = lock(&self.tracks);
            tracks.retain(|(r, _)| *r != role);
            tracks.push((role, Arc::clone(&history)));
        }
        let Some(pad) = element.static_pad("sink") else {
            return;
        };
        pad.add_probe(gst::PadProbeType::BUFFER, move |pad, info| {
            if let Some(buffer) = info.buffer()
                && let Some((start, end)) = running_time(pad, buffer)
                && is_f32le(pad)
                && let Ok(samples) = buffer.map_readable()
            {
                let level = level(peak_f32le(&samples));
                lock(&history).push(start, end, level);
            }
            gst::PadProbeReturn::Ok
        });
    }

    /// The levels from `start` to `now` (running time), both included.
    #[must_use]
    pub fn read(&self, start: Nanos, now: Nanos) -> Levels {
        let (first, end) = (bucket(start), bucket(now) + 1);
        let tracks = lock(&self.tracks)
            .iter()
            .filter_map(|(role, history)| Some((role_key(*role), lock(history).range(first, end)?)))
            .collect();
        Levels { first, tracks }
    }
}

/// Start and end of `buffer` in running time, on the same scale as the
/// packets in the replay buffer (ADR 0004).
fn running_time(pad: &gst::Pad, buffer: &gst::BufferRef) -> Option<(Nanos, Nanos)> {
    let segment = pad.sticky_event::<gst::event::Segment>(0)?;
    let segment = segment.segment().downcast_ref::<gst::ClockTime>()?;
    let start = segment.to_running_time(buffer.pts()?)?;
    let end = start + buffer.duration().unwrap_or(gst::ClockTime::ZERO);
    Some((start.nseconds(), end.nseconds()))
}

/// The encoder and the mixer take 32-bit float; anything else would be
/// misread as noise, so it is not metered.
fn is_f32le(pad: &gst::Pad) -> bool {
    pad.current_caps().is_some_and(|caps| {
        caps.structure(0)
            .is_some_and(|s| s.get::<&str>("format") == Ok("F32LE"))
    })
}

fn lock<T>(m: &Mutex<T>) -> std::sync::MutexGuard<'_, T> {
    m.lock().unwrap_or_else(PoisonError::into_inner)
}
