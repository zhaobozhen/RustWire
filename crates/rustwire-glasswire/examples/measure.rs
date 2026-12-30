use anyhow::{Context, Result, ensure};
use rustwire_glasswire::{
    Cancel,
    query::{Filter, View, bounds, detail, leaders, query},
};
use std::{
    env,
    path::{Path, PathBuf},
    time::Instant,
};

fn assert_totals(view: &View) -> Result<()> {
    let (mut rx, mut tx, mut covered) = (0_i128, 0_i128, 0_i64);
    let mut last = view.range.0;
    for p in view.points.iter().filter(|p| p.intervals > 0) {
        ensure!(
            p.time >= last
                && p.time < p.end
                && p.end <= view.range.1
                && (1..=p.end - p.time).contains(&p.observed),
            "分桶边界或覆盖时长不一致"
        );
        rx += i128::from(p.bytes_in);
        tx += i128::from(p.bytes_out);
        covered += p.observed;
        last = p.end;
    }
    ensure!(
        (rx, tx, covered) == (i128::from(view.rx), i128::from(view.tx), view.covered),
        "曲线与区间用量不一致"
    );
    Ok(())
}

/// Tests the cross-view contract without writing names, paths or endpoints.
fn check_views(path: &Path, first: i64, end: i64) -> Result<()> {
    let stop = Cancel::default();
    let timer = Instant::now();
    let (mut scopes, mut samples, mut windows) = (0, 0, 0);
    for (duration, width) in [
        (300, 1100),
        (3600, 505),
        (86400, 677),
        (7 * 86400, 350),
        (30 * 86400, 840),
        (365 * 86400, 1056),
        (end - first, 781),
    ] {
        let f = Filter {
            start: first.max(end - duration),
            end,
            width,
            ..Default::default()
        };
        let apps = query(path, &f, &stop)?;
        let hosts = query(
            path,
            &Filter {
                hosts: true,
                ..f.clone()
            },
            &stop,
        )?;
        assert_totals(&apps)?;
        assert_totals(&hosts)?;
        ensure!(
            (apps.rx, apps.tx, apps.covered, apps.range)
                == (hosts.rx, hosts.tx, hosts.covered, hosts.range),
            "应用与主机区间不一致"
        );
        windows += 1;

        // Keep object-specific reads bounded even on a multi-year library.
        if duration <= 7 * 86400 {
            for view in [&apps, &hosts] {
                if let Some(entry) = view
                    .rows
                    .iter()
                    .find(|e| e.app.is_some() || e.host.is_some())
                {
                    let filtered = Filter {
                        app: entry.app,
                        host: entry.host.clone(),
                        hosts: entry.app.is_some(),
                        ..f.clone()
                    };
                    let result = query(path, &filtered, &stop)?;
                    assert_totals(&result)?;
                    ensure!(
                        (result.rx, result.tx) == (entry.rx, entry.tx),
                        "反查总量不一致"
                    );
                    let item = detail(path, &f, entry, &stop)?;
                    ensure!(
                        item.first >= view.range.0
                            && item.end <= view.range.1
                            && item.first < item.end,
                        "详情时间越界"
                    );
                    scopes += 1;
                }
            }
        }
        let slots = apps
            .points
            .iter()
            .filter(|p| p.intervals > 0)
            .collect::<Vec<_>>();
        if slots.is_empty() {
            continue;
        }
        for i in 0..5 {
            let p = slots[(slots.len() - 1) * i / 4];
            let select = Filter {
                start: p.time,
                end: p.end,
                width: 1,
                sort: i % 3,
                ..Default::default()
            };
            let ranked = leaders(path, &select, &stop)?;
            let normal = query(path, &select, &stop)?;
            ensure!(
                (ranked.rx, ranked.tx, ranked.range, ranked.covered)
                    == (p.bytes_in, p.bytes_out, (p.time, p.end), p.observed),
                "悬停与原始时间桶不一致"
            );
            ensure!(
                ranked.icons.is_empty()
                    && ranked.rows.len() == 5.min(normal.rows.len())
                    && ranked.rows.iter().zip(&normal.rows).all(|(a, b)| (
                        a.app, &a.host, a.rx, a.tx
                    ) == (
                        b.app, &b.host, b.rx, b.tx
                    )),
                "悬停前五与排行不一致"
            );
            samples += 1;
        }
    }
    println!(
        "PASS ranges={windows} drilldowns={scopes} probes={samples} verification_ms={}",
        timer.elapsed().as_millis()
    );
    Ok(())
}

fn main() -> Result<()> {
    let path = PathBuf::from(env::args_os().nth(1).context("请指定 RustWire 历史库")?);
    let verify = env::args_os().nth(2);
    ensure!(
        verify.as_deref().is_none_or(|v| v == "--verify") && env::args_os().nth(3).is_none(),
        "历史库路径之后仅接受 --verify"
    );
    let (first, end) = bounds(&path)?;
    for (label, duration, hosts) in [
        ("year", 365 * 86400, false),
        ("recent", 300, false),
        ("full", end - first, false),
        ("hosts", 365 * 86400, true),
    ] {
        let mut previous = None;
        for run in 1..=2 {
            let now = Instant::now();
            let filter = Filter {
                start: (end - duration).max(first),
                end,
                width: 1250,
                hosts,
                ..Default::default()
            };
            let view = query(&path, &filter, &Cancel::default())?;
            let totals = (view.rx, view.tx, view.matches);
            println!(
                "{label} {run}: {} ms, {} groups, {}+{} bytes",
                now.elapsed().as_millis(),
                view.matches,
                view.rx,
                view.tx
            );
            if let Some(prev) = previous {
                ensure!(prev == totals, "重复查询结果不一致")
            }
            previous = Some(totals);
        }
    }
    if verify.is_some() {
        check_views(&path, first, end)?;
    }
    Ok(())
}
