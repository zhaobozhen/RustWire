//! Encrypted history replication. Never opens a live collection database.
mod drive;
mod model;
mod presets;
mod query;
mod secrets;
#[cfg(test)]
mod tests;
mod transport;
mod vault;
pub use drive::GoogleLogin;
pub use presets::{Jurisdiction, Preset};
pub use secrets::{load, private_dir};
pub use transport::{Backend, Target};
pub use vault::{Publisher, Replica};

use anyhow::{Result, ensure};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::{
    fs,
    path::{Path, PathBuf},
    sync::{Arc, atomic::AtomicBool},
};
use zeroize::Zeroize;

const MAX: usize = 16 * 1024 * 1024;
const HEADER: &str = "rustwire-v1";
fn digest(bytes: &[u8]) -> String {
    format!("{:x}", Sha256::digest(bytes))
}
fn valid_id(s: &str) -> bool {
    s.len() == 64
        && s.bytes()
            .all(|b| b.is_ascii_hexdigit() && !b.is_ascii_uppercase())
}
fn random_bytes() -> Result<[u8; 32]> {
    let mut bytes = [0u8; 32];
    orion::util::secure_rand_bytes(&mut bytes)?;
    Ok(bytes)
}
fn hex(bytes: &[u8]) -> String {
    use std::fmt::Write;
    let mut code = String::with_capacity(64);
    for b in bytes {
        write!(code, "{b:02x}").unwrap();
    }
    code
}
pub fn random_id() -> Result<String> {
    Ok(hex(&random_bytes()?))
}

#[derive(Serialize, Deserialize, Clone)]
pub struct Profile {
    target: Target,
    key: [u8; 32],
    seed: [u8; 32],
    device: String,
    store_id: String,
    vault: String,
    pub name: String,
    publish: bool,
    pub paused: bool,
    #[serde(skip)]
    local: PathBuf,
    #[serde(skip)]
    library: PathBuf,
    #[serde(skip)]
    pub disabled: Arc<AtomicBool>,
    #[serde(skip)]
    access: Option<String>,
    #[serde(default)]
    pub hidden: Vec<String>,
    #[serde(skip)]
    pub remaining: Arc<std::sync::atomic::AtomicUsize>,
    #[serde(default)]
    pub last_sync: i64,
}
impl Drop for Profile {
    fn drop(&mut self) {
        self.key.zeroize();
        self.seed.zeroize();
    }
}
impl Profile {
    #[cfg(feature = "fixtures")]
    pub fn fixture(root: &Path, create: bool, code: &str) -> Result<Self> {
        let target = Target::new(
            Backend::Folder,
            root.join("exchange").to_string_lossy().into_owned(),
        );
        fs::create_dir_all(&target.location)?;
        let who = if create { "studio" } else { "laptop" };
        Self::connect_at(
            &root.join(format!("fixture-{who}")),
            root.join(who),
            target,
            who,
            code,
            create,
        )
    }
    fn open(&self) -> Result<transport::Store> {
        transport::Store::open(&self.target, &self.library, &self.local)
    }
    pub fn publishing(&self) -> bool {
        self.publish
    }
    pub fn backend(&self) -> Backend {
        self.target.backend
    }
    pub fn preset(&self) -> Preset {
        self.target
            .preset
            .unwrap_or_else(|| Preset::generic(self.target.backend))
    }
    pub fn device(&self) -> &str {
        &self.device
    }
    pub fn recovery_code(&self) -> String {
        hex(&self.key)
    }
    pub fn rename(&mut self, name: &str) -> Result<()> {
        ensure!(model::valid_name(name), "设备名称无效");
        self.name = name.trim().to_owned();
        Ok(())
    }
    fn token(&self, data: &[u8]) -> Result<String> {
        let key = orion::auth::SecretKey::try_from(self.seed.as_slice())?;
        Ok(digest(
            orion::auth::authenticate(&key, data)?.unprotected_as_ref::<[u8]>(),
        ))
    }
    pub fn connect(
        library: &Path,
        target: Target,
        name: &str,
        code: &str,
        create: bool,
    ) -> Result<Self> {
        fs::create_dir_all(library)?;
        let local = private_dir(library)?;
        Self::connect_at(library, local, target, name, code, create)
    }
    fn connect_at(
        library: &Path,
        local: PathBuf,
        target: Target,
        name: &str,
        code: &str,
        create: bool,
    ) -> Result<Self> {
        ensure!(valid_id(code), "恢复密钥应为 64 位小写十六进制");
        let mut key = [0u8; 32];
        for (i, b) in key.iter_mut().enumerate() {
            *b = u8::from_str_radix(&code[2 * i..2 * i + 2], 16)?;
        }
        fs::create_dir_all(library)?;
        fs::create_dir_all(&local)?;
        transport::check_file(&local, true)?;
        let mut p = Self {
            key,
            seed: random_bytes()?,
            device: random_id()?,
            store_id: digest(local.as_os_str().as_encoded_bytes()),
            vault: String::new(),
            target,
            library: library.to_owned(),
            local,
            publish: false,
            paused: false,
            name: String::new(),
            disabled: Arc::default(),
            access: None,
            hidden: vec![],
            remaining: Arc::default(),
            last_sync: 0,
        };
        p.rename(name)?;
        let _lock = p.lock()?;
        ensure!(
            !p.local.join("account").try_exists()?,
            "此历史库已经连接，请重新打开应用"
        );
        let store = p.open()?;
        let files = store.list()?;
        if create {
            ensure!(files.is_empty(), "请选择空的专用目录");
            store.probe()?;
            p.vault = random_id()?;
            store.put(HEADER, &p.seal("vault", &p.vault)?)?;
        } else {
            ensure!(files.iter().any(|s| s == HEADER), "未找到同步库");
            let data = store.get(HEADER)?;
            p.vault = p.unseal("vault", &data)?;
            ensure!(
                valid_id(&p.vault) && p.unseal::<String>("vault", &data)? == p.vault,
                "库标识错误"
            );
        }
        Ok(p)
    }
}
