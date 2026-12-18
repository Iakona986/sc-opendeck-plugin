mod common;

use std::collections::HashMap;
use std::time::Duration;

use common::{
    offline_image, offline_toggle_image, FakeApp, ANNUNCIATOR, GAUGE, PATIENCE, STATE_TOGGLE,
    TRIGGER,
};
use sc_field_catalog::NO_DATA;
use sc_streamdeck::keys::state_toggle::SLOT_ON;
use sc_streamdeck::keys::KeyInstance;
use sc_streamdeck::outbound::Outbox;
use sc_streamdeck::tick::{RenderTick, TICK};
use sc_telemetry_mock::MockServer;
use sc_telemetry_proto::v1::{
    vehicle_annunciator::AnnunciatorState, ActorFrame, ActorVitals, TelemetryStreamResponse,
    VehicleAnnunciator, VehicleComponentDeploymentState, VehicleFlight, VehicleFlightState,
    VehicleFrame, VehicleState,
};
use serde_json::{json, Value};
use tokio::time::Instant;

const GAUGE_KEY: &str = "gauge-key";
const TOGGLE_KEY: &str = "toggle-key";
const ANN_KEY: &str = "annunciator-key";
const TRIGGER_KEY: &str = "trigger-key";

const LIVE_LAMP: &str = "imgs/ann/pwr_warning_steady.png";

const OFFLINE_LAMP: &str = "imgs/ann/pwr_off_stale.png";

const STALE_LAMP: &str = "imgs/ann/pwr_warning_stale.png";

fn cockpit(heart_rate: f32) -> TelemetryStreamResponse {
    TelemetryStreamResponse {
        actor: Some(ActorFrame {
            vitals: Some(ActorVitals {
                heart_rate,
                ..ActorVitals::default()
            }),
            ..ActorFrame::default()
        }),
        vehicle: Some(VehicleFrame {
            state: Some(VehicleState {
                flight: Some(VehicleFlight {
                    state: Some(VehicleFlightState {
                        gear: Some(VehicleComponentDeploymentState::Deployed as i32),
                        ..VehicleFlightState::default()
                    }),
                    ..VehicleFlight::default()
                }),
                annunciators: Some(VehicleAnnunciator {
                    pwr: AnnunciatorState::MajorOn as i32,
                    ..VehicleAnnunciator::default()
                }),
                ..VehicleState::default()
            }),
        }),
        ..TelemetryStreamResponse::default()
    }
}

fn cockpit_frames(count: u8) -> Vec<TelemetryStreamResponse> {
    (0..count)
        .map(|step| cockpit(60.0 + f32::from(step)))
        .collect()
}

fn settled_cockpit() -> TelemetryStreamResponse {
    cockpit(63.0)
}

fn cockpit_stream() -> Vec<TelemetryStreamResponse> {
    let mut frames = cockpit_frames(4);
    frames.extend(std::iter::repeat_n(settled_cockpit(), 96));
    frames
}

fn cockpit_keys() -> HashMap<String, KeyInstance> {
    [
        (
            GAUGE_KEY,
            KeyInstance::new(GAUGE, "DEVICE0", json!({ "field_id": "heart_rate" })),
        ),
        (
            TOGGLE_KEY,
            KeyInstance::new(STATE_TOGGLE, "DEVICE0", json!({ "field_id": "gear" })),
        ),
        (
            ANN_KEY,
            KeyInstance::new(ANNUNCIATOR, "DEVICE0", json!({ "field_id": "ann_pwr" })),
        ),
        (
            TRIGGER_KEY,
            KeyInstance::new(TRIGGER, "DEVICE0", json!({ "action_name": "v_lights" })),
        ),
    ]
    .into_iter()
    .map(|(context, key)| (context.to_owned(), key))
    .collect()
}

fn drain(outbox: &Outbox) -> Vec<(String, String)> {
    let mut seen = Vec::new();
    while let Some((context, update)) = outbox.take_next() {
        outbox.commit(&context, &update.digest);
        seen.push((context, update.digest));
    }
    seen.sort();
    seen
}

fn pairs(shown: &[(&str, &str)]) -> Vec<(String, String)> {
    let mut owned: Vec<(String, String)> = shown
        .iter()
        .map(|(context, digest)| ((*context).to_owned(), (*digest).to_owned()))
        .collect();
    owned.sort();
    owned
}

#[tokio::test(start_paused = true)]
async fn losing_the_session_repaints_every_data_bearing_key_exactly_once() {
    let mut tick = RenderTick::new();
    let outbox = Outbox::default();
    let keys = cockpit_keys();
    for context in keys.keys() {
        outbox.register(context);
    }

    let start = Instant::now();
    let frame = cockpit(60.0);
    tick.pass(Some(&frame), true, &keys, &outbox, start);
    assert_eq!(
        drain(&outbox),
        pairs(&[
            (ANN_KEY, LIVE_LAMP),
            (GAUGE_KEY, "60"),
            (TOGGLE_KEY, "on"),
            (TRIGGER_KEY, "\u{1e}art:imgs/fallback/v_lights.png"),
        ]),
        "the live cockpit"
    );

    let outcome = tick.pass(Some(&frame), false, &keys, &outbox, start + TICK);
    assert_eq!(outcome.enqueued, 4, "one repaint per key");
    let offline = drain(&outbox);
    let digest = |context: &str| {
        offline
            .iter()
            .find(|(shown, _)| shown == context)
            .map(|(_, digest)| digest.as_str())
            .expect("repainted")
    };
    assert_eq!(digest(ANN_KEY), OFFLINE_LAMP, "the stale lamp");
    assert_eq!(
        digest(GAUGE_KEY),
        format!("{NO_DATA}\u{1f}~offline"),
        "no data, veiled"
    );
    assert!(
        digest(TOGGLE_KEY).starts_with("\u{1e}unknown\u{1f}")
            && digest(TOGGLE_KEY).ends_with("~offline"),
        "the unknown state, veiled: {offline:?}"
    );
    assert!(
        digest(TRIGGER_KEY).ends_with("~offline"),
        "the trigger is veiled: {offline:?}"
    );

    for pass in 2..200u64 {
        let at = start + TICK * u32::try_from(pass).expect("fits");
        let outcome = tick.pass(Some(&frame), false, &keys, &outbox, at);
        assert_eq!(outcome.enqueued, 0, "pass {pass} repainted while offline");
    }
    assert_eq!(outbox.depth(), 0);
}

#[tokio::test(start_paused = true)]
async fn a_disconnect_veils_a_trigger_key_once() {
    let mut tick = RenderTick::new();
    let outbox = Outbox::default();
    let keys: HashMap<String, KeyInstance> = [(
        TRIGGER_KEY.to_owned(),
        KeyInstance::new(TRIGGER, "DEVICE0", json!({ "action_name": "v_lights" })),
    )]
    .into_iter()
    .collect();
    outbox.register(TRIGGER_KEY);

    let start = Instant::now();
    let frame = cockpit(60.0);
    tick.pass(Some(&frame), true, &keys, &outbox, start);
    assert_eq!(
        drain(&outbox).len(),
        1,
        "the key shows its action's icon, once"
    );
    let icon = outbox.sent_digest(TRIGGER_KEY);

    tick.pass(Some(&frame), false, &keys, &outbox, start + TICK);
    let veiled = drain(&outbox);
    assert_eq!(veiled.len(), 1, "one repaint on disconnect");
    assert!(veiled[0].1.ends_with("~offline"), "{veiled:?}");

    for pass in 2..50u64 {
        let at = start + TICK * u32::try_from(pass).expect("fits");
        let outcome = tick.pass(Some(&frame), false, &keys, &outbox, at);
        assert_eq!(outcome.enqueued, 0, "pass {pass} repainted a trigger key");
    }

    tick.pass(Some(&frame), true, &keys, &outbox, start + TICK * 50);
    drain(&outbox);
    assert_eq!(
        outbox.sent_digest(TRIGGER_KEY),
        icon,
        "the icon returns with the session"
    );
}

#[tokio::test(start_paused = true)]
async fn stale_holds_its_values_where_a_disconnect_clears_them() {
    let mut tick = RenderTick::new();
    let outbox = Outbox::default();
    let keys = cockpit_keys();
    for context in keys.keys() {
        outbox.register(context);
    }

    let start = Instant::now();
    let frozen = cockpit(60.0);
    tick.pass(Some(&frozen), true, &keys, &outbox, start);
    drain(&outbox);

    let mut after_the_first_pass = Vec::new();
    for pass in 1..200u64 {
        let at = start + TICK * u32::try_from(pass).expect("fits");
        tick.pass(Some(&frozen), true, &keys, &outbox, at);
        after_the_first_pass.extend(drain(&outbox));
    }
    assert!(
        tick.is_stale(),
        "a frozen frame goes stale after five seconds"
    );

    assert_eq!(
        outbox.sent_digest(GAUGE_KEY),
        Some("60\u{1f}~stale".to_owned()),
        "blanking a cockpit is worse than freezing it — the value is held, marked stale"
    );
    let toggle = outbox.sent_digest(TOGGLE_KEY).expect("painted");
    assert!(
        toggle.contains("\u{1f}on\u{1f}") || toggle.starts_with("\u{1e}on\u{1f}"),
        "the toggle holds its state: {toggle:?}"
    );
    assert!(
        toggle.ends_with("~stale"),
        "and is marked stale: {toggle:?}"
    );

    let mut repainted: Vec<&str> = after_the_first_pass
        .iter()
        .map(|(context, _)| context.as_str())
        .collect();
    repainted.sort_unstable();
    let mut live = vec![ANN_KEY, GAUGE_KEY, TOGGLE_KEY, TRIGGER_KEY];
    live.sort_unstable();
    assert_eq!(repainted, live, "{after_the_first_pass:?}");
    assert!(after_the_first_pass.contains(&(ANN_KEY.to_owned(), STALE_LAMP.to_owned())));

    assert_ne!(STALE_LAMP, OFFLINE_LAMP);
}

#[tokio::test(start_paused = true)]
async fn the_first_live_frame_after_a_reconnect_puts_the_values_back() {
    let mut tick = RenderTick::new();
    let outbox = Outbox::default();
    let keys = cockpit_keys();
    for context in keys.keys() {
        outbox.register(context);
    }

    let start = Instant::now();
    let frame = cockpit(60.0);
    tick.pass(Some(&frame), true, &keys, &outbox, start);
    drain(&outbox);
    tick.pass(Some(&frame), false, &keys, &outbox, start + TICK);
    drain(&outbox);

    tick.pass(None, true, &keys, &outbox, start + TICK * 2);
    let reconnected = drain(&outbox);
    let contexts: Vec<&str> = reconnected
        .iter()
        .map(|(context, _)| context.as_str())
        .collect();
    assert!(
        reconnected.contains(&(ANN_KEY.to_owned(), "imgs/ann/pwr_off_steady.png".to_owned())),
        "{reconnected:?}"
    );
    assert!(
        reconnected
            .iter()
            .all(|(_, digest)| !digest.ends_with("~offline")),
        "the veil lifts: {reconnected:?}"
    );
    assert!(
        reconnected
            .iter()
            .filter(|(context, _)| context == GAUGE_KEY)
            .all(|(_, digest)| digest == NO_DATA),
        "no value returns before the game sends one: {contexts:?}"
    );

    let fresh = cockpit(71.0);
    tick.pass(Some(&fresh), true, &keys, &outbox, start + TICK * 3);
    assert_eq!(
        drain(&outbox),
        pairs(&[(ANN_KEY, LIVE_LAMP), (GAUGE_KEY, "71"), (TOGGLE_KEY, "on"),]),
        "the first live frame repaints every data-bearing key"
    );
}

fn paint_of(command: &Value) -> Option<(String, String)> {
    let context = command["context"].as_str()?.to_owned();
    let shown = match command["event"].as_str()? {
        "setImage" => command["payload"]["image"].as_str()?.to_owned(),
        "setState" => command["payload"]["state"].to_string(),
        "setTitle" => format!("title:{}", command["payload"]["title"]),
        _ => return None,
    };
    Some((context, shown))
}

fn painted(commands: &[Value], context: &str) -> Vec<String> {
    commands
        .iter()
        .filter_map(paint_of)
        .filter(|(addressed, _)| addressed == context)
        .map(|(_, shown)| shown)
        .collect()
}

async fn settle(app: &mut FakeApp, wanted: &[(&str, String)]) -> Vec<Value> {
    let deadline = Instant::now() + PATIENCE;
    let mut read = Vec::new();
    let mut showing: HashMap<String, String> = HashMap::new();
    loop {
        for command in app.collect_for(Duration::from_millis(100)).await {
            if let Some((context, shown)) = paint_of(&command) {
                showing.insert(context, shown);
            }
            read.push(command);
        }
        if wanted
            .iter()
            .all(|(context, shown)| showing.get(*context) == Some(shown))
        {
            return read;
        }
        assert!(
            Instant::now() < deadline,
            "keys never settled.\n  showing: {showing:?}\n  wanted:  {wanted:?}"
        );
    }
}

const QUIET: Duration = Duration::from_millis(1500);

#[tokio::test]
async fn closing_the_game_clears_the_cockpit_and_veils_the_trigger() {
    let mock = MockServer::builder()
        .frames(cockpit_stream())
        .interval(Duration::from_millis(20))
        .end_stream()
        .fail_list_actions_after(1, [("v_lights", "vehicle")])
        .start()
        .await;

    let mut app = FakeApp::start().await;
    app.send_global_settings(&mock.addr().to_string(), "info")
        .await;
    app.will_appear(GAUGE, GAUGE_KEY, json!({ "field_id": "heart_rate" }))
        .await;
    app.will_appear(STATE_TOGGLE, TOGGLE_KEY, json!({ "field_id": "gear" }))
        .await;
    app.will_appear(ANNUNCIATOR, ANN_KEY, json!({ "field_id": "ann_pwr" }))
        .await;
    app.will_appear(TRIGGER, TRIGGER_KEY, json!({ "action_name": "v_lights" }))
        .await;

    let live_gauge = common::expected_image("heart_rate", &settled_cockpit());
    settle(
        &mut app,
        &[
            (GAUGE_KEY, live_gauge),
            (TOGGLE_KEY, SLOT_ON.to_string()),
            (ANN_KEY, LIVE_LAMP.to_owned()),
        ],
    )
    .await;

    let closing = settle(
        &mut app,
        &[
            (GAUGE_KEY, offline_image("heart_rate")),
            (TOGGLE_KEY, offline_toggle_image("gear")),
            (ANN_KEY, OFFLINE_LAMP.to_owned()),
        ],
    )
    .await;

    assert_eq!(
        painted(&closing, GAUGE_KEY),
        vec![offline_image("heart_rate")],
        "a gauge shows `no data` once — a number implies it is current"
    );
    assert_eq!(
        painted(&closing, TOGGLE_KEY),
        vec![offline_toggle_image("gear")],
        "a toggle's face *is* the state, so it drops to the unknown state, veiled"
    );
    assert_eq!(
        painted(&closing, ANN_KEY),
        vec![OFFLINE_LAMP.to_owned()],
        "an annunciator takes its stale frame"
    );

    let after = app.collect_for(QUIET).await;
    let repaints: Vec<(String, String)> = after.iter().filter_map(paint_of).collect();
    assert!(
        repaints.is_empty(),
        "a disconnected plugin must go quiet, not repaint per tick: {repaints:?}"
    );

    assert_eq!(
        painted(&closing, TRIGGER_KEY).len(),
        1,
        "a trigger key is veiled once on disconnect"
    );

    app.shutdown().await;
    mock.shutdown().await;
}

#[tokio::test]
async fn a_game_that_comes_back_repaints_live_values() {
    let mock = MockServer::builder()
        .frames(cockpit_frames(4))
        .interval(Duration::from_millis(20))
        .freeze()
        .actions([("v_lights", "vehicle")])
        .start()
        .await;
    let game = mock.addr().to_string();

    let mut app = FakeApp::start().await;
    app.send_global_settings(&game, "info").await;
    app.will_appear(GAUGE, GAUGE_KEY, json!({ "field_id": "heart_rate" }))
        .await;
    app.will_appear(STATE_TOGGLE, TOGGLE_KEY, json!({ "field_id": "gear" }))
        .await;

    let live = vec![
        (
            GAUGE_KEY,
            common::expected_image("heart_rate", &settled_cockpit()),
        ),
        (TOGGLE_KEY, SLOT_ON.to_string()),
    ];
    settle(&mut app, &live).await;

    app.send_global_settings("127.0.0.1:1", "info").await;
    settle(
        &mut app,
        &[
            (GAUGE_KEY, offline_image("heart_rate")),
            (TOGGLE_KEY, offline_toggle_image("gear")),
        ],
    )
    .await;

    app.send_global_settings(&game, "info").await;
    settle(&mut app, &live).await;

    app.shutdown().await;
    mock.shutdown().await;
}
