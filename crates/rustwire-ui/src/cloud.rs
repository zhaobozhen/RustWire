//! Per-library sync belongs to the signed-in desktop user, never the collector.
mod export;
#[cfg(feature = "ui-qa")]
mod qa;
mod view;
use crate::{
    library::Batch,
    monitor::Origin,
    state::{Desktop, Page},
};
use gpui::{prelude::*, *};
use gpui_component::input::InputState;
#[cfg(feature = "ui-qa")]
pub(crate) use qa::exercise;
use rustwire_sync::{Backend, GoogleLogin, Jurisdiction, Preset, Profile, Replica, Target};
use std::{
    sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
    },
    time::Duration,
};

const LOCATION: usize = 0;
const NAME: usize = 1;
const USER: usize = 2;
const PASS: usize = 3;
const BUCKET: usize = 4;
const REGION: usize = 5;
const PREFIX: usize = 6;
const TOKEN: usize = 7;
const CODE: usize = 8;
const CLIENT: usize = 9;
const CLIENT_SECRET: usize = 10;
const GOOGLE_CLIENT_ID: &str = match option_env!("RUSTWIRE_GOOGLE_CLIENT_ID") {
    Some(id) => id,
    None => "",
};

pub struct Cloud {
    pub open: bool,
    pub menu: bool,
    profile: Option<Profile>,
    devices: Vec<Replica>,
    fields: Vec<Entity<InputState>>,
    preset: Preset,
    jurisdiction: Jurisdiction,
    google: Option<Target>,
    authorizing: bool,
    temporary: bool,
    virtual_host: bool,
    create: bool,
    confirm: Option<Action>,
    generated: Option<String>,
    stop: Arc<AtomicBool>,
    busy: bool,
    message: String,
    failed: bool,
    updated: i64,
    menu_scroll: ScrollHandle,
    scroll: ScrollHandle,
}
#[derive(Clone, Copy, PartialEq, Eq)]
enum Action {
    Connect,
    Publish,
    Rename,
    Pause,
    Sync,
    Disconnect,
    Erase,
    Restore,
    Hide(usize),
    Reveal,
}

impl Cloud {
    pub fn new(w: &mut Window, cx: &mut Context<Desktop>) -> Self {
        let fields = [
            "填写专用位置",
            "设备别名",
            "仅用于当前存储",
            "输入凭据",
            "Bucket",
            "Region",
            "可选，例如 rustwire/",
            "可选的会话令牌",
            "粘贴 64 位恢复密钥",
            "桌面应用的 Client ID（以 .apps.googleusercontent.com 结尾）",
            "Google 桌面应用的 Client Secret",
        ]
        .into_iter()
        .enumerate()
        .map(|(i, text)| {
            cx.new(|cx| {
                InputState::new(w, cx)
                    .placeholder(text)
                    .masked(matches!(i, PASS | TOKEN | CODE | CLIENT_SECRET))
            })
        })
        .collect();
        Self {
            open: false,
            menu: false,
            profile: None,
            devices: vec![],
            fields,
            preset: Preset::Folder,
            jurisdiction: Jurisdiction::Default,
            google: None,
            authorizing: false,
            temporary: false,
            virtual_host: false,
            create: false,
            confirm: None,
            generated: None,
            stop: Arc::default(),
            busy: false,
            message: String::new(),
            failed: false,
            updated: 0,
            menu_scroll: ScrollHandle::default(),
            scroll: ScrollHandle::default(),
        }
    }
    fn value(&self, i: usize, cx: &App) -> String {
        self.fields[i].read(cx).value().to_string()
    }
    fn set(&self, i: usize, value: &str, w: &mut Window, cx: &mut Context<Desktop>) {
        self.fields[i].update(cx, |state, cx| state.set_value(value.to_owned(), w, cx));
    }
    fn config(&self, cx: &App) -> Result<Target, &'static str> {
        let backend = self.preset.backend();
        if backend == Backend::GoogleDrive {
            return self.preset.configure(
                self.google.clone().ok_or("请先使用 Google 账号登录")?,
                self.jurisdiction,
            );
        }
        let mut target = Target::new(backend, self.value(LOCATION, cx).trim().into());
        if backend != Backend::Folder {
            target.user = self.value(USER, cx).trim().into();
            target.password = self.value(PASS, cx);
        }
        if backend == Backend::S3 {
            target.bucket = self.value(BUCKET, cx).trim().into();
            target.region = self.value(REGION, cx).trim().into();
            target.prefix = self.value(PREFIX, cx).trim_matches('/').into();
            if self.temporary || self.preset == Preset::S3 {
                target.token = self.value(TOKEN, cx);
            }
            target.virtual_host = self.virtual_host;
        }
        self.preset.configure(target, self.jurisdiction)
    }
    pub fn connected(&self) -> bool {
        self.profile.is_some()
    }
    pub fn leave_setup(&mut self) {
        if self.authorizing || (self.preset == Preset::GoogleDrive && !self.connected()) {
            self.stop.store(true, Ordering::Release);
            self.google = None;
            self.message.clear();
        }
    }
    pub fn publishing(&self) -> bool {
        self.profile.as_ref().is_some_and(Profile::publishing)
    }
}
impl Desktop {
    fn select_preset(&mut self, preset: Preset, w: &mut Window, cx: &mut Context<Self>) {
        if self.cloud.busy || self.cloud.connected() || self.cloud.preset == preset {
            return;
        }
        // New input entities also drop old edit/undo histories. A credential
        // entered for a preset must not be offered to a custom endpoint.
        let name = self.cloud.value(NAME, cx);
        let create = self.cloud.create;
        let mut form = Cloud::new(w, cx);
        form.open = true;
        form.create = create;
        form.preset = preset;
        let hint = match preset {
            Preset::CloudflareR2 => "Cloudflare Account ID · 32 位十六进制",
            Preset::S3 => "https://s3.example.com",
            Preset::WebDav => "https://example.com/dav/rustwire/",
            _ => "填写专用位置",
        };
        form.fields[LOCATION].update(cx, |field, cx| field.set_placeholder(hint, w, cx));
        form.set(NAME, &name, w, cx);
        if preset == Preset::AmazonS3 {
            form.set(REGION, "us-east-1", w, cx);
        }
        self.cloud = form;
        cx.notify();
    }
    fn google_login(&mut self, w: &Window, cx: &mut Context<Self>) {
        let c = &mut self.cloud;
        if c.busy || c.profile.as_ref().map_or(c.preset, Profile::preset) != Preset::GoogleDrive {
            return;
        }
        if cfg!(feature = "ui-qa") && std::env::var_os("RUSTWIRE_QA_DIR").is_some() {
            return;
        }
        let (id, secret) = if GOOGLE_CLIENT_ID.trim().is_empty() {
            (c.value(CLIENT, cx), c.value(CLIENT_SECRET, cx))
        } else {
            (
                GOOGLE_CLIENT_ID.to_owned(),
                option_env!("RUSTWIRE_GOOGLE_CLIENT_SECRET")
                    .unwrap_or_default()
                    .to_owned(),
            )
        };
        let renewal = c.profile.clone();
        let existing = renewal.clone();
        c.busy = true;
        c.authorizing = true;
        c.failed = false;
        c.google = None;
        c.stop = Arc::default();
        let stop = c.stop.clone();
        c.message = "请在系统浏览器中完成 Google 授权，3 分钟内有效。".into();
        let begin = cx.background_spawn(async move {
            if let Some(p) = existing {
                return p.google_login();
            }
            GoogleLogin::begin(id.trim().to_owned(), secret.trim().to_owned())
        });
        cx.spawn_in(w, async move |this, cx| {
            let result = match begin.await {
                Ok(login) => {
                    let opened = this
                        .update_in(cx, |s, _, app| {
                            if !s.cloud.open || stop.load(Ordering::Acquire) {
                                return false;
                            }
                            app.open_url(&login.authorization_url());
                            true
                        })
                        .unwrap_or(false);
                    if opened {
                        cx.background_spawn(async move {
                            let target = login.finish(&stop)?;
                            if let Some(p) = renewal {
                                p.renew_google(target, &stop)?;
                                Ok(None)
                            } else {
                                Ok(Some(target))
                            }
                        })
                        .await
                    } else {
                        Err(anyhow::anyhow!("Google 登录已取消或超时"))
                    }
                }
                Err(error) => Err(error),
            };
            let _ = this.update_in(cx, |s, w, cx| {
                let c = &mut s.cloud;
                c.busy = false;
                c.authorizing = false;
                if c.stop.load(Ordering::Acquire) || !c.open {
                    c.message = "Google 登录已取消".into();
                } else {
                    match result {
                        Ok(None) => {
                            s.cloud_task(Action::Restore, w, cx);
                            return;
                        }
                        Ok(Some(target)) => {
                            c.google = Some(target);
                            c.message = "Google 已授权 · 验证同步库后才会保存登录凭据".into();
                        }
                        Err(e) => {
                            c.failed = true;
                            c.message = public_error(&e).into();
                        }
                    }
                }
                cx.notify();
            });
        })
        .detach();
        cx.notify();
    }
    pub(crate) fn viewing_replica(&self) -> bool {
        self.current
            .as_ref()
            .is_some_and(|b| matches!(b.origin, Origin::Replica(_)))
    }
    pub(crate) fn return_local(&mut self, w: &mut Window, cx: &mut Context<Self>) {
        self.cloud.menu = false;
        if !self.viewing_replica() {
            return;
        }
        let archive = self.library.batches.iter().find(|b| !b.withdrawn).cloned();
        #[cfg(windows)]
        let local = self.local_batch().or(archive);
        #[cfg(target_os = "macos")]
        let local = self.preferred_history(archive, true);
        if let Some(b) = local {
            self.activate(b, w, cx);
        } else {
            self.leave_replica_without_history();
        }
    }
    fn show_replica(&mut self, r: Replica, w: &mut Window, cx: &mut Context<Self>) {
        if self.cloud.busy || self.transfer.working() {
            return;
        }
        let bounds = r.bounds();
        let (a, z) = self.range();
        let range = if a < z && a >= bounds.0 && z <= bounds.1 {
            (a, z)
        } else {
            ((bounds.1 - 300).max(bounds.0), bounds.1)
        };
        let filter = rustwire_core::Filter {
            start: range.0,
            end: range.1,
            width: 64,
            ..Default::default()
        };
        let shifted = (a, z) != range && self.current.is_some();
        let page = self.page;
        let was_hosts = self.filter.hosts;
        self.cloud.busy = true;
        self.cloud.menu = false;
        let stop = Arc::new(AtomicBool::new(false));
        self.cloud.stop = stop.clone();
        let job = cx.background_spawn(async move {
            let ready = r.prepare(&filter, &stop).ok();
            let old = ready.as_ref().is_some_and(|v| v.version() != r.version());
            (ready, old)
        });
        cx.spawn_in(w, async move |this, cx| {
            let (ready, old) = job.await;
            let _ = this.update_in(cx, |s, w, cx| {
                s.cloud.busy = false;
                if s.page != page || s.cloud.stop.load(Ordering::Acquire) {
                    cx.notify();
                    return;
                }
                let Some(r) = ready else {
                    s.toast("所选历史尚未下载或校验失败，保留当前视图", cx);
                    cx.notify();
                    return;
                };
                let bounds = r.bounds();
                let batch = Batch {
                    key: format!("replica-{}-{}", r.version(), r.channel()),
                    size: r.bytes(),
                    bounds,
                    origin: Origin::Replica(r),
                    withdrawn: false,
                };
                s.cloud.open = false;
                s.page = if matches!(page, Page::Hosts | Page::Apps) {
                    page
                } else {
                    Page::History
                };
                s.activate(batch, w, cx);
                s.filter.hosts = page == Page::Hosts || (page == Page::History && was_hosts);
                s.monitor.follow = false;
                s.span(range, true, cx);
                if old {
                    s.toast("新版本尚未就绪，正在查看上个完整缓存版本", cx);
                } else if shifted {
                    s.toast("原区间超出设备记录，已定位到最后 5 分钟", cx);
                }
                s.focus.focus(w, cx);
                cx.notify()
            });
        })
        .detach();
        cx.notify();
    }
    pub(crate) fn load_cloud(&mut self, w: &Window, cx: &mut Context<Self>) {
        // No application credentials or automatic transport in screenshot tests.
        if cfg!(feature = "ui-qa") && std::env::var_os("RUSTWIRE_QA_DIR").is_some() {
            return;
        }
        self.cloud_task(Action::Restore, w, cx);
        cx.spawn_in(w, async move |this, cx| {
            loop {
                cx.background_executor()
                    .timer(Duration::from_secs(900))
                    .await;
                if this
                    .update_in(cx, |s, w, cx| {
                        if s.cloud.profile.as_ref().is_some_and(|p| !p.paused)
                            && !s.cloud.busy
                            && !s.loading
                            && !s.transfer.working()
                        {
                            s.cloud_task(Action::Sync, w, cx)
                        }
                    })
                    .is_err()
                {
                    break;
                }
            }
        })
        .detach();
    }

    fn cloud_task(&mut self, action: Action, w: &Window, cx: &mut Context<Self>) {
        if self.cloud.busy || self.loading || self.transfer.working() {
            return;
        }
        let root = self.library.root.clone();
        if root.as_os_str().is_empty() {
            return;
        }
        let name = self.cloud.value(NAME, cx);
        let name = if name.trim().is_empty() {
            "设备 1".to_string()
        } else {
            name
        };
        let setup = if action == Action::Connect {
            match self.cloud.config(cx) {
                Ok(target) => Some((target, self.cloud.value(CODE, cx), self.cloud.create)),
                Err(message) => {
                    self.cloud.message = message.into();
                    self.cloud.failed = true;
                    cx.notify();
                    return;
                }
            }
        } else {
            None
        };
        if let Some((_, code, true)) = &setup
            && self.cloud.generated.as_ref() != Some(code)
        {
            self.cloud.failed = true;
            self.cloud.message = "请先生成密钥，另存后粘贴相同密钥进行确认".into();
            cx.notify();
            return;
        }
        let mut current = self.cloud.profile.clone();
        let require_native = self.monitor.available || self.local_batch().is_some();
        self.cloud.confirm = None;
        self.cloud.busy = true;
        self.cloud.failed = false;
        self.cloud.message = if action == Action::Sync {
            "正在核对设备与历史分块…"
        } else {
            "正在处理…"
        }
        .into();
        self.cloud.stop = Arc::default();
        let stop = self.cloud.stop.clone();
        if action == Action::Sync
            && let Some(p) = &current
        {
            p.remaining.store(0, Ordering::Release);
            let remaining = p.remaining.clone();
            let guard = stop.clone();
            cx.spawn(async move |this, cx| {
                loop {
                    cx.background_executor()
                        .timer(Duration::from_millis(500))
                        .await;
                    if !this
                        .update(cx, |s, cx| {
                            if !s.cloud.busy || !Arc::ptr_eq(&guard, &s.cloud.stop) {
                                return false;
                            }
                            let n = remaining.load(Ordering::Acquire);
                            if n > 0 {
                                s.cloud.message = format!("正在发布 · 剩余 {n} 个时间段");
                                cx.notify();
                            }
                            true
                        })
                        .unwrap_or(false)
                    {
                        break;
                    }
                }
            })
            .detach();
        }
        if let Some(p) = &mut current {
            match action {
                Action::Hide(i) => {
                    if let Some(r) = self.cloud.devices.get(i) {
                        p.hidden.push(r.device().to_owned());
                    }
                }
                Action::Reveal => p.hidden.clear(),
                _ => {}
            }
        }
        let work = cx.background_spawn(async move {
            let out = run(
                action,
                &root,
                &mut current,
                setup,
                &name,
                require_native,
                &stop,
            );
            match out {
                Ok(devices) => Ok((current, devices)),
                Err(err) => Err(public_error(&err)),
            }
        });
        cx.spawn_in(w, async move |this, cx| {
            let result = work.await;
            let _ = this.update_in(cx, move |s, w, cx| {
                let c = &mut s.cloud;
                c.busy = false;
                match result {
                    Ok((profile, devices)) => {
                        let start = (action != Action::Restore || !c.stop.load(Ordering::Acquire))
                            && profile.as_ref().is_some_and(|p| !p.paused)
                            && matches!(
                                action,
                                Action::Restore
                                    | Action::Connect
                                    | Action::Pause
                                    | Action::Publish
                                    | Action::Rename
                            );
                        if let Some(old) = &c.profile
                            && (profile.is_none() || profile.as_ref().is_some_and(|v| v.paused))
                        {
                            old.disabled.store(true, Ordering::Release);
                        }
                        c.devices = devices;
                        c.profile = profile;
                        c.generated = None;
                        c.google = None;
                        if !matches!(action, Action::Sync) {
                            for index in [PASS, CODE, TOKEN, CLIENT_SECRET] {
                                c.set(index, "", w, cx);
                            }
                            if let Some(p) = &c.profile {
                                c.set(NAME, &p.name, w, cx);
                            }
                        }
                        c.updated = c.profile.as_ref().map_or(0, |p| p.last_sync);
                        c.message = match &c.profile {
                            None if action == Action::Restore => "",
                            None => "已断开，云端历史未删除",
                            Some(p) if p.paused => "已暂停 · 可查看已缓存历史",
                            Some(p) if !p.publishing() => "设备目录已刷新 · 本机历史未发布",
                            Some(p) if p.backend() == Backend::Folder => {
                                "已写入同步文件夹 · 云端进度请查看网盘客户端"
                            }
                            _ => "存储端已确认 · 不代表其他设备已下载",
                        }
                        .into();
                        if start {
                            s.cloud_task(Action::Sync, w, cx);
                        }
                    }
                    Err(message) => {
                        c.failed = true;
                        c.message = message.to_string();
                    }
                }
                cx.notify();
            });
        })
        .detach();
        cx.notify();
    }
}

// Transport, SQLite and OS errors may contain a host, path, or account.
// Present only known messages; never pass provider errors to a log or toast.
fn public_error(err: &anyhow::Error) -> &'static str {
    let msg = err.to_string();
    for safe in [
        "请填写 Google 桌面应用的 OAuth Client ID",
        "无法打开本机 Google 登录回调",
        "Google 登录已取消或超时",
        "此 Google 账号没有原同步库",
        "Google 授权未完成或已过期，请重新登录",
        "Google Drive 存在重名的同步对象，已停止操作",
        "Google Drive 未启用或权限不足，请检查 API 与授权范围",
        "Google Drive 单个加密对象超过 5 MB",
        "Google Drive 读写或清理验证失败",
        "Google Drive 列举不完整",
        "需填写不含凭据的 HTTPS 地址",
        "缺少凭据",
        "S3 地址、区域、桶或前缀无效",
        "请选择空的专用目录",
        "恢复密钥应为 64 位小写十六进制",
        "未找到同步库",
        "恢复密钥错误或密文损坏",
        "请先更新后台服务再发布历史",
        "本机服务未连接，不能只发布导入部分",
        "同步目录不能与历史库或缓存重叠",
        "设备名称无效",
        "部分导入不可读，本次没有发布",
        "同一设备存在分叉，已暂停发布",
        "发布尚未同步完整，等待重试",
        "存储端不支持安全的条件创建，只能查看",
        "另一个窗口正在同步",
        "同步已暂停",
        "操作已取消",
        "原历史来源缺失，已保留上次同步",
        "本机历史已修订，等待下次同步",
        "本机服务读取失败，已保留上次同步",
        "拒绝重解析点，请使用完整下载的本地文件",
        "系统凭据不可用",
        "本机历史暂不可读",
        "同步授权已改变，请重新打开应用",
        "此历史库已经连接，请重新打开应用",
    ] {
        if msg == safe {
            return safe;
        }
    }
    "未完成 · 请检查网络、目录权限、凭据和可用空间，原有历史未覆盖"
}

// The UI and the worker race for a single boundary. Once claimed,
// the durable operation cannot be reported as cancelled.
fn begin_commit(stop: &AtomicBool) -> anyhow::Result<()> {
    anyhow::ensure!(
        stop.compare_exchange(false, true, Ordering::AcqRel, Ordering::Acquire)
            .is_ok(),
        "操作已取消"
    );
    Ok(())
}

fn run(
    action: Action,
    root: &std::path::Path,
    profile: &mut Option<Profile>,
    setup: Option<(Target, String, bool)>,
    name: &str,
    native: bool,
    stop: &Arc<AtomicBool>,
) -> anyhow::Result<Vec<Replica>> {
    if action == Action::Restore {
        *profile = rustwire_sync::load(root)?;
    }
    if let Some((cfg, code, create)) = setup {
        let mut p = Profile::connect(root, cfg, name, &code, create)?;
        begin_commit(stop)?;
        p.save()?;
        let devices = p.cached()?;
        *profile = Some(p);
        return Ok(devices);
    }
    let Some(p) = profile else { return Ok(vec![]) };
    match action {
        Action::Disconnect | Action::Erase => {
            begin_commit(stop)?;
            p.disconnect(action == Action::Erase)?;
            *profile = None;
            return Ok(vec![]);
        }
        Action::Sync => {
            let result = p.sync(stop, |writer| export::publish(root, native, writer, stop))?;
            p.last_sync = rustwire_core::now();
            return Ok(result);
        }
        Action::Publish => p.set_publishing(!p.publishing())?,
        Action::Pause => {
            p.paused = !p.paused;
            p.disabled = Arc::new(AtomicBool::new(p.paused));
        }
        Action::Rename => p.rename(name)?,
        _ => return p.cached(),
    }
    begin_commit(stop)?;
    p.save()?;
    p.cached()
}

#[cfg(test)]
mod tests {
    use super::{AtomicBool, Ordering, begin_commit};
    #[test]
    fn cancellation_wins_before_persistence() {
        let stop = AtomicBool::new(true);
        assert!(begin_commit(&stop).is_err());
        let stop = AtomicBool::new(false);
        assert!(begin_commit(&stop).is_ok());
        assert!(stop.swap(true, Ordering::AcqRel));
    }
}
