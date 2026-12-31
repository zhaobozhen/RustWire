use rustwire_collector::macos::{MacObserver, Observation};
pub use rustwire_storage::observed::{History, Progress};
use std::{
    io,
    sync::{
        Arc, Mutex,
        atomic::{AtomicBool, Ordering},
    },
    thread,
    time::{Duration, Instant},
};

#[derive(Clone, Default)]
pub struct State {
    pub generation: u64,
    pub bounds: Option<(i64, i64)>,
    pub observation: Option<Arc<Observation>>,
    pub committed: Option<Progress>,
    pub problem: Option<&'static str>,
    pub writes: u64,
    pub interrupted: u64,
    pub finished: bool,
}

pub struct Recorder {
    state: Arc<Mutex<State>>,
    stop: Arc<AtomicBool>,
    worker: thread::JoinHandle<()>,
}

impl Recorder {
    pub fn start(history: History) -> io::Result<Self> {
        let state = Arc::new(Mutex::new(State::default()));
        let stop = Arc::new(AtomicBool::new(false));
        let producer = state.clone();
        let cancelled = stop.clone();
        let worker = thread::Builder::new()
            .name("rustwire-observations".into())
            .spawn(move || record(history, &producer, &cancelled))?;
        Ok(Self {
            state,
            stop,
            worker,
        })
    }

    pub fn latest(&self) -> State {
        let mut state = self
            .state
            .lock()
            .unwrap_or_else(|error| error.into_inner())
            .clone();
        if self.worker.is_finished() && !state.finished {
            state.finished = true;
            state.problem = Some("观测线程已停止");
            state.committed = None;
            state.observation = None;
        }
        state
    }
}

impl Drop for Recorder {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::Release);
        self.worker.thread().unpark();
    }
}

fn record(history: History, shared: &Mutex<State>, cancelled: &AtomicBool) {
    let mut writer = match history.writer() {
        Ok(writer) => writer,
        Err(_) => {
            let mut state = shared.lock().unwrap_or_else(|error| error.into_inner());
            state.finished = true;
            state.problem = Some("无法独占观测库，请检查其他记录窗口和目录权限");
            return;
        }
    };
    let mut observer = MacObserver::default();
    let mut state = State {
        bounds: writer.bounds(),
        ..Default::default()
    };
    let mut due = Instant::now();
    while !cancelled.load(Ordering::Acquire) {
        state.generation += 1;
        state.committed = None;
        state.observation = None;
        state.problem = None;
        match observer.sample(cancelled) {
            Ok(mut sample) => {
                if let Some(interval) = sample.measured.take() {
                    if interval.end_us / 1_000_000 <= interval.start_us / 1_000_000 {
                        state.problem = Some("观测间隔过短，等待下次采样");
                    } else if state
                        .bounds
                        .is_some_and(|(_, end)| interval.start_us / 1_000_000 < end)
                    {
                        state.problem = Some("时钟回拨，正在等待新的观测区间");
                    } else {
                        match writer.append(&interval, sample.table.missing > 0, cancelled) {
                            Ok(progress) => {
                                state.bounds = Some(progress.bounds);
                                state.committed = Some(progress);
                                state.writes += 1;
                            }
                            Err(_) => {
                                state.problem = Some("写入失败，请检查磁盘空间和观测库状态");
                                state.finished = true;
                            }
                        }
                    }
                } else if state.generation > 1 {
                    state.problem = Some("采样间断，正在重新建立基线");
                }
                state.observation = Some(Arc::new(sample));
            }
            Err(error) => {
                state.problem = Some(match error.kind() {
                    io::ErrorKind::PermissionDenied => "连接统计权限受限",
                    io::ErrorKind::InvalidData => "连接统计格式异常",
                    io::ErrorKind::TimedOut => "连接统计超时，正在重试",
                    _ => "连接统计中断，正在重试",
                });
            }
        }
        if state.problem.is_some() {
            state.interrupted += 1;
        }
        *shared.lock().unwrap_or_else(|error| error.into_inner()) = state.clone();
        if state.finished {
            return;
        }
        due += Duration::from_secs(1);
        if due < Instant::now() {
            due = Instant::now() + Duration::from_secs(1);
        }
        while !cancelled.load(Ordering::Acquire) && Instant::now() < due {
            thread::park_timeout(due.saturating_duration_since(Instant::now()));
        }
    }
}
