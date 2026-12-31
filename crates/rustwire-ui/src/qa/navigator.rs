//! Compare the actual draw input to the moving viewport before mouse-up.
use super::{Desktop, left, settle};
use gpui::*;
use std::{
    fmt::Write,
    path::Path,
    time::{Duration, Instant},
};

pub(super) async fn exercise(
    cx: &mut AsyncWindowContext,
    entity: &Entity<Desktop>,
    folder: &Path,
) -> String {
    let mut report = String::new();
    let native = std::env::var("RUSTWIRE_QA_VIEW").as_deref() == Ok("service-navigator");
    if native {
        for _ in 0..100 {
            if cx.update(|_, app| entity.read(app).is_native()).unwrap() {
                break;
            }
            cx.background_executor()
                .timer(Duration::from_millis(40))
                .await;
        }
        if !cx.update(|_, app| entity.read(app).is_native()).unwrap() {
            return "FAIL isolated service was not ready\n".to_string();
        }
    }
    cx.update(|_, app| {
        entity.update(app, |s, cx| {
            s.preset(if native { 60 } else { 7 * 86400 }, cx)
        })
    })
    .unwrap();
    settle(cx, entity).await;
    for _ in 0..100 {
        if cx
            .update(|_, app| !entity.read(app).overview.is_empty())
            .unwrap()
        {
            break;
        }
        cx.background_executor()
            .timer(Duration::from_millis(20))
            .await;
    }
    let (rect, start, span, extent) = cx
        .update(|w, app| {
            w.refresh();
            w.draw(app).clear(app);
            let s = entity.read(app);
            let (lo, hi) = s.viewport();
            let (a, z) = s.view.bounds;
            (
                s.overview_rect.get(),
                ((lo - a) + (hi - a)) as f32 / (2. * (z - a) as f32),
                hi - lo,
                (a, z),
            )
        })
        .unwrap();
    let at = |x: f32| point(rect.left() + rect.size.width * x, rect.center().y);
    cx.update(|w, app| {
        w.simulate_mouse_move(at(start), app);
        w.dispatch_event(
            PlatformInput::MouseDown(MouseDownEvent {
                position: at(start),
                button: MouseButton::Left,
                click_count: 1,
                ..Default::default()
            }),
            app,
        );
    })
    .unwrap();
    let mut aligned = 0;
    let mut times = Vec::new();
    let mut last = None;
    let begin = Instant::now();
    for i in 1..=30 {
        let mut position = at(start - i as f32 * 0.019);
        if i > 25 {
            position.y -= px(38.);
        }
        let (time, requested, plot, visible) = cx
            .update(|w, app| {
                let now = Instant::now();
                w.dispatch_event(
                    PlatformInput::MouseMove(MouseMoveEvent {
                        position,
                        pressed_button: Some(MouseButton::Left),
                        ..Default::default()
                    }),
                    app,
                );
                w.refresh();
                w.draw(app).clear(app);
                let s = entity.read(app);
                let view = s.plot();
                (
                    now.elapsed().as_micros(),
                    s.viewport(),
                    view.range,
                    view.points
                        .iter()
                        .any(|p| p.end > view.range.0 && p.time < view.range.1 && p.intervals > 0),
                )
            })
            .unwrap();
        times.push(time);
        if plot == requested && visible && last != Some(plot) {
            aligned += 1;
        }
        last = Some(plot);
        writeln!(
            report,
            "move={i} draw_us={time} viewport={requested:?} plot={plot:?} visible={visible}"
        )
        .unwrap();
        cx.background_executor()
            .timer(Duration::from_millis(8))
            .await;
    }
    let elapsed = begin.elapsed().as_millis();
    times.sort_unstable();
    writeln!(
        report,
        "{} aligned={aligned}/30 elapsed_ms={elapsed} median_draw_us={} p95_draw_us={}",
        if aligned == 30 { "PASS" } else { "FAIL" },
        times[15],
        times[28]
    )
    .unwrap();
    // Capture a held frame outside the timed loop. Only the synthetic
    // navigator fixture reaches this code.
    cx.update(|w, app| {
        use image::GenericImageView;
        w.refresh();
        w.draw(app).clear(app);
        let image = w.render_to_image().unwrap();
        let size = w.viewport_size();
        let scale = w.scale_factor();
        image
            .view(
                0,
                0,
                ((f32::from(size.width) * scale).round() as u32).min(image.width()),
                ((f32::from(size.height) * scale).round() as u32).min(image.height()),
            )
            .to_image()
            .save(folder.join("held.png"))
            .unwrap();
    })
    .unwrap();
    let release = at(0.25) - point(px(0.), px(38.));
    let released = Instant::now();
    cx.update(|w, app| {
        w.dispatch_event(
            PlatformInput::MouseUp(MouseUpEvent {
                position: release,
                button: MouseButton::Left,
                click_count: 1,
                ..Default::default()
            }),
            app,
        );
    })
    .unwrap();
    settle(cx, entity).await;
    let exact = cx
        .update(|_, app| {
            let s = entity.read(app);
            let v = &s.view;
            let expected = extent.0 + (extent.1 - extent.0) / 4 - span / 2;
            s.nav_drag.is_none()
                && s.preview.is_none()
                && !s.busy
                && s.error.is_empty()
                && !s.monitor.follow
                && s.filter.start.abs_diff(expected) <= 2
                && s.filter.end - s.filter.start == span
                && v.range.0 <= s.filter.start
                && v.range.1 >= s.filter.end
                && v.rx > 0
                && v.points.iter().map(|p| p.bytes_in).sum::<i64>() == v.rx
                && v.points.iter().map(|p| p.bytes_out).sum::<i64>() == v.tx
                && !v.rows.is_empty()
        })
        .unwrap();
    writeln!(
        report,
        "{} final pointer and exact totals; settle_ms={}",
        if exact { "PASS" } else { "FAIL" },
        released.elapsed().as_millis()
    )
    .unwrap();
    let original = cx.update(|_, app| entity.read(app).view.range).unwrap();
    let position = |time| at((time - extent.0) as f32 / (extent.1 - extent.0) as f32);
    for (edge, target, resize_left) in [(original.0, 0.09, true), (original.1, 0.41, false)] {
        cx.update(|w, app| left(w, app, position(edge), at(target), 1))
            .unwrap();
        settle(cx, entity).await;
        let ok = cx
            .update(|_, app| {
                let s = entity.read(app);
                let (a, z) = s.view.range;
                !s.busy
                    && s.error.is_empty()
                    && s.preview.is_none()
                    && s.nav_drag.is_none()
                    && if resize_left {
                        a < original.0 && z == original.1
                    } else {
                        z > original.1 && a < original.0
                    }
            })
            .unwrap();
        writeln!(
            report,
            "{} resize left={resize_left}",
            if ok { "PASS" } else { "FAIL" }
        )
        .unwrap();
    }
    // A later, explicit range change must supersede pending preview work.
    cx.update(|w, app| {
        left(w, app, at(0.25), at(0.52), 1);
        entity.update(app, |s, cx| s.preset(300, cx));
    })
    .unwrap();
    settle(cx, entity).await;
    cx.background_executor()
        .timer(Duration::from_millis(160))
        .await;
    let latest = cx
        .update(|_, app| {
            let s = entity.read(app);
            let last = s.current.as_ref().unwrap().bounds.1;
            s.preview.is_none()
                && s.view.range.1.abs_diff(last) <= 2
                && s.view.range.1 - s.view.range.0 == 300
                && s.view.covered == 300
        })
        .unwrap();
    writeln!(
        report,
        "{} latest request wins",
        if latest { "PASS" } else { "FAIL" }
    )
    .unwrap();
    report
}
