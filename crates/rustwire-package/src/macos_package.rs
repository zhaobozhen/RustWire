//! Native macOS `.app` and DMG packaging for local RustWire builds.
//! Never bundles a Library, user database, log or system extension, and never
//! signs or notarizes unless explicitly asked via an ad-hoc test flag.
use anyhow::{Context, Result, bail, ensure};
use sha2::{Digest, Sha256};
use std::{
    env,
    ffi::CString,
    fs,
    os::unix::{ffi::OsStrExt, fs::PermissionsExt},
    path::{Path, PathBuf},
    process::{Command, Output},
};
use tempfile::TempDir;

const APP_NAME: &str = "RustWire";
const BUNDLE_ID: &str = "com.rustwire.desktop";

const HELP: &str = "RustWire macOS 打包工具（默认不签名）
  rustwire-package --macos-app <release二进制目录> <输出目录> <随包快速开始模板> <第三方许可文件>
  rustwire-package --macos-dmg <release二进制目录> <输出DMG路径.dmg> <随包快速开始模板> <第三方许可文件> [--adhoc-sign]

只打包桌面端二进制、Info.plist、icns 图标、快速开始与第三方许可。
禁止携带 Library、数据库或系统扩展；输出 .app / .dmg 必须不存在（拒绝覆盖）。";

struct Cli {
    dmg: bool,
    binary_dir: PathBuf,
    output: PathBuf,
    quickstart_template: PathBuf,
    notices: PathBuf,
    adhoc_sign: bool,
}

fn parse_args() -> Result<Option<Cli>> {
    let mut args = env::args_os().skip(1);
    let Some(mode) = args.next() else {
        println!("{HELP}");
        return Ok(None);
    };
    if mode == "--help" || mode == "-h" {
        println!("{HELP}");
        return Ok(None);
    }
    let dmg = match mode.to_str() {
        Some("--macos-app") => false,
        Some("--macos-dmg") => true,
        _ => bail!("未知参数\n{HELP}"),
    };
    let mut positional = Vec::new();
    let mut adhoc_sign = false;
    for a in args {
        if a == "--adhoc-sign" {
            adhoc_sign = true;
        } else {
            positional.push(PathBuf::from(a));
        }
    }
    ensure!(
        positional.len() == 4,
        "需要 <release二进制目录> <输出路径> <快速开始模板> <第三方许可文件>\n{HELP}"
    );
    Ok(Some(Cli {
        dmg,
        binary_dir: positional.remove(0),
        output: positional.remove(0),
        quickstart_template: positional.remove(0),
        notices: positional.remove(0),
        adhoc_sign,
    }))
}

fn version() -> Result<String> {
    let v = env!("CARGO_PKG_VERSION");
    let parts: Vec<_> = v.split('.').collect();
    ensure!(
        parts.len() == 3
            && parts[0] == "0"
            && parts[1..]
                .iter()
                .all(|p| !p.is_empty() && p.bytes().all(|b| b.is_ascii_digit())),
        "产品版本必须为三段 0.x.x"
    );
    Ok(v.to_owned())
}

fn build_number(v: &str) -> String {
    // Use monotonic numeric form 0.m.p -> m*1000+p for CFBundleVersion.
    let nums: Vec<u32> = v.split('.').map(|x| x.parse().unwrap_or(0)).collect();
    format!("{}", nums[1] * 1000 + nums[2])
}

fn run_checked(cmd: &mut Command) -> Result<Output> {
    let out = cmd.output().context("无法启动系统打包工具")?;
    if !out.status.success() {
        bail!(
            "系统打包工具失败 ({}): {}",
            out.status,
            String::from_utf8_lossy(&out.stderr).trim()
        );
    }
    Ok(out)
}

#[path = "../../rustwire-ui/brand.rs"]
mod brand;

fn write_icns(out_path: &Path) -> Result<()> {
    let tmp = tempfile::tempdir()?;
    let iconset = tmp.path().join("AppIcon.iconset");
    fs::create_dir(&iconset)?;
    let mut sources = std::collections::BTreeMap::new();
    for (name, size) in [
        ("icon_16x16.png", 16),
        ("icon_16x16@2x.png", 32),
        ("icon_32x32.png", 32),
        ("icon_32x32@2x.png", 64),
        ("icon_128x128.png", 128),
        ("icon_128x128@2x.png", 256),
        ("icon_256x256.png", 256),
        ("icon_256x256@2x.png", 512),
        ("icon_512x512.png", 512),
        ("icon_512x512@2x.png", 1024),
    ] {
        let destination = iconset.join(name);
        if let Some(previous) = sources.insert(size, destination.clone()) {
            // 1x and 2x names can refer to the same physical pixel size.
            fs::copy(previous, destination)?;
            continue;
        }
        let mut raw = brand::bgra(size, true);
        for pixel in raw.as_chunks_mut::<4>().0 {
            pixel.swap(0, 2); // PNG is RGBA.
        }
        image::save_buffer_with_format(
            destination,
            &raw,
            size as u32,
            size as u32,
            image::ColorType::Rgba8,
            image::ImageFormat::Png,
        )?;
    }
    run_checked(
        Command::new("/usr/bin/iconutil")
            .arg("-c")
            .arg("icns")
            .arg(&iconset)
            .arg("-o")
            .arg(out_path),
    )?;
    Ok(())
}

fn info_plist(v: &str) -> String {
    format!(
        r#"<?xml version="1.0" encoding="UTF-8"?>
<!DOCTYPE plist PUBLIC "-//Apple//DTD PLIST 1.0//EN" "http://www.apple.com/DTDs/PropertyList-1.0.dtd">
<plist version="1.0">
<dict>
    <key>CFBundleDevelopmentRegion</key>
    <string>zh_CN</string>
    <key>CFBundleDisplayName</key>
    <string>RustWire</string>
    <key>CFBundleExecutable</key>
    <string>rustwire-desktop</string>
    <key>CFBundleIconFile</key>
    <string>AppIcon</string>
    <key>CFBundleIdentifier</key>
    <string>{BUNDLE_ID}</string>
    <key>CFBundleInfoDictionaryVersion</key>
    <string>6.0</string>
    <key>CFBundleName</key>
    <string>RustWire</string>
    <key>CFBundlePackageType</key>
    <string>APPL</string>
    <key>CFBundleShortVersionString</key>
    <string>{v}</string>
    <key>CFBundleVersion</key>
    <string>{bv}</string>
    <key>LSApplicationCategoryType</key>
    <string>public.app-category.utilities</string>
    <key>LSMinimumSystemVersion</key>
    <string>12.0</string>
    <key>NSHighResolutionCapable</key>
    <true/>
    <key>NSSupportsAutomaticGraphicsSwitching</key>
    <true/>
</dict>
</plist>
"#,
        bv = build_number(v),
    )
}

fn sha256_file(path: &Path) -> Result<String> {
    let mut f = fs::File::open(path)?;
    let mut hasher = Sha256::new();
    std::io::copy(&mut f, &mut hasher)?;
    Ok(format!("{:x}", hasher.finalize()))
}

fn publish(source: &Path, destination: &Path) -> Result<()> {
    // The preflight check alone cannot prevent a concurrent build replacing a
    // file or an empty directory between verification and publication.
    let from = CString::new(source.as_os_str().as_bytes())?;
    let to = CString::new(destination.as_os_str().as_bytes())?;
    if unsafe { libc::renamex_np(from.as_ptr(), to.as_ptr(), libc::RENAME_EXCL) } != 0 {
        return Err(std::io::Error::last_os_error()).context("发布失败，未覆盖已有产物");
    }
    Ok(())
}

fn verify_arm64(exe: &Path) -> Result<()> {
    // Xcode 16 treats every argument after -verify_arch as an architecture.
    run_checked(
        Command::new("/usr/bin/lipo")
            .arg(exe)
            .args(["-verify_arch", "arm64"]),
    )?;
    Ok(())
}

fn assemble_app(cli: &Cli, dest_parent: &Path) -> Result<PathBuf> {
    let v = version()?;
    ensure!(
        dest_parent.is_dir() && !dest_parent.is_symlink(),
        "输出目录必须已存在且为普通目录"
    );
    let app = dest_parent.join(format!("{APP_NAME}.app"));
    ensure!(
        !app.is_symlink() && !app.try_exists()?,
        "目标 {} 已存在，拒绝覆盖",
        app.display()
    );
    let exe_src = cli.binary_dir.join("rustwire-desktop");
    let meta = fs::symlink_metadata(&exe_src).context("找不到 release 版 rustwire-desktop")?;
    ensure!(
        meta.is_file() && !meta.file_type().is_symlink(),
        "桌面端二进制必须是普通文件"
    );
    ensure!(
        !cli.quickstart_template.is_symlink() && cli.quickstart_template.is_file(),
        "快速开始模板无效"
    );
    ensure!(
        !cli.notices.is_symlink() && cli.notices.is_file(),
        "第三方许可文件无效"
    );
    let template = fs::read_to_string(&cli.quickstart_template)?;
    let notices_text =
        fs::read_to_string(&cli.notices).context("第三方许可文件必须是 UTF-8 文本")?;
    let looks_like_license = notices_text.len() >= 512
        && ["MIT", "Apache", "BSD", "MPL", "Zlib", "Unicode", "ISC"]
            .iter()
            .any(|token| notices_text.contains(token));
    ensure!(
        template.trim() != notices_text.trim() && looks_like_license,
        "第三方许可文件与快速开始相同或内容异常，拒绝打包"
    );
    ensure!(
        template.contains("@VERSION@"),
        "快速开始模板缺少 @VERSION@ 占位符"
    );
    let guide = template.replace("@VERSION@", &v);

    // Build inside a temporary staging directory on the same filesystem as dest,
    // then persist so a failure never leaves a half-assembled RustWire.app.
    let stage_tmp = TempDir::new_in(dest_parent)?;
    let stage_root = stage_tmp.path();
    let stage_app = stage_root.join(format!("{APP_NAME}.app"));
    let contents = stage_app.join("Contents");
    let macos = contents.join("MacOS");
    let resources = contents.join("Resources");
    fs::create_dir_all(&macos)?;
    fs::create_dir_all(&resources)?;
    let exe = macos.join("rustwire-desktop");
    let source_sha = sha256_file(&exe_src)?;
    fs::copy(&exe_src, &exe)?;
    ensure!(sha256_file(&exe)? == source_sha, "打包期间主程序发生变化");
    verify_arm64(&exe)?;
    fs::set_permissions(
        macos.join("rustwire-desktop"),
        fs::Permissions::from_mode(0o755),
    )?;
    fs::write(contents.join("Info.plist"), info_plist(&v))?;
    write_icns(&resources.join("AppIcon.icns"))?;
    fs::write(resources.join("快速开始.txt"), guide)?;
    let geo = include_str!("../../../docs/IP_GEOLOCATION.txt");
    let mut notices = notices_text;
    if !notices.contains(geo.trim()) {
        notices.push_str("\n\n");
        notices.push_str(geo);
    }
    fs::write(resources.join("THIRD-PARTY-NOTICES.txt"), notices)?;
    run_checked(
        Command::new("/usr/bin/plutil")
            .arg("-lint")
            .arg(contents.join("Info.plist")),
    )?;

    // Enforce the exact file whitelist before publish.
    verify_bundle_tree(&stage_app)?;

    if cli.adhoc_sign {
        // Only triggered by the explicit --adhoc-sign test flag.
        run_checked(
            Command::new("/usr/bin/codesign")
                .args(["--force", "--deep", "--sign", "-", "--timestamp=none"])
                .arg(&stage_app),
        )?;
        verify_bundle_tree(&stage_app)?;
    }
    publish(&stage_app, &app)?;
    Ok(app)
}

fn verify_bundle_tree(app: &Path) -> Result<Vec<String>> {
    ensure!(app.is_dir() && !app.is_symlink(), "应用包不存在或为链接");
    let mut found = Vec::new();
    collect_files(app, &mut found)?;
    found.sort();
    let mut expected = vec![
        "Contents/Info.plist".to_string(),
        "Contents/MacOS/rustwire-desktop".to_string(),
        "Contents/Resources/AppIcon.icns".to_string(),
        "Contents/Resources/THIRD-PARTY-NOTICES.txt".to_string(),
        "Contents/Resources/快速开始.txt".to_string(),
    ];
    if app.join("Contents/_CodeSignature/CodeResources").is_file() {
        expected.push("Contents/_CodeSignature/CodeResources".to_string());
    }
    expected.sort();
    ensure!(found == expected, "应用包文件白名单不符");
    Ok(found)
}

fn collect_files(dir: &Path, out: &mut Vec<String>) -> Result<()> {
    fn walk(root: &Path, base: &Path, out: &mut Vec<String>) -> Result<()> {
        for e in fs::read_dir(root)? {
            let e = e?;
            let p = e.path();
            let ty = e.file_type()?;
            ensure!(!ty.is_symlink(), "应用包内禁止符号链接");
            let rel = p.strip_prefix(base)?.to_str().context("应用包路径无效")?;
            if ty.is_dir() {
                ensure!(
                    matches!(rel, "Contents" | "Contents/Resources" | "Contents/MacOS")
                        || (rel == "Contents/_CodeSignature" && p.join("CodeResources").is_file()),
                    "应用包包含未允许的子目录"
                );
                walk(&p, base, out)?;
            } else if ty.is_file() {
                out.push(rel.to_owned());
            } else {
                bail!("应用包包含特殊文件");
            }
        }
        Ok(())
    }
    walk(dir, dir, out)
}

fn create_dmg(cli: &Cli) -> Result<()> {
    ensure!(
        cli.output.extension().is_some_and(|e| e == "dmg"),
        "DMG 输出必须使用 .dmg 扩展名"
    );
    ensure!(
        !cli.output.is_symlink() && !cli.output.try_exists()?,
        "目标 DMG 已存在，拒绝覆盖"
    );
    let parent = cli
        .output
        .parent()
        .filter(|p| !p.as_os_str().is_empty())
        .unwrap_or(Path::new("."));
    let parent = fs::canonicalize(parent)?;
    ensure!(parent.is_dir(), "DMG 输出目录无效");

    let stage = tempfile::tempdir_in(&parent)?;
    let app = assemble_app(cli, stage.path())?;
    let apps_link = stage.path().join("Applications");
    std::os::unix::fs::symlink("/Applications", &apps_link)?;

    let tmp_dmg_dir = tempfile::tempdir_in(&parent)?;
    let staged_dmg = tmp_dmg_dir.path().join("payload.dmg");
    run_checked(
        Command::new("/usr/bin/hdiutil")
            .args(["create", "-volname", APP_NAME, "-srcfolder"])
            .arg(stage.path())
            .args(["-ov", "-format", "UDZO"])
            .arg(&staged_dmg),
    )?;
    run_checked(
        Command::new("/usr/bin/hdiutil")
            .arg("verify")
            .arg(&staged_dmg),
    )?;
    verify_dmg_readonly(&staged_dmg, &app)?;
    publish(&staged_dmg, &cli.output)
}

fn verify_image_payload(root: &Path, original: &Path) -> Result<()> {
    let app = root.join("RustWire.app");
    let expected = verify_bundle_tree(original)?;
    let found = verify_bundle_tree(&app)?;
    ensure!(found == expected, "镜像文件清单与暂存包不一致");
    for rel in expected {
        ensure!(
            sha256_file(&original.join(&rel))? == sha256_file(&app.join(rel))?,
            "镜像内容与暂存包不一致"
        );
    }
    ensure!(
        fs::read_link(root.join("Applications"))? == Path::new("/Applications"),
        "DMG 内的 Applications 链接错误"
    );
    ensure!(
        app.join("Contents/MacOS/rustwire-desktop")
            .metadata()?
            .permissions()
            .mode()
            & 0o111
            != 0,
        "主程序缺少可执行权限"
    );
    for item in fs::read_dir(root)? {
        let item = item?;
        ensure!(
            matches!(
                item.file_name().to_str(),
                Some("RustWire.app" | "Applications")
            ),
            "镜像根目录含未允许的项目"
        );
    }
    Ok(())
}

fn verify_dmg_readonly(dmg: &Path, original: &Path) -> Result<()> {
    let mount_point = tempfile::tempdir()?;
    run_checked(
        Command::new("/usr/bin/hdiutil")
            .args(["attach", "-readonly", "-nobrowse", "-mountpoint"])
            .arg(mount_point.path())
            .arg(dmg),
    )?;
    let verified = verify_image_payload(mount_point.path(), original);
    run_checked(
        Command::new("/usr/bin/hdiutil")
            .arg("detach")
            .arg(mount_point.path()),
    )?;
    verified
}

pub fn run() -> Result<()> {
    let Some(cli) = parse_args()? else {
        return Ok(());
    };
    if cli.dmg {
        create_dmg(&cli)?;
        println!("已生成并核验 DMG：{}", cli.output.display());
    } else {
        let parent = if cli
            .output
            .file_name()
            .is_some_and(|n| n == format!("{APP_NAME}.app").as_str())
        {
            cli.output.parent().context("缺少输出父目录")?.to_path_buf()
        } else {
            ensure!(!cli.output.try_exists()?, "输出目录已存在，拒绝覆盖");
            fs::create_dir_all(&cli.output)?;
            cli.output.clone()
        };
        let app = assemble_app(&cli, &parent)?;
        let hash = sha256_file(&app.join("Contents/MacOS/rustwire-desktop"))?;
        println!(
            "已生成并核验 .app：{}\n主程序 SHA256: {hash}",
            app.display()
        );
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn fixture() -> (TempDir, Cli) {
        let tmp = tempfile::tempdir().unwrap();
        let bin_dir = tmp.path().join("bin");
        fs::create_dir(&bin_dir).unwrap();
        let exe = bin_dir.join("rustwire-desktop");
        fs::write(&exe, b"#!/bin/sh\nsleep 5\n").unwrap();
        fs::set_permissions(&exe, fs::Permissions::from_mode(0o755)).unwrap();
        let qs = tmp.path().join("quickstart.txt");
        fs::write(&qs, "Version @VERSION@\n").unwrap();
        let notices = tmp.path().join("notices.txt");
        fs::write(&notices, "MIT / Apache-2.0\n").unwrap();
        let out_dir = tmp.path().join("out");
        fs::create_dir(&out_dir).unwrap();
        let cli = Cli {
            dmg: false,
            binary_dir: bin_dir,
            output: out_dir,
            quickstart_template: qs,
            notices,
            adhoc_sign: false,
        };
        (tmp, cli)
    }

    #[test]
    fn architecture_check_rejects_scripts_and_recognizes_the_native_test_binary() {
        let (_tmp, cli) = fixture();
        assert!(verify_arm64(&cli.binary_dir.join("rustwire-desktop")).is_err());
        #[cfg(target_arch = "aarch64")]
        verify_arm64(&env::current_exe().unwrap()).unwrap();
    }

    #[test]
    fn version_policy_stays_zero_major() {
        assert!(version().unwrap().starts_with("0."));
        assert_eq!(build_number("0.3.0"), "3000");
        assert_eq!(build_number("0.3.5"), "3005");
    }

    #[test]
    fn bundle_whitelist_rejects_private_data_and_symlinks() {
        let (tmp, _cli) = fixture();
        let app = tmp.path().join("RustWire.app");
        fs::create_dir_all(app.join("Contents/MacOS")).unwrap();
        fs::create_dir_all(app.join("Contents/Resources")).unwrap();
        for rel in [
            "Contents/Info.plist",
            "Contents/MacOS/rustwire-desktop",
            "Contents/Resources/AppIcon.icns",
            "Contents/Resources/THIRD-PARTY-NOTICES.txt",
            "Contents/Resources/快速开始.txt",
        ] {
            fs::write(app.join(rel), b"x").unwrap();
        }
        assert!(verify_bundle_tree(&app).is_ok());
        let extra = app.join("Contents/Resources/Library");
        fs::create_dir(&extra).unwrap();
        assert!(verify_bundle_tree(&app).is_err());
        fs::remove_dir(extra).unwrap();
        let real = app.join("Contents/Info.plist");
        let misleading = app.join(r"Contents\Info.plist");
        fs::rename(&real, &misleading).unwrap();
        assert!(verify_bundle_tree(&app).is_err());
        fs::rename(&misleading, &real).unwrap();
        // A stray database must be rejected even if the file names look close.
        fs::write(app.join("Contents/Resources/Library.sqlite"), b"private").unwrap();
        assert!(verify_bundle_tree(&app).is_err());
        fs::remove_file(app.join("Contents/Resources/Library.sqlite")).unwrap();
        // A symlink inside the bundle is rejected.
        std::os::unix::fs::symlink("/etc/hosts", app.join("Contents/Resources/extra-link"))
            .unwrap();
        assert!(verify_bundle_tree(&app).is_err());
    }

    #[test]
    fn publish_never_replaces_an_empty_directory_file_or_dangling_link() {
        let tmp = tempfile::tempdir().unwrap();
        let staged = tmp.path().join("staged");
        let dest = tmp.path().join("destination");
        fs::create_dir(&staged).unwrap();
        fs::create_dir(&dest).unwrap();
        assert!(publish(&staged, &dest).is_err());
        assert!(staged.is_dir() && dest.is_dir());
        fs::remove_dir(&dest).unwrap();
        fs::remove_dir(&staged).unwrap();
        fs::write(&staged, b"new").unwrap();
        fs::write(&dest, b"keep").unwrap();
        assert!(publish(&staged, &dest).is_err());
        assert_eq!(fs::read(&dest).unwrap(), b"keep");
        fs::remove_file(&dest).unwrap();
        std::os::unix::fs::symlink("missing", &dest).unwrap();
        assert!(publish(&staged, &dest).is_err());
        assert!(dest.is_symlink());
        fs::remove_file(&dest).unwrap();
        publish(&staged, &dest).unwrap();
        assert_eq!(fs::read(&dest).unwrap(), b"new");
    }

    #[test]
    fn refuses_to_overwrite_existing_destination() {
        let (_tmp, cli) = fixture();
        let app = cli.output.join("RustWire.app");
        fs::create_dir(&app).unwrap();
        fs::write(app.join("keep.txt"), b"existing").unwrap();
        assert!(assemble_app(&cli, &cli.output).is_err());
        assert_eq!(fs::read(app.join("keep.txt")).unwrap(), b"existing");
        assert!(
            !cli.output
                .join("RustWire.app/Contents/Resources/Library.sqlite")
                .exists()
        );
    }
}
