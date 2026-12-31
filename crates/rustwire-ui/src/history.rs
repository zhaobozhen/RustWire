//! Read-only composition. Each time interval has exactly one owner, chosen
//! before any application, host, port or keyword filtering.
use crate::strings::choose;
use crate::{
    library::{Batch, Library},
    monitor::{Origin, Overview},
    state::Desktop,
};
use anyhow::{Context, Result, ensure};
use rustwire_core::{Contribution, Detail, Entry, Filter, View};
use rustwire_glasswire::{Cancel, query};
use std::{collections::HashMap, sync::atomic::Ordering};

type Span = (i64, i64);
pub type ImportedIcon = ((String, i64), u32, Vec<u8>);

impl Library {
    pub fn extent(&self, current: &Batch) -> Span {
        let (mut start, end) = current.bounds;
        if current.origin.accepts_imports() {
            for batch in self.batches.iter().filter(|b| !b.withdrawn) {
                start = start.min(batch.bounds.0);
            }
        }
        (start, end)
    }
}

impl Desktop {
    pub fn history(&self, current: &Batch) -> History {
        History::new(current, &self.library, self.scope.as_ref())
    }
}

struct Part {
    batch: Batch,
    until: i64,
}

impl Part {
    fn id(&self) -> Option<&str> {
        matches!(self.batch.origin, Origin::Archive(_)).then_some(self.batch.key.as_str())
    }

    fn end(&self) -> Result<i64> {
        if self.until < self.batch.bounds.1
            && let Origin::Archive(path) = &self.batch.origin
        {
            return query::cutoff(path, self.until);
        }
        Ok(self.until)
    }

    fn label(&self) -> String {
        match &self.batch.origin {
            Origin::Replica(r) => {
                if crate::strings::english() {
                    format!("Device · {}", r.name())
                } else {
                    format!("设备 · {}", r.name())
                }
            }
            Origin::Archive(_) => format!("GlassWire · {}", &self.batch.key[..8]),
            Origin::Native { .. } => "RustWire".into(),
            #[cfg(target_os = "macos")]
            Origin::Observed(_, kind) => {
                crate::strings::macos::observed(crate::strings::macos::source(*kind))
            }
        }
    }
}

pub struct History {
    parts: Vec<Part>,
    scope: Vec<Contribution>,
    bounds: Span,
}

impl History {
    pub fn new(current: &Batch, library: &Library, scope: Option<&Entry>) -> Self {
        let mut parts = vec![Part {
            batch: current.clone(),
            until: current.bounds.1,
        }];
        let mut before = current.bounds.0;
        // The library is ordered by descending end time. Each older backup
        // can only extend the left edge, never fill holes in a newer one.
        if current.origin.accepts_imports() {
            for batch in &library.batches {
                if !batch.withdrawn && batch.bounds.0 < before {
                    parts.push(Part {
                        batch: batch.clone(),
                        until: batch.bounds.1.min(before),
                    });
                    before = batch.bounds.0;
                }
            }
        }
        Self {
            parts,
            scope: scope.map(|s| s.contributions.clone()).unwrap_or_default(),
            bounds: library.extent(current),
        }
    }
    pub(crate) fn publishing_parts(&self) -> Result<Vec<(Batch, i64)>> {
        self.parts
            .iter()
            .map(|part| Ok((part.batch.clone(), part.end()?)))
            .collect()
    }

    fn requests<'a>(
        &'a self,
        f: &Filter,
        stop: &Cancel,
    ) -> Result<(Span, Vec<(&'a Part, Filter)>)> {
        let range = (
            f.start.max(self.bounds.0),
            if f.end == 0 {
                self.bounds.1
            } else {
                f.end.min(self.bounds.1)
            },
        );
        ensure!(
            range.0 < range.1,
            choose("时间范围无效", "Invalid time range")
        );
        let mut requests = Vec::new();
        for part in &self.parts {
            check(stop)?;
            let start = part.batch.bounds.0.max(range.0);
            if start >= part.until.min(range.1) {
                continue;
            }
            let mut q = f.clone();
            if f.app.is_some() || f.host.is_some() {
                if self.scope.is_empty() {
                    // Connection/event lookups only carry native identities.
                    if part.id().is_some() {
                        continue;
                    }
                } else {
                    let Some(key) = self.scope.iter().find(|k| k.batch.as_deref() == part.id())
                    else {
                        continue;
                    };
                    q.app = key.app;
                    q.host = key.host.clone();
                }
            }
            q.start = start;
            q.end = part.end()?.min(range.1);
            if q.start < q.end {
                requests.push((part, q));
            }
        }
        Ok((range, requests))
    }

    pub fn overview(&self, detailed: bool, stop: &Cancel) -> Result<Overview> {
        let mut points = Vec::new();
        let mut runs = Some(Vec::new());
        for part in self.parts.iter().rev() {
            check(stop)?;
            let (samples, coverage) = if let Origin::Archive(path) = &part.batch.origin
                && part.until < part.batch.bounds.1
            {
                let end = part.end()?;
                if end <= part.batch.bounds.0 {
                    continue;
                }
                let filter = Filter {
                    end,
                    width: rustwire_core::OVERVIEW_WIDTH,
                    ..Default::default()
                };
                let samples = query::timeline(path, &filter, stop)?.points;
                let runs = query::coverage(path, stop)?
                    .into_iter()
                    .filter(|(start, _)| *start < end)
                    .map(|(a, z)| (a, z.min(end), z.min(end) - a))
                    .collect();
                (samples, Some(runs))
            } else {
                part.batch.origin.overview(detailed, stop)?
            };
            points.extend(samples.into_iter().filter(|s| s.end > s.time));
            if let (Some(all), Some(next)) = (&mut runs, coverage) {
                all.extend(next);
            } else {
                runs = None;
            }
        }
        Ok((points, runs))
    }

    pub fn data(&self, f: &Filter, stop: &Cancel, leaders: bool) -> Result<View> {
        self.read(f, stop, leaders, false)
    }

    // Called only by the page buttons. Any other query (including a new
    // selection, device or refresh) starts a fresh snapshot.
    pub fn turn(&self, previous: &View, f: &Filter, stop: &Cancel) -> Result<View> {
        check(stop)?;
        let mut page = previous.clone();
        if previous.ranking.is_some() {
            page.select_page(f.page);
        } else if let Some(id) = previous.ticket {
            match ticket_page(id, f.page) {
                Ok(next) => {
                    page.rows = next.rows;
                    page.more = next.more;
                }
                Err(_) => return self.data(f, stop, false),
            }
        } else {
            return self.data(f, stop, false);
        }
        for item in &mut page.rows {
            if item.contributions.is_empty() {
                item.contributions.push(Contribution {
                    batch: None,
                    app: item.app,
                    host: item.host.clone(),
                    rx: item.rx,
                    tx: item.tx,
                });
            }
        }
        Ok(page)
    }
    /// Warm a little extra curve on either side of short windows. Reuse
    /// exactly the same source boundaries and object filters as a full read.
    pub fn preview(&self, mut f: Filter, stop: &Cancel) -> Result<View> {
        let pad = ((f.end - f.start) / 2).min(1800);
        f.start -= pad;
        f.end += pad;
        f.width = (f.width * 2).clamp(1, 8192);
        f.page = 0;
        f.search.clear();
        f.sort = 0;
        let (range, requests) = self.requests(&f, stop)?;
        let mut plot = View {
            range,
            ..Default::default()
        };
        for (part, q) in requests.into_iter().rev() {
            check(stop)?;
            let mut v = match &part.batch.origin {
                Origin::Archive(path) => query::timeline(path, &q, stop)?,
                origin => origin.data(&q, stop)?,
            };
            ensure!(
                v.range.1 <= part.until,
                choose(
                    "预览时间桶跨越记录边界",
                    "Preview crosses the source boundary"
                )
            );
            plot.points
                .extend(v.points.into_iter().filter(|p| p.time < p.end));
            plot.gaps.append(&mut v.gaps);
        }
        Ok(plot)
    }

    pub fn export_page(&self, f: &Filter, stop: &Cancel) -> Result<View> {
        // Mixed rankings are already fully materialized. Write them once
        // instead of querying every source again for each CSV page.
        self.read(f, stop, false, true)
    }

    fn read(&self, f: &Filter, stop: &Cancel, leaders: bool, export: bool) -> Result<View> {
        let (range, requests) = self.requests(f, stop)?;
        let mut view = View {
            bounds: self.bounds,
            range,
            ..Default::default()
        };
        // Service names are desktop-only: filter the full ranking before
        // pagination, including when an older service only knows raw DNS.
        let term = f.search.trim().to_lowercase();
        let by_service = f.hosts && crate::services::is_service_search(&term);
        let global = requests.len() > 1
            || by_service
            || (f.hosts && crate::endpoints::Kind::search(&term).is_some());
        let mut rows = Vec::new();
        for (part, mut q) in requests.into_iter().rev() {
            check(stop)?;
            if global {
                q.page = 0;
                // Ranking keeps all rows but needs the original term to
                // surface a matching backup DNS alias beyond the first four.
                if part.id().is_none() {
                    q.search.clear();
                }
                q.width = ((f.width as f64 * (q.end - q.start) as f64 / (range.1 - range.0) as f64)
                    .ceil() as usize)
                    .clamp(1, 8192);
            }
            let mut result = match &part.batch.origin {
                Origin::Archive(path) if by_service => {
                    query::ranking_with_aliases(path, &q, stop, crate::services::matches)?
                }
                Origin::Archive(path) if global => query::ranking(path, &q, stop)?,
                Origin::Archive(path) if export => query::export_rows(path, &q, stop)?,
                Origin::Archive(path) if leaders => query::leaders(path, &q, stop)?,
                origin => origin.data(&q, stop)?,
            };
            if part.id().is_some() {
                ensure!(
                    result.range.1 <= part.until,
                    choose(
                        "导入时间桶跨越本机记录边界",
                        "Imported interval overlaps local history"
                    )
                );
            }
            if global || export {
                if let Some(all) = result.ranking.take() {
                    result.rows = std::sync::Arc::unwrap_or_clone(all);
                    result.more = false;
                }
                // A live peer is paginated. Do not merge a truncated page or
                // count its timeline again while fetching the other rows.
                (q.start, q.end) = result.range;
                q.width = 1;
                while result.more {
                    check(stop)?;
                    q.page += 1;
                    let mut next = if let Some(ticket) = result.ticket {
                        ticket_page(ticket, q.page)?
                    } else {
                        part.batch.origin.data(&q, stop)?
                    };
                    ensure!(
                        !next.rows.is_empty()
                            && (result.range, result.rx, result.tx, result.matches)
                                == (next.range, next.rx, next.tx, next.matches),
                        choose("历史已变化，请重试", "History changed. Retry.")
                    );
                    result.rows.append(&mut next.rows);
                    result.more = next.more;
                }
                ensure!(
                    result.rows.len() == result.matches,
                    choose("排行分页不完整", "Incomplete ranking")
                );
            }
            for item in &mut result.rows {
                item.contributions.push(Contribution {
                    batch: part.id().map(str::to_owned),
                    app: item.app,
                    host: item.host.clone(),
                    rx: item.rx,
                    tx: item.tx,
                });
            }
            if !global {
                result.bounds = self.bounds;
                result.range = (range.0.min(result.range.0), range.1.max(result.range.1));
                return Ok(result);
            }
            view.range.0 = view.range.0.min(result.range.0);
            view.range.1 = view.range.1.max(result.range.1);
            view.covered = sum(view.covered, result.covered)?;
            view.max_step = view.max_step.max(result.max_step);
            view.rx = sum(view.rx, result.rx)?;
            view.tx = sum(view.tx, result.tx)?;
            view.points
                .extend(result.points.into_iter().filter(|p| p.time < p.end));
            view.gaps.extend(result.gaps);
            rows.extend(result.rows);
        }
        if global {
            ensure!(
                view.points
                    .windows(2)
                    .all(|pair| pair[0].end <= pair[1].time),
                choose("统计区间重叠", "Overlapping intervals")
            );
            merge_rows(&mut view, rows, f, stop, export)?;
        }
        Ok(view)
    }

    pub fn origin_for(&self, e: &Entry) -> &Origin {
        let batch = e.contributions.first().and_then(|p| p.batch.as_deref());
        &self
            .parts
            .iter()
            .find(|p| p.id() == batch)
            .unwrap_or(&self.parts[0])
            .batch
            .origin
    }

    pub fn icons(&self, v: &mut View, stop: &Cancel) -> Result<Vec<ImportedIcon>> {
        let mut images = Vec::new();
        let single = !v.icons.is_empty();
        for part in &self.parts {
            let Origin::Archive(path) = &part.batch.origin else {
                continue;
            };
            let ids: Vec<_> = v
                .rows
                .iter()
                .filter(|e| imported(e) == part.id())
                .filter_map(|e| e.app)
                .collect();
            if ids.is_empty() {
                continue;
            }
            let icons = if single {
                std::mem::take(&mut v.icons)
            } else {
                query::icons(path, &ids, stop)?
            };
            images.extend(
                icons
                    .into_iter()
                    .map(|(id, s, data)| ((part.batch.key.clone(), id), s, data)),
            );
        }
        Ok(images)
    }

    pub fn detail(&self, f: &Filter, e: &Entry, stop: &Cancel) -> Result<Vec<(String, Detail)>> {
        let mut details = Vec::new();
        for (part, q) in self.requests(f, stop)?.1 {
            if let Some(raw) = e
                .contributions
                .iter()
                .find(|v| v.batch.as_deref() == part.id())
            {
                let key = Entry {
                    app: raw.app,
                    host: raw.host.clone(),
                    ..Default::default()
                };
                let title = if e.contributions.len() > 1 {
                    format!(
                        "{} · {}",
                        part.label(),
                        crate::format::amount(raw.rx as f64 + raw.tx as f64)
                    )
                } else {
                    part.label()
                };
                details.push((title, part.batch.origin.detail(&q, &key, stop)?));
            }
        }
        ensure!(
            !details.is_empty(),
            choose(
                "此区间已无可查询的明细",
                "No details available for this interval"
            )
        );
        Ok(details)
    }

    pub fn source(&self, e: &Entry) -> String {
        self.parts
            .iter()
            .filter(|part| {
                e.contributions
                    .iter()
                    .any(|p| p.batch.as_deref() == part.id())
            })
            .map(Part::label)
            .collect::<Vec<_>>()
            .join(" + ")
    }
}

pub fn imported(e: &Entry) -> Option<&str> {
    e.contributions.first()?.batch.as_deref()
}

fn check(stop: &Cancel) -> Result<()> {
    ensure!(
        !stop.load(Ordering::Relaxed),
        choose("查询已取消", "Query cancelled")
    );
    Ok(())
}

fn sum(a: i64, b: i64) -> Result<i64> {
    ensure!(
        a >= 0 && b >= 0,
        choose("无效统计值", "Invalid traffic value")
    );
    a.checked_add(b)
        .context(choose("统计合计溢出", "Traffic total overflow"))
}

// Never compare source-local IDs or opaque host blobs across stores.
#[derive(Hash, Eq, PartialEq)]
enum Identity {
    WindowsPath(String),
    Ip(std::net::IpAddr),
}
fn identity(e: &Entry) -> Option<Identity> {
    if let Some(host) = &e.host {
        let ip = if imported(e).is_some() {
            rustwire_glasswire::decode::address(host)?.parse().ok()?
        } else {
            rustwire_core::blob_ip(host)?
        };
        return Some(Identity::Ip(ip.to_canonical()));
    }
    if e.app.is_some() && (cfg!(windows) || imported(e).is_some()) {
        let path = e.detail.replace('/', "\\");
        if path.as_bytes().get(1..3) == Some(b":\\") || path.starts_with("\\\\") {
            return Some(Identity::WindowsPath(path.to_lowercase()));
        }
    }
    None
}

fn ticket_page(ticket: u64, page: usize) -> Result<View> {
    let rustwire_core::Reply::History(v) =
        crate::call(rustwire_core::Request::HistoryPage { ticket, page })?
    else {
        anyhow::bail!(choose("排行已过期，请重试", "Ranking expired. Retry."))
    };
    ensure!(
        v.ticket == Some(ticket),
        choose("历史已变化，请重试", "History changed. Retry.")
    );
    Ok(v)
}
fn merge_rows(
    view: &mut View,
    rows: Vec<Entry>,
    f: &Filter,
    stop: &Cancel,
    export: bool,
) -> Result<()> {
    let mut merged: Vec<Entry> = Vec::new();
    let mut keys = HashMap::<Identity, usize>::new();
    // Local entries take precedence for display names and icons.
    for mut e in rows.into_iter().rev() {
        check(stop)?;
        if let Some(key) = identity(&e) {
            let slot = *keys.entry(key).or_insert(merged.len());
            if let Some(prior) = merged.get_mut(slot)
                && !prior
                    .contributions
                    .iter()
                    .any(|k| k.batch == e.contributions[0].batch)
            {
                prior.rx = sum(prior.rx, e.rx)?;
                prior.tx = sum(prior.tx, e.tx)?;
                if e.host.is_some() && !e.detail.is_empty() && prior.detail != e.detail {
                    if !prior.detail.is_empty() {
                        prior.detail.push_str(if imported(prior).is_some() {
                            " · "
                        } else {
                            " / "
                        });
                    }
                    if imported(prior).is_none() {
                        prior.detail.push_str(&e.detail.replace(" · ", " / "));
                    } else {
                        prior.detail.push_str(&e.detail);
                    }
                }
                prior.contributions.append(&mut e.contributions);
                continue;
            }
        }
        merged.push(e);
    }
    let term = f.search.trim().to_lowercase();
    if !term.is_empty() {
        let by_service = f.hosts && crate::services::is_service_search(&term);
        let kind = crate::endpoints::Kind::search(&term).filter(|_| f.hosts);
        merged.retain(|e| {
            e.matches_text(&term)
                || (by_service && crate::regions::matches_service(e, &term))
                || kind.is_some_and(|k| {
                    matches!(identity(e), Some(Identity::Ip(ip))
                    if crate::endpoints::lookup(ip).is_some_and(|tag| tag.kind == k))
                })
        });
    }
    merged.sort_by(|a, b| {
        let order = match f.sort {
            1 => a.rx.cmp(&b.rx),
            2 => a.tx.cmp(&b.tx),
            3 => a.name.cmp(&b.name),
            _ => (i128::from(a.rx) + i128::from(a.tx)).cmp(&(i128::from(b.rx) + i128::from(b.tx))),
        };
        let dir = if f.ascending { order } else { order.reverse() };
        dir.then_with(|| a.app.cmp(&b.app))
            .then_with(|| a.host.cmp(&b.host))
            .then_with(|| imported(a).cmp(&imported(b)))
    });
    view.matches = merged.len();
    if export {
        view.rows = merged;
        view.more = false;
        return Ok(());
    }
    view.paginate(merged, f.page);
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use rusqlite::{Connection, params};
    use rustwire_core::PAGE;

    fn fixture(dir: &std::path::Path, name: &str, id: i64, rows: &[(i64, i64, i64)]) -> Batch {
        let key = name.repeat(64);
        let path = dir.join(format!("glasswire-{key}.sqlite"));
        let db = Connection::open(&path).unwrap();
        db.execute_batch("PRAGMA user_version=3;
            CREATE TABLE imports(fingerprint,start_utc,end_utc);
            CREATE TABLE timeline(timestamp INTEGER PRIMARY KEY,step,rx,tx);
            CREATE TABLE traffic(timestamp,step,app_id,remote_host,remote_port,protocol,inbound_bytes,outbound_bytes);
            CREATE TABLE apps(id,name,path);
            CREATE TABLE dns(address,hostname);").unwrap();
        let &(t, step, _) = rows.last().unwrap();
        let bounds = (rows[0].0, t + step);
        db.execute(
            "INSERT INTO imports VALUES(?,?,?)",
            params![key, bounds.0, bounds.1],
        )
        .unwrap();
        db.execute(
            "INSERT INTO apps VALUES(?,'Example',?)",
            params![id, r"C:\Apps\Example.exe"],
        )
        .unwrap();
        for &(t, step, rx) in rows {
            db.execute("INSERT INTO timeline VALUES(?,?,?,1)", params![t, step, rx])
                .unwrap();
            db.execute(
                "INSERT INTO traffic VALUES(?,?,?,X'08011001',443,6,?,1)",
                params![t, step, id, rx],
            )
            .unwrap();
        }
        Batch {
            key,
            origin: Origin::Archive(path),
            bounds,
            withdrawn: false,
            size: 0,
        }
    }

    #[test]
    fn service_search_finds_a_fifth_alias_without_changing_identity_or_totals() {
        let tmp = tempfile::tempdir().unwrap();
        let batch = fixture(tmp.path(), "e", 1, &[(60, 30, 90)]);
        let Origin::Archive(path) = &batch.origin else {
            unreachable!()
        };
        let db = Connection::open(path).unwrap();
        for alias in ["a.test", "b.test", "c.test", "d.test", "i0.hdslb.com"] {
            db.execute("INSERT INTO dns VALUES(X'08011001',?)", [alias])
                .unwrap();
        }
        drop(db);
        let history = History::new(&batch, &Library::default(), None);
        let stop = Cancel::default();
        let mut f = Filter {
            width: 32,
            start: 60,
            end: 90,
            hosts: true,
            search: "哔哩".into(),
            ..Default::default()
        };
        let view = history.data(&f, &stop, false).unwrap();
        assert_eq!((view.rx, view.tx, view.matches), (90, 1, 1));
        let row = &view.rows[0];
        assert_eq!(row.host, Some(vec![8, 1, 16, 1]));
        let label = crate::regions::HostLabel::for_entry(history.origin_for(row), row, &f.search);
        assert_eq!(label.subtitle().as_ref(), "i0.hdslb.com");
        assert_eq!(label.service.unwrap().name, "哔哩哔哩");
        f.page = 1;
        assert!(history.data(&f, &stop, false).unwrap().rows.is_empty());
        f.search = "YouTube".into();
        let none = history.data(&f, &stop, false).unwrap();
        assert_eq!((none.rx, none.tx, none.matches), (90, 1, 0));
    }

    #[test]
    fn native_boundary_discards_crossing_buckets_even_when_native_is_filtered_out() {
        let tmp = tempfile::tempdir().unwrap();
        let archive = fixture(
            tmp.path(),
            "a",
            -1,
            &[(60, 30, 10), (90, 30, 20), (120, 30, 99), (150, 30, 99)],
        );
        let local = Batch {
            key: "native".into(),
            origin: Origin::Native { legacy: false },
            bounds: (125, 200),
            size: 0,
            withdrawn: false,
        };
        let lib = Library {
            batches: vec![archive.clone(), archive],
            ..Default::default()
        };
        let history = History::new(&local, &lib, None);
        let stop = Cancel::default();
        let mut f = Filter {
            width: 64,
            start: 60,
            end: 125,
            ..Default::default()
        };
        let old = history.data(&f, &stop, false).unwrap();
        let preview = history
            .preview(
                Filter {
                    start: 60,
                    end: 95,
                    ..f.clone()
                },
                &stop,
            )
            .unwrap();
        assert!(preview.rows.is_empty() && preview.icons.is_empty());
        assert!(preview.points.iter().all(|p| p.end <= 120));
        assert_eq!(
            (old.rx, old.tx, old.covered, old.bounds),
            (30, 2, 60, (60, 200))
        );
        assert_eq!(old.rows[0].app, Some(-1));
        f.start = 120;
        assert_eq!(history.data(&f, &stop, false).unwrap().rx, 0);
        f.end = 199;
        f.app = Some(-1);
        let scoped = History::new(&local, &lib, Some(&old.rows[0]));
        assert_eq!(scoped.data(&f, &stop, false).unwrap().rx, 0);
        let (_, queries) = history.requests(&f, &stop).unwrap();
        assert_eq!(queries.len(), 1);
        assert_eq!(queries[0].1.start, 125);
    }

    #[test]
    fn one_history_keeps_totals_overview_and_both_drill_directions_consistent() {
        let tmp = tempfile::tempdir().unwrap();
        let old = fixture(
            tmp.path(),
            "a",
            -9,
            &[(60, 30, 10), (90, 30, 20), (120, 30, 999)],
        );
        let new = fixture(tmp.path(), "b", 7, &[(125, 1, 30), (170, 1, 40)]);
        let mut lib = Library {
            batches: vec![new.clone(), old],
            ..Default::default()
        };
        let stop = Cancel::default();
        let f = Filter {
            width: 50,
            start: 60,
            end: 171,
            ..Default::default()
        };
        let history = History::new(&new, &lib, None);
        for hosts in [false, true] {
            let mut filter = Filter { hosts, ..f.clone() };
            let view = history.data(&filter, &stop, false).unwrap();
            let preview = history.preview(filter.clone(), &stop).unwrap();
            assert_eq!(
                preview.points.iter().map(|p| p.bytes_in).sum::<i64>(),
                view.rx
            );
            assert_eq!(
                (view.rx, view.tx, view.covered, view.matches),
                (100, 4, 62, 1)
            );
            let row = &view.rows[0];
            assert_eq!((row.rx, row.tx, row.contributions.len()), (100, 4, 2));
            assert_eq!(history.detail(&filter, row, &stop).unwrap().len(), 2);
            let scoped = History::new(&new, &lib, Some(row));
            filter.app = row.app;
            filter.host = row.host.clone();
            filter.hosts = !hosts;
            let drill = scoped.data(&filter, &stop, false).unwrap();
            assert_eq!((drill.rx, drill.tx, drill.matches), (100, 4, 1));
            assert_eq!(
                scoped.detail(&filter, &drill.rows[0], &stop).unwrap().len(),
                2
            );
        }
        let csv = tmp.path().join("merged.csv");
        assert_eq!(
            crate::manage::export(&history, f.clone(), &csv, &stop).unwrap(),
            1
        );
        let item = csv::Reader::from_path(csv)
            .unwrap()
            .records()
            .next()
            .unwrap()
            .unwrap();
        assert_eq!((&item[7], &item[8]), ("100", "4"));
        assert!(item[2].contains("aaaaaaaa") && item[2].contains("bbbbbbbb") && item[5].is_empty());
        let (points, runs) = history.overview(true, &stop).unwrap();
        assert_eq!(points.iter().map(|p| p.bytes_in).sum::<i64>(), 100);
        assert_eq!(runs.unwrap(), [(60, 120, 60), (125, 126, 1), (170, 171, 1)]);
        lib.batches[1].withdrawn = true;
        assert_eq!(
            History::new(&new, &lib, None)
                .data(&f, &stop, false)
                .unwrap()
                .rx,
            70
        );
        stop.store(true, Ordering::Relaxed);
        assert!(history.preview(f.clone(), &stop).is_err());
        assert!(history.data(&f, &stop, false).is_err());
    }

    #[test]
    fn global_sort_precedes_paging_and_opaque_ids_never_merge() {
        let mut rows = Vec::new();
        for i in 0..=PAGE {
            let mut e = Entry {
                app: Some(-1),
                name: "same".into(),
                rx: i as i64,
                ..Default::default()
            };
            e.contributions.push(Contribution {
                batch: Some(i.to_string()),
                app: e.app,
                host: None,
                rx: e.rx,
                tx: 0,
            });
            rows.push(e);
        }
        let mut v = View::default();
        let stop = Cancel::default();
        merge_rows(&mut v, rows.clone(), &Filter::default(), &stop, false).unwrap();
        assert_eq!(
            (v.matches, v.more, v.rows[0].rx),
            (PAGE + 1, true, PAGE as i64)
        );
        merge_rows(
            &mut v,
            rows,
            &Filter {
                page: 1,
                ..Default::default()
            },
            &stop,
            false,
        )
        .unwrap();
        assert_eq!((v.rows.len(), v.more, v.rows[0].rx), (1, false, 0));
        assert!(sum(i64::MAX, 1).is_err());
    }
}
