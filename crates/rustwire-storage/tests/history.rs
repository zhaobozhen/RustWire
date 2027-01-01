use rustwire_core::{Bytes, CaptureState, Endpoints, Filter, Flow, Process, Tick, ip_blob};
use rustwire_storage::{Reader, Store};

const T: i64 = 1_704_067_200; // 2024-01-01 UTC
fn tick(t: i64) -> Tick {
    Tick {
        at: t,
        state: CaptureState::Active,
        flows: vec![Flow {
            at: t,
            app: Process {
                pid: 123,
                created: 1,
                path: r"C:\Example\browser.exe".into(),
            },
            endpoints: Endpoints {
                local: "192.0.2.5:50001".parse().unwrap(),
                remote: "203.0.113.2:443".parse().unwrap(),
                protocol: 6,
            },
            bytes: Bytes { rx: 10, tx: 3 },
        }],
        ..Default::default()
    }
}
fn filter() -> Filter {
    Filter {
        width: 33,
        ..Default::default()
    }
}
fn export_fixture(
    count: usize,
) -> (
    tempfile::TempDir,
    Reader,
    rustwire_core::replication::ReadPage,
) {
    let tmp = tempfile::tempdir().unwrap();
    let mut store = Store::open(tmp.path()).unwrap();
    store.record(&tick(T)).unwrap();
    let mut idle = tick(T + (count / 1000) as i64);
    idle.flows.clear();
    store.record(&idle).unwrap();
    drop(store);
    let db = rusqlite::Connection::open(tmp.path().join("traffic-202401.sqlite")).unwrap();
    db.execute_batch(&format!("BEGIN;
        CREATE TEMP TABLE seed AS SELECT app FROM flow;
        DELETE FROM flow;
        WITH RECURSIVE seconds(t) AS (VALUES({T}+1) UNION ALL SELECT t+1 FROM seconds WHERE t+1<{end})
        INSERT OR IGNORE INTO coverage SELECT t,1,1 FROM seconds WHERE t<{end};
        WITH RECURSIVE hosts(n) AS (VALUES(0) UNION ALL SELECT n+1 FROM hosts WHERE n<999)
        INSERT INTO flow SELECT t,1,seed.app,cast(printf('%04d',n) as blob),443,6,1,2 FROM coverage CROSS JOIN seed CROSS JOIN hosts WHERE t<{end};
        COMMIT;",end=idle.at)).unwrap();
    let db = Reader::open(tmp.path()).unwrap();
    (
        tmp,
        db,
        rustwire_core::replication::ReadPage {
            start: T,
            end: idle.at + 1,
            offset: 0,
            after: None,
            epoch: 1,
            revision: 0,
        },
    )
}

#[test]
fn cursor_preserves_same_second_rows_and_idle_seconds() {
    let (_tmp, reader, mut q) = export_fixture(2000);
    let mut keys = std::collections::BTreeSet::new();
    let mut idle = 0;
    loop {
        let page = reader.export_page(&q).unwrap();
        if q.offset > 0 {
            let legacy = reader
                .export_page(&rustwire_core::replication::ReadPage {
                    after: None,
                    ..q.clone()
                })
                .unwrap();
            assert_eq!(legacy.cursor, page.cursor);
            assert_eq!(legacy.rows.len(), page.rows.len());
        }
        for r in page.rows {
            if r.app.is_none() {
                idle += 1;
            } else {
                assert!(keys.insert((r.t, r.host)));
            }
        }
        let Some(n) = page.next else { break };
        assert!(page.cursor > q.after);
        q.offset = n;
        q.after = page.cursor;
    }
    assert_eq!((keys.len(), idle), (2000, 1));
}

#[test]
#[ignore = "synthetic release performance measurement"]
fn export_scaling() {
    use std::time::Instant;
    for n in [10_000, 100_000, 1_000_000] {
        let (_tmp, reader, mut q) = export_fixture(n);
        let start = Instant::now();
        let mut view = reader
            .query(&Filter {
                hosts: true,
                ..filter()
            })
            .unwrap();
        let query = start.elapsed();
        assert_eq!(view.matches, 1000);
        let start = Instant::now();
        for page in 0..view.matches.div_ceil(rustwire_core::PAGE) {
            view.select_page(page);
        }
        let pages = start.elapsed();
        let start = Instant::now();
        let mut count = 0;
        loop {
            let p = reader.export_page(&q).unwrap();
            count += p.rows.len();
            let Some(next) = p.next else { break };
            q.after = p.cursor;
            q.offset = next;
        }
        let all = start.elapsed();
        assert_eq!(count, n + 1);
        let start = Instant::now();
        let cursor = reader.export_page(&q).unwrap();
        let seek = start.elapsed();
        q.after = None;
        let start = Instant::now();
        let offset = reader.export_page(&q).unwrap();
        let skip = start.elapsed();
        assert_eq!(cursor.rows.len(), offset.rows.len());
        println!(
            "rows={n} query={query:?} seven_pages={pages:?} export={all:?} last_cursor={seek:?} last_offset={skip:?}"
        );
    }
}

#[test]
fn boundary_and_rollups() {
    let temp = tempfile::tempdir().unwrap();
    let mut s = Store::open(temp.path()).unwrap();
    for t in [T - 1, T, T + 1, T + 9, T + 30, T + 700] {
        s.record(&tick(t)).unwrap()
    }
    let reader = Reader::open(temp.path()).unwrap();
    let v = reader.query(&filter()).unwrap();
    assert_eq!((v.rx, v.tx, v.covered, v.rows.len()), (60, 18, 6, 1));
    assert_eq!(v.range, (T - 1, T + 701));
    assert_eq!(v.rows[0].name, "browser.exe");
    let app = v.rows[0].app.unwrap();
    let d = reader.detail(&filter(), Some(app), None).unwrap();
    assert_eq!((d.peers, d.endpoints[0].rx), (1, 60));
    assert_eq!(reader.coverage().unwrap().len(), 4);
    drop(reader);
    for (elapsed, step) in [(2, 30), (8, 600), (91, 3600)] {
        s.compact(T + elapsed * 86400).unwrap();
        let db = Reader::open(temp.path()).unwrap();
        let v = db
            .query(&Filter {
                hosts: true,
                app: Some(app),
                ..filter()
            })
            .unwrap();
        assert_eq!(v.max_step, step);
        assert_eq!(v.rows[0].name, "203.0.113.2");
        assert_eq!((v.rx, v.tx, v.covered), (60, 18, 6));
        let span = db
            .query(&Filter {
                start: T + 1,
                end: T + 2,
                ..filter()
            })
            .unwrap()
            .range;
        assert_eq!(span, (T, T + step));
    }
}
#[test]
fn missing_and_idle_are_different() {
    let tmp = tempfile::tempdir().unwrap();
    let mut store = Store::open(tmp.path()).unwrap();
    store.record(&tick(T)).unwrap();
    store
        .record(&Tick {
            at: T + 1,
            state: CaptureState::MissingPrivilege,
            ..Default::default()
        })
        .unwrap();
    store
        .record(&Tick {
            at: T + 2,
            state: CaptureState::Active,
            ..Default::default()
        })
        .unwrap();
    let v = Reader::open(tmp.path()).unwrap().query(&filter()).unwrap();
    assert_eq!(v.covered, 2);
    assert_eq!(v.gaps.len(), 1);
    assert_eq!(v.rx, 10);
    assert_eq!(v.points[11].observed, 0);
    assert_eq!(v.points[22].observed, 1);
    assert_eq!(v.points[22].rx, 0.);
}
#[test]
fn failed_transaction_and_adjacent_month() {
    let tmp = tempfile::tempdir().unwrap();
    let mut store = Store::open(tmp.path()).unwrap();
    let mut t = tick(T);
    t.flows.push(tick(T - 1).flows.remove(0));
    store.record(&t).unwrap();
    let mut bad = tick(T + 1);
    bad.flows.push(bad.flows[0].clone());
    bad.flows[1].bytes.tx = u64::MAX;
    assert!(store.record(&bad).is_err());
    store.record(&tick(T + 2)).unwrap();
    assert_eq!(store.count(), 3);
    let v = Reader::open(tmp.path()).unwrap().query(&filter()).unwrap();
    assert_eq!((v.rx, v.tx), (30, 9));
    assert_eq!(v.gaps[0].start, T + 1);
}
#[test]
fn routes_are_not_combined_with_interface_counts() {
    let tmp = tempfile::tempdir().unwrap();
    let mut store = Store::open(tmp.path()).unwrap();
    let mut v = tick(T);
    for (i, physical) in [true, false].into_iter().enumerate() {
        v.interfaces.push(rustwire_core::Interface {
            luid: i as u64,
            name: format!("test{i}"),
            physical,
            valid: true,
            bytes: Bytes { rx: 500, tx: 500 },
        });
    }
    v.flows[0].endpoints.remote = "[2001:db8::1]:123".parse().unwrap();
    v.flows[0].endpoints.protocol = 17;
    store.record(&v).unwrap();
    let f = Filter {
        protocol: Some(17),
        host: Some(ip_blob("2001:db8::1".parse().unwrap())),
        ..filter()
    };
    let result = Reader::open(tmp.path()).unwrap().query(&f).unwrap();
    assert_eq!((result.rx, result.tx), (10, 3))
}

#[test]
fn old_tcp_peer_is_unknown_instead_of_the_local_interface() {
    let tmp = tempfile::tempdir().unwrap();
    let mut store = Store::open(tmp.path()).unwrap();
    store.record(&tick(T)).unwrap();
    drop(store);
    let db = rusqlite::Connection::open(tmp.path().join("index.sqlite")).unwrap();
    db.execute_batch("DROP TABLE capture_meta").unwrap();
    drop(db);
    let mut upgraded = Store::open(tmp.path()).unwrap();
    upgraded.record(&tick(T + 2)).unwrap();
    let v = Reader::open(tmp.path())
        .unwrap()
        .query(&Filter {
            hosts: true,
            ..filter()
        })
        .unwrap();
    assert_eq!((v.rx, v.tx), (20, 6));
    assert_eq!(v.rows.len(), 2);
    let old = v.rows.iter().find(|r| r.host.is_none()).unwrap();
    assert_eq!((old.rx, old.tx), (10, 0));
    let known = v.rows.iter().find(|r| r.host.is_some()).unwrap();
    assert_eq!((known.rx, known.tx), (10, 6));
}

#[test]
fn time_scoped_dns_is_a_candidate_not_a_replacement_for_an_ip() {
    let tmp = tempfile::tempdir().unwrap();
    let mut store = Store::open(tmp.path()).unwrap();
    let mut t = tick(T);
    let ip = t.flows[0].endpoints.remote.ip();
    for (name, seen) in [
        ("alpha.example", T - 2),
        ("alpha.example", T - 1),
        ("beta.example", T - 5),
        ("irrelevant.example", T - 500),
    ] {
        t.aliases.push(rustwire_core::Alias {
            ip,
            name: name.into(),
            seen,
        })
    }
    store.record(&t).unwrap();
    store.record(&tick(T + 601)).unwrap();
    let reader = Reader::open(tmp.path()).unwrap();
    let f = Filter {
        hosts: true,
        start: T,
        end: T + 1,
        ..filter()
    };
    let view = reader.query(&f).unwrap();
    assert_eq!(view.rows[0].name, "203.0.113.2");
    for field in ["alpha.example", "beta.example", "系统 DNS"] {
        assert!(view.rows[0].detail.contains(field))
    }
    assert!(!view.rows[0].detail.contains("irrelevant"));
    assert!(
        reader
            .query(&Filter {
                search: "dns".into(),
                ..f.clone()
            })
            .unwrap()
            .rows
            .is_empty()
    );
    let page = reader
        .export_page(&rustwire_core::replication::ReadPage {
            start: T,
            end: T + 1,
            offset: 0,
            after: None,
            epoch: 0,
            revision: 0,
        })
        .unwrap();
    assert_eq!(
        page.rows[0]
            .aliases
            .iter()
            .filter(|(name, _)| name == "alpha.example")
            .count(),
        2
    );
    let bare = reader
        .query(&Filter {
            start: T + 600,
            end: T + 602,
            ..f
        })
        .unwrap();
    assert!(bare.rows[0].detail.is_empty());
}

#[test]
fn event_dedup_suppression_and_local_month_boundary() {
    use chrono::{Local, TimeZone};
    use rustwire_core::{Kind, Policy};
    let tmp = tempfile::tempdir().unwrap();
    let mut store = Store::open(tmp.path()).unwrap();
    let mut p = Policy {
        quota: true,
        bytes_per_second: 1000,
        monthly_bytes: 1_000_000,
        ..Default::default()
    };
    store.configure(&p).unwrap();
    let start = Local
        .with_ymd_and_hms(2024, 2, 1, 0, 0, 0)
        .earliest()
        .unwrap()
        .timestamp();
    for sec in [-2, -1, 0, 1] {
        let mut sample = tick(start + sec);
        sample.flows[0].bytes.rx = 1_300_000;
        store.record(&sample).unwrap();
    }
    let r = Reader::open(tmp.path()).unwrap();
    let feed = r.alerts(0, None, start + 1).unwrap();
    assert_eq!(feed.month_start, start);
    assert_eq!(feed.month_bytes, 2_600_006);
    assert_eq!(feed.items.len(), 5);
    assert_eq!(
        feed.items.iter().filter(|a| a.kind == Kind::Quota).count(),
        2
    );
    assert_eq!(
        feed.items.iter().filter(|a| a.kind == Kind::Spike).count(),
        1
    );
    p.hosts = false;
    store.configure(&p).unwrap();
    let mut another = tick(start + 4);
    another.flows[0].endpoints.remote = "203.0.113.10:443".parse().unwrap();
    store.record(&another).unwrap();
    p.hosts = true;
    store.configure(&p).unwrap();
    store.record(&another).unwrap();
    assert_eq!(
        r.alerts(0, Some(Kind::Host), start + 5)
            .unwrap()
            .items
            .len(),
        1
    );
    assert!(
        store
            .configure(&Policy {
                bytes_per_second: 0,
                ..p
            })
            .is_err()
    );
}

#[test]
fn backup_clear_restore_and_switch_are_isolated() {
    use rustwire_core::Operation::*;
    use rustwire_storage::backups;
    let tmp = tempfile::tempdir().unwrap();
    let mut store = Store::open(tmp.path()).unwrap();
    for t in [T - 1, T, T + 1] {
        store.record(&tick(t)).unwrap();
    }
    let cancel = std::sync::Arc::default();
    let totals = || {
        Reader::open(tmp.path())
            .unwrap()
            .query(&filter())
            .unwrap()
            .rx
    };
    store.maintain(Backup, &cancel, |_| {}).unwrap();
    let id = backups(tmp.path()).unwrap()[0].slot;
    store
        .maintain(
            Clear {
                start: T - 1,
                end: T + 1,
            },
            &cancel,
            |_| {},
        )
        .unwrap();
    assert_eq!(totals(), 10);
    store.record(&tick(T + 20)).unwrap();
    assert_eq!(totals(), 20);
    store
        .maintain(Restore { slot: id }, &cancel, |_| {})
        .unwrap();
    assert_eq!(totals(), 30);
    drop(store);
    let mut store = Store::open(tmp.path()).unwrap();
    assert_eq!(totals(), 30);
    let former = backups(tmp.path())
        .unwrap()
        .into_iter()
        .find(|b| b.reason == "恢复")
        .unwrap();
    store
        .maintain(Restore { slot: former.slot }, &cancel, |_| {})
        .unwrap();
    assert_eq!(totals(), 20);
    store
        .maintain(Forget { slot: id }, &cancel, |_| {})
        .unwrap();
    assert!(
        store
            .maintain(Restore { slot: id }, &cancel, |_| {})
            .is_err()
    );
    assert_eq!(totals(), 20);
}

#[test]
fn cancelled_and_corrupt_snapshots_do_not_replace_history() {
    use rustwire_core::Operation::*;
    use std::sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
    };
    let tmp = tempfile::tempdir().unwrap();
    let mut store = Store::open(tmp.path()).unwrap();
    store.record(&tick(T)).unwrap();
    let stop = Arc::new(AtomicBool::new(false));
    assert!(
        store
            .maintain(
                Clear {
                    start: T,
                    end: T + 1
                },
                &stop,
                |n| if n == 45 {
                    stop.store(true, Ordering::Release)
                }
            )
            .is_err()
    );
    assert!(rustwire_storage::backups(tmp.path()).unwrap().is_empty());
    stop.store(false, Ordering::Release);
    store.maintain(Backup, &stop, |_| {}).unwrap();
    let id = rustwire_storage::backups(tmp.path()).unwrap()[0].slot;
    let broken = tmp.path().join(format!("set-{id}/traffic-202401.sqlite"));
    std::fs::write(broken, b"corrupt").unwrap();
    assert!(store.maintain(Restore { slot: id }, &stop, |_| {}).is_err());
    let v = Reader::open(tmp.path()).unwrap().query(&filter()).unwrap();
    assert_eq!((v.rx, v.tx), (10, 3));
}

#[test]
fn before_upgrade_copy_is_taken_before_schema_changes() {
    use rustwire_storage::{backups, checkpoint_upgrade};
    let dir = tempfile::tempdir().unwrap();
    assert!(checkpoint_upgrade(dir.path(), false).unwrap().is_none());
    let mut store = Store::open(dir.path()).unwrap();
    store.record(&tick(T)).unwrap();
    drop(store);
    let original = std::fs::read(dir.path().join("index.sqlite")).unwrap();
    let id = checkpoint_upgrade(dir.path(), false).unwrap().unwrap();
    assert_eq!(
        original,
        std::fs::read(dir.path().join("index.sqlite")).unwrap()
    );
    assert_eq!(
        original,
        std::fs::read(dir.path().join(format!("set-{id}/index.sqlite"))).unwrap()
    );
    assert_eq!(backups(dir.path()).unwrap().len(), 1);
    let mut store = Store::open(dir.path()).unwrap();
    store.record(&tick(T + 2)).unwrap();
    store
        .maintain(
            rustwire_core::Operation::Restore { slot: id },
            &Default::default(),
            |_| {},
        )
        .unwrap();
    assert_eq!(store.count(), 1);
    drop(store);
    assert!(checkpoint_upgrade(dir.path(), true).is_err());
}

#[test]
fn batch_error_reverts_all_seconds_and_caches() {
    let dir = tempfile::tempdir().unwrap();
    let mut store = Store::open(dir.path()).unwrap();
    let mut bad = tick(T + 1);
    bad.flows[0].bytes.rx = u64::MAX;
    assert!(store.batch(&[&tick(T), &bad]).is_err());
    assert_eq!(store.count(), 0);
    assert!(store.bounds().unwrap().is_none());
    store.batch(&[&tick(T), &tick(T + 1)]).unwrap();
    let view = Reader::open(dir.path()).unwrap().query(&filter()).unwrap();
    assert_eq!((view.covered, view.rx, view.tx), (2, 20, 6));
}
#[test]
fn adjacent_month_and_inactive_ticks_share_one_commit() {
    let tmp = tempfile::tempdir().unwrap();
    let mut store = Store::open(tmp.path()).unwrap();
    let mut invalid = tick(T + 1);
    invalid.flows[0].bytes.tx = u64::MAX;
    let inactive = Tick {
        at: T,
        state: CaptureState::MissingPrivilege,
        ..Default::default()
    };
    assert!(store.batch(&[&tick(T - 1), &inactive, &invalid]).is_err());
    assert_eq!(store.count(), 0);
    assert!(store.bounds().unwrap().is_none());
    assert_eq!(store.last_event().unwrap(), 0);
    drop(store);
    let mut store = Store::open(tmp.path()).unwrap();
    assert!(store.bounds().unwrap().is_none());
    let mut delayed = tick(T + 1);
    delayed.flows.push(tick(T - 1).flows.remove(0));
    store
        .batch(&[&tick(T - 2), &inactive, &delayed, &tick(T + 2)])
        .unwrap();
    let r = Reader::open(tmp.path()).unwrap();
    let v = r.query(&filter()).unwrap();
    assert_eq!(
        (v.rx, v.tx, v.covered, v.range),
        (40, 12, 4, (T - 2, T + 3))
    );
    assert_eq!(v.rows.len(), 1);
    assert_eq!(r.alerts(0, None, T + 4).unwrap().items.len(), 2);
}

#[test]
fn rejected_shard_never_becomes_cached_as_valid() {
    let tmp = tempfile::tempdir().unwrap();
    let mut store = Store::open(tmp.path()).unwrap();
    store.record(&tick(T)).unwrap();
    drop(store);
    let path = tmp.path().join("traffic-202401.sqlite");
    let write_version = |v| {
        rusqlite::Connection::open(&path)
            .unwrap()
            .pragma_update(None, "user_version", v)
            .unwrap()
    };
    write_version(99);
    let mut store = Store::open(tmp.path()).unwrap();
    let pair = [&tick(T + 1), &tick(T + 2)];
    for _ in 0..2 {
        assert!(store.batch(&pair).is_err());
        assert_eq!(store.count(), 1);
    }
    write_version(1);
    store.batch(&pair).unwrap();
    assert_eq!(store.count(), 3);
}

#[test]
fn rollups_never_mix_the_tcp_attribution_cutoff() {
    let tmp = tempfile::tempdir().unwrap();
    let mut store = Store::open(tmp.path()).unwrap();
    store.record(&tick(T)).unwrap();
    drop(store);
    let db = rusqlite::Connection::open(tmp.path().join("index.sqlite")).unwrap();
    db.execute_batch("DROP TABLE capture_meta").unwrap();
    drop(db);
    let mut s = Store::open(tmp.path()).unwrap();
    for offset in [1, 2, 30, 310, 700] {
        s.record(&tick(T + offset)).unwrap()
    }
    for elapsed in [2, 8, 92] {
        s.compact(T + elapsed * 86400).unwrap();
        let reader = Reader::open(tmp.path()).unwrap();
        let aggregate = reader
            .query(&Filter {
                hosts: true,
                ..filter()
            })
            .unwrap();
        let unknown = aggregate.rows.iter().find(|r| r.host.is_none()).unwrap();
        assert_eq!((unknown.rx, unknown.tx), (10, 0));
        let known = reader
            .query(&Filter {
                port: Some(443),
                ..filter()
            })
            .unwrap();
        assert_eq!((known.rx, known.tx), (50, 18));
        assert_eq!((aggregate.rx, aggregate.tx, aggregate.covered), (60, 18, 6));
    }
}

#[test]
fn time_reversal_cannot_overlap_a_closed_rollup() {
    let tmp = tempfile::tempdir().unwrap();
    let mut store = Store::open(tmp.path()).unwrap();
    store
        .batch(&[&tick(T), &tick(T + 3), &tick(T + 2 * 86400)])
        .unwrap();
    store.compact(T + 2 * 86400).unwrap();
    assert!(store.record(&tick(T + 1)).is_err());
    let view = Reader::open(tmp.path()).unwrap().query(&filter()).unwrap();
    assert_eq!((view.rx, view.tx, view.covered), (30, 9, 3));
}

#[test]
fn multi_tier_incremental_matches_one_shot_after_downtime() {
    let a = tempfile::tempdir().unwrap();
    let b = tempfile::tempdir().unwrap();
    let mut incremental = Store::open(a.path()).unwrap();
    let mut once = Store::open(b.path()).unwrap();
    let times = [-92, -90, -89, -8, -7, -6, -2, -1, 0]
        .into_iter()
        .flat_map(|day| [0, 1, 20, 31, 590, 601, 3601, 83300].map(|s| T + day * 86400 + s));
    let ticks = times.map(tick).collect::<Vec<_>>();
    for store in [&mut incremental, &mut once] {
        for chunk in ticks.chunks(8) {
            store.batch(&chunk.iter().collect::<Vec<_>>()).unwrap();
        }
    }
    for now in [
        T + 86400,
        T + 86400 + 3601,
        T + 86400 + 7331,
        T + 3 * 86400,
        T + 8 * 86400,
    ] {
        incremental.compact(now).unwrap();
    }
    once.compact(T + 8 * 86400).unwrap();
    for name in ["202310", "202312", "202401"] {
        let read = |root: &std::path::Path| {
            let db = rusqlite::Connection::open_with_flags(
                root.join(format!("traffic-{name}.sqlite")),
                rusqlite::OpenFlags::SQLITE_OPEN_READ_ONLY,
            )
            .unwrap();
            db.prepare("SELECT c.t,c.step,c.seconds,f.rx,f.tx FROM coverage c JOIN flow f USING(t,step) ORDER BY c.t")
                .unwrap().query_map([],|r| Ok([r.get::<_, i64>(0)?,r.get(1)?,r.get(2)?,r.get(3)?,r.get(4)?]))
                .unwrap().collect::<rusqlite::Result<Vec<_>>>().unwrap()
        };
        assert_eq!(read(a.path()), read(b.path()));
    }
    let v = Reader::open(a.path()).unwrap().query(&filter()).unwrap();
    let n = ticks.len() as i64;
    assert_eq!((v.rx, v.tx, v.covered), (10 * n, 3 * n, n));
}

#[test]
fn a_partial_hour_is_not_reported_as_full_coverage() {
    let tmp = tempfile::tempdir().unwrap();
    let mut store = Store::open(tmp.path()).unwrap();
    store
        .batch(&[&tick(T + 4), &tick(T + 8), &tick(T + 3600), &tick(T + 3601)])
        .unwrap();
    store.compact(T + 92 * 86400).unwrap();
    let reader = Reader::open(tmp.path()).unwrap();
    let overview = reader.overview().unwrap();
    assert_eq!(overview.runs, [(T, T + 3600, 2), (T + 3600, T + 7200, 2)]);
    assert_eq!(overview.points.iter().map(|p| p.observed).sum::<i64>(), 4);
    assert_eq!(overview.points.iter().map(|p| p.bytes_in).sum::<i64>(), 40);
    let legacy = reader.coverage().unwrap();
    // An old client only knows precise intervals. It cannot display the
    // in-bucket placement of sparse observations from an archived hour.
    assert!(legacy.iter().map(|(a, b)| b - a).sum::<i64>() <= 4);
}

#[test]
fn a_missing_coverage_row_cannot_silently_hide_bytes() {
    let tmp = tempfile::tempdir().unwrap();
    let mut store = Store::open(tmp.path()).unwrap();
    store.batch(&[&tick(T), &tick(T + 1)]).unwrap();
    drop(store);
    let file = tmp.path().join("traffic-202401.sqlite");
    let db = rusqlite::Connection::open(file).unwrap();
    db.execute("DELETE FROM coverage WHERE t=?", [T]).unwrap();
    assert!(Reader::open(tmp.path()).unwrap().query(&filter()).is_err());
    assert!(Reader::open(tmp.path()).unwrap().overview().is_err());
}

#[test]
fn last_accepted_cancel_cannot_publish_a_snapshot() {
    use rustwire_core::Operation;
    use rustwire_storage::backups;
    use std::sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
    };
    let dir = tempfile::tempdir().unwrap();
    let mut store = Store::open(dir.path()).unwrap();
    store.record(&tick(T)).unwrap();
    let flag = Arc::new(AtomicBool::new(false));
    let result = store.maintain(
        Operation::Clear {
            start: T,
            end: T + 1,
        },
        &flag,
        |n| {
            // Simulate a cancellation accepted immediately before the writer
            // took the lock to publish its final commit fence.
            if n == 95 {
                flag.store(true, Ordering::Release)
            }
        },
    );
    assert!(result.is_err());
    assert!(backups(dir.path()).unwrap().is_empty());
    assert_eq!(store.count(), 1);
    assert!(
        std::fs::read_dir(dir.path())
            .unwrap()
            .all(|p| !p.unwrap().path().is_dir())
    );
}

#[test]
fn a_catalog_write_failure_does_not_leave_published_directories() {
    use rustwire_core::Operation;
    use rustwire_storage::{backups, checkpoint_upgrade};
    let dir = tempfile::tempdir().unwrap();
    let mut store = Store::open(dir.path()).unwrap();
    store.record(&tick(T)).unwrap();
    let stop = std::sync::Arc::default();
    store.maintain(Operation::Backup, &stop, |_| {}).unwrap();
    let before = backups(dir.path()).unwrap();
    let db = rusqlite::Connection::open(dir.path().join("vault.sqlite")).unwrap();
    db.execute_batch(
        "CREATE TRIGGER fail BEFORE INSERT ON copies BEGIN SELECT RAISE(ABORT,'full'); END",
    )
    .unwrap();
    drop(db);
    for op in [
        Operation::Backup,
        Operation::Clear {
            start: T,
            end: T + 1,
        },
        Operation::Restore {
            slot: before[0].slot,
        },
    ] {
        assert!(store.maintain(op, &stop, |_| {}).is_err());
        assert_eq!(store.count(), 1);
    }
    drop(store);
    assert!(checkpoint_upgrade(dir.path(), false).is_err());
    let list = backups(dir.path()).unwrap();
    assert_eq!(list.len(), 1);
    assert_eq!(list[0].slot, before[0].slot);
    assert_eq!(
        std::fs::read_dir(dir.path())
            .unwrap()
            .filter(|f| f.as_ref().unwrap().path().is_dir())
            .count(),
        1
    );
    let v = Reader::open(dir.path()).unwrap().query(&filter()).unwrap();
    assert_eq!((v.rx, v.tx), (10, 3));
}

#[cfg(windows)]
#[test]
fn failed_forget_preserves_the_snapshot_and_its_catalog_entry() {
    use rustwire_core::Operation;
    use rustwire_storage::backups;
    use std::os::windows::fs::OpenOptionsExt;
    let dir = tempfile::tempdir().unwrap();
    let mut store = Store::open(dir.path()).unwrap();
    store.record(&tick(T)).unwrap();
    let stop = std::sync::Arc::default();
    store.maintain(Operation::Backup, &stop, |_| {}).unwrap();
    let slot = backups(dir.path()).unwrap()[0].slot;
    let root = dir.path().join(format!("set-{slot}"));
    let file = root.join("traffic-202401.sqlite");
    let blocker = std::fs::OpenOptions::new()
        .read(true)
        .share_mode(3)
        .open(&file)
        .unwrap();
    assert!(
        store
            .maintain(Operation::Forget { slot }, &stop, |_| {})
            .is_err()
    );
    assert_eq!(backups(dir.path()).unwrap().len(), 1);
    assert!(root.join("index.sqlite").is_file());
    drop(blocker);
    let extra = root.join("unrelated");
    std::fs::write(&extra, b"do not delete").unwrap();
    assert!(
        store
            .maintain(Operation::Forget { slot }, &stop, |_| {})
            .is_err()
    );
    assert_eq!(std::fs::read(&extra).unwrap(), b"do not delete");
    assert!(file.is_file() && root.join("index.sqlite").is_file());
    assert_eq!(backups(dir.path()).unwrap().len(), 1);
    std::fs::remove_file(extra).unwrap();
    store
        .maintain(Operation::Restore { slot }, &stop, |_| {})
        .unwrap();
    store
        .maintain(Operation::Forget { slot }, &stop, |_| {})
        .unwrap();
    assert!(!root.exists());
    assert_eq!(store.count(), 1);
}

#[test]
fn upgrading_a_direct_writer_never_migrates_the_rollback_database_in_place() {
    let dir = tempfile::tempdir().unwrap();
    let mut store = Store::open(dir.path()).unwrap();
    store.record(&tick(T)).unwrap();
    drop(store);
    let root = dir.path();
    let index = root.join("index.sqlite");
    rusqlite::Connection::open(&index)
        .unwrap()
        .execute_batch("DROP TABLE capture_meta;DELETE FROM migrated;")
        .unwrap();
    let original = std::fs::read(&index).unwrap();
    let month = root.join("traffic-202401.sqlite");
    let raw = std::fs::read(&month).unwrap();
    let activation = rustwire_storage::Activation::prepare(root, None)
        .unwrap()
        .unwrap();
    let mut modern = Store::open(root).unwrap();
    modern.record(&tick(T + 1)).unwrap();
    drop(modern);
    assert!(original == std::fs::read(&index).unwrap());
    assert!(raw == std::fs::read(&month).unwrap());
    activation.undo().unwrap();
    assert_eq!(
        Reader::open(root).unwrap().bounds().unwrap(),
        Some((T, T + 1))
    );
    assert!(original == std::fs::read(&index).unwrap());
    assert!(raw == std::fs::read(&month).unwrap());
}

#[test]
fn program_rollback_selects_only_the_matching_set_and_is_itself_reversible() {
    use rustwire_core::Operation;
    use rustwire_storage::{Activation, backups};
    let tmp = tempfile::tempdir().unwrap();
    let base = tmp.path();
    let v1 = base.join("first.bin");
    let v2 = base.join("second.bin");
    let v3 = base.join("third.bin");
    for (path, bytes) in [(&v1, b"one" as &[u8]), (&v2, b"two"), (&v3, b"three")] {
        std::fs::write(path, bytes).unwrap();
    }
    let read = || Reader::open(base).unwrap().query(&filter()).unwrap().rx;
    let write = |t| Store::open(base).unwrap().record(&tick(t)).unwrap();
    write(T);
    let first = Activation::prepare(base, None).unwrap().unwrap();
    write(T + 1);
    first.bind_previous(&v1).unwrap();
    assert_eq!(read(), 20);
    assert!(Activation::prepare(base, Some(&v2)).is_err());
    assert_eq!(read(), 20);
    let staged = Activation::prepare(base, Some(&v1)).unwrap().unwrap();
    assert_eq!(read(), 10);
    staged.undo().unwrap();
    assert_eq!(read(), 20);
    let second = Activation::prepare(base, None).unwrap().unwrap();
    write(T + 2);
    second.bind_previous(&v2).unwrap();
    assert_eq!(read(), 30);
    assert!(Activation::prepare(base, Some(&v1)).is_err());
    let snapshots = backups(base).unwrap();
    let paired = snapshots
        .iter()
        .find(|v| v.reason == "服务回退点")
        .unwrap()
        .slot;
    assert_ne!(paired, 0);
    assert!(snapshots.iter().all(|v| !v.reason.contains("program-v1")));
    let mut s = Store::open(base).unwrap();
    assert!(
        s.maintain(
            Operation::Forget { slot: paired },
            &Default::default(),
            |_| {}
        )
        .is_err()
    );
    s.maintain(
        Operation::Clear {
            start: T + 1,
            end: T + 2,
        },
        &Default::default(),
        |_| {},
    )
    .unwrap();
    drop(s);
    assert_eq!(read(), 20);
    let back = Activation::prepare(base, Some(&v2)).unwrap().unwrap();
    let old = Reader::open(base).unwrap().query(&filter()).unwrap();
    assert_eq!((old.range, old.rx), ((T, T + 2), 20));
    back.bind_previous(&v3).unwrap();
    write(T + 10);
    let forward = Activation::prepare(base, Some(&v3)).unwrap().unwrap();
    assert_eq!(read(), 20);
    assert_eq!(
        Reader::open(base).unwrap().bounds().unwrap(),
        Some((T, T + 3))
    );
    forward.undo().unwrap();
    assert_eq!(read(), 30);
}

#[test]
fn damaged_paired_history_cannot_replace_the_current_set() {
    use rustwire_storage::Activation;
    let tmp = tempfile::tempdir().unwrap();
    let base = tmp.path();
    let image = base.join("binary");
    std::fs::write(&image, b"only a fixture").unwrap();
    Store::open(base).unwrap().record(&tick(T)).unwrap();
    let activation = Activation::prepare(base, None).unwrap().unwrap();
    Store::open(base).unwrap().record(&tick(T + 1)).unwrap();
    activation.bind_previous(&image).unwrap();
    std::fs::write(base.join("traffic-202401.sqlite"), b"damaged").unwrap();
    assert!(Activation::prepare(base, Some(&image)).is_err());
    assert_eq!(Reader::open(base).unwrap().query(&filter()).unwrap().rx, 20);
}

#[cfg(unix)]
#[test]
fn readonly_snapshot_file_cannot_be_forgotten_on_unix() {
    use rustwire_core::Operation;
    use rustwire_storage::backups;
    use std::os::unix::fs::PermissionsExt;
    let dir = tempfile::tempdir().unwrap();
    let mut store = Store::open(dir.path()).unwrap();
    store.record(&tick(T)).unwrap();
    let stop = std::sync::Arc::default();
    store.maintain(Operation::Backup, &stop, |_| {}).unwrap();
    let slot = backups(dir.path()).unwrap()[0].slot;
    let root = dir.path().join(format!("set-{slot}"));
    let file = root.join("traffic-202401.sqlite");
    let original_mode = file.metadata().unwrap().permissions().mode();
    std::fs::set_permissions(&file, std::fs::Permissions::from_mode(0o444)).unwrap();
    assert!(
        store
            .maintain(Operation::Forget { slot }, &stop, |_| {})
            .is_err()
    );
    assert_eq!(backups(dir.path()).unwrap().len(), 1);
    assert!(file.is_file() && root.join("index.sqlite").is_file());
    std::fs::set_permissions(&file, std::fs::Permissions::from_mode(original_mode)).unwrap();
    store
        .maintain(Operation::Restore { slot }, &stop, |_| {})
        .unwrap();
    store
        .maintain(Operation::Forget { slot }, &stop, |_| {})
        .unwrap();
    assert!(!root.exists());
    assert_eq!(store.count(), 1);
}

#[cfg(unix)]
#[test]
fn symlinked_snapshot_directory_is_rejected() {
    use std::os::unix::fs::symlink;
    let dir = tempfile::tempdir().unwrap();
    let outside = tempfile::tempdir().unwrap();
    symlink(outside.path(), dir.path().join("set-99")).unwrap();
    assert!(Store::open(&dir.path().join("set-99")).is_err());
}

#[test]
fn fold_only_matching_rows_and_keep_original_counts_and_directions() {
    use rustwire_core::Kind;
    let tmp = tempfile::tempdir().unwrap();
    let mut s = Store::open(tmp.path()).unwrap();
    let mut t = tick(T);
    let mut mapped = t.flows[0].clone();
    mapped.endpoints.remote = "[::ffff:203.0.113.2]:443".parse().unwrap();
    mapped.endpoints.local = "[::ffff:192.0.2.5]:6000".parse().unwrap();
    mapped.app.path = "c:/example/BROWSER.exe".into();
    t.flows.push(mapped);
    let mut udp = t.flows[0].clone();
    udp.endpoints.protocol = 17;
    t.flows.push(udp);
    let mut port = t.flows[0].clone();
    port.endpoints.remote.set_port(8443);
    t.flows.push(port);
    s.record(&t).unwrap();
    let r = Reader::open(tmp.path()).unwrap();
    let v = r
        .query(&Filter {
            hosts: true,
            ..filter()
        })
        .unwrap();
    assert_eq!((s.count(), v.matches, v.rx, v.tx), (4, 1, 40, 12));
    let v = r
        .query(&Filter {
            protocol: Some(6),
            port: Some(443),
            ..filter()
        })
        .unwrap();
    assert_eq!((v.matches, v.rx, v.tx), (1, 20, 6));
    assert_eq!(r.alerts(0, Some(Kind::Host), T).unwrap().items.len(), 1);
    assert_eq!(r.alerts(0, Some(Kind::App), T).unwrap().items.len(), 1);
}

#[test]
fn first_use_is_event_order_even_across_batches_and_rollback() {
    use rustwire_core::Kind;
    let tmp = tempfile::tempdir().unwrap();
    let mut s = Store::open(tmp.path()).unwrap();
    let mut t = tick(T + 10);
    t.flows.extend(tick(T + 8).flows);
    s.record(&t).unwrap();
    let r = Reader::open(tmp.path()).unwrap();
    let check = |at| {
        for kind in [Kind::App, Kind::Host] {
            let feed = r.alerts(0, Some(kind), T + 15).unwrap();
            assert_eq!(feed.items.len(), 1);
            assert_eq!(feed.items[0].at, at);
        }
    };
    check(T + 8);
    let mut late = tick(T + 11);
    late.flows = tick(T + 3).flows;
    let mut invalid = tick(T + 12);
    invalid.flows[0].bytes.rx = u64::MAX;
    assert!(s.batch(&[&late, &invalid]).is_err());
    check(T + 8);
    s.record(&late).unwrap();
    check(T + 3);
    assert_eq!(r.query(&filter()).unwrap().rx, 30);
}

#[test]
fn delayed_quota_notifies_previous_month_once_without_charging_current_month() {
    use chrono::{Local, TimeZone};
    use rustwire_core::{Kind, Policy};
    let tmp = tempfile::tempdir().unwrap();
    let mut s = Store::open(tmp.path()).unwrap();
    let at = Local
        .with_ymd_and_hms(2024, 2, 1, 0, 0, 0)
        .earliest()
        .unwrap()
        .timestamp();
    s.configure(&Policy {
        quota: true,
        monthly_bytes: 1_000_000,
        ..Default::default()
    })
    .unwrap();
    let mut old = tick(at - 1);
    old.flows[0].bytes = Bytes { rx: 900_000, tx: 0 };
    s.record(&old).unwrap();
    old.flows[0].bytes.rx = 200_000;
    for offset in 0..2 {
        let mut next = tick(at + offset);
        next.flows.extend(old.flows.clone());
        s.record(&next).unwrap();
    }
    let r = Reader::open(tmp.path()).unwrap();
    let feed = r.alerts(0, Some(Kind::Quota), at).unwrap();
    assert_eq!(feed.month_bytes, 26);
    assert_eq!(feed.items.len(), 1);
    assert_eq!((feed.items[0].at, feed.items[0].value), (at - 1, 1_100_000));
    assert_eq!(r.alerts(0, None, at - 1).unwrap().month_bytes, 1_300_000);
}

#[test]
fn gap_with_bytes_is_not_a_fully_observed_second_even_after_rollup() {
    let tmp = tempfile::tempdir().unwrap();
    let mut s = Store::open(tmp.path()).unwrap();
    let mut ticks: Vec<_> = (0..30).map(|i| tick(T + i)).collect();
    ticks[9].lost = 1;
    s.batch(&ticks.iter().collect::<Vec<_>>()).unwrap();
    let r = Reader::open(tmp.path()).unwrap();
    assert_eq!(r.coverage().unwrap(), [(T, T + 9), (T + 10, T + 30)]);
    assert_eq!(
        r.overview().unwrap().runs,
        [(T, T + 9, 9), (T + 10, T + 30, 20)]
    );
    let v = r.query(&filter()).unwrap();
    assert_eq!((v.rx, v.tx, v.covered, v.gaps.len()), (300, 90, 30, 1));
    s.compact(T + 2 * 86400).unwrap();
    assert!(r.coverage().unwrap().is_empty());
    let v = r.query(&filter()).unwrap();
    assert_eq!((v.rx, v.tx, v.max_step, v.gaps.len()), (300, 90, 30, 1));
}

#[test]
fn physical_tunnel_and_loopback_are_not_extra_app_bytes() {
    use rustwire_core::Interface;
    let tmp = tempfile::tempdir().unwrap();
    let mut s = Store::open(tmp.path()).unwrap();
    let mut t = tick(T);
    t.loopback = Bytes { rx: 2000, tx: 2000 };
    for (i, physical) in [(1, true), (2, false)] {
        t.interfaces.push(Interface {
            luid: i,
            physical,
            valid: true,
            bytes: Bytes { rx: 110, tx: 40 },
            ..Default::default()
        });
    }
    let mut tunnel = t.flows[0].clone();
    tunnel.app.path = r"C:\Test\Tunnel.exe".into();
    tunnel.endpoints.remote = "198.51.100.2:1000".parse().unwrap();
    tunnel.bytes = Bytes { rx: 110, tx: 40 };
    t.flows.push(tunnel);
    s.record(&t).unwrap();
    let v = Reader::open(tmp.path()).unwrap().query(&filter()).unwrap();
    // Two independent socket owners. Do not invent a causal relationship
    // between their bytes, or infer physical internet usage from their sum.
    assert_eq!((v.matches, v.rx, v.tx), (2, 120, 43));
}

#[test]
fn late_spike_at_the_sixty_second_boundary_survives_catch_up() {
    use rustwire_core::{Kind, Policy};
    let dir = tempfile::tempdir().unwrap();
    let mut store = Store::open(dir.path()).unwrap();
    store
        .configure(&Policy {
            bytes_per_second: 1000,
            ..Policy::default()
        })
        .unwrap();
    let mut first = tick(T);
    first.flows[0].bytes = Bytes { rx: 600, tx: 0 };
    store.record(&first).unwrap();
    for start in (1..=60).step_by(15) {
        let mut group: Vec<_> = (start..start + 15).map(|i| tick(T + i)).collect();
        if start == 46 {
            group[14].flows.push(first.flows[0].clone());
        }
        store.batch(&group.iter().collect::<Vec<_>>()).unwrap();
    }
    let r = Reader::open(dir.path()).unwrap();
    let feed = r.alerts(0, Some(Kind::Spike), T + 60).unwrap();
    assert_eq!(feed.items.len(), 1);
    assert_eq!((feed.items[0].at, feed.items[0].value), (T, 1200));
    let v = r.query(&filter()).unwrap();
    assert_eq!((v.rx, v.tx, v.covered), (1800, 180, 61));
}
