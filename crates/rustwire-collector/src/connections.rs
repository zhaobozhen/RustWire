#[cfg(windows)]
use crate::lookup;
#[cfg(windows)]
mod rtt;
#[cfg(windows)]
use anyhow::{Result, bail, ensure};
use rustwire_core::{Bytes, Process, WireRate};
#[cfg(windows)]
use std::net::{IpAddr, SocketAddrV6};
#[cfg(windows)]
use std::time::{SystemTime, UNIX_EPOCH};
use std::{
    collections::{HashMap, HashSet},
    net::{Ipv4Addr, Ipv6Addr, SocketAddr},
};
#[cfg(windows)]
use windows_sys::Win32::{
    Foundation::ERROR_INSUFFICIENT_BUFFER,
    NetworkManagement::IpHelper::*,
    Networking::WinSock::{AF_INET, AF_INET6},
};

#[derive(Debug, Clone, Eq, PartialEq, Hash)]
pub struct SocketKey {
    pub source: SnapshotSource,
    pub pid: u32,
    pub birth: u64,
    pub local: SocketAddr,
    pub remote: Option<SocketAddr>,
    pub protocol: u8,
}
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum SnapshotSource {
    WindowsIpHelper,
    MacNettop,
}

impl SocketKey {
    pub fn started_at(&self) -> Option<i64> {
        if self.birth == 0 {
            return None;
        }
        let seconds = match self.source {
            SnapshotSource::WindowsIpHelper => {
                self.birth.checked_sub(116_444_736_000_000_000)? / 10_000_000
            }
            SnapshotSource::MacNettop => self.birth / 1_000_000,
        };
        i64::try_from(seconds).ok()
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum SocketState {
    Udp,
    Closed,
    Listen,
    SynSent,
    SynReceived,
    Established,
    FinWait1,
    FinWait2,
    CloseWait,
    Closing,
    LastAck,
    TimeWait,
    Deleting,
    Unknown,
}

impl SocketState {
    #[cfg(windows)]
    fn from_ip_helper(value: u32) -> Self {
        match value {
            0 => Self::Udp,
            1 => Self::Closed,
            2 => Self::Listen,
            3 => Self::SynSent,
            4 => Self::SynReceived,
            5 => Self::Established,
            6 => Self::FinWait1,
            7 => Self::FinWait2,
            8 => Self::CloseWait,
            9 => Self::Closing,
            10 => Self::LastAck,
            11 => Self::TimeWait,
            12 => Self::Deleting,
            _ => Self::Unknown,
        }
    }

    pub fn label(self) -> &'static str {
        match self {
            Self::Udp => "UDP 端点",
            Self::Closed => "已关闭",
            Self::Listen => "监听",
            Self::SynSent => "SYN_SENT",
            Self::SynReceived => "SYN_RCVD",
            Self::Established => "已建立",
            Self::FinWait1 => "FIN_WAIT_1",
            Self::FinWait2 => "FIN_WAIT_2",
            Self::CloseWait => "CLOSE_WAIT",
            Self::Closing => "CLOSING",
            Self::LastAck => "LAST_ACK",
            Self::TimeWait => "TIME_WAIT",
            Self::Deleting => "删除中",
            Self::Unknown => "未知",
        }
    }
}

#[derive(Debug, Clone)]
pub struct Connection {
    pub key: SocketKey,
    pub app: Process,
    pub state: SocketState,
    pub bytes: Option<Bytes>,
    /// OS estimate for this socket in this snapshot only, never a byte delta.
    pub rtt_us: Option<u32>,
}

impl Connection {
    pub fn tcp_rtt_us(&self) -> Option<u32> {
        self.rtt_us.filter(|&us| {
            self.key.protocol == 6
                && self.state == SocketState::Established
                && self.key.remote.is_some()
                && us != 0
                && us != u32::MAX
        })
    }

    pub fn status(&self) -> &'static str {
        self.state.label()
    }

    pub fn app_name(&self) -> &str {
        match self.key.source {
            SnapshotSource::WindowsIpHelper => self.app.name(),
            SnapshotSource::MacNettop => self
                .app
                .path
                .rsplit('/')
                .next()
                .filter(|part| !part.is_empty())
                .unwrap_or("未知应用"),
        }
    }

    pub fn category(&self) -> (String, &str) {
        if self.key.pid == 0 {
            return ("pid:none".into(), "无所属进程");
        }
        if self.key.source == SnapshotSource::MacNettop {
            if self.app.path.is_empty() || self.key.birth == 0 {
                return ("unresolved".into(), "未识别进程");
            }
            return (format!("mac-image:{}", self.app.path), self.app_name());
        }
        if self.app.path.is_empty() && self.key.pid != 4 {
            return ("unresolved".into(), "未识别进程");
        }
        (format!("image:{}", self.app.identity()), self.app_name())
    }

    pub fn matches(&self, term: &str) -> bool {
        if term.is_empty() {
            return true;
        }
        let query = term.trim().to_lowercase();
        let pid = self.key.pid.to_string();
        let protocol = if self.key.protocol == 6 { "tcp" } else { "udp" };
        let remote = self.key.remote.map(|x| x.to_string()).unwrap_or_default();
        let local = self.key.local.to_string();
        let path = self.app.path.to_lowercase();
        query.split_whitespace().all(|q| {
            if let Some(v) = q.strip_prefix("pid:") {
                return v == pid;
            }
            if let Some(v) = q.strip_prefix(':').and_then(|p| p.parse::<u16>().ok()) {
                return self.key.local.port() == v
                    || self.key.remote.is_some_and(|s| s.port() == v);
            }
            protocol == q
                || pid == q
                || local.contains(q)
                || remote.contains(q)
                || path.contains(q)
                || self.status().to_lowercase().contains(q)
                || (q == "listen" && self.state == SocketState::Listen)
                || (q == "established" && self.state == SocketState::Established)
        })
    }
}

#[derive(Clone, Default)]
pub struct Snapshot {
    pub rows: Vec<Connection>,
    pub missing: u32,
}
#[cfg(windows)]
fn port(n: u32) -> u16 {
    u16::from_be(n as u16)
}
#[cfg(windows)]
fn v4(ip: u32, n: u32) -> SocketAddr {
    SocketAddr::new(IpAddr::V4(Ipv4Addr::from(ip.to_ne_bytes())), port(n))
}
#[cfg(windows)]
fn v6(ip: [u8; 16], scope: u32, n: u32) -> SocketAddr {
    SocketAddr::V6(SocketAddrV6::new(
        Ipv6Addr::from(ip),
        port(n),
        0,
        u32::from_be(scope),
    ))
}

#[cfg(windows)]
type Raw = (u32, SocketAddr, Option<SocketAddr>, u32);
#[cfg(windows)]
fn table(ipv6: bool, tcp: bool) -> Result<Vec<Raw>> {
    let family = u32::from(if ipv6 { AF_INET6 } else { AF_INET });
    // Every OWNER_PID type here is 4-byte aligned with integer fields only.
    // Recheck the count and capacity since the table can change while sizing.
    let mut data = vec![0u32; 1024];
    for _ in 0..5 {
        let mut len = (data.len() * 4) as u32;
        let error = unsafe {
            let ptr = data.as_mut_ptr().cast();
            if tcp {
                GetExtendedTcpTable(ptr, &mut len, 0, family, TCP_TABLE_OWNER_PID_ALL, 0)
            } else {
                GetExtendedUdpTable(ptr, &mut len, 0, family, UDP_TABLE_OWNER_PID, 0)
            }
        };
        if error == ERROR_INSUFFICIENT_BUFFER {
            ensure!(len <= 64 * 1024 * 1024, "连接表超出限制");
            data.resize((len as usize).div_ceil(4) + 4096, 0);
            continue;
        }
        if error != 0 {
            return Err(std::io::Error::from_raw_os_error(error as i32).into());
        }
        let count = data[0] as usize;
        let mut rows = Vec::new();
        macro_rules! read {
            ($table:ty,$row:ty,$r:ident,$body:expr) => {
                let offset = std::mem::offset_of!($table, table);
                ensure!(
                    offset % align_of::<$row>() == 0
                        && align_of::<$row>() <= align_of::<u32>()
                        && offset + count * size_of::<$row>() <= data.len() * 4,
                    "Windows 返回的连接表无效"
                );
                // SAFETY: Capacity and alignment checked; data outlives the loop.
                for $r in unsafe {
                    std::slice::from_raw_parts(
                        data.as_ptr().cast::<u8>().add(offset).cast::<$row>(),
                        count,
                    )
                } {
                    rows.push($body)
                }
            };
        }
        match (tcp, ipv6) {
            (true, false) => {
                read!(
                    MIB_TCPTABLE_OWNER_PID,
                    MIB_TCPROW_OWNER_PID,
                    r,
                    (
                        r.dwOwningPid,
                        v4(r.dwLocalAddr, r.dwLocalPort),
                        (r.dwState != 2).then(|| v4(r.dwRemoteAddr, r.dwRemotePort)),
                        r.dwState
                    )
                );
            }
            (true, true) => {
                read!(
                    MIB_TCP6TABLE_OWNER_PID,
                    MIB_TCP6ROW_OWNER_PID,
                    r,
                    (
                        r.dwOwningPid,
                        v6(r.ucLocalAddr, r.dwLocalScopeId, r.dwLocalPort),
                        (r.dwState != 2).then(|| v6(
                            r.ucRemoteAddr,
                            r.dwRemoteScopeId,
                            r.dwRemotePort
                        )),
                        r.dwState
                    )
                );
            }
            (false, false) => {
                read!(
                    MIB_UDPTABLE_OWNER_PID,
                    MIB_UDPROW_OWNER_PID,
                    r,
                    (r.dwOwningPid, v4(r.dwLocalAddr, r.dwLocalPort), None, 0)
                );
            }
            (false, true) => {
                read!(
                    MIB_UDP6TABLE_OWNER_PID,
                    MIB_UDP6ROW_OWNER_PID,
                    r,
                    (
                        r.dwOwningPid,
                        v6(r.ucLocalAddr, r.dwLocalScopeId, r.dwLocalPort),
                        None,
                        0
                    )
                );
            }
        }
        return Ok(rows);
    }
    bail!("连接表变化过快")
}

#[cfg(windows)]
pub fn snapshot() -> Snapshot {
    snapshot_with_rtt(false)
}

#[cfg(windows)]
pub fn snapshot_with_rtt(include_rtt: bool) -> Snapshot {
    let before = crate::process::UNIX_BASE
        + SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap_or_default()
            .as_nanos() as u64
            / 100;
    let mut procs = HashMap::new();
    let mut result = Snapshot::default();
    for (ipv6, tcp) in [(false, true), (true, true), (false, false), (true, false)] {
        let Ok(data) = table(ipv6, tcp) else {
            result.missing += 1;
            continue;
        };
        let first = result.rows.len();
        for (pid, local, remote, state) in data {
            let app = procs
                .entry(pid)
                .or_insert_with(|| {
                    lookup(pid)
                        .filter(|p| p.created <= before)
                        .unwrap_or(Process {
                            pid,
                            ..Default::default()
                        })
                })
                .clone();
            let key = SocketKey {
                source: SnapshotSource::WindowsIpHelper,
                pid,
                birth: app.created,
                local,
                remote,
                protocol: if tcp { 6 } else { 17 },
            };
            result.rows.push(Connection {
                key,
                app,
                state: SocketState::from_ip_helper(state),
                bytes: None,
                rtt_us: None,
            });
        }
        if tcp && include_rtt {
            rtt::sample(&mut result.rows[first..], ipv6);
        }
    }
    result
}

impl Snapshot {
    pub fn correlate(&mut self, rates: &[WireRate]) {
        let mut counts = HashMap::<SocketKey, Bytes>::new();
        for rate in rates {
            if rate.created == 0 {
                continue;
            }
            let e = rate.endpoints;
            let key = SocketKey {
                source: SnapshotSource::WindowsIpHelper,
                pid: rate.pid,
                birth: rate.created,
                protocol: e.protocol,
                local: e.local,
                remote: if e.protocol == 6 {
                    Some(e.remote)
                } else {
                    None
                },
            };
            let _ = counts.entry(key).or_default().add(rate.bytes);
        }
        let mut unique = HashMap::new();
        for c in &self.rows {
            *unique.entry(c.key.clone()).or_insert(0usize) += 1
        }
        let exact: HashSet<_> = unique.keys().cloned().collect();
        // A wildcard-bound UDP port can serve multiple destination addresses.
        // Match fallback only if the exact address had no entry, and the socket
        // was not shared by more than one owner instance.
        let mut assigned = HashMap::<SocketKey, Bytes>::new();
        for (mut key, b) in counts {
            if key.protocol == 17 && !exact.contains(&key) {
                key.local.set_ip(if key.local.is_ipv4() {
                    Ipv4Addr::UNSPECIFIED.into()
                } else {
                    Ipv6Addr::UNSPECIFIED.into()
                });
            }
            if unique.get(&key) == Some(&1) {
                let _ = assigned.entry(key).or_default().add(b);
            }
        }
        for c in &mut self.rows {
            c.bytes = assigned.get(&c.key).copied()
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[cfg(windows)]
    use std::net::{TcpListener, TcpStream, UdpSocket};
    #[cfg(windows)]
    #[test]
    fn local_socket_tables_and_identity() {
        for ip in ["127.0.0.1", "::1"] {
            let listener = TcpListener::bind((ip, 0)).unwrap();
            let conn = TcpStream::connect(listener.local_addr().unwrap()).unwrap();
            let udp = UdpSocket::bind((ip, 0)).unwrap();
            let snap = snapshot();
            let pid = std::process::id();
            let own = |c: &&Connection| c.key.pid == pid;
            assert!(
                snap.rows
                    .iter()
                    .filter(own)
                    .any(|c| c.key.local == listener.local_addr().unwrap()
                        && c.state == SocketState::Listen)
            );
            assert!(
                snap.rows
                    .iter()
                    .filter(own)
                    .any(|c| c.key.local == conn.local_addr().unwrap()
                        && c.key.remote == Some(listener.local_addr().unwrap()))
            );
            assert!(
                snap.rows
                    .iter()
                    .filter(own)
                    .any(|c| c.key.local == udp.local_addr().unwrap()
                        && c.key.remote.is_none()
                        && c.key.protocol == 17)
            );
        }
    }
    #[test]
    fn only_established_tcp_has_an_rtt() {
        let mut row = Connection {
            key: SocketKey {
                source: SnapshotSource::WindowsIpHelper,
                local: "192.0.2.1:1234".parse().unwrap(),
                remote: Some("203.0.113.1:443".parse().unwrap()),
                pid: 7,
                birth: 12,
                protocol: 6,
            },
            app: Process::default(),
            state: SocketState::Established,
            bytes: None,
            rtt_us: None,
        };
        for value in [None, Some(0), Some(u32::MAX)] {
            row.rtt_us = value;
            assert_eq!(row.tcp_rtt_us(), None);
        }
        row.rtt_us = Some(500);
        assert_eq!(row.tcp_rtt_us(), Some(500));
        row.key.protocol = 17;
        assert_eq!(row.tcp_rtt_us(), None);
        row.key.protocol = 6;
        row.state = SocketState::TimeWait;
        assert_eq!(row.tcp_rtt_us(), None);
        row.state = SocketState::Established;
        row.key.remote = None;
        assert_eq!(row.tcp_rtt_us(), None);
    }
    #[test]
    fn only_exact_pid_lifetime_matches() {
        let local = "192.0.2.1:222".parse().unwrap();
        let remote = "203.0.113.1:443".parse().unwrap();
        let mut snap = Snapshot {
            missing: 0,
            rows: vec![Connection {
                key: SocketKey {
                    source: SnapshotSource::WindowsIpHelper,
                    local,
                    remote: Some(remote),
                    pid: 77,
                    birth: 3,
                    protocol: 6,
                },
                app: Process::default(),
                state: SocketState::Established,
                bytes: None,
                rtt_us: None,
            }],
        };
        let mut rate = WireRate {
            pid: 77,
            created: 2,
            endpoints: rustwire_core::Endpoints {
                protocol: 6,
                local,
                remote,
            },
            bytes: Bytes { rx: 7, tx: 11 },
        };
        snap.correlate(&[rate.clone()]);
        assert!(snap.rows[0].bytes.is_none());
        rate.created = 3;
        snap.correlate(&[rate]);
        assert_eq!(snap.rows[0].bytes.unwrap().rx, 7);
        assert!(snap.rows[0].matches("tcp pid:77 :443"));
        assert!(!snap.rows[0].matches("udp :222"));
    }
}
