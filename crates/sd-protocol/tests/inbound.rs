use std::path::Path;

use sd_protocol::{
    event_name, AppearPayload, Controller, Coordinates, DeviceInfo, DeviceSize, DeviceType,
    Inbound, TitleParameters,
};
use serde_json::json;

fn fixture(kind: &str, name: &str) -> String {
    let path = Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("tests/fixtures")
        .join(kind)
        .join(name);
    std::fs::read_to_string(&path)
        .unwrap_or_else(|err| panic!("reading fixture {}: {err}", path.display()))
}

fn parse(kind: &str, name: &str) -> Inbound {
    let raw = fixture(kind, name);
    serde_json::from_str(&raw).unwrap_or_else(|err| panic!("parsing {kind}/{name}: {err}"))
}

#[test]
fn will_appear_parses_captured_frame() {
    let Inbound::WillAppear(event) = parse("captured", "will_appear.json") else {
        panic!("expected willAppear");
    };

    assert_eq!(event.action, "com.cig.spike.probe");
    assert_eq!(event.context, "4a26056c3fc2c476f71b138f3adce850");
    assert_eq!(event.device, "3d9ce4375d551ebd0630ab716161f1f2");
    assert_eq!(
        event.payload,
        AppearPayload {
            controller: Some(Controller::Keypad),
            coordinates: Some(Coordinates { column: 0, row: 0 }),
            is_in_multi_action: false,
            settings: json!({}),
            state: Some(0),
        }
    );
}

#[test]
fn will_disappear_parses_captured_frame() {
    let Inbound::WillDisappear(event) = parse("captured", "will_disappear.json") else {
        panic!("expected willDisappear");
    };

    assert_eq!(event.context, "4a26056c3fc2c476f71b138f3adce850");
    assert_eq!(event.payload.controller, Some(Controller::Keypad));
    assert_eq!(event.payload.state, Some(0));
}

#[test]
fn will_appear_on_an_encoder_parses_captured_frame() {
    let Inbound::WillAppear(event) = parse("captured", "will_appear_encoder.json") else {
        panic!("expected willAppear");
    };

    assert_eq!(
        event.action,
        "com.cloudimperiumgames.stardeck.encoder-selector"
    );
    assert_eq!(
        event.payload,
        AppearPayload {
            controller: Some(Controller::Encoder),
            coordinates: Some(Coordinates { column: 0, row: 0 }),
            is_in_multi_action: false,
            settings: json!({ "field_ids": ["doors_lock"] }),
            state: None,
        }
    );
}

#[test]
fn title_parameters_did_change_parses_captured_frame() {
    let Inbound::TitleParametersDidChange(event) =
        parse("captured", "title_parameters_did_change.json")
    else {
        panic!("expected titleParametersDidChange");
    };

    assert_eq!(event.payload.title, "");
    assert_eq!(event.payload.state, Some(0));
    assert_eq!(
        event.payload.title_parameters,
        TitleParameters {
            font_family: String::new(),
            font_size: 9,
            font_style: String::new(),
            font_underline: false,
            show_title: true,
            title_alignment: "bottom".to_owned(),
            title_color: "#ffffff".to_owned(),
        }
    );
}

#[test]
fn device_did_connect_parses_captured_frame() {
    let Inbound::DeviceDidConnect(event) = parse("captured", "device_did_connect.json") else {
        panic!("expected deviceDidConnect");
    };

    assert_eq!(event.device, "3d9ce4375d551ebd0630ab716161f1f2");
    assert_eq!(
        event.device_info,
        DeviceInfo {
            id: None,
            name: "Stream Deck +".to_owned(),
            size: DeviceSize {
                columns: 4,
                rows: 2
            },
            device_type: DeviceType::STREAM_DECK_PLUS,
        }
    );
    assert!(event.device_info.device_type.is_stream_deck_plus());
}

#[test]
fn device_did_disconnect_parses_captured_frame() {
    let Inbound::DeviceDidDisconnect(event) = parse("captured", "device_did_disconnect.json")
    else {
        panic!("expected deviceDidDisconnect");
    };

    assert_eq!(event.device, "3d9ce4375d551ebd0630ab716161f1f2");
}

#[test]
fn system_did_wake_up_parses_captured_frame() {
    assert_eq!(
        parse("captured", "system_did_wake_up.json"),
        Inbound::SystemDidWakeUp
    );
}

#[test]
fn key_down_parses_documented_shape() {
    let Inbound::KeyDown(event) = parse("docs", "key_down.json") else {
        panic!("expected keyDown");
    };

    assert_eq!(event.action, "com.cloudimperiumgames.stardeck.trigger");
    assert_eq!(
        event.payload.coordinates,
        Some(Coordinates { column: 3, row: 1 })
    );
    assert_eq!(event.payload.state, Some(0));
    assert_eq!(event.payload.user_desired_state, Some(1));
    assert!(!event.payload.is_in_multi_action);
    assert_eq!(
        event.payload.settings,
        json!({ "action_name": "v_toggle_landing_system" })
    );
}

#[test]
fn key_up_parses_documented_shape() {
    let Inbound::KeyUp(event) = parse("docs", "key_up.json") else {
        panic!("expected keyUp");
    };

    assert_eq!(event.payload.state, Some(0));
    assert_eq!(event.payload.user_desired_state, None);
}

#[test]
fn dial_rotate_parses_documented_shape() {
    let Inbound::DialRotate(event) = parse("docs", "dial_rotate.json") else {
        panic!("expected dialRotate");
    };

    assert_eq!(event.payload.controller, Some(Controller::Encoder));
    assert_eq!(event.payload.ticks, -2);
    assert!(!event.payload.pressed);
}

#[test]
fn dial_down_parses_documented_shape() {
    let Inbound::DialDown(event) = parse("docs", "dial_down.json") else {
        panic!("expected dialDown");
    };

    assert_eq!(event.payload.controller, Some(Controller::Encoder));
    assert_eq!(
        event.payload.coordinates,
        Some(Coordinates { column: 1, row: 0 })
    );
}

#[test]
fn dial_up_parses_documented_shape() {
    let Inbound::DialUp(event) = parse("docs", "dial_up.json") else {
        panic!("expected dialUp");
    };

    assert_eq!(event.payload.controller, Some(Controller::Encoder));
}

#[test]
fn touch_tap_parses_documented_shape() {
    let Inbound::TouchTap(event) = parse("docs", "touch_tap.json") else {
        panic!("expected touchTap");
    };

    assert_eq!(event.payload.tap_pos, Some([124, 60]));
    assert!(!event.payload.hold);
}

#[test]
fn did_receive_settings_parses_documented_shape() {
    let Inbound::DidReceiveSettings(event) = parse("docs", "did_receive_settings.json") else {
        panic!("expected didReceiveSettings");
    };

    assert_eq!(
        event.payload.settings,
        json!({ "field": "vehicle.fuel.quantum" })
    );
}

#[test]
fn did_receive_global_settings_parses_documented_shape() {
    let Inbound::DidReceiveGlobalSettings(event) =
        parse("docs", "did_receive_global_settings.json")
    else {
        panic!("expected didReceiveGlobalSettings");
    };

    assert_eq!(
        event.payload.settings,
        json!({ "host": "127.0.0.1", "port": 50051, "log_level": "warn" })
    );
}

#[test]
fn property_inspector_did_appear_parses_documented_shape() {
    let Inbound::PropertyInspectorDidAppear(event) =
        parse("docs", "property_inspector_did_appear.json")
    else {
        panic!("expected propertyInspectorDidAppear");
    };

    assert_eq!(event.context, "4a26056c3fc2c476f71b138f3adce850");
}

#[test]
fn property_inspector_did_disappear_parses_documented_shape() {
    let Inbound::PropertyInspectorDidDisappear(event) =
        parse("docs", "property_inspector_did_disappear.json")
    else {
        panic!("expected propertyInspectorDidDisappear");
    };

    assert_eq!(event.action, "com.cloudimperiumgames.stardeck.trigger");
}

#[test]
fn send_to_plugin_parses_documented_shape() {
    let Inbound::SendToPlugin(event) = parse("docs", "send_to_plugin.json") else {
        panic!("expected sendToPlugin");
    };

    assert_eq!(
        event.payload,
        json!({ "request": "listTriggerableActions" })
    );
    assert_eq!(
        parse("docs", "send_to_plugin.json").device(),
        None,
        "sendToPlugin must not claim a device"
    );
}

#[test]
fn application_did_launch_parses_documented_shape() {
    let Inbound::ApplicationDidLaunch(event) = parse("docs", "application_did_launch.json") else {
        panic!("expected applicationDidLaunch");
    };

    assert_eq!(event.payload.application, "StarCitizen.exe");
}

#[test]
fn application_did_terminate_parses_documented_shape() {
    let Inbound::ApplicationDidTerminate(event) = parse("docs", "application_did_terminate.json")
    else {
        panic!("expected applicationDidTerminate");
    };

    assert_eq!(event.payload.application, "StarCitizen.exe");
}

#[test]
fn unrecognised_event_becomes_unknown_instead_of_erroring() {
    assert_eq!(parse("docs", "unrecognised_event.json"), Inbound::Unknown);
}

#[test]
fn unrecognised_event_name_is_still_recoverable_for_logging() {
    let raw = fixture("docs", "unrecognised_event.json");
    assert_eq!(
        event_name(&raw).as_deref(),
        Some("somethingElgatoAddedLater")
    );
}

#[test]
fn unknown_controller_value_is_preserved_not_rejected() {
    let raw = json!({
        "action": "com.cloudimperiumgames.stardeck.trigger",
        "context": "ctx",
        "device": "dev",
        "event": "willAppear",
        "payload": { "controller": "Pedal", "settings": {} }
    })
    .to_string();

    let Inbound::WillAppear(event) = serde_json::from_str(&raw).expect("parses") else {
        panic!("expected willAppear");
    };
    assert_eq!(
        event.payload.controller,
        Some(Controller::Unknown("Pedal".to_owned()))
    );
}

#[test]
fn unknown_device_type_stays_numeric() {
    let raw = json!({
        "device": "dev",
        "deviceInfo": {
            "name": "Stream Deck XL",
            "size": { "columns": 8, "rows": 4 },
            "type": 2
        },
        "event": "deviceDidConnect"
    })
    .to_string();

    let Inbound::DeviceDidConnect(event) = serde_json::from_str(&raw).expect("parses") else {
        panic!("expected deviceDidConnect");
    };
    assert_eq!(event.device_info.device_type, DeviceType(2));
    assert!(!event.device_info.device_type.is_stream_deck_plus());
    assert_eq!(event.device_info.device_type.to_string(), "device type 2");
}

#[test]
fn ids_expose_routing_fields_per_event() {
    let appear = parse("captured", "will_appear.json");
    assert_eq!(appear.action(), Some("com.cig.spike.probe"));
    assert_eq!(appear.context(), Some("4a26056c3fc2c476f71b138f3adce850"));
    assert_eq!(appear.device(), Some("3d9ce4375d551ebd0630ab716161f1f2"));

    let connect = parse("captured", "device_did_connect.json");
    assert_eq!(connect.action(), None);
    assert_eq!(connect.context(), None);
    assert_eq!(connect.device(), Some("3d9ce4375d551ebd0630ab716161f1f2"));

    let wake = parse("captured", "system_did_wake_up.json");
    assert_eq!(wake.action(), None);
    assert_eq!(wake.context(), None);
    assert_eq!(wake.device(), None);
}
