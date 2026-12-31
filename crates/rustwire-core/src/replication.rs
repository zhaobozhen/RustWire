//! Bounded, local-only transport. This is deliberately NOT a cloud payload.
use anyhow::{Result, ensure};
use serde::{Deserialize, Serialize};
use std::{collections::BTreeMap, net::IpAddr};

#[derive(Default, Debug, Clone, Serialize, Deserialize)]
pub struct Index {
    pub epoch: u64,
    pub bounds: Option<(i64, i64)>,
    pub revisions: BTreeMap<i64, u64>,
}
impl Index {
    pub fn revision(&self, a: i64, z: i64) -> u64 {
        self.revisions
            .range(a / 60..=(z - 1) / 60)
            .map(|(_, v)| *v)
            .max()
            .unwrap_or(0)
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ReadPage {
    pub start: i64,
    pub end: i64,
    pub offset: u32,
    pub epoch: u64,
    pub revision: u64,
}
impl ReadPage {
    pub fn validate(&self) -> Result<()> {
        ensure!(
            self.start >= 0
                && self.end <= 253402300800
                && self.start < self.end
                && self.start / 3600 == (self.end - 1) / 3600
                && self.offset <= 10_000_000,
            "无效的历史导出页"
        );
        Ok(())
    }
}

#[derive(Default, Debug, Serialize, Deserialize)]
pub struct Page {
    pub rows: Vec<Record>,
    pub next: Option<u32>,
}
#[derive(Default, Clone, Debug, Serialize, Deserialize)]
pub struct Record {
    pub t: i64,
    pub step: i64,
    pub observed: i64,
    pub elapsed_us: i64,
    pub partial: bool,
    pub app: Option<i64>,
    pub name: String,
    pub path: String,
    pub host: Option<IpAddr>,
    pub port: Option<i64>,
    pub protocol: Option<i64>,
    pub rx: i64,
    pub tx: i64,
    pub aliases: Vec<(String, Option<i64>)>,
}
