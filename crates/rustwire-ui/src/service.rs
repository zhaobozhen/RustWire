#[cfg(windows)]
#[path = "service_win.rs"]
mod imp;
pub use imp::*;

impl crate::state::Desktop {
    pub fn observation_message(&self) -> String {
        #[cfg(target_os = "macos")]
        {
            self.monitor.record.message()
        }
        #[cfg(windows)]
        {
            self.monitor.state()
        }
    }
}

#[cfg(target_os = "macos")]
mod imp {
    use crate::strings::{common, macos as text};
    use crate::{library::Batch, monitor::Origin, state::Transfer};
    use crate::{
        skin::*,
        state::{Desktop, Page},
    };
    use gpui::{prelude::*, *};
    use gpui_kit_assets::IconName as I;
    use rustwire_core::observation::TrafficKind;
    use rustwire_service::recording::{History, Problem, Recorder, State};

    #[derive(Default)]
    pub struct Recording {
        pub requested: bool,
        pub job: Option<Recorder>,
        pub latest: State,
        pub pending: bool,
    }

    impl Recording {
        pub fn active(&self) -> bool {
            self.job.is_some() && !self.latest.finished
        }

        pub fn fresh(&self) -> bool {
            self.active()
                && self
                    .latest
                    .observation
                    .as_ref()
                    .is_some_and(|sample| (0..=2).contains(&(rustwire_core::now() - sample.at)))
        }

        pub fn message(&self) -> String {
            if let Some(problem) = self.latest.problem {
                return text::problem(problem).into();
            }
            if !self.active() {
                return text::RECORDING_OFF.into();
            }
            if self.latest.committed.is_none() {
                return text::BASELINE.into();
            }
            if !self.fresh() {
                return text::WAITING.into();
            }
            if self
                .latest
                .observation
                .as_ref()
                .is_some_and(|sample| sample.table.missing > 0)
            {
                return text::incomplete(self.latest.writes);
            }
            text::recording(self.latest.writes)
        }

        pub fn stop(&mut self) {
            self.job = None;
            self.pending = false;
            self.latest.observation = None;
            self.latest.committed = None;
            self.latest.problem = None;
        }
    }

    #[derive(Default)]
    pub struct Maintenance {
        pub pending: bool,
        pub confirm: Option<std::convert::Infallible>,
    }

    impl Batch {
        fn recorded(root: &std::path::Path, bounds: (i64, i64), kind: TrafficKind) -> Self {
            Self {
                key: format!("observed-{}", kind as i64),
                origin: Origin::Observed(History::in_library(root), kind),
                bounds,
                withdrawn: false,
                size: 0,
            }
        }
    }

    impl Desktop {
        // Select a data source independently from the page. Opening directly
        // on Processes must still make already recorded history accessible.
        pub(crate) fn preferred_history(
            &mut self,
            archive: Option<Batch>,
            explicit: bool,
        ) -> Option<Batch> {
            let record = &mut self.monitor.record;
            if !record.active() {
                record.latest.bounds = self.library.observed_bounds;
                if self.library.observation_error {
                    record.latest.problem = Some(Problem::ReadHistory);
                }
            }
            if archive.is_some() && (explicit || self.prefs.archive) {
                return archive;
            }
            let kind = match self.current.as_ref().map(|batch| &batch.origin) {
                Some(Origin::Observed(_, kind)) => *kind,
                _ => TrafficKind::External,
            };
            record
                .latest
                .bounds
                .map(|bounds| Batch::recorded(&self.library.root, bounds, kind))
                .or(archive)
        }

        pub(crate) fn toggle_recording(&mut self, window: &mut Window, cx: &mut Context<Self>) {
            if self.monitor.record.active() {
                self.monitor.record.stop();
                self.monitor.follow = false;
                self.connections.cancel();
                cx.notify();
                return;
            }
            if self.loading || self.library.root.as_os_str().is_empty() {
                return;
            }
            #[cfg(feature = "ui-qa")]
            if std::env::var_os("RUSTWIRE_QA_DIR").is_some()
                && std::env::var("RUSTWIRE_QA_VIEW").as_deref() != Ok("live-mac-record")
            {
                return;
            }
            if self.monitor.stopped {
                self.toggle_observation(window, cx);
            }
            self.connections.cancel();
            let record = &mut self.monitor.record;
            record.latest = State {
                bounds: record.latest.bounds,
                ..Default::default()
            };
            match Recorder::start(History::in_library(&self.library.root)) {
                Ok(recorder) => {
                    record.job = Some(recorder);
                    record.pending = true;
                }
                Err(_) => record.latest.problem = Some(Problem::Start),
            }
            cx.notify()
        }

        pub fn update_recording(&mut self, window: &mut Window, cx: &mut Context<Self>) {
            let record = &mut self.monitor.record;
            let Some(job) = &record.job else { return };
            let mut next = job.latest();
            if next.finished || next.generation != record.latest.generation {
                // Failing to acquire the writer must not hide an existing read-only history.
                next.bounds = next.bounds.or(record.latest.bounds);
                record.latest = next;
                if record.latest.finished {
                    record.job = None;
                    record.pending = false;
                }
                cx.notify();
            }
            if record.pending && record.latest.committed.is_some() {
                record.pending = false;
                if self.current.is_none() && matches!(self.page, Page::Connections | Page::Adapters)
                {
                    if let Some(bounds) = record.latest.bounds {
                        self.activate(
                            Batch::recorded(&self.library.root, bounds, TrafficKind::External),
                            window,
                            cx,
                        );
                    }
                } else if matches!(self.page, Page::Settings | Page::History)
                    && matches!(self.transfer, Transfer::Idle)
                    && !self.custom
                    && self.pinned.is_none()
                {
                    self.show_recorded(TrafficKind::External, window, cx);
                }
            }
        }

        pub fn show_recorded(
            &mut self,
            kind: TrafficKind,
            window: &mut Window,
            cx: &mut Context<Self>,
        ) {
            let Some(bounds) = self.monitor.record.latest.bounds else {
                return;
            };
            self.monitor.record.pending = false;
            self.change_page(Page::History, window, cx);
            self.activate(
                Batch::recorded(&self.library.root, bounds, kind),
                window,
                cx,
            );
            self.page = Page::History;
            self.monitor.follow = self.monitor.record.active();
            self.focus.focus(window, cx);
            self.save(cx);
            cx.notify()
        }

        pub fn toggle_observation(&mut self, window: &Window, cx: &mut Context<Self>) {
            if self.loading {
                return;
            }
            let stopped = !self.monitor.stopped;
            self.prefs.observation_off = stopped;
            self.monitor.subscription = None;
            if stopped {
                self.monitor.record.stop();
                self.monitor.follow = false;
            }
            self.monitor.samples.clear();
            self.monitor.status = Default::default();
            self.monitor.fault.clear();
            self.monitor.started = false;
            self.monitor.stopped = stopped;
            self.connections.stop_observing();
            if !stopped {
                self.watch(window, cx);
                if self.page == Page::Connections {
                    self.refresh_connections(true, cx);
                }
            }
            self.save(cx);
            cx.notify();
        }

        pub fn snapshot_controls(
            &self,
            palette: Skin,
            width: f32,
            cx: &mut Context<Self>,
        ) -> ContinuousBox {
            let monitor = &self.monitor;
            let stopped = monitor.stopped;
            let color = if stopped {
                palette.muted
            } else if monitor.fault.is_empty() {
                palette.teal
            } else {
                palette.warning
            };
            let heading = row()
                .gap(px(8.))
                .child(icon(I::Activity, 17.).text_color(palette.accent))
                .child(
                    div()
                        .text_size(px(15.))
                        .font_weight(FontWeight::SEMIBOLD)
                        .child(common::OBSERVATION),
                )
                .child(sq(color))
                .child(label(monitor.state(), palette.muted))
                .child(fill_space())
                .child(
                    palette
                        .button("health-toggle", monitor.diagnostics)
                        .child(common::DIAGNOSTICS)
                        .on_click(cx.listener(|desktop, _, _, cx| {
                            desktop.monitor.diagnostics = !desktop.monitor.diagnostics;
                            cx.notify()
                        })),
                )
                .child(
                    palette
                        .button("observe", stopped)
                        .child(if stopped {
                            text::START_MONITOR
                        } else {
                            text::STOP_MONITOR
                        })
                        .on_click(cx.listener(|desktop, _, window, cx| {
                            desktop.toggle_observation(window, cx)
                        })),
                );
            let mut panel = palette
                .panel()
                .flex()
                .flex_col()
                .p(px(18.))
                .flex_shrink_0()
                .gap(px(10.))
                .child(heading)
                .child(
                    div()
                        .text_color(palette.muted)
                        .text_size(px(12.))
                        .child(if stopped {
                            text::STOPPED_HINT
                        } else {
                            text::RECORDING_HINT
                        }),
                );
            let record = &monitor.record;
            let mut controls = row().gap(px(6.)).child(
                (if record.active() {
                    palette
                        .secondary("toggle-recording")
                        .text_color(palette.warning)
                } else {
                    palette.primary("toggle-recording")
                })
                .child(if record.active() {
                    text::STOP_RECORDING
                } else {
                    text::START_RECORDING
                })
                .on_click(
                    cx.listener(|desktop, _, window, cx| desktop.toggle_recording(window, cx)),
                ),
            );
            if record.latest.bounds.is_some() {
                for kind in TrafficKind::ALL {
                    let active = self.current.as_ref().is_some_and(|batch| matches!(batch.origin, Origin::Observed(_, current) if current == kind));
                    controls = controls.child(
                        palette
                            .button(("observed", kind as usize), active)
                            .child(text::source(kind))
                            .on_click(cx.listener(move |desktop, _, window, cx| {
                                desktop.show_recorded(kind, window, cx)
                            })),
                    );
                }
            }
            panel = panel.child(controls);
            if record.latest.bounds.is_some() || record.active() || record.latest.problem.is_some()
            {
                panel = panel.child(label(
                    record.message(),
                    if record.latest.problem.is_some() {
                        palette.warning
                    } else {
                        palette.muted
                    },
                ));
            }
            if !stopped {
                let actions = row()
                    .gap(px(6.))
                    .child(
                        palette
                            .secondary("observe-connections")
                            .child(icon(I::ArrowLeftRight, 15.))
                            .child(text::VIEW_CONNECTIONS)
                            .on_click(cx.listener(|desktop, _, window, cx| {
                                desktop.change_page(Page::Connections, window, cx)
                            })),
                    )
                    .child(
                        palette
                            .secondary("observe-adapters")
                            .child(icon(I::Network, 15.))
                            .child(text::VIEW_ADAPTERS)
                            .on_click(cx.listener(|desktop, _, window, cx| {
                                desktop.change_page(Page::Adapters, window, cx)
                            })),
                    )
                    .when(width > 720., |line| {
                        line.child(fill_space())
                            .child(label(text::NO_EXTENSION, palette.muted))
                    });
                panel = panel.child(actions);
            }
            panel.when(
                monitor.diagnostics || self.motion.frame.diagnostics > 0.,
                |panel| panel.child(self.diagnostic_panel(palette, cx)),
            )
        }

        pub fn service_actions(&self, _palette: Skin, _cx: &mut Context<Self>) -> Div {
            div()
        }
    }
}
