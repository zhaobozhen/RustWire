use super::{engine, manager};
use anyhow::Result;
use std::ffi::c_void;
use std::{
    io,
    ptr::{null, null_mut},
    sync::{
        Arc,
        atomic::{AtomicBool, AtomicPtr, Ordering},
    },
};
use windows_sys::{
    Win32::{Foundation::*, System::Services::*},
    core::w,
};

static STOP: AtomicBool = AtomicBool::new(false);
static HANDLE: AtomicPtr<c_void> = AtomicPtr::new(null_mut());
fn status(state: u32, exit: u32) {
    let handle = HANDLE.load(Ordering::Acquire);
    if handle.is_null() {
        return;
    }
    let pending = matches!(state, SERVICE_START_PENDING | SERVICE_STOP_PENDING);
    let s = SERVICE_STATUS {
        dwServiceType: SERVICE_WIN32_OWN_PROCESS,
        dwCurrentState: state,
        dwControlsAccepted: if state == SERVICE_RUNNING {
            SERVICE_ACCEPT_STOP | SERVICE_ACCEPT_SHUTDOWN
        } else {
            0
        },
        dwWin32ExitCode: exit,
        dwServiceSpecificExitCode: 0,
        dwCheckPoint: u32::from(pending),
        dwWaitHint: if pending { 25000 } else { 0 },
    };
    // SAFETY: The status handle is provided by the registered SCM handler.
    unsafe {
        SetServiceStatus(handle, &s);
    }
}
unsafe extern "system" fn control(
    action: u32,
    _event: u32,
    _data: *mut c_void,
    _ctx: *mut c_void,
) -> u32 {
    match action {
        SERVICE_CONTROL_STOP | SERVICE_CONTROL_SHUTDOWN => {
            status(SERVICE_STOP_PENDING, 0);
            STOP.store(true, Ordering::Release);
            0
        }
        SERVICE_CONTROL_INTERROGATE => 0,
        _ => ERROR_CALL_NOT_IMPLEMENTED,
    }
}
fn run() -> Result<()> {
    let (root, owner) = manager::service_data()?;
    let state = Arc::new(engine::Shared::new(root));
    let handler = state.clone();
    let _server = rustwire_ipc::Server::start(&owner, Arc::new(move |r| handler.reply(r)))?;
    engine::run(state, &STOP, || status(SERVICE_RUNNING, 0))
}
unsafe extern "system" fn entry(_argc: u32, _argv: *mut *mut u16) {
    let address = unsafe { RegisterServiceCtrlHandlerExW(w!("RustWire"), Some(control), null()) };
    if address.is_null() {
        return;
    }
    HANDLE.store(address, Ordering::Release);
    status(SERVICE_START_PENDING, 0);
    let result = std::panic::catch_unwind(run);
    let code = if matches!(result, Ok(Ok(()))) {
        0
    } else {
        ERROR_GEN_FAILURE
    };
    status(SERVICE_STOPPED, code);
    HANDLE.store(null_mut(), Ordering::Release);
}

pub fn start() -> Result<()> {
    let mut name = rustwire_ipc::wide("RustWire");
    let table = [
        SERVICE_TABLE_ENTRYW {
            lpServiceName: name.as_mut_ptr(),
            lpServiceProc: Some(entry),
        },
        SERVICE_TABLE_ENTRYW::default(),
    ];
    if unsafe { StartServiceCtrlDispatcherW(table.as_ptr()) } == 0 {
        return Err(io::Error::last_os_error().into());
    }
    Ok(())
}
