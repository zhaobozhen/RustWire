pub use crate::surface::{ContinuousBox, SurfaceExt, track};
use gpui::{prelude::*, *};
use gpui_component::{
    ActiveTheme, Icon, Sizable, Theme, ThemeMode,
    input::{Input, InputState},
    scroll::{Scrollbar, ScrollbarHandle, ScrollbarMode},
};
use gpui_kit_assets::IconName;

pub const DISABLED_OPACITY: f32 = 0.45;

pub fn chart_fill(ink: Hsla, smooth: bool) -> Hsla {
    ink.opacity(if smooth { 0.105 } else { 0.09 })
}

#[derive(Clone, Copy)]
pub struct Skin {
    pub dark: bool,
    pub bg: Hsla,
    pub panel: Hsla,
    pub raised: Hsla,
    pub header: Hsla,
    pub track: Hsla,
    pub fg: Hsla,
    pub muted: Hsla,
    pub accent: Hsla,
    pub on_accent: Hsla,
    pub soft: Hsla,
    pub hover: Hsla,
    pub stroke: Hsla,
    pub grid: Hsla,
    pub grid_minor: Hsla,
    pub selection: Hsla,
    pub gap: Hsla,
    pub grip: Hsla,
    pub disabled_text: Hsla,
    pub blue: Hsla,
    pub teal: Hsla,
    pub down_text: Hsla,
    pub up_text: Hsla,
    pub warning: Hsla,
}
/// Daylight pixels use RGB, while GPUI labels and arcs use semantic colors.
#[derive(Clone, Copy)]
pub struct WorldInk {
    pub night: [u8; 3],
    pub twilight: [u8; 3],
    pub day: [u8; 3],
    pub coast: &'static str,
    pub edge: &'static str,
    pub halo: Hsla,
    pub label: Hsla,
    pub quiet: Hsla,
    pub origin: Hsla,
    pub down: Hsla,
    pub up: Hsla,
    latency: [Hsla; 3],
}

impl WorldInk {
    pub fn rtt(self, us: u32) -> Hsla {
        self.latency[match (u64::from(us) + 500) / 1000 {
            0..80 => 0,
            80..200 => 1,
            _ => 2,
        }]
    }

    pub fn new(dark: bool) -> Self {
        if dark {
            Self {
                night: [9, 9, 9],
                twilight: [29, 29, 29],
                day: [49, 43, 35],
                coast: "#bdbdbd",
                edge: "#d1d1d1",
                halo: color(0x090909),
                label: color(0xf5f5f5),
                quiet: color(0xc3c3c3),
                origin: color(0xffbf61),
                down: color(0x74baff),
                up: color(0x54ead0),
                latency: [color(0x69e3a1), color(0xffd25e), color(0xff8585)],
            }
        } else {
            Self {
                night: [211, 226, 247],
                twilight: [232, 239, 249],
                day: [255, 249, 235],
                coast: "#385984",
                edge: "#436489",
                halo: color(0xfbfdff),
                label: color(0x182e4c),
                quiet: color(0x475e7c),
                origin: color(0xb45309),
                down: color(0x125cce),
                up: color(0x008273),
                latency: [color(0x08743d), color(0x865900), color(0xb62a38)],
            }
        }
    }
}

fn color(hex: u32) -> Hsla {
    rgb(hex).into()
}
impl Skin {
    // Preserve each call site's element ID so simultaneous list and inspector
    // scrollbars never share hover or drag state. Use the scrolled element's
    // bounds, not the absolute sibling's layout box in a block container.
    #[track_caller]
    pub fn scrollbar(self, handle: &(impl ScrollbarHandle + Clone)) -> Scrollbar {
        Scrollbar::vertical(handle)
            .mode(ScrollbarMode::Always)
            .styles(|style| {
                style
                    .track(|track| track.width(px(11.)).bg(transparent_black()))
                    .track_hover(|track| track.bg(self.track.opacity(0.55)))
                    .thumb(|thumb| {
                        thumb
                            .width(px(5.))
                            .inset(px(2.))
                            .min_length(px(28.))
                            .radius(px(4.))
                            .bg(self.muted.opacity(0.60))
                    })
                    .thumb_hover(|thumb| thumb.width(px(7.)).bg(self.muted))
                    .thumb_active(|thumb| thumb.width(px(7.)).bg(self.accent))
            })
    }

    // Keep the track outside the scrolling content. Wheel, keyboard focus
    // and thumb dragging all operate on the same viewport and offset.
    #[track_caller]
    pub fn scroll_column(self, handle: &ScrollHandle, column: Stateful<Div>) -> Div {
        div()
            .relative()
            .min_h_0()
            .child(column.size_full().overflow_y_scroll().track_scroll(handle))
            .child(self.scrollbar(handle))
    }

    pub fn apply(mode: ThemeMode, window: &mut Window, cx: &mut App) {
        Theme::change(mode, Some(window), cx);
        // GPUI Kit resets its own palette on each switch. Keep native inputs,
        // tooltips and focus rings in sync with the custom drawing.
        let skin = Self::new(mode.is_dark());
        Theme::update(cx, |theme| {
            let colors = &mut theme.colors;
            colors.title_bar = skin.bg;
            colors.foreground = skin.fg;
            colors.background = skin.panel;
            colors.muted_foreground = skin.muted;
            colors.border = skin.stroke;
            colors.input = skin.stroke;
            colors.popover = skin.raised;
            colors.popover_foreground = skin.fg;
            colors.primary = skin.accent;
            colors.primary_foreground = skin.on_accent;
            colors.ring = skin.accent;
            colors.selection = skin.accent.opacity(0.24);
        });
    }

    pub fn new(dark: bool) -> Self {
        let c = |light, night| color(if dark { night } else { light });
        let accent = c(0x145fc5, 0x86baff);
        let line = c(0x193353, 0xe5e5e5);
        let grid = line.opacity(if dark { 0.085 } else { 0.078 });
        let warning = c(0x9a4b09, 0xffbc69);
        let muted = c(0x58677c, 0xb8b8b8);
        Self {
            dark,
            bg: c(0xf2f5f9, 0x0c0c0c),
            panel: c(0xffffff, 0x171717),
            raised: c(0xffffff, 0x262626),
            header: c(0xf6f8fb, 0x1f1f1f),
            track: c(0xe6ebf2, 0x393939),
            fg: c(0x172439, 0xf2f2f2),
            muted,
            disabled_text: muted.opacity(DISABLED_OPACITY),
            grip: muted.opacity(0.30),
            accent,
            on_accent: c(0xffffff, 0x101010),
            soft: accent.opacity(if dark { 0.155 } else { 0.095 }),
            hover: line.opacity(if dark { 0.065 } else { 0.05 }),
            stroke: line.opacity(if dark { 0.125 } else { 0.115 }),
            grid,
            grid_minor: grid.opacity(0.6),
            selection: accent.opacity(0.14),
            gap: warning.opacity(0.16),
            blue: c(0x2876ed, 0x72acff),
            teal: c(0x08a592, 0x43d3bc),
            down_text: c(0x145bbb, 0x8abfff),
            up_text: c(0x026f62, 0x65dfc8),
            warning,
        }
    }
    pub fn metric_tint(self, ink: Hsla) -> Hsla {
        ink.opacity(if self.dark { 0.125 } else { 0.083 })
    }
    pub fn field(self, field: &Entity<InputState>, input: Input, cx: &App) -> ContinuousBox {
        div()
            .continuous(6.)
            .border_1()
            .border_color(self.stroke)
            .bg(self.raised)
            .focus_ring(field.read(cx).focus_handle(cx), self.accent)
            .child(
                input
                    .appearance(false)
                    .bordered(false)
                    .focus_bordered(false),
            )
    }

    pub fn panel(self) -> ContinuousBox {
        div()
            .continuous(10.)
            .backed_by(self.bg)
            .bg(self.panel)
            .border_1()
            .border_color(self.stroke)
            .overflow_hidden()
    }
    pub fn table_head(self) -> Div {
        row()
            .flex_shrink_0()
            .bg(self.header)
            .border_b_1()
            .border_color(self.stroke)
            .text_color(self.muted)
            .font_weight(FontWeight::MEDIUM)
            .text_size(px(12.))
    }
    pub fn secondary(self, id: impl Into<ElementId>) -> Stateful<ContinuousBox> {
        self.button(id, false)
            .bg(self.raised)
            .border_color(self.stroke)
    }
    pub fn button(self, id: impl Into<ElementId>, active: bool) -> Stateful<ContinuousBox> {
        row()
            .continuous(6.)
            .id(id)
            .flex_shrink_0()
            .justify_center()
            .gap(px(6.))
            .h(px(30.))
            .px(px(9.))
            .cursor_pointer()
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
    ) -> Stateful<ContinuousBox> {
        self.button(id, active)
            .aria_label(tip)
            .w(px(32.))
            .px_0()
            .child(icon(name, 16.))
            .tooltip(move |window, cx| LabelTip::new(tip).build(window, cx))
    }
    pub fn primary(self, id: impl Into<ElementId>) -> Stateful<ContinuousBox> {
        row()
            .continuous(6.)
            .id(id)
            .tab_index(0)
            .flex_shrink_0()
            .justify_center()
            .gap(px(6.))
            .h(px(30.))
            .px(px(16.))
            .cursor_pointer()
            .whitespace_nowrap()
            .bg(self.accent)
            .text_color(self.on_accent)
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
pub fn flag(country: &crate::regions::Country) -> AnyElement {
    match &country.flag {
        Some(image) => img(image.clone())
            .w(px(20.))
            .h(px(15.))
            .rounded(px(2.))
            .flex_shrink_0()
            .into_any_element(),
        None => icon(IconName::Globe, 15.).into_any_element(),
    }
}
pub fn row() -> Div {
    div().flex().flex_row().items_center()
}
pub fn tabular_numbers() -> FontFeatures {
    // Only apply the OpenType digit feature, preserving the platform font.
    static FEATURES: std::sync::LazyLock<FontFeatures> = std::sync::LazyLock::new(|| {
        FontFeatures(std::sync::Arc::new(vec![("tnum".to_owned(), 1)]))
    });
    FEATURES.clone()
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
pub fn dot(ink: Hsla) -> Div {
    div().flex_shrink_0().size(px(8.)).rounded_full().bg(ink)
}
pub fn fill_space() -> Div {
    div().flex_1().min_w_0()
}

/// GPUI positions and dismisses the tooltip. Use the same surface as other popovers.
pub struct LabelTip(SharedString);

impl LabelTip {
    pub fn new(title: impl Into<SharedString>) -> Self {
        Self(title.into())
    }
    pub fn build(self, _: &mut Window, cx: &mut App) -> AnyView {
        cx.new(|_| self).into()
    }
}

impl Render for LabelTip {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let skin = Skin::new(cx.theme().is_dark());
        div()
            .p(px(8.))
            .child(
                div()
                    .continuous(7.)
                    .max_w(px(380.))
                    .px(px(10.))
                    .py(px(5.))
                    .border_1()
                    .border_color(skin.stroke)
                    .bg(skin.raised)
                    .text_size(px(12.))
                    .text_color(skin.fg)
                    .child(self.0.clone()),
            )
            .relative()
            .with_animation("hint-in", crate::motion::appear(), |tip, t| {
                tip.opacity(t).top(px((1. - t) * 5.))
            })
    }
}

#[cfg(test)]
mod tests {
    use super::Skin;
    use gpui::Hsla;

    fn luminance(color: Hsla) -> f32 {
        let rgb = color.to_rgb();
        let linear = |c: f32| {
            if c <= 0.04045 {
                c / 12.92
            } else {
                ((c + 0.055) / 1.055).powf(2.4)
            }
        };
        0.2126 * linear(rgb.r) + 0.7152 * linear(rgb.g) + 0.0722 * linear(rgb.b)
    }

    fn contrast(a: Hsla, b: Hsla) -> f32 {
        let (a, b) = (luminance(a), luminance(b));
        (a.max(b) + 0.05) / (a.min(b) + 0.05)
    }

    #[test]
    fn delay_colors_match_displayed_milliseconds_and_remain_legible() {
        for p in [Skin::new(false), Skin::new(true)] {
            let ink = super::WorldInk::new(p.dark);
            assert_eq!(ink.rtt(79_499), ink.latency[0]);
            assert_eq!(ink.rtt(79_500), ink.latency[1]);
            assert_eq!(ink.rtt(199_500), ink.latency[2]);
            for color in ink.latency {
                assert!(contrast(color, ink.halo) >= 4.5);
                assert!(contrast(color, p.raised) >= 4.5);
            }
        }
        assert_eq!(crate::strings::map::latency(999), "<1 ms");
        assert_eq!(crate::strings::map::latency(79_500), "80 ms");
    }
    #[test]
    fn dark_surfaces_are_neutral_and_distinct() {
        let p = Skin::new(true);
        let surfaces = [p.bg, p.panel, p.header, p.raised, p.track];
        for color in surfaces {
            let rgb = color.to_rgb();
            assert_eq!(rgb.r, rgb.g);
            assert_eq!(rgb.g, rgb.b);
        }
        assert!(
            surfaces
                .windows(2)
                .all(|pair| luminance(pair[0]) < luminance(pair[1]))
        );
    }

    #[test]
    fn text_remains_legible_on_both_palettes() {
        for p in [Skin::new(false), Skin::new(true)] {
            for surface in [p.panel, p.header, p.bg, p.raised] {
                for ink in [p.fg, p.muted, p.accent, p.down_text, p.up_text, p.warning] {
                    assert!(contrast(ink, surface) >= 4.5, "{ink:?} on {surface:?}");
                }
            }
            assert!(contrast(p.accent, p.on_accent) >= 4.5);
        }
    }
}
