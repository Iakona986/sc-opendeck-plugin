//! The Flight Instruments dial and what the other dials share with it: the look, the segment, readings.

pub mod dials;
pub mod flight_dial;
pub mod game_dial;
pub mod mission;
pub mod navigation;
mod paint;
pub mod pilot;
pub mod ship_dial;

use sc_telemetry_proto::v1::TelemetryStreamResponse;
use sd_protocol::{ImageSource, Outbound};
use serde_json::{json, Value as Json};

use crate::keys::KeyInstance;
use crate::outbound::KeyUpdate;
use crate::render::font::Face as FontFace;
use crate::render::svg::{n, Svg};
use crate::style::{self, Rgb, Role, Shade};

use paint::Ink;

pub const LAYOUT: &str = "layouts/instruments.json";

pub const ITEM: &str = "instrument";

const WIDTH: u32 = 200;
const HEIGHT: u32 = 100;
const W: f32 = 200.0;
const H: f32 = 100.0;

pub mod keys {
    pub const COLOR: &str = "instr_color";
    pub const STYLE: &str = "instr_style";
    pub const EDGES: &str = "instr_edges";
    pub const FONT: &str = "value_font";
    pub const TURN_KIND: &str = "turn_kind";
    pub const TURN_RIGHT_ACTION: &str = "turn_right_action";
    pub const TURN_LEFT_ACTION: &str = "turn_left_action";
    pub const TURN_RIGHT_KEYS: &str = "turn_right_keys";
    pub const TURN_LEFT_KEYS: &str = "turn_left_keys";
}

// One spin of the dial fires at most this many times.
const MAX_TURN_REPEATS: u8 = 8;

/// What one detent of a turn does when the turn is not paging instruments.
#[must_use]
pub fn turn_action(settings: &Json, clockwise: bool) -> crate::press::PressAction {
    let kind = style::text(settings, keys::TURN_KIND);
    let (action, shortcut) = if clockwise {
        (keys::TURN_RIGHT_ACTION, keys::TURN_RIGHT_KEYS)
    } else {
        (keys::TURN_LEFT_ACTION, keys::TURN_LEFT_KEYS)
    };
    let owned = |key| style::text(settings, key).map(str::to_owned);
    crate::press::PressSettings {
        kind: kind
            .filter(|kind| matches!(*kind, "game" | "keys"))
            .map(str::to_owned),
        action: owned(action),
        keys: owned(shortcut),
    }
    .action()
}

/// Whether a turn fires actions instead of paging instruments.
#[must_use]
pub fn turns(settings: &Json) -> bool {
    matches!(
        style::text(settings, keys::TURN_KIND),
        Some("game" | "keys")
    )
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Style {
    Glass,
    Minimal,
    Hud,
}

/// How a segment marks its edges on the touch strip.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Edges {
    Dividers,
    Frame,
    None,
}

fn pick<T: Copy>(settings: &Json, key: &str, options: &[(&str, T)], default: T) -> T {
    style::text(settings, key)
        .and_then(|text| options.iter().find(|(name, _)| *name == text))
        .map_or(default, |(_, value)| *value)
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Look {
    pub color: Rgb,
    pub see_through: bool,
    pub style: Style,
    pub edges: Edges,
    pub font: FontFace,
    pub glow: bool,
}

impl Look {
    #[must_use]
    pub fn from_settings(settings: &Json) -> Self {
        Self {
            color: style::color(settings, keys::COLOR, Shade::Role(Role::Accent)),
            see_through: style::flag(settings, style::SEE_THROUGH, false),
            style: pick(
                settings,
                keys::STYLE,
                &[("minimal", Style::Minimal), ("hud", Style::Hud)],
                Style::Glass,
            ),
            edges: pick(
                settings,
                keys::EDGES,
                &[("frame", Edges::Frame), ("none", Edges::None)],
                Edges::Dividers,
            ),
            font: style::text(settings, keys::FONT)
                .and_then(FontFace::parse)
                .unwrap_or(FontFace::Condensed),
            glow: true,
        }
    }

    // Any setting that changes the picture must change the digest.
    fn digest(&self) -> String {
        format!("{self:?}")
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct BoostReading {
    pub output: f32,
    pub reserves: f32,
    pub engaged: bool,
    pub critical: bool,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Readings {
    pub heading: f32,
    /// Infinite in space, where the game sends no altitude.
    pub altitude: f32,
    pub radar_altitude: f32,
    pub vertical_speed: f32,
    /// m/s.
    pub speed: f32,
    pub atmospheric_density: f32,
    pub g: Option<(f32, f32)>,
    pub hydrogen: f32,
    pub quantum: Option<f32>,
    pub boost: Option<BoostReading>,
}

impl Readings {
    /// `None` with no frame or no flight instruments, such as on foot.
    #[must_use]
    pub fn of(frame: &TelemetryStreamResponse) -> Option<Self> {
        let instruments = frame
            .vehicle
            .as_ref()?
            .state
            .as_ref()?
            .flight
            .as_ref()?
            .instruments
            .as_ref()?;
        Some(Self {
            heading: bearing(instruments.heading),
            altitude: instruments.altitude.unwrap_or(f32::INFINITY),
            radar_altitude: instruments.radar_altitude,
            vertical_speed: instruments.vertical_speed_indicator,
            speed: instruments.speed,
            atmospheric_density: instruments.atmospheric_density,
            g: instruments.g_meter.map(|g| (g.current, g.max)),
            hydrogen: instruments.hydrogen_fuel,
            quantum: instruments.quantum_fuel,
            boost: instruments.boost.map(|boost| BoostReading {
                output: boost.output,
                reserves: boost.reserves,
                engaged: boost.engaged,
                critical: boost.critical,
            }),
        })
    }
}

/// On [0, 360) whatever the stream sends: the heading keys count whole degrees from it.
fn bearing(heading: f32) -> f32 {
    if !heading.is_finite() {
        return 0.0;
    }
    // A tiny negative heading wraps to exactly 360.0 in f32.
    let wrapped = heading.rem_euclid(360.0);
    if wrapped < 360.0 {
        wrapped
    } else {
        0.0
    }
}

/// How the side bars move: solid at an opacity, running dashes, or dotted.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) enum BarMotion {
    Solid(f32),
    Chase { dash: (f32, f32), offset: f32 },
    Dotted,
}

impl BarMotion {
    /// The running dashes Game and Mission share, `phase` in `0..1`.
    pub(crate) fn chase(phase: f32) -> Self {
        Self::Chase {
            dash: (10.0, 7.0),
            offset: -phase * 17.0,
        }
    }
}

const BAR_WIDTH: f32 = 3.0;
const BAR_TOP: f32 = 6.0;

/// Two 3 px bars down the left and right edges of a dial segment.
pub(crate) fn side_bars(svg: &mut Svg, color: Rgb, motion: BarMotion) {
    let extra = match motion {
        BarMotion::Solid(opacity) if opacity < 1.0 => {
            format!(r#" stroke-opacity="{}""#, n(opacity))
        }
        BarMotion::Solid(_) => String::new(),
        BarMotion::Chase { dash, offset } => format!(
            r#" stroke-dasharray="{} {}" stroke-dashoffset="{}""#,
            n(dash.0),
            n(dash.1),
            n(offset)
        ),
        BarMotion::Dotted => r#" stroke-dasharray="2 5" stroke-linecap="round""#.to_owned(),
    };
    let (left, right) = (BAR_WIDTH / 2.0, W - BAR_WIDTH / 2.0);
    let (top, bottom) = (BAR_TOP, H - BAR_TOP);
    svg.raw(&format!(
        r#"<path d="M{} {}V{}M{} {}V{}" fill="none" stroke="{color}" stroke-width="{}"{extra}/>"#,
        n(left),
        n(top),
        n(bottom),
        n(right),
        n(top),
        n(bottom),
        n(BAR_WIDTH)
    ));
}

/// One touch-strip segment: background, edges, stale shrink and HUD glow around `body`.
fn segment(
    look: &Look,
    live: bool,
    stale: bool,
    body: impl FnOnce(&mut Svg, &Ink),
) -> crate::render::Document {
    let ink = Ink::new(look, live);
    let mut svg = Svg::new();
    let framed = look.edges == Edges::Frame;
    if !look.see_through {
        let corner = if framed { 10.0 } else { 0.0 };
        svg.rect(0.0, 0.0, W, H, corner, &ink.glass.to_string(), 0.9);
    }
    let edge = ink.faded(
        ink.accent,
        if look.style == Style::Hud { 0.6 } else { 0.35 },
    );
    match look.edges {
        Edges::Frame => svg.raw(&format!(
            r#"<rect x="1" y="1" width="198" height="98" rx="9" fill="none" stroke="{edge}" stroke-width="1.5"/>"#
        )),
        // Each segment draws half a line on both sides, so neighbours meet as one divider.
        Edges::Dividers => svg.raw(&format!(
            r#"<path d="M0 14V86M200 14V86" stroke="{edge}" stroke-width="2"/>"#
        )),
        Edges::None => {}
    }
    if stale {
        let scale = crate::render::stale::DIAL_ABOVE_BAR;
        svg.raw(&format!(
            r#"<g transform="translate({} 0) scale({scale})">"#,
            n(W * (1.0 - scale) / 2.0)
        ));
    }
    let glow = look.style == Style::Hud && look.glow && ink.live;
    if glow {
        svg.define(
            r#"<filter id="glow" x="-10%" y="-10%" width="120%" height="120%"><feGaussianBlur stdDeviation="1.6" result="blur"/><feMerge><feMergeNode in="blur"/><feMergeNode in="SourceGraphic"/></feMerge></filter>"#,
        );
        svg.raw(r#"<g filter="url(#glow)">"#);
    }
    body(&mut svg, &ink);
    if glow {
        svg.raw("</g>");
    }
    if stale {
        svg.raw("</g>");
    }
    svg.finish_sized(WIDTH, HEIGHT)
}

/// What a segment wears over its picture: a grey band with a word, and the death tint.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Marks {
    pub veil: Option<crate::render::stale::Veil>,
    pub dead: bool,
}

impl Marks {
    #[must_use]
    pub fn of(ctx: &crate::tick::RenderContext<'_>) -> Self {
        Self {
            veil: ctx.veil(),
            dead: ctx.dead && ctx.live,
        }
    }

    /// For a dial that draws its own STALE picture: only the OFFLINE band.
    #[must_use]
    pub fn offline_only(ctx: &crate::tick::RenderContext<'_>) -> Self {
        Self {
            veil: ctx
                .veil()
                .filter(|veil| *veil == crate::render::stale::Veil::Offline),
            ..Self::of(ctx)
        }
    }

    #[must_use]
    pub fn veiled(self) -> bool {
        self.veil.is_some()
    }

    #[must_use]
    pub fn digest(self) -> String {
        format!(
            "{}{}",
            crate::render::stale::Veil::digest(self.veil),
            if self.dead { "~dead" } else { "" }
        )
    }
}

/// The `setFeedback` that puts a drawn segment on the strip.
fn publish(
    context: &str,
    key: &KeyInstance,
    digest: String,
    document: &crate::render::Document,
    marks: Marks,
) -> Option<KeyUpdate> {
    let ImageSource::Base64(uri) = document
        .png_image_dial(WIDTH, HEIGHT, marks.veil, marks.dead)
        .ok()?
    else {
        return None;
    };
    Some(KeyUpdate::new(
        key.kind.drain_class(),
        digest,
        vec![Outbound::set_feedback(context, json!({ ITEM: uri }))],
    ))
}

#[cfg(test)]
mod tests {
    use super::*;
    use sc_telemetry_proto::v1::{
        VehicleFlight, VehicleFlightInstruments, VehicleFrame, VehicleState,
    };

    fn bars(motion: BarMotion) -> String {
        let mut svg = Svg::new();
        side_bars(&mut svg, Rgb(255, 0, 0), motion);
        svg.finish().as_str().to_owned()
    }

    #[test]
    fn a_dial_is_marked_offline_dead_or_stale() {
        use crate::render::stale::Veil;
        let at = |live, stale, dead| crate::tick::RenderContext {
            frame: None,
            phase: crate::tick::FlashPhase::at(0),
            stale,
            live,
            dead,
            tick: 0,
            must_draw: false,
        };
        assert_eq!(Marks::of(&at(true, false, false)), Marks::default());
        assert_eq!(
            Marks::of(&at(false, false, false)).veil,
            Some(Veil::Offline)
        );
        assert!(Marks::of(&at(true, false, true)).dead);
        assert!(
            !Marks::of(&at(false, false, true)).dead,
            "no death without a session"
        );
        assert_eq!(Marks::offline_only(&at(true, true, false)).veil, None);
        assert_ne!(
            Marks::of(&at(true, false, true)).digest(),
            Marks::default().digest()
        );
    }

    #[test]
    fn side_bars_draw_two_vertical_lines_and_no_rect() {
        let text = bars(BarMotion::Solid(1.0));
        assert!(text.contains("M1.5 6V94"));
        assert!(text.contains("M198.5 6V94"));
        assert!(text.contains(r#"stroke-width="3""#));
        assert!(!text.contains("<rect"));
        assert!(!text.contains("stroke-opacity"));
    }

    #[test]
    fn a_chase_carries_its_pattern_and_offset() {
        let text = bars(BarMotion::Chase {
            dash: (10.0, 6.0),
            offset: -3.0,
        });
        assert!(text.contains(r#"stroke-dasharray="10 6""#));
        assert!(text.contains(r#"stroke-dashoffset="-3""#));
    }

    #[test]
    fn dotted_bars_use_the_dotted_pattern() {
        assert!(bars(BarMotion::Dotted).contains(r#"stroke-dasharray="2 5""#));
    }

    #[test]
    fn solid_bars_breathe_through_opacity() {
        assert!(bars(BarMotion::Solid(0.5)).contains(r#"stroke-opacity="0.5""#));
    }

    fn frame_heading(heading: f32) -> TelemetryStreamResponse {
        TelemetryStreamResponse {
            vehicle: Some(VehicleFrame {
                state: Some(VehicleState {
                    flight: Some(VehicleFlight {
                        instruments: Some(VehicleFlightInstruments {
                            heading,
                            ..Default::default()
                        }),
                        ..Default::default()
                    }),
                    ..Default::default()
                }),
            }),
            ..Default::default()
        }
    }

    #[test]
    fn a_heading_off_the_circle_reaches_the_keys_on_it() {
        for (sent, read) in [
            (90.0, 90.0),
            (-90.0, 270.0),
            (725.0, 5.0),
            (-f32::EPSILON, 0.0),
            (f32::INFINITY, 0.0),
            (f32::NEG_INFINITY, 0.0),
            (f32::NAN, 0.0),
        ] {
            let readings = Readings::of(&frame_heading(sent)).expect("flight instruments");
            assert_eq!(readings.heading, read, "{sent}");
        }
        let huge = Readings::of(&frame_heading(f32::MAX)).expect("flight instruments");
        assert!((0.0..360.0).contains(&huge.heading), "{}", huge.heading);
    }
}
