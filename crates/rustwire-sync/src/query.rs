//! Query a single authenticated generation. Only encrypted blocks persist.
//! Do not promote incomplete selections, or execute downloaded SQL.
use crate::{
    Replica, digest,
    model::{Counter, Flow, add},
    vault::{Session, check},
};
use anyhow::{Result, ensure};
use rustwire_core::{Detail, Entry, Filter, Gap, Overview, PAGE, Port, Sample, View, ip_blob};
use std::{
    collections::{BTreeMap, HashMap, HashSet},
    sync::atomic::{AtomicBool, Ordering},
};

impl Replica {
    /// Preflight a range before changing the active view. If a folder client
    /// delivered the manifest ahead of its blocks, use only a *complete*,
    /// previously readable cached version, never a mixture of revisions.
    pub fn prepare(&self, filter: &Filter, stop: &AtomicBool) -> Result<Self> {
        let Err(error) = self.query(filter, stop) else {
            return Ok(self.clone());
        };
        check(stop)?;
        if self.manifest.parent.is_empty() {
            return Err(error);
        }
        let session = Session::new(&self.profile, stop)?;
        let Ok(bytes) = session.cache.0.query_row(
            "SELECT body FROM previous WHERE device=?",
            [format!("{}:{}", self.device(), self.channel)],
            |r| r.get::<_, Vec<u8>>(0),
        ) else {
            return Err(error);
        };
        let (hash, manifest): (String, crate::model::Commit) =
            self.profile.unseal("local", &bytes)?;
        manifest.validate()?;
        ensure!(
            manifest.device == self.device()
                && manifest.seq < self.manifest.seq
                && (manifest.seq + 1 != self.manifest.seq || hash == self.manifest.parent),
            "上一版本不匹配"
        );
        let mut offline = (*self.profile).clone();
        offline.paused = true;
        let older = Self {
            profile: std::sync::Arc::new(offline),
            manifest: std::sync::Arc::new(manifest),
            revision: hash,
            pinned: std::sync::Arc::default(),
            channel: self.channel,
        };
        if older.segments().next().is_none()
            || older.bounds().0 > filter.start
            || older.bounds().1 < filter.end
        {
            return Err(error);
        }
        // Do not resurrect a withdrawn source or a deleted time range.
        let mut active = self.segments().peekable();
        for old in older.segments().filter(|s| {
            s.stats.end > filter.start && (filter.end == 0 || s.stats.start < filter.end)
        }) {
            while active.peek().is_some_and(|s| s.until <= old.from) {
                active.next();
            }
            if active.peek().is_none_or(|s| {
                s.source != old.source
                    || s.from > old.from
                    || s.until < old.until
                    || s.stats.observed < old.stats.observed
            }) {
                return Err(error);
            }
        }
        older.query(filter, stop)?;
        Ok(older)
    }
    pub fn overview(&self, stop: &AtomicBool) -> Result<Overview> {
        let mut result = Overview::default();
        for seg in self.segments() {
            check(stop)?;
            let s = &seg.stats;
            result.points.push(Sample {
                time: s.start,
                end: s.end,
                rx: s.peak_rx as f64,
                tx: s.peak_tx as f64,
                bytes_in: s.rx,
                bytes_out: s.tx,
                observed: s.observed,
                intervals: 1,
            });
            result.runs.extend_from_slice(&s.runs);
        }
        Ok(result)
    }

    fn visit(
        &self,
        a: i64,
        z: i64,
        stop: &AtomicBool,
        mut candidates: impl FnMut(&Flow),
        mut row: impl FnMut(&Flow) -> Result<()>,
    ) -> Result<()> {
        let mut session = Session::new(&self.profile, stop)?;
        for seg in self
            .segments()
            .filter(|s| s.stats.start < z && s.stats.end > a)
        {
            let mut proof = Counter::default();
            for pack in &seg.packs {
                let bytes = session.fetch(&pack.hash)?;
                let (device, channel, start, rows): (String, u8, i64, Vec<Flow>) =
                    self.profile.unseal("rows", &bytes)?;
                ensure!(
                    device == self.device()
                        && channel == self.channel
                        && start == seg.from
                        && bytes.len() as u64 == pack.size
                        && rows.len() == pack.rows
                        && digest(&serde_json::to_vec(&rows)?) == pack.content,
                    "历史块与清单不匹配"
                );
                for item in &rows {
                    check(stop)?;
                    proof.append(item)?;
                    if !item.names.is_empty() {
                        candidates(item);
                    }
                    if item.t < z && item.t + item.step > a {
                        row(item)?;
                    }
                }
            }
            ensure!(proof.finish() == seg.stats, "历史对账未通过");
        }
        Ok(())
    }

    pub fn query(&self, f: &Filter, stop: &AtomicBool) -> Result<View> {
        let bounds = self.bounds();
        let (a, z) = (
            bounds.0.max(f.start),
            if f.end == 0 {
                bounds.1
            } else {
                bounds.1.min(f.end)
            },
        );
        ensure!(a < z && (1..=8192).contains(&f.width), "无效查询范围");
        let mut view = View {
            bounds,
            range: (a, z),
            ..Default::default()
        };
        let mut entries = HashMap::<(Option<i64>, Option<Vec<u8>>), Entry>::new();
        let mut names = HashMap::<Vec<u8>, BTreeMap<String, Option<i64>>>::new();
        let mut previous = None;
        let mut bucket = Sample::default();
        let mut elapsed = 0;
        let mut last_end = a;
        let push = |v: &mut View, b: &Sample, us: i64| -> Result<()> {
            if b.intervals == 0 {
                return Ok(());
            }
            let x = ((b.time - a).max(0) * f.width as i64 / (z - a)) as usize;
            if v.points.last().is_none_or(|p| {
                p.end != b.time || ((p.time - a).max(0) * f.width as i64 / (z - a)) as usize != x
            }) {
                v.points.push(Sample {
                    time: b.time,
                    ..Default::default()
                });
            }
            let p = v.points.last_mut().unwrap();
            p.end = b.end;
            p.observed += b.observed;
            p.intervals += 1;
            let seconds = if us > 0 {
                us as f64 / 1e6
            } else {
                b.observed as f64
            };
            p.rx = p.rx.max(b.bytes_in as f64 / seconds);
            p.tx = p.tx.max(b.bytes_out as f64 / seconds);
            add(&mut p.bytes_in, b.bytes_in)?;
            add(&mut p.bytes_out, b.bytes_out)?;
            Ok(())
        };
        self.visit(
            a,
            z,
            stop,
            |r| {
                // Timed DNS events belong to the IP and segment, not to the
                // particular traffic row carrying them over the wire.
                if f.hosts
                    && let Some(ip) = r.ip
                {
                    let aliases = names.entry(ip_blob(ip)).or_default();
                    for (name, time) in &r.names {
                        if time.is_none_or(|t| t >= a - 300 && t < z) {
                            let seen = aliases.entry(name.clone()).or_default();
                            *seen = (*seen).max(*time);
                        }
                    }
                }
            },
            |r| {
                if previous != Some(r.t) {
                    push(&mut view, &bucket, elapsed)?;
                    if r.t > last_end {
                        gap(&mut view, last_end, r.t, "无记录");
                    }
                    if r.partial {
                        gap(&mut view, r.t, r.t + r.step, "部分记录");
                    }
                    last_end = r.t + r.step;
                    previous = Some(r.t);
                    view.range.0 = view.range.0.min(r.t);
                    view.range.1 = view.range.1.max(last_end);
                    bucket = Sample {
                        time: r.t,
                        end: last_end,
                        observed: r.observed,
                        intervals: 1,
                        ..Default::default()
                    };
                    elapsed = r.elapsed_us;
                    view.covered += r.observed;
                    view.max_step = view.max_step.max(r.step);
                }
                if !selected(r, f) || r.app.is_none() {
                    return Ok(());
                }
                add(&mut bucket.bytes_in, r.rx)?;
                add(&mut bucket.bytes_out, r.tx)?;
                add(&mut view.rx, r.rx)?;
                add(&mut view.tx, r.tx)?;
                let key = if f.hosts {
                    (None, r.ip.map(ip_blob))
                } else {
                    (r.app, None)
                };
                let e = entries.entry(key.clone()).or_insert_with(|| Entry {
                    name: if f.hosts {
                        r.ip.map_or_else(|| "未记录".into(), |ip| ip.to_string())
                    } else {
                        r.name.clone()
                    },
                    app: key.0,
                    host: key.1,
                    ..Default::default()
                });
                add(&mut e.rx, r.rx)?;
                add(&mut e.tx, r.tx)?;
                ensure!(entries.len() <= 500_000, "对象过多，请缩小范围");
                Ok(())
            },
        )?;
        push(&mut view, &bucket, elapsed)?;
        if last_end < z {
            gap(&mut view, last_end, z, "无记录");
        }
        let q = f.search.trim().to_lowercase();
        for mut e in entries.into_values() {
            if let Some(ip) = &e.host
                && let Some(aliases) = names.remove(ip)
            {
                let mut ordered = aliases.into_iter().collect::<Vec<_>>();
                ordered.sort_by_key(|(_, stamp)| std::cmp::Reverse(*stamp));
                if ordered.iter().all(|(_, time)| time.is_some()) {
                    ordered.truncate(16);
                }
                e.detail = ordered
                    .into_iter()
                    .map(|(name, time)| {
                        if let Some(t) = time.and_then(|t| chrono::DateTime::from_timestamp(t, 0)) {
                            format!(
                                "{} · 系统 DNS {}",
                                name,
                                t.with_timezone(&chrono::Local).format("%m-%d %H:%M")
                            )
                        } else {
                            name
                        }
                    })
                    .collect::<Vec<_>>()
                    .join(" / ");
            }
            if e.matches_text(&q) {
                view.rows.push(e);
            }
        }
        view.rows.sort_by(|x, y| {
            let order = match f.sort {
                1 => x.rx.cmp(&y.rx),
                2 => x.tx.cmp(&y.tx),
                3 => x.name.cmp(&y.name),
                _ => (i128::from(x.rx) + i128::from(x.tx))
                    .cmp(&(i128::from(y.rx) + i128::from(y.tx))),
            };
            (if f.ascending { order } else { order.reverse() })
                .then_with(|| x.app.cmp(&y.app))
                .then_with(|| x.host.cmp(&y.host))
        });
        check(stop)?;
        if !self.profile.paused && !self.pinned.load(Ordering::Acquire) {
            // Never let a late query promote a stale manifest over a newer one.
            let session = Session::new(&self.profile, stop)?;
            let db = &session.cache.0;
            let body: Vec<u8> = db.query_row(
                "SELECT body FROM accepted WHERE device=?",
                [self.device()],
                |r| r.get(0),
            )?;
            let (id, _): (String, crate::model::Commit) = self.profile.unseal("local", &body)?;
            if id == self.revision {
                db.execute("INSERT OR REPLACE INTO previous SELECT ?1,body FROM accepted WHERE device=?2 AND body=?3",rusqlite::params![format!("{}:{}", self.device(),self.channel),self.device(),body])?;
                self.pinned.store(true, Ordering::Release);
            }
        }
        view.matches = view.rows.len();
        let offset = f.page.saturating_mul(PAGE);
        view.more = view.matches > offset.saturating_add(PAGE);
        view.rows = view.rows.into_iter().skip(offset).take(PAGE).collect();
        Ok(view)
    }

    pub fn detail(&self, f: &Filter, e: &Entry, stop: &AtomicBool) -> Result<Detail> {
        let mut detail = Detail {
            first: i64::MAX,
            ..Default::default()
        };
        let mut peers = HashSet::new();
        let mut ports = BTreeMap::new();
        self.visit(
            f.start,
            if f.end == 0 { self.bounds().1 } else { f.end },
            stop,
            |_| {},
            |r| {
                if r.app.is_none()
                    || !selected(r, f)
                    || e.app.is_some_and(|v| r.app != Some(v))
                    || e.host
                        .as_ref()
                        .is_some_and(|v| r.ip.map(ip_blob).as_ref() != Some(v))
                {
                    return Ok(());
                }
                detail.first = detail.first.min(r.t);
                detail.end = detail.end.max(r.t + r.step);
                if e.app.is_some() {
                    if r.ip.is_some() {
                        peers.insert((None, r.ip));
                    }
                } else {
                    peers.insert((r.app, None));
                }
                let port = ports.entry((r.port, r.protocol)).or_insert(Port {
                    number: r.port,
                    protocol: r.protocol,
                    rx: 0,
                    tx: 0,
                });
                add(&mut port.rx, r.rx)?;
                add(&mut port.tx, r.tx)?;
                Ok(())
            },
        )?;
        ensure!(detail.first < detail.end, "所选对象没有可用明细");
        detail.peers = peers.len();
        detail.endpoints = ports.into_values().collect();
        detail
            .endpoints
            .sort_by_key(|p| std::cmp::Reverse(i128::from(p.rx) + i128::from(p.tx)));
        detail.endpoints.truncate(8);
        Ok(detail)
    }
}
fn gap(v: &mut View, start: i64, end: i64, reason: &str) {
    if let Some(last) = v.gaps.last_mut()
        && last.end == start
        && last.reason == reason
    {
        last.end = end;
    } else if v.gaps.len() < 1000 {
        v.gaps.push(Gap {
            start,
            end,
            reason: reason.into(),
        });
    }
}
fn selected(r: &Flow, f: &Filter) -> bool {
    f.app.is_none_or(|id| r.app == Some(id))
        && f.host
            .as_ref()
            .is_none_or(|v| r.ip.map(ip_blob).as_ref() == Some(v))
        && f.protocol.is_none_or(|v| r.protocol == Some(v))
        && f.port.is_none_or(|v| r.port == Some(i64::from(v)))
}
