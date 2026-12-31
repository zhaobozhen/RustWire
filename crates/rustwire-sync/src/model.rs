use crate::{MAX, Profile, digest, valid_id};
use anyhow::{Context, Result, ensure};
use orion::aead;
use rustwire_core::replication::Record;
use serde::{Deserialize, Serialize};
use std::{
    io::{Read, Write},
    net::IpAddr,
};

// Only this allowlist is serialized, never an IPC Record, app path or icon.
#[derive(Serialize, Deserialize, Clone, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub(crate) struct Flow {
    pub t: i64,
    pub step: i64,
    pub observed: i64,
    pub elapsed_us: i64,
    pub partial: bool,
    pub app: Option<i64>,
    pub name: String,
    pub ip: Option<IpAddr>,
    pub port: Option<i64>,
    pub protocol: Option<i64>,
    pub rx: i64,
    pub tx: i64,
    pub names: Vec<(String, Option<i64>)>,
}
impl Flow {
    pub fn validate(&self) -> Result<()> {
        ensure!(
            (0..253402300800).contains(&self.t)
                && matches!(self.step, 1 | 2 | 30 | 600 | 3600)
                && (1..=self.step).contains(&self.observed)
                && (self.elapsed_us == 0 || (300_000..=1_750_000).contains(&self.elapsed_us))
                && self.rx >= 0
                && self.tx >= 0
                && (self.app.is_some() || (self.rx == 0 && self.tx == 0))
                && self.name.len() <= 512
                && !self.name.contains(['/', '\\', ':'])
                && !self.name.chars().any(char::is_control)
                && self.names.iter().all(|(n, _)| valid_domain(n)),
            "历史字段或时间桶无效"
        );
        Ok(())
    }
}
fn valid_domain(s: &str) -> bool {
    let d = s.strip_suffix('.').unwrap_or(s);
    d.len() <= 253
        && d.contains('.')
        && d.split('.').all(|p| {
            !p.is_empty()
                && p.len() <= 63
                && p.chars()
                    .all(|c| c.is_alphanumeric() || matches!(c, '-' | '_'))
        })
}

impl Profile {
    pub(crate) fn redact(&self, source: &str, row: Record) -> Result<Flow> {
        let win = row.path.replace('/', "\\");
        let identity = if source == "mac" && !row.path.is_empty() {
            format!("mac:{}", row.path)
        } else if win.as_bytes().get(1..3) == Some(b":\\") || win.starts_with("\\\\") {
            format!("win:{}", win.to_lowercase())
        } else {
            format!("{source}:{:?}", row.app)
        };
        // Device-local random secret is never exported. Matching Windows paths
        // from two sources retain one identity even after redaction.
        let app = if row.app.is_some() {
            let key = orion::auth::SecretKey::try_from(self.seed.as_slice())?;
            let tag = orion::auth::authenticate(&key, identity.as_bytes())?;
            Some(i64::from_le_bytes(
                tag.unprotected_as_ref::<[u8]>()[..8].try_into()?,
            ))
        } else {
            None
        };
        let title = if row.name.is_empty() {
            &row.path
        } else {
            &row.name
        };
        let name = title
            .rsplit(['/', '\\', ':'])
            .next()
            .unwrap_or_default()
            .trim();
        let name = if name.is_empty() || name.len() > 512 || name.chars().any(char::is_control) {
            "未知应用"
        } else {
            name
        };
        let flow = Flow {
            t: row.t,
            step: row.step,
            observed: row.observed,
            elapsed_us: row.elapsed_us,
            partial: row.partial,
            app,
            name: name.to_owned(),
            ip: row.host.map(|ip| ip.to_canonical()),
            port: row.port,
            protocol: row.protocol,
            rx: row.rx,
            tx: row.tx,
            names: row
                .aliases
                .into_iter()
                .filter(|(n, _)| valid_domain(n))
                .collect(),
        };
        flow.validate()?;
        Ok(flow)
    }
    pub(crate) fn seal<T: Serialize>(&self, kind: &str, data: &T) -> Result<Vec<u8>> {
        let mut z = flate2::write::GzEncoder::new(Vec::new(), flate2::Compression::fast());
        let raw = serde_json::to_vec(&(1u8, kind, &self.vault, data))?;
        ensure!(raw.len() <= MAX * 4, "清单超过安全上限");
        z.write_all(&raw)?;
        let bytes = aead::seal(
            &aead::SecretKey::try_from(self.key.as_slice())?,
            &z.finish()?,
        )?;
        ensure!(bytes.len() <= MAX, "加密对象过大");
        Ok(bytes)
    }
    pub(crate) fn unseal<T: serde::de::DeserializeOwned>(
        &self,
        kind: &str,
        data: &[u8],
    ) -> Result<T> {
        ensure!(data.len() <= MAX, "对象过大");
        let decrypted = aead::open(&aead::SecretKey::try_from(self.key.as_slice())?, data)
            .map_err(|_| anyhow::anyhow!("恢复密钥错误或密文损坏"))?;
        let mut raw = Vec::new();
        flate2::read::GzDecoder::new(decrypted.as_slice())
            .take((MAX * 4 + 1) as u64)
            .read_to_end(&mut raw)?;
        ensure!(raw.len() <= MAX * 4, "解压上限");
        let (version, k, id, v): (u8, String, String, T) = serde_json::from_slice(&raw)?;
        ensure!(
            version == 1
                && k == kind
                && valid_id(&id)
                && (self.vault == id || (kind == "vault" && self.vault.is_empty())),
            "库或同步格式不兼容"
        );
        Ok(v)
    }
}

#[derive(Serialize, Deserialize, Clone, PartialEq, Eq)]
pub(crate) struct Pack {
    pub hash: String,
    pub content: String,
    pub size: u64,
    pub rows: usize,
}
#[derive(Serialize, Deserialize, Clone, Default, PartialEq, Eq)]
pub(crate) struct Summary {
    pub rows: u64,
    pub rx: i64,
    pub tx: i64,
    pub observed: i64,
    pub start: i64,
    pub end: i64,
    pub runs: Vec<(i64, i64, i64)>,
    pub peak_rx: u64,
    pub peak_tx: u64,
}
#[derive(Default)]
pub(crate) struct Counter {
    pub stats: Summary,
    bucket: Option<(i64, i64, i64, i64)>,
    rx: i64,
    tx: i64,
}
pub(crate) fn add(a: &mut i64, b: i64) -> Result<()> {
    ensure!(b >= 0, "无效字节");
    *a = a.checked_add(b).context("字节溢出")?;
    Ok(())
}
impl Counter {
    fn peak(&mut self) {
        if let Some((_, _, n, us)) = self.bucket {
            let scale = if us > 0 {
                1e6 / us as f64
            } else {
                1. / n as f64
            };
            self.stats.peak_rx = self.stats.peak_rx.max((self.rx as f64 * scale) as u64);
            self.stats.peak_tx = self.stats.peak_tx.max((self.tx as f64 * scale) as u64);
        }
    }
    pub fn append(&mut self, row: &Flow) -> Result<()> {
        row.validate()?;
        let key = (row.t, row.step, row.observed, row.elapsed_us);
        if self.bucket != Some(key) {
            self.peak();
            ensure!(row.t >= self.stats.end, "历史时间桶重叠");
            if self.bucket.is_none() {
                self.stats.start = row.t;
            }
            self.stats.end = row.t + row.step;
            self.stats.observed += row.observed;
            if let Some((start, end, n)) = self.stats.runs.last_mut()
                && *end == row.t
                && *end - *start == *n
                && row.observed == row.step
            {
                *end += row.step;
                *n += row.observed;
            } else {
                self.stats
                    .runs
                    .push((row.t, row.t + row.step, row.observed));
            }
            self.bucket = Some(key);
            self.rx = 0;
            self.tx = 0;
        }
        self.stats.rows += 1;
        add(&mut self.rx, row.rx)?;
        add(&mut self.tx, row.tx)?;
        add(&mut self.stats.rx, row.rx)?;
        add(&mut self.stats.tx, row.tx)
    }
    pub fn finish(mut self) -> Summary {
        self.peak();
        self.stats
    }
}

#[derive(Serialize, Deserialize, Clone, PartialEq, Eq)]
pub(crate) struct Segment {
    pub source: String,
    pub channel: u8,
    pub from: i64,
    pub until: i64,
    pub revision: String,
    pub stats: Summary,
    pub packs: Vec<Pack>,
}
#[derive(Serialize, Deserialize, Clone)]
pub(crate) struct Commit {
    pub device: String,
    pub name: String,
    pub seq: u64,
    pub parent: String,
    pub created: i64,
    pub segments: Vec<Segment>,
    pub complete: bool,
}
impl Commit {
    pub fn validate(&self) -> Result<()> {
        ensure!(
            valid_id(&self.device)
                && self.seq > 0
                && self.seq < i64::MAX as u64
                && (if self.seq == 1 {
                    self.parent.is_empty()
                } else {
                    valid_id(&self.parent)
                })
                && valid_name(&self.name),
            "历史清单无效"
        );
        let mut ends = [0; 3];
        let mut totals = [0; 2];
        for seg in &self.segments {
            let s = &seg.stats;
            ensure!(
                (1..=3).contains(&seg.channel)
                    && seg.from >= 0
                    && seg.from < seg.until
                    && seg.until <= 253402300800
                    && seg.until - seg.from <= 86400
                    && seg.packs.iter().all(|p| valid_id(&p.hash)
                        && valid_id(&p.content)
                        && p.size <= MAX as u64
                        && p.rows <= 100_000)
                    && s.rows == seg.packs.iter().map(|p| p.rows as u64).sum::<u64>(),
                "历史段无效"
            );
            if s.rows == 0 {
                ensure!(*s == Summary::default() && seg.packs.is_empty(), "空段无效");
                continue;
            }
            let prev = &mut ends[seg.channel as usize - 1];
            ensure!(
                s.start >= *prev
                    && s.start >= seg.from
                    && s.end <= seg.until + 1
                    && s.start < s.end,
                "覆盖重叠"
            );
            *prev = s.end;
            let mut last = s.start;
            let mut count = 0;
            for &(a, z, n) in &s.runs {
                ensure!(
                    a >= last && a < z && z <= s.end && n > 0 && n <= z - a,
                    "覆盖时长异常"
                );
                last = z;
                count += n;
            }
            ensure!(
                count == s.observed && last == s.end && count > 0,
                "覆盖对账失败"
            );
            add(&mut totals[0], s.rx)?;
            add(&mut totals[1], s.tx)?;
        }
        Ok(())
    }
    pub fn id(&self, bytes: &[u8]) -> String {
        format!("c-{}-{}-{}", self.device, self.seq, digest(bytes))
    }
}
pub(crate) fn valid_name(name: &str) -> bool {
    !name.trim().is_empty()
        && name.chars().count() <= 32
        && !name.contains(['/', '\\', ':'])
        && !name.chars().any(char::is_control)
}
