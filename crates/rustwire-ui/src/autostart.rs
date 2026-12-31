//! Login is a per-user OS preference, independent of the library and recorder.
use crate::{state::Desktop, strings::settings as text};
use gpui::{AppContext, Context};

#[cfg(target_os = "macos")]
mod macos;
#[cfg(windows)]
mod windows;

type Result<T> = std::result::Result<T, &'static str>;

#[derive(Default)]
pub struct LoginItem {
    pub enabled: Option<bool>,
    pub busy: bool,
    pub notice: Option<&'static str>,
}

fn sync(request: Option<bool>) -> Result<bool> {
    // A synthetic UI session must never change the user's login items.
    #[cfg(feature = "ui-qa")]
    if std::env::var_os("RUSTWIRE_QA_DIR").is_some() {
        use std::sync::atomic::{AtomicBool, Ordering};
        static ENABLED: AtomicBool = AtomicBool::new(false);
        if let Some(enabled) = request {
            if std::env::var("RUSTWIRE_QA_VIEW").as_deref() == Ok("autostart-error") {
                return Err(text::login_write_error());
            }
            ENABLED.store(enabled, Ordering::Relaxed);
        }
        return Ok(ENABLED.load(Ordering::Relaxed));
    }
    #[cfg(windows)]
    return windows::sync(request);
    #[cfg(target_os = "macos")]
    return macos::sync(request);
}

impl Desktop {
    pub fn sync_autostart(&mut self, request: Option<bool>, cx: &mut Context<Self>) {
        let item = &mut self.autostart;
        if item.busy || (request.is_some() && item.enabled.is_none()) {
            return;
        }
        item.busy = true;
        item.notice = None;
        let task = cx.background_spawn(async move {
            match sync(request) {
                Ok(actual) if request.is_none_or(|wanted| wanted == actual) => (Some(actual), None),
                Ok(actual) => (Some(actual), Some(text::login_write_error())),
                Err(error) if request.is_some() => (sync(None).ok(), Some(error)),
                Err(error) => (None, Some(error)),
            }
        });
        cx.spawn(async move |this, cx| {
            let (enabled, notice) = task.await;
            let _ = this.update(cx, |s, cx| {
                s.autostart = LoginItem {
                    enabled,
                    notice,
                    busy: false,
                };
                cx.notify();
            });
        })
        .detach();
        cx.notify();
    }
}
