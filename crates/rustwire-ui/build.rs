//! Draw the same magnifying glass over a dot matrix in the title bar and the Windows icon resource.
use std::{env, fs, path::PathBuf};

mod brand;

fn main() {
    println!("cargo:rerun-if-changed=build.rs");
    println!("cargo:rerun-if-changed=brand.rs");
    println!("cargo:rerun-if-env-changed=RUSTWIRE_BUNDLE_SERVICE_SHA256");
    if let Ok(digest) = env::var("RUSTWIRE_BUNDLE_SERVICE_SHA256") {
        assert!(digest.len() == 64 && digest.bytes().all(|c| c.is_ascii_hexdigit()));
        println!("cargo:rustc-env=RUSTWIRE_VERIFIED_SERVICE={digest}");
    }
    let dir = PathBuf::from(env::var_os("OUT_DIR").unwrap());
    // The macOS packager renders the inset ICNS separately. A normal
    // non-Windows build only needs the 2x title-bar asset.
    if env::var_os("CARGO_CFG_WINDOWS").is_none() {
        fs::write(dir.join("brand.bgra"), brand::bgra(48, false)).unwrap();
        return;
    }
    let sizes = [16, 20, 24, 32, 40, 48, 64, 96, 128, 256];
    let mut headers = vec![0, 0, 1, 0, sizes.len() as u8, 0];
    let mut frames = Vec::new();
    for size in sizes {
        let pixels = brand::bgra(size, false);
        if size == 48 {
            fs::write(dir.join("brand.bgra"), &pixels).unwrap();
        }
        let mut dib = vec![];
        for v in [
            40,
            size as u32,
            2 * size as u32,
            0x0020_0001,
            0,
            pixels.len() as u32,
            0,
            0,
            0,
            0,
        ] {
            dib.extend(v.to_le_bytes())
        }
        // Uncompressed ICO rows are stored bottom up.
        for row in pixels.chunks_exact(4 * size).rev() {
            dib.extend_from_slice(row);
        }
        dib.resize(dib.len() + size.div_ceil(32) * 4 * size, 0);
        headers.extend([size as u8, size as u8, 0, 0, 1, 0, 32, 0]);
        headers.extend((dib.len() as u32).to_le_bytes());
        headers.extend(((6 + sizes.len() * 16 + frames.len()) as u32).to_le_bytes());
        frames.extend(dib);
    }
    headers.extend(frames);
    let ico = dir.join("rustwire.ico");
    fs::write(&ico, headers).unwrap();
    let rc = dir.join("app.rc");
    let version = env!("CARGO_PKG_VERSION");
    let numbers = format!(
        "{},{},{}",
        env!("CARGO_PKG_VERSION_MAJOR"),
        env!("CARGO_PKG_VERSION_MINOR"),
        env!("CARGO_PKG_VERSION_PATCH")
    );
    let source = format!(
        r#"
1 ICON "{}"
1 VERSIONINFO
 FILEVERSION {numbers},0
 PRODUCTVERSION {numbers},0
 FILEOS 0x40004
 FILETYPE 0x1
BEGIN
 BLOCK "StringFileInfo"
 BEGIN
  BLOCK "040904B0"
  BEGIN
   VALUE "ProductName", "RustWire"
   VALUE "ProductVersion", "{version}"
   VALUE "FileDescription", "RustWire - Network History"
   VALUE "FileVersion", "{version}"
   VALUE "OriginalFilename", "RustWire.exe"
  END
 END
 BLOCK "VarFileInfo"
 BEGIN
  VALUE "Translation", 0x409, 1200
 END
END"#,
        ico.display().to_string().replace('\\', "/")
    );
    fs::write(&rc, source).unwrap();
    #[cfg(windows)]
    embed_resource::compile_for(rc, ["rustwire-desktop"], embed_resource::NONE)
        .manifest_required()
        .unwrap();
}
