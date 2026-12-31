//! Reconcile a *closed* interval of this machine's monitor, without creating
//! any traffic, changing the service or printing application/endpoint data.
use anyhow::{Context, Result, bail, ensure};
use rustwire_core::{CaptureState, Filter, PAGE, Reply, Request, Status, View, now};
use rustwire_ipc::call;
use std::{
    collections::HashSet,
    thread,
    time::{Duration, Instant},
};

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
struct Volume(u128, u128);

impl Volume {
    fn add(&mut self, rx: i64, tx: i64) -> Result<()> {
        ensure!(rx >= 0 && tx >= 0, "negative byte count");
        self.0 += rx as u128;
        self.1 += tx as u128;
        Ok(())
    }
}

#[derive(Clone, Copy)]
struct Window {
    start: i64,
    split: i64,
    end: i64,
}
impl Window {
    fn fixed(start: i64, end: i64, at: i64, status: &Status) -> Result<Self> {
        let (lo, hi) = status.bounds.context("no committed history")?;
        ensure!(
            lo > 0 && start >= lo && end > start && end <= hi.min(at - 90),
            "unstable or missing historical interval"
        );
        ensure!(
            (2..=86400).contains(&(end - start)),
            "fixed interval must be 2..86400 seconds"
        );
        Ok(Self {
            start,
            split: start + (end - start) / 2,
            end,
        })
    }
    fn closed(mode: &str, at: i64, status: &Status) -> Result<Self> {
        let (first, last) = status.bounds.context("no committed history")?;
        ensure!(
            at > 86400 && first > 0 && first < last,
            "invalid clock or bounds"
        );
        // Leave the service's entire late-arrival allowance plus a margin.
        let stable = last.min(at - 90);
        let (start, split, end) = match mode {
            "--recent" => (stable - 600, stable - 300, stable),
            "--short" => (stable - 120, stable - 60, stable),
            "--utc-midnight" => {
                let split = at.div_euclid(86400) * 86400;
                (split - 300, split, split + 300)
            }
            "--session" => {
                let start = first.max(status.service_started);
                (start, start + (stable - start) / 2, stable)
            }
            _ => bail!(
                "verify_live [--recent|--short|--utc-midnight|--session|--baseline|--fixed START END]"
            ),
        };
        ensure!(
            start >= first && end <= stable && start < split && split < end,
            "interval is not complete yet"
        );
        ensure!(
            end - start <= 86_400,
            "session longer than 24 hours; choose a shorter check"
        );
        Ok(Self { start, split, end })
    }
}

fn status(request: Request) -> Result<Status> {
    let Reply::Status(s) = call(request)? else {
        bail!("unexpected status response")
    };
    ensure!(
        s.state == CaptureState::Active && !s.store_error,
        "service not actively recording"
    );
    Ok(s)
}

fn read(f: &Filter) -> Result<View> {
    let Reply::History(v) = call(Request::History(f.clone()))? else {
        bail!("unexpected history response")
    };
    ensure!(
        v.range == (f.start, f.end) && v.points.len() == f.width,
        "unexpected range or resolution; use second-level data"
    );
    let mut received = Volume::default();
    let mut observed = 0;
    let mut cursor = f.start;
    for point in v.points.iter().filter(|p| p.intervals != 0) {
        ensure!(
            point.time >= cursor
                && point.time < point.end
                && point.end <= f.end
                && (1..=point.end - point.time).contains(&point.observed),
            "invalid or overlapping chart samples"
        );
        received.add(point.bytes_in, point.bytes_out)?;
        observed += point.observed;
        cursor = point.end;
    }
    ensure!(
        v.rx >= 0
            && v.tx >= 0
            && received == Volume(v.rx as u128, v.tx as u128)
            && observed == v.covered,
        "chart totals diverged"
    );
    Ok(v)
}

fn reconcile_pages(mut f: Filter) -> Result<(i64, i64, i64, usize, usize)> {
    let mut seen = HashSet::new();
    let mut amount = Volume::default();
    let mut first = None;
    loop {
        let view = read(&f)?;
        let summary = (
            view.rx,
            view.tx,
            view.covered,
            view.matches,
            view.gaps.len(),
        );
        ensure!(
            *first.get_or_insert(summary) == summary,
            "history moved during stable read"
        );
        ensure!(
            view.rows.len() <= PAGE && (!view.more || view.rows.len() == PAGE),
            "incomplete page"
        );
        for row in view.rows {
            amount.add(row.rx, row.tx)?;
            // Only equality is relevant. Never log these per-object keys.
            ensure!(
                seen.insert((row.app, row.host)),
                "duplicate group across pages"
            );
        }
        if !view.more {
            ensure!(
                seen.len() == view.matches && amount == Volume(view.rx as u128, view.tx as u128),
                "table totals diverged"
            );
            return Ok(summary);
        }
        f.width = 1;
        f.page += 1;
        ensure!(f.page < 64, "too many pages for a low-impact live check");
        thread::sleep(Duration::from_millis(100));
    }
}

fn main() -> Result<()> {
    let mut args = std::env::args().skip(1);
    let mode = args.next().unwrap_or_else(|| "--recent".into());
    let initial = status(Request::Status)?;
    let span = match mode.as_str() {
        "--baseline" => {
            let (lo, hi) = initial.bounds.context("history missing")?;
            Window::fixed(lo, hi.min(now() - 90), now(), &initial)?
        }
        "--fixed" => {
            let a = args.next().context("UTC start required")?.parse()?;
            let z = args.next().context("UTC end required")?.parse()?;
            Window::fixed(a, z, now(), &initial)?
        }
        _ => Window::closed(&mode, now(), &initial)?,
    };
    ensure!(args.next().is_none(), "unexpected arguments");
    let started = Instant::now();
    let f = Filter {
        start: span.start,
        end: span.end,
        width: 1031,
        ..Default::default()
    };
    let (rx, tx, coverage, apps, gaps) = reconcile_pages(f.clone())?;
    let other = reconcile_pages(Filter {
        hosts: true,
        width: 241,
        ..f.clone()
    })?;
    ensure!(
        (rx, tx, coverage, gaps) == (other.0, other.1, other.2, other.4),
        "app/host totals diverged"
    );
    let mut slices = Volume::default();
    let mut seconds = 0;
    for (start, end) in [(span.start, span.split), (span.split, span.end)] {
        let view = read(&Filter {
            start,
            end,
            width: 317,
            ..f.clone()
        })?;
        slices.add(view.rx, view.tx)?;
        seconds += view.covered;
    }
    let mut protocols = Volume::default();
    for protocol in [6, 17] {
        let view = read(&Filter {
            protocol: Some(protocol),
            width: 79,
            ..f.clone()
        })?;
        protocols.add(view.rx, view.tx)?;
    }
    ensure!(
        slices == Volume(rx as u128, tx as u128) && coverage == seconds,
        "time split diverged"
    );
    ensure!(protocols == slices, "TCP/UDP totals diverged");
    if matches!(mode.as_str(), "--baseline" | "--fixed") {
        println!(
            "receipt start={} end={} inbound={} outbound={} coverage={} gaps={} apps={}",
            span.start, span.end, rx, tx, coverage, gaps, apps
        );
    }
    if mode == "--fixed" && initial.detailed_overview {
        let Reply::Vault(backups) = call(Request::Vault)? else {
            bail!("vault reply missing")
        };
        let rollback = backups
            .iter()
            .find(|b| b.reason == "服务回退点")
            .context("missing protected service checkpoint")?;
        ensure!(
            rollback.start <= span.start && rollback.end >= span.end && rollback.bytes > 0,
            "incomplete checkpoint"
        );
        println!(
            "rollback_checkpoint=true bytes={} start={} end={} protected_original={} service_start={}",
            rollback.bytes,
            rollback.start,
            rollback.end,
            rollback.slot == 0,
            initial.service_started
        );
    } else if mode == "--fixed" {
        println!("rollback_checkpoint=unavailable (history comparison only)");
    }
    let after = status(Request::Subscribe {
        after: initial.generation,
    })?;
    ensure!(
        after.service_started == initial.service_started && after.generation > initial.generation,
        "subscription stalled or service restarted"
    );
    ensure!(
        (initial.dropped, initial.lost, initial.unsaved)
            == (after.dropped, after.lost, after.unsaved),
        "capture losses increased during the check"
    );
    println!(
        "PASS service={} window={} start={} split={} end={} duration={}s observed={}s gaps={} apps={} hosts={} checks=chart,all-pages,time-split,protocols,subscription elapsed_ms={}",
        after.version,
        mode,
        span.start,
        span.split,
        span.end,
        span.end - span.start,
        coverage,
        gaps,
        apps,
        other.3,
        started.elapsed().as_millis()
    );
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn fixed_interval_keeps_its_boundaries_after_a_restart() {
        let s = Status {
            bounds: Some((100, 300_000)),
            service_started: 220_000,
            ..Default::default()
        };
        let f = Window::fixed(120_000, 190_000, 240_000, &s).unwrap();
        assert_eq!((f.start, f.split, f.end), (120_000, 155_000, 190_000));
        for (a, z) in [
            (0, 10),
            (100, 101),
            (100, 86_501),
            (200_000, 239_911),
            (9, 8),
            (i64::MIN, i64::MAX),
        ] {
            assert!(Window::fixed(a, z, 240_000, &s).is_err());
        }
    }
    #[test]
    fn wait_for_a_complete_utc_boundary_and_exclude_late_arrivals() {
        let midnight = 86_400 * 20_000;
        let s = Status {
            bounds: Some((midnight - 7200, midnight + 8000)),
            service_started: midnight - 6000,
            ..Default::default()
        };
        assert!(Window::closed("--utc-midnight", midnight + 389, &s).is_err());
        let range = Window::closed("--utc-midnight", midnight + 390, &s).unwrap();
        assert_eq!(
            (range.start, range.split, range.end),
            (midnight - 300, midnight, midnight + 300)
        );
        let recent = Window::closed("--short", midnight + 600, &s).unwrap();
        assert_eq!((recent.start, recent.end), (midnight + 390, midnight + 510));
        assert!(Window::closed("--arbitrary", midnight, &s).is_err());
        assert!(Window::closed("--recent", midnight, &Status::default()).is_err());
    }
}
