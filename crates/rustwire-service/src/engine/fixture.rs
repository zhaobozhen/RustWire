//! Opt-in integration fixture: no SCM, collector, user library or ambient pipe.
//! Only the clock and ticks are synthetic. Commits, transactions, protocol,
//! jobs, rate correlation and the subscription path are the real engine.
use super::{Shared, Writer};
use crate::queue;
use anyhow::{Result, ensure};
use rustwire_core::{
    Alias, Bytes, CaptureState, Endpoints, Flow, Interface, Process, Reply, Request, Tick, now,
};
use rustwire_ipc::TestLink;
use rustwire_storage::Store;
use std::{
    sync::{Arc, Mutex, mpsc},
    thread,
    time::Duration,
};

pub struct Simulation {
    pub anchor: i64,
    link: TestLink,
    stop: mpsc::Sender<()>,
    resources: Mutex<Option<(thread::JoinHandle<()>, tempfile::TempDir)>>,
}

fn sample(t: i64, anchor: i64) -> Tick {
    let n = (t - anchor).unsigned_abs() % 120;
    let down = 1_600_000 + (60 - n.abs_diff(60)).pow(2) * 3000;
    let up = 120_000 + n * 13_000;
    let mut tick = Tick {
        at: t,
        state: CaptureState::Active,
        process_events: true,
        dns_available: true,
        ..Default::default()
    };
    for (idx, name, protocol, local, remote, bytes) in [
        (
            0,
            "Orbit Browser.exe",
            6,
            "192.0.2.10:51730",
            "203.0.113.27:443",
            Bytes {
                rx: down,
                tx: 130_000,
            },
        ),
        (
            1,
            "飞帆云盘.exe",
            17,
            "[2001:db8::1]:52700",
            "[2001:db8::12]:8443",
            Bytes {
                rx: 210_000,
                tx: up,
            },
        ),
    ] {
        tick.flows.push(Flow {
            at: t,
            app: Process {
                pid: 2400 + idx,
                created: 133900000000000001 + u64::from(idx),
                path: format!(r"C:\RustWire Sample\{name}"),
            },
            endpoints: Endpoints {
                local: local.parse().unwrap(),
                remote: remote.parse().unwrap(),
                protocol,
            },
            bytes,
        });
    }
    if t % 60 == 0 {
        tick.aliases.push(Alias {
            ip: tick.flows[0].endpoints.remote.ip(),
            name: "assets.orbit.test".into(),
            seen: t,
        });
    }
    tick.interfaces.push(Interface {
        luid: 1,
        name: "本机测试网卡".into(),
        physical: true,
        valid: true,
        bytes: Bytes {
            rx: down + 211_000,
            tx: up + 131_000,
        },
    });
    tick
}

impl Simulation {
    pub fn start() -> Result<Self> {
        let tmp = tempfile::tempdir()?;
        let shared = Arc::new(Shared::new(tmp.path().to_owned()));
        let mut writer = Writer::new(Store::open(tmp.path())?);
        let anchor = now();
        let (mut send, recv) = queue::channel();
        let mut pump = move |start: i64, end: i64, writer: &mut Writer, shared: &Shared| {
            for at in start..end {
                let tick = sample(at, anchor);
                shared.observe(&tick, send.pending());
                assert!(matches!(send.push(tick), queue::Submitted::Accepted));
                if send.pending() >= 16 || at + 1 == end {
                    writer.flush(shared, recv.try_iter().collect());
                }
            }
        };
        pump(anchor - 320, anchor, &mut writer, &shared);
        ensure!(writer.store.count() == 640, "合成预载失败");
        let service = shared.clone();
        let link = TestLink::start(Arc::new(move |req| service.reply(req)))?;
        let (stop, stop_rx) = mpsc::channel();
        let worker = thread::Builder::new()
            .name("rustwire-fixture".into())
            .spawn(move || {
                let mut next = anchor;
                while let Err(mpsc::RecvTimeoutError::Timeout) =
                    stop_rx.recv_timeout(Duration::from_millis(80))
                {
                    let t = now();
                    if next <= t {
                        // Avoid an unbounded catch-up loop if the machine slept.
                        pump(next.max(t - 15), t + 1, &mut writer, &shared);
                        next = t + 1;
                    } else {
                        shared.commands(&mut writer.store);
                    }
                }
            })?;
        Ok(Self {
            anchor,
            link,
            stop,
            resources: Mutex::new(Some((worker, tmp))),
        })
    }
    pub fn call(&self, request: Request) -> Result<Reply> {
        self.link.call(request)
    }
    pub fn disconnect(&self) {
        self.link.disconnect()
    }
    pub fn reconnect(&self) -> Result<()> {
        self.link.connect()
    }
    pub fn shutdown(&self) -> Result<()> {
        let Some((writer, tmp)) = self
            .resources
            .lock()
            .unwrap_or_else(|p| p.into_inner())
            .take()
        else {
            return Ok(());
        };
        self.link.disconnect();
        let _ = self.stop.send(());
        ensure!(writer.join().is_ok(), "测试写入线程异常");
        tmp.close()?;
        Ok(())
    }
}

impl Drop for Simulation {
    fn drop(&mut self) {
        let _ = self.shutdown();
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn the_fixture_cannot_fall_back_to_the_installed_service() {
        let fixture = Simulation::start().unwrap();
        let status = || match fixture.call(Request::Status).unwrap() {
            Reply::Status(s) => s,
            _ => panic!("not status"),
        };
        let before = status();
        assert!(before.detailed_overview && before.stored_rows >= 640 && before.dns_available);
        fixture.disconnect();
        assert!(fixture.call(Request::Status).is_err());
        fixture.reconnect().unwrap();
        let after = status();
        assert_eq!(before.service_started, after.service_started);
        assert!(after.generation >= before.generation);
    }
}
