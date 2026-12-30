//! Accelerated calendar and storage exercise; not a substitute for a real
//! multi-day uptime measurement. No service or real traffic data is touched.
use anyhow::{Result, ensure};
use rustwire_core::{Bytes, CaptureState, Endpoints, Filter, Flow, Kind, Policy, Process, Tick};
use rustwire_storage::{Reader, Store};
use std::{io::Write, time::Instant};

fn main() -> Result<()> {
    let hours = std::env::args()
        .nth(1)
        .unwrap_or_else(|| "1".into())
        .parse::<i64>()?;
    ensure!(
        (1..=96).contains(&hours),
        "use 1..96 hours of simulated timestamps"
    );
    let start = 1_735_603_200i64; // midnight 2024-12-31 UTC
    let tmp = tempfile::tempdir()?;
    let mut store = Store::open(tmp.path())?;
    store.configure(&Policy {
        quota: true,
        monthly_bytes: 5_000_000,
        ..Default::default()
    })?;
    let clock = Instant::now();
    let mut count = Bytes::default();
    let mut verified = 0;
    // Keep a steady ceiling on synthetic disk pressure when a real service
    // is sharing the system drive. Preserve every per-second sample.
    let mut batch = Vec::with_capacity(16);
    let pause = std::time::Duration::from_millis(120);
    for sec in 0..hours * 3600 {
        let at = start + sec;
        let mut tick = Tick {
            at,
            state: CaptureState::Active,
            process_events: true,
            ..Default::default()
        };
        for (slot, proto) in [(0, 6), (1, 17)] {
            let index = (sec + slot) % 16;
            let bytes = Bytes {
                rx: ((sec * 1009 + 23 * index) % 93451) as u64,
                tx: ((sec * 137 + slot) % 31617) as u64,
            };
            count.add(bytes)?;
            let remote = if slot == 0 {
                format!("192.0.2.{}:443", index + 1)
            } else {
                format!("[2001:db8::{}]:53", index + 1)
            };
            tick.flows.push(Flow {
                at,
                app: Process {
                    pid: (1200 + index) as u32,
                    created: 123 + index as u64,
                    path: format!(r"C:\Test\tool{index}.exe"),
                },
                endpoints: Endpoints {
                    local: if slot == 0 {
                        "192.0.2.100:52340"
                    } else {
                        "[2001:db8::100]:52400"
                    }
                    .parse()?,
                    remote: remote.parse()?,
                    protocol: proto,
                },
                bytes,
            });
        }
        batch.push(tick);
        if batch.len() == 16 {
            store.batch(&batch.iter().collect::<Vec<_>>())?;
            batch.clear();
            std::thread::sleep(pause);
        }
        if (sec + 1) % 3600 == 0 {
            let hour = (sec + 1) / 3600;
            let compressed = store.compact(at + 1)?;
            if hour % 6 == 0 || hour == 1 || hour == hours {
                let reader = Reader::open(tmp.path())?;
                let view = reader.query(&Filter {
                    width: 1000,
                    ..Default::default()
                })?;
                ensure!(
                    (view.rx as u64, view.tx as u64, view.covered) == (count.rx, count.tx, sec + 1),
                    "volume mismatch at hour {hour}"
                );
                ensure!(
                    reader.alerts(0, Some(Kind::App), at)?.items.len() == 16,
                    "first-use dedup mismatch"
                );
                let summary = reader.overview()?;
                ensure!(
                    summary.runs == [(start, at + 1, sec + 1)]
                        && summary
                            .points
                            .iter()
                            .map(|p| p.bytes_in as u64)
                            .sum::<u64>()
                            == count.rx
                        && summary
                            .points
                            .iter()
                            .map(|p| p.bytes_out as u64)
                            .sum::<u64>()
                            == count.tx,
                    "navigator mismatch at hour {hour}"
                );
                verified += 1;
            }
            println!(
                "hour={hour} elapsed={:.3}s records={} months_compacted={compressed} verified={verified}",
                clock.elapsed().as_secs_f64(),
                store.count()
            );
            std::io::stdout().flush()?;
            if hour == 24 || hour == 48 {
                drop(store);
                store = Store::open(tmp.path())?;
            }
        }
    }
    let end = start + hours * 3600;
    for (age, expected) in [(8, 600), (92, 3600)] {
        // Now advance the retention clock *without* claiming live capture.
        let began = Instant::now();
        store.compact(end + age * 86400)?;
        let reader = Reader::open(tmp.path())?;
        let archived = reader.query(&Filter {
            width: 1024,
            ..Default::default()
        })?;
        ensure!(
            archived.max_step == expected
                && archived.covered == hours * 3600
                && (archived.rx as u64, archived.tx as u64) == (count.rx, count.tx)
                && reader.overview()?.runs == [(start, end, end - start)],
            "retention mismatch after {age} days"
        );
        println!(
            "archive_age_days={age} step={expected} elapsed={:.3}s",
            began.elapsed().as_secs_f64()
        );
        std::thread::sleep(std::time::Duration::from_millis(500));
    }
    drop(store);
    let db = Reader::open(tmp.path())?;
    let view = db.query(&Filter {
        width: 3600,
        hosts: true,
        ..Default::default()
    })?;
    ensure!(
        (view.rx as u64, view.tx as u64) == (count.rx, count.tx)
            && view.matches == 32
            && view.gaps.is_empty()
            && view.covered == end - start,
        "host totals diverged"
    );
    println!(
        "PASS simulated_hours={hours} real_seconds={:.3} rx={} tx={} hosts={} coverage={} coarsest_step={} gap_count={}",
        clock.elapsed().as_secs_f64(),
        count.rx,
        count.tx,
        view.matches,
        view.covered,
        view.max_step,
        view.gaps.len()
    );
    drop(db);
    tmp.close()?;
    Ok(())
}
