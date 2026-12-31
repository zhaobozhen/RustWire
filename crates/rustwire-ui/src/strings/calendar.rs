use std::fmt::Display;

label!(month_format, "%Y 年 %m 月", "%b %Y");
label!(monday, "一", "Mo");
label!(tuesday, "二", "Tu");
label!(wednesday, "三", "We");
label!(thursday, "四", "Th");
label!(friday, "五", "Fr");
label!(saturday, "六", "Sa");
label!(sunday, "日", "Su");
label!(custom_range, "自定义范围", "Custom range");
label!(follow_latest, "跟随最新记录", "Follow latest");
label!(fixed_end, "固定结束时间", "Fixed end");
label!(
    end_hint,
    "切换结束时间：固定时刻或持续跟随最新记录，起点不变",
    "Switch between a fixed end and the latest data. The start stays fixed."
);
label!(previous_year, "上一年", "Previous year");
label!(previous_month, "上个月", "Previous month");
label!(next_month, "下个月", "Next month");
label!(next_year, "下一年", "Next year");
label!(back_to_chart, "返回图表", "Back to chart");
label!(last_5_minutes, "最近 5 分钟", "Last 5 min");
label!(last_hour, "最近 1 小时", "Last hour");
label!(last_day, "最近 1 天", "Last day");
label!(last_week, "最近 7 天", "Last 7 days");
label!(last_30_days, "最近 30 天", "Last 30 days");
label!(all_records, "全部记录", "All history");
label!(today, "今天", "Today");
label!(yesterday, "昨天", "Yesterday");
label!(from, "从", "From");
label!(to, "至", "To");
label!(latest, "最新记录", "Latest");
label!(
    follow_hint,
    "应用后固定起点，终点跟随本机记录。跨度超过 6 小时后每分钟更新。",
    "The start stays fixed. After 6 hours the end updates every minute."
);
label!(
    choose_end,
    "请选择结束日期，或直接应用单日范围。",
    "Select an end date or apply for a single day."
);
label!(
    day_hint,
    "单击两天选择区间，双击查看整天。日期下方的色条表示有记录的时长。",
    "Pick two dates or double-click for one day. Bars show recorded time."
);
label!(
    local_time_hint,
    "使用本地时间。只输入日期会包含整天；填写时刻时不含结束时刻。",
    "Local time. Dates include the full day. A specific end time is excluded."
);
label!(apply, "应用", "Apply");

pub fn unknown_coverage(day: impl Display) -> String {
    if super::english() {
        format!("{day} · Coverage unavailable")
    } else {
        format!("{day} · 覆盖信息暂不可用")
    }
}

pub fn partial_coverage(day: impl Display, span: impl Display) -> String {
    if super::english() {
        format!("{day} · At least {span} recorded (cannot split cross-day intervals)")
    } else {
        format!("{day} · 至少记录 {span}（跨日粗桶无法细分）")
    }
}

pub fn covered(day: impl Display, span: impl Display) -> String {
    if super::english() {
        format!("{day} · {span} recorded")
    } else {
        format!("{day} · 有记录 {span}")
    }
}

pub fn uncovered(day: impl Display) -> String {
    if super::english() {
        format!("{day} · No data")
    } else {
        format!("{day} · 无记录")
    }
}
