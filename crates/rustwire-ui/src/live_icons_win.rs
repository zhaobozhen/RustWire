//! Prefer verified window icons. For local recordings and sockets only,
//! look up local file and package resources on a background worker.
#[path = "live_icons_win/files.rs"]
mod files;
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
    sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
    },
    time::{Duration, Instant},
};
use windows_sys::Win32::{
    Foundation::{HWND, LPARAM},
    Graphics::Gdi::*,
    UI::WindowsAndMessaging::*,
};

const SIDE: i32 = 32;
const CAPACITY: usize = 512;
const BATCH: usize = 48;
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

fn scan(
    mut wanted: HashMap<String, String>,
    stop: &AtomicBool,
) -> HashMap<String, Option<Vec<u8>>> {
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
        return wanted.into_keys().map(|key| (key, None)).collect();
    };
    let mut processes = HashMap::new();
    for hwnd in windows {
        if wanted.is_empty() || stop.load(Ordering::Relaxed) {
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
        if !wanted.contains_key(&key) || process.path.is_empty() || process.created == 0 {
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
                    icons.insert(key, Some(pixels));
                }
                break;
            }
        }
    }
    for (key, path) in wanted {
        if stop.load(Ordering::Relaxed) {
            break;
        }
        icons.insert(key, files::lookup(&mut surface, &path));
    }
    icons
}

struct Cached {
    picture: Option<Arc<RenderImage>>,
    checked: Instant,
    used: Instant,
}

#[derive(Default)]
pub struct LiveIcons {
    cache: HashMap<String, Cached>,
    loading: Option<Arc<AtomicBool>>,
}

fn identity(path: &str) -> String {
    path.replace('/', "\\").to_lowercase()
}

impl LiveIcons {
    pub fn cancel(&self) {
        if let Some(stop) = &self.loading {
            stop.store(true, Ordering::Relaxed);
        }
    }

    #[cfg(feature = "ui-qa")]
    pub fn count(&self) -> usize {
        self.cache
            .values()
            .filter(|item| item.picture.is_some())
            .count()
    }

    fn get(&self, path: &str) -> Option<&Arc<RenderImage>> {
        self.cache.get(&identity(path))?.picture.as_ref()
    }

    fn batch<'a>(&mut self, paths: impl Iterator<Item = &'a str>) -> HashMap<String, String> {
        let mut seen = HashSet::new();
        let mut wanted = HashMap::new();
        let now = Instant::now();
        for path in paths.filter(|p| !p.is_empty()) {
            let key = identity(path);
            if !seen.insert(key.clone()) {
                continue;
            }
            let fresh = self.cache.get_mut(&key).is_some_and(|item| {
                item.used = now;
                let seconds = if item.picture.is_some() { 300 } else { 30 };
                now.duration_since(item.checked) < Duration::from_secs(seconds)
            });
            if !fresh && wanted.len() < BATCH {
                wanted.insert(key, path.replace('/', "\\"));
            }
            if seen.len() == CAPACITY {
                break;
            }
        }
        wanted
    }
}

fn local_app(row: &Entry) -> Option<&str> {
    row.app?;
    crate::history::imported(row)
        .is_none()
        .then_some(&row.detail)
}

impl Desktop {
    pub fn refresh_live_icons(&mut self, cx: &mut Context<Self>) {
        if self.live_icons.loading.is_some() {
            return;
        }
        #[cfg(feature = "ui-qa")]
        if std::env::var_os("RUSTWIRE_QA_DIR").is_some()
            && !std::env::var("RUSTWIRE_QA_VIEW").is_ok_and(|v| v.starts_with("live"))
        {
            return;
        }
        let wanted = if self.page == Page::Connections && self.connections.in_map() {
            self.live_icons.batch(
                self.connections
                    .map
                    .visible_members()
                    .filter(|row| row.app.created != 0)
                    .map(|row| row.app.path.as_str()),
            )
        } else if self.page == Page::Connections {
            self.live_icons.batch(
                self.connections
                    .picked
                    .iter()
                    .chain(self.connections.table.rows.iter().take(8192))
                    .filter(|row| row.app.created != 0)
                    .map(|row| row.app.path.as_str()),
            )
        } else if !self.busy
            && self.is_native()
            && matches!(self.page, Page::History | Page::Apps | Page::Hosts)
        {
            self.live_icons.batch(
                self.scope
                    .iter()
                    .chain(self.probe.rows.iter().map(|(row, _)| row))
                    .chain(&self.view.rows)
                    .filter_map(local_app),
            )
        } else {
            return;
        };
        if wanted.is_empty() {
            return;
        }
        let stop = Arc::new(AtomicBool::new(false));
        self.live_icons.loading = Some(stop.clone());
        let job = cx.background_spawn(async move { scan(wanted, &stop) });
        cx.spawn(async move |this, cx| {
            let pictures = job.await;
            let _ = this.update(cx, |s, cx| {
                if s.live_icons
                    .loading
                    .take()
                    .is_some_and(|stop| stop.load(Ordering::Relaxed))
                {
                    s.refresh_live_icons(cx);
                    return;
                }
                let cache = &mut s.live_icons.cache;
                let now = Instant::now();
                for (key, bgra) in pictures {
                    let picture = bgra
                        .and_then(|data| image::RgbaImage::from_raw(SIDE as u32, SIDE as u32, data))
                        .map(|im| Arc::new(RenderImage::new([image::Frame::new(im)])));
                    let item = Cached {
                        picture,
                        checked: now,
                        used: now,
                    };
                    if let Some(old) = cache.insert(key, item).and_then(|item| item.picture) {
                        cx.drop_image(old, None);
                    }
                }
                while cache.len() > CAPACITY {
                    let Some(key) = cache
                        .iter()
                        .min_by_key(|(_, item)| item.used)
                        .map(|(key, _)| key.clone())
                    else {
                        break;
                    };
                    if let Some(old) = cache.remove(&key).and_then(|item| item.picture) {
                        cx.drop_image(old, None);
                    }
                }
                // Re-evaluate the current selection, never queue a stale page.
                s.refresh_live_icons(cx);
                cx.notify();
            });
        })
        .detach();
    }
    pub fn row_icon(&self, row: &Entry) -> Option<&Arc<RenderImage>> {
        let id = row.app?;
        if let Some(key) = crate::history::imported(row) {
            self.icons.get(&(key.to_owned(), id))
        } else if self.is_native() {
            self.live_icons.get(&row.detail)
        } else {
            None
        }
    }
    pub fn process_icon(
        &self,
        app: &Process,
        default: IconName,
        ink: Hsla,
        side: f32,
    ) -> AnyElement {
        if app.created != 0
            && !app.path.is_empty()
            && let Some(pic) = self.live_icons.get(&app.path)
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
    use super::{BATCH, Cached, Dib, LiveIcons, files::executable, identity, local_app, scan};
    use rustwire_core::Entry;
    use std::{
        sync::atomic::AtomicBool,
        time::{Duration, Instant},
    };
    use windows_sys::Win32::UI::WindowsAndMessaging::{IDI_APPLICATION, LoadIconW};

    #[test]
    fn only_unambiguous_local_executables_are_candidates() {
        assert!(executable(r"C:\Program Files\工具\X.EXE"));
        for path in [
            "",
            "helper.exe",
            r"C:helper.exe",
            r"\\host\share\app.exe",
            r"\\?\C:\app.exe",
            r"\\.\C:\app.exe",
            r"C:\..\app.exe",
            r"C:\folder.\app.exe",
            r"C:\folder \app.exe",
            r"C:\\app.exe",
            r"C:\app:stream.exe",
            r"C:\%TEMP%\app.exe",
            "C:\\bad\0.exe",
            r"C:\icon.dll",
            r"C:\app.exe.lnk",
        ] {
            assert!(!executable(path));
        }
    }

    #[test]
    fn imported_rows_never_request_native_icons_even_with_matching_paths() {
        let mut row = Entry {
            app: Some(-1),
            detail: r"C:\test\app.exe".into(),
            ..Default::default()
        };
        assert_eq!(local_app(&row), Some(row.detail.as_str()));
        row.contributions.push(rustwire_core::Contribution {
            batch: Some("fixture".into()),
            app: row.app,
            host: None,
            rx: 0,
            tx: 0,
        });
        assert_eq!(local_app(&row), None);
        row.contributions.clear();
        row.app = None;
        assert_eq!(local_app(&row), None);
    }

    #[test]
    fn cache_misses_do_not_throttle_other_paths_or_the_next_batch() {
        let mut icons = LiveIcons::default();
        let now = Instant::now();
        let key = identity(r"C:\a\Tool.exe");
        icons.cache.insert(
            key.clone(),
            Cached {
                picture: None,
                checked: now,
                used: now,
            },
        );
        let paths = ["c:/A/tool.exe", r"C:\b\Tool.exe", "c:/b/tool.EXE"];
        let wanted = icons.batch(paths.into_iter());
        assert_eq!(wanted.len(), 1);
        assert_eq!(wanted[&identity(paths[1])], paths[1]);
        icons.cache.get_mut(&key).unwrap().checked -= Duration::from_secs(31);
        assert_eq!(icons.batch(paths.into_iter()).len(), 2);

        let paths: Vec<_> = (0..rustwire_core::PAGE)
            .map(|i| format!(r"C:\test\{i}.exe"))
            .collect();
        let mut loaded = 0;
        loop {
            let wanted = icons.batch(paths.iter().map(String::as_str));
            if wanted.is_empty() {
                break;
            }
            assert!(wanted.len() <= BATCH);
            for key in wanted.into_keys() {
                assert!(
                    icons
                        .cache
                        .insert(
                            key,
                            Cached {
                                picture: None,
                                checked: now,
                                used: now
                            }
                        )
                        .is_none()
                );
                loaded += 1;
            }
        }
        assert_eq!(loaded, paths.len());
    }

    #[test]
    fn exe_without_a_window_has_its_embedded_icon() {
        // The UI test binary carries RustWire's icon. Never run the copy.
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("离线 Helper.exe");
        std::fs::copy(std::env::current_exe().unwrap(), &path).unwrap();
        let broken = dir.path().join("broken.exe");
        std::fs::write(&broken, b"not a PE file").unwrap();
        let missing = dir.path().join("removed.exe");
        let paths = [&path, &broken, &missing].map(|path| path.to_str().unwrap());
        let wanted = LiveIcons::default().batch(paths.into_iter());
        assert!(scan(wanted.clone(), &AtomicBool::new(true)).is_empty());
        let pictures = scan(wanted, &AtomicBool::new(false));
        assert!(pictures[&identity(paths[1])].is_none());
        assert!(pictures[&identity(paths[2])].is_none());
        let key = identity(paths[0]);
        let pixels = pictures[&key].as_ref().expect("missing embedded icon");
        assert_eq!(pixels.len(), 32 * 32 * 4);
        assert!(pixels.as_chunks::<4>().0.iter().any(|p| p[3] != 0));
    }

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
