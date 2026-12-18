mod common;

use std::time::Duration;

use common::{is_set_image, FakeApp, TRIGGER};
use serde_json::{json, Value};

const KEY: &str = "CONTEXT000000000000000000000001";

fn images(commands: &[Value]) -> Vec<Option<String>> {
    commands
        .iter()
        .filter(|command| is_set_image(command, KEY))
        .map(|command| command["payload"]["image"].as_str().map(str::to_owned))
        .collect()
}

async fn appear_with(intro: &str) -> Vec<Option<String>> {
    let mut app = FakeApp::start().await;
    app.send_global_settings_json(json!({ "key_intro": intro }))
        .await;
    app.will_appear(TRIGGER, KEY, json!({ "action_name": "v_lights" }))
        .await;
    let sent = images(&app.collect_for(Duration::from_millis(1500)).await);
    app.shutdown().await;
    sent
}

#[tokio::test]
async fn a_key_res_ins_then_shows_exactly_what_it_shows_without_one() {
    let without = appear_with("off").await;
    let with = appear_with("scan").await;

    let frames = with
        .iter()
        .flatten()
        .filter(|image| image.starts_with("data:image/png"))
        .count();
    assert!(
        frames >= 5,
        "an intro is several drawn frames: {frames} in {with:?}"
    );
    assert_eq!(
        with.last(),
        without.last(),
        "after the intro the key shows what it would have shown without one"
    );
    assert_eq!(
        without
            .iter()
            .flatten()
            .filter(|image| image.starts_with("data:image/png"))
            .count(),
        1,
        "with the intro off an offline trigger draws its veiled face once: {without:?}"
    );
}
