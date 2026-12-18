//! The pilot's name, CrimeStat and the law where they are: the Pilot key, and what the dial shares.

use sc_telemetry_proto::v1::{ActorCrewRole, ActorLocomotionState, TelemetryStreamResponse};
use serde_json::Value as Json;

use crate::keys::quantum_drive::{self, draw_loop, line, sunk, Loop, MOTION_STEPS};
use crate::keys::KeyInstance;
use crate::outbound::{DrainClass, KeyUpdate};
use crate::render::fit::Slot;
use crate::render::font::Face as FontFace;
use crate::render::gauge::TextSize;
use crate::render::label::{self, Room};
use crate::render::svg::{n, Anchor, Svg};
use crate::render::{art, Layer};
use crate::style::{self, Face, FaceKind, Rgb, Role, Shade, Theme};
use crate::tick::RenderContext;

pub mod keys {
    pub const VIEW: &str = "pl_view";
    pub const PRESS: &str = "pl_press";
    pub const FRAME: &str = "pl_frame";
    pub const COLOR: &str = "pl_color";
    pub const SEAT: &str = "pl_seat";
}

/// CrimeStat colours, as the game's emblem shows them: clean, one, two, and three and up.
pub const CLEAN: Rgb = Rgb(0x3d, 0xd8, 0x7a);
pub const ONE: Rgb = Rgb(0xf2, 0xd3, 0x3a);
pub const TWO: Rgb = Rgb(0xff, 0x8f, 0x2e);
pub const THREE: Rgb = Rgb(0xff, 0x45, 0x33);
/// The game's highest CrimeStat.
pub const MAX_LEVEL: u32 = 5;
/// How long RAISED and CLEARED show, and how long a change keeps the dial on PILOT, in ticks.
pub const CHANGE_TICKS: u64 = 40;
pub const FLIP_TICKS: u64 = 67;
/// Names longer than this squeeze, then lose their end to an ellipsis.
const NAME_CHARS: usize = 11;

const LEFT: f32 = 14.0;
const RIGHT: f32 = 130.0;
const MID: f32 = 72.0;
const HEAD_BASELINE: f32 = 34.0;

/// The colour of a CrimeStat level.
#[must_use]
pub fn level_color(level: u32) -> Rgb {
    match level {
        0 => CLEAN,
        1 => ONE,
        2 => TWO,
        _ => THREE,
    }
}

/// The word under the emblem: CLEAN, WANTED, or HIGH at four and up.
#[must_use]
pub fn level_word(level: u32) -> &'static str {
    match level {
        0 => "CLEAN",
        1..=3 => "WANTED",
        _ => "HIGH",
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Change {
    Raised,
    Cleared,
}

impl Change {
    #[must_use]
    pub fn word(self) -> &'static str {
        match self {
            Change::Raised => "RAISED",
            Change::Cleared => "CLEARED",
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Locomotion {
    OnFoot,
    Eva,
    Seated,
}

impl Locomotion {
    #[must_use]
    pub fn from_wire(value: i32) -> Option<Self> {
        match ActorLocomotionState::try_from(value) {
            Ok(ActorLocomotionState::OnFoot) => Some(Locomotion::OnFoot),
            Ok(ActorLocomotionState::Eva) => Some(Locomotion::Eva),
            Ok(ActorLocomotionState::Seated) => Some(Locomotion::Seated),
            Ok(ActorLocomotionState::Unspecified) | Err(_) => None,
        }
    }

    #[must_use]
    pub fn word(self) -> &'static str {
        match self {
            Locomotion::OnFoot => "ON FOOT",
            Locomotion::Eva => "EVA",
            Locomotion::Seated => "SEATED",
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum CrewRole {
    Pilot,
    Gunner,
    Crew,
}

impl CrewRole {
    #[must_use]
    pub fn from_wire(value: i32) -> Option<Self> {
        match ActorCrewRole::try_from(value) {
            Ok(ActorCrewRole::Pilot) => Some(CrewRole::Pilot),
            Ok(ActorCrewRole::Gunner) => Some(CrewRole::Gunner),
            Ok(ActorCrewRole::Crew) => Some(CrewRole::Crew),
            Ok(ActorCrewRole::Unspecified) | Err(_) => None,
        }
    }

    #[must_use]
    pub fn word(self) -> &'static str {
        match self {
            CrewRole::Pilot => "PILOT",
            CrewRole::Gunner => "GUNNER",
            CrewRole::Crew => "CREW",
        }
    }
}

/// The pilot as the key and dial draw them.
#[derive(Clone, Debug, Default, PartialEq, Eq, Hash)]
pub struct PilotView {
    /// `None` with no player.
    pub level: Option<u32>,
    pub name: Option<String>,
    pub jurisdiction: Option<String>,
    pub armistice: bool,
    pub locomotion: Option<Locomotion>,
    pub role: Option<CrewRole>,
    pub seat: Option<String>,
    /// The level's last move while it still shows, and how far into it, in ticks.
    pub change: Option<(Change, u64)>,
    /// The pass the level last moved, for the dial's flip to PILOT.
    pub changed_at: Option<u64>,
}

/// Watches the CrimeStat between passes to tell a raise from a clear.
#[derive(Debug, Default)]
pub struct Pilots {
    last: Option<u32>,
    changed: Option<(Change, u64)>,
}

impl Pilots {
    pub fn observe(&mut self, frame: Option<&TelemetryStreamResponse>, tick: u64) -> PilotView {
        let state = frame.and_then(|frame| frame.actor.as_ref()?.state.as_ref());
        let Some(state) = state else {
            if frame.is_none() {
                self.last = None;
                self.changed = None;
            }
            return PilotView::default();
        };
        let level = state.crime_stat;
        if let Some(before) = self.last.filter(|before| *before != level) {
            let change = if level > before {
                Change::Raised
            } else {
                Change::Cleared
            };
            self.changed = Some((change, tick));
        }
        self.last = Some(level);
        let (jurisdiction, armistice) = frame.map_or((None, false), crate::keys::places::law);
        let name = state.player_name.trim();
        let seat = state.seat_name.trim();
        PilotView {
            level: Some(level),
            name: (!name.is_empty()).then(|| name.to_owned()),
            jurisdiction,
            armistice,
            locomotion: Locomotion::from_wire(state.locomotion),
            role: CrewRole::from_wire(state.crew_role),
            seat: (!seat.is_empty()).then(|| seat.to_owned()),
            change: self
                .changed
                .map(|(change, at)| (change, tick.saturating_sub(at)))
                .filter(|(_, age)| *age < CHANGE_TICKS),
            changed_at: self.changed.map(|(_, at)| at),
        }
    }
}

/// How the pilot gets about, with the crew role when seated in one: `SEATED · GUNNER`, `EVA`, `--`.
#[must_use]
pub fn seat_line(view: &PilotView) -> String {
    match (view.locomotion, view.role) {
        (Some(Locomotion::Seated), Some(role)) => format!("SEATED · {}", role.word()),
        (Some(locomotion), _) => locomotion.word().to_owned(),
        (None, _) => "--".to_owned(),
    }
}

/// A name for the key: up to `NAME_CHARS` squeezed to fit, longer ones cut with an ellipsis.
#[must_use]
pub fn short_name(name: &str) -> String {
    if name.chars().count() <= NAME_CHARS {
        name.to_owned()
    } else {
        let kept: String = name.chars().take(NAME_CHARS - 1).collect();
        format!("{kept}…")
    }
}

/// Original geometric CrimeStat badge fallback (no CIG art assets bundled).
const ADVOCACY: &str = r##"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 64 64"><path fill="#FFFFFF" d="M32 6 L54 16 V34 C54 47 44 55 32 59 C20 55 10 47 10 34 V16 Z M32 12 L16 19 V34 C16 44 23 50 32 53 C41 50 48 44 48 34 V19 Z"/><circle cx="32" cy="34" r="15.4" fill="#FFFFFF"/></svg>"##;
/// The seal's square, in its own units.
const ADVOCACY_SIZE: f32 = 64.0;
/// The centre of its disc.
const DISC: (f32, f32) = (32.0, 34.0);
const DISC_R: f32 = 15.4;

/// The seal's shapes, white turned to the `color` of the group they are drawn in. The disc's
/// layer is named `opacity:20` in the source file: the game draws it at 20%.
static ADVOCACY_BODY: std::sync::LazyLock<String> = std::sync::LazyLock::new(|| {
    let body = ADVOCACY
        .find("<path")
        .zip(ADVOCACY.rfind("</svg>"))
        .map_or("", |(from, to)| &ADVOCACY[from..to]);
    body.replace(r##"fill="#FFFFFF""##, r#"fill="currentColor""#)
        .replace("<circle ", r#"<circle opacity="0.2" "#)
});

/// The game's armistice mark: a barred circle between brackets, on a 64-unit square.
const ARMISTICE_MARK: &str = "M31,12.5c-4.8,0-9.2,1.8-12.5,4.8c-0.1,0.1-0.1,0.1-0.2,0.2c-3.7,3.4-6,8.3-6,13.6c0,10.3,8.4,18.6,18.6,18.6c5.4,0,10.3-2.3,13.7-6c3.1-3.3,5-7.8,5-12.6C49.6,20.8,41.3,12.5,31,12.5z M31,17.7c7.4,0,13.4,6,13.4,13.4c0,2.5-0.7,4.8-1.9,6.8L24.2,19.6C26.2,18.4,28.5,17.7,31,17.7z M31,44.5c-7.4,0-13.4-6-13.4-13.4c0-3,1-5.8,2.7-8L39,41.8C36.8,43.5,34,44.5,31,44.5z";

/// The game's CrimeStat seal, `size` square centred on (`cx`, `cy`), in the level's colour with the
/// level in its disc. `None` draws it in `dim` with an empty disc.
pub fn seal(
    svg: &mut Svg,
    cx: f32,
    cy: f32,
    size: f32,
    level: Option<u32>,
    dim: Rgb,
    font: FontFace,
) {
    let theme = Theme::current();
    let color = level.map_or(dim, level_color);
    let scale = size / ADVOCACY_SIZE;
    let left = cx - ADVOCACY_SIZE / 2.0 * scale;
    let top = cy - ADVOCACY_SIZE / 2.0 * scale;
    svg.raw(&format!(
        r#"<g transform="translate({} {}) scale({})" color="{color}">{}</g>"#,
        n(left),
        n(top),
        scale,
        *ADVOCACY_BODY
    ));
    let Some(level) = level else {
        return;
    };
    let size = DISC_R * 1.5 * scale;
    svg.text_in(
        left + DISC.0 * scale,
        top + DISC.1 * scale + size * font.cap_height() / 2.0,
        size,
        theme.get(Role::Value),
        Anchor::Middle,
        &level.to_string(),
        None,
        font,
        false,
    );
}

/// The armistice mark, `size` square with its top-left at (`x`, `y`).
pub fn armistice(svg: &mut Svg, x: f32, y: f32, size: f32, color: Rgb) {
    let scale = size / 64.0;
    svg.raw(&format!(
        r#"<g transform="translate({} {}) scale({})"><path d="{ARMISTICE_MARK}" fill="{color}"/><path d="M12 9A34 34 0 0 0 12 55M50 9A34 34 0 0 1 50 55" fill="none" stroke="{color}" stroke-width="6" stroke-linecap="round"/></g>"#,
        n(x),
        n(y),
        scale
    ));
}

/// The width of the CrimeStat chip at `height`.
#[must_use]
pub fn chip_width(height: f32, level: u32, font: FontFace) -> f32 {
    font.width(&format!("CS {level}"), height * 0.7) + height * 0.8
}

/// The CrimeStat as a chip: CS and the level on the level's colour.
pub fn chip(svg: &mut Svg, right: f32, top: f32, height: f32, level: u32, font: FontFace) {
    let theme = Theme::current();
    let text = format!("CS {level}");
    let size = height * 0.7;
    let width = chip_width(height, level, font);
    svg.rect(
        right - width,
        top,
        width,
        height,
        3.0,
        &level_color(level).to_string(),
        1.0,
    );
    svg.text_in(
        right - width / 2.0,
        top + height / 2.0 + size * font.cap_height() / 2.0,
        size,
        theme.get(Role::Face),
        Anchor::Middle,
        &text,
        None,
        font,
        false,
    );
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub enum View {
    #[default]
    CrimeStat,
    Name,
}

#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct PilotStyle {
    pub view: View,
    pub frame: bool,
    /// The crew role and locomotion take the level word's place, and a footer under the name.
    pub seat: bool,
    pub color: Rgb,
    pub label_show: bool,
    pub label_size: TextSize,
    pub label: Option<String>,
    pub label_color: Rgb,
    pub font: FontFace,
}

impl PilotStyle {
    #[must_use]
    pub fn from_settings(settings: &Json) -> Self {
        use crate::render::gauge::keys as gauge_keys;
        Self {
            view: if style::text(settings, keys::VIEW) == Some("name") {
                View::Name
            } else {
                View::CrimeStat
            },
            frame: style::flag(settings, keys::FRAME, true),
            seat: style::flag(settings, keys::SEAT, false),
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
        self.label.as_deref().unwrap_or(match self.view {
            View::CrimeStat => "CRIMESTAT",
            View::Name => "PILOT",
        })
    }
}

/// The action a press fires; `None`, the default, does nothing.
#[must_use]
pub fn press_action(settings: &Json) -> Option<&str> {
    style::text(settings, keys::PRESS).filter(|action| *action != "none")
}

/// The animation frame: the change's chase or flash, the breath from four up, otherwise still.
fn key_step(view: &PilotView, tick: u64) -> u64 {
    if view.change.is_some() {
        return tick % MOTION_STEPS;
    }
    if view.level.is_some_and(|level| level >= 4) {
        return tick % quantum_drive::BREATH_TICKS * MOTION_STEPS / quantum_drive::BREATH_TICKS;
    }
    0
}

#[must_use]
pub fn render(
    context: &str,
    key: &KeyInstance,
    ctx: &RenderContext<'_>,
    view: &PilotView,
    already_showing: impl FnOnce(&str) -> bool,
) -> Option<KeyUpdate> {
    let style = PilotStyle::from_settings(&key.settings);
    let face = Face::from_settings(&key.settings, ctx.dead, FaceKind::Drawn);
    let veil = ctx.veil();
    let stale = veil.is_some();
    let step = if stale { 0 } else { key_step(view, ctx.tick) };
    let mut shown = PilotView {
        changed_at: None,
        change: view.change.map(|(change, _)| (change, 0)),
        ..view.clone() // clone: drops the timing the picture does not draw
    };
    if !style.seat {
        shown.locomotion = None;
        shown.role = None;
    }
    shown.seat = None;
    let digest = format!(
        "pilot{shown:?}\u{1f}{step}\u{1f}{:x}\u{1f}{}{}",
        style::hash_of(&style),
        face.digest(),
        crate::render::stale::Veil::digest(veil)
    );
    if already_showing(&digest) {
        return None;
    }
    let image = draw(&style, &face, view, step, veil).ok()?;
    Some(KeyUpdate::new(
        DrainClass::Gauge,
        digest,
        vec![sd_protocol::Outbound::set_image(context, image)],
    ))
}

fn head_room(style: &PilotStyle) -> Room {
    if !style.label_show {
        return Room::grown(HEAD_BASELINE, 0.0);
    }
    Room::below_spot(style.label(), style.label_size, HEAD_BASELINE)
}

fn header(svg: &mut Svg, style: &PilotStyle, room: &Room, color: Rgb) {
    room.header(svg, |svg| {
        if style.label_show {
            label::Spot::fit(style.label(), style.label_size).draw_centred(svg, color, None);
        }
    });
}

fn word(svg: &mut Svg, font: FontFace, baseline: f32, color: Rgb, text: &str) {
    line(
        svg,
        font,
        MID,
        baseline,
        Slot::new(RIGHT - LEFT - 8.0, 20.0, 11.0),
        color,
        Anchor::Middle,
        text,
    );
}

fn badge(svg: &mut Svg, style: &PilotStyle, baseline: f32) {
    let theme = Theme::current();
    let (top, height) = (baseline - 15.0, 20.0);
    svg.rect(
        LEFT + 6.0,
        top,
        RIGHT - LEFT - 12.0,
        height,
        3.0,
        &style.color.to_string(),
        1.0,
    );
    line(
        svg,
        style.font,
        MID,
        baseline,
        Slot::new(RIGHT - LEFT - 20.0, 16.0, 10.0),
        theme.get(Role::Face),
        Anchor::Middle,
        "ARMISTICE",
    );
}

fn draw(
    style: &PilotStyle,
    face: &Face,
    view: &PilotView,
    step: u64,
    veil: Option<crate::render::stale::Veil>,
) -> Result<sd_protocol::ImageSource, crate::render::RenderError> {
    let svg = drawing(style, face, view, step);
    let background = face.background.as_deref().and_then(art::load_background);
    let layers: Vec<Layer<'_>> = background
        .as_deref()
        .map(Layer::opaque)
        .into_iter()
        .collect();
    svg.finish().png_image_veiled(&layers, veil)
}

fn drawing(style: &PilotStyle, face: &Face, view: &PilotView, step: u64) -> Svg {
    let theme = Theme::current();
    let mut svg = Svg::new();
    svg.face(face, face.color);
    let room = head_room(style);
    let font = style.font;
    #[allow(clippy::cast_precision_loss)] // below MOTION_STEPS
    let motion = (step % MOTION_STEPS) as f32 / MOTION_STEPS as f32;
    let calm = Loop::Closed(sunk(&theme, style.color, 0.45), 1.0);
    let drawn = match view.level {
        None => {
            let soft = sunk(&theme, theme.get(Role::Absent), 0.7);
            header(&mut svg, style, &room, soft);
            match style.view {
                View::CrimeStat => {
                    let dim = sunk(&theme, theme.get(Role::Absent), 0.6);
                    seal(&mut svg, MID, 72.0, 76.0, None, dim, font);
                    word(&mut svg, font, 124.0, soft, "NO DATA");
                }
                View::Name => {
                    word(&mut svg, font, 80.0, soft, "--");
                    word(&mut svg, font, 112.0, soft, "NO PILOT DATA");
                }
            }
            Loop::Closed(sunk(&theme, theme.get(Role::Absent), 0.5), 1.0)
        }
        Some(level) => {
            let color = level_color(level);
            header(&mut svg, style, &room, style.label_color);
            match style.view {
                View::CrimeStat => crimestat(&mut svg, style, view, level),
                View::Name => name_view(&mut svg, style, view, level),
            }
            match view.change {
                Some((Change::Raised, _)) => quantum_drive::working(color, 1.0),
                Some((Change::Cleared, _)) => {
                    Loop::Closed(color, if motion < 0.5 { 1.0 } else { 0.25 })
                }
                None if level >= 4 => Loop::Closed(color, quantum_drive::breath(motion)),
                None if level >= 3 => Loop::Closed(color, 1.0),
                None => calm,
            }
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

fn name_view(svg: &mut Svg, style: &PilotStyle, view: &PilotView, level: u32) {
    let theme = Theme::current();
    let font = style.font;
    let name = view
        .name
        .as_deref()
        .map_or_else(|| "--".to_owned(), short_name);
    let (baseline, nominal, chip_top, height) = if style.seat {
        (72.0, 28.0, 82.0, 24.0)
    } else {
        (84.0, 30.0, 94.0, 28.0)
    };
    line(
        svg,
        font,
        MID,
        baseline,
        Slot::new(RIGHT - LEFT - 6.0, nominal, 15.0),
        theme.get(Role::Value),
        Anchor::Middle,
        &name,
    );
    let right = MID + chip_width(height, level, font) / 2.0;
    chip(svg, right, chip_top, height, level, font);
    if style.seat {
        line(
            svg,
            font,
            MID,
            128.0,
            Slot::new(RIGHT - LEFT - 8.0, 16.0, 10.0),
            style.label_color,
            Anchor::Middle,
            &seat_line(view),
        );
    }
}

fn crimestat(svg: &mut Svg, style: &PilotStyle, view: &PilotView, level: u32) {
    let theme = Theme::current();
    let color = level_color(level);
    let changing = view.change.map(|(change, _)| change);
    if changing.is_some() {
        svg.raw(r#"<g opacity="0.45">"#);
    }
    if view.armistice {
        seal(
            svg,
            44.0,
            72.0,
            64.0,
            Some(level),
            theme.get(Role::Absent),
            style.font,
        );
        armistice(svg, 78.0, 50.0, 46.0, style.color);
    } else {
        seal(
            svg,
            MID,
            72.0,
            76.0,
            Some(level),
            theme.get(Role::Absent),
            style.font,
        );
    }
    if changing.is_some() {
        svg.raw("</g>");
    }
    match changing {
        Some(change) => word(svg, style.font, 124.0, color, change.word()),
        None if style.seat => word(
            svg,
            style.font,
            124.0,
            theme.get(Role::Value),
            &seat_line(view),
        ),
        None if view.armistice => badge(svg, style, 124.0),
        None => word(svg, style.font, 124.0, color, level_word(level)),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use sc_telemetry_proto::v1::{ActorFrame, ActorState};
    use serde_json::json;

    use crate::tick::FlashPhase;

    fn frame(level: u32, name: &str) -> TelemetryStreamResponse {
        TelemetryStreamResponse {
            actor: Some(ActorFrame {
                state: Some(ActorState {
                    crime_stat: level,
                    player_name: name.to_owned(),
                    ..ActorState::default()
                }),
                ..ActorFrame::default()
            }),
            ..TelemetryStreamResponse::default()
        }
    }

    #[test]
    fn a_raise_and_a_clear_show_for_three_seconds_and_the_first_reading_is_neither() {
        let mut pilots = Pilots::default();
        let first = pilots.observe(Some(&frame(2, "CMDR_VEGA")), 1);
        assert_eq!(first.level, Some(2));
        assert_eq!(first.change, None);
        assert_eq!(first.name.as_deref(), Some("CMDR_VEGA"));
        let raised = pilots.observe(Some(&frame(3, "")), 10);
        assert_eq!(raised.change, Some((Change::Raised, 0)));
        assert_eq!(raised.name, None);
        assert_eq!(
            pilots
                .observe(Some(&frame(3, "")), 10 + CHANGE_TICKS)
                .change,
            None
        );
        let cleared = pilots.observe(Some(&frame(0, "")), 100);
        assert_eq!(cleared.change, Some((Change::Cleared, 0)));
        assert_eq!(cleared.changed_at, Some(100));
    }

    #[test]
    fn no_player_reads_no_data_and_a_lost_link_forgets_the_level() {
        let mut pilots = Pilots::default();
        pilots.observe(Some(&frame(4, "")), 1);
        assert_eq!(
            pilots
                .observe(Some(&TelemetryStreamResponse::default()), 2)
                .level,
            None
        );
        assert_eq!(pilots.observe(None, 3), PilotView::default());
        assert_eq!(pilots.observe(Some(&frame(1, "")), 4).change, None);
    }

    #[test]
    fn levels_take_the_games_colours_and_words() {
        assert_eq!(level_color(0), CLEAN);
        assert_eq!(level_color(2), TWO);
        assert_eq!(level_color(5), THREE);
        assert_eq!(level_word(0), "CLEAN");
        assert_eq!(level_word(3), "WANTED");
        assert_eq!(level_word(4), "HIGH");
        assert_eq!(short_name("CMDR_VEGA"), "CMDR_VEGA");
        assert_eq!(short_name("A_VERY_LONG_HANDLE"), "A_VERY_LON…");
    }

    #[test]
    fn every_level_view_and_change_paints_its_own_digest() {
        let ctx = RenderContext {
            frame: None,
            phase: FlashPhase::at(0),
            stale: false,
            live: true,
            dead: false,
            tick: 0,
            must_draw: false,
        };
        let mut seen = std::collections::HashSet::new();
        for view in ["", "name"] {
            let key = KeyInstance::new(crate::keys::PILOT, "DEVICE0", json!({ "pl_view": view }));
            let mut views = vec![PilotView::default()];
            for level in 0..=MAX_LEVEL {
                views.push(PilotView {
                    level: Some(level),
                    name: Some("CMDR_VEGA".to_owned()),
                    ..PilotView::default()
                });
            }
            views.push(PilotView {
                level: Some(1),
                armistice: true,
                ..PilotView::default()
            });
            views.push(PilotView {
                level: Some(2),
                change: Some((Change::Raised, 3)),
                ..PilotView::default()
            });
            for shown in views {
                let digest = render("k", &key, &ctx, &shown, |_| false)
                    .expect("paints")
                    .digest;
                assert!(seen.insert(digest), "{view} {shown:?} repeats");
            }
        }
    }

    fn seated(role: Option<CrewRole>) -> PilotView {
        PilotView {
            locomotion: Some(Locomotion::Seated),
            role,
            ..PilotView::default()
        }
    }

    #[test]
    fn the_seat_line_names_the_locomotion_and_a_seated_role() {
        assert_eq!(
            seat_line(&seated(Some(CrewRole::Gunner))),
            "SEATED · GUNNER"
        );
        assert_eq!(seat_line(&seated(Some(CrewRole::Pilot))), "SEATED · PILOT");
        assert_eq!(seat_line(&seated(Some(CrewRole::Crew))), "SEATED · CREW");
        assert_eq!(seat_line(&seated(None)), "SEATED");
        let walking = |locomotion| PilotView {
            locomotion,
            role: Some(CrewRole::Pilot),
            ..PilotView::default()
        };
        assert_eq!(seat_line(&walking(Some(Locomotion::OnFoot))), "ON FOOT");
        assert_eq!(seat_line(&walking(Some(Locomotion::Eva))), "EVA");
        assert_eq!(seat_line(&PilotView::default()), "--");
    }

    #[test]
    fn the_game_seat_fields_reach_the_view() {
        let mut seat = frame(0, "CMDR_VEGA");
        if let Some(state) = seat.actor.as_mut().and_then(|actor| actor.state.as_mut()) {
            state.locomotion = ActorLocomotionState::Seated as i32;
            state.crew_role = ActorCrewRole::Gunner as i32;
            state.seat_name = " Turret ".to_owned();
        }
        let view = Pilots::default().observe(Some(&seat), 1);
        assert_eq!(view.locomotion, Some(Locomotion::Seated));
        assert_eq!(view.role, Some(CrewRole::Gunner));
        assert_eq!(view.seat.as_deref(), Some("Turret"));
        let bare = Pilots::default().observe(Some(&frame(0, "")), 1);
        assert_eq!((bare.locomotion, bare.role, bare.seat), (None, None, None));
    }

    fn drawn(style: &PilotStyle, view: &PilotView) -> String {
        let mut svg = Svg::new();
        crimestat(&mut svg, style, view, view.level.unwrap_or_default());
        svg.finish().as_str().to_owned()
    }

    #[test]
    fn the_seat_line_takes_the_level_word_but_not_a_change() {
        let on = PilotStyle::from_settings(&json!({ "pl_seat": true }));
        let off = PilotStyle::from_settings(&json!({}));
        let gunner = PilotView {
            level: Some(2),
            ..seated(Some(CrewRole::Gunner))
        };
        assert!(drawn(&off, &gunner).contains("WANTED"));
        let shown = drawn(&on, &gunner);
        assert!(shown.contains("SEATED · GUNNER"));
        assert!(!shown.contains("WANTED"));
        let armistice = drawn(
            &on,
            &PilotView {
                armistice: true,
                ..gunner.clone()
            },
        );
        assert!(armistice.contains("SEATED · GUNNER"));
        assert!(!armistice.contains("ARMISTICE"));
        let raised = drawn(
            &on,
            &PilotView {
                change: Some((Change::Raised, 0)),
                ..gunner.clone()
            },
        );
        assert!(raised.contains("RAISED"));
        assert!(!raised.contains("SEATED"));
    }

    #[test]
    fn the_key_digest_follows_the_role_only_when_the_option_is_on() {
        let ctx = RenderContext {
            frame: None,
            phase: FlashPhase::at(0),
            stale: false,
            live: true,
            dead: false,
            tick: 0,
            must_draw: false,
        };
        let pilot = PilotView {
            level: Some(0),
            ..seated(Some(CrewRole::Pilot))
        };
        let gunner = PilotView {
            role: Some(CrewRole::Gunner),
            ..pilot.clone()
        };
        for (settings, differs) in [(json!({ "pl_seat": true }), true), (json!({}), false)] {
            let key = KeyInstance::new(crate::keys::PILOT, "DEVICE0", settings);
            let digest = |view: &PilotView| {
                render("k", &key, &ctx, view, |_| false)
                    .expect("paints")
                    .digest
            };
            assert_eq!(digest(&pilot) != digest(&gunner), differs);
        }
    }

    fn pictured(settings: &Json, view: &PilotView) -> String {
        let style = PilotStyle::from_settings(settings);
        let face = Face::from_settings(&json!({}), false, FaceKind::Drawn);
        drawing(&style, &face, view, 0).finish().as_str().to_owned()
    }

    #[test]
    fn pilot_label_obeys_an_explicit_size() {
        let view = PilotView {
            level: Some(1),
            ..PilotView::default()
        };
        for (size, nominal) in [("s", 16.0), ("m", 20.0), ("l", 26.0), ("xl", 32.0)] {
            let document = pictured(&json!({ "label_size": size, "label_text": "LAW" }), &view);
            assert_eq!(label::size_of(&document, "LAW"), nominal, "{size}");
        }
    }

    #[test]
    fn pilot_auto_label_is_centred_on_the_spot_row() {
        let document = pictured(&json!({}), &PilotView::default());
        let (baseline, size) = label::at_centre(&document, "CRIMESTAT");
        assert!(size > 20.0, "{size}");
        assert!(
            (baseline - label::spot_baseline(size)).abs() < 0.06,
            "{baseline}"
        );
    }

    #[test]
    fn pilot_xl_label_clears_the_body() {
        let gunner = PilotView {
            level: Some(2),
            name: Some("Kaede".to_owned()),
            ..seated(Some(CrewRole::Gunner))
        };
        for view in ["", "name"] {
            for seat in [false, true] {
                let settings = json!({ "pl_view": view, "pl_seat": seat, "label_size": "xl" });
                let label = PilotStyle::from_settings(&settings).label().to_owned();
                for shown in [
                    PilotView::default(),
                    gunner.clone(),
                    PilotView {
                        armistice: true,
                        ..gunner.clone()
                    },
                    PilotView {
                        change: Some((Change::Raised, 0)),
                        ..gunner.clone()
                    },
                ] {
                    label::assert_clear(&pictured(&settings, &shown), &label);
                }
            }
        }
    }
}
