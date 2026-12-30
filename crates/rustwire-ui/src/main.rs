#![windows_subsystem = "windows"]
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
#[cfg(feature = "ui-qa")]
mod qa_service;

#[cfg(feature = "ui-qa")]
use qa_service::call;
#[cfg(not(feature = "ui-qa"))]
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
use gpui_platform_windows::WindowsPlatform;
use state::Desktop;
use std::{path::PathBuf, rc::Rc};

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
        ShowEvents
    ]
);

fn main() -> anyhow::Result<()> {
    let platform = WindowsPlatform::new(false)?;
    let app = Application::with_platform(Rc::new(platform)).with_assets(gpui_kit_assets::AllAssets);
    let mut args = std::env::args_os().skip(1);
    let library = if args.next().as_deref() == Some(std::ffi::OsStr::new("--library")) {
        args.next().map(PathBuf::from)
    } else {
        None
    };
    #[cfg(feature = "ui-qa")]
    qa::check_source(library.as_deref())?;
    #[cfg(feature = "ui-qa")]
    let _simulation = qa_service::start()?;
    app.run(move |cx| {
        gpui_component::init(cx);
        cx.bind_keys([
            KeyBinding::new("ctrl-f", Find, None),
            KeyBinding::new("escape", Back, Some("RustWire")),
            KeyBinding::new("ctrl-,", Preferences, None),
            KeyBinding::new("ctrl-o", LoadBackup, None),
            KeyBinding::new("ctrl-i", TogglePanel, None),
            KeyBinding::new("ctrl-b", ToggleNavigation, None),
            KeyBinding::new("ctrl-l", FocusGraph, None),
            KeyBinding::new("ctrl-1", ShowHistory, None),
            KeyBinding::new("ctrl-2", ShowApps, None),
            KeyBinding::new("ctrl-3", ShowHosts, None),
            KeyBinding::new("ctrl-4", ShowConnections, None),
            KeyBinding::new("ctrl-5", ShowEvents, None),
            KeyBinding::new("ctrl-6", ShowAdapters, None),
            KeyBinding::new("ctrl-g", GroupConnections, Some("RustWire")),
            KeyBinding::new("ctrl-shift-t", ToggleTopmost, None),
        ]);
        cx.on_window_closed(|cx, _| {
            if cx.windows().is_empty() {
                cx.quit()
            }
        })
        .detach();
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
            let desktop = cx.new(|cx| Desktop::new(library, window, cx));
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
    });
    Ok(())
}
