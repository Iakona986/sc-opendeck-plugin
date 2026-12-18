//! The Pilot dial: the pilot's name and CrimeStat (PILOT), the law where they are (LAW), and their
//! crew role and locomotion (SEAT).

use serde_json::Value as Json;

use crate::keys::encoder::{Effect, Gesture, Ignored};
use crate::keys::pilot::{self, level_color, level_word, PilotView, FLIP_TICKS, MAX_LEVEL};
use crate::keys::KeyInstance;
use crate::outbound::KeyUpdate;
use crate::render::fit::Slot;
use crate::render::svg::{n, Anchor, Svg};
use crate::style::{self, Rgb};
use crate::tick::RenderContext;

use super::navigation::{
    absent, big, centred, fitted, label, look_of, pill, word_width, HEADER, LEFT, RIGHT, SMALL,
    TAB_H, TAB_TEXT, TAB_TOP, TITLE,
};
use super::paint::Ink;
use super::{publish, segment, side_bars, BarMotion, Marks};

pub mod keys {
    pub const START: &str = "pld_start";
    pub const STYLE: &str = "pld_style";
    pub const AUTO: &str = "pld_auto";
    pub const SEAT: &str = "pld_seat";
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub enum Tab {
    #[default]
    Pilot,
    Law,
    Seat,
}

impl Tab {
    /// The tab a push moves to, skipping SEAT when it is off.
    fn next(self, seat: bool) -> Self {
        match self {
            Tab::Pilot => Tab::Law,
            Tab::Law if seat => Tab::Seat,
            Tab::Law | Tab::Seat => Tab::Pilot,
        }
    }

    fn word(self) -> &'static str {
        match self {
            Tab::Pilot => "PILOT",
            Tab::Law => "LAW",
            Tab::Seat => "SEAT",
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct PilotDialStyle {
    pub start: Tab,
    /// PILOT opens as the ladder rather than the name and emblem.
    pub ladder: bool,
    /// A CrimeStat change brings up PILOT for a few seconds.
    pub auto: bool,
    /// The SEAT tab is in the strip.
    pub seat: bool,
}

impl PilotDialStyle {
    #[must_use]
    pub fn from_settings(settings: &Json) -> Self {
        let seat = style::flag(settings, keys::SEAT, true);
        Self {
            start: match style::text(settings, keys::START) {
                Some("law") => Tab::Law,
                Some("seat") if seat => Tab::Seat,
                _ => Tab::Pilot,
            },
            ladder: style::text(settings, keys::STYLE) == Some("ladder"),
            auto: style::flag(settings, keys::AUTO, true),
            seat,
        }
    }

    fn shows(self, tab: Tab) -> bool {
        tab != Tab::Seat || self.seat
    }
}

/// One dial's own state.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub struct PilotDial {
    /// `None` until a gesture picks a tab other than the start: the dial shows its start tab.
    tab: Option<Tab>,
    /// PILOT shows the other of its two styles.
    turned: bool,
    /// The pass of the last gesture, so a later CrimeStat change can take over the dial.
    touched: u64,
}

/// What a gesture needs to know about the pilot: the pass and when the CrimeStat last moved.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Sense {
    pub tick: u64,
    pub changed_at: Option<u64>,
}

fn flipped(style: PilotDialStyle, dial: PilotDial, changed_at: Option<u64>, tick: u64) -> bool {
    style.auto
        && changed_at.is_some_and(|at| at > dial.touched && tick.saturating_sub(at) < FLIP_TICKS)
}

#[must_use]
pub fn tab(style: PilotDialStyle, dial: PilotDial, changed_at: Option<u64>, tick: u64) -> Tab {
    if flipped(style, dial, changed_at, tick) {
        return Tab::Pilot;
    }
    dial.tab
        .filter(|tab| style.shows(*tab))
        .unwrap_or(style.start)
}

pub fn apply(
    dial: &mut PilotDial,
    gesture: Gesture,
    settings: &Json,
    sense: Sense,
    tap: Option<[u32; 2]>,
) -> Effect {
    let style = PilotDialStyle::from_settings(settings);
    let shown = tab(style, *dial, sense.changed_at, sense.tick);
    let before = *dial;
    let pick = |dial: &mut PilotDial, wanted: Tab| {
        dial.tab = (wanted != style.start).then_some(wanted);
    };
    match gesture {
        Gesture::Rotate(ticks) if shown == Tab::Pilot && ticks % 2 != 0 => {
            pick(dial, shown);
            dial.turned = !dial.turned;
        }
        Gesture::Rotate(_) | Gesture::Press => {}
        Gesture::Release => pick(dial, shown.next(style.seat)),
        Gesture::Hold | Gesture::LongTouch => {
            dial.tab = None;
            dial.turned = false;
        }
        Gesture::Tap => match tap {
            #[allow(clippy::cast_precision_loss)] // a point on a 200x100 segment
            Some([x, y]) if (y as f32) <= TAB_TOP + TAB_H + 4.0 => {
                for (which, left, right) in tabs(style.seat).into_iter().flatten() {
                    if (left - 3.0..=right + 3.0).contains(&(x as f32)) {
                        pick(dial, which);
                    }
                }
            }
            Some(_) => {}
            None => pick(dial, shown.next(style.seat)),
        },
    }
    let moved = (dial.tab, dial.turned) != (before.tab, before.turned);
    dial.touched = sense.tick;
    if moved {
        Effect::Moved
    } else {
        Effect::Ignored(Ignored::NoMovement)
    }
}

/// Each tab and its width, left to right.
const TABS: [(Tab, f32); 3] = [(Tab::Pilot, 42.0), (Tab::Law, 30.0), (Tab::Seat, 36.0)];
const TAB_GAP: f32 = 3.0;

/// Each shown tab and its left and right edges, packed against the right of the strip.
fn tabs(seat: bool) -> [Option<(Tab, f32, f32)>; 3] {
    let mut right = RIGHT;
    let mut placed = [None; 3];
    for (index, (tab, width)) in TABS.iter().enumerate().rev() {
        if *tab == Tab::Seat && !seat {
            continue;
        }
        placed[index] = Some((*tab, right - width, right));
        right -= width + TAB_GAP;
    }
    placed
}

fn draw_tabs(svg: &mut Svg, ink: &Ink, shown: Tab, seat: bool) {
    for (which, left, right) in tabs(seat).into_iter().flatten() {
        pill(
            svg,
            ink,
            left,
            right,
            TAB_TOP,
            TAB_H,
            TAB_TEXT,
            which.word(),
            which == shown,
            ink.accent,
        );
    }
}

#[must_use]
pub fn render(
    context: &str,
    key: &KeyInstance,
    ctx: &RenderContext<'_>,
    dial: PilotDial,
    view: &PilotView,
    already_showing: impl FnOnce(&str) -> bool,
) -> Option<KeyUpdate> {
    let look = look_of(&key.settings);
    let style = PilotDialStyle::from_settings(&key.settings);
    let shown = tab(style, dial, view.changed_at, ctx.tick);
    let ladder = style.ladder != dial.turned;
    let live = ctx.frame.is_some();
    let marks = Marks::of(ctx);
    let stale = marks.veiled();
    let digest = format!(
        "pilotdial{shown:?}\u{1f}{ladder}\u{1f}{:?}\u{1f}{:?}\u{1f}{}\u{1f}{}\u{1f}{:?}\u{1f}{:?}\u{1f}{:?}\u{1f}{:?}\u{1f}{}\u{1f}{}",
        view.level,
        view.name,
        view.jurisdiction.as_deref().unwrap_or_default(),
        view.armistice,
        view.locomotion,
        view.role,
        view.seat,
        style,
        marks.digest(),
        look.digest(),
    );
    if already_showing(&digest) {
        return None;
    }
    let document = segment(&look, live, stale, |svg, ink| {
        label(
            svg,
            ink,
            LEFT,
            HEADER,
            TITLE,
            ink.label,
            Anchor::Start,
            shown.word(),
        );
        match (view.level, shown) {
            (None, Tab::Pilot | Tab::Seat) => no_data(svg, ink),
            (None, Tab::Law) => law(svg, ink, None, view),
            (Some(level), Tab::Pilot) if ladder => ladder_page(svg, ink, level),
            (Some(level), Tab::Pilot) => pilot_page(svg, ink, level, view),
            (Some(level), Tab::Law) => law(svg, ink, Some(level), view),
            (Some(_), Tab::Seat) => seat_page(svg, ink, view),
        }
        draw_tabs(svg, ink, shown, style.seat);
    });
    publish(context, key, digest, &document, marks)
}

fn edge(svg: &mut Svg, color: Rgb) {
    side_bars(svg, color, BarMotion::Solid(1.0));
}

fn no_data(svg: &mut Svg, ink: &Ink) {
    absent(svg, ink, "NO PILOT DATA");
}

fn pilot_page(svg: &mut Svg, ink: &Ink, level: u32, view: &PilotView) {
    let color = level_color(level);
    if level >= 3 {
        edge(svg, color);
    }
    let name = view
        .name
        .as_deref()
        .map_or_else(|| "--".to_owned(), pilot::short_name);
    big(
        svg,
        ink,
        LEFT,
        54.0,
        Slot::new(118.0, 28.0, 12.0),
        ink.value,
        Anchor::Start,
        &name,
    );
    label(
        svg,
        ink,
        LEFT,
        72.0,
        SMALL,
        ink.faded(ink.label, 0.8),
        Anchor::Start,
        "CRIMESTAT",
    );
    let word = if level == 0 {
        level_word(level).to_owned()
    } else {
        format!("{} / {level}", level_word(level))
    };
    fitted(
        svg,
        ink,
        LEFT,
        93.0,
        Slot::new(118.0, 19.0, 10.0),
        color,
        Anchor::Start,
        &word,
    );
    pilot::seal(svg, 164.0, 62.0, 54.0, Some(level), ink.label, ink.font);
}

fn ladder_page(svg: &mut Svg, ink: &Ink, level: u32) {
    let color = level_color(level);
    if level >= 3 {
        edge(svg, color);
    }
    label(
        svg,
        ink,
        LEFT,
        44.0,
        SMALL,
        ink.faded(ink.label, 0.8),
        Anchor::Start,
        "CRIMESTAT",
    );
    big(
        svg,
        ink,
        RIGHT,
        48.0,
        Slot::new(40.0, 24.0, 12.0),
        color,
        Anchor::End,
        &level.to_string(),
    );
    let cells = MAX_LEVEL + 1;
    let gap = 4.0;
    #[allow(clippy::cast_precision_loss)] // six cells
    let width = (RIGHT - LEFT - gap * (cells - 1) as f32) / cells as f32;
    for cell in 0..cells {
        #[allow(clippy::cast_precision_loss)] // six cells
        let x = LEFT + cell as f32 * (width + gap);
        let tone = level_color(cell);
        if cell <= level {
            svg.rect(x, 56.0, width, 22.0, 1.5, &tone.to_string(), 1.0);
        } else {
            svg.raw(&format!(
                r#"<rect x="{}" y="56.75" width="{}" height="20.5" rx="1.5" fill="none" stroke="{}" stroke-width="1.5"/>"#,
                n(x + 0.75),
                n(width - 1.5),
                ink.faded(tone, 0.45)
            ));
        }
        label(
            svg,
            ink,
            x + width / 2.0,
            95.0,
            SMALL,
            ink.faded(ink.label, 0.8),
            Anchor::Middle,
            &cell.to_string(),
        );
    }
}

fn law(svg: &mut Svg, ink: &Ink, level: Option<u32>, view: &PilotView) {
    label(
        svg,
        ink,
        LEFT,
        38.0,
        SMALL,
        ink.faded(ink.label, 0.8),
        Anchor::Start,
        "JURISDICTION",
    );
    match &view.jurisdiction {
        Some(name) => big(
            svg,
            ink,
            LEFT,
            62.0,
            Slot::new(RIGHT - LEFT, 22.0, 11.0),
            ink.value,
            Anchor::Start,
            name,
        ),
        None => big(
            svg,
            ink,
            LEFT,
            62.0,
            Slot::new(RIGHT - LEFT, 22.0, 11.0),
            ink.faded(ink.value, 0.5),
            Anchor::Start,
            "NONE",
        ),
    }
    if view.armistice {
        pilot::armistice(svg, LEFT - 2.0, 74.0, 22.0, ink.accent);
        label(
            svg,
            ink,
            LEFT + 24.0,
            centred(ink, 15.0, 85.0),
            15.0,
            ink.accent,
            Anchor::Start,
            "ARMISTICE",
        );
    }
    match level {
        Some(level) => pilot::chip(svg, RIGHT, 75.0, 20.0, level, ink.font),
        None => {
            let dim = ink.faded(ink.label, 0.5);
            let text = "CS --";
            let width = word_width(ink.font, text, 14.0);
            label(
                svg,
                ink,
                RIGHT - width / 2.0,
                centred(ink, 14.0, 85.0),
                14.0,
                dim,
                Anchor::Middle,
                text,
            );
        }
    }
}

fn seat_page(svg: &mut Svg, ink: &Ink, view: &PilotView) {
    label(
        svg,
        ink,
        LEFT,
        38.0,
        SMALL,
        ink.faded(ink.label, 0.8),
        Anchor::Start,
        "CREW ROLE",
    );
    let (role, color) = match view.role {
        Some(role) => (role.word(), ink.value),
        None => ("--", ink.faded(ink.value, 0.5)),
    };
    big(
        svg,
        ink,
        LEFT,
        62.0,
        Slot::new(RIGHT - LEFT, 22.0, 11.0),
        color,
        Anchor::Start,
        role,
    );
    label(
        svg,
        ink,
        LEFT,
        78.0,
        SMALL,
        ink.faded(ink.label, 0.8),
        Anchor::Start,
        "LOCOMOTION",
    );
    let (locomotion, color) = match view.locomotion {
        Some(locomotion) => (locomotion.word(), ink.value),
        None => ("--", ink.faded(ink.value, 0.5)),
    };
    fitted(
        svg,
        ink,
        LEFT,
        95.0,
        Slot::new(80.0, 15.0, 10.0),
        color,
        Anchor::Start,
        locomotion,
    );
    if let Some(seat) = &view.seat {
        fitted(
            svg,
            ink,
            RIGHT,
            95.0,
            Slot::new(RIGHT - LEFT - 88.0, SMALL, 8.0),
            ink.faded(ink.label, 0.8),
            Anchor::End,
            seat,
        );
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn pilot_crimestat_three_draws_red_side_bars() {
        let ink = Ink::new(&look_of(&json!({})), true);
        let mut svg = Svg::new();
        pilot_page(&mut svg, &ink, 3, &PilotView::default());
        let text = svg.finish().as_str().to_owned();
        assert!(text.contains(&format!(
            r#"<path d="M1.5 6V94M198.5 6V94" fill="none" stroke="{}" stroke-width="3"/>"#,
            level_color(3)
        )));
        assert!(text.contains(r#"<path d="M1.5 6V94M198.5 6V94""#));
    }

    fn act(dial: &mut PilotDial, gesture: Gesture, sense: Sense) -> Effect {
        apply(dial, gesture, &json!({}), sense, None)
    }

    #[test]
    fn a_push_swaps_the_tabs_a_turn_swaps_pilot_styles_and_a_long_push_resets() {
        let style = PilotDialStyle::from_settings(&json!({}));
        let sense = Sense {
            tick: 5,
            changed_at: None,
        };
        let mut dial = PilotDial::default();
        assert_eq!(act(&mut dial, Gesture::Rotate(1), sense), Effect::Moved);
        assert!(dial.turned);
        act(&mut dial, Gesture::Release, sense);
        assert_eq!(tab(style, dial, None, 5), Tab::Law);
        assert_eq!(
            act(&mut dial, Gesture::Rotate(1), sense),
            Effect::Ignored(Ignored::NoMovement)
        );
        act(&mut dial, Gesture::Hold, sense);
        assert_eq!(
            dial,
            PilotDial {
                touched: 5,
                ..PilotDial::default()
            }
        );
    }

    #[test]
    fn a_tap_on_law_picks_it() {
        let mut dial = PilotDial::default();
        let (_, left, right) = tabs(true)[1].expect("LAW is always shown");
        #[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)] // on the strip
        let x = ((left + right) / 2.0) as u32;
        apply(
            &mut dial,
            Gesture::Tap,
            &json!({}),
            Sense::default(),
            Some([x, 8]),
        );
        assert_eq!(
            tab(PilotDialStyle::from_settings(&json!({})), dial, None, 0),
            Tab::Law
        );
    }

    #[test]
    fn a_crimestat_change_brings_up_pilot_for_five_seconds_unless_switched_off() {
        let style = PilotDialStyle::from_settings(&json!({ "pld_start": "law" }));
        let dial = PilotDial::default();
        assert_eq!(tab(style, dial, Some(10), 20), Tab::Pilot);
        assert_eq!(tab(style, dial, Some(10), 10 + FLIP_TICKS), Tab::Law);
        let touched = PilotDial {
            touched: 12,
            ..dial
        };
        assert_eq!(tab(style, touched, Some(10), 20), Tab::Law);
        let off = PilotDialStyle::from_settings(&json!({ "pld_start": "law", "pld_auto": false }));
        assert_eq!(tab(off, dial, Some(10), 20), Tab::Law);
    }

    fn pushed(settings: &serde_json::Value, pushes: usize) -> Tab {
        let style = PilotDialStyle::from_settings(settings);
        let mut dial = PilotDial::default();
        for _ in 0..pushes {
            apply(
                &mut dial,
                Gesture::Release,
                settings,
                Sense::default(),
                None,
            );
        }
        tab(style, dial, None, 0)
    }

    #[test]
    fn a_push_cycles_pilot_law_seat_and_skips_seat_when_it_is_off() {
        let on = json!({});
        assert_eq!(pushed(&on, 1), Tab::Law);
        assert_eq!(pushed(&on, 2), Tab::Seat);
        assert_eq!(pushed(&on, 3), Tab::Pilot);
        let off = json!({ "pld_seat": false });
        assert_eq!(pushed(&off, 1), Tab::Law);
        assert_eq!(pushed(&off, 2), Tab::Pilot);
        let mut dial = PilotDial::default();
        apply(&mut dial, Gesture::Tap, &on, Sense::default(), None);
        apply(&mut dial, Gesture::Tap, &on, Sense::default(), None);
        assert_eq!(
            tab(PilotDialStyle::from_settings(&on), dial, None, 0),
            Tab::Seat
        );
        assert_eq!(
            tab(PilotDialStyle::from_settings(&off), dial, None, 0),
            Tab::Pilot
        );
    }

    #[test]
    fn a_seat_start_falls_back_to_pilot_when_the_seat_tab_is_off() {
        let on = PilotDialStyle::from_settings(&json!({ "pld_start": "seat" }));
        assert_eq!(on.start, Tab::Seat);
        let off = PilotDialStyle::from_settings(&json!({ "pld_start": "seat", "pld_seat": false }));
        assert_eq!(off.start, Tab::Pilot);
        assert_eq!(pushed(&json!({ "pld_start": "seat" }), 1), Tab::Pilot);
    }

    #[test]
    fn a_tap_on_seat_picks_it_and_the_strip_clears_the_title() {
        let mut dial = PilotDial::default();
        let (which, left, right) = tabs(true)[2].expect("SEAT is shown");
        assert_eq!(which, Tab::Seat);
        #[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)] // on the strip
        let x = ((left + right) / 2.0) as u32;
        apply(
            &mut dial,
            Gesture::Tap,
            &json!({}),
            Sense::default(),
            Some([x, 8]),
        );
        assert_eq!(
            tab(PilotDialStyle::from_settings(&json!({})), dial, None, 0),
            Tab::Seat
        );
        let ink = Ink::new(&look_of(&json!({})), true);
        let title = LEFT + word_width(ink.font, "PILOT", TITLE);
        for seat in [true, false] {
            let placed: Vec<_> = tabs(seat).into_iter().flatten().collect();
            assert!(placed[0].1 > title + 6.0, "{placed:?} meets the title");
            for (which, left, right) in placed {
                assert!(right <= RIGHT);
                assert!(word_width(ink.font, which.word(), TAB_TEXT) < right - left - 4.0);
            }
        }
    }

    #[test]
    fn the_seat_page_and_its_digest_follow_the_crew_role() {
        use crate::keys::pilot::{CrewRole, Locomotion};
        use crate::tick::FlashPhase;
        let frame = sc_telemetry_proto::v1::TelemetryStreamResponse::default();
        let ctx = RenderContext {
            frame: Some(&frame),
            phase: FlashPhase::at(0),
            stale: false,
            live: true,
            dead: false,
            tick: 0,
            must_draw: false,
        };
        let key = KeyInstance::new(
            crate::keys::ENCODER_PILOT,
            "DEVICE0",
            json!({ "pld_start": "seat" }),
        );
        let pilot = PilotView {
            level: Some(0),
            locomotion: Some(Locomotion::Seated),
            role: Some(CrewRole::Pilot),
            seat: Some("Pilot Seat".to_owned()),
            ..PilotView::default()
        };
        let gunner = PilotView {
            role: Some(CrewRole::Gunner),
            ..pilot.clone()
        };
        let digest = |view: &PilotView| {
            render("k", &key, &ctx, PilotDial::default(), view, |_| false)
                .expect("paints")
                .digest
        };
        assert_ne!(digest(&pilot), digest(&gunner));
        let ink = Ink::new(&look_of(&json!({})), true);
        let mut svg = Svg::new();
        seat_page(&mut svg, &ink, &gunner);
        let text = svg.finish().as_str().to_owned();
        for word in ["CREW ROLE", "GUNNER", "LOCOMOTION", "SEATED", "Pilot Seat"] {
            assert!(text.contains(word), "{word} missing");
        }
    }
}
