use crate::call;
use crate::strings::{common, monitor as text};
use crate::{
    format::*,
    library::Batch,
    skin::*,
    state::{Desktop, Page},
};
use anyhow::{Result, bail};
use gpui::{prelude::*, *};
use gpui_kit_assets::IconName as I;
use rustwire_collector::AdapterMonitor;
use rustwire_core::{CaptureState, Detail, Entry, Filter, Reply, Request, Sample, Status, View};
use rustwire_glasswire::{Cancel, query};
use std::{collections::VecDeque, path::PathBuf, time::Duration};

/// The origin is a type rather than a service-accessible file path.
#[derive(Debug, Clone)]
pub enum Origin {
    Replica(rustwire_sync::Replica),
    #[cfg(target_os = "macos")]
    Observed(
        rustwire_service::recording::History,
        rustwire_core::observation::TrafficKind,
    ),
    Archive(PathBuf),
    Native {
        legacy: bool,
    },
}
pub(crate) type Overview = (Vec<Sample>, Option<Vec<rustwire_core::CoverageRun>>);
impl Origin {
    pub fn accepts_imports(&self) -> bool {
        #[cfg(target_os = "macos")]
        if let Self::Observed(_, kind) = self {
            return *kind == rustwire_core::observation::TrafficKind::External;
        }
        !matches!(self, Self::Replica(_))
    }
    pub fn data(&self, f: &Filter, stop: &Cancel) -> Result<View> {
        match self {
            Self::Replica(r) => r.query(f, stop),
            #[cfg(target_os = "macos")]
            Self::Observed(history, kind) => history.query(*kind, f, stop),
            Self::Archive(path) => query::query(path, f, stop),
            Self::Native { legacy: true } => crate::legacy::query(f, stop),
            Self::Native { legacy: false } => match call(Request::History(f.clone()))? {
                Reply::History(v) => Ok(v),
                _ => bail!(text::invalid_history()),
            },
        }
    }
    pub fn detail(&self, f: &Filter, e: &Entry, stop: &Cancel) -> Result<Detail> {
        match self {
            Self::Replica(r) => r.detail(f, e, stop),
            #[cfg(target_os = "macos")]
            Self::Observed(history, kind) => history.detail(*kind, f, e, stop),
            Self::Archive(path) => query::detail(path, f, e, stop),
            Self::Native { legacy } => match call(Request::Detail {
                filter: f.clone(),
                app: e.app,
                host: e.host.clone(),
            })? {
                Reply::Detail(v) => {
                    if *legacy {
                        crate::legacy::sanitize_detail(v, f, e, stop)
                    } else {
                        Ok(v)
                    }
                }
                _ => bail!(text::invalid_detail()),
            },
        }
    }
    pub fn overview(&self, detailed: bool, stop: &Cancel) -> Result<Overview> {
        let check = || -> Result<()> {
            anyhow::ensure!(
                !stop.load(std::sync::atomic::Ordering::Relaxed),
                common::query_outdated()
            );
            Ok(())
        };
        check()?;
        match self {
            Self::Replica(r) => {
                let o = r.overview(stop)?;
                Ok((o.points, Some(o.runs)))
            }
            #[cfg(target_os = "macos")]
            Self::Observed(history, kind) => {
                let overview = history.overview(*kind, stop)?;
                Ok((overview.points, Some(overview.runs)))
            }
            Self::Archive(path) => Ok((
                query::overview_with_cancel(path, rustwire_core::OVERVIEW_WIDTH, stop)?,
                Some(
                    query::coverage(path, stop)?
                        .into_iter()
                        .map(|(a, z)| (a, z, z - a))
                        .collect(),
                ),
            )),
            Self::Native { .. } if detailed => match call(Request::Overview)? {
                Reply::Overview(v) => Ok((v.points, Some(v.runs))),
                _ => bail!(text::invalid_overview()),
            },
            Self::Native { .. } => {
                let history = self.data(
                    &Filter {
                        width: rustwire_core::OVERVIEW_WIDTH,
                        ..Default::default()
                    },
                    stop,
                )?;
                check()?;
                match call(Request::Coverage)? {
                    Reply::Coverage(intervals) => {
                        let (a, z) = history.range;
                        let runs = intervals
                            .into_iter()
                            .filter_map(|(x, y)| {
                                let lo = a.max(x);
                                let hi = z.min(y);
                                (lo < hi).then_some((lo, hi, hi - lo))
                            })
                            .collect::<Vec<_>>();
                        // Older peers report nominal bucket width. A mismatch
                        // with exact totals must not turn sparse days green.
                        let matches = runs.iter().map(|s| s.2).sum::<i64>() == history.covered;
                        Ok((history.points, matches.then_some(runs)))
                    }
                    _ => bail!(text::invalid_coverage()),
                }
            }
        }
    }
}

#[derive(Default)]
pub struct Monitor {
    #[cfg(target_os = "macos")]
    pub record: crate::service::Recording,
    pub stopped: bool,
    pub status: Status,
    pub follow: bool,
    pub available: bool,
    pub started: bool,
    pub offered: bool,
    pub diagnostics: bool,
    pub delayed: bool,
    pub subscription: Option<Task<()>>,
    pub chosen: Option<u64>,
    pub adapter_scroll: ScrollHandle,
    pub samples: VecDeque<Status>,
    pub fault: String,
    pub tray: Option<crate::tray::Tray>,
}
impl Monitor {
    pub fn legacy(&self) -> bool {
        self.status.version == "0.2.0"
    }
    pub fn state(&self) -> String {
        if self.status.store_error {
            text::store_error().into()
        } else if self.stopped {
            common::monitor_off().into()
        } else if !self.fault.is_empty() {
            self.fault.clone()
        } else if cfg!(target_os = "macos") && !self.available {
            if !self.started && self.status.interfaces.is_empty() {
                text::reading_adapters().into()
            } else if self.status.interfaces.is_empty() {
                text::no_adapters().into()
            } else if self.status.interfaces.iter().any(|nic| nic.valid) {
                text::sampling().into()
            } else {
                text::next_reading().into()
            }
        } else {
            crate::strings::monitor::capture_state(&self.status.state)
        }
    }
    pub fn ok(&self) -> bool {
        #[cfg(target_os = "macos")]
        if !self.available {
            return self.record.fresh() && self.record.latest.committed.is_some();
        }
        self.available && self.status.state == CaptureState::Active && !self.status.store_error
    }
}
fn adapter_label(nic: &rustwire_core::Interface) -> &'static str {
    match nic.name.as_str() {
        "lo0" => text::loopback_name(),
        name if name.starts_with("utun")
            || name.starts_with("ipsec")
            || name.starts_with("ppp") =>
        {
            text::tunnel()
        }
        _ if nic.physical => text::adapter(),
        name if name.starts_with("bridge")
            || name.starts_with("vmenet")
            || name.starts_with("vlan") =>
        {
            text::virtual_adapter()
        }
        _ => text::other_adapter(),
    }
}
fn following(bounds: (i64, i64), current: (i64, i64), preset: i64) -> Option<(i64, i64)> {
    let (lo, end) = bounds;
    let start = if preset > 0 {
        (end - preset).max(lo)
    } else {
        current.0.max(lo)
    };
    if start >= end || end == current.1 {
        return None;
    }
    if end - start > 21600 && end > current.1 && end - current.1 < 60 {
        return None;
    }
    Some((start, end))
}

#[cfg(target_os = "macos")]
fn sample(_after: u64, local: &mut AdapterMonitor) -> (Status, String) {
    let (interfaces, fault) = match local.sample() {
        Ok(interfaces) => (interfaces, String::new()),
        Err(error) => {
            let reason = if error.kind() == std::io::ErrorKind::PermissionDenied {
                crate::strings::macos::denied()
            } else {
                crate::strings::macos::retry()
            };
            (Vec::new(), reason.to_owned())
        }
    };
    (
        Status {
            at: rustwire_core::now(),
            interfaces,
            ..Default::default()
        },
        fault,
    )
}

#[derive(Default)]
struct Sampler {
    adapters: AdapterMonitor,
    #[cfg(target_os = "macos")]
    watch: Option<(rustwire_service::recording::History, bool)>,
    #[cfg(target_os = "macos")]
    peer: Option<Result<rustwire_service::recording::Peer>>,
}

#[cfg(windows)]
fn sample(after: u64, local: &mut AdapterMonitor) -> (Status, String) {
    let msg = match call(Request::Subscribe { after }) {
        Ok(Reply::Status(s)) => {
            *local = AdapterMonitor::default();
            return (s, String::new());
        }
        Ok(_) => common::protocol_incompatible(),
        Err(e) => {
            if let Some(os) = e.downcast_ref::<std::io::Error>() {
                match os.raw_os_error() {
                    Some(1060) => common::not_installed(),
                    Some(5) => common::restricted(),
                    Some(1062) => common::service_stopped(),
                    _ => common::service_disconnected(),
                }
            } else {
                common::service_incompatible()
            }
        }
    };
    (
        Status {
            at: rustwire_core::now(),
            interfaces: if cfg!(feature = "ui-qa")
                && std::env::var_os("RUSTWIRE_QA_DIR").is_some()
                && !std::env::var("RUSTWIRE_QA_VIEW").is_ok_and(|s| s.starts_with("live"))
            {
                Vec::new()
            } else {
                local.sample_rates().unwrap_or_default()
            },
            ..Default::default()
        },
        msg.into(),
    )
}
impl Desktop {
    pub fn is_native(&self) -> bool {
        self.current
            .as_ref()
            .is_some_and(|b| !matches!(b.origin, Origin::Archive(_) | Origin::Replica(_)))
    }
    pub fn legacy_endpoint(&self) -> bool {
        self.is_native() && self.monitor.legacy() && self.filter.protocol != Some(17)
    }
    pub fn watch(&mut self, w: &Window, cx: &mut Context<Self>) {
        if self.monitor.stopped || self.monitor.subscription.is_some() {
            return;
        }
        let qa = cfg!(feature = "ui-qa") && std::env::var_os("RUSTWIRE_QA_DIR").is_some();
        if qa
            && !std::env::var("RUSTWIRE_QA_VIEW").is_ok_and(|v| {
                v.starts_with("live")
                    || matches!(
                        v.as_str(),
                        "service-fixture"
                            | "service-navigator"
                            | "service-history"
                            | "service-soak"
                            | "service-late"
                            | "service-cycle"
                    )
            })
        {
            return;
        }
        if !qa {
            self.monitor.tray = crate::tray::Tray::attach(w)
        }
        let mut local = Sampler {
            #[cfg(target_os = "macos")]
            watch: self.peer_watch(),
            ..Default::default()
        };
        self.monitor.subscription = Some(cx.spawn_in(w, async move |this, cx| {
            let mut after = 0;
            loop {
                let job = cx.background_spawn(async move {
                    let (status, err) = sample(after, &mut local.adapters);
                    #[cfg(target_os = "macos")]
                    {
                        local.peer = local
                            .watch
                            .as_ref()
                            .map(|(history, was_occupied)| history.peer(*was_occupied));
                    }
                    (status, err, local)
                });
                let (status, err, returned) = job.await;
                local = returned;
                let retry = !err.is_empty() || status.generation == after;
                after = status.generation;
                if this
                    .update_in(cx, |s, w, cx| {
                        #[cfg(target_os = "macos")]
                        if let Some(result) = local.peer.take() {
                            s.receive_peer(result, w, cx);
                        }
                        s.refresh_monitor(status, err, w, cx);
                        #[cfg(target_os = "macos")]
                        {
                            local.watch = s.peer_watch();
                        }
                    })
                    .is_err()
                {
                    break;
                }
                if retry {
                    cx.background_executor().timer(Duration::from_secs(1)).await;
                }
            }
        }));
    }
    fn refresh_monitor(
        &mut self,
        status: Status,
        err: String,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let connected = cfg!(windows) && err.is_empty();
        let previous = self.monitor.available;
        let session_changed = previous != connected
            || (connected
                && (self.monitor.status.service_started != status.service_started
                    || self.monitor.status.version != status.version
                    || self.monitor.status.recent_event.is_some()
                        != status.recent_event.is_some()));
        let changed = self.monitor.fault != err
            || previous != connected
            || status.state != self.monitor.status.state
            || status.store_error != self.monitor.status.store_error;
        if let Some(tray) = &self.monitor.tray {
            let text = if connected
                && status.state == CaptureState::Active
                && status.rates_valid == Some(false)
            {
                "RustWire  ↓ —   ↑ —".into()
            } else if connected && status.state == CaptureState::Active {
                format!(
                    "RustWire  ↓ {}   ↑ {}",
                    rate(status.totals.rx as f64),
                    rate(status.totals.tx as f64)
                )
            } else {
                format!(
                    "RustWire  {}",
                    if err.is_empty() {
                        crate::strings::monitor::capture_state(&status.state)
                    } else {
                        err.clone()
                    }
                )
            };
            tray.update(&text);
        }
        self.monitor.fault = err;
        self.monitor.available = connected;
        if status.at < self.monitor.status.at {
            self.monitor.samples.clear();
        } else if self
            .monitor
            .samples
            .back()
            .is_some_and(|last| last.at == status.at)
        {
            self.monitor.samples.pop_back();
        }
        self.monitor.samples.push_back(status.clone());
        if self.monitor.samples.len() > 300 {
            self.monitor.samples.pop_front();
        }
        if cfg!(target_os = "macos")
            && !status.interfaces.is_empty()
            && !status
                .interfaces
                .iter()
                .any(|nic| Some(nic.luid) == self.monitor.chosen)
        {
            self.monitor.chosen = status
                .interfaces
                .iter()
                .min_by_key(|nic| (!nic.physical, nic.luid))
                .map(|nic| nic.luid);
        }
        self.monitor.status = status;
        if session_changed {
            self.management_session(cx);
        }
        if self.loading {
            return;
        }
        #[cfg(target_os = "macos")]
        self.update_recording(w, cx);
        self.on_live_alerts(cx);
        self.update_job(w, cx);
        let first_status = !self.monitor.started;
        self.monitor.started = true;
        if !self.monitor.offered
            && self.monitor.ok()
            && self.monitor.status.bounds.is_some()
            && !self.service.pending
        {
            self.monitor.offered = true;
            // A late service extends the same history; keep the active page and filters.
            let empty = self.current.is_none() && self.page == Page::Settings;
            let initial = first_status
                && self.page == Page::History
                && !self.viewing_replica()
                && self.preset == 300
                && !self.is_native()
                && self.pinned.is_none()
                && self.scope.is_none()
                && self.selected.is_none()
                && !self.custom
                && self.filter.search.is_empty()
                && self.filter.port.is_none()
                && self.filter.protocol.is_none();
            if (empty || initial)
                && matches!(self.transfer, crate::state::Transfer::Idle)
                && self.service.confirm.is_none()
                && !self.monitor.diagnostics
            {
                self.live(w, cx);
                return;
            }
            if self
                .current
                .as_ref()
                .is_some_and(|b| matches!(b.origin, Origin::Archive(_)))
                && let Some(batch) = self.local_batch()
            {
                self.attach_history(batch, cx);
                return;
            }
        }
        if !w.is_visible() && !cfg!(feature = "ui-qa") {
            return;
        }
        if self.page == Page::Connections {
            // Expire measurements on static maps even if the next read stalls.
            if self.connections.map_refresh_due() {
                cx.notify();
            }
            self.refresh_connections(false, cx);
            return;
        }
        if let Some(b) = self
            .current
            .as_mut()
            .filter(|b| !matches!(b.origin, Origin::Archive(_) | Origin::Replica(_)))
        {
            if self.monitor.available {
                b.origin = Origin::Native {
                    legacy: self.monitor.legacy(),
                };
            }
            if let Some(bounds) = self.monitor.status.bounds {
                b.bounds = bounds
            }
            #[cfg(target_os = "macos")]
            if let Origin::Observed(_, _) = &b.origin
                && let Some(bounds) = self.monitor.record.latest.bounds
            {
                b.bounds = bounds;
            }
            if self.monitor.ok()
                && self.monitor.follow
                && !self.busy
                && self.pinned.is_none()
                && self.drag.is_none()
                && !self.custom
                && self.nav_drag.is_none()
                && self.selected.is_none()
                && self.filter.page == 0
                && matches!(self.page, Page::History | Page::Hosts | Page::Apps)
            {
                let Some((start, end)) = following(
                    self.library.extent(b),
                    (self.filter.start, self.filter.end),
                    self.preset,
                ) else {
                    cx.notify();
                    return;
                };
                self.advance_live((start, end), cx);
                self.refresh_overview(false, cx);
            }
            cx.notify();
        } else if changed || matches!(self.page, Page::Adapters | Page::Settings) {
            cx.notify()
        }
    }
    pub fn local_batch(&self) -> Option<Batch> {
        self.monitor.status.bounds.map(|bounds| Batch {
            key: "native".into(),
            origin: Origin::Native {
                legacy: self.monitor.legacy(),
            },
            bounds,
            withdrawn: false,
            size: 0,
        })
    }
    pub fn live(&mut self, w: &mut Window, cx: &mut Context<Self>) {
        if let Some(batch) = self.local_batch() {
            self.activate(batch, w, cx);
            self.page = Page::History;
            self.focus.focus(w, cx);
        } else {
            self.page = Page::Adapters
        }
        cx.notify();
    }
    pub fn service_line(&self, p: Skin, width: f32, cx: &mut Context<Self>) -> ContinuousBox {
        let monitor = &self.monitor;
        #[cfg(target_os = "macos")]
        if !monitor.available {
            return self.snapshot_controls(p, width, cx);
        }
        let state = &monitor.status;
        let mut body = p
            .panel()
            .flex()
            .flex_col()
            .p(px(15.))
            .flex_shrink_0()
            .gap(px(9.));
        let mut top = row()
            .gap(px(8.))
            .child(icon(I::Activity, 17.).text_color(p.accent))
            .child(div().font_weight(FontWeight::SEMIBOLD).child(text::title()))
            .child(dot(if monitor.ok() { p.teal } else { p.warning }))
            .child(div().min_w_0().truncate().child(monitor.state()))
            .child(
                p.button("health-toggle", monitor.diagnostics)
                    .h(px(25.))
                    .text_size(px(12.))
                    .child(common::diagnostics())
                    .child(icon(
                        if monitor.diagnostics {
                            I::ChevronUp
                        } else {
                            I::ChevronDown
                        },
                        12.,
                    ))
                    .on_click(cx.listener(|s, _, _, cx| {
                        s.monitor.diagnostics = !s.monitor.diagnostics;
                        cx.notify();
                    })),
            )
            .child(fill_space());
        if monitor.available {
            if width > 755. {
                top = top.child(label(
                    text::service(
                        &state.version,
                        duration((state.at - state.service_started).max(0)),
                    ),
                    p.muted,
                ));
            }
            top = top.child(p.button("monitor-now", true).child(text::view()).on_click(
                cx.listener(|s, _, w, cx| {
                    s.live(w, cx);
                    s.save(cx)
                }),
            ));
            body = body.child(top).child(label(
                if cfg!(windows) {
                    text::windows_stats(count(state.stored_rows as i64), state.lost, state.dropped)
                } else {
                    text::service_stats(count(state.stored_rows as i64))
                },
                p.muted,
            ));
            if let Some(n) = state.unsaved.filter(|n| *n > 0) {
                body = body.child(label(text::unsaved(n), p.warning));
            }
            if monitor.legacy() {
                body = body.child(
                    div()
                        .text_color(p.warning)
                        .text_size(px(12.))
                        .child(text::legacy_warning()),
                );
            }
        } else {
            body = body
                .child(top)
                .child(div().text_color(p.muted).text_size(px(12.)).child(
                    if cfg!(target_os = "macos") {
                        text::offline()
                    } else {
                        text::install_hint()
                    },
                ));
        }
        body.when(
            monitor.diagnostics || self.motion.frame.diagnostics > 0.,
            |v| v.child(self.diagnostic_panel(p, cx)),
        )
        .child(p.line())
        .child(self.service_actions(p, cx))
    }
    pub fn adapters(&self, p: Skin, width: f32, cx: &mut Context<Self>) -> impl IntoElement {
        let status = &self.monitor.status;
        let mut interfaces = status.interfaces.iter().collect::<Vec<_>>();
        interfaces.sort_by_key(|a| (!a.physical, std::cmp::Reverse(a.bytes.total())));
        let selected = self
            .monitor
            .chosen
            .and_then(|id| interfaces.iter().copied().find(|a| a.luid == id))
            .or_else(|| interfaces.first().copied());
        let mut body = col().min_h_0().flex_1().gap(px(10.)).pt(px(8.));
        if selected.is_none() && cfg!(target_os = "macos") {
            return body.child(
                p.panel()
                    .flex()
                    .flex_1()
                    .items_center()
                    .justify_center()
                    .child(label(self.monitor.state(), p.muted)),
            );
        }
        if let Some(nic) = selected {
            let mut panel = p
                .panel()
                .flex()
                .flex_col()
                .h(px(184.))
                .flex_shrink_0()
                .p(px(12.))
                .gap(px(8.));
            let title = row()
                .gap(px(8.))
                .child(icon(I::Network, 16.).text_color(p.accent))
                .child(
                    div()
                        .truncate()
                        .font_weight(FontWeight::SEMIBOLD)
                        .child(nic.name.clone()),
                )
                .child(fill_space())
                .child(label(
                    if nic.valid {
                        format!("↓ {}", rate(nic.bytes.rx as f64))
                    } else {
                        text::unknown_download().into()
                    },
                    p.down_text,
                ))
                .child(label(
                    if nic.valid {
                        format!("↑ {}", rate(nic.bytes.tx as f64))
                    } else {
                        text::unknown_upload().into()
                    },
                    p.up_text,
                ));
            let mut samples = Vec::new();
            let last = status.at + 1;
            for tick in &self.monitor.samples {
                if tick.at < last - 60 {
                    continue;
                }
                if let Some(i) = tick
                    .interfaces
                    .iter()
                    .find(|i| i.luid == nic.luid && i.name == nic.name && i.valid)
                {
                    samples.push(Sample {
                        time: tick.at,
                        observed: 1,
                        intervals: 1,
                        end: tick.at + 1,
                        rx: i.bytes.rx as f64,
                        tx: i.bytes.tx as f64,
                        ..Default::default()
                    })
                }
            }
            let smooth = !self.prefs.raw_curve;
            let plot = adapter_plot(p, samples, last, smooth);
            panel = panel.child(title).child(plot).child(
                row()
                    .gap(px(6.))
                    .child(icon(I::Clock, 13.).text_color(p.muted))
                    .child(label(text::last_minute(), p.muted))
                    .child(fill_space())
                    .child(label(text::adapter_hint(), p.muted)),
            );
            body = body.child(panel);
        }
        let mut list = col().id("adapter-list");
        for (i, nic) in interfaces.iter().enumerate() {
            let id = nic.luid;
            let active = selected.is_some_and(|s| s.luid == id);
            list = list.child(
                row()
                    .id(("interface", i))
                    .w_full()
                    .h(px(33.))
                    .flex_shrink_0()
                    .gap(px(6.))
                    .pl(px(9.))
                    .pr(px(15.))
                    .whitespace_nowrap()
                    .cursor_pointer()
                    .when(active, |s| s.bg(p.soft).text_color(p.accent))
                    .hover(move |s| s.bg(if active { p.selection } else { p.hover }))
                    .active(move |s| s.bg(p.accent.opacity(0.15)))
                    .border_1()
                    .border_color(transparent_black())
                    .tab_index(0)
                    .focus_visible(move |s| s.border_color(p.accent))
                    .child(icon(if nic.physical { I::Network } else { I::Boxes }, 15.))
                    .child(div().truncate().min_w_0().flex_1().child(nic.name.clone()))
                    .child(
                        label(
                            if cfg!(target_os = "macos") {
                                adapter_label(nic)
                            } else if nic.physical {
                                text::physical()
                            } else {
                                text::virtual_or_tunnel()
                            },
                            p.muted,
                        )
                        .w(px(86.)),
                    )
                    .child(
                        label(
                            if nic.valid {
                                rate(nic.bytes.rx as f64)
                            } else {
                                common::unknown().into()
                            },
                            p.down_text,
                        )
                        .w(px(109.))
                        .text_right(),
                    )
                    .child(
                        label(
                            if nic.valid {
                                rate(nic.bytes.tx as f64)
                            } else {
                                common::unknown().into()
                            },
                            p.up_text,
                        )
                        .w(px(109.))
                        .text_right(),
                    )
                    .on_click(cx.listener(move |s, _, _, cx| {
                        s.monitor.chosen = Some(id);
                        cx.notify()
                    })),
            );
        }
        let title = p
            .table_head()
            .pl(px(10.))
            .pr(px(16.))
            .h(px(34.))
            .child(text::interfaces(status.interfaces.len()))
            .when(width > 790., |s| {
                s.child(label(text::switch_adapter(), p.muted).ml(px(12.)))
            })
            .child(fill_space())
            .child(label(text::interface_type(), p.muted).w(px(86.)))
            .child(
                label(text::download_rate(), p.muted)
                    .w(px(115.))
                    .text_right(),
            )
            .child(label(text::upload_rate(), p.muted).w(px(115.)).text_right());
        body.child(
            p.panel()
                .flex()
                .flex_col()
                .min_h_0()
                .flex_1()
                .child(title)
                .child(p.scroll_column(&self.monitor.adapter_scroll, list).flex_1()),
        )
    }
}

/// The graph and its scale use the same set of valid samples. Missing
/// ticks stay disconnected, just like the main traffic timeline.
fn adapter_plot(p: Skin, samples: Vec<Sample>, last: i64, smooth: bool) -> Div {
    if samples.is_empty() {
        return row()
            .justify_center()
            .flex_1()
            .child(label(text::next_reading(), p.muted));
    }
    let ceiling = crate::chart::scale(&samples, true, true);
    let curve = crate::chart::Curve {
        range: (last - 60, last),
        ceiling,
        smooth,
    };
    let plot = canvas(
        |_, _, _| (),
        move |b, _, w, _| {
            let width = b.size.width;
            let height = b.size.height;
            for i in 0..=4 {
                let x = b.left() + (width - px(1.)) * (i as f32 / 4.);
                w.paint_quad(fill(
                    bounds(point(x, b.top()), size(px(1.), height)),
                    p.grid_minor,
                ));
            }
            for i in 0..=2 {
                let y = b.top() + (height - px(1.)) * (i as f32 / 2.);
                w.paint_quad(fill(
                    bounds(point(b.left(), y), size(width, px(1.))),
                    p.grid,
                ));
            }
            for (ink, rx) in [(p.blue, true), (p.teal, false)] {
                curve.paint(w, b, &samples, ink, rx)
            }
        },
    )
    .size_full();
    let axis = col()
        .w(px(81.))
        .h_full()
        .items_end()
        .justify_between()
        .flex_shrink_0()
        .children(
            [rate(ceiling), rate(ceiling * 0.5), "0".to_owned()]
                .into_iter()
                .map(|value| {
                    label(value, p.muted)
                        .text_size(px(11.))
                        .line_height(px(15.))
                }),
        );
    row()
        .gap(px(10.))
        .min_h_0()
        .flex_1()
        .child(axis)
        .child(div().flex_1().min_w_0().h_full().py(px(7.5)).child(plot))
}

#[cfg(test)]
mod follow_tests {
    use super::following;
    #[test]
    fn rolling_and_anchored_end_follow_different_clocks() {
        assert_eq!(following((0, 1000), (699, 999), 300), Some((700, 1000)));
        assert_eq!(following((0, 1000), (699, 999), -1), Some((699, 1000)));
        assert_eq!(following((0, 86560), (60, 86550), -1), None);
        assert_eq!(following((0, 86610), (60, 86550), -1), Some((60, 86610)));
        assert_eq!(following((0, 60), (60, 86550), -1), None);
    }
}
