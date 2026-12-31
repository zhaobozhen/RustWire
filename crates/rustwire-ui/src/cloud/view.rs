use super::*;
use crate::{
    format::{amount, date, stamp},
    skin::*,
};
use gpui_component::{Sizable, input::Input};
use gpui_kit_assets::IconName as I;

fn destination(preset: Preset) -> &'static str {
    match preset {
        Preset::Folder => choose("同步文件夹", "Sync folder"),
        Preset::WebDav => "WebDAV",
        Preset::S3 => choose("自定义 S3", "Custom S3"),
        Preset::CloudflareR2 => "Cloudflare R2",
        Preset::GoogleDrive => "Google Drive",
        Preset::AmazonS3 => "Amazon S3",
    }
}

fn artwork(preset: Preset, p: Skin) -> AnyElement {
    if preset == Preset::AmazonS3 {
        static AWS: [std::sync::OnceLock<Arc<Image>>; 2] =
            [const { std::sync::OnceLock::new() }; 2];
        let image = AWS[usize::from(p.dark)].get_or_init(|| {
            let svg = pictogram_icons_lobe::aws::color
                .to_string()
                .replace("currentColor", if p.dark { "#f2f2f2" } else { "#232f3e" });
            Arc::new(Image::from_bytes(ImageFormat::Svg, svg.into_bytes()))
        });
        return img(image.clone()).size(px(22.)).into_any_element();
    }
    let (brand, glyph) = match preset {
        Preset::CloudflareR2 => ("cloudflare.com", I::Cloud),
        Preset::GoogleDrive => ("drive.google.com", I::Cloud),
        Preset::Folder => ("", I::FolderOpen),
        Preset::WebDav => ("", I::Globe),
        _ => ("", I::HardDrive),
    };
    if let Some(service) = crate::services::lookup(brand) {
        img(service.icon(p.dark)).size(px(19.)).into_any_element()
    } else {
        icon(glyph, 16.).text_color(p.muted).into_any_element()
    }
}
fn caption(r: &Replica) -> String {
    match r.channel() {
        2 => {
            if crate::strings::english() {
                format!("{} · Loopback", r.name())
            } else {
                format!("{} · 回环", r.name())
            }
        }
        3 => {
            if crate::strings::english() {
                format!("{} · Unknown peer", r.name())
            } else {
                format!("{} · 远端未知", r.name())
            }
        }
        _ => r.name().into(),
    }
}
fn card(p: Skin) -> ContinuousBox {
    p.panel()
        .flex()
        .flex_col()
        .p(px(16.))
        .gap(px(12.))
        .flex_shrink_0()
}
fn bold(text: impl Into<SharedString>) -> Div {
    div().font_weight(FontWeight::SEMIBOLD).child(text.into())
}
impl Desktop {
    pub(crate) fn open_cloud(&mut self, w: &mut Window, cx: &mut Context<Self>) {
        if self.transfer.working() {
            return;
        }
        self.change_page(Page::Settings, w, cx);
        self.cloud.menu = false;
        self.cloud.open = true;
        self.cloud.confirm = None;
        self.cloud.scroll.set_offset(Point::default());
        cx.notify();
    }
    pub(crate) fn device_switch(&self, p: Skin, cx: &mut Context<Self>) -> impl IntoElement {
        let remote = self.current.as_ref().and_then(|b| {
            if let Origin::Replica(r) = &b.origin {
                Some(r)
            } else {
                None
            }
        });
        let tip = remote
            .map(|r| {
                if crate::strings::english() {
                    format!(
                        "{} · Read-only · History through {}",
                        caption(r),
                        stamp(r.bounds().1)
                    )
                } else {
                    format!("{} · 只读 · 历史截至 {}", caption(r), stamp(r.bounds().1))
                }
            })
            .unwrap_or_else(|| choose("切换历史设备", "Switch device").into());
        row()
            .id("history-device")
            .gap(px(6.))
            .h_full()
            .px(px(6.))
            .cursor_pointer()
            .hover(move |s| s.bg(p.hover))
            .tab_index(0)
            .focus_visible(move |s| s.bg(p.soft))
            .child(dot(if self.cloud.failed {
                p.warning
            } else if self.cloud.busy {
                p.accent
            } else if self.cloud.profile.as_ref().is_some_and(|v| v.paused) {
                p.muted
            } else {
                p.teal
            }))
            .child(div().max_w(px(160.)).truncate().child(remote.map_or_else(
                || choose("本机", "This device").to_string(),
                |r| {
                    if crate::strings::english() {
                        format!("{} · Read-only", caption(r))
                    } else {
                        format!("{} · 只读", caption(r))
                    }
                },
            )))
            .child(icon(I::ChevronDown, 13.))
            .tooltip(move |w, cx| LabelTip::new(tip.clone()).build(w, cx))
            .on_click(cx.listener(|s, _, _, cx| {
                s.cloud.menu = !s.cloud.menu;
                cx.notify()
            }))
    }
    pub(crate) fn device_menu(&self, p: Skin, cx: &mut Context<Self>) -> impl IntoElement {
        let count = self.remote_devices().count();
        let panel = card(p)
            .w(px(330.))
            .bg(p.raised)
            .child(bold(choose("查看设备历史", "Device history")))
            .child(
                p.button("history-local", !self.viewing_replica())
                    .justify_start()
                    .child(icon(I::HardDrive, 15.))
                    .child(choose("本机", "This device"))
                    .on_click(cx.listener(|s, _, w, cx| {
                        s.cloud.menu = false;
                        s.return_local(w, cx);
                        if s.current.is_some() {
                            s.change_page(Page::History, w, cx);
                        }
                        cx.notify();
                    })),
            )
            .when(count > 0, |el| {
                el.child(
                    p.scroll_column(
                        &self.cloud.menu_scroll,
                        self.device_rows(p, cx).id("device-list"),
                    )
                    .h(px((count.min(4) * 55) as f32)),
                )
            })
            .when(count == 0, |el| {
                el.child(label(
                    choose(
                        "还没有其他设备发布历史",
                        "No other devices have published history",
                    ),
                    p.muted,
                ))
            })
            .child(p.line())
            .child(
                p.button("manage-cloud", false)
                    .child(choose("管理历史同步", "Manage sync"))
                    .on_click(cx.listener(|s, _, w, cx| s.open_cloud(w, cx))),
            );
        div()
            .absolute()
            .inset_0()
            .occlude()
            .id("device-cover")
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(|s, _, _, cx| {
                    s.cloud.menu = false;
                    cx.notify()
                }),
            )
            .child(
                div()
                    .absolute()
                    .right(px(14.))
                    .bottom(px(31.))
                    .occlude()
                    .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
                    .child(panel),
            )
    }
    fn remote_devices(&self) -> impl Iterator<Item = &Replica> {
        self.cloud.devices.iter().filter(|r| {
            self.cloud.profile.as_ref().is_some_and(|p| {
                p.device() != r.device() && !p.hidden.iter().any(|id| id == r.device())
            })
        })
    }
    fn device_rows(&self, p: Skin, cx: &mut Context<Self>) -> Div {
        let mut list = col().gap(px(3.));
        for (i, replica) in self.remote_devices().enumerate() {
            let r = replica.clone();
            let (a, z) = r.bounds();
            let active=self.current.as_ref().is_some_and(|b|matches!(&b.origin,Origin::Replica(old) if old.version()==r.version() && old.channel()==r.channel()));
            let device = self
                .cloud
                .devices
                .iter()
                .position(|item| item.device() == r.device())
                .unwrap();
            let button = row()
                .id(("remote-history", i))
                .h(px(52.))
                .min_w_0()
                .flex_1()
                .px(px(10.))
                .gap(px(8.))
                .when(active, |el| el.bg(p.soft))
                .cursor_pointer()
                .hover(move |s| s.bg(p.hover))
                .tab_index(0)
                .focus_visible(move |s| s.bg(p.soft))
                .child(icon(I::Monitor, 17.).text_color(p.accent))
                .child(
                    col()
                        .min_w_0()
                        .flex_1()
                        .child(bold(format!("{}  ·  {}", caption(&r), &r.device()[..6])).truncate())
                        .child(
                            label(
                                format!(
                                    "{} – {}{}",
                                    date(a),
                                    stamp(z),
                                    if r.complete() {
                                        ""
                                    } else {
                                        choose(" · 补齐中", " · Backfilling")
                                    }
                                ),
                                p.muted,
                            )
                            .truncate(),
                        ),
                )
                .child(icon(I::ChevronRight, 14.).text_color(p.muted))
                .on_click(cx.listener(move |s, _, w, cx| s.show_replica(r.clone(), w, cx)));
            list = list.child(row().flex_shrink_0().child(button).when(
                self.cloud.open && !self.cloud.menu && !self.cloud.busy,
                |line| {
                    line.child(
                        p.button(("hide-device", i), false)
                            .child(choose("隐藏", "Hide"))
                            .on_click(cx.listener(move |s, _, w, cx| {
                                s.cloud_task(Action::Hide(device), w, cx)
                            })),
                    )
                },
            ));
        }
        list
    }

    fn cloud_field(&self, p: Skin, i: usize, title: &'static str, cx: &App) -> Div {
        let field = &self.cloud.fields[i];
        row()
            .gap(px(10.))
            .child(label(title, p.muted).w(px(118.)).flex_shrink_0())
            .child(
                p.field(field, Input::new(field).small(), cx)
                    .flex_1()
                    .min_w_0(),
            )
    }
    fn folder_picker(&mut self, w: &mut Window, cx: &mut Context<Self>) {
        let dialog = cx.prompt_for_paths(PathPromptOptions {
            files: false,
            directories: true,
            multiple: false,
            prompt: Some(choose("选择同步专用目录", "Choose a dedicated sync folder").into()),
        });
        cx.spawn_in(w, async move |this, cx| {
            if let Ok(Ok(Some(paths))) = dialog.await
                && let Some(path) = paths.first().and_then(|p| p.to_str())
            {
                let _ = this.update_in(cx, |s, w, cx| s.cloud.set(LOCATION, path, w, cx));
            }
        })
        .detach();
    }
    fn import_google_client(&self, w: &Window, cx: &mut Context<Self>) {
        let prompt = cx.prompt_for_paths(PathPromptOptions {
            files: true,
            directories: false,
            multiple: false,
            prompt: Some(
                choose(
                    "选择 Google 桌面应用客户端 JSON",
                    "Choose Google desktop client JSON",
                )
                .into(),
            ),
        });
        cx.spawn_in(w, async move |this, cx| {
            let Ok(Ok(Some(paths))) = prompt.await else {
                return;
            };
            let Some(path) = paths.into_iter().next() else {
                return;
            };
            let result = cx
                .background_spawn(async move { GoogleLogin::read_client(&path) })
                .await;
            let _ = this.update_in(cx, |s, w, cx| {
                let c = &mut s.cloud;
                if !c.open || c.busy || c.connected() || c.preset != Preset::GoogleDrive {
                    return;
                }
                match result {
                    Ok((id, secret)) => {
                        c.set(CLIENT, &id, w, cx);
                        c.set(CLIENT_SECRET, &secret, w, cx);
                        c.failed = false;
                        c.message = choose(
                            "已读取桌面客户端，请使用 Google 账号登录",
                            "Client loaded. Sign in with Google.",
                        )
                        .into();
                    }
                    Err(_) => {
                        c.failed = true;
                        c.message = choose(
                            "无法读取配置，请选择 Google Cloud 下载的桌面应用客户端 JSON",
                            "Choose a desktop client JSON file from Google Cloud.",
                        )
                        .into();
                    }
                }
                cx.notify();
            });
        })
        .detach();
    }
    fn onboarding(&self, p: Skin, cx: &mut Context<Self>) -> ContinuousBox {
        let c = &self.cloud;
        let mut modes = row().gap(px(4.));
        for (index, title) in [
            choose("连接已有库", "Join vault"),
            choose("新建同步库", "Create vault"),
        ]
        .into_iter()
        .enumerate()
        {
            modes = modes.child(
                p.button(("cloud-mode", index), c.create == (index == 1))
                    .child(title)
                    .on_click(cx.listener(move |s, _, w, cx| {
                        if s.cloud.busy || s.cloud.create == (index == 1) {
                            return;
                        }
                        s.cloud.create = index == 1;
                        s.cloud.confirm = None;
                        s.cloud.generated = None;
                        s.cloud.set(CODE, "", w, cx);
                        cx.notify()
                    })),
            );
        }
        let mut targets = col().gap(px(6.));
        for group in [
            [Preset::CloudflareR2, Preset::GoogleDrive, Preset::AmazonS3],
            [Preset::Folder, Preset::WebDav, Preset::S3],
        ] {
            let mut line = row().gap(px(8.));
            for preset in group {
                let active = c.preset == preset;
                line = line.child(
                    p.button(destination(preset), active)
                        .flex_1()
                        .min_w_0()
                        .h(px(38.))
                        .gap(px(8.))
                        .border_color(if active {
                            p.accent.opacity(0.6)
                        } else {
                            p.stroke
                        })
                        .child(artwork(preset, p))
                        .child(destination(preset))
                        .on_click(cx.listener(move |s, _, w, cx| s.select_preset(preset, w, cx))),
                );
            }
            targets = targets.child(line);
        }
        let mut panel = card(p).child(modes).child(targets).child(p.line());
        match c.preset {
            Preset::Folder => {
                panel = panel
                    .child(
                        row()
                            .gap(px(8.))
                            .child(self.cloud_field(p, LOCATION, choose("同步目录","Folder"), cx).flex_1())
                            .child(
                                p.secondary("cloud-folder")
                                    .child(choose("浏览…","Browse…"))
                                    .on_click(cx.listener(|s, _, w, cx| s.folder_picker(w, cx))),
                            ),
                    )
                    .child(
                        label(
                            choose("选择已下载的专用文件夹。不要选择本机历史目录或其上级目录。","Choose a fully downloaded folder outside the local library and its parents."),
                            p.muted,
                        )
                        .whitespace_normal(),
                    );
            }
            Preset::GoogleDrive => {
                panel=panel.child(div().text_color(p.muted).child(choose("仅使用 Google Drive 中 RustWire 的隐藏应用数据。其他设备请使用同一 Google 账号和同一 OAuth 项目。","Uses only RustWire’s hidden Drive data. Use the same Google account and OAuth project on other devices.")));
                if GOOGLE_CLIENT_ID.trim().is_empty() && c.google.is_none() {
                    panel=panel.child(row().gap(px(10.)).child(div().flex_1().text_color(p.muted).child(choose("首次使用需配置 Google 桌面应用客户端，可导入 JSON 或手动填写。","Set up a Google desktop client first. Import JSON or enter the details.")))
                        .child(p.secondary("google-client-json").child(icon(I::FolderOpen,15.)).child(choose("导入客户端 JSON","Import client JSON")).on_click(cx.listener(|s,_,w,cx|s.import_google_client(w,cx)))))
                        .child(self.cloud_field(p,CLIENT,"Client ID",cx))
                        .child(self.cloud_field(p,CLIENT_SECRET,"Client Secret",cx));
                }
                if !c.busy {
                    panel = panel.child(
                        row()
                            .gap(px(10.))
                            .child(
                                p.secondary("google-login")
                                    .gap(px(8.))
                                    .child(
                                        img(crate::services::lookup("google.com")
                                            .unwrap()
                                            .icon(p.dark))
                                        .size(px(16.)),
                                    )
                                    .child(if c.google.is_some() {
                                        choose("切换 Google 账号", "Switch account")
                                    } else {
                                        choose("使用 Google 账号登录", "Sign in with Google")
                                    })
                                    .on_click(cx.listener(|s, _, w, cx| s.google_login(w, cx))),
                            )
                            .child(label(
                                choose(
                                    "通过系统浏览器授权，无需安装网盘客户端",
                                    "Opens your browser. No Drive client needed.",
                                ),
                                p.muted,
                            )),
                    );
                }
                if c.google.is_none() {
                    return panel;
                }
            }
            Preset::WebDav => {
                panel = panel
                    .child(self.cloud_field(p, LOCATION, choose("HTTPS 目录地址", "HTTPS URL"), cx))
                    .child(self.cloud_field(p, USER, choose("账号", "Account"), cx))
                    .child(self.cloud_field(p, PASS, choose("应用密码", "App password"), cx));
            }
            preset => {
                if preset == Preset::CloudflareR2 {
                    let mut regions = row()
                        .gap(px(6.))
                        .child(label(choose("存储辖区", "Jurisdiction"), p.muted).w(px(122.)));
                    for (i, (region, title)) in [
                        (Jurisdiction::Default, choose("默认", "Default")),
                        (Jurisdiction::Eu, choose("欧盟", "EU")),
                        (Jurisdiction::Us, choose("美国", "US")),
                        (Jurisdiction::FedRamp, "FedRAMP"),
                    ]
                    .into_iter()
                    .enumerate()
                    {
                        regions = regions.child(
                            p.button(("r2-region", i), c.jurisdiction == region)
                                .child(title)
                                .on_click(cx.listener(move |s, _, _, cx| {
                                    if !s.cloud.busy {
                                        s.cloud.jurisdiction = region;
                                        cx.notify()
                                    }
                                })),
                        );
                    }
                    panel = panel
                        .child(
                            label(
                                choose("使用 R2 的 S3 访问密钥。自动生成服务地址，签名区域为 auto。","Use R2 S3 credentials. Endpoint is automatic. Signing region: auto."),
                                p.muted,
                            )
                            .whitespace_normal(),
                        )
                        .child(self.cloud_field(p, LOCATION, choose("账户 ID","Account ID"), cx))
                        .child(regions);
                } else {
                    if preset == Preset::S3 {
                        panel = panel.child(self.cloud_field(p, LOCATION, "HTTPS Endpoint", cx));
                    } else {
                        panel = panel.child(
                            label(
                                choose("按存储桶区域自动生成 AWS 地址，支持中国区。请核对实际区域。","AWS endpoint follows the bucket region, including China. Verify the region."),
                                p.muted,
                            )
                            .whitespace_normal(),
                        );
                    }
                    panel = panel.child(self.cloud_field(p, REGION, choose("区域", "Region"), cx));
                }
                panel = panel
                    .child(self.cloud_field(p, BUCKET, choose("存储桶", "Bucket"), cx))
                    .child(self.cloud_field(p, PREFIX, choose("专用前缀", "Prefix"), cx))
                    .child(self.cloud_field(p, USER, "Access Key ID", cx))
                    .child(self.cloud_field(p, PASS, "Secret Access Key", cx));
                if preset != Preset::S3 {
                    panel = panel.child(
                        row().child(
                            p.button("session-token", c.temporary)
                                .child(if c.temporary {
                                    choose("不使用临时凭据", "Use permanent credentials")
                                } else {
                                    choose("使用临时凭据…", "Temporary credentials…")
                                })
                                .on_click(cx.listener(|s, _, w, cx| {
                                    s.cloud.temporary = !s.cloud.temporary;
                                    s.cloud.set(TOKEN, "", w, cx);
                                    cx.notify()
                                })),
                        ),
                    );
                }
                if c.temporary || preset == Preset::S3 {
                    panel = panel.child(self.cloud_field(p, TOKEN, "Session Token", cx));
                }
                if preset == Preset::S3 {
                    panel = panel.child(
                        row()
                            .gap(px(6.))
                            .child(label(choose("寻址方式", "Addressing"), p.muted).w(px(122.)))
                            .child(
                                p.button("path-style", !c.virtual_host)
                                    .child(choose("路径式", "Path"))
                                    .on_click(cx.listener(|s, _, _, cx| {
                                        s.cloud.virtual_host = false;
                                        cx.notify()
                                    })),
                            )
                            .child(
                                p.button("host-style", c.virtual_host)
                                    .child(choose("虚拟主机式", "Virtual host"))
                                    .on_click(cx.listener(|s, _, _, cx| {
                                        s.cloud.virtual_host = true;
                                        cx.notify()
                                    })),
                            ),
                    );
                }
            }
        }
        panel = panel.child(self.cloud_field(p, NAME, choose("本机别名", "Device name"), cx));
        if c.create {
            panel = panel.child(
                row()
                    .gap(px(12.))
                    .child(
                        p.secondary("new-secret")
                            .child(if c.generated.is_some() {
                                choose("再次复制恢复密钥","Copy key again")
                            } else {
                                choose("生成并复制恢复密钥","Generate and copy key")
                            })
                            .on_click(cx.listener(|s, _, _, cx| {
                                if s.cloud.generated.is_none() {
                                    s.cloud.generated = rustwire_sync::random_id().ok();
                                }
                                if let Some(code) = &s.cloud.generated {
                                    cx.write_to_clipboard(ClipboardItem::new_string(code.clone()));
                                    s.cloud.message =
                                        choose("已复制。请保存在同步目录以外，并在下方粘贴确认。","Copied. Save it outside the sync folder, then paste it below.").into();
                                    s.cloud.failed = false;
                                }
                                cx.notify()
                            })),
                    )
                    .child(label(choose("密钥遗失无法找回，注意系统剪贴板同步。","Lost keys cannot be recovered. Check clipboard sync settings."), p.warning)),
            );
        }
        panel.child(self.cloud_field(p,CODE,if c.create{choose("复核恢复密钥","Confirm key")}else{choose("恢复密钥","Recovery key")},cx))
            .child(label(if !c.create{choose("连接时仅列举和读取密文。成功后仍需单独确认才能发布这台设备的历史。","Connecting only lists and reads encrypted data. Publishing this device requires separate approval.")}else if c.preset==Preset::GoogleDrive{choose("将在隐藏应用目录中验证读写、移除探测文件并创建加密库，不会自动发布本机历史。","Tests read/write access, removes the test file and creates an encrypted vault in hidden app storage. Publishing stays off.")}else{choose("将在空目录创建、验证并移除一个随机探测文件，然后创建加密库。默认不发布本机历史。","Creates, verifies and removes a test file in the empty folder, then creates an encrypted vault. Publishing stays off.")},p.muted).whitespace_normal())
            .when(!c.busy,|el|el.child(row().child(p.primary("connect-vault").child(if c.create{choose("验证并创建","Verify and create")}else{choose("验证并连接","Verify and connect")}).on_click(cx.listener(|s,_,w,cx|s.cloud_task(Action::Connect,w,cx))))))
    }
    fn manage_cloud(&self, p: Skin, profile: &Profile, cx: &mut Context<Self>) -> ContinuousBox {
        let c = &self.cloud;
        let total = c.devices.iter().map(|r| r.bytes() as f64).sum::<f64>();
        let mut panel=card(p)
            .child(row().gap(px(9.)).child(dot(if profile.paused{p.muted}else{p.teal}))
                .child(artwork(profile.preset(),p))
                .child(bold(destination(profile.preset())))
                .child(label(if profile.paused{choose("已暂停","Paused")}else if profile.publishing(){choose("双向 · 独立统计","Publishing · Separate totals")}else{choose("只读查看","Read-only")},p.muted))
                .child(fill_space()).child(label(if crate::strings::english() {format!("Current data  {}",amount(total))}else{format!("当前版本数据块  {}",amount(total))},p.muted)))
            .child(p.line())
            .child(row().gap(px(8.)).child(self.cloud_field(p,NAME,choose("本机别名","Device name"),cx).flex_1())
                .child(p.secondary("save-alias").child(choose("保存","Save")).on_click(cx.listener(|s,_,w,cx|s.cloud_task(Action::Rename,w,cx)))))
            .child(label(choose("驻留时每 15 分钟同步 · 换机后旧设备仍可只读查看。关闭发布不会删除已上传的密文。","Syncs every 15 min while running. Old devices remain readable. Stopping publication keeps existing cloud data."),p.muted).whitespace_normal());
        if !c.busy {
            panel = panel.child(
                row()
                    .gap(px(6.))
                    .when(!profile.paused, |el| {
                        el.child(
                            p.primary("sync-now")
                                .child(choose("立即同步", "Sync now"))
                                .on_click(
                                    cx.listener(|s, _, w, cx| s.cloud_task(Action::Sync, w, cx)),
                                ),
                        )
                    })
                    .child(
                        p.secondary("sync-pause")
                            .child(if profile.paused {
                                choose("继续同步", "Resume")
                            } else {
                                choose("暂停", "Pause")
                            })
                            .on_click(
                                cx.listener(|s, _, w, cx| s.cloud_task(Action::Pause, w, cx)),
                            ),
                    )
                    .when(!profile.paused, |el| {
                        el.child(
                            p.secondary("sync-publish")
                                .child(if profile.publishing() {
                                    choose("停止发布本机", "Stop publishing")
                                } else {
                                    choose("发布本机历史…", "Publish history…")
                                })
                                .on_click(cx.listener(|s, _, w, cx| {
                                    if s.cloud.profile.as_ref().is_some_and(|p| p.publishing()) {
                                        s.cloud_task(Action::Publish, w, cx)
                                    } else {
                                        s.cloud.confirm = Some(Action::Publish);
                                        cx.notify()
                                    }
                                })),
                        )
                    })
                    .child(
                        p.button("recovery-copy", false)
                            .child(choose("复制恢复密钥", "Copy recovery key"))
                            .on_click(cx.listener(|s, _, _, cx| {
                                if let Some(profile) = &s.cloud.profile {
                                    cx.write_to_clipboard(ClipboardItem::new_string(
                                        profile.recovery_code(),
                                    ));
                                    s.toast(
                                        choose(
                                            "恢复密钥已复制，请妥善保存并清理剪贴板",
                                            "Key copied. Store it safely and clear the clipboard.",
                                        ),
                                        cx,
                                    );
                                }
                            })),
                    )
                    .child(fill_space())
                    .child(
                        p.button("leave-sync", false)
                            .text_color(p.warning)
                            .child(choose("断开…", "Disconnect…"))
                            .on_click(cx.listener(|s, _, _, cx| {
                                s.cloud.confirm = Some(Action::Disconnect);
                                cx.notify()
                            })),
                    ),
            );
        }
        if profile.backend() == Backend::GoogleDrive && !c.busy {
            panel = panel.child(
                row()
                    .gap(px(10.))
                    .child(
                        p.secondary("google-reconnect")
                            .child(choose("重新授权 Google Drive", "Reconnect Drive"))
                            .on_click(cx.listener(|s, _, w, cx| s.google_login(w, cx))),
                    )
                    .child(label(
                        choose(
                            "仅接受原同步库，保留本机设备身份。",
                            "Requires the original vault. Keeps this device identity.",
                        ),
                        p.muted,
                    )),
            );
        }
        if let Some(action) = c.confirm {
            let mut confirm = row().gap(px(8.)).child(
                p.primary("confirm-sync")
                    .child(if action == Action::Publish {
                        choose("确认发布", "Confirm publish")
                    } else {
                        choose("断开并保留缓存", "Keep cache")
                    })
                    .on_click(cx.listener(move |s, _, w, cx| s.cloud_task(action, w, cx))),
            );
            if action == Action::Disconnect {
                confirm = confirm.child(
                    p.secondary("erase-cache")
                        .child(choose("断开并移除缓存", "Remove cache"))
                        .on_click(cx.listener(|s, _, w, cx| s.cloud_task(Action::Erase, w, cx))),
                );
            }
            if action == Action::Publish {
                let bytes = self
                    .library
                    .batches
                    .iter()
                    .filter(|b| !b.withdrawn)
                    .map(|b| b.size as f64)
                    .sum();
                if let Some(batch) = &self.current {
                    let (from, to) = self.library.extent(batch);
                    panel = panel
                        .child(bold(if crate::strings::english() {
                            format!("Publishing  {} – {}", stamp(from), stamp(to))
                        } else {
                            format!("发布范围  {} – {}", stamp(from), stamp(to))
                        }))
                        .child(
                            label(
                                if crate::strings::english() {
                                    format!(
                                        "Imports: {} · Captured history transfers compressed",
                                        amount(bytes)
                                    )
                                } else {
                                    format!(
                                        "已导入数据占用 {} · 采集库按压缩后的实际传输量计",
                                        amount(bytes)
                                    )
                                },
                                p.muted,
                            )
                            .whitespace_normal(),
                        );
                } else {
                    panel = panel.child(label(
                        choose(
                            "当前没有历史 · 首次记录或导入后会自动发布",
                            "No history yet · Publishing starts after capture or import",
                        ),
                        p.warning,
                    ));
                }
            }
            panel=panel.child(p.line()).child(div().text_color(p.warning).child(if action==Action::Publish{
                choose("将加密发布完整统一历史（含导入、应用名、IP、候选域名和端口）。系统记录可能涉及其他用户。清理、撤销或恢复会更新可见版本；旧密文不会自动删除。验证写入时会创建并移除探测文件。","Publishes encrypted history including imports, app names, IPs, domain candidates and ports. System data may include other users. Clearing, removing or restoring data changes the visible version. Old encrypted data stays. A test file is created and removed.")
            }else{choose("断开将移除本机保存的凭据和密钥，不删除云端。请先另存恢复密钥。","Disconnecting removes local credentials and keys, not cloud data. Save the recovery key first.")}))
            .child(confirm.child(p.button("cancel-sync",false).child(choose("取消","Cancel")).on_click(cx.listener(|s,_,_,cx|{s.cloud.confirm=None;cx.notify()}))));
        }
        panel
            .child(p.line())
            .child(bold(choose("其他设备 · 只读", "Other devices · Read-only")))
            .when(!profile.hidden.is_empty(), |s| {
                s.child(
                    p.button("reveal-devices", false)
                        .child(choose("显示所有已隐藏的设备", "Show hidden devices"))
                        .on_click(cx.listener(|s, _, w, cx| s.cloud_task(Action::Reveal, w, cx))),
                )
            })
            .when(self.remote_devices().next().is_none(), |el| {
                el.child(label(
                    choose(
                        "尚无其他设备的已发布记录",
                        "No history from other devices yet",
                    ),
                    p.muted,
                ))
            })
            .child(self.device_rows(p, cx))
    }
    pub(crate) fn cloud_panel(&self, p: Skin, cx: &mut Context<Self>) -> Div {
        let c = &self.cloud;
        let content = col()
            .max_w(px(840.))
            .w_full()
            .px(px(14.))
            .py(px(16.))
            .gap(px(12.))
            .flex_shrink_0()
            .child(
                row()
                    .gap(px(10.))
                    .child(icon(I::Cloud, 22.).text_color(p.accent))
                    .child(bold(choose("历史同步","History sync")).text_size(px(22.)).line_height(px(30.)))
                    .child(label(choose("端到端加密","End-to-end encrypted"), p.up_text))
                    .child(fill_space())
                    .child(
                        p.secondary("cloud-back")
                            .child(choose("返回设置","Back to settings"))
                            .on_click(cx.listener(|s, _, w, cx| {
                                s.cloud.open = false;
                                s.cloud.leave_setup();
                                s.cloud.confirm = None;
                                s.focus.focus(w, cx);
                                cx.notify()
                            })),
                    ),
            )
            .child(div().text_color(p.muted).child(
                choose("每台设备独立统计。只同步历史记录，不传原始应用路径、图标、实时连接或设置。","Separate totals per device. Syncs history only, not app paths, icons, live connections or settings."),
            ))
            .when(!c.message.is_empty(), |el| {
                el.child(
                    row()
                        .gap(px(8.))
                        .child(
                            div()
                                .flex_1()
                                .text_color(if c.failed { p.warning } else { p.muted })
                                .child(c.message.clone()),
                        )
                        .when(c.updated > 0, |el| {
                            el.child(label(stamp(c.updated), p.muted))
                        })
                        .when(c.busy && !c.stop.load(Ordering::Acquire), |el| {
                            el.child(p.button("cancel-cloud-work", false).child(choose("取消","Cancel")).on_click(
                                cx.listener(|s, _, _, cx| {
                                    s.cloud.message =
                                        if s.cloud.stop.swap(true, Ordering::AcqRel) {
                                            choose("正在提交，已无法取消","Saving · Too late to cancel")
                                        } else {
                                            choose("正在取消…","Cancelling…")
                                        }
                                        .into();
                                    cx.notify()
                                }),
                            ))
                        }),
                )
            })
            .child(if let Some(profile) = &c.profile {
                self.manage_cloud(p, profile, cx)
            } else {
                self.onboarding(p, cx)
            });
        p.scroll_column(
            &c.scroll,
            col().id("cloud-setup").items_center().child(content),
        )
        .flex_1()
    }
}
