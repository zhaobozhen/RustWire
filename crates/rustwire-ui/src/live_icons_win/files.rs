//! Local presentation only. Never substitute a resolved path for process identity.
use super::{Dib, SIDE};
use std::{
    fs,
    io::{Cursor, Read},
    os::windows::{ffi::OsStrExt, fs::MetadataExt},
    path::{Path, PathBuf},
    ptr::null_mut,
};
use windows_sys::Win32::{
    Storage::{FileSystem::*, Packaging::Appx::GetPackagePathByFullName},
    System::SystemInformation::GetSystemDirectoryW,
    UI::{Shell::ExtractIconExW, WindowsAndMessaging::DestroyIcon},
};

pub(super) fn lookup(surface: &mut Dib, path: &str) -> Option<Vec<u8>> {
    if !executable(path) {
        return None;
    }
    let file = local_file(path, true)?;
    extract(surface, &file)
        .or_else(|| service_icon(surface, Path::new(path)))
        .or_else(|| package_icon(&file))
}

pub(super) fn executable(path: &str) -> bool {
    path.len() > 7
        && path.as_bytes()[path.len() - 4..].eq_ignore_ascii_case(b".exe")
        && valid_path(path)
}

// Do not let Win32 reinterpret relative, device, UNC, stream or ambiguous
// paths. The original spelling, not the case-folded identity, goes to disk.
fn valid_path(path: &str) -> bool {
    path.len() > 3
        && path.len() <= 4096
        && path.as_bytes()[0].is_ascii_alphabetic()
        && path.as_bytes()[1..3] == *b":\\"
        && path[3..].split('\\').all(|part| {
            !part.is_empty()
                && !part.ends_with(['.', ' '])
                && !part.contains(['/', ':', '*', '?', '"', '<', '>', '|', '%'])
                && !part.chars().any(char::is_control)
        })
}

fn local_file(path: &str, allow_alias: bool) -> Option<PathBuf> {
    if !valid_path(path) {
        return None;
    }
    // Check the DOS mapping without probing a potentially remote drive.
    let drive = [u16::from(path.as_bytes()[0]), b':' as u16, 0];
    let mut target = [0u16; 512];
    // SAFETY: drive is terminated and target has the advertised capacity.
    let len = unsafe { QueryDosDeviceW(drive.as_ptr(), target.as_mut_ptr(), target.len() as u32) };
    let device = String::from_utf16(target[..len as usize].split(|&c| c == 0).next()?).ok()?;
    device
        .strip_prefix(r"\Device\HarddiskVolume")?
        .parse::<u32>()
        .ok()?;

    let mut prefix = PathBuf::from(&path[..3]);
    let mut parts = path[3..].split('\\').peekable();
    while let Some(part) = parts.next() {
        prefix.push(part);
        let meta = fs::symlink_metadata(&prefix).ok()?;
        let flags = meta.file_attributes();
        if flags
            & (FILE_ATTRIBUTE_OFFLINE
                | FILE_ATTRIBUTE_RECALL_ON_OPEN
                | FILE_ATTRIBUTE_RECALL_ON_DATA_ACCESS)
            != 0
        {
            return None;
        }
        if flags & FILE_ATTRIBUTE_REPARSE_POINT != 0 {
            // A version manager may alias "current" to a sibling version.
            // Read the link itself; never open through it or follow a chain.
            if !allow_alias || !meta.is_symlink() || parts.peek().is_none() {
                return None;
            }
            let target = fs::read_link(&prefix).ok()?;
            let resolved = sibling(&prefix, &target)?;
            let full = parts.fold(resolved, |mut path, part| {
                path.push(part);
                path
            });
            return local_file(full.to_str()?, false);
        }
        if meta.is_dir() != parts.peek().is_some() {
            return None;
        }
    }
    Some(prefix)
}

fn sibling(link: &Path, target: &Path) -> Option<PathBuf> {
    if !valid_path(target.to_str()?) || target.parent()? != link.parent()? || target == link {
        return None;
    }
    Some(target.to_owned())
}

fn extract(surface: &mut Dib, file: &Path) -> Option<Vec<u8>> {
    let name: Vec<_> = file.as_os_str().encode_wide().chain([0]).collect();
    let mut handle = null_mut();
    // SAFETY: the terminated path and one output slot live through the call.
    // Extract the first large icon directly, without file association handlers.
    let count = unsafe { ExtractIconExW(name.as_ptr(), 0, &mut handle, null_mut(), 1) };
    if count != 1 || handle.is_null() {
        return None;
    }
    let pixels = surface.render(handle);
    // SAFETY: we own the extracted icon; render only destroyed its copy.
    unsafe { DestroyIcon(handle) };
    pixels
}

// Use the Windows Services console's category icon, not a guessed hosted
// service. Only the actual system directory qualifies, not a namesake EXE.
fn service_icon(surface: &mut Dib, file: &Path) -> Option<Vec<u8>> {
    if !file.file_name()?.eq_ignore_ascii_case("svchost.exe") {
        return None;
    }
    let mut buf = [0u16; 512];
    // SAFETY: buf has the advertised capacity. The returned length excludes NUL.
    let n = unsafe { GetSystemDirectoryW(buf.as_mut_ptr(), buf.len() as u32) } as usize;
    if n == 0 || n >= buf.len() {
        return None;
    }
    let system = String::from_utf16(&buf[..n]).ok()?;
    if !file.parent()?.as_os_str().eq_ignore_ascii_case(&system) {
        return None;
    }
    let resource = local_file(&format!(r"{system}\filemgmt.dll"), false)?;
    extract(surface, &resource)
}

// A folder name alone is not proof of package membership. Check the exact
// installed location and use only the package-wide Properties/Logo.
fn package_icon(file: &Path) -> Option<Vec<u8>> {
    let root = file.ancestors().skip(1).find(|p| {
        p.parent()
            .and_then(Path::file_name)
            .is_some_and(|name| name.eq_ignore_ascii_case("WindowsApps"))
    })?;
    let name: Vec<_> = root.file_name()?.encode_wide().chain([0]).collect();
    let mut buf = [0u16; 4096];
    let mut len = buf.len() as u32;
    // SAFETY: name is NUL terminated, and len describes the writable buffer.
    if unsafe { GetPackagePathByFullName(name.as_ptr(), &mut len, buf.as_mut_ptr()) } != 0 {
        return None;
    }
    let registered = String::from_utf16(buf.get(..len.checked_sub(1)? as usize)?).ok()?;
    if !root.as_os_str().eq_ignore_ascii_case(&registered) {
        return None;
    }
    let manifest = read_asset(&root.join("AppxManifest.xml"))?;
    let logo = logo_path(root, std::str::from_utf8(&manifest).ok()?)?;
    decode_logo(read_asset(&logo)?)
}

fn read_asset(path: &Path) -> Option<Vec<u8>> {
    const LIMIT: u64 = 1024 * 1024;
    let path = local_file(path.to_str()?, false)?;
    let mut data = Vec::new();
    fs::File::open(path)
        .ok()?
        .take(LIMIT + 1)
        .read_to_end(&mut data)
        .ok()?;
    (data.len() <= LIMIT as usize).then_some(data)
}

fn logo_path(root: &Path, manifest: &str) -> Option<PathBuf> {
    let document = roxmltree::Document::parse_with_options(
        manifest,
        roxmltree::ParsingOptions {
            nodes_limit: 8192,
            ..Default::default()
        },
    )
    .ok()?;
    let package = document.root_element();
    if !package.has_tag_name("Package") {
        return None;
    }
    let properties = package.children().find(|n| n.has_tag_name("Properties"))?;
    let relative = properties
        .children()
        .find(|n| n.has_tag_name("Logo"))?
        .text()?
        .trim()
        .replace('/', "\\");
    if relative.starts_with('\\') || relative.contains(':') {
        return None;
    }
    let logo = root.join(relative);
    (valid_path(logo.to_str()?) && logo.extension()?.eq_ignore_ascii_case("png")).then_some(logo)
}

fn decode_logo(data: Vec<u8>) -> Option<Vec<u8>> {
    let mut reader = image::ImageReader::with_format(Cursor::new(data), image::ImageFormat::Png);
    let mut limits = image::Limits::default();
    limits.max_image_width = Some(1024);
    limits.max_image_height = Some(1024);
    limits.max_alloc = Some(16 * 1024 * 1024);
    reader.limits(limits);
    let image = reader.decode().ok()?;
    if image.width() != image.height() {
        return None;
    }
    let mut rgba = image
        .resize_exact(
            SIDE as u32,
            SIDE as u32,
            image::imageops::FilterType::Triangle,
        )
        .into_rgba8();
    let mut visible = false;
    for pixel in rgba.pixels_mut() {
        pixel.0.swap(0, 2); // GPUI expects BGRA.
        visible |= pixel[3] != 0;
    }
    visible.then(|| rgba.into_raw())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn aliases_must_point_at_an_absolute_local_sibling() {
        let link = Path::new(r"C:\Tools\current");
        let version = Path::new(r"C:\Tools\2.0");
        assert_eq!(sibling(link, version).as_deref(), Some(version));
        for target in [
            "2.0",
            r"C:\Tools\current",
            r"C:\Tools\..\remote",
            r"C:\Tools\sub\2.0",
            r"D:\Tools\2.0",
            r"\\host\share\2.0",
            r"\\?\C:\Tools\2.0",
        ] {
            assert!(sibling(link, Path::new(target)).is_none());
        }
    }

    #[test]
    fn namesakes_do_not_inherit_system_or_package_marks() {
        let file = Path::new(r"C:\Test\WindowsApps\NotAPackage\svchost.exe");
        assert!(service_icon(&mut Dib::create().unwrap(), file).is_none());
        assert!(package_icon(file).is_none());
    }

    #[test]
    fn manifest_logo_stays_inside_the_package() {
        let root = Path::new(r"C:\Test\Sample");
        let manifest = |value: &str| {
            format!(
                r#"<Package xmlns="urn:fixture"><Properties><Logo>{value}</Logo></Properties></Package>"#
            )
        };
        assert_eq!(
            logo_path(root, &manifest("assets/icon.png")),
            Some(root.join(r"assets\icon.png"))
        );
        for value in [
            "../other.png",
            "D:/icon.png",
            "//host/share/icon.png",
            "/icon.png",
            "a.png:stream.png",
            "https://example.invalid/logo.png",
            "logo.exe",
            "",
        ] {
            assert!(logo_path(root, &manifest(value)).is_none());
        }
        assert!(logo_path(root, "<Package>").is_none());
        assert!(logo_path(root, "<Package><Logo>wrong.png</Logo></Package>").is_none());
    }

    #[test]
    fn package_png_converts_to_bgra_and_rejects_bad_input() {
        let png = |width, alpha| {
            let image = image::RgbaImage::from_pixel(width, 2, image::Rgba([20, 40, 60, alpha]));
            let mut out = Cursor::new(Vec::new());
            image.write_to(&mut out, image::ImageFormat::Png).unwrap();
            out.into_inner()
        };
        let pixels = decode_logo(png(2, 255)).unwrap();
        assert_eq!(pixels.len(), (SIDE * SIDE * 4) as usize);
        assert_eq!(&pixels[..4], &[60, 40, 20, 255]);
        assert!(decode_logo(png(2, 0)).is_none());
        assert!(decode_logo(png(3, 255)).is_none());
        assert!(decode_logo(vec![1, 2, 3]).is_none());
    }
}
