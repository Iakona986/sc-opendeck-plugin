//! Builds `manifest.json`: the plugin's action types and bundled profiles. `Version` must be four-part.

use anyhow::{Context as _, Result};
use serde::Serialize;

use crate::catalog::Catalog;

pub const PLUGIN_UUID: &str = "org.sc-opendeck.plugin";

pub const PLUGIN_NAME: &str = "SC OpenDeck";

pub const GAME_EXES: &[&str] = &["StarCitizen.exe", "StarCitizenDev.exe"];

const SDK_VERSION: u8 = 3;

const MINIMUM_SOFTWARE_VERSION: &str = "7.1";

const CATEGORY: &str = PLUGIN_NAME;

const CODE_PATH_WIN: &str = "sc-streamdeck.exe";

const CODE_PATH_LIN: &str = "sc-streamdeck";

const PROPERTY_INSPECTOR: &str = "propertyinspector/pi.html";

#[derive(Clone, Copy)]
enum Controller {
    Keypad,
    Encoder,
}

impl Controller {
    fn as_str(self) -> &'static str {
        match self {
            Controller::Keypad => "Keypad",
            Controller::Encoder => "Encoder",
        }
    }
}

struct EncoderDecl {
    // Unlike image paths, a layout path keeps its extension.
    layout: &'static str,
    stack_color: &'static str,
    push: &'static str,
    rotate: &'static str,
    touch: &'static str,
    long_touch: &'static str,
}

struct KeyType {
    id: &'static str,
    name: &'static str,
    tooltip: &'static str,
    controller: Controller,
    states: &'static [&'static str],
    multi_action: bool,
    show_title: bool,
    encoder: Option<EncoderDecl>,
}

const STATE_TOGGLE_SLOTS: &[&str] = &["Unknown", "Off", "On", "Deploying", "Retracting"];

const ANNUNCIATOR_SLOTS: &[&str] = &[
    "Off",
    "Nominal",
    "Caution",
    "Caution (Flashing)",
    "Warning",
    "Warning (Flashing)",
];

const SINGLE_SLOT: &[&str] = &["Default"];

const KEY_TYPES: &[KeyType] = &[
    KeyType {
        id: "trigger",
        name: "Trigger Action",
        tooltip: "Fire a Star Citizen action, such as toggling the landing gear.",
        controller: Controller::Keypad,
        states: SINGLE_SLOT,
        multi_action: true,
        show_title: true,
        encoder: None,
    },
    KeyType {
        id: "state-toggle",
        name: "State Toggle",
        tooltip: "Fire an action and mirror the resulting ship state back onto the key.",
        controller: Controller::Keypad,
        states: STATE_TOGGLE_SLOTS,
        multi_action: true,
        show_title: true,
        encoder: None,
    },
    KeyType {
        id: "gauge",
        name: "Gauge",
        tooltip: "Display a live telemetry value, such as altitude or fuel.",
        controller: Controller::Keypad,
        states: SINGLE_SLOT,
        multi_action: false,
        show_title: false,
        encoder: None,
    },
    KeyType {
        id: "boost",
        name: "Boost",
        tooltip:
            "Boost in one key: output while it spools, reserves while it runs, red when critical.",
        controller: Controller::Keypad,
        states: SINGLE_SLOT,
        multi_action: false,
        show_title: false,
        encoder: None,
    },
    KeyType {
        id: "master-mode",
        name: "Master Mode",
        tooltip: "The ship's master mode — Navigation, SCM or SMP — and a press to switch.",
        controller: Controller::Keypad,
        states: SINGLE_SLOT,
        multi_action: false,
        show_title: false,
        encoder: None,
    },
    KeyType {
        id: "operator-mode",
        name: "Operator Mode",
        tooltip: "The seat's operator mode — flight, guns, missiles, scanning, mining… — and a press to change it.",
        controller: Controller::Keypad,
        states: SINGLE_SLOT,
        multi_action: false,
        show_title: false,
        encoder: None,
    },
    KeyType {
        id: "quantum-drive",
        name: "Quantum Drive",
        tooltip: "The quantum drive: ready, aligning, travelling or cooling down, with spool, calibration and destination.",
        controller: Controller::Keypad,
        states: SINGLE_SLOT,
        multi_action: false,
        show_title: false,
        encoder: None,
    },
    KeyType {
        id: "navigation",
        name: "Navigation",
        tooltip: "Where you are: the place, its parent and how deep it sits. Press to zoom out a level, hold to come back.",
        controller: Controller::Keypad,
        states: SINGLE_SLOT,
        multi_action: false,
        show_title: false,
        encoder: None,
    },
    KeyType {
        id: "mission",
        name: "Mission",
        tooltip: "The contract you track: objectives done, time left, and a flash when an objective completes.",
        controller: Controller::Keypad,
        states: SINGLE_SLOT,
        multi_action: false,
        show_title: false,
        encoder: None,
    },
    KeyType {
        id: "flight-instrument",
        name: "Flight Instrument",
        tooltip: "One flight instrument (heading, speed, altitude, radar altitude, vertical speed or atmosphere) as digits, a graphic or a lens.",
        controller: Controller::Keypad,
        states: SINGLE_SLOT,
        multi_action: false,
        show_title: false,
        encoder: None,
    },
    KeyType {
        id: "pilot",
        name: "Pilot",
        tooltip: "Your CrimeStat as the game's emblem, or your name with it; an armistice badge where weapons are locked.",
        controller: Controller::Keypad,
        states: SINGLE_SLOT,
        multi_action: false,
        show_title: false,
        encoder: None,
    },
    KeyType {
        id: "ship-status",
        name: "Ship Status",
        tooltip: "One vital of the ship you are seated in: shields, hull, fuel, or all of them, with low and critical warnings.",
        controller: Controller::Keypad,
        states: SINGLE_SLOT,
        multi_action: false,
        show_title: false,
        encoder: None,
    },
    KeyType {
        id: "page-nav",
        name: "Profile Navigation",
        tooltip: "Move between the pages of a StarDeck profile: a tab, home, next, previous or a page key.",
        controller: Controller::Keypad,
        states: SINGLE_SLOT,
        multi_action: false,
        show_title: false,
        encoder: None,
    },
    KeyType {
        id: "annunciator",
        name: "Annunciator",
        tooltip: "Display one of the ten ship annunciator lamps.",
        controller: Controller::Keypad,
        states: ANNUNCIATOR_SLOTS,
        multi_action: false,
        show_title: false,
        encoder: None,
    },
    KeyType {
        id: "status",
        name: "Game",
        tooltip: "Show the telemetry connection state; press to force a reconnect.",
        controller: Controller::Keypad,
        states: SINGLE_SLOT,
        multi_action: false,
        show_title: false,
        encoder: None,
    },
    KeyType {
        id: "encoder-master-mode",
        name: "Master Mode",
        tooltip: "Turn right for NAV, left for SCM; push to cycle.",
        controller: Controller::Encoder,
        states: SINGLE_SLOT,
        multi_action: false,
        show_title: false,
        encoder: Some(EncoderDecl {
            layout: SEGMENT_LAYOUT,
            stack_color: SWITCH_STACK_COLOR,
            push: "Cycle master mode",
            rotate: "Right for NAV, left for SCM",
            touch: "Cycle master mode",
            long_touch: "Nothing",
        }),
    },
    KeyType {
        id: "encoder-instruments",
        name: "Flight Instruments",
        tooltip: "Instruments and readouts on the dial display; turn to switch, or set the turn to act.",
        controller: Controller::Encoder,
        states: SINGLE_SLOT,
        multi_action: false,
        show_title: false,
        encoder: Some(EncoderDecl {
            layout: SEGMENT_LAYOUT,
            stack_color: INSTRUMENTS_STACK_COLOR,
            push: "Next instrument, or what On press sets",
            rotate: "Next instrument, or what Turn sets",
            touch: "Next instrument",
            long_touch: "Back to the starting instrument",
        }),
    },
    KeyType {
        id: "encoder-navigation",
        name: "Navigation",
        tooltip: "Location and quantum travel on the dial display; turn for the other page, push for QT mode.",
        controller: Controller::Encoder,
        states: SINGLE_SLOT,
        multi_action: false,
        show_title: false,
        encoder: Some(EncoderDecl {
            layout: SEGMENT_LAYOUT,
            stack_color: INSTRUMENTS_STACK_COLOR,
            push: "Select quantum mode",
            rotate: "Location or quantum page",
            touch: "Select quantum mode",
            long_touch: "Back to the first page",
        }),
    },
    KeyType {
        id: "encoder-game",
        name: "Game",
        tooltip: "The game session's state and its frame rate over time on the dial display; push for the other tab.",
        controller: Controller::Encoder,
        states: SINGLE_SLOT,
        multi_action: false,
        show_title: false,
        encoder: Some(EncoderDecl {
            layout: SEGMENT_LAYOUT,
            stack_color: INSTRUMENTS_STACK_COLOR,
            push: "State or performance",
            rotate: "Graph window",
            touch: "Reset min and max",
            long_touch: "Back to the first tab",
        }),
    },
    KeyType {
        id: "encoder-mission",
        name: "Mission",
        tooltip: "The contract you track and its current objective on the dial display; push for the other tab.",
        controller: Controller::Encoder,
        states: SINGLE_SLOT,
        multi_action: false,
        show_title: false,
        encoder: Some(EncoderDecl {
            layout: SEGMENT_LAYOUT,
            stack_color: INSTRUMENTS_STACK_COLOR,
            push: "Contract or objective",
            rotate: "Scroll the objective",
            touch: "Show the tab touched",
            long_touch: "Back to the first tab",
        }),
    },
    KeyType {
        id: "encoder-pilot",
        name: "Pilot",
        tooltip: "Your name and CrimeStat, and the law where you are, on the dial display; push for the other tab.",
        controller: Controller::Encoder,
        states: SINGLE_SLOT,
        multi_action: false,
        show_title: false,
        encoder: Some(EncoderDecl {
            layout: SEGMENT_LAYOUT,
            stack_color: INSTRUMENTS_STACK_COLOR,
            push: "Pilot or law",
            rotate: "Name or ladder",
            touch: "Show the tab touched",
            long_touch: "Back to the first tab",
        }),
    },
    KeyType {
        id: "encoder-ship",
        name: "Ship",
        tooltip: "Shields, hull, fuel, weapon preset and countermeasures of the ship you are seated in, on tabs.",
        controller: Controller::Encoder,
        states: SINGLE_SLOT,
        multi_action: false,
        show_title: false,
        encoder: Some(EncoderDecl {
            layout: SEGMENT_LAYOUT,
            stack_color: INSTRUMENTS_STACK_COLOR,
            push: "Next style",
            rotate: "Next tab",
            touch: "Show the tab touched",
            long_touch: "Back to ALL",
        }),
    },
];

const SEGMENT_LAYOUT: &str = "layouts/instruments.json";

const SWITCH_STACK_COLOR: &str = "#1c9ad6";
const INSTRUMENTS_STACK_COLOR: &str = "#4a5f6d";

// Field declaration order is the output key order, so these are structs, not `serde_json::Value`.

#[derive(Serialize)]
#[serde(rename_all = "PascalCase")]
struct Manifest {
    name: String,
    version: String,
    author: String,
    #[serde(rename = "UUID")]
    uuid: String,
    description: String,
    icon: String,
    category: String,
    category_icon: String,
    #[serde(rename = "SDKVersion")]
    sdk_version: u8,
    software: Software,
    #[serde(rename = "OS")]
    os: Vec<Os>,
    code_path_win: String,
    code_path_lin: String,
    property_inspector_path: String,
    actions: Vec<Action>,
    profiles: Vec<Profile>,
    applications_to_monitor: ApplicationsToMonitor,
}

#[derive(Serialize)]
struct ApplicationsToMonitor {
    windows: Vec<String>,
    linux: Vec<String>,
}

#[derive(Serialize)]
#[serde(rename_all = "PascalCase")]
struct Profile {
    name: String,
    device_type: u32,
    readonly: bool,
    dont_auto_switch_when_installed: bool,
}

#[derive(Serialize)]
#[serde(rename_all = "PascalCase")]
struct Software {
    minimum_version: String,
}

#[derive(Serialize)]
#[serde(rename_all = "PascalCase")]
struct Os {
    platform: String,
    minimum_version: String,
}

#[derive(Serialize)]
#[serde(rename_all = "PascalCase")]
struct Action {
    #[serde(rename = "UUID")]
    uuid: String,
    name: String,
    tooltip: String,
    description: String,
    settings_schema: String,
    icon: String,
    controllers: Vec<String>,
    supported_in_multi_actions: bool,
    #[serde(skip_serializing_if = "Option::is_none")]
    disable_automatic_states: Option<bool>,
    states: Vec<State>,
    #[serde(rename = "Encoder", skip_serializing_if = "Option::is_none")]
    encoder: Option<Encoder>,
}

#[derive(Serialize)]
#[serde(rename_all = "PascalCase")]
struct Encoder {
    #[serde(rename = "layout")]
    layout: String,
    icon: String,
    stack_color: String,
    trigger_description: TriggerDescription,
}

#[derive(Serialize)]
#[serde(rename_all = "PascalCase")]
struct TriggerDescription {
    push: String,
    rotate: String,
    touch: String,
    long_touch: String,
}

#[derive(Serialize)]
#[serde(rename_all = "PascalCase")]
struct State {
    image: String,
    name: String,
    show_title: bool,
}

pub fn version() -> String {
    format!("{}.0", env!("CARGO_PKG_VERSION"))
}

#[must_use]
pub fn action_uuid(id: &str) -> String {
    format!("{PLUGIN_UUID}.{id}")
}

pub fn action_name(id: &str) -> Result<&'static str> {
    key_type(id).map(|key| key.name)
}

/// Whether the action is a Stream Deck + dial.
pub fn is_dial(id: &str) -> Result<bool> {
    key_type(id).map(|key| key.encoder.is_some())
}

pub fn state_count(id: &str) -> Result<usize> {
    key_type(id).map(|key| key.states.len())
}

fn key_type(id: &str) -> Result<&'static KeyType> {
    KEY_TYPES
        .iter()
        .find(|key| key.id == id)
        .with_context(|| format!("`{PLUGIN_UUID}.{id}` is not an action manifest.json declares"))
}

pub fn build(_catalog: &Catalog, declarations: &[crate::profiles::Declaration]) -> String {
    let manifest = Manifest {
        name: PLUGIN_NAME.to_string(),
        version: version(),
        author: "SC OpenDeck Contributors".to_string(),
        uuid: PLUGIN_UUID.to_string(),
        description:
            "Unofficial OpenDeck / Stream Deck telemetry and action plugin for Star Citizen. \
                      Requires the in-game telemetry service to be enabled."
                .to_string(),
        icon: "imgs/plugin".to_string(),
        category: CATEGORY.to_string(),
        category_icon: "imgs/category".to_string(),
        sdk_version: SDK_VERSION,
        software: Software {
            minimum_version: MINIMUM_SOFTWARE_VERSION.to_string(),
        },
        os: vec![
            Os {
                platform: "linux".to_string(),
                minimum_version: "0".to_string(),
            },
            Os {
                platform: "windows".to_string(),
                minimum_version: "10".to_string(),
            },
        ],
        code_path_win: CODE_PATH_WIN.to_string(),
        code_path_lin: CODE_PATH_LIN.to_string(),
        property_inspector_path: PROPERTY_INSPECTOR.to_string(),
        actions: KEY_TYPES.iter().map(action).collect(),
        profiles: declarations
            .iter()
            .map(|declaration| Profile {
                name: declaration.manifest_name.clone(),
                device_type: declaration.device_type,
                readonly: false,
                dont_auto_switch_when_installed: true,
            })
            .collect(),
        applications_to_monitor: ApplicationsToMonitor {
            windows: GAME_EXES.iter().map(|exe| (*exe).to_string()).collect(),
            linux: vec!["StarCitizen.exe".to_string()],
        },
    };

    let mut json =
        serde_json::to_string_pretty(&manifest).expect("the manifest cannot fail to serialise");
    json.push('\n');
    json
}

fn action(key: &KeyType) -> Action {
    Action {
        uuid: action_uuid(key.id),
        name: key.name.to_string(),
        tooltip: key.tooltip.to_string(),
        description: crate::assistant::description_path(key.id),
        settings_schema: crate::assistant::schema_path(key.id),
        icon: crate::action_icons::icon_path(key.id),
        controllers: vec![key.controller.as_str().to_string()],
        supported_in_multi_actions: key.multi_action,
        disable_automatic_states: (key.states.len() > 1).then_some(true),
        states: key
            .states
            .iter()
            .enumerate()
            .map(|(index, name)| State {
                image: state_image(key.id, index),
                name: (*name).to_string(),
                show_title: key.show_title,
            })
            .collect(),
        encoder: key.encoder.as_ref().map(|encoder| Encoder {
            layout: encoder.layout.to_string(),
            icon: format!("imgs/key/{}", key.id),
            stack_color: encoder.stack_color.to_string(),
            trigger_description: TriggerDescription {
                push: encoder.push.to_string(),
                rotate: encoder.rotate.to_string(),
                touch: encoder.touch.to_string(),
                long_touch: encoder.long_touch.to_string(),
            },
        }),
    }
}

pub fn layout_paths() -> Vec<String> {
    KEY_TYPES
        .iter()
        .filter_map(|key| key.encoder.as_ref())
        .map(|encoder| encoder.layout.to_string())
        .collect()
}

fn state_image(id: &str, index: usize) -> String {
    format!("imgs/key/{id}-{index}")
}

pub fn action_ids() -> Vec<&'static str> {
    KEY_TYPES.iter().map(|key| key.id).collect()
}

pub fn action_uuids() -> Vec<String> {
    KEY_TYPES.iter().map(|key| action_uuid(key.id)).collect()
}

pub fn image_paths() -> Vec<String> {
    let mut paths = vec!["imgs/plugin".to_string(), "imgs/category".to_string()];
    for key in KEY_TYPES {
        // Only a dial names `imgs/key/<id>`, as its `Encoder.Icon`.
        if key.encoder.is_some() {
            paths.push(format!("imgs/key/{}", key.id));
        }
        paths.push(crate::action_icons::icon_path(key.id));
        for index in 0..key.states.len() {
            paths.push(state_image(key.id, index));
        }
    }
    paths
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_action_names_its_description_and_schema() {
        let catalog = Catalog::load(&crate::root()).expect("the checked-in input files parse");
        let manifest: serde_json::Value =
            serde_json::from_str(&build(&catalog, &[])).expect("the manifest is JSON");
        let actions = manifest["Actions"].as_array().expect("an Actions list");
        assert_eq!(actions.len(), KEY_TYPES.len());
        for (action, key) in actions.iter().zip(KEY_TYPES) {
            assert_eq!(action["Description"], format!("assistant/{}.md", key.id));
            assert_eq!(
                action["SettingsSchema"],
                format!("assistant/{}.json", key.id)
            );
        }
    }

    #[test]
    fn the_manifest_monitors_the_game_exe() {
        let catalog = Catalog::load(&crate::root()).expect("the checked-in input files parse");
        let manifest: serde_json::Value =
            serde_json::from_str(&build(&catalog, &[])).expect("the manifest is JSON");
        let monitored = &manifest["ApplicationsToMonitor"];
        let windows: Vec<&str> = monitored["windows"]
            .as_array()
            .expect("windows is a list")
            .iter()
            .map(|exe| exe.as_str().expect("an exe name"))
            .collect();
        assert_eq!(windows, GAME_EXES);
        assert!(monitored.get("mac").is_none());
    }
}
