//! Build tasks: sync the action allowlist from game source, and generate the plugin's files.

pub mod action_icons;
pub mod actions_js;
pub mod ann;
pub mod art;
pub mod assets;
pub mod assistant;
pub mod brand_art;
pub mod catalog;
pub mod decks;
pub mod fields_js;
pub mod folder_art;
pub mod generate;
pub mod icons;
pub mod manifest;
pub mod package;
pub mod pi_html;
pub mod presets;
pub mod presets_js;
pub mod profiles;

use std::path::{Path, PathBuf};

pub fn root() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR"))
        .parent()
        .expect("xtask/ always has a parent")
        .to_path_buf()
}

pub fn plugin_dir() -> PathBuf {
    root().join(format!("{}.sdPlugin", manifest::PLUGIN_UUID))
}
