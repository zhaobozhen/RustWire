//! An isolated folder and two independent user profiles. No persisted OS
//! credentials, production backend or operator-supplied remote address.
use super::*;
use anyhow::{Context as _, Result, ensure};
use rustwire_core::Filter;
use std::path::Path;

impl Desktop {
    pub(crate) fn check_preset_switches(&mut self, w: &mut Window, cx: &mut Context<Self>) -> bool {
        self.select_preset(Preset::CloudflareR2, w, cx);
        self.cloud
            .set(LOCATION, "00112233445566778899aabbccddeeff", w, cx);
        self.cloud.set(USER, "fixture-access", w, cx);
        self.cloud.set(PASS, "fixture-secret", w, cx);
        self.cloud.set(BUCKET, "fixture-bucket", w, cx);
        self.cloud.jurisdiction = Jurisdiction::Eu;
        let r2 = self.cloud.config(cx).is_ok_and(|target| {
            target.location
                == "https://00112233445566778899aabbccddeeff.eu.r2.cloudflarestorage.com"
                && target.region == "auto"
                && target.password == "fixture-secret"
        });
        self.select_preset(Preset::AmazonS3, w, cx);
        let aws = self.cloud.config(cx).is_ok_and(|target| {
            target.location == "https://s3.us-east-1.amazonaws.com"
                && target.user.is_empty()
                && target.password.is_empty()
                && target.bucket.is_empty()
        });
        self.select_preset(Preset::GoogleDrive, w, cx);
        let unauthenticated = self.cloud.config(cx).is_err();
        self.cloud.set(CLIENT_SECRET, "fixture-client", w, cx);
        self.select_preset(Preset::S3, w, cx);
        let generic = self.cloud.value(CLIENT_SECRET, cx).is_empty()
            && self
                .cloud
                .config(cx)
                .is_ok_and(|t| t.location.is_empty() && t.region.is_empty());
        self.select_preset(Preset::Folder, w, cx);
        r2 && aws && unauthenticated && generic
    }

    pub(crate) fn configure_cloud_fixture(
        &mut self,
        scene: &str,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let preset = match scene {
            "cloud-s3" => Preset::S3,
            "cloud-dav" => Preset::WebDav,
            "cloud-r2" => Preset::CloudflareR2,
            "cloud-google" => Preset::GoogleDrive,
            "cloud-aws" => Preset::AmazonS3,
            _ => Preset::Folder,
        };
        self.select_preset(preset, w, cx);
    }
}

fn pair(root: &Path, scratch: &Path, service: bool) -> Result<(Profile, Replica, String)> {
    let key = rustwire_sync::random_id()?;
    let mut writer = Profile::fixture(scratch, true, &key)?;
    writer.rename("书房电脑")?;
    writer.set_publishing(true)?;
    let stop = Arc::new(AtomicBool::new(false));
    let local = writer.sync(&stop, |w| export::publish(root, service, w, &stop))?;
    let version = local.first().context("没有发布")?.version().to_owned();
    let mut viewer = Profile::fixture(scratch, false, &key)?;
    viewer.rename("随身电脑")?;
    let replica = viewer
        .sync(&stop, |_| anyhow::bail!("只读端不应发布"))?
        .remove(0);
    ensure!(replica.version() == version, "版本不一致");
    let (lib, _) = crate::library::read(Some(root.to_owned()))?;
    let batch = lib.batches.first().context("缺少合成历史")?;
    let orig = crate::history::History::new(batch, &lib, None);
    let filter = Filter {
        start: batch.bounds.0,
        end: batch.bounds.1.min(replica.bounds().1),
        width: 600,
        ..Default::default()
    };
    let source = orig.data(&filter, &stop, false)?;
    let view = replica.query(&filter, &stop)?;
    ensure!(
        (source.rx, source.tx, source.matches) == (view.rx, view.tx, view.matches),
        "合成历史对账失败"
    );
    ensure!(
        view.rows.iter().all(|r| r.detail.is_empty()),
        "意外包含应用路径"
    );
    let row = &view.rows[0];
    let hosts = replica.query(
        &Filter {
            hosts: true,
            app: row.app,
            ..filter.clone()
        },
        &stop,
    )?;
    ensure!(
        (hosts.rx, hosts.tx) == (row.rx, row.tx) && !hosts.rows.is_empty(),
        "反查对账失败"
    );
    ensure!(
        !replica.detail(&filter, row, &stop)?.endpoints.is_empty(),
        "端口丢失"
    );
    let mut report = format!(
        "PASS encrypted device exchange; independent viewer\nPASS unified archive rx={} tx={} matches={}\nPASS paths omitted, drill and ports retained\n",
        view.rx, view.tx, view.matches
    );
    #[cfg(windows)]
    if service {
        let meta = super::export::fixture_index()?;
        let f = Filter {
            start: meta.0,
            end: replica.bounds().1,
            width: 64,
            ..Default::default()
        };
        let Reply::History(expected) = crate::call(Request::History(f.clone()))? else {
            anyhow::bail!("本机查询失败")
        };
        let recent = replica.query(&f, &stop)?;
        ensure!(
            recent.rx > 0 && (recent.rx, recent.tx) == (expected.rx, expected.tx),
            "服务片段对账失败"
        );
        report.push_str("PASS isolated Windows service IPC and earlier archive boundary\n");
    }
    if !service {
        ensure!(
            writer.sync(&stop, |w| export::publish(root, false, w, &stop))?[0].version() == version,
            "未变化时重复上传"
        );
        report.push_str("PASS unchanged sync reuses accepted version\n");
    }
    Ok((viewer, replica, report))
}
#[cfg(windows)]
use rustwire_core::{Reply, Request};

pub(crate) async fn exercise(
    cx: &mut AsyncWindowContext,
    entity: &Entity<Desktop>,
    scene: &str,
    folder: &Path,
) -> String {
    let root = cx
        .update(|_, app| entity.read(app).library.root.clone())
        .unwrap();
    let service = scene == "service-cloud";
    let path = folder.join("isolated");
    let pair = cx
        .background_spawn(async move {
            let scratch = tempfile::Builder::new()
                .prefix("rustwire-cloud-")
                .tempdir_in(path.parent().unwrap())?;
            let result = pair(&root, scratch.path(), service)?;
            Ok::<_, anyhow::Error>((scratch, result))
        })
        .await;
    let Ok((_dir, (profile, r, mut report))) = pair else {
        return "FAIL isolated history exchange\n".into();
    };
    cx.update(|w, app| {
        entity.update(app, |s, cx| {
            s.cloud.devices = vec![r.clone()];
            s.cloud.profile = Some(profile);
            s.cloud.set(NAME, "随身电脑", w, cx);
            s.cloud.message = "设备目录已刷新 · 本机历史未发布".into();
            if scene != "cloud-devices" {
                s.show_replica(r, w, cx);
            }
            cx.notify();
        })
    })
    .unwrap();
    for _ in 0..200 {
        crate::qa::settle(cx, entity).await;
        if cx.update(|_, app| !entity.read(app).cloud.busy).unwrap() {
            break;
        }
    }
    if scene != "cloud-devices" {
        let ok = cx
            .update(|_, app| {
                let s = entity.read(app);
                s.viewing_replica()
                    && s.page == Page::History
                    && s.error.is_empty()
                    && s.view.rx > 0
            })
            .unwrap();
        report.push_str(if ok {
            "PASS read-only device history in shared UI\n"
        } else {
            "FAIL device activation\n"
        });
    }
    report
}
