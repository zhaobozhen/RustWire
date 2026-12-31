#[cfg(windows)]
#[path = "service_win.rs"]
mod imp;

#[cfg(windows)]
fn main() -> anyhow::Result<()> {
    imp::run()
}

#[cfg(not(windows))]
fn main() {}
