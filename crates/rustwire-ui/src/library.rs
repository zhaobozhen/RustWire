use crate::strings::library as text;
use anyhow::{Context, Result, ensure};
use rustwire_glasswire::query;
use std::{
    env, fs,
    path::{Path, PathBuf},
};

#[derive(Clone, Debug, Default)]
pub struct Settings {
    pub raw_curve: bool,
    pub reduce_motion: bool,
    pub observation_off: bool,
    pub theme: usize,
    pub english: bool,
    pub side: bool,
    pub connections: crate::connections::Options,
    pub layout: crate::navigation::Layout,
    pub notifications: bool,
    pub policy: rustwire_core::Policy,
}

#[derive(Clone, Debug)]
pub struct Batch {
    pub key: String,
    pub origin: crate::monitor::Origin,
    pub bounds: (i64, i64),
    pub size: u64,
    pub withdrawn: bool,
}

#[derive(Default)]
pub struct Library {
    #[cfg(target_os = "macos")]
    pub observed_bounds: Option<(i64, i64)>,
    #[cfg(target_os = "macos")]
    pub observation_error: bool,
    pub root: PathBuf,
    pub batches: Vec<Batch>,
    pub skipped: usize,
}
fn default_path() -> Result<PathBuf> {
    let exe = env::current_exe()?;
    let neighbor = exe.parent().context(text::exe_missing())?.join("Library");
    if neighbor.is_dir() {
        return Ok(neighbor);
    }
    #[cfg(windows)]
    let local = PathBuf::from(env::var_os("LOCALAPPDATA").context(text::data_dir_missing())?);
    #[cfg(target_os = "macos")]
    let local = env::var_os("HOME")
        .map(PathBuf::from)
        .context(crate::strings::macos::home_missing())?
        .join("Library")
        .join("Application Support");
    #[cfg(not(any(windows, target_os = "macos")))]
    let local = env::var_os("XDG_DATA_HOME")
        .map(PathBuf::from)
        .or_else(|| env::var_os("HOME").map(|h| PathBuf::from(h).join(".local/share")))
        .context(text::data_dir_missing())?;
    Ok(local.join("RustWire").join("Library"))
}

fn valid_key(s: &str) -> bool {
    s.len() == 64 && s.bytes().all(|c| c.is_ascii_hexdigit())
}

pub fn batch_path(root: &Path, key: &str) -> PathBuf {
    root.join(format!("glasswire-{key}.sqlite"))
}
pub fn read(root: Option<PathBuf>) -> Result<(Library, Settings)> {
    let root = match root {
        Some(p) => p,
        None => default_path()?,
    };
    let mut batches = Vec::new();
    let mut skipped = 0;
    let mut settings = Settings::default();
    if root.try_exists()? {
        if let Ok(s) = fs::read_to_string(root.join("rustwire.ini")) {
            for line in s.lines() {
                match line.split_once('=') {
                    Some(("language", v)) => settings.english = v == "en",
                    Some(("appearance", v)) => {
                        settings.theme = v.parse::<usize>().unwrap_or(0).min(2)
                    }
                    Some(("reduce_motion", "1")) => settings.reduce_motion = true,
                    Some(("raw_curve", "1")) => settings.raw_curve = true,
                    Some(("observation_off", "1")) => settings.observation_off = true,
                    Some(("notify", "1")) => settings.notifications = true,
                    Some(("policy", v)) => {
                        settings.policy = serde_json::from_str::<rustwire_core::Policy>(v)
                            .ok()
                            .filter(|p| p.validate().is_ok())
                            .unwrap_or_default()
                    }
                    Some(("side", "1")) => settings.side = true,
                    Some(("group_sockets", "1")) => settings.connections.grouped = true,
                    Some(("hide_unowned", "1")) => settings.connections.hide_unowned = true,
                    Some(("open_groups", v)) => settings.connections.restore_open(v),
                    Some(("topmost", "1")) => settings.layout.topmost = true,
                    Some(("side_open", "1")) => settings.layout.expanded = true,
                    Some(("side_width", v)) => {
                        if let Ok(width) = v.parse::<u16>() {
                            settings.layout.width = width.clamp(80, 320);
                        }
                    }
                    Some(("chart_share", v)) => {
                        if let Ok(n) = v.parse::<u16>() {
                            settings.layout.share = n.clamp(220, 760);
                        }
                    }
                    _ => (),
                }
            }
        }
        for file in fs::read_dir(&root)? {
            let file = file?;
            if !file.file_type()?.is_file() {
                continue;
            }
            let path = file.path();
            let withdrawn = match path.extension().and_then(|s| s.to_str()) {
                Some("sqlite") => false,
                Some("withdrawn") => true,
                _ => continue,
            };
            let Some(key) = path
                .file_stem()
                .and_then(|s| s.to_str())
                .and_then(|s| s.strip_prefix("glasswire-"))
                .filter(|s| valid_key(s))
            else {
                continue;
            };
            match query::identity(&path) {
                Ok((actual, bounds)) if actual == key => batches.push(Batch {
                    key: key.to_owned(),
                    size: file.metadata()?.len(),
                    origin: crate::monitor::Origin::Archive(path),
                    bounds,
                    withdrawn,
                }),
                _ => skipped += 1,
            }
        }
        batches.sort_by_key(|b| {
            (
                b.withdrawn,
                std::cmp::Reverse(b.bounds.1),
                b.bounds.0,
                b.key.clone(),
            )
        });
    }
    #[cfg(target_os = "macos")]
    let observed = rustwire_service::recording::History::in_library(&root).bounds();
    Ok((
        Library {
            #[cfg(target_os = "macos")]
            observation_error: observed.is_err(),
            #[cfg(target_os = "macos")]
            observed_bounds: observed.ok().flatten(),
            root,
            batches,
            skipped,
        },
        settings,
    ))
}

pub fn save(root: &Path, prefs: &Settings) -> Result<()> {
    fs::create_dir_all(root)?;
    let path = root.join("rustwire.ini");
    ensure!(!path.is_symlink(), text::settings_link());
    let text = format!(
        "appearance={}\nlanguage={}\nraw_curve={}\nreduce_motion={}\nobservation_off={}\nside={}\ngroup_sockets={}\nhide_unowned={}\nopen_groups={}\ntopmost={}\nside_open={}\nside_width={}\nchart_share={}\nnotify={}\npolicy={}\n",
        prefs.theme,
        if prefs.english { "en" } else { "zh-CN" },
        usize::from(prefs.raw_curve),
        usize::from(prefs.reduce_motion),
        usize::from(prefs.observation_off),
        usize::from(prefs.side),
        usize::from(prefs.connections.grouped),
        usize::from(prefs.connections.hide_unowned),
        prefs.connections.saved_open(),
        usize::from(prefs.layout.topmost),
        usize::from(prefs.layout.expanded),
        prefs.layout.width,
        prefs.layout.share,
        usize::from(prefs.notifications),
        serde_json::to_string(&prefs.policy)?
    );
    use std::io::Write;
    let mut tmp = tempfile::NamedTempFile::new_in(root)?;
    tmp.write_all(text.as_bytes())?;
    tmp.as_file().sync_all()?;
    tmp.persist(&path).map_err(|e| e.error)?;
    Ok(())
}

/// Withdraw without removing any records. Only a file owned by this library is eligible.
pub fn toggle(batch: &Batch) -> Result<()> {
    let crate::monitor::Origin::Archive(path) = &batch.origin else {
        anyhow::bail!(text::service_batch())
    };
    let new = path.with_extension(if batch.withdrawn {
        "sqlite"
    } else {
        "withdrawn"
    });
    ensure!(
        path.is_file() && !path.is_symlink() && valid_key(&batch.key),
        text::invalid()
    );
    ensure!(!new.try_exists()?, text::duplicate());
    ensure!(
        query::identity(path)? == (batch.key.clone(), batch.bounds),
        text::changed()
    );
    fs::rename(path, new).context(text::in_use())?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn preferences_replace_atomically_and_ignore_unrelated_files() {
        let tmp = tempfile::tempdir().unwrap();
        let root = tmp.path().join("Library");
        let mut s = Settings {
            theme: 2,
            english: true,
            observation_off: true,
            raw_curve: true,
            reduce_motion: true,
            side: true,
            ..Default::default()
        };
        s.connections.grouped = true;
        s.connections.hide_unowned = true;
        s.connections.restore_open(&"f".repeat(64));
        s.layout.expanded = true;
        s.layout.width = 219;
        s.layout.topmost = true;
        s.layout.share = 444;
        save(&root, &s).unwrap();
        let path = root.join("not-a-rustwire-file.sqlite");
        fs::write(&path, b"keep").unwrap();
        let (lib, old) = read(Some(root.clone())).unwrap();
        assert!(
            lib.batches.is_empty()
                && old.english
                && old.side
                && old.observation_off
                && old.raw_curve
                && old.reduce_motion
        );
        assert_eq!(old.layout, s.layout);
        assert_eq!(old.connections, s.connections);
        s.side = false;
        save(&root, &s).unwrap();
        let (_, new) = read(Some(root.clone())).unwrap();
        assert_eq!(new.theme, 2);
        assert!(new.english);
        for value in ["", "language=fr\n", "language=zh-CN\n"] {
            fs::write(root.join("rustwire.ini"), value).unwrap();
            assert!(!read(Some(root.clone())).unwrap().1.english);
        }
        assert!(!new.side);
        assert_eq!(fs::read(path).unwrap(), b"keep");
        fs::write(
            root.join("rustwire.ini"),
            "side_width=999\nchart_share=0\ntopmost=true\n",
        )
        .unwrap();
        let (_, clamped) = read(Some(root)).unwrap();
        assert_eq!((clamped.layout.width, clamped.layout.share), (320, 220));
        assert!(!clamped.layout.topmost);
    }
}
