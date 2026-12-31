//! Local UI fixture. Never installed by the app or mixed into its library.
use anyhow::{Context, Result};
use rusqlite::{Connection, params};
use rustwire_glasswire::{Cancel, prepare};
use std::{fs, path::PathBuf};

fn varint(mut v: u32, buf: &mut Vec<u8>) {
    while v > 127 {
        buf.push((v as u8) | 128);
        v >>= 7
    }
    buf.push(v as u8);
}
fn address(last: u8, regions: bool, endpoints: bool) -> Vec<u8> {
    // Optional host-view fixture. No packets are sent to these addresses.
    let ip = match (regions, last) {
        (true, 1) => [8, 8, 8, 8],
        (true, 2) => [192, 168, 2, 11],
        (true, 3) => [1, 0, 0, 1],
        (true, 4) => [114, 114, 114, 114],
        (true, 7) if endpoints => [129, 6, 15, 28],
        (true, 5..=7) => {
            let mut encoded = vec![8, 2, 26, 16];
            let peer = match last {
                5 => "2001:4860:4860::8888",
                6 => "fd00::20",
                _ => "2001:db8::2",
            };
            encoded.extend(peer.parse::<std::net::Ipv6Addr>().unwrap().octets());
            return encoded;
        }
        (true, 8) => [127, 0, 0, 1],
        (true, 9) => [100, 64, 80, 55],
        (true, 10) => [223, 5, 5, 5],
        (true, 11) => [9, 9, 9, 9],
        _ => [203, 0, 113, last],
    };
    let mut data = vec![8, 1, 16];
    varint(u32::from_le_bytes(ip), &mut data);
    data
}

const APPS: [(&str, &str); 16] = [
    ("Orbit Browser.exe", "assets.orbit.test"),
    ("飞帆云盘.exe", "sync.feifan.test"),
    ("Aurora Studio.exe", "render.aurora.test"),
    ("RiverChat.exe", "msg.river.test"),
    ("星河音乐.exe", "stream.xinghe.test"),
    ("Atlas Update.exe", "download.atlas.test"),
    ("Harbor Notes.exe", "notes.harbor.test"),
    ("Workspace.exe", "team.workspace.test"),
    ("Code Preview.exe", "preview.code.test"),
    ("DevBridge.exe", "ide.devbridge.test"),
    ("SnipDesk.exe", "img.snipdesk.test"),
    ("Relay Agent.exe", "relay.agent.test"),
    ("Mosaic Studio.exe", "app.mosaic.test"),
    ("Paper Plane.exe", "docs.paper.test"),
    ("Map Viewer.exe", "tiles.map.test"),
    ("Delta Player.exe", "video.delta.test"),
];
fn main() -> Result<()> {
    let mode = std::env::args_os().nth(2);
    let brands = mode.as_ref().is_some_and(|v| v == "--brands");
    let endpoints = mode.as_ref().is_some_and(|v| v == "--endpoints");
    let regions = brands || endpoints || mode.is_some_and(|v| v == "--regions");
    let address = |last| address(last, regions, endpoints);
    let root = PathBuf::from(
        std::env::args_os()
            .nth(1)
            .context("请指定新的合成样本目录")?,
    );
    if let Some(parent) = root.parent() {
        fs::create_dir_all(parent)?;
    }
    // Never reuse a user's library, even if it looks empty.
    fs::create_dir(&root)?;
    let source = root.join("backup");
    fs::create_dir_all(source.join("stats"))?;
    let lib = root.join("Library");
    fs::create_dir(&lib)?;
    // Hundreds of metadata rows otherwise force hundreds of separate
    // journal syncs on the same disk as the running monitor. Stage the
    // whole synthetic catalog, including both shard references, together.
    let mut catalog = Connection::open(source.join("glasswire.db"))?;
    let main = catalog.transaction()?;
    main.execute_batch(
        "CREATE TABLE stats_databases(filename,timestamp,scale);
      CREATE TABLE applications(id INTEGER PRIMARY KEY,data BLOB);
      CREATE TABLE hostnames(address BLOB,hostname BLOB);",
    )?;
    for i in 0..190 {
        let (exe, alias) = if let Some((name, domain)) = APPS.get(i) {
            (name.to_string(), domain.to_string())
        } else {
            (format!("Worker-{i}.exe"), format!("node-{i}.worker.test"))
        };
        let path = format!(r"C:\Program Files\RustWire Sample\{exe}");
        let mut bytes = vec![34, exe.len() as u8];
        bytes.extend(exe.bytes());
        bytes.extend([50, path.len() as u8]);
        bytes.extend(path.bytes());
        main.execute("INSERT INTO applications VALUES(?,?)", params![i, bytes])?;
        if regions && matches!(i, 1 | 5 | 7 | 8) {
            continue;
        }
        let alias = if endpoints {
            match i {
                0 => "dns.google".into(),
                2 => "cloudflare-dns.com".into(),
                3 | 4 | 9 | 10 => continue,
                6 => "time-a-g.nist.gov".into(),
                _ => alias,
            }
        } else if brands {
            match i {
                0 => "download-cdn.jetbrains.com".into(),
                2 => "chatgpt.com".into(),
                3 => "dl.google.com".into(),
                4 => "i0.hdslb.com".into(),
                6 => "raw.githubusercontent.com".into(),
                9 => "video.googlevideo.com".into(),
                10 => "img.qpic.cn".into(),
                11 => "chatgpt.com.example.test".into(),
                _ => alias,
            }
        } else {
            alias
        };
        if regions && !brands && !endpoints && i == 0 {
            main.execute(
                "INSERT INTO hostnames VALUES(?,?)",
                params![address(1), b"cdn.orbit.test".as_slice()],
            )?;
        }
        main.execute(
            "INSERT INTO hostnames VALUES(?,?)",
            params![address((i + 1) as u8), alias.as_bytes()],
        )?;
    }
    let end = 1_798_626_600_i64;
    for (step, start, stop, scale) in [
        (600, end - 86400 * 36 - 7200, end - 7200, 4),
        (1, end - 7200, end, 1),
    ] {
        let file = format!("glasswire_stats_{step}sec_{start}.db");
        main.execute(
            "INSERT INTO stats_databases VALUES(?,?,?)",
            params![file, start, scale],
        )?;
        let mut db = Connection::open(source.join("stats").join(file))?;
        db.execute_batch(
            "CREATE TABLE traffic_stats(timestamp INTEGER,app_id INTEGER,remote_host BLOB,
          remote_port INTEGER,remote_host_region BLOB,protocol INTEGER,flags INTEGER,
          inbound_bytes INTEGER,outbound_bytes INTEGER,threat_level INTEGER);",
        )?;
        let tx = db.transaction()?;
        {
            let mut add = tx.prepare("INSERT INTO traffic_stats VALUES(?,?,?,?,NULL,?,0,?,?,0)")?;
            let mut rng = 12439871u32;
            let mut next = || {
                rng = rng.wrapping_mul(1664525).wrapping_add(1013904223);
                rng as f64 / u32::MAX as f64
            };
            for t in (start..stop).step_by(step as usize) {
                if step == 600 && t.rem_euclid(86400) < 18000 {
                    continue;
                }
                let x = (t - start) as f64 / step as f64;
                let head = if step == 1 {
                    (t - end + 300).rem_euclid(300) as f64
                } else {
                    x % 300.
                };
                let pulse = |center: f64, width: f64| (-((head - center) / width).powi(2)).exp();
                for i in 0..16 {
                    let strength = 1.0 / (1. + i as f64).powf(1.38);
                    let rx = step as f64
                        * strength
                        * (1.2e6
                            + 1.0e6 * next()
                            + 6.3e5 * (x * 0.12).sin()
                            + 2.8e5 * (x * 0.61).sin()
                            + 4.3e6 * pulse(42., 13.)
                            + 8.5e6 * pulse(117., 23.)
                            + 2.9e6 * pulse(157., 6.)
                            + 5.8e6 * pulse(232., 22.)
                            + 1.2e7 * pulse(267., 4.))
                        * (next() * 0.4 + 0.8);
                    let tx = step as f64
                        * strength
                        * (3.8e5
                            + 3.3e5 * next()
                            + 9.7e4 * (x * 0.32).cos()
                            + 2.4e6 * pulse(73., 9.)
                            + 3.8e6 * pulse(191., 22.)
                            + 4.4e6 * pulse(237., 9.))
                        * (next() + 0.6);
                    let host = if next() > 0.8 {
                        ((i + 1) % 16 + 1) as u8
                    } else {
                        i as u8 + 1
                    };
                    add.execute(params![
                        t,
                        i,
                        address(host),
                        if i % 4 == 1 { 8443 } else { 443 },
                        if i % 3 == 1 { 17 } else { 6 },
                        rx as i64,
                        tx as i64
                    ])?;
                }
            }
            if step == 600 {
                for i in 16..190 {
                    add.execute(params![
                        start,
                        i,
                        address((i + 1) as u8),
                        443,
                        6,
                        i * 372,
                        i * 41
                    ])?;
                }
            }
        }
        tx.commit()?;
    }
    main.commit()?;
    drop(catalog);
    let stop = Cancel::default();
    let preview = prepare(&source, &stop, |_, _| {})?;
    let key = preview.fingerprint().to_owned();
    let path = lib.join(format!("glasswire-{key}.sqlite"));
    println!("{}", preview.publish(&path, &stop, |_, _| {})?);
    fs::write(root.join("synthetic-fixture.txt"), key)?;
    Ok(())
}
