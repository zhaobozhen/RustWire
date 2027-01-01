//! Bound both residence time and actual buffered data. A fixed small channel
//! was observed to overflow during long fsync stalls on the system disk.
use rustwire_core::Tick;
use std::sync::{
    Arc,
    atomic::{AtomicUsize, Ordering},
    mpsc::{self, Receiver, SyncSender, TrySendError},
};

pub const MAX_TICKS: usize = 180;
const MAX_BYTES: usize = 24 * 1024 * 1024;
#[derive(Default)]
struct Budget {
    bytes: AtomicUsize,
    count: AtomicUsize,
}
pub struct Inlet {
    tx: SyncSender<Queued>,
    budget: Arc<Budget>,
    lost: u64,
}
pub struct Queued {
    pub enqueued: std::time::Instant,
    pub tick: Tick,
    bytes: usize,
    budget: Arc<Budget>,
}
impl Queued {
    /// The budget includes in-flight items until their Queued handles drop.
    pub fn behind(&self, in_flight: usize) -> usize {
        self.budget
            .count
            .load(Ordering::Acquire)
            .saturating_sub(in_flight)
    }
}
impl Drop for Queued {
    fn drop(&mut self) {
        self.budget.count.fetch_sub(1, Ordering::AcqRel);
        self.budget.bytes.fetch_sub(self.bytes, Ordering::AcqRel);
    }
}
pub fn channel() -> (Inlet, Receiver<Queued>) {
    let (tx, rx) = mpsc::sync_channel(MAX_TICKS);
    (
        Inlet {
            tx,
            budget: Arc::default(),
            lost: 0,
        },
        rx,
    )
}
fn footprint(t: &Tick) -> usize {
    size_of::<Tick>()
        + t.flows.capacity() * size_of::<rustwire_core::Flow>()
        + t.interfaces.capacity() * size_of::<rustwire_core::Interface>()
        + t.aliases.capacity() * size_of::<rustwire_core::Alias>()
        + t.flows.iter().map(|f| f.app.path.capacity()).sum::<usize>()
        + t.aliases.iter().map(|v| v.name.capacity()).sum::<usize>()
        + t.interfaces
            .iter()
            .map(|v| v.name.capacity())
            .sum::<usize>()
}

pub enum Submitted {
    Accepted,
    Dropped,
    Disconnected,
}
impl Inlet {
    pub fn pending(&self) -> usize {
        self.budget.count.load(Ordering::Acquire)
    }
    /// Only after the ETW producer has stopped. Let the single writer drain
    /// earlier samples before spending the same byte budget on the final one.
    pub fn finish(mut self, tail: Option<Tick>) -> bool {
        let Some(tick) = tail else {
            return self.lost == 0;
        };
        while self.pending() != 0 {
            std::thread::sleep(std::time::Duration::from_millis(5));
        }
        matches!(self.push(tick), Submitted::Accepted)
    }
    pub fn push(&mut self, mut tick: Tick) -> Submitted {
        let bytes = footprint(&tick);
        tick.dropped = self.lost;
        if self.pending() >= MAX_TICKS
            || self
                .budget
                .bytes
                .try_update(Ordering::AcqRel, Ordering::Acquire, |n| {
                    n.checked_add(bytes).filter(|sum| *sum <= MAX_BYTES)
                })
                .is_err()
        {
            self.lost += 1;
            return Submitted::Dropped;
        }
        self.budget.count.fetch_add(1, Ordering::AcqRel);
        match self.tx.try_send(Queued {
            enqueued: std::time::Instant::now(),
            tick,
            bytes,
            budget: self.budget.clone(),
        }) {
            Ok(()) => {
                self.lost = 0;
                Submitted::Accepted
            }
            Err(TrySendError::Full(_)) => {
                self.lost += 1;
                Submitted::Dropped
            }
            Err(TrySendError::Disconnected(_)) => Submitted::Disconnected,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use rustwire_core::{Bytes, CaptureState, Endpoints, Filter, Flow, Process};
    #[test]
    fn thirty_second_writer_stall_is_caught_up_in_order() {
        let (mut q, rx) = channel();
        let tmp = tempfile::tempdir().unwrap();
        let mut store = rustwire_storage::Store::open(tmp.path()).unwrap();
        let initial = 1_704_067_200;
        for i in 0..30 {
            let at = initial + i;
            let t = Tick {
                at,
                state: CaptureState::Active,
                flows: vec![Flow {
                    at,
                    app: Process {
                        path: "demo.exe".into(),
                        pid: 2,
                        created: 1,
                    },
                    endpoints: Endpoints {
                        local: "192.0.2.1:1234".parse().unwrap(),
                        remote: "203.0.113.9:443".parse().unwrap(),
                        protocol: 6,
                    },
                    bytes: Bytes {
                        rx: i as u64,
                        tx: 12,
                    },
                }],
                ..Default::default()
            };
            assert!(matches!(q.push(t), Submitted::Accepted));
        }
        assert_eq!(q.pending(), 30);
        while let Ok(first) = rx.try_recv() {
            let chunk = std::iter::once(first)
                .chain(rx.try_iter().take(15))
                .collect::<Vec<_>>();
            assert!(chunk.iter().all(|b| b.tick.dropped == 0));
            store
                .batch(&chunk.iter().map(|b| &b.tick).collect::<Vec<_>>())
                .unwrap();
        }
        assert_eq!(q.pending(), 0);
        let view = rustwire_storage::Reader::open(tmp.path())
            .unwrap()
            .query(&Filter {
                width: 100,
                ..Default::default()
            })
            .unwrap();
        assert_eq!((view.covered, view.rx, view.tx), (30, 435, 360));
        assert!(view.gaps.is_empty())
    }
    #[test]
    fn overflow_is_bounded_and_signalled_once() {
        let (mut q, rx) = channel();
        for _ in 0..MAX_TICKS {
            assert!(matches!(q.push(Tick::default()), Submitted::Accepted));
        }
        assert!(matches!(q.push(Tick::default()), Submitted::Dropped));
        let _ = rx.try_iter().count();
        assert!(matches!(q.push(Tick::default()), Submitted::Accepted));
        assert_eq!(rx.recv().unwrap().tick.dropped, 1);
        let t = Tick {
            interfaces: vec![rustwire_core::Interface {
                name: String::with_capacity(MAX_BYTES),
                ..Default::default()
            }],
            ..Default::default()
        };
        assert!(matches!(q.push(t), Submitted::Dropped));
        assert_eq!(q.pending(), 0);
    }
}
