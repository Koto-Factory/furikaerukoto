//! One audio track's part of the pipeline, kept from affecting video
//! (ADR 0021).
//!
//! Each track is a bin of its own with a locked state: the pipeline never
//! changes it, so a source that fails or blocks (`pipewiresrc` waits up to
//! 30 s for a link) has no part in starting or stopping video. The branch
//! starts on its own thread once video plays, on the pipeline's clock and
//! base time, so its timestamps are comparable (ADR 0002, 0004).

use std::sync::{Arc, Mutex, PoisonError};
use std::time::Duration;

use crate::gst;
use crate::gst::prelude::*;
use crate::pipeline::AudioRole;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Phase {
    /// Built; a start may be running.
    Starting,
    /// The start returned.
    Started,
    /// Failed or stopped, for good.
    Stopped,
}

#[derive(Debug)]
struct Inner {
    phase: Phase,
    /// Why the track failed; `None` if it was only stopped.
    failure: Option<String>,
}

/// An audio track of a running pipeline.
#[derive(Debug)]
pub(crate) struct AudioBranch {
    bin: gst::Element,
    role: AudioRole,
    inner: Mutex<Inner>,
}

impl AudioBranch {
    /// Takes over `bin` of a pipeline that has not started yet.
    pub fn new(bin: gst::Element, role: AudioRole) -> Arc<Self> {
        bin.set_locked_state(true);
        Arc::new(Self {
            bin,
            role,
            inner: Mutex::new(Inner {
                phase: Phase::Starting,
                failure: None,
            }),
        })
    }

    pub fn role(&self) -> AudioRole {
        self.role
    }

    /// Whether `object` is part of this branch.
    pub fn contains(&self, object: &gst::Object) -> bool {
        object == self.bin.upcast_ref::<gst::Object>() || object.has_as_ancestor(&self.bin)
    }

    /// Whether the track still records. Nothing it delivers after that
    /// belongs in the buffer.
    pub fn is_live(&self) -> bool {
        self.lock().phase != Phase::Stopped
    }

    /// Why the track failed, if it did.
    pub fn failure(&self) -> Option<String> {
        self.lock().failure.clone()
    }

    /// Starts the branch in the background, once `pipeline` plays. Not
    /// earlier: on its way to PLAYING the pipeline looks at its children
    /// again, and one that fails or hangs would fail or hang it too, locked
    /// state or not.
    pub fn start(self: &Arc<Self>, pipeline: &gst::Pipeline) {
        let branch = Arc::clone(self);
        let pipeline = pipeline.clone();
        std::thread::spawn(move || {
            while pipeline.state(gst::ClockTime::from_mseconds(200)).1 != gst::State::Playing {
                if !branch.is_live() {
                    return;
                }
                // Returns at once if the pipeline failed.
                std::thread::sleep(Duration::from_millis(10));
            }
            if let Some(base) = pipeline.base_time() {
                branch.bin.set_base_time(base);
            }
            drop(pipeline);
            let result = branch.bin.set_state(gst::State::Playing);
            let stopped = {
                let mut inner = branch.lock();
                let stopped = inner.phase == Phase::Stopped;
                if !stopped {
                    inner.phase = Phase::Started;
                }
                stopped
            };
            if stopped {
                // Failed or stopped meanwhile, which left this to us.
                let _ = branch.bin.set_state(gst::State::Null);
            } else if let Err(e) = result {
                branch.fail(&e.to_string());
            }
        });
    }

    /// Ends the track because of `reason`; logs it. Only the first failure
    /// counts. Safe to call from the branch's own streaming threads.
    pub fn fail(self: &Arc<Self>, reason: &str) {
        let was = {
            let mut inner = self.lock();
            if inner.phase == Phase::Stopped {
                return;
            }
            inner.failure = Some(reason.to_owned());
            std::mem::replace(&mut inner.phase, Phase::Stopped)
        };
        let track = match self.role {
            AudioRole::System => "system audio",
            AudioRole::Microphone => "the microphone",
        };
        eprintln!("furikaerukoto: {track} failed, recording goes on without it: {reason}");
        if was == Phase::Started {
            // A streaming thread can't stop itself. Stopping matters: it
            // lets go of the device.
            let bin = self.bin.clone();
            std::thread::spawn(move || bin.set_state(gst::State::Null));
        }
    }

    /// Stops the branch and takes it out of `pipeline`, which must happen
    /// before the pipeline stops: that would wait for a branch whose start
    /// hangs, locked state or not. Such a start is not waited for; it cleans
    /// up when it returns.
    pub fn stop(&self, pipeline: &gst::Pipeline) {
        let _ = pipeline.remove(&self.bin);
        let was = std::mem::replace(&mut self.lock().phase, Phase::Stopped);
        if was == Phase::Started {
            let _ = self.bin.set_state(gst::State::Null);
        }
    }

    fn lock(&self) -> std::sync::MutexGuard<'_, Inner> {
        self.inner.lock().unwrap_or_else(PoisonError::into_inner)
    }
}
