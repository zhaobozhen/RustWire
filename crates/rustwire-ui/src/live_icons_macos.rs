use crate::{
    monitor::Origin,
    skin::icon,
    state::{Desktop, Page},
};
use gpui::{prelude::*, *};
use gpui_kit_assets::IconName;
use objc2::rc::autoreleasepool;
use objc2_app_kit::NSWorkspace;
use objc2_core_graphics::{
    CGBitmapContextCreate, CGColorSpace, CGContext, CGImageAlphaInfo, CGImageByteOrderInfo,
    CGInterpolationQuality,
};
use objc2_foundation::{NSPoint, NSRect, NSSize, NSString};
use rustwire_core::{Entry, Process};
use std::{
    collections::{HashMap, HashSet},
    fs::File,
    os::{
        fd::AsRawFd,
        unix::fs::{OpenOptionsExt, PermissionsExt},
    },
    path::{Component, Path},
    sync::Arc,
    time::{Duration, Instant},
};

const EDGE: usize = 48;
const CAPACITY: usize = 192;
const BATCH: usize = 24;

fn bundle(file: &Path) -> Option<&Path> {
    file.ancestors()
        .filter(|parent| {
            parent
                .extension()
                .is_some_and(|ext| ext.eq_ignore_ascii_case("app"))
        })
        .last()
}

pub(crate) fn app_hint(path: &str) -> &str {
    let file = Path::new(path);
    bundle(file)
        .or_else(|| file.parent())
        .and_then(|parent| parent.file_name())
        .and_then(|name| name.to_str())
        .unwrap_or("")
}

fn key(path: &str) -> Option<&str> {
    let file = Path::new(path);
    if !file.is_absolute()
        || path.starts_with("//")
        || path.contains('\0')
        || file
            .components()
            .any(|part| matches!(part, Component::ParentDir))
        || [
            "/Network",
            "/net",
            "/Volumes",
            "/dev",
            "/private/var/automount",
        ]
        .iter()
        .any(|root| file.starts_with(root))
    {
        return None;
    }
    bundle(file).unwrap_or(file).to_str()
}

fn pixels(path: &str) -> Option<image::RgbaImage> {
    let file = File::options()
        .read(true)
        .custom_flags(libc::O_EVTONLY | libc::O_NONBLOCK | libc::O_NOFOLLOW_ANY)
        .open(path)
        .ok()?;
    let metadata = file.metadata().ok()?;
    if !(metadata.is_dir()
        && Path::new(path)
            .extension()
            .is_some_and(|ext| ext.eq_ignore_ascii_case("app"))
        || metadata.is_file() && metadata.permissions().mode() & 0o111 != 0)
    {
        return None;
    }
    let mut stats = std::mem::MaybeUninit::<libc::statfs>::zeroed();
    if unsafe { libc::fstatfs(file.as_raw_fd(), stats.as_mut_ptr()) } != 0
        || unsafe { stats.assume_init() }.f_flags & libc::MNT_LOCAL as u32 == 0
    {
        return None;
    }
    autoreleasepool(|_| {
        let icon = NSWorkspace::sharedWorkspace().iconForFile(&NSString::from_str(path));
        let rect = NSRect::new(NSPoint::new(0., 0.), NSSize::new(EDGE as f64, EDGE as f64));
        let mut proposed = rect;
        let source =
            unsafe { icon.CGImageForProposedRect_context_hints(&mut proposed, None, None) }?;
        let mut bytes = vec![0u8; EDGE * EDGE * 4];
        let color = CGColorSpace::new_device_rgb()?;
        // GPUI's RenderImage takes straight-alpha BGRA bytes, even though
        // image::Frame uses an RgbaImage as the backing allocation.
        let bitmap = unsafe {
            CGBitmapContextCreate(
                bytes.as_mut_ptr().cast(),
                EDGE,
                EDGE,
                8,
                EDGE * 4,
                Some(&color),
                CGImageAlphaInfo::PremultipliedFirst.0 | CGImageByteOrderInfo::Order32Little.0,
            )
        }?;
        CGContext::set_interpolation_quality(Some(&bitmap), CGInterpolationQuality::High);
        CGContext::draw_image(Some(&bitmap), rect, Some(&source));
        drop(bitmap);
        let mut visible = false;
        for pixel in bytes.as_chunks_mut::<4>().0 {
            let Some(alpha) = std::num::NonZeroU32::new(u32::from(pixel[3])) else {
                continue;
            };
            visible = true;
            for component in &mut pixel[..3] {
                *component =
                    ((u32::from(*component) * 255 + alpha.get() / 2) / alpha).min(255) as u8;
            }
        }
        if !visible {
            return None;
        }
        image::RgbaImage::from_raw(EDGE as u32, EDGE as u32, bytes)
    })
}

struct Cached {
    icon: Option<Arc<RenderImage>>,
    checked: Instant,
    used: Instant,
}

#[derive(Default)]
pub struct LiveIcons {
    cache: HashMap<String, Cached>,
    loading: bool,
    pending: bool,
}

impl LiveIcons {
    fn get(&self, path: &str) -> Option<&Arc<RenderImage>> {
        self.cache.get(key(path)?)?.icon.as_ref()
    }

    #[cfg(feature = "ui-qa")]
    pub fn has_process(&self, process: &Process) -> bool {
        process.created != 0 && self.get(&process.path).is_some()
    }

    /// The only native icon allowed in a synthetic screenshot is the QA
    /// binary's own bundled artwork. Never resolve any of the fixture paths.
    #[cfg(feature = "ui-qa")]
    pub(crate) fn bundled_fixture() -> Option<Self> {
        let exe = std::env::current_exe().ok()?;
        if !exe.ends_with("RustWire.app/Contents/MacOS/rustwire-desktop") {
            return None;
        }
        let picture = pixels(exe.parent()?.parent()?.parent()?.to_str()?)?;
        let mut icons = Self::default();
        let now = Instant::now();
        icons.cache.insert(
            "/Applications/RustWire.app".into(),
            Cached {
                icon: Some(Arc::new(RenderImage::new([image::Frame::new(picture)]))),
                checked: now,
                used: now,
            },
        );
        Some(icons)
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
        if self.live_icons.loading {
            self.live_icons.pending = true;
            return;
        }
        #[cfg(feature = "ui-qa")]
        if std::env::var_os("RUSTWIRE_QA_DIR").is_some()
            && !std::env::var("RUSTWIRE_QA_VIEW").is_ok_and(|scene| scene.starts_with("live"))
        {
            return;
        }
        let mut wanted = Vec::new();
        let mut seen = HashSet::new();
        let mut request = |path: &str| {
            if wanted.len() < CAPACITY
                && let Some(bundle) = key(path)
                && seen.insert(bundle.to_owned())
            {
                wanted.push(bundle.to_owned());
            }
        };
        if self.page == Page::Connections && self.connections.in_map() {
            for socket in self
                .connections
                .map
                .visible_members()
                .filter(|row| row.app.created != 0)
            {
                request(&socket.app.path);
            }
        } else if self.page == Page::Connections {
            for path in self.connections.process_paths() {
                request(path);
            }
        } else if matches!(self.page, Page::History | Page::Apps | Page::Hosts)
            && self
                .current
                .as_ref()
                .is_some_and(|batch| matches!(batch.origin, Origin::Observed(_, _)))
        {
            for entry in self
                .scope
                .iter()
                .chain(self.probe.rows.iter().map(|(entry, _)| entry))
                .chain(&self.view.rows)
                .filter(|entry| entry.app.is_some() && crate::history::imported(entry).is_none())
            {
                request(&entry.detail);
            }
        }
        let now = Instant::now();
        let cache = &mut self.live_icons.cache;
        wanted.retain(|path| {
            let Some(item) = cache.get_mut(path) else {
                return true;
            };
            item.used = now;
            item.checked.elapsed()
                >= Duration::from_secs(if item.icon.is_some() { 300 } else { 30 })
        });
        if wanted.is_empty() {
            return;
        }
        self.live_icons.loading = true;
        self.live_icons.pending = wanted.len() > BATCH;
        let pending = cx.background_spawn(async move {
            wanted
                .into_iter()
                .take(BATCH)
                .map(|path| {
                    let picture = pixels(&path);
                    (path, picture)
                })
                .collect::<Vec<_>>()
        });
        cx.spawn(async move |this, cx| {
            let completed = pending.await;
            let _ = this.update(cx, |desktop, cx| {
                desktop.live_icons.loading = false;
                let cache = &mut desktop.live_icons.cache;
                for (path, bitmap) in completed {
                    let icon = bitmap
                        .map(|bitmap| Arc::new(RenderImage::new([image::Frame::new(bitmap)])));
                    let now = Instant::now();
                    if let Some(old) = cache.insert(
                        path,
                        Cached {
                            icon,
                            checked: now,
                            used: now,
                        },
                    ) && let Some(image) = old.icon
                    {
                        cx.drop_image(image, None);
                    }
                }
                while cache.len() > CAPACITY {
                    let Some(oldest) = cache
                        .iter()
                        .min_by_key(|(_, entry)| entry.used)
                        .map(|(key, _)| key.clone())
                    else {
                        break;
                    };
                    if let Some(image) = cache.remove(&oldest).and_then(|item| item.icon) {
                        cx.drop_image(image, None);
                    }
                }
                if std::mem::take(&mut desktop.live_icons.pending) {
                    desktop.refresh_live_icons(cx);
                }
                cx.notify();
            });
        })
        .detach();
    }

    pub fn row_icon(&self, row: &Entry) -> Option<&Arc<RenderImage>> {
        let id = row.app?;
        if let Some(key) = crate::history::imported(row) {
            return self.icons.get(&(key.to_owned(), id));
        }
        match &self.current.as_ref()?.origin {
            Origin::Observed(_, _) => self.live_icons.get(&row.detail),
            Origin::Archive(_) | Origin::Replica(_) => None,
            Origin::Native { .. } => None,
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
            && let Some(picture) = self.live_icons.get(&app.path)
        {
            return img(picture.clone())
                .size(px(side))
                .flex_shrink_0()
                .into_any_element();
        }
        icon(default, side).text_color(ink).into_any_element()
    }
}

#[cfg(test)]
mod tests {
    use super::key;

    #[test]
    fn helpers_use_outer_app_and_untrusted_paths_are_ignored() {
        assert_eq!(
            key(
                "/Applications/Demo.app/Contents/Helpers/Demo Helper.app/Contents/MacOS/Demo Helper"
            ),
            Some("/Applications/Demo.app")
        );
        assert_eq!(key("/usr/bin/tool"), Some("/usr/bin/tool"));
        for value in [
            "",
            "tool",
            "C:\\Apps\\Demo.exe",
            "/Applications/../secret",
            "//host/test",
            "/Volumes/Remote/Test.app",
            "/Network/Test.app",
        ] {
            assert!(key(value).is_none());
        }
    }
}
