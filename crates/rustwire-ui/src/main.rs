#![cfg_attr(windows, windows_subsystem = "windows")]
mod alerts;
mod autostart;
mod calendar;
mod chart;
mod cloud;
mod connection_history;
mod connections;
mod diagnostics;
mod format;
mod history;
mod hover;
mod legacy;
mod library;
mod live_icons;
#[cfg(target_os = "macos")]
mod mac_background;
mod manage;
mod monitor;
mod motion;
mod navigation;
#[cfg(feature = "ui-qa")]
mod qa;
#[cfg(all(feature = "ui-qa", windows))]
mod qa_service;

#[cfg(all(feature = "ui-qa", windows))]
use qa_service::call;
#[cfg(any(not(feature = "ui-qa"), not(windows)))]
use rustwire_ipc::call;
mod endpoints;
mod readout;
mod regions;
mod service;
mod services;
mod settings;
mod shell;
mod skin;
mod state;
mod strings;
mod surface;
mod table;
mod tray;

use crate::strings::app as text;
#[cfg(target_os = "macos")]
use crate::strings::{common, menu};
use gpui::{prelude::*, *};
use gpui_component::{Root, ThemeMode, TitleBar};
use state::Desktop;
use std::path::PathBuf;

pub(crate) const SHORTCUT_HINT_F: &str = if cfg!(target_os = "macos") {
    "⌘F"
} else {
    "Ctrl+F"
};
pub(crate) fn tip_panel() -> &'static str {
    if cfg!(target_os = "macos") {
        text::mac_panel()
    } else {
        text::win_panel()
    }
}
pub(crate) fn tip_nav() -> &'static str {
    if cfg!(target_os = "macos") {
        text::mac_navigation()
    } else {
        text::win_navigation()
    }
}
pub(crate) fn tip_group() -> &'static str {
    if cfg!(target_os = "macos") {
        text::mac_group()
    } else {
        text::win_group()
    }
}
pub(crate) fn shortcut_help() -> &'static str {
    if cfg!(target_os = "macos") {
        text::mac_help()
    } else {
        text::win_help()
    }
}
pub(crate) fn topmost_tooltip(enabled: bool) -> &'static str {
    match (cfg!(target_os = "macos"), enabled) {
        (true, false) => text::mac_unpin(),
        (true, true) => text::mac_pin(),
        (false, false) => text::win_unpin(),
        (false, true) => text::win_pin(),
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
            MenuItem::action(menu::preferences(), Preferences),
            MenuItem::separator(),
            MenuItem::action(menu::hide(), HideApp),
            MenuItem::separator(),
            MenuItem::action(menu::quit(), QuitApp),
        ]),
        Menu::new(menu::file()).items([
            MenuItem::action(menu::import_backup(), LoadBackup),
            MenuItem::separator(),
            MenuItem::action(menu::close_window(), CloseWindow),
        ]),
        Menu::new(menu::view()).items([
            MenuItem::action(common::history(), ShowHistory),
            MenuItem::action(common::apps(), ShowApps),
            MenuItem::action(common::remote(), ShowHosts),
            MenuItem::action(common::connections(), ShowConnections),
            MenuItem::action(common::adapters(), ShowAdapters),
            MenuItem::action(common::events(), ShowEvents),
            MenuItem::separator(),
            MenuItem::action(menu::details(), TogglePanel),
            MenuItem::action(menu::toggle_nav(), ToggleNavigation),
        ]),
        Menu::new(menu::edit()).items([
            MenuItem::os_action(menu::undo(), Undo, OsAction::Undo),
            MenuItem::os_action(menu::redo(), Redo, OsAction::Redo),
            MenuItem::separator(),
            MenuItem::os_action(menu::cut(), Cut, OsAction::Cut),
            MenuItem::os_action(menu::copy(), Copy, OsAction::Copy),
            MenuItem::os_action(menu::paste(), Paste, OsAction::Paste),
            MenuItem::os_action(menu::select_all(), SelectAll, OsAction::SelectAll),
        ]),
        Menu::new(menu::window()).items([
            MenuItem::action(menu::minimize(), MinimizeWindow),
            MenuItem::action(menu::zoom(), ZoomWindow),
        ]),
    ]);
}

#[derive(Clone, Default)]
struct Launch {
    library: Option<PathBuf>,
    #[cfg(windows)]
    tray: bool,
    #[cfg(target_os = "macos")]
    start_page: Option<state::Page>,
    #[cfg(target_os = "macos")]
    start_map: bool,
    #[cfg(target_os = "macos")]
    record: bool,
}

impl Launch {
    fn parse() -> anyhow::Result<Self> {
        let mut args = std::env::args_os().skip(1);
        let mut launch = Self::default();
        while let Some(arg) = args.next() {
            #[cfg(windows)]
            if arg == "--tray" {
                launch.tray = true;
            }
            if arg == "--library" {
                let path = args
                    .next()
                    .filter(|path| !path.is_empty())
                    .ok_or_else(|| anyhow::anyhow!(text::library_argument()))?;
                launch.library = Some(path.into());
            }
            #[cfg(target_os = "macos")]
            if arg == "--processes" || arg == "--map" {
                launch.start_page = Some(state::Page::Connections);
                launch.start_map = arg == "--map";
            }
            #[cfg(target_os = "macos")]
            if arg == "--hosts" {
                launch.start_page = Some(state::Page::Hosts);
            }
            #[cfg(target_os = "macos")]
            if arg == "--settings" {
                launch.start_page = Some(state::Page::Settings);
            }
            #[cfg(target_os = "macos")]
            if arg == "--record" {
                launch.record = true;
            }
        }
        Ok(launch)
    }
}

const MIN_WINDOW_WIDTH: Pixels = px(800.);

fn open_main_window(cx: &mut App, launch: Launch) {
    let viewport = cx
        .primary_display()
        .map(|d| d.bounds().size)
        .unwrap_or(size(px(1360.), px(890.)));
    let initial = size(
        (viewport.width - px(64.)).clamp(MIN_WINDOW_WIDTH, px(1280.)),
        (viewport.height - px(96.)).clamp(px(500.), px(828.)),
    );
    #[cfg(feature = "ui-qa")]
    let initial = qa::window_size(initial);
    let bounds = Bounds::centered(None, initial, cx);
    let testing = cfg!(feature = "ui-qa") && std::env::var_os("RUSTWIRE_QA_DIR").is_some();
    #[cfg(windows)]
    let start_hidden = launch.tray && !testing;
    #[cfg(not(windows))]
    let start_hidden = false;
    let options = WindowOptions {
        focus: !testing && !start_hidden,
        show: !start_hidden
            && (!testing || std::env::var("RUSTWIRE_QA_VIEW").as_deref() == Ok("present")),
        window_bounds: Some(WindowBounds::Windowed(bounds)),
        window_min_size: Some(size(MIN_WINDOW_WIDTH, px(480.))),
        ..TitleBar::window_options()
    };
    let result = cx.open_window(options, move |window, cx| {
        window.set_window_title("RustWire");
        skin::Skin::apply(ThemeMode::from(window.appearance()), window, cx);
        let desktop = cx.new(|cx| Desktop::new(launch.library, window, cx));
        #[cfg(windows)]
        if start_hidden && desktop.read(cx).monitor.tray.is_none() {
            tray::show_without_icon(window);
        }
        #[cfg(target_os = "macos")]
        mac_background::attach(cx, &desktop);
        #[cfg(target_os = "macos")]
        if launch.record && !testing {
            desktop.update(cx, |desktop, _| desktop.monitor.record.requested = true);
        }
        #[cfg(target_os = "macos")]
        if !testing {
            desktop.update(cx, |desktop, _| {
                desktop.start_page = launch.start_page;
                desktop.start_map = launch.start_map;
            });
        }
        #[cfg(feature = "ui-qa")]
        qa::run(desktop.clone(), window, cx);
        cx.new(|cx| Root::new(desktop, window, cx))
    });
    cx.spawn(async move |cx| {
        if let Err(e) = result.await {
            eprintln!("{}", text::open_failed(e));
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
    app.on_reopen(mac_background::reopen);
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
            mac_background::install(cx, &launch);
            install_macos_menus(cx);
            cx.on_action(|_: &QuitApp, cx: &mut App| cx.quit());
            cx.on_action(|_: &HideApp, cx: &mut App| cx.hide());
        }
        #[cfg(target_os = "macos")]
        if cfg!(feature = "ui-qa")
            && std::env::var_os("RUSTWIRE_QA_DIR").is_some()
            && std::env::var("RUSTWIRE_QA_VIEW").as_deref() != Ok("live-mac-background")
        {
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
        #[cfg(all(feature = "ui-qa", target_os = "macos"))]
        mac_background::qa::run(cx);
    });
    Ok(())
}
