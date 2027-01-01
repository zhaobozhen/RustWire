//! Project a single event second, with one extra second for ETW buffer delivery.
//! Events arriving after publication still belong to their original history bucket.
use rustwire_core::{Bytes, CaptureState, Tick, WireRate};
use std::collections::BTreeMap;

const MAX_ROWS: usize = 65_536;

pub(super) struct Frame {
    pub total: Bytes,
    pub rows: Option<Vec<WireRate>>,
}
impl Default for Frame {
    fn default() -> Self {
        Self {
            total: Bytes::default(),
            rows: Some(Vec::new()),
        }
    }
}

#[derive(Default)]
pub(super) struct Window {
    last: Option<i64>,
    ready: i64,
    seconds: BTreeMap<i64, Frame>,
    count: usize,
}
impl Window {
    pub(super) fn advance(&mut self, tick: &Tick) -> Option<Frame> {
        let now = tick.at;
        if tick.state != CaptureState::Active || tick.stalled || tick.lost != 0 {
            *self = Self::default();
            return None;
        }
        if self.last != Some(now - 1) {
            self.seconds.clear();
            self.count = 0;
            self.ready = now + 2;
        }
        self.last = Some(now);
        let at = now - 2;
        for f in &tick.flows {
            if !(at..=now + 1).contains(&f.at) {
                continue;
            }
            let frame = self.seconds.entry(f.at).or_default();
            if frame.total.add(f.bytes).is_err() {
                *self = Self::default();
                return None;
            }
            // Socket detail has a separate IPC budget. Never publish half a
            // page set, and keep counting app totals when detail is omitted.
            let Some(rows) = frame.rows.as_mut() else {
                continue;
            };
            if rows.len() >= MAX_ROWS || self.count >= MAX_ROWS * 2 {
                self.count -= rows.len();
                frame.rows = None;
                continue;
            }
            rows.push(WireRate {
                pid: f.app.pid,
                created: f.app.created,
                endpoints: f.endpoints,
                bytes: f.bytes,
            });
            self.count += 1;
        }
        let frame = self.seconds.remove(&at).unwrap_or_default();
        self.count -= frame.rows.as_ref().map_or(0, Vec::len);
        (now >= self.ready).then_some(frame)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use rustwire_core::{Endpoints, Flow, Process};
    fn tick(at: i64, flows: &[(i64, u64)]) -> Tick {
        Tick {
            at,
            state: CaptureState::Active,
            flows: flows
                .iter()
                .map(|&(at, rx)| Flow {
                    at,
                    app: Process::default(),
                    bytes: Bytes { rx, tx: 0 },
                    endpoints: Endpoints {
                        protocol: 6,
                        local: "192.0.2.1:2000".parse().unwrap(),
                        remote: "203.0.113.1:443".parse().unwrap(),
                    },
                })
                .collect(),
            ..Default::default()
        }
    }
    #[test]
    fn no_batch_spikes_or_replaying_late_rows() {
        let mut w = Window::default();
        assert!(w.advance(&tick(10, &[(10, 300)])).is_none());
        assert!(w.advance(&tick(11, &[])).is_none());
        let frame = w.advance(&tick(12, &[(11, 800), (10, 500)])).unwrap();
        assert_eq!((frame.total.rx, frame.rows.unwrap().len()), (800, 2));
        assert_eq!(w.advance(&tick(13, &[(10, 100)])).unwrap().total.rx, 800);
        assert_eq!(w.advance(&tick(14, &[])).unwrap().total.rx, 0);
        assert!(w.advance(&tick(16, &[])).is_none());
        assert!(w.advance(&tick(15, &[])).is_none());
        let mut bad = tick(16, &[(16, 900)]);
        bad.lost = 1;
        assert!(w.advance(&bad).is_none());
        assert_eq!(w.count, 0);
    }
    #[test]
    fn bounded_display_does_not_mutate_history() {
        let mut w = Window::default();
        let t = tick(10, &vec![(10, 1); MAX_ROWS + 1]);
        assert!(w.advance(&t).is_none());
        assert_eq!(w.count, 0);
        assert!(w.advance(&tick(11, &[])).is_none());
        let frame = w.advance(&tick(12, &[])).unwrap();
        assert!(frame.rows.is_none());
        assert_eq!(frame.total.rx, MAX_ROWS as u64 + 1);
        assert_eq!(t.total().unwrap().rx, MAX_ROWS as u64 + 1);
    }
}
