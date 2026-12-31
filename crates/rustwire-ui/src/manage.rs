//! User-file operations stay in the unelevated viewer. Service maintenance is
//! a typed operation on service-owned snapshot IDs, never a user-provided path.
use crate::call;
use crate::strings::{common, management as text};
use crate::{
    format::*,
    library,
    skin::*,
    state::{Desktop, Page},
};
use anyhow::{Context as _, Result, bail, ensure};
use gpui::{prelude::*, *};
use gpui_kit_assets::IconName as I;
use rustwire_core::{Backup, Filter, Job, Operation, Reply, Request};
use rustwire_glasswire::{Cancel, query, summary};
use std::{
    fs,
    io::Write,
    path::{Path, PathBuf},
    sync::atomic::Ordering,
};
use tempfile::NamedTempFile;

// Persisted service identifiers. UI translations must never change a data match.
const BACKUP_REASON: &str = "备份";
const ROLLBACK_REASON: &str = "服务回退点";

#[derive(Default)]
pub struct Management {
    pub(crate) backups: Vec<Backup>,
    pub(crate) confirm: Option<Operation>,
    pub(crate) task: Option<Job>,
    pub(crate) waiting: bool,
    vault_read: u64,
    session: u64,
    writing: bool,
    stop: Cancel,
    message: String,
}

fn output(path: &Path, extension: &str) -> Result<NamedTempFile> {
    ensure!(
        path.extension()
            .and_then(|v| v.to_str())
            .is_some_and(|s| s.eq_ignore_ascii_case(extension)),
        text::extension()
    );
    ensure!(!path.try_exists()?, text::exists());
    Ok(NamedTempFile::new_in(
        path.parent().context(text::no_target_dir())?,
    )?)
}

fn safe_cell(text: &str) -> String {
    if text
        .trim_start()
        .starts_with(['=', '+', '-', '@', '＝', '＋', '－', '＠'])
        || text.starts_with(['\r', '\n', '\t'])
    {
        format!("'{text}")
    } else {
        text.to_owned()
    }
}

pub(crate) fn export(
    origin: &crate::history::History,
    mut filter: Filter,
    to: &Path,
    stop: &Cancel,
) -> Result<usize> {
    let mut tmp = output(to, "csv")?;
    tmp.write_all(&[0xef, 0xbb, 0xbf])?;
    let mut writer = csv::Writer::from_writer(tmp.as_file_mut());
    writer.write_record([
        text::start_utc(),
        text::end_utc(),
        text::source(),
        text::dimension(),
        text::name(),
        text::app_id(),
        text::detail(),
        text::rx_bytes(),
        text::tx_bytes(),
    ])?;
    filter.page = 0;
    let mut count = 0;
    ensure!(!stop.load(Ordering::Relaxed), text::cancelled());
    let view = origin.export_page(&filter, stop)?;
    for item in &view.rows {
        ensure!(!stop.load(Ordering::Relaxed), text::cancelled());
        writer.write_record([
            view.range.0.to_string(),
            view.range.1.to_string(),
            origin.source(item),
            if filter.hosts {
                text::csv_hosts()
            } else {
                common::apps()
            }
            .to_owned(),
            safe_cell(&item.name),
            item.app
                .filter(|_| item.contributions.len() <= 1)
                .map(|id| id.to_string())
                .unwrap_or_default(),
            safe_cell(&item.detail),
            item.rx.to_string(),
            item.tx.to_string(),
        ])?;
        count += 1;
    }
    ensure!(!view.more && count == view.matches, text::row_count());
    writer.flush()?;
    drop(writer);
    tmp.as_file().sync_all()?;
    ensure!(!stop.load(Ordering::Relaxed), text::cancelled());
    tmp.persist_noclobber(to).map_err(|e| e.error)?;
    Ok(count)
}

fn duplicate(from: &Path, to: &Path) -> Result<String> {
    let (id, span) = query::identity(from)?;
    summary(from)?;
    let mut tmp = output(to, "sqlite")?;
    let mut src = fs::File::open(from)?;
    let bytes = std::io::copy(&mut src, tmp.as_file_mut())?;
    ensure!(bytes == src.metadata()?.len(), text::invalid());
    tmp.as_file_mut().flush()?;
    tmp.as_file().sync_all()?;
    ensure!(
        query::identity(tmp.path())? == (id.clone(), span),
        text::batch_invalid()
    );
    summary(tmp.path())?;
    tmp.persist_noclobber(to).map_err(|e| e.error)?;
    Ok(id)
}

fn docs_path() -> PathBuf {
    #[cfg(windows)]
    let base = std::env::var_os("USERPROFILE").map(PathBuf::from);
    #[cfg(not(windows))]
    let base = std::env::var_os("HOME").map(PathBuf::from);
    base.map(|p| p.join("Documents"))
        .unwrap_or_else(|| ".".into())
}
impl Desktop {
    pub fn export_csv(&mut self, w: &Window, cx: &mut Context<Self>) {
        let Some(batch) = &self.current else { return };
        if self.management.writing {
            self.management.stop.store(true, Ordering::Relaxed);
            return;
        }
        if self.busy || self.view.covered == 0 {
            self.toast(text::choose_range(), cx);
            return;
        }
        self.monitor.follow = false;
        let origin = self.history(batch);
        let mut filter = self.filter.clone();
        (filter.start, filter.end) = self.view.range;
        let suggested = format!(
            "RustWire-{}-{}.csv",
            if filter.hosts { "hosts" } else { "apps" },
            iso_date(filter.start)
        );
        let prompt = cx.prompt_for_new_path(&docs_path(), Some(&suggested));
        cx.spawn_in(w, async move |this, cx| {
            let Ok(Ok(Some(mut path))) = prompt.await else {
                return;
            };
            if path.extension().is_none() {
                path.set_extension("csv");
            }
            let stop = Cancel::default();
            let flag = stop.clone();
            let _ = this.update(cx, |s, cx| {
                s.management.writing = true;
                s.management.stop = flag;
                cx.notify()
            });
            let result = cx
                .background_executor()
                .spawn(async move { export(&origin, filter, &path, &stop) })
                .await;
            let _ = this.update(cx, |s, cx| {
                s.management.writing = false;
                let msg = match result {
                    Ok(n) => text::exported(n),
                    Err(e) => text::export_failed(e),
                };
                s.toast(&msg, cx)
            });
        })
        .detach()
    }

    pub fn export_archive(&mut self, file: PathBuf, cx: &mut Context<Self>) {
        if self.management.writing {
            return;
        }
        let name = format!("RustWire-archive-{}.sqlite", iso_date(rustwire_core::now()));
        let prompt = cx.prompt_for_new_path(&docs_path(), Some(&name));
        cx.spawn(async move |this, cx| {
            let Ok(Ok(Some(mut path))) = prompt.await else {
                return;
            };
            if path.extension().is_none() {
                path.set_extension("sqlite");
            }
            let _ = this.update(cx, |s, cx| {
                s.management.writing = true;
                cx.notify()
            });
            let result = cx
                .background_executor()
                .spawn(async move { duplicate(&file, &path) })
                .await;
            let _ = this.update(cx, |s, cx| {
                s.management.writing = false;
                let msg = match result {
                    Ok(_) => text::copy_saved().to_owned(),
                    Err(e) => text::backup_failed(e),
                };
                s.toast(&msg, cx)
            });
        })
        .detach();
    }
    pub fn load_archive(&mut self, path: PathBuf, w: &Window, cx: &mut Context<Self>) {
        if self.management.writing {
            return;
        }
        let root = self.library.root.clone();
        self.management.writing = true;
        self.management.message = text::checking_copy().into();
        cx.notify();
        let worker = cx.background_spawn(async move {
            let (id, _) = query::identity(&path)?;
            fs::create_dir_all(&root)?;
            let out = library::batch_path(&root, &id);
            if out.with_extension("withdrawn").try_exists()? {
                bail!(text::withdrawn())
            }
            if out.try_exists()? {
                summary(&out)?;
                return Ok(id);
            }
            duplicate(&path, &out)
        });
        cx.spawn_in(w, async move |this, cx| {
            let result = worker.await;
            let _ = this.update_in(cx, |s, w, cx| {
                s.management.writing = false;
                match result {
                    Ok(id) => {
                        s.management.message = text::restored().into();
                        s.load_library(Some(s.library.root.clone()), Some(id), w, cx)
                    }
                    Err(e) => {
                        s.management.message = text::recovery_failed(e);
                        s.transfer = crate::state::Transfer::Problem(s.management.message.clone());
                    }
                }
                cx.notify()
            });
        })
        .detach();
    }
    pub fn load_vault(&mut self, cx: &mut Context<Self>) {
        if !self.modern_service() {
            return;
        }
        self.management.vault_read += 1;
        let revision = self.management.vault_read;
        let worker = cx.background_spawn(async move { call(Request::Vault) });
        cx.spawn(async move |this, cx| {
            let Ok(Reply::Vault(list)) = worker.await else {
                return;
            };
            let _ = this.update(cx, |s, cx| {
                if s.management.vault_read != revision {
                    return;
                }
                s.management.backups = list;
                cx.notify()
            });
        })
        .detach()
    }
    pub(crate) fn management_session(&mut self, cx: &mut Context<Self>) {
        self.management.session += 1;
        self.management.vault_read += 1;
        self.management.waiting = false;
        self.management.confirm = None;
        self.service.confirm = None;
        self.management.backups.clear();
        if self.monitor.available {
            if self.monitor.status.maintenance.is_none() {
                self.management.task = None;
            }
            if self.page == Page::Settings {
                self.load_vault(cx);
            }
        }
    }

    pub fn update_job(&mut self, w: &mut Window, cx: &mut Context<Self>) {
        let Some(current) = self.monitor.status.maintenance.clone() else {
            return;
        };
        let changed = self.management.task.as_ref().is_none_or(|j| {
            j.id != current.id || j.finished != current.finished || j.percent != current.percent
        });
        if !changed {
            return;
        }
        self.management.task = Some(current.clone());
        if current.finished {
            self.load_vault(cx);
            if current.success
                && matches!(
                    current.op,
                    Operation::Clear { .. } | Operation::Restore { .. }
                )
                && self.is_native()
            {
                if self.monitor.status.bounds.is_some() {
                    self.live(w, cx)
                } else if let Some(archive) =
                    self.library.batches.iter().find(|b| !b.withdrawn).cloned()
                {
                    self.activate(archive, w, cx);
                } else {
                    self.current = None;
                    self.page = Page::Settings
                }
            }
            self.toast(crate::strings::metadata(&current.message), cx);
        }
        cx.notify()
    }
    fn native_selection(&self) -> bool {
        self.is_native()
            && self
                .current
                .as_ref()
                .is_some_and(|b| self.view.range.0 >= b.bounds.0 && self.view.range.1 <= b.bounds.1)
    }
    pub(crate) fn admin_request(&mut self, q: Request, cx: &mut Context<Self>) {
        if !self.modern_service()
            || self.management.waiting
            || matches!(&q,Request::Manage(op) if self.management.confirm.as_ref()!=Some(op))
        {
            return;
        }
        if let Request::Manage(Operation::Clear { start, end }) = &q
            && (!self.native_selection() || self.busy || self.view.range != (*start, *end))
        {
            self.management.confirm = None;
            self.management.message = text::range_changed().into();
            cx.notify();
            return;
        }
        let session = self.management.session;
        self.management.waiting = true;
        self.management.confirm = None;
        self.management.message.clear();
        let task = cx.background_spawn(async move { call(q) });
        cx.spawn(async move |this, cx| {
            let result = task.await;
            let _ = this.update(cx, |s, cx| {
                if s.management.session != session {
                    return;
                }
                s.management.waiting = false;
                match result {
                    Ok(Reply::Job(j)) => s.management.task = Some(j),
                    Err(e) => s.management.message = e.to_string(),
                    _ => s.management.message = text::incompatible().into(),
                }
                cx.notify();
            });
        })
        .detach()
    }

    pub(crate) fn ask(&mut self, op: Operation, cx: &mut Context<Self>) {
        self.service.confirm = None;
        self.management.confirm = Some(op);
        self.management.message.clear();
        self.settings_scroll.set_offset(Point::default());
        cx.notify();
    }
    pub fn data_panel(&self, p: Skin, width: f32, cx: &mut Context<Self>) -> ContinuousBox {
        let admin = &self.management;
        let mut panel = p
            .panel()
            .flex()
            .flex_col()
            .flex_shrink_0()
            .p(px(16.))
            .gap(px(10.));
        let mut title = row()
            .gap(px(8.))
            .child(icon(I::HardDrive, 17.).text_color(p.accent))
            .child(div().font_weight(FontWeight::SEMIBOLD).child(text::title()))
            .child(fill_space());
        if !self.modern_service() {
            let note = if self.monitor.available {
                text::legacy()
            } else {
                text::start_service()
            };
            panel = panel
                .child(title)
                .child(div().text_color(p.muted).child(note));
        } else {
            let running = admin.waiting || admin.task.as_ref().is_some_and(|j| !j.finished);
            if let Some(op) = admin.confirm {
                let msg = match op {
                    Operation::Backup => text::backup_prompt().into(),
                    Operation::Clear { start, end } => text::clean_prompt(stamp(start), stamp(end)),
                    Operation::Restore { .. } => text::switch_prompt().into(),
                    Operation::Forget { .. } => text::remove_prompt().into(),
                };
                panel = panel
                    .child(title)
                    .child(div().text_color(p.warning).child(msg))
                    .when(
                        self.cloud.publishing()
                            && matches!(op, Operation::Clear { .. } | Operation::Restore { .. }),
                        |s| {
                            s.child(div().text_color(p.warning).child(
                                crate::strings::choose("下次同步将更新其他设备可见的历史。已发布的旧密文不会自动删除。","Other devices will see this change after sync. Old encrypted data is not deleted."),
                            ))
                        },
                    )
                    .child(
                        row()
                            .gap(px(8.))
                            .child(
                                p.primary("confirm-operation")
                                    .child(text::confirm(crate::strings::metadata(op.name())))
                                    .on_click(cx.listener(move |s, _, _, cx| {
                                        s.admin_request(Request::Manage(op), cx)
                                    })),
                            )
                            .child(
                                p.button("cancel-operation", false)
                                    .child(common::cancel())
                                    .on_click(cx.listener(|s, _, _, cx| {
                                        s.management.confirm = None;
                                        cx.notify()
                                    })),
                            ),
                    );
            } else {
                if !running {
                    title = title.child(
                        p.button("snapshot-now", false)
                            .bg(p.raised)
                            .child(text::backup())
                            .on_click(cx.listener(|s, _, _, cx| s.ask(Operation::Backup, cx))),
                    );
                    if self.native_selection() && self.view.covered > 0 {
                        title = title.child(
                            p.button("clean-selection", false)
                                .child(text::clean())
                                .on_click(cx.listener(|s, _, _, cx| {
                                    let (start, end) = s.view.range;
                                    s.ask(Operation::Clear { start, end }, cx)
                                })),
                        );
                    }
                }
                panel = panel.child(title).child(
                    div()
                        .text_color(p.muted)
                        .text_size(px(12.))
                        .child(text::description()),
                );
                if let Some(job) = &admin.task {
                    panel = panel.child(
                        row()
                            .gap(px(8.))
                            .child(crate::strings::metadata(job.op.name()))
                            .child(label(
                                crate::strings::metadata(&job.message).to_owned(),
                                if job.finished && !job.success {
                                    p.warning
                                } else {
                                    p.muted
                                },
                            ))
                            .child(fill_space())
                            .when(!job.finished, |r| {
                                r.child(format!("{}%", job.percent))
                                    .when(job.percent < 95, |r| {
                                        r.child(
                                            p.button("stop-backup", false)
                                                .child(common::cancel())
                                                .on_click(cx.listener({
                                                    let id = job.id;
                                                    move |s, _, _, cx| {
                                                        s.admin_request(
                                                            Request::CancelJob { job: id },
                                                            cx,
                                                        )
                                                    }
                                                })),
                                        )
                                    })
                            }),
                    );
                }
                for (i, b) in admin.backups.iter().enumerate() {
                    let slot = b.slot;
                    panel = panel.child(p.line()).child(
                        row()
                            .gap(px(8.))
                            .child(stamp(b.created))
                            .child(label(
                                if b.reason == BACKUP_REASON {
                                    text::manual_backup().into()
                                } else if b.reason == ROLLBACK_REASON {
                                    crate::strings::metadata(&b.reason).to_owned()
                                } else {
                                    text::before(crate::strings::metadata(&b.reason))
                                },
                                p.muted,
                            ))
                            .child(label(amount(b.bytes as f64), p.muted))
                            .when(width > 820., |s| {
                                s.child(label(common::range(date(b.start), date(b.end)), p.muted))
                            })
                            .child(fill_space())
                            .when(!running, |r| {
                                r.child(
                                    p.button(("restore-set", i), false)
                                        .child(common::restore())
                                        .on_click(cx.listener(move |s, _, _, cx| {
                                            s.ask(Operation::Restore { slot }, cx)
                                        })),
                                )
                                .when(
                                    slot > 0 && b.reason != ROLLBACK_REASON,
                                    |r| {
                                        r.child(
                                            p.glyph(
                                                ("remove-set", i),
                                                I::Trash,
                                                text::remove(),
                                                false,
                                            )
                                            .on_click(
                                                cx.listener(move |s, _, _, cx| {
                                                    s.ask(Operation::Forget { slot }, cx)
                                                }),
                                            ),
                                        )
                                    },
                                )
                            }),
                    );
                }
            }
        }
        if admin.writing {
            panel = panel.child(label(text::working(), p.accent))
        } else if !admin.message.is_empty() {
            panel = panel.child(div().child(admin.message.clone()))
        }
        panel
    }
}

#[cfg(test)]
mod tests {
    use super::{output, safe_cell};
    #[test]
    fn spreadsheet_formulas_are_literal() {
        for bad in ["=1+1", " +SUM(A1)", "-2*3", "@cmd", "\tText"] {
            assert!(safe_cell(bad).starts_with('\''))
        }
        assert_eq!(safe_cell("203.0.113.7"), "203.0.113.7");
        let dir = tempfile::tempdir().unwrap();
        let file = dir.path().join("held.csv");
        std::fs::write(&file, b"keep").unwrap();
        assert!(output(&file, "csv").is_err());
    }
}

#[cfg(test)]
mod file_tests {
    use super::{Cancel, Filter, duplicate, export, query};
    use crate::{history::History, library::Batch, monitor::Origin};
    use rusqlite::Connection;
    use std::{fs, sync::atomic::Ordering};

    #[test]
    fn all_pages_export_and_portable_copy_are_independent() {
        let tmp = tempfile::tempdir().unwrap();
        let root = tmp.path();
        let raw = root.join("fixture");
        fs::create_dir_all(raw.join("stats")).unwrap();
        let index = Connection::open(raw.join("glasswire.db")).unwrap();
        index
            .execute_batch(
                "CREATE TABLE stats_databases(filename,timestamp,scale);
            INSERT INTO stats_databases VALUES('glasswire_stats_1sec_0.db',0,1);
            CREATE TABLE applications(id INTEGER PRIMARY KEY,data BLOB);
            CREATE TABLE hostnames(address BLOB,hostname BLOB)",
            )
            .unwrap();
        let shard = Connection::open(raw.join("stats/glasswire_stats_1sec_0.db")).unwrap();
        shard.execute_batch("CREATE TABLE traffic_stats(timestamp INTEGER,app_id INTEGER,remote_host BLOB,remote_port INTEGER,
            remote_host_region BLOB,protocol INTEGER,flags INTEGER,inbound_bytes INTEGER,outbound_bytes INTEGER,threat_level INTEGER);
            WITH RECURSIVE a(n) AS (VALUES(1) UNION ALL SELECT n+1 FROM a WHERE n<160)
            INSERT INTO traffic_stats SELECT 12,n,x'080110FF808008',8080,null,6,0,n,1,0 FROM a").unwrap();
        drop((index, shard));
        let file = root.join("history.sqlite");
        rustwire_glasswire::import(&raw, &file).unwrap();
        let backup = root.join("archived.sqlite");
        duplicate(&file, &backup).unwrap();
        assert_eq!(
            query::identity(&file).unwrap(),
            query::identity(&backup).unwrap()
        );
        let (key, bounds) = query::identity(&backup).unwrap();
        let origin = History::new(
            &Batch {
                key,
                origin: Origin::Archive(backup),
                bounds,
                size: 0,
                withdrawn: false,
            },
            &Default::default(),
            None,
        );
        let filter = Filter {
            width: 128,
            page: 1,
            ..Default::default()
        };
        let stop = Cancel::default();
        let target = root.join("data.csv");
        assert_eq!(
            export(&origin, filter.clone(), &target, &stop).unwrap(),
            160
        );
        let mut csv = csv::Reader::from_path(&target).unwrap();
        assert_eq!(
            csv.records()
                .map(|r| r.unwrap()[7].parse::<u64>().unwrap())
                .sum::<u64>(),
            12880
        );
        let cancelled = root.join("cancelled.csv");
        stop.store(true, Ordering::Release);
        assert!(export(&origin, filter, &cancelled, &stop).is_err());
        assert!(!cancelled.exists());
    }
}
