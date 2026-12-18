mod common;

use std::time::Duration;

use common::{
    is_switch_to_profile, log_line, profile_of, FakeApp, DEVICE_A, DEVICE_B, DEVICE_TYPE_PLUS,
    DEVICE_TYPE_UNKNOWN, STATUS, TRIGGER,
};
use sc_streamdeck::profiles::{manifest_name, page_target};
use sc_telemetry_mock::MockServer;
use sc_telemetry_proto::v1::{
    ActorCrewRole, ActorFrame, ActorLocomotionState, ActorOperatorMode, ActorState,
    TelemetryStreamResponse,
};
use sd_protocol::DeviceType;
use serde_json::{json, Value};

const KEY: &str = "CONTEXT000000000000000000000001";

const SETTLE: Duration = Duration::from_millis(3000);

fn actor(
    locomotion: ActorLocomotionState,
    crew_role: ActorCrewRole,
    operator: Option<ActorOperatorMode>,
) -> TelemetryStreamResponse {
    TelemetryStreamResponse {
        actor: Some(ActorFrame {
            state: Some(ActorState {
                locomotion: locomotion as i32,
                crew_role: crew_role as i32,
                operator_mode: operator.map(|mode| mode as i32),
                ..ActorState::default()
            }),
            ..ActorFrame::default()
        }),
        ..TelemetryStreamResponse::default()
    }
}

fn piloting() -> TelemetryStreamResponse {
    actor(ActorLocomotionState::Seated, ActorCrewRole::Pilot, None)
}

fn mining() -> TelemetryStreamResponse {
    actor(
        ActorLocomotionState::Seated,
        ActorCrewRole::Pilot,
        Some(ActorOperatorMode::Mining),
    )
}

fn on_foot() -> TelemetryStreamResponse {
    actor(
        ActorLocomotionState::OnFoot,
        ActorCrewRole::Unspecified,
        None,
    )
}

async fn game_holding(frames: Vec<TelemetryStreamResponse>) -> MockServer {
    MockServer::builder()
        .actions([("v_lights", "lights_controller")])
        .frames(frames)
        .interval(Duration::from_millis(20))
        .freeze()
        .start()
        .await
}

fn settings(addr: &str, auto_profile_switch: bool) -> Value {
    let (host, port) = addr.rsplit_once(':').expect("host:port");
    json!({
        "host": host,
        "port": port.parse::<u16>().expect("a port number"),
        "log_level": "debug",
        "auto_profile_switch": auto_profile_switch,
    })
}

fn switches(commands: &[Value]) -> Vec<(&str, String, Option<u64>)> {
    commands
        .iter()
        .filter(|command| command["event"] == "switchToProfile")
        .map(|command| {
            (
                command["device"].as_str().expect("a device"),
                profile_of(command).to_owned(),
                command["payload"]["page"].as_u64(),
            )
        })
        .collect()
}

fn plus_on(page: &str) -> (&'static str, String, Option<u64>) {
    let (profile, index) =
        page_target(DeviceType(DEVICE_TYPE_PLUS), page).expect("the Stream Deck + has this page");
    (DEVICE_A, manifest_name(profile), Some(u64::from(index)))
}

#[tokio::test]
async fn a_fresh_install_never_switches_a_profile() {
    let game = game_holding(vec![piloting()]).await;
    let mut app = FakeApp::start_with_devices(&[(DEVICE_A, DEVICE_TYPE_PLUS)]).await;
    app.send_global_settings_json(settings(&game.addr().to_string(), false))
        .await;
    app.will_appear(STATUS, KEY, json!({})).await;

    let seen = app.collect_for(SETTLE).await;
    assert!(
        switches(&seen).is_empty(),
        "a default install switched a profile: {:?}",
        switches(&seen)
    );

    app.shutdown().await;
}

#[tokio::test]
async fn an_opted_in_session_switches_the_deck_once_and_leaves_the_rest_alone() {
    let game = game_holding(vec![piloting()]).await;
    let mut app = FakeApp::start_with_devices(&[
        (DEVICE_A, DEVICE_TYPE_PLUS),
        (DEVICE_B, DEVICE_TYPE_UNKNOWN),
    ])
    .await;
    app.send_global_settings_json(settings(&game.addr().to_string(), true))
        .await;
    app.will_appear(STATUS, KEY, json!({})).await;

    let seen = app.collect_for(SETTLE).await;

    assert_eq!(
        switches(&seen),
        vec![plus_on("Flight")],
        "exactly one switch, to the one deck we ship profiles for"
    );

    let warnings: Vec<&str> = seen
        .iter()
        .filter_map(log_line)
        .filter(|line| line.contains("ships no profiles for"))
        .collect();
    assert_eq!(
        warnings.len(),
        1,
        "one warning, never an error dialog: {warnings:?}"
    );

    app.shutdown().await;
}

#[tokio::test]
async fn a_steady_context_is_not_re_sent_on_every_tick() {
    let game = game_holding(vec![on_foot()]).await;
    let mut app = FakeApp::start_with_devices(&[(DEVICE_A, DEVICE_TYPE_PLUS)]).await;
    app.send_global_settings_json(settings(&game.addr().to_string(), true))
        .await;
    app.will_appear(STATUS, KEY, json!({})).await;

    let mut seen = app.collect_for(SETTLE).await;
    seen.extend(app.collect_for(Duration::from_millis(1500)).await);

    assert_eq!(switches(&seen), vec![plus_on("On Foot")]);

    app.shutdown().await;
}

#[tokio::test]
async fn a_deck_attached_by_event_switches_and_a_detached_one_does_not() {
    let game = game_holding(vec![piloting()]).await;
    let mut app = FakeApp::start().await;
    app.send_global_settings_json(settings(&game.addr().to_string(), true))
        .await;

    app.device_did_connect(DEVICE_A, DEVICE_TYPE_PLUS).await;
    app.device_did_connect(DEVICE_B, DEVICE_TYPE_PLUS).await;
    app.device_did_disconnect(DEVICE_B).await;
    app.will_appear(STATUS, KEY, json!({})).await;

    let seen = app.collect_for(SETTLE).await;
    assert_eq!(switches(&seen), vec![plus_on("Flight")]);
    assert!(
        !seen
            .iter()
            .any(|command| is_switch_to_profile(command, DEVICE_B)),
        "a detached deck was sent a switch"
    );

    app.shutdown().await;
}

#[tokio::test]
async fn walking_to_a_pilot_seat_switches_twice_in_order() {
    let held = 70;
    let mut frames: Vec<TelemetryStreamResponse> =
        std::iter::repeat_with(on_foot).take(held).collect();
    frames.push(piloting());

    let game = game_holding(frames).await;
    let mut app = FakeApp::start_with_devices(&[(DEVICE_A, DEVICE_TYPE_PLUS)]).await;
    app.send_global_settings_json(settings(&game.addr().to_string(), true))
        .await;
    app.will_appear(STATUS, KEY, json!({})).await;

    let seen = app.collect_for(Duration::from_millis(4000)).await;
    assert_eq!(switches(&seen), vec![plus_on("On Foot"), plus_on("Flight")]);

    app.shutdown().await;
}

#[tokio::test]
async fn a_mining_seat_opens_the_mining_page() {
    let game = game_holding(vec![mining()]).await;
    let mut app = FakeApp::start_with_devices(&[(DEVICE_A, DEVICE_TYPE_PLUS)]).await;
    app.send_global_settings_json(settings(&game.addr().to_string(), true))
        .await;
    app.will_appear(STATUS, KEY, json!({})).await;

    let seen = app.collect_for(SETTLE).await;
    assert_eq!(switches(&seen), vec![plus_on("Mining")]);

    app.shutdown().await;
}

#[tokio::test]
async fn demo_data_never_moves_a_deck() {
    let game = game_holding(vec![on_foot()]).await;
    let mut app = FakeApp::start_with_devices(&[(DEVICE_A, DEVICE_TYPE_PLUS)]).await;
    let mut global = settings(&game.addr().to_string(), true);
    global["demo_mode"] = json!("deaths");
    app.send_global_settings_json(global).await;
    app.will_appear(STATUS, KEY, json!({})).await;

    let seen = app.collect_for(SETTLE).await;
    assert_eq!(
        switches(&seen),
        vec![plus_on("On Foot")],
        "the demo pilots a ship; the game has the player on foot"
    );

    app.shutdown().await;
}

#[tokio::test]
async fn a_page_the_deck_lacks_is_logged_once_and_moves_nothing() {
    let game = game_holding(vec![piloting()]).await;
    let mut app = FakeApp::start_with_devices(&[(DEVICE_A, DEVICE_TYPE_PLUS)]).await;
    let mut global = settings(&game.addr().to_string(), true);
    global["profile_flight_page"] = json!("Ship");
    app.send_global_settings_json(global).await;
    app.will_appear(STATUS, KEY, json!({})).await;

    let seen = app.collect_for(SETTLE).await;
    assert!(switches(&seen).is_empty(), "{:?}", switches(&seen));
    let warnings = seen
        .iter()
        .filter_map(log_line)
        .filter(|line| line.contains("no page called `Ship`"))
        .count();
    assert_eq!(warnings, 1);

    app.shutdown().await;
}

#[tokio::test]
async fn an_opted_out_deck_is_never_switched() {
    let game = game_holding(vec![piloting()]).await;
    let mut app =
        FakeApp::start_with_devices(&[(DEVICE_A, DEVICE_TYPE_PLUS), (DEVICE_B, DEVICE_TYPE_PLUS)])
            .await;
    let mut global = settings(&game.addr().to_string(), true);
    global["profile_decks_off"] = json!([DEVICE_B]);
    app.send_global_settings_json(global).await;
    app.will_appear(STATUS, KEY, json!({})).await;

    let seen = app.collect_for(SETTLE).await;
    assert_eq!(switches(&seen), vec![plus_on("Flight")]);

    app.shutdown().await;
}

#[tokio::test]
async fn a_deck_attaching_does_not_dial_the_game() {
    let game = game_holding(vec![on_foot()]).await;
    let mut app = FakeApp::start().await;
    app.send_global_settings_json(settings(&game.addr().to_string(), true))
        .await;

    app.device_did_connect(DEVICE_A, DEVICE_TYPE_PLUS).await;
    app.collect_quietly().await;
    assert!(
        game.counters().list_actions_calls.is_empty(),
        "attaching a deck dialled the game"
    );

    app.will_appear(TRIGGER, KEY, json!({ "action_name": "v_lights" }))
        .await;
    game.wait_for_list_actions_calls(1, Duration::from_secs(5))
        .await;

    app.shutdown().await;
}

#[tokio::test]
async fn an_unreachable_game_answers_with_the_setup_hint() {
    let mut app = FakeApp::start().await;
    app.send_global_settings_json(settings("127.0.0.1:1", false))
        .await;
    app.will_appear(STATUS, KEY, json!({})).await;

    app.wait_for(|command| {
        log_line(command).is_some_and(|line| line.contains("server.game.telemetry.enabled = 1"))
    })
    .await;

    let seen = app.collect_for(Duration::from_millis(1500)).await;
    let hints = seen
        .iter()
        .filter_map(log_line)
        .filter(|line| line.contains("server.game.telemetry.enabled = 1"))
        .count();
    assert_eq!(hints, 0, "the setup hint repeated");

    app.shutdown().await;
}

#[tokio::test]
async fn a_page_the_deck_reports_is_not_switched_to_again() {
    let game = game_holding(vec![piloting()]).await;
    let mut app = FakeApp::start_with_devices(&[(DEVICE_A, DEVICE_TYPE_PLUS)]).await;
    app.send_global_settings_json(settings(&game.addr().to_string(), true))
        .await;
    let (profile, flight) = page_target(DeviceType(DEVICE_TYPE_PLUS), "Flight")
        .expect("the Stream Deck + is switchable");
    app.will_appear(
        STATUS,
        KEY,
        json!({ "sd_profile": profile, "sd_page": flight }),
    )
    .await;

    let seen = app.collect_for(SETTLE).await;
    assert!(
        switches(&seen).is_empty(),
        "the deck said it shows the flight page already: {:?}",
        switches(&seen)
    );

    app.shutdown().await;
}
