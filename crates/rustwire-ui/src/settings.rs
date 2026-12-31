use crate::strings::{common, settings as text};
use crate::{
    format::*,
    library::{self, Batch},
    skin::*,
    state::{Desktop, Page, Transfer},
};
use gpui::{prelude::*, *};
use gpui_component::{Disableable, switch::Switch};
use gpui_kit_assets::IconName as I;
use rustwire_glasswire::{Cancel, Preview, prepare};
use std::{
    path::PathBuf,
    sync::{
        Arc,
        atomic::{AtomicUsize, Ordering},
    },
    time::Duration,
};

/// Only a shape sample inside the preference button. Both choices use
/// the same drawing path and the same inputs as each other.
fn curve_preview(smooth: bool, ink: Hsla) -> impl IntoElement {
    canvas(
        |_, _, _| (),
        move |b, _, w, _| {
            let mut samples = [rustwire_core::Sample::default(); 8];
            for (i, rx) in [1., 2., 6., 3., 2., 8., 4., 2.].into_iter().enumerate() {
                samples[i] = rustwire_core::Sample {
                    time: i as i64,
                    end: i as i64 + 1,
                    rx,
                    observed: 1,
                    intervals: 1,
                    ..Default::default()
                };
            }
            crate::chart::Curve {
                range: (0, 8),
                ceiling: 9.,
                smooth,
            }
            .paint(w, b, &samples, ink, true);
        },
    )
    .w(px(33.))
    .h(px(14.))
    .flex_shrink_0()
}

#[derive(Clone)]
struct Progress {
    value: Arc<AtomicUsize>,
    stop: Cancel,
}
impl Progress {
    fn report(&self, n: usize, total: usize) {
        self.value.store(n * 100 / total.max(1), Ordering::Relaxed)
    }
}

impl Desktop {
    pub fn choose_data(&mut self, path: PathBuf, w: &Window, cx: &mut Context<Self>) {
        if path
            .extension()
            .is_some_and(|s| s.eq_ignore_ascii_case("sqlite"))
        {
            self.load_archive(path, w, cx)
        } else {
            self.preflight(path, cx)
        }
    }
    pub fn choose(&mut self, directory: bool, w: &mut Window, cx: &mut Context<Self>) {
        if self.transfer.working() || self.loading {
            return;
        }
        self.change_page(Page::Settings, w, cx);
        self.clear_job(cx);
        let prompt = cx.prompt_for_paths(PathPromptOptions {
            files: !directory,
            directories: directory,
            multiple: false,
            prompt: Some(if directory {
                text::CHOOSE_DIRECTORY.into()
            } else {
                text::CHOOSE_DATABASE.into()
            }),
        });
        cx.spawn_in(w, async move |this, cx| {
            let result = prompt.await;
            let _ = this.update_in(cx, |s, w, cx| {
                match result {
                    Ok(Ok(Some(paths))) => {
                        if let Some(path) = paths.into_iter().next() {
                            s.choose_data(path, w, cx)
                        }
                    }
                    Ok(Err(e)) => s.transfer = Transfer::Problem(text::picker_failed(e)),
                    _ => (),
                }
                cx.notify()
            });
        })
        .detach()
    }
    fn progress(&mut self, label: &'static str, cx: &mut Context<Self>) -> Progress {
        let value = Arc::new(AtomicUsize::new(0));
        let stop = Cancel::default();
        self.transfer = Transfer::Working {
            label,
            progress: value.clone(),
            stop: stop.clone(),
        };
        let check = value.clone();
        cx.spawn(async move |this, cx| {
            loop {
                cx.background_executor()
                    .timer(Duration::from_millis(150))
                    .await;
                let active = this.update(cx, |s, cx| {
                    if let Transfer::Working { progress, .. } = &s.transfer
                        && Arc::ptr_eq(&check, progress)
                    {
                        cx.notify();
                        true
                    } else {
                        false
                    }
                });
                if !matches!(active, Ok(true)) {
                    break;
                }
            }
        })
        .detach();
        cx.notify();
        Progress { value, stop }
    }
    pub fn preflight(&mut self, path: PathBuf, cx: &mut Context<Self>) {
        if self.transfer.working() {
            return;
        }
        self.settings_scroll.set_offset(Point::default());
        let task = self.progress(text::CHECKING, cx);
        let stop = task.stop.clone();
        let cancelled = stop.clone();
        let work =
            cx.background_spawn(async move { prepare(&path, &stop, |n, t| task.report(n, t)) });
        cx.spawn(async move |this, cx| {
            let result = work.await;
            let _ = this.update(cx, |s, cx| {
                s.transfer = if cancelled.load(Ordering::Relaxed) {
                    Transfer::Idle
                } else {
                    match result {
                        Ok(v) => Transfer::Ready(Box::new(v)),
                        Err(e) => Transfer::Problem(text::preflight_failed(e)),
                    }
                };
                cx.notify()
            });
        })
        .detach()
    }
    pub(crate) fn publish(&mut self, w: &Window, cx: &mut Context<Self>) {
        if !matches!(self.transfer, Transfer::Ready(_)) {
            return;
        }
        let Transfer::Ready(preview) = std::mem::take(&mut self.transfer) else {
            unreachable!()
        };
        let key = preview.fingerprint().to_owned();
        if self
            .library
            .batches
            .iter()
            .any(|b| b.key == key && b.withdrawn)
        {
            self.transfer = Transfer::Problem(text::WITHDRAWN.into());
            cx.notify();
            return;
        }
        let root = self.library.root.clone();
        let output = library::batch_path(&root, &key);
        let task = self.progress(text::WRITING, cx);
        let stop = task.stop.clone();
        let cancelled = stop.clone();
        let work = cx.background_spawn(async move {
            anyhow::ensure!(!root.as_os_str().is_empty(), text::UNAVAILABLE);
            std::fs::create_dir_all(&root)?;
            preview.publish(&output, &stop, |n, t| task.report(n, t))
        });
        cx.spawn_in(w, async move |this, cx| {
            let result = work.await;
            let _ = this.update_in(cx, |s, w, cx| {
                match result {
                    Ok(report) => {
                        s.transfer = Transfer::Complete(report);
                        s.toast(text::VERIFIED, cx);
                        s.load_library(Some(s.library.root.clone()), Some(key), w, cx)
                    }
                    Err(e) => {
                        s.transfer = Transfer::Problem(if cancelled.load(Ordering::Relaxed) {
                            text::PAUSED.into()
                        } else {
                            text::publish_failed(e)
                        })
                    }
                }
                cx.notify();
            });
        })
        .detach()
    }
    pub(crate) fn toggle_batch(&mut self, batch: Batch, w: &Window, cx: &mut Context<Self>) {
        if self.transfer.working() {
            return;
        }
        self.busy = false;
        let restore = batch.withdrawn;
        let key = batch.key.clone();
        let work = cx.background_spawn(async move { library::toggle(&batch) });
        self.loading = true;
        cx.spawn_in(w, async move |this, cx| {
            let result = work.await;
            let _ = this.update_in(cx, |s, w, cx| {
                s.loading = false;
                match result {
                    Ok(()) => {
                        s.transfer = Transfer::Complete(
                            if restore {
                                text::RESTORED
                            } else {
                                text::WITHDRAWN_DONE
                            }
                            .into(),
                        );
                        s.load_library(Some(s.library.root.clone()), restore.then_some(key), w, cx)
                    }
                    Err(e) => s.transfer = Transfer::Problem(e.to_string()),
                }
                cx.notify()
            });
        })
        .detach();
        cx.notify()
    }

    fn preview(&self, preview: &Preview, p: Skin, cx: &mut Context<Self>) -> Div {
        let r = preview.report();
        let mut panel = col().gap(px(8.)).child(
            row()
                .gap(px(8.))
                .child(icon(I::Database, 16.).text_color(p.accent))
                .child(div().font_weight(FontWeight::SEMIBOLD).child(text::PREVIEW)),
        );
        let estimated = (r.rows as f64 * 150. + preview.source_bytes() as f64 * 0.1).max(256000.);
        for (label, v) in [
            (text::RANGE, common::range(stamp(r.start), stamp(r.end))),
            (
                text::SHARDS,
                text::shard_count(r.shards[0], r.shards[1], r.shards[2]),
            ),
            (
                text::DEDUPLICATED,
                text::dedup_totals(count(r.rows), size_label(r.received), size_label(r.sent)),
            ),
            (
                text::OVERLAP,
                text::overlap_totals(count(r.matched), count(r.finer_wins), count(r.coarser_wins)),
            ),
            (
                text::FILES,
                text::file_totals(
                    if r.verified_files > 0 {
                        text::manifest(r.verified_files)
                    } else {
                        text::NO_MANIFEST.to_owned()
                    },
                    r.orphan_files,
                ),
            ),
            (text::SPACE, text::estimate(amount(estimated))),
        ] {
            panel = panel.child(
                row()
                    .child(div().w(px(104.)).text_color(p.muted).child(label))
                    .child(v),
            );
        }
        if !preview.has_metadata() {
            panel = panel.child(label(text::SINGLE_PART, p.warning))
        }
        let exists = self
            .library
            .batches
            .iter()
            .any(|b| b.key == preview.fingerprint());
        panel.child(
            row()
                .gap(px(8.))
                .child(
                    p.primary("commit-import")
                        .child(if exists {
                            text::VERIFY_OPEN
                        } else {
                            text::CONFIRM_IMPORT
                        })
                        .on_click(cx.listener(|s, _, w, cx| s.publish(w, cx))),
                )
                .child(
                    p.button("cancel-preview", false)
                        .child(common::CANCEL)
                        .on_click(cx.listener(|s, _, _, cx| {
                            s.clear_job(cx);
                            cx.notify()
                        })),
                ),
        )
    }
    fn jobs(&self, p: Skin, cx: &mut Context<Self>) -> Div {
        let mut body = col().gap(px(10.));
        match &self.transfer {
            Transfer::Idle | Transfer::Import => {}
            Transfer::Ready(v) => body = body.child(self.preview(v, p, cx)),
            Transfer::Working {
                label: title,
                progress,
                stop,
            } => {
                let pct = progress.load(Ordering::Relaxed).min(100);
                let cancelled = stop.load(Ordering::Relaxed);
                body = body
                    .child(
                        row()
                            .gap(px(8.))
                            .child(icon(I::Clock, 16.))
                            .child(*title)
                            .child(fill_space())
                            .child(label(format!("{pct}%"), p.accent))
                            .child(
                                p.button("pause", false)
                                    .child(if cancelled {
                                        text::STOPPING
                                    } else {
                                        common::CANCEL
                                    })
                                    .on_click(cx.listener(|s, _, _, cx| {
                                        s.transfer.stop();
                                        cx.notify()
                                    })),
                            ),
                    )
                    .child(
                        track(p.stroke, [(pct as f32 / 100., p.accent)])
                            .w_full()
                            .h(px(4.)),
                    );
            }
            Transfer::Complete(text) | Transfer::Problem(text) => {
                let error = matches!(self.transfer, Transfer::Problem(_));
                body = body.child(
                    row()
                        .items_start()
                        .gap(px(8.))
                        .pt(px(4.))
                        .child(
                            icon(
                                if error {
                                    I::CircleAlert
                                } else {
                                    I::CircleCheck
                                },
                                17.,
                            )
                            .text_color(if error {
                                p.warning
                            } else {
                                p.up_text
                            }),
                        )
                        .child(
                            div()
                                .flex_1()
                                .min_w_0()
                                .text_size(px(13.))
                                .child(text.clone()),
                        )
                        .child(p.glyph("dismiss", I::X, text::DISMISS, false).on_click(
                            cx.listener(|s, _, _, cx| {
                                s.clear_job(cx);
                                cx.notify()
                            }),
                        )),
                );
            }
            Transfer::Confirm(b) => {
                let batch = b.clone();
                body = body
                    .child(div().child(text::withdraw_prompt(date(b.bounds.0), date(b.bounds.1))))
                    .when(self.cloud.publishing(), |s| {
                        s.child(
                            div()
                                .text_color(p.warning)
                                .child("撤销会更新下次发布的历史，旧密文不会自动删除。"),
                        )
                    })
                    .child(
                        row()
                            .gap(px(8.))
                            .child(
                                p.button("withdraw", true)
                                    .child(text::CONFIRM_WITHDRAW)
                                    .on_click(cx.listener(move |s, _, w, cx| {
                                        s.toggle_batch(batch.clone(), w, cx)
                                    })),
                            )
                            .child(p.button("leave", false).child(text::KEEP).on_click(
                                cx.listener(|s, _, _, cx| {
                                    s.clear_job(cx);
                                    cx.notify()
                                }),
                            )),
                    );
            }
        }
        body
    }
    fn import_page(&self, p: Skin, width: f32, cx: &mut Context<Self>) -> Div {
        let busy = self.transfer.working() || self.loading;
        let title = row()
            .gap(px(9.))
            .child(icon(I::Database, 18.).text_color(p.accent))
            .child(
                div()
                    .font_weight(FontWeight::SEMIBOLD)
                    .text_size(px(15.))
                    .child(text::GLASSWIRE),
            )
            .child(fill_space())
            .child(
                p.glyph("close-import", I::X, common::CLOSE_DETAIL, false)
                    .on_click(cx.listener(|s, _, _, cx| {
                        s.clear_job(cx);
                        cx.notify();
                    })),
            );
        let actions = row()
            .gap(px(10.))
            .when(busy, |s| s.opacity(DISABLED_OPACITY))
            .child(
                p.primary("pick-dir")
                    .child(icon(I::FolderOpen, 16.))
                    .child(text::CHOOSE_FOLDER)
                    .on_click(cx.listener(|s, _, w, cx| s.choose(true, w, cx))),
            )
            .child(
                p.secondary("pick-file")
                    .child(text::CHOOSE_FILE)
                    .on_click(cx.listener(|s, _, w, cx| s.choose(false, w, cx))),
            )
            .when(width > 770., |s| s.child(label(text::DROP_HINT, p.muted)));
        let mut source = p
            .panel()
            .flex()
            .flex_col()
            .gap(px(12.))
            .p(px(18.))
            .flex_shrink_0();
        if matches!(
            self.transfer,
            Transfer::Import | Transfer::Problem(_) | Transfer::Complete(_)
        ) {
            source = source
                .child(title)
                .child(div().text_color(p.muted).child(text::SOURCE_HINT))
                .child(actions);
        }
        if !matches!(self.transfer, Transfer::Import) {
            let id = match self.transfer {
                Transfer::Confirm(_) => "confirm",
                Transfer::Ready(_) => "preview",
                Transfer::Working { .. } => "progress",
                _ => "result",
            };
            source = source.child(self.jobs(p, cx).relative().with_animation(
                id,
                crate::motion::appear(),
                |body, t| body.opacity(t).top(px((1. - t) * 6.)),
            ));
        }
        let show_list = matches!(
            self.transfer,
            Transfer::Import | Transfer::Complete(_) | Transfer::Problem(_)
        );
        if !show_list || (self.library.batches.is_empty() && self.library.skipped == 0) {
            return col().child(source);
        }
        let mut list = p
            .panel()
            .flex()
            .flex_col()
            .p(px(18.))
            .gap(px(10.))
            .flex_shrink_0()
            .child(
                row()
                    .gap(px(9.))
                    .child(icon(I::HardDrive, 18.).text_color(p.accent))
                    .child(
                        div()
                            .font_weight(FontWeight::SEMIBOLD)
                            .text_size(px(15.))
                            .child(text::LOCAL_LIBRARY),
                    )
                    .child(fill_space())
                    .child(
                        p.glyph("refresh", I::RefreshCw, text::RELOAD_BATCHES, false)
                            .on_click(cx.listener(|s, _, w, cx| {
                                if !s.transfer.working() {
                                    s.load_library(
                                        (!s.library.root.as_os_str().is_empty())
                                            .then(|| s.library.root.clone()),
                                        None,
                                        w,
                                        cx,
                                    )
                                }
                            })),
                    ),
            );
        if self.library.batches.is_empty() {
            list = list.child(label(text::EMPTY_LIBRARY, p.muted))
        }
        for (i, b) in self.library.batches.iter().enumerate() {
            let toggle = b.clone();
            list = list.child(p.line()).child(
                row()
                    .gap(px(8.))
                    .child(dot(if b.withdrawn { p.muted } else { p.teal }))
                    .child(common::range(date(b.bounds.0), date(b.bounds.1)))
                    .child(label(amount(b.size as f64), p.muted))
                    .when(width > 850., |s| {
                        s.child(label(text::batch(&b.key[..8]), p.muted))
                    })
                    .child(fill_space())
                    .when(!b.withdrawn, |s| {
                        if let crate::monitor::Origin::Archive(file) = b.origin.clone() {
                            s.child(
                                p.glyph(("copy-archive", i), I::Download, text::SAVE_COPY, false)
                                    .on_click(cx.listener(move |s, _, _, cx| {
                                        s.export_archive(file.clone(), cx)
                                    })),
                            )
                        } else {
                            s
                        }
                    })
                    .child(
                        p.button(("toggle", i), false)
                            .child(if b.withdrawn {
                                common::RESTORE
                            } else {
                                common::WITHDRAW
                            })
                            .on_click(cx.listener(move |s, _, w, cx| {
                                if busy {
                                    return;
                                }
                                if toggle.withdrawn {
                                    s.toggle_batch(toggle.clone(), w, cx)
                                } else {
                                    s.settings_scroll.set_offset(Point::default());
                                    s.transfer = Transfer::Confirm(toggle.clone());
                                    cx.notify()
                                }
                            })),
                    ),
            );
        }
        if self.library.skipped > 0 {
            list = list.child(label(text::invalid_files(self.library.skipped), p.warning))
        }
        let path = self.library.root.to_string_lossy().into_owned();
        list = list.child(
            row()
                .gap(px(6.))
                .child(label(path.clone(), p.muted).truncate().flex_1())
                .child(
                    p.glyph("copy-location", I::Copy, text::COPY_DIRECTORY, false)
                        .on_click(cx.listener(move |s, _, _, cx| {
                            cx.write_to_clipboard(ClipboardItem::new_string(path.clone()));
                            s.toast(common::COPIED, cx);
                            cx.notify()
                        })),
                ),
        );
        col().gap(px(14.)).child(source).child(list)
    }
    pub fn settings(&self, p: Skin, width: f32, cx: &mut Context<Self>) -> impl IntoElement {
        let empty = self.current.is_none();
        let mut appearance = row()
            .gap(px(4.))
            .child(icon(I::Monitor, 18.).text_color(p.accent))
            .child(
                div()
                    .pl(px(6.))
                    .font_weight(FontWeight::MEDIUM)
                    .child(text::APPEARANCE),
            )
            .child(fill_space());
        for (i, title) in [text::SYSTEM, text::LIGHT, text::DARK]
            .into_iter()
            .enumerate()
        {
            appearance = appearance.child(
                p.button(("theme", i), self.prefs.theme == i)
                    .child(icon([I::Monitor, I::Sun, I::Moon][i], 14.))
                    .child(title)
                    .on_click(cx.listener(move |s, _, w, cx| s.update_theme(i, w, cx))),
            );
        }
        let login = &self.autostart;
        let hint = if login.busy {
            text::LOGIN_WORKING
        } else {
            login.notice.unwrap_or(text::LOGIN_HINT)
        };
        let autostart = row()
            .h(px(30.))
            .gap(px(4.))
            .child(icon(I::Power, 18.).text_color(p.accent))
            .child(
                div()
                    .pl(px(6.))
                    .font_weight(FontWeight::MEDIUM)
                    .child(text::AUTOSTART),
            )
            .child(
                label(
                    hint,
                    if login.notice.is_some() {
                        p.warning
                    } else {
                        p.muted
                    },
                )
                .ml(px(8.))
                .flex_1()
                .min_w_0()
                .truncate(),
            )
            .when_some(login.enabled, |line, enabled| {
                line.child(
                    Switch::new("login-start")
                        .accessibility_label(text::AUTOSTART)
                        .checked(enabled)
                        .disabled(login.busy)
                        .on_change(cx.listener(|s, enabled: &bool, _, cx| {
                            s.sync_autostart(Some(*enabled), cx);
                        })),
                )
            })
            .when(login.enabled.is_none() && !login.busy, |line| {
                line.child(
                    p.glyph("login-retry", I::RefreshCw, common::REFRESH, false)
                        .on_click(cx.listener(|s, _, _, cx| s.sync_autostart(None, cx))),
                )
            });
        let display =
            p.panel()
                .flex()
                .flex_col()
                .p(px(18.))
                .gap(px(10.))
                .flex_shrink_0()
                .child(autostart)
                .child(p.line())
                .child(appearance)
                .child(p.line())
                .child({
                    use crate::strings::chart;
                    row()
                        .gap(px(4.))
                        .child(icon(I::ChartSpline, 18.).text_color(p.accent))
                        .child(div().pl(px(6.)).child(chart::STYLE))
                        .when(width > 800., |line| {
                            line.child(label(chart::SMOOTHING_HINT, p.muted).ml(px(8.)))
                        })
                        .child(fill_space())
                        .children([chart::SMOOTH, chart::RAW].into_iter().enumerate().map(
                            |(i, title)| {
                                let raw = i == 1;
                                let active = self.prefs.raw_curve == raw;
                                let ink = if active { p.accent } else { p.muted };
                                p.button(("curve-style", i), active)
                                    .child(curve_preview(!raw, ink))
                                    .child(title)
                                    .on_click(cx.listener(move |s, _, _, cx| {
                                        if s.prefs.raw_curve != raw {
                                            s.prefs.raw_curve = raw;
                                            s.save(cx);
                                            cx.notify();
                                        }
                                    }))
                            },
                        ))
                })
                .child(p.line())
                .child(
                    row()
                        .gap(px(4.))
                        .child(icon(I::Activity, 18.).text_color(p.accent))
                        .child(div().pl(px(6.)).child(text::MOTION))
                        .when(width > 800., |line| {
                            line.child(label(text::MOTION_HINT, p.muted).ml(px(8.)))
                        })
                        .child(fill_space())
                        .children(
                            [text::SYSTEM, text::MOTION_OFF]
                                .into_iter()
                                .enumerate()
                                .map(|(i, name)| {
                                    let off = i == 1;
                                    p.button(("motion", i), self.prefs.reduce_motion == off)
                                        .child(name)
                                        .on_click(cx.listener(move |s, _, _, cx| {
                                            if s.prefs.reduce_motion != off {
                                                s.prefs.reduce_motion = off;
                                                s.sync_motion_preference(cx);
                                                s.save(cx);
                                                cx.notify();
                                            }
                                        }))
                                }),
                        ),
                )
                .child(p.line())
                .child(
                    row()
                        .gap(px(4.))
                        .child(icon(I::PanelLeft, 18.).text_color(p.accent))
                        .child(div().pl(px(6.)).child(text::NAVIGATION))
                        .when(width <= 826., |s| s.child(label(text::NARROW, p.muted)))
                        .child(fill_space())
                        .children([text::TOP, text::SIDE].into_iter().enumerate().map(
                            |(i, name)| {
                                p.button(("nav-place", i), self.prefs.side == (i == 1))
                                    .child(name)
                                    .on_click(cx.listener(move |s, _, w, cx| {
                                        if s.prefs.side != (i == 1) {
                                            s.toggle_side(w, cx)
                                        }
                                    }))
                            },
                        )),
                );
        let heading = row()
            .gap(px(10.))
            .child(
                div()
                    .text_size(px(23.))
                    .line_height(px(32.))
                    .font_weight(FontWeight::SEMIBOLD)
                    .child(if empty {
                        text::WELCOME
                    } else {
                        common::SETTINGS
                    }),
            )
            .child(fill_space())
            .when(matches!(self.transfer, Transfer::Idle), |s| {
                s.child(
                    p.secondary("cloud-settings")
                        .child(icon(I::Cloud, 15.))
                        .child("历史同步")
                        .on_click(cx.listener(|s, _, w, cx| s.open_cloud(w, cx))),
                )
            })
            .when(matches!(self.transfer, Transfer::Idle), |s| {
                s.child(
                    p.secondary("import-history")
                        .child(icon(I::FolderOpen, 15.))
                        .child(text::IMPORT)
                        .on_click(cx.listener(|s, _, _, cx| {
                            s.settings_scroll.set_offset(Point::default());
                            s.transfer = Transfer::Import;
                            cx.notify();
                        })),
                )
            })
            .when(!empty, |s| {
                s.child(
                    p.button("return-history", false)
                        .child(icon(I::ArrowLeft, 15.))
                        .child(text::BACK_TO_HISTORY)
                        .on_click(cx.listener(|s, _, w, cx| s.change_page(Page::History, w, cx))),
                )
            });

        let content = col()
            .w_full()
            .max_w(px(920.))
            .px(px(8.))
            .py(px(15.))
            .gap(px(14.))
            .flex_shrink_0()
            .child(heading);
        let content = if !matches!(self.transfer, Transfer::Idle) {
            content.child(self.import_page(p, width, cx))
        } else {
            content
                .child(self.service_line(p, width, cx))
                .when(cfg!(windows) || self.monitor.available, |panel| {
                    panel.child(self.data_panel(p, width, cx))
                })
                .child(display)
                .child(
                    div()
                        .text_size(px(12.))
                        .text_color(p.muted)
                        .child(crate::SHORTCUT_HELP),
                )
        };
        p.scroll_column(
            &self.settings_scroll,
            col().id("settings-scroll").items_center().child(content),
        )
        .flex_1()
    }
}
