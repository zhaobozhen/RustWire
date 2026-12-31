#![cfg_attr(windows, windows_subsystem = "windows")]
mod alerts;
mod calendar;
mod chart;
mod connection_history;
mod connections;
mod diagnostics;
mod format;
mod hover;
mod legacy;
mod library;
mod live_icons;
mod manage;
mod monitor;
mod navigation;
#[cfg(feature = "ui-qa")]
mod qa;
#[cfg(all(feature = "ui-qa", windows))]
mod qa_service;

#[cfg(all(feature = "ui-qa", windows))]
use qa_service::call;
#[cfg(any(not(feature = "ui-qa"), not(windows)))]
use rustwire_ipc::call;
mod service;
mod settings;
mod shell;
mod skin;
mod state;
mod table;
mod tray;

use gpui::{prelude::*, *};
use gpui_component::{Root, Theme, ThemeMode, TitleBar};
use state::Desktop;
use std::path::PathBuf;

pub(crate) const SHORTCUT_HINT_F: &str = if cfg!(target_os = "macos") {
    "⌘F"
} else {
    "Ctrl+F"
};
pub(crate) const TIP_PANEL: &str = if cfg!(target_os = "macos") {
    "详情面板   ⌘I"
} else {
    "详情面板   Ctrl+I"
};
pub(crate) const TIP_NAV: &str = if cfg!(target_os = "macos") {
    "切换导航位置   ⌘B"
} else {
    "切换导航位置   Ctrl+B"
};
pub(crate) const TIP_IMPORT: &str = if cfg!(target_os = "macos") {
    "从 GlassWire 备份导入   ⌘O"
} else {
    "从 GlassWire 备份导入   Ctrl+O"
};
pub(crate) const TIP_GROUP: &str = if cfg!(target_os = "macos") {
    "按应用分组   ⌘G"
} else {
    "按应用分组   Ctrl+G"
};
pub(crate) const SHORTCUT_HELP: &str = if cfg!(target_os = "macos") {
    "⌘F 搜索 · ⌘O 导入 · ⌘I 详情 · ⌘B 导航 · ⌘L 聚焦图表 · Esc 返回"
} else {
    "Ctrl+F 搜索 · Ctrl+O 导入 · Ctrl+I 详情 · Ctrl+B 导航 · Ctrl+L 聚焦图表 · Esc 返回"
};
pub(crate) fn topmost_tooltip(enabled: bool) -> &'static str {
    match (cfg!(target_os = "macos"), enabled) {
        (true, false) => "取消置顶   ⌘⇧T",
        (true, true) => "置顶显示   ⌘⇧T",
        (false, false) => "取消置顶   Ctrl+Shift+T",
        (false, true) => "置顶显示   Ctrl+Shift+T",
    }
}

#[cfg(target_os = "macos")]
pub(crate) const PLATFORM_LABEL: &str = "macOS";
#[cfg(windows)]
pub(crate) const PLATFORM_LABEL: &str = "Windows x64";
#[cfg(not(any(target_os = "macos", windows)))]
pub(crate) const PLATFORM_LABEL: &str = "Linux";

actions!(
    rustwire,
    [
        Find,
        Back,
        Preferences,
        LoadBackup,
        TogglePanel,
        ToggleNavigation,
        FocusGraph,
        ShowApps,
        ShowHosts,
        ShowHistory,
        ShowConnections,
        ShowAdapters,
        ToggleTopmost,
        GroupConnections,
        ShowEvents,
        CloseWindow,
        MinimizeWindow,
        ZoomWindow,
        QuitApp,
        HideApp
    ]
);

#[cfg(target_os = "macos")]
fn install_macos_menus(cx: &mut App) {
    use gpui::MenuItem;
    use gpui_component::input::{Copy, Cut, Paste, Redo, SelectAll, Undo};
    cx.set_menus([
        Menu::new("RustWire").items([
            MenuItem::action("设置…", Preferences),
            MenuItem::separator(),
            MenuItem::action("隐藏 RustWire", HideApp),
            MenuItem::separator(),
            MenuItem::action("退出 RustWire", QuitApp),
        ]),
        Menu::new("文件").items([
            MenuItem::action("导入 GlassWire 备份…", LoadBackup),
            MenuItem::separator(),
            MenuItem::action("关闭窗口", CloseWindow),
        ]),
        Menu::new("显示").items([
            MenuItem::action("历史", ShowHistory),
            MenuItem::action("应用", ShowApps),
            MenuItem::action("主机", ShowHosts),
            MenuItem::action("连接", ShowConnections),
            MenuItem::action("网卡", ShowAdapters),
            MenuItem::action("事件", ShowEvents),
            MenuItem::separator(),
            MenuItem::action("详情面板", TogglePanel),
            MenuItem::action("切换导航位置", ToggleNavigation),
        ]),
        Menu::new("编辑").items([
            MenuItem::os_action("撤销", Undo, OsAction::Undo),
            MenuItem::os_action("重做", Redo, OsAction::Redo),
            MenuItem::separator(),
            MenuItem::os_action("剪切", Cut, OsAction::Cut),
            MenuItem::os_action("拷贝", Copy, OsAction::Copy),
            MenuItem::os_action("粘贴", Paste, OsAction::Paste),
            MenuItem::os_action("全选", SelectAll, OsAction::SelectAll),
        ]),
        Menu::new("窗口").items([
            MenuItem::action("最小化", MinimizeWindow),
            MenuItem::action("缩放", ZoomWindow),
        ]),
    ]);
}

#[derive(Clone, Default)]
struct Launch {
    library: Option<PathBuf>,
    #[cfg(target_os = "macos")]
    processes: bool,
    #[cfg(target_os = "macos")]
    record: bool,
}

impl Launch {
    fn parse() -> anyhow::Result<Self> {
        let mut args = std::env::args_os().skip(1);
        let mut launch = Self::default();
        while let Some(arg) = args.next() {
            if arg == "--library" {
                let path = args
                    .next()
                    .filter(|path| !path.is_empty())
                    .ok_or_else(|| anyhow::anyhow!("--library 需要目录"))?;
                launch.library = Some(path.into());
            }
            #[cfg(target_os = "macos")]
            if arg == "--processes" {
                launch.processes = true;
            }
            #[cfg(target_os = "macos")]
            if arg == "--record" {
                launch.record = true;
            }
        }
        Ok(launch)
    }
}

fn open_main_window(cx: &mut App, launch: Launch) {
    let viewport = cx
        .primary_display()
        .map(|d| d.bounds().size)
        .unwrap_or(size(px(1360.), px(890.)));
    let initial = size(
        (viewport.width - px(64.)).clamp(px(700.), px(1280.)),
        (viewport.height - px(96.)).clamp(px(500.), px(828.)),
    );
    #[cfg(feature = "ui-qa")]
    let initial = qa::window_size(initial);
    let bounds = Bounds::centered(None, initial, cx);
    let testing = cfg!(feature = "ui-qa") && std::env::var_os("RUSTWIRE_QA_DIR").is_some();
    let options = WindowOptions {
        focus: !testing,
        show: !testing || std::env::var("RUSTWIRE_QA_VIEW").as_deref() == Ok("present"),
        window_bounds: Some(WindowBounds::Windowed(bounds)),
        window_min_size: Some(size(px(640.), px(480.))),
        ..TitleBar::window_options()
    };
    let result = cx.open_window(options, move |window, cx| {
        window.set_window_title("RustWire");
        Theme::change(ThemeMode::from(window.appearance()), Some(window), cx);
        let desktop = cx.new(|cx| Desktop::new(launch.library, window, cx));
        #[cfg(target_os = "macos")]
        if launch.record && !testing {
            desktop.update(cx, |desktop, _| desktop.monitor.record.requested = true);
        }
        #[cfg(target_os = "macos")]
        if launch.processes && !testing {
            desktop.update(cx, |desktop, cx| {
                desktop.change_page(state::Page::Connections, window, cx);
                desktop.show_processes(window, cx);
            });
        }
        #[cfg(feature = "ui-qa")]
        qa::run(desktop.clone(), window, cx);
        cx.new(|cx| Root::new(desktop, window, cx))
    });
    cx.spawn(async move |cx| {
        if let Err(e) = result.await {
            eprintln!("无法打开 RustWire 窗口：{e}");
            cx.update(|cx| cx.quit());
        }
    })
    .detach();
}

fn main() -> anyhow::Result<()> {
    #[cfg(windows)]
    let platform: std::rc::Rc<dyn Platform> =
        std::rc::Rc::new(gpui_platform_windows::WindowsPlatform::new(false)?);
    #[cfg(target_os = "macos")]
    let platform: std::rc::Rc<dyn Platform> =
        std::rc::Rc::new(gpui_platform_macos::MacPlatform::new(false));
    let app = Application::with_platform(platform).with_assets(gpui_kit_assets::AllAssets);
    let launch = Launch::parse()?;
    #[cfg(feature = "ui-qa")]
    qa::check_source(launch.library.as_deref())?;
    #[cfg(all(feature = "ui-qa", windows))]
    let _simulation = qa_service::start()?;
    #[cfg(target_os = "macos")]
    {
        // --record opts in for the initial window only. In particular, reopening
        // from the Dock must respect a stop or a window close.
        let reopen = Launch {
            record: false,
            ..launch.clone()
        };
        app.on_reopen(move |cx| {
            if cx.windows().is_empty() {
                open_main_window(cx, reopen.clone());
            } else if let Some(window) = cx.windows().first() {
                let _ = window.update(cx, |_, window, _| window.activate_window());
            }
        });
    }
    app.run(move |cx| {
        gpui_component::init(cx);
        #[cfg(target_os = "macos")]
        {
            cx.bind_keys([
                KeyBinding::new("cmd-q", QuitApp, None),
                KeyBinding::new("cmd-w", CloseWindow, None),
                KeyBinding::new("cmd-h", HideApp, None),
                KeyBinding::new("cmd-m", MinimizeWindow, None),
            ]);
        }
        macro_rules! bind_primary {
            ($key:literal, $action:expr) => {
                KeyBinding::new(
                    if cfg!(target_os = "macos") {
                        concat!("cmd-", $key)
                    } else {
                        concat!("ctrl-", $key)
                    },
                    $action,
                    None,
                )
            };
        }
        cx.bind_keys([
            bind_primary!("f", Find),
            KeyBinding::new("escape", Back, Some("RustWire")),
            bind_primary!(",", Preferences),
            bind_primary!("o", LoadBackup),
            bind_primary!("i", TogglePanel),
            bind_primary!("b", ToggleNavigation),
            bind_primary!("l", FocusGraph),
            bind_primary!("1", ShowHistory),
            bind_primary!("2", ShowApps),
            bind_primary!("3", ShowHosts),
            bind_primary!("4", ShowConnections),
            bind_primary!("5", ShowEvents),
            bind_primary!("6", ShowAdapters),
            KeyBinding::new(
                if cfg!(target_os = "macos") {
                    "cmd-g"
                } else {
                    "ctrl-g"
                },
                GroupConnections,
                Some("RustWire"),
            ),
            KeyBinding::new(
                if cfg!(target_os = "macos") {
                    "cmd-shift-t"
                } else {
                    "ctrl-shift-t"
                },
                ToggleTopmost,
                None,
            ),
        ]);
        #[cfg(target_os = "macos")]
        {
            install_macos_menus(cx);
            cx.on_action(|_: &QuitApp, cx: &mut App| cx.quit());
            cx.on_action(|_: &HideApp, cx: &mut App| cx.hide());
        }
        #[cfg(target_os = "macos")]
        if cfg!(feature = "ui-qa") && std::env::var_os("RUSTWIRE_QA_DIR").is_some() {
            cx.on_window_closed(|cx, _| {
                if cx.windows().is_empty() {
                    cx.quit()
                }
            })
            .detach();
        }
        #[cfg(not(target_os = "macos"))]
        cx.on_window_closed(|cx, _| {
            if cx.windows().is_empty() {
                cx.quit()
            }
        })
        .detach();
        open_main_window(cx, launch);
    });
    Ok(())
}
