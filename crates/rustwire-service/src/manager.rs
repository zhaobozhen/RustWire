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
// QueryServiceConfigW allows at most 8 KiB, not 8K pointer-sized entries.
// https://learn.microsoft.com/windows/win32/api/winsvc/nf-winsvc-queryserviceconfigw
const CONFIG_CAP_BYTES: usize = 8 * 1024;
type ServiceConfigBuffer = [usize; CONFIG_CAP_BYTES / size_of::<usize>()];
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
    fn checked_start_type(&self, expected: &str) -> Result<u32> {
        let mut needed = 0;
        let mut buf: ServiceConfigBuffer = [0; CONFIG_CAP_BYTES / size_of::<usize>()];
        // SAFETY: The buffer is aligned for QUERY_SERVICE_CONFIGW; SCM keeps
        // its strings in the caller's allocation for the duration of this call.
        unsafe {
            let ptr = buf.as_mut_ptr().cast::<QUERY_SERVICE_CONFIGW>();
            win(QueryServiceConfigW(
                self.0,
                ptr,
                size_of::<ServiceConfigBuffer>() as u32,
                &mut needed,
            ))
            .context("查询 Windows 服务配置失败")?;
            ensure!(
                read_text((*ptr).lpBinaryPathName)?.eq_ignore_ascii_case(expected)
                    && (*ptr).dwServiceType == SERVICE_WIN32_OWN_PROCESS,
                "已有同名服务，但不属于此安装位置"
            );
            Ok((*ptr).dwStartType)
        }
    }
    fn set_start_type(&self, start: u32) -> Result<()> {
        // SAFETY: only the start type changes. The verified service
        // executable, identity and dependencies are not replaced here.
        win(unsafe {
            ChangeServiceConfigW(
                self.0,
                SERVICE_NO_CHANGE,
                start,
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
        Ok(())
    }
}
fn stage(dir: &Path, file: &Path) -> Result<tempfile::NamedTempFile> {
    let meta = fs::symlink_metadata(file)?;
    ensure!(
        meta.is_file()
            && meta.len() > 0
            && meta.file_attributes() & FILE_ATTRIBUTE_REPARSE_POINT == 0,
        "无效的服务程序文件"
    );
    let mut tmp = tempfile::NamedTempFile::new_in(dir)?;
    io::copy(&mut fs::File::open(file)?, &mut tmp)?;
    tmp.flush()?;
    tmp.as_file().sync_all()?;
    Ok(tmp)
}

/// Exercise the same identity check as the updater, without any mutation
/// rights. This also works on a stopped service when its pipe is absent.
pub fn check_registration() -> Result<()> {
    let manager = Sc::from(unsafe { OpenSCManagerW(null(), null(), SC_MANAGER_CONNECT) })?;
    let service =
        Sc::from(unsafe { OpenServiceW(manager.0, w!("RustWire"), SERVICE_QUERY_CONFIG) })?;
    let file = known(&FOLDERID_ProgramFiles)?.join(BIN);
    let expected = format!("\"{}\" --service", file.to_str().context("服务路径无效")?);
    let start = service.checked_start_type(&expected)?;
    println!(
        "registered=true path_match=true automatic={}",
        start == SERVICE_AUTO_START
    );
    Ok(())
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
fn healthy(s: &rustwire_core::Status, require_current: bool) -> bool {
    let matches = s.version == env!("CARGO_PKG_VERSION") && s.recent_event.is_some();
    let wrote = if matches {
        s.committed_at.is_some_and(|at| at >= s.service_started)
    } else {
        !require_current && s.bounds.is_some()
    };
    s.state == rustwire_core::CaptureState::Active && s.generation > 0 && !s.store_error && wrote
}

fn wait_for_rpc(require_current: bool) -> Result<()> {
    let deadline = Instant::now() + Duration::from_secs(15);
    while Instant::now() < deadline {
        if let Ok(rustwire_core::Reply::Status(s)) =
            rustwire_ipc::call(rustwire_core::Request::Status)
            && healthy(&s, require_current)
        {
            return Ok(());
        }
        std::thread::sleep(Duration::from_millis(300));
    }
    bail!("服务管道或历史写入检查未通过")
}

// SCM is injected here so all binary/data restoration paths can be exercised
// in an ordinary test process without controlling an installed service.
fn transition(
    program: &Path,
    data: &Path,
    incoming: tempfile::NamedTempFile,
    op: Operation,
    stop: impl Fn() -> Result<()>,
    launch: impl Fn() -> Result<()>,
    recover: impl Fn() -> Result<()>,
) -> Result<()> {
    let exe = program.join(BIN);
    let old = program.join(PREVIOUS);
    let previous = stage(program, &exe)?;
    let prior_backup = old
        .try_exists()?
        .then(|| stage(program, &old))
        .transpose()?;
    stop()?;
    let target = (op == Operation::Rollback).then(|| incoming.path());
    let switch = match rustwire_storage::Activation::prepare(data, target) {
        Ok(s) => s,
        Err(err) => {
            recover().context("准备数据失败且未能恢复原服务状态")?;
            bail!("未更换程序，已恢复原服务状态：{err:#}")
        }
    };
    let mut rotated = false;
    let update = (|| -> Result<()> {
        replace(&exe, incoming)?;
        launch()?;
        // Retain previous until its persistent copy and data reference
        // have both been confirmed. A failed bind must roll back too.
        replace(&old, stage(program, previous.path())?)?;
        rotated = true;
        if let Some(switch) = &switch {
            switch.bind_previous(&old)?;
        }
        Ok(())
    })();
    if let Err(reason) = update {
        stop()?;
        if let Some(switch) = switch {
            switch
                .undo()
                .context("上版数据恢复失败，未启动不配对的程序")?;
        }
        replace(&exe, previous)?;
        let restore_backup = if rotated {
            match prior_backup {
                Some(image) => replace(&old, image),
                None => remove(&old),
            }
        } else {
            Ok(())
        };
        recover().context("上版服务状态恢复失败")?;
        restore_backup.context("已恢复程序和历史，但回退程序备份未还原")?;
        bail!("版本切换失败，已恢复原程序与历史：{reason:#}")
    }
    Ok(())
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
                let start_type = s.checked_start_type(&command)?;
                Some((s, start_type))
            }
            Err(e) if e.raw_os_error() == Some(ERROR_SERVICE_DOES_NOT_EXIST as i32) => None,
            Err(e) => return Err(e.into()),
        };
    if op == Operation::Uninstall {
        let Some((s, _)) = existing else {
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
    if let Some((s, start_type)) = existing {
        let was_running = s.state()? == SERVICE_RUNNING;
        let changed = std::cell::Cell::new(false);
        transition(
            &program,
            &data,
            incoming,
            op,
            || s.stop(),
            || {
                if start_type != SERVICE_AUTO_START {
                    s.set_start_type(SERVICE_AUTO_START)?;
                    changed.set(true);
                }
                s.start()?;
                wait_for_rpc(op == Operation::Install)
            },
            || {
                let result = if was_running { s.start() } else { Ok(()) };
                if changed.get() {
                    s.set_start_type(start_type)?;
                }
                result
            },
        )?;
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
        let mut switch = None;
        let result = win(unsafe {
            ChangeServiceConfig2W(
                s.0,
                SERVICE_CONFIG_FAILURE_ACTIONS,
                (&recovery as *const SERVICE_FAILURE_ACTIONSW).cast(),
            )
        })
        .map_err(anyhow::Error::from)
        .and_then(|_| {
            // Reinstalling after uninstall can also encounter a legacy store.
            switch = rustwire_storage::Activation::prepare(&data, None)?;
            s.start()
        })
        .and_then(|_| wait_for_rpc(true));
        if let Err(e) = result {
            s.stop()?;
            if let Some(switch) = switch {
                switch.undo()?;
            }
            win(unsafe { DeleteService(s.0) })?;
            drop(s);
            remove(&exe)?;
            bail!("新安装未通过启动检查，已撤销服务注册：{e:#}")
        }
    }
    println!("RustWire 服务已启动，自动启动已启用。");
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use rustwire_core::{CaptureState, Status, Tick};
    use rustwire_storage::{Reader, Store};
    use std::cell::Cell;

    #[test]
    fn service_config_fits_scm_byte_limit() {
        assert_eq!(size_of::<ServiceConfigBuffer>(), 8192);
        assert!(align_of::<ServiceConfigBuffer>() >= align_of::<QUERY_SERVICE_CONFIGW>());
    }

    /// Exercises the real SCM marshalling boundary without requesting
    /// SERVICE_STOP, SERVICE_CHANGE_CONFIG or admin access.
    #[test]
    #[ignore = "requires an installed RustWire service; query only"]
    fn read_installed_configuration_as_standard_user() -> Result<()> {
        let manager = Sc::from(unsafe { OpenSCManagerW(null(), null(), SC_MANAGER_CONNECT) })?;
        let service =
            Sc::from(unsafe { OpenServiceW(manager.0, w!("RustWire"), SERVICE_QUERY_CONFIG) })?;
        let file = known(&FOLDERID_ProgramFiles)?.join(BIN);
        let expected = format!("\"{}\" --service", file.to_str().context("invalid path")?);
        let start = service.checked_start_type(&expected)?;
        println!(
            "verified managed executable; automatic={}",
            start == SERVICE_AUTO_START
        );
        ensure!(service.checked_start_type("wrong program").is_err());
        Ok(())
    }

    #[test]
    fn live_counter_is_not_a_disk_commit() {
        let mut s = Status {
            version: env!("CARGO_PKG_VERSION").into(),
            state: CaptureState::Active,
            generation: 10,
            service_started: 500,
            bounds: Some((1, 300)),
            recent_event: Some(0),
            ..Default::default()
        };
        assert!(!healthy(&s, true));
        assert!(!healthy(&s, false));
        s.committed_at = Some(499);
        assert!(!healthy(&s, true));
        s.committed_at = Some(501);
        assert!(healthy(&s, true));
        s.store_error = true;
        assert!(!healthy(&s, true));
        s.version = "0.2.0".into();
        s.store_error = false;
        s.committed_at = None;
        assert!(!healthy(&s, true));
        assert!(healthy(&s, false));
        s.version = env!("CARGO_PKG_VERSION").into();
        s.recent_event = None;
        assert!(!healthy(&s, true));
        assert!(healthy(&s, false));
    }

    #[test]
    fn simulate_service_switch_and_failed_activation_without_scm() {
        let temp = tempfile::tempdir().unwrap();
        let program = temp.path().join("bin");
        let data = temp.path().join("db");
        fs::create_dir(&program).unwrap();
        let exe = program.join(BIN);
        let old = program.join(PREVIOUS);
        let candidate = temp.path().join("candidate.bin");
        fs::write(&exe, b"initial-test-program").unwrap();
        fs::write(&candidate, b"next-test-program").unwrap();
        let write = |at| {
            Store::open(&data)
                .unwrap()
                .record(&Tick {
                    at,
                    state: CaptureState::Active,
                    ..Default::default()
                })
                .unwrap()
        };
        let t = 1_704_067_200;
        let end = || Reader::open(&data).unwrap().bounds().unwrap().unwrap().1;
        write(t);
        let restores = Cell::new(0);
        let recover = || {
            restores.set(restores.get() + 1);
            Ok(())
        };
        let failure = transition(
            &program,
            &data,
            stage(&program, &candidate).unwrap(),
            Operation::Install,
            || Ok(()),
            || {
                assert_eq!(fs::read(&exe).unwrap(), b"next-test-program");
                write(t + 1);
                bail!("no startup acknowledgement")
            },
            recover,
        );
        assert!(failure.is_err());
        assert_eq!(restores.get(), 1);
        assert_eq!(fs::read(&exe).unwrap(), b"initial-test-program");
        assert!(!old.exists());
        assert_eq!(end(), t + 1);

        transition(
            &program,
            &data,
            stage(&program, &candidate).unwrap(),
            Operation::Install,
            || Ok(()),
            || {
                write(t + 2);
                Ok(())
            },
            recover,
        )
        .unwrap();
        assert_eq!(end(), t + 3);
        assert_eq!(fs::read(&old).unwrap(), b"initial-test-program");

        let bad = transition(
            &program,
            &data,
            stage(&program, &candidate).unwrap(),
            Operation::Rollback,
            || Ok(()),
            || panic!("unpaired image launched"),
            recover,
        );
        assert!(bad.is_err());
        assert_eq!(restores.get(), 2);
        assert_eq!(end(), t + 3);
        transition(
            &program,
            &data,
            stage(&program, &old).unwrap(),
            Operation::Rollback,
            || Ok(()),
            || {
                assert_eq!(end(), t + 1);
                Ok(())
            },
            recover,
        )
        .unwrap();
        assert_eq!(fs::read(&exe).unwrap(), b"initial-test-program");
        assert_eq!(fs::read(&old).unwrap(), b"next-test-program");
        assert_eq!(end(), t + 1);

        transition(
            &program,
            &data,
            stage(&program, &old).unwrap(),
            Operation::Rollback,
            || Ok(()),
            || {
                assert_eq!(end(), t + 3);
                Ok(())
            },
            recover,
        )
        .unwrap();
        assert_eq!(fs::read(&exe).unwrap(), b"next-test-program");
        assert_eq!(end(), t + 3);
    }
}
