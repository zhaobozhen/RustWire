use crate::Store;
use anyhow::{Result, ensure};
use rusqlite::{Connection, params};

// Only close complete target windows. This keeps all old and new rows disjoint
// at every retention boundary (including a restart during maintenance).
fn tier(now: i64) -> String {
    format!(
        "CASE
      WHEN step<3600 AND t/3600*3600+3600<={} THEN 3600
      WHEN step<600 AND t/600*600+600<={} THEN 600
      WHEN step<30 AND t/30*30+30<={} THEN 30
      ELSE step END",
        now - 90 * 86400,
        now - 7 * 86400,
        now - 86400
    )
}
fn compact(db: &Connection, table: &str, keys: &str, amounts: &[&str], now: i64) -> Result<()> {
    let target = tier(now);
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
    let selection =
        format!("SELECT *,{target} AS next_step FROM shard.{table} WHERE ({target})>step");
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
        "DELETE FROM shard.{table} WHERE ({target})>step;
        INSERT INTO shard.{table} SELECT * FROM revised;DROP TABLE revised;"
    ))?;
    Ok(())
}
impl Store {
    pub fn compact(&mut self, now: i64) -> Result<usize> {
        let candidates = {
            let mut stmt=self.index.prepare("SELECT ym FROM months WHERE start<=?1-86400 AND rolled<=?1-3600 AND (rolled=0 OR rolled<end+90*86400) ORDER BY ym")?;
            stmt.query_map([now], |r| r.get::<_, i32>(0))?
                .collect::<rusqlite::Result<Vec<_>>>()?
        };
        for ym in &candidates {
            self.attach(&[*ym])?;
            let tx = self.index.transaction()?;
            compact(&tx, "flow", "app,host,port,proto", &["rx", "tx"], now)?;
            compact(&tx, "adapters", "luid", &["rx", "tx"], now)?;
            compact(&tx, "coverage", "", &["seconds"], now)?;
            tx.execute("UPDATE months SET rolled=?1 WHERE ym=?2", params![now, ym])?;
            tx.commit()?;
        }
        Ok(candidates.len())
    }
}
