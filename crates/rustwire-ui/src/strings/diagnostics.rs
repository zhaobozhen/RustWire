use std::fmt::Display;

pub const MISSING: &str = "未提供";
pub const DESKTOP: &str = "桌面端";
#[cfg(target_os = "macos")]
pub const NO_ADAPTERS: &str = "网卡读数不可用";
#[cfg(target_os = "macos")]
pub const WAITING: &str = "等待采样";
pub const WRITE_ERROR: &str = "写入异常";
pub const STARTED: &str = "启动时间";
pub const ATTRIBUTION: &str = "进程归因";
pub const EVENTS_AND_SNAPSHOT: &str = "进程事件与系统快照";
pub const SNAPSHOT_ONLY: &str = "系统快照；短时进程可能无法归因";
pub const DNS_CANDIDATES: &str = "DNS 候选";
pub const AVAILABLE: &str = "系统事件可用";
pub const LEGACY_UNSUPPORTED: &str = "旧版服务不支持";
pub const UNAVAILABLE: &str = "当前不可用";
pub const QUEUE: &str = "写入队列";
pub const LOSS: &str = "本次丢失";
pub const PRIVACY: &str = "仅含本机状态，不含应用名、端点或路径";
pub const COPY: &str = "复制摘要";
pub const COPIED: &str = "诊断摘要已复制";

pub fn counts(generation: impl Display, rows: impl Display) -> String {
    format!("第 {generation} 次 · 已写入 {rows} 条")
}

pub fn queue_depth(pending: impl Display, unsaved: impl Display) -> String {
    format!("待写 {pending} · 未写入 {unsaved}")
}

pub fn drops(etw: impl Display, batches: impl Display) -> String {
    format!("ETW {etw} 个事件 · 队列溢出 {batches} 批")
}
