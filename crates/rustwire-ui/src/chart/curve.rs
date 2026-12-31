use super::{Sample, pos, rect};
use gpui::{Bounds, Hsla, PathBuilder, Pixels, Window, point, px};

pub(crate) struct Curve {
    pub range: (i64, i64),
    pub ceiling: f64,
    pub smooth: bool,
}

fn joined(first: &Sample, second: &Sample) -> bool {
    first.end == second.time
        && [first, second].iter().all(|sample| {
            sample.end - sample.time == sample.observed
                && (sample.observed == 1 || sample.intervals > 1)
        })
}

fn smoothed(values: &[f64], index: usize, peak: f64) -> f64 {
    let value = values[index];
    if values.len() < 3 || value == peak || index == 0 || index + 1 == values.len() {
        return value;
    }
    if value == 0. && (values[index - 1] == 0. || values[index + 1] == 0.) {
        return 0.;
    }
    let mut sum = 0.;
    let mut weights = 0.;
    for (offset, weight) in [(-2, 1.), (-1, 4.), (0, 6.), (1, 4.), (2, 1.)] {
        if let Some(sample) = index
            .checked_add_signed(offset)
            .and_then(|position| values.get(position))
        {
            sum += weight * sample;
            weights += weight;
        }
    }
    let filtered = sum / weights;
    if value > filtered && value > peak * 0.45 {
        filtered + (value - filtered) * ((value / peak - 0.45) / 0.55)
    } else {
        filtered
    }
}

fn tangent(previous: (f32, f32), current: (f32, f32), next: (f32, f32)) -> f32 {
    let left = (current.1 - previous.1) / (current.0 - previous.0).max(0.001);
    let right = (next.1 - current.1) / (next.0 - current.0).max(0.001);
    if left * right <= 0. {
        0.
    } else {
        2. * left * right / (left + right)
    }
}

impl Curve {
    pub fn paint(
        &self,
        window: &mut Window,
        bounds: Bounds<Pixels>,
        samples: &[Sample],
        color: Hsla,
        inbound: bool,
    ) {
        let width = f32::from(bounds.size.width);
        let height = f32::from(bounds.size.height);
        if width < 1. || height < 1. || self.ceiling <= 0. {
            return;
        }
        let horizontal = |time| pos(time, self.range) * width;
        let vertical =
            |rate: f64| (height - 1.) * (1. - (rate / self.ceiling).clamp(0., 1.) as f32);
        let location = |left, top| bounds.origin + point(px(left), px(top));
        let mut stroke = PathBuilder::stroke(px(if height < 45. { 1.1 } else { 1.6 }));
        let mut fill = PathBuilder::fill();
        let points = samples
            .iter()
            .filter(|sample| {
                sample.end > sample.time && sample.time < self.range.1 && sample.end > self.range.0
            })
            .collect::<Vec<_>>();
        let value = |sample: &&Sample| if inbound { sample.rx } else { sample.tx };
        let mut has_fill = false;
        for run in points.chunk_by(|left, right| joined(left, right)) {
            if !self.smooth || run.len() < 2 {
                let mut start = true;
                for sample in run {
                    let left = horizontal(sample.time);
                    let right = horizontal(sample.end).max(left + 0.8).min(width);
                    let top = vertical(value(sample));
                    if start {
                        stroke.move_to(location(left, top));
                        start = false;
                    } else {
                        stroke.line_to(location(left, top));
                    }
                    stroke.line_to(location(right, top));
                    rect(
                        window,
                        bounds,
                        left,
                        top,
                        right - left,
                        height - top,
                        crate::skin::chart_fill(color, false),
                    );
                }
                continue;
            }
            let values = run.iter().map(value).collect::<Vec<_>>();
            let peak = values.iter().copied().fold(0_f64, f64::max);
            let first = horizontal(run[0].time);
            let last = horizontal(run[run.len() - 1].end);
            let mut knots = Vec::with_capacity(run.len() + 2);
            knots.push((first, vertical(values[0])));
            for (index, sample) in run.iter().enumerate() {
                let center = (horizontal(sample.time) + horizontal(sample.end)) * 0.5;
                knots.push((center, vertical(smoothed(&values, index, peak))));
            }
            knots.push((last, vertical(values[values.len() - 1])));
            let origin = location(first, knots[0].1);
            stroke.move_to(origin);
            fill.move_to(location(first, height));
            fill.line_to(origin);
            let mut slope = 0.;
            for index in 1..knots.len() {
                let previous = knots[index - 1];
                let current = knots[index];
                let next_slope = knots
                    .get(index + 1)
                    .map_or(0., |next| tangent(previous, current, *next));
                let offset = (current.0 - previous.0) / 3.;
                let left = location(previous.0 + offset, previous.1 + slope * offset);
                let right = location(current.0 - offset, current.1 - next_slope * offset);
                let end = location(current.0, current.1);
                stroke.cubic_bezier_to(end, left, right);
                fill.cubic_bezier_to(end, left, right);
                slope = next_slope;
            }
            fill.line_to(location(last, height));
            fill.close();
            has_fill = true;
        }
        if has_fill && let Ok(path) = fill.build() {
            window.paint_path(path, crate::skin::chart_fill(color, true));
        }
        if !points.is_empty()
            && let Ok(path) = stroke.build()
        {
            window.paint_path(path, color);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn smoothing_reduces_jitter_without_hiding_the_peak_or_raising_silence() {
        let values = [20., 24., 18., 23., 17., 21., 19., 96., 0., 0., 0.];
        let result = (0..values.len())
            .map(|index| smoothed(&values, index, 96.))
            .collect::<Vec<_>>();
        let roughness = |items: &[f64]| {
            items
                .windows(2)
                .map(|pair| (pair[1] - pair[0]).abs())
                .sum::<f64>()
        };
        assert!(roughness(&result[..5]) < roughness(&values[..5]) * 0.4);
        assert_eq!(result[7], 96.);
        assert_eq!(&result[8..], &[0., 0., 0.]);
        assert_eq!(tangent((0., 1.), (1., 12.), (2., 1.)), 0.);
    }

    #[test]
    fn no_bridge_across_missing_or_coarse_windows() {
        let first = Sample {
            time: 1,
            end: 2,
            observed: 1,
            intervals: 1,
            ..Default::default()
        };
        assert!(joined(
            &first,
            &Sample {
                time: 2,
                end: 3,
                ..first
            }
        ));
        assert!(!joined(
            &first,
            &Sample {
                time: 3,
                end: 4,
                ..first
            }
        ));
        assert!(!joined(
            &first,
            &Sample {
                time: 2,
                end: 32,
                observed: 30,
                ..first
            }
        ));
        assert!(!joined(
            &first,
            &Sample {
                time: 2,
                end: 32,
                observed: 27,
                intervals: 27,
                ..first
            }
        ));
    }
}
