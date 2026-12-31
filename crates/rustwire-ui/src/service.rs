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
    use crate::mac_background;
    use crate::strings::{common, macos as text};
    use crate::{library::Batch, monitor::Origin, state::Transfer};
    use crate::{
        skin::*,
        state::{Desktop, Page},
    };
    use gpui::{prelude::*, *};
    use gpui_kit_assets::IconName as I;
    use rustwire_core::observation::TrafficKind;
    use rustwire_service::recording::{History, Peer, Problem, Recorder, State};
    use std::rc::Rc;

    #[derive(Default)]
    pub struct Recording {
        pub requested: bool,
        pub job: Option<Rc<Recorder>>,
        pub keep: bool,
        pub peer: bool,
        pub latest: State,
        pub pending: bool,
    }

    impl Recording {
        pub fn active(&self) -> bool {
            self.job.is_some() && !self.latest.finished
        }

        pub fn tracking(&self) -> bool {
            self.peer || self.active()
        }

        pub fn fresh(&self) -> bool {
            if self.peer {
                return self
                    .latest
                    .committed
                    .as_ref()
                    .is_some_and(|p| (0..=2).contains(&(rustwire_core::now() - p.bounds.1)));
            }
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
            if self.peer {
                return if self.fresh() {
                    text::read_only()
                } else {
                    text::waiting()
                }
                .into();
            }
            if !self.active() {
                return text::recording_off().into();
            }
            if self.latest.committed.is_none() {
                return text::baseline().into();
            }
            if !self.fresh() {
                return text::waiting().into();
            }
            (if self.keep {
                text::background()
            } else {
                text::recording_on()
            })
            .into()
        }

        fn stop(&mut self, cx: &mut App) {
            if let Some(job) = self.job.take() {
                mac_background::disable(cx, &job);
                job.request_stop();
            }
            self.keep = false;
            self.peer = false;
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
        pub(crate) fn peer_watch(&self) -> Option<(History, bool)> {
            let record = &self.monitor.record;
            if self.loading
                || self.monitor.stopped
                || self.library.root.as_os_str().is_empty()
                || record.active()
            {
                return None;
            }
            Some((History::in_library(&self.library.root), record.peer))
        }

        pub(crate) fn receive_peer(
            &mut self,
            result: anyhow::Result<Peer>,
            window: &mut Window,
            cx: &mut Context<Self>,
        ) {
            if self.loading || self.monitor.stopped || self.monitor.record.active() {
                return;
            }
            let record = &mut self.monitor.record;
            let peer = match result {
                Ok(peer) => peer,
                Err(_) if record.peer => {
                    record.latest.committed = None;
                    record.latest.problem = Some(Problem::ReadHistory);
                    cx.notify();
                    return;
                }
                Err(_) => return,
            };
            if !record.peer && !peer.occupied {
                return;
            }
            let joining = !record.peer;
            let previous = record.latest.bounds;
            record.peer = peer.occupied;
            if record.peer {
                record.keep = false;
            }
            if let Some(commit) = &peer.latest {
                record.latest.bounds = Some(commit.bounds);
            }
            record.latest.problem = None;
            record.latest.committed = peer.latest.filter(|_| peer.occupied);
            let Some(bounds) = record.latest.bounds else {
                cx.notify();
                return;
            };
            if self.current.is_none() && matches!(self.transfer, Transfer::Idle) {
                self.activate(
                    Batch::recorded(&self.library.root, bounds, TrafficKind::External),
                    window,
                    cx,
                );
            } else if self.current.is_some() && !self.is_native() && !self.viewing_replica() {
                self.attach_history(
                    Batch::recorded(&self.library.root, bounds, TrafficKind::External),
                    cx,
                );
            } else if self.is_native() {
                if joining
                    && previous.is_some_and(|(_, end)| end == self.filter.end)
                    && self.preset > 0
                    && self.preset <= 21_600
                    && self.pinned.is_none()
                    && self.selected.is_none()
                    && self.scope.is_none()
                    && !self.custom
                {
                    self.monitor.follow = true;
                }
                if !peer.occupied {
                    // Catch the final commit, then freeze at the last confirmed range.
                    if self.monitor.follow
                        && !self.busy
                        && self.pinned.is_none()
                        && self.selected.is_none()
                        && !self.custom
                        && self.filter.end < bounds.1
                    {
                        let start = if self.preset > 0 {
                            (bounds.1 - self.preset).max(bounds.0)
                        } else {
                            self.filter.start.max(bounds.0)
                        };
                        if start < bounds.1 {
                            self.advance_live((start, bounds.1), cx);
                        }
                    }
                    self.monitor.follow = false;
                }
            }
            cx.notify();
        }

        // Select a data source independently from the page. Opening directly
        // on Processes must still make already recorded history accessible.
        pub(crate) fn preferred_history(
            &mut self,
            archive: Option<Batch>,
            explicit: bool,
        ) -> Option<Batch> {
            let record = &mut self.monitor.record;
            if !record.tracking() {
                record.latest.bounds = self.library.observed_bounds;
                if self.library.observation_error {
                    record.latest.problem = Some(Problem::ReadHistory);
                }
            }
            let kind = match self
                .current
                .as_ref()
                .map(|batch| &batch.origin)
                .filter(|_| !explicit)
            {
                Some(Origin::Observed(_, kind)) => *kind,
                _ => TrafficKind::External,
            };
            record
                .latest
                .bounds
                .map(|bounds| Batch::recorded(&self.library.root, bounds, kind))
                .or(archive)
        }

        pub(crate) fn stop_recording(&mut self, cx: &mut Context<Self>) {
            self.monitor.record.stop(cx);
            self.monitor.follow = false;
            self.connections.cancel();
            cx.notify();
        }

        pub(crate) fn toggle_background(&mut self, cx: &mut Context<Self>) {
            let record = &mut self.monitor.record;
            if self.loading || record.peer {
                return;
            }
            record.keep = !record.keep;
            if let Some(job) = &record.job {
                if !record.keep {
                    mac_background::disable(cx, job);
                } else if !mac_background::enable(cx, &self.library.root, job) {
                    record.keep = false;
                    self.toast(text::menu_failure(), cx);
                }
            }
            cx.notify();
        }

        pub(crate) fn toggle_recording(&mut self, window: &mut Window, cx: &mut Context<Self>) {
            if self.monitor.record.peer {
                self.toast(text::peer_hint(), cx);
                return;
            }
            if self.monitor.record.active() {
                self.stop_recording(cx);
                return;
            }
            if self.loading || self.library.root.as_os_str().is_empty() {
                return;
            }
            #[cfg(feature = "ui-qa")]
            if std::env::var_os("RUSTWIRE_QA_DIR").is_some()
                && !matches!(
                    std::env::var("RUSTWIRE_QA_VIEW").as_deref(),
                    Ok("live-mac-record" | "live-mac-background")
                )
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
                    let job = Rc::new(recorder);
                    record.job = Some(job.clone());
                    record.pending = true;
                    if record.keep && !mac_background::enable(cx, &self.library.root, &job) {
                        record.keep = false;
                        self.toast(text::menu_failure(), cx);
                    }
                }
                Err(_) => {
                    record.keep = false;
                    record.latest.problem = Some(Problem::Start);
                }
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
                    mac_background::disable(cx, job);
                    record.keep = false;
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
                    && !matches!(
                        self.current.as_ref().map(|b| &b.origin),
                        Some(Origin::Replica(_))
                    )
                    && !self.custom
                    && self.pinned.is_none()
                {
                    self.show_recorded(TrafficKind::External, window, cx);
                } else if let Some(bounds) = record.latest.bounds
                    && self
                        .current
                        .as_ref()
                        .is_some_and(|b| matches!(b.origin, Origin::Archive(_)))
                {
                    self.attach_history(
                        Batch::recorded(&self.library.root, bounds, TrafficKind::External),
                        cx,
                    );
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
            self.monitor.follow = self.monitor.record.tracking();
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
                self.stop_recording(cx);
            }
            self.monitor.samples.clear();
            self.monitor.status = Default::default();
            self.monitor.fault.clear();
            self.monitor.started = false;
            self.monitor.stopped = stopped;
            self.connections.stop_observing(cx);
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
                        .child(common::observation()),
                )
                .child(dot(color))
                .child(label(monitor.state(), palette.muted))
                .child(fill_space())
                .child(
                    palette
                        .button("health-toggle", monitor.diagnostics)
                        .child(common::diagnostics())
                        .on_click(cx.listener(|desktop, _, _, cx| {
                            desktop.monitor.diagnostics = !desktop.monitor.diagnostics;
                            cx.notify()
                        })),
                )
                .child(
                    palette
                        .button("observe", stopped)
                        .child(if stopped {
                            text::start_monitor()
                        } else {
                            text::stop_monitor()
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
                            text::stopped_hint()
                        } else if monitor.record.peer {
                            text::peer_hint()
                        } else {
                            text::recording_hint()
                        }),
                );
            let record = &monitor.record;
            let mut controls = row().gap(px(6.)).when(!record.peer, |line| {
                line.child(
                    (if record.active() {
                        palette
                            .secondary("toggle-recording")
                            .text_color(palette.warning)
                    } else {
                        palette.primary("toggle-recording")
                    })
                    .child(if record.active() {
                        text::stop_recording()
                    } else {
                        text::start_recording()
                    })
                    .on_click(
                        cx.listener(|desktop, _, window, cx| desktop.toggle_recording(window, cx)),
                    ),
                )
            });
            if !record.peer {
                let keep = record.keep;
                controls = controls.child(
                    palette
                        .button("keep-recording", keep)
                        .child(
                            row()
                                .continuous(3.)
                                .size(px(14.))
                                .justify_center()
                                .border_1()
                                .border_color(if keep { palette.accent } else { palette.muted })
                                .when(keep, |mark| {
                                    mark.bg(palette.accent)
                                        .child(icon(I::Check, 12.).text_color(palette.on_accent))
                                }),
                        )
                        .child(text::keep_recording())
                        .tooltip(|w, cx| LabelTip::new(text::keep_hint()).build(w, cx))
                        .on_click(cx.listener(|s, _, w, cx| {
                            s.focus.focus(w, cx);
                            s.toggle_background(cx)
                        })),
                );
            }
            if record.latest.bounds.is_some() {
                if !record.peer {
                    controls = controls.child(palette.sep());
                }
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
            if record.keep {
                panel = panel.child(
                    div()
                        .text_color(palette.muted)
                        .text_size(px(12.))
                        .child(text::keep_hint()),
                );
            }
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
                            .child(text::view_connections())
                            .on_click(cx.listener(|desktop, _, window, cx| {
                                desktop.change_page(Page::Connections, window, cx)
                            })),
                    )
                    .child(
                        palette
                            .secondary("observe-adapters")
                            .child(icon(I::Network, 15.))
                            .child(text::view_adapters())
                            .on_click(cx.listener(|desktop, _, window, cx| {
                                desktop.change_page(Page::Adapters, window, cx)
                            })),
                    )
                    .when(width > 720., |line| {
                        line.child(fill_space())
                            .child(label(text::no_extension(), palette.muted))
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
