//! Passive, local IP Helper tables. A UDP owner row is a bound local socket,
//! not evidence of a connection to a particular remote system.
use crate::lookup;
use anyhow::{Result, bail, ensure};
use rustwire_core::{Bytes, Process, WireRate};
use std::{
    collections::{HashMap, HashSet},
    net::{IpAddr, Ipv4Addr, Ipv6Addr, SocketAddr, SocketAddrV6},
    time::{SystemTime, UNIX_EPOCH},
};
use windows_sys::Win32::{
    Foundation::ERROR_INSUFFICIENT_BUFFER,
    NetworkManagement::IpHelper::*,
    Networking::WinSock::{AF_INET, AF_INET6},
};

#[derive(Debug, Clone, Eq, PartialEq, Hash)]
pub struct SocketKey {
    pub pid: u32,
    pub birth: u64,
    pub local: SocketAddr,
    pub remote: Option<SocketAddr>,
    pub protocol: u8,
}
#[derive(Debug, Clone)]
pub struct Connection {
    pub key: SocketKey,
    pub app: Process,
    pub state: u32,
    pub bytes: Option<Bytes>,
}
impl Connection {
    pub fn status(&self) -> &'static str {
        match self.state {
            0 => "UDP 端点",
            1 => "已关闭",
            2 => "监听",
            3 => "SYN_SENT",
            4 => "SYN_RCVD",
            5 => "已建立",
            6 => "FIN_WAIT_1",
            7 => "FIN_WAIT_2",
            8 => "CLOSE_WAIT",
            9 => "CLOSING",
            10 => "LAST_ACK",
            11 => "TIME_WAIT",
            12 => "删除中",
            _ => "未知",
        }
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
        })
    }
}

#[derive(Default)]
pub struct Snapshot {
    pub rows: Vec<Connection>,
    pub missing: u32,
}
fn port(n: u32) -> u16 {
    u16::from_be(n as u16)
}
fn v4(ip: u32, n: u32) -> SocketAddr {
    SocketAddr::new(IpAddr::V4(Ipv4Addr::from(ip.to_ne_bytes())), port(n))
}
fn v6(ip: [u8; 16], scope: u32, n: u32) -> SocketAddr {
    SocketAddr::V6(SocketAddrV6::new(
        Ipv6Addr::from(ip),
        port(n),
        0,
        u32::from_be(scope),
    ))
}

type Raw = (u32, SocketAddr, Option<SocketAddr>, u32);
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

pub fn snapshot() -> Snapshot {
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
                pid,
                birth: app.created,
                local,
                remote,
                protocol: if tcp { 6 } else { 17 },
            };
            result.rows.push(Connection {
                key,
                app,
                state,
                bytes: None,
            });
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
    use std::net::{TcpListener, TcpStream, UdpSocket};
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
                    .any(|c| c.key.local == listener.local_addr().unwrap() && c.state == 2)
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
    fn only_exact_pid_lifetime_matches() {
        let local = "192.0.2.1:222".parse().unwrap();
        let remote = "203.0.113.1:443".parse().unwrap();
        let mut snap = Snapshot {
            missing: 0,
            rows: vec![Connection {
                key: SocketKey {
                    local,
                    remote: Some(remote),
                    pid: 77,
                    birth: 3,
                    protocol: 6,
                },
                app: Process::default(),
                state: 5,
                bytes: None,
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
