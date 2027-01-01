use rusqlite::{Connection, params};
use rustwire_glasswire::{import, inspect, summary};
use std::{
    fs,
    path::{Path, PathBuf},
};
use tempfile::TempDir;

fn fixture() -> (TempDir, PathBuf, PathBuf) {
    let tmp = tempfile::tempdir().unwrap();
    let src = tmp.path().join("测试 #100%");
    fs::create_dir_all(src.join("stats")).unwrap();
    let db = Connection::open(src.join("glasswire.db")).unwrap();
    db.execute_batch(
        "CREATE TABLE stats_databases(filename BLOB,timestamp INTEGER,scale INTEGER);
        CREATE TABLE applications(id INTEGER,data BLOB);
        CREATE TABLE hostnames(address BLOB,hostname BLOB);",
    )
    .unwrap();
    let out = tmp.path().join("test.sqlite");
    (tmp, src, out)
}

fn add(dir: &Path, step: i64, start: i64, values: &[(i64, i64, i64)]) -> PathBuf {
    let name = format!("glasswire_stats_{step}sec_{start}.db");
    let path = dir.join("stats").join(&name);
    let scale = match step {
        1 => 1,
        30 => 2,
        600 => 4,
        _ => panic!(),
    };
    Connection::open(dir.join("glasswire.db"))
        .unwrap()
        .execute(
            "INSERT INTO stats_databases VALUES(?1,?2,?3)",
            params![name.as_bytes(), start, scale],
        )
        .unwrap();
    let db = Connection::open(&path).unwrap();
    db.execute_batch(
        "CREATE TABLE traffic_stats(timestamp INTEGER,app_id INTEGER,remote_host BLOB,
        remote_port INTEGER,remote_host_region BLOB,protocol INTEGER,flags INTEGER,
        inbound_bytes INTEGER,outbound_bytes INTEGER,threat_level INTEGER);",
    )
    .unwrap();
    for (t, rx, tx) in values {
        db.execute(
            "INSERT INTO traffic_stats VALUES(?1,-17,x'FF',443,NULL,6,0,?2,?3,0)",
            params![t, rx, tx],
        )
        .unwrap();
    }
    path
}

#[test]
fn hierarchical_overlap_exact_boundaries_and_signed_ids() {
    let (_tmp, src, out) = fixture();
    add(&src, 1, 0, &[(1, 3, 4), (29, 1, 2), (30, 2, 2)]);
    add(&src, 30, 0, &[(0, 4, 6), (30, 1, 1)]);
    add(&src, 600, 0, &[(0, 6, 8), (600, 4, 8)]);
    let r = inspect(&src).unwrap();
    assert_eq!(
        (r.rows, r.raw_rows, r.received, r.sent, r.start, r.end),
        (4, 7, 10, 16, 1, 1200)
    );
    assert_eq!((r.matched, r.finer_wins, r.coarser_wins), (2, 1, 0));
    import(&src, &out).unwrap();
    let bytes = fs::read(&out).unwrap();
    assert!(import(&src, &out).unwrap().contains("新增 0"));
    assert_eq!(bytes, fs::read(&out).unwrap());
    let db = Connection::open(&out).unwrap();
    let count: i64 = db
        .query_row(
            "SELECT COUNT(*) FROM traffic WHERE app_id=-17 AND remote_host=x'FF' AND step=1",
            [],
            |r| r.get(0),
        )
        .unwrap();
    assert_eq!(count, 3);
    db.execute("DELETE FROM traffic WHERE step=600", [])
        .unwrap();
    assert!(summary(&out).is_err());
    assert!(import(&src, &out).is_err());
}

#[test]
fn conflicting_directions_do_not_mix() {
    let (_tmp, src, _) = fixture();
    add(&src, 1, 0, &[(1, 100, 1)]);
    add(&src, 30, 0, &[(0, 5, 8)]);
    let r = inspect(&src).unwrap();
    assert_eq!((r.coarser_wins, r.received, r.sent), (1, 5, 8));
}

#[test]
fn ambiguous_and_invalid_rows_are_rejected() {
    for (step, rows) in [
        (1, vec![(1, -1, 2)]),
        (30, vec![(1, 2, 2)]),
        (1, vec![(1, i64::MAX, 0), (2, 1, 0)]),
        (1, vec![]),
    ] {
        let (_tmp, src, out) = fixture();
        add(&src, step, 0, &rows);
        assert!(import(&src, &out).is_err());
        assert!(!out.exists());
    }
    let (_tmp, src, _) = fixture();
    add(&src, 1, 0, &[(10, 1, 1)]);
    add(&src, 1, 10, &[(10, 2, 2)]);
    assert!(inspect(&src).is_err());
}

#[test]
fn wal_and_missing_or_corrupt_shards() {
    let (_tmp, src, out) = fixture();
    let path = add(&src, 1, 0, &[(1, 1, 1)]);
    let wal = path.with_file_name("glasswire_stats_1sec_0.db-wal");
    fs::write(&wal, b"unmerged").unwrap();
    assert!(inspect(&src).is_err());
    fs::rename(wal, src.join("stats/glasswire_stats_1sec_99.db-wal")).unwrap();
    assert_eq!(inspect(&src).unwrap().orphan_files, 1);
    fs::write(&path, b"broken").unwrap();
    assert!(import(&src, &out).is_err());
    fs::remove_file(path).unwrap();
    assert!(inspect(&src).is_err());
    assert!(!out.exists());
}

#[test]
fn failed_write_rolls_back_and_never_overwrites() {
    let (tmp, src, out) = fixture();
    let path = add(&src, 1, 0, &[(1, 1, 1)]);
    assert!(import(&src, &src.join("bad.sqlite")).is_err());
    let db = Connection::open(path).unwrap();
    db.execute("UPDATE traffic_stats SET remote_host='not a blob'", [])
        .unwrap();
    drop(db);
    assert!(import(&src, &out).is_err());
    assert_eq!(fs::read_dir(tmp.path()).unwrap().count(), 1);
    fs::write(&out, b"keep").unwrap();
    assert!(import(&src, &out).is_err());
    assert_eq!(fs::read(out).unwrap(), b"keep");
}

#[test]
fn refuses_wrong_manifest() {
    let (_tmp, src, _) = fixture();
    add(&src, 1, 0, &[(1, 1, 1)]);
    fs::write(
        src.join("SHA256.csv"),
        "RelativePath,Bytes,SHA256\nglasswire.db,1,bad\n",
    )
    .unwrap();
    assert!(inspect(&src).unwrap_err().to_string().contains("SHA256"));
}

use rustwire_glasswire::{
    Cancel, prepare,
    query::{Filter, query},
};
use std::sync::atomic::Ordering;

#[test]
fn metadata_and_filters_keep_exact_bytes() {
    let (_tmp, src, out) = fixture();
    let main = Connection::open(src.join("glasswire.db")).unwrap();
    main.execute(
        "INSERT INTO applications VALUES(-17,?)",
        [b"\x22\x05a.exe\x32\x08C:\\a.exe".as_slice()],
    )
    .unwrap();
    for host in ["a.test", "b.test", "c.test", "d.test", "e.test"] {
        main.execute(
            "INSERT INTO hostnames VALUES(x'080110FF808008',CAST(? AS BLOB))",
            [host],
        )
        .unwrap();
    }
    drop(main);
    let shard = add(
        &src,
        600,
        0,
        &[(0, 1, 2), (3600, 3, 4), (86400, 5, 6), (172800, 7, 8)],
    );
    let db = Connection::open(shard).unwrap();
    db.execute("UPDATE traffic_stats SET remote_host=x'080110FF808008'", [])
        .unwrap();
    drop(db);
    import(&src.join("glasswire.db"), &out).unwrap();
    let stop = Cancel::default();
    let mut filter = Filter {
        start: 3670,
        end: 172821,
        width: 40,
        ..Default::default()
    };
    let apps = query(&out, &filter, &stop).unwrap();
    assert_eq!(apps.range, (3600, 173400));
    assert_eq!((apps.covered, apps.rx, apps.tx), (1800, 15, 18));
    assert_eq!(apps.rows[0].name, "a.exe");
    assert_eq!(apps.rows[0].detail, "C:\\a.exe");
    filter.hosts = true;
    filter.search = "e.test".into();
    let hosts = query(&out, &filter, &stop).unwrap();
    assert_eq!(hosts.rows[0].name, "127.0.0.1");
    assert!(hosts.rows[0].detail.contains("e.test"));
    assert_eq!((hosts.rows[0].rx, hosts.rows[0].tx), (15, 18));
    filter.app = Some(-17);
    filter.protocol = Some(6);
    filter.port = Some(443);
    assert_eq!(query(&out, &filter, &stop).unwrap().rx, 15);
    filter.port = Some(80);
    assert!(query(&out, &filter, &stop).unwrap().rows.is_empty());
    filter.start = 100;
    filter.end = 100;
    assert!(query(&out, &filter, &stop).is_err());
}

#[test]
fn committed_wal_restores_only_on_copy() {
    let (tmp, src, out) = fixture();
    let shard = add(&src, 1, 0, &[(0, 2, 5)]);
    let active = Connection::open(&shard).unwrap();
    active.execute_batch("PRAGMA journal_mode=WAL; PRAGMA wal_autocheckpoint=0; UPDATE traffic_stats SET inbound_bytes=47;").unwrap();
    #[cfg(any(windows, target_os = "macos"))]
    assert!(inspect(&src).is_err());
    let saved = tmp.path().join("offline");
    fs::create_dir_all(saved.join("stats")).unwrap();
    fs::copy(src.join("glasswire.db"), saved.join("glasswire.db")).unwrap();
    for f in fs::read_dir(src.join("stats")).unwrap() {
        let f = f.unwrap();
        fs::copy(f.path(), saved.join("stats").join(f.file_name())).unwrap();
    }
    drop(active);
    let bytes = |dir: &Path| {
        let mut v: Vec<_> = fs::read_dir(dir.join("stats"))
            .unwrap()
            .map(|f| {
                let e = f.unwrap();
                (e.file_name(), fs::read(e.path()).unwrap())
            })
            .collect();
        v.sort();
        v
    };
    let before = bytes(&saved);
    assert_eq!(inspect(&saved).unwrap().received, 47);
    import(&saved, &out).unwrap();
    assert_eq!(bytes(&saved), before);
    let single = saved.join("stats").join(shard.file_name().unwrap());
    let preview = prepare(&single, &Cancel::default(), |_, _| {}).unwrap();
    assert!(!preview.has_metadata());
    assert_eq!(preview.report().received, 47);
}

#[test]
fn pause_and_resume_does_not_duplicate_prior_shards() {
    let (_tmp, src, out) = fixture();
    add(&src, 1, 0, &[(10, 23, 7)]);
    add(&src, 1, 20, &[(30, 35, 3)]);
    let stop = Cancel::default();
    let result = prepare(&src, &stop, |_, _| {})
        .unwrap()
        .publish(&out, &stop, |step, _| {
            if step == 1 {
                stop.store(true, Ordering::Relaxed)
            }
        });
    assert!(result.is_err());
    assert!(!out.exists());
    let mut steps = Vec::new();
    let stop = Cancel::default();
    prepare(&src, &stop, |_, _| {})
        .unwrap()
        .publish(&out, &stop, |step, _| steps.push(step))
        .unwrap();
    assert_eq!(steps[0], 1);
    let v = query(&out, &Filter::default(), &stop).unwrap();
    assert_eq!((v.rx, v.tx, v.covered), (58, 10, 2));
    assert_eq!(v.rows[0].name, "应用 #-17");
}

#[test]
fn source_changes_are_rejected_before_publication() {
    let (_tmp, src, out) = fixture();
    add(&src, 1, 0, &[(0, 1, 1)]);
    let stop = Cancel::default();
    let plan = prepare(&src, &stop, |_, _| {}).unwrap();
    fs::write(src.join("stats/glasswire_stats_1sec_0.db-wal"), b"changed").unwrap();
    assert!(plan.publish(&out, &stop, |_, _| {}).is_err());
    assert!(!out.exists());
}

#[test]
fn unknown_columns_and_truncated_db() {
    let (_tmp, src, out) = fixture();
    let shard = add(&src, 1, 0, &[(0, 1, 1)]);
    let bytes = fs::read(&shard).unwrap();
    Connection::open(&shard)
        .unwrap()
        .execute_batch("ALTER TABLE traffic_stats DROP COLUMN flags")
        .unwrap();
    assert!(inspect(&src).is_err());
    fs::write(&shard, &bytes[..bytes.len() / 2]).unwrap();
    assert!(import(&src, &out).is_err());
    assert!(!out.exists());
}

#[test]
fn same_fingerprint_rejected_if_destination_is_different_or_broken() {
    let (_tmp, src, out) = fixture();
    add(&src, 1, 0, &[(0, 1, 1)]);
    import(&src, &out).unwrap();
    let original = fs::read(&out).unwrap();
    add(&src, 1, 1, &[(1, 1, 1)]);
    assert!(import(&src, &out).is_err());
    assert_eq!(fs::read(&out).unwrap(), original);
}

#[test]
fn detail_narrows_to_current_scope_and_range() {
    let (_tmp, src, out) = fixture();
    let f = add(&src, 1, 0, &[(0, 5, 2), (10, 7, 3), (11, 1, 8), (12, 3, 7)]);
    let db = Connection::open(f).unwrap();
    db.execute_batch(
        "UPDATE traffic_stats SET remote_host=x'080110FF808008' WHERE timestamp=12;
        UPDATE traffic_stats SET remote_port=80 WHERE timestamp=11;",
    )
    .unwrap();
    drop(db);
    import(&src, &out).unwrap();
    let filter = Filter {
        start: 10,
        end: 13,
        ..Default::default()
    };
    let stop = Cancel::default();
    let apps = query(&out, &filter, &stop).unwrap();
    let detail = rustwire_glasswire::query::detail(&out, &filter, &apps.rows[0], &stop).unwrap();
    assert_eq!((detail.first, detail.end, detail.peers), (10, 13, 2));
    assert_eq!(detail.endpoints.len(), 2);
    assert_eq!(
        (detail.endpoints[0].number, detail.endpoints[0].protocol),
        (Some(443), Some(6))
    );
    assert_eq!(detail.endpoints[0].rx, 10);
    let scoped = Filter {
        host: Some(vec![0xff]),
        ..filter
    };
    let detail = rustwire_glasswire::query::detail(&out, &scoped, &apps.rows[0], &stop).unwrap();
    assert_eq!((detail.first, detail.end, detail.peers), (10, 12, 1));
    assert_eq!(detail.endpoints.iter().map(|p| p.tx).sum::<i64>(), 11);
}

#[test]
fn long_queries_use_rollups_and_exact_partial_days() {
    let (_tmp, src, out) = fixture();
    let end = 86400 * 40;
    add(
        &src,
        1,
        0,
        &[
            (2, 1, 2),
            (23, 2, 3),
            (86400, 10, 20),
            (end - 10, 20, 30),
            (end - 8, 100, 200),
        ],
    );
    import(&src, &out).unwrap();
    for hosts in [false, true] {
        let f = Filter {
            start: 22,
            end: end - 9,
            hosts,
            width: 100,
            ..Default::default()
        };
        let view = query(&out, &f, &Cancel::default()).unwrap();
        assert_eq!((view.rx, view.tx, view.covered), (32, 53, 3));
        assert_eq!((view.rows[0].rx, view.rows[0].tx), (32, 53));
    }
}

#[test]
fn restores_icon_from_known_nested_bgra_field() {
    let (_tmp, src, out) = fixture();
    add(&src, 1, 0, &[(123, 1, 1)]);
    let db = Connection::open(src.join("glasswire.db")).unwrap();
    let mut data = vec![34, 1, b'A', 90, 135, 8, 8, 16, 16, 16, 26, 128, 8];
    for _ in 0..256 {
        data.extend([0, 120, 230, 255])
    }
    db.execute("INSERT INTO applications VALUES(-17,?)", [data])
        .unwrap();
    drop(db);
    import(&src, &out).unwrap();
    let view = query(&out, &Filter::default(), &Cancel::default()).unwrap();
    assert_eq!(view.icons.len(), 1);
    let (id, size, pixels) = &view.icons[0];
    assert_eq!((*id, *size, pixels.len()), (-17, 16, 1024));
    assert_eq!(&pixels[..4], &[0, 120, 230, 255]);
}

#[test]
fn abrupt_process_exit_leaves_a_resumable_job() {
    const CHILD: &str = "RUSTWIRE_INTERRUPTION_TEST_DIR";
    if let Some(dir) = std::env::var_os(CHILD) {
        let dir = PathBuf::from(dir);
        let src = dir.join("测试 #100%");
        let out = dir.join("test.sqlite");
        assert_eq!(fs::read(dir.join("fixture")).unwrap(), b"disposable-test");
        let stop = Cancel::default();
        let preview = prepare(&src, &stop, |_, _| {}).unwrap();
        let stage = out.with_extension(format!("{}.rwtmp", preview.fingerprint()));
        preview
            .publish(&out, &stop, |n, _| {
                if n == 1 {
                    // Crash in a second uncommitted transaction. No Rust destructors
                    // run; SQLite must undo this partial change on the next process.
                    let db = Connection::open(&stage).unwrap();
                    db.execute_batch(
                        "PRAGMA cache_size=1;BEGIN IMMEDIATE;UPDATE traffic SET inbound_bytes=900;
                CREATE TABLE interrupted AS SELECT zeroblob(100000);",
                    )
                    .unwrap();
                    std::process::exit(91)
                }
            })
            .unwrap();
        panic!("child did not reach the interruption");
    }
    let (tmp, src, out) = fixture();
    add(&src, 1, 0, &[(0, 5, 3)]);
    add(&src, 1, 2, &[(2, 10, 8)]);
    fs::write(tmp.path().join("fixture"), b"disposable-test").unwrap();
    let status = std::process::Command::new(std::env::current_exe().unwrap())
        .args(["--exact", "abrupt_process_exit_leaves_a_resumable_job"])
        .env(CHILD, tmp.path())
        .output()
        .unwrap();
    assert_eq!(
        status.status.code(),
        Some(91),
        "{}",
        String::from_utf8_lossy(&status.stdout)
    );
    assert!(!out.exists());
    let mut steps = Vec::new();
    let stop = Cancel::default();
    prepare(&src, &stop, |_, _| {})
        .unwrap()
        .publish(&out, &stop, |n, _| steps.push(n))
        .unwrap();
    assert_eq!(steps[0], 1);
    let v = query(&out, &Filter::default(), &stop).unwrap();
    assert_eq!((v.rx, v.tx), (15, 11));
    assert!(
        !Connection::open(out)
            .unwrap()
            .table_exists(None, "interrupted")
            .unwrap()
    );
}

#[test]
fn detects_damaged_rollups_and_protects_other_batches() {
    let (_tmp, src, out) = fixture();
    add(&src, 1, 0, &[(0, 20, 15)]);
    import(&src, &out).unwrap();
    let db = Connection::open(&out).unwrap();
    db.execute("UPDATE app_day SET rx=99", []).unwrap();
    drop(db);
    let original = fs::read(&out).unwrap();
    assert!(summary(&out).unwrap_err().to_string().contains("app_day"));
    assert!(import(&src, &out).is_err());
    assert_eq!(fs::read(out).unwrap(), original);
}

#[test]
fn peak_aggregation_does_not_count_an_unobserved_interval() {
    let (_tmp, src, out) = fixture();
    add(&src, 1, 0, &[(0, 100, 400), (2, 150, 10)]);
    import(&src, &out).unwrap();
    let v = query(
        &out,
        &Filter {
            width: 1,
            ..Default::default()
        },
        &Cancel::default(),
    )
    .unwrap();
    let point = v.points[0];
    assert_eq!((point.rx, point.tx), (150., 400.));
    assert_eq!(
        (
            point.bytes_in,
            point.bytes_out,
            point.observed,
            point.intervals
        ),
        (250, 410, 2, 2)
    );
    assert_eq!(
        rustwire_glasswire::query::coverage(&out, &Cancel::default()).unwrap(),
        vec![(0, 1), (2, 3)]
    );
}

#[test]
fn empty_checkpoint_is_handled_without_touching_original() {
    let (_tmp, src, out) = fixture();
    add(&src, 1, 0, &[(0, 20, 15)]);
    let wal = src.join("stats/glasswire_stats_1sec_0.db-wal");
    fs::write(&wal, []).unwrap();
    import(&src, &out).unwrap();
    assert_eq!(fs::metadata(&wal).unwrap().len(), 0);
    assert_eq!(
        query(&out, &Filter::default(), &Cancel::default())
            .unwrap()
            .tx,
        15
    );
}

#[test]
fn cancelled_navigator_does_not_open_an_obsolete_file() {
    use rustwire_glasswire::query::{coverage, overview_with_cancel};
    let canceled = rustwire_glasswire::Cancel::default();
    canceled.store(true, std::sync::atomic::Ordering::Release);
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("not-opened.sqlite");
    assert!(
        overview_with_cancel(&path, 128, &canceled)
            .unwrap_err()
            .to_string()
            .contains("取消")
    );
    assert!(
        coverage(&path, &canceled)
            .unwrap_err()
            .to_string()
            .contains("取消")
    );
    assert!(!path.exists());
}

#[cfg(unix)]
#[test]
fn concurrent_import_for_same_output_is_refused() {
    let (tmp, src, out) = fixture();
    add(&src, 1, 0, &[(1, 1, 1)]);
    // Simulate a concurrent import holding the same advisory lock on the lock file.
    let lock_path = {
        use sha2::{Digest, Sha256};
        let parent = fs::canonicalize(out.parent().unwrap()).unwrap();
        let digest = Sha256::digest(
            format!(
                "{}\0{}",
                parent.display(),
                out.file_name().unwrap().to_str().unwrap()
            )
            .as_bytes(),
        );
        std::env::temp_dir().join(format!("rustwire-import-{}.lock", hex::encode(digest)))
    };
    let held = fs::OpenOptions::new()
        .read(true)
        .write(true)
        .create(true)
        .truncate(false)
        .open(&lock_path)
        .unwrap();
    use std::os::fd::AsRawFd;
    assert_eq!(unsafe { libc::flock(held.as_raw_fd(), libc::LOCK_EX) }, 0);
    assert!(import(&src, &out).is_err());
    assert!(!out.exists());
    assert_eq!(fs::read_dir(tmp.path()).unwrap().count(), 1);
    drop(held);
}

#[cfg(target_os = "macos")]
#[test]
fn active_sqlite_writer_is_refused_before_reading_with_immutable() {
    let (_tmp, src, out) = fixture();
    let shard = add(&src, 1, 0, &[(1, 41, 5)]);
    let active = Connection::open(&shard).unwrap();
    active.execute_batch("BEGIN IMMEDIATE;").unwrap();
    assert!(inspect(&src).is_err());
    drop(active);
    import(&src, &out).unwrap();
    let writer = Connection::open(&out).unwrap();
    writer.execute_batch("BEGIN IMMEDIATE;").unwrap();
    assert!(summary(&out).is_err());
    drop(writer);
    summary(&out).unwrap();
}

#[cfg(target_os = "macos")]
#[test]
fn paths_keep_native_backslashes_and_dangling_sidecars_fail_closed() {
    use std::os::unix::fs::symlink;
    let (tmp, src, _) = fixture();
    let shard = add(&src, 1, 0, &[(1, 41, 5)]);
    let native = tmp.path().join(r"folder\name#测试?");
    fs::create_dir(&native).unwrap();
    let out = native.join("test.sqlite");
    import(&src, &out).unwrap();
    summary(&out).unwrap();
    let link = tmp.path().join("redirect");
    symlink(&src, &link).unwrap();
    assert!(inspect(&link).is_err());
    symlink("missing", native.join("test.sqlite-wal")).unwrap();
    assert!(summary(&out).is_err());
    symlink("missing", shard.with_extension("db-shm")).unwrap();
    assert!(inspect(&shard).is_err());
}

#[cfg(target_os = "macos")]
#[test]
fn symlink_and_hardlink_staging_files_cannot_modify_another_file() {
    let (tmp, src, out) = fixture();
    add(&src, 1, 0, &[(1, 41, 5)]);
    let stop = Cancel::default();
    let preview = prepare(&src, &stop, |_, _| {}).unwrap();
    let stage = out.with_extension(format!("{}.rwtmp", preview.fingerprint()));
    let other = tmp.path().join("keep");
    fs::write(&other, []).unwrap();
    fs::hard_link(&other, &stage).unwrap();
    assert!(preview.publish(&out, &stop, |_, _| {}).is_err());
    assert_eq!(fs::metadata(&other).unwrap().len(), 0);
    assert!(!out.exists());
    fs::remove_file(&stage).unwrap();
    std::os::unix::fs::symlink(&other, &stage).unwrap();
    assert!(import(&src, &out).is_err());
    assert_eq!(fs::metadata(&other).unwrap().len(), 0);
}
