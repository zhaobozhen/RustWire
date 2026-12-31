use super::{Connections, Snapshot};
use crate::strings::{common, macos as text};
use crate::{
    format::*,
    skin::*,
    state::{Desktop, Page},
};
use gpui::{prelude::*, *};
use gpui_component::scroll::Scrollbar;
use gpui_kit_assets::IconName as I;
use rustwire_collector::macos::{MacObserver, Observation, ProcessSample};
use std::{
    collections::HashSet,
    io,
    sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
    },
};

#[derive(Clone, PartialEq)]
pub(super) struct Scope {
    pub pid: u32,
    pub created: u64,
    pub name: String,
}

impl Scope {
    fn from_sample(sample: &ProcessSample) -> Self {
        let name = sample
            .app
            .path
            .rsplit('/')
            .next()
            .filter(|name| !name.is_empty())
            .unwrap_or(&sample.label);
        Self {
            pid: sample.app.pid,
            created: sample.app.created,
            name: name.into(),
        }
    }
}

#[derive(Default)]
pub(super) struct Session {
    observer: MacObserver,
    stop: Arc<AtomicBool>,
    pub scope: Option<Scope>,
    pub processes: Vec<ProcessSample>,
    pub show: bool,
    viewport: std::ops::Range<usize>,
    order: Vec<usize>,
    selected: Option<Scope>,
    sort: usize,
    reverse: bool,
    scroll: UniformListScrollHandle,
}

impl Session {
    pub fn cancel(&mut self) {
        self.stop.store(true, Ordering::Release);
        self.observer = MacObserver::default();
    }

    pub fn filter(&mut self, query: &str, table: &Snapshot) {
        self.order.clear();
        if !self.show {
            return;
        }
        let needle = query.to_lowercase();
        let matches = table
            .rows
            .iter()
            .filter(|row| !needle.is_empty() && row.matches(query))
            .map(|row| row.key.pid)
            .collect::<HashSet<_>>();
        for (index, sample) in self.processes.iter().enumerate() {
            if needle.is_empty()
                || matches.contains(&sample.app.pid)
                || sample.label.to_lowercase().contains(&needle)
                || sample.app.path.to_lowercase().contains(&needle)
                || needle
                    .strip_prefix("pid:")
                    .unwrap_or(&needle)
                    .parse::<u32>()
                    == Ok(sample.app.pid)
            {
                self.order.push(index);
            }
        }
        if self.selected.as_ref().is_some_and(|selected| {
            !self.order.iter().any(|index| {
                let process = &self.processes[*index].app;
                process.pid == selected.pid && process.created == selected.created
            })
        }) {
            self.selected = None;
        }
        self.order.sort_by(|left, right| {
            let first = &self.processes[*left];
            let second = &self.processes[*right];
            let score = |row: &ProcessSample| {
                row.speed.map(|speed| match self.sort {
                    3 => speed.rx,
                    4 => speed.tx,
                    _ => speed.total(),
                })
            };
            if matches!(self.sort, 0 | 3 | 4) && first.speed.is_some() != second.speed.is_some() {
                return second.speed.is_some().cmp(&first.speed.is_some());
            }
            let compare = match self.sort {
                1 => first.app.pid.cmp(&second.app.pid),
                2 => second.sockets.cmp(&first.sockets),
                5 => first.label.cmp(&second.label),
                _ => score(second).cmp(&score(first)),
            };
            (if self.reverse {
                compare.reverse()
            } else {
                compare
            })
            .then_with(|| first.app.pid.cmp(&second.app.pid))
        });
    }

    fn row(&self, index: usize) -> Option<&ProcessSample> {
        self.processes.get(*self.order.get(index)?)
    }
}

impl Connections {
    pub fn stop_observing(&mut self, cx: &mut App) {
        self.map.release(cx);
        self.cancel();
        let options = self.options.clone();
        let query = self.query.clone();
        let seq = self.seq;
        *self = Self {
            options,
            query,
            seq,
            ..Default::default()
        };
    }

    pub(crate) fn apply_snapshot(&mut self, result: io::Result<Observation>) {
        match result {
            Ok(observation) => {
                let has_rates = observation.table.rows.iter().any(|row| row.bytes.is_some());
                self.mac.processes = observation.processes;
                self.replace(observation.table, has_rates);
                self.updated = observation.at;
            }
            Err(error) => {
                self.mac.processes.clear();
                self.mac.selected = None;
                self.replace(Snapshot::default(), false);
                self.updated = 0;
                self.fault = Some(match error.kind() {
                    io::ErrorKind::InvalidData => text::NETTOP_INVALID,
                    io::ErrorKind::PermissionDenied => text::NETTOP_DENIED,
                    io::ErrorKind::NotFound => text::NETTOP_MISSING,
                    io::ErrorKind::TimedOut => text::NETTOP_TIMEOUT,
                    io::ErrorKind::FileTooLarge => text::NETTOP_TOO_LARGE,
                    _ => text::NETTOP_RETRY,
                });
            }
        }
    }

    pub(crate) fn in_process_view(&self) -> bool {
        self.mac.show
    }

    pub(crate) fn process_paths(&self) -> impl Iterator<Item = &str> {
        let visible = &self.mac.viewport;
        let start = visible.start.saturating_sub(4);
        let end = if visible.is_empty() {
            32
        } else {
            visible.end + 8
        };
        self.picked
            .iter()
            .map(|row| &row.app)
            .chain((start..end).filter_map(|index| {
                if self.mac.show {
                    return self.mac.row(index).map(|row| &row.app);
                }
                let row = match *self.visible.get(index)? {
                    super::Item::Header(group) => self.groups[group].members[0],
                    super::Item::Socket(row, _) => row,
                };
                Some(&self.table.rows[row].app)
            }))
            .filter(|app| app.created > 0)
            .map(|app| app.path.as_str())
    }

    pub(crate) fn process_count(&self) -> usize {
        self.mac.processes.len()
    }
}

impl Desktop {
    pub(super) fn connection_viewport(
        &mut self,
        range: std::ops::Range<usize>,
        cx: &mut Context<Self>,
    ) {
        // uniform_list also asks for a single row to measure its height.
        if range.len() > 1 && range != self.connections.mac.viewport {
            self.connections.mac.viewport = range;
            self.refresh_live_icons(cx);
        }
    }

    pub fn refresh_connections(&mut self, force: bool, cx: &mut Context<Self>) {
        let model = &mut self.connections;
        if self.monitor.stopped || self.loading || model.loading || (model.paused && !force) {
            return;
        }
        #[cfg(feature = "ui-qa")]
        if std::env::var_os("RUSTWIRE_QA_DIR").is_some()
            && !matches!(
                std::env::var("RUSTWIRE_QA_VIEW").as_deref(),
                Ok("live-mac" | "live-mac-record")
            )
        {
            return;
        }
        if self.monitor.record.active() {
            let recording = &self.monitor.record.latest;
            if recording.observation.is_some() && !self.monitor.record.fresh() {
                model.apply_snapshot(Err(io::ErrorKind::TimedOut.into()));
            } else if let Some(snapshot) = &recording.observation {
                if force || model.updated != snapshot.at {
                    model.apply_snapshot(Ok(snapshot.as_ref().clone()));
                    self.refresh_live_icons(cx);
                }
            } else if recording.problem.is_some() {
                model.apply_snapshot(Err(io::Error::other(text::INTERRUPTED)));
            }
            cx.notify();
            return;
        }
        model.seq += 1;
        let seq = model.seq;
        model.loading = true;
        model.mac.stop = Arc::default();
        let stop = model.mac.stop.clone();
        let mut observer = std::mem::take(&mut model.mac.observer);
        let task = cx.background_spawn(async move {
            let result = observer.sample(&stop);
            (observer, result)
        });
        cx.spawn(async move |this, cx| {
            let (observer, result) = task.await;
            let _ = this.update(cx, |desktop, cx| {
                let model = &mut desktop.connections;
                if model.seq != seq {
                    return;
                }
                model.loading = false;
                if desktop.page != Page::Connections || desktop.monitor.stopped {
                    return;
                }
                if !model.paused {
                    model.mac.observer = observer;
                }
                model.apply_snapshot(result);
                desktop.refresh_live_icons(cx);
                cx.notify();
            });
        })
        .detach();
        cx.notify();
    }

    pub(crate) fn show_processes(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let model = &mut self.connections;
        model.map.close();
        model.mac.show = true;
        model.mac.scope = None;
        model.picked = None;
        model.mode = 0;
        model.filter();
        self.refresh_live_icons(cx);
        self.focus.focus(window, cx);
        cx.notify();
    }

    fn open_sockets(&mut self, scope: Option<Scope>, window: &mut Window, cx: &mut Context<Self>) {
        let model = &mut self.connections;
        if let Some(selected) = &scope {
            if selected.created == 0 {
                self.toast(text::UNKNOWN_START, cx);
                return;
            }
            model.mac.selected = Some(selected.clone());
        }
        model.map.close();
        model.mac.scope = scope;
        model.mac.show = false;
        model.mode = 0;
        model.search("");
        self.refresh_live_icons(cx);
        self.connection_search
            .update(cx, |field, cx| field.set_value("", window, cx));
        self.focus.focus(window, cx);
        cx.notify();
    }

    pub(super) fn process_key(&mut self, key: &str, window: &mut Window, cx: &mut Context<Self>) {
        let model = &mut self.connections.mac;
        if key == "enter" {
            if let Some(scope) = model.selected.clone() {
                self.open_sockets(Some(scope), window, cx)
            }
            return;
        }
        if model.order.is_empty() || !matches!(key, "up" | "down") {
            return;
        }
        let cursor = model.order.iter().position(|index| {
            model.selected.as_ref().is_some_and(|selected| {
                let item = &model.processes[*index].app;
                item.pid == selected.pid && item.created == selected.created
            })
        });
        let position = match cursor {
            Some(index) if key == "up" => index.saturating_sub(1),
            Some(index) => (index + 1).min(model.order.len() - 1),
            None => 0,
        };
        model.selected = model.row(position).map(Scope::from_sample);
        model
            .scroll
            .scroll_to_item(position, ScrollStrategy::Nearest);
        cx.notify();
    }

    pub(super) fn process_page(
        &self,
        palette: Skin,
        width: f32,
        cx: &mut Context<Self>,
    ) -> ContinuousBox {
        let model = &self.connections;
        let view = &model.mac;
        let toolbar =
            row()
                .h(px(46.))
                .px(px(12.))
                .gap(px(4.))
                .flex_shrink_0()
                .child(
                    palette
                        .secondary("sockets")
                        .child(icon(I::ChevronLeft, 14.))
                        .child(common::CONNECTIONS)
                        .on_click(cx.listener(|desktop, _, window, cx| {
                            desktop.open_sockets(None, window, cx)
                        })),
                )
                .child(
                    div()
                        .ml(px(8.))
                        .font_weight(FontWeight::SEMIBOLD)
                        .child(text::processes(count(view.order.len() as i64))),
                )
                .child(
                    palette
                        .button("world", false)
                        .child(icon(I::Map, 15.))
                        .child(crate::strings::map::MAP)
                        .on_click(cx.listener(|s, _, w, cx| s.show_map(true, w, cx))),
                );
        let mut header = palette.table_head().h(px(30.)).px(px(12.));
        for (index, title, size) in [
            (5, text::PROCESS_NAME, 0.),
            (1, "PID", 70.),
            (2, common::CONNECTIONS, 65.),
            (3, common::DOWNLOAD, 104.),
            (4, common::UPLOAD, 104.),
            (0, common::TOTAL, 105.),
        ] {
            header = header.child(
                row()
                    .id(("process-sort", index))
                    .px(px(5.))
                    .gap(px(4.))
                    .h_full()
                    .when(size == 0., |line| line.flex_1().min_w_0().pl(px(22.)))
                    .when(size > 0., |line| {
                        line.w(px(size)).justify_end().flex_shrink_0()
                    })
                    .cursor_pointer()
                    .hover(move |line| line.bg(palette.hover))
                    .child(label(
                        title,
                        if view.sort == index {
                            palette.fg
                        } else {
                            palette.muted
                        },
                    ))
                    .when(view.sort == index, |line| {
                        let ascending = matches!(index, 1 | 5) != view.reverse;
                        line.child(
                            icon(if ascending { I::ArrowUp } else { I::ArrowDown }, 12.)
                                .text_color(palette.accent),
                        )
                    })
                    .on_click(cx.listener(move |desktop, _, _, cx| {
                        let model = &mut desktop.connections;
                        model.mac.reverse = model.mac.sort == index && !model.mac.reverse;
                        model.mac.sort = index;
                        model.mac.scroll = UniformListScrollHandle::new();
                        model.filter();
                        cx.notify()
                    })),
            );
        }
        let weak = cx.weak_entity();
        let mut list = div().flex_1().min_h_0().relative();
        if view.order.is_empty() {
            let msg = model
                .fault
                .unwrap_or(if model.loading && model.updated == 0 {
                    text::LOADING_PROCESSES
                } else {
                    text::NO_PROCESSES
                });
            list = list
                .flex()
                .items_center()
                .justify_center()
                .child(label(msg, palette.muted));
        } else {
            list = list
                .child(
                    uniform_list("process-rates", view.order.len(), move |range, _, cx| {
                        weak.update(cx, |desktop, cx| {
                            desktop.connection_viewport(range.clone(), cx);
                            range
                                .filter_map(|index| desktop.process_row(index, palette, width, cx))
                                .collect::<Vec<_>>()
                        })
                        .unwrap_or_default()
                    })
                    .size_full()
                    .track_scroll(&view.scroll),
                )
                .child(Scrollbar::vertical(&view.scroll).viewport_from_layout());
        }
        palette
            .panel()
            .mt(px(6.))
            .flex()
            .flex_col()
            .flex_1()
            .min_h_0()
            .child(self.refresh_controls(toolbar, palette, width, cx))
            .child(header)
            .child(list)
            .child(palette.line())
            .child(
                row()
                    .px(px(14.))
                    .h(px(30.))
                    .flex_shrink_0()
                    .child(label(text::PROCESS_HINT, palette.muted)),
            )
    }

    fn process_row(
        &self,
        index: usize,
        palette: Skin,
        width: f32,
        cx: &mut Context<Self>,
    ) -> Option<Stateful<Div>> {
        let view = &self.connections.mac;
        let sample = view.row(index)?;
        let scope = Scope::from_sample(sample);
        let selected = scope.created != 0 && view.selected.as_ref() == Some(&scope);
        let hint = if sample.app.path.is_empty() {
            text::PATH_MISSING.to_owned()
        } else {
            sample.app.path.clone()
        };
        let mut line = row()
            .id(("process-rate", index))
            .w_full()
            .h(px(31.))
            .px(px(12.))
            .cursor_pointer()
            .when(selected, |line| line.bg(palette.soft))
            .hover(move |line| line.bg(palette.hover))
            .child(self.process_icon(&sample.app, I::AppWindow, palette.muted, 16.))
            .child(
                row()
                    .id(("process-name", index))
                    .flex_1()
                    .min_w_0()
                    .pl(px(6.))
                    .gap(px(8.))
                    .child(
                        div()
                            .truncate()
                            .min_w_0()
                            .max_w(px((width - 541.).clamp(96., 248.)))
                            .child(scope.name.clone()),
                    )
                    .when(width > 930. && !sample.app.path.is_empty(), |line| {
                        line.child(
                            label(sample.app.path.clone(), palette.muted)
                                .truncate()
                                .min_w_0()
                                .flex_1(),
                        )
                    })
                    .tooltip(move |window, cx| LabelTip::new(hint.clone()).build(window, cx)),
            )
            .child(
                label(sample.app.pid.to_string(), palette.muted)
                    .w(px(70.))
                    .pr(px(5.))
                    .text_right(),
            )
            .child(
                label(sample.sockets.to_string(), palette.fg)
                    .w(px(65.))
                    .pr(px(5.))
                    .text_right(),
            );
        for (value, ink, width) in [
            (sample.speed.map(|speed| speed.rx), palette.down_text, 104.),
            (sample.speed.map(|speed| speed.tx), palette.up_text, 104.),
            (sample.speed.map(|speed| speed.total()), palette.fg, 105.),
        ] {
            line = line.child(
                label(
                    value.map_or_else(|| common::UNKNOWN.into(), |speed| rate(speed as f64)),
                    if value.is_some() { ink } else { palette.muted },
                )
                .w(px(width))
                .flex_shrink_0()
                .pr(px(5.))
                .text_right(),
            );
        }
        Some(line.on_click(cx.listener(move |desktop, _, window, cx| {
            desktop.open_sockets(Some(scope.clone()), window, cx)
        })))
    }
}

#[cfg(test)]
mod tests {
    use super::{Connections, Scope, Snapshot, io};
    use rustwire_collector::connections::{Connection, SnapshotSource, SocketKey, SocketState};
    use rustwire_core::{Bytes, Process};

    fn sample(creation: u64, path: &str) -> Connection {
        Connection {
            app: Process {
                path: path.into(),
                pid: 4,
                created: creation,
            },
            key: SocketKey {
                source: SnapshotSource::MacNettop,
                pid: 4,
                birth: creation,
                local: "127.0.0.1:3412".parse().unwrap(),
                remote: Some("127.0.0.1:3413".parse().unwrap()),
                protocol: 6,
            },
            state: SocketState::Established,
            bytes: Some(Bytes { rx: 201, tx: 2 }),
        }
    }

    #[test]
    fn mac_identity_preserves_case_and_pid_four_has_no_special_meaning() {
        let tool = sample(1_000_000, "/Tools/Tool");
        assert_eq!(tool.app_name(), "Tool");
        assert_eq!(tool.key.started_at(), Some(1));
        assert_ne!(tool.category().0, sample(1, "/tools/Tool").category().0);
        assert_eq!(sample(0, "").app_name(), "未知应用");
    }

    #[test]
    fn failure_invalidates_rates_and_scope_never_follows_a_reused_pid() {
        let first = sample(4_000_000, "/Tools/Demo");
        let mut model = Connections::default();
        model.mac.scope = Some(Scope {
            pid: 4,
            created: first.key.birth,
            name: "Demo".into(),
        });
        model.picked = Some(first.clone());
        model.replace(
            Snapshot {
                rows: vec![first],
                missing: 0,
            },
            true,
        );
        assert_eq!(model.visible(), 1);
        model.apply_snapshot(Err(io::Error::other("sensitive details")));
        assert_eq!(model.visible(), 0);
        assert!(model.stale && model.picked.as_ref().unwrap().bytes.is_none());
        assert!(
            model
                .fault
                .is_some_and(|message| !message.contains("sensitive"))
        );
        assert_eq!(model.updated, 0);
        model.replace(
            Snapshot {
                rows: vec![sample(7_000_000, "/Tools/Demo")],
                missing: 0,
            },
            true,
        );
        assert_eq!(model.visible(), 0);
        assert!(model.stale && model.fault.is_none());
    }
}
