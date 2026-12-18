//! Reads `assistant.toml`: what the Stream Deck Assistant may set on each action, and how.

use std::collections::{BTreeMap, BTreeSet};
use std::path::Path;

use anyhow::{bail, Context as _, Result};
use serde::ser::SerializeMap as _;
use serde::{Deserialize, Serialize, Serializer};

use crate::catalog::{Access, Catalog};
use crate::generate::Output;
use crate::manifest;
use crate::pi_html::{self, Inspector, Section};

pub const TABLE: &str = "assistant.toml";

/// Lookup methods a setting may name.
pub const METHODS: &[&str] = &["list_pages"];

/// The bundle folder that holds each action's schema and description.
pub const DIR: &str = "assistant";

/// The theme roles a colour setting may name, re-spelled from the plugin's `style::Role`.
pub const ROLES: [&str; 12] = [
    "accent", "mode", "danger", "caution", "active", "ready", "charge", "label", "value", "track",
    "face", "absent",
];

const ROLE_COLOURS: [&str; 12] = [
    "blue",
    "purple",
    "red",
    "amber",
    "yellow",
    "green",
    "teal",
    "pale blue",
    "white",
    "dark blue",
    "near black",
    "grey",
];

const HEX_PATTERN: &str = "^#[0-9a-fA-F]{6}$";

const SCHEMA_DRAFT: &str = "https://json-schema.org/draft/2020-12/schema";

/// The only settings an action cannot do without.
const BINDING_KEYS: &[&str] = &["action_name", "field_id"];

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Table {
    pub action: Vec<ActionEntry>,
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ActionEntry {
    pub id: String,
    pub summary: String,
    pub requires: String,
    pub interaction: String,
    #[serde(default)]
    pub setting: Vec<SettingEntry>,
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct SettingEntry {
    pub key: String,
    pub title: String,
    pub description: String,
    #[serde(default)]
    pub required: bool,
    pub options: Option<String>,
    #[serde(rename = "type")]
    pub kind: Option<String>,
    pub max_length: Option<u32>,
    pub min: Option<i64>,
    pub max: Option<i64>,
    #[serde(default)]
    pub titles: BTreeMap<String, String>,
}

/// Where a setting's choices come from.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Source<'a> {
    Fields,
    ToggleFields,
    LampFields,
    Actions,
    Pi,
    Colour,
    Method(&'a str),
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Kind {
    Boolean,
    String,
    Integer,
}

impl SettingEntry {
    /// The choices' source; `None` for a plain typed value.
    pub fn source(&self) -> Result<Option<Source<'_>>> {
        let Some(options) = self.options.as_deref() else {
            return Ok(None);
        };
        let source = match options {
            "fields" => Source::Fields,
            "fields:toggle" => Source::ToggleFields,
            "fields:lamp" => Source::LampFields,
            "actions" => Source::Actions,
            "pi" => Source::Pi,
            "colour" => Source::Colour,
            _ => match options.strip_prefix("method:") {
                Some(method) if METHODS.contains(&method) => Source::Method(method),
                Some(method) => bail!(
                    "`options` names the method `{method}`; the plugin answers only {METHODS:?}"
                ),
                None => bail!("`options = {options:?}` is not a known source"),
            },
        };
        Ok(Some(source))
    }

    /// The value's JSON type, for a plain value or a method's.
    pub fn kind(&self) -> Result<Option<Kind>> {
        self.kind
            .as_deref()
            .map(|kind| match kind {
                "boolean" => Ok(Kind::Boolean),
                "string" => Ok(Kind::String),
                "integer" => Ok(Kind::Integer),
                _ => bail!("`type = {kind:?}` is not boolean, string or integer"),
            })
            .transpose()
    }
}

pub fn load(root: &Path) -> Result<Table> {
    let path = root.join(TABLE);
    let table: Table = crate::decks::read_toml(&path)?;
    let inspector = pi_html::read(root)?;
    validate(&table, &inspector).with_context(|| format!("checking {}", path.display()))?;
    Ok(table)
}

fn validate(table: &Table, inspector: &Inspector) -> Result<()> {
    let declared: BTreeSet<String> = manifest::action_uuids().into_iter().collect();
    let mut listed = BTreeSet::new();
    for action in &table.action {
        let uuid = manifest::action_uuid(&action.id);
        if !declared.contains(&uuid) {
            bail!("`{}` is not an action manifest.json declares", action.id);
        }
        if !listed.insert(uuid.clone()) {
            bail!("`{}` is listed twice", action.id);
        }
        let section = inspector
            .section(&uuid)
            .with_context(|| format!("pi.html has no section for `{}`", action.id))?;
        validate_action(action, section).with_context(|| format!("action `{}`", action.id))?;
    }
    if let Some(missing) = declared.difference(&listed).next() {
        let id = missing
            .strip_prefix(&format!("{}.", manifest::PLUGIN_UUID))
            .unwrap_or(missing);
        bail!("`{id}` has no entry");
    }
    Ok(())
}

fn validate_action(action: &ActionEntry, section: &Section) -> Result<()> {
    for (name, text) in [
        ("summary", &action.summary),
        ("requires", &action.requires),
        ("interaction", &action.interaction),
    ] {
        if text.trim().is_empty() {
            bail!("`{name}` is empty");
        }
    }
    let mut keys = BTreeSet::new();
    for setting in &action.setting {
        if !keys.insert(setting.key.as_str()) {
            bail!("the key `{}` is listed twice", setting.key);
        }
        validate_setting(setting, section).with_context(|| format!("key `{}`", setting.key))?;
    }
    Ok(())
}

fn validate_setting(setting: &SettingEntry, section: &Section) -> Result<()> {
    if !section.settings.contains(&setting.key) {
        bail!("the action's pi.html section does not write it");
    }
    if setting.title.trim().is_empty() || setting.description.trim().is_empty() {
        bail!("it needs a `title` and a `description`");
    }
    if setting.required && !BINDING_KEYS.contains(&setting.key.as_str()) {
        bail!("`required` is allowed only on {BINDING_KEYS:?}");
    }
    let source = setting.source()?;
    let kind = setting.kind()?;
    match source {
        None | Some(Source::Method(_)) => {
            let kind = kind.context("a plain or method value needs a `type`")?;
            if setting.max_length.is_some() && kind != Kind::String {
                bail!("`max_length` applies only to a string");
            }
            if (setting.min.is_some() || setting.max.is_some()) && kind != Kind::Integer {
                bail!("`min` and `max` apply only to an integer");
            }
        }
        Some(_) => {
            if setting.kind.is_some()
                || setting.max_length.is_some()
                || setting.min.is_some()
                || setting.max.is_some()
            {
                bail!("`type`, `max_length`, `min` and `max` apply only without `options` or with a method");
            }
        }
    }
    if !setting.titles.is_empty() && source != Some(Source::Pi) {
        bail!("`titles` applies only to `options = \"pi\"`");
    }
    match source {
        Some(Source::Pi) => validate_pi(setting, section),
        Some(Source::Colour) if !section.colours.contains(&setting.key) => {
            bail!("`options = \"colour\"` on a setting pi.html edits without a colour control")
        }
        _ => Ok(()),
    }
}

fn validate_pi(setting: &SettingEntry, section: &Section) -> Result<()> {
    let options = section
        .selects
        .get(&setting.key)
        .context("`options = \"pi\"` but pi.html has no <select> for it")?;
    if !options.iter().any(|option| !option.value.is_empty()) {
        bail!("`options = \"pi\"` but its <select> has no static choice");
    }
    let mut texts: BTreeMap<&str, &str> = BTreeMap::new();
    for option in options {
        let previous = texts.insert(&option.value, &option.text);
        if previous.is_some_and(|previous| previous != option.text)
            && !setting.titles.contains_key(&option.value)
        {
            bail!(
                "pi.html names the value {:?} both {:?} and {:?}; give it a `titles` entry",
                option.value,
                previous.unwrap_or_default(),
                option.text
            );
        }
    }
    if let Some(stray) = setting
        .titles
        .keys()
        .find(|value| !texts.contains_key(value.as_str()))
    {
        bail!("`titles` names {stray:?}, which the <select> does not offer");
    }
    Ok(())
}

pub fn schema_path(id: &str) -> String {
    format!("{DIR}/{id}.json")
}

pub fn description_path(id: &str) -> String {
    format!("{DIR}/{id}.md")
}

/// One action's settings as a JSON Schema; its properties serialise in table order.
#[derive(Debug, Serialize)]
pub struct Schema {
    #[serde(rename = "$schema")]
    draft: &'static str,
    #[serde(rename = "type")]
    kind: &'static str,
    properties: Properties,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    required: Vec<String>,
}

#[derive(Debug)]
struct Properties(Vec<(String, Property)>);

impl Serialize for Properties {
    fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        let mut map = serializer.serialize_map(Some(self.0.len()))?;
        for (key, property) in &self.0 {
            map.serialize_entry(key, property)?;
        }
        map.end()
    }
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
struct Property {
    title: String,
    description: String,
    #[serde(rename = "type")]
    kind: &'static str,
    #[serde(skip_serializing_if = "Option::is_none")]
    one_of: Option<Vec<Choice>>,
    #[serde(skip_serializing_if = "Option::is_none")]
    any_of: Option<Vec<serde_json::Value>>,
    #[serde(skip_serializing_if = "Option::is_none")]
    max_length: Option<u32>,
    #[serde(skip_serializing_if = "Option::is_none")]
    minimum: Option<i64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    maximum: Option<i64>,
    #[serde(rename = "x-method", skip_serializing_if = "Option::is_none")]
    method: Option<String>,
}

#[derive(Debug, Serialize)]
struct Choice {
    #[serde(rename = "const")]
    value: String,
    title: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    description: Option<String>,
}

/// The entry's schema; `entry` must come from a table `load` accepted.
pub fn schema(entry: &ActionEntry, catalog: &Catalog, inspector: &Inspector) -> Schema {
    let section = inspector.section(&manifest::action_uuid(&entry.id));
    let properties = entry
        .setting
        .iter()
        .map(|setting| (setting.key.clone(), property(setting, catalog, section)))
        .collect();
    Schema {
        draft: SCHEMA_DRAFT,
        kind: "object",
        properties: Properties(properties),
        required: entry
            .setting
            .iter()
            .filter(|setting| setting.required)
            .map(|setting| setting.key.clone())
            .collect(),
    }
}

fn property(setting: &SettingEntry, catalog: &Catalog, section: Option<&Section>) -> Property {
    let mut property = Property {
        title: setting.title.clone(),
        description: setting.description.clone(),
        kind: "string",
        one_of: None,
        any_of: None,
        max_length: None,
        minimum: None,
        maximum: None,
        method: None,
    };
    let source = setting.source().ok().flatten();
    match source {
        Some(Source::Fields) => property.one_of = Some(field_choices(catalog, |_| true)),
        Some(Source::ToggleFields) => {
            property.one_of = Some(field_choices(catalog, |field| {
                !matches!(field.access, Access::ReadOnly)
            }));
        }
        Some(Source::LampFields) => {
            property.one_of = Some(field_choices(catalog, |field| field.id.starts_with("ann_")));
        }
        Some(Source::Actions) => property.one_of = Some(action_choices(catalog)),
        Some(Source::Pi) => {
            let options = section
                .and_then(|section| section.selects.get(&setting.key))
                .map_or(&[][..], Vec::as_slice);
            let (choices, unset) = pi_choices(setting, options);
            property.one_of = Some(choices);
            if let Some(unset) = unset {
                append(&mut property.description, &format!("Unset: {unset}."));
            }
        }
        Some(Source::Colour) => {
            let roles: Vec<String> = ROLES.iter().map(|role| format!("role:{role}")).collect();
            property.any_of = Some(vec![
                serde_json::json!({ "enum": roles }),
                serde_json::json!({ "pattern": HEX_PATTERN }),
            ]);
            append(&mut property.description, &colour_help());
        }
        Some(Source::Method(method)) => {
            property.method = Some(method.to_owned());
            typed(&mut property, setting);
        }
        None => typed(&mut property, setting),
    }
    property
}

fn typed(property: &mut Property, setting: &SettingEntry) {
    property.kind = match setting.kind().ok().flatten() {
        Some(Kind::Boolean) => "boolean",
        Some(Kind::Integer) => "integer",
        Some(Kind::String) | None => "string",
    };
    property.max_length = setting.max_length;
    property.minimum = setting.min;
    property.maximum = setting.max;
}

fn append(description: &mut String, sentence: &str) {
    if !description.is_empty() {
        description.push(' ');
    }
    description.push_str(sentence);
}

fn colour_help() -> String {
    let roles: Vec<String> = ROLES
        .iter()
        .zip(ROLE_COLOURS)
        .map(|(role, colour)| format!("role:{role} is {colour}"))
        .collect();
    format!(
        "A theme role or a #rrggbb hex value; the player's theme can change what a role looks like. By default {}.",
        roles.join(", ")
    )
}

fn field_choices(catalog: &Catalog, keep: impl Fn(&crate::catalog::Field) -> bool) -> Vec<Choice> {
    catalog
        .fields
        .iter()
        .filter(|field| keep(field))
        .map(|field| Choice {
            value: field.id.clone(),
            title: field
                .long_label
                .clone()
                .unwrap_or_else(|| field.label.clone()),
            description: None,
        })
        .collect()
}

fn action_choices(catalog: &Catalog) -> Vec<Choice> {
    catalog
        .actions
        .iter()
        .map(|action| {
            let readable = readable(&action.name);
            let title = catalog
                .assets
                .iter()
                .find(|asset| asset.action == action.name)
                .map_or_else(
                    || action.name.clone(),
                    |asset| format!("{} ({readable})", asset.label),
                );
            Choice {
                value: action.name.clone(),
                title,
                description: Some(action.category.clone()),
            }
        })
        .collect()
}

fn readable(name: &str) -> String {
    name.strip_prefix("v_").unwrap_or(name).replace('_', " ")
}

/// The picker's choices, and the default option's title when it has one.
fn pi_choices(
    setting: &SettingEntry,
    options: &[pi_html::PiOption],
) -> (Vec<Choice>, Option<String>) {
    let title = |option: &pi_html::PiOption| {
        setting
            .titles
            .get(&option.value)
            .cloned()
            .unwrap_or_else(|| option.text.clone())
    };
    let mut seen = BTreeSet::new();
    let mut choices = Vec::new();
    let mut unset = None;
    for option in options {
        if !seen.insert(option.value.as_str()) {
            continue;
        }
        if option.value.is_empty() {
            unset = Some(title(option));
        } else {
            choices.push(Choice {
                value: option.value.clone(),
                title: title(option),
                description: None,
            });
        }
    }
    (choices, unset)
}

pub fn description(entry: &ActionEntry) -> String {
    format!(
        "{}\n\n**Requires**\n\n{}\n\n**Interaction**\n\n{}\n",
        entry.summary.trim(),
        entry.requires.trim(),
        entry.interaction.trim()
    )
}

/// Every action's `assistant/<id>.json` and `assistant/<id>.md`.
pub fn outputs(table: &Table, catalog: &Catalog, inspector: &Inspector) -> Vec<Output> {
    let mut outputs = Vec::with_capacity(2 * table.action.len());
    for entry in &table.action {
        let mut json = serde_json::to_string_pretty(&schema(entry, catalog, inspector))
            .expect("a schema cannot fail to serialise");
        json.push('\n');
        outputs.push(Output {
            relative_path: schema_path(&entry.id),
            contents: json,
        });
        outputs.push(Output {
            relative_path: description_path(&entry.id),
            contents: description(entry),
        });
    }
    outputs
}

#[cfg(test)]
mod tests {
    use super::*;

    fn inspector() -> Inspector {
        pi_html::read(&crate::root()).expect("pi.html reads")
    }

    fn shipped() -> Table {
        let path = crate::root().join(TABLE);
        crate::decks::read_toml(&path).expect("assistant.toml parses")
    }

    fn setting(key: &str) -> SettingEntry {
        SettingEntry {
            key: key.to_owned(),
            title: "A title".to_owned(),
            description: "A description.".to_owned(),
            required: false,
            options: None,
            kind: Some("boolean".to_owned()),
            max_length: None,
            min: None,
            max: None,
            titles: BTreeMap::new(),
        }
    }

    fn entry(id: &str, setting: Vec<SettingEntry>) -> ActionEntry {
        ActionEntry {
            id: id.to_owned(),
            summary: "Shows something.".to_owned(),
            requires: "Nothing.".to_owned(),
            interaction: "None.".to_owned(),
            setting,
        }
    }

    fn with(table: &mut Table, replacement: ActionEntry) {
        let at = table
            .action
            .iter()
            .position(|action| action.id == replacement.id)
            .expect("the shipped table lists the action");
        table.action[at] = replacement;
    }

    fn refusal(table: &Table) -> String {
        let error = validate(table, &inspector()).expect_err("the table is refused");
        format!("{error:#}")
    }

    fn generated(id: &str) -> serde_json::Value {
        let root = crate::root();
        let catalog = crate::catalog::Catalog::load(&root).expect("the catalog loads");
        let table = load(&root).expect("assistant.toml loads");
        let entry = table
            .action
            .iter()
            .find(|action| action.id == id)
            .expect("the table lists the action");
        serde_json::to_value(schema(entry, &catalog, &inspector())).expect("a schema serialises")
    }

    fn consts(property: &serde_json::Value) -> Vec<&str> {
        property["oneOf"]
            .as_array()
            .expect("a picker has a oneOf")
            .iter()
            .map(|choice| choice["const"].as_str().expect("every choice has a const"))
            .collect()
    }

    #[test]
    fn a_gauge_schema_requires_its_field_and_lists_every_field() {
        let catalog = crate::catalog::Catalog::load(&crate::root()).expect("the catalog loads");
        let gauge = generated("gauge");
        assert_eq!(
            gauge["$schema"],
            "https://json-schema.org/draft/2020-12/schema"
        );
        assert_eq!(gauge["type"], "object");
        assert_eq!(gauge["required"], serde_json::json!(["field_id"]));
        assert!(gauge.get("additionalProperties").is_none());
        let field = &gauge["properties"]["field_id"];
        assert_eq!(field["type"], "string");
        assert_eq!(consts(field).len(), catalog.fields.len());
        assert!(field["oneOf"][0]["title"]
            .as_str()
            .is_some_and(|title| !title.is_empty()));
    }

    #[test]
    fn a_schema_without_required_settings_has_no_required_list() {
        assert!(generated("navigation").get("required").is_none());
    }

    #[test]
    fn a_toggle_lists_only_writable_fields() {
        let catalog = crate::catalog::Catalog::load(&crate::root()).expect("the catalog loads");
        let toggle = generated("state-toggle");
        let listed = consts(&toggle["properties"]["field_id"]);
        assert!(!listed.is_empty());
        for id in listed {
            let field = catalog
                .fields
                .iter()
                .find(|field| field.id == id)
                .expect("a field");
            assert!(
                !matches!(field.access, crate::catalog::Access::ReadOnly),
                "{id}"
            );
        }
    }

    #[test]
    fn a_lamp_lists_only_annunciators() {
        let lamp = generated("annunciator");
        let listed = consts(&lamp["properties"]["field_id"]);
        assert!(!listed.is_empty());
        assert!(listed.iter().all(|id| id.starts_with("ann_")), "{listed:?}");
    }

    #[test]
    fn a_trigger_lists_every_action_with_its_category() {
        let catalog = crate::catalog::Catalog::load(&crate::root()).expect("the catalog loads");
        let trigger = generated("trigger");
        let action = &trigger["properties"]["action_name"];
        assert_eq!(consts(action).len(), catalog.actions.len());
        let lights = action["oneOf"]
            .as_array()
            .expect("a oneOf")
            .iter()
            .find(|choice| choice["const"] == "v_lights")
            .expect("v_lights is listed");
        assert_eq!(lights["title"], "LIGHTS (lights)");
        assert!(lights["description"]
            .as_str()
            .is_some_and(|text| !text.is_empty()));
    }

    #[test]
    fn a_pi_picker_drops_the_default_and_names_it() {
        let visual = &generated("gauge")["properties"]["visual"];
        assert!(!consts(visual).contains(&""));
        assert!(consts(visual).contains(&"ring"));
        let description = visual["description"].as_str().expect("a description");
        assert!(
            description.contains("Unset: Default for the field"),
            "{description}"
        );
    }

    #[test]
    fn a_pi_picker_takes_its_titles_from_the_table() {
        let display = &generated("flight-instrument")["properties"]["fi_display"];
        assert_eq!(consts(display), ["graphic", "tape", "compass", "rose"]);
        assert_eq!(display["oneOf"][1]["title"], "Tape");
        let description = display["description"].as_str().expect("a description");
        assert!(description.contains("Unset: Digits."), "{description}");
    }

    #[test]
    fn a_colour_takes_a_role_or_a_hex() {
        let colour = &generated("gauge")["properties"]["accent_color"];
        assert_eq!(colour["type"], "string");
        let roles: Vec<String> = ROLES.iter().map(|role| format!("role:{role}")).collect();
        assert_eq!(colour["anyOf"][0]["enum"], serde_json::json!(roles));
        assert_eq!(colour["anyOf"][1]["pattern"], "^#[0-9a-fA-F]{6}$");
        let description = colour["description"].as_str().expect("a description");
        assert!(description.contains("role:danger is red"), "{description}");
    }

    #[test]
    fn plain_values_carry_their_type_and_limits() {
        let trigger = generated("trigger");
        assert_eq!(trigger["properties"]["see_through"]["type"], "boolean");
        assert_eq!(trigger["properties"]["label_text"]["type"], "string");
        assert_eq!(trigger["properties"]["label_text"]["maxLength"], 32);
    }

    #[test]
    fn the_page_tab_s_page_points_at_list_pages() {
        let page = &generated("page-nav")["properties"]["nav_page"];
        assert_eq!(page["type"], "integer");
        assert_eq!(page["minimum"], 1);
        assert_eq!(page["x-method"], "list_pages");
    }

    #[test]
    fn properties_keep_the_table_s_order() {
        let root = crate::root();
        let catalog = crate::catalog::Catalog::load(&root).expect("the catalog loads");
        let table = load(&root).expect("assistant.toml loads");
        let entry = table
            .action
            .iter()
            .find(|action| action.id == "gauge")
            .expect("gauge");
        let text = serde_json::to_string(&schema(entry, &catalog, &inspector())).expect("JSON");
        let at = |key: &str| {
            text.find(&format!("\"{key}\":{{"))
                .expect("the key is a property")
        };
        assert!(at("field_id") < at("visual") && at("visual") < at("dead_tint"));
    }

    #[test]
    fn the_description_has_requires_and_interaction_sections() {
        let entry = entry("navigation", Vec::new());
        assert_eq!(
            description(&entry),
            "Shows something.\n\n**Requires**\n\nNothing.\n\n**Interaction**\n\nNone.\n"
        );
    }

    #[test]
    fn every_action_has_a_schema_and_a_description_output() {
        let root = crate::root();
        let catalog = crate::catalog::Catalog::load(&root).expect("the catalog loads");
        let table = load(&root).expect("assistant.toml loads");
        let outputs = outputs(&table, &catalog, &inspector());
        assert_eq!(outputs.len(), 2 * table.action.len());
        let gauge = outputs
            .iter()
            .find(|output| output.relative_path == schema_path("gauge"))
            .expect("the gauge schema");
        assert!(gauge.contents.ends_with("}\n"));
        assert!(outputs
            .iter()
            .any(|output| output.relative_path == "assistant/gauge.md"));
    }

    #[test]
    fn the_shipped_table_loads() {
        let table = load(&crate::root()).expect("assistant.toml loads and validates");
        assert_eq!(table.action.len(), manifest::action_uuids().len());
    }

    #[test]
    fn an_unknown_action_id_is_refused() {
        let mut table = shipped();
        table.action.push(entry("selector", Vec::new()));
        assert!(refusal(&table).contains("`selector`"));
    }

    #[test]
    fn a_missing_action_is_refused() {
        let mut table = shipped();
        table.action.retain(|action| action.id != "boost");
        assert!(refusal(&table).contains("`boost` has no entry"));
    }

    #[test]
    fn a_key_missing_from_the_section_is_refused() {
        let mut table = shipped();
        with(&mut table, entry("navigation", vec![setting("label_text")]));
        let refusal = refusal(&table);
        assert!(
            refusal.contains("`navigation`") && refusal.contains("`label_text`"),
            "{refusal}"
        );
    }

    #[test]
    fn a_conflicting_pi_value_without_titles_is_refused() {
        let mut table = shipped();
        let flight = table
            .action
            .iter_mut()
            .find(|action| action.id == "flight-instrument")
            .expect("the flight instrument");
        let display = flight
            .setting
            .iter_mut()
            .find(|setting| setting.key == "fi_display")
            .expect("fi_display");
        assert!(!display.titles.is_empty());
        display.titles.clear();
        let refusal = refusal(&table);
        assert!(
            refusal.contains("`fi_display`") && refusal.contains("\"graphic\""),
            "{refusal}"
        );
    }

    #[test]
    fn required_is_only_allowed_on_binding_keys() {
        let mut table = shipped();
        let mut see_through = setting("see_through");
        see_through.required = true;
        with(&mut table, entry("navigation", vec![see_through]));
        assert!(refusal(&table).contains("`required`"));
    }

    #[test]
    fn a_key_listed_twice_is_refused() {
        let mut table = shipped();
        with(
            &mut table,
            entry(
                "navigation",
                vec![setting("see_through"), setting("see_through")],
            ),
        );
        assert!(refusal(&table).contains("listed twice"));
    }

    #[test]
    fn an_unknown_source_or_method_is_refused() {
        let mut table = shipped();
        let mut nonsense = setting("see_through");
        nonsense.kind = None;
        nonsense.options = Some("colours".to_owned());
        with(&mut table, entry("navigation", vec![nonsense]));
        assert!(refusal(&table).contains("not a known source"));

        let mut table = shipped();
        let mut method = setting("nav_page");
        method.kind = Some("integer".to_owned());
        method.options = Some("method:list_decks".to_owned());
        with(&mut table, entry("page-nav", vec![method]));
        assert!(refusal(&table).contains("list_decks"));
    }

    #[test]
    fn a_type_is_checked_where_it_applies() {
        let mut table = shipped();
        let mut odd = setting("see_through");
        odd.kind = Some("number".to_owned());
        with(&mut table, entry("navigation", vec![odd]));
        assert!(refusal(&table).contains("not boolean, string or integer"));

        let mut picked = setting("value_font");
        picked.options = Some("pi".to_owned());
        with(&mut table, entry("navigation", vec![picked]));
        assert!(refusal(&table).contains("apply only without `options`"));

        let mut long = setting("see_through");
        long.max_length = Some(4);
        with(&mut table, entry("navigation", vec![long]));
        assert!(refusal(&table).contains("`max_length`"));
    }

    #[test]
    fn a_pi_source_needs_a_select_with_static_choices() {
        let mut table = shipped();
        let mut text = setting("label_text");
        text.kind = None;
        text.options = Some("pi".to_owned());
        with(&mut table, entry("trigger", vec![text]));
        assert!(refusal(&table).contains("no <select>"));

        let mut filled = setting("action_name");
        filled.kind = None;
        filled.options = Some("pi".to_owned());
        with(&mut table, entry("trigger", vec![filled]));
        assert!(refusal(&table).contains("no static choice"));
    }

    #[test]
    fn a_colour_source_needs_a_colour_control() {
        let mut table = shipped();
        let mut colour = setting("see_through");
        colour.kind = None;
        colour.options = Some("colour".to_owned());
        with(&mut table, entry("navigation", vec![colour]));
        assert!(refusal(&table).contains("colour control"));
    }
}
