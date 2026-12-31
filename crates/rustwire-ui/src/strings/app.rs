use std::fmt::Display;

label!(mac_panel, "详情面板   ⌘I", "Details   ⌘I");
label!(win_panel, "详情面板   Ctrl+I", "Details   Ctrl+I");
label!(mac_navigation, "切换导航位置   ⌘B", "Move navigation   ⌘B");
label!(
    win_navigation,
    "切换导航位置   Ctrl+B",
    "Move navigation   Ctrl+B"
);
label!(mac_group, "按应用分组   ⌘G", "Group by app   ⌘G");
label!(win_group, "按应用分组   Ctrl+G", "Group by app   Ctrl+G");
label!(
    mac_help,
    "⌘F 搜索 · ⌘O 导入 · ⌘I 详情 · ⌘B 导航 · ⌘L 聚焦图表 · Esc 返回",
    "⌘F Search · ⌘O Import · ⌘I Details · ⌘B Navigation · ⌘L Chart · Esc Back"
);
label!(
    win_help,
    "Ctrl+F 搜索 · Ctrl+O 导入 · Ctrl+I 详情 · Ctrl+B 导航 · Ctrl+L 聚焦图表 · Esc 返回",
    "Ctrl+F Search · Ctrl+O Import · Ctrl+I Details · Ctrl+B Navigation · Ctrl+L Chart · Esc Back"
);
label!(mac_unpin, "取消置顶   ⌘⇧T", "Unpin   ⌘⇧T");
label!(mac_pin, "置顶显示   ⌘⇧T", "Always on top   ⌘⇧T");
label!(win_unpin, "取消置顶   Ctrl+Shift+T", "Unpin   Ctrl+Shift+T");
label!(
    win_pin,
    "置顶显示   Ctrl+Shift+T",
    "Always on top   Ctrl+Shift+T"
);
label!(
    library_argument,
    "--library 需要目录",
    "--library needs a directory"
);
label!(
    pin_failed,
    "没有更改窗口置顶状态",
    "Window pinning was not changed"
);
label!(expand_sidebar, "展开侧栏", "Expand sidebar");
label!(collapse_sidebar, "收起侧栏", "Collapse sidebar");
label!(
    resize_hint,
    "拖动调宽 · 双击重置 · ← → 调整",
    "Drag to resize · Double-click to reset · ← → Adjust"
);

pub fn open_failed(error: impl Display) -> String {
    if super::english() {
        format!("Could not open RustWire: {error}")
    } else {
        format!("无法打开 RustWire 窗口：{error}")
    }
}

pub fn mac_no_history(page: impl Display) -> String {
    if super::english() {
        format!("{page} · Start recording or import history first")
    } else {
        format!("{page} · 请先开始记录或导入历史")
    }
}

pub fn win_no_history(page: impl Display) -> String {
    if super::english() {
        format!("{page} · Connect the service or import history first")
    } else {
        format!("{page} · 请先连接服务或导入历史")
    }
}
