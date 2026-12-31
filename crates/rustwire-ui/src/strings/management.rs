use std::fmt::Display;

pub const EXTENSION: &str = "输出文件类型不正确";
pub const EXISTS: &str = "目标已存在，不会覆盖";
pub const NO_TARGET_DIR: &str = "目标目录不存在";
pub const START_UTC: &str = "起始 UTC 秒";
pub const END_UTC: &str = "结束 UTC 秒（不含）";
pub const SOURCE: &str = "来源";
pub const DIMENSION: &str = "维度";
pub const NAME: &str = "名称";
pub const APP_ID: &str = "应用 ID";
pub const DETAIL: &str = "详情";
pub const RX_BYTES: &str = "下载字节";
pub const TX_BYTES: &str = "上传字节";
// Keep the existing CSV dimension stable when a navigation label changes.
pub const CSV_HOSTS: &str = "主机";
pub const CANCELLED: &str = "导出已取消";
pub const CHANGED: &str = "导出期间数据已变化，请暂停跟随后重试";
pub const ROW_COUNT: &str = "清单行数不一致";
pub const INVALID: &str = "校验未通过";
pub const BATCH_INVALID: &str = "批次校验失败";
pub const CHOOSE_RANGE: &str = "请先选择有记录的区间";
pub const COPY_SAVED: &str = "历史副本已保存并重新校验";
pub const CHECKING_COPY: &str = "正在校验历史副本";
pub const WITHDRAWN: &str = "该批次已撤销，请从列表恢复";
pub const RESTORED: &str = "历史库已恢复";
pub const RANGE_CHANGED: &str = "选区已变化，请重新确认本机记录范围。";
pub const INCOMPATIBLE: &str = "服务响应不兼容";
pub const TITLE: &str = "数据管理";
pub const LEGACY: &str = "当前服务仅支持查询；升级服务后可管理本机快照。";
pub const START_SERVICE: &str = "启动新版服务后可管理本机快照。";
pub const BACKUP_PROMPT: &str = "为本机采集库创建独立快照。";
pub const SWITCH_PROMPT: &str =
    "切换到这份快照？当前数据将作为另一份快照保留，不会与恢复数据相加。";
pub const REMOVE_PROMPT: &str = "永久删除这份备份？此操作不能撤销，不影响当前采集库。";
pub const BACKUP: &str = "备份本机库";
pub const CLEAN: &str = "清理所选区间";
pub const DESCRIPTION: &str =
    "本机快照由服务保存在受保护目录。清理只移除完整时间桶；切换前自动保留原库。";
pub const MANUAL_BACKUP: &str = "手动备份";
pub const REMOVE: &str = "移除备份";
pub const WORKING: &str = "正在处理文件…";

pub fn exported(count: impl Display) -> String {
    format!("已导出 {count} 项")
}

pub fn export_failed(error: impl Display) -> String {
    format!("导出未完成：{error}")
}

pub fn backup_failed(error: impl Display) -> String {
    format!("备份未完成：{error}")
}

pub fn recovery_failed(error: impl Display) -> String {
    format!("未恢复：{error}")
}

pub fn clean_prompt(start: impl Display, end: impl Display) -> String {
    format!("清理 {start} 至 {end} 的完整时间桶？会保留清理前的快照，不影响 GlassWire。")
}

pub fn confirm(action: impl Display) -> String {
    format!("确认{action}")
}

pub fn before(reason: impl Display) -> String {
    format!("{reason}前")
}
