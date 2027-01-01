//! Read existing per-connection statistics only. Never enable collection or
//! send probes. A missing estimate must not invalidate the socket snapshot.
use super::{Connection, SocketState, table};
use std::{collections::HashSet, net::SocketAddr, ptr::null_mut};
use windows_sys::Win32::NetworkManagement::IpHelper::*;

pub(super) fn sample(rows: &mut [Connection], ipv6: bool) {
    let mut measured = false;
    for row in rows
        .iter_mut()
        .filter(|row| row.state == SocketState::Established)
    {
        if let Some(remote) = row.key.remote {
            row.rtt_us = read(row.key.local, remote);
            measured |= row.rtt_us.is_some();
        }
    }
    if !measured {
        return;
    }
    // EStats identifies a connection by endpoints, not by owner. Discard
    // readings if the tuple disappeared or changed owner during the query.
    let mut confirmed: HashSet<_> = table(ipv6, true).unwrap_or_default().into_iter().collect();
    for row in rows.iter_mut().filter(|r| r.rtt_us.is_some()) {
        let key = &row.key;
        if !confirmed.remove(&(key.pid, key.local, key.remote, MIB_TCP_STATE_ESTAB as u32)) {
            row.rtt_us = None;
        }
    }
}

fn read(local: SocketAddr, remote: SocketAddr) -> Option<u32> {
    let mut rw = TCP_ESTATS_FINE_RTT_RW_v0::default();
    let mut stats = TCP_ESTATS_FINE_RTT_ROD_v0::default();
    macro_rules! query {
        ($get:ident, $row:expr) => {{
            // SAFETY: the row matches the address family. Both v0 buffers
            // live through this synchronous call; FineRtt has no ROS buffer.
            unsafe {
                $get(
                    &$row,
                    TcpConnectionEstatsFineRtt,
                    (&raw mut rw).cast(),
                    0,
                    size_of_val(&rw) as u32,
                    null_mut(),
                    0,
                    0,
                    (&raw mut stats).cast(),
                    0,
                    size_of_val(&stats) as u32,
                )
            }
        }};
    }
    let status = match (local, remote) {
        (SocketAddr::V4(a), SocketAddr::V4(b)) => {
            let row = MIB_TCPROW_LH {
                Anonymous: MIB_TCPROW_LH_0 {
                    State: MIB_TCP_STATE_ESTAB,
                },
                dwLocalAddr: u32::from_ne_bytes(a.ip().octets()),
                dwRemoteAddr: u32::from_ne_bytes(b.ip().octets()),
                dwLocalPort: a.port().to_be().into(),
                dwRemotePort: b.port().to_be().into(),
            };
            query!(GetPerTcpConnectionEStats, row)
        }
        (SocketAddr::V6(a), SocketAddr::V6(b)) => {
            let mut row = MIB_TCP6ROW {
                State: MIB_TCP_STATE_ESTAB,
                dwLocalScopeId: a.scope_id().to_be(),
                dwRemoteScopeId: b.scope_id().to_be(),
                dwLocalPort: a.port().to_be().into(),
                dwRemotePort: b.port().to_be().into(),
                ..Default::default()
            };
            row.LocalAddr.u.Byte = a.ip().octets();
            row.RemoteAddr.u.Byte = b.ip().octets();
            query!(GetPerTcp6ConnectionEStats, row)
        }
        _ => return None,
    };
    // FineRtt.SumRtt is a smoothed estimate in µs, unlike Path.SumRtt.
    (status == 0 && rw.EnableCollection != 0 && !matches!(stats.SumRtt, 0 | u32::MAX))
        .then_some(stats.SumRtt)
}
