use std::fmt::Display;

pub const INVALID_HISTORY: &str = "服务返回了不匹配的查询结果";
pub const INVALID_DETAIL: &str = "服务返回了不匹配的明细";
pub const INVALID_OVERVIEW: &str = "服务返回的概览无效";
pub const INVALID_COVERAGE: &str = "服务返回的时间范围无效";
pub const STORE_ERROR: &str = "存储异常";
pub const READING_ADAPTERS: &str = "正在读取网卡…";
pub const NO_ADAPTERS: &str = "没有可用网卡";
pub const SAMPLING: &str = "网卡采样中";
pub const NEXT_READING: &str = "等待下一次网卡读数";
pub const LOOPBACK_NAME: &str = "回环";
pub const TUNNEL: &str = "隧道";
pub const ADAPTER: &str = "网络接口";
pub const VIRTUAL_ADAPTER: &str = "虚拟接口";
pub const OTHER_ADAPTER: &str = "其他接口";
pub const NO_HISTORY: &str = "本机监控暂无可用历史";
pub const TITLE: &str = "本机监控";
pub const VIEW: &str = "查看监控";
pub const LEGACY_WARNING: &str = "旧版服务不提供可靠的 TCP 接收端点。未归因的下载只计入总量，不归给具体远端。升级后可记录新连接的远端。";
pub const OFFLINE: &str =
    "离线查看模式：无需系统扩展或采集权限。可导入 GlassWire 静态备份并管理本地批次。";
pub const INSTALL_HINT: &str =
    "网卡可独立查看。按应用持续采集需安装并启动 RustWire 服务，已导入的历史不受影响。";
pub const UNKNOWN_DOWNLOAD: &str = "下载未知";
pub const UNKNOWN_UPLOAD: &str = "上传未知";
pub const ADAPTER_HINT: &str = "网卡与应用流量分开统计";
pub const INTERFACE_TYPE: &str = "类型";
pub const LAST_MINUTE: &str = "最近 60 秒";
pub const PHYSICAL: &str = "物理";
pub const VIRTUAL_OR_TUNNEL: &str = "虚拟 / 隧道";
pub const SWITCH_ADAPTER: &str = "点选网卡切换曲线";
pub const DOWNLOAD_RATE: &str = "下载速率";
pub const UPLOAD_RATE: &str = "上传速率";

pub fn service(version: impl Display, uptime: impl Display) -> String {
    format!("服务 {version} · {uptime}")
}

pub fn windows_stats(written: impl Display, lost: impl Display, dropped: impl Display) -> String {
    format!("累计写入 {written} 条 · ETW 丢失 {lost} · 溢出 {dropped} 批 · 回环另计")
}

pub fn service_stats(written: impl Display) -> String {
    format!("累计写入 {written} 条 · 本机服务")
}

pub fn unsaved(count: impl Display) -> String {
    format!("本次服务运行有 {count} 批未写入，恢复后会在时间轴显示缺测。")
}

pub fn interfaces(count: impl Display) -> String {
    format!("网络接口  {count}")
}
