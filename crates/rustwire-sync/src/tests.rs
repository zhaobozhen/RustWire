use super::*;
#[path = "wire_tests.rs"]
mod wire;
use rustwire_core::{Filter, replication::Record};
use std::sync::atomic::Ordering;

// Winsock shutdown on a cloned handle need not wake another thread's read.
// Poll cancellation between requests only; a timeout in the middle of a
// request still fails the test, as do all protocol and client-side errors.
pub(super) fn serve_peer(
    socket: std::net::TcpStream,
    stop: &AtomicBool,
    mut respond: impl FnMut(&mut std::io::BufReader<std::net::TcpStream>) -> Result<bool>,
) -> Result<()> {
    use std::{
        io::{BufRead, BufReader, ErrorKind},
        time::Duration,
    };
    socket.set_read_timeout(Some(Duration::from_millis(500)))?;
    let mut reader = BufReader::new(socket);
    while !stop.load(Ordering::Acquire) {
        match reader.fill_buf() {
            Err(e) if matches!(e.kind(), ErrorKind::WouldBlock | ErrorKind::TimedOut) => continue,
            Err(e)
                if matches!(
                    e.kind(),
                    ErrorKind::ConnectionReset | ErrorKind::ConnectionAborted
                ) =>
            {
                break;
            }
            Err(e) => return Err(e.into()),
            Ok([]) => break,
            Ok(_) => {}
        }
        if !respond(&mut reader)? {
            break;
        }
    }
    Ok(())
}

fn row(t: i64, rx: i64) -> Record {
    Record {
        t,
        step: 1,
        observed: 1,
        app: Some(-8),
        name: "Browser.exe".into(),
        path: r"C:\Users\Example\Apps\Browser.exe".into(),
        host: Some("2001:db8::42".parse().unwrap()),
        port: Some(443),
        protocol: Some(6),
        rx,
        tx: 1,
        aliases: vec![
            ("img.example.test".into(), Some(t)),
            ("/home/no/private.data".into(), None),
        ],
        ..Default::default()
    }
}
fn join(tmp: &Path, which: &str, target: &Target, key: &str, create: bool) -> Result<Profile> {
    Profile::connect_at(
        &tmp.join(format!("library-{which}")),
        tmp.join(format!("cache-{which}")),
        target.clone(),
        which,
        key,
        create,
    )
}
fn publish(p: &Profile, rx: i64) -> Result<Vec<Replica>> {
    p.sync(&AtomicBool::new(false), |w| {
        w.range("import", 1, 100, 150, "1", |sink| sink(row(100, 5)))?;
        w.range("windows", 1, 150, 240, &rx.to_string(), |sink| {
            sink(row(151, rx))?;
            sink(Record {
                t: 152,
                step: 1,
                observed: 1,
                ..Default::default()
            })
        })?;
        w.commit(true)
    })
}
pub(super) fn roundtrip(tmp: &Path, target: Target) -> Result<()> {
    let key = random_id()?;
    let mut a = join(tmp, "first", &target, &key, true)?;
    assert!(join(tmp, "collision", &target, &key, true).is_err());
    assert!(join(tmp, "wrong", &target, &random_id()?, false).is_err());
    let mut b = join(tmp, "second", &target, &key, false)?;
    a.set_publishing(true)?;
    let stop = AtomicBool::new(false);
    let one = publish(&a, 15)?;
    let v = one[0].version();
    assert_eq!(publish(&a, 15)?[0].version(), v);
    let other = b.sync(&stop, |_| panic!("reader published"))?;
    assert_eq!(other[0].version(), v);
    let f = Filter {
        width: 80,
        start: 100,
        end: 180,
        ..Default::default()
    };
    let app = other[0].query(&f, &stop)?;
    assert_eq!((app.rx, app.tx, app.covered, app.matches), (20, 2, 3, 1));
    assert!(!app.gaps.is_empty());
    assert_eq!(app.rows[0].name, "Browser.exe");
    assert!(app.rows[0].detail.is_empty());
    assert_ne!(app.rows[0].app, Some(-8));
    let hosts = other[0].query(
        &Filter {
            hosts: true,
            app: app.rows[0].app,
            search: "img.example".into(),
            ..f.clone()
        },
        &stop,
    )?;
    assert_eq!(hosts.rows[0].name, "2001:db8::42");
    assert!(!hosts.rows[0].detail.contains("private"));
    let detail = other[0].detail(&f, &hosts.rows[0], &stop)?;
    assert_eq!(
        (
            detail.endpoints[0].number,
            detail.endpoints[0].protocol,
            detail.endpoints[0].rx
        ),
        (Some(443), Some(6), 20)
    );
    assert_eq!(
        other[0]
            .query(
                &Filter {
                    port: Some(80),
                    ..f.clone()
                },
                &stop
            )?
            .rx,
        0
    );
    a.sync(&stop, |w| {
        w.range("windows", 1, 150, 240, "changed", |sink| sink(row(152, 30)))?;
        w.commit(true)
    })?;
    let new = b.sync(&stop, |_| unreachable!())?;
    assert_eq!(new[0].query(&f, &stop)?.rx, 30);
    assert_eq!(other[0].query(&f, &stop)?.rx, 20);
    b.set_publishing(true)?;
    assert_eq!(publish(&b, 60)?.len(), 2);
    let all = a.sync(&stop, |_| Ok(()))?;
    let mut totals = all
        .iter()
        .map(|r| r.query(&f, &stop).unwrap().rx)
        .collect::<Vec<_>>();
    totals.sort_unstable();
    assert_eq!(totals, [30, 65]);
    b.paused = true;
    let offline = b.cached()?;
    assert!(offline.iter().all(|r| r.query(&f, &stop).is_ok()));
    assert!(b.sync(&stop, |_| Ok(())).is_err());
    stop.store(true, Ordering::Release);
    assert!(other[0].query(&f, &stop).is_err());
    Ok(())
}
fn folder(tmp: &Path) -> Target {
    let dir = tmp.join("vault");
    fs::create_dir(&dir).unwrap();
    Target::new(Backend::Folder, dir.to_str().unwrap().to_owned())
}
#[test]
fn folder_devices_are_independent_and_deduplicate() -> Result<()> {
    let tmp = tempfile::tempdir()?;
    roundtrip(tmp.path(), folder(tmp.path()))?;
    for path in [
        tmp.path().join("vault"),
        tmp.path().join("vault/objects"),
        tmp.path().join("cache-first"),
    ] {
        for e in fs::read_dir(path)? {
            let entry = e?;
            if !entry.file_type()?.is_file() {
                continue;
            }
            let bytes = fs::read(entry.path())?;
            for word in [
                "img.example.test",
                "Browser.exe",
                "Users",
                "2001:db8",
                "private.data",
            ] {
                assert!(!bytes.windows(word.len()).any(|w| w == word.as_bytes()));
            }
        }
    }
    Ok(())
}
#[test]
fn missing_or_corrupt_objects_never_publish_a_partial_view() -> Result<()> {
    let tmp = tempfile::tempdir()?;
    let target = folder(tmp.path());
    let key = random_id()?;
    let mut a = join(tmp.path(), "a", &target, &key, true)?;
    a.set_publishing(true)?;
    let original = publish(&a, 10)?;
    let stop = AtomicBool::new(false);
    let b = join(tmp.path(), "b", &target, &key, false)?;
    let replica = b.sync(&stop, |_| unreachable!())?.remove(0);
    let pack = &original[0].manifest.segments[0].packs[0];
    let file = tmp.path().join("vault/objects").join(&pack.hash);
    let bytes = fs::read(&file)?;
    fs::write(&file, &bytes[..bytes.len() / 2])?;
    let f = Filter {
        width: 20,
        ..Default::default()
    };
    assert!(replica.query(&f, &stop).is_err());
    fs::write(&file, bytes)?;
    assert_eq!(replica.query(&f, &stop)?.rx, 15);
    let head = fs::read_dir(tmp.path().join("vault"))?
        .flatten()
        .find(|f| f.file_name().to_string_lossy().starts_with("c-"))
        .unwrap()
        .path();
    fs::write(
        head.with_file_name(format!("c-{}-1-{}", a.device(), random_id()?)),
        b"fork",
    )?;
    assert!(b.sync(&stop, |_| Ok(())).is_err());
    assert_eq!(b.cached()?[0].query(&f, &stop)?.rx, 15);
    Ok(())
}
#[test]
fn incomplete_revision_falls_back_only_to_a_whole_cached_parent() -> Result<()> {
    let tmp = tempfile::tempdir()?;
    let target = folder(tmp.path());
    let key = random_id()?;
    let mut a = join(tmp.path(), "a", &target, &key, true)?;
    a.set_publishing(true)?;
    let b = join(tmp.path(), "b", &target, &key, false)?;
    let stop = AtomicBool::new(false);
    publish(&a, 10)?;
    let first = b.sync(&stop, |_| unreachable!())?.remove(0);
    let f = Filter {
        width: 90,
        start: 100,
        end: 152,
        ..Default::default()
    };
    assert_eq!(first.query(&f, &stop)?.rx, 15);
    let next = publish(&a, 90)?;
    let missing = &next[0].manifest.segments[1].packs[0].hash;
    let path = tmp.path().join("vault/objects").join(missing);
    let data = fs::read(&path)?;
    fs::remove_file(&path)?;
    let second = b.sync(&stop, |_| unreachable!())?.remove(0);
    let fallback = second.prepare(&f, &stop)?;
    assert_eq!(fallback.version(), first.version());
    assert_eq!(fallback.query(&f, &stop)?.rx, 15);
    let latest = publish(&a, 110)?;
    let missing = &latest[0].manifest.segments[1].packs[0].hash;
    fs::remove_file(tmp.path().join("vault/objects").join(missing))?;
    let third = b.sync(&stop, |_| unreachable!())?.remove(0);
    assert_eq!(third.prepare(&f, &stop)?.version(), first.version());
    assert!(a.sync(&stop, |w| w.require_sources(["windows"])).is_err());
    a.sync(&stop, |w| w.require_sources(["windows", "import"]))?;
    fs::write(path, data)?;
    assert_eq!(second.prepare(&f, &stop)?.query(&f, &stop)?.rx, 95);
    Ok(())
}

#[test]
fn incremental_scale_and_cancel_do_not_republish_unchanged_hours() -> Result<()> {
    let tmp = tempfile::tempdir()?;
    let target = folder(tmp.path());
    let key = random_id()?;
    let mut a = join(tmp.path(), "a", &target, &key, true)?;
    a.set_publishing(true)?;
    let stop = AtomicBool::new(false);
    for hours in [1i64, 10, 10] {
        let mut reads = 0;
        let old = if hours == 1 {
            0
        } else {
            fs::read_dir(tmp.path().join("vault/objects"))?.count()
        };
        let snapshot = a.sync(&stop, |writer| {
            for h in 1..=hours {
                writer.range("windows", 1, h * 3600, h * 3600 + 3600, "fixed", |sink| {
                    reads += 1;
                    for i in 0..1000 {
                        let mut r = row(h * 3600 + i, 5);
                        r.path = format!("C:\\Examples\\sample-{}.exe", i % 200);
                        sink(r)?;
                    }
                    Ok(())
                })?;
            }
            writer.commit(true)
        })?;
        let f = Filter {
            width: 120,
            page: 1,
            ..Default::default()
        };
        let result = snapshot[0].query(&f, &stop)?;
        assert_eq!(
            (result.matches, result.rows.len(), result.rx),
            (200, 50, hours * 5000)
        );
        let new = fs::read_dir(tmp.path().join("vault/objects"))?.count();
        if hours == 1 {
            assert_eq!(reads, 1)
        } else if reads == 0 {
            assert_eq!(old, new)
        } else {
            assert_eq!(reads, 9);
        }
        assert_eq!(new, hours as usize + if hours == 1 { 1 } else { 2 });
    }
    assert!(
        a.sync(&stop, |w| {
            w.range("windows", 1, 3600, 7200, "new", |put| put(row(3601, 1)))?;
            stop.store(true, Ordering::Release);
            w.commit(true)
        })
        .is_err()
    );
    stop.store(false, Ordering::Release);
    assert_eq!(
        a.cached()?[0]
            .query(
                &Filter {
                    width: 100,
                    ..Default::default()
                },
                &stop
            )?
            .rx,
        50000
    );
    Ok(())
}

#[test]
fn dns_events_are_filtered_before_dedup_even_when_carrier_row_is_outside_selection() -> Result<()> {
    let tmp = tempfile::tempdir()?;
    let mut a = join(tmp.path(), "a", &folder(tmp.path()), &random_id()?, true)?;
    a.set_publishing(true)?;
    let stop = AtomicBool::new(false);
    let r = a
        .sync(&stop, |w| {
            w.range("windows", 1, 0, 3600, "1", |sink| {
                let mut first = row(1, 1);
                first.aliases = vec![
                    ("example.test".into(), Some(60)),
                    ("example.test".into(), Some(2400)),
                ];
                sink(first)?;
                let mut next = row(70, 9);
                next.aliases.clear();
                sink(next)
            })?;
            w.commit(true)
        })?
        .remove(0);
    let f = Filter {
        hosts: true,
        width: 100,
        start: 60,
        end: 300,
        ..Default::default()
    };
    let v = r.query(&f, &stop)?;
    assert_eq!(v.rx, 9);
    assert!(v.rows[0].detail.starts_with("example.test · 系统 DNS"));
    assert!(
        r.query(
            &Filter {
                search: "dns".into(),
                ..f
            },
            &stop
        )?
        .rows
        .is_empty()
    );
    Ok(())
}

#[test]
fn closed_intervals_and_bad_input_fail_closed() -> Result<()> {
    let tmp = tempfile::tempdir()?;
    let target = folder(tmp.path());
    let key = random_id()?;
    let mut a = join(tmp.path(), "a", &target, &key, true)?;
    a.set_publishing(true)?;
    let stop = AtomicBool::new(false);
    for rx in [-1, i64::MAX] {
        assert!(
            a.sync(&stop, |w| {
                w.range("windows", 1, 100, 200, "x", |put| {
                    put(row(110, rx))?;
                    put(row(111, 1))
                })?;
                w.commit(true)
            })
            .is_err()
        );
    }
    assert!(
        a.sync(&stop, |w| {
            w.range("windows", 1, 100, 200, "x", |put| {
                put(row(110, 10))?;
                put(row(109, 10))
            })?;
            w.commit(true)
        })
        .is_err()
    );
    assert!(a.cached()?.is_empty());
    assert!(
        Profile::connect_at(
            tmp.path(),
            tmp.path().join("cache-other"),
            target,
            "a",
            &key,
            false
        )
        .is_err()
    );
    let mut insecure = Target::new(Backend::WebDav, "http://example.invalid".into());
    insecure.user = "u".into();
    insecure.password = "p".into();
    assert!(join(tmp.path(), "http", &insecure, &key, false).is_err());
    Ok(())
}
