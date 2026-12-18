//! Quantum travel as the player sees it: one phase per frame, with the memory arrival and progress need.

use sc_telemetry_proto::v1::TelemetryStreamResponse;

use crate::keys::master_mode::{self, Mode};
use crate::keys::quantum_drive::{reading, Reading, State};

/// With this share of the trip's time left, in percent, travel reads as approaching, then arriving.
pub const APPROACHING_LEFT: u8 = 25;
pub const ARRIVING_LEFT: u8 = 10;
const FULL: f32 = 0.999;
/// A freshly spooled drive reads as SPOOLED this long before calibration shows, in render ticks.
const SPOOLED_TICKS: u64 = 6;
/// A freshly calibrated drive reads as CALIBRATED this long before READY, in render ticks.
const CALIBRATED_TICKS: u64 = 7;
const LIGHT_SPEED: f64 = 299_792_458.0;
pub const UNMARKED: &str = "UNMARKED";

#[derive(Clone, Debug, Default, PartialEq, Eq, Hash)]
pub enum Phase {
    /// No game frame.
    #[default]
    NoData,
    /// The vehicle has no quantum drive.
    NoDrive,
    Off,
    /// Idle, but the ship is not in NAV mode, so quantum travel is out of reach.
    Standby {
        destination: Option<String>,
        /// The master mode in its short form.
        mode: &'static str,
    },
    /// Idle in NAV: the drive spools, and calibrates once a destination is set.
    Spooling {
        destination: Option<String>,
        /// Percent.
        spool: u8,
        calibration: u8,
    },
    /// Spooled and calibrated: the pilot can start the jump.
    Charged {
        destination: Option<String>,
        /// Calibration has only just finished.
        fresh: bool,
    },
    /// The pilot started the jump and the ship aligns for it.
    Aligning {
        destination: Option<String>,
    },
    /// Travelling before the game has an arrival estimate.
    RampUp {
        destination: Option<String>,
    },
    InFlight(Flight),
    /// The last stretch of the trip, by time.
    Arriving {
        destination: Option<String>,
        /// Whole seconds left, while the game still estimates them.
        eta: Option<u32>,
        approach: Approach,
        /// Percent of the trip's time still to go.
        left: u8,
    },
    Cooldown {
        last: Option<String>,
    },
}

/// How close an arriving trip is.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Approach {
    Approaching,
    Arriving,
}

impl Approach {
    #[must_use]
    pub fn word(self) -> &'static str {
        match self {
            Approach::Approaching => "APPROACHING",
            Approach::Arriving => "ARRIVING",
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct Flight {
    pub destination: Option<String>,
    /// Whole seconds to arrival, rounded up.
    pub eta: Option<u32>,
    pub distance: Option<Distance>,
    /// Percent of the way from where the distance was first known.
    pub progress: Option<u8>,
    pub speed: Option<Speed>,
}

#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct Distance {
    pub value: String,
    pub unit: &'static str,
}

impl Distance {
    #[must_use]
    pub fn of(meters: f64) -> Self {
        // A hair over half rounds up even where binary cannot hold the half exactly.
        let half_up = |value: f64, places: i32| {
            let scale = 10f64.powi(places);
            (value * scale + 1e-6).round() / scale
        };
        let (value, unit) = if meters >= 1e9 {
            (format!("{:.2}", half_up(meters / 1e9, 2)), "GM")
        } else if meters >= 1e6 {
            (format!("{:.0}", half_up(meters / 1e6, 0)), "MM")
        } else {
            (format!("{:.0}", half_up(meters / 1e3, 0)), "KM")
        };
        Self { value, unit }
    }

    #[must_use]
    pub fn text(&self) -> String {
        format!("{} {}", self.value, self.unit)
    }
}

/// The average speed that arrives on time: distance over ETA.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct Speed {
    /// A fraction of light speed, two places.
    pub c: String,
    /// Megameters per second, whole.
    pub mms: String,
}

impl Speed {
    #[must_use]
    pub fn of(meters: f64, seconds: f32) -> Option<Self> {
        (seconds > 0.0).then(|| {
            let speed = meters / f64::from(seconds);
            Self {
                c: format!("{:.2}", speed / LIGHT_SPEED),
                mms: format!("{:.0}", speed / 1e6),
            }
        })
    }
}

/// `M:SS`, or past an hour `H:MM:SS` when `seconds_shown`, else `H:MM`.
#[must_use]
pub fn countdown(seconds: u32, seconds_shown: bool) -> String {
    let (hours, minutes, secs) = (seconds / 3600, seconds / 60 % 60, seconds % 60);
    match (hours, seconds_shown) {
        (0, _) => format!("{minutes}:{secs:02}"),
        (_, true) => format!("{hours}:{minutes:02}:{secs:02}"),
        (_, false) => format!("{hours}:{minutes:02}"),
    }
}

/// Seconds rounded up, as a countdown shows them.
#[must_use]
pub fn whole_seconds(eta: f32) -> u32 {
    #[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)] // finite, not negative
    let seconds = eta.max(0.0).ceil().min(f32::from(u16::MAX) * 1000.0) as u32;
    seconds
}

/// Upper case, cut to `max` characters with an ellipsis; UNMARKED when the game names none.
#[must_use]
pub fn destination(name: Option<&str>, max: usize) -> String {
    let Some(name) = name else {
        return UNMARKED.to_owned();
    };
    let upper = name.to_uppercase();
    if upper.chars().count() <= max {
        upper
    } else {
        let cut: String = upper.chars().take(max).collect();
        format!("{}…", cut.trim_end())
    }
}

/// What earlier frames said about the current travel.
#[derive(Debug, Default)]
pub struct Memory {
    previous: Option<State>,
    departure: Option<f64>,
    /// The longest ETA seen this trip: its length in seconds.
    trip: Option<f32>,
    eta_seen: bool,
    last: Option<String>,
    spooled: Option<bool>,
    spooled_at: Option<u64>,
    calibrated: Option<bool>,
    calibrated_at: Option<u64>,
    /// The destination named now and the tick the game first named it.
    named: Option<(String, u64)>,
}

impl Memory {
    /// The tick the game first named the destination it names now. Cleared when an idle drive
    /// has none, so a destination chosen again counts as new.
    #[must_use]
    pub fn named_at(&self) -> Option<u64> {
        self.named.as_ref().map(|(_, at)| *at)
    }

    /// Call once per render tick, with the frame the keys draw.
    pub fn observe(&mut self, frame: Option<&TelemetryStreamResponse>, tick: u64) -> Phase {
        let Some(frame) = frame else {
            self.previous = None;
            return Phase::NoData;
        };
        let Some(qt) = reading(frame) else {
            self.previous = None;
            return Phase::NoDrive;
        };
        let destination = qt.destination.map(str::to_owned);
        if destination.is_some() {
            self.last.clone_from(&destination);
        }
        match &destination {
            Some(name) if self.named.as_ref().is_none_or(|(named, _)| named != name) => {
                self.named = Some((name.clone(), tick));
            }
            None if qt.state == State::Ready => self.named = None,
            _ => {}
        }
        if qt.state == State::Traveling {
            if self.previous != Some(State::Traveling) {
                self.departure = None;
                self.trip = None;
                self.eta_seen = false;
            }
            if let Some(eta) = qt.eta {
                self.trip = Some(self.trip.map_or(eta, |trip| trip.max(eta)));
            }
            if self.departure.is_none() {
                self.departure = qt.distance.filter(|meters| *meters > 0.0);
            }
            self.eta_seen |= qt.eta.is_some();
        } else if self.previous == Some(State::Traveling) {
            self.departure = None;
            self.trip = None;
            self.eta_seen = false;
        }
        self.previous = Some(qt.state);
        if qt.state != State::Ready {
            self.spooled = None;
            self.calibrated = None;
        }

        match qt.state {
            State::Unknown => Phase::NoDrive,
            State::Off => Phase::Off,
            State::Ready => match master_mode::reading(frame) {
                Some((mode @ (Mode::Scm | Mode::Stealth | Mode::Smp), _)) => {
                    self.spooled = Some(false);
                    self.calibrated = Some(false);
                    Phase::Standby {
                        destination,
                        mode: mode.short(),
                    }
                }
                _ => self.spooling(&qt, destination, tick),
            },
            State::Aligning => Phase::Aligning { destination },
            State::Traveling => match (qt.eta, qt.distance) {
                (None, _) if self.eta_seen => Phase::Cooldown {
                    last: self.last.clone(),
                },
                (Some(eta), _) if whole_seconds(eta) == 0 => Phase::Cooldown {
                    last: self.last.clone(),
                },
                (Some(eta), _) if self.left(eta) <= APPROACHING_LEFT => {
                    let left = self.left(eta);
                    Phase::Arriving {
                        destination,
                        eta: Some(whole_seconds(eta)),
                        approach: if left <= ARRIVING_LEFT {
                            Approach::Arriving
                        } else {
                            Approach::Approaching
                        },
                        left,
                    }
                }
                (None, None) => Phase::RampUp { destination },
                (eta, meters) => Phase::InFlight(Flight {
                    destination,
                    eta: eta.map(whole_seconds),
                    distance: meters.map(Distance::of),
                    progress: meters.zip(self.departure).map(|(now, start)| {
                        #[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)]
                        let done = ((1.0 - now / start).clamp(0.0, 1.0) * 100.0).round() as u8;
                        done
                    }),
                    speed: meters.zip(eta).and_then(|(m, s)| Speed::of(m, s)),
                }),
            },
            State::Cooldown => Phase::Cooldown {
                last: self.last.clone(),
            },
        }
    }
}

/// What a drive short of ready to jump is doing; calibration starts only with a target.
#[must_use]
pub fn spool_word(spool: u8, calibration: u8) -> &'static str {
    if spool < 100 {
        "SPOOLING"
    } else if calibration > 0 {
        "CALIBRATING"
    } else {
        "SPOOLED"
    }
}

impl Memory {
    /// Percent of this trip's time still to go at `eta` seconds.
    fn left(&self, eta: f32) -> u8 {
        let trip = self.trip.unwrap_or(eta).max(eta);
        if trip <= 0.0 {
            return 0;
        }
        percent((eta / trip).clamp(0.0, 1.0))
    }

    /// Spooling, then ready to jump, holding SPOOLED and CALIBRATED briefly when seen to happen.
    fn spooling(&mut self, qt: &Reading<'_>, destination: Option<String>, tick: u64) -> Phase {
        let full = qt.spool >= FULL;
        if !full {
            self.spooled_at = None;
        } else if self.spooled == Some(false) {
            self.spooled_at = Some(tick);
        }
        self.spooled = Some(full);
        let holding = self.spooled_at.is_some_and(|at| tick < at + SPOOLED_TICKS);
        let calibrated = full && qt.calibration >= FULL && !holding;
        if !calibrated {
            self.calibrated_at = None;
        } else if self.calibrated == Some(false) {
            self.calibrated_at = Some(tick);
        }
        self.calibrated = Some(calibrated);
        if calibrated {
            return Phase::Charged {
                destination,
                fresh: self
                    .calibrated_at
                    .is_some_and(|at| tick < at + CALIBRATED_TICKS),
            };
        }
        Phase::Spooling {
            destination,
            spool: percent(qt.spool),
            calibration: if holding { 0 } else { percent(qt.calibration) },
        }
    }
}

fn percent(ratio: f32) -> u8 {
    #[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)] // 0..=1 from the reading
    let value = (ratio * 100.0).round() as u8;
    value
}

/// The phase of one frame with no memory: tests and previews.
#[must_use]
pub fn phase_of(frame: Option<&TelemetryStreamResponse>) -> Phase {
    Memory::default().observe(frame, 0)
}

#[cfg(test)]
mod tests {
    use super::*;
    use sc_telemetry_proto::v1::{
        LocationName, QuantumTravelState, VehicleFrame, VehicleMasterMode, VehicleMasterModeState,
        VehicleQuantumTravel, VehicleState,
    };

    fn frame(
        state: QuantumTravelState,
        ratios: f32,
        eta: Option<f32>,
        distance: Option<f64>,
    ) -> TelemetryStreamResponse {
        TelemetryStreamResponse {
            vehicle: Some(VehicleFrame {
                state: Some(VehicleState {
                    quantum_travel: Some(VehicleQuantumTravel {
                        state: state as i32,
                        spool_ratio: ratios,
                        calibration_ratio: ratios,
                        destination: Some(LocationName {
                            id: "Stanton2b".to_owned(),
                            display_name: "Daymar".to_owned(),
                        }),
                        eta_seconds: eta,
                        remaining_distance_m: distance,
                    }),
                    ..VehicleState::default()
                }),
            }),
            ..TelemetryStreamResponse::default()
        }
    }

    #[test]
    fn a_destination_is_named_at_the_tick_it_first_appears() {
        let named = |name: Option<&str>| {
            let mut idle = frame(QuantumTravelState::Idle, 1.0, None, None);
            if let Some(qt) = idle
                .vehicle
                .as_mut()
                .and_then(|v| v.state.as_mut())
                .and_then(|s| s.quantum_travel.as_mut())
            {
                qt.destination = name.map(|name| LocationName {
                    id: name.to_owned(),
                    display_name: name.to_owned(),
                });
            }
            idle
        };
        let mut memory = Memory::default();
        memory.observe(Some(&named(None)), 0);
        assert_eq!(memory.named_at(), None);
        memory.observe(Some(&named(Some("Daymar"))), 5);
        memory.observe(Some(&named(Some("Daymar"))), 9);
        assert_eq!(memory.named_at(), Some(5), "the same name keeps its tick");
        memory.observe(Some(&named(Some("Yela"))), 12);
        assert_eq!(memory.named_at(), Some(12), "a new name is new");
        memory.observe(Some(&named(None)), 15);
        assert_eq!(
            memory.named_at(),
            None,
            "an idle drive without a target forgets it"
        );
        memory.observe(Some(&named(Some("Yela"))), 20);
        assert_eq!(memory.named_at(), Some(20), "chosen again, it types again");
    }

    #[test]
    fn the_numbers_follow_the_format_rules() {
        assert_eq!(Distance::of(3.815e9).text(), "3.82 GM");
        assert_eq!(Distance::of(412.3e6).text(), "412 MM");
        assert_eq!(Distance::of(52_400.0).text(), "52 KM");
        assert_eq!(countdown(whole_seconds(42.7), true), "0:43");
        assert_eq!(countdown(3725, true), "1:02:05");
        assert_eq!(countdown(3725, false), "1:02");
        assert_eq!(destination(Some("Daymar"), 11), "DAYMAR");
        assert_eq!(
            destination(Some("ARC-L1 Wide Forest Station"), 11),
            "ARC-L1 WIDE…"
        );
        assert_eq!(destination(None, 11), UNMARKED);
        let speed = Speed::of(3.0e9, 33.3).expect("moving");
        assert_eq!((speed.c.as_str(), speed.mms.as_str()), ("0.30", "90"));
    }

    #[test]
    fn spooled_and_calibrated_hold_briefly_when_seen_to_happen() {
        let idle = |spool: f32, calibration: f32| {
            let mut ready = frame(QuantumTravelState::Idle, spool, None, None);
            if let Some(qt) = ready
                .vehicle
                .as_mut()
                .and_then(|v| v.state.as_mut())
                .and_then(|s| s.quantum_travel.as_mut())
            {
                qt.calibration_ratio = calibration;
            }
            ready
        };
        let mut memory = Memory::default();
        memory.observe(Some(&idle(0.5, 0.0)), 0);
        let done = idle(1.0, 1.0);
        assert!(matches!(
            memory.observe(Some(&done), 1),
            Phase::Spooling {
                spool: 100,
                calibration: 0,
                ..
            }
        ));
        assert!(matches!(
            memory.observe(Some(&done), 1 + SPOOLED_TICKS),
            Phase::Charged { fresh: true, .. }
        ));
        assert!(matches!(
            memory.observe(Some(&done), 1 + SPOOLED_TICKS + CALIBRATED_TICKS),
            Phase::Charged { fresh: false, .. }
        ));
    }

    #[test]
    fn an_idle_drive_spools_and_calibrates_then_is_charged() {
        let idle = |spool: f32, calibration: f32| {
            let mut ready = frame(QuantumTravelState::Idle, spool, None, None);
            if let Some(qt) = ready
                .vehicle
                .as_mut()
                .and_then(|v| v.state.as_mut())
                .and_then(|s| s.quantum_travel.as_mut())
            {
                qt.calibration_ratio = calibration;
            }
            phase_of(Some(&ready))
        };
        assert!(matches!(
            idle(1.0, 0.3),
            Phase::Spooling {
                spool: 100,
                calibration: 30,
                ..
            }
        ));
        assert!(matches!(idle(1.0, 1.0), Phase::Charged { .. }));
        assert!(matches!(
            phase_of(Some(&frame(QuantumTravelState::Aligning, 1.0, None, None))),
            Phase::Aligning { .. }
        ));
    }

    #[test]
    fn a_travel_ramps_up_flies_with_progress_arrives_and_cools() {
        use QuantumTravelState::{Cooldown, Traveling};
        let mut memory = Memory::default();
        let ramp = frame(Traveling, 1.0, None, None);
        assert!(matches!(
            memory.observe(Some(&ramp), 0),
            Phase::RampUp { .. }
        ));

        let start = frame(Traveling, 1.0, Some(100.0), Some(4.0e9));
        let Phase::InFlight(flight) = memory.observe(Some(&start), 0) else {
            panic!("in flight");
        };
        assert_eq!(flight.progress, Some(0));
        let half = frame(Traveling, 1.0, Some(50.0), Some(2.0e9));
        let Phase::InFlight(flight) = memory.observe(Some(&half), 0) else {
            panic!("in flight");
        };
        assert_eq!(flight.progress, Some(50));
        assert_eq!(flight.eta, Some(50));

        let near = frame(Traveling, 1.0, Some(24.6), Some(1.0e9));
        assert_eq!(
            memory.observe(Some(&near), 0),
            Phase::Arriving {
                destination: Some("Daymar".to_owned()),
                eta: Some(25),
                approach: Approach::Approaching,
                left: 25,
            },
            "a quarter of the trip's time left is approaching"
        );
        let close = frame(Traveling, 1.0, Some(9.6), Some(4.0e8));
        assert_eq!(
            memory.observe(Some(&close), 0),
            Phase::Arriving {
                destination: Some("Daymar".to_owned()),
                eta: Some(10),
                approach: Approach::Arriving,
                left: 10,
            },
            "a tenth left is arriving"
        );
        let cooled = Phase::Cooldown {
            last: Some("Daymar".to_owned()),
        };
        let landed = frame(Traveling, 1.0, Some(0.0), Some(0.0));
        assert_eq!(
            memory.observe(Some(&landed), 0),
            cooled,
            "the game holds the ETA at zero until the travel ends"
        );
        let cleared = frame(Traveling, 1.0, None, None);
        assert_eq!(memory.observe(Some(&cleared), 0), cooled);
        let cooling = frame(Cooldown, 0.0, None, None);
        assert_eq!(memory.observe(Some(&cooling), 0), cooled);
    }

    #[test]
    fn the_spool_word_follows_the_ratios_alone() {
        assert_eq!(spool_word(64, 0), "SPOOLING");
        assert_eq!(spool_word(100, 0), "SPOOLED");
        assert_eq!(spool_word(100, 62), "CALIBRATING");
    }

    #[test]
    fn a_ready_drive_outside_nav_mode_is_on_standby() {
        let in_mode = |mode: VehicleMasterMode, spooled: bool| {
            let mut ready = frame(QuantumTravelState::Idle, 0.0, None, None);
            if let Some(state) = ready.vehicle.as_mut().and_then(|v| v.state.as_mut()) {
                state.master_mode = Some(VehicleMasterModeState {
                    mode: mode as i32,
                    spooled,
                });
            }
            phase_of(Some(&ready))
        };
        assert!(matches!(
            in_mode(VehicleMasterMode::Scm, true),
            Phase::Standby { mode: "SCM", .. }
        ));
        assert!(
            matches!(
                in_mode(VehicleMasterMode::Navigation, false),
                Phase::Spooling { .. }
            ),
            "the drive spools while NAV mode is still spooling in"
        );
        assert!(matches!(
            in_mode(VehicleMasterMode::Navigation, true),
            Phase::Spooling { .. }
        ));
        assert!(matches!(
            phase_of(Some(&frame(QuantumTravelState::Idle, 0.0, None, None))),
            Phase::Spooling { .. }
        ));
    }

    #[test]
    fn no_frame_and_no_drive_are_told_apart() {
        assert_eq!(phase_of(None), Phase::NoData);
        assert_eq!(
            phase_of(Some(&TelemetryStreamResponse::default())),
            Phase::NoDrive
        );
    }
}
