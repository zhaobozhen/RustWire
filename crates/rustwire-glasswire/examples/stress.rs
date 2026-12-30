//! Destructive only inside the test's own TempDir. This is never run by cargo test.
//! Generates ten real SQLite files (~70 million synthetic rows).
use anyhow::{Result, ensure};
use rusqlite::{Connection, params};
use rustwire_glasswire::{
    Cancel, import,
    query::{Filter, query},
};
use std::{io::Write, time::Instant};

const START: i64 = 1_700_000_400;
const STEP: i64 = 600;
const SHARDS: i64 = 10;
const INTERVALS: i64 = 14_000;
const PROGRAMS: i64 = 500;

fn main() -> Result<()> {
    ensure!(
        std::env::args().nth(1).as_deref() == Some("--70m"),
        "Pass --70m explicitly. Requires at least 32 GB free space."
    );
    let tmp = tempfile::tempdir()?;
    let root = tmp.path().join("fixture");
    let out = tmp.path().join("history.sqlite");
    std::fs::create_dir_all(root.join("stats"))?;
    let main = Connection::open(root.join("glasswire.db"))?;
    main.execute_batch(
        "CREATE TABLE stats_databases(filename BLOB,timestamp,scale);
       CREATE TABLE applications(id INTEGER PRIMARY KEY,data BLOB);
       CREATE TABLE hostnames(address BLOB,hostname BLOB);",
    )?;
    let generate = Instant::now();
    let mut input_bytes = 0;
    for i in 0..SHARDS {
        let start = START + i * INTERVALS * STEP;
        let file = format!("glasswire_stats_600sec_{start}.db");
        main.execute(
            "INSERT INTO stats_databases VALUES(?1,?2,4)",
            params![file.as_bytes(), start],
        )?;
        let path = root.join("stats").join(file);
        let db = Connection::open(&path)?;
        db.execute_batch(
            "PRAGMA journal_mode=OFF;PRAGMA synchronous=OFF;
            CREATE TABLE traffic_stats(timestamp INTEGER,app_id INTEGER,remote_host BLOB,
              remote_port INTEGER,remote_host_region BLOB,protocol INTEGER,flags INTEGER,
              inbound_bytes INTEGER,outbound_bytes INTEGER,threat_level INTEGER);",
        )?;
        db.execute("WITH RECURSIVE t(n) AS (VALUES(0) UNION ALL SELECT n+1 FROM t WHERE n+1<?1),
            app(a) AS (VALUES(0) UNION ALL SELECT a+1 FROM app WHERE a+1<?2)
            INSERT INTO traffic_stats SELECT ?3+600*n,a-250,CAST(printf('host%04d',a) AS BLOB),443,NULL,6,0,1000+a,999-a,0
              FROM t CROSS JOIN app",params![INTERVALS,PROGRAMS,start])?;
        drop(db);
        input_bytes += path.metadata()?.len();
        println!("fixture shard {}/{} ready", i + 1, SHARDS);
        std::io::stdout().flush()?;
    }
    drop(main);
    println!(
        "generated {} rows, {} bytes in {:?}",
        SHARDS * INTERVALS * PROGRAMS,
        input_bytes,
        generate.elapsed()
    );
    let start = Instant::now();
    println!("{}", import(&root, &out)?);
    println!(
        "import={:?} output_bytes={}",
        start.elapsed(),
        out.metadata()?.len()
    );
    let stop = Cancel::default();
    for (span, hosts) in [
        (365 * 86400, false),
        (365 * 86400, true),
        (SHARDS * INTERVALS * STEP, false),
    ] {
        let end = START + SHARDS * INTERVALS * STEP;
        let filter = Filter {
            start: end - span,
            end,
            width: 1250,
            hosts,
            ..Default::default()
        };
        for run in 1..=2 {
            let now = Instant::now();
            let result = query(&out, &filter, &stop)?;
            println!(
                "hosts={hosts} days={} run={run} {:?} items={}",
                span / 86400,
                now.elapsed(),
                result.matches
            );
            ensure!(result.matches == PROGRAMS as usize, "incorrect dimensions");
            ensure!(
                result.covered == span && result.rx + result.tx == span / STEP * PROGRAMS * 1999,
                "incorrect byte or coverage totals"
            );
        }
    }
    tmp.close()?;
    Ok(())
}
