use std::fmt::Display;

pub const LOOKUP_CANCELLED: &str = "已取消定位";
pub const TOO_MANY_CANDIDATES: &str = "候选过多";
pub const MISSING_IDENTITY: &str = "缺少应用身份，不能仅凭 PID 匹配历史";
#[cfg(windows)]
pub const SESSION_CHANGED: &str = "服务状态已发生变化，请重新定位";
pub const NO_RECENT_TRAFFIC: &str = "最近一小时没有匹配的应用流量";
pub const LOOKUP_FAILED: &str = "无法查询应用历史，请稍后重试";
pub const PAUSED: &str = "快照已暂停";
pub const LOADING: &str = "正在读取连接…";
pub const DISAPPEARED: &str = "连接已消失或进程身份发生变化";
pub const MATCHING: &str = "正在匹配应用…";
pub const HISTORY_PEER: &str = "查看应用与远端历史";
pub const HISTORY_PROTOCOL: &str = "查看应用协议历史";
pub const HISTORY_HINT: &str = "按应用身份和协议查看最近 1 小时；有远端时同时限定地址和端口";
pub const LOCAL_ENDPOINT: &str = "本地地址";
pub const PEER: &str = "远端";
pub const STARTED: &str = "进程启动";
pub const UNKNOWN_START: &str = "无法确认";
pub const PATH: &str = "路径";
pub const NOT_UPDATED: &str = "未更新";
pub const REFRESH_NOW: &str = "立即刷新";
pub const RESUME: &str = "继续";
pub const PAUSE: &str = "暂停";
pub const LISTEN: &str = "监听";
pub const ESTABLISHED: &str = "已建立";
pub const HIDE_UNOWNED: &str = "隐藏无进程归属的连接";
pub const REMOTE_ENDPOINT: &str = "远端地址";
pub const RATE: &str = "速率";
pub const PROTOCOL: &str = "协议";
pub const LOADING_TABLE: &str = "正在读取连接表…";
pub const EMPTY: &str = "没有匹配的连接";
pub const GROUPING_HINT: &str = "← → 折叠或展开 · Enter 查看";
pub const FILTER_HINT: &str = "可组合搜索  pid:1234  :443  tcp";
pub const PLACEHOLDER: &str = "搜索进程、IP、PID 或 :端口";
pub const COLLAPSE: &str = "折叠 · ←";
pub const EXPAND: &str = "展开 · →";

pub fn partial(count: impl Display) -> String {
    format!("快照不完整 · 跳过 {count} 项")
}

pub fn connections(count: impl Display) -> String {
    format!("连接  {count}")
}

pub fn socket_count(count: impl Display) -> String {
    format!("{count} 条")
}

pub fn established_count(count: impl Display) -> String {
    format!("{count} 已建立")
}
