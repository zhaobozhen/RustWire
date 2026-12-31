#[cfg(windows)]
#[path = "tray_win.rs"]
mod imp;
#[cfg(windows)]
pub use imp::*;
#[cfg(not(windows))]
pub use imp::*;

#[cfg(not(windows))]
mod imp {
    use gpui::Window;

    pub struct Tray;

    impl Tray {
        pub fn attach(_wnd: &Window) -> Option<Self> {
            None
        }
        pub fn update(&self, _tip: &str) -> bool {
            false
        }
        pub fn alert(&self) {}
        pub fn try_hide(&self) -> bool {
            false
        }
    }

    #[cfg(target_os = "macos")]
    fn ns_window(wnd: &Window) -> Option<objc2::rc::Retained<objc2_app_kit::NSWindow>> {
        use raw_window_handle::{HasWindowHandle, RawWindowHandle};
        let RawWindowHandle::AppKit(handle) = HasWindowHandle::window_handle(wnd).ok()?.as_raw()
        else {
            return None;
        };
        // SAFETY: AppKit handle references a live NSView owned by this window on the main thread.
        let view = unsafe { &*handle.ns_view.as_ptr().cast::<objc2_app_kit::NSView>() };
        view.window()
    }

    #[cfg(not(target_os = "macos"))]
    pub fn topmost(_wnd: &Window, _enabled: bool) -> bool {
        false
    }

    #[cfg(target_os = "macos")]
    pub fn topmost(wnd: &Window, enabled: bool) -> bool {
        let Some(window) = ns_window(wnd) else {
            return false;
        };
        window.setLevel(if enabled {
            objc2_app_kit::NSFloatingWindowLevel
        } else {
            objc2_app_kit::NSNormalWindowLevel
        });
        true
    }

    #[cfg(all(target_os = "macos", feature = "ui-qa"))]
    pub fn is_topmost(wnd: &Window) -> bool {
        ns_window(wnd).is_some_and(|w| w.level() == objc2_app_kit::NSFloatingWindowLevel)
    }

    #[cfg(all(not(target_os = "macos"), feature = "ui-qa"))]
    pub fn is_topmost(_wnd: &Window) -> bool {
        false
    }
}
