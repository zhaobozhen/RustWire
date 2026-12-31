//! One procedural mark for the title bar, Windows ICO and macOS ICNS.
//! The tile is 100 units wide with (0,0) at its center.
use std::f32::consts::{FRAC_1_SQRT_2, SQRT_2};

/// The filled tile spans 824 units of the 1024-unit macOS icon canvas.
const MAC_SCALE: f32 = 824. / 1024.;

/// Signed inset along the nearest axis, positive inside the tile. Each
/// corner is two reflected cubic Beziers. In distances from the two straight
/// edges the first half has controls (L,0), (C,0), (2D,0), (D,D).
/// Its normal coordinate is D*t^3, giving zero curvature on the straight.
/// At the diagonal the tangent is (-3D,3D) and reflection preserves signed
/// curvature, so both joins are G2. Inverting this monotone half avoids
/// approximating the corner with short segments or a circular arc.
fn inset(x: f32, y: f32) -> f32 {
    const L: f32 = 36.;
    const C: f32 = 20.5;
    const D: f32 = 6.65;
    let a = x.abs();
    let b = y.abs();
    let near = 50. - a.max(b);
    let far = 50. - a.min(b);
    if far >= L {
        return near;
    }
    // Parameterize by the difference of the two edge distances to get
    // a well-conditioned distance even outside the antialiased edge.
    let difference = far - near;
    if difference >= L {
        return near;
    }
    let mut t = 1. - difference / L;
    for _ in 0..3 {
        let u = 1. - t;
        let curve = u * (L * u * u + 3. * C * t * u + 6. * D * t * t);
        let slope = 3. * ((C - L) * u * u + 2. * (2. * D - C) * u * t - 2. * D * t * t);
        t -= (curve - difference) / slope;
    }
    near - D * t * t * t
}

type Color = [f32; 3];
const WHITE: Color = [249., 252., 255.];
const SLATE: Color = [103., 115., 130.];
const INK: Color = [12., 19., 32.];
const GLASS: Color = [67., 106., 255.];
const ULTRAMARINE: Color = [46., 56., 211.];

fn mix(a: Color, b: Color, f: f32) -> Color {
    let t = f.clamp(0., 1.);
    std::array::from_fn(|i| a[i] + (b[i] - a[i]) * t)
}

/// The same two inks appear on both sides of the lens. Small renditions
/// use four rows instead of five so individual dots remain distinguishable.
fn grid(x: f32, y: f32, small: bool) -> Color {
    let (step, mid, radius) = if small {
        (20.25, 1.5, 5.5)
    } else {
        (14.8, 2., 4.65)
    };
    let i = (x / step + mid).round();
    let j = (y / step + mid).round();
    let dx = x - (i - mid) * step;
    let dy = y - (j - mid) * step;
    if i < 0. || j < 0. || i > mid * 2. || j > mid * 2. || dx * dx + dy * dy > radius * radius {
        return mix(
            [22., 26., 34.],
            [40., 45., 54.],
            (48. - y - x * 0.15) * 0.01,
        );
    }
    let index = (i as i32, j as i32);
    let bright = if small {
        matches!(index, (1, 1) | (2, 1) | (1, 2) | (3, 2) | (1, 3))
    } else {
        matches!(
            index,
            (1, 1) | (1, 2) | (2, 1) | (3, 1) | (4, 1) | (3, 3) | (1, 4)
        )
    };
    if bright { WHITE } else { SLATE }
}

fn steel(t: f32) -> Color {
    let shine = 0.63 - 0.26 * t + 0.24 * (t * 8. + 0.55).sin() + 0.19 * (t * 4.3 - 0.2).cos();
    mix([42., 57., 76.], WHITE, shine)
}

// Coordinates along and perpendicular to the handle.
fn handle(s: f32, t: f32, r: f32, tip: f32, grip: f32) -> Option<Color> {
    if s < r {
        return None;
    }
    let start = r + 4.4;
    if s < start && t.abs() < grip * 0.58 {
        return Some(steel(t / (grip * 0.6)));
    }
    let edge = t.hypot(s - s.clamp(start + 1.95, tip));
    let depth = grip - edge;
    if depth < 0. || s < start {
        return None;
    }
    let across = t / grip;
    if s <= start + 1.95 {
        return Some(steel(across));
    }
    let shade = mix([12., 9., 73.], ULTRAMARINE, 1. - 0.68 * across);
    let shine = (-((across + 0.41) * 3.85).powi(2)).exp();
    let surface = mix(shade, [205., 220., 255.], shine * 0.53 - 0.18 * across);
    let bevel = mix(surface, INK, (1. - depth / 1.1) * 0.46);
    let end = mix(bevel, INK, (s - tip) / grip * 0.36);
    Some(mix(end, WHITE, 0.36 * (1. - depth / 0.6)))
}

fn bezel(a: f32, b: f32, u: f32) -> Color {
    let sweep = 0.57 - 0.14 * a + 0.22 * (b * 7.7).cos() + 0.18 * (a * 7.25 + 0.2).sin();
    let enamel = mix([23., 24., 115.], [117., 143., 255.], sweep);
    if u < 0.19 {
        mix(enamel, [220., 232., 255.], 0.46 - a * 0.52)
    } else if u < 0.62 {
        mix(ULTRAMARINE, enamel, 0.58 - 0.49 * a - (u - 0.19) * 0.42)
    } else if u < 0.86 {
        mix([21., 19., 95.], ULTRAMARINE, 0.4 - 0.47 * a)
    } else {
        mix([6., 8., 55.], GLASS, 0.35 + 0.55 * a)
    }
}

fn mark(x: f32, y: f32, small: bool) -> Color {
    let (center, r, rim, grip, zoom) = if small {
        (0., 28.5, 6.45, 7.0, 1.14)
    } else {
        (-7.4, 28.85, 4.8, 5.7, 1.43)
    };
    let dx = x - center;
    let dy = y - center;
    let dist = (dx * dx + dy * dy).sqrt();
    let s = (dx + dy) * FRAC_1_SQRT_2;
    let t = (dy - dx) * FRAC_1_SQRT_2;
    if dist > r {
        let tip = (31.45 - center) * SQRT_2;
        if let Some(c) = handle(s, t, r, tip, grip) {
            return c;
        }
        let body = grid(x, y, small);
        let shadow = (dx - 0.55).hypot(dy - 2.4) - r;
        let handle_shadow = (t - 0.95).hypot(s - s.clamp(r + 4., tip + 2.)) - grip;
        let softness = shadow.min(handle_shadow).max(0.) / 4.5;
        return mix(body, [0.; 3], 0.56 * (-softness * softness).exp());
    }
    let a = s / r;
    let b = -t / r;
    let u = (r - dist) / rim;
    if u < 1. {
        return bezel(a, b, u);
    }

    // Re-sample the underlying grid through the glass, easing the
    // magnification at the rim. The clear face has one soft reflection.
    let edge = dist / (r - rim);
    let factor = (1. + 0.065 * edge.powi(4)) / zoom;
    let base = grid(center + dx * factor, center + dy * factor, small);
    let wash = mix([21., 21., 127.], GLASS, 0.52 + 0.57 * a - 0.23 * b);
    let mut c = mix(base, wash, if base == WHITE { 0.016 } else { 0.45 });
    c = mix(c, INK, (0.32 - 0.23 * a) * edge.powi(7));
    c = mix(c, GLASS, (0.8 + 0.7 * a) * edge.powi(15));
    let glare = (0.47 + 0.36 * b - 0.79 * edge - a).clamp(0., 1.);
    c = mix(c, WHITE, glare * 0.33);
    let reflection = (-0.48 * (r - rim) + 0.19 * dx - 0.005 * dx * dx - dy + 0.18).clamp(0., 0.36);
    c = mix(c, WHITE, 0.4 * reflection * (1. - edge.powi(8)));
    let glint = (1. - ((edge - 0.88) * 23.).abs()).max(0.);
    mix(c, WHITE, glint * 0.96 * (-a * 1.2 - 0.27).max(0.))
}

fn pixel(x: f32, y: f32, small: bool, mac: bool) -> [u8; 4] {
    let d = inset(x, y);
    if d < 0. {
        if !mac {
            return [0; 4];
        }
        let q = (1. + inset(x, y - 1.1) / 5.2).clamp(0., 1.);
        return [0, 0, 0, (q * q * 45.).round() as u8];
    }
    let c = mark(x, y, small);
    let [r, g, b] = mix(
        c,
        WHITE,
        (1. - d / 1.1).max(0.).powi(2) * (0.105 - 0.0017 * y),
    );
    [b.round() as u8, g.round() as u8, r.round() as u8, 255]
}

/// Return top-down, straight-alpha BGRA. Average in premultiplied space
/// before converting back so transparent edge samples never darken a rim.
pub fn bgra(size: usize, mac: bool) -> Vec<u8> {
    let scale = if mac { MAC_SCALE } else { 1. };
    let small = size as f32 * scale < 23.;
    let samples: usize = if size <= 64 {
        8
    } else if size <= 256 {
        4
    } else {
        2
    };
    let step = 100. / (size as f32 * scale);
    let mut out = Vec::with_capacity(size * size * 4);
    for y in 0..size {
        for x in 0..size {
            let mut sum = [0u32; 4];
            for sy in 0..samples {
                for sx in 0..samples {
                    let coord = |n: usize, i: usize| {
                        (n as f32 - size as f32 / 2. + (i as f32 + 0.5) / samples as f32) * step
                    };
                    let color = pixel(coord(x, sx), coord(y, sy), small, mac);
                    let alpha = u32::from(color[3]);
                    for i in 0..3 {
                        sum[i] += u32::from(color[i]) * alpha;
                    }
                    sum[3] += alpha;
                }
            }
            let alpha = sum[3].max(1);
            let n = (samples * samples) as u32;
            out.extend([
                ((sum[0] + alpha / 2) / alpha) as u8,
                ((sum[1] + alpha / 2) / alpha) as u8,
                ((sum[2] + alpha / 2) / alpha) as u8,
                ((sum[3] + n / 2) / n) as u8,
            ]);
        }
    }
    out
}
#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn mac_tile_has_the_platform_margins_and_continuous_corners() {
        // At 256px, the macOS tile is about 206px wide. Measure the
        // silhouette at half coverage to exclude its translucent shadow.
        let pixels = bgra(256, true);
        let alpha = |x: usize, y: usize| pixels[(y * 256 + x) * 4 + 3];
        let edge = |y| (0..128).find(|&x| alpha(x, y) >= 128).unwrap();
        assert_eq!(edge(128), 25);
        assert!((38..=40).contains(&(0..128).find(|&i| alpha(i, i) >= 128).unwrap()));
        assert!(alpha(0, 0) == 0 && alpha(255, 255) == 0);
        for i in 0..256 {
            assert_eq!(alpha(128, i) >= 128, alpha(i, 128) >= 128);
        }
        // Vanishing transverse curvature at the transition to the flat edge.
        for h in [0.5, 0.25, 0.125] {
            let f = |t: f32| inset(14. + t, 50.);
            assert!((f(h) - 2. * f(0.) + f(-h)).abs() / (h * h) < 0.001);
        }
    }

    #[test]
    fn every_representation_keeps_the_white_matrix_and_blue_lens() {
        for size in [16, 20, 24, 32, 40, 48, 64, 96, 128, 256] {
            for mac in [false, true] {
                let pixels = bgra(size, mac);
                assert_eq!(pixels.len(), size * size * 4);
                let px = pixels.as_chunks::<4>().0;
                assert!(
                    px.iter().any(|&[b, g, r, a]| b > 140
                        && b > r.saturating_add(68)
                        && b > g
                        && a == 255)
                );
                assert!(
                    px.iter()
                        .any(|&[b, g, r, a]| b > 190 && g > 175 && r > 175 && a == 255)
                );
                assert!(px.iter().all(|p| p[3] > 0 || p == &[0; 4]));
                assert_eq!(px[size * size / 2 + size / 2][3], 255);
            }
        }
    }
}
