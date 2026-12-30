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
    let bare = reader
        .query(&Filter {
            start: T + 600,
            end: T + 602,
            ..f
        })
        .unwrap();
    assert!(bare.rows[0].detail.is_empty());
}
