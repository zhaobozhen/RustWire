//! Compatibility projection for the already running 0.2.0 service.
//! Its TCP inbound IP and port describe this machine, not the peer. Never
//! infer the missing peer or subtract one peak rate from a different peak.
use crate::call;
use crate::strings::legacy as text;
use anyhow::{Result, bail, ensure};
use rustwire_core::{Detail, Entry, Filter, PAGE, Port, Reply, Request, View};
use rustwire_glasswire::Cancel;
use std::{collections::HashMap, sync::atomic::Ordering};

fn history(f: &Filter) -> Result<View> {
    match call(Request::History(f.clone()))? {
        Reply::History(v) => Ok(v),
        _ => bail!(text::incompatible()),
    }
}
fn all(f: &Filter, stop: &Cancel) -> Result<View> {
    let mut filter = f.clone();
    filter.search.clear();
    filter.page = 0;
    let mut out = history(&filter)?;
    (filter.start, filter.end) = out.range;
    filter.width = 1;
    while out.more {
        ensure!(!stop.load(Ordering::Relaxed), text::cancelled());
        filter.page += 1;
        ensure!(filter.page <= 80, text::too_many_endpoints());
        let mut page = history(&filter)?;
        ensure!(
            (out.rx, out.tx, out.matches) == (page.rx, page.tx, page.matches),
            text::writing()
        );
        out.rows.append(&mut page.rows);
        out.more = page.more;
    }
    ensure!(out.rows.len() == out.matches, text::missing_page());
    Ok(out)
}

fn project(mut total: View, udp: View, f: &Filter) -> Result<View> {
    let restricted = f.host.is_some() || f.port.is_some();
    let known: HashMap<_, _> = udp
        .rows
        .into_iter()
        .map(|v| ((v.app, v.host), v.rx))
        .collect();
    let mut unknown = 0i64;
    for row in &mut total.rows {
        let rx = known
            .get(&(row.app, row.host.clone()))
            .copied()
            .unwrap_or(0);
        ensure!(rx <= row.rx, text::rx_changed());
        unknown += row.rx - rx;
        row.rx = rx;
    }
    ensure!(unknown == total.rx - udp.rx, text::retry_rx());
    total.rows.retain(|r| r.rx > 0 || r.tx > 0);
    if restricted {
        total.rx = udp.rx;
        if f.protocol == Some(6) {
            for p in &mut total.points {
                p.rx = 0.;
                p.bytes_in = 0;
            }
        } else {
            ensure!(
                total.range == udp.range && total.points.len() == udp.points.len(),
                text::changed_range()
            );
            for (p, u) in total.points.iter_mut().zip(udp.points) {
                p.rx = u.rx;
                p.bytes_in = u.bytes_in;
            }
        }
    } else if unknown > 0 {
        total.rows.push(Entry {
            name: text::unassigned_rx().into(),
            detail: text::no_inferred_peer().into(),
            rx: unknown,
            ..Default::default()
        });
    }
    let q = f.search.to_lowercase();
    total.rows.retain(|r| {
        q.is_empty() || r.name.to_lowercase().contains(&q) || r.detail.to_lowercase().contains(&q)
    });
    total.rows.sort_by(|a, b| {
        let dir = match f.sort {
            1 => a.rx.cmp(&b.rx),
            2 => a.tx.cmp(&b.tx),
            3 => a.name.cmp(&b.name),
            _ => (a.rx as u64 + a.tx as u64).cmp(&(b.rx as u64 + b.tx as u64)),
        };
        (if f.ascending { dir } else { dir.reverse() })
            .then_with(|| a.name.cmp(&b.name))
            .then_with(|| a.app.cmp(&b.app))
    });
    total.matches = total.rows.len();
    total.more = total.matches > (f.page + 1) * PAGE;
    total.rows = total
        .rows
        .into_iter()
        .skip(f.page * PAGE)
        .take(PAGE)
        .collect();
    Ok(total)
}

pub fn query(f: &Filter, stop: &Cancel) -> Result<View> {
    if f.protocol == Some(17) || (!f.hosts && f.host.is_none() && f.port.is_none()) {
        return history(f);
    }
    let total = all(f, stop)?;
    let udp = if f.protocol == Some(6) {
        View::default()
    } else {
        all(
            &Filter {
                start: total.range.0,
                end: total.range.1,
                protocol: Some(17),
                ..f.clone()
            },
            stop,
        )?
    };
    project(total, udp, f)
}

pub fn sanitize_detail(mut d: Detail, f: &Filter, e: &Entry, stop: &Cancel) -> Result<Detail> {
    if f.protocol == Some(17) {
        return Ok(d);
    }
    let mut missing = 0i64;
    for p in &mut d.endpoints {
        if p.protocol == Some(6) {
            missing += p.rx;
            p.rx = 0
        }
    }
    d.endpoints.retain(|p| p.rx != 0 || p.tx != 0);
    if e.app.is_some() && f.host.is_none() && f.port.is_none() && missing > 0 {
        d.endpoints.push(Port {
            number: None,
            protocol: Some(6),
            rx: missing,
            tx: 0,
        })
    }
    let related = Filter {
        app: e.app.or(f.app),
        host: e.host.clone().or_else(|| f.host.clone()),
        hosts: e.app.is_some(),
        search: String::new(),
        page: 0,
        width: 1,
        sort: 1,
        ascending: false,
        ..f.clone()
    };
    let view = query(&related, stop)?;
    d.peers = view.matches.saturating_sub(usize::from(
        view.rows
            .iter()
            .any(|v| v.host.is_none() && v.app.is_none()),
    ));
    Ok(d)
}
#[cfg(test)]
mod tests {
    use super::*;
    fn fixture() -> (View, View) {
        let host = |id: u8, rx, tx| Entry {
            host: Some(vec![192, 0, 2, id]),
            rx,
            tx,
            ..Default::default()
        };
        let mixed = View {
            rx: 190,
            tx: 42,
            rows: vec![host(1, 150, 0), host(2, 40, 42)],
            ..Default::default()
        };
        let udp = View {
            rx: 40,
            tx: 2,
            rows: vec![host(2, 40, 2)],
            ..Default::default()
        };
        (mixed, udp)
    }
    #[test]
    fn tcp_inbound_not_a_remote_endpoint() {
        let (mixed, udp) = fixture();
        let view = project(
            mixed,
            udp,
            &Filter {
                hosts: true,
                ..Default::default()
            },
        )
        .unwrap();
        assert_eq!((view.rx, view.tx, view.matches), (190, 42, 2));
        assert!(view.rows[0].host.is_none());
        assert_eq!(view.rows[0].rx, 150);
        assert_eq!((view.rows[1].rx, view.rows[1].tx), (40, 42));
    }
    #[test]
    fn port_filter_drops_unknown_tcp_inbound() {
        let (mixed, udp) = fixture();
        let view = project(
            mixed,
            udp,
            &Filter {
                hosts: true,
                port: Some(443),
                ..Default::default()
            },
        )
        .unwrap();
        assert_eq!((view.rx, view.tx, view.matches), (40, 42, 1));
    }
}
