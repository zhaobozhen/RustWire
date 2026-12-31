//! Desktop display text. Keep commands, storage values and protocol identifiers outside this module.
//! Static labels are borrowed. Formatters take explicit arguments and use checked Rust formatting.

pub mod alerts;
pub mod app;
pub mod calendar;
pub mod chart;
pub mod common;
pub mod connections;
pub mod diagnostics;
pub mod hosts;
pub mod legacy;
pub mod library;
#[cfg(target_os = "macos")]
pub mod macos;
pub mod management;
pub mod map;
#[cfg(target_os = "macos")]
pub mod menu;
pub mod monitor;
pub mod settings;
pub mod shell;
pub mod table;
pub mod time;
#[cfg(windows)]
pub mod windows;
