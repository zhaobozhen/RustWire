//! Process-local opt-in lifetime for the existing snapshot writer. No launch
//! agent, automatic restart, or separate sampler. Only Session owns an extra
//! strong reference to a recorder beyond the lifetime of its window.
mod menu;
#[cfg(feature = "ui-qa")]
pub(crate) mod qa;

use crate::{Desktop, Launch, open_main_window, service::Recording};
use gpui::{App, Entity, Global, Task, WeakEntity};
use rustwire_service::recording::Recorder;
use std::{
    path::{Path, PathBuf},
    rc::Rc,
    time::Duration,
};

struct Background {
    reopen: Launch,
    desktop: Option<WeakEntity<Desktop>>,
    opening: bool,
    serial: u64,
    session: Option<Session>,
}

impl Global for Background {}

struct Session {
    root: PathBuf,
    job: Rc<Recorder>,
    menu: menu::StatusMenu,
    _refresh: Task<()>,
}

pub(crate) fn install(cx: &mut App, first: &Launch) {
    cx.set_global(Background {
        // Launch flags such as --record and --hosts apply exactly once.
        reopen: Launch {
            library: first.library.clone(),
            ..Default::default()
        },
        desktop: None,
        opening: true,
        serial: 0,
        session: None,
    });
    cx.on_window_closed(|cx, _| {
        if cx.windows().is_empty() {
            cx.global_mut::<Background>().desktop = None;
        }
    })
    .detach();
    cx.on_app_quit(|cx| {
        let current = desktop(cx).and_then(|v| v.read(cx).monitor.record.job.clone());
        let session = cx.global_mut::<Background>().session.take();
        let job = session.map(|session| session.job).or(current);
        if let Some(job) = &job {
            job.request_stop();
        }
        let executor = cx.background_executor().clone();
        async move {
            if let Some(job) = job {
                // GPUI has its own bounded shutdown deadline.
                while !job.is_finished() {
                    executor.timer(Duration::from_millis(5)).await;
                }
            }
        }
    })
    .detach();
}

pub(crate) fn attach(cx: &mut App, desktop: &Entity<Desktop>) {
    let bg = cx.global_mut::<Background>();
    bg.desktop = Some(desktop.downgrade());
    bg.opening = false;
}

fn desktop(cx: &App) -> Option<Entity<Desktop>> {
    cx.global::<Background>().desktop.as_ref()?.upgrade()
}

pub(crate) fn reopen(cx: &mut App) {
    if cx.try_global::<Background>().is_none() {
        return;
    }
    if let Some(window) = cx.windows().first() {
        let _ = window.update(cx, |_, window, _| window.activate_window());
    } else {
        let bg = cx.global_mut::<Background>();
        if !bg.opening {
            bg.opening = true;
            let launch = bg.reopen.clone();
            open_main_window(cx, launch);
        }
    }
}

pub(crate) fn resume(cx: &mut App, root: &Path, record: &mut Recording) {
    let bg = cx.global_mut::<Background>();
    let Some(session) = bg.session.as_ref().filter(|s| s.root == root) else {
        return;
    };
    record.latest = session.job.latest();
    record.requested = false;
    if record.latest.finished {
        bg.session = None;
    } else {
        record.keep = true;
        record.job = Some(session.job.clone());
        record.pending = record.latest.bounds.is_none();
    }
}

pub(crate) fn enable(cx: &mut App, root: &Path, job: &Rc<Recorder>) -> bool {
    let bg = cx.global_mut::<Background>();
    if let Some(old) = &bg.session {
        if Rc::ptr_eq(&old.job, job) {
            return true;
        }
        if !old.job.is_finished() {
            return false;
        }
        bg.session = None;
    }
    bg.serial = bg.serial.wrapping_add(1);
    let serial = bg.serial;
    let Some(mut menu) = menu::StatusMenu::new(cx.to_async(), serial) else {
        return false;
    };
    menu.refresh(&job.latest());
    let refresh = cx.spawn(async move |cx| {
        loop {
            cx.background_executor().timer(Duration::from_secs(1)).await;
            if !cx.update(|cx| {
                let bg = cx.global_mut::<Background>();
                let Some(session) = &mut bg.session else {
                    return false;
                };
                if bg.serial != serial {
                    return false;
                }
                let state = session.job.latest();
                session.menu.refresh(&state);
                !state.finished
            }) {
                break;
            }
        }
    });
    cx.global_mut::<Background>().session = Some(Session {
        root: root.into(),
        job: job.clone(),
        menu,
        _refresh: refresh,
    });
    true
}

pub(crate) fn disable(cx: &mut App, job: &Rc<Recorder>) {
    let bg = cx.global_mut::<Background>();
    if bg.session.as_ref().is_some_and(|s| Rc::ptr_eq(job, &s.job)) {
        bg.session = None;
    }
}

#[derive(Clone, Copy)]
enum Command {
    Open,
    Stop,
    Quit,
}

fn dispatch(cx: &mut App, serial: u64, command: Command) {
    let bg = cx.global_mut::<Background>();
    // A queued AppKit action must not affect a later recording.
    if bg.serial != serial || bg.session.is_none() {
        return;
    }
    match command {
        Command::Open => {
            if !(cfg!(feature = "ui-qa") && std::env::var_os("RUSTWIRE_QA_DIR").is_some()) {
                cx.activate(true);
            }
            reopen(cx);
        }
        Command::Stop => {
            if let Some(session) = bg.session.take() {
                session.job.request_stop();
                if let Some(view) = desktop(cx) {
                    view.update(cx, |s, cx| {
                        if s.monitor
                            .record
                            .job
                            .as_ref()
                            .is_some_and(|job| Rc::ptr_eq(job, &session.job))
                        {
                            s.stop_recording(cx);
                        }
                    });
                }
            }
        }
        Command::Quit => cx.quit(),
    }
}
