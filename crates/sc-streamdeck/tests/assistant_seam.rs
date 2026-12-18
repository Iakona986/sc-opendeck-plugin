//! The generated assistant schemas agree with what the plugin reads.

use std::collections::BTreeSet;
use std::path::{Path, PathBuf};

use sc_streamdeck::settings::{ActionSettings, SettingKey, ACTION_SETTINGS};
use sc_streamdeck::style::Role;
use serde_json::{Map, Value};

fn bundle() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../..")
        .join(sc_streamdeck::BUNDLE_DIR)
}

fn read(relative: &str) -> String {
    let path = bundle().join(relative);
    std::fs::read_to_string(&path)
        .unwrap_or_else(|error| panic!("reading {}: {error}", path.display()))
}

fn manifest_actions() -> Vec<Value> {
    let manifest: Value = serde_json::from_str(&read("manifest.json")).expect("manifest.json");
    manifest["Actions"]
        .as_array()
        .expect("the manifest declares an Actions array")
        .clone()
}

fn uuid_of(action: &Value) -> &str {
    action["UUID"].as_str().expect("every action has a UUID")
}

fn schema_of(action: &Value) -> Value {
    let path = action["SettingsSchema"]
        .as_str()
        .unwrap_or_else(|| panic!("{} has no SettingsSchema", uuid_of(action)));
    serde_json::from_str(&read(path)).unwrap_or_else(|error| panic!("{path}: {error}"))
}

fn settings_of(uuid: &str) -> &'static ActionSettings {
    ACTION_SETTINGS
        .iter()
        .find(|action| action.action == uuid)
        .unwrap_or_else(|| panic!("settings::ACTION_SETTINGS has no entry for {uuid}"))
}

fn sample_of(key: &SettingKey) -> Value {
    serde_json::from_str(key.sample)
        .unwrap_or_else(|error| panic!("{}'s sample is not JSON: {error}", key.name))
}

/// Every (action, property name, property schema, reader's key) the schemas declare.
fn properties() -> Vec<(String, String, Value, Option<&'static SettingKey>)> {
    let mut all = Vec::new();
    for action in manifest_actions() {
        let uuid = uuid_of(&action).to_owned();
        let settings = settings_of(&uuid);
        let schema = schema_of(&action);
        let props = schema["properties"]
            .as_object()
            .unwrap_or_else(|| panic!("{uuid}: the schema has no properties object"));
        for (name, property) in props {
            let key = settings.keys.iter().find(|key| key.name == name);
            all.push((uuid.clone(), name.clone(), property.clone(), key));
        }
    }
    all
}

fn is_colour(property: &Value) -> bool {
    property.get("anyOf").is_some()
}

fn role_enum(property: &Value) -> Vec<String> {
    property["anyOf"]
        .as_array()
        .and_then(|branches| branches.iter().find_map(|branch| branch.get("enum")))
        .and_then(Value::as_array)
        .unwrap_or_else(|| panic!("a colour without a role enum: {property}"))
        .iter()
        .map(|role| role.as_str().expect("a role is a string").to_owned())
        .collect()
}

fn saved(name: &str, value: Value) -> Value {
    Value::Object(Map::from_iter([(name.to_owned(), value)]))
}

#[test]
fn every_schema_property_is_a_setting_its_action_reads() {
    let all = properties();
    assert!(!all.is_empty());
    for (uuid, name, _, key) in all {
        assert!(
            key.is_some(),
            "{uuid}: the schema offers {name}, which ACTION_SETTINGS does not list for it"
        );
    }
}

#[test]
fn every_schema_type_matches_the_reader_s_sample() {
    for (uuid, name, property, key) in properties() {
        let key = key.unwrap_or_else(|| panic!("{uuid}: {name} is not a setting"));
        let declared = property["type"]
            .as_str()
            .unwrap_or_else(|| panic!("{uuid}: {name} declares no type"));
        let accepted: &[&str] = match sample_of(key) {
            Value::Bool(_) => &["boolean"],
            Value::Number(number) if number.is_f64() => &["number"],
            Value::Number(_) => &["integer", "number"],
            Value::String(_) => &["string"],
            other => panic!("{uuid}: {name}'s sample {other} has no schema type"),
        };
        assert!(
            accepted.contains(&declared),
            "{uuid}: {name} is {declared} in the schema but the reader's sample is {}",
            key.sample
        );
    }
}

/// Readers that parse the option as their own default: `none` for the gauge look, `glass` for the
/// settings table's dial reader, though these dials default to Phosphor in the Property Inspector.
const READS_LIKE_UNSET: &[(&str, &str, &str)] = &[
    ("org.sc-opendeck.plugin.gauge", "visual", "none"),
    (
        "org.sc-opendeck.plugin.encoder-navigation",
        "instr_style",
        "glass",
    ),
    (
        "org.sc-opendeck.plugin.encoder-game",
        "instr_style",
        "glass",
    ),
    (
        "org.sc-opendeck.plugin.encoder-mission",
        "instr_style",
        "glass",
    ),
    (
        "org.sc-opendeck.plugin.encoder-pilot",
        "instr_style",
        "glass",
    ),
];

#[test]
fn every_picker_value_is_one_the_reader_accepts() {
    let mut checked = 0;
    let mut misses = Vec::new();
    for (uuid, name, property, key) in properties() {
        let Some(options) = property.get("oneOf").and_then(Value::as_array) else {
            continue;
        };
        let Some(read) = key.and_then(|key| key.read) else {
            continue;
        };
        for option in options {
            let value = &option["const"];
            if READS_LIKE_UNSET.contains(&(
                uuid.as_str(),
                name.as_str(),
                value.as_str().unwrap_or(""),
            )) {
                continue;
            }
            if !read(&saved(&name, value.clone())) {
                misses.push(format!("{uuid}: {name} = {value}"));
            }
            checked += 1;
        }
    }
    assert!(
        misses.is_empty(),
        "the schema offers values the plugin reads as unset: {misses:?}"
    );
    assert!(checked > 0, "no picker value was checked");
}

#[test]
fn a_colour_accepts_a_hex_and_every_role() {
    let mut checked = 0;
    for (uuid, name, property, key) in properties() {
        if !is_colour(&property) {
            continue;
        }
        if let Some(read) = key.and_then(|key| key.read) {
            assert!(
                read(&saved(&name, Value::from("#123456"))),
                "{uuid}: {name} does not read a hex colour"
            );
        }
        for role in role_enum(&property) {
            let bare = role
                .strip_prefix("role:")
                .unwrap_or_else(|| panic!("{uuid}: {name} offers {role}, not a role:<name>"));
            assert!(
                Role::from_name(bare).is_some(),
                "{uuid}: {name} offers {role}, which the plugin does not know"
            );
        }
        checked += 1;
    }
    assert!(checked > 0, "no colour property was checked");
}

#[test]
fn the_colour_roles_are_the_plugin_s_roles() {
    let expected: Vec<String> = Role::ALL
        .iter()
        .map(|role| format!("role:{}", role.name()))
        .collect();
    for (uuid, name, property, _) in properties() {
        if is_colour(&property) {
            assert_eq!(
                role_enum(&property),
                expected,
                "{uuid}: {name}'s roles are not the plugin's"
            );
        }
    }
}

#[test]
fn every_manifest_action_has_a_schema_and_a_description() {
    let mut seen = BTreeSet::new();
    for action in manifest_actions() {
        let uuid = uuid_of(&action);
        for field in ["SettingsSchema", "Description"] {
            let path = action[field]
                .as_str()
                .unwrap_or_else(|| panic!("{uuid} has no {field}"));
            assert!(
                path.starts_with("assistant/"),
                "{uuid}: {field} is {path}, outside assistant/"
            );
            assert!(
                bundle().join(path).is_file(),
                "{uuid}: {field} names {path}, which is not in the bundle"
            );
            assert!(
                seen.insert(path.to_owned()),
                "{path} is shared by two actions"
            );
        }
    }
}
