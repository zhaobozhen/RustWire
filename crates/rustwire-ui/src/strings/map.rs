label!(pin, "固定或取消固定此地区", "Pin or unpin this region");
pub fn socket_detail(protocol: &str, remote: &str) -> String {
    format!("{protocol} · {remote}")
}
pub fn socket_tip(name: &str, pid: u32, endpoint: &str, status: &str) -> String {
    format!("{name} · PID {pid}\n{endpoint} · {status}")
}
label!(map, "地图", "Map");
label!(latency_label, "延迟", "Latency");
label!(
    rtt_hint,
    "显示 TCP 往返延迟（RTT）。每条弧线取该地区已测连接的中位数，悬停地区查看各连接。\n绿：低于 80 ms · 黄：80–199 ms · 红：200 ms 起。无读数时留空，不主动探测。",
    "Median TCP round-trip time per region. Hover over a region for individual connections.\nGreen: under 80 ms · Yellow: 80–199 ms · Red: 200 ms or more. No active probes. Missing readings are blank."
);
pub fn latency(us: u32) -> String {
    if us < 1000 {
        "<1 ms".into()
    } else {
        format!("{} ms", (u64::from(us) + 500) / 1000)
    }
}
label!(
    show,
    "在世界地图上查看当前筛选的连接",
    "Show filtered connections on the world map"
);
label!(origin, "设置起点", "Set origin");
label!(reset, "恢复时区参考点", "Reset to time zone");
label!(
    pick,
    "单击地图设置本机起点 · Esc 取消",
    "Click the map to set your origin · Esc to cancel"
);
label!(
    no_origin,
    "未识别时区，请在地图上设置本机起点",
    "Unknown time zone. Set your origin on the map."
);
label!(local_zone, "本机按时区标示", "Time zone origin");
label!(local_manual, "本机起点已自定", "Custom origin");
label!(
    origin_hint,
    "起点仅用于示意。默认采用系统时区的参考坐标，不读取设备位置。手动设置仅在本次窗口有效。",
    "Illustrative only. Uses your time zone, not your location. A custom origin lasts for this window only."
);
label!(estimate, "地区估算", "Estimated region");
label!(day_night, "日照与晨昏线", "Day and night");
label!(
    no_public,
    "当前筛选下没有可定位的公网连接",
    "No public connections to map for this filter"
);
label!(loading, "正在绘制地图…", "Drawing map…");
label!(
    failed,
    "地图加载失败，请返回列表重试",
    "Map failed to load. Return to the list and retry."
);
label!(unknown_rate, "速率未知", "Unknown rate");
label!(partial, "部分速率", "Partial rates");
label!(stale, "等待新快照", "Waiting for snapshot");
label!(
    hint,
    "蓝色流向本机，绿色流向远端。静止的灰线表示无流量或速率未知。悬停预览连接，单击固定，Esc 关闭。",
    "Blue flows in, green flows out. Still gray lines mean idle or unknown. Hover to preview, click to pin, Esc to close."
);
label!(
    layers,
    "晨昏线按 UTC 计算，每分钟更新。位置为离线地区估算，弧线不代表实际网络路径。\nMade with Natural Earth · IP Geolocation by DB-IP (https://db-ip.com)",
    "Daylight updates every minute using UTC. Regions are offline estimates. Arcs do not show actual network routes.\nMade with Natural Earth · IP Geolocation by DB-IP (https://db-ip.com)"
);
pub fn counts(regions: usize, mapped: usize, all: usize) -> String {
    if super::english() {
        format!("{regions} regions · {mapped} / {all} mapped")
    } else {
        format!("{regions} 个地区 · 已定位 {mapped} / {all}")
    }
}
pub fn skipped(lan: usize, loopback: usize, missing: usize, other: usize) -> String {
    if super::english() {
        format!("LAN {lan} · Loopback {loopback} · No peer {missing} · Other {other}")
    } else {
        format!("局域网 {lan} · 本机回环 {loopback} · 无远端 {missing} · 其他未定位 {other}")
    }
}
pub fn country_title(name: &str, count: usize) -> String {
    if super::english() {
        format!("{name} · {count}")
    } else {
        format!("{name} · {count} 条")
    }
}
