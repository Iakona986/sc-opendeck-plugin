//! What the Game key and the Game dial share: the session's state, mode and frame rate.
//!
//! The frame rate, thread times, video memory and network come from the game's debug statistics,
//! sent only while `server.game.telemetry.debug.displayinfo` is on and refreshed once a second.

use std::collections::VecDeque;
use std::time::{Duration, Instant};

use sc_telemetry_proto::v1::{GameDebugInfo, GameState, TelemetryStreamResponse};
use serde_json::Value as Json;

use crate::render::svg::{n, Svg};
use crate::stale::STALE_AFTER;
use crate::style::{self, Rgb};
use crate::tick::RenderContext;

pub mod key;

pub mod keys {
    pub const WINDOW: &str = "gm_window";
    pub const LOW_FPS: &str = "gm_low_fps";
    pub const LOW_SECONDS: &str = "gm_low_secs";
    pub const FRAME: &str = "gm_frame";
    pub const COLOR: &str = "gm_color";
}

/// Below this many frames a second for `LOW_SECONDS`, the frame rate reads LOW.
pub const LOW_FPS: f32 = 30.0;
pub const LOW_SECONDS: f32 = 3.0;
/// The key's FPS history window in seconds unless it sets its own.
pub const WINDOW_SECONDS: u32 = 30;
/// One FPS sample per this long; five minutes of them are kept.
pub const SAMPLE_EVERY: Duration = Duration::from_millis(250);
const SAMPLES: usize = 1200;
/// The smoothing on top of the game's own average, as a time constant.
const SMOOTHING: f32 = 0.5;

/// Where the session is, from the link down to the pause menu.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub enum Phase {
    #[default]
    Unknown,
    FrontEnd,
    Loading,
    Paused,
    InGame,
}

impl Phase {
    /// Whether frame rates mean anything: not in a menu or a loading screen.
    #[must_use]
    pub fn measures(self) -> bool {
        matches!(self, Phase::InGame | Phase::Unknown)
    }
}

/// The link to the game's telemetry stream.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Link {
    Live,
    /// Connected but the frames stopped, this many whole seconds ago.
    Stale(u32),
    /// Not connected; the wall-clock time of the last frame seen, in Unix milliseconds.
    None(Option<i64>),
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Sample {
    /// The pass it was taken on, so a dial can drop samples from before its reset.
    pub tick: u64,
    pub fps: f32,
    /// Round trip to the game server, in milliseconds; `None` while not connected to one.
    pub ping: Option<f32>,
}

/// The session as the last live frame left it, the smoothed frame rate and its history.
#[derive(Debug, Default)]
pub struct Watch {
    phase: Phase,
    mode: String,
    /// The last frame carried debug statistics.
    debugging: bool,
    debug: Option<GameDebugInfo>,
    fps: Option<f32>,
    ms: Option<f32>,
    smoothed_at: Option<Instant>,
    samples: VecDeque<Sample>,
    sampled: Option<Instant>,
    stale_since: Option<Instant>,
    last_seen_ms: Option<i64>,
    now: Option<Instant>,
}

/// `game_mode` as the deck prints it: upper case, underscores to spaces, "--" when empty.
#[must_use]
pub fn mode_text(raw: &str) -> String {
    let text = raw.trim().replace('_', " ").to_uppercase();
    if text.is_empty() {
        "--".to_owned()
    } else {
        text
    }
}

impl Watch {
    pub fn observe(
        &mut self,
        frame: Option<&TelemetryStreamResponse>,
        live: bool,
        stale: bool,
        now: Instant,
        now_ms: i64,
        tick: u64,
    ) {
        self.now = Some(now);
        if !live {
            self.stale_since = None;
            return;
        }
        if stale {
            self.stale_since.get_or_insert(now);
            return;
        }
        self.stale_since = None;
        let Some(game) = frame.and_then(|frame| frame.game.as_ref()) else {
            return;
        };
        self.last_seen_ms = Some(now_ms);
        self.phase = match GameState::try_from(game.state) {
            Ok(GameState::FrontEnd) => Phase::FrontEnd,
            Ok(GameState::Loading) => Phase::Loading,
            Ok(GameState::InGame) if game.menu_open => Phase::Paused,
            Ok(GameState::InGame) => Phase::InGame,
            _ => Phase::Unknown,
        };
        self.mode = mode_text(&game.game_mode);
        self.debugging = game.debug.is_some();
        let measures = self.phase.measures();
        // clone: the frame is shared; the statistics outlive it.
        self.debug = game
            .debug
            .as_ref()
            .filter(|debug| measures && debug.fps.is_finite() && debug.fps > 0.0)
            .cloned();
        let Some(performance) = self.debug.as_ref() else {
            self.fps = None;
            self.ms = None;
            self.smoothed_at = None;
            return;
        };
        let weight = self.smoothed_at.map_or(1.0, |at| {
            let elapsed = now.duration_since(at).as_secs_f32();
            elapsed / (SMOOTHING + elapsed)
        });
        let ease = |old: Option<f32>, new: f32| old.map_or(new, |old| old + (new - old) * weight);
        self.fps = Some(ease(self.fps, performance.fps));
        self.ms = Some(ease(self.ms, performance.frame_time_ms));
        self.smoothed_at = Some(now);
        if self
            .sampled
            .is_none_or(|at| now.duration_since(at) >= SAMPLE_EVERY)
        {
            self.sampled = Some(now);
            self.samples.push_back(Sample {
                tick,
                fps: performance.fps,
                ping: performance.network.map(|network| network.ping_ms),
            });
            while self.samples.len() > SAMPLES {
                self.samples.pop_front();
            }
        }
    }

    /// The link as a key reads it from its render context.
    #[must_use]
    pub fn link(&self, ctx: &RenderContext<'_>) -> Link {
        if !ctx.live {
            return Link::None(self.last_seen_ms);
        }
        if ctx.stale {
            let since = match (self.stale_since, self.now) {
                (Some(since), Some(now)) => now.duration_since(since),
                _ => Duration::ZERO,
            };
            #[allow(clippy::cast_possible_truncation)] // seconds of a stalled stream
            return Link::Stale((since + STALE_AFTER).as_secs() as u32);
        }
        Link::Live
    }

    #[must_use]
    pub fn phase(&self) -> Phase {
        self.phase
    }

    #[must_use]
    pub fn mode(&self) -> &str {
        if self.mode.is_empty() {
            "--"
        } else {
            &self.mode
        }
    }

    /// The game's last debug statistics, while in game.
    #[must_use]
    pub fn debug(&self) -> Option<&GameDebugInfo> {
        self.debug.as_ref()
    }

    /// The shard's name, never its id; only with the debug statistics on.
    #[must_use]
    pub fn shard(&self) -> Option<&str> {
        self.debug
            .as_ref()?
            .shard_name
            .as_deref()
            .map(str::trim)
            .filter(|name| !name.is_empty())
    }

    /// In game with the debug statistics off: the numbers are missing for a reason the pilot can fix.
    #[must_use]
    pub fn debug_off(&self) -> bool {
        !self.debugging && self.phase.measures()
    }

    /// Frames a second, whole, while they mean something.
    #[must_use]
    pub fn fps(&self) -> Option<u32> {
        #[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)] // a frame rate
        self.fps.map(|fps| fps.round().max(0.0) as u32)
    }

    /// Milliseconds a frame, to one decimal, while they mean something.
    #[must_use]
    pub fn ms(&self) -> Option<f32> {
        self.ms.map(|ms| (ms * 10.0).round() / 10.0)
    }

    /// The samples of the last `seconds`, after the pass `since`.
    pub fn window(&self, seconds: u32, since: u64) -> impl Iterator<Item = &Sample> {
        let count = usize::try_from(seconds * 4).unwrap_or(SAMPLES);
        self.samples
            .iter()
            .skip(self.samples.len().saturating_sub(count))
            .filter(move |sample| sample.tick > since || since == 0)
    }

    /// How long the frame rate has stayed under `threshold`, while in game.
    #[must_use]
    pub fn low_for(&self, threshold: f32) -> Option<Duration> {
        self.fps?;
        let run = self
            .samples
            .iter()
            .rev()
            .take_while(|sample| sample.fps < threshold)
            .count();
        (run > 0).then(|| SAMPLE_EVERY * u32::try_from(run).unwrap_or(u32::MAX))
    }
}

/// Minimum, maximum and average of a run of samples, whole frames a second.
#[must_use]
pub fn spread<'a>(samples: impl Iterator<Item = &'a Sample>) -> Option<(u32, u32, u32)> {
    let (mut low, mut high, mut sum, mut count) = (f32::INFINITY, 0.0_f32, 0.0_f32, 0_u32);
    for sample in samples {
        low = low.min(sample.fps);
        high = high.max(sample.fps);
        sum += sample.fps;
        count += 1;
    }
    #[allow(
        clippy::cast_possible_truncation,
        clippy::cast_sign_loss,
        clippy::cast_precision_loss
    )] // frame rates
    (count > 0).then(|| {
        (
            low.round() as u32,
            high.round() as u32,
            (sum / count as f32).round() as u32,
        )
    })
}

/// The low-frame-rate threshold and how long it must last, from a key's or dial's settings.
#[must_use]
pub fn low_of(settings: &Json) -> (f32, f32) {
    #[allow(clippy::cast_possible_truncation)] // clamped first
    let number = |key, default: f32, high: f64| {
        style::number(settings, key).map_or(default, |value| value.clamp(0.0, high) as f32)
    };
    (
        number(keys::LOW_FPS, LOW_FPS, 1000.0),
        number(keys::LOW_SECONDS, LOW_SECONDS, 600.0),
    )
}

/// Whether the frame rate has been low for long enough to raise the alarm.
#[must_use]
pub fn is_low(watch: &Watch, threshold: f32, seconds: f32) -> Option<Duration> {
    watch
        .low_for(threshold)
        .filter(|run| run.as_secs_f32() >= seconds)
}

/// The row that took longest, if any has a time.
#[must_use]
pub fn slowest(rows: &[(&str, Option<f32>)]) -> Option<usize> {
    rows.iter()
        .enumerate()
        .filter_map(|(index, (_, value))| value.map(|ms| (index, ms)))
        .max_by(|a, b| a.1.total_cmp(&b.1))
        .map(|(index, _)| index)
}

/// Main thread, render thread and GPU times, in milliseconds, as the LOAD pages list them.
#[must_use]
pub fn thread_times(debug: Option<&GameDebugInfo>) -> [(&'static str, Option<f32>); 3] {
    [
        ("MAIN", debug.map(|debug| debug.main_thread_ms)),
        ("RENDER", debug.map(|debug| debug.render_thread_ms)),
        ("GPU", debug.and_then(|debug| debug.gpu_ms)),
    ]
}

/// The scale the thread bars share: the frame time, or the slowest thread if that took longer.
#[must_use]
pub fn load_scale(debug: Option<&GameDebugInfo>) -> f32 {
    thread_times(debug)
        .iter()
        .filter_map(|(_, value)| *value)
        .fold(debug.map_or(0.0, |debug| debug.frame_time_ms), f32::max)
}

/// A data rate in bits a second, as kb/s or Mb/s.
#[must_use]
pub fn bit_rate(bits: u32) -> String {
    let bits = f64::from(bits);
    if bits >= 1_000_000.0 {
        format!("{:.1} Mb/s", bits / 1_000_000.0)
    } else {
        format!("{:.0} kb/s", bits / 1000.0)
    }
}

/// The state's word for a picture that shows no numbers.
#[must_use]
pub fn phase_word(phase: Phase) -> &'static str {
    match phase {
        Phase::FrontEnd => "MAIN MENU",
        Phase::Loading => "LOADING",
        Phase::Paused => "PAUSED",
        Phase::InGame => "IN GAME",
        Phase::Unknown => "GAME",
    }
}

/// A line through `values`, newest at the right, scaled between their own extremes.
pub fn sparkline(
    svg: &mut Svg,
    values: &[f32],
    (left, top, right, bottom): (f32, f32, f32, f32),
    color: Rgb,
) {
    if values.len() < 2 {
        return;
    }
    let low = values.iter().copied().fold(f32::INFINITY, f32::min);
    let high = values.iter().copied().fold(f32::NEG_INFINITY, f32::max);
    let middle = (low + high) / 2.0;
    let half = ((high - low) / 2.0).max(5.0);
    #[allow(clippy::cast_precision_loss)] // a few hundred samples
    let step = (right - left) / (values.len() - 1) as f32;
    let mut d = String::new();
    for (index, value) in values.iter().enumerate() {
        #[allow(clippy::cast_precision_loss)] // a few hundred samples
        let x = left + step * index as f32;
        let y = bottom - (value - (middle - half)) / (2.0 * half) * (bottom - top);
        d.push_str(&format!(
            "{}{} {}",
            if index == 0 { "M" } else { "L" },
            n(x),
            n(y.clamp(top, bottom))
        ));
    }
    svg.raw(&format!(
        r#"<path d="{d}" fill="none" stroke="{color}" stroke-width="2" stroke-linejoin="round"/>"#
    ));
}

#[cfg(test)]
mod tests {
    use super::*;
    use sc_telemetry_proto::v1::{GameFrame, NetworkStats, ServerPerformance};

    fn frame(state: GameState, menu: bool, mode: &str, fps: f32) -> TelemetryStreamResponse {
        TelemetryStreamResponse {
            game: Some(GameFrame {
                state: state as i32,
                menu_open: menu,
                game_mode: mode.to_owned(),
                debug: Some(GameDebugInfo {
                    fps,
                    frame_time_ms: 1000.0 / fps,
                    main_thread_ms: 9.0,
                    render_thread_ms: 7.5,
                    gpu_ms: Some(11.0),
                    network: Some(NetworkStats {
                        ping_ms: 42.0,
                        packet_loss_percent: 0.4,
                        bits_per_second_in: 312_000,
                        bits_per_second_out: 48_000,
                    }),
                    server: Some(ServerPerformance {
                        fps: 30.0,
                        ..ServerPerformance::default()
                    }),
                    ..GameDebugInfo::default()
                }),
            }),
            ..TelemetryStreamResponse::default()
        }
    }

    #[test]
    fn without_debug_statistics_there_is_no_frame_rate_and_the_key_says_why() {
        let mut watch = Watch::default();
        let mut silent = frame(GameState::InGame, false, "SC_Default", 60.0);
        if let Some(game) = silent.game.as_mut() {
            game.debug = None;
        }
        watch.observe(Some(&silent), true, false, Instant::now(), 0, 1);
        assert_eq!(watch.fps(), None);
        assert!(watch.debug_off());
        assert!(!fed(&[60.0]).debug_off());
    }

    #[test]
    fn the_slowest_thread_leads_and_sets_no_scale_below_the_frame() {
        let watch = fed(&[60.0]);
        let times = thread_times(watch.debug());
        assert_eq!(slowest(&times), Some(2), "the GPU at 11 ms");
        assert!((load_scale(watch.debug()) - 1000.0 / 60.0).abs() < 0.01);
        assert_eq!(bit_rate(312_000), "312 kb/s");
        assert_eq!(bit_rate(2_450_000), "2.5 Mb/s");
    }

    #[test]
    fn the_shard_is_its_name_never_its_id_and_never_blank() {
        let shard = |name: Option<&str>, id: Option<&str>| {
            let mut frame = frame(GameState::InGame, false, "SC_Default", 60.0);
            if let Some(debug) = frame.game.as_mut().and_then(|game| game.debug.as_mut()) {
                debug.shard_name = name.map(str::to_owned);
                debug.shard_id = id.map(str::to_owned);
            }
            let mut watch = Watch::default();
            watch.observe(Some(&frame), true, false, Instant::now(), 0, 1);
            watch.shard().map(str::to_owned)
        };
        assert_eq!(
            shard(Some("EUW 001"), Some("euw-1")).as_deref(),
            Some("EUW 001")
        );
        assert_eq!(shard(Some("  "), Some("euw-1")), None);
        assert_eq!(shard(None, Some("euw-1")), None);
        assert_eq!(shard(None, None), None);
    }

    fn fed(fps: &[f32]) -> Watch {
        let start = Instant::now();
        let mut watch = Watch::default();
        for (index, value) in fps.iter().enumerate() {
            let at = start + SAMPLE_EVERY * u32::try_from(index).expect("few samples");
            let frame = frame(GameState::InGame, false, "SC_Default", *value);
            watch.observe(Some(&frame), true, false, at, 0, index as u64 + 1);
        }
        watch
    }

    #[test]
    fn the_mode_reads_as_sent_in_capitals() {
        assert_eq!(mode_text("SC_Default"), "SC DEFAULT");
        assert_eq!(mode_text("EA_Duel"), "EA DUEL");
        assert_eq!(mode_text(" "), "--");
    }

    #[test]
    fn the_frame_rate_is_smoothed_and_hidden_in_menus() {
        let watch = fed(&[60.0, 60.0, 120.0]);
        let fps = watch.fps().expect("in game");
        assert!(fps > 60 && fps < 120, "{fps}");
        let mut menu = fed(&[60.0]);
        menu.observe(
            Some(&frame(GameState::InGame, true, "SC_Default", 60.0)),
            true,
            false,
            Instant::now() + Duration::from_secs(1),
            0,
            9,
        );
        assert_eq!(menu.phase(), Phase::Paused);
        assert_eq!(menu.fps(), None);
    }

    #[test]
    fn a_low_frame_rate_counts_only_once_it_lasts() {
        let mut fps = vec![60.0; 8];
        fps.extend([20.0; 8]);
        let watch = fed(&fps);
        let run = watch.low_for(LOW_FPS).expect("a low run");
        assert!(run >= Duration::from_secs(2), "{run:?}");
        assert!(is_low(&watch, LOW_FPS, 10.0).is_none());
        assert!(fed(&[60.0; 20]).low_for(LOW_FPS).is_none());
    }

    #[test]
    fn min_max_and_average_follow_the_window_and_the_reset() {
        let watch = fed(&[40.0, 80.0, 60.0, 60.0]);
        let (low, high, _) = spread(watch.window(60, 0)).expect("samples");
        assert_eq!((low, high), (40, 80));
        let after = spread(watch.window(60, 2)).expect("samples after the reset");
        assert!(after.0 >= 50, "{after:?}");
    }
}
