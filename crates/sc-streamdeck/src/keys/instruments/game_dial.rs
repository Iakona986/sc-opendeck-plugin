//! The Game dial: the session's state (STATE), its frame rate over a window (PERF), where the frame
//! time goes (LOAD) and the link to the game server (NET).

use serde_json::Value as Json;

use crate::keys::encoder::{Effect, Gesture, Ignored};
use crate::keys::game::{
    bit_rate, is_low, load_scale, low_of, phase_word, slowest, sparkline, spread, thread_times,
    Link, Phase, Watch,
};
use crate::keys::quantum_drive::{self, MOTION_STEPS};
use crate::keys::KeyInstance;
use crate::outbound::KeyUpdate;
use crate::render::fit::Slot;
use crate::render::svg::{n, Anchor, Svg};
use crate::style::{self, Rgb, Role, Theme};
use crate::tick::RenderContext;

use super::navigation::{
    big, centred, fitted, label, look_of, pill, word_width, FOOTER, HEADER, LEFT, RIGHT, SMALL,
    TAB_H, TAB_TEXT, TAB_TOP,
};
use super::paint::Ink;
use super::{publish, segment, side_bars, BarMotion, Marks};

pub mod keys {
    pub const START: &str = "gmd_start";
    pub const LOW_FPS: &str = crate::keys::game::keys::LOW_FPS;
    pub const LOW_SECONDS: &str = crate::keys::game::keys::LOW_SECONDS;
}

/// The PERF windows a turn steps through, in seconds; the dial opens on the middle one.
pub const WINDOWS: [u32; 3] = [10, 60, 300];

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub enum Tab {
    #[default]
    State,
    Perf,
    Load,
    Net,
}

impl Tab {
    fn next(self) -> Self {
        match self {
            Tab::State => Tab::Perf,
            Tab::Perf => Tab::Load,
            Tab::Load => Tab::Net,
            Tab::Net => Tab::State,
        }
    }

    /// The tabs that plot a window of samples, which a turn steps and a touch resets.
    fn plots(self) -> bool {
        matches!(self, Tab::Perf | Tab::Net)
    }
}

/// What a dial has been pushed, turned and touched to, per context.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub struct GameDial {
    /// `None` until a gesture picks a tab: the dial shows its start tab.
    tab: Option<Tab>,
    /// Steps from the middle window.
    window: i8,
    /// The pass min and max were last reset on.
    reset: u64,
    /// The frame time leads instead of the frame rate.
    ms_first: bool,
}

impl GameDial {
    fn window(self) -> u32 {
        let index = (1 + i32::from(self.window)).clamp(0, 2);
        WINDOWS[usize::try_from(index).unwrap_or(1)]
    }
}

fn start_of(settings: &Json) -> Tab {
    match style::text(settings, keys::START) {
        Some("perf") => Tab::Perf,
        Some("load") => Tab::Load,
        Some("net") => Tab::Net,
        _ => Tab::State,
    }
}

/// The settings that change the dial's picture.
#[derive(Clone, Copy, Debug, PartialEq, Hash)]
pub struct GameDialStyle {
    pub start: Tab,
    low: (u32, u32),
}

impl GameDialStyle {
    #[must_use]
    pub fn from_settings(settings: &Json) -> Self {
        let (threshold, seconds) = low_of(settings);
        Self {
            start: start_of(settings),
            low: (threshold.to_bits(), seconds.to_bits()),
        }
    }

    fn low(self) -> (f32, f32) {
        (f32::from_bits(self.low.0), f32::from_bits(self.low.1))
    }
}

/// Each tab's word and width, left to right.
const TABS: [(Tab, &str, f32); 4] = [
    (Tab::State, "STATE", 40.0),
    (Tab::Perf, "PERF", 34.0),
    (Tab::Load, "LOAD", 34.0),
    (Tab::Net, "NET", 28.0),
];
const TAB_GAP: f32 = 3.0;

/// Each tab and its left and right edges, packed against the right of the strip.
fn tabs() -> [(Tab, f32, f32); 4] {
    let mut right = RIGHT;
    let mut placed = TABS.map(|(tab, _, _)| (tab, 0.0, 0.0));
    for (index, (tab, _, width)) in TABS.iter().enumerate().rev() {
        placed[index] = (*tab, right - width, right);
        right -= width + TAB_GAP;
    }
    placed
}

/// A push steps to the next tab. On PERF and NET a turn steps the window and a touch resets min and
/// max; on PERF a long push swaps which number leads.
pub fn apply(
    dial: &mut GameDial,
    gesture: Gesture,
    settings: &Json,
    tick: u64,
    tap: Option<[u32; 2]>,
) -> Effect {
    let before = *dial;
    let shown = dial.tab.unwrap_or_else(|| start_of(settings));
    match gesture {
        Gesture::Rotate(ticks) if shown.plots() => {
            let to = (i32::from(dial.window) + ticks).clamp(-1, 1);
            dial.window = i8::try_from(to).unwrap_or(0);
        }
        Gesture::Rotate(_) | Gesture::Press => {}
        Gesture::Release => dial.tab = Some(shown.next()),
        Gesture::Hold if shown == Tab::Perf => dial.ms_first = !dial.ms_first,
        Gesture::Hold => {}
        Gesture::LongTouch => *dial = GameDial::default(),
        Gesture::Tap => {
            #[allow(clippy::cast_precision_loss)] // a point on a 200x100 segment
            let on_tab = tap
                .filter(|[_, y]| (*y as f32) <= TAB_TOP + TAB_H + 4.0)
                .and_then(|[x, _]| {
                    tabs()
                        .into_iter()
                        .find(|(_, left, right)| (left - 3.0..=right + 3.0).contains(&(x as f32)))
                        .map(|(tab, _, _)| tab)
                });
            match on_tab {
                Some(tab) => dial.tab = Some(tab),
                None if shown.plots() => dial.reset = tick,
                None => dial.tab = Some(shown.next()),
            }
        }
    }
    if *dial == before {
        Effect::Ignored(Ignored::NoMovement)
    } else {
        Effect::Moved
    }
}

#[must_use]
pub fn render(
    context: &str,
    key: &KeyInstance,
    ctx: &RenderContext<'_>,
    dial: GameDial,
    watch: &Watch,
    already_showing: impl FnOnce(&str) -> bool,
) -> Option<KeyUpdate> {
    let look = look_of(&key.settings);
    let style = GameDialStyle::from_settings(&key.settings);
    let link = watch.link(ctx);
    let shown = dial.tab.unwrap_or(style.start);
    #[allow(clippy::cast_precision_loss)] // below MOTION_STEPS
    let motion = (ctx.tick % MOTION_STEPS) as f32 / MOTION_STEPS as f32;
    #[allow(clippy::cast_precision_loss)] // a slow breath, in steps
    let breathing = quantum_drive::breath(
        (ctx.tick % (2 * quantum_drive::BREATH_TICKS)) as f32
            / (2 * quantum_drive::BREATH_TICKS) as f32,
    );
    let stale = matches!(link, Link::Stale(_));
    let live = !matches!(link, Link::None(_));
    // The stale page is the dial's own, so the shared stale shrink and bar stay off.
    let document = segment(&look, live, false, |svg, ink| {
        let page = Page {
            ink,
            watch,
            dial,
            style,
            motion,
            breathing,
        };
        match link {
            Link::None(seen) => page.no_link(svg, seen),
            Link::Stale(since) => {
                page.stale(svg, since);
                draw_tabs(svg, ink, shown);
            }
            Link::Live => {
                match shown {
                    Tab::State => page.state(svg),
                    Tab::Perf => page.perf(svg),
                    Tab::Load => page.load(svg),
                    Tab::Net => page.net(svg),
                }
                draw_tabs(svg, ink, shown);
            }
        }
    });
    let digest = format!(
        "gamedial{:x}\u{1f}{}",
        style::hash_of(&document.as_str()),
        u8::from(stale)
    );
    if already_showing(&digest) {
        return None;
    }
    publish(context, key, digest, &document, Marks::default())
}

fn draw_tabs(svg: &mut Svg, ink: &Ink, shown: Tab) {
    for ((which, left, right), (_, word, _)) in tabs().into_iter().zip(TABS) {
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

fn header_room() -> f32 {
    tabs()[0].1 - 6.0
}

struct Page<'a> {
    ink: &'a Ink,
    watch: &'a Watch,
    dial: GameDial,
    style: GameDialStyle,
    motion: f32,
    breathing: f32,
}

impl Page<'_> {
    fn chase(&self) -> BarMotion {
        BarMotion::chase(self.motion)
    }

    fn quiet(&self) -> Rgb {
        self.ink.faded(self.ink.label, 0.85)
    }

    fn title(&self, svg: &mut Svg, text: &str) {
        fitted(
            svg,
            self.ink,
            LEFT,
            HEADER,
            Slot::new(header_room() - LEFT, SMALL, 8.0),
            self.ink.label,
            Anchor::Start,
            text,
        );
    }

    fn dot(&self, svg: &mut Svg, x: f32, y: f32, filled: bool) {
        let color = self.ink.accent;
        if filled {
            svg.raw(&format!(
                r#"<circle cx="{}" cy="{}" r="6" fill="{color}"/>"#,
                n(x),
                n(y)
            ));
        } else {
            svg.raw(&format!(
                r#"<circle cx="{}" cy="{}" r="5" fill="none" stroke="{color}" stroke-width="2"/>"#,
                n(x),
                n(y)
            ));
        }
    }

    fn state(&self, svg: &mut Svg) {
        let theme = Theme::current();
        let ink = self.ink;
        let watch = self.watch;
        let phase = watch.phase();
        self.title(svg, "GAME");
        let middle = 37.0;
        let word_x = match phase {
            Phase::Paused => {
                for x in [LEFT, LEFT + 7.0] {
                    svg.rect(
                        x,
                        middle - 8.0,
                        5.0,
                        16.0,
                        1.0,
                        &ink.accent.to_string(),
                        1.0,
                    );
                }
                LEFT + 18.0
            }
            Phase::Loading => LEFT,
            _ => {
                self.dot(svg, LEFT + 6.0, middle, true);
                LEFT + 18.0
            }
        };
        big(
            svg,
            ink,
            word_x,
            centred(ink, 18.0, middle),
            Slot::new(LEFT + 104.0 - word_x, 18.0, 10.0),
            if phase == Phase::FrontEnd {
                ink.accent
            } else {
                ink.value
            },
            Anchor::Start,
            phase_word(phase),
        );
        let quiet = self.quiet();
        let (shard, shard_color) = if watch.debug_off() {
            ("DEBUG OFF", quiet)
        } else {
            watch
                .shard()
                .map_or(("--", quiet), |name| (name, ink.value))
        };
        fitted(
            svg,
            ink,
            RIGHT,
            centred(ink, 15.0, middle),
            Slot::new(RIGHT - LEFT - 112.0, 15.0, 9.0),
            shard_color,
            Anchor::End,
            shard,
        );
        let (threshold, seconds) = self.style.low();
        let low = is_low(watch, threshold, seconds).is_some();
        let fps_color = if low {
            theme.get(Role::Danger)
        } else {
            ink.value
        };
        let fps = watch
            .fps()
            .map_or_else(|| "--".to_owned(), |fps| fps.to_string());
        #[allow(clippy::cast_possible_truncation)] // a server frame rate
        let server = watch.debug().and_then(|debug| debug.server).map_or_else(
            || "--".to_owned(),
            |server| (server.fps.round() as i64).to_string(),
        );
        for (anchor, x, number, color, unit) in [
            (Anchor::Start, LEFT, &fps, fps_color, "FPS"),
            (Anchor::End, RIGHT, &server, ink.value, "SERVER FPS"),
        ] {
            big(
                svg,
                ink,
                x,
                79.0,
                Slot::new(84.0, 32.0, 14.0),
                if number == "--" { quiet } else { color },
                anchor,
                number,
            );
            label(svg, ink, x, 94.0, SMALL, ink.accent, anchor, unit);
        }
        if low {
            side_bars(
                svg,
                theme.get(Role::Danger),
                BarMotion::Solid(0.4 + 0.6 * self.breathing),
            );
            return;
        }
        match phase {
            Phase::Paused => side_bars(
                svg,
                ink.accent,
                BarMotion::Solid(0.3 + 0.6 * self.breathing),
            ),
            Phase::Loading => side_bars(svg, ink.accent, self.chase()),
            _ => {}
        }
    }

    /// Why the numbers are missing, when they are: a menu, or the debug statistics off.
    fn absent(&self) -> Option<&'static str> {
        let phase = self.watch.phase();
        if !phase.measures() {
            Some(phase_word(phase))
        } else if self.watch.debug_off() {
            Some("DEBUG INFO OFF")
        } else {
            None
        }
    }

    fn window_title(&self, svg: &mut Svg) {
        let window = self.dial.window();
        self.title(
            svg,
            &if window > 60 && window.is_multiple_of(60) {
                format!("{} MIN", window / 60)
            } else {
                format!("{window} S")
            },
        );
    }

    fn footer(&self, svg: &mut Svg, color: Rgb, text: &str) {
        fitted(
            svg,
            self.ink,
            LEFT,
            FOOTER,
            Slot::new(RIGHT - LEFT, SMALL, 8.0),
            color,
            Anchor::Start,
            text,
        );
    }

    fn load(&self, svg: &mut Svg) {
        let ink = self.ink;
        let debug = self.watch.debug();
        self.title(
            svg,
            &self
                .watch
                .ms()
                .map_or_else(|| "LOAD".to_owned(), |ms| format!("{ms:.1} MS")),
        );
        let rows = thread_times(debug);
        let scale = load_scale(debug);
        let lead = slowest(&rows);
        let (bar_left, bar_right) = (62.0, RIGHT - 42.0);
        for (index, (name, value)) in rows.iter().enumerate() {
            #[allow(clippy::cast_precision_loss)] // three rows
            let baseline = 40.0 + index as f32 * 19.0;
            let leads = lead == Some(index);
            label(
                svg,
                ink,
                LEFT,
                baseline,
                13.0,
                if leads { ink.accent } else { self.quiet() },
                Anchor::Start,
                name,
            );
            let width = bar_right - bar_left;
            svg.rect(
                bar_left,
                baseline - 8.0,
                width,
                7.0,
                2.0,
                &ink.faded(ink.accent, 0.25).to_string(),
                1.0,
            );
            if let Some(ms) = value.filter(|_| scale > 0.0) {
                let color = if leads {
                    ink.accent
                } else {
                    ink.faded(ink.accent, 0.6)
                };
                svg.rect(
                    bar_left,
                    baseline - 8.0,
                    (ms / scale).clamp(0.0, 1.0) * width,
                    7.0,
                    2.0,
                    &color.to_string(),
                    1.0,
                );
            }
            fitted(
                svg,
                ink,
                RIGHT,
                baseline,
                Slot::new(36.0, 15.0, 9.0),
                if value.is_some() {
                    ink.value
                } else {
                    self.quiet()
                },
                Anchor::End,
                &value.map_or_else(|| "--".to_owned(), |ms| format!("{ms:.1}")),
            );
        }
        let vram = debug.and_then(|debug| debug.vram);
        let footer = match (self.absent(), vram) {
            (Some(why), _) => why.to_owned(),
            (None, Some(vram)) if vram.budget_mb > 0 => format!(
                "VRAM {:.1} / {:.1} GB",
                f64::from(vram.used_mb) / 1024.0,
                f64::from(vram.budget_mb) / 1024.0
            ),
            (None, Some(vram)) => format!("VRAM {:.1} GB", f64::from(vram.used_mb) / 1024.0),
            (None, None) => "VRAM --".to_owned(),
        };
        self.footer(svg, self.quiet(), &footer);
    }

    fn net(&self, svg: &mut Svg) {
        let ink = self.ink;
        let debug = self.watch.debug();
        let network = debug.and_then(|debug| debug.network);
        let server = debug.and_then(|debug| debug.server);
        self.window_title(svg);
        #[allow(clippy::cast_possible_truncation)] // a ping and a frame rate
        let (ping, server_fps) = (
            network.map_or_else(
                || "--".to_owned(),
                |network| (network.ping_ms.round() as i64).to_string(),
            ),
            server.map_or_else(
                || "--".to_owned(),
                |server| (server.fps.round() as i64).to_string(),
            ),
        );
        big(
            svg,
            ink,
            LEFT,
            52.0,
            Slot::new(84.0, 32.0, 14.0),
            ink.value,
            Anchor::Start,
            &ping,
        );
        let width = word_width(ink.font, &ping, 32.0).min(84.0);
        label(
            svg,
            ink,
            LEFT + width + 6.0,
            52.0,
            SMALL,
            ink.accent,
            Anchor::Start,
            "MS PING",
        );
        big(
            svg,
            ink,
            RIGHT,
            48.0,
            Slot::new(70.0, 24.0, 12.0),
            ink.value,
            Anchor::End,
            &server_fps,
        );
        label(
            svg,
            ink,
            RIGHT,
            63.0,
            SMALL,
            ink.accent,
            Anchor::End,
            "SERVER FPS",
        );
        let values: Vec<f32> = self
            .watch
            .window(self.dial.window(), self.dial.reset)
            .filter_map(|sample| sample.ping)
            .collect();
        sparkline(svg, &values, (LEFT, 66.0, RIGHT, 84.0), ink.accent);
        let footer = match (self.absent(), network) {
            (Some(why), _) => why.to_owned(),
            (None, Some(network)) => format!(
                "LOSS {:.1}%  IN {}  OUT {}",
                network.packet_loss_percent,
                bit_rate(network.bits_per_second_in),
                bit_rate(network.bits_per_second_out)
            ),
            (None, None) => "NOT ON A SERVER".to_owned(),
        };
        self.footer(svg, self.quiet(), &footer);
    }

    fn perf(&self, svg: &mut Svg) {
        let theme = Theme::current();
        let ink = self.ink;
        let watch = self.watch;
        let window = self.dial.window();
        let (threshold, seconds) = self.style.low();
        let low = is_low(watch, threshold, seconds);
        let (value, unit) = if low.is_some() {
            (
                theme.get(Role::Danger),
                theme.get(Role::Danger).mix(theme.get(Role::Face), 0.2),
            )
        } else {
            (ink.value, ink.accent)
        };
        self.window_title(svg);
        let fps = watch
            .fps()
            .map_or_else(|| "--".to_owned(), |fps| fps.to_string());
        let ms = watch
            .ms()
            .map_or_else(|| "--".to_owned(), |ms| format!("{ms:.1}"));
        let (first, first_unit, second, second_unit) = if self.dial.ms_first {
            (ms.as_str(), "MS", fps.as_str(), "FPS")
        } else {
            (fps.as_str(), "FPS", ms.as_str(), "MS")
        };
        big(
            svg,
            ink,
            LEFT,
            52.0,
            Slot::new(84.0, 32.0, 14.0),
            value,
            Anchor::Start,
            first,
        );
        let width = word_width(ink.font, first, 32.0).min(84.0);
        label(
            svg,
            ink,
            LEFT + width + 6.0,
            52.0,
            SMALL,
            unit,
            Anchor::Start,
            first_unit,
        );
        big(
            svg,
            ink,
            RIGHT,
            48.0,
            Slot::new(70.0, 24.0, 12.0),
            value,
            Anchor::End,
            second,
        );
        label(svg, ink, RIGHT, 63.0, SMALL, unit, Anchor::End, second_unit);
        let since = self.dial.reset;
        let values: Vec<f32> = watch
            .window(window, since)
            .map(|sample| sample.fps)
            .collect();
        let trace = if low.is_some() {
            theme.get(Role::Danger)
        } else {
            ink.accent
        };
        sparkline(svg, &values, (LEFT, 66.0, RIGHT, 84.0), trace);
        let footer = if let Some(why) = self.absent() {
            why.to_owned()
        } else if let Some(run) = low {
            #[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)] // a few minutes
            let threshold = threshold.round() as u32;
            format!("BELOW {threshold} FOR {} S", run.as_secs())
        } else if let Some((low_fps, high, average)) = spread(watch.window(window, since)) {
            format!("MIN {low_fps}  MAX {high}  AVG {average}")
        } else {
            "--".to_owned()
        };
        let footer_color = if low.is_some() {
            theme.get(Role::Danger)
        } else {
            self.quiet()
        };
        self.footer(svg, footer_color, &footer);
        if low.is_some() {
            side_bars(
                svg,
                theme.get(Role::Danger),
                BarMotion::Solid(0.4 + 0.6 * self.breathing),
            );
        }
    }

    fn stale(&self, svg: &mut Svg, since: u32) {
        let theme = Theme::current();
        let ink = self.ink;
        self.title(svg, "GAME");
        let (left, top, width, height) = (LEFT, 27.0, 66.0, 22.0);
        svg.rect(
            left,
            top,
            width,
            height,
            3.0,
            &ink.faded(ink.accent, 0.6).to_string(),
            1.0,
        );
        label(
            svg,
            ink,
            left + width / 2.0,
            centred(ink, 16.0, top + height / 2.0),
            16.0,
            theme.get(Role::Face),
            Anchor::Middle,
            "STALE",
        );
        fitted(
            svg,
            ink,
            left + width + 8.0,
            centred(ink, 13.0, top + height / 2.0),
            Slot::new(RIGHT - left - width - 8.0, 13.0, 8.0),
            self.quiet(),
            Anchor::Start,
            &format!("NO DATA FOR {since} S"),
        );
        let dim = ink.faded(ink.value, 0.45);
        let fps = self.watch.fps().map_or_else(
            || phase_word(self.watch.phase()).to_owned(),
            |fps| fps.to_string(),
        );
        big(
            svg,
            ink,
            LEFT,
            78.0,
            Slot::new(90.0, 28.0, 12.0),
            dim,
            Anchor::Start,
            &fps,
        );
        if self.watch.fps().is_some() {
            let width = word_width(ink.font, &fps, 28.0).min(90.0);
            label(
                svg,
                ink,
                LEFT + width + 6.0,
                78.0,
                SMALL,
                ink.faded(ink.accent, 0.5),
                Anchor::Start,
                "FPS",
            );
        }
        if let Some(ms) = self.watch.ms() {
            big(
                svg,
                ink,
                RIGHT,
                76.0,
                Slot::new(60.0, 22.0, 10.0),
                dim,
                Anchor::End,
                &format!("{ms:.1}"),
            );
            label(
                svg,
                ink,
                RIGHT,
                90.0,
                SMALL,
                ink.faded(ink.accent, 0.5),
                Anchor::End,
                "MS",
            );
        }
        label(
            svg,
            ink,
            LEFT,
            FOOTER,
            SMALL,
            self.quiet(),
            Anchor::Start,
            "LAST VALUES",
        );
    }

    fn no_link(&self, svg: &mut Svg, seen: Option<i64>) {
        let ink = self.ink;
        self.title(svg, "GAME");
        self.dot(svg, LEFT + 6.0, 41.0, false);
        big(
            svg,
            ink,
            LEFT + 20.0,
            centred(ink, 26.0, 41.0),
            Slot::new(RIGHT - LEFT - 20.0, 26.0, 12.0),
            ink.value,
            Anchor::Start,
            "NO LINK",
        );
        label(
            svg,
            ink,
            LEFT,
            72.0,
            15.0,
            self.quiet(),
            Anchor::Start,
            "NOT CONNECTED",
        );
        if let Some(text) = seen.and_then(local_time) {
            label(
                svg,
                ink,
                LEFT,
                92.0,
                15.0,
                self.quiet(),
                Anchor::Start,
                &format!("LAST SEEN {text}"),
            );
        }
        side_bars(svg, ink.faded(ink.accent, 0.6), BarMotion::Dotted);
    }
}

/// A Unix time in milliseconds as the PC's local clock reads it.
fn local_time(unix_ms: i64) -> Option<String> {
    use chrono::TimeZone as _;
    chrono::Local
        .timestamp_millis_opt(unix_ms)
        .single()
        .map(|time| time.format("%H:%M:%S").to_string())
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn game_loading_draws_side_bars() {
        use sc_telemetry_proto::v1::{GameFrame, GameState, TelemetryStreamResponse};
        let frame = TelemetryStreamResponse {
            game: Some(GameFrame {
                state: GameState::Loading as i32,
                ..GameFrame::default()
            }),
            ..TelemetryStreamResponse::default()
        };
        let mut watch = Watch::default();
        watch.observe(Some(&frame), true, false, std::time::Instant::now(), 0, 1);
        let look = look_of(&json!({}));
        let ink = Ink::new(&look, true);
        let page = Page {
            ink: &ink,
            watch: &watch,
            dial: GameDial::default(),
            style: GameDialStyle::from_settings(&json!({})),
            motion: 0.5,
            breathing: 1.0,
        };
        let mut svg = Svg::new();
        page.state(&mut svg);
        let text = svg.finish().as_str().to_owned();
        assert!(text.contains(&format!(
            r#"<path d="M1.5 6V94M198.5 6V94" fill="none" stroke="{}""#,
            ink.accent
        )));
        assert!(text.contains(r#"stroke-dasharray="10 7""#));
        assert!(text.contains(r#"<path d="M1.5 6V94M198.5 6V94""#));
    }

    #[test]
    fn a_push_steps_the_tabs_and_perf_takes_the_turn_touch_and_long_push() {
        let settings = json!({});
        let mut dial = GameDial::default();
        assert_eq!(
            apply(&mut dial, Gesture::Rotate(1), &settings, 1, None),
            Effect::Ignored(Ignored::NoMovement)
        );
        apply(&mut dial, Gesture::Release, &settings, 1, None);
        assert_eq!(dial.tab, Some(Tab::Perf));
        assert_eq!(dial.window(), 60);
        apply(&mut dial, Gesture::Rotate(3), &settings, 1, None);
        assert_eq!(dial.window(), 300);
        apply(&mut dial, Gesture::Rotate(-5), &settings, 1, None);
        assert_eq!(dial.window(), 10);
        apply(&mut dial, Gesture::Tap, &settings, 42, Some([60, 60]));
        assert_eq!(dial.reset, 42);
        apply(&mut dial, Gesture::Hold, &settings, 43, None);
        assert!(dial.ms_first);
        let (_, left, right) = tabs()[0];
        #[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)] // on the strip
        let x = ((left + right) / 2.0) as u32;
        apply(&mut dial, Gesture::Tap, &settings, 44, Some([x, 8]));
        assert_eq!(dial.tab, Some(Tab::State));
    }

    #[test]
    fn the_start_tab_is_a_setting() {
        let mut dial = GameDial::default();
        apply(
            &mut dial,
            Gesture::Release,
            &json!({ "gmd_start": "perf" }),
            1,
            None,
        );
        assert_eq!(dial.tab, Some(Tab::Load));
    }

    #[test]
    fn last_seen_reads_as_a_clock() {
        let text = local_time(1_700_000_000_000).expect("a valid time");
        assert_eq!(text.len(), 8);
        assert_eq!(text.matches(':').count(), 2);
    }

    #[test]
    fn every_page_draws_its_own_picture() {
        use crate::tick::FlashPhase;
        use sc_telemetry_proto::v1::{
            GameDebugInfo, GameFrame, GameState, NetworkStats, TelemetryStreamResponse, VideoMemory,
        };
        let key = KeyInstance::new(crate::keys::ENCODER_GAME, "DEVICE0", json!({}));
        let mut seen = std::collections::HashSet::new();
        for (state, menu) in [
            (GameState::InGame, false),
            (GameState::InGame, true),
            (GameState::Loading, false),
            (GameState::FrontEnd, false),
        ] {
            let frame = TelemetryStreamResponse {
                game: Some(GameFrame {
                    state: state as i32,
                    menu_open: menu,
                    game_mode: "SC_Default".to_owned(),
                    debug: Some(GameDebugInfo {
                        fps: 72.0,
                        frame_time_ms: 13.9,
                        main_thread_ms: 8.0,
                        render_thread_ms: 6.0,
                        gpu_ms: Some(12.0),
                        vram: Some(VideoMemory {
                            used_mb: 6300,
                            budget_mb: 8192,
                        }),
                        network: Some(NetworkStats {
                            ping_ms: 38.0,
                            ..NetworkStats::default()
                        }),
                        ..GameDebugInfo::default()
                    }),
                }),
                ..TelemetryStreamResponse::default()
            };
            let mut watch = Watch::default();
            watch.observe(Some(&frame), true, false, std::time::Instant::now(), 0, 1);
            for tab in [Tab::State, Tab::Perf, Tab::Load, Tab::Net] {
                let dial = GameDial {
                    tab: Some(tab),
                    ..GameDial::default()
                };
                let ctx = RenderContext {
                    frame: Some(&frame),
                    phase: FlashPhase::at(0),
                    stale: false,
                    live: true,
                    dead: false,
                    tick: 0,
                    must_draw: false,
                };
                let update = render("c", &key, &ctx, dial, &watch, |_| false).expect("draws");
                let repeat = tab != Tab::State && state != GameState::InGame;
                assert!(
                    seen.insert(update.digest) || repeat,
                    "{state:?} {menu} {tab:?}"
                );
            }
        }
    }
}
