use anyhow::{Context, Result};
use rustwire_collector::Collector;
use rustwire_core::{Reply, Request, Status, Tick, now};
use rustwire_storage::{Reader, Store};
#[cfg(feature = "qa-backend")]
pub mod fixture;
use std::{
    path::PathBuf,
    sync::{
        Arc, Condvar, Mutex,
        atomic::{AtomicBool, Ordering},
        mpsc::sync_channel,
    },
    thread,
    time::{Duration, Instant},
};

enum Command {
    Configure(
        rustwire_core::Policy,
        Instant,
        std::sync::mpsc::SyncSender<bool>,
    ),
    Manage(rustwire_core::Operation),
}
// A revision lives only as long as this writer. After restart or restore
// readers recheck every range, rather than trusting a stale disk watermark.
struct Revisions {
    index: rustwire_core::replication::Index,
    serial: u64,
    busy: bool,
    last_roll: Option<i64>,
}
impl Revisions {
    fn reset(&mut self) {
        self.index.epoch = self.index.epoch.wrapping_add(1);
        self.index.revisions.clear();
        self.last_roll = None;
    }
    fn mark(&mut self, at: i64) {
        if self.index.revisions.len() >= 32000 {
            self.reset();
        }
        self.serial += 1;
        self.index.revisions.insert(at / 60, self.serial);
    }
    fn roll(&mut self, at: i64) {
        if let Some(last) = self.last_roll
            && (0..=7200).contains(&(at - last))
        {
            for days in [1, 7, 90] {
                for hour in last / 3600 - 1..=at / 3600 {
                    self.mark(hour * 3600 - days * 86400);
                }
            }
        } else {
            self.reset();
        }
        self.last_roll = Some(at);
    }
}
mod rates;
use rates::Window;

pub struct Shared {
    revisions: Mutex<Revisions>,
    pages: Mutex<std::collections::VecDeque<(Instant, rustwire_core::View)>>,
    next: Mutex<Option<Command>>,
    cancel: Arc<AtomicBool>,
    status: Mutex<Status>,
    window: Mutex<Window>,
    rates: Mutex<Option<Vec<rustwire_core::WireRate>>>,
    wake: Condvar,
    root: PathBuf,
}
impl Shared {
    pub fn new(root: PathBuf) -> Self {
        Self {
            root,
            revisions: Mutex::new(Revisions {
                index: rustwire_core::replication::Index {
                    epoch: std::time::SystemTime::now()
                        .duration_since(std::time::UNIX_EPOCH)
                        .unwrap_or_default()
                        .as_nanos() as u64,
                    ..Default::default()
                },
                serial: 0,
                busy: false,
                last_roll: None,
            }),
            pages: Default::default(),
            window: Default::default(),
            rates: Default::default(),
            next: Default::default(),
            cancel: Default::default(),
            status: Mutex::new(Status {
                sync_export: Some(1),
                version: env!("CARGO_PKG_VERSION").into(),
                service_started: now(),
                unsaved: Some(0),
                recent_event: Some(0),
                detailed_overview: true,
                pending: Some(0),
                rates_valid: Some(false),
                writer: Some(Default::default()),
                ..Default::default()
            }),
            wake: Condvar::new(),
        }
    }
    fn handle(&self, q: Request) -> Result<Reply> {
        q.validate()?;
        match q {
            Request::SyncIndex => {
                let mut index = {
                    let state = self.revisions.lock().unwrap_or_else(|p| p.into_inner());
                    anyhow::ensure!(!state.busy, "正在整理历史");
                    state.index.clone()
                };
                index.bounds = Reader::open(&self.root)?.bounds()?;
                Ok(Reply::SyncIndex(index))
            }
            Request::SyncPage(page) => {
                let check = || -> Result<()> {
                    let state = self.revisions.lock().unwrap_or_else(|p| p.into_inner());
                    anyhow::ensure!(
                        !state.busy
                            && page.epoch == state.index.epoch
                            && page.revision == state.index.revision(page.start, page.end),
                        "历史已变化"
                    );
                    Ok(())
                };
                check()?;
                let data = Reader::open(&self.root)?.export_page(&page)?;
                check()?;
                Ok(Reply::SyncPage(data))
            }
            Request::Status | Request::Subscribe { .. } => {
                let mut data = self.status.lock().unwrap_or_else(|p| p.into_inner());
                if let Request::Subscribe { after } = q {
                    data = self
                        .wake
                        .wait_timeout_while(data, Duration::from_millis(1500), |s| {
                            s.generation == after
                        })
                        .unwrap_or_else(|e| e.into_inner())
                        .0;
                }
                Ok(Reply::Status(data.clone()))
            }
            Request::Rates { after, revision } => {
                let s = self.status.lock().unwrap_or_else(|e| e.into_inner());
                anyhow::ensure!(revision == 0 || s.generation == revision, "连接快照已过期");
                anyhow::ensure!(s.rates_valid != Some(false), "速率暂不可用");
                let all = self.rates.lock().unwrap_or_else(|e| e.into_inner());
                let all = all.as_ref().context("连接速率明细超出容量")?;
                anyhow::ensure!(after <= all.len(), "分页越界");
                let end = (after + 512).min(all.len());
                Ok(Reply::Rates {
                    at: s.at,
                    revision: s.generation,
                    next: (end < all.len()).then_some(end),
                    rows: all[after..end].to_vec(),
                })
            }
            Request::Alerts { before, kind } => Ok(Reply::Events(
                Reader::open(&self.root)?.alerts(before, kind, now())?,
            )),
            Request::Vault => Ok(Reply::Vault(rustwire_storage::backups(&self.root)?)),
            Request::Manage(op) => {
                let mut s = self.status.lock().unwrap_or_else(|p| p.into_inner());
                let mut pending = self.next.lock().unwrap_or_else(|p| p.into_inner());
                if pending.is_some() || s.maintenance.as_ref().is_some_and(|j| !j.finished) {
                    return Ok(Reply::Error("已有维护任务正在运行".into()));
                }
                self.cancel.store(false, Ordering::Release);
                let job = rustwire_core::Job::begin(
                    std::time::SystemTime::now()
                        .duration_since(std::time::UNIX_EPOCH)?
                        .as_micros() as u64,
                    op,
                );
                s.maintenance = Some(job.clone());
                *pending = Some(Command::Manage(op));
                Ok(Reply::Job(job))
            }
            Request::CancelJob { job } => {
                let s = self.status.lock().unwrap_or_else(|p| p.into_inner());
                let current = s.maintenance.as_ref().context("任务不存在")?;
                anyhow::ensure!(
                    current.id == job && !current.finished && current.percent < 95,
                    "任务已完成"
                );
                self.cancel.store(true, Ordering::Release);
                Ok(Reply::Job(current.clone()))
            }
            Request::Settings(policy) => {
                let (send, recv) = sync_channel(1);
                {
                    let s = self.status.lock().unwrap_or_else(|p| p.into_inner());
                    let mut pending = self.next.lock().unwrap_or_else(|p| p.into_inner());
                    if pending.is_some() || s.maintenance.as_ref().is_some_and(|j| !j.finished) {
                        return Ok(Reply::Error("请等待正在进行的数据操作完成".into()));
                    }
                    // Do not apply an abandoned change after the UI has timed out.
                    *pending = Some(Command::Configure(
                        policy.clone(),
                        Instant::now() + Duration::from_secs(3),
                        send,
                    ));
                }
                anyhow::ensure!(recv.recv_timeout(Duration::from_secs(6))?, "设置未保存");
                Ok(Reply::Settings(policy))
            }
            Request::History(f) => {
                let epoch = self
                    .revisions
                    .lock()
                    .unwrap_or_else(|e| e.into_inner())
                    .index
                    .epoch;
                let mut view = Reader::open(&self.root)?.query(&f)?;
                if let Some(all) = &view.ranking
                    && all
                        .iter()
                        .map(|r| {
                            std::mem::size_of_val(r)
                                + r.name.capacity()
                                + r.detail.capacity()
                                + r.host.as_ref().map_or(0, Vec::capacity)
                        })
                        .sum::<usize>()
                        <= 64 * 1024 * 1024
                {
                    let rev = self.revisions.lock().unwrap_or_else(|e| e.into_inner());
                    anyhow::ensure!(epoch == rev.index.epoch, "历史已变化");
                    static SERIAL: std::sync::atomic::AtomicU64 =
                        std::sync::atomic::AtomicU64::new(1);
                    view.ticket = Some(
                        epoch
                            .wrapping_add(SERIAL.fetch_add(1, Ordering::Relaxed))
                            .max(1),
                    );
                    let mut pages = self.pages.lock().unwrap_or_else(|e| e.into_inner());
                    let mut snapshot = view.clone();
                    // Navigation keeps the existing curve; never resend it per page.
                    snapshot.points = Vec::new();
                    snapshot.gaps = Vec::new();
                    snapshot.rows = Vec::new();
                    pages.push_front((Instant::now(), snapshot));
                    pages.truncate(2);
                }
                Ok(Reply::History(view))
            }
            Request::HistoryPage { ticket, page } => {
                let mut pages = self.pages.lock().unwrap_or_else(|e| e.into_inner());
                pages.retain(|(at, _)| at.elapsed() < Duration::from_secs(90));
                let (at, cached) = pages
                    .iter_mut()
                    .find(|(_, v)| v.ticket == Some(ticket))
                    .context("排行已过期")?;
                *at = Instant::now();
                let mut view = cached.clone();
                view.select_page(page);
                Ok(Reply::History(view))
            }
            Request::Coverage => Ok(Reply::Coverage(Reader::open(&self.root)?.coverage()?)),
            Request::Overview => Ok(Reply::Overview(Reader::open(&self.root)?.overview()?)),
            Request::Detail { filter, app, host } => Ok(Reply::Detail(
                Reader::open(&self.root)?.detail(&filter, app, host)?,
            )),
        }
    }
    pub fn reply(&self, q: Request) -> Reply {
        self.handle(q).unwrap_or_else(|_| {
            Reply::Error("服务查询未完成，请核对范围或缩短时间后重试".to_owned())
        })
    }
    fn commands(&self, store: &mut Store) {
        let command = self.next.lock().unwrap_or_else(|p| p.into_inner()).take();
        match command {
            Some(Command::Configure(p, deadline, sender)) => {
                let _ = sender.send(Instant::now() < deadline && store.configure(&p).is_ok());
            }
            Some(Command::Manage(op)) => {
                self.revisions
                    .lock()
                    .unwrap_or_else(|p| p.into_inner())
                    .busy = true;
                let result = store.maintain(op, &self.cancel, |n| {
                    let mut s = self.status.lock().unwrap_or_else(|p| p.into_inner());
                    if let Some(j) = s.maintenance.as_mut() {
                        j.percent = n;
                        j.message = if n < 75 {
                            "校验和复制数据"
                        } else {
                            "正在提交"
                        }
                        .into();
                    }
                });
                {
                    let mut state = self.revisions.lock().unwrap_or_else(|p| p.into_inner());
                    state.reset();
                    self.pages.lock().unwrap_or_else(|e| e.into_inner()).clear();
                    state.busy = false;
                }
                let mut s = self.status.lock().unwrap_or_else(|p| p.into_inner());
                if let Some(j) = s.maintenance.as_mut() {
                    j.finished = true;
                    j.success = result.is_ok();
                    if j.success {
                        j.percent = 100;
                    }
                    j.message = if j.success {
                        format!("{}完成", op.name())
                    } else if self.cancel.load(Ordering::Relaxed) {
                        "任务已取消".into()
                    } else {
                        "操作未完成，请检查可用空间、完整性或备份数量（上限 12）".into()
                    }
                }
                s.bounds = store.bounds().unwrap_or_default();
            }
            None => (),
        }
    }
    fn observe(&self, tick: &Tick, pending: usize) {
        let sample = self
            .window
            .lock()
            .unwrap_or_else(|p| p.into_inner())
            .advance(tick);
        let valid = sample.is_some();
        let frame = sample.unwrap_or_default();
        let mut s = self.status.lock().unwrap_or_else(|p| p.into_inner());
        s.generation = s.generation.wrapping_add(1);
        s.at = tick.at;
        s.state = tick.state.clone();
        s.process_events = tick.process_events;
        s.dns_available = tick.dns_available;
        *self.rates.lock().unwrap_or_else(|e| e.into_inner()) = frame.rows;
        s.rates_valid = Some(valid);
        s.interfaces = tick.interfaces.clone();
        if let Some(dt) = tick.adapter_interval_ms {
            rustwire_collector::AdapterMonitor::display_rates(
                &mut s.interfaces,
                Some(Duration::from_millis(dt)),
            );
        }
        s.totals = frame.total;
        s.loopback = tick.loopback;
        s.lost = s.lost.saturating_add(tick.lost);
        s.pending = Some(pending);
        if let Some(stats) = &mut s.writer {
            stats.pending_max = stats.pending_max.max(pending);
        }
        self.wake.notify_all();
    }
    fn saved(&self, store: &Store, result: bool) {
        let recent = store.last_event();
        let bounds = store.bounds();
        let mut s = self.status.lock().unwrap_or_else(|p| p.into_inner());
        s.store_error = !result || recent.is_err() || bounds.is_err();
        s.stored_rows = store.count();
        if let Ok(id) = recent {
            s.recent_event = Some(id);
        }
        if let Ok(bounds) = bounds {
            s.bounds = bounds
        }
        self.wake.notify_all();
    }
}

struct Writer {
    store: Store,
    next_roll: Instant,
    failed_from: Option<i64>,
}
impl Writer {
    fn new(store: Store) -> Self {
        Self {
            store,
            next_roll: Instant::now(),
            failed_from: None,
        }
    }
    fn flush(&mut self, shared: &Shared, mut batch: Vec<crate::queue::Queued>) {
        let Some(first) = batch.first_mut() else {
            return;
        };
        first.tick.unsaved_from = self.failed_from;
        let start = first.tick.at;
        let queue_ms = first.enqueued.elapsed().as_millis() as u64;
        let at = batch.last().unwrap().tick.at;
        let ticks = batch.iter().map(|entry| &entry.tick).collect::<Vec<_>>();
        shared
            .revisions
            .lock()
            .unwrap_or_else(|p| p.into_inner())
            .busy = true;
        let start_batch = Instant::now();
        let saved = self.store.batch(&ticks).is_ok();
        let elapsed = start_batch.elapsed().as_millis() as u64;
        let timing = self.store.batch_timing();
        let remaining = batch[0].behind(batch.len());
        let tail = ticks.iter().any(|tick| tick.partial_end);
        let sample = rustwire_core::WriteSample {
            at,
            ticks: batch.len(),
            queue_ms,
            batch_ms: elapsed,
            commit_ms: timing.commit.as_millis() as u64,
            lock_wait_ms: timing.lock_wait.as_millis() as u64,
            commit_lock_ms: timing.commit_lock_wait.as_millis() as u64,
            retries: timing.retries,
            commit_retries: timing.commit_retries,
            remaining,
            saved,
        };
        {
            let mut state = shared.revisions.lock().unwrap_or_else(|p| p.into_inner());
            for tick in &ticks {
                state.mark(tick.at);
                for flow in &tick.flows {
                    if flow.at / 60 != tick.at / 60 {
                        state.mark(flow.at)
                    }
                }
                for alias in &tick.aliases {
                    state.mark(alias.seen);
                    state.mark(alias.seen.saturating_add(300));
                }
            }
            state.busy = false;
        }
        {
            let mut status = shared.status.lock().unwrap_or_else(|e| e.into_inner());
            if let Some(stats) = &mut status.writer {
                stats.record(sample);
            }
            if saved {
                self.failed_from = None;
                status.committed_at = Some(at);
            } else {
                self.failed_from.get_or_insert(start);
                status.unsaved = Some(
                    status
                        .unsaved
                        .unwrap_or_default()
                        .saturating_add(batch.len() as u64),
                );
            }
        }
        drop(batch);
        let mut maintenance = true;
        // The last observer sample can be stale after a slow COMMIT. Defer
        // optional rollup if more writes arrived or this is the final tail.
        if saved && remaining == 0 && !tail && Instant::now() >= self.next_roll {
            shared
                .revisions
                .lock()
                .unwrap_or_else(|p| p.into_inner())
                .busy = true;
            let start_roll = Instant::now();
            maintenance = self.store.compact(at).is_ok();
            let elapsed = start_roll.elapsed().as_millis() as u64;
            if let Some(stats) = &mut shared
                .status
                .lock()
                .unwrap_or_else(|e| e.into_inner())
                .writer
            {
                stats.maintenance_max_ms = stats.maintenance_max_ms.max(elapsed);
            }
            {
                let mut state = shared.revisions.lock().unwrap_or_else(|p| p.into_inner());
                if maintenance {
                    state.roll(at)
                } else {
                    state.reset()
                }
                state.busy = false;
            }
            self.next_roll =
                Instant::now() + Duration::from_secs(if maintenance { 3600 } else { 60 });
        }
        shared.saved(&self.store, saved && maintenance);
        shared.commands(&mut self.store);
    }
}

/// All disk work runs here, never on an ETW callback or the SCM control thread.
pub fn run(shared: Arc<Shared>, stop: &AtomicBool, ready: impl FnOnce()) -> Result<()> {
    let store = Store::open(&shared.root)?;
    let mut collector = Collector::start();
    {
        let mut s = shared.status.lock().unwrap_or_else(|p| p.into_inner());
        s.state = collector.state().clone();
        s.bounds = store.bounds()?;
        s.stored_rows = store.count();
    }
    let (mut send, recv) = crate::queue::channel();
    let live = shared.clone();
    let cancel = shared.cancel.clone();
    let worker = thread::Builder::new()
        .name("rustwire-writer".into())
        .spawn(move || {
            let mut writer = Writer::new(store);
            while let Ok(first) = recv.recv() {
                let batch = std::iter::once(first)
                    .chain(recv.try_iter().take(15))
                    .collect();
                writer.flush(&shared, batch);
            }
            writer.failed_from.is_none()
        })?;
    ready();
    let mut due = Instant::now() + Duration::from_secs(1);
    while !stop.load(Ordering::Acquire) {
        thread::sleep(due.saturating_duration_since(Instant::now()));
        let tick = collector.sample();
        live.observe(&tick, send.pending());
        match send.push(tick) {
            crate::queue::Submitted::Accepted => (),
            crate::queue::Submitted::Dropped => {
                let mut s = live.status.lock().unwrap_or_else(|e| e.into_inner());
                s.dropped = s.dropped.saturating_add(1);
            }
            crate::queue::Submitted::Disconnected => break,
        }
        due += Duration::from_secs(1);
        if due < Instant::now() {
            due = Instant::now() + Duration::from_secs(1)
        }
    }
    cancel.store(true, Ordering::Release);
    let submitted = send.finish(collector.finish());
    let committed = worker.join().ok().context("后台写入线程停止")?;
    anyhow::ensure!(submitted && committed, "停止前最后一批记录未保存");
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use rustwire_core::{Bytes, CaptureState, Endpoints, Filter, Flow, Operation, Policy, Process};
    #[test]
    fn ninety_queued_seconds_survive_a_paused_consumer() {
        let tmp = tempfile::tempdir().unwrap();
        let shared = Shared::new(tmp.path().to_owned());
        let mut writer = Writer::new(Store::open(tmp.path()).unwrap());
        let (mut send, recv) = crate::queue::channel();
        let start = 1_704_067_155;
        let mut expected = Bytes::default();
        for at in start..start + 90 {
            let mut tick = Tick {
                at,
                state: CaptureState::Active,
                ..Default::default()
            };
            for i in 0..32u32 {
                let bytes = Bytes {
                    rx: 512 + u64::from(i),
                    tx: 33,
                };
                expected.add(bytes).unwrap();
                tick.flows.push(Flow {
                    at,
                    bytes,
                    app: Process {
                        pid: 100 + i,
                        created: 10000,
                        path: format!("app-{i}.exe"),
                    },
                    endpoints: Endpoints {
                        protocol: 6,
                        local: "192.0.2.8:52001".parse().unwrap(),
                        remote: "203.0.113.9:443".parse().unwrap(),
                    },
                });
            }
            shared.observe(&tick, send.pending());
            assert!(matches!(send.push(tick), crate::queue::Submitted::Accepted));
        }
        assert_eq!(send.pending(), 90);
        while send.pending() > 0 {
            writer.flush(&shared, recv.try_iter().take(16).collect());
        }
        let view = Reader::open(tmp.path())
            .unwrap()
            .query(&Filter {
                width: 90,
                ..Default::default()
            })
            .unwrap();
        assert_eq!((view.rx as u64, view.tx as u64), (expected.rx, expected.tx));
        assert_eq!((view.matches, view.covered, view.gaps.len()), (32, 90, 0));
        assert!(matches!(shared.reply(Request::Status),Reply::Status(s)
            if s.unsaved==Some(0)&&s.stored_rows==2880&&s.committed_at==Some(start+89)&&!s.store_error));
    }

    #[test]
    fn maintenance_uses_the_queue_at_commit_not_last_tick_and_tracks_one_batch() {
        let tmp = tempfile::tempdir().unwrap();
        let shared = Shared::new(tmp.path().to_owned());
        let mut writer = Writer::new(Store::open(tmp.path()).unwrap());
        let (mut send, recv) = crate::queue::channel();
        let at = 1_704_067_200;
        for offset in 0..3 {
            let t = Tick {
                at: at + offset,
                state: CaptureState::Active,
                ..Tick::default()
            };
            assert!(matches!(send.push(t), crate::queue::Submitted::Accepted));
        }
        // No observe call: cached pending=0, but the third sample is queued.
        let due = writer.next_roll;
        writer.flush(&shared, recv.try_iter().take(2).collect());
        assert_eq!(writer.next_roll, due);
        let Reply::Status(s) = shared.reply(Request::Status) else {
            panic!()
        };
        let stats = s.writer.unwrap();
        let last = stats.last.unwrap();
        assert_eq!(
            (last.at, last.ticks, last.remaining, last.saved),
            (at + 1, 2, 1, true)
        );
        assert_eq!(stats.slowest.unwrap().at, at + 1);
        assert!(last.commit_ms <= last.batch_ms && last.commit_lock_ms <= last.commit_ms);
        // A cancelled maintenance job must not permanently suppress rollups.
        shared.cancel.store(true, Ordering::Release);
        writer.flush(&shared, recv.try_iter().collect());
        assert!(writer.next_roll > due);
        let Reply::Status(s) = shared.reply(Request::Status) else {
            panic!()
        };
        assert_eq!(s.committed_at, Some(at + 2));
        let stats = s.writer.unwrap();
        assert_eq!(stats.last.unwrap().remaining, 0);
        assert_eq!(stats.slowest.unwrap().batch_ms, stats.batch_max_ms);
        assert_eq!(send.pending(), 0);
    }

    #[test]
    fn failed_write_is_counted_and_marked_without_losing_the_recovery_second() {
        let tmp = tempfile::tempdir().unwrap();
        let shared = Shared::new(tmp.path().to_owned());
        let mut writer = Writer::new(Store::open(tmp.path()).unwrap());
        let (mut send, recv) = crate::queue::channel();
        let t = 1_704_067_200;
        let sample = |at| Tick {
            at,
            state: CaptureState::Active,
            ..Default::default()
        };
        send.push(sample(t));
        writer.flush(&shared, recv.try_iter().collect());
        send.push(sample(t + 1));
        let mut invalid = sample(t + 2);
        invalid.flows.push(Flow {
            at: t + 2,
            endpoints: Endpoints {
                protocol: 6,
                remote: "203.0.113.1:80".parse().unwrap(),
                local: "192.0.2.1:5000".parse().unwrap(),
            },
            bytes: Bytes {
                rx: u64::MAX,
                tx: 0,
            },
            app: Process {
                pid: 42,
                created: 10,
                path: "bad.exe".into(),
            },
        });
        send.push(invalid);
        writer.flush(&shared, recv.try_iter().collect());
        assert!(
            matches!(shared.reply(Request::Status),Reply::Status(s) if s.store_error&&s.unsaved==Some(2)&&s.dropped==0&&s.lost==0)
        );
        let Reply::Status(status) = shared.reply(Request::Status) else {
            panic!()
        };
        let failed = status.writer.unwrap().last.unwrap();
        assert!(!failed.saved);
        assert_eq!((failed.ticks, failed.at), (2, t + 2));
        send.push(sample(t + 3));
        writer.flush(&shared, recv.try_iter().collect());
        assert!(
            matches!(shared.reply(Request::Status),Reply::Status(s) if !s.store_error&&s.unsaved==Some(2))
        );
        let view = Reader::open(tmp.path())
            .unwrap()
            .query(&Filter {
                width: 4,
                ..Default::default()
            })
            .unwrap();
        assert_eq!(view.covered, 2);
        assert_eq!(view.gaps.len(), 1);
        let gap = &view.gaps[0];
        assert_eq!(
            (gap.start, gap.end, gap.reason.as_str()),
            (t + 1, t + 3, "存储写入失败")
        );
        assert_eq!(send.pending(), 0);
    }

    #[test]
    fn interface_jitter_does_not_change_durable_bytes() {
        let shared = Shared::new(PathBuf::new());
        let t = Tick {
            at: 10,
            adapter_interval_ms: Some(1500),
            state: CaptureState::Active,
            interfaces: vec![rustwire_core::Interface {
                valid: true,
                bytes: Bytes { rx: 150, tx: 30 },
                ..Default::default()
            }],
            ..Default::default()
        };
        shared.observe(&t, 3);
        let Reply::Status(s) = shared.reply(Request::Status) else {
            panic!()
        };
        assert_eq!(s.interfaces[0].bytes, Bytes { rx: 100, tx: 20 });
        assert_eq!(s.writer.unwrap().pending_max, 3);
        assert_eq!(t.interfaces[0].bytes, Bytes { rx: 150, tx: 30 });
        assert_eq!(s.rates_valid, Some(false));
    }
    #[test]
    fn stopped_trace_tail_is_persisted_after_the_queue_only_once() {
        let tmp = tempfile::tempdir().unwrap();
        let shared = Shared::new(tmp.path().to_owned());
        let mut writer = Writer::new(Store::open(tmp.path()).unwrap());
        let (mut send, recv) = crate::queue::channel();
        let at = 1_704_067_200;
        let mut t = Tick {
            at,
            state: CaptureState::Active,
            flows: vec![Flow {
                at,
                bytes: Bytes { rx: 50, tx: 0 },
                app: Process::default(),
                endpoints: Endpoints {
                    protocol: 6,
                    local: "192.0.2.2:5000".parse().unwrap(),
                    remote: "203.0.113.2:80".parse().unwrap(),
                },
            }],
            ..Tick::default()
        };
        assert!(matches!(
            send.push(t.clone()),
            crate::queue::Submitted::Accepted
        ));
        t.partial_end = true;
        t.flows[0].bytes.rx = 20;
        let end = thread::spawn(move || send.finish(Some(t)));
        for item in recv {
            writer.flush(&shared, vec![item]);
        }
        assert!(end.join().unwrap());
        let r = Reader::open(tmp.path()).unwrap();
        let v = r
            .query(&Filter {
                width: 1,
                ..Default::default()
            })
            .unwrap();
        assert_eq!((v.rx, v.covered, v.gaps.len()), (70, 1, 1));
        assert!(r.coverage().unwrap().is_empty());
    }

    #[test]
    fn timed_out_config_is_not_applied_on_resume() {
        let tmp = tempfile::tempdir().unwrap();
        let shared = Shared::new(tmp.path().to_owned());
        let mut store = Store::open(tmp.path()).unwrap();
        let (send, recv) = sync_channel(1);
        let policy = Policy {
            quota: true,
            ..Default::default()
        };
        *shared.next.lock().unwrap() = Some(Command::Configure(policy, Instant::now(), send));
        shared.commands(&mut store);
        assert!(!recv.recv().unwrap());
        let reader = Reader::open(tmp.path()).unwrap();
        assert_eq!(
            reader.alerts(0, None, now()).unwrap().policy,
            Policy::default()
        );
    }

    #[test]
    fn history_ticket_reuses_the_original_ranking() {
        let dir = tempfile::tempdir().unwrap();
        let shared = Shared::new(dir.path().into());
        let mut v = rustwire_core::View {
            ticket: Some(11),
            ..Default::default()
        };
        v.paginate(
            (0..151)
                .map(|rx| rustwire_core::Entry {
                    rx,
                    ..Default::default()
                })
                .collect(),
            0,
        );
        shared.pages.lock().unwrap().push_front((Instant::now(), v));
        assert!(
            matches!(shared.reply(Request::HistoryPage{ticket:11,page:1}),Reply::History(v) if v.rows.len()==1 && v.rows[0].rx==150 && !v.more)
        );
        assert!(matches!(
            shared.reply(Request::HistoryPage {
                ticket: 12,
                page: 1
            }),
            Reply::Error(_)
        ));
    }

    #[test]
    fn complete_local_protocol_against_temporary_history() {
        let tmp = tempfile::tempdir().unwrap();
        let root = tmp.path().to_owned();
        let shared = Arc::new(Shared::new(root.clone()));
        let mut store = Store::open(&root).unwrap();
        let now = now();
        let tick = Tick {
            state: CaptureState::Active,
            at: now,
            flows: vec![Flow {
                at: now,
                app: Process {
                    pid: 1234,
                    created: 788,
                    path: "unit-test.exe".into(),
                },
                endpoints: Endpoints {
                    local: "192.0.2.1:54400".parse().unwrap(),
                    remote: "203.0.113.18:443".parse().unwrap(),
                    protocol: 6,
                },
                bytes: Bytes { rx: 17, tx: 8 },
            }],
            ..Default::default()
        };
        store.record(&tick).unwrap();
        // Drive the event-time window until the stored second is ready.
        let mut delivery = tick.clone();
        let mut window = shared.window.lock().unwrap();
        window.advance(&delivery);
        delivery.flows.clear();
        delivery.at += 1;
        window.advance(&delivery);
        drop(window);
        delivery.at += 1;
        shared.observe(&delivery, 0);
        shared.saved(&store, true);
        let Reply::SyncIndex(index) = shared.reply(Request::SyncIndex) else {
            panic!("missing export capability")
        };
        let page = rustwire_core::replication::ReadPage {
            start: now,
            end: now + 1,
            epoch: index.epoch,
            revision: index.revision(now, now + 1),
            offset: 0,
            after: None,
        };
        assert!(
            matches!(shared.reply(Request::SyncPage(page.clone())),Reply::SyncPage(p)
            if p.rows.len()==1 && p.rows[0].rx==17 && p.rows[0].tx==8 && p.rows[0].port==Some(443))
        );
        assert!(matches!(
            shared.reply(Request::SyncPage(rustwire_core::replication::ReadPage {
                end: now + 3601,
                ..page.clone()
            })),
            Reply::Error(_)
        ));
        shared.revisions.lock().unwrap().mark(now);
        assert!(matches!(
            shared.reply(Request::SyncPage(page)),
            Reply::Error(_)
        ));
        let worker = shared.clone();
        let done = Arc::new(AtomicBool::new(false));
        let flag = done.clone();
        let thread = thread::spawn(move || {
            while !flag.load(Ordering::Acquire) {
                worker.commands(&mut store);
                thread::sleep(Duration::from_millis(10));
            }
        });
        let policy = Policy {
            monthly_bytes: 7_000_000,
            ..Default::default()
        };
        let requests = vec![
            Request::Status,
            Request::History(Filter {
                width: 800,
                ..Default::default()
            }),
            Request::Settings(policy.clone()),
            Request::Alerts {
                before: 0,
                kind: None,
            },
            Request::Rates {
                after: 0,
                revision: 1,
            },
            Request::Manage(Operation::Backup),
            Request::Overview,
        ];
        let h = shared.clone();
        let replies = rustwire_ipc::roundtrip(Arc::new(move |r| h.reply(r)), requests);
        done.store(true, Ordering::Release);
        thread.join().unwrap();
        let replies = replies.unwrap();
        assert!(matches!(&replies[0],Reply::Status(s) if s.generation==1));
        assert!(matches!(&replies[1],Reply::History(v) if v.rx==17&&v.rows.len()==1));
        assert!(matches!(&replies[2],Reply::Settings(p) if p==&policy));
        assert!(matches!(&replies[3],Reply::Events(f) if f.items.len()==2&&f.policy==policy));
        assert!(matches!(&replies[4],Reply::Rates{rows,..} if rows.len()==1&&rows[0].bytes.tx==8));
        assert!(matches!(&replies[5], Reply::Job(_)));
        assert!(
            matches!(&replies[6], Reply::Overview(v) if v.runs==[(now, now+1, 1)] && v.points.iter().map(|p|p.bytes_in).sum::<i64>()==17)
        );
        assert!(matches!(shared.reply(Request::Vault),Reply::Vault(v) if v.len()==1));
        assert!(matches!(
            shared.reply(Request::Rates {
                after: 0,
                revision: 2
            }),
            Reply::Error(_)
        ));
    }
}
