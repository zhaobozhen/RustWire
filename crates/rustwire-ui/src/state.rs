use crate::strings::{common, shell as text};
use crate::{
    format::*,
    library::{self, Batch, Library, Settings},
};
use gpui::{prelude::*, *};
use gpui_component::{
    ThemeMode,
    input::{InputEvent, InputState},
};
use rustwire_glasswire::{
    Cancel, Preview,
    query::{self, Entry, Filter, View},
};
use std::{
    cell::Cell,
    path::PathBuf,
    rc::Rc,
    sync::{
        Arc,
        atomic::{AtomicUsize, Ordering},
    },
    time::Duration,
};

#[derive(Clone, Copy, Default, Debug, PartialEq, Eq)]
pub enum Page {
    #[default]
    History,
    Apps,
    Hosts,
    Adapters,
    Connections,
    Events,
    Settings,
}

#[derive(Default)]
pub enum Transfer {
    #[default]
    Idle,
    Import,
    Working {
        label: &'static str,
        progress: Arc<AtomicUsize>,
        stop: Cancel,
    },
    Ready(Box<Preview>),
    Complete(String),
    Problem(String),
    Confirm(Batch),
}
impl Transfer {
    pub fn working(&self) -> bool {
        matches!(self, Self::Working { .. })
    }
    pub fn stop(&self) {
        if let Self::Working { stop, .. } = self {
            stop.store(true, Ordering::Relaxed)
        }
    }
}

#[derive(Clone, Copy)]
pub struct Drag {
    pub x: f32,
    pub pan: bool,
    pub initial: (i64, i64),
}

#[derive(Clone, Copy)]
pub enum NavigatorDrag {
    Move { offset: i64, span: i64 },
    From(i64),
    To(i64),
}

pub struct Navigation {
    pub mode: NavigatorDrag,
    pub cache: Arc<View>,
    pub moved: bool,
    pub reading: bool,
}

pub struct Desktop {
    #[cfg(target_os = "macos")]
    pub start_page: Option<Page>,
    #[cfg(target_os = "macos")]
    pub start_map: bool,
    pub motion: crate::motion::Motion,
    pub readouts: [crate::readout::Readout; 2],
    pub page: Page,
    pub service: crate::service::Maintenance,
    pub alerts: crate::alerts::Alerts,
    pub management: crate::manage::Management,
    pub monitor: crate::monitor::Monitor,
    pub cloud: crate::cloud::Cloud,
    pub focus: FocusHandle,
    pub search: Entity<InputState>,
    pub connection_search: Entity<InputState>,
    pub connections: crate::connections::Connections,
    pub from: Entity<InputState>,
    pub to: Entity<InputState>,
    pub custom: bool,
    pub calendar: crate::calendar::Calendar,
    pub date_error: String,
    pub library: Library,
    pub prefs: Settings,
    pub autostart: crate::autostart::LoginItem,
    pub current: Option<Batch>,
    pub loading: bool,
    pub transfer: Transfer,
    pub filter: Filter,
    pub view: Arc<View>,
    pub host_labels: Vec<crate::regions::HostLabel>,
    pub brand: Arc<RenderImage>,
    pub icons: std::collections::HashMap<(String, i64), Arc<RenderImage>>,
    pub live_icons: crate::live_icons::LiveIcons,
    pub busy: bool,
    pub error: String,
    pub panel: bool,
    pub selected: Option<usize>,
    pub detail: Option<Result<Vec<(String, query::Detail)>, String>>,
    pub detail_stop: Cancel,
    pub scope: Option<Entry>,
    pub connection_scope: Option<crate::connection_history::ConnectionScope>,
    pub scroll: UniformListScrollHandle,
    pub detail_scroll: ScrollHandle,
    pub settings_scroll: ScrollHandle,
    pub hover: Option<f32>,
    pub probe: crate::hover::Probe,
    pub drag: Option<Drag>,
    pub chart_rect: Rc<Cell<Bounds<Pixels>>>,
    pub overview_rect: Rc<Cell<Bounds<Pixels>>>,
    pub overview: Arc<Vec<query::Sample>>,
    overview_seq: u64,
    overview_stop: Cancel,
    overview_pending: bool,
    overview_at: i64,
    pub nav_drag: Option<Navigation>,
    pub preview: Option<Arc<View>>,
    pub pinned: Option<Arc<View>>,
    pub show_down: bool,
    pub show_up: bool,
    pub preset: i64,
    pub side_focus: FocusHandle,
    pub side_drag: Option<(f32, f32)>,
    pub split_origin: Option<(f32, f32)>,
    pub accent_note: String,
    query_stop: Cancel,
    sequence: u64,
    save_generation: u64,
    settings_writer: Arc<std::sync::Mutex<u64>>,
    library_seq: u64,
}

impl Drop for Desktop {
    fn drop(&mut self) {
        #[cfg(windows)]
        self.live_icons.cancel();
        self.query_stop.store(true, Ordering::Relaxed);
        self.overview_stop.store(true, Ordering::Relaxed);
        self.detail_stop.store(true, Ordering::Relaxed);
        self.probe.clear();
        self.connections.cancel();
        self.transfer.stop()
    }
}

impl Desktop {
    pub fn new(root: Option<PathBuf>, window: &mut Window, cx: &mut Context<Self>) -> Self {
        let focus = cx.focus_handle();
        focus.focus(window, cx);
        let search = cx.new(|cx| InputState::new(window, cx).placeholder(text::search()));
        let from = cx.new(|cx| InputState::new(window, cx).placeholder(common::start_time()));
        let to = cx.new(|cx| InputState::new(window, cx).placeholder(common::end_time()));
        cx.subscribe_in(&search, window, |s, field, e: &InputEvent, _, cx| {
            if matches!(e, InputEvent::Change) {
                s.search_for(field.read(cx).value().as_ref(), cx)
            }
        })
        .detach();
        for field in [&from, &to] {
            cx.subscribe_in(field, window, |s, _, e: &InputEvent, w, cx| {
                if matches!(e, InputEvent::PressEnter { .. }) {
                    s.apply_custom(w, cx)
                }
            })
            .detach();
        }
        cx.observe_window_activation(window, |s, w, cx| {
            if !w.is_window_active() {
                s.finish_navigation(cx);
            }
            s.sync_motion_preference(cx);
            if w.is_window_active() && s.page == Page::Settings {
                s.sync_autostart(None, cx);
            }
        })
        .detach();
        cx.observe_window_appearance(window, |s, w, cx| {
            if s.prefs.theme == 0 {
                s.apply_theme(w, cx)
            }
        })
        .detach();
        cx.observe_window_bounds(window, |s, w, cx| {
            let width = s.plot_width(w);
            if width.abs_diff(s.filter.width) > 64 {
                s.filter.width = width;
                s.request(cx, true);
            }
            cx.notify()
        })
        .detach();

        let mut s = Self {
            #[cfg(target_os = "macos")]
            start_page: None,
            #[cfg(target_os = "macos")]
            start_map: false,
            page: Page::History,
            motion: Default::default(),
            readouts: Default::default(),
            service: Default::default(),
            alerts: Default::default(),
            management: Default::default(),
            monitor: Default::default(),
            cloud: crate::cloud::Cloud::new(window, cx),
            focus,
            search,
            connection_search: crate::connections::search_input(window, cx),
            connections: Default::default(),
            from,
            to,
            custom: false,
            calendar: Default::default(),
            date_error: String::new(),
            library: Library::default(),
            prefs: Settings::default(),
            autostart: Default::default(),
            current: None,
            loading: true,
            transfer: Transfer::Idle,
            filter: Filter::default(),
            view: Arc::default(),
            host_labels: Vec::new(),
            brand: Arc::new(RenderImage::new([image::Frame::new(
                image::RgbaImage::from_raw(
                    48,
                    48,
                    include_bytes!(concat!(env!("OUT_DIR"), "/brand.bgra")).to_vec(),
                )
                .expect("bundled Windows icon"),
            )])),
            icons: Default::default(),
            live_icons: Default::default(),
            busy: false,
            error: String::new(),
            panel: false,
            selected: None,
            detail: None,
            detail_stop: Cancel::default(),
            scope: None,
            connection_scope: None,
            scroll: UniformListScrollHandle::new(),
            detail_scroll: ScrollHandle::new(),
            settings_scroll: ScrollHandle::new(),
            hover: None,
            probe: Default::default(),
            drag: None,
            chart_rect: Rc::default(),
            overview_rect: Rc::default(),
            overview: Arc::default(),
            overview_seq: 0,
            overview_stop: Cancel::default(),
            overview_pending: false,
            overview_at: 0,
            nav_drag: None,
            preview: None,
            pinned: None,
            show_down: true,
            show_up: true,
            preset: 300,
            side_focus: cx.focus_handle(),
            side_drag: None,
            split_origin: None,
            accent_note: String::new(),
            query_stop: Cancel::default(),
            sequence: 0,
            save_generation: 0,
            settings_writer: Default::default(),
            library_seq: 0,
        };
        s.filter.width = s.plot_width(window);
        s.load_library(root, None, window, cx);
        #[cfg(windows)]
        s.watch(window, cx);
        s
    }
    pub(crate) fn plot_width(&self, window: &Window) -> usize {
        let width = f32::from(window.viewport_size().width);
        (width - 134. - self.prefs.layout.sidebar(self.prefs.side, width)).max(100.) as usize
    }
    fn apply_language(&mut self, w: &mut Window, cx: &mut Context<Self>) {
        crate::strings::set_english(self.prefs.english);
        #[cfg(target_os = "macos")]
        crate::install_macos_menus(cx);
        for (input, hint) in [
            (&self.search, text::search()),
            (
                &self.connection_search,
                crate::strings::connections::placeholder(),
            ),
            (&self.from, common::start_time()),
            (&self.to, common::end_time()),
        ] {
            input.update(cx, |field, cx| field.set_placeholder(hint, w, cx));
        }
        self.cloud.refresh_language(w, cx);
        cx.notify();
    }
    pub(crate) fn set_language(&mut self, english: bool, w: &mut Window, cx: &mut Context<Self>) {
        if self.prefs.english == english {
            return;
        }
        self.prefs.english = english;
        self.apply_language(w, cx);
        self.save(cx);
    }
    pub fn apply_theme(&self, w: &mut Window, cx: &mut Context<Self>) {
        let theme = match self.prefs.theme {
            1 => ThemeMode::Light,
            2 => ThemeMode::Dark,
            _ => w.appearance().into(),
        };
        crate::skin::Skin::apply(theme, w, cx);
        cx.notify()
    }
    pub fn save(&mut self, cx: &mut Context<Self>) {
        if self.library.root.as_os_str().is_empty() {
            return;
        }
        self.save_generation += 1;
        let gen_id = self.save_generation;
        let path = self.library.root.clone();
        self.prefs.connections = self.connections.options.clone();
        let prefs = self.prefs.clone();
        let writer = self.settings_writer.clone();
        let task = cx.background_spawn(async move {
            let mut last = writer.lock().unwrap_or_else(|p| p.into_inner());
            if *last >= gen_id {
                return Ok(());
            }
            *last = gen_id;
            library::save(&path, &prefs)
        });
        cx.spawn(async move |this, cx| {
            if task.await.is_err() {
                let _ = this.update(cx, |s, cx| {
                    if s.save_generation == gen_id {
                        s.accent_note = text::preferences_error().into();
                        cx.notify()
                    }
                });
            }
        })
        .detach()
    }

    pub fn load_library(
        &mut self,
        root: Option<PathBuf>,
        prefer: Option<String>,
        w: &Window,
        cx: &mut Context<Self>,
    ) {
        self.loading = true;
        self.library_seq += 1;
        let id = self.library_seq;
        let task = cx.background_spawn(async move { library::read(root) });
        cx.spawn_in(w, async move |this, cx| {
            let result = task.await;
            let _ = this.update_in(cx, move |s, w, cx| {
                if s.library_seq != id {
                    return;
                }
                s.loading = false;
                match result {
                    Ok((lib, prefs)) => {
                        if id == 1 {
                            s.prefs = prefs;
                            s.apply_language(w, cx);
                            s.sync_motion_preference(cx);
                            s.connections.options = s.prefs.connections.clone();
                            if s.prefs.layout.topmost && !crate::tray::topmost(w, true) {
                                s.prefs.layout.topmost = false;
                                s.toast(text::topmost_error(), cx);
                            }
                            s.apply_theme(w, cx);
                        }
                        let batch = lib.batches.iter().find(|b| !b.withdrawn).cloned();
                        #[cfg(windows)]
                        let batch = s.local_batch().or(batch);
                        s.library = lib;
                        if id == 1 {
                            s.load_cloud(w, cx);
                        }
                        #[cfg(target_os = "macos")]
                        if id == 1 {
                            crate::mac_background::resume(
                                cx,
                                &s.library.root,
                                &mut s.monitor.record,
                            );
                        }
                        #[cfg(target_os = "macos")]
                        let batch = s.preferred_history(batch, prefer.is_some());
                        if let Some(batch) = batch {
                            s.activate(batch, w, cx);
                            if prefer.is_some() {
                                s.page = Page::History;
                                if s.is_native()
                                    || s.library.batches.iter().filter(|b| !b.withdrawn).count() > 1
                                {
                                    s.preset(0, cx);
                                }
                                s.save(cx)
                            }
                        } else {
                            s.current = None;
                            s.nav_drag = None;
                            s.preview = None;
                            if !matches!(s.page, Page::Connections | Page::Adapters) {
                                s.page = Page::Settings;
                            }
                            s.host_labels.clear();
                            s.view = Arc::default();
                            s.overview = Arc::default();
                            s.query_stop.store(true, Ordering::Relaxed);
                            s.overview_stop.store(true, Ordering::Relaxed);
                            s.busy = false;
                        }
                    }
                    Err(e) => {
                        s.page = Page::Settings;
                        s.transfer = Transfer::Problem(text::directory_error(e))
                    }
                }
                #[cfg(target_os = "macos")]
                if id == 1 {
                    let request = std::mem::take(&mut s.monitor.record.requested);
                    s.monitor.stopped =
                        s.prefs.observation_off && !request && !s.monitor.record.active();
                    if request {
                        s.toggle_recording(w, cx);
                    }
                    s.watch(w, cx);
                    if let Some(page) = s.start_page.take() {
                        s.change_page(page, w, cx);
                        if page == Page::Connections {
                            if s.start_map {
                                s.show_map(true, w, cx);
                            } else {
                                s.show_processes(w, cx);
                            }
                        }
                    }
                }
                if s.page == Page::Settings {
                    s.sync_autostart(None, cx);
                }
                cx.notify()
            });
        })
        .detach();
        cx.notify();
    }

    pub fn activate(&mut self, b: Batch, w: &mut Window, cx: &mut Context<Self>) {
        self.pinned = None;
        self.nav_drag = None;
        self.preview = None;
        self.dismiss_actions();
        self.panel = false;
        self.connection_scope = None;
        self.clear_search(w, cx);
        self.scope = None;
        self.filter = Filter {
            width: self.plot_width(w),
            ..Default::default()
        };
        self.probe.clear();
        self.hover = None;
        self.overview = Arc::default();
        self.host_labels.clear();
        self.view = Arc::default();
        self.current = Some(b);
        self.calendar = Default::default();
        self.refresh_overview(true, cx);
        self.preset(300, cx);
    }

    pub(crate) fn leave_replica_without_history(&mut self) {
        self.query_stop.store(true, Ordering::Release);
        self.overview_stop.store(true, Ordering::Release);
        self.detail_stop.store(true, Ordering::Release);
        self.sequence += 1;
        self.overview_seq += 1;
        self.overview_pending = false;
        self.calendar = Default::default();
        self.probe.clear();
        self.nav_drag = None;
        self.preview = None;
        self.pinned = None;
        self.hover = None;
        self.detail = None;
        self.current = None;
        self.scope = None;
        self.view = Default::default();
        self.overview = Default::default();
        self.host_labels.clear();
        self.busy = false;
        self.panel = false;
        self.selected = None;
        self.page = Page::Settings;
    }
    /// Attach the first local history without stealing the active page.
    pub fn attach_history(&mut self, batch: Batch, cx: &mut Context<Self>) {
        let (a, z) = self.library.extent(&batch);
        self.current = Some(batch);
        self.overview = Default::default();
        self.calendar.coverage = None;
        self.pinned = None;
        self.refresh_overview(true, cx);
        if self.filter.start >= z || self.filter.end <= a || self.preset == 0 {
            self.preset(if self.preset == 0 { 0 } else { 300 }, cx);
        } else {
            self.filter.start = self.filter.start.max(a);
            self.filter.end = self.filter.end.min(z);
            self.request(cx, false);
        }
    }

    pub fn refresh_overview(&mut self, force: bool, cx: &mut Context<Self>) {
        let Some(batch) = &self.current else {
            return;
        };
        let detailed = self.monitor.status.detailed_overview || cfg!(target_os = "macos");
        let (a, z) = self.library.extent(batch);
        if !force {
            if self.overview_pending || !self.is_native() {
                return;
            }
            // Do not make an old peer rescan all applications as a timer.
            // Re-open the calendar for an on-demand update on long histories.
            let age = z - self.overview_at;
            if self.custom {
                if age == 0 && self.calendar.coverage.is_some() {
                    return;
                }
            } else if !detailed || z - a > 86400 || age < (if z - a <= 3600 { 30 } else { 300 }) {
                return;
            }
        }
        self.overview_seq += 1;
        self.overview_stop.store(true, Ordering::Relaxed);
        self.overview_stop = Cancel::default();
        let stop = self.overview_stop.clone();
        let seq = self.overview_seq;
        self.overview_pending = true;
        self.overview_at = z;
        let path = self.history(batch);
        let source = batch.key.clone();
        let executor = cx.background_executor().clone();
        let task = cx.background_spawn(async move {
            // Let the visible range start first. Coalesce repeated source
            // changes before consuming a pipe slot or scanning an archive.
            executor.timer(Duration::from_millis(100)).await;
            let (overview, intervals) = path.overview(detailed, &stop)?;
            anyhow::ensure!(!stop.load(Ordering::Relaxed), common::query_outdated());
            let coverage =
                intervals.and_then(|runs| crate::calendar::DayCoverage::from_runs(&runs));
            Ok::<_, anyhow::Error>((overview, coverage))
        });
        cx.spawn(async move |this, cx| {
            let result = task.await;
            let _ = this.update(cx, |s, cx| {
                if s.overview_seq != seq {
                    return;
                }
                s.overview_pending = false;
                if !s.current.as_ref().is_some_and(|b| b.key == source) {
                    return;
                }
                if let Ok((overview, coverage)) = result {
                    s.overview = Arc::new(overview);
                    s.calendar.coverage = coverage;
                } else {
                    s.calendar.coverage = None;
                }
                cx.notify()
            });
        })
        .detach();
    }
    pub fn clear_search(&mut self, w: &mut Window, cx: &mut Context<Self>) {
        self.filter.search.clear();
        self.filter.port = self.connection_scope.and_then(|v| v.peer.map(|p| p.port()));
        self.filter.protocol = self.connection_scope.map(|v| v.protocol);
        if !self.search.read(cx).value().is_empty() {
            self.search.update(cx, |v, cx| v.set_value("", w, cx));
        }
    }
    fn search_for(&mut self, value: &str, cx: &mut Context<Self>) {
        let q = value.trim();
        let port = q.strip_prefix(':').and_then(|v| v.parse::<u16>().ok());
        let protocol = q.strip_prefix('#').and_then(|v| v.parse::<i64>().ok());
        let (q, dimension) = search_dimension(q);
        let change_dimension = dimension.is_some_and(|hosts| self.filter.hosts != hosts);
        if let Some(hosts) = dimension.filter(|_| change_dimension) {
            self.filter.hosts = hosts;
            self.filter.sort = 0;
            self.filter.ascending = false;
            if matches!(self.page, Page::Hosts | Page::Apps) {
                self.page = if hosts { Page::Hosts } else { Page::Apps }
            }
        }
        let term = if port.is_some() || protocol.is_some() {
            ""
        } else {
            q
        };
        let port = port.or_else(|| self.connection_scope.and_then(|v| v.peer.map(|p| p.port())));
        let protocol = protocol.or_else(|| self.connection_scope.map(|v| v.protocol));
        if (
            self.filter.search.as_str(),
            self.filter.port,
            self.filter.protocol,
        ) == (term, port, protocol)
            && !change_dimension
        {
            return;
        }
        if (self.filter.port != port || self.filter.protocol != protocol)
            && self.pinned.take().is_some()
        {
            self.preset = -1;
        }
        self.filter.search = term.into();
        self.filter.port = port;
        self.filter.protocol = protocol;
        self.filter.page = 0;
        self.request(cx, true)
    }
    pub(crate) fn toast(&mut self, text: &str, cx: &mut Context<Self>) {
        self.accent_note = text.to_owned();
        cx.notify();
        let note = self.accent_note.clone();
        cx.spawn(async move |this, cx| {
            cx.background_executor().timer(Duration::from_secs(3)).await;
            let _ = this.update(cx, |s, cx| {
                if s.accent_note == note {
                    s.accent_note.clear();
                    cx.notify()
                }
            });
        })
        .detach()
    }
    pub fn select_row(&mut self, index: Option<usize>, cx: &mut Context<Self>) {
        self.detail_scroll.set_offset(Point::default());
        self.detail_stop.store(true, Ordering::Relaxed);
        self.selected = index;
        if index.is_some() {
            self.monitor.follow = false;
        }
        self.panel = index.is_some();
        self.detail = None;
        cx.notify();
        let Some(e) = index.and_then(|i| self.view.rows.get(i)).cloned() else {
            return;
        };
        let Some(path) = self.current.as_ref().map(|b| self.history(b)) else {
            return;
        };
        let mut f = self.filter.clone();
        (f.start, f.end) = self.view.range;
        self.detail_stop = Cancel::default();
        let token = self.detail_stop.clone();
        let cancel = token.clone();
        let task = cx.background_spawn(async move { path.detail(&f, &e, &cancel) });
        cx.spawn(async move |this, cx| {
            let d = task.await;
            let _ = this.update(cx, |s, cx| {
                if !token.load(Ordering::Relaxed) && s.selected == index {
                    s.detail = Some(d.map_err(|e| e.to_string()));
                    cx.notify()
                }
            });
        })
        .detach();
    }
    pub fn request(&mut self, cx: &mut Context<Self>, debounce: bool) {
        self.nav_drag = None;
        self.preview = None;
        self.monitor.delayed = false;
        self.schedule_query(cx, debounce, None, false);
    }

    /// Only timer-driven refreshes can keep a previous result. A user
    /// changing source, selection or scope must never see another result
    /// under the new label.
    pub(crate) fn advance_live(&mut self, next: (i64, i64), cx: &mut Context<Self>) {
        let prior = (self.filter.start, self.filter.end);
        (self.filter.start, self.filter.end) = next;
        self.schedule_query(cx, false, Some(prior), false);
    }
    fn begin_query(&mut self) -> Cancel {
        #[cfg(windows)]
        if self.page != Page::Connections {
            self.live_icons.cancel();
        }
        self.query_stop.store(true, Ordering::Relaxed);
        self.query_stop = Cancel::default();
        self.detail_stop.store(true, Ordering::Relaxed);
        self.detail = None;
        self.sequence += 1;
        if !self.monitor.follow {
            self.probe.clear();
            self.hover = None
        }
        self.drag = None;
        self.selected = None;
        self.busy = true;
        self.error.clear();
        self.query_stop.clone()
    }

    pub(crate) fn read_navigation(&mut self, cx: &mut Context<Self>) {
        let Some(drag) = self.nav_drag.as_mut() else {
            return;
        };
        if drag.reading {
            return;
        }
        drag.reading = true;
        let stop = if drag.moved {
            self.query_stop.clone()
        } else {
            drag.moved = true;
            self.monitor.delayed = false;
            self.begin_query()
        };
        // Coalesce pointer moves without restarting the timer. At most one
        // preview read is active; a stationary pointer needs no polling.
        cx.spawn(async move |this, cx| {
            cx.background_executor()
                .timer(Duration::from_millis(24))
                .await;
            if stop.load(Ordering::Relaxed) {
                return;
            }
            let Ok(Some((history, filter))) = this.update(cx, |s, _| {
                Some((s.history(s.current.as_ref()?), s.filter.clone()))
            }) else {
                return;
            };
            let requested = (filter.start, filter.end);
            let cancel = stop.clone();
            let result = cx
                .background_spawn(async move { history.preview(filter, &cancel) })
                .await;
            if stop.load(Ordering::Relaxed) {
                return;
            }
            let _ = this.update(cx, |s, cx| {
                let Some(drag) = s.nav_drag.as_mut() else {
                    return;
                };
                drag.reading = false;
                let target = (s.filter.start, s.filter.end);
                if let Ok(view) = result
                    && view.range.0 < target.1
                    && view.range.1 > target.0
                {
                    drag.cache = Arc::new(view);
                    s.preview_navigation(cx);
                }
                if target != requested {
                    s.read_navigation(cx);
                }
            });
        })
        .detach();
    }

    pub(crate) fn finish_navigation(&mut self, cx: &mut Context<Self>) {
        let Some(drag) = self.nav_drag.take() else {
            return;
        };
        if drag.moved {
            // Leave the last preview on screen until the exact answer arrives.
            self.schedule_query(cx, false, None, false);
        } else {
            cx.notify();
        }
    }

    pub(crate) fn turn_page(&mut self, page: usize, cx: &mut Context<Self>) {
        if self.busy || self.nav_drag.is_some() || self.preview.is_some() {
            return;
        }
        self.filter.page = page;
        self.monitor.delayed = false;
        self.schedule_query(cx, false, None, true);
    }
    fn schedule_query(
        &mut self,
        cx: &mut Context<Self>,
        debounce: bool,
        prior: Option<(i64, i64)>,
        turn: bool,
    ) {
        let previous = turn.then(|| self.view.clone());
        let Some(batch) = &self.current else { return };
        let path = self.history(batch);
        let stop = self.begin_query();
        let seq = self.sequence;
        let f = self.filter.clone();
        let executor = cx.background_executor().clone();
        let task = cx.background_spawn(async move {
            if debounce {
                executor.timer(Duration::from_millis(145)).await;
            }
            if stop.load(Ordering::Relaxed) {
                return None;
            }
            let result = if let Some(v) = previous {
                path.turn(&v, &f, &stop)
            } else {
                path.data(&f, &stop, false)
            };
            Some(result.and_then(|mut view| {
                let host_labels = if f.hosts {
                    let needle = f.search.trim().to_lowercase();
                    view.rows
                        .iter()
                        .map(|entry| {
                            crate::regions::HostLabel::for_entry(
                                path.origin_for(entry),
                                entry,
                                &needle,
                            )
                        })
                        .collect()
                } else {
                    Vec::new()
                };
                let icons = path.icons(&mut view, &stop)?;
                Ok((view, host_labels, icons))
            }))
        });
        cx.spawn(async move |this, cx| {
            let Some(result) = task.await else { return };
            let _ = this.update(cx, |s, cx| {
                if s.sequence != seq {
                    return;
                }
                s.preview = None;
                s.busy = false;
                match result {
                    Ok((view, host_labels, icons)) => {
                        s.monitor.delayed = false;
                        for (_, old) in s.icons.drain() {
                            cx.drop_image(old, None)
                        }
                        for (id, side, bgra) in icons {
                            if let Some(icon) = image::RgbaImage::from_raw(side, side, bgra) {
                                s.icons.insert(
                                    id,
                                    Arc::new(RenderImage::new([image::Frame::new(icon)])),
                                );
                            }
                        }
                        s.view = Arc::new(view);
                        s.host_labels = host_labels;
                        s.refresh_live_icons(cx);
                        s.refresh_probe(cx);
                        if !s.monitor.follow {
                            s.scroll = UniformListScrollHandle::new()
                        }
                    }
                    Err(e) => {
                        if let Some(previous) = prior
                            && s.is_native()
                            && s.view.range.1 > s.view.range.0
                        {
                            (s.filter.start, s.filter.end) = previous;
                            s.monitor.delayed = true;
                            cx.notify();
                            return;
                        }
                        #[cfg(feature = "ui-qa")]
                        if std::env::var_os("RUSTWIRE_QA_DIR").is_some() {
                            let os = e
                                .downcast_ref::<std::io::Error>()
                                .and_then(|e| e.raw_os_error());
                            eprintln!("QA: query failed native={} os={os:?}", s.is_native());
                        }
                        s.probe.clear();
                        s.error = text::query_error(e);
                        s.host_labels.clear();
                        s.view = Arc::default()
                    }
                }
                cx.notify()
            });
        })
        .detach();
        cx.notify()
    }
    pub(crate) fn clear_job(&mut self, cx: &mut Context<Self>) {
        // Drop snapshot file guards and WAL scratch space outside the render thread.
        if let Transfer::Ready(v) = std::mem::take(&mut self.transfer) {
            cx.background_spawn(async move { drop(v) }).detach();
        }
    }
    fn dismiss_actions(&mut self) -> bool {
        let service = self.service.confirm.take().is_some();
        let storage = self.management.confirm.take().is_some();
        service || storage
    }
    pub fn change_page(&mut self, page: Page, w: &mut Window, cx: &mut Context<Self>) {
        self.cloud.menu = false;
        if page != Page::Settings {
            self.cloud.leave_setup();
            self.cloud.open = false;
        }
        if !matches!(page, Page::History | Page::Apps | Page::Hosts) && self.viewing_replica() {
            self.return_local(w, cx);
        }
        if self.current.is_none()
            && !matches!(
                page,
                Page::Settings | Page::Adapters | Page::Connections | Page::Events
            )
        {
            return;
        }
        if page == Page::Settings
            && self.page != Page::Settings
            && matches!(self.transfer, Transfer::Complete(_))
        {
            self.clear_job(cx);
        }
        if self.page == Page::Settings && page != Page::Settings && !self.transfer.working() {
            self.clear_job(cx)
        }
        if self.page == Page::Connections && page != Page::Connections {
            self.connections.cancel()
        }
        if page != Page::Settings {
            self.dismiss_actions();
        }
        if page != self.page {
            #[cfg(windows)]
            self.live_icons.cancel();
            self.finish_navigation(cx);
            self.probe.clear();
            self.hover = None;
        }
        self.page = page;
        if page == Page::Settings {
            self.sync_autostart(None, cx);
            self.load_vault(cx)
        }
        if page == Page::Events {
            self.alerts.unread = false;
            self.refresh_alerts(cx)
        }
        if page == Page::Connections {
            self.refresh_connections(true, cx)
        }
        self.custom = false;
        self.focus.focus(w, cx);
        if page == Page::Apps || page == Page::Hosts {
            self.dimension(page == Page::Hosts, w, cx);
        }
        if matches!(page, Page::Apps | Page::Hosts | Page::History) {
            self.refresh_live_icons(cx);
        }
        cx.notify()
    }
    pub fn dimension(&mut self, hosts: bool, w: &mut Window, cx: &mut Context<Self>) {
        if self.filter.hosts != hosts {
            self.filter.hosts = hosts;
            self.filter.page = 0;
            self.filter.sort = 0;
            self.filter.ascending = false;
            if self.filter.port.is_none() && self.filter.protocol.is_none() {
                self.clear_search(w, cx)
            }
            self.request(cx, false);
        }
        if self.page != Page::History {
            self.page = if hosts { Page::Hosts } else { Page::Apps }
        }
        cx.notify();
    }
    pub fn preset(&mut self, seconds: i64, cx: &mut Context<Self>) {
        if let Some(b) = &self.current {
            self.monitor.follow = self.is_native() && seconds > 0 && seconds <= 21_600;
            #[cfg(target_os = "macos")]
            if !self.monitor.record.tracking() {
                self.monitor.follow = false;
            }
            self.preset = seconds;
            let (a, z) = self.library.extent(b);
            self.span(
                (
                    if seconds == 0 {
                        a
                    } else {
                        (z - seconds).max(a)
                    },
                    z,
                ),
                false,
                cx,
            );
        }
    }
    pub fn plot(&self) -> &Arc<View> {
        self.preview
            .as_ref()
            .or(self.pinned.as_ref())
            .unwrap_or(&self.view)
    }
    pub fn viewport(&self) -> (i64, i64) {
        self.pinned
            .as_ref()
            .map(|v| v.range)
            .unwrap_or_else(|| self.range())
    }
    pub fn pin(&mut self, r: (i64, i64), cx: &mut Context<Self>) {
        if self.plot().range.1 <= self.plot().range.0 {
            return;
        }
        self.monitor.follow = false;
        self.pinned.get_or_insert_with(|| self.view.clone());
        self.custom = false;
        self.filter.start = r.0;
        self.filter.end = r.1;
        self.filter.page = 0;
        self.request(cx, false)
    }
    pub fn unpin(&mut self, cx: &mut Context<Self>) {
        if let Some(v) = self.pinned.take() {
            self.span(v.range, false, cx)
        }
    }
    pub fn move_point(&mut self, direction: i32, cx: &mut Context<Self>) {
        let Some(first) = self.plot().points.iter().find(|p| p.end != 0) else {
            return;
        };
        let list = self
            .plot()
            .points
            .iter()
            .filter(|p| p.end != 0)
            .collect::<Vec<_>>();
        let cursor = if self.pinned.is_some() {
            self.filter.start
        } else if direction > 0 {
            first.time
        } else {
            self.plot().range.1
        };
        let at = list.partition_point(|p| p.time <= cursor).saturating_sub(1);
        let next = if direction == 0 {
            0
        } else if self.pinned.is_none() {
            if direction > 0 { 0 } else { list.len() - 1 }
        } else {
            (at as i32 + direction).clamp(0, list.len() as i32 - 1) as usize
        };
        let sample = list[next];
        self.pin((sample.time, sample.end), cx);
    }
    pub fn span(&mut self, r: (i64, i64), custom: bool, cx: &mut Context<Self>) {
        self.pinned = None;
        if custom {
            self.monitor.follow = false;
            self.preset = -1
        }
        self.custom = false;
        self.filter.start = r.0;
        self.filter.end = r.1;
        self.filter.page = 0;
        self.request(cx, false)
    }
    pub fn range(&self) -> (i64, i64) {
        if self.busy || self.view.range.0 >= self.view.range.1 {
            (self.filter.start, self.filter.end)
        } else {
            self.view.range
        }
    }
    pub fn pan(&mut self, fraction: f64, cx: &mut Context<Self>) {
        if let Some(b) = &self.current {
            let (a, z) = self.viewport();
            let span = z - a;
            let r = fit(
                a + (fraction * span as f64) as i64,
                span,
                self.library.extent(b),
            );
            if r != (a, z) {
                self.span(r, true, cx)
            }
        }
    }
    pub fn zoom_step(&mut self, factor: f64, cx: &mut Context<Self>) {
        if self.monitor.follow && self.is_native() && self.pinned.is_none() {
            let current = if self.preset > 0 {
                self.preset
            } else {
                let (a, z) = self.viewport();
                z - a
            };
            let next = ((current as f64 * factor).round() as i64).max(5);
            self.preset(next, cx)
        } else {
            self.zoom(0.5, factor, cx)
        }
    }
    pub fn zoom(&mut self, center: f64, factor: f64, cx: &mut Context<Self>) {
        if let Some(b) = &self.current {
            let (a, z) = self.viewport();
            let len = z - a;
            let next = ((len as f64 * factor).round() as i64).max(5);
            let r = fit(
                a + ((len - next) as f64 * center).round() as i64,
                next,
                self.library.extent(b),
            );
            self.span(r, true, cx)
        }
    }
    pub fn begin_custom(&mut self, w: &mut Window, cx: &mut Context<Self>) {
        self.custom = !self.custom;
        self.date_error.clear();
        if self.custom {
            let (a, z) = self.range();
            self.calendar.open((a, z));
            self.calendar.through_latest =
                self.is_native() && self.monitor.follow && self.preset < 0;
            self.refresh_overview(false, cx);
            self.from.update(cx, |v, cx| {
                v.set_value(input_stamp(a), w, cx);
                v.focus(w, cx)
            });
            self.to
                .update(cx, |v, cx| v.set_value(input_stamp(z), w, cx));
        }
        cx.notify();
    }
    pub fn apply_custom(&mut self, w: &mut Window, cx: &mut Context<Self>) {
        if let Some(b) = &self.current {
            let anchored = self.is_native() && self.calendar.through_latest;
            if anchored && !self.monitor.ok() {
                self.date_error = text::follow_offline().into();
                cx.notify();
                return;
            }
            let until = if anchored {
                input_stamp(b.bounds.1)
            } else {
                self.to.read(cx).value().to_string()
            };
            match parse_span(&self.from.read(cx).value(), &until, self.library.extent(b)) {
                Ok(r) => {
                    self.focus.focus(w, cx);
                    self.span(r, true, cx);
                    self.monitor.follow = anchored;
                }
                Err(e) => {
                    self.date_error = e.to_string();
                    cx.notify()
                }
            }
        }
    }
    pub fn drill(&mut self, entry: Option<Entry>, w: &mut Window, cx: &mut Context<Self>) {
        if entry
            .as_ref()
            .is_some_and(|e| e.app.is_none() && e.host.is_none())
        {
            return;
        }
        self.connection_scope = None;
        self.clear_search(w, cx);
        self.filter.app = entry.as_ref().and_then(|e| e.app);
        self.filter.host = entry.as_ref().and_then(|e| e.host.clone());
        if let Some(e) = &entry {
            self.filter.hosts = e.app.is_some();
        } else if let Some(e) = &self.scope {
            self.filter.hosts = e.host.is_some();
        }
        if self.pinned.take().is_some() {
            self.preset = -1;
        }
        self.scope = entry;
        self.page = Page::History;
        self.filter.page = 0;
        self.panel = false;
        self.request(cx, false);
    }
    pub fn back(&mut self, w: &mut Window, cx: &mut Context<Self>) {
        if self.page == Page::Events {
            if self.alerts.editing {
                self.alerts.editing = false;
                cx.notify()
            } else if self.current.is_some() {
                self.change_page(Page::History, w, cx)
            }
            return;
        }
        if self.page == Page::Connections {
            self.connection_back(w, cx);
            return;
        }
        if self.custom {
            self.custom = false
        } else if self.page == Page::Settings {
            if self.dismiss_actions() || matches!(self.transfer, Transfer::Import) {
                if matches!(self.transfer, Transfer::Import) {
                    self.clear_job(cx);
                }
                self.focus.focus(w, cx);
                cx.notify();
                return;
            }
            if !self.transfer.working() {
                self.clear_job(cx);
                if self.current.is_some() {
                    self.page = Page::History;
                }
            }
        } else if !self.search.read(cx).value().is_empty() {
            self.clear_search(w, cx);
            self.filter.page = 0;
            self.request(cx, false)
        } else if self.selected.is_some() || self.panel {
            self.selected = None;
            self.panel = false
        } else if self.pinned.is_some() {
            self.unpin(cx)
        } else if self.scope.is_some() {
            self.drill(None, w, cx)
        } else {
            self.preset(300, cx)
        }
        self.focus.focus(w, cx);
        cx.notify();
    }
}

fn search_dimension(q: &str) -> (&str, Option<bool>) {
    if let Some(v) = q.strip_prefix("app:") {
        return (v.trim(), Some(false));
    }
    if let Some(v) = q.strip_prefix("host:") {
        return (v.trim(), Some(true));
    }
    if q.parse::<std::net::IpAddr>().is_ok() {
        return (q, Some(true));
    }
    let value = q.to_ascii_lowercase();
    if value.ends_with(".exe") || value.contains('\\') {
        return (q, Some(false));
    }
    if let Some((prefix, ext)) = value.rsplit_once('.')
        && !prefix.is_empty()
        && ext.len() > 1
        && ext.chars().all(|c| c.is_ascii_alphabetic())
        && !value.contains([' ', '/', ':'])
    {
        return (q, Some(true));
    }
    (q, None)
}

#[cfg(test)]
mod tests {
    use super::search_dimension;
    #[test]
    fn switch_dimension_on_unambiguous_queries() {
        assert_eq!(search_dimension("orbit.exe"), ("orbit.exe", Some(false)));
        assert_eq!(search_dimension("app:foo.org"), ("foo.org", Some(false)));
        assert_eq!(search_dimension("2001:db8::1").1, Some(true));
        assert_eq!(search_dimension("demo.test").1, Some(true));
        assert_eq!(search_dimension(":443").1, None);
        assert_eq!(search_dimension("hello").1, None);
    }
}
