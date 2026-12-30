//! One audio track's part of the pipeline, kept from affecting video
//! (ADR 0021).
//!
//! Each track is a bin of its own with a locked state: the pipeline never
//! changes it, so a source that fails or blocks (`pipewiresrc` waits up to
//! 30 s for a link) has no part in starting or stopping video. The branch
//! starts on its own thread once video plays, on the pipeline's clock and
//! base time, so its timestamps are comparable (ADR 0002, 0004).
//!
//! Mixed tracks (ADR 0020) are the same idea twice: the mixer with its
//! encoder is one branch, and each source that feeds it another, so a source
//! still costs only itself.

use std::sync::{Arc, Mutex, OnceLock, PoisonError, Weak};
use std::time::Duration;

use furikaerukoto_core::log_line;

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

/// An audio track of a running pipeline, or a source or the mixer of a
/// mixed one.
#[derive(Debug)]
pub(crate) struct AudioBranch {
    bin: gst::Element,
    role: AudioRole,
    inner: Mutex<Inner>,
    /// For a mixer: the sources that feed it.
    sources: OnceLock<Vec<Weak<AudioBranch>>>,
    /// For a source of a mix: its mixer.
    mixer: OnceLock<Weak<AudioBranch>>,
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
            sources: OnceLock::new(),
            mixer: OnceLock::new(),
        })
    }

    /// Makes `self` the mixer that `sources` feed. It starts them, and ends
    /// with the last of them.
    pub fn mix(self: &Arc<Self>, sources: &[Arc<Self>]) {
        for source in sources {
            let _ = source.mixer.set(Arc::downgrade(self));
        }
        let _ = self
            .sources
            .set(sources.iter().map(Arc::downgrade).collect());
    }

    fn sources(&self) -> impl Iterator<Item = Arc<Self>> {
        self.sources
            .get()
            .into_iter()
            .flatten()
            .filter_map(Weak::upgrade)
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
    ///
    /// The source of a mix is started by its mixer, once that runs: a mixer
    /// that isn't running yet would refuse the source's data for good.
    pub fn start(self: &Arc<Self>, pipeline: &gst::Pipeline) {
        if self.mixer.get().is_none() {
            self.start_now(pipeline);
        }
    }

    fn start_now(self: &Arc<Self>, pipeline: &gst::Pipeline) {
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
            } else {
                branch.sources().for_each(|s| s.start_now(&pipeline));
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
            AudioRole::Mixed => "the mixed audio track",
        };
        log_line!("furikaerukoto: {track} failed, recording goes on without it: {reason}");
        if was == Phase::Started {
            // A streaming thread can't stop itself. Stopping matters: it
            // lets go of the device.
            let bin = self.bin.clone();
            std::thread::spawn(move || bin.set_state(gst::State::Null));
        }
        // Without sources the mixer would record silence for ever.
        if let Some(mixer) = self.mixer.get().and_then(Weak::upgrade)
            && !mixer.sources().any(|s| s.is_live())
        {
            mixer.fail("none of its sources is left");
        }
    }

    /// Stops `branches` and takes them out of `pipeline`, which must happen
    /// before the pipeline stops: that would wait for a branch whose start
    /// hangs, locked state or not. Such a start is not waited for; it cleans
    /// up when it returns.
    pub fn stop_all(branches: &[Arc<Self>], pipeline: &gst::Pipeline) {
        // All of them first: taking one out cuts its link to the mixer, which
        // must not count as a failure of the other.
        let was: Vec<_> = branches
            .iter()
            .map(|b| std::mem::replace(&mut b.lock().phase, Phase::Stopped))
            .collect();
        for branch in branches {
            let _ = pipeline.remove(&branch.bin);
        }
        for (branch, was) in branches.iter().zip(was) {
            if was == Phase::Started {
                let _ = branch.bin.set_state(gst::State::Null);
            }
        }
    }

    fn lock(&self) -> std::sync::MutexGuard<'_, Inner> {
        self.inner.lock().unwrap_or_else(PoisonError::into_inner)
    }
}
