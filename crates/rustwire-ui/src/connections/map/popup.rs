//! A transient region inspector. The map and list share a single snapshot,
//! even if a newer sample arrives while the pointer is pressed.
use super::{Connection, Desktop, Map, data::Route, paint::project};
use crate::{
    format::rate,
    skin::*,
    strings::{common, map as text},
};
use gpui::{prelude::*, *};
use gpui_kit_assets::IconName as I;

const ROW: f32 = 48.;
const HEADER: f32 = 40.;
const EDGE: f32 = 9.;
const GAP: f32 = 16.;

pub(super) fn placement(view: Bounds<Pixels>, spot: Point<Pixels>, count: usize) -> Bounds<Pixels> {
    let toward_right = spot.x <= view.center().x;
    let room = if toward_right {
        view.right() - spot.x
    } else {
        spot.x - view.left()
    };
    let width = px((f32::from(room) - GAP - EDGE).clamp(1., 354.));
    let rows = count.min(6) as f32;
    let height =
        px((HEADER + ROW * rows + 7.).min((f32::from(view.size.height) - 2. * EDGE).max(1.)));
    let x = if toward_right {
        spot.x + px(GAP)
    } else {
        spot.x - px(GAP) - width
    };
    let y = (spot.y - px(HEADER + ROW * 0.5))
        .min(view.bottom() - height - px(EDGE))
        .max(view.top() + px(EDGE));
    bounds(point(x, y), size(width, height))
}

impl Map {
    pub(super) fn focused(&self) -> Option<&Route> {
        if self.picking {
            return None;
        }
        self.data.route(self.focus()?)
    }

    pub(super) fn popup_bounds(&self, route: &Route) -> Bounds<Pixels> {
        let rect = self.viewport.get();
        placement(rect, project(rect, route.at), route.sockets())
    }

    pub(super) fn hover(&mut self, pos: Point<Pixels>) -> bool {
        if self.picking || self.selected.is_some() {
            return false;
        }
        if let Some(route) = self.focused() {
            // Bridge the gap between the dot and the popup. The pointer can
            // enter the scrollable list without first dismissing it.
            if self.popup_bounds(route).dilate(px(6.)).contains(&pos) {
                return false;
            }
        }
        let next = self.nearest(pos);
        if next == self.hovered {
            return false;
        }
        self.hovered = next;
        self.popup_scroll = UniformListScrollHandle::new();
        true
    }

    pub(super) fn pin(&mut self, next: Option<&'static str>) {
        let old = self.focus();
        self.selected = next.filter(|code| Some(*code) != self.selected);
        self.hovered = None;
        if self.selected != old {
            self.popup_scroll = UniformListScrollHandle::new();
        }
    }

    pub(crate) fn visible_members(&self) -> impl Iterator<Item = &Connection> {
        let offset = self.popup_scroll.0.borrow().base_handle.offset();
        let start = (f32::from(-offset.y) / ROW) as usize;
        self.focused()
            .into_iter()
            .flat_map(move |route| route.members.iter().skip(start.saturating_sub(2)).take(12))
            .filter_map(|&index| self.data.table.rows.get(index))
    }
}

impl Desktop {
    fn region_socket(
        &self,
        conn: &Connection,
        index: usize,
        p: Skin,
        fresh: bool,
        cx: &mut Context<Self>,
    ) -> Stateful<Div> {
        let protocol = match conn.key.protocol {
            6 => "TCP".to_owned(),
            17 => "UDP".to_owned(),
            n => format!("#{n}"),
        };
        let remote = conn
            .key
            .remote
            .map_or_else(|| common::no_peer().into(), |addr| addr.to_string());
        let detail = text::socket_detail(&protocol, &remote);
        let tag = crate::endpoints::remote(conn.key.remote);
        let tip = text::socket_tip(
            crate::strings::metadata(conn.app_name()),
            conn.app.pid,
            &detail,
            crate::strings::connections::status(conn.status()),
        );
        let tip = if let Some(tag) = tag {
            tag.tip(&tip)
        } else {
            tip
        };
        let latency = conn
            .tcp_rtt_us()
            .filter(|_| fresh && !self.connections.map.hide_rtt);
        let selected = conn.clone();
        let snapshot = std::sync::Arc::downgrade(&self.connections.map.data.table);
        row()
            .id(("map-socket", index))
            .w_full()
            .h(px(ROW))
            .gap(px(9.))
            .pl(px(13.))
            .pr(px(16.))
            .hover(move |style| style.bg(p.hover))
            .cursor_pointer()
            .child(self.process_icon(&conn.app, I::AppWindow, p.muted, 20.))
            .child(
                col()
                    .flex_1()
                    .min_w_0()
                    .child(
                        row()
                            .gap(px(5.))
                            .child(
                                div()
                                    .flex_1()
                                    .min_w_0()
                                    .text_size(px(13.))
                                    .font_weight(FontWeight::MEDIUM)
                                    .line_height(px(18.))
                                    .truncate()
                                    .child(crate::strings::metadata(conn.app_name()).to_owned()),
                            )
                            .when_some(tag, |row, tag| row.child(tag.badge(p, true)))
                            .when_some(latency, |row, us| {
                                row.child(
                                    label(text::latency(us), WorldInk::new(p.dark).rtt(us))
                                        .flex_shrink_0()
                                        .line_height(px(18.)),
                                )
                            }),
                    )
                    .child(label(detail, p.muted).line_height(px(16.)).truncate()),
            )
            .child(if let Some(bytes) = conn.bytes.filter(|_| fresh) {
                col()
                    .flex_shrink_0()
                    .items_end()
                    .child(
                        label(format!("↓ {}", rate(bytes.rx as f64)), p.down_text)
                            .line_height(px(17.)),
                    )
                    .child(
                        label(format!("↑ {}", rate(bytes.tx as f64)), p.up_text)
                            .line_height(px(17.)),
                    )
                    .into_any_element()
            } else {
                label(text::unknown_rate(), p.muted).into_any_element()
            })
            .tooltip(move |w, cx| LabelTip::new(tip.clone()).build(w, cx))
            .on_click(cx.listener(move |s, _, w, cx| {
                let same = snapshot.ptr_eq(&std::sync::Arc::downgrade(&s.connections.table));
                s.show_map(false, w, cx);
                let model = &mut s.connections;
                // In the next snapshot a PID alone is not a stable identity.
                let current = model.table.rows.iter().position(|c| {
                    c.key == selected.key
                        && (same || c.key.birth != 0 && c.app.path == selected.app.path)
                });
                if let Some(i) = current {
                    model.pick_socket(i);
                } else {
                    let mut old = selected.clone();
                    old.bytes = None;
                    old.rtt_us = None;
                    model.detail_scroll.set_offset(Point::default());
                    model.picked = Some(old);
                    model.stale = true;
                }
                s.refresh_live_icons(cx);
                cx.notify();
            }))
    }

    pub(super) fn region_popup(&self, p: Skin, cx: &mut Context<Self>) -> Option<AnyElement> {
        let m = &self.connections.map;
        let route = m.focused()?;
        let view = m.viewport.get();
        if view.is_empty() {
            return None;
        }
        let rect = m.popup_bounds(route);
        let pos = rect.origin - view.origin;
        let pinned = m.selected.is_some();
        let key = route.country.code;
        let table = m.data.clone();
        let fresh = m.current(self.connections.paused);
        let weak = cx.weak_entity();
        let list = uniform_list(
            SharedString::from(format!("map-connections-{key}")),
            route.members.len(),
            move |range, _, cx| {
                let Some(route) = table.route(key) else {
                    return Vec::new();
                };
                weak.update(cx, |s, cx| {
                    range
                        .filter_map(|i| {
                            let conn = table.table.rows.get(*route.members.get(i)?)?;
                            Some(s.region_socket(conn, i, p, fresh, cx))
                        })
                        .collect::<Vec<_>>()
                })
                .unwrap_or_default()
            },
        )
        .size_full()
        .track_scroll(&m.popup_scroll);
        let header = row()
            .h(px(HEADER))
            .flex_shrink_0()
            .gap(px(7.))
            .pl(px(12.))
            .pr(px(6.))
            .child(flag(route.country))
            .child(
                div()
                    .min_w_0()
                    .truncate()
                    .font_weight(FontWeight::SEMIBOLD)
                    .child(route.country.name().clone()),
            )
            .child(
                label(
                    crate::strings::connections::socket_count(route.sockets()),
                    p.muted,
                )
                .flex_shrink_0(),
            )
            .child(fill_space())
            .when_some(
                route.median_rtt_us.filter(|_| fresh && !m.hide_rtt),
                |header, us| {
                    header.child(
                        label(
                            format!("RTT {}", text::latency(us)),
                            WorldInk::new(p.dark).rtt(us),
                        )
                        .flex_shrink_0(),
                    )
                },
            )
            .child(
                p.glyph("pin-region", I::Pin, text::pin(), pinned)
                    .on_click(cx.listener(move |s, _, w, cx| {
                        let map = &mut s.connections.map;
                        map.selected = (!pinned).then_some(key);
                        map.hovered = pinned.then_some(key);
                        s.focus.focus(w, cx);
                        cx.notify();
                    })),
            )
            .child(
                p.glyph("close-region", I::X, common::close_detail(), false)
                    .on_click(cx.listener(|s, _, w, cx| {
                        s.connections.map.pin(None);
                        s.focus.focus(w, cx);
                        cx.notify();
                    })),
            );
        let panel = col()
            .continuous(10.)
            .id("region-popup")
            .relative()
            .size_full()
            .bg(p.raised)
            .border_1()
            .border_color(p.grip)
            .pb(px(5.))
            .occlude()
            .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
            .on_mouse_move(|_, _, cx| cx.stop_propagation())
            .child(header)
            .child(p.line())
            .child(
                div()
                    .relative()
                    .flex_1()
                    .min_h_0()
                    .mx(px(1.))
                    .child(list)
                    .child(p.scrollbar(&m.popup_scroll)),
            );
        let panel = if cx.reduce_motion() {
            panel.into_any_element()
        } else {
            panel
                .with_animation(
                    SharedString::from(format!("open-region-{key}")),
                    crate::motion::appear(),
                    |el, t| el.opacity(t).top(px(4. * (1. - t))),
                )
                .into_any_element()
        };
        Some(
            div()
                .absolute()
                .left(pos.x)
                .top(pos.y)
                .w(rect.size.width)
                .h(rect.size.height)
                .child(panel)
                .into_any_element(),
        )
    }
}

#[cfg(test)]
mod tests {
    use super::{HEADER, ROW, placement};
    use gpui::{bounds, point, px, size};
    #[test]
    fn popup_stays_in_the_map_and_leaves_its_marker_reachable() {
        for (w, h) in [(614., 269.), (1254., 608.)] {
            let view = bounds(point(px(13.), px(141.)), size(px(w), px(h)));
            for (x, y) in [(0., 0.), (0.5, 0.5), (0.98, 0.1), (1., 1.)] {
                let spot = view.origin + point(px(x * w), px(y * h));
                let rect = placement(view, spot, 800);
                assert!(rect.left() >= view.left() && rect.right() <= view.right());
                assert!(rect.top() >= view.top() && rect.bottom() <= view.bottom());
                assert!(rect.size.height >= px(HEADER + ROW));
                assert!(!rect.dilate(px(12.)).contains(&spot));
            }
        }
    }
}
