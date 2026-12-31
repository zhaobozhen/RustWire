use std::fmt::Display;

pub const CHOOSE_DIRECTORY: &str = "选择 GlassWire 备份目录";
pub const CHOOSE_DATABASE: &str = "选择 GlassWire 数据库";
pub const CHECKING: &str = "正在核对文件和流量分片";
pub const WITHDRAWN: &str = "这批记录已撤销，请在下方的导入记录中选择恢复。";
pub const WRITING: &str = "正在写入历史库并核对字节数";
pub const UNAVAILABLE: &str = "无法访问数据目录";
pub const VERIFIED: &str = "已核对流量";
pub const PAUSED: &str = "导入已暂停，未发布不完整的记录。重新选择同一备份即可续传。";
pub const RESTORED: &str = "已恢复当前批次。";
pub const WITHDRAWN_DONE: &str = "已撤销当前批次，文件保留在本地，可随时恢复。";
pub const PREVIEW: &str = "导入预览";
pub const RANGE: &str = "时间范围";
pub const SHARDS: &str = "统计分片";
pub const DEDUPLICATED: &str = "去重后";
pub const OVERLAP: &str = "重叠窗口";
pub const FILES: &str = "文件检查";
pub const NO_MANIFEST: &str = "无校验清单";
pub const SPACE: &str = "空间估算";
pub const SINGLE_PART: &str = "单个统计分片不含应用名称或域名映射。";
pub const VERIFY_OPEN: &str = "校验已有导入";
pub const CONFIRM_IMPORT: &str = "确认导入";
pub const STOPPING: &str = "正在停止…";
pub const DISMISS: &str = "关闭提示";
pub const CONFIRM_WITHDRAW: &str = "确认撤销";
pub const KEEP: &str = "保留";
pub const IMPORT: &str = "导入 GlassWire 历史";
pub const GLASSWIRE: &str = "导入历史数据";
pub const CHOOSE_FOLDER: &str = "选择备份目录";
pub const CHOOSE_FILE: &str = "选择数据库文件";
pub const DROP_HINT: &str = "也可拖入单个统计分片或 RustWire .sqlite 副本";
pub const SOURCE_HINT: &str =
    "选择或拖入含 glasswire.db 和 stats 的静态备份。导入后自动补充历史，重叠时段以本机记录为准。";
pub const LOCAL_LIBRARY: &str = "导入记录";
pub const RELOAD_BATCHES: &str = "刷新批次";
pub const EMPTY_LIBRARY: &str = "暂无已导入的记录";
pub const SAVE_COPY: &str = "保存独立历史副本";
pub const COPY_DIRECTORY: &str = "复制数据目录";
pub const APPEARANCE: &str = "外观";
pub const AUTOSTART: &str = "开机自启";
#[cfg(windows)]
pub const LOGIN_HINT: &str = "当前用户登录时启动 RustWire 并收起到托盘";
#[cfg(windows)]
pub const LOGIN_CONFLICT: &str = "已有其他 RustWire 启动项，请先在原程序中关闭";
#[cfg(windows)]
pub const LOGIN_PATH: &str = "程序路径不适合自动启动，请移至较短的固定路径";
#[cfg(target_os = "macos")]
pub const LOGIN_HINT: &str = "当前用户登录时启动 RustWire，不自动开始记录";
#[cfg(target_os = "macos")]
pub const LOGIN_UNSUPPORTED: &str = "需使用 macOS 13 或更高版本及 RustWire.app";
#[cfg(target_os = "macos")]
pub const LOGIN_APPROVAL: &str = "请在系统设置 → 通用 → 登录项中允许 RustWire";
pub const LOGIN_READ_ERROR: &str = "无法读取登录启动项，请检查系统设置";
pub const LOGIN_WRITE_ERROR: &str = "未能更改开机自启，请检查系统权限后重试";
pub const LOGIN_WORKING: &str = "正在更新登录启动项…";
pub const SYSTEM: &str = "跟随系统";
pub const LIGHT: &str = "浅色";
pub const DARK: &str = "深色";
pub const MOTION: &str = "界面动效";
pub const MOTION_OFF: &str = "关闭";
pub const MOTION_HINT: &str = "页面切换、面板展开与提示浮层";
pub const NAVIGATION: &str = "导航位置";
pub const NARROW: &str = "窄窗口自动使用顶部导航";
pub const TOP: &str = "顶部";
pub const SIDE: &str = "侧边";
pub const WELCOME: &str = "开始使用 RustWire";
pub const BACK_TO_HISTORY: &str = "返回历史";

pub fn picker_failed(error: impl Display) -> String {
    format!("无法打开文件选择器：{error}")
}

pub fn preflight_failed(error: impl Display) -> String {
    format!("预检未通过：{error:#}")
}

pub fn publish_failed(error: impl Display) -> String {
    format!("没有发布历史库：{error:#}")
}

pub fn shard_count(
    second: impl Display,
    half_minute: impl Display,
    ten_minutes: impl Display,
) -> String {
    format!("秒级 {second} 个，30 秒级 {half_minute} 个，10 分钟级 {ten_minutes} 个")
}

pub fn dedup_totals(rows: impl Display, rx: impl Display, tx: impl Display) -> String {
    format!("{rows} 条，下载 {rx}，上传 {tx}")
}

pub fn overlap_totals(identical: impl Display, fine: impl Display, coarse: impl Display) -> String {
    format!("{identical} 个一致，{fine} 个选细，{coarse} 个选粗")
}

pub fn file_totals(summary: impl Display, ignored: impl Display) -> String {
    format!("{summary}，跳过 {ignored} 个孤立伴随文件")
}

pub fn manifest(count: impl Display) -> String {
    format!("清单 {count} 项一致")
}

pub fn estimate(size: impl Display) -> String {
    format!("约 {size}，请为索引和临时文件另留空间")
}

pub fn withdraw_prompt(start: impl Display, end: impl Display) -> String {
    format!("撤销 {start} 至 {end} 的导入？该批次会从统计中移除，文件仍可恢复。")
}

pub fn batch(key: impl Display) -> String {
    format!("批次 {key}")
}

pub fn invalid_files(count: impl Display) -> String {
    format!("{count} 个文件格式不兼容或已损坏，未载入。")
}
