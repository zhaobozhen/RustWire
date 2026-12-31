mod adapters;
mod command;
mod interval;
mod nettop;

use crate::connections::{Connection, Snapshot, SnapshotSource, SocketKey};
pub use adapters::AdapterMonitor;
use interval::{Reading, rate};
use nettop::{Frame, Owner};
use rustwire_core::{
    Bytes, Process,
    observation::{Delta, ObservationInterval, TrafficKind},
};
use std::{collections::BTreeMap, io, ptr, sync::atomic::AtomicBool, time::Duration};

fn birth(pid: i32) -> Option<u64> {
    let mut mib = [libc::CTL_KERN, libc::KERN_PROC, libc::KERN_PROC_PID, pid];
    let mut record = [0u8; 1024];
    let mut size = record.len();
    let status = unsafe {
        libc::sysctl(
            mib.as_mut_ptr(),
            mib.len() as u32,
            record.as_mut_ptr().cast(),
            &mut size,
            ptr::null_mut(),
            0,
        )
    };
    let (seconds, micros) = if status == 0 && size >= size_of::<libc::timeval>() {
        let start = unsafe { record.as_ptr().cast::<libc::timeval>().read_unaligned() };
        (
            u64::try_from(start.tv_sec).ok()?,
            u64::try_from(start.tv_usec).ok()?,
        )
    } else {
        let mut info = std::mem::MaybeUninit::<libc::proc_bsdinfo>::zeroed();
        let expected = size_of::<libc::proc_bsdinfo>() as i32;
        let size = unsafe {
            libc::proc_pidinfo(
                pid,
                libc::PROC_PIDTBSDINFO,
                0,
                info.as_mut_ptr().cast(),
                expected,
            )
        };
        if size != expected {
            return None;
        }
        let info = unsafe { info.assume_init() };
        if info.pbi_pid != pid as u32 {
            return None;
        }
        (info.pbi_start_tvsec, info.pbi_start_tvusec)
    };
    if seconds == 0 || micros >= 1_000_000 {
        return None;
    }
    seconds.checked_mul(1_000_000)?.checked_add(micros)
}

pub fn lookup_process(pid: u32) -> Option<Process> {
    let native = i32::try_from(pid).ok().filter(|pid| *pid > 0)?;
    let created = birth(native)?;
    let mut buffer = [0u8; libc::PROC_PIDPATHINFO_MAXSIZE as usize];
    let length =
        unsafe { libc::proc_pidpath(native, buffer.as_mut_ptr().cast(), buffer.len() as u32) };
    if birth(native)? != created {
        return None;
    }
    let path = usize::try_from(length)
        .ok()
        .and_then(|size| buffer.get(..size))
        .and_then(|bytes| std::str::from_utf8(bytes).ok())
        .unwrap_or_default()
        .trim_end_matches('\0')
        .to_owned();
    Some(Process { pid, created, path })
}

#[derive(Clone, Debug)]
pub struct ProcessSample {
    pub app: Process,
    pub label: String,
    pub speed: Option<Bytes>,
    pub sockets: usize,
}

#[derive(Clone)]
pub struct Observation {
    pub measured: Option<ObservationInterval>,
    pub table: Snapshot,
    pub processes: Vec<ProcessSample>,
    pub at: i64,
    pub interval: Option<Duration>,
}

struct Baseline {
    created: u64,
    path: String,
    owner: Owner,
}

#[derive(Default)]
pub struct MacObserver {
    previous: BTreeMap<u32, Baseline>,
    measured: Option<Reading>,
}

impl MacObserver {
    pub fn sample(&mut self, stop: &AtomicBool) -> io::Result<Observation> {
        let result = (|| {
            let start = Reading::now()?;
            let output = command::capture(stop)?;
            let end = Reading::now()?;
            let duration = end.wall.checked_sub(start.wall);
            if duration.is_none_or(|time| {
                time > Duration::from_millis(750)
                    || time.abs_diff(end.awake.saturating_sub(start.awake))
                        > Duration::from_millis(100)
            }) {
                return Err(io::ErrorKind::TimedOut.into());
            }
            let frame = nettop::parse(&output)?;
            Ok(self.update(frame, start, lookup_process))
        })();
        if result.is_err() {
            *self = Self::default();
        }
        result
    }

    fn update(
        &mut self,
        frame: Frame,
        at: Reading,
        mut lookup: impl FnMut(u32) -> Option<Process>,
    ) -> Observation {
        let last_reading = self.measured.replace(at);
        let interval = last_reading.and_then(|previous| at.since(previous));
        let mut measured =
            last_reading
                .zip(interval)
                .map(|(previous, elapsed)| ObservationInterval {
                    start_us: previous.wall.as_micros() as i64,
                    end_us: at.wall.as_micros() as i64,
                    elapsed_us: elapsed.as_micros() as i64,
                    deltas: Vec::new(),
                });
        let previous = std::mem::take(&mut self.previous);
        let mut table = Snapshot {
            missing: frame.skipped,
            ..Default::default()
        };
        let mut processes = Vec::with_capacity(frame.owners.len());
        for (pid, owner) in frame.owners {
            let app = lookup(pid)
                .filter(|app| {
                    app.pid == pid
                        && app.created != 0
                        && u128::from(app.created) <= at.wall.as_micros()
                })
                .unwrap_or_else(|| Process {
                    pid,
                    ..Default::default()
                });
            let prior = previous
                .get(&pid)
                .filter(|last| {
                    last.created == app.created
                        && last.path == app.path
                        && last.owner.label == owner.label
                })
                .map(|last| &last.owner);
            let speed = prior.and_then(|last| rate(last.counters?, owner.counters?, interval?));
            for (endpoint, socket) in &owner.sockets {
                let bytes = prior.and_then(|last| {
                    let before = last.sockets.get(endpoint)?;
                    if before.interface != socket.interface || before.state != socket.state {
                        return None;
                    }
                    let start = before.counters?;
                    let end = socket.counters?;
                    let speed = rate(start, end, interval?)?;
                    let delta = Bytes {
                        rx: end.rx.checked_sub(start.rx)?,
                        tx: end.tx.checked_sub(start.tx)?,
                    };
                    measured.as_mut()?.deltas.push(Delta {
                        kind: TrafficKind::identify(endpoint.local, endpoint.remote),
                        path: if delta.total() > 0 {
                            app.path.clone()
                        } else {
                            String::new()
                        },
                        peer: endpoint.remote,
                        protocol: endpoint.protocol,
                        bytes: delta,
                    });
                    Some(speed)
                });
                table.rows.push(Connection {
                    key: SocketKey {
                        source: SnapshotSource::MacNettop,
                        pid,
                        birth: app.created,
                        local: endpoint.local,
                        remote: endpoint.remote,
                        protocol: endpoint.protocol,
                    },
                    app: app.clone(),
                    state: socket.state,
                    rtt_us: socket.rtt_us,
                    bytes,
                });
            }
            processes.push(ProcessSample {
                app: app.clone(),
                label: owner.label.clone(),
                speed,
                sockets: owner.sockets.len(),
            });
            if app.created != 0 {
                self.previous.insert(
                    pid,
                    Baseline {
                        created: app.created,
                        path: app.path,
                        owner,
                    },
                );
            }
        }
        Observation {
            measured,
            table,
            processes,
            at: at.wall.as_secs() as i64,
            interval,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn reading(seconds: u64) -> Reading {
        Reading {
            wall: Duration::from_secs(seconds),
            awake: Duration::from_secs(seconds),
        }
    }

    fn input(bytes: u64, port: u16) -> Frame {
        nettop::parse(&format!(
            ",state,bytes_in,bytes_out,interface,\n\
            Demo.42,,{bytes},250,,\n\
            tcp4 127.0.0.1:8080<->127.0.0.1:{port},Established,{bytes},125,en0,\n\
            udp4 *:5353<->*:*,,0,0,en0,\n"
        ))
        .unwrap()
    }

    fn process(created: u64) -> Option<Process> {
        Some(Process {
            pid: 42,
            created,
            path: "/Applications/Demo".into(),
        })
    }

    #[test]
    fn rates_require_matching_instance_endpoint_monotonic_counters_and_awake_interval() {
        let mut observer = MacObserver::default();
        let mut measured = |seconds, created, bytes, port| {
            let mut calls = 0;
            let observation = observer.update(input(bytes, port), reading(seconds), |_| {
                calls += 1;
                process(created)
            });
            assert_eq!(calls, 1);
            let tcp = &observation.table.rows[0];
            assert_eq!(tcp.key.protocol, 6);
            (
                tcp.bytes.map(|speed| speed.rx),
                observation.processes[0].speed.map(|speed| speed.rx),
            )
        };
        assert_eq!(measured(10, 100, 1000, 80), (None, None));
        assert_eq!(measured(11, 100, 3000, 80), (Some(2000), Some(2000)));
        assert_eq!(measured(12, 999, 4000, 80), (None, None));
        assert_eq!(measured(13, 999, 2, 80), (None, None));
        assert_eq!(measured(14, 999, 52, 443), (None, Some(50)));
        assert_eq!(measured(15, 999, 52, 443), (Some(0), Some(0)));
        assert_eq!(measured(25, 999, 90000, 443), (None, None));
        assert_eq!(measured(26, 0, 90001, 443), (None, None));
        assert_eq!(measured(27, 0, 90002, 443), (None, None));
    }

    #[test]
    fn measured_history_preserves_deltas_even_when_rates_are_rounded() {
        let mut observer = MacObserver::default();
        let first = observer.update(input(1000, 80), reading(10), |_| process(10));
        assert!(first.measured.is_none());
        let mut later = reading(11);
        later.awake += Duration::from_millis(250);
        later.wall += Duration::from_millis(250);
        let next = observer.update(input(1003, 80), later, |_| process(10));
        let span = next.measured.unwrap();
        assert_eq!(span.elapsed_us, 1_250_000);
        assert_eq!((span.start_us, span.end_us), (10_000_000, 11_250_000));
        let tcp = span
            .deltas
            .iter()
            .find(|delta| delta.protocol == 6)
            .unwrap();
        assert_eq!(tcp.kind, TrafficKind::Loopback);
        assert_eq!(tcp.bytes.rx, 3);
        assert_eq!(next.table.rows[0].bytes.unwrap().rx, 2);
        let reused = observer.update(input(3010, 80), reading(12), |_| process(20));
        assert!(reused.measured.unwrap().deltas.is_empty());
        let stalled = observer.update(input(9010, 80), reading(16), |_| process(20));
        assert!(stalled.measured.is_none());
    }

    #[test]
    fn exit_reuse_during_capture_and_cancelled_helper_do_not_rebind() {
        let mut observer = MacObserver::default();
        for (seconds, owner) in [(10, process(1)), (11, None), (12, process(12_000_001))] {
            let snap = observer.update(input(seconds, 80), reading(seconds), |_| owner.clone());
            let connection = &snap.table.rows[0];
            assert_eq!(connection.app.pid, 42);
            assert!(connection.bytes.is_none());
            if seconds > 10 {
                assert_eq!(connection.app.created, 0);
                assert!(connection.app.path.is_empty());
            }
        }
        observer.update(input(1, 80), reading(13), |_| process(1));
        assert!(observer.sample(&AtomicBool::new(true)).is_err());
        let snap = observer.update(input(2, 80), reading(14), |_| process(1));
        assert!(snap.interval.is_none());
        assert!(snap.table.rows.iter().all(|row| row.bytes.is_none()));
    }
}
