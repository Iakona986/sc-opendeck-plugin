//! The quantum drive key: one picture per travel phase, from off through alignment, flight and cooldown.

use sc_telemetry_proto::v1::{QuantumTravelState, TelemetryStreamResponse};
use serde_json::Value as Json;

use crate::keys::quantum_travel::{self, Approach, Flight, Phase};
use crate::keys::KeyInstance;
use crate::outbound::{DrainClass, KeyUpdate};
use crate::render::fit::{self, Slot};
use crate::render::font::Face as FontFace;
use crate::render::gauge::TextSize;
use crate::render::label::{self, Room};
use crate::render::quantum_face::{self, Arrival, Badge};
use crate::render::svg::{self, Anchor, Svg};
use crate::render::{art, Layer};
use crate::style::{self, Face, FaceKind, Rgb, Role, Shade, Theme};
use crate::tick::RenderContext;

pub mod keys {
    pub const PRESS: &str = "qt_press";
    pub const DESTINATION: &str = "qt_show_dest";
    pub const FLIGHT: &str = "qt_flight";
    pub const BARS: &str = "qt_bars";
    pub const FRAME: &str = "qt_frame";
    pub const READY_COLOR: &str = "qt_ready_color";
    pub const ALIGN_COLOR: &str = "qt_align_color";
    pub const TRAVEL_COLOR: &str = "qt_travel_color";
    pub const ACTIVE_COLOR: &str = "qt_active_color";
}

/// What a press fires unless the key is set to another action or to nothing.
pub const PRESS_ACTION: &str = "v_toggle_qdrive_engagement";

/// Selects the quantum master mode; the Navigation dial's push.
pub const QUANTUM_MODE_ACTION: &str = "v_set_quantum_mode";

pub const MOTION_STEPS: u64 = 16;
/// Destination names longer than this are cut with an ellipsis.
const NAME_CHARS: usize = 11;
const LEFT: f32 = 14.0;
const RIGHT: f32 = 130.0;
/// The header sits inside the frame's rounded corners, its label sized like other keys' labels.
const HEAD_LEFT: f32 = 20.0;
const HEAD_RIGHT: f32 = 124.0;
const HEAD_BASELINE: f32 = 34.0;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum State {
    Unknown,
    Off,
    Ready,
    Aligning,
    Traveling,
    Cooldown,
}

impl State {
    fn of(value: i32) -> Self {
        match QuantumTravelState::try_from(value) {
            Ok(QuantumTravelState::Off) => State::Off,
            Ok(QuantumTravelState::Idle) => State::Ready,
            Ok(QuantumTravelState::Aligning) => State::Aligning,
            Ok(QuantumTravelState::Traveling) => State::Traveling,
            Ok(QuantumTravelState::Cooldown) => State::Cooldown,
            Ok(QuantumTravelState::Unspecified) | Err(_) => State::Unknown,
        }
    }

    #[must_use]
    pub fn word(self) -> &'static str {
        match self {
            State::Unknown => "---",
            State::Off => "OFF",
            State::Ready => "READY",
            State::Aligning => "ALIGN",
            State::Traveling => "TRAVEL",
            State::Cooldown => "COOL",
        }
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct Reading<'a> {
    pub state: State,
    pub spool: f32,
    pub calibration: f32,
    pub destination: Option<&'a str>,
    /// Seconds to arrival, set only while travelling.
    pub eta: Option<f32>,
    /// Meters left to travel, set only while travelling.
    pub distance: Option<f64>,
}

/// The drive's state; `None` when the vehicle has no quantum drive or there is no vehicle.
#[must_use]
pub fn reading(frame: &TelemetryStreamResponse) -> Option<Reading<'_>> {
    let qt = frame
        .vehicle
        .as_ref()?
        .state
        .as_ref()?
        .quantum_travel
        .as_ref()?;
    let destination = qt
        .destination
        .as_ref()
        .map(|place| place.display_name.trim())
        .filter(|name| !name.is_empty());
    Some(Reading {
        state: State::of(qt.state),
        spool: unit(qt.spool_ratio),
        calibration: unit(qt.calibration_ratio),
        destination,
        eta: qt.eta_seconds.filter(|eta| eta.is_finite() && *eta >= 0.0),
        distance: qt
            .remaining_distance_m
            .filter(|meters| meters.is_finite() && *meters >= 0.0),
    })
}

fn unit(ratio: f32) -> f32 {
    if ratio.is_finite() {
        ratio.clamp(0.0, 1.0)
    } else {
        0.0
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct QuantumStyle {
    pub destination: bool,
    /// In flight the distance leads and the countdown sits below.
    pub distance_first: bool,
    pub bars: bool,
    pub frame: bool,
    pub colours: [Rgb; 4],
    pub label_show: bool,
    pub label_size: TextSize,
    pub label: String,
    pub label_color: Rgb,
    pub font: FontFace,
}

impl QuantumStyle {
    #[must_use]
    pub fn from_settings(settings: &Json) -> Self {
        use crate::render::gauge::keys as gauge_keys;
        Self {
            destination: style::flag(settings, keys::DESTINATION, true),
            distance_first: style::text(settings, keys::FLIGHT) == Some("distance"),
            bars: style::flag(settings, keys::BARS, true),
            frame: style::flag(settings, keys::FRAME, true),
            colours: [
                style::color(settings, keys::READY_COLOR, Shade::Role(Role::Ready)),
                style::color(settings, keys::ALIGN_COLOR, Shade::Role(Role::Caution)),
                style::color(settings, keys::TRAVEL_COLOR, Shade::Role(Role::Mode)),
                style::color(settings, keys::ACTIVE_COLOR, Shade::Role(Role::Active)),
            ],
            label_show: style::flag(settings, gauge_keys::LABEL_SHOW, true),
            label_size: label::setting(settings),
            label: style::text(settings, gauge_keys::LABEL_TEXT)
                .unwrap_or("QDRIVE")
                .to_owned(),
            label_color: style::color(settings, gauge_keys::LABEL_COLOR, Shade::Role(Role::Label)),
            font: style::text(settings, gauge_keys::VALUE_FONT)
                .and_then(FontFace::parse)
                .unwrap_or(FontFace::Condensed),
        }
    }

    fn ready(&self) -> Rgb {
        self.colours[0]
    }

    fn align(&self) -> Rgb {
        self.colours[1]
    }

    fn travel(&self) -> Rgb {
        self.colours[2]
    }

    fn active(&self) -> Rgb {
        self.colours[3]
    }
}

/// The action a press fires, or `None` when the key is set to do nothing.
#[must_use]
pub fn press_action(settings: &Json) -> Option<&str> {
    match style::text(settings, keys::PRESS) {
        Some("none") => None,
        Some(action) => Some(action),
        None => Some(PRESS_ACTION),
    }
}

/// Whether the key draws `phase` moving: the ramp-up stripes, the cooling shimmer, the arrival flash.
#[must_use]
pub fn animates(phase: &Phase) -> bool {
    matches!(
        phase,
        Phase::RampUp { .. }
            | Phase::Cooldown { .. }
            | Phase::Arriving { .. }
            | Phase::Charged { .. }
    )
}

/// One blink of the ready-to-jump cursor, in ticks: about a second.
pub const CURSOR_TICKS: u64 = 14;
/// The APPROACHING pulse period when it starts and when ARRIVING takes over, in ticks.
const PULSE_SLOW_TICKS: u64 = 32;
const PULSE_FAST_TICKS: u64 = 12;

/// Which of the `MOTION_STEPS` frames `phase` shows at `tick`; the arrival quickens as the trip ends.
#[must_use]
pub fn motion_step(phase: &Phase, tick: u64) -> u64 {
    if matches!(phase, Phase::Charged { .. }) {
        return tick % CURSOR_TICKS * MOTION_STEPS / CURSOR_TICKS;
    }
    let Phase::Arriving { approach, left, .. } = phase else {
        return tick % MOTION_STEPS;
    };
    let (from, to) = (
        quantum_travel::ARRIVING_LEFT,
        quantum_travel::APPROACHING_LEFT,
    );
    let period = match approach {
        Approach::Arriving if *left <= from / 3 => 2,
        Approach::Arriving => 4,
        Approach::Approaching => {
            PULSE_FAST_TICKS
                + u64::from(left.clamp(&from, &to) - from) * (PULSE_SLOW_TICKS - PULSE_FAST_TICKS)
                    / u64::from(to - from)
        }
    };
    tick % period * MOTION_STEPS / period
}

/// One breath of the cooling loop, in ticks: about two seconds.
pub(crate) const BREATH_TICKS: u64 = 28;

/// Whether the key draws `phase` moving: [`animates`], plus lights chasing round the loop.
fn moves(phase: &Phase) -> bool {
    animates(phase)
        || matches!(phase, Phase::Aligning { .. })
        || matches!(phase, Phase::Spooling { spool, calibration, .. }
            if (*spool, *calibration) != (0, 0) && quantum_travel::spool_word(*spool, *calibration) != "SPOOLED")
}

/// [`motion_step`] for the key, whose cooling loop breathes more slowly than the dial's shimmer.
fn key_step(phase: &Phase, tick: u64) -> u64 {
    if matches!(phase, Phase::Cooldown { .. }) {
        tick % BREATH_TICKS * MOTION_STEPS / BREATH_TICKS
    } else {
        motion_step(phase, tick)
    }
}

#[must_use]
pub fn render(
    context: &str,
    key: &KeyInstance,
    ctx: &RenderContext<'_>,
    phase: &Phase,
    already_showing: impl FnOnce(&str) -> bool,
) -> Option<KeyUpdate> {
    let style = QuantumStyle::from_settings(&key.settings);
    let face = Face::from_settings(&key.settings, ctx.dead, FaceKind::Drawn);
    let veil = ctx.veil();
    let stale = veil.is_some();
    let step = if moves(phase) && !stale {
        key_step(phase, ctx.tick)
    } else {
        0
    };
    let digest = format!(
        "qt{phase:?}\u{1f}{step}\u{1f}{:x}\u{1f}{}{}",
        style::hash_of(&style),
        face.digest(),
        crate::render::stale::Veil::digest(veil)
    );
    if already_showing(&digest) {
        return None;
    }
    #[allow(clippy::cast_precision_loss)] // below MOTION_STEPS
    let motion = step as f32 / MOTION_STEPS as f32;
    let image = draw(&style, &face, phase, motion, veil).ok()?;
    Some(KeyUpdate::new(
        DrainClass::Gauge,
        digest,
        vec![sd_protocol::Outbound::set_image(context, image)],
    ))
}

fn name(style: &QuantumStyle, destination: Option<&String>) -> String {
    quantum_travel::destination(
        destination
            .filter(|_| style.destination)
            .map(String::as_str),
        NAME_CHARS,
    )
}

fn name_color(style: &QuantumStyle, destination: Option<&String>, lit: Rgb) -> Rgb {
    let theme = Theme::current();
    if destination.is_some() && style.destination {
        lit
    } else {
        theme.get(Role::Absent)
    }
}

#[allow(clippy::too_many_arguments)] // a line of text and where it goes
pub(crate) fn line(
    svg: &mut Svg,
    font: FontFace,
    x: f32,
    baseline: f32,
    slot: Slot,
    color: Rgb,
    anchor: Anchor,
    text: &str,
) {
    let fitted = fit::fit_in(text, slot, font, false);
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

fn small(svg: &mut Svg, x: f32, baseline: f32, color: Rgb, anchor: Anchor, text: &str) {
    line(
        svg,
        FontFace::Condensed,
        x,
        baseline,
        Slot::new(RIGHT - LEFT, 12.0, 8.0),
        color,
        anchor,
        text,
    );
}

// Phases without a drive show the label even when it is hidden.
fn head_room(style: &QuantumStyle, phase: &Phase) -> Room {
    let shown = match phase {
        Phase::NoData | Phase::NoDrive | Phase::Off => true,
        Phase::InFlight(_) => false,
        _ => style.label_show,
    };
    if !shown {
        return Room::grown(HEAD_BASELINE, 0.0);
    }
    Room::below_spot(&style.label, style.label_size, HEAD_BASELINE)
}

// Only the label takes the label size, not a word that replaces it.
fn header(
    svg: &mut Svg,
    style: &QuantumStyle,
    room: &Room,
    left: Option<(&str, Rgb)>,
    badge: Option<&str>,
) {
    let theme = Theme::current();
    let baseline = room.baseline;
    room.header(svg, |svg| {
        let start = badge.map_or(HEAD_RIGHT, |word| {
            quantum_face::badge(
                svg,
                HEAD_RIGHT,
                19.0 + baseline - HEAD_BASELINE,
                12.0,
                word,
                Badge::Outlined,
                theme.get(Role::Label),
            )
        });
        let default = (style.label.as_str(), style.label_color);
        let (text, color) = match left {
            Some(left) => left,
            None if style.label_show => default,
            None => return,
        };
        if text == style.label {
            label::Beside::fit(text, style.label_size, start - 4.0, baseline)
                .draw(svg, color, None);
            return;
        }
        line(
            svg,
            FontFace::Condensed,
            HEAD_LEFT,
            baseline,
            Slot::new(start - HEAD_LEFT - 4.0, 20.0, 11.0),
            color,
            Anchor::Start,
            text,
        );
    });
}

/// The loop round the key's edge that carries the drive's progress.
pub(crate) const LOOP: f32 = 5.0;
/// Chase lights: one every `CHASE_GAP` of the loop, each `CHASE_LIGHT` long, as fractions of it.
const CHASE_GAP: f32 = 0.08;
const CHASE_LIGHT: f32 = 0.035;

/// The drawing on the loop; `Loop::None` draws nothing there.
pub(crate) enum Loop {
    None,
    /// Broken into dashes: no power to the drive.
    Dead(Rgb),
    /// Closed and still, at an opacity.
    Closed(Rgb, f32),
    /// A track, a lap clockwise from 12 o'clock to `done`, and lights chasing along the lap.
    Lap {
        track: Rgb,
        lap: Rgb,
        done: f32,
        chase: Option<Rgb>,
    },
}

/// The loop of a drive at work, in shades of the active colour only.
pub(crate) fn working(active: Rgb, done: f32) -> Loop {
    let theme = Theme::current();
    Loop::Lap {
        track: sunk(&theme, active, 0.25),
        lap: sunk(&theme, active, 0.55),
        done,
        chase: Some(active),
    }
}

pub(crate) fn draw_loop(svg: &mut Svg, drawn: &Loop, motion: f32) {
    match *drawn {
        Loop::None => {}
        Loop::Dead(color) => {
            let inset = svg::BEZEL + LOOP / 2.0;
            svg.raw(&format!(
                r#"<rect x="{inset}" y="{inset}" width="{side}" height="{side}" rx="{radius}" fill="none" stroke="{color}" stroke-width="{LOOP}" stroke-dasharray="9 7"/>"#,
                side = svg::SIZE - 2.0 * inset,
                radius = svg::BEZEL_RADIUS - LOOP / 2.0,
            ));
        }
        Loop::Closed(color, opacity) => svg.ring(LOOP, color, opacity, None, None),
        Loop::Lap {
            track,
            lap,
            done,
            chase,
        } => {
            svg.ring(LOOP, track, 1.0, None, None);
            let done = done.clamp(0.0, 1.0);
            if done <= 0.0 {
                return;
            }
            svg.ring_from_top(LOOP, lap, 1.0, 0.0, done, None);
            let Some(light) = chase else {
                return;
            };
            let mut start = motion * CHASE_GAP;
            while start < done {
                svg.ring_from_top(LOOP, light, 1.0, start, CHASE_LIGHT.min(done - start), None);
                start += CHASE_GAP;
            }
        }
    }
}

/// A brighter shade of `color`, for a lap over a lap or lights running along one.
pub(crate) fn bright(color: Rgb) -> Rgb {
    color.mix(Rgb(255, 255, 255), 0.55)
}

/// `color` sunk most of the way into the face: an empty track or a lap already run.
pub(crate) fn sunk(theme: &Theme, color: Rgb, amount: f32) -> Rgb {
    theme.get(Role::Face).mix(color, amount)
}

/// The label colour sunk into the face: a secondary line.
pub(crate) fn quiet(theme: &Theme) -> Rgb {
    sunk(theme, theme.get(Role::Label), 0.75)
}

/// The state word in the middle of the key, and a smaller line under it.
fn words(svg: &mut Svg, font: FontFace, word: (&str, Rgb), under: Option<(&str, Rgb)>) {
    let mid = 72.0;
    line(
        svg,
        font,
        mid,
        if under.is_some() { 84.0 } else { 90.0 },
        Slot::new(RIGHT - LEFT - 8.0, 30.0, 12.0),
        word.1,
        Anchor::Middle,
        word.0,
    );
    if let Some((text, color)) = under {
        line(
            svg,
            font,
            mid,
            110.0,
            Slot::new(RIGHT - LEFT - 12.0, 15.0, 9.0),
            color,
            Anchor::Middle,
            text,
        );
    }
}

fn draw(
    style: &QuantumStyle,
    face: &Face,
    phase: &Phase,
    motion: f32,
    veil: Option<crate::render::stale::Veil>,
) -> Result<sd_protocol::ImageSource, crate::render::RenderError> {
    let svg = drawing(style, face, phase, motion);
    let background = face.background.as_deref().and_then(art::load_background);
    let layers: Vec<Layer<'_>> = background
        .as_deref()
        .map(Layer::opaque)
        .into_iter()
        .collect();
    svg.finish().png_image_veiled(&layers, veil)
}

fn drawing(style: &QuantumStyle, face: &Face, phase: &Phase, motion: f32) -> Svg {
    let theme = Theme::current();
    let mut svg = Svg::new();
    svg.face(face, face.color);
    let room = head_room(style, phase);
    let font = style.font;
    let hue = theme.get(Role::Accent);

    let drawn = match phase {
        Phase::NoData => {
            header(
                &mut svg,
                style,
                &room,
                Some((&style.label, theme.get(Role::Absent))),
                None,
            );
            words(&mut svg, font, ("—", theme.get(Role::Absent)), None);
            Loop::None
        }
        Phase::NoDrive => {
            let soft = sunk(&theme, theme.get(Role::Absent), 0.7);
            header(&mut svg, style, &room, Some((&style.label, soft)), None);
            line(
                &mut svg,
                font,
                72.0,
                84.0,
                Slot::new(RIGHT - LEFT - 16.0, 16.0, 10.0),
                soft,
                Anchor::Middle,
                "NOT FITTED",
            );
            Loop::None
        }
        Phase::Off => {
            header(
                &mut svg,
                style,
                &room,
                Some((&style.label, theme.get(Role::Absent))),
                None,
            );
            words(&mut svg, font, ("OFF", theme.get(Role::Absent)), None);
            Loop::Dead(theme.get(Role::Absent))
        }
        Phase::Standby { mode, .. } => {
            header(&mut svg, style, &room, None, Some(mode));
            words(
                &mut svg,
                font,
                ("OFF", theme.get(Role::Label)),
                Some(("NAV MODE TO ENABLE", style.label_color)),
            );
            Loop::Dead(sunk(&theme, theme.get(Role::Label), 0.6))
        }
        Phase::Spooling {
            destination,
            spool,
            calibration,
        } => {
            header(&mut svg, style, &room, None, None);
            let percent = |value: u8| style.bars.then(|| format!("{value}%"));
            if *spool == 0 && *calibration == 0 {
                let to = destination
                    .as_ref()
                    .filter(|_| style.destination)
                    .map_or_else(
                        || "NO TARGET".to_owned(),
                        |_| name(style, destination.as_ref()),
                    );
                words(
                    &mut svg,
                    font,
                    ("IDLE", hue),
                    Some((&to, sunk(&theme, hue, 0.65))),
                );
                Loop::Closed(sunk(&theme, hue, 0.3), 1.0)
            } else {
                match quantum_travel::spool_word(*spool, *calibration) {
                    "SPOOLING" => {
                        let under = percent(*spool);
                        let active = style.active();
                        words(
                            &mut svg,
                            font,
                            ("SPOOLING", active),
                            under
                                .as_deref()
                                .map(|text| (text, sunk(&theme, active, 0.7))),
                        );
                        working(active, f32::from(*spool) / 100.0)
                    }
                    "CALIBRATING" => {
                        let active = style.active();
                        let under = percent(*calibration);
                        words(
                            &mut svg,
                            font,
                            ("CALIBRATING", active),
                            under
                                .as_deref()
                                .map(|text| (text, sunk(&theme, active, 0.7))),
                        );
                        working(active, f32::from(*calibration) / 100.0)
                    }
                    word => {
                        words(&mut svg, font, (word, hue), None);
                        Loop::Closed(hue, 1.0)
                    }
                }
            }
        }
        Phase::Charged { fresh: true, .. } => {
            header(&mut svg, style, &room, None, None);
            let pale = bright(hue);
            words(&mut svg, font, ("CALIBRATED", pale), None);
            Loop::Closed(pale, 1.0)
        }
        Phase::Charged { .. } => {
            header(&mut svg, style, &room, None, None);
            let ready = style.ready();
            let (x, y, w, h) = (22.0, 42.0, 100.0, 80.0);
            let text = if motion < 0.5 {
                svg.rect(x, y, w, h, 10.0, &ready.to_string(), 1.0);
                theme.get(Role::Face)
            } else {
                svg.raw(&format!(
                    r#"<rect x="{}" y="{}" width="{}" height="{}" rx="9" fill="none" stroke="{ready}" stroke-width="2"/>"#,
                    x + 1.0,
                    y + 1.0,
                    w - 2.0,
                    h - 2.0
                ));
                ready
            };
            line(
                &mut svg,
                font,
                72.0,
                88.0,
                Slot::new(w - 12.0, 34.0, 14.0),
                text,
                Anchor::Middle,
                "READY",
            );
            line(
                &mut svg,
                FontFace::Condensed,
                72.0,
                110.0,
                Slot::new(w - 12.0, 16.0, 10.0),
                text,
                Anchor::Middle,
                "TO JUMP",
            );
            Loop::Closed(bright(ready), 1.0)
        }
        Phase::Aligning { destination } => {
            let align = style.align();
            header(&mut svg, style, &room, None, None);
            let to = name(style, destination.as_ref());
            let color = name_color(style, destination.as_ref(), align);
            words(&mut svg, font, ("ALIGNING", align), Some((&to, color)));
            working(style.active(), 1.0)
        }
        Phase::RampUp { destination } => {
            let travel = style.travel();
            header(&mut svg, style, &room, None, None);
            let to = name(style, destination.as_ref());
            let color = name_color(style, destination.as_ref(), travel);
            words(
                &mut svg,
                font,
                ("RAMP UP", theme.get(Role::Value)),
                Some((&to, color)),
            );
            working(style.active(), 1.0)
        }
        Phase::InFlight(flight) => in_flight(&mut svg, style, &room, flight),
        Phase::Arriving {
            destination,
            eta,
            approach,
            ..
        } => {
            let travel = style.travel();
            let flash = quantum_face::arrival(motion, *approach);
            header(&mut svg, style, &room, None, None);
            let under = if destination.is_some() && style.destination {
                name(style, destination.as_ref())
            } else {
                eta.map_or_else(String::new, |seconds| {
                    quantum_travel::countdown(seconds, false)
                })
            };
            words(
                &mut svg,
                font,
                (
                    approach.word(),
                    theme.get(Role::Face).mix(travel, 0.35 + 0.65 * flash),
                ),
                Some((&under, travel)),
            );
            Loop::Closed(travel, flash)
        }
        Phase::Cooldown { .. } => {
            header(&mut svg, style, &room, None, None);
            words(
                &mut svg,
                font,
                ("COOLDOWN", theme.get(Role::Danger)),
                Some(("DRIVE COOLING", sunk(&theme, theme.get(Role::Danger), 0.7))),
            );
            Loop::Closed(theme.get(Role::Danger), breath(motion))
        }
    };
    room.end(&mut svg);
    if style.frame {
        draw_loop(&mut svg, &drawn, motion);
    }
    if face.tinted {
        svg.dead_tint_for(face);
    }
    svg
}

/// The cooling loop's opacity for `motion` (0..1): a slow breath in and out.
pub(crate) fn breath(motion: f32) -> f32 {
    0.15 + 0.85 * (0.5 - 0.5 * (std::f32::consts::TAU * motion).cos())
}

fn in_flight(svg: &mut Svg, style: &QuantumStyle, room: &Room, flight: &Flight) -> Loop {
    let theme = Theme::current();
    let mid = 72.0;
    let travel = style.travel();
    header(svg, style, room, Some(("TRAVELING", travel)), None);
    let eta = flight.eta.map_or_else(
        || "--:--".to_owned(),
        |s| quantum_travel::countdown(s, false),
    );
    let ratio = flight.progress.map(|p| f32::from(p) / 100.0);
    let shown = flight.destination.as_ref().filter(|_| style.destination);
    let (caption, big, under) = if style.distance_first {
        let big = flight
            .distance
            .as_ref()
            .map_or_else(|| "--".to_owned(), quantum_travel::Distance::text);
        ("DST", big, format!("ETA {eta}"))
    } else {
        let distance = flight.distance.as_ref().map(quantum_travel::Distance::text);
        let under = match (shown, distance) {
            (Some(_), Some(distance)) => {
                format!("{} {distance}", name(style, flight.destination.as_ref()))
            }
            (Some(_), None) => name(style, flight.destination.as_ref()),
            (None, Some(distance)) => distance,
            (None, None) => String::new(),
        };
        ("ETA", eta, under)
    };
    small(svg, mid, 52.0, style.label_color, Anchor::Middle, caption);
    line(
        svg,
        style.font,
        mid,
        86.0,
        Slot::new(RIGHT - LEFT - 8.0, 38.0, 14.0),
        theme.get(Role::Value),
        Anchor::Middle,
        &big,
    );
    line(
        svg,
        style.font,
        mid,
        104.0,
        Slot::new(RIGHT - LEFT - 8.0, 15.0, 9.0),
        travel,
        Anchor::Middle,
        &under,
    );
    quantum_face::progress(
        svg,
        LEFT + 6.0,
        119.0,
        RIGHT - LEFT - 12.0,
        ratio,
        travel,
        Arrival::Arrow,
    );
    Loop::Lap {
        track: sunk(&theme, travel, 0.3),
        lap: travel,
        done: ratio.unwrap_or(0.0),
        chase: None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::keys::quantum_travel::{Distance, Phase};
    use serde_json::json;

    use crate::tick::FlashPhase;

    fn ctx(tick: u64) -> RenderContext<'static> {
        RenderContext {
            frame: None,
            phase: FlashPhase::at(0),
            stale: false,
            live: true,
            dead: false,
            tick,
            must_draw: false,
        }
    }

    fn digest(phase: &Phase, tick: u64) -> String {
        let key = KeyInstance::new(crate::keys::QUANTUM_DRIVE, "DEVICE0", json!({}));
        render("k", &key, &ctx(tick), phase, |_| false)
            .expect("paints")
            .digest
    }

    fn flight() -> Phase {
        Phase::InFlight(Flight {
            destination: Some("Daymar".to_owned()),
            eta: Some(43),
            distance: Some(Distance::of(3.82e9)),
            progress: Some(40),
            speed: None,
        })
    }

    #[test]
    fn every_phase_paints_its_own_picture() {
        let phases = [
            Phase::NoData,
            Phase::NoDrive,
            Phase::Off,
            Phase::Standby {
                destination: None,
                mode: "SCM",
            },
            Phase::Spooling {
                destination: None,
                spool: 62,
                calibration: 0,
            },
            Phase::Charged {
                destination: None,
                fresh: true,
            },
            Phase::Charged {
                destination: None,
                fresh: false,
            },
            Phase::Aligning {
                destination: Some("Daymar".to_owned()),
            },
            Phase::RampUp { destination: None },
            flight(),
            Phase::Arriving {
                destination: None,
                eta: Some(12),
                approach: Approach::Approaching,
                left: 20,
            },
            Phase::Arriving {
                destination: None,
                eta: Some(4),
                approach: Approach::Arriving,
                left: 8,
            },
            Phase::Cooldown { last: None },
        ];
        let digests: std::collections::BTreeSet<String> =
            phases.iter().map(|phase| digest(phase, 0)).collect();
        assert_eq!(digests.len(), phases.len());
    }

    #[test]
    fn lights_chase_while_the_drive_works_and_stop_once_it_is_done() {
        let spooling = Phase::Spooling {
            destination: None,
            spool: 62,
            calibration: 0,
        };
        assert_ne!(digest(&spooling, 0), digest(&spooling, 5));
        let calibrating = Phase::Spooling {
            destination: None,
            spool: 100,
            calibration: 45,
        };
        assert_ne!(digest(&calibrating, 0), digest(&calibrating, 5));
        let spooled = Phase::Spooling {
            destination: None,
            spool: 100,
            calibration: 0,
        };
        assert_eq!(digest(&spooled, 0), digest(&spooled, 5));
        let idle = Phase::Spooling {
            destination: None,
            spool: 0,
            calibration: 0,
        };
        assert_eq!(digest(&idle, 0), digest(&idle, 5));
    }

    #[test]
    fn the_cooling_loop_breathes_slowly() {
        let cool = Phase::Cooldown { last: None };
        let steps: std::collections::BTreeSet<String> =
            (0..BREATH_TICKS).map(|tick| digest(&cool, tick)).collect();
        assert!(steps.len() > 8, "a smooth breath");
        assert_eq!(digest(&cool, 0), digest(&cool, BREATH_TICKS));
        assert!(breath(0.0) < 0.2 && breath(0.5) > 0.95);
    }

    #[test]
    fn ramp_up_and_cooldown_move_and_flight_holds_still() {
        let ramp = Phase::RampUp { destination: None };
        assert_ne!(digest(&ramp, 0), digest(&ramp, 3));
        let cool = Phase::Cooldown { last: None };
        assert_ne!(digest(&cool, 0), digest(&cool, 3));
        assert_eq!(digest(&flight(), 0), digest(&flight(), 3));
        let far = Phase::Arriving {
            destination: None,
            eta: Some(19),
            approach: Approach::Approaching,
            left: 24,
        };
        assert_eq!(digest(&far, 0), digest(&far, 1), "a slow pulse");
        assert_ne!(digest(&far, 0), digest(&far, 8));
        let near = Phase::Arriving {
            destination: None,
            eta: Some(3),
            approach: Approach::Arriving,
            left: 3,
        };
        assert_ne!(
            digest(&near, 0),
            digest(&near, 1),
            "a hard flash at the end"
        );
    }

    #[test]
    fn a_press_engages_the_drive_unless_set_otherwise() {
        assert_eq!(press_action(&json!({})), Some(PRESS_ACTION));
        assert_eq!(press_action(&json!({ "qt_press": "" })), Some(PRESS_ACTION));
        assert_eq!(press_action(&json!({ "qt_press": "none" })), None);
        assert_eq!(
            press_action(&json!({ "qt_press": "v_set_quantum_mode" })),
            Some(QUANTUM_MODE_ACTION)
        );
        assert!(crate::actions::known()
            .iter()
            .any(|known| known.name == PRESS_ACTION));
    }

    fn drawn(phase: &Phase, size: &str) -> String {
        let style = QuantumStyle::from_settings(&json!({ "label_size": size }));
        let face = Face::from_settings(&json!({}), false, FaceKind::Drawn);
        drawing(&style, &face, phase, 0.0)
            .finish()
            .as_str()
            .to_owned()
    }

    fn charged() -> Phase {
        Phase::Charged {
            destination: Some("Daymar".to_owned()),
            fresh: false,
        }
    }

    #[test]
    fn quantum_label_obeys_an_explicit_size() {
        for (size, nominal) in [("s", 16.0), ("m", 20.0), ("l", 26.0), ("xl", 32.0)] {
            let document = drawn(&charged(), size);
            assert_eq!(label::size_of(&document, "QDRIVE"), nominal, "{size}");
        }
    }

    #[test]
    fn quantum_auto_label_is_centred_on_the_spot_row() {
        let document = drawn(&charged(), "");
        label::assert_centred(&document, "QDRIVE", label::STANDARD.0);
        let traveling = drawn(&flight(), "xl");
        assert_eq!(label::size_of(&traveling, "TRAVELING"), 20.0);
        assert!(!traveling.contains("matrix("));
    }

    #[test]
    fn a_label_that_would_shrink_centres_in_the_free_span() {
        let standby = Phase::Standby {
            destination: None,
            mode: "SCM",
        };
        let badge = quantum_face::badge(
            &mut Svg::new(),
            HEAD_RIGHT,
            19.0,
            12.0,
            "SCM",
            Badge::Outlined,
            Rgb(0, 0, 0),
        );
        label::assert_in_free_span(&drawn(&standby, ""), "QDRIVE", badge - 4.0);
    }

    #[test]
    fn quantum_xl_label_clears_the_body() {
        for phase in [
            Phase::NoData,
            Phase::NoDrive,
            Phase::Off,
            Phase::Standby {
                destination: None,
                mode: "SCM",
            },
            Phase::Spooling {
                destination: Some("Daymar".to_owned()),
                spool: 62,
                calibration: 0,
            },
            Phase::Spooling {
                destination: None,
                spool: 100,
                calibration: 45,
            },
            charged(),
            Phase::Aligning {
                destination: Some("Daymar".to_owned()),
            },
            Phase::RampUp { destination: None },
            Phase::Arriving {
                destination: None,
                eta: Some(12),
                approach: Approach::Approaching,
                left: 20,
            },
            Phase::Cooldown { last: None },
        ] {
            label::assert_clear(&drawn(&phase, "xl"), "QDRIVE");
        }
    }
}
