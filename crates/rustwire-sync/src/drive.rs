//! Google Drive v3 appDataFolder, never a user-controlled S3 or WebDAV URL.
//! OAuth desktop flow: external browser, ephemeral IPv4 loopback, PKCE S256.
use crate::{Backend, Profile, Target, random_id, transport::bounded};
use anyhow::{Context, Result, bail, ensure};
use base64::{Engine as _, prelude::BASE64_URL_SAFE_NO_PAD};
use reqwest::{Client, Method, Response, StatusCode};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::{
    collections::BTreeMap,
    io::{BufRead, BufReader, Read, Write},
    net::{TcpListener, TcpStream},
    sync::{
        Arc, Mutex,
        atomic::{AtomicBool, Ordering},
    },
    time::{Duration, Instant},
};
use url::Url;
use zeroize::{Zeroize, Zeroizing};

const SCOPE: &str = "https://www.googleapis.com/auth/drive.appdata";
const AUTH: &str = "https://accounts.google.com/o/oauth2/v2/auth";
const TOKEN: &str = "https://oauth2.googleapis.com/token";
const API: &str = "https://www.googleapis.com";
const DENIED: &str = "Google 授权未完成或已过期，请重新登录";
const DUPLICATE: &str = "Google Drive 存在重名的同步对象，已停止操作";
const TIMEOUT: &str = "Google 登录已取消或超时";
#[cfg(test)]
mod tests;

#[derive(Clone, Serialize, Deserialize)]
pub(crate) struct Credentials {
    #[cfg(test)]
    #[serde(skip)]
    fixture: Option<std::net::SocketAddrV4>,
    client_id: String,
    secret: String,
    refresh: String,
    // A short-lived token is shared only in memory. Never put it on disk.
    #[serde(skip)]
    access: Arc<Mutex<Option<Access>>>,
}
struct Access {
    token: Zeroizing<String>,
    until: Instant,
}
impl Drop for Credentials {
    fn drop(&mut self) {
        self.secret.zeroize();
        self.refresh.zeroize();
    }
}

#[derive(Deserialize)]
struct Grant {
    access_token: String,
    expires_in: u64,
    token_type: String,
    scope: Option<String>,
    refresh_token: Option<String>,
}
async fn exchange(client: &Client, endpoint: &str, params: &[(&str, &str)]) -> Result<Grant> {
    let response = client.post(endpoint).form(params).send().await?;
    ensure!(response.status().is_success(), DENIED);
    let bytes = Zeroizing::new(bounded(response).await?);
    let grant: Grant = serde_json::from_slice(&bytes)?;
    ensure!(
        grant.token_type.eq_ignore_ascii_case("bearer")
            && !grant.access_token.is_empty()
            && grant.expires_in > 0
            && grant
                .scope
                .as_deref()
                .is_none_or(|s| s.split_whitespace().any(|v| v == SCOPE)),
        DENIED
    );
    Ok(grant)
}
impl Grant {
    fn access(self) -> Access {
        Access {
            token: Zeroizing::new(self.access_token),
            until: Instant::now()
                + Duration::from_secs(self.expires_in.min(3600).saturating_sub(45)),
        }
    }
}

pub struct GoogleLogin {
    listener: TcpListener,
    redirect: String,
    state: String,
    verifier: Zeroizing<String>,
    client_id: String,
    secret: Zeroizing<String>,
}
impl Profile {
    pub fn google_login(&self) -> Result<GoogleLogin> {
        let saved = self.target.google.as_ref().context(DENIED)?;
        GoogleLogin::begin(saved.client_id.clone(), saved.secret.clone())
    }
    /// Refresh the existing connection, never migrate a publisher to an
    /// unrelated Google account or initialize an empty Drive on re-login.
    pub fn renew_google(&self, target: Target, stop: &AtomicBool) -> Result<()> {
        ensure!(
            self.backend() == Backend::GoogleDrive && target.backend == Backend::GoogleDrive,
            DENIED
        );
        let mut updated = self.clone();
        updated.target = target;
        let bytes = updated
            .open()?
            .get(crate::HEADER)
            .context("此 Google 账号没有原同步库")?;
        let id: String = updated.unseal("vault", &bytes)?;
        ensure!(id == self.vault, "此 Google 账号没有原同步库");
        ensure!(!stop.load(Ordering::Acquire), TIMEOUT);
        updated.save()
    }
}

fn valid_client_id(client_id: &str) -> bool {
    let stem = client_id
        .strip_suffix(".apps.googleusercontent.com")
        .unwrap_or("");
    !stem.is_empty()
        && stem.len() < 200
        && stem.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'-')
}
impl GoogleLogin {
    /// Accept only the Desktop client section. In particular, never use
    /// authorization, token or callback URLs from an imported file.
    pub fn read_client(path: &std::path::Path) -> Result<(String, String)> {
        #[derive(Deserialize)]
        struct ClientFile {
            installed: Desktop,
        }
        #[derive(Deserialize)]
        struct Desktop {
            client_id: String,
            #[serde(default)]
            client_secret: String,
        }
        crate::transport::check_file(path, false)?;
        let mut buf = Zeroizing::new(Vec::new());
        std::fs::File::open(path)?
            .take(65537)
            .read_to_end(&mut buf)?;
        ensure!(buf.len() <= 65536, "客户端文件过大");
        let file: ClientFile = serde_json::from_slice(&buf)?;
        ensure!(
            valid_client_id(&file.installed.client_id) && file.installed.client_secret.len() <= 512,
            "客户端配置无效"
        );
        Ok((file.installed.client_id, file.installed.client_secret))
    }
    pub fn begin(client_id: String, secret: String) -> Result<Self> {
        ensure!(
            valid_client_id(&client_id),
            "请填写 Google 桌面应用的 OAuth Client ID"
        );
        let listener =
            TcpListener::bind(("127.0.0.1", 0)).context("无法打开本机 Google 登录回调")?;
        listener.set_nonblocking(true)?;
        let redirect = format!("http://{}/", listener.local_addr()?);
        Ok(Self {
            listener,
            redirect,
            state: random_id()?,
            verifier: Zeroizing::new(random_id()?),
            client_id,
            secret: Zeroizing::new(secret),
        })
    }
    pub fn authorization_url(&self) -> String {
        let challenge = BASE64_URL_SAFE_NO_PAD.encode(Sha256::digest(self.verifier.as_bytes()));
        let mut url = Url::parse(AUTH).expect("fixed Google URL");
        url.query_pairs_mut().extend_pairs([
            ("client_id", self.client_id.as_str()),
            ("redirect_uri", &self.redirect),
            ("response_type", "code"),
            ("scope", SCOPE),
            ("state", &self.state),
            ("code_challenge", &challenge),
            ("code_challenge_method", "S256"),
            ("access_type", "offline"),
            ("prompt", "select_account consent"),
        ]);
        url.into()
    }
    fn callback(&self, stream: &TcpStream) -> Result<Option<String>> {
        stream.set_read_timeout(Some(Duration::from_secs(2)))?;
        let mut input = BufReader::new(stream);
        let mut headers = Vec::new();
        let start = Instant::now();
        loop {
            ensure!(
                headers.len() < 16_384 && start.elapsed() < Duration::from_secs(3),
                "回调请求过大"
            );
            let chunk = input.fill_buf()?;
            ensure!(!chunk.is_empty(), "回调未完成");
            headers.extend_from_slice(chunk);
            let n = chunk.len();
            input.consume(n);
            if headers.ends_with(b"\r\n\r\n") {
                break;
            }
        }
        let mut lines = std::str::from_utf8(&headers)?.lines();
        let path = lines
            .next()
            .and_then(|s| s.strip_prefix("GET "))
            .and_then(|s| s.strip_suffix(" HTTP/1.1"));
        let Some(query) = path.and_then(|p| p.strip_prefix("/?")) else {
            return Ok(None);
        };
        let host = self.listener.local_addr()?.to_string();
        let hosts = lines
            .filter_map(|l| l.split_once(':'))
            .filter(|(k, _)| k.eq_ignore_ascii_case("host"))
            .map(|(_, v)| v.trim())
            .collect::<Vec<_>>();
        if hosts != [host.as_str()] {
            return Ok(None);
        }
        let mut params = BTreeMap::new();
        for (key, value) in url::form_urlencoded::parse(query.as_bytes()) {
            if params.insert(key, value).is_some() {
                return Ok(None);
            }
        }
        if params.get("state").map(|v| v.as_ref()) != Some(self.state.as_str()) {
            return Ok(None);
        }
        if params.contains_key("error") {
            return Ok(Some(String::new()));
        }
        Ok(params.get("code").map(|v| v.to_string()))
    }
    fn wait(&self, stop: &AtomicBool) -> Result<Zeroizing<String>> {
        let deadline = Instant::now() + Duration::from_secs(if cfg!(test) { 10 } else { 180 });
        while !stop.load(Ordering::Acquire) && Instant::now() < deadline {
            match self.listener.accept() {
                Ok((mut stream, addr)) if addr.ip().is_loopback() => {
                    // On Windows the accepted socket can inherit the listener's
                    // nonblocking mode. Wait for the bounded browser request.
                    stream.set_nonblocking(false)?;
                    let code = self.callback(&stream).ok().flatten();
                    let (status, body) = match code.as_deref() {
                        None => ("400 Bad Request", "Invalid callback."),
                        Some("") => ("200 OK", "Authorization cancelled. Return to RustWire."),
                        _ => (
                            "200 OK",
                            "Response received. Return to RustWire to finish signing in.",
                        ),
                    };
                    let _ = stream.set_write_timeout(Some(Duration::from_secs(1)));
                    let reply = format!(
                        "HTTP/1.1 {status}\r\nContent-Type: text/plain; charset=utf-8\r\nCache-Control: no-store\r\nReferrer-Policy: no-referrer\r\nContent-Security-Policy: default-src 'none'\r\nConnection: close\r\nContent-Length: {}\r\n\r\n{body}",
                        body.len()
                    );
                    if stream.write_all(reply.as_bytes()).is_ok() {
                        // Content-Length lets the browser finish without a FIN.
                        // Closing our write half early can cause a reset on
                        // loopback transports that proxy the browser connection.
                        let _ = stream.set_read_timeout(Some(Duration::from_secs(1)));
                        let _ = stream.read(&mut [0; 1]);
                    }
                    if let Some(code) = code {
                        ensure!(!code.is_empty(), DENIED);
                        return Ok(Zeroizing::new(code));
                    }
                }
                Ok(_) => continue,
                Err(e) if e.kind() == std::io::ErrorKind::WouldBlock => {
                    std::thread::sleep(Duration::from_millis(80))
                }
                Err(e) => return Err(e.into()),
            }
        }
        bail!(TIMEOUT)
    }
    pub fn finish(self, stop: &AtomicBool) -> Result<Target> {
        let code = self.wait(stop)?;
        let rt = tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()?;
        rt.block_on(self.redeem(&code, TOKEN, stop))
    }
    async fn redeem(self, code: &str, endpoint: &str, stop: &AtomicBool) -> Result<Target> {
        ensure!(!stop.load(Ordering::Acquire), TIMEOUT);
        let client = crate::transport::http_client()?;
        let mut params = vec![
            ("grant_type", "authorization_code"),
            ("client_id", self.client_id.as_str()),
            ("code", code),
            ("redirect_uri", &self.redirect),
            ("code_verifier", self.verifier.as_str()),
        ];
        if !self.secret.is_empty() {
            params.push(("client_secret", self.secret.as_str()));
        }
        let mut grant = exchange(&client, endpoint, &params).await?;
        let refresh = grant
            .refresh_token
            .take()
            .filter(|v| !v.is_empty())
            .context(DENIED)?;
        ensure!(!stop.load(Ordering::Acquire), TIMEOUT);
        let mut target = Target::new(Backend::GoogleDrive, String::new());
        target.google = Some(Credentials {
            #[cfg(test)]
            fixture: None,
            client_id: self.client_id,
            secret: self.secret.to_string(),
            refresh,
            access: Arc::new(Mutex::new(Some(grant.access()))),
        });
        Ok(target)
    }
}

pub(crate) struct Drive {
    listed: Mutex<BTreeMap<String, String>>,
    client: Client,
    creds: Credentials,
    api: String,
    token_url: String,
}
#[derive(Deserialize)]
struct Item {
    id: String,
    name: String,
}
#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct Page {
    files: Vec<Item>,
    next_page_token: Option<String>,
    incomplete_search: Option<bool>,
}
#[derive(Deserialize)]
struct Ids {
    ids: Vec<String>,
}

fn valid_file_id(s: &str) -> bool {
    !s.is_empty()
        && s.len() <= 256
        && s.bytes()
            .all(|b| b.is_ascii_alphanumeric() || b == b'-' || b == b'_')
}
fn file_name(key: &str) -> String {
    if let Some(id) = key.strip_prefix("objects/") {
        format!("rwb-{id}")
    } else {
        format!("rwm-{key}")
    }
}

impl Drive {
    pub fn new(client: Client, creds: Credentials) -> Self {
        #[cfg(test)]
        if let Some(addr) = creds.fixture {
            assert!(addr.ip().is_loopback());
            return Self {
                listed: Default::default(),
                client,
                creds,
                api: format!("http://{addr}"),
                token_url: format!("http://{addr}/token"),
            };
        }
        Self {
            listed: Default::default(),
            client,
            creds,
            api: API.into(),
            token_url: TOKEN.into(),
        }
    }
    async fn token(&self) -> Result<Zeroizing<String>> {
        {
            let cached = self.creds.access.lock().unwrap_or_else(|p| p.into_inner());
            if let Some(a) = cached.as_ref()
                && a.until > Instant::now()
            {
                return Ok(a.token.clone());
            }
        }
        let mut fields = vec![
            ("grant_type", "refresh_token"),
            ("refresh_token", self.creds.refresh.as_str()),
            ("client_id", self.creds.client_id.as_str()),
        ];
        if !self.creds.secret.is_empty() {
            fields.push(("client_secret", self.creds.secret.as_str()));
        }
        let access = exchange(&self.client, &self.token_url, &fields)
            .await?
            .access();
        let value = access.token.clone();
        *self.creds.access.lock().unwrap_or_else(|p| p.into_inner()) = Some(access);
        Ok(value)
    }
    async fn send(&self, req: reqwest::RequestBuilder) -> Result<Response> {
        let token = self.token().await?;
        let response = req.bearer_auth(token.as_str()).send().await?;
        if response.status() == StatusCode::UNAUTHORIZED {
            *self.creds.access.lock().unwrap_or_else(|p| p.into_inner()) = None;
            bail!(DENIED);
        }
        if response.status() == StatusCode::FORBIDDEN {
            bail!("Google Drive 未启用或权限不足，请检查 API 与授权范围");
        }
        Ok(response)
    }
    fn request(&self, method: Method, suffix: &str) -> reqwest::RequestBuilder {
        self.client
            .request(method, format!("{}/drive/v3/files{suffix}", self.api))
    }
    async fn files(&self, query: &str) -> Result<BTreeMap<String, String>> {
        let mut out = BTreeMap::new();
        let mut cursor = None::<String>;
        for _ in 0..1000 {
            let mut req = self.request(Method::GET, "").query(&[
                ("spaces", "appDataFolder"),
                ("q", query),
                ("pageSize", "100"),
                ("fields", "nextPageToken,incompleteSearch,files(id,name)"),
            ]);
            if let Some(ref token) = cursor {
                req = req.query(&[("pageToken", token)]);
            }
            let page: Page = serde_json::from_slice(&bounded(self.send(req).await?).await?)?;
            ensure!(
                page.incomplete_search != Some(true),
                "Google Drive 列举不完整"
            );
            for item in page.files {
                ensure!(valid_file_id(&item.id), "Drive 文件标识无效");
                if let Some(old) = out.insert(item.name, item.id.clone()) {
                    ensure!(old == item.id, DUPLICATE);
                }
            }
            cursor = page.next_page_token;
            if cursor.is_none() {
                return Ok(out);
            }
        }
        bail!("Google Drive 文件数量超过上限")
    }
    pub async fn list(&self) -> Result<Vec<String>> {
        let files = self
            .files("name contains 'rwm-' and trashed = false")
            .await?;
        let names = files
            .keys()
            .filter_map(|n| n.strip_prefix("rwm-").map(str::to_owned))
            .collect();
        *self.listed.lock().unwrap_or_else(|p| p.into_inner()) = files;
        Ok(names)
    }
    async fn find(&self, name: &str) -> Result<Option<String>> {
        ensure!(
            name.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'-'),
            "无效的同步对象名称"
        );
        Ok(self
            .files(&format!("name = '{name}' and trashed = false"))
            .await?
            .remove(name))
    }
    async fn reserve(&self) -> Result<String> {
        let req = self
            .request(Method::GET, "/generateIds")
            .query(&[("count", "1"), ("space", "appDataFolder")]);
        let mut ids: Ids = serde_json::from_slice(&bounded(self.send(req).await?).await?)?;
        ids.ids
            .pop()
            .filter(|id| valid_file_id(id))
            .context("无法取得 Drive 文件标识")
    }
    async fn upload(&self, id: &str, name: &str, data: &[u8]) -> Result<Response> {
        // Each encrypted data block targets 4 MiB. Never send anything but
        // the opaque file name and ciphertext to the private appData space.
        ensure!(
            data.len() <= 5_000_000,
            "Google Drive 单个加密对象超过 5 MB"
        );
        let boundary = crate::random_id()?;
        let meta = serde_json::json!({"id":id,"name":name,"parents":["appDataFolder"],"mimeType":"application/octet-stream"});
        let mut body=format!("--{boundary}\r\nContent-Type: application/json; charset=UTF-8\r\n\r\n{meta}\r\n--{boundary}\r\nContent-Type: application/octet-stream\r\n\r\n").into_bytes();
        body.extend_from_slice(data);
        body.extend_from_slice(format!("\r\n--{boundary}--\r\n").as_bytes());
        let req = self
            .client
            .post(format!(
                "{}/upload/drive/v3/files?uploadType=multipart&fields=id",
                self.api
            ))
            .header(
                "Content-Type",
                format!("multipart/related; boundary={boundary}"),
            )
            .body(body);
        self.send(req).await
    }
    async fn download(&self, id: &str) -> Result<Vec<u8>> {
        bounded(
            self.send(self.request(Method::GET, &format!("/{id}?alt=media")))
                .await?,
        )
        .await
    }
    pub async fn get(&self, key: &str) -> Result<Vec<u8>> {
        // Only immutable, digest-addressed heads may reuse list results.
        // No lock across await and no cached absence for conditional creates.
        if key.starts_with("c-") {
            let id = self
                .listed
                .lock()
                .unwrap_or_else(|p| p.into_inner())
                .get(&file_name(key))
                .cloned();
            if let Some(id) = id {
                return self.download(&id).await;
            }
        }
        let id = self
            .find(&file_name(key))
            .await?
            .context("Google Drive 尚未收到这个对象")?;
        self.download(&id).await
    }
    pub async fn create(&self, key: &str, data: &[u8]) -> Result<()> {
        let name = file_name(key);
        ensure!(self.find(&name).await?.is_none(), "同名对象已经存在");
        let id = self.reserve().await?;
        // Drive names are not unique. No PATCH/overwrite is permitted.
        // An uncertain POST is retried with the *same* generated file ID.
        let response = match self.upload(&id, &name, data).await {
            Ok(r) if r.status().is_server_error() => self.upload(&id, &name, data).await?,
            Err(e)
                if e.downcast_ref::<reqwest::Error>()
                    .is_some_and(|e| e.is_timeout() || e.is_request()) =>
            {
                self.upload(&id, &name, data).await?
            }
            result => result?,
        };
        ensure!(
            response.status().is_success() || response.status() == StatusCode::CONFLICT,
            "Google Drive 创建文件失败"
        );
        Ok(())
    }
    pub async fn probe(&self) -> Result<()> {
        let id = self.reserve().await?;
        let name = format!("rwprobe-{}", random_id()?);
        let bytes = random_id()?;
        let result = self.upload(&id, &name, bytes.as_bytes()).await?;
        ensure!(result.status().is_success(), "Google Drive 写入验证失败");
        let verified = self
            .download(&id)
            .await
            .is_ok_and(|b| b == bytes.as_bytes());
        let removed = self
            .send(self.request(Method::DELETE, &format!("/{id}")))
            .await?;
        ensure!(
            removed.status().is_success() && verified,
            "Google Drive 读写或清理验证失败"
        );
        Ok(())
    }
}
