use crate::{Reader, Store};
use anyhow::{Context, Result};
use rusqlite::{Connection, params};
use rustwire_core::{Alert, Feed, Kind, Policy, blob_ip, local_month};
use std::collections::HashMap;

const EXPIRE_BURST: &str = "DELETE FROM burst WHERE t<?";
pub(crate) const SCHEMA:&str="
CREATE TABLE IF NOT EXISTS policy(
 id INTEGER PRIMARY KEY, first INTEGER, hosts INTEGER, spike INTEGER, quota INTEGER,
 rate INTEGER, allowance INTEGER
) STRICT;
INSERT OR IGNORE INTO policy VALUES(1,1,1,1,0,50000000,100000000000);
CREATE TABLE IF NOT EXISTS seen(app INTEGER NOT NULL,ip BLOB NOT NULL,PRIMARY KEY(app,ip)) STRICT, WITHOUT ROWID;
CREATE TABLE IF NOT EXISTS alerts(
 id INTEGER PRIMARY KEY AUTOINCREMENT, at INTEGER NOT NULL,kind INTEGER NOT NULL,app INTEGER,host BLOB,amount INTEGER NOT NULL
) STRICT;
CREATE INDEX IF NOT EXISTS by_kind ON alerts(kind,id);
CREATE TABLE IF NOT EXISTS cooldown(app INTEGER PRIMARY KEY,at INTEGER NOT NULL) STRICT;
CREATE TABLE IF NOT EXISTS minute(t INTEGER PRIMARY KEY,bytes INTEGER NOT NULL) STRICT;
CREATE TABLE IF NOT EXISTS billing(id INTEGER PRIMARY KEY,month INTEGER NOT NULL,total INTEGER NOT NULL) STRICT;
CREATE TABLE IF NOT EXISTS notified(month INTEGER PRIMARY KEY) STRICT;
CREATE TABLE IF NOT EXISTS migrated(ym INTEGER PRIMARY KEY) STRICT;
";

fn policy(db: &Connection) -> Result<Policy> {
    Ok(db.query_row(
        "SELECT first,hosts,spike,quota,rate,allowance FROM policy WHERE id=1",
        [],
        |r| {
            Ok(Policy {
                first: r.get(0)?,
                hosts: r.get(1)?,
                spike: r.get(2)?,
                quota: r.get(3)?,
                bytes_per_second: r.get(4)?,
                monthly_bytes: r.get(5)?,
            })
        },
    )?)
}

// Never persisted or shared across writers. Clear on transaction rollback.
pub(crate) type SeenHosts = HashMap<(i64, std::net::IpAddr), i64>;

pub(crate) struct Tracker<'a> {
    seen: &'a mut SeenHosts,
    rules: Policy,
    previous_app: Option<(i64, i64)>,
    // Flows are ordered by event time and span at most 62 seconds.
    // Only the first local month could precede the delivery month.
    first_month_last_event: Option<(i64, i64)>,
    last_second: Option<(i64, i64)>,
    totals: HashMap<(i64, i64), u64>,
    rate: std::collections::BTreeMap<(i64, i64), u64>,
}
impl<'a> Tracker<'a> {
    pub fn new(db: &Connection, seen: &'a mut SeenHosts) -> Result<Self> {
        Ok(Self {
            rules: policy(db)?,
            previous_app: None,
            seen,
            first_month_last_event: None,
            last_second: None,
            totals: Default::default(),
            rate: Default::default(),
        })
    }
    pub fn observe(
        &mut self,
        db: &Connection,
        at: i64,
        id: i64,
        address: std::net::IpAddr,
        amount: u64,
        known: bool,
    ) -> Result<()> {
        if !known || amount == 0 {
            return Ok(());
        }
        if self.previous_app != Some((at, id)) {
            first_use(db, at, id, &[], amount, self.rules.first)?;
            self.previous_app = Some((at, id));
        }
        let key = (id, address);
        if self.seen.get(&key).is_none_or(|&first| first > at) {
            first_use(
                db,
                at,
                id,
                &rustwire_core::ip_blob(address),
                amount,
                self.rules.hosts,
            )?;
            if self.seen.len() >= 65536 {
                self.seen.clear();
            }
            self.seen.insert(key, at);
        }
        if self.rules.spike {
            let n = self.rate.entry((id, at)).or_default();
            *n = n.checked_add(amount).context("速率溢出")?;
        }
        Ok(())
    }
    pub fn volume(&mut self, at: i64, amount: u64) -> Result<()> {
        let month = match self.last_second {
            Some((t, m)) if at == t => m,
            _ => {
                let m = local_month(at)?;
                self.last_second = Some((at, m));
                m
            }
        };
        if self.first_month_last_event.is_none_or(|(m, _)| m == month) {
            self.first_month_last_event = Some((month, at));
        }
        let key = (at / 60 * 60, month);
        let n = self.totals.entry(key).or_default();
        *n = n.checked_add(amount).context("用量溢出")?;
        Ok(())
    }
    pub fn finish(self, db: &Connection, now: i64) -> Result<()> {
        let month = local_month(now)?;
        let mut current = 0u64;
        let mut minute=db.prepare_cached("INSERT INTO minute VALUES(?,?) ON CONFLICT(t) DO UPDATE SET bytes=bytes+excluded.bytes")?;
        for ((t, m), bytes) in self.totals {
            minute.execute(params![t, bytes])?;
            if m == month {
                current = current.checked_add(bytes).context("配额统计溢出")?;
            }
        }
        if db.execute(
            "UPDATE billing SET total=total+? WHERE id=1 AND month=?",
            params![current, month],
        )? == 0
        {
            let amount = monthly(db, month)?;
            db.execute(
                "INSERT OR REPLACE INTO billing VALUES(1,?,?)",
                params![month, amount],
            )?;
        }
        if self.rules.quota {
            // A late December event delivered in January can cross the old
            // threshold. Record it in its own month, never in the new bill.
            if let Some((m, t)) = self.first_month_last_event
                && m < month
            {
                let used = monthly(db, m)?;
                if used >= self.rules.monthly_bytes
                    && db.execute("INSERT OR IGNORE INTO notified VALUES(?)", [m])? == 1
                {
                    emit(db, t, Kind::Quota, None, None, used)?;
                }
            }
            let used: u64 =
                db.query_row("SELECT total FROM billing WHERE id=1", [], |r| r.get(0))?;
            if used >= self.rules.monthly_bytes
                && db.execute("INSERT OR IGNORE INTO notified VALUES(?)", [month])? == 1
            {
                emit(db, now, Kind::Quota, None, None, used)?
            }
        }
        if !self.rate.is_empty() {
            // Reuse the statements for every app, including during catch-up.
            // Keep collecting late fragments into the original event second.
            let mut add = db.prepare_cached(
                "INSERT INTO burst VALUES(?,?,?) ON CONFLICT(t,app)
                 DO UPDATE SET bytes=bytes+excluded.bytes",
            )?;
            let mut read = db.prepare_cached("SELECT bytes FROM burst WHERE t=? AND app=?")?;
            for ((id, at), bytes) in self.rate {
                add.execute(params![id, at, bytes])?;
                let total: u64 = read.query_row(params![at, id], |r| r.get(0))?;
                if total >= self.rules.bytes_per_second
                    && db
                        .prepare_cached(
                            "INSERT INTO cooldown VALUES(?,?) ON CONFLICT(app)
                     DO UPDATE SET at=excluded.at WHERE excluded.at>=at+600",
                        )?
                        .execute(params![id, at])?
                        == 1
                {
                    emit(db, at, Kind::Spike, Some(id), None, total)?;
                }
            }
        }
        db.prepare_cached(EXPIRE_BURST)?.execute([now - 60])?;
        db.prepare_cached("DELETE FROM first_window WHERE at<?")?
            .execute([now - 60])?;
        Ok(())
    }
}
// Remember only first-use alerts emitted in this writer's late-arrival
// window. TEMP participates in rollback and doesn't change the on-disk schema.
fn first_use(
    db: &Connection,
    at: i64,
    id: i64,
    address: &[u8],
    amount: u64,
    enabled: bool,
) -> Result<()> {
    let new = db
        .prepare_cached("INSERT OR IGNORE INTO seen(app,ip) VALUES(?,?)")?
        .execute(params![id, address])?
        != 0;
    if new && enabled {
        let (kind, host) = if address.is_empty() {
            (Kind::App, None)
        } else {
            (Kind::Host, Some(address))
        };
        emit(db, at, kind, Some(id), host, amount)?;
        let alert = db.last_insert_rowid();
        db.prepare_cached("INSERT OR REPLACE INTO first_window VALUES(?,?,?,?)")?
            .execute(params![id, address, at, alert])?;
    } else if !new {
        let mut earlier =
            db.prepare_cached("SELECT alert FROM first_window WHERE app=? AND ip=? AND at>?")?;
        if let Some(row) = earlier.query(params![id, address, at])?.next()? {
            let alert: i64 = row.get(0)?;
            db.execute(
                "UPDATE alerts SET at=?,amount=? WHERE id=?",
                params![at, amount, alert],
            )?;
            db.execute(
                "UPDATE first_window SET at=? WHERE app=? AND ip=?",
                params![at, id, address],
            )?;
        }
    }
    Ok(())
}
fn emit(
    db: &Connection,
    at: i64,
    kind: Kind,
    app: Option<i64>,
    ip: Option<&[u8]>,
    amount: u64,
) -> Result<()> {
    db.prepare_cached("INSERT INTO alerts(at,kind,app,host,amount) VALUES(?,?,?,?,?)")?
        .execute(params![at, kind as i64, app, ip, amount])?;
    Ok(())
}
fn monthly(db: &Connection, month: i64) -> Result<u64> {
    let end = local_month(month + 32 * 86400)?;
    Ok(db.query_row(
        "SELECT coalesce(sum(bytes),0) FROM minute WHERE t>=? AND t<?",
        params![month, end],
        |r| r.get(0),
    )?)
}
impl Store {
    pub fn configure(&mut self, p: &Policy) -> Result<()> {
        p.validate()?;
        self.index.execute(
            "UPDATE policy SET first=?,hosts=?,spike=?,quota=?,rate=?,allowance=? WHERE id=1",
            params![
                p.first,
                p.hosts,
                p.spike,
                p.quota,
                p.bytes_per_second,
                p.monthly_bytes
            ],
        )?;
        Ok(())
    }
    pub fn last_event(&self) -> Result<i64> {
        Ok(self
            .index
            .query_row("SELECT coalesce(max(id),0) FROM alerts", [], |r| r.get(0))?)
    }

    pub(crate) fn setup_events(&mut self) -> Result<()> {
        self.index.execute_batch(SCHEMA)?;
        // Time first: expiry seeks only the old prefix rather than scanning
        // all live app-seconds under the write lock. This is TEMP, never an
        // on-disk migration or part of a snapshot.
        self.index.execute_batch(
            "CREATE TEMP TABLE IF NOT EXISTS burst(
            app INTEGER,t INTEGER,bytes INTEGER,PRIMARY KEY(t,app)
        ) WITHOUT ROWID",
        )?;
        self.index.execute_batch(
            "CREATE TEMP TABLE IF NOT EXISTS first_window(
            app INTEGER,ip BLOB,at INTEGER,alert INTEGER,PRIMARY KEY(app,ip)
        ) WITHOUT ROWID;
        CREATE INDEX IF NOT EXISTS temp.first_window_time ON first_window(at);",
        )?;
        let list = self
            .index
            .prepare("SELECT ym FROM months WHERE ym NOT IN (SELECT ym FROM migrated)")?
            .query_map([], |r| r.get(0))?
            .collect::<rusqlite::Result<Vec<i32>>>()?;
        for ym in list {
            self.attach(&[ym])?;
            let tx = self.index.transaction()?;
            tx.execute_batch("INSERT OR IGNORE INTO seen SELECT DISTINCT app,X'' FROM shard.flow;
                INSERT OR IGNORE INTO seen SELECT DISTINCT app,host FROM shard.flow
                    WHERE proto!=6 OR tx>0 OR t>=(SELECT legacy_before FROM capture_meta);
                INSERT OR REPLACE INTO minute SELECT t/60*60,sum(rx)+sum(tx) FROM shard.flow GROUP BY 1;
                DELETE FROM billing;")?;
            tx.execute("INSERT INTO migrated VALUES(?)", [ym])?;
            tx.commit()?;
        }
        Ok(())
    }
}

impl Reader {
    pub fn alerts(&self, before: i64, kind: Option<Kind>, at: i64) -> Result<Feed> {
        let month = local_month(at)?;
        let mut list = self.db.prepare(
            "SELECT e.id,e.at,e.kind,coalesce(a.name,''),e.host,e.amount,e.app
            FROM alerts e LEFT JOIN apps a ON a.id=e.app
            WHERE (?1=0 OR e.id<?1) AND (?2 IS NULL OR e.kind=?2) ORDER BY e.id DESC LIMIT 101",
        )?;
        let mut rows = list.query(params![before, kind.map(|k| k as i64)])?;
        let mut items = Vec::new();
        while let Some(r) = rows.next()? {
            let host = r
                .get::<_, Option<Vec<u8>>>(4)?
                .and_then(|b| blob_ip(&b))
                .map(|ip| ip.to_string());
            items.push(Alert {
                id: r.get(0)?,
                at: r.get(1)?,
                kind: Kind::from_id(r.get(2)?).context("未知事件类型")?,
                app: r.get(6)?,
                title: r.get(3)?,
                host,
                value: r.get(5)?,
            })
        }
        let more = items.len() > 100;
        items.truncate(100);
        Ok(Feed {
            items,
            month_bytes: monthly(&self.db, month)?,
            month_start: month,
            policy: policy(&self.db)?,
            more,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn expiry_does_not_walk_the_unexpired_app_window() {
        let root = tempfile::tempdir().unwrap();
        let store = Store::open(root.path()).unwrap();
        let db = &store.index;
        db.execute_batch(
            "WITH RECURSIVE ids(i) AS (VALUES(1) UNION ALL SELECT i+1 FROM ids WHERE i<1000),
            seconds(t) AS (VALUES(0) UNION ALL SELECT t+1 FROM seconds WHERE t<60)
            INSERT INTO burst SELECT i,t,1 FROM ids CROSS JOIN seconds;",
        )
        .unwrap();
        let mut expire = db.prepare(EXPIRE_BURST).unwrap();
        assert_eq!(expire.execute([1]).unwrap(), 1000);
        assert_eq!(
            expire.get_status(rusqlite::StatementStatus::FullscanStep),
            0
        );
        assert_eq!(
            db.query_row("SELECT sum(bytes) FROM burst", [], |r| r.get::<_, i64>(0))
                .unwrap(),
            60_000
        );
    }
}
