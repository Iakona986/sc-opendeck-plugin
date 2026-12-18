//! The tracked contract as the Mission key and dial show it: progress, countdown, and what just changed.

use sc_telemetry_client::TrackedContract;
use serde_json::Value as Json;

use crate::keys::quantum_drive::{self, bright, draw_loop, line, sunk, Loop, MOTION_STEPS};
use crate::keys::KeyInstance;
use crate::outbound::{DrainClass, KeyUpdate};
use crate::render::fit::{self, Slot};
use crate::render::font::Face as FontFace;
use crate::render::gauge::TextSize;
use crate::render::label::{self, Room};
use crate::render::svg::{n, Anchor, Svg};
use crate::render::{art, Layer};
use crate::style::{self, Face, FaceKind, Rgb, Role, Shade, Theme};
use crate::tick::RenderContext;

pub mod keys {
    pub const PRESS: &str = "ms_press";
    pub const PROGRESS: &str = "ms_progress";
    pub const CRITICAL: &str = "ms_critical";
    pub const FRAME: &str = "ms_frame";
    pub const COLOR: &str = "ms_color";
    pub const OBJECTIVE_COLOR: &str = "ms_obj_color";
}

/// The objective lozenges' colour unless a key or dial sets its own: the game's objective yellow.
pub const OBJECTIVE_YELLOW: Rgb = Rgb(0xee, 0xc6, 0x5a);

/// The objective colour from a key's or dial's settings.
#[must_use]
pub fn objective_color_of(settings: &Json) -> Rgb {
    style::color(
        settings,
        keys::OBJECTIVE_COLOR,
        Shade::Fixed(OBJECTIVE_YELLOW),
    )
}

/// One lozenge per objective from `left`, filled when done, centred on `middle`; past `MAX_CELLS` a bar.
#[allow(clippy::too_many_arguments)] // a row of marks and where it goes
pub(crate) fn lozenges(
    svg: &mut Svg,
    left: f32,
    right: f32,
    middle: f32,
    largest: f32,
    done: u32,
    total: u32,
    color: Rgb,
    blink_last: bool,
    centre: bool,
) {
    let theme = Theme::current();
    if total == 0 {
        return;
    }
    let done = done.min(total);
    let width = right - left;
    if total > MAX_CELLS {
        let height = (largest / 3.0).max(3.0);
        svg.rect(
            left,
            middle - height / 2.0,
            width,
            height,
            1.0,
            &sunk(&theme, color, 0.3).to_string(),
            1.0,
        );
        #[allow(clippy::cast_precision_loss)] // counts of objectives
        let share = done as f32 / total as f32;
        svg.rect(
            left,
            middle - height / 2.0,
            width * share,
            height,
            1.0,
            &color.to_string(),
            1.0,
        );
        return;
    }
    #[allow(clippy::cast_precision_loss)] // ten at most
    let size = (width / (total as f32 * 1.6 - 0.6)).min(largest);
    let half = size / 2.0;
    #[allow(clippy::cast_precision_loss)] // ten at most
    let run = size * (total as f32 * 1.6 - 0.6);
    let left = if centre {
        left + (width - run) / 2.0
    } else {
        left
    };
    for index in 0..total {
        #[allow(clippy::cast_precision_loss)]
        let x = left + half + index as f32 * size * 1.6;
        let path = format!(
            "M{} {}L{} {}L{} {}L{} {}Z",
            n(x),
            n(middle - half),
            n(x + half),
            n(middle),
            n(x),
            n(middle + half),
            n(x - half),
            n(middle)
        );
        let filled = index < done && !(blink_last && index + 1 == done);
        if filled {
            svg.raw(&format!(r#"<path d="{path}" fill="{color}"/>"#));
        } else {
            svg.raw(&format!(
                r#"<path d="{path}" fill="{}" stroke="{color}" stroke-width="{}" stroke-linejoin="miter"/>"#,
                sunk(&theme, color, 0.15),
                n((size / 6.0).clamp(1.2, 2.2))
            ));
        }
    }
}

/// Ticks at the render rate (13.3 Hz): how long OBJECTIVE COMPLETE shows.
pub const COMPLETE_TICKS: u64 = 27;
/// A new objective types out at this many characters a tick, in no more than `TYPE_MAX_TICKS`,
/// and stays new for `FRESH_HOLD_TICKS` once typed.
const TYPE_CHARS_PER_TICK: u64 = 2;
const TYPE_MAX_TICKS: u64 = 40;
pub const FRESH_HOLD_TICKS: u64 = 33;
/// The countdown turns critical below this many seconds unless the key or dial sets its own.
pub const CRITICAL_SECONDS: u32 = 120;
/// One step of a scrolling title, in ticks, and how far it moves, in pixels.
const SCROLL_TICKS: u64 = 2;
const SCROLL_STEP: f32 = 2.0;
const TICKER: f32 = 18.0;
const TICKER_MIN: f32 = 14.0;
const TICKER_BASELINE: f32 = 123.0;
const SCROLL_GAP: f32 = 24.0;
/// More objectives than this draw as one bar instead of cells.
const MAX_CELLS: u32 = 10;
const LEFT: f32 = 14.0;
const RIGHT: f32 = 130.0;
const HEAD_RIGHT: f32 = 124.0;
const HEAD_BASELINE: f32 = 34.0;
const MID: f32 = 72.0;

/// The tracked contract, ready to draw.
#[derive(Clone, Debug, Default, PartialEq, Eq, Hash)]
pub enum MissionView {
    /// No live game.
    #[default]
    NoData,
    /// The player tracks no contract, or there is no player.
    None,
    /// A contract is tracked but its details have not arrived.
    Updating {
        revision: u32,
    },
    Tracked(Box<Contract>),
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Hash)]
pub struct Contract {
    pub title: String,
    pub giver: Option<String>,
    pub objective: Option<String>,
    pub done: u32,
    pub total: u32,
    /// Whole seconds until the contract ends; `None` without a time limit.
    pub left: Option<u32>,
    /// A newer revision whose details are on the way.
    pub pending: Option<u32>,
    /// An objective was just completed: the text it had, empty when none was shown.
    pub completed: Option<String>,
    /// The shown objective while it is new.
    pub fresh: Option<Fresh>,
}

/// A new objective: when it arrived, and when the banners queued ahead of it have run out.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct Fresh {
    pub at: u64,
    pub typing: u64,
}

/// Ticks an objective of `chars` characters takes to type out.
#[must_use]
pub fn typing_ticks(chars: usize) -> u64 {
    u64::try_from(chars)
        .unwrap_or(u64::MAX)
        .div_ceil(TYPE_CHARS_PER_TICK)
        .clamp(1, TYPE_MAX_TICKS)
}

/// How many of the `shown` characters are typed `elapsed` ticks in, for an objective `chars` long.
#[must_use]
pub fn typed(shown: usize, chars: usize, elapsed: u64) -> usize {
    let ticks = typing_ticks(chars);
    if elapsed >= ticks {
        return shown;
    }
    let shown_wide = u64::try_from(shown).unwrap_or(u64::MAX);
    usize::try_from(shown_wide.saturating_mul(elapsed) / ticks).unwrap_or(shown)
}

impl Contract {
    #[must_use]
    pub fn all_done(&self) -> bool {
        self.total > 0 && self.done >= self.total
    }

    #[must_use]
    pub fn progress(&self) -> String {
        format!("{}/{}", self.done, self.total)
    }
}

/// `M:SS` under an hour, `H:MM` from an hour.
#[must_use]
pub fn countdown(seconds: u32) -> String {
    if seconds < 3600 {
        format!("{}:{:02}", seconds / 60, seconds % 60)
    } else {
        format!("{}:{:02}", seconds / 3600, seconds / 60 % 60)
    }
}

/// The critical threshold in seconds from a key's or dial's settings.
#[must_use]
pub fn critical_of(settings: &Json) -> u32 {
    #[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)] // clamped first
    style::number(settings, keys::CRITICAL).map_or(CRITICAL_SECONDS, |seconds| {
        seconds.clamp(0.0, 86_400.0) as u32
    })
}

/// A change worth calling out on the dial: contracts tracked, ended and finished, objectives moving.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Announce {
    Tracked,
    Untracked,
    Completed,
    ObjectiveDone,
    NewObjective,
    Progress,
}

impl Announce {
    #[must_use]
    pub fn word(self) -> &'static str {
        match self {
            Announce::Tracked => "NEW CONTRACT",
            Announce::Untracked => "CONTRACT ENDED",
            Announce::Completed => "CONTRACT COMPLETE",
            Announce::ObjectiveDone => "OBJECTIVE COMPLETE",
            Announce::NewObjective => "NEW OBJECTIVE",
            Announce::Progress => "OBJECTIVE UPDATE",
        }
    }

    fn ticks(self) -> u64 {
        if self == Announce::Progress {
            PROGRESS_TICKS
        } else {
            NOTICE_TICKS
        }
    }

    /// Whether the banner opens with a blink; a progress update only outlines.
    #[must_use]
    pub fn blinks(self) -> bool {
        !matches!(self, Announce::Progress) && !self.leaves()
    }

    /// Whether the banner says a contract went away, which closes instead of opening.
    #[must_use]
    pub fn leaves(self) -> bool {
        matches!(self, Announce::Completed | Announce::Untracked)
    }

    fn filled(self, age: u64) -> bool {
        match self {
            Announce::Progress | Announce::Untracked => false,
            Announce::Completed => true,
            _ => age >= BLINKING_TICKS || (age / BLINK_TICKS).is_multiple_of(2),
        }
    }

    #[allow(clippy::cast_possible_truncation)] // a percentage
    fn open(self, age: u64) -> u8 {
        let left = self.ticks().saturating_sub(age);
        if self.leaves() {
            (left.min(CLOSING_TICKS) * 100 / CLOSING_TICKS) as u8
        } else {
            (age.min(OPENING_TICKS) * 100 / OPENING_TICKS) as u8
        }
    }
}

/// How long a banner shows, blinks, opens and closes, in ticks at the render rate.
const NOTICE_TICKS: u64 = 33;
const PROGRESS_TICKS: u64 = 22;
const BLINKING_TICKS: u64 = 18;
const BLINK_TICKS: u64 = 3;
const OPENING_TICKS: u64 = 5;
const CLOSING_TICKS: u64 = 9;
const TICKS_PER_SECOND: u64 = 13;
const QUEUE: usize = 4;

/// The banner the dial shows now.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct Notice {
    pub kind: Announce,
    pub text: String,
    pub detail: Option<String>,
    /// Whole seconds the banner has left.
    pub seconds: u32,
    /// Drawn filled rather than outlined; off during the dark beats of the opening blink.
    pub lit: bool,
    /// How far the box is open, in percent: entries widen from the middle, departures fold shut.
    pub open: u8,
}

#[derive(Clone, Debug)]
struct Queued {
    kind: Announce,
    text: String,
    detail: Option<String>,
}

/// What the last frames said, to tell a completed or new objective from a contract that changed.
#[derive(Debug, Default)]
pub struct Missions {
    started: bool,
    contract: Option<String>,
    title: String,
    done: u32,
    total: u32,
    objective: Option<String>,
    completed: Option<(String, u64)>,
    fresh: Option<Fresh>,
    queue: std::collections::VecDeque<Queued>,
    shown: Option<(Queued, u64)>,
}

fn trimmed(text: &str) -> Option<String> {
    let text = text.trim();
    (!text.is_empty()).then(|| text.to_owned())
}

fn shape(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    let mut in_number = false;
    for ch in text.chars() {
        if ch.is_ascii_digit() {
            if !in_number {
                out.push('#');
            }
            in_number = true;
        } else {
            out.push(ch);
            in_number = false;
        }
    }
    out
}

impl Missions {
    /// Call once per render tick; `now_ms` is the local UTC clock in Unix milliseconds.
    pub fn observe(
        &mut self,
        live: bool,
        tracked: Option<&TrackedContract>,
        now_ms: i64,
        tick: u64,
    ) -> MissionView {
        if !live {
            *self = Self::default();
            return MissionView::NoData;
        }
        let Some(tracked) = tracked else {
            self.forget(tick);
            return MissionView::None;
        };
        let Some(details) = tracked.details.as_deref() else {
            self.forget(tick);
            return MissionView::Updating {
                revision: tracked.revision,
            };
        };
        let id = if details.contract_id.is_empty() {
            details.title.trim()
        } else {
            details.contract_id.as_str()
        };
        let title = details.title.trim().to_uppercase();
        let giver = trimmed(&details.giver_name).map(|giver| giver.to_uppercase());
        let objective = details
            .current_objective
            .as_ref()
            .and_then(|objective| trimmed(&objective.text));
        let (done, total) = (details.objectives_completed, details.objectives_total);
        let same = self.contract.as_deref() == Some(id);
        let moved = objective.as_deref().map(shape) != self.objective.as_deref().map(shape);
        if self.started && !same {
            self.announce(
                Announce::Tracked,
                title.clone(),
                giver.as_ref().map(|giver| format!("FROM {giver}")),
            );
        }
        if same && done > self.done {
            let finished = self.objective.clone().unwrap_or_default();
            self.completed = Some((finished.clone(), tick));
            self.announce(
                Announce::ObjectiveDone,
                finished.to_uppercase(),
                Some(format!("{} OF {total} DONE", done.min(total))),
            );
        }
        if let Some(text) = objective.as_ref().filter(|_| self.started) {
            if moved {
                if same {
                    self.announce(
                        Announce::NewObjective,
                        text.to_uppercase(),
                        (total > 0)
                            .then(|| format!("OBJECTIVE {} OF {total}", (done + 1).min(total))),
                    );
                }
                self.fresh = Some(Fresh {
                    at: tick,
                    typing: tick + self.backlog(tick),
                });
            } else if same && done == self.done && Some(text) != self.objective.as_ref() {
                self.announce(Announce::Progress, text.to_uppercase(), None);
            }
        }
        self.started = true;
        if !same {
            self.contract = Some(id.to_owned());
        }
        self.title.clone_from(&title);
        self.done = done;
        self.total = total;
        self.objective.clone_from(&objective);
        self.expire(tick);
        let left = details.ends_at_unix_ms.map(|end| {
            let millis = u64::try_from(end.saturating_sub(now_ms)).unwrap_or(0);
            u32::try_from(millis.div_ceil(1000)).unwrap_or(u32::MAX)
        });
        MissionView::Tracked(Box::new(Contract {
            title,
            giver,
            objective: objective.map(|text| text.to_uppercase()),
            done,
            total,
            left,
            pending: tracked.pending().then_some(tracked.revision),
            completed: self.completed.as_ref().map(|(text, _)| text.to_uppercase()),
            fresh: self.fresh,
        }))
    }

    /// The banner to show at `tick`, starting the next queued one when the last runs out.
    pub fn notice(&mut self, tick: u64) -> Option<Notice> {
        if self
            .shown
            .as_ref()
            .is_some_and(|(shown, since)| tick >= since + shown.kind.ticks())
        {
            self.shown = None;
        }
        if self.shown.is_none() {
            self.shown = self.queue.pop_front().map(|next| (next, tick));
        }
        let (shown, since) = self.shown.as_ref()?;
        let age = tick.saturating_sub(*since);
        #[allow(clippy::cast_possible_truncation)] // under NOTICE_TICKS
        let seconds = shown
            .kind
            .ticks()
            .saturating_sub(age)
            .div_ceil(TICKS_PER_SECOND) as u32;
        Some(Notice {
            kind: shown.kind,
            text: shown.text.clone(),
            detail: shown.detail.clone(),
            seconds,
            lit: shown.kind.filled(age),
            open: shown.kind.open(age),
        })
    }

    /// Ticks until every banner shown or queued at `tick` has run out.
    fn backlog(&self, tick: u64) -> u64 {
        let shown = self.shown.as_ref().map_or(0, |(shown, since)| {
            (since + shown.kind.ticks()).saturating_sub(tick)
        });
        shown
            + self
                .queue
                .iter()
                .map(|queued| queued.kind.ticks())
                .sum::<u64>()
    }

    fn announce(&mut self, kind: Announce, text: String, detail: Option<String>) {
        let next = Queued { kind, text, detail };
        if kind == Announce::Progress {
            self.queue
                .retain(|queued| queued.kind != Announce::Progress);
            if let Some((shown, _)) = self
                .shown
                .as_mut()
                .filter(|(shown, _)| shown.kind == Announce::Progress)
            {
                *shown = next;
                return;
            }
        }
        if self.queue.len() >= QUEUE {
            self.queue.pop_front();
        }
        self.queue.push_back(next);
    }

    fn forget(&mut self, tick: u64) {
        if self.contract.is_some() {
            let title = std::mem::take(&mut self.title);
            if self.total > 0 && self.done >= self.total {
                let detail = format!("ALL {} OBJECTIVES DONE", self.total);
                self.announce(Announce::Completed, title, Some(detail));
            } else {
                let detail =
                    (self.total > 0).then(|| format!("{} OF {} DONE", self.done, self.total));
                self.announce(Announce::Untracked, title, detail);
            }
        }
        self.started = true;
        self.contract = None;
        self.done = 0;
        self.total = 0;
        self.objective = None;
        self.completed = None;
        self.expire(tick);
    }

    fn expire(&mut self, tick: u64) {
        if self
            .completed
            .as_ref()
            .is_some_and(|(_, at)| tick >= at + COMPLETE_TICKS)
        {
            self.completed = None;
        }
        let chars = self
            .objective
            .as_deref()
            .map_or(0, |text| text.chars().count());
        if self
            .fresh
            .is_some_and(|fresh| tick >= fresh.typing + typing_ticks(chars) + FRESH_HOLD_TICKS)
        {
            self.fresh = None;
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Progress {
    Cells,
    Border,
}

#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct MissionStyle {
    pub progress: Progress,
    pub critical: u32,
    pub frame: bool,
    pub color: Rgb,
    pub objective: Rgb,
    pub label_show: bool,
    pub label_size: TextSize,
    pub label: String,
    pub label_color: Rgb,
    pub font: FontFace,
}

impl MissionStyle {
    #[must_use]
    pub fn from_settings(settings: &Json) -> Self {
        use crate::render::gauge::keys as gauge_keys;
        Self {
            progress: if style::text(settings, keys::PROGRESS) == Some("border") {
                Progress::Border
            } else {
                Progress::Cells
            },
            critical: critical_of(settings),
            frame: style::flag(settings, keys::FRAME, true),
            color: style::color(settings, keys::COLOR, Shade::Role(Role::Accent)),
            objective: objective_color_of(settings),
            label_show: style::flag(settings, gauge_keys::LABEL_SHOW, true),
            label_size: label::setting(settings),
            label: style::text(settings, gauge_keys::LABEL_TEXT)
                .unwrap_or("MISSION")
                .to_owned(),
            label_color: style::color(settings, gauge_keys::LABEL_COLOR, Shade::Role(Role::Label)),
            font: style::text(settings, gauge_keys::VALUE_FONT)
                .and_then(FontFace::parse)
                .unwrap_or(FontFace::Condensed),
        }
    }
}

/// The action a press fires; `None`, the default, does nothing.
#[must_use]
pub fn press_action(settings: &Json) -> Option<&str> {
    style::text(settings, keys::PRESS).filter(|action| *action != "none")
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Picture {
    NoData,
    NoContract,
    Waiting,
    Completed,
    AllDone,
    TimeUp,
    Timed { critical: bool },
    Untitled,
    Progress,
}

fn picture(view: &MissionView, critical: u32) -> Picture {
    let contract = match view {
        MissionView::NoData => return Picture::NoData,
        MissionView::None => return Picture::NoContract,
        MissionView::Updating { .. } => return Picture::Waiting,
        MissionView::Tracked(contract) => contract,
    };
    if contract.completed.is_some() {
        Picture::Completed
    } else if contract.all_done() {
        Picture::AllDone
    } else if contract.left == Some(0) {
        Picture::TimeUp
    } else if let Some(left) = contract.left {
        Picture::Timed {
            critical: left < critical,
        }
    } else if contract.total == 0 {
        Picture::Untitled
    } else {
        Picture::Progress
    }
}

fn scrolls(title: &str, font: FontFace) -> bool {
    font.width(title, TICKER_MIN) > RIGHT - LEFT - 4.0
}

fn key_step(view: &MissionView, style: &MissionStyle, tick: u64) -> u64 {
    let pending = matches!(view, MissionView::Tracked(contract) if contract.pending.is_some())
        || matches!(view, MissionView::Updating { .. });
    let shown = picture(view, style.critical);
    let title = match view {
        MissionView::Tracked(contract) => contract.title.as_str(),
        _ => "",
    };
    let scrolling = matches!(shown, Picture::Progress) && scrolls(title, style.font);
    if scrolling {
        return (tick / SCROLL_TICKS) * MOTION_STEPS + tick % MOTION_STEPS;
    }
    if pending {
        return tick % MOTION_STEPS;
    }
    if matches!(shown, Picture::Timed { critical: true }) {
        return tick % quantum_drive::BREATH_TICKS * MOTION_STEPS / quantum_drive::BREATH_TICKS;
    }
    0
}

#[must_use]
pub fn render(
    context: &str,
    key: &KeyInstance,
    ctx: &RenderContext<'_>,
    view: &MissionView,
    already_showing: impl FnOnce(&str) -> bool,
) -> Option<KeyUpdate> {
    let style = MissionStyle::from_settings(&key.settings);
    let face = Face::from_settings(&key.settings, ctx.dead, FaceKind::Drawn);
    let veil = ctx.veil();
    let stale = veil.is_some();
    let step = if stale {
        0
    } else {
        key_step(view, &style, ctx.tick)
    };
    let digest = format!(
        "mission{view:?}\u{1f}{step}\u{1f}{:x}\u{1f}{}{}",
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

fn head_room(style: &MissionStyle) -> Room {
    if !style.label_show {
        return Room::grown(HEAD_BASELINE, 0.0);
    }
    Room::below_spot(&style.label, style.label_size, HEAD_BASELINE)
}

fn header(
    svg: &mut Svg,
    style: &MissionStyle,
    room: &Room,
    color: Option<Rgb>,
    right: Option<(&str, Rgb)>,
) {
    let baseline = room.baseline;
    room.header(svg, |svg| {
        let start = right.map_or(HEAD_RIGHT, |(text, color)| {
            let fitted = fit::fit_in(text, Slot::new(48.0, 18.0, 11.0), style.font, false);
            svg.text_in(
                HEAD_RIGHT,
                baseline,
                fitted.size,
                color,
                Anchor::End,
                &fitted.text,
                None,
                style.font,
                false,
            );
            HEAD_RIGHT - style.font.width(&fitted.text, fitted.size) - 6.0
        });
        if !style.label_show {
            return;
        }
        label::Beside::fit(&style.label, style.label_size, start, baseline).draw(
            svg,
            color.unwrap_or(style.label_color),
            None,
        );
    });
}

fn big(svg: &mut Svg, font: FontFace, baseline: f32, color: Rgb, text: &str) {
    line(
        svg,
        font,
        MID,
        baseline,
        Slot::new(RIGHT - LEFT - 8.0, 36.0, 14.0),
        color,
        Anchor::Middle,
        text,
    );
}

fn small(svg: &mut Svg, font: FontFace, baseline: f32, color: Rgb, text: &str) {
    line(
        svg,
        font,
        MID,
        baseline,
        Slot::new(RIGHT - LEFT - 8.0, 12.0, 8.0),
        color,
        Anchor::Middle,
        text,
    );
}

fn title_line(svg: &mut Svg, font: FontFace, baseline: f32, color: Rgb, text: &str, offset: f32) {
    if !scrolls(text, font) {
        line(
            svg,
            font,
            MID,
            baseline,
            Slot::new(RIGHT - LEFT - 4.0, TICKER, TICKER_MIN),
            color,
            Anchor::Middle,
            text,
        );
        return;
    }
    let size = TICKER;
    let run = font.width(text, size) + SCROLL_GAP;
    let shift = offset % run;
    svg.define(&format!(
        r#"<clipPath id="ms-title"><rect x="{}" y="{}" width="{}" height="{}"/></clipPath>"#,
        n(LEFT + 2.0),
        n(baseline - size),
        n(RIGHT - LEFT - 4.0),
        n(size + 6.0)
    ));
    svg.raw(r#"<g clip-path="url(#ms-title)">"#);
    for copy in 0..2u8 {
        svg.text_in(
            LEFT + 2.0 - shift + f32::from(copy) * run,
            baseline,
            size,
            color,
            Anchor::Start,
            text,
            None,
            font,
            false,
        );
    }
    svg.raw("</g>");
}

fn stacked(svg: &mut Svg, font: FontFace, centre: f32, color: Rgb, text: &str) {
    let one = fit::fit_in(text, Slot::new(RIGHT - LEFT - 8.0, 30.0, 20.0), font, false);
    if one.text == text {
        line(
            svg,
            font,
            MID,
            centre + one.size * font.cap_height() / 2.0,
            Slot::new(RIGHT - LEFT - 8.0, 30.0, 20.0),
            color,
            Anchor::Middle,
            text,
        );
        return;
    }
    let words: Vec<&str> = text.split_whitespace().collect();
    let split = (1..words.len().max(2))
        .min_by_key(|cut| {
            let first = words[..(*cut).min(words.len())].join(" ").chars().count();
            let second = words[(*cut).min(words.len())..].join(" ").chars().count();
            first.abs_diff(second)
        })
        .unwrap_or(1)
        .min(words.len());
    let lines = [words[..split].join(" "), words[split..].join(" ")];
    for (row, text) in lines.iter().filter(|text| !text.is_empty()).enumerate() {
        #[allow(clippy::cast_precision_loss)] // two lines
        let baseline = centre - 4.0 + row as f32 * 26.0;
        line(
            svg,
            font,
            MID,
            baseline,
            Slot::new(RIGHT - LEFT - 8.0, 24.0, 11.0),
            color,
            Anchor::Middle,
            text,
        );
    }
}

fn draw(
    style: &MissionStyle,
    face: &Face,
    view: &MissionView,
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

#[allow(clippy::too_many_lines)] // one arm per picture
fn drawing(style: &MissionStyle, face: &Face, view: &MissionView, step: u64) -> Svg {
    let theme = Theme::current();
    let mut svg = Svg::new();
    svg.face(face, face.color);
    let room = head_room(style);
    let font = style.font;
    let hue = style.color;
    #[allow(clippy::cast_precision_loss)] // below MOTION_STEPS
    let motion = (step % MOTION_STEPS) as f32 / MOTION_STEPS as f32;
    #[allow(clippy::cast_precision_loss)] // a scroll offset in pixels
    let offset = (step / MOTION_STEPS) as f32 * SCROLL_STEP;

    let contract = match view {
        MissionView::Tracked(contract) => Some(contract.as_ref()),
        _ => None,
    };
    let pending = contract.is_some_and(|contract| contract.pending.is_some());
    if pending {
        svg.raw(r#"<g opacity="0.45">"#);
    }
    let drawn = match (picture(view, style.critical), contract) {
        (Picture::NoData, _) => {
            header(&mut svg, style, &room, Some(theme.get(Role::Absent)), None);
            big(&mut svg, font, 90.0, theme.get(Role::Absent), "—");
            Loop::None
        }
        (Picture::NoContract, _) => {
            let soft = sunk(&theme, theme.get(Role::Absent), 0.7);
            header(&mut svg, style, &room, Some(soft), None);
            line(
                &mut svg,
                font,
                MID,
                84.0,
                Slot::new(RIGHT - LEFT - 16.0, 16.0, 10.0),
                soft,
                Anchor::Middle,
                "NO CONTRACT",
            );
            Loop::Dead(sunk(&theme, theme.get(Role::Label), 0.22))
        }
        (Picture::Waiting, _) => {
            header(&mut svg, style, &room, None, None);
            big(&mut svg, font, 84.0, sunk(&theme, hue, 0.6), "· · ·");
            small(&mut svg, font, 118.0, hue, "UPDATING");
            Loop::Lap {
                track: sunk(&theme, hue, 0.3),
                lap: sunk(&theme, hue, 0.5),
                done: 1.0,
                chase: Some(bright(hue)),
            }
        }
        (Picture::Completed, Some(contract)) => {
            header(&mut svg, style, &room, None, None);
            let (x, y, w, h) = (22.0, 42.0, 100.0, 80.0);
            svg.rect(x, y, w, h, 10.0, &hue.to_string(), 1.0);
            for (baseline, size, text) in [
                (66.0, 15.0, "OBJECTIVE"),
                (90.0, 21.0, "COMPLETE"),
                (112.0, 15.0, contract.progress().as_str()),
            ] {
                line(
                    &mut svg,
                    font,
                    MID,
                    baseline,
                    Slot::new(w - 10.0, size, 9.0),
                    theme.get(Role::Face),
                    Anchor::Middle,
                    text,
                );
            }
            Loop::Closed(bright(hue), 1.0)
        }
        (Picture::AllDone, Some(contract)) => {
            let pale = bright(hue);
            header(&mut svg, style, &room, None, None);
            big(
                &mut svg,
                font,
                82.0,
                theme.get(Role::Value),
                &contract.progress(),
            );
            lozenges(
                &mut svg,
                24.0,
                120.0,
                98.0,
                14.0,
                contract.total,
                contract.total,
                style.objective,
                false,
                true,
            );
            small(&mut svg, font, 120.0, pale, "ALL DONE");
            Loop::Closed(pale, 1.0)
        }
        (Picture::TimeUp, Some(contract)) => {
            let progress = contract.progress();
            header(
                &mut svg,
                style,
                &room,
                None,
                Some((&progress, theme.get(Role::Danger))),
            );
            big(&mut svg, font, 80.0, theme.get(Role::Danger), "TIME UP");
            small(&mut svg, font, 98.0, theme.get(Role::Danger), &countdown(0));
            small(
                &mut svg,
                font,
                118.0,
                sunk(&theme, theme.get(Role::Danger), 0.7),
                "WAITING ON GAME",
            );
            Loop::Closed(theme.get(Role::Danger), 1.0)
        }
        (Picture::Timed { critical }, Some(contract)) => {
            let left = contract.left.unwrap_or_default();
            let progress = contract.progress();
            let shown = (contract.total > 0).then_some(progress.as_str());
            let (word, color) = if critical {
                ("HURRY", theme.get(Role::Danger))
            } else {
                ("TIME LEFT", sunk(&theme, style.label_color, 0.8))
            };
            header(
                &mut svg,
                style,
                &room,
                None,
                shown.map(|text| (text, style.label_color)),
            );
            let lit = !critical || ((motion * 4.0) as u32).is_multiple_of(2);
            let digits = if critical {
                if lit {
                    theme.get(Role::Danger)
                } else {
                    sunk(&theme, theme.get(Role::Danger), 0.45)
                }
            } else {
                theme.get(Role::Value)
            };
            big(&mut svg, font, 80.0, digits, &countdown(left));
            small(&mut svg, font, 97.0, color, word);
            if contract.total > 0 {
                lozenges(
                    &mut svg,
                    24.0,
                    120.0,
                    112.0,
                    12.0,
                    contract.done,
                    contract.total,
                    style.objective,
                    false,
                    true,
                );
            } else {
                title_line(
                    &mut svg,
                    font,
                    TICKER_BASELINE,
                    sunk(&theme, hue, 0.85),
                    &contract.title,
                    offset,
                );
            }
            if critical {
                Loop::Closed(theme.get(Role::Danger), quantum_drive::breath(motion))
            } else {
                progress_loop(style, contract, hue)
            }
        }
        (Picture::Untitled, Some(contract)) => {
            header(&mut svg, style, &room, None, None);
            stacked(
                &mut svg,
                font,
                78.0,
                theme.get(Role::Value),
                &contract.title,
            );
            small(
                &mut svg,
                font,
                120.0,
                sunk(&theme, style.label_color, 0.8),
                "NO OBJECTIVE SHOWN",
            );
            Loop::Closed(sunk(&theme, hue, 0.45), 1.0)
        }
        (Picture::Progress, Some(contract)) => {
            header(&mut svg, style, &room, None, None);
            match style.progress {
                Progress::Cells => {
                    big(
                        &mut svg,
                        font,
                        82.0,
                        theme.get(Role::Value),
                        &contract.progress(),
                    );
                    lozenges(
                        &mut svg,
                        24.0,
                        120.0,
                        98.0,
                        14.0,
                        contract.done,
                        contract.total,
                        style.objective,
                        false,
                        true,
                    );
                }
                Progress::Border => {
                    big(
                        &mut svg,
                        font,
                        84.0,
                        theme.get(Role::Value),
                        &contract.progress(),
                    );
                    small(
                        &mut svg,
                        font,
                        102.0,
                        sunk(&theme, style.label_color, 0.8),
                        "OBJECTIVES",
                    );
                }
            }
            if !pending {
                title_line(
                    &mut svg,
                    font,
                    TICKER_BASELINE,
                    hue,
                    &contract.title,
                    offset,
                );
            }
            progress_loop(style, contract, hue)
        }
        _ => Loop::None,
    };
    room.end(&mut svg);
    if pending {
        svg.raw("</g>");
        small(&mut svg, font, 120.0, hue, "UPDATING");
    }
    let drawn = if pending {
        Loop::Lap {
            track: sunk(&theme, hue, 0.3),
            lap: sunk(&theme, hue, 0.5),
            done: 1.0,
            chase: Some(bright(hue)),
        }
    } else {
        drawn
    };
    if style.frame {
        draw_loop(&mut svg, &drawn, motion);
    }
    if face.tinted {
        svg.dead_tint_for(face);
    }
    svg
}

fn progress_loop(style: &MissionStyle, contract: &Contract, hue: Rgb) -> Loop {
    let theme = Theme::current();
    match style.progress {
        Progress::Cells => Loop::Closed(sunk(&theme, hue, 0.45), 1.0),
        #[allow(clippy::cast_precision_loss)] // counts of objectives
        Progress::Border => Loop::Lap {
            track: sunk(&theme, hue, 0.3),
            lap: hue,
            done: if contract.total == 0 {
                0.0
            } else {
                contract.done as f32 / contract.total as f32
            },
            chase: None,
        },
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::Arc;

    use sc_telemetry_proto::v1::{ContractDetails, ContractObjective};
    use serde_json::json;

    use crate::tick::FlashPhase;

    fn tracked(revision: u32, done: u32, objective: Option<&str>) -> TrackedContract {
        TrackedContract {
            revision,
            details: Some(Arc::new(ContractDetails {
                contract_id: "haul".to_owned(),
                title: "Cargo Haul".to_owned(),
                giver_name: "Covalex".to_owned(),
                current_objective: objective.map(|text| ContractObjective {
                    text: text.to_owned(),
                }),
                objectives_completed: done,
                objectives_total: 5,
                ends_at_unix_ms: None,
            })),
            details_revision: revision,
        }
    }

    fn contract(view: &MissionView) -> &Contract {
        match view {
            MissionView::Tracked(contract) => contract,
            other => panic!("not a tracked contract: {other:?}"),
        }
    }

    #[test]
    fn a_completed_objective_flashes_for_two_seconds() {
        let mut missions = Missions::default();
        missions.observe(true, Some(&tracked(1, 2, Some("Pick up"))), 0, 0);
        let view = missions.observe(true, Some(&tracked(2, 3, Some("Deliver"))), 0, 10);
        assert_eq!(contract(&view).completed.as_deref(), Some("PICK UP"));
        let later = missions.observe(
            true,
            Some(&tracked(2, 3, Some("Deliver"))),
            0,
            10 + COMPLETE_TICKS,
        );
        assert_eq!(contract(&later).completed, None);
    }

    #[test]
    fn a_new_objective_types_after_its_banners_and_stays_fresh_until_typed_and_held() {
        let mut missions = Missions::default();
        let first = missions.observe(true, Some(&tracked(1, 0, Some("Pick up"))), 0, 0);
        assert_eq!(contract(&first).fresh, None);
        let next = missions.observe(true, Some(&tracked(2, 1, Some("Deliver"))), 0, 5);
        let banners = 2 * NOTICE_TICKS;
        assert_eq!(
            contract(&next).fresh,
            Some(Fresh {
                at: 5,
                typing: 5 + banners
            }),
            "OBJECTIVE COMPLETE and NEW OBJECTIVE first"
        );
        let end = 5 + banners + typing_ticks("DELIVER".len()) + FRESH_HOLD_TICKS;
        let held = missions.observe(true, Some(&tracked(2, 1, Some("Deliver"))), 0, end - 1);
        assert!(contract(&held).fresh.is_some());
        let later = missions.observe(true, Some(&tracked(2, 1, Some("Deliver"))), 0, end);
        assert_eq!(contract(&later).fresh, None);
    }

    #[test]
    fn a_new_contract_types_its_first_objective_once_its_banner_is_gone() {
        let mut missions = Missions::default();
        missions.observe(true, None, 0, 0);
        let view = missions.observe(true, Some(&tracked(1, 0, Some("Pick up"))), 0, 3);
        assert_eq!(
            contract(&view).fresh,
            Some(Fresh {
                at: 3,
                typing: 3 + NOTICE_TICKS
            })
        );
    }

    #[test]
    fn typing_reveals_in_proportion_and_long_text_still_finishes_in_time() {
        assert_eq!(typing_ticks(10), 5);
        assert_eq!(typing_ticks(500), TYPE_MAX_TICKS);
        assert_eq!(typed(10, 10, 0), 0);
        assert_eq!(typed(10, 10, 2), 4);
        assert_eq!(typed(10, 10, 5), 10);
        assert_eq!(typed(60, 500, TYPE_MAX_TICKS / 2), 30);
        assert_eq!(typed(60, 500, TYPE_MAX_TICKS), 60);
    }

    fn announced(missions: &mut Missions, tick: u64) -> Option<(Announce, String)> {
        missions
            .notice(tick)
            .map(|notice| (notice.kind, notice.text))
    }

    #[test]
    fn contract_and_objective_changes_are_announced_in_turn() {
        let mut missions = Missions::default();
        missions.observe(true, None, 0, 0);
        missions.observe(true, Some(&tracked(1, 0, Some("Deliver 0/2 SCU"))), 0, 1);
        assert_eq!(
            announced(&mut missions, 1),
            Some((Announce::Tracked, "CARGO HAUL".to_owned()))
        );
        missions.observe(true, Some(&tracked(2, 0, Some("Deliver 1/2 SCU"))), 0, 40);
        assert_eq!(
            announced(&mut missions, 40),
            Some((Announce::Progress, "DELIVER 1/2 SCU".to_owned()))
        );
        missions.observe(true, Some(&tracked(3, 1, Some("Return to base"))), 0, 80);
        assert_eq!(
            announced(&mut missions, 80).map(|(kind, _)| kind),
            Some(Announce::ObjectiveDone)
        );
        assert_eq!(
            announced(&mut missions, 80 + NOTICE_TICKS).map(|(kind, _)| kind),
            Some(Announce::NewObjective)
        );
        let mut last = tracked(4, 5, None);
        Arc::make_mut(last.details.as_mut().expect("details")).objectives_completed = 5;
        missions.observe(true, Some(&last), 0, 200);
        missions.observe(true, None, 0, 201);
        let kinds: Vec<Announce> = (0..4)
            .filter_map(|step| announced(&mut missions, 201 + step * NOTICE_TICKS))
            .map(|(kind, _)| kind)
            .collect();
        assert_eq!(kinds, [Announce::ObjectiveDone, Announce::Completed]);
    }

    #[test]
    fn a_count_inside_the_objective_text_does_not_flip_the_dial() {
        let mut missions = Missions::default();
        missions.observe(true, Some(&tracked(1, 0, Some("Deliver 0/2 SCU"))), 0, 0);
        let view = missions.observe(true, Some(&tracked(2, 0, Some("Deliver 1/2 SCU"))), 0, 5);
        assert_eq!(contract(&view).fresh, None);
    }

    #[test]
    fn a_contract_dropped_with_objectives_open_ended_and_the_first_one_seen_is_quiet() {
        let mut missions = Missions::default();
        missions.observe(true, Some(&tracked(1, 2, Some("Deliver"))), 0, 0);
        assert_eq!(announced(&mut missions, 0), None);
        missions.observe(true, None, 0, 1);
        assert_eq!(
            announced(&mut missions, 1).map(|(kind, _)| kind),
            Some(Announce::Untracked)
        );
    }

    #[test]
    fn the_countdown_runs_on_the_local_clock_and_stops_at_zero() {
        let mut missions = Missions::default();
        let mut timed = tracked(1, 0, None);
        Arc::make_mut(timed.details.as_mut().expect("details")).ends_at_unix_ms = Some(100_000);
        let view = missions.observe(true, Some(&timed), 13_500, 0);
        assert_eq!(contract(&view).left, Some(87));
        let over = missions.observe(true, Some(&timed), 200_000, 1);
        assert_eq!(contract(&over).left, Some(0));
        assert_eq!(countdown(87), "1:27");
        assert_eq!(countdown(3 * 3600 + 5 * 60 + 9), "3:05");
    }

    #[test]
    fn nothing_tracked_and_details_on_the_way_are_their_own_views() {
        let mut missions = Missions::default();
        assert_eq!(missions.observe(false, None, 0, 0), MissionView::NoData);
        assert_eq!(missions.observe(true, None, 0, 0), MissionView::None);
        let waiting = TrackedContract {
            revision: 4,
            details: None,
            details_revision: 0,
        };
        assert_eq!(
            missions.observe(true, Some(&waiting), 0, 0),
            MissionView::Updating { revision: 4 }
        );
        let mut stale = tracked(3, 1, Some("Deliver"));
        stale.revision = 4;
        assert_eq!(
            contract(&missions.observe(true, Some(&stale), 0, 1)).pending,
            Some(4)
        );
    }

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

    fn digest(view: &MissionView, tick: u64) -> String {
        let key = KeyInstance::new(crate::keys::MISSION, "DEVICE0", json!({}));
        render("k", &key, &ctx(tick), view, |_| false)
            .expect("paints")
            .digest
    }

    fn view(change: impl FnOnce(&mut Contract)) -> MissionView {
        let mut contract = Contract {
            title: "CARGO HAUL".to_owned(),
            done: 2,
            total: 5,
            ..Contract::default()
        };
        change(&mut contract);
        MissionView::Tracked(Box::new(contract))
    }

    #[test]
    fn every_picture_paints_and_only_the_moving_ones_move() {
        let still = [
            MissionView::NoData,
            MissionView::None,
            view(|_| {}),
            view(|c| c.left = Some(900)),
            view(|c| c.left = Some(0)),
            view(|c| c.done = 5),
            view(|c| c.total = 0),
            view(|c| c.completed = Some(String::new())),
        ];
        for shown in &still {
            assert_eq!(
                digest(shown, 1),
                digest(shown, 2),
                "{shown:?} should hold still"
            );
        }
        let moving = [
            MissionView::Updating { revision: 3 },
            view(|c| c.pending = Some(3)),
            view(|c| c.left = Some(60)),
            view(|c| c.title = "ESCORT CONVOY TO PORT OLISAR AND BACK".to_owned()),
        ];
        for shown in &moving {
            assert_ne!(digest(shown, 1), digest(shown, 3), "{shown:?} should move");
        }
    }

    #[test]
    fn the_critical_threshold_is_a_setting() {
        assert_eq!(critical_of(&json!({})), CRITICAL_SECONDS);
        assert_eq!(critical_of(&json!({ keys::CRITICAL: "30" })), 30);
        assert_eq!(
            picture(&view(|c| c.left = Some(100)), 120),
            Picture::Timed { critical: true }
        );
        assert_eq!(
            picture(&view(|c| c.left = Some(100)), 30),
            Picture::Timed { critical: false }
        );
    }

    #[test]
    fn a_press_does_nothing_unless_set() {
        assert_eq!(press_action(&json!({})), None);
        assert_eq!(press_action(&json!({ keys::PRESS: "none" })), None);
        assert_eq!(
            press_action(&json!({ keys::PRESS: "v_lights" })),
            Some("v_lights")
        );
    }

    #[test]
    fn a_contract_arriving_opens_and_one_leaving_folds_shut() {
        assert_eq!(Announce::Tracked.open(0), 0);
        assert_eq!(Announce::Tracked.open(OPENING_TICKS), 100);
        assert_eq!(Announce::Tracked.open(NOTICE_TICKS - 1), 100);
        for leaving in [Announce::Completed, Announce::Untracked] {
            assert_eq!(leaving.open(0), 100, "{leaving:?}");
            assert!(leaving.open(NOTICE_TICKS - 2) < 50, "{leaving:?}");
            assert!(!leaving.blinks(), "{leaving:?}");
        }
        assert!((0..NOTICE_TICKS).all(|age| Announce::Completed.filled(age)));
        assert!((0..NOTICE_TICKS).all(|age| !Announce::Untracked.filled(age)));
        assert!(!Announce::Tracked.filled(BLINK_TICKS));
    }

    fn drawn(shown: &MissionView, size: &str) -> String {
        let style = MissionStyle::from_settings(&json!({ "label_size": size }));
        let face = Face::from_settings(&json!({}), false, FaceKind::Drawn);
        drawing(&style, &face, shown, 1)
            .finish()
            .as_str()
            .to_owned()
    }

    #[test]
    fn mission_label_obeys_an_explicit_size() {
        for (size, nominal) in [("s", 16.0), ("m", 20.0), ("l", 26.0), ("xl", 32.0)] {
            let document = drawn(&view(|_| {}), size);
            assert_eq!(label::size_of(&document, "MISSION"), nominal, "{size}");
        }
    }

    #[test]
    fn mission_auto_label_is_centred_on_the_spot_row() {
        let document = drawn(&view(|_| {}), "");
        let (baseline, size) = label::at_centre(&document, "MISSION");
        assert!(size > 20.0, "{size}");
        assert!(
            (baseline - label::spot_baseline(size)).abs() < 0.06,
            "{baseline}"
        );
    }

    #[test]
    fn a_label_that_would_shrink_centres_in_the_free_span() {
        let style = MissionStyle::from_settings(&json!({}));
        let tag = fit::fit_in("2/5", Slot::new(48.0, 18.0, 11.0), style.font, false);
        let free = HEAD_RIGHT - style.font.width(&tag.text, tag.size) - 6.0;
        label::assert_in_free_span(&drawn(&view(|c| c.left = Some(900)), ""), "MISSION", free);
    }

    #[test]
    fn mission_xl_label_clears_the_body() {
        for shown in [
            MissionView::NoData,
            MissionView::None,
            MissionView::Updating { revision: 3 },
            view(|_| {}),
            view(|c| c.pending = Some(3)),
            view(|c| c.left = Some(900)),
            view(|c| c.left = Some(60)),
            view(|c| c.left = Some(0)),
            view(|c| c.done = 5),
            view(|c| c.total = 0),
            view(|c| c.completed = Some(String::new())),
        ] {
            label::assert_clear(&drawn(&shown, "xl"), "MISSION");
        }
    }
}
