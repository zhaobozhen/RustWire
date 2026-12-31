//! Application-level, no-capture check. The test must outlive its first
//! window. check_source requires an unused temporary library for this mode.
use super::{Background, Command, desktop, dispatch, reopen};
use crate::{
    Desktop,
    strings::{macos as text, menu},
};
use gpui::*;
use rustwire_service::recording::History;
use std::{fmt::Write, path::PathBuf, rc::Rc, time::Duration};

pub(crate) fn run(cx: &mut App) {
    if std::env::var("RUSTWIRE_QA_VIEW").as_deref() != Ok("live-mac-background") {
        return;
    }
    let Some(folder) = std::env::var_os("RUSTWIRE_QA_DIR").map(PathBuf::from) else {
        return;
    };
    cx.spawn(async move |cx| {
        let mut log = String::new();
        let completed = exercise(cx, &mut log).await;
        if !completed {
            log.push_str("FAIL lifecycle interrupted\n");
        }
        std::fs::write(folder.join("tests.log"), log).unwrap();
        cx.update(|cx| {
            if !(completed && action(cx, menu::quit())) {
                cx.quit();
            }
        });
    })
    .detach();
}

fn action(cx: &App, title: &str) -> bool {
    cx.global::<Background>()
        .session
        .as_ref()
        .is_some_and(|s| s.menu.perform(title))
}

fn change(cx: &mut AsyncApp, apply: impl FnOnce(&mut Desktop, &mut Window, &mut Context<Desktop>)) {
    cx.update(|cx| {
        let Some(view) = desktop(cx) else { return };
        if let Some(window) = cx.windows().first() {
            let _ = window.update(cx, |_, w, cx| view.update(cx, |s, cx| apply(s, w, cx)));
        }
    });
}

fn close(cx: &mut AsyncApp) {
    cx.update(|cx| {
        if let Some(window) = cx.windows().first() {
            let _ = window.update(cx, |_, w, cx| {
                w.dispatch_keystroke(Keystroke::parse("cmd-w").unwrap(), cx)
            });
        }
    });
}

async fn wait(cx: &mut AsyncApp, mut ready: impl FnMut(&App) -> bool) -> bool {
    for _ in 0..145 {
        cx.background_executor()
            .timer(Duration::from_millis(60))
            .await;
        if cx.update(|cx| ready(cx)) {
            return true;
        }
    }
    false
}

async fn disk(cx: &mut AsyncApp, library: &History, occupied: bool, after: i64) -> Option<i64> {
    for _ in 0..90 {
        let history = library.clone();
        let found = cx
            .background_spawn(async move {
                let peer = history.peer(true).ok()?;
                let end = peer.latest?.bounds.1;
                (peer.occupied == occupied && end >= after).then_some(end)
            })
            .await;
        if found.is_some() {
            return found;
        }
        cx.background_executor()
            .timer(Duration::from_millis(80))
            .await;
    }
    None
}

fn stopped(cx: &App) -> bool {
    desktop(cx).is_some_and(|v| {
        let s = v.read(cx);
        !s.loading && !s.monitor.record.tracking() && !s.monitor.record.keep
    }) && cx.global::<Background>().session.is_none()
}

fn closed(cx: &App) -> bool {
    cx.windows().is_empty() && desktop(cx).is_none()
}

async fn exercise(cx: &mut AsyncApp, report: &mut String) -> bool {
    macro_rules! check {
        ($name:literal,$ok:expr) => {{
            let ok = $ok;
            writeln!(report, "{} {}", if ok { "PASS" } else { "FAIL" }, $name).unwrap();
            if !ok {
                return false;
            }
        }};
    }
    check!(
        "window starts idle with no background preference",
        wait(cx, stopped).await
    );
    let history = cx.update(|cx| History::in_library(&desktop(cx).unwrap().read(cx).library.root));
    change(cx, |s, _, cx| s.toggle_background(cx));
    check!(
        "enabling alone never starts a writer",
        cx.update(|cx| {
            let r = &desktop(cx).unwrap().read(cx).monitor.record;
            r.keep && !r.active() && cx.global::<Background>().session.is_none()
        })
    );
    change(cx, |s, w, cx| s.toggle_recording(w, cx));
    check!(
        "native status item updates from committed totals",
        wait(cx, |cx| {
            cx.global::<Background>()
                .session
                .as_ref()
                .is_some_and(|s| s.menu.live() && s.job.latest().writes >= 2)
        })
        .await
    );
    let (serial, old, last) = cx.update(|cx| {
        let bg = cx.global::<Background>();
        let job = &bg.session.as_ref().unwrap().job;
        (
            bg.serial,
            Rc::downgrade(job),
            job.latest().bounds.unwrap().1,
        )
    });
    close(cx);
    check!(
        "command-w releases the first window",
        wait(cx, closed).await
    );
    let advanced = disk(cx, &history, true, last + 2).await;
    check!(
        "reader sees later commits with no windows",
        advanced.is_some() && cx.update(|app| closed(app))
    );
    check!(
        "native menu accepts reopen",
        cx.update(|cx| action(cx, text::open()))
    );
    check!(
        "reopen follows the very same recorder",
        wait(cx, |cx| desktop(cx).is_some_and(|v| {
            let s = v.read(cx);
            let r = &s.monitor.record;
            !s.loading
                && !s.busy
                && s.monitor.follow
                && r.keep
                && !r.peer
                && r.active()
                && r.job
                    .as_ref()
                    .is_some_and(|job| Rc::downgrade(job).ptr_eq(&old))
                && s.view.range.1 >= advanced.unwrap()
        }))
        .await
    );
    change(cx, |s, _, cx| s.toggle_background(cx));
    check!(
        "turning off retention keeps the window recorder",
        cx.update(|cx| {
            let v = desktop(cx).unwrap();
            let r = &v.read(cx).monitor.record;
            r.active() && !r.keep && cx.global::<Background>().session.is_none()
        })
    );
    change(cx, |s, _, cx| s.toggle_background(cx));
    cx.update(|cx| dispatch(cx, serial, Command::Stop));
    check!(
        "a stale menu callback cannot stop a newer session",
        cx.update(|cx| {
            let bg = cx.global::<Background>();
            bg.serial != serial && bg.session.as_ref().is_some_and(|s| !s.job.is_finished())
        })
    );
    check!(
        "menu stop accepted with window open",
        cx.update(|cx| action(cx, text::stop_recording()))
    );
    check!(
        "menu stop clears UI ownership and releases the lock",
        wait(cx, stopped).await && disk(cx, &history, false, last).await.is_some()
    );
    change(cx, |s, w, cx| s.toggle_recording(w, cx));
    check!(
        "new session defaults to window lifetime",
        wait(cx, |cx| desktop(cx).is_some_and(|v| {
            let r = &v.read(cx).monitor.record;
            r.active() && !r.keep && r.latest.writes > 0
        }))
        .await
    );
    close(cx);
    check!(
        "ordinary close releases the writer",
        wait(cx, closed).await && disk(cx, &history, false, last).await.is_some()
    );
    cx.update(reopen);
    check!(
        "Dock reopen does not restart writing",
        wait(cx, stopped).await
    );
    change(cx, |s, w, cx| {
        s.toggle_background(cx);
        s.toggle_recording(w, cx);
    });
    check!(
        "recording can opt in again",
        wait(cx, |cx| cx
            .global::<Background>()
            .session
            .as_ref()
            .is_some_and(|s| s.job.latest().writes > 0))
        .await
    );
    close(cx);
    check!(
        "menu stop is available with no window",
        wait(cx, closed).await && cx.update(|cx| action(cx, text::stop_recording()))
    );
    let final_end = disk(cx, &history, false, last).await;
    check!("no-window stop releases the history", final_end.is_some());
    cx.background_executor()
        .timer(Duration::from_millis(1300))
        .await;
    check!(
        "stopped history stays unchanged",
        disk(cx, &history, false, last).await == final_end
            && cx.update(|cx| closed(cx) && cx.global::<Background>().session.is_none())
    );
    cx.update(reopen);
    check!(
        "reopened history is readable",
        wait(cx, |cx| stopped(cx)
            && desktop(cx).is_some_and(|v| v.read(cx).view.covered > 0))
        .await
    );
    change(cx, |s, w, cx| {
        s.toggle_background(cx);
        s.toggle_recording(w, cx);
    });
    check!(
        "active record before stopping observation",
        wait(cx, |cx| cx
            .global::<Background>()
            .session
            .as_ref()
            .is_some_and(|s| s.job.latest().writes > 0))
        .await
    );
    change(cx, |s, w, cx| s.toggle_observation(w, cx));
    check!(
        "stop observation cancels retention",
        cx.update(|cx| stopped(cx) && desktop(cx).unwrap().read(cx).monitor.stopped)
            && disk(cx, &history, false, last).await.is_some()
    );
    change(cx, |s, w, cx| {
        s.toggle_background(cx);
        s.toggle_recording(w, cx);
    });
    check!(
        "menu quit fixture ready",
        wait(cx, |cx| cx
            .global::<Background>()
            .session
            .as_ref()
            .is_some_and(|s| s.job.latest().writes > 0))
        .await
    );
    close(cx);
    check!(
        "final window closes while still recording",
        wait(cx, closed).await
    );
    true
}
