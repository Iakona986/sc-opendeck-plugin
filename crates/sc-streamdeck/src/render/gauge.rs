//! The gauge readout and its styles.

use sc_field_catalog::{FieldDef, Kind, Value};
use serde_json::Value as Json;

use super::fit::{self, Slot};
use super::font::Face as FontFace;
use super::label;
use super::meter::{self, Icon as MeterIcon};
use super::svg::{n, Anchor, Svg, BEZEL, SIZE};
use super::zones::{Level, Source as ZoneSource};
use super::Document;
use crate::style::{self, palette, Face, Rgb, Role, Shade, Theme};

/// Steps the fill quantises to; buckets run `0..=BAR_BUCKETS`, so empty and full are exact.
pub const BAR_BUCKETS: u8 = 20;

pub const GRAPH_LEVELS: u8 = 48;

// A unit separator, because `veh_name` is a proto string and any printable delimiter could appear.
const SEP: char = '\u{1f}';

pub mod keys {
    pub const LAYOUT: &str = "layout";
    pub const FRAME: &str = "gauge_frame";
    pub const CAPTION: &str = "panel_caption";
    pub const CAPTION_AT: &str = "caption_at";
    pub const VISUAL: &str = "visual";
    pub const LABEL_SHOW: &str = "label_show";
    pub const LABEL_TEXT: &str = "label_text";
    pub const LABEL_POS: &str = "label_pos";
    pub const LABEL_ALIGN: &str = "label_align";
    pub const LABEL_SIZE: &str = "label_size";
    pub const LABEL_COLOR: &str = "label_color";
    pub const VALUE_SHOW: &str = "value_show";
    pub const VALUE_SIZE: &str = "value_size";
    pub const VALUE_COLOR: &str = "value_color";
    pub const VALUE_FONT: &str = "value_font";
    pub const ACCENT_COLOR: &str = "accent_color";
    pub const TRACK_COLOR: &str = "track_color";
    pub const PROGRESS_DIR: &str = "progress_dir";
    pub const PROGRESS_STYLE: &str = "progress_style";
    pub const PROGRESS_LAYOUT: &str = "progress_layout";
    pub const BAR_SIZE: &str = "bar_size";
    pub const BAR_CORNERS: &str = "bar_corners";
    pub const LINE_STYLE: &str = "line_style";
    pub const LINE_WIDTH: &str = "line_width";
    pub const AREA: &str = "area";
    pub const BARS_STYLE: &str = "bars_style";
    pub const GRAPH_POINTS: &str = "graph_points";
    pub const GRAPH_INTERVAL: &str = "graph_interval_ms";
    pub const RANGE_MIN: &str = "range_min";
    pub const RANGE_MAX: &str = "range_max";
    pub const SPATTER_COLOR: &str = "spatter_color";
    pub const SPATTER_HAZE: &str = "spatter_haze";
    pub const SPATTER_GROWS: &str = "spatter_grows";
    pub const SPATTER_SEED: &str = "spatter_seed";
    pub const SQUARE_SIZE: &str = "square_size";
    pub const EKG_MODE: &str = "ekg_mode";
    pub const EKG_SPEED: &str = "ekg_speed";
    pub const EKG_GRID: &str = "ekg_grid";
    pub const EKG_POSITION: &str = "ekg_position";
    pub const BAR_MOTION: &str = "bar_motion";
    pub const DROOP_COLOR: &str = "droop_color";
    pub const REGEN_COLOR: &str = "regen_color";
    pub const DROOP_EDGE: &str = "droop_edge";
    pub const METER_ICON: &str = "meter_icon";
    pub const METER_SCALE: &str = "meter_scale";
    pub const WARN_COLOR: &str = "warn_color";
    pub const DANGER_COLOR: &str = "danger_color";
    pub const CRIT_COLOR: &str = "crit_color";
    pub const CRIT_EFFECT: &str = "crit_effect";
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Layout {
    #[default]
    Number,
    Bar,
    NumberBar,
}

impl Layout {
    #[must_use]
    pub fn parse(name: &str) -> Option<Self> {
        match name {
            "number" => Some(Layout::Number),
            "bar" => Some(Layout::Bar),
            "number_bar" => Some(Layout::NumberBar),
            _ => None,
        }
    }

    #[must_use]
    pub fn as_str(self) -> &'static str {
        match self {
            Layout::Number => "number",
            Layout::Bar => "bar",
            Layout::NumberBar => "number_bar",
        }
    }

    #[must_use]
    pub fn default_for(def: &FieldDef) -> Self {
        match def.kind {
            Kind::Ratio01 | Kind::Gauge => Layout::NumberBar,
            _ => Layout::Number,
        }
    }
}

macro_rules! choice {
    ($(#[$meta:meta])* $name:ident { $($variant:ident = $text:literal),+ $(,)? }) => {
        $(#[$meta])*
        #[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
        pub enum $name {
            $($variant),+
        }

        impl $name {
            /// Unknown spellings are `None`, so a setting from a newer build falls back to the default.
            #[must_use]
            pub fn parse(text: &str) -> Option<Self> {
                match text {
                    $($text => Some($name::$variant),)+
                    _ => None,
                }
            }

            #[allow(dead_code)] // not every choice is read with a default
            fn read(settings: &Json, key: &str, default: Self) -> Self {
                style::text(settings, key).and_then(Self::parse).unwrap_or(default)
            }
        }
    };
}

choice!(
    Visual {
        Plain = "none",
        Progress = "progress",
        Ring = "ring",
        Line = "line",
        Bars = "bars",
        Spatter = "spatter",
        Ekg = "ekg",
        Tape = "tape",
        Vu = "vu",
        Led = "led_arc",
        Pointer = "pointer",
        Rings = "rings",
    }
);
impl Visual {
    #[must_use]
    pub fn is_meter(self) -> bool {
        matches!(
            self,
            Visual::Vu | Visual::Led | Visual::Pointer | Visual::Rings
        )
    }
}

choice!(
    CritEffect { Blink = "blink", Pulse = "pulse", Steady = "steady" }
);

choice!(
    SquareSize { Tiny = "xs", Small = "s", Medium = "m", Large = "l", Huge = "xl" }
);

impl SquareSize {
    fn tank_grid(self) -> u8 {
        match self {
            SquareSize::Tiny => 16,
            SquareSize::Small => 12,
            SquareSize::Medium => 8,
            SquareSize::Large => 6,
            SquareSize::Huge => 4,
        }
    }

    fn bar_count(self) -> u8 {
        match self {
            SquareSize::Tiny => 24,
            SquareSize::Small => 16,
            SquareSize::Medium => 10,
            SquareSize::Large => 6,
            SquareSize::Huge => 4,
        }
    }
}

choice!(
    EkgMode { Sweep = "sweep", Scroll = "scroll" }
);
choice!(
    EkgSpeed { Slow = "slow", Normal = "normal", Fast = "fast" }
);

impl EkgSpeed {
    fn window(self) -> f64 {
        match self {
            EkgSpeed::Slow => 4.5,
            EkgSpeed::Normal => 3.0,
            EkgSpeed::Fast => 2.0,
        }
    }
}
choice!(
    LabelPos {
        Above = "above",
        Top = "top",
        Bottom = "bottom",
        BottomEdge = "bottom_edge",
    }
);
choice!(
    LabelAlign { Left = "left", Center = "center", Right = "right" }
);
choice!(
    TextSize { Auto = "auto", Small = "s", Medium = "m", Large = "l", Huge = "xl" }
);
choice!(
    Direction { LeftToRight = "ltr", RightToLeft = "rtl", BottomToTop = "btt", TopToBottom = "ttb" }
);
choice!(
    ProgressLook {
        Solid = "solid",
        Segments = "segments",
        Fine = "fine",
        Gradient = "gradient",
        Outline = "outline",
        Glow = "glow",
    }
);
choice!(
    ProgressLayout {
        Under = "under",
        Over = "over",
        Side = "side",
        Fill = "fill",
        Edge = "edge",
        Frame = "frame",
    }
);
choice!(
    BarSize { Thin = "thin", Normal = "normal", Thick = "thick" }
);
choice!(
    Corners { Round = "round", Square = "square" }
);
choice!(
    LineLook { Line = "line", Pixels = "pixels" }
);
choice!(
    LineWidth { Thin = "thin", Normal = "normal", Thick = "thick" }
);
choice!(
    Area { Off = "none", Solid = "solid", Gradient = "gradient" }
);
choice!(
    BarsLook { Full = "full", Segments = "segments" }
);

impl Direction {
    fn is_vertical(self) -> bool {
        matches!(self, Direction::BottomToTop | Direction::TopToBottom)
    }
}

impl LineWidth {
    fn px(self) -> f32 {
        match self {
            LineWidth::Thin => 2.0,
            LineWidth::Normal => 3.5,
            LineWidth::Thick => 5.5,
        }
    }
}

impl LabelPos {
    #[must_use]
    pub fn is_bottom(self) -> bool {
        matches!(self, LabelPos::Bottom | LabelPos::BottomEdge)
    }

    fn read_setting(settings: &Json) -> Self {
        match style::text(settings, keys::LABEL_POS) {
            Some("below") => LabelPos::Bottom,
            Some(text) => LabelPos::parse(text).unwrap_or(LabelPos::Top),
            None => LabelPos::Top,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct GaugeStyle {
    pub visual: Visual,
    pub label_show: bool,
    pub label_pos: LabelPos,
    pub label_size: TextSize,
    pub label_align: Option<LabelAlign>,
    pub label_color: Rgb,
    pub value_show: bool,
    pub value_size: TextSize,
    pub value_color: Rgb,
    pub value_font: FontFace,
    pub zones: ZoneSource,
    /// Warning, danger and critical; nominal keeps the value and fill colours.
    pub zone_colors: [Rgb; 3],
    pub crit_effect: CritEffect,
    pub accent: Rgb,
    pub track: Rgb,
    pub direction: Direction,
    pub progress: ProgressLook,
    pub layout: ProgressLayout,
    pub bar_size: BarSize,
    pub corners: Corners,
    pub line: LineLook,
    pub line_width: LineWidth,
    pub area: Area,
    pub bars: BarsLook,
    pub graph_points: u8,
    pub spatter_color: Rgb,
    pub spatter_haze: bool,
    pub spatter_rises: bool,
    pub spatter_seed: u32,
    pub ekg_mode: EkgMode,
    pub ekg_speed: EkgSpeed,
    pub ekg_grid: bool,
    pub square_size: Option<SquareSize>,
    pub ekg_middle: bool,
    pub droop: bool,
    pub droop_color: Rgb,
    pub regen_color: Rgb,
    pub drip: bool,
    /// A header, a boxed readout and a caption, like a cockpit display.
    pub panel: bool,
    /// The caption sits under the box at the right, like a unit, instead of inside it.
    pub caption_corner: bool,
    pub meter_icon: MeterIcon,
    /// `None` picks a log scale for a VU meter or LED arc with no range of its own.
    pub meter_log: Option<bool>,
}

impl Default for GaugeStyle {
    fn default() -> Self {
        Self::with_visual(Visual::Plain)
    }
}

impl GaugeStyle {
    pub const MIN_POINTS: u8 = 6;
    pub const MAX_POINTS: u8 = 60;
    pub const DEFAULT_POINTS: u8 = 24;

    /// The label's alignment: the saved one, else centred.
    #[must_use]
    pub fn align(&self) -> LabelAlign {
        self.label_align.unwrap_or(LabelAlign::Center)
    }

    #[must_use]
    pub fn with_visual(visual: Visual) -> Self {
        Self::with_visual_in(&Theme::current(), visual)
    }

    #[must_use]
    fn with_visual_in(theme: &Theme, visual: Visual) -> Self {
        Self {
            visual,
            label_show: true,
            label_pos: LabelPos::Top,
            label_align: None,
            label_size: TextSize::Auto,
            label_color: theme.get(Role::Label),
            value_show: true,
            value_size: TextSize::Auto,
            value_color: theme.get(Role::Value),
            value_font: FontFace::Condensed,
            zones: ZoneSource::Field,
            zone_colors: [
                theme.get(Role::Caution),
                theme.get(Role::Danger),
                theme.get(Role::Danger),
            ],
            crit_effect: CritEffect::Blink,
            accent: theme.get(Role::Accent),
            track: theme.get(Role::Track),
            direction: Direction::LeftToRight,
            progress: ProgressLook::Solid,
            layout: ProgressLayout::Under,
            bar_size: BarSize::Normal,
            corners: Corners::Round,
            line: LineLook::Line,
            line_width: LineWidth::Normal,
            area: Area::Gradient,
            bars: BarsLook::Full,
            graph_points: Self::DEFAULT_POINTS,
            spatter_color: palette::BLOOD,
            spatter_haze: true,
            spatter_rises: false,
            spatter_seed: 1,
            ekg_mode: EkgMode::Sweep,
            ekg_speed: EkgSpeed::Normal,
            ekg_grid: true,
            square_size: None,
            ekg_middle: true,
            droop: false,
            droop_color: palette::DROOP,
            regen_color: theme.get(Role::Charge),
            drip: false,
            panel: false,
            caption_corner: false,
            meter_icon: MeterIcon::DEFAULT,
            meter_log: None,
        }
    }

    #[must_use]
    pub fn from_layout(layout: Layout) -> Self {
        match layout {
            Layout::Number => Self::with_visual(Visual::Plain),
            Layout::Bar => Self {
                value_show: false,
                ..Self::with_visual(Visual::Progress)
            },
            Layout::NumberBar => Self::with_visual(Visual::Progress),
        }
    }

    #[must_use]
    pub fn from_settings(settings: &Json, default_layout: Layout) -> Self {
        let layout = style::text(settings, keys::LAYOUT)
            .and_then(Layout::parse)
            .unwrap_or(default_layout);
        let base = Self::from_layout(layout);
        let visual = Visual::read(settings, keys::VISUAL, base.visual);
        let base = if visual == Visual::Spatter {
            Self {
                label_show: false,
                value_show: false,
                ..base
            }
        } else {
            base
        };
        #[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)] // clamped first
        let graph_points = style::number(settings, keys::GRAPH_POINTS)
            .map_or(Self::DEFAULT_POINTS, |points| {
                points.clamp(f64::from(Self::MIN_POINTS), f64::from(Self::MAX_POINTS)) as u8
            });

        Self {
            visual,
            label_show: style::flag(settings, keys::LABEL_SHOW, base.label_show),
            label_pos: LabelPos::read_setting(settings),
            label_align: style::text(settings, keys::LABEL_ALIGN).and_then(LabelAlign::parse),
            label_size: TextSize::read(settings, keys::LABEL_SIZE, TextSize::Auto),
            label_color: style::color(settings, keys::LABEL_COLOR, Shade::Role(Role::Label)),
            value_show: style::flag(settings, keys::VALUE_SHOW, base.value_show),
            value_size: TextSize::read(settings, keys::VALUE_SIZE, TextSize::Auto),
            value_color: style::color(settings, keys::VALUE_COLOR, Shade::Role(Role::Value)),
            value_font: style::text(settings, keys::VALUE_FONT)
                .and_then(FontFace::parse)
                .unwrap_or(FontFace::Condensed),
            zones: ZoneSource::from_settings(settings),
            zone_colors: [
                style::color(settings, keys::WARN_COLOR, Shade::Role(Role::Caution)),
                style::color(settings, keys::DANGER_COLOR, Shade::Role(Role::Danger)),
                style::color(settings, keys::CRIT_COLOR, Shade::Role(Role::Danger)),
            ],
            crit_effect: CritEffect::read(settings, keys::CRIT_EFFECT, CritEffect::Blink),
            accent: style::color(settings, keys::ACCENT_COLOR, Shade::Role(Role::Accent)),
            track: style::color(settings, keys::TRACK_COLOR, Shade::Role(Role::Track)),
            direction: Direction::read(settings, keys::PROGRESS_DIR, Direction::LeftToRight),
            progress: ProgressLook::read(settings, keys::PROGRESS_STYLE, ProgressLook::Solid),
            layout: ProgressLayout::read(settings, keys::PROGRESS_LAYOUT, legacy_layout(settings)),
            bar_size: BarSize::read(settings, keys::BAR_SIZE, BarSize::Normal),
            corners: Corners::read(settings, keys::BAR_CORNERS, Corners::Round),
            line: LineLook::read(settings, keys::LINE_STYLE, LineLook::Line),
            line_width: LineWidth::read(settings, keys::LINE_WIDTH, LineWidth::Normal),
            area: Area::read(settings, keys::AREA, Area::Gradient),
            bars: BarsLook::read(settings, keys::BARS_STYLE, BarsLook::Full),
            graph_points,
            spatter_color: style::color(settings, keys::SPATTER_COLOR, Shade::Fixed(palette::BLOOD)),
            spatter_haze: style::flag(settings, keys::SPATTER_HAZE, true),
            spatter_rises: style::text(settings, keys::SPATTER_GROWS) == Some("rises"),
            #[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)] // clamped first
            spatter_seed: style::number(settings, keys::SPATTER_SEED)
                .map_or(1, |seed| seed.clamp(0.0, 9999.0) as u32),
            ekg_mode: EkgMode::read(settings, keys::EKG_MODE, EkgMode::Sweep),
            ekg_speed: EkgSpeed::read(settings, keys::EKG_SPEED, EkgSpeed::Normal),
            ekg_grid: style::flag(settings, keys::EKG_GRID, true),
            square_size: style::text(settings, keys::SQUARE_SIZE).and_then(SquareSize::parse),
            ekg_middle: style::text(settings, keys::EKG_POSITION) != Some("below"),
            droop: style::text(settings, keys::BAR_MOTION) == Some("droop"),
            droop_color: style::color(settings, keys::DROOP_COLOR, Shade::Fixed(palette::DROOP)),
            regen_color: style::color(settings, keys::REGEN_COLOR, Shade::Role(Role::Charge)),
            drip: style::text(settings, keys::DROOP_EDGE) == Some("drip"),
            panel: style::text(settings, keys::FRAME) == Some("panel"),
            caption_corner: style::text(settings, keys::CAPTION_AT) == Some("corner"),
            meter_icon: MeterIcon::read(style::text(settings, keys::METER_ICON)),
            meter_log: match style::text(settings, keys::METER_SCALE) {
                Some("log") => Some(true),
                Some("linear") => Some(false),
                _ => None,
            },
        }
    }

    #[must_use]
    pub fn is_graph(&self) -> bool {
        matches!(self.visual, Visual::Line | Visual::Bars)
    }

    #[must_use]
    pub fn is_meter(&self) -> bool {
        self.visual.is_meter()
    }
}

fn legacy_layout(settings: &Json) -> ProgressLayout {
    if style::text(settings, keys::PROGRESS_STYLE) == Some("fill") {
        ProgressLayout::Fill
    } else if style::text(settings, keys::PROGRESS_DIR)
        .and_then(Direction::parse)
        .is_some_and(Direction::is_vertical)
    {
        ProgressLayout::Side
    } else {
        ProgressLayout::Under
    }
}

/// Render-clock steps in one blink or pulse.
pub const EFFECT_STEPS: u8 = 8;

fn effect_strength(effect: CritEffect, step: u8) -> f32 {
    match effect {
        CritEffect::Blink if step >= EFFECT_STEPS / 2 => 0.35,
        CritEffect::Pulse => {
            let phase = f32::from(step) / f32::from(EFFECT_STEPS);
            0.45 + 0.55 * (0.5 + 0.5 * (std::f32::consts::TAU * phase).cos())
        }
        _ => 1.0,
    }
}

/// Graph sample interval in milliseconds, from per-key settings.
#[must_use]
pub fn graph_interval_ms(settings: &Json) -> u64 {
    #[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)] // clamped first
    style::number(settings, keys::GRAPH_INTERVAL)
        .map_or(1000, |ms| ms.clamp(75.0, 600_000.0) as u64)
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Band {
    #[default]
    Nominal,
    Warn,
    Danger,
    Crit,
    Absent,
}

impl Band {
    fn tag(self) -> Option<&'static str> {
        match self {
            Band::Nominal | Band::Absent => None,
            Band::Warn => Some("warn"),
            Band::Danger => Some("danger"),
            Band::Crit => Some("crit"),
        }
    }
}

impl From<Level> for Band {
    fn from(level: Level) -> Self {
        match level {
            Level::Nominal => Band::Nominal,
            Level::Warning => Band::Warn,
            Level::Danger => Band::Danger,
            Level::Critical => Band::Crit,
        }
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct Gauge<'a> {
    pub label: &'a str,
    pub value: &'a str,
    /// The panel frame's bottom line; empty for none.
    pub caption: &'a str,
    /// `0..=BAR_BUCKETS`, or `None` for a field with no range and for absent data.
    pub bucket: Option<u8>,
    pub band: Band,
    pub style: GaugeStyle,
    /// Oldest first, `0..=GRAPH_LEVELS`; `None` is a gap with no reading.
    pub history: &'a [Option<u8>],
    pub face: Option<&'a Face>,
    pub ekg: Option<Ekg>,
    pub trail: Option<Trail>,
    pub tape: Option<TapeReading>,
    pub meter: Option<meter::Reading>,
    /// The critical effect's step on the render clock; `None` holds the colour steady.
    pub effect_step: Option<u8>,
}

/// A numeric reading for the tape, in the units it is shown in.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct TapeReading {
    pub value: f64,
    /// The value between two labels on the scale.
    pub step: f64,
    pub unit: Option<&'static str>,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Trail {
    /// The fill, 0–1.
    pub fill: f32,
    /// The far end of the moving stretch, never below `fill`.
    pub lead: f32,
    pub rising: bool,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Ekg {
    /// Beats per minute. Zero is a flatline.
    pub bpm: f64,
    pub beats: f64,
    /// Seconds on the render clock: where the sweep head is.
    pub now: f64,
    pub moving: bool,
}

impl Ekg {
    fn at_rest(bpm: f64, window: f64) -> Self {
        let now = window * 0.999;
        Self {
            bpm,
            beats: now * bpm / 60.0 + 0.35,
            now,
            moving: false,
        }
    }
}

// Placed point by point rather than sampled per pixel, so the sub-pixel R spike is never missed.
const BEAT: [(f64, f64); 16] = [
    (0.0, 0.0),
    (0.06, 0.0),
    (0.08, 0.06),
    (0.10, 0.12),
    (0.12, 0.06),
    (0.14, 0.0),
    (0.20, 0.0),
    (0.22, -0.12),
    (0.25, 1.0),
    (0.28, -0.28),
    (0.31, 0.0),
    (0.40, 0.0),
    (0.43, 0.10),
    (0.47, 0.25),
    (0.51, 0.10),
    (0.55, 0.0),
];

fn ekg_points(ekg: &Ekg, t0: f64, t1: f64) -> Vec<(f64, f64)> {
    if ekg.bpm <= 0.0 || t1 <= t0 {
        return vec![(t0, 0.0), (t1, 0.0)];
    }
    let period = 60.0 / ekg.bpm;
    let squeeze = (period * 0.9 / BEAT[BEAT.len() - 1].0).min(1.0);
    let beat_at = |t: f64| ekg.beats - (ekg.now - t) / period;
    let height_at = |t: f64| {
        let beat = beat_at(t);
        let into = (beat - beat.floor()) * period / squeeze;
        BEAT.windows(2)
            .find(|pair| into >= pair[0].0 && into <= pair[1].0)
            .map_or(0.0, |pair| {
                let ((x0, y0), (x1, y1)) = (pair[0], pair[1]);
                y0 + (y1 - y0) * (into - x0) / (x1 - x0)
            })
    };
    let mut points = vec![(t0, height_at(t0))];
    #[allow(clippy::cast_possible_truncation)] // beat counts, far inside i64
    let (first, last) = (beat_at(t0).floor() as i64, beat_at(t1).floor() as i64);
    for beat in first..=last {
        #[allow(clippy::cast_precision_loss)]
        let start = ekg.now - (ekg.beats - beat as f64) * period;
        for (offset, height) in BEAT {
            let t = start + offset * squeeze;
            if t > t0 && t < t1 {
                points.push((t, height));
            }
        }
    }
    points.push((t1, height_at(t1)));
    points
}

impl<'a> Gauge<'a> {
    #[must_use]
    pub fn new(label: &'a str, value: &'a str) -> Self {
        Self {
            label,
            value,
            caption: "",
            bucket: None,
            band: Band::Nominal,
            style: GaugeStyle::default(),
            history: &[],
            face: None,
            ekg: None,
            trail: None,
            tape: None,
            meter: None,
            effect_step: None,
        }
    }

    #[must_use]
    pub fn effective_visual(&self) -> Visual {
        match self.style.visual {
            Visual::Tape if self.tape.is_none() => Visual::Plain,
            meter if meter.is_meter() && self.meter.is_none() => Visual::Plain,
            Visual::Progress | Visual::Ring | Visual::Spatter if self.bucket.is_none() => {
                Visual::Plain
            }
            Visual::Line | Visual::Bars if self.history.is_empty() => Visual::Plain,
            other => other,
        }
    }

    fn value_face(&self) -> (FontFace, bool) {
        let letters = self.value.chars().filter(|ch| ch.is_alphabetic()).count();
        if letters > 1 {
            (FontFace::Condensed, false)
        } else {
            (self.style.value_font, true)
        }
    }

    fn shows_label(&self) -> bool {
        self.style.label_show && !self.label.is_empty()
    }

    /// The label fitted in the value's font, `auto` being its slot at Auto.
    fn fitted_label(&self, auto: Slot) -> Option<fit::Fitted> {
        let s = &self.style;
        self.shows_label().then(|| {
            fit::fit_in(
                self.label,
                label::slot(s.label_size, auto, auto.width),
                s.value_font,
                false,
            )
        })
    }

    fn draw_label(
        &self,
        svg: &mut Svg,
        at: (f32, Anchor),
        baseline: f32,
        fitted: &fit::Fitted,
        halo: Option<Rgb>,
    ) {
        let s = &self.style;
        svg.text_in(
            at.0,
            baseline,
            fitted.size,
            s.label_color,
            at.1,
            &fitted.text,
            halo,
            s.value_font,
            false,
        );
    }

    fn draws_value(&self) -> bool {
        self.style.value_show
            || self.effective_visual() == Visual::Tape
            || self.effective_visual().is_meter()
            || (self.effective_visual() == Visual::Plain && self.style.visual != Visual::Spatter)
    }

    #[must_use]
    pub fn digest(&self) -> String {
        let visual = self.effective_visual();
        let mut digest = String::with_capacity(32);

        if self.draws_value() {
            digest.push_str(self.value);
        }
        if matches!(visual, Visual::Progress | Visual::Ring | Visual::Spatter) {
            if let Some(bucket) = self.bucket {
                if !digest.is_empty() {
                    digest.push(SEP);
                }
                digest.push('b');
                digest.push_str(&bucket.to_string());
            }
        }
        if let (Some(trail), Visual::Progress | Visual::Ring) = (self.trail, visual) {
            #[allow(clippy::cast_possible_truncation)] // 0..=144
            let px = |f: f32| (f.clamp(0.0, 1.0) * 144.0).round() as i32;
            digest.push(SEP);
            digest.push_str(&format!(
                "t{}:{}{}",
                px(trail.fill),
                px(trail.lead),
                if trail.rising { "+" } else { "" }
            ));
        }
        if let (Some(tape), Visual::Tape) = (self.tape, visual) {
            #[allow(clippy::cast_possible_truncation)] // a position on the scale in pixels
            let px = (tape.value / tape.step * 40.0).round() as i64;
            digest.push(SEP);
            digest.push_str(&format!("p{px}:{}", tape.step));
        }
        if visual == Visual::Ekg {
            digest.push(SEP);
            digest.push('e');
            if let Some(ekg) = self.ekg.filter(|ekg| ekg.moving) {
                #[allow(clippy::cast_possible_truncation)] // render-clock frames
                let frame = (ekg.now * 1000.0 / 75.0).round() as i64;
                digest.push_str(&format!("{frame}:{:.3}", ekg.beats));
            } else {
                digest.push_str(&format!("{:.0}", self.ekg.map_or(0.0, |ekg| ekg.bpm)));
            }
        }
        if let (Some(reading), true) = (self.meter, visual.is_meter()) {
            #[allow(clippy::cast_possible_truncation)] // a position on the scale in pixels
            let px = (reading.fraction() * 144.0).round() as i32;
            digest.push(SEP);
            digest.push_str(&format!(
                "m{px}/{}/{}/{}/{:?}",
                reading.low, reading.high, reading.log, reading.thresholds
            ));
            if let Some(frame) = reading.frame().filter(|_| visual != Visual::Pointer) {
                digest.push_str(&format!(":{frame}"));
            }
        }
        if matches!(visual, Visual::Line | Visual::Bars) {
            digest.push(SEP);
            digest.push('h');
            for sample in self.history {
                digest.push(sample.map_or('_', |level| char::from(b'0' + level.min(74))));
            }
        }
        if let Some(tag) = self.band.tag() {
            digest.push(SEP);
            digest.push('!');
            digest.push_str(tag);
            if let Some(step) = self.effect_step {
                digest.push_str(&format!(":{step}"));
            }
        }
        if self.style.panel && !self.caption.is_empty() {
            digest.push(SEP);
            digest.push_str(self.caption);
            if self.style.caption_corner {
                digest.push('^');
            }
        }
        if let Some(face) = self.face {
            let face = face.digest();
            if !face.is_empty() {
                digest.push(SEP);
                digest.push_str(&face);
            }
        }
        if self.style != GaugeStyle::from_layout(self.default_layout_for_digest()) {
            digest.push(SEP);
            digest.push('#');
            digest.push_str(&format!("{:x}", style::hash_of(&self.style)));
        }
        digest
    }

    fn default_layout_for_digest(&self) -> Layout {
        match self.style.visual {
            Visual::Progress if !self.style.value_show => Layout::Bar,
            Visual::Progress => Layout::NumberBar,
            _ => Layout::Number,
        }
    }

    #[must_use]
    pub fn render(&self, over_art: bool) -> Document {
        let plain;
        let face = match self.face {
            Some(face) => face,
            None => {
                plain = if over_art {
                    Face {
                        opacity: 0,
                        ..Face::plain()
                    }
                } else {
                    Face::plain()
                };
                &plain
            }
        };

        let mut svg = Svg::new();
        svg.face(face, face.color);

        let (value_fill, accent) = self.colours();
        let visual = self.effective_visual();
        let s = &self.style;

        let region = match visual {
            Visual::Progress if s.layout == ProgressLayout::Side => {
                Region::new(INSET, INSET, CONTENT - self.side_width() - 6.0, CONTENT)
            }
            _ => Region::new(INSET, INSET, CONTENT, CONTENT),
        };

        if s.panel && visual != Visual::Tape && !visual.is_meter() {
            self.panel(&mut svg, value_fill, accent, visual);
            if face.tinted {
                svg.dead_tint_for(face);
            }
            return svg.finish();
        }

        match visual {
            Visual::Progress => self.progress(&mut svg, accent, region),
            Visual::Ring => self.ringed(&mut svg, value_fill, accent),
            Visual::Line | Visual::Bars | Visual::Ekg => {
                self.graph(&mut svg, value_fill, accent, face);
            }
            Visual::Spatter => {
                self.spatter(&mut svg);
                self.text_stack(&mut svg, value_fill, region, None, Some(label::STANDARD));
            }
            Visual::Plain => {
                self.text_stack(&mut svg, value_fill, region, None, Some(label::STANDARD));
            }
            Visual::Tape => self.tape(&mut svg, value_fill, accent),
            Visual::Vu | Visual::Led | Visual::Pointer | Visual::Rings => {
                self.meter(&mut svg, value_fill, accent);
            }
        }

        if face.tinted {
            svg.dead_tint_for(face);
        }
        svg.finish()
    }

    /// Lays out the label around art that holds its own value and stands `natural` px tall at most;
    /// the art takes the rows left, `margin` from a key edge with nothing beside it.
    fn around_art(&self, natural: f32, margin: f32) -> Readout {
        let s = &self.style;
        let at = Self::aligned(s.align(), Region::new(INSET, 0.0, CONTENT, SIZE));
        let Some(fitted) = self.fitted_label(label::standard(CONTENT)) else {
            return Readout {
                at,
                label: None,
                value: None,
                art: (margin, SIZE - margin),
            };
        };
        let h = fitted.size * CAP;
        let (baseline, art) = match s.label_pos {
            LabelPos::Top => (INSET + h, (INSET + h + STACK_GAP, SIZE - margin)),
            LabelPos::BottomEdge => (SIZE - INSET, (margin, SIZE - INSET - h - STACK_GAP)),
            LabelPos::Above | LabelPos::Bottom => {
                let room = CONTENT - h - STACK_GAP;
                let tall = (room * HUG_SHARE).min(natural);
                let top = INSET + (room - tall) / 2.0;
                if s.label_pos == LabelPos::Above {
                    let baseline = top + h;
                    (
                        baseline,
                        (baseline + STACK_GAP, baseline + STACK_GAP + tall),
                    )
                } else {
                    (top + tall + STACK_GAP + h, (top, top + tall))
                }
            }
        };
        Readout {
            at,
            label: Some((fitted, baseline)),
            value: None,
            art,
        }
    }

    /// Lays out the label and, with `value` naming its Auto size, the value as text; the art takes
    /// the rows left, at least `min_art` tall and `margin` from a key edge with nothing beside it.
    fn readout(&self, value: Option<TextSize>, min_art: f32, margin: f32) -> Readout {
        #[derive(Clone, Copy)]
        enum Item {
            Label,
            Value,
        }
        let s = &self.style;
        let label = self.fitted_label(label::standard(CONTENT));
        let label_h = label.as_ref().map_or(0.0, |fitted| fitted.size * CAP);
        let (face, tabular) = self.value_face();
        let value = value.filter(|_| !self.value.is_empty()).map(|auto| {
            let slot = value_slot(auto.or(s.value_size), CONTENT, true);
            let above_art = if label.is_some() {
                label_h + STACK_GAP
            } else {
                0.0
            };
            let room = (CONTENT - min_art - STACK_GAP - above_art) / face.cap_height();
            let most = ((room / 0.5).floor() * 0.5).max(8.0);
            let slot = Slot::new(slot.width, slot.nominal.min(most), slot.min.min(most));
            fit::fit_in(self.value, slot, face, tabular)
        });
        let height = |item: Item| match item {
            Item::Label => label.as_ref().map(|_| label_h),
            Item::Value => value.as_ref().map(|fitted| fitted.size * face.cap_height()),
        };
        // `up` lists items from the bottom row upward; with no value, above and bottom keep to an edge.
        let (down, up): (&[Item], &[Item]) = match (s.label_pos, value.is_some()) {
            (LabelPos::Top, _) | (LabelPos::Above, false) => (&[Item::Label, Item::Value], &[]),
            (LabelPos::Bottom, true) => (&[Item::Value, Item::Label], &[]),
            (LabelPos::Above, true) => (&[], &[Item::Value, Item::Label]),
            (LabelPos::BottomEdge | LabelPos::Bottom, _) => (&[Item::Value], &[Item::Label]),
        };
        let mut baselines = [None, None];
        let (mut top, mut bottom) = (None::<f32>, None::<f32>);
        for &item in down {
            if let Some(h) = height(item) {
                let baseline = top.unwrap_or(INSET) + h;
                baselines[item as usize] = Some(baseline);
                top = Some(baseline + STACK_GAP);
            }
        }
        for &item in up {
            if let Some(h) = height(item) {
                let baseline = bottom.unwrap_or(SIZE - INSET);
                baselines[item as usize] = Some(baseline);
                bottom = Some(baseline - h - STACK_GAP);
            }
        }
        Readout {
            at: Self::aligned(s.align(), Region::new(INSET, 0.0, CONTENT, SIZE)),
            label: label.zip(baselines[Item::Label as usize]),
            value: value.zip(baselines[Item::Value as usize]),
            art: (top.unwrap_or(margin), bottom.unwrap_or(SIZE - margin)),
        }
    }

    fn draw_readout(&self, svg: &mut Svg, readout: &Readout, value_fill: Rgb, halo: Option<Rgb>) {
        if let Some((fitted, baseline)) = &readout.label {
            self.draw_label(svg, readout.at, *baseline, fitted, halo);
        }
        if let Some((fitted, baseline)) = &readout.value {
            let (face, tabular) = self.value_face();
            svg.text_in(
                readout.at.0,
                *baseline,
                fitted.size,
                value_fill,
                readout.at.1,
                &fitted.text,
                halo,
                face,
                tabular,
            );
        }
    }

    fn meter(&self, svg: &mut Svg, value_fill: Rgb, accent: Rgb) {
        let Some(reading) = self.meter else {
            return;
        };
        let s = &self.style;
        let look = meter::Look {
            value: self.value,
            value_size: (s.value_size != TextSize::Auto)
                .then(|| value_slot(s.value_size, CONTENT, true).nominal),
            label_color: s.label_color,
            value_color: value_fill,
            accent,
            zones: [
                s.accent,
                s.zone_colors[0],
                s.zone_colors[1],
                s.zone_colors[2],
            ],
            track: s.track,
            font: self.value_face().0,
            icon: s.meter_icon,
        };
        let rows = meter::rows(s.visual, &reading, &look);
        let readout = self.around_art(rows.1 - rows.0, BEZEL);
        fit_body(svg, rows, readout.art, |svg| match s.visual {
            Visual::Vu => meter::vu(svg, &reading, &look),
            Visual::Led => meter::led(svg, &reading, &look),
            Visual::Pointer => meter::pointer(svg, &reading, &look),
            _ => meter::rings(svg, &reading, &look),
        });
        self.draw_readout(svg, &readout, value_fill, None);
    }

    fn tape(&self, svg: &mut Svg, value_fill: Rgb, accent: Rgb) {
        let theme = Theme::current();
        let Some(reading) = self.tape else {
            return;
        };
        let s = &self.style;
        let rows = super::tape::ROWS;
        let readout = self.around_art(rows.1 - rows.0, INSET);
        #[allow(clippy::cast_possible_truncation)] // a reading drawn in pixels
        let (value, step) = (reading.value as f32, reading.step as f32);
        fit_body(svg, rows, readout.art, |svg| {
            super::tape::draw(
                svg,
                &super::tape::Tape {
                    value,
                    step,
                    shown: self.value,
                    unit: reading.unit.filter(|unit| !self.value.contains(unit)),
                    color: accent,
                    value_color: value_fill,
                    scale_color: theme.get(Role::Face).mix(s.label_color, 0.75),
                    font: self.value_face().0,
                    mark: super::tape::Mark::None,
                    label: &|at| super::tape::scale_text(at, step),
                },
            );
        });
        self.draw_readout(svg, &readout, value_fill, None);
    }

    fn ringed(&self, svg: &mut Svg, value_fill: Rgb, accent: Rgb) {
        let readout = self.around_art(f32::INFINITY, INSET);
        let (top, bottom) = readout.art;
        let cy = (top + bottom) / 2.0;
        let radius = (bottom - top).min(CONTENT) / 2.0 - RING_STROKE / 2.0;
        self.ring(svg, accent, cy, radius);
        if self.draws_value() {
            self.ring_value(svg, value_fill, cy, radius);
        }
        self.draw_readout(svg, &readout, value_fill, None);
    }

    fn ring_value(&self, svg: &mut Svg, value_fill: Rgb, cy: f32, radius: f32) {
        let s = &self.style;
        let (face, tabular) = self.value_face();
        let width = 2.0 * radius * RING_INNER;
        let slot = value_slot(s.value_size, width, false);
        let tallest = width * 0.7 / face.cap_height();
        let slot = Slot::new(width, slot.nominal.min(tallest), RING_VALUE_MIN);
        let fitted = fit::fit_in(self.value, slot, face, tabular);
        svg.text_in(
            72.0,
            cy + fitted.size * face.cap_height() / 2.0,
            fitted.size,
            value_fill,
            Anchor::Middle,
            &fitted.text,
            None,
            face,
            tabular,
        );
    }

    fn panel(&self, svg: &mut Svg, value_fill: Rgb, accent: Rgb, visual: Visual) {
        const DARK: Rgb = Rgb(0x07, 0x0d, 0x18);
        let s = &self.style;
        let below = s.label_pos.is_bottom();
        let (mut top, mut floor) = (14.0, 130.0);
        if let Some(fitted) = self.fitted_label(label::standard(label::SPOT_WIDTH)) {
            let baseline = if below {
                SIZE - label::SPOT_X
            } else {
                label::spot_baseline(fitted.size)
            };
            let align = s.label_align.unwrap_or(LabelAlign::Left);
            let at = Self::aligned(
                align,
                Region::new(label::SPOT_X, 0.0, label::SPOT_WIDTH, SIZE),
            );
            self.draw_label(svg, at, baseline, &fitted, None);
            let width = s.value_font.width(&fitted.text, fitted.size);
            let start = match at.1 {
                Anchor::Start => at.0,
                Anchor::Middle => at.0 - width / 2.0,
                Anchor::End => at.0 - width,
            };
            let rule_y = n(baseline - fitted.size * CAP * 0.4);
            for (from, to) in [(12.0, start - 6.0), (start + width + 6.0, 132.0)] {
                if to - from > 8.0 {
                    svg.raw(&format!(
                        r#"<path d="M{} {rule_y}H{}" stroke="{}" stroke-width="1.5" stroke-linecap="round" opacity="0.7"/>"#,
                        n(from),
                        n(to),
                        s.label_color
                    ));
                }
            }
            if below {
                floor = baseline - fitted.size * CAP - 9.0;
            } else {
                top = baseline + 9.0;
            }
        }
        let bar = visual == Visual::Progress && self.bucket.is_some();
        let corner = s.caption_corner && !bar && !self.caption.is_empty() && floor >= 130.0;
        let (y, h) = (top, if corner { 110.0 } else { floor } - top);
        svg.raw(&format!(
            r#"<rect x="12" y="{}" width="120" height="{}" rx="6" fill="{DARK}" stroke="{}" stroke-width="1.5"/>"#,
            n(y),
            n(h),
            accent.mix(DARK, 0.6)
        ));
        let foot = if bar {
            let fill =
                f32::from(self.bucket.unwrap_or(0).min(BAR_BUCKETS)) / f32::from(BAR_BUCKETS);
            let bar_y = y + h - 14.0;
            svg.rect(22.0, bar_y, 100.0, 6.0, 3.0, &s.track.to_string(), 1.0);
            svg.rect(
                22.0,
                bar_y,
                100.0 * fill,
                6.0,
                3.0,
                &accent.to_string(),
                1.0,
            );
            16.0
        } else if corner {
            let fitted = super::fit::fit(self.caption, super::fit::Slot::new(100.0, 20.0, 11.0));
            svg.text(
                132.0,
                131.0,
                fitted.size,
                s.label_color,
                Anchor::End,
                &fitted.text,
                None,
            );
            0.0
        } else if !self.caption.is_empty() {
            let fitted = super::fit::fit(self.caption, super::fit::Slot::new(100.0, 13.0, 9.0));
            svg.text(
                72.0,
                y + h - 9.0,
                fitted.size,
                s.label_color,
                Anchor::Middle,
                &fitted.text,
                None,
            );
            18.0
        } else {
            0.0
        };
        if s.value_show || !bar {
            let (face, tabular) = self.value_face();
            let room = h - foot;
            let size = (room * 0.5).min(34.0);
            let fitted = super::fit::fit_in(
                self.value,
                super::fit::Slot::new(100.0, size, 12.0),
                face,
                tabular,
            );
            svg.text_in(
                72.0,
                y + room / 2.0 + fitted.size * 0.36 + if foot > 0.0 { 3.0 } else { 0.0 },
                fitted.size,
                value_fill,
                Anchor::Middle,
                &fitted.text,
                None,
                face,
                tabular,
            );
        }
    }

    fn colours(&self) -> (Rgb, Rgb) {
        let theme = Theme::current();
        let s = &self.style;
        if self.band != Band::Absent && self.trail.is_some_and(|trail| trail.rising) {
            return (s.value_color, s.regen_color);
        }
        let zone = match self.band {
            Band::Absent => return (theme.get(Role::Absent), theme.get(Role::Absent)),
            Band::Nominal => return (s.value_color, s.accent),
            Band::Warn => s.zone_colors[0],
            Band::Danger => s.zone_colors[1],
            Band::Crit => self.effect_step.map_or(s.zone_colors[2], |step| {
                let behind = self
                    .face
                    .map_or_else(|| theme.get(Role::Face), |face| face.color);
                behind.mix(s.zone_colors[2], effect_strength(s.crit_effect, step))
            }),
        };
        (zone, zone)
    }

    fn text_stack(
        &self,
        svg: &mut Svg,
        value_fill: Rgb,
        region: Region,
        reserve: Option<(f32, bool)>,
        label_auto: Option<(f32, f32)>,
    ) -> f32 {
        let stack = self.stack(region, reserve, label_auto);
        self.draw_stack(svg, &stack, value_fill);
        stack.reserved_at
    }

    /// Places the label, the value and a reserved band of `reserve`'s height in `region`.
    fn stack(
        &self,
        region: Region,
        reserve: Option<(f32, bool)>,
        label_auto: Option<(f32, f32)>,
    ) -> Stack {
        let s = &self.style;
        let mut placed = Vec::with_capacity(2);
        let mut label = label_auto
            .and_then(|(nominal, min)| self.fitted_label(Slot::new(region.w, nominal, min)));
        let label_face = (s.value_font, false);

        let mut region = region;
        let pinned = matches!(s.label_pos, LabelPos::Top | LabelPos::BottomEdge)
            .then(|| label.take())
            .flatten();
        if let Some(pinned) = pinned {
            let height = pinned.size * CAP;
            let top = s.label_pos == LabelPos::Top;
            let baseline = if top {
                region.y + height
            } else {
                region.bottom()
            };
            placed.push(Placed {
                text: pinned,
                face: label_face,
                at: Self::aligned(s.align(), region),
                baseline,
                cap: CAP,
                is_label: true,
            });
            region = Region::new(
                region.x,
                if top {
                    region.y + height + STACK_GAP
                } else {
                    region.y
                },
                region.w,
                region.h - height - STACK_GAP,
            );
        }

        let value = self.draws_value().then(|| {
            fit::fit_in(
                self.value,
                value_slot(s.value_size, region.w, reserve.is_some()),
                self.value_face().0,
                self.value_face().1,
            )
        });

        type Item = (Option<(fit::Fitted, (FontFace, bool), bool)>, f32);
        let mut items: Vec<Item> = Vec::with_capacity(3);
        let mut label_item = label.map(|label| {
            let h = label.size * label_face.0.cap_height();
            (Some((label, label_face, true)), h)
        });
        if let Some((height, true)) = reserve {
            items.push((None, height));
        }
        if !s.label_pos.is_bottom() {
            items.extend(label_item.take());
        }
        if let Some(value) = value {
            let face = self.value_face();
            let h = value.size * face.0.cap_height();
            items.push((Some((value, face, false)), h));
        }
        if let Some((height, false)) = reserve {
            items.push((None, height));
        }
        items.extend(label_item);

        #[allow(clippy::cast_precision_loss)] // at most three items
        let total: f32 = items.iter().map(|(_, h)| h).sum::<f32>()
            + STACK_GAP * (items.len().saturating_sub(1)) as f32;
        let mut y = region.y + ((region.h - total) / 2.0).max(0.0);
        let mut reserved_at = y;
        for (text, h) in items {
            match text {
                Some((text, face, is_label)) => placed.push(Placed {
                    text,
                    face,
                    at: Self::aligned(s.align(), region),
                    baseline: y + h,
                    cap: face.0.cap_height(),
                    is_label,
                }),
                None => reserved_at = y,
            }
            y += h + STACK_GAP;
        }
        Stack {
            placed,
            reserved_at,
        }
    }

    fn draw_stack(&self, svg: &mut Svg, stack: &Stack, value_fill: Rgb) {
        for item in &stack.placed {
            let colour = if item.is_label {
                self.style.label_color
            } else {
                value_fill
            };
            svg.text_in(
                item.at.0,
                item.baseline,
                item.text.size,
                colour,
                item.at.1,
                &item.text.text,
                None,
                item.face.0,
                item.face.1,
            );
        }
    }

    fn side_width(&self) -> f32 {
        match self.style.bar_size {
            BarSize::Thin => 8.0,
            BarSize::Normal => 18.0,
            BarSize::Thick => 26.0,
        }
    }

    fn fraction(&self) -> f32 {
        match (self.trail, self.bucket) {
            (Some(trail), Some(_)) => trail.fill.clamp(0.0, 1.0),
            _ => f32::from(self.bucket.unwrap_or(0).min(BAR_BUCKETS)) / f32::from(BAR_BUCKETS),
        }
    }

    fn lead(&self) -> Option<(f32, Rgb)> {
        let trail = self.trail.filter(|_| self.bucket.is_some())?;
        let lead = trail.lead.clamp(0.0, 1.0);
        (lead > trail.fill + 0.002).then(|| {
            let colour = if trail.rising {
                self.style.regen_color.mix(Rgb(0xff, 0xff, 0xff), 0.45)
            } else {
                self.style.droop_color
            };
            (lead, colour)
        })
    }

    fn progress(&self, svg: &mut Svg, accent: Rgb, region: Region) {
        let s = &self.style;
        let fraction = self.fraction();
        let value_fill = self.colours().0;
        let across = match s.direction {
            Direction::RightToLeft => Direction::RightToLeft,
            _ => Direction::LeftToRight,
        };
        let up = match s.direction {
            Direction::TopToBottom => Direction::TopToBottom,
            _ => Direction::BottomToTop,
        };

        match s.layout {
            ProgressLayout::Fill => {
                let tank = Region::new(BEZEL, BEZEL, SIZE - 2.0 * BEZEL, SIZE - 2.0 * BEZEL);
                let stack = self.stack(region, None, Some(label::STANDARD));
                let holes: Vec<_> = stack.placed.iter().map(Placed::bounds).collect();
                svg.begin_bezel_clip();
                self.tank(svg, tank, accent, fraction, &holes);
                svg.end_clip();
                self.draw_stack(svg, &stack, value_fill);
            }
            ProgressLayout::Frame => {
                let width = match s.bar_size {
                    BarSize::Thin => 3.0,
                    BarSize::Normal => 5.0,
                    BarSize::Thick => 8.0,
                };
                self.frame(svg, width, accent, fraction);
                self.text_stack(svg, value_fill, region, None, Some(label::STANDARD));
            }
            ProgressLayout::Side => {
                let width = self.side_width();
                let column = Region::new(SIZE - INSET - width, INSET, width, CONTENT);
                self.bar(svg, column, fraction, accent, up);
                self.text_stack(svg, value_fill, region, None, Some(label::STANDARD));
            }
            ProgressLayout::Edge => {
                let height = match s.bar_size {
                    BarSize::Thin => 4.0,
                    BarSize::Normal => 6.0,
                    BarSize::Thick => 10.0,
                };
                let strip = Region::new(INSET, SIZE - BEZEL - 6.0 - height, CONTENT, height);
                self.bar(svg, strip, fraction, accent, across);
                let above = Region::new(region.x, region.y, region.w, strip.y - region.y - 4.0);
                self.text_stack(svg, value_fill, above, None, Some(label::STANDARD));
            }
            ProgressLayout::Under | ProgressLayout::Over => {
                let alone = !self.draws_value() && !self.shows_label();
                let thickness = match (s.bar_size, alone) {
                    (BarSize::Thin, _) => 8.0,
                    (BarSize::Normal, false) => 18.0,
                    (BarSize::Normal, true) => 30.0,
                    (BarSize::Thick, _) => 30.0,
                };
                let top = self.text_stack(
                    svg,
                    value_fill,
                    region,
                    Some((thickness, s.layout == ProgressLayout::Over)),
                    Some(label::STANDARD),
                );
                self.bar(
                    svg,
                    Region::new(INSET, top, CONTENT, thickness),
                    fraction,
                    accent,
                    across,
                );
            }
        }
    }

    /// The tank behind the text; its edge line breaks around each of `holes`.
    fn tank(
        &self,
        svg: &mut Svg,
        tank: Region,
        accent: Rgb,
        fraction: f32,
        holes: &[(f32, f32, f32, f32)],
    ) {
        let s = &self.style;
        let fill = accent.to_string();
        let (x, y, w, h, edge) = directional(tank, s.direction, fraction);

        if let ProgressLook::Segments | ProgressLook::Fine = s.progress {
            let count = s.square_size.map_or(
                if s.progress == ProgressLook::Fine {
                    14
                } else {
                    8
                },
                SquareSize::tank_grid,
            );
            let gap = if count >= 12 { 2.0 } else { 3.0 };
            #[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)] // 0..=count
            let lit = (fraction * f32::from(count)).round() as u8;
            #[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)] // 0..=count
            let lead = self.lead().map(|(lead, colour)| {
                ((lead * f32::from(count)).round() as u8, colour.to_string())
            });
            let cell_w = (tank.w - gap * f32::from(count - 1)) / f32::from(count);
            let cell_h = (tank.h - gap * f32::from(count - 1)) / f32::from(count);
            let track = s.track.to_string();
            for row in 0..count {
                for column in 0..count {
                    let step = match s.direction {
                        Direction::BottomToTop => count - 1 - row,
                        Direction::TopToBottom => row,
                        Direction::RightToLeft => count - 1 - column,
                        Direction::LeftToRight => column,
                    };
                    let (colour, opacity) = match &lead {
                        _ if step < lit => (fill.as_str(), 0.55),
                        Some((lead, colour)) if step < *lead => (colour.as_str(), 0.55),
                        _ => (track.as_str(), 0.6),
                    };
                    svg.rect(
                        tank.x + f32::from(column) * (cell_w + gap),
                        tank.y + f32::from(row) * (cell_h + gap),
                        cell_w,
                        cell_h,
                        2.0,
                        colour,
                        opacity,
                    );
                }
            }
            return;
        }

        if let Some((lead, colour)) = self.lead() {
            let (lx, ly, lw, lh) = span(tank, s.direction, fraction, lead);
            svg.rect(lx, ly, lw, lh, 0.0, &colour.to_string(), 0.4);
        }
        match s.progress {
            ProgressLook::Gradient => {
                self.gradient_def(svg, accent, s.direction, 0.08, 0.5);
                svg.rect(x, y, w, h, 0.0, "url(#progress)", 1.0);
            }
            ProgressLook::Outline => {
                svg.rect(x, y, w, h, 0.0, &fill, 0.12);
                if w > 0.0 && h > 0.0 {
                    svg.raw(&format!(
                        r#"<rect x="{}" y="{}" width="{}" height="{}" fill="none" stroke="{fill}" stroke-opacity="0.8" stroke-width="3"/>"#,
                        n(x + 1.5),
                        n(y + 1.5),
                        n((w - 3.0).max(0.0)),
                        n((h - 3.0).max(0.0))
                    ));
                }
            }
            ProgressLook::Glow => {
                svg.rect(x, y, w, h, 0.0, &fill, 0.26);
                if fraction > 0.0 && fraction < 1.0 {
                    svg.define(
                        r#"<filter id="tankglow" x="-50%" y="-50%" width="200%" height="200%"><feGaussianBlur stdDeviation="5"/></filter>"#,
                    );
                    let (ex, ey, ew, eh) = edge;
                    svg.raw(&format!(
                        r#"<rect x="{}" y="{}" width="{}" height="{}" fill="{fill}" filter="url(#tankglow)"/>"#,
                        n(ex - 4.0),
                        n(ey - 4.0),
                        n(ew + 8.0),
                        n(eh + 8.0)
                    ));
                }
            }
            _ => svg.rect(x, y, w, h, 0.0, &fill, 0.32),
        }
        if fraction > 0.0 && fraction < 1.0 && s.progress != ProgressLook::Outline {
            for (ex, ey, ew, eh) in broken(edge, holes, 4.0) {
                svg.rect(ex, ey, ew, eh, 0.0, &fill, 1.0);
            }
        }
        self.drips(svg, tank, s.direction, fraction, 0.55);
    }

    fn gradient_def(&self, svg: &mut Svg, colour: Rgb, direction: Direction, start: f32, end: f32) {
        let (x1, y1, x2, y2) = match direction {
            Direction::RightToLeft => (1, 0, 0, 0),
            Direction::BottomToTop => (0, 1, 0, 0),
            Direction::TopToBottom => (0, 0, 0, 1),
            Direction::LeftToRight => (0, 0, 1, 0),
        };
        svg.define(&format!(
            r#"<linearGradient id="progress" x1="{x1}" y1="{y1}" x2="{x2}" y2="{y2}"><stop offset="0" stop-color="{colour}" stop-opacity="{start}"/><stop offset="1" stop-color="{colour}" stop-opacity="{end}"/></linearGradient>"#
        ));
    }

    fn bar(&self, svg: &mut Svg, area: Region, fraction: f32, accent: Rgb, direction: Direction) {
        let s = &self.style;
        let track = s.track.to_string();
        let fill = accent.to_string();
        let vertical = direction.is_vertical();
        let thickness = if vertical { area.w } else { area.h };
        let radius = match s.corners {
            Corners::Square => 0.0,
            Corners::Round => (thickness / 2.0).min(4.0),
        };
        let lead = self.lead();
        let lead_fill = lead.map_or_else(String::new, |(_, colour)| colour.to_string());

        match s.progress {
            ProgressLook::Segments | ProgressLook::Fine => {
                let count = s.square_size.map_or(
                    if s.progress == ProgressLook::Fine {
                        20
                    } else {
                        10
                    },
                    SquareSize::bar_count,
                );
                let gap = if count >= 16 { 2.0 } else { 3.0 };
                #[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)] // 0..=count
                let lit = (fraction * f32::from(count)).round() as u8;
                #[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)] // 0..=count
                let lead_lit = lead.map_or(0, |(lead, _)| (lead * f32::from(count)).round() as u8);
                let along = if vertical { area.h } else { area.w };
                let cell = (along - gap * f32::from(count - 1)) / f32::from(count);
                for index in 0..count {
                    let offset = f32::from(index) * (cell + gap);
                    let (x, y, w, h) = match direction {
                        Direction::RightToLeft => {
                            (area.right() - offset - cell, area.y, cell, area.h)
                        }
                        Direction::BottomToTop => {
                            (area.x, area.bottom() - offset - cell, area.w, cell)
                        }
                        Direction::TopToBottom => (area.x, area.y + offset, area.w, cell),
                        Direction::LeftToRight => (area.x + offset, area.y, cell, area.h),
                    };
                    let colour = if index < lit {
                        &fill
                    } else if index < lead_lit {
                        &lead_fill
                    } else {
                        &track
                    };
                    svg.rect(x, y, w, h, radius.min(2.0), colour, 1.0);
                }
            }
            ProgressLook::Outline => {
                svg.raw(&format!(
                    r#"<rect x="{}" y="{}" width="{}" height="{}" rx="{}" fill="none" stroke="{fill}" stroke-opacity="0.55" stroke-width="2"/>"#,
                    n(area.x + 1.0),
                    n(area.y + 1.0),
                    n(area.w - 2.0),
                    n(area.h - 2.0),
                    n(radius)
                ));
                let inner = area.inset(if thickness > 8.0 { 4.0 } else { 2.0 });
                if let Some((lead, _)) = lead {
                    let (x, y, w, h) = span(inner, direction, fraction, lead);
                    svg.rect(x, y, w, h, (radius - 2.0).max(0.0), &lead_fill, 0.85);
                }
                let (x, y, w, h, _) = directional(inner, direction, fraction);
                svg.rect(x, y, w, h, (radius - 2.0).max(0.0), &fill, 1.0);
                self.drips(svg, inner, direction, fraction, 0.85);
            }
            _ => {
                svg.rect(area.x, area.y, area.w, area.h, radius, &track, 1.0);
                let inner = if thickness > 8.0 {
                    area.inset(3.0)
                } else {
                    area
                };
                if let Some((lead, _)) = lead {
                    let (x, y, w, h) = span(inner, direction, fraction, lead);
                    svg.rect(x, y, w, h, (radius - 1.0).max(0.0), &lead_fill, 0.85);
                }
                let (x, y, w, h, _) = directional(inner, direction, fraction);
                if s.progress == ProgressLook::Glow {
                    svg.define(
                        r#"<filter id="barglow" x="-30%" y="-80%" width="160%" height="260%"><feGaussianBlur stdDeviation="4"/></filter>"#,
                    );
                    svg.raw(&format!(
                        r#"<rect x="{}" y="{}" width="{}" height="{}" fill="{fill}" filter="url(#barglow)"/>"#,
                        n(x),
                        n(y),
                        n(w),
                        n(h)
                    ));
                }
                let paint = if s.progress == ProgressLook::Gradient {
                    self.gradient_def(svg, accent, direction, 0.25, 1.0);
                    "url(#progress)".to_owned()
                } else {
                    fill.clone() // clone: one short colour string per paint
                };
                svg.rect(x, y, w, h, (radius - 1.0).max(0.0), &paint, 1.0);
                self.drips(svg, inner, direction, fraction, 0.85);
            }
        }
    }

    fn drips(
        &self,
        svg: &mut Svg,
        area: Region,
        direction: Direction,
        fraction: f32,
        opacity: f32,
    ) {
        if !self.style.drip || self.trail.is_some_and(|trail| trail.rising) {
            return;
        }
        let Some((lead, colour)) = self.lead() else {
            return;
        };
        let vertical = direction.is_vertical();
        let (along, across) = if vertical {
            (area.h, area.w)
        } else {
            (area.w, area.h)
        };
        let (x, y, w, h, _) = directional(area, direction, fraction);
        let (edge, room) = match direction {
            Direction::LeftToRight => (x + w, w),
            Direction::RightToLeft => (x, w),
            Direction::BottomToTop => (y, h),
            Direction::TopToBottom => (y + h, h),
        };
        let stretch = (lead - fraction) * along;
        let longest = (across * 0.22).max(along * 0.1).clamp(6.0, 26.0).min(room);
        if longest < 1.5 {
            return;
        }
        let reach = longest * (0.35 + 0.65 * (stretch / longest).min(1.0));

        const SHAPES: [(f32, f32, f32); 6] = [
            (0.10, 0.70, 0.95),
            (-0.12, 0.55, 0.45),
            (0.05, 0.80, 0.70),
            (-0.08, 0.60, 1.00),
            (0.12, 0.65, 0.35),
            (0.00, 0.75, 0.60),
        ];
        #[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)] // a handful
        let count = ((across / 14.0).round() as usize).clamp(2, SHAPES.len());
        #[allow(clippy::cast_precision_loss)]
        let slot = across / count as f32;
        let start = if vertical { area.x } else { area.y };

        let at = |u: f32, v: f32| -> (f32, f32) {
            match direction {
                Direction::LeftToRight => (edge - u, v),
                Direction::RightToLeft => (edge + u, v),
                Direction::BottomToTop => (v, edge + u),
                Direction::TopToBottom => (v, edge - u),
            }
        };
        let mut path = String::new();
        for (index, (shift, width, length)) in SHAPES.iter().take(count).enumerate() {
            #[allow(clippy::cast_precision_loss)]
            let centre = start + slot * (index as f32 + 0.5 + shift);
            let half = slot * width / 2.0;
            let length = (reach * length).max(half + 1.0);
            let (v0, v1) = (centre - half, centre + half);
            let neck = length - half;
            let bulge = length + half * 0.33;
            let points = [
                at(-1.0, v0),
                at(neck, v0),
                at(bulge, v0),
                at(bulge, v1),
                at(neck, v1),
                at(-1.0, v1),
            ];
            path.push_str(&format!(
                "M{} {}L{} {}C{} {} {} {} {} {}L{} {}Z",
                n(points[0].0),
                n(points[0].1),
                n(points[1].0),
                n(points[1].1),
                n(points[2].0),
                n(points[2].1),
                n(points[3].0),
                n(points[3].1),
                n(points[4].0),
                n(points[4].1),
                n(points[5].0),
                n(points[5].1)
            ));
        }
        svg.raw(&format!(
            r#"<path d="{path}" fill="{colour}" fill-opacity="{}"/>"#,
            n(opacity)
        ));
    }

    fn frame(&self, svg: &mut Svg, width: f32, accent: Rgb, fraction: f32) {
        let s = &self.style;
        let reverse = s.direction == Direction::RightToLeft;
        svg.ring(width, s.track, 1.0, None, None);
        if reverse {
            svg.raw(r#"<g transform="matrix(-1 0 0 1 144 0)">"#);
        }
        let ticks = match s.progress {
            ProgressLook::Segments => Some(20u8),
            ProgressLook::Fine => Some(40u8),
            _ => None,
        };
        let lead = self.lead();
        match ticks {
            Some(count) => {
                #[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)] // 0..=count
                let lit = (fraction * f32::from(count)).round() as u8;
                let pitch = 1.0 / f32::from(count);
                if let Some((lead, colour)) = lead {
                    #[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)] // 0..=count
                    let lead_lit = (lead * f32::from(count)).round() as u8;
                    for index in lit..lead_lit {
                        svg.ring_from_top(
                            width,
                            colour,
                            0.85,
                            f32::from(index) * pitch,
                            pitch * 0.6,
                            None,
                        );
                    }
                }
                for index in 0..lit {
                    svg.ring_from_top(
                        width,
                        accent,
                        1.0,
                        f32::from(index) * pitch,
                        pitch * 0.6,
                        None,
                    );
                }
            }
            None if fraction > 0.0 || lead.is_some() => {
                if let Some((lead, colour)) = lead {
                    svg.ring_from_top(width, colour, 0.85, fraction, lead - fraction, None);
                }
                if s.progress == ProgressLook::Glow {
                    svg.define(
                        r#"<filter id="frameglow" x="-20%" y="-20%" width="140%" height="140%"><feGaussianBlur stdDeviation="4"/></filter>"#,
                    );
                    svg.ring_from_top(width + 4.0, accent, 0.8, 0.0, fraction, Some("frameglow"));
                }
                let opacity = if s.progress == ProgressLook::Gradient {
                    0.85
                } else {
                    1.0
                };
                svg.ring_from_top(width, accent, opacity, 0.0, fraction, None);
            }
            None => {}
        }
        if reverse {
            svg.end_clip();
        }
    }

    fn ring(&self, svg: &mut Svg, accent: Rgb, cy: f32, radius: f32) {
        let circumference = 2.0 * std::f32::consts::PI * radius;
        let fraction = self.fraction();
        let track = self.style.track;
        let at = n(cy);
        let circle = |stroke: Rgb, width: f32, dash: &str, extra: &str| {
            format!(
                r#"<circle cx="72" cy="{at}" r="{}" fill="none" stroke="{stroke}" stroke-width="{}"{dash}{extra} transform="rotate(-90 72 {at})"/>"#,
                n(radius),
                n(width)
            )
        };

        let ticks = match self.style.progress {
            ProgressLook::Segments => Some(BAR_BUCKETS),
            ProgressLook::Fine => Some(BAR_BUCKETS * 2),
            _ => None,
        };
        if let Some(count) = ticks {
            let pitch = circumference / f32::from(count);
            let tick = pitch * 0.62;
            #[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)] // 0..=count
            let lit = (fraction * f32::from(count)).round() as u8;
            let ticks = format!(r#" stroke-dasharray="{} {}""#, n(tick), n(pitch - tick));
            svg.raw(&circle(track, RING_STROKE, &ticks, ""));
            if let Some((lead, colour)) = self.lead() {
                #[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)] // 0..=count
                let lead_lit = (lead * f32::from(count)).round() as u8;
                if lead_lit > lit {
                    let mut pattern = String::new();
                    for _ in 0..lead_lit {
                        pattern.push_str(&format!("{} {} ", n(tick), n(pitch - tick)));
                    }
                    pattern.push_str(&format!("0 {}", n(circumference)));
                    svg.raw(&circle(
                        colour,
                        RING_STROKE,
                        &format!(r#" stroke-dasharray="{pattern}""#),
                        "",
                    ));
                }
            }
            if lit > 0 {
                let mut pattern = String::new();
                for _ in 0..lit {
                    pattern.push_str(&format!("{} {} ", n(tick), n(pitch - tick)));
                }
                pattern.push_str(&format!("0 {}", n(circumference)));
                svg.raw(&circle(
                    accent,
                    RING_STROKE,
                    &format!(r#" stroke-dasharray="{pattern}""#),
                    "",
                ));
            }
            return;
        }

        if self.style.progress == ProgressLook::Outline {
            for radius in [radius - RING_STROKE / 2.0, radius + RING_STROKE / 2.0] {
                svg.raw(&format!(
                    r#"<circle cx="72" cy="{}" r="{}" fill="none" stroke="{accent}" stroke-opacity="0.45" stroke-width="1.5"/>"#,
                    n(cy),
                    n(radius)
                ));
            }
        } else {
            svg.raw(&circle(track, RING_STROKE, "", ""));
        }
        let cap = if self.style.corners == Corners::Square {
            ""
        } else {
            r#" stroke-linecap="round""#
        };
        if let Some((lead, colour)) = self.lead() {
            let arc = format!(
                r#" stroke-dasharray="{} {}" stroke-dashoffset="{}" stroke-opacity="0.85""#,
                n(circumference * (lead - fraction)),
                n(circumference),
                n(-circumference * fraction)
            );
            svg.raw(&circle(colour, RING_STROKE, &arc, cap));
        }
        if fraction <= 0.0 {
            return;
        }
        let length = circumference * fraction;
        let arc = format!(r#" stroke-dasharray="{} {}""#, n(length), n(circumference));
        let width = if self.style.progress == ProgressLook::Outline {
            RING_STROKE - 4.0
        } else {
            RING_STROKE
        };
        match self.style.progress {
            ProgressLook::Glow => {
                svg.define(
                    r#"<filter id="ringglow" x="-20%" y="-20%" width="140%" height="140%"><feGaussianBlur stdDeviation="4"/></filter>"#,
                );
                svg.raw(&circle(
                    accent,
                    RING_STROKE + 4.0,
                    &arc,
                    r#" filter="url(#ringglow)""#,
                ));
            }
            ProgressLook::Gradient => {
                const STEPS: u8 = 8;
                for step in 0..STEPS {
                    let from = f32::from(step) / f32::from(STEPS);
                    let opacity = 0.2 + 0.8 * (from + 1.0 / f32::from(STEPS));
                    let seg = length / f32::from(STEPS);
                    svg.raw(&circle(
                        accent,
                        RING_STROKE,
                        &format!(
                            r#" stroke-dasharray="{} {}" stroke-dashoffset="{}" stroke-opacity="{:.2}""#,
                            n(seg + 0.5),
                            n(circumference),
                            n(-length * from),
                            opacity
                        ),
                        "",
                    ));
                }
                return;
            }
            _ => {}
        }
        svg.raw(&circle(accent, width, &arc, cap));
    }

    fn spatter(&self, svg: &mut Svg) {
        let s = &self.style;
        let fraction = self.fraction();
        let intensity = if s.spatter_rises {
            fraction
        } else {
            1.0 - fraction
        };
        super::spatter::draw(
            svg,
            SIZE,
            SIZE,
            intensity,
            &super::spatter::Spatter {
                color: s.spatter_color,
                haze: s.spatter_haze,
                seed: s.spatter_seed,
            },
        );
    }

    fn graph(&self, svg: &mut Svg, value_fill: Rgb, accent: Rgb, face: &Face) {
        let s = &self.style;
        let readout = self.readout(s.value_show.then_some(TextSize::Medium), GRAPH_MIN, INSET);
        let (top, bottom) = readout.art;
        let chart = if s.visual == Visual::Ekg && s.ekg_middle {
            let height = (CONTENT * 0.7).min(bottom - top);
            Region::new(INSET, (top + bottom - height) / 2.0, CONTENT, height)
        } else {
            Region::new(INSET, top, CONTENT, bottom - top)
        };

        match s.visual {
            Visual::Ekg => self.ekg(svg, chart, accent),
            Visual::Bars => self.bars(svg, chart, accent),
            _ if s.line == LineLook::Pixels => self.pixels(svg, chart, accent),
            _ => self.line(svg, chart, accent),
        }
        self.draw_readout(svg, &readout, value_fill, Some(face.color));
    }

    fn aligned(align: LabelAlign, region: Region) -> (f32, Anchor) {
        match align {
            LabelAlign::Left => (region.x, Anchor::Start),
            LabelAlign::Center => (region.x + region.w / 2.0, Anchor::Middle),
            LabelAlign::Right => (region.right(), Anchor::End),
        }
    }

    fn sample_x(&self, chart: Region, index: usize) -> f32 {
        let points = usize::from(self.style.graph_points.max(2));
        let offset = points.saturating_sub(self.history.len());
        #[allow(clippy::cast_precision_loss)] // at most 60 points
        let step = chart.w / (points - 1) as f32;
        #[allow(clippy::cast_precision_loss)]
        let x = chart.x + (offset + index) as f32 * step;
        x
    }

    fn level_y(chart: Region, level: u8) -> f32 {
        chart.bottom() - chart.h * f32::from(level.min(GRAPH_LEVELS)) / f32::from(GRAPH_LEVELS)
    }

    fn ekg(&self, svg: &mut Svg, chart: Region, accent: Rgb) {
        let s = &self.style;
        let window = s.ekg_speed.window();
        let ekg = match self.ekg {
            Some(ekg) if ekg.moving => ekg,
            Some(ekg) => Ekg::at_rest(ekg.bpm, window),
            None => Ekg::at_rest(0.0, window),
        };

        if s.ekg_grid {
            let track = s.track.to_string();
            let step = chart.w / 8.0;
            let mut x = chart.x;
            while x <= chart.right() + 0.5 {
                svg.rect(x, chart.y, 1.0, chart.h, 0.0, &track, 0.7);
                x += step;
            }
            let mut y = chart.bottom();
            while y >= chart.y - 0.5 {
                svg.rect(chart.x, y - 1.0, chart.w, 1.0, 0.0, &track, 0.7);
                y -= step;
            }
        }

        const LOW: f32 = -0.28;
        let scale = chart.h * 0.9 / (1.0 - LOW);
        let baseline = chart.y + chart.h / 2.0 + scale * (1.0 + LOW) / 2.0;
        #[allow(clippy::cast_possible_truncation)] // on-key coordinates
        let plot = |points: Vec<(f64, f64)>, start: f64| -> Vec<(f32, f32)> {
            points
                .into_iter()
                .map(|(t, height)| {
                    (
                        chart.x + ((t - start) / window) as f32 * chart.w,
                        baseline - height as f32 * scale,
                    )
                })
                .collect()
        };

        let width = s.line_width.px();
        let mut stroke = |points: &[(f32, f32)], opacity: f32| {
            if points.len() < 2 {
                return;
            }
            let path = polyline(points);
            svg.raw(&format!(
                r#"<path d="{path}" fill="none" stroke="{accent}" stroke-width="{}" stroke-opacity="{}" stroke-linejoin="round" stroke-linecap="round"/>"#,
                n(width * 3.0),
                n(0.16 * opacity)
            ));
            svg.raw(&format!(
                r#"<path d="{path}" fill="none" stroke="{accent}" stroke-width="{}" stroke-opacity="{}" stroke-linejoin="round" stroke-linecap="round"/>"#,
                n(width),
                n(opacity)
            ));
        };

        let head = match s.ekg_mode {
            EkgMode::Scroll => {
                let start = ekg.now - window;
                let trace = plot(ekg_points(&ekg, start, ekg.now), start);
                stroke(&trace, 1.0);
                trace.last().copied()
            }
            EkgMode::Sweep => {
                const GAP: f64 = 0.07;
                let head = ekg.now.rem_euclid(window) / window;
                let this_pass = ekg.now - head * window;
                let last_pass = this_pass - window;
                if head + GAP < 1.0 {
                    let older = plot(
                        ekg_points(&ekg, last_pass + (head + GAP) * window, this_pass),
                        last_pass,
                    );
                    stroke(&older, 0.45);
                }
                let trace = plot(ekg_points(&ekg, this_pass, ekg.now), this_pass);
                stroke(&trace, 1.0);
                trace.last().copied()
            }
        };
        if let (Some((x, y)), true) = (head, ekg.moving) {
            svg.raw(&format!(
                r#"<circle cx="{}" cy="{}" r="{}" fill="{accent}" fill-opacity="0.25"/><circle cx="{}" cy="{}" r="{}" fill="{accent}"/>"#,
                n(x),
                n(y),
                n(width * 2.2),
                n(x),
                n(y),
                n(width * 0.9)
            ));
        }
    }

    fn line(&self, svg: &mut Svg, chart: Region, accent: Rgb) {
        let s = &self.style;
        let area_fill = match s.area {
            Area::Gradient => {
                svg.vertical_gradient("area", accent, 0.55, 0.0);
                Some(("url(#area)".to_owned(), 1.0))
            }
            Area::Solid => Some((accent.to_string(), 0.3)),
            _ => None,
        };

        svg.rect(
            chart.x,
            chart.bottom() - 1.0,
            chart.w,
            1.0,
            0.0,
            &s.track.to_string(),
            1.0,
        );

        for run in runs(self.history) {
            let points: Vec<(f32, f32)> = run
                .iter()
                .map(|(index, level)| (self.sample_x(chart, *index), Self::level_y(chart, *level)))
                .collect();
            let path = polyline(&points);
            if let Some((fill, opacity)) = &area_fill {
                let (first, last) = (points[0], points[points.len() - 1]);
                svg.raw(&format!(
                    r#"<path d="{path} L{} {} L{} {} Z" fill="{fill}"{}/>"#,
                    n(last.0),
                    n(chart.bottom()),
                    n(first.0),
                    n(chart.bottom()),
                    if *opacity < 1.0 {
                        format!(r#" fill-opacity="{opacity}""#)
                    } else {
                        String::new()
                    }
                ));
            }
            svg.raw(&format!(
                r#"<path d="{path}" fill="none" stroke="{accent}" stroke-width="{}" stroke-linejoin="round" stroke-linecap="round"/>"#,
                n(s.line_width.px())
            ));
        }

        if let Some((index, Some(level))) = self
            .history
            .iter()
            .enumerate()
            .next_back()
            .map(|(i, l)| (i, *l))
        {
            svg.raw(&format!(
                r#"<circle cx="{}" cy="{}" r="{}" fill="{accent}"/>"#,
                n(self.sample_x(chart, index)),
                n(Self::level_y(chart, level)),
                n(s.line_width.px() + 1.5)
            ));
        }
    }

    fn pixels(&self, svg: &mut Svg, chart: Region, accent: Rgb) {
        let s = &self.style;
        // Fewer than this and a square on a 72 px key reads as dither.
        let columns = usize::from(s.graph_points.clamp(GaugeStyle::MIN_POINTS, 12));
        #[allow(clippy::cast_precision_loss)]
        let pitch = chart.w / columns as f32;
        #[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)]
        let rows = ((chart.h / pitch).floor() as u8).max(3);
        let cell = pitch - 2.0;
        let top = chart.bottom() - f32::from(rows) * pitch;
        let track = s.track.to_string();
        let fill = accent.to_string();

        let start = self.history.len().saturating_sub(columns);
        let samples = &self.history[start..];
        let offset = columns - samples.len();

        for column in 0..columns {
            let sample = column
                .checked_sub(offset)
                .and_then(|index| samples.get(index).copied().flatten());
            // Row 0 is the bottom.
            let lit_row = sample.map(|level| {
                #[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)]
                let row = (f32::from(level) / f32::from(GRAPH_LEVELS) * f32::from(rows - 1)).round()
                    as u8;
                row
            });
            #[allow(clippy::cast_precision_loss)]
            let x = chart.x + column as f32 * pitch + 1.0;
            for row in 0..rows {
                let y = top + f32::from(rows - 1 - row) * pitch + 1.0;
                let (colour, opacity) = match lit_row {
                    Some(lit) if row == lit => (fill.as_str(), 1.0),
                    Some(lit) if row < lit && s.area != Area::Off => {
                        let opacity = if s.area == Area::Gradient {
                            0.15 + 0.45 * f32::from(row) / f32::from(lit.max(1))
                        } else {
                            0.4
                        };
                        (fill.as_str(), opacity)
                    }
                    _ => (track.as_str(), 1.0),
                };
                svg.rect(x, y, cell, cell, 1.5, colour, opacity);
            }
        }
    }

    fn bars(&self, svg: &mut Svg, chart: Region, accent: Rgb) {
        let s = &self.style;
        let points = usize::from(s.graph_points.max(2));
        let start = self.history.len().saturating_sub(points);
        let samples = &self.history[start..];
        let offset = points - samples.len();
        const GAP: f32 = 2.0;
        #[allow(clippy::cast_precision_loss)]
        let width = (chart.w - GAP * (points - 1) as f32) / points as f32;
        let track = s.track.to_string();
        let fill = if s.area == Area::Gradient && s.bars == BarsLook::Full {
            svg.vertical_gradient("bars", accent, 1.0, 0.35);
            "url(#bars)".to_owned()
        } else {
            accent.to_string()
        };

        for (index, sample) in samples.iter().enumerate() {
            #[allow(clippy::cast_precision_loss)]
            let x = chart.x + (offset + index) as f32 * (width + GAP);
            let level = sample.unwrap_or(0);
            match s.bars {
                BarsLook::Segments => {
                    let pitch = width + GAP;
                    #[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)]
                    let rows = ((chart.h / pitch).floor() as u8).max(3);
                    #[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)]
                    let lit = if sample.is_some() {
                        (f32::from(level) / f32::from(GRAPH_LEVELS) * f32::from(rows)).round() as u8
                    } else {
                        0
                    };
                    for row in 0..rows {
                        let y = chart.bottom() - f32::from(row + 1) * pitch + GAP;
                        let colour = if row < lit {
                            fill.as_str()
                        } else {
                            track.as_str()
                        };
                        svg.rect(x, y, width, width, 1.0, colour, 1.0);
                    }
                }
                _ => {
                    svg.rect(x, chart.y, width, chart.h, 1.5, &track, 0.6);
                    if sample.is_some() {
                        let y = Self::level_y(chart, level);
                        svg.rect(x, y, width, chart.bottom() - y, 1.5, &fill, 1.0);
                    }
                }
            }
        }
    }
}

#[derive(Clone, Copy, Debug)]
struct Region {
    x: f32,
    y: f32,
    w: f32,
    h: f32,
}

impl Region {
    const fn new(x: f32, y: f32, w: f32, h: f32) -> Self {
        Self { x, y, w, h }
    }

    fn right(self) -> f32 {
        self.x + self.w
    }

    fn bottom(self) -> f32 {
        self.y + self.h
    }

    fn inset(self, by: f32) -> Self {
        Self::new(
            self.x + by,
            self.y + by,
            self.w - 2.0 * by,
            self.h - 2.0 * by,
        )
    }
}

fn span(area: Region, direction: Direction, from: f32, to: f32) -> (f32, f32, f32, f32) {
    let (x, y, w, h, _) = directional(area, direction, to);
    let (_, _, fw, fh, _) = directional(area, direction, from);
    match direction {
        Direction::LeftToRight => (x + fw, y, w - fw, h),
        Direction::RightToLeft => (x, y, w - fw, h),
        Direction::BottomToTop => (x, y, w, h - fh),
        Direction::TopToBottom => (x, y + fh, w, h - fh),
    }
}

fn directional(
    area: Region,
    direction: Direction,
    fraction: f32,
) -> (f32, f32, f32, f32, (f32, f32, f32, f32)) {
    let w = (area.w * fraction).round();
    let h = (area.h * fraction).round();
    match direction {
        Direction::RightToLeft => {
            let x = area.right() - w;
            (x, area.y, w, area.h, (x, area.y, 3.0, area.h))
        }
        Direction::BottomToTop => {
            let y = area.bottom() - h;
            (area.x, y, area.w, h, (area.x, y, area.w, 3.0))
        }
        Direction::TopToBottom => (
            area.x,
            area.y,
            area.w,
            h,
            (area.x, area.y + h - 3.0, area.w, 3.0),
        ),
        _ => (
            area.x,
            area.y,
            w,
            area.h,
            (area.x + w - 3.0, area.y, 3.0, area.h),
        ),
    }
}

fn runs(history: &[Option<u8>]) -> Vec<Vec<(usize, u8)>> {
    let mut runs = Vec::new();
    let mut current = Vec::new();
    for (index, sample) in history.iter().enumerate() {
        match sample {
            Some(level) => current.push((index, *level)),
            None if !current.is_empty() => runs.push(std::mem::take(&mut current)),
            None => {}
        }
    }
    if !current.is_empty() {
        runs.push(current);
    }
    runs
}

fn polyline(points: &[(f32, f32)]) -> String {
    let mut path = String::with_capacity(points.len() * 12);
    for (index, (x, y)) in points.iter().enumerate() {
        path.push(if index == 0 { 'M' } else { 'L' });
        path.push_str(&n(*x));
        path.push(' ');
        path.push_str(&n(*y));
    }
    if points.len() == 1 {
        path.push_str(&format!(" L{} {}", n(points[0].0 + 0.1), n(points[0].1)));
    }
    path
}

const INSET: f32 = BEZEL + 8.0;

const CONTENT: f32 = SIZE - 2.0 * INSET;

const CAP: f32 = 0.74;

/// Between the capitals of stacked label, value and art.
const STACK_GAP: f32 = 10.0;

impl TextSize {
    fn or(self, chosen: TextSize) -> TextSize {
        if chosen == TextSize::Auto {
            self
        } else {
            chosen
        }
    }
}

const RING_STROKE: f32 = 9.0;

const RING_RADIUS: f32 = SIZE / 2.0 - INSET - RING_STROKE / 2.0;

/// Half the side of the square inside the ring that holds the reading, per unit of radius.
const RING_INNER: f32 = 38.0 / RING_RADIUS;

/// The smallest a value inside the ring shrinks to before it is cut.
const RING_VALUE_MIN: f32 = 10.0;

/// The least height a chart keeps when the label and value take their rows.
const GRAPH_MIN: f32 = 32.0;

/// The most of the rows left that art takes beside a label placed above or below it.
const HUG_SHARE: f32 = 0.75;

/// The label and the value drawn as text around a visual's art, and the rows left for the art.
struct Readout {
    at: (f32, Anchor),
    /// Each with its baseline.
    label: Option<(fit::Fitted, f32)>,
    value: Option<(fit::Fitted, f32)>,
    /// The art's top and bottom.
    art: (f32, f32),
}

/// A text stack's lines as placed, and where its reserved band starts.
struct Stack {
    placed: Vec<Placed>,
    reserved_at: f32,
}

struct Placed {
    text: fit::Fitted,
    face: (FontFace, bool),
    at: (f32, Anchor),
    baseline: f32,
    /// Capital height per unit of size.
    cap: f32,
    is_label: bool,
}

impl Placed {
    /// Left, right, top and bottom of the capitals.
    fn bounds(&self) -> (f32, f32, f32, f32) {
        let (face, tabular) = self.face;
        let (text, size) = (&self.text.text, self.text.size);
        let width = if tabular {
            face.tabular_width(text, size)
        } else {
            face.width(text, size)
        };
        let left = match self.at.1 {
            Anchor::Start => self.at.0,
            Anchor::Middle => self.at.0 - width / 2.0,
            Anchor::End => self.at.0 - width,
        };
        (
            left,
            left + width,
            self.baseline - size * self.cap,
            self.baseline,
        )
    }
}

/// `line`, an x, y, width and height, less the stretches that cross `holes` padded by `pad`.
fn broken(
    line: (f32, f32, f32, f32),
    holes: &[(f32, f32, f32, f32)],
    pad: f32,
) -> Vec<(f32, f32, f32, f32)> {
    let (x, y, w, h) = line;
    let upright = h > w;
    let (mut from, to) = if upright { (y, y + h) } else { (x, x + w) };
    let mut cuts: Vec<(f32, f32)> = holes
        .iter()
        .filter(|(left, right, top, bottom)| {
            if upright {
                *left - pad < x + w && x < *right + pad
            } else {
                *top - pad < y + h && y < *bottom + pad
            }
        })
        .map(|(left, right, top, bottom)| {
            if upright {
                (top - pad, bottom + pad)
            } else {
                (left - pad, right + pad)
            }
        })
        .collect();
    cuts.sort_by(|a, b| a.0.total_cmp(&b.0));
    let mut out = Vec::with_capacity(cuts.len() + 1);
    let mut piece = |start: f32, end: f32| {
        if end > start {
            out.push(if upright {
                (x, start, w, end - start)
            } else {
                (start, y, end - start, h)
            });
        }
    };
    for (start, end) in cuts {
        piece(from, start.min(to));
        from = from.max(end);
    }
    piece(from, to);
    out
}

/// Draws `body`, laid out between the rows `natural`, shrunk about the key's middle into `band`.
fn fit_body(svg: &mut Svg, natural: (f32, f32), band: (f32, f32), body: impl FnOnce(&mut Svg)) {
    let tall = natural.1 - natural.0;
    let k = ((band.1 - band.0) / tall).min(1.0);
    let top = natural.0.clamp(band.0, (band.1 - tall * k).max(band.0));
    if k > 0.9999 && (top - natural.0).abs() < 1e-3 {
        body(svg);
        return;
    }
    svg.raw(&format!(
        r#"<g transform="matrix({k:.4} 0 0 {k:.4} {} {})">"#,
        n(SIZE / 2.0 * (1.0 - k)),
        n(top - natural.0 * k)
    ));
    body(svg);
    svg.raw("</g>");
}

fn value_slot(size: TextSize, width: f32, with_visual: bool) -> Slot {
    match size {
        TextSize::Small => Slot::new(width, 28.0, 14.0),
        TextSize::Medium => Slot::new(width, 40.0, 16.0),
        TextSize::Large => Slot::new(width, 52.0, 18.0),
        TextSize::Huge => Slot::new(width, 66.0, 18.0),
        TextSize::Auto if with_visual => Slot::new(width, 44.0, 16.0),
        TextSize::Auto => Slot::new(width, 56.0, 18.0),
    }
}

#[must_use]
pub fn bucket(fraction: f32) -> u8 {
    quantise(fraction, BAR_BUCKETS)
}

#[must_use]
pub fn level(fraction: f32) -> u8 {
    quantise(fraction, GRAPH_LEVELS)
}

fn quantise(fraction: f32, steps: u8) -> u8 {
    if !fraction.is_finite() {
        return 0;
    }
    #[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)] // clamped first
    let step = (fraction.clamp(0.0, 1.0) * f32::from(steps)).round() as u8;
    step
}

#[must_use]
pub fn fraction(def: &FieldDef, value: Value<'_>) -> Option<f32> {
    match value {
        Value::Gauge { current, max } if max > 0.0 => Some(current / max),
        Value::Gauge { .. } => None,
        Value::Bool(on) => Some(if on { 1.0 } else { 0.0 }),
        Value::F32(v) if def.kind == Kind::Ratio01 => Some(v),
        Value::Availability { enabled, active } => Some(if enabled && active { 1.0 } else { 0.0 }),
        _ => None,
    }
}

#[must_use]
pub fn displayed(def: &FieldDef, value: Value<'_>) -> Option<f64> {
    let raw = match value {
        Value::F32(v) => f64::from(v),
        Value::I32(v) => f64::from(v),
        Value::U32(v) => f64::from(v),
        #[allow(clippy::cast_precision_loss)] // beyond 2^53 the graph is the least of it
        Value::I64(v) => v as f64,
        Value::Gauge { current, .. } => f64::from(current),
        _ => return None,
    };
    let shown = def.transform.map_or(raw, |t| raw * t.multiply);
    shown.is_finite().then_some(shown)
}

#[must_use]
pub fn natural_range(def: &FieldDef, value: Value<'_>) -> Option<(f64, f64)> {
    let scale = def.transform.map_or(1.0, |t| t.multiply);
    match value {
        Value::Gauge { max, .. } if max > 0.0 => Some((0.0, f64::from(max) * scale)),
        Value::F32(_) if def.kind == Kind::Ratio01 => Some((0.0, scale)),
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use sc_field_catalog::field;
    use serde_json::json;

    fn def(id: &str) -> &'static FieldDef {
        field(id).unwrap_or_else(|| panic!("`{id}` is in fields.toml"))
    }

    fn bar() -> GaugeStyle {
        GaugeStyle::from_layout(Layout::Bar)
    }

    #[test]
    fn every_beat_in_the_window_reaches_its_r_peak() {
        let ekg = Ekg {
            bpm: 90.0,
            beats: 30.0,
            now: 20.0,
            moving: true,
        };
        let points = ekg_points(&ekg, 17.0, 20.0);
        assert!(
            points.windows(2).all(|pair| pair[0].0 <= pair[1].0),
            "in time order"
        );
        let peaks = points.iter().filter(|(_, height)| *height >= 1.0).count();
        assert!((4..=5).contains(&peaks), "{peaks} peaks");
    }

    #[test]
    fn no_rate_is_a_flat_line() {
        let ekg = Ekg {
            bpm: 0.0,
            beats: 0.0,
            now: 5.0,
            moving: true,
        };
        assert!(ekg_points(&ekg, 2.0, 5.0).iter().all(|(_, h)| *h == 0.0));
    }

    #[test]
    fn an_ekg_document_parses_in_both_modes() {
        for mode in ["sweep", "scroll"] {
            let style = GaugeStyle::from_settings(
                &json!({ "visual": "ekg", "ekg_mode": mode }),
                Layout::Number,
            );
            let gauge = Gauge {
                style,
                ekg: Some(Ekg {
                    bpm: 72.0,
                    beats: 12.3,
                    now: 10.4,
                    moving: true,
                }),
                ..Gauge::new("HR", "72")
            };
            let document = gauge.render(false);
            assert!(super::super::parse_svg(document.as_str()).is_ok(), "{mode}");
            assert!(
                document.as_str().contains("<circle"),
                "{mode}: the write head"
            );
        }
    }

    #[test]
    fn labels_follow_the_theme() {
        let teal = Rgb(0x12, 0x34, 0x56);
        let render = |theme: &Theme| {
            let gauge = Gauge {
                style: GaugeStyle::with_visual_in(theme, Visual::Plain),
                ..Gauge::new("HEART", "72")
            };
            gauge.render(false).as_str().to_owned()
        };
        let themed = render(&Theme::default().with(Role::Label, teal));
        assert!(themed.contains("#123456"));
        assert!(!render(&Theme::default()).contains("#123456"));
    }

    fn number_bar() -> GaugeStyle {
        GaugeStyle::from_layout(Layout::NumberBar)
    }

    #[test]
    fn a_bar_bucket_quantises_to_twenty_steps() {
        assert_eq!(bucket(0.0), 0);
        assert_eq!(bucket(1.0), BAR_BUCKETS);
        assert_eq!(bucket(0.5), 10);
        assert_eq!(bucket(0.500), bucket(0.5124));
        assert_eq!(bucket(-3.0), 0, "clamped, not wrapped");
        assert_eq!(bucket(7.0), BAR_BUCKETS);
        assert_eq!(bucket(f32::NAN), 0);
    }

    #[test]
    fn sub_bucket_changes_collapse_to_one_digest() {
        let mut digests = std::collections::HashSet::new();
        for step in 0..=1000 {
            let fraction = step as f32 / 1000.0;
            let gauge = Gauge {
                bucket: Some(bucket(fraction)),
                style: bar(),
                ..Gauge::new("H2 FUEL", "")
            };
            digests.insert(gauge.digest());
        }
        assert_eq!(digests.len(), usize::from(BAR_BUCKETS) + 1);
    }

    #[test]
    fn a_ratio_bar_reads_the_raw_value_not_the_displayed_one() {
        let fuel = def("h2_fuel");
        assert_eq!(fraction(fuel, Value::F32(0.734)), Some(0.734));
        assert_eq!(bucket(0.734), 15);
        let shown = displayed(fuel, Value::F32(0.734)).expect("a magnitude");
        assert!((shown - 73.4).abs() < 1e-3, "{shown}");
        let (low, high) = natural_range(fuel, Value::F32(0.5)).expect("a ratio has a range");
        assert!((low, high) == (0.0, 100.0), "{low}..{high}");
    }

    #[test]
    fn a_field_with_no_natural_range_has_no_bar() {
        assert_eq!(fraction(def("alt"), Value::F32(1417.3)), None);
        assert_eq!(fraction(def("uec"), Value::I64(842)), None);
        assert_eq!(
            fraction(
                def("health"),
                Value::Gauge {
                    current: 87.25,
                    max: 100.0
                }
            ),
            Some(0.8725)
        );
        assert_eq!(
            fraction(
                def("health"),
                Value::Gauge {
                    current: 0.0,
                    max: 0.0
                }
            ),
            None
        );
    }

    #[test]
    fn the_default_layout_follows_the_field_kind() {
        assert_eq!(Layout::default_for(def("alt")), Layout::Number);
        assert_eq!(Layout::default_for(def("h2_fuel")), Layout::NumberBar);
        assert_eq!(Layout::default_for(def("health")), Layout::NumberBar);
        assert_eq!(Layout::default_for(def("veh_name")), Layout::Number);
    }

    #[test]
    fn a_visual_with_nothing_to_draw_falls_back_to_its_number() {
        let unbounded = Gauge {
            style: bar(),
            ..Gauge::new("ALT", "1417")
        };
        assert_eq!(unbounded.effective_visual(), Visual::Plain);
        assert!(unbounded.digest().starts_with("1417"));

        let no_history = Gauge {
            style: GaugeStyle::with_visual(Visual::Line),
            ..Gauge::new("ALT", "1417")
        };
        assert_eq!(no_history.effective_visual(), Visual::Plain);
    }

    #[test]
    fn the_digest_covers_everything_that_changes_the_picture() {
        let base = Gauge {
            bucket: Some(15),
            style: number_bar(),
            ..Gauge::new("H2 FUEL", "73")
        };
        assert_eq!(base.digest(), "73\u{1f}b15");

        let warned = Gauge {
            band: Band::Warn,
            ..base.clone()
        };
        assert_ne!(warned.digest(), base.digest());

        let face = Face::from_settings(
            &json!({ "background": "imgs/bg/cockpit.png" }),
            false,
            style::FaceKind::Drawn,
        );
        let dressed = Gauge {
            face: Some(&face),
            ..base.clone()
        };
        assert_ne!(dressed.digest(), base.digest());

        let restyled = Gauge {
            style: GaugeStyle {
                accent: Rgb(1, 2, 3),
                ..number_bar()
            },
            ..base.clone()
        };
        assert_ne!(restyled.digest(), base.digest());

        let dead = Face::from_settings(&json!({}), true, style::FaceKind::Drawn);
        let tinted = Gauge {
            face: Some(&dead),
            ..base.clone()
        };
        assert_ne!(tinted.digest(), base.digest());

        assert_eq!(Gauge::new("ALT", "1417").digest(), "1417");
    }

    #[test]
    fn a_graph_digests_its_history() {
        let history = [Some(10), None, Some(20)];
        let graph = Gauge {
            style: GaugeStyle::with_visual(Visual::Line),
            history: &history,
            ..Gauge::new("ALT", "1417")
        };
        let moved = [Some(10), None, Some(21)];
        let later = Gauge {
            history: &moved,
            ..graph.clone()
        };
        assert_ne!(graph.digest(), later.digest());
    }

    #[test]
    fn every_style_composes_a_document_that_parses() {
        let history: Vec<Option<u8>> = (0..30u8)
            .map(|i| (i % 7 != 3).then_some(i * 3 % 49))
            .collect();
        let short = [Some(20)];
        let dead = Face::from_settings(&json!({}), true, style::FaceKind::Drawn);
        let over = Face::from_settings(
            &json!({ "background": "imgs/bg/x.png", "bg_opacity": 40 }),
            false,
            style::FaceKind::Drawn,
        );
        for visual in [
            Visual::Plain,
            Visual::Progress,
            Visual::Ring,
            Visual::Line,
            Visual::Bars,
        ] {
            for direction in [
                Direction::LeftToRight,
                Direction::RightToLeft,
                Direction::BottomToTop,
                Direction::TopToBottom,
            ] {
                for (progress, line, bars, area) in [
                    (
                        ProgressLook::Solid,
                        LineLook::Line,
                        BarsLook::Full,
                        Area::Gradient,
                    ),
                    (
                        ProgressLook::Segments,
                        LineLook::Pixels,
                        BarsLook::Segments,
                        Area::Solid,
                    ),
                    (
                        ProgressLook::Gradient,
                        LineLook::Pixels,
                        BarsLook::Full,
                        Area::Off,
                    ),
                    (
                        ProgressLook::Glow,
                        LineLook::Line,
                        BarsLook::Segments,
                        Area::Gradient,
                    ),
                ] {
                    for (label_show, value_show, label_pos) in [
                        (true, true, LabelPos::Top),
                        (true, false, LabelPos::Bottom),
                        (false, true, LabelPos::Top),
                        (false, false, LabelPos::Bottom),
                    ] {
                        for (face, samples) in [
                            (None, &history[..]),
                            (Some(&dead), &short[..]),
                            (Some(&over), &history[..]),
                        ] {
                            let gauge = Gauge {
                                bucket: Some(13),
                                style: GaugeStyle {
                                    direction,
                                    progress,
                                    line,
                                    bars,
                                    area,
                                    label_show,
                                    value_show,
                                    label_pos,
                                    ..GaugeStyle::with_visual(visual)
                                },
                                history: samples,
                                face,
                                ..Gauge::new("H2 FUEL", "73")
                            };
                            let document = gauge.render(false);
                            assert!(
                                super::super::parse_svg(document.as_str()).is_ok(),
                                "{visual:?} produced {}",
                                document.as_str()
                            );
                        }
                    }
                }
            }
        }
    }

    #[test]
    fn every_progress_layout_and_style_composes() {
        let looks = [
            ProgressLook::Solid,
            ProgressLook::Segments,
            ProgressLook::Fine,
            ProgressLook::Gradient,
            ProgressLook::Outline,
            ProgressLook::Glow,
        ];
        let layouts = [
            ProgressLayout::Under,
            ProgressLayout::Over,
            ProgressLayout::Side,
            ProgressLayout::Fill,
            ProgressLayout::Edge,
            ProgressLayout::Frame,
        ];
        for visual in [Visual::Progress, Visual::Ring] {
            for layout in layouts {
                for progress in looks {
                    for bar_size in [BarSize::Thin, BarSize::Normal, BarSize::Thick] {
                        for corners in [Corners::Round, Corners::Square] {
                            for direction in [
                                Direction::LeftToRight,
                                Direction::RightToLeft,
                                Direction::BottomToTop,
                            ] {
                                for bucket in [0, 7, BAR_BUCKETS] {
                                    let gauge = Gauge {
                                        bucket: Some(bucket),
                                        style: GaugeStyle {
                                            layout,
                                            progress,
                                            bar_size,
                                            corners,
                                            direction,
                                            ..GaugeStyle::with_visual(visual)
                                        },
                                        ..Gauge::new("H2 FUEL", "73")
                                    };
                                    let document = gauge.render(false);
                                    assert!(
                                        super::super::parse_svg(document.as_str()).is_ok(),
                                        "{layout:?}/{progress:?} produced {}",
                                        document.as_str()
                                    );
                                }
                            }
                        }
                    }
                }
            }
        }
    }

    #[test]
    fn spatter_defaults_to_no_label_or_value_and_grows_as_the_value_falls() {
        let style = GaugeStyle::from_settings(&json!({ "visual": "spatter" }), Layout::NumberBar);
        assert!(!style.label_show && !style.value_show);
        let full = Gauge {
            bucket: Some(BAR_BUCKETS),
            style,
            ..Gauge::new("HEALTH", "100")
        };
        let empty = Gauge {
            bucket: Some(0),
            ..full.clone()
        };
        assert!(!full.render(false).as_str().contains("<circle"));
        assert!(empty.render(false).as_str().matches("<circle").count() > 300);
        assert_ne!(full.digest(), empty.digest());

        let rising = Gauge {
            style: GaugeStyle {
                spatter_rises: true,
                ..style
            },
            ..full.clone()
        };
        assert!(rising.render(false).as_str().contains("<circle"));
    }

    #[test]
    fn old_settings_keep_their_look() {
        let tank =
            GaugeStyle::from_settings(&json!({ "progress_style": "fill" }), Layout::NumberBar);
        assert_eq!(tank.layout, ProgressLayout::Fill);
        let column =
            GaugeStyle::from_settings(&json!({ "progress_dir": "btt" }), Layout::NumberBar);
        assert_eq!(column.layout, ProgressLayout::Side);
        let chosen = GaugeStyle::from_settings(
            &json!({ "progress_dir": "btt", "progress_layout": "fill" }),
            Layout::NumberBar,
        );
        assert_eq!(
            chosen.layout,
            ProgressLayout::Fill,
            "an explicit layout wins"
        );
    }

    #[test]
    fn art_is_not_painted_over_without_a_face() {
        let gauge = Gauge {
            bucket: Some(13),
            style: number_bar(),
            ..Gauge::new("H2 FUEL", "73")
        };
        assert!(gauge
            .render(false)
            .as_str()
            .contains(super::super::BASE_FILL));
        assert!(
            !gauge
                .render(true)
                .as_str()
                .contains(super::super::BASE_FILL),
            "art must not be painted over"
        );
    }

    #[test]
    fn numbers_take_the_readout_face_and_words_the_condensed_one() {
        for (value, face) in [
            ("1417", (FontFace::Condensed, true)),
            ("1.23M", (FontFace::Condensed, true)),
            ("-12.5", (FontFace::Condensed, true)),
            ("DEPLOYED", (FontFace::Condensed, false)),
            ("Aurora MR", (FontFace::Condensed, false)),
        ] {
            assert_eq!(Gauge::new("X", value).value_face(), face, "{value}");
        }
        let light = Gauge {
            style: GaugeStyle {
                value_font: FontFace::MonoLight,
                ..GaugeStyle::default()
            },
            ..Gauge::new("X", "73")
        };
        assert_eq!(light.value_face(), (FontFace::MonoLight, true));
    }

    #[test]
    fn a_ship_name_that_is_also_markup_still_parses() {
        let gauge = Gauge::new("SHIP", "<Drake & Co>");
        let document = gauge.render(false);
        assert!(super::super::parse_svg(document.as_str()).is_ok());
        assert!(document.as_str().contains("&amp;"));
    }

    #[test]
    fn settings_read_with_defaults_and_legacy_layouts() {
        let defaulted = GaugeStyle::from_settings(&json!({}), Layout::NumberBar);
        assert_eq!(defaulted, number_bar());

        let legacy = GaugeStyle::from_settings(&json!({ "layout": "bar" }), Layout::Number);
        assert_eq!(legacy, bar());

        let styled = GaugeStyle::from_settings(
            &json!({
                "visual": "line",
                "line_style": "pixels",
                "area": "none",
                "accent_color": "#ff8800",
                "value_show": false,
                "graph_points": 500,
                "progress_dir": "btt",
            }),
            Layout::Number,
        );
        assert_eq!(styled.visual, Visual::Line);
        assert_eq!(styled.line, LineLook::Pixels);
        assert_eq!(styled.area, Area::Off);
        assert_eq!(styled.accent, Rgb(0xff, 0x88, 0x00));
        assert!(!styled.value_show);
        assert_eq!(styled.graph_points, GaugeStyle::MAX_POINTS);
        assert_eq!(styled.direction, Direction::BottomToTop);

        let future = GaugeStyle::from_settings(&json!({ "visual": "hologram" }), Layout::Number);
        assert_eq!(future.visual, Visual::Plain);
    }

    #[test]
    fn a_tape_needs_a_number_and_moves_with_it() {
        let style = GaugeStyle::with_visual(Visual::Tape);
        let gauge = |value: f64| Gauge {
            style,
            tape: Some(TapeReading {
                value,
                step: 100.0,
                unit: Some("m"),
            }),
            ..Gauge::new("ALT", "1769")
        };
        let without = Gauge {
            style,
            ..Gauge::new("ALT", "1769")
        };
        assert_eq!(without.effective_visual(), Visual::Plain);
        assert_eq!(gauge(1769.0).effective_visual(), Visual::Tape);
        assert_ne!(gauge(1769.0).digest(), gauge(1790.0).digest());
        assert_ne!(
            gauge(1769.0).render(false).as_str(),
            without.render(false).as_str()
        );
    }

    #[test]
    fn a_critical_blink_dims_the_zone_colour_on_alternate_steps() {
        let lit = Gauge {
            band: Band::Crit,
            effect_step: Some(0),
            ..Gauge::new("HP", "5")
        };
        let dim = Gauge {
            effect_step: Some(EFFECT_STEPS / 2),
            ..lit.clone()
        };
        let steady = Gauge {
            effect_step: None,
            ..lit.clone()
        };
        assert_eq!(lit.colours().0, lit.style.zone_colors[2]);
        assert_ne!(dim.colours().0, lit.colours().0);
        assert_ne!(lit.digest(), dim.digest());
        assert_eq!(steady.colours().0, steady.style.zone_colors[2]);
    }

    #[test]
    fn each_zone_colours_the_value_and_the_fill() {
        let style = GaugeStyle::from_settings(
            &json!({ "warn_color": "#010203", "danger_color": "#040506" }),
            Layout::NumberBar,
        );
        let at = |band| {
            Gauge {
                band,
                style,
                ..Gauge::new("HP", "5")
            }
            .colours()
        };
        assert_eq!(at(Band::Warn), (Rgb(1, 2, 3), Rgb(1, 2, 3)));
        assert_eq!(at(Band::Danger), (Rgb(4, 5, 6), Rgb(4, 5, 6)));
        assert_eq!(at(Band::Nominal), (style.value_color, style.accent));
    }

    fn attribute(chunk: &str, name: &str) -> f32 {
        let start = chunk.find(name).expect("the attribute is drawn") + name.len();
        let rest = &chunk[start..];
        rest[..rest.find('"').expect("closed")]
            .parse()
            .expect("a number")
    }

    fn label_drawn_at(document: &Document, label: &str) -> f32 {
        let svg = document.as_str();
        let end = svg
            .find(&format!(">{label}</text>"))
            .unwrap_or_else(|| panic!("`{label}` is drawn in {svg}"));
        let start = svg[..end].rfind("<text").expect("inside a text element");
        attribute(&svg[start..end], "font-size=\"")
    }

    const PATHS: [&str; 6] = ["stack", "graph", "ring", "panel", "tape", "meter"];

    fn sized(path: &str, label_size: TextSize) -> f32 {
        let visual = match path {
            "graph" => Visual::Line,
            "ring" => Visual::Ring,
            "tape" => Visual::Tape,
            "meter" => Visual::Vu,
            _ => Visual::Plain,
        };
        label_drawn_at(&rendered(visual, path == "panel", label_size), "HP")
    }

    fn rendered(visual: Visual, panel: bool, label_size: TextSize) -> Document {
        rendered_with(GaugeStyle {
            label_size,
            panel,
            ..GaugeStyle::with_visual(visual)
        })
    }

    fn rendered_with(style: GaugeStyle) -> Document {
        rendered_as(style, "72")
    }

    fn rendered_as(style: GaugeStyle, value: &str) -> Document {
        let visual = style.visual;
        let history = [Some(3), Some(9), Some(14), Some(6)];
        let gauge = Gauge {
            bucket: Some(10),
            history: &history,
            style,
            ekg: Some(Ekg {
                bpm: 60.0,
                beats: 0.0,
                now: 1.0,
                moving: true,
            }),
            tape: Some(TapeReading {
                value: 72.0,
                step: 10.0,
                unit: None,
            }),
            meter: Some(meter::Reading {
                value: 72.0,
                low: 0.0,
                high: 100.0,
                log: false,
                thresholds: super::super::zones::Thresholds::NONE,
                words: ["LOW", "NORMAL", "HIGH"],
                unit: None,
                now: 0.0,
                moving: true,
            }),
            ..Gauge::new("HP", value)
        };
        assert_eq!(gauge.effective_visual(), visual, "{visual:?}");
        gauge.render(false)
    }

    fn label_box(document: &Document) -> (f32, f32) {
        let (_, baseline, size) = label::texts(document.as_str())
            .into_iter()
            .find(|(content, ..)| content == "HP")
            .expect("the label is drawn");
        assert!(
            baseline - size * CAP >= BEZEL,
            "{size} px label at {baseline}"
        );
        label::cap_box(baseline, size)
    }

    #[test]
    fn an_xl_label_clears_the_panel_box() {
        let document = rendered(Visual::Plain, true, TextSize::Huge);
        let (_, bottom) = label_box(&document);
        let svg = document.as_str();
        let rect = &svg[svg.find(r#"<rect x="12" y=""#).expect("the panel box")..];
        assert!(attribute(rect, " y=\"") > bottom + 4.0, "{svg}");
    }

    #[test]
    fn an_xl_label_clears_the_tape() {
        let document = rendered(Visual::Tape, false, TextSize::Huge);
        let (_, bottom) = label_box(&document);
        let scale_top = label::texts(document.as_str())
            .iter()
            .filter(|(content, ..)| content != "HP")
            .map(|(_, baseline, size)| label::cap_box(*baseline, *size).0)
            .fold(SIZE, f32::min);
        assert!(bottom < 40.0 && bottom < scale_top, "{}", document.as_str());
    }

    /// Every visual that draws a label, at its defaults.
    fn labelled() -> Vec<(String, GaugeStyle)> {
        let mut styles: Vec<(String, GaugeStyle)> = [
            Visual::Plain,
            Visual::Ring,
            Visual::Line,
            Visual::Bars,
            Visual::Ekg,
            Visual::Spatter,
            Visual::Tape,
            Visual::Vu,
            Visual::Led,
            Visual::Pointer,
            Visual::Rings,
        ]
        .into_iter()
        .map(|visual| (format!("{visual:?}"), GaugeStyle::with_visual(visual)))
        .collect();
        for layout in [
            ProgressLayout::Under,
            ProgressLayout::Over,
            ProgressLayout::Side,
            ProgressLayout::Fill,
            ProgressLayout::Edge,
            ProgressLayout::Frame,
        ] {
            let style = GaugeStyle {
                layout,
                ..GaugeStyle::with_visual(Visual::Progress)
            };
            styles.push((format!("progress {layout:?}"), style));
        }
        for visual in [Visual::Plain, Visual::Progress] {
            let style = GaugeStyle {
                panel: true,
                ..GaugeStyle::with_visual(visual)
            };
            styles.push((format!("panel {visual:?}"), style));
        }
        styles
    }

    /// The label "HP" as drawn: x, anchor, baseline and size.
    fn label_at(document: &Document) -> (f32, String, f32, f32) {
        let svg = document.as_str();
        let end = svg.find(">HP</text>").expect("the label is drawn");
        let chunk = &svg[svg[..end].rfind("<text").expect("inside a text")..end];
        let anchor = chunk
            .split("text-anchor=\"")
            .nth(1)
            .map_or("start", |rest| &rest[..rest.find('"').expect("closed")]);
        (
            attribute(chunk, " x=\""),
            anchor.to_owned(),
            attribute(chunk, " y=\""),
            attribute(chunk, "font-size=\""),
        )
    }

    #[test]
    fn every_gauge_visual_defaults_to_a_centred_label_on_the_top_edge() {
        let saved = GaugeStyle::from_settings(&json!({}), Layout::Number);
        assert_eq!(
            (saved.label_pos, saved.align()),
            (LabelPos::Top, LabelAlign::Center)
        );
        let size = label::STANDARD.0;
        for (name, style) in labelled() {
            let expected = if style.panel {
                (label::SPOT_X, "start")
            } else if style.visual == Visual::Progress && style.layout == ProgressLayout::Side {
                (INSET + (CONTENT - 18.0 - 6.0) / 2.0, "middle")
            } else {
                (SIZE / 2.0, "middle")
            };
            let (x, anchor, baseline, drawn) = label_at(&rendered_with(style));
            assert_eq!(
                (x, anchor.as_str(), drawn),
                (expected.0, expected.1, size),
                "{name}"
            );
            assert!(
                (baseline - label::spot_baseline(size)).abs() < 0.06,
                "{name}: baseline {baseline}"
            );
        }
    }

    #[test]
    fn an_explicit_label_pos_and_align_are_obeyed() {
        let read =
            |pos: &str| GaugeStyle::from_settings(&json!({ "label_pos": pos }), Layout::Number);
        assert_eq!(read("above").label_pos, LabelPos::Above);
        assert_eq!(read("top").label_pos, LabelPos::Top);
        assert_eq!(read("bottom_edge").label_pos, LabelPos::BottomEdge);
        assert_eq!(read("above").align(), LabelAlign::Center);

        let drawn = |label_pos, label_align, visual| {
            label_at(&rendered_with(GaugeStyle {
                label_pos,
                label_align,
                ..GaugeStyle::with_visual(visual)
            }))
        };
        let (x, anchor, baseline, _) = drawn(LabelPos::Above, None, Visual::Plain);
        assert_eq!((x, anchor.as_str()), (SIZE / 2.0, "middle"));
        assert!(baseline > label::spot_baseline(label::STANDARD.0) + 1.0);
        let (x, anchor, baseline, _) = drawn(LabelPos::BottomEdge, None, Visual::Plain);
        assert_eq!(
            (x, anchor.as_str(), baseline),
            (SIZE / 2.0, "middle", SIZE - INSET)
        );
        for visual in [
            Visual::Plain,
            Visual::Ring,
            Visual::Tape,
            Visual::Line,
            Visual::Vu,
        ] {
            let (x, anchor, ..) = drawn(LabelPos::Top, Some(LabelAlign::Right), visual);
            assert_eq!((x, anchor.as_str()), (SIZE - INSET, "end"), "{visual:?}");
            let (x, anchor, baseline, _) = drawn(LabelPos::Top, Some(LabelAlign::Left), visual);
            assert_eq!((x, anchor.as_str()), (label::SPOT_X, "start"), "{visual:?}");
            assert!((baseline - label::spot_baseline(label::STANDARD.0)).abs() < 0.06);
        }
        let (_, _, _, size) = drawn(LabelPos::Above, None, Visual::Ring);
        assert_eq!(
            size,
            label::STANDARD.0,
            "the ring's label keeps the standard size"
        );
    }

    const POSITIONS: [LabelPos; 4] = [
        LabelPos::Top,
        LabelPos::Above,
        LabelPos::Bottom,
        LabelPos::BottomEdge,
    ];

    #[test]
    fn every_visual_draws_each_label_position_in_its_own_place() {
        for (name, style) in labelled() {
            let at = |label_pos| {
                let document = rendered_with(GaugeStyle { label_pos, ..style });
                let (.., baseline, _) = label_at(&document);
                let value = caps_of(&document, "72", FontFace::Condensed.cap_height());
                (baseline, value)
            };
            let [top, above, bottom, edge] = POSITIONS.map(at);
            assert!(
                (top.0 - label::spot_baseline(label::STANDARD.0)).abs() < 0.06,
                "{name}: the top edge is the standard row"
            );
            if style.panel {
                assert_eq!(edge.0, SIZE - INSET, "{name}: the panel's bottom row");
                assert_eq!(bottom.0, edge.0, "{name}: the panel has two rows");
                assert_eq!(above.0, top.0, "{name}: the panel has two rows");
                continue;
            }
            if style.visual == Visual::Progress && style.layout == ProgressLayout::Edge {
                assert!(
                    edge.0 > bottom.0,
                    "{name}: the bottom edge sits on the strip"
                );
            } else {
                assert_eq!(
                    edge.0,
                    SIZE - INSET,
                    "{name}: the bottom edge is the bottom row"
                );
            }
            assert!(above.0 < above.1 .0, "{name}: above sits over the value");
            assert!(
                bottom.0 > bottom.1 .1,
                "{name}: bottom sits under the value"
            );
            let rows = [top.0, above.0, bottom.0, edge.0];
            for (i, a) in rows.iter().enumerate() {
                for b in &rows[i + 1..] {
                    assert!(
                        (a - b).abs() > 1.0,
                        "{name}: two positions share a row: {rows:?}"
                    );
                }
            }
        }
    }

    /// Every point of ink a shape puts down, with the half stroke it spreads by, groups applied.
    fn ink(document: &Document) -> Vec<(f32, f32, f32)> {
        fn number(tag: &str, name: &str) -> Option<f32> {
            let key = format!(" {name}=\"");
            let start = tag.find(&key)? + key.len();
            tag[start..].split('"').next()?.parse().ok()
        }
        fn terms(inner: &str) -> Vec<f32> {
            inner[..inner.find(')').expect("closed")]
                .split([' ', ','])
                .filter(|term| !term.is_empty())
                .map(|term| term.parse().expect("a number"))
                .collect()
        }
        fn segment(points: &mut Vec<(f32, f32, f32)>, a: (f32, f32), b: (f32, f32), spread: f32) {
            let steps = ((b.0 - a.0).hypot(b.1 - a.1) / 2.0).ceil().max(1.0);
            for step in 0..=steps as i32 {
                let t = step as f32 / steps;
                points.push((a.0 + (b.0 - a.0) * t, a.1 + (b.1 - a.1) * t, spread));
            }
        }
        fn path(points: &mut Vec<(f32, f32, f32)>, d: &str, spread: f32) {
            let mut tokens = String::new();
            for ch in d.chars() {
                if ch.is_ascii_alphabetic() {
                    tokens.push_str(&format!(" {ch} "));
                } else if ch == ',' {
                    tokens.push(' ');
                } else {
                    tokens.push(ch);
                }
            }
            let (mut pen, mut command, mut numbers) = ((0.0, 0.0), 'M', Vec::<f32>::new());
            for token in tokens.split_whitespace() {
                let Ok(value) = token.parse::<f32>() else {
                    command = token.chars().next().expect("a command");
                    numbers.clear();
                    continue;
                };
                numbers.push(value);
                let next = match (command, numbers.len()) {
                    ('M' | 'L', 2) => (numbers[0], numbers[1]),
                    ('H', 1) => (numbers[0], pen.1),
                    ('V', 1) => (pen.0, numbers[0]),
                    ('A', 7) => (numbers[5], numbers[6]),
                    ('C', 6) => (numbers[4], numbers[5]),
                    _ => continue,
                };
                if command == 'M' {
                    points.push((next.0, next.1, spread));
                } else {
                    segment(points, pen, next, spread);
                }
                pen = next;
                numbers.clear();
            }
        }

        let svg = document.as_str();
        let body = match (svg.find("<defs>"), svg.find("</defs>")) {
            (Some(start), Some(end)) => format!("{}{}", &svg[..start], &svg[end..]),
            _ => svg.to_owned(),
        };
        let mut stack: Vec<(f32, f32, f32, f32)> = vec![(1.0, 1.0, 0.0, 0.0)];
        let mut out = Vec::new();
        let mut rest = body.as_str();
        while let Some(at) = rest.find('<') {
            rest = &rest[at..];
            let end = rest.find('>').expect("closed");
            let tag = &rest[..=end];
            rest = &rest[end + 1..];
            let (sx, sy, tx, ty) = *stack.last().expect("the root");
            let spread = number(tag, "stroke-width").unwrap_or(0.0) / 2.0;
            let mut points = Vec::new();
            if tag.starts_with("</g") {
                stack.pop();
            } else if tag.starts_with("<g") {
                let mut frame = (sx, sy, tx, ty);
                if let Some(start) = tag.find("matrix(") {
                    let m = terms(&tag[start + 7..]);
                    frame = (sx * m[0], sy * m[3], sx * m[4] + tx, sy * m[5] + ty);
                } else if let Some(start) = tag.find("translate(") {
                    let t = terms(&tag[start + 10..]);
                    let k = tag
                        .find("scale(")
                        .map_or(1.0, |at| terms(&tag[at + 6..])[0]);
                    frame = (sx * k, sy * k, sx * t[0] + tx, sy * t[1] + ty);
                }
                if !tag.ends_with("/>") {
                    stack.push(frame);
                }
            } else if tag.starts_with("<rect") {
                let (x, y) = (
                    number(tag, "x").unwrap_or(0.0),
                    number(tag, "y").unwrap_or(0.0),
                );
                let (w, h) = (
                    number(tag, "width").unwrap_or(0.0),
                    number(tag, "height").unwrap_or(0.0),
                );
                let corners = [(x, y), (x + w, y), (x + w, y + h), (x, y + h)];
                for (i, a) in corners.iter().enumerate() {
                    if w.min(h) <= 4.0 {
                        segment(&mut points, *a, corners[(i + 1) % 4], spread);
                    } else {
                        points.push((a.0, a.1, spread));
                    }
                }
            } else if tag.starts_with("<circle") {
                let (cx, cy) = (
                    number(tag, "cx").unwrap_or(0.0),
                    number(tag, "cy").unwrap_or(0.0),
                );
                let r = number(tag, "r").unwrap_or(0.0);
                for step in 0..16 {
                    let angle = step as f32 * std::f32::consts::TAU / 16.0;
                    points.push((cx + r * angle.cos(), cy + r * angle.sin(), spread));
                }
            } else if tag.starts_with("<line") {
                let a = (
                    number(tag, "x1").unwrap_or(0.0),
                    number(tag, "y1").unwrap_or(0.0),
                );
                let b = (
                    number(tag, "x2").unwrap_or(0.0),
                    number(tag, "y2").unwrap_or(0.0),
                );
                segment(&mut points, a, b, spread);
            } else if tag.starts_with("<path") {
                let start = tag.find(" d=\"").expect("a path") + 4;
                let d = &tag[start..start + tag[start..].find('"').expect("closed")];
                path(&mut points, d, spread);
            }
            out.extend(
                points
                    .into_iter()
                    .map(|(x, y, spread)| (sx * x + tx, sy * y + ty, spread * sy.abs())),
            );
        }
        out
    }

    /// Asserts no ink of the art falls in the capitals of `text`, padded by `pad`.
    fn assert_no_ink_in(name: &str, document: &Document, text: &str, pad: f32) {
        let (left, right, baseline, size) = span_of(document, text);
        let cap = if text == "HP" {
            CAP
        } else {
            FontFace::Condensed.cap_height()
        };
        let (top, bottom) = (baseline - size * cap, baseline);
        for (x, y, spread) in ink(document) {
            let reach = pad + spread;
            assert!(
                !(x > left - reach && x < right + reach && y > top - reach && y < bottom + reach),
                "{name}: ink at ({x}, {y}) meets {text} in {left}..{right} x {top}..{bottom}"
            );
        }
    }

    #[test]
    fn the_art_clears_the_label_and_value_in_every_position() {
        let mut styles: Vec<(String, GaugeStyle)> = labelled()
            .into_iter()
            .filter(|(_, style)| style.visual != Visual::Spatter)
            .collect();
        styles.push((
            "ekg below".into(),
            GaugeStyle {
                ekg_middle: false,
                ..GaugeStyle::with_visual(Visual::Ekg)
            },
        ));
        for (name, style) in styles {
            for label_pos in POSITIONS {
                for label_size in [TextSize::Auto, TextSize::Huge] {
                    for label_align in [None, Some(LabelAlign::Left), Some(LabelAlign::Right)] {
                        let styled = GaugeStyle {
                            label_pos,
                            label_size,
                            label_align,
                            ..style
                        };
                        let document = rendered_with(styled);
                        let name = format!("{name} {label_pos:?} {label_size:?} {label_align:?}");
                        assert_no_ink_in(&name, &document, "HP", 2.0);
                        let value_in_art = style.visual == Visual::Tape
                            || style.visual == Visual::Ring
                            || style.visual.is_meter();
                        if !value_in_art && !style.panel {
                            assert_no_ink_in(&name, &document, "72", 2.0);
                        }
                        label::assert_clear(document.as_str(), "HP");
                    }
                }
            }
        }
    }

    #[test]
    fn ring_tape_and_meters_keep_their_value_inside_in_every_position() {
        for visual in [
            Visual::Ring,
            Visual::Tape,
            Visual::Vu,
            Visual::Led,
            Visual::Pointer,
            Visual::Rings,
        ] {
            for label_pos in POSITIONS {
                let document = rendered_with(GaugeStyle {
                    label_pos,
                    label_align: Some(LabelAlign::Left),
                    ..GaugeStyle::with_visual(visual)
                });
                let name = format!("{visual:?} {label_pos:?}");
                let label = caps_of(&document, "HP", CAP);
                let value = caps_of(&document, "72", FontFace::Condensed.cap_height());
                if label.1 < value.0 {
                    assert!(value.0 >= label.1 + STACK_GAP - 0.5, "{name}: too close");
                } else {
                    assert!(value.1 <= label.0 - STACK_GAP + 0.5, "{name}: too close");
                }
                let (left, ..) = span_of(&document, "72");
                assert!(
                    left > INSET + 4.0,
                    "{name}: the value follows the label to {left} instead of staying in the art"
                );
            }
        }
    }

    #[test]
    fn the_ring_clears_a_top_label() {
        for label_size in [TextSize::Auto, TextSize::Small, TextSize::Huge] {
            let document = rendered(Visual::Ring, false, label_size);
            let (_, bottom) = label_box(&document);
            let svg = document.as_str();
            let circle = &svg[svg.find("<circle").expect("the ring")..];
            let (cy, r) = (attribute(circle, " cy=\""), attribute(circle, " r=\""));
            let (top, foot) = (cy - r - RING_STROKE / 2.0, cy + r + RING_STROKE / 2.0);
            assert!(top >= bottom + 4.0, "{label_size:?}: ring top {top}");
            assert!(
                foot <= SIZE - INSET + 0.1,
                "{label_size:?}: ring foot {foot}"
            );
            label::assert_clear(svg, "HP");
        }
    }

    #[test]
    fn an_xl_label_clears_every_visual() {
        for (name, style) in labelled() {
            let document = rendered_with(GaugeStyle {
                label_size: TextSize::Huge,
                ..style
            });
            let svg = document.as_str();
            label::assert_clear(svg, "HP");
            let (_, bottom) = label_box(&document);
            for (content, baseline, size) in label::placed(svg) {
                if content != "HP" {
                    assert!(
                        !label::overlaps((0.0, bottom), label::cap_box(baseline, size)),
                        "{name}: {content} at {baseline} meets the label"
                    );
                }
            }
        }
    }

    #[test]
    fn every_gauge_path_obeys_an_explicit_label_size() {
        for path in PATHS {
            let drawn = [
                TextSize::Small,
                TextSize::Medium,
                TextSize::Large,
                TextSize::Huge,
            ]
            .map(|size| sized(path, size));
            assert_eq!(drawn, [16.0, 20.0, 26.0, 32.0], "{path}");
        }
    }

    #[test]
    fn auto_is_the_standard_size_on_every_gauge_path() {
        for path in PATHS {
            assert_eq!(sized(path, TextSize::Auto), label::STANDARD.0, "{path}");
        }
    }

    const SIZES: [TextSize; 5] = [
        TextSize::Auto,
        TextSize::Small,
        TextSize::Medium,
        TextSize::Large,
        TextSize::Huge,
    ];

    /// `text` as drawn unscaled in the condensed face: left and right edge, baseline and size.
    fn span_of(document: &Document, text: &str) -> (f32, f32, f32, f32) {
        let svg = document.as_str();
        let chunk = svg
            .split("<text")
            .skip(1)
            .map(|chunk| &chunk[..chunk.find("</text>").expect("closed")])
            .find(|chunk| label::texts(&format!("<text{chunk}</text>"))[0].0 == text)
            .unwrap_or_else(|| panic!("`{text}` is drawn in {svg}"));
        let size = attribute(chunk, "font-size=\"");
        let baseline = attribute(chunk, " y=\"");
        if chunk.contains("<tspan") {
            let glyphs = FontFace::Condensed.layout(text, true);
            let last = glyphs.last().expect("a glyph");
            let start = attribute(chunk, "<tspan x=\"") - glyphs[0].inset * size;
            return (
                start,
                start + (last.x + last.advance) * size,
                baseline,
                size,
            );
        }
        let width = FontFace::Condensed.width(text, size);
        let x = attribute(chunk, " x=\"");
        let start = match chunk.split("text-anchor=\"").nth(1).map(|rest| &rest[..3]) {
            Some("mid") => x - width / 2.0,
            Some("end") => x - width,
            _ => x,
        };
        (start, start + width, baseline, size)
    }

    #[test]
    fn graph_and_stacked_values_follow_the_label_alignment_at_every_size() {
        for visual in [
            Visual::Line,
            Visual::Bars,
            Visual::Ekg,
            Visual::Plain,
            Visual::Spatter,
            Visual::Progress,
        ] {
            for value_size in SIZES {
                for label_align in [
                    None,
                    Some(LabelAlign::Left),
                    Some(LabelAlign::Center),
                    Some(LabelAlign::Right),
                ] {
                    let document = rendered_with(GaugeStyle {
                        value_size,
                        label_align,
                        ..GaugeStyle::with_visual(visual)
                    });
                    for text in ["HP", "72"] {
                        let (left, right, ..) = span_of(&document, text);
                        let (edge, want) = match label_align.unwrap_or(LabelAlign::Center) {
                            LabelAlign::Left => (left, INSET),
                            LabelAlign::Center => ((left + right) / 2.0, SIZE / 2.0),
                            LabelAlign::Right => (right, SIZE - INSET),
                        };
                        assert!(
                            (edge - want).abs() < 0.6,
                            "{visual:?} {value_size:?} {label_align:?}: {text} at {edge}, not {want}"
                        );
                    }
                }
            }
        }
    }

    /// The vertical extent of `text`'s capitals as placed, its face's cap height being `cap`.
    fn caps_of(document: &Document, text: &str, cap: f32) -> (f32, f32) {
        let (_, baseline, size) = label::placed(document.as_str())
            .into_iter()
            .find(|(content, ..)| content == text)
            .unwrap_or_else(|| panic!("`{text}` is drawn in {}", document.as_str()));
        (baseline - size * cap, baseline)
    }

    fn assert_gap(name: &str, document: &Document) {
        let label = caps_of(document, "HP", CAP);
        let value = caps_of(document, "72", FontFace::Condensed.cap_height());
        let gap = (value.0 - label.1).max(label.0 - value.1);
        assert!(gap >= 6.0, "{name}: {gap} px between label and value");
        for (content, baseline, size) in label::placed(document.as_str()) {
            assert!(
                baseline <= SIZE && baseline - size * CAP >= 0.0,
                "{name}: {content} leaves the key"
            );
        }
    }

    #[test]
    fn the_label_and_value_keep_a_gap_at_every_size() {
        for (name, style) in labelled() {
            for label_pos in POSITIONS {
                for value_size in SIZES {
                    for label_size in [TextSize::Auto, TextSize::Small, TextSize::Huge] {
                        let document = rendered_with(GaugeStyle {
                            label_pos,
                            value_size,
                            label_size,
                            ..style
                        });
                        let name = format!("{name} {label_pos:?} {value_size:?}/{label_size:?}");
                        assert_gap(&name, &document);
                    }
                }
            }
        }
    }

    /// The markup of the `<text>` whose content is `text`.
    fn text_chunk<'d>(document: &'d Document, text: &str) -> &'d str {
        let svg = document.as_str();
        svg.split("<text")
            .skip(1)
            .map(|chunk| &chunk[..chunk.find("</text>").expect("closed")])
            .find(|chunk| label::texts(&format!("<text{chunk}</text>"))[0].0 == text)
            .unwrap_or_else(|| panic!("`{text}` is drawn in {svg}"))
    }

    #[test]
    fn the_label_follows_the_value_font_and_fits_by_its_metrics() {
        for font in [FontFace::Orbitron, FontFace::MonoLight, FontFace::Phosphor] {
            for (name, style) in labelled() {
                let family = format!(r#"font-family="{}""#, font.family());
                let styled = GaugeStyle {
                    value_font: font,
                    ..style
                };
                let document = rendered_with(styled);
                assert!(
                    text_chunk(&document, "HP").contains(&family),
                    "{name} {font:?}: {}",
                    text_chunk(&document, "HP")
                );

                let long = "SPEED";
                let gauge = Gauge {
                    style: styled,
                    ..Gauge::new(long, "72")
                };
                let document = gauge.render(false);
                let (_, _, size) = label::texts(document.as_str())
                    .into_iter()
                    .find(|(content, ..)| content == long)
                    .unwrap_or_else(|| panic!("{name} {font:?} draws the whole label"));
                assert!(
                    font.width(long, size) <= CONTENT + 0.01,
                    "{name} {font:?}: {size} px overflows"
                );
            }
        }
    }

    #[test]
    fn meters_obey_the_value_size_and_keep_it_off_their_art() {
        for visual in [Visual::Vu, Visual::Led, Visual::Pointer, Visual::Rings] {
            let size = |value_size, label_show| {
                let document = rendered_with(GaugeStyle {
                    value_size,
                    label_show,
                    ..GaugeStyle::with_visual(visual)
                });
                let (.., size) = span_of(&document, "72");
                (size, document)
            };
            let [auto, small, medium, large, huge] =
                SIZES.map(|value_size| size(value_size, true).0);
            assert!(
                small < medium && medium <= large && large <= huge,
                "{visual:?}: {small} {medium} {large} {huge}"
            );
            assert!(large > auto * 1.4, "{visual:?}: l is {large}, Auto {auto}");
            if visual != Visual::Rings {
                for value_size in [TextSize::Large, TextSize::Huge] {
                    let style = GaugeStyle {
                        value_size,
                        label_show: false,
                        ..GaugeStyle::with_visual(visual)
                    };
                    for value in ["72", "11.4k"] {
                        let document = rendered_as(style, value);
                        let name = format!("{visual:?} {value_size:?} {value}");
                        assert_no_ink_in(&name, &document, value, 1.0);
                    }
                }
            }
        }
    }

    #[test]
    fn a_ring_shrinks_a_wide_value_before_cutting_it() {
        for value_font in [FontFace::Orbitron, FontFace::Electrolize, FontFace::Aldrich] {
            for value_size in [TextSize::Auto, TextSize::Large] {
                let gauge = Gauge {
                    bucket: Some(15),
                    style: GaugeStyle {
                        value_font,
                        value_size,
                        ..GaugeStyle::with_visual(Visual::Ring)
                    },
                    ..Gauge::new("SPEED", "11.4k")
                };
                let document = gauge.render(false);
                assert!(
                    label::texts(document.as_str())
                        .iter()
                        .any(|(content, ..)| content == "11.4k"),
                    "{value_font:?} {value_size:?}: {}",
                    document.as_str()
                );
            }
        }
    }

    #[test]
    fn a_huge_label_does_not_push_the_stack_off_the_key() {
        for label_pos in [
            LabelPos::Above,
            LabelPos::Top,
            LabelPos::Bottom,
            LabelPos::BottomEdge,
        ] {
            let gauge = Gauge {
                style: GaugeStyle {
                    label_size: TextSize::Huge,
                    value_size: TextSize::Huge,
                    label_pos,
                    ..GaugeStyle::with_visual(Visual::Plain)
                },
                ..Gauge::new("HP", "72")
            };
            let document = gauge.render(false);
            let texts: Vec<&str> = document.as_str().split("<text").skip(1).collect();
            assert_eq!(texts.len(), 2, "{label_pos:?}");
            for text in texts {
                let (baseline, size) = (attribute(text, " y=\""), attribute(text, "font-size=\""));
                assert!(
                    baseline <= SIZE && baseline - size * CAP >= 0.0,
                    "{label_pos:?}: {size} px text at {baseline}"
                );
            }
        }
    }
}
