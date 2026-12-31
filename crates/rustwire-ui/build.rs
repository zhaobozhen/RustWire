//! Draw the same two-trace symbol in the title bar and the Windows icon resource.
use std::{env, fs, io::Write, path::PathBuf};

fn distance(x: f32, y: f32, line: &[(f32, f32)]) -> f32 {
    line.windows(2)
        .map(|pair| {
            let (x0, y0) = pair[0];
            let (dx, dy) = (pair[1].0 - x0, pair[1].1 - y0);
            let t = (((x - x0) * dx + (y - y0) * dy) / (dx * dx + dy * dy)).clamp(0., 1.);
            (x - (x0 + dx * t)).hypot(y - (y0 + dy * t))
        })
        .fold(f32::INFINITY, f32::min)
}

// Coordinates are in a 32-unit design grid. ICO uses bottom-up BGRA.
fn bitmap(size: usize) -> Vec<u8> {
    let down = [
        (4., 17.),
        (8., 17.),
        (12., 7.),
        (18., 24.),
        (22., 14.),
        (28., 14.),
    ];
    let up = [(4., 22.), (8., 22.), (10., 19.)];
    let tail = [(22., 9.), (28., 9.)];
    let mut result = Vec::with_capacity(size * size * 4);
    for y in (0..size).rev() {
        for x in 0..size {
            let mut sum = [0u32; 4];
            for i in 0..16 {
                let x = (x as f32 + (i % 4) as f32 / 4. + 0.125) * 32. / size as f32;
                let y = (y as f32 + (i / 4) as f32 / 4. + 0.125) * 32. / size as f32;
                let edge = ((x - 16.).abs() - 8.5)
                    .max(0.)
                    .hypot(((y - 16.).abs() - 8.5).max(0.));
                if edge > 7.5 {
                    continue;
                }
                let color = if distance(x, y, &down) < 1.6 {
                    [255, 255, 255]
                } else if distance(x, y, &up).min(distance(x, y, &tail)) < 1.2 {
                    [204, 231, 63]
                } else {
                    [173, 89, 16]
                };
                for c in 0..3 {
                    sum[c] += color[c]
                }
                sum[3] += 1;
            }
            let count = sum[3].max(1);
            result.extend([
                (sum[0] / count) as u8,
                (sum[1] / count) as u8,
                (sum[2] / count) as u8,
                (sum[3] * 255 / 16) as u8,
            ]);
        }
    }
    result
}

fn main() {
    println!("cargo:rerun-if-changed=build.rs");
    println!("cargo:rerun-if-env-changed=RUSTWIRE_BUNDLE_SERVICE_SHA256");
    if let Ok(digest) = env::var("RUSTWIRE_BUNDLE_SERVICE_SHA256") {
        assert!(digest.len() == 64 && digest.bytes().all(|c| c.is_ascii_hexdigit()));
        println!("cargo:rustc-env=RUSTWIRE_VERIFIED_SERVICE={digest}");
    }
    let dir = PathBuf::from(env::var_os("OUT_DIR").unwrap());
    let sizes = [16, 20, 24, 32, 40, 48, 64, 96, 128, 256];
    let mut headers = vec![0, 0, 1, 0, sizes.len() as u8, 0];
    let mut frames = Vec::new();
    for size in sizes {
        let pixels = bitmap(size);
        if size == 48 {
            let mut icon = fs::File::create(dir.join("brand.bgra")).unwrap();
            for row in pixels.chunks_exact(4 * size).rev() {
                icon.write_all(row).unwrap()
            }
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
        dib.extend(pixels);
        dib.resize(dib.len() + size.div_ceil(32) * 4 * size, 0);
        headers.extend([size as u8, size as u8, 0, 0, 1, 0, 32, 0]);
        headers.extend((dib.len() as u32).to_le_bytes());
        headers.extend(((6 + sizes.len() * 16 + frames.len()) as u32).to_le_bytes());
        frames.extend(dib);
    }
    headers.extend(frames);
    if env::var_os("CARGO_CFG_WINDOWS").is_none() {
        return;
    }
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
