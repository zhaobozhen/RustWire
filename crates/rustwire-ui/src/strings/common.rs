use std::fmt::Display;

pub const LOCAL: &str = "本机";
pub const ENABLED: &str = "已开启";
pub const DISABLED: &str = "已关闭";
pub const BACK: &str = "返回";
pub const ALL: &str = "全部";
pub const PREVIOUS_PAGE: &str = "上一页";
pub const NEXT_PAGE: &str = "下一页";
pub const REFRESH: &str = "刷新";
pub const READING: &str = "正在读取…";
pub const APPS: &str = "应用";
pub const CANCEL: &str = "取消";
pub const NO_SELECTION_DATA: &str = "所选区间无记录";
pub const DOWNLOAD: &str = "下载";
pub const UPLOAD: &str = "上传";
pub const NO_RECORDS: &str = "无记录";
pub const SNAPSHOT: &str = "连接快照";
pub const NO_PEER: &str = "无远端";
pub const COPY_DETAIL: &str = "复制详情";
pub const COPIED: &str = "已复制";
pub const CLOSE_DETAIL: &str = "关闭详情";
pub const STATUS: &str = "状态";
pub const UNAVAILABLE: &str = "不可用";
pub const UNKNOWN: &str = "未知";
pub const CONNECTIONS: &str = "连接";
pub const TOTAL: &str = "合计";
#[cfg(target_os = "macos")]
pub const OBSERVATION: &str = "实时观测";
pub const LAST_COMMIT: &str = "最近提交";
pub const NOT_INSTALLED: &str = "服务未安装";
pub const SERVICE_STOPPED: &str = "服务已停止";
pub const RESTRICTED: &str = "服务访问受限";
pub const SERVICE_INCOMPATIBLE: &str = "服务协议不兼容";
pub const PROTOCOL_INCOMPATIBLE: &str = "协议不兼容";
pub const SERVICE_DISCONNECTED: &str = "服务未连接";
pub const BACKGROUND_SERVICE: &str = "后台服务";
pub const SAMPLE_PROGRESS: &str = "采样进度";
pub const HISTORY: &str = "历史";
pub const REMOTE: &str = "远端";
pub const ADAPTERS: &str = "网卡";
pub const EVENTS: &str = "事件";
pub const WITHDRAW: &str = "撤销";
pub const RESTORE: &str = "恢复";
pub const QUERY_OUTDATED: &str = "查询已过期";
pub const MONITOR_OFF: &str = "实时观测已停止";
pub const DIAGNOSTICS: &str = "诊断";
pub const SETTINGS: &str = "设置";
pub const TRAFFIC: &str = "流量";
pub const RANGE_TOTAL: &str = "区间合计";
pub const START_TIME: &str = "起始时间";
pub const END_TIME: &str = "结束时间";

pub fn range(start: impl Display, end: impl Display) -> String {
    format!("{start} 至 {end}")
}

pub fn recorded(span: impl Display) -> String {
    format!("有记录 {span}")
}
