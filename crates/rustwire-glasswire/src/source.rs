use anyhow::{Context, Result, bail, ensure};
use rusqlite::{Connection, OpenFlags};
use sha2::{Digest, Sha256};
use std::{
    collections::BTreeMap,
    fs,
    path::{Path, PathBuf},
};

#[derive(Debug)]
pub(crate) struct Source {
    pub parts: Vec<Part>,
    pub orphans: usize,
    pub fingerprint: String,
    pub checked: usize,
}

#[derive(Debug)]
pub(crate) struct Part {
    pub path: PathBuf,
    pub start: i64,
    pub step: i64,
}

pub(crate) fn uri(path: &Path) -> Result<String> {
    let abs = fs::canonicalize(path)?;
    let s = abs.to_str().context("路径不是有效的 Unicode")?;
    #[cfg(windows)]
    let s = s.strip_prefix(r"\\?\").unwrap_or(s).replace('\\', "/");
    ensure!(
        !s.starts_with("//") && !s.starts_with("UNC/"),
        "仅支持本机目录"
    );
    Ok(format!(
        "file:{}?mode=ro&immutable=1",
        s.replace('%', "%25")
            .replace('#', "%23")
            .replace('?', "%3F")
    ))
}

pub(crate) fn check_static(path: &Path) -> Result<()> {
    ensure!(path.is_file() && !path.is_symlink(), "缺少常规数据库文件");
    check_sidecars(path)
}

pub(crate) fn check_sidecars(path: &Path) -> Result<()> {
    for suffix in ["-wal", "-shm", "-journal"] {
        let mut side = path.as_os_str().to_owned();
        side.push(suffix);
        ensure!(
            !Path::new(&side).is_symlink() && !Path::new(&side).try_exists()?,
            "存在配套 {suffix}，请提供已安全关闭且合并日志的副本；不要手动删除日志"
        );
    }
    Ok(())
}

pub(crate) struct ReadDb {
    db: Connection,
    #[cfg(target_os = "macos")]
    _locked: fs::File,
}

impl std::ops::Deref for ReadDb {
    type Target = Connection;

    fn deref(&self) -> &Connection {
        &self.db
    }
}

impl ReadDb {
    pub(crate) fn watching(mut self, cancel: &crate::Cancel) -> Result<Self> {
        crate::watch(&mut self.db, cancel)?;
        Ok(self)
    }
}

pub(crate) fn open(path: &Path) -> Result<ReadDb> {
    #[cfg(target_os = "macos")]
    let locked = crate::macos::read(path, false)?;
    check_static(path)?;
    let db = Connection::open_with_flags(
        uri(path)?,
        OpenFlags::SQLITE_OPEN_READ_ONLY | OpenFlags::SQLITE_OPEN_URI,
    )?;
    db.execute_batch("PRAGMA trusted_schema=OFF; PRAGMA query_only=ON;")?;
    #[cfg(target_os = "macos")]
    {
        crate::macos::unchanged(&locked, path)?;
        check_sidecars(path)?;
    }
    Ok(ReadDb {
        db,
        #[cfg(target_os = "macos")]
        _locked: locked,
    })
}

pub(crate) type Files = BTreeMap<String, (u64, String)>;

pub(crate) type Paths = BTreeMap<String, PathBuf>;

pub(crate) fn inventory(dir: &Path) -> Result<Paths> {
    let mut files = Paths::new();
    for folder in ["", "stats"] {
        let parent = if folder.is_empty() {
            dir.to_owned()
        } else {
            dir.join(folder)
        };
        #[cfg(target_os = "macos")]
        crate::macos::check_directory(&parent)?;
        ensure!(!parent.is_symlink(), "不接受重定向的目录");
        for entry in fs::read_dir(&parent).context("需要 glasswire.db 和 stats/ 完整备份目录")?
        {
            let entry = entry?;
            let name = entry.file_name().to_string_lossy().to_lowercase();
            if !(if folder.is_empty() {
                name.starts_with("glasswire.db")
            } else {
                name.starts_with("glasswire_stats_")
            }) {
                continue;
            }
            ensure!(entry.file_type()?.is_file(), "备份包含非普通文件");
            let key = if folder.is_empty() {
                name
            } else {
                format!("stats/{name}")
            };
            ensure!(files.insert(key, entry.path()).is_none(), "发现重复文件");
        }
    }
    Ok(files)
}

pub(crate) fn validate_manifest(dir: &Path, files: &Files) -> Result<usize> {
    let path = dir.join("SHA256.csv");
    ensure!(!path.is_symlink(), "清单不能是符号链接");
    if !path.try_exists()? {
        return Ok(0);
    }
    ensure!(path.is_file(), "清单必须是普通文件");
    let mut reader = csv::Reader::from_path(path)?;
    let headers = reader.headers()?;
    let col = |s: &str| {
        headers
            .iter()
            .position(|v| v == s)
            .context("SHA256.csv 清单缺少列")
    };
    let (name, size, sha) = (col("RelativePath")?, col("Bytes")?, col("SHA256")?);
    let mut expected = Files::new();
    for row in reader.records() {
        let r = row?;
        let key = r[name].replace('\\', "/").to_lowercase();
        ensure!(
            expected
                .insert(key, (r[size].parse()?, r[sha].to_ascii_lowercase()))
                .is_none(),
            "清单有重复条目"
        );
    }
    ensure!(
        &expected == files,
        "SHA256 清单不一致，备份存在缺失、增补或损坏"
    );
    Ok(files.len())
}

pub(crate) fn fingerprint(files: &Files) -> String {
    let mut hash = Sha256::new();
    for (name, (_, digest)) in files {
        hash.update(name.as_bytes());
        hash.update([0]);
        hash.update(digest.as_bytes());
    }
    hex::encode(hash.finalize())
}

impl Source {
    pub fn load(dir: &Path, files: &Files, checked: usize) -> Result<Self> {
        let main = dir.join("glasswire.db");
        check_static(&main).context("主库 glasswire.db 不可用")?;
        let db = open(&main)?;
        for table in ["applications", "hostnames", "stats_databases"] {
            ensure!(db.table_exists(None, table)?, "主库缺少 {table} 表");
        }
        db.prepare("SELECT id,data FROM applications LIMIT 0")?;
        db.prepare("SELECT address,hostname FROM hostnames LIMIT 0")?;
        let mut stmt =
            db.prepare("SELECT CAST(filename AS TEXT),timestamp,scale FROM stats_databases")?;
        let mut index = BTreeMap::new();
        let mut rows = stmt.query([])?;
        while let Some(row) = rows.next()? {
            let scale: i64 = row.get(2)?;
            let step = match scale {
                1 => 1,
                2 => 30,
                4 => 600,
                _ => bail!("未知分片 scale={scale}"),
            };
            let start: i64 = row.get(1)?;
            let name = row.get::<_, String>(0)?;
            ensure!(
                start >= 0 && name == format!("glasswire_stats_{step}sec_{start}.db"),
                "索引文件名与时间或精度不一致"
            );
            ensure!(
                index
                    .insert(format!("stats/{name}"), (start, step))
                    .is_none(),
                "主库索引重复"
            );
        }
        let mut parts = Vec::new();
        let mut orphans = 0;
        for key in files.keys() {
            if key == "glasswire.db" {
                continue;
            }
            if let Some(base) = key
                .strip_suffix("-shm")
                .or_else(|| key.strip_suffix("-wal"))
            {
                ensure!(
                    !files.contains_key(base),
                    "检测到配套 WAL/SHM；只接受静态备份，不要删除日志"
                );
                orphans += 1;
                continue;
            }
            let (start, step) = index.remove(key).context("发现未登记或不支持的分片")?;
            let path = dir.join(key);
            check_static(&path)?;
            parts.push(Part { path, start, step });
        }
        ensure!(index.is_empty(), "缺少 {} 个已登记分片", index.len());
        ensure!(!parts.is_empty(), "主库没有可用统计分片");
        Ok(Self {
            parts,
            orphans,
            fingerprint: fingerprint(files),
            checked,
        })
    }
}
