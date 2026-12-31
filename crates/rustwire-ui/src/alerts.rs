use crate::call;
use crate::strings::{alerts as text, common};
use crate::{
    format::*,
    skin::*,
    state::{Desktop, Page},
};
use gpui::{prelude::*, *};
use gpui_kit_assets::IconName as I;
use rustwire_core::{Alert, Feed, Filter, Kind, Policy, Reply, Request, Status};
use std::collections::{HashSet, VecDeque};

#[derive(Default)]
pub struct Alerts {
    pub feed: Feed,
    pub filter: Option<Kind>,
    pub busy: bool,
    pub editing: bool,
    pub draft: Policy,
    pub error: String,
    pub unread: bool,
    cursor: i64,
    initialized: bool,
    pub history: Vec<i64>,
    last_refresh: i64,
    before: i64,
    serial: u64,
    pub(crate) scroll: UniformListScrollHandle,
    pub(crate) rules_scroll: ScrollHandle,
    session: Session,
}
#[derive(Default)]
struct Session {
    first: i64,
    last: i64,
    apps: HashSet<i64>,
    hosts: HashSet<Vec<u8>>,
    seen: VecDeque<Alert>,
    spike_until: i64,
    quota_month: i64,
    next: i64,
    legacy_busy: bool,
}

fn read_feed(before: i64, kind: Option<Kind>) -> anyhow::Result<Feed> {
    if let Reply::Events(feed) = call(Request::Alerts { before, kind })? {
        Ok(feed)
    } else {
        anyhow::bail!(text::not_supported())
    }
}
fn read_since(
    start: i64,
    end: i64,
    hosts: bool,
    udp_only: bool,
) -> anyhow::Result<Vec<rustwire_core::Entry>> {
    let mut result = Vec::new();
    for page in 0..8 {
        let f = Filter {
            width: 1,
            start,
            end,
            hosts,
            page,
            protocol: udp_only.then_some(17),
            ..Default::default()
        };
        if let Reply::History(mut v) = call(Request::History(f))? {
            result.append(&mut v.rows);
            if !v.more {
                break;
            }
        } else {
            break;
        }
    }
    Ok(result)
}
impl Session {
    fn push(
        &mut self,
        at: i64,
        kind: Kind,
        app: Option<i64>,
        title: String,
        host: Option<String>,
        value: u64,
    ) {
        self.next += 1;
        self.seen.push_front(Alert {
            id: self.next,
            at,
            kind,
            app,
            title,
            host,
            value,
        });
        self.seen.truncate(2000);
    }
    fn view(&self, kind: Option<Kind>) -> Vec<Alert> {
        self.seen
            .iter()
            .filter(|v| kind.is_none_or(|k| k == v.kind))
            .cloned()
            .collect()
    }
}

impl Desktop {
    pub fn modern_service(&self) -> bool {
        self.monitor.available && self.monitor.status.recent_event.is_some()
    }
    pub fn refresh_alerts(&mut self, cx: &mut Context<Self>) {
        if !self.modern_service() {
            self.alerts.feed.items = self.alerts.session.view(self.alerts.filter);
            self.alerts.feed.policy = self.prefs.policy.clone();
            self.alerts.feed.more = false;
            cx.notify();
            return;
        }
        self.alerts.busy = true;
        self.alerts.serial += 1;
        let serial = self.alerts.serial;
        let before = self.alerts.before;
        let kind = self.alerts.filter;
        let task = cx.background_spawn(async move { read_feed(before, kind) });
        cx.spawn(async move |this, cx| {
            let result = task.await;
            let _ = this.update(cx, |s, cx| {
                if serial != s.alerts.serial {
                    return;
                }
                s.alerts.busy = false;
                match result {
                    Ok(feed) => {
                        s.alerts.feed = feed;
                        s.alerts.error.clear();
                    }
                    Err(e) => s.alerts.error = e.to_string(),
                }
                cx.notify();
            });
        })
        .detach()
    }

    /// A new desktop may be used before an elevated service update. For old
    /// servers use only post-launch, live observations. Do not replay imports.
    pub fn on_live_alerts(&mut self, cx: &mut Context<Self>) {
        if !self.monitor.available {
            return;
        }
        let status = self.monitor.status.clone();
        if let Some(cursor) = status.recent_event {
            let changed = self.alerts.initialized && cursor > self.alerts.cursor;
            self.alerts.initialized = true;
            self.alerts.cursor = cursor;
            if changed {
                self.notify_event()
            }
            if self.page == Page::Events
                && !self.alerts.busy
                && self.alerts.before == 0
                && (changed || status.at - self.alerts.last_refresh >= 10)
            {
                self.alerts.last_refresh = status.at;
                self.refresh_alerts(cx)
            }
        } else if self.monitor.ok() {
            self.legacy_tick(self.monitor.status.clone(), cx)
        }
    }
    fn notify_event(&mut self) {
        self.alerts.unread = self.page != Page::Events;
        if self.alerts.unread
            && self.prefs.notifications
            && let Some(tray) = &self.monitor.tray
        {
            tray.alert()
        }
    }

    fn legacy_tick(&mut self, status: Status, cx: &mut Context<Self>) {
        let session = &mut self.alerts.session;
        let p = &self.prefs.policy;
        if session.first == 0 {
            session.first = status.at;
            session.last = status.at;
        }
        let bytes = status.totals.total();
        if p.spike && bytes >= p.bytes_per_second && status.at >= session.spike_until {
            session.spike_until = status.at + 600;
            session.push(
                status.at,
                Kind::Spike,
                None,
                text::local_total().into(),
                None,
                bytes,
            )
        }
        if session.legacy_busy || status.bounds.is_none() {
            return;
        }
        let refresh_budget =
            self.alerts.last_refresh == 0 || status.at - self.alerts.last_refresh >= 60;
        if !refresh_budget && status.at - session.last < 10 {
            return;
        }
        let after = session.last.max(status.at - 30);
        let end = (status.at - 1).max(after);
        session.legacy_busy = true;
        let at = status.at;
        let udp_only = self.monitor.legacy();
        let task = cx.background_spawn(async move {
            let mut monthly = None;
            if refresh_budget {
                let start = rustwire_core::local_month(at)?;
                if let Reply::History(v) = call(Request::History(Filter {
                    start,
                    width: 1,
                    ..Default::default()
                }))? {
                    monthly = Some((start, v.rx as u64 + v.tx as u64))
                }
            }
            let (apps, hosts) = if after < end {
                (
                    read_since(after, end, false, false)?,
                    read_since(after, end, true, udp_only)?,
                )
            } else {
                (vec![], vec![])
            };
            Ok::<_, anyhow::Error>((monthly, apps, hosts))
        });
        cx.spawn(async move |this, cx| {
            let result = task.await;
            let _ = this.update(cx, move |s, cx| {
                let a = &mut s.alerts;
                let session = &mut a.session;
                session.legacy_busy = false;
                let Ok((monthly, apps, hosts)) = result else {
                    return;
                };
                let p = &s.prefs.policy;
                if let Some((month, bytes)) = monthly {
                    a.feed.month_start = month;
                    a.feed.month_bytes = bytes;
                    if a.last_refresh != 0
                        && p.quota
                        && session.quota_month != month
                        && bytes >= p.monthly_bytes
                    {
                        session.quota_month = month;
                        session.push(
                            at,
                            Kind::Quota,
                            None,
                            text::monthly_total().into(),
                            None,
                            bytes,
                        );
                    }
                    a.last_refresh = at;
                }
                session.last = end;
                for row in apps {
                    if let Some(id) = row.app
                        && session.apps.len() < 100000
                        && session.apps.insert(id)
                        && p.first
                    {
                        session.push(
                            end - 1,
                            Kind::App,
                            Some(id),
                            row.name,
                            None,
                            row.rx as u64 + row.tx as u64,
                        )
                    }
                }
                for row in hosts {
                    if let Some(host) = row.host
                        && session.hosts.len() < 100000
                        && session.hosts.insert(host)
                        && p.hosts
                    {
                        session.push(
                            end - 1,
                            Kind::Host,
                            None,
                            common::local().into(),
                            Some(row.name),
                            row.rx as u64 + row.tx as u64,
                        )
                    }
                }
                let changed = a.cursor != session.next;
                a.cursor = session.next;
                a.feed.items = session.view(a.filter);
                a.feed.policy = p.clone();
                if changed {
                    s.notify_event()
                }
                if changed || s.page == Page::Events {
                    cx.notify()
                }
            });
        })
        .detach();
    }

    pub(crate) fn save_policy(&mut self, cx: &mut Context<Self>) {
        let rules = self.alerts.draft.clone();
        if let Err(e) = rules.validate() {
            self.alerts.error = e.to_string();
            cx.notify();
            return;
        }
        if !self.modern_service() {
            self.prefs.policy = rules.clone();
            self.alerts.feed.policy = rules;
            self.alerts.editing = false;
            self.alerts.error.clear();
            self.save(cx);
            self.toast(text::session_saved(), cx);
            return;
        }
        if self.alerts.busy {
            return;
        }
        self.alerts.busy = true;
        let task = cx.background_spawn(async move { call(Request::Settings(rules)) });
        cx.spawn(async move |this, cx| {
            let result = task.await;
            let _ = this.update(cx, |s, cx| {
                s.alerts.busy = false;
                if let Ok(Reply::Settings(p)) = result {
                    s.alerts.feed.policy = p;
                    s.alerts.editing = false;
                    s.alerts.error.clear();
                    s.toast(text::service_saved(), cx);
                } else {
                    s.alerts.error = text::save_failed().into();
                    cx.notify()
                }
            });
        })
        .detach();
    }

    pub(crate) fn event_go(&mut self, event: &Alert, w: &mut Window, cx: &mut Context<Self>) {
        if !self.monitor.available {
            return;
        }
        let Some(bounds) = self.monitor.status.bounds else {
            return;
        };
        self.live(w, cx);
        self.filter.hosts = event.kind == Kind::Host;
        let peer = event
            .host
            .as_deref()
            .and_then(|s| s.parse().ok())
            .map(rustwire_core::ip_blob);
        if event.app.is_some() || peer.is_some() {
            self.filter.app = event.app;
            self.filter.host = peer.clone();
            let name = match (&event.host, event.app) {
                (Some(host), Some(_)) => format!("{} · {host}", event.title),
                (Some(host), None) => host.clone(),
                _ => event.title.clone(),
            };
            self.scope = Some(rustwire_core::Entry {
                app: event.app,
                host: peer,
                name,
                ..Default::default()
            });
            if self.monitor.legacy() && event.kind == Kind::Host {
                // The compatibility feed can only establish remote UDP traffic.
                self.filter.protocol = Some(17);
                self.connection_scope = Some(crate::connection_history::ConnectionScope {
                    peer: None,
                    protocol: 17,
                });
            }
        } else if event.kind == Kind::App && !event.title.is_empty() {
            // An older peer may not expose an ID. Preserve that distinction:
            // a name is a list search, not an attribution filter on the curve.
            self.search
                .update(cx, |v, cx| v.set_value(event.title.clone(), w, cx));
            self.filter.search = event.title.clone();
            self.toast(text::legacy_search_only(), cx);
        }
        self.span(fit(event.at - 30, 60, bounds), true, cx);
    }

    fn preferences(&self, p: Skin, cx: &mut Context<Self>) -> impl IntoElement {
        let a = &self.alerts;
        let settings = &a.draft;
        let mut stack = col()
            .max_w(px(800.))
            .w_full()
            .flex_shrink_0()
            .gap(px(10.))
            .px(px(15.))
            .py(px(12.))
            .child(
                row()
                    .justify_between()
                    .child(div().font_weight(FontWeight::SEMIBOLD).child(text::rules()))
                    .child(label(
                        if self.modern_service() {
                            text::active_service()
                        } else {
                            text::active_desktop()
                        },
                        p.muted,
                    )),
            );
        for (i, (name, description, enabled)) in [
            (
                text::first_connection(),
                text::once_per_app(),
                settings.first,
            ),
            (text::new_host(), text::first_remote_ip(), settings.hosts),
            (text::spike(), text::spike_hint(), settings.spike),
            (text::quota(), text::quota_hint(), settings.quota),
        ]
        .into_iter()
        .enumerate()
        {
            stack = stack.child(p.line()).child(
                row()
                    .gap(px(10.))
                    .child(div().w(px(78.)).child(name))
                    .child(
                        div()
                            .text_color(p.muted)
                            .text_size(px(12.))
                            .flex_1()
                            .child(description),
                    )
                    .child(
                        p.button(("policy", i), enabled)
                            .child(if enabled {
                                common::enabled()
                            } else {
                                common::disabled()
                            })
                            .on_click(cx.listener(move |s, _, _, cx| {
                                let p = &mut s.alerts.draft;
                                let field = match i {
                                    0 => &mut p.first,
                                    1 => &mut p.hosts,
                                    2 => &mut p.spike,
                                    _ => &mut p.quota,
                                };
                                *field = !*field;
                                cx.notify()
                            })),
                    ),
            );
            if i == 2 || i == 3 {
                let rate = i == 2;
                let labels = if rate {
                    [1, 5, 10, 25, 50, 100]
                } else {
                    [5, 20, 50, 100, 500, 1000]
                };
                let mut controls = row().gap(px(3.)).child(
                    label(
                        if rate {
                            text::threshold()
                        } else {
                            text::package_size()
                        },
                        p.muted,
                    )
                    .w(px(87.)),
                );
                for n in labels {
                    let val = n * if rate { 1_000_000 } else { 1_000_000_000 };
                    let selected = if rate {
                        settings.bytes_per_second
                    } else {
                        settings.monthly_bytes
                    };
                    controls = controls.child(
                        p.button(("threshold", val as usize + i), selected == val)
                            .child(n.to_string())
                            .on_click(cx.listener(move |s, _, _, cx| {
                                if rate {
                                    s.alerts.draft.bytes_per_second = val
                                } else {
                                    s.alerts.draft.monthly_bytes = val
                                }
                                cx.notify()
                            })),
                    )
                }
                stack = stack.child(controls);
            }
        }
        stack = stack
            .child(p.line())
            .child(
                row()
                    .gap(px(10.))
                    .child(text::tray_notifications())
                    .child(label(text::privacy(), p.muted))
                    .child(fill_space())
                    .child(
                        p.button("alerts-notifications", self.prefs.notifications)
                            .child(if self.prefs.notifications {
                                common::enabled()
                            } else {
                                common::disabled()
                            })
                            .on_click(cx.listener(|s, _, _, cx| {
                                s.prefs.notifications = !s.prefs.notifications;
                                s.save(cx);
                                cx.notify()
                            })),
                    ),
            )
            .when(!a.error.is_empty(), |s| {
                s.child(label(a.error.clone(), p.warning))
            })
            .child(
                row()
                    .gap(px(10.))
                    .child(
                        p.primary("save-policy")
                            .child(text::save_rules())
                            .on_click(cx.listener(|s, _, _, cx| s.save_policy(cx))),
                    )
                    .child(
                        p.button("cancel-policy", false)
                            .child(common::back())
                            .on_click(cx.listener(|s, _, _, cx| {
                                s.alerts.editing = false;
                                cx.notify()
                            })),
                    ),
            );
        p.scroll_column(
            &a.rules_scroll,
            col().id("event-prefs").items_center().child(stack),
        )
        .flex_1()
    }
    pub fn event_page(&self, p: Skin, width: f32, cx: &mut Context<Self>) -> AnyElement {
        if cfg!(target_os = "macos") && !self.monitor.available {
            let stopped = self.monitor.stopped;
            return col()
                .flex_1()
                .pt(px(7.))
                .child(
                    p.panel()
                        .flex()
                        .flex_col()
                        .items_center()
                        .justify_center()
                        .flex_1()
                        .gap(px(12.))
                        .child(icon(I::Bell, 24.).text_color(p.muted))
                        .child(
                            div()
                                .font_weight(FontWeight::SEMIBOLD)
                                .child(text::unavailable()),
                        )
                        .child(
                            div()
                                .text_size(px(13.))
                                .text_color(p.muted)
                                .text_center()
                                .max_w(px(480.))
                                .child(text::no_snapshot_alerts()),
                        )
                        .child(
                            p.button("events-observation", true)
                                .child(if stopped {
                                    text::open_settings()
                                } else {
                                    text::open_connections()
                                })
                                .on_click(cx.listener(move |desktop, _, window, cx| {
                                    desktop.change_page(
                                        if stopped {
                                            Page::Settings
                                        } else {
                                            Page::Connections
                                        },
                                        window,
                                        cx,
                                    )
                                })),
                        ),
                )
                .into_any_element();
        }
        let a = &self.alerts;
        if a.editing {
            return p
                .panel()
                .mt(px(6.))
                .flex()
                .flex_col()
                .min_h_0()
                .flex_1()
                .child(self.preferences(p, cx))
                .into_any_element();
        }
        let feed = &a.feed;
        let ratio = feed.month_bytes as f64 / feed.policy.monthly_bytes.max(1) as f64;
        let mut tools = row().gap(px(4.)).px(px(12.)).h(px(44.)).flex_shrink_0();
        for (i, kind) in [
            None,
            Some(Kind::App),
            Some(Kind::Host),
            Some(Kind::Spike),
            Some(Kind::Quota),
        ]
        .into_iter()
        .enumerate()
        {
            tools = tools.child(
                p.button(("event-filter", i), kind == a.filter)
                    .child(kind.map_or(common::all(), text::kind))
                    .on_click(cx.listener(move |s, _, _, cx| {
                        s.alerts.filter = kind;
                        s.alerts.before = 0;
                        s.alerts.history.clear();
                        s.alerts.scroll = UniformListScrollHandle::new();
                        s.refresh_alerts(cx)
                    })),
            )
        }
        tools = tools
            .child(fill_space())
            .when(!a.history.is_empty(), |s| {
                s.child(
                    p.glyph(
                        "events-prev",
                        I::ChevronLeft,
                        common::previous_page(),
                        false,
                    )
                    .on_click(cx.listener(|s, _, _, cx| {
                        s.alerts.before = s.alerts.history.pop().unwrap_or(0);
                        s.refresh_alerts(cx)
                    })),
                )
            })
            .when(feed.more, |s| {
                s.child(
                    p.glyph("events-next", I::ChevronRight, common::next_page(), false)
                        .on_click(cx.listener(|s, _, _, cx| {
                            if let Some(item) = s.alerts.feed.items.last() {
                                s.alerts.history.push(s.alerts.before);
                                s.alerts.before = item.id;
                                s.refresh_alerts(cx)
                            }
                        })),
                )
            })
            .child(
                p.glyph("refresh-alerts", I::RefreshCw, common::refresh(), false)
                    .on_click(cx.listener(|s, _, _, cx| {
                        s.alerts.history.clear();
                        s.alerts.before = 0;
                        s.refresh_alerts(cx)
                    })),
            );
        let mut content = p
            .panel()
            .mt(px(8.))
            .flex_1()
            .min_h_0()
            .flex()
            .flex_col()
            .child(tools)
            .child(p.line());
        if feed.items.is_empty() || !a.error.is_empty() {
            let message = if !a.error.is_empty() {
                a.error.as_str()
            } else if a.busy {
                common::reading()
            } else if !self.monitor.ok() {
                text::start_service()
            } else {
                text::empty()
            };
            content = content.child(
                row()
                    .justify_center()
                    .flex_1()
                    .child(label(message.to_string(), p.muted)),
            )
        } else {
            let weak = cx.weak_entity();
            let list = uniform_list("events", feed.items.len(), move |range, _, cx| {
                weak.update(cx, |s, cx| {
                    range
                        .filter_map(|index| {
                            let ev = s.alerts.feed.items.get(index)?.clone();
                            let (ico, ink) = match ev.kind {
                                Kind::App => (I::AppWindow, p.accent),
                                Kind::Host => (I::Globe, p.up_text),
                                Kind::Spike => (I::Activity, p.warning),
                                Kind::Quota => (I::Gauge, p.warning),
                            };
                            let title = if ev.kind == Kind::Quota {
                                text::monthly_total().into()
                            } else if ev.title.is_empty() {
                                text::month_to_date().into()
                            } else {
                                ev.title.clone()
                            };
                            let host = ev.host.clone().unwrap_or_default();
                            Some(
                                row()
                                    .id(("event", index))
                                    .w_full()
                                    .gap(px(10.))
                                    .h(px(37.))
                                    .px(px(14.))
                                    .hover(move |s| s.bg(p.hover))
                                    .cursor_pointer()
                                    .child(
                                        label(time(ev.at, "%m-%d %H:%M:%S"), p.muted).w(px(103.)),
                                    )
                                    .child(icon(ico, 16.).text_color(ink))
                                    .child(
                                        div()
                                            .w(px(if crate::strings::english() {
                                                94.
                                            } else {
                                                69.
                                            }))
                                            .child(text::kind(ev.kind)),
                                    )
                                    .child(div().truncate().flex_1().child(title))
                                    .child(
                                        div()
                                            .truncate()
                                            .max_w(relative(0.32))
                                            .text_color(p.muted)
                                            .child(host),
                                    )
                                    .child(div().w(px(88.)).text_right().child(
                                        if ev.kind == Kind::Spike {
                                            rate(ev.value as f64)
                                        } else {
                                            amount(ev.value as f64)
                                        },
                                    ))
                                    .child(icon(I::ChevronRight, 13.).text_color(p.muted))
                                    .on_click(
                                        cx.listener(move |s, _, w, cx| s.event_go(&ev, w, cx)),
                                    ),
                            )
                        })
                        .collect::<Vec<_>>()
                })
                .unwrap_or_default()
            })
            .track_scroll(&a.scroll)
            .size_full();
            content = content.child(
                div()
                    .relative()
                    .flex_1()
                    .min_h_0()
                    .child(list)
                    .child(p.scrollbar(&a.scroll)),
            )
        }
        let msg = if !self.monitor.available {
            text::no_replay()
        } else if self.modern_service() {
            text::service_feed()
        } else if self.monitor.legacy() {
            text::legacy_udp_only()
        } else {
            text::legacy_session()
        };
        col()
            .flex_1()
            .min_h_0()
            .pt(px(7.))
            .child(
                p.panel()
                    .flex()
                    .flex_col()
                    .p(px(14.))
                    .gap(px(9.))
                    .flex_shrink_0()
                    .child(
                        row()
                            .gap(px(11.))
                            .child(icon(I::Gauge, 19.).text_color(p.accent))
                            .child(text::month_usage())
                            .child(
                                div()
                                    .text_size(px(19.))
                                    .font_weight(FontWeight::SEMIBOLD)
                                    .child(amount(feed.month_bytes as f64)),
                            )
                            .when(feed.policy.quota, |s| {
                                s.child(label(
                                    format!(
                                        "/ {}   {:.1}%",
                                        amount(feed.policy.monthly_bytes as f64),
                                        ratio * 100.
                                    ),
                                    p.muted,
                                ))
                            })
                            .when(!feed.policy.quota && width > 730., |s| {
                                s.child(label(text::quota_disabled(), p.muted))
                            })
                            .child(fill_space())
                            .child(
                                p.button("event-settings", false)
                                    .bg(p.raised)
                                    .border_color(p.stroke)
                                    .child(icon(I::Settings, 15.))
                                    .child(text::rules())
                                    .on_click(cx.listener(|s, _, _, cx| {
                                        s.alerts.draft = s.alerts.feed.policy.clone();
                                        s.alerts.editing = true;
                                        cx.notify()
                                    })),
                            ),
                    )
                    .when(feed.policy.quota, |s| {
                        s.child(
                            track(
                                p.grid,
                                [(
                                    ratio.min(1.) as f32,
                                    if ratio > 0.9 { p.warning } else { p.teal },
                                )],
                            )
                            .w_full()
                            .h(px(5.)),
                        )
                    })
                    .child(label(msg, p.muted)),
            )
            .child(content)
            .into_any_element()
    }
}
