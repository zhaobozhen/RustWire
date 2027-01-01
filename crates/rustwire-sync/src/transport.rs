//! Caller-owned, dedicated storage. All operations run off the UI and collector threads.
use crate::{MAX, random_id};
use anyhow::{Context, Result, bail, ensure};
use opendal::{Operator, services::S3};
use reqwest::{Client, Method, StatusCode};
use serde::{Deserialize, Serialize};
use std::{
    fs,
    io::{Read, Write},
    path::{Path, PathBuf},
    time::Duration,
};
use url::Url;
use zeroize::Zeroize;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Default, Serialize, Deserialize)]
pub enum Backend {
    #[default]
    Folder,
    WebDav,
    S3,
    GoogleDrive,
}

#[derive(Clone, Default, Serialize, Deserialize)]
pub struct Target {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub(crate) preset: Option<crate::Preset>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub(crate) google: Option<crate::drive::Credentials>,
    pub backend: Backend,
    pub location: String,
    pub user: String,
    pub password: String,
    pub region: String,
    pub bucket: String,
    pub prefix: String,
    pub token: String,
    pub virtual_host: bool,
}
impl Drop for Target {
    fn drop(&mut self) {
        self.password.zeroize();
        self.token.zeroize();
    }
}
impl Target {
    pub fn new(backend: Backend, location: String) -> Self {
        Self {
            preset: None,
            google: None,
            backend,
            location,
            user: String::new(),
            password: String::new(),
            region: String::new(),
            bucket: String::new(),
            prefix: String::new(),
            token: String::new(),
            virtual_host: false,
        }
    }
}

pub(crate) fn check_file(path: &Path, directory: bool) -> Result<()> {
    let meta = fs::symlink_metadata(path)?;
    ensure!(
        if directory {
            meta.is_dir()
        } else {
            meta.is_file()
        },
        "不是普通文件或目录"
    );
    #[cfg(windows)]
    {
        use std::os::windows::{
            fs::{MetadataExt, OpenOptionsExt},
            io::AsRawHandle,
        };
        use windows_sys::Win32::{
            Storage::FileSystem::*,
            System::SystemServices::{IO_REPARSE_TAG_CLOUD, IO_REPARSE_TAG_CLOUD_MASK},
        };
        if meta.file_attributes() & FILE_ATTRIBUTE_REPARSE_POINT != 0 {
            let file = fs::OpenOptions::new()
                .access_mode(FILE_READ_ATTRIBUTES)
                .custom_flags(FILE_FLAG_OPEN_REPARSE_POINT | FILE_FLAG_BACKUP_SEMANTICS)
                .open(path)?;
            let mut info = FILE_ATTRIBUTE_TAG_INFO::default();
            // SAFETY: this live handle points to the reparse point itself.
            // The output buffer has the exact size required by the class.
            let ok = unsafe {
                GetFileInformationByHandleEx(
                    file.as_raw_handle(),
                    FileAttributeTagInfo,
                    (&mut info as *mut FILE_ATTRIBUTE_TAG_INFO).cast(),
                    std::mem::size_of_val(&info) as u32,
                )
            };
            ensure!(
                ok != 0
                    && info.ReparseTag & !IO_REPARSE_TAG_CLOUD_MASK == IO_REPARSE_TAG_CLOUD
                    && info.FileAttributes
                        & (FILE_ATTRIBUTE_OFFLINE
                            | FILE_ATTRIBUTE_RECALL_ON_OPEN
                            | FILE_ATTRIBUTE_RECALL_ON_DATA_ACCESS)
                        == 0,
                "拒绝重解析点，请使用完整下载的本地文件"
            );
        }
    }
    Ok(())
}
pub(crate) fn local_read(path: &Path) -> Result<Vec<u8>> {
    check_file(path, false)?;
    let mut data = vec![];
    fs::File::open(path)?
        .take((MAX + 1) as u64)
        .read_to_end(&mut data)?;
    ensure!(data.len() <= MAX, "对象过大");
    Ok(data)
}
pub(crate) fn atomic(path: &Path, data: &[u8], replace: bool) -> Result<()> {
    let dir = path.parent().context("缺少目录")?;
    check_file(dir, true)?;
    let mut tmp = tempfile::NamedTempFile::new_in(dir)?;
    tmp.write_all(data)?;
    tmp.as_file().sync_all()?;
    if replace {
        tmp.persist(path)?;
    } else {
        tmp.persist_noclobber(path)?;
    }
    Ok(())
}
fn endpoint(target: &Target) -> Result<Url> {
    let mut url = Url::parse(target.location.trim())?;
    ensure!(
        (url.scheme() == "https"
            || (cfg!(test) && url.scheme() == "http" && url.host_str() == Some("127.0.0.1")))
            && url.has_host()
            && url.username().is_empty()
            && url.password().is_none()
            && url.query().is_none()
            && url.fragment().is_none(),
        "需填写不含凭据的 HTTPS 地址"
    );
    ensure!(
        !target.user.trim().is_empty() && !target.password.is_empty(),
        "缺少凭据"
    );
    if !url.path().ends_with('/') {
        url.path_segments_mut()
            .map_err(|_| anyhow::anyhow!("地址无效"))?
            .push("");
    }
    Ok(url)
}

enum Remote {
    Dav(Client, Url, Box<Target>),
    Bucket(Operator),
    Google(Box<crate::drive::Drive>),
}
pub(crate) enum Store {
    Folder(PathBuf),
    Online(Box<Online>),
}
pub(crate) struct Online {
    rt: tokio::runtime::Runtime,
    remote: Remote,
}
pub(crate) fn http_client() -> Result<Client> {
    Ok(Client::builder()
        .no_proxy()
        .redirect(reqwest::redirect::Policy::none())
        .connect_timeout(Duration::from_secs(8))
        .timeout(Duration::from_secs(35))
        .build()?)
}

impl Store {
    fn retry_read<T>(&self, mut read: impl FnMut() -> Result<T>) -> Result<T> {
        let mut wait = 100;
        loop {
            let result = read();
            let Err(e) = &result else { return result };
            let transient = e
                .downcast_ref::<opendal::Error>()
                .is_some_and(|e| e.is_temporary())
                || e.downcast_ref::<reqwest::Error>().is_some_and(|e| {
                    e.is_timeout()
                        || e.is_connect()
                        || e.is_request()
                        || e.is_body()
                        || e.status().is_some_and(|s| {
                            s.is_server_error() || s == StatusCode::TOO_MANY_REQUESTS
                        })
                });
            if !transient || wait > 500 {
                return result;
            }
            std::thread::sleep(Duration::from_millis(wait));
            wait *= 4;
        }
    }
    pub fn open(cfg: &Target, library: &Path, cache: &Path) -> Result<Self> {
        if cfg.backend == Backend::Folder {
            let path = Path::new(&cfg.location);
            ensure!(path.is_absolute(), "请选择本机绝对路径");
            check_file(path, true)?;
            let dir = path.canonicalize()?;
            #[cfg(windows)]
            if let Some(common) = std::env::var_os("ProgramData") {
                // A standard user cannot open the service directory. Resolve
                // the public parent, never inspect the protected data itself.
                let service = PathBuf::from(common).canonicalize()?.join("RustWire");
                ensure!(
                    !dir.starts_with(&service) && !service.starts_with(&dir),
                    "同步目录不能与历史库或缓存重叠"
                );
            }
            for other in [library, cache] {
                let local = other.canonicalize()?;
                let private = if other == cache {
                    local
                        .parent()
                        .filter(|p| p.ends_with("Sync"))
                        .unwrap_or(&local)
                } else {
                    &local
                };
                ensure!(
                    !local.starts_with(&dir) && !dir.starts_with(private),
                    "同步目录不能与历史库或缓存重叠"
                );
            }
            return Ok(Self::Folder(dir));
        }
        let rt = tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()?;
        let client = http_client()?;
        if cfg.backend == Backend::GoogleDrive {
            let drive = crate::drive::Drive::new(
                client,
                cfg.google.clone().context("请先使用 Google 账号登录")?,
            );
            return Ok(Self::Online(Box::new(Online {
                rt,
                remote: Remote::Google(Box::new(drive)),
            })));
        }
        let url = endpoint(cfg)?;
        let remote = if cfg.backend == Backend::WebDav {
            Remote::Dav(client, url, Box::new(cfg.clone()))
        } else {
            ensure!(
                url.path() == "/"
                    && !cfg.bucket.is_empty()
                    && !cfg.region.is_empty()
                    && cfg.bucket.bytes().all(|b| b.is_ascii_lowercase()
                        || b.is_ascii_digit()
                        || b".-".contains(&b))
                    && !cfg.bucket.contains("..")
                    && !cfg.bucket.starts_with('.')
                    && !cfg.bucket.ends_with('.')
                    && cfg
                        .region
                        .bytes()
                        .all(|b| b.is_ascii_alphanumeric() || b == b'-')
                    && cfg
                        .prefix
                        .split('/')
                        .all(|p| !matches!(p, "." | "..") && !p.contains(['\\', '?', '#', '%'])),
                "S3 地址、区域、桶或前缀无效"
            );
            let _guard = rt.enter();
            opendal::install_default();
            let mut builder = S3::default()
                .endpoint(url.as_str().trim_end_matches('/'))
                .bucket(&cfg.bucket)
                .region(&cfg.region)
                .root(&cfg.prefix)
                .disable_config_load()
                .disable_ec2_metadata()
                .access_key_id(&cfg.user)
                .secret_access_key(&cfg.password);
            if cfg.virtual_host {
                builder = builder.enable_virtual_host_style();
            }
            if !cfg.token.is_empty() {
                builder = builder.session_token(&cfg.token);
            }
            let op = Operator::new(builder)?;
            let ctx = op
                .context()
                .with_http_transport(opendal::HttpTransporter::new(
                    opendal_http_transport_reqwest::ReqwestTransport::new(client),
                ));
            Remote::Bucket(op.with_context(ctx))
        };
        Ok(Self::Online(Box::new(Online { rt, remote })))
    }
    pub fn list(&self) -> Result<Vec<String>> {
        self.retry_read(|| self.list_once())
    }
    fn list_once(&self) -> Result<Vec<String>> {
        match self {
            Self::Folder(path) => {
                check_file(path, true)?;
                fs::read_dir(path)?
                    .map(|e| Ok(e?.file_name().into_string().unwrap_or_default()))
                    .collect()
            }
            Self::Online(net) => net.rt.block_on(async {
                match &net.remote {
                    Remote::Google(drive) => drive.list().await,
                    Remote::Bucket(op) => Ok(op
                        .list("/")
                        .await?
                        .into_iter()
                        .map(|e| e.path().to_owned())
                        .filter(|p| !p.is_empty() && p != "/")
                        .collect()),
                    dav => {
                        let response = dav
                            .request("PROPFIND", "")?
                            .header("Depth", "1")
                            .header("Content-Type", "application/xml")
                            .body(
                                r#"<propfind xmlns="DAV:"><prop><resourcetype/></prop></propfind>"#,
                            )
                            .send()
                            .await?;
                        ensure!(
                            response.status() == StatusCode::MULTI_STATUS,
                            "WebDAV 列举失败"
                        );
                        dav_list(&bounded(response).await?)
                    }
                }
            }),
        }
    }
    pub fn get(&self, key: &str) -> Result<Vec<u8>> {
        self.retry_read(|| self.get_once(key))
    }
    fn get_once(&self, key: &str) -> Result<Vec<u8>> {
        valid(key)?;
        match self {
            Self::Folder(root) => {
                check_file(root, true)?;
                let path = root.join(key);
                check_file(path.parent().unwrap(), true)?;
                local_read(&path)
            }
            Self::Online(net) => net.rt.block_on(async {
                match &net.remote {
                    Remote::Google(drive) => drive.get(key).await,
                    Remote::Bucket(op) => {
                        let len = op.stat(key).await?.content_length();
                        ensure!(len > 0 && len <= MAX as u64, "S3 对象大小异常");
                        let data = op.read_with(key).range(0..len).await?;
                        ensure!(data.len() == len as usize, "S3 响应不完整");
                        Ok(data.to_vec())
                    }
                    dav => bounded(dav.request("GET", key)?.send().await?).await,
                }
            }),
        }
    }
    fn create(&self, key: &str, data: &[u8]) -> Result<()> {
        valid(key)?;
        ensure!(!data.is_empty() && data.len() <= MAX, "对象过大或为空");
        match self {
            Self::Folder(root) => {
                check_file(root, true)?;
                let path = root.join(key);
                if key.starts_with("objects/") {
                    fs::create_dir_all(root.join("objects"))?;
                }
                atomic(&path, data, false)
            }
            Self::Online(net) => net.rt.block_on(async {
                match &net.remote {
                    Remote::Google(drive) => drive.create(key, data).await?,
                    Remote::Bucket(op) => {
                        op.write_with(key, data.to_vec())
                            .if_not_exists(true)
                            .await?;
                    }
                    dav => {
                        let response = dav
                            .request("PUT", key)?
                            .header("If-None-Match", "*")
                            .body(data.to_vec())
                            .send()
                            .await?;
                        response.error_for_status_ref()?;
                        ensure!(response.status().is_success(), "WebDAV 条件写入失败");
                    }
                }
                Ok(())
            }),
        }
    }
    /// Never replay an uncertain write. Verify the existing ciphertext,
    /// including after a lost acknowledgement or an already-present object.
    pub fn put(&self, key: &str, data: &[u8]) -> Result<()> {
        self.retry_read(|| {
            let created = self.create(key, data);
            match self.get(key) {
                Ok(seen) if seen == data => Ok(()),
                Ok(_) => bail!("存储端校验失败"),
                Err(e) => {
                    // A retry of the same conditional PUT is only safe after
                    // the server explicitly says the object is absent.
                    if e.downcast_ref::<reqwest::Error>().and_then(|v| v.status())
                        == Some(StatusCode::NOT_FOUND)
                        || e.downcast_ref::<opendal::Error>()
                            .is_some_and(|v| v.kind() == opendal::ErrorKind::NotFound)
                    {
                        created?;
                    }
                    bail!("无法确认已写入的密文，保留下次重试")
                }
            }
        })
    }
    pub fn probe(&self) -> Result<()> {
        if let Self::Online(net) = self
            && let Remote::Google(drive) = &net.remote
        {
            return net.rt.block_on(drive.probe());
        }
        let name = format!("probe-{}", random_id()?);
        let first = random_id()?;
        self.put(&name, first.as_bytes())?;
        let conflict = self
            .retry_read(|| self.create(&name, b"probe"))
            .err()
            .is_some_and(|e| {
                e.downcast_ref::<reqwest::Error>()
                    .is_some_and(|r| r.status() == Some(StatusCode::PRECONDITION_FAILED))
                    || e.downcast_ref::<opendal::Error>().is_some_and(|r| {
                        matches!(
                            r.kind(),
                            opendal::ErrorKind::ConditionNotMatch
                                | opendal::ErrorKind::AlreadyExists
                        )
                    })
                    || matches!(self, Self::Folder(_)) && self.get(&name).is_ok()
            });
        let protected = conflict && self.get(&name)? == first.as_bytes();
        match self {
            Self::Folder(dir) => {
                check_file(dir, true)?;
                fs::remove_file(dir.join(name))?;
            }
            Self::Online(net) => net.rt.block_on(async {
                match &net.remote {
                    Remote::Bucket(op) => {
                        op.delete(&name).await?;
                    }
                    dav => {
                        dav.request("DELETE", &name)?
                            .send()
                            .await?
                            .error_for_status()?;
                        let r = dav.request("MKCOL", "objects/")?.send().await?;
                        ensure!(
                            r.status().is_success() || r.status() == StatusCode::METHOD_NOT_ALLOWED,
                            "无法建立数据目录"
                        );
                    }
                }
                Ok::<_, anyhow::Error>(())
            })?,
        }
        ensure!(protected, "存储端不支持安全的条件创建，只能查看");
        Ok(())
    }
}
fn valid(key: &str) -> Result<()> {
    let id = key.strip_prefix("objects/").unwrap_or(key);
    ensure!(
        !id.is_empty()
            && id.len() < 180
            && id
                .bytes()
                .all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == b'-'),
        "无效对象名"
    );
    Ok(())
}
impl Remote {
    fn request(&self, method: &str, key: &str) -> Result<reqwest::RequestBuilder> {
        let Self::Dav(client, base, cfg) = self else {
            unreachable!()
        };
        Ok(client
            .request(Method::from_bytes(method.as_bytes())?, base.join(key)?)
            .basic_auth(&cfg.user, Some(&cfg.password)))
    }
}
pub(crate) async fn bounded(response: reqwest::Response) -> Result<Vec<u8>> {
    let mut response = response.error_for_status()?;
    ensure!(response.status().is_success(), "存储端重定向或请求失败");
    let mut bytes = Vec::new();
    while let Some(part) = response.chunk().await? {
        ensure!(bytes.len() + part.len() <= MAX, "响应过大");
        bytes.extend_from_slice(&part);
    }
    Ok(bytes)
}
fn dav_list(bytes: &[u8]) -> Result<Vec<String>> {
    use quick_xml::{Reader, events::Event};
    let mut reader = Reader::from_reader(bytes);
    let mut href = false;
    let mut result = Vec::new();
    let mut root = false;
    loop {
        match reader.read_event()? {
            Event::Start(e) if e.local_name().as_ref() == "href" => href = true,
            Event::End(e) if e.local_name().as_ref() == "href" => href = false,
            Event::Text(t) if href => {
                let path = t.trim();
                if path.ends_with('/') && !root {
                    root = true;
                } else {
                    result.push(
                        path.trim_end_matches('/')
                            .rsplit('/')
                            .next()
                            .unwrap_or_default()
                            .to_owned(),
                    );
                }
            }
            Event::DocType(_) => bail!("不允许文档类型"),
            Event::Eof => break,
            _ => {}
        }
    }
    ensure!(root, "目录响应无效");
    Ok(result)
}

#[test]
fn dav_listing_keeps_namespaced_hrefs_and_rejects_untrusted_markup() {
    let xml = r#"<d:multistatus xmlns:d="DAV:"><d:response><d:href>/备份/</d:href></d:response>
        <d:response><d:href> /备份/objects/ab-123 </d:href></d:response></d:multistatus>"#;
    assert_eq!(dav_list(xml.as_bytes()).unwrap(), ["ab-123"]);
    assert!(dav_list(b"<!DOCTYPE list><list><href>/</href></list>").is_err());
    assert!(dav_list(b"<list><href>/</href><href>/bad\xff</href></list>").is_err());
}
