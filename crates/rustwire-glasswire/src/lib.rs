pub mod decode;
#[cfg(target_os = "macos")]
mod macos;
mod plan;
pub mod query;
mod snapshot;
use snapshot::Snapshot;
use std::sync::{
    Arc,
    atomic::{AtomicBool, Ordering},
};
pub type Cancel = Arc<AtomicBool>;
pub fn watch(db: &mut Connection, cancel: &Cancel) -> rusqlite::Result<()> {
    let stop = cancel.clone();
    db.progress_handler(10000, Some(move || stop.load(Ordering::Relaxed)))
}
mod source;

use anyhow::{Context, Result, ensure};
use plan::Plan;
pub use plan::Report;
use rusqlite::{Connection, params};
use source::{open, uri};
use std::{fs, fs::File, path::Path};
use tempfile::TempPath;

pub fn inspect(dir: &Path) -> Result<Report> {
    let preview = prepare(dir, &Cancel::default(), |_, _| {})?;
    preview.snap.verify(&Cancel::default())?;
    Ok(preview.plan.report)
}

/// A read-only checked selection. Keep the Windows share locks and the recovered
/// WAL files alive until the user either confirms or dismisses this preview.
pub struct Preview {
    snap: Snapshot,
    plan: Plan,
}

pub fn prepare(
    dir: &Path,
    cancel: &Cancel,
    mut notify: impl FnMut(usize, usize),
) -> Result<Preview> {
    let snap = Snapshot::new(dir, cancel)?;
    let plan = Plan::build(&snap.source, cancel, &mut notify)?;
    Ok(Preview { snap, plan })
}

const SCHEMA: &str = "
    PRAGMA trusted_schema=OFF;
    PRAGMA user_version=3;
    CREATE TABLE icons(id INTEGER PRIMARY KEY,side INTEGER NOT NULL,bgra BLOB NOT NULL) STRICT;
    CREATE TABLE apps(id INTEGER PRIMARY KEY,name TEXT,path TEXT);
    CREATE TABLE dns(address BLOB,hostname TEXT, PRIMARY KEY(address,hostname)) WITHOUT ROWID;
    CREATE TABLE progress(fingerprint TEXT PRIMARY KEY,done INTEGER);
    CREATE TABLE imports(
        fingerprint TEXT PRIMARY KEY, start_utc INTEGER, end_utc INTEGER,
        rows INTEGER, received INTEGER, sent INTEGER,
        matched INTEGER, finer_wins INTEGER, coarser_wins INTEGER
    ) STRICT;
    CREATE TABLE traffic(
        timestamp INTEGER NOT NULL, step INTEGER NOT NULL, app_id INTEGER NOT NULL,
        remote_host BLOB, remote_port INTEGER, remote_host_region BLOB, protocol INTEGER,
        flags INTEGER,inbound_bytes INTEGER NOT NULL,outbound_bytes INTEGER NOT NULL,threat_level INTEGER
    ) STRICT;

";

fn write_batch(
    db: &mut Connection,
    snap: &Snapshot,
    plan: &Plan,
    notify: &mut impl FnMut(usize, usize),
    cancel: &Cancel,
) -> Result<()> {
    let source = &snap.source;
    watch(db, cancel)?;
    db.execute_batch(
        "PRAGMA trusted_schema=OFF;CREATE TEMP TABLE keep(timestamp INTEGER PRIMARY KEY);",
    )?;
    if db.query_row("PRAGMA user_version", [], |r| r.get::<_, i64>(0))? == 0 {
        let tx = db.transaction()?;
        tx.execute_batch(SCHEMA)?;
        tx.execute("INSERT INTO progress VALUES(?1,0)", [&source.fingerprint])?;
        tx.commit()?;
    }
    let done: usize = db
        .query_row(
            "SELECT done FROM progress WHERE fingerprint=?1",
            [&source.fingerprint],
            |r| r.get(0),
        )
        .context("暂存批次不匹配")?;
    for (idx, part) in source.parts.iter().enumerate() {
        if idx < done {
            continue;
        }
        notify(idx, source.parts.len() + 1);
        ensure!(!cancel.load(Ordering::Relaxed), "已取消");
        if !plan.selected.iter().any(|b| b.part == idx) {
            continue;
        }
        db.execute("ATTACH DATABASE ?1 AS shard", [uri(&part.path)?])?;
        let tx = db.transaction()?;
        tx.execute("DELETE FROM temp.keep", [])?;
        {
            let mut keep = tx.prepare("INSERT INTO temp.keep VALUES(?1)")?;
            for b in plan.selected.iter().filter(|b| b.part == idx) {
                keep.execute([b.time])?;
            }
        }
        tx.execute(
            "INSERT INTO main.traffic
            SELECT s.timestamp,?1,app_id,remote_host,remote_port,remote_host_region,
                   protocol,flags,inbound_bytes,outbound_bytes,threat_level
            FROM shard.traffic_stats AS s JOIN temp.keep USING(timestamp)",
            [part.step],
        )?;
        tx.execute("UPDATE progress SET done=?1", [idx + 1])?;
        tx.commit()?;
        db.execute_batch("DETACH DATABASE shard;")?;
    }

    notify(source.parts.len(), source.parts.len() + 1);
    ensure!(!cancel.load(Ordering::Relaxed), "已取消");
    let tx = db.transaction()?;
    let db = &tx;
    if let Some(main) = &snap.main {
        let metadata = open(main)?;
        decode::dimensions(db, &metadata)?;
    }
    let r = &plan.report;
    db.execute_batch(
        "CREATE TABLE timeline AS SELECT timestamp, step, SUM(inbound_bytes) rx,SUM(outbound_bytes) tx FROM traffic GROUP BY timestamp,step;
        CREATE UNIQUE INDEX timeline_time ON timeline(timestamp);
        CREATE TABLE app_hour AS SELECT timestamp/3600*3600 t,app_id,SUM(inbound_bytes) rx,SUM(outbound_bytes) tx FROM traffic GROUP BY 1,2;
        CREATE INDEX hours ON app_hour(t);
        CREATE TABLE app_day AS SELECT t/86400*86400 t,app_id,SUM(rx) rx,SUM(tx) tx FROM app_hour GROUP BY 1,2;
        CREATE INDEX app_days ON app_day(t);
        CREATE TABLE host_day AS SELECT timestamp/86400*86400 t, remote_host, SUM(inbound_bytes) rx, SUM(outbound_bytes) tx FROM traffic GROUP BY 1,2;
        CREATE INDEX days ON host_day(t);
        CREATE INDEX by_time ON traffic(timestamp);
        CREATE INDEX by_app ON traffic(app_id,timestamp);
        CREATE INDEX by_host ON traffic(remote_host,timestamp);",
    )?;
    db.execute(
        "INSERT INTO imports VALUES(?1,?2,?3,?4,?5,?6,?7,?8,?9)",
        params![
            source.fingerprint,
            r.start,
            r.end,
            r.rows,
            r.received,
            r.sent,
            r.matched,
            r.finer_wins,
            r.coarser_wins
        ],
    )?;
    tx.execute("UPDATE progress SET done=-1", [])?;
    tx.commit()?;
    Ok(())
}

fn check_history(db: &Connection) -> Result<(String, String)> {
    ensure!(
        (1..=3).contains(&db.query_row("PRAGMA user_version", [], |r| r.get::<_, i64>(0))?),
        "不支持的历史库版本"
    );
    let check: String = db.query_row("PRAGMA quick_check", [], |r| r.get(0))?;
    ensure!(check == "ok", "历史库完整性检查失败");
    let (key, start, end, rows, rx, tx): (String, i64, i64, i64, i64, i64) = db.query_row(
        "SELECT fingerprint,start_utc,end_utc,rows,received,sent FROM imports",
        [],
        |r| {
            Ok((
                r.get(0)?,
                r.get(1)?,
                r.get(2)?,
                r.get(3)?,
                r.get(4)?,
                r.get(5)?,
            ))
        },
    )?;
    let totals:(i64,i64,i64,i64,i64)=db.query_row(
        "SELECT MIN(timestamp),MAX(timestamp+step),COUNT(*),SUM(inbound_bytes),SUM(outbound_bytes) FROM traffic",
        [],|r|Ok((r.get(0)?,r.get(1)?,r.get(2)?,r.get(3)?,r.get(4)?)))?;
    ensure!((start, end, rows, rx, tx) == totals, "历史库对账失败");
    ensure!(
        db.query_row("SELECT COUNT(*) FROM imports", [], |r| r.get::<_, i64>(0))? == 1,
        "历史库必须对应一个独立批次"
    );
    let version: i64 = db.query_row("PRAGMA user_version", [], |r| r.get(0))?;
    if version >= 2 {
        for table in ["timeline", "app_hour", "host_day", "app_day"] {
            if !db.table_exists(None, table)? {
                ensure!(
                    version == 2 && matches!(table, "app_day" | "host_day"),
                    "历史库缺少 {table}"
                );
                continue;
            }
            let sum: (i64, i64) =
                db.query_row(&format!("SELECT SUM(rx),SUM(tx) FROM {table}"), [], |r| {
                    Ok((r.get(0)?, r.get(1)?))
                })?;
            ensure!((rx, tx) == sum, "{table} 汇总与明细不一致");
        }
    }
    Ok((
        key,
        format!(
            "历史库校验通过：[{}, {}) UTC 秒，{} 条记录，接收 {} B，发送 {} B",
            start, end, rows, rx, tx
        ),
    ))
}

pub fn summary(path: &Path) -> Result<String> {
    let db = open(path)?;
    Ok(check_history(&db)?.1)
}

pub fn import(dir: &Path, output: &Path) -> Result<String> {
    import_with(dir, output, &Cancel::default(), |_, _| {})
}

pub fn import_with(
    dir: &Path,
    output: &Path,
    cancel: &Cancel,
    mut notify: impl FnMut(usize, usize),
) -> Result<String> {
    prepare(dir, cancel, |_, _| {})?.publish(output, cancel, &mut notify)
}

fn open_import_lock(output: &Path) -> Result<File> {
    #[cfg(windows)]
    {
        use std::os::windows::fs::OpenOptionsExt;
        const DELETE_ON_CLOSE: u32 = 0x04000000;
        fs::File::options()
            .create_new(true)
            .write(true)
            .share_mode(0)
            .custom_flags(DELETE_ON_CLOSE)
            .open(output.with_extension("rwlock"))
            .context("已有导入任务或输出目录不可写")
    }
    #[cfg(not(windows))]
    {
        use sha2::{Digest, Sha256};
        use std::os::fd::AsRawFd;
        let canonical_parent = fs::canonicalize(
            output
                .parent()
                .filter(|p| !p.as_os_str().is_empty())
                .unwrap_or(Path::new(".")),
        )?;
        let name = output.file_name().unwrap_or_default().to_string_lossy();
        let digest = Sha256::digest(format!("{}\0{name}", canonical_parent.display()).as_bytes());
        let lock_path =
            std::env::temp_dir().join(format!("rustwire-import-{}.lock", hex::encode(digest)));
        use std::os::unix::fs::OpenOptionsExt;
        let file = fs::OpenOptions::new()
            .custom_flags(libc::O_NOFOLLOW | libc::O_NONBLOCK)
            .mode(0o600)
            .read(true)
            .write(true)
            .create(true)
            .truncate(false)
            .open(&lock_path)
            .context("无法创建导入锁文件")?;
        // SAFETY: flock operates on the valid file descriptor and does not take ownership.
        if unsafe { libc::flock(file.as_raw_fd(), libc::LOCK_EX | libc::LOCK_NB) } != 0 {
            anyhow::bail!("已有导入任务正在使用该输出文件")
        }
        Ok(file)
    }
}

impl Preview {
    pub fn report(&self) -> &Report {
        &self.plan.report
    }
    pub fn fingerprint(&self) -> &str {
        &self.snap.source.fingerprint
    }
    pub fn has_metadata(&self) -> bool {
        self.snap.main.is_some()
    }
    pub fn source_bytes(&self) -> u64 {
        self.snap.bytes
    }
    pub fn publish(
        self,
        output: &Path,
        cancel: &Cancel,
        mut notify: impl FnMut(usize, usize),
    ) -> Result<String> {
        let Self { snap, plan } = self;
        let parent = output
            .parent()
            .filter(|p| !p.as_os_str().is_empty())
            .unwrap_or(Path::new("."));
        #[cfg(target_os = "macos")]
        macos::check_directory(parent)?;
        let parent = fs::canonicalize(parent).context("输出目录必须已存在")?;
        ensure!(
            output.extension().is_some_and(|x| x == "sqlite"),
            "目标必须使用 .sqlite 扩展名"
        );
        source::check_sidecars(output)?;
        let source = &snap.source;
        ensure!(
            !parent.starts_with(fs::canonicalize(&snap.root)?),
            "输出文件必须位于备份目录以外"
        );

        if output.try_exists()? {
            let existing = open(output).context("目标已存在，拒绝覆盖")?;
            let (key, summary) = check_history(&existing).context("目标已存在，拒绝覆盖")?;
            ensure!(key == source.fingerprint, "目标属于另一个批次，拒绝覆盖");
            snap.verify(cancel)?;
            return Ok(format!("此备份已经导入，新增 0 条。{summary}"));
        }

        ensure!(!cancel.load(Ordering::Relaxed), "已取消");
        let stage = output.with_extension(format!("{}.rwtmp", source.fingerprint));
        #[cfg(target_os = "macos")]
        let stage = parent.join(stage.file_name().context("暂存文件名无效")?);
        ensure!(!stage.is_symlink(), "暂存文件不可为链接");
        // Do not merge concurrent launches into one resumable job. Windows closes
        // the guard even if the process is killed.
        let _guard = open_import_lock(output)?;
        let existed = stage.try_exists()?;
        #[cfg(target_os = "macos")]
        macos::validate_stage(&stage)?;
        #[cfg(target_os = "macos")]
        let mut db = Connection::open_with_flags(
            &stage,
            rusqlite::OpenFlags::default() | rusqlite::OpenFlags::SQLITE_OPEN_NOFOLLOW,
        )?;
        #[cfg(not(target_os = "macos"))]
        let mut db = Connection::open(&stage)?;
        db.execute_batch("PRAGMA trusted_schema=OFF;")?;
        if existed && db.query_row("PRAGMA user_version", [], |r| r.get::<_, i64>(0))? != 3 {
            ensure!(
                db.query_row("SELECT count(*) FROM sqlite_schema", [], |r| r
                    .get::<_, i64>(0))?
                    == 0,
                "这是未识别或版本不同的暂存库，不能续传"
            );
        }
        let complete = db
            .query_row(
                "SELECT done FROM progress WHERE fingerprint=?1",
                [&source.fingerprint],
                |r| r.get::<_, i64>(0),
            )
            .ok()
            == Some(-1);
        if !complete && let Err(e) = write_batch(&mut db, &snap, &plan, &mut notify, cancel) {
            drop(db);
            if cancel.load(Ordering::Relaxed) {
                anyhow::bail!("已暂停，再次导入可续传")
            }
            if !existed && stage.is_file() && !stage.is_symlink() {
                let _ = fs::remove_file(stage);
            }
            return Err(e);
        }
        notify(source.parts.len(), source.parts.len() + 1);
        let (key, summary) = check_history(&db)?;
        {
            let mut stmt =
                db.prepare("SELECT timestamp,step,rx,tx FROM timeline ORDER BY timestamp")?;
            let mut rows = stmt.query([])?;
            for planned in &plan.selected {
                let row = rows.next()?.context("暂存批次缺少时间桶")?;
                let actual: (i64, i64, i64, i64) =
                    (row.get(0)?, row.get(1)?, row.get(2)?, row.get(3)?);
                ensure!(
                    actual
                        == (
                            planned.time,
                            planned.step,
                            planned.counts.rx,
                            planned.counts.tx
                        ),
                    "暂存批次与预检时间桶不一致"
                );
            }
            ensure!(rows.next()?.is_none(), "暂存批次有额外时间桶");
        }
        ensure!(key == source.fingerprint, "批次校验不一致");
        db.close().map_err(|(_, e)| e)?;
        snap.verify(cancel)?;
        ensure!(!cancel.load(Ordering::Relaxed), "已暂停，再次导入可续传");
        source::check_sidecars(output)?;
        TempPath::try_from_path(stage)?
            .persist_noclobber(output)
            .map_err(|err| err.error)
            .context("发布失败，未覆盖已有文件")?;
        notify(source.parts.len() + 1, source.parts.len() + 1);
        Ok(format!("{}\n{summary}", plan.report))
    }
}
