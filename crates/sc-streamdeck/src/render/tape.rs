//! The tape: a reading in a lens over a scale that slides past it, shared by keys that draw one.

use crate::render::fit::{self, Slot};
use crate::render::font::Face as FontFace;
use crate::render::svg::{n, Anchor, Svg};
use crate::style::{Rgb, Role, Theme};

const LEFT: f32 = 14.0;
const RIGHT: f32 = 130.0;
const MIDDLE: f32 = 72.0;
const TOP: f32 = 40.0;
const BOTTOM: f32 = 128.0;
/// The rows the tape is drawn between.
pub const ROWS: (f32, f32) = (TOP, BOTTOM);
/// Pixels between two labelled values.
const STEP_PX: f32 = 40.0;
/// Under this the trend arrow stays off, in the reading's units per second.
const STEADY: f32 = 0.5;

/// What the tape marks besides its scale.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Mark {
    None,
    /// An arrow up or down the scale while the reading climbs or falls, in its units per second.
    Trend(Option<f32>),
    /// Hatched ground rising up the scale toward zero.
    Ground,
    /// A dashed line at zero.
    Zero,
}

pub struct Tape<'a> {
    /// In the units the scale is labelled in.
    pub value: f32,
    /// The value between two labels.
    pub step: f32,
    /// The reading in the lens, as printed.
    pub shown: &'a str,
    /// Printed in the bottom-right corner.
    pub unit: Option<&'a str>,
    pub color: Rgb,
    pub value_color: Rgb,
    pub scale_color: Rgb,
    pub font: FontFace,
    pub mark: Mark,
    pub label: &'a dyn Fn(f32) -> String,
}

/// Hatching from `top` down, with a solid line along its top: ground.
pub fn hatch(svg: &mut Svg, color: Rgb, left: f32, top: f32, width: f32, height: f32) {
    if width <= 0.0 || height <= 0.0 {
        return;
    }
    let theme = Theme::current();
    svg.define(&format!(
        r#"<pattern id="tape-hatch" width="6" height="6" patternUnits="userSpaceOnUse" patternTransform="rotate(45)"><rect width="2.4" height="6" fill="{}"/></pattern>"#,
        theme.get(Role::Face).mix(color, 0.8)
    ));
    svg.raw(&format!(
        r#"<rect x="{}" y="{}" width="{}" height="{}" fill="url(#tape-hatch)"/><path d="M{} {}H{}" stroke="{color}" stroke-width="1.5"/>"#,
        n(left),
        n(top),
        n(width),
        n(height),
        n(left),
        n(top),
        n(left + width),
    ));
}

/// The lens's frame: a box with a notch pointing in from each end, across the scale or along it.
#[allow(clippy::too_many_arguments)] // a box and which way it lies
pub fn lens_box(
    svg: &mut Svg,
    color: Rgb,
    left: f32,
    top: f32,
    width: f32,
    height: f32,
    upright: bool,
) {
    let theme = Theme::current();
    svg.raw(&format!(
        r#"<rect x="{}" y="{}" width="{}" height="{}" rx="3" fill="{}" stroke="{color}" stroke-width="2"/>"#,
        n(left),
        n(top),
        n(width),
        n(height),
        theme.get(Role::Face),
    ));
    let notch = 5.0;
    let triangle = |a: (f32, f32), b: (f32, f32), c: (f32, f32)| {
        format!(
            "M{} {}L{} {}L{} {}Z",
            n(a.0),
            n(a.1),
            n(b.0),
            n(b.1),
            n(c.0),
            n(c.1)
        )
    };
    let marks = if upright {
        let (x, a, b) = (left + width / 2.0, top, top + height);
        triangle((x - notch, a), (x + notch, a), (x, a + notch))
            + &triangle((x - notch, b), (x + notch, b), (x, b - notch))
    } else {
        let (y, a, b) = (top + height / 2.0, left, left + width);
        triangle((a, y - notch), (a, y + notch), (a + notch, y))
            + &triangle((b, y - notch), (b, y + notch), (b - notch, y))
    };
    svg.raw(&format!(r#"<path d="{marks}" fill="{color}"/>"#));
}

/// The round values labelled above and below the lens.
#[must_use]
pub fn neighbours(value: f32, step: f32) -> (f32, f32) {
    (
        ((value + step / 2.0) / step).ceil() * step,
        ((value - step / 2.0) / step).floor() * step,
    )
}

/// The step for a reading with no known range: one tenth of its order of magnitude.
#[must_use]
pub fn step_for(value: f32) -> f32 {
    let size = value.abs().max(1.0);
    10_f32.powf(size.log10().floor() - 1.0).max(1.0)
}

/// A step of 1, 2 or 5 times a power of ten, at least `span`.
#[must_use]
pub fn nice_step(span: f32) -> f32 {
    if !(span.is_finite() && span > 0.0) {
        return 1.0;
    }
    let power = 10_f32.powf(span.log10().floor());
    [1.0, 2.0, 5.0, 10.0]
        .into_iter()
        .map(|factor| factor * power)
        .find(|step| *step >= span * 0.999)
        .unwrap_or(10.0 * power)
}

pub fn draw(svg: &mut Svg, tape: &Tape<'_>) {
    let theme = Theme::current();
    let Tape {
        value, step, color, ..
    } = *tape;
    let per_unit = STEP_PX / step;
    let y_of = |at: f32| MIDDLE - (at - value) * per_unit;
    let (above, below) = neighbours(value, step);
    if tape.mark == Mark::Ground {
        let ground = y_of(0.0);
        if ground < BOTTOM {
            let from = ground.max(TOP);
            hatch(
                svg,
                color,
                LEFT + 2.0,
                from,
                RIGHT - LEFT - 4.0,
                BOTTOM - 2.0 - from,
            );
        }
    }
    let mut ticks = String::new();
    let minor = step / 5.0;
    #[allow(clippy::cast_possible_truncation)] // a tick index near the reading
    let first = ((value - (BOTTOM - MIDDLE) / per_unit) / minor).floor() as i64;
    for index in first..first + 30 {
        #[allow(clippy::cast_precision_loss)] // a tick index near the reading
        let y = y_of(index as f32 * minor);
        if !(TOP..=BOTTOM).contains(&y) {
            continue;
        }
        let long = index.rem_euclid(5) == 0;
        ticks.push_str(&format!(
            "M{} {}H{}",
            n(LEFT + 4.0),
            n(y),
            n(LEFT + if long { 14.0 } else { 9.0 })
        ));
    }
    svg.raw(&format!(
        r#"<path d="{ticks}" stroke="{}" stroke-width="1.5"/>"#,
        theme.get(Role::Face).mix(color, 0.8)
    ));
    if tape.mark == Mark::Zero {
        let zero = y_of(0.0).clamp(TOP + 2.0, BOTTOM - 2.0);
        svg.raw(&format!(
            r#"<path d="M{} {}H{}" stroke="{color}" stroke-width="1.5" stroke-dasharray="3 3"/>"#,
            n(LEFT + 4.0),
            n(zero),
            n(RIGHT - 4.0),
        ));
        let clear_of_lens = !(MIDDLE - 22.0..=MIDDLE + 24.0).contains(&zero);
        if above != 0.0 && below != 0.0 && clear_of_lens {
            let baseline = if zero < MIDDLE {
                zero - 3.0
            } else {
                zero + 13.0
            };
            label(svg, RIGHT - 6.0, baseline, color, "0");
        }
    }
    for (at, baseline) in [(above, 50.0), (below, 104.0)] {
        label(
            svg,
            RIGHT - 6.0,
            baseline,
            tape.scale_color,
            &(tape.label)(at),
        );
    }
    if let Mark::Trend(Some(rate)) = tape.mark {
        if rate.abs() >= STEADY {
            let (tip, base, head) = if rate > 0.0 {
                (40.0, 52.0, 5.0)
            } else {
                (104.0, 92.0, -5.0)
            };
            let x = LEFT + 20.0;
            svg.raw(&format!(
                r#"<path d="M{} {}V{}M{} {}L{} {}L{} {}" fill="none" stroke="{color}" stroke-width="2"/>"#,
                n(x),
                n(base),
                n(tip),
                n(x - 4.0),
                n(tip + head),
                n(x),
                n(tip),
                n(x + 4.0),
                n(tip + head),
            ));
        }
    }
    lens_box(
        svg,
        color,
        LEFT + 2.0,
        MIDDLE - 17.0,
        RIGHT - LEFT - 4.0,
        34.0,
        false,
    );
    let fitted = fit::fit_in(
        tape.shown,
        Slot::new(RIGHT - LEFT - 22.0, 32.0, 12.0),
        tape.font,
        false,
    );
    svg.text_in(
        (LEFT + RIGHT) / 2.0,
        MIDDLE + 11.0,
        fitted.size,
        tape.value_color,
        Anchor::Middle,
        &fitted.text,
        None,
        tape.font,
        false,
    );
    if let Some(unit) = tape.unit {
        let fitted = fit::fit_in(unit, Slot::new(90.0, 15.0, 9.0), FontFace::Condensed, false);
        svg.text_in(
            RIGHT - 6.0,
            122.0,
            fitted.size,
            tape.scale_color,
            Anchor::End,
            &fitted.text,
            None,
            FontFace::Condensed,
            false,
        );
    }
}

fn label(svg: &mut Svg, x: f32, baseline: f32, color: Rgb, text: &str) {
    svg.text_in(
        x,
        baseline,
        13.0,
        color,
        Anchor::End,
        text,
        None,
        FontFace::Condensed,
        false,
    );
}

/// A scale value as the tape labels it: grouped thousands, and as many decimals as the step needs.
#[must_use]
pub fn scale_text(at: f32, step: f32) -> String {
    if step >= 1.0 {
        #[allow(clippy::cast_possible_truncation)] // a label near the reading
        let whole = at.round() as i64;
        let digits = whole.unsigned_abs().to_string();
        let mut out = String::new();
        for (index, digit) in digits.chars().enumerate() {
            if index > 0 && (digits.len() - index).is_multiple_of(3) {
                out.push(',');
            }
            out.push(digit);
        }
        if whole < 0 {
            format!("-{out}")
        } else {
            out
        }
    } else {
        #[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)] // a few decimals
        let decimals = (-step.log10()).ceil().max(0.0) as usize;
        format!("{at:.decimals$}")
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn steps_are_round() {
        assert_eq!(nice_step(17.0), 20.0);
        assert_eq!(nice_step(40.0), 50.0);
        assert_eq!(nice_step(100.0), 100.0);
        assert_eq!(nice_step(0.3), 0.5);
        assert_eq!(step_for(1215.0), 100.0);
        assert_eq!(step_for(86.0), 1.0);
        assert_eq!(step_for(12_480.0), 1000.0);
    }

    #[test]
    fn the_labels_are_the_round_values_either_side() {
        assert_eq!(neighbours(1215.0, 100.0), (1300.0, 1100.0));
        assert_eq!(neighbours(12.4, 10.0), (20.0, 0.0));
        assert_eq!(scale_text(12_000.0, 1000.0), "12,000");
        assert_eq!(scale_text(0.25, 0.05), "0.25");
    }
}
