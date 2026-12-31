use std::fmt::Display;

label!(missing, "未提供", "Not reported");
label!(desktop, "桌面端", "Desktop");
#[cfg(target_os = "macos")]
label!(no_adapters, "网卡读数不可用", "No adapter data");
#[cfg(target_os = "macos")]
label!(waiting, "等待采样", "Waiting");
label!(write_error, "写入异常", "Write error");
label!(started, "启动时间", "Started");
label!(attribution, "进程归因", "Attribution");
label!(
    events_and_snapshot,
    "进程事件与系统快照",
    "Process events and snapshots"
);
label!(
    snapshot_only,
    "系统快照；短时进程可能无法归因",
    "Snapshots only. Short-lived processes may be missed."
);
label!(dns_candidates, "DNS 候选", "DNS candidates");
label!(available, "系统事件可用", "System events available");
label!(
    legacy_unsupported,
    "旧版服务不支持",
    "Unsupported by older service"
);
label!(unavailable, "当前不可用", "Unavailable");
label!(queue, "写入队列", "Write queue");
label!(loss, "本次丢失", "Loss this session");
label!(
    privacy,
    "仅含本机状态，不含应用名、端点或路径",
    "Device status only. No app names, endpoints or paths."
);
label!(copy, "复制摘要", "Copy summary");
label!(copied, "诊断摘要已复制", "Diagnostics copied");

pub fn counts(generation: impl Display, rows: impl Display) -> String {
    if super::english() {
        format!("Sample {generation} · {rows} rows saved")
    } else {
        format!("第 {generation} 次 · 已写入 {rows} 条")
    }
}

pub fn queue_depth(pending: impl Display, unsaved: impl Display) -> String {
    if super::english() {
        format!("Pending {pending} · Unsaved {unsaved}")
    } else {
        format!("待写 {pending} · 未写入 {unsaved}")
    }
}

pub fn drops(etw: impl Display, batches: impl Display) -> String {
    if super::english() {
        format!("ETW: {etw} events · Queue: {batches} batches dropped")
    } else {
        format!("ETW {etw} 个事件 · 队列溢出 {batches} 批")
    }
}
