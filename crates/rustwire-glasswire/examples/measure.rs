use anyhow::{Context, Result, ensure};
use rustwire_glasswire::{
    Cancel,
    query::{Filter, bounds, query},
};
use std::{env, path::PathBuf, time::Instant};

fn main() -> Result<()> {
    let path = PathBuf::from(env::args_os().nth(1).context("请指定 RustWire 历史库")?);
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
    Ok(())
}
