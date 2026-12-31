use super::{Desktop, Page};
use gpui::*;
use rustwire_collector::{
    connections::{Connection, Snapshot, SnapshotSource, SocketKey, SocketState},
    macos::{Observation, ProcessSample},
};
use rustwire_core::{Bytes, Process};
use std::{fmt::Write, time::Duration};

pub(super) fn states(s: &mut Desktop, w: &mut Window, cx: &mut Context<Desktop>, scene: &str) {
    s.accent_note = "合成数据 · 窗口状态".into();
    match scene {
        "mac-events" => s.change_page(Page::Events, w, cx),
        "mac-stopped" => {
            s.monitor.stopped = true;
            s.page = Page::Adapters;
        }
        "mac-loading" => {
            s.page = Page::Connections;
            s.connections.loading = true;
        }
        "mac-start" => {
            s.current = None;
            s.view = Default::default();
            s.library.batches.clear();
            s.page = Page::Settings;
        }
        "mac-views" => fixtures(s, w, cx, scene),
        _ => {
            s.change_page(Page::Settings, w, cx);
            s.monitor.record.latest.bounds = Some((1_798_626_300, 1_798_626_600));
            s.monitor.diagnostics = scene == "mac-health";
            s.monitor.record.keep = scene == "mac-keep";
        }
    }
}

pub(super) async fn view_switches(cx: &mut AsyncWindowContext, entity: &Entity<Desktop>) -> String {
    let mut report = String::new();
    let compact = cx
        .update(|w, _| w.viewport_size().width < px(800.))
        .unwrap();
    let click = |cx: &mut AsyncWindowContext, x| {
        cx.update(|w, app| {
            let at = point(px(x), px(119.));
            super::left(w, app, at, at, 1);
        })
        .unwrap();
    };
    click(cx, if compact { 88. } else { 128. });
    check(
        cx,
        entity,
        &mut report,
        "select processes from connection toolbar",
        |s| s.connections.in_process_view(),
    )
    .await;
    click(cx, if compact { 129. } else { 208. });
    check(cx, entity, &mut report, "same toolbar reaches map", |s| {
        s.connections.in_map() && !s.connections.in_process_view()
    })
    .await;
    click(cx, 47.);
    check(
        cx,
        entity,
        &mut report,
        "same toolbar restores the socket list",
        |s| {
            !s.connections.in_map()
                && !s.connections.in_process_view()
                && s.connections.visible() > 0
        },
    )
    .await;
    super::send_key(cx, "ctrl-5");
    check(
        cx,
        entity,
        &mut report,
        "native events explain unavailability",
        |s| s.page == Page::Events && !s.monitor.available,
    )
    .await;
    super::send_key(cx, "escape");
    check(
        cx,
        entity,
        &mut report,
        "keyboard returns to loaded history",
        |s| s.page == Page::History,
    )
    .await;
    report
}

pub(super) fn fixtures(
    desktop: &mut Desktop,
    window: &mut Window,
    cx: &mut Context<Desktop>,
    scene: &str,
) {
    desktop.page = Page::Connections;
    let mut table = Snapshot::default();
    let mut processes = Vec::new();
    for (index, label) in [
        "Orbit",
        "飞帆云盘",
        "RiverChat",
        "Paper Plane",
        "Aurora Studio",
        "Atlas Update",
        "Mosaic",
        "星河音乐",
    ]
    .iter()
    .enumerate()
    {
        let path = match (scene, index) {
            ("mac-icons", 0) => "/Applications/RustWire.app/Contents/MacOS/RustWire".into(),
            ("mac-icons", 1) => {
                "/Applications/RustWire.app/Contents/Helpers/Worker.app/Contents/MacOS/Worker"
                    .into()
            }
            _ => format!("/Applications/{label}.app/Contents/MacOS/{label}"),
        };
        let app = Process {
            pid: index as u32 + 1020,
            created: 1_788_000_000_000_000 + index as u64,
            path,
        };
        let speed = (index != 7).then_some(Bytes {
            rx: 7_320_400 / (1 + index as u64).pow(3),
            tx: 240_000 / (1 + index as u64),
        });
        let sockets = 2 + index % 4;
        for offset in 0..sockets {
            let udp = offset == 1;
            table.rows.push(Connection {
                key: SocketKey {
                    source: SnapshotSource::MacNettop,
                    pid: app.pid,
                    birth: app.created,
                    local: format!("192.0.2.9:{}", 50_000 + index * 10 + offset)
                        .parse()
                        .unwrap(),
                    remote: (!udp).then(|| format!("203.0.113.{}:443", index + 1).parse().unwrap()),
                    protocol: if udp { 17 } else { 6 },
                },
                app: app.clone(),
                state: if udp {
                    SocketState::Udp
                } else {
                    SocketState::Established
                },
                bytes: if offset == 0 { speed } else { None },
            });
        }
        processes.push(ProcessSample {
            app,
            label: label.to_string(),
            speed,
            sockets,
        });
    }
    if scene == "mac-fault" {
        desktop
            .connections
            .apply_snapshot(Err(std::io::ErrorKind::PermissionDenied.into()));
    } else {
        desktop.connections.apply_snapshot(Ok(Observation {
            measured: None,
            table,
            processes,
            at: rustwire_core::now(),
            interval: Some(Duration::from_secs(1)),
        }));
    }
    if matches!(scene, "mac-processes" | "mac-icons") {
        desktop.show_processes(window, cx);
    }
}

async fn check(
    cx: &mut AsyncWindowContext,
    entity: &Entity<Desktop>,
    report: &mut String,
    name: &str,
    ready: impl Fn(&Desktop) -> bool,
) {
    for _ in 0..100 {
        cx.background_executor()
            .timer(Duration::from_millis(60))
            .await;
        if cx
            .update(|window, app| {
                window.refresh();
                window.draw(app).clear(app);
                ready(entity.read(app))
            })
            .unwrap_or(false)
        {
            writeln!(report, "PASS {name}").unwrap();
            return;
        }
    }
    writeln!(report, "FAIL {name}").unwrap();
}

pub(super) async fn follow_peer(
    cx: &mut AsyncWindowContext,
    entity: &Entity<Desktop>,
    folder: &std::path::Path,
) -> String {
    let mut report = String::new();
    check(
        cx,
        entity,
        &mut report,
        "second desktop follows the other writer",
        |s| {
            s.monitor.record.peer
                && !s.monitor.record.active()
                && s.monitor.ok()
                && s.monitor.follow
                && s.is_native()
                && !s.busy
                && s.view.covered > 0
        },
    )
    .await;
    let first = cx.update(|_, app| entity.read(app).view.range.1).unwrap();
    check(
        cx,
        entity,
        &mut report,
        "read-only history advances after commit",
        |s| {
            s.view.range.1 > first
                && s.error.is_empty()
                && !s.busy
                && s.monitor.record.latest.committed.is_some()
        },
    )
    .await;
    let paused = cx
        .update(|w, app| {
            entity.update(app, |s, cx| {
                s.toggle_recording(w, cx);
                s.monitor.follow = false;
                s.view.range.1
            })
        })
        .unwrap();
    check(
        cx,
        entity,
        &mut report,
        "pausing this desktop does not stop the writer",
        |s| {
            s.monitor.record.peer
                && !s.monitor.record.active()
                && s.view.range.1 == paused
                && s.monitor
                    .record
                    .latest
                    .bounds
                    .is_some_and(|(_, end)| end > paused)
        },
    )
    .await;
    cx.update(|_, app| entity.update(app, |s, cx| s.preset(300, cx)))
        .unwrap();
    check(
        cx,
        entity,
        &mut report,
        "jump to the latest confirmed range",
        |s| s.monitor.follow && !s.busy && s.view.range.1 > paused,
    )
    .await;
    std::fs::write(folder.join("reader-ready"), "ready").unwrap();
    check(
        cx,
        entity,
        &mut report,
        "writer exit freezes the final commit without takeover",
        |s| {
            !s.monitor.record.peer
                && !s.monitor.record.active()
                && !s.monitor.follow
                && !s.monitor.ok()
                && !s.busy
                && s.error.is_empty()
                && s.monitor
                    .record
                    .latest
                    .bounds
                    .is_some_and(|(_, end)| end == s.view.range.1)
        },
    )
    .await;
    report
}

pub(super) async fn recording(cx: &mut AsyncWindowContext, entity: &Entity<Desktop>) -> String {
    use rustwire_core::observation::TrafficKind;
    let mut report = String::new();
    let change =
        |cx: &mut AsyncWindowContext,
         operation: fn(&mut Desktop, &mut Window, &mut Context<Desktop>)| {
            cx.update(|window, app| {
                entity.update(app, |desktop, cx| operation(desktop, window, cx))
            })
            .unwrap();
        };
    change(cx, |desktop, window, cx| {
        desktop.toggle_recording(window, cx)
    });
    check(
        cx,
        entity,
        &mut report,
        "real local history starts without an imported batch",
        |desktop| {
            desktop.is_native()
                && desktop.page == Page::History
                && desktop.monitor.follow
                && !desktop.monitor.available
                && desktop.library.batches.is_empty()
                && desktop.view.covered > 0
                && desktop.error.is_empty()
        },
    )
    .await;
    let end = cx.update(|_, app| entity.read(app).view.range.1).unwrap();
    check(
        cx,
        entity,
        &mut report,
        "history keeps advancing",
        |desktop| {
            desktop.view.range.1 > end
                && desktop.monitor.record.latest.writes > 1
                && !desktop.view.rows.is_empty()
        },
    )
    .await;
    check(
        cx,
        entity,
        &mut report,
        "native images on application rows",
        |desktop| {
            desktop
                .view
                .rows
                .iter()
                .any(|entry| desktop.row_icon(entry).is_some())
        },
    )
    .await;
    change(cx, |desktop, window, cx| {
        desktop.change_page(Page::Connections, window, cx)
    });
    fn comparable(row: &Connection) -> bool {
        row.bytes.is_some_and(|bytes| bytes.total() > 0)
            && row.key.birth > 0
            && row.app.path.starts_with('/')
            && TrafficKind::identify(row.key.local, row.key.remote) == TrafficKind::External
    }
    check(
        cx,
        entity,
        &mut report,
        "connection has a committed external interval",
        |desktop| {
            desktop.monitor.record.latest.committed.is_some()
                && desktop.connections.table.rows.iter().any(comparable)
        },
    )
    .await;
    change(cx, |desktop, window, cx| {
        desktop.connections.picked = desktop
            .connections
            .table
            .rows
            .iter()
            .find(|row| comparable(row))
            .cloned();
        desktop.connection_key("enter", window, cx);
    });
    check(
        cx,
        entity,
        &mut report,
        "connection to matching application and endpoint with icon",
        |desktop| {
            desktop.page == Page::History
                && !desktop.busy
                && desktop.error.is_empty()
                && desktop
                    .scope
                    .as_ref()
                    .is_some_and(|row| desktop.row_icon(row).is_some())
                && desktop.filter.app.is_some()
                && desktop.filter.host.is_some()
                && desktop.filter.port.is_some()
                && desktop.filter.protocol.is_some()
                && desktop.view.rows.len() == 1
                && desktop.view.rows[0].host == desktop.filter.host
                && (desktop.view.rx > 0 || desktop.view.tx > 0)
        },
    )
    .await;
    change(cx, |desktop, window, cx| {
        desktop.show_recorded(TrafficKind::External, window, cx)
    });
    change(cx, |desktop, window, cx| {
        desktop.monitor.follow = false;
        desktop.change_page(Page::Hosts, window, cx);
    });
    check(
        cx,
        entity,
        &mut report,
        "observed hosts with exact totals",
        |desktop| {
            desktop.page == Page::Hosts
                && desktop.filter.hosts
                && !desktop.busy
                && desktop.error.is_empty()
                && desktop.host_labels.len() == desktop.view.rows.len()
                && desktop
                    .host_labels
                    .iter()
                    .all(|host| !host.region.name().is_empty() && host.domain.is_none())
                && desktop.view.rows.iter().any(|row| row.host.is_some())
                && desktop
                    .view
                    .points
                    .iter()
                    .map(|point| point.bytes_in)
                    .sum::<i64>()
                    == desktop.view.rx
                && desktop
                    .view
                    .points
                    .iter()
                    .map(|point| point.bytes_out)
                    .sum::<i64>()
                    == desktop.view.tx
        },
    )
    .await;
    change(cx, |desktop, window, cx| {
        desktop.show_recorded(TrafficKind::Loopback, window, cx);
    });
    check(
        cx,
        entity,
        &mut report,
        "loopback is a separate source",
        |desktop| {
            desktop.is_native()
                && desktop.error.is_empty()
                && !desktop.busy
                && desktop.current.as_ref().is_some_and(|batch| {
                    matches!(
                        batch.origin,
                        crate::monitor::Origin::Observed(_, TrafficKind::Loopback)
                    )
                })
        },
    )
    .await;
    change(cx, |desktop, window, cx| {
        desktop.show_recorded(TrafficKind::External, window, cx)
    });
    change(cx, |desktop, window, cx| {
        desktop.toggle_recording(window, cx)
    });
    check(
        cx,
        entity,
        &mut report,
        "stop leaves confirmed history readable",
        |desktop| {
            !desktop.monitor.record.active()
                && desktop.is_native()
                && desktop.view.covered > 0
                && desktop.error.is_empty()
                && !desktop.busy
        },
    )
    .await;
    change(cx, |desktop, _, cx| {
        let (start, end) = desktop.view.range;
        if let Some(sample) = desktop
            .view
            .points
            .iter()
            .max_by_key(|point| point.bytes_in.saturating_add(point.bytes_out))
        {
            let position = ((sample.time - start) as f32 + 0.5) / (end - start).max(1) as f32;
            desktop.graph_pointer(position, cx);
        }
    });
    check(
        cx,
        entity,
        &mut report,
        "hover ranks applications with icons and original bytes",
        |desktop| {
            let Some(point) = desktop.hover_sample() else {
                return false;
            };
            desktop
                .probe
                .rows
                .iter()
                .any(|(entry, _)| desktop.row_icon(entry).is_some())
                && desktop
                    .probe
                    .rows
                    .iter()
                    .map(|(_, bytes)| *bytes)
                    .sum::<f64>()
                    <= point.bytes_in as f64 + point.bytes_out as f64
        },
    )
    .await;
    change(cx, |desktop, window, cx| {
        desktop.change_page(Page::Apps, window, cx)
    });
    check(
        cx,
        entity,
        &mut report,
        "application drilldown after stop",
        |desktop| {
            desktop.page == Page::Apps
                && !desktop.busy
                && desktop.error.is_empty()
                && desktop
                    .view
                    .rows
                    .iter()
                    .any(|row| desktop.row_icon(row).is_some())
        },
    )
    .await;
    change(cx, |desktop, _, cx| {
        let index = desktop
            .view
            .rows
            .iter()
            .position(|row| desktop.row_icon(row).is_some());
        desktop.select_row(index, cx);
    });
    check(
        cx,
        entity,
        &mut report,
        "application details keep native image after stop",
        |desktop| {
            desktop
                .selected
                .and_then(|i| desktop.view.rows.get(i))
                .is_some_and(|row| desktop.row_icon(row).is_some())
                && matches!(desktop.detail, Some(Ok(_)))
        },
    )
    .await;
    change(cx, |desktop, window, cx| {
        let item = desktop
            .selected
            .and_then(|i| desktop.view.rows.get(i))
            .cloned();
        desktop.drill(item, window, cx);
    });
    check(
        cx,
        entity,
        &mut report,
        "app to host after stop",
        |desktop| {
            !desktop.busy
                && desktop.filter.app.is_some()
                && desktop
                    .scope
                    .as_ref()
                    .is_some_and(|row| desktop.row_icon(row).is_some())
                && desktop.filter.hosts
                && desktop.view.rows.iter().any(|row| row.host.is_some())
        },
    )
    .await;
    change(cx, |desktop, window, cx| {
        desktop.change_page(Page::Connections, window, cx);
        desktop.show_processes(window, cx);
        desktop.load_library(Some(desktop.library.root.clone()), None, window, cx);
    });
    check(
        cx,
        entity,
        &mut report,
        "reload preserves processes and confirmed history",
        |desktop| {
            !desktop.loading
                && !desktop.busy
                && desktop.is_native()
                && !desktop.monitor.follow
                && !desktop.monitor.record.active()
                && desktop.page == Page::Connections
                && desktop.connections.in_process_view()
                && desktop.view.covered > 0
        },
    )
    .await;
    change(cx, |desktop, window, cx| {
        desktop.change_page(Page::Apps, window, cx);
    });
    check(
        cx,
        entity,
        &mut report,
        "application images after read-only reload",
        |desktop| {
            desktop.page == Page::Apps
                && !desktop.busy
                && !desktop.filter.hosts
                && desktop
                    .view
                    .rows
                    .iter()
                    .any(|row| desktop.row_icon(row).is_some())
        },
    )
    .await;
    report
}

pub(super) async fn exercise(
    cx: &mut AsyncWindowContext,
    entity: &Entity<Desktop>,
    live: bool,
) -> String {
    let mut report = String::new();
    let key = |cx: &mut AsyncWindowContext, name| {
        cx.update(|window, app| window.dispatch_keystroke(Keystroke::parse(name).unwrap(), app))
            .unwrap();
    };
    if live {
        key(cx, "cmd-6");
        check(
            cx,
            entity,
            &mut report,
            "adapter intervals without service",
            |desktop| {
                desktop.page == Page::Adapters
                    && desktop
                        .monitor
                        .status
                        .interfaces
                        .iter()
                        .any(|nic| nic.valid)
                    && !desktop.monitor.available
                    && desktop.monitor.status.bounds.is_none()
            },
        )
        .await;
        key(cx, "cmd-4");
        check(
            cx,
            entity,
            &mut report,
            "nettop socket and process snapshots",
            |desktop| {
                desktop.page == Page::Connections
                    && desktop.connections.process_count() > 0
                    && desktop
                        .connections
                        .table
                        .rows
                        .iter()
                        .any(|row| row.bytes.is_some() && row.key.birth > 0)
            },
        )
        .await;
        check(
            cx,
            entity,
            &mut report,
            "local connection icons loaded",
            |desktop| {
                desktop
                    .connections
                    .table
                    .rows
                    .iter()
                    .any(|row| desktop.live_icons.has_process(&row.app))
            },
        )
        .await;
        cx.update(|window, app| entity.update(app, |s, cx| s.show_map(true, window, cx)))
            .unwrap();
        check(
            cx,
            entity,
            &mut report,
            "real connection map reconciles matched sockets without capturing addresses",
            crate::connections::map::qa::reconciles,
        )
        .await;
        key(cx, "space");
        check(
            cx,
            entity,
            &mut report,
            "pause connection updates",
            |desktop| desktop.connections.paused && !desktop.connections.loading,
        )
        .await;
        key(cx, "escape");
        check(
            cx,
            entity,
            &mut report,
            "map closes to same paused snapshot",
            |s| s.connections.paused && !s.connections.in_map(),
        )
        .await;
        key(cx, "space");
        check(
            cx,
            entity,
            &mut report,
            "fresh baseline on resume",
            |desktop| {
                !desktop.connections.paused
                    && !desktop.connections.loading
                    && desktop.connections.process_count() > 0
                    && desktop
                        .connections
                        .table
                        .rows
                        .iter()
                        .all(|row| row.bytes.is_none())
            },
        )
        .await;
        key(cx, "cmd-,");
        check(cx, entity, &mut report, "settings shortcut", |desktop| {
            desktop.page == Page::Settings
        })
        .await;
        cx.update(|window, app| {
            entity.update(app, |desktop, cx| desktop.toggle_observation(window, cx))
        })
        .unwrap();
        check(
            cx,
            entity,
            &mut report,
            "stop clears in-memory observations",
            |desktop| {
                desktop.monitor.stopped
                    && desktop.monitor.subscription.is_none()
                    && desktop.monitor.samples.is_empty()
                    && desktop.connections.process_count() == 0
                    && desktop.connections.table.rows.is_empty()
            },
        )
        .await;
        key(cx, "cmd-1");
        check(
            cx,
            entity,
            &mut report,
            "offline history after stop",
            |desktop| {
                desktop.page == Page::History
                    && !desktop.is_native()
                    && desktop.view.covered > 0
                    && desktop.error.is_empty()
            },
        )
        .await;
        cx.update(|window, app| {
            entity.update(app, |desktop, cx| desktop.toggle_observation(window, cx))
        })
        .unwrap();
        check(
            cx,
            entity,
            &mut report,
            "restart with archive still selected",
            |desktop| !desktop.monitor.stopped && desktop.monitor.started && !desktop.is_native(),
        )
        .await;
    } else {
        if std::env::var("RUSTWIRE_QA_VIEW").as_deref() == Ok("mac-icons") {
            check(
                cx,
                entity,
                &mut report,
                "bundled icon reused for helper only",
                |desktop| {
                    let rows = &desktop.connections.table.rows;
                    [0, 2]
                        .iter()
                        .all(|&i| desktop.live_icons.has_process(&rows[i].app))
                        && !desktop.live_icons.has_process(&rows[5].app)
                },
            )
            .await;
        }
        key(cx, "down");
        key(cx, "enter");
        check(
            cx,
            entity,
            &mut report,
            "drill into exact process",
            |desktop| !desktop.connections.in_process_view() && desktop.connections.visible() == 2,
        )
        .await;
        key(cx, "escape");
        check(
            cx,
            entity,
            &mut report,
            "return to process ranking",
            |desktop| {
                desktop.connections.in_process_view() && desktop.connections.process_count() == 8
            },
        )
        .await;
    }
    report
}
