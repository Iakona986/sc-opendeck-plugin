mod common;

use std::collections::HashMap;
use std::time::Duration;

use common::{is_set_image, is_set_state, state_of, FakeApp, STATE_TOGGLE};
use sc_streamdeck::keys::state_toggle::{
    SLOT_DEPLOYING, SLOT_OFF, SLOT_ON, SLOT_RETRACTING, SLOT_UNKNOWN,
};
use sc_streamdeck::keys::KeyInstance;
use sc_streamdeck::outbound::Outbox;
use sc_streamdeck::tick::{RenderTick, TICK};
use sc_telemetry_mock::MockServer;
use sc_telemetry_proto::v1::{
    TelemetryStreamResponse, VehicleComponentDeploymentState, VehicleFlight, VehicleFlightState,
    VehicleFrame, VehicleState,
};
use serde_json::json;
use tokio::time::Instant;

const KEY: &str = "CONTEXT000000000000000000000001";

fn gear(state: VehicleComponentDeploymentState) -> TelemetryStreamResponse {
    TelemetryStreamResponse {
        vehicle: Some(VehicleFrame {
            state: Some(VehicleState {
                flight: Some(VehicleFlight {
                    state: Some(VehicleFlightState {
                        gear: Some(state as i32),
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

#[tokio::test(start_paused = true)]
async fn cycling_every_deployment_state_emits_once_per_transition() {
    use VehicleComponentDeploymentState as D;

    let mut tick = RenderTick::new();
    let outbox = Outbox::default();
    let keys: HashMap<String, KeyInstance> = [(
        KEY.to_owned(),
        KeyInstance::new(
            STATE_TOGGLE,
            "DEVICE0",
            json!({ "field_id": "gear", "transient_motion": "steady", "trace": false }),
        ),
    )]
    .into_iter()
    .collect();
    outbox.register(KEY);

    let script = [
        D::Unspecified,
        D::Retracted,
        D::Retracted,
        D::Deploying,
        D::Deploying,
        D::Deployed,
        D::Deployed,
        D::Retracting,
        D::Retracted,
    ];

    let start = Instant::now();
    let mut painted = Vec::new();

    tick.pass(None, true, &keys, &outbox, start);
    drain(&outbox, &mut painted);

    for (index, state) in script.into_iter().enumerate() {
        let at = start + TICK * u32::try_from(index + 1).expect("fits");
        tick.pass(Some(&gear(state)), true, &keys, &outbox, at);
        drain(&outbox, &mut painted);
    }

    assert_eq!(
        painted,
        vec![
            SLOT_UNKNOWN,
            SLOT_OFF,
            SLOT_DEPLOYING,
            SLOT_ON,
            SLOT_RETRACTING,
            SLOT_OFF,
        ],
        "one emit per transition and none on a repeat"
    );
    assert_eq!(outbox.depth(), 0);
}

fn drain(outbox: &Outbox, into: &mut Vec<u32>) {
    while let Some((context, update)) = outbox.take_next() {
        assert_eq!(context, KEY);
        let [sd_protocol::Outbound::SetState { payload, .. }] = update.commands.as_slice() else {
            panic!(
                "a state-toggle render is exactly one setState, got {:?}",
                update.commands
            );
        };
        into.push(payload.state);
        outbox.commit(&context, &update.digest);
    }
}

async fn game_showing(state: VehicleComponentDeploymentState) -> MockServer {
    MockServer::builder()
        .frames([gear(state)])
        .interval(Duration::from_millis(20))
        .freeze()
        .actions([("v_toggle_landing_system", "spaceship_movement")])
        .start()
        .await
}

#[tokio::test]
async fn the_key_mirrors_the_state_streamed_by_the_game() {
    let game = game_showing(VehicleComponentDeploymentState::Deployed).await;
    let mut app = FakeApp::start().await;
    app.send_global_settings(&game.addr().to_string(), "debug")
        .await;
    app.will_appear(STATE_TOGGLE, KEY, json!({ "field_id": "gear" }))
        .await;

    let painted = app
        .wait_for(|command| is_set_state(command, KEY) && state_of(command) == u64::from(SLOT_ON))
        .await;
    assert_eq!(state_of(&painted), u64::from(SLOT_ON));

    app.shutdown().await;
}

#[tokio::test]
async fn a_press_in_a_settled_state_fires_the_bound_action() {
    let game = game_showing(VehicleComponentDeploymentState::Deployed).await;
    let mut app = FakeApp::start().await;
    app.send_global_settings(&game.addr().to_string(), "debug")
        .await;
    app.will_appear(
        STATE_TOGGLE,
        KEY,
        json!({ "field_id": "gear", "press_effect": "check" }),
    )
    .await;
    app.wait_for(|command| is_set_state(command, KEY) && state_of(command) == u64::from(SLOT_ON))
        .await;

    app.key_down(
        STATE_TOGGLE,
        KEY,
        json!({ "field_id": "gear", "press_effect": "check" }),
    )
    .await;

    let feedback = app.wait_for(|command| command["event"] == "showOk").await;
    assert_eq!(feedback["context"], KEY);
    assert_eq!(
        game.counters().trigger_calls,
        vec!["v_toggle_landing_system".to_owned()],
        "the press fires the action bound to `gear` in fields.toml, through the trigger path"
    );

    app.shutdown().await;
}

#[tokio::test]
async fn a_press_mid_travel_reaches_the_game_not_at_all() {
    let game = game_showing(VehicleComponentDeploymentState::Deploying).await;
    let mut app = FakeApp::start().await;
    app.send_global_settings(&game.addr().to_string(), "debug")
        .await;
    app.will_appear(
        STATE_TOGGLE,
        KEY,
        json!({ "field_id": "gear", "transient_motion": "steady", "trace": false }),
    )
    .await;
    app.wait_for(|command| {
        is_set_state(command, KEY) && state_of(command) == u64::from(SLOT_DEPLOYING)
    })
    .await;

    app.key_down(
        STATE_TOGGLE,
        KEY,
        json!({ "field_id": "gear", "transient_motion": "steady", "trace": false }),
    )
    .await;

    let quiet = app.collect_quietly().await;
    let feedback: Vec<&str> = quiet
        .iter()
        .filter_map(|command| command["event"].as_str())
        .filter(|event| *event == "showOk" || *event == "showAlert")
        .collect();
    assert!(
        feedback.is_empty(),
        "a swallowed press is silent: {quiet:?}"
    );
    assert!(
        game.counters().trigger_calls.is_empty(),
        "the game must never see a press made while the gear is still moving: {:?}",
        game.counters().trigger_calls
    );

    app.shutdown().await;
}

#[tokio::test]
async fn a_press_with_no_data_is_swallowed_rather_than_treated_as_off() {
    let mut app = FakeApp::start().await;
    app.send_global_settings("127.0.0.1:1", "debug").await;
    app.will_appear(STATE_TOGGLE, KEY, json!({ "field_id": "gear" }))
        .await;
    app.wait_for(|command| is_set_image(command, KEY)).await;

    app.key_down(STATE_TOGGLE, KEY, json!({ "field_id": "gear" }))
        .await;

    let quiet = app.collect_quietly().await;
    let feedback: Vec<&str> = quiet
        .iter()
        .filter_map(|command| command["event"].as_str())
        .filter(|event| *event == "showOk" || *event == "showAlert")
        .collect();
    assert!(
        feedback.is_empty(),
        "a swallowed press is silent: {quiet:?}"
    );

    app.shutdown().await;
}

#[tokio::test]
async fn a_key_with_no_field_chosen_says_so_when_pressed() {
    let mut app = FakeApp::start().await;
    app.send_global_settings("127.0.0.1:1", "debug").await;
    app.will_appear(STATE_TOGGLE, KEY, json!({})).await;

    app.key_down(STATE_TOGGLE, KEY, json!({})).await;

    let feedback = app
        .wait_for(|command| command["event"] == "showAlert" || command["event"] == "showOk")
        .await;
    assert_eq!(feedback["event"], "showAlert");
    assert_eq!(feedback["context"], KEY);

    app.shutdown().await;
}
