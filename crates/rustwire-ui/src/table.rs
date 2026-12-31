use crate::regions::Region;
use crate::strings::{common, hosts as location, table as text};
use crate::{
    format::*,
    skin::*,
    state::{Desktop, Page},
};
use gpui::{prelude::*, *};
use gpui_kit_assets::IconName as I;
use rustwire_glasswire::query::{Entry, PAGE};

#[derive(Clone, Copy)]
struct Layout {
    cell: f32,
    both: bool,
    ratio: bool,
    inline_hint: bool,
    region: f32,
}
const SHARE_WIDTH: f32 = 148.;

fn share(entry: &Entry, all: f64) -> [f32; 2] {
    // Both lengths use the full selection as denominator, including rows
    // hidden by search or pagination.
    if all <= 0. {
        return [0., 0.];
    }
    [entry.rx, entry.tx].map(|bytes| (bytes as f64 / all).clamp(0., 1.) as f32)
}
impl Layout {
    fn for_width(width: f32, hosts: bool) -> Self {
        Self {
            cell: if width >= 820. { 124. } else { 94. },
            both: width >= if hosts { 690. } else { 520. },
            ratio: width > if hosts { 985. } else { 700. },
            inline_hint: !hosts && width > 745.,
            region: if !hosts {
                0.
            } else if width >= 970. {
                155.
            } else if width >= 700. {
                128.
            } else {
                102.
            },
        }
    }
}

fn region_label(region: Region, p: Skin) -> Div {
    let glyph = match region {
        Region::Country(country) => flag(country),
        other => icon(
            match other {
                Region::Lan => I::Network,
                Region::Loopback => I::ArrowLeftRight,
                _ => I::Globe,
            },
            15.,
        )
        .text_color(if other == Region::Lan {
            p.up_text
        } else {
            p.muted
        })
        .into_any_element(),
    };
    row()
        .gap(px(7.))
        .min_w_0()
        .child(
            row()
                .justify_center()
                .flex_shrink_0()
                .w(px(21.))
                .child(glyph),
        )
        .child(
            div()
                .truncate()
                .min_w_0()
                .text_size(px(12.))
                .child(region.name()),
        )
}

fn percent(v: f64, all: f64) -> String {
    if all <= 0. {
        return "0%".into();
    }
    let n = v * 100. / all;
    if v > 0. && n < 0.01 {
        "< 0.01%".into()
    } else {
        format!("{n:.2}%")
    }
}
fn quantity(v: i64) -> String {
    format!("{} B", count(v))
}
fn total(e: &Entry) -> f64 {
    e.rx as f64 + e.tx as f64
}

impl Desktop {
    fn sort_by(&mut self, sort: usize, cx: &mut Context<Self>) {
        self.filter.ascending = if sort == self.filter.sort {
            !self.filter.ascending
        } else {
            sort == 3
        };
        self.filter.sort = sort;
        self.filter.page = 0;
        self.request(cx, false)
    }

    fn rank_head(&self, p: Skin, layout: Layout, cx: &mut Context<Self>) -> Div {
        let mut head = p.table_head().px(px(9.)).h(px(29.));
        for (id, name) in [
            (
                3,
                if self.filter.hosts {
                    text::address_and_domain()
                } else {
                    text::app_name()
                },
            ),
            (1, common::download()),
            (2, common::upload()),
            (0, common::total()),
        ] {
            if !layout.both && (id == 1 || id == 2) {
                continue;
            }
            let active = id == self.filter.sort;
            head = head.child(
                row()
                    .id(("column", id))
                    .h_full()
                    .cursor_pointer()
                    .text_size(px(12.))
                    .px(px(9.))
                    .gap(px(5.))
                    .tab_index(0)
                    .focus_visible(move |s| s.bg(p.soft))
                    .text_color(if active { p.fg } else { p.muted })
                    .hover(move |s| s.bg(p.hover))
                    .when(id == 3, |s| s.flex_1().min_w_0())
                    .when(id != 3, |s| {
                        s.w(px(layout.cell)).flex_shrink_0().justify_end()
                    })
                    .when(id == 1 || id == 2, |s| {
                        s.child(dot(if id == 1 { p.blue } else { p.teal }).size(px(6.)))
                    })
                    .child(name)
                    .when(active, |s| {
                        s.child(
                            icon(
                                if self.filter.ascending {
                                    I::ArrowUp
                                } else {
                                    I::ArrowDown
                                },
                                13.,
                            )
                            .text_color(p.accent),
                        )
                    })
                    .on_click(cx.listener(move |s, _, _, cx| s.sort_by(id, cx))),
            );
            if id == 3 && layout.region > 0. {
                head = head.child(
                    row()
                        .id("country-header")
                        .h_full()
                        .pl(px(6.))
                        .w(px(layout.region))
                        .flex_shrink_0()
                        .child(location::region())
                        .tooltip(|w, cx| LabelTip::new(location::source()).build(w, cx)),
                );
            }
        }
        if layout.ratio {
            head = head.child(
                label(text::share(), p.muted)
                    .w(px(SHARE_WIDTH))
                    .flex_shrink_0()
                    .pr(px(10.))
                    .text_right(),
            )
        }
        head
    }

    fn rank_row(&self, i: usize, p: Skin, layout: Layout, cx: &mut Context<Self>) -> Stateful<Div> {
        let entry = &self.view.rows[i];
        let selected = self.selected == Some(i);
        let title = crate::strings::metadata(&entry.name).to_owned();
        let host = self.host_labels.get(i).filter(|_| self.filter.hosts);
        let service = host.and_then(|v| v.service);
        let endpoint = host.and_then(|v| v.endpoint);
        let all = self.view.rx as f64 + self.view.tx as f64;
        let n = total(entry);
        let active = entry.app.is_some() || entry.host.is_some();
        let mut body = row()
            .id(("record", i))
            .w_full()
            .h(px(if self.filter.hosts { 44. } else { 30. }))
            .px(px(9.))
            .cursor_pointer()
            .when(selected, |s| s.bg(p.soft))
            .hover(move |s| s.bg(if selected { p.selection } else { p.hover }))
            .on_click(cx.listener(move |s, e: &ClickEvent, w, cx| {
                if s.busy {
                    return;
                }
                s.focus.focus(w, cx);
                if e.click_count() == 2 && active {
                    if let Some(row) = s.view.rows.get(i) {
                        s.drill(Some(row.clone()), w, cx)
                    }
                } else {
                    s.select_row((s.selected != Some(i)).then_some(i), cx)
                }
            }))
            .child(
                row()
                    .flex_1()
                    .min_w_0()
                    .gap(px(8.))
                    .px(px(8.))
                    .overflow_hidden()
                    .when(self.filter.hosts, |line| {
                        line.child(if let Some(service) = service {
                            img(service.icon(p.dark))
                                .size(px(20.))
                                .flex_shrink_0()
                                .into_any_element()
                        } else {
                            icon(I::Globe, 20.).text_color(p.muted).into_any_element()
                        })
                    })
                    .when(!self.filter.hosts, |line| {
                        line.child(if let Some(pic) = self.row_icon(entry) {
                            img(pic.clone())
                                .size(px(16.))
                                .flex_shrink_0()
                                .into_any_element()
                        } else {
                            icon(I::AppWindow, 16.)
                                .text_color(if selected { p.accent } else { p.muted })
                                .into_any_element()
                        })
                    })
                    .child({
                        let name = div()
                            .truncate()
                            .min_w_0()
                            .when(selected, |s| s.font_weight(FontWeight::SEMIBOLD))
                            .child(title.clone());
                        if self.filter.hosts {
                            let alias =
                                host.map_or_else(|| location::no_domain().into(), |v| v.subtitle());
                            let full_title = service.map_or_else(
                                || title.clone(),
                                |s| format!("{}  {title}", s.display_name()),
                            );
                            col()
                                .flex_1()
                                .min_w_0()
                                .justify_center()
                                .child(
                                    row()
                                        .id(("host-title", i))
                                        .min_w_0()
                                        .gap(px(8.))
                                        .line_height(px(18.))
                                        .when_some(service, |line, s| {
                                            line.child(
                                                div()
                                                    .truncate()
                                                    .min_w_0()
                                                    .max_w(relative(0.46))
                                                    .font_weight(FontWeight::SEMIBOLD)
                                                    .child(s.display_name()),
                                            )
                                        })
                                        .child(name)
                                        .when_some(endpoint, |line, tag| {
                                            line.child(tag.badge(p, false))
                                        })
                                        .tooltip(move |w, cx| {
                                            LabelTip::new(endpoint.map_or_else(
                                                || full_title.clone(),
                                                |tag| tag.tip(&full_title),
                                            ))
                                            .build(w, cx)
                                        }),
                                )
                                .child(
                                    label(alias.clone(), p.muted)
                                        .id(("host-domain", i))
                                        .truncate()
                                        .line_height(px(16.))
                                        .tooltip(move |w, cx| {
                                            LabelTip::new(alias.clone()).build(w, cx)
                                        }),
                                )
                                .into_any_element()
                        } else {
                            name.into_any_element()
                        }
                    })
                    .when(
                        layout.inline_hint && entry.app.is_some() && !entry.detail.is_empty(),
                        |s| {
                            let hint = match &self.current.as_ref().map(|batch| &batch.origin) {
                                #[cfg(target_os = "macos")]
                                Some(crate::monitor::Origin::Observed(_, _))
                                    if crate::history::imported(entry).is_none() =>
                                {
                                    crate::live_icons::app_hint(&entry.detail)
                                }
                                _ => entry.detail.rsplit('\\').nth(1).unwrap_or(""),
                            };
                            s.child(
                                label(hint.to_owned(), p.muted)
                                    .truncate()
                                    .max_w(relative(0.48)),
                            )
                        },
                    ),
            );
        if layout.region > 0. {
            let region = host.map_or(Region::Unknown, |label| label.region);
            body = body.child(
                region_label(region, p)
                    .id(("region", i))
                    .h_full()
                    .px(px(6.))
                    .w(px(layout.region))
                    .flex_shrink_0()
                    .tooltip(move |w, cx| LabelTip::new(region.name()).build(w, cx)),
            );
        }
        for (index, v) in [entry.rx as f64, entry.tx as f64, n]
            .into_iter()
            .enumerate()
        {
            if !layout.both && index != 2 {
                continue;
            }
            let exact = match index {
                0 => quantity(entry.rx),
                1 => quantity(entry.tx),
                _ => format!("{} B", entry.rx as u64 + entry.tx as u64),
            };
            body = body.child(
                row()
                    .id(("quantity", index))
                    .w(px(layout.cell))
                    .flex_shrink_0()
                    .justify_end()
                    .h_full()
                    .pr(px(10.))
                    .when(index == 2, |s| s.font_weight(FontWeight::SEMIBOLD))
                    .child(amount(v))
                    .tooltip(move |w, cx| LabelTip::new(exact.clone()).build(w, cx)),
            );
        }
        if layout.ratio {
            let [down, up] = share(entry, all);
            body = body.child(
                row()
                    .w(px(SHARE_WIDTH))
                    .flex_shrink_0()
                    .pl(px(12.))
                    .pr(px(10.))
                    .child(
                        track(p.track, [(down, p.blue), (up, p.teal)])
                            .flex_1()
                            .min_w_0()
                            .h(px(5.)),
                    )
                    .child(label(percent(n, all), p.muted).w(px(65.)).text_right()),
            );
        }
        body
    }

    fn page_buttons(&self, p: Skin, cx: &mut Context<Self>) -> Div {
        let mut nav = row().gap(px(2.));
        let page = self.filter.page;
        if self.view.more || page != 0 {
            nav = nav
                .child(
                    p.glyph("prev-page", I::ChevronLeft, common::previous_page(), false)
                        .when(page == 0, |s| s.opacity(DISABLED_OPACITY))
                        .on_click(cx.listener(move |s, _, _, cx| {
                            if page > 0 {
                                s.turn_page(page - 1, cx)
                            }
                        })),
                )
                .child(label(
                    format!("{} / {}", page + 1, self.view.matches.div_ceil(PAGE).max(1)),
                    p.muted,
                ))
                .child(
                    p.glyph("next-page", I::ChevronRight, common::next_page(), false)
                        .when(!self.view.more, |s| s.opacity(DISABLED_OPACITY))
                        .on_click(cx.listener(|s, _, _, cx| {
                            if s.view.more {
                                s.turn_page(s.filter.page + 1, cx)
                            }
                        })),
                );
        }
        nav
    }
    fn side_panel(&self, p: Skin, width: f32, cx: &mut Context<Self>) -> impl IntoElement {
        let row_data = self.displayed_row();
        let mut panel = col()
            .id("detail")
            .border_l_1()
            .border_color(p.stroke)
            .px(px(14.))
            .py(px(10.))
            .gap(px(10.));
        let name = row_data
            .map(|e| crate::strings::metadata(&e.name))
            .unwrap_or(text::selected_range());
        let host = self
            .selected
            .and_then(|i| self.host_labels.get(i))
            .filter(|_| self.filter.hosts && row_data.is_some());
        let service = host.and_then(|v| v.service);
        let title_icon = match row_data {
            Some(e) if e.host.is_some() => I::Globe,
            Some(_) => I::AppWindow,
            None => I::Clock,
        };
        let copy_text = row_data
            .map(|e| format!("{}\n{}", e.name, e.detail))
            .unwrap_or_else(|| {
                let (a, z) = self.range();
                text::copy_range(stamp(a), stamp(z), self.view.rx, self.view.tx)
            });
        panel = panel.child(
            row()
                .gap(px(6.))
                .flex_shrink_0()
                .child(if let Some(service) = service {
                    img(service.icon(p.dark))
                        .size(px(21.))
                        .flex_shrink_0()
                        .into_any_element()
                } else if let Some(pic) = row_data.and_then(|e| self.row_icon(e)) {
                    img(pic.clone())
                        .size(px(21.))
                        .flex_shrink_0()
                        .into_any_element()
                } else {
                    icon(title_icon, 20.)
                        .text_color(p.accent)
                        .into_any_element()
                })
                .child(
                    div()
                        .truncate()
                        .flex_1()
                        .text_size(px(15.))
                        .font_weight(FontWeight::SEMIBOLD)
                        .child(name.to_owned()),
                )
                .child(
                    p.glyph("copy-detail", I::Copy, common::copy_detail(), false)
                        .on_click(cx.listener(move |s, _, _, cx| {
                            cx.write_to_clipboard(ClipboardItem::new_string(copy_text.clone()));
                            s.toast(common::copied(), cx);
                            cx.notify()
                        })),
                )
                .child(
                    p.glyph("close-detail", I::X, common::close_detail(), false)
                        .on_click(cx.listener(|s, _, _, cx| s.toggle_panel(cx))),
                ),
        );
        let (rx, tx) = row_data
            .map(|e| (e.rx, e.tx))
            .unwrap_or((self.view.rx, self.view.tx));
        let bytes = rx as f64 + tx as f64;
        let frac = if bytes > 0. {
            (rx as f64 / bytes) as f32
        } else {
            0.
        };
        if let Some(e) = row_data {
            if let Some(host) = host {
                if let Some(tag) = host.endpoint {
                    panel = panel.child(tag.details(p));
                }
                if let Some(s) = service {
                    if host.endpoint.is_some_and(|tag| tag.provider == s.name) {
                        if !s.info.is_empty() && s.info != s.name {
                            panel = panel.child(label(s.description(), p.muted));
                        }
                    } else {
                        panel = panel.child(
                            row()
                                .id("host-service")
                                .gap(px(12.))
                                .child(label(location::service(), p.muted))
                                .child(
                                    col()
                                        .min_w_0()
                                        .child(
                                            div()
                                                .font_weight(FontWeight::SEMIBOLD)
                                                .child(s.display_name()),
                                        )
                                        .when(!s.info.is_empty() && s.info != s.name, |line| {
                                            line.child(label(s.description(), p.muted).truncate())
                                        }),
                                )
                                .tooltip(|w, cx| {
                                    LabelTip::new(location::service_hint()).build(w, cx)
                                }),
                        );
                    }
                }
                panel = panel.child(
                    row()
                        .gap(px(12.))
                        .child(label(location::region(), p.muted))
                        .child(region_label(host.region, p)),
                );
            }
            if e.app.is_some() || e.host.is_some() {
                panel = panel.child(
                    p.button("drill", true)
                        .child(icon(I::ListFilter, 14.))
                        .child(if e.app.is_some() {
                            text::app_drill()
                        } else {
                            text::host_drill()
                        })
                        .on_click(cx.listener(|s, _, w, cx| {
                            s.drill(s.selected.and_then(|i| s.view.rows.get(i)).cloned(), w, cx)
                        })),
                );
            }
            if !e.detail.is_empty() {
                panel = panel.child(
                    col()
                        .gap(px(2.))
                        .child(label(
                            if e.app.is_some() {
                                text::app_path()
                            } else {
                                if crate::history::imported(e).is_none() {
                                    text::dns_candidates()
                                } else {
                                    text::backup_dns()
                                }
                            },
                            p.muted,
                        ))
                        .child(div().text_size(px(12.)).child(if e.app.is_some() {
                            e.detail.clone()
                        } else {
                            crate::strings::details(&e.detail)
                        })),
                );
            }
        } else {
            let (a, z) = self.range();
            for (name, v) in [
                (common::start_time(), stamp(a)),
                (common::end_time(), stamp(z)),
                (text::recorded(), duration(self.view.covered)),
            ] {
                panel = panel.child(row().justify_between().child(label(name, p.muted)).child(v))
            }
        }
        panel = panel
            .child(p.line())
            .child(
                row()
                    .justify_between()
                    .child(label(common::range_total(), p.muted))
                    .child(
                        div()
                            .text_size(px(16.))
                            .font_weight(FontWeight::SEMIBOLD)
                            .child(amount(bytes)),
                    ),
            )
            .child(
                track(if bytes > 0. { p.teal } else { p.stroke }, [(frac, p.blue)])
                    .w_full()
                    .h(px(5.)),
            );
        for (name, ink, v) in [
            (common::download(), p.blue, rx),
            (common::upload(), p.teal, tx),
        ] {
            panel = panel.child(
                row()
                    .gap(px(6.))
                    .child(dot(ink))
                    .child(name)
                    .child(fill_space())
                    .child(quantity(v)),
            )
        }
        if let Some(entry) = row_data {
            panel = panel.child(p.line());
            match &self.detail {
                None => panel = panel.child(label(text::reading_detail(), p.muted)),
                Some(Err(e)) => panel = panel.child(label(e.clone(), p.warning)),
                Some(Ok(details)) => {
                    for (source, d) in details {
                        if details.len() > 1 || crate::history::imported(entry).is_some() {
                            panel = panel.child(label(source.clone(), p.muted));
                        }
                        for (title, text) in [
                            (text::first(), stamp(d.first)),
                            (text::last(), stamp(d.end)),
                            (
                                if entry.app.is_some() {
                                    text::hosts()
                                } else {
                                    text::apps()
                                },
                                text::item_count(d.peers),
                            ),
                        ] {
                            panel = panel.child(
                                row()
                                    .justify_between()
                                    .child(label(title, p.muted))
                                    .child(label(text, p.fg)),
                            );
                        }
                        panel = panel.child(p.line()).child(
                            row()
                                .justify_between()
                                .child(label(text::ports(), p.muted))
                                .child(label(common::traffic(), p.muted)),
                        );
                        for port in &d.endpoints {
                            let key = format!(
                                "{} / #{}",
                                port.number
                                    .map_or_else(|| common::unknown().into(), |v| v.to_string()),
                                port.protocol.map_or_else(|| "?".into(), |v| v.to_string())
                            );
                            panel = panel.child(
                                row()
                                    .justify_between()
                                    .child(key)
                                    .child(amount(port.rx as f64 + port.tx as f64)),
                            );
                        }
                    }
                }
            }
        }
        p.scroll_column(&self.detail_scroll, panel)
            .h_full()
            .w(px(width))
            .flex_shrink_0()
    }
    pub fn ranking(&self, p: Skin, width: f32, cx: &mut Context<Self>) -> impl IntoElement {
        let panel_width = (width * 0.28).clamp(258., 348.);
        let open = self.motion.frame.inspector;
        let space = width - panel_width * open;
        let hosts = self.filter.hosts;
        let layout = Layout::for_width(space, hosts);
        let mut toolbar = row().h(px(42.)).flex_shrink_0().px(px(12.)).gap(px(3.));
        if space > 488. {
            toolbar = toolbar.child(div().font_weight(FontWeight::SEMIBOLD).mr(px(9.)).child(
                if self.page == Page::History {
                    text::usage()
                } else if hosts {
                    text::host_ranking()
                } else {
                    text::app_ranking()
                },
            ));
        }
        if self.page == Page::History {
            for (id, caption) in [(false, common::apps()), (true, common::remote())] {
                let active = id == hosts;
                toolbar = toolbar.child(
                    p.button(("table-view", id as usize), active)
                        .h(px(27.))
                        .when(active, |s| s.font_weight(FontWeight::SEMIBOLD))
                        .child(caption)
                        .on_click(cx.listener(move |s, _, w, cx| s.dimension(id, w, cx))),
                );
            }
        }
        let preview = self.preview.is_some();
        let summary = if preview {
            if self.nav_drag.is_some() {
                crate::strings::chart::preview_ranking().into()
            } else {
                text::querying().into()
            }
        } else {
            text::rows(count(self.view.matches as i64))
        };
        toolbar = toolbar
            .child(label(summary, p.muted).ml(px(8.)))
            .child(fill_space());
        if hosts && space > 520. {
            toolbar = toolbar.child(
                label(location::PROVIDER, p.muted)
                    .id("region-attribution")
                    .mr(px(8.))
                    .tooltip(|w, cx| LabelTip::new(location::source()).build(w, cx)),
            );
        }
        if space > 760. && !self.busy {
            toolbar = toolbar.child(label(text::drill_hint(), p.muted).mr(px(7.)));
        }
        if !preview {
            toolbar = toolbar.child(self.page_buttons(p, cx));
        }
        if !preview && (space > 435. || !self.view.more && self.filter.page == 0) {
            toolbar = toolbar.child(
                p.glyph("export-usage", I::Download, text::export(), false)
                    .on_click(cx.listener(|s, _, w, cx| s.export_csv(w, cx))),
            );
        }
        let mut main = col()
            .flex_1()
            .min_w_0()
            .h_full()
            .child(toolbar)
            .child(self.rank_head(p, layout, cx));
        if self.view.rows.is_empty() || !self.error.is_empty() {
            let message = if self.busy {
                text::querying()
            } else if !self.error.is_empty() {
                &self.error
            } else if !self.filter.search.is_empty() {
                text::no_results()
            } else if cfg!(target_os = "macos") && self.is_native() && self.view.covered == 0 {
                text::missing_samples()
            } else {
                text::no_traffic()
            };
            main = main.child(
                row()
                    .flex_1()
                    .justify_center()
                    .child(label(message.to_owned(), p.muted)),
            );
        } else {
            let weak = cx.weak_entity();
            let list = uniform_list("usage-rows", self.view.rows.len(), move |visible, _, cx| {
                weak.update(cx, |s, cx| {
                    visible
                        .filter(|&i| i < s.view.rows.len())
                        .map(|i| s.rank_row(i, p, layout, cx))
                        .collect::<Vec<_>>()
                })
                .unwrap_or_default()
            })
            .track_scroll(&self.scroll)
            .size_full();
            main = main.child(
                div()
                    .relative()
                    .top(px(5. * (1. - self.motion.frame.ranking)))
                    .opacity(if preview {
                        0.42
                    } else {
                        0.42 + 0.58 * self.motion.frame.ranking
                    })
                    .flex_1()
                    .min_h_0()
                    .child(list)
                    .child(p.scrollbar(&self.scroll)),
            );
        }
        p.panel()
            .flex()
            .flex_row()
            .min_h_0()
            .flex_1()
            .child(main)
            .when(open > 0. && !preview, |el| {
                el.child(
                    row()
                        .flex_shrink_0()
                        .h_full()
                        .overflow_hidden()
                        .w(px(panel_width * open))
                        .bg(p.header)
                        .relative()
                        .child(
                            div()
                                .h_full()
                                .w(px(panel_width))
                                .flex_shrink_0()
                                .opacity(open)
                                .bg(p.panel)
                                .child(self.side_panel(p, panel_width, cx)),
                        )
                        .when(!self.panel, |area| {
                            area.child(div().absolute().inset_0().occlude())
                        }),
                )
            })
    }
}

#[cfg(test)]
mod tests {
    use super::{Entry, share};

    #[test]
    fn direction_bars_use_the_full_selection_and_do_not_inflate_tiny_shares() {
        let row = Entry {
            rx: 36,
            tx: 4,
            ..Default::default()
        };
        assert_eq!(share(&row, 100.), [0.36, 0.04]);
        assert_eq!(share(&Entry::default(), 0.), [0., 0.]);
        assert_eq!(share(&row, 1e9), [3.6e-8, 4e-9]);
    }
}
