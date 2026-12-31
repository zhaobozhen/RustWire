use std::fmt::Display;

pub const MAC_PANEL: &str = "详情面板   ⌘I";
pub const WIN_PANEL: &str = "详情面板   Ctrl+I";
pub const MAC_NAVIGATION: &str = "切换导航位置   ⌘B";
pub const WIN_NAVIGATION: &str = "切换导航位置   Ctrl+B";
pub const MAC_GROUP: &str = "按应用分组   ⌘G";
pub const WIN_GROUP: &str = "按应用分组   Ctrl+G";
pub const MAC_HELP: &str = "⌘F 搜索 · ⌘O 导入 · ⌘I 详情 · ⌘B 导航 · ⌘L 聚焦图表 · Esc 返回";
pub const WIN_HELP: &str =
    "Ctrl+F 搜索 · Ctrl+O 导入 · Ctrl+I 详情 · Ctrl+B 导航 · Ctrl+L 聚焦图表 · Esc 返回";
pub const MAC_UNPIN: &str = "取消置顶   ⌘⇧T";
pub const MAC_PIN: &str = "置顶显示   ⌘⇧T";
pub const WIN_UNPIN: &str = "取消置顶   Ctrl+Shift+T";
pub const WIN_PIN: &str = "置顶显示   Ctrl+Shift+T";
pub const LIBRARY_ARGUMENT: &str = "--library 需要目录";
pub const PIN_FAILED: &str = "没有更改窗口置顶状态";
pub const EXPAND_SIDEBAR: &str = "展开侧栏";
pub const COLLAPSE_SIDEBAR: &str = "收起侧栏";
pub const RESIZE_HINT: &str = "拖动调宽 · 双击重置 · ← → 调整";

pub fn open_failed(error: impl Display) -> String {
    format!("无法打开 RustWire 窗口：{error}")
}

pub fn mac_no_history(page: impl Display) -> String {
    format!("{page} · 请先开始记录或导入历史")
}

pub fn win_no_history(page: impl Display) -> String {
    format!("{page} · 请先连接服务或导入历史")
}
