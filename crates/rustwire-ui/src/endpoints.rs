//! Display hints for published infrastructure addresses. Never infer a
//! protocol, manufacture a DNS alias or classify a subnet from one host.
use crate::{skin::*, strings::hosts as text};
use gpui::{prelude::*, *};
use std::{
    collections::HashMap,
    net::{IpAddr, SocketAddr},
    sync::LazyLock,
};

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Kind {
    PublicDns,
    Time,
}

impl Kind {
    pub fn search(term: &str) -> Option<Self> {
        match term {
            "dns" | "public dns" | "公共 dns" | "公共dns" => Some(Self::PublicDns),
            "ntp" | "time sync" | "时间同步" => Some(Self::Time),
            _ => None,
        }
    }

    fn title(self, compact: bool) -> &'static str {
        match (self, compact) {
            (Self::PublicDns, false) => text::public_dns(),
            (Self::Time, false) => text::time_sync(),
            (Self::PublicDns, true) => "DNS",
            (Self::Time, true) => "NTP",
        }
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct Endpoint {
    pub kind: Kind,
    pub provider: &'static str,
}

// Only explicit service addresses from provider documentation. No outbound
// requests, DNS lookups, or checks against local resolver configuration.
static ADDRESSES: LazyLock<HashMap<IpAddr, Endpoint>> = LazyLock::new(|| {
    use Kind::*;
    let mut entries = HashMap::new();
    for (kind, provider, addresses) in [
        // https://developers.google.com/speed/public-dns/docs/using
        (
            PublicDns,
            "Google",
            "8.8.8.8 8.8.4.4 2001:4860:4860::8888 2001:4860:4860::8844",
        ),
        // https://developers.cloudflare.com/1.1.1.1/ip-addresses/
        (
            PublicDns,
            "Cloudflare",
            "1.1.1.1 1.0.0.1 2606:4700:4700::1111 2606:4700:4700::1001
            1.1.1.2 1.0.0.2 2606:4700:4700::1112 2606:4700:4700::1002
            1.1.1.3 1.0.0.3 2606:4700:4700::1113 2606:4700:4700::1003",
        ),
        // https://help.aliyun.com/zh/dns/free-service-disclaimer
        (
            PublicDns,
            "阿里云",
            "223.5.5.5 223.6.6.6 2400:3200::1 2400:3200:baba::1",
        ),
        // https://cloud.tencent.com/document/product/302/110786
        (PublicDns, "腾讯云 DNSPod", "119.29.29.29"),
        // https://dudns.baidu.com/support/localdns/Address/
        (PublicDns, "百度", "180.76.76.76 2400:da00::6666"),
        // https://www.114dns.com/index.html
        (
            PublicDns,
            "114DNS",
            "114.114.114.114 114.114.115.115 114.114.114.119
            114.114.115.119 114.114.114.110 114.114.115.110",
        ),
        // https://docs.quad9.net/services/
        (
            PublicDns,
            "Quad9",
            "9.9.9.9 149.112.112.112 2620:fe::fe 2620:fe::9
            9.9.9.10 149.112.112.10 2620:fe::10 2620:fe::fe:10
            9.9.9.11 149.112.112.11 2620:fe::11 2620:fe::fe:11
            9.9.9.12 149.112.112.12 2620:fe::12 2620:fe::fe:12",
        ),
        // https://adguard-dns.io/en/public-dns.html
        (
            PublicDns,
            "AdGuard",
            "94.140.14.14 94.140.15.15 2a10:50c0::ad1:ff 2a10:50c0::ad2:ff
            94.140.14.140 94.140.14.141 2a10:50c0::1:ff 2a10:50c0::2:ff
            94.140.14.15 94.140.15.16 2a10:50c0::bad1:ff 2a10:50c0::bad2:ff",
        ),
        // https://tf.nist.gov/tf-cgi/servers.cgi/en-en/
        (
            Time,
            "NIST",
            "129.6.15.25 129.6.15.26 129.6.15.27 129.6.15.28 129.6.15.29 129.6.15.30
            2610:20:6f15:15::25 2610:20:6f15:15::26 2610:20:6f15:15::27
            132.163.97.1 132.163.97.2 132.163.97.3 132.163.97.4 132.163.97.6
            2610:20:6f97:97::4 2610:20:6f97:97::6
            132.163.96.1 132.163.96.2 132.163.96.3 132.163.96.4 132.163.96.6
            2610:20:6f96:96::4 2610:20:6f96:96::6",
        ),
    ] {
        for raw in addresses.split_ascii_whitespace() {
            let ip = raw.parse::<IpAddr>().expect("invalid bundled endpoint");
            assert!(
                entries.insert(ip, Endpoint { kind, provider }).is_none(),
                "duplicate endpoint: {ip}"
            );
        }
    }
    entries
});

pub fn lookup(ip: IpAddr) -> Option<Endpoint> {
    ADDRESSES.get(&ip.to_canonical()).copied()
}

pub fn remote(peer: Option<SocketAddr>) -> Option<Endpoint> {
    peer.and_then(|addr| lookup(addr.ip()))
}

impl Endpoint {
    pub fn badge(self, p: Skin, compact: bool) -> Div {
        let ink = match self.kind {
            Kind::PublicDns => p.up_text,
            Kind::Time => p.down_text,
        };
        label(self.kind.title(compact), ink)
            .text_size(px(11.))
            .line_height(px(16.))
            .font_weight(FontWeight::MEDIUM)
            .flex_shrink_0()
            .px(px(5.))
            .rounded(px(3.))
            .bg(p.metric_tint(ink))
    }

    pub fn details(self, p: Skin) -> Stateful<Div> {
        row()
            .id("address-use")
            .gap(px(7.))
            .flex_shrink_0()
            .child(self.badge(p, false))
            .child(crate::services::brand(self.provider))
            .tooltip(|w, cx| LabelTip::new(text::endpoint_hint()).build(w, cx))
    }

    pub fn tip(self, value: &str) -> String {
        format!(
            "{value}\n{} · {}\n{}",
            self.kind.title(false),
            crate::services::brand(self.provider),
            text::endpoint_hint()
        )
    }
}

#[cfg(test)]
mod tests {
    use super::{Endpoint, Kind, lookup, remote};

    #[test]
    fn only_exact_remote_addresses_get_labels() {
        for (ip, provider) in [
            ("::ffff:8.8.8.8", "Google"),
            ("2606:4700:4700::1111", "Cloudflare"),
            ("223.5.5.5", "阿里云"),
            ("119.29.29.29", "腾讯云 DNSPod"),
            ("2400:da00::6666", "百度"),
            ("114.114.115.115", "114DNS"),
            ("2620:fe::fe", "Quad9"),
            ("94.140.14.14", "AdGuard"),
        ] {
            assert_eq!(
                lookup(ip.parse().unwrap()),
                Some(Endpoint {
                    kind: Kind::PublicDns,
                    provider
                })
            );
        }
        assert_eq!(
            lookup("129.6.15.28".parse().unwrap()).unwrap().kind,
            Kind::Time
        );
        assert!(remote(None).is_none());
        for peer in [
            "8.8.8.9:53",
            "192.168.1.1:53",
            "[::1]:853",
            "203.0.113.5:443",
            "132.163.97.5:123",
        ] {
            assert!(remote(Some(peer.parse().unwrap())).is_none());
        }
        assert_eq!(
            remote(Some("1.1.1.1:443".parse().unwrap())).unwrap().kind,
            Kind::PublicDns
        );
    }
}
