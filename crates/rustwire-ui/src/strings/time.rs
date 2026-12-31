use std::fmt::Display;

label!(short_date, "%d日 %H:%M", "%d %H:%M");
label!(out_of_range, "日期超出范围", "Date out of range");
label!(invalid, "日期无效", "Invalid date");
label!(
    invalid_format,
    "请输入日期或日期和时间，例如 2026-01-02 15:30",
    "Enter a date or date and time, e.g. 2026-01-02 15:30"
);
label!(
    ambiguous,
    "当地时间不存在或重复，请用附带时区偏移的 ISO 时间",
    "Ambiguous or missing local time. Use an ISO time with an offset."
);
label!(reversed, "起点应早于终点", "Start must be before end");
label!(
    outside_history,
    "这段时间没有备份记录",
    "No backup data for this range"
);

pub fn seconds(seconds: impl Display) -> String {
    if super::english() {
        format!("{seconds}s")
    } else {
        format!("{seconds} 秒")
    }
}

pub fn minutes(minutes: impl Display, seconds: impl Display) -> String {
    if super::english() {
        format!("{minutes}m {seconds}s")
    } else {
        format!("{minutes} 分 {seconds} 秒")
    }
}

pub fn hours(hours: impl Display, minutes: impl Display) -> String {
    if super::english() {
        format!("{hours}h {minutes}m")
    } else {
        format!("{hours} 小时 {minutes} 分")
    }
}

pub fn days(days: impl Display, hours: impl Display) -> String {
    if super::english() {
        format!("{days}d {hours}h")
    } else {
        format!("{days} 天 {hours} 小时")
    }
}
