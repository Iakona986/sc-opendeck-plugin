use sd_protocol::{
    ImageSource, LogMessagePayload, OpenUrlPayload, Outbound, SetFeedbackLayoutPayload,
    SetImagePayload, SetStatePayload, SetTitlePayload, SwitchToProfilePayload, Target,
};
use serde_json::json;

const CONTEXT: &str = "4a26056c3fc2c476f71b138f3adce850";

fn wire(command: &Outbound) -> serde_json::Value {
    serde_json::to_value(command).expect("serialising an Outbound cannot fail")
}

#[test]
fn set_state_matches_the_captured_probe_payload() {
    assert_eq!(
        wire(&Outbound::set_state(CONTEXT, 0)),
        json!({ "event": "setState", "context": CONTEXT, "payload": { "state": 0 } })
    );
    assert_eq!(
        wire(&Outbound::set_state(CONTEXT, 2)),
        json!({ "event": "setState", "context": CONTEXT, "payload": { "state": 2 } })
    );
}

#[test]
fn set_image_path_matches_the_captured_probe_payload() {
    assert_eq!(
        wire(&Outbound::set_image(
            CONTEXT,
            ImageSource::Path("imgs/state1".to_owned())
        )),
        json!({ "event": "setImage", "context": CONTEXT, "payload": { "image": "imgs/state1" } })
    );
    assert_eq!(
        wire(&Outbound::set_image(
            CONTEXT,
            ImageSource::Path("imgs/state2.png".to_owned())
        )),
        json!({
            "event": "setImage",
            "context": CONTEXT,
            "payload": { "image": "imgs/state2.png" }
        })
    );
}

#[test]
fn set_image_base64_wraps_data_uris_the_app_accepted() {
    assert_eq!(
        wire(&Outbound::set_image(
            CONTEXT,
            ImageSource::png_base64("iVBORw0KGgo=")
        )),
        json!({
            "event": "setImage",
            "context": CONTEXT,
            "payload": { "image": "data:image/png;base64,iVBORw0KGgo=" }
        })
    );
    assert_eq!(
        wire(&Outbound::set_image(
            CONTEXT,
            ImageSource::svg_base64("PHN2Zz48L3N2Zz4=")
        )),
        json!({
            "event": "setImage",
            "context": CONTEXT,
            "payload": { "image": "data:image/svg+xml;base64,PHN2Zz48L3N2Zz4=" }
        })
    );
}

#[test]
fn set_image_clear_serialises_to_null() {
    assert_eq!(
        wire(&Outbound::set_image(CONTEXT, ImageSource::Clear)),
        json!({ "event": "setImage", "context": CONTEXT, "payload": { "image": null } })
    );
    assert_eq!(
        Outbound::set_image(CONTEXT, ImageSource::Clear)
            .to_json()
            .expect("serialises"),
        format!(r#"{{"event":"setImage","context":"{CONTEXT}","payload":{{"image":null}}}}"#)
    );
}

#[test]
fn set_image_optional_fields_are_omitted_unless_set() {
    assert_eq!(
        wire(&Outbound::set_image_for_state(
            CONTEXT,
            ImageSource::Path("imgs/state1".to_owned()),
            1
        )),
        json!({
            "event": "setImage",
            "context": CONTEXT,
            "payload": { "image": "imgs/state1", "state": 1 }
        })
    );

    let targeted = Outbound::SetImage {
        context: CONTEXT.to_owned(),
        payload: SetImagePayload {
            image: ImageSource::Path("imgs/state1".to_owned()),
            target: Some(Target::HardwareOnly),
            state: None,
        },
    };
    assert_eq!(
        wire(&targeted),
        json!({
            "event": "setImage",
            "context": CONTEXT,
            "payload": { "image": "imgs/state1", "target": 1 }
        })
    );
}

#[test]
fn set_title_matches_the_captured_probe_payload() {
    assert_eq!(
        wire(&Outbound::set_title(CONTEXT, "4 relnoext")),
        json!({ "event": "setTitle", "context": CONTEXT, "payload": { "title": "4 relnoext" } })
    );
}

#[test]
fn clear_title_sends_an_explicit_null() {
    assert_eq!(
        wire(&Outbound::clear_title(CONTEXT)),
        json!({ "event": "setTitle", "context": CONTEXT, "payload": { "title": null } })
    );
}

#[test]
fn set_title_carries_target_and_state_when_given() {
    let command = Outbound::SetTitle {
        context: CONTEXT.to_owned(),
        payload: SetTitlePayload {
            title: Some("QT".to_owned()),
            target: Some(Target::SoftwareOnly),
            state: Some(0),
        },
    };
    assert_eq!(
        wire(&command),
        json!({
            "event": "setTitle",
            "context": CONTEXT,
            "payload": { "title": "QT", "target": 2, "state": 0 }
        })
    );
}

#[test]
fn log_message_matches_the_captured_probe_payload() {
    assert_eq!(
        wire(&Outbound::log_message("sd-spike connected")),
        json!({ "event": "logMessage", "payload": { "message": "sd-spike connected" } })
    );
}

#[test]
fn show_ok_and_show_alert_carry_only_a_context() {
    assert_eq!(
        wire(&Outbound::show_ok(CONTEXT)),
        json!({ "event": "showOk", "context": CONTEXT })
    );
    assert_eq!(
        wire(&Outbound::show_alert(CONTEXT)),
        json!({ "event": "showAlert", "context": CONTEXT })
    );
}

#[test]
fn set_feedback_carries_an_opaque_layout_item_map() {
    let command = Outbound::SetFeedback {
        context: CONTEXT.to_owned(),
        payload: json!({ "value": "78%", "h2": 78 }),
    };
    assert_eq!(
        wire(&command),
        json!({
            "event": "setFeedback",
            "context": CONTEXT,
            "payload": { "value": "78%", "h2": 78 }
        })
    );
}

#[test]
fn set_feedback_layout_names_a_layout() {
    let command = Outbound::SetFeedbackLayout {
        context: CONTEXT.to_owned(),
        payload: SetFeedbackLayoutPayload {
            layout: "layouts/gauge.json".to_owned(),
        },
    };
    assert_eq!(
        wire(&command),
        json!({
            "event": "setFeedbackLayout",
            "context": CONTEXT,
            "payload": { "layout": "layouts/gauge.json" }
        })
    );
}

#[test]
fn settings_commands_carry_an_opaque_blob() {
    let per_key = Outbound::SetSettings {
        context: CONTEXT.to_owned(),
        payload: json!({ "action_name": "v_toggle_landing_system" }),
    };
    assert_eq!(
        wire(&per_key),
        json!({
            "event": "setSettings",
            "context": CONTEXT,
            "payload": { "action_name": "v_toggle_landing_system" }
        })
    );

    let global = Outbound::SetGlobalSettings {
        context: "com.cloudimperiumgames.stardeck".to_owned(),
        payload: json!({ "host": "127.0.0.1", "port": 50051 }),
    };
    assert_eq!(
        wire(&global),
        json!({
            "event": "setGlobalSettings",
            "context": "com.cloudimperiumgames.stardeck",
            "payload": { "host": "127.0.0.1", "port": 50051 }
        })
    );

    let get = Outbound::GetGlobalSettings {
        context: "com.cloudimperiumgames.stardeck".to_owned(),
        id: "startup".to_owned(),
    };
    assert_eq!(
        wire(&get),
        json!({
            "event": "getGlobalSettings",
            "context": "com.cloudimperiumgames.stardeck",
            "id": "startup"
        })
    );
}

#[test]
fn send_to_property_inspector_carries_action_and_context() {
    let command = Outbound::SendToPropertyInspector {
        action: "com.cloudimperiumgames.stardeck.trigger".to_owned(),
        context: CONTEXT.to_owned(),
        payload: json!({ "actions": ["v_toggle_landing_system"] }),
    };
    assert_eq!(
        wire(&command),
        json!({
            "event": "sendToPropertyInspector",
            "action": "com.cloudimperiumgames.stardeck.trigger",
            "context": CONTEXT,
            "payload": { "actions": ["v_toggle_landing_system"] }
        })
    );
}

#[test]
fn switch_to_profile_targets_a_device_and_may_omit_the_page() {
    let no_page = Outbound::SwitchToProfile {
        context: "com.cloudimperiumgames.stardeck".to_owned(),
        device: "3d9ce4375d551ebd0630ab716161f1f2".to_owned(),
        payload: SwitchToProfilePayload {
            profile: "SC Pilot (SD+)".to_owned(),
            page: None,
        },
    };
    assert_eq!(
        wire(&no_page),
        json!({
            "event": "switchToProfile",
            "context": "com.cloudimperiumgames.stardeck",
            "device": "3d9ce4375d551ebd0630ab716161f1f2",
            "payload": { "profile": "SC Pilot (SD+)" }
        })
    );

    let paged = Outbound::SwitchToProfile {
        context: "com.cloudimperiumgames.stardeck".to_owned(),
        device: "3d9ce4375d551ebd0630ab716161f1f2".to_owned(),
        payload: SwitchToProfilePayload {
            profile: "SC Pilot (SD+)".to_owned(),
            page: Some(1),
        },
    };
    assert_eq!(
        wire(&paged),
        json!({
            "event": "switchToProfile",
            "context": "com.cloudimperiumgames.stardeck",
            "device": "3d9ce4375d551ebd0630ab716161f1f2",
            "payload": { "profile": "SC Pilot (SD+)", "page": 1 }
        })
    );
}

#[test]
fn open_url_has_no_context() {
    assert_eq!(
        wire(&Outbound::open_url("https://robertsspaceindustries.com")),
        json!({
            "event": "openUrl",
            "payload": { "url": "https://robertsspaceindustries.com" }
        })
    );
}

#[test]
fn payload_structs_are_constructible_without_the_helpers() {
    let state = Outbound::SetState {
        context: CONTEXT.to_owned(),
        payload: SetStatePayload { state: 4 },
    };
    assert_eq!(
        wire(&state),
        json!({ "event": "setState", "context": CONTEXT, "payload": { "state": 4 } })
    );

    let log = Outbound::LogMessage {
        payload: LogMessagePayload {
            message: "hello".to_owned(),
        },
    };
    assert_eq!(
        wire(&log),
        json!({ "event": "logMessage", "payload": { "message": "hello" } })
    );

    let url = Outbound::OpenUrl {
        payload: OpenUrlPayload {
            url: "https://example.invalid".to_owned(),
        },
    };
    assert_eq!(
        wire(&url),
        json!({ "event": "openUrl", "payload": { "url": "https://example.invalid" } })
    );
}
