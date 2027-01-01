//! Privileged data management never accepts paths or SQLite contents over IPC.
//! A cleanup or restore works on a verified copy. Commit is one atomic change
//! to the registry; the old database set is an independently restorable backup.
use crate::{Store, range, read, regular, shard_path};
mod activation;
pub use activation::Activation;
use anyhow::{Context, Result, ensure};
use rusqlite::{Connection, params};
use rustwire_core::{Backup, Operation, now};
use sha2::{Digest, Sha256};
use std::{
    fs,
    io::{Read, Write},
    path::{Path, PathBuf},
    sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
    },
};
#[cfg(windows)]
fn reparse(meta: &fs::Metadata) -> bool {
    use std::os::windows::fs::MetadataExt;
    meta.file_attributes() & windows_sys::Win32::Storage::FileSystem::FILE_ATTRIBUTE_REPARSE_POINT
        != 0
}

#[cfg(not(windows))]
fn reparse(meta: &fs::Metadata) -> bool {
    meta.file_type().is_symlink()
}

#[cfg(windows)]
fn removal_open(options: &mut fs::OpenOptions) -> &mut fs::OpenOptions {
    use std::os::windows::fs::OpenOptionsExt;
    use windows_sys::Win32::Storage::FileSystem::{
        DELETE, FILE_FLAG_OPEN_REPARSE_POINT, FILE_READ_ATTRIBUTES, FILE_SHARE_DELETE,
        FILE_SHARE_READ,
    };
    options
        .access_mode(DELETE | FILE_READ_ATTRIBUTES)
        .share_mode(FILE_SHARE_READ | FILE_SHARE_DELETE)
        .custom_flags(FILE_FLAG_OPEN_REPARSE_POINT)
}

const DB: &str = "vault.sqlite";
const MAX_SNAPSHOTS: usize = 12;
fn checked_dir(p: &Path) -> Result<()> {
    let m = fs::symlink_metadata(p)?;
    ensure!(m.is_dir() && !reparse(&m), "不支持链接目录");
    Ok(())
}
fn dir(base: &Path, id: u64) -> Result<PathBuf> {
    if id == 0 {
        return Ok(base.to_path_buf());
    }
    let folder = base.join(format!("set-{id}"));
    checked_dir(&folder)?;
    Ok(folder)
}
fn registry(base: &Path) -> Result<Connection> {
    let db = Connection::open(regular(base, DB)?)?;
    db.execute_batch("PRAGMA trusted_schema=OFF; PRAGMA synchronous=FULL;
        BEGIN IMMEDIATE;
        CREATE TABLE IF NOT EXISTS chosen(id INTEGER PRIMARY KEY CHECK(id=1),slot INTEGER NOT NULL) STRICT;
        INSERT OR IGNORE INTO chosen VALUES(1,0);
        CREATE TABLE IF NOT EXISTS copies(slot INTEGER PRIMARY KEY,created INTEGER,bytes INTEGER,
          start INTEGER,end INTEGER,reason TEXT,digest BLOB) STRICT;COMMIT;")?;
    Ok(db)
}
pub(crate) fn active(base: &Path) -> Result<PathBuf> {
    let file = regular(base, DB)?;
    if !file.try_exists()? {
        return Ok(base.to_owned());
    }
    let db = read::open(&file)?;
    dir(
        base,
        db.query_row("SELECT slot FROM chosen", [], |r| r.get(0))?,
    )
}

pub fn backups(base: &Path) -> Result<Vec<Backup>> {
    let file = regular(base, DB)?;
    if !file.try_exists()? {
        return Ok(vec![]);
    }
    let db = read::open(&file)?;
    let mut stmt = db.prepare(
        "SELECT slot,created,bytes,start,end,reason FROM copies ORDER BY created DESC,slot DESC",
    )?;
    Ok(stmt
        .query_map([], |r| {
            Ok(Backup {
                slot: r.get(0)?,
                created: r.get(1)?,
                bytes: r.get(2)?,
                start: r.get(3)?,
                end: r.get(4)?,
                reason: {
                    let reason: String = r.get(5)?;
                    if activation::protected(&reason) {
                        "服务回退点".to_owned()
                    } else {
                        reason
                    }
                },
            })
        })?
        .collect::<rusqlite::Result<_>>()?)
}

fn files(root: &Path) -> Result<Vec<PathBuf>> {
    checked_dir(root)?;
    let index = regular(root, "index.sqlite")?;
    let db = read::open(&index)?;
    let mut all = vec![index];
    for month in db
        .prepare("SELECT ym FROM months ORDER BY ym")?
        .query_map([], |r| r.get::<_, i32>(0))?
    {
        all.push(shard_path(root, month?)?);
    }
    for path in &all {
        ensure!(path.is_file(), "分片丢失");
        for suffix in ["-journal", "-wal", "-shm"] {
            let mut name = path.as_os_str().to_owned();
            name.push(suffix);
            ensure!(!Path::new(&name).try_exists()?, "未完成的数据库事务");
        }
    }
    Ok(all)
}
/// Once the temporary directory has its final name, TempDir alone cannot
/// clean up after a failed catalog write. Move it back only when the catalog
/// proves it isn't a live set or a snapshot. Never guess after an I/O error.
struct PendingSet<'a> {
    staging: &'a Path,
    target: &'a Path,
    id: u64,
    published: bool,
}
impl<'a> PendingSet<'a> {
    fn rename(staging: &'a Path, target: &'a Path, id: u64) -> Result<Self> {
        ensure!(!target.try_exists()?, "数据集标识已占用");
        fs::rename(staging, target)?;
        Ok(Self {
            staging,
            target,
            id,
            published: false,
        })
    }
    fn unlisted(&self) -> Result<bool> {
        let base = self.target.parent().context("缺少数据集目录")?;
        let db = read::open(&regular(base, DB)?)?;
        Ok(db.query_row(
            "SELECT slot!=?1 AND NOT EXISTS(SELECT 1 FROM copies WHERE slot=?1) FROM chosen WHERE id=1",
            [self.id],|row|row.get(0))?)
    }
}
impl Drop for PendingSet<'_> {
    fn drop(&mut self) {
        if !self.published && matches!(self.unlisted(), Ok(true)) && !self.staging.exists() {
            let _ = fs::rename(self.target, self.staging);
        }
    }
}

fn reserve_removal(root: &Path, files: &[PathBuf]) -> Result<Vec<fs::File>> {
    let mut count = 0;
    for entry in fs::read_dir(root)? {
        let entry = entry?;
        ensure!(files.contains(&entry.path()), "快照目录含有额外文件");
        count += 1;
    }
    ensure!(count == files.len(), "快照文件已改变");
    // Check every file's delete permission and sharing mode before changing
    // the catalog. Retain the handles so a new reader cannot deny deletion.
    files
        .iter()
        .map(|path| {
            let mut options = fs::OpenOptions::new();
            #[cfg(windows)]
            removal_open(&mut options);
            #[cfg(not(windows))]
            options.read(true).write(true);
            let file = options.open(path)?;
            let meta = file.metadata()?;
            ensure!(
                meta.is_file() && !meta.permissions().readonly() && !reparse(&meta),
                "不可移除的快照文件"
            );
            Ok(file)
        })
        .collect()
}

fn check(cancel: &AtomicBool) -> Result<()> {
    ensure!(!cancel.load(Ordering::Relaxed), "操作已取消");
    Ok(())
}
struct Fingerprint {
    size: u64,
    sum: Vec<u8>,
}
fn copy_digest(paths: &[PathBuf], to: Option<&Path>, cancel: &AtomicBool) -> Result<Fingerprint> {
    let mut digest = Sha256::new();
    let mut size = 0;
    let mut buf = vec![0; 512 * 1024];
    for path in paths {
        let name = path.file_name().context("无效文件名")?;
        let mut src = fs::File::open(path)?;
        digest.update(name.as_encoded_bytes());
        digest.update(src.metadata()?.len().to_le_bytes());
        let mut dst = to.map(|d| fs::File::create_new(d.join(name))).transpose()?;
        loop {
            check(cancel)?;
            let n = src.read(&mut buf)?;
            if n == 0 {
                break;
            }
            digest.update(&buf[..n]);
            size += n as u64;
            if let Some(f) = dst.as_mut() {
                f.write_all(&buf[..n])?;
            }
        }
        if let Some(dst) = dst {
            dst.sync_all()?;
        }
    }
    Ok(Fingerprint {
        size,
        sum: digest.finalize().to_vec(),
    })
}
#[cfg(windows)]
fn space(dir: &Path) -> Result<u64> {
    use std::os::windows::ffi::OsStrExt;
    use std::ptr::null_mut;
    use windows_sys::Win32::Storage::FileSystem::GetDiskFreeSpaceExW;
    let path: Vec<_> = dir.as_os_str().encode_wide().chain([0]).collect();
    let mut free = 0;
    // SAFETY: path is NUL-terminated and free is an output u64.
    ensure!(
        unsafe { GetDiskFreeSpaceExW(path.as_ptr(), &mut free, null_mut(), null_mut()) } != 0,
        "无法查询剩余空间"
    );
    Ok(free)
}

#[cfg(unix)]
fn space(dir: &Path) -> Result<u64> {
    use std::os::unix::ffi::OsStrExt;
    let c_path = std::ffi::CString::new(dir.as_os_str().as_bytes())?;
    let mut stat = std::mem::MaybeUninit::<libc::statvfs>::zeroed();
    // SAFETY: c_path is a valid NUL-terminated directory and stat points to caller-owned storage.
    ensure!(
        unsafe { libc::statvfs(c_path.as_ptr(), stat.as_mut_ptr()) } == 0,
        "无法查询剩余空间"
    );
    let stat = unsafe { stat.assume_init() };
    Ok(u64::from(stat.f_bavail).saturating_mul(stat.f_frsize))
}
fn verify(root: &Path, cancel: &Arc<AtomicBool>) -> Result<()> {
    for file in files(root)? {
        check(cancel)?;
        let mut db = read::open(&file)?;
        // Maintenance can take longer than an interactive query. Let the
        // caller cancel a long quick_check from inside the SQLite VM.
        let flag = cancel.clone();
        db.progress_handler(10000, Some(move || flag.load(Ordering::Acquire)))?;
        ensure!(
            db.query_row("PRAGMA quick_check", [], |r| r.get::<_, String>(0))? == "ok",
            "备份完整性检查失败"
        );
    }
    Ok(())
}

fn clear_copy(root: &Path, lo: i64, hi: i64, cancel: &Arc<AtomicBool>) -> Result<()> {
    let mut store = Store::open_at(root)?;
    let flag = cancel.clone();
    store
        .index
        .progress_handler(10000, Some(move || flag.load(Ordering::Relaxed)))?;
    let months = store
        .index
        .prepare("SELECT ym FROM months")?
        .query_map([], |r| r.get::<_, i32>(0))?
        .collect::<rusqlite::Result<Vec<_>>>()?;
    store.index.execute_batch("DELETE FROM days;DELETE FROM minute;DELETE FROM billing;DELETE FROM seen;DELETE FROM migrated;
        DELETE FROM cooldown;")?;
    let mut changed = 0;
    let mut rows = 0i64;
    for ym in months {
        check(cancel)?;
        store.attach(&[ym])?;
        let tx = store.index.transaction()?;
        let before: i64 =
            tx.query_row("SELECT coalesce(sum(rx+tx),0) FROM shard.flow", [], |r| {
                r.get(0)
            })?;
        let removed: i64 = tx.query_row(
            "SELECT coalesce(sum(rx+tx),0) FROM shard.flow WHERE t>=? AND t+step<=?",
            [lo, hi],
            |r| r.get(0),
        )?;
        for table in ["flow", "coverage", "adapters"] {
            changed += tx.execute(
                &format!("DELETE FROM shard.{table} WHERE t>=? AND t+step<=?"),
                [lo, hi],
            )?;
        }
        let (after, n): (i64, i64) = tx.query_row(
            "SELECT coalesce(sum(rx+tx),0),count(*) FROM shard.flow",
            [],
            |r| Ok((r.get(0)?, r.get(1)?)),
        )?;
        ensure!(before - removed == after, "清理校验失败");
        rows += n;
        tx.execute_batch("INSERT OR REPLACE INTO days SELECT t/86400*86400,sum(rx),sum(tx) FROM shard.flow GROUP BY 1;")?;
        let span: (Option<i64>, Option<i64>) =
            tx.query_row("SELECT min(t),max(t+step) FROM shard.coverage", [], |r| {
                Ok((r.get(0)?, r.get(1)?))
            })?;
        if let (Some(a), Some(z)) = span {
            tx.execute(
                "UPDATE months SET start=?,end=? WHERE ym=?",
                params![a, z, ym],
            )?;
        } else {
            tx.execute("DELETE FROM months WHERE ym=?", [ym])?;
        }
        tx.commit()?;
        store.detach()?;
        let path = shard_path(root, ym)?;
        if span.0.is_none() {
            fs::remove_file(path)?;
        } else {
            Connection::open(path)?.execute_batch("VACUUM;")?;
        }
    }
    ensure!(changed > 0, "区间没有完整的时间桶，未清理任何记录");
    store
        .index
        .execute("DELETE FROM alerts WHERE at>=? AND at<?", [lo, hi])?;
    store
        .index
        .execute("DELETE FROM aliases WHERE seen>=? AND seen<?", [lo, hi])?;
    store
        .index
        .execute("DELETE FROM gaps WHERE start>=? AND end<=?", [lo, hi])?;
    store.index.execute("UPDATE service SET rows=?", [rows])?;
    store.setup_events()?;
    store.detach()?;
    store.index.execute_batch("DELETE FROM apps WHERE id NOT IN (SELECT app FROM seen) AND id NOT IN (SELECT app FROM alerts WHERE app IS NOT NULL);VACUUM")?;
    Ok(())
}

impl Store {
    pub fn maintain(
        &mut self,
        op: Operation,
        cancel: &Arc<AtomicBool>,
        progress: impl Fn(u8),
    ) -> Result<()> {
        let free = space(&self.base)?;
        self.maintain_inner(op, cancel, progress, free)
    }
    fn maintain_inner(
        &mut self,
        op: Operation,
        cancel: &Arc<AtomicBool>,
        progress: impl Fn(u8),
        space: u64,
    ) -> Result<()> {
        op.validate()?;
        check(cancel)?;
        self.detach()?;
        let mut catalog = registry(&self.base)?;
        let current: u64 = catalog.query_row("SELECT slot FROM chosen", [], |r| r.get(0))?;
        ensure!(self.root == dir(&self.base, current)?, "存储版本已改变");
        let count: usize = catalog.query_row("SELECT count(*) FROM copies", [], |r| r.get(0))?;
        let mut restore_hash = None;
        let input = match op {
            Operation::Restore { slot } | Operation::Forget { slot } => {
                ensure!(slot != current, "不能操作当前数据集");
                let expected: Vec<u8> =
                    catalog.query_row("SELECT digest FROM copies WHERE slot=?", [slot], |r| {
                        r.get(0)
                    })?;
                let root = dir(&self.base, slot)?;
                if matches!(op, Operation::Forget { .. }) {
                    ensure!(slot != 0, "保留最初的回退版本");
                    let reason: String = catalog.query_row(
                        "SELECT reason FROM copies WHERE slot=?",
                        [slot],
                        |r| r.get(0),
                    )?;
                    ensure!(!activation::protected(&reason), "需保留上版服务的配对快照");
                    progress(10);
                    let set = files(&root)?;
                    ensure!(
                        copy_digest(&set, None, cancel)?.sum == expected,
                        "备份已变化"
                    );
                    let handles = reserve_removal(&root, &set)?;
                    progress(95);
                    check(cancel)?;
                    ensure!(
                        catalog.execute("DELETE FROM copies WHERE slot=?", [slot])? == 1,
                        "快照已改变"
                    );
                    for file in set {
                        fs::remove_file(file)?
                    }
                    drop(handles);
                    fs::remove_dir(root)?;
                    progress(100);
                    return Ok(());
                }
                restore_hash = Some(expected);
                root
            }
            _ => self.root.clone(),
        };
        ensure!(
            count < MAX_SNAPSHOTS,
            "备份已达 12 份，请先移除不需要的备份"
        );
        let source = files(&input)?;
        let bytes = source.iter().try_fold(0u64, |acc, path| {
            std::io::Result::Ok(acc.saturating_add(path.metadata()?.len()))
        })?;
        let needed = bytes
            .saturating_mul(if matches!(op, Operation::Clear { .. }) {
                2
            } else {
                1
            })
            .saturating_add(16 * 1024 * 1024);
        ensure!(space >= needed, "空间不足，未改变历史库");
        let id = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)?
            .as_micros() as u64;
        let target = self.base.join(format!("set-{id}"));
        let scratch = tempfile::Builder::new()
            .prefix("building-")
            .tempdir_in(&self.base)?;
        progress(10);
        let copied = copy_digest(&source, Some(scratch.path()), cancel)?;
        progress(45);
        if let Some(expected) = restore_hash {
            ensure!(copied.sum == expected, "备份校验值不匹配")
        }
        ensure!(
            copied.sum == copy_digest(&files(scratch.path())?, None, cancel)?.sum,
            "备份内容不一致"
        );
        if let Operation::Clear { start, end } = op {
            clear_copy(scratch.path(), start, end, cancel)?;
        }
        verify(scratch.path(), cancel)?;
        progress(75);
        let switch = op != Operation::Backup;
        let frozen = if switch { current } else { id };
        let seal = if matches!(op, Operation::Restore { .. }) {
            copy_digest(&files(&self.root)?, None, cancel)?
        } else {
            copied
        };
        let (a, z) = range(&self.index)?.unwrap_or_default();
        check(cancel)?;
        let mut pending = PendingSet::rename(scratch.path(), &target, id)?;
        let mut replacement = if switch {
            let mut next = Self::open_at(&target)?;
            next.base = self.base.clone();
            Some(next)
        } else {
            None
        };
        progress(95);
        check(cancel)?;
        let tx = catalog.transaction()?;
        tx.execute(
            "INSERT INTO copies VALUES(?,?,?,?,?,?,?)",
            params![frozen, now(), seal.size, a, z, op.name(), seal.sum],
        )?;
        if switch {
            tx.execute("UPDATE chosen SET slot=?", [id])?;
        }
        tx.commit()?;
        pending.published = true;
        if let Some(next) = replacement.take() {
            *self = next;
        }
        progress(100);
        Ok(())
    }
}

/// Called only by the elevated installer after SCM has stopped the writer.
/// Read the previous layout without opening it through the new Store. This
/// guarantees the checkpoint precedes any additive schema migration.
pub fn checkpoint_upgrade(base: &Path, rollback: bool) -> Result<Option<u64>> {
    let current = active(base)?;
    if !regular(&current, "index.sqlite")?.try_exists()? {
        return Ok(None);
    }
    ensure!(
        !rollback || base == current,
        "库已切换到新快照，不能直接回退到旧格式服务"
    );
    let set = files(&current)?;
    let bytes = set.iter().try_fold(0u64, |n, v| {
        std::io::Result::Ok(n.saturating_add(v.metadata()?.len()))
    })?;
    ensure!(
        space(base)? > bytes.saturating_add(16 * 1024 * 1024),
        "升级前备份空间不足"
    );
    let catalog = registry(base)?;
    let copies: usize = catalog.query_row("SELECT count(*) FROM copies", [], |r| r.get(0))?;
    ensure!(copies < MAX_SNAPSHOTS, "升级前请先释放一个快照名额");
    let temp = tempfile::Builder::new()
        .prefix("before-upgrade-")
        .tempdir_in(base)?;
    let stop = Arc::new(AtomicBool::new(false));
    let seal = copy_digest(&set, Some(temp.path()), &stop)?;
    verify(temp.path(), &stop)?;
    ensure!(
        seal.sum == copy_digest(&files(temp.path())?, None, &stop)?.sum,
        "升级前备份校验失败"
    );
    let (a, z) = range(&read::open(&set[0])?)?.unwrap_or_default();
    let id = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)?
        .as_micros() as u64;
    let target = base.join(format!("set-{id}"));
    let mut pending = PendingSet::rename(temp.path(), &target, id)?;
    catalog.execute(
        "INSERT INTO copies VALUES(?,?,?,?,?,?,?)",
        params![
            id,
            now(),
            bytes,
            a,
            z,
            if rollback {
                "版本回退"
            } else {
                "版本升级"
            },
            seal.sum
        ],
    )?;
    pending.published = true;
    Ok(Some(id))
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn insufficient_space_does_not_publish() {
        let dir = tempfile::tempdir().unwrap();
        let mut s = Store::open(dir.path()).unwrap();
        let err = s
            .maintain_inner(Operation::Backup, &Arc::default(), |_| {}, 0)
            .unwrap_err();
        assert!(err.to_string().contains("空间不足"));
        assert!(backups(dir.path()).unwrap().is_empty());
    }
}
