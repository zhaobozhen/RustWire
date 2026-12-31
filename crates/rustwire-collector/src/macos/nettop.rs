use crate::connections::SocketState;
use rustwire_core::Bytes;
use std::{
    collections::BTreeMap,
    ffi::CString,
    io,
    net::{Ipv4Addr, Ipv6Addr, SocketAddr, SocketAddrV6},
};

#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub(super) struct Endpoint {
    pub protocol: u8,
    pub local: SocketAddr,
    pub remote: Option<SocketAddr>,
}

pub(super) struct Socket {
    pub state: SocketState,
    pub counters: Option<Bytes>,
    pub interface: String,
}

pub(super) struct Owner {
    pub label: String,
    pub counters: Option<Bytes>,
    pub sockets: BTreeMap<Endpoint, Socket>,
}

#[derive(Default)]
pub(super) struct Frame {
    pub owners: BTreeMap<u32, Owner>,
    pub skipped: u32,
}

fn scope_id(zone: &str) -> Option<u32> {
    if let Ok(index) = zone.parse::<u32>() {
        return (index > 0).then_some(index);
    }
    let zone = CString::new(zone).ok()?;
    let index = unsafe { libc::if_nametoindex(zone.as_ptr()) };
    (index > 0).then_some(index)
}

fn address(raw: &str, ipv6: bool) -> Option<SocketAddr> {
    let (host, port) = raw.rsplit_once(if ipv6 { '.' } else { ':' })?;
    let port = port.parse::<u16>().ok().filter(|port| *port > 0)?;
    if !ipv6 {
        let ip = if host == "*" {
            Ipv4Addr::UNSPECIFIED
        } else {
            host.parse().ok()?
        };
        return Some(SocketAddr::new(ip.into(), port));
    }
    let (host, scope) = match host.split_once('%') {
        Some((host, zone)) => (host, scope_id(zone)?),
        None => (host, 0),
    };
    let ip = if host == "*" {
        Ipv6Addr::UNSPECIFIED
    } else {
        host.parse().ok()?
    };
    Some(SocketAddr::V6(SocketAddrV6::new(ip, port, 0, scope)))
}

fn state(protocol: u8, label: &str) -> SocketState {
    if protocol == 17 {
        return SocketState::Udp;
    }
    match label.trim() {
        "Listen" => SocketState::Listen,
        "Established" => SocketState::Established,
        "Closed" => SocketState::Closed,
        "SYN_SENT" | "SynSent" => SocketState::SynSent,
        "SYN_RCVD" | "SynReceived" | "SynRcvd" | "SYN_RECEIVED" => SocketState::SynReceived,
        "FIN_WAIT_1" | "FinWait1" => SocketState::FinWait1,
        "FIN_WAIT_2" | "FinWait2" => SocketState::FinWait2,
        "CLOSE_WAIT" | "CloseWait" => SocketState::CloseWait,
        "CLOSING" | "Closing" => SocketState::Closing,
        "LAST_ACK" | "LastAck" => SocketState::LastAck,
        "TIME_WAIT" | "TimeWait" => SocketState::TimeWait,
        _ => SocketState::Unknown,
    }
}

fn fields(line: &str) -> Vec<&str> {
    line.strip_suffix(',')
        .unwrap_or(line)
        .split(',')
        .map(str::trim)
        .collect()
}

struct Columns {
    count: usize,
    state: usize,
    interface: Option<usize>,
    inbound: usize,
    outbound: usize,
}

impl Columns {
    fn parse(line: &str) -> Option<Self> {
        let header = fields(line);
        let index = |name: &str| {
            let mut matching = header
                .iter()
                .enumerate()
                .filter(|(_, entry)| **entry == name);
            let (position, _) = matching.next()?;
            matching.next().is_none().then_some(position)
        };
        if header.first() != Some(&"") || header.len() > 64 {
            return None;
        }
        Some(Self {
            count: header.len(),
            state: index("state")?,
            inbound: index("bytes_in")?,
            outbound: index("bytes_out")?,
            interface: if header.contains(&"interface") {
                Some(index("interface")?)
            } else {
                None
            },
        })
    }

    fn counters(&self, values: &[&str]) -> Option<Bytes> {
        Some(Bytes {
            rx: values[self.inbound].parse().ok()?,
            tx: values[self.outbound].parse().ok()?,
        })
    }

    fn socket(
        &self,
        values: &[&str],
        protocol: u8,
        ipv6: bool,
        pair: &str,
    ) -> Option<(Endpoint, Socket)> {
        let (local, remote) = pair.split_once("<->")?;
        let local = address(local, ipv6)?;
        let state = state(protocol, values[self.state]);
        let remote = if matches!(remote, "*:*" | "*.*") || state == SocketState::Listen {
            None
        } else {
            let peer = address(remote, ipv6)?;
            (!peer.ip().is_unspecified()).then_some(peer)
        };
        let counters = match state {
            SocketState::Listen | SocketState::Closed | SocketState::Unknown => None,
            _ => self.counters(values),
        };
        Some((
            Endpoint {
                protocol,
                local,
                remote,
            },
            Socket {
                state,
                counters,
                interface: self
                    .interface
                    .map(|index| values[index])
                    .unwrap_or_default()
                    .to_owned(),
            },
        ))
    }
}

pub(super) fn parse(output: &str) -> io::Result<Frame> {
    let mut lines = output
        .lines()
        .skip_while(|line| !line.trim_start().starts_with(','));
    let columns = lines
        .next()
        .and_then(Columns::parse)
        .ok_or(io::ErrorKind::InvalidData)?;
    let mut frame = Frame::default();
    let mut current: Option<u32> = None;
    for line in lines.filter(|line| !line.is_empty()) {
        if line.starts_with(',') || line.len() > 16384 {
            return Err(io::ErrorKind::InvalidData.into());
        }
        let values = fields(line);
        if values.len() != columns.count {
            current = None;
            frame.skipped += 1;
            continue;
        }
        let first = values[0];
        let socket = first.split_once(' ').and_then(|(kind, pair)| match kind {
            "tcp4" => Some((6, false, pair)),
            "tcp6" => Some((6, true, pair)),
            "udp4" => Some((17, false, pair)),
            "udp6" => Some((17, true, pair)),
            _ => None,
        });
        if let Some((protocol, ipv6, pair)) = socket {
            if protocol == 17 && matches!(pair, "*:*<->*:*" | "*.*<->*.*") {
                continue;
            }
            let Some(owner) = current.and_then(|pid| frame.owners.get_mut(&pid)) else {
                frame.skipped += 1;
                continue;
            };
            let Some((endpoint, socket)) = columns.socket(&values, protocol, ipv6, pair) else {
                frame.skipped += 1;
                continue;
            };
            owner
                .sockets
                .entry(endpoint)
                .and_modify(|existing| {
                    existing.counters = None;
                    if existing.state != socket.state {
                        existing.state = SocketState::Unknown;
                    }
                })
                .or_insert(socket);
        } else {
            current = None;
            let Some((label, pid)) = first
                .rsplit_once('.')
                .filter(|(label, _)| !label.is_empty() && !label.contains("<->"))
                .and_then(|(label, pid)| Some((label, pid.parse::<u32>().ok()?)))
                .filter(|(_, pid)| (1..=i32::MAX as u32).contains(pid))
            else {
                frame.skipped += 1;
                continue;
            };
            if frame
                .owners
                .insert(
                    pid,
                    Owner {
                        label: label.to_owned(),
                        counters: columns.counters(&values),
                        sockets: BTreeMap::new(),
                    },
                )
                .is_some()
            {
                return Err(io::ErrorKind::InvalidData.into());
            }
            current = Some(pid);
        }
    }
    if frame.owners.is_empty() && frame.skipped != 0 {
        return Err(io::ErrorKind::InvalidData.into());
    }
    Ok(frame)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reordered_columns_ipv6_scope_zero_and_missing_values() {
        let frame = parse(
            "noise\n,bytes_out,state,bytes_in,\r\n\
            Demo Browser.2.1156,2000,,400,\n\
            tcp4 192.0.2.1:60080<->203.0.113.7:443,1200,Established,340,\n\
            tcp6 ::1.8021<->*.*,,Listen,,\n\
            tcp6 fe80::1%5.1025<->fe80::2%5.1027,60,Established,50,\n\
            tcp6 fe80::1%6.1025<->fe80::2%6.1027,11,Established,12,\n\
            udp4 *:5353<->*:*,0,,42,\n\
            udp6 *.88<->*.*,,,,\n\
            udp6 *.*<->*.*,,,,\n\
            broken row without owner\n",
        )
        .unwrap();
        let owner = &frame.owners[&1156];
        assert_eq!(owner.label, "Demo Browser.2");
        assert_eq!(owner.counters, Some(Bytes { rx: 400, tx: 2000 }));
        assert_eq!(owner.sockets.len(), 6);
        assert_eq!(frame.skipped, 1);
        let find = |port| {
            owner
                .sockets
                .iter()
                .find(|(endpoint, _)| endpoint.local.port() == port)
                .unwrap()
        };
        let (peer, tcp) = find(60080);
        assert_eq!(tcp.state, SocketState::Established);
        assert_eq!(tcp.counters, Some(Bytes { rx: 340, tx: 1200 }));
        assert_eq!(peer.remote.unwrap().to_string(), "203.0.113.7:443");
        assert_eq!(find(8021).1.state, SocketState::Listen);
        assert!(find(8021).0.remote.is_none());
        assert_eq!(find(88).0.local.to_string(), "[::]:88");
        assert!(find(88).1.counters.is_none());
        assert_eq!(find(5353).1.counters, Some(Bytes { rx: 42, tx: 0 }));
        assert_eq!(find(5353).1.state, SocketState::Udp);
        assert!(find(5353).0.remote.is_none());
    }

    #[test]
    fn rejects_repeated_header_or_owner_and_ambiguous_or_missing_columns() {
        for invalid in [
            "no header\n",
            ",bytes_in,bytes_out,\n",
            ",state,bytes_in,bytes_in,bytes_out,\n",
            ",state,bytes_in,bytes_out,\n,state,bytes_in,bytes_out,\n",
            ",state,bytes_in,bytes_out,\nDemo.1,,0,0,\nDemo.1,,0,0,\n",
        ] {
            assert!(parse(invalid).is_err());
        }
    }

    #[test]
    fn malformed_owners_never_leak_previous_pid_and_duplicates_have_no_rate() {
        let frame = parse(
            ",state,bytes_in,bytes_out,\nDemo.42,,10,20,\n\
            tcp4 127.0.0.1:80<->*:* ,NewState,0,0,\n\
            udp4 *:90<->*:*,,100,200,\nudp4 *:90<->*:*,,1,2,\n\
            udp6 bad.35<->*.*,,1,2,\ntcp6 ::1.bad<->*.*,Listen,,,\n\
            broken,,0,0,\ntcp4 *:50<->*:*,Listen,,,\n",
        )
        .unwrap();
        let sockets = &frame.owners[&42].sockets;
        assert_eq!(sockets.len(), 2);
        assert_eq!(frame.skipped, 4);
        assert_eq!(sockets.values().next().unwrap().state, SocketState::Unknown);
        assert!(sockets.values().all(|socket| socket.counters.is_none()));
    }
}
