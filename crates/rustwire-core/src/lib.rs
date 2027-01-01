//! Shared, serializable domain types. No Win32, SQL or UI dependencies.
mod events;
pub mod observation;
pub mod replication;
use anyhow::{Result, ensure};
pub use events::*;
use serde::{Deserialize, Serialize};
use std::{
    net::{IpAddr, SocketAddr},
    time::{SystemTime, UNIX_EPOCH},
};

#[derive(Serialize, Deserialize, Clone, Debug, Default)]
pub struct Filter {
    pub start: i64,
    pub end: i64,
    pub width: usize,
    pub app: Option<i64>,
    pub host: Option<Vec<u8>>,
    pub protocol: Option<i64>,
    pub port: Option<u16>,
    pub ascending: bool,
    pub hosts: bool,
    pub page: usize,
    pub sort: usize,
    pub search: String,
}

#[derive(Serialize, Deserialize, Clone, Debug, Default)]
pub struct Entry {
    pub name: String,
    pub detail: String,
    pub app: Option<i64>,
    pub host: Option<Vec<u8>>,
    pub rx: i64,
    pub tx: i64,
    /// Local query provenance. Never accepted from or sent to a service.
    #[serde(skip)]
    pub contributions: Vec<Contribution>,
}

impl Entry {
    /// Timestamp/source annotations are display-only, not endpoint names.
    pub fn matches_text(&self, lower: &str) -> bool {
        if lower.is_empty() || self.name.to_lowercase().contains(lower) {
            return true;
        }
        if self.host.is_none() {
            return self.app.is_some() && self.detail.to_lowercase().contains(lower);
        }
        self.detail.split(" / ").any(|part| {
            part.split_once(" · 系统 DNS ")
                .map_or(part, |(name, _)| name)
                .to_lowercase()
                .contains(lower)
        })
    }
}

#[derive(Clone, Debug)]
pub struct Contribution {
    /// None denotes the local recording; imported IDs are batch-local.
    pub batch: Option<String>,
    pub app: Option<i64>,
    pub host: Option<Vec<u8>>,
    pub rx: i64,
    pub tx: i64,
}
#[derive(Serialize, Deserialize, Clone, Copy, Debug, Default)]
pub struct Sample {
    pub time: i64,
    pub end: i64,
    // The line preserves the peak of each direction. Amounts permit exact
    // averages over observed time, excluding gaps hidden inside one pixel.
    pub rx: f64,
    pub tx: f64,
    pub bytes_in: i64,
    pub bytes_out: i64,
    pub observed: i64,
    pub intervals: u32,
}
#[derive(Serialize, Deserialize, Debug, Default, Clone)]
pub struct View {
    /// Local immutable ranking; only bounded pages cross IPC.
    #[serde(skip)]
    pub ranking: Option<std::sync::Arc<Vec<Entry>>>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub ticket: Option<u64>,
    pub bounds: (i64, i64),
    pub range: (i64, i64),
    pub covered: i64,
    pub max_step: i64,
    pub matches: usize,
    pub gaps: Vec<Gap>,
    pub rows: Vec<Entry>,
    #[serde(skip)]
    pub icons: Vec<(i64, u32, Vec<u8>)>,
    pub points: Vec<Sample>,
    pub more: bool,
    pub rx: i64,
    pub tx: i64,
}
impl View {
    pub fn paginate(&mut self, rows: Vec<Entry>, page: usize) {
        self.matches = rows.len();
        if rows.len() <= PAGE {
            self.rows = if page == 0 { rows } else { Vec::new() };
            self.more = false;
            self.ranking = None;
            return;
        }
        self.ranking = Some(std::sync::Arc::new(rows));
        self.select_page(page);
    }
    pub fn select_page(&mut self, page: usize) {
        if let Some(rows) = &self.ranking {
            let start = page.saturating_mul(PAGE).min(rows.len());
            let end = (start + PAGE).min(rows.len());
            self.rows = rows[start..end].to_vec();
            self.more = end < rows.len();
        }
    }
}
pub const PAGE: usize = 150;
pub const OVERVIEW_WIDTH: usize = 1040;

/// Half-open UTC interval and the measured seconds inside it. A partial
/// interval has no known placement of its missing seconds after rollup.
pub type CoverageRun = (i64, i64, i64);

#[derive(Serialize, Deserialize, Debug, Default)]
pub struct Overview {
    pub points: Vec<Sample>,
    pub runs: Vec<CoverageRun>,
}

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
pub struct Gap {
    pub start: i64,
    pub end: i64,
    pub reason: String,
}
/// All measurements in one row refer to the same completed batch.
/// Lock wait includes busy-handler sleeps and explicit lock backoff, not disk I/O.
#[derive(Clone, Copy, Debug, Default, Serialize, Deserialize)]
pub struct WriteSample {
    pub at: i64,
    pub ticks: usize,
    pub queue_ms: u64,
    pub batch_ms: u64,
    pub commit_ms: u64,
    pub lock_wait_ms: u64,
    pub commit_lock_ms: u64,
    pub retries: u64,
    pub commit_retries: u64,
    pub remaining: usize,
    pub saved: bool,
}

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
pub struct WriterStats {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub last: Option<WriteSample>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub slowest: Option<WriteSample>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub last_slow: Option<WriteSample>,
    #[serde(default)]
    pub slow_batches: u64,
    pub batch_max_ms: u64,
    pub commit_max_ms: u64,
    pub maintenance_max_ms: u64,
    pub busy_retries: u64,
    pub pending_max: usize,
}

impl WriterStats {
    pub fn record(&mut self, sample: WriteSample) {
        self.batch_max_ms = self.batch_max_ms.max(sample.batch_ms);
        self.commit_max_ms = self.commit_max_ms.max(sample.commit_ms);
        self.busy_retries = self.busy_retries.saturating_add(sample.retries);
        self.last = Some(sample);
        if self
            .slowest
            .is_none_or(|old| sample.batch_ms > old.batch_ms)
        {
            self.slowest = Some(sample);
        }
        if sample.batch_ms >= 1000 {
            self.last_slow = Some(sample);
            self.slow_batches = self.slow_batches.saturating_add(1);
        }
    }
}

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
pub struct Status {
    /// Session high-water marks, absent on older writers.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub writer: Option<Box<WriterStats>>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub sync_export: Option<u8>,
    pub at: i64,
    pub generation: u64,
    pub state: CaptureState,
    pub process_events: bool,
    pub interfaces: Vec<Interface>,
    pub totals: Bytes,
    /// None: pre-window service. False: no reliable live second yet.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub rates_valid: Option<bool>,
    pub loopback: Bytes,
    pub lost: u64,
    pub dropped: u64,
    /// Ticks abandoned by the writer (not ETW or inlet losses).
    #[serde(default)]
    pub unsaved: Option<u64>,
    pub store_error: bool,
    pub bounds: Option<(i64, i64)>,
    pub service_started: i64,
    pub stored_rows: u64,
    /// UTC timestamp of a tick committed by this running writer.
    #[serde(default)]
    pub committed_at: Option<i64>,
    #[serde(default)]
    pub pending: Option<usize>,
    #[serde(default)]
    pub dns_available: bool,
    pub version: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub recent_event: Option<i64>,
    #[serde(default)]
    pub detailed_overview: bool,
    #[serde(default)]
    pub maintenance: Option<Job>,
}
/// Requests never carry file paths, free-form expressions, or column names.
#[derive(Serialize, Deserialize, Debug)]
#[serde(deny_unknown_fields)]
pub enum Request {
    SyncIndex,
    SyncPage(replication::ReadPage),
    Status,
    Subscribe {
        after: u64,
    },
    History(Filter),
    HistoryPage {
        ticket: u64,
        page: usize,
    },
    Detail {
        filter: Filter,
        app: Option<i64>,
        host: Option<Vec<u8>>,
    },
    Coverage,
    Overview,
    Alerts {
        before: i64,
        kind: Option<Kind>,
    },
    Settings(Policy),
    Vault,
    Manage(Operation),
    CancelJob {
        job: u64,
    },
    Rates {
        after: usize,
        revision: u64,
    },
}
#[derive(Serialize, Deserialize, Debug)]
pub enum Reply {
    SyncIndex(replication::Index),
    SyncPage(replication::Page),
    Status(Status),
    History(View),
    Detail(Detail),
    Coverage(Vec<(i64, i64)>),
    Overview(Overview),
    Events(Feed),
    Settings(Policy),
    Vault(Vec<Backup>),
    Job(Job),
    Rates {
        at: i64,
        revision: u64,
        next: Option<usize>,
        rows: Vec<WireRate>,
    },
    Error(String),
}
impl Filter {
    pub fn validate(&self) -> Result<()> {
        ensure!(
            self.start >= 0
                && self.end >= 0
                && self.end <= 253402300800
                && (self.end == 0 || self.start < self.end),
            "时间范围无效"
        );
        ensure!(
            self.width > 0
                && self.width <= 8192
                && self.page <= 200000
                && self.sort <= 3
                && self.search.len() <= 1024,
            "请求过大"
        );
        ensure!(
            self.host.as_deref().is_none_or(|v| blob_ip(v).is_some()),
            "主机格式无效"
        );
        ensure!(
            self.protocol.is_none_or(|p| matches!(p, 6 | 17)),
            "仅支持 TCP、UDP"
        );
        Ok(())
    }
}
impl Request {
    pub fn validate(&self) -> Result<()> {
        match self {
            Self::SyncPage(page) => page.validate()?,
            Self::HistoryPage { ticket, page } => {
                ensure!(*ticket != 0 && *page <= 200000, "无效排行页")
            }
            Self::History(f) => f.validate()?,
            Self::Alerts { before, .. } => ensure!(*before >= 0, "事件游标无效"),
            Self::Settings(p) => p.validate()?,
            Self::Manage(op) => op.validate()?,
            Self::Rates { after, .. } => ensure!(*after <= 65536, "连接分页越界"),
            Self::Detail { filter, app, host } => {
                filter.validate()?;
                ensure!(
                    app.is_some() != host.is_some()
                        && host.as_deref().is_none_or(|v| blob_ip(v).is_some()),
                    "明细必须指定单个对象"
                )
            }
            _ => (),
        }
        Ok(())
    }
}
#[derive(Serialize, Deserialize, Debug, Default)]
pub struct Detail {
    pub first: i64,
    pub end: i64,
    pub peers: usize,
    pub endpoints: Vec<Port>,
}
#[derive(Serialize, Deserialize, Debug)]
pub struct Port {
    pub number: Option<i64>,
    pub protocol: Option<i64>,
    pub rx: i64,
    pub tx: i64,
}

pub fn now() -> i64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default()
        .as_secs() as i64
}

#[derive(Clone, Copy, Default, Debug, Hash, Eq, PartialEq, Serialize, Deserialize)]
pub struct Bytes {
    pub rx: u64,
    pub tx: u64,
}
impl Bytes {
    pub fn add(&mut self, b: Self) -> Result<()> {
        let rx = self
            .rx
            .checked_add(b.rx)
            .ok_or_else(|| anyhow::anyhow!("下载字节数溢出"))?;
        let tx = self
            .tx
            .checked_add(b.tx)
            .ok_or_else(|| anyhow::anyhow!("上传字节数溢出"))?;
        ensure!(
            rx <= i64::MAX as u64 && tx <= i64::MAX as u64,
            "字节数超出 SQLite 整数范围"
        );
        *self = Self { rx, tx };
        Ok(())
    }
    pub fn total(self) -> u64 {
        self.rx.saturating_add(self.tx)
    }
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Process {
    pub pid: u32,
    /// Instance identifier supplied by the source. Zero means unverified.
    pub created: u64,
    pub path: String,
}
impl Process {
    pub fn name(&self) -> &str {
        match self.path.rsplit(['\\', '/']).next() {
            Some(name) if !name.is_empty() => name,
            _ if self.pid == 4 => "System",
            _ => "未知应用",
        }
    }
    pub fn identity(&self) -> String {
        if self.path.is_empty() {
            return self.name().to_owned();
        }
        self.path.replace('/', "\\").to_lowercase()
    }
}

#[derive(Clone, Copy, Debug, Eq, Hash, PartialEq, Serialize, Deserialize)]
pub struct Endpoints {
    pub local: SocketAddr,
    pub remote: SocketAddr,
    pub protocol: u8,
}
impl Endpoints {
    pub fn loopback(&self) -> bool {
        self.remote.ip().to_canonical().is_loopback()
            || self.local.ip().to_canonical().is_loopback()
    }
}
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct WireRate {
    pub pid: u32,
    pub created: u64,
    pub endpoints: Endpoints,
    pub bytes: Bytes,
}
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Alias {
    pub ip: IpAddr,
    pub name: String,
    pub seen: i64,
}
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Flow {
    pub at: i64,
    pub app: Process,
    pub endpoints: Endpoints,
    pub bytes: Bytes,
}
#[derive(Clone, Debug, Default, Serialize, Deserialize)]
pub struct Interface {
    pub luid: u64,
    pub name: String,
    pub physical: bool,
    pub bytes: Bytes,
    pub valid: bool,
}
#[derive(Clone, Debug, Default, Serialize, Deserialize, Eq, PartialEq)]
pub enum CaptureState {
    Active,
    MissingPrivilege,
    SessionLimit,
    Failure(u32),
    #[default]
    Disconnected,
}
impl CaptureState {
    pub fn description(&self) -> String {
        match self {
            Self::Active => "采集中".into(),
            Self::MissingPrivilege => "需要服务权限".into(),
            Self::SessionLimit => "ETW 会话已满".into(),
            Self::Disconnected => "服务未连接".into(),
            Self::Failure(code) => format!("ETW 不可用（{code}）"),
        }
    }
}
#[derive(Clone, Debug, Default, Serialize, Deserialize)]
pub struct Tick {
    pub at: i64,
    pub state: CaptureState,
    pub flows: Vec<Flow>,
    pub aliases: Vec<Alias>,
    pub dns_available: bool,
    pub interfaces: Vec<Interface>,
    pub lost: u64,
    pub dropped: u64,
    /// Set only by the single writer on the next successful commit.
    #[serde(skip)]
    pub unsaved_from: Option<i64>,
    pub stalled: bool,
    /// Final, potentially incomplete second of an explicitly stopped trace.
    #[serde(skip)]
    pub partial_end: bool,
    /// Elapsed awake time for rate display only, not a storage multiplier.
    #[serde(skip)]
    pub adapter_interval_ms: Option<u64>,
    pub process_events: bool,
    pub loopback: Bytes,
}
impl Tick {
    pub fn total(&self) -> Result<Bytes> {
        let mut sum = Bytes::default();
        for f in &self.flows {
            sum.add(f.bytes)?
        }
        Ok(sum)
    }
}
pub fn ip_blob(ip: IpAddr) -> Vec<u8> {
    match ip {
        IpAddr::V4(v) => v.octets().to_vec(),
        IpAddr::V6(v) => v.octets().to_vec(),
    }
}
pub fn blob_ip(raw: &[u8]) -> Option<IpAddr> {
    match raw.len() {
        4 => Some(IpAddr::from(<[u8; 4]>::try_from(raw).ok()?)),
        16 => Some(IpAddr::from(<[u8; 16]>::try_from(raw).ok()?)),
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn checked_both_directions() {
        let mut a = Bytes {
            rx: 2,
            tx: i64::MAX as u64,
        };
        assert!(a.add(Bytes { rx: 33, tx: 1 }).is_err());
        assert_eq!(a.rx, 2);
    }
    #[test]
    fn address_families() {
        for s in ["203.0.113.1", "::1", "2001:db8::2"] {
            let ip = s.parse().unwrap();
            assert_eq!(blob_ip(&ip_blob(ip)), Some(ip))
        }
    }
}
