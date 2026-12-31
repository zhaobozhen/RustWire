//! Coverage-aware date picker. A generic calendar cannot distinguish an idle day
//! from a day outside the history, or display the amount of observed time.
use crate::strings::{calendar as text, common};
use crate::{format::*, skin::*, state::Desktop};
use chrono::{Datelike, Local, NaiveDate, TimeZone};
use gpui::{prelude::*, *};
use gpui_component::{Sizable, input::Input};
use gpui_kit_assets::IconName as I;
use rustwire_core::CoverageRun;
use std::collections::{BTreeMap, BTreeSet};

#[derive(Default)]
pub struct DayCoverage {
    seconds: BTreeMap<NaiveDate, i64>,
    uncertain: BTreeSet<NaiveDate>,
}

#[derive(Default)]
pub struct Calendar {
    scroll: ScrollHandle,
    pub coverage: Option<DayCoverage>,
    pub month: i32,
    pub through_latest: bool,
    anchor: Option<NaiveDate>,
    selected: Option<(NaiveDate, NaiveDate)>,
}
fn local_day(t: i64) -> NaiveDate {
    Local
        .timestamp_opt(t, 0)
        .single()
        .map(|d| d.date_naive())
        .unwrap_or(NaiveDate::MIN)
}
fn month(d: NaiveDate) -> i32 {
    d.year() * 12 + d.month0() as i32
}
fn first_day(m: i32) -> NaiveDate {
    NaiveDate::from_ymd_opt(m.div_euclid(12), m.rem_euclid(12) as u32 + 1, 1)
        .expect("bounded calendar month")
}
fn months_shown(width: f32) -> i32 {
    if width > 1140. {
        3
    } else if width > 820. {
        2
    } else {
        1
    }
}

// Binary search the next local date boundary. It may not be midnight and
// a civil day may last 23 or 25 hours.
fn split_days(intervals: &[CoverageRun], date_at: impl Fn(i64) -> NaiveDate) -> DayCoverage {
    let mut coverage = DayCoverage::default();
    for &(mut a, z, seconds) in intervals {
        let missing = z - a - seconds;
        let crosses_day = missing > 0 && date_at(a) != date_at(z - 1);
        while a < z {
            let day = date_at(a);
            let mut end = z;
            if date_at(z - 1) != day {
                let mut lo = a + 1;
                while lo < end {
                    let mid = lo + (end - lo) / 2;
                    if date_at(mid) == day {
                        lo = mid + 1;
                    } else {
                        end = mid;
                    }
                }
                end = lo;
            }
            // If a partial archived bucket straddles the local date
            // boundary, the exact split is gone. Show only guaranteed
            // seconds per day, never distribute missing time uniformly.
            if crosses_day {
                coverage.uncertain.insert(day);
            }
            *coverage.seconds.entry(day).or_insert(0) += (end - a - missing).max(0);
            a = end;
        }
    }
    coverage
}

fn day_duration(day: NaiveDate) -> i64 {
    let midnight = |date: NaiveDate| {
        Local
            .from_local_datetime(&date.and_hms_opt(0, 0, 0)?)
            .earliest()
            .map(|dt| dt.timestamp())
    };
    let interval = midnight(day).zip(day.succ_opt().and_then(midnight));
    interval
        .map(|(a, z)| z - a)
        .filter(|n| *n > 0)
        .unwrap_or(86400)
}

impl DayCoverage {
    pub fn from_runs(runs: &[CoverageRun]) -> Option<Self> {
        if !runs
            .iter()
            .all(|&(a, z, n)| a >= 0 && a < z && z <= 253402300800 && n > 0 && n <= z - a)
            || !runs.windows(2).all(|pair| pair[0].1 <= pair[1].0)
        {
            return None;
        }
        Some(split_days(runs, local_day))
    }
}

impl Calendar {
    pub fn open(&mut self, span: (i64, i64)) {
        self.scroll.set_offset(Point::default());
        let from = local_day(span.0);
        let to = local_day(span.1 - 1);
        self.selected = Some((from, to));
        self.anchor = None;
        self.month = month(to);
    }
}

impl Desktop {
    fn choose_day(&mut self, d: NaiveDate, double: bool, w: &mut Window, cx: &mut Context<Self>) {
        let (a, z) = if double {
            self.calendar.anchor = None;
            (d, d)
        } else if let Some(first) = self.calendar.anchor.take() {
            (first.min(d), first.max(d))
        } else {
            self.calendar.anchor = Some(d);
            (d, d)
        };
        self.calendar.selected = Some((a, z));
        self.from
            .update(cx, |v, cx| v.set_value(a.to_string(), w, cx));
        self.to
            .update(cx, |v, cx| v.set_value(z.to_string(), w, cx));
        self.date_error.clear();
        if double {
            self.calendar.through_latest = false;
            self.apply_custom(w, cx)
        }
        cx.notify()
    }
    fn month_view(
        &self,
        p: Skin,
        first: NaiveDate,
        lo: NaiveDate,
        hi: NaiveDate,
        compact: bool,
        cx: &mut Context<Self>,
    ) -> Div {
        let offset = first.weekday().num_days_from_monday() as i64;
        let height = if compact { 28. } else { 37. };
        let mut grid = col().flex_1().gap(px(2.)).min_w_0();
        grid = grid.child(
            div()
                .font_weight(FontWeight::SEMIBOLD)
                .text_center()
                .h(px(24.))
                .child(first.format(text::month_format()).to_string()),
        );
        let mut week = row().h(px(20.));
        for c in [
            text::monday(),
            text::tuesday(),
            text::wednesday(),
            text::thursday(),
            text::friday(),
            text::saturday(),
            text::sunday(),
        ] {
            week = week.child(label(c, p.muted).text_center().flex_1())
        }
        grid = grid.child(week);
        for y in 0..6 {
            let mut week = row().gap(px(2.)).h(px(height));
            for x in 0..7 {
                let day = first + chrono::Duration::days(7 * y + x - offset);
                let enabled = day >= lo && day <= hi;
                let selected = self
                    .calendar
                    .selected
                    .is_some_and(|(a, b)| day >= a && day <= b);
                let edge = self
                    .calendar
                    .selected
                    .is_some_and(|(a, b)| day == a || day == b);
                let info = self.calendar.coverage.as_ref();
                let seconds = info
                    .and_then(|c| c.seconds.get(&day).copied())
                    .unwrap_or_default();
                let uncertain = info.is_some_and(|c| c.uncertain.contains(&day));
                let fraction = if seconds > 0 {
                    (seconds as f32 / day_duration(day) as f32).min(1.)
                } else {
                    0.
                };
                let day_id = day.num_days_from_ce() as usize;
                if day.month() != first.month() {
                    week = week.child(fill_space());
                    continue;
                }
                let mut cell = col()
                    .continuous(5.)
                    .when(enabled, |s| {
                        s.hover_fill(if edge { p.accent } else { p.hover })
                    })
                    .id(("day", day_id))
                    .flex_1()
                    .min_w_0()
                    .h_full()
                    .items_center()
                    .justify_center()
                    .text_color(if !enabled {
                        p.disabled_text
                    } else if edge {
                        p.on_accent
                    } else if seconds > 0 {
                        p.fg
                    } else {
                        p.muted
                    })
                    .when(selected, |s| s.bg(if edge { p.accent } else { p.soft }))
                    .child(day.day().to_string());
                if enabled {
                    let tip = if info.is_none() {
                        text::unknown_coverage(day)
                    } else if uncertain {
                        text::partial_coverage(day, duration(seconds))
                    } else if seconds > 0 {
                        text::covered(day, duration(seconds))
                    } else {
                        text::uncovered(day)
                    };
                    cell = cell
                        .aria_label(tip.clone())
                        .cursor_pointer()
                        .tooltip(move |w, cx| LabelTip::new(tip.clone()).build(w, cx))
                        .on_click(cx.listener(move |s, e: &ClickEvent, w, cx| {
                            s.choose_day(day, e.click_count() > 1, w, cx)
                        }));
                    if seconds > 0 || uncertain {
                        cell = cell.child(
                            track(
                                p.stroke,
                                [(
                                    fraction.max(0.075),
                                    if edge {
                                        p.on_accent
                                    } else if uncertain {
                                        p.warning
                                    } else {
                                        p.teal
                                    },
                                )],
                            )
                            .h(px(3.))
                            .w(relative(0.65)),
                        )
                    } else {
                        cell = cell.child(div().h(px(3.)))
                    }
                }
                week = week.child(cell);
            }
            grid = grid.child(week)
        }
        grid
    }

    pub fn calendar_page(
        &self,
        p: Skin,
        width: f32,
        height: f32,
        cx: &mut Context<Self>,
    ) -> impl IntoElement {
        let bounds = self
            .library
            .extent(self.current.as_ref().expect("active history"));
        let lo = local_day(bounds.0);
        let hi = local_day(bounds.1 - 1);
        let count = months_shown(width).min(month(hi) - month(lo) + 1);
        let last = self.calendar.month.clamp(month(lo) + count - 1, month(hi));
        let compact = height < 620.;
        let mut tools = row()
            .gap(px(6.))
            .h(px(35.))
            .flex_shrink_0()
            .child(icon(I::CalendarDays, 17.).text_color(p.accent))
            .child(
                div()
                    .font_weight(FontWeight::SEMIBOLD)
                    .child(text::custom_range()),
            )
            .when(width > 780., |s| {
                s.child(label(common::range(lo, hi), p.muted))
            })
            .child(fill_space())
            .when(self.is_native(), |s| {
                let on = self.calendar.through_latest;
                s.child(
                    p.button("through-latest", on)
                        .h(px(27.))
                        .child(icon(I::Activity, 14.))
                        .child(if on {
                            text::follow_latest()
                        } else {
                            text::fixed_end()
                        })
                        .tooltip(|w, cx| LabelTip::new(text::end_hint()).build(w, cx))
                        .on_click(cx.listener(move |s, _, w, cx| {
                            s.calendar.through_latest = !on;
                            s.date_error.clear();
                            s.from.update(cx, |v, cx| v.focus(w, cx));
                            cx.notify();
                        })),
                )
            });
        for (i, (delta, name, tip)) in [
            (-12, I::ChevronsLeft, text::previous_year()),
            (-1, I::ChevronLeft, text::previous_month()),
            (1, I::ChevronRight, text::next_month()),
            (12, I::ChevronsRight, text::next_year()),
        ]
        .into_iter()
        .enumerate()
        {
            let next = (last + delta).clamp(month(lo) + count - 1, month(hi));
            tools = tools.child(
                p.glyph(("month", i), name, tip, false)
                    .when(next == last, |s| {
                        s.opacity(DISABLED_OPACITY).cursor_default().tab_stop(false)
                    })
                    .when(next != last, |s| {
                        s.on_click(cx.listener(move |s, _, _, cx| {
                            s.calendar.month = next;
                            cx.notify()
                        }))
                    }),
            )
        }
        tools = tools.child(
            p.glyph("close-picker", I::X, text::back_to_chart(), false)
                .on_click(cx.listener(|s, _, w, cx| s.back(w, cx))),
        );
        let mut grid = row()
            .items_start()
            .gap(px(if width > 900. { 24. } else { 10. }));
        let mut quick = col().w(px(106.)).gap(px(3.)).flex_shrink_0();
        for (i, (duration, title)) in [
            (300, text::last_5_minutes()),
            (3600, text::last_hour()),
            (86400, text::last_day()),
            (7 * 86400, text::last_week()),
            (30 * 86400, text::last_30_days()),
            (0, text::all_records()),
        ]
        .into_iter()
        .enumerate()
        {
            quick = quick.child(
                p.button(("quick", i), self.preset == duration)
                    .justify_start()
                    .when(compact, |s| s.h(px(24.)))
                    .child(title)
                    .on_click(cx.listener(move |s, _, w, cx| {
                        s.focus.focus(w, cx);
                        s.preset(duration, cx)
                    })),
            )
        }
        let today = Local::now().date_naive();
        for (i, title) in [text::today(), text::yesterday()].into_iter().enumerate() {
            let day = today - chrono::Duration::days(i as i64);
            let available = (lo..=hi).contains(&day);
            quick = quick.child(
                p.button(("civil-day", i), false)
                    .when(compact, |s| s.h(px(24.)))
                    .justify_start()
                    .child(title)
                    .when(!available, |s| {
                        s.opacity(DISABLED_OPACITY).cursor_default().tab_stop(false)
                    })
                    .when(available, |s| {
                        s.on_click(cx.listener(move |s, _, w, cx| s.choose_day(day, true, w, cx)))
                    }),
            );
        }
        grid = grid.child(quick);
        for m in last - count + 1..=last {
            grid = grid.child(self.month_view(p, first_day(m), lo, hi, compact, cx));
        }
        let fields = row()
            .gap(px(7.))
            .h(px(37.))
            .flex_shrink_0()
            .child(label(text::from(), p.muted))
            .child(
                p.field(&self.from, Input::new(&self.from).small(), cx)
                    .w(px(176.)),
            )
            .child(label(text::to(), p.muted))
            .child(
                div()
                    .w(px(176.))
                    .when(self.calendar.through_latest, |s| {
                        s.child(label(text::latest(), p.accent).pl(px(9.)))
                    })
                    .when(!self.calendar.through_latest, |s| {
                        s.child(p.field(&self.to, Input::new(&self.to).small(), cx))
                    }),
            )
            .child(
                p.primary("confirm-time")
                    .child(text::apply())
                    .on_click(cx.listener(|s, _, w, cx| s.apply_custom(w, cx))),
            )
            .child(
                p.button("cancel-time", false)
                    .child(common::cancel())
                    .on_click(cx.listener(|s, _, w, cx| s.back(w, cx))),
            );
        let caption = if self.date_error.is_empty() {
            if self.calendar.through_latest {
                text::follow_hint()
            } else if self.calendar.anchor.is_some() {
                text::choose_end()
            } else {
                text::day_hint()
            }
        } else {
            &self.date_error
        };
        p.scroll_column(
            &self.calendar.scroll,
            col()
                .id("date-picker")
                .pt(px(6.))
                .child(self.picker_content(p, compact, tools, fields, grid, caption)),
        )
        .flex_1()
    }

    fn picker_content(
        &self,
        p: Skin,
        compact: bool,
        tools: Div,
        fields: Div,
        grid: Div,
        caption: &str,
    ) -> ContinuousBox {
        p.panel()
            .flex()
            .flex_col()
            .flex_shrink_0()
            .px(px(14.))
            .py(px(if compact { 5. } else { 14. }))
            .gap(px(if compact { 4. } else { 12. }))
            .child(tools)
            .child(fields)
            .child(
                div()
                    .text_size(px(12.))
                    .text_color(if self.date_error.is_empty() {
                        p.muted
                    } else {
                        p.warning
                    })
                    .child(caption.to_owned()),
            )
            .child(p.line())
            .child(grid)
            .when(!compact, |s| {
                s.child(p.line())
                    .child(label(text::local_time_hint(), p.muted))
            })
    }
}

#[cfg(test)]
mod tests {
    use super::{first_day, month, split_days};
    #[test]
    fn local_days_preserve_gaps() {
        let a = first_day(2026 * 12 + 11);
        let b = a.succ_opt().unwrap();
        assert_eq!(month(a), 2026 * 12 + 11);
        let m = split_days(&[(0, 320, 320), (400, 800, 400)], |t| {
            if t < 500 { a } else { b }
        });
        assert_eq!((m.seconds[&a], m.seconds[&b]), (420, 300));
        assert!(m.uncertain.is_empty());
        let m = split_days(
            &[(0, 450, 9), (450, 600, 120)],
            |t| if t < 500 { a } else { b },
        );
        assert_eq!((m.seconds[&a], m.seconds[&b]), (29, 70));
        assert_eq!(m.uncertain.len(), 2);
    }

    #[test]
    fn invalid_or_overlapping_coverage_is_never_shown() {
        use super::DayCoverage;
        assert!(DayCoverage::from_runs(&[(10, 11, 2)]).is_none());
        assert!(DayCoverage::from_runs(&[(10, 20, 5), (19, 21, 1)]).is_none());
        let valid = DayCoverage::from_runs(&[(0, 600, 2), (600, 1200, 3)]).unwrap();
        assert_eq!(valid.seconds.values().sum::<i64>(), 5);
    }
}
