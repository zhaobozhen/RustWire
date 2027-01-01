//! Local network metadata. No packet payloads or active DNS lookups.
#[cfg(windows)]
mod adapters;
pub mod connections;
#[cfg(windows)]
mod etw;
#[cfg(windows)]
#[path = "process_win.rs"]
mod process;
#[cfg(not(any(windows, target_os = "macos")))]
mod process;
#[cfg(windows)]
pub use adapters::AdapterMonitor;
#[cfg(target_os = "macos")]
pub use macos::{AdapterMonitor, MacObserver};
#[cfg(all(not(windows), not(target_os = "macos")))]
pub use process::AdapterMonitor;
#[cfg(target_os = "macos")]
pub mod macos;
#[cfg(target_os = "macos")]
pub use macos::lookup_process as lookup;
#[cfg(not(target_os = "macos"))]
pub use process::lookup;

#[cfg(windows)]
use rustwire_core::{Bytes, CaptureState, Flow, Tick, now};
#[cfg(windows)]
use std::time::{Duration, Instant};
#[cfg(windows)]
use windows_sys::Win32::System::WindowsProgramming::QueryUnbiasedInterruptTime;

#[cfg(windows)]
pub struct Collector {
    trace: Option<etw::Trace>,
    state: CaptureState,
    retry: Instant,
    adapters: AdapterMonitor,
    processes: process::Cache,
    names: std::collections::VecDeque<rustwire_core::Alias>,
    last_time: i64,
    last_awake: u64,
}

#[cfg(windows)]
pub fn awake() -> u64 {
    let mut value = 0;
    // SAFETY: The API initializes one caller-owned u64, in 100 ns units.
    if unsafe { QueryUnbiasedInterruptTime(&mut value) } != 0 {
        value / 10_000
    } else {
        0
    }
}

#[cfg(windows)]
impl Collector {
    pub fn start() -> Self {
        let mut c = Self {
            trace: None,
            state: CaptureState::Disconnected,
            retry: Instant::now(),
            adapters: AdapterMonitor::default(),
            processes: process::Cache::default(),
            names: Default::default(),
            last_time: now(),
            last_awake: awake(),
        };
        let _ = c.adapters.sample();
        c.connect();
        c
    }
    fn connect(&mut self) {
        self.retry = Instant::now() + Duration::from_secs(30);
        self.trace = None;
        match etw::Trace::start() {
            Ok(t) => {
                self.trace = Some(t);
                self.state = CaptureState::Active
            }
            Err(e) => self.state = e,
        }
    }
    pub fn state(&self) -> &CaptureState {
        &self.state
    }
    pub fn sample(&mut self) -> Tick {
        let time = now();
        let awake_ms = awake();
        let elapsed = time - self.last_time;
        let interval = awake_ms.saturating_sub(self.last_awake);
        let stalled =
            !(0..=2).contains(&elapsed) || awake_ms.saturating_sub(self.last_awake) > 2500;
        self.last_time = time;
        self.last_awake = awake_ms;
        let interfaces = self.adapters.sample().unwrap_or_default();
        if self.trace.as_ref().is_some_and(etw::Trace::finished) {
            let mut tick = Tick {
                at: time,
                state: CaptureState::Active,
                interfaces,
                stalled,
                ..Tick::default()
            };
            tick.adapter_interval_ms = Some(interval);
            self.drain_into(&mut tick, true);
            self.trace = None;
            self.state = CaptureState::Disconnected;
            // Report discontinuity even if ProcessTrace returned success.
            tick.lost = tick.lost.max(1);
            if tick.flows.is_empty() {
                tick.state = self.state.clone();
            }
            return tick;
        }
        if self.trace.is_none() && Instant::now() >= self.retry {
            self.connect()
        }
        let mut tick = Tick {
            at: time,
            state: self.state.clone(),
            interfaces,
            stalled,
            ..Tick::default()
        };
        tick.adapter_interval_ms = Some(interval);
        self.drain_into(&mut tick, false);
        tick
    }
    /// Stop our own session first. No reconnect, adapter resampling, or
    /// synthetic idle second during teardown.
    pub fn finish(mut self) -> Option<Tick> {
        self.trace.as_ref()?;
        let mut tick = Tick {
            at: now(),
            state: self.state.clone(),
            ..Default::default()
        };
        self.drain_into(&mut tick, true);
        tick.partial_end = true;
        (tick.lost != 0 || !tick.flows.is_empty() || !tick.aliases.is_empty()).then_some(tick)
    }
    fn drain_into(&mut self, tick: &mut Tick, stop: bool) {
        let time = tick.at;
        if let Some(trace) = self.trace.as_mut() {
            if stop {
                trace.stop();
            }
            let mut pending = trace.drain();
            tick.lost = pending.lost;
            tick.process_events = trace.process_events;
            tick.dns_available = trace.dns_available;
            self.names.extend(pending.names);
            while self.names.len() > 8192 {
                self.names.pop_front();
            }
            self.processes.update(pending.processes);
            tick.loopback = pending.loopback;
            tick.flows.reserve(pending.traffic.len());
            for (key, (when, bytes)) in pending.traffic.drain() {
                if key.at > time + 1 || key.at < time - 60 {
                    tick.lost += 1;
                    continue;
                }
                tick.flows.push(Flow {
                    app: self.processes.resolve(key.pid, when),
                    at: key.at,
                    endpoints: key.endpoints,
                    bytes,
                });
            }
            trace.recycle(pending.traffic);
            self.processes.expire(time);
            // Discard uncorrelated queries. Even correlated records are IP-level
            // candidates rather than proof that a particular app used the name.
            if !self.names.is_empty() {
                let active = tick
                    .flows
                    .iter()
                    .map(|f| f.endpoints.remote.ip().to_canonical())
                    .collect::<std::collections::HashSet<_>>();
                self.names.retain(|entry| {
                    if entry.seen < time - 300 || entry.seen > time + 1 {
                        return false;
                    }
                    if active.contains(&entry.ip) {
                        tick.aliases.push(entry.clone());
                        false
                    } else {
                        true
                    }
                });
            }
        }
        if tick.stalled {
            for adapter in &mut tick.interfaces {
                adapter.valid = false;
                adapter.bytes = Bytes::default()
            }
        }
    }
}
