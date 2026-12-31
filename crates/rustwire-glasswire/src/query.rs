use crate::{Cancel, decode::address, source::open, watch};
use anyhow::{Context, Result, ensure};
use rusqlite::{Connection, params_from_iter, types::Value};
use std::path::Path;

pub use rustwire_core::{Detail, Entry, Filter, PAGE, Port, Sample, View};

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
    overview_with_cancel(path, width, &Cancel::default())
}

pub fn overview_with_cancel(path: &Path, width: usize, stop: &Cancel) -> Result<Vec<Sample>> {
    let selected = Filter {
        width,
        ..Default::default()
    };
    Ok(load(path, &selected, stop, Projection::Timeline)?.points)
}

/// A query normally expands both edges to whole buckets. At a handoff to
/// another recorder, exclude the entire straddling bucket instead.
pub fn cutoff(path: &Path, boundary: i64) -> Result<i64> {
    let db = open(path)?;
    edge(&db, boundary, false)
}

pub fn timeline(path: &Path, f: &Filter, stop: &Cancel) -> Result<View> {
    load(path, f, stop, Projection::Timeline)
}

/// Only converted, published history. The caller has already selected whole
/// windows at source handoffs, before any application or host filtering.
pub fn export_interval(
    path: &Path,
    a: i64,
    z: i64,
    stop: &Cancel,
    mut emit: impl FnMut(rustwire_core::replication::Record) -> Result<()>,
) -> Result<()> {
    let db = open(path)?;
    watch(&db, stop);
    let mut sql = db.prepare(
        "SELECT t.timestamp,t.step,t.app_id,a.name,a.path,t.remote_host,
        t.remote_port,t.protocol,t.inbound_bytes,t.outbound_bytes FROM traffic t
        LEFT JOIN apps a ON a.id=t.app_id WHERE timestamp>=?1 AND timestamp<?2
        ORDER BY timestamp,t.rowid",
    )?;
    let mut names = db.prepare("SELECT hostname FROM dns WHERE address=? ORDER BY hostname")?;
    let mut rows = sql.query([a, z])?;
    let mut cache = std::collections::HashMap::new();
    while let Some(r) = rows.next()? {
        let raw: Option<Vec<u8>> = r.get(5)?;
        let host = raw
            .as_deref()
            .and_then(address)
            .and_then(|s| s.parse().ok());
        let mut aliases = Vec::new();
        if let Some(key) = raw
            && host.is_some()
        {
            if cache.len() > 8192 {
                cache.clear()
            }
            if !cache.contains_key(&key) {
                let values = names
                    .query_map([&key], |r| r.get::<_, String>(0))?
                    .collect::<rusqlite::Result<Vec<_>>>()?;
                cache.insert(key.clone(), values);
            }
            aliases.extend(cache[&key].iter().map(|s| (s.clone(), None)));
        }
        let step: i64 = r.get(1)?;
        emit(rustwire_core::replication::Record {
            t: r.get(0)?,
            step,
            observed: step,
            app: r.get(2)?,
            name: r.get::<_, Option<String>>(3)?.unwrap_or_default(),
            path: r.get::<_, Option<String>>(4)?.unwrap_or_default(),
            host,
            port: r.get(6)?,
            protocol: r.get(7)?,
            rx: r.get(8)?,
            tx: r.get(9)?,
            aliases,
            ..Default::default()
        })?;
    }
    Ok(())
}

/// The desktop merges complete rankings before applying its global page.
/// Keep image blobs out of the unpaged result.
pub fn ranking(path: &Path, f: &Filter, stop: &Cancel) -> Result<View> {
    ranking_with_aliases(path, f, stop, |_, _| false)
}

/// Retain a matching display alias even when it follows the usual four.
/// The desktop owns optional service names, not the imported history.
pub fn ranking_with_aliases(
    path: &Path,
    f: &Filter,
    stop: &Cancel,
    matches_alias: fn(&str, &str) -> bool,
) -> Result<View> {
    load(path, f, stop, Projection::Ranking(matches_alias))
}
pub fn query(path: &Path, f: &Filter, cancel: &Cancel) -> Result<View> {
    load(path, f, cancel, Projection::Full)
}

/// Tooltip reads need neither the other 145 rows nor their decoded icons.
pub fn leaders(path: &Path, f: &Filter, cancel: &Cancel) -> Result<View> {
    load(path, f, cancel, Projection::Leaders)
}

pub fn export_rows(path: &Path, f: &Filter, stop: &Cancel) -> Result<View> {
    load(path, f, stop, Projection::Export)
}
enum Projection {
    Export,
    Timeline,
    Ranking(fn(&str, &str) -> bool),
    Full,
    Leaders,
}

fn load(path: &Path, f: &Filter, cancel: &Cancel, projection: Projection) -> Result<View> {
    ensure!(
        !cancel.load(std::sync::atomic::Ordering::Relaxed),
        "查询已取消"
    );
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
    if matches!(projection, Projection::Timeline) {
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
    let limit = if matches!(projection, Projection::Ranking(_) | Projection::Export) {
        usize::MAX
    } else {
        PAGE
    };
    let mut skipped = f.page.saturating_mul(limit);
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
            if view.rows.len() == limit {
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
                    } else if !q.is_empty()
                        && matching.is_none()
                        && let Projection::Ranking(matches_alias) = projection
                        && matches_alias(&name, &q)
                    {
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
        if !matches!(projection, Projection::Ranking(_))
            && !q.is_empty()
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
        if view.rows.len() == limit {
            view.more = true;
            continue;
        }
        view.rows.push(entry);
        if matches!(projection, Projection::Leaders) && view.rows.len() == 5 {
            break;
        }
    }
    if matches!(projection, Projection::Full) && !f.hosts {
        view.icons = read_icons(&db, view.rows.iter().filter_map(|e| e.app))?;
    }
    Ok(view)
}

type Icon = (i64, u32, Vec<u8>);
pub fn icons(path: &Path, ids: &[i64], stop: &Cancel) -> Result<Vec<Icon>> {
    let db = open(path)?;
    watch(&db, stop);
    read_icons(&db, ids.iter().copied())
}

fn read_icons(db: &Connection, ids: impl Iterator<Item = i64>) -> Result<Vec<Icon>> {
    if !db.table_exists(None, "icons")? {
        return Ok(Vec::new());
    }
    let mut icons = db.prepare("SELECT side,bgra FROM icons WHERE id=? AND side BETWEEN 12 AND 64 AND length(bgra)=side*side*4")?;
    let mut result = Vec::new();
    for id in ids {
        if let Some(r) = icons.query([id])?.next()? {
            result.push((id, r.get(0)?, r.get(1)?));
        }
    }
    Ok(result)
}

/// A compact coverage index. The client owns calendar/time-zone decisions.
/// Adjacent buckets can be collapsed without filling any gap.
pub fn coverage(path: &Path, cancel: &Cancel) -> Result<Vec<(i64, i64)>> {
    ensure!(
        !cancel.load(std::sync::atomic::Ordering::Relaxed),
        "查询已取消"
    );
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
