use crate::read::{add, conditions, extend_runs, paginate};
use anyhow::{Context, Result, ensure};
use rusqlite::{Connection, OpenFlags, OptionalExtension, params, params_from_iter};
use rustwire_core::{
    Bytes, Detail, Entry, Filter, Gap, OVERVIEW_WIDTH, Overview, Port, Sample, View, blob_ip,
    ip_blob,
    observation::{ObservationInterval, TrafficKind},
};
use std::{
    collections::BTreeMap,
    fs::{self, File},
    os::{
        fd::AsRawFd,
        unix::fs::{DirBuilderExt, MetadataExt, OpenOptionsExt},
    },
    path::{Path, PathBuf},
    sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
    },
    time::{Duration, Instant},
};

const VERSION: i64 = 1;
const APPLICATION: i64 = 0x52574f42;
const SCHEMA: &str = "
CREATE TABLE intervals(
    t INTEGER PRIMARY KEY, end INTEGER NOT NULL CHECK(end>t),
    start_us INTEGER NOT NULL, end_us INTEGER NOT NULL, elapsed_us INTEGER NOT NULL CHECK(elapsed_us>0),
    partial INTEGER NOT NULL CHECK(partial IN (0,1))
) STRICT;
CREATE TABLE coverage(
    kind INTEGER, t INTEGER REFERENCES intervals(t), rx INTEGER NOT NULL CHECK(rx>=0), tx INTEGER NOT NULL CHECK(tx>=0),
    PRIMARY KEY(kind,t)
) STRICT, WITHOUT ROWID;
CREATE TABLE images(id INTEGER PRIMARY KEY, path TEXT NOT NULL UNIQUE) STRICT;
CREATE TABLE activity(
    kind INTEGER, t INTEGER, app INTEGER REFERENCES images(id), host BLOB, port INTEGER, proto INTEGER,
    rx INTEGER NOT NULL CHECK(rx>=0), tx INTEGER NOT NULL CHECK(tx>=0),
    PRIMARY KEY(kind,t,app,host,port,proto), FOREIGN KEY(kind,t) REFERENCES coverage(kind,t)
) STRICT, WITHOUT ROWID;
";

#[derive(Debug, Clone)]
pub struct History {
    root: PathBuf,
}

pub struct Writer {
    db: Connection,
    _exclusive: File,
    bounds: Option<(i64, i64)>,
}

#[derive(Clone, Debug)]
pub struct Progress {
    pub bounds: (i64, i64),
    pub totals: [Option<Bytes>; 3],
    pub elapsed_us: i64,
}

/// A reader never takes ownership of recording. Even the last frame after a
/// writer exits must be read from one committed database transaction.
#[derive(Debug, Default)]
pub struct Peer {
    pub occupied: bool,
    pub latest: Option<Progress>,
}

impl Progress {
    pub fn rates(&self, kind: TrafficKind) -> Option<[f64; 2]> {
        let bytes = self.totals[kind as usize - 1]?;
        let seconds = self.elapsed_us as f64 / 1_000_000.;
        if seconds <= 0. {
            return None;
        }
        Some([bytes.rx as f64 / seconds, bytes.tx as f64 / seconds])
    }
}

fn range(db: &Connection) -> Result<Option<(i64, i64)>> {
    let first: Option<i64> = db.query_row("SELECT min(t) FROM intervals", [], |row| row.get(0))?;
    let Some(start) = first else { return Ok(None) };
    let last: i64 = db.query_row(
        "SELECT end FROM intervals ORDER BY t DESC LIMIT 1",
        [],
        |row| row.get(0),
    )?;
    ensure!(
        start >= 0 && start < last && last <= 253402300800,
        "观测范围无效"
    );
    Ok(Some((start, last)))
}

fn verify_schema(db: &Connection) -> Result<()> {
    let id: i64 = db.pragma_query_value(None, "application_id", |row| row.get(0))?;
    let version: i64 = db.pragma_query_value(None, "user_version", |row| row.get(0))?;
    ensure!(
        (id, version) == (APPLICATION, VERSION),
        "本机观测库格式不兼容"
    );
    Ok(())
}

fn validate_path(path: &Path) -> Result<()> {
    let meta = fs::symlink_metadata(path)?;
    ensure!(
        meta.uid() == unsafe { libc::geteuid() } && meta.mode() & 0o077 == 0,
        "请使用仅当前账户可访问的观测库"
    );
    ensure!(
        meta.is_dir() || (meta.is_file() && meta.nlink() == 1),
        "不支持链接或特殊文件"
    );
    Ok(())
}

impl History {
    pub fn in_library(library: &Path) -> Self {
        Self {
            root: library.join("Observations"),
        }
    }

    fn path(&self) -> Result<PathBuf> {
        validate_path(&self.root)?;
        let folder = fs::canonicalize(&self.root)?;
        let file = folder.join("intervals.sqlite");
        for suffix in ["", "-journal", "-wal", "-shm"] {
            let path = folder.join(format!("intervals.sqlite{suffix}"));
            if path.is_symlink() || path.try_exists()? {
                validate_path(&path)?;
                ensure!(path.is_file(), "观测库路径无效");
            }
        }
        Ok(file)
    }

    fn local_dir(&self) -> Result<File> {
        validate_path(&self.root)?;
        let guard = File::options()
            .read(true)
            .custom_flags(libc::O_DIRECTORY | libc::O_NOFOLLOW)
            .open(&self.root)?;
        let mut stats = std::mem::MaybeUninit::<libc::statfs>::zeroed();
        ensure!(
            unsafe { libc::fstatfs(guard.as_raw_fd(), stats.as_mut_ptr()) } == 0
                && unsafe { stats.assume_init() }.f_flags & libc::MNT_LOCAL as u32 != 0,
            "观测库必须位于本机"
        );
        Ok(guard)
    }

    pub fn writer(&self) -> Result<Writer> {
        fs::DirBuilder::new()
            .recursive(true)
            .mode(0o700)
            .create(&self.root)?;
        let path = self.path()?;
        let exclusive = self.local_dir()?;
        // Give short-lived shared lock probes a chance to leave. This runs
        // on the writer thread, never on a view or query worker.
        if let Err(error) = exclusive.try_lock() {
            if !matches!(error, std::fs::TryLockError::WouldBlock) {
                return Err(error.into());
            }
            std::thread::sleep(Duration::from_millis(25));
            exclusive.try_lock().context("已有窗口正在写入本机观测库")?;
        }
        let created = File::options()
            .create_new(true)
            .read(true)
            .write(true)
            .custom_flags(libc::O_NOFOLLOW)
            .mode(0o600)
            .open(&path);
        // Closing a second descriptor on an existing SQLite file can release
        // this process's POSIX byte locks. Only create a descriptor for a new DB.
        let fresh = match created {
            Ok(file) => {
                drop(file);
                true
            }
            Err(error) if error.kind() == std::io::ErrorKind::AlreadyExists => {
                fs::metadata(&path)?.len() == 0
            }
            Err(error) => return Err(error.into()),
        };
        let mut db = Connection::open_with_flags(
            &path,
            OpenFlags::SQLITE_OPEN_READ_WRITE | OpenFlags::SQLITE_OPEN_NOFOLLOW,
        )?;
        db.busy_timeout(Duration::from_millis(500))?;
        db.execute_batch(
            "PRAGMA trusted_schema=OFF; PRAGMA foreign_keys=ON; PRAGMA synchronous=FULL;",
        )?;
        if fresh {
            let tx = db.transaction()?;
            tx.execute_batch(SCHEMA)?;
            tx.pragma_update(None, "application_id", APPLICATION)?;
            tx.pragma_update(None, "user_version", VERSION)?;
            tx.commit()?;
        }
        verify_schema(&db)?;
        db.execute_batch("PRAGMA journal_mode=DELETE; PRAGMA max_page_count=131072;")?;
        let bounds = range(&db)?;
        Ok(Writer {
            db,
            _exclusive: exclusive,
            bounds,
        })
    }

    pub fn bounds(&self) -> Result<Option<(i64, i64)>> {
        if !self.root.try_exists()? || !self.path()?.try_exists()? {
            return Ok(None);
        }
        range(&self.reader(&Arc::default())?)
    }

    pub fn peer(&self, was_occupied: bool) -> Result<Peer> {
        if !self.root.try_exists()? {
            return Ok(Peer::default());
        }
        let guard = self.local_dir()?;
        let occupied = match guard.try_lock_shared() {
            Ok(()) => false,
            Err(std::fs::TryLockError::WouldBlock) => true,
            Err(std::fs::TryLockError::Error(e)) => return Err(e.into()),
        };
        drop(guard);
        let mut peer = Peer {
            occupied,
            ..Default::default()
        };
        if (!occupied && !was_occupied) || !self.path()?.try_exists()? {
            return Ok(peer);
        }
        let db = self.reader(&Arc::default())?;
        let Some(bounds) = range(&db)? else {
            return Ok(peer);
        };
        let (start, elapsed_us): (i64, i64) = db.query_row(
            "SELECT t,elapsed_us FROM intervals ORDER BY t DESC LIMIT 1",
            [],
            |row| Ok((row.get(0)?, row.get(1)?)),
        )?;
        ensure!(
            (1..=2).contains(&(bounds.1 - start)) && (300_000..=1_750_000).contains(&elapsed_us),
            "观测区间损坏"
        );
        // coverage is indexed by (kind,t). Point lookups avoid a full scan on
        // every refresh and preserve the difference between absent and zero.
        let mut query = db.prepare("SELECT rx,tx FROM coverage WHERE kind=? AND t=?")?;
        let mut totals = [None; 3];
        for kind in TrafficKind::ALL {
            totals[kind as usize - 1] = query
                .query_row(params![kind as i64, start], |row| {
                    Ok(Bytes {
                        rx: row.get(0)?,
                        tx: row.get(1)?,
                    })
                })
                .optional()?;
        }
        peer.latest = Some(Progress {
            bounds,
            elapsed_us,
            totals,
        });
        Ok(peer)
    }

    fn reader(&self, cancel: &Arc<AtomicBool>) -> Result<Connection> {
        ensure!(!cancel.load(Ordering::Acquire), "已取消");
        let mut db = Connection::open_with_flags(
            self.path()?,
            OpenFlags::SQLITE_OPEN_READ_ONLY | OpenFlags::SQLITE_OPEN_NOFOLLOW,
        )?;
        db.busy_timeout(Duration::from_secs(1))?;
        let cancel = cancel.clone();
        let start = Instant::now();
        db.progress_handler(
            4096,
            Some(move || {
                cancel.load(Ordering::Acquire) || start.elapsed() > Duration::from_secs(10)
            }),
        )?;
        db.execute_batch("PRAGMA trusted_schema=OFF; PRAGMA query_only=ON; BEGIN;")?;
        verify_schema(&db)?;
        Ok(db)
    }
}

fn span(db: &Connection, filter: &Filter) -> Result<((i64, i64), (i64, i64))> {
    filter.validate()?;
    let bounds = range(db)?.context("正在等待首个观测区间")?;
    let mut start = filter.start.max(bounds.0);
    let mut end = if filter.end == 0 {
        bounds.1
    } else {
        filter.end.min(bounds.1)
    };
    ensure!(start < end, "当前范围没有本机记录");
    let overlap = |time: i64| {
        db.query_row(
            "SELECT t,end FROM intervals WHERE t=?-1 AND end>?",
            [time, time],
            |row| Ok((row.get(0)?, row.get(1)?)),
        )
        .optional()
    };
    if let Some((left, _)) = overlap(start)? {
        start = left;
    }
    if let Some((_, right)) = overlap(end)? {
        end = right;
    }
    Ok((bounds, (start, end)))
}

fn gap(view: &mut View, start: i64, end: i64) {
    if end > start && view.gaps.len() < 1000 {
        view.gaps.push(Gap {
            start,
            end,
            reason: "无可比快照".into(),
        });
    }
}

impl History {
    pub fn export_interval(
        &self,
        kind: TrafficKind,
        a: i64,
        z: i64,
        cancel: &Arc<AtomicBool>,
        mut emit: impl FnMut(rustwire_core::replication::Record) -> Result<()>,
    ) -> Result<()> {
        let db = self.reader(cancel)?;
        let mut stmt=db.prepare("SELECT i.t,i.end-i.t,i.elapsed_us,i.partial,a.app,m.path,a.host,a.port,a.proto,a.rx,a.tx
            FROM coverage c JOIN intervals i ON i.t=c.t LEFT JOIN activity a ON a.t=c.t AND a.kind=c.kind
            LEFT JOIN images m ON a.app=m.id WHERE c.kind=? AND c.t>=? AND c.t<? ORDER BY i.t,a.app,a.host,a.port,a.proto")?;
        let mut rows = stmt.query(params![kind as i64, a, z])?;
        while let Some(r) = rows.next()? {
            let step = r.get(1)?;
            let port: Option<i64> = r.get(7)?;
            emit(rustwire_core::replication::Record {
                t: r.get(0)?,
                step,
                observed: step,
                elapsed_us: r.get(2)?,
                partial: r.get(3)?,
                app: r.get(4)?,
                path: r.get::<_, Option<String>>(5)?.unwrap_or_default(),
                host: r
                    .get::<_, Option<Vec<u8>>>(6)?
                    .as_deref()
                    .and_then(rustwire_core::blob_ip),
                port: port.filter(|p| *p >= 0),
                protocol: r.get(8)?,
                rx: r.get::<_, Option<i64>>(9)?.unwrap_or_default(),
                tx: r.get::<_, Option<i64>>(10)?.unwrap_or_default(),
                ..Default::default()
            })?;
        }
        Ok(())
    }
    pub fn overview(&self, kind: TrafficKind, cancel: &Arc<AtomicBool>) -> Result<Overview> {
        let filter = Filter {
            width: OVERVIEW_WIDTH,
            ..Default::default()
        };
        let (view, runs) = self.load(kind, &filter, cancel, true)?;
        Ok(Overview {
            points: view.points,
            runs,
        })
    }

    pub fn query(
        &self,
        kind: TrafficKind,
        filter: &Filter,
        cancel: &Arc<AtomicBool>,
    ) -> Result<View> {
        Ok(self.load(kind, filter, cancel, false)?.0)
    }

    fn load(
        &self,
        kind: TrafficKind,
        filter: &Filter,
        cancel: &Arc<AtomicBool>,
        overview: bool,
    ) -> Result<(View, Vec<rustwire_core::CoverageRun>)> {
        let db = self.reader(cancel)?;
        let (bounds, (start, end)) = span(&db, filter)?;
        let mut view = View {
            bounds,
            range: (start, end),
            ..Default::default()
        };
        let mut runs = Vec::new();
        let (condition, args) = conditions(filter, (start, end));
        let condition = format!("kind={} AND {condition}", kind as i64);
        let filtered = filter.app.is_some()
            || filter.host.is_some()
            || filter.port.is_some()
            || filter.protocol.is_some();
        let mut buckets = BTreeMap::new();
        if filtered {
            let mut query = db.prepare(&format!(
                "SELECT t, sum(rx), sum(tx) FROM activity WHERE {condition} GROUP BY t"
            ))?;
            let mut result = query.query(params_from_iter(&args))?;
            while let Some(row) = result.next()? {
                buckets.insert(
                    row.get::<_, i64>(0)?,
                    (row.get::<_, i64>(1)?, row.get::<_, i64>(2)?),
                );
            }
        }
        let mut timeline = db.prepare(
            "SELECT c.t,i.end,i.elapsed_us,c.rx,c.tx FROM coverage c JOIN intervals i ON i.t=c.t
             WHERE c.kind=?1 AND c.t>=?2 AND c.t<?3 ORDER BY c.t",
        )?;
        let mut rows = timeline.query(params![kind as i64, start, end])?;
        let mut last_end = start;
        let mut last_column = None;
        while let Some(row) = rows.next()? {
            let time: i64 = row.get(0)?;
            let until: i64 = row.get(1)?;
            let elapsed_us: i64 = row.get(2)?;
            ensure!(
                time >= last_end
                    && until <= end
                    && (1..=2).contains(&(until - time))
                    && (300_000..=1_750_000).contains(&elapsed_us),
                "观测区间损坏"
            );
            let (rx, tx) = if filtered {
                buckets.remove(&time).unwrap_or_default()
            } else {
                (row.get(3)?, row.get(4)?)
            };
            let step = until - time;
            if overview {
                extend_runs(&mut runs, time, step, step)?;
            } else {
                gap(&mut view, last_end, time);
            }
            let column = (time - start) * filter.width as i64 / (end - start);
            if last_column != Some(column) || time != last_end {
                view.points.push(Sample {
                    time,
                    ..Default::default()
                });
                last_column = Some(column);
            }
            let point = view.points.last_mut().context("缺少观测点")?;
            point.end = until;
            point.intervals += 1;
            point.observed += step;
            point.rx = point.rx.max(rx as f64 * 1e6 / elapsed_us as f64);
            point.tx = point.tx.max(tx as f64 * 1e6 / elapsed_us as f64);
            add(&mut point.bytes_in, rx)?;
            add(&mut point.bytes_out, tx)?;
            add(&mut view.rx, rx)?;
            add(&mut view.tx, tx)?;
            view.covered += step;
            view.max_step = view.max_step.max(step);
            last_end = until;
        }
        ensure!(buckets.is_empty(), "记录缺少观测区间");
        if overview {
            return Ok((view, runs));
        }
        gap(&mut view, last_end, end);
        let project = if filter.hosts {
            "SELECT host,NULL,sum(rx),sum(tx) FROM activity"
        } else {
            "SELECT app,path,sum(rx),sum(tx) FROM activity JOIN images ON images.id=app"
        };
        let group = if filter.hosts { "host" } else { "app" };
        let mut sql = db.prepare(&format!("{project} WHERE {condition} GROUP BY {group}"))?;
        let mut data = sql.query(params_from_iter(&args))?;
        let mut entries = Vec::new();
        let needle = filter.search.trim().to_lowercase();
        let (mut rx, mut tx) = (0, 0);
        while let Some(row) = data.next()? {
            let mut entry = Entry {
                rx: row.get(2)?,
                tx: row.get(3)?,
                ..Default::default()
            };
            if filter.hosts {
                let host: Vec<u8> = row.get(0)?;
                if host.is_empty() {
                    entry.name = "远端未知".into();
                } else {
                    entry.name = blob_ip(&host).context("无效的远端地址")?.to_string();
                    entry.host = Some(host);
                }
            } else {
                entry.detail = row.get(1)?;
                if entry.detail.is_empty() {
                    entry.name = "应用未知".into();
                } else {
                    entry.app = Some(row.get(0)?);
                    entry.name = entry
                        .detail
                        .rsplit('/')
                        .next()
                        .unwrap_or_default()
                        .to_owned();
                }
            }
            add(&mut rx, entry.rx)?;
            add(&mut tx, entry.tx)?;
            if needle.is_empty()
                || entry.name.to_lowercase().contains(&needle)
                || entry.detail.to_lowercase().contains(&needle)
            {
                ensure!(entries.len() < 500_000, "请缩小查询范围");
                entries.push(entry);
            }
        }
        ensure!((view.rx, view.tx) == (rx, tx), "观测曲线和明细未能对账");
        paginate(&mut view, filter, entries);
        Ok((view, runs))
    }

    pub fn detail(
        &self,
        kind: TrafficKind,
        filter: &Filter,
        entry: &Entry,
        cancel: &Arc<AtomicBool>,
    ) -> Result<Detail> {
        ensure!(
            entry.app.is_some() != entry.host.is_some(),
            "缺少应用或主机身份"
        );
        let db = self.reader(cancel)?;
        let mut selected = filter.clone();
        selected.app = entry.app.or(selected.app);
        selected.host = entry.host.clone().or(selected.host);
        let (_, span) = span(&db, &selected)?;
        let (condition, args) = conditions(&selected, span);
        let condition = format!("kind={} AND {condition}", kind as i64);
        let peer = if entry.app.is_some() {
            "NULLIF(host,X'')"
        } else {
            "app"
        };
        let mut detail = db.query_row(
            &format!("SELECT min(t),max((SELECT end FROM intervals WHERE intervals.t=activity.t)),count(DISTINCT {peer}) FROM activity WHERE {condition}"),
            params_from_iter(&args),
            |row| Ok(Detail { first: row.get(0)?, end: row.get(1)?, peers: row.get(2)?, endpoints: Vec::new() })
        )?;
        let mut sql = db.prepare(&format!(
            "SELECT NULLIF(port,-1),proto,sum(rx),sum(tx) FROM activity WHERE {condition}
            GROUP BY port,proto ORDER BY sum(rx)*1.0+sum(tx) DESC,port,proto LIMIT 8"
        ))?;
        detail.endpoints = sql
            .query_map(params_from_iter(&args), |row| {
                Ok(Port {
                    number: row.get(0)?,
                    protocol: row.get(1)?,
                    rx: row.get(2)?,
                    tx: row.get(3)?,
                })
            })?
            .collect::<rusqlite::Result<_>>()?;
        Ok(detail)
    }
}

impl Writer {
    pub fn bounds(&self) -> Option<(i64, i64)> {
        self.bounds
    }

    pub fn append(
        &mut self,
        sample: &ObservationInterval,
        partial: bool,
        stop: &AtomicBool,
    ) -> Result<Progress> {
        let start = sample.start_us / 1_000_000;
        let end = sample.end_us / 1_000_000;
        ensure!(
            sample.start_us >= 0
                && end > start
                && end <= 253402300800
                && (300_000..=1_750_000).contains(&sample.elapsed_us)
                && (sample.end_us - sample.start_us).abs_diff(sample.elapsed_us) <= 100_000,
            "观测间隔无效"
        );
        ensure!(
            self.bounds.is_none_or(|(_, last)| last <= start),
            "观测区间重复或时钟回拨"
        );
        ensure!(!stop.load(Ordering::Acquire), "已停止记录");
        let mut totals = [None::<Bytes>; 3];
        let mut rows = BTreeMap::new();
        for delta in &sample.deltas {
            ensure!(matches!(delta.protocol, 6 | 17), "未知协议");
            let kind = delta.kind as i64;
            let (host, port) = if let Some(peer) = delta.peer {
                let ip = peer.ip().to_canonical();
                ensure!(
                    delta.kind != TrafficKind::Unknown
                        && !ip.is_unspecified()
                        && peer.port() != 0
                        && (delta.kind != TrafficKind::External || !ip.is_loopback()),
                    "端点类型不匹配"
                );
                (ip_blob(ip), i64::from(peer.port()))
            } else {
                ensure!(delta.kind != TrafficKind::External, "缺少远端地址");
                (Vec::new(), -1)
            };
            totals[kind as usize - 1]
                .get_or_insert_default()
                .add(delta.bytes)?;
            if delta.bytes.total() > 0 {
                rows.entry((kind, &delta.path, host, port, delta.protocol))
                    .or_insert_with(Bytes::default)
                    .add(delta.bytes)?;
            }
        }
        let tx = self.db.transaction()?;
        tx.execute(
            "INSERT INTO intervals VALUES(?,?,?,?,?,?)",
            params![
                start,
                end,
                sample.start_us,
                sample.end_us,
                sample.elapsed_us,
                partial
            ],
        )?;
        for (index, total) in totals.iter().enumerate() {
            if let Some(bytes) = total {
                tx.execute(
                    "INSERT INTO coverage VALUES(?,?,?,?)",
                    params![index + 1, start, bytes.rx, bytes.tx],
                )?;
            }
        }
        {
            let mut register = tx.prepare_cached("INSERT OR IGNORE INTO images(path) VALUES(?)")?;
            let mut insert = tx.prepare_cached(
                "INSERT INTO activity VALUES(?,?,(SELECT id FROM images WHERE path=?),?,?,?,?,?)",
            )?;
            let mut last_path = None;
            for ((kind, path, host, port, protocol), bytes) in rows {
                if last_path != Some(path) {
                    register.execute([path])?;
                    last_path = Some(path);
                }
                insert.execute(params![
                    kind, start, path, host, port, protocol, bytes.rx, bytes.tx
                ])?;
            }
        }
        ensure!(!stop.load(Ordering::Acquire), "已停止记录");
        tx.commit()?;
        let bounds = (self.bounds.map_or(start, |prior| prior.0), end);
        self.bounds = Some(bounds);
        Ok(Progress {
            bounds,
            totals,
            elapsed_us: sample.elapsed_us,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use rustwire_core::observation::Delta;

    fn frame(start: i64) -> ObservationInterval {
        let mut sample = ObservationInterval {
            start_us: start * 1_000_000 + 100_000,
            end_us: (start + 1) * 1_000_000 + 100_000,
            elapsed_us: 1_000_000,
            deltas: Vec::new(),
        };
        for (path, address, rx, tx, kind) in [
            ("/Apps/One", "192.0.2.1:443", 100, 2, TrafficKind::External),
            ("/Apps/One", "192.0.2.1:443", 1, 1, TrafficKind::External),
            (
                "/apps/One",
                "[2001:db8::1]:80",
                20,
                5,
                TrafficKind::External,
            ),
            ("/Apps/One", "127.0.0.1:443", 50, 50, TrafficKind::Loopback),
            ("/Apps/One", "", 10, 2, TrafficKind::Unknown),
        ] {
            sample.deltas.push(Delta {
                path: path.into(),
                peer: address.parse().ok(),
                protocol: 6,
                kind,
                bytes: Bytes { rx, tx },
            });
        }
        sample
    }

    #[test]
    fn live_rates_use_elapsed_time_and_keep_missing_and_zero_separate() {
        let progress = Progress {
            bounds: (100, 101),
            totals: [
                Some(Bytes { rx: 1_000, tx: 50 }),
                Some(Bytes::default()),
                None,
            ],
            elapsed_us: 1_250_000,
        };
        assert_eq!(progress.rates(TrafficKind::External), Some([800., 40.]));
        assert_eq!(progress.rates(TrafficKind::Loopback), Some([0., 0.]));
        assert_eq!(progress.rates(TrafficKind::Unknown), None);
    }

    #[test]
    fn a_second_reader_follows_only_commits_and_does_not_take_the_writer_lock() {
        let temp = tempfile::tempdir().unwrap();
        let history = History::in_library(temp.path());
        let stop = AtomicBool::new(false);
        assert!(!history.peer(false).unwrap().occupied);
        assert!(!history.root.exists());
        let mut writer = history.writer().unwrap();
        let initial = history.peer(false).unwrap();
        assert!(initial.occupied && initial.latest.is_none());
        let written = writer.append(&frame(100), false, &stop).unwrap();
        let peer = history.peer(true).unwrap();
        assert!(peer.occupied);
        let first = peer.latest.unwrap();
        assert_eq!(first.bounds, written.bounds);
        assert_eq!(first.totals, written.totals);
        assert!(history.writer().is_err());
        let tx = writer.db.transaction().unwrap();
        tx.execute(
            "INSERT INTO intervals VALUES(101,102,101000000,102000000,1000000,0)",
            [],
        )
        .unwrap();
        assert_eq!(
            history.peer(true).unwrap().latest.unwrap().bounds,
            written.bounds
        );
        tx.rollback().unwrap();
        let mut last = frame(102);
        last.deltas.retain(|d| d.kind == TrafficKind::Loopback);
        for item in &mut last.deltas {
            item.bytes = Bytes::default();
        }
        writer.append(&last, false, &stop).unwrap();
        drop(writer);
        let peer = history.peer(true).unwrap();
        assert!(!peer.occupied);
        let final_commit = peer.latest.unwrap();
        assert_eq!(final_commit.bounds, (100, 103));
        assert_eq!(final_commit.rates(TrafficKind::External), None);
        assert_eq!(final_commit.rates(TrafficKind::Loopback), Some([0., 0.]));
        assert!(history.peer(false).unwrap().latest.is_none());
        assert!(history.writer().is_ok());
    }

    #[test]
    fn persisted_intervals_reconcile_visible_apps_hosts_details_and_gaps() {
        let temp = tempfile::tempdir().unwrap();
        let history = History::in_library(temp.path());
        let stop: Arc<AtomicBool> = Arc::default();
        let mut writer = history.writer().unwrap();
        assert!(history.writer().is_err());
        assert!(writer.bounds().is_none());
        for start in [100, 101, 110] {
            writer.append(&frame(start), false, &stop).unwrap();
        }
        assert!(writer.append(&frame(110), false, &stop).is_err());
        let mut filter = Filter {
            width: 100,
            ..Default::default()
        };
        let kind = TrafficKind::External;
        let all = history.query(kind, &filter, &stop).unwrap();
        assert_eq!((all.rx, all.tx, all.covered, all.matches), (363, 24, 3, 2));
        assert_eq!((all.gaps[0].start, all.gaps[0].end), (102, 110));
        assert_eq!(
            history.overview(kind, &stop).unwrap().runs,
            [(100, 102, 2), (110, 111, 1)]
        );
        let app = &all.rows[0];
        let details = history.detail(kind, &filter, app, &stop).unwrap();
        assert_eq!(
            (
                details.first,
                details.end,
                details.peers,
                details.endpoints[0].number
            ),
            (100, 111, 1, Some(443))
        );
        filter.hosts = true;
        filter.app = app.app;
        filter.end = 102;
        let by_host = history.query(kind, &filter, &stop).unwrap();
        assert_eq!(
            (by_host.rx, by_host.tx, by_host.rows[0].name.as_str()),
            (202, 6, "192.0.2.1")
        );
        filter.hosts = false;
        filter.app = None;
        filter.host = by_host.rows[0].host.clone();
        let by_image = history.query(kind, &filter, &stop).unwrap();
        assert_eq!(by_image.rows[0].app, app.app);
        filter.port = Some(80);
        assert_eq!(history.query(kind, &filter, &stop).unwrap().rx, 0);
        drop(writer);
        let filter = Filter {
            width: 1,
            hosts: true,
            ..Default::default()
        };
        assert_eq!(
            history
                .query(TrafficKind::Loopback, &filter, &stop)
                .unwrap()
                .rx,
            150
        );
        let unknown = history.query(TrafficKind::Unknown, &filter, &stop).unwrap();
        assert_eq!(unknown.rx, 30);
        assert!(unknown.rows[0].host.is_none());
        assert_eq!(history.writer().unwrap().bounds(), Some((100, 111)));
    }

    #[test]
    fn cancelled_failed_or_invalid_samples_never_commit() {
        let temp = tempfile::tempdir().unwrap();
        let history = History::in_library(temp.path());
        let stop: Arc<AtomicBool> = Arc::default();
        let mut writer = history.writer().unwrap();
        let mut bad = frame(100);
        bad.deltas[0].bytes.rx = i64::MAX as u64;
        assert!(writer.append(&bad, false, &stop).is_err());
        writer.db.execute_batch("CREATE TEMP TRIGGER fail BEFORE INSERT ON activity BEGIN SELECT RAISE(ABORT,'failure'); END;").unwrap();
        assert!(writer.append(&frame(100), false, &stop).is_err());
        writer.db.execute_batch("DROP TRIGGER fail").unwrap();
        assert_eq!(history.bounds().unwrap(), None);
        stop.store(true, Ordering::Release);
        assert!(writer.append(&frame(100), false, &stop).is_err());
        stop.store(false, Ordering::Release);
        let mut idle = frame(101);
        for delta in &mut idle.deltas {
            delta.bytes = Bytes::default();
        }
        writer.append(&idle, false, &stop).unwrap();
        let filter = Filter {
            width: 10,
            ..Default::default()
        };
        let read = history
            .query(TrafficKind::External, &filter, &stop)
            .unwrap();
        assert_eq!((read.covered, read.rx, read.tx, read.matches), (1, 0, 0, 0));
        stop.store(true, Ordering::Release);
        assert!(
            history
                .query(TrafficKind::External, &filter, &stop)
                .is_err()
        );
    }
}
