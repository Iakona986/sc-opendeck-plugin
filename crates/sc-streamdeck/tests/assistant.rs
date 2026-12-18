mod common;

use std::collections::HashMap;
use std::time::Duration;

use common::*;
use serde_json::{json, Map, Value};

const OFFLINE: &str = "127.0.0.1:1";

fn configuration_request(id: &str, action: &str) -> Value {
    json!({ "event": "getConfigurationContext", "id": id, "action": action })
}

fn invoke_request(id: &str, name: &str, arguments: Value) -> Value {
    json!({
        "event": "invokeMethod",
        "id": id,
        "payload": { "name": name, "arguments": arguments },
    })
}

fn is_reply(command: &Value, event: &str, id: &str) -> bool {
    command["event"] == event && command["id"] == id
}

fn served_schema(action: &str) -> Value {
    let short = action
        .strip_prefix(sc_streamdeck::keys::ACTION_PREFIX)
        .expect("a StarDeck action");
    let path = bundle().join("assistant").join(format!("{short}.json"));
    serde_json::from_str(&std::fs::read_to_string(&path).expect("schema file")).expect("JSON")
}

fn settings_from_schema(action: &str) -> Value {
    let schema = served_schema(action);
    let mut settings = Map::new();
    for key in schema["required"].as_array().into_iter().flatten() {
        let key = key.as_str().expect("a key name");
        let first = schema["properties"][key]["oneOf"][0]["const"].clone();
        assert!(!first.is_null(), "{action}: {key} has no oneOf const");
        settings.insert(key.to_owned(), first);
    }
    if action == sc_streamdeck::keys::PAGE_NAV {
        settings.insert("nav_page".to_owned(), json!(1));
    }
    Value::Object(settings)
}

fn manifest_actions() -> Vec<(String, bool)> {
    let text = std::fs::read_to_string(bundle().join("manifest.json")).expect("manifest");
    let manifest: Value = serde_json::from_str(&text).expect("JSON");
    manifest["Actions"]
        .as_array()
        .expect("actions")
        .iter()
        .map(|action| {
            let uuid = action["UUID"].as_str().expect("uuid").to_owned();
            let encoder = action["Controllers"]
                .as_array()
                .is_some_and(|c| c.iter().any(|c| c == "Encoder"));
            (uuid, encoder)
        })
        .collect()
}

fn drawn(command: &Value) -> Option<(String, String)> {
    let context = command["context"].as_str()?;
    if is_set_image(command, context) || is_set_feedback(command, context) {
        Some((context.to_owned(), command["payload"].to_string()))
    } else {
        None
    }
}

#[tokio::test]
async fn a_configuration_request_gets_one_reply_with_its_id() {
    let mut app = FakeApp::start().await;
    app.send(configuration_request("r1", GAUGE)).await;
    let reply = app
        .wait_for(|c| is_reply(c, "didReceiveConfigurationContext", "r1"))
        .await;
    assert_eq!(reply["payload"]["result"]["status"], "configure");
    assert!(reply.get("context").is_none(), "{reply}");
    let later = app.collect_for(Duration::from_millis(500)).await;
    assert!(
        !later
            .iter()
            .any(|c| c["event"] == "didReceiveConfigurationContext"),
        "one reply only: {later:?}"
    );
    app.shutdown().await;
}

#[tokio::test]
async fn an_unknown_action_gets_an_error_reply() {
    let mut app = FakeApp::start().await;
    app.send(configuration_request("r2", "com.example.other.key"))
        .await;
    let reply = app
        .wait_for(|c| is_reply(c, "didReceiveConfigurationContext", "r2"))
        .await;
    assert_eq!(reply["payload"]["error"]["code"], -32601);
    assert!(reply["payload"].get("result").is_none(), "{reply}");
    app.shutdown().await;
}

#[tokio::test]
async fn list_pages_answers_through_invoke_method() {
    let mut app = FakeApp::start().await;
    app.send(invoke_request(
        "r3",
        "list_pages",
        json!({ "deck": "plus-xl" }),
    ))
    .await;
    let reply = app.wait_for(|c| is_reply(c, "didInvokeMethod", "r3")).await;
    assert_eq!(
        reply["payload"]["result"][0],
        json!({ "const": 1, "title": "PILOT (Flight)" })
    );
    app.shutdown().await;
}

#[tokio::test]
async fn a_bad_list_pages_argument_gets_32602() {
    let mut app = FakeApp::start().await;
    app.send(invoke_request(
        "r4",
        "list_pages",
        json!({ "deck": "toaster" }),
    ))
    .await;
    let reply = app.wait_for(|c| is_reply(c, "didInvokeMethod", "r4")).await;
    assert_eq!(reply["payload"]["error"]["code"], -32602);
    app.shutdown().await;
}

#[tokio::test]
async fn a_schema_built_setting_set_makes_a_working_key() {
    let mut app = FakeApp::start().await;
    app.send_global_settings(OFFLINE, "info").await;
    app.collect_quietly().await;

    let actions = manifest_actions();
    assert!(!actions.is_empty());
    let mut configured_contexts = HashMap::new();
    for (index, (action, encoder)) in actions.iter().enumerate() {
        let settings = settings_from_schema(action);
        let has_required = served_schema(action)["required"]
            .as_array()
            .is_some_and(|r| !r.is_empty());
        let configured = format!("CFG{index:02}");
        let bare = format!("BARE{index:02}");
        if *encoder {
            app.encoder_will_appear(action, &configured, settings).await;
        } else {
            app.will_appear(action, &configured, settings).await;
            if has_required {
                app.will_appear(action, &bare, json!({})).await;
            }
        }
        configured_contexts.insert(configured, (action.clone(), has_required, bare));
    }

    let commands = app.collect_for(Duration::from_millis(1500)).await;
    let mut last_drawn: HashMap<String, String> = HashMap::new();
    for command in &commands {
        if let Some((context, payload)) = drawn(command) {
            last_drawn.insert(context, payload);
        }
    }
    for (configured, (action, has_required, bare)) in &configured_contexts {
        let face = last_drawn
            .get(configured)
            .unwrap_or_else(|| panic!("{action} drew nothing for {configured}"));
        // An unconfigured key draws nothing and keeps the manifest image, so any drawn face differs.
        if let Some(unconfigured) = last_drawn.get(bare).filter(|_| *has_required) {
            assert_ne!(face, unconfigured, "{action}: settings change nothing");
        }
    }
    let complaints: Vec<&str> = commands
        .iter()
        .filter_map(log_line)
        .filter(|line| line.starts_with("WARN") || line.starts_with("ERROR"))
        .filter(|line| {
            line.contains("setting")
                || line.contains("not implemented")
                || configured_contexts
                    .keys()
                    .any(|c| line.contains(c.as_str()))
        })
        .collect();
    assert!(complaints.is_empty(), "{complaints:?}");
    app.shutdown().await;
}

#[tokio::test]
async fn a_malformed_invoke_method_still_gets_one_reply() {
    let mut app = FakeApp::start().await;
    app.send(json!({ "event": "invokeMethod", "id": "r9", "payload": {} }))
        .await;
    let reply = app.wait_for(|c| is_reply(c, "didInvokeMethod", "r9")).await;
    assert_eq!(reply["payload"]["error"]["code"], -32602);
    let later = app.collect_for(Duration::from_millis(500)).await;
    assert!(
        !later.iter().any(|c| c["event"] == "didInvokeMethod"),
        "one reply only: {later:?}"
    );
    app.shutdown().await;
}

#[tokio::test]
async fn the_arguments_are_never_logged() {
    let mut app = FakeApp::start().await;
    app.send_global_settings(OFFLINE, "debug").await;
    app.collect_quietly().await;
    app.send(invoke_request(
        "r10",
        "list_pages",
        json!({ "deck": "secret-value" }),
    ))
    .await;
    app.send(json!({
        "event": "invokeMethod",
        "id": "r11",
        "payload": { "arguments": { "deck": "secret-value" } },
    }))
    .await;
    let mut seen = app.collect_for(Duration::from_millis(800)).await;
    seen.retain(|c| c["event"] == "logMessage" || c["event"] == "didInvokeMethod");
    let replies: Vec<&Value> = seen
        .iter()
        .filter(|c| c["event"] == "didInvokeMethod")
        .collect();
    assert_eq!(replies.len(), 2, "{seen:?}");
    let assistant_lines = seen
        .iter()
        .filter_map(log_line)
        .filter(|l| l.contains("assistant:"))
        .count();
    assert!(
        assistant_lines >= 1,
        "the request line is emitted: {seen:?}"
    );
    let leaks: Vec<&str> = seen
        .iter()
        .filter_map(log_line)
        .filter(|l| l.contains("secret-value"))
        .collect();
    assert!(leaks.is_empty(), "{leaks:?}");
    app.shutdown().await;
}
