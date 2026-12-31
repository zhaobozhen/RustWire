//! Optional presentation of the already-filtered snapshot. All IP lookups,
//! daylight calculations and SVG rasterization run outside the draw loop.
mod data;
mod geo;
mod paint;
#[cfg(feature = "ui-qa")]
pub(crate) mod qa;

use super::{Connection, Connections};
use crate::{
    format::rate,
    skin::*,
    state::{Desktop, Page},
    strings::{common, connections as sockets, map as text},
};
use data::{Endpoint, Summary};
use geo::Location;
use gpui::{prelude::*, *};
use gpui_kit_assets::IconName as I;
use std::{
    cell::Cell,
    rc::Rc,
    sync::Arc,
    time::{Duration, Instant},
};

/// Keep the busiest routes legible. All mapped countries still have points,
/// counts, hover, selection and keyboard navigation.
const MAX_ARCS: usize = 32;

#[derive(Default)]
pub(crate) struct Map {
    pub shown: bool,
    input: Option<Vec<Endpoint>>,
    aggregate: Option<Task<()>>,
    data: Arc<Summary>,
    sample: i64,
    selected: Option<&'static str>,
    hovered: Option<&'static str>,
    picking: bool,
    manual: Option<Location>,
    zone: Option<Location>,
    world: Option<Arc<RenderImage>>,
    sky: Option<Arc<RenderImage>>,
    minute: Option<i64>,
    loading: Option<Task<()>>,
    failure: bool,
    viewport: Rc<Cell<Bounds<Pixels>>>,
    clock: Option<Instant>,
    tick: Option<Task<()>>,
    #[cfg(feature = "ui-qa")]
    pub(crate) preview: Option<(i64, f32)>,
}

impl Map {
    pub(super) fn collect<'a>(&mut self, entries: impl Iterator<Item = &'a Connection>) {
        self.aggregate = None;
        self.input = Some(entries.map(Endpoint::from).collect());
    }

    pub(super) fn invalidate_speed(&mut self) {
        self.sample = 0;
        self.aggregate = None;
        self.input = None;
    }

    #[cfg(target_os = "macos")]
    pub(super) fn release(&mut self, cx: &mut App) {
        for image in [self.world.take(), self.sky.take()].into_iter().flatten() {
            cx.drop_image(image, None);
        }
    }

    pub(super) fn clear(&mut self) {
        self.input = None;
        self.aggregate = None;
        self.selected = None;
        self.hovered = None;
        self.data = Arc::default();
        self.sample = 0;
    }

    pub(super) fn close(&mut self) {
        self.clear();
        self.shown = false;
        self.picking = false;
        self.failure = false;
        self.tick = None;
        self.loading = None;
    }

    fn focus(&self) -> Option<&'static str> {
        self.selected.or(self.hovered)
    }

    fn origin(&self) -> Option<Location> {
        self.manual.or(self.zone)
    }

    fn nearest(&self, at: Point<Pixels>) -> Option<&'static str> {
        let rect = self.viewport.get();
        self.data
            .routes
            .iter()
            .filter_map(|route| {
                let d = paint::project(rect, route.at) - at;
                let distance = f32::from(d.x).hypot(f32::from(d.y));
                (distance <= 13.).then_some((route.country.code, distance))
            })
            .min_by(|a, b| a.1.total_cmp(&b.1))
            .map(|v| v.0)
    }

    fn now(&self) -> i64 {
        #[cfg(feature = "ui-qa")]
        if let Some((utc, _)) = self.preview {
            return utc;
        }
        rustwire_core::now()
    }

    fn current(&self, paused: bool) -> bool {
        self.sample != 0 && (paused || (0..=2).contains(&(self.now() - self.sample)))
    }

    fn animate(&self, paused: bool, reduce_motion: bool) -> bool {
        !paused
            && !reduce_motion
            && !self.picking
            && self.current(false)
            && self.origin().is_some()
            && self.data.routes.iter().enumerate().any(|(i, r)| {
                let visible = self
                    .focus()
                    .map_or(i < MAX_ARCS, |code| code == r.country.code);
                visible && r.moving()
            })
    }

    fn progress(&self, paused: bool, reduced: bool) -> Option<f32> {
        if !self.animate(paused, reduced) {
            return None;
        }
        #[cfg(feature = "ui-qa")]
        if let Some((_, seconds)) = self.preview {
            return Some(seconds);
        }
        Some(self.clock?.elapsed().as_secs_f32())
    }

    fn rotate(&mut self, forward: bool) {
        let routes = &self.data.routes;
        let n = routes.len();
        if n == 0 {
            return;
        }
        let pos = routes
            .iter()
            .position(|v| Some(v.country.code) == self.selected);
        let idx = match (pos, forward) {
            (None, true) => 0,
            (None, false) => n - 1,
            (Some(i), true) => (i + 1) % n,
            (Some(i), false) => (i + n - 1) % n,
        };
        self.selected = Some(routes[idx].country.code);
    }
}

impl Connections {
    pub(crate) fn daylight_due(&self) -> bool {
        self.map.shown
            && self.map.loading.is_none()
            && !self.map.failure
            && self.map.minute != Some(self.map.now().div_euclid(60))
    }

    pub(crate) fn in_map(&self) -> bool {
        self.map.shown
    }
}

impl Desktop {
    pub(crate) fn show_map(&mut self, show: bool, w: &mut Window, cx: &mut Context<Self>) {
        let model = &mut self.connections;
        if show {
            model.cancel_lookup();
            model.picked = None;
            model.active_group = None;
            #[cfg(target_os = "macos")]
            {
                model.mac.show = false;
            }
            model.map.shown = true;
            model.map.clock = Some(Instant::now());
            model.filter();
        } else {
            model.map.close();
            model.filter();
            self.refresh_live_icons(cx);
        }
        self.focus.focus(w, cx);
        cx.notify();
    }

    pub(super) fn map_back(&mut self, w: &mut Window, cx: &mut Context<Self>) {
        let map = &mut self.connections.map;
        if map.picking {
            map.picking = false;
        } else if map.selected.take().is_none() {
            self.show_map(false, w, cx);
            return;
        }
        map.hovered = None;
        self.focus.focus(w, cx);
        cx.notify();
    }

    pub(super) fn map_key(&mut self, key: &str, cx: &mut Context<Self>) {
        let map = &mut self.connections.map;
        match key {
            "up" | "left" => map.rotate(false),
            "down" | "right" => map.rotate(true),
            "enter" => {
                map.selected = if map.selected.is_some() {
                    None
                } else {
                    map.hovered
                }
            }
            _ => return,
        }
        cx.notify();
    }

    pub(crate) fn prepare_map(&mut self, window: &Window, cx: &mut Context<Self>) {
        let model = &mut self.connections;
        let map = &mut model.map;
        let minute = map.now().div_euclid(60);
        if map.minute != Some(minute) && map.loading.is_none() && !map.failure {
            let renderer = cx.svg_renderer();
            let initial = map.world.is_none();
            let assets = cx.background_spawn(async move {
                let coast = initial
                    .then(|| {
                        renderer
                            .render_single_frame(include_bytes!("map/world.svg"), 1.)
                            .ok()
                    })
                    .flatten();
                let zone = geo::system_origin();
                let sky = geo::daylight(minute * 60);
                (coast, zone, sky)
            });
            map.loading = Some(cx.spawn(async move |this, cx| {
                let (coast, zone, sky) = assets.await;
                let _ = this.update(cx, |s, cx| {
                    let map = &mut s.connections.map;
                    if !map.shown {
                        return;
                    }
                    map.loading = None;
                    if initial {
                        map.failure = coast.is_none();
                        map.world = coast;
                    }
                    map.zone = zone;
                    map.minute = Some(minute);
                    if let Some(old) = map.sky.replace(sky) {
                        cx.drop_image(old, None);
                    }
                    cx.notify();
                });
            }));
        }
        if let Some(input) = map.input.take() {
            let sample = model.updated;
            #[cfg(feature = "ui-qa")]
            let sample = map.preview.map_or(sample, |(utc, _)| utc);
            let task = cx.background_spawn(async move { Summary::aggregate(input) });
            map.aggregate = Some(cx.spawn(async move |this, cx| {
                let summary = task.await;
                let _ = this.update(cx, |s, cx| {
                    let map = &mut s.connections.map;
                    if !map.shown {
                        return;
                    }
                    map.aggregate = None;
                    map.sample = sample;
                    map.selected = map.selected.filter(|code| summary.route(code).is_some());
                    map.hovered = map.hovered.filter(|code| summary.route(code).is_some());
                    map.data = Arc::new(summary);
                    cx.notify();
                });
            }));
        }
        // Limit animation to about 30 Hz. Live refresh and daylight remain
        // independent. An inactive page or a static map owns no frame loop.
        if map.tick.is_none()
            && window.is_visible()
            && map.animate(model.paused, cx.reduce_motion())
        {
            map.tick = Some(cx.spawn_in(window, async move |this, cx| {
                loop {
                    cx.background_executor()
                        .timer(Duration::from_millis(33))
                        .await;
                    let keep = this.update_in(cx, |s, w, cx| {
                        let c = &s.connections;
                        let keep = s.page == Page::Connections
                            && c.in_map()
                            && w.is_visible()
                            && c.map.animate(c.paused, cx.reduce_motion());
                        if !keep {
                            s.connections.map.tick = None;
                        }
                        if s.page == Page::Connections && s.connections.in_map() {
                            cx.notify();
                        }
                        keep
                    });
                    if !matches!(keep, Ok(true)) {
                        break;
                    }
                }
            }));
        }
    }

    pub(super) fn map_page(
        &self,
        p: Skin,
        width: f32,
        toolbar: Div,
        cx: &mut Context<Self>,
    ) -> ContinuousBox {
        let model = &self.connections;
        let map = &model.map;
        let data = &map.data;
        let scene = paint::Scene {
            land: map.world.clone(),
            sky: map.sky.clone(),
            origin: map.origin(),
            data: data.clone(),
            focus: map.focus(),
            motion: map.progress(model.paused, cx.reduce_motion()),
            current: map.current(model.paused),
        };
        let viewport = map.viewport.clone();
        let chart = canvas(
            |_, _, _| (),
            move |bounds, _, w, cx| {
                viewport.set(bounds);
                scene.draw(bounds, w, cx);
            },
        )
        .size_full();

        let message = if let Some(fault) = model.fault {
            Some(fault)
        } else if map.failure {
            Some(text::FAILED)
        } else if map.world.is_none()
            || model.updated == 0
            || (data.total() == 0 && map.aggregate.is_some())
        {
            Some(text::LOADING)
        } else if map.picking {
            Some(text::PICK)
        } else if map.origin().is_none() {
            Some(text::NO_ORIGIN)
        } else if data.total() == 0 {
            Some(sockets::EMPTY)
        } else if data.mapped == 0 {
            Some(text::NO_PUBLIC)
        } else {
            None
        };
        let plot = div()
            .id("world-map")
            .relative()
            .overflow_hidden()
            .flex_1()
            .min_h_0()
            .w_full()
            .bg(WorldInk::night())
            .cursor(if map.picking {
                CursorStyle::Crosshair
            } else if map.hovered.is_some() {
                CursorStyle::PointingHand
            } else {
                CursorStyle::Arrow
            })
            .on_mouse_move(cx.listener(|s, e: &MouseMoveEvent, _, cx| {
                let m = &mut s.connections.map;
                let code = m.nearest(e.position);
                if m.hovered != code {
                    m.hovered = code;
                    cx.notify();
                }
            }))
            .on_hover(cx.listener(|s, over: &bool, _, cx| {
                if !over && s.connections.map.hovered.take().is_some() {
                    cx.notify();
                }
            }))
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(|s, e: &MouseDownEvent, w, cx| {
                    let m = &mut s.connections.map;
                    if m.picking {
                        if let Some(point) = paint::unproject(m.viewport.get(), e.position) {
                            m.manual = Some(point);
                            m.picking = false;
                        }
                    } else {
                        let hit = m.nearest(e.position);
                        m.selected = hit.filter(|v| Some(*v) != m.selected);
                    }
                    s.focus.focus(w, cx);
                    cx.notify();
                }),
            )
            .child(chart)
            .when_some(message, |layer, message| {
                layer.child(
                    row()
                        .absolute()
                        .bottom(px(14.))
                        .w_full()
                        .justify_center()
                        .child(
                            label(message, WorldInk::label())
                                .continuous(7.)
                                .px(px(11.))
                                .py(px(6.))
                                .bg(WorldInk::night().opacity(0.92)),
                        ),
                )
            });

        let mut bar = row().px(px(13.)).gap(px(8.)).h(px(39.)).flex_shrink_0();
        if let Some(route) = map.focus().and_then(|code| data.route(code)) {
            bar = bar.child(
                label(
                    text::country_title(&route.country.name, route.sockets),
                    p.fg,
                )
                .font_weight(FontWeight::SEMIBOLD)
                .max_w(px(155.))
                .truncate(),
            );
            if route.measured == 0 || !map.current(model.paused) {
                bar = bar.child(label(text::UNKNOWN_RATE, p.muted));
            } else {
                bar = bar
                    .child(label(format!("↓ {}", rate(route.rx as f64)), p.down_text))
                    .child(label(format!("↑ {}", rate(route.tx as f64)), p.up_text));
                if route.measured < route.sockets {
                    bar = bar.child(label(text::PARTIAL, p.muted));
                }
            }
        } else {
            let skipped = text::skipped(data.lan, data.loopback, data.missing, data.other);
            bar = bar
                .child(
                    row()
                        .id("arc-key")
                        .gap(px(5.))
                        .child(icon(I::ArrowDown, 14.).text_color(p.down_text))
                        .child(label(common::DOWNLOAD, p.down_text))
                        .child(icon(I::ArrowUp, 14.).text_color(p.up_text).ml(px(5.)))
                        .child(label(common::UPLOAD, p.up_text))
                        .tooltip(|w, cx| LabelTip::new(text::HINT).build(w, cx)),
                )
                .child(p.sep())
                .child(
                    label(
                        text::counts(data.routes.len(), data.mapped, data.total()),
                        p.muted,
                    )
                    .id("mapped-count")
                    .tooltip(move |w, cx| LabelTip::new(skipped.clone()).build(w, cx)),
                );
        }
        bar = bar.child(fill_space());
        if model.paused {
            bar = bar.child(label(sockets::PAUSED, p.muted));
        } else if !map.current(false) && data.mapped > 0 {
            bar = bar.child(label(text::STALE, p.warning));
        }
        if width > 905. {
            bar = bar.child(
                row()
                    .id("map-data-source")
                    .gap(px(6.))
                    .child(icon(I::Sun, 14.).text_color(p.muted))
                    .child(label(text::DAY_NIGHT, p.muted))
                    .child(p.sep())
                    .child(label(text::ESTIMATE, p.muted))
                    .child(label(crate::strings::hosts::PROVIDER, p.muted))
                    .tooltip(|w, cx| LabelTip::new(text::LAYERS).build(w, cx)),
            );
        }
        if width > 1030. && map.origin().is_some() {
            bar = bar.child(p.sep()).child(label(
                if map.manual.is_some() {
                    text::LOCAL_MANUAL
                } else {
                    text::LOCAL_ZONE
                },
                p.muted,
            ));
        }
        if map.manual.is_some() && map.zone.is_some() {
            bar = bar.child(p.glyph("map-reset", I::Undo, text::RESET, false).on_click(
                cx.listener(|s, _, w, cx| {
                    let map = &mut s.connections.map;
                    map.manual = None;
                    map.picking = false;
                    s.focus.focus(w, cx);
                    cx.notify();
                }),
            ));
        }
        bar = bar.child(
            p.button("map-position", map.picking)
                .child(if map.picking {
                    common::CANCEL
                } else {
                    text::ORIGIN
                })
                .tooltip(|w, cx| LabelTip::new(text::ORIGIN_HINT).build(w, cx))
                .on_click(cx.listener(|s, _, w, cx| {
                    let map = &mut s.connections.map;
                    map.picking = !map.picking;
                    map.selected = None;
                    s.focus.focus(w, cx);
                    cx.notify();
                })),
        );
        p.panel()
            .flex()
            .flex_col()
            .flex_1()
            .min_h_0()
            .mt(px(6.))
            .child(toolbar)
            .child(plot)
            .child(bar)
    }
}
