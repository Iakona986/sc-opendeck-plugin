//! The only test binary that installs a theme: the theme is process-wide, so it holds one test.

mod common;

use common::{is_set_feedback, is_set_image, FakeApp, ENCODER_MASTER_MODE, GAUGE};
use serde_json::{json, Value};

const KEY_A: &str = "CONTEXT000000000000000000000001";
const KEY_B: &str = "CONTEXT000000000000000000000002";
const DIAL: &str = "CONTEXT000000000000000000000003";
const CONTEXTS: [&str; 3] = [KEY_A, KEY_B, DIAL];

/// What `context` was drawn with, for the commands that draw it.
fn pictures(commands: &[Value], context: &str) -> Vec<String> {
    commands
        .iter()
        .filter(|command| is_set_image(command, context) || is_set_feedback(command, context))
        .map(|command| command["payload"].to_string())
        .collect()
}

/// Reads until a window passes with nothing sent, so a slow tick cannot leak into the next step.
async fn drain(app: &mut FakeApp) -> Vec<Value> {
    let mut all = Vec::new();
    for _ in 0..20 {
        let batch = app.collect_quietly().await;
        if batch.is_empty() {
            return all;
        }
        all.extend(batch);
    }
    panic!("the plugin never went quiet");
}

#[tokio::test]
async fn theme_change_redraws_every_key() {
    let mut app = FakeApp::start().await;
    app.send_global_settings_json(json!({ "key_intro": "off" }))
        .await;
    app.will_appear(GAUGE, KEY_A, json!({ "field_id": "heart_rate" }))
        .await;
    app.will_appear(GAUGE, KEY_B, json!({ "field_id": "gravity" }))
        .await;
    app.encoder_will_appear(ENCODER_MASTER_MODE, DIAL, json!({}))
        .await;
    let before = drain(&mut app).await;

    let themed = json!({ "key_intro": "off", "theme_face": "#ff0000", "theme_label": "#00ff00", "theme_value": "#0000ff", "theme_absent": "#ff00ff", "theme_accent": "#ffff00" });
    app.send_global_settings_json(themed.clone()).await;
    let changed = drain(&mut app).await;
    for context in CONTEXTS {
        let after = pictures(&changed, context);
        let was = pictures(&before, context);
        assert!(!after.is_empty(), "{context} did not redraw");
        assert_ne!(after.last(), was.last(), "{context} kept the old colours");
    }

    app.send_global_settings_json(themed).await;
    let same = drain(&mut app).await;
    for context in CONTEXTS {
        assert!(
            pictures(&same, context).is_empty(),
            "{context} redrew for the same theme"
        );
    }

    app.shutdown().await;
}
