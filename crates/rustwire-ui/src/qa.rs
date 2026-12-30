//! In-process GPUI snapshots for synthetic fixtures. Excluded from the shipping binary.
use crate::state::{Desktop, Page};
use gpui::*;
use std::{env, path::PathBuf, time::Duration};

pub fn window_size(default: Size<Pixels>) -> Size<Pixels> {
    let Ok(dim) = env::var("RUSTWIRE_QA_SIZE") else {
        return default;
    };
    let (w, h) = dim.split_once('x').expect("QA size WIDTHxHEIGHT");
    size(px(w.parse().unwrap()), px(h.parse().unwrap()))
}

pub fn run(entity: Entity<Desktop>, window: &mut Window, cx: &mut App) {
    let Some(folder) = env::var_os("RUSTWIRE_QA_DIR").map(PathBuf::from) else {
        return;
    };
    let scale = env::var("RUSTWIRE_QA_SCALE")
        .ok()
        .and_then(|n| n.parse::<f32>().ok())
        .unwrap_or(1.0);
    let theme = if env::var("RUSTWIRE_QA_DARK").is_ok() {
        2
    } else {
        1
    };
    let scene = env::var("RUSTWIRE_QA_VIEW").unwrap_or_default();
    let executor = cx.background_executor().clone();
    let desired = window_size(window.viewport_size());
    window.resize(desired);
    window
        .spawn(cx, async move |cx| {
            for _ in 0..250 {
                executor.timer(Duration::from_millis(80)).await;
                let ready = cx
                    .update(|_, cx| {
                        let v = entity.read(cx);
                        !v.loading && !v.busy
                    })
                    .unwrap_or(false);
                if ready {
                    break;
                }
            }
            cx.update(|window, cx| {
                entity.update(cx, |s, cx| {
                    s.prefs.theme = theme;
                    s.apply_theme(window, cx);
                    match scene.as_str() {
                        "details" => {
                            s.selected = Some(0);
                            s.panel = true;
                        }
                        "side" => s.prefs.side = true,
                        "hosts" => s.change_page(Page::Hosts, window, cx),
                        "apps" => s.change_page(Page::Apps, window, cx),
                        "settings" => s.change_page(Page::Settings, window, cx),
                        "custom" => s.begin_custom(window, cx),
                        "hover" => s.hover = Some(0.42),
                        "all" => s.preset(0, cx),
                        "drill" => {
                            let entry = s.view.rows.first().cloned();
                            s.drill(entry, window, cx)
                        }
                        _ => (),
                    }
                    cx.notify()
                })
            })
            .unwrap();
            for _ in 0..250 {
                executor.timer(Duration::from_millis(60)).await;
                let ready = cx
                    .update(|_, cx| {
                        let v = entity.read(cx);
                        !v.loading && !v.busy
                    })
                    .unwrap_or(false);
                if ready {
                    break;
                }
            }
            for _ in 0..3 {
                executor.timer(Duration::from_millis(110)).await;
                cx.update(|w, cx| {
                    w.set_scale_factor(scale);
                    w.refresh();
                    w.draw(cx).clear(cx)
                })
                .unwrap();
            }
            let capture = cx.update(|w, cx| {
                use image::GenericImageView;
                let s = entity.read(cx);
                let msg = format!(
                    "viewport={:?} scale={} plot={:?} rows={} covered={} loading={} error={}",
                    w.viewport_size(),
                    w.scale_factor(),
                    s.chart_rect.get(),
                    s.view.matches,
                    s.view.covered,
                    s.loading || s.busy,
                    !s.error.is_empty()
                );
                let image = w.render_to_image().map(|surface| {
                    let viewport = w.viewport_size();
                    surface
                        .view(
                            0,
                            0,
                            ((f32::from(viewport.width) * scale).round() as u32)
                                .min(surface.width()),
                            ((f32::from(viewport.height) * scale).round() as u32)
                                .min(surface.height()),
                        )
                        .to_image()
                });
                (image, msg)
            });
            match capture {
                Ok((Ok(image), msg)) => {
                    let path = folder.join("window.png");
                    image.save(&path).unwrap();
                    std::fs::write(folder.join("report.txt"), msg).unwrap()
                }
                Err(e) | Ok((Err(e), _)) => {
                    std::fs::write(folder.join("error.log"), format!("{e:#}")).unwrap();
                }
            }
            let _ = cx.update(|w, _| w.remove_window());
        })
        .detach();
}
