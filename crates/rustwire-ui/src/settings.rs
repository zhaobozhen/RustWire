use crate::{
    format::*,
    library::{self, Batch},
    skin::*,
    state::{Desktop, Page, Transfer},
};
use gpui::{prelude::*, *};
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
                "选择 GlassWire 备份目录".into()
            } else {
                "选择 GlassWire 数据库".into()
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
                    Ok(Err(e)) => {
                        s.transfer = Transfer::Problem(format!("无法打开文件选择器：{e}"))
                    }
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
        let task = self.progress("正在核对文件和流量分片", cx);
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
                        Err(e) => Transfer::Problem(format!("预检未通过：{e:#}")),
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
            self.transfer =
                Transfer::Problem("这批记录已撤销，请在下方的历史库中选择恢复。".into());
            cx.notify();
            return;
        }
        let root = self.library.root.clone();
        let output = library::batch_path(&root, &key);
        let task = self.progress("正在写入历史库并核对字节数", cx);
        let stop = task.stop.clone();
        let cancelled = stop.clone();
        let work = cx.background_spawn(async move {
            anyhow::ensure!(!root.as_os_str().is_empty(), "无法访问数据目录");
            std::fs::create_dir_all(&root)?;
            preview.publish(&output, &stop, |n, t| task.report(n, t))
        });
        cx.spawn_in(w, async move |this, cx| {
            let result = work.await;
            let _ = this.update_in(cx, |s, w, cx| {
                match result {
                    Ok(report) => {
                        s.transfer = Transfer::Complete(report);
                        s.toast("已核对流量", cx);
                        s.load_library(Some(s.library.root.clone()), Some(key), w, cx)
                    }
                    Err(e) => {
                        s.transfer = Transfer::Problem(if cancelled.load(Ordering::Relaxed) {
                            "导入已暂停，未发布不完整的记录。重新选择同一备份即可续传。".into()
                        } else {
                            format!("没有发布历史库：{e:#}")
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
                                "已恢复当前批次。"
                            } else {
                                "已撤销当前批次，文件保留在本地，可随时恢复。"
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
                .child(div().font_weight(FontWeight::SEMIBOLD).child("导入预览")),
        );
        let estimated = (r.rows as f64 * 150. + preview.source_bytes() as f64 * 0.1).max(256000.);
        for (label, v) in [
            (
                "时间范围",
                format!("{} 至 {}", stamp(r.start), stamp(r.end)),
            ),
            (
                "统计分片",
                format!(
                    "秒级 {} 个，30 秒级 {} 个，10 分钟级 {} 个",
                    r.shards[0], r.shards[1], r.shards[2]
                ),
            ),
            (
                "去重后",
                format!(
                    "{} 条，下载 {}，上传 {}",
                    count(r.rows),
                    size_label(r.received),
                    size_label(r.sent)
                ),
            ),
            (
                "重叠窗口",
                format!(
                    "{} 个一致，{} 个选细，{} 个选粗",
                    count(r.matched),
                    count(r.finer_wins),
                    count(r.coarser_wins)
                ),
            ),
            (
                "文件检查",
                format!(
                    "{}，跳过 {} 个孤立伴随文件",
                    if r.verified_files > 0 {
                        format!("清单 {} 项一致", r.verified_files)
                    } else {
                        "无校验清单".into()
                    },
                    r.orphan_files
                ),
            ),
            (
                "空间估算",
                format!("约 {}，请为索引和临时文件另留空间", amount(estimated)),
            ),
        ] {
            panel = panel.child(
                row()
                    .child(div().w(px(104.)).text_color(p.muted).child(label))
                    .child(v),
            );
        }
        if !preview.has_metadata() {
            panel = panel.child(label("单个统计分片不含应用名称或域名映射。", p.warning))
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
                            "校验并打开"
                        } else {
                            "确认导入"
                        })
                        .on_click(cx.listener(|s, _, w, cx| s.publish(w, cx))),
                )
                .child(
                    p.button("cancel-preview", false)
                        .child("取消")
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
            Transfer::Idle => {}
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
                                        "正在停止…"
                                    } else {
                                        "取消"
                                    })
                                    .on_click(cx.listener(|s, _, _, cx| {
                                        s.transfer.stop();
                                        cx.notify()
                                    })),
                            ),
                    )
                    .child(
                        div().h(px(4.)).rounded_full().bg(p.stroke).child(
                            div()
                                .h_full()
                                .rounded_full()
                                .bg(p.accent)
                                .w(relative(pct as f32 / 100.)),
                        ),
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
                        .child(
                            p.glyph("dismiss", I::X, "关闭提示", false)
                                .on_click(cx.listener(|s, _, _, cx| {
                                    s.clear_job(cx);
                                    cx.notify()
                                })),
                        ),
                );
            }
            Transfer::Confirm(b) => {
                let batch = b.clone();
                body = body
                    .child(div().child(format!(
                        "撤销 {} 至 {} 的导入？该批次会从统计中移除，文件仍可恢复。",
                        date(b.bounds.0),
                        date(b.bounds.1)
                    )))
                    .child(
                        row()
                            .gap(px(8.))
                            .child(p.button("withdraw", true).child("确认撤销").on_click(
                                cx.listener(move |s, _, w, cx| {
                                    s.toggle_batch(batch.clone(), w, cx)
                                }),
                            ))
                            .child(p.button("leave", false).child("保留").on_click(cx.listener(
                                |s, _, _, cx| {
                                    s.clear_job(cx);
                                    cx.notify()
                                },
                            ))),
                    );
            }
        }
        body
    }
    pub fn settings(&self, p: Skin, width: f32, cx: &mut Context<Self>) -> impl IntoElement {
        let empty = self.current.is_none();
        let busy = self.transfer.working() || self.loading;
        let title = row()
            .gap(px(9.))
            .child(icon(I::Database, 18.).text_color(p.accent))
            .child(
                div()
                    .font_weight(FontWeight::SEMIBOLD)
                    .text_size(px(15.))
                    .child("GlassWire 历史数据"),
            );
        let actions = row()
            .gap(px(10.))
            .when(busy, |s| s.opacity(0.5))
            .child(
                p.primary("pick-dir")
                    .child(icon(I::FolderOpen, 16.))
                    .child("选择备份目录")
                    .on_click(cx.listener(|s, _, w, cx| s.choose(true, w, cx))),
            )
            .child(
                p.button("pick-file", false)
                    .bg(p.raised)
                    .border_color(p.stroke)
                    .child("选择数据库文件")
                    .on_click(cx.listener(|s, _, w, cx| s.choose(false, w, cx))),
            )
            .when(width > 770., |s| {
                s.child(label(
                    "支持拖入目录、统计分片或 RustWire .sqlite 副本",
                    p.muted,
                ))
            });
        let mut source = p
            .panel()
            .flex()
            .flex_col()
            .gap(px(12.))
            .p(px(18.))
            .flex_shrink_0();
        if matches!(
            self.transfer,
            Transfer::Idle | Transfer::Problem(_) | Transfer::Complete(_)
        ) {
            source = source
                .child(title)
                .child(div().text_color(p.muted).child(
                    "选择或拖入含 glasswire.db 和 stats 的静态备份。原件只读，导入后可离线查看。",
                ))
                .child(actions);
        }
        if !matches!(self.transfer, Transfer::Idle) {
            source = source.child(self.jobs(p, cx));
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
                            .child("本机历史库"),
                    )
                    .child(fill_space())
                    .child(
                        p.glyph("refresh", I::RefreshCw, "刷新批次", false)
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
            list = list.child(label("暂无已导入的记录", p.muted))
        }
        for (i, b) in self.library.batches.iter().enumerate() {
            let selected = self.current.as_ref().is_some_and(|a| a.key == b.key);
            let open = b.clone();
            let toggle = b.clone();
            list = list.child(p.line()).child(
                row()
                    .gap(px(8.))
                    .child(sq(if selected { p.teal } else { p.muted }))
                    .child(format!("{} 至 {}", date(b.bounds.0), date(b.bounds.1)))
                    .child(label(amount(b.size as f64), p.muted))
                    .when(width > 850., |s| {
                        s.child(label(format!("批次 {}", &b.key[..8]), p.muted))
                    })
                    .child(fill_space())
                    .when(!b.withdrawn, |s| {
                        let s = if let crate::monitor::Origin::Archive(file) = b.origin.clone() {
                            s.child(
                                p.glyph(
                                    ("copy-archive", i),
                                    I::Download,
                                    "保存独立历史副本",
                                    false,
                                )
                                .on_click(cx.listener(
                                    move |s, _, _, cx| s.export_archive(file.clone(), cx),
                                )),
                            )
                        } else {
                            s
                        };
                        s.child(
                            p.button(("use", i), selected)
                                .child(if selected { "查看" } else { "打开" })
                                .on_click(cx.listener(move |s, _, w, cx| {
                                    if !busy {
                                        s.activate(open.clone(), w, cx);
                                        s.change_page(Page::History, w, cx);
                                        s.save(cx)
                                    }
                                })),
                        )
                    })
                    .child(
                        p.button(("toggle", i), false)
                            .child(if b.withdrawn { "恢复" } else { "撤销" })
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
            list = list.child(label(
                format!(
                    "{} 个文件格式不兼容或已损坏，未载入。",
                    self.library.skipped
                ),
                p.warning,
            ))
        }
        let path = self.library.root.to_string_lossy().into_owned();
        list = list.child(
            row()
                .gap(px(6.))
                .child(label(path.clone(), p.muted).truncate().flex_1())
                .child(
                    p.glyph("copy-location", I::Copy, "复制数据目录", false)
                        .on_click(cx.listener(move |s, _, _, cx| {
                            cx.write_to_clipboard(ClipboardItem::new_string(path.clone()));
                            s.toast("已复制", cx);
                            cx.notify()
                        })),
                ),
        );
        let mut appearance = row()
            .gap(px(4.))
            .child(icon(I::Monitor, 18.).text_color(p.accent))
            .child(
                div()
                    .pl(px(6.))
                    .font_weight(FontWeight::MEDIUM)
                    .child("外观"),
            )
            .child(fill_space());
        for (i, title) in ["跟随系统", "浅色", "深色"].into_iter().enumerate() {
            appearance = appearance.child(
                p.button(("theme", i), self.prefs.theme == i)
                    .child(title)
                    .on_click(cx.listener(move |s, _, w, cx| s.update_theme(i, w, cx))),
            );
        }
        let display = p
            .panel()
            .flex()
            .flex_col()
            .p(px(18.))
            .gap(px(10.))
            .flex_shrink_0()
            .child(appearance)
            .child(p.line())
            .child(
                row()
                    .gap(px(4.))
                    .child(icon(I::PanelLeft, 18.).text_color(p.accent))
                    .child(div().pl(px(6.)).child("导航位置"))
                    .when(width <= 826., |s| {
                        s.child(label("窗口宽度 ≤ 850 时使用顶部", p.muted))
                    })
                    .child(fill_space())
                    .children(["顶部", "侧边"].into_iter().enumerate().map(|(i, name)| {
                        p.button(("nav-place", i), self.prefs.side == (i == 1))
                            .child(name)
                            .on_click(cx.listener(move |s, _, w, cx| {
                                if s.prefs.side != (i == 1) {
                                    s.toggle_side(w, cx)
                                }
                            }))
                    })),
            );
        let heading = row()
            .gap(px(10.))
            .child(
                div()
                    .text_size(px(23.))
                    .line_height(px(32.))
                    .font_weight(FontWeight::SEMIBOLD)
                    .child(if empty {
                        "开始使用 RustWire"
                    } else {
                        "设置"
                    }),
            )
            .child(fill_space())
            .when(!empty, |s| {
                s.child(
                    p.button("return-history", false)
                        .child(icon(I::ArrowLeft, 15.))
                        .child("返回历史")
                        .on_click(cx.listener(|s, _, w, cx| s.change_page(Page::History, w, cx))),
                )
            });
        let monitor = self.service_line(p, width, cx);
        let monitor_first = matches!(self.transfer, Transfer::Idle);
        let content = col()
            .w_full()
            .max_w(px(920.))
            .px(px(8.))
            .py(px(15.))
            .gap(px(14.))
            .flex_shrink_0()
            .child(heading)
            .children(if monitor_first {
                [monitor, source]
            } else {
                [source, monitor]
            })
            .child(list)
            .when(cfg!(windows) || self.monitor.available, |panel| {
                panel.child(self.data_panel(p, width, cx))
            })
            .child(display)
            .child(
                div()
                    .text_size(px(12.))
                    .text_color(p.muted)
                    .child(crate::SHORTCUT_HELP),
            );
        div()
            .relative()
            .flex_1()
            .min_h_0()
            .child(
                col()
                    .id("settings-scroll")
                    .overflow_y_scroll()
                    .items_center()
                    .size_full()
                    .track_scroll(&self.settings_scroll)
                    .child(content),
            )
            .child(
                gpui_component::scroll::Scrollbar::vertical(&self.settings_scroll)
                    .viewport_from_layout(),
            )
    }
}
