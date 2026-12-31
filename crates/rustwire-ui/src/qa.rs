//! In-process GPUI snapshots for synthetic fixtures. Excluded from the shipping binary.
#[cfg(target_os = "macos")]
mod macos;
mod motion;
mod navigator;
mod readouts;
pub(crate) mod scrollbars;
use crate::state::{Desktop, Page};
use gpui::*;
use std::{env, path::PathBuf, time::Duration};

fn no_capture(scene: &str) -> bool {
    scene.starts_with("live") || matches!(scene, "real" | "restore-copy")
}

/// Fail closed if a QA build is accidentally pointed at a personal library.
/// The sample generator writes its selected fingerprint outside Library.
pub fn check_source(root: Option<&std::path::Path>) -> anyhow::Result<()> {
    if env::var_os("RUSTWIRE_QA_DIR").is_none() {
        return Ok(());
    }
    let root = root.ok_or_else(|| anyhow::anyhow!("QA 需要显式指定 --library"))?;
    let scene = env::var("RUSTWIRE_QA_VIEW").unwrap_or_default();
    #[cfg(target_os = "macos")]
    {
        anyhow::ensure!(
            !scene.starts_with("service-")
                && (!scene.starts_with("live")
                    || matches!(
                        scene.as_str(),
                        "live-mac" | "live-mac-record" | "live-mac-peer" | "live-mac-background"
                    )),
            "该联调场景需要 Windows 后台"
        );
        if scene == "live-mac" {
            check_fixture(root)?;
        }
        if scene == "live-mac-peer" {
            let tmp = env::temp_dir().canonicalize()?;
            let parent = root.parent().and_then(|p| p.canonicalize().ok());
            anyhow::ensure!(
                root.file_name().is_some_and(|name| name == "Library")
                    && !root.is_symlink()
                    && root.join("Observations/intervals.sqlite").is_file()
                    && parent.is_some_and(|p| p.parent() == Some(tmp.as_path())
                        && p.file_name()
                            .and_then(|v| v.to_str())
                            .is_some_and(|n| n.starts_with("rustwire-pair-"))),
                "只读跟随验证需要独立临时观测库"
            );
        }
        if matches!(scene.as_str(), "live-mac-record" | "live-mac-background") {
            anyhow::ensure!(
                !root.try_exists()?
                    && !root.is_symlink()
                    && root.file_name().is_some_and(|name| name == "Library")
                    && root
                        .parent()
                        .and_then(|parent| parent.canonicalize().ok())
                        .is_some_and(|parent| env::temp_dir()
                            .canonicalize()
                            .is_ok_and(|temporary| parent.starts_with(temporary))),
                "观测测试仅允许使用临时目录下尚未创建的 Library"
            );
        }
    }
    if matches!(scene.as_str(), "live-mixed" | "live-burst") {
        let copy = root
            .parent()
            .ok_or_else(|| anyhow::anyhow!("测试需独立库副本"))?
            .join("qa-copy.txt");
        anyhow::ensure!(
            std::fs::read_to_string(copy)?.trim() == "RustWire disposable QA copy",
            "请使用专用测试副本"
        );
    }
    if !no_capture(&scene) {
        check_fixture(root)?;
    }
    Ok(())
}

fn check_fixture(root: &std::path::Path) -> anyhow::Result<()> {
    use anyhow::{Context, ensure};
    let marker = root
        .parent()
        .context("合成样本目录无效")?
        .join("synthetic-fixture.txt");
    let key = std::fs::read_to_string(marker).context("只允许对 sample 生成的合成目录截图")?;
    ensure!(
        key.len() == 64 && key.bytes().all(|c| c.is_ascii_hexdigit()),
        "合成标记无效"
    );
    ensure!(
        !root.is_symlink() && !root.join("Observations").try_exists()?,
        "截图样本不可包含本机观测库"
    );
    let expected = format!("glasswire-{key}");
    for entry in std::fs::read_dir(root)? {
        let path = entry?.path();
        if matches!(
            path.extension().and_then(|s| s.to_str()),
            Some("sqlite" | "withdrawn")
        ) {
            ensure!(
                path.file_stem().and_then(|s| s.to_str()) == Some(&expected),
                "请勿在截图样本中混入其他批次"
            );
        }
    }
    Ok(())
}

pub fn window_size(default: Size<Pixels>) -> Size<Pixels> {
    let Ok(dim) = env::var("RUSTWIRE_QA_SIZE") else {
        return default;
    };
    let (w, h) = dim.split_once('x').expect("QA size WIDTHxHEIGHT");
    size(px(w.parse().unwrap()), px(h.parse().unwrap()))
}

pub fn run(entity: Entity<Desktop>, window: &mut Window, cx: &mut App) {
    let Some(folder) = env::var_os("RUSTWIRE_QA_DIR").map(PathBuf::from) else {
        return;
    };
    let scale = env::var("RUSTWIRE_QA_SCALE")
        .ok()
        .and_then(|n| n.parse::<f32>().ok())
        .unwrap_or_else(|| window.scale_factor());
    let theme = if env::var("RUSTWIRE_QA_DARK").is_ok() {
        2
    } else {
        1
    };
    let scene = env::var("RUSTWIRE_QA_VIEW").unwrap_or_default();
    #[cfg(target_os = "macos")]
    if scene == "live-mac-background" {
        return;
    }
    let executor = cx.background_executor().clone();
    let desired = window_size(window.viewport_size());
    window.resize(desired);
    window
        .spawn(cx, async move |cx| {
            #[cfg(windows)]
            if scene == "tray-close" {
                crate::tray::check_close(cx, &entity, &folder).await;
                return;
            }
            if matches!(
                scene.as_str(),
                "live-soak" | "service-soak" | "service-cycle"
            ) {
                let duration = std::env::var("RUSTWIRE_QA_DURATION")
                    .ok()
                    .and_then(|s| s.parse::<u64>().ok())
                    .unwrap_or(60)
                    .clamp(10, 259200);
                soak(cx, &entity, &folder, duration).await;
                if matches!(scene.as_str(), "service-soak" | "service-cycle") {
                    let ok = close_fixture(cx, &entity).await;
                    std::fs::write(
                        folder.join("shutdown.log"),
                        if ok { "PASS" } else { "FAIL" },
                    )
                    .unwrap();
                }
                let _ = cx.update(|w, _| w.remove_window());
                return;
            }
            if scene.starts_with("live") {
                eprintln!("QA: opened");
            }
            for _ in 0..250 {
                executor.timer(Duration::from_millis(80)).await;
                let ready = cx
                    .update(|_, cx| {
                        let v = entity.read(cx);
                        !v.loading && !v.busy
                    })
                    .unwrap_or(false);
                if ready {
                    break;
                }
            }
            if scene.starts_with("live") {
                eprintln!("QA: initial load");
            }
            #[cfg(target_os = "macos")]
            if scene == "mac-icons" {
                let icons = executor
                    .spawn(async { crate::live_icons::LiveIcons::bundled_fixture() })
                    .await;
                let Some(icons) = icons else {
                    std::fs::write(
                        folder.join("error.log"),
                        "需要在有图标的 RustWire.app QA 包内运行",
                    )
                    .unwrap();
                    let _ = cx.update(|w, _| w.remove_window());
                    return;
                };
                cx.update(|_, app| entity.update(app, |s, _| s.live_icons = icons))
                    .unwrap();
            }
            cx.update(|window, cx| {
                entity.update(cx, |s, cx| {
                    s.prefs.theme = theme;
                    s.apply_theme(window, cx);
                    if !no_capture(&scene) {
                        s.accent_note=crate::strings::choose("合成数据","Sample data").into();
                    }
                    match scene.as_str() {
                        "cloud-presets" | "cloud-setup" | "cloud-s3" | "cloud-r2" | "cloud-google" | "cloud-aws" | "cloud-dav" | "cloud-devices" | "cloud-view" | "service-cloud" => {
                            s.open_cloud(window,cx);
                            s.configure_cloud_fixture(&scene,window,cx);
                        }
                        #[cfg(windows)]
                        "maintenance-old" | "maintenance-early" | "maintenance-newer" | "maintenance-missing" => {
                            s.page = Page::Settings;
                            let m = &mut s.monitor;
                            m.started = true;
                            if scene == "maintenance-missing" {
                                m.fault = crate::strings::common::not_installed().into();
                            } else {
                                m.available = true;
                                m.status.state = rustwire_core::CaptureState::Active;
                                m.status.version = match scene.as_str() {
                                    "maintenance-old" => "0.2.0",
                                    "maintenance-early" => "0.3.0",
                                    _ => "0.4.0",
                                }.into();
                                m.status.recent_event = (scene == "maintenance-newer").then_some(0);
                            }
                        }
                        "events" | "rules" | "event-small" | "vault" => {
                            use rustwire_core::{Alert, Backup, Kind, Policy};
                            s.monitor.available = true;
                            s.monitor.started = true;
                            s.monitor.status.version = env!("CARGO_PKG_VERSION").into();
                            s.monitor.status.recent_event = Some(0);
                            s.monitor.status.state = rustwire_core::CaptureState::Active;
                            s.monitor.status.at = rustwire_core::now();
                            s.monitor.status.service_started = s.monitor.status.at - 8392;
                            if let Some(b) = s.current.as_mut() {
                                b.origin = crate::monitor::Origin::Native { legacy: false };
                            }
                            s.alerts.feed.policy = Policy {
                                quota: true,
                                ..Default::default()
                            };
                            s.alerts.feed.month_bytes = 67_342_326_140;
                            s.alerts.draft = s.alerts.feed.policy.clone();
                            s.alerts.editing = scene == "rules";
                            for i in 0..35 {
                                let kind = [
                                    Kind::Host,
                                    Kind::App,
                                    Kind::Spike,
                                    Kind::Host,
                                    Kind::App,
                                    Kind::Quota,
                                ][i % 6];
                                let title = match kind {
                                    Kind::Quota => "本月合计",
                                    Kind::App => "飞帆云盘.exe",
                                    Kind::Host => "Orbit Browser.exe",
                                    _ => "Mosaic Studio.exe",
                                };
                                let value = match kind {
                                    Kind::Quota => 102_864_234_033,
                                    Kind::Spike => 72_105_507,
                                    _ => 12475 + i as u64 * 33,
                                };
                                s.alerts.feed.items.push(Alert {
                                    id: i as i64,
                                    app: None,
                                    at: rustwire_core::now() - (i as i64 + 1) * 135,
                                    kind,
                                    title: title.into(),
                                    host: (kind == Kind::Host)
                                        .then(|| format!("203.0.113.{}", i + 1)),
                                    value,
                                });
                            }
                            s.page = Page::Events;
                            if scene == "vault" {
                                s.page = Page::Settings;
                                s.management.backups = vec![Backup {
                                    slot: 1,
                                    created: rustwire_core::now(),
                                    bytes: 58844362,
                                    start: 1739544000,
                                    end: 1739844000,
                                    reason: "备份".to_string(),
                                }];
                            }
                        }
                        "connections-loading" | "mac-loading" => {
                            s.accent_note = crate::strings::choose("合成数据 · 窗口状态","Sample window").into();
                            s.page = Page::Connections;
                            s.connections.loading = true;
                        }
                        "connections" | "conn-detail" | "group-check" | "group-reopen" | "endpoint-connections" | "endpoint-detail" => {
                            use rustwire_collector::connections::{
                                Connection, Snapshot, SocketKey,
                            };
                            let mut data = Snapshot::default();
                            for i in 1..=36u32 {
                                let udp = i % 4 == 2;
                                let name = [
                                    "Orbit Browser.exe",
                                    "LaunchHost.exe",
                                    "Paper Plane.exe",
                                    "飞帆云盘.exe",
                                    "Mosaic Studio.exe",
                                ][i as usize % 5];
                                let row = Connection {
                                    rtt_us: None,
                                    key: SocketKey {
                                        source: rustwire_collector::connections::SnapshotSource::WindowsIpHelper,
                                        pid: 1200 + i,
                                        birth: 133900000000000000,
                                        local: format!("192.0.2.3:{}", 49000 + i).parse().unwrap(),
                                        remote: (!udp && i % 5 != 0)
                                            .then(|| format!("203.0.113.{i}:443").parse().unwrap()),
                                        protocol: if udp { 17 } else { 6 },
                                    },
                                    app: rustwire_core::Process {
                                        pid: 1200 + i,
                                        created: 133900000000000000,
                                        path: format!(r"C:\Program Files\Sample\{name}"),
                                    },
                                    state: if udp {
                                        rustwire_collector::connections::SocketState::Udp
                                    } else if i % 5 == 0 {
                                        rustwire_collector::connections::SocketState::Listen
                                    } else {
                                        rustwire_collector::connections::SocketState::Established
                                    },
                                    bytes: (i % 3 == 1).then(|| rustwire_core::Bytes {
                                        rx: 42920 * i as u64,
                                        tx: 15400,
                                    }),
                                };
                                data.rows.push(row)
                            }
                            if scene.starts_with("endpoint-") {
                                for (i, addr) in [(0, "1.1.1.1:853"), (10, "223.5.5.5:53"), (15, "[2001:4860:4860::8888]:443"), (20, "203.0.113.8:53"), (3,"129.6.15.28:13")] {
                                    data.rows[i].key.remote = Some(addr.parse().unwrap());
                                }
                            }
                            if scene == "conn-detail" || scene == "endpoint-detail" {
                                s.connections.picked = data.rows.first().cloned();
                            }
                            s.connections.replace(data, true);
                            s.page = Page::Connections;
                        }
                        "dashboard" | "nics" | "nics-select" | "nics-many" | "diagnostics" | "legacy-info" => {
                            s.alerts.unread = scene == "dashboard";
                            let m = &mut s.monitor;
                            m.available = true;
                            m.follow = true;
                            m.started = true;
                            let now = rustwire_core::now();
                            for n in 0..60 {
                                let mut status = rustwire_core::Status {
                                    state: rustwire_core::CaptureState::Active,
                                    service_started: now - 2357,
                                    at: now - 59 + n,
                                    version: env!("CARGO_PKG_VERSION").into(),
                                    recent_event: Some(0),
                                    stored_rows: 31245,
                                    totals: rustwire_core::Bytes {
                                        rx: 15526302,
                                        tx: 3901253,
                                    },
                                    ..Default::default()
                                };
                                for (id, name) in ["以太网", "Wi-Fi", "实验隧道", "虚拟交换机"]
                                    .iter()
                                    .enumerate()
                                {
                                    status.interfaces.push(rustwire_core::Interface {
                                        name: name.to_string(),
                                        luid: id as u64 + 1,
                                        physical: id < 2,
                                        valid: true,
                                        bytes: rustwire_core::Bytes {
                                            rx: (18_000_000. + 8_000_000. * (n as f64 * 0.25).sin())
                                                as u64
                                                / (id + 1) as u64,
                                            tx: 5325670 / (id + 1) as u64,
                                        },
                                    });
                                }
                                m.samples.push_back(status.clone());
                                m.status = status;
                            }
                            if let Some(b) = s.current.as_mut() {
                                b.origin = crate::monitor::Origin::Native { legacy: false }
                            }
                            if scene == "nics-many" {
                                let template = m.status.interfaces[3].clone();
                                for id in 5..=35 {
                                    let mut nic = template.clone();
                                    nic.name = format!("测试网卡 {id:02}");
                                    nic.luid = id;
                                    m.status.interfaces.push(nic);
                                }
                            }
                            if matches!(scene.as_str(), "nics" | "nics-select" | "nics-many") {
                                s.page = Page::Adapters
                            } else if matches!(scene.as_str(), "diagnostics" | "legacy-info") {
                                let info = &mut s.monitor.status;
                                info.recent_event = (scene != "legacy-info").then_some(0);
                                info.version = if scene == "legacy-info" {
                                    "0.2.0"
                                } else {
                                    env!("CARGO_PKG_VERSION")
                                }
                                .into();
                                info.process_events = true;
                                info.generation = 2357;
                                if scene == "diagnostics" {
                                    info.dns_available = true;
                                    info.pending = Some(0);
                                    info.unsaved = Some(0);
                                    info.committed_at = Some(info.at - 1);
                                }
                                s.page = Page::Settings;
                                s.monitor.diagnostics = true;
                            }
                        }
                        "details" => {
                            s.select_row(Some(0), cx);
                        }
                        "side" => s.prefs.side = true,
                        "side-open" => {
                            s.prefs.side = true;
                            s.prefs.layout.expanded = true;
                        }
                        "world" | "world-rtt-off" | "world-stale" | "world-paused" | "world-empty" | "world-fault" | "world-motion" | "world-static" | "world-keys" | "world-focus" | "world-hover" | "world-popup" | "world-many" | "world-theme" => {
                            crate::connections::map::qa::fixtures(s, window, cx, &scene);
                        }
                        "hosts" => s.change_page(Page::Hosts, window, cx),
                        "regions" | "region-detail" | "region-search" | "brands" | "brand-detail" | "brand-search" | "endpoints" | "endpoint-host" | "endpoint-search" => {
                            s.accent_note = crate::strings::choose("合成数据 · 远端地址","Sample hosts").into();
                            s.change_page(Page::Hosts, window, cx);
                        }
                        "apps" => s.change_page(Page::Apps, window, cx),
                        "language-en" | "language-zh" => {
                            s.change_page(Page::Settings,window,cx);
                            s.set_language(scene=="language-en",window,cx);
                            s.accent_note=crate::strings::choose("合成数据","Sample data").into();
                        }
                        "language-toggle" | "settings" | "autostart" | "autostart-error" => s.change_page(Page::Settings, window, cx),
                        "import-page" => {s.change_page(Page::Settings,window,cx); s.transfer = crate::state::Transfer::Import;}
                        #[cfg(target_os="macos")]
                        "mac-start" | "mac-health" | "mac-keep" | "mac-events" | "mac-stopped" | "mac-views" => {
                            macos::states(s,window,cx,&scene);
                        }
                        "preview" | "cycle" | "import" | "problem" => {
                            s.change_page(Page::Settings, window, cx);
                            let folder = if scene == "problem" {
                                "missing"
                            } else {
                                "backup"
                            };
                            s.preflight(s.library.root.parent().unwrap().join(folder), cx);
                        }
                        "error" => {
                            s.begin_custom(window, cx);
                            s.date_error = crate::strings::time::reversed().into()
                        }
                        "custom" => s.begin_custom(window, cx),
                        #[cfg(target_os = "macos")]
                        "mac-processes" | "mac-sockets" | "mac-icons" | "mac-fault" => {
                            macos::fixtures(s, window, cx, &scene)
                        }
                        "mac-adapters" => {
                            let at = rustwire_core::now();
                            for offset in 0..60i64 {
                                let mut st = rustwire_core::Status {
                                    at: at - 59 + offset,
                                    ..Default::default()
                                };
                                let n = (offset as f64).sin() * 0.4 + 0.6;
                                st.interfaces = vec![
                                    rustwire_core::Interface {
                                        luid: 8,
                                        name: "en0".into(),
                                        physical: true,
                                        valid: true,
                                        bytes: rustwire_core::Bytes {
                                            rx: (4_200_000.0 * n) as u64,
                                            tx: (900_000.0 * n) as u64,
                                        },
                                    },
                                    rustwire_core::Interface {
                                        luid: 5,
                                        name: "utun5".into(),
                                        physical: false,
                                        valid: true,
                                        bytes: rustwire_core::Bytes {
                                            rx: 120_000,
                                            tx: 180_000,
                                        },
                                    },
                                    rustwire_core::Interface {
                                        luid: 1,
                                        name: "lo0".into(),
                                        physical: false,
                                        valid: offset > 0,
                                        bytes: rustwire_core::Bytes {
                                            rx: 350_000,
                                            tx: 350_000,
                                        },
                                    },
                                ];
                                if offset == 59 {
                                    s.monitor.status = st.clone();
                                }
                                s.monitor.samples.push_back(st);
                            }
                            s.page = Page::Adapters;
                        }
                        "hover-wide" => s.preset(0, cx),
                        "all" => s.preset(0, cx),
                        "drill" => {
                            let entry = s.view.rows.first().cloned();
                            s.drill(entry, window, cx)
                        }
                        _ => (),
                    }
                    cx.notify()
                })
            })
            .unwrap();
            for _ in 0..250 {
                executor.timer(Duration::from_millis(60)).await;
                let ready = cx
                    .update(|_, cx| {
                        let v = entity.read(cx);
                        !v.loading && !v.busy
                    })
                    .unwrap_or(false);
                if ready {
                    break;
                }
            }
            if scene.starts_with("live") {
                eprintln!("QA: initial draw");
            }
            for _ in 0..3 {
                executor.timer(Duration::from_millis(110)).await;
                cx.update(|w, cx| {
                    w.set_scale_factor(scale);
                    w.refresh();
                    w.draw(cx).clear(cx)
                })
                .unwrap();
            }
            #[cfg(target_os = "macos")]
            if scene=="mac-views" {
                let report=macos::view_switches(cx,&entity).await;
                std::fs::write(folder.join("tests.log"),report).unwrap();
            }
            #[cfg(target_os = "macos")]
            if scene == "live-mac-record" {
                let report = macos::recording(cx, &entity).await;
                std::fs::write(folder.join("tests.log"), report).unwrap();
            }
            #[cfg(target_os = "macos")]
            if scene == "live-mac-peer" {
                let report = macos::follow_peer(cx, &entity, &folder).await;
                std::fs::write(folder.join("tests.log"), report).unwrap();
            }
            #[cfg(target_os = "macos")]
            if matches!(scene.as_str(), "live-mac" | "mac-processes" | "mac-icons") {
                let report = macos::exercise(cx, &entity, scene == "live-mac").await;
                std::fs::write(folder.join("tests.log"), report).unwrap();
            }
            if scene == "service-late" {
                let report = if cfg!(windows) {
                    qa_service_late(cx, &entity).await
                } else {
                    "SKIP windows-only service simulation".into()
                };
                std::fs::write(folder.join("tests.log"), report).unwrap();
            }
            if scene.starts_with("world") {
                let report=crate::connections::map::qa::exercise(cx,&entity,&scene,&folder).await;
                std::fs::write(folder.join("tests.log"),report).unwrap();
            }
            #[cfg(windows)]
            if matches!(scene.as_str(), "autostart" | "autostart-error") {
                let mut report = String::new();
                for enabled in [true, false, true] {
                    settle(cx, &entity).await;
                    cx.update(|w, app| {
                        let half = w.viewport_size().width * 0.5;
                        let at = point(half + (half-px(20.)).min(px(452.)) - px(37.), px(415.));
                        left(w, app, at, at, 1);
                    }).unwrap();
                    settle(cx, &entity).await;
                    let ok = cx.update(|_,app| {
                        let login = &entity.read(app).autostart;
                        if scene=="autostart-error" {
                            login.enabled==Some(false) && login.notice.is_some()
                        } else {
                            login.enabled==Some(enabled) && login.notice.is_none()
                        }
                    }).unwrap();
                    report.push_str(if ok {"PASS login switch reflects backend\n"} else {"FAIL login switch\n"});
                    if scene=="autostart-error" { break; }
                }
                std::fs::write(folder.join("tests.log"),report).unwrap();
            }
            if scene == "nics-select" {
                settle(cx, &entity).await;
                cx.update(|w, app| {
                    let second = point(px(150.), px(374.));
                    left(w, app, second, second, 1);
                    w.simulate_mouse_move(point(px(150.), px(407.)), app);
                }).unwrap();
                settle(cx, &entity).await;
                let selected = cx.update(|_, app| entity.read(app).monitor.chosen == Some(2)).unwrap();
                std::fs::write(folder.join("tests.log"), if selected {
                    "PASS second adapter stays selected while hovering over the third"
                } else {
                    "FAIL adapter selection"
                }).unwrap();
            }
            #[cfg(windows)]
            if scene=="language-toggle" {
                // 1100x800, isolated sample. Use the actual settings buttons
                // so a broken click handler cannot pass a formatter test.
                let mut report=String::new();
                for (x,english,expected) in [(880.,false,"设置"),(948.,true,"Settings")] {
                    cx.update(|w,app|{
                        let position=point(px(x),px(518.));
                        left(w,app,position,position,1);
                    }).unwrap();
                    settle(cx,&entity).await;
                    let ok=cx.update(|_,app|{
                        let desktop=entity.read(app);
                        desktop.prefs.english==english && desktop.page_name(Page::Settings)==expected &&
                        desktop.view.rx>0 && desktop.page==Page::Settings &&
                        &*gpui_component::locale()==if english{"en"}else{"zh-CN"}
                    }).unwrap();
                    report.push_str(if ok {"PASS "}else{"FAIL "});
                    report.push_str(expected);
                    report.push('\n');
                }
                std::fs::write(folder.join("tests.log"),report).unwrap();
            }
            if scene.starts_with("endpoint") {
                settle(cx, &entity).await;
                if scene == "endpoint-search" {
                    send_key(cx, "ctrl-f");
                    settle(cx, &entity).await;
                    for key in ["d","n","s"] { send_key(cx, key); }
                    settle(cx, &entity).await;
                }
                let ok = cx.update(|_, app| entity.update(app, |s, cx| {
                    use crate::endpoints::{Kind,remote};
                    if s.page == Page::Connections {
                        let peers = &s.connections.table.rows;
                        return peers.iter().filter(|c| remote(c.key.remote).is_some()).count() == 4
                            && peers.iter().any(|c| c.key.remote.is_some_and(|p| p.port()==53) && remote(c.key.remote).is_none());
                    }
                    let labels = &s.host_labels;
                    let count = |kind| labels.iter().filter(|h| h.endpoint.is_some_and(|e| e.kind == kind)).count();
                    if count(Kind::PublicDns)!=6 { return false; }
                    if scene == "endpoint-search" {
                        return labels.len()==6 && s.view.rows.iter().map(|e| e.rx).sum::<i64>() < s.view.rx;
                    }
                    let ok = count(Kind::Time)==1 && labels.iter().any(|h| h.endpoint.is_some() && h.subtitle().as_ref()==crate::strings::hosts::no_domain())
                        && labels.iter().any(|h| h.endpoint.is_some() && h.service.is_some_and(|v| v.name=="Google"))
                        && labels.iter().any(|h| h.endpoint.is_some() && h.service.is_some_and(|v| v.name=="Cloudflare"))
                        && s.view.rows.iter().map(|e| e.rx).sum::<i64>()==s.view.rx;
                    if scene == "endpoint-host" {
                        s.select_row(s.view.rows.iter().position(|e| e.name=="1.0.0.1"),cx);
                    }
                    ok
                })).unwrap();
                std::fs::write(folder.join("tests.log"), if ok { "PASS exact endpoint labels" } else { "FAIL endpoint labels" }).unwrap();
            }
            if scene == "region-search" || scene == "brand-search" {
                let brand = scene == "brand-search";
                settle(cx, &entity).await;
                send_key(cx, "ctrl-f");
                settle(cx, &entity).await;
                for key in (if brand { "youtube" } else { "cdn.orbit.test" }).chars() {
                    send_key(cx, &key.to_string());
                }
                settle(cx, &entity).await;
                let matched = cx.update(|_, app| {
                    let s = entity.read(app);
                    s.page == Page::Hosts
                        && s.view.rows.len() == 1
                        && s.host_labels.len() == 1
                        && (if brand {
                            s.view.rows[0].name == "223.5.5.5"
                                && s.host_labels[0].subtitle().as_ref() == "video.googlevideo.com"
                                && s.host_labels[0].service.is_some_and(|v| v.name == "YouTube")
                        } else {
                            s.view.rows[0].name == "8.8.8.8"
                                && s.host_labels[0].domain.as_deref() == Some("cdn.orbit.test")
                                && s.view.rows[0].detail.contains("assets.orbit.test")
                        })
                        && s.view.rows[0].rx < s.view.rx
                }).unwrap();
                let result = if matched {
                    "PASS search shows matching alias and keeps original selection total"
                } else {
                    "FAIL domain search"
                };
                std::fs::write(folder.join("tests.log"), result).unwrap();
            }
            if matches!(scene.as_str(), "regions" | "region-detail" | "brands" | "brand-detail") {
                settle(cx, &entity).await;
                let report = cx.update(|_, app| entity.update(app, |s, cx| {
                    region_report(s, &scene, cx)
                })).unwrap();
                std::fs::write(folder.join("tests.log"), report).unwrap();
            }
            if matches!(scene.as_str(), "navigator" | "service-navigator") {
                let report = navigator::exercise(cx, &entity, &folder).await;
                std::fs::write(folder.join("tests.log"), report).unwrap();
            }
            if scene == "motion" {
                let report = motion::exercise(cx, &entity, &folder).await;
                std::fs::write(folder.join("tests.log"), report).unwrap();
            }
            if scene == "readouts" {
                let report = readouts::exercise(cx, &entity, &folder);
                std::fs::write(folder.join("tests.log"), report).unwrap();
            }
            if scene=="cloud-presets" {
                let ok=cx.update(|w,app|entity.update(app,|s,cx|s.check_preset_switches(w,cx))).unwrap();
                std::fs::write(folder.join("tests.log"),if ok{"PASS R2 and Amazon configuration, Drive sign-in gate, credentials isolated"}else{"FAIL provider switch"}).unwrap();
            }
            if matches!(scene.as_str(), "cloud-devices" | "cloud-view" | "service-cloud") {
                let report=crate::cloud::exercise(cx,&entity,&scene,&folder).await;
                std::fs::write(folder.join("tests.log"),report).unwrap();
            }
            if matches!(scene.as_str(), "service-fixture" | "service-history") {
                let report = qa_service_workflow(cx, &entity).await;
                std::fs::write(folder.join("tests.log"), report).unwrap();
            }
            if matches!(
                scene.as_str(),
                "inputs"
                    | "hover"
                    | "group-check"
                    | "group-reopen"
                    | "hover-wide"
                    | "layout"
                    | "layout-reload"
                    | "drop"
                    | "live"
                    | "live-mixed"
                    | "live-burst"
                    | "selection"
                    | "cycle"
                    | "import"
                    | "preview"
                    | "problem"
                    | "present"
                    | "restore-copy"
                    | "real"
                    | "bench"
            ) {
                let report = workflow(cx, &entity, &scene).await;
                std::fs::write(folder.join("tests.log"), report).unwrap();
            }
            if no_capture(&scene) {
                let _ = cx.update(|w, _| w.remove_window());
                return;
            }
            // A keyboard workflow can finish on the first frame of a transition.
            // Only the dedicated motion fixture uses a controlled frame clock.
            if scene != "motion" {
                settle(cx, &entity).await;
            }
            if env::var_os("RUSTWIRE_QA_SCROLL").is_some()
                && let Some(report) = scrollbars::exercise(cx, &entity, &scene) {
                std::fs::write(folder.join("scroll.log"), report).unwrap();
                settle(cx, &entity).await;
            }
            let capture = cx.update(|w, cx| {
                use image::GenericImageView;
                // A delayed WM_DPICHANGED can arrive during the input workflow.
                w.set_scale_factor(scale);
                w.refresh();
                w.draw(cx).clear(cx);
                let s = entity.read(cx);
                let msg = format!(
                    "viewport={:?} scale={} plot={:?} rows={} covered={} loading={} error={}",
                    w.viewport_size(),
                    w.scale_factor(),
                    s.chart_rect.get(),
                    s.view.matches,
                    s.view.covered,
                    s.loading || s.busy,
                    !s.error.is_empty()
                );
                let image = w.render_to_image().map(|surface| {
                    let viewport = w.viewport_size();
                    surface
                        .view(
                            0,
                            0,
                            ((f32::from(viewport.width) * scale).round() as u32)
                                .min(surface.width()),
                            ((f32::from(viewport.height) * scale).round() as u32)
                                .min(surface.height()),
                        )
                        .to_image()
                });
                (image, msg)
            });
            match capture {
                Ok((Ok(image), msg)) => {
                    let path = folder.join("window.png");
                    image.save(&path).unwrap();
                    std::fs::write(folder.join("report.txt"), msg).unwrap()
                }
                Err(e) | Ok((Err(e), _)) => {
                    std::fs::write(folder.join("error.log"), format!("{e:#}")).unwrap();
                }
            }
            if matches!(scene.as_str(), "service-fixture" | "service-history" | "service-late" | "service-navigator" | "service-cloud") {
                use std::io::Write;
                let ok = close_fixture(cx, &entity).await;
                let mut log = std::fs::OpenOptions::new()
                    .append(true)
                    .open(folder.join("tests.log"))
                    .unwrap();
                writeln!(
                    log,
                    "{} close isolated handles and remove temporary history",
                    if ok { "PASS" } else { "FAIL" }
                )
                .unwrap();
            }
            let _ = cx.update(|w, _| w.remove_window());
        })
        .detach();
}

async fn close_fixture(cx: &mut AsyncWindowContext, entity: &Entity<Desktop>) -> bool {
    // End polling before the test endpoint goes away. Otherwise its final
    // wake-up can schedule a query against the intentionally closed pipe.
    let _ = cx.update(|_, cx| {
        entity.update(cx, |s, _| {
            s.monitor.subscription = None;
        })
    });
    settle(cx, entity).await;
    cx.background_spawn(async { qa_service_shutdown() }).await
}

fn region_report(s: &mut Desktop, scene: &str, cx: &mut Context<Desktop>) -> String {
    use crate::regions::Region;
    use std::fmt::Write;
    let labels = &s.host_labels;
    let rows = &s.view.rows;
    let us = rows.iter().position(|e| e.name == "8.8.8.8");
    let us_label = us.and_then(|i| labels.get(i));
    let has = |region| labels.iter().any(|v| v.region == region);
    let mut report = String::new();
    let brands = scene.starts_with("brand");
    if brands {
        for (ip, domain, service) in [
            ("8.8.8.8", "download-cdn.jetbrains.com", Some("JetBrains")),
            ("1.0.0.1", "chatgpt.com", Some("ChatGPT")),
            ("114.114.114.114", "dl.google.com", Some("Google")),
            ("2001:4860:4860::8888", "i0.hdslb.com", Some("哔哩哔哩")),
            ("203.0.113.12", "chatgpt.com.example.test", None),
        ] {
            let ok = rows.iter().zip(labels).any(|(e, l)| {
                e.name == ip
                    && l.subtitle().as_ref() == domain
                    && l.service.map(|s| s.name) == service
            });
            writeln!(
                report,
                "{} original address, domain and brand: {domain}",
                if ok { "PASS" } else { "FAIL" }
            )
            .unwrap();
        }
    }
    for (name, ok) in [
        (
            "host and region row counts match",
            s.filter.hosts && labels.len() == rows.len() && !labels.is_empty(),
        ),
        (
            "known domain appears below the address",
            us_label.and_then(|v| v.domain.as_deref())
                == Some(if brands {
                    "download-cdn.jetbrains.com"
                } else {
                    "assets.orbit.test"
                }),
        ),
        (
            "explicit no-domain subtitle, no brand for unmapped LAN address",
            rows.iter().zip(labels).any(|(e, h)| {
                e.name == "192.168.2.11"
                    && h.subtitle().as_ref() == crate::strings::hosts::no_domain()
                    && h.service.is_none()
            }),
        ),
        (
            "US SVG flag and IPv4 lookup",
            matches!(us_label.map(|v| v.region), Some(Region::Country(c)) if c.code == "US" && c.flag.as_ref().is_some_and(|image| image.format == ImageFormat::Svg)),
        ),
        (
            "private IPv4 and IPv6 marked as LAN",
            labels.iter().filter(|v| v.region == Region::Lan).count() >= 2,
        ),
        (
            "loopback, shared and reserved stay distinct",
            [Region::Loopback, Region::Shared, Region::Reserved]
                .into_iter()
                .all(has),
        ),
        (
            "public IPv6 covered",
            rows.iter()
                .zip(labels)
                .any(|(e, h)| e.name.contains(':') && matches!(h.region, Region::Country(_))),
        ),
        (
            "rank totals unchanged",
            rows.iter().map(|e| e.rx).sum::<i64>() == s.view.rx
                && rows.iter().map(|e| e.tx).sum::<i64>() == s.view.tx,
        ),
    ] {
        writeln!(report, "{} {name}", if ok { "PASS" } else { "FAIL" }).unwrap();
    }
    if scene == "brand-detail" {
        s.select_row(rows.iter().position(|e| e.name == "1.0.0.1"), cx);
    } else if scene == "region-detail" {
        s.select_row(us, cx);
    }
    report
}

pub(crate) fn send_key(cx: &mut AsyncWindowContext, raw: &str) {
    let stroke = if cfg!(target_os = "macos") {
        let key = if let Some(rest) = raw.strip_prefix("ctrl-") {
            format!("cmd-{rest}")
        } else {
            raw.to_string()
        };
        Keystroke::parse_with_os(&key, OperatingSystem::Mac)
    } else {
        Keystroke::parse_with_os(raw, OperatingSystem::Windows)
    }
    .unwrap();
    cx.update(|w, cx| w.dispatch_keystroke(stroke, cx)).unwrap();
}

pub(crate) async fn settle(cx: &mut AsyncWindowContext, entity: &Entity<Desktop>) {
    for _ in 0..500 {
        cx.background_executor()
            .timer(Duration::from_millis(30))
            .await;
        let ready = cx
            .update(|w, cx| {
                let s = entity.read(cx);
                if s.loading || s.busy || s.autostart.busy || s.transfer.working() {
                    return false;
                }
                w.refresh();
                w.draw(cx).clear(cx);
                !entity.read(cx).motion.running
            })
            .unwrap();
        if ready {
            return;
        }
    }
}

pub(crate) fn left(
    window: &mut Window,
    cx: &mut App,
    at: Point<Pixels>,
    to: Point<Pixels>,
    count: usize,
) {
    window.simulate_mouse_move(at, cx);
    window.dispatch_event(
        PlatformInput::MouseDown(MouseDownEvent {
            position: at,
            button: MouseButton::Left,
            click_count: count,
            ..Default::default()
        }),
        cx,
    );
    if at != to {
        window.dispatch_event(
            PlatformInput::MouseMove(MouseMoveEvent {
                position: to,
                pressed_button: Some(MouseButton::Left),
                ..Default::default()
            }),
            cx,
        );
    }
    window.dispatch_event(
        PlatformInput::MouseUp(MouseUpEvent {
            position: to,
            button: MouseButton::Left,
            click_count: count,
            ..Default::default()
        }),
        cx,
    );
}

async fn workflow(cx: &mut AsyncWindowContext, entity: &Entity<Desktop>, scene: &str) -> String {
    use crate::state::Transfer;
    use std::fmt::Write;
    let mut trace = String::new();
    macro_rules! verify {
        ($name:expr,$test:expr) => {{
            if scene.starts_with("live") {
                let _ = cx.update(|_, cx| {
                    let s = entity.read(cx);
                    eprintln!(
                        "QA: {} page={:?} loading={} busy={} available={} error={} seq={}",
                        $name,
                        s.page,
                        s.loading,
                        s.busy,
                        s.monitor.available,
                        !s.error.is_empty(),
                        s.monitor.status.generation
                    );
                });
            }
            settle(cx, entity).await;
            let ok = cx
                .update(|_, cx| {
                    let s = entity.read(cx);
                    let check: fn(&Desktop) -> bool = $test;
                    check(s) && !s.busy && !s.loading && s.error.is_empty()
                })
                .unwrap();
            writeln!(trace, "{} {}", if ok { "PASS" } else { "FAIL" }, $name).unwrap();
        }};
    }
    macro_rules! key {
        ($value:expr) => {{
            send_key(cx, $value);
        }};
    }
    macro_rules! click {
        ($x:expr,$y:expr,$count:expr) => {{
            cx.update(|w, cx| {
                let at = point(px($x), px($y));
                left(w, cx, at, at, $count)
            })
            .unwrap();
        }};
    }
    if matches!(scene, "group-check" | "group-reopen") {
        if scene == "group-reopen" {
            verify!("restore manual expansion without raw paths", |s| s
                .connections
                .options
                .grouped
                && s.connections.visible() == 36
                && s.connections.rendered() == 13);
            return trace;
        }
        verify!("initial flat connection list", |s| s.connections.visible()
            == 36
            && s.connections.rendered() == 36);
        key!("ctrl-g");
        verify!("group all connection rows", |s| s.connections.visible()
            == 36
            && s.connections.rendered() == 5);
        key!("down");
        key!("right");
        verify!("open first group", |s| s.connections.rendered() == 13);
        key!("down");
        verify!("select child socket", |s| s.connections.picked.is_some());
        key!("left");
        verify!("collapse selected group", |s| s.connections.rendered() == 5
            && s.connections.picked.is_none());
        key!("enter");
        verify!("toggle selected group", |s| s.connections.rendered() == 13);
        let chevron_x = cx
            .update(|window, cx| {
                let prefs = &entity.read(cx).prefs;
                28. + prefs
                    .layout
                    .sidebar(prefs.side, window.viewport_size().width.into())
            })
            .unwrap();
        click!(chevron_x, 182., 1);
        verify!("chevron closes group", |s| s.page == Page::Connections
            && s.connections.rendered() == 5);
        click!(chevron_x, 182., 1);
        verify!("chevron opens group", |s| s.page == Page::Connections
            && s.connections.rendered() == 13);
        key!("ctrl-f");
        settle(cx, entity).await;
        for letter in ["b", "r", "o", "w", "s", "e", "r"] {
            key!(letter);
        }
        settle(cx, entity).await;
        cx.update(|_, cx| {
            let m = &entity.read(cx).connections;
            writeln!(
                trace,
                "filter_length={} matches={} items={}",
                m.query.len(),
                m.visible(),
                m.rendered()
            )
            .unwrap()
        })
        .unwrap();
        verify!("search automatically opens matching group", |s| s
            .connections
            .visible()
            == 7
            && s.connections.query == "browser"
            && s.connections.rendered() == 8);
        key!("escape");
        verify!("clear search restores manual group", |s| s
            .connections
            .visible()
            == 36
            && s.connections.rendered() == 13);
        cx.background_executor()
            .timer(Duration::from_millis(200))
            .await;
        return trace;
    }
    if matches!(scene, "layout" | "layout-reload") {
        if scene == "layout" {
            key!("ctrl-6");
            verify!("adapter shortcut", |s| s.page == Page::Adapters);
            key!("ctrl-1");
            if cfg!(windows) {
                click!(1082., 21., 1);
            } else {
                key!("ctrl-shift-t");
            }
            verify!("pin window", |s| s.prefs.layout.topmost);
            key!("ctrl-b");
            verify!("collapse to side rail", |s| s.prefs.side
                && !s.prefs.layout.expanded);
            click!(31., 66., 1);
            verify!("expand side rail", |s| s.prefs.layout.expanded
                && s.prefs.layout.width == 184);
            cx.update(|w, cx| {
                left(
                    w,
                    cx,
                    point(px(192.), px(190.)),
                    point(px(232.), px(190.)),
                    1,
                )
            })
            .unwrap();
            verify!("drag side rail", |s| s.prefs.layout.width.abs_diff(224)
                <= 1);
            key!("home");
            verify!("keyboard rail minimum", |s| s.prefs.layout.width == 80);
            key!("end");
            verify!("keyboard rail maximum", |s| s.prefs.layout.width == 320);
            click!(328., 187., 2);
            verify!("reset rail width", |s| s.prefs.layout.width == 184);
            let y = cx
                .update(|_, cx| {
                    let b = entity.read(cx).chart_rect.get();
                    f32::from(b.origin.y + b.size.height) + 67.
                })
                .unwrap();
            cx.update(|w, cx| {
                left(
                    w,
                    cx,
                    point(px(604.), px(y)),
                    point(px(604.), px(y + 44.)),
                    1,
                )
            })
            .unwrap();
            verify!("resize chart", |s| s.prefs.layout.share > 600);
        } else {
            verify!("restore rail and chart", |s| s.prefs.side
                && s.prefs.layout.expanded
                && s.prefs.layout.width == 184
                && s.prefs.layout.share > 600
                && s.prefs.layout.topmost);
        }
        {
            let top = cx.update(|w, _| crate::tray::is_topmost(w)).unwrap();
            writeln!(
                trace,
                "{} native topmost flag",
                if top { "PASS" } else { "FAIL" }
            )
            .unwrap();
        }
        if scene == "layout-reload" {
            key!("ctrl-shift-t");
            verify!("unpin window", |s| !s.prefs.layout.topmost);
            let plain = cx.update(|w, _| !crate::tray::is_topmost(w)).unwrap();
            writeln!(
                trace,
                "{} native unpinned flag",
                if plain { "PASS" } else { "FAIL" }
            )
            .unwrap();
        }
        cx.background_executor()
            .timer(Duration::from_millis(250))
            .await;
        return trace;
    }
    if scene.starts_with("live") {
        eprintln!("QA: start live");
        cx.background_executor()
            .timer(Duration::from_millis(2400))
            .await;
        verify!("monitor online", |s| s.is_native()
            && s.monitor.available
            && s.monitor.ok()
            && s.view.covered > 0);
        if matches!(scene, "live-mixed" | "live-burst") {
            let before = cx
                .update(|_, cx| entity.read(cx).monitor.status.generation)
                .unwrap();
            cx.update(|_, cx| entity.update(cx, |s, cx| s.preset(0, cx)))
                .unwrap();
            verify!("unified history spans imports and local capture", |s| s
                .is_native()
                && !s.monitor.follow
                && s.view.covered > 0
                && s.current
                    .as_ref()
                    .is_some_and(|b| s.view.bounds.0 == s.library.extent(b).0));
            let totals = cx
                .update(|_, cx| {
                    let v = &entity.read(cx).view;
                    (v.rx, v.tx, v.range)
                })
                .unwrap();
            key!("ctrl-3");
            verify!("unified host dimension", |s| s.is_native()
                && s.filter.hosts);
            let unchanged = cx
                .update(|_, cx| {
                    let v = &entity.read(cx).view;
                    (v.rx, v.tx, v.range) == totals
                })
                .unwrap();
            writeln!(
                trace,
                "{} identical time and totals after dimension switch",
                if unchanged { "PASS" } else { "FAIL" }
            )
            .unwrap();
            key!("ctrl-1");
            cx.background_executor()
                .timer(Duration::from_millis(2100))
                .await;
            let updating = cx
                .update(|_, cx| {
                    let s = entity.read(cx);
                    s.monitor.ok()
                        && s.monitor.status.generation > before
                        && s.is_native()
                        && (s.view.rx, s.view.tx, s.view.range) == totals
                })
                .unwrap();
            writeln!(
                trace,
                "{} service advances without changing frozen history",
                if updating { "PASS" } else { "FAIL" }
            )
            .unwrap();
            let turns = if scene == "live-burst" { 6 } else { 1 };
            for turn in 0..turns {
                cx.update(|_, cx| {
                    entity.update(cx, |s, cx| {
                        for seconds in [0, 86400, 300] {
                            s.preset(seconds, cx);
                        }
                    })
                })
                .unwrap();
                verify!("last time range wins racing lookups", |s| s.is_native()
                    && s.monitor.follow
                    && s.view.covered > 0);
                cx.update(|_, cx| {
                    let s = entity.read(cx);
                    eprintln!(
                        "QA: turn={} native={} follow={} connected={} busy={} error={} coverage={}",
                        turn,
                        s.is_native(),
                        s.monitor.follow,
                        s.monitor.available,
                        s.busy,
                        !s.error.is_empty(),
                        s.view.covered
                    );
                })
                .unwrap();
                if turns > 1 {
                    cx.background_executor()
                        .timer(Duration::from_millis(1400))
                        .await;
                }
            }
            cx.background_executor()
                .timer(Duration::from_millis(1700))
                .await;
            verify!("live history remains scoped to this service", |s| s
                .is_native()
                && s.monitor.status.bounds.is_some_and(|(first, end)| s
                    .view
                    .range
                    .0
                    >= first
                    && (s.view.range.1 - end).abs() <= 8)
                && s.view.range.1 - s.view.range.0 <= 300
                && s.filter.app.is_none()
                && s.filter.host.is_none()
                && !s.filter.hosts);
            return trace;
        }
        #[cfg(windows)]
        {
            let icons = cx
                .update(|_, cx| entity.read(cx).live_icons.count())
                .unwrap();
            writeln!(trace, "in-memory native window icons={icons}").unwrap();
        }
        let before = cx
            .update(|_, cx| entity.read(cx).monitor.status.generation)
            .unwrap();
        cx.background_executor()
            .timer(Duration::from_millis(2400))
            .await;
        let after = cx
            .update(|_, cx| entity.read(cx).monitor.status.generation)
            .unwrap();
        writeln!(
            trace,
            "{} subscribe delta={}",
            if after > before { "PASS" } else { "FAIL" },
            after.saturating_sub(before)
        )
        .unwrap();
        cx.update(|w, cx| entity.update(cx, |s, cx| s.change_page(Page::Adapters, w, cx)))
            .unwrap();
        verify!("separate adapters", |s| s.page == Page::Adapters
            && s.monitor.status.interfaces.iter().any(|nic| nic.valid));
        key!("ctrl-1");
        verify!("return to live history", |s| s.is_native()
            && s.page == Page::History);
        key!("down");
        settle(cx, entity).await;
        verify!("selection pauses follow", |s| s.selected.is_some()
            && !s.monitor.follow);
        key!("escape");
        key!("end");
        verify!("resume timeline", |s| s.monitor.follow);
        key!("=");
        verify!("zoom around live edge", |s| s.monitor.follow
            && s.preset == 150
            && s.view.range.1 - s.view.range.0 == 150);
        key!("right");
        verify!("pin stops live advance", |s| !s.monitor.follow
            && s.pinned.is_some());
        key!("escape");
        verify!("clear pin without moving time", |s| !s.monitor.follow
            && s.pinned.is_none()
            && s.view.range.1 - s.view.range.0 == 150);
        key!("end");
        settle(cx, entity).await;
        key!("ctrl-3");
        verify!("native host totals protected", |s| s.view.matches > 0
            && (!s.monitor.legacy()
                || s.view.rx == 0
                || s.view.rows.iter().any(|e| e.host.is_none())
                || s.view.more));
        key!("ctrl-2");
        verify!("native application view", |s| s.view.matches > 0
            && !s.filter.hosts);
        key!("ctrl-4");
        cx.background_executor()
            .timer(Duration::from_millis(1500))
            .await;
        verify!("system connection snapshot", |s| s.page
            == Page::Connections
            && s.connections.visible() > 0
            && s.connections.table.missing == 0);
        key!("space");
        settle(cx, entity).await;
        verify!("pause connections", |s| s.connections.paused);
        let flat = cx
            .update(|_, cx| entity.read(cx).connections.visible())
            .unwrap();
        key!("ctrl-g");
        settle(cx, entity).await;
        let intact = cx
            .update(|_, cx| {
                let m = &entity.read(cx).connections;
                m.visible() == flat && m.rendered() > 0 && m.rendered() <= flat
            })
            .unwrap();
        writeln!(
            trace,
            "{} live grouping preserves socket count",
            if intact { "PASS" } else { "FAIL" }
        )
        .unwrap();
        key!("ctrl-g");
        verify!("return to flat sockets", |s| s.connections.paused
            && !s.connections.options.grouped
            && s.connections.visible() == s.connections.rendered());
        key!("down");
        settle(cx, entity).await;
        verify!("select connection", |s| s.connections.picked.is_some());
        key!("escape");
        key!("ctrl-1");
        verify!("exit connection page", |s| s.page == Page::History);
        key!("ctrl-5");
        settle(cx, entity).await;
        verify!("open network events", |s| s.page == Page::Events);
        verify!("quota usage available", |s| s.alerts.feed.month_bytes > 0);
        eprintln!("QA: tray");
        let tray_ok = cx
            .update(|w, cx| {
                entity.update(cx, |s, _| {
                    let tray = crate::tray::Tray::attach(w);
                    let ok = tray.as_ref().is_some_and(|t| t.update("RustWire"));
                    s.monitor.tray = tray;
                    ok
                })
            })
            .unwrap();
        writeln!(
            trace,
            "{} create/update tray icon",
            if tray_ok { "PASS" } else { "FAIL" }
        )
        .unwrap();
        key!("ctrl-1");
        return trace;
    }
    if scene == "drop" {
        cx.update(|w, cx| {
            let path = entity
                .read(cx)
                .library
                .root
                .parent()
                .unwrap()
                .join("backup");
            let paths = ExternalPaths([path].into_iter().collect());
            let position = point(px(150.), px(180.));
            w.dispatch_event(
                PlatformInput::FileDrop(FileDropEvent::Entered { position, paths }),
                cx,
            );
            w.dispatch_event(
                PlatformInput::FileDrop(FileDropEvent::Pending { position }),
                cx,
            );
            w.dispatch_event(
                PlatformInput::FileDrop(FileDropEvent::Submit { position }),
                cx,
            );
        })
        .unwrap();
        verify!("drop enters preview without importing", |s| matches!(
            s.transfer,
            Transfer::Ready(_)
        ) && s.page
            == Page::Settings);
        return trace;
    }
    if scene == "problem" {
        verify!("preflight error", |s| matches!(
            s.transfer,
            Transfer::Problem(_)
        ));
        return trace;
    }
    if matches!(scene, "preview" | "cycle" | "import") {
        verify!("preflight ready", |s| matches!(
            s.transfer,
            Transfer::Ready(_)
        ));
        if scene == "preview" {
            return trace;
        }
        cx.update(|w, cx| entity.update(cx, |s, cx| s.publish(w, cx)))
            .unwrap();
        verify!("import completed", |s| matches!(
            s.transfer,
            Transfer::Complete(_)
        ) && s.current.is_some()
            && s.view.rx > 0);
        if scene == "cycle" {
            // Only mutate the local disposable fixture created by the UI test.
            let admitted = cx
                .update(|_, cx| {
                    let s = entity.read(cx);
                    s.library.root.ends_with("importcycle/Library")
                        && s.library.batches.len() == 1
                        && s.current.is_some()
                })
                .unwrap();
            if !admitted {
                trace.push_str("FAIL missing dedicated synthetic fixture\n");
                return trace;
            }
            cx.update(|w, cx| {
                entity.update(cx, |s, cx| {
                    s.toggle_batch(s.current.clone().unwrap(), w, cx)
                })
            })
            .unwrap();
            verify!("withdraw", |s| s.current.is_none()
                && s.library.batches.first().is_some_and(|b| b.withdrawn));
            cx.update(|w, cx| {
                entity.update(cx, |s, cx| {
                    if let Some(b) = s.library.batches.first().filter(|b| b.withdrawn) {
                        s.toggle_batch(b.clone(), w, cx)
                    }
                })
            })
            .unwrap();
            verify!("restore", |s| s.current.is_some()
                && s.view.rx > 0
                && s.view.covered == 300);
        }
        return trace;
    }
    verify!("startup", |s| s.current.is_some()
        && s.view.covered > 0
        && s.view.matches > 0);
    if scene == "present" {
        let ticks = std::rc::Rc::new(std::cell::RefCell::new(Vec::new()));
        let interval = cx
            .update(|w, cx| {
                let hz = w.refresh_interval(cx);
                request_frames(w, entity.clone(), ticks.clone());
                hz
            })
            .unwrap();
        for _ in 0..100 {
            cx.background_executor()
                .timer(Duration::from_millis(100))
                .await;
            if ticks.borrow().len() >= 160 {
                break;
            }
        }
        let ticks = ticks.borrow();
        let mut gaps = ticks
            .windows(2)
            .skip(11)
            .map(|pair| pair[1].duration_since(pair[0]).as_secs_f64() * 1000.)
            .collect::<Vec<_>>();
        gaps.sort_by(f64::total_cmp);
        writeln!(
            trace,
            "requested 160 GPUI frames, observed {} callbacks; display interval {interval:?}",
            ticks.len()
        )
        .unwrap();
        if let Some(p95) = gaps.get(gaps.len() * 95 / 100) {
            writeln!(
                trace,
                "interval ms: median {:.2} p95 {:.2} max {:.2}",
                gaps[gaps.len() / 2],
                p95,
                gaps[gaps.len() - 1]
            )
            .unwrap();
        }
        return trace;
    }
    if scene == "bench" {
        let begin = std::time::Instant::now();
        let count = 120;
        for i in 0..count {
            cx.update(|w, cx| {
                let b = entity.read(cx).chart_rect.get();
                w.simulate_mouse_move(
                    b.origin + point(b.size.width * (i as f32 / count as f32), px(20.)),
                    cx,
                );
                w.draw(cx).clear(cx);
            })
            .unwrap()
        }
        writeln!(
            trace,
            "{} in-process frame builds in {:?}",
            count,
            begin.elapsed()
        )
        .unwrap();
        return trace;
    }
    if scene == "restore-copy" {
        let admitted = cx
            .update(|_, cx| {
                let s = entity.read(cx);
                s.library.root.ends_with("restore-copy/Library")
                    && s.library.batches.len() == 2
                    && s.current.is_some()
            })
            .unwrap();
        if !admitted {
            trace.push_str("FAIL requires two independent copies\n");
            return trace;
        }
        let batch = cx
            .update(|_, cx| entity.read(cx).current.clone().unwrap())
            .unwrap();
        cx.update(|w, cx| entity.update(cx, |s, cx| s.toggle_batch(batch.clone(), w, cx)))
            .unwrap();
        verify!("other batch remains readable", |s| s.current.is_some()
            && s.view.covered > 0
            && s.library.batches.iter().filter(|b| b.withdrawn).count() == 1);
        cx.update(|w, cx| {
            entity.update(cx, |s, cx| {
                if let Some(b) = s
                    .library
                    .batches
                    .iter()
                    .find(|b| b.key == batch.key && b.withdrawn)
                {
                    s.toggle_batch(b.clone(), w, cx)
                }
            })
        })
        .unwrap();
        verify!("both batches restored", |s| s.view.covered > 0
            && s.library.batches.iter().all(|b| !b.withdrawn));
        return trace;
    }
    if scene == "real" {
        cx.update(|_, cx| {
            let s = entity.read(cx);
            writeln!(
                trace,
                "latest rows={} loaded_icons={} coverage={}s",
                s.view.matches,
                s.icons.len(),
                s.view.covered
            )
            .unwrap();
        })
        .unwrap();
        key!("down");
        settle(cx, entity).await;
        verify!("metadata", |s| s.selected == Some(0)
            && s.detail.as_ref().is_some_and(|d| d.as_ref().is_ok_and(
                |details| details.iter().any(|(_, r)| r.peers > 0)
            )));
        key!("escape");
        key!("0");
        verify!("all time", |s| s.view.range == s.view.bounds
            && s.view.rx > 0);
        key!("ctrl-3");
        verify!("hosts", |s| s.filter.hosts && !s.view.rows.is_empty());
        key!("end");
        verify!("latest", |s| s.preset == 300 && s.view.covered > 0);
        return trace;
    }
    if matches!(scene, "inputs" | "hover" | "hover-wide") {
        cx.update(|w, cx| {
            let s = entity.read(cx);
            let plot = s.plot();
            let bounds = s.chart_rect.get();
            let x = if scene == "hover-wide" {
                let point = plot
                    .points
                    .iter()
                    .filter(|p| p.intervals > 1)
                    .max_by_key(|p| p.bytes_in)
                    .unwrap();
                ((point.time - plot.range.0) as f64 / (plot.range.1 - plot.range.0) as f64) as f32
                    + 0.000001
            } else {
                0.422
            };
            for xpos in [0.8, 0.05, x] {
                w.simulate_mouse_move(bounds.origin + point(bounds.size.width * xpos, px(24.)), cx);
            }
        })
        .unwrap();
        for _ in 0..40 {
            cx.background_executor()
                .timer(Duration::from_millis(25))
                .await;
            if cx
                .update(|_, cx| !entity.read(cx).probe.rows.is_empty())
                .unwrap()
            {
                break;
            }
        }
        verify!("hover leaders match chosen point", |s| {
            let rows = &s.probe.rows;
            rows.len() == 5
                && rows.windows(2).all(|pair| pair[0].1 >= pair[1].1)
                && s.hover_sample().is_some_and(|p| {
                    rows.iter().map(|r| r.1).sum::<f64>() <= p.bytes_in as f64 + p.bytes_out as f64
                })
        });
        if scene != "inputs" {
            return trace;
        }
    }
    cx.update(|w, cx| {
        let b = entity.read(cx).chart_rect.get();
        left(
            w,
            cx,
            b.origin + point(b.size.width * 0.22, px(20.)),
            b.origin + point(b.size.width * 0.59, px(20.)),
            1,
        );
    })
    .unwrap();
    verify!("drag to select", |s| s.pinned.is_some()
        && s.probe.rows.is_empty()
        && (109..=113).contains(&s.view.covered)
        && s.plot().covered == 300);
    if scene == "selection" {
        return trace;
    }
    key!("escape");
    verify!("clear selection", |s| s.pinned.is_none()
        && s.view.covered == 300);
    key!("right");
    verify!("pin one bucket", |s| s.view.covered == 1
        && s.pinned.is_some());
    key!("shift-right");
    verify!("advance ten buckets", |s| s.view.range.0
        == s.plot().range.0 + 10);
    key!("escape");
    settle(cx, entity).await;
    cx.update(|w, cx| {
        let b = entity.read(cx).chart_rect.get();
        let center = b.origin + point(b.size.width * 0.5, px(20.));
        w.dispatch_event(
            PlatformInput::Scroll(ScrollEvent {
                position: center,
                delta: ScrollDelta::Lines(point(0., 1.)),
                ..Default::default()
            }),
            cx,
        );
    })
    .unwrap();
    verify!("wheel zoom", |s| s.view.covered < 300
        && s.view.covered > 30);
    key!("end");
    verify!("latest", |s| s.view.covered == 300);
    click!(88., 62., 1);
    verify!("app tab", |s| s.page == Page::Apps && !s.filter.hosts);
    click!(142., 62., 1);
    verify!("host tab", |s| s.page == Page::Hosts && s.filter.hosts);
    key!("ctrl-1");
    verify!("history shortcut", |s| s.page == Page::History);
    key!("ctrl-2");
    verify!("app shortcut", |s| s.page == Page::Apps);
    key!("ctrl-1");
    settle(cx, entity).await;
    let y = cx
        .update(|_, cx| {
            let b = entity.read(cx).chart_rect.get();
            f32::from(b.origin.y + b.size.height) + 160.
        })
        .unwrap();
    click!(140., y, 1);
    verify!("row click", |s| s.selected == Some(0) && s.panel);
    click!(140., y, 2);
    verify!("row double-click", |s| s.scope.is_some()
        && s.filter.hosts
        && s.view.matches == 2);
    key!("escape");
    verify!("remove filter", |s| s.scope.is_none() && !s.filter.hosts);
    key!("ctrl-f");
    settle(cx, entity).await;
    for key in ["o", "r", "b", "i", "t"] {
        key!(key);
    }
    verify!("type search", |s| s.view.matches == 1
        && s.filter.search.eq_ignore_ascii_case("orbit"));
    key!("escape");
    verify!("escape search", |s| s.view.matches == 16
        && s.filter.search.is_empty());
    key!("ctrl-f");
    settle(cx, entity).await;
    for key in ["o", "r", "b", "i", "t", ".", "t", "e", "s", "t"] {
        key!(key);
    }
    verify!("domain search switches to hosts", |s| s.filter.hosts
        && s.view.matches == 1);
    key!("escape");
    key!("ctrl-2");
    key!("ctrl-1");
    settle(cx, entity).await;
    key!("ctrl-f");
    settle(cx, entity).await;
    for key in [":", "8", "4", "4", "3"] {
        key!(key);
    }
    verify!("port query", |s| s.filter.port == Some(8443)
        && s.view.matches == 4);
    key!("escape");
    key!("ctrl-l");
    settle(cx, entity).await;
    // This coordinate is on the range bar, relative to the painted plot.
    let y = cx
        .update(|_, cx| {
            let b = entity.read(cx).chart_rect.get();
            f32::from(b.origin.y + b.size.height) + 39.
        })
        .unwrap();
    click!(
        if crate::strings::english() {
            280.
        } else {
            319.
        },
        y,
        1
    );
    verify!("open calendar", |s| s.custom);
    if cx.update(|_, cx| entity.read(cx).custom).unwrap() {
        click!(854., 428., 1);
        click!(925., 428., 1);
        click!(460., 171., 1);
        verify!("apply dates", |s| !s.custom
            && s.view.range.1 - s.view.range.0 >= 86400);
    }
    key!("ctrl-l");
    key!("0");
    verify!("full range", |s| s.view.matches == 190 && s.view.more);
    let (x, y) = cx
        .update(|w, cx| {
            let b = entity.read(cx).chart_rect.get();
            (
                f32::from(w.viewport_size().width) - 77.,
                f32::from(b.origin.y + b.size.height) + 96.,
            )
        })
        .unwrap();
    click!(x, y, 1);
    verify!("paging", |s| s.filter.page == 1 && s.view.rows.len() == 40);
    key!("ctrl-l");
    key!("end");
    verify!("reset", |s| s.view.matches == 16 && s.page == Page::History);
    trace
}

fn request_frames(
    window: &Window,
    entity: Entity<Desktop>,
    ticks: std::rc::Rc<std::cell::RefCell<Vec<std::time::Instant>>>,
) {
    window.on_next_frame(move |w, cx| {
        ticks.borrow_mut().push(std::time::Instant::now());
        let n = ticks.borrow().len();
        let b = entity.read(cx).chart_rect.get();
        w.simulate_mouse_move(
            b.origin + point(b.size.width * (n as f32 / 165.), px(16.)),
            cx,
        );
        if n < 160 {
            request_frames(w, entity, ticks)
        }
    })
}

/// No screenshots or row contents in this run. Only exercise the app's own
/// offscreen drawing and read-only live queries; never start a service action.
async fn soak(
    cx: &mut AsyncWindowContext,
    entity: &Entity<Desktop>,
    folder: &std::path::Path,
    seconds: u64,
) {
    use std::{io::Write, time::Instant};
    let cycle = env::var("RUSTWIRE_QA_VIEW").as_deref() == Ok("service-cycle");
    let path = folder.join("view.csv");
    let Ok(mut log) = std::fs::File::create_new(&path) else {
        return;
    };
    if writeln!(
        log, "seconds,page,service_generation,online,coverage,query_error,visible_rows,render_us,queue_drops,lost,unsaved,pending,commit_lag_s,written,phase,native,delayed,unexpected"
    ).is_err() {
        return;
    }
    let started = Instant::now();
    let mut previous = 0;
    let pages = [
        Page::History,
        Page::Apps,
        Page::Hosts,
        Page::Connections,
        Page::Adapters,
        Page::Events,
    ];
    while started.elapsed().as_secs() < seconds {
        cx.background_executor()
            .timer(Duration::from_millis(1000))
            .await;
        let elapsed = started.elapsed().as_secs();
        let current = if cycle {
            (elapsed / 5) as usize % 12
        } else {
            (elapsed / 300) as usize % pages.len()
        };
        if current != previous {
            previous = current;
            if cx
                .update(|w, cx| {
                    entity.update(cx, |s, cx| {
                        if cycle {
                            qa_service_cycle_step(current, s, w, cx);
                            return;
                        }
                        s.change_page(pages[current], w, cx);
                        if current == 0 {
                            s.preset(300, cx)
                        }
                    })
                })
                .is_err()
            {
                break;
            }
        }
        let stable = cycle && elapsed % 5 >= 2;
        let data = cx.update(|w, cx| {
            let before = Instant::now();
            w.refresh();
            w.draw(cx).clear(cx);
            let elapsed = before.elapsed().as_micros();
            let s = entity.read(cx);
            let count = match s.page {
                Page::Connections => s.connections.visible(),
                Page::Adapters => s.monitor.status.interfaces.len(),
                Page::Events => s.alerts.feed.items.len(),
                _ => s.view.matches,
            };
            let service = &s.monitor.status;
            format!(
                "{:?},{},{},{},{},{},{},{},{},{},{},{},{},{},{},{},{}",
                s.page,
                s.monitor.status.generation,
                u8::from(s.monitor.ok()),
                s.view.covered,
                u8::from(!s.error.is_empty()),
                count,
                elapsed,
                service.dropped,
                service.lost,
                service.unsaved.map(|x| x.to_string()).unwrap_or_default(),
                service.pending.map(|x| x.to_string()).unwrap_or_default(),
                service
                    .committed_at
                    .map(|t| (service.at - t).to_string())
                    .unwrap_or_default(),
                service.stored_rows,
                current,
                u8::from(s.is_native()),
                u8::from(s.monitor.delayed),
                u8::from(stable && !qa_service_cycle_matches(current, s))
            )
        });
        let Ok(data) = data else { break };
        if writeln!(log, "{elapsed},{data}").is_err() {
            break;
        }
    }
}

#[cfg(all(windows, feature = "ui-qa"))]
async fn qa_service_late(cx: &mut AsyncWindowContext, entity: &Entity<Desktop>) -> String {
    crate::qa_service::late(cx, entity).await
}
#[cfg(not(windows))]
async fn qa_service_late(_cx: &mut AsyncWindowContext, _entity: &Entity<Desktop>) -> String {
    "SKIP service simulation is Windows-only".into()
}
#[cfg(all(windows, feature = "ui-qa"))]
async fn qa_service_workflow(cx: &mut AsyncWindowContext, entity: &Entity<Desktop>) -> String {
    crate::qa_service::workflow(cx, entity).await
}
#[cfg(not(windows))]
async fn qa_service_workflow(_cx: &mut AsyncWindowContext, _entity: &Entity<Desktop>) -> String {
    "SKIP service simulation is Windows-only".into()
}
#[cfg(all(windows, feature = "ui-qa"))]
fn qa_service_shutdown() -> bool {
    crate::qa_service::shutdown().is_ok()
}
#[cfg(not(windows))]
fn qa_service_shutdown() -> bool {
    true
}
#[cfg(all(windows, feature = "ui-qa"))]
fn qa_service_cycle_step(step: usize, s: &mut Desktop, w: &mut Window, cx: &mut Context<Desktop>) {
    crate::qa_service::cycle_step(step, s, w, cx)
}
#[cfg(not(windows))]
fn qa_service_cycle_step(
    _step: usize,
    _s: &mut Desktop,
    _w: &mut Window,
    _cx: &mut Context<Desktop>,
) {
}
#[cfg(all(windows, feature = "ui-qa"))]
fn qa_service_cycle_matches(step: usize, s: &Desktop) -> bool {
    crate::qa_service::cycle_matches(step, s)
}
#[cfg(not(windows))]
fn qa_service_cycle_matches(_step: usize, _s: &Desktop) -> bool {
    false
}

#[cfg(test)]
mod tests {
    use super::{check_fixture, no_capture};

    #[test]
    fn only_an_isolated_synthetic_library_can_be_captured() {
        let tmp = tempfile::tempdir().unwrap();
        let root = tmp.path().join("Library");
        std::fs::create_dir(&root).unwrap();
        assert!(check_fixture(&root).is_err());
        let key = "a".repeat(64);
        std::fs::write(tmp.path().join("synthetic-fixture.txt"), &key).unwrap();
        std::fs::write(root.join(format!("glasswire-{key}.sqlite")), []).unwrap();
        assert!(check_fixture(&root).is_ok());
        std::fs::write(root.join("other.withdrawn"), []).unwrap();
        assert!(check_fixture(&root).is_err());
        for scene in [
            "live",
            "live-mac",
            "live-mac-record",
            "live-mac-background",
            "live-mac-peer",
            "live-mixed",
            "live-burst",
            "live-soak",
            "real",
            "restore-copy",
        ] {
            assert!(no_capture(scene))
        }
        assert!(!no_capture("inputs"));
    }
}
