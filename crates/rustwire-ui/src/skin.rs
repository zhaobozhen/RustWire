use gpui::{prelude::*, *};
use gpui_component::{Icon, Sizable, tooltip::Tooltip};
use gpui_kit_assets::IconName;

#[derive(Clone, Copy)]
pub struct Skin {
    pub dark: bool,
    pub bg: Hsla,
    pub panel: Hsla,
    pub raised: Hsla,
    pub fg: Hsla,
    pub muted: Hsla,
    pub accent: Hsla,
    pub soft: Hsla,
    pub hover: Hsla,
    pub stroke: Hsla,
    pub grid: Hsla,
    pub blue: Hsla,
    pub teal: Hsla,
    pub down_text: Hsla,
    pub up_text: Hsla,
    pub warning: Hsla,
}
fn color(hex: u32) -> Hsla {
    rgb(hex).into()
}
impl Skin {
    pub fn new(dark: bool) -> Self {
        let c = |light, night| color(if dark { night } else { light });
        let accent = c(0x0067c0, 0x4cc2ff);
        let line = c(0, 0xffffff);
        Self {
            dark,
            bg: c(0xf3f3f3, 0x202020),
            panel: c(0xfafafa, 0x282828),
            raised: c(0xffffff, 0x333333),
            fg: c(0x1b1c22, 0xf1f2f6),
            muted: c(0x5b5f6d, 0xb2b6bf),
            accent,
            soft: accent.opacity(if dark { 0.17 } else { 0.10 }),
            hover: line.opacity(if dark { 0.065 } else { 0.045 }),
            stroke: line.opacity(if dark { 0.12 } else { 0.09 }),
            grid: line.opacity(if dark { 0.08 } else { 0.056 }),
            blue: c(0x3984f6, 0x64a6ff),
            teal: c(0x14b8a6, 0x37d5c3),
            down_text: c(0x165fc0, 0x88bcff),
            up_text: c(0x00776d, 0x61dfd0),
            warning: c(0x9a4b09, 0xffbc69),
        }
    }
    pub fn panel(self) -> Div {
        div()
            .bg(self.panel)
            .border_1()
            .border_color(self.stroke)
            .rounded(px(8.))
            .overflow_hidden()
    }
    pub fn button(self, id: impl Into<ElementId>, active: bool) -> Stateful<Div> {
        row()
            .id(id)
            .flex_shrink_0()
            .justify_center()
            .gap(px(6.))
            .h(px(30.))
            .px(px(9.))
            .cursor_pointer()
            .rounded(px(5.))
            .text_size(px(13.))
            .whitespace_nowrap()
            .text_color(if active { self.accent } else { self.fg })
            .bg(if active {
                self.soft
            } else {
                transparent_black()
            })
            .border_1()
            .border_color(transparent_black())
            .hover(move |s| {
                s.bg(if active {
                    self.accent.opacity(0.19)
                } else {
                    self.hover
                })
            })
            .active(move |s| s.bg(self.accent.opacity(0.15)))
            .tab_index(0)
            .focus_visible(move |s| s.border_color(self.accent))
    }
    pub fn glyph(
        self,
        id: impl Into<ElementId>,
        name: IconName,
        tip: &'static str,
        active: bool,
    ) -> Stateful<Div> {
        self.button(id, active)
            .w(px(32.))
            .px_0()
            .child(icon(name, 16.))
            .tooltip(move |window, cx| Tooltip::new(tip).build(window, cx))
    }
    pub fn primary(self, id: impl Into<ElementId>) -> Stateful<Div> {
        row()
            .id(id)
            .tab_index(0)
            .flex_shrink_0()
            .justify_center()
            .gap(px(6.))
            .h(px(30.))
            .px(px(16.))
            .rounded(px(5.))
            .cursor_pointer()
            .whitespace_nowrap()
            .bg(self.accent)
            .text_color(if self.dark { color(0x00213b) } else { white() })
            .hover(move |s| s.bg(self.accent.opacity(0.9)))
            .active(move |s| s.bg(self.accent.opacity(0.8)))
            .border_1()
            .border_color(transparent_black())
            .focus_visible(move |s| s.border_color(self.fg))
            .font_weight(FontWeight::MEDIUM)
    }
    pub fn line(self) -> Div {
        div().flex_shrink_0().w_full().h(px(1.)).bg(self.stroke)
    }
    pub fn sep(self) -> Div {
        div()
            .flex_shrink_0()
            .w(px(1.))
            .h(px(18.))
            .bg(self.stroke)
            .mx(px(4.))
    }
}
pub fn icon(name: IconName, s: f32) -> Icon {
    Icon::new(name).with_size(px(s))
}
pub fn row() -> Div {
    div().flex().flex_row().items_center()
}
pub fn col() -> Div {
    div().flex().flex_col()
}
pub fn label(txt: impl Into<SharedString>, ink: Hsla) -> Div {
    div()
        .text_color(ink)
        .text_size(px(12.))
        .whitespace_nowrap()
        .child(txt.into())
}
pub fn sq(ink: Hsla) -> Div {
    div().flex_shrink_0().size(px(8.)).rounded(px(2.)).bg(ink)
}
pub fn fill_space() -> Div {
    div().flex_1().min_w_0()
}
