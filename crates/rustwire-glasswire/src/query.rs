use crate::{Cancel, decode::address, source::open, watch};
use anyhow::{Context, Result, ensure};
use rusqlite::{Connection, params_from_iter, types::Value};
use std::path::Path;

#[derive(Clone, Debug, Default)]
pub struct Filter {
    pub start: i64,
    pub end: i64,
    pub width: usize,
    pub app: Option<i64>,
    pub host: Option<Vec<u8>>,
    pub protocol: Option<i64>,
    pub port: Option<u16>,
    pub ascending: bool,
    pub hosts: bool,
    pub page: usize,
    pub sort: usize,
    pub search: String,
}

#[derive(Clone, Debug, Default)]
pub struct Entry {
    pub name: String,
    pub detail: String,
    pub app: Option<i64>,
    pub host: Option<Vec<u8>>,
    pub rx: i64,
    pub tx: i64,
}
#[derive(Clone, Copy, Debug, Default)]
pub struct Sample {
    pub time: i64,
    pub end: i64,
    // The line preserves the peak of each direction. Amounts permit exact
    // averages over observed time, excluding gaps hidden inside one pixel.
    pub rx: f64,
    pub tx: f64,
    pub bytes_in: i64,
    pub bytes_out: i64,
    pub observed: i64,
    pub intervals: u32,
}
#[derive(Default)]
pub struct View {
    pub bounds: (i64, i64),
    pub range: (i64, i64),
    pub covered: i64,
    pub max_step: i64,
    pub matches: usize,
    pub rows: Vec<Entry>,
    pub icons: Vec<(i64, u32, Vec<u8>)>,
    pub points: Vec<Sample>,
    pub more: bool,
    pub rx: i64,
    pub tx: i64,
}
pub const PAGE: usize = 150;

fn conditions(f: &Filter, start: i64, end: i64) -> (String, Vec<Value>) {
    let mut args = vec![Value::Integer(start), Value::Integer(end)];
    let mut cond = String::from("timestamp>=?1 AND timestamp<?2");
    for (col, value) in [
        ("app_id", f.app.map(Value::Integer)),
        ("remote_host", f.host.clone().map(Value::Blob)),
        ("protocol", f.protocol.map(Value::Integer)),
        ("remote_port", f.port.map(|v| Value::Integer(i64::from(v)))),
    ] {
        if let Some(v) = value {
            args.push(v);
            cond += &format!(" AND {col}=?{}", args.len());
        }
    }
    (cond, args)
}

#[derive(Debug, Default)]
pub struct Detail {
    pub first: i64,
    pub end: i64,
    pub peers: usize,
    pub endpoints: Vec<Port>,
}
#[derive(Debug)]
pub struct Port {
    pub number: Option<i64>,
    pub protocol: Option<i64>,
    pub rx: i64,
    pub tx: i64,
}

/// Look only at the selected row, in the same interval and scope as the table.
/// GlassWire protocol IDs aren't guaranteed to be IANA protocol numbers.
pub fn detail(path: &Path, f: &Filter, entry: &Entry, cancel: &Cancel) -> Result<Detail> {
    ensure!(
        entry.app.is_some() || entry.host.is_some(),
        "未知端点没有可识别的明细"
    );
    let mut narrowed = f.clone();
    if let Some(id) = entry.app {
        narrowed.app = Some(id)
    }
    if let Some(address) = &entry.host {
        narrowed.host = Some(address.clone())
    }
    let db = open(path)?;
    watch(&db, cancel);
    let (cond, args) = conditions(&narrowed, f.start, f.end);
    let peer = if entry.app.is_some() {
        "remote_host"
    } else {
        "app_id"
    };
    let sql = format!(
        "SELECT MIN(timestamp),MAX(timestamp+step),COUNT(DISTINCT {peer}) FROM traffic WHERE {cond}"
    );
    let (first, end, peers) = db.query_row(&sql, params_from_iter(&args), |r| {
        Ok((r.get(0)?, r.get(1)?, r.get(2)?))
    })?;
    let sql=format!("SELECT remote_port,protocol,SUM(inbound_bytes) AS rx,SUM(outbound_bytes) AS tx
            FROM traffic WHERE {cond} GROUP BY remote_port,protocol ORDER BY SUM(inbound_bytes)+SUM(outbound_bytes) DESC,remote_port,protocol LIMIT 8");
    let mut stmt = db.prepare(&sql)?;
    let endpoints = stmt
        .query_map(params_from_iter(&args), |r| {
            Ok(Port {
                number: r.get(0)?,
                protocol: r.get(1)?,
                rx: r.get(2)?,
                tx: r.get(3)?,
            })
        })?
        .collect::<rusqlite::Result<Vec<_>>>()?;
    Ok(Detail {
        first,
        end,
        peers,
        endpoints,
    })
}

pub fn bounds(path: &Path) -> Result<(i64, i64)> {
    Ok(identity(path)?.1)
}

pub fn identity(path: &Path) -> Result<(String, (i64, i64))> {
    let db = open(path)?;
    ensure!(
        (2..=3).contains(&db.query_row("PRAGMA user_version", [], |r| r.get::<_, i64>(0))?),
        "历史库来自旧版本，请将完整备份导入新的文件"
    );
    let (key, a, b): (String, i64, i64) = db.query_row(
        "SELECT fingerprint,start_utc,end_utc FROM imports",
        [],
        |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)),
    )?;
    ensure!(
        key.len() == 64 && key.bytes().all(|b| b.is_ascii_hexdigit()),
        "历史库标识无效"
    );
    ensure!(a >= 0 && a < b && b <= 253402300800, "无效时间边界");
    Ok((key, (a, b)))
}

fn edge(db: &Connection, x: i64, end: bool) -> Result<i64> {
    let mut stmt = db.prepare(
        "SELECT timestamp,step FROM timeline WHERE timestamp<?1 ORDER BY timestamp DESC LIMIT 1",
    )?;
    let mut rows = stmt.query([x])?;
    if let Some(row) = rows.next()? {
        let t: i64 = row.get(0)?;
        let step: i64 = row.get(1)?;
        if t + step > x {
            return Ok(if end { t + step } else { t });
        }
    }
    Ok(x)
}

pub fn overview(path: &Path, width: usize) -> Result<Vec<Sample>> {
    let selected = Filter {
        width,
        ..Default::default()
    };
    Ok(load(path, &selected, &Cancel::default(), true)?.points)
}
pub fn query(path: &Path, f: &Filter, cancel: &Cancel) -> Result<View> {
    load(path, f, cancel, false)
}

fn load(path: &Path, f: &Filter, cancel: &Cancel, only_chart: bool) -> Result<View> {
    let bounds = bounds(path)?;
    let db = open(path)?;
    watch(&db, cancel);
    ensure!(f.end == 0 || f.start < f.end, "时间起点必须早于终点");
    let start = edge(&db, f.start.max(bounds.0), false)?;
    let end = edge(
        &db,
        if f.end == 0 {
            bounds.1
        } else {
            f.end.min(bounds.1)
        },
        true,
    )?;
    ensure!(start < end && start >= 0, "所选时间范围无效");
    let width = f.width.clamp(1, 8192);
    let mut view = View {
        bounds,
        range: (start, end),
        points: vec![Sample::default(); width],
        ..Default::default()
    };
    let (cond, args) = conditions(f, start, end);
    let all = args.len() == 2;
    let points = if all {
        "SELECT timestamp,step,rx,tx FROM timeline WHERE timestamp>=?1 AND timestamp<?2 ORDER BY timestamp".to_owned()
    } else {
        format!(
            "SELECT timestamp,step,SUM(inbound_bytes),SUM(outbound_bytes) FROM traffic WHERE {cond} GROUP BY timestamp,step ORDER BY timestamp"
        )
    };
    let mut stmt = db.prepare(&points)?;
    let mut rows = stmt.query(params_from_iter(&args))?;
    while let Some(r) = rows.next()? {
        let (t, s, rx, tx): (i64, i64, i64, i64) = (r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?);
        ensure!(
            t >= start && t < end && matches!(s, 1 | 30 | 600) && rx >= 0 && tx >= 0,
            "非法时间桶"
        );
        let pixel = (((t - start) * width as i64) / (end - start)) as usize;
        let p = &mut view.points[pixel];
        if p.end == 0 {
            p.time = t
        }
        ensure!(p.end <= t, "时间桶重叠");
        p.end = t + s;
        p.bytes_in = p.bytes_in.checked_add(rx).context("接收溢出")?;
        p.bytes_out = p.bytes_out.checked_add(tx).context("发送溢出")?;
        p.observed += s;
        p.intervals += 1;
        p.rx = p.rx.max(rx as f64 / s as f64);
        p.tx = p.tx.max(tx as f64 / s as f64);
        view.max_step = view.max_step.max(s);
        view.covered += s;
        view.rx = view.rx.checked_add(rx).context("接收溢出")?;
        view.tx = view.tx.checked_add(tx).context("发送溢出")?;
    }
    if only_chart {
        return Ok(view);
    }
    let key = if f.hosts { "remote_host" } else { "app_id" };
    let raw = format!(
        "SELECT {key} id,SUM(inbound_bytes) rx,SUM(outbound_bytes) tx FROM traffic WHERE {cond} GROUP BY {key}"
    );
    // Use whole periods only; the two edges retain exact raw-bucket semantics.
    let (period, table) = if f.hosts {
        (86400, "host_day")
    } else if end - start > 86400 * 30 && db.table_exists(None, "app_day")? {
        (86400, "app_day")
    } else {
        (3600, "app_hour")
    };
    let a = start.div_euclid(period) * period + i64::from(start % period != 0) * period;
    let b = end / period * period;
    let sums = if all && b > a && db.table_exists(None, table)? {
        format!("SELECT {key} id,SUM(rx) rx,SUM(tx) tx FROM (
        SELECT {key},rx,tx FROM {table} WHERE t>={a} AND t<{b}
        UNION ALL SELECT {key},inbound_bytes,outbound_bytes FROM traffic WHERE timestamp>=?1 AND timestamp<{a}
        UNION ALL SELECT {key},inbound_bytes,outbound_bytes FROM traffic WHERE timestamp>={b} AND timestamp<?2
    ) GROUP BY {key}")
    } else {
        raw
    };
    let order = match f.sort {
        1 => "rx",
        2 => "tx",
        3 if f.hosts => "id",
        3 => "(SELECT name FROM apps WHERE id=ranking.id) COLLATE NOCASE",
        _ => "rx+tx",
    };
    let direction = if f.ascending { "ASC" } else { "DESC" };
    let sql = format!("SELECT id,rx,tx FROM ({sums}) AS ranking ORDER BY {order} {direction},id");
    let mut stmt = db.prepare(&sql)?;
    let mut rows = stmt.query(params_from_iter(&args))?;
    let mut apps = db.prepare("SELECT name,path FROM apps WHERE id=?1")?;
    let mut dns = db.prepare("SELECT hostname FROM dns WHERE address=?1 ORDER BY hostname")?;
    let q = f.search.trim().to_lowercase();
    let mut skipped = f.page.saturating_mul(PAGE);
    while let Some(r) = rows.next()? {
        if cancel.load(std::sync::atomic::Ordering::Relaxed) {
            anyhow::bail!("已取消")
        }
        if q.is_empty() {
            view.matches += 1;
            if skipped > 0 {
                skipped -= 1;
                continue;
            }
            if view.rows.len() == PAGE {
                view.more = true;
                continue;
            }
        }
        let mut entry = Entry {
            rx: r.get(1)?,
            tx: r.get(2)?,
            ..Default::default()
        };
        if f.hosts {
            let host = r.get::<_, Option<Vec<u8>>>(0)?;
            if let Some(v) = &host {
                entry.name = address(v).unwrap_or_else(|| "未知端点".into());
                let mut aliases = Vec::new();
                let mut matching = None;
                for result in dns.query_map([v], |r| r.get::<_, String>(0))? {
                    let name = result?;
                    if !q.is_empty() && name.to_lowercase().contains(&q) {
                        matching = Some(name.clone())
                    }
                    if aliases.len() < 4 {
                        aliases.push(name)
                    } else if q.is_empty() {
                        break;
                    }
                }
                if let Some(hit) = matching
                    && !aliases.contains(&hit)
                {
                    aliases.insert(0, hit);
                }
                entry.detail = aliases.join(" · ");
            } else {
                entry.name = "未记录".into()
            }
            entry.host = host;
        } else {
            let id = r.get::<_, i64>(0)?;
            entry.app = Some(id);
            entry.name = format!("应用 #{id}");
            if let Some(app) = apps.query([id])?.next()? {
                entry.name = app.get(0)?;
                entry.detail = app.get(1)?;
            }
        }
        if !q.is_empty()
            && !entry.name.to_lowercase().contains(&q)
            && !entry.detail.to_lowercase().contains(&q)
        {
            continue;
        }
        if !q.is_empty() {
            view.matches += 1;
        }
        if skipped > 0 {
            skipped -= 1;
            continue;
        }
        if view.rows.len() == PAGE {
            view.more = true;
            continue;
        }
        view.rows.push(entry);
    }
    if !f.hosts && db.table_exists(None, "icons")? {
        let mut icons=db.prepare("SELECT side,bgra FROM icons WHERE id=? AND side BETWEEN 12 AND 64 AND length(bgra)=side*side*4")?;
        for id in view.rows.iter().filter_map(|e| e.app) {
            if let Some(r) = icons.query([id])?.next()? {
                view.icons.push((id, r.get(0)?, r.get(1)?));
            }
        }
    }
    Ok(view)
}

/// A compact coverage index. The client owns calendar/time-zone decisions.
/// Adjacent buckets can be collapsed without filling any gap.
pub fn coverage(path: &Path, cancel: &Cancel) -> Result<Vec<(i64, i64)>> {
    let db = open(path)?;
    watch(&db, cancel);
    let mut stmt = db.prepare("SELECT timestamp,step FROM timeline ORDER BY timestamp")?;
    let mut rows = stmt.query([])?;
    let mut intervals: Vec<(i64, i64)> = Vec::new();
    while let Some(row) = rows.next()? {
        let start = row.get::<_, i64>(0)?;
        let step = row.get::<_, i64>(1)?;
        ensure!(
            (0..253402300800).contains(&start) && matches!(step, 1 | 30 | 600),
            "历史时间桶无效"
        );
        if let Some((_, end)) = intervals.last_mut()
            && *end == start
        {
            *end += step;
        } else {
            intervals.push((start, start + step));
        }
    }
    Ok(intervals)
}
