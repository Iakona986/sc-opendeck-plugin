//! The Ship Status key: one vital of the seated ship, drawn in the display its settings pick.

use serde_json::Value as Json;

use crate::keys::quantum_drive::{self, draw_loop, line, sunk, Loop, MOTION_STEPS};
use crate::keys::ship::{
    face_level, glyph, glyph_outline, keys, Level, Shields, ShipView, Tank, FACE_DIM, FUEL_LOW,
};
use crate::keys::KeyInstance;
use crate::outbound::{DrainClass, KeyUpdate};
use crate::render::fit::{self, Slot};
use crate::render::font::Face as FontFace;
use crate::render::gauge::TextSize;
use crate::render::label::{self, Room};
use crate::render::svg::{n, Anchor, Svg};
use crate::render::{art, Layer};
use crate::style::{self, palette, Face, FaceKind, Rgb, Role, Shade, Theme};
use crate::tick::RenderContext;

const LEFT: f32 = 14.0;
const RIGHT: f32 = 130.0;
const MID: f32 = 72.0;
const HEAD_RIGHT: f32 = 124.0;
const HEAD_BASELINE: f32 = 34.0;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub enum Vital {
    #[default]
    Ship,
    Shields,
    Hull,
    Defence,
    Fuel,
    Hydrogen,
    Quantum,
}

impl Vital {
    const ALL: [(&'static str, Vital); 7] = [
        ("", Vital::Ship),
        ("shields", Vital::Shields),
        ("hull", Vital::Hull),
        ("defence", Vital::Defence),
        ("fuel", Vital::Fuel),
        ("h2", Vital::Hydrogen),
        ("qt", Vital::Quantum),
    ];

    /// The header word.
    #[must_use]
    pub fn label(self) -> &'static str {
        match self {
            Vital::Ship => "SHIP",
            Vital::Shields => "SHLD",
            Vital::Hull => "HULL",
            Vital::Defence => "DEF",
            Vital::Fuel => "FUEL",
            Vital::Hydrogen => "H2",
            Vital::Quantum => "QT",
        }
    }

    /// The displays this vital has a picture for; the first is its default.
    #[must_use]
    pub fn displays(self) -> &'static [Display] {
        match self {
            Vital::Ship => &[Display::Summary, Display::Name, Display::Rings],
            Vital::Shields => &[Display::Faces, Display::PerFace, Display::Cross],
            Vital::Hull => &[Display::Digits],
            Vital::Defence => &[Display::Hornet],
            Vital::Fuel => &[Display::Tanks, Display::TwinArcs, Display::Split],
            Vital::Hydrogen | Vital::Quantum => &[
                Display::EmptyFull,
                Display::Cells,
                Display::Sight,
                Display::Liquid,
                Display::Dots,
                Display::Wedges,
            ],
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Display {
    Summary,
    Name,
    Rings,
    Faces,
    PerFace,
    Cross,
    Digits,
    Hornet,
    Tanks,
    TwinArcs,
    Split,
    EmptyFull,
    Cells,
    Sight,
    Liquid,
    Dots,
    Wedges,
}

impl Display {
    /// The `ss_display` value that picks this display; `""` is each vital's first.
    #[must_use]
    pub fn id(self) -> &'static str {
        match self {
            Display::Summary
            | Display::Faces
            | Display::Digits
            | Display::Hornet
            | Display::Tanks
            | Display::EmptyFull => "",
            Display::Name => "name",
            Display::Rings => "rings",
            Display::PerFace => "per_face",
            Display::Cross => "cross",
            Display::TwinArcs => "twin_arcs",
            Display::Split => "split",
            Display::Cells => "cells",
            Display::Sight => "sight",
            Display::Liquid => "liquid",
            Display::Dots => "dots",
            Display::Wedges => "wedges",
        }
    }
}

/// The display `wanted` names for `vital`, or the vital's first when it has no such picture.
#[must_use]
pub fn display_for(vital: Vital, wanted: &str) -> Display {
    let displays = vital.displays();
    displays
        .iter()
        .copied()
        .find(|display| display.id() == wanted)
        .unwrap_or(displays[0])
}

#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct ShipStyle {
    pub vital: Vital,
    pub display: Display,
    pub frame: bool,
    pub color: Rgb,
    pub label_show: bool,
    pub label_size: TextSize,
    pub label: Option<String>,
    pub label_color: Rgb,
    pub font: FontFace,
}

impl ShipStyle {
    #[must_use]
    pub fn from_settings(settings: &Json) -> Self {
        use crate::render::gauge::keys as gauge_keys;
        let wanted = style::text(settings, keys::VITAL).unwrap_or_default();
        let vital = Vital::ALL
            .iter()
            .find(|(id, _)| *id == wanted)
            .map_or(Vital::Ship, |(_, vital)| *vital);
        Self {
            vital,
            display: display_for(
                vital,
                style::text(settings, keys::DISPLAY).unwrap_or_default(),
            ),
            frame: style::flag(settings, keys::FRAME, true),
            color: style::color(settings, keys::COLOR, Shade::Role(Role::Accent)),
            label_show: style::flag(settings, gauge_keys::LABEL_SHOW, true),
            label_size: label::setting(settings),
            label: style::text(settings, gauge_keys::LABEL_TEXT)
                .filter(|text| !text.trim().is_empty())
                .map(str::to_owned),
            label_color: style::color(settings, gauge_keys::LABEL_COLOR, Shade::Role(Role::Label)),
            font: style::text(settings, gauge_keys::VALUE_FONT)
                .and_then(FontFace::parse)
                .unwrap_or(FontFace::Condensed),
        }
    }

    fn label(&self) -> &str {
        self.label.as_deref().unwrap_or(self.vital.label())
    }
}

/// The action a press fires; `None`, the default, does nothing.
#[must_use]
pub fn press_action(settings: &Json) -> Option<&str> {
    style::text(settings, keys::PRESS).filter(|action| *action != "none")
}

/// The colour a level paints its value in; calm is `calm`.
#[must_use]
pub fn level_color(level: Level, calm: Rgb) -> Rgb {
    let theme = Theme::current();
    match level {
        Level::Calm => calm,
        Level::Low => palette::WARN,
        Level::Critical => theme.get(Role::Danger),
    }
}

/// A ratio as whole percent, `--` when absent.
#[must_use]
pub fn percent(value: Option<f32>) -> String {
    value.map_or_else(
        || "--".to_owned(),
        |ratio| {
            #[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)] // 0..=100
            let whole = (ratio.clamp(0.0, 1.0) * 100.0).round() as u32;
            whole.to_string()
        },
    )
}

/// The worst level the key's vital is in, and whether shields are recharging on it.
#[must_use]
pub fn vital_level(vital: Vital, view: &ShipView) -> Level {
    let worst = |levels: &[Level]| {
        levels
            .iter()
            .copied()
            .max_by_key(|level| match level {
                Level::Calm => 0,
                Level::Low => 1,
                Level::Critical => 2,
            })
            .unwrap_or_default()
    };
    match vital {
        Vital::Ship => worst(&[
            view.shields_level(),
            view.hull_level(),
            view.hydrogen_level(),
            view.quantum_level(),
        ]),
        Vital::Shields => view.shields_level(),
        Vital::Hull => view.hull_level(),
        Vital::Defence => worst(&[view.shields_level(), view.hull_level()]),
        Vital::Fuel => worst(&[view.hydrogen_level(), view.quantum_level()]),
        Vital::Hydrogen => view.hydrogen_level(),
        Vital::Quantum => view.quantum_level(),
    }
}

fn recharges(vital: Vital) -> bool {
    matches!(vital, Vital::Ship | Vital::Shields | Vital::Defence)
}

/// The tag at the top right: `%`, or the word for the state the vital is in.
#[must_use]
pub fn tag(vital: Vital, view: &ShipView, stale: bool) -> (String, Level) {
    if stale {
        return ("STALE".to_owned(), Level::Calm);
    }
    let level = vital_level(vital, view);
    let shields_down = view.shields.as_ref().is_some_and(super::Shields::down);
    let face_low = || {
        view.shields
            .as_ref()
            .and_then(super::Shields::weakest)
            .filter(|(_, ratio)| *ratio < super::FACE_LOW)
            .map(|(letter, _)| format!("{letter} LOW"))
    };
    let word = match (vital, level) {
        (_, Level::Calm) if recharges(vital) && view.recharging => "REGEN".to_owned(),
        (_, Level::Calm) => "%".to_owned(),
        (Vital::Ship, _) => {
            let rows = [
                ("SHD", view.shields_level()),
                ("HULL", view.hull_level()),
                ("H2", view.hydrogen_level()),
                ("QT", view.quantum_level()),
            ];
            rows.iter()
                .find(|(_, row)| *row == level)
                .map_or("%", |(word, _)| word)
                .to_owned()
        }
        (Vital::Shields | Vital::Defence, _) if shields_down => "DOWN".to_owned(),
        (Vital::Shields | Vital::Defence, Level::Low) if view.hull_level() != Level::Low => {
            face_low().unwrap_or_else(|| "LOW".to_owned())
        }
        (_, Level::Low) => "LOW".to_owned(),
        (_, Level::Critical) => "CRIT".to_owned(),
    };
    (word, level)
}

/// How the picture moves: still, blinking or breathing on a critical, chasing while recharging.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub struct Motion {
    /// A critical value shows this half of its blink.
    pub blink_on: bool,
    /// The breath or chase step, `0..MOTION_STEPS`.
    pub step: u64,
}

#[must_use]
pub fn motion(vital: Vital, view: &ShipView, tick: u64, blink_on: bool) -> Motion {
    let level = vital_level(vital, view);
    if level == Level::Critical {
        return Motion {
            blink_on,
            step: tick % quantum_drive::BREATH_TICKS * MOTION_STEPS / quantum_drive::BREATH_TICKS,
        };
    }
    if level == Level::Calm && recharges(vital) && view.recharging {
        return Motion {
            blink_on: true,
            step: tick % MOTION_STEPS,
        };
    }
    Motion {
        blink_on: true,
        step: 0,
    }
}

#[must_use]
pub fn render(
    context: &str,
    key: &KeyInstance,
    ctx: &RenderContext<'_>,
    view: &ShipView,
    already_showing: impl FnOnce(&str) -> bool,
) -> Option<KeyUpdate> {
    let style = ShipStyle::from_settings(&key.settings);
    let face = Face::from_settings(&key.settings, ctx.dead, FaceKind::Drawn);
    let stale = ctx.stale && ctx.live;
    let moving = if stale {
        Motion {
            blink_on: true,
            step: 0,
        }
    } else {
        motion(style.vital, view, ctx.tick, ctx.phase.minor)
    };
    let shown = ShipView {
        flip: None,
        draining: if style.display == Display::Split {
            view.draining
        } else {
            None
        },
        ..view.clone() // clone: drops what the picture does not draw
    };
    let digest = format!(
        "ship{shown:?}\u{1f}{moving:?}\u{1f}{:x}\u{1f}{}{}",
        style::hash_of(&style),
        face.digest(),
        if stale {
            "~stale"
        } else {
            crate::render::stale::Veil::digest(ctx.veil())
        }
    );
    if already_showing(&digest) {
        return None;
    }
    let offline = !ctx.live;
    let image = draw(&style, &face, &shown, moving, stale, offline).ok()?;
    Some(KeyUpdate::new(
        DrainClass::Gauge,
        digest,
        vec![sd_protocol::Outbound::set_image(context, image)],
    ))
}

/// What every display draws with.
pub struct Pen<'a> {
    pub style: &'a ShipStyle,
    pub view: &'a ShipView,
    pub motion: Motion,
    pub stale: bool,
}

impl Pen<'_> {
    /// The colour a value at `level` is drawn in: alert colours, dimmed when stale, and the off
    /// half of a critical blink sunk into the face.
    #[must_use]
    pub fn ink(&self, level: Level, calm: Rgb) -> Rgb {
        let theme = Theme::current();
        let color = level_color(level, calm);
        let color = if self.stale {
            sunk(&theme, color, 0.5)
        } else {
            color
        };
        if level == Level::Critical && !self.motion.blink_on {
            sunk(&theme, color, 0.3)
        } else {
            color
        }
    }

    /// The colour of an absent value.
    #[must_use]
    pub fn absent(&self) -> Rgb {
        let theme = Theme::current();
        sunk(&theme, theme.get(Role::Absent), 0.8)
    }

    /// [`Pen::ink`] without the blink, for what stays lit while its mark blinks.
    #[must_use]
    pub fn steady(&self, level: Level, calm: Rgb) -> Rgb {
        let theme = Theme::current();
        let color = level_color(level, calm);
        if self.stale {
            sunk(&theme, color, 0.5)
        } else {
            color
        }
    }

    /// A value's mark (arc, cells, fill): the accent at its level, or absent.
    fn mark(&self, value: Option<f32>, level: Level) -> Rgb {
        value.map_or_else(|| self.absent(), |_| self.ink(level, self.style.color))
    }

    /// A value's number: bright at its level, or absent.
    fn number(&self, value: Option<f32>, level: Level) -> Rgb {
        let theme = Theme::current();
        value.map_or_else(
            || self.absent(),
            |_| self.ink(level, theme.get(Role::Value)),
        )
    }

    /// A word that names a value, alert only while the value is.
    fn word(&self, level: Level) -> Rgb {
        self.steady(level, self.style.label_color)
    }

    fn track(&self) -> Rgb {
        let theme = Theme::current();
        sunk(&theme, self.style.color, 0.25)
    }

    /// The shields are refilling and nothing worse is showing, so the weakest face marches.
    fn marching(&self) -> bool {
        !self.stale
            && recharges(self.style.vital)
            && self.view.recharging
            && vital_level(self.style.vital, self.view) == Level::Calm
    }

    /// A dash pattern that moves one step along per motion step.
    fn march(&self) -> String {
        #[allow(clippy::cast_precision_loss)] // below MOTION_STEPS
        let offset = -(self.motion.step as f32) * MARCH_PERIOD / MOTION_STEPS as f32;
        format!(
            r#" stroke-dasharray="{} {}" stroke-dashoffset="{}""#,
            n(MARCH_PERIOD * 0.6),
            n(MARCH_PERIOD * 0.4),
            n(offset)
        )
    }
}

const MARCH_PERIOD: f32 = 7.0;

fn head_room(style: &ShipStyle, present: bool) -> Room {
    let text = if present { style.label() } else { "SHIP" };
    if present && !style.label_show {
        return Room::grown(HEAD_BASELINE, 0.0);
    }
    Room::below_spot(text, style.label_size, HEAD_BASELINE)
}

fn header(svg: &mut Svg, pen: &Pen<'_>, room: &Room) {
    let theme = Theme::current();
    let (mut word, level) = tag(pen.style.vital, pen.view, pen.stale);
    if word == "%" && pen.style.display == Display::Rings {
        "HULL".clone_into(&mut word);
    }
    let tag_color = match level {
        Level::Calm if word == "REGEN" => theme.get(Role::Charge),
        Level::Calm => pen.style.label_color,
        _ => pen.ink(level, pen.style.label_color),
    };
    let baseline = room.baseline;
    room.header(svg, |svg| {
        let fitted = fit::fit_in(
            &word,
            Slot::new(48.0, 14.0, 9.0),
            FontFace::Condensed,
            false,
        );
        svg.text_in(
            HEAD_RIGHT,
            baseline,
            fitted.size,
            tag_color,
            Anchor::End,
            &fitted.text,
            None,
            FontFace::Condensed,
            false,
        );
        if pen.style.label_show {
            let start = HEAD_RIGHT - FontFace::Condensed.width(&fitted.text, fitted.size) - 6.0;
            label::Beside::fit(pen.style.label(), pen.style.label_size, start, baseline).draw(
                svg,
                pen.style.label_color,
                None,
            );
        }
    });
}

fn edge(pen: &Pen<'_>) -> Loop {
    let theme = Theme::current();
    if pen.stale {
        return Loop::Closed(sunk(&theme, theme.get(Role::Absent), 0.5), 1.0);
    }
    #[allow(clippy::cast_precision_loss)] // below MOTION_STEPS
    let motion = pen.motion.step as f32 / MOTION_STEPS as f32;
    match vital_level(pen.style.vital, pen.view) {
        Level::Critical => Loop::Closed(theme.get(Role::Danger), quantum_drive::breath(motion)),
        Level::Low => Loop::Closed(palette::WARN, 1.0),
        Level::Calm if recharges(pen.style.vital) && pen.view.recharging => {
            quantum_drive::working(theme.get(Role::Charge), 1.0)
        }
        Level::Calm => Loop::Closed(sunk(&theme, pen.style.color, 0.45), 1.0),
    }
}

fn draw(
    style: &ShipStyle,
    face: &Face,
    view: &ShipView,
    motion: Motion,
    stale: bool,
    offline: bool,
) -> Result<sd_protocol::ImageSource, crate::render::RenderError> {
    let svg = drawing(style, face, view, motion, stale);
    let background = face.background.as_deref().and_then(art::load_background);
    let layers: Vec<Layer<'_>> = background
        .as_deref()
        .map(Layer::opaque)
        .into_iter()
        .collect();
    // The stale picture is the key's own; only OFFLINE uses the shared overlay.
    svg.finish().png_image_veiled(
        &layers,
        offline.then_some(crate::render::stale::Veil::Offline),
    )
}

fn drawing(style: &ShipStyle, face: &Face, view: &ShipView, motion: Motion, stale: bool) -> Svg {
    let theme = Theme::current();
    let mut svg = Svg::new();
    svg.face(face, face.color);
    let pen = Pen {
        style,
        view,
        motion,
        stale,
    };
    let room = head_room(style, view.present);
    let drawn = if view.present {
        header(&mut svg, &pen, &room);
        match style.display {
            Display::Summary => summary(&mut svg, &pen),
            Display::Name => name(&mut svg, &pen),
            Display::Rings => rings(&mut svg, &pen),
            Display::Faces => faces(&mut svg, &pen),
            Display::PerFace => per_face(&mut svg, &pen),
            Display::Cross => cross(&mut svg, &pen),
            Display::Digits => digits(&mut svg, &pen),
            Display::Hornet => hornet(&mut svg, &pen),
            Display::Tanks => tanks(&mut svg, &pen),
            Display::TwinArcs => twin_arcs(&mut svg, &pen),
            Display::Split => split(&mut svg, &pen),
            Display::EmptyFull => empty_full(&mut svg, &pen),
            Display::Cells => cell_stack(&mut svg, &pen),
            Display::Sight => sight(&mut svg, &pen),
            Display::Liquid => liquid(&mut svg, &pen),
            Display::Dots => dots(&mut svg, &pen),
            Display::Wedges => wedges(&mut svg, &pen),
        }
        edge(&pen)
    } else {
        no_ship(&mut svg, &pen, &room);
        Loop::Closed(sunk(&theme, theme.get(Role::Absent), 0.5), 1.0)
    };
    room.end(&mut svg);
    if style.frame {
        #[allow(clippy::cast_precision_loss)] // below MOTION_STEPS
        let step = motion.step as f32 / MOTION_STEPS as f32;
        draw_loop(&mut svg, &drawn, step);
    }
    if face.tinted {
        svg.dead_tint_for(face);
    }
    svg
}

fn no_ship(svg: &mut Svg, pen: &Pen<'_>, room: &Room) {
    let theme = Theme::current();
    let soft = sunk(&theme, theme.get(Role::Absent), 0.7);
    room.header(svg, |svg| {
        label::Spot::fit("SHIP", pen.style.label_size).draw_centred(svg, soft, None);
    });
    line(
        svg,
        pen.style.font,
        MID,
        84.0,
        Slot::new(RIGHT - LEFT, 36.0, 16.0),
        soft,
        Anchor::Middle,
        "- -",
    );
    line(
        svg,
        FontFace::Condensed,
        MID,
        116.0,
        Slot::new(RIGHT - LEFT, 14.0, 10.0),
        soft,
        Anchor::Middle,
        "NO SHIP",
    );
}

/// A row of `cells` cells from `left` to `right`, the first `lit` of them filled.
#[allow(clippy::too_many_arguments)] // a bar and where it goes
pub fn cells(
    svg: &mut Svg,
    left: f32,
    right: f32,
    top: f32,
    height: f32,
    cells: u32,
    ratio: Option<f32>,
    lit: Rgb,
    track: Rgb,
) {
    let gap = 2.0;
    #[allow(clippy::cast_precision_loss)] // a handful of cells
    let width = (right - left - gap * (cells - 1) as f32) / cells as f32;
    #[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)] // 0..=cells
    let on = ratio.map_or(0, |ratio| {
        (ratio.clamp(0.0, 1.0) * cells as f32).round() as u32
    });
    for cell in 0..cells {
        #[allow(clippy::cast_precision_loss)] // a handful of cells
        let x = left + cell as f32 * (width + gap);
        let color = if cell < on { lit } else { track };
        svg.rect(x, top, width, height, 1.0, &color.to_string(), 1.0);
    }
}

/// SHIP / SUMMARY: SHD, HUL, H2, QT rows; five cells and the number each.
fn summary(svg: &mut Svg, pen: &Pen<'_>) {
    let theme = Theme::current();
    let view = pen.view;
    let rows = [
        (
            "SHD",
            view.shields.as_ref().map(|s| s.level),
            view.shields_level(),
        ),
        ("HUL", view.hull, view.hull_level()),
        ("H2", view.hydrogen, view.hydrogen_level()),
        ("QT", view.quantum, view.quantum_level()),
    ];
    let track = sunk(&theme, pen.style.color, 0.25);
    for (row, (word, value, level)) in rows.into_iter().enumerate() {
        #[allow(clippy::cast_precision_loss)] // four rows
        let baseline = 62.0 + row as f32 * 20.0;
        let label = if level == Level::Calm {
            pen.style.label_color
        } else {
            pen.ink(level, pen.style.label_color)
        };
        line(
            svg,
            FontFace::Condensed,
            LEFT + 4.0,
            baseline,
            Slot::new(30.0, 14.0, 9.0),
            label,
            Anchor::Start,
            word,
        );
        let lit = match value {
            Some(_) => pen.ink(level, pen.style.color),
            None => pen.absent(),
        };
        cells(svg, 50.0, 96.0, baseline - 10.0, 10.0, 5, value, lit, track);
        let number = match value {
            Some(_) => pen.ink(level, theme.get(Role::Value)),
            None => pen.absent(),
        };
        line(
            svg,
            pen.style.font,
            RIGHT - 4.0,
            baseline,
            Slot::new(30.0, 16.0, 10.0),
            number,
            Anchor::End,
            &percent(value),
        );
    }
}

/// A number or word fitted to `slot` with its digits centred on `cy`.
#[allow(clippy::too_many_arguments)] // a line of text and where it goes
fn centred(
    svg: &mut Svg,
    font: FontFace,
    x: f32,
    cy: f32,
    slot: Slot,
    color: Rgb,
    anchor: Anchor,
    text: &str,
) {
    let fitted = fit::fit_in(text, slot, font, false);
    let baseline = cy + font.cap_height() * fitted.size / 2.0;
    svg.text_in(
        x,
        baseline,
        fitted.size,
        color,
        anchor,
        &fitted.text,
        None,
        font,
        false,
    );
}

/// A point `r` from the centre, `degrees` clockwise from twelve o'clock.
fn polar(cx: f32, cy: f32, r: f32, degrees: f32) -> (f32, f32) {
    let angle = degrees.to_radians();
    (cx + r * angle.sin(), cy - r * angle.cos())
}

#[derive(Clone, Copy)]
struct Ring {
    cx: f32,
    cy: f32,
    r: f32,
    width: f32,
}

impl Ring {
    /// A stroke from `from` to `to` degrees, clockwise from twelve o'clock; a full turn is a circle.
    fn arc(self, svg: &mut Svg, from: f32, to: f32, color: Rgb, extra: &str) {
        let sweep = to - from;
        if sweep <= 0.05 {
            return;
        }
        if sweep >= 359.95 {
            svg.raw(&format!(
                r#"<circle cx="{}" cy="{}" r="{}" fill="none" stroke="{color}" stroke-width="{}"{extra}/>"#,
                n(self.cx),
                n(self.cy),
                n(self.r),
                n(self.width)
            ));
            return;
        }
        let (x0, y0) = polar(self.cx, self.cy, self.r, from);
        let (x1, y1) = polar(self.cx, self.cy, self.r, to);
        let large = u8::from(sweep > 180.0);
        svg.raw(&format!(
            r#"<path d="M{} {} A{} {} 0 {large} 1 {} {}" fill="none" stroke="{color}" stroke-width="{}"{extra}/>"#,
            n(x0),
            n(y0),
            n(self.r),
            n(self.r),
            n(x1),
            n(y1),
            n(self.width)
        ));
    }

    /// `count` segments from `from` to `to`, the first ones lit by `ratio`.
    #[allow(clippy::too_many_arguments)] // a gauge and its two colours
    fn segments(
        self,
        svg: &mut Svg,
        from: f32,
        to: f32,
        count: u32,
        ratio: Option<f32>,
        lit: Rgb,
        track: Rgb,
    ) {
        let gap = 3.5;
        #[allow(clippy::cast_precision_loss)] // a handful of segments
        let step = (to - from) / count as f32;
        let on = lit_count(ratio, count);
        for segment in 0..count {
            #[allow(clippy::cast_precision_loss)] // a handful of segments
            let start = from + segment as f32 * step;
            let color = if segment < on { lit } else { track };
            self.arc(svg, start + gap / 2.0, start + step - gap / 2.0, color, "");
        }
    }
}

/// How many of `count` marks a ratio lights: any fuel left keeps one lit.
fn lit_count(ratio: Option<f32>, count: u32) -> u32 {
    #[allow(
        clippy::cast_possible_truncation,
        clippy::cast_sign_loss,
        clippy::cast_precision_loss
    )] // 0..=count
    ratio.map_or(0, |ratio| {
        (ratio.clamp(0.0, 1.0) * count as f32 - 1e-3)
            .ceil()
            .max(0.0) as u32
    })
}

/// A rounded rectangle's outline.
#[allow(clippy::too_many_arguments)] // a box and how it is stroked
fn outline(svg: &mut Svg, x: f32, y: f32, w: f32, h: f32, rx: f32, color: Rgb, extra: &str) {
    svg.raw(&format!(
        r#"<rect x="{}" y="{}" width="{}" height="{}" rx="{}" fill="none" stroke="{color}" stroke-width="2"{extra}/>"#,
        n(x),
        n(y),
        n(w),
        n(h),
        n(rx)
    ));
}

fn polygon(svg: &mut Svg, points: &[(f32, f32)], color: Rgb) {
    let points: Vec<String> = points
        .iter()
        .map(|(x, y)| format!("{},{}", n(*x), n(*y)))
        .collect();
    svg.raw(&format!(
        r#"<polygon points="{}" fill="{color}"/>"#,
        points.join(" ")
    ));
}

/// The ratios a face look draws, Front, Back, Left, Right; shields without faces are one bubble.
fn face_ratios(shields: &Shields) -> &[f32] {
    if shields.faces.is_empty() {
        std::slice::from_ref(&shields.level)
    } else {
        &shields.faces
    }
}

/// The weakest of `ratios`, the first of equals.
fn weakest_index(ratios: &[f32]) -> Option<usize> {
    ratios
        .iter()
        .enumerate()
        .fold(
            None,
            |best: Option<(usize, f32)>, (index, ratio)| match best {
                Some((_, low)) if low <= *ratio => best,
                _ => Some((index, *ratio)),
            },
        )
        .map(|(index, _)| index)
}

/// Where face `index` of `count` sits on a ring, in degrees from twelve o'clock.
fn sector(index: usize, count: usize) -> (f32, f32) {
    const GAP: f32 = 14.0;
    let (centre, half) = match count {
        1 => return (0.0, 360.0),
        2 => ([0.0, 180.0][index.min(1)], 90.0),
        _ => ([0.0, 180.0, 270.0, 90.0][index.min(3)], 45.0),
    };
    (centre - half + GAP / 2.0, centre + half - GAP / 2.0)
}

/// The shield faces as one ring, each sector filled clockwise by its own ratio.
fn face_ring(svg: &mut Svg, pen: &Pen<'_>, ring: Ring) {
    let theme = Theme::current();
    let Some(shields) = pen.view.shields.as_ref() else {
        ring.arc(
            svg,
            0.0,
            360.0,
            sunk(&theme, theme.get(Role::Absent), 0.35),
            "",
        );
        return;
    };
    let ratios = face_ratios(shields);
    let down = shields.down();
    let marching = if pen.marching() {
        weakest_index(ratios)
    } else {
        None
    };
    for (index, ratio) in ratios.iter().copied().enumerate() {
        let (from, to) = sector(index, ratios.len());
        ring.arc(svg, from, to, pen.track(), "");
        if down {
            continue;
        }
        let lit = from + (to - from) * ratio.clamp(0.0, 1.0);
        ring.arc(
            svg,
            from,
            lit,
            pen.ink(face_level(ratio), pen.style.color),
            "",
        );
        if marching == Some(index) {
            ring.arc(svg, lit, to, theme.get(Role::Charge), &pen.march());
        }
    }
}

/// The shield total as words and colour: `DOWN` when down, `--` when absent.
fn shield_value(pen: &Pen<'_>) -> (String, Rgb) {
    let theme = Theme::current();
    match pen.view.shields.as_ref() {
        Some(shields) if shields.down() => (
            "DOWN".to_owned(),
            pen.ink(Level::Critical, theme.get(Role::Danger)),
        ),
        Some(shields) => (
            percent(Some(shields.level)),
            pen.ink(Level::Calm, theme.get(Role::Value)),
        ),
        None => ("--".to_owned(), pen.absent()),
    }
}

impl Pen<'_> {
    /// The tank a single-tank key reads.
    fn fuel(&self) -> (Option<f32>, Level) {
        match self.style.vital {
            Vital::Quantum => (self.view.quantum, self.view.quantum_level()),
            _ => (self.view.hydrogen, self.view.hydrogen_level()),
        }
    }

    fn glyph_color(&self, present: bool) -> Rgb {
        let theme = Theme::current();
        if present {
            self.steady(Level::Calm, sunk(&theme, self.style.color, 0.75))
        } else {
            self.absent()
        }
    }
}

/// SHIP / NAME: maker, model, variant on three lines, model largest.
fn name(svg: &mut Svg, pen: &Pen<'_>) {
    let theme = Theme::current();
    let Some(name) = pen.view.name.as_ref() else {
        centred(
            svg,
            pen.style.font,
            MID,
            86.0,
            Slot::new(RIGHT - LEFT, 30.0, 14.0),
            pen.absent(),
            Anchor::Middle,
            "--",
        );
        return;
    };
    line(
        svg,
        FontFace::Condensed,
        MID,
        62.0,
        Slot::new(100.0, 15.0, 10.0),
        pen.word(Level::Calm),
        Anchor::Middle,
        &name.maker,
    );
    centred(
        svg,
        pen.style.font,
        MID,
        86.0,
        Slot::new(104.0, 28.0, 14.0),
        pen.steady(Level::Calm, theme.get(Role::Value)),
        Anchor::Middle,
        &name.model,
    );
    line(
        svg,
        FontFace::Condensed,
        MID,
        120.0,
        Slot::new(104.0, 17.0, 10.0),
        pen.steady(Level::Calm, pen.style.color),
        Anchor::Middle,
        &name.variant,
    );
}

/// SHIP / RINGS: the shield faces outside, the hull inside, the hull number in the middle.
fn rings(svg: &mut Svg, pen: &Pen<'_>) {
    let (cx, cy) = (MID, 86.0);
    face_ring(
        svg,
        pen,
        Ring {
            cx,
            cy,
            r: 40.0,
            width: 6.0,
        },
    );
    let hull = pen.view.hull;
    let level = pen.view.hull_level();
    let inner = Ring {
        cx,
        cy,
        r: 29.0,
        width: 5.0,
    };
    inner.arc(svg, 0.0, 360.0, pen.track(), "");
    if let Some(ratio) = hull {
        inner.arc(svg, 0.0, 360.0 * ratio, pen.mark(hull, level), "");
    }
    centred(
        svg,
        pen.style.font,
        cx,
        cy,
        Slot::new(40.0, 28.0, 12.0),
        pen.number(hull, level),
        Anchor::Middle,
        &percent(hull),
    );
}

/// SHLD / FACES: the big total in a ring split into the faces.
fn faces(svg: &mut Svg, pen: &Pen<'_>) {
    let (cx, cy) = (MID, 86.0);
    face_ring(
        svg,
        pen,
        Ring {
            cx,
            cy,
            r: 37.0,
            width: 8.0,
        },
    );
    let (text, color) = shield_value(pen);
    centred(
        svg,
        pen.style.font,
        cx,
        cy,
        Slot::new(50.0, 32.0, 14.0),
        color,
        Anchor::Middle,
        &text,
    );
}

/// Where each face prints its number round the glyph, in `faces` order.
fn face_spots(count: usize) -> &'static [(f32, f32)] {
    match count {
        1 => &[(0.0, 15.0)],
        2 => &[(0.0, -24.0), (0.0, 24.0)],
        _ => &[(0.0, -24.0), (0.0, 24.0), (-27.0, 0.0), (27.0, 0.0)],
    }
}

/// SHLD / PER FACE: the ship glyph, each face's number round it, the face ring outside.
fn per_face(svg: &mut Svg, pen: &Pen<'_>) {
    let theme = Theme::current();
    let (cx, cy) = (MID, 86.0);
    face_ring(
        svg,
        pen,
        Ring {
            cx,
            cy,
            r: 41.0,
            width: 5.0,
        },
    );
    let shields = pen.view.shields.as_ref();
    let bubble = shields.is_some_and(|s| face_ratios(s).len() == 1);
    let (glyph_y, glyph_size) = if bubble {
        (cy - 11.0, 24.0)
    } else {
        (cy, 30.0)
    };
    glyph(
        svg,
        cx,
        glyph_y,
        glyph_size,
        pen.glyph_color(shields.is_some()),
    );
    let slot = if bubble {
        Slot::new(44.0, 22.0, 12.0)
    } else {
        Slot::new(22.0, 14.0, 9.0)
    };
    let Some(shields) = shields else {
        for (dx, dy) in face_spots(4) {
            centred(
                svg,
                pen.style.font,
                cx + dx,
                cy + dy,
                slot,
                pen.absent(),
                Anchor::Middle,
                "--",
            );
        }
        return;
    };
    let ratios = face_ratios(shields);
    let down = shields.down();
    for (ratio, (dx, dy)) in ratios.iter().zip(face_spots(ratios.len())) {
        let color = if down {
            pen.ink(Level::Critical, theme.get(Role::Danger))
        } else {
            pen.ink(face_level(*ratio), theme.get(Role::Value))
        };
        centred(
            svg,
            pen.style.font,
            cx + dx,
            cy + dy,
            slot,
            color,
            Anchor::Middle,
            &percent(Some(*ratio)),
        );
    }
}

/// The CROSS blocks for `count` faces, in `faces` order: x, y, width, height.
fn cross_blocks(count: usize) -> &'static [(f32, f32, f32, f32)] {
    const F: (f32, f32, f32, f32) = (51.0, 45.0, 42.0, 21.0);
    const B: (f32, f32, f32, f32) = (51.0, 107.0, 42.0, 21.0);
    const L: (f32, f32, f32, f32) = (19.0, 76.0, 38.0, 21.0);
    const R: (f32, f32, f32, f32) = (87.0, 76.0, 38.0, 21.0);
    match count {
        2 => &[F, B],
        _ => &[F, B, L, R],
    }
}

/// SHLD / CROSS: a block per face round the ship glyph.
fn cross(svg: &mut Svg, pen: &Pen<'_>) {
    let theme = Theme::current();
    let shields = pen.view.shields.as_ref();
    if shields.is_none_or(|s| face_ratios(s).len() > 1) {
        glyph(svg, MID, 86.5, 30.0, pen.glyph_color(shields.is_some()));
    }
    let Some(shields) = shields else {
        for block in cross_blocks(4) {
            face_block(svg, pen, *block, None, false);
        }
        return;
    };
    let ratios = face_ratios(shields);
    let down = shields.down();
    if let [ratio] = ratios {
        cross_bubble(svg, pen, *ratio, down);
        return;
    }
    let marching = if pen.marching() {
        weakest_index(ratios)
    } else {
        None
    };
    for (index, (ratio, block)) in ratios.iter().zip(cross_blocks(ratios.len())).enumerate() {
        face_block(svg, pen, *block, Some(*ratio), down);
        if marching == Some(index) {
            let (x, y, w, h) = *block;
            outline(svg, x, y, w, h, 3.0, theme.get(Role::Charge), &pen.march());
        }
    }
}

/// A bubble shield on CROSS: one ring round the glyph, coloured as a block is, the number inside.
fn cross_bubble(svg: &mut Svg, pen: &Pen<'_>, ratio: f32, down: bool) {
    let theme = Theme::current();
    let (cx, cy, r) = (MID, 86.5, 36.0);
    let circle = |svg: &mut Svg, color: Rgb, width: f32, dash: &str| {
        svg.raw(&format!(
            r#"<circle cx="{}" cy="{}" r="{}" fill="none" stroke="{color}" stroke-width="{}"{dash}/>"#,
            n(cx),
            n(cy),
            n(r),
            n(width)
        ));
    };
    let (ring, number) = if down {
        let color = pen.ink(Level::Critical, theme.get(Role::Danger));
        circle(svg, sunk(&theme, theme.get(Role::Danger), 0.5), 2.0, "");
        (None, color)
    } else if face_level(ratio) == Level::Low {
        (
            Some(pen.ink(Level::Low, pen.style.color)),
            pen.ink(Level::Low, theme.get(Role::Value)),
        )
    } else if ratio < FACE_DIM {
        (
            Some(sunk(&theme, pen.steady(Level::Calm, pen.style.color), 0.45)),
            sunk(
                &theme,
                pen.steady(Level::Calm, theme.get(Role::Value)),
                0.45,
            ),
        )
    } else {
        (
            Some(pen.steady(Level::Calm, pen.style.color)),
            pen.steady(Level::Calm, theme.get(Role::Value)),
        )
    };
    if let Some(color) = ring {
        circle(svg, color, 5.0, "");
        if pen.marching() {
            circle(svg, theme.get(Role::Charge), 5.0, &pen.march());
        }
    }
    glyph(svg, cx, cy - 11.0, 24.0, pen.glyph_color(true));
    let text = if down {
        "0".to_owned()
    } else {
        percent(Some(ratio))
    };
    centred(
        svg,
        pen.style.font,
        cx,
        cy + 15.0,
        Slot::new(44.0, 22.0, 12.0),
        number,
        Anchor::Middle,
        &text,
    );
}

/// One CROSS block: lit, dimmed under `FACE_DIM`, alert under `FACE_LOW`, hollow when down.
fn face_block(
    svg: &mut Svg,
    pen: &Pen<'_>,
    (x, y, w, h): (f32, f32, f32, f32),
    ratio: Option<f32>,
    down: bool,
) {
    let theme = Theme::current();
    let (cx, cy) = (x + w / 2.0, y + h / 2.0);
    let slot = Slot::new(w - 6.0, 15.0, 9.0);
    let text = percent(ratio);
    let text_color = match ratio {
        None => {
            outline(svg, x, y, w, h, 3.0, pen.absent(), "");
            pen.absent()
        }
        Some(_) if down => {
            outline(
                svg,
                x,
                y,
                w,
                h,
                3.0,
                sunk(&theme, theme.get(Role::Danger), 0.5),
                "",
            );
            pen.ink(Level::Critical, theme.get(Role::Danger))
        }
        Some(ratio) => {
            let (fill, ink) = if face_level(ratio) == Level::Low {
                (pen.ink(Level::Low, pen.style.color), theme.get(Role::Face))
            } else if ratio < FACE_DIM {
                (
                    sunk(&theme, pen.steady(Level::Calm, pen.style.color), 0.45),
                    sunk(
                        &theme,
                        pen.steady(Level::Calm, theme.get(Role::Value)),
                        0.45,
                    ),
                )
            } else {
                (
                    pen.steady(Level::Calm, pen.style.color),
                    theme.get(Role::Face),
                )
            };
            svg.rect(x, y, w, h, 3.0, &fill.to_string(), 1.0);
            ink
        }
    };
    centred(
        svg,
        pen.style.font,
        cx,
        cy,
        slot,
        text_color,
        Anchor::Middle,
        &text,
    );
}

/// HULL / DIGITS: the number over a ten-cell bar.
fn digits(svg: &mut Svg, pen: &Pen<'_>) {
    let theme = Theme::current();
    let hull = pen.view.hull;
    let level = pen.view.hull_level();
    let number = hull.map_or_else(
        || pen.absent(),
        |_| pen.steady(level, theme.get(Role::Value)),
    );
    centred(
        svg,
        pen.style.font,
        MID,
        76.0,
        Slot::new(100.0, 46.0, 20.0),
        number,
        Anchor::Middle,
        &percent(hull),
    );
    cells(
        svg,
        22.0,
        122.0,
        106.0,
        16.0,
        10,
        hull,
        pen.mark(hull, level),
        pen.track(),
    );
}

/// DEF / HORNET: the ship glyph in the face ring, shield and hull totals at the bottom.
fn hornet(svg: &mut Svg, pen: &Pen<'_>) {
    let (cx, cy) = (MID, 75.0);
    face_ring(
        svg,
        pen,
        Ring {
            cx,
            cy,
            r: 29.0,
            width: 5.0,
        },
    );
    let hull = pen.view.hull;
    let level = pen.view.hull_level();
    glyph_outline(svg, cx, cy + 1.0, 44.0, pen.mark(hull, level), 2.0);
    let baseline = 124.0;
    let word = |present: bool, level: Level| {
        if present {
            pen.word(level)
        } else {
            pen.absent()
        }
    };
    line(
        svg,
        FontFace::Condensed,
        20.0,
        baseline,
        Slot::new(12.0, 14.0, 9.0),
        word(pen.view.shields.is_some(), pen.view.shields_level()),
        Anchor::Start,
        "S",
    );
    let (shield, shield_color) = shield_value(pen);
    line(
        svg,
        pen.style.font,
        33.0,
        baseline,
        Slot::new(38.0, 20.0, 10.0),
        shield_color,
        Anchor::Start,
        &shield,
    );
    line(
        svg,
        FontFace::Condensed,
        80.0,
        baseline,
        Slot::new(12.0, 14.0, 9.0),
        word(hull.is_some(), level),
        Anchor::Start,
        "H",
    );
    line(
        svg,
        pen.style.font,
        124.0,
        baseline,
        Slot::new(32.0, 20.0, 10.0),
        pen.number(hull, level),
        Anchor::End,
        &percent(hull),
    );
}

/// The two tanks of the fuel looks: the word, the reading, its level, the tank.
fn both_tanks(view: &ShipView) -> [(&'static str, Option<f32>, Level, Tank); 2] {
    [
        ("H2", view.hydrogen, view.hydrogen_level(), Tank::Hydrogen),
        ("QT", view.quantum, view.quantum_level(), Tank::Quantum),
    ]
}

/// FUEL / TANKS: two tanks side by side, the number inside each.
fn tanks(svg: &mut Svg, pen: &Pen<'_>) {
    let theme = Theme::current();
    let (top, w, h) = (45.0, 40.0, 62.0);
    for ((word, value, level, _), left) in both_tanks(pen.view).into_iter().zip([22.0, 82.0]) {
        let mark = pen.mark(value, level);
        outline(svg, left, top, w, h, 3.0, sunk(&theme, mark, 0.6), "");
        if let Some(ratio) = value {
            let span = h - 8.0;
            let fill = span * ratio.clamp(0.0, 1.0);
            svg.rect(
                left + 4.0,
                top + 4.0 + span - fill,
                w - 8.0,
                fill.max(1.5),
                1.5,
                &sunk(&theme, mark, 0.6).to_string(),
                1.0,
            );
        }
        centred(
            svg,
            pen.style.font,
            left + w / 2.0,
            top + h / 2.0,
            Slot::new(w - 6.0, 22.0, 10.0),
            pen.number(value, level),
            Anchor::Middle,
            &percent(value),
        );
        let label = if value.is_some() {
            pen.word(level)
        } else {
            pen.absent()
        };
        line(
            svg,
            FontFace::Condensed,
            left + w / 2.0,
            125.0,
            Slot::new(w, 15.0, 10.0),
            label,
            Anchor::Middle,
            word,
        );
    }
}

/// FUEL / TWIN ARCS: hydrogen outside, quantum inside, both values in the middle.
fn twin_arcs(svg: &mut Svg, pen: &Pen<'_>) {
    let (cx, cy) = (MID, 86.0);
    let [hydrogen, quantum] = both_tanks(pen.view);
    for ((_, value, level, _), (r, width, count)) in [hydrogen, quantum]
        .into_iter()
        .zip([(38.0, 8.0, 12), (27.0, 7.0, 10)])
    {
        Ring { cx, cy, r, width }.segments(
            svg,
            -95.0,
            95.0,
            count,
            value,
            pen.mark(value, level),
            pen.track(),
        );
    }
    for ((word, value, level, _), baseline) in [hydrogen, quantum].into_iter().zip([107.0, 125.0]) {
        line(
            svg,
            pen.style.font,
            MID,
            baseline,
            Slot::new(70.0, 19.0, 10.0),
            pen.number(value, level),
            Anchor::Middle,
            &format!("{word} {}", percent(value)),
        );
    }
}

/// SPLIT: both tanks as numbers; a small arrow marks the one draining.
fn split(svg: &mut Svg, pen: &Pen<'_>) {
    for ((word, value, level, tank), cy) in both_tanks(pen.view).into_iter().zip([66.0, 108.0]) {
        let label = if value.is_some() {
            pen.word(level)
        } else {
            pen.absent()
        };
        centred(
            svg,
            FontFace::Condensed,
            22.0,
            cy,
            Slot::new(30.0, 18.0, 11.0),
            label,
            Anchor::Start,
            word,
        );
        if pen.view.draining == Some(tank) {
            let color = pen.steady(Level::Calm, palette::DROOP);
            polygon(
                svg,
                &[(47.0, cy - 4.0), (55.0, cy - 4.0), (51.0, cy + 3.0)],
                color,
            );
        }
        centred(
            svg,
            pen.style.font,
            122.0,
            cy,
            Slot::new(60.0, 34.0, 14.0),
            pen.number(value, level),
            Anchor::End,
            &percent(value),
        );
    }
    svg.rect(22.0, 86.5, 100.0, 1.5, 0.5, &pen.track().to_string(), 1.0);
}

/// E-F: a twelve-segment arc from E to F, the number in the middle.
fn empty_full(svg: &mut Svg, pen: &Pen<'_>) {
    let (value, level) = pen.fuel();
    let (cx, cy) = (MID, 88.0);
    Ring {
        cx,
        cy,
        r: 36.0,
        width: 10.0,
    }
    .segments(
        svg,
        -125.0,
        125.0,
        12,
        value,
        pen.mark(value, level),
        pen.track(),
    );
    centred(
        svg,
        pen.style.font,
        cx,
        cy,
        Slot::new(46.0, 32.0, 14.0),
        pen.number(value, level),
        Anchor::Middle,
        &percent(value),
    );
    for (word, x) in [("E", 47.0), ("F", 97.0)] {
        line(
            svg,
            FontFace::Condensed,
            x,
            126.0,
            Slot::new(14.0, 15.0, 9.0),
            pen.word(Level::Calm),
            Anchor::Middle,
            word,
        );
    }
}

/// CELL STACK: ten cells lit from the bottom, the number to the side.
fn cell_stack(svg: &mut Svg, pen: &Pen<'_>) {
    let (value, level) = pen.fuel();
    let (left, width, bottom, height, gap) = (22.0, 38.0, 125.0, 6.0, 2.0);
    let on = lit_count(value, 10);
    let lit = pen.mark(value, level);
    for cell in 0..10u32 {
        #[allow(clippy::cast_precision_loss)] // ten cells
        let y = bottom - (cell + 1) as f32 * height - cell as f32 * gap;
        let color = if cell < on { lit } else { pen.track() };
        svg.rect(left, y, width, height, 1.0, &color.to_string(), 1.0);
    }
    centred(
        svg,
        pen.style.font,
        94.0,
        86.0,
        Slot::new(58.0, 36.0, 14.0),
        pen.number(value, level),
        Anchor::Middle,
        &percent(value),
    );
}

/// SIGHT GLASS: a thin tube, a tick ladder with the low mark, a caret at the level.
fn sight(svg: &mut Svg, pen: &Pen<'_>) {
    let theme = Theme::current();
    let (value, level) = pen.fuel();
    let mark = pen.mark(value, level);
    let (x, top, w, h) = (26.0, 46.0, 16.0, 79.0);
    outline(
        svg,
        x,
        top,
        w,
        h,
        5.0,
        pen.steady(Level::Calm, sunk(&theme, pen.style.color, 0.5)),
        "",
    );
    let (inner_top, inner_bottom) = (top + 4.0, top + h - 4.0);
    let span = inner_bottom - inner_top;
    let ladder = sunk(&theme, pen.steady(Level::Calm, pen.style.label_color), 0.6);
    for step in 0..=10u8 {
        let y = inner_bottom - span * f32::from(step) / 10.0;
        let length = if step % 5 == 0 { 7.0 } else { 4.0 };
        svg.rect(46.0, y - 0.6, length, 1.2, 0.0, &ladder.to_string(), 1.0);
    }
    let low = inner_bottom - span * FUEL_LOW;
    let warn = pen.steady(Level::Calm, palette::WARN);
    svg.rect(46.0, low - 1.0, 11.0, 2.0, 0.0, &warn.to_string(), 1.0);
    if let Some(ratio) = value {
        let fill = span * ratio.clamp(0.0, 1.0);
        svg.rect(
            x + 4.0,
            inner_bottom - fill,
            w - 8.0,
            fill.max(1.5),
            2.0,
            &mark.to_string(),
            1.0,
        );
        let y = inner_bottom - fill;
        polygon(svg, &[(59.0, y), (66.0, y - 4.5), (66.0, y + 4.5)], mark);
    }
    centred(
        svg,
        pen.style.font,
        99.0,
        86.0,
        Slot::new(50.0, 36.0, 14.0),
        pen.number(value, level),
        Anchor::Middle,
        &percent(value),
    );
}

/// LIQUID NUMBER: the number is the tank, filled from the bottom; critical outlines it alert.
fn liquid(svg: &mut Svg, pen: &Pen<'_>) {
    let theme = Theme::current();
    let (value, level) = pen.fuel();
    let font = pen.style.font;
    let fitted = fit::fit_in(&percent(value), Slot::new(108.0, 68.0, 24.0), font, false);
    let cap = font.cap_height() * fitted.size;
    let baseline = 86.0 + cap / 2.0;
    let text = |svg: &mut Svg, color: Rgb| {
        svg.text_in(
            MID,
            baseline,
            fitted.size,
            color,
            Anchor::Middle,
            &fitted.text,
            None,
            font,
            false,
        );
    };
    let Some(ratio) = value else {
        text(svg, pen.absent());
        return;
    };
    let edge = if level == Level::Critical {
        pen.ink(Level::Critical, theme.get(Role::Danger))
    } else {
        sunk(&theme, pen.steady(level, pen.style.color), 0.6)
    };
    svg.raw(&format!(
        r#"<g stroke="{edge}" stroke-width="1.6" stroke-linejoin="round">"#
    ));
    text(svg, theme.get(Role::Face));
    svg.raw("</g>");
    let surface = baseline - cap * ratio.clamp(0.0, 1.0);
    svg.define(&format!(
        r#"<clipPath id="ss-liquid"><rect x="0" y="{}" width="144" height="{}"/></clipPath>"#,
        n(surface),
        n(144.0 - surface)
    ));
    svg.raw(r#"<g clip-path="url(#ss-liquid)">"#);
    text(svg, pen.mark(value, level));
    svg.raw("</g>");
}

/// DOT MATRIX: the number over ten dots, ten percent each.
fn dots(svg: &mut Svg, pen: &Pen<'_>) {
    let (value, level) = pen.fuel();
    centred(
        svg,
        pen.style.font,
        MID,
        71.0,
        Slot::new(100.0, 34.0, 14.0),
        pen.number(value, level),
        Anchor::Middle,
        &percent(value),
    );
    let on = lit_count(value, 10);
    let lit = pen.mark(value, level);
    for dot in 0..10u8 {
        let (x, y) = (
            32.0 + f32::from(dot % 5) * 20.0,
            101.0 + f32::from(dot / 5) * 18.0,
        );
        let color = if u32::from(dot) < on {
            lit
        } else {
            pen.track()
        };
        svg.raw(&format!(
            r#"<circle cx="{}" cy="{}" r="7" fill="{color}"/>"#,
            n(x),
            n(y)
        ));
    }
}

/// CLOCK WEDGES: twelve wedges round a clock face, lit clockwise from twelve.
fn wedges(svg: &mut Svg, pen: &Pen<'_>) {
    let (value, level) = pen.fuel();
    let (cx, cy, inner, outer) = (MID, 86.0, 18.0, 40.0);
    let on = lit_count(value, 12);
    let lit = pen.mark(value, level);
    for wedge in 0..12u8 {
        let from = f32::from(wedge) * 30.0 + 1.5;
        let to = from + 27.0;
        let (ax, ay) = polar(cx, cy, outer, from);
        let (bx, by) = polar(cx, cy, outer, to);
        let (c_x, c_y) = polar(cx, cy, inner, to);
        let (dx, dy) = polar(cx, cy, inner, from);
        let color = if u32::from(wedge) < on {
            lit
        } else {
            pen.track()
        };
        svg.raw(&format!(
            r#"<path d="M{} {} A{outer} {outer} 0 0 1 {} {} L{} {} A{inner} {inner} 0 0 0 {} {} Z" fill="{color}"/>"#,
            n(ax),
            n(ay),
            n(bx),
            n(by),
            n(c_x),
            n(c_y),
            n(dx),
            n(dy)
        ));
    }
    centred(
        svg,
        pen.style.font,
        cx,
        cy,
        Slot::new(30.0, 18.0, 10.0),
        pen.number(value, level),
        Anchor::Middle,
        &percent(value),
    );
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::keys::ship::Shields;
    use crate::tick::FlashPhase;
    use serde_json::json;

    pub(super) fn ship() -> ShipView {
        ShipView {
            present: true,
            name: crate::keys::ship::name_parts("Drake Cutlass Black", "Drake Interplanetary"),
            shields: Some(Shields {
                level: 0.85,
                faces: vec![1.0, 0.6, 0.88, 0.92],
            }),
            hull: Some(0.72),
            hydrogen: Some(0.64),
            quantum: Some(0.88),
            decoy: Some(12),
            noise: Some(4),
            preset: Some("Alpha Strike".to_owned()),
            ..ShipView::default()
        }
    }

    fn ctx(tick: u64) -> RenderContext<'static> {
        RenderContext {
            frame: None,
            phase: FlashPhase::at(tick),
            stale: false,
            live: true,
            dead: false,
            tick,
            must_draw: false,
        }
    }

    #[test]
    fn a_display_the_vital_lacks_falls_back_to_its_first() {
        assert_eq!(display_for(Vital::Hull, "cross"), Display::Digits);
        assert_eq!(display_for(Vital::Shields, "cross"), Display::Cross);
        assert_eq!(display_for(Vital::Quantum, "wedges"), Display::Wedges);
        assert_eq!(display_for(Vital::Fuel, "wedges"), Display::Tanks);
        let style = ShipStyle::from_settings(&json!({ "ss_vital": "qt", "ss_display": "dots" }));
        assert_eq!(
            (style.vital, style.display),
            (Vital::Quantum, Display::Dots)
        );
    }

    #[test]
    fn the_tag_names_the_state() {
        let calm = ship();
        assert_eq!(tag(Vital::Ship, &calm, false).0, "%");
        assert_eq!(tag(Vital::Ship, &calm, true).0, "STALE");
        let hull = ShipView {
            hull: Some(0.18),
            ..ship()
        };
        assert_eq!(
            tag(Vital::Ship, &hull, false),
            ("HULL".to_owned(), Level::Critical)
        );
        assert_eq!(tag(Vital::Hull, &hull, false).0, "CRIT");
        let face = ShipView {
            shields: Some(Shields {
                level: 0.64,
                faces: vec![1.0, 0.2, 0.9, 0.9],
            }),
            ..ship()
        };
        assert_eq!(tag(Vital::Shields, &face, false).0, "B LOW");
        let regen = ShipView {
            recharging: true,
            ..ship()
        };
        assert_eq!(tag(Vital::Shields, &regen, false).0, "REGEN");
        assert_eq!(tag(Vital::Hull, &regen, false).0, "%");
        let low = ShipView {
            quantum: Some(0.09),
            ..ship()
        };
        assert_eq!(tag(Vital::Quantum, &low, false).0, "CRIT");
        let down = ShipView {
            shields: Some(Shields {
                level: 0.0,
                faces: vec![0.0; 4],
            }),
            ..ship()
        };
        assert_eq!(tag(Vital::Shields, &down, false).0, "DOWN");
    }

    #[test]
    fn steady_states_never_animate() {
        let key = KeyInstance::new(crate::keys::SHIP_STATUS, "DEVICE0", json!({}));
        let calm = ship();
        let first = render("k", &key, &ctx(1), &calm, |_| false).expect("paints");
        let later = render("k", &key, &ctx(9), &calm, |_| false).expect("paints");
        assert_eq!(first.digest, later.digest);
        let low = ShipView {
            hull: Some(0.4),
            ..ship()
        };
        let first = render("k", &key, &ctx(1), &low, |_| false).expect("paints");
        let later = render("k", &key, &ctx(9), &low, |_| false).expect("paints");
        assert_eq!(first.digest, later.digest);
        let critical = ShipView {
            hull: Some(0.1),
            ..ship()
        };
        let first = render("k", &key, &ctx(1), &critical, |_| false).expect("paints");
        let later = render("k", &key, &ctx(9), &critical, |_| false).expect("paints");
        assert_ne!(first.digest, later.digest);
    }

    fn with_faces(faces: Vec<f32>) -> ShipView {
        ShipView {
            shields: Some(Shields { level: 0.7, faces }),
            ..ship()
        }
    }

    /// Every state a vital's looks must tell apart, by name.
    fn states(vital: Vital) -> Vec<(&'static str, ShipView)> {
        let down = ShipView {
            shields: Some(Shields {
                level: 0.0,
                faces: vec![0.0; 4],
            }),
            ..ship()
        };
        let (low, critical) = match vital {
            Vital::Ship | Vital::Hull | Vital::Defence => (
                ShipView {
                    hull: Some(0.4),
                    ..ship()
                },
                ShipView {
                    hull: Some(0.14),
                    ..ship()
                },
            ),
            Vital::Shields => (
                ShipView {
                    shields: Some(Shields {
                        level: 0.64,
                        faces: vec![1.0, 0.2, 0.55, 0.9],
                    }),
                    ..ship()
                },
                down.clone(),
            ),
            Vital::Fuel | Vital::Hydrogen => (
                ShipView {
                    hydrogen: Some(0.15),
                    ..ship()
                },
                ShipView {
                    hydrogen: Some(0.06),
                    ..ship()
                },
            ),
            Vital::Quantum => (
                ShipView {
                    quantum: Some(0.14),
                    ..ship()
                },
                ShipView {
                    quantum: Some(0.07),
                    ..ship()
                },
            ),
        };
        let absent = match vital {
            Vital::Ship => ShipView {
                present: true,
                ..ShipView::default()
            },
            Vital::Shields => ShipView {
                shields: None,
                ..ship()
            },
            Vital::Hull => ShipView {
                hull: None,
                ..ship()
            },
            Vital::Defence => ShipView {
                shields: None,
                hull: None,
                ..ship()
            },
            Vital::Fuel => ShipView {
                hydrogen: None,
                quantum: None,
                ..ship()
            },
            Vital::Hydrogen => ShipView {
                hydrogen: None,
                ..ship()
            },
            Vital::Quantum => ShipView {
                quantum: None,
                ..ship()
            },
        };
        let mut states = vec![
            ("calm", ship()),
            ("low", low),
            ("critical", critical),
            ("absent", absent),
        ];
        if recharges(vital) {
            states.push((
                "recharging",
                ShipView {
                    recharging: true,
                    ..with_faces(vec![0.9, 0.45, 0.8, 0.85])
                },
            ));
        }
        if vital == Vital::Defence {
            states.push(("down", down));
        }
        states
    }

    fn shows_faces(display: Display) -> bool {
        matches!(
            display,
            Display::Rings | Display::Faces | Display::PerFace | Display::Cross | Display::Hornet
        )
    }

    type Look = (Vital, Display, Vec<(&'static str, ShipView)>);

    fn looks() -> Vec<Look> {
        let mut looks = Vec::new();
        for (_, vital) in Vital::ALL {
            for display in vital.displays() {
                let mut states = states(vital);
                if shows_faces(*display) {
                    states.push(("two_faces", with_faces(vec![0.8, 0.5])));
                    states.push(("bubble", with_faces(vec![0.5])));
                    states.push(("no_faces", with_faces(Vec::new())));
                }
                if *display == Display::Split {
                    states.push((
                        "draining",
                        ShipView {
                            draining: Some(Tank::Quantum),
                            ..ship()
                        },
                    ));
                }
                looks.push((vital, *display, states));
            }
        }
        looks
    }

    fn key_for(vital: Vital, display: Display) -> KeyInstance {
        let id = Vital::ALL
            .iter()
            .find(|(_, each)| *each == vital)
            .map(|(id, _)| *id)
            .expect("listed");
        KeyInstance::new(
            crate::keys::SHIP_STATUS,
            "DEVICE0",
            json!({ "ss_vital": id, "ss_display": display.id() }),
        )
    }

    fn png(update: &KeyUpdate) -> Vec<u8> {
        use base64::Engine as _;
        match &update.commands[0] {
            sd_protocol::Outbound::SetImage { payload, .. } => match &payload.image {
                sd_protocol::ImageSource::Base64(uri) => base64::engine::general_purpose::STANDARD
                    .decode(uri.trim_start_matches("data:image/png;base64,"))
                    .expect("base64"),
                other => panic!("expected a data URI, got {other:?}"),
            },
            other => panic!("expected setImage, got {other:?}"),
        }
    }

    fn picture(key: &KeyInstance, view: &ShipView, tick: u64) -> (String, Vec<u8>) {
        let update = render("k", key, &ctx(tick), view, |_| false).expect("paints");
        let image = png(&update);
        (update.digest, image)
    }

    #[test]
    fn every_vital_display_and_state_paints_its_own_digest() {
        for (vital, display, states) in looks() {
            let key = key_for(vital, display);
            let mut seen: Vec<(&str, String, Vec<u8>)> = Vec::new();
            for (state, view) in states {
                let (digest, image) = picture(&key, &view, 0);
                for (other, other_digest, other_image) in &seen {
                    assert_ne!(
                        &digest, other_digest,
                        "{vital:?}/{display:?}: {state} and {other} share a digest"
                    );
                    assert_ne!(
                        &image, other_image,
                        "{vital:?}/{display:?}: {state} and {other} paint the same picture"
                    );
                }
                seen.push((state, digest, image));
            }
        }
    }

    #[test]
    fn low_is_steady_and_critical_blinks() {
        for (vital, display, states) in looks() {
            let key = key_for(vital, display);
            let find = |wanted: &str| {
                states
                    .iter()
                    .find(|(state, _)| *state == wanted)
                    .map(|(_, view)| view.clone())
                    .expect("every vital has the state")
            };
            let low = find("low");
            let first = picture(&key, &low, 0);
            for tick in 1..30 {
                assert_eq!(
                    first,
                    picture(&key, &low, tick),
                    "{vital:?}/{display:?}: low moved at tick {tick}"
                );
            }
            let critical = find("critical");
            let on = picture(&key, &critical, 0).1;
            let off = picture(&key, &critical, 2).1;
            assert_ne!(on, off, "{vital:?}/{display:?}: critical does not blink");
        }
    }

    #[test]
    fn recharging_marches_the_weakest_face() {
        for display in [Display::Faces, Display::Cross, Display::PerFace] {
            let key = key_for(Vital::Shields, display);
            let view = ShipView {
                recharging: true,
                ..with_faces(vec![0.9, 0.45, 0.8, 0.85])
            };
            assert_ne!(picture(&key, &view, 0).1, picture(&key, &view, 1).1);
        }
    }

    /// `SHIP_DUMP=<dir> cargo test -p sc-streamdeck --lib dump_every_look -- --ignored`
    #[test]
    #[ignore = "writes PNGs for a person to look at"]
    fn dump_every_look() {
        let Ok(dir) = std::env::var("SHIP_DUMP") else {
            return;
        };
        let dir = std::path::PathBuf::from(dir);
        std::fs::create_dir_all(&dir).expect("dump dir");
        for (vital, display, mut states) in looks() {
            states.push(("stale", ship()));
            states.push(("none", ShipView::default()));
            let key = key_for(vital, display);
            for (state, view) in states {
                let context = RenderContext {
                    stale: state == "stale",
                    ..ctx(0)
                };
                let update = render("k", &key, &context, &view, |_| false).expect("paints");
                let name = format!(
                    "{}_{}_{state}.png",
                    vital.label().to_lowercase(),
                    format!("{display:?}").to_lowercase()
                );
                std::fs::write(dir.join(name), png(&update)).expect("write");
            }
        }
    }

    #[test]
    fn no_ship_and_stale_paint() {
        let key = KeyInstance::new(crate::keys::SHIP_STATUS, "DEVICE0", json!({}));
        let none = render("k", &key, &ctx(1), &ShipView::default(), |_| false).expect("paints");
        let stale_ctx = RenderContext {
            stale: true,
            ..ctx(1)
        };
        let stale = render("k", &key, &stale_ctx, &ship(), |_| false).expect("paints");
        assert_ne!(none.digest, stale.digest);
    }

    fn drawn(settings: &Json, view: &ShipView) -> String {
        let style = ShipStyle::from_settings(settings);
        let face = Face::from_settings(&json!({}), false, FaceKind::Drawn);
        let still = Motion {
            blink_on: true,
            step: 0,
        };
        drawing(&style, &face, view, still, false)
            .finish()
            .as_str()
            .to_owned()
    }

    #[test]
    fn ship_label_obeys_an_explicit_size() {
        for (size, nominal) in [("s", 16.0), ("m", 20.0), ("l", 26.0), ("xl", 32.0)] {
            let settings = json!({ "label_size": size });
            let document = drawn(&settings, &ship());
            assert_eq!(label::size_of(&document, "SHIP"), nominal, "{size}");
            let empty = drawn(&settings, &ShipView::default());
            assert_eq!(
                label::size_of(&empty, "SHIP"),
                nominal,
                "{size} with no ship"
            );
        }
    }

    #[test]
    fn ship_auto_label_is_centred_on_the_spot_row() {
        let document = drawn(&json!({}), &ship());
        label::assert_centred(&document, "SHIP", label::STANDARD.0);
        let empty = drawn(&json!({}), &ShipView::default());
        label::assert_centred(&empty, "SHIP", label::STANDARD.0);
    }

    #[test]
    fn ship_xl_label_clears_the_body() {
        for (id, vital) in Vital::ALL {
            for display in vital.displays() {
                let settings =
                    json!({ "ss_vital": id, "ss_display": display.id(), "label_size": "xl" });
                label::assert_clear(&drawn(&settings, &ship()), vital.label());
            }
        }
        label::assert_clear(
            &drawn(&json!({ "label_size": "xl" }), &ShipView::default()),
            "SHIP",
        );
    }
}
