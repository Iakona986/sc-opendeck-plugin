//! Demo mode: a synthetic telemetry stream for trying keys without the game.

use std::f32::consts::TAU;

use sc_telemetry_client::{LifeEvent, LifeEvents};
use sc_telemetry_proto::v1::{
    countermeasures::CountermeasureType,
    vehicle_annunciator::AnnunciatorState,
    vehicle_door_state::{DoorLockState, DoorOpenState},
    ActorContract, ActorCrewRole, ActorEnvironment, ActorFrame, ActorLocation,
    ActorLocomotionState, ActorOperatorMode, ActorState, ActorVitals, Availability, AxisFeedback,
    ContractDetails, ContractObjective, Countermeasures, FeedbackAxes, ForceFeedbackFrame,
    FrameHeader, GameDebugInfo, GameFrame, GameState, Gauge, LocationName, NetworkStats,
    QuantumTravelState, ServerPerformance, TelemetryStreamResponse, TurretFrame,
    VehicleAnnunciator, VehicleComponentDeploymentState, VehicleDoorState, VehicleFlight,
    VehicleFlightInstruments, VehicleFlightSettings, VehicleFlightState, VehicleFrame,
    VehicleMasterMode, VehicleMasterModeState, VehiclePowerState, VehicleQuantumTravel,
    VehicleShields, VehicleState, VehicleThrusterBoost, VehicleType, VideoMemory, WeaponState,
    WeaponsFrame, WeaponsSettings,
};
use tokio::time::{Duration, Instant};

pub const DEATH_EVERY: Duration = Duration::from_secs(45);
pub const DEATH_FOR: Duration = Duration::from_secs(8);

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum DemoMode {
    #[default]
    Off,
    Data,
    DataAndDeaths,
}

impl DemoMode {
    #[must_use]
    pub fn parse(text: &str) -> Option<Self> {
        match text {
            "" | "off" => Some(DemoMode::Off),
            "data" => Some(DemoMode::Data),
            "deaths" => Some(DemoMode::DataAndDeaths),
            _ => None,
        }
    }

    #[must_use]
    pub fn is_on(self) -> bool {
        self != DemoMode::Off
    }
}

#[derive(Debug)]
pub struct Demo {
    started: Instant,
    /// The wall clock at `started`, in Unix milliseconds, for contract end times.
    started_ms: i64,
    /// When set, the content of every frame is `frame_at` this many seconds in.
    pinned: Option<f32>,
}

impl Demo {
    #[must_use]
    pub fn new(now: Instant) -> Self {
        let started_ms = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map_or(0, |since| i64::try_from(since.as_millis()).unwrap_or(0));
        Self {
            started: now,
            started_ms,
            pinned: None,
        }
    }

    /// A demo whose content stays at `at` seconds; only the frame sequence keeps counting.
    #[must_use]
    pub fn pinned(now: Instant, at: f32) -> Self {
        Self {
            pinned: Some(at),
            ..Self::new(now)
        }
    }

    #[must_use]
    pub fn frame(&self, now: Instant) -> TelemetryStreamResponse {
        let wall_ms = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map_or(0, |since| i64::try_from(since.as_millis()).unwrap_or(0));
        self.frame_with_wall(now, wall_ms)
    }

    fn frame_with_wall(&self, now: Instant, wall_ms: i64) -> TelemetryStreamResponse {
        let elapsed = now.saturating_duration_since(self.started).as_secs_f32();
        let t = self.pinned.unwrap_or(elapsed);
        let mut frame = frame_at(t);
        if self.pinned.is_some() {
            if let Some(header) = frame.header.as_mut() {
                #[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)]
                // 20 frames a second
                {
                    header.sequence = (elapsed.max(0.0) * 20.0) as u64;
                }
            }
        }
        let details = frame
            .actor
            .as_mut()
            .and_then(|actor| actor.state.as_mut())
            .and_then(|state| state.tracked_contract.as_mut())
            .and_then(|contract| contract.details.as_mut());
        if let Some(ends) = details.and_then(|details| details.ends_at_unix_ms.as_mut()) {
            if self.pinned.is_some() {
                #[allow(clippy::cast_possible_truncation)] // milliseconds
                let pinned_ms = (t * 1000.0) as i64;
                *ends += wall_ms - pinned_ms;
            } else {
                *ends += self.started_ms;
            }
        }
        frame
    }

    #[must_use]
    pub fn life(&self, now: Instant, deaths: bool) -> LifeEvents {
        if !deaths {
            return LifeEvents::default();
        }
        let elapsed = now.saturating_duration_since(self.started);
        let cycle = DEATH_EVERY.as_millis();
        let cycles = elapsed.as_millis() / cycle;
        let into = elapsed.as_millis() % cycle;
        let (seq, last) = match (cycles, into) {
            (0, _) => (0, None),
            (n, t) if t < DEATH_FOR.as_millis() => (n * 2 - 1, Some(LifeEvent::Died)),
            (n, _) => (n * 2, Some(LifeEvent::Revived)),
        };
        LifeEvents {
            seq: u64::try_from(seq).unwrap_or(u64::MAX),
            last,
        }
    }
}

fn wave(t: f32, period: f32, phase: f32) -> f32 {
    0.5 + 0.5 * (TAU * (t / period + phase)).sin()
}

fn drift(t: f32, period: f32, phase: f32) -> f32 {
    (0.7 * wave(t, period, phase) + 0.3 * wave(t, period / 3.7, phase * 2.3)).clamp(0.0, 1.0)
}

fn master_mode(t: f32) -> VehicleMasterModeState {
    const MODES: [VehicleMasterMode; 3] = [
        VehicleMasterMode::Navigation,
        VehicleMasterMode::Scm,
        VehicleMasterMode::Unspecified,
    ];
    let at = t.rem_euclid(36.0);
    #[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)] // 0..3
    let index = ((at / 12.0) as usize).min(2);
    VehicleMasterModeState {
        mode: MODES[index] as i32,
        spooled: at - 12.0 * index as f32 >= 3.0,
    }
}

fn operator_mode(t: f32) -> ActorOperatorMode {
    const MODES: [ActorOperatorMode; 5] = [
        ActorOperatorMode::Flight,
        ActorOperatorMode::Combat,
        ActorOperatorMode::Missile,
        ActorOperatorMode::Scanning,
        ActorOperatorMode::QuantumNavigation,
    ];
    #[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)] // 0..5
    let index = ((t.rem_euclid(45.0) / 9.0) as usize).min(MODES.len() - 1);
    MODES[index]
}

fn place(id: &str, display_name: &str) -> LocationName {
    LocationName {
        id: id.to_owned(),
        display_name: display_name.to_owned(),
    }
}

const CONTRACT_CYCLE: f32 = 80.0;

/// Seconds per CrimeStat step: up from clean to five and back down, one level at a time.
const CRIME_STEP: f32 = 12.0;

#[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)] // a step count
fn crime_stat(t: f32) -> u32 {
    let step = (t / CRIME_STEP) as u32 % 10;
    if step <= 5 {
        step
    } else {
        10 - step
    }
}

/// A contract taken, worked through and finished every cycle; its end time counts from the demo's start.
fn contract(t: f32) -> Option<ActorContract> {
    let at = t.rem_euclid(CONTRACT_CYCLE);
    #[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)] // whole cycles so far
    let base = (t / CONTRACT_CYCLE) as u32 * 10;
    #[allow(clippy::cast_possible_truncation)] // milliseconds since the demo started
    let ends = ((t - at + 180.0) * 1000.0) as i64;
    let details = |done: u32, objective: Option<&str>| ContractDetails {
        contract_id: "demo_cargo_haul".to_owned(),
        title: "Cargo Haul".to_owned(),
        giver_name: "Covalex".to_owned(),
        current_objective: objective.map(|text| ContractObjective {
            text: text.to_owned(),
        }),
        objectives_completed: done,
        objectives_total: 3,
        ends_at_unix_ms: Some(ends),
    };
    let (revision, details) = match at {
        at if at < 8.0 => return None,
        at if at < 10.0 => (base + 1, None),
        at if at < 30.0 => (
            base + 2,
            Some(details(
                0,
                Some("Pick up 4 SCU of medical supplies at Lorville"),
            )),
        ),
        at if at < 50.0 => (
            base + 3,
            Some(details(
                1,
                Some("Deliver 4 SCU of medical supplies to Port Tressler cargo bay 2"),
            )),
        ),
        at if at < 52.0 => (base + 4, None),
        at if at < 70.0 => (
            base + 4,
            Some(details(2, Some("Return to Port Tressler for payment"))),
        ),
        _ => (base + 5, Some(details(3, None))),
    };
    Some(ActorContract { revision, details })
}

fn quantum_travel(t: f32) -> VehicleQuantumTravel {
    // One trip per master-mode cycle: the drive spools and calibrates while the ship is in NAV.
    let at = t.rem_euclid(36.0);
    let (state, spool, calibration) = match at {
        at if at < 3.0 => (QuantumTravelState::Idle, 0.0, 0.0),
        at if at < 6.0 => (QuantumTravelState::Idle, (at - 3.0) / 3.0, 0.0),
        at if at < 7.0 => (QuantumTravelState::Idle, 1.0, 0.0),
        at if at < 10.0 => (QuantumTravelState::Idle, 1.0, (at - 7.0) / 3.0),
        at if at < 12.0 => (QuantumTravelState::Idle, 1.0, 1.0),
        at if at < 16.0 => (QuantumTravelState::Aligning, 1.0, 1.0),
        at if at < 28.0 => (QuantumTravelState::Traveling, 1.0, 1.0),
        _ => (QuantumTravelState::Cooldown, 0.0, 0.0),
    };
    let targeted = at >= 6.5 && state != QuantumTravelState::Cooldown;
    VehicleQuantumTravel {
        state: state as i32,
        spool_ratio: spool,
        calibration_ratio: calibration,
        destination: targeted.then(|| place("Stanton2b", "Daymar")),
        eta_seconds: (state == QuantumTravelState::Traveling).then_some((28.0 - at) * 15.0),
        remaining_distance_m: (state == QuantumTravelState::Traveling)
            .then(|| 18.3e9 * f64::from((28.0 - at) / 12.0)),
    }
}

fn pulse(t: f32, period: f32, phase: f32, duty: f32) -> bool {
    ((t / period + phase).rem_euclid(1.0)) < duty
}

fn availability(t: f32, period: f32, phase: f32) -> Option<Availability> {
    Some(Availability {
        enabled: pulse(t, period, phase, 0.6),
        active: pulse(t, period, phase, 0.45),
    })
}

fn deployment(t: f32, period: f32, phase: f32) -> i32 {
    use VehicleComponentDeploymentState as D;
    let quarter = ((t / period + phase).rem_euclid(1.0) * 4.0) as u8;
    let state = match quarter {
        0 => D::Retracted,
        1 => D::Deploying,
        2 => D::Deployed,
        _ => D::Retracting,
    };
    state as i32
}

fn annunciator(t: f32, index: u8) -> i32 {
    use AnnunciatorState as A;
    let slot = ((t / 3.0) as u32 + u32::from(index) * 3) % 30;
    let state = match slot {
        0 => A::MinorFlashing,
        1 => A::MinorOn,
        2 => A::MajorFlashing,
        3 => A::MajorOn,
        4 => A::Off,
        _ => A::Nominal,
    };
    state as i32
}

fn gauge(current: f32, max: f32) -> Option<Gauge> {
    Some(Gauge { current, max })
}

fn axis(t: f32, phase: f32) -> Option<AxisFeedback> {
    Some(AxisFeedback {
        resistance: drift(t, 7.0, phase),
        damping: drift(t, 11.0, phase + 0.3),
    })
}

fn axes(t: f32, phase: f32) -> Option<FeedbackAxes> {
    Some(FeedbackAxes {
        x: axis(t, phase),
        y: axis(t, phase + 0.2),
        z: axis(t, phase + 0.4),
    })
}

fn boost_cycle(t: f32) -> VehicleThrusterBoost {
    const PERIOD: f32 = 20.0;
    const SPOOL_START: f32 = 5.0;
    const SPOOL_TIME: f32 = 1.5;
    const BURN_END: f32 = 15.0;
    const RECHARGE: f32 = 8.0;
    let at = t.rem_euclid(PERIOD);
    let resting = if at >= BURN_END {
        at - BURN_END
    } else {
        at + PERIOD - BURN_END
    };
    let (engaged, output, reserves) = if !(SPOOL_START..BURN_END).contains(&at) {
        (false, 0.0, 0.1 + 0.9 * (resting / RECHARGE).min(1.0))
    } else if at < SPOOL_START + SPOOL_TIME {
        (true, (at - SPOOL_START) / SPOOL_TIME, 1.0)
    } else {
        let burnt = (at - SPOOL_START - SPOOL_TIME) / (BURN_END - SPOOL_START - SPOOL_TIME);
        (true, 1.0, 1.0 - 0.9 * burnt)
    };
    let reserves = reserves.clamp(0.0, 1.0);
    VehicleThrusterBoost {
        engaged,
        output,
        reserves,
        critical: reserves < 0.2,
    }
}

#[must_use]
#[allow(clippy::too_many_lines)] // one literal per proto message, which is the readable shape
pub fn frame_at(t: f32) -> TelemetryStreamResponse {
    let boost = boost_cycle(t);
    TelemetryStreamResponse {
        header: Some(FrameHeader {
            #[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)] // 20 frames a second
            sequence: (t.max(0.0) * 20.0) as u64,
            game_time_unix_ms: 0,
        }),
        vehicle: Some(VehicleFrame {
            state: Some(VehicleState {
                name: "Idris-P Demo".to_owned(),
                class_name: "AEGS_Idris_P".to_owned(),
                manufacturer: "Aegis Dynamics".to_owned(),
                r#type: VehicleType::Spaceship as i32,
                lights_enabled: pulse(t, 20.0, 0.0, 0.5),
                doors: Some(VehicleDoorState {
                    open_state: if pulse(t, 24.0, 0.25, 0.5) {
                        DoorOpenState::Opened
                    } else {
                        DoorOpenState::Closed
                    } as i32,
                    lock_state: if pulse(t, 30.0, 0.6, 0.5) {
                        DoorLockState::Locked
                    } else {
                        DoorLockState::Unlocked
                    } as i32,
                }),
                annunciators: Some(VehicleAnnunciator {
                    pwr: annunciator(t, 0),
                    wpn: annunciator(t, 1),
                    thr: annunciator(t, 2),
                    shld: annunciator(t, 3),
                    cool: annunciator(t, 4),
                    qdrv: annunciator(t, 5),
                    radr: annunciator(t, 6),
                    prox: annunciator(t, 7),
                    hit: annunciator(t, 8),
                    misl: annunciator(t, 9),
                }),
                flight: Some(VehicleFlight {
                    state: Some(VehicleFlightState {
                        is_landed: pulse(t, 40.0, 0.0, 0.3),
                        gear: Some(deployment(t, 16.0, 0.0)),
                        vtol: Some(deployment(t, 22.0, 0.3)),
                        transformation: Some(deployment(t, 28.0, 0.6)),
                    }),
                    settings: Some(VehicleFlightSettings {
                        ifcs_coupled: availability(t, 18.0, 0.0),
                        ifcs_esp: availability(t, 21.0, 0.2),
                        ifcs_gravity_compensation: availability(t, 25.0, 0.4),
                        ifcs_g_safe: availability(t, 19.0, 0.6),
                        ifcs_cruise_mode: availability(t, 33.0, 0.1),
                        ifcs_spacebreak_enables_boost: pulse(t, 27.0, 0.5, 0.5),
                        ifcs_speed_limiter: availability(t, 23.0, 0.7),
                        ifcs_proximity_assist: availability(t, 17.0, 0.3),
                        ifcs_proximity_assist_landing: availability(t, 29.0, 0.8),
                        ifcs_stability: availability(t, 31.0, 0.5),
                        ifcs_core: availability(t, 60.0, 0.9),
                        advanced_hud_enabled_scm: pulse(t, 26.0, 0.2, 0.5),
                        advanced_hud_enabled_nav: pulse(t, 26.0, 0.7, 0.5),
                        advanced_hud_labels: pulse(t, 35.0, 0.1, 0.6),
                        course_prediction: pulse(t, 37.0, 0.4, 0.5),
                        ifcs_wind_compensation: availability(t, 39.0, 0.2),
                        ifcs_g_safe_disabled_by_boost: pulse(t, 14.0, 0.0, 0.2),
                        ifcs_command_behaviour: availability(t, 41.0, 0.6),
                        flight_light_amplification: pulse(t, 32.0, 0.3, 0.4),
                    }),
                    instruments: Some(VehicleFlightInstruments {
                        speed: 40.0 + 1180.0 * drift(t, 30.0, 0.0),
                        hydrogen_fuel: 0.08 + 0.92 * drift(t, 60.0, 0.25),
                        quantum_fuel: Some(0.1 + 0.9 * drift(t, 75.0, 0.6)),
                        g_meter: gauge(0.6 + 7.4 * drift(t, 9.0, 0.1), 9.0),
                        boost: Some(boost),
                        altitude: (drift(t, 90.0, 0.4) <= 0.85)
                            .then(|| 250.0 + 9_500.0 * drift(t, 90.0, 0.4)),
                        radar_altitude: 20.0 + 1_800.0 * drift(t, 45.0, 0.7),
                        vertical_speed_indicator: 180.0 * (TAU * t / 25.0).sin(),
                        atmospheric_density: 1.2 * drift(t, 80.0, 0.3),
                        heading: (t * 6.0).rem_euclid(360.0),
                    }),
                }),
                power: Some(VehiclePowerState {
                    powerplants: true,
                    engines: pulse(t, 34.0, 0.0, 0.8),
                    weapons: pulse(t, 26.0, 0.3, 0.6),
                    coolers: true,
                    life_support: true,
                    gravity_generators: pulse(t, 50.0, 0.5, 0.9),
                    sensors: true,
                    shield_generators: pulse(t, 22.0, 0.6, 0.7),
                    shield_emitters: pulse(t, 22.0, 0.65, 0.7),
                }),
                shields: Some(VehicleShields {
                    level: drift(t, 19.0, 0.2),
                    faces: (0..4u8)
                        .map(|face| drift(t, 13.0 + f32::from(face) * 3.0, 0.15 * f32::from(face)))
                        .collect(),
                }),
                health: Some(0.4 + 0.6 * drift(t, 47.0, 0.4)),
                master_mode: Some(master_mode(t)),
                quantum_travel: Some(quantum_travel(t)),
            }),
        }),
        weapons: Some(WeaponsFrame {
            settings: Some(WeaponsSettings {
                fallback_convergence_distance: pulse(t, 20.0, 0.0, 0.5),
                magnified_ui: pulse(t, 25.0, 0.2, 0.5),
                precision_lines: pulse(t, 30.0, 0.4, 0.5),
                staggered_fire: pulse(t, 18.0, 0.6, 0.5),
                use_lag_pips: pulse(t, 22.0, 0.1, 0.5),
                use_single_pips: pulse(t, 27.0, 0.3, 0.5),
                use_fading_pips: pulse(t, 33.0, 0.5, 0.5),
                gimbals_locked: pulse(t, 15.0, 0.7, 0.5),
            }),
            preset_index: ((t / 10.0) as u32) % 3,
            preset_name: ["All Weapons", "Ballistics", "Energy"][((t / 10.0) as usize) % 3]
                .to_owned(),
            weapons: (0..4u8)
                .map(|index| WeaponState {
                    name: format!("Gun {}", index + 1),
                    is_powered: pulse(t, 20.0, f32::from(index) * 0.2, 0.8),
                    ready_to_fire: pulse(t, 3.0, f32::from(index) * 0.25, 0.7),
                    contained_in_preset: index < 3,
                })
                .collect(),
            countermeasures: vec![
                Countermeasures {
                    r#type: CountermeasureType::Decoy as i32,
                    amount: 24 - ((t / 4.0) as u32 % 25),
                },
                Countermeasures {
                    r#type: CountermeasureType::Noise as i32,
                    amount: 12 - ((t / 7.0) as u32 % 13),
                },
            ],
        }),
        events: None,
        actor: Some(ActorFrame {
            vitals: Some(ActorVitals {
                health: gauge(15.0 + 85.0 * drift(t, 40.0, 0.2), 100.0),
                oxygen: gauge(0.1 + 0.9 * drift(t, 55.0, 0.5), 1.0),
                hunger: gauge(100.0 * drift(t, 120.0, 0.1), 100.0),
                thirst: gauge(100.0 * drift(t, 100.0, 0.7), 100.0),
                body_temperature: gauge(36.0 + 3.0 * drift(t, 70.0, 0.3), 42.0),
                heart_rate: 60.0 + 80.0 * drift(t, 20.0, 0.0),
                gravity: 0.2 + 1.3 * drift(t, 65.0, 0.4),
                pressure: 0.3 + 0.9 * drift(t, 85.0, 0.6),
                intoxication_level: ((t / 15.0) as i32) % 4,
            }),
            state: Some(ActorState {
                locomotion: ActorLocomotionState::Seated as i32,
                crew_role: ActorCrewRole::Pilot as i32,
                seat_name: "Pilot Seat".to_owned(),
                uec_balance: 125_000 + (t * 37.0) as i64,
                operator_mode: Some(operator_mode(t) as i32),
                location: Some(ActorLocation {
                    hierarchy: vec![
                        place("Stanton", "Stanton"),
                        place("Stanton2", "Crusader"),
                        place("Stanton2_Orison", "Orison"),
                    ],
                    jurisdiction: Some(place("Jurisdiction_Crusader", "Crusader Industries")),
                    armistice_zone: pulse(t, 60.0, 0.0, 0.5),
                }),
                tracked_contract: contract(t),
                crime_stat: crime_stat(t),
                player_name: "CMDR_VEGA".to_owned(),
            }),
            environment: Some(ActorEnvironment {
                external_temperature: -80.0 + 160.0 * drift(t, 95.0, 0.2),
                ambient_radiation_rate: 0.5 * drift(t, 35.0, 0.8),
                breathable_atmosphere: pulse(t, 60.0, 0.0, 0.5),
            }),
        }),
        force_feedback: Some(ForceFeedbackFrame {
            angular: axes(t, 0.0),
            linear: axes(t, 0.5),
            gunfire: if pulse(t, 2.0, 0.0, 0.3) { 0.8 } else { 0.0 },
            stick_shaker: drift(t, 13.0, 0.9) * 0.6,
        }),
        turret: Some(TurretFrame {
            light_amplification: pulse(t, 32.0, 0.3, 0.4),
        }),
        game: Some(GameFrame {
            state: GameState::InGame as i32,
            menu_open: false,
            game_mode: "SC_Default".to_owned(),
            debug: Some(debug_info(t)),
        }),
    }
}

/// Debug statistics that drift like a session's: the GPU, then the main thread, sets the pace.
fn debug_info(t: f32) -> GameDebugInfo {
    let fps = 45.0 + 30.0 * drift(t, 12.0, 0.3);
    let frame_time_ms = 1000.0 / fps;
    GameDebugInfo {
        fps,
        frame_time_ms,
        main_thread_ms: frame_time_ms * (0.55 + 0.4 * drift(t, 30.0, 0.0)),
        render_thread_ms: frame_time_ms * 0.5,
        gpu_ms: Some(frame_time_ms * (0.95 - 0.4 * drift(t, 30.0, 0.0))),
        vram: Some(VideoMemory {
            #[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)] // megabytes
            used_mb: (5800.0 + 1600.0 * drift(t, 90.0, 0.2)) as u32,
            budget_mb: 8192,
        }),
        network: Some(NetworkStats {
            ping_ms: 28.0 + 60.0 * drift(t, 25.0, 0.6),
            packet_loss_percent: if pulse(t, 40.0, 0.0, 0.15) { 2.5 } else { 0.0 },
            #[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)] // bits a second
            bits_per_second_in: (250_000.0 + 2_000_000.0 * drift(t, 17.0, 0.1)) as u32,
            #[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)] // bits a second
            bits_per_second_out: (40_000.0 + 60_000.0 * drift(t, 11.0, 0.5)) as u32,
        }),
        server: Some(ServerPerformance {
            fps: 18.0 + 12.0 * drift(t, 35.0, 0.3),
            min_frame_time_ms: 20.0,
            max_frame_time_ms: 90.0,
            hitch_count: 0,
        }),
        universe_time_unix_ms: 0,
        shard_id: Some("demo-shard-001".into()),
        shard_name: Some("DEMO 001".into()),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn contract_ends(frame: &TelemetryStreamResponse) -> Option<i64> {
        frame
            .actor
            .as_ref()?
            .state
            .as_ref()?
            .tracked_contract
            .as_ref()?
            .details
            .as_ref()?
            .ends_at_unix_ms
    }

    fn scrubbed(mut frame: TelemetryStreamResponse) -> TelemetryStreamResponse {
        frame.header = None;
        if let Some(details) = frame
            .actor
            .as_mut()
            .and_then(|actor| actor.state.as_mut())
            .and_then(|state| state.tracked_contract.as_mut())
            .and_then(|contract| contract.details.as_mut())
        {
            details.ends_at_unix_ms = None;
        }
        frame
    }

    #[test]
    fn pinned_content_ignores_now() {
        let start = Instant::now();
        let demo = Demo::pinned(start, 40.0);
        let early = scrubbed(demo.frame_with_wall(start + Duration::from_secs(1), 0));
        let late = scrubbed(demo.frame_with_wall(start + Duration::from_secs(60), 0));
        assert_eq!(early, late);
        assert_eq!(early, scrubbed(frame_at(40.0)));
    }

    #[test]
    fn pinned_sequence_still_advances() {
        let start = Instant::now();
        let demo = Demo::pinned(start, 40.0);
        let seq = |secs| {
            demo.frame_with_wall(start + Duration::from_secs(secs), 0)
                .header
                .map(|header| header.sequence)
        };
        assert!(seq(10) > seq(1));
    }

    #[test]
    fn pinned_contract_time_left_holds() {
        let start = Instant::now();
        let demo = Demo::pinned(start, 40.0);
        let left = |secs: u64, wall: i64| {
            let frame = demo.frame_with_wall(start + Duration::from_secs(secs), wall);
            contract_ends(&frame).map(|ends| ends - wall)
        };
        let first = left(1, 1_000_000).expect("t=40 has contract details with an end time");
        let second = left(30, 1_029_000).expect("t=40 has contract details with an end time");
        assert!((first - second).abs() <= 50);
    }

    #[test]
    fn unpinned_unchanged() {
        let start = Instant::now();
        let demo = Demo::new(start);
        let frame = demo.frame_with_wall(start + Duration::from_secs(40), 0);
        assert_eq!(frame.header.map(|header| header.sequence), Some(800));
        let relative = contract_ends(&frame_at(40.0)).expect("t=40 has an end time");
        assert_eq!(contract_ends(&frame), Some(relative + demo.started_ms));
    }

    #[test]
    fn every_catalog_field_reads_a_value_from_a_demo_frame() {
        let aligning = frame_at(12.3);
        let travelling = frame_at(25.0);
        let missing: Vec<&str> = sc_field_catalog::FIELDS
            .iter()
            .filter(|def| def.read(&aligning).is_none() && def.read(&travelling).is_none())
            .map(|def| def.id)
            .collect();
        assert!(missing.is_empty(), "no demo data for {missing:?}");
    }

    #[test]
    fn the_crimestat_climbs_to_five_and_back_one_level_at_a_time() {
        #[allow(clippy::cast_precision_loss)] // a few hundred steps
        let levels: Vec<u32> = (0..10)
            .map(|step| crime_stat(step as f32 * CRIME_STEP + 1.0))
            .collect();
        assert_eq!(levels, [0, 1, 2, 3, 4, 5, 4, 3, 2, 1]);
    }

    #[test]
    fn the_boost_cycle_walks_every_phase() {
        use crate::keys::boost::{phase, reading, Phase};
        let seen: std::collections::BTreeSet<&str> = (0..400)
            .map(
                |step| match phase(reading(&frame_at(step as f32 * 0.05)), 98, false) {
                    Phase::Idle => "idle",
                    Phase::Spooling => "spool",
                    Phase::Active => "active",
                    Phase::Critical => "critical",
                    Phase::Recharging => "recharge",
                    Phase::NoData => "none",
                },
            )
            .collect();
        assert_eq!(
            seen,
            ["active", "critical", "idle", "recharge", "spool"]
                .into_iter()
                .collect()
        );
    }

    #[test]
    fn the_demo_reaches_space_and_low_altitude() {
        let (mut space, mut low, mut atmo) = (false, false, false);
        for step in 0..1_800 {
            let frame = frame_at(step as f32 * 0.05);
            let instruments = frame
                .vehicle
                .and_then(|vehicle| vehicle.state)
                .and_then(|state| state.flight)
                .and_then(|flight| flight.instruments)
                .expect("the demo flies");
            space |= instruments.altitude.is_none();
            atmo |= instruments.altitude.is_some();
            low |= instruments.radar_altitude < 100.0;
        }
        assert!(space, "no frame in space");
        assert!(low, "no frame under 100 m radar altitude");
        assert!(atmo, "no frame in atmosphere");
    }

    #[test]
    fn the_data_moves() {
        assert_ne!(frame_at(1.0), frame_at(5.0));
        assert_eq!(
            frame_at(3.25),
            frame_at(3.25),
            "a frame is a pure function of time"
        );
    }

    #[test]
    fn the_demo_contract_walks_every_mission_view() {
        use crate::keys::mission::{MissionView, Missions};
        let mut latch = sc_telemetry_client::ContractLatch::default();
        let mut missions = Missions::default();
        let mut seen = std::collections::BTreeSet::new();
        for step in 0..(CONTRACT_CYCLE as u64 * 4) {
            latch.absorb(&frame_at(step as f32 * 0.25));
            let view = missions.observe(true, latch.current(), 0, step);
            seen.insert(match view {
                MissionView::NoData => "nodata",
                MissionView::None => "none",
                MissionView::Updating { .. } => "updating",
                MissionView::Tracked(contract) if contract.pending.is_some() => "pending",
                MissionView::Tracked(contract) if contract.completed.is_some() => "completed",
                MissionView::Tracked(contract) if contract.all_done() => "all done",
                MissionView::Tracked(_) => "tracked",
            });
        }
        assert_eq!(
            seen,
            [
                "all done",
                "completed",
                "none",
                "pending",
                "tracked",
                "updating"
            ]
            .into_iter()
            .collect()
        );
    }

    #[test]
    fn deployables_visit_every_state() {
        let seen: std::collections::BTreeSet<i32> = (0..64)
            .map(|step| deployment(step as f32 * 0.5, 16.0, 0.0))
            .collect();
        assert_eq!(seen.len(), 4);
    }

    #[tokio::test(start_paused = true)]
    async fn deaths_come_and_go_on_their_cycle() {
        let start = Instant::now();
        let demo = Demo::new(start);
        assert_eq!(demo.life(start + DEATH_EVERY / 2, true).last, None);

        let dead = demo.life(start + DEATH_EVERY + Duration::from_secs(1), true);
        assert_eq!(dead.last, Some(LifeEvent::Died));
        let alive = demo.life(
            start + DEATH_EVERY + DEATH_FOR + Duration::from_secs(1),
            true,
        );
        assert_eq!(alive.last, Some(LifeEvent::Revived));
        assert!(alive.seq > dead.seq);

        let next = demo.life(start + DEATH_EVERY * 2 + Duration::from_secs(1), true);
        assert_eq!(next.last, Some(LifeEvent::Died));
        assert!(next.seq > alive.seq);

        assert_eq!(
            demo.life(start + DEATH_EVERY + Duration::from_secs(1), false),
            LifeEvents::default()
        );
    }
}
