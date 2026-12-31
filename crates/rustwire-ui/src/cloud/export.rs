//! The publishing projection is independent of the selected page and filters.
use crate::{
    history::History,
    library::{self, Batch, Library},
    monitor::Origin,
};
use anyhow::{Result, ensure};
#[cfg(target_os = "macos")]
use rustwire_core::observation::TrafficKind;
#[cfg(windows)]
use rustwire_core::{
    Reply, Request,
    replication::{Index, ReadPage},
};
use rustwire_glasswire::Cancel;
use rustwire_sync::Publisher;
use std::path::Path;

#[cfg(windows)]
fn service(page: Option<&ReadPage>) -> Result<Reply> {
    for _ in 0..3 {
        let q = page.map_or(Request::SyncIndex, |p| Request::SyncPage(p.clone()));
        if let Ok(answer) = crate::call(q)
            && !matches!(answer, Reply::Error(_))
        {
            return Ok(answer);
        }
        std::thread::sleep(std::time::Duration::from_millis(75));
    }
    anyhow::bail!("本机服务读取失败，已保留上次同步")
}
#[cfg(windows)]
fn index() -> Result<Index> {
    let Reply::SyncIndex(meta) = service(None)? else {
        anyhow::bail!("请更新后台服务")
    };
    Ok(meta)
}
#[cfg(all(windows, feature = "ui-qa"))]
pub(super) fn fixture_index() -> Result<(i64, i64)> {
    index()?.bounds.ok_or_else(|| anyhow::anyhow!("无本机区间"))
}

fn signature(lib: &Library) -> Vec<(&str, (i64, i64), bool)> {
    lib.batches
        .iter()
        .map(|b| (b.key.as_str(), b.bounds, b.withdrawn))
        .collect()
}

pub(super) fn publish(
    root: &Path,
    require_native: bool,
    writer: &mut Publisher<'_, '_>,
    stop: &Cancel,
) -> Result<()> {
    let (lib, _) = library::read(Some(root.to_path_buf()))?;
    ensure!(lib.skipped == 0, "部分导入不可读，本次没有发布");
    #[cfg(windows)]
    let meta = match crate::call(Request::Status) {
        Ok(Reply::Status(status)) => {
            ensure!(status.sync_export == Some(1), "请先更新后台服务再发布历史");
            ensure!(!status.store_error, "本机历史暂不可读");
            Some(index()?)
        }
        _ => {
            ensure!(
                !require_native && !writer.had_source("windows")?,
                "本机服务未连接，不能只发布导入部分"
            );
            None
        }
    };
    #[cfg(windows)]
    let native = meta.as_ref().and_then(|m| m.bounds).map(|bounds| Batch {
        key: "native".into(),
        origin: Origin::Native { legacy: false },
        bounds,
        size: 0,
        withdrawn: false,
    });
    #[cfg(target_os = "macos")]
    let native = {
        let _ = require_native;
        ensure!(!lib.observation_error, "本机历史暂不可读");
        lib.observed_bounds.map(|bounds| Batch {
            key: "observed".into(),
            origin: Origin::Observed(
                rustwire_service::recording::History::in_library(root),
                TrafficKind::External,
            ),
            bounds,
            size: 0,
            withdrawn: false,
        })
    };
    #[cfg(windows)]
    let available = meta.as_ref().map(|_| "windows");
    #[cfg(target_os = "macos")]
    let available = native.as_ref().map(|_| "mac");
    writer.require_sources(lib.batches.iter().map(|b| b.key.as_str()).chain(available))?;
    let current = native.or_else(|| lib.batches.iter().find(|b| !b.withdrawn).cloned());
    let Some(current) = current else {
        if !writer.first() {
            let (latest, _) = library::read(Some(root.to_path_buf()))?;
            ensure!(
                latest.skipped == 0 && signature(&lib) == signature(&latest),
                "导入历史已改变"
            );
            writer.commit(true)?;
        }
        return Ok(());
    };
    let parts = History::new(&current, &lib, None).publishing_parts()?;
    let start = lib.extent(&current).0;
    let recent = (current.bounds.1 / 86400 - 6).max(0) * 86400;
    let mut windows = Vec::new();
    for (batch, end) in &parts {
        let mut a = batch.bounds.0;
        while a < *end {
            let z = (a / 3600 * 3600 + 3600).min(*end);
            ensure!(windows.len() < 170_000, "历史跨度超过单库上限");
            windows.push((a, z, batch));
            a = z;
        }
    }
    windows.sort_by_key(|(a, _, _)| std::cmp::Reverse(*a));
    let mut initial = writer.first() && start < recent;
    #[cfg(windows)]
    let mut verified = Vec::new();
    let validate = |#[cfg(windows)] used: &Vec<(i64, i64, u64)>| -> Result<()> {
        let (latest, _) = library::read(Some(root.to_path_buf()))?;
        ensure!(
            latest.skipped == 0 && signature(&lib) == signature(&latest),
            "导入历史已改变"
        );
        #[cfg(windows)]
        if let Some(old) = &meta {
            let new = index()?;
            ensure!(
                new.epoch == old.epoch
                    && new.bounds.map(|v| v.0) == old.bounds.map(|v| v.0)
                    && used.iter().all(|&(a, z, r)| new.revision(a, z) == r),
                "本机历史已修订，等待下次同步"
            );
        }
        Ok(())
    };
    let count = windows.len();
    for (i, (a, z, batch)) in windows.into_iter().enumerate() {
        writer.remaining(count - i);
        writer.cancelled()?;
        if initial && a < recent {
            validate(
                #[cfg(windows)]
                &verified,
            )?;
            writer.commit(false)?;
            initial = false;
        }
        match &batch.origin {
            Origin::Archive(path) => {
                writer.range(&batch.key, 1, a, z, &batch.key, |emit| {
                    rustwire_glasswire::query::export_interval(path, a, z, stop, emit)
                })?;
            }
            #[cfg(windows)]
            Origin::Native { legacy: false } => {
                let meta = meta.as_ref().unwrap();
                // A live writer keeps touching the open minute. Never chase
                // that moving end while reading older, already committed pages.
                let end = z.min(rustwire_core::now() / 60 * 60);
                if a >= end {
                    continue;
                }
                let revision = meta.revision(a, end);
                verified.push((a, end, revision));
                writer.range(
                    "windows",
                    1,
                    a,
                    end,
                    &format!("dns-events:{}:{revision}", meta.epoch),
                    |emit| {
                        let mut named = std::collections::HashSet::new();
                        let mut page = ReadPage {
                            start: a,
                            end,
                            offset: 0,
                            after: None,
                            epoch: meta.epoch,
                            revision,
                        };
                        loop {
                            let Reply::SyncPage(data) = service(Some(&page))? else {
                                anyhow::bail!("历史协议不匹配")
                            };
                            for mut row in data.rows {
                                if !row.aliases.is_empty() && !named.insert(row.host) {
                                    row.aliases.clear();
                                }
                                emit(row)?;
                            }
                            let Some(next) = data.next else { break };
                            ensure!(next > page.offset, "导出分页异常");
                            ensure!(
                                page.after.is_none() || data.cursor > page.after,
                                "导出游标没有前进"
                            );
                            page.after = data.cursor;
                            page.offset = next;
                        }
                        Ok(())
                    },
                )?;
            }
            #[cfg(target_os = "macos")]
            Origin::Observed(history, _) => {
                for kind in TrafficKind::ALL {
                    writer.range("mac", kind as u8, a, z, "append-v1", |emit| {
                        history.export_interval(kind, a, z, stop, emit)
                    })?;
                }
            }
            _ => anyhow::bail!("不能发布远端副本或不兼容的本机历史"),
        }
    }
    validate(
        #[cfg(windows)]
        &verified,
    )?;
    writer.remaining(0);
    writer.commit(true)
}
