//! The command line front end of Java2Horizon.
//!
//! - [`report`]: the JSON report `analyze` writes.
//! - [`pipeline`]: the analysis stages, with a cache and with resume.
//! - [`render`]: what `inspect` prints.
//! - [`cli`]: argument parsing and the process exit code.

pub mod cli;
pub mod pipeline;
pub mod render;
pub mod report;
