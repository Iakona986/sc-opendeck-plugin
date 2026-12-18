//! The Flight Instruments dial: tabs for every instrument at once and for each one, a style per tab.

use std::collections::VecDeque;
use std::time::{Duration, Instant};

use sc_telemetry_proto::v1::{TelemetryStreamResponse, VehicleComponentDeploymentState};
use serde_json::Value as Json;

use crate::keys::encoder::{Effect, Gesture, Ignored};
use crate::keys::flight::Trend;
use crate::keys::KeyInstance;
use crate::outbound::KeyUpdate;
use crate::render::fit::Slot;
use crate::render::svg::{n, Anchor, Svg};
use crate::render::tape;
use crate::settings::{TerrainConfig, TerrainWhen};
use crate::style::{self, palette, Rgb, Role, Theme};
use crate::tick::RenderContext;

use super::navigation::{
    absent, big, centred, fitted, label, steady, steady_centred, steady_label, steady_width,
    word_face, word_width, LEFT, RIGHT, SMALL,
};
use super::paint::Ink;
use super::{publish, segment, Look, Marks, Readings, MAX_TURN_REPEATS, W};

pub mod keys {
    pub const START: &str = "fd_start";
    /// The style each tab opens in, in `Tab::ALL` order after ALL.
    pub const STYLES: [&str; 5] = ["fd_hdg", "fd_spd", "fd_alt", "fd_atm", "fd_g"];
    pub const AUTO: &str = "fd_auto";
    pub const VIEW_LOW: &str = "fd_view_low";
    pub const VIEW_ATMO: &str = "fd_view_atmo";
    pub const VIEW_SPACE: &str = "fd_view_space";
    pub const DENSITY_REF: &str = "fd_atmo_ref";
    pub const G_CAUTION: &str = "fd_g_caution";
    pub const G_DANGER: &str = "fd_g_danger";
}

/// Earth's sea-level density in kg/m³: the reference tick unless the dial sets its own.
pub const DENSITY_REF: f32 = 1.225;
pub const G_CAUTION: f32 = 6.0;
pub const G_DANGER: f32 = 9.0;
/// Under this density, in kg/m³, the atmosphere reads VACUUM.
const VACUUM: f32 = 0.005;
/// The ALT tab leads with radar altitude below this, in metres, and goes back above `RADAR_HIGH`; it also bounds `LowAlt`.
const RADAR_LOW: f32 = 1000.0;
const RADAR_HIGH: f32 = 1200.0;
const G_MIN: f32 = -3.0;
const G_MAX: f32 = 12.0;
const SAMPLE_EVERY: Duration = Duration::from_millis(250);
/// Samples kept: thirty seconds of speed and height.
const SAMPLES: usize = 120;
/// The ALT style with the altitude and V/S tapes, which settings for the old V/S tab open.
const ALT_TAPES: u8 = 4;

const TAB_SIZE: f32 = 11.0;
const TAB_PAD: f32 = 3.0;
const TAB_TOP: f32 = 4.0;
const TAB_H: f32 = 15.0;
const HEAD: f32 = 16.0;
/// The TERRAIN chip fills the header band, larger than a tab so it reads at a glance.
const TERRAIN_SIZE: f32 = 17.0;
const TERRAIN_TOP: f32 = 1.0;
const TERRAIN_H: f32 = 21.0;
/// Descending faster than this, in m/s, counts as descending for TERRAIN.
const DESCENDING: f32 = -0.5;
const CAUTION_CYCLE: u64 = 21;
const WARNING_CYCLE: u64 = 12;
const CRITICAL_CYCLE: u64 = 6;
const TOP: f32 = 24.0;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub enum Tab {
    #[default]
    All,
    Hdg,
    Spd,
    Alt,
    Atm,
    G,
}

impl Tab {
    pub const ALL: [Tab; 6] = [Tab::All, Tab::Hdg, Tab::Spd, Tab::Alt, Tab::Atm, Tab::G];

    fn word(self) -> &'static str {
        match self {
            Tab::All => "ALL",
            Tab::Hdg => "HDG",
            Tab::Spd => "SPD",
            Tab::Alt => "ALT",
            Tab::Atm => "ATM",
            Tab::G => "G",
        }
    }

    fn title(self) -> &'static str {
        match self {
            Tab::All => "FLT",
            Tab::Hdg => "HDG",
            Tab::Spd => "SPD",
            Tab::Alt => "ALT",
            Tab::Atm => "ATMO",
            Tab::G => "G-FORCE",
        }
    }

    /// The id the settings spell it with.
    #[must_use]
    pub fn id(self) -> &'static str {
        match self {
            Tab::All => "all",
            Tab::Hdg => "hdg",
            Tab::Spd => "spd",
            Tab::Alt => "alt",
            Tab::Atm => "atm",
            Tab::G => "g",
        }
    }

    /// How many styles a push cycles through.
    fn styles(self) -> u8 {
        match self {
            Tab::All => 1,
            Tab::Hdg => 4,
            Tab::Spd => 3,
            Tab::Alt => 5,
            Tab::Atm | Tab::G => 2,
        }
    }

    fn index(self) -> usize {
        Tab::ALL.iter().position(|tab| *tab == self).unwrap_or(0)
    }
}

/// A tab and the style it shows; `None` is the dial's own style for the tab.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct View {
    pub tab: Tab,
    pub style: Option<u8>,
}

/// The view a tab id names; `vs`, a removed tab, names the altitude and V/S tapes.
fn tab_view(id: &str) -> Option<View> {
    if id == "vs" {
        return Some(View {
            tab: Tab::Alt,
            style: Some(ALT_TAPES),
        });
    }
    let tab = Tab::ALL.into_iter().find(|tab| tab.id() == id)?;
    Some(View { tab, style: None })
}

/// Reads `tab` or `tab:letter`; an unknown tab is no view.
fn parse_view(text: &str) -> Option<View> {
    let (id, letter) = match text.split_once(':') {
        Some((id, letter)) => (id, Some(letter)),
        None => (text, None),
    };
    let view = tab_view(id)?;
    Some(View {
        style: view
            .style
            .or_else(|| letter.map(|letter| style_letter(letter, view.tab))),
        ..view
    })
}

/// The style a letter names for a tab: `a` is 0, clamped to the tab's last style.
fn style_letter(text: &str, tab: Tab) -> u8 {
    text.bytes()
        .next()
        .filter(u8::is_ascii_lowercase)
        .map_or(0, |letter| letter - b'a')
        .min(tab.styles() - 1)
}

#[derive(Clone, Copy, Debug, PartialEq, Hash)]
pub struct FlightDialStyle {
    pub start: Tab,
    /// The style each tab opens in, by `Tab::index`.
    pub styles: [u8; Tab::ALL.len()],
    pub auto: bool,
    /// The view each sub-mode brings up, by `SubMode::index`.
    pub views: [Option<View>; 3],
    density_ref: u32,
    g_caution: u32,
    g_danger: u32,
}

impl FlightDialStyle {
    #[must_use]
    pub fn from_settings(settings: &Json) -> Self {
        let start = style::text(settings, keys::START).and_then(tab_view);
        let mut styles = [0; Tab::ALL.len()];
        for (slot, (key, tab)) in styles[1..]
            .iter_mut()
            .zip(keys::STYLES.iter().zip(&Tab::ALL[1..]))
        {
            *slot = style::text(settings, key).map_or_else(
                || {
                    start
                        .filter(|view| view.tab == *tab)
                        .and_then(|view| view.style)
                        .unwrap_or(0)
                },
                |letter| style_letter(letter, *tab),
            );
        }
        let start = start.map(|view| view.tab).unwrap_or_default();
        let view = |key| style::text(settings, key).and_then(parse_view);
        #[allow(clippy::cast_possible_truncation)] // clamped first
        let number = |key, default: f32, low: f64, high: f64| {
            style::number(settings, key)
                .map_or(default, |value| value.clamp(low, high) as f32)
                .to_bits()
        };
        Self {
            start,
            styles,
            auto: style::flag(settings, keys::AUTO, true),
            views: [
                view(keys::VIEW_LOW),
                view(keys::VIEW_ATMO),
                view(keys::VIEW_SPACE),
            ],
            density_ref: number(keys::DENSITY_REF, DENSITY_REF, 0.01, 100.0),
            g_caution: number(keys::G_CAUTION, G_CAUTION, 0.0, f64::from(G_MAX)),
            g_danger: number(keys::G_DANGER, G_DANGER, 0.0, f64::from(G_MAX)),
        }
    }

    fn density_ref(&self) -> f32 {
        f32::from_bits(self.density_ref)
    }

    fn g_caution(&self) -> f32 {
        f32::from_bits(self.g_caution)
    }

    fn g_danger(&self) -> f32 {
        f32::from_bits(self.g_danger).max(self.g_caution())
    }
}

/// What a dial has been turned and pushed to, per context.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub struct FlightDial {
    /// `None` until a gesture picks a tab: the dial shows its start tab.
    tab: Option<Tab>,
    /// Pushes per tab since the dial appeared, by `Tab::index`.
    pushes: [u8; Tab::ALL.len()],
    /// The pass of the last gesture, so a later gear deployment or view can take over the dial.
    touched: Option<u64>,
    /// The style a view brought to its tab when a gesture adopted it.
    adopted: Option<(Tab, u8)>,
}

/// Which regime of flight the ship is in, from its altitude.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SubMode {
    LowAlt,
    Atmo,
    Space,
}

impl SubMode {
    pub const ALL: [SubMode; 3] = [SubMode::LowAlt, SubMode::Atmo, SubMode::Space];

    #[must_use]
    pub fn index(self) -> usize {
        match self {
            SubMode::LowAlt => 0,
            SubMode::Atmo => 1,
            SubMode::Space => 2,
        }
    }
}

/// How close the ground is, near it, while the terrain warning shows.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum TerrainLevel {
    Caution,
    Warning,
    Critical,
}

impl TerrainLevel {
    fn cycle(self) -> u64 {
        match self {
            TerrainLevel::Caution => CAUTION_CYCLE,
            TerrainLevel::Warning => WARNING_CYCLE,
            TerrainLevel::Critical => CRITICAL_CYCLE,
        }
    }
}

/// What the dial reads between frames: histories, gear deployment, the FLY sub-mode and its entries, the terrain level.
#[derive(Debug, Default)]
pub struct Watch {
    samples: VecDeque<Sample>,
    sampled: Option<Instant>,
    trend: Trend,
    gear: Option<i32>,
    /// The pass the gear last began deploying.
    deployed: Option<u64>,
    radar_low: bool,
    has_g: bool,
    /// This pass's sub-mode; `None` without flight data.
    sub_mode: Option<SubMode>,
    /// The last sub-mode seen, kept across gaps in the flight data.
    last_known: Option<SubMode>,
    /// The pass each sub-mode was last entered, by `SubMode::index`.
    entered: [Option<u64>; 3],
    landed: bool,
    terrain: Option<TerrainLevel>,
}

#[derive(Clone, Copy, Debug, PartialEq)]
struct Sample {
    speed: f32,
    /// Altitude of the ship and of the ground below, in metres; `None` away from a planet.
    altitude: Option<f32>,
    ground: Option<f32>,
}

/// What a gesture needs to know about the flight.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Sense {
    pub tick: u64,
    pub has_g: bool,
    /// The pass the gear last began deploying.
    pub deployed: Option<u64>,
    pub sub_mode: Option<SubMode>,
    pub entered: [Option<u64>; 3],
    /// A TERRAIN chip covers the tab strip, so taps on the strip pick nothing.
    pub terrain: bool,
}

impl Watch {
    /// The acceleration along the speed, for the Flight Instrument key and the SPD tab.
    pub fn observe(
        &mut self,
        frame: Option<&TelemetryStreamResponse>,
        now: Instant,
        tick: u64,
        terrain: TerrainConfig,
    ) -> Option<f32> {
        let acceleration = self.trend.observe(frame, now);
        let readings = frame.and_then(Readings::of);
        self.has_g = readings.is_some_and(|readings| readings.g.is_some());
        let flight_state = frame
            .and_then(|frame| frame.vehicle.as_ref()?.state.as_ref()?.flight.as_ref())
            .and_then(|flight| flight.state.as_ref());
        let gear = flight_state.and_then(|state| state.gear);
        self.landed = flight_state.is_some_and(|state| state.is_landed);
        let deploying = VehicleComponentDeploymentState::Deploying as i32;
        if gear == Some(deploying) && self.gear.is_some_and(|before| before != deploying) {
            self.deployed = Some(tick);
        }
        self.gear = gear;
        let Some(readings) = readings else {
            self.radar_low = false;
            self.sub_mode = None;
            self.terrain = None;
            self.samples.clear();
            self.sampled = None;
            return acceleration;
        };
        let radar = readings.radar_altitude;
        let near = readings.altitude.is_finite();
        self.radar_low = near
            && if self.radar_low {
                radar < RADAR_HIGH
            } else {
                radar < RADAR_LOW
            };
        let sub_mode = if !near {
            SubMode::Space
        } else if self.radar_low {
            SubMode::LowAlt
        } else {
            SubMode::Atmo
        };
        self.sub_mode = Some(sub_mode);
        self.terrain = terrain_level(
            self.sub_mode,
            radar,
            readings.vertical_speed,
            self.landed,
            terrain,
        );
        if self.last_known != Some(sub_mode) {
            self.entered[sub_mode.index()] = Some(tick);
            self.last_known = Some(sub_mode);
        }
        if self
            .sampled
            .is_none_or(|at| now.duration_since(at) >= SAMPLE_EVERY)
        {
            self.sampled = Some(now);
            self.samples.push_back(Sample {
                speed: readings.speed,
                altitude: near.then_some(readings.altitude),
                ground: near.then_some(readings.altitude - radar),
            });
            while self.samples.len() > SAMPLES {
                self.samples.pop_front();
            }
        }
        acceleration
    }

    #[must_use]
    pub fn sense(&self, tick: u64) -> Sense {
        Sense {
            tick,
            has_g: self.has_g,
            deployed: self.deployed,
            sub_mode: self.sub_mode,
            entered: self.entered,
            terrain: self.terrain.is_some(),
        }
    }
}

/// The TERRAIN level near the ground, when the configuration lets it show.
fn terrain_level(
    sub_mode: Option<SubMode>,
    radar: f32,
    vertical: f32,
    landed: bool,
    config: TerrainConfig,
) -> Option<TerrainLevel> {
    if sub_mode != Some(SubMode::LowAlt) {
        return None;
    }
    let shows = match config.when {
        TerrainWhen::Descending => vertical < DESCENDING && !landed,
        TerrainWhen::NotLanded => !landed,
        TerrainWhen::Always => true,
        TerrainWhen::Off => false,
    };
    if !shows {
        None
    } else if radar < f32::from(config.critical) {
        Some(TerrainLevel::Critical)
    } else if radar < f32::from(config.warning) {
        Some(TerrainLevel::Warning)
    } else if radar < f32::from(config.caution) {
        Some(TerrainLevel::Caution)
    } else {
        None
    }
}

fn tabs(has_g: bool) -> Vec<Tab> {
    Tab::ALL
        .into_iter()
        .filter(|tab| has_g || *tab != Tab::G)
        .collect()
}

/// Whether something that happened on pass `at` came after `touched`; no gesture yet means it did.
fn later(at: u64, touched: Option<u64>) -> bool {
    touched.is_none_or(|touched| at > touched)
}

/// The dial's latest view and its entry pass, among sub-modes it has a view for.
fn latest_view(style: &FlightDialStyle, entered: &[Option<u64>; 3]) -> Option<(View, u64)> {
    SubMode::ALL
        .into_iter()
        .filter_map(|mode| Some((style.views[mode.index()]?, entered[mode.index()]?)))
        .max_by_key(|(_, at)| *at)
}

/// The latest view, while no gesture or (with auto on) gear deployment has come since its entry.
fn active_view(style: &FlightDialStyle, dial: FlightDial, sense: &Sense) -> Option<View> {
    let (view, at) = latest_view(style, &sense.entered)?;
    (later(at, dial.touched) && (!style.auto || sense.deployed.is_none_or(|gear| at > gear)))
        .then_some(view)
}

/// Whether the style a gesture adopted still applies: no view has been entered since.
fn adopted_holds(style: &FlightDialStyle, dial: FlightDial, entered: &[Option<u64>; 3]) -> bool {
    latest_view(style, entered).is_none_or(|(_, at)| !later(at, dial.touched))
}

/// What the dial shows this pass: (tab, style index).
fn showing(style: &FlightDialStyle, dial: FlightDial, sense: &Sense) -> (Tab, u8) {
    let fallback = |tab: Tab| {
        if tab == Tab::G && !sense.has_g {
            Tab::All
        } else {
            tab
        }
    };
    if let Some(view) = active_view(style, dial, sense) {
        let tab = fallback(view.tab);
        let own = view
            .style
            .filter(|_| tab == view.tab)
            .unwrap_or(style.styles[tab.index()]);
        return (tab, own % tab.styles());
    }
    let tab = if auto_shown(style, dial, sense.deployed) {
        Tab::Alt
    } else {
        fallback(dial.tab.unwrap_or(style.start))
    };
    let index = tab.index();
    let base = dial
        .adopted
        .filter(|(adopted, _)| *adopted == tab && adopted_holds(style, dial, &sense.entered))
        .map_or(style.styles[index], |(_, adopted)| adopted);
    (tab, (base + dial.pushes[index]) % tab.styles())
}

/// Whether a gear deployment brought the dial to ALT, which then leads with radar altitude.
fn auto_shown(style: &FlightDialStyle, dial: FlightDial, deployed: Option<u64>) -> bool {
    style.auto && deployed.is_some_and(|at| later(at, dial.touched))
}

/// Whether ALT leads with radar altitude: near the ground, or brought up by the gear.
fn radar_first(style: &FlightDialStyle, dial: FlightDial, sense: &Sense, radar_low: bool) -> bool {
    radar_low
        || (auto_shown(style, dial, sense.deployed) && active_view(style, dial, sense).is_none())
}

/// A turn steps through the tabs, a push cycles the tab's style, a long push goes back to ALL.
pub fn apply(
    dial: &mut FlightDial,
    gesture: Gesture,
    settings: &Json,
    sense: Sense,
    tap: Option<[u32; 2]>,
    push_is_set: bool,
    turn_is_set: bool,
) -> Effect {
    match gesture {
        Gesture::Press if push_is_set => return Effect::OwnPress,
        Gesture::Rotate(ticks) if turn_is_set => {
            return Effect::Turn {
                clockwise: ticks > 0,
                count: u8::try_from(ticks.unsigned_abs())
                    .unwrap_or(u8::MAX)
                    .min(MAX_TURN_REPEATS),
            }
        }
        _ => {}
    }
    #[allow(clippy::cast_precision_loss)] // a point on a 200x100 segment
    let on_strip = tap.is_some_and(|[_, y]| (y as f32) <= TAB_TOP + TAB_H + 4.0);
    if gesture == Gesture::Tap && sense.terrain && on_strip {
        return Effect::Ignored(Ignored::NoMovement);
    }
    let style = FlightDialStyle::from_settings(settings);
    adopt(dial, &style, &sense);
    // A gesture that only adopts a view changes nothing visible.
    let before = *dial;
    let listed = tabs(sense.has_g);
    let (current, _) = showing(&style, *dial, &sense);
    match gesture {
        Gesture::Rotate(ticks) => {
            let at = listed.iter().position(|tab| *tab == current).unwrap_or(0);
            let len = i64::try_from(listed.len()).unwrap_or(1);
            let to = (i64::try_from(at).unwrap_or(0) + i64::from(ticks)).rem_euclid(len);
            dial.tab = listed.get(usize::try_from(to).unwrap_or(0)).copied();
        }
        Gesture::Press => {}
        Gesture::Release if push_is_set => {}
        Gesture::Release => {
            dial.tab = Some(current);
            push(dial, current);
        }
        Gesture::Hold | Gesture::LongTouch => dial.tab = Some(Tab::All),
        Gesture::Tap => {
            #[allow(clippy::cast_precision_loss)] // a point on a 200x100 segment
            let picked = tap.filter(|_| on_strip).and_then(|[x, _]| {
                strip(&listed)
                    .into_iter()
                    .find(|(_, left, right)| (left - 2.0..=right + 2.0).contains(&(x as f32)))
                    .map(|(tab, _, _)| tab)
            });
            match picked {
                Some(tab) => dial.tab = Some(tab),
                None if tap.is_some() => {
                    dial.tab = Some(current);
                    push(dial, current);
                }
                None => {}
            }
        }
    }
    dial.touched = Some(sense.tick);
    if dial.tab == before.tab && dial.pushes == before.pushes {
        Effect::Ignored(Ignored::NoMovement)
    } else {
        Effect::Moved
    }
}

/// Takes an active view as the dial's own pick, so a gesture starts from what the dial shows.
fn adopt(dial: &mut FlightDial, style: &FlightDialStyle, sense: &Sense) {
    if !adopted_holds(style, *dial, &sense.entered) {
        dial.adopted = None;
    }
    if let Some(view) = active_view(style, *dial, sense) {
        dial.tab = Some(view.tab);
        dial.adopted = view.style.map(|letter| (view.tab, letter));
        dial.pushes[view.tab.index()] = 0;
    }
}

fn push(dial: &mut FlightDial, tab: Tab) {
    let slot = &mut dial.pushes[tab.index()];
    *slot = (*slot + 1) % tab.styles();
}

/// Where each tab sits on the strip: its left and right edges, packed against the right.
fn strip(listed: &[Tab]) -> Vec<(Tab, f32, f32)> {
    let face = crate::render::font::Face::Condensed;
    let widths: Vec<f32> = listed
        .iter()
        .map(|tab| face.width(tab.word(), TAB_SIZE) + 2.0 * TAB_PAD)
        .collect();
    let mut right = RIGHT;
    let mut out = Vec::with_capacity(listed.len());
    for (tab, width) in listed.iter().zip(widths).rev() {
        out.push((*tab, right - width, right));
        right -= width + 1.0;
    }
    out.reverse();
    out
}

#[must_use]
pub fn render(
    context: &str,
    key: &KeyInstance,
    ctx: &RenderContext<'_>,
    dial: FlightDial,
    watch: &Watch,
    acceleration: Option<f32>,
    already_showing: impl FnOnce(&str) -> bool,
) -> Option<KeyUpdate> {
    let look = Look::from_settings(&key.settings);
    let style = FlightDialStyle::from_settings(&key.settings);
    let readings = ctx.frame.and_then(Readings::of);
    let sense = watch.sense(ctx.tick);
    let (tab, tab_style) = showing(&style, dial, &sense);
    let page = Page {
        tab,
        style: tab_style,
        radar_first: radar_first(&style, dial, &sense, watch.radar_low),
        acceleration,
        samples: &watch.samples,
        dial: &style,
        terrain: watch.terrain,
        tick: ctx.tick,
    };
    let live = ctx.frame.is_some();
    let marks = Marks::of(ctx);
    let document = segment(&look, live, marks.veiled(), |svg, ink| {
        page.draw(svg, ink, readings, &tabs(sense.has_g));
    });
    let digest = format!(
        "flight{:x}\u{1f}{}",
        style::hash_of(&document.as_str()),
        marks.digest()
    );
    if already_showing(&digest) {
        return None;
    }
    publish(context, key, digest, &document, marks)
}

struct Page<'a> {
    tab: Tab,
    style: u8,
    radar_first: bool,
    acceleration: Option<f32>,
    samples: &'a VecDeque<Sample>,
    dial: &'a FlightDialStyle,
    terrain: Option<TerrainLevel>,
    tick: u64,
}

impl Page<'_> {
    fn draw(&self, svg: &mut Svg, ink: &Ink, readings: Option<Readings>, listed: &[Tab]) {
        let left_of_tabs = strip(listed).first().map_or(RIGHT, |(_, left, _)| *left) - 4.0;
        fitted(
            svg,
            ink,
            LEFT,
            HEAD,
            Slot::new(left_of_tabs - LEFT, SMALL, 8.0),
            ink.label,
            Anchor::Start,
            self.tab.title(),
        );
        match self.terrain {
            Some(level) => terrain_chip(svg, ink, level, self.tick),
            None => draw_strip(svg, ink, listed, self.tab),
        }
        let Some(r) = readings else {
            absent(svg, ink, "NO SHIP");
            return;
        };
        match (self.tab, self.style) {
            (Tab::All, _) => all(svg, ink, &r),
            (Tab::Hdg, 1) => panorama(svg, ink, r.heading),
            (Tab::Hdg, 2) => compass_arc(svg, ink, r.heading),
            (Tab::Hdg, 3) => compass_rose(svg, ink, r.heading),
            (Tab::Hdg, _) => heading_tape(svg, ink, r.heading),
            (Tab::Spd, 1) => speed_log(svg, ink, r.speed),
            (Tab::Spd, 2) => speed_tape(svg, ink, r.speed, self.acceleration),
            (Tab::Spd, _) => speed_history(svg, ink, r.speed, self.acceleration, self.samples),
            (Tab::Alt, _) if !r.altitude.is_finite() => unset(svg, ink),
            (Tab::Alt, 1) => profile(svg, ink, &r, self.samples),
            (Tab::Alt, 2) => altitude_tape(svg, ink, &r),
            (Tab::Alt, 3) => stack(
                svg,
                ink,
                ("R-ALT", &metres(r.radar_altitude)),
                ("V/S", &vertical(r.vertical_speed)),
            ),
            (Tab::Alt, 4) => face_to_face(svg, ink, &r),
            (Tab::Alt, _) => dual(svg, ink, &r, self.radar_first),
            (Tab::Atm, 1) => stack(
                svg,
                ink,
                ("M/S", &speed(r.speed)),
                ("ATMO", &format!("{:.3}", r.atmospheric_density.max(0.0))),
            ),
            (Tab::Atm, _) => density(svg, ink, r.atmospheric_density, self.dial.density_ref()),
            (Tab::G, style) => match r.g {
                Some((current, peak)) if style == 1 => {
                    g_arc(svg, ink, current, peak, self.dial);
                }
                Some((current, peak)) => g_bar(svg, ink, current, peak, self.dial),
                None => {}
            },
        }
    }
}

fn draw_strip(svg: &mut Svg, ink: &Ink, listed: &[Tab], shown: Tab) {
    let theme = Theme::current();
    let face = crate::render::font::Face::Condensed;
    for (tab, left, right) in strip(listed) {
        let on = tab == shown;
        if on {
            svg.rect(
                left,
                TAB_TOP,
                right - left,
                TAB_H,
                2.0,
                &ink.accent.to_string(),
                1.0,
            );
        }
        let color = if on {
            theme.get(Role::Face)
        } else {
            ink.faded(ink.label, 0.8)
        };
        svg.text_in(
            (left + right) / 2.0,
            TAB_TOP + TAB_H / 2.0 + TAB_SIZE * face.cap_height() / 2.0,
            TAB_SIZE,
            color,
            Anchor::Middle,
            tab.word(),
            None,
            face,
            false,
        );
    }
}

/// The TERRAIN pill at the right of the strip: amber fading at caution and warning, red blinking at critical.
fn terrain_chip(svg: &mut Svg, ink: &Ink, level: TerrainLevel, tick: u64) {
    let theme = Theme::current();
    let phase = tick % level.cycle();
    let (fill, text, opacity) = match level {
        TerrainLevel::Critical if phase >= CRITICAL_CYCLE / 2 => return,
        TerrainLevel::Critical => (theme.get(Role::Danger), theme.get(Role::Value), 1.0),
        TerrainLevel::Caution | TerrainLevel::Warning => {
            #[allow(clippy::cast_precision_loss)] // a phase inside a short cycle
            let motion = phase as f32 / level.cycle() as f32;
            let swell = 0.5 + 0.5 * (std::f32::consts::TAU * motion).cos();
            (
                theme.get(Role::Caution),
                theme.get(Role::Face),
                0.3 + 0.7 * swell,
            )
        }
    };
    let word = "TERRAIN";
    let width = word_width(ink.font, word, TERRAIN_SIZE) + 16.0;
    svg.raw(&format!(r#"<g opacity="{}">"#, n(opacity)));
    svg.rect(
        RIGHT - width,
        TERRAIN_TOP,
        width,
        TERRAIN_H,
        3.0,
        &fill.to_string(),
        1.0,
    );
    label(
        svg,
        ink,
        RIGHT - width / 2.0,
        centred(ink, TERRAIN_SIZE, TERRAIN_TOP + TERRAIN_H / 2.0),
        TERRAIN_SIZE,
        text,
        Anchor::Middle,
        word,
    );
    svg.raw("</g>");
}

fn heading_text(heading: f32) -> String {
    #[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)] // 0..360
    let whole = (heading.rem_euclid(360.0).round() as u32) % 360;
    format!("{whole:03}")
}

fn cardinal(heading: f32) -> &'static str {
    const POINTS: [&str; 8] = ["N", "NE", "E", "SE", "S", "SW", "W", "NW"];
    #[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)] // 0..8
    let index = ((heading.rem_euclid(360.0) + 22.5) / 45.0) as usize % 8;
    POINTS[index]
}

fn cardinal_at(bearing: i32) -> Option<&'static str> {
    match bearing.rem_euclid(360) {
        0 => Some("N"),
        90 => Some("E"),
        180 => Some("S"),
        270 => Some("W"),
        _ => None,
    }
}

fn speed(value: f32) -> String {
    if value.abs() > 9999.0 {
        format!("{:.1}K", value / 1000.0)
    } else {
        format!("{:.0}", value.round() + 0.0)
    }
}

/// Metres with grouped thousands under 10 km, km with two decimals above.
fn metres(value: f32) -> String {
    if !value.is_finite() {
        "-----".to_owned()
    } else if value.abs() >= 10_000.0 {
        format!("{:.2} KM", value / 1000.0)
    } else {
        tape::scale_text(value, 1.0)
    }
}

/// A short height for a small cell.
fn metres_short(value: f32) -> String {
    if !value.is_finite() {
        "—".to_owned()
    } else if value.abs() >= 10_000.0 {
        format!("{:.1}K", value / 1000.0)
    } else {
        tape::scale_text(value, 1.0)
    }
}

fn vertical(value: f32) -> String {
    if value.abs() < 0.1 {
        "0.0".to_owned()
    } else {
        format!("{value:+.1}")
    }
}

fn number(svg: &mut Svg, ink: &Ink, x: f32, baseline: f32, slot: Slot, anchor: Anchor, text: &str) {
    steady(svg, ink, x, baseline, slot, ink.value, anchor, text);
}

/// A small line that carries a reading.
fn small_reading(
    svg: &mut Svg,
    ink: &Ink,
    x: f32,
    baseline: f32,
    color: Rgb,
    anchor: Anchor,
    text: &str,
) {
    steady_label(
        svg,
        ink,
        x,
        baseline,
        Slot::new(RIGHT - LEFT, SMALL, SMALL),
        color,
        anchor,
        text,
    );
}

fn small(svg: &mut Svg, ink: &Ink, x: f32, baseline: f32, color: Rgb, anchor: Anchor, text: &str) {
    label(svg, ink, x, baseline, SMALL, color, anchor, text);
}

fn quiet(ink: &Ink) -> Rgb {
    ink.faded(ink.label, 0.8)
}

fn triangle(svg: &mut Svg, color: Rgb, points: [(f32, f32); 3]) {
    svg.raw(&format!(
        r#"<path d="M{} {}L{} {}L{} {}Z" fill="{color}"/>"#,
        n(points[0].0),
        n(points[0].1),
        n(points[1].0),
        n(points[1].1),
        n(points[2].0),
        n(points[2].1)
    ));
}

fn path(svg: &mut Svg, d: &str, color: Rgb, width: f32) {
    svg.raw(&format!(
        r#"<path d="{d}" fill="none" stroke="{color}" stroke-width="{}"/>"#,
        n(width)
    ));
}

fn bar(svg: &mut Svg, ink: &Ink, top: f32, height: f32, from: f32, to: f32) {
    svg.rect(
        LEFT,
        top,
        RIGHT - LEFT,
        height,
        0.0,
        &ink.faded(ink.accent, 0.25).to_string(),
        1.0,
    );
    let (a, b) = (from.min(to).clamp(0.0, 1.0), from.max(to).clamp(0.0, 1.0));
    let span = RIGHT - LEFT;
    svg.rect(
        LEFT + span * a,
        top,
        span * (b - a),
        height,
        0.0,
        &ink.accent.to_string(),
        1.0,
    );
}

fn all(svg: &mut Svg, ink: &Ink, r: &Readings) {
    let cells = [
        ("HDG", heading_text(r.heading)),
        ("SPD", speed(r.speed)),
        ("ALT", metres_short(r.altitude)),
        (
            "R-ALT",
            if r.altitude.is_finite() {
                metres_short(r.radar_altitude)
            } else {
                "—".to_owned()
            },
        ),
        ("V/S", vertical(r.vertical_speed)),
        ("ATMO", format!("{:.2}", r.atmospheric_density.max(0.0))),
    ];
    let width = (RIGHT - LEFT) / 3.0;
    for (index, (name, value)) in cells.iter().enumerate() {
        #[allow(clippy::cast_precision_loss)] // six cells
        let (column, row) = ((index % 3) as f32, (index / 3) as f32);
        let x = LEFT + column * width + if column > 0.0 { 5.0 } else { 0.0 };
        let top = 24.0 + row * 38.0;
        small(svg, ink, x, top + 10.0, quiet(ink), Anchor::Start, name);
        number(
            svg,
            ink,
            x,
            top + 34.0,
            Slot::new(width - 8.0, 25.0, 10.0),
            Anchor::Start,
            value,
        );
    }
    let line = ink.faded(ink.accent, 0.3);
    path(
        svg,
        &format!(
            "M{} 26V98M{} 26V98M{} 61H{}",
            n(LEFT + width),
            n(LEFT + 2.0 * width),
            n(LEFT),
            n(RIGHT)
        ),
        line,
        1.0,
    );
}

fn heading_tape(svg: &mut Svg, ink: &Ink, heading: f32) {
    let per_degree = (RIGHT - LEFT) / 100.0;
    let mid = W / 2.0;
    svg.raw(&format!(
        r#"<rect x="{}" y="23" width="50" height="24" rx="2" fill="{}" stroke="{}" stroke-width="1.6"/>"#,
        n(mid - 25.0),
        ink.glass,
        ink.accent
    ));
    triangle(
        svg,
        ink.accent,
        [(mid - 5.0, 46.0), (mid + 5.0, 46.0), (mid, 51.0)],
    );
    number(
        svg,
        ink,
        mid,
        43.0,
        Slot::new(44.0, 21.0, 10.0),
        Anchor::Middle,
        &heading_text(heading),
    );
    let mut ticks = String::new();
    #[allow(clippy::cast_possible_truncation)] // a bearing
    let first = ((heading - 50.0) / 5.0).floor() as i32 * 5;
    for mark in (first..=first + 105).step_by(5) {
        #[allow(clippy::cast_precision_loss)] // a bearing
        let x = mid + (mark as f32 - heading) * per_degree;
        if !(LEFT..=RIGHT).contains(&x) {
            continue;
        }
        let long = mark.rem_euclid(15) == 0;
        ticks.push_str(&format!(
            "M{} {}V{}",
            n(x),
            n(if long { 58.0 } else { 62.0 }),
            n(70.0)
        ));
        if long && (LEFT + 8.0..=RIGHT - 8.0).contains(&x) {
            let (word, color) = cardinal_at(mark).map_or_else(
                || (format!("{:03}", mark.rem_euclid(360)), quiet(ink)),
                |word| (word.to_owned(), ink.accent),
            );
            small(svg, ink, x, 90.0, color, Anchor::Middle, &word);
        }
    }
    path(svg, &ticks, ink.accent, 1.5);
}

fn panorama(svg: &mut Svg, ink: &Ink, heading: f32) {
    number(
        svg,
        ink,
        LEFT,
        56.0,
        Slot::new(84.0, 36.0, 14.0),
        Anchor::Start,
        &heading_text(heading),
    );
    let width = steady_width(ink, &heading_text(heading), 36.0);
    label(
        svg,
        ink,
        LEFT + width.min(84.0) + 8.0,
        56.0,
        17.0,
        ink.accent,
        Anchor::Start,
        cardinal(heading),
    );
    let span = RIGHT - LEFT;
    let mut ticks = String::new();
    for mark in (0..=360).step_by(10) {
        #[allow(clippy::cast_precision_loss)] // a bearing
        let x = LEFT + span * mark as f32 / 360.0;
        ticks.push_str(&format!("M{} 66V74", n(x)));
    }
    path(svg, &ticks, ink.faded(ink.accent, 0.7), 1.0);
    for (bearing, word) in [(0, "N"), (90, "E"), (180, "S"), (270, "W"), (360, "N")] {
        #[allow(clippy::cast_precision_loss)] // a bearing
        let x = LEFT + span * bearing as f32 / 360.0;
        let anchor = match bearing {
            0 => Anchor::Start,
            360 => Anchor::End,
            _ => Anchor::Middle,
        };
        small(svg, ink, x, 94.0, quiet(ink), anchor, word);
    }
    let x = LEFT + span * heading.rem_euclid(360.0) / 360.0;
    path(svg, &format!("M{} 62V78", n(x)), ink.value, 2.0);
    triangle(
        svg,
        ink.value,
        [(x - 5.0, 58.0), (x + 5.0, 58.0), (x, 64.0)],
    );
}

fn compass_arc(svg: &mut Svg, ink: &Ink, heading: f32) {
    let (cx, cy, radius) = (W / 2.0, 140.0, 108.0);
    let span = 62.0_f32;
    let point = |bearing: f32, inset: f32| {
        let angle = (bearing - heading).to_radians();
        (
            cx + (radius - inset) * angle.sin(),
            cy - (radius - inset) * angle.cos(),
        )
    };
    let depth = |bearing: f32| 1.0 - 0.7 * ((bearing - heading) / span).powi(2);
    let arc = |from: f32, to: f32, inset: f32| {
        let r = radius - inset;
        let (a, b) = (point(from, inset), point(to, inset));
        format!("M{} {}A{r} {r} 0 0 1 {} {}", n(a.0), n(a.1), n(b.0), n(b.1))
    };
    path(
        svg,
        &arc(heading - span, heading + span, -3.5),
        ink.faded(ink.accent, 0.35),
        1.0,
    );
    let (box_left, box_right, box_top, box_bottom) = (cx - 29.0, cx + 29.0, 69.0, 99.0);
    #[allow(clippy::cast_possible_truncation)] // a bearing
    let first = ((heading - span) / 5.0).floor() as i32 * 5;
    #[allow(clippy::cast_precision_loss)] // a bearing
    for mark in (first..)
        .step_by(5)
        .take_while(|&mark| mark as f32 <= heading + span)
    {
        let bearing = mark as f32;
        let (from, to) = (
            (bearing + 0.7).max(heading - span),
            (bearing + 4.3).min(heading + span),
        );
        if to > from {
            let lit = (from..=to).contains(&heading);
            let color = if lit {
                ink.accent
            } else {
                ink.faded(ink.accent, 0.4 * depth(bearing + 2.5))
            };
            path(svg, &arc(from, to, 5.0), color, 8.0);
        }
        if mark.rem_euclid(30) != 0 || bearing < heading - span {
            continue;
        }
        let fade = depth(bearing);
        let (outer, inner) = (point(bearing, -3.5), point(bearing, 13.0));
        path(
            svg,
            &format!(
                "M{} {}L{} {}",
                n(outer.0),
                n(outer.1),
                n(inner.0),
                n(inner.1)
            ),
            ink.faded(ink.accent, fade),
            1.5,
        );
        let at = point(bearing, 22.0);
        let (word, size, color) = cardinal_at(mark).map_or_else(
            || (format!("{:02}", mark.rem_euclid(360) / 10), 14.0, ink.label),
            |word| (word.to_owned(), 18.0, ink.accent),
        );
        let clear = at.0 + 9.0 < box_left || at.0 - 9.0 > box_right || at.1 + 5.0 < box_top;
        if at.1 < 86.0 && clear {
            steady_label(
                svg,
                ink,
                at.0,
                at.1 + size * 0.36,
                Slot::new(24.0, size, size),
                ink.faded(color, fade),
                Anchor::Middle,
                &word,
            );
        }
    }
    let (top, caret) = (point(heading, -3.5), point(heading, 12.0));
    path(
        svg,
        &format!("M{} {}V{}", n(cx), n(top.1), n(caret.1)),
        ink.value,
        2.0,
    );
    triangle(
        svg,
        ink.value,
        [
            (cx, caret.1),
            (cx - 5.0, caret.1 + 7.0),
            (cx + 5.0, caret.1 + 7.0),
        ],
    );
    let chamfer = 6.0;
    path(
        svg,
        &format!(
            "M{} {}H{}L{} {}V{}L{} {}H{}L{} {}V{}Z",
            n(box_left + chamfer),
            n(box_top),
            n(box_right - chamfer),
            n(box_right),
            n(box_top + chamfer),
            n(box_bottom - chamfer),
            n(box_right - chamfer),
            n(box_bottom),
            n(box_left + chamfer),
            n(box_left),
            n(box_bottom - chamfer),
            n(box_top + chamfer)
        ),
        ink.accent,
        1.5,
    );
    number(
        svg,
        ink,
        cx,
        93.0,
        Slot::new(box_right - box_left - 8.0, 29.0, 12.0),
        Anchor::Middle,
        &heading_text(heading),
    );
}

fn compass_rose(svg: &mut Svg, ink: &Ink, heading: f32) {
    number(
        svg,
        ink,
        LEFT,
        58.0,
        Slot::new(84.0, 36.0, 14.0),
        Anchor::Start,
        &heading_text(heading),
    );
    label(
        svg,
        ink,
        LEFT,
        84.0,
        17.0,
        ink.accent,
        Anchor::Start,
        cardinal(heading),
    );
    let (cx, cy, radius) = (148.0, 63.0, 34.0);
    let point = |bearing: f32, inset: f32| {
        let angle = (bearing - heading).to_radians();
        (
            cx + (radius - inset) * angle.sin(),
            cy - (radius - inset) * angle.cos(),
        )
    };
    let mut d = String::new();
    for mark in (0..360).step_by(10) {
        let length = if mark % 30 == 0 { 6.0 } else { 3.0 };
        #[allow(clippy::cast_precision_loss)] // a bearing
        let (outer, inner) = (point(mark as f32, 0.0), point(mark as f32, length));
        d.push_str(&format!(
            "M{} {}L{} {}",
            n(outer.0),
            n(outer.1),
            n(inner.0),
            n(inner.1)
        ));
    }
    path(svg, &d, ink.accent, 1.5);
    for (bearing, word) in [(0, "N"), (90, "E"), (180, "S"), (270, "W")] {
        #[allow(clippy::cast_precision_loss)] // a bearing
        let at = point(bearing as f32, 13.0);
        let color = if bearing == 0 { ink.accent } else { quiet(ink) };
        label(
            svg,
            ink,
            at.0,
            at.1 + 4.0,
            11.0,
            color,
            Anchor::Middle,
            word,
        );
    }
    triangle(
        svg,
        ink.value,
        [
            (cx - 5.0, cy - radius - 7.0),
            (cx + 5.0, cy - radius - 7.0),
            (cx, cy - radius + 1.0),
        ],
    );
    svg.raw(&format!(
        r#"<path d="M{} {}L{} {}L{} {}L{} {}Z" fill="{}"/>"#,
        n(cx),
        n(cy - 9.0),
        n(cx + 6.0),
        n(cy + 7.0),
        n(cx),
        n(cy + 3.0),
        n(cx - 6.0),
        n(cy + 7.0),
        ink.accent
    ));
}

fn speed_history(
    svg: &mut Svg,
    ink: &Ink,
    value: f32,
    acceleration: Option<f32>,
    samples: &VecDeque<Sample>,
) {
    number(
        svg,
        ink,
        LEFT,
        56.0,
        Slot::new(100.0, 36.0, 14.0),
        Anchor::Start,
        &speed(value),
    );
    small(svg, ink, LEFT, 72.0, quiet(ink), Anchor::Start, "M/S");
    if let Some(rate) = acceleration {
        let text = if rate.abs() < 0.5 {
            "STEADY".to_owned()
        } else {
            format!("{rate:+.0} M/S²")
        };
        small_reading(svg, ink, LEFT, 94.0, ink.accent, Anchor::Start, &text);
    }
    let (left, top, right, bottom) = (112.0, 28.0, RIGHT, 82.0);
    svg.raw(&format!(
        r#"<rect x="{}" y="{}" width="{}" height="{}" fill="none" stroke="{}" stroke-width="1"/>"#,
        n(left),
        n(top),
        n(right - left),
        n(bottom - top),
        ink.faded(ink.accent, 0.35)
    ));
    let speeds: Vec<f32> = samples.iter().map(|sample| sample.speed).collect();
    trace(
        svg,
        ink,
        &speeds,
        SAMPLES,
        (left + 2.0, top + 4.0, right - 2.0, bottom - 4.0),
    );
    small(svg, ink, RIGHT, 94.0, quiet(ink), Anchor::End, "30 S");
}

/// A line through `values`, newest at the right, scaled to the box.
fn trace(
    svg: &mut Svg,
    ink: &Ink,
    values: &[f32],
    capacity: usize,
    (left, top, right, bottom): (f32, f32, f32, f32),
) {
    if values.len() < 2 {
        return;
    }
    let low = values.iter().copied().fold(f32::INFINITY, f32::min);
    let high = values.iter().copied().fold(f32::NEG_INFINITY, f32::max);
    let middle = (low + high) / 2.0;
    let half = ((high - low) / 2.0).max(5.0);
    let (low, high) = (middle - half, middle + half);
    #[allow(clippy::cast_precision_loss)] // under a few hundred samples
    let step = (right - left) / (capacity.max(2) - 1) as f32;
    #[allow(clippy::cast_precision_loss)] // under a few hundred samples
    let start = right - step * (values.len() - 1) as f32;
    let mut d = String::new();
    for (index, value) in values.iter().enumerate() {
        #[allow(clippy::cast_precision_loss)] // under a few hundred samples
        let x = start + step * index as f32;
        let y = bottom - (value - low) / (high - low) * (bottom - top);
        d.push_str(&format!(
            "{}{} {}",
            if index == 0 { "M" } else { "L" },
            n(x),
            n(y.clamp(top, bottom))
        ));
    }
    path(svg, &d, ink.accent, 2.0);
}

fn log_label(at: f32) -> String {
    if at >= 1000.0 {
        format!("{:.0}K", at / 1000.0)
    } else {
        format!("{at:.0}")
    }
}

fn speed_log(svg: &mut Svg, ink: &Ink, value: f32) {
    small(svg, ink, LEFT, 58.0, quiet(ink), Anchor::Start, "M/S");
    number(
        svg,
        ink,
        RIGHT,
        58.0,
        Slot::new(130.0, 36.0, 14.0),
        Anchor::End,
        &speed(value),
    );
    let ratio = value.max(1.0).log10() / 4.0;
    bar(svg, ink, 66.0, 10.0, 0.0, ratio);
    let span = RIGHT - LEFT;
    for (index, at) in [1.0_f32, 10.0, 100.0, 1000.0, 10_000.0]
        .into_iter()
        .enumerate()
    {
        #[allow(clippy::cast_precision_loss)] // five decades
        let x = LEFT + span * index as f32 / 4.0;
        let anchor = match index {
            0 => Anchor::Start,
            4 => Anchor::End,
            _ => Anchor::Middle,
        };
        small(svg, ink, x, 94.0, quiet(ink), anchor, &log_label(at));
    }
}

/// A boxed readout pointing at a scale that moves past it: the build's tape, at dial size.
#[allow(clippy::too_many_arguments)] // a box, its scale and its words
fn pointer_tape(
    svg: &mut Svg,
    ink: &Ink,
    value: f32,
    step: f32,
    name: &str,
    shown: &str,
    (left, right): (f32, f32),
    facing_right: bool,
) {
    let middle = 62.0;
    let per = 32.0 / step;
    let column = if facing_right {
        right + 10.0
    } else {
        left - 10.0
    };
    let mut ticks = String::new();
    let minor = step / 5.0;
    #[allow(clippy::cast_possible_truncation)] // a tick near the reading
    let first = ((value - 40.0 / per) / minor).floor() as i64;
    for index in first..first + 25 {
        #[allow(clippy::cast_precision_loss)] // a tick near the reading
        let at = index as f32 * minor;
        let y = middle - (at - value) * per;
        if !(TOP..=98.0).contains(&y) || (middle - 15.0..=middle + 15.0).contains(&y) {
            continue;
        }
        let long = index.rem_euclid(5) == 0;
        let reach = if long { 8.0 } else { 4.0 };
        let (a, b) = if facing_right {
            (column - reach, column)
        } else {
            (column, column + reach)
        };
        ticks.push_str(&format!("M{} {}H{}", n(a), n(y), n(b)));
    }
    path(svg, &ticks, ink.faded(ink.accent, 0.8), 1.5);
    let (above, below) = tape::neighbours(value, step);
    let (x, anchor) = if facing_right {
        (column - 12.0, Anchor::End)
    } else {
        (column + 12.0, Anchor::Start)
    };
    small(
        svg,
        ink,
        x,
        32.0,
        quiet(ink),
        anchor,
        &tape::scale_text(above, step),
    );
    small(
        svg,
        ink,
        x,
        98.0,
        quiet(ink),
        anchor,
        &tape::scale_text(below, step),
    );
    let (top, bottom) = (middle - 13.0, middle + 13.0);
    let d = if facing_right {
        format!(
            "M{} {}H{}L{} {}L{} {}H{}Z",
            n(left),
            n(top),
            n(right),
            n(right + 8.0),
            n(middle),
            n(right),
            n(bottom),
            n(left)
        )
    } else {
        format!(
            "M{} {}H{}V{}H{}L{} {}Z",
            n(left),
            n(top),
            n(right),
            n(bottom),
            n(left),
            n(left - 8.0),
            n(middle)
        )
    };
    svg.raw(&format!(
        r#"<path d="{d}" fill="{}" stroke="{}" stroke-width="1.6" stroke-linejoin="round"/>"#,
        ink.glass, ink.accent
    ));
    let (name_x, name_anchor, value_x, value_anchor) = if facing_right {
        (left + 4.0, Anchor::Start, right - 3.0, Anchor::End)
    } else {
        (right - 4.0, Anchor::End, left + 3.0, Anchor::Start)
    };
    small(
        svg,
        ink,
        name_x,
        middle + 4.0,
        quiet(ink),
        name_anchor,
        name,
    );
    let room = right - left - word_width(word_face(ink.font), name, SMALL) - 12.0;
    steady_centred(
        svg,
        ink,
        value_x,
        (middle, 8.5),
        Slot::new(room, 24.0, 10.0),
        ink.value,
        value_anchor,
        shown,
    );
}

fn speed_tape(svg: &mut Svg, ink: &Ink, value: f32, acceleration: Option<f32>) {
    pointer_tape(
        svg,
        ink,
        value,
        tape::step_for(value).max(10.0),
        "SPD",
        &speed(value),
        (LEFT, 110.0),
        true,
    );
    small(svg, ink, RIGHT, 40.0, quiet(ink), Anchor::End, "M/S");
    if let Some(rate) = acceleration.filter(|rate| rate.abs() >= 0.5) {
        let x = 132.0;
        let (tip, base) = if rate > 0.0 {
            (26.0, 46.0)
        } else {
            (98.0, 78.0)
        };
        let head = if rate > 0.0 { 5.0 } else { -5.0 };
        path(
            svg,
            &format!(
                "M{x} {}V{}M{} {}L{x} {}L{} {}",
                n(base),
                n(tip),
                n(x - 4.0),
                n(tip + head),
                n(tip),
                n(x + 4.0),
                n(tip + head)
            ),
            ink.accent,
            2.0,
        );
    }
}

fn altitude_step(altitude: f32) -> f32 {
    if altitude.abs() >= 10_000.0 {
        1000.0
    } else {
        tape::step_for(altitude).clamp(100.0, 1000.0)
    }
}

fn altitude_tape(svg: &mut Svg, ink: &Ink, r: &Readings) {
    pointer_tape(
        svg,
        ink,
        r.altitude,
        altitude_step(r.altitude),
        "ALT",
        &metres(r.altitude),
        (LEFT, 110.0),
        true,
    );
    small(svg, ink, RIGHT, 52.0, quiet(ink), Anchor::End, "M MSL");
    steady_label(
        svg,
        ink,
        RIGHT,
        80.0,
        Slot::new(64.0, 15.0, 9.0),
        ink.accent,
        Anchor::End,
        &format!("R-ALT {}", metres(r.radar_altitude)),
    );
}

fn face_to_face(svg: &mut Svg, ink: &Ink, r: &Readings) {
    pointer_tape(
        svg,
        ink,
        r.altitude,
        altitude_step(r.altitude),
        "ALT",
        &metres(r.altitude),
        (LEFT - 4.0, 88.0),
        true,
    );
    pointer_tape(
        svg,
        ink,
        r.vertical_speed,
        10.0,
        "V/S",
        &vertical(r.vertical_speed),
        (122.0, RIGHT + 4.0),
        false,
    );
}

fn stack(
    svg: &mut Svg,
    ink: &Ink,
    (upper, upper_value): (&str, &str),
    (lower, lower_value): (&str, &str),
) {
    let mid = W / 2.0;
    small(svg, ink, mid, 32.0, quiet(ink), Anchor::Middle, upper);
    number(
        svg,
        ink,
        mid,
        55.0,
        Slot::new(130.0, 25.0, 10.0),
        Anchor::Middle,
        upper_value,
    );
    path(
        svg,
        &format!("M{} 61H{}", n(mid - 40.0), n(mid + 40.0)),
        ink.faded(ink.accent, 0.4),
        1.0,
    );
    small(svg, ink, mid, 75.0, quiet(ink), Anchor::Middle, lower);
    number(
        svg,
        ink,
        mid,
        98.0,
        Slot::new(130.0, 25.0, 10.0),
        Anchor::Middle,
        lower_value,
    );
}

fn dual(svg: &mut Svg, ink: &Ink, r: &Readings, radar_first: bool) {
    let msl = ("MSL", metres(r.altitude));
    let radar = ("R-ALT", metres(r.radar_altitude));
    let (first, second) = if radar_first {
        (radar, msl)
    } else {
        (msl, radar)
    };
    small(svg, ink, LEFT, 32.0, quiet(ink), Anchor::Start, first.0);
    small(svg, ink, RIGHT, 32.0, quiet(ink), Anchor::End, second.0);
    number(
        svg,
        ink,
        LEFT,
        64.0,
        Slot::new(110.0, 34.0, 12.0),
        Anchor::Start,
        &first.1,
    );
    steady(
        svg,
        ink,
        RIGHT,
        62.0,
        Slot::new(64.0, 23.0, 10.0),
        ink.accent,
        Anchor::End,
        &second.1,
    );
    path(svg, "M124 26V66", ink.faded(ink.accent, 0.35), 1.0);
    bar(
        svg,
        ink,
        72.0,
        7.0,
        0.0,
        r.radar_altitude.max(1.0).log10() / 4.0,
    );
    small_reading(
        svg,
        ink,
        LEFT,
        95.0,
        quiet(ink),
        Anchor::Start,
        &format!("V/S {}", vertical(r.vertical_speed)),
    );
}

fn unset(svg: &mut Svg, ink: &Ink) {
    let dim = ink.faded(ink.accent, 0.5);
    small(svg, ink, LEFT, 32.0, quiet(ink), Anchor::Start, "MSL");
    small(svg, ink, RIGHT, 32.0, quiet(ink), Anchor::End, "R-ALT");
    big(
        svg,
        ink,
        LEFT,
        58.0,
        Slot::new(110.0, 34.0, 12.0),
        dim,
        Anchor::Start,
        "-----",
    );
    big(
        svg,
        ink,
        RIGHT,
        58.0,
        Slot::new(64.0, 23.0, 10.0),
        dim,
        Anchor::End,
        "--",
    );
    fitted(
        svg,
        ink,
        LEFT,
        92.0,
        Slot::new(RIGHT - LEFT, 16.0, 10.0),
        dim,
        Anchor::Start,
        "NOT NEAR A PLANET",
    );
}

fn profile(svg: &mut Svg, ink: &Ink, r: &Readings, samples: &VecDeque<Sample>) {
    small(svg, ink, LEFT, 34.0, quiet(ink), Anchor::Start, "R-ALT");
    number(
        svg,
        ink,
        LEFT,
        60.0,
        Slot::new(66.0, 25.0, 12.0),
        Anchor::Start,
        &metres(r.radar_altitude),
    );
    small_reading(
        svg,
        ink,
        LEFT,
        77.0,
        ink.accent,
        Anchor::Start,
        &format!("{} M/S", vertical(r.vertical_speed)),
    );
    match ground_in(r) {
        Some(seconds) => {
            let theme = Theme::current();
            let color = if seconds < 5.0 {
                theme.get(Role::Danger)
            } else if seconds < 15.0 {
                theme.get(Role::Caution)
            } else {
                ink.label
            };
            small_reading(
                svg,
                ink,
                LEFT,
                94.0,
                color,
                Anchor::Start,
                &format!("GND IN {seconds:.0} S"),
            );
        }
        None => small_reading(
            svg,
            ink,
            LEFT,
            94.0,
            quiet(ink),
            Anchor::Start,
            &format!("MSL {}", metres(r.altitude)),
        ),
    }
    clearance(svg, ink, r, samples, (80.0, 28.0, RIGHT, 84.0));
    small(svg, ink, 80.0, 96.0, quiet(ink), Anchor::Start, "−30 S");
    small(svg, ink, RIGHT, 96.0, ink.value, Anchor::End, "NOW");
}

/// Seconds until the ground at the present sink rate, while descending.
fn ground_in(r: &Readings) -> Option<f32> {
    let seconds = r.radar_altitude / -r.vertical_speed;
    (r.vertical_speed < DESCENDING && seconds < 100.0).then_some(seconds.max(0.0))
}

/// The ship's height and the ground under it over the samples, ending at the gap between them now.
fn clearance(
    svg: &mut Svg,
    ink: &Ink,
    r: &Readings,
    samples: &VecDeque<Sample>,
    (left, top, right, bottom): (f32, f32, f32, f32),
) {
    svg.raw(&format!(
        r#"<rect x="{}" y="{}" width="{}" height="{}" fill="none" stroke="{}" stroke-width="1"/>"#,
        n(left),
        n(top),
        n(right - left),
        n(bottom - top),
        ink.faded(ink.accent, 0.35)
    ));
    let now = Sample {
        speed: r.speed,
        altitude: Some(r.altitude),
        ground: Some(r.altitude - r.radar_altitude),
    };
    let points: Vec<(usize, f32, f32)> = samples
        .iter()
        .chain(std::iter::once(&now))
        .enumerate()
        .filter_map(|(index, sample)| Some((index, sample.altitude?, sample.ground?)))
        .collect();
    let high = points.iter().map(|p| p.1).fold(f32::NEG_INFINITY, f32::max);
    let low = points.iter().map(|p| p.2).fold(f32::INFINITY, f32::min);
    let pad = ((high - low) * 0.12).max(4.0);
    let (high, low) = (high + pad, (low - pad).min(high + pad - 20.0));
    let y_of = |height: f32| top + (high - height) / (high - low) * (bottom - top);
    let edge = right - 6.0;
    let total = samples.len() + 1;
    #[allow(clippy::cast_precision_loss)] // under a few hundred samples
    let step = (edge - left) / SAMPLES as f32;
    #[allow(clippy::cast_precision_loss)] // under a few hundred samples
    let x_of = |index: usize| edge - step * (total - 1 - index) as f32;
    let line = |height: fn(&(usize, f32, f32)) -> f32| {
        let mut d = String::new();
        let mut last = None;
        for point in &points {
            let verb = if last.is_some_and(|at| at + 1 == point.0) {
                'L'
            } else {
                'M'
            };
            d.push_str(&format!(
                "{verb}{} {}",
                n(x_of(point.0)),
                n(y_of(height(point)))
            ));
            last = Some(point.0);
        }
        d
    };
    let ground = line(|point| point.2);
    svg.define(&format!(
        r#"<pattern id="fd-hatch" width="7" height="7" patternUnits="userSpaceOnUse" patternTransform="rotate(45)"><rect width="3" height="7" fill="{}"/></pattern>"#,
        ink.faded(ink.accent, 0.45)
    ));
    if let (Some(first), Some(last)) = (points.first(), points.last()) {
        svg.raw(&format!(
            r#"<path d="{ground}L{} {}L{} {}Z" fill="url(#fd-hatch)"/>"#,
            n(x_of(last.0)),
            n(bottom),
            n(x_of(first.0)),
            n(bottom)
        ));
    }
    path(svg, &ground, ink.accent, 2.0);
    path(svg, &line(|point| point.1), ink.faded(ink.value, 0.85), 1.5);
    let (ship, floor) = (y_of(r.altitude), y_of(r.altitude - r.radar_altitude));
    path(
        svg,
        &format!(
            "M{} {}H{}M{} {}V{}M{} {}H{}",
            n(edge - 3.0),
            n(ship),
            n(right),
            n(right - 1.5),
            n(ship),
            n(floor),
            n(edge - 3.0),
            n(floor),
            n(right)
        ),
        ink.value,
        1.5,
    );
    triangle(
        svg,
        ink.value,
        [
            (edge - 8.0, ship - 4.5),
            (edge, ship),
            (edge - 8.0, ship + 4.5),
        ],
    );
}

fn band(value: f32) -> &'static str {
    if value < VACUUM {
        "VACUUM"
    } else if value < 0.3 {
        "THIN"
    } else if value < 0.9 {
        "MID"
    } else {
        "DENSE"
    }
}

fn density(svg: &mut Svg, ink: &Ink, value: f32, reference: f32) {
    let vacuum = value < VACUUM;
    let text = format!("{:.2}", value.max(0.0));
    let color = if vacuum {
        ink.faded(ink.value, 0.4)
    } else {
        ink.value
    };
    steady(
        svg,
        ink,
        LEFT,
        56.0,
        Slot::new(84.0, 36.0, 14.0),
        color,
        Anchor::Start,
        &text,
    );
    let width = steady_width(ink, &text, 36.0).min(84.0);
    small(
        svg,
        ink,
        LEFT + width + 6.0,
        56.0,
        quiet(ink),
        Anchor::Start,
        "KG/M3",
    );
    let word_color = if vacuum {
        ink.faded(ink.accent, 0.6)
    } else {
        ink.accent
    };
    label(
        svg,
        ink,
        RIGHT,
        56.0,
        18.0,
        word_color,
        Anchor::End,
        band(value),
    );
    let most = reference * 1.25;
    bar(
        svg,
        ink,
        66.0,
        11.0,
        0.0,
        if vacuum { 0.0 } else { value / most },
    );
    if !vacuum {
        let x = LEFT + (RIGHT - LEFT) * (reference / most);
        path(svg, &format!("M{} 62V81", n(x)), ink.value, 2.0);
        let reference = format!("REF {reference:.2}");
        small(
            svg,
            ink,
            x,
            95.0,
            quiet(ink),
            Anchor::Middle,
            reference.trim_end_matches('0'),
        );
    }
}

fn g_ratio(g: f32) -> f32 {
    ((g - G_MIN) / (G_MAX - G_MIN)).clamp(0.0, 1.0)
}

fn g_bar(svg: &mut Svg, ink: &Ink, current: f32, peak: f32, dial: &FlightDialStyle) {
    let theme = Theme::current();
    small_reading(
        svg,
        ink,
        RIGHT,
        34.0,
        quiet(ink),
        Anchor::End,
        &format!("PEAK {peak:.1}"),
    );
    let text = format!("{current:.1}");
    number(
        svg,
        ink,
        W / 2.0,
        66.0,
        Slot::new(96.0, 38.0, 14.0),
        Anchor::Middle,
        &text,
    );
    let width = steady_width(ink, &text, 38.0).min(96.0);
    small(
        svg,
        ink,
        W / 2.0 + width / 2.0 + 3.0,
        66.0,
        ink.accent,
        Anchor::Start,
        "G",
    );
    let (top, height, span) = (74.0, 7.0, RIGHT - LEFT);
    let mut zone = |from: f32, to: f32, color: Rgb| {
        let (a, b) = (g_ratio(from), g_ratio(to));
        svg.rect(
            LEFT + span * a,
            top,
            span * (b - a),
            height,
            0.0,
            &color.to_string(),
            1.0,
        );
    };
    zone(G_MIN, dial.g_caution(), ink.faded(ink.accent, 0.3));
    zone(
        dial.g_caution(),
        dial.g_danger(),
        ink.faded(palette::WARN, 0.6),
    );
    zone(
        dial.g_danger(),
        G_MAX,
        ink.faded(theme.get(Role::Danger), 0.8),
    );
    let zero = LEFT + span * g_ratio(0.0);
    path(
        svg,
        &format!("M{} {}V{}", n(zero), n(top - 3.0), n(top + height + 3.0)),
        ink.value,
        1.5,
    );
    let x = LEFT + span * g_ratio(current);
    triangle(
        svg,
        ink.value,
        [
            (x - 5.0, top + height + 8.0),
            (x + 5.0, top + height + 8.0),
            (x, top + height + 2.0),
        ],
    );
    small(svg, ink, LEFT, 97.0, quiet(ink), Anchor::Start, "-3");
    small(svg, ink, zero, 97.0, quiet(ink), Anchor::Middle, "0");
    small(svg, ink, RIGHT, 97.0, quiet(ink), Anchor::End, "+12");
}

fn g_arc(svg: &mut Svg, ink: &Ink, current: f32, peak: f32, dial: &FlightDialStyle) {
    let theme = Theme::current();
    small_reading(
        svg,
        ink,
        RIGHT,
        34.0,
        quiet(ink),
        Anchor::End,
        &format!("PEAK {peak:.1}"),
    );
    let (cx, cy, inner, outer) = (W / 2.0, 98.0, 44.0, 60.0);
    #[allow(clippy::cast_possible_truncation)] // fifteen cells
    let cells = (G_MAX - G_MIN) as usize;
    #[allow(clippy::cast_precision_loss)] // fifteen cells
    let per = 180.0 / cells as f32;
    for cell in 0..cells {
        #[allow(clippy::cast_precision_loss)] // fifteen cells
        let g = G_MIN + cell as f32 + 0.5;
        #[allow(clippy::cast_precision_loss)] // fifteen cells
        let (a, b) = (
            (180.0 + per * cell as f32 + 1.2).to_radians(),
            (180.0 + per * (cell + 1) as f32 - 1.2).to_radians(),
        );
        let hue = if g >= dial.g_danger() {
            theme.get(Role::Danger)
        } else if g >= dial.g_caution() {
            palette::WARN
        } else {
            ink.accent
        };
        let lit = g <= current;
        let held = !lit && (g - peak).abs() < 0.5;
        let color = if held {
            hue.mix(Rgb(255, 255, 255), 0.5)
        } else if lit {
            hue
        } else {
            ink.faded(hue, 0.3)
        };
        svg.raw(&format!(
            r#"<path d="M{} {}A{outer} {outer} 0 0 1 {} {}L{} {}A{inner} {inner} 0 0 0 {} {}Z" fill="{color}"/>"#,
            n(cx + outer * a.cos()),
            n(cy + outer * a.sin()),
            n(cx + outer * b.cos()),
            n(cy + outer * b.sin()),
            n(cx + inner * b.cos()),
            n(cy + inner * b.sin()),
            n(cx + inner * a.cos()),
            n(cy + inner * a.sin()),
        ));
    }
    let text = format!("{current:.1}");
    number(
        svg,
        ink,
        cx,
        93.0,
        Slot::new(64.0, 27.0, 12.0),
        Anchor::Middle,
        &text,
    );
    let width = steady_width(ink, &text, 27.0).min(64.0);
    small(
        svg,
        ink,
        cx + width / 2.0 + 2.0,
        92.0,
        ink.accent,
        Anchor::Start,
        "G",
    );
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn sense() -> Sense {
        Sense {
            tick: 5,
            has_g: true,
            deployed: None,
            ..Sense::default()
        }
    }

    fn turn(dial: &mut FlightDial, gesture: Gesture) -> Effect {
        apply(dial, gesture, &json!({}), sense(), None, false, false)
    }

    #[test]
    fn a_view_reads_tab_and_letter() {
        let view = |tab, style| Some(View { tab, style });
        assert_eq!(parse_view("alt:e"), view(Tab::Alt, Some(4)));
        assert_eq!(parse_view("alt:a"), view(Tab::Alt, Some(0)));
        assert_eq!(parse_view("hdg"), view(Tab::Hdg, None));
    }

    #[test]
    fn an_unknown_tab_or_empty_is_no_view() {
        assert_eq!(parse_view("xyz"), None);
        assert_eq!(parse_view(""), None);
        assert_eq!(FlightDialStyle::from_settings(&json!({})).views, [None; 3]);
    }

    #[test]
    fn a_vs_setting_opens_the_altitude_and_vs_tapes() {
        let tapes = Some(View {
            tab: Tab::Alt,
            style: Some(ALT_TAPES),
        });
        assert_eq!(parse_view("vs"), tapes);
        assert_eq!(parse_view("vs:b"), tapes);
        let start = FlightDialStyle::from_settings(&json!({ "fd_start": "vs" }));
        assert_eq!(start.start, Tab::Alt);
        assert_eq!(start.styles[Tab::Alt.index()], ALT_TAPES);
        let own = FlightDialStyle::from_settings(&json!({ "fd_start": "vs", "fd_alt": "c" }));
        assert_eq!(own.styles[Tab::Alt.index()], 2);
    }

    #[test]
    fn a_reading_keeps_its_size_and_place_as_its_digits_change() {
        let ink = Ink::new(&super::super::navigation::look_of(&json!({})), true);
        let drawn = |text: &str| {
            let mut svg = Svg::new();
            number(
                &mut svg,
                &ink,
                W / 2.0,
                50.0,
                Slot::new(40.0, 30.0, 10.0),
                Anchor::Middle,
                text,
            );
            let out = svg.finish().as_str().to_owned();
            out.split("<tspan")
                .map(|glyph| {
                    let digit = (0..=9).any(|digit| glyph.contains(&format!(">{digit}<")));
                    if digit { "#" } else { glyph }.to_owned()
                })
                .collect::<Vec<_>>()
        };
        assert_eq!(drawn("1,111"), drawn("8,808"));
        assert_eq!(drawn("+1.1"), drawn("+9.0"));
    }

    #[test]
    fn a_letter_past_the_last_style_is_clamped() {
        let last = Tab::G.styles() - 1;
        assert_eq!(
            parse_view("g:z"),
            Some(View {
                tab: Tab::G,
                style: Some(last)
            })
        );
    }

    #[test]
    fn the_style_reads_its_three_views() {
        let style = FlightDialStyle::from_settings(&json!({
            "fd_view_low": "alt:b",
            "fd_view_atmo": "atm",
            "fd_view_space": "spd:c",
        }));
        let at = |mode: SubMode| style.views[mode.index()];
        assert_eq!(
            at(SubMode::LowAlt),
            Some(View {
                tab: Tab::Alt,
                style: Some(1)
            })
        );
        assert_eq!(
            at(SubMode::Atmo),
            Some(View {
                tab: Tab::Atm,
                style: None
            })
        );
        assert_eq!(
            at(SubMode::Space),
            Some(View {
                tab: Tab::Spd,
                style: Some(2)
            })
        );
    }

    #[test]
    fn a_turn_steps_the_tabs_and_wraps() {
        let mut dial = FlightDial::default();
        assert_eq!(turn(&mut dial, Gesture::Rotate(1)), Effect::Moved);
        assert_eq!(dial.tab, Some(Tab::Hdg));
        turn(&mut dial, Gesture::Rotate(-2));
        assert_eq!(dial.tab, Some(Tab::G));
        let mut without_g = FlightDial::default();
        apply(
            &mut without_g,
            Gesture::Rotate(-1),
            &json!({}),
            Sense::default(),
            None,
            false,
            false,
        );
        assert_eq!(without_g.tab, Some(Tab::Atm));
    }

    #[test]
    fn a_push_cycles_the_tabs_style_and_a_long_push_goes_back_to_all() {
        let mut dial = FlightDial::default();
        turn(&mut dial, Gesture::Rotate(1));
        let style = FlightDialStyle::from_settings(&json!({}));
        for expected in [1, 2, 3, 0] {
            turn(&mut dial, Gesture::Release);
            assert_eq!(showing(&style, dial, &sense()), (Tab::Hdg, expected));
        }
        turn(&mut dial, Gesture::Hold);
        assert_eq!(dial.tab, Some(Tab::All));
        assert_eq!(
            turn(&mut dial, Gesture::Release),
            Effect::Ignored(Ignored::NoMovement)
        );
    }

    #[test]
    fn a_tap_on_a_tab_jumps_to_it() {
        let mut dial = FlightDial::default();
        let (_, left, right) = strip(&tabs(true))[3];
        #[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)] // inside the strip
        let x = ((left + right) / 2.0) as u32;
        apply(
            &mut dial,
            Gesture::Tap,
            &json!({}),
            sense(),
            Some([x, 10]),
            false,
            false,
        );
        assert_eq!(dial.tab, Some(Tab::Alt));
    }

    #[test]
    fn the_default_style_per_tab_is_a_setting() {
        let style = FlightDialStyle::from_settings(
            &json!({ "fd_hdg": "c", "fd_g": "z", "fd_start": "spd" }),
        );
        assert_eq!(style.styles[Tab::Hdg.index()], 2);
        assert_eq!(style.styles[Tab::G.index()], 1);
        assert_eq!(style.start, Tab::Spd);
    }

    #[test]
    fn numbers_follow_the_dial_rules() {
        assert_eq!(heading_text(359.7), "000");
        assert_eq!(speed(1215.4), "1215");
        assert_eq!(speed(12_345.0), "12.3K");
        assert_eq!(metres(1769.0), "1,769");
        assert_eq!(metres(12_480.0), "12.48 KM");
        assert_eq!(metres(f32::INFINITY), "-----");
        assert_eq!(vertical(0.08), "0.0");
        assert_eq!(vertical(12.44), "+12.4");
        assert_eq!(band(0.004), "VACUUM");
        assert_eq!(band(1.06), "DENSE");
    }

    #[test]
    fn deploying_the_gear_brings_up_alt_until_the_next_gesture() {
        use sc_telemetry_proto::v1::{VehicleFlightState, VehicleFrame, VehicleState};
        let frame = |gear: VehicleComponentDeploymentState| {
            let mut frame = crate::demo::frame_at(3.0);
            frame.vehicle = Some(VehicleFrame {
                state: Some(VehicleState {
                    flight: Some(sc_telemetry_proto::v1::VehicleFlight {
                        state: Some(VehicleFlightState {
                            gear: Some(gear as i32),
                            ..VehicleFlightState::default()
                        }),
                        ..frame
                            .vehicle
                            .as_ref()
                            .and_then(|vehicle| vehicle.state.as_ref())
                            .and_then(|state| state.flight)
                            .unwrap_or_default()
                    }),
                    ..VehicleState::default()
                }),
            });
            frame
        };
        let style = FlightDialStyle::from_settings(&json!({}));
        let start = Instant::now();
        let mut watch = Watch::default();
        let dial = FlightDial::default();
        watch.observe(
            Some(&frame(VehicleComponentDeploymentState::Retracted)),
            start,
            1,
            TerrainConfig::default(),
        );
        assert_eq!(showing(&style, dial, &watch.sense(1)).0, Tab::All);
        watch.observe(
            Some(&frame(VehicleComponentDeploymentState::Deploying)),
            start,
            2,
            TerrainConfig::default(),
        );
        assert_eq!(showing(&style, dial, &watch.sense(2)).0, Tab::Alt);
        let mut dial = dial;
        let sense = Watch::sense(&watch, 3);
        apply(
            &mut dial,
            Gesture::Rotate(-1),
            &json!({}),
            sense,
            None,
            false,
            false,
        );
        assert_eq!(showing(&style, dial, &watch.sense(3)).0, Tab::Spd);
        let off = FlightDialStyle::from_settings(&json!({ "fd_auto": false }));
        assert_eq!(
            showing(&off, FlightDial::default(), &watch.sense(3)).0,
            Tab::All
        );
    }

    fn at(tick: u64, entered: [Option<u64>; 3], deployed: Option<u64>) -> Sense {
        Sense {
            tick,
            has_g: true,
            deployed,
            entered,
            ..Sense::default()
        }
    }

    fn act(dial: &mut FlightDial, gesture: Gesture, settings: &Json, sense: Sense) -> Effect {
        apply(dial, gesture, settings, sense, None, false, false)
    }

    fn shows(settings: &Json, dial: FlightDial, sense: Sense) -> (Tab, u8) {
        showing(&FlightDialStyle::from_settings(settings), dial, &sense)
    }

    #[test]
    fn entering_a_sub_mode_shows_its_view() {
        let settings = json!({ "fd_view_atmo": "hdg:c", "fd_view_space": "spd", "fd_spd": "b" });
        let mut dial = FlightDial::default();
        assert_eq!(
            shows(&settings, dial, at(4, [None, Some(3), None], None)),
            (Tab::Hdg, 2)
        );
        act(
            &mut dial,
            Gesture::Rotate(1),
            &settings,
            at(5, [None, Some(3), None], None),
        );
        assert_eq!(dial.tab, Some(Tab::Spd));
        assert_eq!(
            shows(&settings, dial, at(7, [None, Some(3), Some(6)], None)),
            (Tab::Spd, 1)
        );
    }

    #[test]
    fn a_later_gesture_wins_until_the_next_entry() {
        let settings = json!({ "fd_view_atmo": "hdg" });
        let mut dial = FlightDial::default();
        act(
            &mut dial,
            Gesture::Rotate(1),
            &settings,
            at(5, [None, Some(3), None], None),
        );
        assert_eq!(
            shows(&settings, dial, at(6, [None, Some(3), None], None)),
            (Tab::Spd, 0)
        );
        assert_eq!(
            shows(&settings, dial, at(7, [Some(7), Some(3), None], None)),
            (Tab::Spd, 0)
        );
        assert_eq!(
            shows(&settings, dial, at(9, [Some(7), Some(8), None], None)),
            (Tab::Hdg, 0)
        );
    }

    #[test]
    fn a_later_gear_deployment_wins_over_the_view() {
        let settings = json!({ "fd_view_space": "spd" });
        let dial = FlightDial::default();
        let entered = [None, None, Some(3)];
        assert_eq!(
            shows(&settings, dial, at(6, entered, Some(5))),
            (Tab::Alt, 0)
        );
        assert_eq!(
            shows(&settings, dial, at(6, entered, Some(2))),
            (Tab::Spd, 0)
        );
        // On the same pass the gear wins.
        assert_eq!(
            shows(&settings, dial, at(6, entered, Some(3))),
            (Tab::Alt, 0)
        );
        let off = json!({ "fd_view_space": "spd", "fd_auto": false });
        assert_eq!(shows(&off, dial, at(6, entered, Some(5))), (Tab::Spd, 0));
    }

    #[test]
    fn a_sub_mode_without_a_view_keeps_the_last_view() {
        let settings = json!({ "fd_view_atmo": "hdg:b" });
        let dial = FlightDial::default();
        assert_eq!(
            shows(&settings, dial, at(6, [None, Some(2), Some(5)], None)),
            (Tab::Hdg, 1)
        );
    }

    #[test]
    fn a_new_dial_shows_the_more_recent_of_view_and_gear() {
        let settings = json!({ "fd_view_low": "spd" });
        let dial = FlightDial::default();
        assert_eq!(
            shows(&settings, dial, at(5, [Some(4), None, None], Some(2))),
            (Tab::Spd, 0)
        );
        assert_eq!(
            shows(&settings, dial, at(5, [Some(2), None, None], Some(4))),
            (Tab::Alt, 0)
        );
    }

    #[test]
    fn one_push_on_an_adopted_view_cycles_from_its_style() {
        let settings = json!({ "fd_view_low": "alt:b" });
        let entered = [Some(1), None, None];
        let mut dial = FlightDial::default();
        assert_eq!(shows(&settings, dial, at(2, entered, None)), (Tab::Alt, 1));
        assert_eq!(
            act(&mut dial, Gesture::Press, &settings, at(3, entered, None)),
            Effect::Ignored(Ignored::NoMovement)
        );
        assert_eq!(shows(&settings, dial, at(3, entered, None)), (Tab::Alt, 1));
        assert_eq!(
            act(&mut dial, Gesture::Release, &settings, at(4, entered, None)),
            Effect::Moved
        );
        assert_eq!(shows(&settings, dial, at(5, entered, None)), (Tab::Alt, 2));
    }

    #[test]
    fn the_override_survives_an_entry_without_a_view_and_ends_at_one_with_a_view() {
        let settings = json!({ "fd_view_low": "alt:b", "fd_alt": "d" });
        let mut dial = FlightDial::default();
        act(
            &mut dial,
            Gesture::Press,
            &settings,
            at(3, [Some(1), None, None], None),
        );
        assert_eq!(dial.adopted, Some((Tab::Alt, 1)));
        let atmo = [Some(1), Some(4), None];
        assert_eq!(shows(&settings, dial, at(4, atmo, None)), (Tab::Alt, 1));
        assert_eq!(shows(&settings, dial, at(5, atmo, Some(5))), (Tab::Alt, 1));
        let again = [Some(6), Some(4), None];
        assert_eq!(shows(&settings, dial, at(6, again, Some(5))), (Tab::Alt, 1));
        assert_eq!(shows(&settings, dial, at(7, again, Some(7))), (Tab::Alt, 3));
        act(&mut dial, Gesture::Press, &settings, at(8, again, Some(7)));
        assert_eq!(shows(&settings, dial, at(9, again, Some(7))), (Tab::Alt, 3));
    }

    #[test]
    fn an_entry_on_pass_zero_shows_its_view_on_a_new_dial() {
        let settings = json!({ "fd_view_space": "g" });
        let dial = FlightDial::default();
        let entered = [None, None, Some(0)];
        assert_eq!(shows(&settings, dial, at(0, entered, None)), (Tab::G, 0));
        let without_g = Sense {
            has_g: false,
            ..at(0, entered, None)
        };
        assert_eq!(shows(&settings, dial, without_g), (Tab::All, 0));
    }

    #[test]
    fn a_newer_view_is_not_radar_first() {
        let style = FlightDialStyle::from_settings(&json!({ "fd_view_atmo": "alt:a" }));
        let dial = FlightDial::default();
        let gear_only = at(3, [Some(1), None, None], Some(2));
        assert!(radar_first(&style, dial, &gear_only, false));
        let view_later = at(5, [Some(1), Some(4), None], Some(2));
        assert_eq!(showing(&style, dial, &view_later), (Tab::Alt, 0));
        assert!(!radar_first(&style, dial, &view_later, false));
        assert!(radar_first(&style, dial, &view_later, true));
    }

    #[test]
    fn a_dial_with_no_views_ignores_entries() {
        let settings = json!({ "fd_alt": "c" });
        let entered = [Some(1), None, None];
        let mut dial = FlightDial::default();
        assert_eq!(
            shows(&settings, dial, at(3, entered, Some(2))),
            (Tab::Alt, 2)
        );
        act(
            &mut dial,
            Gesture::Rotate(1),
            &settings,
            at(4, entered, Some(2)),
        );
        assert_eq!(
            shows(&settings, dial, at(4, entered, Some(2))),
            (Tab::Atm, 0)
        );
        act(
            &mut dial,
            Gesture::Release,
            &settings,
            at(5, entered, Some(2)),
        );
        assert_eq!(
            shows(&settings, dial, at(5, entered, Some(2))),
            (Tab::Atm, 1)
        );
        let later = [Some(1), Some(6), None];
        assert_eq!(shows(&settings, dial, at(7, later, Some(2))), (Tab::Atm, 1));
        assert_eq!(shows(&settings, dial, at(8, later, Some(8))), (Tab::Alt, 2));
        assert_eq!(dial.adopted, None);
    }

    fn flight_frame(altitude: Option<f32>, radar: f32) -> TelemetryStreamResponse {
        let mut frame = crate::demo::frame_at(3.0);
        let instruments = frame
            .vehicle
            .as_mut()
            .and_then(|vehicle| vehicle.state.as_mut())
            .and_then(|state| state.flight.as_mut())
            .and_then(|flight| flight.instruments.as_mut())
            .expect("the demo frame has flight instruments");
        instruments.altitude = altitude;
        instruments.radar_altitude = radar;
        frame
    }

    fn observe_at(watch: &mut Watch, altitude: Option<f32>, radar: f32, tick: u64) {
        watch.observe(
            Some(&flight_frame(altitude, radar)),
            Instant::now(),
            tick,
            TerrainConfig::default(),
        );
    }

    fn observe_gap(watch: &mut Watch, tick: u64) {
        let mut frame = crate::demo::frame_at(3.0);
        frame.vehicle = None;
        watch.observe(Some(&frame), Instant::now(), tick, TerrainConfig::default());
    }

    #[test]
    fn an_unset_altitude_is_space() {
        let mut watch = Watch::default();
        observe_at(&mut watch, None, 0.0, 1);
        assert_eq!(watch.sense(1).sub_mode, Some(SubMode::Space));
    }

    #[test]
    fn below_a_thousand_metres_is_low_alt() {
        let mut watch = Watch::default();
        observe_at(&mut watch, Some(900.0), 900.0, 1);
        assert_eq!(watch.sense(1).sub_mode, Some(SubMode::LowAlt));
    }

    #[test]
    fn low_alt_holds_until_above_twelve_hundred() {
        let mut watch = Watch::default();
        for (radar, expected) in [
            (900.0, SubMode::LowAlt),
            (1100.0, SubMode::LowAlt),
            (1250.0, SubMode::Atmo),
            (1100.0, SubMode::Atmo),
        ] {
            observe_at(&mut watch, Some(radar), radar, 1);
            assert_eq!(watch.sense(1).sub_mode, Some(expected), "at {radar}");
        }
    }

    #[test]
    fn no_flight_data_has_no_sub_mode_and_clears_the_band() {
        let mut watch = Watch::default();
        observe_at(&mut watch, Some(900.0), 900.0, 1);
        assert_eq!(watch.sense(1).sub_mode, Some(SubMode::LowAlt));
        observe_gap(&mut watch, 2);
        assert_eq!(watch.sense(2).sub_mode, None);
        observe_at(&mut watch, Some(1100.0), 1100.0, 3);
        assert_eq!(watch.sense(3).sub_mode, Some(SubMode::Atmo));
    }

    #[test]
    fn a_gap_then_the_same_sub_mode_is_not_an_entry() {
        let mut watch = Watch::default();
        observe_at(&mut watch, Some(5000.0), 5000.0, 1);
        observe_gap(&mut watch, 2);
        observe_at(&mut watch, Some(5000.0), 5000.0, 3);
        assert_eq!(watch.sense(3).entered[SubMode::Atmo.index()], Some(1));
    }

    #[test]
    fn each_entry_records_its_pass() {
        let mut watch = Watch::default();
        observe_at(&mut watch, Some(5000.0), 5000.0, 1);
        observe_at(&mut watch, None, 0.0, 5);
        observe_at(&mut watch, Some(5000.0), 5000.0, 9);
        let sense = watch.sense(9);
        assert_eq!(sense.entered[SubMode::Atmo.index()], Some(9));
        assert_eq!(sense.entered[SubMode::Space.index()], Some(5));
    }

    #[test]
    fn an_entry_on_pass_zero_is_recorded() {
        let mut watch = Watch::default();
        observe_at(&mut watch, Some(5000.0), 5000.0, 0);
        assert_eq!(watch.sense(0).entered[SubMode::Atmo.index()], Some(0));
    }

    #[test]
    fn every_tab_and_style_draws_its_own_picture_and_staleness_shows() {
        use crate::tick::FlashPhase;
        let mut frame = crate::demo::frame_at(3.0);
        if let Some(instruments) = frame
            .vehicle
            .as_mut()
            .and_then(|vehicle| vehicle.state.as_mut())
            .and_then(|state| state.flight.as_mut())
            .and_then(|flight| flight.instruments.as_mut())
        {
            instruments.altitude = Some(1769.0);
            instruments.g_meter = Some(sc_telemetry_proto::v1::Gauge {
                current: 2.0,
                max: 4.0,
            });
        }
        let key = KeyInstance::new(crate::keys::ENCODER_INSTRUMENTS, "DEVICE0", json!({}));
        let mut watch = Watch::default();
        watch.observe(Some(&frame), Instant::now(), 0, TerrainConfig::default());
        let ctx = |stale| RenderContext {
            frame: Some(&frame),
            phase: FlashPhase::at(0),
            stale,
            live: true,
            dead: false,
            tick: 0,
            must_draw: false,
        };
        let mut seen = std::collections::HashSet::new();
        for (step, tab) in Tab::ALL.into_iter().enumerate() {
            for pushes in 0..tab.styles() {
                let mut dial = FlightDial::default();
                let sense = Sense {
                    tick: 1,
                    has_g: true,
                    deployed: None,
                    ..Sense::default()
                };
                let ticks = i32::try_from(step).expect("a few tabs");
                apply(
                    &mut dial,
                    Gesture::Rotate(ticks),
                    &json!({}),
                    sense,
                    None,
                    false,
                    false,
                );
                for _ in 0..pushes {
                    apply(
                        &mut dial,
                        Gesture::Release,
                        &json!({}),
                        sense,
                        None,
                        false,
                        false,
                    );
                }
                let digest = render("c", &key, &ctx(false), dial, &watch, None, |_| false)
                    .expect("draws")
                    .digest;
                assert!(
                    seen.insert(digest),
                    "{tab:?} style {pushes} repeats another"
                );
            }
        }
        let live = render(
            "c",
            &key,
            &ctx(false),
            FlightDial::default(),
            &watch,
            None,
            |_| false,
        );
        let stale = render(
            "c",
            &key,
            &ctx(true),
            FlightDial::default(),
            &watch,
            None,
            |_| false,
        );
        assert_ne!(live.expect("draws").digest, stale.expect("draws").digest);
    }

    fn level_at(
        radar: f32,
        vertical: f32,
        landed: bool,
        config: TerrainConfig,
    ) -> Option<TerrainLevel> {
        terrain_level(Some(SubMode::LowAlt), radar, vertical, landed, config)
    }

    fn when(when: TerrainWhen) -> TerrainConfig {
        TerrainConfig {
            when,
            ..TerrainConfig::default()
        }
    }

    #[test]
    fn terrain_levels_follow_the_thresholds() {
        let config = TerrainConfig::default();
        assert_eq!(
            level_at(799.0, -5.0, false, config),
            Some(TerrainLevel::Caution)
        );
        assert_eq!(
            level_at(499.0, -5.0, false, config),
            Some(TerrainLevel::Warning)
        );
        assert_eq!(
            level_at(99.0, -5.0, false, config),
            Some(TerrainLevel::Critical)
        );
        assert_eq!(level_at(800.0, -5.0, false, config), None);
    }

    #[test]
    fn terrain_shows_only_in_low_alt() {
        let config = when(TerrainWhen::Always);
        for mode in [Some(SubMode::Atmo), Some(SubMode::Space), None] {
            assert_eq!(
                terrain_level(mode, 300.0, -5.0, false, config),
                None,
                "{mode:?}"
            );
        }
    }

    #[test]
    fn descending_mode_hides_when_climbing_or_landed() {
        let config = when(TerrainWhen::Descending);
        assert_eq!(level_at(300.0, 2.0, false, config), None);
        assert_eq!(level_at(300.0, -0.5, false, config), None);
        assert_eq!(level_at(300.0, -5.0, true, config), None);
        assert_eq!(
            level_at(300.0, -0.6, false, config),
            Some(TerrainLevel::Warning)
        );
    }

    #[test]
    fn not_landed_mode_shows_when_climbing_but_not_when_landed() {
        let config = when(TerrainWhen::NotLanded);
        assert_eq!(
            level_at(300.0, 2.0, false, config),
            Some(TerrainLevel::Warning)
        );
        assert_eq!(level_at(300.0, 0.0, true, config), None);
    }

    #[test]
    fn always_shows_when_landed() {
        let config = when(TerrainWhen::Always);
        assert_eq!(
            level_at(50.0, 0.0, true, config),
            Some(TerrainLevel::Critical)
        );
    }

    #[test]
    fn off_never_shows() {
        let config = when(TerrainWhen::Off);
        assert_eq!(level_at(50.0, -5.0, false, config), None);
    }

    #[test]
    fn custom_heights_move_the_levels() {
        let config = TerrainConfig {
            caution: 600,
            warning: 300,
            critical: 50,
            when: TerrainWhen::Always,
        };
        assert_eq!(level_at(700.0, 0.0, false, config), None);
        assert_eq!(
            level_at(599.0, 0.0, false, config),
            Some(TerrainLevel::Caution)
        );
        assert_eq!(
            level_at(299.0, 0.0, false, config),
            Some(TerrainLevel::Warning)
        );
        assert_eq!(
            level_at(60.0, 0.0, false, config),
            Some(TerrainLevel::Warning)
        );
        assert_eq!(
            level_at(49.0, 0.0, false, config),
            Some(TerrainLevel::Critical)
        );
    }

    #[test]
    fn a_tape_reading_fitted_smaller_stays_centred_on_the_pointer() {
        let ink = Ink::new(&super::super::navigation::look_of(&json!({})), true);
        // The reading is the largest text the tape draws.
        let reading = |vertical_speed: f32| {
            let mut svg = Svg::new();
            let shown = vertical(vertical_speed);
            pointer_tape(
                &mut svg,
                &ink,
                vertical_speed,
                10.0,
                "V/S",
                &shown,
                (122.0, RIGHT + 4.0),
                false,
            );
            let out = svg.finish().as_str().to_owned();
            let attribute = |text: &str, name: &str| -> f32 {
                let rest = text
                    .split(&format!(" {name}=\""))
                    .nth(1)
                    .expect("an attribute");
                rest.split('"').next().unwrap().parse().unwrap()
            };
            out.split("<text")
                .skip(1)
                .map(|text| (attribute(text, "y"), attribute(text, "font-size")))
                .max_by(|a, b| a.1.total_cmp(&b.1))
                .expect("the reading is drawn")
        };
        let (short_y, short_size) = reading(0.0);
        let (long_y, long_size) = reading(1500.0);
        assert!(long_size < short_size, "+1500.0 is fitted smaller");
        assert!(long_y < short_y, "a smaller reading rises to stay centred");
        let centre = |y: f32, size: f32| y - size * 8.5 / short_size;
        assert!((centre(short_y, short_size) - centre(long_y, long_size)).abs() < 0.1);
    }

    fn drawn(tab: Tab, terrain: Option<TerrainLevel>, tick: u64) -> String {
        let frame = crate::demo::frame_at(3.0);
        let watch = Watch::default();
        let style = FlightDialStyle::from_settings(&json!({}));
        let page = Page {
            tab,
            style: 0,
            radar_first: false,
            acceleration: None,
            samples: &watch.samples,
            dial: &style,
            terrain,
            tick,
        };
        let look = Look::from_settings(&json!({}));
        segment(&look, true, false, |svg, ink| {
            page.draw(svg, ink, Readings::of(&frame), &tabs(true));
        })
        .as_str()
        .to_owned()
    }

    #[test]
    fn the_chip_replaces_the_tabs() {
        let plain = drawn(Tab::All, None, 0);
        assert!(plain.contains(">FLT<") && plain.contains(">ALL<") && plain.contains(">ATM<"));
        assert!(!plain.contains(">TERRAIN<"));
        let chip = drawn(Tab::All, Some(TerrainLevel::Caution), 0);
        assert!(chip.contains(">FLT<") && chip.contains(">TERRAIN<"));
        assert!(!chip.contains(">ALL<") && !chip.contains(">ATM<"));
    }

    #[test]
    fn the_chip_colour_follows_the_level() {
        let theme = Theme::current();
        let caution = theme.get(Role::Caution).to_string();
        let danger = theme.get(Role::Danger).to_string();
        for level in [TerrainLevel::Caution, TerrainLevel::Warning] {
            let svg = drawn(Tab::All, Some(level), 0);
            assert!(
                svg.contains(&caution) && !svg.contains(&danger),
                "{level:?}"
            );
        }
        let svg = drawn(Tab::All, Some(TerrainLevel::Critical), 0);
        assert!(svg.contains(&danger) && !svg.contains(&caution));
    }

    #[test]
    fn the_chip_moves_with_the_passes() {
        let caution: std::collections::HashSet<String> = (0..21)
            .map(|tick| drawn(Tab::All, Some(TerrainLevel::Caution), tick))
            .collect();
        assert!(caution.len() > 2);
        let on = drawn(Tab::All, Some(TerrainLevel::Critical), 0);
        let off = drawn(Tab::All, Some(TerrainLevel::Critical), 3);
        assert!(on.contains(">TERRAIN<") && !off.contains(">TERRAIN<"));
        assert_eq!(on, drawn(Tab::All, Some(TerrainLevel::Critical), 8));
    }

    #[test]
    fn the_digest_changes_only_with_the_chip_picture() {
        use crate::tick::FlashPhase;
        let frame = crate::demo::frame_at(3.0);
        let key = KeyInstance::new(crate::keys::ENCODER_INSTRUMENTS, "DEVICE0", json!({}));
        let digest = |level, tick| {
            let watch = Watch {
                terrain: Some(level),
                ..Watch::default()
            };
            let ctx = RenderContext {
                frame: Some(&frame),
                phase: FlashPhase::at(0),
                stale: false,
                live: true,
                dead: false,
                tick,
                must_draw: false,
            };
            render("c", &key, &ctx, FlightDial::default(), &watch, None, |_| {
                false
            })
            .expect("draws")
            .digest
        };
        let critical = TerrainLevel::Critical;
        assert_eq!(digest(critical, 0), digest(critical, 1));
        assert_eq!(digest(critical, 3), digest(critical, 4));
        assert_ne!(digest(critical, 2), digest(critical, 3));
        let caution = TerrainLevel::Caution;
        assert_eq!(digest(caution, 1), digest(caution, 20));
        assert_ne!(digest(caution, 0), digest(caution, 5));
    }

    #[test]
    fn a_tap_on_the_strip_is_ignored_while_the_chip_shows() {
        let (_, left, right) = strip(&tabs(true))
            .into_iter()
            .find(|(tab, _, _)| *tab == Tab::Hdg)
            .expect("HDG is on the strip");
        #[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)] // inside the segment
        let tap = Some([((left + right) / 2.0) as u32, 10]);
        let warned = Sense {
            terrain: true,
            ..sense()
        };
        let mut dial = FlightDial::default();
        let effect = apply(
            &mut dial,
            Gesture::Tap,
            &json!({}),
            warned,
            tap,
            false,
            false,
        );
        assert_eq!(effect, Effect::Ignored(Ignored::NoMovement));
        assert_eq!(dial, FlightDial::default());
        let lower = apply(
            &mut dial,
            Gesture::Tap,
            &json!({}),
            warned,
            Some([100, 60]),
            false,
            false,
        );
        assert_eq!(lower, Effect::Moved);
        let mut dial = FlightDial::default();
        let effect = apply(
            &mut dial,
            Gesture::Tap,
            &json!({}),
            sense(),
            tap,
            false,
            false,
        );
        assert_eq!(effect, Effect::Moved);
        assert_eq!(dial.tab, Some(Tab::Hdg));
    }

    #[test]
    fn the_watch_passes_the_level_through_sense_and_observe() {
        let mut frame = flight_frame(Some(300.0), 300.0);
        if let Some(flight) = frame
            .vehicle
            .as_mut()
            .and_then(|vehicle| vehicle.state.as_mut())
            .and_then(|state| state.flight.as_mut())
        {
            if let Some(instruments) = flight.instruments.as_mut() {
                instruments.vertical_speed_indicator = -5.0;
            }
            flight.state.get_or_insert_with(Default::default).is_landed = false;
        }
        let mut watch = Watch::default();
        watch.observe(Some(&frame), Instant::now(), 1, TerrainConfig::default());
        assert_eq!(watch.terrain, Some(TerrainLevel::Warning));
        let mut stateless = frame.clone();
        if let Some(flight) = stateless
            .vehicle
            .as_mut()
            .and_then(|vehicle| vehicle.state.as_mut())
            .and_then(|state| state.flight.as_mut())
        {
            flight.state = None;
        }
        let mut fresh = Watch::default();
        fresh.observe(
            Some(&stateless),
            Instant::now(),
            1,
            TerrainConfig::default(),
        );
        assert_eq!(fresh.terrain, Some(TerrainLevel::Warning));
        let mut landed = frame.clone();
        if let Some(state) = landed
            .vehicle
            .as_mut()
            .and_then(|vehicle| vehicle.state.as_mut())
            .and_then(|state| state.flight.as_mut())
            .and_then(|flight| flight.state.as_mut())
        {
            state.is_landed = true;
        }
        let mut fresh = Watch::default();
        fresh.observe(Some(&landed), Instant::now(), 1, TerrainConfig::default());
        assert_eq!(fresh.terrain, None);
        assert!(watch.sense(1).terrain);
        watch.observe(Some(&frame), Instant::now(), 2, when(TerrainWhen::Off));
        assert!(!watch.sense(2).terrain);
    }

    #[test]
    fn time_to_ground_shows_only_while_descending_toward_it() {
        let at = |radar_altitude: f32, vertical_speed: f32| Readings {
            heading: 0.0,
            altitude: 1000.0,
            radar_altitude,
            vertical_speed,
            speed: 50.0,
            atmospheric_density: 1.0,
            g: None,
            hydrogen: 0.5,
            quantum: None,
            boost: None,
        };
        assert_eq!(ground_in(&at(80.0, -10.0)), Some(8.0));
        assert_eq!(ground_in(&at(80.0, 4.0)), None);
        assert_eq!(ground_in(&at(80.0, -0.2)), None);
        assert_eq!(ground_in(&at(5000.0, -10.0)), None);
    }
}
