//! Reproducible package layout using Windows Installer and the built-in MakeCab.
//! The MSI is per user, never carries history or registers a privileged service.
mod msi;
use anyhow::{Context, Result, ensure};
use msi::Database;
use sha2::{Digest, Sha256};
use std::{
    env, fs,
    io::Write,
    os::windows::process::CommandExt,
    path::{Path, PathBuf},
    process::Command,
};
use windows_sys::Win32::System::SystemInformation::GetSystemDirectoryW;

const PRODUCT: &str = "RustWire";
const UPGRADE: &str = "{562CE52B-B30D-4F31-B188-E549C79F9762}";
const TEST_UPGRADE: &str = "{949B8AC2-399A-4867-8307-1FC208D33E4C}";
const FILES: [(&str, &str, &str); 5] = [
    ("Desktop", "RustWire.exe", "RustWire.exe"),
    ("CLI", "RustWire-CLI.exe", "RWCLI.EXE|RustWire-CLI.exe"),
    (
        "Service",
        "RustWire-Service.exe",
        "RWSVC.EXE|RustWire-Service.exe",
    ),
    ("Guide", "快速开始.txt", "RWHELP.TXT|QuickStart.txt"),
    (
        "Notices",
        "THIRD-PARTY-NOTICES.txt",
        "NOTICES.TXT|THIRD-PARTY-NOTICES.txt",
    ),
];

fn cabinet(source: &Path, build: &Path) -> Result<PathBuf> {
    let mut ddf = String::from(
        ".OPTION EXPLICIT\r\n.Set CabinetNameTemplate=payload.cab\r\n.Set DiskDirectoryTemplate=.\r\n.Set MaxDiskSize=0\r\n.Set MaxCabinetSize=0\r\n.Set Compress=ON\r\n.Set Cabinet=ON\r\n.Set CompressionType=MSZIP\r\n",
    );
    for (key, file, _) in FILES {
        let from = source.join(file);
        ensure!(
            from.is_file() && !from.is_symlink(),
            "Missing regular release file {file}"
        );
        fs::copy(&from, build.join(key))?;
        ddf += &format!("{key} {key}\r\n")
    }
    fs::write(build.join("build.ddf"), ddf)?;
    let mut base = [0u16; 32768];
    let n = unsafe { GetSystemDirectoryW(base.as_mut_ptr(), base.len() as u32) } as usize;
    ensure!(
        (1..base.len()).contains(&n),
        "Cannot locate the Windows system directory"
    );
    let exe = PathBuf::from(String::from_utf16(&base[..n])?).join("makecab.exe");
    let output = Command::new(exe)
        .args(["/F", "build.ddf"])
        .current_dir(build)
        .creation_flags(0x08000000)
        .output()?;
    let path = build.join("payload.cab");
    ensure!(
        output.status.success() && path.is_file(),
        "MakeCab: {} {}",
        String::from_utf8_lossy(&output.stdout),
        String::from_utf8_lossy(&output.stderr)
    );
    Ok(path)
}

fn tables(db: &Database) -> Result<()> {
    for sql in [
        "CREATE TABLE `Property` (`Property` CHAR(72) NOT NULL, `Value` CHAR(0) NOT NULL LOCALIZABLE PRIMARY KEY `Property`)",
        "CREATE TABLE `Directory` (`Directory` CHAR(72) NOT NULL, `Directory_Parent` CHAR(72), `DefaultDir` CHAR(255) NOT NULL LOCALIZABLE PRIMARY KEY `Directory`)",
        "CREATE TABLE `Component` (`Component` CHAR(72) NOT NULL, `ComponentId` CHAR(38), `Directory_` CHAR(72) NOT NULL, `Attributes` SHORT NOT NULL, `Condition` CHAR(255), `KeyPath` CHAR(72) PRIMARY KEY `Component`)",
        "CREATE TABLE `Feature` (`Feature` CHAR(38) NOT NULL, `Feature_Parent` CHAR(38), `Title` CHAR(64) LOCALIZABLE, `Description` CHAR(255) LOCALIZABLE, `Display` SHORT, `Level` SHORT NOT NULL, `Directory_` CHAR(72), `Attributes` SHORT NOT NULL PRIMARY KEY `Feature`)",
        "CREATE TABLE `FeatureComponents` (`Feature_` CHAR(38) NOT NULL, `Component_` CHAR(72) NOT NULL PRIMARY KEY `Feature_`, `Component_`)",
        "CREATE TABLE `File` (`File` CHAR(72) NOT NULL, `Component_` CHAR(72) NOT NULL, `FileName` CHAR(255) NOT NULL LOCALIZABLE, `FileSize` LONG NOT NULL, `Version` CHAR(72), `Language` CHAR(20), `Attributes` SHORT, `Sequence` SHORT NOT NULL PRIMARY KEY `File`)",
        "CREATE TABLE `Media` (`DiskId` SHORT NOT NULL, `LastSequence` SHORT NOT NULL, `DiskPrompt` CHAR(64) LOCALIZABLE, `Cabinet` CHAR(255), `VolumeLabel` CHAR(32), `Source` CHAR(72) PRIMARY KEY `DiskId`)",
        "CREATE TABLE `Registry` (`Registry` CHAR(72) NOT NULL, `Root` SHORT NOT NULL, `Key` CHAR(255) NOT NULL LOCALIZABLE, `Name` CHAR(255) LOCALIZABLE, `Value` CHAR(0) LOCALIZABLE, `Component_` CHAR(72) NOT NULL PRIMARY KEY `Registry`)",
        "CREATE TABLE `Shortcut` (`Shortcut` CHAR(72) NOT NULL, `Directory_` CHAR(72) NOT NULL, `Name` CHAR(128) NOT NULL LOCALIZABLE, `Component_` CHAR(72) NOT NULL, `Target` CHAR(72) NOT NULL, `Arguments` CHAR(255), `Description` CHAR(255) LOCALIZABLE, `Hotkey` SHORT, `Icon_` CHAR(72), `IconIndex` SHORT, `ShowCmd` SHORT, `WkDir` CHAR(72) PRIMARY KEY `Shortcut`)",
        "CREATE TABLE `Upgrade` (`UpgradeCode` CHAR(38) NOT NULL, `VersionMin` CHAR(20), `VersionMax` CHAR(20), `Language` CHAR(255), `Attributes` LONG NOT NULL, `Remove` CHAR(255), `ActionProperty` CHAR(72) NOT NULL PRIMARY KEY `UpgradeCode`,`VersionMin`,`VersionMax`,`Language`,`Attributes`)",
        "CREATE TABLE `Signature` (`Signature` CHAR(72) NOT NULL,`FileName` CHAR(255) NOT NULL,`MinVersion` CHAR(20),`MaxVersion` CHAR(20),`MinSize` LONG,`MaxSize` LONG,`MinDate` LONG,`MaxDate` LONG,`Languages` CHAR(255) PRIMARY KEY `Signature`)",
        "CREATE TABLE `AppSearch` (`Property` CHAR(72) NOT NULL, `Signature_` CHAR(72) NOT NULL PRIMARY KEY `Property`, `Signature_`)",
        "CREATE TABLE `RegLocator` (`Signature_` CHAR(72) NOT NULL, `Root` SHORT NOT NULL, `Key` CHAR(255) NOT NULL, `Name` CHAR(255), `Type` SHORT PRIMARY KEY `Signature_`)",
        "CREATE TABLE `LaunchCondition` (`Condition` CHAR(255) NOT NULL, `Description` CHAR(255) NOT NULL LOCALIZABLE PRIMARY KEY `Condition`)",
    ] {
        db.exec(sql)?
    }
    Ok(())
}

fn sequence(db: &Database, name: &str, steps: &[(&str, i32)]) -> Result<()> {
    db.exec(&format!("CREATE TABLE `{name}` (`Action` CHAR(72) NOT NULL, `Condition` CHAR(255), `Sequence` SHORT PRIMARY KEY `Action`)"))?;
    for (action, order) in steps {
        db.insert(name, &["Action", "Sequence"], &[action, &order.to_string()])?;
    }
    Ok(())
}

fn assemble(src: &Path, path: &Path, fixture: Option<u16>) -> Result<()> {
    let build = tempfile::tempdir()?;
    let cab = cabinet(src, build.path())?;
    let db = Database::open(path, true)?;
    db.summary()?;
    tables(&db)?;
    let (product, upgrade) = if fixture.is_some() {
        ("RustWireLifecycleCheck", TEST_UPGRADE)
    } else {
        (PRODUCT, UPGRADE)
    };
    // Windows Installer compares only three numeric fields. RC revisions
    // precede the final 1.0.0 to allow a normal major upgrade.
    let version = fixture.map(|n| format!("0.1.{n}")).unwrap_or_else(|| {
        let app = env!("CARGO_PKG_VERSION");
        app.strip_prefix("1.0.0-rc.")
            .map_or_else(|| app.to_string(), |rc| format!("0.99.{rc}"))
    });
    let code = msi::guid()?;
    for (k, v) in [
        ("ProductCode", code.as_str()),
        ("UpgradeCode", upgrade),
        ("ProductName", product),
        ("ProductVersion", &version),
        ("ProductLanguage", "1033"),
        ("Manufacturer", "RustWire"),
        ("INSTALLLEVEL", "1"),
        ("ARPNOMODIFY", "1"),
        ("SecureCustomProperties", "APPDIR;RWPREVIOUS;RWNEWER"),
    ] {
        db.insert("Property", &["Property", "Value"], &[k, v])?
    }
    db.insert(
        "Directory",
        &["Directory", "DefaultDir"],
        &["TARGETDIR", "SourceDir"],
    )?;
    for (key, up, name) in [
        ("LocalAppDataFolder", "TARGETDIR", "."),
        ("UserPrograms", "LocalAppDataFolder", "Programs"),
        (
            "APPDIR",
            "UserPrograms",
            if fixture.is_some() {
                "RWCHECK|RustWireLifecycleCheck"
            } else {
                "RustWire"
            },
        ),
        ("ProgramMenuFolder", "TARGETDIR", "."),
    ] {
        db.insert(
            "Directory",
            &["Directory", "Directory_Parent", "DefaultDir"],
            &[key, up, name],
        )?;
    }
    db.insert(
        "Feature",
        &[
            "Feature",
            "Title",
            "Display",
            "Level",
            "Directory_",
            "Attributes",
        ],
        &["Viewer", product, "1", "1", "APPDIR", "0"],
    )?;
    let reg = format!(r"Software\{product}\Installed");
    // Maintenance must resolve the same folder even when a caller supplied
    // APPDIR for the first install and removed it from subsequent commands.
    db.insert(
        "AppSearch",
        &["Property", "Signature_"],
        &["APPDIR", "ExistingFolder"],
    )?;
    db.insert(
        "RegLocator",
        &["Signature_", "Root", "Key", "Name", "Type"],
        &["ExistingFolder", "1", &reg, "Desktop", "18"],
    )?;
    for (index, (key, _, name)) in FILES.iter().enumerate() {
        let marker = format!("Key{key}");
        let component = format!(
            "{{17C0BDCA-BBE8-4A23-BB63-9AD6AAA1{:04X}}}",
            index + if fixture.is_some() { 100 } else { 1 }
        );
        db.insert(
            "Component",
            &[
                "Component",
                "ComponentId",
                "Directory_",
                "Attributes",
                "KeyPath",
            ],
            &[key, &component, "APPDIR", "260", &marker],
        )?;
        db.insert(
            "Registry",
            &["Registry", "Root", "Key", "Name", "Value", "Component_"],
            &[&marker, "1", &reg, key, "[APPDIR]", key],
        )?;
        db.insert(
            "FeatureComponents",
            &["Feature_", "Component_"],
            &["Viewer", key],
        )?;
        db.insert(
            "File",
            &[
                "File",
                "Component_",
                "FileName",
                "FileSize",
                "Attributes",
                "Sequence",
            ],
            &[
                key,
                key,
                name,
                &fs::metadata(build.path().join(key))?.len().to_string(),
                "16384",
                &(index + 1).to_string(),
            ],
        )?;
    }
    db.insert(
        "Shortcut",
        &[
            "Shortcut",
            "Directory_",
            "Name",
            "Component_",
            "Target",
            "Description",
            "ShowCmd",
            "WkDir",
        ],
        &[
            "StartMenu",
            "ProgramMenuFolder",
            if fixture.is_some() {
                "RWCHECK|RustWireLifecycleCheck"
            } else {
                "RustWire"
            },
            "Desktop",
            "[#Desktop]",
            "RustWire - Network history",
            "1",
            "APPDIR",
        ],
    )?;
    db.insert(
        "Media",
        &["DiskId", "LastSequence", "Cabinet"],
        &["1", "5", "#payload.cab"],
    )?;
    db.stream("_Streams", "payload.cab", &cab)?;
    db.insert(
        "Upgrade",
        &[
            "UpgradeCode",
            "VersionMin",
            "VersionMax",
            "Attributes",
            "ActionProperty",
        ],
        &[upgrade, "0.0.0", &version, "768", "RWPREVIOUS"],
    )?;
    db.insert(
        "Upgrade",
        &["UpgradeCode", "VersionMin", "Attributes", "ActionProperty"],
        &[upgrade, &version, "2", "RWNEWER"],
    )?;
    for (rule, message) in [
        (
            "Installed OR (VersionNT64 AND NOT ALLUSERS)",
            "This package is for the current user on 64-bit Windows.",
        ),
        (
            "Installed OR NOT RWNEWER",
            "A newer copy is installed. Uninstall the viewer first to roll back. Your history will be kept.",
        ),
    ] {
        db.insert(
            "LaunchCondition",
            &["Condition", "Description"],
            &[rule, message],
        )?
    }
    let cost = [
        ("CostInitialize", 800),
        ("FileCost", 900),
        ("CostFinalize", 1000),
    ];
    let mut run = vec![
        ("FindRelatedProducts", 25),
        ("AppSearch", 50),
        ("LaunchConditions", 100),
        ("ValidateProductID", 700),
    ];
    run.extend(cost);
    let mut ui = run.clone();
    ui.push(("ExecuteAction", 1300));
    sequence(&db, "InstallUISequence", &ui)?;
    run.extend([
        ("InstallValidate", 1400),
        ("InstallInitialize", 1500),
        ("RemoveExistingProducts", 1510),
        ("ProcessComponents", 1600),
        ("UnpublishFeatures", 1800),
        ("RemoveRegistryValues", 2600),
        ("RemoveShortcuts", 3200),
        ("RemoveFiles", 3500),
        ("RemoveFolders", 3600),
        ("CreateFolders", 3700),
        ("InstallFiles", 4000),
        ("CreateShortcuts", 4500),
        ("WriteRegistryValues", 5000),
        ("RegisterUser", 6000),
        ("RegisterProduct", 6100),
        ("PublishFeatures", 6300),
        ("PublishProduct", 6400),
        ("InstallFinalize", 6600),
    ]);
    sequence(&db, "InstallExecuteSequence", &run)?;
    let mut admin = cost.to_vec();
    admin.extend([
        ("InstallValidate", 1400),
        ("InstallInitialize", 1500),
        ("InstallAdminPackage", 3900),
        ("InstallFiles", 4000),
        ("InstallFinalize", 6600),
    ]);
    sequence(&db, "AdminExecuteSequence", &admin)?;
    let mut admin_ui = cost.to_vec();
    admin_ui.push(("ExecuteAction", 1300));
    sequence(&db, "AdminUISequence", &admin_ui)?;
    db.commit()?;
    println!("product={product} version={version} code={code}");
    Ok(())
}
fn inspect(path: &Path) -> Result<()> {
    msi::verify(path).context("MsiVerifyPackage")?;
    let db = Database::open(path, false)?;
    let tables = db.strings("SELECT `Name` FROM `_Tables`")?;
    ensure!(
        !tables.iter().any(|t| matches!(
            t.as_str(),
            "CustomAction" | "ServiceInstall" | "ServiceControl"
        )),
        "Unexpected installation actions"
    );
    let files = db.strings("SELECT `File` FROM `File` ORDER BY `Sequence`")?;
    ensure!(files == FILES.map(|f| f.0), "Unexpected files");
    println!(
        "verified: {} MSI tables, {} payload files",
        tables.len(),
        files.len()
    );
    Ok(())
}

fn main() -> Result<()> {
    let args = env::args_os()
        .skip(1)
        .map(PathBuf::from)
        .collect::<Vec<_>>();
    if args.len() == 1 {
        return inspect(&args[0]);
    }
    ensure!(
        matches!(args.len(), 2 | 3),
        "rustwire-package <release directory> <new MSI> [test revision]"
    );
    let fixture = args
        .get(2)
        .map(|v| v.to_string_lossy().parse::<u16>())
        .transpose()?;
    let dir = fs::canonicalize(&args[0])?;
    let out = std::path::absolute(&args[1])?;
    ensure!(
        !out.try_exists()?
            && out
                .extension()
                .is_some_and(|s| s.eq_ignore_ascii_case("msi")),
        "Use a new .msi path"
    );
    let temp = tempfile::tempdir_in(out.parent().context("missing output directory")?)?;
    let stage = temp.path().join("RustWire.msi");
    assemble(&dir, &stage, fixture)?;
    inspect(&stage)?;
    let mut digest = Sha256::new();
    std::io::copy(&mut fs::File::open(&stage)?, &mut digest)?;
    let mut tmp = tempfile::NamedTempFile::new_in(temp.path())?;
    std::io::copy(&mut fs::File::open(stage)?, tmp.as_file_mut())?;
    tmp.flush()?;
    tmp.as_file().sync_all()?;
    tmp.persist_noclobber(out).map_err(|e| e.error)?;
    println!("sha256={:x}", digest.finalize());
    Ok(())
}
