use super::{data::Summary, geo::Location};
use crate::{skin::WorldInk as Ink, strings::common};
use gpui::*;
use std::sync::Arc;

type Pos = Point<Pixels>;
type Area = Bounds<Pixels>;

pub(super) fn project(rect: Area, location: Location) -> Pos {
    let (x, y) = location.normalized();
    rect.origin + point(rect.size.width * x, rect.size.height * y)
}

pub(super) fn unproject(rect: Area, at: Pos) -> Option<Location> {
    if rect.is_empty() || !rect.contains(&at) {
        return None;
    }
    Some(Location::from_map(
        f32::from(at.x - rect.left()) / f32::from(rect.size.width),
        f32::from(at.y - rect.top()) / f32::from(rect.size.height),
    ))
}

fn dot(w: &mut Window, at: Pos, r: f32, ink: Hsla) {
    let radius = px(r);
    w.paint_quad(
        fill(Bounds::centered_at(at, size(radius * 2., radius * 2.)), ink).corner_radii(radius),
    );
}

fn length(v: Pos) -> f32 {
    f32::from(v.x).hypot(f32::from(v.y))
}

#[derive(Debug, Copy, Clone)]
struct ArcLine {
    from: Pos,
    left: Pos,
    right: Pos,
    to: Pos,
}

impl ArcLine {
    fn new(rect: Area, from: Pos, to: Pos, lane: f32) -> Self {
        let delta = to - from;
        let distance = length(delta);
        let (left, right) = if distance < 12. {
            // Same reference point, e.g. a small city-state. A loop makes
            // both directions visible without moving the endpoint itself.
            let dy = if from.y < rect.center().y { 1. } else { -1. };
            let radius = 31. + lane;
            (
                from + point(px(-radius), px(radius * dy)),
                to + point(px(radius), px(radius * dy)),
            )
        } else {
            let sign = if delta.x < px(0.) { -1. } else { 1. };
            let normal = point(delta.y, -delta.x) * (sign / distance);
            let bow = (distance.sqrt() * 5.2)
                .min(distance * 0.65)
                .min(f32::from(rect.size.height) * 0.36);
            let control = |t| {
                let p: Pos = from + delta * t + normal * (bow + lane);
                point(
                    p.x.clamp(rect.left() + px(1.), rect.right() - px(1.)),
                    p.y.max(rect.top() + px(4.)),
                )
            };
            (control(0.32), control(0.68))
        };
        Self {
            from,
            left,
            right,
            to,
        }
    }

    fn at(self, t: f32) -> Pos {
        let u = 1. - t;
        self.from * (u * u * u)
            + self.left * (3. * u * u * t)
            + self.right * (3. * u * t * t)
            + self.to * (t * t * t)
    }

    fn reserve(self, near: &mut Vec<Pos>) {
        // Set labels against the full arc rather than a moving marker so
        // they remain still as traffic passes underneath.
        let steps = ((length(self.to - self.from) / 8.).ceil() as usize).clamp(10, 200);
        near.extend((1..steps).map(|i| self.at(i as f32 / steps as f32)));
    }

    fn stroke(self, w: &mut Window, width: f32, color: Hsla) {
        let mut builder = PathBuilder::stroke(px(width));
        builder.move_to(self.from);
        builder.cubic_bezier_to(self.to, self.left, self.right);
        if let Ok(path) = builder.build() {
            w.paint_path(path, color);
        }
    }

    fn marker(self, w: &mut Window, phase: Option<f32>, upload: bool, ink: Hsla) {
        let t = travel(phase.unwrap_or(0.55), upload);
        let head = self.at(t);
        let dir = if upload { 1. } else { -1. };
        let delta =
            self.at((t + dir * 0.01).clamp(0., 1.)) - self.at((t - dir * 0.01).clamp(0., 1.));
        let forward = delta * (1. / length(delta).max(0.01));
        let normal = point(forward.y, -forward.x);
        if phase.is_some() {
            // The wake follows the same cubic curve; spacing is in screen
            // pixels so a transoceanic path doesn't get a much longer tail.
            let step = (0.036 / length(delta).max(0.1)).min(0.02);
            for i in (1..=12).rev() {
                let at = t - dir * step * i as f32;
                if (0. ..=1.).contains(&at) {
                    let a = 1. - i as f32 / 13.;
                    dot(w, self.at(at), 0.65 + a * 1.3, ink.opacity(a * 0.76));
                }
            }
            dot(w, head, 7., ink.opacity(0.12));
            dot(w, head, 4.5, ink.opacity(0.2));
        }
        let mut arrow = PathBuilder::fill();
        arrow.move_to(head + forward * 4.8);
        arrow.line_to(head - forward * 3.8 + normal * 3.35);
        arrow.line_to(head - forward * 2.2);
        arrow.line_to(head - forward * 3.8 - normal * 3.35);
        arrow.close();
        if let Ok(path) = arrow.build() {
            w.paint_path(path, ink);
        }
    }
}

// A monotone eased cycle with nonzero velocity at both ends. Incoming
// traffic travels from the remote marker back to this computer.
fn travel(phase: f32, upload: bool) -> f32 {
    let t = phase - 0.065 * (phase * std::f32::consts::TAU).sin();
    if upload { t } else { 1. - t }
}

pub(super) struct Scene {
    pub ink: Ink,
    pub land: Option<Arc<RenderImage>>,
    pub sky: Option<Arc<RenderImage>>,
    pub origin: Option<Location>,
    pub data: Arc<Summary>,
    pub focus: Option<&'static str>,
    pub motion: Option<f32>,
    pub current: bool,
}

impl Scene {
    pub fn draw(&self, rect: Area, w: &mut Window, cx: &mut App) {
        if rect.size.width < px(16.) || rect.size.height < px(16.) {
            return;
        }
        w.with_content_mask(Some(ContentMask { bounds: rect }), |w| {
            w.paint_quad(fill(rect, self.ink.halo));
            for layer in [&self.sky, &self.land].into_iter().flatten() {
                let _ = w.paint_image(rect, rect, Default::default(), layer.clone(), 0, false);
            }
            let grid = self.ink.quiet.opacity(0.065);
            for i in 1..12 {
                let at = rect.origin + point(rect.size.width * (i as f32 / 12.), px(0.));
                w.paint_quad(fill(bounds(at, size(px(0.7), rect.size.height)), grid));
            }
            for i in 1..6 {
                let at = rect.origin + point(px(0.), rect.size.height * (i as f32 / 6.));
                w.paint_quad(fill(bounds(at, size(rect.size.width, px(0.7))), grid));
            }
            let mut near = Vec::with_capacity(512);
            if let Some(origin) = self.origin {
                self.routes(rect, project(rect, origin), &mut near, w);
            }
            self.labels(rect, &near, w, cx);
        });
    }

    fn routes(&self, rect: Area, from: Pos, near: &mut Vec<Pos>, w: &mut Window) {
        for (i, route) in self.data.routes.iter().enumerate().rev() {
            let selected = self.focus == Some(route.country.code);
            let faded = !selected && self.focus.is_some();
            if i >= super::MAX_ARCS && !selected {
                continue;
            }
            let to = project(rect, route.at);
            ArcLine::new(rect, from, to, 0.).reserve(near);
            if !self.current || !route.moving() {
                ArcLine::new(rect, from, to, 0.).stroke(
                    w,
                    if selected { 1.45 } else { 0.85 },
                    self.ink.quiet.opacity(if selected {
                        0.87
                    } else if faded {
                        0.085
                    } else {
                        0.34
                    }),
                );
                continue;
            }
            let both = route.rx > 0 && route.tx > 0;
            let code = route.country.code.as_bytes();
            let seed = (u32::from(code[0]) * 41 + u32::from(code[1]) * 17) % 97;
            for (upload, speed, ink) in [
                (true, route.tx, self.ink.up),
                (false, route.rx, self.ink.down),
            ] {
                if speed == 0 {
                    continue;
                }
                let lane = if !both {
                    0.
                } else if upload {
                    -5.
                } else {
                    5.
                };
                let arc = ArcLine::new(rect, from, to, lane);
                let weight = ((speed as f32).log10() / 7.).clamp(0., 1.);
                arc.stroke(
                    w,
                    if selected { 2.3 } else { 1.15 + weight * 0.6 },
                    ink.opacity(if selected {
                        0.98
                    } else if faded {
                        0.14
                    } else {
                        0.68
                    }),
                );
                if !faded {
                    let period = 1.8 + (seed % 7) as f32 * 0.08;
                    let phase = self.motion.map(|seconds| {
                        (seconds / period + seed as f32 / 97. + if upload { 0.42 } else { 0. })
                            .fract()
                    });
                    arc.marker(w, phase, upload, ink);
                }
            }
        }
    }

    fn labels(&self, rect: Area, near: &[Pos], w: &mut Window, cx: &mut App) {
        let home = self.origin.map(|p| project(rect, p));
        let routes = &self.data.routes;
        let mut occupied = Vec::with_capacity(16);
        // Treat the inspector as occupied even during its fade-in. Move
        // neighboring labels first, then omit any that cannot fit intact.
        if let Some(route) = self.focus.and_then(|code| self.data.route(code)) {
            let at = project(rect, route.at);
            occupied.push(super::popup::placement(rect, at, route.sockets()).dilate(px(3.)));
        }
        for route in routes.iter().rev() {
            let pos = project(rect, route.at);
            let selected = self.focus == Some(route.country.code);
            let live = self.current && route.moving();
            let ink = if !live {
                self.ink.quiet
            } else if route.rx >= route.tx {
                self.ink.down
            } else {
                self.ink.up
            };
            let r = if selected {
                5.
            } else if live {
                3.8
            } else {
                2.65
            };
            if selected || live {
                dot(
                    w,
                    pos,
                    r * 2.3,
                    ink.opacity(if selected { 0.32 } else { 0.15 }),
                );
            }
            dot(w, pos, r + 1.4, self.ink.halo.opacity(0.92));
            dot(w, pos, r, ink);
        }
        if let Some(pos) = home {
            dot(w, pos, 13., self.ink.origin.opacity(0.18));
            dot(w, pos, 8., self.ink.halo);
            dot(w, pos, 6.3, self.ink.origin);
            dot(w, pos, 3., self.ink.halo);
        }
        let mut label = |at: Pos, text: SharedString, ink: Hsla| {
            let mut run = w.text_style().to_run(text.len());
            run.color = ink;
            run.font.weight = FontWeight::MEDIUM;
            let line =
                w.text_system()
                    .shape_line(text.clone(), px(12.), std::slice::from_ref(&run), None);
            let width = line.width();
            let h = px(17.);
            let mut offsets = [
                point(px(9.), px(-20.)),
                point(-width - px(9.), px(-20.)),
                point(px(9.), px(3.)),
                point(-width - px(9.), px(3.)),
                point(-width * 0.5, px(11.)),
                point(-width * 0.5, px(-28.)),
            ];
            if at.x > rect.center().x {
                offsets.swap(0, 1);
                offsets.swap(2, 3);
            }
            let mut position = None;
            let mut best = usize::MAX;
            for d in offsets {
                let area = bounds(at + d, size(width, h));
                let clearance = area.dilate(px(3.));
                if clearance.left() < rect.left()
                    || clearance.right() > rect.right()
                    || clearance.top() < rect.top()
                    || clearance.bottom() > rect.bottom()
                    || occupied.iter().any(|b: &Area| b.intersects(&clearance))
                    || home.is_some_and(|p| clearance.dilate(px(4.)).contains(&p))
                    || routes
                        .iter()
                        .any(|r| clearance.contains(&project(rect, r.at)))
                {
                    continue;
                }
                let margin = clearance.dilate(px(3.));
                let cost = near
                    .iter()
                    .filter(|p| margin.contains(p))
                    .take(best)
                    .count();
                if cost < best {
                    position = Some(area);
                    best = cost;
                    if cost == 0 {
                        break;
                    }
                }
            }
            if let Some(area) = position {
                occupied.push(area.dilate(px(3.)));
                run.color = self.ink.halo.opacity(0.95);
                let shadow = w.text_system().shape_line(text, px(12.), &[run], None);
                for offset in [
                    point(px(0.), px(1.)),
                    point(px(1.), px(0.)),
                    point(px(-1.), px(0.)),
                    point(px(0.), px(-1.)),
                ] {
                    let _ = shadow.paint(area.origin + offset, h, TextAlign::Left, None, w, cx);
                }
                let _ = line.paint(area.origin, h, TextAlign::Left, None, w, cx);
            }
        };
        if let Some(pos) = home {
            label(pos, common::LOCAL.into(), self.ink.origin);
        }
        if let Some(route) = self.focus.and_then(|code| self.data.route(code)) {
            label(
                project(rect, route.at),
                route.country.name.clone(),
                self.ink.label,
            );
        }
        let limit = if rect.size.width > px(880.) { 12 } else { 6 };
        for route in routes.iter().take(limit) {
            if self.focus != Some(route.country.code) {
                label(
                    project(rect, route.at),
                    route.country.name.clone(),
                    if self.focus.is_some() {
                        self.ink.quiet
                    } else {
                        self.ink.label
                    },
                );
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::{ArcLine, Location, length, project, travel, unproject};
    use gpui::{bounds, point, px, size};

    #[test]
    fn markers_follow_the_correct_direction_and_share_the_painted_curve() {
        let b = bounds(point(px(15.), px(50.)), size(px(1000.), px(500.)));
        let a = project(
            b,
            Location {
                lon: 122.,
                lat: 31.,
            },
        );
        let z = project(
            b,
            Location {
                lon: -98.,
                lat: 40.,
            },
        );
        let arc = ArcLine::new(b, a, z, 0.);
        assert_eq!(arc.at(travel(0., true)), a);
        assert_eq!(arc.at(travel(0., false)), z);
        assert!(arc.at(0.5).y < a.y.min(z.y));
        assert!((travel(0.25, true) - 0.25).abs() > 0.05);
        for step in 0..100 {
            let t = step as f32 / 100.;
            assert!(travel(t, true) < travel(t + 0.01, true));
            assert!(travel(t, false) > travel(t + 0.01, false));
            assert!(b.contains(&arc.at(t)));
        }
        assert!(length(ArcLine::new(b, a, a, 0.).at(0.5) - a) > 10.);
        assert!(unproject(b, point(px(0.), px(0.))).is_none());
    }
}
