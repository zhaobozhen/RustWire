//! A local, versioned, one-request-per-connection protocol. No path or SQL RPC.

#[cfg(windows)]
mod channel;
#[cfg(windows)]
pub mod security;
#[cfg(windows)]
#[path = "windows_impl.rs"]
mod windows_impl;
#[cfg(windows)]
pub use windows_impl::*;

#[cfg(not(windows))]
pub fn call(_req: rustwire_core::Request) -> anyhow::Result<rustwire_core::Reply> {
    anyhow::bail!("本机后台 IPC 在当前平台尚未交付；离线历史可直接查看")
}

#[cfg(test)]
mod tests {
    #[test]
    fn later_stalls_remain_visible_after_recovery_and_wire_roundtrip() {
        use rustwire_core::{WriteSample, WriterStats};
        let mut s = WriterStats::default();
        for (at, batch_ms, commit_ms, lock_wait_ms) in
            [(1, 39000, 38900, 0), (2, 2000, 1960, 1700), (3, 4, 3, 0)]
        {
            s.record(WriteSample {
                at,
                batch_ms,
                commit_ms,
                lock_wait_ms,
                ..Default::default()
            });
        }
        let v: WriterStats = serde_json::from_slice(&serde_json::to_vec(&s).unwrap()).unwrap();
        assert_eq!(v.slow_batches, 2);
        assert_eq!(v.slowest.unwrap().commit_ms, 38900);
        assert_eq!(v.last_slow.unwrap().lock_wait_ms, 1700);
        assert_eq!(v.last.unwrap().at, 3);
    }

    #[test]
    fn same_version_distinguishes_missing_and_empty_event_cursors() {
        use rustwire_core::Status;
        let mut status = Status {
            version: "0.3.0".into(),
            ..Default::default()
        };
        let legacy = serde_json::to_value(&status).unwrap();
        assert!(legacy.get("recent_event").is_none());
        let decoded: Status = serde_json::from_value(legacy).unwrap();
        assert_eq!(decoded.recent_event, None);
        assert_eq!(decoded.rates_valid, None);
        assert!(decoded.writer.is_none());
        let old_writer:rustwire_core::WriterStats=serde_json::from_str(
            r#"{"batch_max_ms":12,"commit_max_ms":10,"maintenance_max_ms":1,"busy_retries":0,"pending_max":3}"#
        ).unwrap();
        assert!(old_writer.last.is_none() && old_writer.slowest.is_none());
        assert_eq!(old_writer.commit_max_ms, 10);
        status.rates_valid = Some(false);
        status.writer = Some(Default::default());
        for cursor in [0, 42] {
            status.recent_event = Some(cursor);
            let current = serde_json::to_value(&status).unwrap();
            assert_eq!(current["recent_event"].as_i64(), Some(cursor));
            let decoded: Status = serde_json::from_value(current).unwrap();
            assert_eq!(decoded.recent_event, Some(cursor));
            assert_eq!(decoded.rates_valid, Some(false));
            assert_eq!(decoded.writer.unwrap().busy_retries, 0);
        }
    }
}
