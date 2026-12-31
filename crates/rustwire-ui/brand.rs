fn distance(x: f32, y: f32, line: &[(f32, f32)]) -> f32 {
    line.windows(2)
        .map(|pair| {
            let (x0, y0) = pair[0];
            let (dx, dy) = (pair[1].0 - x0, pair[1].1 - y0);
            let t = (((x - x0) * dx + (y - y0) * dy) / (dx * dx + dy * dy)).clamp(0., 1.);
            (x - (x0 + dx * t)).hypot(y - (y0 + dy * t))
        })
        .fold(f32::INFINITY, f32::min)
}

/// Top-down, straight-alpha BGRA shared by GPUI, the ICO and the ICNS.
pub fn bgra(size: usize) -> Vec<u8> {
    let down = [
        (4., 17.),
        (8., 17.),
        (12., 7.),
        (18., 24.),
        (22., 14.),
        (28., 14.),
    ];
    let up = [(4., 22.), (8., 22.), (10., 19.)];
    let tail = [(22., 9.), (28., 9.)];
    let mut result = Vec::with_capacity(size * size * 4);
    for y in 0..size {
        for x in 0..size {
            let mut sum = [0u32; 4];
            for i in 0..16 {
                let x = (x as f32 + (i % 4) as f32 / 4. + 0.125) * 32. / size as f32;
                let y = (y as f32 + (i / 4) as f32 / 4. + 0.125) * 32. / size as f32;
                let edge = ((x - 16.).abs() - 8.5)
                    .max(0.)
                    .hypot(((y - 16.).abs() - 8.5).max(0.));
                if edge > 7.5 {
                    continue;
                }
                let color = if distance(x, y, &down) < 1.6 {
                    [255, 255, 255]
                } else if distance(x, y, &up).min(distance(x, y, &tail)) < 1.2 {
                    [204, 231, 63]
                } else {
                    [173, 89, 16]
                };
                for c in 0..3 {
                    sum[c] += color[c]
                }
                sum[3] += 1;
            }
            let count = sum[3].max(1);
            result.extend([
                (sum[0] / count) as u8,
                (sum[1] / count) as u8,
                (sum[2] / count) as u8,
                (sum[3] * 255 / 16) as u8,
            ]);
        }
    }
    result
}
