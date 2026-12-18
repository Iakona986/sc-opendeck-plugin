use std::path::Path;

use sd_protocol::{ArgsError, DeviceType, PluginArgs};

const PORT: &str = "28196";
const UUID: &str = "9ebe431ce57b058358cd831ed1c36d3b";
const INFO: &str = r#"{"application":{"platform":"windows"}}"#;

fn argv(items: &[&str]) -> Vec<String> {
    items.iter().map(|item| (*item).to_owned()).collect()
}

fn captured_info() -> String {
    let path = Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("tests/fixtures/captured/registration_info.json");
    std::fs::read_to_string(&path)
        .unwrap_or_else(|err| panic!("reading fixture {}: {err}", path.display()))
}

#[test]
fn parses_the_documented_argument_order() {
    let args = PluginArgs::from_args(argv(&[
        "-port",
        PORT,
        "-pluginUUID",
        UUID,
        "-registerEvent",
        "registerPlugin",
        "-info",
        INFO,
    ]))
    .expect("documented order parses");

    assert_eq!(
        args,
        PluginArgs {
            port: 28196,
            plugin_uuid: UUID.to_owned(),
            register_event: "registerPlugin".to_owned(),
            info: INFO.to_owned(),
        }
    );
}

#[test]
fn parses_arguments_in_any_order() {
    let args = PluginArgs::from_args(argv(&[
        "-info",
        INFO,
        "-registerEvent",
        "registerPlugin",
        "-port",
        PORT,
        "-pluginUUID",
        UUID,
    ]))
    .expect("out-of-order parses");

    assert_eq!(args.port, 28196);
    assert_eq!(args.plugin_uuid, UUID);
    assert_eq!(args.register_event, "registerPlugin");
    assert_eq!(args.info, INFO);
}

#[test]
fn unknown_flags_are_ignored_and_reported() {
    let (args, extras) = PluginArgs::from_args_reporting_extras(argv(&[
        "--verbose",
        "-port",
        PORT,
        "-pluginUUID",
        UUID,
        "-registerEvent",
        "registerPlugin",
        "-info",
        INFO,
        "-somethingNew",
    ]))
    .expect("unknown flags must not fail the parse");

    assert_eq!(args.port, 28196);
    assert_eq!(
        extras,
        vec!["--verbose".to_owned(), "-somethingNew".to_owned()]
    );
}

#[test]
fn a_missing_argument_names_itself() {
    let err = PluginArgs::from_args(argv(&["-port", PORT, "-registerEvent", "registerPlugin"]))
        .expect_err("pluginUUID and info are missing");

    assert!(
        matches!(err, ArgsError::Missing("pluginUUID")),
        "unexpected error: {err}"
    );
    assert_eq!(err.to_string(), "missing required argument -pluginUUID");
}

#[test]
fn a_missing_port_is_reported_before_anything_else() {
    let err = PluginArgs::from_args(argv(&["-pluginUUID", UUID])).expect_err("port is missing");
    assert!(matches!(err, ArgsError::Missing("port")), "got {err}");
}

#[test]
fn a_flag_without_a_value_is_an_error_not_a_panic() {
    let err = PluginArgs::from_args(argv(&[
        "-pluginUUID",
        UUID,
        "-registerEvent",
        "registerPlugin",
        "-info",
        INFO,
        "-port",
    ]))
    .expect_err("-port has no value");

    assert_eq!(err.to_string(), "argument -port is missing its value");
}

#[test]
fn a_non_numeric_port_is_rejected() {
    let err = PluginArgs::from_args(argv(&[
        "-port",
        "not-a-port",
        "-pluginUUID",
        UUID,
        "-registerEvent",
        "registerPlugin",
        "-info",
        INFO,
    ]))
    .expect_err("port must be numeric");

    assert!(matches!(err, ArgsError::Port { .. }), "got {err}");
    assert!(err.to_string().contains("not-a-port"), "got {err}");
}

#[test]
fn empty_arguments_fail_cleanly() {
    let err = PluginArgs::from_args(Vec::new()).expect_err("nothing to parse");
    assert!(matches!(err, ArgsError::Missing("port")), "got {err}");
}

#[test]
fn the_registration_frame_matches_the_captured_handshake() {
    let args = PluginArgs {
        port: 28196,
        plugin_uuid: UUID.to_owned(),
        register_event: "registerPlugin".to_owned(),
        info: INFO.to_owned(),
    };

    assert_eq!(args.url(), "ws://127.0.0.1:28196");
    assert_eq!(
        args.registration_frame(),
        format!(r#"{{"event":"registerPlugin","uuid":"{UUID}"}}"#)
    );
}

#[test]
fn parses_the_captured_registration_info() {
    let args = PluginArgs {
        port: 28196,
        plugin_uuid: UUID.to_owned(),
        register_event: "registerPlugin".to_owned(),
        info: captured_info(),
    };
    let info = args.parse_info().expect("captured -info parses");

    assert_eq!(info.application.platform, "windows");
    assert_eq!(
        info.application.platform_version.as_deref(),
        Some("10.0.26200")
    );
    assert_eq!(info.application.version.as_deref(), Some("7.0.3.22071"));
    assert_eq!(info.application.language.as_deref(), Some("en"));
    assert_eq!(info.application.font.as_deref(), Some("Segoe UI"));
    assert_eq!(info.device_pixel_ratio, Some(1));

    assert_eq!(info.devices.len(), 1);
    let device = &info.devices[0];
    assert_eq!(
        device.id.as_deref(),
        Some("3d9ce4375d551ebd0630ab716161f1f2")
    );
    assert_eq!(device.name, "Stream Deck +");
    assert_eq!(device.size.columns, 4);
    assert_eq!(device.size.rows, 2);
    assert_eq!(device.device_type, DeviceType::STREAM_DECK_PLUS);
    assert_eq!(device.device_type.to_string(), "Stream Deck +");

    assert_eq!(info.colors.highlight_color.as_deref(), Some("#0078FFFF"));
    assert_eq!(
        info.colors.button_pressed_text_color.as_deref(),
        Some("#969696FF")
    );
    assert!(
        info.colors.other.is_empty(),
        "the captured palette has no fields beyond the five modelled ones: {:?}",
        info.colors.other
    );

    let plugin = info.plugin.as_ref().expect("-info echoes our manifest");
    assert_eq!(plugin.uuid, "com.cig.spike");
    assert_eq!(plugin.version, "1.0.0.0");

    assert!(info.device("3d9ce4375d551ebd0630ab716161f1f2").is_some());
    assert!(info.device("nope").is_none());
}

#[test]
fn a_partial_info_still_parses() {
    let args = PluginArgs {
        port: 1,
        plugin_uuid: "MOCKPLUGINUUID".to_owned(),
        register_event: "registerPlugin".to_owned(),
        info: r#"{"application":{"platform":"windows","version":"6.9.0"}}"#.to_owned(),
    };
    let info = args.parse_info().expect("partial -info parses");

    assert_eq!(info.application.platform, "windows");
    assert_eq!(info.application.version.as_deref(), Some("6.9.0"));
    assert!(info.devices.is_empty());
    assert_eq!(info.device_pixel_ratio, None);
    assert_eq!(info.plugin, None);
}

#[test]
fn a_malformed_info_is_an_error_the_caller_can_survive() {
    let args = PluginArgs {
        port: 1,
        plugin_uuid: UUID.to_owned(),
        register_event: "registerPlugin".to_owned(),
        info: "{not json".to_owned(),
    };

    let err = args.parse_info().expect_err("malformed -info");
    assert!(matches!(err, ArgsError::Info { .. }), "got {err}");
    assert_eq!(args.info, "{not json");
}
