//! Administrative operations are only reachable from the installer's explicit
//! two-step UI. The service never executes client requests as commands.
use crate::{skin::*, state::Desktop};
use anyhow::{Context as _, Result, ensure};
use gpui::{prelude::*, *};
use rustwire_ipc::wide;
use sha2::{Digest, Sha256};
use std::{
    fs, io,
    os::windows::{
        ffi::OsStrExt,
        fs::OpenOptionsExt,
        io::{AsRawHandle, FromRawHandle, OwnedHandle},
    },
    path::Path,
};
use windows_sys::{
    Win32::{
        Foundation::*,
        Storage::FileSystem::FILE_SHARE_READ,
        System::{Com::*, Threading::*},
        UI::{Shell::*, WindowsAndMessaging::SW_HIDE},
    },
    core::w,
};

#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Action {
    Update,
    Rollback,
    Remove,
}

impl Action {
    fn arg(self) -> &'static str {
        match self {
            Self::Update => "--install",
            Self::Rollback => "--rollback",
            Self::Remove => "--uninstall",
        }
    }
    fn description(self) -> &'static str {
        match self {
            Self::Update => {
                "将安装或更新 RustWire 系统服务，启用开机采集。升级前会备份服务数据，重启服务时有短暂停录。"
            }
            Self::Rollback => {
                "将恢复上版程序与它最后使用的历史。当前记录另存快照，不会合并；旧版可能无法查看新快照。缺少匹配的回退点时不会切换。"
            }
            Self::Remove => {
                "将停止并移除系统服务，停止新的应用采集。已采集的历史、备份和桌面端均保留。"
            }
        }
    }
}
#[derive(Default)]
pub struct Maintenance {
    pub confirm: Option<Action>,
    pub pending: bool,
    pub message: String,
}

fn verify_binary(path: &Path, digest: &str) -> Result<fs::File> {
    ensure!(
        digest.len() == 64 && path.is_file() && !path.is_symlink(),
        "请使用包含匹配服务程序的完整发行包"
    );
    let mut f = fs::File::options()
        .read(true)
        .share_mode(FILE_SHARE_READ)
        .open(path)?;
    let mut hash = Sha256::new();
    io::copy(&mut f, &mut hash)?;
    ensure!(
        format!("{:x}", hash.finalize()).eq_ignore_ascii_case(digest),
        "服务程序校验失败，已取消操作"
    );
    Ok(f)
}

fn launch(action: Action) -> Result<()> {
    let expected =
        option_env!("RUSTWIRE_VERIFIED_SERVICE").context("开发构建请使用命令行手动管理")?;
    let exe = std::env::current_exe()?;
    let service = exe.with_file_name("RustWire-Service.exe");
    let _guard = verify_binary(&service, expected)?;
    let file: Vec<u16> = service.as_os_str().encode_wide().chain([0]).collect();
    let args = wide(action.arg());
    // SAFETY: One explicit OS consent prompt, fixed arguments, static bundled
    // service path; the open read handle excludes replacement during launch.
    let process = unsafe {
        let init = CoInitializeEx(
            std::ptr::null(),
            (COINIT_APARTMENTTHREADED | COINIT_DISABLE_OLE1DDE) as u32,
        );
        ensure!(init >= 0, "无法初始化系统请求");
        let mut info = SHELLEXECUTEINFOW {
            cbSize: size_of::<SHELLEXECUTEINFOW>() as u32,
            fMask: SEE_MASK_NOCLOSEPROCESS | SEE_MASK_NOASYNC,
            lpVerb: w!("runas"),
            lpFile: file.as_ptr(),
            lpParameters: args.as_ptr(),
            nShow: SW_HIDE,
            ..Default::default()
        };
        let ok = ShellExecuteExW(&mut info);
        let err = io::Error::last_os_error();
        CoUninitialize();
        if ok == 0 {
            return Err(err.into());
        }
        ensure!(!info.hProcess.is_null(), "系统没有返回安装进程");
        OwnedHandle::from_raw_handle(info.hProcess)
    };
    let mut code = 0;
    unsafe {
        ensure!(
            WaitForSingleObject(process.as_raw_handle(), 300_000) == WAIT_OBJECT_0,
            "操作仍在进行，请稍后检查服务状态"
        );
        ensure!(
            GetExitCodeProcess(process.as_raw_handle(), &mut code) != 0 && code == 0,
            "操作未成功，请检查服务权限、版本与可用空间"
        );
    }
    Ok(())
}
impl Desktop {
    fn run_service_action(&mut self, action: Action, cx: &mut Context<Self>) {
        // Instrumented UI runs must never open Windows elevation prompts.
        if cfg!(feature = "ui-qa") && std::env::var_os("RUSTWIRE_QA_DIR").is_some() {
            return;
        }
        if self.service.pending || self.service.confirm != Some(action) {
            return;
        }
        self.service.pending = true;
        self.service.confirm = None;
        let task = cx.background_spawn(async move {
            // ShellExecute's STA must not share a thread already initialized
            // for a background MTA by the graphics executor.
            std::thread::spawn(move || launch(action))
                .join()
                .unwrap_or_else(|_| Err(anyhow::anyhow!("未能执行服务操作")))
        });
        cx.spawn(async move |this, cx| {
            let result = task.await;
            let _ = this.update(cx, |s, cx| {
                s.service.pending = false;
                s.service.message = match result {
                    Ok(()) => "服务操作已完成，状态会自动刷新。".into(),
                    Err(e) => e.to_string(),
                };
                cx.notify()
            });
        })
        .detach();
        cx.notify()
    }
    pub fn service_actions(&self, p: Skin, cx: &mut Context<Self>) -> Div {
        let mut body = col().gap(px(7.));
        if self.service.pending {
            return body.child(label("等待 Windows 确认或服务完成操作…", p.muted));
        }
        if let Some(action) = self.service.confirm {
            return body
                .child(div().text_color(p.warning).child(action.description()))
                .child(
                    row()
                        .gap(px(6.))
                        .child(
                            p.primary("allow-service")
                                .child("继续，打开系统确认")
                                .on_click(
                                    cx.listener(move |s, _, _, cx| {
                                        s.run_service_action(action, cx)
                                    }),
                                ),
                        )
                        .child(p.button("cancel-service", false).child("取消").on_click(
                            cx.listener(|s, _, _, cx| {
                                s.service.confirm = None;
                                cx.notify()
                            }),
                        )),
                );
        }
        let mut buttons = row().gap(px(6.));
        let current = self.monitor.available;
        for (i, (action, text)) in [
            (
                Action::Update,
                if current {
                    "更新后台服务"
                } else {
                    "安装 / 修复服务"
                },
            ),
            (Action::Rollback, "回退版本"),
            (Action::Remove, "卸载服务"),
        ]
        .into_iter()
        .enumerate()
        {
            if (!current && action == Action::Rollback)
                || (action == Action::Remove
                    && !current
                    && (!self.monitor.started || self.monitor.fault == "服务未安装"))
            {
                continue;
            }
            buttons = buttons.child(
                p.button(("service-action", i), i == 0)
                    .child(text)
                    .on_click(cx.listener(move |s, _, _, cx| {
                        s.management.confirm = None;
                        s.service.confirm = Some(action);
                        cx.notify()
                    })),
            )
        }
        if option_env!("RUSTWIRE_VERIFIED_SERVICE").is_some() {
            body = body.child(
                buttons
                    .child(fill_space())
                    .child(label("需管理员确认", p.muted)),
            );
        } else {
            body = body.child(label("开发构建 · 服务安装和升级请使用命令行。", p.muted));
        }
        if !self.service.message.is_empty() {
            body = body.child(
                div()
                    .text_color(p.muted)
                    .child(self.service.message.clone()),
            )
        }
        body
    }
}
#[cfg(test)]
mod tests {
    use super::{Digest, Sha256, fs, verify_binary};
    #[test]
    fn other_bytes_cannot_be_launched() {
        let tmp = tempfile::tempdir().unwrap();
        let path = tmp.path().join("fixture.bin");
        fs::write(&path, b"fixture").unwrap();
        assert!(verify_binary(&path, &"0".repeat(64)).is_err());
        let digest = format!("{:x}", Sha256::digest(b"fixture"));
        let lock = verify_binary(&path, &digest).unwrap();
        assert!(fs::File::options().write(true).open(&path).is_err());
        drop(lock);
        assert!(fs::File::options().write(true).open(&path).is_ok());
    }
}
