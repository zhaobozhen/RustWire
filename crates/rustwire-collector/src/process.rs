pub fn lookup(_pid: u32) -> Option<rustwire_core::Process> {
    None
}

#[derive(Default)]
pub struct AdapterMonitor(());

impl AdapterMonitor {
    pub fn sample(&mut self) -> std::io::Result<Vec<rustwire_core::Interface>> {
        Err(std::io::Error::new(
            std::io::ErrorKind::Unsupported,
            "当前平台不支持网卡采样",
        ))
    }
}
