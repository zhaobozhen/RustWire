use crate::{range, regular, shard_path};
use anyhow::{Context, Result, ensure};
use rusqlite::{Connection, OpenFlags, params, params_from_iter, types::Value};
use rustwire_core::{Detail, Entry, Filter, Gap, PAGE, Port, Sample, View, blob_ip};
use std::{
    collections::{BTreeMap, HashMap, HashSet},
    path::{Path, PathBuf},
    time::{Duration, Instant},
};

pub(crate) fn open(file: &Path) -> Result<Connection> {
    let conn = Connection::open_with_flags(
        file,
        OpenFlags::SQLITE_OPEN_READ_ONLY | OpenFlags::SQLITE_OPEN_NO_MUTEX,
    )?;
    conn.busy_timeout(Duration::from_secs(2))?;
    conn.execute_batch("PRAGMA trusted_schema=OFF;PRAGMA query_only=ON;")?;
    let start = Instant::now();
    conn.progress_handler(
        10000,
        Some(move || start.elapsed() > Duration::from_secs(10)),
    );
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
fn add(a: &mut i64, b: i64) -> Result<()> {
    ensure!(b >= 0, "出现负流量");
    *a = a.checked_add(b).context("统计数值溢出")?;
    Ok(())
}
fn conditions(f: &Filter, span: (i64, i64)) -> (String, Vec<Value>) {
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

impl Reader {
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
    pub fn coverage(&self) -> Result<Vec<(i64, i64)>> {
        let mut data: Vec<(i64, i64)> = Vec::new();
        for path in self.parts(0, i64::MAX)? {
            let db = open(&path)?;
            let mut s = db.prepare("SELECT t,step FROM coverage WHERE seconds>0 ORDER BY t")?;
            let mut rows = s.query([])?;
            while let Some(row) = rows.next()? {
                let (a, step): (i64, i64) = (row.get(0)?, row.get(1)?);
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
    pub fn query(&self, f: &Filter) -> Result<View> {
        let (bounds, span) = self.span(f)?;
        let mut view = View {
            bounds,
            range: span,
            points: vec![Sample::default(); f.width],
            ..Default::default()
        };
        let (a, z) = span;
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
        let (cond, args) = conditions(f, span);
        let data = self.dataset(span.0)?;
        let key = if f.hosts { "host" } else { "app" };
        let mut counts: HashMap<Key, (i64, i64)> = HashMap::new();
        for path in self.parts(a, z)? {
            let db = open(&path)?;
            db.execute_batch("BEGIN")?;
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
            let mut timeline=db.prepare(&format!("SELECT c.t,c.step,c.seconds,coalesce(b.rx,0),coalesce(b.tx,0) FROM coverage c LEFT JOIN
            (SELECT t,sum(rx) rx,sum(tx) tx FROM {data} WHERE {cond} GROUP BY t) b ON b.t=c.t
            WHERE c.t>=?1 AND c.t<?2 ORDER BY c.t"))?;
            let mut rows = timeline.query(params_from_iter(&args))?;
            while let Some(r) = rows.next()? {
                let t: i64 = r.get(0)?;
                let point = Point {
                    step: r.get(1)?,
                    observed: r.get(2)?,
                    rx: r.get(3)?,
                    tx: r.get(4)?,
                };
                ensure!(
                    point.observed > 0 && point.observed <= point.step,
                    "采样时长无效"
                );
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
        }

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
            if needle.is_empty()
                || row.name.to_lowercase().contains(&needle)
                || row.detail.to_lowercase().contains(&needle)
            {
                entries.push(row)
            }
        }
        entries.sort_unstable_by(|x, y| {
            let order = match f.sort {
                1 => x.rx.cmp(&y.rx),
                2 => x.tx.cmp(&y.tx),
                3 => x.name.cmp(&y.name),
                _ => (i128::from(x.rx) + i128::from(x.tx))
                    .cmp(&(i128::from(y.rx) + i128::from(y.tx))),
            };
            let dir = if f.ascending { order } else { order.reverse() };
            dir.then_with(|| x.app.cmp(&y.app))
                .then_with(|| x.host.cmp(&y.host))
        });
        view.matches = entries.len();
        view.more = view.matches > (f.page + 1) * PAGE;
        view.rows = entries.into_iter().skip(f.page * PAGE).take(PAGE).collect();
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
