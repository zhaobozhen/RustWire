//! A point inspection is independent of the visible table and never pauses
//! a live plot. Don't let an old mouse position win a race with a fresh query.
use crate::{
    monitor::Origin,
    state::{Desktop, Page},
};
use gpui::{AppContext, Context};
use rustwire_core::{Entry, Filter, Sample};
use rustwire_glasswire::{Cancel, query};
use std::{sync::atomic::Ordering, time::Duration};

#[derive(PartialEq, Eq)]
struct Target {
    span: (i64, i64),
    bytes: (i64, i64),
    app: Option<i64>,
    host: Option<Vec<u8>>,
    port: Option<u16>,
    protocol: Option<i64>,
    sort: usize,
}

impl Target {
    fn new(p: Sample, f: &Filter, down: bool, up: bool) -> Self {
        Self {
            span: (p.time, p.end),
            bytes: (p.bytes_in, p.bytes_out),
            app: f.app,
            host: f.host.clone(),
            port: f.port,
            protocol: f.protocol,
            sort: match (down, up) {
                (true, false) => 1,
                (false, true) => 2,
                _ => 0,
            },
        }
    }
    fn filter(&self) -> Filter {
        Filter {
            start: self.span.0,
            end: self.span.1,
            width: 1,
            app: self.app,
            host: self.host.clone(),
            port: self.port,
            protocol: self.protocol,
            hosts: self.app.is_some(),
            sort: self.sort,
            // Name searches, paging and table sort do not change the plot.
            ..Default::default()
        }
    }
}

#[derive(Default)]
pub struct Probe {
    target: Option<Target>,
    stop: Cancel,
    pub rows: Vec<(Entry, f64)>,
}
impl Probe {
    pub fn clear(&mut self) {
        self.stop.store(true, Ordering::Relaxed);
        self.target = None;
        self.rows.clear();
    }
}

impl Desktop {
    pub fn refresh_probe(&mut self, cx: &mut Context<Self>) {
        let Some(point) = self.hover_sample().filter(|p| {
            self.drag.is_none()
                && (p.bytes_in > 0 || p.bytes_out > 0)
                && self.current.is_some()
                && matches!(self.page, Page::History | Page::Apps | Page::Hosts)
                && f32::from(self.chart_rect.get().size.height) >= 135.
        }) else {
            self.probe.clear();
            return;
        };
        let target = Target::new(point, &self.filter, self.show_down, self.show_up);
        if self.probe.target.as_ref() == Some(&target) {
            return;
        }
        self.probe.clear();
        if self.busy {
            return;
        }
        let Some(batch) = &self.current else { return };
        let source = batch.origin.clone();
        let f = target.filter();
        let expected = target.bytes;
        self.probe.target = Some(target);
        self.probe.stop = Cancel::default();
        let stop = self.probe.stop.clone();
        let guard = stop.clone();
        let executor = cx.background_executor().clone();
        let job = cx.background_spawn(async move {
            executor.timer(Duration::from_millis(105)).await;
            if stop.load(Ordering::Relaxed) {
                return None;
            }
            let v = match &source {
                Origin::Archive(path) => query::leaders(path, &f, &stop),
                _ => source.data(&f, &stop),
            }
            .ok()?;
            // A concurrent late write or compaction may have changed the bucket.
            if v.range != (f.start, f.end) || (v.rx, v.tx) != expected {
                return None;
            }
            Some(
                v.rows
                    .into_iter()
                    .filter_map(|e| {
                        let bytes = match f.sort {
                            1 => e.rx as f64,
                            2 => e.tx as f64,
                            _ => e.rx as f64 + e.tx as f64,
                        };
                        (bytes > 0.).then_some((e, bytes))
                    })
                    .take(5)
                    .collect::<Vec<_>>(),
            )
        });
        cx.spawn(async move |this, cx| {
            if let Some(rows) = job.await {
                let _ = this.update(cx, |s, cx| {
                    if !guard.load(Ordering::Relaxed) {
                        s.probe.rows = rows;
                        #[cfg(target_os = "macos")]
                        s.refresh_live_icons(cx);
                        cx.notify();
                    }
                });
            }
        })
        .detach();
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn probe_uses_the_plot_scope_not_the_ranking_page() {
        let f = Filter {
            app: Some(-9),
            protocol: Some(6),
            port: Some(8443),
            page: 3,
            ascending: true,
            sort: 3,
            search: "irrelevant".into(),
            ..Default::default()
        };
        let p = Sample {
            time: 10,
            end: 610,
            ..Default::default()
        };
        let q = Target::new(p, &f, false, true).filter();
        assert_eq!(
            (q.start, q.end, q.port, q.app, q.protocol),
            (10, 610, Some(8443), Some(-9), Some(6))
        );
        assert!(q.hosts && q.search.is_empty() && !q.ascending);
        assert_eq!((q.page, q.sort, q.width), (0, 2, 1));
        assert_eq!(Target::new(p, &f, true, true).filter().sort, 0);
        assert_eq!(Target::new(p, &f, true, false).filter().sort, 1);
    }
}
