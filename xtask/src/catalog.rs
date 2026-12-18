//! Reads and validates the checked-in input tables.

use std::collections::{BTreeMap, BTreeSet};
use std::path::Path;

use anyhow::{bail, Context as _, Result};
use serde::{Deserialize, Serialize};

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Action {
    pub name: String,
    pub category: String,
    #[serde(default)]
    pub holdable: bool,
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Asset {
    pub action: String,
    pub label: String,
    pub category: String,
    pub icon: String,
    pub glyph: Option<String>,
    #[serde(default)]
    pub hold_to_confirm: bool,
    /// Destroys or abandons the ship; its tile is drawn in red.
    #[serde(default)]
    pub danger: bool,
}

#[derive(Debug, Deserialize)]
pub struct Field {
    pub id: String,
    pub label: String,
    pub long_label: Option<String>,
    pub unit: Option<String>,
    pub kind: Kind,
    pub access: Access,
    #[serde(default)]
    pub low: Limits,
    #[serde(default)]
    pub high: Limits,
}

#[derive(Clone, Copy, Debug, Default, Deserialize, Serialize, PartialEq)]
pub struct Limits {
    #[serde(skip_serializing_if = "Option::is_none")]
    pub warning: Option<f64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub danger: Option<f64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub critical: Option<f64>,
}

impl Limits {
    pub fn is_empty(&self) -> bool {
        self.warning.is_none() && self.danger.is_none() && self.critical.is_none()
    }
}

#[derive(Clone, Copy, Debug, Deserialize, PartialEq, Eq)]
pub enum Kind {
    Scalar,
    Ratio01,
    Gauge,
    Enum,
    Bool,
    Count,
}

impl Kind {
    pub fn as_str(self) -> &'static str {
        match self {
            Kind::Scalar => "Scalar",
            Kind::Ratio01 => "Ratio01",
            Kind::Gauge => "Gauge",
            Kind::Enum => "Enum",
            Kind::Bool => "Bool",
            Kind::Count => "Count",
        }
    }
}

#[derive(Debug, Deserialize)]
pub enum Access {
    ReadOnly,
    Toggle(Toggle),
    Cycle { forward: String, back: String },
}

impl Access {
    pub fn tag(&self) -> &'static str {
        match self {
            Access::ReadOnly => "ReadOnly",
            Access::Toggle(_) => "Toggle",
            Access::Cycle { .. } => "Cycle",
        }
    }
}

#[derive(Debug, Deserialize)]
#[serde(untagged)]
pub enum Toggle {
    Action(String),
    Inverted {
        action: String,
        #[serde(default)]
        invert: bool,
    },
}

#[derive(Debug)]
pub struct Catalog {
    pub actions: Vec<Action>,
    pub assets: Vec<Asset>,
    pub fields: Vec<Field>,
}

/// The field registry, kept in the field catalog crate the plugin compiles it into.
pub const FIELDS_TOML: &str = "crates/sc-field-catalog/fields.toml";

const LABEL_MAX: usize = 8;

impl Catalog {
    pub fn load(root: &Path) -> Result<Self> {
        #[derive(Deserialize)]
        struct Actions {
            action: Vec<Action>,
        }
        #[derive(Deserialize)]
        struct Assets {
            asset: Vec<Asset>,
        }
        #[derive(Deserialize)]
        struct Fields {
            field: Vec<Field>,
        }

        let actions: Actions = read_toml(&root.join("actions.toml"))?;
        let assets: Assets = read_toml(&root.join("assets.toml"))?;
        let fields: Fields = read_toml(&root.join(FIELDS_TOML))?;

        let catalog = Catalog {
            actions: actions.action,
            assets: assets.asset,
            fields: fields.field,
        };
        catalog.validate()?;
        Ok(catalog)
    }

    fn validate(&self) -> Result<()> {
        let action_names: BTreeSet<&str> = self.actions.iter().map(|a| a.name.as_str()).collect();
        if action_names.len() != self.actions.len() {
            bail!("actions.toml contains a duplicate `name`");
        }

        let asset_names: BTreeSet<&str> = self.assets.iter().map(|a| a.action.as_str()).collect();
        if asset_names.len() != self.assets.len() {
            bail!("assets.toml contains a duplicate `action`");
        }

        let missing: Vec<&str> = action_names.difference(&asset_names).copied().collect();
        if !missing.is_empty() {
            bail!(
                "{} of {} actions.toml entries have no assets.toml entry:\n{}\n\
                 Each needs an `[[asset]]` block — a `label` of at most {LABEL_MAX} characters, a \
                 display `category` and an extension-less `icon` path — and then regenerated art.\n\
                 `actions.toml` is a checked-in snapshot of the game's action list, so the fix is \
                 here, not there.",
                missing.len(),
                self.actions.len(),
                self.by_category(&missing)
            );
        }

        let orphaned: Vec<&str> = asset_names.difference(&action_names).copied().collect();
        if !orphaned.is_empty() {
            bail!(
                "{} assets.toml entries name an action that is not in actions.toml:\n{}\n\
                 Either the action left `actions.toml` or the name is misspelt.",
                orphaned.len(),
                wrap(&orphaned, "  ")
            );
        }

        for asset in &self.assets {
            check_label(&asset.label, &asset.action, "assets.toml")?;
        }
        for field in &self.fields {
            check_label(&field.label, &field.id, "fields.toml")?;
        }

        let field_ids: BTreeSet<&str> = self.fields.iter().map(|f| f.id.as_str()).collect();
        if field_ids.len() != self.fields.len() {
            bail!("fields.toml contains a duplicate `id`");
        }

        Ok(())
    }

    fn by_category(&self, names: &[&str]) -> String {
        let mut groups: BTreeMap<&str, Vec<&str>> = BTreeMap::new();
        for name in names {
            let category = self
                .actions
                .iter()
                .find(|action| action.name == *name)
                .map_or("(no category)", |action| action.category.as_str());
            groups.entry(category).or_default().push(name);
        }

        let mut out = String::new();
        for (category, names) in groups {
            out.push_str(&format!("  {category} ({})\n", names.len()));
            out.push_str(&wrap(&names, "    "));
        }
        out
    }
}

fn wrap(names: &[&str], indent: &str) -> String {
    const WIDTH: usize = 84;

    let mut out = String::new();
    let mut line = String::new();
    for name in names {
        if !line.is_empty() && line.len() + ", ".len() + name.len() > WIDTH {
            out.push_str(indent);
            out.push_str(&line);
            out.push_str(",\n");
            line.clear();
        }
        if !line.is_empty() {
            line.push_str(", ");
        }
        line.push_str(name);
    }
    if !line.is_empty() {
        out.push_str(indent);
        out.push_str(&line);
        out.push('\n');
    }
    out
}

fn check_label(label: &str, owner: &str, file: &str) -> Result<()> {
    let width = label.chars().count();
    if width > LABEL_MAX {
        bail!("{file}: `{owner}` label {label:?} is {width} chars; a 72 px key fits {LABEL_MAX}");
    }
    Ok(())
}

fn read_toml<T: serde::de::DeserializeOwned>(path: &Path) -> Result<T> {
    let text =
        std::fs::read_to_string(path).with_context(|| format!("reading {}", path.display()))?;
    toml::from_str(&text).with_context(|| format!("parsing {}", path.display()))
}
