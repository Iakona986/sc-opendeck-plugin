//! The Navigation dial: where the player is (LOC) and the quantum drive's travel (QT) on one dial.

use serde_json::Value as Json;

use crate::keys::encoder::{Effect, Gesture, Ignored};
use crate::keys::places::{Fix, Notice, PlaceView};
use crate::keys::quantum_drive;
use crate::keys::quantum_travel::{self, Flight, Phase};
use crate::keys::KeyInstance;
use crate::outbound::KeyUpdate;
use crate::render::fit::{fit_in, Slot};
use crate::render::font::Face as FontFace;
use crate::render::quantum_face::{self, Arrival, Badge};
use crate::render::svg::{n, Anchor, Svg};
use crate::style::{self, Rgb, Role, Shade, Theme};
use crate::tick::RenderContext;

use super::mission::{CURSOR_BLINK, CURSOR_LINGER};
use super::paint::Ink;
use super::{keys as look_keys, publish, segment, side_bars, BarMotion, Look, Marks, Style, W};

pub mod keys {
    pub const START: &str = "navd_start";
    pub const AUTO: &str = "navd_auto";
    pub const PUSH: &str = "navd_push";
    pub const READY: &str = crate::keys::quantum_drive::keys::READY_COLOR;
    pub const SPOOL: &str = "navd_spool_color";
}

/// Destination names longer than this are cut with an ellipsis.
const NAME_CHARS: usize = 14;
/// A breadcrumb longer than this keeps its first and last parent.
const CRUMB_CHARS: usize = 20;
pub(super) const LEFT: f32 = 10.0;
pub(super) const RIGHT: f32 = W - 10.0;
pub(super) const HEADER: f32 = 17.0;
pub(super) const FOOTER: f32 = 95.0;
pub(super) const SMALL: f32 = 12.0;
pub(super) const TITLE: f32 = 15.0;
const CRUMB: f32 = 12.0;
const TAB_W: f32 = 30.0;
pub(super) const TAB_TOP: f32 = 3.0;
pub(super) const TAB_H: f32 = 18.0;
pub(super) const TAB_TEXT: f32 = 14.0;
const PAGE_TEXT: f32 = 14.0;
/// Where the place name starts, right of the depth ladder.
const PRIMARY: f32 = 30.0;
const LADDER: f32 = 17.0;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum View {
    Loc,
    Qt,
}

impl View {
    fn other(self) -> Self {
        match self {
            View::Loc => View::Qt,
            View::Qt => View::Loc,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Push {
    Swap,
    QuantumMode,
    Nothing,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct NavStyle {
    pub quantum_first: bool,
    /// QT takes over while the drive aligns or travels.
    pub auto: bool,
    pub push: Push,
    /// The one colour besides the dial's own: the drive is ready to jump.
    pub ready: Rgb,
    /// The spool chip and side bars while the drive spools and calibrates.
    pub active: Rgb,
}

impl NavStyle {
    #[must_use]
    pub fn from_settings(settings: &Json) -> Self {
        Self {
            quantum_first: style::text(settings, keys::START) == Some("quantum"),
            auto: style::flag(settings, keys::AUTO, true),
            push: match style::text(settings, keys::PUSH) {
                Some("qt") => Push::QuantumMode,
                Some("none") => Push::Nothing,
                _ => Push::Swap,
            },
            ready: style::color(settings, keys::READY, Shade::Role(Role::Ready)),
            active: style::color(settings, keys::SPOOL, Shade::Role(Role::Caution)),
        }
    }
}

/// The instruments' look, phosphor where unset: one colour without the HUD glow.
#[must_use]
pub fn look_of(settings: &Json) -> Look {
    let mut look = Look::from_settings(settings);
    if style::text(settings, look_keys::STYLE).is_none() {
        look.style = Style::Hud;
        look.glow = false;
    }
    look
}

/// The face for words: VT323 with the phosphor look, otherwise the condensed sans.
pub(super) fn word_face(font: FontFace) -> FontFace {
    if font == FontFace::Phosphor {
        FontFace::Phosphor
    } else {
        FontFace::Condensed
    }
}

/// VT323 is drawn larger so its capitals stand as tall as the other faces'.
pub(super) fn grow(face: FontFace) -> f32 {
    if face == FontFace::Phosphor {
        FontFace::Condensed.cap_height() / face.cap_height()
    } else {
        1.0
    }
}

fn grown(slot: Slot, face: FontFace) -> Slot {
    let scale = grow(face);
    Slot::new(slot.width, slot.nominal * scale, slot.min * scale)
}

pub(super) fn word_width(font: FontFace, text: &str, size: f32) -> f32 {
    let face = word_face(font);
    face.width(text, size * grow(face))
}

/// One dial's own state.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub struct NavDial {
    /// A push swapped the view while the quantum phase was this kind; a new phase undoes it.
    swapped_in: Option<u8>,
    /// Levels above the deepest place.
    up: u8,
    /// In flight: countdown, distance or speed first.
    qt_page: u8,
}

/// What the dial reads besides its settings.
pub struct NavInput<'a> {
    pub phase: &'a Phase,
    pub places: &'a PlaceView,
    pub mission: &'a crate::keys::mission::MissionView,
    /// Where a tap landed on the 200x100 segment, when the app says.
    pub tap: Option<[u32; 2]>,
}

fn kind(phase: &Phase) -> u8 {
    match phase {
        Phase::NoData => 0,
        Phase::NoDrive => 1,
        Phase::Off => 2,
        Phase::Standby { .. } => 3,
        Phase::Spooling { .. } => 4,
        Phase::Charged { .. } => 5,
        Phase::Aligning { .. } => 10,
        Phase::RampUp { .. } => 6,
        Phase::InFlight(_) => 7,
        Phase::Arriving { .. } => 8,
        Phase::Cooldown { .. } => 9,
    }
}

fn busy(phase: &Phase) -> bool {
    matches!(
        phase,
        Phase::Spooling { .. }
            | Phase::Charged { .. }
            | Phase::Aligning { .. }
            | Phase::RampUp { .. }
            | Phase::InFlight(_)
            | Phase::Arriving { .. }
    )
}

#[must_use]
pub fn view(style: NavStyle, dial: NavDial, phase: &Phase) -> View {
    let auto = if style.quantum_first || (style.auto && busy(phase)) {
        View::Qt
    } else {
        View::Loc
    };
    if dial.swapped_in == Some(kind(phase)) {
        auto.other()
    } else {
        auto
    }
}

fn focus(dial: NavDial, depth: usize) -> usize {
    depth.saturating_sub(1 + usize::from(dial.up))
}

impl NavDial {
    /// Levels above the deepest place, held inside a chain `depth` places deep.
    #[must_use]
    pub fn up(self, depth: usize) -> usize {
        usize::from(self.up).min(depth.saturating_sub(1))
    }

    /// One level out; past the top, back to the deepest place.
    pub fn zoom_out_wrapping(&mut self, depth: usize) {
        let next = self.up(depth) + 1;
        self.up = if next >= depth {
            0
        } else {
            u8::try_from(next).unwrap_or(0)
        };
    }
}

/// Push swaps LOC and QT (on release), turn zooms the chain or steps the flight pages, hold resets.
pub fn apply(
    dial: &mut NavDial,
    gesture: Gesture,
    settings: &Json,
    input: &NavInput<'_>,
) -> Effect {
    let style = NavStyle::from_settings(settings);
    let shown = view(style, *dial, input.phase);
    let before = *dial;
    match gesture {
        Gesture::Rotate(ticks) => match shown {
            View::Loc => {
                let deepest = input.places.chain.len().saturating_sub(1);
                let up = (i64::from(dial.up) - i64::from(ticks)).clamp(0, deepest as i64);
                dial.up = u8::try_from(up).unwrap_or(0);
            }
            View::Qt if matches!(input.phase, Phase::InFlight(_)) => {
                let page = (i64::from(dial.qt_page) + i64::from(ticks)).rem_euclid(3);
                dial.qt_page = u8::try_from(page).unwrap_or(0);
            }
            View::Qt => {}
        },
        Gesture::Press => {
            return match style.push {
                Push::QuantumMode => Effect::Fire(quantum_drive::QUANTUM_MODE_ACTION),
                Push::Swap => Effect::Ignored(Ignored::NoMovement),
                Push::Nothing => Effect::Ignored(Ignored::Unconfigured),
            }
        }
        Gesture::Release => {
            if style.push != Push::Swap {
                return Effect::Ignored(Ignored::Release);
            }
            swap(dial, input.phase);
        }
        Gesture::Hold | Gesture::LongTouch => *dial = NavDial::default(),
        Gesture::Tap => match input.tap {
            Some(at) => touch(dial, at, shown, input, settings),
            None if style.push == Push::Swap => swap(dial, input.phase),
            None => {}
        },
    }
    if *dial == before {
        Effect::Ignored(Ignored::NoMovement)
    } else {
        Effect::Moved
    }
}

fn swap(dial: &mut NavDial, phase: &Phase) {
    let now = kind(phase);
    dial.swapped_in = if dial.swapped_in == Some(now) {
        None
    } else {
        Some(now)
    };
}

fn touch(dial: &mut NavDial, at: [u32; 2], shown: View, input: &NavInput<'_>, settings: &Json) {
    #[allow(clippy::cast_precision_loss)] // a point on a 200x100 segment
    let (x, y) = (at[0] as f32, at[1] as f32);
    if y > TAB_TOP + TAB_H + 4.0 {
        return;
    }
    for (tab, left, right) in tabs() {
        if (left - 3.0..=right + 3.0).contains(&x) {
            if tab != shown {
                swap(dial, input.phase);
            }
            return;
        }
    }
    if shown == View::Loc {
        let depth = input.places.chain.len();
        let font = look_of(settings).font;
        for (level, left, right, _) in crumbs(&input.places.chain, focus(*dial, depth), font) {
            if level < depth && (left..=right).contains(&x) {
                dial.up = u8::try_from(depth - 1 - level).unwrap_or(0);
            }
        }
    }
}

/// The LOC and QT tabs at the header's right: which, left edge, right edge.
fn tabs() -> [(View, f32, f32); 2] {
    let qt_left = RIGHT - TAB_W;
    let loc_right = qt_left - 3.0;
    [
        (View::Loc, loc_right - TAB_W, loc_right),
        (View::Qt, qt_left, RIGHT),
    ]
}

/// The parents of the place in focus, with where each sits: level, left, right, text.
fn crumbs(chain: &[String], focus: usize, font: FontFace) -> Vec<(usize, f32, f32, String)> {
    let parents = &chain[..focus.min(chain.len())];
    let joined = parents.join(" / ");
    let shown: Vec<(usize, String)> = if joined.chars().count() > CRUMB_CHARS && parents.len() > 2 {
        vec![
            (0, parents[0].clone()),
            (usize::MAX, "…".to_owned()),
            (parents.len() - 1, parents[parents.len() - 1].clone()),
        ]
    } else {
        parents.iter().cloned().enumerate().collect()
    };
    let placed = place(shown, font);
    match (placed.last(), parents.last()) {
        (Some(last), Some(nearest)) if last.2 > header_room() && parents.len() > 1 => place(
            vec![
                (usize::MAX, "…".to_owned()),
                (parents.len() - 1, nearest.clone()),
            ],
            font,
        ),
        _ => placed,
    }
}

fn place(shown: Vec<(usize, String)>, font: FontFace) -> Vec<(usize, f32, f32, String)> {
    let separator = word_width(font, " / ", CRUMB);
    let mut x = LEFT;
    let mut out = Vec::with_capacity(shown.len());
    for (level, text) in shown {
        let width = word_width(font, &text, CRUMB);
        out.push((level, x, x + width, text));
        x += width + separator;
    }
    out
}

#[must_use]
#[allow(clippy::too_many_arguments)] // the dial, the travel phase and when it was named, the places
pub fn render(
    context: &str,
    key: &KeyInstance,
    ctx: &RenderContext<'_>,
    dial: NavDial,
    phase: &Phase,
    named_at: Option<u64>,
    places: &PlaceView,
    already_showing: impl FnOnce(&str) -> bool,
) -> Option<KeyUpdate> {
    let look = look_of(&key.settings);
    let style = NavStyle::from_settings(&key.settings);
    let shown = view(style, dial, phase);
    let live = ctx.frame.is_some();
    let marks = Marks::of(ctx);
    let stale = marks.veiled();
    let name = Name::of(phase, named_at, ctx.tick);
    let moving =
        shown == View::Qt && (quantum_drive::animates(phase) || spool_working(phase)) && !stale;
    let step = if moving {
        quantum_drive::motion_step(phase, ctx.tick)
    } else {
        0
    };
    let depth = places.chain.len();
    let up = usize::from(dial.up).min(depth.saturating_sub(1));
    let digest = format!(
        "navdial{shown:?}\u{1f}{up}\u{1f}{}\u{1f}{places:?}\u{1f}{phase:?}\u{1f}{step}\u{1f}{name:?}\u{1f}{}\u{1f}{}\u{1f}{style:?}",
        dial.qt_page,
        marks.digest(),
        look.digest(),
    );
    if already_showing(&digest) {
        return None;
    }
    #[allow(clippy::cast_precision_loss)] // below MOTION_STEPS
    let motion = step as f32 / quantum_drive::MOTION_STEPS as f32;
    let document = segment(&look, live, stale, |svg, ink| {
        match shown {
            View::Loc => location(svg, ink, places, up),
            View::Qt => quantum(
                svg,
                ink,
                dial.qt_page,
                phase,
                name,
                motion,
                style.ready,
                style.active,
            ),
        }
        draw_tabs(svg, ink, shown);
    });
    publish(context, key, digest, &document, marks)
}

/// The grey, centred word a dial shows when it has nothing to show.
pub(super) fn absent(svg: &mut Svg, ink: &Ink, word: &str) {
    absent_in(&Theme::current(), svg, ink, word);
}

fn absent_in(theme: &Theme, svg: &mut Svg, ink: &Ink, word: &str) {
    label(
        svg,
        ink,
        W / 2.0,
        centred(ink, 20.0, 62.0),
        20.0,
        theme.get(Role::Absent),
        Anchor::Middle,
        word,
    );
}

#[allow(clippy::too_many_arguments)] // a line of text and where it goes
pub(super) fn label(
    svg: &mut Svg,
    ink: &Ink,
    x: f32,
    baseline: f32,
    size: f32,
    color: Rgb,
    anchor: Anchor,
    text: &str,
) {
    let face = word_face(ink.font);
    svg.text_in(
        x,
        baseline,
        size * grow(face),
        color,
        anchor,
        text,
        None,
        face,
        false,
    );
}

#[allow(clippy::too_many_arguments)] // a line of text and where it goes
pub(super) fn fitted(
    svg: &mut Svg,
    ink: &Ink,
    x: f32,
    baseline: f32,
    slot: Slot,
    color: Rgb,
    anchor: Anchor,
    text: &str,
) {
    let face = word_face(ink.font);
    let fitted = fit_in(text, grown(slot, face), face, false);
    svg.text_in(
        x,
        baseline,
        fitted.size,
        color,
        anchor,
        &fitted.text,
        None,
        face,
        false,
    );
}

#[allow(clippy::too_many_arguments)] // a line of text and where it goes
pub(super) fn big(
    svg: &mut Svg,
    ink: &Ink,
    x: f32,
    baseline: f32,
    slot: Slot,
    color: Rgb,
    anchor: Anchor,
    text: &str,
) {
    let fitted = fit_in(text, grown(slot, ink.font), ink.font, false);
    svg.text_in(
        x,
        baseline,
        fitted.size,
        color,
        anchor,
        &fitted.text,
        None,
        ink.font,
        false,
    );
}

/// A reading in fixed-width digits, so it keeps its size and place as its digits change.
#[allow(clippy::too_many_arguments)] // a line of text and where it goes
pub(super) fn steady(
    svg: &mut Svg,
    ink: &Ink,
    x: f32,
    baseline: f32,
    slot: Slot,
    color: Rgb,
    anchor: Anchor,
    text: &str,
) {
    let fitted = fit_in(text, grown(slot, ink.font), ink.font, true);
    svg.text_in(
        x,
        baseline,
        fitted.size,
        color,
        anchor,
        &fitted.text,
        None,
        ink.font,
        true,
    );
}

/// [`steady`] centred on `middle`: `drop` is the baseline's offset at the slot's full size, and it
/// shrinks with the text, so a reading fitted smaller stays centred instead of sinking.
#[allow(clippy::too_many_arguments)] // a line of text and where it goes
pub(super) fn steady_centred(
    svg: &mut Svg,
    ink: &Ink,
    x: f32,
    (middle, drop): (f32, f32),
    slot: Slot,
    color: Rgb,
    anchor: Anchor,
    text: &str,
) {
    let slot = grown(slot, ink.font);
    let fitted = fit_in(text, slot, ink.font, true);
    svg.text_in(
        x,
        middle + drop * fitted.size / slot.nominal,
        fitted.size,
        color,
        anchor,
        &fitted.text,
        None,
        ink.font,
        true,
    );
}

/// A reading in the label face with fixed-width digits.
#[allow(clippy::too_many_arguments)] // a line of text and where it goes
pub(super) fn steady_label(
    svg: &mut Svg,
    ink: &Ink,
    x: f32,
    baseline: f32,
    slot: Slot,
    color: Rgb,
    anchor: Anchor,
    text: &str,
) {
    let face = word_face(ink.font);
    let fitted = fit_in(text, grown(slot, face), face, true);
    svg.text_in(
        x,
        baseline,
        fitted.size,
        color,
        anchor,
        &fitted.text,
        None,
        face,
        true,
    );
}

/// How wide `steady` draws `text` at `size`, before any fitting.
pub(super) fn steady_width(ink: &Ink, text: &str, size: f32) -> f32 {
    ink.font.tabular_width(text, size * grow(ink.font))
}

/// The baseline that centres capitals of `size` on `middle`.
pub(super) fn centred(ink: &Ink, size: f32, middle: f32) -> f32 {
    let face = word_face(ink.font);
    middle + size * grow(face) * face.cap_height() / 2.0
}

/// A word in a box: filled when selected, outlined when it can be selected.
#[allow(clippy::too_many_arguments)] // a box, its word and its state
pub(super) fn pill(
    svg: &mut Svg,
    ink: &Ink,
    left: f32,
    right: f32,
    top: f32,
    height: f32,
    size: f32,
    word: &str,
    active: bool,
    color: Rgb,
) {
    let theme = Theme::current();
    if active {
        svg.rect(
            left,
            top,
            right - left,
            height,
            2.0,
            &color.to_string(),
            1.0,
        );
    } else {
        svg.raw(&format!(
            r#"<rect x="{}" y="{}" width="{}" height="{}" rx="2" fill="none" stroke="{}" stroke-width="1"/>"#,
            n(left + 0.5),
            n(top + 0.5),
            n(right - left - 1.0),
            n(height - 1.0),
            ink.faded(color, 0.45)
        ));
    }
    let ink_color = if active {
        theme.get(Role::Face)
    } else {
        ink.faded(ink.label, 0.8)
    };
    label(
        svg,
        ink,
        (left + right) / 2.0,
        centred(ink, size, top + height / 2.0),
        size,
        ink_color,
        Anchor::Middle,
        word,
    );
}

fn draw_tabs(svg: &mut Svg, ink: &Ink, shown: View) {
    for (tab, left, right) in tabs() {
        let word = if tab == View::Loc { "LOC" } else { "QT" };
        pill(
            svg,
            ink,
            left,
            right,
            TAB_TOP,
            TAB_H,
            TAB_TEXT,
            word,
            tab == shown,
            ink.accent,
        );
    }
}

/// Where the header's text may run before the tabs.
fn header_room() -> f32 {
    tabs()[0].1 - 6.0
}

/// The place in focus: one line from 34 down to 24, then two lines, then cut.
fn primary(svg: &mut Svg, ink: &Ink, name: &str, color: Rgb, centre: f32) {
    let width = RIGHT - PRIMARY;
    let one = fit_in(
        name,
        grown(Slot::new(width, 34.0, 24.0), ink.font),
        ink.font,
        false,
    );
    if one.text == name {
        svg.text_in(
            PRIMARY,
            centre + one.size * ink.font.cap_height() / 2.0,
            one.size,
            color,
            Anchor::Start,
            &one.text,
            None,
            ink.font,
            false,
        );
        return;
    }
    let words: Vec<&str> = name.split_whitespace().collect();
    let split = (1..words.len())
        .min_by_key(|cut| {
            let first = words[..*cut].join(" ").chars().count();
            let second = words[*cut..].join(" ").chars().count();
            first.abs_diff(second)
        })
        .unwrap_or(words.len());
    let lines = [words[..split].join(" "), words[split..].join(" ")];
    for (row, text) in lines.iter().filter(|text| !text.is_empty()).enumerate() {
        #[allow(clippy::cast_precision_loss)] // two lines
        let baseline = centre - 3.0 + row as f32 * 22.0;
        big(
            svg,
            ink,
            PRIMARY,
            baseline,
            Slot::new(width, 21.0, 12.0),
            color,
            Anchor::Start,
            text,
        );
    }
}

/// One dot per place, top to bottom; the place in focus bright, ringed when zoomed out.
fn ladder(
    svg: &mut Svg,
    ink: &Ink,
    depth: usize,
    focus: usize,
    zoomed: bool,
    centre: f32,
    ghost: bool,
) {
    if depth == 0 {
        return;
    }
    #[allow(clippy::cast_precision_loss)] // sixteen at most
    let gap = if depth > 1 {
        (36.0 / (depth - 1) as f32).min(11.0)
    } else {
        0.0
    };
    #[allow(clippy::cast_precision_loss)]
    let top = centre - gap * (depth - 1) as f32 / 2.0;
    #[allow(clippy::cast_precision_loss)]
    let y_of = |index: usize| top + gap * index as f32;
    if depth > 1 {
        svg.raw(&format!(
            r#"<path d="M{LADDER} {}V{}" stroke="{}" stroke-width="1.5"/>"#,
            n(y_of(0)),
            n(y_of(depth - 1)),
            ink.faded(ink.accent, 0.4)
        ));
    }
    for index in 0..depth {
        let y = y_of(index);
        if index == focus {
            svg.raw(&format!(
                r#"<circle cx="{LADDER}" cy="{}" r="3.5" fill="{}"/>"#,
                n(y),
                ink.accent
            ));
            if zoomed {
                svg.raw(&format!(
                    r#"<circle cx="{LADDER}" cy="{}" r="6.5" fill="none" stroke="{}" stroke-width="1.5"/>"#,
                    n(y),
                    ink.accent
                ));
            }
        } else if index < focus {
            svg.raw(&format!(
                r#"<circle cx="{LADDER}" cy="{}" r="2.5" fill="{}"/>"#,
                n(y),
                ink.faded(ink.accent, 0.7)
            ));
        } else {
            svg.raw(&format!(
                r#"<circle cx="{LADDER}" cy="{}" r="2.5" fill="{}" stroke="{}" stroke-width="1.2"/>"#,
                n(y),
                ink.glass,
                ink.faded(ink.accent, 0.7)
            ));
        }
    }
    if ghost {
        svg.raw(&format!(
            r#"<circle cx="{LADDER}" cy="{}" r="3" fill="none" stroke="{}" stroke-width="1.2" stroke-dasharray="2 2"/>"#,
            n(y_of(depth - 1) + gap.max(9.0)),
            ink.faded(ink.accent, 0.6)
        ));
    }
}

fn location(svg: &mut Svg, ink: &Ink, places: &PlaceView, up: usize) {
    let theme = Theme::current();
    let chain = &places.chain;
    let depth = chain.len();
    let dim = ink.faded(ink.label, 0.7);
    let fix = places.fix();
    if depth == 0 {
        label(svg, ink, LEFT, HEADER, TITLE, dim, Anchor::Start, "--");
        let centre = 52.0;
        if fix == Fix::NoData {
            absent(svg, ink, "NO DATA");
            return;
        }
        for row in 0..3u8 {
            svg.raw(&format!(
                r#"<circle cx="{LADDER}" cy="{}" r="2.5" fill="none" stroke="{dim}" stroke-width="1.2"/>"#,
                n(centre - 10.0 + f32::from(row) * 10.0)
            ));
        }
        big(
            svg,
            ink,
            PRIMARY,
            centre + 10.0,
            Slot::new(RIGHT - PRIMARY, 30.0, 14.0),
            dim,
            Anchor::Start,
            "ACQUIRING",
        );
        fitted(
            svg,
            ink,
            LEFT,
            FOOTER,
            Slot::new(100.0, SMALL, 8.0),
            dim,
            Anchor::Start,
            "NO FIX YET",
        );
        return;
    }
    let holding = matches!(fix, Fix::Holding(_));
    if holding {
        svg.raw(r#"<g opacity="0.45">"#);
    }
    let focus = depth - 1 - up;
    let entered = match &places.notice {
        Some(Notice::Entered { name, lit, .. }) if up == 0 => Some((name, *lit)),
        _ => None,
    };
    let crumbs = if entered.is_some() {
        label(
            svg,
            ink,
            LEFT,
            HEADER,
            TITLE,
            ink.accent,
            Anchor::Start,
            "ENTERED",
        );
        Vec::new()
    } else {
        crumbs(chain, focus, ink.font)
    };
    if crumbs.is_empty() && entered.is_none() {
        label(svg, ink, LEFT, HEADER, TITLE, dim, Anchor::Start, "--");
    }
    let room = header_room();
    for (index, (_, left, right, text)) in crumbs.iter().enumerate() {
        if *right > room {
            break;
        }
        label(
            svg,
            ink,
            *left,
            HEADER,
            CRUMB,
            ink.label,
            Anchor::Start,
            text,
        );
        if index + 1 < crumbs.len() && crumbs[index + 1].2 <= room {
            label(
                svg,
                ink,
                *right + word_width(ink.font, " ", CRUMB),
                HEADER,
                CRUMB,
                dim,
                Anchor::Start,
                "/",
            );
        }
    }
    let centre = if up > 0 { 46.0 } else { 52.0 };
    let left_notice = matches!(places.notice, Some(Notice::Left { .. }));
    ladder(svg, ink, depth, focus, up > 0, centre, left_notice);
    match entered {
        Some((name, lit)) => {
            let (left, width) = (PRIMARY - 5.0, RIGHT - PRIMARY + 8.0);
            let text = if lit {
                svg.rect(left, 27.0, width, 50.0, 3.0, &ink.accent.to_string(), 1.0);
                theme.get(Role::Face)
            } else {
                svg.raw(&format!(
                    r#"<rect x="{}" y="27.75" width="{}" height="48.5" rx="3" fill="none" stroke="{}" stroke-width="1.5"/>"#,
                    n(left + 0.75),
                    n(width - 1.5),
                    ink.accent
                ));
                ink.accent
            };
            primary(svg, ink, name, text, centre);
        }
        None => primary(svg, ink, &chain[focus], ink.value, centre),
    }
    if up > 0 {
        let inside = chain[focus + 1..].join(" / ");
        fitted(
            svg,
            ink,
            PRIMARY,
            76.0,
            Slot::new(RIGHT - PRIMARY, SMALL, 8.0),
            dim,
            Anchor::Start,
            &format!("IN: {inside}"),
        );
    }
    if holding {
        svg.raw("</g>");
    }

    let count = format!("{} / {depth}", focus + 1);
    let right_text = |svg: &mut Svg, color: Rgb, text: &str| {
        label(svg, ink, RIGHT, FOOTER, SMALL, color, Anchor::End, text);
        RIGHT - word_width(ink.font, text, SMALL)
    };
    let right_edge = match (&fix, &places.notice) {
        (Fix::Holding(_), _) => right_text(svg, ink.accent, "UPDATING"),
        (_, Some(Notice::Entered { seconds, .. })) if up == 0 => {
            right_text(svg, dim, &format!("{seconds} S"))
        }
        (_, Some(Notice::Left { .. })) => right_text(svg, dim, &count),
        (_, Some(Notice::Arrived)) if up == 0 => quantum_face::badge(
            svg,
            RIGHT,
            FOOTER - 11.0,
            10.0,
            "ARRIVED",
            Badge::Filled,
            ink.accent,
        ),
        _ if places.armistice && up == 0 => quantum_face::badge(
            svg,
            RIGHT,
            FOOTER - 11.0,
            10.0,
            "ARMISTICE",
            Badge::Outlined,
            ink.accent,
        ),
        _ => {
            let hint = if depth == 1 {
                "SYSTEM LEVEL"
            } else if up == 0 {
                "TURN = ZOOM OUT"
            } else if focus == 0 {
                "TOP"
            } else {
                "HOLD = BACK"
            };
            right_text(svg, dim, hint)
        }
    };
    let (left, left_color) = match (&fix, &places.notice, &places.jurisdiction) {
        (Fix::Holding(seconds), _, _) => (format!("LAST FIX {seconds} S"), dim),
        (_, Some(Notice::Entered { was: Some(was), .. }), _) if up == 0 => {
            (format!("WAS: {was}"), dim)
        }
        (_, Some(Notice::Left { name }), _) => (format!("LEFT: {name}"), dim),
        (_, _, Some(jurisdiction)) if up == 0 => (jurisdiction.clone(), ink.label),
        _ => (count.clone(), if up > 0 { ink.accent } else { dim }),
    };
    fitted(
        svg,
        ink,
        LEFT,
        FOOTER,
        Slot::new((right_edge - 6.0 - LEFT).clamp(30.0, 110.0), SMALL, 8.0),
        left_color,
        Anchor::Start,
        &left,
    );
}

/// A new destination types at one character every this many ticks: slower than a Mission
/// objective, as a name is short enough to vanish at that rate.
const NAME_TICKS_PER_CHAR: u64 = 2;

/// Ticks a destination of `chars` characters takes to type out.
fn name_ticks(chars: usize) -> u64 {
    u64::try_from(chars)
        .unwrap_or(u64::MAX)
        .saturating_mul(NAME_TICKS_PER_CHAR)
        .max(1)
}

/// How the destination's line draws this pass: a new name types out like a new Mission objective,
/// and with no name a cursor blinks where one will be typed.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub(super) struct Name {
    /// Ticks since the game named the destination, while it types and its cursor lingers.
    typing: Option<u64>,
    /// The cursor's blink is on.
    blink: bool,
}

impl Name {
    fn of(phase: &Phase, named_at: Option<u64>, tick: u64) -> Self {
        let destination = match phase {
            Phase::Spooling { destination, .. }
            | Phase::Charged { destination, .. }
            | Phase::Aligning { destination }
            | Phase::RampUp { destination } => destination.as_ref(),
            _ => return Self::default(),
        };
        let typing = destination.zip(named_at).and_then(|(name, at)| {
            let chars = quantum_travel::destination(Some(name), NAME_CHARS)
                .chars()
                .count();
            let elapsed = tick.saturating_sub(at);
            (elapsed < name_ticks(chars) + CURSOR_LINGER).then_some(elapsed)
        });
        let beat = typing.unwrap_or(tick);
        let waiting =
            typing.is_some() || (destination.is_none() && !matches!(phase, Phase::Charged { .. }));
        Self {
            typing,
            blink: waiting && (beat / CURSOR_BLINK).is_multiple_of(2),
        }
    }
}

/// The destination in large type at `baseline`, typed out while `name` says so; a blinking cursor
/// alone while the game names none.
fn name_line(
    svg: &mut Svg,
    ink: &Ink,
    baseline: f32,
    slot: Slot,
    color: Rgb,
    destination: Option<&String>,
    name: Name,
) {
    let Some(destination) = destination else {
        if name.blink {
            cursor(svg, ink, LEFT, baseline, grown(slot, ink.font).nominal);
        }
        return;
    };
    let text = quantum_travel::destination(Some(destination), NAME_CHARS);
    let fitted = fit_in(&text, grown(slot, ink.font), ink.font, false);
    let Some(elapsed) = name.typing else {
        svg.text_in(
            LEFT,
            baseline,
            fitted.size,
            color,
            Anchor::Start,
            &fitted.text,
            None,
            ink.font,
            false,
        );
        return;
    };
    let chars = text.chars().count();
    let take = usize::try_from(elapsed / NAME_TICKS_PER_CHAR).unwrap_or(usize::MAX);
    let part: String = fitted.text.chars().take(take).collect();
    svg.text_in(
        LEFT,
        baseline,
        fitted.size,
        color,
        Anchor::Start,
        &part,
        None,
        ink.font,
        false,
    );
    if elapsed < name_ticks(chars) || name.blink {
        let x = LEFT + ink.font.width(&part, fitted.size);
        cursor(svg, ink, x, baseline, fitted.size);
    }
}

/// The Mission dial's typing cursor: an accent block after the last character.
fn cursor(svg: &mut Svg, ink: &Ink, x: f32, baseline: f32, size: f32) {
    svg.rect(
        x + 1.5,
        baseline - size * 0.75,
        size * 0.45,
        size * 0.85,
        0.0,
        &ink.accent.to_string(),
        1.0,
    );
}

fn header(svg: &mut Svg, ink: &Ink, title: &str, state: &str, state_color: Rgb) {
    label(
        svg,
        ink,
        LEFT,
        HEADER,
        TITLE,
        ink.label,
        Anchor::Start,
        title,
    );
    let room = header_room() - LEFT - word_width(ink.font, title, TITLE) - 6.0;
    fitted(
        svg,
        ink,
        header_room(),
        HEADER,
        Slot::new(room, TITLE, 8.0),
        state_color,
        Anchor::End,
        state,
    );
}

/// A centred footer line under an absent word: what would bring the view to life.
fn hint(svg: &mut Svg, ink: &Ink, color: Rgb, text: &str) {
    fitted(
        svg,
        ink,
        W / 2.0,
        FOOTER,
        Slot::new(RIGHT - LEFT, SMALL, 8.0),
        color,
        Anchor::Middle,
        text,
    );
}

/// Spooling or calibrating, as opposed to spooled and waiting for a destination.
fn spool_working(phase: &Phase) -> bool {
    matches!(phase, Phase::Spooling { spool, calibration, .. }
        if quantum_travel::spool_word(*spool, *calibration) != "SPOOLED")
}

/// The spool state as a chip in place of the title, like the flight dial's TERRAIN chip: filled
/// and breathing at `breath` while the drive works, an outline while it waits.
fn spool_chip(svg: &mut Svg, ink: &Ink, word: &str, color: Rgb, breath: Option<f32>) {
    let width = word_width(ink.font, word, TAB_TEXT) + 14.0;
    let text = match breath {
        Some(motion) => {
            let swell = 0.5 + 0.5 * (std::f32::consts::TAU * motion).cos();
            svg.raw(&format!(r#"<g opacity="{}">"#, n(0.55 + 0.45 * swell)));
            svg.rect(LEFT, TAB_TOP, width, TAB_H, 3.0, &color.to_string(), 1.0);
            Theme::current().get(Role::Face)
        }
        None => {
            svg.raw(&format!(
                r#"<g><rect x="{}" y="{}" width="{}" height="{}" rx="3" fill="none" stroke="{color}" stroke-width="1.5"/>"#,
                n(LEFT + 0.75),
                n(TAB_TOP + 0.75),
                n(width - 1.5),
                n(TAB_H - 1.5)
            ));
            color
        }
    };
    label(
        svg,
        ink,
        LEFT + width / 2.0,
        centred(ink, TAB_TEXT, TAB_TOP + TAB_H / 2.0),
        TAB_TEXT,
        text,
        Anchor::Middle,
        word,
    );
    svg.raw("</g>");
}

#[allow(clippy::too_many_arguments)] // the view, its phase and its colours
fn quantum(
    svg: &mut Svg,
    ink: &Ink,
    qt_page: u8,
    phase: &Phase,
    name: Name,
    motion: f32,
    ready: Rgb,
    active: Rgb,
) {
    let theme = Theme::current();
    let align = ink.accent;
    let ready = ink.status(ready);
    let active = ink.status(active);
    let cooling = ink.status(theme.get(Role::Danger));
    // Mode purple, like the Quantum Drive key's travel colour.
    let travel = ink.status(theme.get(Role::Mode));
    let dim = ink.faded(ink.label, 0.7);
    let name_slot = Slot::new(RIGHT - LEFT, 26.0, 12.0);
    match phase {
        Phase::NoData => {
            header(svg, ink, "QUANTUM", "—", dim);
            absent(svg, ink, "NO DATA");
        }
        Phase::NoDrive => {
            header(svg, ink, "QUANTUM", "", dim);
            absent(svg, ink, "NO QD");
        }
        Phase::Off => {
            header(svg, ink, "QUANTUM", "OFF", dim);
            absent(svg, ink, "QD OFF");
            hint(svg, ink, dim, "POWER TO ENABLE");
        }
        Phase::Standby { mode, .. } => {
            header(svg, ink, "QUANTUM", mode, ink.label);
            absent(svg, ink, "QD OFF");
            hint(svg, ink, ink.label, "NAV MODE TO ENABLE");
        }
        Phase::Spooling {
            destination,
            spool,
            calibration,
        } => {
            let word = quantum_travel::spool_word(*spool, *calibration);
            let working = spool_working(phase);
            spool_chip(svg, ink, word, active, working.then_some(motion));
            name_line(
                svg,
                ink,
                46.0,
                name_slot,
                ink.value,
                destination.as_ref(),
                name,
            );
            for (row, (word, value)) in [("SPOOL", *spool), ("CALIB", *calibration)]
                .into_iter()
                .enumerate()
            {
                #[allow(clippy::cast_precision_loss)] // two rows
                let baseline = 68.0 + row as f32 * 17.0;
                let fill = if value < 100 { ink.accent } else { ready };
                quantum_face::ratio_row(
                    svg, LEFT, RIGHT, baseline, word, 44.0, value, "%", fill, ink.label,
                );
            }
            let bars = if working {
                BarMotion::chase(motion)
            } else {
                BarMotion::Dotted
            };
            side_bars(svg, active, bars);
        }
        Phase::Aligning { destination } => {
            header(svg, ink, "QUANTUM", "ALIGNING", align);
            name_line(
                svg,
                ink,
                56.0,
                name_slot,
                ink.value,
                destination.as_ref(),
                name,
            );
            let fill = align.to_string();
            svg.rect(LEFT, 66.0, RIGHT - LEFT, 5.0, 2.0, &fill, 1.0);
            fitted(
                svg,
                ink,
                LEFT,
                FOOTER,
                Slot::new(150.0, SMALL, 8.0),
                align,
                Anchor::Start,
                "JUMP STARTED",
            );
        }
        Phase::Charged { destination, .. } => {
            let slot = Slot::new(110.0, 24.0, 11.0);
            if destination.is_some() {
                header(svg, ink, "QUANTUM", "CALIBRATED", ready);
                name_line(svg, ink, 56.0, slot, ink.value, destination.as_ref(), name);
            } else {
                header(svg, ink, "QUANTUM", "", ready);
                big(
                    svg,
                    ink,
                    LEFT,
                    56.0,
                    slot,
                    ink.label,
                    Anchor::Start,
                    "CALIBRATED",
                );
            }
            let fill = ready.to_string();
            svg.rect(LEFT, 66.0, 52.0, 5.0, 2.0, &fill, 1.0);
            svg.rect(LEFT + 56.0, 66.0, 52.0, 5.0, 2.0, &fill, 1.0);
            fitted(
                svg,
                ink,
                LEFT,
                FOOTER,
                Slot::new(110.0, 10.0, 8.0),
                ink.label,
                Anchor::Start,
                "SPOOL + CALIB 100",
            );
            let on = motion < 0.5;
            let text = if on {
                svg.rect(128.0, 24.0, 64.0, 72.0, 5.0, &fill, 1.0);
                theme.get(Role::Face)
            } else {
                svg.raw(&format!(
                    r#"<rect x="128.75" y="24.75" width="62.5" height="70.5" rx="5" fill="none" stroke="{fill}" stroke-width="1.5"/>"#
                ));
                ready
            };
            for (index, word) in ["READY", "TO JUMP"].into_iter().enumerate() {
                #[allow(clippy::cast_precision_loss)] // two lines
                let baseline = 56.0 + index as f32 * 18.0;
                fitted(
                    svg,
                    ink,
                    160.0,
                    baseline,
                    Slot::new(58.0, 15.0, 9.0),
                    text,
                    Anchor::Middle,
                    word,
                );
            }
        }
        Phase::RampUp { destination } => {
            header(svg, ink, "QUANTUM", "TRAVELING", travel);
            let slot = Slot::new(120.0, 24.0, 11.0);
            name_line(svg, ink, 46.0, slot, travel, destination.as_ref(), name);
            fitted(
                svg,
                ink,
                RIGHT,
                44.0,
                Slot::new(60.0, 18.0, 10.0),
                dim,
                Anchor::End,
                "--:--",
            );
            quantum_face::stripes(
                svg,
                "nav-ramp",
                LEFT,
                56.0,
                RIGHT - LEFT,
                14.0,
                7.0,
                travel,
                motion * 14.0,
            );
            fitted(
                svg,
                ink,
                LEFT,
                FOOTER,
                Slot::new(80.0, SMALL, 8.0),
                ink.label,
                Anchor::Start,
                "RAMP UP",
            );
        }
        Phase::InFlight(flight) => in_flight(svg, ink, qt_page, flight, travel),
        Phase::Arriving {
            destination,
            eta,
            approach,
            ..
        } => {
            let flash = quantum_face::arrival(motion, *approach);
            let name = destination
                .as_ref()
                .map(|name| quantum_travel::destination(Some(name), CRUMB_CHARS))
                .unwrap_or_default();
            label(
                svg,
                ink,
                LEFT,
                HEADER,
                TITLE,
                ink.glass.mix(travel, flash),
                Anchor::Start,
                approach.word(),
            );
            big(
                svg,
                ink,
                LEFT,
                60.0,
                Slot::new(RIGHT - LEFT, 38.0, 14.0),
                travel,
                Anchor::Start,
                &name,
            );
            if let Some(seconds) = eta {
                fitted(
                    svg,
                    ink,
                    LEFT,
                    FOOTER,
                    Slot::new(100.0, PAGE_TEXT, 9.0),
                    travel,
                    Anchor::Start,
                    &format!("ETA {}", quantum_travel::countdown(*seconds, true)),
                );
            }
            quantum_face::progress(
                svg,
                LEFT,
                74.0,
                RIGHT - LEFT,
                Some(1.0),
                travel,
                Arrival::Ball,
            );
        }
        Phase::Cooldown { last } => {
            header(svg, ink, "QUANTUM", "COOLDOWN", cooling);
            big(
                svg,
                ink,
                LEFT,
                52.0,
                Slot::new(120.0, 30.0, 12.0),
                cooling,
                Anchor::Start,
                "COOLING",
            );
            if let Some(name) = last {
                let text = format!(
                    "LAST: {}",
                    quantum_travel::destination(Some(name), NAME_CHARS)
                );
                fitted(
                    svg,
                    ink,
                    RIGHT,
                    50.0,
                    Slot::new(70.0, SMALL, 7.0),
                    dim,
                    Anchor::End,
                    &text,
                );
            }
            quantum_face::wave(
                svg,
                LEFT + 6.0,
                76.0,
                RIGHT - LEFT - 12.0,
                5.0,
                cooling,
                motion,
            );
        }
    }
}

fn in_flight(svg: &mut Svg, ink: &Ink, qt_page: u8, flight: &Flight, travel: Rgb) {
    let name = flight
        .destination
        .as_ref()
        .map(|name| quantum_travel::destination(Some(name), NAME_CHARS))
        .unwrap_or_default();
    let color = travel;
    fitted(
        svg,
        ink,
        LEFT,
        HEADER,
        Slot::new(header_room() - LEFT, SMALL, 8.0),
        color,
        Anchor::Start,
        &format!("TO {name}"),
    );
    let eta = flight.eta.map_or_else(
        || "--:--".to_owned(),
        |s| quantum_travel::countdown(s, true),
    );
    let distance = flight.distance.as_ref();
    let (lead, unit, side, side_label) = match qt_page {
        1 => (
            distance.map_or_else(|| "—".to_owned(), |d| d.value.clone()),
            distance.map_or("", |d| d.unit),
            eta,
            "ETA",
        ),
        2 => (
            flight
                .speed
                .as_ref()
                .map_or_else(|| "—".to_owned(), |s| s.c.clone()),
            "c",
            flight
                .speed
                .as_ref()
                .map_or_else(|| "—".to_owned(), |s| format!("{} MM/S", s.mms)),
            "DERIVED",
        ),
        _ => (
            eta,
            "",
            distance.map_or_else(|| "—".to_owned(), |d| d.text()),
            "REMAINING",
        ),
    };
    let lead_fit = fit_in(
        &lead,
        grown(Slot::new(112.0, 36.0, 16.0), ink.font),
        ink.font,
        false,
    );
    svg.text_in(
        LEFT,
        60.0,
        lead_fit.size,
        ink.value,
        Anchor::Start,
        &lead_fit.text,
        None,
        ink.font,
        false,
    );
    if !unit.is_empty() {
        let after = LEFT + ink.font.tabular_width(&lead_fit.text, lead_fit.size) + 3.0;
        label(svg, ink, after, 60.0, 14.0, travel, Anchor::Start, unit);
    }
    fitted(
        svg,
        ink,
        RIGHT,
        42.0,
        Slot::new(72.0, 17.0, 9.0),
        travel,
        Anchor::End,
        &side,
    );
    label(
        svg,
        ink,
        RIGHT,
        56.0,
        9.0,
        ink.label,
        Anchor::End,
        side_label,
    );
    let ratio = flight.progress.map(|p| f32::from(p) / 100.0);
    quantum_face::progress(svg, LEFT, 74.0, RIGHT - LEFT, ratio, travel, Arrival::Arrow);
    let mut right = RIGHT;
    for (page, word) in [(2u8, "SPD"), (1, "DST"), (0, "ETA")] {
        let width = word_width(ink.font, word, PAGE_TEXT) + 8.0;
        pill(
            svg,
            ink,
            right - width,
            right,
            FOOTER - 13.0,
            17.0,
            PAGE_TEXT,
            word,
            page == qt_page,
            travel,
        );
        right -= width + 3.0;
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::keys::quantum_travel::Distance;
    use serde_json::json;

    fn flying() -> Phase {
        Phase::InFlight(Flight {
            destination: Some("Daymar".to_owned()),
            eta: Some(43),
            distance: Some(Distance::of(3.82e9)),
            progress: Some(40),
            speed: None,
        })
    }

    fn lorville() -> PlaceView {
        PlaceView {
            chain: vec![
                "STANTON".to_owned(),
                "HURSTON".to_owned(),
                "LORVILLE".to_owned(),
            ],
            fix: Some(Fix::Fixed),
            notice: None,
            ..PlaceView::default()
        }
    }

    static NO_MISSION: crate::keys::mission::MissionView =
        crate::keys::mission::MissionView::NoData;

    #[test]
    fn absent_text_follows_the_theme() {
        let magenta = Rgb(0xff, 0x00, 0xff);
        let ink = Ink {
            live: false,
            accent: Rgb(0, 0, 0),
            value: Rgb(0, 0, 0),
            label: Rgb(0, 0, 0),
            glass: Rgb(0, 0, 0),
            absent: Rgb(0, 0, 0),
            font: FontFace::Condensed,
        };
        let mut svg = Svg::new();
        absent_in(
            &Theme::default().with(Role::Absent, magenta),
            &mut svg,
            &ink,
            "NO MISSION",
        );
        assert!(svg.finish().as_str().contains("#ff00ff"));
    }

    fn input<'a>(phase: &'a Phase, places: &'a PlaceView) -> NavInput<'a> {
        NavInput {
            phase,
            places,
            mission: &NO_MISSION,
            tap: None,
        }
    }

    #[test]
    fn a_turn_zooms_out_up_the_chain_and_back_in() {
        let (phase, places) = (Phase::Off, lorville());
        let mut dial = NavDial::default();
        let settings = json!({});
        assert_eq!(
            apply(
                &mut dial,
                Gesture::Rotate(-1),
                &settings,
                &input(&phase, &places)
            ),
            Effect::Moved
        );
        assert_eq!(dial.up, 1);
        apply(
            &mut dial,
            Gesture::Rotate(-5),
            &settings,
            &input(&phase, &places),
        );
        assert_eq!(dial.up, 2, "the system is the top");
        apply(
            &mut dial,
            Gesture::Rotate(9),
            &settings,
            &input(&phase, &places),
        );
        assert_eq!(dial.up, 0);
    }

    fn qt_svg(phase: &Phase, name: Name) -> String {
        let look = look_of(&json!({}));
        let style = NavStyle::from_settings(&json!({}));
        segment(&look, true, false, |svg, ink| {
            quantum(svg, ink, 0, phase, name, 0.0, style.ready, style.active);
        })
        .as_str()
        .to_owned()
    }

    #[test]
    fn a_new_destination_types_out_then_its_cursor_lingers_and_goes() {
        let named = Phase::Spooling {
            destination: Some("Daymar".to_owned()),
            spool: 100,
            calibration: 40,
        };
        let chars = "DAYMAR".len();
        let typed_out = name_ticks(chars);
        let half = Name::of(&named, Some(10), 10 + 3 * NAME_TICKS_PER_CHAR);
        assert!(half.typing.is_some());
        let partial = qt_svg(&named, half);
        assert!(
            partial.contains(">DAY<"),
            "half the name is typed: {partial}"
        );
        let lingering = Name::of(&named, Some(10), 10 + typed_out);
        assert!(lingering.typing.is_some());
        assert!(qt_svg(&named, lingering).contains(">DAYMAR<"));
        let settled = Name::of(&named, Some(10), 10 + typed_out + CURSOR_LINGER);
        assert_eq!(
            settled,
            Name::default(),
            "nothing moves once it has settled"
        );
    }

    #[test]
    fn without_a_destination_a_cursor_blinks_and_unmarked_is_never_written() {
        let unnamed = Phase::Spooling {
            destination: None,
            spool: 40,
            calibration: 0,
        };
        let on = Name::of(&unnamed, None, 0);
        let off = Name::of(&unnamed, None, CURSOR_BLINK);
        assert!(on.blink && !off.blink);
        for name in [on, off] {
            assert!(!qt_svg(&unnamed, name).contains(quantum_travel::UNMARKED));
        }
        let unnamed_flight = Phase::InFlight(Flight {
            destination: None,
            ..match flying() {
                Phase::InFlight(flight) => flight,
                _ => unreachable!("flying() is in flight"),
            }
        });
        assert!(!qt_svg(&unnamed_flight, Name::default()).contains(quantum_travel::UNMARKED));
    }

    #[test]
    fn a_spooling_drive_brings_up_the_quantum_view() {
        let style = NavStyle::from_settings(&json!({}));
        let dial = NavDial::default();
        let scm = Phase::Standby {
            destination: None,
            mode: "SCM",
        };
        assert_eq!(view(style, dial, &scm), View::Loc);
        for phase in [
            Phase::Spooling {
                destination: None,
                spool: 40,
                calibration: 0,
            },
            Phase::Charged {
                destination: None,
                fresh: false,
            },
        ] {
            assert_eq!(view(style, dial, &phase), View::Qt, "{phase:?}");
        }
    }

    #[test]
    fn a_push_swaps_until_the_phase_changes_and_a_hold_resets() {
        let places = lorville();
        let idle = Phase::Standby {
            destination: None,
            mode: "SCM",
        };
        let style = NavStyle::from_settings(&json!({}));
        let mut dial = NavDial::default();
        assert_eq!(view(style, dial, &idle), View::Loc);
        apply(
            &mut dial,
            Gesture::Press,
            &json!({}),
            &input(&idle, &places),
        );
        assert_eq!(
            view(style, dial, &idle),
            View::Loc,
            "the swap waits for the release"
        );
        apply(
            &mut dial,
            Gesture::Release,
            &json!({}),
            &input(&idle, &places),
        );
        assert_eq!(view(style, dial, &idle), View::Qt);
        assert_eq!(
            view(style, dial, &flying()),
            View::Qt,
            "travel takes over by itself"
        );
        apply(
            &mut dial,
            Gesture::Rotate(-1),
            &json!({}),
            &input(&idle, &places),
        );
        apply(&mut dial, Gesture::Hold, &json!({}), &input(&idle, &places));
        assert_eq!(dial, NavDial::default());
    }

    #[test]
    fn in_flight_a_turn_steps_eta_distance_and_speed() {
        let (phase, places) = (flying(), lorville());
        let mut dial = NavDial::default();
        apply(
            &mut dial,
            Gesture::Rotate(1),
            &json!({}),
            &input(&phase, &places),
        );
        assert_eq!(dial.qt_page, 1);
        apply(
            &mut dial,
            Gesture::Rotate(2),
            &json!({}),
            &input(&phase, &places),
        );
        assert_eq!(dial.qt_page, 0);
    }

    #[test]
    fn a_push_can_still_select_quantum_mode() {
        let (phase, places) = (Phase::Off, lorville());
        let mut dial = NavDial::default();
        assert_eq!(
            apply(
                &mut dial,
                Gesture::Press,
                &json!({ "navd_push": "qt" }),
                &input(&phase, &places)
            ),
            Effect::Fire(quantum_drive::QUANTUM_MODE_ACTION)
        );
    }

    #[test]
    fn a_tap_on_a_parent_focuses_it_and_on_a_tab_shows_that_view() {
        let (phase, places) = (Phase::Off, lorville());
        let mut dial = NavDial::default();
        let stanton = crumbs(&places.chain, 2, FontFace::Phosphor)[0].clone();
        let tap = NavInput {
            phase: &phase,
            places: &places,
            mission: &NO_MISSION,
            #[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)]
            tap: Some([(stanton.1 + 2.0) as u32, 12]),
        };
        apply(&mut dial, Gesture::Tap, &json!({}), &tap);
        assert_eq!(dial.up, 2);
        let qt = tabs()[1];
        let tap = NavInput {
            phase: &phase,
            places: &places,
            mission: &NO_MISSION,
            #[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)]
            tap: Some([(qt.1 + 4.0) as u32, 10]),
        };
        apply(&mut dial, Gesture::Tap, &json!({}), &tap);
        assert_eq!(
            view(NavStyle::from_settings(&json!({})), dial, &phase),
            View::Qt
        );
    }

    #[test]
    fn a_long_breadcrumb_keeps_its_nearest_parent() {
        let chain: Vec<String> = ["STANTON", "CRUSADER", "CELLIN", "PLATFORM", "KUDRE ORE"]
            .iter()
            .map(|name| (*name).to_owned())
            .collect();
        let texts =
            |font| -> Vec<String> { crumbs(&chain, 4, font).into_iter().map(|c| c.3).collect() };
        assert_eq!(
            texts(FontFace::Phosphor),
            ["…", "PLATFORM"],
            "the nearest parent stays"
        );
        let short = ["STANTON", "CRUSADER", "CELLIN"].map(str::to_owned);
        let texts: Vec<String> = crumbs(&short, 2, FontFace::Phosphor)
            .into_iter()
            .map(|c| c.3)
            .collect();
        assert_eq!(texts, ["STANTON", "CRUSADER"]);
    }

    #[test]
    fn a_tap_on_the_ellipsis_does_nothing() {
        let places = PlaceView {
            chain: ["STANTON", "CRUSADER", "CELLIN", "PLATFORM", "KUDRE ORE"]
                .map(str::to_owned)
                .to_vec(),
            fix: Some(Fix::Fixed),
            notice: None,
            ..PlaceView::default()
        };
        let phase = Phase::Off;
        let ellipsis = crumbs(&places.chain, 4, FontFace::Condensed)
            .into_iter()
            .find(|crumb| crumb.0 == usize::MAX)
            .expect("a long chain is cut with an ellipsis");
        let mut dial = NavDial::default();
        let tap = NavInput {
            phase: &phase,
            places: &places,
            mission: &NO_MISSION,
            #[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)]
            tap: Some([(ellipsis.1 + 1.0) as u32, 12]),
        };
        apply(&mut dial, Gesture::Tap, &json!({}), &tap);
        assert_eq!(dial, NavDial::default());
    }
}
