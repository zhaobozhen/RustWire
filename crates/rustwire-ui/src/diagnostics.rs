//! User-requested diagnostics are built from a short allowlist. Never copy
//! process names, addresses, interface names, paths, job messages or raw errors.
use crate::{
    format::*,
    monitor::Monitor,
    skin::*,
    state::{Desktop, Page},
};
use gpui::{prelude::*, *};
use gpui_kit_assets::IconName as I;
use std::fmt::Display;

const UNKNOWN: &str = "未提供";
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
            "桌面端",
            format!(
                "RustWire {} · {}",
                env!("CARGO_PKG_VERSION"),
                crate::PLATFORM_LABEL
            ),
        )];
        #[cfg(target_os = "macos")]
        if !self.available {
            let status = if self.stopped {
                "已停止"
            } else if !self.fault.is_empty() {
                "网卡读数不可用"
            } else if !self.started {
                "等待采样"
            } else {
                "已开启"
            };
            rows.push(("实时观测", status.into()));
            rows.push((
                "网卡读数",
                format!(
                    "{} / {} 有效",
                    s.interfaces.iter().filter(|nic| nic.valid).count(),
                    s.interfaces.len()
                ),
            ));
            rows.push((
                "连接快照",
                if self.stopped {
                    "已停止"
                } else if self.record.active() {
                    "记录期间每秒采样"
                } else {
                    "仅打开连接页时读取"
                }
                .into(),
            ));
            let last = &self.record.latest;
            rows.push(("本机历史", self.record.message()));
            if let Some((_, end)) = last.bounds {
                rows.push(("最近提交", stamp(end)));
            }
            if self.record.active() || last.writes != 0 {
                rows.push((
                    "本次记录",
                    format!("已写入 {} 段 · 中断 {} 次", last.writes, last.interrupted),
                ));
            }
            return rows;
        }
        if !self.available {
            let state = match self.fault.as_str() {
                "服务未安装" | "服务已停止" | "服务访问受限" | "服务协议不兼容" | "协议不兼容" => {
                    self.fault.as_str()
                }
                _ => "服务未连接",
            };
            rows.push(("后台服务", state.to_string()));
            return rows;
        }
        rows.push((
            "后台服务",
            format!(
                "{} · {}",
                version(&s.version),
                if s.store_error {
                    "写入异常".into()
                } else {
                    s.state.description()
                }
            ),
        ));
        rows.push(("启动时间", stamp(s.service_started)));
        rows.push((
            "采样进度",
            format!("第 {} 次 · 已写入 {} 条", s.generation, s.stored_rows),
        ));
        rows.push((
            "进程归因",
            if s.process_events {
                "进程事件与系统快照"
            } else {
                "系统快照；短时进程可能无法归因"
            }
            .into(),
        ));
        rows.push((
            "DNS 候选",
            if s.dns_available {
                "系统事件可用"
            } else if s.version.starts_with("0.2.") {
                "旧版服务不支持"
            } else {
                "当前不可用"
            }
            .into(),
        ));
        rows.push((
            "最近提交",
            s.committed_at.map(stamp).unwrap_or_else(|| UNKNOWN.into()),
        ));
        rows.push((
            "写入队列",
            format!("待写 {} · 未写入 {}", number(s.pending), number(s.unsaved)),
        ));
        rows.push((
            "本次丢失",
            format!("ETW {} 个事件 · 队列溢出 {} 批", s.lost, s.dropped),
        ));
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
    pub fn diagnostic_panel(&self, p: Skin, cx: &mut Context<Self>) -> Div {
        let mut panel = col()
            .gap(px(5.))
            .px(px(13.))
            .py(px(10.))
            .rounded(px(6.))
            .bg(p.hover);
        for (key, value) in self.monitor.diagnostic_rows() {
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
                .child(label("仅含本机状态，不含应用名、端点或路径", p.muted))
                .child(fill_space())
                .child(
                    p.button("copy-health", false)
                        .child(icon(I::Copy, 14.))
                        .child("复制摘要")
                        .on_click(cx.listener(|s, _, _, cx| {
                            cx.write_to_clipboard(ClipboardItem::new_string(s.monitor.summary()));
                            s.toast("诊断摘要已复制", cx);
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
