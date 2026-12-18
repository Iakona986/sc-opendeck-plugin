//! The annunciator art contract: which frames must exist, named `<system>_<state>_<phase>.png`.

use anyhow::{bail, Result};

use crate::catalog::Catalog;

pub const DIR: &str = "imgs/ann";

pub const SYSTEM_PREFIX: &str = "ann_";

pub const SYSTEM_COUNT: usize = 10;

pub const STATES: &[(&str, &[&str])] = &[
    ("off", &["steady"]),
    ("nominal", &["steady"]),
    ("caution", &["steady"]),
    ("warning", &["steady"]),
    ("flash-minor", &["on", "off"]),
    ("flash-major", &["on", "off"]),
];

pub const STALE_PHASE: &str = "stale";

pub fn systems(catalog: &Catalog) -> Result<Vec<&str>> {
    let found: Vec<&str> = catalog
        .fields
        .iter()
        .filter_map(|field| field.id.strip_prefix(SYSTEM_PREFIX))
        .collect();

    if found.len() != SYSTEM_COUNT {
        bail!(
            "fields.toml has {} `{SYSTEM_PREFIX}*` entries; the warning panel has exactly \
             {SYSTEM_COUNT}",
            found.len()
        );
    }
    Ok(found)
}

pub fn label<'a>(catalog: &'a Catalog, system: &str) -> Option<&'a str> {
    let id = format!("{SYSTEM_PREFIX}{system}");
    catalog
        .fields
        .iter()
        .find(|field| field.id == id)
        .map(|field| field.label.as_str())
}

/// The bundle-relative path of one frame, extension included.
#[must_use]
pub fn frame_path(system: &str, state: &str, phase: &str) -> String {
    format!("{DIR}/{system}_{state}_{phase}.png")
}

pub fn image_files(catalog: &Catalog) -> Result<Vec<String>> {
    let mut paths = Vec::new();
    for system in systems(catalog)? {
        for (state, phases) in STATES {
            for phase in phases.iter().chain(std::iter::once(&STALE_PHASE)) {
                paths.push(frame_path(system, state, phase));
            }
        }
    }
    Ok(paths)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::root;

    fn catalog() -> Catalog {
        Catalog::load(&root()).expect("the checked-in input files parse")
    }

    #[test]
    fn the_panel_has_the_ten_systems_the_proto_declares() {
        assert_eq!(
            systems(&catalog()).expect("ten systems"),
            ["pwr", "wpn", "thr", "shld", "cool", "qdrv", "radr", "prox", "hit", "misl"]
        );
    }

    #[test]
    fn every_system_carries_a_label_for_its_art() {
        let catalog = catalog();
        for system in systems(&catalog).expect("ten systems") {
            let label = label(&catalog, system).expect("a label");
            assert!(!label.is_empty(), "{system} has no label to draw");
        }
    }

    #[test]
    fn the_frame_set_is_eight_live_and_six_stale_per_system() {
        let files = image_files(&catalog()).expect("the frame list");
        assert_eq!(files.len(), 140);

        let stale = files
            .iter()
            .filter(|path| path.ends_with("_stale.png"))
            .count();
        assert_eq!(stale, SYSTEM_COUNT * STATES.len());
    }

    #[test]
    fn frame_names_are_unique() {
        let files = image_files(&catalog()).expect("the frame list");
        let unique: std::collections::BTreeSet<&String> = files.iter().collect();
        assert_eq!(unique.len(), files.len(), "two states resolve to one file");
    }

    #[test]
    fn the_state_names_match_the_manifests_slot_order() {
        let states: Vec<&str> = STATES.iter().map(|(state, _)| *state).collect();
        assert_eq!(
            states,
            [
                "off",
                "nominal",
                "caution",
                "warning",
                "flash-minor",
                "flash-major"
            ]
        );
    }
}
