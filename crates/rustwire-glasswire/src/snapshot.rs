use crate::source::{Files, Source, fingerprint, inventory, validate_manifest};
use anyhow::{Context, Result, ensure};
use rusqlite::{Connection, params};
use sha2::{Digest, Sha256};
use std::{
    collections::BTreeMap,
    fs::{self, File},
    io::{Read, Seek, SeekFrom},
    path::{Path, PathBuf},
};
use tempfile::TempDir;

pub(crate) struct Snapshot {
    pub source: Source,
    pub root: PathBuf,
    pub bytes: u64,
    pub main: Option<PathBuf>,
    original: PathBuf,
    single: bool,
    _scratch: Option<TempDir>,
    _locks: Vec<File>,
}

fn single_inventory(p: &Path) -> Result<Files> {
    let mut result = BTreeMap::new();
    let name = p
        .file_name()
        .and_then(|s| s.to_str())
        .context("缺少分片名")?;
    for suffix in ["", "-wal", "-shm", "-journal"] {
        let key = format!("{name}{suffix}");
        let path = p.with_file_name(&key);
        if !path.try_exists()? {
            continue;
        }
        ensure!(path.is_file() && !path.is_symlink(), "分片必须是普通文件");
        let mut hash = Sha256::new();
        let n = std::io::copy(&mut File::open(path)?, &mut hash)?;
        result.insert(key, (n, format!("{:x}", hash.finalize())));
    }
    Ok(result)
}

// Only open recovered copies read/write. Never reuse shm locks from another process.
fn recover(path: &Path) -> Result<()> {
    let wal = path.with_file_name(format!(
        "{}-wal",
        path.file_name().unwrap().to_string_lossy()
    ));
    let mut f = File::open(&wal)?;
    let mut b = [0u8; 32];
    f.read_exact(&mut b).context("WAL 头不完整")?;
    let word = |pos| u32::from_be_bytes(b[pos..pos + 4].try_into().unwrap());
    let page = u64::from(word(8));
    ensure!(
        matches!(word(0), 0x377f0682 | 0x377f0683)
            && page.is_power_of_two()
            && (512..=65536).contains(&page),
        "无法识别 WAL"
    );
    let frame = page + 24;
    let len = f.metadata()?.len() - 32;
    ensure!(len.is_multiple_of(frame), "WAL 出现断尾");
    let mut last_commit = 0;
    for i in 0..len / frame {
        f.seek(SeekFrom::Start(32 + i * frame))?;
        let mut h = [0; 16];
        f.read_exact(&mut h)?;
        if h[8..] != b[16..24] {
            break;
        }
        if h[4..8] != [0; 4] {
            last_commit = i + 1
        }
    }
    drop(f);
    let db = Connection::open(path)?;
    db.execute_batch("PRAGMA trusted_schema=OFF;")?;
    let (busy, log, written): (i64, i64, i64) =
        db.query_row("PRAGMA wal_checkpoint(FULL)", [], |r| {
            Ok((r.get(0)?, r.get(1)?, r.get(2)?))
        })?;
    ensure!(
        busy == 0 && log == written && log == last_commit as i64,
        "WAL 提交帧与恢复结果不一致"
    );
    db.execute_batch("PRAGMA journal_mode=DELETE;")?;
    ensure!(
        db.query_row("PRAGMA quick_check", [], |r| r.get::<_, String>(0))? == "ok",
        "恢复后校验未通过"
    );
    Ok(())
}

impl Snapshot {
    pub fn new(path: &Path, cancel: &crate::Cancel) -> Result<Self> {
        let check = || -> Result<()> {
            ensure!(!cancel.load(std::sync::atomic::Ordering::Relaxed), "已取消");
            Ok(())
        };
        check()?;
        #[cfg(windows)]
        if let Some(std::path::Component::Prefix(prefix)) = path.components().next() {
            use std::path::Prefix;
            ensure!(
                matches!(prefix.kind(), Prefix::Disk(_) | Prefix::VerbatimDisk(_)),
                "只支持本地磁盘上的静态备份"
            );
        }
        ensure!(
            path.try_exists()?,
            "找不到备份，请选择包含 glasswire.db 和 stats 的文件夹"
        );
        let single = path.is_file()
            && !path
                .file_name()
                .unwrap()
                .eq_ignore_ascii_case("glasswire.db");
        let root = if path.is_file() {
            path.parent()
                .filter(|s| !s.as_os_str().is_empty())
                .unwrap_or(Path::new("."))
        } else {
            path
        };
        if single {
            let name = path
                .file_name()
                .and_then(|s| s.to_str())
                .context("文件名无效")?;
            ensure!(
                name.starts_with("glasswire_stats_") && name.ends_with(".db"),
                "请选择 glasswire.db 或保留原文件名的 GlassWire 统计分片"
            );
        } else {
            ensure!(
                root.join("glasswire.db").is_file(),
                "所选文件夹缺少主库 glasswire.db"
            );
            ensure!(
                root.join("stats").is_dir(),
                "只有主库无法还原流量，请同时提供同一份备份下的 stats 文件夹"
            );
        }
        let files = if single {
            single_inventory(path)?
        } else {
            inventory(root)?
        };
        let checked = if single {
            0
        } else {
            validate_manifest(root, &files)?
        };
        check()?;
        let mut locks = Vec::new();
        let mut paired = false;
        for name in files.keys() {
            ensure!(
                !name.ends_with("-journal"),
                "存在回滚日志，请先制作静态备份"
            );
            if let Some(base) = name
                .strip_suffix("-wal")
                .or_else(|| name.strip_suffix("-shm"))
            {
                paired |= files.contains_key(base);
            }
            let mut options = File::options();
            options.read(true);
            #[cfg(windows)]
            {
                use std::os::windows::fs::OpenOptionsExt;
                options.share_mode(1);
            }
            locks.push(
                options
                    .open(root.join(name))
                    .context("备份仍在写入或不可读")?,
            );
        }
        let scratch = if paired || single {
            Some(tempfile::tempdir()?)
        } else {
            None
        };
        let dir = if let Some(tmp) = &scratch {
            let dir = tmp.path();
            fs::create_dir(dir.join("stats"))?;
            let dest = |key: &str| {
                if single {
                    dir.join("stats").join(key)
                } else {
                    dir.join(key)
                }
            };
            for key in files.keys() {
                if key.ends_with("-shm") && files.contains_key(key.trim_end_matches("-shm")) {
                    continue;
                }
                check()?;
                let to = dest(key);
                // A newly created scratch file keeps the temp directory's permissions
                // even if the original backup is marked read-only.
                std::io::copy(&mut File::open(root.join(key))?, &mut File::create_new(to)?)?;
            }
            for key in files.keys().filter(|k| k.ends_with(".db")) {
                if let Some((len, _)) = files.get(&format!("{key}-wal")) {
                    if *len == 0 {
                        // A completed TRUNCATE checkpoint leaves a zero-length
                        // companion. Remove it only from our isolated snapshot.
                        fs::remove_file(dest(&format!("{key}-wal")))?;
                    } else {
                        recover(&dest(key))?
                    }
                }
            }
            if single {
                let name = path.file_name().unwrap().to_str().context("无效文件名")?;
                let (step, start) = name
                    .strip_prefix("glasswire_stats_")
                    .and_then(|s| s.strip_suffix(".db"))
                    .and_then(|s| s.split_once("sec_"))
                    .context("必须保留原始 GlassWire 分片文件名")?;
                let scale = match step {
                    "1" => 1,
                    "30" => 2,
                    "600" => 4,
                    _ => anyhow::bail!("未知分片精度"),
                };
                let db = Connection::open(dir.join("glasswire.db"))?;
                db.execute_batch("CREATE TABLE stats_databases(filename,timestamp,scale); CREATE TABLE applications(id,data);CREATE TABLE hostnames(address,hostname);")?;
                db.execute(
                    "INSERT INTO stats_databases VALUES(?,?,?)",
                    params![name, start.parse::<i64>()?, scale],
                )?;
            }
            dir
        } else {
            root
        };
        let recovered;
        let current = if scratch.is_some() {
            recovered = inventory(dir)?;
            &recovered
        } else {
            &files
        };
        let mut source = Source::load(dir, current, checked)?;
        source.fingerprint = fingerprint(&files);
        source.checked = checked;
        let main = (!single).then(|| dir.join("glasswire.db"));
        Ok(Self {
            source,
            bytes: files.values().map(|v| v.0).sum(),
            root: root.to_owned(),
            main,
            original: path.to_owned(),
            single,
            _scratch: scratch,
            _locks: locks,
        })
    }

    pub fn verify(&self) -> Result<()> {
        let files = if self.single {
            single_inventory(&self.original)?
        } else {
            inventory(&self.root)?
        };
        ensure!(
            fingerprint(&files) == self.source.fingerprint
                && (self.single || validate_manifest(&self.root, &files)? == self.source.checked),
            "备份在操作期间发生变化，结果已放弃"
        );
        Ok(())
    }
}
