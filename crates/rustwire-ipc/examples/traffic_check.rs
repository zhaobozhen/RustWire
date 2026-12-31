//! Known byte transfers between sockets bound to this host only. No addresses
//! or application names are logged; the service observes its normal traffic.
use anyhow::{Context, Result, bail, ensure};
use rustwire_core::{Filter, Reply, Request, Status, now};
use rustwire_ipc::call;
use std::{
    io::{Read, Write},
    net::{IpAddr, TcpListener, TcpStream, UdpSocket},
    time::Duration,
};

fn status(next: Option<u64>) -> Result<Status> {
    match call(next.map_or(Request::Status, |after| Request::Subscribe { after }))? {
        Reply::Status(s) => Ok(s),
        _ => bail!("status RPC mismatch"),
    }
}
fn exercise(ip: IpAddr) -> Result<(u64, u64)> {
    let listener = TcpListener::bind((ip, 0))?;
    let mut client = TcpStream::connect(listener.local_addr()?).context("TCP 同机握手")?;
    let (mut server, peer) = listener.accept()?;
    ensure!(peer == client.local_addr()?);
    server.set_read_timeout(Some(Duration::from_secs(3)))?;
    client.set_write_timeout(Some(Duration::from_secs(3)))?;
    client.set_nodelay(true)?;
    let mut buf = [0u8; 4096];
    let mut tcp = 0;
    for _ in 0..64 {
        client.write_all(&buf)?;
        server.read_exact(&mut buf).context("读取 TCP 测试数据")?;
        tcp += buf.len() as u64;
    }
    let recv = UdpSocket::bind((ip, 0))?;
    recv.set_read_timeout(Some(Duration::from_secs(2)))?;
    let send = recv.try_clone()?;
    let mut udp = 0;
    for _ in 0..32 {
        send.send_to(&buf[..1024], recv.local_addr()?)?;
        let (n, from) = recv.recv_from(&mut buf).context("本机 UDP 接收")?;
        ensure!(send.local_addr()? == from);
        udp += n as u64;
    }
    Ok((tcp, udp))
}
fn main() -> Result<()> {
    let args = std::env::args().skip(1).collect::<Vec<_>>();
    let strict = args == ["--assert-peers"];
    ensure!(args.is_empty() || strict, "traffic_check [--assert-peers]");
    ensure!(
        !strict || std::env::var("RUSTWIRE_TEST_LOCAL_IP").is_ok(),
        "--assert-peers requires a non-loopback address assigned to this computer"
    );
    let mut s = status(None)?;
    let initial = (s.service_started, s.lost, s.dropped, s.unsaved);
    println!(
        "before: status={:?} seq={} rows={}",
        s.state, s.generation, s.stored_rows
    );
    let start = now() - 1;
    let v4 = exercise("127.0.0.1".parse()?).context("v4");
    let v6 = exercise("::1".parse()?).context("v6");
    println!("local control TCP+UDP IPv4={v4:?} IPv6={v6:?}");
    if let Ok(ip) = std::env::var("RUSTWIRE_TEST_LOCAL_IP") {
        let ip = ip.parse::<IpAddr>()?;
        ensure!(!ip.is_unspecified() && !ip.is_multicast() && !ip.is_loopback());
        println!("bound local interface TCP+UDP={:?}", exercise(ip));
    }
    let mut ports = Vec::new();
    if let Ok(ip) = std::env::var("RUSTWIRE_TEST_LOCAL_IP") {
        let ip = ip.parse::<IpAddr>()?;
        let server = TcpListener::bind((ip, 0))?;
        let mut client = TcpStream::connect(server.local_addr()?)?;
        let (mut dst, _) = server.accept()?;
        dst.set_read_timeout(Some(Duration::from_secs(2)))?;
        let mut buf = [0u8; 512];
        client.write_all(&buf)?;
        dst.read_exact(&mut buf)?;
        ports.push((6, client.local_addr()?, dst.local_addr()?));
        let a = UdpSocket::bind((ip, 0))?;
        let b = UdpSocket::bind((ip, 0))?;
        b.set_read_timeout(Some(Duration::from_secs(1)))?;
        a.send_to(&buf, b.local_addr()?)?;
        let (received, from) = b.recv_from(&mut buf)?;
        ensure!(
            received == buf.len() && from == a.local_addr()?,
            "UDP probe mismatch"
        );
        ports.push((17, a.local_addr()?, b.local_addr()?));
    }
    let mut loopback = (0, 0);
    for _ in 0..5 {
        s = status(Some(s.generation))?;
        loopback.0 += s.loopback.rx;
        loopback.1 += s.loopback.tx;
    }
    println!(
        "seq={} events lost={} queue drops={} loopback including background={loopback:?}",
        s.generation, s.lost, s.dropped
    );
    let local = std::env::var("RUSTWIRE_TEST_LOCAL_IP")
        .ok()
        .and_then(|s| s.parse::<IpAddr>().ok());
    if let Some(ip) = local {
        let Reply::History(v) = call(Request::History(Filter {
            width: 256,
            host: Some(rustwire_core::ip_blob(ip)),
            ..Default::default()
        }))?
        else {
            bail!("no local stats")
        };
        println!(
            "aggregate peer=self rx={} tx={} matching apps={}",
            v.rx, v.tx, v.matches
        );
    }
    let mut verified = 0;
    for (proto, source, dest) in ports {
        ensure!(source != dest, "ambiguous probe sockets");
        for (which, peer, expected) in [("sender", source, (512, 0)), ("receiver", dest, (0, 512))]
        {
            let Reply::History(v) = call(Request::History(Filter {
                width: 200,
                start,
                protocol: Some(proto),
                port: Some(peer.port()),
                host: Some(rustwire_core::ip_blob(peer.ip().to_canonical())),
                ..Default::default()
            }))?
            else {
                bail!("port check")
            };
            println!(
                "proto={proto} recorded_peer={which} rx={} tx={}",
                v.rx, v.tx
            );
            if (v.rx, v.tx) == expected {
                verified += 1;
            }
        }
    }
    if strict {
        let latest = status(None)?;
        ensure!(
            initial
                == (
                    latest.service_started,
                    latest.lost,
                    latest.dropped,
                    latest.unsaved
                )
                && !latest.store_error,
            "capture changed during probe"
        );
        ensure!(
            verified == 4,
            "TCP/UDP peer direction does not match the controlled transfer ({verified}/4)"
        );
        println!(
            "PASS peer direction and exact bytes (4/4) service={}",
            latest.version
        );
        return Ok(());
    }
    for proto in [6, 17] {
        if let Some(ip) = local {
            for only_local in [false, true] {
                let Reply::History(v) = call(Request::History(Filter {
                    width: 200,
                    protocol: Some(proto),
                    host: only_local.then(|| rustwire_core::ip_blob(ip)),
                    ..Default::default()
                }))?
                else {
                    bail!("interface check")
                };
                println!(
                    "proto={proto} peer_is_self={only_local} rx={} tx={}",
                    v.rx, v.tx
                )
            }
        }
        let filter = Filter {
            start,
            end: now() + 1,
            width: 100,
            protocol: Some(proto),
            search: "traffic_check".into(),
            ..Default::default()
        };
        let Reply::History(v) = call(Request::History(filter.clone()))? else {
            bail!("history RPC mismatch")
        };
        println!(
            "protocol={proto} observed processes={} coverage={} samples={} gap_count={}",
            v.matches,
            v.covered,
            v.points.len(),
            v.gaps.len()
        );
        for entry in &v.rows {
            let Reply::Detail(d) = call(Request::Detail {
                filter: filter.clone(),
                app: entry.app,
                host: None,
            })?
            else {
                bail!("detail RPC mismatch")
            };
            println!(
                "matched bytes in={} out={} ports={} peer_count={}",
                entry.rx,
                entry.tx,
                d.endpoints.len(),
                d.peers
            );
        }
    }
    v4?;
    v6?;
    Ok(())
}
