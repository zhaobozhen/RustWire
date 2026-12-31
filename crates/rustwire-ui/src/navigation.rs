//! Keep page selection, shortcuts and resize behavior identical for the three
//! navigation presentations. The minimum window still exposes source switching.
use crate::strings::{app as text, common};
use crate::{
    skin::*,
    state::{Desktop, Page},
};
use gpui::{prelude::*, *};
use gpui_kit_assets::IconName as I;

type Tab = (Page, fn() -> &'static str, I);
const TABS: [Tab; 7] = [
    (Page::History, common::history, I::ChartSpline),
    (Page::Apps, common::apps, I::AppWindow),
    (Page::Hosts, common::remote, I::Globe),
    (Page::Connections, common::connections, I::ArrowLeftRight),
    (Page::Adapters, common::adapters, I::Network),
    (Page::Events, common::events, I::Bell),
    (Page::Settings, common::settings, I::Settings),
];

pub(crate) const TAB_COUNT: usize = TABS.len();

pub(crate) fn tab_index(page: Page) -> usize {
    TABS.iter()
        .position(|tab| tab.0 == page)
        .expect("listed page")
}

fn tab_shortcut(index: usize) -> &'static str {
    if cfg!(target_os = "macos") {
        ["⌘1", "⌘2", "⌘3", "⌘4", "⌘6", "⌘5", "⌘,"][index]
    } else {
        [
            "Ctrl+1", "Ctrl+2", "Ctrl+3", "Ctrl+4", "Ctrl+6", "Ctrl+5", "Ctrl+,",
        ][index]
    }
}

const RAIL: f32 = 48.;
const DEFAULT_WIDTH: u16 = 184;
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Layout {
    pub expanded: bool,
    pub width: u16,
    pub topmost: bool,
    pub share: u16,
}
impl Default for Layout {
    fn default() -> Self {
        Self {
            expanded: false,
            width: DEFAULT_WIDTH,
            topmost: false,
            share: 570,
        }
    }
}
impl Layout {
    pub fn sidebar(self, enabled: bool, viewport: f32) -> f32 {
        if !enabled || viewport <= 850. {
            return 0.;
        }
        if !self.expanded {
            return RAIL;
        }
        f32::from(self.width).min(viewport - 650.)
    }
    fn resize(&mut self, width: f32) {
        self.expanded = width >= 72.;
        if self.expanded {
            self.width = width.round().clamp(80., 320.) as u16;
        }
    }
    pub fn chart_fraction(self) -> f32 {
        self.share as f32 / 1000.
    }
}

impl Desktop {
    pub fn page_name(&self, page: Page) -> &'static str {
        if page == Page::History {
            common::traffic()
        } else {
            TABS[tab_index(page)].1()
        }
    }
    pub fn toggle_topmost(&mut self, w: &Window, cx: &mut Context<Self>) {
        let next = !self.prefs.layout.topmost;
        if crate::tray::topmost(w, next) {
            self.prefs.layout.topmost = next;
            self.save(cx);
            cx.notify()
        } else {
            self.toast(text::pin_failed(), cx)
        }
    }
    pub fn layout_changed(&mut self, w: &Window, cx: &mut Context<Self>) {
        let width = self.plot_width(w);
        if self.filter.width.abs_diff(width) > 24
            && self.selected.is_none()
            && self.pinned.is_none()
        {
            self.filter.width = width;
            self.request(cx, true);
        }
        self.save(cx);
        cx.notify();
    }
    pub fn toggle_side(&mut self, w: &Window, cx: &mut Context<Self>) {
        self.prefs.side = !self.prefs.side;
        self.side_drag = None;
        self.layout_changed(w, cx)
    }
    pub fn navigation(&self, p: Skin, side: f32, compact: bool, cx: &mut Context<Self>) -> Div {
        let vertical = side > 0.;
        let mut nav = if vertical {
            col()
                .w(px(side - 8.))
                .h_full()
                .pt(px(3.))
                .gap(px(4.))
                .child(
                    p.glyph(
                        "expand-nav",
                        I::Menu,
                        if compact {
                            text::expand_sidebar()
                        } else {
                            text::collapse_sidebar()
                        },
                        false,
                    )
                    .w(px(38.))
                    .h(px(35.))
                    .on_click(cx.listener(|s, _, w, cx| {
                        s.prefs.layout.expanded = !s.prefs.layout.expanded;
                        s.layout_changed(w, cx)
                    })),
                )
        } else {
            row().gap(px(2.))
        };
        for (id, (page, _, glyph)) in TABS.into_iter().enumerate() {
            let shortcut = tab_shortcut(id);
            let active = self.page == page;
            let unread = page == Page::Events && self.alerts.unread;
            let disabled =
                self.current.is_none() && matches!(page, Page::History | Page::Apps | Page::Hosts);
            let name = self.page_name(page);
            if vertical && page == Page::Settings {
                nav = nav.child(fill_space());
            }
            let width = if vertical {
                side - 8.
            } else if compact {
                32.
            } else if crate::strings::english() {
                match page {
                    Page::Connections => 106.,
                    Page::Adapters => 80.,
                    Page::Apps | Page::Hosts => 54.,
                    Page::Settings => 72.,
                    _ => 62.,
                }
            } else {
                50.
            };
            let button = row()
                .continuous(6.)
                .when(!disabled, |s| s.hover_fill(p.hover))
                .id(("nav", id))
                .aria_label(name)
                .relative()
                .h(px(if vertical { 38. } else { 34. }))
                .w(px(width))
                .flex_shrink_0()
                .gap(px(6.))
                .text_color(if active { p.accent } else { p.muted })
                .when(!vertical || compact, |s| s.justify_center())
                .when(vertical && !compact, |s| s.pl(px(11.)))
                .when(vertical || compact, |s| s.child(icon(glyph, 17.)))
                .when(!compact, |s| {
                    s.child(
                        div()
                            .truncate()
                            .font_weight(if active {
                                FontWeight::SEMIBOLD
                            } else {
                                FontWeight::NORMAL
                            })
                            .child(name),
                    )
                })
                .when(unread, |s| {
                    s.child(
                        dot(p.accent)
                            .size(px(5.))
                            .absolute()
                            .right(px(3.))
                            .top(px(4.)),
                    )
                })
                .when(active && vertical, |s| s.bg(p.soft).text_color(p.accent))
                .when(disabled, |s| s.opacity(DISABLED_OPACITY))
                .tooltip(move |w, cx| {
                    LabelTip::new(if disabled {
                        if cfg!(target_os = "macos") {
                            text::mac_no_history(name)
                        } else {
                            text::win_no_history(name)
                        }
                    } else {
                        format!("{name}   {shortcut}")
                    })
                    .build(w, cx)
                })
                .when(!disabled, |s| {
                    s.cursor_pointer()
                        .tab_index(0)
                        .focus_visible(move |s| s.bg(p.soft))
                        .on_click(cx.listener(move |s, _, w, cx| s.change_page(page, w, cx)))
                });
            nav = nav.child(button);
        }
        // Measure the real button centers. The settings item is at the bottom
        // of the sidebar, and compact tabs have a different width.
        let centers = std::rc::Rc::new(std::cell::Cell::new([px(0.); TABS.len()]));
        let measured = centers.clone();
        let frame = self.motion.frame;
        let indicator = canvas(
            |_, _, _| (),
            move |b, _, w, _| {
                let pos = centers
                    .get()
                    .into_iter()
                    .zip(frame.weights)
                    .fold(px(0.), |sum, (anchor, weight)| sum + anchor * weight);
                let len = px(16. + 7. * frame.stretch);
                let area = if vertical {
                    bounds(point(b.left(), pos - len * 0.5), size(px(3.), len))
                } else {
                    bounds(
                        point(pos - len * 0.5, b.bottom() - px(3.)),
                        size(len, px(3.)),
                    )
                };
                crate::surface::marker(w, area, p.accent);
            },
        );
        nav.relative()
            .flex_shrink_0()
            .on_children_prepainted(move |children, _, _| {
                measured.set(std::array::from_fn(|index| {
                    let offset = if vertical {
                        1 + usize::from(index == TABS.len() - 1)
                    } else {
                        0
                    };
                    let b = children[index + offset];
                    if vertical { b.center().y } else { b.center().x }
                }));
            })
            .child(indicator.absolute().inset_0())
    }
    pub fn sidebar(&self, p: Skin, side: f32, cx: &mut Context<Self>) -> Div {
        let resize = div()
            .continuous(3.)
            .hover_fill(p.hover)
            .id("side-resize")
            .h_full()
            .w(px(8.))
            .tab_index(0)
            .track_focus(&self.side_focus)
            .cursor(CursorStyle::ResizeLeftRight)
            .when(self.side_drag.is_some(), |d| d.bg(p.soft))
            .focus_visible(move |d| d.bg(p.soft))
            .tooltip(|w, cx| LabelTip::new(text::resize_hint()).build(w, cx))
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(move |s, e: &MouseDownEvent, w, cx| {
                    s.side_focus.focus(w, cx);
                    if e.click_count >= 2 {
                        s.side_drag = None;
                        s.prefs.layout.resize(f32::from(DEFAULT_WIDTH));
                        s.layout_changed(w, cx);
                    } else {
                        s.side_drag = Some((e.position.x.into(), side));
                        cx.notify()
                    }
                }),
            )
            .on_key_down(cx.listener(move |s, e: &KeyDownEvent, w, cx| {
                let next = match e.keystroke.key.as_str() {
                    "left" => {
                        if side <= 80. {
                            RAIL
                        } else {
                            side - 12.
                        }
                    }
                    "right" => {
                        if side == RAIL {
                            80.
                        } else {
                            side + 12.
                        }
                    }
                    "home" => 80.,
                    "end" => 320.,
                    _ => return,
                };
                s.prefs.layout.resize(next);
                s.layout_changed(w, cx);
                cx.stop_propagation();
            }));
        row()
            .h_full()
            .pb(px(8.))
            .flex_shrink_0()
            .child(self.navigation(p, side, !self.prefs.layout.expanded, cx))
            .child(resize)
    }
    pub fn resize_sidebar(&mut self, x: f32, cx: &mut Context<Self>) {
        if let Some((at, start)) = self.side_drag {
            self.prefs.layout.resize(start + x - at);
            cx.notify();
        }
    }
    pub fn finish_resize(&mut self, w: &Window, cx: &mut Context<Self>) {
        let side = self.side_drag.take().is_some();
        let split = self.split_origin.take().is_some();
        if side || split {
            self.layout_changed(w, cx)
        }
        self.finish_navigation(cx);
    }
}

#[cfg(test)]
mod tests {
    use super::Layout;
    #[test]
    fn narrow_window_preserves_the_preferred_rail_width() {
        let mut layout = Layout::default();
        assert_eq!(layout.sidebar(true, 1200.), 48.);
        layout.resize(500.);
        assert_eq!(layout.sidebar(true, 1250.), 320.);
        assert_eq!(layout.sidebar(true, 860.), 210.);
        assert_eq!(layout.sidebar(true, 640.), 0.);
        layout.resize(50.);
        assert!(!layout.expanded);
        layout.expanded = true;
        assert_eq!(layout.sidebar(true, 1350.), 320.);
        assert_eq!(layout.sidebar(false, 1350.), 0.);
    }
}
