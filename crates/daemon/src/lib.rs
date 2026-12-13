//! Replay daemon library: the parts of the daemon that are testable without
//! a session bus, portal or pipeline.

#![forbid(unsafe_code)]
#![warn(clippy::pedantic)]

pub mod clip_files;
pub mod config;
