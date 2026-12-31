use crate::strings::{common, time as text};
use anyhow::{Context, Result, ensure};
use chrono::{DateTime, Local, NaiveDate, NaiveDateTime, TimeZone};
#[cfg(windows)]
use chrono::{Datelike, Timelike};

pub fn time(t: i64, pattern: &str) -> String {
    Local
        .timestamp_opt(t, 0)
        .single()
        .map(|v| v.format(pattern).to_string())
        .unwrap_or_else(|| common::no_records().into())
}

// Use system regional settings for display, not for editable values,
// protocol timestamps, filenames or CSV fields.
#[cfg(windows)]
fn regional(t: i64, date: bool) -> Option<String> {
    use std::ptr::null;
    use windows_sys::Win32::{
        Foundation::SYSTEMTIME,
        Globalization::{DATE_SHORTDATE, GetDateFormatEx, GetTimeFormatEx},
    };
    let dt = Local.timestamp_opt(t, 0).single()?;
    let value = SYSTEMTIME {
        wYear: dt.year().try_into().ok()?,
        wMonth: dt.month() as u16,
        wDay: dt.day() as u16,
        wHour: dt.hour() as u16,
        wMinute: dt.minute() as u16,
        wSecond: dt.second() as u16,
        ..Default::default()
    };
    let mut buf = [0u16; 128];
    // SAFETY: null selects the current user's locale and default format.
    let len = unsafe {
        if date {
            GetDateFormatEx(
                null(),
                DATE_SHORTDATE,
                &value,
                null(),
                buf.as_mut_ptr(),
                buf.len() as i32,
                null(),
            )
        } else {
            GetTimeFormatEx(
                null(),
                0,
                &value,
                null(),
                buf.as_mut_ptr(),
                buf.len() as i32,
            )
        }
    };
    if len <= 1 {
        return None;
    }
    String::from_utf16(&buf[..len as usize - 1]).ok()
}

#[cfg(target_os = "macos")]
fn regional(t: i64, date: bool) -> Option<String> {
    use objc2_foundation::{NSDate, NSDateFormatter, NSDateFormatterStyle};
    // Foundation formatter is created, used and released on the calling thread.
    let formatter = NSDateFormatter::new();
    formatter.setDateStyle(if date {
        NSDateFormatterStyle::ShortStyle
    } else {
        NSDateFormatterStyle::NoStyle
    });
    formatter.setTimeStyle(if date {
        NSDateFormatterStyle::NoStyle
    } else {
        NSDateFormatterStyle::MediumStyle
    });
    let value = NSDate::dateWithTimeIntervalSince1970(t as f64);
    Some(formatter.stringFromDate(&value).to_string())
}

#[cfg(not(any(windows, target_os = "macos")))]
fn regional(_t: i64, _date: bool) -> Option<String> {
    None
}

fn ambiguous(dt: &DateTime<Local>) -> bool {
    matches!(
        Local.from_local_datetime(&dt.naive_local()),
        chrono::LocalResult::Ambiguous(..)
    )
}

pub fn input_stamp(t: i64) -> String {
    if let Some(dt) = Local.timestamp_opt(t, 0).single()
        && ambiguous(&dt)
    {
        return dt.to_rfc3339_opts(chrono::SecondsFormat::Secs, false);
    }
    time(t, "%Y-%m-%d %H:%M:%S")
}
pub fn wall_clock(t: i64) -> String {
    let clock = regional(t, false).unwrap_or_else(|| time(t, "%H:%M:%S"));
    if let Some(dt) = Local.timestamp_opt(t, 0).single()
        && ambiguous(&dt)
    {
        return format!("{clock} {}", dt.format("%:z"));
    }
    clock
}
pub fn stamp(t: i64) -> String {
    format!("{} {}", date(t), wall_clock(t))
}
pub fn iso_date(t: i64) -> String {
    time(t, "%Y-%m-%d")
}
pub fn date(t: i64) -> String {
    regional(t, true).unwrap_or_else(|| iso_date(t))
}

pub fn clock_label(t: i64, duration: i64) -> String {
    time(
        t,
        if duration < 3600 {
            "%H:%M:%S"
        } else if duration < 86400 {
            "%H:%M"
        } else if duration == 86400 {
            text::short_date()
        } else if duration < 86400 * 4 {
            "%m-%d %H:%M"
        } else if duration < 86400 * 365 {
            "%m-%d"
        } else {
            "%Y-%m"
        },
    )
}

pub fn amount(bytes: f64) -> String {
    let mut v = bytes;
    let mut unit = "B";
    for next in ["KB", "MB", "GB", "TB", "PB", "EB"] {
        if v < 1000. {
            break;
        }
        v /= 1000.;
        unit = next;
    }
    let digits = if unit == "B" || v >= 100. {
        0
    } else if v >= 10. {
        1
    } else {
        2
    };
    format!("{v:.digits$} {unit}")
}

pub fn rate(value: f64) -> String {
    if value > 0. && value < 1. {
        return "< 1 B/s".to_string();
    }
    format!("{}/s", amount(value))
}
pub fn size_label(v: i64) -> String {
    amount(v as f64)
}
pub fn duration(t: i64) -> String {
    match t {
        0..60 => text::seconds(t),
        60..3600 => text::minutes(t / 60, t % 60),
        3600..86400 => text::hours(t / 3600, t % 3600 / 60),
        _ => text::days(t / 86400, t % 86400 / 3600),
    }
}

pub fn count(n: i64) -> String {
    let digits = n.to_string();
    let mut out = String::new();
    for (i, c) in digits.chars().enumerate() {
        if i > 0 && (digits.len() - i).is_multiple_of(3) {
            out.push(',')
        }
        out.push(c)
    }
    out
}

fn parse(t: &str, end: bool) -> Result<i64> {
    let v = t.trim();
    if let Ok(d) = DateTime::parse_from_rfc3339(v) {
        return Ok(d.timestamp());
    }
    let normal = v.replace('/', "-");
    let v = normal.as_str();
    let raw = if let Ok(d) = NaiveDate::parse_from_str(v, "%Y-%m-%d") {
        let day = if end {
            d.succ_opt().context(text::out_of_range())?
        } else {
            d
        };
        day.and_hms_opt(0, 0, 0).context(text::invalid())?
    } else {
        NaiveDateTime::parse_from_str(v, "%Y-%m-%d %H:%M:%S")
            .or_else(|_| NaiveDateTime::parse_from_str(v, "%Y-%m-%d %H:%M"))
            .context(text::invalid_format())?
    };
    let dt = Local
        .from_local_datetime(&raw)
        .single()
        .context(text::ambiguous())?;
    Ok(dt.timestamp())
}

pub fn parse_span(start: &str, end: &str, bounds: (i64, i64)) -> Result<(i64, i64)> {
    let a = parse(start, false)?;
    let b = parse(end, true)?;
    ensure!(a < b, text::reversed());
    let (a, b) = (a.max(bounds.0), b.min(bounds.1));
    ensure!(a < b, text::outside_history());
    Ok((a, b))
}

pub fn fit(start: i64, span: i64, bounds: (i64, i64)) -> (i64, i64) {
    let span = span.clamp(1, (bounds.1 - bounds.0).max(1));
    let a = start.clamp(bounds.0, bounds.1 - span);
    (a, a + span)
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn regional_display_never_leaks_into_files_or_editable_times() {
        let seconds = 1_704_067_295;
        let local_date = regional(seconds, true).unwrap();
        let local_clock = regional(seconds, false).unwrap();
        let label = stamp(seconds);
        assert!(label.contains(&local_date) && label.contains(&local_clock));
        assert_eq!(parse(&input_stamp(seconds), false).unwrap(), seconds);
        let file_date = iso_date(seconds);
        assert_eq!(file_date.len(), 10);
        assert!(file_date.bytes().all(|b| b.is_ascii_digit() || b == b'-'));
        eprintln!(
            "System default: {label}, editable: {}",
            input_stamp(seconds)
        );
    }
    #[test]
    fn accepts_year_first_slashes_without_changing_day_semantics() {
        let bounds = (0, 4_000_000_000);
        let reference = parse_span("2026-04-05 00:15", "2026-04-05", bounds).unwrap();
        assert_eq!(
            parse_span("2026/4/5 00:15", "2026/4/5", bounds).unwrap(),
            reference
        );
        assert!(parse_span("2026/2/30", "2026/4/1", bounds).is_err());
    }

    #[test]
    fn date_only_includes_local_calendar_day() {
        let (a, b) = parse_span("2025-01-20", "2025-01-20", (0, 4_000_000_000)).unwrap();
        assert_eq!(iso_date(a), "2025-01-20");
        assert_eq!(iso_date(b - 1), "2025-01-20");
        assert_eq!(iso_date(b), "2025-01-21");
    }
    #[test]
    fn dst_days_and_clip() {
        let parse = |a, b| parse_span(a, b, (0, 4_000_000_000)).unwrap();
        let (a, b) = parse("2026-03-08T00:00:00-05:00", "2026-03-09T00:00:00-04:00");
        assert_eq!(b - a, 23 * 3600);
        let (a, b) = parse("2026-11-01T00:00:00-04:00", "2026-11-02T00:00:00-05:00");
        assert_eq!(b - a, 25 * 3600);
        assert_eq!(fit(-1, 50, (2, 92)), (2, 52));
        assert_eq!(fit(50, 500, (2, 92)), (2, 92));
    }
}
