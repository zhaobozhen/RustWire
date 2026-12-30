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
        ShowWindowAsync(hwnd, SW_RESTORE);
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
        } else if taskbar != 0 && msg == taskbar as u32 {
            Shell_NotifyIconW(NIM_ADD, &data(hwnd, "RustWire"));
        } else if msg == CALLBACK && wp == 1 {
            match lp as u32 {
                WM_LBUTTONUP => reveal(hwnd),
                WM_RBUTTONUP => {
                    let mut pos = POINT::default();
                    GetCursorPos(&mut pos);
                    let menu = CreatePopupMenu();
                    if !menu.is_null() {
                        AppendMenuW(menu, MF_STRING, 1, w!("显示 RustWire"));
                        AppendMenuW(menu, MF_SEPARATOR, 0, null());
                        AppendMenuW(menu, MF_STRING, 2, w!("退出桌面端（不停止服务）"));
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
                                PostMessageW(hwnd, WM_CLOSE, 0, 0);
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
            .zip("检测到新的网络事件，打开事件页查看。".encode_utf16())
        {
            *a = b
        }
        unsafe {
            Shell_NotifyIconW(NIM_MODIFY, &info);
        }
    }
    pub fn hide(&self) {
        if self.update("RustWire · 单击恢复窗口") {
            unsafe {
                ShowWindowAsync(self.0, SW_HIDE);
            }
        }
    }
}
