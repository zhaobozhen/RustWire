//! End-to-end, deliberately unavailable in shipping builds. The only
//! writable client here targets a separate, fixed-name *test* pipe served by
//! this PID. A missing, closed or dropped test endpoint must never fall back.
use crate::state::{Desktop, Page};
use anyhow::{Context as _, Result, ensure};
use gpui::{AppContext, AsyncWindowContext, Context, Entity, Window};
use rustwire_core::{Kind, Operation, Reply, Request};
use rustwire_service::engine::fixture::Simulation;
use std::{
    env,
    fmt::Write,
    sync::{Arc, OnceLock, Weak},
    time::Duration,
};

static BUS: OnceLock<Weak<Simulation>> = OnceLock::new();

pub fn start() -> Result<Option<Arc<Simulation>>> {
    if env::var_os("RUSTWIRE_QA_DIR").is_some()
        && matches!(
            env::var("RUSTWIRE_QA_VIEW").as_deref(),
            Ok("service-fixture"
                | "service-cloud"
                | "service-navigator"
                | "service-history"
                | "service-soak"
                | "service-late"
                | "service-cycle")
        )
    {
        let sim = Arc::new(Simulation::start()?);
        if env::var("RUSTWIRE_QA_VIEW").as_deref() == Ok("service-late") {
            sim.disconnect();
        }
        ensure!(BUS.set(Arc::downgrade(&sim)).is_ok(), "测试后端已初始化");
        Ok(Some(sim))
    } else {
        Ok(None)
    }
}

pub fn shutdown() -> Result<()> {
    BUS.get()
        .and_then(Weak::upgrade)
        .context("隔离服务不存在")?
        .shutdown()
}

pub fn call(req: Request) -> Result<Reply> {
    if let Some(weak) = BUS.get() {
        return weak.upgrade().context("测试后端已关闭")?.call(req);
    }
    if env::var_os("RUSTWIRE_QA_DIR").is_some() {
        let live = env::var("RUSTWIRE_QA_VIEW").is_ok_and(|s| s.starts_with("live"));
        ensure!(
            live && read_only(&req),
            "合成测试不访问实际服务，联动测试只读"
        );
    }
    rustwire_ipc::call(req)
}

fn read_only(req: &Request) -> bool {
    matches!(
        req,
        Request::Status
            | Request::SyncIndex
            | Request::SyncPage(_)
            | Request::Subscribe { .. }
            | Request::History(_)
            | Request::HistoryPage { .. }
            | Request::Detail { .. }
            | Request::Coverage
            | Request::Overview
            | Request::Alerts { .. }
            | Request::Vault
            | Request::Rates { .. }
    )
}

fn change(
    cx: &mut AsyncWindowContext,
    entity: &Entity<Desktop>,
    op: impl FnOnce(&mut Desktop, &mut Window, &mut Context<Desktop>),
) {
    cx.update(|w, cx| entity.update(cx, |s, cx| op(s, w, cx)))
        .unwrap();
}

async fn wait(
    cx: &mut AsyncWindowContext,
    entity: &Entity<Desktop>,
    ready: impl Fn(&Desktop) -> bool,
) -> bool {
    for n in 0..200 {
        cx.background_executor()
            .timer(Duration::from_millis(40))
            .await;
        if cx
            .update(|w, cx| {
                if n % 5 == 0 {
                    w.refresh();
                    w.draw(cx).clear(cx);
                }
                ready(entity.read(cx))
            })
            .unwrap_or(false)
        {
            return true;
        }
    }
    false
}

pub fn late_status(s: &Desktop) -> bool {
    s.monitor.started && !s.monitor.available && !s.loading
}

pub async fn late(cx: &mut AsyncWindowContext, entity: &Entity<Desktop>) -> String {
    let mut out = String::new();
    if !wait(cx, entity, late_status).await {
        return "FAIL initial unavailable state".into();
    }
    let Some(sim) = BUS.get().and_then(Weak::upgrade) else {
        return "FAIL no simulation".into();
    };
    let archive = cx
        .update(|_, cx| entity.read(cx).current.is_some())
        .unwrap();
    if archive {
        change(cx, entity, |s, w, cx| s.change_page(Page::Hosts, w, cx));
    }
    writeln!(out, "PASS start while backend unavailable").unwrap();
    if !cx
        .background_spawn(async move { sim.reconnect().is_ok() })
        .await
    {
        return "FAIL simulated backend restart".into();
    }
    let ok = wait(cx, entity, |s| {
        s.monitor.ok()
            && !s.busy
            && if archive {
                s.is_native() && s.page == Page::Hosts && s.view.covered > 0
            } else {
                s.is_native() && s.monitor.follow && s.view.covered == 300
            }
    })
    .await;
    writeln!(
        out,
        "{} {}",
        if ok { "PASS" } else { "FAIL" },
        if archive {
            "attach live records without leaving the active history page"
        } else {
            "open live view when first data becomes available"
        }
    )
    .unwrap();
    out
}

pub fn fixture_connections() -> rustwire_collector::connections::Snapshot {
    use rustwire_collector::connections::{Connection, Snapshot, SocketKey};
    let mut table = Snapshot::default();
    for birth in [133900000000000001, 133900000000000002] {
        table.rows.push(Connection {
            rtt_us: None,
            key: SocketKey {
                source: rustwire_collector::connections::SnapshotSource::WindowsIpHelper,
                pid: 2400,
                birth,
                local: "192.0.2.10:51730".parse().unwrap(),
                remote: Some("203.0.113.27:443".parse().unwrap()),
                protocol: 6,
            },
            app: rustwire_core::Process {
                pid: 2400,
                created: birth,
                path: r"C:\RustWire Sample\Orbit Browser.exe".into(),
            },
            state: rustwire_collector::connections::SocketState::Established,
            bytes: None,
        });
    }
    table
}

fn rates() -> bool {
    let mut table = fixture_connections();
    crate::connections::wire_rates(&mut table)
        && table.rows[0]
            .bytes
            .is_some_and(|b| b.rx > 0 && b.tx == 130_000)
        && table.rows[1].bytes.is_none()
}

/// Exercise twelve representative states per minute while the private
/// writer advances. Use only the sample library selected at startup.
pub fn cycle_step(phase: usize, s: &mut Desktop, w: &mut Window, cx: &mut Context<Desktop>) {
    match phase {
        0 => {
            s.change_page(Page::History, w, cx);
            s.preset(300, cx);
        }
        1 => s.change_page(Page::Apps, w, cx),
        2 | 9 => s.change_page(Page::Hosts, w, cx),
        3 => s.change_page(Page::Connections, w, cx),
        4 => s.change_page(Page::Adapters, w, cx),
        5 => s.change_page(Page::Events, w, cx),
        6 => s.show_health(w, cx),
        7 => {
            s.change_page(Page::History, w, cx);
            if let Some(batch) = s.library.batches.iter().find(|b| !b.withdrawn) {
                s.span(
                    ((batch.bounds.1 - 300).max(batch.bounds.0), batch.bounds.1),
                    true,
                    cx,
                );
            }
        }
        10 => {
            s.change_page(Page::History, w, cx);
            s.preset(300, cx);
        }
        8 => s.preset(0, cx),
        11 => s.move_point(0, cx),
        _ => unreachable!(),
    }
}
pub fn cycle_matches(phase: usize, s: &Desktop) -> bool {
    if !s.is_native() || !s.monitor.ok() {
        return false;
    }
    match phase {
        0 | 10 => s.page == Page::History && s.monitor.follow && s.view.covered == 300,
        1 => s.page == Page::Apps && !s.filter.hosts && s.view.matches == 2,
        2 => s.page == Page::Hosts && s.filter.hosts && s.view.matches == 2,
        3 => s.page == Page::Connections && s.connections.visible() == 2,
        4 => s.page == Page::Adapters && s.monitor.status.interfaces.len() == 1,
        5 => s.page == Page::Events && !s.alerts.feed.items.is_empty(),
        6 => s.page == Page::Settings && s.monitor.diagnostics,
        7 => s.page == Page::History && !s.monitor.follow && s.view.matches == 16,
        8 => s.page == Page::History && s.view.matches >= 190 && s.view.range == s.view.bounds,
        9 => s.page == Page::Hosts && s.view.range == s.view.bounds && s.view.matches > 0,
        11 => s.pinned.is_some() && !s.monitor.follow && s.view.covered == 1,
        _ => false,
    }
}

pub async fn workflow(cx: &mut AsyncWindowContext, entity: &Entity<Desktop>) -> String {
    let Some(bus) = BUS.get().and_then(Weak::upgrade) else {
        return "FAIL uninitialized synthetic service".into();
    };
    let mut report = String::new();
    macro_rules! test {
        ($name:expr,$cond:expr) => {{
            let passed = $cond;
            writeln!(report, "{} {}", if passed { "PASS" } else { "FAIL" }, $name).unwrap();
            if !passed {
                return report;
            }
        }};
    }
    macro_rules! expect {
        ($name:expr,$cond:expr) => {
            test!($name, wait(cx, entity, $cond).await)
        };
    }
    macro_rules! job {
        ($name:expr, $op:expr) => {{
            let op = $op;
            change(cx, entity, |s, w, cx| {
                s.change_page(Page::Settings, w, cx);
                s.ask(op, cx);
            });
            expect!("operation awaits confirmation", |s| s.management.confirm
                == Some(op)
                && !s.management.waiting);
            change(cx, entity, |s, _, cx| {
                s.admin_request(Request::Manage(op), cx)
            });
            expect!($name, |s| !s.management.waiting
                && s.management.task.as_ref().is_some_and(|j| j.op == op
                    && j.finished
                    && j.success
                    && j.percent == 100));
        }};
    }
    if env::var("RUSTWIRE_QA_VIEW").as_deref() == Ok("service-history") {
        expect!("local history ready", |s| s.is_native()
            && !s.busy
            && !s.loading
            && s.view.covered == 300
            && s.view.matches == 2);
        let fresh = cx
            .update(|_, app| entity.read(app).library.batches.is_empty())
            .unwrap();
        if fresh {
            test!(
                "dedicated disposable history fixture",
                cx.update(|_, app| entity
                    .read(app)
                    .library
                    .root
                    .ends_with("historycycle/Library"))
                    .unwrap()
            );
            change(cx, entity, |s, w, cx| {
                s.change_page(Page::Settings, w, cx);
                s.preflight(s.library.root.parent().unwrap().join("backup"), cx);
            });
            expect!("synthetic import ready", |s| matches!(
                s.transfer,
                crate::state::Transfer::Ready(_)
            ));
            change(cx, entity, |s, w, cx| s.publish(w, cx));
            expect!("import opens unified history", |s| s.page == Page::History
                && s.is_native()
                && !s.loading
                && !s.busy
                && s.preset == 0
                && s.library.batches.len() == 1);
        } else {
            change(cx, entity, |s, _, cx| s.preset(0, cx));
        }
        expect!("shared time axis and exact sums", |s| !s.busy
            && s.error.is_empty()
            && s.view.matches == 192
            && s.view.range.0 == s.library.batches[0].bounds.0
            && s.view.points.iter().map(|p| p.bytes_in).sum::<i64>()
                == s.view.rx
            && s.view.points.iter().map(|p| p.bytes_out).sum::<i64>()
                == s.view.tx
            && s.view
                .rows
                .iter()
                .any(|r| crate::history::imported(r).is_some()));
        let totals = cx
            .update(|_, app| {
                let v = &entity.read(app).view;
                (v.rx, v.tx, v.range)
            })
            .unwrap();
        change(cx, entity, |s, w, cx| s.dimension(true, w, cx));
        expect!("same totals after changing to remote ranking", |s| !s.busy
            && s.filter.hosts
            && (s.view.rx, s.view.tx, s.view.range) == totals);
        change(cx, entity, |s, w, cx| s.dimension(false, w, cx));
        expect!("application totals unchanged", |s| !s.busy
            && !s.filter.hosts
            && (s.view.rx, s.view.tx, s.view.range) == totals);
        change(cx, entity, |s, _, cx| s.select_row(Some(0), cx));
        expect!(
            "imported details use the original batch",
            |s| matches!(&s.detail,Some(Ok(parts)) if !parts.is_empty())
        );
        change(cx, entity, |s, w, cx| {
            s.drill(s.view.rows.first().cloned(), w, cx)
        });
        expect!("reverse lookup stays within its contribution", |s| !s.busy
            && s.filter.hosts
            && s.scope
                .as_ref()
                .is_some_and(|e| (e.rx, e.tx) == (s.view.rx, s.view.tx)));
        change(cx, entity, |s, w, cx| s.drill(None, w, cx));
        expect!("clear drill restores complete timeline", |s| !s.busy
            && (s.view.rx, s.view.tx, s.view.range) == totals);
        if fresh {
            change(cx, entity, |s, w, cx| {
                s.toggle_batch(s.library.batches[0].clone(), w, cx)
            });
            expect!("withdraw keeps live recording", |s| !s.loading
                && !s.busy
                && s.is_native()
                && s.library.batches[0].withdrawn
                && s.view.matches == 2
                && s.monitor.follow);
            change(cx, entity, |s, w, cx| {
                s.toggle_batch(s.library.batches[0].clone(), w, cx)
            });
            expect!("restore once without duplicate rows", |s| !s.loading
                && !s.busy
                && !s.library.batches[0].withdrawn
                && s.view.matches == 192
                && s.view.range.0 == totals.2.0);
        }
        return report;
    }
    let a = bus.anchor - 180;
    let z = a + 20;
    expect!("simulated status, stream and calendar", |s| s.monitor.ok()
        && s.is_native()
        && s.modern_service()
        && s.monitor.status.detailed_overview
        && s.calendar.coverage.is_some()
        && s.view.covered == 300
        && s.view.matches == 2);
    change(cx, entity, |s, w, cx| {
        s.begin_custom(w, cx);
        s.calendar.through_latest = true;
        s.apply_custom(w, cx);
    });
    let fixed = cx.update(|_, cx| entity.read(cx).filter.start).unwrap();
    expect!("custom start is fixed as live seconds arrive", |s| !s.busy
        && s.monitor.follow
        && s.preset == -1
        && s.filter.start == fixed
        && s.filter.end - fixed > 300
        && s.view.covered > 300);
    change(cx, entity, |s, _, cx| s.preset(300, cx));
    test!(
        "TCP rate and PID reuse over authenticated IPC",
        cx.background_spawn(async { rates() }).await
    );
    change(cx, entity, |s, w, cx| s.change_page(Page::Hosts, w, cx));
    expect!("time-scoped DNS associated with IP", |s| !s.busy
        && s.view.rows.iter().any(|r| r.name == "203.0.113.27"
            && r.detail.contains("assets.orbit.test")
            && r.detail.contains("系统 DNS")));
    change(cx, entity, |s, w, cx| s.change_page(Page::Events, w, cx));
    expect!("first use and host events", |s| !s.alerts.busy
        && s.alerts.feed.items.len() == 4);
    change(cx, entity, |s, _, cx| {
        s.alerts.editing = true;
        s.alerts.draft = s.alerts.feed.policy.clone();
        s.alerts.draft.quota = true;
        s.alerts.draft.monthly_bytes = 1_000_000;
        s.alerts.draft.bytes_per_second = 2_000;
        s.save_policy(cx);
    });
    expect!("saved policy on writer", |s| !s.alerts.busy
        && !s.alerts.editing
        && s.alerts.feed.policy.quota);
    expect!("quota and spike roundtrip", |s| s
        .alerts
        .feed
        .items
        .iter()
        .any(|e| e.kind == Kind::Quota)
        && s.alerts.feed.items.iter().any(|e| e.kind == Kind::Spike));
    change(cx, entity, |s, w, cx| {
        let host = s
            .alerts
            .feed
            .items
            .iter()
            .find(|e| e.kind == Kind::Host && e.host.as_deref() == Some("203.0.113.27"))
            .cloned()
            .unwrap();
        s.event_go(&host, w, cx)
    });
    expect!("event opens related time and endpoint", |s| !s.busy
        && s.page == Page::History
        && s.filter.hosts
        && s.scope.is_some()
        && s.filter.app.is_some()
        && s.filter.search.is_empty()
        && s.filter.host
            == Some(rustwire_core::ip_blob(
                "203.0.113.27".parse().unwrap()
            ))
        && s.view.tx == 60 * 130_000
        && s.view.matches == 1
        && s.view.covered == 60);
    change(cx, entity, |s, w, cx| {
        s.live(w, cx);
        s.span((a, z), true, cx);
    });
    expect!("freeze exact selection", |s| !s.busy
        && s.view.range == (a, z)
        && s.view.covered == 20);
    let bytes = cx
        .update(|_, cx| {
            let v = &entity.read(cx).view;
            (v.rx, v.tx)
        })
        .unwrap();
    change(cx, entity, |s, _, cx| {
        s.admin_request(Request::Manage(Operation::Backup), cx)
    });
    expect!("unconfirmed command ignored", |s| s
        .management
        .task
        .is_none()
        && !s.management.waiting);
    change(cx, entity, |s, w, cx| {
        s.change_page(Page::Settings, w, cx);
        s.ask(Operation::Clear { start: a, end: z }, cx);
        s.back(w, cx);
    });
    test!(
        "escape cancels pending maintenance first",
        cx.update(|_, cx| {
            let s = entity.read(cx);
            s.page == Page::Settings && s.management.confirm.is_none()
        })
        .unwrap()
    );
    change(cx, entity, |s, w, cx| {
        s.ask(Operation::Clear { start: a, end: z }, cx);
        s.change_page(Page::History, w, cx);
        s.change_page(Page::Settings, w, cx);
    });
    test!(
        "navigation discards old confirmation",
        cx.update(|_, cx| entity.read(cx).management.confirm.is_none())
            .unwrap()
    );
    job!("create snapshot", Operation::Backup);
    expect!("snapshot listing", |s| s.management.backups.len() == 1);
    let slot = cx
        .update(|_, cx| entity.read(cx).management.backups[0].slot)
        .unwrap();
    job!("clear full buckets", Operation::Clear { start: a, end: z });
    change(cx, entity, |s, _, cx| s.span((a, z), true, cx));
    expect!("removed interval is a gap, not an idle period", |s| !s.busy
        && s.view.range == (a, z)
        && s.view.covered == 0
        && s.view.matches == 0
        && s.view.rx == 0
        && s.view.tx == 0
        && s.error.is_empty());
    job!("restore snapshot", Operation::Restore { slot });
    change(cx, entity, |s, _, cx| s.span((a, z), true, cx));
    expect!("restored totals, no double count", |s| !s.busy
        && s.view.range == (a, z)
        && s.view.covered == 20
        && (s.view.rx, s.view.tx) == bytes);
    job!("forget temporary snapshot", Operation::Forget { slot });
    expect!("pre-change copies retained", |s| s.management.backups.len()
        == 2
        && s.management.backups.iter().all(|b| b.slot != slot));
    change(cx, entity, |s, _, cx| s.ask(Operation::Backup, cx));
    let other = bus.clone();
    cx.background_spawn(async move { other.disconnect() }).await;
    expect!("broken subscription shown", |s| !s.monitor.available);
    change(cx, entity, |s, _, cx| s.advance_live((a + 1, z + 1), cx));
    expect!(
        "interrupted refresh retains confirmed range and bytes",
        |s| !s.busy
            && s.monitor.delayed
            && s.view.range == (a, z)
            && (s.view.rx, s.view.tx) == bytes
            && (s.filter.start, s.filter.end) == (a, z)
    );
    expect!(
        "lost session invalidates confirmation and stale vault",
        |s| s.management.confirm.is_none() && s.management.backups.is_empty()
    );
    let other = bus.clone();
    test!(
        "reopen test pipe",
        cx.background_spawn(async move { other.reconnect().is_ok() })
            .await
    );
    expect!("client reconnects", |s| s.monitor.ok()
        && s.management.backups.len() == 2
        && s.monitor.status.detailed_overview
        && s.monitor.status.generation > 320);
    change(cx, entity, |s, _, cx| s.advance_live((a + 1, z + 1), cx));
    expect!("retry replaces stale view and clears warning", |s| !s.busy
        && !s.monitor.delayed
        && s.view.range == (a + 1, z + 1));
    change(cx, entity, |s, _, cx| s.preset(0, cx));
    expect!("both sources in one chronological ranking", |s| !s.busy
        && s.error.is_empty()
        && s.is_native()
        && s.view.matches >= 190
        && s.view.range == s.view.bounds
        && s.view
            .rows
            .iter()
            .any(|row| crate::history::imported(row).is_some())
        && s.view.points.iter().map(|p| p.bytes_in).sum::<i64>()
            == s.view.rx);
    change(cx, entity, |s, _, cx| s.preset(300, cx));
    expect!("live source restored", |s| !s.busy
        && s.is_native()
        && s.monitor.follow
        && s.view.matches == 2);
    change(cx, entity, |s, w, cx| {
        s.change_page(Page::Connections, w, cx);
        s.connections.replace(fixture_connections(), false);
        s.connections.picked = s.connections.table.rows.first().cloned();
        s.connection_key("enter", w, cx);
    });
    expect!(
        "connection navigates to exact app ID, peer, protocol and port",
        |s| {
            s.page == Page::History
                && !s.busy
                && s.scope.is_some()
                && s.filter.app.is_some()
                && s.filter.host == Some(rustwire_core::ip_blob("203.0.113.27".parse().unwrap()))
                && s.filter.port == Some(443)
                && s.filter.protocol == Some(6)
                && s.filter.search.is_empty()
                && s.view.matches == 1
                && s.view.rx > 0
        }
    );
    change(cx, entity, |s, w, cx| s.back(w, cx));
    expect!("escape restores unrestricted aggregation", |s| !s.busy
        && s.scope.is_none()
        && s.filter.app.is_none()
        && s.filter.host.is_none()
        && s.filter.port.is_none()
        && s.filter.protocol.is_none()
        && s.view.matches == 2);
    cx.update(|w, cx| {
        let pt = gpui::point(gpui::px(118.), w.viewport_size().height - gpui::px(15.));
        crate::qa::left(w, cx, pt, pt, 1);
    })
    .unwrap();
    expect!("status opens service diagnostics", |s| s.page
        == Page::Settings
        && s.monitor.diagnostics
        && s.monitor.status.committed_at.is_some());
    report
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn real_qa_session_is_read_only() {
        for req in [
            Request::Manage(Operation::Backup),
            Request::Manage(Operation::Restore { slot: 1 }),
            Request::Manage(Operation::Clear { start: 0, end: 1 }),
            Request::Settings(Default::default()),
            Request::CancelJob { job: 1 },
        ] {
            assert!(!read_only(&req))
        }
        assert!(read_only(&Request::Status));
    }
}
