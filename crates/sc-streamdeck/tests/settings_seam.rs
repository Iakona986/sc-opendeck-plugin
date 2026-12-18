use std::collections::{BTreeMap, BTreeSet};
use std::path::{Path, PathBuf};

use sc_streamdeck::keys::annunciator;
use sc_streamdeck::outbound::DrainClass;
use sc_streamdeck::settings::{self, ACTION_SETTINGS, GLOBAL_SETTINGS};
use sc_streamdeck::tick::{FlashPhase, RenderContext};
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

fn attribute_values(text: &str, attribute: &str) -> BTreeSet<String> {
    let needle = format!("{attribute}=\"");
    text.match_indices(&needle)
        .filter_map(|(at, _)| {
            let rest = &text[at + needle.len()..];
            rest.find('"').map(|end| rest[..end].to_owned())
        })
        .collect()
}

fn sections_of_pi_html() -> BTreeMap<String, BTreeSet<String>> {
    const OPEN: &str = "<section data-action=\"";
    let html = read("propertyinspector/pi.html");

    let mut sections = BTreeMap::new();
    for (at, _) in html.match_indices(OPEN) {
        let rest = &html[at + OPEN.len()..];
        let (action, rest) = rest.split_once('"').expect("an unterminated data-action");
        let body = rest.split_once("</section>").map_or(rest, |(body, _)| body);
        let previous = sections.insert(action.to_owned(), attribute_values(body, "data-setting"));
        assert!(previous.is_none(), "pi.html has two sections for {action}");
    }
    assert!(!sections.is_empty(), "pi.html has no per-action sections");
    sections
}

fn manifest_actions() -> BTreeSet<String> {
    let manifest: Value = serde_json::from_str(&read("manifest.json")).expect("manifest.json");
    manifest["Actions"]
        .as_array()
        .expect("the manifest declares an Actions array")
        .iter()
        .map(|action| {
            action["UUID"]
                .as_str()
                .expect("every action declares a UUID")
                .to_owned()
        })
        .collect()
}

fn sample_of(key: &settings::SettingKey) -> Value {
    serde_json::from_str(key.sample)
        .unwrap_or_else(|error| panic!("{}'s sample is not JSON: {error}", key.name))
}

#[test]
fn the_table_covers_every_action_the_manifest_declares() {
    let listed: BTreeSet<String> = ACTION_SETTINGS
        .iter()
        .map(|action| action.action.to_owned())
        .collect();
    assert_eq!(listed.len(), ACTION_SETTINGS.len(), "a duplicated action");
    assert_eq!(
        listed,
        manifest_actions(),
        "settings::ACTION_SETTINGS and manifest.json disagree on which action types exist — a new \
         key type has to declare what its Property Inspector writes"
    );
}

#[test]
fn every_picker_writes_the_setting_its_action_reads() {
    let sections = sections_of_pi_html();

    for action in ACTION_SETTINGS {
        let written = sections
            .get(action.action)
            .unwrap_or_else(|| panic!("pi.html has no section for {}", action.action));
        let expected: BTreeSet<String> =
            action.keys.iter().map(|key| key.name.to_owned()).collect();

        assert_eq!(
            written, &expected,
            "{}: pi.html writes {written:?} but the plugin reads {expected:?}",
            action.action
        );
    }
}

#[test]
fn every_reader_finds_the_value_the_picker_saved() {
    for action in ACTION_SETTINGS {
        for key in action.keys {
            let Some(read) = key.read else {
                continue;
            };
            let saved = Value::Object(Map::from_iter([(key.name.to_owned(), sample_of(key))]));
            assert!(
                read(&saved),
                "{}: nothing reads {saved} — the reader is looking for a key the Property \
                 Inspector does not write",
                action.action
            );
        }
    }
}

#[test]
fn a_reader_is_bound_to_its_own_setting_and_no_other() {
    let elsewhere: BTreeMap<&str, Value> = ACTION_SETTINGS
        .iter()
        .flat_map(|action| action.keys)
        .map(|key| (key.name, sample_of(key)))
        .collect();

    for action in ACTION_SETTINGS {
        for key in action.keys {
            let Some(read) = key.read else {
                continue;
            };
            let decoys: Map<String, Value> = elsewhere
                .iter()
                .filter(|(name, _)| **name != key.name)
                .map(|(name, value)| ((*name).to_owned(), value.clone()))
                .collect();
            assert!(
                !decoys.is_empty(),
                "the table has only one setting; the negative control proves nothing"
            );
            assert!(
                !read(&Value::Object(decoys.clone())),
                "{}: {} was read out of {:?}, so the reader is not bound to {}",
                action.action,
                key.name,
                Value::Object(decoys),
                key.name
            );
        }
    }
}

#[test]
fn an_unconfigured_key_reads_as_unconfigured() {
    for action in ACTION_SETTINGS {
        for key in action.keys {
            if let Some(read) = key.read {
                assert!(
                    !read(&Value::Object(Map::new())),
                    "{}: {} reads something out of an empty settings object",
                    action.action,
                    key.name
                );
            }
        }
    }
}

#[test]
fn every_annunciator_option_resolves_to_art_on_disk() {
    let js = read("propertyinspector/fields.js");
    let pi = read("propertyinspector/pi.js");

    let offered: Vec<String> = pi
        .lines()
        .filter_map(|line| line.trim().strip_prefix("{ id: '"))
        .filter_map(|rest| rest.split('\'').next().map(str::to_owned))
        .collect();
    assert_eq!(
        offered.len(),
        annunciator::SYSTEMS.len(),
        "the panel has ten lamps; pi.js offers {offered:?}"
    );

    for id in &offered {
        assert!(
            js.contains(&format!("\"id\":\"{id}\"")),
            "{id} is offered by the annunciator picker but is not a catalog field"
        );

        let saved = Value::Object(Map::from_iter([(
            settings::FIELD_ID.to_owned(),
            Value::String(id.clone()),
        )]));
        let system = settings::annunciator_system(&saved)
            .unwrap_or_else(|| panic!("{id} does not read back as a system"));
        assert!(
            sc_field_catalog::field(&format!("{}{system}", annunciator::FIELD_PREFIX)).is_some(),
            "{id} reads back as {system}, which is not a catalog lamp"
        );

        let key = sc_streamdeck::keys::KeyInstance::new(
            sc_streamdeck::keys::ANNUNCIATOR,
            "DEVICE0",
            saved,
        );
        let context = RenderContext {
            frame: None,
            phase: FlashPhase::at(0),
            stale: false,
            live: true,
            dead: false,
            tick: 0,
            must_draw: false,
        };
        let update = sc_streamdeck::keys::annunciator::render("KEY", &key, &context, |_| false)
            .unwrap_or_else(|| panic!("{id} paints nothing"));
        assert_eq!(update.class, DrainClass::Flash);
        assert!(
            bundle().join(&update.digest).is_file(),
            "{id} paints {}, which is not in the bundle",
            update.digest
        );
    }
}

fn global_sample(key: &settings::GlobalKey) -> Value {
    serde_json::from_str(key.sample)
        .unwrap_or_else(|error| panic!("{}'s sample is not JSON: {error}", key.name))
}

/// A constant pi.js spells in JSON so that this file can read it.
fn js_constant(js: &str, name: &str) -> Value {
    let marker = format!("const {name} = ");
    let start = js
        .find(&marker)
        .unwrap_or_else(|| panic!("pi.js has no `{marker}`"))
        + marker.len();
    let rest = &js[start..];
    let end = rest
        .find(';')
        .unwrap_or_else(|| panic!("pi.js's {name} never ends"));
    serde_json::from_str(&rest[..end])
        .unwrap_or_else(|error| panic!("pi.js's {name} is not JSON: {error}"))
}

#[test]
fn every_global_key_is_listed_once() {
    let names: BTreeSet<&str> = GLOBAL_SETTINGS.iter().map(|key| key.name).collect();
    assert_eq!(
        names.len(),
        GLOBAL_SETTINGS.len(),
        "a duplicated global key"
    );
}

#[test]
fn the_inspector_writes_exactly_the_globals_it_shows() {
    let written = attribute_values(&read("propertyinspector/pi.html"), "data-global");
    let shown: BTreeSet<String> = GLOBAL_SETTINGS
        .iter()
        .filter(|key| key.in_inspector)
        .map(|key| key.name.to_owned())
        .collect();
    let missing: Vec<&String> = shown.difference(&written).collect();
    let unread: Vec<&String> = written.difference(&shown).collect();
    assert!(
        missing.is_empty() && unread.is_empty(),
        "pi.html has no control for {missing:?}; pi.html writes {unread:?}, which \
         settings::GLOBAL_SETTINGS does not list as shown"
    );
}

#[test]
fn every_global_reader_finds_its_sample_without_complaint() {
    for key in GLOBAL_SETTINGS {
        let saved = Value::Object(Map::from_iter([(key.name.to_owned(), global_sample(key))]));
        assert!(
            (key.read)(&saved),
            "{}: {saved} reads as the defaults, so nothing reads this key",
            key.name
        );
        assert!(
            !(key.read)(&Value::Object(Map::new())),
            "{}: an empty object reads as set",
            key.name
        );
        let (_, complaints) = settings::GlobalSettings::parse(&saved);
        assert!(complaints.is_empty(), "{}: {complaints:?}", key.name);
    }
}

#[test]
fn reset_writes_the_plugin_s_own_default_for_every_auto_switch_key() {
    let defaults = js_constant(&read("propertyinspector/pi.js"), "AUTO_SWITCH_DEFAULTS");
    let (parsed, complaints) = settings::GlobalSettings::parse(&defaults);
    assert!(complaints.is_empty(), "{complaints:?}");
    assert_eq!(parsed, settings::GlobalSettings::default());

    let written: BTreeSet<&str> = defaults
        .as_object()
        .expect("AUTO_SWITCH_DEFAULTS is an object")
        .keys()
        .map(String::as_str)
        .collect();
    let expected: BTreeSet<&str> = GLOBAL_SETTINGS
        .iter()
        .map(|key| key.name)
        .filter(|name| {
            (name.starts_with("profile_") && *name != settings::PROFILE_FLIGHT_WHEN)
                || *name == settings::AUTO_PROFILE_SWITCH
        })
        .collect();
    assert_eq!(written, expected);
}

#[test]
fn every_terrain_key_is_in_the_inspector_the_table_and_the_reset_with_equal_defaults() {
    let defaults = js_constant(&read("propertyinspector/pi.js"), "TERRAIN_DEFAULTS");
    let (parsed, complaints) = settings::GlobalSettings::parse(&defaults);
    assert!(complaints.is_empty(), "{complaints:?}");
    assert_eq!(parsed.terrain, settings::TerrainConfig::default());

    let html = read("propertyinspector/pi.html");
    let written: BTreeSet<&str> = defaults
        .as_object()
        .expect("TERRAIN_DEFAULTS is an object")
        .keys()
        .map(String::as_str)
        .collect();
    let listed: BTreeSet<&str> = GLOBAL_SETTINGS
        .iter()
        .map(|key| key.name)
        .filter(|name| name.starts_with("terrain_"))
        .collect();
    assert_eq!(written, listed);
    for name in listed {
        assert!(
            html.contains(&format!(r#"data-global="{name}""#)),
            "pi.html has no control for {name}"
        );
    }
}

#[test]
fn every_terrain_when_option_reads_as_its_own_distinct_value() {
    let html = read("propertyinspector/pi.html");
    let start = html
        .find(r#"data-global="terrain_when""#)
        .expect("pi.html has the terrain_when select");
    let select = &html[start
        ..html[start..]
            .find("</select>")
            .map(|end| start + end)
            .expect("select closes")];
    let values: Vec<&str> = select
        .split(r#"<option value=""#)
        .skip(1)
        .map(|part| part.split('"').next().expect("option value"))
        .collect();
    assert!(!values.is_empty());
    let read: std::collections::HashSet<_> = values
        .iter()
        .map(|value| {
            settings::TerrainConfig::parse(&serde_json::json!({ "terrain_when": value })).when
        })
        .collect();
    assert_eq!(
        read.len(),
        values.len(),
        "{values:?} do not all read as distinct values"
    );
}

#[test]
fn every_theme_key_is_in_the_inspector_the_table_and_the_reset_with_equal_defaults() {
    let defaults = js_constant(&read("propertyinspector/pi.js"), "THEME_DEFAULTS");
    let (parsed, complaints) = settings::GlobalSettings::parse(&defaults);
    assert!(complaints.is_empty(), "{complaints:?}");
    assert_eq!(parsed.theme, sc_streamdeck::style::Theme::default());

    let html = read("propertyinspector/pi.html");
    let written: BTreeSet<&str> = defaults
        .as_object()
        .expect("THEME_DEFAULTS is an object")
        .keys()
        .map(String::as_str)
        .collect();
    let listed: BTreeSet<&str> = GLOBAL_SETTINGS
        .iter()
        .map(|key| key.name)
        .filter(|name| name.starts_with("theme_"))
        .collect();
    let roles: BTreeSet<&str> = sc_streamdeck::style::Role::ALL
        .iter()
        .map(|role| role.setting())
        .collect();
    assert_eq!(written, roles);
    assert_eq!(listed, roles);
    for name in roles {
        assert!(
            html.contains(&format!(r#"data-global="{name}""#)),
            "pi.html has no control for {name}"
        );
    }
}

#[test]
fn the_page_rows_offer_the_shipped_page_names() {
    let names = js_constant(&read("propertyinspector/pi.js"), "PAGE_NAMES");
    let shipped: Vec<Value> = sc_streamdeck::profiles::PAGE_ORDER
        .iter()
        .map(|name| Value::from(*name))
        .collect();
    assert_eq!(names, Value::Array(shipped));
}

#[test]
fn the_decks_list_names_every_deck_this_build_ships_a_profile_for() {
    let kinds = js_constant(&read("propertyinspector/pi.js"), "DECK_KINDS");
    for profile in sc_streamdeck::profiles::DECK_PROFILES {
        assert!(
            kinds.get(profile.device_type.to_string()).is_some(),
            "pi.js's DECK_KINDS has no name for {} (device type {})",
            profile.name,
            profile.device_type
        );
    }
}
