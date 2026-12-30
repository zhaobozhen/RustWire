use anyhow::{Context, Result};
use rustwire_collector::Collector;
use rustwire_core::{Reply, Request, Status, Tick, now};
use rustwire_storage::{Reader, Store};
use std::{
    path::PathBuf,
    sync::{
        Arc, Condvar, Mutex,
        atomic::{AtomicBool, Ordering},
        mpsc::{TrySendError, sync_channel},
    },
    thread,
    time::{Duration, Instant},
};

pub struct Shared {
    status: Mutex<Status>,
    rates: Mutex<Vec<rustwire_core::WireRate>>,
    wake: Condvar,
    root: PathBuf,
}
impl Shared {
    pub fn new(root: PathBuf) -> Self {
        Self {
            root,
            rates: Default::default(),
            status: Mutex::new(Status {
                version: env!("CARGO_PKG_VERSION").into(),
                service_started: now(),
                ..Default::default()
            }),
            wake: Condvar::new(),
        }
    }
    fn handle(&self, q: Request) -> Result<Reply> {
        q.validate()?;
        match q {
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
                let all = self.rates.lock().unwrap_or_else(|e| e.into_inner());
                anyhow::ensure!(after <= all.len(), "分页越界");
                let end = (after + 512).min(all.len());
                Ok(Reply::Rates {
                    at: s.at,
                    revision: s.generation,
                    next: (end < all.len()).then_some(end),
                    rows: all[after..end].to_vec(),
                })
            }
            Request::History(f) => Ok(Reply::History(Reader::open(&self.root)?.query(&f)?)),
            Request::Coverage => Ok(Reply::Coverage(Reader::open(&self.root)?.coverage()?)),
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
    fn update(&self, tick: &Tick, store: &mut Store, result: bool) {
        let mut s = self.status.lock().unwrap_or_else(|p| p.into_inner());
        s.generation = s.generation.wrapping_add(1);
        s.at = tick.at;
        s.state = tick.state.clone();
        s.process_events = tick.process_events;
        s.dns_available = tick.dns_available;
        *self.rates.lock().unwrap_or_else(|e| e.into_inner()) = tick
            .flows
            .iter()
            .map(|f| rustwire_core::WireRate {
                pid: f.app.pid,
                created: f.app.created,
                endpoints: f.endpoints,
                bytes: f.bytes,
            })
            .collect();
        s.interfaces = tick.interfaces.clone();
        s.totals = tick.total().unwrap_or_default();
        s.loopback = tick.loopback;
        s.lost = s.lost.saturating_add(tick.lost);
        s.dropped = s.dropped.saturating_add(tick.dropped);
        s.store_error = !result;
        s.stored_rows = store.count();
        if let Ok(bounds) = store.bounds() {
            s.bounds = bounds
        }
        self.wake.notify_all();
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
    let (send, recv) = sync_channel::<Tick>(8);
    let worker = thread::Builder::new()
        .name("rustwire-writer".into())
        .spawn(move || {
            let mut store = store;
            let mut next_roll = Instant::now();
            let mut failed = false;
            while let Ok(mut tick) = recv.recv() {
                if failed {
                    tick.stalled = true;
                }
                let saved = store.record(&tick).is_ok();
                failed = !saved;
                let mut maintenance = true;
                if saved && Instant::now() >= next_roll {
                    maintenance = store.compact(tick.at).is_ok();
                    next_roll =
                        Instant::now() + Duration::from_secs(if maintenance { 3600 } else { 60 });
                }
                shared.update(&tick, &mut store, saved && maintenance);
            }
        })?;
    ready();
    let mut dropped = 0;
    let mut due = Instant::now() + Duration::from_secs(1);
    while !stop.load(Ordering::Acquire) {
        thread::sleep(due.saturating_duration_since(Instant::now()));
        let mut tick = collector.sample();
        tick.dropped = dropped;
        match send.try_send(tick) {
            Ok(()) => dropped = 0,
            Err(TrySendError::Full(_)) => dropped += 1,
            Err(TrySendError::Disconnected(_)) => break,
        }
        due += Duration::from_secs(1);
        if due < Instant::now() {
            due = Instant::now() + Duration::from_secs(1)
        }
    }
    drop(collector);
    drop(send);
    worker.join().ok().context("后台写入线程停止")?;
    Ok(())
}
