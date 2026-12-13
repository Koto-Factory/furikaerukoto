//! Replay daemon library: the parts of the daemon with I/O that are tested
//! without a session bus or portal.

#![forbid(unsafe_code)]
#![warn(clippy::pedantic)]

pub mod clip_files;
