//! The seated ship's vitals as the Ship Status key and the Ship dial read them: name, shields, hull,
//! fuel and countermeasures, their levels, and what the plugin derives between frames.

pub mod key;
pub mod maker;

use std::collections::VecDeque;
use std::time::{Duration, Instant};

use sc_telemetry_proto::v1::countermeasures::CountermeasureType;
use sc_telemetry_proto::v1::TelemetryStreamResponse;

use crate::render::svg::{n, Svg};
use crate::style::Rgb;

pub mod keys {
    pub const VITAL: &str = "ss_vital";
    pub const DISPLAY: &str = "ss_display";
    pub const COLOR: &str = "ss_color";
    pub const FRAME: &str = "ss_frame";
    pub const PRESS: &str = "ss_press";
}

/// A shield face under this ratio is low.
pub const FACE_LOW: f32 = 0.25;
/// The CROSS looks dim a face block under this ratio.
pub const FACE_DIM: f32 = 0.60;
pub const HULL_LOW: f32 = 0.50;
pub const HULL_CRITICAL: f32 = 0.25;
pub const FUEL_LOW: f32 = 0.20;
pub const FUEL_CRITICAL: f32 = 0.10;
/// A countermeasure count at or under this is low; zero is empty.
pub const COUNT_LOW: u32 = 2;
/// How long a critical edge keeps the dial on its tab, in ticks: five seconds.
pub const FLIP_TICKS: u64 = 67;
/// Trend samples: one a second for a minute.
pub const TREND_SAMPLES: usize = 60;
const TREND_EVERY: Duration = Duration::from_secs(1);
/// The shield level is compared against a reading at least this old.
const REGEN_WINDOW: Duration = Duration::from_millis(500);
/// A rise bigger than this counts; frames can repeat between game updates.
const REGEN_STEP: f32 = 0.002;
/// Recharging holds this long after the last rise.
const REGEN_HOLD: Duration = Duration::from_millis(1500);
/// At or above this, the shields are full and not recharging.
const REGEN_FULL: f32 = 0.999;
/// A tank is draining when it fell against a reading at least this old.
const DRAIN_WINDOW: Duration = Duration::from_secs(1);

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub enum Level {
    #[default]
    Calm,
    Low,
    Critical,
}

#[must_use]
pub fn face_level(ratio: f32) -> Level {
    if ratio < FACE_LOW {
        Level::Low
    } else {
        Level::Calm
    }
}

#[must_use]
pub fn hull_level(ratio: f32) -> Level {
    if ratio < HULL_CRITICAL {
        Level::Critical
    } else if ratio < HULL_LOW {
        Level::Low
    } else {
        Level::Calm
    }
}

#[must_use]
pub fn fuel_level(ratio: f32) -> Level {
    if ratio < FUEL_CRITICAL {
        Level::Critical
    } else if ratio < FUEL_LOW {
        Level::Low
    } else {
        Level::Calm
    }
}

/// Low at `COUNT_LOW` or under; empty is critical (it blinks, but never flips the dial).
#[must_use]
pub fn count_level(count: u32) -> Level {
    match count {
        0 => Level::Critical,
        c if c <= COUNT_LOW => Level::Low,
        _ => Level::Calm,
    }
}

/// The level an absent reading has: none, so calm.
#[must_use]
pub fn level_of(value: Option<f32>, level: fn(f32) -> Level) -> Level {
    value.map_or(Level::Calm, level)
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Shields {
    /// Overall ratio, 0–1.
    pub level: f32,
    /// 1, 2 or 4 ratios in Front, Back, Left, Right order; may be empty.
    pub faces: Vec<f32>,
}

impl Shields {
    const LETTERS: [char; 4] = ['F', 'B', 'L', 'R'];

    /// Every face at 0, or the level at 0 with no faces.
    #[must_use]
    pub fn down(&self) -> bool {
        if self.faces.is_empty() {
            self.level <= 0.0
        } else {
            self.faces.iter().all(|face| *face <= 0.0)
        }
    }

    /// The letter each face goes by, in `faces` order.
    #[must_use]
    pub fn letters(&self) -> &'static [char] {
        &Self::LETTERS[..self.faces.len().min(4)]
    }

    /// The weakest face, its letter and ratio; the first of equals.
    #[must_use]
    pub fn weakest(&self) -> Option<(char, f32)> {
        self.faces
            .iter()
            .zip(Self::LETTERS)
            .map(|(ratio, letter)| (letter, *ratio))
            .fold(
                None,
                |best: Option<(char, f32)>, (letter, ratio)| match best {
                    Some((_, low)) if low <= ratio => best,
                    _ => Some((letter, ratio)),
                },
            )
    }

    /// The level the shields show: critical when down, low when a face is low.
    #[must_use]
    pub fn level_shown(&self) -> Level {
        if self.down() {
            Level::Critical
        } else if self.weakest().is_some_and(|(_, ratio)| ratio < FACE_LOW) {
            Level::Low
        } else {
            Level::Calm
        }
    }
}

/// The ship's name split as the NAME look draws it, upper-cased.
#[derive(Clone, Debug, Default, PartialEq, Eq, Hash)]
pub struct Name {
    pub maker: String,
    pub model: String,
    pub variant: String,
}

/// Ship makers' codes, as the game prefixes their vehicle classes (`DRAK_Cutlass_Black`): the
/// `SCItemManufacturer.<code>` record names, keyed by the maker's first word.
const MAKER_CODES: &[(&str, &str)] = &[
    ("AEGIS", "AEGS"),
    ("ANVIL", "ANVL"),
    ("AOPOA", "XNAA"),
    ("ARGO", "ARGO"),
    ("BANU", "BANU"),
    ("CONSOLIDATED", "CNOU"),
    ("CRUSADER", "CRUS"),
    ("DRAKE", "DRAK"),
    ("ESPERIA", "ESPR"),
    ("GATAC", "GAMA"),
    ("GREYCAT", "GRIN"),
    ("KRUGER", "KRIG"),
    ("MIRAI", "MRAI"),
    ("MISC", "MISC"),
    ("MUSASHI", "MISC"),
    ("ORIGIN", "ORIG"),
    ("ROBERTS", "RSI"),
    ("RSI", "RSI"),
    ("TUMBRIL", "TMBL"),
    ("VANDUUL", "VNCL"),
];

fn code_of(maker: &str) -> Option<&'static str> {
    MAKER_CODES
        .iter()
        .find(|(word, _)| *word == maker)
        .map(|(_, code)| *code)
}

impl Name {
    /// The maker's code: the game's for a known ship maker, else the maker's first four letters.
    #[must_use]
    pub fn code(&self) -> String {
        code_of(&self.maker).map_or_else(|| self.maker.chars().take(4).collect(), str::to_owned)
    }

    /// The game's code for a known ship maker, without allocating.
    #[must_use]
    pub fn known_code(&self) -> Option<&'static str> {
        code_of(&self.maker)
    }

    /// The model and variant as one line.
    #[must_use]
    pub fn line(&self) -> String {
        format!("{} {}", self.model, self.variant).trim().to_owned()
    }
}

/// The maker is the name's first word when it matches the manufacturer's first word, initials or code;
/// otherwise the manufacturer's first word, with the name kept whole. `None` for an empty name.
#[must_use]
pub fn name_parts(name: &str, manufacturer: &str) -> Option<Name> {
    let name = name.trim().to_uppercase();
    let manufacturer = manufacturer.trim().to_uppercase();
    let words: Vec<&str> = name.split_whitespace().collect();
    let first = *words.first()?;
    let maker_first = manufacturer.split_whitespace().next().unwrap_or_default();
    let initials: String = manufacturer
        .split_whitespace()
        .filter_map(|word| word.chars().next())
        .collect();
    let named = first == maker_first
        || (initials.chars().count() >= 2 && first == initials)
        || code_of(maker_first) == Some(first);
    let (maker, rest) = if named && words.len() > 1 {
        (first.to_owned(), &words[1..])
    } else if named {
        (first.to_owned(), &words[..])
    } else {
        (maker_first.to_owned(), &words[..])
    };
    Some(Name {
        maker,
        model: rest.first().copied().unwrap_or_default().to_owned(),
        variant: rest.get(1..).unwrap_or_default().join(" "),
    })
}

/// The dial tab a critical edge brings up.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Section {
    Def,
    Fuel,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Tank {
    Hydrogen,
    Quantum,
}

/// The seated ship as the key and dial draw it.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct ShipView {
    /// A vehicle frame is present. Everything else is `None` without one.
    pub present: bool,
    pub name: Option<Name>,
    pub shields: Option<Shields>,
    pub hull: Option<f32>,
    pub hydrogen: Option<f32>,
    pub quantum: Option<f32>,
    pub decoy: Option<u32>,
    pub noise: Option<u32>,
    pub preset: Option<String>,
    /// Derived: the shield level is rising.
    pub recharging: bool,
    /// The tank that fell over the last second.
    pub draining: Option<Tank>,
    /// The last critical edge: the tab it brings up and the pass it happened on.
    pub flip: Option<(Section, u64)>,
}

impl ShipView {
    /// Read one frame; the derived fields stay at their defaults.
    #[must_use]
    pub fn of(frame: &TelemetryStreamResponse) -> Self {
        let Some(state) = frame
            .vehicle
            .as_ref()
            .and_then(|vehicle| vehicle.state.as_ref())
        else {
            return Self::default();
        };
        let instruments = state
            .flight
            .as_ref()
            .and_then(|flight| flight.instruments.as_ref());
        let weapons = frame.weapons.as_ref();
        let count = |wanted: CountermeasureType| {
            weapons.and_then(|weapons| {
                weapons
                    .countermeasures
                    .iter()
                    .filter(|pod| pod.r#type == wanted as i32)
                    .map(|pod| pod.amount)
                    .reduce(|a, b| a.saturating_add(b))
            })
        };
        Self {
            present: true,
            name: name_parts(&state.name, &state.manufacturer),
            shields: state.shields.as_ref().map(|shields| Shields {
                level: shields.level.clamp(0.0, 1.0),
                faces: shields
                    .faces
                    .iter()
                    .take(4)
                    .map(|face| face.clamp(0.0, 1.0))
                    .collect(),
            }),
            hull: state.health.map(|health| health.clamp(0.0, 1.0)),
            hydrogen: instruments.map(|i| i.hydrogen_fuel.clamp(0.0, 1.0)),
            quantum: instruments
                .and_then(|i| i.quantum_fuel)
                .map(|fuel| fuel.clamp(0.0, 1.0)),
            decoy: count(CountermeasureType::Decoy),
            noise: count(CountermeasureType::Noise),
            preset: weapons
                .map(|weapons| weapons.preset_name.trim())
                .filter(|name| !name.is_empty())
                .map(str::to_owned),
            ..Self::default()
        }
    }

    #[must_use]
    pub fn hull_level(&self) -> Level {
        level_of(self.hull, hull_level)
    }

    #[must_use]
    pub fn hydrogen_level(&self) -> Level {
        level_of(self.hydrogen, fuel_level)
    }

    #[must_use]
    pub fn quantum_level(&self) -> Level {
        level_of(self.quantum, fuel_level)
    }

    #[must_use]
    pub fn shields_level(&self) -> Level {
        self.shields
            .as_ref()
            .map_or(Level::Calm, Shields::level_shown)
    }

    /// Which criticals hold, in flip order: shields down, hull, hydrogen, quantum.
    fn criticals(&self) -> [(bool, Section); 4] {
        [
            (
                self.shields.as_ref().is_some_and(Shields::down),
                Section::Def,
            ),
            (self.hull_level() == Level::Critical, Section::Def),
            (self.hydrogen_level() == Level::Critical, Section::Fuel),
            (self.quantum_level() == Level::Critical, Section::Fuel),
        ]
    }
}

/// One trend sample: the shield level and the hull, as read.
pub type TrendSample = (Option<f32>, Option<f32>);

/// What the plugin keeps between frames: the regen rule, the trend, draining tanks, critical edges.
#[derive(Debug, Default)]
pub struct Watch {
    regen_base: Option<(Instant, f32)>,
    risen: Option<Instant>,
    trend: VecDeque<TrendSample>,
    sampled: Option<Instant>,
    fuel_base: Option<(Instant, Option<f32>, Option<f32>)>,
    draining: Option<Tank>,
    critical: Option<[bool; 4]>,
    flip: Option<(Section, u64)>,
}

impl Watch {
    pub fn observe(
        &mut self,
        frame: Option<&TelemetryStreamResponse>,
        now: Instant,
        tick: u64,
    ) -> ShipView {
        let mut view = frame.map(ShipView::of).unwrap_or_default();
        if !view.present {
            let flip = self.flip;
            *self = Self {
                flip,
                ..Self::default()
            };
            view.flip = flip;
            return view;
        }
        view.recharging = self.regen(view.shields.as_ref().map(|s| s.level), now);
        self.sample(&view, now);
        view.draining = self.drain(view.hydrogen, view.quantum, now);
        self.edges(&view, tick);
        view.flip = self.flip;
        view
    }

    /// The last minute of shield level and hull, oldest first, one sample a second.
    #[must_use]
    pub fn trend(&self) -> &VecDeque<TrendSample> {
        &self.trend
    }

    fn regen(&mut self, level: Option<f32>, now: Instant) -> bool {
        let Some(level) = level else {
            self.regen_base = None;
            self.risen = None;
            return false;
        };
        match self.regen_base {
            None => self.regen_base = Some((now, level)),
            Some((at, base)) => {
                if level < base - REGEN_STEP || level <= 0.0 {
                    self.risen = None;
                    self.regen_base = Some((now, level));
                } else if now.duration_since(at) >= REGEN_WINDOW {
                    if level > base + REGEN_STEP {
                        self.risen = Some(now);
                    }
                    self.regen_base = Some((now, level));
                }
            }
        }
        level > 0.0
            && level < REGEN_FULL
            && self
                .risen
                .is_some_and(|at| now.duration_since(at) <= REGEN_HOLD)
    }

    fn sample(&mut self, view: &ShipView, now: Instant) {
        if self
            .sampled
            .is_some_and(|at| now.duration_since(at) < TREND_EVERY)
        {
            return;
        }
        self.sampled = Some(now);
        self.trend
            .push_back((view.shields.as_ref().map(|s| s.level), view.hull));
        while self.trend.len() > TREND_SAMPLES {
            self.trend.pop_front();
        }
    }

    fn drain(&mut self, hydrogen: Option<f32>, quantum: Option<f32>, now: Instant) -> Option<Tank> {
        match self.fuel_base {
            Some((at, h2, qt)) if now.duration_since(at) >= DRAIN_WINDOW => {
                let fell = |before: Option<f32>, after: Option<f32>| {
                    before.zip(after).map_or(0.0, |(b, a)| b - a)
                };
                let (h2_fell, qt_fell) = (fell(h2, hydrogen), fell(qt, quantum));
                self.draining = if h2_fell <= 0.0 && qt_fell <= 0.0 {
                    None
                } else if h2_fell >= qt_fell {
                    Some(Tank::Hydrogen)
                } else {
                    Some(Tank::Quantum)
                };
                self.fuel_base = Some((now, hydrogen, quantum));
            }
            Some(_) => {}
            None => self.fuel_base = Some((now, hydrogen, quantum)),
        }
        self.draining
    }

    fn edges(&mut self, view: &ShipView, tick: u64) {
        let now = view.criticals();
        let held = now.map(|(on, _)| on);
        if let Some(before) = self.critical {
            for ((on, section), was) in now.into_iter().zip(before) {
                if on && !was {
                    self.flip = Some((section, tick));
                }
            }
        }
        self.critical = Some(held);
    }
}

/// Original geometric ship marker fallback (no CIG art assets bundled).
const GLYPH: &str = r#"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 64 64"><polygon points="32,8 52,52 32,42 12,52"/></svg>"#;
/// The glyph's square, in its own units, and the centre of the fighter in it.
const GLYPH_SIZE: f32 = 64.0;
const GLYPH_CENTRE: (f32, f32) = (32.0, 32.0);

static GLYPH_POINTS: std::sync::LazyLock<String> = std::sync::LazyLock::new(|| {
    GLYPH
        .split_once("points=\"")
        .and_then(|(_, rest)| rest.split_once('"'))
        .map_or_else(String::new, |(points, _)| {
            points.split_whitespace().collect::<Vec<_>>().join(" ")
        })
});

fn glyph_place(cx: f32, cy: f32, size: f32) -> String {
    let scale = size / GLYPH_SIZE;
    format!(
        "translate({} {}) scale({scale})",
        n(cx - GLYPH_CENTRE.0 * scale),
        n(cy - GLYPH_CENTRE.1 * scale)
    )
}

/// The ship glyph filled with `color`, `size` square centred on (`cx`, `cy`).
pub fn glyph(svg: &mut Svg, cx: f32, cy: f32, size: f32, color: Rgb) {
    svg.raw(&format!(
        r#"<polygon transform="{}" points="{}" fill="{color}"/>"#,
        glyph_place(cx, cy, size),
        *GLYPH_POINTS
    ));
}

/// The ship glyph as an outline of `width` pixels.
pub fn glyph_outline(svg: &mut Svg, cx: f32, cy: f32, size: f32, color: Rgb, width: f32) {
    let scale = size / GLYPH_SIZE;
    svg.raw(&format!(
        r#"<polygon transform="{}" points="{}" fill="none" stroke="{color}" stroke-width="{}" stroke-linejoin="round"/>"#,
        glyph_place(cx, cy, size),
        *GLYPH_POINTS,
        n(width / scale)
    ));
}

#[cfg(test)]
mod tests {
    use super::*;
    use sc_telemetry_proto::v1::{
        Countermeasures, VehicleFlight, VehicleFlightInstruments, VehicleFrame, VehicleShields,
        VehicleState, WeaponsFrame,
    };

    fn frame(
        level: f32,
        faces: &[f32],
        hull: f32,
        h2: f32,
        qt: Option<f32>,
    ) -> TelemetryStreamResponse {
        TelemetryStreamResponse {
            vehicle: Some(VehicleFrame {
                state: Some(VehicleState {
                    name: "Drake Cutlass Black".to_owned(),
                    manufacturer: "Drake Interplanetary".to_owned(),
                    shields: Some(VehicleShields {
                        level,
                        faces: faces.to_vec(),
                    }),
                    health: Some(hull),
                    flight: Some(VehicleFlight {
                        instruments: Some(VehicleFlightInstruments {
                            hydrogen_fuel: h2,
                            quantum_fuel: qt,
                            ..VehicleFlightInstruments::default()
                        }),
                        ..VehicleFlight::default()
                    }),
                    ..VehicleState::default()
                }),
            }),
            ..TelemetryStreamResponse::default()
        }
    }

    fn calm() -> TelemetryStreamResponse {
        frame(0.85, &[1.0, 0.6, 0.88, 0.92], 0.72, 0.64, Some(0.88))
    }

    #[test]
    fn the_maker_comes_off_the_name_by_word_initials_or_code() {
        let part = |name, maker| name_parts(name, maker).expect("named");
        assert_eq!(
            part("Drake Cutlass Black", "Drake Interplanetary"),
            Name {
                maker: "DRAKE".into(),
                model: "CUTLASS".into(),
                variant: "BLACK".into()
            }
        );
        let aurora = part("RSI Aurora Mk I MR", "Roberts Space Industries");
        assert_eq!(
            (
                aurora.maker.as_str(),
                aurora.model.as_str(),
                aurora.variant.as_str()
            ),
            ("RSI", "AURORA", "MK I MR")
        );
        let idris = part("Idris-P Demo", "Aegis Dynamics");
        assert_eq!(
            (
                idris.maker.as_str(),
                idris.model.as_str(),
                idris.variant.as_str()
            ),
            ("AEGIS", "IDRIS-P", "DEMO")
        );
        let freelancer = part(
            "MISC Freelancer MAX",
            "Musashi Industrial & Starflight Concern",
        );
        assert_eq!(
            (
                freelancer.maker.as_str(),
                freelancer.model.as_str(),
                freelancer.variant.as_str()
            ),
            ("MISC", "FREELANCER", "MAX")
        );
        assert_eq!(name_parts("  ", "Drake"), None);
    }

    #[test]
    fn the_maker_code_is_the_games_or_the_first_four_letters() {
        let code =
            |name: &str, manufacturer: &str| name_parts(name, manufacturer).expect("a name").code();
        assert_eq!(code("Drake Cutlass Black", "Drake Interplanetary"), "DRAK");
        assert_eq!(
            code("RSI Aurora Mk I MR", "Roberts Space Industries"),
            "RSI"
        );
        assert_eq!(code("Gladius", "Aegis Dynamics"), "AEGS");
        assert_eq!(
            code("Freelancer", "Musashi Industrial & Starflight Concern"),
            "MISC"
        );
        assert_eq!(code("Mustang Alpha", "Consolidated Outland"), "CNOU");
        assert_eq!(code("Snub", "Zeus Starworks"), "ZEUS");
        assert_eq!(code("Hull A", "Ox"), "OX");
    }

    #[test]
    fn levels_follow_the_sheet_thresholds() {
        assert_eq!(face_level(0.24), Level::Low);
        assert_eq!(face_level(0.25), Level::Calm);
        assert_eq!(hull_level(0.49), Level::Low);
        assert_eq!(hull_level(0.24), Level::Critical);
        assert_eq!(hull_level(0.5), Level::Calm);
        assert_eq!(fuel_level(0.19), Level::Low);
        assert_eq!(fuel_level(0.09), Level::Critical);
        assert_eq!(count_level(0), Level::Critical);
        assert_eq!(count_level(2), Level::Low);
        assert_eq!(count_level(3), Level::Calm);
        let down = Shields {
            level: 0.0,
            faces: vec![0.0, 0.0, 0.0, 0.0],
        };
        assert!(down.down());
        assert_eq!(down.level_shown(), Level::Critical);
        let one_low = Shields {
            level: 0.7,
            faces: vec![1.0, 0.2, 0.9, 0.9],
        };
        assert_eq!(one_low.weakest(), Some(('B', 0.2)));
        assert_eq!(one_low.level_shown(), Level::Low);
        assert_eq!(
            Shields {
                level: 0.5,
                faces: vec![0.5, 0.5]
            }
            .letters(),
            &['F', 'B']
        );
        assert_eq!(level_of(None, hull_level), Level::Calm);
    }

    #[test]
    fn a_rising_level_reads_as_recharging_and_a_drop_clears_it() {
        let mut watch = Watch::default();
        let start = Instant::now();
        let at = |ms| start + Duration::from_millis(ms);
        let shields = |level| frame(level, &[level; 4], 0.9, 0.9, Some(0.9));
        assert!(!watch.observe(Some(&shields(0.40)), at(0), 1).recharging);
        assert!(!watch.observe(Some(&shields(0.41)), at(300), 2).recharging);
        assert!(watch.observe(Some(&shields(0.42)), at(600), 3).recharging);
        // Repeated frames hold it for a while.
        assert!(watch.observe(Some(&shields(0.42)), at(1500), 4).recharging);
        assert!(!watch.observe(Some(&shields(0.42)), at(2300), 5).recharging);
        watch.observe(Some(&shields(0.50)), at(3000), 6);
        assert!(watch.observe(Some(&shields(0.50)), at(3100), 7).recharging);
        assert!(!watch.observe(Some(&shields(0.30)), at(3200), 8).recharging);
        // Full shields never recharge.
        let mut full = Watch::default();
        full.observe(Some(&shields(0.99)), at(0), 1);
        assert!(!full.observe(Some(&shields(1.0)), at(600), 2).recharging);
    }

    #[test]
    fn entering_critical_flips_once_per_edge() {
        let mut watch = Watch::default();
        let now = Instant::now();
        // Already critical on the first reading: no flip.
        let low_fuel = frame(0.85, &[0.9; 4], 0.72, 0.05, Some(0.88));
        assert_eq!(watch.observe(Some(&low_fuel), now, 1).flip, None);
        assert_eq!(watch.observe(Some(&calm()), now, 2).flip, None);
        let hull = frame(0.85, &[0.9; 4], 0.2, 0.64, Some(0.88));
        assert_eq!(
            watch.observe(Some(&hull), now, 3).flip,
            Some((Section::Def, 3))
        );
        assert_eq!(
            watch.observe(Some(&hull), now, 4).flip,
            Some((Section::Def, 3))
        );
        let both = frame(0.85, &[0.9; 4], 0.2, 0.05, Some(0.88));
        assert_eq!(
            watch.observe(Some(&both), now, 5).flip,
            Some((Section::Fuel, 5))
        );
        let down = frame(0.0, &[0.0; 4], 0.2, 0.05, Some(0.88));
        assert_eq!(
            watch.observe(Some(&down), now, 6).flip,
            Some((Section::Def, 6))
        );
    }

    #[test]
    fn the_trend_keeps_sixty_one_second_samples() {
        let mut watch = Watch::default();
        let start = Instant::now();
        for second in 0..75u64 {
            for frame_ms in [0, 400, 800] {
                watch.observe(
                    Some(&calm()),
                    start + Duration::from_millis(second * 1000 + frame_ms),
                    second,
                );
            }
        }
        assert_eq!(watch.trend().len(), TREND_SAMPLES);
        assert_eq!(watch.trend().back(), Some(&(Some(0.85), Some(0.72))));
        watch.observe(None, start + Duration::from_secs(80), 80);
        assert!(watch.trend().is_empty());
    }

    #[test]
    fn the_tank_that_fell_is_draining() {
        let mut watch = Watch::default();
        let start = Instant::now();
        let fuel = |h2, qt| frame(0.85, &[0.9; 4], 0.72, h2, Some(qt));
        watch.observe(Some(&fuel(0.64, 0.88)), start, 1);
        let view = watch.observe(Some(&fuel(0.63, 0.88)), start + Duration::from_secs(1), 2);
        assert_eq!(view.draining, Some(Tank::Hydrogen));
        let view = watch.observe(Some(&fuel(0.63, 0.80)), start + Duration::from_secs(2), 3);
        assert_eq!(view.draining, Some(Tank::Quantum));
        let view = watch.observe(Some(&fuel(0.63, 0.80)), start + Duration::from_secs(3), 4);
        assert_eq!(view.draining, None);
    }

    #[test]
    fn countermeasures_sum_by_type() {
        let mut with_weapons = calm();
        with_weapons.weapons = Some(WeaponsFrame {
            preset_name: " Alpha Strike ".to_owned(),
            countermeasures: vec![
                Countermeasures {
                    r#type: CountermeasureType::Decoy as i32,
                    amount: 8,
                },
                Countermeasures {
                    r#type: CountermeasureType::Decoy as i32,
                    amount: 4,
                },
            ],
            ..WeaponsFrame::default()
        });
        let view = ShipView::of(&with_weapons);
        assert_eq!(view.decoy, Some(12));
        assert_eq!(view.noise, None);
        assert_eq!(view.preset.as_deref(), Some("Alpha Strike"));
        assert_eq!(ShipView::of(&calm()).decoy, None);
    }

    #[test]
    fn no_vehicle_is_no_ship_and_missing_vitals_are_none() {
        assert_eq!(
            ShipView::of(&TelemetryStreamResponse::default()),
            ShipView::default()
        );
        let mut bare = calm();
        if let Some(state) = bare.vehicle.as_mut().and_then(|v| v.state.as_mut()) {
            state.shields = None;
            state.health = None;
            state.flight = None;
        }
        let view = ShipView::of(&bare);
        assert!(view.present);
        assert_eq!(
            (view.shields, view.hull, view.hydrogen, view.quantum),
            (None, None, None, None)
        );
        let bubble_down = ShipView::of(&frame(0.0, &[], 0.5, 0.5, None));
        assert_eq!(bubble_down.shields_level(), Level::Critical);
    }

    #[test]
    fn the_glyph_is_the_games_polygon() {
        assert!(GLYPH_POINTS.starts_with("32,8 52,52"));
        let mut svg = Svg::new();
        glyph(
            &mut svg,
            72.0,
            72.0,
            40.0,
            crate::style::Theme::current().get(crate::style::Role::Value),
        );
        glyph_outline(
            &mut svg,
            72.0,
            72.0,
            40.0,
            crate::style::Theme::current().get(crate::style::Role::Value),
            1.5,
        );
    }
}
