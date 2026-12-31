#[cfg(target_os = "macos")]
mod probe {
    use anyhow::{Context, Result, ensure};
    use rustwire_collector::{AdapterMonitor, MacObserver, macos::Observation};
    use rustwire_core::Bytes;
    use std::{
        collections::HashSet,
        io::{Read, Write},
        net::{SocketAddr, TcpListener, TcpStream, UdpSocket},
        process::Command,
        sync::atomic::AtomicBool,
        thread,
        time::{Duration, Instant},
    };

    struct Pair {
        sender: TcpStream,
        receiver: TcpStream,
        outlet: UdpSocket,
        inlet: UdpSocket,
        tcp_hits: usize,
        udp_hits: usize,
    }

    const BLOCK: usize = 4096;
    const FORWARD: u64 = 32 * BLOCK as u64;
    const RETURN: u64 = 2 * BLOCK as u64;
    const SHORT: usize = 30;

    impl Pair {
        fn open(host: &str) -> Result<Self> {
            let listener = TcpListener::bind((host, 0))?;
            let sender = TcpStream::connect(listener.local_addr()?)?;
            let (receiver, _) = listener.accept()?;
            let outlet = UdpSocket::bind((host, 0))?;
            let inlet = UdpSocket::bind((host, 0))?;
            outlet.connect(inlet.local_addr()?)?;
            inlet.connect(outlet.local_addr()?)?;
            let limit = Some(Duration::from_millis(500));
            for stream in [&sender, &receiver] {
                stream.set_read_timeout(limit)?;
                stream.set_write_timeout(limit)?;
                stream.set_nodelay(true)?;
            }
            for socket in [&outlet, &inlet] {
                socket.set_read_timeout(limit)?;
                socket.set_write_timeout(limit)?;
            }
            Ok(Self {
                sender,
                receiver,
                outlet,
                inlet,
                tcp_hits: 0,
                udp_hits: 0,
            })
        }

        fn transfer(&self) -> Result<()> {
            let payload = [0x55; BLOCK];
            let mut buffer = [0; BLOCK];
            for (mut writer, mut reader, udp_writer, udp_reader, amount) in [
                (
                    &self.sender,
                    &self.receiver,
                    &self.outlet,
                    &self.inlet,
                    FORWARD,
                ),
                (
                    &self.receiver,
                    &self.sender,
                    &self.inlet,
                    &self.outlet,
                    RETURN,
                ),
            ] {
                for _ in 0..amount / BLOCK as u64 {
                    writer.write_all(&payload)?;
                    reader.read_exact(&mut buffer)?;
                    ensure!(payload == buffer);
                    ensure!(udp_writer.send(&payload)? == BLOCK);
                    ensure!(udp_reader.recv(&mut buffer)? == BLOCK && buffer == payload);
                }
            }
            Ok(())
        }

        fn check(&mut self, sample: &Observation, birth: u64) -> Result<()> {
            let speed = |protocol, local: SocketAddr, remote: SocketAddr| -> Option<Bytes> {
                let mut matches = sample.table.rows.iter().filter(|row| {
                    let key = &row.key;
                    key.pid == std::process::id()
                        && key.birth == birth
                        && key.protocol == protocol
                        && key.local.port() == local.port()
                        && key.local.is_ipv6() == local.is_ipv6()
                        && (key.local.ip().is_unspecified() || key.local == local)
                        && (key.remote == Some(remote) || (protocol == 17 && key.remote.is_none()))
                });
                let rate = matches.next()?.bytes?;
                matches.next().is_none().then_some(rate)
            };
            for (protocol, local, remote, hits) in [
                (
                    6,
                    self.sender.local_addr()?,
                    self.receiver.local_addr()?,
                    &mut self.tcp_hits,
                ),
                (
                    17,
                    self.outlet.local_addr()?,
                    self.inlet.local_addr()?,
                    &mut self.udp_hits,
                ),
            ] {
                if let (Some(client), Some(server)) = (
                    speed(protocol, local, remote),
                    speed(protocol, remote, local),
                ) && client.total() > 0
                    && server.total() > 0
                {
                    ensure!(
                        client.tx > client.rx && server.rx > server.tx,
                        "方向不符 protocol={protocol}"
                    );
                    ensure!(
                        client.rx > 0 && server.tx > 0,
                        "回传方向缺失 protocol={protocol}"
                    );
                    *hits += 1;
                }
            }
            Ok(())
        }
    }

    fn short_lived() -> Result<HashSet<u16>> {
        let target = UdpSocket::bind("127.0.0.1:0")?;
        target.set_read_timeout(Some(Duration::from_millis(500)))?;
        let mut issued = HashSet::new();
        for _ in 0..SHORT {
            let socket = UdpSocket::bind("127.0.0.1:0")?;
            issued.insert(socket.local_addr()?.port());
            socket.send_to(&[1; 64], target.local_addr()?)?;
            ensure!(target.recv(&mut [0; 64])? == 64);
            thread::sleep(Duration::from_millis(55));
            drop(socket);
            thread::sleep(Duration::from_millis(45));
        }
        Ok(issued)
    }

    fn usage(who: i32) -> Result<(f64, i64)> {
        let mut usage = std::mem::MaybeUninit::<libc::rusage>::zeroed();
        ensure!(unsafe { libc::getrusage(who, usage.as_mut_ptr()) } == 0);
        let info = unsafe { usage.assume_init() };
        let seconds = |time: libc::timeval| time.tv_sec as f64 + time.tv_usec as f64 / 1e6;
        Ok((
            seconds(info.ru_utime) + seconds(info.ru_stime),
            info.ru_maxrss,
        ))
    }

    fn reference() -> Result<Bytes> {
        let out = Command::new("/usr/sbin/netstat")
            .args(["-ibn", "-I", "lo0"])
            .output()?;
        ensure!(out.status.success(), "无法读取回环参考值");
        let text = std::str::from_utf8(&out.stdout)?;
        let line = text
            .lines()
            .find(|line| line.contains("<Link#"))
            .context("缺少回环计数")?;
        let fields: Vec<_> = line.split_whitespace().rev().collect();
        Ok(Bytes {
            rx: fields.get(4).context("无接收计数")?.parse()?,
            tx: fields.get(1).context("无发送计数")?.parse()?,
        })
    }

    pub fn run() -> Result<()> {
        let count: usize = std::env::args()
            .nth(1)
            .map(|arg| arg.parse())
            .transpose()?
            .unwrap_or(8);
        ensure!((6..=3600).contains(&count), "采样次数应为 6 至 3600");
        let mut observer = MacObserver::default();
        let mut adapters = AdapterMonitor::default();
        let mut pairs = [Pair::open("127.0.0.1")?, Pair::open("::1")?];
        let identity =
            rustwire_collector::lookup(std::process::id()).context("无法确认自身进程启动时间")?;
        ensure!(!identity.path.is_empty());
        let stop = AtomicBool::new(false);
        for pair in &mut pairs {
            pair.transfer()?;
        }
        let mut observed_ports = HashSet::new();
        let mut delays = Vec::new();
        let mut measured_bytes = 0.0;
        let mut valid = 0;
        let mut process_hits = 0;
        let mut max_rows = 0;
        let mut missed = 0;
        let before = reference()?;
        let own = usage(libc::RUSAGE_SELF)?.0;
        let children = usage(libc::RUSAGE_CHILDREN)?.0;
        let mut last = Instant::now();
        adapters.sample()?;
        let start = Instant::now();
        let short = thread::spawn(short_lived);
        for step in 0..count {
            thread::sleep(
                (start + Duration::from_secs(step as u64))
                    .saturating_duration_since(Instant::now()),
            );
            let interfaces = adapters.sample()?;
            let at = Instant::now();
            let interval = at.duration_since(last).as_secs_f64();
            last = at;
            let loopback = interfaces
                .iter()
                .find(|nic| nic.name == "lo0")
                .context("缺少回环网卡")?;
            if loopback.valid {
                measured_bytes += loopback.bytes.rx as f64 * interval;
                valid += 1;
            }
            let sample = observer.sample(&stop)?;
            delays.push(at.elapsed().as_millis());
            max_rows = max_rows.max(sample.table.rows.len());
            missed += sample.table.missing;
            if sample
                .processes
                .iter()
                .any(|row| row.app == identity && row.speed.is_some_and(|rate| rate.total() > 0))
            {
                process_hits += 1;
            }
            for row in &sample.table.rows {
                if row.key.pid == identity.pid
                    && row.key.birth == identity.created
                    && row.key.protocol == 17
                {
                    observed_ports.insert(row.key.local.port());
                }
            }
            for pair in &mut pairs {
                pair.check(&sample, identity.created)?;
                if step + 1 < count {
                    pair.transfer()?;
                }
            }
        }
        let issued = short
            .join()
            .map_err(|_| anyhow::anyhow!("短连接测试线程退出"))??;
        let elapsed = start.elapsed().as_secs_f64();
        let (cpu, rss) = usage(libc::RUSAGE_SELF)?;
        let (helpers, helper_rss) = usage(libc::RUSAGE_CHILDREN)?;
        let after = reference()?;
        let expected = (FORWARD + RETURN) * 4 * (count - 1) as u64;
        let delta = after.rx.checked_sub(before.rx).context("网卡计数重置")?;
        delays.sort_unstable();
        println!(
            "frames={count} seconds={elapsed:.2} peak_rows={max_rows} skipped={missed} process_rates={process_hits} sample_ms_p50={} sample_ms_max={}",
            delays[count / 2],
            delays[count - 1]
        );
        println!(
            "parent_cpu_pct={:.2} helpers_cpu_pct={:.2} parent_peak_kib={} max_child_kib={}",
            (cpu - own) * 100.0 / elapsed,
            (helpers - children) * 100.0 / elapsed,
            rss / 1024,
            helper_rss / 1024
        );
        println!(
            "payload_bytes={expected} lo_rx_estimated={measured_bytes:.0} lo_rx_reference={delta} valid_intervals={valid}"
        );
        println!(
            "short_udp_unique={} observed={} lifetime_ms=55",
            issued.len(),
            issued.intersection(&observed_ports).count()
        );
        for (index, pair) in pairs.iter().enumerate() {
            println!(
                "ipv{} tcp_directions={} udp_directions={}",
                if index == 0 { 4 } else { 6 },
                pair.tcp_hits,
                pair.udp_hits
            );
        }
        ensure!(
            process_hits > 0 && valid > 0 && measured_bytes >= expected as f64 && delta >= expected
        );
        ensure!(
            pairs
                .iter()
                .all(|pair| pair.tcp_hits >= 2 && pair.udp_hits >= 2),
            "未取得足够的双向有效样本"
        );
        Ok(())
    }
}

#[cfg(target_os = "macos")]
fn main() -> anyhow::Result<()> {
    probe::run()
}

#[cfg(not(target_os = "macos"))]
fn main() {
    eprintln!("此观测检查需要 macOS");
    std::process::exit(1)
}
