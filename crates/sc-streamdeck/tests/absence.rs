use std::collections::BTreeSet;

use sc_field_catalog::{
    field, format, Access, FieldDef, Shape, Source, Surface, Value, FIELDS, NO_DATA,
};
use sc_streamdeck::keys::annunciator::{self, Phase, State};
use sc_streamdeck::keys::gauge;
use sc_streamdeck::keys::state_toggle::{self, Mirrored, Press, Swallowed};
use sc_streamdeck::keys::KeyInstance;
use sc_streamdeck::tick::{FlashPhase, RenderContext};
use sc_telemetry_proto::v1::{
    countermeasures::CountermeasureType,
    game_event::GameEventType,
    vehicle_annunciator::AnnunciatorState,
    vehicle_door_state::{DoorLockState, DoorOpenState},
    ActorCrewRole, ActorEnvironment, ActorFrame, ActorLocation, ActorLocomotionState,
    ActorOperatorMode, ActorState, ActorVitals, Availability, AxisFeedback, Countermeasures,
    EventsFrame, FeedbackAxes, ForceFeedbackFrame, FrameHeader, GameDebugInfo, GameEvent,
    GameFrame, GameState, Gauge, LocationName, NetworkStats, QuantumTravelState, ServerPerformance,
    TelemetryStreamResponse, TurretFrame, VehicleAnnunciator, VehicleComponentDeploymentState,
    VehicleDoorState, VehicleFlight, VehicleFlightInstruments, VehicleFlightSettings,
    VehicleFlightState, VehicleFrame, VehicleMasterMode, VehicleMasterModeState, VehiclePowerState,
    VehicleQuantumTravel, VehicleShields, VehicleState, VehicleThrusterBoost, VehicleType,
    VideoMemory, WeaponState, WeaponsFrame, WeaponsSettings,
};
use serde_json::json;

struct Node {
    path: &'static str,
    clear: fn(&mut TelemetryStreamResponse),
}

const fn node(path: &'static str, clear: fn(&mut TelemetryStreamResponse)) -> Node {
    Node { path, clear }
}

const NODES: [Node; 63] = [
    node("vehicle", |f| f.vehicle = None),
    node("vehicle.state", |f| vehicle(f).state = None),
    node("vehicle.state.doors", |f| vehicle_state(f).doors = None),
    node("vehicle.state.annunciators", |f| {
        vehicle_state(f).annunciators = None;
    }),
    node("vehicle.state.flight", |f| vehicle_state(f).flight = None),
    node("vehicle.state.flight.state", |f| flight(f).state = None),
    node("vehicle.state.flight.state.gear", |f| {
        flight_state(f).gear = None;
    }),
    node("vehicle.state.flight.state.vtol", |f| {
        flight_state(f).vtol = None;
    }),
    node("vehicle.state.flight.state.transformation", |f| {
        flight_state(f).transformation = None;
    }),
    node("vehicle.state.flight.settings", |f| {
        flight(f).settings = None
    }),
    node("vehicle.state.flight.settings.ifcs_coupled", |f| {
        settings(f).ifcs_coupled = None;
    }),
    node("vehicle.state.flight.settings.ifcs_esp", |f| {
        settings(f).ifcs_esp = None;
    }),
    node(
        "vehicle.state.flight.settings.ifcs_gravity_compensation",
        |f| {
            settings(f).ifcs_gravity_compensation = None;
        },
    ),
    node("vehicle.state.flight.settings.ifcs_g_safe", |f| {
        settings(f).ifcs_g_safe = None;
    }),
    node("vehicle.state.flight.settings.ifcs_cruise_mode", |f| {
        settings(f).ifcs_cruise_mode = None;
    }),
    node("vehicle.state.flight.settings.ifcs_speed_limiter", |f| {
        settings(f).ifcs_speed_limiter = None;
    }),
    node("vehicle.state.flight.settings.ifcs_proximity_assist", |f| {
        settings(f).ifcs_proximity_assist = None;
    }),
    node(
        "vehicle.state.flight.settings.ifcs_proximity_assist_landing",
        |f| settings(f).ifcs_proximity_assist_landing = None,
    ),
    node("vehicle.state.flight.settings.ifcs_stability", |f| {
        settings(f).ifcs_stability = None;
    }),
    node("vehicle.state.flight.settings.ifcs_core", |f| {
        settings(f).ifcs_core = None;
    }),
    node(
        "vehicle.state.flight.settings.ifcs_wind_compensation",
        |f| {
            settings(f).ifcs_wind_compensation = None;
        },
    ),
    node(
        "vehicle.state.flight.settings.ifcs_command_behaviour",
        |f| {
            settings(f).ifcs_command_behaviour = None;
        },
    ),
    node("vehicle.state.flight.instruments", |f| {
        flight(f).instruments = None;
    }),
    node("vehicle.state.flight.instruments.boost", |f| {
        instruments(f).boost = None;
    }),
    node("vehicle.state.flight.instruments.g_meter", |f| {
        instruments(f).g_meter = None;
    }),
    node("vehicle.state.power", |f| vehicle_state(f).power = None),
    node("vehicle.state.shields", |f| vehicle_state(f).shields = None),
    node("vehicle.state.health", |f| vehicle_state(f).health = None),
    node("vehicle.state.master_mode", |f| {
        vehicle_state(f).master_mode = None;
    }),
    node("vehicle.state.quantum_travel", |f| {
        vehicle_state(f).quantum_travel = None;
    }),
    node("vehicle.state.quantum_travel.destination", |f| {
        vehicle_state(f)
            .quantum_travel
            .as_mut()
            .expect("the vehicle has quantum travel")
            .destination = None;
    }),
    node("weapons", |f| f.weapons = None),
    node("weapons.settings", |f| {
        f.weapons.as_mut().expect("the frame has weapons").settings = None;
    }),
    node("actor", |f| f.actor = None),
    node("actor.vitals", |f| actor(f).vitals = None),
    node("actor.vitals.health", |f| vitals(f).health = None),
    node("actor.vitals.oxygen", |f| vitals(f).oxygen = None),
    node("actor.vitals.hunger", |f| vitals(f).hunger = None),
    node("actor.vitals.thirst", |f| vitals(f).thirst = None),
    node("actor.vitals.body_temperature", |f| {
        vitals(f).body_temperature = None;
    }),
    node("actor.state", |f| actor(f).state = None),
    node("actor.state.operator_mode", |f| {
        actor_state(f).operator_mode = None
    }),
    node("actor.state.location", |f| actor_state(f).location = None),
    node("actor.state.location.jurisdiction", |f| {
        actor_state(f)
            .location
            .as_mut()
            .expect("the actor has a location")
            .jurisdiction = None;
    }),
    node("actor.environment", |f| actor(f).environment = None),
    node("force_feedback", |f| f.force_feedback = None),
    node("force_feedback.angular", |f| {
        force_feedback(f).angular = None
    }),
    node("force_feedback.angular.x", |f| angular(f).x = None),
    node("force_feedback.angular.y", |f| angular(f).y = None),
    node("force_feedback.angular.z", |f| angular(f).z = None),
    node("force_feedback.linear", |f| force_feedback(f).linear = None),
    node("force_feedback.linear.x", |f| linear(f).x = None),
    node("force_feedback.linear.y", |f| linear(f).y = None),
    node("force_feedback.linear.z", |f| linear(f).z = None),
    node("turret", |f| f.turret = None),
    node("game", |f| f.game = None),
    node("game.debug", |f| game(f).debug = None),
    node("game.debug.gpu_ms", |f| debug(f).gpu_ms = None),
    node("game.debug.vram", |f| debug(f).vram = None),
    node("game.debug.network", |f| debug(f).network = None),
    node("game.debug.server", |f| debug(f).server = None),
    node("game.debug.shard_id", |f| debug(f).shard_id = None),
    node("game.debug.shard_name", |f| debug(f).shard_name = None),
];

const DERIVED_SOURCES: [(&str, &[&str]); 14] = [
    ("wpn_decoys", &["weapons"]),
    ("wpn_noise", &["weapons"]),
    ("wpn_ready_count", &["weapons"]),
    ("wpn_total_count", &["weapons"]),
    ("wpn_preset_name", &["weapons"]),
    ("pwr_all", &["vehicle.state.power"]),
    ("light_amp", &["turret", "vehicle.state.flight.settings"]),
    ("shield_front", &["vehicle.state.shields"]),
    ("shield_back", &["vehicle.state.shields"]),
    ("shield_left", &["vehicle.state.shields"]),
    ("shield_right", &["vehicle.state.shields"]),
    ("location", &["actor.state.location"]),
    ("location_system", &["actor.state.location"]),
    ("jurisdiction", &["actor.state.location.jurisdiction"]),
];

const EMPTY_IS_UNKNOWN: [&str; 4] = [
    "wpn_preset_name",
    "location",
    "location_system",
    "jurisdiction",
];

#[test]
fn every_optional_node_is_in_the_table() {
    let listed: BTreeSet<&str> = NODES.iter().map(|node| node.path).collect();
    assert_eq!(listed.len(), NODES.len(), "duplicate paths in NODES");

    for def in FIELDS {
        let Source::Path(path) = def.source else {
            continue;
        };

        let segments: Vec<&str> = path.split('.').collect();
        for depth in 1..segments.len() {
            let prefix = segments[..depth].join(".");
            assert!(
                listed.contains(prefix.as_str()),
                "`{prefix}` is a message on the way to `{}` and can therefore be missing, but \
                 NODES does not clear it — add an entry or the sweep will not test it",
                def.id
            );
        }

        if matches!(def.shape, Shape::Gauge | Shape::Availability) {
            assert!(
                listed.contains(path),
                "`{}` resolves to a whole message and can be missing on its own, but NODES does \
                 not clear `{path}`",
                def.id
            );
        }
    }

    for optional_enum in [
        "vehicle.state.flight.state.gear",
        "vehicle.state.flight.state.vtol",
        "vehicle.state.flight.state.transformation",
    ] {
        assert!(
            listed.contains(optional_enum),
            "`{optional_enum}` is `optional` in types.proto:128-132 and is named by field"
        );
    }
}

#[test]
fn the_derived_source_table_names_every_extractor() {
    let listed: BTreeSet<&str> = DERIVED_SOURCES.iter().map(|(id, _)| *id).collect();
    let derived: BTreeSet<&str> = FIELDS
        .iter()
        .filter(|def| matches!(def.source, Source::Extract(_)))
        .map(|def| def.id)
        .collect();
    assert_eq!(
        listed, derived,
        "DERIVED_SOURCES has drifted from fields.toml"
    );

    let nodes: BTreeSet<&str> = NODES.iter().map(|node| node.path).collect();
    for (id, sources) in DERIVED_SOURCES {
        for source in sources {
            assert!(
                nodes.contains(source),
                "`{id}` names `{source}`, which is not in NODES"
            );
        }
    }
}

#[test]
fn the_full_frame_reads_a_real_value_for_every_field() {
    let frame = full_frame();

    for def in FIELDS {
        let value = def
            .read(&frame)
            .unwrap_or_else(|| panic!("`{}` reads nothing out of a fully populated frame", def.id));

        let rendered = format(def, value, Surface::Key);
        assert_ne!(
            rendered, NO_DATA,
            "`{}` renders no data from a fully populated frame",
            def.id
        );
        assert_ne!(
            rendered,
            format(def, zero_value(def), Surface::Key),
            "`{}` renders its zero from a fully populated frame, so nothing below can tell the \
             two apart",
            def.id
        );
        assert_eq!(
            gauge_digest(def, &frame),
            gauge_digest(def, &frame),
            "`{}` is not deterministic",
            def.id
        );
    }
}

#[test]
fn an_absent_node_reads_no_data_on_every_key_type() {
    let full = full_frame();
    let mut cases = 0usize;

    for Node { path, clear } in NODES {
        let mut frame = full.clone();
        clear(&mut frame);

        for def in FIELDS {
            if !removed_by(def, path) {
                assert!(
                    def.read(&frame).is_some(),
                    "clearing `{path}` also took out `{}`, which does not live under it",
                    def.id
                );
                continue;
            }
            cases += 1;

            assert_eq!(
                def.read(&frame),
                None,
                "`{}` invented a value with `{path}` absent",
                def.id
            );

            let digest = gauge_digest(def, &frame);
            assert_eq!(
                digest, NO_DATA,
                "the gauge key for `{}` shows `{digest}` with `{path}` absent",
                def.id
            );
            assert_ne!(
                digest,
                format(def, zero_value(def), Surface::Key),
                "the gauge key for `{}` renders absence and zero identically",
                def.id
            );

            let state = state_toggle::state(def, Some(&frame));
            assert_eq!(
                state,
                Mirrored::Unknown,
                "the state-toggle key for `{}` reads `{}` with `{path}` absent",
                def.id,
                state.as_str()
            );
            let expected = match def.access {
                Access::ReadOnly => Press::Swallow(Swallowed::NotToggleable),
                _ => Press::Swallow(Swallowed::Unknown),
            };
            assert_eq!(
                state_toggle::press(def, state),
                expected,
                "a press on `{}` with `{path}` absent must go nowhere",
                def.id
            );

            if def.id.starts_with(annunciator::FIELD_PREFIX) {
                let lamp = State::from_value(def.read(&frame));
                assert_eq!(
                    lamp,
                    State::Off,
                    "the `{}` lamp lit up with `{path}` absent",
                    def.id
                );
                assert_ne!(lamp, State::Nominal);
            }
        }
    }

    assert!(
        cases >= 300,
        "the sweep only covered {cases} absence cases, which is too few to be the whole catalog"
    );
    eprintln!(
        "absence sweep: {cases} (node, field) cases over {} nodes and {} fields",
        NODES.len(),
        FIELDS.len()
    );
}

#[test]
fn a_zero_sentinel_renders_as_unknown_and_not_as_zero() {
    let frame = all_present_defaults();

    for def in FIELDS {
        let Some(sentinel) = def.zero_sentinel else {
            continue;
        };
        if EMPTY_IS_UNKNOWN.contains(&def.id) {
            continue;
        }

        let value = def
            .read(&frame)
            .unwrap_or_else(|| panic!("`{}` reads nothing out of a present frame", def.id));
        assert_eq!(
            format(def, value, Surface::Key),
            sentinel,
            "`{}` carries a zero_sentinel but does not render it for a zero",
            def.id
        );
        assert_eq!(
            gauge_digest(def, &frame),
            sentinel,
            "the gauge key for `{}` does not show its zero_sentinel",
            def.id
        );
        assert_ne!(
            sentinel, NO_DATA,
            "`{}`'s sentinel is the absence glyph",
            def.id
        );
    }
}

#[test]
fn a_balance_of_zero_and_an_unset_crew_role_both_read_as_unknown() {
    let frame = TelemetryStreamResponse {
        actor: Some(ActorFrame {
            state: Some(ActorState::default()),
            ..ActorFrame::default()
        }),
        ..TelemetryStreamResponse::default()
    };

    let uec = def("uec");
    assert_eq!(
        uec.read(&frame),
        Some(Value::I64(0)),
        "the section is present"
    );
    assert_eq!(gauge_digest(uec, &frame), "---");

    let crew_role = def("crew_role");
    assert_eq!(gauge_digest(crew_role, &frame), "---");

    assert_ne!(gauge_digest(uec, &frame), NO_DATA);
    assert_ne!(gauge_digest(crew_role, &frame), NO_DATA);
}

#[test]
fn a_genuine_zero_renders_as_a_zero() {
    let frame = all_present_defaults();

    for def in FIELDS {
        if def.zero_sentinel.is_some() || matches!(def.shape, Shape::Str) {
            continue;
        }

        let value = def.read(&frame).unwrap_or_else(|| {
            panic!(
                "`{}` reads nothing out of a frame where every section is present — a present \
                 default is a value, not an absence",
                def.id
            )
        });
        assert_eq!(
            value,
            zero_value(def),
            "`{}` does not read its own zero out of an all-defaults frame",
            def.id
        );

        let rendered = format(def, value, Surface::Key);
        assert_ne!(
            rendered, NO_DATA,
            "`{}` renders a present zero as no data",
            def.id
        );
        assert!(
            gauge_digest(def, &frame).starts_with(&rendered),
            "the gauge key for `{}` shows `{}` rather than its zero `{rendered}`",
            def.id,
            gauge_digest(def, &frame)
        );
    }
}

#[test]
fn a_speed_of_zero_is_zero_and_not_no_data() {
    let frame = TelemetryStreamResponse {
        vehicle: Some(VehicleFrame {
            state: Some(VehicleState {
                flight: Some(VehicleFlight {
                    instruments: Some(VehicleFlightInstruments {
                        speed: 0.0,
                        ..VehicleFlightInstruments::default()
                    }),
                    ..VehicleFlight::default()
                }),
                ..VehicleState::default()
            }),
        }),
        ..TelemetryStreamResponse::default()
    };

    let speed = def("speed");
    assert_eq!(speed.read(&frame), Some(Value::F32(0.0)));
    assert_eq!(gauge_digest(speed, &frame), "0");

    let mut absent = frame.clone();
    absent.vehicle = None;
    assert_eq!(gauge_digest(speed, &absent), NO_DATA);
}

#[test]
fn unspecified_is_a_third_case_and_never_the_first_real_member() {
    let present = all_present_defaults();
    let absent = TelemetryStreamResponse::default();
    let mut swept = 0usize;

    for def in FIELDS {
        let Some(states) = def.states() else {
            continue;
        };
        swept += 1;

        let first_real = states
            .iter()
            .find(|state| state.ordinal != 0)
            .unwrap_or_else(|| panic!("`{}` resolves to an enum with only UNSPECIFIED", def.id));
        assert_eq!(
            states.first().map(|state| (state.ordinal, state.name)),
            Some((0, "UNSPECIFIED")),
            "`{}` does not reserve ordinal 0 for UNSPECIFIED",
            def.id
        );

        let value = def
            .read(&present)
            .unwrap_or_else(|| panic!("`{}` reads nothing out of a present frame", def.id));
        assert_eq!(
            value,
            Value::Enum {
                ordinal: 0,
                name: Some("UNSPECIFIED")
            },
            "`{}` does not read a present UNSPECIFIED as ordinal 0",
            def.id
        );

        // A field may name UNSPECIFIED outright, as master mode names SC's SMP mode.
        let named = def
            .words
            .iter()
            .find(|(from, _)| *from == "UNSPECIFIED")
            .map(|(_, to)| *to);
        for (what, unknown, expected) in [
            (
                "UNSPECIFIED",
                value,
                named.or(def.zero_sentinel).unwrap_or("UNKNOWN"),
            ),
            (
                "an undefined ordinal",
                Value::enum_at(states, 4242),
                "UNKNOWN",
            ),
        ] {
            let rendered = format(def, unknown, Surface::Key);
            assert_eq!(
                rendered, expected,
                "`{}` renders {what} as `{rendered}`",
                def.id
            );
            assert_ne!(
                rendered,
                format(
                    def,
                    Value::enum_at(states, first_real.ordinal),
                    Surface::Key
                ),
                "`{}` renders {what} the same as `{}`",
                def.id,
                first_real.name
            );
            assert_ne!(
                rendered,
                gauge_digest(def, &absent),
                "`{}` renders {what} exactly as it renders an absent section",
                def.id
            );
        }
    }

    assert!(swept >= 17, "only {swept} enum-shaped fields were swept");
}

#[test]
fn unspecified_and_absent_share_slot_zero_on_purpose() {
    let gear = def("gear");

    let unspecified = with_gear(Some(VehicleComponentDeploymentState::Unspecified as i32));
    let absent_leaf = with_gear(None);
    let absent_section = TelemetryStreamResponse::default();

    for (what, frame) in [
        ("UNSPECIFIED", &unspecified),
        ("an absent `gear`", &absent_leaf),
        ("an absent `vehicle`", &absent_section),
    ] {
        let state = state_toggle::state(gear, Some(frame));
        assert_eq!(state, Mirrored::Unknown, "{what} is not slot 0");
        assert_ne!(state, Mirrored::Off, "{what} would assert the gear is up");
        assert_eq!(
            state_toggle::press(gear, state),
            Press::Swallow(Swallowed::Unknown),
            "{what} must swallow the press"
        );
    }

    let retracted = with_gear(Some(VehicleComponentDeploymentState::Retracted as i32));
    let state = state_toggle::state(gear, Some(&retracted));
    assert_eq!(state, Mirrored::Off);
    assert_eq!(
        state_toggle::press(gear, state),
        Press::Fire("v_toggle_landing_system")
    );

    assert_eq!(gauge_digest(gear, &unspecified), "UNKNOWN");
    assert_eq!(gauge_digest(gear, &absent_leaf), NO_DATA);
    assert_eq!(gauge_digest(gear, &absent_section), NO_DATA);

    let key = KeyInstance::new(
        sc_streamdeck::keys::STATE_TOGGLE,
        "DEVICE0",
        json!({ "field_id": "gear" }),
    );
    let update = state_toggle::render(
        "ctx-1",
        &key,
        &ctx(Some(&absent_section)),
        None,
        None,
        || false,
        |_| false,
    )
    .expect("a configured state-toggle paints");
    assert_eq!(update.digest, Mirrored::Unknown.as_str());
    assert_eq!(
        update.commands,
        vec![sd_protocol::Outbound::set_state(
            "ctx-1",
            Mirrored::Unknown.slot()
        )]
    );
}

#[test]
fn an_absent_annunciator_panel_is_unlit_rather_than_nominal() {
    let absent = TelemetryStreamResponse::default();
    let nominal = with_annunciators(AnnunciatorState::Nominal);

    for system in annunciator::SYSTEMS {
        let def = def(&format!("{}{system}", annunciator::FIELD_PREFIX));

        assert_eq!(State::from_value(def.read(&absent)), State::Off);
        assert_eq!(State::from_value(def.read(&nominal)), State::Nominal);

        assert_ne!(
            annunciator::image_path(system, State::Off, Phase::Steady),
            annunciator::image_path(system, State::Nominal, Phase::Steady),
        );
    }

    let pwr = def("ann_pwr");
    assert_eq!(gauge_digest(pwr, &absent), NO_DATA);
    assert_eq!(gauge_digest(pwr, &nominal), "NOMINAL");

    let key = KeyInstance::new(
        sc_streamdeck::keys::ANNUNCIATOR,
        "DEVICE0",
        json!({ "field_id": "ann_pwr" }),
    );

    let live = annunciator::render("ctx-1", &key, &ctx(Some(&absent)), |_| false)
        .expect("a bound lamp paints");
    assert_eq!(
        live.digest,
        annunciator::image_path("pwr", State::Off, Phase::Steady)
    );

    let offline = annunciator::render(
        "ctx-1",
        &key,
        &RenderContext {
            frame: None,
            phase: FlashPhase::at(0),
            stale: false,
            live: false,
            dead: false,
            tick: 0,
            must_draw: false,
        },
        |_| false,
    )
    .expect("a bound lamp paints");
    assert_eq!(
        offline.digest,
        annunciator::image_path("pwr", State::Off, Phase::Stale)
    );
    assert_ne!(offline.digest, live.digest);
}

#[test]
fn light_amplification_is_unknown_only_when_both_seats_are_gone() {
    let light_amp = def("light_amp");
    let full = full_frame();

    assert!(light_amp.read(&full).is_some());

    let mut no_turret = full.clone();
    no_turret.turret = None;
    assert!(
        light_amp.read(&no_turret).is_some(),
        "the cockpit setting is still there; absence of one seat is not absence of data"
    );

    let mut no_settings = full.clone();
    flight(&mut no_settings).settings = None;
    assert!(
        light_amp.read(&no_settings).is_some(),
        "the turret is still there"
    );

    let mut neither = full.clone();
    neither.turret = None;
    flight(&mut neither).settings = None;
    assert_eq!(light_amp.read(&neither), None);
    assert_eq!(gauge_digest(light_amp, &neither), NO_DATA);
    assert_eq!(
        state_toggle::state(light_amp, Some(&neither)),
        Mirrored::Unknown,
        "never slot 1 Off, which would say light amplification is switched off"
    );
}

#[test]
fn the_events_frame_is_not_readable_through_the_catalog() {
    for def in FIELDS {
        if let Source::Path(path) = def.source {
            assert!(
                !removes("events", path),
                "`{}` reads `{path}`, but EventsFrame stays out of the catalog",
                def.id
            );
        }
    }

    let with_events = full_frame();
    let mut without = with_events.clone();
    without.events = None;
    for def in FIELDS {
        assert_eq!(
            def.read(&with_events).is_some(),
            def.read(&without).is_some(),
            "`{}` noticed the events section",
            def.id
        );
        assert_eq!(
            gauge_digest(def, &with_events),
            gauge_digest(def, &without),
            "`{}` renders differently with and without the events section",
            def.id
        );
    }
}

#[test]
fn a_present_but_empty_weapons_frame_counts_zero_and_an_absent_one_does_not() {
    let empty = TelemetryStreamResponse {
        weapons: Some(WeaponsFrame::default()),
        ..TelemetryStreamResponse::default()
    };
    let absent = TelemetryStreamResponse::default();

    for id in [
        "wpn_decoys",
        "wpn_noise",
        "wpn_ready_count",
        "wpn_total_count",
    ] {
        let def = def(id);
        assert_eq!(
            def.read(&empty),
            Some(Value::U32(0)),
            "`{id}` from a present frame"
        );
        assert_eq!(gauge_digest(def, &empty), "0");

        assert_eq!(def.read(&absent), None, "`{id}` from no frame at all");
        assert_eq!(gauge_digest(def, &absent), NO_DATA);
    }
}

#[test]
fn no_frame_at_all_is_the_same_reading_as_an_absent_section() {
    for def in FIELDS {
        let readout = gauge::evaluate(&gauge_key(def.id), &ctx(None))
            .unwrap_or_else(|| panic!("`{}` is a catalog id", def.id));
        assert_eq!(
            readout.digest(),
            NO_DATA,
            "`{}` shows something with no frame at all",
            def.id
        );
        assert_eq!(
            state_toggle::state(def, None),
            Mirrored::Unknown,
            "`{}`",
            def.id
        );
    }
}

fn full_frame() -> TelemetryStreamResponse {
    TelemetryStreamResponse {
        header: Some(FrameHeader {
            sequence: 1,
            game_time_unix_ms: 1_700_000_000_000,
        }),
        vehicle: Some(VehicleFrame {
            state: Some(VehicleState {
                name: "Aurora MR".to_owned(),
                class_name: "Aurora".to_owned(),
                manufacturer: "Roberts Space Industries".to_owned(),
                r#type: VehicleType::Spaceship as i32,
                lights_enabled: true,
                doors: Some(VehicleDoorState {
                    open_state: DoorOpenState::Opened as i32,
                    lock_state: DoorLockState::Locked as i32,
                }),
                annunciators: Some(annunciator_panel(AnnunciatorState::Nominal)),
                flight: Some(VehicleFlight {
                    state: Some(VehicleFlightState {
                        is_landed: true,
                        gear: Some(VehicleComponentDeploymentState::Deployed as i32),
                        vtol: Some(VehicleComponentDeploymentState::Retracted as i32),
                        transformation: Some(VehicleComponentDeploymentState::Deploying as i32),
                    }),
                    settings: Some(flight_settings()),
                    instruments: Some(VehicleFlightInstruments {
                        speed: 214.7,
                        hydrogen_fuel: 0.734,
                        quantum_fuel: Some(0.512),
                        g_meter: Some(Gauge {
                            current: 1.4,
                            max: 5.2,
                        }),
                        boost: Some(VehicleThrusterBoost {
                            engaged: true,
                            output: 0.42,
                            reserves: 0.85,
                            critical: true,
                        }),
                        altitude: Some(1417.3),
                        radar_altitude: 42.5,
                        vertical_speed_indicator: 3.5,
                        atmospheric_density: 1.225,
                        heading: 271.5,
                    }),
                }),
                power: Some(VehiclePowerState {
                    powerplants: true,
                    engines: true,
                    weapons: true,
                    coolers: true,
                    life_support: true,
                    gravity_generators: true,
                    sensors: true,
                    shield_generators: true,
                    shield_emitters: true,
                }),
                shields: Some(VehicleShields {
                    level: 0.66,
                    faces: vec![0.9, 0.7, 0.5, 0.3],
                }),
                health: Some(0.83),
                master_mode: Some(VehicleMasterModeState {
                    mode: VehicleMasterMode::Scm as i32,
                    spooled: true,
                }),
                quantum_travel: Some(VehicleQuantumTravel {
                    state: QuantumTravelState::Aligning as i32,
                    spool_ratio: 0.75,
                    calibration_ratio: 0.5,
                    destination: Some(place("Stanton2b", "Daymar")),
                    eta_seconds: Some(95.0),
                    remaining_distance_m: Some(1.2e10),
                }),
            }),
        }),
        weapons: Some(WeaponsFrame {
            settings: Some(WeaponsSettings {
                fallback_convergence_distance: true,
                magnified_ui: true,
                precision_lines: true,
                staggered_fire: true,
                use_lag_pips: true,
                use_single_pips: true,
                use_fading_pips: true,
                gimbals_locked: true,
            }),
            preset_index: 2,
            preset_name: "All Weapons".to_owned(),
            weapons: vec![weapon(true), weapon(true), weapon(false)],
            countermeasures: vec![
                pod(CountermeasureType::Decoy, 12),
                pod(CountermeasureType::Noise, 7),
            ],
        }),
        events: Some(EventsFrame {
            events: vec![GameEvent {
                r#type: GameEventType::ActorEnterSeat as i32,
            }],
        }),
        actor: Some(ActorFrame {
            vitals: Some(ActorVitals {
                health: Some(Gauge {
                    current: 87.5,
                    max: 100.0,
                }),
                oxygen: Some(Gauge {
                    current: 92.0,
                    max: 100.0,
                }),
                hunger: Some(Gauge {
                    current: 70.5,
                    max: 100.0,
                }),
                thirst: Some(Gauge {
                    current: 65.25,
                    max: 100.0,
                }),
                body_temperature: Some(Gauge {
                    current: 36.6,
                    max: 42.0,
                }),
                heart_rate: 82.0,
                gravity: 0.92,
                pressure: 1.0,
                intoxication_level: 2,
            }),
            state: Some(ActorState {
                locomotion: ActorLocomotionState::Seated as i32,
                crew_role: ActorCrewRole::Pilot as i32,
                seat_name: "Pilot Seat".to_owned(),
                uec_balance: 1_234_567,
                operator_mode: Some(ActorOperatorMode::Scanning as i32),
                location: Some(ActorLocation {
                    hierarchy: vec![place("Stanton", "Stanton"), place("Stanton2", "Crusader")],
                    jurisdiction: Some(place("Crusader", "Crusader Industries")),
                    armistice_zone: true,
                }),
                tracked_contract: None,
                crime_stat: 2,
                player_name: "CMDR_VEGA".to_owned(),
            }),
            environment: Some(ActorEnvironment {
                external_temperature: 21.5,
                ambient_radiation_rate: 0.125,
                breathable_atmosphere: true,
            }),
        }),
        force_feedback: Some(ForceFeedbackFrame {
            angular: Some(axes(0.11)),
            linear: Some(axes(0.21)),
            gunfire: 0.31,
            stick_shaker: 0.15,
        }),
        turret: Some(TurretFrame {
            light_amplification: true,
        }),
        game: Some(GameFrame {
            state: GameState::InGame as i32,
            menu_open: false,
            game_mode: "SC_Default".to_owned(),
            debug: Some(GameDebugInfo {
                fps: 72.0,
                frame_time_ms: 13.9,
                main_thread_ms: 9.1,
                render_thread_ms: 6.4,
                gpu_ms: Some(12.2),
                vram: Some(VideoMemory {
                    used_mb: 6300,
                    budget_mb: 8192,
                }),
                network: Some(NetworkStats {
                    ping_ms: 41.0,
                    packet_loss_percent: 0.3,
                    bits_per_second_in: 312_000,
                    bits_per_second_out: 48_000,
                }),
                server: Some(ServerPerformance {
                    fps: 28.0,
                    min_frame_time_ms: 22.0,
                    max_frame_time_ms: 60.0,
                    hitch_count: 2,
                }),
                universe_time_unix_ms: 1_700_000_000_000,
                shard_id: Some("pub-euw1b-001".to_owned()),
                shard_name: Some("EUW 001".to_owned()),
            }),
        }),
    }
}

fn all_present_defaults() -> TelemetryStreamResponse {
    TelemetryStreamResponse {
        header: Some(FrameHeader::default()),
        vehicle: Some(VehicleFrame {
            state: Some(VehicleState {
                doors: Some(VehicleDoorState::default()),
                annunciators: Some(VehicleAnnunciator::default()),
                flight: Some(VehicleFlight {
                    state: Some(VehicleFlightState {
                        gear: Some(0),
                        vtol: Some(0),
                        transformation: Some(0),
                        ..VehicleFlightState::default()
                    }),
                    settings: Some(VehicleFlightSettings {
                        ifcs_coupled: Some(Availability::default()),
                        ifcs_esp: Some(Availability::default()),
                        ifcs_gravity_compensation: Some(Availability::default()),
                        ifcs_g_safe: Some(Availability::default()),
                        ifcs_cruise_mode: Some(Availability::default()),
                        ifcs_speed_limiter: Some(Availability::default()),
                        ifcs_proximity_assist: Some(Availability::default()),
                        ifcs_proximity_assist_landing: Some(Availability::default()),
                        ifcs_stability: Some(Availability::default()),
                        ifcs_core: Some(Availability::default()),
                        ifcs_wind_compensation: Some(Availability::default()),
                        ifcs_command_behaviour: Some(Availability::default()),
                        ..VehicleFlightSettings::default()
                    }),
                    instruments: Some(VehicleFlightInstruments {
                        altitude: Some(0.0),
                        quantum_fuel: Some(0.0),
                        g_meter: Some(Gauge::default()),
                        boost: Some(VehicleThrusterBoost::default()),
                        ..VehicleFlightInstruments::default()
                    }),
                }),
                power: Some(VehiclePowerState::default()),
                shields: Some(VehicleShields {
                    faces: vec![0.0; 4],
                    ..VehicleShields::default()
                }),
                health: Some(0.0),
                master_mode: Some(VehicleMasterModeState::default()),
                quantum_travel: Some(VehicleQuantumTravel {
                    destination: Some(LocationName::default()),
                    eta_seconds: Some(0.0),
                    remaining_distance_m: Some(0.0),
                    ..VehicleQuantumTravel::default()
                }),
                ..VehicleState::default()
            }),
        }),
        weapons: Some(WeaponsFrame {
            settings: Some(WeaponsSettings::default()),
            ..WeaponsFrame::default()
        }),
        events: Some(EventsFrame::default()),
        actor: Some(ActorFrame {
            vitals: Some(ActorVitals {
                health: Some(Gauge::default()),
                oxygen: Some(Gauge::default()),
                hunger: Some(Gauge::default()),
                thirst: Some(Gauge::default()),
                body_temperature: Some(Gauge::default()),
                ..ActorVitals::default()
            }),
            state: Some(ActorState {
                operator_mode: Some(0),
                location: Some(ActorLocation {
                    hierarchy: vec![LocationName::default()],
                    jurisdiction: Some(LocationName::default()),
                    armistice_zone: false,
                }),
                ..ActorState::default()
            }),
            environment: Some(ActorEnvironment::default()),
        }),
        force_feedback: Some(ForceFeedbackFrame {
            angular: Some(FeedbackAxes {
                x: Some(AxisFeedback::default()),
                y: Some(AxisFeedback::default()),
                z: Some(AxisFeedback::default()),
            }),
            linear: Some(FeedbackAxes {
                x: Some(AxisFeedback::default()),
                y: Some(AxisFeedback::default()),
                z: Some(AxisFeedback::default()),
            }),
            ..ForceFeedbackFrame::default()
        }),
        turret: Some(TurretFrame::default()),
        game: Some(GameFrame {
            debug: Some(GameDebugInfo {
                gpu_ms: Some(0.0),
                vram: Some(VideoMemory::default()),
                network: Some(NetworkStats::default()),
                server: Some(ServerPerformance::default()),
                shard_id: Some(String::new()),
                shard_name: Some(String::new()),
                ..GameDebugInfo::default()
            }),
            ..GameFrame::default()
        }),
    }
}

fn flight_settings() -> VehicleFlightSettings {
    let on = Some(Availability {
        enabled: true,
        active: true,
    });
    VehicleFlightSettings {
        ifcs_coupled: on,
        ifcs_esp: on,
        ifcs_gravity_compensation: on,
        ifcs_g_safe: on,
        ifcs_cruise_mode: on,
        ifcs_spacebreak_enables_boost: true,
        ifcs_speed_limiter: on,
        ifcs_proximity_assist: on,
        ifcs_proximity_assist_landing: on,
        ifcs_stability: on,
        ifcs_core: on,
        advanced_hud_enabled_scm: true,
        advanced_hud_enabled_nav: true,
        advanced_hud_labels: true,
        course_prediction: true,
        ifcs_wind_compensation: on,
        ifcs_g_safe_disabled_by_boost: true,
        ifcs_command_behaviour: on,
        flight_light_amplification: true,
    }
}

fn annunciator_panel(state: AnnunciatorState) -> VehicleAnnunciator {
    let raw = state as i32;
    VehicleAnnunciator {
        pwr: raw,
        wpn: raw,
        thr: raw,
        shld: raw,
        cool: raw,
        qdrv: raw,
        radr: raw,
        prox: raw,
        hit: raw,
        misl: raw,
    }
}

fn with_annunciators(state: AnnunciatorState) -> TelemetryStreamResponse {
    TelemetryStreamResponse {
        vehicle: Some(VehicleFrame {
            state: Some(VehicleState {
                annunciators: Some(annunciator_panel(state)),
                ..VehicleState::default()
            }),
        }),
        ..TelemetryStreamResponse::default()
    }
}

fn with_gear(gear: Option<i32>) -> TelemetryStreamResponse {
    TelemetryStreamResponse {
        vehicle: Some(VehicleFrame {
            state: Some(VehicleState {
                flight: Some(VehicleFlight {
                    state: Some(VehicleFlightState {
                        gear,
                        ..VehicleFlightState::default()
                    }),
                    ..VehicleFlight::default()
                }),
                ..VehicleState::default()
            }),
        }),
        ..TelemetryStreamResponse::default()
    }
}

fn axes(base: f32) -> FeedbackAxes {
    FeedbackAxes {
        x: Some(AxisFeedback {
            resistance: base,
            damping: base + 0.01,
        }),
        y: Some(AxisFeedback {
            resistance: base + 0.02,
            damping: base + 0.03,
        }),
        z: Some(AxisFeedback {
            resistance: base + 0.04,
            damping: base + 0.05,
        }),
    }
}

fn weapon(ready: bool) -> WeaponState {
    WeaponState {
        name: "CF-227 Badger Laser Repeater".to_owned(),
        is_powered: true,
        ready_to_fire: ready,
        contained_in_preset: true,
    }
}

fn pod(kind: CountermeasureType, amount: u32) -> Countermeasures {
    Countermeasures {
        r#type: kind as i32,
        amount,
    }
}

fn def(id: &str) -> &'static FieldDef {
    field(id).unwrap_or_else(|| panic!("`{id}` is in fields.toml"))
}

fn removes(node: &str, path: &str) -> bool {
    path == node
        || path
            .strip_prefix(node)
            .is_some_and(|rest| rest.starts_with('.'))
}

fn removed_by(def: &FieldDef, node: &str) -> bool {
    match def.source {
        Source::Path(path) => removes(node, path),
        Source::Extract(_) => derived_sources(def.id)
            .iter()
            .all(|source| removes(node, source)),
    }
}

fn derived_sources(id: &str) -> &'static [&'static str] {
    DERIVED_SOURCES
        .iter()
        .find(|(name, _)| *name == id)
        .map(|(_, sources)| *sources)
        .unwrap_or_else(|| panic!("`{id}` is derived but DERIVED_SOURCES does not name it"))
}

fn zero_value(def: &FieldDef) -> Value<'static> {
    match def.shape {
        Shape::F32 => Value::F32(0.0),
        Shape::Bool => Value::Bool(false),
        Shape::I32 => Value::I32(0),
        Shape::I64 => Value::I64(0),
        Shape::U32 => Value::U32(0),
        Shape::Str => Value::Str(""),
        Shape::Enum(states) => Value::enum_at(states, 0),
        Shape::Gauge => Value::Gauge {
            current: 0.0,
            max: 0.0,
        },
        Shape::Availability => Value::Availability {
            enabled: false,
            active: false,
        },
    }
}

fn gauge_key(field_id: &str) -> KeyInstance {
    KeyInstance::new(
        sc_streamdeck::keys::GAUGE,
        "DEVICE0",
        json!({ "field_id": field_id }),
    )
}

fn ctx(frame: Option<&TelemetryStreamResponse>) -> RenderContext<'_> {
    RenderContext {
        frame,
        phase: FlashPhase::at(0),
        stale: false,
        live: true,
        dead: false,
        tick: 0,
        must_draw: false,
    }
}

fn gauge_digest(def: &FieldDef, frame: &TelemetryStreamResponse) -> String {
    gauge::evaluate(&gauge_key(def.id), &ctx(Some(frame)))
        .unwrap_or_else(|| panic!("`{}` is a catalog id, so the gauge key resolves it", def.id))
        .digest()
}

fn game(f: &mut TelemetryStreamResponse) -> &mut GameFrame {
    f.game.as_mut().expect("the frame has a game section")
}

fn debug(f: &mut TelemetryStreamResponse) -> &mut GameDebugInfo {
    game(f)
        .debug
        .as_mut()
        .expect("the game section has debug statistics")
}

fn vehicle(f: &mut TelemetryStreamResponse) -> &mut VehicleFrame {
    f.vehicle.as_mut().expect("the frame has a vehicle")
}

fn vehicle_state(f: &mut TelemetryStreamResponse) -> &mut VehicleState {
    vehicle(f).state.as_mut().expect("the vehicle has a state")
}

fn flight(f: &mut TelemetryStreamResponse) -> &mut VehicleFlight {
    vehicle_state(f)
        .flight
        .as_mut()
        .expect("the vehicle state has a flight section")
}

fn flight_state(f: &mut TelemetryStreamResponse) -> &mut VehicleFlightState {
    flight(f)
        .state
        .as_mut()
        .expect("the flight section has a state")
}

fn settings(f: &mut TelemetryStreamResponse) -> &mut VehicleFlightSettings {
    flight(f)
        .settings
        .as_mut()
        .expect("the flight section has settings")
}

fn instruments(f: &mut TelemetryStreamResponse) -> &mut VehicleFlightInstruments {
    flight(f)
        .instruments
        .as_mut()
        .expect("the flight section has instruments")
}

fn actor(f: &mut TelemetryStreamResponse) -> &mut ActorFrame {
    f.actor.as_mut().expect("the frame has an actor")
}

fn actor_state(f: &mut TelemetryStreamResponse) -> &mut ActorState {
    actor(f).state.as_mut().expect("the actor has a state")
}

fn place(id: &str, display_name: &str) -> LocationName {
    LocationName {
        id: id.to_owned(),
        display_name: display_name.to_owned(),
    }
}

fn vitals(f: &mut TelemetryStreamResponse) -> &mut ActorVitals {
    actor(f).vitals.as_mut().expect("the actor has vitals")
}

fn force_feedback(f: &mut TelemetryStreamResponse) -> &mut ForceFeedbackFrame {
    f.force_feedback
        .as_mut()
        .expect("the frame has force feedback")
}

fn angular(f: &mut TelemetryStreamResponse) -> &mut FeedbackAxes {
    force_feedback(f)
        .angular
        .as_mut()
        .expect("force feedback has angular axes")
}

fn linear(f: &mut TelemetryStreamResponse) -> &mut FeedbackAxes {
    force_feedback(f)
        .linear
        .as_mut()
        .expect("force feedback has linear axes")
}
