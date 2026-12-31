//! Local, display-only IP attribution. Do not send a host to a resolver,
//! infer its location from a DNS name, or persist a derived location.
use crate::{
    monitor::Origin,
    strings::{common, hosts as text},
};
use gpui::SharedString;
use rustwire_core::Entry;
use std::{net::IpAddr, sync::OnceLock};

/// Prepared with the ranking page. Never resolve an address while drawing.
pub struct HostLabel {
    pub region: Region,
    pub domain: Option<SharedString>,
}

impl HostLabel {
    pub fn for_entry(source: &Origin, entry: &Entry, needle: &str) -> Self {
        Self {
            region: Region::for_entry(source, entry),
            domain: domain(source, entry, needle).map(|name| name.to_owned().into()),
        }
    }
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
        Origin::Native { .. } => " / ",
        #[cfg(target_os = "macos")]
        Origin::Observed(_, _) => return None,
    };
    let mut first = None;
    for item in entry.detail.split(separator) {
        let name = item.split_once(" · ").map_or(item, |(name, _)| name).trim();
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
        first.get_or_insert(name);
    }
    first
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
    pub flag: SharedString,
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

    pub fn for_entry(source: &Origin, entry: &Entry) -> Self {
        let Some(raw) = entry.host.as_deref().filter(|_| entry.app.is_none()) else {
            return Self::Unknown;
        };
        // GlassWire encodes an address union; native histories store IP octets.
        let ip = match source {
            Origin::Archive(_) => {
                rustwire_glasswire::decode::address(raw).and_then(|name| name.parse().ok())
            }
            _ => rustwire_core::blob_ip(raw),
        };
        ip.map_or(Self::Unknown, Self::locate)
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
        let flag = [a, b]
            .into_iter()
            .filter_map(|letter| char::from_u32(0x1f1e6 + u32::from(letter - b'A')))
            .collect::<String>();
        Country {
            code,
            flag: flag.into(),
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
        assert_eq!(us.flag.as_ref(), "🇺🇸");
        #[cfg(target_os = "macos")]
        assert_eq!(us.name.as_ref(), "美国");
        assert!(matches!(lookup("2001:4860:4860::8888"), Region::Country(_)));
        assert!(country("AAx").is_none() && country("uS").is_none());
        assert!(std::ptr::eq(us, country("US").unwrap()));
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
    fn a_host_is_decoded_only_in_its_own_source_format() {
        let mut e = Entry {
            host: Some(vec![8, 8, 8, 8]),
            name: "192.168.0.1".into(),
            ..Default::default()
        };
        let archive = Origin::Archive(Default::default());
        let native = Origin::Native { legacy: false };
        assert!(matches!(Region::for_entry(&native, &e), Region::Country(_)));
        assert_eq!(Region::for_entry(&archive, &e), Region::Unknown);
        e.host = Some(vec![8, 1, 16, 10]);
        assert_eq!(Region::for_entry(&archive, &e), Region::Lan);
        e.host = None;
        assert_eq!(Region::for_entry(&native, &e), Region::Unknown);
    }
}
