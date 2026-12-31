//! A local, versioned, one-request-per-connection protocol. No path or SQL RPC.
use crate::channel;
pub use crate::security;
use anyhow::{Context, Result, bail, ensure};
use channel::Channel;
use rustwire_core::{Reply, Request};
use serde::{Serialize, de::DeserializeOwned};
use std::{
    io,
    ptr::null,
    sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
    },
    thread::{self, JoinHandle},
    time::Duration,
};
use windows_sys::{
    Win32::{Foundation::*, System::Services::*},
    core::w,
};

const PIPE: &str = r"\\.\pipe\RustWire.Local";
pub const VERSION: u16 = 1;
const REQUEST_LIMIT: usize = 8192;
const REPLY_LIMIT: usize = 4 * 1024 * 1024;
const HEADER: usize = 12;
const TIMEOUT: Duration = Duration::from_secs(3);

pub fn wide(s: &str) -> Vec<u16> {
    s.encode_utf16().chain([0]).collect()
}
fn header(size: usize) -> [u8; HEADER] {
    let mut out = [0; HEADER];
    out[..4].copy_from_slice(b"RWIR");
    out[4..6].copy_from_slice(&VERSION.to_le_bytes());
    out[8..].copy_from_slice(&(size as u32).to_le_bytes());
    out
}
fn length(h: [u8; HEADER], max: usize) -> Result<usize> {
    ensure!(
        &h[..4] == b"RWIR" && h[6..8] == [0, 0],
        "服务响应格式不兼容"
    );
    ensure!(
        u16::from_le_bytes([h[4], h[5]]) == VERSION,
        "服务协议版本不兼容，请将服务与桌面端更新至同一版本"
    );
    let n = u32::from_le_bytes(h[8..].try_into().unwrap()) as usize;
    ensure!(n > 0 && n <= max, "管道消息长度无效");
    Ok(n)
}
fn send<T: Serialize>(ch: &Channel, data: &T, limit: usize) -> Result<()> {
    let bytes = serde_json::to_vec(data)?;
    ensure!(bytes.len() <= limit, "消息太大，请缩短时间范围");
    ch.write(&header(bytes.len()), TIMEOUT)?;
    ch.write(&bytes, TIMEOUT)?;
    Ok(())
}
fn receive<T: DeserializeOwned>(ch: &Channel, limit: usize, wait: Duration) -> Result<T> {
    let mut h = [0; HEADER];
    ch.read(&mut h, wait)?;
    let mut bytes = vec![0; length(h, limit)?];
    ch.read(&mut bytes, TIMEOUT)?;
    serde_json::from_slice(&bytes).context("无法读取本机协议")
}

pub fn service_pid() -> io::Result<u32> {
    // SAFETY: Neither service configuration nor process memory is accessed.
    unsafe {
        let manager = OpenSCManagerW(null(), null(), SC_MANAGER_CONNECT);
        if manager.is_null() {
            return Err(io::Error::last_os_error());
        }
        let service = OpenServiceW(manager, w!("RustWire"), SERVICE_QUERY_STATUS);
        let error = io::Error::last_os_error();
        CloseServiceHandle(manager);
        if service.is_null() {
            return Err(error);
        }
        let mut status = SERVICE_STATUS_PROCESS::default();
        let mut needed = 0;
        let ok = QueryServiceStatusEx(
            service,
            SC_STATUS_PROCESS_INFO,
            (&mut status as *mut SERVICE_STATUS_PROCESS).cast(),
            size_of_val(&status) as u32,
            &mut needed,
        );
        let err = io::Error::last_os_error();
        CloseServiceHandle(service);
        if ok == 0 {
            return Err(err);
        }
        if status.dwCurrentState != SERVICE_RUNNING || status.dwProcessId == 0 {
            return Err(io::Error::from_raw_os_error(
                ERROR_SERVICE_NOT_ACTIVE as i32,
            ));
        }
        Ok(status.dwProcessId)
    }
}
pub fn call(req: Request) -> Result<Reply> {
    let pid = service_pid().context("RustWire 服务未安装或尚未运行")?;
    exchange(PIPE, pid, req)
}
fn exchange(path: &str, expected: u32, req: Request) -> Result<Reply> {
    req.validate()?;
    let ch = Channel::client(path, expected)?;
    send(&ch, &req, REQUEST_LIMIT)?;
    let reply = receive::<Reply>(&ch, REPLY_LIMIT, Duration::from_secs(14))?;
    ch.write(&[1], TIMEOUT)?;
    if let Reply::Error(reason) = reply {
        bail!("{reason}")
    }
    Ok(reply)
}
pub struct Server {
    stop: Arc<AtomicBool>,
    threads: Vec<JoinHandle<()>>,
}

type Handler = Arc<dyn Fn(Request) -> Reply + Send + Sync>;
impl Server {
    pub fn start(owner: &str, handler: Handler) -> Result<Self> {
        Self::bind(PIPE, owner, 4, handler)
    }
    fn bind(path: &str, owner: &str, workers: usize, handler: Handler) -> Result<Self> {
        let mut this = Self {
            stop: Default::default(),
            threads: Vec::new(),
        };
        let acl = security::pipe_security(owner, path != PIPE)?;
        for n in 0..workers {
            let ch = Channel::server(path, &acl, n == 0)?;
            let stop = this.stop.clone();
            let handler = handler.clone();
            this.threads
                .push(
                    thread::Builder::new()
                        .name("rustwire-rpc".into())
                        .spawn(move || {
                            while !stop.load(Ordering::Relaxed) {
                                if ch.connect().is_ok() {
                                    let _ = respond(&ch, &handler);
                                }
                                ch.disconnect();
                            }
                        })?,
                );
        }
        Ok(this)
    }
}
impl Drop for Server {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::Relaxed);
        for thread in self.threads.drain(..) {
            let _ = thread.join();
        }
    }
}
fn respond(ch: &Channel, handler: &Handler) -> Result<()> {
    let req = receive::<Request>(ch, REQUEST_LIMIT, TIMEOUT).and_then(|r| {
        r.validate()?;
        Ok(r)
    });
    let reply = match req {
        Ok(request) => handler(request),
        Err(_) => Reply::Error("协议版本、操作或长度不兼容，请检查服务与客户端版本".into()),
    };
    send(ch, &reply, REPLY_LIMIT)?;
    // A bounded ACK prevents DisconnectNamedPipe discarding a buffered reply
    // and avoids an unbounded FlushFileBuffers on a stalled client.
    ch.read(&mut [0], Duration::from_secs(1))?;
    Ok(())
}

/// A test can only bind a fresh process-local name, never the real service.
/// The same PID and frame checks run on every exchange, including reconnects.
pub struct TestLink {
    path: String,
    handler: Handler,
    server: std::sync::Mutex<Option<Server>>,
}

impl TestLink {
    pub fn start(handler: Handler) -> Result<Self> {
        static SEQUENCE: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);
        let path = format!(
            r"\\.\pipe\RustWire.Isolated.{}.{}",
            std::process::id(),
            SEQUENCE.fetch_add(1, Ordering::Relaxed)
        );
        let link = Self {
            path,
            handler,
            server: Default::default(),
        };
        link.connect()?;
        Ok(link)
    }
    pub fn call(&self, request: Request) -> Result<Reply> {
        exchange(&self.path, std::process::id(), request)
    }
    #[cfg(feature = "test-link")]
    pub fn disconnect(&self) {
        drop(self.server.lock().unwrap_or_else(|e| e.into_inner()).take());
    }
    pub fn connect(&self) -> Result<()> {
        let mut server = self.server.lock().unwrap_or_else(|e| e.into_inner());
        ensure!(server.is_none(), "测试管道已启用");
        *server = Some(Server::bind(
            &self.path,
            &security::current_sid()?,
            4,
            self.handler.clone(),
        )?);
        Ok(())
    }
}

pub fn roundtrip(handler: Handler, requests: Vec<Request>) -> Result<Vec<Reply>> {
    let link = TestLink::start(handler)?;
    requests.into_iter().map(|q| link.call(q)).collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn lengths_rejected_before_allocation() {
        for size in [0, REQUEST_LIMIT + 1, u32::MAX as usize] {
            assert!(length(header(size), REQUEST_LIMIT).is_err())
        }
        let mut h = header(3);
        h[4] = 22;
        assert!(length(h, 100).is_err());
        assert!(serde_json::from_str::<Request>(r#"{"DeleteFile":{"path":"anything"}}"#).is_err());
    }
    #[test]
    fn a_busy_subscription_does_not_drop_other_one_shot_requests() {
        use std::sync::{Barrier, atomic::AtomicUsize, mpsc::sync_channel};
        // One worker, one healthy long poll and multiple readers competing
        // for the next available slot. No access to the installed monitor.
        let name = format!(r"\\.\pipe\RustWire.Busy.{}", std::process::id());
        let (ready, entered) = sync_channel(1);
        let total = Arc::new(AtomicUsize::new(0));
        let processed = total.clone();
        let _server = Server::bind(
            &name,
            &security::current_sid().unwrap(),
            1,
            Arc::new(move |req| {
                processed.fetch_add(1, Ordering::Relaxed);
                if matches!(req, Request::Subscribe { .. }) {
                    ready.send(()).unwrap();
                    thread::sleep(Duration::from_millis(1120));
                } else {
                    thread::sleep(Duration::from_millis(35));
                }
                Reply::Coverage(vec![])
            }),
        )
        .unwrap();
        let pid = std::process::id();
        let start = Barrier::new(6);
        thread::scope(|s| {
            let listener = s.spawn(|| exchange(&name, pid, Request::Subscribe { after: 0 }));
            entered.recv_timeout(Duration::from_secs(2)).unwrap();
            let attempts = (0..6)
                .map(|_| {
                    s.spawn(|| {
                        start.wait();
                        exchange(&name, pid, Request::Status)
                    })
                })
                .collect::<Vec<_>>();
            listener.join().unwrap().unwrap();
            for result in attempts {
                result.join().unwrap().unwrap();
            }
        });
        assert_eq!(total.load(Ordering::Relaxed), 7);
    }
    #[test]
    fn waiting_for_a_pipe_has_an_absolute_timeout() {
        let name = format!(r"\\.\pipe\RustWire.Timeout.{}", std::process::id());
        let acl = security::pipe_security(&security::current_sid().unwrap(), true).unwrap();
        let _server = Channel::server(&name, &acl, true).unwrap();
        let first = Channel::client(&name, std::process::id()).unwrap();
        let now = std::time::Instant::now();
        let error = Channel::client(&name, std::process::id())
            .err()
            .expect("one instance only");
        assert!(
            matches!(error.raw_os_error(),Some(code) if code==ERROR_SEM_TIMEOUT as i32)
                || error.kind() == io::ErrorKind::TimedOut
        );
        assert!(now.elapsed() < Duration::from_secs(5));
        drop(first);
    }
    #[test]
    fn isolated_frames() {
        let replies = roundtrip(
            Arc::new(|_| Reply::Coverage(vec![(1, 2); 10000])),
            vec![Request::Status, Request::Coverage],
        )
        .unwrap();
        assert_eq!(replies.len(), 2);
        assert!(matches!(&replies[0],Reply::Coverage(v) if v.len()==10000));
    }
    #[test]
    fn wrong_server_pid_and_unauthorized_sid_are_rejected() {
        let path = format!(r"\\.\pipe\RustWire.AclTest.{}", std::process::id());
        let guard = security::pipe_security(&security::current_sid().unwrap(), true).unwrap();
        let server = Channel::server(&path, &guard, true).unwrap();
        let e = Channel::client(&path, 0)
            .err()
            .expect("must authenticate server pid");
        assert_eq!(e.kind(), io::ErrorKind::PermissionDenied);
        drop(server);
        if security::current_sid().unwrap() != "S-1-5-18" {
            let acl = security::Descriptor::from_sddl("D:P(A;;GA;;;SY)").unwrap();
            let server = Channel::server(&path, &acl, true).unwrap();
            let err = Channel::client(&path, std::process::id())
                .err()
                .expect("only SYSTEM is listed");
            assert_eq!(err.raw_os_error(), Some(ERROR_ACCESS_DENIED as i32));
            drop(server);
        }
    }

    #[test]
    fn malformed_requests_do_not_poison_future_connections() {
        let path = format!(r"\\.\pipe\RustWire.FrameTest.{}", std::process::id());
        let _server = Server::bind(
            &path,
            &security::current_sid().unwrap(),
            2,
            Arc::new(|_| Reply::Coverage(vec![])),
        )
        .unwrap();
        let pid = std::process::id();
        for mode in 0..3 {
            let ch = Channel::client(&path, pid).unwrap();
            let mut h = header(REQUEST_LIMIT + 1);
            if mode == 1 {
                h[4] = 100;
            }
            if mode == 2 {
                send(&ch, &"UnknownOperation", REQUEST_LIMIT).unwrap();
            } else {
                ch.write(&h, TIMEOUT).unwrap();
            }
            let msg = receive::<Reply>(&ch, REPLY_LIMIT, TIMEOUT).unwrap();
            ch.write(&[1], TIMEOUT).unwrap();
            assert!(matches!(msg, Reply::Error(_)));
        }
        let _ = Channel::client(&path, pid).unwrap(); // disconnect before request
        assert!(matches!(
            exchange(&path, pid, Request::Status).unwrap(),
            Reply::Coverage(_)
        ));
    }
    #[test]
    fn sid_is_not_an_sddl_fragment() {
        assert!(security::pipe_security("S-1-5-18)(A;;GA;;;WD", false).is_err());
        assert!(security::pipe_security(&security::current_sid().unwrap(), false).is_ok());
    }
}
