mod common;

use std::collections::BTreeSet;
use std::time::Duration;

use common::{FakeApp, STATUS, TRIGGER};
use sc_streamdeck::actions::known;
use sc_telemetry_mock::MockServer;
use serde_json::{json, Value};

const KEY: &str = "CONTEXT000000000000000000000001";

const PI: &str = KEY;

const LIVE: [(&str, &str); 3] = [
    ("v_lights", "lights_controller"),
    ("v_eject", "seat_general"),
    ("v_toggle_quantum_mode", "spaceship_quantum"),
];

async fn game() -> MockServer {
    MockServer::builder().actions(LIVE).hang().start().await
}

fn is_pi_message(command: &Value) -> bool {
    command["event"] == "sendToPropertyInspector"
}

async fn property_inspector_did_appear(app: &mut FakeApp, action: &str, context: &str) {
    app.send(json!({
        "event": "propertyInspectorDidAppear",
        "action": action,
        "context": context,
        "device": common::DEVICE,
    }))
    .await;
}

fn names(payload: &Value) -> Vec<String> {
    payload["actions"]
        .as_array()
        .expect("a live push carries an array")
        .iter()
        .map(|action| action["name"].as_str().expect("a name").to_owned())
        .collect()
}

async fn connected(game: &MockServer) -> FakeApp {
    let mut app = FakeApp::start().await;
    app.send_global_settings(&game.addr().to_string(), "debug")
        .await;
    app.will_appear(TRIGGER, KEY, json!({ "action_name": "v_lights" }))
        .await;
    game.wait_for_list_actions_calls(1, Duration::from_secs(5))
        .await;
    app
}

#[tokio::test]
async fn an_inspector_that_opens_while_connected_is_given_the_live_list() {
    let game = game().await;
    let mut app = connected(&game).await;

    property_inspector_did_appear(&mut app, TRIGGER, PI).await;
    let push = app.wait_for(is_pi_message).await;

    assert_eq!(push["action"], TRIGGER, "addressed to the action type");
    assert_eq!(push["context"], PI, "addressed to the inspector instance");
    assert_eq!(push["payload"]["source"], "live");
    assert_eq!(
        names(&push["payload"]),
        vec![
            "v_lights".to_owned(),
            "v_eject".to_owned(),
            "v_toggle_quantum_mode".to_owned(),
        ],
        "the list is the game's, in the game's order"
    );
    assert_eq!(
        push["payload"]["actions"][2]["category"], "spaceship_quantum",
        "the category comes across so the picker can group by it"
    );

    assert_eq!(
        game.counters().list_actions_calls.len(),
        1,
        "opening an inspector must not cost another ListTriggerableActions"
    );

    app.shutdown().await;
}

#[tokio::test]
async fn an_inspector_that_opens_with_the_game_closed_is_told_there_is_no_list() {
    let mut app = FakeApp::start().await;
    app.send_global_settings("127.0.0.1:1", "debug").await;
    app.will_appear(TRIGGER, KEY, json!({ "action_name": "v_lights" }))
        .await;

    property_inspector_did_appear(&mut app, TRIGGER, PI).await;
    let push = app.wait_for(is_pi_message).await;

    assert_eq!(push["payload"]["source"], "none");
    assert_eq!(
        push["payload"]["actions"],
        Value::Null,
        "null, not [] — an empty array is a game that answered with nothing"
    );
    assert_eq!(
        push["payload"]["drift"],
        Value::Null,
        "there is nothing to diff against"
    );

    app.shutdown().await;
}

#[tokio::test]
async fn the_live_list_supersedes_the_fallback_when_the_game_comes_up() {
    let mut app = FakeApp::start().await;
    app.send_global_settings("127.0.0.1:1", "debug").await;
    app.will_appear(TRIGGER, KEY, json!({ "action_name": "v_lights" }))
        .await;
    property_inspector_did_appear(&mut app, TRIGGER, PI).await;

    let offline = app.wait_for(is_pi_message).await;
    assert_eq!(offline["payload"]["source"], "none");

    let game = game().await;
    app.send_global_settings(&game.addr().to_string(), "debug")
        .await;

    let live = app
        .wait_for(|command| is_pi_message(command) && command["payload"]["source"] == "live")
        .await;
    assert_eq!(live["context"], PI, "pushed to the inspector already open");
    assert!(names(&live["payload"]).contains(&"v_toggle_quantum_mode".to_owned()));

    app.shutdown().await;
}

#[tokio::test]
async fn drift_is_reported_in_both_directions() {
    let game = game().await;
    let mut app = connected(&game).await;

    property_inspector_did_appear(&mut app, TRIGGER, PI).await;
    let push = app.wait_for(is_pi_message).await;
    let drift = &push["payload"]["drift"];

    assert_eq!(
        drift["unknown_to_plugin"],
        json!(["v_toggle_quantum_mode"]),
        "the game has one action the seed list does not name"
    );

    let expected: BTreeSet<&str> = known()
        .iter()
        .map(|action| action.name)
        .filter(|name| *name != "v_lights" && *name != "v_eject")
        .collect();
    let reported: BTreeSet<&str> = drift["missing_from_game"]
        .as_array()
        .expect("an array")
        .iter()
        .map(|name| name.as_str().expect("a name"))
        .collect();
    assert_eq!(reported, expected);
    assert!(
        !reported.contains("v_lights"),
        "an action on both sides is not drift"
    );

    app.shutdown().await;
}

#[tokio::test]
async fn drift_is_logged_once_per_connect_and_not_per_frame() {
    let game = game().await;
    let mut app = FakeApp::start().await;
    app.send_global_settings(&game.addr().to_string(), "debug")
        .await;
    app.will_appear(TRIGGER, KEY, json!({ "action_name": "v_lights" }))
        .await;
    app.will_appear(STATUS, "status-key", json!({})).await;

    game.wait_for_list_actions_calls(1, Duration::from_secs(5))
        .await;

    let mut lines: Vec<String> = Vec::new();
    for _ in 0..6 {
        for command in app.collect_quietly().await {
            if let Some(line) = common::log_line(&command) {
                lines.push(line.to_owned());
            }
        }
    }

    let missing: Vec<&String> = lines
        .iter()
        .filter(|line| line.contains("not in the game's allowlist"))
        .collect();
    assert_eq!(missing.len(), 1, "expected exactly one, got {missing:?}");
    assert!(
        missing[0].starts_with("WARN "),
        "the direction that breaks keys is a warning: {}",
        missing[0]
    );

    let unknown: Vec<&String> = lines
        .iter()
        .filter(|line| line.contains("no label or artwork for"))
        .collect();
    assert_eq!(unknown.len(), 1, "expected exactly one, got {unknown:?}");
    assert!(
        unknown[0].starts_with("INFO "),
        "the informational direction must not be dressed up as a fault: {}",
        unknown[0]
    );

    app.shutdown().await;
}

#[tokio::test]
async fn a_matching_allowlist_reports_no_drift_at_all() {
    let every: Vec<(&str, &str)> = known()
        .iter()
        .map(|action| (action.name, action.category))
        .collect();
    let game = MockServer::builder().actions(every).hang().start().await;
    let mut app = connected(&game).await;

    property_inspector_did_appear(&mut app, TRIGGER, PI).await;
    let push = app.wait_for(is_pi_message).await;

    assert_eq!(push["payload"]["drift"]["unknown_to_plugin"], json!([]));
    assert_eq!(push["payload"]["drift"]["missing_from_game"], json!([]));

    app.shutdown().await;
}

#[tokio::test]
async fn a_key_that_disappears_takes_its_inspector_with_it() {
    let game = game().await;
    let mut app = FakeApp::start().await;
    app.send_global_settings("127.0.0.1:1", "debug").await;
    app.will_appear(TRIGGER, KEY, json!({ "action_name": "v_lights" }))
        .await;
    property_inspector_did_appear(&mut app, TRIGGER, PI).await;
    app.wait_for(is_pi_message).await;

    app.will_disappear(TRIGGER, KEY).await;
    app.collect_quietly().await;

    app.send_global_settings(&game.addr().to_string(), "debug")
        .await;
    let mut pushes = Vec::new();
    for _ in 0..3 {
        pushes.extend(
            app.collect_quietly()
                .await
                .into_iter()
                .filter(is_pi_message),
        );
    }
    assert!(pushes.is_empty(), "pushed at a departed key: {pushes:?}");

    app.shutdown().await;
}

#[tokio::test]
async fn a_closed_inspector_is_not_pushed_to() {
    let game = game().await;
    let mut app = FakeApp::start().await;
    app.send_global_settings("127.0.0.1:1", "debug").await;
    app.will_appear(TRIGGER, KEY, json!({ "action_name": "v_lights" }))
        .await;

    property_inspector_did_appear(&mut app, TRIGGER, PI).await;
    app.wait_for(is_pi_message).await;
    app.send(json!({
        "event": "propertyInspectorDidDisappear",
        "action": TRIGGER,
        "context": PI,
        "device": common::DEVICE,
    }))
    .await;
    app.collect_quietly().await;

    app.send_global_settings(&game.addr().to_string(), "debug")
        .await;
    game.wait_for_list_actions_calls(1, Duration::from_secs(5))
        .await;

    let mut pushes = Vec::new();
    for _ in 0..3 {
        pushes.extend(
            app.collect_quietly()
                .await
                .into_iter()
                .filter(is_pi_message),
        );
    }
    assert!(
        pushes.is_empty(),
        "pushed to a closed inspector: {pushes:?}"
    );

    app.shutdown().await;
}
