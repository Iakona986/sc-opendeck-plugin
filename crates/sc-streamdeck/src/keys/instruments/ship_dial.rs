//! The Ship dial: the seated ship's vitals on tabs ALL, DEF, FUEL and ARMS, a style per tab.

use serde_json::Value as Json;

use crate::keys::encoder::{Effect, Gesture, Ignored};
use crate::keys::quantum_drive::{self, BREATH_TICKS, MOTION_STEPS};
use crate::keys::ship::key::{cells, level_color, percent};
use crate::keys::ship::{
    count_level, face_level, glyph, glyph_outline, maker, Level, Name, Section, Shields, ShipView,
    Watch, FACE_DIM, FLIP_TICKS, TREND_SAMPLES,
};
use crate::keys::KeyInstance;
use crate::outbound::KeyUpdate;
use crate::render::fit::Slot;
use crate::render::svg::{n, Anchor, Svg};
use crate::style::{self, palette, Rgb, Role, Theme};
use crate::tick::RenderContext;

use super::navigation::{
    big, centred, fitted, grow, label, pill, word_face, word_width, LEFT, RIGHT, SMALL,
};
use super::paint::Ink;
use super::{publish, segment, side_bars, BarMotion, Look, Marks, MAX_TURN_REPEATS};

pub mod keys {
    pub const START: &str = "ssd_start";
    /// The style each tab opens in, in `Tab::ALL` order.
    pub const STYLES: [&str; 4] = ["ssd_all", "ssd_def", "ssd_fuel", "ssd_arms"];
    pub const AUTO: &str = "ssd_auto";
    pub const LOGO: &str = "ssd_logo";
}

const TAB_SIZE: f32 = 11.0;
const TAB_PAD: f32 = 3.0;
const TAB_TOP: f32 = 4.0;
const TAB_H: f32 = 15.0;
const HEAD: f32 = 16.0;
const HEAD_LOGO_MAX: f32 = 24.0;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub enum Tab {
    #[default]
    All,
    Def,
    Fuel,
    Arms,
}

impl Tab {
    pub const ALL: [Tab; 4] = [Tab::All, Tab::Def, Tab::Fuel, Tab::Arms];

    fn word(self) -> &'static str {
        match self {
            Tab::All => "ALL",
            Tab::Def => "DEF",
            Tab::Fuel => "FUEL",
            Tab::Arms => "ARMS",
        }
    }

    fn title(self) -> &'static str {
        match self {
            Tab::All => "SHIP",
            Tab::Def => "DEF",
            Tab::Fuel => "FUEL",
            Tab::Arms => "ARMS",
        }
    }

    /// The id the settings spell it with.
    #[must_use]
    pub fn id(self) -> &'static str {
        match self {
            Tab::All => "",
            Tab::Def => "def",
            Tab::Fuel => "fuel",
            Tab::Arms => "arms",
        }
    }

    /// How many styles a push cycles through.
    #[must_use]
    pub fn styles(self) -> u8 {
        match self {
            Tab::All => 6,
            Tab::Def | Tab::Fuel => 4,
            Tab::Arms => 2,
        }
    }

    fn default_style(self) -> u8 {
        match self {
            Tab::All => 5,
            Tab::Def | Tab::Fuel | Tab::Arms => 0,
        }
    }

    fn index(self) -> usize {
        Tab::ALL.iter().position(|tab| *tab == self).unwrap_or(0)
    }

    fn of(section: Section) -> Self {
        match section {
            Section::Def => Tab::Def,
            Section::Fuel => Tab::Fuel,
        }
    }
}

/// How a maker logo is coloured.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub enum LogoColour {
    #[default]
    Tint,
    Brand,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct ShipDialStyle {
    pub start: Tab,
    /// The style each tab opens in, by `Tab::index`.
    pub styles: [u8; 4],
    pub auto: bool,
    pub logo: LogoColour,
}

impl ShipDialStyle {
    #[must_use]
    pub fn from_settings(settings: &Json) -> Self {
        let start = style::text(settings, keys::START)
            .and_then(|id| Tab::ALL.into_iter().find(|tab| tab.id() == id))
            .unwrap_or_default();
        let mut styles = [0; 4];
        for (slot, (key, tab)) in styles.iter_mut().zip(keys::STYLES.iter().zip(Tab::ALL)) {
            *slot = style::text(settings, key)
                .and_then(|letter| letter.bytes().next())
                .filter(u8::is_ascii_lowercase)
                .map_or(tab.default_style(), |letter| letter - b'a')
                .min(tab.styles() - 1);
        }
        Self {
            start,
            styles,
            auto: style::flag(settings, keys::AUTO, true),
            logo: match style::text(settings, keys::LOGO) {
                Some("brand") => LogoColour::Brand,
                _ => LogoColour::Tint,
            },
        }
    }
}

/// What a dial has been turned and pushed to.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub struct ShipDial {
    /// `None` until a gesture picks a tab: the dial shows its start tab.
    tab: Option<Tab>,
    /// Pushes per tab since the dial appeared, by `Tab::index`.
    pushes: [u8; 4],
    /// The pass of the last gesture, so a later critical edge can take over the dial.
    touched: u64,
}

/// What a gesture needs to know about the ship: the pass and the last critical edge.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Sense {
    pub tick: u64,
    pub flip: Option<(Section, u64)>,
}

/// The tab a recent critical edge brings up, unless a gesture came after it or auto is off.
fn flipped(
    style: &ShipDialStyle,
    dial: ShipDial,
    flip: Option<(Section, u64)>,
    tick: u64,
) -> Option<Tab> {
    let (section, at) = flip?;
    (style.auto && at > dial.touched && tick.saturating_sub(at) < FLIP_TICKS)
        .then(|| Tab::of(section))
}

/// The tab the dial shows.
#[must_use]
pub fn shown(
    style: &ShipDialStyle,
    dial: ShipDial,
    flip: Option<(Section, u64)>,
    tick: u64,
) -> Tab {
    flipped(style, dial, flip, tick).unwrap_or_else(|| dial.tab.unwrap_or(style.start))
}

/// The style the tab shows, `0..tab.styles()`.
#[must_use]
pub fn style_of(style: &ShipDialStyle, dial: ShipDial, tab: Tab) -> u8 {
    let index = tab.index();
    (style.styles[index] + dial.pushes[index]) % tab.styles()
}

/// A turn steps through the tabs, a push cycles the tab's style, a long push goes back to ALL.
pub fn apply(
    dial: &mut ShipDial,
    gesture: Gesture,
    settings: &Json,
    sense: Sense,
    tap: Option<[u32; 2]>,
    push_is_set: bool,
    turn_is_set: bool,
) -> Effect {
    let style = ShipDialStyle::from_settings(settings);
    let before = *dial;
    let current = shown(&style, *dial, sense.flip, sense.tick);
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
        Gesture::Rotate(ticks) => {
            let len = i64::try_from(Tab::ALL.len()).unwrap_or(1);
            let at = i64::try_from(current.index()).unwrap_or(0);
            let to = (at + i64::from(ticks)).rem_euclid(len);
            dial.tab = Tab::ALL.get(usize::try_from(to).unwrap_or(0)).copied();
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
            let picked = tap
                .filter(|[_, y]| (*y as f32) <= TAB_TOP + TAB_H + 4.0)
                .and_then(|[x, _]| {
                    strip()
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
    dial.touched = sense.tick;
    if dial.tab == before.tab && dial.pushes == before.pushes {
        Effect::Ignored(Ignored::NoMovement)
    } else {
        Effect::Moved
    }
}

fn push(dial: &mut ShipDial, tab: Tab) {
    let slot = &mut dial.pushes[tab.index()];
    *slot = (*slot + 1) % tab.styles();
}

/// Where each tab sits on the strip: its left and right edges, packed against the right.
fn strip() -> Vec<(Tab, f32, f32)> {
    let face = crate::render::font::Face::Condensed;
    let mut right = RIGHT;
    let mut out = Vec::with_capacity(Tab::ALL.len());
    for tab in Tab::ALL.into_iter().rev() {
        let width = face.width(tab.word(), TAB_SIZE) + 2.0 * TAB_PAD;
        out.push((tab, right - width, right));
        right -= width + 1.0;
    }
    out.reverse();
    out
}

fn draw_strip(svg: &mut Svg, ink: &Ink, shown: Tab) {
    let theme = Theme::current();
    let face = crate::render::font::Face::Condensed;
    for (tab, left, right) in strip() {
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

/// How the picture moves: a critical blinks and breathes, recharging chases.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub struct Motion {
    pub blink_on: bool,
    /// The chase step, `0..MOTION_STEPS`.
    pub step: u64,
    /// The breath step, `0..MOTION_STEPS`, slower than the chase.
    pub breath: u64,
}

impl Motion {
    fn at(tick: u64, blink_on: bool) -> Self {
        Self {
            blink_on,
            step: tick % MOTION_STEPS,
            breath: tick % BREATH_TICKS * MOTION_STEPS / BREATH_TICKS,
        }
    }
}

#[must_use]
pub fn render(
    context: &str,
    key: &KeyInstance,
    ctx: &RenderContext<'_>,
    dial: ShipDial,
    view: &ShipView,
    watch: &Watch,
    already_showing: impl FnOnce(&str) -> bool,
) -> Option<KeyUpdate> {
    let marks = Marks::offline_only(ctx);
    let document = picture(key, ctx, dial, view, watch, marks);
    let digest = format!(
        "ship{:x}{}",
        style::hash_of(&document.as_str()),
        marks.digest()
    );
    if already_showing(&digest) {
        return None;
    }
    publish(context, key, digest, &document, marks)
}

fn picture(
    key: &KeyInstance,
    ctx: &RenderContext<'_>,
    dial: ShipDial,
    view: &ShipView,
    watch: &Watch,
    marks: Marks,
) -> crate::render::Document {
    let look = Look::from_settings(&key.settings);
    let style = ShipDialStyle::from_settings(&key.settings);
    let tab = shown(&style, dial, view.flip, ctx.tick);
    let live = ctx.frame.is_some();
    let stale = ctx.stale && live;
    let page = Page {
        tab,
        style: style_of(&style, dial, tab),
        view,
        watch,
        stale,
        motion: if stale {
            Motion {
                blink_on: true,
                ..Motion::default()
            }
        } else {
            Motion::at(ctx.tick, ctx.phase.minor)
        },
        logo: style.logo,
    };
    // The stale picture is the dial's own; only the OFFLINE band shrinks it.
    segment(&look, live, marks.veiled(), |svg, ink| page.draw(svg, ink))
}

fn logo_paint(colour: LogoColour, ink: &Ink) -> maker::Paint {
    match colour {
        LogoColour::Tint => maker::Paint::Tint(ink.accent),
        LogoColour::Brand => maker::Paint::Brand {
            unfilled: ink.value,
        },
    }
}

/// What every tab style draws with.
pub struct Page<'a> {
    pub tab: Tab,
    pub style: u8,
    pub view: &'a ShipView,
    pub watch: &'a Watch,
    pub stale: bool,
    pub motion: Motion,
    pub logo: LogoColour,
}

fn names_ship(tab: Tab, style: u8) -> bool {
    !matches!((tab, style), (Tab::All, 1 | 2 | 3 | 5))
}

fn logo_box(aspect: f32, x: f32, cap: f32) -> (f32, f32, f32, f32) {
    let width = (cap * aspect).min(HEAD_LOGO_MAX);
    let height = if aspect > 0.0 { width / aspect } else { cap };
    (x, HEAD - (cap + height) / 2.0, width, height)
}

/// What the line under the DEF totals says.
#[derive(Clone, Copy, Debug, PartialEq)]
enum Footer {
    HullCritical,
    Down,
    Recharging,
    Calm,
}

fn rank(level: Level) -> u8 {
    match level {
        Level::Calm => 0,
        Level::Low => 1,
        Level::Critical => 2,
    }
}

fn worst(levels: &[Level]) -> Level {
    levels
        .iter()
        .copied()
        .max_by_key(|level| rank(*level))
        .unwrap_or_default()
}

fn counted(count: Option<u32>) -> Level {
    count.map_or(Level::Calm, count_level)
}

impl Page<'_> {
    fn draw(&self, svg: &mut Svg, ink: &Ink) {
        if self.stale {
            let width = tag(svg, ink, LEFT, TAB_TOP, "STALE", ink.accent, Anchor::Start);
            identity(
                svg,
                ink,
                self.view,
                LEFT + width + 6.0,
                RIGHT,
                "LAST VALUES",
                logo_paint(self.logo, ink),
            );
            svg.raw(r#"<g opacity="0.5">"#);
        } else {
            self.edge(svg, ink);
            let left_of_tabs = strip().first().map_or(RIGHT, |(_, left, _)| *left) - 4.0;
            let right = match self.header_pill() {
                Some((word, color)) => {
                    left_of_tabs
                        - tag(svg, ink, left_of_tabs, TAB_TOP, word, color, Anchor::End)
                        - 4.0
                }
                None => left_of_tabs,
            };
            if names_ship(self.tab, self.style) {
                identity(
                    svg,
                    ink,
                    self.view,
                    LEFT,
                    right,
                    self.tab.title(),
                    logo_paint(self.logo, ink),
                );
            }
            draw_strip(svg, ink, self.tab);
        }
        if !self.view.present {
            no_ship(svg, ink);
        } else {
            match (self.tab, self.style) {
                (Tab::All, 1) => ringed(svg, ink, self),
                (Tab::All, 2) => name_gauges(svg, ink, self),
                (Tab::All, 3) => name_header(svg, ink, self),
                (Tab::All, 4) => all_rings(svg, ink, self),
                (Tab::All, 5) => plate(svg, ink, self),
                (Tab::All, _) => rows(svg, ink, self),
                (Tab::Def, 1) => cross(svg, ink, self),
                (Tab::Def, 2) => trend(svg, ink, self),
                (Tab::Def, 3) => hornet(svg, ink, self),
                (Tab::Def, _) => def_rings(svg, ink, self),
                (Tab::Fuel, 1) => fuel_bars(svg, ink, self),
                (Tab::Fuel, 2) => fuel_numbers(svg, ink, self),
                (Tab::Fuel, 3) => fuel_dots(svg, ink, self),
                (Tab::Fuel, _) => fuel_gauges(svg, ink, self),
                (Tab::Arms, 1) => counts(svg, ink, self),
                (Tab::Arms, _) => preset(svg, ink, self),
            }
        }
        if self.stale {
            svg.raw("</g>");
        }
    }

    /// The pill beside the tabs: the worst tank's, on the FUEL looks with no room beside a tank.
    fn header_pill(&self) -> Option<(&'static str, Rgb)> {
        let view = self.view;
        match (self.tab, self.style) {
            (Tab::Fuel, 0 | 3) if view.present => {
                fuel_word(worst(&[view.hydrogen_level(), view.quantum_level()]))
            }
            _ => None,
        }
    }

    /// The edge: steady when low, breathing when critical, chasing while the shields recharge.
    fn edge(&self, svg: &mut Svg, ink: &Ink) {
        let theme = Theme::current();
        let view = self.view;
        let shields = view.shields_level();
        let (level, regen, breathes) = match self.tab {
            Tab::All => (
                worst(&[
                    shields,
                    view.hull_level(),
                    view.hydrogen_level(),
                    view.quantum_level(),
                ]),
                view.recharging,
                true,
            ),
            Tab::Def => (worst(&[shields, view.hull_level()]), view.recharging, true),
            Tab::Fuel => (
                worst(&[view.hydrogen_level(), view.quantum_level()]),
                false,
                true,
            ),
            Tab::Arms => (
                worst(&[counted(view.decoy), counted(view.noise)]),
                false,
                false,
            ),
        };
        match level {
            Level::Critical if breathes => {
                #[allow(clippy::cast_precision_loss)] // a step under sixteen
                let motion = self.motion.breath as f32 / MOTION_STEPS as f32;
                side_bars(
                    svg,
                    theme.get(Role::Danger),
                    BarMotion::Solid(quantum_drive::breath(motion)),
                );
            }
            Level::Critical => side_bars(svg, theme.get(Role::Danger), BarMotion::Solid(1.0)),
            Level::Low => side_bars(svg, palette::WARN, BarMotion::Solid(1.0)),
            Level::Calm if regen => {
                let charge = theme.get(Role::Charge);
                side_bars(svg, ink.faded(charge, 0.3), BarMotion::Solid(1.0));
                #[allow(clippy::cast_precision_loss)] // a step under sixteen
                let offset = -(self.motion.step as f32);
                side_bars(
                    svg,
                    charge,
                    BarMotion::Chase {
                        dash: (10.0, 6.0),
                        offset,
                    },
                );
            }
            Level::Calm => {}
        }
    }

    /// The colour of a value at `level`: alert colours, blinking when critical.
    fn ink(&self, ink: &Ink, level: Level, calm: Rgb) -> Rgb {
        let color = level_color(level, calm);
        if level == Level::Critical && !self.motion.blink_on {
            ink.faded(color, 0.3)
        } else {
            color
        }
    }

    /// A label beside a value: alert colours, never blinking.
    fn tint(ink: &Ink, level: Level) -> Rgb {
        level_color(level, ink.label)
    }

    /// The colour of a mark (arc, bar, cells) for `value`, dim when absent.
    fn lit(&self, ink: &Ink, value: Option<f32>, level: Level) -> Rgb {
        let theme = Theme::current();
        if value.is_some() {
            self.ink(ink, level, ink.accent)
        } else {
            ink.faded(theme.get(Role::Absent), 0.6)
        }
    }

    /// A ratio as `85%` in its level's colour, or `--` dimmed.
    fn pct(&self, ink: &Ink, value: Option<f32>, level: Level) -> (String, Rgb) {
        let theme = Theme::current();
        match value {
            Some(_) => (
                format!("{}%", percent(value)),
                self.ink(ink, level, ink.value),
            ),
            None => ("--".to_owned(), theme.get(Role::Absent)),
        }
    }

    /// A ratio as a bare number, as the gauges print it.
    fn whole(&self, ink: &Ink, value: Option<f32>, level: Level) -> (String, Rgb) {
        let theme = Theme::current();
        match value {
            Some(_) => (percent(value), self.ink(ink, level, ink.value)),
            None => ("--".to_owned(), theme.get(Role::Absent)),
        }
    }

    fn down(&self) -> bool {
        self.view.shields.as_ref().is_some_and(Shields::down)
    }

    /// The shield total as the DEF looks print it: `DOWN` when down, calm otherwise.
    fn shield_total(&self, ink: &Ink) -> (String, Rgb) {
        let theme = Theme::current();
        if self.down() {
            (
                "DOWN".to_owned(),
                self.ink(ink, Level::Critical, theme.get(Role::Danger)),
            )
        } else {
            self.pct(
                ink,
                self.view.shields.as_ref().map(|s| s.level),
                Level::Calm,
            )
        }
    }

    fn footer(&self) -> Footer {
        let view = self.view;
        if view.hull_level() == Level::Critical {
            return Footer::HullCritical;
        }
        if self.down() {
            return Footer::Down;
        }
        if view.recharging {
            Footer::Recharging
        } else {
            Footer::Calm
        }
    }

    /// The line under the DEF totals at `x`; `calm` is what a calm picture says instead.
    fn draw_footer(
        &self,
        svg: &mut Svg,
        ink: &Ink,
        x: f32,
        anchor: Anchor,
        calm: Option<(String, Rgb)>,
    ) {
        let theme = Theme::current();
        let top = FOOT - 12.0;
        match self.footer() {
            Footer::HullCritical => {
                tag(svg, ink, x, top, "CRIT", theme.get(Role::Danger), anchor);
            }
            Footer::Recharging => {
                tag(
                    svg,
                    ink,
                    x,
                    top,
                    "RECHARGING",
                    theme.get(Role::Charge),
                    anchor,
                );
            }
            Footer::Down | Footer::Calm => {
                if let Some((text, color)) = calm {
                    label(svg, ink, x, FOOT, SMALL, color, anchor, &text);
                }
            }
        }
    }

    fn face_ring(&self, svg: &mut Svg, ink: &Ink, cx: f32, cy: f32, r: f32, width: f32) {
        let theme = Theme::current();
        let track = ink.faded(ink.accent, 0.25);
        let Some(shields) = &self.view.shields else {
            stroke_arc(
                svg,
                cx,
                cy,
                r,
                -90.0,
                270.0,
                width,
                ink.faded(theme.get(Role::Absent), 0.6),
                "",
            );
            return;
        };
        let bubble = [shields.level];
        let faces: &[f32] = if shields.faces.is_empty() {
            &bubble
        } else {
            &shields.faces
        };
        let down = shields.down();
        let weakest = shields.weakest().map(|(letter, _)| face_index(letter));
        for (index, (ratio, (from, to))) in faces.iter().zip(spans(faces.len())).enumerate() {
            if down {
                let color = self.ink(ink, Level::Critical, theme.get(Role::Danger));
                band_outline(
                    svg,
                    cx,
                    cy,
                    r - width / 2.0,
                    r + width / 2.0,
                    from,
                    to,
                    color,
                );
                continue;
            }
            stroke_arc(svg, cx, cy, r, from, to, width, track, "");
            let level = face_level(*ratio);
            let color = self.ink(ink, level, ink.accent);
            let march = self.view.recharging && faces.len() > 1 && weakest == Some(index);
            let dash = if march {
                #[allow(clippy::cast_precision_loss)] // a step under sixteen
                let offset = self.motion.step as f32 * 6.0 / MOTION_STEPS as f32;
                format!(
                    r#" stroke-dasharray="4 2" stroke-dashoffset="{}""#,
                    n(-offset)
                )
            } else {
                String::new()
            };
            if let Some((lit_from, lit_to)) = lit_arc(faces.len(), from, to, *ratio) {
                stroke_arc(svg, cx, cy, r, lit_from, lit_to, width, color, &dash);
            }
        }
    }

    /// The hull as a closed ring filled clockwise from the top.
    fn hull_ring(&self, svg: &mut Svg, ink: &Ink, cx: f32, cy: f32, r: f32, width: f32) {
        let hull = self.view.hull;
        stroke_arc(
            svg,
            cx,
            cy,
            r,
            -90.0,
            270.0,
            width,
            ink.faded(ink.accent, 0.25),
            "",
        );
        if let Some(ratio) = hull.filter(|ratio| *ratio > 0.0) {
            let color = self.lit(ink, hull, self.view.hull_level());
            stroke_arc(
                svg,
                cx,
                cy,
                r,
                -90.0,
                -90.0 + 360.0 * ratio,
                width,
                color,
                "",
            );
        }
    }

    /// SHIELD and HULL labelled side by side from `x`, values on `baseline`.
    fn totals(&self, svg: &mut Svg, ink: &Ink, x: f32, baseline: f32) {
        let view = self.view;
        let hull_level = view.hull_level();
        let shield_label = if self.down() {
            Self::tint(ink, Level::Critical)
        } else {
            ink.label
        };
        label(
            svg,
            ink,
            x,
            LABEL_ROW,
            SMALL,
            shield_label,
            Anchor::Start,
            "SHIELD",
        );
        label(
            svg,
            ink,
            x + COLUMN,
            LABEL_ROW,
            SMALL,
            Self::tint(ink, hull_level),
            Anchor::Start,
            "HULL",
        );
        let (text, color) = self.shield_total(ink);
        big(
            svg,
            ink,
            x,
            baseline,
            Slot::new(COLUMN - 8.0, 22.0, 12.0),
            color,
            Anchor::Start,
            &text,
        );
        let (text, color) = self.pct(ink, view.hull, hull_level);
        big(
            svg,
            ink,
            x + COLUMN,
            baseline,
            Slot::new(RIGHT - x - COLUMN, 22.0, 12.0),
            color,
            Anchor::Start,
            &text,
        );
    }

    /// `HULL 72%` on one line, in the hull's colour.
    fn hull_line(&self, svg: &mut Svg, ink: &Ink, x: f32, anchor: Anchor) {
        let level = self.view.hull_level();
        let (text, color) = self.pct(ink, self.view.hull, level);
        label(
            svg,
            ink,
            x,
            FOOT,
            SMALL + 3.0,
            color,
            anchor,
            &format!("HULL {text}"),
        );
    }
}

/// The index of the face a letter names, in `faces` order.
fn face_index(letter: char) -> usize {
    ['F', 'B', 'L', 'R']
        .iter()
        .position(|known| *known == letter)
        .unwrap_or(0)
}

/// Where the DEF looks' label row and footer sit, and how wide a totals column is.
const LABEL_ROW: f32 = 38.0;
const FOOT: f32 = 92.0;
const COLUMN: f32 = 52.0;

/// The arc each face spans, in degrees clockwise from three o'clock, in `faces` order.
fn spans(faces: usize) -> Vec<(f32, f32)> {
    const GAP: f32 = 7.0;
    match faces {
        0 | 1 => vec![(-90.0, 270.0)],
        // Front, back, left, right.
        4 => [-90.0_f32, 90.0, 180.0, 0.0]
            .iter()
            .map(|centre| (centre - 45.0 + GAP, centre + 45.0 - GAP))
            .collect(),
        _ => {
            #[allow(clippy::cast_precision_loss)] // a handful of faces
            let each = 360.0 / faces as f32;
            (0..faces)
                .map(|face| {
                    #[allow(clippy::cast_precision_loss)] // a handful of faces
                    let centre = -90.0 + each * face as f32;
                    (centre - each / 2.0 + GAP, centre + each / 2.0 - GAP)
                })
                .collect()
        }
    }
}

fn lit_arc(faces: usize, from: f32, to: f32, ratio: f32) -> Option<(f32, f32)> {
    let reach = (to - from) / 2.0 * ratio.clamp(0.0, 1.0);
    if reach <= 0.0 {
        return None;
    }
    let middle = if faces == 1 {
        from
    } else {
        f32::midpoint(from, to)
    };
    Some((middle - reach, middle + reach))
}

fn polar(cx: f32, cy: f32, r: f32, degrees: f32) -> (f32, f32) {
    let angle = degrees.to_radians();
    (cx + r * angle.cos(), cy + r * angle.sin())
}

/// A stroked arc from `from` to `to` degrees, clockwise; a full turn draws a circle.
#[allow(clippy::too_many_arguments)] // an arc and its stroke
fn stroke_arc(
    svg: &mut Svg,
    cx: f32,
    cy: f32,
    r: f32,
    from: f32,
    to: f32,
    width: f32,
    color: Rgb,
    extra: &str,
) {
    if to - from >= 359.9 {
        svg.raw(&format!(
            r#"<circle cx="{}" cy="{}" r="{}" fill="none" stroke="{color}" stroke-width="{}"{extra}/>"#,
            n(cx),
            n(cy),
            n(r),
            n(width)
        ));
        return;
    }
    let (x0, y0) = polar(cx, cy, r, from);
    let (x1, y1) = polar(cx, cy, r, to);
    let large = u8::from(to - from > 180.0);
    svg.raw(&format!(
        r#"<path d="M{} {}A{r} {r} 0 {large} 1 {} {}" fill="none" stroke="{color}" stroke-width="{}"{extra}/>"#,
        n(x0),
        n(y0),
        n(x1),
        n(y1),
        n(width)
    ));
}

/// The outline of a ring band from `from` to `to`: a face drawn hollow.
#[allow(clippy::too_many_arguments)] // a band and its colour
fn band_outline(
    svg: &mut Svg,
    cx: f32,
    cy: f32,
    inner: f32,
    outer: f32,
    from: f32,
    to: f32,
    color: Rgb,
) {
    let to = to.min(from + 359.0);
    let large = u8::from(to - from > 180.0);
    let (ax, ay) = polar(cx, cy, outer, from);
    let (bx, by) = polar(cx, cy, outer, to);
    let (cx2, cy2) = polar(cx, cy, inner, to);
    let (dx, dy) = polar(cx, cy, inner, from);
    svg.raw(&format!(
        r#"<path d="M{} {}A{outer} {outer} 0 {large} 1 {} {}L{} {}A{inner} {inner} 0 {large} 0 {} {}Z" fill="none" stroke="{color}" stroke-width="1.5" stroke-linejoin="round"/>"#,
        n(ax),
        n(ay),
        n(bx),
        n(by),
        n(cx2),
        n(cy2),
        n(dx),
        n(dy)
    ));
}

/// A segmented arc of `count` cells from `from`, `sweep` degrees clockwise, lit by `ratio`.
#[allow(clippy::too_many_arguments)] // an arc and its colours
fn segments(
    svg: &mut Svg,
    (cx, cy): (f32, f32),
    (inner, outer): (f32, f32),
    from: f32,
    sweep: f32,
    count: u32,
    ratio: Option<f32>,
    lit: Rgb,
    track: Rgb,
) {
    #[allow(clippy::cast_precision_loss)] // a handful of cells
    let per = sweep / count as f32;
    #[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)] // 0..=count
    let on = ratio.map_or(0, |ratio| {
        (ratio.clamp(0.0, 1.0) * count as f32).round() as u32
    });
    for cell in 0..count {
        #[allow(clippy::cast_precision_loss)] // a handful of cells
        let (a, b) = (
            from + per * cell as f32 + 1.5,
            from + per * (cell + 1) as f32 - 1.5,
        );
        let color = if cell < on { lit } else { track };
        let (ax, ay) = polar(cx, cy, outer, a);
        let (bx, by) = polar(cx, cy, outer, b);
        let (ix, iy) = polar(cx, cy, inner, b);
        let (jx, jy) = polar(cx, cy, inner, a);
        svg.raw(&format!(
            r#"<path d="M{} {}A{outer} {outer} 0 0 1 {} {}L{} {}A{inner} {inner} 0 0 0 {} {}Z" fill="{color}"/>"#,
            n(ax),
            n(ay),
            n(bx),
            n(by),
            n(ix),
            n(iy),
            n(jx),
            n(jy)
        ));
    }
}

/// A long bar: the track, then the lit part from the left.
#[allow(clippy::too_many_arguments)] // a bar and its colours
fn bar(
    svg: &mut Svg,
    left: f32,
    right: f32,
    top: f32,
    height: f32,
    ratio: Option<f32>,
    lit: Rgb,
    track: Rgb,
) {
    svg.rect(
        left,
        top,
        right - left,
        height,
        1.0,
        &track.to_string(),
        1.0,
    );
    if let Some(ratio) = ratio.filter(|ratio| *ratio > 0.0) {
        let width = (right - left) * ratio.clamp(0.0, 1.0);
        svg.rect(
            left,
            top,
            width.max(2.0),
            height,
            1.0,
            &lit.to_string(),
            1.0,
        );
    }
}

/// A filled pill holding `word`, its left edge at `x` (its right edge with `Anchor::End`).
fn tag(svg: &mut Svg, ink: &Ink, x: f32, top: f32, word: &str, color: Rgb, anchor: Anchor) -> f32 {
    let size = 11.0;
    let width = word_width(ink.font, word, size) + 10.0;
    let left = if matches!(anchor, Anchor::End) {
        x - width
    } else {
        x
    };
    pill(
        svg,
        ink,
        left,
        left + width,
        top,
        TAB_H,
        size,
        word,
        true,
        color,
    );
    width
}

/// The word a failing tank's pill says, and its colour.
fn fuel_word(level: Level) -> Option<(&'static str, Rgb)> {
    let theme = Theme::current();
    match level {
        Level::Calm => None,
        Level::Low => Some(("LOW", palette::WARN)),
        Level::Critical => Some(("CRIT", theme.get(Role::Danger))),
    }
}

fn no_ship(svg: &mut Svg, ink: &Ink) {
    let theme = Theme::current();
    big(
        svg,
        ink,
        LEFT + 4.0,
        62.0,
        Slot::new(80.0, 28.0, 14.0),
        theme.get(Role::Absent),
        Anchor::Start,
        "- -",
    );
    label(
        svg,
        ink,
        LEFT + 4.0,
        88.0,
        15.0,
        theme.get(Role::Absent),
        Anchor::Start,
        "NO SHIP",
    );
}

/// The four vitals in ROWS order: word, ratio, level.
fn vitals(view: &ShipView) -> [(&'static str, Option<f32>, Level); 4] {
    [
        (
            "SHD",
            view.shields.as_ref().map(|s| s.level),
            view.shields_level(),
        ),
        ("HULL", view.hull, view.hull_level()),
        ("H2", view.hydrogen, view.hydrogen_level()),
        ("QT", view.quantum, view.quantum_level()),
    ]
}

/// The shield total as ALL draws it: critical when down, calm otherwise.
fn shield_vital(view: &ShipView) -> Level {
    if view.shields.as_ref().is_some_and(Shields::down) {
        Level::Critical
    } else {
        Level::Calm
    }
}

/// ALL / ROWS: SHD, HULL, H2, QT with a long cell bar and the percentage.
fn rows(svg: &mut Svg, ink: &Ink, page: &Page<'_>) {
    let track = ink.faded(ink.accent, 0.25);
    for (row, (word, value, level)) in vitals(page.view).into_iter().enumerate() {
        let level = if row == 0 {
            shield_vital(page.view)
        } else {
            level
        };
        #[allow(clippy::cast_precision_loss)] // four rows
        let baseline = 40.0 + row as f32 * 17.0;
        label(
            svg,
            ink,
            LEFT,
            baseline,
            SMALL + 1.0,
            Page::tint(ink, level),
            Anchor::Start,
            word,
        );
        cells(
            svg,
            48.0,
            148.0,
            baseline - 10.0,
            10.0,
            12,
            value,
            page.lit(ink, value, level),
            track,
        );
        let (text, color) = page.pct(ink, value, level);
        label(
            svg,
            ink,
            RIGHT,
            baseline,
            SMALL + 2.0,
            color,
            Anchor::End,
            &text,
        );
    }
}

fn emblem(svg: &mut Svg, ink: &Ink, page: &Page<'_>, (cx, cy): (f32, f32), size: f32) {
    let logo = page
        .view
        .name
        .as_ref()
        .and_then(|name| name.known_code())
        .and_then(maker::logo);
    match logo {
        Some(logo) => maker::draw(
            svg,
            logo,
            (cx - size / 2.0, cy - size / 2.0, size, size),
            logo_paint(page.logo, ink),
        ),
        None => glyph(svg, cx, cy, size, ink.faded(ink.accent, 0.75)),
    }
}

// `text` letter-spaced, or fitted unspaced when the spaced word overflows `room`.
#[allow(clippy::too_many_arguments)] // a line of text and where it goes
fn spaced(
    svg: &mut Svg,
    ink: &Ink,
    x: f32,
    baseline: f32,
    room: f32,
    size: f32,
    color: Rgb,
    text: &str,
) {
    let gap = 1.0;
    #[allow(clippy::cast_precision_loss)] // a maker's word
    let spread =
        word_width(ink.font, text, size) + gap * text.chars().count().saturating_sub(1) as f32;
    if spread > room {
        fitted(
            svg,
            ink,
            x,
            baseline,
            Slot::new(room, size, 8.0),
            color,
            Anchor::Start,
            text,
        );
        return;
    }
    let mut at = x;
    let mut letter = [0u8; 4];
    for c in text.chars() {
        let letter = c.encode_utf8(&mut letter);
        label(svg, ink, at, baseline, size, color, Anchor::Start, letter);
        at += word_width(ink.font, letter, size) + gap;
    }
}

fn model_lines(
    svg: &mut Svg,
    ink: &Ink,
    view: &ShipView,
    x: f32,
    model: (f32, Slot),
    variant: (f32, Slot),
    variant_color: Rgb,
) {
    let theme = Theme::current();
    let Some(name) = view.name.as_ref() else {
        label(
            svg,
            ink,
            x,
            model.0,
            model.1.nominal,
            theme.get(Role::Absent),
            Anchor::Start,
            "--",
        );
        return;
    };
    fitted(
        svg,
        ink,
        x,
        model.0,
        model.1,
        ink.value,
        Anchor::Start,
        &name.model,
    );
    fitted(
        svg,
        ink,
        x,
        variant.0,
        variant.1,
        variant_color,
        Anchor::Start,
        &name.variant,
    );
}

/// ALL / PLATE: the maker's logo, maker, model and variant; SHD, HULL, H2, QT as a ticker below.
fn plate(svg: &mut Svg, ink: &Ink, page: &Page<'_>) {
    let theme = Theme::current();
    let view = page.view;
    emblem(svg, ink, page, (LEFT + 27.0, 47.0), 54.0);
    let x = 74.0;
    let room = RIGHT - x;
    if let Some(name) = view.name.as_ref() {
        spaced(svg, ink, x, 34.0, room, 11.0, ink.label, &name.maker);
    }
    model_lines(
        svg,
        ink,
        view,
        x,
        (58.0, Slot::new(room, 26.0, 16.0)),
        (74.0, Slot::new(room, 14.0, 9.0)),
        ink.accent,
    );
    let track = ink.faded(ink.accent, 0.25);
    for (index, (word, value, level)) in vitals(view).into_iter().enumerate() {
        let level = if index == 0 {
            shield_vital(view)
        } else {
            level
        };
        #[allow(clippy::cast_precision_loss)] // four columns
        let left = LEFT + index as f32 * 46.0;
        let right = left + 40.0;
        label(
            svg,
            ink,
            left,
            90.0,
            10.0,
            Page::tint(ink, level),
            Anchor::Start,
            word,
        );
        let (text, color) = if index == 0 && page.down() {
            (
                "DN".to_owned(),
                page.ink(ink, Level::Critical, theme.get(Role::Danger)),
            )
        } else {
            page.whole(ink, value, level)
        };
        let room = right - left - word_width(ink.font, word, 10.0) - 2.0;
        fitted(
            svg,
            ink,
            right,
            90.0,
            Slot::new(room, 14.0, 10.0),
            color,
            Anchor::End,
            &text,
        );
        bar(
            svg,
            left,
            right,
            92.5,
            2.5,
            value,
            page.lit(ink, value, level),
            track,
        );
    }
}

/// ALL / LOGO IN RING: the maker's logo in the face ring; model, variant, HULL, H2 and QT bars.
fn ringed(svg: &mut Svg, ink: &Ink, page: &Page<'_>) {
    let view = page.view;
    page.face_ring(svg, ink, 42.0, 60.0, 29.0, 6.0);
    emblem(svg, ink, page, (42.0, 60.0), 34.0);
    let x = 86.0;
    let room = RIGHT - x;
    model_lines(
        svg,
        ink,
        view,
        x,
        (40.0, Slot::new(room, 20.0, 12.0)),
        (52.0, Slot::new(room, 11.0, 8.0)),
        ink.label,
    );
    let track = ink.faded(ink.accent, 0.25);
    for (baseline, word, value, level) in [
        (68.0, "HULL", view.hull, view.hull_level()),
        (81.0, "H2", view.hydrogen, view.hydrogen_level()),
        (94.0, "QT", view.quantum, view.quantum_level()),
    ] {
        label(
            svg,
            ink,
            x,
            baseline,
            11.0,
            Page::tint(ink, level),
            Anchor::Start,
            word,
        );
        bar(
            svg,
            110.0,
            164.0,
            baseline - 7.0,
            5.0,
            value,
            page.lit(ink, value, level),
            track,
        );
        let (text, color) = page.whole(ink, value, level);
        label(svg, ink, RIGHT, baseline, 13.0, color, Anchor::End, &text);
    }
}

fn identity(
    svg: &mut Svg,
    ink: &Ink,
    view: &ShipView,
    left: f32,
    right: f32,
    fallback: &str,
    paint: maker::Paint,
) {
    let Some(name) = view.name.as_ref() else {
        fitted(
            svg,
            ink,
            left,
            HEAD,
            Slot::new(right - left, SMALL, 8.0),
            ink.label,
            Anchor::Start,
            fallback,
        );
        return;
    };
    let x = left + mark(svg, ink, name, left, right, paint);
    let room = right - x;
    let line = name.line();
    let text = if fits(ink, &line, room) {
        &line
    } else if name.variant.is_empty() {
        &name.model
    } else {
        &name.variant
    };
    fitted(
        svg,
        ink,
        x,
        HEAD,
        Slot::new(room, SMALL, 8.0),
        ink.value,
        Anchor::Start,
        text,
    );
}

// A line squeezed to 85% still reads.
fn fits(ink: &Ink, text: &str, room: f32) -> bool {
    word_width(ink.font, text, SMALL) * 0.85 <= room
}

fn mark(svg: &mut Svg, ink: &Ink, name: &Name, left: f32, right: f32, paint: maker::Paint) -> f32 {
    if let Some(logo) = name.known_code().and_then(maker::logo) {
        let face = word_face(ink.font);
        let cap = SMALL * grow(face) * face.cap_height();
        let frame = logo_box(logo.aspect(), left, cap);
        maker::draw(svg, logo, frame, paint);
        return frame.2 + 4.0;
    }
    let code = name.code();
    if code.is_empty() {
        return 0.0;
    }
    let advance = word_width(ink.font, &code, SMALL) + 4.0;
    if !fits(ink, &name.model, right - left - advance) {
        return 0.0;
    }
    label(
        svg,
        ink,
        left,
        HEAD,
        SMALL,
        ink.faded(ink.label, 0.7),
        Anchor::Start,
        &code,
    );
    advance
}

/// The model and variant as one line, and the maker.
fn title_of(view: &ShipView) -> Option<(String, String)> {
    view.name
        .as_ref()
        .map(|name| (name.line(), name.maker.clone()))
}

fn name_line(svg: &mut Svg, ink: &Ink, view: &ShipView, baseline: f32, size: f32, color: Rgb) {
    let theme = Theme::current();
    match title_of(view) {
        Some((title, maker)) => {
            let maker_width = word_width(ink.font, &maker, SMALL).min(60.0);
            fitted(
                svg,
                ink,
                LEFT,
                baseline,
                Slot::new(RIGHT - LEFT - maker_width - 8.0, size, 10.0),
                color,
                Anchor::Start,
                &title,
            );
            fitted(
                svg,
                ink,
                RIGHT,
                baseline,
                Slot::new(60.0, SMALL, 8.0),
                ink.label,
                Anchor::End,
                &maker,
            );
        }
        None => label(
            svg,
            ink,
            LEFT,
            baseline,
            size,
            theme.get(Role::Absent),
            Anchor::Start,
            "--",
        ),
    }
}

/// ALL / NAME + GAUGES: model and variant, maker right; four small arcs.
fn name_gauges(svg: &mut Svg, ink: &Ink, page: &Page<'_>) {
    name_line(svg, ink, page.view, 38.0, 15.0, ink.value);
    let track = ink.faded(ink.accent, 0.25);
    for (index, (word, value, level)) in vitals(page.view).into_iter().enumerate() {
        let level = if index == 0 {
            shield_vital(page.view)
        } else {
            level
        };
        #[allow(clippy::cast_precision_loss)] // four gauges
        let cx = LEFT + 22.5 + index as f32 * 45.0;
        segments(
            svg,
            (cx, 64.0),
            (12.0, 18.0),
            150.0,
            240.0,
            8,
            value,
            page.lit(ink, value, level),
            track,
        );
        let (text, color) = page.whole(ink, value, level);
        big(
            svg,
            ink,
            cx,
            centred(ink, 12.0, 64.0),
            Slot::new(22.0, 12.0, 8.0),
            color,
            Anchor::Middle,
            &text,
        );
        label(
            svg,
            ink,
            cx,
            93.0,
            SMALL,
            Page::tint(ink, level),
            Anchor::Middle,
            word,
        );
    }
}

/// ALL / NAME HEADER: the name as a quiet title; SHD, HULL, H2, QT as big numbers.
fn name_header(svg: &mut Svg, ink: &Ink, page: &Page<'_>) {
    name_line(svg, ink, page.view, 38.0, 15.0, ink.accent);
    svg.rect(
        LEFT,
        44.0,
        RIGHT - LEFT,
        1.0,
        0.0,
        &ink.faded(ink.accent, 0.35).to_string(),
        1.0,
    );
    for (index, (word, value, level)) in vitals(page.view).into_iter().enumerate() {
        let level = if index == 0 {
            shield_vital(page.view)
        } else {
            level
        };
        #[allow(clippy::cast_precision_loss)] // four columns
        let x = LEFT + index as f32 * 46.0;
        label(
            svg,
            ink,
            x,
            60.0,
            SMALL,
            Page::tint(ink, level),
            Anchor::Start,
            word,
        );
        let (text, color) = page.whole(ink, value, level);
        big(
            svg,
            ink,
            x,
            90.0,
            Slot::new(42.0, 26.0, 12.0),
            color,
            Anchor::Start,
            &text,
        );
    }
}

/// ALL / RINGS: face ring around the hull ring on the left; four labelled numbers on the right.
fn all_rings(svg: &mut Svg, ink: &Ink, page: &Page<'_>) {
    let view = page.view;
    page.face_ring(svg, ink, 42.0, 60.0, 30.0, 6.0);
    page.hull_ring(svg, ink, 42.0, 60.0, 20.0, 5.0);
    let (text, color) = page.whole(ink, view.hull, view.hull_level());
    big(
        svg,
        ink,
        42.0,
        centred(ink, 14.0, 60.0),
        Slot::new(24.0, 14.0, 9.0),
        color,
        Anchor::Middle,
        &text,
    );
    for (index, (word, value, level)) in vitals(view).into_iter().enumerate() {
        let level = if index == 0 {
            shield_vital(view)
        } else {
            level
        };
        let word = if index == 0 { "SHIELD" } else { word };
        let x = if index % 2 == 0 { 90.0 } else { 145.0 };
        let top = if index < 2 { 34.0 } else { 70.0 };
        label(
            svg,
            ink,
            x,
            top,
            SMALL,
            Page::tint(ink, level),
            Anchor::Start,
            word,
        );
        let (text, color) = if index == 0 {
            page.shield_total(ink)
        } else {
            page.pct(ink, value, level)
        };
        big(
            svg,
            ink,
            x,
            top + 21.0,
            Slot::new(48.0, 20.0, 11.0),
            color,
            Anchor::Start,
            &text,
        );
    }
}

/// DEF / RINGS: outer ring the faces, inner ring the hull; the totals and the weakest face.
fn def_rings(svg: &mut Svg, ink: &Ink, page: &Page<'_>) {
    let theme = Theme::current();
    page.face_ring(svg, ink, 42.0, 60.0, 30.0, 6.0);
    page.hull_ring(svg, ink, 42.0, 60.0, 20.0, 5.0);
    let x = 90.0;
    match page.footer() {
        Footer::Down => {
            label(
                svg,
                ink,
                x,
                LABEL_ROW,
                SMALL,
                Page::tint(ink, Level::Critical),
                Anchor::Start,
                "SHIELDS",
            );
            let (text, color) = page.shield_total(ink);
            big(
                svg,
                ink,
                x,
                70.0,
                Slot::new(RIGHT - x, 30.0, 14.0),
                color,
                Anchor::Start,
                &text,
            );
            page.hull_line(svg, ink, x, Anchor::Start);
        }
        Footer::Recharging => {
            tag(
                svg,
                ink,
                x,
                24.0,
                "RECHARGING",
                theme.get(Role::Charge),
                Anchor::Start,
            );
            let (text, color) = page.shield_total(ink);
            big(
                svg,
                ink,
                x,
                72.0,
                Slot::new(RIGHT - x, 30.0, 14.0),
                color,
                Anchor::Start,
                &text,
            );
            page.hull_line(svg, ink, RIGHT, Anchor::End);
        }
        _ => {
            page.totals(svg, ink, x, 66.0);
            page.draw_footer(svg, ink, x, Anchor::Start, None);
        }
    }
}

/// DEF / CROSS: face blocks around the logo on the left; totals and the weakest face.
fn cross(svg: &mut Svg, ink: &Ink, page: &Page<'_>) {
    let theme = Theme::current();
    let (cx, cy) = (48.0, 60.0);
    emblem(svg, ink, page, (cx, cy), 18.0);
    let places: &[(f32, f32)] = match page.view.shields.as_ref().map_or(4, |s| s.faces.len()) {
        0 | 1 => {
            bubble(svg, ink, page, cx, cy);
            &[]
        }
        2 => &[(0.0, -21.0), (0.0, 21.0)],
        _ => &[(0.0, -21.0), (0.0, 21.0), (-29.0, 0.0), (29.0, 0.0)],
    };
    let (bw, bh) = (26.0, 16.0);
    let shields = page.view.shields.as_ref();
    let down = page.down();
    for (index, (dx, dy)) in places.iter().enumerate() {
        let ratio = shields.and_then(|s| {
            if s.faces.is_empty() {
                Some(s.level)
            } else {
                s.faces.get(index).copied()
            }
        });
        let (left, top) = (cx + dx - bw / 2.0, cy + dy - bh / 2.0);
        let text_y = centred(ink, 11.0, cy + dy);
        match ratio {
            Some(ratio) if !down => {
                let level = face_level(ratio);
                let fill = if level == Level::Low {
                    palette::WARN
                } else if ratio < FACE_DIM {
                    ink.faded(ink.accent, 0.45)
                } else {
                    ink.accent
                };
                svg.rect(left, top, bw, bh, 2.0, &fill.to_string(), 1.0);
                label(
                    svg,
                    ink,
                    cx + dx,
                    text_y,
                    11.0,
                    theme.get(Role::Face),
                    Anchor::Middle,
                    &percent(Some(ratio)),
                );
            }
            _ => {
                let color = if down {
                    page.ink(ink, Level::Critical, theme.get(Role::Danger))
                } else {
                    theme.get(Role::Absent)
                };
                svg.raw(&format!(
                    r#"<rect x="{}" y="{}" width="{}" height="{}" rx="2" fill="none" stroke="{color}" stroke-width="1.5"/>"#,
                    n(left + 0.75),
                    n(top + 0.75),
                    n(bw - 1.5),
                    n(bh - 1.5)
                ));
                let word = if down { "0" } else { "--" };
                label(svg, ink, cx + dx, text_y, 11.0, color, Anchor::Middle, word);
            }
        }
    }
    page.totals(svg, ink, 98.0, 66.0);
    page.draw_footer(svg, ink, 98.0, Anchor::Start, None);
}

/// A bubble shield on CROSS: one ring around the glyph, coloured as a face block is.
fn bubble(svg: &mut Svg, ink: &Ink, page: &Page<'_>, cx: f32, cy: f32) {
    let theme = Theme::current();
    let (r, width) = (25.0, 4.0);
    let ratio = page
        .view
        .shields
        .as_ref()
        .map(|s| s.faces.first().copied().unwrap_or(s.level));
    let color = match ratio {
        _ if page.down() => page.ink(ink, Level::Critical, theme.get(Role::Danger)),
        None => theme.get(Role::Absent),
        Some(ratio) if face_level(ratio) == Level::Low => palette::WARN,
        Some(ratio) if ratio < FACE_DIM => ink.faded(ink.accent, 0.45),
        Some(_) => ink.accent,
    };
    if page.down() || ratio.is_none() {
        svg.raw(&format!(
            r#"<circle cx="{}" cy="{}" r="{}" fill="none" stroke="{color}" stroke-width="1.5"/>"#,
            n(cx),
            n(cy),
            n(r)
        ));
    } else {
        svg.raw(&format!(
            r#"<circle cx="{}" cy="{}" r="{}" fill="none" stroke="{color}" stroke-width="{}"/>"#,
            n(cx),
            n(cy),
            n(r),
            n(width)
        ));
    }
}

/// The change over the samples held, `HULL -18 IN 60 S`; `SHD` when only the shields moved.
fn trend_line(
    samples: &std::collections::VecDeque<crate::keys::ship::TrendSample>,
) -> Option<(String, i32)> {
    const LEAST: usize = 10;
    if samples.len() < LEAST {
        return None;
    }
    let seconds = samples.len();
    let change = |pick: fn(&crate::keys::ship::TrendSample) -> Option<f32>| {
        let first = samples.iter().find_map(pick)?;
        let last = samples.iter().rev().find_map(pick)?;
        #[allow(clippy::cast_possible_truncation)] // within ±100
        Some(((last - first) * 100.0).round() as i32)
    };
    let hull = change(|sample| sample.1);
    let shields = change(|sample| sample.0);
    let (word, points) = match (hull, shields) {
        (Some(0) | None, Some(points)) if points != 0 => ("SHD", points),
        (Some(points), _) => ("HULL", points),
        (None, _) => return None,
    };
    let signed = if points == 0 {
        "0".to_owned()
    } else {
        format!("{points:+}")
    };
    Some((format!("{word} {signed} IN {seconds} S"), points))
}

/// The bottom of the trend's scale: a tenth under the lowest sample, the top being full.
fn trend_floor(samples: &std::collections::VecDeque<crate::keys::ship::TrendSample>) -> f32 {
    let lowest = samples
        .iter()
        .flat_map(|(shields, hull)| [*shields, *hull])
        .flatten()
        .fold(1.0_f32, f32::min);
    ((lowest * 10.0).floor() / 10.0 - 0.1).clamp(0.0, 0.9)
}

/// A line through the samples from `floor` to full, newest at the right; gaps break it.
fn trend_path(
    values: &[Option<f32>],
    floor: f32,
    (left, top, right, bottom): (f32, f32, f32, f32),
) -> String {
    #[allow(clippy::cast_precision_loss)] // sixty samples
    let step = (right - left) / (TREND_SAMPLES - 1) as f32;
    #[allow(clippy::cast_precision_loss)] // sixty samples
    let start = right - step * values.len().saturating_sub(1) as f32;
    let mut d = String::new();
    let mut pen_down = false;
    for (index, value) in values.iter().enumerate() {
        let Some(value) = value else {
            pen_down = false;
            continue;
        };
        #[allow(clippy::cast_precision_loss)] // sixty samples
        let x = start + step * index as f32;
        let y = bottom - (value.clamp(floor, 1.0) - floor) / (1.0 - floor) * (bottom - top);
        d.push_str(&format!(
            "{}{} {}",
            if pen_down { "L" } else { "M" },
            n(x),
            n(y)
        ));
        pen_down = true;
    }
    d
}

/// DEF / TREND: the last minute, shields dashed and hull solid; totals on the left.
fn trend(svg: &mut Svg, ink: &Ink, page: &Page<'_>) {
    let theme = Theme::current();
    let view = page.view;
    let hull_level = view.hull_level();
    let shield_label = if page.down() {
        Page::tint(ink, Level::Critical)
    } else {
        ink.label
    };
    label(
        svg,
        ink,
        LEFT,
        36.0,
        SMALL,
        shield_label,
        Anchor::Start,
        "SHD",
    );
    let (text, color) = page.shield_total(ink);
    big(
        svg,
        ink,
        LEFT,
        57.0,
        Slot::new(52.0, 20.0, 11.0),
        color,
        Anchor::Start,
        &text,
    );
    label(
        svg,
        ink,
        LEFT,
        72.0,
        SMALL,
        Page::tint(ink, hull_level),
        Anchor::Start,
        "HULL",
    );
    let (text, color) = page.pct(ink, view.hull, hull_level);
    big(
        svg,
        ink,
        LEFT,
        93.0,
        Slot::new(52.0, 20.0, 11.0),
        color,
        Anchor::Start,
        &text,
    );
    let frame = (68.0, 28.0, RIGHT, 76.0);
    let grid = ink.faded(ink.accent, 0.3);
    for y in [frame.1, (frame.1 + frame.3) / 2.0, frame.3] {
        svg.raw(&format!(
            r#"<path d="M{} {}H{}" stroke="{grid}" stroke-width="1" stroke-dasharray="2 3"/>"#,
            n(frame.0),
            n(y),
            n(frame.2)
        ));
    }
    let samples = page.watch.trend();
    let floor = trend_floor(samples);
    let shields: Vec<Option<f32>> = samples.iter().map(|sample| sample.0).collect();
    let hull: Vec<Option<f32>> = samples.iter().map(|sample| sample.1).collect();
    let shield_color = if page.down() {
        theme.get(Role::Danger)
    } else {
        ink.accent
    };
    let d = trend_path(&shields, floor, frame);
    if !d.is_empty() {
        svg.raw(&format!(
            r#"<path d="{d}" fill="none" stroke="{shield_color}" stroke-width="2" stroke-dasharray="5 3"/>"#
        ));
    }
    let d = trend_path(&hull, floor, frame);
    if !d.is_empty() {
        let color = level_color(hull_level, ink.value);
        svg.raw(&format!(
            r#"<path d="{d}" fill="none" stroke="{color}" stroke-width="2"/>"#
        ));
    }
    let calm = trend_line(samples).map(|(text, points)| {
        let color = if points < 0 { palette::WARN } else { ink.label };
        (text, color)
    });
    page.draw_footer(svg, ink, RIGHT, Anchor::End, calm);
}

/// DEF / HORNET: the glyph inside the face ring, its outline in the hull's colour.
fn hornet(svg: &mut Svg, ink: &Ink, page: &Page<'_>) {
    let theme = Theme::current();
    let view = page.view;
    page.face_ring(svg, ink, 42.0, 60.0, 31.0, 6.0);
    let outline = if view.hull.is_some() {
        page.ink(ink, view.hull_level(), ink.accent)
    } else {
        theme.get(Role::Absent)
    };
    glyph_outline(svg, 42.0, 60.0, 38.0, outline, 1.8);
    page.totals(svg, ink, 90.0, 66.0);
    page.draw_footer(svg, ink, 90.0, Anchor::Start, None);
}

/// The two tanks: word, short word, ratio, level.
fn tanks(view: &ShipView) -> [(&'static str, &'static str, Option<f32>, Level); 2] {
    [
        ("HYDROGEN", "H2", view.hydrogen, view.hydrogen_level()),
        ("QUANTUM", "QT", view.quantum, view.quantum_level()),
    ]
}

/// FUEL / GAUGES: two E-F segment arcs, HYDROGEN and QUANTUM.
fn fuel_gauges(svg: &mut Svg, ink: &Ink, page: &Page<'_>) {
    let track = ink.faded(ink.accent, 0.25);
    for (index, (word, _, value, level)) in tanks(page.view).into_iter().enumerate() {
        #[allow(clippy::cast_precision_loss)] // two tanks
        let cx = 55.0 + index as f32 * 90.0;
        segments(
            svg,
            (cx, 62.0),
            (20.0, 30.0),
            150.0,
            240.0,
            12,
            value,
            page.lit(ink, value, level),
            track,
        );
        let (text, color) = page.whole(ink, value, level);
        big(
            svg,
            ink,
            cx,
            centred(ink, 18.0, 62.0),
            Slot::new(34.0, 18.0, 10.0),
            color,
            Anchor::Middle,
            &text,
        );
        label(
            svg,
            ink,
            cx,
            94.0,
            SMALL,
            Page::tint(ink, level),
            Anchor::Middle,
            word,
        );
    }
}

/// FUEL / BARS: two long bars with the percentages.
fn fuel_bars(svg: &mut Svg, ink: &Ink, page: &Page<'_>) {
    let track = ink.faded(ink.accent, 0.25);
    for (index, (word, _, value, level)) in tanks(page.view).into_iter().enumerate() {
        #[allow(clippy::cast_precision_loss)] // two tanks
        let baseline = 42.0 + index as f32 * 34.0;
        label(
            svg,
            ink,
            LEFT,
            baseline,
            SMALL,
            Page::tint(ink, level),
            Anchor::Start,
            word,
        );
        if let Some((pill_word, color)) = fuel_word(level) {
            let x = LEFT + word_width(ink.font, word, SMALL) + 8.0;
            tag(
                svg,
                ink,
                x,
                baseline - 13.0,
                pill_word,
                color,
                Anchor::Start,
            );
        }
        let (text, color) = page.pct(ink, value, level);
        big(
            svg,
            ink,
            RIGHT,
            baseline + 2.0,
            Slot::new(50.0, 20.0, 11.0),
            color,
            Anchor::End,
            &text,
        );
        bar(
            svg,
            LEFT,
            RIGHT,
            baseline + 6.0,
            9.0,
            value,
            page.lit(ink, value, level),
            track,
        );
    }
}

/// FUEL / NUMBERS: the two numbers, as big as the strip allows.
fn fuel_numbers(svg: &mut Svg, ink: &Ink, page: &Page<'_>) {
    svg.rect(
        99.5,
        28.0,
        1.0,
        64.0,
        0.0,
        &ink.faded(ink.accent, 0.35).to_string(),
        1.0,
    );
    for (index, (word, _, value, level)) in tanks(page.view).into_iter().enumerate() {
        #[allow(clippy::cast_precision_loss)] // two tanks
        let x = LEFT + index as f32 * 98.0;
        label(
            svg,
            ink,
            x,
            38.0,
            SMALL,
            Page::tint(ink, level),
            Anchor::Start,
            word,
        );
        if let Some((pill_word, color)) = fuel_word(level) {
            let right = (x + 86.0).min(RIGHT);
            tag(svg, ink, right, 26.0, pill_word, color, Anchor::End);
        }
        let (text, color) = page.whole(ink, value, level);
        big(
            svg,
            ink,
            x,
            88.0,
            Slot::new(66.0, 46.0, 20.0),
            color,
            Anchor::Start,
            &text,
        );
        if value.is_some() {
            let width = word_width(ink.font, &text, 46.0).min(66.0);
            label(
                svg,
                ink,
                x + width + 3.0,
                88.0,
                SMALL,
                Page::tint(ink, level),
                Anchor::Start,
                "%",
            );
        }
    }
}

/// FUEL / DOTS: ten dots per tank.
fn fuel_dots(svg: &mut Svg, ink: &Ink, page: &Page<'_>) {
    let track = ink.faded(ink.accent, 0.25);
    for (index, (_, short, value, level)) in tanks(page.view).into_iter().enumerate() {
        #[allow(clippy::cast_precision_loss)] // two tanks
        let baseline = 52.0 + index as f32 * 34.0;
        label(
            svg,
            ink,
            LEFT,
            baseline,
            SMALL + 3.0,
            Page::tint(ink, level),
            Anchor::Start,
            short,
        );
        #[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)] // 0..=10
        let on = value.map_or(0, |ratio| (ratio.clamp(0.0, 1.0) * 10.0).round() as u32);
        let lit = page.lit(ink, value, level);
        for dot in 0..10u32 {
            #[allow(clippy::cast_precision_loss)] // ten dots
            let cx = 42.0 + dot as f32 * 10.5;
            let color = if dot < on { lit } else { track };
            svg.raw(&format!(
                r#"<circle cx="{}" cy="{}" r="4" fill="{color}"/>"#,
                n(cx),
                n(baseline - 6.0)
            ));
        }
        let (text, color) = page.pct(ink, value, level);
        big(
            svg,
            ink,
            RIGHT,
            baseline,
            Slot::new(44.0, 18.0, 10.0),
            color,
            Anchor::End,
            &text,
        );
    }
}

fn count_text(page: &Page<'_>, ink: &Ink, count: Option<u32>) -> (String, Rgb) {
    let theme = Theme::current();
    match count {
        Some(count) => (
            count.to_string(),
            page.ink(ink, count_level(count), ink.value),
        ),
        None => ("--".to_owned(), theme.get(Role::Absent)),
    }
}

/// ARMS / PRESET: `WEAPON PRESET`, the preset name, then DECOY and NOISE counts.
fn preset(svg: &mut Svg, ink: &Ink, page: &Page<'_>) {
    let theme = Theme::current();
    let view = page.view;
    label(
        svg,
        ink,
        LEFT,
        36.0,
        SMALL,
        ink.label,
        Anchor::Start,
        "WEAPON PRESET",
    );
    match &view.preset {
        Some(name) => fitted(
            svg,
            ink,
            LEFT,
            58.0,
            Slot::new(RIGHT - LEFT, 18.0, 10.0),
            ink.value,
            Anchor::Start,
            &name.to_uppercase(),
        ),
        None => label(
            svg,
            ink,
            LEFT,
            58.0,
            18.0,
            theme.get(Role::Absent),
            Anchor::Start,
            "--",
        ),
    }
    svg.rect(
        LEFT,
        64.0,
        RIGHT - LEFT,
        1.0,
        0.0,
        &ink.faded(ink.accent, 0.35).to_string(),
        1.0,
    );
    for (x, word, count) in [(LEFT, "DECOY", view.decoy), (104.0, "NOISE", view.noise)] {
        label(
            svg,
            ink,
            x,
            88.0,
            SMALL,
            Page::tint(ink, counted(count)),
            Anchor::Start,
            word,
        );
        let (text, color) = count_text(page, ink, count);
        big(
            svg,
            ink,
            x + 46.0,
            92.0,
            Slot::new(38.0, 22.0, 12.0),
            color,
            Anchor::Start,
            &text,
        );
    }
}

/// ARMS / COUNTS: DECOY and NOISE big, the preset as a footer.
fn counts(svg: &mut Svg, ink: &Ink, page: &Page<'_>) {
    let theme = Theme::current();
    let view = page.view;
    svg.rect(
        99.5,
        28.0,
        1.0,
        50.0,
        0.0,
        &ink.faded(ink.accent, 0.35).to_string(),
        1.0,
    );
    for (x, word, count) in [(LEFT, "DECOY", view.decoy), (108.0, "NOISE", view.noise)] {
        label(
            svg,
            ink,
            x,
            36.0,
            SMALL,
            Page::tint(ink, counted(count)),
            Anchor::Start,
            word,
        );
        let (text, color) = count_text(page, ink, count);
        big(
            svg,
            ink,
            x,
            76.0,
            Slot::new(80.0, 38.0, 16.0),
            color,
            Anchor::Start,
            &text,
        );
    }
    match &view.preset {
        Some(name) => fitted(
            svg,
            ink,
            LEFT,
            94.0,
            Slot::new(RIGHT - LEFT, SMALL + 2.0, 9.0),
            ink.accent,
            Anchor::Start,
            &name.to_uppercase(),
        ),
        None => label(
            svg,
            ink,
            LEFT,
            94.0,
            SMALL,
            theme.get(Role::Absent),
            Anchor::Start,
            "--",
        ),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn ship_low_draws_warn_side_bars() {
        let view = with(|v| v.hull = Some(0.4));
        let watch = Watch::default();
        let page = Page {
            tab: Tab::All,
            style: 0,
            view: &view,
            watch: &watch,
            stale: false,
            motion: Motion::default(),
            logo: LogoColour::Tint,
        };
        let ink = Ink::new(&Look::from_settings(&json!({})), true);
        let mut svg = Svg::new();
        page.edge(&mut svg, &ink);
        let text = svg.finish().as_str().to_owned();
        assert!(text.contains(&format!(r#"fill="none" stroke="{}""#, palette::WARN)));
        assert!(text.contains("M1.5 6V94M198.5 6V94"));
        assert!(text.contains(r#"<path d="M1.5 6V94M198.5 6V94""#));
    }

    fn near(a: f32, b: f32) -> bool {
        (a - b).abs() < 1e-3
    }

    fn lit(faces: usize, ratio: f32) -> Option<(f32, f32)> {
        let (from, to) = spans(faces)[0];
        lit_arc(faces, from, to, ratio)
    }

    #[test]
    fn a_face_fills_outward_from_the_middle_of_its_arc() {
        let (from, to) = lit(4, 0.5).expect("lit");
        assert!(near(from, -109.0) && near(to, -71.0), "{from} to {to}");
    }

    #[test]
    fn a_full_face_spans_its_whole_arc() {
        let (from, to) = lit(4, 1.0).expect("lit");
        assert!(near(from, -128.0) && near(to, -52.0), "{from} to {to}");
        let (from, to) = lit(4, 1.5).expect("lit");
        assert!(near(from, -128.0) && near(to, -52.0), "{from} to {to}");
    }

    #[test]
    fn a_bubble_grows_from_the_top() {
        let (from, to) = lit(1, 0.5).expect("lit");
        assert!(near(from, -180.0) && near(to, 0.0), "{from} to {to}");
        let (from, to) = lit(1, 0.1).expect("lit");
        assert!(near(from, -108.0) && near(to, -72.0), "{from} to {to}");
    }

    #[test]
    fn an_empty_face_has_no_lit_arc() {
        assert_eq!(lit(4, 0.0), None);
    }

    #[test]
    fn two_faces_centre_on_top_and_bottom() {
        let spans = spans(2);
        let top = lit_arc(2, spans[0].0, spans[0].1, 0.5).expect("lit");
        let bottom = lit_arc(2, spans[1].0, spans[1].1, 0.5).expect("lit");
        assert!(near(f32::midpoint(top.0, top.1), -90.0));
        assert!(near(f32::midpoint(bottom.0, bottom.1), 90.0));
    }

    #[test]
    fn the_four_face_ring_draws_a_track_and_a_lit_arc_per_face() {
        let view = calm();
        let watch = Watch::default();
        let page = Page {
            tab: Tab::All,
            style: 0,
            view: &view,
            watch: &watch,
            stale: false,
            motion: Motion::default(),
            logo: LogoColour::Tint,
        };
        let ink = Ink::new(&Look::from_settings(&json!({})), true);
        let mut svg = Svg::new();
        page.face_ring(&mut svg, &ink, 100.0, 100.0, 50.0, 6.0);
        assert_eq!(svg.finish().as_str().matches("<path").count(), 8);
    }

    fn act(dial: &mut ShipDial, gesture: Gesture, sense: Sense) -> Effect {
        apply(dial, gesture, &json!({}), sense, None, false, false)
    }

    #[test]
    fn a_turn_steps_tabs_a_push_cycles_styles_a_long_push_goes_to_all() {
        let style = ShipDialStyle::from_settings(&json!({}));
        let sense = Sense {
            tick: 5,
            flip: None,
        };
        let mut dial = ShipDial::default();
        assert_eq!(act(&mut dial, Gesture::Rotate(1), sense), Effect::Moved);
        assert_eq!(shown(&style, dial, None, 5), Tab::Def);
        act(&mut dial, Gesture::Rotate(-2), sense);
        assert_eq!(shown(&style, dial, None, 5), Tab::Arms);
        act(&mut dial, Gesture::Release, sense);
        assert_eq!(style_of(&style, dial, Tab::Arms), 1);
        act(&mut dial, Gesture::Release, sense);
        assert_eq!(style_of(&style, dial, Tab::Arms), 0);
        act(&mut dial, Gesture::Hold, sense);
        assert_eq!(shown(&style, dial, None, 5), Tab::All);
    }

    #[test]
    fn a_tap_on_a_tab_picks_it() {
        let mut dial = ShipDial::default();
        let (_, left, right) = strip()[2];
        #[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)] // on the strip
        let x = ((left + right) / 2.0) as u32;
        apply(
            &mut dial,
            Gesture::Tap,
            &json!({}),
            Sense::default(),
            Some([x, 8]),
            false,
            false,
        );
        assert_eq!(
            shown(&ShipDialStyle::from_settings(&json!({})), dial, None, 0),
            Tab::Fuel
        );
    }

    #[test]
    fn a_critical_edge_brings_up_its_tab_for_five_seconds_unless_touched_or_off() {
        let style = ShipDialStyle::from_settings(&json!({ "ssd_start": "arms" }));
        let dial = ShipDial::default();
        let flip = Some((Section::Def, 10));
        assert_eq!(shown(&style, dial, flip, 20), Tab::Def);
        assert_eq!(shown(&style, dial, flip, 10 + FLIP_TICKS), Tab::Arms);
        let touched = ShipDial {
            touched: 12,
            ..dial
        };
        assert_eq!(shown(&style, touched, flip, 20), Tab::Arms);
        let off = ShipDialStyle::from_settings(&json!({ "ssd_start": "arms", "ssd_auto": false }));
        assert_eq!(shown(&off, dial, flip, 20), Tab::Arms);
        assert_eq!(
            shown(&style, dial, Some((Section::Fuel, 10)), 20),
            Tab::Fuel
        );
    }

    #[test]
    fn styles_start_where_the_settings_say() {
        let style = ShipDialStyle::from_settings(
            &json!({ "ssd_all": "e", "ssd_def": "z", "ssd_arms": "b" }),
        );
        assert_eq!(style.styles, [4, 3, 0, 1]);
        let unset = ShipDialStyle::from_settings(&json!({}));
        assert_eq!(unset.styles, [5, 0, 0, 0]);
        let empty = ShipDialStyle::from_settings(&json!({ "ssd_all": "" }));
        assert_eq!(empty.styles[0], 5);
        let rows = ShipDialStyle::from_settings(&json!({ "ssd_all": "a" }));
        assert_eq!(rows.styles[0], 0);
        let far = ShipDialStyle::from_settings(&json!({ "ssd_all": "A" }));
        assert_eq!(far.styles[0], 5);
    }

    #[test]
    fn a_push_on_the_plate_wraps_to_rows() {
        let style = ShipDialStyle::from_settings(&json!({}));
        let sense = Sense {
            tick: 5,
            flip: None,
        };
        let mut dial = ShipDial::default();
        assert_eq!(style_of(&style, dial, Tab::All), 5);
        act(&mut dial, Gesture::Release, sense);
        assert_eq!(style_of(&style, dial, Tab::All), 0);
    }

    #[test]
    fn the_logo_setting_reads_tint_unless_brand() {
        let read = |v: serde_json::Value| ShipDialStyle::from_settings(&v).logo;
        assert_eq!(read(json!({})), LogoColour::Tint);
        assert_eq!(read(json!({ "ssd_logo": "" })), LogoColour::Tint);
        assert_eq!(read(json!({ "ssd_logo": "other" })), LogoColour::Tint);
        assert_eq!(read(json!({ "ssd_logo": "brand" })), LogoColour::Brand);
    }

    use crate::keys::ship::Name;
    use crate::tick::FlashPhase;
    use sc_telemetry_proto::v1::{
        TelemetryStreamResponse, VehicleFrame, VehicleShields, VehicleState,
    };
    use std::time::{Duration, Instant};

    fn ctx(tick: u64, stale: bool) -> RenderContext<'static> {
        static FRAME: std::sync::OnceLock<TelemetryStreamResponse> = std::sync::OnceLock::new();
        RenderContext {
            frame: Some(FRAME.get_or_init(Default::default)),
            phase: FlashPhase::at(tick),
            stale,
            live: true,
            dead: false,
            tick,
            must_draw: false,
        }
    }

    fn looks() -> Vec<(Tab, u8)> {
        Tab::ALL
            .into_iter()
            .flat_map(|tab| (0..tab.styles()).map(move |style| (tab, style)))
            .collect()
    }

    fn dial_key(tab: Tab, style: u8) -> KeyInstance {
        let mut settings = json!({ "ssd_start": tab.id() });
        settings[keys::STYLES[tab.index()]] = json!(char::from(b'a' + style).to_string());
        KeyInstance::new(crate::keys::ENCODER_SHIP, "DEVICE0", settings)
    }

    fn paint(look: (Tab, u8), view: &ShipView, watch: &Watch, tick: u64, stale: bool) -> KeyUpdate {
        render(
            "k",
            &dial_key(look.0, look.1),
            &ctx(tick, stale),
            ShipDial::default(),
            view,
            watch,
            |_| false,
        )
        .expect("renders")
    }

    fn calm() -> ShipView {
        ShipView {
            present: true,
            name: Some(Name {
                maker: "DRAKE".into(),
                model: "CUTLASS".into(),
                variant: "BLACK".into(),
            }),
            shields: Some(Shields {
                level: 0.85,
                faces: vec![1.0, 0.6, 0.88, 0.92],
            }),
            hull: Some(0.72),
            hydrogen: Some(0.64),
            quantum: Some(0.88),
            decoy: Some(12),
            noise: Some(4),
            preset: Some("Alpha Strike".into()),
            ..ShipView::default()
        }
    }

    fn with(change: impl FnOnce(&mut ShipView)) -> ShipView {
        let mut view = calm();
        change(&mut view);
        view
    }

    fn states() -> Vec<(&'static str, ShipView)> {
        vec![
            ("calm", calm()),
            (
                "low",
                with(|v| {
                    v.shields = Some(Shields {
                        level: 0.7,
                        faces: vec![1.0, 0.2, 0.9, 0.9],
                    });
                    v.hull = Some(0.4);
                    v.hydrogen = Some(0.16);
                    v.quantum = Some(0.18);
                    v.decoy = Some(2);
                    v.noise = Some(1);
                }),
            ),
            (
                "critical",
                with(|v| {
                    v.hull = Some(0.18);
                    v.hydrogen = Some(0.07);
                    v.quantum = Some(0.88);
                    v.decoy = Some(0);
                }),
            ),
            (
                "absent",
                ShipView {
                    present: true,
                    ..ShipView::default()
                },
            ),
            (
                "recharging",
                with(|v| {
                    v.shields = Some(Shields {
                        level: 0.41,
                        faces: vec![0.5, 0.3, 0.42, 0.44],
                    });
                    v.recharging = true;
                }),
            ),
            (
                "down",
                with(|v| {
                    v.shields = Some(Shields {
                        level: 0.0,
                        faces: vec![0.0; 4],
                    });
                }),
            ),
            (
                "faces-1",
                with(|v| {
                    v.shields = Some(Shields {
                        level: 0.7,
                        faces: vec![0.7],
                    });
                }),
            ),
            (
                "faces-2",
                with(|v| {
                    v.shields = Some(Shields {
                        level: 0.75,
                        faces: vec![0.9, 0.6],
                    });
                }),
            ),
            (
                "long-name",
                with(|v| {
                    v.name = Some(Name {
                        maker: "RSI".into(),
                        model: "CONSTELLATION".into(),
                        variant: "ANDROMEDA".into(),
                    });
                }),
            ),
            ("no-ship", ShipView::default()),
        ]
    }

    fn frame(shields: f32, hull: f32) -> TelemetryStreamResponse {
        TelemetryStreamResponse {
            vehicle: Some(VehicleFrame {
                state: Some(VehicleState {
                    shields: Some(VehicleShields {
                        level: shields,
                        faces: vec![shields; 4],
                    }),
                    health: Some(hull),
                    ..VehicleState::default()
                }),
            }),
            ..TelemetryStreamResponse::default()
        }
    }

    /// A minute in which the shields dipped and recovered and the hull fell 18 points.
    fn minute() -> Watch {
        let mut watch = Watch::default();
        let start = Instant::now();
        for second in 0..60u64 {
            let shields = match second {
                0..10 => 1.0,
                10..25 => 0.8,
                25..35 => 0.6,
                _ => 0.85,
            };
            let hull = match second {
                0..30 => 0.90,
                30..40 => 0.80,
                _ => 0.72,
            };
            watch.observe(
                Some(&frame(shields, hull)),
                start + Duration::from_secs(second),
                second,
            );
        }
        watch
    }

    #[test]
    fn every_tab_style_and_state_paints_its_own_digest() {
        let watch = minute();
        for look in looks() {
            let digests: Vec<(&str, String)> = states()
                .into_iter()
                .map(|(name, view)| (name, paint(look, &view, &watch, 0, false).digest))
                .collect();
            let of = |name: &str| {
                digests
                    .iter()
                    .find(|(state, _)| *state == name)
                    .map(|(_, digest)| digest.clone())
                    .expect("a state")
            };
            let mut must_differ = vec!["calm", "low", "critical", "absent", "no-ship", "long-name"];
            if matches!(look.0, Tab::All | Tab::Def) {
                must_differ.extend(["recharging", "down"]);
            }
            if look.0 == Tab::Def || look == (Tab::All, 1) || look == (Tab::All, 4) {
                must_differ.extend(["faces-1", "faces-2"]);
            }
            for (i, a) in must_differ.iter().enumerate() {
                for b in &must_differ[i + 1..] {
                    assert_ne!(of(a), of(b), "{look:?}: {a} and {b} look the same");
                }
            }
        }
    }

    #[test]
    fn stale_replaces_the_tabs() {
        let named = calm();
        let unnamed = ShipView {
            name: None,
            ..calm()
        };
        let watch = Watch::default();
        let document_of = |view: &ShipView, stale| {
            let page = Page {
                tab: Tab::Fuel,
                style: 0,
                view,
                watch: &watch,
                stale,
                motion: Motion::default(),
                logo: LogoColour::Tint,
            };
            let look = Look::from_settings(&json!({}));
            segment(&look, true, false, |svg, ink| page.draw(svg, ink))
                .as_str()
                .to_owned()
        };
        let document = |stale| document_of(&named, stale);
        let stale = document(true);
        assert!(stale.contains(">STALE<"));
        if maker::logo("DRAK").is_some() {
            assert_eq!(header_words(&stale), ["CUTLASS BLACK"]);
            assert!(header_logo(&stale).is_some());
        } else {
            assert_eq!(header_words(&stale), ["DRAK", "CUTLASS BLACK"]);
            assert!(header_logo(&stale).is_none());
        }
        assert_eq!(header_words(&document_of(&unnamed, true)), ["LAST VALUES"]);
        assert!(header_logo(&document_of(&unnamed, true)).is_none());
        assert!(!stale.contains(">ARMS<"));
        assert!(stale.contains(r#"opacity="0.5""#));
        let live = document(false);
        assert!(live.contains(">ARMS<") && !live.contains("LAST VALUES"));
        let look = (Tab::Def, 0);
        let critical = with(|v| v.hull = Some(0.1));
        assert_eq!(
            paint(look, &critical, &watch, 0, true).digest,
            paint(look, &critical, &watch, 3, true).digest,
            "a stale picture holds still"
        );
    }

    fn drawn(look: (Tab, u8), view: &ShipView, stale: bool) -> String {
        drawn_in(&json!({}), look, view, stale)
    }

    fn drawn_in(settings: &Json, look: (Tab, u8), view: &ShipView, stale: bool) -> String {
        let watch = Watch::default();
        let ink_look = Look::from_settings(settings);
        let page = Page {
            tab: look.0,
            style: look.1,
            view,
            watch: &watch,
            stale,
            motion: Motion::default(),
            logo: LogoColour::Tint,
        };
        segment(&ink_look, true, false, |svg, ink| page.draw(svg, ink))
            .as_str()
            .to_owned()
    }

    fn attribute(element: &str, name: &str) -> Option<f32> {
        element
            .split(&format!(" {name}=\""))
            .nth(1)?
            .split('"')
            .next()?
            .parse()
            .ok()
    }

    fn header_words(document: &str) -> Vec<String> {
        document
            .split("<text ")
            .skip(1)
            .filter(|element| {
                let open = element.split('>').next().unwrap_or_default();
                attribute(open, "y") == Some(HEAD) && open.contains(r#"text-anchor="start""#)
            })
            .filter_map(|element| {
                let (_, rest) = element.split_once('>')?;
                let (text, _) = rest.split_once("</text>")?;
                (text != "STALE").then(|| text.to_owned())
            })
            .collect()
    }

    fn header_logo(document: &str) -> Option<(f32, f32, f32, f32)> {
        document.split("<svg x=\"").skip(1).find_map(|element| {
            let open = format!(" x=\"{}", element.split('>').next()?);
            let frame = (
                attribute(&open, "x")?,
                attribute(&open, "y")?,
                attribute(&open, "width")?,
                attribute(&open, "height")?,
            );
            (frame.1 >= TAB_TOP && frame.1 + frame.3 <= HEAD + 0.01).then_some(frame)
        })
    }

    fn named(maker: &str, model: &str, variant: &str) -> ShipView {
        with(|v| {
            v.name = Some(Name {
                maker: maker.into(),
                model: model.into(),
                variant: variant.into(),
            });
        })
    }

    fn rounded(a: f32, b: f32) -> bool {
        (a - b).abs() <= 0.06
    }

    fn cap() -> f32 {
        let face = super::super::navigation::word_face(crate::render::font::Face::Condensed);
        SMALL * face.cap_height()
    }

    #[test]
    fn the_header_names_the_ship_only_where_the_body_does_not() {
        let has_logo = maker::logo("DRAK").is_some();
        for look in looks() {
            let document = drawn(look, &calm(), false);
            let body_names = matches!(look, (Tab::All, 1 | 2 | 3 | 5));
            if body_names {
                assert!(header_words(&document).is_empty(), "{look:?}");
                assert!(header_logo(&document).is_none(), "{look:?}");
            } else if has_logo {
                assert_eq!(header_words(&document), ["CUTLASS BLACK"], "{look:?}");
                assert!(header_logo(&document).is_some(), "{look:?}");
            } else {
                let words = header_words(&document);
                assert_eq!(words.first().map(String::as_str), Some("DRAK"), "{look:?}");
                assert!(
                    matches!(
                        words.get(1).map(String::as_str),
                        Some("CUTLASS BLACK" | "BLACK")
                    ),
                    "{look:?}: {words:?}"
                );
                assert!(header_logo(&document).is_none(), "{look:?}");
            }
            assert!(document.contains(">ARMS<"), "{look:?} keeps its tabs");
        }
    }

    #[test]
    fn stale_names_the_ship_on_every_look() {
        let has_logo = maker::logo("DRAK").is_some();
        for look in looks() {
            let document = drawn(look, &calm(), true);
            if has_logo {
                assert_eq!(header_words(&document), ["CUTLASS BLACK"], "{look:?}");
                assert!(header_logo(&document).is_some(), "{look:?}");
            } else {
                let words = header_words(&document);
                assert_eq!(words.first().map(String::as_str), Some("DRAK"), "{look:?}");
                assert!(
                    matches!(
                        words.get(1).map(String::as_str),
                        Some("CUTLASS BLACK" | "BLACK")
                    ),
                    "{look:?}: {words:?}"
                );
                assert!(header_logo(&document).is_none(), "{look:?}");
            }
        }
    }

    #[test]
    fn the_header_logo_stands_cap_high_on_the_baseline() {
        if maker::logo("DRAK").is_none() {
            return;
        }
        let (x, y, _, h) = header_logo(&drawn((Tab::Def, 0), &calm(), false)).expect("a logo");
        assert!(rounded(x, LEFT), "{x}");
        assert!(rounded(h, cap()), "{h} against {}", cap());
        assert!(rounded(y + h, HEAD), "{y} + {h}");
    }

    #[test]
    fn a_long_name_falls_back_to_the_variant_then_the_model() {
        let look = (Tab::Def, 0);
        let has_logo = maker::logo("RSI").is_some();
        let long = named("RSI", "CONSTELLATION", "ANDROMEDA");
        let bare = named("RSI", "CONSTELLATION", "");
        if has_logo {
            assert_eq!(header_words(&drawn(look, &long, false)), ["ANDROMEDA"]);
            assert_eq!(header_words(&drawn(look, &bare, false)), ["CONSTELLATION"]);
        } else {
            assert_eq!(
                header_words(&drawn(look, &long, false)),
                ["RSI", "ANDROMEDA"]
            );
            assert_eq!(
                header_words(&drawn(look, &bare, false)),
                ["RSI", "CONSTELLATION"]
            );
        }
    }

    #[test]
    fn a_maker_without_a_logo_keeps_its_code() {
        let look = (Tab::Def, 0);
        let vanduul = drawn(look, &named("VANDUUL", "SCYTHE", ""), false);
        assert_eq!(header_words(&vanduul), ["VNCL", "SCYTHE"]);
        assert!(header_logo(&vanduul).is_none());
        let drake = drawn(look, &calm(), false);
        assert_eq!(
            header_words(&drake).contains(&"DRAK".to_owned()),
            maker::logo("DRAK").is_none()
        );
    }

    #[test]
    fn a_wide_header_logo_is_capped() {
        let cap = cap();
        let (x, y, w, h) = logo_box(6.0, LEFT, cap);
        assert!(near(x, LEFT) && near(w, 24.0), "{x} {w}");
        assert!(near(h, 4.0), "{h}");
        assert!(near(y + h / 2.0, HEAD - cap / 2.0), "{y} {h}");
        let Some(rsi) = maker::logo("RSI") else {
            return;
        };
        let (_, y, w, h) = logo_box(rsi.aspect(), LEFT, cap);
        assert!(
            w <= 24.0 && near(h, cap) && near(y + h, HEAD),
            "{y} {w} {h}"
        );
        let (_, _, w, _) = header_logo(&drawn((Tab::Def, 0), &named("RSI", "AURORA", "MR"), false))
            .expect("a logo");
        assert!(rounded(w, cap * rsi.aspect()), "{w}");
    }

    #[test]
    fn the_logo_colour_setting_reaches_the_header() {
        if maker::logo("DRAK").is_none() {
            return;
        }
        let watch = Watch::default();
        let view = calm();
        let document = |logo: &str| {
            let mut key = dial_key(Tab::Def, 0);
            key.settings[keys::LOGO] = json!(logo);
            picture(
                &key,
                &ctx(0, false),
                ShipDial::default(),
                &view,
                &watch,
                Marks::default(),
            )
            .as_str()
            .to_owned()
        };
        let ink = Ink::new(&Look::from_settings(&json!({})), true);
        let brand_wrapper = format!(
            r#"preserveAspectRatio="xMidYMid meet" fill="{}">"#,
            ink.value
        );
        let tint = document("");
        assert!(tint.contains(&format!(r#"<g color="{}">"#, ink.accent)));
        assert!(!tint.contains(&brand_wrapper));
        let brand = document("brand");
        assert!(brand.contains(&brand_wrapper));
        assert!(!brand.contains("<g color="));
        assert!(header_logo(&brand).is_some());
    }

    /// Every `<text>` as (content, x, baseline, fill).
    fn texts(document: &str) -> Vec<(String, f32, f32, String)> {
        document
            .split("<text ")
            .skip(1)
            .filter_map(|element| {
                let (open, rest) = element.split_once('>')?;
                let (text, _) = rest.split_once("</text>")?;
                let fill = open.split(" fill=\"").nth(1)?.split('"').next()?;
                Some((
                    text.to_owned(),
                    attribute(&format!(" {open}"), "x")?,
                    attribute(&format!(" {open}"), "y")?,
                    fill.to_owned(),
                ))
            })
            .collect()
    }

    fn on_line(document: &str, baseline: f32) -> Vec<(String, f32, String)> {
        texts(document)
            .into_iter()
            .filter(|(_, _, y, _)| rounded(*y, baseline))
            .map(|(text, x, _, fill)| (text, x, fill))
            .collect()
    }

    fn logo_at(document: &str, (x, y, w, h): (f32, f32, f32, f32)) -> bool {
        document.contains(&format!(
            r#"<svg x="{}" y="{}" width="{}" height="{}" "#,
            n(x),
            n(y),
            n(w),
            n(h)
        ))
    }

    fn glyph_at(cx: f32, cy: f32, size: f32) -> String {
        let ink = Ink::new(&Look::from_settings(&json!({})), true);
        let mut svg = Svg::new();
        glyph(&mut svg, cx, cy, size, ink.faded(ink.accent, 0.75));
        let document = svg.finish().as_str().to_owned();
        let start = document.find("<polygon").expect("a glyph");
        let end = start + document[start..].find("/>").expect("closed") + 2;
        document[start..end].to_owned()
    }

    fn ink() -> Ink {
        Ink::new(&Look::from_settings(&json!({})), true)
    }

    #[test]
    fn the_plate_shows_maker_model_and_variant() {
        let ink = ink();
        let document = drawn((Tab::All, 5), &calm(), false);
        if maker::logo("DRAK").is_some() {
            assert!(logo_at(&document, (LEFT, 20.0, 54.0, 54.0)));
            assert!(!document.contains("<polygon"));
        } else {
            assert!(document.contains("<polygon"));
        }
        let maker = on_line(&document, 34.0);
        let word: String = maker.iter().map(|(text, _, _)| text.as_str()).collect();
        assert_eq!(word, "DRAKE");
        assert!(maker
            .iter()
            .all(|(_, x, fill)| *x >= 74.0 && *fill == ink.label.to_string()));
        assert_eq!(
            on_line(&document, 58.0),
            [("CUTLASS".to_owned(), 74.0, ink.value.to_string())]
        );
        assert_eq!(
            on_line(&document, 74.0),
            [("BLACK".to_owned(), 74.0, ink.accent.to_string())]
        );
        let ticker: Vec<String> = on_line(&document, 90.0)
            .into_iter()
            .map(|(text, _, _)| text)
            .collect();
        assert_eq!(ticker, ["SHD", "85", "HULL", "72", "H2", "64", "QT", "88"]);
        let down = with(|v| {
            v.shields = Some(Shields {
                level: 0.0,
                faces: vec![0.0; 4],
            });
        });
        let down = drawn((Tab::All, 5), &down, false);
        assert!(on_line(&down, 90.0).iter().any(|(text, _, _)| text == "DN"));
    }

    #[test]
    fn a_full_hull_number_clears_its_word_in_vt323() {
        let settings = json!({ "value_font": "vt323" });
        let ink = Ink::new(&Look::from_settings(&settings), true);
        let full = with(|v| v.hull = Some(1.0));
        let document = drawn_in(&settings, (Tab::All, 5), &full, false);
        let starts: Vec<f32> = document
            .split("<text ")
            .skip(1)
            .filter(|element| attribute(&format!(" {element}"), "y") == Some(90.0))
            .filter_map(|element| attribute(element.split("<tspan").nth(1)?, "x"))
            .collect();
        let column = LEFT + 46.0;
        let word_end = column + word_width(ink.font, "HULL", 10.0);
        let number = *starts.get(3).expect("the HULL number");
        assert!(number >= word_end + 1.0, "{number} against {word_end}");
    }

    #[test]
    fn the_ring_holds_the_logo() {
        let ink = ink();
        let document = drawn((Tab::All, 1), &calm(), false);
        if maker::logo("DRAK").is_some() {
            assert!(logo_at(&document, (25.0, 43.0, 34.0, 34.0)));
            assert!(!document.contains("<polygon"));
        } else {
            assert!(document.contains("<polygon"));
        }
        assert_eq!(
            on_line(&document, 40.0),
            [("CUTLASS".to_owned(), 86.0, ink.value.to_string())]
        );
        assert_eq!(
            on_line(&document, 52.0),
            [("BLACK".to_owned(), 86.0, ink.label.to_string())]
        );
        for (baseline, word) in [(68.0, "HULL"), (81.0, "H2"), (94.0, "QT")] {
            let line = on_line(&document, baseline);
            assert_eq!(
                line.first().map(|(text, x, _)| (text.as_str(), *x)),
                Some((word, 86.0))
            );
            assert!(rounded(line.last().map_or(0.0, |(_, x, _)| *x), RIGHT));
        }
        let cross = drawn((Tab::Def, 1), &calm(), false);
        if maker::logo("DRAK").is_some() {
            assert!(logo_at(&cross, (39.0, 51.0, 18.0, 18.0)));
        } else {
            assert!(cross.contains("<polygon"));
        }
    }

    #[test]
    fn without_a_logo_the_plate_ring_and_cross_draw_the_ship_glyph() {
        let vanduul = named("VANDUUL", "SCYTHE", "");
        for (look, glyph) in [
            ((Tab::All, 5), glyph_at(LEFT + 27.0, 47.0, 54.0)),
            ((Tab::All, 1), glyph_at(42.0, 60.0, 34.0)),
            ((Tab::Def, 1), glyph_at(48.0, 60.0, 18.0)),
        ] {
            let document = drawn(look, &vanduul, false);
            assert!(!document.contains("<svg x=\""), "{look:?}");
            assert!(document.contains(&glyph), "{look:?}");
        }
    }

    #[test]
    fn without_a_name_the_plate_and_ring_read_dashes() {
        let absent = Theme::current().get(Role::Absent).to_string();
        let nameless = with(|v| v.name = None);
        let plate = drawn((Tab::All, 5), &nameless, false);
        assert_eq!(
            on_line(&plate, 58.0),
            [("--".to_owned(), 74.0, absent.clone())]
        );
        assert!(on_line(&plate, 34.0).is_empty() && on_line(&plate, 74.0).is_empty());
        assert!(plate.contains(&glyph_at(LEFT + 27.0, 47.0, 54.0)));
        let ring = drawn((Tab::All, 1), &nameless, false);
        assert_eq!(on_line(&ring, 40.0), [("--".to_owned(), 86.0, absent)]);
        assert!(on_line(&ring, 52.0).is_empty());
        assert!(ring.contains(&glyph_at(42.0, 60.0, 34.0)));
    }

    #[test]
    fn steady_states_never_animate() {
        let watch = minute();
        let states = states();
        for look in looks() {
            for (name, view) in &states {
                if matches!(*name, "critical" | "recharging" | "down") {
                    continue;
                }
                let first = paint(look, view, &watch, 0, false).digest;
                for tick in 1..32 {
                    assert_eq!(
                        first,
                        paint(look, view, &watch, tick, false).digest,
                        "{look:?} {name} moved at tick {tick}"
                    );
                }
            }
        }
        let moving = |look, view: &ShipView| {
            (0..32)
                .map(|tick| paint(look, view, &watch, tick, false).digest)
                .collect::<std::collections::HashSet<_>>()
                .len()
                > 1
        };
        let critical = with(|v| v.hull = Some(0.1));
        assert!(moving((Tab::Def, 0), &critical));
        assert!(moving((Tab::Def, 2), &with(|v| v.recharging = true)));
        assert!(moving((Tab::Arms, 0), &with(|v| v.decoy = Some(0))));
    }

    #[test]
    fn the_trend_line_names_the_hull_or_else_the_shields() {
        let watch = minute();
        assert_eq!(
            trend_line(watch.trend()).map(|(text, _)| text),
            Some("HULL -18 IN 60 S".to_owned())
        );
        let shields_only: std::collections::VecDeque<_> = (0..20)
            .map(|i| (Some(if i < 10 { 0.5 } else { 0.62 }), Some(0.7)))
            .collect();
        assert_eq!(
            trend_line(&shields_only).map(|(text, _)| text),
            Some("SHD +12 IN 20 S".to_owned())
        );
        let short: std::collections::VecDeque<_> = (0..9).map(|_| (Some(0.5), Some(0.5))).collect();
        assert_eq!(trend_line(&short), None);
    }

    fn png_of(update: &KeyUpdate) -> Vec<u8> {
        use base64::Engine as _;
        let uri = match &update.commands[..] {
            [sd_protocol::Outbound::SetFeedback { payload, .. }] => payload[super::super::ITEM]
                .as_str()
                .expect("a data uri")
                .to_owned(),
            other => panic!("expected one setFeedback, got {other:?}"),
        };
        let (_, data) = uri.split_once(',').expect("base64 after the comma");
        base64::engine::general_purpose::STANDARD
            .decode(data)
            .expect("base64")
    }

    fn compare_golden(name: &str, rendered: &[u8]) -> Result<(), String> {
        let dir = std::path::PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("tests/golden");
        let path = dir.join(format!("{name}.png"));
        let bless = std::env::var_os("UPDATE_GOLDENS").is_some();
        if bless || !path.exists() {
            std::fs::create_dir_all(&dir).expect("the golden directory is writable");
            std::fs::write(&path, rendered).expect("the golden is writable");
            return if bless {
                Ok(())
            } else {
                Err(format!(
                    "`{name}` had no golden; one has been written to {}, review it and commit it",
                    path.display()
                ))
            };
        }
        let expected = std::fs::read(&path).expect("the golden is readable");
        if rendered == expected {
            Ok(())
        } else {
            Err(format!(
                "`{name}` differs from {}: {} bytes rendered against {} stored. Rerun with UPDATE_GOLDENS=1 if the change was intended.",
                path.display(),
                rendered.len(),
                expected.len()
            ))
        }
    }

    #[test]
    fn every_look_matches_its_golden() {
        let watch = minute();
        let view = calm();
        let mut failures = Vec::new();
        let mut check = |name: String, update: KeyUpdate| {
            if let Err(problem) = compare_golden(&name, &png_of(&update)) {
                failures.push(problem);
            }
        };
        for (tab, style) in looks() {
            if tab == Tab::All && style == 5 {
                continue;
            }
            let name = format!(
                "ship_dial_{}_{}",
                tab.word().to_lowercase(),
                char::from(b'a' + style)
            );
            check(name, paint((tab, style), &view, &watch, 0, false));
        }
        for (name, settings) in [
            ("ship_dial_all_f", json!({})),
            ("ship_dial_all_f_brand", json!({ "ssd_logo": "brand" })),
        ] {
            let key = KeyInstance::new(crate::keys::ENCODER_SHIP, "DEVICE0", settings);
            let style = ShipDialStyle::from_settings(&key.settings);
            assert_eq!(style_of(&style, ShipDial::default(), Tab::All), 5);
            let update = render(
                "k",
                &key,
                &ctx(0, false),
                ShipDial::default(),
                &view,
                &watch,
                |_| false,
            )
            .expect("renders");
            check(name.to_owned(), update);
        }
        assert!(failures.is_empty(), "{}", failures.join("\n"));
    }

    #[test]
    #[ignore = "writes a PNG of every look; run with SHIP_DUMP=<dir>"]
    fn dump_every_look() {
        use base64::Engine as _;
        let Ok(dir) = std::env::var("SHIP_DUMP") else {
            return;
        };
        let dir = std::path::PathBuf::from(dir);
        std::fs::create_dir_all(&dir).expect("dump dir");
        let watch = minute();
        let mut states = states();
        states.push(("stale", calm()));
        for (tab, style) in looks() {
            for (name, view) in &states {
                for (tick, phase) in [(0, "on"), (2, "off")] {
                    if phase == "off" && *name != "critical" && *name != "down" {
                        continue;
                    }
                    let update = paint((tab, style), view, &watch, tick, *name == "stale");
                    let uri = match &update.commands[..] {
                        [sd_protocol::Outbound::SetFeedback { payload, .. }] => payload
                            [super::super::ITEM]
                            .as_str()
                            .expect("a data uri")
                            .to_owned(),
                        other => panic!("expected one setFeedback, got {other:?}"),
                    };
                    let (_, data) = uri.split_once(',').expect("base64 after the comma");
                    let png = base64::engine::general_purpose::STANDARD
                        .decode(data)
                        .expect("base64");
                    let suffix = if phase == "off" { "-blink" } else { "" };
                    let file = format!(
                        "{}-{}-{name}{suffix}.png",
                        tab.word().to_lowercase(),
                        char::from(b'a' + style)
                    );
                    std::fs::write(dir.join(file), png).expect("write png");
                }
            }
        }
    }
}
