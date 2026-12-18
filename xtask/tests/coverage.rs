use xtask::assets;
use xtask::catalog::{Access, Catalog, Toggle};
use xtask::presets::{self, Kind, Preset};

fn catalog() -> Catalog {
    Catalog::load(&xtask::root()).expect("loading the catalog")
}

fn inputs() -> assets::Inputs {
    assets::Inputs::load(&xtask::root()).expect("loading the input tables")
}

fn shipped() -> Vec<Preset> {
    presets::parse(&xtask::root()).expect("parsing presets.toml")
}

fn preset(id: &str, kind: Kind, items: &[&str]) -> Preset {
    Preset {
        id: id.to_string(),
        label: id.to_uppercase(),
        long_label: id.to_string(),
        kind,
        items: items.iter().map(|item| item.to_string()).collect(),
    }
}

fn rejection(presets: &[Preset]) -> String {
    let error =
        presets::validate(presets).expect_err("validate accepted a preset it should have rejected");
    format!("{error:#}")
}

#[test]
fn the_shipped_presets_pass() {
    presets::validate(&shipped()).expect("the checked-in presets are valid");
}

#[test]
fn the_shipped_presets_match_the_design_table() {
    let shipped = shipped();
    let actual: Vec<(&str, Kind, Vec<&str>)> = shipped
        .iter()
        .map(|preset| {
            (
                preset.label.as_str(),
                preset.kind,
                preset.items.iter().map(String::as_str).collect(),
            )
        })
        .collect();
    assert_eq!(actual, vec![("INSTR", Kind::Instruments, vec!["all"])]);
}

#[test]
fn the_all_power_field_is_the_derived_aggregate() {
    let catalog = catalog();
    let all = catalog
        .fields
        .iter()
        .find(|field| field.id == "pwr_all")
        .expect("`v_power_toggle` needs the derived pwr_all field");
    assert_eq!(
        all.access.tag(),
        "Toggle",
        "pwr_all exists to give `v_power_toggle` a display field; ReadOnly makes it inert"
    );
}

#[test]
fn rejects_an_instruments_item_that_is_not_a_view() {
    let message = rejection(&[preset("fuel", Kind::Instruments, &["fuel", "h2_fuel"])]);
    assert!(
        message.contains("not a Flight"),
        "unexpected rejection: {message}"
    );
}

#[test]
fn rejects_an_empty_preset() {
    let message = rejection(&[preset("empty", Kind::Instruments, &[])]);
    assert!(
        message.contains("no items"),
        "unexpected rejection: {message}"
    );
}

#[test]
fn rejects_a_repeated_item() {
    let message = rejection(&[preset("instr", Kind::Instruments, &["alt", "alt"])]);
    assert!(
        message.contains("same tab twice"),
        "unexpected rejection: {message}"
    );
}

#[test]
fn rejects_two_presets_sharing_an_id() {
    let message = rejection(&[
        preset("instr", Kind::Instruments, &["all"]),
        preset("instr", Kind::Instruments, &["alt"]),
    ]);
    assert!(
        message.contains("duplicate `id`"),
        "unexpected rejection: {message}"
    );
}

#[test]
fn rejects_two_presets_sharing_a_label() {
    let mut second = preset("alt", Kind::Instruments, &["alt"]);
    second.label = "INSTR".to_string();
    let message = rejection(&[preset("instr", Kind::Instruments, &["all"]), second]);
    assert!(
        message.contains("duplicate `label`"),
        "unexpected rejection: {message}"
    );
}

#[test]
fn rejects_a_strip_title_too_wide_for_the_panel() {
    let mut wide = preset("instr", Kind::Instruments, &["all"]);
    wide.label = "INSTRUMENTS".to_string();
    let message = rejection(&[wide]);
    assert!(message.contains("chars"), "unexpected rejection: {message}");
}

#[test]
fn every_action_has_a_label_and_an_icon() {
    let catalog = catalog();
    for action in &catalog.actions {
        let asset = catalog
            .assets
            .iter()
            .find(|asset| asset.action == action.name)
            .unwrap_or_else(|| panic!("`{}` has no assets.toml entry", action.name));
        assert!(!asset.label.is_empty(), "`{}` has no label", action.name);
        assert!(!asset.icon.is_empty(), "`{}` has no icon", action.name);
    }
}

#[test]
fn every_field_binding_names_an_action_that_exists() {
    let catalog = catalog();
    for field in &catalog.fields {
        for action in bindings(&field.access) {
            assert!(
                catalog.actions.iter().any(|entry| entry.name == action),
                "`{}` binds `{action}`, which actions.toml does not list",
                field.id
            );
        }
    }
}

fn bindings(access: &Access) -> Vec<&str> {
    match access {
        Access::ReadOnly => Vec::new(),
        Access::Toggle(Toggle::Action(action) | Toggle::Inverted { action, .. }) => vec![action],
        Access::Cycle { forward, back } => vec![forward, back],
    }
}

#[test]
fn the_shipped_artwork_is_complete() {
    assets::check_art(&xtask::plugin_dir(), &inputs())
        .expect("every icon and state image is bundled");
}

#[test]
fn every_action_still_has_art_with_only_the_fallback_set_present() {
    let inputs = inputs();
    let stripped = tempfile::tempdir().expect("a temp dir");
    for relative in assets::fallback_files(&inputs.actions) {
        let path = stripped.path().join(relative);
        std::fs::create_dir_all(path.parent().expect("a parent")).expect("creating the directory");
        std::fs::write(&path, b"").expect("writing the file");
    }

    let bundle = xtask::plugin_dir();
    for action in &inputs.actions {
        let declared = inputs.asset(&action.name).map(|asset| asset.icon.as_str());
        let resolved = assets::icon(stripped.path(), &action.name, declared);
        assert!(
            resolved.starts_with(assets::FALLBACK_DIR),
            "`{}` resolves to {resolved} with no other art present",
            action.name
        );
        assert!(
            bundle.join(format!("{resolved}.png")).is_file(),
            "`{}` falls back to {resolved}, which is not in the bundle",
            action.name
        );
    }
}

#[test]
fn every_multi_state_field_has_art_for_every_one_of_its_states() {
    let bundle = xtask::plugin_dir();

    let mut checked = 0;
    for (field, shape) in assets::STATE_ART {
        for state in shape.states() {
            let path = assets::state_art_path(field, state);
            assert!(
                bundle.join(&path).is_file(),
                "`{field}` has no artwork for its `{state}` state — {path} is not in the bundle"
            );
            checked += 1;
        }
    }
    assert_eq!(
        checked, 93,
        "3 deployment fields x 5 + 26 settled fields x 3"
    );
}

#[test]
fn every_toggleable_field_has_state_art_declared() {
    let inputs = inputs();
    for field in &inputs.fields {
        if field.access.tag() == "ReadOnly" {
            continue;
        }
        assert!(
            assets::shape(&field.id).is_some(),
            "`{}` is toggleable and has no state art at all; add it to `STATE_ART`",
            field.id
        );
    }
    assets::state_art_files(&inputs.fields).expect("STATE_ART and fields.toml agree");
}

#[test]
fn rejects_a_bundle_missing_one_state_image() {
    let inputs = inputs();
    let bundle = tempfile::tempdir().expect("a temp dir");

    let mut required = assets::fallback_files(&inputs.actions);
    required.extend(assets::state_art_files(&inputs.fields).expect("the state art list"));
    for relative in &required {
        let path = bundle.path().join(relative);
        std::fs::create_dir_all(path.parent().expect("a parent")).expect("creating the directory");
        std::fs::write(&path, b"").expect("writing the file");
    }
    assets::check_art(bundle.path(), &inputs).expect("a complete bundle passes");

    let deleted = assets::state_art_path("gear", "deploying");
    std::fs::remove_file(bundle.path().join(&deleted)).expect("removing one image");

    let error = assets::check_art(bundle.path(), &inputs).expect_err("a hole in the set passed");
    let message = format!("{error:#}");
    assert!(
        message.contains(&deleted) && message.contains("state images are missing"),
        "the failure must name the state that is missing, and did not: {message}"
    );
}

#[test]
fn rejects_a_bundle_missing_one_fallback_icon() {
    let inputs = inputs();
    let bundle = tempfile::tempdir().expect("a temp dir");

    let mut required = assets::fallback_files(&inputs.actions);
    required.extend(assets::state_art_files(&inputs.fields).expect("the state art list"));
    let deleted = assets::fallback_files(&inputs.actions)[0].clone();
    for relative in required.iter().filter(|path| **path != deleted) {
        let path = bundle.path().join(relative);
        std::fs::create_dir_all(path.parent().expect("a parent")).expect("creating the directory");
        std::fs::write(&path, b"").expect("writing the file");
    }

    let error = assets::check_art(bundle.path(), &inputs).expect_err("a hole in the set passed");
    let message = format!("{error:#}");
    assert!(
        message.contains(&deleted) && message.contains("no fallback icon"),
        "unexpected rejection: {message}"
    );
}
