//! Only a per-user locator is kept outside the OS secret store.
use crate::{Profile, digest, transport};
use anyhow::{Context, Result, ensure};
use std::{
    fs,
    path::{Path, PathBuf},
};
use zeroize::Zeroizing;

pub fn private_dir(library: &Path) -> Result<PathBuf> {
    #[cfg(windows)]
    let home = PathBuf::from(std::env::var_os("LOCALAPPDATA").context("用户目录不可用")?);
    #[cfg(target_os = "macos")]
    let home = PathBuf::from(std::env::var_os("HOME").context("用户目录不可用")?)
        .join("Library/Application Support");
    #[cfg(not(any(windows, target_os = "macos")))]
    let home =
        PathBuf::from(std::env::var_os("HOME").context("用户目录不可用")?).join(".local/share");
    let path = library
        .canonicalize()
        .unwrap_or_else(|_| library.to_owned());
    Ok(home
        .join("RustWire/Sync")
        .join(digest(path.as_os_str().as_encoded_bytes())))
}

#[cfg(windows)]
fn protect(input: &[u8], encrypt: bool) -> Result<Vec<u8>> {
    use std::ptr::{null, null_mut};
    use windows_sys::Win32::{Foundation::LocalFree, Security::Cryptography::*};
    use zeroize::Zeroize;
    let src = CRYPT_INTEGER_BLOB {
        cbData: input.len().try_into()?,
        pbData: input.as_ptr().cast_mut(),
    };
    let mut out = CRYPT_INTEGER_BLOB::default();
    // SAFETY: DPAPI borrows the input for this call and returns a LocalAlloc
    // buffer. Use current-user protection, no machine-wide flag and no UI.
    unsafe {
        let ok = if encrypt {
            CryptProtectData(
                &src,
                null(),
                null(),
                null(),
                null(),
                CRYPTPROTECT_UI_FORBIDDEN,
                &mut out,
            )
        } else {
            CryptUnprotectData(
                &src,
                null_mut(),
                null(),
                null(),
                null(),
                CRYPTPROTECT_UI_FORBIDDEN,
                &mut out,
            )
        };
        ensure!(ok != 0 && !out.pbData.is_null(), "系统凭据不可用");
        let bytes = std::slice::from_raw_parts_mut(out.pbData, out.cbData as usize);
        let copy = bytes.to_vec();
        bytes.zeroize();
        LocalFree(out.pbData.cast());
        Ok(copy)
    }
}
#[cfg(target_os = "macos")]
const SERVICE: &str = "org.rustwire.history-sync.v1";
#[cfg(target_os = "macos")]
fn account(dir: &Path) -> String {
    digest(dir.as_os_str().as_encoded_bytes())
}

pub fn load(library: &Path) -> Result<Option<Profile>> {
    let dir = private_dir(library)?;
    load_at(library, dir)
}
fn load_at(library: &Path, dir: PathBuf) -> Result<Option<Profile>> {
    let marker = dir.join("account");
    if !marker.try_exists()? {
        return Ok(None);
    }
    transport::check_file(&dir, true)?;
    let state = transport::local_read(&marker)?;
    #[cfg(windows)]
    let bytes = Zeroizing::new(protect(&state, false)?);
    #[cfg(target_os = "macos")]
    let bytes = Zeroizing::new(security_framework::passwords::get_generic_password(
        SERVICE,
        &account(&dir),
    )?);
    #[cfg(not(any(windows, target_os = "macos")))]
    let bytes = Zeroizing::new(Vec::<u8>::new());
    let mut profile: Profile = serde_json::from_slice(&bytes)?;
    ensure!(
        profile.store_id == digest(dir.as_os_str().as_encoded_bytes()),
        "凭据与本机库不匹配"
    );
    profile.local = dir;
    profile.library = library.to_owned();
    profile.access = Some(digest(&state));
    Ok(Some(profile))
}
impl Profile {
    pub(crate) fn authorize(&self) -> Result<()> {
        let marker = self.local.join("account");
        if let Some(token) = &self.access {
            ensure!(
                transport::local_read(&marker).is_ok_and(|s| digest(&s) == *token),
                "同步授权已改变，请重新打开应用"
            );
        } else {
            ensure!(!marker.try_exists()?, "此历史库已经连接，请重新打开应用");
        }
        Ok(())
    }
    pub fn save(&mut self) -> Result<()> {
        let _lock = self.lock()?;
        self.authorize()?;
        let bytes = Zeroizing::new(serde_json::to_vec(self)?);
        let marker = self.local.join("account");
        #[cfg(windows)]
        let state = protect(&bytes, true)?;
        #[cfg(target_os = "macos")]
        let state = {
            security_framework::passwords::set_generic_password(
                SERVICE,
                &account(&self.local),
                &bytes,
            )?;
            crate::random_id()?.into_bytes()
        };
        #[cfg(not(any(windows, target_os = "macos")))]
        let state = unsupported(&bytes)?;
        transport::atomic(&marker, &state, true)?;
        self.access = Some(digest(&state));
        Ok(())
    }

    pub fn disconnect(&self, remove_cache: bool) -> Result<()> {
        let _lock = self.lock()?;
        self.authorize()?;
        if remove_cache {
            let file = self.cache_file();
            if file.try_exists()? {
                transport::check_file(&file, false)?;
                fs::remove_file(file)?;
            }
        }
        let marker = self.local.join("account");
        transport::check_file(&marker, false)?;
        #[cfg(target_os = "macos")]
        security_framework::passwords::delete_generic_password(SERVICE, &account(&self.local))?;
        fs::remove_file(marker)?;
        Ok(())
    }
}

#[cfg(not(any(windows, target_os = "macos")))]
fn unsupported(_bytes: &[u8]) -> Result<Vec<u8>> {
    anyhow::bail!("本系统不支持保存凭据")
}

#[test]
#[cfg(windows)]
fn protected_profile_roundtrip_and_revocation() -> Result<()> {
    let tmp = tempfile::tempdir()?;
    let lib = tmp.path().join("library");
    let local = tmp.path().join("private");
    let cloud = tmp.path().join("exchange");
    fs::create_dir(&cloud)?;
    let key = crate::random_id()?;
    let target = crate::Target::new(crate::Backend::Folder, cloud.to_string_lossy().into_owned());
    let mut p = Profile::connect_at(&lib, local.clone(), target, "work", &key, true)?;
    p.save()?;
    let raw = fs::read(local.join("account"))?;
    assert!(!raw.windows(key.len()).any(|s| s == key.as_bytes()));
    let mut b = load_at(&lib, local.clone())?.unwrap();
    assert!(b.recovery_code() == key);
    b.paused = true;
    b.save()?;
    assert!(p.authorize().is_err());
    assert!(p.save().is_err());
    b.disconnect(false)?;
    assert!(load_at(&lib, local)?.is_none());
    assert!(cloud.join(crate::HEADER).is_file());
    Ok(())
}
