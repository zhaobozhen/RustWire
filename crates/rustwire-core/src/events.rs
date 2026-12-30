use anyhow::{Context, Result, ensure};
use chrono::{DateTime, Datelike, Local, TimeZone};
use serde::{Deserialize, Serialize};

#[derive(Serialize, Deserialize, Debug, Default, Clone, Copy, PartialEq, Eq)]
#[repr(i64)]
pub enum Kind {
    #[default]
    App = 1,
    Host = 2,
    Spike = 3,
    Quota = 4,
}
impl Kind {
    pub fn from_id(id: i64) -> Option<Self> {
        match id {
            1 => Some(Self::App),
            2 => Some(Self::Host),
            3 => Some(Self::Spike),
            4 => Some(Self::Quota),
            _ => None,
        }
    }
    pub fn title(self) -> &'static str {
        match self {
            Self::App => "首次联网",
            Self::Host => "新主机",
            Self::Spike => "流量突增",
            Self::Quota => "月度配额",
        }
    }
}
#[derive(Serialize, Deserialize, Debug, Clone, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub struct Policy {
    pub first: bool,
    pub hosts: bool,
    pub spike: bool,
    pub quota: bool,
    pub bytes_per_second: u64,
    pub monthly_bytes: u64,
}
impl Default for Policy {
    fn default() -> Self {
        Self {
            first: true,
            hosts: true,
            spike: true,
            quota: false,
            bytes_per_second: 50_000_000,
            monthly_bytes: 100_000_000_000,
        }
    }
}
impl Policy {
    pub fn validate(&self) -> Result<()> {
        ensure!(
            (1000..=1_000_000_000_000).contains(&self.bytes_per_second),
            "速率阈值越界"
        );
        ensure!(
            (1_000_000..=1_000_000_000_000_000).contains(&self.monthly_bytes),
            "套餐配额越界"
        );
        Ok(())
    }
}
#[derive(Serialize, Deserialize, Debug, Default, Clone)]
pub struct Alert {
    pub id: i64,
    pub at: i64,
    pub kind: Kind,
    #[serde(default)]
    pub app: Option<i64>,
    pub title: String,
    pub host: Option<String>,
    pub value: u64,
}
#[derive(Serialize, Deserialize, Debug, Default, Clone)]
pub struct Feed {
    pub items: Vec<Alert>,
    pub month_bytes: u64,
    pub month_start: i64,
    pub policy: Policy,
    pub more: bool,
}
#[derive(Serialize, Deserialize, Debug, Clone, Copy, PartialEq, Eq)]
pub enum Operation {
    Backup,
    Clear { start: i64, end: i64 },
    Restore { slot: u64 },
    Forget { slot: u64 },
}
impl Operation {
    pub fn validate(self) -> Result<()> {
        match self {
            Self::Clear { start, end } => ensure!(
                start >= 0 && start < end && end <= 253402300800,
                "清理区间无效"
            ),
            Self::Restore { slot } | Self::Forget { slot } => {
                ensure!(i64::try_from(slot).is_ok(), "无效备份编号")
            }
            _ => (),
        }
        Ok(())
    }
    pub fn name(self) -> &'static str {
        match self {
            Self::Backup => "备份",
            Self::Clear { .. } => "清理",
            Self::Restore { .. } => "恢复",
            Self::Forget { .. } => "删除备份",
        }
    }
}
#[derive(Serialize, Deserialize, Debug, Clone)]
pub struct Backup {
    pub slot: u64,
    pub created: i64,
    pub bytes: u64,
    pub start: i64,
    pub end: i64,
    pub reason: String,
}
#[derive(Serialize, Deserialize, Debug, Clone)]
pub struct Job {
    pub id: u64,
    pub op: Operation,
    pub percent: u8,
    pub finished: bool,
    pub message: String,
    pub success: bool,
}
impl Job {
    pub fn begin(id: u64, op: Operation) -> Self {
        Self {
            id,
            op,
            percent: 0,
            finished: false,
            message: "等待写入线程".into(),
            success: false,
        }
    }
}

pub fn month_start<T: TimeZone>(timestamp: i64, zone: &T) -> Result<i64> {
    let d = DateTime::from_timestamp(timestamp, 0)
        .context("无效时间")?
        .with_timezone(zone);
    // Some zones skip or repeat the first hour of a month.
    for minute in 0..24 * 60 {
        if let Some(t) = zone
            .with_ymd_and_hms(d.year(), d.month(), 1, minute / 60, minute % 60, 0)
            .earliest()
        {
            return Ok(t.timestamp());
        }
    }
    anyhow::bail!("本地月份起点无效")
}
pub fn local_month(t: i64) -> Result<i64> {
    month_start(t, &Local)
}

#[cfg(test)]
mod tests {
    use super::*;
    use chrono::FixedOffset;
    #[test]
    fn calendar_changes_are_not_fixed_30_day_buckets() {
        let first = 1_704_067_200;
        let east = FixedOffset::east_opt(8 * 3600).unwrap();
        let west = FixedOffset::west_opt(5 * 3600).unwrap();
        assert_eq!(month_start(first, &east).unwrap(), first - 8 * 3600);
        assert_eq!(
            month_start(first, &west).unwrap(),
            first - 31 * 86400 + 5 * 3600
        );
        let leap = 1_709_251_200;
        assert_eq!(
            month_start(leap - 1, &chrono::Utc).unwrap(),
            leap - 29 * 86400
        );
    }
}
