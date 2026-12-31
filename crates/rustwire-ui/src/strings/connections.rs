use std::fmt::Display;

label!(lookup_cancelled, "已取消定位", "Lookup cancelled");
label!(too_many_candidates, "候选过多", "Too many matches");
label!(
    missing_identity,
    "缺少应用身份，不能仅凭 PID 匹配历史",
    "Cannot match history by PID alone. App identity is missing."
);
#[cfg(windows)]
label!(
    session_changed,
    "服务状态已发生变化，请重新定位",
    "Service changed. Retry the lookup."
);
label!(
    no_recent_traffic,
    "最近一小时没有匹配的应用流量",
    "No matching app traffic in the past hour"
);
label!(
    lookup_failed,
    "无法查询应用历史，请稍后重试",
    "Could not read app history. Try again later."
);
label!(paused, "快照已暂停", "Snapshot paused");
label!(loading, "正在读取连接…", "Reading connections…");
label!(
    disappeared,
    "连接已消失或进程身份发生变化",
    "Connection closed or process identity changed"
);
label!(matching, "正在匹配应用…", "Matching app…");
label!(history_peer, "查看应用与远端历史", "App and host history");
label!(history_protocol, "查看应用协议历史", "App protocol history");
label!(
    history_hint,
    "按应用身份和协议查看最近 1 小时；有远端时同时限定地址和端口",
    "Last hour by app and protocol. Includes remote IP and port when known."
);
label!(local_endpoint, "本地地址", "Local address");
label!(peer, "远端", "Peer");
label!(started, "进程启动", "Process started");
label!(unknown_start, "无法确认", "Unverified");
label!(path, "路径", "Path");
label!(not_updated, "未更新", "Stale");
label!(refresh_now, "立即刷新", "Refresh now");
label!(resume, "继续", "Resume");
label!(pause, "暂停", "Pause");
label!(listen, "监听", "Listening");
label!(established, "已建立", "Established");
label!(
    hide_unowned,
    "隐藏无进程归属的连接",
    "Hide connections with no owner"
);
label!(remote_endpoint, "远端地址", "Remote address");
label!(rate, "速率", "Rate");
label!(protocol, "协议", "Protocol");
label!(loading_table, "正在读取连接表…", "Loading connections…");
label!(empty, "没有匹配的连接", "No matching connections");
label!(
    grouping_hint,
    "← → 折叠或展开 · Enter 查看",
    "← → Collapse or expand · Enter for details"
);
label!(
    filter_hint,
    "可组合搜索  pid:1234  :443  tcp",
    "Combine filters: pid:1234  :443  tcp"
);
label!(
    placeholder,
    "搜索进程、IP、PID 或 :端口",
    "Search processes, IPs, PIDs or :port"
);
label!(collapse, "折叠 · ←", "Collapse · ←");
label!(expand, "展开 · →", "Expand · →");

pub fn partial(count: impl Display) -> String {
    if super::english() {
        format!("Partial snapshot · {count} skipped")
    } else {
        format!("快照不完整 · 跳过 {count} 项")
    }
}

pub fn connections(count: impl Display) -> String {
    if super::english() {
        format!("Connections  {count}")
    } else {
        format!("连接  {count}")
    }
}

pub fn socket_count(count: impl Display) -> String {
    if super::english() {
        format!("{count}")
    } else {
        format!("{count} 条")
    }
}

pub fn established_count(count: impl Display) -> String {
    if super::english() {
        format!("{count} established")
    } else {
        format!("{count} 已建立")
    }
}

pub fn status(raw: &'static str) -> &'static str {
    if !super::english() {
        return raw;
    }
    match raw {
        "UDP 端点" => "UDP endpoint",
        "已关闭" => "Closed",
        "监听" => listen(),
        "已建立" => established(),
        "删除中" => "Deleting",
        "未知" => "Unknown",
        _ => raw,
    }
}
