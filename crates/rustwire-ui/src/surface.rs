//! Continuous corners for RustWire surfaces. Layout, hit testing, pointer and
//! keyboard handling stay with GPUI's Div. Only the fill and outline differ.
use gpui::{prelude::*, *};

/// Local coordinates from the start of a straight edge to the next one.
/// The first half is (t - t³/6, t³/6). Reflect and reverse it for the second.
/// Both derivatives agree at the diagonal. At the two straight edges the
/// tangent is axial and the second derivative vanishes, so curvature is zero.
const CORNER: [(f32, f32); 7] = [
    (0., 0.),
    (1. / 3., 0.),
    (2. / 3., 0.),
    (5. / 6., 1. / 6.),
    (1., 1. / 3.),
    (1., 2. / 3.),
    (1., 1.),
];

fn extent(bounds: Bounds<Pixels>, radius: f32) -> f32 {
    // Match the diagonal inset of a circular corner of the requested radius.
    let size = f32::from(bounds.size.width.min(bounds.size.height));
    (radius * (6. - 3. * std::f32::consts::SQRT_2))
        .min(size * 0.5)
        .max(0.)
}

fn contour(builder: &mut PathBuilder, bounds: Bounds<Pixels>, radius: f32, outside: bool) {
    let reach = extent(bounds, radius);
    let left = f32::from(bounds.left());
    let top = f32::from(bounds.top());
    let right = f32::from(bounds.right());
    let bottom = f32::from(bounds.bottom());
    for (corner, (x, y, dx, dy)) in [
        (right, top, 1., 0.),
        (right, bottom, 0., 1.),
        (left, bottom, -1., 0.),
        (left, top, 0., -1.),
    ]
    .into_iter()
    .enumerate()
    {
        let p = CORNER.map(|(u, v)| {
            point(
                px(x + reach * ((u - 1.) * dx - v * dy)),
                px(y + reach * ((u - 1.) * dy + v * dx)),
            )
        });
        if outside || corner == 0 {
            builder.move_to(p[0]);
        } else {
            builder.line_to(p[0]);
        }
        builder.cubic_bezier_to(p[3], p[1], p[2]);
        builder.cubic_bezier_to(p[6], p[4], p[5]);
        if outside {
            builder.line_to(point(px(x), px(y)));
            builder.close();
        }
    }
    if !outside {
        builder.close();
    }
}

fn draw(
    window: &mut Window,
    bounds: Bounds<Pixels>,
    radius: f32,
    color: Background,
    border: Pixels,
    outside: bool,
) {
    if color.is_transparent() || bounds.is_empty() {
        return;
    }
    let mut path = if border > px(0.) {
        PathBuilder::stroke(border)
    } else {
        PathBuilder::fill()
    };
    contour(&mut path, bounds, radius, outside);
    if let Ok(path) = path.build() {
        window.paint_path(path, color);
    }
}

pub struct ContinuousBox {
    inner: Div,
    radius: f32,
    backing: Option<Hsla>,
    hover_fill: Option<Hsla>,
    focus_ring: Option<(FocusHandle, Hsla)>,
}

pub trait SurfaceExt {
    fn continuous(self, radius: f32) -> ContinuousBox;
}

impl SurfaceExt for Div {
    fn continuous(self, radius: f32) -> ContinuousBox {
        ContinuousBox {
            inner: self,
            radius,
            backing: None,
            hover_fill: None,
            focus_ring: None,
        }
    }
}

impl ContinuousBox {
    // Subscribe once. GPUI rejects registering a second hover refinement
    // during paint; an empty refinement leaves the contour to this surface.
    pub fn hover_fill(mut self, fill: Hsla) -> Self {
        self.hover_fill = Some(fill);
        self.inner = self.inner.hover(|s| s);
        self
    }
    /// Edge-to-edge tables may paint into a corner. Restore only the four
    /// exterior wedges on flat panels, never on floating/transparent surfaces.
    pub fn backed_by(mut self, backing: Hsla) -> Self {
        self.backing = Some(backing);
        self
    }

    pub fn focus_ring(mut self, handle: FocusHandle, ink: Hsla) -> Self {
        self.focus_ring = Some((handle, ink));
        self
    }
}

/// Paint every segment through the same contour. This keeps both short
/// values and the last pixel of a full track inside the curved ends.
pub fn track<const N: usize>(base: Hsla, parts: [(f32, Hsla); N]) -> impl IntoElement + Styled {
    canvas(
        |_, _, _| (),
        move |b, _, window, _| {
            if b.is_empty() {
                return;
            }
            let mut builder = PathBuilder::fill();
            contour(&mut builder, b, f32::from(b.size.height), false);
            let Ok(path) = builder.build() else { return };
            window.paint_path(path.clone(), base);
            let mut offset = 0_f32;
            for (width, color) in parts {
                let next = (offset + width).clamp(offset, 1.);
                if next > offset {
                    let mask = ContentMask {
                        bounds: bounds(
                            b.origin + point(b.size.width * offset, px(0.)),
                            size(b.size.width * (next - offset), b.size.height),
                        ),
                    };
                    window.with_content_mask(Some(mask), |window| {
                        window.paint_path(path.clone(), color)
                    });
                }
                offset = next;
            }
        },
    )
}

pub fn marker(window: &mut Window, b: Bounds<Pixels>, color: Hsla) {
    draw(window, b, 4., color.into(), px(0.), false);
}

pub fn outline_selection(window: &mut Window, b: Bounds<Pixels>, fill: Hsla, edge: Hsla) {
    draw(window, b, 4., fill.into(), px(0.), false);
    if b.size.width > px(2.) && b.size.height > px(2.) {
        draw(window, b.inset(px(0.75)), 3.25, edge.into(), px(1.5), false);
    }
}

impl Styled for ContinuousBox {
    fn style(&mut self) -> &mut StyleRefinement {
        self.inner.style()
    }
}
impl ParentElement for ContinuousBox {
    fn extend(&mut self, children: impl IntoIterator<Item = AnyElement>) {
        self.inner.extend(children);
    }
}
impl InteractiveElement for ContinuousBox {
    fn interactivity(&mut self) -> &mut Interactivity {
        self.inner.interactivity()
    }
}

// Our controls use press/focus refinements for their fills and outlines.
// Keep the event subscriptions but suppress GPUI's circular paint pass.
struct PaintStyles<'a>(&'a mut Interactivity);
impl InteractiveElement for PaintStyles<'_> {
    fn interactivity(&mut self) -> &mut Interactivity {
        self.0
    }
}
impl StatefulInteractiveElement for PaintStyles<'_> {}

impl Element for ContinuousBox {
    type RequestLayoutState = <Div as Element>::RequestLayoutState;
    type PrepaintState = <Div as Element>::PrepaintState;

    fn id(&self) -> Option<ElementId> {
        Element::id(&self.inner)
    }
    fn source_location(&self) -> Option<&'static std::panic::Location<'static>> {
        self.inner.source_location()
    }
    fn a11y_role(&self) -> Option<Role> {
        self.inner.a11y_role()
    }

    fn request_layout(
        &mut self,
        id: Option<&GlobalElementId>,
        inspector: Option<&InspectorElementId>,
        window: &mut Window,
        cx: &mut App,
    ) -> (LayoutId, Self::RequestLayoutState) {
        self.inner.request_layout(id, inspector, window, cx)
    }
    fn prepaint(
        &mut self,
        id: Option<&GlobalElementId>,
        inspector: Option<&InspectorElementId>,
        bounds: Bounds<Pixels>,
        layout: &mut Self::RequestLayoutState,
        window: &mut Window,
        cx: &mut App,
    ) -> Self::PrepaintState {
        self.inner
            .prepaint(id, inspector, bounds, layout, window, cx)
    }
    fn paint(
        &mut self,
        id: Option<&GlobalElementId>,
        inspector: Option<&InspectorElementId>,
        bounds: Bounds<Pixels>,
        layout: &mut Self::RequestLayoutState,
        hitbox: &mut Self::PrepaintState,
        window: &mut Window,
        cx: &mut App,
    ) {
        if let Some(color) = self.hover_fill
            && !window.last_input_was_touch()
            && hitbox.as_ref().is_some_and(|h| h.is_hovered(window))
        {
            self.inner.style().background = Some(color.into());
        }
        let style = self
            .inner
            .interactivity()
            .compute_style(id, hitbox.as_ref(), window, cx);
        if style.visibility == Visibility::Hidden
            || style.display == Display::None
            || bounds.is_empty()
        {
            return;
        }
        let opacity = style.opacity.unwrap_or(1.);
        let focused = self
            .focus_ring
            .as_ref()
            .filter(|(handle, _)| handle.is_focused(window));
        let outline = focused.map(|(_, color)| *color).or(style.border_color);
        let width = if focused.is_some() {
            px(2.)
        } else {
            style.border_widths.top.to_pixels(window.rem_size())
        };
        if let Some(bg) = style.background.as_ref().and_then(Fill::color) {
            if self.backing.is_some() {
                window.paint_quad(fill(bounds, bg.opacity(opacity)));
            } else {
                draw(
                    window,
                    bounds,
                    self.radius,
                    bg.opacity(opacity),
                    px(0.),
                    false,
                );
            }
        }
        self.inner.style().background = None;
        self.inner.style().border_color = None;
        if id.is_some() && hitbox.is_some() {
            PaintStyles(self.inner.interactivity())
                .active(|s| s)
                .focus_visible(|s| s)
                .focus(|s| s)
                .in_focus(|s| s);
        }
        self.inner
            .paint(id, inspector, bounds, layout, hitbox, window, cx);
        if let Some(color) = self.backing {
            draw(window, bounds, self.radius, color.into(), px(0.), true);
        }
        if width > px(0.)
            && let Some(color) = outline.filter(|c| !c.is_transparent())
        {
            draw(
                window,
                bounds.inset(width * 0.5),
                (self.radius - f32::from(width) * 0.5).max(0.),
                color.opacity(opacity).into(),
                width,
                false,
            );
        }
    }
}

#[cfg(test)]
mod tests {
    use super::{CORNER, extent};
    use gpui::{bounds, point, px, size};

    fn diff(a: (f32, f32), b: (f32, f32)) -> (f32, f32) {
        (a.0 - b.0, a.1 - b.1)
    }
    fn close(a: (f32, f32), b: (f32, f32)) {
        assert!((a.0 - b.0).abs() < 1e-6 && (a.1 - b.1).abs() < 1e-6);
    }

    #[test]
    fn both_line_joins_have_zero_curvature_and_the_midpoint_is_c2() {
        let segment = |i| diff(CORNER[i + 1], CORNER[i]);
        close(segment(0), (1. / 3., 0.));
        close(segment(5), (0., 1. / 3.));
        close(diff(segment(1), segment(0)), (0., 0.));
        close(diff(segment(5), segment(4)), (0., 0.));
        close(segment(2), segment(3));
        close(diff(segment(2), segment(1)), diff(segment(4), segment(3)));
        for i in 0..6 {
            let (x, y) = segment(i);
            assert!(x >= 0. && y >= 0. && x + y > 0.);
        }
    }

    #[test]
    fn corners_never_overlap_on_narrow_or_collapsed_surfaces() {
        for (w, h, want) in [(0., 22., 0.), (4., 20., 2.), (20., 4., 2.), (20., 20., 10.)] {
            let b = bounds(point(px(0.), px(0.)), size(px(w), px(h)));
            assert_eq!(extent(b, 999.), want);
        }
    }
}
