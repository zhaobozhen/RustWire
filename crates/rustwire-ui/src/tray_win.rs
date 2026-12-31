use crate::strings::windows as text;
use gpui::Window;
use raw_window_handle::{HasWindowHandle, RawWindowHandle};
use std::ptr::null;
use windows_sys::{
    Win32::{
        Foundation::*,
        System::LibraryLoader::GetModuleHandleW,
        UI::{Shell::*, WindowsAndMessaging::*},
    },
    core::w,
};

const CALLBACK: u32 = WM_APP + 245;
const EXIT_DESKTOP: u32 = WM_APP + 246;
const SUBCLASS: usize = 0x5257;
fn data(hwnd: HWND, tip: &str) -> NOTIFYICONDATAW {
    let mut info = NOTIFYICONDATAW {
        cbSize: size_of::<NOTIFYICONDATAW>() as u32,
        hWnd: hwnd,
        uID: 1,
        uFlags: NIF_ICON | NIF_TIP | NIF_MESSAGE,
        uCallbackMessage: CALLBACK,
        hIcon: unsafe { LoadIconW(GetModuleHandleW(null()), std::ptr::without_provenance(1)) },
        ..Default::default()
    };
    for (slot, unit) in info.szTip.iter_mut().take(127).zip(tip.encode_utf16()) {
        *slot = unit
    }
    info
}
fn reveal(hwnd: HWND) {
    unsafe {
        // SW_RESTORE would also un-maximize a hidden maximized window.
        ShowWindow(
            hwnd,
            if IsIconic(hwnd) != 0 {
                SW_RESTORE
            } else {
                SW_SHOW
            },
        );
        SetForegroundWindow(hwnd);
    }
}
unsafe extern "system" fn procedure(
    hwnd: HWND,
    msg: u32,
    wp: WPARAM,
    lp: LPARAM,
    _id: usize,
    taskbar: usize,
) -> LRESULT {
    unsafe {
        if msg == WM_NCDESTROY {
            Shell_NotifyIconW(NIM_DELETE, &data(hwnd, ""));
            RemoveWindowSubclass(hwnd, Some(procedure), SUBCLASS);
        } else if msg == EXIT_DESKTOP {
            // Only an explicit tray exit goes straight to GPUI's normal
            // close handler. Keep WM_NCDESTROY responsible for icon cleanup.
            return DefSubclassProc(hwnd, WM_CLOSE, 0, 0);
        } else if msg == WM_CLOSE && Tray(hwnd).try_hide() {
            return 0;
        } else if taskbar != 0 && msg == taskbar as u32 {
            if Shell_NotifyIconW(NIM_ADD, &data(hwnd, "RustWire")) == 0
                && !Tray(hwnd).update(text::restore_window())
                && IsWindowVisible(hwnd) == 0
            {
                // Explorer restarted but the icon could not be restored.
                ShowWindowAsync(hwnd, SW_SHOWNOACTIVATE);
            }
        } else if msg == CALLBACK && wp == 1 {
            match lp as u32 {
                WM_LBUTTONUP => reveal(hwnd),
                WM_RBUTTONUP => {
                    let mut pos = POINT::default();
                    GetCursorPos(&mut pos);
                    let menu = CreatePopupMenu();
                    if !menu.is_null() {
                        AppendMenuW(menu, MF_STRING, 1, text::show_app());
                        AppendMenuW(menu, MF_SEPARATOR, 0, null());
                        AppendMenuW(menu, MF_STRING, 2, text::quit_desktop());
                        SetForegroundWindow(hwnd);
                        let choice = TrackPopupMenu(
                            menu,
                            TPM_RETURNCMD | TPM_RIGHTBUTTON,
                            pos.x,
                            pos.y,
                            0,
                            hwnd,
                            null(),
                        );
                        DestroyMenu(menu);
                        match choice {
                            1 => reveal(hwnd),
                            2 => {
                                PostMessageW(hwnd, EXIT_DESKTOP, 0, 0);
                            }
                            _ => (),
                        }
                    }
                }
                _ => (),
            }
            return 0;
        }
        DefSubclassProc(hwnd, msg, wp, lp)
    }
}
fn window_handle(wnd: &Window) -> Option<HWND> {
    let RawWindowHandle::Win32(raw) = HasWindowHandle::window_handle(wnd).ok()?.as_raw() else {
        return None;
    };
    Some(raw.hwnd.get() as HWND)
}

/// Explorer may not be ready yet at sign-in. Leave a taskbar window instead
/// of starting a desktop process the user cannot reopen or quit.
pub fn show_without_icon(wnd: &Window) {
    if let Some(hwnd) = window_handle(wnd) {
        unsafe {
            ShowWindowAsync(hwnd, SW_SHOWNOACTIVATE);
        }
    }
}

/// Only the caller's own GPUI window changes Z order. Do not activate or
/// unhide it, in particular when restoring a saved preference.
pub fn topmost(wnd: &Window, enabled: bool) -> bool {
    let Some(hwnd) = window_handle(wnd) else {
        return false;
    };
    let order = if enabled {
        HWND_TOPMOST
    } else {
        HWND_NOTOPMOST
    };
    // SAFETY: hwnd is valid for this event on the window's UI thread.
    unsafe {
        SetWindowPos(
            hwnd,
            order,
            0,
            0,
            0,
            0,
            SWP_NOACTIVATE | SWP_NOMOVE | SWP_NOSIZE | SWP_NOOWNERZORDER,
        ) != 0
    }
}

#[cfg(feature = "ui-qa")]
pub fn is_topmost(wnd: &Window) -> bool {
    window_handle(wnd).is_some_and(|hwnd| unsafe {
        GetWindowLongPtrW(hwnd, GWL_EXSTYLE) as u32 & WS_EX_TOPMOST != 0
    })
}

pub struct Tray(HWND);

/// Exercise a real GPUI window and notification icon without touching the
/// user's desktop window, service, or history. The harness checks process exit.
#[cfg(feature = "ui-qa")]
pub(crate) async fn check_close(
    cx: &mut gpui::AsyncWindowContext,
    entity: &gpui::Entity<crate::state::Desktop>,
    folder: &std::path::Path,
) {
    use std::{io::Write, time::Duration};
    let mut log = std::fs::File::create(folder.join("tests.log")).unwrap();
    let hwnd = cx
        .update(|w, cx| {
            entity.update(cx, |s, _| {
                let tray = Tray::attach(w)?;
                let hwnd = tray.0;
                s.monitor.tray = Some(tray);
                Some(hwnd)
            })
        })
        .unwrap()
        .expect("test notification icon");
    // Start off-screen without activating the test window.
    unsafe {
        assert_ne!(
            SetWindowPos(
                hwnd,
                HWND_BOTTOM,
                -28000,
                -28000,
                0,
                0,
                SWP_NOACTIVATE | SWP_NOSIZE | SWP_SHOWWINDOW
            ),
            0
        );
        assert_ne!(IsWindowVisible(hwnd), 0);
    }
    for (msg, wp, lp, visible, name) in [
        (WM_CLOSE, 0, 0, false, "title bar close hides window"),
        (
            CALLBACK,
            1,
            WM_LBUTTONUP as isize,
            true,
            "tray click restores window",
        ),
        (
            WM_SYSCOMMAND,
            SC_CLOSE as usize,
            0,
            false,
            "system close hides window",
        ),
    ] {
        writeln!(log, "posting {name}").unwrap();
        unsafe {
            assert_ne!(PostMessageW(hwnd, msg, wp, lp), 0);
        }
        let mut ok = false;
        for _ in 0..60 {
            cx.background_executor()
                .timer(Duration::from_millis(25))
                .await;
            if cx
                .update(|w, app| {
                    window_handle(w) == Some(hwnd)
                        && (unsafe { IsWindowVisible(hwnd) } != 0) == visible
                        && entity
                            .read(app)
                            .monitor
                            .tray
                            .as_ref()
                            .is_some_and(|t| t.update("RustWire QA"))
                })
                .unwrap_or(false)
            {
                ok = true;
                break;
            }
        }
        if !ok {
            writeln!(log, "FAIL {name}").unwrap();
            let _ = cx.update(|w, _| w.remove_window());
            return;
        }
        writeln!(log, "PASS {name}").unwrap();
    }
    writeln!(log, "posting explicit tray exit").unwrap();
    unsafe {
        assert_ne!(PostMessageW(hwnd, EXIT_DESKTOP, 0, 0), 0);
    }
}

impl Tray {
    pub fn attach(wnd: &Window) -> Option<Self> {
        let hwnd = window_handle(wnd)?;
        unsafe {
            let taskbar = RegisterWindowMessageW(w!("TaskbarCreated"));
            if SetWindowSubclass(hwnd, Some(procedure), SUBCLASS, taskbar as usize) == 0 {
                return None;
            }
            if Shell_NotifyIconW(NIM_ADD, &data(hwnd, "RustWire")) == 0 {
                RemoveWindowSubclass(hwnd, Some(procedure), SUBCLASS);
                return None;
            }
        }
        Some(Self(hwnd))
    }
    pub fn update(&self, tip: &str) -> bool {
        let mut info = data(self.0, tip);
        info.uFlags = NIF_TIP;
        unsafe { Shell_NotifyIconW(NIM_MODIFY, &info) != 0 }
    }
    pub fn alert(&self) {
        let mut info = data(self.0, "");
        info.uFlags = NIF_INFO;
        info.dwInfoFlags = NIIF_INFO | NIIF_NOSOUND;
        for (a, b) in info.szInfoTitle.iter_mut().zip("RustWire".encode_utf16()) {
            *a = b
        }
        for (a, b) in info
            .szInfo
            .iter_mut()
            .zip(text::new_events().encode_utf16())
        {
            *a = b
        }
        unsafe {
            Shell_NotifyIconW(NIM_MODIFY, &info);
        }
    }
    pub fn try_hide(&self) -> bool {
        // Never leave an invisible desktop with no way to reopen it.
        self.update(text::restore_window()) && unsafe { ShowWindowAsync(self.0, SW_HIDE) != 0 }
    }
}
