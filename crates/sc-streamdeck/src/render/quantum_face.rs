//! Pieces the quantum travel key and dial share: state badges, hazard stripes, the cooling wave, progress.

use super::font;
use super::svg::{n, Anchor, Svg};
use crate::keys::quantum_travel::Approach;
use crate::style::{Rgb, Role, Theme};

/// How a state badge is drawn.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Badge {
    Text,
    Outlined,
    Filled,
    /// Diagonal stripes and no word: work in progress.
    Hatched,
}

/// A badge whose right edge is at `right`; returns its left edge.
pub fn badge(
    svg: &mut Svg,
    right: f32,
    top: f32,
    size: f32,
    word: &str,
    kind: Badge,
    color: Rgb,
) -> f32 {
    let theme = Theme::current();
    let height = size + 5.0;
    let width = if kind == Badge::Hatched {
        34.0
    } else {
        font::width(word, size) + if kind == Badge::Text { 0.0 } else { 10.0 }
    };
    let left = right - width;
    match kind {
        Badge::Text => {}
        Badge::Outlined => svg.raw(&format!(
            r#"<rect x="{}" y="{}" width="{}" height="{}" rx="2" fill="none" stroke="{color}" stroke-width="1.3"/>"#,
            n(left + 0.65),
            n(top + 0.65),
            n(width - 1.3),
            n(height - 1.3)
        )),
        Badge::Filled => svg.rect(left, top, width, height, 2.0, &color.to_string(), 1.0),
        Badge::Hatched => {
            stripes(svg, "qt-badge", left, top, width, height, 5.0, color, 0.0);
            return left;
        }
    }
    let ink = if kind == Badge::Filled {
        theme.get(Role::Face)
    } else {
        color
    };
    svg.text(
        right - if kind == Badge::Text { 0.0 } else { 5.0 },
        top + height - 4.5,
        size,
        ink,
        Anchor::End,
        word,
        None,
    );
    left
}

/// Diagonal stripes inside a rectangle, shifted `offset` along for motion.
#[allow(clippy::too_many_arguments)] // a rectangle, a pitch, a colour and a shift
pub fn stripes(
    svg: &mut Svg,
    id: &str,
    x: f32,
    y: f32,
    w: f32,
    h: f32,
    pitch: f32,
    color: Rgb,
    offset: f32,
) {
    svg.define(&format!(
        r#"<clipPath id="{id}"><rect x="{}" y="{}" width="{}" height="{}" rx="2"/></clipPath>"#,
        n(x),
        n(y),
        n(w),
        n(h)
    ));
    let mut path = String::new();
    let mut left = x - h - pitch * 2.0 + offset % (pitch * 2.0);
    while left < x + w {
        path.push_str(&format!(
            "M{} {}L{} {}L{} {}L{} {}Z",
            n(left),
            n(y + h),
            n(left + h),
            n(y),
            n(left + h + pitch),
            n(y),
            n(left + pitch),
            n(y + h)
        ));
        left += pitch * 2.0;
    }
    svg.raw(&format!(
        r#"<g clip-path="url(#{id})"><path d="{path}" fill="{color}"/></g><rect x="{}" y="{}" width="{}" height="{}" rx="2" fill="none" stroke="{color}" stroke-width="1.2"/>"#,
        n(x + 0.6),
        n(y + 0.6),
        n(w - 1.2),
        n(h - 1.2)
    ));
}

/// A sine line across `w`, shifted by `phase` (0..1) for a heat shimmer.
pub fn wave(svg: &mut Svg, x: f32, y: f32, w: f32, amplitude: f32, color: Rgb, phase: f32) {
    const WAVELENGTH: f32 = 22.0;
    let mut path = String::new();
    let mut step = 0.0;
    while step <= w {
        let angle = std::f32::consts::TAU * (step / WAVELENGTH - phase);
        let point = format!("{} {}", n(x + step), n(y + amplitude * angle.sin()));
        path.push_str(if step == 0.0 { "M" } else { "L" });
        path.push_str(&point);
        step += 2.0;
    }
    svg.raw(&format!(
        r#"<path d="{path}" fill="none" stroke="{color}" stroke-width="2.5" stroke-linecap="round" stroke-linejoin="round"/>"#
    ));
}

/// A slow flash for `motion` (0..1): full at the ends of the cycle, faint in the middle.
#[must_use]
pub fn flash(motion: f32) -> f32 {
    0.25 + 0.75 * (0.5 + 0.5 * (std::f32::consts::TAU * motion).cos())
}

/// The arrival's brightness: a pulse while approaching, a hard on and off flash once arriving.
#[must_use]
pub fn arrival(motion: f32, approach: Approach) -> f32 {
    if approach == Approach::Approaching {
        flash(motion)
    } else if motion < 0.5 {
        1.0
    } else {
        0.1
    }
}

/// The ship glyph's scale, and its length from tail to nose once scaled.
const SHIP_SCALE: f32 = 0.8;
const SHIP_LENGTH: f32 = 22.3 * SHIP_SCALE;

/// A top-down ship pointing right, nose at `nose`; the docking-mode glyph without its port.
fn ship(svg: &mut Svg, nose: f32, y: f32, color: Rgb) {
    let theme = Theme::current();
    svg.raw(&format!(
        r#"<polygon transform="translate({} {}) scale({SHIP_SCALE})" fill="{color}" stroke="{}" stroke-width="1.5" paint-order="stroke" points="11.3,30.1 6.7,30.1 7.3,25.3 7.8,24.6 7.4,24.1 6.8,24.5 4.7,24.5 3.4,25.4 0.9,25.4 0.1,22.7 4.8,22.7 5.3,21.8 3.9,21.4 3.4,20.3 3.9,19.3 5.3,18.9 4.8,18 0.1,18 0.9,15.3 3.4,15.3 4.7,16.2 6.8,16.2 7.4,16.6 7.8,16.1 7.3,15.4 6.7,10.5 11.3,10.5 11.8,11.3 10.1,11.8 13.2,17.6 22.4,18.9 22.4,21.8 13.2,23.1 10.1,28.8 11.8,29.4"/>"#,
        n(nose - 22.4 * SHIP_SCALE),
        n(y - 20.35 * SHIP_SCALE),
        theme.get(Role::Face)
    ));
}

/// How a progress line ends.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Arrival {
    /// A ship at the progress point and a ring at the destination.
    Arrow,
    /// Full, with a ball at the destination.
    Ball,
}

/// A travel line from `x` across `w`, filled to `ratio`.
pub fn progress(
    svg: &mut Svg,
    x: f32,
    y: f32,
    w: f32,
    ratio: Option<f32>,
    color: Rgb,
    end: Arrival,
) {
    let theme = Theme::current();
    let ring = 5.0;
    let span = w - ring * 2.0 - 2.0;
    svg.raw(&format!(
        r#"<path d="M{} {y}H{}" stroke="{}" stroke-width="2" stroke-linecap="round"/>"#,
        n(x),
        n(x + span),
        color.mix(theme.get(Role::Face), 0.65)
    ));
    let done = match end {
        Arrival::Ball => 1.0,
        Arrival::Arrow => ratio.unwrap_or(0.0).clamp(0.0, 1.0),
    };
    let head = x + span * done;
    if done > 0.0 {
        svg.raw(&format!(
            r#"<path d="M{} {y}H{}" stroke="{color}" stroke-width="3" stroke-linecap="round"/>"#,
            n(x),
            n(head)
        ));
    }
    match end {
        Arrival::Arrow => {
            if ratio.is_some() {
                ship(svg, head.max(x + SHIP_LENGTH - 3.0) + 3.0, y, color);
            }
            svg.raw(&format!(
                r#"<circle cx="{}" cy="{y}" r="{ring}" fill="none" stroke="{color}" stroke-width="1.8"/>"#,
                n(x + w - ring - 1.0)
            ));
        }
        Arrival::Ball => svg.raw(&format!(
            r#"<path d="M{} {y}H{}" stroke="{color}" stroke-width="3" stroke-linecap="round"/><circle cx="{}" cy="{y}" r="{ring}" fill="{color}"/>"#,
            n(head),
            n(x + w - ring - 1.0),
            n(x + w - ring - 1.0)
        )),
    }
}

/// A labelled bar with its percentage at the right edge.
#[allow(clippy::too_many_arguments)] // a row's geometry, its words and its colours
pub fn ratio_row(
    svg: &mut Svg,
    x: f32,
    right: f32,
    baseline: f32,
    name: &str,
    name_width: f32,
    percent: u8,
    suffix: &str,
    color: Rgb,
    label: Rgb,
) {
    let theme = Theme::current();
    let size = 11.0;
    svg.text(x, baseline, size, label, Anchor::Start, name, None);
    let text = format!("{percent}{suffix}");
    let number_width = font::width("100%", 12.0) + 4.0;
    svg.text(right, baseline, 12.0, color, Anchor::End, &text, None);
    let bar_x = x + name_width;
    let bar_w = right - number_width - bar_x;
    let bar_y = baseline - 7.0;
    svg.rect(
        bar_x,
        bar_y,
        bar_w,
        6.0,
        2.0,
        &theme.get(Role::Track).to_string(),
        1.0,
    );
    let fill = bar_w * f32::from(percent.min(100)) / 100.0;
    if fill > 0.0 {
        svg.rect(bar_x, bar_y, fill, 6.0, 2.0, &color.to_string(), 1.0);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn approaching_pulses_and_arriving_flashes_hard() {
        let pulse = arrival(0.25, Approach::Approaching);
        assert!(pulse > 0.1 && pulse < 1.0);
        assert_eq!(arrival(0.25, Approach::Arriving), 1.0);
        assert!(arrival(0.75, Approach::Arriving) < 0.2);
    }
}
