//! Timed, paired draws of the same synthetic view. Does not measure scanout.
use crate::state::Desktop;
use gpui::*;
use std::{
    fmt::Write,
    path::Path,
    time::{Duration, Instant},
};

pub(super) fn exercise(
    cx: &mut AsyncWindowContext,
    entity: &Entity<Desktop>,
    folder: &Path,
) -> String {
    use image::GenericImageView;
    let mut report = String::new();
    let epoch = Instant::now() + Duration::from_secs(2);
    let mut plain = Vec::new();
    let mut blurred = Vec::new();
    let mut observed = 0;
    let mut end_failed = false;
    let captures = std::env::var_os("RUSTWIRE_QA_FRAMES").is_some();
    let on = cx.update(|_, app| app.reduce_motion()).unwrap();
    cx.update(|_, app| app.set_reduce_motion(false)).unwrap();
    let draw =
        |cx: &mut AsyncWindowContext, ms: u64, hover: Option<f32>, capture: Option<usize>| {
            cx.update(|w, app| {
                entity.update(app, |s, cx| {
                    s.hover = hover;
                    for field in &mut s.readouts {
                        field.sample_time = Some(epoch + Duration::from_millis(ms));
                    }
                    cx.notify();
                });
                w.refresh();
                let start = Instant::now();
                w.draw(app).clear(app);
                let time = start.elapsed().as_micros();
                let changing = entity
                    .read(app)
                    .readouts
                    .iter()
                    .filter(|v| v.changing())
                    .count();
                if let Some(i) = capture {
                    let rendered = w.render_to_image().unwrap();
                    let viewport = w.viewport_size();
                    let width = (f32::from(viewport.width) * w.scale_factor()).round() as u32;
                    let height = (f32::from(viewport.height) * w.scale_factor()).round() as u32;
                    rendered
                        .view(
                            0,
                            0,
                            width.min(rendered.width()),
                            height.min(rendered.height()),
                        )
                        .to_image()
                        .save(folder.join(format!("value-{i:03}.png")))
                        .unwrap();
                }
                (time, changing)
            })
            .unwrap()
        };
    // A unit change animates both readouts. Balance the measurement order
    // while keeping the text, chart and pointer identical within each pair.
    for i in 0..132 {
        let hover = (i % 2 == 0).then_some(0.42);
        let ms = 1000 * i;
        let other = if hover.is_some() { None } else { Some(0.42) };
        let baseline_first = i % 4 >= 2;
        let baseline = baseline_first.then(|| {
            draw(cx, ms, hover, None);
            draw(cx, ms + 210, hover, None)
        });
        draw(cx, ms + 410, other, None);
        draw(cx, ms + 620, hover, None);
        let (a, active) = draw(cx, ms + 655, hover, None);
        let (b, rest) = baseline.unwrap_or_else(|| draw(cx, ms + 860, hover, None));
        if i >= 12 {
            blurred.push(a);
            plain.push(b);
            observed += usize::from(active == 2);
            end_failed |= rest != 0;
        }
    }
    let mut check = |name: &str, ok: bool| {
        writeln!(report, "{} {name}", if ok { "PASS" } else { "FAIL" }).unwrap();
    };
    check("both changed values enter focus", observed == 120);
    check("idle values clear motion", !end_failed);
    draw(cx, 133000, Some(0.37), None);
    check(
        "rapid scrubbing bypasses animation",
        draw(cx, 133015, Some(0.87), None).1 == 0,
    );
    cx.update(|_, app| app.set_reduce_motion(true)).unwrap();
    check(
        "reduced motion bypasses animation",
        draw(cx, 134000, None, None).1 == 0,
    );
    cx.update(|_, app| {
        app.set_reduce_motion(false);
        entity.update(app, |s, _| s.accent_note = "合成数据 · 读数动效预览".into());
    })
    .unwrap();
    for frame in 0..150 {
        if !captures && !matches!(frame, 0 | 30 | 31 | 32 | 33 | 35 | 39 | 120 | 149) {
            continue;
        }
        let hover = match frame / 30 {
            0 | 4 => None,
            1 => Some(0.42),
            2 => Some(0.89),
            _ => Some(0.13),
        };
        draw(cx, 135000 + (frame * 1000 / 30) as u64, hover, Some(frame));
    }
    cx.update(|_, app| {
        app.set_reduce_motion(on);
        entity.update(app, |s, _| {
            for value in &mut s.readouts {
                value.sample_time = None;
            }
        });
    })
    .unwrap();
    for (mode, mut times) in [("plain", plain), ("soft-focus", blurred)] {
        times.sort_unstable();
        writeln!(
            report,
            "{mode} frame_build_us n={} median={} p95={}",
            times.len(),
            times[times.len() / 2],
            times[times.len() * 95 / 100]
        )
        .unwrap();
    }
    report
}
