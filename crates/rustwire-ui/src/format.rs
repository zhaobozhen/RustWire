use anyhow::{Context, Result, ensure};
use chrono::{DateTime, Local, NaiveDate, NaiveDateTime, TimeZone};

pub fn time(t: i64, pattern: &str) -> String {
    Local
        .timestamp_opt(t, 0)
        .single()
        .map(|v| v.format(pattern).to_string())
        .unwrap_or_else(|| "无记录".into())
}

pub fn stamp(t: i64) -> String {
    time(t, "%Y-%m-%d %H:%M:%S")
}
pub fn date(t: i64) -> String {
    time(t, "%Y-%m-%d")
}

pub fn clock_label(t: i64, duration: i64) -> String {
    time(
        t,
        if duration < 3600 {
            "%H:%M:%S"
        } else if duration < 86400 {
            "%H:%M"
        } else if duration == 86400 {
            "%d日 %H:%M"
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
        0..60 => format!("{t} 秒"),
        60..3600 => format!("{} 分 {} 秒", t / 60, t % 60),
        3600..86400 => format!("{} 小时 {} 分", t / 3600, t % 3600 / 60),
        _ => format!("{} 天 {} 小时", t / 86400, t % 86400 / 3600),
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
    let raw = if let Ok(d) = NaiveDate::parse_from_str(v, "%Y-%m-%d") {
        let day = if end {
            d.succ_opt().context("日期超出范围")?
        } else {
            d
        };
        day.and_hms_opt(0, 0, 0).context("日期无效")?
    } else {
        NaiveDateTime::parse_from_str(v, "%Y-%m-%d %H:%M:%S")
            .or_else(|_| NaiveDateTime::parse_from_str(v, "%Y-%m-%d %H:%M"))
            .context("请输入日期或日期和时间，例如 2026-01-02 15:30")?
    };
    let dt = Local
        .from_local_datetime(&raw)
        .single()
        .context("当地时间不存在或重复，请用附带时区偏移的 ISO 时间")?;
    Ok(dt.timestamp())
}

pub fn parse_span(start: &str, end: &str, bounds: (i64, i64)) -> Result<(i64, i64)> {
    let a = parse(start, false)?;
    let b = parse(end, true)?;
    ensure!(a < b, "起点应早于终点");
    let (a, b) = (a.max(bounds.0), b.min(bounds.1));
    ensure!(a < b, "这段时间没有备份记录");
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
    fn date_only_includes_local_calendar_day() {
        let (a, b) = parse_span("2025-01-20", "2025-01-20", (0, 4_000_000_000)).unwrap();
        assert_eq!(date(a), "2025-01-20");
        assert_eq!(date(b - 1), "2025-01-20");
        assert_eq!(date(b), "2025-01-21");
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
