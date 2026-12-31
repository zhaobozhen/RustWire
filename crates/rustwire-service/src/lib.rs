//! Platform-specific acquisition and single-writer engines.
#[cfg(windows)]
pub mod engine;
#[cfg(windows)]
mod queue;
#[cfg(target_os = "macos")]
pub mod recording;
