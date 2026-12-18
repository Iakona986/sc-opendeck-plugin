//! Instrument visuals for a gauge: a VU needle, an LED arc, a pointer on a band and collapsing
//! field rings. Each draws its art and value from one `Reading`.

use std::f32::consts::PI;

use super::fit;
use super::font::Face as FontFace;
use super::gauge::Visual;
use super::svg::{n, Anchor, Svg};
use super::zones::{Level, Thresholds};
use crate::style::{Rgb, Role, Theme};

mod icon;

pub use icon::{take_problems, Hazard, Icon};

/// A reading placed on a meter's scale.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Reading {
    /// In the units shown.
    pub value: f64,
    pub low: f64,
    pub high: f64,
    /// Decades are evenly spaced; `low` must be above zero.
    pub log: bool,
    pub thresholds: Thresholds,
    /// Below, inside and above the nominal zone.
    pub words: [&'static str; 3],
    pub unit: Option<&'static str>,
    /// Seconds on the render clock.
    pub now: f64,
    /// False draws the meter at rest: stale, dead or absent data does not move.
    pub moving: bool,
}

impl Reading {
    /// Where `at` falls on the scale, 0–1, clamped.
    #[must_use]
    pub fn position(&self, at: f64) -> f32 {
        let (low, high, at) = if self.log {
            let floor = self.low.max(f64::MIN_POSITIVE);
            (
                floor.log10(),
                self.high.max(floor).log10(),
                at.max(floor).log10(),
            )
        } else {
            (self.low, self.high, at)
        };
        if high <= low || !at.is_finite() {
            return 0.0;
        }
        #[allow(clippy::cast_possible_truncation)] // a fraction of the scale
        let fraction = ((at - low) / (high - low)) as f32;
        fraction.clamp(0.0, 1.0)
    }

    #[must_use]
    pub fn fraction(&self) -> f32 {
        self.position(self.value)
    }

    /// The value at `fraction` of the scale.
    #[must_use]
    pub fn value_at(&self, fraction: f32) -> f64 {
        let fraction = f64::from(fraction.clamp(0.0, 1.0));
        if self.log {
            let floor = self.low.max(f64::MIN_POSITIVE);
            let (low, high) = (floor.log10(), self.high.max(floor).log10());
            10f64.powf(low + (high - low) * fraction)
        } else {
            self.low + (self.high - self.low) * fraction
        }
    }

    #[must_use]
    pub fn level(&self) -> Level {
        self.thresholds.level(self.value)
    }

    /// The scale cut at every threshold, each stretch with its level, in scale order.
    #[must_use]
    pub fn spans(&self) -> Vec<(f32, f32, Level)> {
        let mut cuts: Vec<f32> = self
            .thresholds
            .values()
            .map(|at| self.position(at))
            .filter(|at| *at > 0.0 && *at < 1.0)
            .chain([0.0, 1.0])
            .collect();
        cuts.sort_by(f32::total_cmp);
        cuts.dedup();
        let mut spans: Vec<(f32, f32, Level)> = Vec::with_capacity(cuts.len());
        for pair in cuts.windows(2) {
            let level = self
                .thresholds
                .level(self.value_at((pair[0] + pair[1]) / 2.0));
            match spans.last_mut() {
                Some(last) if last.2 == level => last.1 = pair[1],
                _ => spans.push((pair[0], pair[1], level)),
            }
        }
        spans
    }

    /// The render frame while the meter moves, for the digest; `None` at rest.
    #[must_use]
    pub fn frame(&self) -> Option<i64> {
        #[allow(clippy::cast_possible_truncation)] // render-clock frames
        self.moving
            .then(|| (self.now * 1000.0 / 75.0).round() as i64)
    }
}

const LEVEL_WORDS: [&str; 4] = ["SAFE", "WARNING", "DANGER", "CRITICAL"];

fn level_index(level: Level) -> usize {
    match level {
        Level::Nominal => 0,
        Level::Warning => 1,
        Level::Danger => 2,
        Level::Critical => 3,
    }
}

/// What every meter shares: the shown value and the colours it is drawn in.
pub struct Look<'a> {
    pub value: &'a str,
    /// The value's explicit nominal size in px; `None` keeps each meter's own size.
    pub value_size: Option<f32>,
    pub label_color: Rgb,
    pub value_color: Rgb,
    /// The reading's own colour, which follows its zone.
    pub accent: Rgb,
    /// Nominal, warning, danger and critical, for drawing the scale.
    pub zones: [Rgb; 4],
    pub track: Rgb,
    pub font: FontFace,
    pub icon: Icon,
}

fn polar(cx: f32, cy: f32, r: f32, degrees: f32) -> (f32, f32) {
    let a = degrees * PI / 180.0;
    (cx + r * a.cos(), cy - r * a.sin())
}

fn arc(cx: f32, cy: f32, r: f32, from: f32, to: f32) -> String {
    let (x0, y0) = polar(cx, cy, r, from);
    let (x1, y1) = polar(cx, cy, r, to);
    let large = u8::from((from - to).abs() > 180.0);
    let sweep = u8::from(from > to);
    format!(
        "M{} {}A{} {} 0 {large} {sweep} {} {}",
        n(x0),
        n(y0),
        n(r),
        n(r),
        n(x1),
        n(y1)
    )
}

/// The baseline of the words along a meter's foot.
const FOOT: f32 = 136.0;
/// Centre and radius of each round meter.
const VU: (f32, f32, f32) = (72.0, 110.0, 66.0);
const LED: (f32, f32, f32) = (72.0, 84.0, 50.0);
const FIELD: (f32, f32, f32) = (72.0, 70.0, 44.0);
const POINTER_Y: f32 = 94.0;
/// The pointer's value at Auto: size and baseline.
const POINTER_VALUE: (f32, f32) = (30.0, 70.0);

/// The smallest an explicitly sized value shrinks to before it is cut.
const VALUE_MIN: f32 = 10.0;

/// The top and bottom of everything `visual` draws for this reading and look.
#[must_use]
pub fn rows(visual: Visual, reading: &Reading, look: &Look<'_>) -> (f32, f32) {
    let foot = |or: f32| {
        if reading.thresholds.is_empty() {
            or
        } else {
            FOOT
        }
    };
    match visual {
        Visual::Vu => (VU.1 - VU.2 + 1.5 - vu_value(reading, look).1, FOOT),
        Visual::Led => (LED.1 - LED.2 - 11.0, foot(LED.1 + (LED.2 + 6.0) * 0.65)),
        Visual::Pointer => {
            let shown = pointer_value(look);
            let top = shown.baseline - shown.size * look.font.cap_height();
            (top, foot(POINTER_Y + 12.0))
        }
        _ => {
            let bottom = if reading.unit.is_some() {
                FOOT
            } else {
                FIELD.1 + FIELD.2 + 9.5
            };
            (FIELD.1 - FIELD.2 - 9.5, bottom)
        }
    }
}

/// The value as a meter draws it.
struct Shown {
    text: String,
    size: f32,
    baseline: f32,
}

/// The value at `auto` px, or at its explicit size fitted to `width` and at most `tallest` high.
fn shown(look: &Look<'_>, auto: (f32, f32), width: f32, tallest: f32, baseline: f32) -> Shown {
    let Some(nominal) = look.value_size else {
        return Shown {
            text: look.value.to_owned(),
            size: auto.0,
            baseline: auto.1,
        };
    };
    let most = tallest / look.font.cap_height();
    let slot = fit::Slot::new(width, nominal.min(most), VALUE_MIN.min(most));
    let fitted = fit::fit_in(look.value, slot, look.font, false);
    Shown {
        text: fitted.text,
        size: fitted.size,
        baseline,
    }
}

fn value(svg: &mut Svg, look: &Look<'_>, shown: &Shown, x: f32, anchor: Anchor) {
    svg.text_in(
        x,
        shown.baseline,
        shown.size,
        look.value_color,
        anchor,
        &shown.text,
        None,
        look.font,
        false,
    );
}

/// The VU's value and how far the dial rises to make room for it.
fn vu_value(reading: &Reading, look: &Look<'_>) -> (Shown, f32) {
    let word = if reading.thresholds.is_empty() {
        0.0
    } else {
        FontFace::Condensed.width(LEVEL_WORDS[level_index(reading.level())], 13.0) + 8.0
    };
    let shown = shown(look, (16.0, FOOT), 118.0 - word, 30.0, FOOT);
    let lift = if look.value_size.is_some() {
        (shown.size * look.font.cap_height() + 4.0 - (FOOT - VU.1 - 14.0)).max(0.0)
    } else {
        0.0
    };
    (shown, lift)
}

fn pointer_value(look: &Look<'_>) -> Shown {
    shown(look, POINTER_VALUE, 116.0, 46.0, POINTER_Y - 22.0)
}

fn tick_labels(reading: &Reading) -> Vec<(f32, String)> {
    if reading.log {
        let floor = reading.low.max(f64::MIN_POSITIVE);
        #[allow(clippy::cast_possible_truncation)] // decades on a key's scale
        let (first, last) = (
            floor.log10().ceil() as i32,
            reading.high.max(floor).log10().floor() as i32,
        );
        (first..=last)
            .map(|decade| {
                let at = 10f64.powi(decade);
                (reading.position(at), scale_text(at))
            })
            .collect()
    } else {
        (0..=4)
            .map(|step| {
                let at = reading.low + (reading.high - reading.low) * f64::from(step) / 4.0;
                (reading.position(at), scale_text(at))
            })
            .collect()
    }
}

fn scale_text(at: f64) -> String {
    if at.abs() >= 10_000.0 {
        return format!("{}k", trim(at / 1000.0));
    }
    let text = trim(at);
    text.strip_prefix("0.")
        .map_or_else(|| text.clone(), |rest| format!(".{rest}"))
}

fn trim(at: f64) -> String {
    let text = format!("{at:.3}");
    let text = text.trim_end_matches('0').trim_end_matches('.');
    if text == "-0" {
        "0".to_owned()
    } else {
        text.to_owned()
    }
}

/// An analogue VU meter: the scale's zones are coloured, and the needle trembles more the higher it
/// reads.
pub fn vu(svg: &mut Svg, reading: &Reading, look: &Look<'_>) {
    const LOW_DEG: f32 = 150.0;
    const HIGH_DEG: f32 = 30.0;
    let theme = Theme::current();
    let (cx, cy, r) = VU;
    let degrees = |fraction: f32| LOW_DEG - (LOW_DEG - HIGH_DEG) * fraction;
    let fraction = reading.fraction();
    let spans = reading.spans();
    let (shown, lift) = vu_value(reading, look);
    if lift > 0.0 {
        svg.raw(&format!(
            r#"<g transform="matrix(1 0 0 1 0 {})">"#,
            n(-lift)
        ));
    }

    svg.raw(&format!(
        r#"<path d="{}" stroke="{}" stroke-width="7" fill="none"/>"#,
        arc(cx, cy, r - 6.0, degrees(0.0), degrees(1.0)),
        look.track
    ));
    for &(from, to, level) in spans.iter().filter(|span| span.2 != Level::Nominal) {
        svg.raw(&format!(
            r#"<path d="{}" stroke="{}" stroke-width="7" fill="none" opacity="0.85"/>"#,
            arc(cx, cy, r - 6.0, degrees(from), degrees(to)),
            look.zones[level_index(level)]
        ));
    }
    let mut ticks = String::new();
    for step in 0..=20u8 {
        let at = f32::from(step) / 20.0;
        let major = step % 5 == 0;
        let (x0, y0) = polar(cx, cy, r - 12.0, degrees(at));
        let (x1, y1) = polar(cx, cy, r - if major { 21.0 } else { 16.0 }, degrees(at));
        let colour = match reading.thresholds.level(reading.value_at(at)) {
            Level::Nominal => look.label_color,
            level => look.zones[level_index(level)],
        };
        ticks.push_str(&format!(
            r#"<line x1="{}" y1="{}" x2="{}" y2="{}" stroke="{colour}" stroke-width="{}"/>"#,
            n(x0),
            n(y0),
            n(x1),
            n(y1),
            if major { 2 } else { 1 }
        ));
    }
    svg.raw(&ticks);
    for (at, text) in tick_labels(reading) {
        let (x, y) = polar(cx, cy, r - 31.0, degrees(at));
        svg.text(
            x,
            y + 4.0,
            11.0,
            look.label_color,
            Anchor::Middle,
            &text,
            None,
        );
    }

    #[allow(clippy::cast_possible_truncation)] // a wobble in degrees
    let tremble = if reading.moving {
        (0.6 + 3.0 * fraction) * (reading.now * 2.0 * std::f64::consts::PI * 2.8).sin() as f32
    } else {
        0.0
    };
    let (nx, ny) = polar(cx, cy, r - 3.0, degrees(fraction) + tremble);
    svg.raw(&format!(
        r#"<line x1="{cx}" y1="{cy}" x2="{}" y2="{}" stroke="{}" stroke-width="2.4" stroke-linecap="round"/>"#,
        n(nx),
        n(ny),
        look.value_color
    ));
    svg.raw(&format!(
        r#"<circle cx="{cx}" cy="{cy}" r="13" fill="{}" stroke="{}" stroke-width="2"/>"#,
        theme.get(Role::Face),
        look.track
    ));
    look.icon.draw(svg, cx, cy, 20.0, look.accent);
    if lift > 0.0 {
        svg.raw("</g>");
    }
    if !reading.thresholds.is_empty() {
        svg.text(
            14.0,
            FOOT,
            13.0,
            look.accent,
            Anchor::Start,
            LEVEL_WORDS[level_index(reading.level())],
            None,
        );
    }
    value(svg, look, &shown, 132.0, Anchor::End);
}

/// A segmented LED arc lit in each segment's zone colour, with a tick holding one segment above the
/// reading and the top lit segment flickering.
pub fn led(svg: &mut Svg, reading: &Reading, look: &Look<'_>) {
    const SEGMENTS: u8 = 16;
    const START: f32 = 220.0;
    const SPAN: f32 = 260.0;
    let (cx, cy, r) = LED;
    let fraction = reading.fraction();
    #[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)] // 0..=SEGMENTS
    let lit = (fraction * f32::from(SEGMENTS)).round() as u8;
    let step = SPAN / f32::from(SEGMENTS);
    #[allow(clippy::cast_possible_truncation)] // render-clock half-periods
    let flicker_off = reading.moving && ((reading.now / 0.175).floor() as i64) % 2 == 1;

    let mut segments = String::new();
    for index in 0..SEGMENTS {
        let from = START - f32::from(index) * step;
        let centre = (f32::from(index) + 0.5) / f32::from(SEGMENTS);
        let on = index < lit;
        let colour = if on {
            look.zones[level_index(reading.thresholds.level(reading.value_at(centre)))]
        } else {
            look.track
        };
        let opacity = if on && index + 1 == lit && flicker_off {
            0.3
        } else {
            1.0
        };
        segments.push_str(&format!(
            r#"<path d="{}" stroke="{colour}" stroke-width="12" fill="none" opacity="{opacity}"/>"#,
            arc(cx, cy, r, from, from - step + 3.0)
        ));
    }
    svg.raw(&segments);
    let peak = lit.min(SEGMENTS - 1);
    let from = START - f32::from(peak) * step;
    svg.raw(&format!(
        r#"<path d="{}" stroke="{}" stroke-width="2" fill="none"/>"#,
        arc(cx, cy, r + 10.0, from, from - step + 3.0),
        look.value_color
    ));
    let shown = shown(look, (18.0, 108.0), 60.0, 30.0, cy + 34.0);
    let icon = if look.value_size.is_some() {
        let (top, bottom) = (
            cy - 34.0,
            shown.baseline - shown.size * look.font.cap_height() - 4.0,
        );
        ((top + bottom) / 2.0, (bottom - top).min(30.0))
    } else {
        (cy - 10.0, 30.0)
    };
    if icon.1 >= 10.0 {
        look.icon.draw(svg, cx, icon.0, icon.1, look.accent);
    }
    value(svg, look, &shown, cx, Anchor::Middle);
    if !reading.thresholds.is_empty() {
        svg.text(
            cx,
            136.0,
            14.0,
            look.accent,
            Anchor::Middle,
            LEVEL_WORDS[level_index(reading.level())],
            None,
        );
    }
}

/// A pointer riding a band coloured by zone, with the reading large above it and a word for the
/// side it is on below.
pub fn pointer(svg: &mut Svg, reading: &Reading, look: &Look<'_>) {
    let (x0, x1, y) = (14.0, 130.0, POINTER_Y);
    let fade = 0.03;
    let mut stops = String::new();
    for (from, to, level) in reading.spans() {
        let colour = look.zones[level_index(level)];
        for at in [
            if from > 0.0 { from + fade } else { 0.0 },
            if to < 1.0 { to - fade } else { 1.0 },
        ] {
            stops.push_str(&format!(
                r#"<stop offset="{}" stop-color="{colour}"/>"#,
                n(at.clamp(0.0, 1.0))
            ));
        }
    }
    svg.define(&format!(
        r#"<linearGradient id="band" x1="0" x2="1">{stops}</linearGradient>"#
    ));

    value(svg, look, &pointer_value(look), 72.0, Anchor::Middle);
    svg.raw(&format!(
        r#"<rect x="{x0}" y="{y}" width="{}" height="8" rx="4" fill="url(#band)"/>"#,
        x1 - x0
    ));
    let px = x0 + (x1 - x0) * reading.fraction();
    svg.raw(&format!(
        r#"<path d="M{} {}L{} {}L{} {}Z" fill="{fill}"/><line x1="{}" y1="{}" x2="{}" y2="{}" stroke="{fill}" stroke-width="2"/>"#,
        n(px - 7.0),
        n(y - 12.0),
        n(px + 7.0),
        n(y - 12.0),
        n(px),
        n(y - 2.0),
        n(px),
        n(y - 2.0),
        n(px),
        n(y + 12.0),
        fill = look.value_color
    ));
    let edges = [
        reading.thresholds.low.warning,
        reading.thresholds.high.warning,
    ];
    for at in edges.into_iter().flatten() {
        let place = reading.position(at);
        if place > 0.0 && place < 1.0 {
            svg.text(
                x0 + (x1 - x0) * place,
                y + 24.0,
                11.0,
                look.label_color,
                Anchor::Middle,
                &scale_text(at),
                None,
            );
        }
    }
    if reading.thresholds.is_empty() {
        return;
    }
    let word = if reading.thresholds.low_level(reading.value) > Level::Nominal {
        reading.words[0]
    } else if reading.thresholds.high_level(reading.value) > Level::Nominal {
        reading.words[2]
    } else {
        reading.words[1]
    };
    svg.text(72.0, 136.0, 14.0, look.accent, Anchor::Middle, word, None);
}

/// Rings collapsing toward the centre, faster as the reading climbs; still at zero.
pub fn rings(svg: &mut Svg, reading: &Reading, look: &Look<'_>) {
    const RINGS: u8 = 4;
    let (cx, cy, r) = FIELD;
    let fraction = reading.fraction();
    let still = fraction < 0.01;

    let mut out = String::new();
    if still {
        out.push_str(&format!(
            r#"<circle cx="{cx}" cy="{cy}" r="{r}" fill="none" stroke="{}" stroke-width="1.6" stroke-dasharray="3 5"/>"#,
            look.track
        ));
    } else {
        let period = (3.2 / (0.4 + 2.0 * f64::from(fraction))).max(0.6);
        for ring in 0..RINGS {
            let offset = f64::from(ring) / f64::from(RINGS);
            let phase = if reading.moving {
                (reading.now / period + offset).fract()
            } else {
                offset
            };
            #[allow(clippy::cast_possible_truncation)] // a phase, 0–1
            let phase = phase as f32;
            let opacity = if phase < 0.15 {
                phase / 0.15 * 0.9
            } else {
                0.9 * (1.0 - phase) / 0.85
            };
            out.push_str(&format!(
                r#"<circle cx="{cx}" cy="{cy}" r="{}" fill="none" stroke="{}" stroke-width="1.8" opacity="{}"/>"#,
                n(r * (1.0 - 0.85 * phase)),
                look.accent,
                n(opacity)
            ));
        }
        out.push_str(&format!(
            r#"<circle cx="{cx}" cy="{cy}" r="{}" fill="{}" opacity="0.18"/>"#,
            n(10.0 + 10.0 * fraction),
            look.accent
        ));
    }
    out.push_str(&format!(
        r#"<circle cx="{cx}" cy="{cy}" r="{r}" fill="none" stroke="{}" stroke-width="1"/>"#,
        look.track
    ));
    for degrees in (0..360).step_by(30) {
        #[allow(clippy::cast_precision_loss)] // whole degrees
        let degrees = degrees as f32;
        let (x0, y0) = polar(cx, cy, r + 4.0, degrees);
        let (x1, y1) = polar(cx, cy, r + 9.0, degrees);
        out.push_str(&format!(
            r#"<line x1="{}" y1="{}" x2="{}" y2="{}" stroke="{}" stroke-width="1"/>"#,
            n(x0),
            n(y0),
            n(x1),
            n(y1),
            look.label_color
        ));
    }
    svg.raw(&out);
    let mut shown = shown(look, (22.0, cy + 8.0), 72.0, 36.0, cy);
    if look.value_size.is_some() {
        shown.baseline = cy + shown.size * look.font.cap_height() / 2.0;
    }
    value(svg, look, &shown, cx, Anchor::Middle);
    let theme = Theme::current();
    let (caption, colour) = match reading.unit {
        Some(unit) if still => (format!("ZERO {unit}"), theme.get(Role::Charge)),
        Some(unit) => (format!("{unit} FIELD"), look.label_color),
        None => (String::new(), look.label_color),
    };
    if !caption.is_empty() {
        svg.text(cx, 136.0, 13.0, colour, Anchor::Middle, &caption, None);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::render::zones::Limits;

    fn reading(value: f64, low: f64, high: f64, log: bool) -> Reading {
        Reading {
            value,
            low,
            high,
            log,
            thresholds: Thresholds::NONE,
            words: ["LOW", "NORMAL", "HIGH"],
            unit: None,
            now: 0.0,
            moving: true,
        }
    }

    #[test]
    fn a_log_scale_spaces_decades_evenly() {
        let r = reading(0.1, 0.001, 10.0, true);
        assert!((r.fraction() - 0.5).abs() < 1e-5);
        assert!((r.position(1.0) - 0.75).abs() < 1e-5);
        assert_eq!(
            r.position(0.0),
            0.0,
            "zero sits at the bottom, not off the scale"
        );
        assert_eq!(r.position(1000.0), 1.0);
    }

    #[test]
    fn a_linear_scale_is_proportional() {
        let r = reading(1.5, 0.0, 2.0, false);
        assert!((r.fraction() - 0.75).abs() < 1e-5);
    }

    #[test]
    fn value_at_undoes_position_on_both_scales() {
        let log = reading(0.0, 0.001, 10.0, true);
        assert!((log.value_at(0.5) - 0.1).abs() < 1e-9);
        assert!((log.value_at(log.position(0.7)) - 0.7).abs() < 1e-5);
        let linear = reading(0.0, 33.0, 41.0, false);
        assert!((linear.value_at(0.25) - 35.0).abs() < 1e-9);
    }

    #[test]
    fn spans_cut_the_scale_at_each_threshold() {
        let mut r = reading(0.0, 0.0, 10.0, false);
        r.thresholds = Thresholds {
            low: Limits {
                warning: Some(2.0),
                ..Limits::NONE
            },
            high: Limits {
                warning: Some(6.0),
                danger: None,
                critical: Some(9.0),
            },
        };
        let spans: Vec<(i32, i32, Level)> = r
            .spans()
            .into_iter()
            .map(|(from, to, level)| {
                (
                    (from * 10.0).round() as i32,
                    (to * 10.0).round() as i32,
                    level,
                )
            })
            .collect();
        assert_eq!(
            spans,
            [
                (0, 2, Level::Warning),
                (2, 6, Level::Nominal),
                (6, 9, Level::Warning),
                (9, 10, Level::Critical),
            ]
        );
    }

    #[test]
    fn no_thresholds_is_one_nominal_span() {
        assert_eq!(
            reading(1.0, 0.0, 2.0, false).spans(),
            [(0.0, 1.0, Level::Nominal)]
        );
    }

    #[test]
    fn a_meter_at_rest_has_no_frame() {
        let mut r = reading(1.0, 0.0, 2.0, false);
        r.now = 3.0;
        assert_eq!(r.frame(), Some(40));
        r.moving = false;
        assert_eq!(r.frame(), None);
    }

    #[test]
    fn log_labels_name_each_decade() {
        let labels: Vec<String> = tick_labels(&reading(0.0, 0.001, 10.0, true))
            .into_iter()
            .map(|(_, text)| text)
            .collect();
        assert_eq!(labels, [".001", ".01", ".1", "1", "10"]);
    }

    type Meter = fn(&mut Svg, &Reading, &Look<'_>);

    fn drawn_with(draw: Meter, icon: Icon) -> String {
        let look = Look {
            value: "11.4k",
            value_size: None,
            label_color: Rgb(1, 1, 1),
            value_color: Rgb(2, 2, 2),
            accent: Rgb(3, 3, 3),
            zones: [Rgb(3, 3, 3); 4],
            track: Rgb(4, 4, 4),
            font: FontFace::Condensed,
            icon,
        };
        let mut svg = Svg::new();
        draw(&mut svg, &reading(1.0, 0.0, 2.0, false), &look);
        svg.finish().as_str().to_owned()
    }

    fn number_after(text: &str, key: &str) -> f32 {
        let from = text
            .find(key)
            .unwrap_or_else(|| panic!("no {key} in {text}"))
            + key.len();
        let end = text[from..]
            .find(|c: char| !(c.is_ascii_digit() || c == '.' || c == '-'))
            .map_or(text.len(), |at| from + at);
        text[from..end].parse().expect("a number")
    }

    #[test]
    fn every_kind_of_icon_fills_the_same_square_on_the_vu_and_the_led_arc() {
        let dir = icon::tests::Scratch::new("meter-box");
        let png = dir.write("box.png", &icon::tests::red_png(40, 20));
        let svg = dir.write(
            "box.svg",
            br#"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 100 100"><rect width="100" height="100"/></svg>"#,
        );
        let png = Icon::parse(&format!("file:{}", png.display())).expect("a file");
        let svg = Icon::parse(&format!("file:{}", svg.display())).expect("a file");
        let meters: [(Meter, f32); 2] = [(vu, 20.0), (led, 30.0)];
        for (draw, size) in meters {
            let image = drawn_with(draw, png);
            let image = &image[image.find("<image").expect("an image")..];
            let (x, y) = (number_after(image, "x=\""), number_after(image, "y=\""));
            assert_eq!(number_after(image, "width=\""), size);
            assert_eq!(number_after(image, "height=\""), size);

            let shapes = drawn_with(draw, svg);
            let shapes = &shapes[shapes.rfind("<g transform=\"translate(").expect("a group")..];
            let tx = number_after(shapes, "translate(");
            let ty = number_after(shapes, &format!("translate({} ", n(tx)));
            let scale = number_after(shapes, "scale(");
            assert!((tx - x).abs() < 0.1 && (ty - y).abs() < 0.1, "{shapes}");
            assert!((scale * 100.0 - size).abs() < 0.01, "{shapes}");
            assert!(x >= 0.0 && y >= 0.0 && x + size <= 144.0 && y + size <= 144.0);
            assert!(!drawn_with(draw, Icon::None).contains("<image"));
        }
    }
}
