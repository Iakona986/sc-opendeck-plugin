mod common;

use std::fs;
use std::path::{Path, PathBuf};
use std::time::{Duration, UNIX_EPOCH};

use common::{
    game_faces, is_switch_to_profile, log_line, profile_of, shows_game_face, FakeApp, GameFace,
    Setup, DEVICE_A, DEVICE_B, DEVICE_TYPE_PLUS, PLUGIN_UUID, STATUS,
};
use sc_streamdeck::profiles::{manifest_name, page_target};
use sc_telemetry_mock::{sample_frames, MockServer};
use sd_protocol::DeviceType;
use serde_json::{json, Value};
use tokio::time::Instant;

const KEY: &str = "CONTEXT000000000000000000000001";
const INSPECTOR: &str = "CONTEXT000000000000000000000002";

fn settings(addr: &str) -> Value {
    let (host, port) = addr.rsplit_once(':').expect("host:port");
    json!({
        "host": host,
        "port": port.parse::<u16>().expect("a port number"),
        "log_level": "debug",
        "auto_profile_switch": true,
        "passphrase_from_game": false,
    })
}

async fn live_game() -> MockServer {
    MockServer::builder()
        .actions([("v_lights", "lights_controller")])
        .frames(sample_frames(1))
        .start()
        .await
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

fn plus_on(device: &'static str, page: &str) -> (&'static str, String, Option<u64>) {
    let (profile, index) =
        page_target(DeviceType(DEVICE_TYPE_PLUS), page).expect("the Stream Deck + has this page");
    (device, manifest_name(profile), Some(u64::from(index)))
}

#[tokio::test]
async fn a_launch_dials_the_game_without_any_key_shown() {
    let game = live_game().await;
    let mut app = FakeApp::start().await;
    app.send_global_settings_json(settings(&game.addr().to_string()))
        .await;
    app.collect_quietly().await;
    assert!(game.counters().list_actions_calls.is_empty());

    app.application_did_launch("StarCitizen.exe").await;
    game.wait_for_list_actions_calls(1, Duration::from_secs(5))
        .await;

    app.shutdown().await;
}

#[tokio::test]
async fn a_launch_switches_an_installed_deck_and_not_an_unknown_one() {
    let mut app =
        FakeApp::start_with_devices(&[(DEVICE_A, DEVICE_TYPE_PLUS), (DEVICE_B, DEVICE_TYPE_PLUS)])
            .await;
    let mut global = settings("127.0.0.1:1");
    global["installed_decks"] = json!([DEVICE_A]);
    app.send_global_settings_json(global).await;
    app.collect_quietly().await;

    app.application_did_launch("StarCitizen.exe").await;
    let seen = app.collect_for(Duration::from_millis(800)).await;

    assert_eq!(switches(&seen), vec![plus_on(DEVICE_A, "On Foot")]);
    let unknown: Vec<&str> = seen
        .iter()
        .filter_map(log_line)
        .filter(|line| line.contains("has not shown StarDeck yet"))
        .collect();
    assert_eq!(unknown.len(), 1, "{unknown:?}");
    assert!(unknown[0].contains(DEVICE_B));

    app.shutdown().await;
}

#[tokio::test]
async fn a_launch_ignores_another_application() {
    let game = live_game().await;
    let mut app = FakeApp::start_with_devices(&[(DEVICE_A, DEVICE_TYPE_PLUS)]).await;
    let mut global = settings(&game.addr().to_string());
    global["installed_decks"] = json!([DEVICE_A]);
    app.send_global_settings_json(global).await;
    app.collect_quietly().await;

    app.application_did_launch("notepad.exe").await;
    let seen = app.collect_for(Duration::from_millis(800)).await;

    assert!(switches(&seen).is_empty(), "{:?}", switches(&seen));
    assert!(!seen
        .iter()
        .filter_map(log_line)
        .any(|line| line.contains("Star Citizen started")));
    assert!(game.counters().list_actions_calls.is_empty());

    app.shutdown().await;
}

#[tokio::test]
async fn seeing_the_profile_records_the_deck_in_the_global_settings() {
    let mut app = FakeApp::start_with_devices(&[(DEVICE_A, DEVICE_TYPE_PLUS)]).await;
    let mut global = settings("127.0.0.1:1");
    global["profile_switch_delay"] = json!(2);
    app.send_global_settings_json(global.clone()).await;
    app.collect_quietly().await;

    let (profile, page) =
        page_target(DeviceType(DEVICE_TYPE_PLUS), "Flight").expect("the + has a Flight page");
    app.will_appear(
        STATUS,
        KEY,
        json!({ "sd_profile": profile, "sd_page": page }),
    )
    .await;
    let write = app
        .wait_for(|command| command["event"] == "setGlobalSettings")
        .await;

    assert_eq!(write["context"], PLUGIN_UUID);
    let mut expected = global;
    expected["installed_decks"] = json!([DEVICE_A]);
    assert_eq!(write["payload"], expected);

    app.send_global_settings_json(write["payload"].clone())
        .await;
    let echo = app.collect_quietly().await;
    assert!(
        !echo
            .iter()
            .any(|command| command["event"] == "setGlobalSettings"),
        "the echo was written back"
    );

    app.shutdown().await;
}

#[tokio::test]
async fn the_game_key_says_starting_until_the_game_answers() {
    let starting = game_faces(GameFace::Starting, false);
    let in_game = game_faces(GameFace::InGame, false);
    let mut app = FakeApp::start().await;
    app.send_global_settings_json(settings("127.0.0.1:1")).await;
    app.will_appear(STATUS, KEY, json!({})).await;
    app.collect_quietly().await;

    app.application_did_launch("StarCitizen.exe").await;
    app.wait_for(|command| shows_game_face(command, KEY, &starting))
        .await;

    let game = live_game().await;
    app.send_global_settings_json(settings(&game.addr().to_string()))
        .await;
    app.wait_for(|command| shows_game_face(command, KEY, &in_game))
        .await;

    app.shutdown().await;
}

#[tokio::test]
async fn exit_changes_nothing_on_the_deck() {
    let game = live_game().await;
    let mut app = FakeApp::start_with_devices(&[(DEVICE_A, DEVICE_TYPE_PLUS)]).await;
    let mut global = settings(&game.addr().to_string());
    global["installed_decks"] = json!([DEVICE_A]);
    app.send_global_settings_json(global).await;
    let in_game = game_faces(GameFace::InGame, false);
    app.will_appear(STATUS, KEY, json!({})).await;
    app.wait_for(|command| shows_game_face(command, KEY, &in_game))
        .await;
    app.application_did_launch("StarCitizen.exe").await;
    app.collect_quietly().await;

    app.application_did_terminate("StarCitizen.exe").await;
    let seen = app.collect_quietly().await;

    assert!(
        !seen.iter().any(|command| {
            is_switch_to_profile(command, DEVICE_A)
                || command["context"] == KEY
                || command["event"] == "setGlobalSettings"
        }),
        "{seen:?}"
    );

    app.shutdown().await;
}

async fn inspector_payload(app: &mut FakeApp) -> Value {
    let push = app
        .wait_for(|command| command["event"] == "sendToPropertyInspector")
        .await;
    push["payload"].clone()
}

#[tokio::test]
async fn the_inspector_hears_where_the_passphrase_comes_from() {
    let mut app = FakeApp::start().await;
    let mut global = settings("127.0.0.1:1");
    global["passphrase"] = json!("manual-words-here");
    global["installed_decks"] = json!([DEVICE_B, DEVICE_A]);
    app.send_global_settings_json(global.clone()).await;
    app.send(json!({
        "event": "propertyInspectorDidAppear",
        "action": STATUS,
        "context": INSPECTOR,
        "device": DEVICE_A,
    }))
    .await;

    let payload = inspector_payload(&mut app).await;
    assert_eq!(payload["passphrase_source"], "manual");
    assert_eq!(payload["installed_decks"], json!([DEVICE_A, DEVICE_B]));

    global
        .as_object_mut()
        .expect("an object")
        .remove("passphrase");
    app.send_global_settings_json(global).await;
    let payload = inspector_payload(&mut app).await;
    assert!(payload["passphrase_source"].is_null(), "{payload}");

    app.shutdown().await;
}

fn placed_on_flight() -> Value {
    let (profile, page) =
        page_target(DeviceType(DEVICE_TYPE_PLUS), "Flight").expect("the + has a Flight page");
    json!({ "sd_profile": profile, "sd_page": page })
}

#[tokio::test]
async fn a_launch_before_the_settings_waits_for_them() {
    let game = live_game().await;
    let mut app = FakeApp::start_with_devices(&[(DEVICE_A, DEVICE_TYPE_PLUS)]).await;

    app.application_did_launch("StarCitizen.exe").await;
    let early = app.collect_quietly().await;
    assert!(switches(&early).is_empty(), "{:?}", switches(&early));
    assert!(!early
        .iter()
        .filter_map(log_line)
        .any(|line| line.contains("Star Citizen started")));

    let mut global = settings(&game.addr().to_string());
    global["installed_decks"] = json!([DEVICE_A]);
    app.send_global_settings_json(global).await;
    let seen = app.collect_for(Duration::from_millis(800)).await;
    assert_eq!(switches(&seen), vec![plus_on(DEVICE_A, "On Foot")]);
    game.wait_for_list_actions_calls(1, Duration::from_secs(5))
        .await;

    app.shutdown().await;
}

#[tokio::test]
async fn a_reattached_deck_counts_its_keys_afresh() {
    let mut app = FakeApp::start_with_devices(&[(DEVICE_A, DEVICE_TYPE_PLUS)]).await;
    let mut global = settings("127.0.0.1:1");
    global["installed_decks"] = json!([DEVICE_A]);
    app.send_global_settings_json(global).await;

    app.will_appear(STATUS, KEY, placed_on_flight()).await;
    app.device_did_disconnect(DEVICE_A).await;
    app.device_did_connect(DEVICE_A, DEVICE_TYPE_PLUS).await;
    app.will_appear(STATUS, INSPECTOR, placed_on_flight()).await;
    app.will_disappear(STATUS, KEY).await;
    app.collect_quietly().await;

    app.application_did_launch("StarCitizen.exe").await;
    let seen = app.collect_for(Duration::from_millis(800)).await;
    assert!(
        switches(&seen).is_empty(),
        "the deck still shows StarDeck: {:?}",
        switches(&seen)
    );

    app.shutdown().await;
}

#[tokio::test]
async fn a_repeated_will_appear_without_a_page_drops_the_old_placement() {
    let mut app = FakeApp::start_with_devices(&[(DEVICE_A, DEVICE_TYPE_PLUS)]).await;
    let mut global = settings("127.0.0.1:1");
    global["installed_decks"] = json!([DEVICE_A]);
    app.send_global_settings_json(global).await;

    app.will_appear(STATUS, KEY, placed_on_flight()).await;
    app.will_appear(STATUS, KEY, json!({})).await;
    app.collect_quietly().await;

    app.application_did_launch("StarCitizen.exe").await;
    let seen = app.collect_for(Duration::from_millis(800)).await;
    assert_eq!(switches(&seen), vec![plus_on(DEVICE_A, "On Foot")]);

    app.shutdown().await;
}

#[tokio::test]
async fn starting_ends_with_the_launch_window() {
    let starting = game_faces(GameFace::Starting, false);
    let offline = game_faces(GameFace::Offline, false);
    let mut app = FakeApp::start_with(
        &[],
        Setup {
            launch_window: Some(Duration::from_millis(500)),
            ..Setup::default()
        },
    )
    .await;
    app.send_global_settings_json(settings("127.0.0.1:1")).await;
    app.will_appear(STATUS, KEY, json!({})).await;
    app.collect_quietly().await;

    app.application_did_launch("StarCitizen.exe").await;
    app.wait_for(|command| shows_game_face(command, KEY, &starting))
        .await;
    app.wait_for(|command| shows_game_face(command, KEY, &offline))
        .await;

    app.shutdown().await;
}

const RIGHT: &str = "right-words-here";
const WRONG: &str = "wrong-words-here";

struct GameRoot {
    dir: PathBuf,
    generation: u64,
}

impl GameRoot {
    fn new(name: &str) -> Self {
        let dir = std::env::temp_dir().join(format!("stardeck-{name}-{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(Self::profile_dir(&dir)).expect("create the fake profile folder");
        Self { dir, generation: 0 }
    }

    fn profile_dir(dir: &Path) -> PathBuf {
        dir.join("USER/Client/0/Profiles/default")
    }

    fn write(&mut self, passphrase: &str) {
        let file = Self::profile_dir(&self.dir).join("attributes.xml");
        fs::write(
            &file,
            format!(
                "<Attributes Version=\"35\">\n <Attr name=\"GameTelemetryPassphrase\" value=\"{passphrase}\"/>\n</Attributes>\n"
            ),
        )
        .expect("write the fake profile");
        self.generation += 1;
        fs::File::options()
            .write(true)
            .open(&file)
            .and_then(|handle| {
                handle
                    .set_modified(UNIX_EPOCH + Duration::from_secs(1_700_000_000 + self.generation))
            })
            .expect("stamp the fake profile");
    }

    fn setup(&self) -> Setup {
        Setup {
            game_root: Some(self.dir.clone()),
            ..Setup::default()
        }
    }
}

impl Drop for GameRoot {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.dir);
    }
}

async fn guarded_game() -> MockServer {
    MockServer::builder()
        .actions([("v_lights", "lights_controller")])
        .frames(sample_frames(1))
        .passphrase(RIGHT)
        .start()
        .await
}

fn from_game(addr: &str) -> Value {
    let mut global = settings(addr);
    global["passphrase_from_game"] = json!(true);
    global
}

async fn read_from_the_profile(app: &mut FakeApp) {
    app.wait_for(|command| {
        log_line(command).is_some_and(|line| line.contains("passphrase read from the game profile"))
    })
    .await;
}

async fn refused(game: &MockServer) -> Instant {
    let deadline = Instant::now() + Duration::from_secs(5);
    while game.counters().rejected_calls == 0 {
        assert!(Instant::now() < deadline, "the game never refused a call");
        tokio::time::sleep(Duration::from_millis(10)).await;
    }
    Instant::now()
}

fn connected_line(line: &str) -> bool {
    line.contains("connected to the game at")
}

async fn connects(app: &mut FakeApp, within: Duration) {
    let deadline = Instant::now() + within;
    loop {
        assert!(Instant::now() < deadline, "never connected");
        let seen = app.collect_for(Duration::from_millis(100)).await;
        if seen.iter().filter_map(log_line).any(connected_line) {
            return;
        }
    }
}

#[tokio::test]
async fn the_game_profile_passphrase_connects() {
    let mut root = GameRoot::new("profile-connects");
    root.write(RIGHT);
    let game = guarded_game().await;
    let mut app = FakeApp::start_with(&[], root.setup()).await;
    app.send_global_settings_json(from_game(&game.addr().to_string()))
        .await;
    read_from_the_profile(&mut app).await;

    app.application_did_launch("StarCitizen.exe").await;
    connects(&mut app, Duration::from_secs(5)).await;
    assert_eq!(game.counters().rejected_calls, 0);

    app.shutdown().await;
}

#[tokio::test]
async fn a_regenerated_passphrase_in_the_file_is_picked_up_after_a_refusal() {
    let mut root = GameRoot::new("regenerated");
    root.write(WRONG);
    let game = guarded_game().await;
    let mut app = FakeApp::start_with(&[], root.setup()).await;
    app.send_global_settings_json(from_game(&game.addr().to_string()))
        .await;
    read_from_the_profile(&mut app).await;

    app.application_did_launch("StarCitizen.exe").await;
    let refused_at = refused(&game).await;
    root.write(RIGHT);
    connects(&mut app, Duration::from_secs(10)).await;

    assert!(refused_at.elapsed() >= Duration::from_secs(1));
    assert_eq!(game.counters().rejected_calls, 1);

    app.shutdown().await;
}

#[tokio::test]
async fn an_unchanged_file_does_not_redial() {
    let mut root = GameRoot::new("unchanged");
    root.write(WRONG);
    let game = guarded_game().await;
    let mut app = FakeApp::start_with(&[], root.setup()).await;
    app.send_global_settings_json(from_game(&game.addr().to_string()))
        .await;
    read_from_the_profile(&mut app).await;

    app.application_did_launch("StarCitizen.exe").await;
    refused(&game).await;
    app.collect_for(Duration::from_millis(4500)).await;

    assert_eq!(game.counters().rejected_calls, 1);

    app.shutdown().await;
}

#[tokio::test]
async fn the_poll_stops_when_the_game_exits() {
    let mut root = GameRoot::new("exits");
    root.write(WRONG);
    let game = guarded_game().await;
    let mut app = FakeApp::start_with(&[], root.setup()).await;
    app.send_global_settings_json(from_game(&game.addr().to_string()))
        .await;
    read_from_the_profile(&mut app).await;

    app.application_did_launch("StarCitizen.exe").await;
    refused(&game).await;
    app.collect_for(Duration::from_millis(500)).await;
    app.application_did_terminate("StarCitizen.exe").await;
    root.write(RIGHT);
    let seen = app.collect_for(Duration::from_millis(4500)).await;

    assert!(!seen.iter().filter_map(log_line).any(connected_line));
    assert_eq!(game.counters().rejected_calls, 1);

    app.shutdown().await;
}

#[tokio::test]
async fn turning_the_setting_off_uses_the_typed_passphrase() {
    let mut root = GameRoot::new("typed");
    root.write(WRONG);
    let game = guarded_game().await;
    let mut app = FakeApp::start_with(&[], root.setup()).await;
    let mut global = from_game(&game.addr().to_string());
    global["passphrase"] = json!(RIGHT);
    app.send_global_settings_json(global.clone()).await;
    read_from_the_profile(&mut app).await;

    app.application_did_launch("StarCitizen.exe").await;
    refused(&game).await;
    global["passphrase_from_game"] = json!(false);
    app.send_global_settings_json(global).await;
    connects(&mut app, Duration::from_secs(5)).await;

    app.shutdown().await;
}
