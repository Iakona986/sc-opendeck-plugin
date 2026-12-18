use std::path::{Path, PathBuf};
use std::process::Command;

fn property_inspector_dir() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../..")
        .join(sc_streamdeck::BUNDLE_DIR)
        .join("propertyinspector")
}

fn harness() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/pi/harness.js")
}

fn read(name: &str) -> String {
    let path = property_inspector_dir().join(name);
    std::fs::read_to_string(&path)
        .unwrap_or_else(|error| panic!("reading {}: {error}", path.display()))
}

#[test]
fn the_harness_models_elements_that_exist() {
    let html = read("pi.html");
    for id in [
        "trigger-action",
        "trigger-action-hint",
        "trigger-hold",
        "status-bar",
        "drift",
        "drift-missing",
        "drift-unknown",
    ] {
        assert!(
            html.contains(&format!("id=\"{id}\"")),
            "tests/pi/harness.js builds a #{id}, which pi.html no longer has"
        );
    }

    let js = read("pi.js");
    assert!(
        js.contains("window.SC_ACTIONS"),
        "the fallback list is what makes the picker usable with the game closed"
    );
}

#[test]
fn the_property_inspector_behaves() {
    let Ok(probe) = Command::new("node").arg("--version").output() else {
        eprintln!("SKIPPED: `node` is not on PATH, so tests/pi/harness.js did not run");
        return;
    };
    assert!(probe.status.success(), "`node --version` failed");

    let output = Command::new("node")
        .arg(harness())
        .arg(property_inspector_dir())
        .output()
        .expect("running the property inspector harness");

    let stdout = String::from_utf8_lossy(&output.stdout);
    let stderr = String::from_utf8_lossy(&output.stderr);
    assert!(
        output.status.success(),
        "the property inspector harness failed:\n{stdout}\n{stderr}"
    );
    print!("{stdout}");
}
