//! Main-thread AppKit bridge. The item contains aggregate rates only.
use super::{Command, dispatch};
use crate::{
    format::rate,
    strings::{macos as text, menu},
};
use gpui::AsyncApp;
use objc2::{
    DefinedClass, MainThreadOnly, define_class, msg_send,
    rc::Retained,
    runtime::{ProtocolObject, Sel},
    sel,
};
use objc2_app_kit::{
    NSImage, NSMenu, NSMenuItem, NSSquareStatusItemLength, NSStatusBar, NSStatusItem,
};
use objc2_foundation::{
    MainThreadMarker, NSActivityOptions, NSObject, NSObjectProtocol, NSProcessInfo, NSString,
};
use rustwire_core::observation::TrafficKind;
use rustwire_service::recording::State;

struct Actions {
    app: AsyncApp,
    serial: u64,
}

define_class!(
    // SAFETY: This NSObject subclass has no custom deallocation. AppKit
    // creates and calls its target only on the GUI thread.
    #[unsafe(super = NSObject)]
    #[thread_kind = MainThreadOnly]
    #[ivars = Actions]
    struct RustWireRecordingTarget;

    impl RustWireRecordingTarget {
        #[unsafe(method(openRustWire:))]
        fn open(&self, _: &NSMenuItem) { self.queue(Command::Open); }
        #[unsafe(method(stopRustWireRecording:))]
        fn stop(&self, _: &NSMenuItem) { self.queue(Command::Stop); }
        #[unsafe(method(quitRustWire:))]
        fn quit(&self, _: &NSMenuItem) { self.queue(Command::Quit); }
    }
);

impl RustWireRecordingTarget {
    fn queue(&self, command: Command) {
        let Actions { app, serial } = self.ivars();
        let serial = *serial;
        // Do not synchronously re-enter a GPUI update from AppKit.
        app.spawn(async move |cx| cx.update(|cx| dispatch(cx, serial, command)))
            .detach();
    }
}

struct Activity(Retained<ProtocolObject<dyn NSObjectProtocol>>);

impl Drop for Activity {
    fn drop(&mut self) {
        // SAFETY: Created by beginActivity below and ended exactly once.
        unsafe { NSProcessInfo::processInfo().endActivity(&self.0) };
    }
}

pub(super) struct StatusMenu {
    item: Retained<NSStatusItem>,
    headline: Retained<NSMenuItem>,
    detail: Retained<NSMenuItem>,
    stop: Retained<NSMenuItem>,
    open: Retained<NSMenuItem>,
    quit: Retained<NSMenuItem>,
    _target: Retained<RustWireRecordingTarget>,
    activity: Option<Activity>,
    warning: Option<(bool, bool)>,
}

impl StatusMenu {
    pub(super) fn new(app: AsyncApp, serial: u64) -> Option<Self> {
        let mtm = MainThreadMarker::new()?;
        let bar = NSStatusBar::systemStatusBar();
        let item = bar.statusItemWithLength(NSSquareStatusItemLength);
        if item.button(mtm).is_none() {
            bar.removeStatusItem(&item);
            return None;
        }
        let target = RustWireRecordingTarget::alloc(mtm).set_ivars(Actions { app, serial });
        // SAFETY: NSObject's designated initializer, with ivars already initialized.
        let target: Retained<RustWireRecordingTarget> = unsafe { msg_send![super(target), init] };
        let menu = NSMenu::new(mtm);
        menu.setAutoenablesItems(false);
        let add = |title: &str, action: Option<Sel>| {
            // SAFETY: Each selector below takes a single NSMenuItem sender
            // and returns void. StatusMenu keeps the target alive for the menu.
            let entry = unsafe {
                menu.addItemWithTitle_action_keyEquivalent(
                    &NSString::from_str(title),
                    action,
                    &NSString::new(),
                )
            };
            if action.is_some() {
                unsafe { entry.setTarget(Some(&target)) };
            }
            entry.setEnabled(action.is_some());
            entry
        };
        let headline = add(text::menu_live(), None);
        let detail = add(text::menu_starting(), None);
        menu.addItem(&NSMenuItem::separatorItem(mtm));
        let open = add(text::open(), Some(sel!(openRustWire:)));
        let stop = add(text::stop_recording(), Some(sel!(stopRustWireRecording:)));
        menu.addItem(&NSMenuItem::separatorItem(mtm));
        let quit = add(menu::quit(), Some(sel!(quitRustWire:)));
        item.setMenu(Some(&menu));
        let activity = NSProcessInfo::processInfo().beginActivityWithOptions_reason(
            NSActivityOptions::UserInitiatedAllowingIdleSystemSleep,
            &NSString::from_str(text::recorder_activity()),
        );
        Some(Self {
            item,
            headline,
            detail,
            stop,
            open,
            quit,
            _target: target,
            activity: Some(Activity(activity)),
            warning: None,
        })
    }

    #[cfg(feature = "ui-qa")]
    pub(super) fn perform(&self, title: &str) -> bool {
        let Some(menu) = self.item.menu(self._target.mtm()) else {
            return false;
        };
        let index = menu.indexOfItemWithTitle(&NSString::from_str(title));
        if index < 0 {
            return false;
        }
        menu.performActionForItemAtIndex(index);
        true
    }

    #[cfg(feature = "ui-qa")]
    pub(super) fn live(&self) -> bool {
        self.activity.is_some()
            && self.warning.is_some_and(|(warning, _)| !warning)
            && self.detail.title().to_string().contains('↓')
            && self.detail.title().to_string().contains('↑')
    }

    pub(super) fn refresh(&mut self, state: &State) {
        let (warning, message) = status(state, rustwire_core::now());
        let title = if warning {
            text::menu_warning()
        } else {
            text::menu_live()
        };
        if state.finished {
            self.activity = None;
            self.stop.setTitle(&NSString::from_str(text::dismiss()));
        }
        self.detail.setTitle(&NSString::from_str(&message));
        let current = (warning, crate::strings::english());
        if self.warning != Some(current) {
            self.warning = Some(current);
            self.open.setTitle(&NSString::from_str(text::open()));
            self.quit.setTitle(&NSString::from_str(menu::quit()));
            if !state.finished {
                self.stop
                    .setTitle(&NSString::from_str(text::stop_recording()));
            }
            let title = NSString::from_str(title);
            self.headline.setTitle(&title);
            let symbol = if warning {
                "exclamationmark.triangle"
            } else {
                "waveform.path.ecg"
            };
            if let Some(button) = self.item.button(self._target.mtm()) {
                button.setToolTip(Some(&title));
                if let Some(image) = NSImage::imageWithSystemSymbolName_accessibilityDescription(
                    &NSString::from_str(symbol),
                    Some(&title),
                ) {
                    button.setImage(Some(&image));
                } else {
                    button.setTitle(&NSString::from_str("RW"));
                }
            }
        }
    }
}

fn status(state: &State, now: i64) -> (bool, String) {
    if let Some(problem) = state.problem {
        return (true, text::problem(problem).into());
    }
    if state.generation <= 1 && state.committed.is_none() {
        return (false, text::menu_starting().into());
    }
    if let Some(p) = &state.committed
        && (0..=2).contains(&(now - p.bounds.1))
        && let Some([rx, tx]) = p.rates(TrafficKind::External)
    {
        return (false, text::menu_rates(rate(rx), rate(tx)));
    }
    // A valid partial snapshot may have no comparable external total.
    (false, text::no_current_rate().into())
}

impl Drop for StatusMenu {
    fn drop(&mut self) {
        self.item.setMenu(None);
        NSStatusBar::systemStatusBar().removeStatusItem(&self.item);
    }
}

#[cfg(test)]
mod tests {
    use super::{status, text};
    use rustwire_core::{Bytes, observation::TrafficKind};
    use rustwire_service::recording::{Problem, Progress, State};
    #[test]
    fn menu_distinguishes_zero_from_baseline_gaps_and_old_samples() {
        let mut state = State::default();
        assert_eq!(status(&state, 100), (false, text::menu_starting().into()));
        let mut totals = [None; 3];
        totals[TrafficKind::Loopback as usize - 1] = Some(Bytes { rx: 400, tx: 500 });
        state.generation = 2;
        state.committed = Some(Progress {
            bounds: (91, 100),
            elapsed_us: 1_000_000,
            totals,
        });
        assert_eq!(status(&state, 101).1, text::no_current_rate());
        state.committed.as_mut().unwrap().totals[TrafficKind::External as usize - 1] =
            Some(Bytes { rx: 0, tx: 100 });
        assert_eq!(status(&state, 102).1, text::menu_rates("0 B/s", "100 B/s"));
        for now in [99, 103] {
            assert_eq!(status(&state, now).1, text::no_current_rate());
        }
        state.problem = Some(Problem::Write);
        state.finished = true;
        assert_eq!(
            status(&state, 100),
            (true, text::problem(Problem::Write).into())
        );
    }
}
