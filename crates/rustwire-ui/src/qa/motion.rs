//! Replay at a deterministic timeline; never capture a personal library.
use crate::state::{Desktop, Page};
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
    let start = Instant::now();
    let capture = std::env::var_os("RUSTWIRE_QA_FRAMES").is_some();
    let mut previous_nav = 0.;
    let mut checked = 0;
    for i in 0..=215_u64 {
        if !capture
            && !matches!(
                i,
                0 | 18
                    | 20
                    | 27
                    | 45
                    | 47
                    | 55
                    | 73
                    | 75
                    | 84
                    | 97
                    | 99
                    | 110
                    | 118
                    | 120
                    | 130
                    | 143
                    | 145
                    | 153
                    | 170
                    | 172
                    | 182
                    | 194
                    | 196
                    | 197
                    | 198
                    | 201
                    | 205
                    | 214
                    | 215
            )
        {
            continue;
        }
        cx.update(|w, app| {
            if i == 0 {
                app.set_reduce_motion(false);
            }
            if i == 214 {
                app.set_reduce_motion(true);
            }
            entity.update(app, |s, cx| {
                s.motion.sample_time = Some(start + Duration::from_micros(i * 1_000_000 / 30));
                match i {
                    0 => {
                        s.accent_note = "合成数据 · 动效预览".into();
                        s.change_page(Page::History, w, cx);
                    }
                    18 => s.change_page(Page::Apps, w, cx),
                    45 => s.select_row(Some(0), cx),
                    73 => s.back(w, cx),
                    97 => s.change_page(Page::Hosts, w, cx),
                    118 => {
                        s.change_page(Page::History, w, cx);
                        s.dimension(false, w, cx);
                    }
                    143 => s.begin_custom(w, cx),
                    170 => s.back(w, cx),
                    194 => s.change_page(Page::Apps, w, cx),
                    197 => s.change_page(Page::History, w, cx),
                    214 => s.change_page(Page::Hosts, w, cx),
                    215 => {
                        s.change_page(Page::History, w, cx);
                        s.dimension(false, w, cx);
                        s.sync_motion_preference(cx);
                    }
                    _ => (),
                }
                cx.notify();
            });
            w.refresh();
            w.draw(app).clear(app);
        })
        .unwrap();
        for _ in 0..100 {
            let ready = cx
                .update(|_, app| {
                    let s = entity.read(app);
                    !s.busy && (!s.panel || s.detail.is_some())
                })
                .unwrap();
            if ready {
                break;
            }
            cx.background_executor()
                .timer(Duration::from_millis(8))
                .await;
        }
        let (progress, running, ok, image) = cx
            .update(|w, app| {
                w.refresh();
                w.draw(app).clear(app);
                let s = entity.read(app);
                let render = capture || matches!(i, 20 | 47 | 75 | 145 | 172);
                (
                    s.motion.frame,
                    s.motion.running,
                    !s.loading && !s.busy && s.error.is_empty() && !s.is_native(),
                    render.then(|| {
                        use image::GenericImageView;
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
                    }),
                )
            })
            .unwrap();
        if let Some(image) = image {
            image
                .save(folder.join(format!("frame-{i:03}.png")))
                .unwrap();
        }
        let mid = |x: f32| x > 0. && x < 1.;
        let verify = match i {
            20 => Some((
                "chart and tab move together",
                mid(progress.nav) && mid(progress.graph),
            )),
            27 => Some((
                "chart settles without oscillation",
                !running && progress.nav == 1. && progress.graph == 0.,
            )),
            47 => Some(("inspector opens", mid(progress.inspector))),
            55 => Some(("inspector fully open", !running && progress.inspector == 1.)),
            75 => Some(("escape collapses inspector", mid(progress.inspector))),
            84 => Some(("inspector closed", !running && progress.inspector == 0.)),
            99 => Some(("host ranking changes", mid(progress.ranking))),
            145 => Some(("calendar opens", mid(progress.picker))),
            153 => Some(("calendar settled", !running && progress.picker == 1.)),
            172 => Some(("calendar closes", mid(progress.picker))),
            182 => Some(("calendar dismissed", !running && progress.picker == 0.)),
            197 => Some((
                "reverse before end",
                progress.nav >= previous_nav && mid(progress.nav),
            )),
            198 => Some(("follow reverse direction", progress.nav < previous_nav)),
            205 => Some(("reverse settled", !running && progress.nav == 0.)),
            214 => Some((
                "reduced motion jumps to target",
                !running && progress.nav == 2. && progress.graph == 0.,
            )),
            _ => None,
        };
        if let Some((name, valid)) = verify {
            checked += 1;
            writeln!(
                report,
                "{} {name}",
                if valid && ok { "PASS" } else { "FAIL" }
            )
            .unwrap();
        }
        previous_nav = progress.nav;
    }
    assert_eq!(checked, 15);
    report
}
