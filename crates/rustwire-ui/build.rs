//! Draw the same magnifying glass over a dot matrix in the title bar and the Windows icon resource.
use std::{collections::BTreeMap, env, fmt::Write, fs, path::PathBuf};

mod brand;

// The map catalog contains both region codes and time zone names. Embed only
// the former and fail the build if a mapped region is missing its artwork.
fn flag_index() -> String {
    println!("cargo:rerun-if-changed=src/connections/map/places.tsv");
    println!("cargo:rerun-if-changed=assets/flags.json.gz");
    let compressed = include_bytes!("assets/flags.json.gz");
    let mut flags: BTreeMap<String, String> =
        serde_json::from_reader(flate2::read::GzDecoder::new(&compressed[..]))
            .expect("invalid flag-icons bundle");
    println!("cargo:rerun-if-changed=assets/regions.tsv");
    let mut labels = BTreeMap::new();
    for line in include_str!("assets/regions.tsv").lines() {
        let mut fields = line.split('\t');
        let code = fields.next().unwrap();
        let zh = fields.next().unwrap();
        let en = fields.next().unwrap();
        assert!(fields.next().is_none() && !zh.is_empty() && !en.is_empty());
        assert!(
            labels.insert(code, (zh, en)).is_none(),
            "duplicate region {code}"
        );
    }
    let mut index = String::from("match code {\n");
    for line in include_str!("src/connections/map/places.tsv").lines() {
        let code = line.split('\t').next().unwrap();
        if code.len() == 2 && code.bytes().all(|b| b.is_ascii_uppercase()) {
            let svg = flags
                .remove(code)
                .unwrap_or_else(|| panic!("missing or duplicate flag {code}"));
            let (zh, en) = labels
                .remove(code)
                .unwrap_or_else(|| panic!("missing region {code}"));
            writeln!(index, "{code:?} => Some(({svg:?},[{zh:?},{en:?}])),").unwrap();
        }
    }
    assert!(labels.is_empty(), "extra region names: {:?}", labels.keys());
    assert!(flags.is_empty(), "unused flags: {:?}", flags.keys());
    index.push_str("_ => None }");
    index
}

// Compile reviewed domain boundaries into a lookup. No downloads or icon
// directories are needed on the user's machine.
fn service_index() -> String {
    println!("cargo:rerun-if-changed=assets/services");
    let companies: BTreeMap<_, _> = include_str!("assets/services/companies.txt")
        .lines()
        .filter(|line| !line.starts_with('#'))
        .map(|line| line.split_once('|').unwrap())
        .collect();
    let catalog: Vec<_> = include_str!("assets/services/catalog.txt")
        .lines()
        .filter(|line| !line.starts_with('#'))
        .collect();
    let mut index = format!("static SERVICES: [Service; {}] = [\n", catalog.len());
    let mut lookup = BTreeMap::new();
    for (i, line) in catalog.iter().enumerate() {
        let [name, artwork, _, rules] = line.split('|').collect::<Vec<_>>().try_into().unwrap();
        let [library, icon, style] = artwork.split(':').collect::<Vec<_>>().try_into().unwrap();
        assert!(
            icon.bytes()
                .all(|c| c.is_ascii_lowercase() || c.is_ascii_digit())
        );
        let (variant, tint) = match (library, style) {
            ("lobe", "color") => ("color", None),
            ("lobe", "mono") => ("mono", Some("000000")),
            ("simple", hex) if hex.len() == 6 && hex.bytes().all(|b| b.is_ascii_hexdigit()) => {
                ("regular", Some(hex))
            }
            _ => panic!("invalid artwork: {artwork}"),
        };
        let mut info = "";
        for rule in rules.split_whitespace() {
            let host = rule.trim_start_matches('=');
            assert!(
                host.contains('.')
                    && host.bytes().all(|b| b.is_ascii_lowercase()
                        || b.is_ascii_digit()
                        || b".-".contains(&b))
            );
            assert!(
                lookup.insert((host, rule.starts_with('=')), i).is_none(),
                "duplicate: {rule}"
            );
            if let Some(value) = companies.get(host) {
                info = value;
            }
        }
        let info = info.trim_end_matches('|').replace('|', " · ");
        writeln!(index, "Service::new({name:?}, {info:?}, {tint:?}, pictogram_icons_{library}::r#{icon}::{variant}),").unwrap();
    }
    index.push_str("];\nfn by_rule(host: &str, exact: bool) -> Option<&'static Service> { match (host, exact) {\n");
    for ((host, exact), i) in lookup {
        writeln!(index, "({host:?}, {exact}) => Some(&SERVICES[{i}]),").unwrap();
    }
    index.push_str("_ => None } }");
    index
}

fn main() {
    println!("cargo:rerun-if-changed=build.rs");
    println!("cargo:rerun-if-changed=brand.rs");
    println!("cargo:rerun-if-env-changed=RUSTWIRE_BUNDLE_SERVICE_SHA256");
    if let Ok(digest) = env::var("RUSTWIRE_BUNDLE_SERVICE_SHA256") {
        assert!(digest.len() == 64 && digest.bytes().all(|c| c.is_ascii_hexdigit()));
        println!("cargo:rustc-env=RUSTWIRE_VERIFIED_SERVICE={digest}");
    }
    let dir = PathBuf::from(env::var_os("OUT_DIR").unwrap());
    fs::write(dir.join("flags.rs"), flag_index()).unwrap();
    fs::write(dir.join("services.rs"), service_index()).unwrap();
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
