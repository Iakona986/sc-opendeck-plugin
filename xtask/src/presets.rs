//! Loads and validates `presets.toml`, the shipped encoder presets.

use std::collections::BTreeSet;
use std::path::Path;

use anyhow::{bail, Context as _, Result};
use serde::Deserialize;

use crate::catalog::Catalog;

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Preset {
    pub id: String,
    pub label: String,
    pub long_label: String,
    pub kind: Kind,
    /// Ordered Flight Instruments tabs; the first is where the dial starts.
    pub items: Vec<String>,
}

#[derive(Clone, Copy, Debug, Deserialize, PartialEq, Eq)]
pub enum Kind {
    Instruments,
}

impl Kind {
    pub fn as_str(self) -> &'static str {
        match self {
            Kind::Instruments => "Instruments",
        }
    }
}

/// The Flight Instruments tabs, spelled as the plugin's `fd_start` setting spells them.
pub const INSTRUMENT_TABS: [&str; 6] = ["all", "hdg", "spd", "alt", "atm", "g"];

// The character budget of a 72 px strip title.
const LABEL_MAX: usize = 8;

pub fn parse(root: &Path) -> Result<Vec<Preset>> {
    #[derive(Deserialize)]
    struct Presets {
        preset: Vec<Preset>,
    }

    let path = root.join("presets.toml");
    let text =
        std::fs::read_to_string(&path).with_context(|| format!("reading {}", path.display()))?;
    let presets: Presets =
        toml::from_str(&text).with_context(|| format!("parsing {}", path.display()))?;
    Ok(presets.preset)
}

pub fn load(root: &Path, _catalog: &Catalog) -> Result<Vec<Preset>> {
    let presets = parse(root)?;
    validate(&presets)?;
    Ok(presets)
}

pub fn validate(presets: &[Preset]) -> Result<()> {
    let ids: BTreeSet<&str> = presets.iter().map(|preset| preset.id.as_str()).collect();
    if ids.len() != presets.len() {
        bail!("presets.toml contains a duplicate `id`");
    }

    let labels: BTreeSet<&str> = presets.iter().map(|preset| preset.label.as_str()).collect();
    if labels.len() != presets.len() {
        bail!(
            "presets.toml contains a duplicate `label`; the strip title is all that distinguishes \
             two presets on hardware"
        );
    }

    for preset in presets {
        let width = preset.label.chars().count();
        if width > LABEL_MAX {
            bail!(
                "presets.toml: `{}` label {:?} is {width} chars; a 72 px strip title fits \
                 {LABEL_MAX}",
                preset.id,
                preset.label
            );
        }

        if preset.items.is_empty() {
            bail!(
                "presets.toml: preset `{}` has no items; an encoder with nothing to select or \
                 page through is a dead dial",
                preset.id
            );
        }

        let unique: BTreeSet<&str> = preset.items.iter().map(String::as_str).collect();
        if unique.len() != preset.items.len() {
            bail!(
                "presets.toml: preset `{}` lists the same tab twice",
                preset.id
            );
        }

        if let Some(item) = preset
            .items
            .iter()
            .find(|item| !INSTRUMENT_TABS.contains(&item.as_str()))
        {
            bail!(
                "presets.toml: Instruments preset `{}` cites `{item}`, which is not a Flight \
                 Instruments tab ({})",
                preset.id,
                INSTRUMENT_TABS.join(", ")
            );
        }
    }

    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::root;

    fn catalog() -> Catalog {
        Catalog::load(&root()).expect("the checked-in input files parse")
    }

    #[test]
    fn an_unknown_kind_does_not_parse() {
        let error = toml::from_str::<Preset>(
            r#"
            id         = "instruments"
            label      = "INSTR"
            long_label = "Flight Instruments"
            kind       = "Knob"
            items      = ["all"]
            "#,
        )
        .expect_err("`Knob` is not an encoder type");
        assert!(
            error.to_string().contains("unknown variant"),
            "unexpected error: {error}"
        );
    }

    #[test]
    fn the_shipped_presets_load() {
        let presets = load(&root(), &catalog()).expect("presets.toml is valid");
        let labels: Vec<&str> = presets.iter().map(|preset| preset.label.as_str()).collect();
        assert_eq!(labels, ["INSTR"]);
    }
}
