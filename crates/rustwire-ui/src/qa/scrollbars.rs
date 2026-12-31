//! Drive the real thumb on synthetic scenes. Do not set the offset in tests.
use super::{Desktop, left};
use gpui::*;

pub(crate) fn drag(w: &mut Window, cx: &mut App, handle: &ScrollHandle) -> String {
    let bounds = handle.bounds();
    let max = f32::from(handle.max_offset().y);
    let height = f32::from(bounds.size.height);
    let travel = height - (height * height / (height + max)).max(28.);
    if max < 1. || travel < 2. {
        return format!("FAIL no scroll range {bounds:?} max={max}\n");
    }
    let from = bounds.top_right() + point(px(-5.), px(10.));
    let to = bounds.bottom_right() - point(px(5.), px(10.));
    let offset = || -f32::from(handle.offset().y);
    w.simulate_mouse_move(from, cx);
    w.dispatch_event(
        PlatformInput::MouseDown(MouseDownEvent {
            position: from,
            button: MouseButton::Left,
            click_count: 1,
            ..Default::default()
        }),
        cx,
    );
    let mut move_to = |position| {
        w.dispatch_event(
            PlatformInput::MouseMove(MouseMoveEvent {
                position,
                pressed_button: Some(MouseButton::Left),
                ..Default::default()
            }),
            cx,
        );
        w.refresh();
        w.draw(cx).clear(cx);
        offset()
    };
    let mid = move_to(from + point(px(0.), px(travel * 0.5)));
    let bottom = move_to(to);
    w.dispatch_event(
        PlatformInput::MouseUp(MouseUpEvent {
            position: to,
            button: MouseButton::Left,
            click_count: 1,
            ..Default::default()
        }),
        cx,
    );
    w.simulate_mouse_move(from, cx);
    w.refresh();
    w.draw(cx).clear(cx);
    let released = offset();
    left(w, cx, to, from, 1);
    w.refresh();
    w.draw(cx).clear(cx);
    let top = offset();
    // The last pixel of the track lies outside the thumb even in a list
    // with very little overflow. A track click must not activate the row.
    let track = bounds.bottom_right() - point(px(5.), px(2.));
    left(w, cx, track, track, 1);
    w.refresh();
    w.draw(cx).clear(cx);
    let jumped = offset();
    left(w, cx, to, from, 1);
    w.refresh();
    w.draw(cx).clear(cx);
    let ok = (0.35..0.65).contains(&(mid / max))
        && (bottom - max).abs() < 2.
        && (released - bottom).abs() < 2.
        && top.abs() < 2.
        && (jumped - max).abs() < 2.
        && offset().abs() < 2.;
    format!(
        "{} thumb drag and release: max={max:.1} mid={mid:.1} bottom={bottom:.1} released={released:.1} top={top:.1} track={jumped:.1} {bounds:?}\n",
        if ok { "PASS" } else { "FAIL" }
    )
}

pub(super) fn exercise(
    cx: &mut AsyncWindowContext,
    entity: &Entity<Desktop>,
    scene: &str,
) -> Option<String> {
    cx.update(|w, app| {
        let s = entity.read(app);
        let handle = match scene {
            "all" | "apps" | "hosts" | "endpoints" => s.scroll.0.borrow().base_handle.clone(),
            "events" => s.alerts.scroll.0.borrow().base_handle.clone(),
            "connections" => s.connections.scroll.0.borrow().base_handle.clone(),
            "conn-detail" => s.connections.detail_scroll.clone(),
            "endpoint-host" => s.detail_scroll.clone(),
            "nics-many" => s.monitor.adapter_scroll.clone(),
            "settings" | "vault" => s.settings_scroll.clone(),
            "rules" => s.alerts.rules_scroll.clone(),
            _ => return None,
        };
        let selection = |s: &Desktop| {
            (
                s.page,
                s.selected,
                s.monitor.chosen,
                s.connections.picked.as_ref().map(|v| v.key.clone()),
                s.alerts.editing,
            )
        };
        let before = selection(s);
        let mut report = drag(w, app, &handle);
        report.push_str(if selection(entity.read(app)) == before {
            "PASS selection and page unchanged\n"
        } else {
            "FAIL drag activated a row\n"
        });
        Some(report)
    })
    .unwrap()
}
