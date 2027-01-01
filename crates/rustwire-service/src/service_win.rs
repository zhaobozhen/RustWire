#[path = "manager.rs"]
mod manager;
#[path = "scm.rs"]
mod scm;
use anyhow::{Result, bail};
use rustwire_core::{Reply, Request};
use rustwire_service::engine;
use std::sync::{Arc, atomic::AtomicBool};
use std::time::Duration;

fn diagnosis() -> Result<()> {
    if let Reply::Status(s) = rustwire_ipc::call(Request::Status)? {
        println!(
            "service={} capture={:?} uptime={}s process_events={} sequence={} adapters={} rows={} lost={} dropped={} store_error={} unsaved={} pending={} committed_at={}",
            s.version,
            s.state,
            rustwire_core::now() - s.service_started,
            s.process_events,
            s.generation,
            s.interfaces.len(),
            s.stored_rows,
            s.lost,
            s.dropped,
            s.store_error,
            s.unsaved
                .map_or_else(|| "unknown".into(), |v| v.to_string()),
            s.pending
                .map_or_else(|| "unknown".into(), |v| v.to_string()),
            s.committed_at
                .map_or_else(|| "unknown".into(), |v| v.to_string())
        );
        if let Some(w) = s.writer {
            println!(
                "batch_max_ms={} commit_max_ms={} maintenance_max_ms={} busy_retries={} pending_max={}",
                w.batch_max_ms,
                w.commit_max_ms,
                w.maintenance_max_ms,
                w.busy_retries,
                w.pending_max
            );
            if w.last.is_some() {
                println!("slow_batches={}", w.slow_batches);
            }
            for (label, sample) in [
                ("last", w.last),
                ("slowest", w.slowest),
                ("last_slow", w.last_slow),
            ] {
                if let Some(v) = sample {
                    println!(
                        "write={label} at={} ticks={} queue_ms={} batch_ms={} commit_ms={} lock_wait_ms={} commit_lock_ms={} retries={} commit_retries={} remaining={} saved={}",
                        v.at,
                        v.ticks,
                        v.queue_ms,
                        v.batch_ms,
                        v.commit_ms,
                        v.lock_wait_ms,
                        v.commit_lock_ms,
                        v.retries,
                        v.commit_retries,
                        v.remaining,
                        v.saved
                    );
                }
            }
        }
    } else {
        bail!("服务返回错误消息")
    }
    Ok(())
}
fn check() -> Result<()> {
    let tmp = tempfile::tempdir()?;
    let shared = Arc::new(engine::Shared::new(tmp.path().to_path_buf()));
    let stop = Arc::new(AtomicBool::new(false));
    let stop2 = stop.clone();
    let worker = shared.clone();
    let (sender, rx) = std::sync::mpsc::channel();
    let t = std::thread::spawn(move || {
        engine::run(worker, &stop2, || {
            let _ = sender.send(());
        })
    });
    rx.recv_timeout(Duration::from_secs(15))?;
    let replies = rustwire_ipc::roundtrip(
        Arc::new(move |r| shared.reply(r)),
        vec![
            Request::Status,
            Request::Subscribe { after: 0 },
            Request::Subscribe { after: 1 },
        ],
    );
    stop.store(true, std::sync::atomic::Ordering::Release);
    t.join()
        .map_err(|_| anyhow::anyhow!("后台测试异常退出"))??;
    for reply in replies? {
        if let Reply::Status(s) = reply {
            println!(
                "capture={:?} seq={} adapters={} stored={} loss={} error={}",
                s.state,
                s.generation,
                s.interfaces.len(),
                s.stored_rows,
                s.lost,
                s.store_error
            )
        }
    }
    tmp.close()?;
    Ok(())
}
pub fn run() -> anyhow::Result<()> {
    let args = std::env::args().skip(1).collect::<Vec<_>>();
    if args.len() > 1 {
        bail!("不支持额外参数")
    }
    match args.first().map(String::as_str) {
        Some("--service") => scm::start(),
        Some("--status") => diagnosis(),
        Some("--check") => check(),
        Some("--check-registration") => manager::check_registration(),
        Some("--install") => manager::manage(manager::Operation::Install),
        Some("--uninstall") => manager::manage(manager::Operation::Uninstall),
        Some("--rollback") => manager::manage(manager::Operation::Rollback),
        Some("--help") | None => {
            println!(
                "RustWire 后台服务 {}\n--status 查询状态   --check 临时自检   --check-registration 只读核验注册路径与自启\n管理员：--install 安装或升级   --rollback 回退   --uninstall 卸载并保留历史",
                env!("CARGO_PKG_VERSION")
            );
            Ok(())
        }
        _ => bail!("未知命令"),
    }
}
