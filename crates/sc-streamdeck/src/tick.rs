//! The render tick: the plugin's only clock, driving both frame rendering and annunciator flash.

use std::collections::{HashMap, HashSet};

use sc_telemetry_proto::v1::TelemetryStreamResponse;
use sd_protocol::{ImageSource, Outbound};
use tokio::time::{Duration, Instant, Interval, MissedTickBehavior};

use sc_telemetry_client::{LifeEvents, TrackedContract};

use crate::keys::encoder::Encoders;
use crate::keys::gauge::Histories;
use crate::keys::{
    annunciator, boost, gauge, master_mode, operator_mode, quantum_drive, state_toggle, trigger,
    ActionKind, KeyInstance,
};
use crate::life::LifeTracker;
use crate::outbound::{DrainClass, KeyUpdate, Outbox};
use crate::render::intro::{self, IntroConfig, Playing};
use crate::render::stale::Veil;
use crate::render::trigger_face::{PressEffect, PRESS_FRAMES};
use crate::stale::StaleDetector;
use crate::style::{Role, Shade};

pub const TICK: Duration = Duration::from_millis(75);

/// How long INOP stays on a key: twenty ticks, 1.5 s.
pub const INOP_FRAMES: u8 = 20;

const INOP_CLEARED: &str = "inop clear";

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct FlashPhase {
    pub major: bool,
    pub minor: bool,
}

impl FlashPhase {
    const MAJOR_HALF_CYCLE: u64 = 1;

    const MINOR_HALF_CYCLE: u64 = 2;

    #[must_use]
    pub fn at(tick: u64) -> Self {
        Self {
            major: (tick / Self::MAJOR_HALF_CYCLE).is_multiple_of(2),
            minor: (tick / Self::MINOR_HALF_CYCLE).is_multiple_of(2),
        }
    }
}

pub struct RenderContext<'a> {
    /// The latest frame, or `None` before the first frame and whenever no session is live.
    pub frame: Option<&'a TelemetryStreamResponse>,
    pub phase: FlashPhase,
    pub stale: bool,
    pub live: bool,
    pub dead: bool,
    pub tick: u64,
    pub must_draw: bool,
}

impl RenderContext<'_> {
    /// The overlay a key that reads the game wears: OFFLINE without a session, STALE when frozen.
    #[must_use]
    pub fn veil(&self) -> Option<Veil> {
        if !self.live {
            Some(Veil::Offline)
        } else if self.stale {
            Some(Veil::Stale)
        } else {
            None
        }
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct PassOutcome {
    /// `Some` only on a transition, so the caller logs and repaints once.
    pub stale_changed: Option<bool>,
    pub dead_changed: Option<bool>,
    pub enqueued: usize,
}

#[derive(Debug, Default)]
pub struct RenderTick {
    ticks: u64,
    stale: StaleDetector,
    encoders: Encoders,
    histories: Histories,
    life: LifeTracker,
    life_events: LifeEvents,
    // Press time in ticks, per key context.
    presses: HashMap<String, u64>,
    // Intro start in ticks, per key context.
    intros: HashMap<String, (u64, Playing)>,
    // When a press found no game, in ticks, per key context.
    inops: HashMap<String, u64>,
    holding: HashSet<String>,
    // Toggle presses that fired, per key context, until the game flips the state or they time out.
    fired: HashMap<String, state_toggle::Fired>,
    // The page each deck shows, for Profile Navigation keys.
    pages: std::collections::BTreeMap<String, crate::profiles::PageView>,
    quantum: crate::keys::quantum_travel::Memory,
    places: crate::keys::places::Places,
    // What the last pass saw, for dial gestures between passes.
    travel: crate::keys::quantum_travel::Phase,
    where_: crate::keys::places::PlaceView,
    contract: Option<TrackedContract>,
    // The local UTC clock in Unix milliseconds, for contract countdowns.
    now_ms: i64,
    missions: crate::keys::mission::Missions,
    mission: crate::keys::mission::MissionView,
    mission_notice: Option<crate::keys::mission::Notice>,
    flight: crate::keys::instruments::flight_dial::Watch,
    pilots: crate::keys::pilot::Pilots,
    pilot: crate::keys::pilot::PilotView,
    game: crate::keys::game::Watch,
    ships: crate::keys::ship::Watch,
    ship: crate::keys::ship::ShipView,
    intro: IntroConfig,
    terrain: crate::settings::TerrainConfig,
    // The game refused the passphrase.
    locked: bool,
    // A game launch is under way and the plugin has not reached it yet.
    starting: bool,
    demo: bool,
}

impl RenderTick {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn encoders(&self) -> &Encoders {
        &self.encoders
    }

    pub fn encoders_mut(&mut self) -> &mut Encoders {
        &mut self.encoders
    }

    /// A dial gesture, read against the travel and location the last pass drew.
    pub fn apply_dial(
        &mut self,
        context: &str,
        key: &KeyInstance,
        gesture: crate::keys::encoder::Gesture,
        tap: Option<[u32; 2]>,
    ) -> crate::keys::encoder::Effect {
        let input = crate::keys::instruments::navigation::NavInput {
            phase: &self.travel,
            places: &self.where_,
            mission: &self.mission,
            tap,
        };
        self.encoders.apply_with(context, key, gesture, &input)
    }

    pub fn set_life_events(&mut self, events: LifeEvents) {
        self.life_events = events;
    }

    /// The tracked contract for the next pass, and the wall clock its countdown runs on.
    pub fn set_contract(&mut self, contract: Option<TrackedContract>, now_unix_ms: i64) {
        self.contract = contract;
        self.now_ms = now_unix_ms;
    }

    /// How long a death tint holds without a respawn; `None` waits for a respawn.
    pub fn set_dead_timeout(&mut self, timeout: Option<Duration>) {
        self.life.set_timeout(timeout);
    }

    #[must_use]
    pub fn is_dead(&self) -> bool {
        self.life.is_dead()
    }

    pub fn note_appear(&mut self, context: &str, position: Option<(u32, u32)>) {
        if self.intro.is_off() {
            return;
        }
        let seed = intro::seed_of(context, self.ticks);
        let (column, row) = position.unwrap_or((0, 0));
        let delay = self.intro.wave.delay(column, row, seed);
        let playing = Playing {
            style: self.intro.style.resolve(seed),
            seed,
        };
        self.intros
            .insert(context.to_owned(), (self.ticks + u64::from(delay), playing));
    }

    pub fn set_intro(&mut self, config: IntroConfig) {
        self.intro = config;
        if config.is_off() {
            self.intros.clear();
        }
    }

    pub fn set_terrain(&mut self, config: crate::settings::TerrainConfig) {
        self.terrain = config;
    }

    pub fn note_press(&mut self, context: &str) {
        self.presses.insert(context.to_owned(), self.ticks);
    }

    /// A toggle press fired its action while the toggle was `before`.
    pub fn note_toggle_fired(&mut self, context: &str, before: state_toggle::Mirrored) {
        self.fired.insert(
            context.to_owned(),
            state_toggle::Fired {
                at: self.ticks,
                before,
            },
        );
    }

    pub fn set_pages(
        &mut self,
        pages: std::collections::BTreeMap<String, crate::profiles::PageView>,
    ) {
        self.pages = pages;
    }

    /// While set, every game key shows the PASSPHRASE face.
    pub fn set_locked(&mut self, locked: bool) {
        self.locked = locked;
    }

    /// While set, the Game key shows STARTING instead of offline.
    pub fn set_starting(&mut self, starting: bool) {
        self.starting = starting;
    }

    /// While set, the Game key wears the demo colour and tag.
    pub fn set_demo(&mut self, demo: bool) {
        self.demo = demo;
    }

    /// Keys arming a hold-to-confirm action; the hold's ring owns their image until it ends.
    pub fn set_holding(&mut self, holding: HashSet<String>) {
        self.holding = holding;
    }

    /// Shows INOP on this key for a moment: it was pressed with no game to send to.
    pub fn note_inop(&mut self, context: &str) {
        self.inops.insert(context.to_owned(), self.ticks);
    }

    /// `Delay`, not `Burst`: catching up would put several phase flips into one wall-clock frame.
    #[must_use]
    pub fn interval() -> Interval {
        let mut interval = tokio::time::interval(TICK);
        interval.set_missed_tick_behavior(MissedTickBehavior::Delay);
        interval
    }

    #[must_use]
    pub fn ticks(&self) -> u64 {
        self.ticks
    }

    #[must_use]
    pub fn phase(&self) -> FlashPhase {
        FlashPhase::at(self.ticks)
    }

    #[must_use]
    pub fn is_stale(&self) -> bool {
        self.stale.is_stale()
    }

    pub fn reset_staleness(&mut self) -> Option<bool> {
        self.stale.reset()
    }

    /// Forgets any death, taking `events` as already seen; returns `Some(false)` if this cleared one.
    pub fn reset_life(&mut self, events: LifeEvents) -> Option<bool> {
        self.life_events = events;
        self.life.reset(events)
    }

    pub fn pass(
        &mut self,
        frame: Option<&TelemetryStreamResponse>,
        live: bool,
        keys: &HashMap<String, KeyInstance>,
        outbox: &Outbox,
        now: Instant,
    ) -> PassOutcome {
        let phase = FlashPhase::at(self.ticks);
        self.ticks = self.ticks.wrapping_add(1);

        let stale_changed = if live {
            self.stale.observe(frame, now)
        } else {
            self.stale.reset()
        };
        let dead_changed = self.life.observe(frame, self.life_events, live, now);

        let context = RenderContext {
            frame: if live { frame } else { None },
            phase,
            stale: self.stale.is_stale(),
            live,
            dead: self.life.is_dead(),
            tick: self.ticks.wrapping_sub(1),
            must_draw: false,
        };

        if self.ticks.is_multiple_of(64) {
            self.histories.retain(|context| keys.contains_key(context));
        }

        // Flash-class keys go first so annunciators are enqueued together and blink in unison.
        let mut enqueued = 0;
        let now_tick = context.tick;
        self.presses
            .retain(|_, pressed| now_tick.wrapping_sub(*pressed) <= u64::from(PRESS_FRAMES));
        self.fired
            .retain(|_, fired| now_tick.saturating_sub(fired.at) < state_toggle::TRACE_WAIT_TICKS);
        let frames = self.intro.frames();
        self.intros
            .retain(|_, (start, _)| now_tick < *start + u64::from(frames));
        let mut ended = Vec::new();
        self.inops.retain(|context, at| {
            let showing = now_tick.wrapping_sub(*at) < u64::from(INOP_FRAMES);
            if !showing {
                ended.push(context.clone());
            }
            showing
        });
        for context in ended {
            let clear = KeyUpdate::new(
                DrainClass::Flash,
                INOP_CLEARED,
                vec![Outbound::set_image(&context, ImageSource::Clear)],
            );
            if outbox.enqueue_if_changed(&context, clear) {
                enqueued += 1;
            }
        }
        self.travel = self.quantum.observe(context.frame, now_tick);
        self.where_ = self.places.observe(context.frame, &self.travel, now_tick);
        self.mission = self.missions.observe(
            context.frame.is_some(),
            self.contract.as_ref(),
            self.now_ms,
            now_tick,
        );
        self.mission_notice = self.missions.notice(now_tick);
        let acceleration =
            self.flight
                .observe(context.frame, now.into_std(), now_tick, self.terrain);
        self.pilot = self.pilots.observe(context.frame, now_tick);
        self.encoders
            .sense_pilot(crate::keys::instruments::pilot::Sense {
                tick: now_tick,
                changed_at: self.pilot.changed_at,
            });
        self.encoders.sense_flight(self.flight.sense(now_tick));
        self.ship = self.ships.observe(context.frame, now.into_std(), now_tick);
        self.encoders
            .sense_ship(crate::keys::instruments::ship_dial::Sense {
                tick: now_tick,
                flip: self.ship.flip,
            });
        self.game.observe(
            context.frame,
            live,
            context.stale,
            now.into_std(),
            self.now_ms,
            now_tick,
        );
        let travel = (&self.travel, self.quantum.named_at());
        let where_ = (&self.where_, self.places.last_move());
        let mission = &self.mission;
        let pilot = &self.pilot;
        let ship = (&self.ship, &self.ships);
        let mission_notice = self.mission_notice.as_ref();
        let inops = &self.inops;
        let holding = &self.holding;
        let locked = self.locked;
        let pages = &self.pages;
        let intros = &self.intros;
        let intro_config = self.intro;
        let presses = &self.presses;
        let fired = &self.fired;
        let encoders = &self.encoders;
        let flight = &self.flight;
        let game = (&self.game, self.starting, self.demo);
        let histories = &mut self.histories;
        for class in [DrainClass::Flash, DrainClass::Gauge] {
            for (key_context, key) in keys {
                if key.kind.drain_class() != class || holding.contains(key_context) {
                    continue;
                }
                if locked && crate::render::locked::shows_lock(&key.kind) {
                    if let Some(image) = crate::render::locked::image() {
                        let digest = format!("{}locked", crate::outbound::COMPOSITED);
                        let update = KeyUpdate::new(
                            DrainClass::Gauge,
                            digest,
                            vec![Outbound::set_image(key_context, image)],
                        );
                        if outbox.enqueue_if_changed(key_context, update) {
                            enqueued += 1;
                        }
                    }
                    continue;
                }
                if inops.contains_key(key_context) {
                    if let Some(image) = crate::render::inop::image() {
                        let digest = format!("{}inop", crate::outbound::COMPOSITED);
                        let update = KeyUpdate::new(
                            DrainClass::Flash,
                            digest,
                            vec![Outbound::set_image(key_context, image)],
                        );
                        if outbox.enqueue_if_changed(key_context, update) {
                            enqueued += 1;
                        }
                    }
                    continue;
                }
                #[allow(clippy::cast_possible_truncation)] // below PRESS_FRAMES
                let press = presses
                    .get(key_context)
                    .map(|pressed| now_tick.wrapping_sub(*pressed))
                    .filter(|age| *age < u64::from(PRESS_FRAMES))
                    .map(|age| age as u8);
                #[allow(clippy::cast_possible_truncation)] // below the intro's frame count
                let intro = intros.get(key_context).map(|(start, playing)| {
                    let frame = now_tick.saturating_sub(*start).min(u64::from(frames - 1)) as u8;
                    (*playing, frame)
                });
                let overlay = press
                    .filter(|_| !matches!(key.kind, ActionKind::Trigger | ActionKind::StateToggle))
                    .map(|frame| (PressEffect::from_settings(&key.settings), frame))
                    .filter(|(effect, _)| effect.draws());
                let key_ctx = RenderContext {
                    must_draw: intro.is_some() || overlay.is_some(),
                    ..context
                };
                if let Some(update) = render(
                    key_context,
                    key,
                    &key_ctx,
                    outbox,
                    encoders,
                    histories,
                    press,
                    fired.get(key_context).copied(),
                    pages,
                    travel,
                    where_,
                    mission,
                    mission_notice,
                    flight,
                    game,
                    pilot,
                    ship,
                    acceleration,
                ) {
                    let update = match intro {
                        Some((playing, frame)) => {
                            intro::stage(update, &intro_config, playing, frame)
                        }
                        None => update,
                    };
                    let update = match overlay {
                        Some((effect, frame)) => {
                            let colour = crate::style::color(
                                &key.settings,
                                crate::render::gauge::keys::ACCENT_COLOR,
                                Shade::Role(Role::Accent),
                            );
                            crate::render::press_overlay::stage(update, effect, colour, frame)
                        }
                        None => update,
                    };
                    if outbox.enqueue_if_changed(key_context, update) {
                        enqueued += 1;
                    }
                }
            }
        }

        PassOutcome {
            stale_changed,
            dead_changed,
            enqueued,
        }
    }
}

#[allow(clippy::too_many_arguments)] // one dispatch over every key kind's inputs
fn render(
    context: &str,
    key: &KeyInstance,
    ctx: &RenderContext<'_>,
    outbox: &Outbox,
    encoders: &Encoders,
    histories: &mut Histories,
    press: Option<u8>,
    fired: Option<state_toggle::Fired>,
    pages: &std::collections::BTreeMap<String, crate::profiles::PageView>,
    travel: (&crate::keys::quantum_travel::Phase, Option<u64>),
    where_: (
        &crate::keys::places::PlaceView,
        Option<&crate::keys::places::Move>,
    ),
    mission: &crate::keys::mission::MissionView,
    mission_notice: Option<&crate::keys::mission::Notice>,
    flight: &crate::keys::instruments::flight_dial::Watch,
    game: (&crate::keys::game::Watch, bool, bool),
    pilot: &crate::keys::pilot::PilotView,
    ship: (&crate::keys::ship::ShipView, &crate::keys::ship::Watch),
    acceleration: Option<f32>,
) -> Option<KeyUpdate> {
    let composited = || outbox.is_showing_composited(context);
    match key.kind {
        ActionKind::Gauge => gauge::render(context, key, ctx, histories, |digest| {
            !ctx.must_draw && outbox.is_current(context, digest)
        }),

        ActionKind::StateToggle => {
            state_toggle::render(context, key, ctx, press, fired, composited, |digest| {
                !ctx.must_draw && outbox.is_current(context, digest)
            })
        }

        ActionKind::Trigger => trigger::render(context, key, ctx, press, composited, |digest| {
            !ctx.must_draw && outbox.is_current(context, digest)
        }),

        ActionKind::PageNav => {
            crate::keys::page_nav::render(context, key, ctx, pages.get(&key.device), |digest| {
                !ctx.must_draw && outbox.is_current(context, digest)
            })
        }

        ActionKind::Status => {
            let inputs = crate::keys::game::key::Inputs {
                starting: game.1,
                demo: game.2,
                chosen: encoders.game_key(context),
            };
            crate::keys::game::key::render(context, key, ctx, game.0, inputs, |digest| {
                !ctx.must_draw && outbox.is_current(context, digest)
            })
        }

        ActionKind::Annunciator => annunciator::render(context, key, ctx, |digest| {
            !ctx.must_draw && outbox.is_current(context, digest)
        }),

        ActionKind::EncoderMasterMode => {
            crate::keys::instruments::dials::render_master_mode(context, key, ctx, |digest| {
                !ctx.must_draw && outbox.is_current(context, digest)
            })
        }

        ActionKind::EncoderNavigation => crate::keys::instruments::navigation::render(
            context,
            key,
            ctx,
            encoders.nav(context),
            travel.0,
            travel.1,
            where_.0,
            |digest| !ctx.must_draw && outbox.is_current(context, digest),
        ),

        ActionKind::EncoderInstruments => crate::keys::instruments::flight_dial::render(
            context,
            key,
            ctx,
            encoders.flight(context),
            flight,
            acceleration,
            |digest| !ctx.must_draw && outbox.is_current(context, digest),
        ),

        ActionKind::Boost => boost::render(context, key, ctx, |digest| {
            !ctx.must_draw && outbox.is_current(context, digest)
        }),

        ActionKind::MasterMode => master_mode::render(context, key, ctx, |digest| {
            !ctx.must_draw && outbox.is_current(context, digest)
        }),

        ActionKind::OperatorMode => operator_mode::render(context, key, ctx, |digest| {
            !ctx.must_draw && outbox.is_current(context, digest)
        }),

        ActionKind::QuantumDrive => quantum_drive::render(context, key, ctx, travel.0, |digest| {
            !ctx.must_draw && outbox.is_current(context, digest)
        }),

        ActionKind::Navigation => crate::keys::navigation::render(
            context,
            key,
            ctx,
            encoders.nav(context),
            where_.0,
            where_.1,
            |digest| !ctx.must_draw && outbox.is_current(context, digest),
        ),

        ActionKind::FlightInstrument => {
            crate::keys::flight::render(context, key, ctx, acceleration, |digest| {
                !ctx.must_draw && outbox.is_current(context, digest)
            })
        }
        ActionKind::EncoderGame => crate::keys::instruments::game_dial::render(
            context,
            key,
            ctx,
            encoders.game(context),
            game.0,
            |digest| !ctx.must_draw && outbox.is_current(context, digest),
        ),
        ActionKind::Mission => crate::keys::mission::render(context, key, ctx, mission, |digest| {
            !ctx.must_draw && outbox.is_current(context, digest)
        }),

        ActionKind::EncoderMission => crate::keys::instruments::mission::render(
            context,
            key,
            ctx,
            encoders.mission(context),
            mission,
            mission_notice,
            |digest| !ctx.must_draw && outbox.is_current(context, digest),
        ),

        ActionKind::Pilot => crate::keys::pilot::render(context, key, ctx, pilot, |digest| {
            !ctx.must_draw && outbox.is_current(context, digest)
        }),
        ActionKind::EncoderPilot => crate::keys::instruments::pilot::render(
            context,
            key,
            ctx,
            encoders.pilot(context),
            pilot,
            |digest| !ctx.must_draw && outbox.is_current(context, digest),
        ),

        ActionKind::ShipStatus => {
            crate::keys::ship::key::render(context, key, ctx, ship.0, |digest| {
                !ctx.must_draw && outbox.is_current(context, digest)
            })
        }
        ActionKind::EncoderShip => crate::keys::instruments::ship_dial::render(
            context,
            key,
            ctx,
            encoders.ship(context),
            ship.0,
            ship.1,
            |digest| !ctx.must_draw && outbox.is_current(context, digest),
        ),

        ActionKind::Other(_) => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use sc_telemetry_proto::v1::{
        ActorFrame, ActorVitals, VehicleFlight, VehicleFlightInstruments, VehicleFrame,
        VehicleState,
    };
    use serde_json::json;

    use crate::outbound::DrainClass;

    fn gauge_key(field_id: &str) -> KeyInstance {
        KeyInstance::new(
            crate::keys::GAUGE,
            "DEVICE0",
            json!({ "field_id": field_id }),
        )
    }

    fn registry(keys: &[(&str, KeyInstance)]) -> HashMap<String, KeyInstance> {
        keys.iter()
            .map(|(context, key)| ((*context).to_owned(), key.clone()))
            .collect()
    }

    fn vitals(heart_rate: f32) -> TelemetryStreamResponse {
        TelemetryStreamResponse {
            actor: Some(ActorFrame {
                vitals: Some(ActorVitals {
                    heart_rate,
                    ..ActorVitals::default()
                }),
                ..ActorFrame::default()
            }),
            ..TelemetryStreamResponse::default()
        }
    }

    fn altitude(metres: f32) -> TelemetryStreamResponse {
        TelemetryStreamResponse {
            vehicle: Some(VehicleFrame {
                state: Some(VehicleState {
                    flight: Some(VehicleFlight {
                        instruments: Some(VehicleFlightInstruments {
                            altitude: Some(metres),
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

    fn titles(outbox: &Outbox) -> Vec<(String, String)> {
        let mut seen = Vec::new();
        while let Some((context, update)) = outbox.take_next() {
            outbox.commit(&context, &update.digest);
            seen.push((context, update.digest));
        }
        seen
    }

    #[test]
    fn the_major_phase_flips_every_tick_and_the_minor_every_second_tick() {
        let major: Vec<bool> = (0..8).map(|t| FlashPhase::at(t).major).collect();
        let minor: Vec<bool> = (0..8).map(|t| FlashPhase::at(t).minor).collect();
        assert_eq!(
            major,
            vec![true, false, true, false, true, false, true, false]
        );
        assert_eq!(
            minor,
            vec![true, true, false, false, true, true, false, false]
        );
    }

    #[test]
    fn one_tick_is_seventy_five_milliseconds() {
        assert_eq!(TICK, Duration::from_millis(75));
        assert_eq!(1000 / TICK.as_millis(), 13);
    }

    #[tokio::test(start_paused = true)]
    async fn an_unchanging_frame_enqueues_nothing_across_a_hundred_ticks() {
        let mut tick = RenderTick::new();
        let outbox = Outbox::default();
        let keys = registry(&[("key-1", gauge_key("heart_rate"))]);
        outbox.register("key-1");

        let frame = vitals(60.0);
        let first = tick.pass(Some(&frame), true, &keys, &outbox, Instant::now());
        assert_eq!(first.enqueued, 1, "the first pass has to paint the key");
        titles(&outbox);

        for pass in 0..100u32 {
            let at = Instant::now() + TICK * pass;
            let outcome = tick.pass(Some(&frame), true, &keys, &outbox, at);
            let expected = usize::from(outcome.stale_changed == Some(true));
            assert_eq!(
                outcome.enqueued, expected,
                "pass {pass} repainted an unchanged key"
            );
            titles(&outbox);
        }
        assert_eq!(outbox.depth(), 0);
    }

    #[tokio::test(start_paused = true)]
    async fn a_changed_value_that_formats_the_same_is_still_a_no_op() {
        let mut tick = RenderTick::new();
        let outbox = Outbox::default();
        let keys = registry(&[("key-1", gauge_key("heart_rate"))]);
        outbox.register("key-1");

        tick.pass(Some(&vitals(60.1)), true, &keys, &outbox, Instant::now());
        titles(&outbox);

        let outcome = tick.pass(Some(&vitals(60.4)), true, &keys, &outbox, Instant::now());
        assert_eq!(outcome.enqueued, 0);

        let outcome = tick.pass(Some(&vitals(61.0)), true, &keys, &outbox, Instant::now());
        assert_eq!(outcome.enqueued, 1);
        assert_eq!(titles(&outbox), vec![("key-1".to_owned(), "61".to_owned())]);
    }

    #[tokio::test(start_paused = true)]
    async fn an_absent_section_renders_no_data_and_never_a_zero() {
        let mut tick = RenderTick::new();
        let outbox = Outbox::default();
        let keys = registry(&[("alt", gauge_key("alt"))]);
        outbox.register("alt");

        tick.pass(Some(&vitals(60.0)), true, &keys, &outbox, Instant::now());
        assert_eq!(
            titles(&outbox),
            vec![("alt".to_owned(), sc_field_catalog::NO_DATA.to_owned())]
        );

        tick.pass(
            Some(&altitude(1417.3)),
            true,
            &keys,
            &outbox,
            Instant::now(),
        );
        assert_eq!(titles(&outbox), vec![("alt".to_owned(), "1417".to_owned())]);
    }

    #[tokio::test(start_paused = true)]
    async fn a_key_with_no_field_chosen_paints_nothing() {
        let mut tick = RenderTick::new();
        let outbox = Outbox::default();
        let keys = registry(&[
            (
                "unconfigured",
                KeyInstance::new(crate::keys::GAUGE, "DEVICE0", json!({})),
            ),
            ("unknown", gauge_key("a_field_that_does_not_exist")),
        ]);
        outbox.register("unconfigured");
        outbox.register("unknown");

        let outcome = tick.pass(Some(&vitals(60.0)), true, &keys, &outbox, Instant::now());
        assert_eq!(outcome.enqueued, 0);
        assert_eq!(outbox.depth(), 0);
    }

    #[tokio::test(start_paused = true)]
    async fn a_trigger_and_a_steady_game_key_paint_once() {
        let mut tick = RenderTick::new();
        let outbox = Outbox::default();
        let keys = registry(&[
            (
                "trigger",
                KeyInstance::new(
                    crate::keys::TRIGGER,
                    "DEVICE0",
                    json!({ "action_name": "v_lights" }),
                ),
            ),
            (
                "app",
                KeyInstance::new(
                    crate::keys::TRIGGER,
                    "DEVICE0",
                    json!({ "action_name": "v_lights", "icon_style": "app" }),
                ),
            ),
            (
                "status",
                KeyInstance::new(crate::keys::STATUS, "DEVICE0", json!({})),
            ),
        ]);
        for context in ["trigger", "app", "status"] {
            outbox.register(context);
        }

        let mut painted = Vec::new();
        for pass in 0..20u32 {
            tick.pass(
                Some(&vitals(60.0 + pass as f32)),
                true,
                &keys,
                &outbox,
                Instant::now(),
            );
            painted.extend(drain(&outbox));
        }
        let of = |wanted: &str| {
            painted
                .iter()
                .filter(|(context, _)| context == wanted)
                .collect::<Vec<_>>()
        };
        assert_eq!(of("app").len(), 0, "{painted:?}");
        let trigger = of("trigger");
        assert_eq!(trigger.len(), 1, "{painted:?}");
        assert!(matches!(
            &trigger[0].1[..],
            [sd_protocol::Outbound::SetImage { payload, .. }]
                if matches!(payload.image, sd_protocol::ImageSource::Path(_))
        ));
        assert_eq!(of("status").len(), 1, "a steady Game key draws once");
    }

    #[tokio::test(start_paused = true)]
    async fn a_quantum_drive_key_goes_stale_with_the_stream() {
        let mut tick = RenderTick::new();
        let outbox = Outbox::default();
        let keys = registry(&[(
            "qd",
            KeyInstance::new(crate::keys::QUANTUM_DRIVE, "DEVICE0", json!({})),
        )]);
        outbox.register("qd");
        let start = Instant::now();
        let frozen = vitals(60.0);
        let mut last = None;
        for pass in 0..100u32 {
            tick.pass(Some(&frozen), true, &keys, &outbox, start + TICK * pass);
            if let Some((_, digest)) = titles(&outbox).into_iter().last() {
                last = Some(digest);
            }
        }
        assert!(last.expect("drawn").ends_with("~stale"));
    }

    #[tokio::test(start_paused = true)]
    async fn a_raised_crimestat_reaches_the_pilot_key_and_turns_the_dial_to_pilot() {
        use sc_telemetry_proto::v1::{ActorFrame, ActorState};
        let mut tick = RenderTick::new();
        let outbox = Outbox::default();
        let keys = registry(&[
            (
                "pl",
                KeyInstance::new(crate::keys::PILOT, "DEVICE0", json!({})),
            ),
            (
                "pld",
                KeyInstance::new(
                    crate::keys::ENCODER_PILOT,
                    "DEVICE0",
                    json!({ "pld_start": "law" }),
                ),
            ),
        ]);
        outbox.register("pl");
        outbox.register("pld");
        let start = Instant::now();
        let wanted = |level: u32| TelemetryStreamResponse {
            actor: Some(ActorFrame {
                state: Some(ActorState {
                    crime_stat: level,
                    ..ActorState::default()
                }),
                ..ActorFrame::default()
            }),
            ..TelemetryStreamResponse::default()
        };
        tick.pass(Some(&wanted(0)), true, &keys, &outbox, start);
        let first = titles(&outbox);
        assert!(first
            .iter()
            .any(|(context, digest)| context == "pl" && digest.contains("level: Some(0)")));
        assert!(first
            .iter()
            .any(|(context, digest)| context == "pld" && digest.starts_with("pilotdialLaw")));
        tick.pass(Some(&wanted(1)), true, &keys, &outbox, start + TICK);
        let raised = titles(&outbox);
        assert!(raised
            .iter()
            .any(|(context, digest)| context == "pl" && digest.contains("Raised")));
        assert!(raised
            .iter()
            .any(|(context, digest)| context == "pld" && digest.starts_with("pilotdialPilot")));
    }

    #[tokio::test(start_paused = true)]
    async fn a_flight_instrument_key_redraws_only_when_its_reading_moves() {
        let mut tick = RenderTick::new();
        let outbox = Outbox::default();
        let keys = registry(&[(
            "fi",
            KeyInstance::new(
                crate::keys::FLIGHT_INSTRUMENT,
                "DEVICE0",
                json!({ "fi_metric": "altitude" }),
            ),
        )]);
        outbox.register("fi");
        let start = Instant::now();
        let drawn = |tick: &mut RenderTick, metres: f32, pass: u32| {
            tick.pass(
                Some(&altitude(metres)),
                true,
                &keys,
                &outbox,
                start + TICK * pass,
            );
            titles(&outbox).len()
        };
        assert_eq!(drawn(&mut tick, 1200.0, 0), 1);
        assert_eq!(drawn(&mut tick, 1200.2, 1), 0, "the same metres");
        assert_eq!(drawn(&mut tick, 1250.0, 2), 1);
    }

    #[tokio::test(start_paused = true)]
    async fn the_tracked_contract_reaches_the_mission_key_and_dial() {
        let mut tick = RenderTick::new();
        let outbox = Outbox::default();
        let keys = registry(&[
            (
                "key",
                KeyInstance::new(crate::keys::MISSION, "DEVICE0", json!({})),
            ),
            (
                "dial",
                KeyInstance::new(crate::keys::ENCODER_MISSION, "DEVICE0", json!({})),
            ),
        ]);
        outbox.register("key");
        outbox.register("dial");
        let contract = TrackedContract {
            revision: 3,
            details: Some(std::sync::Arc::new(
                sc_telemetry_proto::v1::ContractDetails {
                    title: "Cargo Haul".to_owned(),
                    objectives_completed: 2,
                    objectives_total: 5,
                    ends_at_unix_ms: Some(1_000_000),
                    ..Default::default()
                },
            )),
            details_revision: 3,
        };
        tick.set_contract(Some(contract), 1_000_000 - 90_500);
        tick.pass(Some(&vitals(60.0)), true, &keys, &outbox, Instant::now());
        let digests = titles(&outbox);
        assert_eq!(digests.len(), 2, "{digests:?}");
        for (_, digest) in digests {
            assert!(digest.contains("CARGO HAUL"), "{digest}");
            assert!(digest.contains("left: Some(91)"), "{digest}");
        }
    }

    #[tokio::test(start_paused = true)]
    async fn a_refused_passphrase_locks_game_keys_until_it_is_lifted() {
        let mut tick = RenderTick::new();
        let outbox = Outbox::default();
        let keys = registry(&[(
            "trigger",
            KeyInstance::new(
                crate::keys::TRIGGER,
                "DEVICE0",
                json!({ "action_name": "v_lights" }),
            ),
        )]);
        outbox.register("trigger");
        let start = Instant::now();

        tick.set_locked(true);
        tick.pass(None, false, &keys, &outbox, start);
        let locked = titles(&outbox);
        assert_eq!(locked.len(), 1, "{locked:?}");
        assert!(locked[0].1.ends_with("locked"), "{locked:?}");

        tick.set_locked(false);
        tick.pass(None, false, &keys, &outbox, start + TICK);
        let lifted = titles(&outbox);
        assert_eq!(lifted.len(), 1, "the key draws itself again: {lifted:?}");
        assert!(!lifted[0].1.ends_with("locked"), "{lifted:?}");
    }

    #[tokio::test(start_paused = true)]
    async fn a_trigger_goes_stale_with_the_stream_and_comes_back() {
        let mut tick = RenderTick::new();
        let outbox = Outbox::default();
        let keys = registry(&[(
            "trigger",
            KeyInstance::new(
                crate::keys::TRIGGER,
                "DEVICE0",
                json!({ "action_name": "v_lights" }),
            ),
        )]);
        outbox.register("trigger");
        let start = Instant::now();
        let frozen = vitals(60.0);
        let mut digests = Vec::new();
        for pass in 0..100u32 {
            tick.pass(Some(&frozen), true, &keys, &outbox, start + TICK * pass);
            digests.extend(titles(&outbox).into_iter().map(|(_, digest)| digest));
        }
        assert_eq!(
            digests.len(),
            2,
            "the icon, then the stale icon: {digests:?}"
        );
        assert!(digests[1].ends_with("~stale"));

        tick.pass(
            Some(&vitals(61.0)),
            true,
            &keys,
            &outbox,
            start + TICK * 100,
        );
        let back = titles(&outbox);
        assert_eq!(back.len(), 1);
        assert_eq!(back[0].1, digests[0], "the same icon as before");
    }

    #[tokio::test(start_paused = true)]
    async fn a_press_effect_plays_and_settles() {
        let mut tick = RenderTick::new();
        let outbox = Outbox::default();
        let keys = registry(&[(
            "trigger",
            KeyInstance::new(
                crate::keys::TRIGGER,
                "DEVICE0",
                json!({ "action_name": "v_lights", "press_effect": "ripple" }),
            ),
        )]);
        outbox.register("trigger");
        let frame = vitals(60.0);

        tick.pass(Some(&frame), true, &keys, &outbox, Instant::now());
        assert_eq!(drain(&outbox).len(), 1, "the icon, once");

        tick.note_press("trigger");
        let mut frames = 0;
        for _ in 0..u32::from(PRESS_FRAMES) + 4 {
            tick.pass(Some(&frame), true, &keys, &outbox, Instant::now());
            frames += drain(&outbox).len();
        }
        assert_eq!(frames, usize::from(PRESS_FRAMES) + 1);
    }

    #[tokio::test(start_paused = true)]
    async fn gauges_land_in_the_gauge_drain_class() {
        let mut tick = RenderTick::new();
        let outbox = Outbox::default();
        let keys = registry(&[("key-1", gauge_key("heart_rate"))]);
        outbox.register("key-1");

        tick.pass(Some(&vitals(60.0)), true, &keys, &outbox, Instant::now());
        let (_, update) = outbox.take_next().expect("the first pass paints");
        assert_eq!(update.class, DrainClass::Gauge);
    }

    #[tokio::test(start_paused = true)]
    async fn the_tick_reports_the_stale_transition_once() {
        let mut tick = RenderTick::new();
        let outbox = Outbox::default();
        let keys = registry(&[("key-1", gauge_key("heart_rate"))]);
        outbox.register("key-1");

        let start = Instant::now();
        let frame = vitals(60.0);
        assert_eq!(
            tick.pass(Some(&frame), true, &keys, &outbox, start)
                .stale_changed,
            None
        );

        let mut transitions = Vec::new();
        for pass in 1..200u64 {
            let at = start + TICK * u32::try_from(pass).expect("fits");
            if let Some(stale) = tick
                .pass(Some(&frame), true, &keys, &outbox, at)
                .stale_changed
            {
                transitions.push((pass, stale));
            }
        }
        assert_eq!(transitions.len(), 1, "{transitions:?}");
        assert!(transitions[0].1);
        assert!(tick.is_stale());
    }

    #[tokio::test(start_paused = true)]
    async fn stale_keys_hold_their_values_rather_than_being_zeroed() {
        let mut tick = RenderTick::new();
        let outbox = Outbox::default();
        let keys = registry(&[("alt", gauge_key("alt"))]);
        outbox.register("alt");

        let start = Instant::now();
        let frame = altitude(1417.3);
        tick.pass(Some(&frame), true, &keys, &outbox, start);
        assert_eq!(titles(&outbox), vec![("alt".to_owned(), "1417".to_owned())]);

        let mut repaints = Vec::new();
        for pass in 1..200u64 {
            let at = start + TICK * u32::try_from(pass).expect("fits");
            tick.pass(Some(&frame), true, &keys, &outbox, at);
            repaints.extend(titles(&outbox));
        }
        assert!(tick.is_stale());
        assert_eq!(
            repaints,
            vec![("alt".to_owned(), "1417\u{1f}~stale".to_owned())]
        );
    }

    #[tokio::test(start_paused = true)]
    async fn a_dead_session_never_goes_stale() {
        let mut tick = RenderTick::new();
        let outbox = Outbox::default();
        let keys = HashMap::new();

        let start = Instant::now();
        let frame = vitals(60.0);
        for pass in 0..200u64 {
            let at = start + TICK * u32::try_from(pass).expect("fits");
            assert_eq!(
                tick.pass(Some(&frame), false, &keys, &outbox, at)
                    .stale_changed,
                None
            );
        }
        assert!(!tick.is_stale());
    }

    #[tokio::test(start_paused = true)]
    async fn a_death_tints_every_key_and_a_respawn_restores_them() {
        use sc_telemetry_client::{LifeEvent, LifeEvents};
        use sd_protocol::{ImageSource, Outbound};

        let mut tick = RenderTick::new();
        let outbox = Outbox::default();
        let trigger = KeyInstance::new(
            crate::keys::TRIGGER,
            "DEVICE0",
            json!({ "action_name": "v_lights" }),
        );
        let keys = registry(&[("trig", trigger), ("gauge", gauge_key("heart_rate"))]);
        outbox.register("trig");
        outbox.register("gauge");
        let frame = vitals(60.0);
        let now = Instant::now();

        tick.pass(Some(&frame), true, &keys, &outbox, now);
        let first = drain(&outbox);
        let icon = first
            .iter()
            .find(|(context, _)| context == "trig")
            .map(|(_, commands)| commands.clone())
            .expect("a trigger key shows its icon");

        tick.set_life_events(LifeEvents {
            seq: 1,
            last: Some(LifeEvent::Died),
        });
        let outcome = tick.pass(Some(&frame), true, &keys, &outbox, now + TICK);
        assert_eq!(outcome.dead_changed, Some(true));
        let tinted = drain(&outbox);
        let painted: Vec<&str> = tinted.iter().map(|(context, _)| context.as_str()).collect();
        assert!(
            painted.contains(&"trig") && painted.contains(&"gauge"),
            "{painted:?}"
        );

        tick.set_life_events(LifeEvents {
            seq: 2,
            last: Some(LifeEvent::Revived),
        });
        let outcome = tick.pass(Some(&frame), true, &keys, &outbox, now + TICK * 2);
        assert_eq!(outcome.dead_changed, Some(false));
        let restored = drain(&outbox);
        let trigger = restored
            .iter()
            .find(|(context, _)| context == "trig")
            .expect("the trigger key goes back to its own art");
        assert_eq!(trigger.1, icon, "the same icon it showed before the death");
        assert!(matches!(
            &icon[..],
            [Outbound::SetImage { payload, .. }] if matches!(payload.image, ImageSource::Path(_))
        ));

        tick.pass(Some(&frame), true, &keys, &outbox, now + TICK * 3);
        assert!(drain(&outbox).is_empty());
    }

    fn drain(outbox: &Outbox) -> Vec<(String, Vec<sd_protocol::Outbound>)> {
        let mut seen = Vec::new();
        while let Some((context, update)) = outbox.take_next() {
            outbox.commit(&context, &update.digest);
            seen.push((context, update.commands));
        }
        seen
    }
}
