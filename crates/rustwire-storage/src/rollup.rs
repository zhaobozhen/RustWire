use crate::Store;
use anyhow::{Result, ensure};
use rusqlite::{Connection, params};

// Only close complete target windows. This keeps all old and new rows disjoint
// at every retention boundary (including a restart during maintenance).
const TIERS: [(i64, i64); 3] = [(3600, 90), (600, 7), (30, 1)];

// Only the newly eligible bands can have a finer representation. Every
// individual band is a range on the shard primary key, so a one-hour pass
// never has to scan a full month. A long downtime can merge the three bands.
fn bands(previous: i64, now: i64) -> String {
    let mut ranges = Vec::<(i64, i64)>::new();
    for (step, days) in TIERS {
        let closed = |at: i64| (at - days * 86400).max(0) / step * step;
        let a = closed(previous);
        let z = closed(now);
        if a >= z {
            continue;
        }
        if let Some(last) = ranges.last_mut()
            && a <= last.1
        {
            last.1 = last.1.max(z);
        } else {
            ranges.push((a, z));
        }
    }
    if ranges.is_empty() {
        return "0".into();
    }
    ranges
        .iter()
        .map(|(a, z)| format!("(t>={a} AND t<{z})"))
        .collect::<Vec<_>>()
        .join(" OR ")
}

fn tier(now: i64, cutoff: i64) -> String {
    let mut expression = String::from("CASE ");
    for (step, days) in TIERS {
        // Old TCP ingress and accurately attributed traffic must never
        // share one time key. Leave the crossing bucket at a finer tier.
        let begin = format!("t/{step}*{step}");
        let end = format!("({begin}+{step})");
        let eligible = now - days * 86400;
        expression += &format!(
            "WHEN step<{step} AND {end}<={eligible} AND ({begin}>={cutoff} OR {end}<={cutoff}) THEN {step} "
        );
    }
    expression + "ELSE step END"
}
fn compact(
    db: &Connection,
    table: &str,
    keys: &str,
    amounts: &[&str],
    target: &str,
    window: &str,
) -> Result<()> {
    let totals = amounts
        .iter()
        .map(|s| format!("SUM({s}) AS {s}"))
        .collect::<Vec<_>>()
        .join(",");
    let dims = if keys.is_empty() {
        String::new()
    } else {
        format!(",{keys}")
    };
    let eligible = format!("({window}) AND ({target})>step");
    let selection = format!("SELECT *,{target} AS next_step FROM shard.{table} WHERE {eligible}");
    let verify = format!("SELECT {totals}{dims} FROM revised GROUP BY 1=1{dims}");
    let base = format!("SELECT {totals}{dims} FROM ({selection}) GROUP BY 1=1{dims}");
    db.execute_batch(&format!(
        "CREATE TEMP TABLE revised AS SELECT t/next_step*next_step AS ts,next_step{dims},{totals}
        FROM ({selection}) GROUP BY ts,next_step{dims};"
    ))?;
    for (lhs, rhs) in [(&base, &verify), (&verify, &base)] {
        let different: bool =
            db.query_row(&format!("SELECT EXISTS({lhs} EXCEPT {rhs})"), [], |r| {
                r.get(0)
            })?;
        ensure!(!different, "留存聚合对账失败");
    }
    db.execute_batch(&format!(
        "DELETE FROM shard.{table} WHERE {eligible};
        INSERT INTO shard.{table} SELECT * FROM revised;DROP TABLE revised;"
    ))?;
    Ok(())
}
impl Store {
    pub fn compact(&mut self, now: i64) -> Result<usize> {
        crate::month(now)?;
        let cutoff = self.index.query_row(
            "SELECT legacy_before FROM capture_meta WHERE id=1",
            [],
            |r| r.get(0),
        )?;
        let target = tier(now, cutoff);
        let candidates = {
            let mut stmt=self.index.prepare("SELECT ym,rolled FROM months WHERE start<=?1-86400 AND rolled<=?1-3600 AND (rolled=0 OR rolled<(end+3599)/3600*3600+90*86400) ORDER BY ym")?;
            stmt.query_map([now], |r| Ok((r.get::<_, i32>(0)?, r.get::<_, i64>(1)?)))?
                .collect::<rusqlite::Result<Vec<_>>>()?
        };
        for (ym, previous) in &candidates {
            ensure!(*previous >= 0, "分片维护时间无效");
            let window = bands(*previous, now);
            self.attach(&[*ym])?;
            let tx = self.index.transaction()?;
            compact(
                &tx,
                "flow",
                "app,host,port,proto",
                &["rx", "tx"],
                &target,
                &window,
            )?;
            compact(&tx, "adapters", "luid", &["rx", "tx"], &target, &window)?;
            compact(&tx, "coverage", "", &["seconds"], &target, &window)?;
            tx.execute("UPDATE months SET rolled=?1 WHERE ym=?2", params![now, ym])?;
            tx.commit()?;
        }
        Ok(candidates.len())
    }
}

#[cfg(test)]
mod tests {
    use crate::Store;
    use std::sync::{
        Arc,
        atomic::{AtomicUsize, Ordering},
    };

    #[test]
    fn hourly_rollup_does_not_scan_the_newest_day() {
        let dir = tempfile::tempdir().unwrap();
        let mut store = Store::open(dir.path()).unwrap();
        let t = 1_704_067_200_i64;
        let now = t + 2 * 86400;
        store.attach(&[202401]).unwrap();
        store
            .index
            .execute(
                "INSERT INTO months VALUES(202401,?1,?2,?3)",
                [now - 90000, now, now - 3600],
            )
            .unwrap();
        store
            .index
            .execute(
                "WITH RECURSIVE seq(t) AS (SELECT ?1 UNION ALL SELECT t+1 FROM seq WHERE t+1<?2)
             INSERT INTO shard.coverage SELECT t,1,1 FROM seq",
                [now - 90000, now],
            )
            .unwrap();
        let steps = Arc::new(AtomicUsize::new(0));
        let cost = steps.clone();
        store
            .index
            .progress_handler(
                1000,
                Some(move || {
                    cost.fetch_add(1, Ordering::Relaxed);
                    false
                }),
            )
            .unwrap();
        store.compact(now).unwrap();
        let operations = steps.load(Ordering::Relaxed) * 1000;
        let totals: (i64, i64, i64) = store
            .index
            .query_row(
                "SELECT SUM(seconds), SUM(step=30), SUM(step=1) FROM shard.coverage",
                [],
                |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)),
            )
            .unwrap();
        assert_eq!(totals, (90000, 120, 86400));
        // Count virtual machine work, not wall time: this is stable even on
        // a busy developer desktop sharing the same physical drive.
        eprintln!("hourly coverage rollup: ~{operations} SQLite VM instructions");
        assert!(operations < 1_500_000, "scanned unrelated retained history");
    }
}
