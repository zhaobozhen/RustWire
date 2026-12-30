use anyhow::{Context, Result};
use rustwire_collector::Collector;
use rustwire_core::{Reply, Request, Status, Tick, now};
use rustwire_storage::{Reader, Store};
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
    Configure(rustwire_core::Policy, std::sync::mpsc::SyncSender<bool>),
    Manage(rustwire_core::Operation),
}
pub struct Shared {
    next: Mutex<Option<Command>>,
    cancel: Arc<AtomicBool>,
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
            next: Default::default(),
            cancel: Default::default(),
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
                    *pending = Some(Command::Configure(policy.clone(), send));
                }
                anyhow::ensure!(recv.recv_timeout(Duration::from_secs(6))?, "设置未保存");
                Ok(Reply::Settings(policy))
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
    fn commands(&self, store: &mut Store) {
        let command = self.next.lock().unwrap_or_else(|p| p.into_inner()).take();
        match command {
            Some(Command::Configure(p, sender)) => {
                let _ = sender.send(store.configure(&p).is_ok());
            }
            Some(Command::Manage(op)) => {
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
                let mut s = self.status.lock().unwrap_or_else(|p| p.into_inner());
                if let Some(j) = s.maintenance.as_mut() {
                    j.finished = true;
                    j.success = result.is_ok();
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
        s.pending = pending;
        self.wake.notify_all();
    }
    fn saved(&self, store: &Store, result: bool) {
        let recent = store.last_event();
        let bounds = store.bounds();
        let mut s = self.status.lock().unwrap_or_else(|p| p.into_inner());
        s.store_error = !result;
        s.stored_rows = store.count();
        if let Ok(id) = recent {
            s.recent_event = id;
        }
        if let Ok(bounds) = bounds {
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
    let (mut send, recv) = crate::queue::channel();
    let live = shared.clone();
    let cancel = shared.cancel.clone();
    let worker = thread::Builder::new()
        .name("rustwire-writer".into())
        .spawn(move || {
            let mut store = store;
            let mut next_roll = Instant::now();
            let mut failed = false;
            while let Ok(mut first) = recv.recv() {
                if failed {
                    first.tick.stalled = true
                }
                let batch = std::iter::once(first)
                    .chain(recv.try_iter().take(15))
                    .collect::<Vec<_>>();
                let at = batch.last().unwrap().tick.at;
                let ticks = batch.iter().map(|entry| &entry.tick).collect::<Vec<_>>();
                let saved = store.batch(&ticks).is_ok();
                failed = !saved;
                drop(batch);
                let mut maintenance = true;
                if saved && Instant::now() >= next_roll {
                    maintenance = store.compact(at).is_ok();
                    next_roll =
                        Instant::now() + Duration::from_secs(if maintenance { 3600 } else { 60 });
                }
                shared.saved(&store, saved && maintenance);
                shared.commands(&mut store);
            }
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
    drop(collector);
    drop(send);
    worker.join().ok().context("后台写入线程停止")?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use rustwire_core::{Bytes, CaptureState, Endpoints, Filter, Flow, Operation, Policy, Process};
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
        shared.observe(&tick, 0);
        shared.saved(&store, true);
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
