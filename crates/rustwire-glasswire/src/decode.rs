use anyhow::Result;
use rusqlite::{Connection, params};
use std::net::{Ipv4Addr, Ipv6Addr};

fn varint(buf: &mut &[u8]) -> Option<u64> {
    let mut n = 0;
    for shift in (0..64).step_by(7) {
        let (&byte, tail) = buf.split_first()?;
        *buf = tail;
        if shift == 63 && byte > 1 {
            return None;
        }
        n |= u64::from(byte & 127) << shift;
        if byte < 128 {
            return Some(n);
        }
    }
    None
}

/// Only the observed GlassWire address union. Other variants stay opaque.
pub fn address(buf: &[u8]) -> Option<String> {
    match buf {
        [8, 1, 16, rest @ ..] => {
            let mut rest = rest;
            let ip = u32::try_from(varint(&mut rest)?).ok()?;
            rest.is_empty()
                .then(|| Ipv4Addr::from(ip.to_le_bytes()).to_string())
        }
        [8, 2, 26, 16, ip @ ..] if ip.len() == 16 => {
            let octets: [u8; 16] = ip.try_into().ok()?;
            Some(Ipv6Addr::from(octets).to_string())
        }
        _ => None,
    }
}

fn fields(mut buf: &[u8]) -> Option<(&str, &str)> {
    let (mut name, mut path) = ("", "");
    while !buf.is_empty() {
        let tag = varint(&mut buf)?;
        if tag < 8 {
            return None;
        }
        let len = match tag & 7 {
            0 => {
                varint(&mut buf)?;
                continue;
            }
            1 => 8,
            2 => usize::try_from(varint(&mut buf)?).ok()?,
            5 => 4,
            _ => return None,
        };
        let (field, rest) = buf.split_at_checked(len)?;
        if matches!(tag, 34 | 50) {
            let s = std::str::from_utf8(field).ok()?.trim_end_matches('\0');
            if s.chars().any(char::is_control) {
                return None;
            }
            if tag == 34 { name = s } else { path = s }
        }
        buf = rest;
    }
    Some((name, path))
}

pub(crate) fn dimensions(db: &Connection, main: &Connection) -> Result<()> {
    let mut apps = main.prepare("SELECT id,data FROM applications")?;
    let mut rows = apps.query([])?;
    let mut add = db.prepare("INSERT INTO apps VALUES(?,?,?)")?;
    while let Some(row) = rows.next()? {
        let Some((name, path)) = row.get_ref(1)?.as_blob().ok().and_then(fields) else {
            continue;
        };
        if !name.is_empty() {
            add.execute(params![row.get::<_, i64>(0)?, name, path])?;
        }
    }
    let mut names = main.prepare("SELECT address,hostname FROM hostnames")?;
    let mut rows = names.query([])?;
    let mut add = db.prepare("INSERT OR IGNORE INTO dns VALUES(?,?)")?;
    while let Some(row) = rows.next()? {
        let (Ok(key), Ok(host)) = (row.get_ref(0)?.as_blob(), row.get_ref(1)?.as_blob()) else {
            continue;
        };
        if let Ok(text) = std::str::from_utf8(host) {
            let text = text.trim_end_matches('\0');
            if !text.is_empty() && text.len() <= 253 && !text.chars().any(char::is_control) {
                add.execute(params![key, text])?;
            }
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn wire_formats() {
        assert_eq!(
            address(&[8, 1, 16, 255, 128, 128, 8]).as_deref(),
            Some("127.0.0.1")
        );
        let mut v = vec![8, 2, 26, 16];
        v.extend(Ipv6Addr::LOCALHOST.octets());
        assert_eq!(address(&v).as_deref(), Some("::1"));
        assert_eq!(address(&[8, 1, 16, 255]), None);
        assert_eq!(
            fields(b"\x08\x03\x22\x05a.exe\x32\x08C:\\a.exe"),
            Some(("a.exe", "C:\\a.exe"))
        );
        assert!(fields(&[34, 255]).is_none());
        assert!(fields(&[34, 1, 255]).is_none());
    }
}
