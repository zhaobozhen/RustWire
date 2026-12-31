use std::fmt::Display;

label!(
    invalid_history,
    "服务返回了不匹配的查询结果",
    "Unexpected service query result"
);
label!(
    invalid_detail,
    "服务返回了不匹配的明细",
    "Unexpected service details"
);
label!(
    invalid_overview,
    "服务返回的概览无效",
    "Invalid service overview"
);
label!(
    invalid_coverage,
    "服务返回的时间范围无效",
    "Invalid service time range"
);
label!(store_error, "存储异常", "Storage error");
label!(reading_adapters, "正在读取网卡…", "Loading adapters…");
label!(no_adapters, "没有可用网卡", "No adapters available");
label!(sampling, "网卡采样中", "Sampling adapters");
label!(
    next_reading,
    "等待下一次网卡读数",
    "Waiting for next reading"
);
label!(loopback_name, "回环", "Loopback");
label!(tunnel, "隧道", "Tunnel");
label!(adapter, "网络接口", "Network adapter");
label!(virtual_adapter, "虚拟接口", "Virtual adapter");
label!(other_adapter, "其他接口", "Other adapter");
label!(title, "本机监控", "Local monitoring");
label!(view, "查看监控", "View monitor");
label!(
    legacy_warning,
    "旧版服务不提供可靠的 TCP 接收端点。未归因的下载只计入总量，不归给具体远端。升级后可记录新连接的远端。",
    "Older services cannot identify TCP download peers. Downloads count toward totals only. Update to identify peers for new connections."
);
label!(
    offline,
    "无需系统扩展或采集权限即可查看已有历史。",
    "No extension or capture permission needed to view existing history."
);
label!(
    install_hint,
    "网卡可独立查看。按应用持续采集需安装并启动 RustWire 服务，已导入的历史不受影响。",
    "Adapters work independently. Install and start the service for app capture. Imported history is unaffected."
);
label!(unknown_download, "下载未知", "Download unknown");
label!(unknown_upload, "上传未知", "Upload unknown");
label!(
    adapter_hint,
    "网卡与应用流量分开统计",
    "Adapter and app traffic are counted separately"
);
label!(interface_type, "类型", "Type");
label!(last_minute, "最近 60 秒", "Last 60 seconds");
label!(physical, "物理", "Physical");
label!(virtual_or_tunnel, "虚拟 / 隧道", "Virtual / Tunnel");
label!(
    switch_adapter,
    "点选网卡切换曲线",
    "Select an adapter to change the chart"
);
label!(download_rate, "下载速率", "Download");
label!(upload_rate, "上传速率", "Upload");

pub fn service(version: impl Display, uptime: impl Display) -> String {
    if super::english() {
        format!("Service {version} · {uptime}")
    } else {
        format!("服务 {version} · {uptime}")
    }
}

pub fn windows_stats(written: impl Display, lost: impl Display, dropped: impl Display) -> String {
    if super::english() {
        format!(
            "{written} saved · {lost} ETW events lost · {dropped} batches dropped · Loopback counted separately"
        )
    } else {
        format!("累计写入 {written} 条 · ETW 丢失 {lost} · 溢出 {dropped} 批 · 回环另计")
    }
}

pub fn service_stats(written: impl Display) -> String {
    if super::english() {
        format!("{written} saved · Local service")
    } else {
        format!("累计写入 {written} 条 · 本机服务")
    }
}

pub fn unsaved(count: impl Display) -> String {
    if super::english() {
        format!("{count} batches not saved this session. Gaps appear after recovery.")
    } else {
        format!("本次服务运行有 {count} 批未写入，恢复后会在时间轴显示缺测。")
    }
}

pub fn interfaces(count: impl Display) -> String {
    if super::english() {
        format!("Adapters  {count}")
    } else {
        format!("网络接口  {count}")
    }
}

pub fn capture_state(state: &rustwire_core::CaptureState) -> String {
    use rustwire_core::CaptureState::*;
    if !super::english() {
        return state.description();
    }
    match state {
        Active => "Capturing".into(),
        MissingPrivilege => "Service access required".into(),
        SessionLimit => "ETW session limit".into(),
        Disconnected => "Service offline".into(),
        Failure(code) => format!("ETW unavailable ({code})"),
    }
}
