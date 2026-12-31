pub const PIN: &str = "固定或取消固定此地区";
pub fn socket_detail(protocol: &str, remote: &str) -> String {
    format!("{protocol} · {remote}")
}
pub fn socket_tip(name: &str, pid: u32, endpoint: &str, status: &str) -> String {
    format!("{name} · PID {pid}\n{endpoint} · {status}")
}
pub const MAP: &str = "地图";
pub const LATENCY: &str = "延迟";
pub const RTT_HINT: &str = "显示 TCP 往返延迟（RTT）。每条弧线取该地区已测连接的中位数，悬停地区查看各连接。\n绿：低于 80 ms · 黄：80–199 ms · 红：200 ms 起。无读数时留空，不主动探测。";
pub fn latency(us: u32) -> String {
    if us < 1000 {
        "<1 ms".into()
    } else {
        format!("{} ms", (u64::from(us) + 500) / 1000)
    }
}
pub const SHOW: &str = "在世界地图上查看当前筛选的连接";
pub const ORIGIN: &str = "设置起点";
pub const RESET: &str = "恢复时区参考点";
pub const PICK: &str = "单击地图设置本机起点 · Esc 取消";
pub const NO_ORIGIN: &str = "未识别时区，请在地图上设置本机起点";
pub const LOCAL_ZONE: &str = "本机按时区标示";
pub const LOCAL_MANUAL: &str = "本机起点已自定";
pub const ORIGIN_HINT: &str =
    "起点仅用于示意。默认采用系统时区的参考坐标，不读取设备位置。手动设置仅在本次窗口有效。";
pub const ESTIMATE: &str = "地区估算";
pub const DAY_NIGHT: &str = "日照与晨昏线";
pub const NO_PUBLIC: &str = "当前筛选下没有可定位的公网连接";
pub const LOADING: &str = "正在绘制地图…";
pub const FAILED: &str = "地图加载失败，请返回列表重试";
pub const UNKNOWN_RATE: &str = "速率未知";
pub const PARTIAL: &str = "部分速率";
pub const STALE: &str = "等待新快照";
pub const HINT: &str = "蓝色流向本机，绿色流向远端。静止的灰线表示无流量或速率未知。悬停预览连接，单击固定，Esc 关闭。";
pub const LAYERS: &str = "晨昏线按 UTC 计算，每分钟更新。位置为离线地区估算，弧线不代表实际网络路径。\nMade with Natural Earth · IP Geolocation by DB-IP (https://db-ip.com)";
pub fn counts(regions: usize, mapped: usize, all: usize) -> String {
    format!("{regions} 个地区 · 已定位 {mapped} / {all}")
}
pub fn skipped(lan: usize, loopback: usize, missing: usize, other: usize) -> String {
    format!("局域网 {lan} · 本机回环 {loopback} · 无远端 {missing} · 其他未定位 {other}")
}
pub fn country_title(name: &str, count: usize) -> String {
    format!("{name} · {count} 条")
}
