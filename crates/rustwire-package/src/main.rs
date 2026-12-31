#[cfg(windows)]
#[path = "package_win.rs"]
mod imp;

#[cfg(windows)]
fn main() -> anyhow::Result<()> {
    imp::run()
}

#[cfg(target_os = "macos")]
mod macos_package;

#[cfg(target_os = "macos")]
fn main() -> anyhow::Result<()> {
    macos_package::run()
}

#[cfg(not(any(windows, target_os = "macos")))]
fn main() {}
