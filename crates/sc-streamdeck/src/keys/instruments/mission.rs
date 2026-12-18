//! The Mission dial: the tracked contract (MSN) and its current objective (OBJ) on one dial.

use std::hash::{Hash, Hasher};

use serde_json::Value as Json;

use crate::keys::encoder::{Effect, Gesture, Ignored};
use crate::keys::mission::{self, Announce, Contract, Fresh, MissionView, Notice};
use crate::keys::quantum_drive::MOTION_STEPS;
use crate::keys::KeyInstance;
use crate::outbound::KeyUpdate;
use crate::render::fit::Slot;
use crate::render::svg::{n, Anchor, Svg};
use crate::style::{self, Rgb, Role, Theme};
use crate::tick::RenderContext;

use super::navigation::{
    absent, big, centred, fitted, label, look_of, pill, word_width, FOOTER, HEADER, LEFT, RIGHT,
    SMALL, TAB_H, TAB_TEXT, TAB_TOP, TITLE,
};
use super::paint::Ink;
use super::{publish, segment, side_bars, BarMotion, Marks};

pub mod keys {
    pub const START: &str = "msd_start";
    pub const AUTO: &str = "msd_auto";
    pub const CRITICAL: &str = crate::keys::mission::keys::CRITICAL;
    pub const ANNOUNCE: &str = "msd_announce";
}

const OBJ_SIZE: f32 = 17.0;
const OBJ_LINE: f32 = 18.0;
const OBJ_TOP: f32 = 43.0;
const OBJ_LINES: usize = 3;
const BAR_X: f32 = 192.0;
/// The contract page's bottom row: objectives done and the countdown.
const BOTTOM: f32 = 93.0;
const PROGRESS_SIZE: f32 = 24.0;
const CLOCK_SIZE: f32 = 28.0;
/// The typing cursor blinks at this many ticks a beat once the objective is typed.
pub(super) const CURSOR_BLINK: u64 = 4;
pub(super) const CURSOR_LINGER: u64 = 16;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Tab {
    Contract,
    Objective,
}

impl Tab {
    fn other(self) -> Self {
        match self {
            Tab::Contract => Tab::Objective,
            Tab::Objective => Tab::Contract,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct MissionDialStyle {
    pub start: Tab,
    /// A new objective types itself out on OBJ, then the dial goes back.
    pub auto: bool,
    pub critical: u32,
    pub objective: Rgb,
    /// Contract and objective changes cover the dial with a banner for a moment.
    pub announce: bool,
}

impl MissionDialStyle {
    #[must_use]
    pub fn from_settings(settings: &Json) -> Self {
        Self {
            start: if style::text(settings, keys::START) == Some("objective") {
                Tab::Objective
            } else {
                Tab::Contract
            },
            auto: style::flag(settings, keys::AUTO, true),
            critical: mission::critical_of(settings),
            objective: mission::objective_color_of(settings),
            announce: style::flag(settings, keys::ANNOUNCE, true),
        }
    }
}

/// One dial's own state.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub struct MissionDial {
    /// The user's tab is the other one from where the dial starts.
    swapped: bool,
    /// Lines scrolled down the objective, and which objective that was for.
    scroll: u8,
    scrolled: u64,
    /// The new objective whose automatic OBJ the user has already left.
    dismissed: Option<u64>,
}

fn fresh(view: &MissionView) -> Option<u64> {
    match view {
        MissionView::Tracked(contract) => contract.fresh.map(|fresh| fresh.at),
        _ => None,
    }
}

/// How far a new objective has typed out: ticks since it started, or `None` when it shows whole.
fn typing(
    style: MissionDialStyle,
    dial: MissionDial,
    view: &MissionView,
    scroll: usize,
    tick: u64,
) -> Option<u64> {
    let MissionView::Tracked(contract) = view else {
        return None;
    };
    let Fresh { at, typing } = contract.fresh?;
    if !style.auto || dial.dismissed == Some(at) || scroll > 0 || contract.completed.is_some() {
        return None;
    }
    let from = if style.announce { typing } else { at };
    let chars = contract.objective.as_deref()?.chars().count();
    let elapsed = tick.saturating_sub(from);
    (elapsed < mission::typing_ticks(chars) + CURSOR_LINGER).then_some(elapsed)
}

#[must_use]
pub fn tab(style: MissionDialStyle, dial: MissionDial, view: &MissionView) -> Tab {
    let chosen = if dial.swapped {
        style.start.other()
    } else {
        style.start
    };
    match fresh(view) {
        Some(at) if style.auto && dial.dismissed != Some(at) => Tab::Objective,
        _ => chosen,
    }
}

fn digest_of(text: &str) -> u64 {
    let mut hasher = std::collections::hash_map::DefaultHasher::new();
    text.hash(&mut hasher);
    hasher.finish()
}

fn objective(view: &MissionView) -> Option<&str> {
    match view {
        MissionView::Tracked(contract) => contract.objective.as_deref(),
        _ => None,
    }
}

/// Push (on release) or a tap on a tab picks the tab, turn scrolls the objective, hold resets.
pub fn apply(
    dial: &mut MissionDial,
    gesture: Gesture,
    settings: &Json,
    view: &MissionView,
    tap: Option<[u32; 2]>,
) -> Effect {
    let style = MissionDialStyle::from_settings(settings);
    let shown = tab(style, *dial, view);
    let before = *dial;
    let pick = |dial: &mut MissionDial, wanted: Tab| {
        dial.swapped = wanted != style.start;
        dial.dismissed = fresh(view);
    };
    match gesture {
        Gesture::Rotate(ticks) if shown == Tab::Objective => {
            let text = objective(view).unwrap_or_default();
            let font = look_of(settings).font;
            let lines = wrap(text, font, width_for(text, font), OBJ_SIZE).len();
            let most = lines.saturating_sub(OBJ_LINES);
            let key = digest_of(text);
            let from = if dial.scrolled == key {
                i64::from(dial.scroll)
            } else {
                0
            };
            let to = (from + i64::from(ticks)).clamp(0, i64::try_from(most).unwrap_or(0));
            dial.scroll = u8::try_from(to).unwrap_or(0);
            dial.scrolled = key;
        }
        Gesture::Rotate(_) | Gesture::Press => {}
        Gesture::Release => pick(dial, shown.other()),
        Gesture::Hold | Gesture::LongTouch => *dial = MissionDial::default(),
        Gesture::Tap => match tap {
            #[allow(clippy::cast_precision_loss)] // a point on a 200x100 segment
            Some([x, y]) if (y as f32) <= TAB_TOP + TAB_H + 4.0 => {
                for (which, left, right) in tabs() {
                    if (left - 3.0..=right + 3.0).contains(&(x as f32)) {
                        pick(dial, which);
                    }
                }
            }
            Some(_) => {}
            None => pick(dial, shown.other()),
        },
    }
    if *dial == before {
        Effect::Ignored(Ignored::NoMovement)
    } else {
        Effect::Moved
    }
}

const TAB_W: f32 = 32.0;

fn tabs() -> [(Tab, f32, f32); 2] {
    let obj_left = RIGHT - TAB_W;
    let contract_right = obj_left - 3.0;
    [
        (Tab::Contract, contract_right - TAB_W, contract_right),
        (Tab::Objective, obj_left, RIGHT),
    ]
}

fn header_room() -> f32 {
    tabs()[0].1 - 6.0
}

fn draw_tabs(svg: &mut Svg, ink: &Ink, shown: Tab) {
    for (which, left, right) in tabs() {
        let word = if which == Tab::Contract { "MSN" } else { "OBJ" };
        pill(
            svg,
            ink,
            left,
            right,
            TAB_TOP,
            TAB_H,
            TAB_TEXT,
            word,
            which == shown,
            ink.accent,
        );
    }
}

fn width_for(text: &str, font: crate::render::font::Face) -> f32 {
    let full = RIGHT - LEFT;
    if wrap(text, font, full, OBJ_SIZE).len() > OBJ_LINES {
        BAR_X - 6.0 - LEFT
    } else {
        full
    }
}

fn wrap(text: &str, font: crate::render::font::Face, width: f32, size: f32) -> Vec<String> {
    let mut lines: Vec<String> = Vec::new();
    let mut current = String::new();
    for word in text.split_whitespace() {
        let candidate = if current.is_empty() {
            word.to_owned()
        } else {
            format!("{current} {word}")
        };
        if !current.is_empty() && word_width(font, &candidate, size) > width {
            lines.push(std::mem::replace(&mut current, word.to_owned()));
        } else {
            current = candidate;
        }
    }
    if !current.is_empty() {
        lines.push(current);
    }
    lines
}

fn moving(view: &MissionView, shown: Tab, critical: u32) -> bool {
    match view {
        MissionView::Updating { .. } => true,
        MissionView::Tracked(contract) => {
            contract.pending.is_some()
                || contract.completed.is_some()
                || (shown == Tab::Contract
                    && contract
                        .left
                        .is_some_and(|left| left > 0 && left < critical))
        }
        _ => false,
    }
}

#[must_use]
pub fn render(
    context: &str,
    key: &KeyInstance,
    ctx: &RenderContext<'_>,
    dial: MissionDial,
    view: &MissionView,
    notice: Option<&Notice>,
    already_showing: impl FnOnce(&str) -> bool,
) -> Option<KeyUpdate> {
    let look = look_of(&key.settings);
    let style = MissionDialStyle::from_settings(&key.settings);
    let notice = notice.filter(|_| style.announce && ctx.frame.is_some());
    let shown = tab(style, dial, view);
    let live = ctx.frame.is_some();
    let marks = Marks::of(ctx);
    let stale = marks.veiled();
    let step = if moving(view, shown, style.critical) && !stale {
        ctx.tick % MOTION_STEPS
    } else {
        0
    };
    let text = objective(view).unwrap_or_default();
    let scroll = if dial.scrolled == digest_of(text) {
        usize::from(dial.scroll)
    } else {
        0
    };
    let typing = (shown == Tab::Objective)
        .then(|| typing(style, dial, view, scroll, ctx.tick))
        .flatten();
    let digest = format!(
        "missiondial{shown:?}\u{1f}{scroll}\u{1f}{typing:?}\u{1f}{view:?}\u{1f}{notice:?}\u{1f}{step}\u{1f}{}\u{1f}{}\u{1f}{style:?}",
        marks.digest(),
        look.digest(),
    );
    if already_showing(&digest) {
        return None;
    }
    #[allow(clippy::cast_precision_loss)] // below MOTION_STEPS
    let motion = step as f32 / MOTION_STEPS as f32;
    let document = segment(&look, live, stale, |svg, ink| {
        if let Some(notice) = notice {
            banner(svg, ink, notice, style.objective);
            return;
        }
        let pending = matches!(view, MissionView::Tracked(contract) if contract.pending.is_some())
            || matches!(view, MissionView::Updating { .. });
        if pending {
            chase(svg, ink, motion);
        }
        match (view, shown) {
            (MissionView::NoData, _) => {
                label(
                    svg,
                    ink,
                    LEFT,
                    HEADER,
                    TITLE,
                    ink.label,
                    Anchor::Start,
                    "MISSION",
                );
                absent(svg, ink, "NO DATA");
            }
            (MissionView::None, _) => {
                label(
                    svg,
                    ink,
                    LEFT,
                    HEADER,
                    TITLE,
                    ink.label,
                    Anchor::Start,
                    "MISSION",
                );
                absent(svg, ink, "NO CONTRACT");
            }
            (MissionView::Updating { revision }, _) => {
                label(
                    svg,
                    ink,
                    LEFT,
                    HEADER,
                    TITLE,
                    ink.label,
                    Anchor::Start,
                    "MISSION",
                );
                empty(svg, ink, "· · ·");
                updating(svg, ink, *revision);
            }
            (MissionView::Tracked(contract), Tab::Contract) => {
                contract_page(svg, ink, contract, style, motion);
            }
            (MissionView::Tracked(contract), Tab::Objective) => {
                objective_page(svg, ink, contract, scroll, typing, motion, style.objective);
            }
        }
        draw_tabs(svg, ink, shown);
    });
    publish(context, key, digest, &document, marks)
}

fn banner(svg: &mut Svg, ink: &Ink, notice: &Notice, objective: Rgb) {
    let theme = Theme::current();
    let color = match notice.kind {
        Announce::Tracked => ink.accent,
        Announce::Untracked => ink.label,
        Announce::Completed
        | Announce::ObjectiveDone
        | Announce::NewObjective
        | Announce::Progress => objective,
    };
    fitted(
        svg,
        ink,
        LEFT,
        HEADER,
        Slot::new(RIGHT - LEFT - 30.0, TITLE, 9.0),
        color,
        Anchor::Start,
        notice.kind.word(),
    );
    let (left, top, width, height) = opening(notice);
    svg.raw(&format!(
        r#"<clipPath id="ms-banner"><rect x="{}" y="{}" width="{}" height="{}"/></clipPath><g clip-path="url(#ms-banner)">"#,
        n(left),
        n(top),
        n(width),
        n(height)
    ));
    let text = if notice.lit {
        svg.rect(left, top, width, height, 3.0, &color.to_string(), 1.0);
        theme.get(Role::Face)
    } else {
        svg.raw(&format!(
            r#"<rect x="{}" y="{}" width="{}" height="{}" rx="3" fill="none" stroke="{color}" stroke-width="1.5"/>"#,
            n(left + 0.75),
            n(top + 0.75),
            n(width - 1.5),
            n(height - 1.5)
        ));
        color
    };
    let inner = RIGHT - LEFT;
    let lines = if word_width(ink.font, &notice.text, 22.0) <= inner {
        vec![(notice.text.clone(), 22.0, 59.0)]
    } else {
        let wrapped = wrap(&notice.text, ink.font, inner, 17.0);
        let second = wrapped
            .get(1..)
            .map(|rest| rest.join(" "))
            .unwrap_or_default();
        vec![
            (wrapped.first().cloned().unwrap_or_default(), 17.0, 48.0),
            (second, 17.0, 68.0),
        ]
    };
    let folding = notice.kind.leaves() && notice.open < 50;
    for (line, size, baseline) in &lines {
        if line.is_empty() || folding {
            continue;
        }
        fitted(
            svg,
            ink,
            LEFT,
            *baseline,
            Slot::new(inner, *size, 11.0),
            text,
            Anchor::Start,
            line,
        );
        if notice.kind == Announce::ObjectiveDone {
            let width = word_width(ink.font, line, *size).min(inner);
            svg.raw(&format!(
                r#"<path d="M{} {}H{}" stroke="{text}" stroke-width="1.5"/>"#,
                n(LEFT - 1.0),
                n(baseline - size * 0.3),
                n(LEFT + width + 1.0)
            ));
        }
    }
    svg.end_clip();
    if let Some(detail) = &notice.detail {
        fitted(
            svg,
            ink,
            LEFT,
            FOOTER,
            Slot::new(150.0, SMALL, 8.0),
            ink.label,
            Anchor::Start,
            detail,
        );
    }
    label(
        svg,
        ink,
        RIGHT,
        FOOTER,
        SMALL,
        ink.faded(ink.label, 0.8),
        Anchor::End,
        &format!("{} S", notice.seconds),
    );
}

fn opening(notice: &Notice) -> (f32, f32, f32, f32) {
    let (left, top, width, height) = (LEFT - 4.0, 26.0, RIGHT - LEFT + 8.0, 52.0);
    let open = f32::from(notice.open.max(1)) / 100.0;
    if notice.kind.leaves() {
        let shut = height * open;
        (left, top + (height - shut) / 2.0, width, shut)
    } else {
        let wide = width * open;
        (left + (width - wide) / 2.0, top, wide, height)
    }
}

fn chase(svg: &mut Svg, ink: &Ink, motion: f32) {
    side_bars(svg, ink.accent, BarMotion::chase(motion));
}

fn empty(svg: &mut Svg, ink: &Ink, word: &str) {
    big(
        svg,
        ink,
        LEFT,
        centred(ink, 18.0, 56.0),
        Slot::new(RIGHT - LEFT, 18.0, 12.0),
        ink.faded(ink.label, 0.45),
        Anchor::Start,
        word,
    );
}

fn updating(svg: &mut Svg, ink: &Ink, revision: u32) {
    label(
        svg,
        ink,
        LEFT,
        FOOTER,
        SMALL,
        ink.accent,
        Anchor::Start,
        "UPDATING DETAILS",
    );
    label(
        svg,
        ink,
        RIGHT,
        FOOTER,
        SMALL,
        ink.faded(ink.accent, 0.8),
        Anchor::End,
        &format!("REV {revision}"),
    );
}

#[allow(clippy::too_many_arguments)] // a row of marks and where it goes
fn cells(
    svg: &mut Svg,
    left: f32,
    right: f32,
    middle: f32,
    largest: f32,
    contract: &Contract,
    color: Rgb,
    blink: Option<bool>,
) {
    mission::lozenges(
        svg,
        left,
        right,
        middle,
        largest,
        contract.done,
        contract.total,
        color,
        blink == Some(false),
        false,
    );
}

fn contract_page(
    svg: &mut Svg,
    ink: &Ink,
    contract: &Contract,
    style: MissionDialStyle,
    motion: f32,
) {
    let pending = contract.pending.is_some();
    let from = contract.giver.as_deref().unwrap_or("MISSION");
    fitted(
        svg,
        ink,
        LEFT,
        HEADER,
        Slot::new(header_room() - LEFT, TITLE, 10.0),
        ink.label,
        Anchor::Start,
        from,
    );
    if pending {
        svg.raw(r#"<g opacity="0.45">"#);
    }
    title(svg, ink, &contract.title);
    let clock = clock(ink, contract, style, motion);
    let room = clock.as_ref().map_or(RIGHT, |(_, _, digits, _)| {
        RIGHT - word_width(ink.font, digits, CLOCK_SIZE) - 10.0
    });
    if contract.total == 0 {
        label(
            svg,
            ink,
            LEFT,
            BOTTOM,
            SMALL,
            ink.label,
            Anchor::Start,
            "NO OBJECTIVES",
        );
    } else {
        let progress = contract.progress();
        label(
            svg,
            ink,
            LEFT,
            BOTTOM,
            PROGRESS_SIZE,
            ink.value,
            Anchor::Start,
            &progress,
        );
        let start = LEFT + word_width(ink.font, &progress, PROGRESS_SIZE) + 8.0;
        let middle = BOTTOM - PROGRESS_SIZE * 0.36;
        cells(
            svg,
            start,
            room,
            middle,
            14.0,
            contract,
            style.objective,
            None,
        );
    }
    if pending {
        svg.raw("</g>");
        updating(svg, ink, contract.pending.unwrap_or_default());
        return;
    }
    let Some((word, word_color, digits, digits_color)) = clock else {
        return;
    };
    label(
        svg,
        ink,
        RIGHT,
        BOTTOM - CLOCK_SIZE * 0.78,
        SMALL,
        word_color,
        Anchor::End,
        word,
    );
    if !digits.is_empty() {
        label(
            svg,
            ink,
            RIGHT,
            BOTTOM,
            CLOCK_SIZE,
            digits_color,
            Anchor::End,
            &digits,
        );
    }
}

/// The contract page's clock: its word and colour over the countdown digits and theirs.
fn clock(
    ink: &Ink,
    contract: &Contract,
    style: MissionDialStyle,
    motion: f32,
) -> Option<(&'static str, Rgb, String, Rgb)> {
    let theme = Theme::current();
    let danger = theme.get(Role::Danger);
    if contract.pending.is_some() {
        return None;
    }
    if contract.all_done() {
        return Some(("ALL DONE", style.objective, String::new(), ink.value));
    }
    Some(match contract.left {
        None => ("NO TIME LIMIT", ink.label, String::new(), ink.value),
        Some(0) => ("TIME UP", danger, "0:00".to_owned(), danger),
        Some(left) if left < style.critical => {
            let digits = if ((motion * 2.0) as u32).is_multiple_of(2) {
                danger
            } else {
                ink.faded(danger, 0.45)
            };
            ("HURRY", danger, mission::countdown(left), digits)
        }
        Some(left) => ("TIME LEFT", ink.label, mission::countdown(left), ink.value),
    })
}

fn title(svg: &mut Svg, ink: &Ink, text: &str) {
    let width = RIGHT - LEFT;
    if word_width(ink.font, text, 24.0) <= width {
        label(svg, ink, LEFT, 50.0, 24.0, ink.value, Anchor::Start, text);
        return;
    }
    let lines = wrap(text, ink.font, width, 19.0);
    let second = lines
        .get(1..)
        .map(|rest| rest.join(" "))
        .unwrap_or_default();
    for (row, line) in [lines.first().cloned().unwrap_or_default(), second]
        .iter()
        .enumerate()
    {
        #[allow(clippy::cast_precision_loss)] // two lines
        let baseline = 39.0 + row as f32 * 19.0;
        fitted(
            svg,
            ink,
            LEFT,
            baseline,
            Slot::new(width, 19.0, 13.0),
            ink.value,
            Anchor::Start,
            line,
        );
    }
}

fn objective_page(
    svg: &mut Svg,
    ink: &Ink,
    contract: &Contract,
    scroll: usize,
    typing: Option<u64>,
    motion: f32,
    color: Rgb,
) {
    let Some(revision) = contract.pending else {
        objective_body(svg, ink, contract, scroll, typing, motion, false, color);
        return;
    };
    svg.raw(r#"<g opacity="0.45">"#);
    objective_body(svg, ink, contract, scroll, typing, motion, true, color);
    svg.raw("</g>");
    updating(svg, ink, revision);
}

#[allow(clippy::too_many_arguments)] // one page and the state it is drawn in
fn objective_body(
    svg: &mut Svg,
    ink: &Ink,
    contract: &Contract,
    scroll: usize,
    typing: Option<u64>,
    motion: f32,
    pending: bool,
    color: Rgb,
) {
    let theme = Theme::current();
    let dim = ink.faded(ink.label, 0.7);
    let room = header_room() - LEFT;
    let shown_done = contract.done.min(contract.total);
    if let Some(finished) = &contract.completed {
        let tag = 40.0;
        svg.rect(LEFT, TAB_TOP, tag, TAB_H, 2.0, &ink.accent.to_string(), 1.0);
        label(
            svg,
            ink,
            LEFT + tag / 2.0,
            centred(ink, TAB_TEXT, TAB_TOP + TAB_H / 2.0),
            TAB_TEXT,
            theme.get(Role::Face),
            Anchor::Middle,
            "DONE",
        );
        label(
            svg,
            ink,
            LEFT + tag + 8.0,
            HEADER,
            TITLE,
            ink.label,
            Anchor::Start,
            &format!("{shown_done} OF {}", contract.total),
        );
        let lines = wrap(finished, ink.font, RIGHT - LEFT, OBJ_SIZE);
        for (row, text) in lines.iter().take(2).enumerate() {
            #[allow(clippy::cast_precision_loss)] // two lines
            let baseline = OBJ_TOP + row as f32 * OBJ_LINE;
            label(svg, ink, LEFT, baseline, OBJ_SIZE, dim, Anchor::Start, text);
            let width = word_width(ink.font, text, OBJ_SIZE).min(RIGHT - LEFT);
            svg.raw(&format!(
                r#"<path d="M{} {}H{}" stroke="{dim}" stroke-width="1.5"/>"#,
                n(LEFT - 1.0),
                n(baseline - OBJ_SIZE * 0.3),
                n(LEFT + width + 1.0)
            ));
        }
        cells(
            svg,
            LEFT,
            RIGHT,
            89.0,
            9.0,
            contract,
            color,
            Some(motion < 0.5),
        );
        return;
    }
    let Some(text) = &contract.objective else {
        fitted(
            svg,
            ink,
            LEFT,
            HEADER,
            Slot::new(room, TITLE, 8.0),
            dim,
            Anchor::Start,
            &contract.title,
        );
        for (row, word) in ["NO ACTIVE", "OBJECTIVE"].iter().enumerate() {
            #[allow(clippy::cast_precision_loss)] // two lines
            let baseline = 52.0 + row as f32 * 28.0;
            big(
                svg,
                ink,
                LEFT,
                baseline,
                Slot::new(RIGHT - LEFT, 26.0, 13.0),
                ink.faded(ink.label, 0.8),
                Anchor::Start,
                word,
            );
        }
        return;
    };
    let heading = if contract.total == 0 {
        "OBJECTIVE".to_owned()
    } else {
        format!(
            "OBJECTIVE {} OF {}",
            (contract.done + 1).min(contract.total),
            contract.total
        )
    };
    fitted(
        svg,
        ink,
        LEFT,
        HEADER,
        Slot::new(room, TITLE, 8.0),
        ink.label,
        Anchor::Start,
        &heading,
    );
    let width = width_for(text, ink.font);
    let lines = wrap(text, ink.font, width, OBJ_SIZE);
    let scroll = scroll.min(lines.len().saturating_sub(OBJ_LINES));
    let visible = &lines[scroll.min(lines.len())..lines.len().min(scroll + OBJ_LINES)];
    let mut budget = typing.map(|elapsed| {
        let shown = visible.iter().map(|line| line.chars().count()).sum();
        mission::typed(shown, text.chars().count(), elapsed)
    });
    let mut cursor = None;
    for (row, line) in visible.iter().enumerate() {
        #[allow(clippy::cast_precision_loss)] // three lines
        let baseline = OBJ_TOP + row as f32 * OBJ_LINE;
        let count = line.chars().count();
        let take = budget.map_or(count, |budget| budget.min(count));
        if let Some(budget) = budget.as_mut() {
            if cursor.is_none() && (take < count || row + 1 == visible.len()) {
                let typed: String = line.chars().take(take).collect();
                cursor = Some((LEFT + word_width(ink.font, &typed, OBJ_SIZE), baseline));
            }
            *budget -= take;
        }
        let part: String = line.chars().take(take).collect();
        if part.is_empty() {
            continue;
        }
        fitted(
            svg,
            ink,
            LEFT,
            baseline,
            Slot::new(width, OBJ_SIZE, 10.0),
            ink.value,
            Anchor::Start,
            &part,
        );
    }
    if let (Some(elapsed), Some((x, baseline))) = (typing, cursor) {
        let typed = elapsed < mission::typing_ticks(text.chars().count());
        if typed || (elapsed / CURSOR_BLINK).is_multiple_of(2) {
            svg.rect(
                x + 1.5,
                baseline - OBJ_SIZE * 0.75,
                OBJ_SIZE * 0.45,
                OBJ_SIZE * 0.85,
                0.0,
                &ink.accent.to_string(),
                1.0,
            );
        }
    }
    if lines.len() > OBJ_LINES {
        let (top, bottom) = (OBJ_TOP - 14.0, OBJ_TOP + OBJ_LINE * 2.0 + 4.0);
        svg.raw(&format!(
            r#"<path d="M{BAR_X} {}V{}" stroke="{}" stroke-width="3"/>"#,
            n(top),
            n(bottom),
            ink.faded(ink.accent, 0.3)
        ));
        #[allow(clippy::cast_precision_loss)] // a handful of lines
        let (share, at) = (
            OBJ_LINES as f32 / lines.len() as f32,
            scroll as f32 / lines.len() as f32,
        );
        let span = bottom - top;
        svg.raw(&format!(
            r#"<path d="M{BAR_X} {}V{}" stroke="{}" stroke-width="3"/>"#,
            n(top + span * at),
            n(top + span * (at + share)),
            ink.accent
        ));
        if !pending {
            label(
                svg,
                ink,
                LEFT,
                FOOTER,
                SMALL,
                dim,
                Anchor::Start,
                "TURN TO SCROLL",
            );
        }
    } else if !pending {
        cells(svg, LEFT, RIGHT, 89.0, 9.0, contract, color, None);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    use crate::tick::FlashPhase;

    fn contract(change: impl FnOnce(&mut Contract)) -> MissionView {
        let mut contract = Contract {
            title: "CARGO HAUL".to_owned(),
            giver: Some("COVALEX".to_owned()),
            objective: Some(
                "DELIVER 4 SCU OF MEDICAL SUPPLIES TO PORT TRESSLER CARGO BAY 2".to_owned(),
            ),
            done: 2,
            total: 5,
            ..Contract::default()
        };
        change(&mut contract);
        MissionView::Tracked(Box::new(contract))
    }

    #[test]
    fn mission_pending_draws_side_bars() {
        let ink = Ink::new(&look_of(&json!({})), true);
        let mut svg = Svg::new();
        chase(&mut svg, &ink, 0.5);
        let text = svg.finish().as_str().to_owned();
        assert!(text.contains(&format!(r#"stroke="{}" stroke-width="3""#, ink.accent)));
        assert!(text.contains("M198.5 6V94"));
        assert!(text.contains(r#"stroke-dasharray="10 7""#));
        assert!(text.contains(r#"<path d="M1.5 6V94M198.5 6V94""#));
    }

    #[test]
    fn push_swaps_tabs_and_a_new_objective_shows_obj_until_dismissed() {
        let settings = json!({});
        let style = MissionDialStyle::from_settings(&settings);
        let mut dial = MissionDial::default();
        let calm = contract(|_| {});
        assert_eq!(tab(style, dial, &calm), Tab::Contract);
        apply(&mut dial, Gesture::Release, &settings, &calm, None);
        assert_eq!(tab(style, dial, &calm), Tab::Objective);
        apply(&mut dial, Gesture::Release, &settings, &calm, None);

        let fresh = contract(|c| c.fresh = Some(Fresh { at: 40, typing: 40 }));
        assert_eq!(tab(style, dial, &fresh), Tab::Objective);
        apply(&mut dial, Gesture::Release, &settings, &fresh, None);
        assert_eq!(tab(style, dial, &fresh), Tab::Contract, "dismissed");
        let quiet = MissionDialStyle::from_settings(&json!({ keys::AUTO: false }));
        assert_eq!(tab(quiet, MissionDial::default(), &fresh), Tab::Contract);
    }

    #[test]
    fn a_tap_on_a_tab_shows_it() {
        let settings = json!({});
        let style = MissionDialStyle::from_settings(&settings);
        let mut dial = MissionDial::default();
        let calm = contract(|_| {});
        let obj = tabs()[1];
        #[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)]
        let at = [(obj.1 + 4.0) as u32, 10];
        apply(&mut dial, Gesture::Tap, &settings, &calm, Some(at));
        assert_eq!(tab(style, dial, &calm), Tab::Objective);
    }

    #[test]
    fn turning_scrolls_a_long_objective_and_stops_at_its_end() {
        let settings = json!({ "msd_start": "objective" });
        let long = contract(|c| {
            c.objective = Some(
                "LOCATE THE MISSING SHIP NEAR THE COMM ARRAY AND RECOVER ITS BLACK BOX BEFORE THE AREA IS SWEPT BY SECURITY"
                    .to_owned(),
            );
        });
        let mut dial = MissionDial::default();
        assert_eq!(
            apply(&mut dial, Gesture::Rotate(1), &settings, &long, None),
            Effect::Moved
        );
        apply(&mut dial, Gesture::Rotate(40), &settings, &long, None);
        let text = objective(&long).unwrap_or_default();
        let font = look_of(&settings).font;
        let most = wrap(text, font, width_for(text, font), OBJ_SIZE).len() - OBJ_LINES;
        assert_eq!(usize::from(dial.scroll), most);
        assert_eq!(
            apply(&mut dial, Gesture::Rotate(1), &settings, &long, None),
            Effect::Ignored(Ignored::NoMovement)
        );
    }

    fn ctx() -> RenderContext<'static> {
        static FRAME: std::sync::OnceLock<sc_telemetry_proto::v1::TelemetryStreamResponse> =
            std::sync::OnceLock::new();
        RenderContext {
            frame: Some(FRAME.get_or_init(Default::default)),
            phase: FlashPhase::at(0),
            stale: false,
            live: true,
            dead: false,
            tick: 3,
            must_draw: false,
        }
    }

    #[test]
    fn every_page_paints() {
        for start in ["", "objective"] {
            let key = KeyInstance::new(
                crate::keys::ENCODER_MISSION,
                "DEVICE0",
                json!({ "msd_start": start }),
            );
            for view in [
                MissionView::NoData,
                MissionView::None,
                MissionView::Updating { revision: 42 },
                contract(|_| {}),
                contract(|c| c.left = Some(872)),
                contract(|c| c.left = Some(30)),
                contract(|c| c.left = Some(0)),
                contract(|c| c.pending = Some(42)),
                contract(|c| c.objective = None),
                contract(|c| c.completed = Some("PICK UP THE BOX".to_owned())),
                contract(|c| {
                    c.giver = None;
                    c.total = 0;
                }),
            ] {
                assert!(
                    render(
                        "k",
                        &key,
                        &ctx(),
                        MissionDial::default(),
                        &view,
                        None,
                        |_| false
                    )
                    .is_some(),
                    "{view:?}"
                );
            }
        }
    }

    #[test]
    fn the_countdown_only_moves_the_page_once_critical() {
        assert!(!moving(
            &contract(|c| c.left = Some(900)),
            Tab::Contract,
            120
        ));
        assert!(moving(&contract(|c| c.left = Some(60)), Tab::Contract, 120));
        assert!(!moving(
            &contract(|c| c.left = Some(60)),
            Tab::Objective,
            120
        ));
    }

    #[test]
    fn a_new_objective_types_out_after_its_banner_unless_left_or_banners_are_off() {
        let style = MissionDialStyle::from_settings(&json!({}));
        let view = contract(|c| c.fresh = Some(Fresh { at: 10, typing: 43 }));
        let dial = MissionDial::default();
        assert_eq!(
            typing(style, dial, &view, 0, 20),
            Some(0),
            "banner still up"
        );
        assert_eq!(typing(style, dial, &view, 0, 50), Some(7));
        let chars = objective(&view).unwrap_or_default().chars().count();
        let done = 43 + mission::typing_ticks(chars) + CURSOR_LINGER;
        assert_eq!(
            typing(style, dial, &view, 0, done),
            None,
            "typed and settled"
        );
        assert_eq!(typing(style, dial, &view, 1, 50), None, "scrolled");
        let left = MissionDial {
            dismissed: Some(10),
            ..dial
        };
        assert_eq!(typing(style, left, &view, 0, 50), None);
        let quiet = MissionDialStyle::from_settings(&json!({ keys::ANNOUNCE: false }));
        assert_eq!(typing(quiet, dial, &view, 0, 20), Some(10));
    }

    #[test]
    fn each_typed_step_is_a_new_picture() {
        let key = KeyInstance::new(crate::keys::ENCODER_MISSION, "DEVICE0", json!({}));
        let view = contract(|c| c.fresh = Some(Fresh { at: 0, typing: 0 }));
        let at = |tick| {
            let mut ctx = ctx();
            ctx.tick = tick;
            render("k", &key, &ctx, MissionDial::default(), &view, None, |_| {
                false
            })
            .expect("drawn")
            .digest
        };
        assert_ne!(at(2), at(3));
    }
}
