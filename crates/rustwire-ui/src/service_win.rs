//! Administrative operations are only reachable from the installer's explicit
//! two-step UI. The service never executes client requests as commands.
use crate::strings::{common, windows as text};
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
            Self::Update => text::INSTALL_WARNING,
            Self::Rollback => text::ROLLBACK_WARNING,
            Self::Remove => text::UNINSTALL_WARNING,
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
        text::USE_BUNDLE
    );
    let mut f = fs::File::options()
        .read(true)
        .share_mode(FILE_SHARE_READ)
        .open(path)?;
    let mut hash = Sha256::new();
    io::copy(&mut f, &mut hash)?;
    ensure!(
        format!("{:x}", hash.finalize()).eq_ignore_ascii_case(digest),
        text::INVALID_SERVICE
    );
    Ok(f)
}

fn launch(action: Action) -> Result<()> {
    let expected = option_env!("RUSTWIRE_VERIFIED_SERVICE").context(text::DEV_CLI)?;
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
        ensure!(init >= 0, text::REQUEST_FAILED);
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
        ensure!(!info.hProcess.is_null(), text::NO_PROCESS);
        OwnedHandle::from_raw_handle(info.hProcess)
    };
    let mut code = 0;
    unsafe {
        ensure!(
            WaitForSingleObject(process.as_raw_handle(), 300_000) == WAIT_OBJECT_0,
            text::STILL_RUNNING
        );
        ensure!(
            GetExitCodeProcess(process.as_raw_handle(), &mut code) != 0 && code == 0,
            text::OPERATION_FAILED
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
                .unwrap_or_else(|_| Err(anyhow::anyhow!(text::NOT_EXECUTED)))
        });
        cx.spawn(async move |this, cx| {
            let result = task.await;
            let _ = this.update(cx, |s, cx| {
                s.service.pending = false;
                s.service.message = match result {
                    Ok(()) => text::COMPLETED.into(),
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
            return body.child(label(text::WAITING, p.muted));
        }
        if let Some(action) = self.service.confirm {
            return body
                .child(div().text_color(p.warning).child(action.description()))
                .child(
                    row()
                        .gap(px(6.))
                        .child(
                            p.primary("allow-service")
                                .child(text::CONTINUE_CONFIRM)
                                .on_click(
                                    cx.listener(move |s, _, _, cx| {
                                        s.run_service_action(action, cx)
                                    }),
                                ),
                        )
                        .child(
                            p.button("cancel-service", false)
                                .child(common::CANCEL)
                                .on_click(cx.listener(|s, _, _, cx| {
                                    s.service.confirm = None;
                                    cx.notify()
                                })),
                        ),
                );
        }
        let mut buttons = row().gap(px(6.));
        let current = self.monitor.available;
        for (i, (action, text)) in [
            (
                Action::Update,
                if current { text::UPDATE } else { text::REPAIR },
            ),
            (Action::Rollback, text::ROLLBACK),
            (Action::Remove, text::UNINSTALL),
        ]
        .into_iter()
        .enumerate()
        {
            if (!current && action == Action::Rollback)
                || (action == Action::Remove
                    && !current
                    && (!self.monitor.started || self.monitor.fault == common::NOT_INSTALLED))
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
                    .child(label(text::ADMIN_REQUIRED, p.muted)),
            );
        } else {
            body = body.child(label(text::DEV_INSTRUCTIONS, p.muted));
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
