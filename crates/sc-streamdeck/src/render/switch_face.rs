//! The Switch looks of a state toggle: a header, a big label and a control that shows the state.

use super::fit::{fit, Slot};
use super::gauge::TextSize;
use super::label as scale;
use super::svg::{n, Anchor, Svg, SIZE};
use crate::style::{Rgb, Role, Theme};

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub enum Panel {
    #[default]
    Button,
    Slide,
    Rocker,
    Indicator,
    Lever,
}

impl Panel {
    #[must_use]
    pub fn parse(text: &str) -> Option<Self> {
        match text {
            "button" => Some(Panel::Button),
            "slide" => Some(Panel::Slide),
            "rocker" => Some(Panel::Rocker),
            "indicator" => Some(Panel::Indicator),
            "lever" => Some(Panel::Lever),
            _ => None,
        }
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub enum LeverStyle {
    #[default]
    Toggle,
    Guarded,
    Slider,
    Gear,
    Digital,
}

impl LeverStyle {
    #[must_use]
    pub fn parse(text: &str) -> Option<Self> {
        match text {
            "toggle" => Some(LeverStyle::Toggle),
            "guarded" => Some(LeverStyle::Guarded),
            "slider" => Some(LeverStyle::Slider),
            "gear" => Some(LeverStyle::Gear),
            "digital" => Some(LeverStyle::Digital),
            _ => None,
        }
    }
}

/// Where the control stands.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Position {
    On,
    Off,
    /// Travelling towards on (`true`) or off.
    Moving(bool),
    Unknown,
}

pub struct Plate<'a> {
    pub header: Option<&'a str>,
    pub label: &'a str,
    pub word: &'a str,
    /// Names for the up and down positions, drawn beside a lever or inside a rocker's cells.
    pub positions: Option<(&'a str, &'a str)>,
    pub position: Position,
    /// The lit colour: on, or moving while it travels.
    pub lit: Rgb,
    /// How bright a moving control's light is in this frame, 0..1; it pulses while it travels.
    pub intensity: f32,
    pub label_color: Rgb,
    pub label_size: TextSize,
    pub lever: LeverStyle,
    /// The label heads the key at the standard spot; otherwise the panel carries it.
    pub spot: bool,
}

const LEFT: f32 = 12.0;
const RIGHT: f32 = 132.0;
const DARK: Rgb = Rgb(0x14, 0x1d, 0x2a);
const RIM: Rgb = Rgb(0x3a, 0x4a, 0x5e);

impl Plate<'_> {
    fn glow(&self) -> Option<Rgb> {
        match self.position {
            Position::On => Some(self.lit),
            Position::Moving(_) => Some(self.lit),
            _ => None,
        }
    }

    fn dim(&self) -> bool {
        self.position == Position::Unknown
    }
}

/// Draws `plate` as `panel`; returns nothing because the caller finishes the document.
pub fn draw(svg: &mut Svg, panel: Panel, plate: &Plate<'_>) {
    svg.define(
        r#"<filter id="sw-glow" x="-50%" y="-50%" width="200%" height="200%"><feGaussianBlur stdDeviation="3"/></filter>"#,
    );
    if plate.spot && !plate.label.is_empty() {
        let top = spot(svg, plate);
        let plate = &Plate {
            label: "",
            ..*plate
        };
        match panel {
            Panel::Button => button(svg, plate, top),
            Panel::Slide => slide(svg, plate, top),
            Panel::Rocker => rocker(svg, plate, top),
            Panel::Indicator => indicator(svg, plate, top),
            Panel::Lever => lever(svg, plate, top),
        }
        return;
    }
    // A lever with named positions has no room for its label, so the label heads the key.
    let named = Plate {
        header: plate.header.map(|_| plate.label),
        ..*plate
    };
    let top = if panel == Panel::Lever && plate.positions.is_some() {
        header(svg, &named, plate.label_size)
    } else {
        header(svg, plate, TextSize::Auto)
    };
    match panel {
        Panel::Button => button(svg, plate, top),
        Panel::Slide => slide(svg, plate, top),
        Panel::Rocker => rocker(svg, plate, top),
        Panel::Indicator => indicator(svg, plate, top),
        Panel::Lever => lever(svg, plate, top),
    }
}

/// The label at the standard spot, the header on its row to the right; returns the first free y.
fn spot(svg: &mut Svg, plate: &Plate<'_>) -> f32 {
    let right = SIZE - scale::SPOT_X;
    let tag = plate
        .header
        .filter(|text| !text.is_empty())
        .map(|text| fit(text, Slot::new(48.0, 14.0, 9.0)));
    let start = tag.as_ref().map_or(right, |tag| {
        right - super::font::width(&tag.text, tag.size) - 6.0
    });
    let full = scale::Spot::fit(plate.label, plate.label_size);
    let label = scale::Spot::fit_on(
        plate.label,
        plate.label_size,
        start - scale::SPOT_X,
        full.baseline,
    );
    let colour = if plate.dim() {
        Theme::current().get(Role::Absent)
    } else {
        plate.label_color
    };
    label.draw(svg, colour, None);
    if let Some(tag) = tag {
        svg.text(
            right,
            label.baseline,
            tag.size,
            colour,
            Anchor::End,
            &tag.text,
            None,
        );
    }
    label.baseline + 6.0
}

/// The header and its rule; returns the first free y below it.
fn header(svg: &mut Svg, plate: &Plate<'_>, size: TextSize) -> f32 {
    let Some(text) = plate.header.filter(|text| !text.is_empty()) else {
        return 14.0;
    };
    let fitted = fit(text, scale::slot(size, Slot::new(84.0, 27.0, 12.0), 84.0));
    svg.text(
        LEFT,
        31.0,
        fitted.size,
        plate.label_color,
        Anchor::Start,
        &fitted.text,
        None,
    );
    let end = LEFT + super::font::width(&fitted.text, fitted.size) + 6.0;
    if end < RIGHT - 8.0 {
        svg.raw(&format!(
            r#"<path d="M{} 22H{RIGHT}" stroke="{}" stroke-width="1.5" stroke-linecap="round" opacity="0.7"/>"#,
            n(end),
            plate.label_color
        ));
    }
    40.0
}

#[allow(clippy::too_many_arguments)] // a rectangle and its light
fn lit_rect(svg: &mut Svg, x: f32, y: f32, w: f32, h: f32, rx: f32, color: Rgb, intensity: f32) {
    let rect = format!(
        r#"x="{}" y="{}" width="{}" height="{}" rx="{}""#,
        n(x),
        n(y),
        n(w),
        n(h),
        n(rx)
    );
    svg.raw(&format!(
        r#"<rect {rect} fill="{DARK}"/><g opacity="{}"><rect {rect} fill="{color}" opacity="0.8" filter="url(#sw-glow)"/><rect {rect} fill="{color}"/></g>"#,
        n(intensity)
    ));
}

fn label(svg: &mut Svg, plate: &Plate<'_>, x: f32, baseline: f32, auto: Slot, anchor: Anchor) {
    let theme = Theme::current();
    let fitted = fit(plate.label, label_slot(plate, auto));
    let color = if plate.dim() {
        theme.get(Role::Absent)
    } else {
        theme.get(Role::Value)
    };
    svg.text(x, baseline, fitted.size, color, anchor, &fitted.text, None);
}

fn label_slot(plate: &Plate<'_>, auto: Slot) -> Slot {
    scale::slot(plate.label_size, auto, auto.width)
}

fn button(svg: &mut Svg, plate: &Plate<'_>, top: f32) {
    let bar = (50.0, top + 6.0, 44.0, 7.0);
    match plate.glow() {
        Some(color) => lit_rect(svg, bar.0, bar.1, bar.2, bar.3, 3.5, color, plate.intensity),
        None => svg.rect(bar.0, bar.1, bar.2, bar.3, 3.5, &RIM.to_string(), 0.8),
    }
    let (y, h) = (top + 24.0, 122.0 - (top + 24.0));
    svg.define(&format!(
        r#"<linearGradient id="sw-cap" x1="0" y1="0" x2="0" y2="1"><stop offset="0" stop-color="{}"/><stop offset="1" stop-color="{}"/></linearGradient>"#,
        RIM.mix(DARK, 0.45),
        DARK.mix(Rgb(0, 0, 0), 0.15)
    ));
    svg.raw(&format!(
        r#"<rect x="26" y="{}" width="92" height="{}" rx="7" fill="{}"/><rect x="26" y="{}" width="92" height="{}" rx="7" fill="url(#sw-cap)" stroke="{}" stroke-width="1"/><path d="M33 {}H111" stroke="{}" stroke-width="1.5" stroke-linecap="round" opacity="0.6"/>"#,
        n(y + 4.0),
        n(h),
        DARK.mix(Rgb(0, 0, 0), 0.6),
        n(y),
        n(h),
        DARK.mix(Rgb(0, 0, 0), 0.4),
        n(y + 1.5),
        RIM
    ));
    let auto = Slot::new(80.0, (h * 0.6).min(36.0), 12.0);
    let slot = label_slot(plate, auto);
    match plate.glow() {
        Some(color) => {
            let fitted = fit(plate.label, slot);
            svg.text(
                72.0,
                y + h / 2.0 + fitted.size * 0.36,
                fitted.size,
                color,
                Anchor::Middle,
                &fitted.text,
                None,
            );
        }
        None => label(
            svg,
            plate,
            72.0,
            y + h / 2.0 + slot.nominal * 0.36,
            auto,
            Anchor::Middle,
        ),
    }
}

fn slide(svg: &mut Svg, plate: &Plate<'_>, top: f32) {
    label(
        svg,
        plate,
        72.0,
        top + 46.0,
        Slot::new(120.0, 38.0, 16.0),
        Anchor::Middle,
    );
    let (x, w, h) = (26.0, 92.0, 26.0);
    let y = if plate.label.is_empty() {
        (top + 136.0) / 2.0 - h / 2.0
    } else {
        98.0
    };
    let (track, edge) = match plate.position {
        Position::On => (plate.lit.mix(DARK, 0.55), plate.lit),
        _ => (DARK, RIM),
    };
    let dash = if plate.dim() {
        r#" stroke-dasharray="4 4""#
    } else {
        ""
    };
    svg.raw(&format!(
        r#"<rect x="{}" y="{}" width="{}" height="{}" rx="13" fill="{track}" stroke="{edge}" stroke-width="2"{dash}/>"#,
        n(x),
        n(y),
        n(w),
        n(h)
    ));
    let thumb = match plate.position {
        Position::On => Some(x + w - 13.0),
        Position::Off => Some(x + 13.0),
        Position::Moving(_) => Some(x + w / 2.0),
        Position::Unknown => None,
    };
    if let Some(cx) = thumb {
        let fill = plate.glow().unwrap_or(Rgb(0x8f, 0x9d, 0xad));
        if plate.glow().is_some() {
            svg.raw(&format!(
                r#"<circle cx="{}" cy="{}" r="10" fill="{fill}" opacity="0.8" filter="url(#sw-glow)"/>"#,
                n(cx),
                n(y + h / 2.0)
            ));
        }
        svg.raw(&format!(
            r#"<circle cx="{}" cy="{}" r="9" fill="{fill}"/>"#,
            n(cx),
            n(y + h / 2.0)
        ));
    }
}

fn rocker(svg: &mut Svg, plate: &Plate<'_>, top: f32) {
    let theme = Theme::current();
    let w = if plate.positions.is_some() {
        42.0
    } else {
        34.0
    };
    let x = if plate.label.is_empty() {
        72.0 - w / 2.0
    } else {
        128.0 - w
    };
    let (y0, y1) = (top, 126.0);
    let seam = (y0 + y1) / 2.0;
    svg.define(&format!(
        r#"<linearGradient id="sw-rk-top" x1="0" y1="0" x2="0" y2="1"><stop offset="0" stop-color="{}"/><stop offset="1" stop-color="{}"/></linearGradient><linearGradient id="sw-rk-bottom" x1="0" y1="0" x2="0" y2="1"><stop offset="0" stop-color="{}"/><stop offset="1" stop-color="{}"/></linearGradient>"#,
        RIM.mix(Rgb(0xff, 0xff, 0xff), 0.15),
        DARK.mix(RIM, 0.35),
        DARK.mix(RIM, 0.35),
        RIM.mix(Rgb(0xff, 0xff, 0xff), 0.15),
    ));
    svg.raw(&format!(
        r#"<rect x="{}" y="{}" width="{}" height="{}" rx="8" fill="{}" stroke="{RIM}" stroke-width="1"/>"#,
        n(x - 4.0),
        n(y0 - 4.0),
        n(w + 8.0),
        n(y1 - y0 + 8.0),
        DARK.mix(BLACK, 0.6)
    ));
    let pressed_up = match plate.position {
        Position::On => Some(true),
        Position::Off => Some(false),
        Position::Moving(up) => Some(up),
        Position::Unknown => None,
    };
    for (stands, y, h) in [
        (Position::On, y0, seam - y0),
        (Position::Off, seam, y1 - seam),
    ] {
        let upper = stands == Position::On;
        let active = pressed_up == Some(upper);
        let raised = pressed_up.is_some() && !active;
        let fill = if raised {
            if upper {
                "url(#sw-rk-top)".to_owned()
            } else {
                "url(#sw-rk-bottom)".to_owned()
            }
        } else {
            DARK.mix(BLACK, 0.2).to_string()
        };
        svg.raw(&format!(
            r#"<rect x="{}" y="{}" width="{}" height="{}" rx="5" fill="{fill}"/>"#,
            n(x),
            n(y),
            n(w),
            n(h)
        ));
        if raised {
            let edge = if upper { y + 1.5 } else { y + h - 1.5 };
            svg.raw(&format!(
                r#"<path d="M{} {}H{}" stroke="{}" stroke-width="1.5" stroke-linecap="round" opacity="0.7"/>"#,
                n(x + 5.0),
                n(edge),
                n(x + w - 5.0),
                METAL
            ));
        } else if active {
            let edge = if upper { y + 2.0 } else { y + h - 2.0 };
            svg.raw(&format!(
                r#"<path d="M{} {}H{}" stroke="{}" stroke-width="3" stroke-linecap="round" opacity="0.8"/>"#,
                n(x + 3.0),
                n(edge),
                n(x + w - 3.0),
                BLACK
            ));
        }
        let word = plate
            .positions
            .map(|(up, down)| if upper { up } else { down });
        let window_y = if word.is_some() {
            y + h * 0.68
        } else {
            y + h / 2.0 - 3.0
        };
        let window = (x + 7.0, window_y, w - 14.0, 6.0);
        match (active, plate.glow()) {
            (true, Some(color)) => lit_rect(
                svg,
                window.0,
                window.1,
                window.2,
                window.3,
                3.0,
                color,
                plate.intensity,
            ),
            _ => svg.rect(
                window.0,
                window.1,
                window.2,
                window.3,
                3.0,
                &DARK.mix(BLACK, 0.5).to_string(),
                1.0,
            ),
        }
        if let Some(word) = word {
            let fitted = fit(word, Slot::new(w - 6.0, 14.0, 7.0));
            let color = if active {
                theme.get(Role::Value)
            } else {
                theme.get(Role::Label)
            };
            svg.text(
                x + w / 2.0,
                y + h * 0.42 + fitted.size * 0.36,
                fitted.size,
                color,
                Anchor::Middle,
                &fitted.text,
                None,
            );
        }
    }
    svg.raw(&format!(
        r#"<path d="M{} {}H{}" stroke="{}" stroke-width="1.5"/>"#,
        n(x),
        n(seam),
        n(x + w),
        BLACK
    ));
    lamp(svg, plate, LEFT + 14.0, top + 16.0, 12.0);
    label(
        svg,
        plate,
        LEFT,
        122.0,
        Slot::new(x - LEFT - 10.0, 34.0, 14.0),
        Anchor::Start,
    );
}

fn indicator(svg: &mut Svg, plate: &Plate<'_>, top: f32) {
    let theme = Theme::current();
    let bottom = if plate.label.is_empty() { 126.0 } else { 90.0 };
    let (y, h) = (top, bottom - top);
    let radius = 12.0;
    match plate.glow() {
        Some(color) => lit_rect(svg, 12.0, y, 120.0, h, radius, color, plate.intensity),
        None => svg.raw(&format!(
            r#"<rect x="12" y="{}" width="120" height="{}" rx="{radius}" fill="{DARK}" stroke="{RIM}" stroke-width="2"/>"#,
            n(y),
            n(h)
        )),
    }
    if !plate.word.is_empty() {
        let size = (h * 0.5).min(32.0);
        let fitted = fit(plate.word, Slot::new(108.0, size, 12.0));
        let color = if plate.glow().is_some() && plate.intensity > 0.5 {
            theme.get(Role::Face)
        } else if plate.dim() {
            theme.get(Role::Absent)
        } else {
            theme.get(Role::Label)
        };
        svg.text(
            72.0,
            y + h / 2.0 + fitted.size * 0.36,
            fitted.size,
            color,
            Anchor::Middle,
            &fitted.text,
            None,
        );
    }
    label(
        svg,
        plate,
        72.0,
        126.0,
        Slot::new(124.0, 30.0, 14.0),
        Anchor::Middle,
    );
}

const METAL: Rgb = Rgb(0xc9, 0xd3, 0xde);
const SHADE: Rgb = Rgb(0x5a, 0x66, 0x74);
const BLACK: Rgb = Rgb(0, 0, 0);

/// Where a lever's control is drawn: its column, its travel and where the handle stands.
struct Travel {
    x: f32,
    y0: f32,
    y1: f32,
    pivot: f32,
    /// The handle's far end; `None` when the state is unknown.
    end: Option<f32>,
}

fn lever(svg: &mut Svg, plate: &Plate<'_>, top: f32) {
    let theme = Theme::current();
    let (x, y0, y1) = (34.0, top + 2.0, 128.0);
    let pivot = (y0 + y1) / 2.0;
    let reach = (y1 - y0) / 2.0
        - match plate.lever {
            LeverStyle::Slider => 10.0,
            _ => 16.0,
        };
    let end = match plate.position {
        Position::On => Some(pivot - reach),
        Position::Off => Some(pivot + reach),
        Position::Moving(up) => Some(if up {
            pivot - reach / 2.0
        } else {
            pivot + reach / 2.0
        }),
        Position::Unknown => None,
    };
    let travel = Travel {
        x,
        y0,
        y1,
        pivot,
        end,
    };
    metal(svg);
    match plate.lever {
        LeverStyle::Toggle => toggle_lever(svg, &travel),
        LeverStyle::Guarded => {
            toggle_lever(svg, &travel);
            guard(svg, &travel);
        }
        LeverStyle::Slider => slider_lever(svg, &travel),
        LeverStyle::Gear => gear_lever(svg, &travel),
        LeverStyle::Digital => digital_lever(svg, plate, &travel),
    }
    match plate.positions {
        Some((up, down)) => {
            for (word, baseline, here) in [
                (up, top + 26.0, plate.position == Position::On),
                (down, 122.0, plate.position == Position::Off),
            ] {
                let fitted = fit(word, Slot::new(70.0, 28.0, 12.0));
                let color = match (here, plate.glow()) {
                    (true, Some(color)) => color,
                    (true, None) => theme.get(Role::Value),
                    (false, _) => theme.get(Role::Absent),
                };
                svg.text(
                    60.0,
                    baseline,
                    fitted.size,
                    color,
                    Anchor::Start,
                    &fitted.text,
                    None,
                );
            }
        }
        None if plate.label.is_empty() => lamp(svg, plate, 100.0, pivot, 14.0),
        None => {
            lamp(svg, plate, 100.0, top + 24.0, 14.0);
            label(
                svg,
                plate,
                132.0,
                122.0,
                Slot::new(72.0, 34.0, 14.0),
                Anchor::End,
            );
        }
    }
}

fn metal(svg: &mut Svg) {
    svg.define(&format!(
        r#"<linearGradient id="sw-plate" x1="0" y1="0" x2="0" y2="1"><stop offset="0" stop-color="{}"/><stop offset="1" stop-color="{}"/></linearGradient><linearGradient id="sw-bat" x1="0" y1="0" x2="1" y2="0"><stop offset="0" stop-color="{SHADE}"/><stop offset="0.45" stop-color="{METAL}"/><stop offset="1" stop-color="{SHADE}"/></linearGradient><linearGradient id="sw-grip" x1="0" y1="0" x2="0" y2="1"><stop offset="0" stop-color="{METAL}"/><stop offset="1" stop-color="{SHADE}"/></linearGradient><radialGradient id="sw-ball" cx="0.35" cy="0.3" r="0.75"><stop offset="0" stop-color="{}"/><stop offset="0.5" stop-color="{METAL}"/><stop offset="1" stop-color="{SHADE}"/></radialGradient><radialGradient id="sw-nut" cx="0.4" cy="0.35" r="0.7"><stop offset="0" stop-color="{METAL}"/><stop offset="1" stop-color="{}"/></radialGradient>"#,
        RIM.mix(DARK, 0.4),
        DARK.mix(BLACK, 0.2),
        Rgb(0xff, 0xff, 0xff),
        SHADE.mix(BLACK, 0.4),
    ));
}

fn slot(svg: &mut Svg, t: &Travel, width: f32) {
    svg.raw(&format!(
        r#"<rect x="{}" y="{}" width="{}" height="{}" rx="{}" fill="{}" stroke="{RIM}" stroke-width="1"/>"#,
        n(t.x - width / 2.0),
        n(t.y0 + 4.0),
        n(width),
        n(t.y1 - t.y0 - 8.0),
        n(width / 2.0),
        DARK.mix(BLACK, 0.6)
    ));
}

fn toggle_lever(svg: &mut Svg, t: &Travel) {
    let x = t.x;
    svg.raw(&format!(
        r#"<rect x="{}" y="{}" width="40" height="{}" rx="6" fill="url(#sw-plate)" stroke="{}" stroke-width="1"/>"#,
        n(x - 20.0),
        n(t.y0),
        n(t.y1 - t.y0),
        DARK.mix(BLACK, 0.5)
    ));
    for screw in [t.y0 + 7.0, t.y1 - 7.0] {
        svg.raw(&format!(
            r#"<circle cx="{x}" cy="{}" r="3" fill="{SHADE}"/><path d="M{} {}h4" stroke="{DARK}" stroke-width="1"/>"#,
            n(screw),
            n(x - 2.0),
            n(screw),
        ));
    }
    svg.raw(&format!(
        r#"<circle cx="{x}" cy="{}" r="13" fill="{}"/><circle cx="{x}" cy="{}" r="11" fill="url(#sw-nut)"/><circle cx="{x}" cy="{}" r="6" fill="{}"/>"#,
        n(t.pivot + 1.5),
        DARK.mix(BLACK, 0.6),
        n(t.pivot),
        n(t.pivot),
        SHADE.mix(BLACK, 0.5)
    ));
    if let Some(end) = t.end {
        let side = if end < t.pivot { 1.0 } else { -1.0 };
        svg.raw(&format!(
            r#"<path d="M{} {}L{} {}L{} {}L{} {}Z" fill="url(#sw-bat)"/><circle cx="{x}" cy="{}" r="8" fill="url(#sw-ball)"/>"#,
            n(x - 4.5),
            n(t.pivot),
            n(x - 3.0),
            n(end + side * 4.0),
            n(x + 3.0),
            n(end + side * 4.0),
            n(x + 4.5),
            n(t.pivot),
            n(end)
        ));
    }
}

/// A red wire guard looped over the up position, like a cover over a critical switch.
fn guard(svg: &mut Svg, t: &Travel) {
    const RED: Rgb = Rgb(0xd6, 0x45, 0x41);
    let (left, right, top) = (t.x - 15.0, t.x + 15.0, t.y0 + 10.0);
    let loop_path = format!(
        "M{} {}V{}A15 15 0 0 1 {} {}V{}",
        n(left),
        n(t.pivot),
        n(top + 15.0),
        n(right),
        n(top + 15.0),
        n(t.pivot)
    );
    svg.raw(&format!(
        r#"<path d="{loop_path}" fill="none" stroke="{}" stroke-width="5" transform="translate(0 1.5)"/><path d="{loop_path}" fill="none" stroke="{RED}" stroke-width="3.5" stroke-linecap="round"/><path d="{loop_path}" fill="none" stroke="{}" stroke-width="1" opacity="0.6"/>"#,
        DARK.mix(BLACK, 0.6),
        RED.mix(Rgb(0xff, 0xff, 0xff), 0.45)
    ));
}

/// A T-handle in a slot with detents, like a flap or throttle lever.
fn slider_lever(svg: &mut Svg, t: &Travel) {
    let x = t.x;
    slot(svg, t, 8.0);
    for detent in [t.y0 + 10.0, t.pivot, t.y1 - 10.0] {
        svg.raw(&format!(
            r#"<path d="M{} {}H{}" stroke="{RIM}" stroke-width="2" stroke-linecap="round"/>"#,
            n(x - 18.0),
            n(detent),
            n(x - 10.0)
        ));
    }
    if let Some(y) = t.end {
        svg.raw(&format!(
            r#"<rect x="{}" y="{}" width="32" height="14" rx="4" fill="{}"/><rect x="{}" y="{}" width="32" height="14" rx="4" fill="url(#sw-grip)"/><path d="M{} {}H{}" stroke="{}" stroke-width="2" stroke-linecap="round"/>"#,
            n(x - 16.0),
            n(y - 5.0),
            DARK.mix(BLACK, 0.6),
            n(x - 16.0),
            n(y - 7.0),
            n(x - 10.0),
            n(y),
            n(x + 10.0),
            SHADE.mix(BLACK, 0.3)
        ));
    }
}

/// A lever in a slot ending in a wheel, like a landing gear handle.
fn gear_lever(svg: &mut Svg, t: &Travel) {
    let x = t.x;
    slot(svg, t, 10.0);
    if let Some(end) = t.end {
        let toward = if end < t.pivot { 1.0 } else { -1.0 };
        svg.raw(&format!(
            r#"<path d="M{x} {}V{}" stroke="{SHADE}" stroke-width="7" stroke-linecap="round"/><path d="M{} {}V{}" stroke="{METAL}" stroke-width="2.5" stroke-linecap="round"/><circle cx="{x}" cy="{}" r="15" fill="{}"/><circle cx="{x}" cy="{}" r="14" fill="{}" stroke="{}" stroke-width="3.5" stroke-dasharray="2.5 2"/><circle cx="{x}" cy="{}" r="7" fill="url(#sw-ball)"/>"#,
            n(t.pivot),
            n(end + toward * 10.0),
            n(x - 1.0),
            n(t.pivot),
            n(end + toward * 10.0),
            n(end + 1.5),
            DARK.mix(BLACK, 0.7),
            n(end),
            Rgb(0x22, 0x26, 0x2c),
            Rgb(0x3a, 0x40, 0x48),
            n(end)
        ));
    }
}

/// A flat glowing slot with a lit tip.
fn digital_lever(svg: &mut Svg, plate: &Plate<'_>, t: &Travel) {
    let x = t.x;
    svg.raw(&format!(
        r#"<rect x="{}" y="{}" width="22" height="{}" rx="11" fill="{DARK}" stroke="{RIM}" stroke-width="2"/><circle cx="{x}" cy="{}" r="6" fill="{RIM}"/>"#,
        n(x - 11.0),
        n(t.y0),
        n(t.y1 - t.y0),
        n(t.pivot)
    ));
    if let Some(end) = t.end {
        svg.raw(&format!(
            r#"<path d="M{x} {} V{}" stroke="{METAL}" stroke-width="7" stroke-linecap="round"/>"#,
            n(t.pivot),
            n(end),
        ));
        let tip = plate.glow().unwrap_or(Rgb(0x8f, 0x9d, 0xad));
        if plate.glow().is_some() {
            svg.raw(&format!(
                r#"<circle cx="{x}" cy="{}" r="11" fill="{tip}" opacity="{}" filter="url(#sw-glow)"/>"#,
                n(end),
                n(0.8 * plate.intensity)
            ));
        }
        svg.raw(&format!(
            r#"<circle cx="{x}" cy="{}" r="9" fill="{tip}"/>"#,
            n(end)
        ));
    }
}

fn lamp(svg: &mut Svg, plate: &Plate<'_>, x: f32, y: f32, radius: f32) {
    match plate.glow() {
        Some(color) => svg.raw(&format!(
            r#"<circle cx="{}" cy="{}" r="{}" fill="{DARK}"/><g opacity="{}"><circle cx="{}" cy="{}" r="{}" fill="{color}" opacity="0.8" filter="url(#sw-glow)"/><circle cx="{}" cy="{}" r="{}" fill="{color}"/></g>"#,
            n(x),
            n(y),
            n(radius),
            n(plate.intensity),
            n(x),
            n(y),
            n(radius + 1.0),
            n(x),
            n(y),
            n(radius)
        )),
        None => svg.raw(&format!(
            r#"<circle cx="{}" cy="{}" r="{}" fill="{DARK}" stroke="{RIM}" stroke-width="1.5"/>"#,
            n(x),
            n(y),
            n(radius)
        )),
    }
}
