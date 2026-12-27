//! Pure logic for furikaerukoto: ring buffer of encoded packets, clip window
//! selection, keyframe alignment, timestamp/sync model, config model, file
//! naming and MP4 metadata.
//!
//! This crate has no `GStreamer` and no `D-Bus`. Only `locations` touches the
//! file system and the environment: it reads `config.toml` and
//! `user-dirs.dirs` (`mp4` reads from any `Read + Seek` the caller passes in).
//! Everything here is unit-tested.

#![forbid(unsafe_code)]
#![warn(clippy::pedantic)]

pub mod audio_plan;
pub mod autostart;
pub mod clip;
pub mod config;
pub mod config_edit;
pub mod keyframes;
pub mod levels;
pub mod lifecycle;
pub mod locations;
pub mod mp4;
pub mod naming;
pub mod packet;
pub mod recorder;
pub mod replay;
pub mod source;
pub mod status;
pub mod stream;
pub mod user_dirs;
pub mod wake_phrase;

#[cfg(test)]
mod testutil;
