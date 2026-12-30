//! Installer operations have no caller-selected executable, destination or
//! command line. An existing service must be ours before we touch it.
use anyhow::{Context, Result, bail, ensure};
use rustwire_ipc::{
    security::{Descriptor, current_sid, validate_sid},
    wide,
};
use std::{
    fs,
    io::{self, Write},
    os::windows::{ffi::OsStrExt, fs::MetadataExt},
    path::{Path, PathBuf},
    ptr::{null, null_mut},
    time::{Duration, Instant},
};
use windows_sys::{
    Win32::{
        Foundation::*,
        Security::{Authorization::*, *},
        Storage::FileSystem::*,
        System::{Com::CoTaskMemFree, Services::*},
        UI::Shell::*,
    },
    core::{GUID, w},
};

const BIN: &str = "RustWire-Service.exe";
const PREVIOUS: &str = "RustWire-Service.previous";
const DATA_DACL: &str = "O:BAD:P(A;OICI;FA;;;SY)(A;OICI;FA;;;BA)";
const PROGRAM_DACL: &str = "O:BAD:P(A;OICI;FA;;;SY)(A;OICI;FA;;;BA)(A;OICI;0x1200a9;;;BU)";

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Operation {
    Install,
    Rollback,
    Uninstall,
}
fn win(ok: i32) -> io::Result<()> {
    if ok == 0 {
        Err(io::Error::last_os_error())
    } else {
        Ok(())
    }
}
fn utf16(path: &Path) -> Vec<u16> {
    path.as_os_str().encode_wide().chain([0]).collect()
}

fn known(id: &GUID) -> Result<PathBuf> {
    let mut ptr = null_mut();
    // SAFETY: SHGetKnownFolderPath returns a NUL-terminated CoTaskMem string.
    unsafe {
        let hr = SHGetKnownFolderPath(id, 0, null_mut(), &mut ptr);
        ensure!(hr >= 0 && !ptr.is_null(), "无法定位系统目录 HRESULT {hr}");
        let s = read_text(ptr);
        CoTaskMemFree(ptr.cast());
        Ok(PathBuf::from(s?).join("RustWire"))
    }
}
unsafe fn read_text(ptr: *const u16) -> Result<String> {
    ensure!(!ptr.is_null(), "缺少 Windows 字符串");
    let mut len = 0;
    while len < 32768 && unsafe { *ptr.add(len) } != 0 {
        len += 1
    }
    ensure!(len < 32768, "Windows 路径过长");
    Ok(String::from_utf16(unsafe {
        std::slice::from_raw_parts(ptr, len)
    })?)
}

struct Local(*mut std::ffi::c_void);
impl Drop for Local {
    fn drop(&mut self) {
        unsafe {
            LocalFree(self.0);
        }
    }
}
fn trusted(path: &Path, program: bool) -> Result<()> {
    let meta = fs::symlink_metadata(path)?;
    ensure!(
        meta.is_dir() && meta.file_attributes() & FILE_ATTRIBUTE_REPARSE_POINT == 0,
        "安装目录不可为重定向"
    );
    let mut sid = null_mut();
    let mut acl = null_mut();
    let mut descriptor = null_mut();
    // SAFETY: GetNamedSecurityInfoW keeps both pointers within the returned
    // descriptor, guarded by Local until the last ACE has been inspected.
    unsafe {
        let err = GetNamedSecurityInfoW(
            utf16(path).as_ptr(),
            SE_FILE_OBJECT,
            OWNER_SECURITY_INFORMATION | DACL_SECURITY_INFORMATION,
            &mut sid,
            null_mut(),
            &mut acl,
            null_mut(),
            &mut descriptor,
        );
        if err != 0 {
            return Err(io::Error::from_raw_os_error(err as i32).into());
        }
        let _guard = Local(descriptor);
        let privileged = |s| {
            IsWellKnownSid(s, WinLocalSystemSid) != 0
                || IsWellKnownSid(s, WinBuiltinAdministratorsSid) != 0
        };
        ensure!(
            !acl.is_null() && privileged(sid),
            "已有目录不属于系统或管理员，拒绝接管"
        );
        let mut control = 0;
        let mut rev = 0;
        win(GetSecurityDescriptorControl(
            descriptor,
            &mut control,
            &mut rev,
        ))?;
        ensure!(control & SE_DACL_PROTECTED != 0, "已有目录未隔离继承权限");
        let mut system = false;
        for i in 0..(*acl).AceCount {
            let mut raw = null_mut();
            win(GetAce(acl, i as u32, &mut raw))?;
            let ace = raw.cast::<ACCESS_ALLOWED_ACE>();
            ensure!((*ace).Header.AceType == 0, "已有目录权限结构不受支持");
            let who = std::ptr::addr_of_mut!((*ace).SidStart).cast();
            let access = (*ace).Mask;
            ensure!(
                privileged(who)
                    || (program
                        && IsWellKnownSid(who, WinBuiltinUsersSid) != 0
                        && access & !0x1200a9 == 0),
                "已有安装目录允许非管理员写入或读取服务数据"
            );
            if IsWellKnownSid(who, WinLocalSystemSid) != 0
                && access & FILE_ALL_ACCESS == FILE_ALL_ACCESS
            {
                system = true;
            }
        }
        ensure!(system, "系统账号缺少服务目录权限");
    }
    Ok(())
}
fn secure_dir(path: &Path, program: bool) -> Result<()> {
    let desc = Descriptor::from_sddl(if program { PROGRAM_DACL } else { DATA_DACL })?;
    if unsafe { CreateDirectoryW(utf16(path).as_ptr(), &desc.attributes()) } == 0 {
        let e = io::Error::last_os_error();
        if e.raw_os_error() != Some(ERROR_ALREADY_EXISTS as i32) {
            return Err(e.into());
        }
    }
    trusted(path, program)
}
pub fn service_data() -> Result<(PathBuf, String)> {
    let data = known(&FOLDERID_ProgramData)?;
    trusted(&data, false)?;
    let file = data.join("owner.sid");
    ensure!(!file.is_symlink(), "无效所有者配置");
    let sid = fs::read_to_string(file)?;
    validate_sid(&sid)?;
    Ok((data, sid))
}

struct Sc(SC_HANDLE);
impl Drop for Sc {
    fn drop(&mut self) {
        unsafe {
            CloseServiceHandle(self.0);
        }
    }
}
impl Sc {
    fn from(handle: SC_HANDLE) -> io::Result<Self> {
        if handle.is_null() {
            Err(io::Error::last_os_error())
        } else {
            Ok(Self(handle))
        }
    }
    fn state(&self) -> Result<u32> {
        let mut status = SERVICE_STATUS::default();
        win(unsafe { QueryServiceStatus(self.0, &mut status) })?;
        Ok(status.dwCurrentState)
    }
    fn wait(&self, desired: u32) -> Result<()> {
        let since = Instant::now();
        loop {
            let state = self.state()?;
            if state == desired {
                return Ok(());
            }
            ensure!(state != SERVICE_STOPPED, "服务初始化失败");
            ensure!(
                since.elapsed() < Duration::from_secs(35),
                "等待 Windows 服务状态超时"
            );
            std::thread::sleep(Duration::from_millis(200))
        }
    }
    fn stop(&self) -> Result<()> {
        let state = self.state()?;
        if !matches!(state, SERVICE_STOPPED | SERVICE_STOP_PENDING) {
            let mut status = SERVICE_STATUS::default();
            win(unsafe { ControlService(self.0, SERVICE_CONTROL_STOP, &mut status) })?;
        }
        self.wait(SERVICE_STOPPED)
    }
    fn start(&self) -> Result<()> {
        if self.state()? != SERVICE_RUNNING {
            win(unsafe { StartServiceW(self.0, 0, null()) })?;
        }
        self.wait(SERVICE_RUNNING)
    }
    fn check_path(&self, expected: &str) -> Result<()> {
        let mut needed = 0;
        let mut buf = vec![0usize; 8192];
        // SAFETY: The buffer is aligned for QUERY_SERVICE_CONFIGW; SCM keeps
        // its strings in the caller's allocation for the duration of this call.
        unsafe {
            let ptr = buf.as_mut_ptr().cast::<QUERY_SERVICE_CONFIGW>();
            win(QueryServiceConfigW(
                self.0,
                ptr,
                std::mem::size_of_val(&buf[..]) as u32,
                &mut needed,
            ))?;
            ensure!(
                read_text((*ptr).lpBinaryPathName)?.eq_ignore_ascii_case(expected)
                    && (*ptr).dwServiceType == SERVICE_WIN32_OWN_PROCESS,
                "已有同名服务，但不属于此安装位置"
            );
        }
        Ok(())
    }
}
fn stage(dir: &Path, file: &Path) -> Result<tempfile::NamedTempFile> {
    let mut tmp = tempfile::NamedTempFile::new_in(dir)?;
    io::copy(&mut fs::File::open(file)?, &mut tmp)?;
    tmp.flush()?;
    tmp.as_file().sync_all()?;
    Ok(tmp)
}
fn remove(path: &Path) -> Result<()> {
    if path.try_exists()? {
        ensure!(!path.is_symlink() && path.is_file(), "无效安装文件");
        fs::remove_file(path)?
    }
    Ok(())
}
fn replace(path: &Path, staged: tempfile::NamedTempFile) -> Result<()> {
    ensure!(!path.is_symlink(), "不支持重定向文件");
    staged.persist(path).map_err(|e| e.error)?;
    Ok(())
}
fn wait_for_rpc() -> Result<()> {
    let deadline = Instant::now() + Duration::from_secs(15);
    while Instant::now() < deadline {
        if let Ok(rustwire_core::Reply::Status(s)) =
            rustwire_ipc::call(rustwire_core::Request::Status)
            && s.state == rustwire_core::CaptureState::Active
            && s.generation > 0
            && !s.store_error
        {
            return Ok(());
        }
        std::thread::sleep(Duration::from_millis(300));
    }
    bail!("服务管道或历史写入检查未通过")
}

pub fn manage(op: Operation) -> Result<()> {
    let program = known(&FOLDERID_ProgramFiles)?;
    let data = known(&FOLDERID_ProgramData)?;
    let exe = program.join(BIN);
    let old = program.join(PREVIOUS);
    let command = format!("\"{}\" --service", exe.to_str().context("程序路径无效")?);
    let manager = Sc::from(unsafe {
        OpenSCManagerW(
            null(),
            null(),
            SC_MANAGER_CONNECT | SC_MANAGER_CREATE_SERVICE,
        )
    })
    .context("需要管理员身份运行 RustWire 服务安装程序")?;
    let existing =
        match Sc::from(unsafe { OpenServiceW(manager.0, w!("RustWire"), SERVICE_ALL_ACCESS) }) {
            Ok(s) => {
                s.check_path(&command)?;
                Some(s)
            }
            Err(e) if e.raw_os_error() == Some(ERROR_SERVICE_DOES_NOT_EXIST as i32) => None,
            Err(e) => return Err(e.into()),
        };
    if op == Operation::Uninstall {
        let Some(s) = existing else {
            println!("未安装 RustWire 服务");
            return Ok(());
        };
        trusted(&program, true)?;
        s.stop()?;
        win(unsafe { DeleteService(s.0) })?;
        drop(s);
        remove(&exe)?;
        remove(&old)?;
        println!("服务已移除，历史保留在 ProgramData");
        return Ok(());
    }
    if op == Operation::Rollback {
        ensure!(existing.is_some() && old.is_file(), "没有可回退的服务版本")
    }
    secure_dir(&program, true)?;
    secure_dir(&data, false)?;
    let sid = current_sid()?;
    let owner_file = data.join("owner.sid");
    if owner_file.try_exists()? {
        let (_, owner) = service_data()?;
        ensure!(owner == sid, "请使用首次安装服务的管理员账户升级");
    } else {
        let mut f = fs::File::create_new(owner_file)?;
        f.write_all(sid.as_bytes())?;
        f.sync_all()?;
    }
    let source = if op == Operation::Rollback {
        old.clone()
    } else {
        std::env::current_exe()?
    };
    let incoming = stage(&program, &source)?;
    if let Some(s) = existing {
        let previous = stage(&program, &exe)?;
        s.stop()?;
        if let Err(e) = rustwire_storage::checkpoint_upgrade(&data, op == Operation::Rollback) {
            s.start().context("备份失败且原服务未能重新启动")?;
            bail!("未改动程序，原服务已恢复：{e:#}")
        }
        let update = (|| -> Result<()> {
            replace(&exe, incoming)?;
            win(unsafe {
                ChangeServiceConfigW(
                    s.0,
                    SERVICE_NO_CHANGE,
                    SERVICE_AUTO_START,
                    SERVICE_NO_CHANGE,
                    null(),
                    null(),
                    null_mut(),
                    null(),
                    null(),
                    null(),
                    null(),
                )
            })?;
            s.start()?;
            wait_for_rpc()
        })();
        if let Err(e) = update {
            s.stop()?;
            replace(&exe, previous)?;
            s.start().context("上版服务重新启动失败")?;
            bail!("升级失败，已恢复上版：{e:#}")
        }
        replace(&old, previous)?;
    } else {
        ensure!(!exe.try_exists()?, "安装位置已有未登记程序，拒绝覆盖");
        replace(&exe, incoming)?;
        let created = Sc::from(unsafe {
            CreateServiceW(
                manager.0,
                w!("RustWire"),
                w!("RustWire Network Monitor"),
                SERVICE_ALL_ACCESS,
                SERVICE_WIN32_OWN_PROCESS,
                SERVICE_AUTO_START,
                SERVICE_ERROR_NORMAL,
                wide(&command).as_ptr(),
                null(),
                null_mut(),
                null(),
                null(),
                null(),
            )
        });
        let s = match created {
            Ok(v) => v,
            Err(e) => {
                remove(&exe)?;
                return Err(e.into());
            }
        };
        let mut actions = [
            SC_ACTION {
                Type: SC_ACTION_RESTART,
                Delay: 15000,
            },
            SC_ACTION {
                Type: SC_ACTION_RESTART,
                Delay: 60000,
            },
            SC_ACTION {
                Type: SC_ACTION_NONE,
                Delay: 0,
            },
        ];
        let recovery = SERVICE_FAILURE_ACTIONSW {
            dwResetPeriod: 86400,
            cActions: actions.len() as u32,
            lpsaActions: actions.as_mut_ptr(),
            ..Default::default()
        };
        let result = win(unsafe {
            ChangeServiceConfig2W(
                s.0,
                SERVICE_CONFIG_FAILURE_ACTIONS,
                (&recovery as *const SERVICE_FAILURE_ACTIONSW).cast(),
            )
        })
        .map_err(anyhow::Error::from)
        .and_then(|_| s.start())
        .and_then(|_| wait_for_rpc());
        if let Err(e) = result {
            s.stop()?;
            win(unsafe { DeleteService(s.0) })?;
            drop(s);
            remove(&exe)?;
            bail!("新安装未通过启动检查，已撤销服务注册：{e:#}")
        }
    }
    println!("RustWire 服务已启动，自动启动已启用。");
    Ok(())
}
