//! Action artwork: which files must exist, which copy wins, and the per-state variants.

use std::collections::BTreeSet;
use std::path::Path;

use anyhow::{bail, Context as _, Result};
use serde::{Deserialize, Serialize};

use crate::catalog::{Access, Action, Asset, Field, Toggle};

pub const FALLBACK_DIR: &str = "imgs/fallback";

pub const DERIVED_DIR: &str = "imgs/derived";

pub const GLYPH_SOURCES: &str = "tools/sc-icons";

pub const GLYPH_DIR: &str = "imgs/sc";

const GLYPH_SIZE: u32 = 144;

/// Slot 0 is `unknown`, not `off`: an absent or unrecognised reading must not claim "off".
pub const DEPLOYMENT_STATES: &[&str] = &["unknown", "off", "on", "deploying", "retracting"];

pub const SETTLED_STATES: &[&str] = &["unknown", "off", "on"];

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Shape {
    Deployment,
    Door,
    Availability,
    Bool,
}

impl Shape {
    #[must_use]
    pub fn states(self) -> &'static [&'static str] {
        match self {
            Shape::Deployment => DEPLOYMENT_STATES,
            Shape::Door | Shape::Availability | Shape::Bool => SETTLED_STATES,
        }
    }
}

pub const STATE_ART: &[(&str, Shape)] = &[
    ("gear", Shape::Deployment),
    ("vtol", Shape::Deployment),
    ("transformation", Shape::Deployment),
    ("doors_open", Shape::Door),
    ("doors_lock", Shape::Door),
    ("ifcs_coupled", Shape::Availability),
    ("ifcs_esp", Shape::Availability),
    ("ifcs_g_safe", Shape::Availability),
    ("ifcs_prox_assist", Shape::Availability),
    ("ifcs_cruise", Shape::Availability),
    ("ifcs_core", Shape::Availability),
    ("ifcs_command_behaviour", Shape::Availability),
    ("ifcs_stability", Shape::Availability),
    ("ifcs_gravity_comp", Shape::Availability),
    ("ifcs_wind_comp", Shape::Availability),
    ("ifcs_speed_limiter", Shape::Availability),
    ("wpn_gimbal", Shape::Bool),
    ("wpn_stagger", Shape::Bool),
    ("wpn_prec_lines", Shape::Bool),
    ("wpn_single_pip", Shape::Bool),
    ("wpn_lag_pip", Shape::Bool),
    ("wpn_pip_fade", Shape::Bool),
    ("wpn_magnified", Shape::Bool),
    ("lights", Shape::Bool),
    ("light_amp", Shape::Bool),
    ("pwr_all", Shape::Bool),
    ("pwr_engines", Shape::Bool),
    ("pwr_shields", Shape::Bool),
    ("pwr_weapons", Shape::Bool),
];

#[must_use]
pub fn shape(field_id: &str) -> Option<Shape> {
    STATE_ART
        .iter()
        .find(|(id, _)| *id == field_id)
        .map(|(_, shape)| *shape)
}

#[must_use]
pub fn fallback_icon(action: &str) -> String {
    format!("{FALLBACK_DIR}/{action}")
}

#[must_use]
pub fn state_art_path(field_id: &str, state: &str) -> String {
    format!("{DERIVED_DIR}/{field_id}_{state}.png")
}

/// The action a field's press fires; for a `Cycle`, the forward one, whose icon matches the title.
#[must_use]
pub fn bound_action(access: &Access) -> Option<&str> {
    match access {
        Access::ReadOnly => None,
        Access::Toggle(Toggle::Action(action) | Toggle::Inverted { action, .. }) => Some(action),
        Access::Cycle { forward, .. } => Some(forward),
    }
}

/// The declared art if on disk, else the generated fallback; callers cannot tell which won.
#[must_use]
pub fn icon(bundle: &Path, action: &str, declared: Option<&str>) -> String {
    match declared {
        Some(path) if bundle.join(format!("{path}.png")).is_file() => path.to_string(),
        _ => fallback_icon(action),
    }
}

#[must_use]
pub fn fallback_files(actions: &[Action]) -> Vec<String> {
    actions
        .iter()
        .map(|action| format!("{}.png", fallback_icon(&action.name)))
        .collect()
}

/// Every derived state image that must exist; fails if [`STATE_ART`] and `fields.toml` disagree.
pub fn state_art_files(fields: &[Field]) -> Result<Vec<String>> {
    let toggleable: BTreeSet<&str> = fields
        .iter()
        .filter(|field| field.access.tag() != "ReadOnly")
        .map(|field| field.id.as_str())
        .collect();
    let declared: BTreeSet<&str> = STATE_ART.iter().map(|(id, _)| *id).collect();

    let undeclared: Vec<&str> = toggleable.difference(&declared).copied().collect();
    if !undeclared.is_empty() {
        bail!(
            "{} fields.toml entries are toggleable but have no state art at all:\n  {}\n\
             A state-toggle key bound to one renders the same picture in every slot. Add each to \
             `STATE_ART` in xtask/src/assets.rs with its proto shape, then re-run \
             `cargo xtask asset-art`.",
            undeclared.len(),
            undeclared.join(", ")
        );
    }

    let orphaned: Vec<&str> = declared.difference(&toggleable).copied().collect();
    if !orphaned.is_empty() {
        bail!(
            "`STATE_ART` names {} fields that fields.toml does not offer as toggleable:\n  {}\n\
             Either the field was removed or its `access` became ReadOnly, in which case the row \
             in xtask/src/assets.rs goes too — a ReadOnly field is never offered in the \
             state-toggle picker, so nothing can ever show this art.",
            orphaned.len(),
            orphaned.join(", ")
        );
    }

    let mut paths = Vec::new();
    for (field_id, shape) in STATE_ART {
        for state in shape.states() {
            paths.push(state_art_path(field_id, state));
        }
    }
    Ok(paths)
}

pub fn check_art(bundle: &Path, inputs: &Inputs) -> Result<()> {
    let missing = |files: Vec<String>| -> Vec<String> {
        files
            .into_iter()
            .filter(|relative| !bundle.join(relative).is_file())
            .collect()
    };

    let icons = missing(fallback_files(&inputs.actions));
    if !icons.is_empty() {
        bail!(
            "{} of {} actions have no fallback icon:\n{}\n\n\
             Every action needs one. Redraw them with:\n  cargo xtask asset-art",
            icons.len(),
            inputs.actions.len(),
            listing(&icons)
        );
    }

    let required = state_art_files(&inputs.fields)?;
    let states = missing(required.clone());
    if !states.is_empty() {
        bail!(
            "{} of {} state images are missing:\n{}\n\n\
             Each is one slot of a state-toggle key. A key whose art is absent for the state the \
             ship is actually in renders blank at exactly the moment the pilot is looking at it. \
             Redraw them with:\n  cargo xtask asset-art",
            states.len(),
            required.len(),
            listing(&states)
        );
    }
    Ok(())
}

fn listing(paths: &[String]) -> String {
    const SHOWN: usize = 8;

    let mut out = String::new();
    for path in paths.iter().take(SHOWN) {
        out.push_str(&format!("  {path}\n"));
    }
    if paths.len() > SHOWN {
        out.push_str(&format!("  … and {} more\n", paths.len() - SHOWN));
    }
    out.trim_end().to_string()
}

#[derive(Debug, Serialize)]
pub struct FallbackJob {
    pub file: String,
    pub action: String,
    pub category: String,
    pub label: String,
    pub provisional: bool,
    pub glyph: Option<String>,
    pub danger: bool,
}

#[derive(Debug, Serialize)]
pub struct DerivedJob {
    pub file: String,
    pub source: String,
    pub field: String,
    pub action: String,
    pub state: String,
    pub label: String,
}

#[derive(Debug, Serialize)]
pub struct Plan {
    pub bundle: String,
    pub fallback: Vec<FallbackJob>,
    pub derived: Vec<DerivedJob>,
}

pub struct Inputs {
    pub actions: Vec<Action>,
    pub assets: Vec<Asset>,
    pub fields: Vec<Field>,
}

impl Inputs {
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
        let fields: Fields = read_toml(&root.join(crate::catalog::FIELDS_TOML))?;

        Ok(Inputs {
            actions: actions.action,
            assets: assets.asset,
            fields: fields.field,
        })
    }

    /// What `assets.toml` declares for `action`, or `None` if it has no entry yet.
    #[must_use]
    pub fn asset(&self, action: &str) -> Option<&Asset> {
        self.assets.iter().find(|asset| asset.action == action)
    }

    fn field(&self, id: &str) -> Option<&Field> {
        self.fields.iter().find(|field| field.id == id)
    }
}

pub fn plan(root: &Path, bundle: &Path) -> Result<Plan> {
    let inputs = Inputs::load(root)?;
    state_art_files(&inputs.fields)?;

    let fallback = inputs
        .actions
        .iter()
        .map(|action| {
            let asset = inputs.asset(&action.name);
            FallbackJob {
                file: format!("{}.png", fallback_icon(&action.name)),
                action: action.name.clone(),
                category: action.category.clone(),
                label: asset.map_or_else(|| provisional_label(&action.name), |a| a.label.clone()),
                provisional: asset.is_none(),
                glyph: asset
                    .and_then(|a| a.glyph.as_deref())
                    .filter(|g| root.join(GLYPH_SOURCES).join(g).is_file())
                    .map(glyph_png),
                danger: asset.is_some_and(|a| a.danger),
            }
        })
        .collect();

    let mut derived = Vec::new();
    for (field_id, shape) in STATE_ART {
        let field = inputs
            .field(field_id)
            .with_context(|| format!("`STATE_ART` names `{field_id}`, which fields.toml lacks"))?;
        let action = bound_action(&field.access)
            .with_context(|| format!("`{field_id}` is toggleable but names no action"))?;
        let declared = inputs.asset(action).map(|asset| asset.icon.as_str());
        let source = format!("{}.png", icon(bundle, action, declared));

        for state in shape.states() {
            derived.push(DerivedJob {
                file: state_art_path(field_id, state),
                source: source.clone(),
                field: (*field_id).to_string(),
                action: action.to_string(),
                state: (*state).to_string(),
                label: field.label.clone(),
            });
        }
    }

    Ok(Plan {
        bundle: bundle.display().to_string(),
        fallback,
        derived,
    })
}

/// The bundle-relative PNG that `render_glyphs` writes for a source under [`GLYPH_SOURCES`].
#[must_use]
pub fn glyph_png(source: &str) -> String {
    let stem = source.rsplit_once('.').map_or(source, |(stem, _)| stem);
    format!("{GLYPH_DIR}/{stem}.png")
}

/// Every source file under [`GLYPH_SOURCES`], relative to it, sorted.
/// Returns an empty list if `tools/sc-icons/` is absent (no CIG icons supplied locally).
pub fn glyph_sources(root: &Path) -> Result<Vec<String>> {
    let base = root.join(GLYPH_SOURCES);
    if !base.is_dir() {
        return Ok(Vec::new());
    }
    let mut found = Vec::new();
    let mut pending = vec![base.clone()];
    while let Some(dir) = pending.pop() {
        for entry in
            std::fs::read_dir(&dir).with_context(|| format!("listing {}", dir.display()))?
        {
            let path = entry?.path();
            if path.is_dir() {
                pending.push(path);
            } else if matches!(
                path.extension().and_then(|e| e.to_str()),
                Some("svg" | "png")
            ) {
                let relative = path.strip_prefix(&base).expect("walked from the base");
                found.push(relative.to_string_lossy().replace('\\', "/"));
            }
        }
    }
    found.sort();
    Ok(found)
}

/// Renders every glyph source as a white silhouette on transparent, centred in a square.
pub fn render_glyphs(root: &Path, bundle: &Path) -> Result<usize> {
    let sources = glyph_sources(root)?;
    for source in &sources {
        let path = root.join(GLYPH_SOURCES).join(source);
        let pixmap = if source.ends_with(".svg") {
            render_svg(&path)?
        } else {
            tiny_skia::Pixmap::load_png(&path)
                .with_context(|| format!("reading {}", path.display()))?
        };
        let png = silhouette(&pixmap)?
            .encode_png()
            .context("encoding a glyph")?;
        let out = bundle.join(glyph_png(source));
        std::fs::create_dir_all(out.parent().expect("a glyph has a directory"))?;
        std::fs::write(&out, png).with_context(|| format!("writing {}", out.display()))?;
    }
    Ok(sources.len())
}

pub(crate) fn render_svg(path: &Path) -> Result<tiny_skia::Pixmap> {
    let data = std::fs::read(path).with_context(|| format!("reading {}", path.display()))?;
    let tree = resvg::usvg::Tree::from_data(&data, &resvg::usvg::Options::default())
        .with_context(|| format!("{} is not valid SVG", path.display()))?;
    let size = tree.size();
    let scale = GLYPH_SIZE as f32 / size.width().max(size.height());
    let (dx, dy) = (
        (GLYPH_SIZE as f32 - size.width() * scale) / 2.0,
        (GLYPH_SIZE as f32 - size.height() * scale) / 2.0,
    );
    let mut pixmap =
        tiny_skia::Pixmap::new(GLYPH_SIZE, GLYPH_SIZE).context("allocating a glyph")?;
    resvg::render(
        &tree,
        tiny_skia::Transform::from_row(scale, 0.0, 0.0, scale, dx, dy),
        &mut pixmap.as_mut(),
    );
    Ok(pixmap)
}

fn silhouette(source: &tiny_skia::Pixmap) -> Result<tiny_skia::Pixmap> {
    let mut out =
        tiny_skia::Pixmap::new(source.width(), source.height()).context("allocating a glyph")?;
    for (pixel, from) in out.pixels_mut().iter_mut().zip(source.pixels()) {
        let alpha = from.alpha();
        *pixel = tiny_skia::PremultipliedColorU8::from_rgba(alpha, alpha, alpha, alpha)
            .expect("white premultiplied by its own alpha is valid");
    }
    Ok(out)
}

fn provisional_label(action: &str) -> String {
    action
        .strip_prefix("v_")
        .unwrap_or(action)
        .replace('_', " ")
        .to_uppercase()
}

fn read_toml<T: serde::de::DeserializeOwned>(path: &Path) -> Result<T> {
    let text =
        std::fs::read_to_string(path).with_context(|| format!("reading {}", path.display()))?;
    toml::from_str(&text).with_context(|| format!("parsing {}", path.display()))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::root;

    fn inputs() -> Inputs {
        Inputs::load(&root()).expect("the checked-in input files parse")
    }

    #[test]
    fn the_state_counts_are_the_ones_the_design_table_gives() {
        let expected = [
            ("gear", 5),
            ("vtol", 5),
            ("transformation", 5),
            ("doors_open", 3),
            ("doors_lock", 3),
            ("ifcs_coupled", 3),
            ("ifcs_esp", 3),
            ("ifcs_g_safe", 3),
            ("ifcs_prox_assist", 3),
            ("lights", 3),
            ("pwr_all", 3),
            ("light_amp", 3),
            ("pwr_engines", 3),
            ("pwr_shields", 3),
            ("pwr_weapons", 3),
            ("ifcs_cruise", 3),
            ("ifcs_core", 3),
            ("ifcs_command_behaviour", 3),
            ("ifcs_stability", 3),
            ("ifcs_gravity_comp", 3),
            ("ifcs_wind_comp", 3),
            ("ifcs_speed_limiter", 3),
            ("wpn_gimbal", 3),
            ("wpn_stagger", 3),
            ("wpn_prec_lines", 3),
            ("wpn_single_pip", 3),
            ("wpn_lag_pip", 3),
            ("wpn_pip_fade", 3),
            ("wpn_magnified", 3),
        ];
        for (field, count) in expected {
            let shape = shape(field).unwrap_or_else(|| panic!("`{field}` has a shape"));
            assert_eq!(shape.states().len(), count, "`{field}`");
        }
        assert_eq!(
            STATE_ART.len(),
            expected.len(),
            "a field gained or lost art"
        );
    }

    #[test]
    fn unknown_is_a_state_of_its_own_in_every_shape() {
        for (field, shape) in STATE_ART {
            let states = shape.states();
            assert_eq!(states[0], "unknown", "`{field}` does not lead with unknown");
            assert_eq!(states[1], "off", "`{field}`'s second slot is not off");
            assert_ne!(states[0], states[1]);
        }
    }

    #[test]
    fn the_state_names_are_the_runtimes_slot_order() {
        assert_eq!(
            DEPLOYMENT_STATES,
            ["unknown", "off", "on", "deploying", "retracting"]
        );
        assert_eq!(SETTLED_STATES, &DEPLOYMENT_STATES[..3]);
    }

    #[test]
    fn every_toggleable_field_has_state_art_and_nothing_else_does() {
        let files = state_art_files(&inputs().fields).expect("the tables agree");
        assert_eq!(files.len(), 93);

        let unique: BTreeSet<&String> = files.iter().collect();
        assert_eq!(unique.len(), files.len(), "two states resolve to one file");
    }

    #[test]
    fn a_toggleable_field_with_no_art_is_rejected() {
        let mut fields = inputs().fields;
        let mut invented = fields
            .iter()
            .position(|field| field.id == "pwr_coolers")
            .map(|index| fields.remove(index))
            .expect("pwr_coolers is a ReadOnly field in fields.toml");
        invented.access = Access::Toggle(Toggle::Action("v_power_toggle_coolers".to_string()));
        fields.push(invented);

        let error = state_art_files(&fields).expect_err("a toggleable field with no art passed");
        let message = format!("{error:#}");
        assert!(
            message.contains("pwr_coolers") && message.contains("no state art"),
            "unexpected rejection: {message}"
        );
    }

    #[test]
    fn a_state_art_row_for_a_field_that_is_no_longer_toggleable_is_rejected() {
        let mut fields = inputs().fields;
        fields.retain(|field| field.id != "gear");

        let error = state_art_files(&fields).expect_err("art for a departed field passed");
        let message = format!("{error:#}");
        assert!(
            message.contains("gear") && message.contains("does not offer"),
            "unexpected rejection: {message}"
        );
    }

    #[test]
    fn every_declared_glyph_has_a_source_and_renders() {
        let sources = glyph_sources(&root()).expect("tools/sc-icons lists");
        if sources.is_empty() {
            // CIG action icons are intentionally excluded from this repository.
            return;
        }
        let inputs = inputs();
        let declared: Vec<&str> = inputs
            .assets
            .iter()
            .filter_map(|asset| asset.glyph.as_deref())
            .collect();
        assert!(!declared.is_empty());
        for glyph in &declared {
            assert!(
                sources.iter().any(|source| source == glyph),
                "assets.toml names glyph `{glyph}`, which tools/sc-icons lacks"
            );
        }

        let bundle = tempfile::tempdir().expect("a temp dir");
        assert_eq!(
            render_glyphs(&root(), bundle.path()).expect("renders"),
            sources.len()
        );
        let png = bundle.path().join(glyph_png(declared[0]));
        let pixmap = tiny_skia::Pixmap::load_png(&png).expect("a glyph PNG");
        assert!(
            pixmap
                .pixels()
                .iter()
                .any(|p| p.alpha() == 255 && p.red() == 255),
            "the glyph has no solid white"
        );
    }

    #[test]
    fn a_glyph_png_drops_the_source_extension() {
        assert_eq!(glyph_png("3-ship/door.svg"), "imgs/sc/3-ship/door.png");
    }

    #[test]
    fn every_action_gets_exactly_one_fallback_icon() {
        let inputs = inputs();
        let files = fallback_files(&inputs.actions);
        assert_eq!(files.len(), inputs.actions.len());

        let unique: BTreeSet<&String> = files.iter().collect();
        assert_eq!(unique.len(), files.len(), "two actions share a fallback");
        assert!(files.iter().all(|file| file.starts_with(FALLBACK_DIR)));
    }

    #[test]
    fn declared_art_wins_when_it_is_there_and_the_fallback_wins_when_it_is_not() {
        let bundle = tempfile::tempdir().expect("a temp dir");
        let declared = "imgs/custom/flight/landing-gear";

        assert_eq!(
            icon(bundle.path(), "v_toggle_landing_system", Some(declared)),
            fallback_icon("v_toggle_landing_system"),
            "a declared path with no file behind it must not be returned"
        );

        let file = bundle.path().join(format!("{declared}.png"));
        std::fs::create_dir_all(file.parent().expect("a parent")).expect("creating the directory");
        std::fs::write(&file, b"").expect("writing the file");
        assert_eq!(
            icon(bundle.path(), "v_toggle_landing_system", Some(declared)),
            declared
        );

        assert_eq!(
            icon(bundle.path(), "v_eject", None),
            fallback_icon("v_eject")
        );
    }

    #[test]
    fn every_action_resolves_to_the_fallback_set_with_no_declared_art_present() {
        let empty = tempfile::tempdir().expect("a temp dir");
        let inputs = inputs();
        for action in &inputs.actions {
            let declared = inputs.asset(&action.name).map(|asset| asset.icon.as_str());
            let resolved = icon(empty.path(), &action.name, declared);
            assert_eq!(
                resolved,
                fallback_icon(&action.name),
                "`{}` has nowhere to fall back to",
                action.name
            );
        }
    }

    #[test]
    fn the_plan_resolves_every_state_and_names_the_forward_action_of_a_cycle() {
        let plan = plan(&root(), &crate::plugin_dir()).expect("a plan over the checked-in tables");
        assert_eq!(plan.fallback.len(), 193);
        assert_eq!(plan.derived.len(), 93);

        let transformation: Vec<&DerivedJob> = plan
            .derived
            .iter()
            .filter(|job| job.field == "transformation")
            .collect();
        assert_eq!(transformation.len(), 5);
        for job in transformation {
            assert_eq!(job.action, "v_transform_deploy");
        }
    }

    #[test]
    fn a_provisional_label_is_the_action_name_and_not_a_guess() {
        assert_eq!(
            provisional_label("v_toggle_landing_system"),
            "TOGGLE LANDING SYSTEM"
        );
        assert_eq!(provisional_label("emote_wave"), "EMOTE WAVE");
    }
}
