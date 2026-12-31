//! Resolve a connection into the database identity for its source.
//! A matching executable name is only a search accelerator, never identity.
use crate::strings::connections as text;
use crate::{
    monitor::Origin,
    state::{Desktop, Page},
};
use anyhow::{Result, ensure};
use gpui::{AppContext, Context, Window};
use rustwire_collector::connections::{Connection, SnapshotSource};
#[cfg(target_os = "macos")]
use rustwire_core::observation::TrafficKind;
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

fn same_application(source: SnapshotSource, target: &Process, row: &Entry) -> bool {
    if row.app.is_none() {
        return false;
    }
    if source == SnapshotSource::MacNettop {
        return target.created != 0 && target.path.starts_with('/') && target.path == row.detail;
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
        search: c.app_name().to_owned(),
        ..Default::default()
    };
    if c.key.source == SnapshotSource::MacNettop {
        f.host = c.key.remote.map(|peer| ip_blob(peer.ip().to_canonical()));
        f.port = c.key.remote.map(|peer| peer.port());
        f.protocol = Some(c.key.protocol.into());
    }
    loop {
        ensure!(!stop.load(Ordering::Relaxed), text::lookup_cancelled());
        let result = origin.data(&f, stop)?;
        if let Some(entry) = result
            .rows
            .into_iter()
            .find(|r| same_application(c.key.source, &c.app, r))
        {
            return Ok(Some(entry));
        }
        if !result.more {
            return Ok(None);
        }
        f.page += 1;
        ensure!(f.page < 64, text::too_many_candidates());
    }
}

impl Desktop {
    pub(crate) fn has_connection_history(&self) -> bool {
        #[cfg(target_os = "macos")]
        {
            self.monitor.record.latest.bounds.is_some()
        }
        #[cfg(windows)]
        {
            self.monitor.available
        }
    }

    pub(crate) fn open_connection_history(&mut self, w: &Window, cx: &mut Context<Self>) {
        let Some(c) = self.connections.picked.clone() else {
            return;
        };
        #[cfg(windows)]
        let Some(bounds) = self
            .monitor
            .status
            .bounds
            .filter(|_| self.monitor.available)
        else {
            self.toast(crate::strings::windows::service_required(), cx);
            return;
        };
        #[cfg(target_os = "macos")]
        let Some(bounds) = self.monitor.record.latest.bounds else {
            self.toast(crate::strings::macos::enable_recording(), cx);
            return;
        };
        let known = match c.key.source {
            SnapshotSource::MacNettop => {
                c.app.created != 0 && c.app.created == c.key.birth && c.app.path.starts_with('/')
            }
            SnapshotSource::WindowsIpHelper => !c.app.path.is_empty() || c.app.pid == 4,
        };
        if !known {
            self.toast(text::missing_identity(), cx);
            return;
        }
        #[cfg(windows)]
        let session = self.monitor.status.service_started;
        #[cfg(windows)]
        let origin = Origin::Native {
            legacy: self.monitor.legacy(),
        };
        #[cfg(target_os = "macos")]
        let kind = TrafficKind::identify(c.key.local, c.key.remote);
        #[cfg(target_os = "macos")]
        let origin = Origin::Observed(
            rustwire_service::recording::History::in_library(&self.library.root),
            kind,
        );
        let stop = Cancel::default();
        self.connections.cancel_lookup();
        self.connections.lookup = Some(stop.clone());
        let guard = stop.clone();
        let key = c.key.clone();
        let target = c.app.clone();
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
                    || !s
                        .connections
                        .picked
                        .as_ref()
                        .is_some_and(|r| r.key == key && r.app == target)
                {
                    return;
                }
                #[cfg(windows)]
                if !s.monitor.available
                    || s.monitor.status.service_started != session
                    || s.monitor.status.bounds.is_none()
                {
                    s.toast(text::session_changed(), cx);
                    return;
                }
                let entry = match result {
                    Ok(Some(v)) => v,
                    Ok(None) => {
                        s.toast(text::no_recent_traffic(), cx);
                        return;
                    }
                    Err(_) => {
                        s.toast(text::lookup_failed(), cx);
                        return;
                    }
                };
                let Some(id) = entry.app else { return };
                let scope = ConnectionScope {
                    peer: key.remote,
                    protocol: i64::from(key.protocol),
                };
                #[cfg(windows)]
                s.live(w, cx);
                #[cfg(target_os = "macos")]
                s.show_recorded(kind, w, cx);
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
        let source = SnapshotSource::WindowsIpHelper;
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
        assert!(same_application(source, &process, &row));
        process.path = "c:/Other/App.exe".into();
        assert!(!same_application(source, &process, &row));
        process.path.clear();
        row.detail.clear();
        assert!(!same_application(source, &process, &row));
        row.name = "System".into();
        process.pid = 4;
        assert!(same_application(source, &process, &row));
        let source = SnapshotSource::MacNettop;
        assert!(!same_application(source, &process, &row));
        process.path = "/Apps/Tool.app/Contents/MacOS/Tool".into();
        row.detail = process.path.to_lowercase();
        assert!(!same_application(source, &process, &row));
        row.detail = process.path.clone();
        assert!(same_application(source, &process, &row));
        process.created = 0;
        assert!(!same_application(source, &process, &row));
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
