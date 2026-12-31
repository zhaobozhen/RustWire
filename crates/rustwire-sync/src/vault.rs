use crate::{model::*, transport::Store, *};
use anyhow::{Context, Result, ensure};
use rusqlite::{Connection, OptionalExtension, params};
use serde::{Deserialize, Serialize};
use std::{
    collections::{BTreeMap, HashMap},
    fs,
    sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
    },
};

#[derive(Serialize, Deserialize, Clone)]
struct Head {
    device: String,
    name: String,
    seq: u64,
    parent: String,
    created: i64,
    complete: bool,
    days: Vec<String>,
    // Newest first; authenticated together with parent and days. Old heads
    // without the optional field are still checked one link at a time.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    ancestors: Vec<String>,
}
const STRIDE: usize = 64;
impl Head {
    fn next_checkpoint(&self, hash: &str) -> Vec<String> {
        std::iter::once(hash.to_owned())
            .chain(self.ancestors.iter().take(STRIDE - 1).cloned())
            .collect()
    }
}

// Walk backwards to the accepted hash or genesis. Check every directory
// entry in a jump against the authenticated window, not only its ends.
fn verify_chain(
    device: &str,
    chain: &BTreeMap<u64, String>,
    anchor: u64,
    trusted: &str,
    mut read: impl FnMut(u64, &str) -> Result<Head>,
) -> Result<Option<(String, Head)>> {
    if let Some(hash) = chain.get(&anchor) {
        ensure!(hash == trusted, "历史分叉，保留缓存");
    }
    let Some((&tip, id)) = chain.last_key_value().filter(|(n, _)| **n > anchor) else {
        return Ok(None);
    };
    let mut at = tip;
    let mut latest = None;
    while at > anchor {
        let hash = chain.get(&at).context("发布尚未同步完整，等待重试")?;
        let head = read(at, hash)?;
        ensure!(
            head.device == device
                && head.seq == at
                && head.ancestors.len() <= STRIDE
                && (head.ancestors.len() as u64) < at,
            "版本链不连续"
        );
        let links = if head.ancestors.is_empty() {
            std::slice::from_ref(&head.parent)
        } else {
            ensure!(head.ancestors[0] == head.parent, "检查点与父版本不符");
            &head.ancestors
        };
        for link in links {
            at -= 1;
            if at == anchor {
                ensure!(link == trusted, "历史分叉，保留缓存");
                break;
            }
            ensure!(
                chain.get(&at).context("发布尚未同步完整，等待重试")? == link,
                "版本链不连续"
            );
        }
        if latest.is_none() {
            latest = Some(head);
        }
    }
    Ok(latest.map(|head| (id.clone(), head)))
}
#[derive(Clone)]
struct Version {
    hash: String,
    manifest: Arc<Commit>,
}
#[derive(Clone)]
pub struct Replica {
    pub(crate) profile: Arc<Profile>,
    pub(crate) manifest: Arc<Commit>,
    pub(crate) channel: u8,
    pub(crate) revision: String,
    pub(crate) pinned: Arc<AtomicBool>,
}
impl std::fmt::Debug for Replica {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("ReadOnlyReplica")
    }
}
impl Replica {
    pub fn name(&self) -> &str {
        &self.manifest.name
    }
    pub fn device(&self) -> &str {
        &self.manifest.device
    }
    pub fn channel(&self) -> u8 {
        self.channel
    }
    pub fn updated(&self) -> i64 {
        self.manifest.created
    }
    pub fn complete(&self) -> bool {
        self.manifest.complete
    }
    pub fn version(&self) -> &str {
        &self.revision
    }
    pub fn bytes(&self) -> u64 {
        self.segments().flat_map(|s| &s.packs).map(|p| p.size).sum()
    }
    pub(crate) fn segments(&self) -> impl Iterator<Item = &Segment> {
        self.manifest
            .segments
            .iter()
            .filter(|s| s.channel == self.channel && s.stats.rows > 0)
    }
    pub fn bounds(&self) -> (i64, i64) {
        let mut segments = self.segments();
        let first = segments.next().expect("nonempty replica");
        (
            first.stats.start,
            segments.last().unwrap_or(first).stats.end,
        )
    }
}

pub(crate) fn check(stop: &AtomicBool) -> Result<()> {
    ensure!(!stop.load(Ordering::Acquire), "同步已暂停");
    Ok(())
}
pub(crate) struct Cache(pub Connection);
impl Cache {
    fn open(p: &Profile) -> Result<Self> {
        transport::check_file(&p.local, true)?;
        let path = p.cache_file();
        if path.try_exists()? {
            transport::check_file(&path, false)?
        }
        let db = Connection::open(path)?;
        db.busy_timeout(std::time::Duration::from_secs(3))?;
        db.execute_batch(
            "PRAGMA trusted_schema=OFF; PRAGMA synchronous=FULL;
            CREATE TABLE IF NOT EXISTS objects(id TEXT PRIMARY KEY,body BLOB NOT NULL) STRICT;
            CREATE TABLE IF NOT EXISTS accepted(device TEXT PRIMARY KEY,body BLOB NOT NULL) STRICT;
            CREATE TABLE IF NOT EXISTS previous(device TEXT PRIMARY KEY,body BLOB NOT NULL) STRICT;
            CREATE TABLE IF NOT EXISTS pending(token TEXT PRIMARY KEY,id TEXT NOT NULL) STRICT;
            CREATE TABLE IF NOT EXISTS sent(id TEXT PRIMARY KEY) STRICT;",
        )?;
        Ok(Self(db))
    }
    fn get(&self, id: &str) -> Result<Option<Vec<u8>>> {
        Ok(self
            .0
            .query_row(
                "SELECT body FROM objects WHERE id=? AND length(body)<=?",
                params![id, MAX],
                |r| r.get(0),
            )
            .optional()?)
    }
    fn put(&self, id: &str, bytes: &[u8]) -> Result<()> {
        self.0.execute(
            "INSERT OR REPLACE INTO objects VALUES(?,?)",
            params![id, bytes],
        )?;
        Ok(())
    }
    fn load(&self, p: &Profile) -> Result<BTreeMap<String, Version>> {
        let mut q = self.0.prepare("SELECT device,body FROM accepted")?;
        let mut rows = q.query([])?;
        let mut heads = BTreeMap::new();
        while let Some(r) = rows.next()? {
            let id: String = r.get(0)?;
            let (hash, manifest): (String, Commit) = p.unseal("local", r.get_ref(1)?.as_blob()?)?;
            ensure!(manifest.device == id && valid_id(&hash), "缓存索引已损坏");
            manifest.validate()?;
            heads.insert(
                id,
                Version {
                    hash,
                    manifest: Arc::new(manifest),
                },
            );
        }
        Ok(heads)
    }
    fn accept(&self, p: &Profile, v: &Version) -> Result<()> {
        let body = p.seal("local", &(&v.hash, v.manifest.as_ref()))?;
        let tx = self.0.unchecked_transaction()?;
        for channel in 1..=3 {
            if !v
                .manifest
                .segments
                .iter()
                .any(|s| s.channel == channel && s.stats.rows > 0)
            {
                tx.execute(
                    "DELETE FROM previous WHERE device=?",
                    [format!("{}:{channel}", v.manifest.device)],
                )?;
            }
        }
        tx.execute(
            "INSERT OR REPLACE INTO accepted VALUES(?,?)",
            params![v.manifest.device, body],
        )?;
        tx.commit()?;
        Ok(())
    }
}

pub(crate) struct Session<'a> {
    pub p: &'a Profile,
    pub(crate) cache: Cache,
    store: Option<Store>,
    checkpoint: Vec<String>,
    pub stop: &'a AtomicBool,
}
impl<'a> Session<'a> {
    pub fn new(p: &'a Profile, stop: &'a AtomicBool) -> Result<Self> {
        check(stop)?;
        Ok(Self {
            p,
            cache: Cache::open(p)?,
            store: None,
            checkpoint: Vec::new(),
            stop,
        })
    }
    fn remote(&mut self) -> Result<&Store> {
        check(self.stop)?;
        ensure!(
            !self.p.paused && !self.p.disabled.load(Ordering::Acquire),
            "已暂停，仅可查看已下载的历史"
        );
        if self.store.is_none() {
            self.p.authorize()?;
            self.store = Some(self.p.open()?);
        }
        Ok(self.store.as_ref().unwrap())
    }
    pub fn fetch(&mut self, id: &str) -> Result<Vec<u8>> {
        check(self.stop)?;
        ensure!(valid_id(id), "对象标识无效");
        if let Some(data) = self.cache.get(id)?
            && digest(&data) == id
        {
            return Ok(data);
        }
        let data = self
            .remote()?
            .get(&format!("objects/{id}"))
            .map_err(|_| anyhow::anyhow!("此区间尚未下载或存储不可用"))?;
        ensure!(digest(&data) == id, "对象校验失败");
        check(self.stop)?;
        self.cache.put(id, &data)?;
        Ok(data)
    }
    // A cancelled or unacknowledged upload keeps exactly the same sealed
    // object. Only the local, keyed token indexes plaintext equivalence.
    fn upload<T: Serialize>(&mut self, kind: &str, data: &T) -> Result<(String, u64)> {
        check(self.stop)?;
        let token = self.p.token(&serde_json::to_vec(&(kind, data))?)?;
        let existing: Option<String> = self
            .cache
            .0
            .query_row("SELECT id FROM pending WHERE token=?", [&token], |r| {
                r.get(0)
            })
            .optional()?;
        let bytes = if let Some(id) = existing
            && let Some(bytes) = self.cache.get(&id)?
            && digest(&bytes) == id
        {
            bytes
        } else {
            let bytes = self.p.seal(kind, data)?;
            let id = digest(&bytes);
            self.cache.put(&id, &bytes)?;
            self.cache.0.execute(
                "INSERT OR REPLACE INTO pending VALUES(?,?)",
                params![token, id],
            )?;
            bytes
        };
        let hash = digest(&bytes);
        let key = format!("objects/{hash}");
        if !self.cache.0.query_row(
            "SELECT EXISTS(SELECT 1 FROM sent WHERE id=?)",
            [&hash],
            |r| r.get::<_, bool>(0),
        )? {
            self.remote()?.put(&key, &bytes)?;
            self.cache
                .0
                .execute("INSERT OR IGNORE INTO sent VALUES(?)", [&hash])?;
        }
        Ok((hash, bytes.len() as u64))
    }
    fn header(&mut self) -> Result<Vec<String>> {
        let bytes = self.remote()?.get(HEADER)?;
        let id: String = self.p.unseal("vault", &bytes)?;
        ensure!(id == self.p.vault, "同步库不匹配");
        self.remote()?.list()
    }
    fn refresh(&mut self) -> Result<BTreeMap<String, Version>> {
        let mut known = self.cache.load(self.p)?;
        let mut chains: BTreeMap<String, BTreeMap<u64, String>> = BTreeMap::new();
        for name in self.header()? {
            if !name.starts_with("c-") {
                continue;
            }
            let mut fields = name[2..].split('-');
            let Some(device) = fields.next() else {
                continue;
            };
            let Some(seq) = fields.next().and_then(|n| n.parse::<u64>().ok()) else {
                continue;
            };
            let Some(id) = fields.next() else { continue };
            ensure!(
                valid_id(device) && valid_id(id) && seq > 0 && fields.next().is_none(),
                "清单文件名冲突"
            );
            let old = chains
                .entry(device.to_owned())
                .or_default()
                .insert(seq, id.to_owned());
            ensure!(
                old.as_deref().is_none_or(|s| s == id),
                "同一设备存在分叉，已暂停发布"
            );
        }
        ensure!(chains.len() <= 256, "设备过多");
        for (device, chain) in chains {
            let (anchor, trusted) = known
                .get(&device)
                .map_or((0, ""), |v| (v.manifest.seq, v.hash.as_str()));
            let newest = verify_chain(&device, &chain, anchor, trusted, |next, id| {
                let bytes = self.remote()?.get(&format!("c-{device}-{next}-{id}"))?;
                ensure!(digest(&bytes) == id, "清单摘要不符");
                self.p.unseal("head", &bytes)
            })?;
            if let Some((hash, head)) = newest {
                if device == self.p.device {
                    self.checkpoint = head.next_checkpoint(&hash);
                }
                let seq = head.seq;
                let mut segments = Vec::new();
                for day in head.days {
                    let bytes = self.fetch(&day)?;
                    let (owner, mut chunk): (String, Vec<Segment>) =
                        self.p.unseal("day", &bytes)?;
                    ensure!(
                        owner == device && segments.len() + chunk.len() <= 500_000,
                        "日期索引无效"
                    );
                    segments.append(&mut chunk);
                }
                let manifest = Commit {
                    device: device.clone(),
                    name: head.name,
                    seq,
                    parent: head.parent,
                    created: head.created,
                    complete: head.complete,
                    segments,
                };
                manifest.validate()?;
                let version = Version {
                    hash,
                    manifest: Arc::new(manifest),
                };
                self.cache.accept(self.p, &version)?;
                known.insert(device, version);
            }
        }
        // A stale directory listing must never cause a writer to reuse a
        // sequence number or to publish over a missing head.
        if self.p.publish
            && self.checkpoint.is_empty()
            && let Some(v) = known.get(&self.p.device)
        {
            let name = format!("c-{}-{}-{}", self.p.device, v.manifest.seq, v.hash);
            let bytes = self.remote()?.get(&name)?;
            ensure!(digest(&bytes) == v.hash, "本机上次提交尚未就绪");
            let head: Head = self.p.unseal("head", &bytes)?;
            self.checkpoint = head.next_checkpoint(&v.hash);
        }
        Ok(known)
    }
}

pub struct Publisher<'a, 'b> {
    session: &'a mut Session<'b>,
    previous: HashMap<(u8, i64, String), Segment>,
    next: Vec<Segment>,
    published: Option<Version>,
}
impl Publisher<'_, '_> {
    pub fn remaining(&self, windows: usize) {
        self.session.p.remaining.store(windows, Ordering::Release);
    }
    pub fn had_source(&self, source: &str) -> Result<bool> {
        let token = self.session.p.token(source.as_bytes())?;
        Ok(self.previous.keys().any(|(_, _, id)| *id == token))
    }
    // Include withdrawn imports: they explicitly attest to a user removal.
    pub fn require_sources<'s>(&self, sources: impl IntoIterator<Item = &'s str>) -> Result<()> {
        let mut missing: std::collections::HashSet<_> =
            self.previous.keys().map(|(_, _, id)| id.as_str()).collect();
        for source in sources {
            missing.remove(self.session.p.token(source.as_bytes())?.as_str());
        }
        ensure!(missing.is_empty(), "原历史来源缺失，已保留上次同步");
        Ok(())
    }
    pub fn cancelled(&self) -> Result<()> {
        check(self.session.stop)
    }
    pub fn first(&self) -> bool {
        self.published.is_none()
    }
    pub fn range(
        &mut self,
        source: &str,
        channel: u8,
        from: i64,
        until: i64,
        revision: &str,
        read: impl FnOnce(
            &mut dyn FnMut(rustwire_core::replication::Record) -> Result<()>,
        ) -> Result<()>,
    ) -> Result<()> {
        self.cancelled()?;
        let alias = self.session.p.token(source.as_bytes())?;
        let rev = self.session.p.token(revision.as_bytes())?;
        let prior = self.previous.get(&(channel, from, alias.clone()));
        if let Some(old) = prior
            && old.until == until
            && old.revision == rev
        {
            self.next.push(old.clone());
            return Ok(());
        }
        let mut counter = Counter::default();
        let mut packs = Vec::new();
        let mut rows = Vec::new();
        let mut size = 0;
        let mut flush = |session: &mut Session<'_>, rows: &mut Vec<Flow>| -> Result<()> {
            if rows.is_empty() {
                return Ok(());
            }
            let content = digest(&serde_json::to_vec(&rows)?);
            if let Some(old) = prior.and_then(|s| s.packs.get(packs.len()))
                && old.content == content
            {
                packs.push(old.clone());
            } else {
                let (hash, size) =
                    session.upload("rows", &(&session.p.device, channel, from, rows.as_slice()))?;
                packs.push(Pack {
                    hash,
                    content,
                    size,
                    rows: rows.len(),
                });
            }
            rows.clear();
            Ok(())
        };
        let session = &mut self.session;
        read(&mut |raw| {
            check(session.stop)?;
            let flow = session.p.redact(source, raw)?;
            ensure!(flow.t >= from && flow.t < until, "记录越过来源边界");
            counter.append(&flow)?;
            size += serde_json::to_vec(&flow)?.len() + 1;
            rows.push(flow);
            if size >= 4 * 1024 * 1024 || rows.len() >= 50_000 {
                flush(session, &mut rows)?;
                size = 0;
            }
            Ok(())
        })?;
        flush(session, &mut rows)?;
        let stats = counter.finish();
        self.next.push(Segment {
            source: alias,
            channel,
            from,
            until,
            revision: rev,
            stats,
            packs,
        });
        Ok(())
    }
    pub fn commit(&mut self, complete: bool) -> Result<()> {
        self.cancelled()?;
        let p = self.session.p;
        ensure!(p.publish, "只读同步库");
        self.next.sort_by_key(|s| (s.channel, s.from));
        if let Some(old) = &self.published
            && old.manifest.segments == self.next
            && old.manifest.complete == complete
            && old.manifest.name == p.name
        {
            return Ok(());
        }
        let manifest = Commit {
            device: p.device.clone(),
            name: p.name.clone(),
            seq: self.published.as_ref().map_or(1, |v| v.manifest.seq + 1),
            parent: self
                .published
                .as_ref()
                .map(|v| v.hash.clone())
                .unwrap_or_default(),
            created: rustwire_core::now(),
            segments: self.next.clone(),
            complete,
        };
        manifest.validate()?;
        let mut days = Vec::new();
        for day in manifest
            .segments
            .chunk_by(|a, b| a.channel == b.channel && a.from / 86400 == b.from / 86400)
        {
            let (hash, _) = self.session.upload("day", &(&p.device, day))?;
            days.push(hash);
        }
        let head = Head {
            device: p.device.clone(),
            name: p.name.clone(),
            seq: manifest.seq,
            parent: manifest.parent.clone(),
            created: manifest.created,
            complete,
            days,
            ancestors: self.session.checkpoint.clone(),
        };
        let bytes = p.seal("head", &head)?;
        let v = Version {
            hash: digest(&bytes),
            manifest: Arc::new(manifest),
        };
        self.session.remote()?.put(&v.manifest.id(&bytes), &bytes)?;
        self.session.cache.accept(p, &v)?;
        self.session.checkpoint = head.next_checkpoint(&v.hash);
        self.published = Some(v);
        Ok(())
    }
}
impl Profile {
    pub(crate) fn cache_file(&self) -> PathBuf {
        self.local.join(format!("cache-{}.sqlite", self.vault))
    }
    pub(crate) fn lock(&self) -> Result<fs::File> {
        transport::check_file(&self.local, true)?;
        let path = self.local.join("publisher.lock");
        if path.try_exists()? {
            transport::check_file(&path, false)?;
        }
        let file = fs::OpenOptions::new()
            .write(true)
            .create(true)
            .truncate(false)
            .open(path)?;
        file.try_lock()
            .map_err(|_| anyhow::anyhow!("另一个窗口正在同步"))?;
        Ok(file)
    }
    pub fn cached(&self) -> Result<Vec<Replica>> {
        let p = Arc::new(self.clone());
        let mut replicas = Vec::new();
        for v in Cache::open(self)?.load(self)?.into_values() {
            for channel in 1..=3 {
                if v.manifest
                    .segments
                    .iter()
                    .any(|s| s.channel == channel && s.stats.rows > 0)
                {
                    replicas.push(Replica {
                        profile: p.clone(),
                        revision: v.hash.clone(),
                        pinned: Arc::default(),
                        manifest: v.manifest.clone(),
                        channel,
                    });
                }
            }
        }
        Ok(replicas)
    }
    pub fn sync(
        &self,
        stop: &AtomicBool,
        publish: impl FnOnce(&mut Publisher<'_, '_>) -> Result<()>,
    ) -> Result<Vec<Replica>> {
        let _lock = self.lock()?;
        self.authorize()?;
        let mut session = Session::new(self, stop)?;
        let mut heads = session.refresh()?;
        if self.publish {
            let published = heads.remove(&self.device);
            let previous = published
                .as_ref()
                .map(|v| {
                    v.manifest
                        .segments
                        .iter()
                        .map(|s| ((s.channel, s.from, s.source.clone()), s.clone()))
                        .collect()
                })
                .unwrap_or_default();
            let mut writer = Publisher {
                session: &mut session,
                previous,
                next: vec![],
                published,
            };
            publish(&mut writer)?;
        }
        self.cached()
    }
    pub fn set_publishing(&mut self, enabled: bool) -> Result<()> {
        if enabled && !self.publish {
            self.open()?.probe()?;
        }
        self.publish = enabled;
        Ok(())
    }
}

#[cfg(test)]
mod checkpoint_tests {
    use super::*;

    fn head(seq: u64, modern: bool) -> Head {
        let mut head = Head {
            device: "device".into(),
            name: "a".into(),
            seq,
            parent: if seq == 1 {
                String::new()
            } else {
                (seq - 1).to_string()
            },
            created: 1,
            complete: true,
            days: vec![],
            ancestors: vec![],
        };
        if modern {
            head.ancestors = (1..seq).rev().take(STRIDE).map(|n| n.to_string()).collect();
        }
        head
    }
    #[test]
    fn verified_windows_check_every_listed_id_and_keep_the_anchor() -> Result<()> {
        let mut names = (1..=35_040u64)
            .map(|n| (n, n.to_string()))
            .collect::<BTreeMap<_, _>>();
        let mut reads = 0;
        let (_, top) = verify_chain("device", &names, 0, "", |n, _| {
            reads += 1;
            Ok(head(n, true))
        })?
        .unwrap();
        assert_eq!(top.seq, 35040);
        assert_eq!(reads, 549);
        assert_eq!(top.next_checkpoint("35040"), head(35041, true).ancestors);
        names.remove(&35000);
        assert!(verify_chain("device", &names, 0, "", |n, _| Ok(head(n, true))).is_err());
        names.insert(35000, "fork".into());
        assert!(verify_chain("device", &names, 0, "", |n, _| Ok(head(n, true))).is_err());
        names.remove(&35000);
        assert!(verify_chain("device", &names, 35000, "fork", |n, _| Ok(head(n, true))).is_err());
        assert!(
            verify_chain("device", &names, 35000, "35000", |n, _| Ok(head(n, true)))?.is_some()
        );
        Ok(())
    }
    #[test]
    fn v1_heads_and_mixed_writers_keep_full_parent_checks() -> Result<()> {
        let names = (1..=9u64)
            .map(|n| (n, n.to_string()))
            .collect::<BTreeMap<_, _>>();
        let mut reads = 0;
        verify_chain("device", &names, 0, "", |n, _| {
            reads += 1;
            let bytes = serde_json::to_vec(&head(n, false))?;
            assert!(!String::from_utf8_lossy(&bytes).contains("ancestors"));
            Ok(serde_json::from_slice(&bytes)?)
        })?;
        assert_eq!(reads, 9);
        let corrupt = |n, _: &str| {
            let mut h = head(n, n == 9);
            h.ancestors.truncate(2);
            if n == 6 {
                h.parent = "wrong".into();
            }
            Ok(h)
        };
        assert!(verify_chain("device", &names, 0, "", corrupt).is_err());
        Ok(())
    }
}
