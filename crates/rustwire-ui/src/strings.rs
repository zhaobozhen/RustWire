//! Desktop display text. Keep commands, storage values and protocol identifiers outside this module.
//! Static labels are borrowed. Formatters take explicit arguments and use checked Rust formatting.

use std::sync::atomic::{AtomicBool, Ordering};

// RustWire has one desktop locale per process. Background tasks and the
// native tray callbacks read the same setting without touching GPUI.
static ENGLISH: AtomicBool = AtomicBool::new(false);
pub fn english() -> bool {
    ENGLISH.load(Ordering::Relaxed)
}
pub fn set_english(value: bool) {
    ENGLISH.store(value, Ordering::Relaxed);
    gpui_component::set_locale(if value { "en" } else { "zh-CN" });
}
pub fn choose<'a>(zh: &'a str, en: &'a str) -> &'a str {
    if english() { en } else { zh }
}
macro_rules! label {
    ($name:ident,$zh:literal,$en:literal $(,)?) => {
        pub fn $name() -> &'static str {
            super::choose($zh, $en)
        }
    };
}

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

// Only translate RustWire-owned metadata at the display boundary. Do not
// change persisted values, comparison keys, IPs, DNS names or file paths.
pub fn metadata(value: &str) -> &str {
    if !english() {
        return value;
    }
    match value {
        "未记录" => "Not recorded",
        "未知端点" => "Unknown endpoint",
        "未知应用" => "Unknown app",
        "无所属进程" => "No owner",
        "未识别进程" => "Unidentified process",
        "远端未知" => "Unknown peer",
        "应用未知" => "Unknown app",
        "未归因的 TCP 接收" => "Unattributed TCP download",
        "0.2.0 旧记录，不推断远端" => "Legacy record · Peer not inferred",
        "暂停或服务中断" => "Paused or disconnected",
        "存储写入失败" => "Write failed",
        "队列溢出" => "Queue overflow",
        "睡眠或时间变化" => "Sleep or clock change",
        "ETW 丢事件" => "Lost ETW events",
        "无记录" => "No data",
        "部分记录" => "Partial data",
        "无可比快照" => "No comparable snapshots",
        "服务未连接" => "Service offline",
        "需要服务权限" => "Service access required",
        "ETW 会话已满" => "ETW session limit",
        "备份" => "Backup",
        "服务回退点" => "Service rollback point",
        "版本升级" => "upgrade",
        "版本回退" => "rollback",
        "清理" => "Clear",
        "恢复" => "Restore",
        "删除备份" => "Delete backup",
        "备份完成" => "Backup complete",
        "清理完成" => "Cleared",
        "恢复完成" => "Restored",
        "删除备份完成" => "Backup deleted",
        "校验和复制数据" => "Verifying and copying data",
        "正在提交" => "Saving",
        "等待写入线程" => "Waiting for writer",
        "任务已取消" => "Cancelled",
        "操作未完成，请检查可用空间、完整性或备份数量（上限 12）" => {
            "Check disk space, integrity and backup limit (12)."
        }
        _ => value,
    }
}
pub fn details(value: &str) -> String {
    if english() {
        metadata(value).replace(" · 系统 DNS ", " · System DNS ")
    } else {
        value.to_owned()
    }
}
