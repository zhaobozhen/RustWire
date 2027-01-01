//! Dedicated manifested ETW session. No NT Kernel Logger control or shared logger names.
use crate::process::{Lifetime, seconds};
use rustwire_core::{Bytes, CaptureState, Endpoints, Process};
use std::{
    collections::HashMap,
    mem::size_of,
    net::{IpAddr, SocketAddr},
    ptr::{null, null_mut},
    sync::{Arc, Mutex},
    thread::{self, JoinHandle},
};
use windows_sys::{
    Win32::{Foundation::*, System::Diagnostics::Etw::*},
    core::{GUID, w},
};

const DNS: GUID = GUID::from_u128(0x1c95126e_7eea_49a9_a3fe_a378b03ddb4d);
const NETWORK: GUID = GUID::from_u128(0x7dd42a49_5329_4832_8dfd_43d979153a88);
const PROCESS: GUID = GUID::from_u128(0x22fb2cd6_0e7b_422b_a0c7_2fad1fd0e716);
// For a burst, use only the spare buckets already allocated for the
// ordinary 64K budget. Neither reserve nor grow the table beyond that point.
const BASE_KEYS: usize = 65_536;
const MAX_KEYS: usize = 98_304;

fn same(a: GUID, b: GUID) -> bool {
    a.data1 == b.data1 && a.data2 == b.data2 && a.data3 == b.data3 && a.data4 == b.data4
}
#[derive(Eq, PartialEq, Hash, Clone, Copy)]
pub(super) struct Key {
    pub at: i64,
    pub pid: u32,
    pub endpoints: Endpoints,
    generation: u64,
}
#[derive(Default)]
pub(super) struct Pending {
    pub traffic: HashMap<Key, (u64, Bytes)>,
    pub processes: Vec<Lifetime>,
    pub names: Vec<rustwire_core::Alias>,
    births: HashMap<u32, u64>,
    pub lost: u64,
    pub loopback: Bytes,
}

fn decode(id: u16, buf: &[u8]) -> Option<(u32, Endpoints, Bytes)> {
    let (protocol, ipv6, send) = match id {
        10 | 11 => (6, false, id == 10),
        26 | 27 => (6, true, id == 26),
        42 | 43 => (17, false, id == 42),
        58 | 59 => (17, true, id == 58),
        _ => return None,
    };
    let n = if ipv6 { 16 } else { 4 };
    let pid = u32::from_le_bytes(buf.get(0..4)?.try_into().ok()?);
    let size = u64::from(u32::from_le_bytes(buf.get(4..8)?.try_into().ok()?));
    let endpoint = |i: usize| -> Option<SocketAddr> {
        let bytes = buf.get(8 + i * n..8 + (i + 1) * n)?;
        let ip = if ipv6 {
            IpAddr::from(<[u8; 16]>::try_from(bytes).ok()?)
        } else {
            IpAddr::from(<[u8; 4]>::try_from(bytes).ok()?)
        };
        let p = 8 + 2 * n + i * 2;
        let port = u16::from_be_bytes(buf.get(p..p + 2)?.try_into().ok()?);
        Some(SocketAddr::new(ip, port))
    };
    let (dst, src) = (endpoint(0)?, endpoint(1)?);
    let (local, remote, bytes) = if send {
        (src, dst, Bytes { rx: 0, tx: size })
    } else if protocol == 6 {
        // The manifested TCP receive provider reports socket orientation:
        // daddr/dport remain the peer. UDP receive uses packet orientation.
        // Verified using different source/destination ports on one local NIC.
        (src, dst, Bytes { rx: size, tx: 0 })
    } else {
        (dst, src, Bytes { rx: size, tx: 0 })
    };
    Some((
        pid,
        Endpoints {
            protocol,
            local,
            remote,
        },
        bytes,
    ))
}

fn property(record: &EVENT_RECORD, name: *const u16) -> Option<Vec<u8>> {
    let field = PROPERTY_DATA_DESCRIPTOR {
        PropertyName: name as u64,
        ArrayIndex: u32::MAX,
        Reserved: 0,
    };
    let mut len = 0;
    // SAFETY: record is valid only while in the ETW callback; names are static wide strings.
    unsafe {
        if TdhGetPropertySize(record, 0, null(), 1, &field, &mut len) != 0
            || len == 0
            || len > 65536
        {
            return None;
        }
        let mut data = vec![0; len as usize];
        (TdhGetProperty(record, 0, null(), 1, &field, len, data.as_mut_ptr()) == 0).then_some(data)
    }
}
fn dns(record: &EVENT_RECORD) -> Option<Vec<rustwire_core::Alias>> {
    let field =
        |key| -> Option<u32> { Some(u32::from_le_bytes(property(record, key)?.try_into().ok()?)) };
    if field(w!("QueryStatus"))? != 0 || !matches!(field(w!("QueryType"))?, 1 | 28) {
        return None;
    }
    let text = |key| -> Option<String> {
        let bytes = property(record, key)?;
        if bytes.len() > 16 * 1024 {
            return None;
        }
        String::from_utf16(
            &bytes
                .as_chunks::<2>()
                .0
                .iter()
                .map(|v| u16::from_le_bytes(*v))
                .take_while(|u| *u != 0)
                .collect::<Vec<_>>(),
        )
        .ok()
    };
    let name = text(w!("QueryName"))?;
    let result = text(w!("QueryResults"))?;
    Some(aliases(
        &name,
        &result,
        seconds(record.EventHeader.TimeStamp as u64),
    ))
}

fn aliases(name: &str, answers: &str, seen: i64) -> Vec<rustwire_core::Alias> {
    let name = name.trim_end_matches('.').to_lowercase();
    if name.is_empty()
        || name.len() > 253
        || name.parse::<IpAddr>().is_ok()
        || name.split('.').any(|s| {
            s.is_empty()
                || s.len() > 63
                || !s
                    .chars()
                    .all(|c| c.is_alphanumeric() || c == '-' || c == '_')
        })
    {
        return vec![];
    }
    answers
        .split([';', ',', ' '])
        .filter_map(|s| s.trim().parse::<IpAddr>().ok())
        .map(|ip| ip.to_canonical())
        .filter(|ip| !ip.is_loopback() && !ip.is_unspecified())
        .take(32)
        .map(|ip| rustwire_core::Alias {
            ip,
            name: name.clone(),
            seen,
        })
        .collect()
}

fn lifetime(record: &EVENT_RECORD) -> Option<Lifetime> {
    let pid = u32::from_le_bytes(property(record, w!("ProcessID"))?.try_into().ok()?);
    let created = u64::from_le_bytes(property(record, w!("CreateTime"))?.try_into().ok()?);
    let exited = if record.EventHeader.EventDescriptor.Id == 2 {
        Some(record.EventHeader.TimeStamp as u64)
    } else {
        None
    };
    let text = property(record, w!("ImageName")).unwrap_or_default();
    let units: Vec<_> = text
        .as_chunks::<2>()
        .0
        .iter()
        .map(|c| u16::from_le_bytes(*c))
        .take_while(|u| *u != 0)
        .collect();
    Some(Lifetime {
        process: Process {
            pid,
            created,
            path: String::from_utf16_lossy(&units),
        },
        exited,
    })
}
type Shared = Arc<Mutex<Pending>>;
unsafe extern "system" fn record(raw: *mut EVENT_RECORD) {
    // SAFETY: ProcessTrace calls this synchronously with Context supplied in
    // OpenTraceW. The owning Arc stays on the consumer thread until it returns.
    if raw.is_null() {
        return;
    }
    let rec = unsafe { &*raw };
    if rec.UserContext.is_null() {
        return;
    }
    let buffer = unsafe { &*rec.UserContext.cast::<Mutex<Pending>>() };
    let header = rec.EventHeader;
    let id = header.EventDescriptor.Id;
    if same(header.ProviderId, DNS) && id == 3008 {
        let completed = dns(rec).unwrap_or_default();
        let mut p = buffer.lock().unwrap_or_else(|e| e.into_inner());
        if p.names.len() + completed.len() <= 4096 {
            p.names.extend(completed)
        }
        return;
    }
    if same(header.ProviderId, PROCESS) && matches!(id, 1 | 2) {
        if let Some(life) = lifetime(rec) {
            let mut p = buffer.lock().unwrap_or_else(|e| e.into_inner());
            if p.processes.len() < 16384 {
                p.births.insert(life.process.pid, life.process.created);
                p.processes.push(life);
            } else {
                p.lost += 1
            }
        }
        return;
    }
    if !same(header.ProviderId, NETWORK) || !matches!(id, 10 | 11 | 26 | 27 | 42 | 43 | 58 | 59) {
        return;
    }
    let decoded = if rec.UserData.is_null() || header.EventDescriptor.Version != 0 {
        None
    } else {
        // SAFETY: UserData is owned by ETW throughout this callback.
        let buf = unsafe {
            std::slice::from_raw_parts(rec.UserData.cast::<u8>(), rec.UserDataLength as usize)
        };
        decode(id, buf)
    };
    let Some((pid, endpoints, bytes)) = decoded else {
        buffer.lock().unwrap_or_else(|e| e.into_inner()).lost += 1;
        return;
    };
    if bytes.total() == 0 {
        return;
    }
    let local_only = endpoints.loopback();
    let mut data = buffer.lock().unwrap_or_else(|e| e.into_inner());
    if local_only {
        if data.loopback.add(bytes).is_err() {
            data.lost += 1
        }
        return;
    }
    let when = header.TimeStamp as u64;
    let generation = data.births.get(&pid).copied().unwrap_or(0);
    let k = Key {
        at: seconds(when),
        pid,
        endpoints,
        generation,
    };
    let value = if data.traffic.len() >= BASE_KEYS
        && (data.traffic.len() >= MAX_KEYS || data.traffic.len() == data.traffic.capacity())
    {
        let Some(existing) = data.traffic.get_mut(&k) else {
            data.lost += 1;
            return;
        };
        existing
    } else {
        data.traffic.entry(k).or_insert((when, Bytes::default()))
    };
    if value.1.add(bytes).is_err() {
        data.lost += 1
    }
}

#[repr(C)]
struct Properties {
    props: EVENT_TRACE_PROPERTIES,
    name: [u16; 256],
    file: [u16; 260],
}
impl Properties {
    fn new() -> Self {
        let mut p = Self {
            props: EVENT_TRACE_PROPERTIES::default(),
            name: [0; 256],
            file: [0; 260],
        };
        p.props.Wnode.BufferSize = size_of::<Self>() as u32;
        p.props.Wnode.Flags = WNODE_FLAG_TRACED_GUID;
        p.props.Wnode.ClientContext = 1;
        p.props.LoggerNameOffset = std::mem::offset_of!(Self, name) as u32;
        p.props.LogFileMode = EVENT_TRACE_REAL_TIME_MODE | EVENT_TRACE_INDEPENDENT_SESSION_MODE;
        p.props.BufferSize = 64;
        p.props.MinimumBuffers = 8;
        p.props.MaximumBuffers = 128;
        p.props.FlushTimer = 1;
        p
    }
}
fn error(code: u32) -> CaptureState {
    match code {
        ERROR_ACCESS_DENIED | ERROR_PRIVILEGE_NOT_HELD => CaptureState::MissingPrivilege,
        ERROR_NO_SYSTEM_RESOURCES => CaptureState::SessionLimit,
        _ => CaptureState::Failure(code),
    }
}
pub(super) struct Trace {
    control: Option<CONTROLTRACE_HANDLE>,
    spare: Pending,
    consumer: Option<PROCESSTRACE_HANDLE>,
    thread: Option<JoinHandle<u32>>,
    buffer: Shared,
    lost: u64,
    pub process_events: bool,
    pub dns_available: bool,
}
impl Trace {
    pub fn start() -> Result<Self, CaptureState> {
        let mut properties = Properties::new();
        let mut name: Vec<_> = format!("RustWire.Network.{}\0", std::process::id())
            .encode_utf16()
            .collect();
        let mut control = CONTROLTRACE_HANDLE::default();
        // SAFETY: Owned aligned properties include the required trailing buffers.
        let status = unsafe { StartTraceW(&mut control, name.as_ptr(), &mut properties.props) };
        if status != 0 {
            return Err(error(status));
        }
        let buffer = Shared::default();
        let mut trace = Self {
            control: Some(control),
            spare: Pending::default(),
            consumer: None,
            thread: None,
            buffer: buffer.clone(),
            lost: 0,
            process_events: false,
            dns_available: false,
        };
        let enable = |guid: &GUID, mask| unsafe {
            EnableTraceEx2(
                control,
                guid,
                EVENT_CONTROL_CODE_ENABLE_PROVIDER,
                TRACE_LEVEL_INFORMATION as u8,
                mask,
                0,
                3000,
                null(),
            )
        };
        let status = enable(&NETWORK, 0x30);
        if status != 0 {
            return Err(error(status));
        }
        trace.process_events = enable(&PROCESS, 0x10) == 0;
        // Subscribe to DNS completion metadata only, never payloads. Failure
        // leaves the IP-only view available, without any extra DNS requests.
        let filter = EVENT_FILTER_EVENT_ID {
            FilterIn: true,
            Reserved: 0,
            Count: 1,
            Events: [3008],
        };
        let mut item = EVENT_FILTER_DESCRIPTOR {
            Ptr: std::ptr::addr_of!(filter) as u64,
            Size: size_of::<EVENT_FILTER_EVENT_ID>() as u32,
            Type: EVENT_FILTER_TYPE_EVENT_ID,
        };
        let parameters = ENABLE_TRACE_PARAMETERS {
            Version: ENABLE_TRACE_PARAMETERS_VERSION_2,
            EnableFilterDesc: &mut item,
            FilterDescCount: 1,
            ..Default::default()
        };
        trace.dns_available = unsafe {
            EnableTraceEx2(
                control,
                &DNS,
                EVENT_CONTROL_CODE_ENABLE_PROVIDER,
                5,
                0,
                0,
                3000,
                &parameters,
            )
        } == 0;
        let mut config = EVENT_TRACE_LOGFILEW {
            LoggerName: name.as_mut_ptr(),
            Context: Arc::as_ptr(&buffer).cast_mut().cast(),
            ..Default::default()
        };
        config.Anonymous1.ProcessTraceMode =
            PROCESS_TRACE_MODE_EVENT_RECORD | PROCESS_TRACE_MODE_REAL_TIME;
        config.Anonymous2.EventRecordCallback = Some(record);
        let consumer = unsafe { OpenTraceW(&mut config) };
        if consumer.Value == u64::MAX {
            return Err(error(unsafe { GetLastError() }));
        }
        trace.consumer = Some(consumer);
        trace.thread = Some(
            thread::Builder::new()
                .name("rustwire-etw".into())
                .spawn(move || {
                    let code = unsafe { ProcessTrace(&consumer, 1, null(), null()) };
                    drop((buffer, name));
                    code
                })
                .map_err(|_| CaptureState::Failure(ERROR_NOT_ENOUGH_MEMORY))?,
        );
        Ok(trace)
    }
    pub fn finished(&self) -> bool {
        self.thread.as_ref().is_none_or(|v| v.is_finished())
    }
    pub fn drain(&mut self) -> Pending {
        // Swap in a previously drained map. Never allocate or clear it while
        // holding the callback lock.
        let mut p = std::mem::take(&mut self.spare);
        std::mem::swap(
            &mut p,
            &mut *self.buffer.lock().unwrap_or_else(|e| e.into_inner()),
        );
        if let Some(control) = self.control {
            p.lost += self.statistics(control, EVENT_TRACE_CONTROL_QUERY);
        }
        p
    }
    pub fn recycle(&mut self, traffic: HashMap<Key, (u64, Bytes)>) {
        debug_assert!(traffic.is_empty());
        // Reuse common sizes without pinning the allocation of a rare flood.
        if traffic.capacity() <= 16384 {
            self.spare.traffic = traffic;
        }
    }
    fn statistics(&mut self, control: CONTROLTRACE_HANDLE, op: u32) -> u64 {
        let mut prop = Properties::new();
        // SAFETY: only the handle created by our StartTraceW. Never stop by name.
        if unsafe { ControlTraceW(control, null_mut(), &mut prop.props, op) } != 0 {
            return 1;
        }
        let lost = u64::from(prop.props.EventsLost) + u64::from(prop.props.RealTimeBuffersLost);
        let delta = lost.saturating_sub(self.lost);
        self.lost = lost;
        delta
    }
    pub fn stop(&mut self) {
        let Some(control) = self.control.take() else {
            return;
        };
        let mut lost = self.statistics(control, EVENT_TRACE_CONTROL_STOP);
        if let Some(consumer) = self.consumer.take() {
            // SAFETY: close exactly once; ProcessTrace drains buffered callbacks.
            unsafe {
                CloseTrace(consumer);
            }
        }
        if let Some(t) = self.thread.take()
            && !matches!(t.join(), Ok(0))
        {
            lost += 1;
        }
        self.buffer.lock().unwrap_or_else(|e| e.into_inner()).lost += lost;
    }
}
impl Drop for Trace {
    fn drop(&mut self) {
        self.stop();
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn burst_uses_only_spare_capacity_and_preserves_existing_keys() {
        let pending = Mutex::new(Pending::default());
        let mut rec = EVENT_RECORD::default();
        let mut buf = [0; 20];
        buf[4] = 1;
        buf[8..12].copy_from_slice(&[203, 0, 113, 1]);
        buf[12..16].copy_from_slice(&[192, 0, 2, 1]);
        rec.UserContext = (&raw const pending).cast_mut().cast();
        rec.EventHeader.ProviderId = NETWORK;
        rec.EventHeader.EventDescriptor.Id = 10;
        rec.UserDataLength = 20;
        let mut send = |i: usize| {
            buf[..4].copy_from_slice(&(i as u32).to_le_bytes());
            rec.UserData = buf.as_mut_ptr().cast();
            // SAFETY: synthetic event, storage and context live through the call.
            unsafe {
                record(&raw mut rec);
            }
        };
        for i in 0..BASE_KEYS {
            send(i);
        }
        let capacity = pending.lock().unwrap().traffic.capacity();
        for i in BASE_KEYS..MAX_KEYS + 1 {
            send(i);
        }
        send(0);
        let p = pending.lock().unwrap();
        assert_eq!(p.traffic.capacity(), capacity);
        assert_eq!(p.traffic.len(), capacity.min(MAX_KEYS));
        assert_eq!(
            p.traffic.values().map(|(_, b)| b.tx).sum::<u64>() + p.lost,
            (MAX_KEYS + 2) as u64
        );
        assert_eq!(p.traffic.values().filter(|(_, b)| b.tx == 2).count(), 1);
    }
    #[test]
    fn dns_only_parses_resolved_addresses() {
        let hosts = aliases(
            "cdn.Example.test.",
            "type: 5 other.test;203.0.113.9;::ffff:192.0.2.10;2001:db8::1;127.0.0.1",
            13,
        );
        assert_eq!(hosts.len(), 3);
        assert_eq!(hosts[0].name, "cdn.example.test");
        assert_eq!(hosts[1].ip.to_string(), "192.0.2.10");
        assert!(aliases("bad/name", "192.0.2.1", 1).is_empty());
    }
    #[test]
    fn eight_manifests_and_direction() {
        for (send, recv, protocol, ip6) in [
            (10, 11, 6, false),
            (26, 27, 6, true),
            (42, 43, 17, false),
            (58, 59, 17, true),
        ] {
            let raw = |rx: bool| {
                let a: IpAddr = if ip6 { "2001:db8::2" } else { "192.0.2.1" }
                    .parse()
                    .unwrap();
                let b: IpAddr = if ip6 { "2001:db8::8" } else { "203.0.113.2" }
                    .parse()
                    .unwrap();
                let mut buf = vec![0xef, 0x04, 0, 0, 33, 2, 0, 0];
                let (dst, src, dport, sport) = if rx && protocol == 17 {
                    (a, b, 3333u16, 443u16)
                } else {
                    (b, a, 443, 3333)
                };
                buf.extend(rustwire_core::ip_blob(dst));
                buf.extend(rustwire_core::ip_blob(src));
                buf.extend(dport.to_be_bytes());
                buf.extend(sport.to_be_bytes());
                buf
            };
            let (pid, key, b) = decode(send, &raw(false)).unwrap();
            let (_, other, c) = decode(recv, &raw(true)).unwrap();
            assert_eq!(key, other);
            assert_eq!(key.protocol, protocol);
            // A reversed decoder can agree with itself on both events.
            // Also compare each side with the independent socket fixture.
            let expected_local = if ip6 {
                "[2001:db8::2]:3333"
            } else {
                "192.0.2.1:3333"
            };
            let expected_remote = if ip6 {
                "[2001:db8::8]:443"
            } else {
                "203.0.113.2:443"
            };
            assert_eq!(other.local, expected_local.parse().unwrap());
            assert_eq!(other.remote, expected_remote.parse().unwrap());
            assert_eq!((b.rx, c.tx), (0, 0));
            assert_eq!((pid, key.remote.port(), b.tx, c.rx), (1263, 443, 545, 545));
        }
        assert!(decode(12, &[0; 40]).is_none());
        assert!(decode(10, &[0; 16]).is_none());
    }
}
