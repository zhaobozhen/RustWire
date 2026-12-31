#[cfg(windows)]
mod imp {
    //! Short local-only verification. Never prints application paths, PIDs or peer addresses.
    use anyhow::{Result, ensure};
    use rustwire_collector::Collector;
    use std::{
        io::{Read, Write},
        net::{TcpListener, TcpStream, UdpSocket},
        thread,
        time::Duration,
    };

    fn exercise(ip: &str) -> Result<usize> {
        let listener = TcpListener::bind((ip, 0))?;
        let mut client = TcpStream::connect(listener.local_addr()?)?;
        let (mut server, _) = listener.accept()?;
        let mut buf = [0u8; 4096];
        client.write_all(&buf)?;
        server.read_exact(&mut buf)?;
        let udp = UdpSocket::bind((ip, 0))?;
        udp.set_read_timeout(Some(Duration::from_secs(2)))?;
        let count = udp.send_to(&buf[..800], udp.local_addr()?)?;
        ensure!(
            udp.recv_from(&mut buf)?.0 == count,
            "incorrect datagram length"
        );
        Ok(4096 + count)
    }
    pub fn run() -> anyhow::Result<()> {
        let mut c = Collector::start();
        println!("state={:?}", c.state());
        println!(
            "loopback control v4={} v6={:?}",
            exercise("127.0.0.1")?,
            exercise("::1")
        );
        for _ in 0..4 {
            thread::sleep(Duration::from_secs(1));
            let t = c.sample();
            println!(
                "state={:?} process_events={} adapters={} measured={} flows={} attributed={} loss={} loop_rx={} loop_tx={}",
                t.state,
                t.process_events,
                t.interfaces.len(),
                t.interfaces.iter().filter(|i| i.valid).count(),
                t.flows.len(),
                t.flows.iter().filter(|f| f.app.created > 0).count(),
                t.lost,
                t.loopback.rx,
                t.loopback.tx
            );
        }
        Ok(())
    }
}

#[cfg(windows)]
fn main() -> anyhow::Result<()> {
    imp::run()
}

#[cfg(not(windows))]
fn main() {}
