use crate::source::{Source, open};
use anyhow::{Context, Result, ensure};
use std::collections::BTreeMap;
use std::fmt::{Display, Formatter};

#[derive(Default, Debug, PartialEq, Eq, Copy, Clone)]
pub(crate) struct Counts {
    pub rows: i64,
    pub rx: i64,
    pub tx: i64,
}

impl Counts {
    fn add(&mut self, b: Self) -> Result<()> {
        self.rows = self.rows.checked_add(b.rows).context("行数溢出")?;
        self.rx = self.rx.checked_add(b.rx).context("接收字节溢出")?;
        self.tx = self.tx.checked_add(b.tx).context("发送字节溢出")?;
        Ok(())
    }
}

#[derive(Debug)]
pub(crate) struct Bucket {
    pub part: usize,
    pub time: i64,
    pub step: i64,
    pub counts: Counts,
}

#[derive(Debug, Default)]
struct Window {
    totals: Counts,
    buckets: Vec<Bucket>,
}

#[derive(Debug, Default)]
pub struct Report {
    pub shards: [usize; 3],
    pub verified_files: usize,
    pub orphan_files: usize,
    pub raw_rows: i64,
    pub matched: i64,
    pub finer_wins: i64,
    pub coarser_wins: i64,
    pub start: i64,
    pub end: i64,
    pub rows: i64,
    pub received: i64,
    pub sent: i64,
}

impl Display for Report {
    fn fmt(&self, f: &mut Formatter<'_>) -> std::fmt::Result {
        writeln!(
            f,
            "分片 1s / 30s / 600s：{} / {} / {}",
            self.shards[0], self.shards[1], self.shards[2]
        )?;
        writeln!(
            f,
            "清单核对：{} 文件（0 表示无清单）；跳过孤立伴随文件：{}",
            self.verified_files, self.orphan_files
        )?;
        writeln!(
            f,
            "重叠窗口：一致 {}；差异选细 {}，选粗 {}",
            self.matched, self.finer_wins, self.coarser_wins
        )?;
        writeln!(
            f,
            "记录：{} → {}；时间边界（UTC 秒）：[{}, {})",
            self.raw_rows, self.rows, self.start, self.end
        )?;
        write!(f, "接收 {} B，发送 {} B", self.received, self.sent)
    }
}

pub(crate) struct Plan {
    pub report: Report,
    pub selected: Vec<Bucket>,
}

impl Plan {
    pub fn build(
        source: &Source,
        cancel: &crate::Cancel,
        notify: &mut impl FnMut(usize, usize),
    ) -> Result<Self> {
        let mut report = Report {
            verified_files: source.checked,
            orphan_files: source.orphans,
            ..Report::default()
        };
        let mut levels: [BTreeMap<i64, Bucket>; 3] = Default::default();
        for (part, shard) in source.parts.iter().enumerate() {
            notify(part, source.parts.len());
            ensure!(!cancel.load(std::sync::atomic::Ordering::Relaxed), "已取消");
            let level = match shard.step {
                1 => 0,
                30 => 1,
                600 => 2,
                _ => unreachable!(),
            };
            report.shards[level] += 1;
            let db = open(&shard.path)?;
            crate::watch(&db, cancel);
            ensure!(
                db.table_exists(None, "traffic_stats")?,
                "缺少 traffic_stats 表"
            );
            db.prepare("SELECT remote_host,remote_port,remote_host_region,protocol,flags,threat_level FROM traffic_stats LIMIT 0")?;
            let mut stmt = db.prepare(
                "SELECT timestamp,COUNT(*),SUM(inbound_bytes),SUM(outbound_bytes),
                MAX(typeof(inbound_bytes)!='integer' OR typeof(outbound_bytes)!='integer'
                OR typeof(app_id)!='integer' OR inbound_bytes<0 OR outbound_bytes<0)
                FROM traffic_stats GROUP BY timestamp",
            )?;
            let mut rows = stmt.query([])?;
            while let Some(row) = rows.next()? {
                let time: i64 = row.get(0)?;
                ensure!(
                    time >= shard.start
                        && time % shard.step == 0
                        && time <= 253402300800 - shard.step,
                    "时间戳不在有效范围或未对齐"
                );
                ensure!(row.get::<_, i64>(4)? == 0, "非法应用 ID 或字节值");
                let counts = Counts {
                    rows: row.get(1)?,
                    rx: row.get(2)?,
                    tx: row.get(3)?,
                };
                report.raw_rows = report
                    .raw_rows
                    .checked_add(counts.rows)
                    .context("行数溢出")?;
                let b = Bucket {
                    part,
                    time,
                    step: shard.step,
                    counts,
                };
                ensure!(
                    levels[level].insert(time, b).is_none(),
                    "同精度分片有重复时间窗口"
                );
            }
        }

        // Reconcile whole windows across the entire source before filtering by app or host.
        let mut selected = Vec::new();
        for (step, level) in [1, 30, 600].into_iter().zip(levels) {
            let mut grouped = BTreeMap::<i64, Window>::new();
            for b in selected.drain(..) {
                let b: Bucket = b;
                let window = grouped.entry(b.time / step * step).or_default();
                window.totals.add(b.counts)?;
                window.buckets.push(b);
            }
            for (time, coarse) in level {
                let window = grouped.entry(time).or_default();
                if !window.buckets.is_empty() {
                    let fine = window.totals;
                    if fine.rx >= coarse.counts.rx && fine.tx >= coarse.counts.tx {
                        if fine.rx == coarse.counts.rx && fine.tx == coarse.counts.tx {
                            report.matched += 1
                        } else {
                            report.finer_wins += 1
                        }
                        continue;
                    }
                    report.coarser_wins += 1;
                }
                window.buckets.clear();
                window.buckets.push(coarse);
            }
            selected.extend(grouped.into_values().flat_map(|w| w.buckets));
        }
        report.start = selected.first().context("无有效流量记录")?.time;
        let last = selected.last().unwrap();
        report.end = last.time + last.step;
        let mut total = Counts::default();
        for b in &selected {
            total.add(b.counts)?
        }
        report.rows = total.rows;
        report.received = total.rx;
        report.sent = total.tx;
        notify(source.parts.len(), source.parts.len());
        Ok(Self { report, selected })
    }
}
