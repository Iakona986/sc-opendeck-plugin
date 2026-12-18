// SPDX-FileCopyrightText: Cloud Imperium Games
//
// SPDX-License-Identifier: LicenseRef-StarCitizen-Developer-Terms

//! Hand-written extractors for derived `fields.toml` entries; absence stays `None`, never zero.

use sc_telemetry_proto::v1::{
    countermeasures::CountermeasureType, LocationName, TelemetryStreamResponse, VehiclePowerState,
    WeaponsFrame,
};

use crate::Value;

/// `CountermeasureAmount(DECOY)`: the decoy rounds left, summed over every pod; `None` when the frame has no weapons.
#[must_use]
pub fn countermeasure_amount_decoy(frame: &TelemetryStreamResponse) -> Option<Value<'_>> {
    countermeasure_amount(weapons(frame)?, CountermeasureType::Decoy)
}

/// `CountermeasureAmount(NOISE)`: the noise rounds left, summed over every pod; `None` when the frame has no weapons.
#[must_use]
pub fn countermeasure_amount_noise(frame: &TelemetryStreamResponse) -> Option<Value<'_>> {
    countermeasure_amount(weapons(frame)?, CountermeasureType::Noise)
}

/// `ShieldFace(FRONT)`: the front shield face health, from 0 to 1; `None` when the frame has no shields or no front face.
#[must_use]
pub fn shield_face_front(frame: &TelemetryStreamResponse) -> Option<Value<'_>> {
    shield_face(frame, 0)
}

/// `ShieldFace(BACK)`: the back shield face health, from 0 to 1; `None` when the frame has no shields or no back face.
#[must_use]
pub fn shield_face_back(frame: &TelemetryStreamResponse) -> Option<Value<'_>> {
    shield_face(frame, 1)
}

/// `ShieldFace(LEFT)`: the left shield face health, from 0 to 1; `None` when the frame has no shields or no left face.
#[must_use]
pub fn shield_face_left(frame: &TelemetryStreamResponse) -> Option<Value<'_>> {
    shield_face(frame, 2)
}

/// `ShieldFace(RIGHT)`: the right shield face health, from 0 to 1; `None` when the frame has no shields or no right face.
#[must_use]
pub fn shield_face_right(frame: &TelemetryStreamResponse) -> Option<Value<'_>> {
    shield_face(frame, 3)
}

fn shield_face(frame: &TelemetryStreamResponse, index: usize) -> Option<Value<'_>> {
    let shields = frame.vehicle.as_ref()?.state.as_ref()?.shields.as_ref()?;
    shields.faces.get(index).map(|level| Value::F32(*level))
}

/// `ReadyWeaponCount`: the number of weapons ready to fire; `None` when the frame has no weapons.
#[must_use]
pub fn ready_weapon_count(frame: &TelemetryStreamResponse) -> Option<Value<'_>> {
    let weapons = weapons(frame)?;
    let ready = weapons
        .weapons
        .iter()
        .filter(|weapon| weapon.ready_to_fire)
        .count();
    Some(Value::U32(saturating_count(ready)))
}

/// `TotalWeaponCount`: the number of weapons; `None` when the frame has no weapons.
#[must_use]
pub fn total_weapon_count(frame: &TelemetryStreamResponse) -> Option<Value<'_>> {
    let weapons = weapons(frame)?;
    Some(Value::U32(saturating_count(weapons.weapons.len())))
}

/// `LocationLocal`: the innermost named location; `None` when the player has none.
#[must_use]
pub fn location_local(frame: &TelemetryStreamResponse) -> Option<Value<'_>> {
    location_name(location(frame)?.last()?)
}

/// `LocationSystem`: the outermost named location, the star system.
#[must_use]
pub fn location_system(frame: &TelemetryStreamResponse) -> Option<Value<'_>> {
    location_name(location(frame)?.first()?)
}

/// `LocationJurisdiction`: the law jurisdiction's name; `None` outside any.
#[must_use]
pub fn location_jurisdiction(frame: &TelemetryStreamResponse) -> Option<Value<'_>> {
    let location = frame.actor.as_ref()?.state.as_ref()?.location.as_ref()?;
    location_name(location.jurisdiction.as_ref()?)
}

fn location(frame: &TelemetryStreamResponse) -> Option<&[LocationName]> {
    let location = frame.actor.as_ref()?.state.as_ref()?.location.as_ref()?;
    Some(&location.hierarchy)
}

fn location_name(name: &LocationName) -> Option<Value<'_>> {
    let shown = name.display_name.trim();
    (!shown.is_empty()).then_some(Value::Str(shown))
}

/// `ActivePresetName`; empty is unknown, as the game leaves it empty with no preset active.
#[must_use]
pub fn active_preset_name(frame: &TelemetryStreamResponse) -> Option<Value<'_>> {
    let weapons = weapons(frame)?;
    let name = weapons.preset_name.trim();
    if name.is_empty() {
        return None;
    }
    Some(Value::Str(name))
}

/// `AllPowerOn`: every `VehiclePowerState` bool true; `None` when `power` is absent.
#[must_use]
pub fn all_power_on(frame: &TelemetryStreamResponse) -> Option<Value<'_>> {
    let power = frame.vehicle.as_ref()?.state.as_ref()?.power.as_ref()?;
    Some(Value::Bool(all_nine_on(power)))
}

/// `FirstPresent(turret.light_amplification, vehicle.state.flight.settings.flight_light_amplification)`:
/// the turret value when the frame has a turret, else the vehicle flight setting.
/// Both frames absent is `None`, never `Some(false)`.
#[must_use]
pub fn first_present(frame: &TelemetryStreamResponse) -> Option<Value<'_>> {
    if let Some(turret) = frame.turret.as_ref() {
        return Some(Value::Bool(turret.light_amplification));
    }
    let settings = frame
        .vehicle
        .as_ref()?
        .state
        .as_ref()?
        .flight
        .as_ref()?
        .settings
        .as_ref()?;
    Some(Value::Bool(settings.flight_light_amplification))
}

fn weapons(frame: &TelemetryStreamResponse) -> Option<&WeaponsFrame> {
    frame.weapons.as_ref()
}

fn countermeasure_amount(weapons: &WeaponsFrame, kind: CountermeasureType) -> Option<Value<'_>> {
    let total = weapons
        .countermeasures
        .iter()
        .filter(|pod| pod.r#type() == kind)
        .fold(0u32, |sum, pod| sum.saturating_add(pod.amount));
    Some(Value::U32(total))
}

// Spelled out, not folded, so a new `VehiclePowerState` bool is a compile error here.
fn all_nine_on(power: &VehiclePowerState) -> bool {
    let VehiclePowerState {
        powerplants,
        engines,
        weapons,
        coolers,
        life_support,
        gravity_generators,
        sensors,
        shield_generators,
        shield_emitters,
    } = *power;

    powerplants
        && engines
        && weapons
        && coolers
        && life_support
        && gravity_generators
        && sensors
        && shield_generators
        && shield_emitters
}

fn saturating_count(count: usize) -> u32 {
    u32::try_from(count).unwrap_or(u32::MAX)
}

#[cfg(test)]
mod tests {
    use super::*;
    use sc_telemetry_proto::v1::{
        Countermeasures, TurretFrame, VehicleFlight, VehicleFlightSettings, VehicleFrame,
        VehicleState, WeaponState,
    };

    type TurnOff = fn(&mut VehiclePowerState);

    const ALL: [(&str, crate::Accessor); 7] = [
        ("countermeasure_amount_decoy", countermeasure_amount_decoy),
        ("countermeasure_amount_noise", countermeasure_amount_noise),
        ("ready_weapon_count", ready_weapon_count),
        ("total_weapon_count", total_weapon_count),
        ("active_preset_name", active_preset_name),
        ("all_power_on", all_power_on),
        ("first_present", first_present),
    ];

    fn with_weapons(weapons: WeaponsFrame) -> TelemetryStreamResponse {
        TelemetryStreamResponse {
            weapons: Some(weapons),
            ..TelemetryStreamResponse::default()
        }
    }

    fn pod(kind: CountermeasureType, amount: u32) -> Countermeasures {
        Countermeasures {
            r#type: kind as i32,
            amount,
        }
    }

    fn weapon(ready: bool) -> WeaponState {
        WeaponState {
            name: "CF-227 Badger Laser Repeater".to_owned(),
            is_powered: ready,
            ready_to_fire: ready,
            contained_in_preset: true,
        }
    }

    fn with_power(power: VehiclePowerState) -> TelemetryStreamResponse {
        TelemetryStreamResponse {
            vehicle: Some(VehicleFrame {
                state: Some(VehicleState {
                    power: Some(power),
                    ..VehicleState::default()
                }),
            }),
            ..TelemetryStreamResponse::default()
        }
    }

    fn all_on() -> VehiclePowerState {
        VehiclePowerState {
            powerplants: true,
            engines: true,
            weapons: true,
            coolers: true,
            life_support: true,
            gravity_generators: true,
            sensors: true,
            shield_generators: true,
            shield_emitters: true,
        }
    }

    fn with_flight_light_amp(on: bool) -> TelemetryStreamResponse {
        TelemetryStreamResponse {
            vehicle: Some(VehicleFrame {
                state: Some(VehicleState {
                    flight: Some(VehicleFlight {
                        settings: Some(VehicleFlightSettings {
                            flight_light_amplification: on,
                            ..VehicleFlightSettings::default()
                        }),
                        ..VehicleFlight::default()
                    }),
                    ..VehicleState::default()
                }),
            }),
            ..TelemetryStreamResponse::default()
        }
    }

    #[test]
    fn every_extractor_reports_no_data_for_an_empty_frame() {
        let empty = TelemetryStreamResponse::default();
        for (name, extractor) in ALL {
            assert_eq!(
                extractor(&empty),
                None,
                "`{name}` invented a value for a frame with none of its sources"
            );
        }
    }

    #[test]
    fn a_present_but_empty_weapons_frame_is_a_genuine_zero() {
        let frame = with_weapons(WeaponsFrame::default());

        assert_eq!(countermeasure_amount_decoy(&frame), Some(Value::U32(0)));
        assert_eq!(countermeasure_amount_noise(&frame), Some(Value::U32(0)));
        assert_eq!(ready_weapon_count(&frame), Some(Value::U32(0)));
        assert_eq!(total_weapon_count(&frame), Some(Value::U32(0)));
    }

    #[test]
    fn countermeasures_sum_only_their_own_type() {
        let frame = with_weapons(WeaponsFrame {
            countermeasures: vec![
                pod(CountermeasureType::Decoy, 12),
                pod(CountermeasureType::Noise, 7),
                pod(CountermeasureType::Decoy, 5),
                pod(CountermeasureType::Unspecified, 99),
                Countermeasures {
                    r#type: 17,
                    amount: 99,
                },
            ],
            ..WeaponsFrame::default()
        });

        assert_eq!(countermeasure_amount_decoy(&frame), Some(Value::U32(17)));
        assert_eq!(countermeasure_amount_noise(&frame), Some(Value::U32(7)));
    }

    #[test]
    fn an_absent_weapons_frame_is_not_zero_countermeasures() {
        let no_weapons = TelemetryStreamResponse {
            actor: Some(sc_telemetry_proto::v1::ActorFrame::default()),
            ..TelemetryStreamResponse::default()
        };
        assert_eq!(countermeasure_amount_decoy(&no_weapons), None);
        assert_eq!(countermeasure_amount_noise(&no_weapons), None);
    }

    #[test]
    fn weapon_counts_separate_ready_from_installed() {
        let frame = with_weapons(WeaponsFrame {
            weapons: vec![weapon(true), weapon(false), weapon(true), weapon(false)],
            ..WeaponsFrame::default()
        });
        assert_eq!(ready_weapon_count(&frame), Some(Value::U32(2)));
        assert_eq!(total_weapon_count(&frame), Some(Value::U32(4)));
    }

    #[test]
    fn a_preset_name_is_read_and_an_empty_one_is_unknown() {
        let named = with_weapons(WeaponsFrame {
            preset_name: "All Weapons".to_owned(),
            ..WeaponsFrame::default()
        });
        assert_eq!(active_preset_name(&named), Some(Value::Str("All Weapons")));

        for blank in ["", "   "] {
            let frame = with_weapons(WeaponsFrame {
                preset_name: blank.to_owned(),
                ..WeaponsFrame::default()
            });
            assert_eq!(
                active_preset_name(&frame),
                None,
                "an empty preset name is unknown, not a preset called {blank:?}"
            );
        }
    }

    #[test]
    fn all_power_on_needs_every_one_of_the_nine() {
        assert_eq!(all_power_on(&with_power(all_on())), Some(Value::Bool(true)));

        let off_one: [(&str, TurnOff); 9] = [
            ("powerplants", |p| p.powerplants = false),
            ("engines", |p| p.engines = false),
            ("weapons", |p| p.weapons = false),
            ("coolers", |p| p.coolers = false),
            ("life_support", |p| p.life_support = false),
            ("gravity_generators", |p| p.gravity_generators = false),
            ("sensors", |p| p.sensors = false),
            ("shield_generators", |p| p.shield_generators = false),
            ("shield_emitters", |p| p.shield_emitters = false),
        ];
        for (member, turn_off) in off_one {
            let mut power = all_on();
            turn_off(&mut power);
            assert_eq!(
                all_power_on(&with_power(power)),
                Some(Value::Bool(false)),
                "`{member}` off must make the aggregate false"
            );
        }
    }

    #[test]
    fn an_absent_power_message_is_not_all_power_off() {
        let no_power = TelemetryStreamResponse {
            vehicle: Some(VehicleFrame {
                state: Some(VehicleState::default()),
            }),
            ..TelemetryStreamResponse::default()
        };
        assert_eq!(all_power_on(&no_power), None);
    }

    #[test]
    fn first_present_picks_the_frame_that_exists_not_the_value_that_is_true() {
        let mut frame = with_flight_light_amp(true);
        frame.turret = Some(TurretFrame {
            light_amplification: false,
        });

        assert_eq!(
            first_present(&frame),
            Some(Value::Bool(false)),
            "a present turret wins even reporting `false`; the player is in the turret and that \
             is the seat the action affects"
        );
    }

    #[test]
    fn first_present_falls_back_to_the_flight_setting() {
        assert_eq!(
            first_present(&with_flight_light_amp(true)),
            Some(Value::Bool(true))
        );
        assert_eq!(
            first_present(&with_flight_light_amp(false)),
            Some(Value::Bool(false)),
            "the cockpit setting is authoritative when there is no turret, whatever it says"
        );
    }

    #[test]
    fn first_present_with_neither_frame_is_unknown_and_never_off() {
        for frame in [
            TelemetryStreamResponse::default(),
            TelemetryStreamResponse {
                vehicle: Some(VehicleFrame {
                    state: Some(VehicleState::default()),
                }),
                ..TelemetryStreamResponse::default()
            },
        ] {
            assert_eq!(first_present(&frame), None);
        }
    }

    #[test]
    fn an_empty_turret_frame_is_still_a_present_turret() {
        let frame = TelemetryStreamResponse {
            turret: Some(TurretFrame::default()),
            ..TelemetryStreamResponse::default()
        };
        assert_eq!(first_present(&frame), Some(Value::Bool(false)));
    }

    #[test]
    fn the_catalog_reaches_every_extractor_through_its_field_id() {
        let frame = with_weapons(WeaponsFrame {
            preset_name: "All Weapons".to_owned(),
            weapons: vec![weapon(true), weapon(false)],
            countermeasures: vec![
                pod(CountermeasureType::Decoy, 3),
                pod(CountermeasureType::Noise, 4),
            ],
            ..WeaponsFrame::default()
        });

        let expected = [
            ("wpn_decoys", Value::U32(3)),
            ("wpn_noise", Value::U32(4)),
            ("wpn_ready_count", Value::U32(1)),
            ("wpn_total_count", Value::U32(2)),
            ("wpn_preset_name", Value::Str("All Weapons")),
        ];
        for (id, want) in expected {
            let def = crate::field(id).expect("in fields.toml");
            assert_eq!(def.read(&frame), Some(want), "`{id}`");
        }

        let power = crate::field("pwr_all").expect("in fields.toml");
        assert_eq!(
            power.read(&with_power(all_on())),
            Some(Value::Bool(true)),
            "`pwr_all`"
        );

        let light_amp = crate::field("light_amp").expect("in fields.toml");
        assert_eq!(
            light_amp.read(&with_flight_light_amp(true)),
            Some(Value::Bool(true)),
            "`light_amp`"
        );
    }
}
