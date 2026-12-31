use std::fmt::Display;

pub const MONTH_FORMAT: &str = "%Y 年 %m 月";
pub const MONDAY: &str = "一";
pub const TUESDAY: &str = "二";
pub const WEDNESDAY: &str = "三";
pub const THURSDAY: &str = "四";
pub const FRIDAY: &str = "五";
pub const SATURDAY: &str = "六";
pub const SUNDAY: &str = "日";
pub const CUSTOM_RANGE: &str = "自定义范围";
pub const FOLLOW_LATEST: &str = "跟随最新记录";
pub const FIXED_END: &str = "固定结束时间";
pub const END_HINT: &str = "切换结束时间：固定时刻或持续跟随最新记录，起点不变";
pub const PREVIOUS_YEAR: &str = "上一年";
pub const PREVIOUS_MONTH: &str = "上个月";
pub const NEXT_MONTH: &str = "下个月";
pub const NEXT_YEAR: &str = "下一年";
pub const BACK_TO_CHART: &str = "返回图表";
pub const LAST_5_MINUTES: &str = "最近 5 分钟";
pub const LAST_HOUR: &str = "最近 1 小时";
pub const LAST_DAY: &str = "最近 1 天";
pub const LAST_WEEK: &str = "最近 7 天";
pub const LAST_30_DAYS: &str = "最近 30 天";
pub const ALL_RECORDS: &str = "全部记录";
pub const TODAY: &str = "今天";
pub const YESTERDAY: &str = "昨天";
pub const FROM: &str = "从";
pub const TO: &str = "至";
pub const LATEST: &str = "最新记录";
pub const FOLLOW_HINT: &str = "应用后固定起点，终点跟随本机记录。跨度超过 6 小时后每分钟更新。";
pub const CHOOSE_END: &str = "请选择结束日期，或直接应用单日范围。";
pub const DAY_HINT: &str = "单击两天选择区间，双击查看整天。日期下方的色条表示有记录的时长。";
pub const LOCAL_TIME_HINT: &str = "使用本地时间。只输入日期会包含整天；填写时刻时不含结束时刻。";
pub const APPLY: &str = "应用";

pub fn unknown_coverage(day: impl Display) -> String {
    format!("{day} · 覆盖信息暂不可用")
}

pub fn partial_coverage(day: impl Display, span: impl Display) -> String {
    format!("{day} · 至少记录 {span}（跨日粗桶无法细分）")
}

pub fn covered(day: impl Display, span: impl Display) -> String {
    format!("{day} · 有记录 {span}")
}

pub fn uncovered(day: impl Display) -> String {
    format!("{day} · 无记录")
}
