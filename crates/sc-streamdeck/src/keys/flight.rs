//! The Flight Instrument key: one reading of the ship's flight panel, drawn the way its settings pick.

use std::collections::VecDeque;
use std::time::{Duration, Instant};

use sc_telemetry_proto::v1::TelemetryStreamResponse;
use serde_json::Value as Json;

use crate::keys::instruments::Readings;
use crate::keys::quantum_drive::{draw_loop, line, quiet, sunk, Loop};
use crate::keys::KeyInstance;
use crate::outbound::{DrainClass, KeyUpdate};
use crate::render::fit::Slot;
use crate::render::font::Face as FontFace;
use crate::render::gauge::TextSize;
use crate::render::label::{self, Room};
use crate::render::svg::{n, Anchor, Svg};
use crate::render::tape::{self, Mark, Tape};
use crate::render::{art, Layer};
use crate::style::{self, Face, FaceKind, Rgb, Role, Shade, Theme};
use crate::tick::RenderContext;

pub mod keys {
    pub const METRIC: &str = "fi_metric";
    pub const DISPLAY: &str = "fi_display";
    pub const COLOR: &str = "fi_color";
    pub const FRAME: &str = "fi_frame";
    pub const SPEED_UNIT: &str = "fi_spd_unit";
    pub const SPEED_TOP: &str = "fi_spd_top";
    pub const DENSITY_REF: &str = "fi_atmo_ref";
    pub const PRESS: &str = "fi_press";
}

/// The speed bar and arc run from a hover to this, in m/s, unless the key sets its own top.
pub const SPEED_TOP: f32 = 1500.0;
/// The density tick sits at sea level on Earth, in kg/m³, unless the key sets its own.
pub const DENSITY_REF: f32 = 1.225;
/// Vertical speed that fills the zero bar, in m/s.
const VS_FULL: f32 = 50.0;
/// Under this, in m/s, the ship counts as level.
const LEVEL: f32 = 0.5;

const LEFT: f32 = 14.0;
const RIGHT: f32 = 130.0;
const MID: f32 = 72.0;
const HEAD_RIGHT: f32 = 124.0;
const HEAD_BASELINE: f32 = 34.0;
const LABEL: f32 = 13.0;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Metric {
    Heading,
    Speed,
    Altitude,
    Radar,
    Vertical,
    Density,
}

impl Metric {
    fn label(self) -> &'static str {
        match self {
            Metric::Heading => "HDG",
            Metric::Speed => "SPD",
            Metric::Altitude => "ALT",
            Metric::Radar => "R-ALT",
            Metric::Vertical => "V/S",
            Metric::Density => "ATMO",
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Display {
    Digits,
    Graphic,
    Tape,
    Compass,
    Rose,
}

/// The display a metric draws: a choice it has no picture for falls back to digits.
#[must_use]
pub fn display_for(metric: Metric, wanted: Display) -> Display {
    match (metric, wanted) {
        (Metric::Heading, _) | (_, Display::Digits | Display::Graphic) => wanted,
        (Metric::Density, Display::Tape) | (_, Display::Compass | Display::Rose) => Display::Digits,
        (_, Display::Tape) => Display::Tape,
    }
}

#[derive(Clone, Debug, PartialEq, Hash)]
pub struct FlightStyle {
    pub metric: Metric,
    pub display: Display,
    pub color: Rgb,
    pub frame: bool,
    pub kmh: bool,
    /// m/s, as bits so the style hashes.
    top: u32,
    /// kg/m³, as bits so the style hashes.
    density_ref: u32,
    pub label_show: bool,
    pub label_size: TextSize,
    pub label: Option<String>,
    pub label_color: Rgb,
    pub font: FontFace,
}

impl FlightStyle {
    #[must_use]
    pub fn from_settings(settings: &Json) -> Self {
        use crate::render::gauge::keys as gauge_keys;
        let metric = match style::text(settings, keys::METRIC) {
            Some("speed") => Metric::Speed,
            Some("altitude") => Metric::Altitude,
            Some("radar") => Metric::Radar,
            Some("vertical") => Metric::Vertical,
            Some("density") => Metric::Density,
            _ => Metric::Heading,
        };
        let wanted = match style::text(settings, keys::DISPLAY) {
            Some("graphic") => Display::Graphic,
            Some("tape") => Display::Tape,
            Some("compass") => Display::Compass,
            Some("rose") => Display::Rose,
            _ => Display::Digits,
        };
        #[allow(clippy::cast_possible_truncation)] // clamped first
        let positive = |key, default: f32, most: f64| {
            style::number(settings, key)
                .filter(|value| value.is_finite() && *value > 0.0)
                .map_or(default, |value| value.min(most) as f32)
        };
        Self {
            metric,
            display: display_for(metric, wanted),
            color: style::color(settings, keys::COLOR, Shade::Role(Role::Accent)),
            frame: style::flag(settings, keys::FRAME, true),
            kmh: style::text(settings, keys::SPEED_UNIT) == Some("kmh"),
            top: positive(keys::SPEED_TOP, SPEED_TOP, 100_000.0).to_bits(),
            density_ref: positive(keys::DENSITY_REF, DENSITY_REF, 100.0).to_bits(),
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

    fn top(&self) -> f32 {
        f32::from_bits(self.top)
    }

    fn density_ref(&self) -> f32 {
        f32::from_bits(self.density_ref)
    }

    fn label(&self) -> &str {
        self.label.as_deref().unwrap_or(self.metric.label())
    }
}

/// The action a press fires; `None`, the default, does nothing.
#[must_use]
pub fn press_action(settings: &Json) -> Option<&str> {
    style::text(settings, keys::PRESS).filter(|action| *action != "none")
}

/// The ship's acceleration along its speed, from the speeds seen over the last second.
#[derive(Debug, Default)]
pub struct Trend {
    samples: VecDeque<(Instant, f32)>,
}

const TREND_WINDOW: Duration = Duration::from_millis(1000);
const TREND_LEAST: Duration = Duration::from_millis(400);

impl Trend {
    /// m/s², or `None` with no ship or under half a second of speeds.
    pub fn observe(
        &mut self,
        frame: Option<&TelemetryStreamResponse>,
        now: Instant,
    ) -> Option<f32> {
        let Some(speed) = frame.and_then(Readings::of).map(|readings| readings.speed) else {
            self.samples.clear();
            return None;
        };
        self.samples.push_back((now, speed));
        while self.samples.len() > 2
            && self
                .samples
                .get(1)
                .is_some_and(|(at, _)| now.duration_since(*at) >= TREND_WINDOW)
        {
            self.samples.pop_front();
        }
        let (since, before) = *self.samples.front()?;
        let elapsed = now.duration_since(since);
        (elapsed >= TREND_LEAST).then(|| (speed - before) / elapsed.as_secs_f32())
    }
}

/// What the key has to draw.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Reading {
    NoData,
    NoShip,
    Flying {
        readings: Readings,
        acceleration: Option<f32>,
    },
}

impl Reading {
    #[must_use]
    pub fn of(frame: Option<&TelemetryStreamResponse>, acceleration: Option<f32>) -> Self {
        match frame {
            None => Reading::NoData,
            Some(frame) => {
                Readings::of(frame).map_or(Reading::NoShip, |readings| Reading::Flying {
                    readings,
                    acceleration,
                })
            }
        }
    }
}

#[must_use]
pub fn render(
    context: &str,
    key: &KeyInstance,
    ctx: &RenderContext<'_>,
    acceleration: Option<f32>,
    already_showing: impl FnOnce(&str) -> bool,
) -> Option<KeyUpdate> {
    let style = FlightStyle::from_settings(&key.settings);
    let face = Face::from_settings(&key.settings, ctx.dead, FaceKind::Drawn);
    let veil = ctx.veil();
    let reading = Reading::of(ctx.frame, acceleration);
    let svg = picture(&style, &face, &reading);
    let digest = format!(
        "flight{:x}\u{1f}{}{}",
        svg.digest(),
        face.digest(),
        crate::render::stale::Veil::digest(veil)
    );
    if already_showing(&digest) {
        return None;
    }
    let background = face.background.as_deref().and_then(art::load_background);
    let layers: Vec<Layer<'_>> = background
        .as_deref()
        .map(Layer::opaque)
        .into_iter()
        .collect();
    let image = svg.finish().png_image_veiled(&layers, veil).ok()?;
    Some(KeyUpdate::new(
        DrainClass::Gauge,
        digest,
        vec![sd_protocol::Outbound::set_image(context, image)],
    ))
}

/// The key drawn as SVG, before rasterising.
#[must_use]
pub fn picture(style: &FlightStyle, face: &Face, reading: &Reading) -> Svg {
    let theme = Theme::current();
    let mut svg = Svg::new();
    svg.face(face, face.color);
    let pen = Pen {
        style,
        hue: style.color,
        font: style.font,
        room: head_room(style),
    };
    match reading {
        Reading::NoData => {
            pen.header(&mut svg, Some(theme.get(Role::Absent)), None);
            pen.big(&mut svg, 90.0, theme.get(Role::Absent), "—");
        }
        Reading::NoShip => {
            let soft = sunk(&theme, theme.get(Role::Absent), 0.7);
            pen.header(&mut svg, Some(soft), None);
            line(
                &mut svg,
                style.font,
                MID,
                86.0,
                Slot::new(RIGHT - LEFT - 16.0, 22.0, 12.0),
                soft,
                Anchor::Middle,
                "NO SHIP",
            );
        }
        Reading::Flying {
            readings,
            acceleration,
        } => pen.draw(&mut svg, readings, *acceleration),
    }
    pen.room.end(&mut svg);
    if style.frame {
        draw_loop(
            &mut svg,
            &Loop::Closed(sunk(&theme, style.color, 0.45), 1.0),
            0.0,
        );
    }
    if face.tinted {
        svg.dead_tint_for(face);
    }
    svg
}

fn head_room(style: &FlightStyle) -> Room {
    if !style.label_show {
        return Room::grown(HEAD_BASELINE, 0.0);
    }
    Room::below_spot(style.label(), style.label_size, HEAD_BASELINE)
}

struct Pen<'a> {
    style: &'a FlightStyle,
    hue: Rgb,
    font: FontFace,
    room: Room,
}

impl Pen<'_> {
    fn header(&self, svg: &mut Svg, color: Option<Rgb>, right: Option<(&str, Rgb)>) {
        let baseline = self.room.baseline;
        self.room.header(svg, |svg| {
            let start = right.map_or(HEAD_RIGHT, |(text, color)| {
                let fitted = crate::render::fit::fit_in(
                    text,
                    Slot::new(56.0, LABEL, 9.0),
                    FontFace::Condensed,
                    false,
                );
                svg.text_in(
                    HEAD_RIGHT,
                    baseline,
                    fitted.size,
                    color,
                    Anchor::End,
                    &fitted.text,
                    None,
                    FontFace::Condensed,
                    false,
                );
                HEAD_RIGHT - FontFace::Condensed.width(&fitted.text, fitted.size) - 6.0
            });
            if !self.style.label_show {
                return;
            }
            label::Beside::fit(self.style.label(), self.style.label_size, start, baseline).draw(
                svg,
                color.unwrap_or(self.style.label_color),
                None,
            );
        });
    }

    fn unit(&self, svg: &mut Svg, unit: &str) {
        let theme = Theme::current();
        self.header(
            svg,
            None,
            Some((unit, sunk(&theme, theme.get(Role::Label), 0.75))),
        );
    }

    fn big(&self, svg: &mut Svg, baseline: f32, color: Rgb, text: &str) {
        line(
            svg,
            self.font,
            MID,
            baseline,
            Slot::new(RIGHT - LEFT - 12.0, 44.0, 16.0),
            color,
            Anchor::Middle,
            text,
        );
    }

    fn small(&self, svg: &mut Svg, x: f32, baseline: f32, color: Rgb, anchor: Anchor, text: &str) {
        line(
            svg,
            FontFace::Condensed,
            x,
            baseline,
            Slot::new(RIGHT - LEFT - 8.0, 15.0, 9.0),
            color,
            anchor,
            text,
        );
    }

    fn draw(&self, svg: &mut Svg, readings: &Readings, acceleration: Option<f32>) {
        let theme = Theme::current();
        let style = self.style;
        let in_space = !readings.altitude.is_finite();
        match (style.metric, style.display) {
            (Metric::Heading, Display::Graphic) => self.heading_scale(svg, readings.heading),
            (Metric::Heading, Display::Tape) => self.heading_tape(svg, readings.heading),
            (Metric::Heading, Display::Compass) => self.compass(svg, readings.heading),
            (Metric::Heading, Display::Rose) => self.rose(svg, readings.heading),
            (Metric::Heading, _) => self.heading_digits(svg, readings.heading),
            (Metric::Speed, display) => {
                let shown = speed_shown(readings.speed, style.kmh);
                let unit = if style.kmh { "KM/H" } else { "M/S" };
                match display {
                    Display::Graphic => self.speed_arc(svg, readings.speed, &shown, unit),
                    Display::Tape => {
                        let value = if style.kmh {
                            readings.speed * 3.6
                        } else {
                            readings.speed
                        };
                        self.tape(svg, value, &shown, unit, Mark::Trend(acceleration));
                    }
                    _ => self.speed_digits(svg, readings.speed, &shown, unit, acceleration),
                }
            }
            (Metric::Altitude | Metric::Radar, _) if in_space => {
                self.unit(
                    svg,
                    if style.metric == Metric::Altitude {
                        "MSL"
                    } else {
                        "M"
                    },
                );
                self.big(svg, 86.0, theme.get(Role::Value), "SPACE");
            }
            (Metric::Altitude, Display::Graphic) => {
                self.altitude_scale(svg, readings.altitude, readings.radar_altitude);
            }
            (Metric::Altitude, Display::Tape) => {
                let (text, unit) = metres(readings.altitude);
                let unit = if unit == "KM" { "KM MSL" } else { "M MSL" };
                self.tape(svg, readings.altitude, &text, unit, Mark::None);
            }
            (Metric::Altitude, _) => {
                let (text, unit) = metres(readings.altitude);
                self.unit(svg, "MSL");
                self.big(svg, 82.0, theme.get(Role::Value), &text);
                self.small(svg, MID, 112.0, quiet(&theme), Anchor::Middle, unit);
            }
            (Metric::Radar, Display::Graphic) => self.radar_ladder(svg, readings.radar_altitude),
            (Metric::Radar, Display::Tape) => {
                let (text, unit) = metres(readings.radar_altitude);
                self.tape(svg, readings.radar_altitude, &text, unit, Mark::Ground);
            }
            (Metric::Radar, _) => {
                let (text, unit) = metres(readings.radar_altitude);
                self.unit(svg, unit);
                self.big(svg, 84.0, theme.get(Role::Value), &text);
                self.hatch(svg, 22.0, 100.0, 100.0, 9.0);
            }
            (Metric::Vertical, Display::Graphic) => self.zero_bar(svg, readings.vertical_speed),
            (Metric::Vertical, Display::Tape) => {
                let text = vertical_shown(readings.vertical_speed);
                self.tape(svg, readings.vertical_speed, &text, "M/S", Mark::Zero);
            }
            (Metric::Vertical, _) => self.vertical_digits(svg, readings.vertical_speed),
            (Metric::Density, Display::Graphic) => {
                self.layers(svg, readings.atmospheric_density);
            }
            (Metric::Density, _) => self.density_digits(svg, readings.atmospheric_density),
        }
    }

    fn heading_digits(&self, svg: &mut Svg, heading: f32) {
        let theme = Theme::current();
        self.header(svg, None, None);
        self.big(
            svg,
            82.0,
            theme.get(Role::Value),
            &format!("{:03}", degrees(heading)),
        );
        let point = cardinal(heading);
        let size = 18.0;
        let width = FontFace::Condensed.width(point, size) + 14.0;
        svg.rect(
            MID - width / 2.0,
            94.0,
            width,
            24.0,
            2.0,
            &self.hue.to_string(),
            1.0,
        );
        svg.text_in(
            MID,
            112.0,
            size,
            theme.get(Role::Face),
            Anchor::Middle,
            point,
            None,
            FontFace::Condensed,
            false,
        );
    }

    fn heading_scale(&self, svg: &mut Svg, heading: f32) {
        let theme = Theme::current();
        self.header(svg, None, None);
        let (box_left, box_top, box_width, box_height) = (40.0, 42.0, 64.0, 28.0);
        svg.raw(&format!(
            r#"<rect x="{}" y="{}" width="{}" height="{}" rx="2" fill="{}" stroke="{}" stroke-width="2"/><path d="M{} {}L{} {}L{} {}Z" fill="{}"/>"#,
            n(box_left),
            n(box_top),
            n(box_width),
            n(box_height),
            theme.get(Role::Face),
            self.hue,
            n(MID - 5.0),
            n(box_top + box_height),
            n(MID + 5.0),
            n(box_top + box_height),
            n(MID),
            n(box_top + box_height + 6.0),
            self.hue
        ));
        line(
            svg,
            self.font,
            MID,
            box_top + 23.0,
            Slot::new(box_width - 8.0, 24.0, 12.0),
            theme.get(Role::Value),
            Anchor::Middle,
            &format!("{:03}", degrees(heading)),
        );
        let per_degree = 2.0;
        let (top, clip) = (84.0, (LEFT + 4.0, RIGHT - 4.0));
        let mut ticks = String::new();
        let first = ((heading - 30.0) / 5.0).floor() as i32 * 5;
        for mark in (first..=first + 60).step_by(5) {
            let x = MID + (mark as f32 - heading) * per_degree;
            if x < clip.0 || x > clip.1 {
                continue;
            }
            let long = mark.rem_euclid(15) == 0;
            ticks.push_str(&format!(
                "M{} {}V{}",
                n(x),
                n(top),
                n(top + if long { 12.0 } else { 7.0 })
            ));
            if long {
                let bearing = mark.rem_euclid(360);
                let label =
                    cardinal_at(bearing).map_or_else(|| format!("{bearing:03}"), str::to_owned);
                let color = if cardinal_at(bearing).is_some() {
                    self.hue
                } else {
                    quiet(&theme)
                };
                svg.text_in(
                    x,
                    116.0,
                    15.0,
                    color,
                    Anchor::Middle,
                    &label,
                    None,
                    FontFace::Condensed,
                    false,
                );
            }
        }
        svg.raw(&format!(
            r#"<path d="{ticks}" stroke="{}" stroke-width="1.5"/>"#,
            self.hue
        ));
    }

    fn heading_tape(&self, svg: &mut Svg, heading: f32) {
        let theme = Theme::current();
        self.header(svg, None, None);
        let per_degree = 2.2;
        let mut ticks = String::new();
        let first = ((heading - 30.0) / 5.0).floor() as i32 * 5;
        for mark in (first..=first + 60).step_by(5) {
            let x = MID + (mark as f32 - heading) * per_degree;
            if !(LEFT + 4.0..=RIGHT - 4.0).contains(&x) {
                continue;
            }
            let long = mark.rem_euclid(15) == 0;
            ticks.push_str(&format!(
                "M{} {}V{}",
                n(x),
                n(if long { 110.0 } else { 114.0 }),
                n(120.0)
            ));
        }
        svg.raw(&format!(
            r#"<path d="{ticks}" stroke="{}" stroke-width="1.5"/>"#,
            sunk(&theme, self.hue, 0.8)
        ));
        let left = ((heading - 7.5) / 15.0).floor() as i32 * 15;
        for (x, anchor, bearing) in [
            (LEFT + 4.0, Anchor::Start, left),
            (RIGHT - 4.0, Anchor::End, left + 45),
        ] {
            svg.text_in(
                x,
                86.0,
                14.0,
                quiet(&theme),
                anchor,
                &format!("{:03}", bearing.rem_euclid(360)),
                None,
                FontFace::Condensed,
                false,
            );
        }
        let (box_left, box_top, box_width, box_height) = (44.0, 44.0, 56.0, 80.0);
        tape::lens_box(
            svg, self.hue, box_left, box_top, box_width, box_height, true,
        );
        line(
            svg,
            self.font,
            MID,
            88.0,
            Slot::new(box_width - 8.0, 26.0, 12.0),
            theme.get(Role::Value),
            Anchor::Middle,
            &format!("{:03}", degrees(heading)),
        );
        svg.text_in(
            MID,
            112.0,
            15.0,
            self.hue,
            Anchor::Middle,
            cardinal(heading),
            None,
            FontFace::Condensed,
            false,
        );
    }

    fn compass(&self, svg: &mut Svg, heading: f32) {
        let theme = Theme::current();
        self.header(svg, None, None);
        let (cx, cy, radius) = (MID, 176.0, 120.0);
        let span = 34.0_f32;
        svg.define(&format!(
            r#"<clipPath id="fi-card"><rect x="{}" y="40" width="{}" height="80"/></clipPath>"#,
            n(LEFT + 3.0),
            n(RIGHT - LEFT - 6.0)
        ));
        svg.raw(r#"<g clip-path="url(#fi-card)">"#);
        let point = |bearing: f32, inset: f32| {
            let angle = (bearing - heading).to_radians();
            (
                cx + (radius - inset) * angle.sin(),
                cy - (radius - inset) * angle.cos(),
            )
        };
        let (start, end) = (point(heading - span, 0.0), point(heading + span, 0.0));
        let mut path = format!(
            "M{} {}A{radius} {radius} 0 0 1 {} {}",
            n(start.0),
            n(start.1),
            n(end.0),
            n(end.1)
        );
        let first = ((heading - span) / 5.0).ceil() as i32 * 5;
        let mut mark = first;
        while (mark as f32) <= heading + span {
            let long = mark.rem_euclid(30) == 0;
            let length = if long {
                10.0
            } else if mark.rem_euclid(10) == 0 {
                7.0
            } else {
                4.0
            };
            let (outer, inner) = (point(mark as f32, 0.0), point(mark as f32, length));
            path.push_str(&format!(
                "M{} {}L{} {}",
                n(outer.0),
                n(outer.1),
                n(inner.0),
                n(inner.1)
            ));
            if long {
                let bearing = mark.rem_euclid(360);
                let at = point(mark as f32, 26.0);
                let (label, color) = match cardinal_at(bearing) {
                    Some(word) => (word.to_owned(), self.hue),
                    None => ((bearing / 10).to_string(), quiet(&theme)),
                };
                svg.text_in(
                    at.0,
                    at.1 + 5.0,
                    15.0,
                    color,
                    Anchor::Middle,
                    &label,
                    None,
                    FontFace::Condensed,
                    false,
                );
            }
            mark += 5;
        }
        svg.raw(&format!(
            r#"<path d="{path}" fill="none" stroke="{}" stroke-width="1.6"/></g>"#,
            self.hue
        ));
        let tip = cy - radius;
        svg.raw(&format!(
            r#"<path d="M{} {}L{} {}L{} {}Z" fill="{}"/>"#,
            n(MID - 5.0),
            n(tip - 9.0),
            n(MID + 5.0),
            n(tip - 9.0),
            n(MID),
            n(tip - 1.0),
            theme.get(Role::Value)
        ));
        line(
            svg,
            self.font,
            MID,
            122.0,
            Slot::new(80.0, 34.0, 14.0),
            theme.get(Role::Value),
            Anchor::Middle,
            &format!("{:03}", degrees(heading)),
        );
    }

    fn rose(&self, svg: &mut Svg, heading: f32) {
        let theme = Theme::current();
        let (cx, cy, radius) = (MID, 78.0, 52.0);
        let point = |bearing: f32, inset: f32| {
            let angle = (bearing - heading).to_radians();
            (
                cx + (radius - inset) * angle.sin(),
                cy - (radius - inset) * angle.cos(),
            )
        };
        let mut path = String::new();
        for mark in (0..360).step_by(5) {
            let length = if mark % 30 == 0 {
                9.0
            } else if mark % 10 == 0 {
                6.0
            } else {
                3.5
            };
            let (outer, inner) = (point(mark as f32, 0.0), point(mark as f32, length));
            path.push_str(&format!(
                "M{} {}L{} {}",
                n(outer.0),
                n(outer.1),
                n(inner.0),
                n(inner.1)
            ));
        }
        svg.raw(&format!(
            r#"<path d="{path}" stroke="{}" stroke-width="1.6"/>"#,
            self.hue
        ));
        for bearing in (0..360).step_by(30) {
            let (word, size, color) = match cardinal_at(bearing) {
                Some(word) if bearing == 0 => (word.to_owned(), 19.0, self.hue),
                Some(word) => (word.to_owned(), 19.0, theme.get(Role::Value)),
                None => ((bearing / 10).to_string(), 12.0, quiet(&theme)),
            };
            let at = point(bearing as f32, 18.0);
            svg.text_in(
                at.0,
                at.1 + size * 0.36,
                size,
                color,
                Anchor::Middle,
                &word,
                None,
                FontFace::Condensed,
                false,
            );
        }
        svg.raw(&format!(
            r#"<path d="M{} {}L{} {}L{} {}Z" fill="{}"/>"#,
            n(cx - 6.0),
            n(cy - radius - 10.0),
            n(cx + 6.0),
            n(cy - radius - 10.0),
            n(cx),
            n(cy - radius + 2.0),
            theme.get(Role::Value)
        ));
        line(
            svg,
            self.font,
            cx,
            cy + 10.0,
            Slot::new(42.0, 28.0, 12.0),
            theme.get(Role::Value),
            Anchor::Middle,
            &format!("{:03}", degrees(heading)),
        );
    }

    fn speed_digits(
        &self,
        svg: &mut Svg,
        speed: f32,
        shown: &str,
        unit: &str,
        acceleration: Option<f32>,
    ) {
        let theme = Theme::current();
        self.unit(svg, unit);
        self.big(svg, 78.0, theme.get(Role::Value), shown);
        self.bar(svg, 90.0, log_ratio(speed, self.style.top()), None);
        if let Some(acceleration) = acceleration {
            let text = if acceleration.abs() < LEVEL {
                "STEADY".to_owned()
            } else {
                format!("{:+.0} M/S²", acceleration)
            };
            self.small(svg, MID, 116.0, quiet(&theme), Anchor::Middle, &text);
        }
    }

    fn speed_arc(&self, svg: &mut Svg, speed: f32, shown: &str, unit: &str) {
        let theme = Theme::current();
        self.header(svg, None, None);
        let (cx, cy, radius) = (MID, 82.0, 36.0);
        let (from, sweep) = (135.0_f32, 270.0_f32);
        let arc = |ratio: f32| {
            let end = (from + sweep * ratio).to_radians();
            let start = from.to_radians();
            format!(
                "M{} {}A{radius} {radius} 0 {} 1 {} {}",
                n(cx + radius * start.cos()),
                n(cy + radius * start.sin()),
                u8::from(sweep * ratio > 180.0),
                n(cx + radius * end.cos()),
                n(cy + radius * end.sin())
            )
        };
        svg.raw(&format!(
            r#"<path d="{}" fill="none" stroke="{}" stroke-width="7"/>"#,
            arc(1.0),
            sunk(&theme, self.hue, 0.3)
        ));
        let ratio = log_ratio(speed, self.style.top());
        if ratio > 0.002 {
            svg.raw(&format!(
                r#"<path d="{}" fill="none" stroke="{}" stroke-width="7"/>"#,
                arc(ratio),
                self.hue
            ));
        }
        line(
            svg,
            self.font,
            cx,
            cy + 9.0,
            Slot::new(radius * 2.0 - 16.0, 28.0, 10.0),
            theme.get(Role::Value),
            Anchor::Middle,
            shown,
        );
        self.small(svg, MID, 124.0, quiet(&theme), Anchor::Middle, unit);
    }

    fn altitude_scale(&self, svg: &mut Svg, altitude: f32, radar: f32) {
        let theme = Theme::current();
        self.unit(svg, "MSL");
        let (middle, step) = (70.0, altitude_step(altitude));
        let per_unit = 40.0 / step;
        let (column, top, bottom) = (112.0, 42.0, 124.0);
        let ground = middle + radar * per_unit;
        if ground < bottom {
            let from = ground.max(top);
            self.hatch(
                svg,
                column - 6.0,
                from,
                RIGHT - 4.0 - (column - 6.0),
                bottom - from,
            );
        }
        let mut ticks = String::new();
        let minor = step / 5.0;
        let first = ((altitude - (bottom - middle) / per_unit) / minor).floor() as i64;
        for index in first..first + 30 {
            let value = index as f32 * minor;
            let y = middle - (value - altitude) * per_unit;
            if y < top || y > bottom {
                continue;
            }
            let long = index.rem_euclid(5) == 0;
            ticks.push_str(&format!(
                "M{} {}H{}",
                n(column),
                n(y),
                n(column + if long { 12.0 } else { 6.0 })
            ));
        }
        svg.raw(&format!(
            r#"<path d="{ticks}" stroke="{}" stroke-width="1.5"/>"#,
            sunk(&theme, self.hue, 0.85)
        ));
        let (text, _) = metres(altitude);
        let (box_left, box_top, box_width, box_height) = (LEFT + 4.0, middle - 15.0, 76.0, 30.0);
        svg.raw(&format!(
            r#"<path d="M{} {}H{}L{} {}L{} {}H{}Z" fill="{}" stroke="{}" stroke-width="2" stroke-linejoin="round"/>"#,
            n(box_left),
            n(box_top),
            n(box_left + box_width),
            n(box_left + box_width + 9.0),
            n(middle),
            n(box_left + box_width),
            n(box_top + box_height),
            n(box_left),
            theme.get(Role::Face),
            self.hue
        ));
        line(
            svg,
            self.font,
            box_left + box_width / 2.0,
            middle + 9.0,
            Slot::new(box_width - 8.0, 26.0, 11.0),
            theme.get(Role::Value),
            Anchor::Middle,
            &text,
        );
        let (ground_text, unit) = metres(altitude - radar);
        let ground_text = if unit == "KM" {
            format!("GND {ground_text} KM")
        } else {
            format!("GND {ground_text}")
        };
        line(
            svg,
            FontFace::Condensed,
            LEFT + 4.0,
            112.0,
            Slot::new(column - LEFT - 12.0, 15.0, 9.0),
            quiet(&theme),
            Anchor::Start,
            &ground_text,
        );
    }

    fn radar_ladder(&self, svg: &mut Svg, radar: f32) {
        let theme = Theme::current();
        let (text, unit) = metres(radar);
        self.unit(svg, unit);
        let (left, width, top, bottom) = (24.0, 10.0, 44.0, 122.0);
        let at = |metres: f32| bottom - (bottom - top) * radar_ratio(metres);
        svg.rect(
            left,
            top,
            width,
            bottom - top,
            0.0,
            &sunk(&theme, self.hue, 0.25).to_string(),
            1.0,
        );
        let y = at(radar);
        svg.rect(left, y, width, bottom - y, 0.0, &self.hue.to_string(), 1.0);
        svg.raw(&format!(
            r#"<path d="M{} {}H{}" stroke="{}" stroke-width="2.5"/>"#,
            n(left - 4.0),
            n(y),
            n(left + width + 4.0),
            theme.get(Role::Value)
        ));
        for (mark, word) in [(10.0, "10"), (100.0, "100"), (1000.0, "1K")] {
            svg.text_in(
                left + width + 7.0,
                at(mark) + 4.5,
                13.0,
                quiet(&theme),
                Anchor::Start,
                word,
                None,
                FontFace::Condensed,
                false,
            );
        }
        line(
            svg,
            self.font,
            RIGHT - 4.0,
            96.0,
            Slot::new(56.0, 36.0, 12.0),
            theme.get(Role::Value),
            Anchor::End,
            &text,
        );
    }

    fn vertical_digits(&self, svg: &mut Svg, speed: f32) {
        let theme = Theme::current();
        self.unit(svg, "M/S");
        let (word, color) = if speed >= LEVEL {
            ("CLIMB", self.hue)
        } else if speed <= -LEVEL {
            ("DESCEND", self.hue)
        } else {
            ("LEVEL", quiet(&theme))
        };
        let (tip, base) = if speed >= LEVEL {
            (40.0, 50.0)
        } else if speed <= -LEVEL {
            (50.0, 40.0)
        } else {
            (45.0, 45.0)
        };
        if speed.abs() >= LEVEL {
            svg.raw(&format!(
                r#"<path d="M{} {}L{} {}L{} {}Z" fill="{color}"/>"#,
                n(MID - 9.0),
                n(base),
                n(MID + 9.0),
                n(base),
                n(MID),
                n(tip)
            ));
        } else {
            svg.raw(&format!(
                r#"<path d="M{} 45H{}" stroke="{color}" stroke-width="2.5"/>"#,
                n(MID - 9.0),
                n(MID + 9.0)
            ));
        }
        self.big(svg, 90.0, theme.get(Role::Value), &vertical_shown(speed));
        self.small(svg, MID, 116.0, color, Anchor::Middle, word);
    }

    fn zero_bar(&self, svg: &mut Svg, speed: f32) {
        let theme = Theme::current();
        self.unit(svg, "M/S");
        let (left, width, top, bottom) = (24.0, 12.0, 44.0, 122.0);
        let zero = (top + bottom) / 2.0;
        svg.rect(
            left,
            top,
            width,
            bottom - top,
            0.0,
            &sunk(&theme, self.hue, 0.25).to_string(),
            1.0,
        );
        let ratio = (speed / VS_FULL).clamp(-1.0, 1.0);
        let end = zero - ratio * (zero - top);
        svg.rect(
            left,
            end.min(zero),
            width,
            (end - zero).abs(),
            0.0,
            &self.hue.to_string(),
            1.0,
        );
        svg.raw(&format!(
            r#"<path d="M{} {}H{}" stroke="{}" stroke-width="2.5"/>"#,
            n(left - 4.0),
            n(zero),
            n(left + width + 4.0),
            theme.get(Role::Value)
        ));
        for (word, baseline) in [("UP", top + 11.0), ("DN", bottom - 1.0)] {
            svg.text_in(
                left + width + 7.0,
                baseline,
                13.0,
                quiet(&theme),
                Anchor::Start,
                word,
                None,
                FontFace::Condensed,
                false,
            );
        }
        let whole = speed.round();
        let text = if whole == 0.0 {
            "0".to_owned()
        } else {
            format!("{whole:+.0}")
        };
        line(
            svg,
            self.font,
            RIGHT - 4.0,
            96.0,
            Slot::new(60.0, 36.0, 12.0),
            theme.get(Role::Value),
            Anchor::End,
            &text,
        );
    }

    fn density_digits(&self, svg: &mut Svg, density: f32) {
        let theme = Theme::current();
        self.unit(svg, "KG/M³");
        self.big(svg, 78.0, theme.get(Role::Value), &density_shown(density));
        let reference = self.style.density_ref();
        let most = reference * 1.25;
        self.bar(svg, 90.0, density / most, Some(reference / most));
        self.small(
            svg,
            MID,
            116.0,
            quiet(&theme),
            Anchor::Middle,
            band(density).1,
        );
    }

    fn layers(&self, svg: &mut Svg, density: f32) {
        let theme = Theme::current();
        self.header(
            svg,
            None,
            Some((&density_shown(density), theme.get(Role::Value))),
        );
        let current = band(density).0;
        for (index, word) in BANDS.iter().enumerate() {
            let top = 44.0 + index as f32 * 20.0;
            let alpha = 0.25 + 0.25 * index as f32;
            svg.rect(
                26.0,
                top,
                16.0,
                16.0,
                1.0,
                &sunk(&theme, self.hue, alpha).to_string(),
                1.0,
            );
            let lit = index == current;
            if lit {
                svg.raw(&format!(
                    r#"<path d="M{} {}L{} {}L{} {}Z" fill="{}"/>"#,
                    n(LEFT + 3.0),
                    n(top + 3.0),
                    n(LEFT + 3.0),
                    n(top + 13.0),
                    n(LEFT + 9.0),
                    n(top + 8.0),
                    theme.get(Role::Value)
                ));
                svg.rect(25.0, top - 1.0, 18.0, 18.0, 1.0, &self.hue.to_string(), 1.0);
            }
            svg.text_in(
                50.0,
                top + 14.0,
                16.0,
                if lit {
                    theme.get(Role::Value)
                } else {
                    quiet(&theme)
                },
                Anchor::Start,
                word,
                None,
                FontFace::Condensed,
                false,
            );
        }
    }

    fn bar(&self, svg: &mut Svg, top: f32, ratio: f32, tick: Option<f32>) {
        let theme = Theme::current();
        let (left, width, height) = (LEFT + 8.0, RIGHT - LEFT - 16.0, 6.0);
        svg.rect(
            left,
            top,
            width,
            height,
            0.0,
            &sunk(&theme, self.hue, 0.25).to_string(),
            1.0,
        );
        svg.rect(
            left,
            top,
            width * ratio.clamp(0.0, 1.0),
            height,
            0.0,
            &self.hue.to_string(),
            1.0,
        );
        if let Some(tick) = tick {
            let x = left + width * tick.clamp(0.0, 1.0);
            svg.raw(&format!(
                r#"<path d="M{} {}V{}" stroke="{}" stroke-width="2"/>"#,
                n(x),
                n(top - 4.0),
                n(top + height + 4.0),
                theme.get(Role::Value)
            ));
        }
    }

    fn hatch(&self, svg: &mut Svg, left: f32, top: f32, width: f32, height: f32) {
        tape::hatch(svg, self.hue, left, top, width, height);
    }

    fn tape(&self, svg: &mut Svg, value: f32, shown: &str, unit: &str, mark: Mark) {
        let theme = Theme::current();
        let low_unit = matches!(mark, Mark::None | Mark::Trend(_));
        if low_unit {
            self.header(svg, None, None);
        } else {
            self.unit(svg, unit);
        }
        let metric = self.style.metric;
        tape::draw(
            svg,
            &Tape {
                value,
                step: tape_step(metric, value),
                shown,
                unit: low_unit.then_some(unit),
                color: self.hue,
                value_color: theme.get(Role::Value),
                scale_color: quiet(&theme),
                font: self.font,
                mark,
                label: &|at| scale_label(metric, at),
            },
        );
    }
}

const BANDS: [&str; 4] = ["VAC", "THIN", "MID", "DENSE"];

/// The atmosphere band a density falls in, top of the ladder first, in kg/m³.
fn band(density: f32) -> (usize, &'static str) {
    let index = if density < 0.01 {
        0
    } else if density < 0.3 {
        1
    } else if density < 0.9 {
        2
    } else {
        3
    };
    (index, BANDS[index])
}

#[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)] // 0..360
fn degrees(heading: f32) -> u32 {
    (heading.rem_euclid(360.0).round() as u32) % 360
}

fn cardinal(heading: f32) -> &'static str {
    const POINTS: [&str; 8] = ["N", "NE", "E", "SE", "S", "SW", "W", "NW"];
    #[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)] // 0..8
    let index = ((heading.rem_euclid(360.0) + 22.5) / 45.0) as usize % 8;
    POINTS[index]
}

fn cardinal_at(bearing: i32) -> Option<&'static str> {
    match bearing {
        0 => Some("N"),
        90 => Some("E"),
        180 => Some("S"),
        270 => Some("W"),
        _ => None,
    }
}

fn grouped(value: f32) -> String {
    #[allow(clippy::cast_possible_truncation)] // under ten thousand km
    let whole = value.round() as i64;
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
}

/// A height as the key prints it, and its unit: metres, or km from ten thousand.
fn metres(height: f32) -> (String, &'static str) {
    if height.abs() >= 10_000.0 {
        (format!("{:.2}", height / 1000.0), "KM")
    } else {
        (grouped(height), "M")
    }
}

fn speed_shown(speed: f32, kmh: bool) -> String {
    let value = if kmh { speed * 3.6 } else { speed };
    if value.abs() >= 100_000.0 {
        format!("{:.0}K", value / 1000.0)
    } else if value.abs() >= 10_000.0 {
        format!("{:.1}K", value / 1000.0)
    } else {
        format!("{:.0}", value.round() + 0.0)
    }
}

fn vertical_shown(speed: f32) -> String {
    if speed.abs() < 0.05 {
        "0.0".to_owned()
    } else if speed.abs() >= 100.0 {
        format!("{speed:+.0}")
    } else {
        format!("{speed:+.1}")
    }
}

fn density_shown(density: f32) -> String {
    if density >= 0.1 {
        format!("{density:.2}")
    } else {
        format!("{:.3}", density.max(0.0))
    }
}

/// Speed on a log scale, a hover at 0 and `top` at 1.
fn log_ratio(speed: f32, top: f32) -> f32 {
    ((1.0 + speed.max(0.0)).log10() / (1.0 + top).log10()).clamp(0.0, 1.0)
}

/// Radar altitude on the ladder's log scale: 3 m at the foot, 3 km at the head.
fn radar_ratio(height: f32) -> f32 {
    ((height.max(1.0).log10() - 0.5) / 3.0).clamp(0.0, 1.0)
}

fn altitude_step(altitude: f32) -> f32 {
    if altitude.abs() >= 10_000.0 {
        1000.0
    } else {
        100.0
    }
}

fn tape_step(metric: Metric, value: f32) -> f32 {
    let size = value.abs();
    match metric {
        Metric::Altitude => altitude_step(value),
        Metric::Vertical => {
            if size < 50.0 {
                10.0
            } else {
                50.0
            }
        }
        _ => {
            if size < 100.0 {
                10.0
            } else if size < 2000.0 {
                100.0
            } else {
                1000.0
            }
        }
    }
}

fn scale_label(metric: Metric, at: f32) -> String {
    match metric {
        Metric::Vertical => format!("{at:+.0}").replace("+0", "0"),
        Metric::Altitude | Metric::Radar if at.abs() >= 10_000.0 => {
            format!("{:.0}K", at / 1000.0)
        }
        _ => grouped(at),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn style(metric: &str, display: &str) -> FlightStyle {
        FlightStyle::from_settings(&json!({ "fi_metric": metric, "fi_display": display }))
    }

    #[test]
    fn a_display_a_metric_has_no_picture_for_falls_back_to_digits() {
        assert_eq!(style("heading", "rose").display, Display::Rose);
        assert_eq!(style("speed", "rose").display, Display::Digits);
        assert_eq!(style("density", "tape").display, Display::Digits);
        assert_eq!(style("density", "graphic").display, Display::Graphic);
        assert_eq!(style("radar", "tape").display, Display::Tape);
        assert_eq!(style("nonsense", "nonsense").metric, Metric::Heading);
    }

    #[test]
    fn numbers_read_as_the_key_prints_them() {
        assert_eq!(metres(1769.4), ("1,769".to_owned(), "M"));
        assert_eq!(metres(12_480.0), ("12.48".to_owned(), "KM"));
        assert_eq!(metres(-12.0), ("-12".to_owned(), "M"));
        assert_eq!(speed_shown(1215.2, false), "1215");
        assert_eq!(speed_shown(100.0, true), "360");
        assert_eq!(vertical_shown(12.44), "+12.4");
        assert_eq!(vertical_shown(-0.01), "0.0");
        assert_eq!(density_shown(1.058), "1.06");
        assert_eq!(density_shown(0.0421), "0.042");
        assert_eq!(cardinal(352.0), "N");
        assert_eq!(cardinal(46.0), "NE");
        assert_eq!(degrees(359.7), 0);
        assert_eq!(band(1.06).1, "DENSE");
        assert_eq!(band(0.0).1, "VAC");
    }

    #[test]
    fn the_tape_labels_the_round_values_either_side() {
        let step = tape_step(Metric::Speed, 1215.0);
        assert_eq!(tape::neighbours(1215.0, step), (1300.0, 1100.0));
        assert_eq!(scale_label(Metric::Vertical, 0.0), "0");
        assert_eq!(scale_label(Metric::Vertical, 20.0), "+20");
    }

    #[test]
    fn the_trend_waits_for_half_a_second_of_speeds() {
        let frame = |speed: f32| {
            let mut frame = crate::demo::frame_at(3.0);
            frame
                .vehicle
                .as_mut()
                .and_then(|vehicle| vehicle.state.as_mut())
                .and_then(|state| state.flight.as_mut())
                .and_then(|flight| flight.instruments.as_mut())
                .expect("the demo flies")
                .speed = speed;
            frame
        };
        let start = Instant::now();
        let mut trend = Trend::default();
        assert_eq!(trend.observe(Some(&frame(100.0)), start), None);
        assert_eq!(
            trend.observe(Some(&frame(101.0)), start + Duration::from_millis(200)),
            None
        );
        let rate = trend
            .observe(Some(&frame(110.0)), start + Duration::from_millis(1000))
            .expect("a second of speeds");
        assert!((rate - 10.0).abs() < 0.01, "{rate}");
        assert_eq!(
            trend.observe(None, start + Duration::from_millis(1100)),
            None
        );
    }

    #[test]
    fn every_metric_and_display_draws_differently() {
        let frame = crate::demo::frame_at(3.0);
        let readings = Readings::of(&frame).expect("the demo flies");
        let reading = Reading::Flying {
            readings,
            acceleration: Some(4.0),
        };
        let face = Face::from_settings(&json!({}), false, FaceKind::Drawn);
        let mut seen = std::collections::HashSet::new();
        for metric in [
            "heading", "speed", "altitude", "radar", "vertical", "density",
        ] {
            for display in ["digits", "graphic", "tape", "compass", "rose"] {
                let style = style(metric, display);
                if style.display != display_for(style.metric, style.display) {
                    continue;
                }
                let drawn = picture(&style, &face, &reading).digest();
                let fallback = style.display == Display::Digits && display != "digits";
                assert!(seen.insert(drawn) || fallback, "{metric} {display}");
            }
        }
        assert_eq!(seen.len(), 6 * 3 - 1 + 2);
    }

    #[test]
    fn no_ship_and_no_game_draw_their_own_faces() {
        let face = Face::from_settings(&json!({}), false, FaceKind::Drawn);
        let style = style("speed", "digits");
        assert_ne!(
            picture(&style, &face, &Reading::NoData).digest(),
            picture(&style, &face, &Reading::NoShip).digest()
        );
    }

    fn drawn(metric: &str, display: &str, size: &str) -> String {
        let frame = crate::demo::frame_at(3.0);
        let reading = Reading::Flying {
            readings: Readings::of(&frame).expect("the demo flies"),
            acceleration: Some(4.0),
        };
        let style = FlightStyle::from_settings(
            &json!({ "fi_metric": metric, "fi_display": display, "label_size": size }),
        );
        let face = Face::from_settings(&json!({}), false, FaceKind::Drawn);
        picture(&style, &face, &reading)
            .finish()
            .as_str()
            .to_owned()
    }

    #[test]
    fn flight_label_obeys_an_explicit_size() {
        for (size, nominal) in [("s", 16.0), ("m", 20.0), ("l", 26.0), ("xl", 32.0)] {
            let document = drawn("heading", "digits", size);
            assert_eq!(label::size_of(&document, "HDG"), nominal, "{size}");
        }
    }

    #[test]
    fn flight_auto_label_is_centred_on_the_spot_row() {
        let document = drawn("heading", "digits", "");
        label::assert_centred(&document, "HDG", label::STANDARD.0);
        assert_eq!(document, drawn("heading", "digits", "nonsense"));
    }

    #[test]
    fn flight_xl_label_clears_the_body() {
        for metric in [
            "heading", "speed", "altitude", "radar", "vertical", "density",
        ] {
            for display in ["digits", "graphic", "tape", "compass"] {
                let document = drawn(metric, display, "xl");
                let label = FlightStyle::from_settings(&json!({ "fi_metric": metric }))
                    .label()
                    .to_owned();
                if document.contains(&format!(">{label}<")) {
                    label::assert_clear(&document, &label);
                }
            }
        }
    }
}
