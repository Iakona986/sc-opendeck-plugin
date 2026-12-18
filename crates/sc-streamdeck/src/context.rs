//! The plugin-wide game context: where the player is, which seat they hold, and what holds the game still.

use sc_telemetry_proto::v1::{
    ActorCrewRole, ActorLocomotionState, ActorOperatorMode, GameState, TelemetryStreamResponse,
    VehicleType,
};
use tokio::time::{Duration, Instant};

/// Where the player is: exactly one at a time.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Regime {
    #[default]
    Unknown,
    OnFoot,
    Eva,
    VehicleAtmo,
    VehicleSpace,
}

impl Regime {
    #[must_use]
    pub fn is_vehicle(self) -> bool {
        matches!(self, Regime::VehicleAtmo | Regime::VehicleSpace)
    }

    #[must_use]
    pub fn label(self) -> &'static str {
        match self {
            Regime::Unknown => "unknown",
            Regime::OnFoot => "on foot",
            Regime::Eva => "in EVA",
            Regime::VehicleAtmo => "in a vehicle in atmosphere",
            Regime::VehicleSpace => "in a vehicle in space",
        }
    }
}

/// The crew role of a vehicle seat, as the game reports it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Role {
    Pilot,
    Gunner,
    Crew,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum OperatorMode {
    Inactive,
    Flight,
    Combat,
    Turret,
    Missile,
    Scanning,
    Mining,
    QuantumNavigation,
    Refuel,
    Salvage,
}

impl OperatorMode {
    /// `None` for `UNSPECIFIED` and for every value the proto does not name, reserved ones included.
    #[must_use]
    pub fn from_wire(value: i32) -> Option<Self> {
        match ActorOperatorMode::try_from(value).ok()? {
            ActorOperatorMode::Unspecified => None,
            ActorOperatorMode::Inactive => Some(OperatorMode::Inactive),
            ActorOperatorMode::Flight => Some(OperatorMode::Flight),
            ActorOperatorMode::Combat => Some(OperatorMode::Combat),
            ActorOperatorMode::Turret => Some(OperatorMode::Turret),
            ActorOperatorMode::Missile => Some(OperatorMode::Missile),
            ActorOperatorMode::Scanning => Some(OperatorMode::Scanning),
            ActorOperatorMode::Mining => Some(OperatorMode::Mining),
            ActorOperatorMode::QuantumNavigation => Some(OperatorMode::QuantumNavigation),
            ActorOperatorMode::Refuel => Some(OperatorMode::Refuel),
            ActorOperatorMode::Salvage => Some(OperatorMode::Salvage),
        }
    }

    #[must_use]
    pub fn label(self) -> &'static str {
        match self {
            OperatorMode::Inactive => "inactive",
            OperatorMode::Flight => "flight",
            OperatorMode::Combat => "combat",
            OperatorMode::Turret => "turret",
            OperatorMode::Missile => "missile",
            OperatorMode::Scanning => "scanning",
            OperatorMode::Mining => "mining",
            OperatorMode::QuantumNavigation => "quantum navigation",
            OperatorMode::Refuel => "refuel",
            OperatorMode::Salvage => "salvage",
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Seat {
    pub role: Role,
    pub operator: Option<OperatorMode>,
}

/// Conditions that overlap any regime.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Flags {
    pub dead: bool,
    pub loading: bool,
    pub menu: bool,
    pub paused: bool,
    pub stale: bool,
    pub offline: bool,
}

/// What the caller knows about the session beyond the frame itself.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Trackers {
    pub live: bool,
    pub dead: bool,
    pub stale: bool,
}

impl Flags {
    /// One tick's flags; the caller supplies liveness, death and staleness.
    #[must_use]
    pub fn of(frame: Option<&TelemetryStreamResponse>, trackers: Trackers) -> Self {
        let game = frame
            .filter(|_| trackers.live)
            .and_then(|frame| frame.game.as_ref());
        let state = game.and_then(|game| GameState::try_from(game.state).ok());
        Flags {
            dead: trackers.dead,
            loading: state == Some(GameState::Loading),
            menu: state == Some(GameState::FrontEnd),
            paused: game.is_some_and(|game| game.menu_open),
            stale: trackers.stale,
            offline: !trackers.live,
        }
    }

    /// Whether these hold the regime and seat at their last values.
    #[must_use]
    pub fn freezes(self) -> bool {
        self.dead || self.loading || self.menu || self.offline
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct GameContext {
    pub regime: Regime,
    /// Set only while `regime` is a vehicle regime.
    pub seat: Option<Seat>,
    pub flags: Flags,
}

impl GameContext {
    /// One line for the app log.
    #[must_use]
    pub fn describe(&self) -> String {
        let mut text = self.regime.label().to_owned();
        if let Some(seat) = self.seat {
            text.push_str(match seat.role {
                Role::Pilot => ", pilot seat",
                Role::Gunner => ", gunner seat",
                Role::Crew => ", crew seat",
            });
            if let Some(mode) = seat.operator {
                text.push_str(", ");
                text.push_str(mode.label());
            }
        }
        text
    }
}

/// Regime and seat from one frame; `last_vehicle` stands in when a seat gets no flight data.
#[must_use]
pub fn place_of(
    frame: Option<&TelemetryStreamResponse>,
    last_vehicle: Option<Regime>,
) -> (Regime, Option<Seat>) {
    let Some(frame) = frame else {
        return (Regime::Unknown, None);
    };
    let Some(state) = frame.actor.as_ref().and_then(|actor| actor.state.as_ref()) else {
        return (Regime::Unknown, None);
    };
    match ActorLocomotionState::try_from(state.locomotion) {
        Ok(ActorLocomotionState::OnFoot) => (Regime::OnFoot, None),
        Ok(ActorLocomotionState::Eva) => (Regime::Eva, None),
        Ok(ActorLocomotionState::Seated) => {
            let role = match ActorCrewRole::try_from(state.crew_role) {
                Ok(ActorCrewRole::Pilot) => Some(Role::Pilot),
                Ok(ActorCrewRole::Gunner) => Some(Role::Gunner),
                Ok(ActorCrewRole::Crew) => Some(Role::Crew),
                Ok(ActorCrewRole::Unspecified) | Err(_) => None,
            };
            let seat = role.map(|role| Seat {
                role,
                operator: state.operator_mode.and_then(OperatorMode::from_wire),
            });
            (vehicle_regime(frame, last_vehicle), seat)
        }
        Ok(ActorLocomotionState::Unspecified) | Err(_) => (Regime::Unknown, None),
    }
}

fn vehicle_regime(frame: &TelemetryStreamResponse, last_vehicle: Option<Regime>) -> Regime {
    let vehicle = frame
        .vehicle
        .as_ref()
        .and_then(|vehicle| vehicle.state.as_ref());
    let grounded = vehicle.is_some_and(|vehicle| {
        matches!(
            VehicleType::try_from(vehicle.r#type),
            Ok(VehicleType::Ground | VehicleType::Gravlev | VehicleType::Boat)
        )
    });
    if grounded {
        return Regime::VehicleAtmo;
    }
    let Some(instruments) = vehicle
        .and_then(|vehicle| vehicle.flight.as_ref())
        .and_then(|flight| flight.instruments.as_ref())
    else {
        return last_vehicle
            .filter(|regime| regime.is_vehicle())
            .unwrap_or(Regime::VehicleAtmo);
    };
    if instruments.altitude.is_some() {
        Regime::VehicleAtmo
    } else {
        Regime::VehicleSpace
    }
}

/// How long a new regime or seat must hold before it publishes.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Delays {
    pub switch: Duration,
    /// Between atmosphere and space; a crossing that also changes the seat waits the longer delay.
    pub altitude: Duration,
}

impl Default for Delays {
    fn default() -> Self {
        Self {
            switch: Duration::from_secs(1),
            altitude: Duration::from_secs(3),
        }
    }
}

/// What one pass changed in the published context: a regime change outranks a seat change, which outranks flags.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Change {
    None,
    Flags,
    Regime,
    Seat,
}

#[derive(Clone, Copy, Debug)]
struct Pending {
    regime: Regime,
    seat: Option<Seat>,
    since: Instant,
}

/// Turns each tick's frame into the published context.
#[derive(Debug, Default)]
pub struct ContextWatch {
    published: GameContext,
    pending: Option<Pending>,
    last_vehicle: Option<Regime>,
    delays: Delays,
}

impl ContextWatch {
    pub fn set_delays(&mut self, delays: Delays) {
        self.delays = delays;
    }

    #[must_use]
    pub fn context(&self) -> GameContext {
        self.published
    }

    /// Flags publish at once; a new regime or seat publishes once it has held for its delay.
    #[must_use]
    pub fn observe(
        &mut self,
        frame: Option<&TelemetryStreamResponse>,
        flags: Flags,
        now: Instant,
    ) -> Change {
        let flags_change = if self.published.flags == flags {
            Change::None
        } else {
            Change::Flags
        };
        self.published.flags = flags;
        if flags.freezes() {
            self.pending = None;
            if flags.offline || flags.loading {
                self.last_vehicle = None;
            }
            return flags_change;
        }

        let (regime, seat) = place_of(frame, self.last_vehicle);
        match regime {
            Regime::VehicleAtmo | Regime::VehicleSpace => self.last_vehicle = Some(regime),
            Regime::OnFoot | Regime::Eva => self.last_vehicle = None,
            Regime::Unknown => {}
        }

        if regime == self.published.regime && seat == self.published.seat {
            self.pending = None;
            return flags_change;
        }

        let since = match self.pending {
            Some(pending) if pending.regime == regime && pending.seat == seat => pending.since,
            _ => {
                self.pending = Some(Pending {
                    regime,
                    seat,
                    since: now,
                });
                now
            }
        };
        if now.saturating_duration_since(since) < self.wait_for(regime, seat) {
            return flags_change;
        }

        self.pending = None;
        let regime_changed = regime != self.published.regime;
        self.published.regime = regime;
        self.published.seat = seat;
        if regime_changed {
            Change::Regime
        } else {
            Change::Seat
        }
    }

    fn wait_for(&self, regime: Regime, seat: Option<Seat>) -> Duration {
        let crosses = regime.is_vehicle()
            && self.published.regime.is_vehicle()
            && regime != self.published.regime;
        match (crosses, seat == self.published.seat) {
            (true, true) => self.delays.altitude,
            (true, false) => self.delays.altitude.max(self.delays.switch),
            (false, _) => self.delays.switch,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use sc_telemetry_proto::v1::{
        ActorCrewRole as R, ActorFrame, ActorLocomotionState as L, ActorState, GameFrame,
        VehicleFlight, VehicleFlightInstruments, VehicleFrame, VehicleState,
    };

    fn actor(locomotion: L, role: R, operator: Option<i32>) -> TelemetryStreamResponse {
        TelemetryStreamResponse {
            actor: Some(ActorFrame {
                state: Some(ActorState {
                    locomotion: locomotion as i32,
                    crew_role: role as i32,
                    operator_mode: operator,
                    ..ActorState::default()
                }),
                ..ActorFrame::default()
            }),
            ..TelemetryStreamResponse::default()
        }
    }

    fn pilot(operator: Option<ActorOperatorMode>) -> TelemetryStreamResponse {
        actor(L::Seated, R::Pilot, operator.map(|mode| mode as i32))
    }

    fn in_vehicle(
        mut frame: TelemetryStreamResponse,
        kind: VehicleType,
        altitude: Option<f32>,
    ) -> TelemetryStreamResponse {
        frame.vehicle = Some(VehicleFrame {
            state: Some(VehicleState {
                r#type: kind as i32,
                flight: Some(VehicleFlight {
                    instruments: Some(VehicleFlightInstruments {
                        altitude,
                        ..VehicleFlightInstruments::default()
                    }),
                    ..VehicleFlight::default()
                }),
                ..VehicleState::default()
            }),
        });
        frame
    }

    fn without_flight(
        mut frame: TelemetryStreamResponse,
        kind: VehicleType,
    ) -> TelemetryStreamResponse {
        frame.vehicle = Some(VehicleFrame {
            state: Some(VehicleState {
                r#type: kind as i32,
                ..VehicleState::default()
            }),
        });
        frame
    }

    fn with_game(
        mut frame: TelemetryStreamResponse,
        state: GameState,
        menu_open: bool,
    ) -> TelemetryStreamResponse {
        frame.game = Some(GameFrame {
            state: state as i32,
            menu_open,
            ..GameFrame::default()
        });
        frame
    }

    #[test]
    fn locomotion_and_crew_role_give_the_regime_and_seat() {
        let pilot_seat = Some(Seat {
            role: Role::Pilot,
            operator: None,
        });
        let crew_seat = Some(Seat {
            role: Role::Crew,
            operator: None,
        });
        let gunner_seat = Some(Seat {
            role: Role::Gunner,
            operator: None,
        });
        let mining = Some(ActorOperatorMode::Mining as i32);
        let mining_gunner_seat = Some(Seat {
            role: Role::Gunner,
            operator: Some(OperatorMode::Mining),
        });
        let cases = [
            (L::OnFoot, R::Unspecified, None, (Regime::OnFoot, None)),
            (L::OnFoot, R::Pilot, None, (Regime::OnFoot, None)),
            (L::Eva, R::Unspecified, None, (Regime::Eva, None)),
            (L::Seated, R::Pilot, None, (Regime::VehicleAtmo, pilot_seat)),
            (
                L::Seated,
                R::Gunner,
                None,
                (Regime::VehicleAtmo, gunner_seat),
            ),
            (L::Seated, R::Crew, None, (Regime::VehicleAtmo, crew_seat)),
            (L::Seated, R::Unspecified, None, (Regime::VehicleAtmo, None)),
            (L::Unspecified, R::Pilot, None, (Regime::Unknown, None)),
            (
                L::Seated,
                R::Gunner,
                mining,
                (Regime::VehicleAtmo, mining_gunner_seat),
            ),
            (
                L::Seated,
                R::Unspecified,
                mining,
                (Regime::VehicleAtmo, None),
            ),
        ];
        for (locomotion, role, operator, expected) in cases {
            assert_eq!(
                place_of(Some(&actor(locomotion, role, operator)), None),
                expected,
                "{locomotion:?} + {role:?} + {operator:?}"
            );
        }
    }

    #[test]
    fn no_actor_no_state_or_a_newer_ordinal_is_unknown() {
        assert_eq!(place_of(None, None), (Regime::Unknown, None));
        assert_eq!(
            place_of(Some(&TelemetryStreamResponse::default()), None),
            (Regime::Unknown, None)
        );
        let stateless = TelemetryStreamResponse {
            actor: Some(ActorFrame::default()),
            ..TelemetryStreamResponse::default()
        };
        assert_eq!(place_of(Some(&stateless), None), (Regime::Unknown, None));

        let mut future = actor(L::OnFoot, R::Unspecified, None);
        if let Some(state) = future.actor.as_mut().and_then(|actor| actor.state.as_mut()) {
            state.locomotion = 99;
        }
        assert_eq!(place_of(Some(&future), None), (Regime::Unknown, None));
    }

    #[test]
    fn altitude_tells_atmosphere_from_space() {
        let cases = [
            (Some(1200.0), Regime::VehicleAtmo),
            (Some(-20.0), Regime::VehicleAtmo),
            (None, Regime::VehicleSpace),
        ];
        for (altitude, expected) in cases {
            let frame = in_vehicle(pilot(None), VehicleType::Spaceship, altitude);
            assert_eq!(place_of(Some(&frame), None).0, expected, "{altitude:?}");
        }
    }

    #[test]
    fn a_ground_vehicle_is_never_in_space() {
        for kind in [VehicleType::Ground, VehicleType::Gravlev, VehicleType::Boat] {
            let frame = in_vehicle(pilot(None), kind, None);
            assert_eq!(
                place_of(Some(&frame), None).0,
                Regime::VehicleAtmo,
                "{kind:?}"
            );
        }
        let no_flight = without_flight(pilot(None), VehicleType::Ground);
        assert_eq!(
            place_of(Some(&no_flight), Some(Regime::VehicleSpace)).0,
            Regime::VehicleAtmo,
            "the ground rule wins over the last vehicle regime"
        );
        let untyped = in_vehicle(pilot(None), VehicleType::Unspecified, None);
        assert_eq!(place_of(Some(&untyped), None).0, Regime::VehicleSpace);
    }

    #[test]
    fn a_seat_with_no_flight_data_keeps_the_last_vehicle_regime() {
        let no_vehicle = pilot(None);
        assert_eq!(
            place_of(Some(&no_vehicle), Some(Regime::VehicleSpace)).0,
            Regime::VehicleSpace
        );
        assert_eq!(place_of(Some(&no_vehicle), None).0, Regime::VehicleAtmo);

        let no_flight = without_flight(pilot(None), VehicleType::Spaceship);
        assert_eq!(
            place_of(Some(&no_flight), Some(Regime::VehicleSpace)).0,
            Regime::VehicleSpace
        );
        assert_eq!(
            place_of(Some(&no_flight), Some(Regime::OnFoot)).0,
            Regime::VehicleAtmo,
            "only a vehicle regime stands in"
        );
    }

    #[test]
    fn operator_modes_map_by_name_and_anything_else_is_none() {
        use sc_telemetry_proto::v1::ActorOperatorMode as Wire;
        let named = [
            (Wire::Inactive, OperatorMode::Inactive),
            (Wire::Flight, OperatorMode::Flight),
            (Wire::Combat, OperatorMode::Combat),
            (Wire::Turret, OperatorMode::Turret),
            (Wire::Missile, OperatorMode::Missile),
            (Wire::Scanning, OperatorMode::Scanning),
            (Wire::Mining, OperatorMode::Mining),
            (Wire::QuantumNavigation, OperatorMode::QuantumNavigation),
            (Wire::Refuel, OperatorMode::Refuel),
            (Wire::Salvage, OperatorMode::Salvage),
        ];
        for (wire, mode) in named {
            assert_eq!(OperatorMode::from_wire(wire as i32), Some(mode));
            let seat = place_of(Some(&pilot(Some(wire))), None).1;
            assert_eq!(seat.and_then(|seat| seat.operator), Some(mode));
        }
        assert_eq!(OperatorMode::from_wire(Wire::Unspecified as i32), None);
        assert_eq!(
            OperatorMode::from_wire(10),
            None,
            "a reserved value is ignored"
        );
        assert_eq!(OperatorMode::from_wire(99), None);
        let unset = place_of(Some(&pilot(None)), None).1;
        assert_eq!(unset.and_then(|seat| seat.operator), None);
    }

    #[test]
    fn flags_read_the_game_section_and_the_trackers() {
        let none = Flags::default();
        let live = Trackers {
            live: true,
            ..Trackers::default()
        };
        let game = |state, menu_open| with_game(pilot(None), state, menu_open);
        assert_eq!(Flags::of(Some(&pilot(None)), live), none);
        assert_eq!(
            Flags::of(Some(&game(GameState::Loading, false)), live),
            Flags {
                loading: true,
                ..none
            }
        );
        assert_eq!(
            Flags::of(Some(&game(GameState::FrontEnd, false)), live),
            Flags { menu: true, ..none }
        );
        assert_eq!(
            Flags::of(Some(&game(GameState::InGame, true)), live),
            Flags {
                paused: true,
                ..none
            }
        );
        assert_eq!(
            Flags::of(None, Trackers { dead: true, ..live }),
            Flags { dead: true, ..none }
        );
        assert_eq!(
            Flags::of(
                None,
                Trackers {
                    stale: true,
                    ..live
                }
            ),
            Flags {
                stale: true,
                ..none
            }
        );
        assert_eq!(
            Flags::of(Some(&game(GameState::Loading, true)), Trackers::default()),
            Flags {
                offline: true,
                ..none
            },
            "a dead session's last frame says nothing"
        );
    }

    #[test]
    fn only_dead_loading_menu_and_offline_freeze() {
        let none = Flags::default();
        assert!(!none.freezes());
        for flags in [
            Flags { dead: true, ..none },
            Flags {
                loading: true,
                ..none
            },
            Flags { menu: true, ..none },
            Flags {
                offline: true,
                ..none
            },
        ] {
            assert!(flags.freezes(), "{flags:?}");
        }
        for flags in [
            Flags {
                paused: true,
                ..none
            },
            Flags {
                stale: true,
                ..none
            },
        ] {
            assert!(!flags.freezes(), "{flags:?}");
        }
    }

    #[test]
    fn gunner_frame_maps_to_gunner_role() {
        let (regime, seat) = place_of(Some(&actor(L::Seated, R::Gunner, None)), None);
        assert_eq!(regime, Regime::VehicleAtmo);
        assert_eq!(seat.map(|seat| seat.role), Some(Role::Gunner));
    }

    #[test]
    fn the_log_line_names_the_regime_seat_and_mode() {
        let context = GameContext {
            regime: Regime::VehicleSpace,
            seat: Some(Seat {
                role: Role::Crew,
                operator: Some(OperatorMode::Mining),
            }),
            flags: Flags::default(),
        };
        assert_eq!(
            context.describe(),
            "in a vehicle in space, crew seat, mining"
        );
        assert_eq!(GameContext::default().describe(), "unknown");
    }

    const ZERO: Delays = Delays {
        switch: Duration::ZERO,
        altitude: Duration::ZERO,
    };

    fn ms(millis: u64) -> Duration {
        Duration::from_millis(millis)
    }

    fn walking() -> TelemetryStreamResponse {
        actor(L::OnFoot, R::Unspecified, None)
    }

    fn settled_on(frame: &TelemetryStreamResponse) -> ContextWatch {
        let mut watch = ContextWatch::default();
        watch.set_delays(ZERO);
        assert_ne!(
            watch.observe(Some(frame), Flags::default(), Instant::now()),
            Change::None
        );
        watch.set_delays(Delays::default());
        watch
    }

    #[test]
    fn a_new_regime_publishes_after_the_switch_delay() {
        let mut watch = ContextWatch::default();
        let start = Instant::now();
        let live = Flags::default();
        assert_eq!(watch.observe(Some(&walking()), live, start), Change::None);
        assert_eq!(
            watch.observe(Some(&walking()), live, start + ms(999)),
            Change::None
        );
        assert_eq!(watch.context().regime, Regime::Unknown);
        assert_eq!(
            watch.observe(Some(&walking()), live, start + ms(1000)),
            Change::Regime
        );
        assert_eq!(watch.context().regime, Regime::OnFoot);
        assert_eq!(
            watch.observe(Some(&walking()), live, start + ms(1075)),
            Change::None
        );
    }

    #[test]
    fn atmosphere_to_space_waits_the_altitude_delay() {
        let atmo = in_vehicle(pilot(None), VehicleType::Spaceship, Some(900.0));
        let space = in_vehicle(pilot(None), VehicleType::Spaceship, None);
        let mut watch = settled_on(&atmo);
        let start = Instant::now();
        let live = Flags::default();
        assert_eq!(watch.observe(Some(&space), live, start), Change::None);
        assert_eq!(
            watch.observe(Some(&space), live, start + ms(2999)),
            Change::None
        );
        assert_eq!(
            watch.observe(Some(&space), live, start + ms(3000)),
            Change::Regime
        );
        assert_eq!(watch.context().regime, Regime::VehicleSpace);
    }

    #[test]
    fn an_operator_mode_change_waits_the_switch_delay() {
        let mut watch = settled_on(&pilot(Some(ActorOperatorMode::Flight)));
        let mining = pilot(Some(ActorOperatorMode::Mining));
        let start = Instant::now();
        let live = Flags::default();
        assert_eq!(watch.observe(Some(&mining), live, start), Change::None);
        assert_eq!(
            watch.observe(Some(&mining), live, start + ms(999)),
            Change::None
        );
        assert_eq!(
            watch.observe(Some(&mining), live, start + ms(1000)),
            Change::Seat
        );
        assert_eq!(
            watch.context().seat.and_then(|seat| seat.operator),
            Some(OperatorMode::Mining)
        );
    }

    #[test]
    fn rapid_operator_cycling_publishes_only_once_it_settles() {
        use sc_telemetry_proto::v1::ActorOperatorMode as Wire;
        let mut watch = settled_on(&pilot(Some(Wire::Flight)));
        let cycle = [Wire::Mining, Wire::Flight, Wire::Combat].map(|mode| pilot(Some(mode)));
        let live = Flags::default();
        let mut now = Instant::now();
        let mut changes = Vec::new();
        for _ in 0..5 {
            for frame in &cycle {
                for _ in 0..3 {
                    changes.push(watch.observe(Some(frame), live, now));
                    now += crate::tick::TICK;
                }
            }
        }
        assert!(
            changes.iter().all(|change| *change == Change::None),
            "{changes:?}"
        );

        let mining = pilot(Some(Wire::Mining));
        let mut settled = Vec::new();
        for _ in 0..15 {
            settled.push(watch.observe(Some(&mining), live, now));
            now += crate::tick::TICK;
        }
        assert_eq!(
            settled
                .iter()
                .filter(|change| **change != Change::None)
                .count(),
            1,
            "{settled:?}"
        );
    }

    #[test]
    fn freezing_flags_publish_at_once_and_hold_regime_and_seat() {
        let seated = in_vehicle(pilot(None), VehicleType::Spaceship, Some(10.0));
        let none = Flags::default();
        for freeze in [
            Flags { dead: true, ..none },
            Flags {
                loading: true,
                ..none
            },
            Flags { menu: true, ..none },
            Flags {
                offline: true,
                ..none
            },
        ] {
            let mut watch = settled_on(&walking());
            let start = Instant::now();
            assert_eq!(
                watch.observe(Some(&seated), freeze, start),
                Change::Flags,
                "{freeze:?}"
            );
            assert_eq!(
                watch.observe(Some(&seated), freeze, start + ms(5000)),
                Change::None
            );
            assert_eq!(
                watch.context().regime,
                Regime::OnFoot,
                "{freeze:?} holds the regime"
            );
            assert_eq!(
                watch.observe(Some(&seated), none, start + ms(5075)),
                Change::Flags
            );
            assert_eq!(
                watch.observe(Some(&seated), none, start + ms(6074)),
                Change::None,
                "the delay starts again once the freeze ends"
            );
            assert_eq!(
                watch.observe(Some(&seated), none, start + ms(6075)),
                Change::Regime
            );
        }
    }

    #[test]
    fn paused_and_stale_freeze_nothing() {
        let seated = in_vehicle(pilot(None), VehicleType::Spaceship, Some(10.0));
        let none = Flags::default();
        for open in [
            Flags {
                paused: true,
                ..none
            },
            Flags {
                stale: true,
                ..none
            },
        ] {
            let mut watch = settled_on(&walking());
            let start = Instant::now();
            assert_eq!(
                watch.observe(Some(&seated), open, start),
                Change::Flags,
                "{open:?}"
            );
            assert_eq!(
                watch.observe(Some(&seated), open, start + ms(1000)),
                Change::Regime
            );
        }
    }

    #[test]
    fn unknown_waits_like_any_other_regime() {
        let nobody = TelemetryStreamResponse::default();
        let mut watch = settled_on(&walking());
        let start = Instant::now();
        let live = Flags::default();
        assert_eq!(watch.observe(Some(&nobody), live, start), Change::None);
        assert_eq!(
            watch.observe(Some(&nobody), live, start + ms(900)),
            Change::None
        );
        assert_eq!(
            watch.observe(Some(&walking()), live, start + ms(975)),
            Change::None
        );
        assert_eq!(
            watch.context().regime,
            Regime::OnFoot,
            "a brief Unknown is dropped"
        );
        assert_eq!(
            watch.observe(Some(&nobody), live, start + ms(1050)),
            Change::None
        );
        assert_eq!(
            watch.observe(Some(&nobody), live, start + ms(2050)),
            Change::Regime
        );
        assert_eq!(watch.context().regime, Regime::Unknown);
    }

    #[test]
    fn a_seat_that_loses_its_flight_data_keeps_its_regime() {
        let mut watch = settled_on(&in_vehicle(pilot(None), VehicleType::Spaceship, None));
        let bare = without_flight(pilot(None), VehicleType::Spaceship);
        let start = Instant::now();
        for tick in 0..30 {
            assert_eq!(
                watch.observe(
                    Some(&bare),
                    Flags::default(),
                    start + crate::tick::TICK * tick
                ),
                Change::None
            );
        }
        assert_eq!(watch.context().regime, Regime::VehicleSpace);
    }

    #[test]
    fn a_zero_delay_publishes_on_the_first_pass_and_new_delays_publish_nothing() {
        let mut watch = ContextWatch::default();
        watch.set_delays(ZERO);
        let start = Instant::now();
        assert_eq!(
            watch.observe(Some(&walking()), Flags::default(), start),
            Change::Regime
        );
        watch.set_delays(Delays::default());
        assert_eq!(
            watch.observe(Some(&walking()), Flags::default(), start),
            Change::None
        );
    }

    #[test]
    fn the_default_delays_are_one_and_three_seconds() {
        assert_eq!(
            Delays::default(),
            Delays {
                switch: Duration::from_secs(1),
                altitude: Duration::from_secs(3),
            }
        );
    }

    #[test]
    fn space_to_atmosphere_waits_the_altitude_delay() {
        let space = in_vehicle(pilot(None), VehicleType::Spaceship, None);
        let atmo = in_vehicle(pilot(None), VehicleType::Spaceship, Some(900.0));
        let mut watch = settled_on(&space);
        let start = Instant::now();
        let live = Flags::default();
        assert_eq!(watch.observe(Some(&atmo), live, start), Change::None);
        assert_eq!(
            watch.observe(Some(&atmo), live, start + ms(2999)),
            Change::None
        );
        assert_eq!(
            watch.observe(Some(&atmo), live, start + ms(3000)),
            Change::Regime
        );
        assert_eq!(watch.context().regime, Regime::VehicleAtmo);
    }

    #[test]
    fn a_crossing_with_a_seat_change_waits_the_longer_delay() {
        use sc_telemetry_proto::v1::ActorOperatorMode as Wire;
        let atmo = in_vehicle(
            pilot(Some(Wire::Flight)),
            VehicleType::Spaceship,
            Some(900.0),
        );
        let space = in_vehicle(pilot(Some(Wire::Flight)), VehicleType::Spaceship, None);
        let mining = in_vehicle(pilot(Some(Wire::Mining)), VehicleType::Spaceship, None);
        let mut watch = settled_on(&atmo);
        let start = Instant::now();
        let live = Flags::default();
        assert_eq!(watch.observe(Some(&space), live, start), Change::None);
        let mut now = start + ms(500);
        while now < start + ms(3500) {
            assert_eq!(
                watch.observe(Some(&mining), live, now),
                Change::None,
                "{:?}",
                now - start
            );
            now += crate::tick::TICK;
        }
        assert_eq!(
            watch.observe(Some(&mining), live, start + ms(3500)),
            Change::Regime
        );
        assert_eq!(watch.context().regime, Regime::VehicleSpace);
        assert_eq!(
            watch.context().seat.and_then(|seat| seat.operator),
            Some(OperatorMode::Mining)
        );
    }

    #[test]
    fn new_delays_apply_to_a_pending_change() {
        let live = Flags::default();
        let start = Instant::now();

        let mut shortened = ContextWatch::default();
        assert_eq!(
            shortened.observe(Some(&walking()), live, start),
            Change::None
        );
        shortened.set_delays(ZERO);
        assert_eq!(
            shortened.observe(Some(&walking()), live, start + ms(500)),
            Change::Regime
        );

        let mut lengthened = ContextWatch::default();
        assert_eq!(
            lengthened.observe(Some(&walking()), live, start),
            Change::None
        );
        lengthened.set_delays(Delays {
            switch: Duration::from_secs(3),
            ..Delays::default()
        });
        assert_eq!(
            lengthened.observe(Some(&walking()), live, start + ms(1000)),
            Change::None
        );
        assert_eq!(
            lengthened.observe(Some(&walking()), live, start + ms(3000)),
            Change::Regime
        );
    }

    #[test]
    fn loading_forgets_the_last_vehicle_regime() {
        let mut watch = settled_on(&in_vehicle(pilot(None), VehicleType::Spaceship, None));
        let bare = without_flight(pilot(None), VehicleType::Spaceship);
        let loading = Flags {
            loading: true,
            ..Flags::default()
        };
        let start = Instant::now();
        assert_eq!(watch.observe(None, loading, start), Change::Flags);
        assert_eq!(
            watch.observe(Some(&bare), Flags::default(), start + ms(75)),
            Change::Flags
        );
        assert_eq!(
            watch.observe(Some(&bare), Flags::default(), start + ms(3075)),
            Change::Regime
        );
        assert_eq!(watch.context().regime, Regime::VehicleAtmo);
    }
}
