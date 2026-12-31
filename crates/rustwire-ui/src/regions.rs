//! Local, display-only IP attribution. Do not send a host to a resolver,
//! infer its location from a DNS name, or persist a derived location.
use crate::{
    monitor::Origin,
    services::{self, Service},
    strings::{common, hosts as text},
};
use gpui::{Image, ImageFormat, SharedString};
use rustwire_core::Entry;
use std::{
    net::IpAddr,
    sync::{Arc, OnceLock},
};

/// Prepared with the ranking page. Never resolve an address while drawing.
pub struct HostLabel {
    pub region: Region,
    pub domain: Option<SharedString>,
    pub service: Option<&'static Service>,
    pub endpoint: Option<crate::endpoints::Endpoint>,
}

impl HostLabel {
    pub fn subtitle(&self) -> SharedString {
        self.domain
            .clone()
            .unwrap_or_else(|| text::NO_DOMAIN.into())
    }

    pub fn for_entry(source: &Origin, entry: &Entry, needle: &str) -> Self {
        let name = domain(source, entry, needle);
        let ip = entry_ip(source, entry);
        Self {
            region: ip.map_or(Region::Unknown, Region::locate),
            endpoint: ip.and_then(crate::endpoints::lookup),
            service: name.and_then(services::lookup),
            domain: name.map(|name| name.to_owned().into()),
        }
    }
}

fn candidates<'a>(detail: &'a str, separator: &'static str) -> impl Iterator<Item = &'a str> {
    detail
        .split(separator)
        .map(|item| item.split_once(" · ").map_or(item, |(name, _)| name).trim())
}

pub fn matches_service(entry: &Entry, term: &str) -> bool {
    let separator = if crate::history::imported(entry).is_some() {
        " · "
    } else {
        " / "
    };
    entry.host.is_some()
        && candidates(&entry.detail, separator).any(|name| services::matches(name, term))
}

fn domain<'a>(source: &Origin, entry: &'a Entry, needle: &str) -> Option<&'a str> {
    if entry.host.is_none() || entry.app.is_some() || entry.detail.is_empty() {
        return None;
    }
    // GlassWire lists aliases in name order. The service lists timestamped
    // DNS candidates newest first. Keep their original order and prefer a
    // matching alias when the user searched for one.
    let separator = match source {
        Origin::Archive(_) => " · ",
        Origin::Native { .. } | Origin::Replica(_) => " / ",
        #[cfg(target_os = "macos")]
        Origin::Observed(_, _) if entry.contributions.iter().any(|p| p.batch.is_some()) => " / ",
        #[cfg(target_os = "macos")]
        Origin::Observed(_, _) => return None,
    };
    let mut first = None;
    let mut service_hit = None;
    for name in candidates(&entry.detail, separator) {
        let host = name.strip_suffix('.').unwrap_or(name);
        if host.len() > 253
            || !host.contains('.')
            || host.parse::<IpAddr>().is_ok()
            || !host.split('.').all(|part| {
                !part.is_empty()
                    && part.len() <= 63
                    && !part.starts_with('-')
                    && !part.ends_with('-')
                    && part
                        .chars()
                        .all(|c| c.is_alphanumeric() || matches!(c, '-' | '_'))
            })
        {
            continue;
        }
        if needle.is_empty() || name.to_lowercase().contains(needle) {
            return Some(name);
        }
        if service_hit.is_none() && services::matches(name, needle) {
            service_hit = Some(name);
        }
        first.get_or_insert(name);
    }
    service_hit.or(first)
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Region {
    Country(&'static Country),
    Lan,
    Loopback,
    Shared,
    Reserved,
    Unknown,
}

#[derive(Debug, PartialEq, Eq)]
pub struct Country {
    pub code: &'static str,
    pub name: SharedString,
    pub flag: Option<Arc<Image>>,
}

fn flag_svg(code: &str) -> Option<&'static str> {
    include!(concat!(env!("OUT_DIR"), "/flags.rs"))
}

fn entry_ip(source: &Origin, entry: &Entry) -> Option<IpAddr> {
    let raw = entry.host.as_deref().filter(|_| entry.app.is_none())?;
    // GlassWire encodes an address union; native histories store IP octets.
    match source {
        Origin::Archive(_) => rustwire_glasswire::decode::address(raw)?.parse().ok(),
        _ => rustwire_core::blob_ip(raw),
    }
}

impl Region {
    pub fn name(self) -> SharedString {
        match self {
            Self::Country(c) => c.name.clone(),
            Self::Lan => text::LAN.into(),
            Self::Loopback => text::LOOPBACK.into(),
            Self::Shared => text::SHARED.into(),
            Self::Reserved => text::RESERVED.into(),
            Self::Unknown => common::UNKNOWN.into(),
        }
    }

    pub(crate) fn locate(ip: IpAddr) -> Self {
        let ip = ip.to_canonical();
        if ip.is_loopback() {
            return Self::Loopback;
        }
        if ip.is_unspecified() || ip.is_multicast() {
            return Self::Reserved;
        }
        match ip {
            IpAddr::V4(v) => {
                if v.is_private() || v.is_link_local() {
                    return Self::Lan;
                }
                let [a, b, c, d] = v.octets();
                if a == 100 && (64..128).contains(&b) {
                    return Self::Shared;
                }
                if a == 0
                    || a >= 240
                    || v.is_documentation()
                    || a == 198 && (18..=19).contains(&b)
                    || (a, b, c) == (192, 0, 0) && !matches!(d, 9 | 10)
                    || (a, b, c) == (192, 88, 99)
                {
                    return Self::Reserved;
                }
            }
            IpAddr::V6(v) => {
                if v.is_unique_local() || v.is_unicast_link_local() {
                    return Self::Lan;
                }
                let [a, b, ..] = v.segments();
                // Only global unicast. Do not label documentation, benchmarking,
                // transition mechanisms or protocol-specific identifiers.
                if !(0x2000..=0x3fff).contains(&a)
                    || (a, b) == (0x2001, 0x0db8)
                    || a == 0x2002
                    || a == 0x2001 && (b == 0 || b == 2 || (0x10..=0x3f).contains(&b))
                    || a == 0x3fff && b < 0x1000
                {
                    return Self::Reserved;
                }
            }
        }
        utopia_geo::lookup(ip)
            .and_then(|value| country(value.code))
            .map_or(Self::Unknown, Self::Country)
    }
}

/// Cache only ISO labels (at most 26²), never addresses or host names.
fn country(code: &'static str) -> Option<&'static Country> {
    static LABELS: [OnceLock<Country>; 26 * 26] = [const { OnceLock::new() }; 26 * 26];
    let [a, b] = *code.as_bytes() else {
        return None;
    };
    if !a.is_ascii_uppercase() || !b.is_ascii_uppercase() {
        return None;
    }
    let index = usize::from(a - b'A') * 26 + usize::from(b - b'A');
    Some(LABELS[index].get_or_init(|| {
        let flag = flag_svg(code).map(|svg| {
            // Retain the viewBox, but let GPUI decode at icon size, not 640×480.
            let svg = svg.replacen("<svg ", r#"<svg width="20" height="15" "#, 1);
            Arc::new(Image::from_bytes(ImageFormat::Svg, svg.into_bytes()))
        });
        Country {
            code,
            flag,
            name: localized(code)
                .filter(|name| !name.is_empty())
                .map_or_else(|| code.into(), Into::into),
        }
    }))
}

#[cfg(target_os = "macos")]
fn localized(code: &str) -> Option<String> {
    use objc2_foundation::{NSLocale, NSString};
    objc2::rc::autoreleasepool(|_| {
        let locale = NSLocale::localeWithLocaleIdentifier(&NSString::from_str("zh-Hans"));
        locale
            .localizedStringForCountryCode(&NSString::from_str(code))
            .map(|value| value.to_string())
    })
}

#[cfg(windows)]
fn localized(code: &str) -> Option<String> {
    use windows_sys::Win32::Globalization::{GEO_FRIENDLYNAME, GetGeoInfoEx};
    let tag: Vec<_> = code.encode_utf16().chain([0]).collect();
    let mut out = [0u16; 128];
    // SAFETY: tag is a terminated ISO code. The writable length is in UTF-16 units.
    let len = unsafe {
        GetGeoInfoEx(
            tag.as_ptr(),
            GEO_FRIENDLYNAME,
            out.as_mut_ptr(),
            out.len() as i32,
        )
    };
    if len <= 1 {
        return None;
    }
    String::from_utf16(&out[..len as usize - 1]).ok()
}

#[cfg(test)]
mod tests {
    use super::*;
    fn lookup(value: &str) -> Region {
        Region::locate(value.parse().unwrap())
    }

    #[test]
    fn lan_and_reserved_addresses_do_not_receive_a_country() {
        for s in [
            "10.0.0.1",
            "172.16.0.1",
            "172.31.255.254",
            "192.168.0.77",
            "169.254.1.9",
            "fe80::a",
            "fc00::1",
            "fd01:1234::1",
            "::ffff:10.2.3.4",
        ] {
            assert_eq!(lookup(s), Region::Lan);
        }
        for s in ["172.15.255.255", "172.32.0.1", "192.169.0.1", "100.128.0.0"] {
            assert_ne!(lookup(s), Region::Lan);
        }
        for s in ["100.64.0.0", "100.127.255.255"] {
            assert_eq!(lookup(s), Region::Shared);
        }
        for s in ["127.0.0.1", "::1", "::ffff:127.0.0.1"] {
            assert_eq!(lookup(s), Region::Loopback);
        }
        for s in [
            "0.0.0.0",
            "203.0.113.5",
            "198.19.0.1",
            "224.0.0.1",
            "255.255.255.255",
            "::",
            "ff02::1",
            "2001:db8::1",
            "3fff::1",
        ] {
            assert_eq!(lookup(s), Region::Reserved);
        }
    }

    #[test]
    fn flags_are_derived_from_real_iso_codes_for_both_address_families() {
        assert_eq!(lookup("8.8.8.8"), lookup("::ffff:8.8.8.8"));
        let Region::Country(us) = lookup("8.8.8.8") else {
            panic!()
        };
        assert_eq!(us.code, "US");
        assert_eq!(us.flag.as_ref().unwrap().format, ImageFormat::Svg);
        assert!(flag_svg("US").unwrap().contains("flag-icons-us"));
        #[cfg(target_os = "macos")]
        assert_eq!(us.name.as_ref(), "美国");
        assert!(matches!(lookup("2001:4860:4860::8888"), Region::Country(_)));
        assert!(country("AAx").is_none() && country("uS").is_none());
        assert!(std::ptr::eq(us, country("US").unwrap()));
    }

    #[test]
    fn all_mapped_flags_render_in_color_from_bundled_svg() {
        let renderer = gpui::SvgRenderer::new(Arc::new(()));
        let mut count = 0;
        for line in include_str!("connections/map/places.tsv").lines() {
            let code = line.split('\t').next().unwrap();
            let Some(region) = country(code) else {
                continue;
            };
            let flag = region.flag.as_ref().unwrap();
            let image = renderer.render_single_frame(&flag.bytes, 1.).unwrap();
            let pixels = image.as_bytes(0).unwrap();
            assert_eq!(pixels.len(), 40 * 30 * 4, "{code}");
            assert!(
                pixels
                    .as_chunks::<4>()
                    .0
                    .iter()
                    .any(|p| p[3] > 0 && (p[0] != p[1] || p[1] != p[2])),
                "{code}"
            );
            count += 1;
        }
        assert_eq!(count, 250);
        assert!(flag_svg("ZZ").is_none());
    }

    #[test]
    fn domain_subtitles_prefer_search_hits_and_exclude_unrelated_metadata() {
        let archive = Origin::Archive(Default::default());
        let native = Origin::Native { legacy: false };
        let mut entry = Entry {
            host: Some(vec![10, 0, 0, 8]),
            detail: "alpha.test · Beta.test · 例子.测试".into(),
            ..Default::default()
        };
        assert_eq!(domain(&archive, &entry, ""), Some("alpha.test"));
        assert_eq!(domain(&archive, &entry, "beta"), Some("Beta.test"));
        assert_eq!(domain(&archive, &entry, "测试"), Some("例子.测试"));
        assert_eq!(domain(&archive, &entry, "10.0"), Some("alpha.test"));
        entry.detail =
            "nas.local · 系统 DNS 12-31 10:20 / other.test · 系统 DNS 12-30 10:00".into();
        assert_eq!(domain(&native, &entry, ""), Some("nas.local"));
        assert_eq!(domain(&native, &entry, "other"), Some("other.test"));
        for invalid in [
            "",
            "10.0.0.8",
            "fe80::8",
            "/tmp/name.app",
            "0.2.0 旧记录，不推断远端",
            "bad..test",
            "https://foo.test",
        ] {
            entry.detail = invalid.into();
            assert_eq!(domain(&archive, &entry, ""), None);
        }
        entry.detail = "ignored.test".into();
        entry.app = Some(5);
        assert_eq!(domain(&archive, &entry, ""), None);
        entry.app = None;
        entry.host = None;
        assert_eq!(domain(&native, &entry, ""), None);
    }

    #[test]
    fn service_follows_visible_alias_only() {
        let source = Origin::Native { legacy: false };
        let mut e = Entry {
            host: Some(vec![10, 0, 0, 8]),
            detail: "unknown.test · 系统 DNS 12-31 10:20 / I0.HDSLB.com. · 系统 DNS 12-30 10:00"
                .into(),
            ..Default::default()
        };
        assert!(HostLabel::for_entry(&source, &e, "").service.is_none());
        let matched = HostLabel::for_entry(&source, &e, "哔哩");
        assert_eq!(matched.subtitle().as_ref(), "I0.HDSLB.com.");
        assert_eq!(matched.service.unwrap().name, "哔哩哔哩");
        e.detail.clear();
        let blank = HostLabel::for_entry(&source, &e, "");
        assert!(blank.service.is_none());
        assert_eq!(blank.subtitle().as_ref(), "无域名");
    }

    #[test]
    fn a_host_is_decoded_only_in_its_own_source_format() {
        let mut e = Entry {
            host: Some(vec![8, 8, 8, 8]),
            name: "192.168.0.1".into(),
            ..Default::default()
        };
        let archive = Origin::Archive(Default::default());
        let native = Origin::Native { legacy: false };
        let label = HostLabel::for_entry(&native, &e, "");
        assert!(matches!(label.region, Region::Country(_)));
        assert_eq!(
            label.endpoint.unwrap().kind,
            crate::endpoints::Kind::PublicDns
        );
        assert_eq!(label.subtitle().as_ref(), "无域名");
        assert!(label.service.is_none());
        let invalid = HostLabel::for_entry(&archive, &e, "");
        assert_eq!(invalid.region, Region::Unknown);
        assert!(invalid.endpoint.is_none());
        e.host = Some(vec![8, 1, 16, 10]);
        assert_eq!(HostLabel::for_entry(&archive, &e, "").region, Region::Lan);
        e.host = None;
        assert_eq!(
            HostLabel::for_entry(&native, &e, "").region,
            Region::Unknown
        );
    }
}
