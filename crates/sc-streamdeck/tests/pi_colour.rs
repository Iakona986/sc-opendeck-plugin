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
fn the_colour_harness_models_markup_that_exists() {
    let html = read("pi.html");
    for markup in [
        r#"<span data-colour data-setting="icon_color" data-default="role:accent" data-role-setting="icon_role"></span>"#,
        r#"<button type="button" data-reset-colours>"#,
    ] {
        assert!(
            html.contains(markup),
            "tests/pi/colour.js builds `{markup}`, which pi.html does not spell that way"
        );
    }
}

/// The stub DOM does not bubble `change`, so a generic reader that visits the control's span
/// cannot fail in the harness. In the app the inner `<select>` bubbles and `readInput` would save
/// the span's stale value.
#[test]
fn every_generic_reader_skips_the_colour_control() {
    let js = read("pi.js").replace("\r\n", "\n");
    let skip = "dataset.colour !== undefined";
    for function in [
        "function applySettings()",
        "function bindInputs()",
        "function readInput(",
        "function applyGlobalSettings()",
        "function showGlobal(",
        "function bindGlobals()",
    ] {
        let start = js
            .find(function)
            .unwrap_or_else(|| panic!("pi.js has no `{function}`"));
        let body = &js[start + function.len()..];
        let end = body.find("\nfunction ").unwrap_or(body.len());
        assert!(
            body[..end].contains(skip),
            "`{function}` does not skip `[data-colour]` controls"
        );
    }
}

#[test]
fn the_colour_control_behaves() {
    let Ok(probe) = Command::new("node").arg("--version").output() else {
        eprintln!("SKIPPED: `node` is not on PATH, so tests/pi/colour.js did not run");
        return;
    };
    assert!(probe.status.success(), "`node --version` failed");

    let output = Command::new("node")
        .arg(Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/pi/colour.js"))
        .arg(property_inspector_dir())
        .output()
        .expect("running the colour control harness");

    let stdout = String::from_utf8_lossy(&output.stdout);
    let stderr = String::from_utf8_lossy(&output.stderr);
    assert!(
        output.status.success(),
        "the colour control harness failed:\n{stdout}\n{stderr}"
    );
    print!("{stdout}");
}

/// Pickers in pi.html: 63 before the theme, 4 for the Ship Status key and dial, 2 for
/// navigation, 3 for gauge zones; the Theme rows and the intro glow are `data-global`.
const COLOUR_CONTROLS: usize = 72;

fn colour_controls(html: &str) -> Vec<&str> {
    html.split("<span data-colour ")
        .skip(1)
        .map(|rest| rest.split('>').next().unwrap_or(""))
        .collect()
}

fn attribute<'a>(tag: &'a str, name: &str) -> Option<&'a str> {
    let marker = format!("{name}=\"");
    let start = tag.find(&marker)? + marker.len();
    Some(&tag[start..start + tag[start..].find('"')?])
}

#[test]
fn every_picker_became_a_colour_control() {
    let html = read("pi.html");
    let settings = colour_controls(&html)
        .into_iter()
        .filter(|tag| attribute(tag, "data-setting").is_some())
        .count();
    // the trigger's icon_color was already one
    assert_eq!(settings, COLOUR_CONTROLS + 1);
    assert!(
        html.lines().all(
            |line| !(line.contains(r#"<input type="color""#) && line.contains("data-setting="))
        ),
        "a plain colour picker with a data-setting is left"
    );
}

#[test]
fn every_colour_control_default_is_a_role_or_hex() {
    use sc_streamdeck::style::Shade;
    let html = read("pi.html");
    for tag in colour_controls(&html) {
        for name in ["data-default", "data-default-switch"] {
            let Some(value) = attribute(tag, name) else {
                continue;
            };
            assert!(
                Shade::parse(value).is_some(),
                "`{tag}`: {name}=\"{value}\" is neither role:<role> nor #rrggbb"
            );
        }
        assert!(
            attribute(tag, "data-default").is_some(),
            "`{tag}` has no default"
        );
    }
}

/// Each setting's default, from the `style::color(…, Shade::…)` call that reads it.
const CALL_SITE_DEFAULTS: &[(&str, &str)] = &[
    ("accent_color", "role:accent"),
    ("active_color", "role:accent"),
    ("bg_color", "role:face"),
    ("critical_color", "role:danger"),
    ("crit_color", "role:danger"),
    ("danger_color", "role:danger"),
    ("droop_color", "#e8584a"),
    ("fi_color", "role:accent"),
    ("gk_demo_color", "role:caution"),
    ("gm_color", "role:accent"),
    ("icon_color", "role:accent"),
    ("idle_color", "role:label"),
    ("instr_color", "role:accent"),
    ("label_color", "role:label"),
    ("ms_color", "role:accent"),
    ("ms_obj_color", "#eec65a"),
    ("nav_color", "role:accent"),
    ("navd_spool_color", "role:caution"),
    ("nk_color", "role:accent"),
    ("off_color", "#2c3e55"),
    ("om_color", "role:accent"),
    ("on_color", "role:accent"),
    ("pl_color", "role:accent"),
    ("qt_active_color", "role:active"),
    ("qt_align_color", "role:caution"),
    ("qt_ready_color", "role:ready"),
    ("qt_travel_color", "role:mode"),
    ("recharge_color", "role:charge"),
    ("regen_color", "role:charge"),
    ("scm_color", "role:caution"),
    ("spatter_color", "#c8121c"),
    ("spool_color", "role:caution"),
    ("ss_color", "role:accent"),
    ("stealth_color", "role:mode"),
    ("trace_color", "role:active"),
    ("track_color", "role:track"),
    ("transient_color", "role:caution"),
    ("unknown_color", "role:absent"),
    ("value_color", "role:value"),
    ("warn_color", "role:caution"),
];

#[test]
fn colour_controls_default_to_the_role_their_call_site_uses() {
    let html = read("pi.html");
    let mut seen = std::collections::BTreeSet::new();
    for tag in colour_controls(&html) {
        let Some(setting) = attribute(tag, "data-setting") else {
            continue;
        };
        seen.insert(setting);
        let expected = CALL_SITE_DEFAULTS
            .iter()
            .find(|(name, _)| *name == setting)
            .unwrap_or_else(|| panic!("`{setting}` is not in CALL_SITE_DEFAULTS"))
            .1;
        assert_eq!(
            attribute(tag, "data-default"),
            Some(expected),
            "`{setting}`: {tag}"
        );
    }
    for (name, _) in CALL_SITE_DEFAULTS {
        assert!(seen.contains(name), "`{name}` has no control in pi.html");
    }
    let on = colour_controls(&html)
        .into_iter()
        .find(|tag| attribute(tag, "data-setting") == Some("on_color"))
        .expect("an On colour control");
    assert_eq!(attribute(on, "data-default-switch"), Some("role:ready"));
}

#[test]
fn a_reset_button_sits_only_in_a_group_of_two_or_more_colours() {
    let html = read("pi.html");
    let mut buttons = 0;
    for group in html.split("<details").skip(1) {
        let group = group.split("</details>").next().unwrap_or("");
        if group.contains("data-reset-colours") {
            buttons += 1;
            let colours = group.matches("data-colour").count();
            assert!(
                colours >= 2,
                "a Reset button over {colours} colour: {group:.120}"
            );
        }
    }
    assert_eq!(buttons, 8);
}
