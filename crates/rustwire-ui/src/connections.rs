mod groups;
#[cfg(target_os = "macos")]
mod macos;
pub use groups::Options;
use groups::{Group, Item};

#[cfg(windows)]
use crate::state::Page;
use crate::{format::*, skin::*, state::Desktop};
use gpui::{prelude::*, *};
use gpui_component::{input::InputState, scroll::Scrollbar, tooltip::Tooltip};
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
    pub table: Snapshot,
    #[cfg(target_os = "macos")]
    mac: macos::Session,
    fault: Option<&'static str>,
    visible: Vec<Item>,
    groups: Vec<Group>,
    matched: usize,
    pub options: Options,
    active_group: Option<String>,
    folded: std::collections::HashSet<String>,
    sort: usize,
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
    scroll: UniformListScrollHandle,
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
            return ("快照已暂停".into(), palette.muted);
        }
        if self.updated == 0 {
            return ("正在读取连接…".into(), palette.muted);
        }
        if self.table.missing > 0 {
            return (
                format!("快照不完整 · 跳过 {} 项", self.table.missing),
                palette.warning,
            );
        }
        ("连接快照".into(), palette.teal)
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
        let mut matches = self
            .table
            .rows
            .iter()
            .enumerate()
            .filter_map(|(i, c)| {
                ((!self.options.hide_unowned || c.key.pid != 0)
                    && self.includes(c)
                    && matches_mode(c, self.mode)
                    && c.matches(&self.query))
                .then_some(i)
            })
            .collect::<Vec<_>>();
        let rows = &self.table.rows;
        matches.sort_unstable_by(|&i, &j| {
            let x = &rows[i];
            let y = &rows[j];
            let cmp = match self.sort {
                0 => x.app_name().cmp(y.app_name()),
                1 => x.app.pid.cmp(&y.app.pid),
                2 => x.key.local.port().cmp(&y.key.local.port()),
                3 => x.key.remote.cmp(&y.key.remote),
                4 => x.state.cmp(&y.state),
                5 => y.bytes.map(|b| b.total()).cmp(&x.bytes.map(|b| b.total())),
                6 => x.key.protocol.cmp(&y.key.protocol),
                _ => y
                    .state
                    .eq(&SocketState::Established)
                    .cmp(&x.state.eq(&SocketState::Established))
                    .then_with(|| x.app_name().cmp(y.app_name())),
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
        self.query = term.trim().to_owned();
        self.active_group = None;
        self.folded.clear();
        self.picked = None;
        self.scroll = UniformListScrollHandle::new();
        self.filter();
    }
    pub fn replace(&mut self, table: Snapshot, rates: bool) {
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
                }
            }
        }
        self.fault = None;
        self.table = table;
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
        let can_query = self.monitor.ok() && !self.monitor.status.version.starts_with("0.2.");
        let task = cx.background_spawn(async move {
            #[cfg(feature = "ui-qa")]
            let mut table = if simulated {
                crate::qa_service::fixture_connections()
            } else {
                connections::snapshot()
            };
            #[cfg(not(feature = "ui-qa"))]
            let mut table = connections::snapshot();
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
        let ip6 = c.key.local.is_ipv6();
        let proto = match (c.key.protocol, ip6) {
            (6, false) => "TCP",
            (6, true) => "TCP6",
            (_, false) => "UDP",
            _ => "UDP6",
        };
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
                    .child(c.app_name().to_owned()),
            );
        for (value, w) in connection_columns(width, Some(c)) {
            let tip = value.clone();
            line = line.child(
                div()
                    .id(("field", w as usize))
                    .flex_shrink_0()
                    .w(px(w))
                    .px(px(6.))
                    .truncate()
                    .text_size(px(12.))
                    .text_color(if selected { p.accent } else { p.fg })
                    .child(if value == "$proto" {
                        proto.to_owned()
                    } else {
                        value
                    })
                    .tooltip(move |window, cx| {
                        Tooltip::new(if tip == "$proto" {
                            proto.to_owned()
                        } else {
                            tip.clone()
                        })
                        .build(window, cx)
                    }),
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
            .unwrap_or_else(|| "无远端".into());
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
            .overflow_y_scroll()
            .when(wide, |s| s.h_full().w(px(296.)).border_l_1())
            .when(!wide, |s| s.w_full().h(px(177.)).border_t_1())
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
                            .child(c.app_name().to_owned()),
                    )
                    .child(fill_space())
                    .child(p.glyph("copy-socket", I::Copy, "复制详情", false).on_click(
                        cx.listener(move |s, _, _, cx| {
                            cx.write_to_clipboard(ClipboardItem::new_string(info.clone()));
                            s.toast("已复制", cx)
                        }),
                    ))
                    .child(p.glyph("dismiss-socket", I::X, "关闭详情", false).on_click(
                        cx.listener(|s, _, _, cx| {
                            s.connections.cancel_lookup();
                            s.connections.picked = None;
                            cx.notify()
                        }),
                    )),
            );
        if self.connections.stale {
            panel = panel.child(label("连接已消失或进程身份发生变化", p.warning))
        }
        if self.has_connection_history() {
            panel = panel.child(
                p.button("socket-history", true)
                    .child(icon(I::ChartSpline, 14.))
                    .child(if self.connections.lookup.is_some() {
                        "正在匹配应用…"
                    } else if c.key.remote.is_some() {
                        "查看应用与远端历史"
                    } else {
                        "查看应用协议历史"
                    })
                    .tooltip(|w, cx| {
                        Tooltip::new("按应用身份和协议查看最近 1 小时；有远端时同时限定地址和端口")
                            .build(w, cx)
                    })
                    .on_click(cx.listener(|s, _, w, cx| s.open_connection_history(w, cx))),
            );
        }
        for (name, value) in [
            ("状态", format!("{} · PID {}", c.status(), c.key.pid)),
            ("本地端点", local),
            ("远端", peer),
            (
                "进程启动",
                c.key
                    .started_at()
                    .map(stamp)
                    .unwrap_or_else(|| "无法确认".into()),
            ),
            (
                "路径",
                if c.app.path.is_empty() {
                    "不可用".into()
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
        panel
    }
    fn refresh_controls(&self, toolbar: Div, p: Skin, width: f32, cx: &mut Context<Self>) -> Div {
        let m = &self.connections;
        toolbar
            .child(fill_space())
            .when(width > 830., |s| {
                s.child(label(
                    if m.fault.is_some() {
                        "未更新".to_owned()
                    } else if m.updated == 0 {
                        "正在读取…".to_owned()
                    } else {
                        time(m.updated, "%H:%M:%S")
                    },
                    p.muted,
                ))
            })
            .child(
                p.glyph("refresh-sockets", I::RefreshCw, "立即刷新", false)
                    .on_click(cx.listener(|s, _, _, cx| s.refresh_connections(true, cx))),
            )
            .child(
                p.button("pause-sockets", m.paused)
                    .child(if m.paused { "继续" } else { "暂停" })
                    .on_click(cx.listener(|s, _, w, cx| {
                        s.focus.focus(w, cx);
                        s.pause_connections(cx)
                    })),
            )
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
        let work = width
            - if m.picked.is_some() && horizontal {
                296.
            } else {
                0.
            };
        let mut toolbar = row()
            .flex_shrink_0()
            .gap(px(3.))
            .h(px(46.))
            .px(px(12.))
            .child(
                div()
                    .font_weight(FontWeight::SEMIBOLD)
                    .child(format!("连接  {}", count(m.visible() as i64)))
                    .mr(px(8.)),
            );
        #[cfg(target_os = "macos")]
        {
            let title = if width > 740. {
                format!("进程  {}", m.process_count())
            } else {
                "进程".to_owned()
            };
            toolbar = toolbar.child(p.button("processes", false).child(title).on_click(
                cx.listener(|desktop, _, window, cx| desktop.show_processes(window, cx)),
            ));
        }
        for (i, name) in ["全部", "TCP", "UDP", "监听", "已建立"]
            .into_iter()
            .enumerate()
        {
            toolbar = toolbar.child(p.button(("kind", i), m.mode == i).child(name).on_click(
                cx.listener(move |s, _, _, cx| {
                    let c = &mut s.connections;
                    c.mode = i;
                    c.search(&c.query.clone());
                    cx.notify();
                }),
            ))
        }
        toolbar = toolbar
            .child(p.sep().mx(px(6.)))
            .child(
                p.glyph(
                    "group-sockets",
                    I::ListTree,
                    crate::TIP_GROUP,
                    m.options.grouped,
                )
                .on_click(cx.listener(|s, _, w, cx| s.toggle_connection_groups(w, cx))),
            )
            .child(
                p.glyph(
                    "unowned-sockets",
                    I::EyeOff,
                    "隐藏无进程归属的连接",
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
        let mut header = row()
            .h(px(30.))
            .flex_shrink_0()
            .px(px(11.))
            .gap_0()
            .border_b_1()
            .border_color(p.stroke);
        let mut cols = connection_columns(work, None);
        cols.insert(0, ("应用".into(), 0.));
        for (i, (title, w)) in cols.into_iter().enumerate() {
            let index = match title.as_str() {
                "PID" => 1,
                "本地端点" => 2,
                "远程端点" => 3,
                "状态" => 4,
                "速率" => 5,
                "协议" => 6,
                _ => 0,
            };
            header = header.child(
                row()
                    .id(("connection-label", i))
                    .h_full()
                    .px(px(6.))
                    .gap(px(4.))
                    .when(w == 0., |v| v.flex_1().min_w_0().pl(px(22.)))
                    .when(w > 0., |v| v.w(px(w)).flex_shrink_0())
                    .cursor_pointer()
                    .hover(move |v| v.bg(p.hover))
                    .child(label(title, p.muted))
                    .when(m.sort == index, |v| {
                        v.child(
                            icon(if m.reverse { I::ArrowDown } else { I::ArrowUp }, 12.)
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
                            "正在读取连接表…"
                        } else {
                            "没有匹配的连接"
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
                    .child(Scrollbar::vertical(&m.scroll).viewport_from_layout()),
            )
        }
        let mut main = div()
            .flex()
            .min_h_0()
            .flex_1()
            .when(!horizontal, |v| v.flex_col())
            .child(table);
        if let Some(item) = &m.picked {
            main = main.child(self.connection_panel(item, p, horizontal, cx));
        }
        #[cfg(windows)]
        let note = if m.table.missing > 0 {
            "部分系统连接表暂不可用"
        } else if !m.rates {
            "IP Helper 快照 · 暂无逐连接速率，UDP 只显示本地绑定"
        } else {
            "仅对能匹配进程实例和套接字的流量显示速率，未知不记为零"
        };
        #[cfg(target_os = "macos")]
        let note = if m.fault.is_some() {
            "已停止显示旧数据，下一次有效读数将重建基线"
        } else if m.paused && self.monitor.record.active() {
            "快照显示已暂停 · 本机仍在记录"
        } else if m.paused {
            "当前为暂停时的快照"
        } else if self.monitor.record.active() {
            "正在记录可比的 nettop 差值 · 短连接可能遗漏"
        } else if !m.rates {
            "nettop · 相邻读数不足，未知速率不计为零"
        } else {
            "nettop 差值 · 短连接可能遗漏，不写入历史"
        };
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
                            .child(p.button("all-processes", true).child("‹ 进程").on_click(
                                cx.listener(|desktop, _, window, cx| {
                                    desktop.show_processes(window, cx)
                                }),
                            ))
                            .child(label(format!("{}  ·  PID {}", scope.name, scope.pid), p.fg))
                            .when(
                                !m.mac.processes.iter().any(|item| {
                                    item.app.pid == scope.pid && item.app.created == scope.created
                                }),
                                |line| line.child(label("该进程已不在快照中", p.warning)),
                            ),
                    )
                });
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
                                "← → 折叠或展开 · Enter 查看"
                            } else {
                                "搜索格式  pid:1234  :443  tcp"
                            },
                            p.muted,
                        ))
                    }),
            )
    }
}
pub fn search_input(w: &mut Window, cx: &mut Context<Desktop>) -> Entity<InputState> {
    let field = cx.new(|cx| InputState::new(w, cx).placeholder("搜索进程、IP、PID 或 :端口"));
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

fn connection_columns(width: f32, c: Option<&Connection>) -> Vec<(String, f32)> {
    let mut columns = Vec::new();
    let mut add = |title: &str, w: f32, item: fn(&Connection) -> String| {
        columns.push((c.map_or_else(|| title.to_string(), item), w))
    };
    if width > 715. {
        add("PID", 67., |r| r.key.pid.to_string());
    }
    add("协议", 63., |_| "$proto".into());
    add(
        "本地端点",
        if width > 890. { 196. } else { 134. },
        |r| r.key.local.to_string(),
    );
    add(
        "远程端点",
        if width > 890. { 203. } else { 145. },
        |r| {
            r.key
                .remote
                .map(|v| v.to_string())
                .unwrap_or_else(|| "无远端".into())
        },
    );
    add("状态", 98., |r| r.status().to_owned());
    if width > 980. {
        add("速率", 113., |r| {
            r.bytes
                .map_or_else(|| "未知".into(), |b| rate(b.total() as f64))
        });
    }
    columns
}

#[cfg(test)]
mod tests {
    use super::Connections;
    use rustwire_collector::connections::{Connection, Snapshot, SocketKey};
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
