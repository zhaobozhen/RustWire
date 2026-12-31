use std::fmt::Display;

pub const LIVE: &str = "实时";
pub const WAITING: &str = "等待采样";
pub const DISCONNECTED: &str = "断开";
pub const RETRY: &str = "重试";
pub const LATEST: &str = "回到最新";
pub const FOLLOW_HINT: &str = "暂停跟随 / 回到最新，后台采集不受影响";
pub const SOURCE: &str = "数据来源";
pub const MAC_SOURCE_HINT: &str = "选择本机记录或导入批次";
pub const WIN_SOURCE_HINT: &str = "切换本机监控和导入历史";
pub const MINIMIZE_TRAY: &str = "收起到系统托盘";
pub const TOGGLE_THEME: &str = "切换浅色与深色";
pub const NO_OBSERVATION: &str = "暂无观测数据";
pub const LOADING_LIBRARY: &str = "正在读取历史库…";
pub const PROCESSING_BACKUP: &str = "正在处理备份…";
pub const HEALTH: &str = "查看本机监控诊断";
pub const DELAYED: &str = "刷新受阻 · 保留上次结果";
pub const LEGACY_RX: &str = "旧版 TCP 接收未归因";
pub const QUERYING: &str = "正在查询…";
pub const ALIGNED: &str = "已对齐到原始时间桶";
pub const NO_LIBRARY: &str = "未载入历史库";
pub const LOCAL_TIME: &str = "本地时间";
pub const LOCAL_ONLY: &str = "仅本机";
pub const OBSERVATION_SETTINGS: &str = "打开观测设置";
pub const LOADING_HISTORY: &str = "正在读取本机历史…";
pub const SINGLE_DROP: &str = "一次请选择一个 GlassWire 备份目录或数据库文件。";
pub const SEARCH: &str = "搜索应用、IP、域名或 :端口";
pub const PREFERENCES_ERROR: &str = "设置未保存，目录不可写";
pub const TOPMOST_ERROR: &str = "置顶失败，请重试";
pub const FOLLOW_OFFLINE: &str = "本机服务未连接，无法跟随最新记录。";

pub fn clear_scope(name: impl Display) -> String {
    format!("{name} · 取消筛选")
}

pub fn bytes(quantity: impl Display) -> String {
    format!("{quantity} 字节")
}

pub fn toggle_curve(summary: impl Display) -> String {
    format!("{summary} · 点击切换曲线")
}

pub fn gaps(count: impl Display) -> String {
    format!("当前缺测 {count} 段")
}

pub fn uptime(time: impl Display) -> String {
    format!("运行 {time}")
}

pub fn written(count: impl Display) -> String {
    format!("写入 {count}")
}

pub fn unsaved(count: impl Display) -> String {
    format!("未写入 {count} 批")
}

pub fn queued(count: impl Display) -> String {
    format!("待写 {count} 批")
}

pub fn dropped(events: impl Display, batches: impl Display) -> String {
    format!("服务累计丢失 {events} 事件 / {batches} 批")
}

pub fn resolution(seconds: impl Display) -> String {
    format!("最粗粒度 {seconds} 秒")
}

pub fn directory_error(error: impl Display) -> String {
    format!("无法打开数据目录：{error}")
}

pub fn query_error(error: impl Display) -> String {
    format!("无法查询：{error}")
}
