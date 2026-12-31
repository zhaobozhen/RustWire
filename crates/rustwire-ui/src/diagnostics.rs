//! User-requested diagnostics are built from a short allowlist. Never copy
//! process names, addresses, interface names, paths, job messages or raw errors.
use crate::strings::{common, diagnostics as text};
use crate::{
    format::*,
    monitor::Monitor,
    skin::*,
    state::{Desktop, Page},
};
use gpui::{prelude::*, *};
use gpui_kit_assets::IconName as I;
use std::fmt::Display;

fn number<T: Display>(x: Option<T>) -> String {
    x.map_or_else(|| text::missing().into(), |n| n.to_string())
}
fn version(s: &str) -> &str {
    let (v, rc) = s
        .split_once("-rc.")
        .map_or((s, None), |(a, b)| (a, Some(b)));
    let mut parts = v.split('.');
    if (0..3).all(|_| parts.next().is_some_and(|v| v.parse::<u16>().is_ok()))
        && parts.next().is_none()
        && rc.is_none_or(|tail| tail.parse::<u16>().is_ok())
        && s.len() <= 30
    {
        s
    } else {
        text::missing()
    }
}
impl Monitor {
    fn diagnostic_rows(&self) -> Vec<(&'static str, String)> {
        let s = &self.status;
        let mut rows = vec![(
            text::desktop(),
            format!(
                "RustWire {} · {}",
                env!("CARGO_PKG_VERSION"),
                crate::PLATFORM_LABEL
            ),
        )];
        #[cfg(target_os = "macos")]
        if !self.available {
            let status = if self.stopped {
                crate::strings::macos::stopped()
            } else if !self.fault.is_empty() {
                text::no_adapters()
            } else if !self.started {
                text::waiting()
            } else {
                common::enabled()
            };
            rows.push((common::observation(), status.into()));
            rows.push((
                crate::strings::macos::adapter_sample(),
                crate::strings::macos::valid(
                    s.interfaces.iter().filter(|nic| nic.valid).count(),
                    s.interfaces.len(),
                ),
            ));
            rows.push((
                common::snapshot(),
                if self.stopped {
                    crate::strings::macos::stopped()
                } else if self.record.active() {
                    crate::strings::macos::recording_cadence()
                } else {
                    crate::strings::macos::connections_only()
                }
                .into(),
            ));
            let last = &self.record.latest;
            rows.push((crate::strings::macos::history(), self.record.message()));
            if let Some((_, end)) = last.bounds {
                rows.push((common::last_commit(), stamp(end)));
            }
            if self.record.active() || last.writes != 0 {
                rows.push((
                    crate::strings::macos::current_session(),
                    crate::strings::macos::session_totals(last.writes, last.interrupted),
                ));
            }
            return rows;
        }
        if !self.available {
            let state = if [
                common::not_installed(),
                common::service_stopped(),
                common::restricted(),
                common::service_incompatible(),
                common::protocol_incompatible(),
            ]
            .contains(&self.fault.as_str())
            {
                self.fault.as_str()
            } else {
                common::service_disconnected()
            };
            rows.push((common::background_service(), state.to_string()));
            return rows;
        }
        rows.push((
            common::background_service(),
            format!(
                "{} · {}",
                version(&s.version),
                if s.store_error {
                    text::write_error().into()
                } else {
                    crate::strings::monitor::capture_state(&s.state)
                }
            ),
        ));
        rows.push((text::started(), stamp(s.service_started)));
        rows.push((
            common::sample_progress(),
            text::counts(s.generation, s.stored_rows),
        ));
        rows.push((
            text::attribution(),
            if s.process_events {
                text::events_and_snapshot()
            } else {
                text::snapshot_only()
            }
            .into(),
        ));
        rows.push((
            text::dns_candidates(),
            if s.dns_available {
                text::available()
            } else if s.version.starts_with("0.2.") {
                text::legacy_unsupported()
            } else {
                text::unavailable()
            }
            .into(),
        ));
        rows.push((
            common::last_commit(),
            s.committed_at
                .map(stamp)
                .unwrap_or_else(|| text::missing().into()),
        ));
        rows.push((
            text::queue(),
            text::queue_depth(number(s.pending), number(s.unsaved)),
        ));
        rows.push((text::loss(), text::drops(s.lost, s.dropped)));
        rows
    }
    fn summary(&self) -> String {
        self.diagnostic_rows()
            .into_iter()
            .map(|(k, v)| format!("{k}：{v}"))
            .collect::<Vec<_>>()
            .join("\r\n")
    }
}

impl Desktop {
    pub fn show_health(&mut self, w: &mut Window, cx: &mut Context<Self>) {
        if self.transfer.working() {
            return;
        }
        self.monitor.diagnostics = true;
        self.change_page(Page::Settings, w, cx);
        self.settings_scroll.set_offset(Point::default());
        cx.notify();
    }
    pub fn diagnostic_panel(&self, p: Skin, cx: &mut Context<Self>) -> ContinuousBox {
        let progress = self.motion.frame.diagnostics;
        let mut panel = col()
            .continuous(7. + 6. * (1. - progress))
            .opacity(progress)
            .mx(px(8. * (1. - progress)))
            .overflow_hidden()
            .when(progress < 1., |panel| panel.max_h(px(410. * progress)))
            .gap(px(5.))
            .px(px(13.))
            .py(px(10.))
            .bg(p.hover);
        let rows = self.monitor.diagnostic_rows();
        #[cfg(target_os = "macos")]
        let rows = {
            use crate::strings::macos;
            let mut rows = rows;
            rows.push((macos::sample_limit(), macos::snapshot_limit().into()));
            if self.is_native() && !self.view.gaps.is_empty() {
                rows.push((
                    macos::selection_gaps(),
                    macos::missing(self.view.gaps.len()),
                ));
            }
            rows
        };
        for (key, value) in rows {
            panel = panel.child(
                row()
                    .gap(px(10.))
                    .child(label(key, p.muted).w(px(94.)).flex_shrink_0())
                    .child(div().min_w_0().text_size(px(12.)).child(value)),
            );
        }
        panel.child(
            row()
                .gap(px(8.))
                .mt(px(4.))
                .child(label(text::privacy(), p.muted))
                .child(fill_space())
                .child(
                    p.button("copy-health", false)
                        .child(icon(I::Copy, 14.))
                        .child(text::copy())
                        .on_click(cx.listener(|s, _, _, cx| {
                            cx.write_to_clipboard(ClipboardItem::new_string(s.monitor.summary()));
                            s.toast(text::copied(), cx);
                        })),
                ),
        )
    }
}

#[cfg(test)]
mod tests {
    use super::{Monitor, text, version};
    use rustwire_core::{Interface, Status};
    #[test]
    fn clipboard_summary_does_not_include_unstructured_or_missing_fields() {
        let mut m = Monitor {
            available: true,
            status: Status {
                version: "0.2.0".into(),
                interfaces: vec![Interface {
                    name: "private-window-data".into(),
                    ..Default::default()
                }],
                ..Default::default()
            },
            ..Default::default()
        };
        let s = m.summary();
        assert!(!s.contains("private-window-data"));
        assert!(
            s.contains("待写 未提供")
                && s.contains("未写入 未提供")
                && s.contains("旧版服务不支持")
        );
        m.available = false;
        m.fault = "error: private-window-data".into();
        assert!(!m.summary().contains("private-window-data"));
        assert_eq!(version("1.0.0-rc.12"), "1.0.0-rc.12");
        assert_eq!(version("1.0.1\nsecret"), text::missing());
        assert_eq!(version("192.0.2.1"), text::missing());
    }
}
