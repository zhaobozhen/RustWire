use crate::strings::{chart as text, common};
mod curve;
use crate::{
    format::*,
    skin::*,
    state::{Desktop, Drag, Navigation},
};
pub(crate) use curve::Curve;
use gpui::{prelude::*, *};

use gpui_kit_assets::IconName as I;
use rustwire_glasswire::query::{Filter, Sample, View};
use std::sync::Arc;

fn time_ranges() -> [(i64, &'static str); 7] {
    [
        (300, text::five_minutes()),
        (3600, text::hour()),
        (86400, text::day()),
        (604800, text::week()),
        (2592000, text::thirty_days()),
        (0, common::all()),
        (-1, text::custom()),
    ]
}

pub(crate) fn scale(points: &[Sample], down: bool, up: bool) -> f64 {
    let peak = points.iter().fold(0f64, |m, p| {
        m.max(if down { p.rx } else { 0. })
            .max(if up { p.tx } else { 0. })
    });
    if peak == 0. {
        return 1.;
    }
    let unit = 10f64.powf(peak.log10().floor());
    let step = [1., 1.2, 1.5, 2., 2.5, 3., 4., 5., 6., 8., 10., 12.]
        .into_iter()
        .find(|f| unit * f >= peak * 1.03)
        .unwrap_or(12.);
    unit * step
}
fn relative_x(cursor: Pixels, area: Bounds<Pixels>) -> f32 {
    (f32::from(cursor - area.origin.x) / f32::from(area.size.width).max(1.)).clamp(0., 1.)
}
fn pos(t: i64, (a, z): (i64, i64)) -> f32 {
    ((t - a) as f64 / ((z - a).max(1) as f64)).clamp(0., 1.) as f32
}
fn instant(x: f32, (a, z): (i64, i64)) -> i64 {
    a + ((z - a) as f64 * f64::from(x)).floor() as i64
}
// Hit testing and drawing must agree even when five minutes occupy less
// than a pixel of the full history.
fn thumb(span: (i64, i64), extent: (i64, i64), width: f32) -> (f32, f32) {
    let right = pos(span.1, extent) * width;
    let left = (pos(span.0, extent) * width).min(right - 7.).max(0.);
    (left, right.max(left + 7.).min(width))
}

fn sample(points: &[Sample], t: i64) -> Option<Sample> {
    points.iter().find(|s| s.time <= t && t < s.end).copied()
}

/// Display only. Do not turn partially visible peaks into byte totals.
/// The whole-library overview cannot stand in for a constrained query.
fn preview_frame(filter: &Filter, cache: &View, overview: &[Sample]) -> View {
    let range = (filter.start, filter.end);
    let visible = |p: &Sample| p.time < p.end && p.time < range.1 && p.end > range.0;
    let mut frame = View {
        range,
        ..Default::default()
    };
    let scoped = filter.app.is_some()
        || filter.host.is_some()
        || filter.port.is_some()
        || filter.protocol.is_some();
    let (a, z) = cache.range;
    if range.0 >= z || range.1 <= a {
        if !scoped {
            frame
                .points
                .extend(overview.iter().copied().filter(visible));
        }
        return frame;
    }
    if !scoped && range.0 < a {
        frame.points.extend(
            overview
                .iter()
                .copied()
                .filter(|p| visible(p) && p.end <= a),
        );
    }
    frame
        .points
        .extend(cache.points.iter().copied().filter(visible));
    if !scoped && range.1 > z {
        frame.points.extend(
            overview
                .iter()
                .copied()
                .filter(|p| visible(p) && p.time >= z),
        );
    }
    frame.gaps.extend(
        cache
            .gaps
            .iter()
            .filter(|g| g.start < range.1 && g.end > range.0)
            .cloned(),
    );
    frame
}

fn point_caption(point: Option<Sample>, t: i64) -> String {
    let Some(v) = point.filter(|p| p.end - p.time > 1) else {
        return stamp(t);
    };
    if date(v.time) == date(v.end) {
        common::range(time(v.time, "%m-%d %H:%M:%S"), time(v.end, "%H:%M:%S"))
    } else {
        common::range(time(v.time, "%m-%d %H:%M"), time(v.end, "%m-%d %H:%M"))
    }
}

fn rect(w: &mut Window, b: Bounds<Pixels>, x: f32, y: f32, width: f32, height: f32, c: Hsla) {
    if width <= 0. || height <= 0. {
        return;
    }
    w.paint_quad(fill(
        bounds(b.origin + point(px(x), px(y)), size(px(width), px(height))),
        c,
    ))
}

impl Desktop {
    pub fn hover_sample(&self) -> Option<Sample> {
        let x = self.hover?;
        let plot = self.plot();
        let t = instant(x, plot.range).min(plot.range.1 - 1);
        sample(&plot.points, t)
    }
    pub(crate) fn graph_pointer(&mut self, x: f32, cx: &mut Context<Self>) {
        if self.nav_drag.is_some() || self.preview.is_some() {
            return;
        }
        if self.hover != Some(x) {
            self.hover = Some(x);
            self.refresh_probe(cx);
            cx.notify()
        }
    }
    fn finish_drag(&mut self, at: Pixels, cx: &mut Context<Self>) {
        let Some(drag) = self.drag.take() else { return };
        let x = relative_x(at, self.chart_rect.get());
        let (a, z) = drag.initial;
        let d = x - drag.x;
        self.hover = None;
        self.probe.clear();
        if drag.pan {
            self.pan(-f64::from(d), cx)
        } else if d.abs() * f32::from(self.chart_rect.get().size.width) > 4. {
            let first = instant(x.min(drag.x), (a, z));
            let last = instant(x.max(drag.x), (a, z));
            self.pin((first, last.max(first + 1)), cx)
        } else {
            let t = instant(x, (a, z)).min(z - 1);
            if let Some(s) = sample(&self.plot().points, t) {
                self.pin((s.time, s.end), cx)
            } else {
                self.pin((t, t + 1), cx)
            }
        }
        cx.notify();
    }

    fn graph_plot(
        &self,
        p: Skin,
        area_width: f32,
        height: f32,
        cx: &mut Context<Self>,
    ) -> impl IntoElement {
        let selection = self.pinned.as_ref().map(|_| self.range());
        let view = self.plot().clone();
        let span = view.range;
        let dt = (span.1 - span.0).max(1);
        let down = self.show_down;
        let up = self.show_up;
        let limit = scale(&view.points, down, up);
        let curve = Curve {
            range: span,
            ceiling: limit,
            smooth: !self.prefs.raw_curve,
        };
        let cursor = self.hover;
        let drag = self.drag;
        let vertical = if dt == 300 {
            if area_width > 796. { 10 } else { 5 }
        } else if dt == 3600 {
            if area_width > 980. { 12 } else { 6 }
        } else if dt <= 5 {
            dt.max(1) as usize
        } else if area_width > 950. {
            8
        } else if area_width > 640. {
            6
        } else {
            4
        };
        let horizontal = if height > 155. { 4 } else { 2 };
        let rect_cell = self.chart_rect.clone();
        let plot = canvas(
            |_, _, _| (),
            move |b, _, w, _| {
                rect_cell.set(b);
                let (width, height) = (f32::from(b.size.width), f32::from(b.size.height));
                for i in 0..=horizontal {
                    rect(
                        w,
                        b,
                        0.,
                        (height - 1.) * i as f32 / horizontal as f32,
                        width,
                        1.,
                        p.grid,
                    );
                }
                for i in 0..=vertical {
                    rect(
                        w,
                        b,
                        (width - 1.) * i as f32 / vertical as f32,
                        0.,
                        1.,
                        height,
                        p.grid_minor,
                    );
                }
                for gap in &view.gaps {
                    let x = pos(gap.start, span) * width;
                    let right = pos(gap.end, span) * width;
                    rect(w, b, x, 0., (right - x).max(2.), height, p.gap);
                }
                if down {
                    curve.paint(w, b, &view.points, p.blue, true)
                }
                if up {
                    curve.paint(w, b, &view.points, p.teal, false)
                }
                if let Some((lo, hi)) = selection {
                    let a = pos(lo, span) * width;
                    let z = pos(hi, span) * width;
                    rect(w, b, a, 0., (z - a).max(2.), height, p.selection);
                    rect(w, b, a, 0., 1., height, p.accent);
                    rect(w, b, z, 0., 1., height, p.accent);
                }
                if let Some(x) = cursor {
                    if let Some(d) = drag
                        && !d.pan
                    {
                        rect(
                            w,
                            b,
                            d.x.min(x) * width,
                            0.,
                            (x - d.x).abs() * width,
                            height,
                            p.selection,
                        );
                        rect(w, b, d.x * width, 0., 1., height, p.accent);
                    }
                    rect(w, b, x * width, 0., 1., height, p.accent);
                    if let Some(s) = sample(&view.points, instant(x, span).min(span.1 - 1)) {
                        for (enabled, value, color) in [(down, s.rx, p.blue), (up, s.tx, p.teal)] {
                            if enabled {
                                let y = (1. - (value / limit) as f32) * (height - 1.);
                                w.paint_quad(
                                    fill(
                                        bounds(
                                            b.origin + point(px(width * x - 3.), px(y - 3.)),
                                            size(px(6.), px(6.)),
                                        ),
                                        color,
                                    )
                                    .corner_radii(px(3.)),
                                );
                            }
                        }
                    }
                }
            },
        )
        .size_full();
        let mut y_labels = col().w(px(88.)).flex_shrink_0().relative().h_full();
        for i in 0..=horizontal {
            let value = limit * (1. - f64::from(i) / f64::from(horizontal));
            y_labels = y_labels.child(
                label(
                    if i == horizontal {
                        "0".into()
                    } else {
                        rate(value)
                    },
                    p.muted,
                )
                .text_size(px(11.))
                .absolute()
                .right(px(9.))
                .top(relative(i as f32 / horizontal as f32))
                .mt(px(-10.)),
            );
        }
        let mut x_labels = div()
            .h(px(22.))
            .ml(px(88.))
            .mr(px(20.))
            .relative()
            .flex_shrink_0();
        for i in 0..=vertical {
            let f = i as f32 / vertical as f32;
            let text = clock_label(span.0 + dt * i as i64 / vertical as i64, dt);
            x_labels = x_labels.child(
                label(text, p.muted)
                    .absolute()
                    .text_size(px(11.))
                    .top(px(1.))
                    .when(i == 0, |s| s.left_0())
                    .when(i == vertical, |s| s.right_0())
                    .when(i > 0 && i < vertical, |s| {
                        s.left(relative(f)).w(px(90.)).ml(px(-45.)).text_center()
                    }),
            );
        }

        let graph = div()
            .id("traffic-plot")
            .relative()
            .h_full()
            .flex_1()
            .min_w_0()
            .mr(px(20.))
            .cursor(if drag.is_some_and(|d| d.pan) {
                CursorStyle::ClosedHand
            } else {
                CursorStyle::Crosshair
            })
            .on_mouse_move(cx.listener(|s, e: &MouseMoveEvent, _, cx| {
                s.graph_pointer(relative_x(e.position.x, s.chart_rect.get()), cx)
            }))
            .on_hover(cx.listener(|s, over: &bool, _, cx| {
                if !*over && s.drag.is_none() {
                    s.hover = None;
                    s.probe.clear();
                    cx.notify()
                }
            }))
            .on_mouse_down(
                MouseButton::Right,
                cx.listener(|s, _, _, cx| s.preset(300, cx)),
            )
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(|s, e: &MouseDownEvent, w, cx| {
                    s.focus.focus(w, cx);
                    let x = relative_x(e.position.x, s.chart_rect.get());
                    if e.click_count >= 2 {
                        s.preset(0, cx);
                        return;
                    }
                    if s.busy || s.plot().range.1 <= s.plot().range.0 {
                        return;
                    }
                    s.probe.clear();
                    s.drag = Some(Drag {
                        x,
                        pan: e.modifiers.shift,
                        initial: s.plot().range,
                    });
                    s.hover = Some(x);
                    cx.notify()
                }),
            )
            .on_mouse_up(
                MouseButton::Left,
                cx.listener(|s, e: &MouseUpEvent, _, cx| s.finish_drag(e.position.x, cx)),
            )
            .on_mouse_up_out(
                MouseButton::Left,
                cx.listener(|s, e: &MouseUpEvent, _, cx| s.finish_drag(e.position.x, cx)),
            )
            .on_scroll(cx.listener(|s, e: &ScrollEvent, _, cx| {
                let d = e.delta.pixel_delta(px(20.));
                let x = relative_x(e.position.x, s.chart_rect.get());
                if e.modifiers.shift || d.x.abs() > d.y.abs() {
                    s.pan(if d.x + d.y > px(0.) { -0.2 } else { 0.2 }, cx)
                } else if d.y != px(0.) {
                    s.zoom(f64::from(x), if d.y > px(0.) { 0.66 } else { 1.5 }, cx)
                }
                cx.stop_propagation()
            }))
            .child(plot)
            .when(self.plot().covered == 0 && !self.busy, |s| {
                s.child(
                    row().absolute().inset_0().justify_center().child(
                        label(common::no_selection_data(), p.muted)
                            .bg(p.panel)
                            .px(px(10.)),
                    ),
                )
            })
            .when_some(cursor.filter(|_| height > 90. && drag.is_none()), |s, x| {
                let t = instant(x, span).min(span.1 - 1);
                let reading = sample(&self.plot().points, t);
                let gap = self
                    .plot()
                    .gaps
                    .iter()
                    .find(|gap| gap.start <= t && t < gap.end);
                let merged = reading.is_some_and(|s| s.intervals > 1);
                let combined = reading.is_some_and(|s| s.end - s.time > 1);
                let reserved = 100. + 19. * (u8::from(combined) + u8::from(gap.is_some())) as f32;
                let slots = ((height - reserved).max(0.) / 19.) as usize;
                let with_leaders = slots > 0 && !self.probe.rows.is_empty();
                let tip_width = if with_leaders || combined {
                    246_f32.min(area_width * 0.5 - 18.)
                } else {
                    178.
                };
                let mut tip = col()
                    .continuous(8.)
                    .absolute()
                    .top(px(5.))
                    .w(px(tip_width))
                    .px(px(10.))
                    .py(px(5.))
                    .border_1()
                    .border_color(p.stroke)
                    .bg(p.raised)
                    .when(x < 0.5, |s| s.left(relative(x)).ml(px(12.)))
                    .when(x >= 0.5, |s| s.right(relative(1. - x)).mr(px(12.)))
                    .child(label(point_caption(reading, t), p.muted));
                if let Some(v) = reading {
                    if combined {
                        tip = tip.child(
                            row()
                                .justify_between()
                                .child(label(common::recorded(duration(v.observed)), p.muted))
                                .child(label(
                                    if merged {
                                        text::average_peak()
                                    } else {
                                        text::bucket_average()
                                    },
                                    p.muted,
                                )),
                        );
                    }
                    for (ink, name, val, sum) in [
                        (p.blue, common::download(), v.rx, v.bytes_in),
                        (p.teal, common::upload(), v.tx, v.bytes_out),
                    ] {
                        let value = if merged {
                            format!("{} / {}", rate(sum as f64 / v.observed as f64), rate(val))
                        } else {
                            rate(val)
                        };
                        tip = tip.child(
                            row()
                                .gap(px(5.))
                                .child(dot(ink))
                                .child(label(name, p.fg))
                                .child(fill_space())
                                .child(label(value, p.fg)),
                        )
                    }
                } else {
                    tip = tip.child(label(common::no_records(), p.muted))
                }
                if let Some(gap) = gap {
                    tip = tip.child(label(
                        crate::strings::metadata(&gap.reason).to_owned(),
                        p.warning,
                    ));
                }
                if with_leaders {
                    let heading = if self.filter.app.is_some() {
                        text::top_hosts()
                    } else {
                        text::top_apps()
                    };
                    let measure = match (down, up) {
                        (true, false) => text::download_bytes(),
                        (false, true) => text::upload_bytes(),
                        _ => text::combined(),
                    };
                    tip = tip.child(
                        row()
                            .mt(px(4.))
                            .border_t_1()
                            .border_color(p.stroke)
                            .justify_between()
                            .child(label(heading, p.muted))
                            .child(label(measure, p.muted)),
                    );
                    let leaders = self.probe.rows.iter().take(slots);
                    let show_icons = leaders
                        .clone()
                        .any(|(entry, _)| self.row_icon(entry).is_some());
                    for (entry, bytes) in leaders {
                        tip = tip.child(
                            row()
                                .gap(px(6.))
                                .text_size(px(12.))
                                .when(show_icons, |line| {
                                    if let Some(image) = self.row_icon(entry) {
                                        line.child(img(image.clone()).size(px(14.)).flex_shrink_0())
                                    } else {
                                        line.child(icon(I::AppWindow, 14.).text_color(p.muted))
                                    }
                                })
                                .child(
                                    div()
                                        .flex_1()
                                        .min_w_0()
                                        .truncate()
                                        .child(crate::strings::metadata(&entry.name).to_owned()),
                                )
                                .child(div().flex_shrink_0().child(amount(*bytes))),
                        );
                    }
                }
                s.child(tip)
            });
        col()
            .flex_1()
            .min_h_0()
            .child(row().flex_1().min_h_0().child(y_labels).child(graph))
            .child(x_labels)
    }

    fn start_navigation(&mut self, e: &MouseDownEvent, cx: &mut Context<Self>) {
        use crate::state::NavigatorDrag;
        if e.click_count >= 2 {
            self.preset(0, cx);
            return;
        }
        let Some(b) = self.current.as_ref() else {
            return;
        };
        let area = self.overview_rect.get();
        let x = relative_x(e.position.x, area);
        let (a, z) = self.viewport();
        let extent = self.library.extent(b);
        let t = instant(x, extent);
        let w = f32::from(area.size.width);
        let (left, right) = thumb((a, z), extent, w);
        let x = x * w;
        let mode = if (left - x).abs() < 5. && right - left > 14. {
            NavigatorDrag::From(z)
        } else if (right - x).abs() < 5. && right - left > 14. {
            NavigatorDrag::To(a)
        } else {
            NavigatorDrag::Move {
                offset: if (left..=right).contains(&x) {
                    t - a
                } else {
                    (z - a) / 2
                },
                span: z - a,
            }
        };
        self.nav_drag = Some(Navigation {
            mode,
            cache: if self.busy && self.preview.is_none() {
                Arc::default()
            } else {
                self.plot().clone()
            },
            moved: false,
            reading: false,
        });
        self.navigate_overview(e.position.x, cx);
        cx.notify();
    }
    pub(crate) fn navigate_overview(&mut self, cursor: Pixels, cx: &mut Context<Self>) {
        use crate::state::NavigatorDrag;
        let Some(drag) = self.nav_drag.as_ref() else {
            return;
        };
        let Some(batch) = &self.current else { return };
        let extent = self.library.extent(batch);
        let x = relative_x(cursor, self.overview_rect.get());
        let t = instant(x, extent);
        let next = match drag.mode {
            NavigatorDrag::From(z) => (t.min(z - 1), z),
            NavigatorDrag::To(a) => (a, t.max(a + 1)),
            NavigatorDrag::Move { offset, span } => {
                let start = if x == 0. {
                    extent.0
                } else if x == 1. {
                    extent.1 - span
                } else {
                    t - offset
                };
                fit(start, span, extent)
            }
        };
        if next == self.viewport() {
            return;
        }
        self.pinned = None;
        self.filter.start = next.0;
        self.filter.end = next.1;
        self.preset = -1;
        self.monitor.follow = false;
        self.filter.page = 0;
        self.read_navigation(cx);
        self.preview_navigation(cx)
    }
    pub(crate) fn preview_navigation(&mut self, cx: &mut Context<Self>) {
        if let Some(drag) = &self.nav_drag {
            self.preview = Some(Arc::new(preview_frame(
                &self.filter,
                &drag.cache,
                &self.overview,
            )));
            cx.notify();
        }
    }
    fn navigator(&self, p: Skin, cx: &mut Context<Self>) -> impl IntoElement {
        let rect_cell = self.overview_rect.clone();
        let points: Arc<Vec<Sample>> = self.overview.clone();
        let span = self.viewport();
        let extent = self
            .current
            .as_ref()
            .map(|b| self.library.extent(b))
            .unwrap_or(span);
        let smooth = !self.prefs.raw_curve;
        let graph = canvas(
            |_, _, _| (),
            move |b, _, w, _| {
                rect_cell.set(b);
                let (width, height) = (f32::from(b.size.width), f32::from(b.size.height));
                let lim = scale(&points, true, true);
                let curve = Curve {
                    range: extent,
                    ceiling: lim,
                    smooth,
                };
                curve.paint(w, b, &points, p.blue, true);
                curve.paint(w, b, &points, p.teal, false);
                let (left, right) = thumb(span, extent, width);
                crate::surface::outline_selection(
                    w,
                    bounds(
                        b.origin + point(px(left), px(0.)),
                        size(px(right - left), px(height)),
                    ),
                    p.selection,
                    p.accent,
                );
            },
        )
        .size_full();
        div()
            .continuous(5.)
            .backed_by(p.panel)
            .id("overview")
            .flex_1()
            .min_w(px(24.))
            .h(px(24.))
            .mx(px(4.))
            .overflow_hidden()
            .bg(p.header)
            .cursor(if self.nav_drag.is_some() {
                CursorStyle::ClosedHand
            } else {
                CursorStyle::OpenHand
            })
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(|s, e: &MouseDownEvent, _, cx| s.start_navigation(e, cx)),
            )
            .child(graph)
    }
    pub fn graph(
        &self,
        p: Skin,
        width: f32,
        height: f32,
        cx: &mut Context<Self>,
    ) -> impl IntoElement {
        let mut tools = row()
            .h(px(37.))
            .px(px(12.))
            .gap(px(9.))
            .flex_shrink_0()
            .child(icon(I::Activity, 16.).text_color(p.accent))
            .child(div().font_weight(FontWeight::SEMIBOLD).child(text::rate()));
        if self.preview.is_some() {
            tools = tools.child(label(text::preview(), p.muted));
        } else if self.pinned.is_some() {
            let (a, b) = self.range();
            tools = tools
                .child(label(
                    if width < 770. {
                        duration(b - a)
                    } else if date(a) == date(b) {
                        common::range(stamp(a), wall_clock(b))
                    } else {
                        common::range(date(a), date(b))
                    },
                    p.accent,
                ))
                .child(
                    p.button("zoom-pin", true)
                        .child(text::zoom_selection())
                        .on_click(cx.listener(|s, _, _, cx| s.span(s.range(), true, cx))),
                )
                .child(
                    p.glyph("unpin", I::X, text::clear_selection(), false)
                        .on_click(cx.listener(|s, _, _, cx| s.unpin(cx))),
                );
        } else if let Some(x) = self.hover {
            let t = instant(x, self.plot().range).min(self.plot().range.1 - 1);
            let point = self.hover_sample();
            tools = tools.child(label(point_caption(point, t), p.muted));
            let origin = match point {
                None => common::no_records(),
                Some(v) if v.intervals > 1 => text::direction_peaks(),
                Some(v) if v.end - v.time > 1 => text::mean_rate(),
                Some(_) => text::instant_rate(),
            };
            tools = tools.child(label(origin, p.accent));
        } else if width > 812. {
            tools = tools.child(label(text::gesture_hint(), p.muted));
        }
        tools = tools
            .child(fill_space())
            .child(
                p.glyph("pan-prev", I::ChevronLeft, text::previous_range(), false)
                    .on_click(cx.listener(|s, _, _, cx| s.pan(-1., cx))),
            )
            .child(
                p.glyph("pan-next", I::ChevronRight, text::next_range(), false)
                    .on_click(cx.listener(|s, _, _, cx| s.pan(1., cx))),
            )
            .child(
                p.glyph("zoom-out", I::ZoomOut, text::zoom_out(), false)
                    .on_click(cx.listener(|s, _, _, cx| s.zoom_step(2., cx))),
            )
            .child(
                p.glyph("zoom-in", I::ZoomIn, text::zoom_in(), false)
                    .on_click(cx.listener(|s, _, _, cx| s.zoom_step(0.5, cx))),
            );
        let mut ranges = row()
            .flex_shrink_0()
            .h(px(38.))
            .px(px(9.))
            .pb(px(4.))
            .gap(px(1.));
        for (i, (seconds, label)) in time_ranges().into_iter().enumerate() {
            ranges = ranges.child(
                p.button(
                    ("range", i),
                    self.preset == seconds || seconds < 0 && self.custom,
                )
                .px(px(if width < 840. { 6. } else { 8. }))
                .h(px(26.))
                .text_size(px(12.))
                .child(label)
                .on_click(cx.listener(move |s, _, w, cx| {
                    if seconds < 0 {
                        s.begin_custom(w, cx)
                    } else {
                        s.preset(seconds, cx)
                    }
                })),
            );
        }
        let plot_height = height - 97.;
        p.panel()
            .flex()
            .flex_col()
            .flex_shrink_0()
            .h(px(height.max(142.)))
            .child(tools)
            .child(self.graph_plot(p, width - 108., plot_height, cx))
            .child(ranges.child(p.sep()).child(self.navigator(p, cx)))
    }
}

#[cfg(test)]
mod tests {
    use super::{Filter, Sample, View, instant, preview_frame, sample, scale, thumb};

    #[test]
    fn drag_uses_detail_inside_cache_and_never_leaks_unfiltered_traffic() {
        let bucket = |time, rx| Sample {
            time,
            end: time + 10,
            rx,
            observed: 10,
            intervals: 10,
            ..Default::default()
        };
        let overview = [
            bucket(0, 1.),
            bucket(10, 5.),
            bucket(20, 99.),
            bucket(30, 8.),
            bucket(40, 6.),
        ];
        let detail = View {
            range: (10, 30),
            points: vec![bucket(10, 3.)],
            ..Default::default()
        };
        let mut f = Filter {
            start: 5,
            end: 40,
            ..Default::default()
        };
        let frame = preview_frame(&f, &detail, &overview);
        assert_eq!(frame.range, (5, 40));
        assert_eq!(
            frame.points.iter().map(|p| p.rx).collect::<Vec<_>>(),
            [1., 3., 8.]
        );
        assert!(sample(&frame.points, 25).is_none());
        assert_eq!((frame.rx, frame.tx, frame.covered), (0, 0, 0));
        let narrow = Filter {
            start: 3,
            end: 7,
            ..f.clone()
        };
        let beside = View {
            range: (8, 20),
            ..Default::default()
        };
        assert_eq!(preview_frame(&narrow, &beside, &overview).points.len(), 1);
        f.app = Some(-4);
        let scoped = preview_frame(&f, &detail, &overview);
        assert_eq!(scoped.points.len(), 1);
        assert_eq!(scoped.points[0].rx, 3.);
        f.app = None;
        f.port = Some(443);
        assert!(
            preview_frame(&f, &View::default(), &overview)
                .points
                .is_empty()
        );
    }

    #[test]
    fn small_ranges_have_the_same_hit_area_as_the_visible_thumb() {
        assert_eq!(
            thumb((999_700, 1_000_000), (0, 1_000_000), 800.),
            (793., 800.)
        );
        assert_eq!(thumb((0, 300), (0, 1_000_000), 800.), (0., 7.));
    }
    #[test]
    fn hover_never_fills_gaps() {
        let a = Sample {
            time: 120,
            end: 150,
            rx: 400.,
            tx: 100.,
            ..Sample::default()
        };
        let b = Sample {
            time: 200,
            end: 230,
            ..a
        };
        assert!(sample(&[a, b], 150).is_none());
        assert_eq!(instant(0.25, (100, 200)), 125);
        assert!(scale(&[a, b], true, true) > 400.);
    }
}
