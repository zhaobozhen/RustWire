//! One clock per desktop. Only structural changes start transitions, so a
//! query, new traffic sample or moving the crosshair cannot restart one.
use crate::state::{Desktop, Page};
use gpui::{Animation, App, Window, ease_out_quint};
use std::time::{Duration, Instant};

const TRAVEL: Duration = Duration::from_millis(230);
const REVEAL: Duration = Duration::from_millis(185);
const QUICK: Duration = Duration::from_millis(135);
const DISMISS: Duration = Duration::from_millis(155);

#[derive(Default, Clone, Copy)]
enum Ease {
    #[default]
    Travel,
    Open,
    Close,
}

impl Ease {
    fn sample(self, time: f32) -> f32 {
        let t = time.clamp(0., 1.);
        match self {
            // Quintic smoothstep has zero velocity and acceleration at both ends.
            Self::Travel => t.powi(3) * (10. + t * (6. * t - 15.)),
            // The entry covers more distance early. The exit gathers speed
            // later and settles before the panel disappears.
            Self::Open => 1. - (1. - t).powi(4) * (1. + 4. * t),
            Self::Close => t.powi(3) * (4. - 3. * t),
        }
        .clamp(0., 1.)
    }
}

pub fn appear() -> Animation {
    Animation::new(QUICK).with_easing(ease_out_quint())
}

#[derive(Default)]
struct Tween {
    from: f32,
    to: f32,
    start: Option<Instant>,
    duration: Duration,
    ease: Ease,
}

impl Tween {
    fn snap(&mut self, target: f32) {
        self.to = target;
        self.from = target;
        self.start = None;
    }

    fn play(&mut self, from: f32, to: f32, now: Instant, duration: Duration) {
        self.from = from;
        self.to = to;
        self.start = (from != to).then_some(now);
        self.duration = duration;
        self.ease = if duration == TRAVEL {
            Ease::Travel
        } else if duration == DISMISS {
            Ease::Close
        } else {
            Ease::Open
        };
    }

    fn value(&mut self, now: Instant) -> f32 {
        let Some(start) = self.start else {
            return self.to;
        };
        let elapsed = now.saturating_duration_since(start);
        if elapsed >= self.duration {
            self.start = None;
            return self.to;
        }
        let t = elapsed.as_secs_f32() / self.duration.as_secs_f32();
        let progress = self.ease.sample(t);
        self.from + (self.to - self.from) * progress
    }

    fn reveal(&mut self, visible: bool, now: Instant, snap: bool) -> f32 {
        self.approach(
            f32::from(visible),
            now,
            if visible { REVEAL } else { DISMISS },
            snap,
        )
    }

    fn approach(&mut self, target: f32, now: Instant, duration: Duration, snap: bool) -> f32 {
        if snap {
            self.snap(target);
        } else if self.to != target {
            let from = self.value(now);
            self.play(from, target, now, duration);
        }
        self.value(now)
    }
}

#[derive(Clone, Copy, PartialEq)]
struct Route {
    page: Page,
    index: usize,
    hosts: bool,
    processes: bool,
    map: bool,
    calendar: bool,
    details: bool,
    socket: bool,
    diagnostics: bool,
}

impl Route {
    fn chart(self) -> bool {
        matches!(self.page, Page::Apps | Page::Hosts | Page::History)
    }
}

#[derive(Clone, Copy, Default)]
pub struct Frame {
    #[cfg(any(test, feature = "ui-qa"))]
    pub nav: f32,
    pub weights: [f32; crate::navigation::TAB_COUNT],
    pub stretch: f32,
    pub graph: f32,
    pub inspector: f32,
    pub socket: f32,
    pub page_x: f32,
    pub opacity: f32,
    pub picker: f32,
    pub ranking: f32,
    pub diagnostics: f32,
}

#[derive(Default)]
pub struct Motion {
    #[cfg(feature = "ui-qa")]
    pub sample_time: Option<Instant>,
    previous: Option<Route>,
    // Reuse only an index into the same immutable result on the way out.
    // Neither a private row nor a previous query is retained by the animation.
    inspector_row: Option<(std::sync::Weak<rustwire_core::View>, usize)>,
    nav: Tween,
    nav_start: [f32; crate::navigation::TAB_COUNT],
    stretch: Tween,
    graph: Tween,
    inspector: Tween,
    socket: Tween,
    enter: Tween,
    picker: Tween,
    ranking: Tween,
    diagnostics: Tween,
    pub frame: Frame,
    pub running: bool,
}

impl Motion {
    fn marker(&mut self, index: usize, now: Instant) -> [f32; crate::navigation::TAB_COUNT] {
        let progress = self.nav.value(now);
        let mut weights = self.nav_start.map(|part| part * (1. - progress));
        weights[index] += progress;
        weights
    }

    fn step(&mut self, route: Route, now: Instant, reduced: bool) {
        let old = self.previous.replace(route);
        let immediate = reduced || old.is_none();
        let old = old.unwrap_or(route);
        let different = old.page != route.page;
        let both_charts = route.chart() && old.chart();
        let switching_list =
            !different && (old.processes != route.processes || old.map != route.map);
        if immediate {
            self.enter.snap(0.);
            self.ranking.snap(1.);
            self.nav.snap(1.);
            self.stretch.snap(0.);
        } else if different || switching_list {
            if different {
                self.nav_start = self.marker(old.index, now);
                self.nav.play(0., 1., now, TRAVEL);
                let length = self.frame.stretch;
                self.stretch.play(length, 0., now, TRAVEL);
            }
            if both_charts {
                self.enter.snap(0.);
            } else {
                let forward = if different {
                    route.index > old.index
                } else {
                    route.map || route.processes && !old.map
                };
                self.enter
                    .play(if forward { 14. } else { -14. }, 0., now, REVEAL);
            }
        }
        if !immediate && both_charts && route.hosts != old.hosts {
            self.ranking.play(0., 1., now, QUICK);
        }
        let page_x = self.enter.value(now);
        let weights = self.marker(route.index, now);
        let phase = self.nav.value(now);
        self.frame = Frame {
            #[cfg(any(test, feature = "ui-qa"))]
            nav: weights
                .iter()
                .enumerate()
                .map(|(i, weight)| i as f32 * weight)
                .sum(),
            weights,
            stretch: (self.stretch.value(now) + phase * (1. - phase) * 4.).min(1.),
            graph: self.graph.approach(
                f32::from(route.page == Page::History),
                now,
                TRAVEL,
                immediate || !both_charts,
            ),
            inspector: self
                .inspector
                .reveal(route.details, now, immediate || !both_charts),
            socket: self
                .socket
                .reveal(route.socket, now, immediate || different || switching_list),
            picker: self
                .picker
                .reveal(route.calendar, now, immediate || different),
            diagnostics: self
                .diagnostics
                .reveal(route.diagnostics, now, immediate || different),
            ranking: self.ranking.value(now),
            page_x,
            opacity: 1. - page_x.abs() / 28.,
        };
        self.running = [
            &self.nav,
            &self.graph,
            &self.inspector,
            &self.socket,
            &self.enter,
            &self.picker,
            &self.ranking,
            &self.diagnostics,
        ]
        .iter()
        .any(|channel| channel.start.is_some());
    }
}

#[cfg(target_os = "macos")]
fn system_reduced() -> bool {
    objc2_app_kit::NSWorkspace::sharedWorkspace().accessibilityDisplayShouldReduceMotion()
}

#[cfg(windows)]
fn system_reduced() -> bool {
    use windows_sys::Win32::UI::WindowsAndMessaging::{
        SPI_GETCLIENTAREAANIMATION, SystemParametersInfoW,
    };
    let mut enabled = 0i32;
    // SAFETY: this query writes one BOOL; it never changes a system preference.
    let ok = unsafe {
        SystemParametersInfoW(
            SPI_GETCLIENTAREAANIMATION,
            0,
            std::ptr::addr_of_mut!(enabled).cast(),
            0,
        )
    };
    ok != 0 && enabled == 0
}

impl Desktop {
    pub fn displayed_row(&self) -> Option<&rustwire_core::Entry> {
        if self.panel {
            return self.selected.and_then(|i| self.view.rows.get(i));
        }
        let (view, index) = self.motion.inspector_row.as_ref()?;
        if self.busy || view.as_ptr() != std::sync::Arc::as_ptr(&self.view) {
            return None;
        }
        self.view.rows.get(*index)
    }

    pub fn sync_motion_preference(&self, cx: &mut App) {
        cx.set_reduce_motion(self.prefs.reduce_motion || system_reduced());
    }

    pub fn update_motion(&mut self, window: &Window, cx: &App) {
        #[cfg(target_os = "macos")]
        let processes = self.page == Page::Connections && self.connections.in_process_view();
        #[cfg(windows)]
        let processes = false;
        let chart = matches!(self.page, Page::History | Page::Apps | Page::Hosts);
        let route = Route {
            page: self.page,
            index: crate::navigation::tab_index(self.page),
            hosts: chart && self.filter.hosts,
            processes,
            map: self.page == Page::Connections && self.connections.in_map(),
            calendar: chart && self.custom && self.current.is_some(),
            details: chart && self.panel,
            socket: !processes
                && self.page == Page::Connections
                && self.connections.picked.is_some(),
            diagnostics: self.page == Page::Settings && self.monitor.diagnostics,
        };
        #[cfg(feature = "ui-qa")]
        let now = self.motion.sample_time.unwrap_or_else(Instant::now);
        #[cfg(not(feature = "ui-qa"))]
        let now = Instant::now();
        self.motion.step(
            route,
            now,
            self.loading
                || cx.reduce_motion()
                || self.side_drag.is_some()
                || self.split_origin.is_some(),
        );
        if route.details {
            self.motion.inspector_row = self
                .selected
                .map(|index| (std::sync::Arc::downgrade(&self.view), index));
        } else if self.motion.frame.inspector == 0. {
            self.motion.inspector_row = None;
        }
        if self.motion.running {
            window.request_animation_frame();
        }
    }
}

#[cfg(test)]
mod tests {
    use super::{Motion, Page, REVEAL, Route, TRAVEL};
    use std::time::Instant;

    fn route(page: Page) -> Route {
        Route {
            page,
            index: crate::navigation::tab_index(page),
            hosts: page == Page::Hosts,
            processes: false,
            map: false,
            calendar: false,
            details: false,
            socket: false,
            diagnostics: false,
        }
    }

    #[test]
    fn easing_is_nonlinear_monotone_and_stays_in_range() {
        use super::Ease;
        for ease in [Ease::Travel, Ease::Open, Ease::Close] {
            assert_eq!(ease.sample(0.), 0.);
            assert_eq!(ease.sample(1.), 1.);
            assert!((ease.sample(0.25) - 0.25).abs() > 0.05);
            let mut previous = 0.;
            for i in 1..=100 {
                let value = ease.sample(i as f32 / 100.);
                assert!((previous..=1.).contains(&value));
                previous = value;
            }
        }
        assert!(Ease::Open.sample(0.5) > 0.5);
        assert!(Ease::Close.sample(0.5) < 0.5);
    }

    #[test]
    fn skipping_tabs_stretches_once_and_reversal_keeps_the_real_marker_position() {
        let mut m = Motion::default();
        let now = Instant::now();
        m.step(route(Page::History), now, false);
        m.step(route(Page::Settings), now, false);
        let midway = now + TRAVEL / 2;
        m.step(route(Page::Settings), midway, false);
        assert_eq!(m.frame.weights, [0.5, 0., 0., 0., 0., 0., 0.5]);
        assert_eq!(m.frame.stretch, 1.);
        let before = m.frame.weights;
        m.step(route(Page::Apps), midway, false);
        assert_eq!(m.frame.weights, before);
        assert_eq!(m.frame.stretch, 1.);
        m.step(route(Page::Apps), midway + TRAVEL, false);
        assert_eq!(m.frame.weights[1], 1.);
        assert_eq!(m.frame.stretch, 0.);
    }

    #[test]
    fn repeated_updates_do_not_replay_and_tab_reversal_is_continuous() {
        let start = Instant::now();
        let mut motion = Motion::default();
        motion.step(route(Page::History), start, false);
        assert!(!motion.running);
        motion.step(route(Page::Hosts), start, false);
        let mid = start + TRAVEL / 2;
        motion.step(route(Page::Hosts), mid, false);
        let half = motion.frame;
        assert!(half.nav > 0. && half.nav < 2. && half.graph > 0. && half.graph < 1.);
        motion.step(route(Page::History), mid, false);
        assert_eq!(
            (motion.frame.nav, motion.frame.graph),
            (half.nav, half.graph)
        );
        motion.step(route(Page::History), mid + TRAVEL, false);
        assert_eq!((motion.frame.nav, motion.frame.graph), (0., 1.));
        assert!(!motion.running);
    }

    #[test]
    fn an_interrupted_drawer_reverses_and_reduce_motion_snaps_every_channel() {
        let now = Instant::now();
        let mut m = Motion::default();
        let mut r = route(Page::History);
        m.step(r, now, false);
        r.details = true;
        m.step(r, now, false);
        let mid = now + REVEAL / 2;
        m.step(r, mid, false);
        let width = m.frame.inspector;
        r.details = false;
        m.step(r, mid, false);
        assert!(width > 0. && width < 1.);
        assert_eq!(m.frame.inspector, width);
        m.step(route(Page::Connections), mid, false);
        assert!(m.running);
        m.step(route(Page::Connections), mid, true);
        assert_eq!(m.frame.page_x, 0.);
        assert_eq!(m.frame.opacity, 1.);
        assert!(!m.running);
    }
}
