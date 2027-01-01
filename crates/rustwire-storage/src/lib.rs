//! Native history. The capture service is the sole writer; UI clients only
//! receive bounded typed query results. Imported files are never attached.
mod events;
#[cfg(target_os = "macos")]
pub mod observed;
mod read;
mod rollup;
mod vault;
mod writer;
use anyhow::{Context, Result, ensure};
use chrono::{DateTime, Datelike};
pub use read::Reader;
use rusqlite::{Connection, OptionalExtension, params};
use rustwire_core::{Bytes, CaptureState, Tick, ip_blob};
use std::{
    collections::{BTreeMap, BTreeSet, HashMap},
    fs,
    path::{Path, PathBuf},
};
pub use vault::{Activation, backups, checkpoint_upgrade};
pub use writer::BatchTiming;

const INDEX:&str="
CREATE TABLE IF NOT EXISTS apps(
  id INTEGER PRIMARY KEY, identity TEXT NOT NULL UNIQUE,name TEXT NOT NULL,path TEXT NOT NULL
) STRICT;
CREATE TABLE IF NOT EXISTS months(
  ym INTEGER PRIMARY KEY, start INTEGER NOT NULL,end INTEGER NOT NULL, rolled INTEGER NOT NULL DEFAULT 0
) STRICT;
CREATE TABLE IF NOT EXISTS capture_meta(
 id INTEGER PRIMARY KEY CHECK(id=1),legacy_before INTEGER NOT NULL
) STRICT;
INSERT OR IGNORE INTO capture_meta SELECT 1,COALESCE(MAX(end),0) FROM months;
CREATE TABLE IF NOT EXISTS gaps(
  id INTEGER PRIMARY KEY,start INTEGER NOT NULL,end INTEGER NOT NULL,reason TEXT NOT NULL
) STRICT;
CREATE INDEX IF NOT EXISTS gap_end ON gaps(end);
CREATE TABLE IF NOT EXISTS days(day INTEGER PRIMARY KEY,rx INTEGER NOT NULL,tx INTEGER NOT NULL) STRICT;
CREATE TABLE IF NOT EXISTS aliases(
 host BLOB NOT NULL,name TEXT NOT NULL,seen INTEGER NOT NULL,
 PRIMARY KEY(host,name,seen)
) STRICT, WITHOUT ROWID;
CREATE INDEX IF NOT EXISTS alias_time ON aliases(seen);
CREATE TABLE IF NOT EXISTS interfaces(luid TEXT PRIMARY KEY,name TEXT,physical INTEGER,last_seen INTEGER) STRICT;
CREATE TABLE IF NOT EXISTS service(id INTEGER PRIMARY KEY CHECK(id=1), last INTEGER NOT NULL,rows INTEGER NOT NULL) STRICT;
INSERT OR IGNORE INTO service VALUES(1,0,0);
PRAGMA user_version=1;
";
const PART:&str="
CREATE TABLE IF NOT EXISTS shard.flow(
 t INTEGER NOT NULL,step INTEGER NOT NULL,app INTEGER NOT NULL,host BLOB NOT NULL,
 port INTEGER NOT NULL,proto INTEGER NOT NULL,rx INTEGER NOT NULL CHECK(rx>=0),tx INTEGER NOT NULL CHECK(tx>=0),
 PRIMARY KEY(t,step,app,host,port,proto)
) STRICT, WITHOUT ROWID;
CREATE INDEX IF NOT EXISTS shard.ix_app ON flow(app,t);
CREATE INDEX IF NOT EXISTS shard.ix_host ON flow(host,t);
CREATE TABLE IF NOT EXISTS shard.coverage(
 t INTEGER PRIMARY KEY,step INTEGER NOT NULL,seconds INTEGER NOT NULL CHECK(seconds<=step)
) STRICT;
CREATE TABLE IF NOT EXISTS shard.adapters(
 t INTEGER NOT NULL,step INTEGER NOT NULL,luid TEXT NOT NULL,rx INTEGER NOT NULL,tx INTEGER NOT NULL,
 PRIMARY KEY(t,step,luid)
) STRICT, WITHOUT ROWID;
PRAGMA shard.user_version=1;
";

pub struct Store {
    timing: BatchTiming,
    base: PathBuf,
    root: PathBuf,
    index: Connection,
    attached: Vec<i32>,
    previous: i64,
    rows: u64,
    cache: HashMap<String, i64>,
    seen_hosts: events::SeenHosts,
}
fn month(t: i64) -> Result<i32> {
    let d = DateTime::from_timestamp(t, 0).context("时间超出支持范围")?;
    ensure!((1970..=9999).contains(&d.year()), "月份无效");
    Ok(d.year() * 100 + d.month() as i32)
}
fn regular(root: &Path, name: &str) -> Result<PathBuf> {
    let path = root.join(name);
    ensure!(
        !path.is_symlink() && (!path.try_exists()? || path.is_file()),
        "不支持的服务库路径"
    );
    Ok(path)
}
fn shard_path(root: &Path, ym: i32) -> Result<PathBuf> {
    ensure!(
        (197001..=999912).contains(&ym) && (1..=12).contains(&(ym % 100)),
        "无效的分片"
    );
    regular(root, &format!("traffic-{ym:06}.sqlite"))
}

fn gap(db: &Connection, a: i64, z: i64, reason: &str) -> Result<()> {
    if z <= a {
        return Ok(());
    }
    if db.execute(
        "UPDATE gaps SET end=?2 WHERE id=(SELECT MAX(id) FROM gaps) AND end=?1 AND reason=?3",
        params![a, z, reason],
    )? == 0
    {
        db.execute(
            "INSERT INTO gaps(start,end,reason) VALUES(?,?,?)",
            params![a, z, reason],
        )?;
    }
    Ok(())
}
impl Store {
    pub fn open(root: &Path) -> Result<Self> {
        let dir = vault::active(root)?;
        let mut store = Self::open_at(&dir)?;
        store.base = root.to_owned();
        Ok(store)
    }
    fn open_at(root: &Path) -> Result<Self> {
        ensure!(!root.is_symlink(), "历史目录不可重定向");
        fs::create_dir_all(root)?;
        let mut index = Connection::open(regular(root, "index.sqlite")?)?;
        index.busy_handler(Some(writer::wait_for_lock))?;
        index.execute_batch(
            "PRAGMA trusted_schema=OFF;PRAGMA journal_mode=DELETE;PRAGMA synchronous=FULL;",
        )?;
        let version: i64 = index.query_row("PRAGMA user_version", [], |r| r.get(0))?;
        ensure!(matches!(version, 0 | 1), "服务库版本不兼容");
        index.execute_batch(INDEX)?;
        let (previous, rows) =
            index.query_row("SELECT last,rows FROM service WHERE id=1", [], |r| {
                Ok((r.get(0)?, r.get(1)?))
            })?;
        let mut store = Self {
            timing: BatchTiming::default(),
            base: root.to_owned(),
            root: root.to_owned(),
            index,
            previous,
            rows,
            attached: Vec::new(),
            cache: Default::default(),
            seen_hosts: Default::default(),
        };
        store.setup_events()?;
        Ok(store)
    }
    pub fn batch_timing(&self) -> BatchTiming {
        self.timing
    }
    pub fn count(&self) -> u64 {
        self.rows
    }
    pub fn bounds(&self) -> Result<Option<(i64, i64)>> {
        range(&self.index)
    }
    fn detach(&mut self) -> Result<()> {
        while let Some(i) = self.attached.len().checked_sub(1) {
            let name = alias(i);
            self.index
                .execute_batch(&format!("DETACH DATABASE {name}"))?;
            self.attached.pop();
        }
        Ok(())
    }
    fn attach(&mut self, parts: &[i32]) -> Result<()> {
        if self.attached == parts {
            return Ok(());
        }
        ensure!(parts.len() <= 3, "不接受跨多个月份的同一批采样");
        self.detach()?;
        for (i, ym) in parts.iter().copied().enumerate() {
            let path = shard_path(&self.root, ym)?;
            let name = alias(i);
            let registered = self
                .index
                .query_row("SELECT 1 FROM months WHERE ym=?", [ym], |r| {
                    r.get::<_, u8>(0)
                })
                .optional()?
                .is_some();
            ensure!(!registered || path.is_file(), "已登记的月份文件丢失");
            self.index.execute(
                &format!("ATTACH DATABASE ? AS {name}"),
                [path.to_str().context("无效数据路径")?],
            )?;
            // Reserve the alias, not the month. Failed validation must force
            // a DETACH on retry, never a hit in the fast path above.
            self.attached.push(0);
            let version: i64 =
                self.index
                    .query_row(&format!("PRAGMA {name}.user_version"), [], |r| r.get(0))?;
            ensure!(
                version == 1 || (!registered && version == 0),
                "月份库模式不兼容"
            );
            self.index.execute_batch(&format!(
                "PRAGMA {name}.journal_mode=DELETE;PRAGMA {name}.synchronous=FULL;PRAGMA {name}.cache_size=-8192;"
            ))?;
            if version == 0 {
                self.index
                    .execute_batch(&PART.replace("shard.", &format!("{name}.")))?;
            }
            self.attached[i] = ym;
        }
        Ok(())
    }
    pub fn record(&mut self, tick: &Tick) -> Result<()> {
        self.batch(&[tick])
    }
    /// Plan every calendar shard before starting the transaction. SQLite's
    /// full-sync rollback journals keep the attached months and index atomic,
    /// including delayed ETW events and inactive seconds at midnight.
    pub fn batch(&mut self, ticks: &[&Tick]) -> Result<()> {
        let started = std::time::Instant::now();
        let initial_wait = writer::waited();
        self.timing = BatchTiming::default();
        let result = loop {
            let mut entered_commit = false;
            let result = self.batch_once(ticks, started, &mut entered_commit);
            let retryable = result
                .as_ref()
                .err()
                .and_then(|e| e.downcast_ref::<rusqlite::Error>())
                .and_then(|e| e.sqlite_error_code())
                .is_some_and(|code| {
                    matches!(
                        code,
                        rusqlite::ErrorCode::DatabaseBusy | rusqlite::ErrorCode::DatabaseLocked
                    )
                });
            if !entered_commit
                && retryable
                && self.index.is_autocommit()
                && self.timing.backoff(started)
            {
                continue;
            }
            break result;
        };
        self.timing.lock_wait = writer::waited().saturating_sub(initial_wait);
        result
    }
    fn batch_once(
        &mut self,
        ticks: &[&Tick],
        started: std::time::Instant,
        entered_commit: &mut bool,
    ) -> Result<()> {
        if ticks.is_empty() {
            return Ok(());
        }
        let mut months = BTreeSet::new();
        for tick in ticks {
            let ym = month(tick.at)?;
            if tick.state == CaptureState::Active {
                months.insert(ym);
            } else {
                ensure!(tick.flows.is_empty(), "未采集时不能提交应用流量");
            }
            for flow in &tick.flows {
                ensure!(
                    (tick.at - 60..=tick.at + 1).contains(&flow.at),
                    "拒绝超出回填窗口的事件"
                );
                months.insert(month(flow.at)?);
            }
        }
        self.attach(&months.into_iter().collect::<Vec<_>>())?;
        let before = (self.previous, self.rows);
        self.index.execute_batch("BEGIN IMMEDIATE")?;
        let result = (|| -> Result<()> {
            // Only durable at COMMIT: publish batch-level counters once,
            // while preserving chronological per-second coverage and alerts.
            let mut days = BTreeMap::new();
            for t in ticks {
                self.record_inner(t, &mut days)?;
            }
            if !days.is_empty() {
                let mut day = self.index.prepare_cached(
                    "INSERT INTO days VALUES(?,?,?) ON CONFLICT DO UPDATE SET
                     rx=rx+excluded.rx,tx=tx+excluded.tx",
                )?;
                for (at, b) in days {
                    day.execute(params![at, b.rx, b.tx])?;
                }
            }
            self.index
                .prepare_cached("UPDATE service SET last=?, rows=? WHERE id=1")?
                .execute(params![self.previous, self.rows])?;
            *entered_commit = true;
            self.timing.commit(&self.index, started)?;
            Ok(())
        })();
        if result.is_err() {
            let rolled_back =
                self.index.is_autocommit() || self.index.execute_batch("ROLLBACK").is_ok();
            (self.previous, self.rows) = before;
            self.cache.clear();
            self.seen_hosts.clear();
            ensure!(
                rolled_back && self.index.is_autocommit(),
                "事务回滚失败，拒绝重放"
            );
            let _ = self.detach();
        }
        result
    }
    fn record_inner(&mut self, tick: &Tick, days: &mut BTreeMap<i64, Bytes>) -> Result<()> {
        let now = tick.at;
        let current = month(now)?;
        let ok = tick.state == CaptureState::Active;
        debug_assert!(!self.index.is_autocommit());
        let mut parts = BTreeMap::<i32, Vec<_>>::new();
        if ok {
            parts.entry(current).or_default();
        }
        for flow in &tick.flows {
            ensure!(
                !flow.endpoints.loopback() && matches!(flow.endpoints.protocol, 6 | 17),
                "无效应用流量"
            );
            parts.entry(month(flow.at)?).or_default().push(flow);
        }
        let tx = &self.index;
        let missing = self.previous > 0 && self.previous + 1 < now;
        let lost_write = tick.unsaved_from.filter(|start| *start < now);
        if missing {
            gap(
                tx,
                self.previous + 1,
                lost_write.unwrap_or(now),
                if tick.dropped > 0 {
                    "队列溢出"
                } else {
                    "暂停或服务中断"
                },
            )?;
        }
        if let Some(start) = lost_write {
            gap(tx, start, now, "存储写入失败")?;
        }
        let issue = if !ok {
            Some(tick.state.description())
        } else if tick.lost > 0 {
            Some("ETW 丢事件".into())
        } else if tick.unsaved_from.is_some() && lost_write.is_none() {
            Some("存储写入失败".into())
        } else if tick.dropped > 0 && !missing {
            Some("队列溢出".into())
        } else if tick.partial_end {
            Some("暂停或服务中断".into())
        } else if tick.stalled || now < self.previous {
            Some("睡眠或时间变化".into())
        } else {
            None
        };
        if let Some(reason) = &issue {
            gap(tx, now, now + 1, reason)?;
        }
        if !tick.aliases.is_empty() {
            let mut insert = tx.prepare_cached("INSERT OR IGNORE INTO aliases VALUES(?,?,?)")?;
            for alias in &tick.aliases {
                insert.execute(params![ip_blob(alias.ip), alias.name, alias.seen])?;
            }
        }
        if self.cache.len() > 8192 {
            self.cache.clear()
        }
        let mut tracker = events::Tracker::new(tx, &mut self.seen_hosts)?;
        // A local port or a process instance distinguishes live sockets, not
        // historical rows. Fold only after resolving the persisted app id.
        let mut identities = HashMap::new();

        let mut added = 0u64;
        for (ym, flows) in parts {
            let i = self
                .attached
                .binary_search(&ym)
                .map_err(|_| anyhow::anyhow!("缺少已验证月份"))?;
            let name = alias(i);
            // A large backward clock jump must not create 1s data on top
            // of a closed bucket. The primary key makes this a nearest seek.
            let mut prior = tx.prepare_cached(&format!(
                "SELECT step>1 AND t+step>?1 FROM {name}.coverage WHERE t<=?1 ORDER BY t DESC LIMIT 1"
            ))?;
            let times: BTreeSet<_> = flows
                .iter()
                .map(|f| f.at)
                .chain((ym == current).then_some(now))
                .collect();
            for t in times {
                let overlaps: Option<bool> = prior.query_row([t], |r| r.get(0)).optional()?;
                ensure!(overlaps != Some(true), "时钟回退到已归档的时间桶");
            }
            let mut coverage = tx.prepare_cached(&format!(
                "INSERT OR IGNORE INTO {name}.coverage VALUES(?,1,1)"
            ))?;
            let mut append = tx
                .prepare_cached(&format!(
                "INSERT INTO {name}.flow(t,step,app,host,port,proto,rx,tx) VALUES(?,1,?,?,?,?,?,?)
                ON CONFLICT DO UPDATE SET rx=rx+excluded.rx,tx=tx+excluded.tx"))?;
            let mut lo = i64::MAX;
            let mut hi = 0;
            if ym == current {
                if issue.is_none() {
                    coverage.execute([now])?;
                }
                lo = now;
                hi = now + 1;
                let mut adapters = tx.prepare_cached(&format!(
                    "INSERT INTO {name}.adapters VALUES(?,1,?,?,?)
                    ON CONFLICT DO UPDATE SET rx=rx+excluded.rx,tx=tx+excluded.tx"
                ))?;
                let mut interface = tx.prepare_cached(
                    "INSERT INTO interfaces VALUES(?,?,?,?) ON CONFLICT DO UPDATE SET
                     name=excluded.name,physical=excluded.physical,last_seen=excluded.last_seen",
                )?;
                for a in tick
                    .interfaces
                    .iter()
                    .filter(|a| a.valid && a.bytes.total() > 0)
                {
                    let key = a.luid.to_string();
                    interface.execute(params![key, a.name, a.physical, now])?;
                    adapters.execute(params![now, key, a.bytes.rx, a.bytes.tx])?;
                }
            }
            let mut grouped = Vec::with_capacity(flows.len());
            for flow in flows {
                let proc = &flow.app;
                let system = proc.path.is_empty() && proc.pid == 4;
                let key = (proc.path.as_str(), system);
                let id = if let Some(id) = identities.get(&key) {
                    *id
                } else {
                    let identity = proc.identity();
                    let id = if let Some(id) = self.cache.get(&identity) {
                        *id
                    } else {
                        tx.prepare_cached(
                            "INSERT OR IGNORE INTO apps(identity,name,path) VALUES(?,?,?)",
                        )?
                        .execute(params![
                            identity,
                            proc.name(),
                            proc.path
                        ])?;
                        let id = tx
                            .prepare_cached("SELECT id FROM apps WHERE identity=?")?
                            .query_row([&identity], |r| r.get(0))?;
                        self.cache.insert(identity, id);
                        id
                    };
                    identities.insert(key, id);
                    id
                };
                let remote = flow.endpoints.remote;
                grouped.push((
                    (
                        flow.at,
                        id,
                        remote.ip().to_canonical(),
                        remote.port(),
                        flow.endpoints.protocol,
                    ),
                    flow.bytes,
                    !proc.path.is_empty() || system,
                ));
                added += 1;
            }
            // Match primary-key order and process first-use events chronologically.
            grouped.sort_unstable_by_key(|r| r.0);
            let mut covered_at = None;
            for group in grouped.chunk_by(|a, b| a.0 == b.0) {
                let ((at, id, ip, port, proto), _, known) = group[0];
                let mut bytes = Bytes::default();
                for (_, b, _) in group {
                    bytes.add(*b)?;
                }
                let address = ip_blob(ip);
                tracker.volume(at, bytes.total())?;
                tracker.observe(tx, at, id, ip, bytes.total(), known)?;
                if covered_at != Some(at) && (at != now || issue.is_some()) {
                    covered_at = Some(at);
                    coverage.execute([at])?;
                }
                append.execute(params![at, id, address, port, proto, bytes.rx, bytes.tx])?;
                days.entry(at / 86400 * 86400).or_default().add(bytes)?;
                lo = lo.min(at);
                hi = hi.max(at + 1);
            }
            tx.execute("INSERT OR IGNORE INTO migrated VALUES(?)", [ym])?;
            // A clock rollback into an empty old interval invalidates the
            // incremental compaction watermark for this month.
            tx.execute(
                "INSERT INTO months(ym,start,end) VALUES(?,?,?)
                 ON CONFLICT DO UPDATE SET start=MIN(start,excluded.start),end=MAX(end,excluded.end),
                    rolled=CASE WHEN excluded.start<rolled-86400 THEN 0 ELSE rolled END",
                params![ym,lo,hi],
            )?;
        }
        tracker.finish(tx, now)?;
        let count = self.rows.checked_add(added).context("采样数溢出")?;
        self.previous = now;
        self.rows = count;
        Ok(())
    }
}
fn alias(i: usize) -> String {
    if i == 0 {
        "shard".into()
    } else {
        format!("shard{i}")
    }
}
fn range(db: &Connection) -> Result<Option<(i64, i64)>> {
    let (a, b): (Option<i64>, Option<i64>) =
        db.query_row("SELECT min(start),max(end) FROM months", [], |r| {
            Ok((r.get(0)?, r.get(1)?))
        })?;
    Ok(a.zip(b))
}

#[cfg(test)]
mod writer_tests {
    use super::*;
    use std::time::Duration;

    #[test]
    fn sqlite_unsigned_counts_are_checked_at_the_signed_boundary() {
        let db = Connection::open_in_memory().unwrap();
        let max = i64::MAX as u64;
        assert_eq!(
            db.query_row("SELECT ?", [max], |r| r.get::<_, u64>(0))
                .unwrap(),
            max
        );
        assert!(
            db.query_row("SELECT ?", [max + 1], |r| r.get::<_, u64>(0))
                .is_err()
        );
        assert!(
            db.query_row("SELECT -1", [], |r| r.get::<_, usize>(0))
                .is_err()
        );
    }

    #[test]
    fn commit_busy_does_not_replay_a_batch_or_recreate_its_journals() {
        use std::sync::{
            Arc,
            atomic::{AtomicUsize, Ordering},
            mpsc,
        };
        let dir = tempfile::tempdir().unwrap();
        let mut store = Store::open(dir.path()).unwrap();
        let at = 1_704_067_200;
        let tick = |at| Tick {
            at,
            state: CaptureState::Active,
            ..Tick::default()
        };
        store.record(&tick(at)).unwrap();
        let reader = Connection::open(dir.path().join("index.sqlite")).unwrap();
        reader
            .execute_batch("BEGIN; SELECT * FROM service")
            .unwrap();
        let calls = Arc::new(AtomicUsize::new(0));
        let writes = calls.clone();
        let (tx, rx) = mpsc::channel();
        store
            .index
            .update_hook(Some(move |_, _: &str, table: &str, _| {
                if table == "service" {
                    writes.fetch_add(1, Ordering::Relaxed);
                    let _ = tx.send(());
                }
            }))
            .unwrap();
        // Force a real SQLITE_BUSY at COMMIT rather than spending 2 s in SQLite.
        store.index.busy_timeout(Duration::from_millis(5)).unwrap();
        let release = std::thread::spawn(move || {
            rx.recv_timeout(Duration::from_secs(5)).unwrap();
            std::thread::sleep(Duration::from_millis(110));
            reader.execute_batch("ROLLBACK").unwrap();
        });
        let result = store.batch(&[&tick(at + 1), &tick(at + 2)]);
        release.join().unwrap();
        result.unwrap();
        let timing = store.batch_timing();
        assert!(timing.commit_retries > 0);
        assert_eq!(timing.retries, timing.commit_retries);
        assert_eq!(calls.load(Ordering::Relaxed), 1);
        assert!(
            timing.commit_lock_wait > Duration::ZERO && timing.commit_lock_wait <= timing.commit
        );
        assert_eq!(
            Reader::open(dir.path()).unwrap().coverage().unwrap(),
            [(at, at + 3)]
        );
    }

    #[test]
    fn full_during_final_metadata_update_reverts_both_databases_without_retry() {
        let dir = tempfile::tempdir().unwrap();
        let mut store = Store::open(dir.path()).unwrap();
        let at = 1_704_067_200;
        let tick = |at| Tick {
            at,
            state: CaptureState::Active,
            ..Tick::default()
        };
        store.record(&tick(at)).unwrap();
        for name in ["main", "shard"] {
            let mode: String = store
                .index
                .query_row(&format!("PRAGMA {name}.journal_mode"), [], |r| r.get(0))
                .unwrap();
            let sync: i64 = store
                .index
                .query_row(&format!("PRAGMA {name}.synchronous"), [], |r| r.get(0))
                .unwrap();
            assert_eq!((mode.as_str(), sync), ("delete", 2));
        }
        // A private SQLite page ceiling, never exhaust the host disk.
        store
            .index
            .execute_batch(
                "CREATE TABLE ballast(payload BLOB);
          CREATE TEMP TRIGGER force_full AFTER UPDATE ON main.service BEGIN
            INSERT INTO ballast VALUES(zeroblob(1048576)); END;",
            )
            .unwrap();
        let pages: i64 = store
            .index
            .query_row("PRAGMA main.page_count", [], |r| r.get(0))
            .unwrap();
        store
            .index
            .execute_batch(&format!("PRAGMA main.max_page_count={pages}"))
            .unwrap();
        let err = store.batch(&[&tick(at + 1), &tick(at + 2)]).unwrap_err();
        assert_eq!(
            err.downcast_ref::<rusqlite::Error>()
                .unwrap()
                .sqlite_error_code(),
            Some(rusqlite::ErrorCode::DiskFull)
        );
        assert_eq!(store.batch_timing().retries, 0);
        assert!(store.index.is_autocommit());
        assert_eq!(store.previous, at);
        drop(store);
        let r = Reader::open(dir.path()).unwrap();
        assert_eq!(r.bounds().unwrap(), Some((at, at + 1)));
        assert_eq!(r.coverage().unwrap(), [(at, at + 1)]);
        let mut reopened = Store::open(dir.path()).unwrap();
        reopened.record(&tick(at + 1)).unwrap();
        assert_eq!(r.coverage().unwrap(), [(at, at + 2)]);
    }

    #[test]
    fn transient_writer_and_reader_locks_do_not_lose_or_duplicate_ticks() {
        let dir = tempfile::tempdir().unwrap();
        let mut store = Store::open(dir.path()).unwrap();
        store.index.busy_timeout(Duration::from_millis(15)).unwrap();
        let mut tick = Tick {
            at: 1_704_067_200,
            state: CaptureState::Active,
            flows: vec![rustwire_core::Flow {
                at: 1_704_067_200,
                endpoints: rustwire_core::Endpoints {
                    local: "192.0.2.1:49000".parse().unwrap(),
                    remote: "203.0.113.2:443".parse().unwrap(),
                    protocol: 6,
                },
                app: rustwire_core::Process::default(),
                bytes: rustwire_core::Bytes { rx: 21, tx: 9 },
            }],
            ..Default::default()
        };
        store.record(&tick).unwrap();
        for hold in ["BEGIN IMMEDIATE", "BEGIN;SELECT * FROM service"] {
            let lock = Connection::open(dir.path().join("index.sqlite")).unwrap();
            lock.execute_batch(hold).unwrap();
            tick.at += 1;
            tick.flows[0].at = tick.at;
            let block = std::thread::spawn(move || {
                std::thread::sleep(Duration::from_millis(110));
                lock.execute_batch("ROLLBACK").unwrap()
            });
            let result = store.record(&tick);
            block.join().unwrap();
            result.unwrap();
        }
        let view = Reader::open(dir.path())
            .unwrap()
            .query(&rustwire_core::Filter {
                width: 8,
                ..Default::default()
            })
            .unwrap();
        assert_eq!(view.covered, 3);
        assert_eq!((view.rx, view.tx, store.count()), (63, 27, 3));
        assert!(view.gaps.is_empty());
    }
}
