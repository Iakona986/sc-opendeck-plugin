mod common;

use std::time::Duration;

use common::{FakeApp, TRIGGER};
use sc_telemetry_mock::MockServer;
use sc_telemetry_proto::v1::TriggerGameActionStatus;
use serde_json::json;

const KEY: &str = "CONTEXT000000000000000000000001";

async fn game() -> MockServer {
    MockServer::builder()
        .actions([
            ("v_eject", "seat_general"),
            ("v_invoke_ping", "spaceship_radar"),
        ])
        .trigger_status(TriggerGameActionStatus::Ok)
        .hang()
        .start()
        .await
}

async fn ready(game: &MockServer, settings: serde_json::Value) -> FakeApp {
    let mut app = FakeApp::start().await;
    app.send_global_settings(&game.addr().to_string(), "debug")
        .await;
    app.will_appear(TRIGGER, KEY, settings).await;
    game.wait_for_list_actions_calls(1, Duration::from_secs(5))
        .await;
    app
}

#[tokio::test]
async fn a_tap_on_a_destructive_action_never_reaches_the_game() {
    let game = game().await;
    let settings = json!({ "action_name": "v_eject" });
    let mut app = ready(&game, settings.clone()).await;

    app.key_down(TRIGGER, KEY, settings.clone()).await;
    app.collect_for(Duration::from_millis(300)).await;
    app.key_up(TRIGGER, KEY, settings).await;
    app.collect_for(Duration::from_millis(2000)).await;

    assert!(
        game.counters().trigger_calls.is_empty(),
        "a tap ejected: {:?}",
        game.counters().trigger_calls
    );
    app.shutdown().await;
}

#[tokio::test]
async fn holding_a_destructive_action_through_the_gate_fires_it_once() {
    let game = game().await;
    let settings = json!({ "action_name": "v_eject" });
    let mut app = ready(&game, settings.clone()).await;

    app.key_down(TRIGGER, KEY, settings.clone()).await;
    app.collect_for(Duration::from_millis(2000)).await;
    app.key_up(TRIGGER, KEY, settings).await;
    app.collect_for(Duration::from_millis(300)).await;

    assert_eq!(game.counters().trigger_calls, vec!["v_eject".to_owned()]);
    app.shutdown().await;
}

#[tokio::test]
async fn a_charged_press_holds_for_its_set_time() {
    let game = game().await;
    let settings =
        json!({ "action_name": "v_invoke_ping", "press_hold": "2000", "press_effect": "check" });
    let mut app = ready(&game, settings.clone()).await;

    app.key_down(TRIGGER, KEY, settings).await;
    app.wait_for(|command| command["event"] == "showOk").await;
    assert_eq!(game.counters().trigger_holds, vec![Some(2000)]);
    app.shutdown().await;
}

#[tokio::test]
async fn a_charge_while_held_is_sent_on_release_with_the_time_held() {
    let game = game().await;
    let settings =
        json!({ "action_name": "v_invoke_ping", "press_hold": "held", "press_effect": "check" });
    let mut app = ready(&game, settings.clone()).await;

    app.key_down(TRIGGER, KEY, settings.clone()).await;
    app.collect_for(Duration::from_millis(700)).await;
    assert!(
        game.counters().trigger_calls.is_empty(),
        "nothing until release"
    );
    app.key_up(TRIGGER, KEY, settings).await;
    app.wait_for(|command| command["event"] == "showOk").await;

    let holds = game.counters().trigger_holds;
    let held = holds[0].expect("a hold");
    assert!((600..=1500).contains(&held), "held for {held} ms");
    app.shutdown().await;
}

#[tokio::test]
async fn a_hold_setting_on_an_action_that_cannot_be_held_is_a_tap() {
    let game = game().await;
    let settings = json!({ "action_name": "v_lights", "press_hold": "2000" });
    let mut app = FakeApp::start().await;
    app.send_global_settings(&game.addr().to_string(), "debug")
        .await;
    app.will_appear(TRIGGER, KEY, settings.clone()).await;
    game.wait_for_list_actions_calls(1, Duration::from_secs(5))
        .await;

    app.key_down(TRIGGER, KEY, settings).await;
    app.collect_for(Duration::from_millis(500)).await;
    assert_eq!(game.counters().trigger_holds, vec![None]);
    app.shutdown().await;
}

#[tokio::test]
async fn a_gauge_given_a_holdable_action_holds_it_too() {
    let game = game().await;
    let settings = json!({
        "field_id": "alt",
        "press_kind": "game",
        "press_action": "v_invoke_ping",
        "press_hold": "3000",
        "press_effect": "check",
    });
    let mut app = FakeApp::start().await;
    app.send_global_settings(&game.addr().to_string(), "debug")
        .await;
    app.will_appear(sc_streamdeck::keys::GAUGE, KEY, settings.clone())
        .await;
    game.wait_for_list_actions_calls(1, Duration::from_secs(5))
        .await;

    app.key_down(sc_streamdeck::keys::GAUGE, KEY, settings)
        .await;
    app.wait_for(|command| command["event"] == "showOk").await;
    assert_eq!(game.counters().trigger_holds, vec![Some(3000)]);
    app.shutdown().await;
}

#[tokio::test]
async fn a_gauge_press_effect_is_drawn_over_the_gauge_instead_of_the_check_mark() {
    let game = game().await;
    let settings = json!({
        "field_id": "alt",
        "press_kind": "game",
        "press_action": "v_eject",
        "press_effect": "ripple",
    });
    let mut app = FakeApp::start().await;
    app.send_global_settings_json(json!({
        "host": "127.0.0.1",
        "port": game.addr().port(),
        "key_intro": "off",
    }))
    .await;
    app.will_appear(sc_streamdeck::keys::GAUGE, KEY, settings.clone())
        .await;
    game.wait_for_list_actions_calls(1, Duration::from_secs(5))
        .await;
    app.collect_for(Duration::from_millis(500)).await;

    app.key_down(sc_streamdeck::keys::GAUGE, KEY, settings)
        .await;
    let seen = app.collect_for(Duration::from_millis(1200)).await;
    let frames = seen
        .iter()
        .filter(|command| command["event"] == "setImage" && command["context"] == KEY)
        .count();
    assert!(
        frames >= 4,
        "the ripple plays over the gauge: {frames} frames"
    );
    assert!(
        !seen.iter().any(|command| command["event"] == "showOk"),
        "a drawn effect replaces the ✓"
    );
    app.shutdown().await;
}
