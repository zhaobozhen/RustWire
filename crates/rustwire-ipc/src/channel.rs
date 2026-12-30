use crate::{security::Descriptor, wide};
use std::{
    io,
    os::windows::io::{AsRawHandle, FromRawHandle, OwnedHandle},
    ptr::{null, null_mut},
    time::{Duration, Instant},
};
use windows_sys::Win32::{
    Foundation::*,
    Storage::FileSystem::*,
    System::{IO::*, Pipes::*, Threading::*},
};

pub struct Channel {
    pipe: OwnedHandle,
    event: OwnedHandle,
}
fn owned(h: HANDLE) -> io::Result<OwnedHandle> {
    if h.is_null() || h == INVALID_HANDLE_VALUE {
        return Err(io::Error::last_os_error());
    }
    // SAFETY: Only handles returned by CreateFile/CreateEvent/CreateNamedPipe.
    Ok(unsafe { OwnedHandle::from_raw_handle(h) })
}
impl Channel {
    fn new(pipe: OwnedHandle) -> io::Result<Self> {
        let event = owned(unsafe { CreateEventW(null(), 1, 0, null()) })?;
        Ok(Self { pipe, event })
    }
    pub fn server(path: &str, acl: &Descriptor, first: bool) -> io::Result<Self> {
        let mode = PIPE_ACCESS_DUPLEX
            | FILE_FLAG_OVERLAPPED
            | if first {
                FILE_FLAG_FIRST_PIPE_INSTANCE
            } else {
                0
            };
        let pipe = owned(unsafe {
            CreateNamedPipeW(
                wide(path).as_ptr(),
                mode,
                PIPE_TYPE_BYTE | PIPE_REJECT_REMOTE_CLIENTS,
                4,
                65536,
                8192,
                1000,
                &acl.attributes(),
            )
        })?;
        Self::new(pipe)
    }
    pub fn client(path: &str, expected: u32) -> io::Result<Self> {
        let name = wide(path);
        let open = || {
            owned(unsafe {
                CreateFileW(
                    name.as_ptr(),
                    FILE_READ_DATA | FILE_WRITE_DATA | FILE_READ_ATTRIBUTES | SYNCHRONIZE,
                    0,
                    null(),
                    OPEN_EXISTING,
                    FILE_FLAG_OVERLAPPED | SECURITY_SQOS_PRESENT | SECURITY_IDENTIFICATION,
                    null_mut(),
                )
            })
        };
        // A subscription legitimately holds a worker for up to 1.5 s.
        // WaitNamedPipe does not reserve the next instance, so a competing
        // client can win between wait and open. One bounded deadline, only
        // before sending anything: never replay a request or a mutation.
        let deadline = Instant::now() + Duration::from_millis(2500);
        let pipe = loop {
            match open() {
                Ok(pipe) => break pipe,
                Err(e) if e.raw_os_error() == Some(ERROR_PIPE_BUSY as i32) => {
                    let left = deadline.saturating_duration_since(Instant::now());
                    if left.is_zero() {
                        return Err(io::ErrorKind::TimedOut.into());
                    }
                    // Win32 interprets zero as the server default, not a poll.
                    let wait_ms = left.as_millis().max(1) as u32;
                    if unsafe { WaitNamedPipeW(name.as_ptr(), wait_ms) } == 0 {
                        return Err(io::Error::last_os_error());
                    }
                }
                Err(e) => return Err(e),
            }
        };
        let mut pid = 0;
        if unsafe { GetNamedPipeServerProcessId(pipe.as_raw_handle(), &mut pid) } == 0
            || pid != expected
        {
            return Err(io::Error::new(
                io::ErrorKind::PermissionDenied,
                "服务进程与 SCM 不一致",
            ));
        }
        Self::new(pipe)
    }
    fn io(
        &self,
        timeout: Duration,
        start: impl FnOnce(HANDLE, *mut OVERLAPPED) -> i32,
    ) -> io::Result<usize> {
        let event = self.event.as_raw_handle();
        let pipe = self.pipe.as_raw_handle();
        let mut ov = OVERLAPPED {
            hEvent: event,
            ..Default::default()
        };
        // SAFETY: One operation at a time per endpoint. Even on timeout we
        // cancel and await completion before dropping OVERLAPPED or the buffer.
        unsafe {
            if ResetEvent(event) == 0 {
                return Err(io::Error::last_os_error());
            }
            let mut n = 0;
            if start(pipe, &mut ov) == 0 {
                match GetLastError() {
                    ERROR_PIPE_CONNECTED => return Ok(0),
                    ERROR_IO_PENDING => {
                        if WaitForSingleObject(event, timeout.as_millis().min(30000) as u32)
                            != WAIT_OBJECT_0
                        {
                            CancelIoEx(pipe, &ov);
                            GetOverlappedResult(pipe, &ov, &mut n, 1);
                            return Err(io::ErrorKind::TimedOut.into());
                        }
                    }
                    code => return Err(io::Error::from_raw_os_error(code as i32)),
                }
            }
            if GetOverlappedResult(pipe, &ov, &mut n, 1) == 0 {
                return Err(io::Error::last_os_error());
            }
            Ok(n as usize)
        }
    }
    pub fn connect(&self) -> io::Result<()> {
        self.io(Duration::from_millis(950), |p, ov| unsafe {
            ConnectNamedPipe(p, ov)
        })?;
        Ok(())
    }
    pub fn disconnect(&self) {
        unsafe {
            DisconnectNamedPipe(self.pipe.as_raw_handle());
        }
    }
    pub fn read(&self, mut buf: &mut [u8], timeout: Duration) -> io::Result<()> {
        let start = Instant::now();
        while !buf.is_empty() {
            let left = timeout
                .checked_sub(start.elapsed())
                .ok_or(io::ErrorKind::TimedOut)?;
            let n = self.io(left, |p, ov| unsafe {
                ReadFile(p, buf.as_mut_ptr(), buf.len() as u32, null_mut(), ov)
            })?;
            if n == 0 {
                return Err(io::ErrorKind::UnexpectedEof.into());
            }
            buf = &mut buf[n..]
        }
        Ok(())
    }
    pub fn write(&self, buf: &[u8], timeout: Duration) -> io::Result<()> {
        let n = self.io(timeout, |p, ov| unsafe {
            WriteFile(p, buf.as_ptr(), buf.len() as u32, null_mut(), ov)
        })?;
        if n != buf.len() {
            return Err(io::ErrorKind::WriteZero.into());
        }
        Ok(())
    }
}
