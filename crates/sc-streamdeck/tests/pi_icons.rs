use std::path::{Path, PathBuf};
use std::process::Command;

fn property_inspector_dir() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../..")
        .join(sc_streamdeck::BUNDLE_DIR)
        .join("propertyinspector")
}

fn read(name: &str) -> String {
    let path = property_inspector_dir().join(name);
    std::fs::read_to_string(&path)
        .unwrap_or_else(|error| panic!("reading {}: {error}", path.display()))
}

#[test]
fn the_icon_harness_models_markup_that_exists() {
    let html = read("pi.html");
    for markup in [
        r#"<div data-icon-picker data-setting="meter_icon"></div>"#,
        r#"<script src="icons.js"></script>"#,
    ] {
        assert!(
            html.contains(markup),
            "tests/pi/icons.js builds `{markup}`, which pi.html does not spell that way"
        );
    }
    assert!(
        html.find("icons.js") < html.find(r#"<script src="pi.js">"#),
        "icons.js must load before pi.js reads it"
    );
}

/// In the app the picker's inner controls bubble `change` to it, and a generic reader would save
/// the div's meaningless value over the icon.
#[test]
fn every_generic_reader_skips_the_icon_picker() {
    let js = read("pi.js").replace("\r\n", "\n");
    for function in [
        "function applySettings()",
        "function bindInputs()",
        "function readInput(",
    ] {
        let start = js
            .find(function)
            .unwrap_or_else(|| panic!("pi.js has no `{function}`"));
        let body = &js[start + function.len()..];
        let end = body.find("\nfunction ").unwrap_or(body.len());
        assert!(
            body[..end].contains("dataset.iconPicker !== undefined"),
            "`{function}` does not skip `[data-icon-picker]` controls"
        );
    }
}

/// Every built-in the picker offers is one the plugin reads, previewed by its own art.
#[test]
fn the_picker_s_built_ins_are_the_plugin_s() {
    use sc_streamdeck::render::meter::{Hazard, Icon};
    let js = read("pi.js").replace("\r\n", "\n");
    let start = js
        .find("const BUILTIN_ICONS = [")
        .expect("pi.js lists its built-ins");
    let block = &js[start..start + js[start..].find("];").expect("the list ends")];
    let rows: Vec<(&str, &str)> = block
        .lines()
        .filter_map(|line| {
            let value = line.split("value: '").nth(1)?.split('\'').next()?;
            let id = line.split("id: '").nth(1)?.split('\'').next()?;
            Some((value, id))
        })
        .collect();
    let expected = [
        ("", Hazard::Visor, "radiation__Radiation"),
        ("common", Hazard::Common, "radiation__icon_common_radiation"),
        (
            "ringed",
            Hazard::Ringed,
            "radiation__icon_common_bio_hazard",
        ),
        (
            "damage",
            Hazard::Damage,
            "radiation__icon_common_status_widget_radiation_damage",
        ),
        ("suit", Hazard::Suit, "radiation__RadiationMan"),
        ("skull", Hazard::Skull, "radiation__icon_common_misc_hazard"),
    ];
    assert_eq!(rows.len(), expected.len(), "{rows:?}");
    for ((value, id), (want, hazard, stem)) in rows.into_iter().zip(expected) {
        assert_eq!(value, want);
        assert_eq!(id, format!("11-hazard/{stem}"));
        assert_eq!(
            Icon::read((!value.is_empty()).then_some(value)),
            Icon::Builtin(hazard)
        );
    }
}

#[test]
fn the_icon_picker_behaves() {
    let Ok(probe) = Command::new("node").arg("--version").output() else {
        eprintln!("SKIPPED: `node` is not on PATH, so tests/pi/icons.js did not run");
        return;
    };
    assert!(probe.status.success(), "`node --version` failed");

    let output = Command::new("node")
        .arg(Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/pi/icons.js"))
        .arg(property_inspector_dir())
        .output()
        .expect("running the icon picker harness");

    let stdout = String::from_utf8_lossy(&output.stdout);
    let stderr = String::from_utf8_lossy(&output.stderr);
    assert!(
        output.status.success(),
        "the icon picker harness failed:\n{stdout}\n{stderr}"
    );
    print!("{stdout}");
}
