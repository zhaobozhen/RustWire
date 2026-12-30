//! Resolve an IP Helper row into the database identity for this source.
//! A matching executable name is only a search accelerator, never identity.
use crate::{
    monitor::Origin,
    state::{Desktop, Page},
};
use anyhow::{Result, ensure};
use gpui::{AppContext, Context, Window};
use rustwire_collector::connections::Connection;
use rustwire_core::{Entry, Filter, Process, ip_blob};
use rustwire_glasswire::Cancel;
use std::{
    net::SocketAddr,
    sync::{Arc, atomic::Ordering},
};

#[derive(Clone, Copy, Debug)]
pub struct ConnectionScope {
    pub peer: Option<SocketAddr>,
    pub protocol: i64,
}
impl ConnectionScope {
    pub fn constrain(&self, f: &mut Filter, app_id: i64) {
        f.app = Some(app_id);
        f.host = self.peer.map(|p| ip_blob(p.ip().to_canonical()));
        f.port = self.peer.map(|p| p.port());
        f.protocol = Some(self.protocol);
        f.hosts = true;
        f.search.clear();
    }
    pub fn caption(&self, name: &str, f: &Filter) -> String {
        let proto = match f.protocol.unwrap_or(self.protocol) {
            6 => "TCP".to_owned(),
            17 => "UDP".to_owned(),
            other => format!("#{other}"),
        };
        let dest = match (self.peer, f.port) {
            (Some(mut peer), port) => {
                if let Some(port) = port {
                    peer.set_port(port);
                }
                format!("  {peer}")
            }
            (None, Some(port)) => format!("  :{port}"),
            _ => String::new(),
        };
        format!("{name} · {proto}{dest}")
    }
}

fn same_application(target: &Process, row: &Entry) -> bool {
    if row.app.is_none() {
        return false;
    }
    if target.path.is_empty() {
        return target.pid == 4 && row.name == "System" && row.detail.is_empty();
    }
    !row.detail.is_empty() && target.identity() == row.detail.replace('/', "\\").to_lowercase()
}

fn resolve(
    origin: &Origin,
    c: &Connection,
    bounds: (i64, i64),
    stop: &Cancel,
) -> Result<Option<Entry>> {
    let mut f = Filter {
        start: (bounds.1 - 3600).max(bounds.0),
        end: bounds.1,
        width: 1,
        search: c.app.name().to_owned(),
        ..Default::default()
    };
    loop {
        ensure!(!stop.load(Ordering::Relaxed), "已取消定位");
        let result = origin.data(&f, stop)?;
        if let Some(entry) = result
            .rows
            .into_iter()
            .find(|r| same_application(&c.app, r))
        {
            return Ok(Some(entry));
        }
        if !result.more {
            return Ok(None);
        }
        f.page += 1;
        ensure!(f.page < 64, "候选过多");
    }
}

impl Desktop {
    pub(crate) fn open_connection_history(&mut self, w: &Window, cx: &mut Context<Self>) {
        let Some(c) = self.connections.picked.clone() else {
            return;
        };
        let Some(bounds) = self
            .monitor
            .status
            .bounds
            .filter(|_| self.monitor.available)
        else {
            self.toast("应用历史需要后台服务", cx);
            return;
        };
        if c.app.path.is_empty() && c.app.pid != 4 {
            self.toast("缺少应用身份，不能仅凭 PID 匹配历史", cx);
            return;
        }
        let session = self.monitor.status.service_started;
        let origin = Origin::Native {
            legacy: self.monitor.legacy(),
        };
        let stop = Cancel::default();
        self.connections.cancel_lookup();
        self.connections.lookup = Some(stop.clone());
        let guard = stop.clone();
        let key = c.key.clone();
        let work = cx.background_spawn(async move { resolve(&origin, &c, bounds, &stop) });
        cx.spawn_in(w, async move |this, cx| {
            let result = work.await;
            let _ = this.update_in(cx, |s, w, cx| {
                if guard.load(Ordering::Relaxed)
                    || !s
                        .connections
                        .lookup
                        .as_ref()
                        .is_some_and(|v| Arc::ptr_eq(v, &guard))
                {
                    return;
                }
                s.connections.lookup = None;
                cx.notify();
                if s.page != Page::Connections
                    || !s.connections.picked.as_ref().is_some_and(|r| r.key == key)
                {
                    return;
                }
                if !s.monitor.available
                    || s.monitor.status.service_started != session
                    || s.monitor.status.bounds.is_none()
                {
                    s.toast("服务状态已发生变化，请重新定位", cx);
                    return;
                }
                let entry = match result {
                    Ok(Some(v)) => v,
                    Ok(None) => {
                        s.toast("最近一小时没有此应用的可归因流量", cx);
                        return;
                    }
                    Err(_) => {
                        s.toast("无法查询应用历史，请稍后重试", cx);
                        return;
                    }
                };
                let Some(id) = entry.app else { return };
                let scope = ConnectionScope {
                    peer: key.remote,
                    protocol: i64::from(key.protocol),
                };
                s.live(w, cx);
                scope.constrain(&mut s.filter, id);
                s.connection_scope = Some(scope);
                s.scope = Some(entry);
                s.preset(3600, cx);
            });
        })
        .detach();
        cx.notify()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn resolve_requires_the_exact_image_and_never_a_pid_or_basename() {
        let mut row = Entry {
            app: Some(7),
            name: "app.exe".into(),
            detail: r"C:\Tools\App.exe".into(),
            ..Default::default()
        };
        let mut process = Process {
            pid: 45,
            created: 11,
            path: "c:/tools/APP.EXE".into(),
        };
        assert!(same_application(&process, &row));
        process.path = "c:/Other/App.exe".into();
        assert!(!same_application(&process, &row));
        process.path.clear();
        row.detail.clear();
        assert!(!same_application(&process, &row));
        row.name = "System".into();
        process.pid = 4;
        assert!(same_application(&process, &row));
    }

    #[test]
    fn endpoint_scope_never_guesses_a_udp_peer() {
        let v = ConnectionScope {
            peer: None,
            protocol: 17,
        };
        let mut f = Filter::default();
        v.constrain(&mut f, 89);
        assert_eq!(
            (f.host.as_ref(), f.port, f.app, f.protocol),
            (None, None, Some(89), Some(17))
        );
        let v = ConnectionScope {
            peer: Some("[2001:db8::7]:8443".parse().unwrap()),
            protocol: 6,
        };
        v.constrain(&mut f, 54);
        assert_eq!(f.host, Some(ip_blob("2001:db8::7".parse().unwrap())));
        assert_eq!(v.caption("Tool", &f), "Tool · TCP  [2001:db8::7]:8443");
        f.port = Some(80);
        assert_eq!(v.caption("Tool", &f), "Tool · TCP  [2001:db8::7]:80");
    }
}
