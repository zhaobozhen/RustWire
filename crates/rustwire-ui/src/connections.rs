use crate::strings::{common, connections as text};
mod groups;
#[cfg(target_os = "macos")]
mod macos;
pub(crate) mod map;
pub use groups::Options;
use groups::{Group, Item};

#[cfg(windows)]
use crate::state::Page;
use crate::{format::*, skin::*, state::Desktop};
use gpui::{prelude::*, *};
use gpui_component::input::InputState;
use gpui_kit_assets::IconName as I;
#[cfg(windows)]
use rustwire_collector::connections;
use rustwire_collector::connections::{Connection, Snapshot, SocketState};
#[cfg(windows)]
use rustwire_core::{Reply, Request};
#[cfg(windows)]
use std::time::Instant;

#[derive(Default)]
pub struct Connections {
    pub table: std::sync::Arc<Snapshot>,
    pub(crate) map: map::Map,
    #[cfg(target_os = "macos")]
    mac: macos::Session,
    fault: Option<&'static str>,
    visible: Vec<Item>,
    groups: Vec<Group>,
    matched: usize,
    pub options: Options,
    active_group: Option<String>,
    folded: std::collections::HashSet<String>,
    sort: Column,
    reverse: bool,
    pub query: String,
    pub picked: Option<Connection>,
    pub(crate) lookup: Option<rustwire_glasswire::Cancel>,
    stale: bool,
    mode: usize,
    pub paused: bool,
    pub loading: bool,
    rates: bool,
    updated: i64,
    seq: u64,
    pub(crate) scroll: UniformListScrollHandle,
    pub(crate) detail_scroll: ScrollHandle,
}

// Match ordinary connection terms first. For a tagged address the label
// also participates in combined searches such as "dns tcp :853".
fn matches_query(c: &Connection, lower: &str) -> bool {
    if c.matches(lower) {
        return true;
    }
    let tag = crate::endpoints::remote(c.key.remote);
    let query = lower
        .replace("公共 dns", "公共dns")
        .replace("public dns", "dns")
        .replace("time sync", "ntp");
    query.split_whitespace().all(|term| {
        tag.is_some_and(|tag| crate::endpoints::Kind::search(term) == Some(tag.kind))
            || c.matches(term)
            || text::status(c.status()).to_ascii_lowercase().contains(term)
    })
}

fn matches_mode(c: &Connection, kind: usize) -> bool {
    match kind {
        1 => c.key.protocol == 6 && c.state != SocketState::Listen,
        2 => c.key.protocol == 17,
        3 => c.state == SocketState::Listen,
        4 => c.state == SocketState::Established,
        _ => true,
    }
}

#[cfg(windows)]
pub(crate) fn wire_rates(table: &mut Snapshot) -> bool {
    let start = Instant::now();
    let mut rates = Vec::new();
    let mut revision = 0;
    let mut after = 0;
    loop {
        let Ok(Reply::Rates {
            at,
            next,
            revision: rev,
            rows,
        }) = crate::call(Request::Rates { after, revision })
        else {
            return false;
        };
        if (rustwire_core::now() - at).abs() > 3 || start.elapsed().as_secs() > 2 {
            return false;
        }
        revision = rev;
        rates.extend(rows);
        let Some(n) = next else { break };
        if n <= after || n > 65536 {
            return false;
        }
        after = n;
    }
    table.correlate(&rates);
    true
}

impl Connections {
    pub fn indicator(&self, palette: Skin) -> (String, Hsla) {
        if let Some(message) = self.fault {
            return (message.into(), palette.warning);
        }
        if self.paused {
            return (text::paused().into(), palette.muted);
        }
        if self.updated == 0 {
            return (text::loading().into(), palette.muted);
        }
        if self.table.missing > 0 {
            return (text::partial(self.table.missing), palette.warning);
        }
        (common::snapshot().into(), palette.teal)
    }

    fn includes(&self, connection: &Connection) -> bool {
        #[cfg(target_os = "macos")]
        if let Some(scope) = &self.mac.scope {
            return scope.pid == connection.key.pid && scope.created == connection.key.birth;
        }
        let _ = connection;
        true
    }

    fn filter(&mut self) {
        let lower = self.query.to_lowercase();
        let mut matches = self
            .table
            .rows
            .iter()
            .enumerate()
            .filter_map(|(i, c)| {
                ((!self.options.hide_unowned || c.key.pid != 0)
                    && self.includes(c)
                    && matches_mode(c, self.mode)
                    && matches_query(c, &lower))
                .then_some(i)
            })
            .collect::<Vec<_>>();
        let rows = &self.table.rows;
        if self.map.shown {
            // A folded list must not drop its hidden members from the map.
            // Rebuild sorted rows only when returning to the list.
            self.matched = matches.len();
            self.visible.clear();
            self.groups.clear();
            self.map.collect(matches);
            return;
        }
        matches.sort_unstable_by(|&i, &j| {
            let x = &rows[i];
            let y = &rows[j];
            if self.sort == Column::Rate && x.bytes.is_some() != y.bytes.is_some() {
                // A missing measurement never outranks a confirmed zero.
                return y.bytes.is_some().cmp(&x.bytes.is_some());
            }
            let cmp = match self.sort {
                Column::App => x.app_name().cmp(y.app_name()),
                Column::Pid => x.app.pid.cmp(&y.app.pid),
                Column::Local => x.key.local.port().cmp(&y.key.local.port()),
                Column::Remote => x.key.remote.cmp(&y.key.remote),
                Column::Status => x.state.cmp(&y.state),
                Column::Rate => y.bytes.map(|b| b.total()).cmp(&x.bytes.map(|b| b.total())),
                Column::Protocol => x.key.protocol.cmp(&y.key.protocol),
            };
            let order = if self.reverse { cmp.reverse() } else { cmp };
            order
                .then_with(|| x.key.pid.cmp(&y.key.pid))
                .then_with(|| x.key.local.cmp(&y.key.local))
                .then_with(|| x.key.remote.cmp(&y.key.remote))
        });
        self.arrange(matches);
        #[cfg(target_os = "macos")]
        self.mac.filter(&self.query, &self.table);
    }
    pub fn search(&mut self, term: &str) {
        self.cancel_lookup();
        self.map.clear();
        self.query = term.trim().to_owned();
        self.active_group = None;
        self.folded.clear();
        self.picked = None;
        self.scroll = UniformListScrollHandle::new();
        self.filter();
    }
    pub fn replace(&mut self, table: Snapshot, rates: bool) {
        if table.rows.is_empty() {
            self.map.clear();
        }
        if let Some(prev) = &self.picked {
            if let Some(row) = table
                .rows
                .iter()
                .find(|c| c.key == prev.key && c.key.birth != 0)
            {
                self.stale = false;
                self.picked = Some(row.clone());
            } else {
                self.stale = true;
                if let Some(selected) = &mut self.picked {
                    selected.bytes = None;
                    selected.rtt_us = None;
                }
            }
        }
        self.fault = None;
        self.table = std::sync::Arc::new(table);
        self.updated = rustwire_core::now();
        self.rates = rates;
        self.filter()
    }
    pub(crate) fn cancel_lookup(&mut self) {
        if let Some(token) = self.lookup.take() {
            token.store(true, std::sync::atomic::Ordering::Relaxed);
        }
    }
    pub fn cancel(&mut self) {
        self.cancel_lookup();
        #[cfg(target_os = "macos")]
        self.mac.cancel();
        self.seq += 1;
        self.loading = false
    }
    pub fn visible(&self) -> usize {
        self.matched
    }
}
impl Desktop {
    #[cfg(windows)]
    pub fn refresh_connections(&mut self, force: bool, cx: &mut Context<Self>) {
        let conns = &mut self.connections;
        if conns.loading || (!force && conns.paused) {
            return;
        }
        #[cfg(feature = "ui-qa")]
        let simulated = if std::env::var_os("RUSTWIRE_QA_DIR").is_some() {
            match std::env::var("RUSTWIRE_QA_VIEW").as_deref() {
                Ok("service-soak" | "service-cycle") => true,
                Ok(v) if v.starts_with("live") => false,
                _ => return,
            }
        } else {
            false
        };
        conns.loading = true;
        conns.seq += 1;
        let seq = conns.seq;
        let with_rtt = conns.in_map() && !conns.map.hide_rtt;
        let can_query = self.monitor.ok() && !self.monitor.status.version.starts_with("0.2.");
        let task = cx.background_spawn(async move {
            #[cfg(feature = "ui-qa")]
            let mut table = if simulated {
                crate::qa_service::fixture_connections()
            } else {
                connections::snapshot_with_rtt(with_rtt)
            };
            #[cfg(not(feature = "ui-qa"))]
            let mut table = connections::snapshot_with_rtt(with_rtt);
            let rates = can_query && wire_rates(&mut table);
            (table, rates)
        });
        cx.spawn(async move |this, cx| {
            let (table, rates) = task.await;
            let _ = this.update(cx, |s, cx| {
                let model = &mut s.connections;
                if seq != model.seq {
                    return;
                }
                model.loading = false;
                if s.page != Page::Connections {
                    return;
                }
                model.replace(table, rates);
                s.refresh_live_icons(cx);
                cx.notify()
            });
        })
        .detach()
    }
    pub fn connection_back(&mut self, w: &mut Window, cx: &mut Context<Self>) {
        if self.connections.in_map() {
            self.map_back(w, cx);
            return;
        }
        self.connections.cancel_lookup();
        #[cfg(target_os = "macos")]
        if self.connections.picked.is_none() && self.connections.mac.scope.is_some() {
            self.show_processes(w, cx);
            return;
        }
        if self.connections.picked.take().is_none()
            && self.connections.active_group.take().is_none()
        {
            self.connection_search
                .update(cx, |v, cx| v.set_value("", w, cx));
            self.connections.search("");
        }
        self.focus.focus(w, cx);
        cx.notify()
    }
    pub fn connection_key(&mut self, key: &str, w: &mut Window, cx: &mut Context<Self>) {
        if self.connections.in_map() && key != "space" {
            self.map_key(key, cx);
            return;
        }
        #[cfg(target_os = "macos")]
        if self.connections.mac.show && key != "space" {
            self.process_key(key, w, cx);
            return;
        }
        if matches!(key, "left" | "right" | "enter") && self.group_key(key, cx) {
            return;
        }
        let conns = &mut self.connections;
        match key {
            "up" | "down" if !conns.visible.is_empty() => {
                let index = conns.cursor();
                let i = match index {
                    None => 0,
                    Some(i) if key == "up" => i.saturating_sub(1),
                    Some(i) => (i + 1).min(conns.visible.len() - 1),
                };
                conns.select(i);
            }
            "space" => self.pause_connections(cx),
            "enter" if self.has_connection_history() => self.open_connection_history(w, cx),
            _ => return,
        }
        cx.notify()
    }
    fn pause_connections(&mut self, cx: &mut Context<Self>) {
        self.connections.paused = !self.connections.paused;
        if self.connections.paused {
            self.connections.cancel();
        } else {
            self.connections.map.invalidate_speed();
            self.refresh_connections(true, cx);
        }
        cx.notify();
    }
    fn conn_row(&self, index: usize, p: Skin, width: f32, cx: &mut Context<Self>) -> Stateful<Div> {
        let model = &self.connections;
        let (row_id, indent) = match model.visible[index] {
            Item::Header(group) => return self.group_row(index, group, p, width, cx),
            Item::Socket(i, parent) => (i, parent.is_some()),
        };
        let c = &model.table.rows[row_id];
        let selected = model
            .picked
            .as_ref()
            .is_some_and(|r| r.key == c.key && !model.stale);
        let item = c.clone();
        let mut line = row()
            .id(("connection", index))
            .w_full()
            .h(px(31.))
            .px(px(11.))
            .when(indent, |s| s.pl(px(35.)))
            .cursor_pointer()
            .when(selected, |s| s.bg(p.soft))
            .hover(move |s| s.bg(p.hover))
            .on_click(cx.listener(move |s, e: &ClickEvent, w, cx| {
                s.focus.focus(w, cx);
                let model = &mut s.connections;
                model.cancel_lookup();
                model.active_group = None;
                if selected && e.click_count() == 1 {
                    model.picked = None
                } else {
                    model.detail_scroll.set_offset(Point::default());
                    model.picked = Some(item.clone());
                    model.stale = false
                }
                if e.click_count() == 2 && s.has_connection_history() {
                    s.open_connection_history(w, cx)
                }
                cx.notify()
            }))
            .child(self.process_icon(
                &c.app,
                if c.state == SocketState::Established {
                    I::Globe
                } else {
                    I::Network
                },
                if c.state == SocketState::Established {
                    p.teal
                } else {
                    p.muted
                },
                16.,
            ))
            .child(
                div()
                    .px(px(7.))
                    .min_w_0()
                    .flex_1()
                    .truncate()
                    .child(crate::strings::metadata(c.app_name()).to_owned()),
            );
        for (column, w) in connection_columns(width) {
            let value = column.value(c);
            if column == Column::Remote
                && let Some(tag) = crate::endpoints::remote(c.key.remote)
            {
                let tip = tag.tip(&value);
                let compact = w < 180. || value.len() > 19;
                line = line.child(
                    row()
                        .id(("field", column as usize))
                        .w(px(w))
                        .flex_shrink_0()
                        .px(px(6.))
                        .gap(px(5.))
                        .child(
                            div()
                                .min_w_0()
                                .truncate()
                                .text_size(px(12.))
                                .text_color(if selected { p.accent } else { p.fg })
                                .child(value),
                        )
                        .child(tag.badge(p, compact))
                        .tooltip(move |window, cx| LabelTip::new(tip.clone()).build(window, cx)),
                );
                continue;
            }
            let tip = value.clone();
            line = line.child(
                div()
                    .id(("field", column as usize))
                    .flex_shrink_0()
                    .w(px(w))
                    .px(px(6.))
                    .truncate()
                    .text_size(px(12.))
                    .when(column == Column::Rate, |cell| {
                        cell.text_right().font_weight(FontWeight::MEDIUM)
                    })
                    .text_color(if column == Column::Rate && c.bytes.is_none() {
                        p.muted
                    } else if selected {
                        p.accent
                    } else {
                        p.fg
                    })
                    .child(value)
                    .tooltip(move |window, cx| LabelTip::new(tip.clone()).build(window, cx)),
            )
        }
        line
    }
    fn connection_panel(
        &self,
        c: &Connection,
        p: Skin,
        wide: bool,
        cx: &mut Context<Self>,
    ) -> impl IntoElement {
        let local = c.key.local.to_string();
        let peer = c
            .key
            .remote
            .map(|v| v.to_string())
            .unwrap_or_else(|| common::no_peer().into());
        let info = format!(
            "{}\nPID {}\n{} → {}\n{}",
            c.app_name(),
            c.app.pid,
            local,
            peer,
            c.app.path
        );
        let mut panel = col()
            .id("socket-detail")
            .when(wide, |s| s.border_l_1())
            .when(!wide, |s| s.border_t_1())
            .border_color(p.stroke)
            .p(px(14.))
            .gap(px(9.))
            .flex_shrink_0()
            .child(
                row()
                    .gap(px(8.))
                    .child(self.process_icon(&c.app, I::AppWindow, p.accent, 18.))
                    .child(
                        div()
                            .min_w_0()
                            .truncate()
                            .font_weight(FontWeight::SEMIBOLD)
                            .child(crate::strings::metadata(c.app_name()).to_owned()),
                    )
                    .child(fill_space())
                    .child(
                        p.glyph("copy-socket", I::Copy, common::copy_detail(), false)
                            .on_click(cx.listener(move |s, _, _, cx| {
                                cx.write_to_clipboard(ClipboardItem::new_string(info.clone()));
                                s.toast(common::copied(), cx)
                            })),
                    )
                    .child(
                        p.glyph("dismiss-socket", I::X, common::close_detail(), false)
                            .on_click(cx.listener(|s, _, _, cx| {
                                s.connections.cancel_lookup();
                                s.connections.picked = None;
                                cx.notify()
                            })),
                    ),
            );
        if self.connections.stale {
            panel = panel.child(label(text::disappeared(), p.warning))
        }
        if self.has_connection_history() {
            panel = panel.child(
                p.button("socket-history", true)
                    .child(icon(I::ChartSpline, 14.))
                    .child(if self.connections.lookup.is_some() {
                        text::matching()
                    } else if c.key.remote.is_some() {
                        text::history_peer()
                    } else {
                        text::history_protocol()
                    })
                    .tooltip(|w, cx| LabelTip::new(text::history_hint()).build(w, cx))
                    .on_click(cx.listener(|s, _, w, cx| s.open_connection_history(w, cx))),
            );
        }
        if let Some(tag) = crate::endpoints::remote(c.key.remote) {
            panel = panel.child(tag.details(p));
        }
        for (name, value) in [
            (
                common::status(),
                format!("{} · PID {}", text::status(c.status()), c.key.pid),
            ),
            (text::local_endpoint(), local),
            (text::peer(), peer),
            (
                text::started(),
                c.key
                    .started_at()
                    .map(stamp)
                    .unwrap_or_else(|| text::unknown_start().into()),
            ),
            (
                text::path(),
                if c.app.path.is_empty() {
                    common::unavailable().into()
                } else {
                    c.app.path.clone()
                },
            ),
        ] {
            panel = panel.child(
                col()
                    .gap(px(2.))
                    .child(label(name, p.muted))
                    .child(div().text_size(px(13.)).child(value)),
            )
        }
        if !self.connections.stale
            && let Some(b) = c.bytes
        {
            panel = panel.child(
                row()
                    .justify_between()
                    .child(label(format!("↓ {}", rate(b.rx as f64)), p.down_text))
                    .child(label(format!("↑ {}", rate(b.tx as f64)), p.up_text)),
            );
        }
        p.scroll_column(&self.connections.detail_scroll, panel)
            .size_full()
    }
    fn refresh_controls(&self, toolbar: Div, p: Skin, width: f32, cx: &mut Context<Self>) -> Div {
        let m = &self.connections;
        toolbar
            .child(fill_space())
            .when(m.in_map(), |s| {
                let text = crate::strings::map::latency_label();
                s.child(
                    p.button("map-rtt", !m.map.hide_rtt)
                        .aria_label(text)
                        .child(text)
                        .tooltip(|w, cx| {
                            LabelTip::new(crate::strings::map::rtt_hint()).build(w, cx)
                        })
                        .on_click(cx.listener(|s, _, w, cx| {
                            let map = &mut s.connections.map;
                            map.hide_rtt = !map.hide_rtt;
                            s.focus.focus(w, cx);
                            cx.notify();
                        })),
                )
            })
            .when(width > if m.in_map() { 905. } else { 830. }, |s| {
                s.child(label(
                    if m.fault.is_some() {
                        text::not_updated().to_owned()
                    } else if m.updated == 0 {
                        common::reading().to_owned()
                    } else {
                        time(m.updated, "%H:%M:%S")
                    },
                    p.muted,
                ))
            })
            .child(
                p.glyph("refresh-sockets", I::RefreshCw, text::refresh_now(), false)
                    .on_click(cx.listener(|s, _, _, cx| s.refresh_connections(true, cx))),
            )
            .child(
                p.button("pause-sockets", m.paused)
                    .child(if m.paused {
                        text::resume()
                    } else {
                        text::pause()
                    })
                    .on_click(cx.listener(|s, _, w, cx| {
                        s.focus.focus(w, cx);
                        s.pause_connections(cx)
                    })),
            )
    }

    // Keep the mode switch in one place across all three presentations.
    // The second group belongs to the socket filters, not the view switch.
    fn connection_views(&self, p: Skin, width: f32, cx: &mut Context<Self>) -> Div {
        let m = &self.connections;
        let counts = width >= 810.;
        #[cfg(target_os = "macos")]
        let processes = m.mac.show;
        #[cfg(windows)]
        let processes = false;
        let button = |id: &'static str, active: bool| {
            p.button(id, active)
                .h(px(27.))
                .px(px(if width < 755. { 7. } else { 9. }))
                .when(active, |b| {
                    b.bg(p.raised)
                        .border_color(p.stroke)
                        .font_weight(FontWeight::SEMIBOLD)
                })
                .when(!active, |b| b.text_color(p.muted))
        };
        let modes = row()
            .continuous(8.)
            .p(px(2.))
            .bg(p.bg)
            .gap(px(1.))
            .flex_shrink_0()
            .child(
                button("connection-list", !m.in_map() && !processes)
                    .child(if counts {
                        text::connections(count(m.visible() as i64))
                    } else {
                        common::connections().to_owned()
                    })
                    .on_click(cx.listener(|s, _, w, cx| {
                        #[cfg(target_os = "macos")]
                        {
                            s.connections.mac.show = false;
                        }
                        s.show_map(false, w, cx)
                    })),
            );
        #[cfg(target_os = "macos")]
        let modes = modes.child(
            button("processes", processes)
                .child(if counts {
                    crate::strings::macos::processes(m.process_count())
                } else {
                    crate::strings::macos::process().into()
                })
                .on_click(cx.listener(|s, _, w, cx| s.show_processes(w, cx))),
        );
        let modes = modes.child(
            button("world", m.in_map())
                .when(width >= 810., |b| b.child(icon(I::Map, 14.)))
                .child(crate::strings::map::map())
                .tooltip(|w, cx| LabelTip::new(crate::strings::map::show()).build(w, cx))
                .on_click(cx.listener(|s, _, w, cx| s.show_map(!s.connections.in_map(), w, cx))),
        );
        row()
            .flex_shrink_0()
            .gap(px(3.))
            .h(px(46.))
            .px(px(12.))
            .child(modes)
    }

    pub fn connections_page(
        &self,
        p: Skin,
        width: f32,
        cx: &mut Context<Self>,
    ) -> impl IntoElement {
        let m = &self.connections;
        #[cfg(target_os = "macos")]
        if m.mac.show {
            return self.process_page(p, width, cx);
        }
        let horizontal = width >= 990.;
        let reveal = self.motion.frame.socket;
        let work = width - if horizontal { 296. * reveal } else { 0. };
        let mut toolbar = self.connection_views(p, width, cx).child(p.sep());
        for (i, name) in [
            common::all(),
            "TCP",
            "UDP",
            text::listen(),
            text::established(),
        ]
        .into_iter()
        .enumerate()
        {
            toolbar = toolbar.child(
                p.button(("kind", i), m.mode == i)
                    .when(width < 760., |b| b.px(px(5.)))
                    .child(name)
                    .on_click(cx.listener(move |s, _, _, cx| {
                        let c = &mut s.connections;
                        c.mode = i;
                        c.search(&c.query.clone());
                        cx.notify();
                    })),
            )
        }
        toolbar = toolbar
            .when(!m.in_map(), |toolbar| {
                toolbar.child(p.sep().mx(px(4.))).child(
                    p.glyph(
                        "group-sockets",
                        I::ListTree,
                        crate::tip_group(),
                        m.options.grouped,
                    )
                    .on_click(cx.listener(|s, _, w, cx| s.toggle_connection_groups(w, cx))),
                )
            })
            .child(
                p.glyph(
                    "unowned-sockets",
                    I::EyeOff,
                    text::hide_unowned(),
                    m.options.hide_unowned,
                )
                .on_click(cx.listener(|s, _, w, cx| {
                    s.connections.options.hide_unowned = !s.connections.options.hide_unowned;
                    s.connections.search(&s.connections.query.clone());
                    s.focus.focus(w, cx);
                    s.save(cx);
                    cx.notify()
                })),
            );
        toolbar = self.refresh_controls(toolbar, p, width, cx);
        #[cfg(target_os = "macos")]
        let toolbar =
            col()
                .flex_shrink_0()
                .child(toolbar)
                .when_some(m.mac.scope.as_ref(), |panel, scope| {
                    panel.child(
                        row()
                            .px(px(12.))
                            .pb(px(6.))
                            .gap(px(8.))
                            .child(
                                p.button("all-processes", true)
                                    .child(crate::strings::macos::back_to_processes())
                                    .on_click(cx.listener(|desktop, _, window, cx| {
                                        desktop.show_processes(window, cx)
                                    })),
                            )
                            .child(label(format!("{}  ·  PID {}", scope.name, scope.pid), p.fg))
                            .when(
                                !m.mac.processes.iter().any(|item| {
                                    item.app.pid == scope.pid && item.app.created == scope.created
                                }),
                                |line| line.child(label(crate::strings::macos::gone(), p.warning)),
                            ),
                    )
                });
        if m.in_map() {
            return self.map_page(p, width, toolbar, cx);
        }
        let mut header = p.table_head().h(px(30.)).px(px(11.));
        let cols = std::iter::once((Column::App, 0.)).chain(connection_columns(work));
        for (index, w) in cols {
            let title = index.title();
            header = header.child(
                row()
                    .id(("connection-label", index as usize))
                    .h_full()
                    .px(px(6.))
                    .gap(px(4.))
                    .when(w == 0., |v| v.flex_1().min_w_0().pl(px(22.)))
                    .when(w > 0., |v| v.w(px(w)).flex_shrink_0())
                    .when(index == Column::Rate, |v| v.justify_end())
                    .tab_index(0)
                    .focus_visible(move |s| s.bg(p.soft))
                    .cursor_pointer()
                    .hover(move |v| v.bg(p.hover))
                    .child(label(title, if m.sort == index { p.fg } else { p.muted }))
                    .when(m.sort == index, |v| {
                        v.child(
                            icon(
                                if index.descending(m.reverse) {
                                    I::ArrowDown
                                } else {
                                    I::ArrowUp
                                },
                                12.,
                            )
                            .text_color(p.accent),
                        )
                    })
                    .on_click(cx.listener(move |s, _, _, cx| {
                        let c = &mut s.connections;
                        c.reverse = c.sort == index && !c.reverse;
                        c.sort = index;
                        c.filter();
                        c.scroll = UniformListScrollHandle::new();
                        cx.notify();
                    })),
            )
        }
        let weak = cx.weak_entity();
        let mut table = col().flex_1().min_w_0().min_h_0().child(header);
        if m.visible.is_empty() {
            table = table.child(
                col()
                    .flex_1()
                    .justify_center()
                    .items_center()
                    .gap(px(8.))
                    .child(label(
                        m.fault.unwrap_or(if m.loading && m.updated == 0 {
                            text::loading_table()
                        } else {
                            text::empty()
                        }),
                        p.muted,
                    )),
            )
        } else {
            table = table.child(
                div()
                    .flex_1()
                    .min_h_0()
                    .relative()
                    .child(
                        uniform_list(
                            "network-connections",
                            m.visible.len(),
                            move |rows, _, cx| {
                                weak.update(cx, |s, cx| {
                                    #[cfg(target_os = "macos")]
                                    s.connection_viewport(rows.clone(), cx);
                                    rows.filter(|&i| i < s.connections.visible.len())
                                        .map(|i| s.conn_row(i, p, work, cx))
                                        .collect::<Vec<_>>()
                                })
                                .unwrap_or_default()
                            },
                        )
                        .size_full()
                        .track_scroll(&m.scroll),
                    )
                    .child(p.scrollbar(&m.scroll)),
            )
        }
        let mut main = div()
            .flex()
            .min_h_0()
            .flex_1()
            .when(!horizontal, |v| v.flex_col())
            .child(table);
        if reveal > 0. {
            main = main.child(
                div()
                    .flex_shrink_0()
                    .overflow_hidden()
                    .bg(p.header)
                    .when(horizontal, |area| area.w(px(296. * reveal)).h_full())
                    .when(!horizontal, |area| area.h(px(177. * reveal)).w_full())
                    .when_some(m.picked.as_ref(), |area, item| {
                        area.child(
                            div()
                                .bg(p.panel)
                                .opacity(reveal)
                                .when(horizontal, |inner| inner.w(px(296.)).h_full())
                                .when(!horizontal, |inner| inner.h(px(177.)).w_full())
                                .child(self.connection_panel(item, p, horizontal, cx)),
                        )
                    }),
            );
        }
        #[cfg(windows)]
        let note = if m.table.missing > 0 {
            crate::strings::windows::windows_incomplete()
        } else if !m.rates {
            crate::strings::windows::windows_no_rates()
        } else {
            crate::strings::windows::windows_rates()
        };
        #[cfg(target_os = "macos")]
        let note = if m.fault.is_some() {
            crate::strings::macos::stale()
        } else if m.paused && self.monitor.record.active() {
            crate::strings::macos::paused_while_recording()
        } else if m.paused {
            crate::strings::macos::frozen()
        } else if self.monitor.record.active() {
            crate::strings::macos::recording()
        } else if !m.rates {
            crate::strings::macos::waiting_intervals()
        } else {
            crate::strings::macos::unrecorded()
        };
        p.panel()
            .flex()
            .flex_col()
            .flex_1()
            .min_h_0()
            .mt(px(6.))
            .child(toolbar)
            .child(main)
            .child(p.line())
            .child(
                row()
                    .px(px(14.))
                    .flex_shrink_0()
                    .h(px(30.))
                    .child(label(note, p.muted))
                    .child(fill_space())
                    .when(width > 820., |s| {
                        s.child(label(
                            if m.options.grouped {
                                text::grouping_hint()
                            } else {
                                text::filter_hint()
                            },
                            p.muted,
                        ))
                    }),
            )
    }
}
pub fn search_input(w: &mut Window, cx: &mut Context<Desktop>) -> Entity<InputState> {
    let field = cx.new(|cx| InputState::new(w, cx).placeholder(text::placeholder()));
    cx.subscribe(&field, |s, v, e: &gpui_component::input::InputEvent, cx| {
        if matches!(e, gpui_component::input::InputEvent::Change) {
            s.connections.search(&v.read(cx).value());
            #[cfg(target_os = "macos")]
            s.refresh_live_icons(cx);
            cx.notify();
        }
    })
    .detach();
    field
}

#[derive(Debug, Default, Clone, Copy, PartialEq, Eq)]
enum Column {
    #[default]
    App,
    Pid,
    Protocol,
    Local,
    Remote,
    Status,
    Rate,
}

impl Column {
    fn descending(self, reverse: bool) -> bool {
        (self == Self::Rate) != reverse
    }

    fn title(self) -> &'static str {
        match self {
            Self::App => common::apps(),
            Self::Pid => "PID",
            Self::Protocol => text::protocol(),
            Self::Local => text::local_endpoint(),
            Self::Remote => text::remote_endpoint(),
            Self::Status => common::status(),
            Self::Rate => text::rate(),
        }
    }

    fn value(self, row: &Connection) -> String {
        match self {
            Self::App => crate::strings::metadata(row.app_name()).to_owned(),
            Self::Pid => row.key.pid.to_string(),
            Self::Protocol => match (row.key.protocol, row.key.local.is_ipv6()) {
                (6, false) => "TCP".into(),
                (6, true) => "TCP6".into(),
                (17, false) => "UDP".into(),
                (17, true) => "UDP6".into(),
                (id, _) => format!("#{id}"),
            },
            Self::Local => row.key.local.to_string(),
            Self::Remote => row
                .key
                .remote
                .map_or_else(|| common::no_peer().into(), |peer| peer.to_string()),
            Self::Status => text::status(row.status()).to_owned(),
            Self::Rate => row.bytes.map_or_else(
                || common::unknown().into(),
                |bytes| rate(bytes.total() as f64),
            ),
        }
    }
}

fn connection_columns(width: f32) -> impl Iterator<Item = (Column, f32)> {
    [
        (Column::Pid, 67., width >= 785.),
        (Column::Protocol, 63., true),
        (
            Column::Local,
            if width >= 982. { 182. } else { 136. },
            width >= 745.,
        ),
        (
            Column::Remote,
            if width >= 840. { 210. } else { 155. },
            true,
        ),
        (Column::Status, 98., true),
        (Column::Rate, 110., true),
    ]
    .into_iter()
    .filter_map(|(column, size, visible)| visible.then_some((column, size)))
}

#[cfg(test)]
mod tests {
    use super::{Column, Connections, connection_columns};
    use rustwire_collector::connections::{Connection, Snapshot, SocketKey};

    #[test]
    fn visible_columns_keep_their_sort_identity_across_widths() {
        let columns = |width| {
            connection_columns(width)
                .map(|(c, _)| c)
                .collect::<Vec<_>>()
        };
        assert_eq!(
            columns(640.),
            [
                Column::Protocol,
                Column::Remote,
                Column::Status,
                Column::Rate
            ]
        );
        assert_eq!(
            columns(1200.),
            [
                Column::Pid,
                Column::Protocol,
                Column::Local,
                Column::Remote,
                Column::Status,
                Column::Rate
            ]
        );
    }
    #[test]
    fn rate_sort_keeps_unknown_last_and_matches_the_arrow() {
        let mut model = Connections {
            sort: Column::Rate,
            ..Default::default()
        };
        let mut snapshot = Snapshot::default();
        for (i, value) in [Some(0), None, Some(105)].into_iter().enumerate() {
            snapshot.rows.push(Connection {
                rtt_us: None,
                key: SocketKey {
                    source: rustwire_collector::connections::SnapshotSource::WindowsIpHelper,
                    pid: i as u32 + 1,
                    birth: 5,
                    local: "192.0.2.12:123".parse().unwrap(),
                    remote: None,
                    protocol: 17,
                },
                state: rustwire_collector::connections::SocketState::Udp,
                app: Default::default(),
                bytes: value.map(|rx| rustwire_core::Bytes { rx, tx: 0 }),
            });
        }
        model.replace(snapshot, true);
        assert!(model.sort.descending(model.reverse));
        let first = |model: &Connections| {
            model
                .visible
                .iter()
                .map(|v| match *v {
                    super::Item::Socket(i, _) => i,
                    _ => usize::MAX,
                })
                .collect::<Vec<_>>()
        };
        assert_eq!(first(&model), [2, 0, 1]);
        model.reverse = true;
        model.filter();
        assert!(!model.sort.descending(model.reverse));
        assert_eq!(first(&model), [0, 2, 1]);
        for width in [614., 744., 745., 785., 981., 982., 1200.] {
            let used = connection_columns(width).map(|(_, w)| w).sum::<f32>();
            assert!(width - used >= 142.);
        }
    }
    #[test]
    fn label_search_combines_with_protocol_and_port_without_using_local_ip() {
        let mut c = Connection {
            key: SocketKey {
                source: rustwire_collector::connections::SnapshotSource::WindowsIpHelper,
                protocol: 6,
                pid: 1,
                birth: 1,
                local: "8.8.8.8:53".parse().unwrap(),
                remote: Some("1.0.0.1:853".parse().unwrap()),
            },
            state: rustwire_collector::connections::SocketState::Established,
            app: Default::default(),
            bytes: None,
            rtt_us: None,
        };
        assert!(super::matches_query(&c, "公共 dns tcp :853"));
        assert!(super::matches_query(&c, "public dns tcp :853"));
        assert!(!super::matches_query(&c, "dns udp"));
        assert!(!super::matches_query(&c, "ntp"));
        c.key.remote = None;
        assert!(!super::matches_query(&c, "dns"));
    }

    #[test]
    fn stale_selection_is_not_rebound_to_a_reused_pid() {
        let key = SocketKey {
            source: rustwire_collector::connections::SnapshotSource::WindowsIpHelper,
            protocol: 6,
            pid: 22,
            birth: 100,
            local: "192.0.2.7:345".parse().unwrap(),
            remote: Some("203.0.113.1:443".parse().unwrap()),
        };
        let row = Connection {
            rtt_us: None,
            key,
            app: Default::default(),
            bytes: None,
            state: rustwire_collector::connections::SocketState::Established,
        };
        let mut table = Connections {
            picked: Some(row.clone()),
            ..Default::default()
        };
        table.replace(Snapshot::default(), false);
        assert!(table.stale);
        let mut reused = row.clone();
        reused.key.birth += 1;
        table.replace(
            Snapshot {
                rows: vec![reused],
                missing: 0,
            },
            true,
        );
        assert!(table.stale);
        assert_eq!(table.picked.unwrap().key.birth, 100);
    }
}
