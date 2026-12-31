use crate::{
    format::*,
    skin::*,
    state::{Desktop, Page},
    *,
};
use gpui_component::{ActiveTheme, Sizable, input::Input, tooltip::Tooltip};
use gpui_kit_assets::IconName as I;

impl Desktop {
    fn title(&self, p: Skin, width: f32, cx: &mut Context<Self>) -> impl IntoElement {
        let search_width = (width * 0.38).clamp(228., 460.);
        // The native traffic lights already reserve 80 points to our left.
        let leading = if cfg!(target_os = "macos") { 80. } else { 10. };
        TitleBar::new()
            .bg(p.bg)
            .border_color(p.bg)
            .h(px(44.))
            .child(
                row()
                    .gap(px(9.))
                    .pl(px(5.))
                    .w(px(((width - search_width) * 0.5 - leading).max(110.)))
                    .child(img(self.brand.clone()).size(px(23.)).flex_shrink_0())
                    .child(
                        div()
                            .text_size(px(14.))
                            .font_weight(FontWeight::SEMIBOLD)
                            .child("RustWire"),
                    ),
            )
            .when(
                !matches!(self.page, Page::Settings | Page::Events | Page::Adapters),
                |bar| {
                    bar.child(
                        div().w(px(search_width)).child(
                            Input::new(if self.page == Page::Connections {
                                &self.connection_search
                            } else {
                                &self.search
                            })
                            .small()
                            .h(px(31.))
                            .cleanable(true)
                            .prefix(icon(I::Search, 15.).text_color(p.muted))
                            .when(width > 950., |i| {
                                i.suffix(
                                    label(crate::SHORTCUT_HINT_F, p.muted)
                                        .px(px(4.))
                                        .rounded(px(3.))
                                        .border_1()
                                        .border_color(p.stroke),
                                )
                            }),
                        ),
                    )
                },
            )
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
                .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
                .on_click(cx.listener(|s, _, w, cx| s.toggle_topmost(w, cx))),
            )
    }

    fn toolbar(&self, p: Skin, width: f32, side: bool, cx: &mut Context<Self>) -> Div {
        let reading = !matches!(
            self.page,
            Page::Settings | Page::Events | Page::Adapters | Page::Connections
        ) && self.current.is_some();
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
                let title = format!("{name} · 取消筛选");
                bar.child(p.sep()).child(
                    p.button("clear-scope", true)
                        .tooltip(move |w, cx| Tooltip::new(title.clone()).build(w, cx))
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
            .when(reading && self.is_native(), |bar| {
                let live = self.monitor.follow
                    && self.pinned.is_none()
                    && self.monitor.ok()
                    && !self.monitor.delayed;
                bar.child(
                    p.button("follow", live)
                        .child(sq(if live { p.teal } else { p.warning }))
                        .child(if live {
                            "实时"
                        } else if cfg!(target_os = "macos") && !self.monitor.ok() {
                            "已暂停"
                        } else if !self.monitor.ok() {
                            "断开"
                        } else if self.monitor.delayed {
                            "重试"
                        } else {
                            "回到最新"
                        })
                        .tooltip(|w, cx| {
                            Tooltip::new("暂停跟随 / 回到最新，后台采集不受影响").build(w, cx)
                        })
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
            .when(reading, |bar| {
                bar.child(
                    p.button("source", false)
                        .child(icon(I::Database, 15.))
                        .when(compact, |b| b.w(px(32.)).px_0())
                        .when(!compact, |b| {
                            b.child(
                                self.current
                                    .as_ref()
                                    .map_or("数据来源", |batch| batch.origin.label()),
                            )
                        })
                        .tooltip(|w, cx| {
                            Tooltip::new(if cfg!(target_os = "macos") {
                                "选择本机记录或导入批次"
                            } else {
                                "切换本机监控和导入历史"
                            })
                            .build(w, cx)
                        })
                        .on_click(cx.listener(|s, _, w, cx| s.switch_source(w, cx))),
                )
            })
            .when(reading && (width > 800. || self.scope.is_none()), |bar| {
                bar.child(
                    p.glyph("panel", I::PanelRight, crate::TIP_PANEL, self.panel)
                        .on_click(cx.listener(|s, _, _, cx| s.toggle_panel(cx))),
                )
            })
            .when(side || width > 826., |bar| {
                bar.child(
                    p.glyph("navigation", I::PanelLeft, crate::TIP_NAV, side)
                        .on_click(cx.listener(|s, _, w, cx| s.toggle_side(w, cx))),
                )
            })
            .when(
                self.monitor.tray.is_some() && (self.scope.is_none() || width > 714.),
                |s| {
                    s.child(
                        p.glyph("tray", I::ArrowDownToLine, "收起到系统托盘", false)
                            .on_click(cx.listener(|s, _, _, _| {
                                if let Some(tray) = &s.monitor.tray {
                                    tray.hide()
                                }
                            })),
                    )
                },
            )
            .child(
                p.glyph(
                    "appearance",
                    if p.dark { I::Sun } else { I::Moon },
                    "切换浅色与深色",
                    false,
                )
                .on_click(
                    cx.listener(move |s, _, w, cx| {
                        s.update_theme(if p.dark { 1 } else { 2 }, w, cx)
                    }),
                ),
            )
            .when(reading, |bar| {
                bar.child(p.sep()).child(
                    p.secondary("open-import")
                        .child(icon(I::FolderOpen, 16.))
                        .when(!compact, |s| s.child("导入"))
                        .tooltip(|w, cx| Tooltip::new(crate::TIP_IMPORT).build(w, cx))
                        .on_click(cx.listener(|s, _, w, cx| s.choose(true, w, cx))),
                )
            })
    }

    fn metrics(&self, p: Skin, width: f32, cx: &mut Context<Self>) -> Div {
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
        let rates = Some([
            self.monitor.status.totals.rx as f64,
            self.monitor.status.totals.tx as f64,
        ]);
        let live = live && {
            #[cfg(target_os = "macos")]
            {
                self.monitor.record.active()
            }
            #[cfg(windows)]
            {
                self.monitor.ok()
            }
        };
        let missing = self.is_native() && v.covered == 0;
        for (idx, (title, ink, amount, active)) in [
            ("下载", p.blue, v.rx, self.show_down),
            ("上传", p.teal, v.tx, self.show_up),
        ]
        .into_iter()
        .enumerate()
        {
            let text_ink = if idx == 0 { p.down_text } else { p.up_text };
            strip = strip.child(
                p.button(("metric", idx), false)
                    .gap(px(5.))
                    .when(active, |s| s.bg(p.metric_tint(ink)).text_color(text_ink))
                    .when(!active, |s| s.text_color(p.muted).border_color(p.stroke))
                    .child(icon(if idx == 0 { I::ArrowDown } else { I::ArrowUp }, 14.))
                    .child(title)
                    .child(
                        div()
                            .w(px(84.))
                            .text_right()
                            .text_size(px(14.))
                            .font_weight(FontWeight::SEMIBOLD)
                            .child(if cursor {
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
                            }),
                    )
                    .tooltip(move |w, cx| {
                        let summary = if missing {
                            "暂无观测数据".into()
                        } else {
                            format!("{} 字节", count(amount))
                        };
                        Tooltip::new(format!("{summary} · 点击切换曲线")).build(w, cx)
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
                    .child(label("区间合计", p.muted))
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
            .when(width > 990., |s| {
                s.child(label(format!("有记录 {}", duration(v.covered)), p.muted).mr(px(12.)))
            })
            .when(width > 850., |s| s.child(p.sep()))
            .when(width > 790., |s| {
                let (a, z) = self.range();
                let range = if date(a) == date(z) {
                    format!("{} 至 {}", stamp(a), wall_clock(z))
                } else {
                    format!("{} 至 {}", date(a), date(z))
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
            line = line.child("正在读取历史库…")
        } else if self.transfer.working() {
            line = line.child("正在处理备份…")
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
                    .id("health-indicator")
                    .gap(px(7.))
                    .cursor_pointer()
                    .rounded(px(4.))
                    .hover(move |s| s.bg(p.hover))
                    .child(sq(ink))
                    .child(health)
                    .tooltip(|w, cx| Tooltip::new("查看本机监控诊断").build(w, cx))
                    .on_click(cx.listener(|s, _, w, cx| s.show_health(w, cx))),
            );
            if m.delayed && self.is_native() {
                line = line.child(label("刷新受阻 · 保留上次结果", p.warning));
            }
            if !self.view.gaps.is_empty()
                && self.is_native()
                && (m.available
                    || width >= 820.
                        && matches!(self.page, Page::History | Page::Apps | Page::Hosts))
            {
                line = line.child(label(
                    format!("当前缺测 {} 段", self.view.gaps.len()),
                    p.warning,
                ));
            }
            if m.available {
                if width > 840. {
                    line = line.child(p.sep()).child(format!(
                        "运行 {}",
                        duration((m.status.at - m.status.service_started).max(0))
                    ))
                }
                if width > 940. {
                    line = line.child(format!("写入 {}", count(m.status.stored_rows as i64)))
                }
                if let Some(n) = m.status.unsaved.filter(|n| *n > 0) {
                    line = line.child(label(format!("未写入 {n} 批"), p.warning));
                }
                if let Some(n) = m.status.pending.filter(|n| *n > 1) {
                    line = line.child(label(format!("待写 {n} 批"), p.warning));
                }
                if (m.status.lost > 0 || m.status.dropped > 0) && width > 755. {
                    line = line.child(label(
                        format!(
                            "服务累计丢失 {} 事件 / {} 批",
                            m.status.lost, m.status.dropped
                        ),
                        p.warning,
                    ));
                }
                if self.legacy_endpoint()
                    && (self.filter.hosts
                        || self.filter.host.is_some()
                        || self.filter.port.is_some())
                {
                    line = line.child(label("旧版 TCP 接收未归因", p.warning))
                }
            }
        } else if self.busy {
            line = line.child("正在查询…")
        } else if let Some(b) = &self.current {
            line = line.child("GlassWire").child(format!(
                "{} 至 {}",
                date(b.bounds.0),
                date(b.bounds.1)
            ));
            if width > 920. && self.page != Page::Settings {
                line = line.child(p.sep()).child(if self.view.max_step == 0 {
                    "所选区间无记录".into()
                } else {
                    format!("最粗粒度 {} 秒", self.view.max_step)
                })
            }
            if self.page != Page::Settings
                && self.view.range != (self.filter.start, self.filter.end)
                && self.view.covered > 0
            {
                line = line.child(label("已对齐到原始时间桶", p.warning));
            }
        } else {
            line = line.child("未载入历史库")
        }
        line.child(fill_space())
            .when(!self.accent_note.is_empty(), |s| {
                s.child(label(self.accent_note.clone(), p.warning))
            })
            .when(width > 730., |s| {
                s.child(label("本地时间", p.muted)).child(p.sep())
            })
            .child(icon(I::HardDrive, 14.))
            .child("仅本机")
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
            .child(div().rounded_full().bg(p.grip).w(px(40.)).h(px(3.)))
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
        let p = Skin::new(cx.theme().is_dark());
        let width = f32::from(w.viewport_size().width);
        let height = f32::from(w.viewport_size().height);
        let rail = self.prefs.layout.sidebar(self.prefs.side, width);
        let side = rail > 0.;
        let work = width - 24. - rail;
        let mut main = col()
            .flex_1()
            .min_w_0()
            .h_full()
            .overflow_hidden()
            .child(self.toolbar(p, work, side, cx));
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
                    .child("实时观测已停止")
                    .child(
                        p.button("observe-settings", true)
                            .child("打开观测设置")
                            .on_click(cx.listener(|desktop, _, window, cx| {
                                desktop.change_page(Page::Settings, window, cx)
                            })),
                    ),
            );
        } else if self.page == Page::Settings {
            main = main.child(self.settings(p, work, cx));
        } else if self.page == Page::Events {
            main = main.child(self.event_page(p, work, cx));
        } else if self.page == Page::Connections {
            main = main.child(self.connections_page(p, work, cx));
        } else if self.page == Page::Adapters {
            main = main.child(self.adapters(p, work, cx));
        } else if self.custom && self.current.is_some() {
            main = main.child(self.calendar_page(p, work, height, cx));
        } else if self.current.is_some() {
            let room = height - 172.;
            let graph_h = if self.page == Page::History {
                (room * self.prefs.layout.chart_fraction()).clamp(164., (room - 138.).max(164.))
            } else {
                (room * 0.30).clamp(142., 232.)
            };
            main = main
                .child(self.metrics(p, work, cx))
                .child(self.graph(p, work, graph_h, cx))
                .child(self.split_bar(p, cx))
                .child(self.ranking(p, work, cx));
        } else {
            main = main.child(row().flex_1().justify_center().child("正在读取本机历史…"))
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
            .on_action(cx.listener(|_, _: &crate::CloseWindow, w, _| w.remove_window()))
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
                    s.transfer = crate::state::Transfer::Problem(
                        "一次请选择一个 GlassWire 备份目录或数据库文件。".into(),
                    );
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
                s.resize_sidebar(e.position.x.into(), cx);
                if let Some((origin, start)) = s.split_origin {
                    let room = f32::from(w.viewport_size().height) - 172.;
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
                cx.listener(|s, _, w, cx| s.finish_resize(w, cx)),
            )
            .on_mouse_up_out(
                MouseButton::Left,
                cx.listener(|s, _, w, cx| s.finish_resize(w, cx)),
            )
            .child(self.title(p, width, cx))
            .child(
                row()
                    .items_start()
                    .flex_1()
                    .min_h_0()
                    .px(px(12.))
                    .when(side, |s| s.child(self.sidebar(p, rail, cx)))
                    .child(main),
            )
            .child(self.status(p, width, cx).px(px(16.)))
    }
}
