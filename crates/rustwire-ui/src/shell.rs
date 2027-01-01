use crate::strings::{common, shell as text};
use crate::{
    format::*,
    skin::*,
    state::{Desktop, Page},
    *,
};
use gpui_component::{ActiveTheme, Sizable, input::Input};
use gpui_kit_assets::IconName as I;

impl Desktop {
    fn title(&self, p: Skin, width: f32, cx: &mut Context<Self>) -> impl IntoElement {
        let search_width = (width * 0.38).clamp(228., 460.);
        let show_search = !matches!(self.page, Page::Settings | Page::Events | Page::Adapters);
        let field = if self.page == Page::Connections {
            &self.connection_search
        } else {
            &self.search
        };
        let edge = px(34.);
        // Center against the viewport, not the space left by window controls.
        let group = row()
            .absolute()
            .left_0()
            .top_0()
            .w(px(width))
            .h_full()
            .justify_center()
            .gap(px(14.))
            .child(
                row()
                    .h(edge)
                    .flex_shrink_0()
                    .gap(px(9.))
                    .child(img(self.brand.clone()).size(px(24.)).flex_shrink_0())
                    .child(
                        div()
                            .text_size(px(16.))
                            .line_height(px(22.))
                            .font_weight(FontWeight::SEMIBOLD)
                            .child("RustWire"),
                    ),
            )
            .when(show_search, |group| {
                // Input::h applies to multi-line inputs only. Set the actual
                // single-line editor height, including the whole click target.
                let input = Styled::h(Input::new(field).small(), edge - px(2.))
                    .px(px(10.))
                    .text_size(px(14.))
                    .cleanable(true)
                    .prefix(icon(I::Search, 16.).text_color(p.muted))
                    .when(width > 950., |i| {
                        i.suffix(label(crate::SHORTCUT_HINT_F, p.muted))
                    });
                group.child(
                    p.field(field, input, cx)
                        .w(px(search_width))
                        .h(edge)
                        .flex_shrink_0(),
                )
            });
        TitleBar::new()
            .pl_0()
            .bg(p.bg)
            .border_color(p.bg)
            .h(px(48.))
            .child(group)
            .child(fill_space())
            .child(
                p.glyph(
                    "topmost",
                    I::Pin,
                    if self.prefs.layout.topmost {
                        crate::topmost_tooltip(false)
                    } else {
                        crate::topmost_tooltip(true)
                    },
                    self.prefs.layout.topmost,
                )
                .when(cfg!(target_os = "macos"), |button| button.mr(px(8.)))
                .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
                .on_click(cx.listener(|s, _, w, cx| s.toggle_topmost(w, cx))),
            )
    }

    fn toolbar(&self, p: Skin, width: f32, side: bool, cx: &mut Context<Self>) -> Div {
        let reading = !matches!(
            self.page,
            Page::Settings | Page::Events | Page::Adapters | Page::Connections
        ) && self.current.is_some();
        #[cfg(target_os = "macos")]
        let show_follow = self.monitor.record.tracking()
            || self
                .current
                .as_ref()
                .is_some_and(|batch| self.filter.end < batch.bounds.1);
        #[cfg(windows)]
        let show_follow = true;
        let compact = width < 840. || (self.scope.is_some() && width < 1010.);
        row()
            .h(px(40.))
            .flex_shrink_0()
            .gap(px(5.))
            .when(!side, |bar| bar.child(self.navigation(p, 0., compact, cx)))
            .when(side, |bar| {
                bar.child(
                    div()
                        .text_size(px(17.))
                        .font_weight(FontWeight::SEMIBOLD)
                        .child(self.page_name(self.page)),
                )
            })
            .when_some(self.scope.as_ref().filter(|_| reading), |bar, e| {
                let name = self
                    .connection_scope
                    .map(|c| c.caption(&e.name, &self.filter))
                    .unwrap_or_else(|| e.name.clone());
                let title = text::clear_scope(&name);
                bar.child(p.sep()).child(
                    p.button("clear-scope", true)
                        .tooltip(move |w, cx| LabelTip::new(title.clone()).build(w, cx))
                        .when_some(self.row_icon(e), |button, image| {
                            button.child(img(image.clone()).size(px(16.)).flex_shrink_0())
                        })
                        .max_w(px((width
                            - if side {
                                530.
                            } else if compact {
                                if self.is_native() { 506. } else { 440. }
                            } else {
                                850.
                            })
                        .clamp(74., 400.)))
                        .on_click(cx.listener(|s, _, w, cx| s.drill(None, w, cx)))
                        .child(div().min_w_0().truncate().child(name))
                        .child(icon(I::X, 13.)),
                )
            })
            .child(fill_space())
            .when(reading && self.is_native() && show_follow, |bar| {
                let live = self.monitor.follow
                    && self.pinned.is_none()
                    && self.monitor.ok()
                    && !self.monitor.delayed;
                bar.child(
                    p.button("follow", live)
                        .child(dot(if live { p.teal } else { p.warning }))
                        .child(if live {
                            text::live()
                        } else if cfg!(target_os = "macos") && !self.monitor.ok() {
                            if self.monitor.follow {
                                text::waiting()
                            } else {
                                text::latest()
                            }
                        } else if !self.monitor.ok() {
                            text::disconnected()
                        } else if self.monitor.delayed {
                            text::retry()
                        } else {
                            text::latest()
                        })
                        .tooltip(|w, cx| LabelTip::new(text::follow_hint()).build(w, cx))
                        .on_click(cx.listener(move |s, _, _, cx| {
                            if live {
                                s.monitor.follow = false;
                                cx.notify()
                            } else {
                                s.preset(300, cx)
                            }
                        })),
                )
            })
            .when(reading && cfg!(target_os = "macos"), |bar| {
                #[cfg(target_os = "macos")]
                if let Some(crate::monitor::Origin::Observed(_, kind)) =
                    self.current.as_ref().map(|b| &b.origin)
                {
                    let hint = crate::strings::macos::source_hint(*kind);
                    return bar.child(
                        p.button("traffic-kind", false)
                            .child(crate::strings::macos::source(*kind))
                            .tooltip(move |w, cx| LabelTip::new(hint).build(w, cx))
                            .on_click(
                                cx.listener(|s, _, w, cx| s.change_page(Page::Settings, w, cx)),
                            ),
                    );
                }
                bar
            })
            .when(reading && (width > 800. || self.scope.is_none()), |bar| {
                bar.child(
                    p.glyph("panel", I::PanelRight, crate::tip_panel(), self.panel)
                        .on_click(cx.listener(|s, _, _, cx| s.toggle_panel(cx))),
                )
            })
            .when(side || width > 826., |bar| {
                bar.child(
                    p.glyph("navigation", I::PanelLeft, crate::tip_nav(), side)
                        .on_click(cx.listener(|s, _, w, cx| s.toggle_side(w, cx))),
                )
            })
            .when(
                self.monitor.tray.is_some() && (self.scope.is_none() || width > 714.),
                |s| {
                    s.child(
                        p.glyph("tray", I::ArrowDownToLine, text::minimize_tray(), false)
                            .on_click(cx.listener(|s, _, _, _| {
                                if let Some(tray) = &s.monitor.tray {
                                    tray.try_hide();
                                }
                            })),
                    )
                },
            )
            .child(
                p.glyph(
                    "appearance",
                    if p.dark { I::Sun } else { I::Moon },
                    text::toggle_theme(),
                    false,
                )
                .on_click(
                    cx.listener(move |s, _, w, cx| {
                        s.update_theme(if p.dark { 1 } else { 2 }, w, cx)
                    }),
                ),
            )
    }

    fn metrics(&mut self, p: Skin, width: f32, cx: &mut Context<Self>) -> Div {
        let v = &self.view;
        let mut strip = row().h(px(40.)).gap(px(6.)).flex_shrink_0();
        let cursor = self.hover.is_some() && self.drag.is_none();
        let reading = self.hover_sample();
        let live = self.is_native()
            && !self.monitor.delayed
            && self.monitor.follow
            && self.pinned.is_none()
            && self.scope.is_none()
            && self.filter.protocol.is_none()
            && self.filter.port.is_none();
        #[cfg(target_os = "macos")]
        let rates = self.current.as_ref().and_then(|batch| {
            let crate::monitor::Origin::Observed(_, kind) = &batch.origin else {
                return None;
            };
            self.monitor.record.latest.committed.as_ref()?.rates(*kind)
        });
        #[cfg(windows)]
        let rates = (self.monitor.status.rates_valid != Some(false)).then_some([
            self.monitor.status.totals.rx as f64,
            self.monitor.status.totals.tx as f64,
        ]);
        let live = live && {
            #[cfg(target_os = "macos")]
            {
                self.monitor.record.tracking()
            }
            #[cfg(windows)]
            {
                self.monitor.ok()
            }
        };
        let missing = self.preview.is_some() || (self.is_native() && v.covered == 0);
        for (idx, (title, ink, amount, active)) in [
            (common::download(), p.blue, v.rx, self.show_down),
            (common::upload(), p.teal, v.tx, self.show_up),
        ]
        .into_iter()
        .enumerate()
        {
            let current = if cursor {
                reading
                    .map(|p| rate(if idx == 0 { p.rx } else { p.tx }))
                    .unwrap_or_else(|| "—".into())
            } else if live {
                rates
                    .filter(|_| self.monitor.ok())
                    .map_or_else(|| "—".into(), |pair| rate(pair[idx]))
            } else if missing {
                "—".into()
            } else {
                size_label(amount)
            };
            let animate = !cx.reduce_motion()
                && self.drag.is_none()
                && !self.custom
                && !self.loading
                && !self.busy;
            let text_ink = if idx == 0 { p.down_text } else { p.up_text };
            strip = strip.child(
                p.button(("metric", idx), false)
                    .aria_label(format!("{title} {current}"))
                    .gap(px(5.))
                    .when(active, |s| s.bg(p.metric_tint(ink)).text_color(text_ink))
                    .when(!active, |s| s.text_color(p.muted).border_color(p.stroke))
                    .child(icon(if idx == 0 { I::ArrowDown } else { I::ArrowUp }, 14.))
                    .child(title)
                    .child(self.readouts[idx].element(current, animate))
                    .tooltip(move |w, cx| {
                        let summary = if missing {
                            text::no_observation().into()
                        } else {
                            text::bytes(count(amount))
                        };
                        LabelTip::new(text::toggle_curve(summary)).build(w, cx)
                    })
                    .on_click(cx.listener(move |s, _, _, cx| {
                        if idx == 0 {
                            s.show_down = !s.show_down;
                            if !s.show_down {
                                s.show_up = true
                            }
                        } else {
                            s.show_up = !s.show_up;
                            if !s.show_up {
                                s.show_down = true
                            }
                        }
                        s.refresh_probe(cx);
                        cx.notify()
                    })),
            );
        }
        strip
            .child(
                row()
                    .gap(px(9.))
                    .px(px(8.))
                    .child(label(common::range_total(), p.muted))
                    .child(
                        div()
                            .font_weight(FontWeight::SEMIBOLD)
                            .text_size(px(14.))
                            .child(if missing {
                                "—".into()
                            } else {
                                amount(v.rx as f64 + v.tx as f64)
                            }),
                    ),
            )
            .child(fill_space())
            .when(width > 990. && self.preview.is_none(), |s| {
                s.child(label(common::recorded(duration(v.covered)), p.muted).mr(px(12.)))
            })
            .when(width > 850., |s| s.child(p.sep()))
            .when(width <= 790., |s| {
                let (a, z) = self.range();
                s.child(
                    p.button("range-compact", false)
                        .text_color(p.muted)
                        .child(icon(I::CalendarDays, 15.))
                        .when(width > 695., |button| button.child(duration(z - a)))
                        .tooltip(move |w, cx| {
                            LabelTip::new(common::range(stamp(a), stamp(z))).build(w, cx)
                        })
                        .aria_label(crate::strings::chart::custom())
                        .on_click(cx.listener(|s, _, w, cx| s.begin_custom(w, cx))),
                )
            })
            .when(width > 790., |s| {
                let (a, z) = self.range();
                let range = if date(a) == date(z) {
                    common::range(stamp(a), wall_clock(z))
                } else {
                    common::range(date(a), date(z))
                };
                s.child(
                    p.button("range-top", false)
                        .text_color(p.muted)
                        .child(icon(I::CalendarDays, 15.))
                        .child(range)
                        .on_click(cx.listener(|s, _, w, cx| s.begin_custom(w, cx))),
                )
            })
    }

    fn status(&self, p: Skin, width: f32, cx: &mut Context<Self>) -> Div {
        let mut line = row()
            .h(px(30.))
            .px(px(6.))
            .flex_shrink_0()
            .gap(px(10.))
            .text_size(px(12.))
            .text_color(p.muted)
            .child(concat!("v", env!("CARGO_PKG_VERSION")))
            .child(p.sep());
        if self.loading {
            line = line.child(text::loading_library())
        } else if self.transfer.working() {
            line = line.child(text::processing_backup())
        } else if self.is_native() || matches!(self.page, Page::Adapters | Page::Connections) {
            let m = &self.monitor;
            let (health, ink) = if cfg!(target_os = "macos") && !m.available {
                #[cfg(target_os = "macos")]
                let observed =
                    self.is_native() && !matches!(self.page, Page::Connections | Page::Adapters);
                #[cfg(windows)]
                let observed = false;
                if observed {
                    (
                        self.observation_message(),
                        if m.ok() { p.teal } else { p.muted },
                    )
                } else if m.stopped {
                    (m.state(), p.muted)
                } else if self.page == Page::Connections {
                    self.connections.indicator(p)
                } else {
                    (
                        m.state(),
                        if m.fault.is_empty() {
                            p.teal
                        } else {
                            p.warning
                        },
                    )
                }
            } else {
                (m.state(), if m.ok() { p.teal } else { p.warning })
            };
            line = line.child(
                row()
                    .continuous(5.)
                    .hover_fill(p.hover)
                    .id("health-indicator")
                    .aria_label(text::health())
                    .tab_index(0)
                    .focus_visible(move |s| s.bg(p.soft))
                    .gap(px(7.))
                    .cursor_pointer()
                    .child(dot(ink))
                    .child(health)
                    .tooltip(|w, cx| LabelTip::new(text::health()).build(w, cx))
                    .on_click(cx.listener(|s, _, w, cx| s.show_health(w, cx))),
            );
            if m.delayed && self.is_native() {
                line = line.child(label(text::delayed(), p.warning));
            }
            if m.available {
                if !self.view.gaps.is_empty() && self.is_native() {
                    line = line.child(label(text::gaps(self.view.gaps.len()), p.warning));
                }
                if width > 840. {
                    line = line.child(p.sep()).child(text::uptime(duration(
                        (m.status.at - m.status.service_started).max(0),
                    )))
                }
                if width > 940. {
                    line = line.child(text::written(count(m.status.stored_rows as i64)))
                }
                if let Some(n) = m.status.unsaved.filter(|n| *n > 0) {
                    line = line.child(label(text::unsaved(n), p.warning));
                }
                if let Some(n) = m.status.pending.filter(|n| *n > 1) {
                    line = line.child(label(text::queued(n), p.warning));
                }
                if (m.status.lost > 0 || m.status.dropped > 0) && width > 755. {
                    line = line.child(label(
                        text::dropped(m.status.lost, m.status.dropped),
                        p.warning,
                    ));
                }
                if self.legacy_endpoint()
                    && (self.filter.hosts
                        || self.filter.host.is_some()
                        || self.filter.port.is_some())
                {
                    line = line.child(label(text::legacy_rx(), p.warning))
                }
            }
        } else if self.busy {
            line = line.child(text::querying())
        } else if let Some(b) = &self.current {
            line = line.child(common::history()).child(common::range(
                date(self.library.extent(b).0),
                date(b.bounds.1),
            ));
            if width > 920. && self.page != Page::Settings {
                line = line.child(p.sep()).child(if self.view.max_step == 0 {
                    common::no_selection_data().into()
                } else {
                    text::resolution(self.view.max_step)
                })
            }
            if self.page != Page::Settings
                && self.view.range != (self.filter.start, self.filter.end)
                && self.view.covered > 0
            {
                line = line.child(label(text::aligned(), p.warning));
            }
        } else {
            line = line.child(text::no_library())
        }
        line.child(fill_space())
            .when(!self.accent_note.is_empty(), |s| {
                s.child(label(self.accent_note.clone(), p.warning))
            })
            .when(width > 730., |s| {
                s.child(label(text::local_time(), p.muted)).child(p.sep())
            })
            .when(!self.cloud.connected(), |s| {
                s.child(icon(I::HardDrive, 14.)).child(text::local_only())
            })
            .when(self.cloud.connected(), |s| {
                s.child(self.device_switch(p, cx))
            })
    }

    pub fn toggle_panel(&mut self, cx: &mut Context<Self>) {
        self.panel = !self.panel;
        if !self.panel {
            self.selected = None
        }
        cx.notify();
    }
    pub fn update_theme(&mut self, mode: usize, w: &mut Window, cx: &mut Context<Self>) {
        self.prefs.theme = mode;
        self.apply_theme(w, cx);
        self.save(cx)
    }

    fn split_bar(&self, p: Skin, cx: &mut Context<Self>) -> impl IntoElement {
        row()
            .id("split")
            .h(px(13.))
            .flex_shrink_0()
            .justify_center()
            .cursor(CursorStyle::ResizeUpDown)
            .child(div().continuous(3.).bg(p.grip).w(px(40.)).h(px(3.)))
            .hover(move |s| s.bg(p.hover))
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(|s, e: &MouseDownEvent, _, cx| {
                    if e.click_count >= 2 {
                        s.prefs.layout.share = 570;
                        s.split_origin = None;
                        s.save(cx);
                    } else {
                        s.split_origin =
                            Some((e.position.y.into(), s.prefs.layout.chart_fraction()));
                    }
                    cx.notify();
                }),
            )
    }

    fn keyboard(&mut self, e: &KeyDownEvent, w: &mut Window, cx: &mut Context<Self>) {
        if self.nav_drag.is_some() || self.preview.is_some() {
            return;
        }
        if self.page == Page::Connections && self.focus.is_focused(w) {
            self.connection_key(&e.keystroke.key, w, cx);
            return;
        }
        if !self.focus.is_focused(w)
            || !matches!(self.page, Page::History | Page::Apps | Page::Hosts)
            || self.current.is_none()
            || self.custom
        {
            return;
        }
        match e.keystroke.key.as_str() {
            "left" | "right" => {
                let dir = if e.keystroke.key == "left" { -1 } else { 1 };
                self.move_point(dir * if e.keystroke.modifiers.shift { 10 } else { 1 }, cx)
            }
            "+" | "=" => self.zoom_step(0.5, cx),
            "-" => self.zoom_step(2., cx),
            "home" => self.move_point(0, cx),
            "0" => self.preset(0, cx),
            "end" => self.preset(300, cx),
            "up" | "down" if !self.view.rows.is_empty() => {
                let last = self.view.rows.len() - 1;
                let index = match self.selected {
                    None => 0,
                    Some(n) if e.keystroke.key == "up" => n.saturating_sub(1),
                    Some(n) => (n + 1).min(last),
                };
                self.select_row(Some(index), cx);
                self.scroll.scroll_to_item(index, ScrollStrategy::Nearest);
                cx.notify()
            }
            "enter" => {
                if let Some(row) = self.selected.and_then(|i| self.view.rows.get(i)) {
                    self.drill(Some(row.clone()), w, cx)
                }
            }
            _ => return,
        }
        cx.stop_propagation();
    }
}

impl Render for Desktop {
    fn render(&mut self, w: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        self.update_motion(w, cx);
        let motion = self.motion.frame;
        let p = Skin::new(cx.theme().is_dark());
        let width = f32::from(w.viewport_size().width);
        let height = f32::from(w.viewport_size().height);
        let rail = self.prefs.layout.sidebar(self.prefs.side, width);
        let side = rail > 0.;
        let work = width - 24. - rail;
        let shell = col()
            .flex_1()
            .min_w_0()
            .h_full()
            .overflow_hidden()
            .child(self.toolbar(p, work, side, cx));
        let mut main = col()
            .flex_1()
            .min_h_0()
            .w_full()
            .relative()
            .left(px(motion.page_x))
            .opacity(motion.opacity);
        #[cfg(target_os = "macos")]
        let stopped =
            self.monitor.stopped && matches!(self.page, Page::Adapters | Page::Connections);
        #[cfg(windows)]
        let stopped = false;
        if stopped {
            main = main.child(
                p.panel()
                    .mt(px(6.))
                    .flex()
                    .flex_col()
                    .gap(px(12.))
                    .flex_1()
                    .items_center()
                    .justify_center()
                    .child(common::monitor_off())
                    .child(
                        p.button("observe-settings", true)
                            .child(text::observation_settings())
                            .on_click(cx.listener(|desktop, _, window, cx| {
                                desktop.change_page(Page::Settings, window, cx)
                            })),
                    ),
            );
        } else if self.page == Page::Settings
            && self.cloud.open
            && matches!(self.transfer, crate::state::Transfer::Idle)
        {
            main = main.child(self.cloud_panel(p, cx));
        } else if self.page == Page::Settings {
            main = main.child(self.settings(p, work, cx));
        } else if self.page == Page::Events {
            main = main.child(self.event_page(p, work, cx));
        } else if self.page == Page::Connections {
            if self.connections.in_map() {
                self.prepare_map(w, p.dark, cx);
            }
            main = main.child(self.connections_page(p, work, cx));
        } else if self.page == Page::Adapters {
            main = main.child(self.adapters(p, work, cx));
        } else if self.current.is_some() {
            let room = height - 176.;
            let tall =
                (room * self.prefs.layout.chart_fraction()).clamp(164., (room - 138.).max(164.));
            let short = (room * 0.30).clamp(142., 232.);
            let graph_h = short + (tall - short) * motion.graph;
            main = main
                .child(self.metrics(p, work, cx))
                .child(self.graph(p, work, graph_h, cx))
                .child(self.split_bar(p, cx))
                .child(self.ranking(p, work, cx));
            if self.custom || motion.picker > 0. {
                let visible = motion.picker;
                // Fade out the old labels before revealing a second set of
                // dates at the same position, including during a reversal.
                let backdrop = (visible / 0.45).min(1.);
                let foreground = ((visible - 0.35) / 0.65).clamp(0., 1.);
                main = main.child(
                    col()
                        .absolute()
                        .inset_0()
                        .occlude()
                        .bg(p.bg.opacity(backdrop))
                        .child(
                            col()
                                .flex_1()
                                .min_h_0()
                                .mt(px((1. - visible) * 12.))
                                .mx(px((1. - visible) * if work > 800. { 14. } else { 3. }))
                                .opacity(foreground)
                                .child(self.calendar_page(p, work, height, cx)),
                        )
                        .when(!self.custom, |sheet| {
                            sheet.child(div().absolute().inset_0().occlude())
                        }),
                );
            }
        } else {
            main = main.child(
                row()
                    .flex_1()
                    .justify_center()
                    .child(text::loading_history()),
            )
        }
        col()
            .size_full()
            .overflow_hidden()
            .bg(p.bg)
            .text_color(p.fg)
            .font_family(if cfg!(target_os = "macos") {
                ".SystemUIFont"
            } else {
                "Segoe UI"
            })
            .text_size(px(13.))
            .font_features(tabular_numbers())
            .line_height(px(19.))
            .id("workspace")
            .key_context("RustWire")
            .on_action(cx.listener(|s, _: &crate::CloseWindow, w, _| {
                if !s.monitor.tray.as_ref().is_some_and(|tray| tray.try_hide()) {
                    w.remove_window()
                }
            }))
            .on_action(cx.listener(|_, _: &crate::MinimizeWindow, w, _| w.minimize_window()))
            .on_action(cx.listener(|_, _: &crate::ZoomWindow, w, _| w.zoom_window()))
            .on_drop(cx.listener(|s, paths: &ExternalPaths, w, cx| {
                if s.transfer.working() || s.loading {
                    return;
                }
                s.change_page(Page::Settings, w, cx);
                s.clear_job(cx);
                if let [source] = paths.paths() {
                    s.choose_data(source.clone(), w, cx);
                } else {
                    s.transfer = crate::state::Transfer::Problem(text::single_drop().into());
                    cx.notify();
                }
            }))
            .track_focus(&self.focus)
            .on_action(cx.listener(|s, _: &Find, w, cx| {
                if s.page == Page::Connections {
                    s.connection_search.update(cx, |v, cx| v.focus(w, cx));
                    cx.notify()
                } else if s.current.is_some() {
                    if matches!(s.page, Page::Adapters | Page::Settings | Page::Events) {
                        s.change_page(Page::History, w, cx)
                    }
                    s.search.update(cx, |v, cx| v.focus(w, cx));
                    cx.notify();
                }
            }))
            .on_action(cx.listener(|s, _: &Back, w, cx| s.back(w, cx)))
            .on_action(cx.listener(|s, _: &ShowEvents, w, cx| s.change_page(Page::Events, w, cx)))
            .on_action(
                cx.listener(|s, _: &Preferences, w, cx| s.change_page(Page::Settings, w, cx)),
            )
            .on_action(cx.listener(|s, _: &ShowApps, w, cx| s.change_page(Page::Apps, w, cx)))
            .on_action(cx.listener(|s, _: &ShowHosts, w, cx| s.change_page(Page::Hosts, w, cx)))
            .on_action(
                cx.listener(|s, _: &ShowConnections, w, cx| {
                    s.change_page(Page::Connections, w, cx)
                }),
            )
            .on_action(cx.listener(|s, _: &ShowHistory, w, cx| s.change_page(Page::History, w, cx)))
            .on_action(cx.listener(|s, _: &GroupConnections, w, cx| {
                if s.page == Page::Connections {
                    s.toggle_connection_groups(w, cx)
                }
            }))
            .on_action(cx.listener(|s, _: &TogglePanel, _, cx| s.toggle_panel(cx)))
            .on_action(cx.listener(|s, _: &ToggleNavigation, w, cx| s.toggle_side(w, cx)))
            .on_action(cx.listener(|s, _: &ToggleTopmost, w, cx| s.toggle_topmost(w, cx)))
            .on_action(
                cx.listener(|s, _: &ShowAdapters, w, cx| s.change_page(Page::Adapters, w, cx)),
            )
            .on_action(cx.listener(|s, _: &FocusGraph, w, cx| s.focus.focus(w, cx)))
            .on_action(cx.listener(|s, _: &LoadBackup, w, cx| s.choose(true, w, cx)))
            .on_key_down(cx.listener(|s, e, w, cx| s.keyboard(e, w, cx)))
            .on_mouse_move(cx.listener(|s, e: &MouseMoveEvent, w, cx| {
                // Keep tracking horizontally outside the 24 px overview strip.
                if s.nav_drag.is_some() {
                    if e.pressed_button == Some(MouseButton::Left) {
                        s.navigate_overview(e.position.x, cx);
                    } else {
                        s.finish_navigation(cx);
                    }
                    return;
                }
                s.resize_sidebar(e.position.x.into(), cx);
                if let Some((origin, start)) = s.split_origin {
                    let room = f32::from(w.viewport_size().height) - 176.;
                    s.prefs.layout.share = ((start + (f32::from(e.position.y) - origin) / room)
                        .clamp(0.22, 0.76)
                        * 1000.)
                        .round() as u16;
                    s.page = Page::History;
                    cx.notify();
                }
            }))
            .on_mouse_up(
                MouseButton::Left,
                cx.listener(|s, e: &MouseUpEvent, w, cx| {
                    s.navigate_overview(e.position.x, cx);
                    s.finish_resize(w, cx)
                }),
            )
            .on_mouse_up_out(
                MouseButton::Left,
                cx.listener(|s, e: &MouseUpEvent, w, cx| {
                    s.navigate_overview(e.position.x, cx);
                    s.finish_resize(w, cx)
                }),
            )
            .child(self.title(p, width, cx))
            .child(
                row()
                    .items_start()
                    .flex_1()
                    .min_h_0()
                    .px(px(12.))
                    .when(side, |s| s.child(self.sidebar(p, rail, cx)))
                    .child(shell.child(main)),
            )
            .child(self.status(p, width, cx).px(px(16.)))
            .when(self.cloud.menu, |root| root.child(self.device_menu(p, cx)))
    }
}
