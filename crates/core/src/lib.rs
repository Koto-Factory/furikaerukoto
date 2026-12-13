//! Pure logic for furikaerukoto: ring buffer of encoded packets, clip window
//! selection, keyframe alignment, timestamp/sync model, config model and file
//! naming.
//!
//! This crate has no `GStreamer`, no I/O and no `D-Bus`. Everything here is
//! unit-tested.

#![forbid(unsafe_code)]
#![warn(clippy::pedantic)]

pub mod clip;
pub mod config;
pub mod naming;
pub mod packet;
pub mod recorder;
pub mod replay;
pub mod status;
pub mod stream;
pub mod user_dirs;

#[cfg(test)]
mod testutil;
