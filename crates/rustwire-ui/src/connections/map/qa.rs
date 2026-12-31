//! Static addresses are fixtures for the offline lookup only. Never connect
//! to them. Only synthetic scenes may export frames.
use super::{geo, paint};
use crate::{
    qa::{left, send_key, settle},
    state::{Desktop, Page},
};
use gpui::*;
use rustwire_collector::connections::{
    Connection, Snapshot, SnapshotSource, SocketKey, SocketState,
};
use rustwire_core::{Bytes, Process};
use std::{fmt::Write, path::Path};

const UTC: i64 = 1798708980;

pub(crate) fn fixtures(s: &mut Desktop, w: &mut Window, cx: &mut Context<Desktop>, scene: &str) {
    s.accent_note = "合成数据 · 连接地图".into();
    s.page = Page::Connections;
    let mut table = Snapshot::default();
    for (i, (remote, rx, tx)) in [
        ("8.8.8.8", 1_762_402, 310_415),
        ("1.66.0.1", 957_171, 0),
        ("2.96.0.1", 422_336, 0),
        ("3.0.0.1", 0, 258_240),
        ("1.0.0.1", 24_000, 75_168),
        ("4.201.0.1", 128_200, 0),
        ("1.6.0.1", 0, 31_300),
        ("4.167.0.1", 0, 0),
        ("3.96.0.1", 0, 0),
        ("2.48.0.1", 0, 0),
        ("::ffff:8.8.8.8", 0, 0),
        ("192.168.1.3", 120, 0),
        ("::1", 900, 900),
        ("100.64.0.2", 0, 0),
        ("", 0, 0),
    ]
    .into_iter()
    .enumerate()
    {
        let pid = 100 + i as u32;
        let udp = i % 3 == 2;
        let app = Process {
            pid,
            created: 1798708970000000,
            path: if udp { "Orbit".into() } else { "Studio".into() },
        };
        table.rows.push(Connection {
            rtt_us: match i {
                0 => Some(124_000),
                1 => Some(28_000),
                3 => Some(53_000),
                4 => Some(126_000),
                6 => Some(93_000),
                9 => Some(283_000),
                10 => Some(178_000),
                _ => None,
            },
            key: SocketKey {
                source: SnapshotSource::MacNettop,
                pid,
                birth: app.created,
                local: format!("192.0.2.11:{}", 40000 + i).parse().unwrap(),
                remote: remote
                    .parse()
                    .ok()
                    .map(|ip| std::net::SocketAddr::new(ip, 443)),
                protocol: if udp { 17 } else { 6 },
            },
            app,
            state: if remote.is_empty() {
                SocketState::Listen
            } else if udp {
                SocketState::Udp
            } else {
                SocketState::Established
            },
            bytes: (i != 7 && i != 10).then_some(Bytes { rx, tx }),
        });
    }
    if scene == "world-many" {
        for n in 1..=35 {
            let mut entry = table.rows[0].clone();
            entry.key.local.set_port(50000 + n);
            entry.key.remote.as_mut().unwrap().set_port(440 + n);
            entry.app.path = format!("Catalog {n:02}");
            entry.app.pid += n as u32;
            entry.key.pid = entry.app.pid;
            table.rows.push(entry);
        }
    }
    let model = &mut s.connections;
    #[cfg(target_os = "macos")]
    {
        model.mac.processes = table
            .rows
            .iter()
            .map(|row| rustwire_collector::macos::ProcessSample {
                app: row.app.clone(),
                label: row.app_name().into(),
                speed: row.bytes,
                sockets: 1,
            })
            .collect();
    }
    model.map.preview = Some((UTC, 0.20));
    model.map.manual = geo::lookup("Asia/Shanghai");
    model.paused = scene == "world-paused";
    model.replace(table, true);
    model.updated = UTC;
    if scene == "world-empty" {
        model.search("pid:111");
    }
    if scene == "world-fault" {
        model.replace(Snapshot::default(), false);
        model.fault = Some(crate::strings::connections::not_updated());
    }
    cx.set_reduce_motion(scene == "world-static");
    s.show_map(true, w, cx);
}

pub(crate) fn reconciles(s: &Desktop) -> bool {
    let c = &s.connections;
    let m = &c.map;
    m.shown
        && m.minute.is_some()
        && m.sky.is_some()
        && m.input.is_none()
        && m.aggregate.is_none()
        && m.world.is_some()
        && m.data.total() == c.visible()
        && m.data.mapped
            == m.data
                .routes
                .iter()
                .map(|route| route.sockets())
                .sum::<usize>()
        && m.data
            .routes
            .iter()
            .all(|route| route.measured <= route.sockets() && route.sockets() != 0)
}

async fn wait(cx: &mut AsyncWindowContext, entity: &Entity<Desktop>) {
    for _ in 0..100 {
        settle(cx, entity).await;
        if cx.update(|_, app| reconciles(entity.read(app))).unwrap() {
            break;
        }
    }
}

fn check(report: &mut String, name: &str, ok: bool) {
    writeln!(report, "{} {name}", if ok { "PASS" } else { "FAIL" }).unwrap();
}

pub(crate) async fn exercise(
    cx: &mut AsyncWindowContext,
    entity: &Entity<Desktop>,
    scene: &str,
    folder: &Path,
) -> String {
    let mut report = String::new();
    wait(cx, entity).await;
    cx.update(|w, app| {
        let s = entity.read(app);
        let c = &s.connections;
        let m = &c.map;
        check(
            &mut report,
            "all filtered rows accounted for, both layers ready",
            reconciles(s),
        );
        let bounds = m.viewport.get();
        check(
            &mut report,
            "world fills majority of workspace",
            bounds.size.width > w.viewport_size().width * 0.88
                && bounds.size.height > w.viewport_size().height * 0.50,
        );
        check(
            &mut report,
            "map and controls share theme",
            m.dark == Some(s.prefs.theme == 2),
        );
        match scene {
            "world-many" => check(
                &mut report,
                "all rows in long region",
                m.data.route("US").is_some_and(|r| r.sockets() == 37),
            ),
            "world-fault" => check(
                &mut report,
                "failed source has no routes",
                c.fault.is_some() && m.data.total() == 0,
            ),
            "world-empty" => check(
                &mut report,
                "private traffic counted but no public arcs",
                m.data.total() == 1 && m.data.lan == 1 && m.data.routes.is_empty(),
            ),
            _ => {
                check(
                    &mut report,
                    "public and unlocated groups stay separate",
                    m.data.mapped == 11
                        && m.data.routes.len() == 10
                        && m.data.lan == 1
                        && m.data.loopback == 1
                        && m.data.other == 1
                        && m.data.missing == 1,
                );
                check(
                    &mut report,
                    "per-country counts and partial speeds",
                    m.data.route("US").is_some_and(|r| {
                        r.sockets() == 2 && r.measured == 1 && r.rx == 1762402 && r.tx == 310415
                    }),
                );
                check(
                    &mut report,
                    "only positive live traffic animates",
                    m.progress(c.paused, app.reduce_motion()).is_some()
                        != matches!(scene, "world-static" | "world-paused"),
                );
                check(
                    &mut report,
                    "RTT uses measured TCP sockets, not rates or UDP",
                    !m.hide_rtt
                        && m.data.route("US").and_then(|r| r.median_rtt_us) == Some(151_000)
                        && m.data.route("JP").and_then(|r| r.median_rtt_us) == Some(28_000)
                        && m.data
                            .route("GB")
                            .is_some_and(|r| r.median_rtt_us.is_none()),
                );
                check(
                    &mut report,
                    "paused and reduced-motion scenes are static",
                    !m.animate(true, false) && !m.animate(false, true),
                );
            }
        }
    })
    .unwrap();
    if scene == "world-stale" {
        cx.update(|_, app| {
            entity.update(app, |s, cx| {
                let m = &mut s.connections.map;
                m.preview = Some((UTC + 3, 0.20));
                check(
                    &mut report,
                    "expire live RTT but preserve a paused snapshot",
                    !m.current(false) && m.current(true) && m.data.route("US").is_some(),
                );
                cx.notify();
            })
        })
        .unwrap();
    }
    if matches!(scene, "world-keys" | "world-rtt-off") {
        let toggle = cx
            .update(|_, app| {
                let rect = entity.read(app).connections.map.viewport.get();
                let offset = if rect.size.width > px(903.) {
                    173.
                } else {
                    121.
                };
                point(rect.right() - px(offset), rect.top() - px(23.))
            })
            .unwrap();
        for hidden in [true, false] {
            cx.update(|w, app| left(w, app, toggle, toggle, 1)).unwrap();
            settle(cx, entity).await;
            check(
                &mut report,
                "RTT toggle preserves the same measured snapshot",
                cx.update(|_, app| {
                    let m = &entity.read(app).connections.map;
                    m.hide_rtt == hidden
                        && m.data.route("US").and_then(|r| r.median_rtt_us) == Some(151_000)
                })
                .unwrap(),
            );
            if scene == "world-rtt-off" {
                break;
            }
        }
    }
    if matches!(
        scene,
        "world-hover" | "world-popup" | "world-many" | "world-theme"
    ) {
        popup_checks(cx, entity, scene, &mut report).await;
    }
    if matches!(scene, "world-focus" | "world-keys") {
        cx.update(|w, app| {
            let rect = entity.read(app).connections.map.viewport.get();
            let pos = paint::project(rect, geo::lookup("US").unwrap());
            left(w, app, pos, pos, 1);
        })
        .unwrap();
        settle(cx, entity).await;
        cx.background_executor()
            .timer(std::time::Duration::from_millis(175))
            .await;
        check(
            &mut report,
            "mouse selects remote marker",
            cx.update(|_, app| entity.read(app).connections.map.selected == Some("US"))
                .unwrap(),
        );
    }
    if scene == "world-keys" {
        send_key(cx, "down");
        check(
            &mut report,
            "next country from keyboard",
            cx.update(|_, app| entity.read(app).connections.map.selected == Some("JP"))
                .unwrap(),
        );
        send_key(cx, "space");
        check(
            &mut report,
            "space pauses map",
            cx.update(|_, app| entity.read(app).connections.paused)
                .unwrap(),
        );
        send_key(cx, "escape");
        send_key(cx, "escape");
        check(
            &mut report,
            "escape clears focus then returns to list",
            cx.update(|_, app| {
                let c = &entity.read(app).connections;
                !c.in_map() && c.visible() == 15 && !c.visible.is_empty()
            })
            .unwrap(),
        );
        cx.update(|w, app| entity.update(app, |s, cx| s.show_map(true, w, cx)))
            .unwrap();
        wait(cx, entity).await;
        let rect = cx
            .update(|_, app| entity.read(app).connections.map.viewport.get())
            .unwrap();
        let origin_button = point(rect.right() - px(48.), rect.bottom() + px(19.5));
        cx.update(|w, app| left(w, app, origin_button, origin_button, 1))
            .unwrap();
        settle(cx, entity).await;
        check(
            &mut report,
            "arming origin picker does not change the recorded data",
            cx.update(|_, app| {
                let s = entity.read(app);
                s.connections.map.picking && reconciles(s)
            })
            .unwrap(),
        );
        cx.update(|w, app| left(w, app, rect.center(), rect.center(), 1))
            .unwrap();
        settle(cx, entity).await;
        check(
            &mut report,
            "click moves origin in projection space",
            cx.update(|_, app| {
                let m = &entity.read(app).connections.map;
                !m.picking
                    && m.origin()
                        .is_some_and(|p| p.lon.abs() < 0.1 && p.lat.abs() < 0.1)
            })
            .unwrap(),
        );
        let old_sky = cx
            .update(|_, app| {
                entity.update(app, |s, cx| {
                    let m = &mut s.connections.map;
                    m.preview = Some((UTC + 43200, 0.2));
                    cx.notify();
                    m.sky.clone()
                })
            })
            .unwrap();
        for _ in 0..50 {
            settle(cx, entity).await;
            let ready = cx
                .update(|_, app| entity.read(app).connections.map.minute == Some(UTC / 60 + 720))
                .unwrap();
            if ready {
                break;
            }
        }
        check(
            &mut report,
            "paused day layer refresh leaves frozen connection totals intact",
            cx.update(|_, app| {
                let s = entity.read(app);
                let m = &s.connections.map;
                s.connections.paused
                    && m.data.mapped == 11
                    && m.minute == Some(UTC / 60 + 720)
                    && old_sky
                        .as_ref()
                        .zip(m.sky.as_ref())
                        .is_some_and(|(old, new)| old.as_bytes(0) != new.as_bytes(0))
            })
            .unwrap(),
        );
        send_key(cx, "ctrl-f");
        settle(cx, entity).await;
        for key in ["u", "d", "p"] {
            send_key(cx, key);
        }
        wait(cx, entity).await;
        check(
            &mut report,
            "search filters sockets and map together",
            cx.update(|_, app| {
                let s = entity.read(app);
                reconciles(s)
                    && s.connections.query == "udp"
                    && s.connections.map.data.total() == 5
                    && s.connections
                        .map
                        .data
                        .routes
                        .iter()
                        .all(|r| r.median_rtt_us.is_none())
            })
            .unwrap(),
        );
    }
    if scene == "world-motion" {
        frames(cx, entity, folder, &mut report).await;
    }
    report
}

async fn popup_checks(
    cx: &mut AsyncWindowContext,
    entity: &Entity<Desktop>,
    scene: &str,
    report: &mut String,
) {
    let code = if scene == "world-hover" { "JP" } else { "US" };
    let (pos, rect) = cx
        .update(|w, app| {
            let m = &entity.read(app).connections.map;
            let node = m.data.route(code).unwrap();
            let pos = paint::project(m.viewport.get(), node.at);
            let rect = m.popup_bounds(node);
            w.simulate_mouse_move(pos, app);
            (pos, rect)
        })
        .unwrap();
    settle(cx, entity).await;
    cx.background_executor()
        .timer(std::time::Duration::from_millis(175))
        .await;
    let ready=cx.update(|_,app|{
        let m=&entity.read(app).connections.map;
        m.focused().is_some_and(|r|r.country.code==code) && m.selected.is_none()
            && m.visible_members().all(|c|matches!(crate::regions::Region::locate(c.key.remote.unwrap().ip()), crate::regions::Region::Country(country) if country.code==code))
    }).unwrap();
    check(
        report,
        "hover reveals only the region's current sockets",
        ready,
    );
    let first = rect.origin + point(px(65.), px(65.));
    for i in 1..=10 {
        let to = pos + (first - pos) * (i as f32 / 10.);
        cx.update(|w, app| w.simulate_mouse_move(to, app)).unwrap();
    }
    settle(cx, entity).await;
    check(
        report,
        "pointer can enter the floating connections list",
        cx.update(|_, app| entity.read(app).connections.map.focus() == Some(code))
            .unwrap(),
    );
    if scene == "world-hover" {
        send_key(cx, "escape");
        settle(cx, entity).await;
        check(
            report,
            "escape dismisses hover before the map",
            cx.update(|_, app| {
                let c = &entity.read(app).connections;
                c.in_map() && c.map.focus().is_none()
            })
            .unwrap(),
        );
        cx.update(|w, app| w.simulate_mouse_move(pos, app)).unwrap();
        settle(cx, entity).await;
        cx.background_executor()
            .timer(std::time::Duration::from_millis(175))
            .await;
        return;
    }
    if scene == "world-many" {
        let drag = cx
            .update(|w, app| {
                let handle = entity
                    .read(app)
                    .connections
                    .map
                    .popup_scroll
                    .0
                    .borrow()
                    .base_handle
                    .clone();
                crate::qa::scrollbars::drag(w, app, &handle)
            })
            .unwrap();
        report.push_str(&drag);
        cx.update(|w, app| {
            w.dispatch_event(
                PlatformInput::Scroll(ScrollEvent {
                    position: first,
                    delta: ScrollDelta::Pixels(point(px(0.), px(-380.))),
                    ..Default::default()
                }),
                app,
            );
        })
        .unwrap();
        settle(cx, entity).await;
        check(
            report,
            "wheel scrolls popup independently",
            cx.update(|_, app| {
                let m = &entity.read(app).connections.map;
                m.focus() == Some(code)
                    && m.popup_scroll.0.borrow().base_handle.offset().y < px(-50.)
            })
            .unwrap(),
        );
        return;
    }
    if scene == "world-theme" {
        let dark = cx
            .update(|w, app| {
                entity.update(app, |s, cx| {
                    let dark = s.prefs.theme == 1;
                    s.prefs.theme = if dark { 2 } else { 1 };
                    s.apply_theme(w, cx);
                    dark
                })
            })
            .unwrap();
        for _ in 0..75 {
            settle(cx, entity).await;
            if cx
                .update(|_, app| entity.read(app).connections.map.dark == Some(dark))
                .unwrap()
            {
                break;
            }
        }
        check(
            report,
            "theme switches in place with open popup",
            cx.update(|_, app| {
                let m = &entity.read(app).connections.map;
                m.dark == Some(dark)
                    && m.focus() == Some(code)
                    && m.sky.as_ref().is_some_and(|sky| {
                        let data = sky.as_bytes(0).unwrap();
                        if dark { data[0] < 100 } else { data[0] > 170 }
                    })
            })
            .unwrap(),
        );
        return;
    }
    let pin = point(rect.right() - px(51.), rect.top() + px(20.));
    cx.update(|w, app| left(w, app, pin, pin, 1)).unwrap();
    settle(cx, entity).await;
    cx.update(|w, app| w.simulate_mouse_move(pos + point(px(0.), px(140.)), app))
        .unwrap();
    check(
        report,
        "pin keeps the card open away from marker",
        cx.update(|_, app| entity.read(app).connections.map.selected == Some(code))
            .unwrap(),
    );
    let expected = cx
        .update(|w, app| {
            let key = entity
                .read(app)
                .connections
                .map
                .visible_members()
                .next()
                .map(|v| v.key.clone());
            left(w, app, first, first, 1);
            key
        })
        .unwrap();
    settle(cx, entity).await;
    check(
        report,
        "clicking a socket opens matching list details",
        cx.update(|_, app| {
            let c = &entity.read(app).connections;
            !c.in_map()
                && c.picked.as_ref().map(|c| &c.key) == expected.as_ref()
                && expected.is_some()
                && !c.stale
        })
        .unwrap(),
    );
}

async fn frames(
    cx: &mut AsyncWindowContext,
    entity: &Entity<Desktop>,
    folder: &Path,
    report: &mut String,
) {
    use image::GenericImageView;
    let capture = std::env::var_os("RUSTWIRE_QA_FRAMES").is_some();
    let mut previous = None;
    let mut changed = 0;
    let mut timings = Vec::new();
    for i in 0..if capture { 180 } else { 60 } {
        let (frame, micros) = cx
            .update(|w, app| {
                entity.update(app, |s, cx| {
                    s.connections.map.preview = Some((UTC, i as f32 / 30.));
                    cx.notify();
                });
                w.refresh();
                let start = std::time::Instant::now();
                w.draw(app).clear(app);
                let micros = start.elapsed().as_micros();
                let image = (capture || i % 15 == 0).then(|| {
                    let raw = w.render_to_image().unwrap();
                    let size = w.viewport_size();
                    let width = (f32::from(size.width) * w.scale_factor()).round() as u32;
                    let height = (f32::from(size.height) * w.scale_factor()).round() as u32;
                    raw.view(0, 0, width.min(raw.width()), height.min(raw.height()))
                        .to_image()
                });
                (image, micros)
            })
            .unwrap();
        timings.push(micros);
        if let Some(image) = frame {
            if previous.as_ref().is_some_and(|last| last != &image) {
                changed += 1;
            }
            if capture {
                image.save(folder.join(format!("map-{i:03}.png"))).unwrap();
            }
            previous = Some(image);
        }
    }
    check(report, "motion changes rendered frame", changed >= 3);
    timings.sort_unstable();
    writeln!(
        report,
        "frame preparation us n={} median={} p95={}",
        timings.len(),
        timings[timings.len() / 2],
        timings[timings.len() * 95 / 100]
    )
    .unwrap();
}
