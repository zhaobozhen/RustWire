//! A brief soft-focus reveal confined to the two traffic readouts. The
//! number is always the latest formatted value; no interpolated byte counts.
use gpui::{prelude::*, *};
use std::time::{Duration, Instant};

const STEP_MS: f32 = 10.;
const REVEAL_MS: f32 = 135.;
const MAX_GLYPHS: usize = 6;
const MIN_INTERVAL: Duration = Duration::from_millis(185);

#[derive(Clone, Copy, Default, Debug)]
struct Change {
    mask: u16,
    count: u8,
}

impl Change {
    fn between(old: &str, new: &str) -> Self {
        let (Some((a, old_unit)), Some((b, new_unit))) = (old.split_once(' '), new.split_once(' '))
        else {
            return Self::default();
        };
        // The size formatter emits ASCII. A missing value or inequality is
        // more useful immediately, without even a single blurred frame.
        if !a.starts_with(|c: char| c.is_ascii_digit())
            || !b.starts_with(|c: char| c.is_ascii_digit())
            || b.len() > u16::BITS as usize
        {
            return Self::default();
        }
        let reshape = old_unit != new_unit || a.len() != b.len() || a.find('.') != b.find('.');
        let mut change = Self::default();
        for (index, byte) in b.bytes().enumerate() {
            if (byte.is_ascii_digit() || byte == b'.') && (reshape || a.as_bytes()[index] != byte) {
                change.mask |= 1 << index;
                change.count += 1;
            }
        }
        if change.count as usize > MAX_GLYPHS {
            return Self::default();
        }
        change
    }

    fn duration(self) -> Duration {
        Duration::from_millis(
            (REVEAL_MS + f32::from(self.count.saturating_sub(1)) * STEP_MS) as u64,
        )
    }

    fn blur(self, index: usize, elapsed_ms: f32) -> f32 {
        if index >= u16::BITS as usize || self.mask & (1 << index) == 0 {
            return 0.;
        }
        let earlier = (self.mask & ((1u16 << index) - 1)).count_ones();
        let t = ((elapsed_ms - earlier as f32 * STEP_MS) / REVEAL_MS).clamp(0., 1.);
        // Smooth start and finish, with a faster settle in the second half.
        (1. - t).powi(3) * (1. + 3. * t)
    }
}

#[derive(Default)]
pub struct Readout {
    value: SharedString,
    updated: Option<Instant>,
    change: Change,
    revision: usize,
    #[cfg(feature = "ui-qa")]
    pub sample_time: Option<Instant>,
}

impl Readout {
    #[cfg(feature = "ui-qa")]
    pub fn changing(&self) -> bool {
        self.change.count > 0
    }

    fn update(&mut self, value: String, now: Instant, enabled: bool) {
        if self.value.as_ref() != value {
            let spaced = self
                .updated
                .is_some_and(|last| now.saturating_duration_since(last) >= MIN_INTERVAL);
            self.change = if enabled && spaced {
                Change::between(&self.value, &value)
            } else {
                Change::default()
            };
            self.revision = self.revision.wrapping_add(1);
            self.value = value.into();
            self.updated = Some(now);
        } else if self.change.count != 0
            && (!enabled
                || self.updated.is_some_and(|start| {
                    now.saturating_duration_since(start) >= self.change.duration()
                }))
        {
            self.change = Change::default();
        }
    }

    pub fn element(&mut self, value: String, enabled: bool) -> AnyElement {
        #[cfg(feature = "ui-qa")]
        let now = self.sample_time.unwrap_or_else(Instant::now);
        #[cfg(not(feature = "ui-qa"))]
        let now = Instant::now();
        self.update(value, now, enabled);
        let number = div()
            .w(px(84.))
            .h(px(19.))
            .flex_shrink_0()
            .text_right()
            .whitespace_nowrap()
            .text_size(px(14.))
            .font_weight(FontWeight::SEMIBOLD);
        if self.change.count == 0 {
            return number.child(self.value.clone()).into_any_element();
        }
        let change = self.change;
        let text = self.value.clone();
        let duration = change.duration();
        #[cfg(feature = "ui-qa")]
        let phase = self.sample_time.zip(self.updated).map(|(now, start)| {
            now.saturating_duration_since(start).as_secs_f32() / duration.as_secs_f32()
        });
        number
            .with_animation(
                ("readout", self.revision),
                Animation::new(duration).with_max_fps(60.),
                move |element, t| {
                    #[cfg(feature = "ui-qa")]
                    let t = phase.unwrap_or(t);
                    if t >= 1. {
                        return element.child(text.clone());
                    }
                    let elapsed = t * duration.as_secs_f32() * 1000.;
                    let text = text.clone();
                    element.child(
                        canvas(
                            |_, _, _| (),
                            move |bounds, _, window, _| draw(window, bounds, text, change, elapsed),
                        )
                        .size_full(),
                    )
                },
            )
            .into_any_element()
    }
}

// Nine weighted taps on GPUI's glyph atlas. This reuses the already shaped
// glyphs and never reads back a window, allocates an image or blurs its parent.
const TAPS: [(f32, f32, f32); 9] = [
    (-1., -1., 1.),
    (1., -1., 1.),
    (-1., 1., 1.),
    (1., 1., 1.),
    (-1., 0., 2.),
    (1., 0., 2.),
    (0., -1., 2.),
    (0., 1., 2.),
    (0., 0., 4.),
];

fn draw(
    window: &mut Window,
    bounds: Bounds<Pixels>,
    text: SharedString,
    change: Change,
    elapsed_ms: f32,
) {
    let style = window.text_style();
    let run = style.to_run(text.len());
    let font_size = style.font_size.to_pixels(window.rem_size());
    let line = window
        .text_system()
        .shape_line(text, font_size, &[run], None);
    let at = point(
        bounds.right() - line.width(),
        bounds.top() + (bounds.size.height + line.ascent - line.descent) * 0.5,
    );
    window.with_content_mask(
        Some(ContentMask {
            bounds: bounds.dilate(px(2.)),
        }),
        |window| {
            for run in &line.runs {
                for glyph in run.glyphs.iter() {
                    let origin = at + glyph.position;
                    let blur = change.blur(glyph.index, elapsed_ms);
                    let mut paint = |position, ink| {
                        let _ = window.paint_glyph(
                            position,
                            run.font_id,
                            glyph.id,
                            line.font_size,
                            ink,
                        );
                    };
                    if blur < 0.04 {
                        paint(origin, style.color);
                        continue;
                    }
                    let offset = point(px(0.), px(-3. * blur));
                    let radius = 1.55 * blur;
                    // Move the kernel's weight to the center as focus returns.
                    for (x, y, weight) in TAPS {
                        let alpha = if weight == 4. {
                            1. - 0.82 * blur
                        } else {
                            weight * blur / 21.
                        };
                        paint(
                            origin + offset + point(px(x * radius), px(y * radius)),
                            style.color.opacity(alpha),
                        );
                    }
                }
            }
        },
    );
}

#[cfg(test)]
mod tests {
    use super::{Change, Duration, Instant, Readout};
    #[test]
    fn only_changed_digits_animate_and_the_units_never_move() {
        let change = Change::between("4.65 MB", "4.66 MB");
        assert_eq!(change.mask, 1 << 3);
        assert_eq!(change.count, 1);
        for i in [0, 1, 2, 4, 5, 6, 30] {
            assert_eq!(change.blur(i, 0.), 0.)
        }
        let all = Change::between("524 KB", "1.24 MB");
        assert_eq!(all.count, 4);
        assert!(all.blur(0, 50.) < all.blur(3, 50.));
        assert_eq!(all.blur(3, 165.), 0.);
        for value in ["—", "< 1 B/s", "0 B/s", "1.24 MB"] {
            assert_eq!(Change::between(value, value).count, 0);
        }
    }
    #[test]
    fn reduce_motion_and_fast_updates_snap_and_idle_never_replays() {
        let origin = Instant::now();
        let mut readout = Readout::default();
        let mut update = |ms, text: &str, enabled| {
            readout.update(text.to_owned(), origin + Duration::from_millis(ms), enabled);
            readout.change.count > 0
        };
        assert!(!update(0, "16 MB", true));
        assert!(update(1000, "17 MB", true));
        assert!(update(1080, "17 MB", true));
        assert!(!update(1090, "18 MB", true));
        assert!(!update(1110, "19 MB", true));
        assert!(!update(1600, "20 MB", false));
        assert!(update(2300, "21 MB", true));
        assert!(!update(3000, "21 MB", true));
        assert!(!update(4000, "—", true));
        assert!(!update(5000, "34 MB", true));
    }
}
