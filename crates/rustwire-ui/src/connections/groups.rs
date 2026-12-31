//! Group the already filtered/sorted connection table. Group order is the
//! first occurrence in that table. Never group by PID or by basename alone.
use super::Connections;
use crate::strings::connections as text;
use crate::{skin::*, state::Desktop};
use gpui::{prelude::*, *};
use gpui_kit_assets::IconName as I;
use sha2::{Digest, Sha256};
use std::collections::{HashMap, HashSet, VecDeque};

const MAX_OPEN: usize = 128;
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Options {
    pub grouped: bool,
    pub hide_unowned: bool,
    open: VecDeque<String>,
}

impl Options {
    pub fn restore_open(&mut self, s: &str) {
        self.open.clear();
        for id in s.split(',').take(MAX_OPEN) {
            if id.len() == 64 && id.bytes().all(|b| b.is_ascii_hexdigit()) {
                self.remember(id, true);
            }
        }
    }
    pub fn saved_open(&self) -> String {
        self.open
            .iter()
            .map(String::as_str)
            .collect::<Vec<_>>()
            .join(",")
    }
    fn remember(&mut self, key: &str, open: bool) {
        self.open.retain(|s| s != key);
        if open {
            if self.open.len() >= MAX_OPEN {
                self.open.pop_front();
            }
            self.open.push_back(key.to_string());
        }
    }
}

#[derive(Clone, Copy)]
pub(super) enum Item {
    Socket(usize, Option<usize>),
    Header(usize),
}

pub(super) struct Group {
    key: String,
    name: String,
    pub(super) members: Vec<usize>,
    tcp: usize,
    established: usize,
    open: bool,
}

impl Connections {
    pub(super) fn arrange(&mut self, filtered: Vec<usize>) {
        self.matched = filtered.len();
        self.groups.clear();
        self.visible.clear();
        if !self.options.grouped {
            self.visible
                .extend(filtered.into_iter().map(|i| Item::Socket(i, None)));
            self.active_group = None;
            return;
        }
        let mut positions = HashMap::new();
        let manual: HashSet<_> = self.options.open.iter().map(String::as_str).collect();
        for index in filtered {
            let c = &self.table.rows[index];
            let (identity, name) = c.category();
            let group = *positions.entry(identity.clone()).or_insert_with(|| {
                // A preference should not end up storing executable paths or endpoints.
                let key = format!("{:x}", Sha256::digest(identity.as_bytes()));
                let open = if self.query.is_empty() {
                    manual.contains(key.as_str())
                } else {
                    !self.folded.contains(&key)
                };
                let n = self.groups.len();
                self.groups.push(Group {
                    key,
                    name: name.into(),
                    members: Vec::new(),
                    tcp: 0,
                    established: 0,
                    open,
                });
                n
            });
            let g = &mut self.groups[group];
            g.members.push(index);
            g.tcp += usize::from(c.key.protocol == 6);
            g.established +=
                usize::from(c.state == rustwire_collector::connections::SocketState::Established);
        }
        self.rebuild_rows();
    }

    fn rebuild_rows(&mut self) {
        self.visible.clear();
        let mut active = false;
        for (index, g) in self.groups.iter().enumerate() {
            if g.members.len() == 1 {
                self.visible.push(Item::Socket(g.members[0], None));
            } else {
                active |= self.active_group.as_ref() == Some(&g.key);
                self.visible.push(Item::Header(index));
                if g.open {
                    self.visible
                        .extend(g.members.iter().map(|&i| Item::Socket(i, Some(index))));
                }
            }
        }
        if !active {
            self.active_group = None;
        }
    }

    pub(super) fn cursor(&self) -> Option<usize> {
        self.visible.iter().position(|item| match *item {
            Item::Header(i) => self.active_group.as_ref() == Some(&self.groups[i].key),
            Item::Socket(i, _) => self
                .picked
                .as_ref()
                .is_some_and(|c| !self.stale && c.key == self.table.rows[i].key),
        })
    }

    pub(super) fn select(&mut self, i: usize) {
        self.cancel_lookup();
        self.detail_scroll.set_offset(Point::default());
        self.stale = false;
        self.active_group = None;
        self.picked = None;
        match self.visible[i] {
            Item::Header(g) => self.active_group = Some(self.groups[g].key.clone()),
            Item::Socket(r, _) => self.picked = Some(self.table.rows[r].clone()),
        }
        self.scroll.scroll_to_item(i, ScrollStrategy::Nearest);
    }

    pub(super) fn pick_socket(&mut self, index: usize) {
        if let Some(group) = self
            .groups
            .iter_mut()
            .find(|g| !g.open && g.members.contains(&index))
        {
            group.open = true;
            self.rebuild_rows();
        }
        if let Some(pos) = self
            .visible
            .iter()
            .position(|item| matches!(item,Item::Socket(i,_) if *i==index))
        {
            self.select(pos);
        }
    }

    fn disclose(&mut self, key: &str, next: Option<bool>) -> bool {
        let Some(g) = self
            .groups
            .iter_mut()
            .find(|g| g.key == key && g.members.len() > 1)
        else {
            return false;
        };
        g.open = next.unwrap_or(!g.open);
        let persist = self.query.is_empty();
        if persist {
            self.options.remember(&g.key, g.open);
        } else if g.open {
            self.folded.remove(&g.key);
        } else {
            self.folded.insert(g.key.clone());
        }
        self.active_group = Some(g.key.clone());
        self.picked = None;
        self.cancel_lookup();
        self.rebuild_rows();
        if let Some(i) = self.cursor() {
            self.scroll.scroll_to_item(i, ScrollStrategy::Nearest);
        }
        persist
    }
    #[cfg(feature = "ui-qa")]
    pub fn rendered(&self) -> usize {
        self.visible.len()
    }
}

impl Desktop {
    pub(crate) fn toggle_connection_groups(&mut self, w: &mut Window, cx: &mut Context<Self>) {
        #[cfg(target_os = "macos")]
        if self.connections.in_process_view() {
            return;
        }
        if self.connections.in_map() {
            return;
        }
        self.connections.options.grouped = !self.connections.options.grouped;
        self.connections.search(&self.connections.query.clone());
        self.focus.focus(w, cx);
        self.save(cx);
        cx.notify()
    }

    pub(super) fn group_key(&mut self, key: &str, cx: &mut Context<Self>) -> bool {
        let m = &mut self.connections;
        let Some(i) = m.cursor() else { return false };
        let (id, next) = match (m.visible[i], key) {
            (Item::Header(g), "enter") => (g, None),
            (Item::Header(g), "right") => (g, Some(true)),
            (Item::Header(g) | Item::Socket(_, Some(g)), "left") => (g, Some(false)),
            _ => return false,
        };
        let token = m.groups[id].key.clone();
        if m.disclose(&token, next) {
            self.save(cx);
        }
        cx.notify();
        true
    }

    pub(super) fn group_row(
        &self,
        index: usize,
        group: usize,
        p: Skin,
        width: f32,
        cx: &mut Context<Self>,
    ) -> Stateful<Div> {
        let m = &self.connections;
        let g = &m.groups[group];
        let active = m.active_group.as_ref() == Some(&g.key);
        let toggle = g.key.clone();
        let key = g.key.clone();
        let count = g.members.len();
        let hint = m.table.rows[g.members[0]].app.path.clone();
        row()
            .id(("socket-group", index))
            .h(px(31.))
            .w_full()
            .gap(px(7.))
            .pl(px(5.))
            .pr(px(14.))
            .cursor_pointer()
            .when(active, |s| s.bg(p.soft))
            .hover(move |s| s.bg(p.hover))
            .on_click(cx.listener(move |s, e: &ClickEvent, w, cx| {
                s.focus.focus(w, cx);
                let m = &mut s.connections;
                if e.click_count() >= 2 {
                    if m.disclose(&key, None) {
                        s.save(cx);
                    }
                } else {
                    m.cancel_lookup();
                    m.picked = None;
                    m.active_group = (!active).then(|| key.clone());
                }
                cx.notify()
            }))
            .child(
                p.glyph(
                    ("toggle-socket-group", index),
                    if g.open {
                        I::ChevronDown
                    } else {
                        I::ChevronRight
                    },
                    if g.open {
                        text::collapse()
                    } else {
                        text::expand()
                    },
                    false,
                )
                .w(px(24.))
                .h(px(24.))
                .on_click(cx.listener(move |s, _, w, cx| {
                    cx.stop_propagation();
                    s.focus.focus(w, cx);
                    if s.connections.disclose(&toggle, None) {
                        s.save(cx);
                    }
                    cx.notify()
                })),
            )
            .child(self.process_icon(&m.table.rows[g.members[0]].app, I::AppWindow, p.accent, 16.))
            .child(
                div()
                    .id(("group-name", index))
                    .min_w_0()
                    .truncate()
                    .font_weight(FontWeight::MEDIUM)
                    .child(crate::strings::metadata(&g.name).to_owned())
                    .when(!hint.is_empty(), |s| {
                        s.tooltip(move |w, cx| LabelTip::new(hint.clone()).build(w, cx))
                    }),
            )
            .child(label(text::socket_count(count), p.muted).flex_shrink_0())
            .child(fill_space())
            .when(width > 720., |s| {
                s.child(
                    label(format!("TCP {}    UDP {}", g.tcp, count - g.tcp), p.muted).mr(px(26.)),
                )
            })
            .child(label(
                text::established_count(g.established),
                if g.established > 0 {
                    p.down_text
                } else {
                    p.muted
                },
            ))
    }
}

#[cfg(test)]
mod tests {
    use super::{Connections, Item, MAX_OPEN, Options};
    use rustwire_collector::connections::{Connection, Snapshot, SocketKey};
    fn row(pid: u32, path: &str) -> Connection {
        Connection {
            rtt_us: None,
            key: SocketKey {
                source: rustwire_collector::connections::SnapshotSource::WindowsIpHelper,
                pid,
                birth: 123,
                protocol: 6,
                local: format!("192.0.2.1:{}", 50000 + pid).parse().unwrap(),
                remote: Some("203.0.113.1:443".parse().unwrap()),
            },
            app: rustwire_core::Process {
                pid,
                created: 123,
                path: path.into(),
            },
            state: rustwire_collector::connections::SocketState::Established,
            bytes: None,
        }
    }
    #[test]
    fn filtering_before_grouping_preserves_identity_and_manual_expansion() {
        let mut m = Connections::default();
        m.options.grouped = true;
        m.replace(
            Snapshot {
                rows: vec![
                    row(1, r"C:\A\client.exe"),
                    row(2, "c:/a/CLIENT.exe"),
                    row(3, r"C:\B\client.exe"),
                    row(0, ""),
                    row(87, ""),
                ],
                missing: 0,
            },
            false,
        );
        assert_eq!((m.matched, m.visible.len()), (5, 4));
        let n = m
            .visible
            .iter()
            .position(|r| matches!(r, Item::Header(_)))
            .unwrap();
        m.select(n);
        let key = m.active_group.clone().unwrap();
        assert!(m.disclose(&key, Some(true)));
        assert_eq!(m.visible.len(), 6);
        m.options.hide_unowned = true;
        m.search("client");
        assert_eq!((m.matched, m.visible.len()), (3, 4));
        assert!(!m.disclose(&key, Some(false)));
        assert_eq!(m.visible.len(), 2);
        m.search("");
        assert_eq!((m.matched, m.visible.len()), (4, 5));
        let stored = m.options.saved_open();
        assert_eq!(stored.len(), 64);
        assert!(!stored.contains("client"));
        let mut restored = Options::default();
        restored.restore_open(&stored);
        assert_eq!(restored.open, m.options.open);
        m.search("pid:3");
        assert!(matches!(m.visible.as_slice(), [Item::Socket(2, None)]));
    }
    #[test]
    fn malformed_preferences_are_bounded() {
        let mut prefs = Options::default();
        let s = (0..(MAX_OPEN + 50))
            .map(|n| format!("{n:064x}"))
            .collect::<Vec<_>>()
            .join(",");
        prefs.restore_open(&s);
        assert_eq!(prefs.open.len(), MAX_OPEN);
        prefs.restore_open("file.exe,0x0,ZZ");
        assert!(prefs.open.is_empty());
    }
}
