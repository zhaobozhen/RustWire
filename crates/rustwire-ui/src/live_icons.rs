#[cfg(windows)]
#[path = "live_icons_win.rs"]
mod imp;
#[cfg(target_os = "macos")]
#[path = "live_icons_macos.rs"]
mod imp;

pub use imp::LiveIcons;
#[cfg(target_os = "macos")]
pub(crate) use imp::app_hint;
