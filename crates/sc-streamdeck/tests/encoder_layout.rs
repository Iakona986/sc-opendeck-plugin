use std::collections::BTreeSet;
use std::path::{Path, PathBuf};

use sc_streamdeck::keys::instruments::{self, dials, navigation};
use sc_streamdeck::keys::KeyInstance;
use sc_streamdeck::outbound::KeyUpdate;
use sc_streamdeck::tick::{FlashPhase, RenderContext};
use serde_json::{json, Value};

fn bundle() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../..")
        .join(sc_streamdeck::BUNDLE_DIR)
}

fn read(relative: &str) -> String {
    let path = bundle().join(relative);
    std::fs::read_to_string(&path)
        .unwrap_or_else(|error| panic!("reading {}: {error}", path.display()))
}

fn layout(relative: &str) -> Value {
    serde_json::from_str(&read(relative))
        .unwrap_or_else(|error| panic!("{relative} is not valid JSON: {error}"))
}

fn items(layout: &Value) -> Vec<&Value> {
    layout["items"]
        .as_array()
        .expect("a layout declares an items array")
        .iter()
        .collect()
}

fn keys_of(layout: &Value) -> BTreeSet<String> {
    items(layout)
        .iter()
        .map(|item| {
            item["key"]
                .as_str()
                .expect("every layout item declares a key")
                .to_owned()
        })
        .collect()
}

fn manifest_layouts() -> Vec<(String, String)> {
    let manifest: Value = serde_json::from_str(&read("manifest.json")).expect("manifest.json");
    manifest["Actions"]
        .as_array()
        .expect("an Actions array")
        .iter()
        .filter_map(|action| {
            let layout = action["Encoder"].get("layout")?.as_str()?;
            Some((action["UUID"].as_str()?.to_owned(), layout.to_owned()))
        })
        .collect()
}

fn ctx() -> RenderContext<'static> {
    RenderContext {
        frame: None,
        phase: FlashPhase::at(0),
        stale: false,
        live: false,
        dead: false,
        tick: 0,
        must_draw: false,
    }
}

fn dial(uuid: &str, settings: Value) -> KeyInstance {
    KeyInstance::new(uuid, "DEVICE0", settings)
}

/// What every kind of dial sends with no game running.
fn every_dial() -> Vec<(&'static str, KeyUpdate)> {
    let ctx = ctx();
    let master = dial(sc_streamdeck::keys::ENCODER_MASTER_MODE, json!({}));
    let shown = dial(sc_streamdeck::keys::ENCODER_INSTRUMENTS, json!({}));
    let nav = dial(sc_streamdeck::keys::ENCODER_NAVIGATION, json!({}));
    let mission = dial(sc_streamdeck::keys::ENCODER_MISSION, json!({}));
    let pilot = dial(sc_streamdeck::keys::ENCODER_PILOT, json!({}));
    let ship = dial(sc_streamdeck::keys::ENCODER_SHIP, json!({}));
    let game = dial(sc_streamdeck::keys::ENCODER_GAME, json!({}));
    vec![
        (
            "master mode",
            dials::render_master_mode("ctx", &master, &ctx, |_| false).expect("renders"),
        ),
        (
            "instruments",
            instruments::flight_dial::render(
                "ctx",
                &shown,
                &ctx,
                instruments::flight_dial::FlightDial::default(),
                &instruments::flight_dial::Watch::default(),
                None,
                |_| false,
            )
            .expect("renders"),
        ),
        (
            "navigation",
            navigation::render(
                "ctx",
                &nav,
                &ctx,
                navigation::NavDial::default(),
                &sc_streamdeck::keys::quantum_travel::Phase::NoData,
                None,
                &sc_streamdeck::keys::places::PlaceView::default(),
                |_| false,
            )
            .expect("renders"),
        ),
        (
            "mission",
            sc_streamdeck::keys::instruments::mission::render(
                "ctx",
                &mission,
                &ctx,
                sc_streamdeck::keys::instruments::mission::MissionDial::default(),
                &sc_streamdeck::keys::mission::MissionView::None,
                None,
                |_| false,
            )
            .expect("renders"),
        ),
        (
            "game",
            sc_streamdeck::keys::instruments::game_dial::render(
                "ctx",
                &game,
                &ctx,
                sc_streamdeck::keys::instruments::game_dial::GameDial::default(),
                &sc_streamdeck::keys::game::Watch::default(),
                |_| false,
            )
            .expect("renders"),
        ),
        (
            "pilot",
            sc_streamdeck::keys::instruments::pilot::render(
                "ctx",
                &pilot,
                &ctx,
                sc_streamdeck::keys::instruments::pilot::PilotDial::default(),
                &sc_streamdeck::keys::pilot::PilotView::default(),
                |_| false,
            )
            .expect("renders"),
        ),
        (
            "ship",
            sc_streamdeck::keys::instruments::ship_dial::render(
                "ctx",
                &ship,
                &ctx,
                sc_streamdeck::keys::instruments::ship_dial::ShipDial::default(),
                &sc_streamdeck::keys::ship::ShipView::default(),
                &sc_streamdeck::keys::ship::Watch::default(),
                |_| false,
            )
            .expect("renders"),
        ),
    ]
}

fn sent(update: &KeyUpdate) -> BTreeSet<String> {
    match &update.commands[..] {
        [sd_protocol::Outbound::SetFeedback { payload, .. }] => payload
            .as_object()
            .expect("a setFeedback payload is an object")
            .keys()
            .cloned()
            .collect(),
        other => panic!("expected one setFeedback, got {other:?}"),
    }
}

#[test]
fn every_dial_in_the_manifest_draws_into_the_one_segment_layout() {
    let declared = manifest_layouts();
    let uuids: Vec<&str> = declared.iter().map(|(uuid, _)| uuid.as_str()).collect();
    assert_eq!(
        uuids,
        [
            sc_streamdeck::keys::ENCODER_MASTER_MODE,
            sc_streamdeck::keys::ENCODER_INSTRUMENTS,
            sc_streamdeck::keys::ENCODER_NAVIGATION,
            sc_streamdeck::keys::ENCODER_GAME,
            sc_streamdeck::keys::ENCODER_MISSION,
            sc_streamdeck::keys::ENCODER_PILOT,
            sc_streamdeck::keys::ENCODER_SHIP,
        ]
    );
    for (uuid, relative) in &declared {
        assert_eq!(relative, instruments::LAYOUT, "{uuid}");
    }
    assert!(bundle().join(instruments::LAYOUT).is_file());
}

#[test]
fn the_segment_layout_is_one_full_canvas_pixmap() {
    let segment = layout(instruments::LAYOUT);
    let declared = items(&segment);
    assert_eq!(declared.len(), 1);
    assert_eq!(declared[0]["type"], json!("pixmap"));
    assert_eq!(declared[0]["rect"], json!([0, 0, 200, 100]));
    assert_eq!(
        keys_of(&segment),
        BTreeSet::from([instruments::ITEM.to_owned()])
    );
}

#[test]
fn every_dial_sends_exactly_the_one_item_the_layout_declares() {
    let declared = keys_of(&layout(instruments::LAYOUT));
    for (name, update) in every_dial() {
        assert_eq!(sent(&update), declared, "{name}");
    }
}
