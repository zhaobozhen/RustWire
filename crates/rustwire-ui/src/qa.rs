//! In-process GPUI snapshots for synthetic fixtures. Excluded from the shipping binary.
use crate::state::{Desktop, Page};
use gpui::*;
use std::{env, path::PathBuf, time::Duration};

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
        .unwrap_or(1.0);
    let theme = if env::var("RUSTWIRE_QA_DARK").is_ok() {
        2
    } else {
        1
    };
    let scene = env::var("RUSTWIRE_QA_VIEW").unwrap_or_default();
    let executor = cx.background_executor().clone();
    let desired = window_size(window.viewport_size());
    window.resize(desired);
    window
        .spawn(cx, async move |cx| {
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
            cx.update(|window, cx| {
                entity.update(cx, |s, cx| {
                    s.prefs.theme = theme;
                    s.apply_theme(window, cx);
                    match scene.as_str() {
                        "events" | "rules" | "event-small" | "vault" => {
                            use rustwire_core::{Alert, Backup, Kind, Policy};
                            s.monitor.available = true;
                            s.monitor.started = true;
                            s.monitor.status.version = env!("CARGO_PKG_VERSION").into();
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
                        "connections" | "conn-detail" => {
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
                                    key: SocketKey {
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
                                        0
                                    } else if i % 5 == 0 {
                                        2
                                    } else {
                                        5
                                    },
                                    bytes: (i % 3 == 1).then(|| rustwire_core::Bytes {
                                        rx: 42920 * i as u64,
                                        tx: 15400,
                                    }),
                                };
                                data.rows.push(row)
                            }
                            if scene == "conn-detail" {
                                s.connections.picked = data.rows.first().cloned();
                            }
                            s.connections.replace(data, true);
                            s.page = Page::Connections;
                        }
                        "dashboard" | "nics" => {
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
                            if scene == "nics" {
                                s.page = Page::Adapters
                            }
                        }
                        "details" => {
                            s.select_row(Some(0), cx);
                        }
                        "side" => s.prefs.side = true,
                        "hosts" => s.change_page(Page::Hosts, window, cx),
                        "apps" => s.change_page(Page::Apps, window, cx),
                        "settings" => s.change_page(Page::Settings, window, cx),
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
                            s.date_error = "起点应早于终点".into()
                        }
                        "custom" => s.begin_custom(window, cx),
                        "hover" => s.hover = Some(0.42),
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
            for _ in 0..3 {
                executor.timer(Duration::from_millis(110)).await;
                cx.update(|w, cx| {
                    w.set_scale_factor(scale);
                    w.refresh();
                    w.draw(cx).clear(cx)
                })
                .unwrap();
            }
            if matches!(
                scene.as_str(),
                "inputs"
                    | "drop"
                    | "live"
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
            if scene.starts_with("live") || matches!(scene.as_str(), "real" | "restore-copy") {
                let _ = cx.update(|w, _| w.remove_window());
                return;
            }
            let capture = cx.update(|w, cx| {
                use image::GenericImageView;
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
            let _ = cx.update(|w, _| w.remove_window());
        })
        .detach();
}

async fn settle(cx: &mut AsyncWindowContext, entity: &Entity<Desktop>) {
    for _ in 0..500 {
        cx.background_executor()
            .timer(Duration::from_millis(30))
            .await;
        let ready = cx
            .update(|w, cx| {
                let s = entity.read(cx);
                if s.loading || s.busy || s.transfer.working() {
                    return false;
                }
                w.refresh();
                w.draw(cx).clear(cx);
                true
            })
            .unwrap();
        if ready {
            return;
        }
    }
}

fn left(window: &mut Window, cx: &mut App, at: Point<Pixels>, to: Point<Pixels>, count: usize) {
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
            cx.update(|w, cx| w.dispatch_keystroke(Keystroke::parse($value).unwrap(), cx))
                .unwrap();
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
    if scene == "live" {
        cx.background_executor()
            .timer(Duration::from_millis(2400))
            .await;
        verify!("monitor online", |s| s.is_native()
            && s.monitor.available
            && s.monitor.ok()
            && s.view.covered > 0);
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
            && s.detail
                .as_ref()
                .is_some_and(|d| d.as_ref().is_ok_and(|r| r.peers > 0)));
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
    click!(319., y, 1);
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
