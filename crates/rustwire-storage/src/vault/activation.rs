//! Storage half of a service switch. Called locally by the owner installer
//! after stopping the sole writer. None of these operations are available
//! through the desktop's maintenance protocol.
use super::*;

const BINDING: &str = "program-v1:";

pub(super) fn protected(reason: &str) -> bool {
    reason.starts_with(BINDING)
}

fn key(program: &Path) -> Result<String> {
    let meta = fs::symlink_metadata(program)?;
    ensure!(
        meta.is_file()
            && meta.file_attributes() & FILE_ATTRIBUTE_REPARSE_POINT == 0
            && meta.len() > 0,
        "服务备份文件无效"
    );
    let mut input = fs::File::open(program)?;
    let mut digest = Sha256::new();
    let mut buf = vec![0; 256 * 1024];
    loop {
        let size = input.read(&mut buf)?;
        if size == 0 {
            break;
        }
        digest.update(&buf[..size]);
    }
    Ok(format!("{BINDING}{:x}", digest.finalize()))
}

fn chosen(db: &Connection) -> Result<u64> {
    Ok(db.query_row("SELECT slot FROM chosen WHERE id=1", [], |r| r.get(0))?)
}

fn swap(base: &Path, from: u64, to: u64, reason: &str, expected_mark: Option<&str>) -> Result<()> {
    ensure!(from != to, "新旧版本不可指向同一数据集");
    let mut catalog = registry(base)?;
    ensure!(chosen(&catalog)? == from, "服务数据集已切换");
    let (mark, expected): (String, Vec<u8>) =
        catalog.query_row("SELECT reason,digest FROM copies WHERE slot=?", [to], |r| {
            Ok((r.get(0)?, r.get(1)?))
        })?;
    ensure!(expected_mark.is_none_or(|m| m == mark), "服务回退标记无效");
    let stop = Arc::new(AtomicBool::new(false));
    let target = dir(base, to)?;
    ensure!(
        copy_digest(&files(&target)?, None, &stop)?.sum == expected,
        "待启用的历史库已变化"
    );
    verify(&target, &stop)?;
    let original = dir(base, from)?;
    let set = files(&original)?;
    let seal = copy_digest(&set, None, &stop)?;
    let (a, z) = range(&read::open(&set[0])?)?.unwrap_or_default();
    let tx = catalog.transaction_with_behavior(rusqlite::TransactionBehavior::Immediate)?;
    ensure!(chosen(&tx)? == from, "切换前数据集已改变");
    ensure!(
        tx.execute(
            "DELETE FROM copies WHERE slot=? AND digest=? AND reason=?",
            params![to, expected, mark]
        )? == 1,
        "目标快照已变化"
    );
    tx.execute(
        "INSERT INTO copies VALUES(?,?,?,?,?,?,?)",
        params![from, now(), seal.size, a, z, reason, seal.sum],
    )?;
    tx.execute("UPDATE chosen SET slot=? WHERE id=1", [to])?;
    tx.commit()?;
    Ok(())
}

/// The old program must be paired with the *exact* set that it last used.
/// This also supports early binaries which know only the root layout.
/// Never infer a rollback target from a date, position in the list or PID.
pub struct Activation {
    base: PathBuf,
    prior: u64,
    next: u64,
    prior_binding: Option<String>,
}

impl Activation {
    pub fn prepare(base: &Path, rollback_program: Option<&Path>) -> Result<Option<Self>> {
        let active_dir = active(base)?;
        if !regular(&active_dir, "index.sqlite")?.try_exists()? {
            ensure!(rollback_program.is_none(), "没有配对的上版数据");
            return Ok(None);
        }
        let catalog = registry(base)?;
        let prior = chosen(&catalog)?;
        let (next, binding) = if let Some(program) = rollback_program {
            let marker = key(program)?;
            let mut stmt = catalog.prepare("SELECT slot FROM copies WHERE reason=?")?;
            let slots = stmt
                .query_map([&marker], |r| r.get::<_, u64>(0))?
                .collect::<rusqlite::Result<Vec<_>>>()?;
            ensure!(slots.len() == 1, "找不到唯一配对的上版服务快照");
            (slots[0], Some(marker))
        } else {
            let slot = checkpoint_upgrade(base, false)?.context("无法制作升级副本")?;
            (slot, None)
        };
        drop(catalog);
        let reason = if binding.is_some() {
            "版本回退"
        } else {
            "版本升级"
        };
        swap(base, prior, next, reason, binding.as_deref())?;
        Ok(Some(Self {
            base: base.to_owned(),
            prior,
            next,
            prior_binding: binding,
        }))
    }

    /// Invoke only after the new writer has proved a live commit and the
    /// installer has stored the previous executable in its protected slot.
    pub fn bind_previous(&self, program: &Path) -> Result<()> {
        let marker = key(program)?;
        let mut db = registry(&self.base)?;
        let tx = db.transaction_with_behavior(rusqlite::TransactionBehavior::Immediate)?;
        ensure!(chosen(&tx)? == self.next, "服务启动期间数据集变化");
        tx.execute(
            "UPDATE copies SET reason='历史版本' WHERE reason GLOB 'program-v1:*'",
            [],
        )?;
        ensure!(
            tx.execute(
                "UPDATE copies SET reason=? WHERE slot=?",
                params![marker, self.prior]
            )? == 1,
            "上版快照不存在"
        );
        tx.commit()?;
        Ok(())
    }

    /// After stopping a failed candidate, return to the untouched previous
    /// dataset. Keep the attempted writer's records as a separate snapshot.
    pub fn undo(self) -> Result<()> {
        let mark = self.prior_binding.as_deref().unwrap_or("未启用候选");
        swap(&self.base, self.next, self.prior, mark, None)?;
        Ok(())
    }
}
