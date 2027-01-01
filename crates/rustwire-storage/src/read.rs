use crate::{range, regular, shard_path};
use anyhow::{Context, Result, ensure};
use rusqlite::{Connection, OpenFlags, params, params_from_iter, types::Value};
use rustwire_core::{
    CoverageRun, Detail, Entry, Filter, Gap, OVERVIEW_WIDTH, Overview, Port, Sample, View, blob_ip,
};
use std::{
    collections::{BTreeMap, HashMap, HashSet},
    path::{Path, PathBuf},
    time::{Duration, Instant},
};

pub(crate) fn open(file: &Path) -> Result<Connection> {
    let mut conn = Connection::open_with_flags(
        file,
        OpenFlags::SQLITE_OPEN_READ_ONLY | OpenFlags::SQLITE_OPEN_NO_MUTEX,
    )?;
    conn.busy_timeout(Duration::from_secs(2))?;
    conn.execute_batch("PRAGMA trusted_schema=OFF;PRAGMA query_only=ON;")?;
    let start = Instant::now();
    conn.progress_handler(
        10000,
        Some(move || start.elapsed() > Duration::from_secs(10)),
    )?;
    Ok(conn)
}
pub struct Reader {
    root: PathBuf,
    pub(crate) db: Connection,
}
#[derive(PartialEq, Eq, Hash)]
enum Key {
    App(i64),
    Host(Vec<u8>),
}
#[derive(Default)]
struct Point {
    step: i64,
    observed: i64,
    rx: i64,
    tx: i64,
}
pub(crate) fn add(a: &mut i64, b: i64) -> Result<()> {
    ensure!(b >= 0, "出现负流量");
    *a = a.checked_add(b).context("统计数值溢出")?;
    Ok(())
}
pub(crate) fn extend_runs(
    runs: &mut Vec<CoverageRun>,
    t: i64,
    step: i64,
    observed: i64,
) -> Result<()> {
    let end = t.checked_add(step).context("采样时间超出范围")?;
    if let Some((a, z, n)) = runs.last_mut() {
        ensure!(*z <= t, "采样时间重叠");
        if *z == t && *z - *a == *n && step == observed {
            *z = end;
            *n = end - *a;
            return Ok(());
        }
    }
    ensure!(runs.len() < 80_000, "间断数量过多，无法返回概览");
    runs.push((t, end, observed));
    Ok(())
}

pub(crate) fn conditions(f: &Filter, span: (i64, i64)) -> (String, Vec<Value>) {
    let mut args = vec![Value::Integer(span.0), Value::Integer(span.1)];
    let mut cond = "t>=?1 AND t<?2".to_owned();
    for (column, val) in [
        ("app", f.app.map(Value::Integer)),
        ("host", f.host.clone().map(Value::Blob)),
        ("port", f.port.map(|v| Value::Integer(i64::from(v)))),
        ("proto", f.protocol.map(Value::Integer)),
    ] {
        if let Some(val) = val {
            args.push(val);
            cond += &format!(" AND {column}=?{}", args.len());
        }
    }
    (cond, args)
}

fn intersects_gap(gaps: &[(i64, i64)], a: i64, z: i64) -> bool {
    gaps.get(gaps.partition_point(|&(_, end)| end <= a))
        .is_some_and(|&(start, _)| start < z)
}

impl Reader {
    /// Local only. The desktop removes paths before constructing any network
    /// object. Read one bounded page without blocking the collection queue.
    pub fn export_page(
        &self,
        page: &rustwire_core::replication::ReadPage,
    ) -> Result<rustwire_core::replication::Page> {
        use rustwire_core::replication::{Cursor, Page, Record};
        page.validate()?;
        let (a, z) = (page.start, page.end);
        let Some(path) = self.parts(a, z)?.into_iter().next() else {
            return Ok(Page::default());
        };
        let db = open(&path)?;
        let cut: i64 = self.db.query_row(
            "SELECT legacy_before FROM capture_meta WHERE id=1",
            [],
            |r| r.get(0),
        )?;
        // Both arms are ordered by their primary keys; do not discard empty
        // coverage seconds, or seek using a projected (legacy TCP) address.
        let base = Cursor {
            t: a - 1,
            ..Default::default()
        };
        let k = page.after.as_ref().unwrap_or(&base);
        let offset = if page.after.is_none() { page.offset } else { 0 }; // pre-cursor clients
        let mut stmt=db.prepare(
            "SELECT f.t,f.step,c.seconds,f.app,f.host,f.port,f.proto,f.rx,f.tx
             FROM flow f CROSS JOIN coverage c ON c.t=f.t AND c.step=f.step
             WHERE (f.t,f.step,f.app,f.host,f.port,f.proto)>(?1,?2,?3,?4,?5,?6) AND f.t<?7
             UNION ALL
             SELECT c.t,c.step,c.seconds,NULL,NULL,NULL,NULL,NULL,NULL FROM coverage c
             WHERE c.t>?1 AND c.t<?7 AND NOT EXISTS(SELECT 1 FROM flow f WHERE f.t=c.t AND f.step=c.step)
             ORDER BY 1,2,4,5,6,7 LIMIT 257 OFFSET ?8")?;
        let mut rows = stmt.query(params![
            k.t, k.step, k.app, k.host, k.port, k.protocol, z, offset
        ])?;
        let mut raw = Vec::new();
        let mut ids = HashSet::new();
        let mut ips = HashSet::new();
        let mut more = false;
        while let Some(r) = rows.next()? {
            if raw.len() == 256 {
                more = true;
                break;
            }
            let mut row = Record {
                t: r.get(0)?,
                step: r.get(1)?,
                observed: r.get(2)?,
                app: r.get(3)?,
                ..Default::default()
            };
            ensure!(row.t >= a && row.t + row.step <= z, "时间桶跨越导出窗口");
            let mut key = Cursor {
                t: row.t,
                step: row.step,
                ..Default::default()
            };
            if let Some(id) = row.app {
                ids.insert(id);
                key.app = id;
                key.host = r.get(4)?;
                key.port = r.get(5)?;
                key.protocol = r.get(6)?;
                row.port = Some(key.port);
                row.protocol = Some(key.protocol);
                row.rx = r.get(7)?;
                row.tx = r.get(8)?;
                row.host = blob_ip(&key.host);
                if row.host.is_some() {
                    ips.insert(key.host.clone());
                }
            }
            raw.push((key, row));
        }
        let placeholders = |n| std::iter::repeat_n("?", n).collect::<Vec<_>>().join(",");
        let mut apps = HashMap::<i64, (String, String)>::new();
        if !ids.is_empty() {
            let mut q = self.db.prepare(&format!(
                "SELECT id,name,path FROM apps WHERE id IN ({})",
                placeholders(ids.len())
            ))?;
            let mut data = q.query(params_from_iter(ids))?;
            while let Some(r) = data.next()? {
                apps.insert(r.get(0)?, (r.get(1)?, r.get(2)?));
            }
        }
        let mut aliases = HashMap::<Vec<u8>, Vec<(String, Option<i64>)>>::new();
        if !ips.is_empty() {
            let mut q=self.db.prepare(&format!("SELECT host,name,seen FROM aliases WHERE seen>=? AND seen<? AND host IN ({}) ORDER BY host,name,seen", placeholders(ips.len())))?;
            let args = [Value::Integer(a - 300), Value::Integer(z)]
                .into_iter()
                .chain(ips.into_iter().map(Value::Blob));
            let mut data = q.query(params_from_iter(args))?;
            while let Some(r) = data.next()? {
                let names = aliases.entry(r.get(0)?).or_default();
                ensure!(names.len() < 2048, "单一地址的域名事件过多，已保留上次同步");
                names.push((r.get(1)?, r.get(2)?));
            }
        }
        let mut gaps = self
            .db
            .prepare("SELECT start,end FROM gaps WHERE end>? AND start<? ORDER BY start")?;
        let mut gaps = gaps.query([a, z])?;
        let mut gap = None::<(i64, i64)>;
        let mut out = Page::default();
        let mut bytes = 0;
        let mut last = None;
        let total = raw.len();
        for (n, (key, mut row)) in raw.into_iter().enumerate() {
            if bytes >= 512 * 1024 {
                out.next = Some(page.offset + n as u32);
                break;
            }
            while gap.is_none_or(|(_, end)| end <= row.t) {
                gap = Some(if let Some(g) = gaps.next()? {
                    (g.get(0)?, g.get(1)?)
                } else {
                    (i64::MAX, i64::MAX)
                });
            }
            row.partial = gap.is_some_and(|(start, _)| start < row.t + row.step);
            if !(row.t < cut && row.protocol == Some(6) && row.rx > 0 && row.tx == 0) {
                row.aliases = aliases.remove(&key.host).unwrap_or_default();
            }
            last = Some(key);
            if let Some(id) = row.app {
                (row.name, row.path) = apps.get(&id).context("缺少应用记录")?.clone();
                bytes += row.path.len()
                    + row.name.len()
                    + row
                        .aliases
                        .iter()
                        .map(|(name, _)| name.len() + 40)
                        .sum::<usize>();
                if row.t < cut && row.protocol == Some(6) && row.rx > 0 {
                    let tx = row.tx;
                    row.tx = 0;
                    let mut unknown = row;
                    let outgoing = if tx > 0 {
                        Some(Record {
                            rx: 0,
                            tx,
                            ..unknown.clone()
                        })
                    } else {
                        None
                    };
                    unknown.host = None;
                    unknown.port = None;
                    unknown.aliases.clear();
                    out.rows.push(unknown);
                    out.rows.extend(outgoing);
                    continue;
                }
            }
            out.rows.push(row);
        }
        if more && out.next.is_none() {
            out.next = Some(page.offset + total as u32);
        }
        if out.next.is_some() {
            out.cursor = last;
        }
        Ok(out)
    }
    pub fn open(root: &Path) -> Result<Self> {
        let active = crate::vault::active(root)?;
        let root = active.as_path();
        Ok(Self {
            root: root.to_owned(),
            db: open(&regular(root, "index.sqlite")?)?,
        })
    }
    pub fn bounds(&self) -> Result<Option<(i64, i64)>> {
        range(&self.db)
    }
    fn parts(&self, a: i64, z: i64) -> Result<Vec<PathBuf>> {
        let mut stmt = self
            .db
            .prepare("SELECT ym FROM months WHERE end>? AND start<? ORDER BY ym")?;
        stmt.query_map(params![a, z], |r| r.get::<_, i32>(0))?
            .map(|r| shard_path(&self.root, r?))
            .collect()
    }
    // A partial second still owns its bytes. It must not imply a complete
    // interval to clients that cannot represent a separate quality flag.
    fn gaps(&self) -> Result<Vec<(i64, i64)>> {
        let mut stmt = self
            .db
            .prepare("SELECT start,end FROM gaps ORDER BY start")?;
        let rows = stmt.query_map([], |r| Ok((r.get(0)?, r.get(1)?)))?;
        let mut spans = Vec::<(i64, i64)>::new();
        for row in rows {
            let (a, z) = row?;
            if let Some(last) = spans.last_mut()
                && last.1 >= a
            {
                last.1 = last.1.max(z);
            } else {
                ensure!(spans.len() < 80000, "间断数量过多，无法返回概览");
                spans.push((a, z));
            }
        }
        Ok(spans)
    }
    /// Compatibility for clients which can only represent precise ranges.
    /// Do not imply the entire bucket was observed when seconds < step.
    pub fn coverage(&self) -> Result<Vec<(i64, i64)>> {
        let mut data: Vec<(i64, i64)> = Vec::new();
        let gaps = self.gaps()?;
        for path in self.parts(0, i64::MAX)? {
            let db = open(&path)?;
            let mut s =
                db.prepare("SELECT t,step FROM coverage WHERE seconds=step AND step>0 ORDER BY t")?;
            let mut rows = s.query([])?;
            while let Some(row) = rows.next()? {
                let (a, step): (i64, i64) = (row.get(0)?, row.get(1)?);
                if intersects_gap(&gaps, a, a + step) {
                    continue;
                }
                if let Some(last) = data.last_mut()
                    && last.1 == a
                {
                    last.1 += step
                } else {
                    data.push((a, a + step))
                }
            }
        }
        Ok(data)
    }
    fn span(&self, f: &Filter) -> Result<((i64, i64), (i64, i64))> {
        f.validate()?;
        let bounds = self.bounds()?.context("尚未采集到流量")?;
        let mut a = f.start.max(bounds.0);
        let mut z = if f.end == 0 {
            bounds.1
        } else {
            f.end.min(bounds.1)
        };
        ensure!(a < z, "区间内没有记录");
        for path in self.parts(a, z)? {
            let db = open(&path)?;
            let mut stmt = db.prepare(
                "SELECT t,t+step FROM coverage WHERE t>=?1-3600 AND t<?1 AND t+step>?1 LIMIT 1",
            )?;
            if let Some(row) = stmt.query([a])?.next()? {
                a = row.get(0)?
            }
            if let Some(row) = stmt.query([z])?.next()? {
                z = row.get(1)?
            }
        }
        Ok((bounds, (a, z)))
    }

    // 0.2.0 recorded the local socket for received TCP data. Split old
    // mixed rows virtually, retaining bytes without asserting a remote peer.
    fn dataset(&self, start: i64) -> Result<String> {
        let cut: i64 = self.db.query_row(
            "SELECT legacy_before FROM capture_meta WHERE id=1",
            [],
            |r| r.get(0),
        )?;
        if cut <= start {
            return Ok("flow".into());
        }
        Ok(format!("(SELECT * FROM flow WHERE t>={cut} OR proto<>6
            UNION ALL SELECT t,step,app,host,port,proto,0,tx FROM flow WHERE t<{cut} AND proto=6 AND tx>0
            UNION ALL SELECT t,step,app,X'',-1,proto,rx,0 FROM flow WHERE t<{cut} AND proto=6 AND rx>0)"))
    }
    pub fn overview(&self) -> Result<Overview> {
        let mut runs = Vec::new();
        let f = Filter {
            width: OVERVIEW_WIDTH,
            ..Default::default()
        };
        let view = self.load(&f, Some(&mut runs))?;
        Ok(Overview {
            points: view.points,
            runs,
        })
    }
    pub fn query(&self, f: &Filter) -> Result<View> {
        self.load(f, None)
    }
    fn load(&self, f: &Filter, mut runs: Option<&mut Vec<CoverageRun>>) -> Result<View> {
        let (bounds, span) = self.span(f)?;
        let mut view = View {
            bounds,
            range: span,
            points: vec![Sample::default(); f.width],
            ..Default::default()
        };
        let (a, z) = span;
        let quality = if runs.is_some() {
            self.gaps()?
        } else {
            Vec::new()
        };
        if runs.is_none() {
            let mut gaps=self.db.prepare("SELECT start,end,reason FROM gaps WHERE end>?1 AND start<?2 ORDER BY start DESC LIMIT 1000")?;
            view.gaps = gaps
                .query_map(params![a, z], |r| {
                    Ok(Gap {
                        start: r.get(0)?,
                        end: r.get(1)?,
                        reason: r.get(2)?,
                    })
                })?
                .collect::<rusqlite::Result<_>>()?;
        }
        let (cond, args) = conditions(f, span);
        // No object grouping, DNS lookup or historical TCP re-projection
        // is necessary for the whole-source navigator.
        let data = if runs.is_some() {
            "flow".into()
        } else {
            self.dataset(span.0)?
        };
        let key = if f.hosts { "host" } else { "app" };
        let mut counts: HashMap<Key, (i64, i64)> = HashMap::new();
        let mut last_end = a;
        for path in self.parts(a, z)? {
            let db = open(&path)?;
            db.execute_batch("BEGIN")?;
            if runs.is_none() {
                let mut sql = db.prepare(&format!(
                    "SELECT {key},SUM(rx),SUM(tx) FROM {data} WHERE {cond} GROUP BY {key}"
                ))?;
                let mut rows = sql.query(params_from_iter(&args))?;
                while let Some(row) = rows.next()? {
                    let k = if f.hosts {
                        Key::Host(row.get(0)?)
                    } else {
                        Key::App(row.get(0)?)
                    };
                    let count = counts.entry(k).or_default();
                    add(&mut count.0, row.get(1)?)?;
                    add(&mut count.1, row.get(2)?)?;
                    ensure!(counts.len() <= 500_000, "对象过多，请缩小时间范围");
                }
            }
            // Both streams are ordered on the leading columns of the
            // WITHOUT ROWID keys. Do not materialize a month-sized LEFT JOIN:
            // besides the scratch space, it would silently hide orphan bytes.
            let mut traffic=db.prepare(&format!(
                "SELECT t,step,sum(rx),sum(tx) FROM {data} WHERE {cond} GROUP BY t,step ORDER BY t,step"
            ))?;
            let mut volumes = traffic.query_map(params_from_iter(&args), |r| {
                Ok((
                    r.get::<_, i64>(0)?,
                    r.get::<_, i64>(1)?,
                    r.get::<_, i64>(2)?,
                    r.get::<_, i64>(3)?,
                ))
            })?;
            let mut volume = volumes.next().transpose()?;
            let mut timeline =
                db.prepare("SELECT t,step,seconds FROM coverage WHERE t>=?1 AND t<?2 ORDER BY t")?;
            let mut rows = timeline.query([a, z])?;
            while let Some(r) = rows.next()? {
                let t: i64 = r.get(0)?;
                let mut point = Point {
                    step: r.get(1)?,
                    observed: r.get(2)?,
                    ..Default::default()
                };
                ensure!(
                    matches!(point.step, 1 | 30 | 600 | 3600)
                        && point.observed > 0
                        && point.observed <= point.step
                        && last_end <= t
                        && t <= z - point.step,
                    "采样时长无效或存在重叠"
                );
                last_end = t + point.step;
                if let Some((at, step, rx, tx)) = volume {
                    ensure!(at >= t, "流量记录缺少时间桶");
                    if at == t {
                        ensure!(step == point.step, "流量记录与时间桶精度不匹配");
                        point.rx = rx;
                        point.tx = tx;
                        volume = volumes.next().transpose()?;
                    }
                }
                if let Some(runs) = runs.as_deref_mut()
                    && (point.observed < point.step || !intersects_gap(&quality, t, t + point.step))
                {
                    extend_runs(runs, t, point.step, point.observed)?;
                }
                let col = &mut view.points[((t - a) * f.width as i64 / (z - a)) as usize];
                if col.end == 0 {
                    col.time = t
                }
                col.end = t + point.step;
                col.rx = col.rx.max(point.rx as f64 / point.observed as f64);
                col.tx = col.tx.max(point.tx as f64 / point.observed as f64);
                add(&mut col.bytes_in, point.rx)?;
                add(&mut col.bytes_out, point.tx)?;
                col.intervals += 1;
                col.observed += point.observed;
                view.covered += point.observed;
                view.max_step = view.max_step.max(point.step);
                add(&mut view.rx, point.rx)?;
                add(&mut view.tx, point.tx)?;
            }
            ensure!(volume.is_none(), "流量记录缺少末尾时间桶");
        }

        if runs.is_some() {
            return Ok(view);
        }
        let (mut rx, mut tx) = (0, 0);
        for &(down, up) in counts.values() {
            add(&mut rx, down)?;
            add(&mut tx, up)?;
        }
        ensure!((rx, tx) == (view.rx, view.tx), "流量分项与时间轴不一致");
        let mut apps = self.db.prepare("SELECT name,path FROM apps WHERE id=?")?;
        let needle = f.search.trim().to_lowercase();
        let mut entries = Vec::new();
        let mut aliases = self.db.prepare(
            "SELECT name,max(seen) stamp FROM aliases WHERE host=?1 AND seen>=?2 AND seen<?3
               GROUP BY name ORDER BY stamp DESC,name LIMIT 16",
        )?;
        for (key, (rx, tx)) in counts {
            let mut row = Entry {
                rx,
                tx,
                ..Default::default()
            };
            match key {
                Key::App(id) => {
                    row.app = Some(id);
                    (row.name, row.detail) =
                        apps.query_row([id], |r| Ok((r.get(0)?, r.get(1)?)))?;
                }
                Key::Host(raw) if raw.is_empty() => {
                    row.name = "未归因的 TCP 接收".into();
                    row.detail = "0.2.0 旧记录，不推断远端".into();
                }
                Key::Host(raw) => {
                    row.name = blob_ip(&raw).context("无效地址")?.to_string();
                    let names = aliases
                        .query_map(params![&raw, span.0 - 300, span.1], |r| {
                            Ok((r.get::<_, String>(0)?, r.get::<_, i64>(1)?))
                        })?
                        .collect::<rusqlite::Result<Vec<_>>>()?;
                    if !names.is_empty() {
                        row.detail = names
                            .into_iter()
                            .filter_map(|(name, t)| {
                                let dt = chrono::DateTime::from_timestamp(t, 0)?;
                                Some(format!(
                                    "{} · 系统 DNS {}",
                                    name,
                                    dt.with_timezone(&chrono::Local).format("%m-%d %H:%M")
                                ))
                            })
                            .collect::<Vec<_>>()
                            .join(" / ")
                    }
                    row.host = Some(raw);
                }
            }
            if row.matches_text(&needle) {
                entries.push(row)
            }
        }
        paginate(&mut view, f, entries);
        Ok(view)
    }

    pub fn detail(&self, f: &Filter, app: Option<i64>, host: Option<Vec<u8>>) -> Result<Detail> {
        let (_, span) = self.span(f)?;
        let mut selected = f.clone();
        selected.app = app.or(f.app);
        selected.host = host.or_else(|| f.host.clone());
        let (cond, args) = conditions(&selected, span);
        let data = self.dataset(span.0)?;
        let col = if app.is_some() { "host" } else { "app" };
        let mut endpoints = BTreeMap::new();
        let mut peers = HashSet::new();
        let mut first = i64::MAX;
        let mut end = 0;
        for path in self.parts(span.0, span.1)? {
            let db = open(&path)?;
            let mut stmt=db.prepare(&format!("SELECT {col},port,proto,min(t),max(t+step),sum(rx),sum(tx) FROM {data} WHERE {cond} GROUP BY {col},port,proto"))?;
            let mut rows = stmt.query(params_from_iter(&args))?;
            while let Some(r) = rows.next()? {
                let k = if app.is_some() {
                    Key::Host(r.get(0)?)
                } else {
                    Key::App(r.get(0)?)
                };
                if !matches!(&k, Key::Host(h) if h.is_empty()) {
                    peers.insert(k);
                }
                let port: i64 = r.get(1)?;
                let proto: i64 = r.get(2)?;
                let pair = endpoints.entry((port, proto)).or_insert((0, 0));
                first = first.min(r.get(3)?);
                end = end.max(r.get(4)?);
                add(&mut pair.0, r.get(5)?)?;
                add(&mut pair.1, r.get(6)?)?;
            }
        }
        ensure!(first < end, "没有对应流量");
        let mut endpoints = endpoints
            .into_iter()
            .map(|((port, proto), (rx, tx))| Port {
                number: (port >= 0).then_some(port),
                protocol: Some(proto),
                rx,
                tx,
            })
            .collect::<Vec<_>>();
        endpoints.sort_by_key(|p| std::cmp::Reverse(i128::from(p.rx) + i128::from(p.tx)));
        endpoints.truncate(8);
        Ok(Detail {
            first,
            end,
            peers: peers.len(),
            endpoints,
        })
    }
}

pub(crate) fn paginate(view: &mut View, f: &Filter, mut entries: Vec<Entry>) {
    entries.sort_unstable_by(|x, y| {
        let order = match f.sort {
            1 => x.rx.cmp(&y.rx),
            2 => x.tx.cmp(&y.tx),
            3 => x.name.cmp(&y.name),
            _ => (i128::from(x.rx) + i128::from(x.tx)).cmp(&(i128::from(y.rx) + i128::from(y.tx))),
        };
        let dir = if f.ascending { order } else { order.reverse() };
        dir.then_with(|| x.app.cmp(&y.app))
            .then_with(|| x.host.cmp(&y.host))
    });
    view.paginate(entries, f.page);
}
