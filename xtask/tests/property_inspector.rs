use std::collections::BTreeSet;
use std::path::PathBuf;

use xtask::catalog::Catalog;

fn property_inspector_dir() -> PathBuf {
    xtask::plugin_dir().join("propertyinspector")
}

fn read(name: &str) -> String {
    let path = property_inspector_dir().join(name);
    std::fs::read_to_string(&path)
        .unwrap_or_else(|error| panic!("reading {}: {error}", path.display()))
}

fn attribute_values(text: &str, attribute: &str) -> BTreeSet<String> {
    let needle = format!("{attribute}=\"");
    text.match_indices(&needle)
        .filter_map(|(at, _)| {
            let rest = &text[at + needle.len()..];
            rest.find('"').map(|end| rest[..end].to_string())
        })
        .collect()
}

#[test]
fn sections_cover_every_action_uuid() {
    let html = read("pi.html");
    let sections = attribute_values(&html, "data-action");
    let expected: BTreeSet<String> = xtask::manifest::action_uuids().into_iter().collect();

    assert_eq!(
        sections, expected,
        "pi.html's per-action sections do not match the manifest's action UUIDs"
    );
}

#[test]
fn annunciator_ids_exist_and_are_read_only() {
    let js = read("pi.js");
    let catalog = Catalog::load(&xtask::root()).expect("loading the catalog");

    let listed: Vec<&str> = js
        .lines()
        .filter_map(|line| line.trim().strip_prefix("{ id: '"))
        .filter_map(|rest| rest.split('\'').next())
        .collect();

    assert_eq!(
        listed.len(),
        10,
        "the annunciator panel has ten systems; pi.js lists {listed:?}"
    );

    for id in listed {
        let field = catalog
            .fields
            .iter()
            .find(|field| field.id == id)
            .unwrap_or_else(|| panic!("pi.js offers {id:?}, which is not a fields.toml entry"));
        assert_eq!(
            field.access.tag(),
            "ReadOnly",
            "{id} is offered as an annunciator, but an annunciator is a readout and never a control"
        );
    }
}

#[test]
fn pi_html_loads_the_generated_field_list() {
    let html = read("pi.html");
    assert!(
        html.contains("src=\"fields.js\""),
        "pi.html must load the generated fields.js before pi.js — the picker reads window.SC_FIELDS"
    );
    assert!(html.contains("src=\"pi.js\""), "pi.html must load pi.js");
    assert!(
        html.find("src=\"fields.js\"") < html.find("src=\"pi.js\""),
        "fields.js must be loaded first"
    );
}
