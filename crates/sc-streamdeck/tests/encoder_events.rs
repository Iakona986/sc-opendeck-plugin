mod common;

use std::time::Duration;

use common::{feedback_of, is_set_feedback, log_line, FakeApp, ENCODER_MASTER_MODE, PATIENCE};
use sc_streamdeck::keys::instruments::{self, dials};
use sc_streamdeck::keys::{KeyInstance, ENCODER_INSTRUMENTS};
use sc_streamdeck::outbound::KeyUpdate;
use sc_streamdeck::tick::{FlashPhase, RenderContext};
use sc_telemetry_mock::MockServer;
use sc_telemetry_proto::v1::{
    TelemetryStreamResponse, TriggerGameActionStatus, VehicleComponentDeploymentState,
    VehicleFlight, VehicleFlightInstruments, VehicleFlightState, VehicleFrame, VehicleMasterMode,
    VehicleMasterModeState, VehiclePowerState, VehicleState,
};
use serde_json::{json, Value};

const DIAL: &str = "encoder-0";
const OTHER: &str = "encoder-1";

fn ctx(frame: Option<&TelemetryStreamResponse>) -> RenderContext<'_> {
    RenderContext {
        frame,
        phase: FlashPhase::at(0),
        stale: false,
        live: frame.is_some(),
        dead: false,
        tick: 0,
        must_draw: false,
    }
}

fn picture_of(update: &KeyUpdate) -> Value {
    match &update.commands[..] {
        [sd_protocol::Outbound::SetFeedback { payload, .. }] => payload.clone(),
        other => panic!("expected one setFeedback, got {other:?}"),
    }
}

/// What a master mode dial shows, drawn by the library for comparison.
fn master_picture(frame: Option<&TelemetryStreamResponse>) -> Value {
    let key = KeyInstance::new(ENCODER_MASTER_MODE, "DEVICE0", json!({}));
    picture_of(&dials::render_master_mode("ctx", &key, &ctx(frame), |_| false).expect("draws"))
}

fn instruments_picture(settings: &Value, frame: Option<&TelemetryStreamResponse>) -> Value {
    let key = KeyInstance::new(ENCODER_INSTRUMENTS, "DEVICE0", settings.clone());
    picture_of(
        &instruments::flight_dial::render(
            "ctx",
            &key,
            &ctx(frame),
            instruments::flight_dial::FlightDial::default(),
            &instruments::flight_dial::Watch::default(),
            None,
            |_| false,
        )
        .expect("draws"),
    )
}

async fn next_feedback(app: &mut FakeApp, context: &str) -> Value {
    let command = app
        .wait_for(|command| is_set_feedback(command, context))
        .await;
    feedback_of(&command).clone()
}

/// Reads the strip until each context shows its wanted picture; returns everything read.
async fn settle(app: &mut FakeApp, wanted: &[(&str, &Value)]) -> Vec<Value> {
    let deadline = tokio::time::Instant::now() + PATIENCE;
    let mut read = Vec::new();
    let mut showing = std::collections::HashMap::new();
    loop {
        for command in app.collect_for(Duration::from_millis(100)).await {
            if command["event"] == "setFeedback" {
                let context = command["context"].as_str().unwrap_or_default().to_owned();
                showing.insert(context, feedback_of(&command).clone());
            }
            read.push(command);
        }
        if wanted
            .iter()
            .all(|(context, picture)| showing.get(*context) == Some(*picture))
        {
            return read;
        }
        assert!(
            tokio::time::Instant::now() < deadline,
            "the strip never showed the wanted pictures for {:?}",
            wanted
                .iter()
                .map(|(context, _)| context)
                .collect::<Vec<_>>()
        );
    }
}

fn feedbacks<'a>(commands: &'a [Value], context: &str) -> Vec<&'a Value> {
    commands
        .iter()
        .filter(|command| is_set_feedback(command, context))
        .collect()
}

const SETTLED: Duration = Duration::from_millis(1500);

#[tokio::test]
async fn a_dial_paints_itself_through_set_feedback() {
    let mut app = FakeApp::start().await;
    app.encoder_will_appear(ENCODER_MASTER_MODE, DIAL, json!({}))
        .await;

    let feedback = next_feedback(&mut app, DIAL).await;
    assert_eq!(feedback, master_picture(None));
    assert!(feedback[instruments::ITEM]
        .as_str()
        .is_some_and(|uri| uri.starts_with("data:image/png;base64,")));

    app.shutdown().await;
}

#[tokio::test]
async fn an_encoder_event_is_logged_verbatim() {
    let mut app = FakeApp::start().await;
    app.send_global_settings("127.0.0.1:2942", "info").await;
    app.encoder_will_appear(ENCODER_MASTER_MODE, DIAL, json!({}))
        .await;

    let appeared = app
        .wait_for(|command| {
            log_line(command).is_some_and(|line| {
                line.contains("encoder event, verbatim") && line.contains("willAppear")
            })
        })
        .await;
    let line = log_line(&appeared).expect("a log line");
    assert!(line.contains("\"controller\":\"Encoder\""), "{line}");

    app.dial_rotate(ENCODER_MASTER_MODE, DIAL, -2).await;
    let logged = app
        .wait_for(|command| {
            log_line(command).is_some_and(|line| {
                line.contains("encoder event, verbatim") && line.contains("dialRotate")
            })
        })
        .await;

    let line = log_line(&logged).expect("a log line");
    assert!(line.starts_with("INFO "), "{line}");
    for fragment in [
        "\"event\":\"dialRotate\"",
        "\"ticks\":-2",
        "\"pressed\":false",
        "\"controller\":\"Encoder\"",
    ] {
        assert!(line.contains(fragment), "{fragment} missing from: {line}");
    }

    app.shutdown().await;
}

#[tokio::test]
async fn a_keypad_key_is_not_logged_as_an_encoder() {
    let mut app = FakeApp::start().await;
    app.send_global_settings("127.0.0.1:2942", "info").await;
    app.will_appear(common::GAUGE, "gauge-key", json!({ "field_id": "alt" }))
        .await;
    app.key_down(common::GAUGE, "gauge-key", json!({ "field_id": "alt" }))
        .await;

    let quiet = app.collect_quietly().await;
    let captured: Vec<&str> = quiet
        .iter()
        .filter_map(log_line)
        .filter(|line| line.contains("encoder event, verbatim"))
        .collect();
    assert!(captured.is_empty(), "{captured:?}");

    app.shutdown().await;
}

#[tokio::test]
async fn a_gesture_on_a_context_that_never_appeared_is_a_warning_and_not_a_crash() {
    let mut app = FakeApp::start().await;
    app.send_global_settings("127.0.0.1:2942", "info").await;
    app.dial_rotate(ENCODER_MASTER_MODE, "never-seen", 1).await;

    let warned = tokio::time::timeout(
        PATIENCE,
        app.wait_for(|command| {
            log_line(command).is_some_and(|line| line.contains("unknown encoder"))
        }),
    )
    .await;
    assert!(warned.is_ok(), "no warning for a gesture on a dead context");

    app.shutdown().await;
}

const GEAR_ACTION: &str = "v_toggle_landing_system";
const SHIELDS_ACTION: &str = "v_power_toggle_shields";

fn cockpit(hydrogen: f32) -> TelemetryStreamResponse {
    TelemetryStreamResponse {
        vehicle: Some(VehicleFrame {
            state: Some(VehicleState {
                flight: Some(VehicleFlight {
                    state: Some(VehicleFlightState {
                        gear: Some(VehicleComponentDeploymentState::Deployed as i32),
                        ..VehicleFlightState::default()
                    }),
                    instruments: Some(VehicleFlightInstruments {
                        hydrogen_fuel: hydrogen,
                        ..VehicleFlightInstruments::default()
                    }),
                    ..VehicleFlight::default()
                }),
                power: Some(VehiclePowerState {
                    shield_generators: true,
                    engines: true,
                    ..VehiclePowerState::default()
                }),
                master_mode: Some(VehicleMasterModeState {
                    mode: VehicleMasterMode::Scm as i32,
                    spooled: true,
                }),
                ..VehicleState::default()
            }),
        }),
        ..TelemetryStreamResponse::default()
    }
}

async fn game_holding(
    frame: TelemetryStreamResponse,
    status: TriggerGameActionStatus,
) -> MockServer {
    MockServer::builder()
        .frames([frame])
        .interval(Duration::from_millis(20))
        .freeze()
        .actions([
            (GEAR_ACTION, "spaceship_movement"),
            (SHIELDS_ACTION, "spaceship_power"),
            (dials::NAV_ACTION, "spaceship_general"),
            (dials::SCM_ACTION, "spaceship_general"),
            (dials::CYCLE_ACTION, "spaceship_general"),
        ])
        .trigger_status(status)
        .start()
        .await
}

#[tokio::test]
async fn an_encoder_press_maps_every_trigger_status() {
    let frame = cockpit(0.5);
    let wanted = master_picture(Some(&frame));
    for (status, expected) in [
        (TriggerGameActionStatus::Ok, Some("showOk")),
        (TriggerGameActionStatus::MapInactive, Some("showAlert")),
        (TriggerGameActionStatus::RateLimited, None),
        (TriggerGameActionStatus::UnknownAction, Some("showAlert")),
        (TriggerGameActionStatus::Failed, Some("showAlert")),
        (TriggerGameActionStatus::Unspecified, Some("showAlert")),
    ] {
        let named = status.as_str_name();
        let game = game_holding(cockpit(0.5), status).await;
        let mut app = FakeApp::start().await;
        app.send_global_settings(&game.addr().to_string(), "debug")
            .await;
        app.encoder_will_appear(ENCODER_MASTER_MODE, DIAL, json!({}))
            .await;
        settle(&mut app, &[(DIAL, &wanted)]).await;

        app.dial_down(ENCODER_MASTER_MODE, DIAL).await;
        let is_answer = |command: &Value| {
            matches!(
                command["event"].as_str(),
                Some("showOk") | Some("showAlert")
            )
        };
        let mut shown = Vec::new();
        match expected {
            Some(_) => shown.push(app.wait_for(is_answer).await),
            None => {
                game.wait_for_trigger_calls(1, PATIENCE).await;
            }
        }
        shown.extend(app.collect_quietly().await.into_iter().filter(is_answer));
        let shown: Vec<&str> = shown.iter().filter_map(|c| c["event"].as_str()).collect();

        match expected {
            Some(event) => assert_eq!(shown, vec![event], "{named}"),
            None => assert!(shown.is_empty(), "{named} must be silent, got {shown:?}"),
        }
        assert_eq!(
            game.counters().trigger_calls,
            vec![dials::CYCLE_ACTION.to_owned()],
            "{named}: the press reached the game exactly once"
        );

        app.shutdown().await;
        game.shutdown().await;
    }
}

#[tokio::test]
async fn a_tap_fires_the_same_action_a_push_does() {
    let game = game_holding(cockpit(0.5), TriggerGameActionStatus::Ok).await;
    let mut app = FakeApp::start().await;
    app.send_global_settings(&game.addr().to_string(), "debug")
        .await;
    app.encoder_will_appear(ENCODER_MASTER_MODE, DIAL, json!({}))
        .await;
    let frame = cockpit(0.5);
    let wanted = master_picture(Some(&frame));
    settle(&mut app, &[(DIAL, &wanted)]).await;

    app.touch_tap(ENCODER_MASTER_MODE, DIAL, false).await;
    let feedback = app.wait_for(|command| command["event"] == "showOk").await;
    assert_eq!(feedback["context"], DIAL);
    assert_eq!(
        game.counters().trigger_calls,
        vec![dials::CYCLE_ACTION.to_owned()],
        "a tap on the strip is a press on the dial"
    );

    app.shutdown().await;
    game.shutdown().await;
}

#[tokio::test]
async fn the_master_mode_dial_turns_to_nav_or_scm_and_a_push_cycles() {
    let game = game_holding(cockpit(0.5), TriggerGameActionStatus::Ok).await;
    let mut app = FakeApp::start().await;
    app.send_global_settings(&game.addr().to_string(), "debug")
        .await;
    app.encoder_will_appear(ENCODER_MASTER_MODE, DIAL, json!({}))
        .await;
    app.wait_for(|command| {
        log_line(command).is_some_and(|line| line.contains("connected to the game"))
    })
    .await;

    for (gesture, action) in [
        (1, dials::NAV_ACTION),
        (-3, dials::SCM_ACTION),
        (0, dials::CYCLE_ACTION),
    ] {
        if gesture == 0 {
            app.dial_down(ENCODER_MASTER_MODE, DIAL).await;
        } else {
            app.dial_rotate(ENCODER_MASTER_MODE, DIAL, gesture).await;
        }
        let deadline = tokio::time::Instant::now() + PATIENCE;
        while game.counters().trigger_calls.last().map(String::as_str) != Some(action) {
            assert!(
                tokio::time::Instant::now() < deadline,
                "{action} never reached the game: {:?}",
                game.counters().trigger_calls
            );
            app.collect_for(Duration::from_millis(50)).await;
        }
    }
    assert_eq!(
        game.counters().trigger_calls,
        [dials::NAV_ACTION, dials::SCM_ACTION, dials::CYCLE_ACTION],
        "one action per gesture, however many detents a turn has"
    );

    app.shutdown().await;
    game.shutdown().await;
}

#[tokio::test]
async fn an_instruments_dial_set_to_act_fires_its_turn_actions() {
    let game = game_holding(cockpit(0.5), TriggerGameActionStatus::Ok).await;
    let mut app = FakeApp::start().await;
    app.send_global_settings(&game.addr().to_string(), "debug")
        .await;
    let settings = json!({
        "turn_kind": "game",
        "turn_right_action": GEAR_ACTION,
        "turn_left_action": SHIELDS_ACTION,
    });
    app.encoder_will_appear(ENCODER_INSTRUMENTS, DIAL, settings)
        .await;
    app.wait_for(|command| {
        log_line(command).is_some_and(|line| line.contains("connected to the game"))
    })
    .await;

    // The detents of one quick spin fire one game action: the dispatcher coalesces repeats.
    app.dial_rotate(ENCODER_INSTRUMENTS, DIAL, 2).await;
    app.dial_rotate(ENCODER_INSTRUMENTS, DIAL, -1).await;
    let wanted = [GEAR_ACTION, SHIELDS_ACTION];
    let deadline = tokio::time::Instant::now() + PATIENCE;
    while game.counters().trigger_calls.len() < wanted.len() {
        assert!(
            tokio::time::Instant::now() < deadline,
            "the turns never all fired"
        );
        app.collect_for(Duration::from_millis(50)).await;
    }
    app.collect_for(Duration::from_millis(300)).await;
    assert_eq!(game.counters().trigger_calls, wanted);

    app.shutdown().await;
    game.shutdown().await;
}

#[tokio::test]
async fn an_unchanging_frame_never_repaints_a_dial() {
    let game = game_holding(cockpit(0.5), TriggerGameActionStatus::Ok).await;
    let mut app = FakeApp::start().await;
    app.send_global_settings(&game.addr().to_string(), "info")
        .await;
    let fuel = json!({ "show_fuel": true, "show_heading": false, "show_altitude": false });
    app.encoder_will_appear(ENCODER_INSTRUMENTS, OTHER, fuel.clone())
        .await;
    app.encoder_will_appear(ENCODER_MASTER_MODE, DIAL, json!({}))
        .await;

    let frame = cockpit(0.5);
    let gauge = instruments_picture(&fuel, Some(&frame));
    let switch = master_picture(Some(&frame));
    settle(&mut app, &[(OTHER, &gauge), (DIAL, &switch)]).await;

    let after = app.collect_for(SETTLED).await;
    let repainted: Vec<&Value> = feedbacks(&after, OTHER)
        .into_iter()
        .chain(feedbacks(&after, DIAL))
        .collect();
    assert!(repainted.is_empty(), "an unchanged dial repainted");

    app.shutdown().await;
    game.shutdown().await;
}

#[tokio::test]
async fn closing_the_game_clears_every_dial_once() {
    let game = game_holding(cockpit(0.5), TriggerGameActionStatus::Ok).await;
    let mut app = FakeApp::start().await;
    app.send_global_settings(&game.addr().to_string(), "info")
        .await;
    let fuel = json!({ "show_fuel": true, "show_heading": false, "show_altitude": false });
    app.encoder_will_appear(ENCODER_INSTRUMENTS, OTHER, fuel.clone())
        .await;
    app.encoder_will_appear(ENCODER_MASTER_MODE, DIAL, json!({}))
        .await;

    let frame = cockpit(0.5);
    let live_gauge = instruments_picture(&fuel, Some(&frame));
    let live_switch = master_picture(Some(&frame));
    settle(&mut app, &[(OTHER, &live_gauge), (DIAL, &live_switch)]).await;

    app.send_global_settings("127.0.0.1:1", "info").await;
    let gone_gauge = instruments_picture(&fuel, None);
    let gone_switch = master_picture(None);
    let closing = settle(&mut app, &[(OTHER, &gone_gauge), (DIAL, &gone_switch)]).await;
    assert_eq!(feedbacks(&closing, OTHER).len(), 1);
    assert_eq!(feedbacks(&closing, DIAL).len(), 1);

    let after = app.collect_for(SETTLED).await;
    let repainted: Vec<&Value> = feedbacks(&after, OTHER)
        .into_iter()
        .chain(feedbacks(&after, DIAL))
        .collect();
    assert!(
        repainted.is_empty(),
        "a disconnected dial must go quiet, not repaint per tick"
    );

    app.shutdown().await;
    game.shutdown().await;
}
