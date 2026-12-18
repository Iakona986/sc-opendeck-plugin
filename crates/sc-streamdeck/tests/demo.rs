mod common;

use std::time::Duration;

use common::{
    game_faces, is_set_image, is_set_title, log_line, shows_game_face, FakeApp, GameFace, GAUGE,
    STATUS,
};
use serde_json::json;

const STATUS_KEY: &str = "status-key";
const GAUGE_KEY: &str = "gauge-key";

#[tokio::test]
async fn demo_mode_shows_data_and_the_game_key_wears_the_demo_colour() {
    let mut app = FakeApp::start().await;
    app.send_global_settings_json(json!({
        "host": "127.0.0.1",
        "port": 1,
        "log_level": "info",
        "demo_mode": "data",
    }))
    .await;
    app.will_appear(STATUS, STATUS_KEY, json!({})).await;
    app.will_appear(GAUGE, GAUGE_KEY, json!({ "field_id": "h2_fuel" }))
        .await;

    let demo = game_faces(GameFace::InGame, true);
    let title = app
        .wait_for(|command| is_set_title(command, STATUS_KEY))
        .await;
    assert!(
        title["payload"]["title"].is_null(),
        "the DEMO tag is drawn, not titled"
    );
    app.wait_for(|command| shows_game_face(command, STATUS_KEY, &demo))
        .await;

    app.wait_for(|command| is_set_image(command, GAUGE_KEY))
        .await;

    let commands = app.collect_for(Duration::from_secs(4)).await;
    let warnings = commands
        .iter()
        .filter_map(log_line)
        .filter(|line| line.contains("disconnected:"))
        .count();
    assert!(warnings <= 1, "{warnings} identical disconnect warnings");

    app.shutdown().await;
}
