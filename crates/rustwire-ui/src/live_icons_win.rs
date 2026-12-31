//! In-memory app marks from already running desktop windows. No disk lookup,
//! LoadLibrary, shell extensions, window text, network request or WM_GETICON.
//! A history filename is only a match key; it is never opened.
use crate::{
    skin::icon,
    state::{Desktop, Page},
};
use gpui::{prelude::*, *};
use gpui_kit_assets::IconName;
use rustwire_core::{Entry, Process};
use std::{
    collections::{HashMap, HashSet},
    ptr::null_mut,
    sync::Arc,
    time::{Duration, Instant},
};
use windows_sys::Win32::{
    Foundation::{HWND, LPARAM},
    Graphics::Gdi::*,
    UI::WindowsAndMessaging::*,
};

const SIDE: i32 = 32;
const MAX_ICONS: usize = 96;
const MAX_WINDOWS: usize = 384;

struct Dib {
    dc: HDC,
    bitmap: HBITMAP,
    prior: HGDIOBJ,
    pixels: *mut u8,
}
impl Drop for Dib {
    fn drop(&mut self) {
        // SAFETY: only the bitmap is owned; restore the original selection.
        unsafe {
            SelectObject(self.dc, self.prior);
            DeleteObject(self.bitmap);
            DeleteDC(self.dc);
        }
    }
}

impl Dib {
    fn create() -> Option<Self> {
        // Draw on black and white side-by-side. That recovers alpha for both
        // modern premultiplied icons and old monochrome AND masks.
        let info = BITMAPINFO {
            bmiHeader: BITMAPINFOHEADER {
                biSize: size_of::<BITMAPINFOHEADER>() as u32,
                biWidth: SIDE * 2,
                biHeight: -SIDE,
                biPlanes: 1,
                biBitCount: 32,
                biCompression: BI_RGB,
                ..Default::default()
            },
            ..Default::default()
        };
        // SAFETY: all pointers are local and valid for these calls. A top-down
        // DIB at 32 bpp has no row padding. GDI objects stay on this worker.
        unsafe {
            let dc = CreateCompatibleDC(null_mut());
            if dc.is_null() {
                return None;
            }
            let mut raw = null_mut();
            let bitmap = CreateDIBSection(dc, &info, DIB_RGB_COLORS, &mut raw, null_mut(), 0);
            if bitmap.is_null() || raw.is_null() {
                if !bitmap.is_null() {
                    DeleteObject(bitmap);
                }
                DeleteDC(dc);
                return None;
            }
            let prior = SelectObject(dc, bitmap);
            if prior.is_null() || prior as isize == -1 {
                DeleteObject(bitmap);
                DeleteDC(dc);
                return None;
            }
            Some(Self {
                dc,
                bitmap,
                prior,
                pixels: raw.cast(),
            })
        }
    }
    fn render(&mut self, source: HICON) -> Option<Vec<u8>> {
        const LINE: usize = SIDE as usize * 4;
        const LENGTH: usize = LINE * 2 * SIDE as usize;
        // SAFETY: no borrowed memory spans a GDI call. Always flush drawing
        // before reading or reusing the shared DIB, even after a failed draw.
        unsafe {
            let icon = CopyIcon(source);
            if icon.is_null() {
                return None;
            }
            for line in std::slice::from_raw_parts_mut(self.pixels, LENGTH)
                .as_chunks_mut::<{ LINE * 2 }>()
                .0
            {
                line[..LINE].fill(0);
                line[LINE..].fill(255);
            }
            let left = DrawIconEx(self.dc, 0, 0, icon, SIDE, SIDE, 0, null_mut(), DI_NORMAL);
            let right = DrawIconEx(self.dc, SIDE, 0, icon, SIDE, SIDE, 0, null_mut(), DI_NORMAL);
            let flushed = GdiFlush();
            DestroyIcon(icon);
            if left == 0 || right == 0 || flushed == 0 {
                return None;
            }
            let mut out = Vec::with_capacity(LENGTH / 2);
            let mut visible = false;
            for row in std::slice::from_raw_parts(self.pixels, LENGTH)
                .as_chunks::<{ LINE * 2 }>()
                .0
            {
                let (left, right) = row.split_at(LINE);
                for (black, white) in left.as_chunks::<4>().0.iter().zip(right.as_chunks::<4>().0) {
                    let transparency = (0..3)
                        .map(|i| white[i].saturating_sub(black[i]))
                        .max()
                        .unwrap_or(255);
                    let alpha = 255 - transparency;
                    visible |= alpha > 0;
                    for value in &black[..3] {
                        let channel = if alpha == 0 {
                            0
                        } else {
                            ((u32::from(*value) * 255 + u32::from(alpha) / 2) / u32::from(alpha))
                                .min(255) as u8
                        };
                        out.push(channel);
                    }
                    out.push(alpha);
                }
            }
            visible.then_some(out)
        }
    }
}

unsafe extern "system" fn visible_windows(hwnd: HWND, handle: LPARAM) -> i32 {
    // SAFETY: EnumWindows executes the callback synchronously. Never retain
    // this pointer and do not grow past the preallocated capacity.
    let out = unsafe { &mut *(handle as *mut Vec<HWND>) };
    if unsafe { IsWindowVisible(hwnd) } != 0 && out.len() < MAX_WINDOWS {
        out.push(hwnd);
    }
    i32::from(out.len() < MAX_WINDOWS)
}

fn owner(hwnd: HWND) -> u32 {
    let mut pid = 0;
    // SAFETY: the output parameter lives until the function returns.
    unsafe { GetWindowThreadProcessId(hwnd, &mut pid) };
    pid
}

fn scan(mut wanted: HashSet<String>) -> HashMap<String, Vec<u8>> {
    let mut windows = Vec::<HWND>::with_capacity(MAX_WINDOWS);
    // SAFETY: synchronous enumeration on the current desktop only.
    unsafe {
        EnumWindows(
            Some(visible_windows),
            (&mut windows as *mut Vec<HWND>) as LPARAM,
        );
    }
    let mut icons = HashMap::new();
    let Some(mut surface) = Dib::create() else {
        return icons;
    };
    let mut processes = HashMap::new();
    for hwnd in windows {
        if icons.len() >= MAX_ICONS || wanted.is_empty() {
            break;
        }
        let pid = owner(hwnd);
        if pid == 0 {
            continue;
        }
        let Some(process) = processes
            .entry(pid)
            .or_insert_with(|| rustwire_collector::lookup(pid))
        else {
            continue;
        };
        let key = process.identity();
        if !wanted.contains(&key) || process.path.is_empty() || process.created == 0 {
            continue;
        }
        // SAFETY: GetClassLongPtrW yields a borrowed handle, not a pointer
        // into application memory. CopyIcon handles a disappearing window.
        for kind in [GCLP_HICON, GCLP_HICONSM] {
            let source = unsafe { GetClassLongPtrW(hwnd, kind) } as HICON;
            if !source.is_null()
                && let Some(pixels) = surface.render(source)
            {
                if owner(hwnd) == pid
                    && rustwire_collector::lookup(pid).is_some_and(|p| p.created == process.created)
                {
                    wanted.remove(&key);
                    icons.insert(key, pixels);
                }
                break;
            }
        }
    }
    icons
}

#[derive(Default)]
pub struct LiveIcons {
    pictures: HashMap<String, Arc<RenderImage>>,
    checked: Option<Instant>,
    pub loading: bool,
}
impl LiveIcons {
    #[cfg(feature = "ui-qa")]
    pub fn count(&self) -> usize {
        self.pictures.len()
    }
}

impl Desktop {
    pub fn refresh_live_icons(&mut self, cx: &mut Context<Self>) {
        if self.page == Page::Connections
            && self.connections.in_map()
            && self.connections.map.visible_members().next().is_none()
        {
            return;
        }
        if self.live_icons.loading
            || self
                .live_icons
                .checked
                .is_some_and(|at| at.elapsed() < Duration::from_secs(30))
        {
            return;
        }
        if cfg!(feature = "ui-qa")
            && std::env::var_os("RUSTWIRE_QA_DIR").is_some()
            && !std::env::var("RUSTWIRE_QA_VIEW").is_ok_and(|v| v.starts_with("live"))
        {
            return;
        }
        let mut wanted = HashSet::new();
        if self.is_native() && !self.filter.hosts && matches!(self.page, Page::History | Page::Apps)
        {
            wanted.extend(
                self.view
                    .rows
                    .iter()
                    .filter(|r| {
                        r.app.is_some()
                            && crate::history::imported(r).is_none()
                            && !r.detail.is_empty()
                    })
                    .map(|r| r.detail.replace('/', "\\").to_lowercase()),
            );
        }
        if self.page == Page::Connections && self.connections.in_map() {
            wanted.extend(
                self.connections
                    .map
                    .visible_members()
                    .filter(|r| !r.app.path.is_empty())
                    .map(|r| r.app.identity()),
            );
        } else if self.page == Page::Connections {
            wanted.extend(
                self.connections
                    .table
                    .rows
                    .iter()
                    .filter(|r| !r.app.path.is_empty())
                    .map(|r| r.app.identity())
                    .take(8192),
            );
        }
        if wanted.is_empty() {
            return;
        }
        self.live_icons.loading = true;
        self.live_icons.checked = Some(Instant::now());
        let job = cx.background_spawn(async move { scan(wanted) });
        cx.spawn(async move |this, cx| {
            let pictures = job.await;
            let _ = this.update(cx, |s, cx| {
                s.live_icons.loading = false;
                for (_, pic) in s.live_icons.pictures.drain() {
                    cx.drop_image(pic, None);
                }
                for (key, bgra) in pictures {
                    if let Some(im) = image::RgbaImage::from_raw(SIDE as u32, SIDE as u32, bgra) {
                        s.live_icons
                            .pictures
                            .insert(key, Arc::new(RenderImage::new([image::Frame::new(im)])));
                    }
                }
                cx.notify();
            });
        })
        .detach();
    }
    pub fn row_icon(&self, row: &Entry) -> Option<&Arc<RenderImage>> {
        let id = row.app?;
        if let Some(key) = crate::history::imported(row) {
            self.icons.get(&(key.to_owned(), id))
        } else {
            self.live_icons
                .pictures
                .get(&row.detail.replace('/', "\\").to_lowercase())
        }
    }
    pub fn process_icon(
        &self,
        app: &Process,
        default: IconName,
        ink: Hsla,
        side: f32,
    ) -> AnyElement {
        if !app.path.is_empty()
            && let Some(pic) = self.live_icons.pictures.get(&app.identity())
        {
            img(pic.clone())
                .size(px(side))
                .flex_shrink_0()
                .into_any_element()
        } else {
            icon(default, side).text_color(ink).into_any_element()
        }
    }
}

#[cfg(test)]
mod tests {
    use super::Dib;
    use windows_sys::Win32::UI::WindowsAndMessaging::{IDI_APPLICATION, LoadIconW};
    #[test]
    fn bitmap_is_reusable_and_owns_a_copy_not_the_windows_icon() {
        // SAFETY: built-in shared icon; only copies may be destroyed.
        let source = unsafe { LoadIconW(std::ptr::null_mut(), IDI_APPLICATION) };
        assert!(!source.is_null());
        let mut surface = Dib::create().unwrap();
        let sample = surface.render(source).unwrap();
        assert_eq!(sample.len(), 32 * 32 * 4);
        assert!(sample.as_chunks::<4>().0.iter().any(|p| p[3] > 0));
        for _ in 0..32 {
            assert_eq!(surface.render(source).unwrap(), sample);
        }
    }
}
