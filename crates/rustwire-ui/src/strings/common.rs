use std::fmt::Display;

label!(local, "本机", "This device");
label!(enabled, "已开启", "On");
label!(disabled, "已关闭", "Off");
label!(back, "返回", "Back");
label!(all, "全部", "All");
label!(previous_page, "上一页", "Previous page");
label!(next_page, "下一页", "Next page");
label!(refresh, "刷新", "Refresh");
label!(reading, "正在读取…", "Loading…");
label!(apps, "应用", "Apps");
label!(cancel, "取消", "Cancel");
label!(no_selection_data, "所选区间无记录", "No data in this range");
label!(download, "下载", "Download");
label!(upload, "上传", "Upload");
label!(no_records, "无记录", "No data");
label!(snapshot, "连接快照", "Socket snapshot");
label!(no_peer, "无远端", "No peer");
label!(copy_detail, "复制详情", "Copy details");
label!(copied, "已复制", "Copied");
label!(close_detail, "关闭详情", "Close details");
label!(status, "状态", "Status");
label!(unavailable, "不可用", "Unavailable");
label!(unknown, "未知", "Unknown");
label!(connections, "连接", "Connections");
label!(total, "合计", "Total");
#[cfg(target_os = "macos")]
label!(observation, "实时观测", "Live monitor");
label!(last_commit, "最近提交", "Last commit");
label!(not_installed, "服务未安装", "Service not installed");
#[cfg(windows)]
pub fn is_not_installed(value: &str) -> bool {
    matches!(value, "服务未安装" | "Service not installed")
}
label!(service_stopped, "服务已停止", "Service stopped");
label!(restricted, "服务访问受限", "Service access denied");
label!(
    service_incompatible,
    "服务协议不兼容",
    "Incompatible service"
);
label!(protocol_incompatible, "协议不兼容", "Incompatible protocol");
label!(service_disconnected, "服务未连接", "Service offline");
label!(background_service, "后台服务", "Background service");
label!(sample_progress, "采样进度", "Sampling");
label!(history, "历史", "History");
label!(remote, "远端", "Hosts");
label!(adapters, "网卡", "Adapters");
label!(events, "事件", "Events");
label!(withdraw, "撤销", "Remove");
label!(restore, "恢复", "Restore");
label!(query_outdated, "查询已过期", "Query expired");
label!(monitor_off, "实时观测已停止", "Monitoring stopped");
label!(diagnostics, "诊断", "Diagnostics");
label!(settings, "设置", "Settings");
label!(traffic, "流量", "Traffic");
label!(range_total, "区间合计", "Range total");
label!(start_time, "起始时间", "Start time");
label!(end_time, "结束时间", "End time");

pub fn range(start: impl Display, end: impl Display) -> String {
    if super::english() {
        format!("{start} to {end}")
    } else {
        format!("{start} 至 {end}")
    }
}

pub fn recorded(span: impl Display) -> String {
    if super::english() {
        format!("{span} recorded")
    } else {
        format!("有记录 {span}")
    }
}
