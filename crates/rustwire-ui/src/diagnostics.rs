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

const UNKNOWN: &str = text::MISSING;
fn number<T: Display>(x: Option<T>) -> String {
    x.map_or_else(|| UNKNOWN.into(), |n| n.to_string())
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
        UNKNOWN
    }
}
impl Monitor {
    fn diagnostic_rows(&self) -> Vec<(&'static str, String)> {
        let s = &self.status;
        let mut rows = vec![(
            text::DESKTOP,
            format!(
                "RustWire {} · {}",
                env!("CARGO_PKG_VERSION"),
                crate::PLATFORM_LABEL
            ),
        )];
        #[cfg(target_os = "macos")]
        if !self.available {
            let status = if self.stopped {
                crate::strings::macos::STOPPED
            } else if !self.fault.is_empty() {
                text::NO_ADAPTERS
            } else if !self.started {
                text::WAITING
            } else {
                common::ENABLED
            };
            rows.push((common::OBSERVATION, status.into()));
            rows.push((
                crate::strings::macos::ADAPTER_SAMPLE,
                crate::strings::macos::valid(
                    s.interfaces.iter().filter(|nic| nic.valid).count(),
                    s.interfaces.len(),
                ),
            ));
            rows.push((
                common::SNAPSHOT,
                if self.stopped {
                    crate::strings::macos::STOPPED
                } else if self.record.active() {
                    crate::strings::macos::RECORDING_CADENCE
                } else {
                    crate::strings::macos::CONNECTIONS_ONLY
                }
                .into(),
            ));
            let last = &self.record.latest;
            rows.push((crate::strings::macos::HISTORY, self.record.message()));
            if let Some((_, end)) = last.bounds {
                rows.push((common::LAST_COMMIT, stamp(end)));
            }
            if self.record.active() || last.writes != 0 {
                rows.push((
                    crate::strings::macos::CURRENT_SESSION,
                    crate::strings::macos::session_totals(last.writes, last.interrupted),
                ));
            }
            return rows;
        }
        if !self.available {
            let state = match self.fault.as_str() {
                common::NOT_INSTALLED
                | common::SERVICE_STOPPED
                | common::RESTRICTED
                | common::SERVICE_INCOMPATIBLE
                | common::PROTOCOL_INCOMPATIBLE => self.fault.as_str(),
                _ => common::SERVICE_DISCONNECTED,
            };
            rows.push((common::BACKGROUND_SERVICE, state.to_string()));
            return rows;
        }
        rows.push((
            common::BACKGROUND_SERVICE,
            format!(
                "{} · {}",
                version(&s.version),
                if s.store_error {
                    text::WRITE_ERROR.into()
                } else {
                    s.state.description()
                }
            ),
        ));
        rows.push((text::STARTED, stamp(s.service_started)));
        rows.push((
            common::SAMPLE_PROGRESS,
            text::counts(s.generation, s.stored_rows),
        ));
        rows.push((
            text::ATTRIBUTION,
            if s.process_events {
                text::EVENTS_AND_SNAPSHOT
            } else {
                text::SNAPSHOT_ONLY
            }
            .into(),
        ));
        rows.push((
            text::DNS_CANDIDATES,
            if s.dns_available {
                text::AVAILABLE
            } else if s.version.starts_with("0.2.") {
                text::LEGACY_UNSUPPORTED
            } else {
                text::UNAVAILABLE
            }
            .into(),
        ));
        rows.push((
            common::LAST_COMMIT,
            s.committed_at.map(stamp).unwrap_or_else(|| UNKNOWN.into()),
        ));
        rows.push((
            text::QUEUE,
            text::queue_depth(number(s.pending), number(s.unsaved)),
        ));
        rows.push((text::LOSS, text::drops(s.lost, s.dropped)));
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
            rows.push((macos::SAMPLE_LIMIT, macos::SNAPSHOT_LIMIT.into()));
            if self.is_native() && !self.view.gaps.is_empty() {
                rows.push((macos::SELECTION_GAPS, macos::missing(self.view.gaps.len())));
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
                .child(label(text::PRIVACY, p.muted))
                .child(fill_space())
                .child(
                    p.button("copy-health", false)
                        .child(icon(I::Copy, 14.))
                        .child(text::COPY)
                        .on_click(cx.listener(|s, _, _, cx| {
                            cx.write_to_clipboard(ClipboardItem::new_string(s.monitor.summary()));
                            s.toast(text::COPIED, cx);
                        })),
                ),
        )
    }
}

#[cfg(test)]
mod tests {
    use super::{Monitor, UNKNOWN, version};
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
        assert_eq!(version("1.0.1\nsecret"), UNKNOWN);
        assert_eq!(version("192.0.2.1"), UNKNOWN);
    }
}
