use std::fmt::Display;

pub const SHORT_DATE: &str = "%d日 %H:%M";
pub const OUT_OF_RANGE: &str = "日期超出范围";
pub const INVALID: &str = "日期无效";
pub const INVALID_FORMAT: &str = "请输入日期或日期和时间，例如 2026-01-02 15:30";
pub const AMBIGUOUS: &str = "当地时间不存在或重复，请用附带时区偏移的 ISO 时间";
pub const REVERSED: &str = "起点应早于终点";
pub const OUTSIDE_HISTORY: &str = "这段时间没有备份记录";

pub fn seconds(seconds: impl Display) -> String {
    format!("{seconds} 秒")
}

pub fn minutes(minutes: impl Display, seconds: impl Display) -> String {
    format!("{minutes} 分 {seconds} 秒")
}

pub fn hours(hours: impl Display, minutes: impl Display) -> String {
    format!("{hours} 小时 {minutes} 分")
}

pub fn days(days: impl Display, hours: impl Display) -> String {
    format!("{days} 天 {hours} 小时")
}
