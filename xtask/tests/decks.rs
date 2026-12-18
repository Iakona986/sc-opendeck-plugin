use std::collections::{BTreeMap, BTreeSet};

use xtask::decks::{self, Deck, Key, KeyKind, Page};

const RAIL_DECKS: [&str; 2] = ["plus-xl", "xl"];

// The + pages by auto-switching only; the Neo pages with its own touch buttons.
const NO_PAGE_KEYS: [&str; 2] = ["plus", "neo"];

fn decks() -> Vec<Deck> {
    decks::load(&xtask::root()).expect("the shipped deck files load")
}

fn deck(id: &str) -> Deck {
    decks()
        .into_iter()
        .find(|deck| deck.device.id == id)
        .unwrap_or_else(|| panic!("no deck `{id}`"))
}

fn at(key: &Key) -> (u32, u32) {
    decks::parse_position(&key.at).expect("a checked position")
}

fn page<'a>(deck: &'a Deck, name: &str) -> &'a Page {
    deck.pages
        .iter()
        .find(|page| page.name == name)
        .unwrap_or_else(|| panic!("{} has no {name} page", deck.name))
}

fn keys_where(page: &Page, keep: impl Fn((u32, u32)) -> bool) -> Vec<&Key> {
    let mut keys: Vec<&Key> = page.key.iter().filter(|key| keep(at(key))).collect();
    keys.sort_by_key(|key| at(key));
    keys
}

fn slots_of(page: &Page, kind: KeyKind) -> Vec<(u32, u32)> {
    page.key
        .iter()
        .filter(|key| key.kind == Some(kind))
        .map(at)
        .collect()
}

#[test]
fn every_deck_has_the_pages_the_brief_gives_it() {
    let seven_pages = || {
        vec![
            "Flight", "Ship", "On Foot", "Social", "Mining", "Salvage", "Scanning",
        ]
    };
    let expected: BTreeMap<&str, Vec<&str>> = BTreeMap::from([
        (
            "plus",
            vec!["Flight", "On Foot", "Mining", "Salvage", "Scanning"],
        ),
        (
            "plus-xl",
            vec![
                "Flight",
                "Ship",
                "Ship Weapons",
                "Ship IFCS",
                "On Foot",
                "Social",
                "Mining",
                "Salvage",
                "Scanning",
            ],
        ),
        (
            "xl",
            vec![
                "Flight",
                "Ship",
                "Ship Weapons",
                "Ship IFCS",
                "On Foot",
                "Social",
                "Mining",
                "Salvage",
                "Scanning",
            ],
        ),
        ("mk2", seven_pages()),
        ("galleon", seven_pages()),
        ("virtual", seven_pages()),
        ("mini", seven_pages()),
        ("neo", seven_pages()),
        ("mobile", seven_pages()),
    ]);
    let decks = decks();
    let found: BTreeMap<&str, Vec<&str>> = decks
        .iter()
        .map(|deck| (deck.device.id.as_str(), deck.page_names()))
        .collect();
    assert_eq!(found, expected);
}

#[test]
fn dials_one_to_three_are_pilot_nav_and_mission_on_every_page() {
    for deck in decks().iter().filter(|deck| deck.device.encoders > 0) {
        for page in &deck.pages {
            let first: Vec<Option<&str>> = (0..3)
                .map(|at| {
                    page.dial
                        .iter()
                        .find(|dial| dial.at == at)
                        .and_then(|dial| dial.dial.as_deref())
                })
                .collect();
            assert_eq!(
                first,
                [
                    Some("encoder-pilot"),
                    Some("encoder-navigation"),
                    Some("encoder-mission")
                ],
                "{} / {}",
                deck.name,
                page.name
            );
        }
    }
}

#[test]
fn status_keeps_one_slot_on_every_page() {
    for deck in &decks() {
        let slots: BTreeSet<Vec<(u32, u32)>> = deck
            .pages
            .iter()
            .map(|page| slots_of(page, KeyKind::Status))
            .collect();
        if deck.device.id == "plus" {
            assert!(
                slots.iter().all(Vec::is_empty),
                "{}: the brief gives the + no STATUS key, so it has none: {slots:?}",
                deck.name
            );
            continue;
        }
        assert_eq!(slots.len(), 1, "{}: {slots:?}", deck.name);
        assert_eq!(
            slots.first().map(Vec::len),
            Some(1),
            "{}: one STATUS a page",
            deck.name
        );
    }
}

#[test]
fn the_page_key_keeps_one_slot_on_every_page() {
    let decks = decks();
    let mut checked = BTreeSet::new();
    for deck in &decks {
        let id = deck.device.id.as_str();
        if RAIL_DECKS.contains(&id) {
            let rail = keys_where(&deck.pages[0], |(column, _)| column == 0);
            assert_eq!(rail.len(), 4, "{}: four rail tabs", deck.name);
            for page in &deck.pages[1..] {
                assert_eq!(
                    keys_where(page, |(column, _)| column == 0),
                    rail,
                    "{} / {}: the rail differs",
                    deck.name,
                    page.name
                );
            }
            checked.insert(id);
            continue;
        }
        let slots: BTreeSet<Vec<(u32, u32)>> = deck
            .pages
            .iter()
            .map(|page| slots_of(page, KeyKind::Page))
            .collect();
        if NO_PAGE_KEYS.contains(&id) {
            assert!(
                slots.iter().all(Vec::is_empty),
                "{}: pages change by auto-switching or its own touch buttons, so it has no page key",
                deck.name
            );
            continue;
        }
        assert_eq!(slots.len(), 1, "{}: {slots:?}", deck.name);
        assert_eq!(
            slots.first().map(Vec::len),
            Some(1),
            "{}: one page key a page",
            deck.name
        );
        checked.insert(id);
    }
    assert_eq!(
        checked,
        BTreeSet::from(["plus-xl", "xl", "mk2", "galleon", "virtual", "mini", "mobile"])
    );
}

fn same(deck: &Deck, from: &str, to: &str, keep: impl Fn((u32, u32)) -> bool + Copy) {
    assert_eq!(
        keys_where(page(deck, to), keep),
        keys_where(page(deck, from), keep),
        "{}: {to} should repeat {from}",
        deck.name
    );
}

#[test]
fn rows_the_brief_repeats_are_equal() {
    let plus_xl = deck("plus-xl");
    for sub in ["Mining", "Salvage"] {
        same(&plus_xl, "Flight", sub, |(column, row)| {
            column > 0 && (row == 1 || row == 2)
        });
    }
    same(&plus_xl, "Flight", "Scanning", |(column, row)| {
        column > 0 && row < 3
    });
    for sub in ["Mining", "Salvage", "Scanning"] {
        same(&plus_xl, "Flight", sub, |(column, _)| column == 8);
    }

    let xl = deck("xl");
    same(&xl, "Flight", "Scanning", |(column, row)| {
        column > 0 && row < 3
    });
    for sub in ["Mining", "Salvage"] {
        same(&xl, "Flight", sub, |(column, row)| column > 0 && row == 1);
    }
    for sub in ["Mining", "Salvage", "Scanning"] {
        same(&xl, "Flight", sub, |(column, _)| column == 7);
    }
}

#[test]
fn hit_and_prox_keep_their_flight_slots_on_mine_and_salv() {
    let decks = decks();
    let mut checked = BTreeSet::new();
    for deck in &decks {
        let flight = page(deck, "Flight");
        for sub in ["Mining", "Salvage"] {
            let here = page(deck, sub);
            for field in ["ann_hit", "ann_prox"] {
                let slot = |page: &Page| {
                    page.key
                        .iter()
                        .find(|key| key.field.as_deref() == Some(field))
                        .map(at)
                };
                if let (Some(fly), Some(sub_slot)) = (slot(flight), slot(here)) {
                    assert_eq!(sub_slot, fly, "{} / {sub}: {field}", deck.name);
                    checked.insert((deck.device.id.as_str(), sub, field));
                }
            }
        }
    }
    let mut expected = BTreeSet::new();
    for id in [
        "plus", "plus-xl", "xl", "mk2", "galleon", "virtual", "mobile", "neo",
    ] {
        for sub in ["Mining", "Salvage"] {
            expected.insert((id, sub, "ann_hit"));
            if id != "neo" {
                expected.insert((id, sub, "ann_prox"));
            }
        }
    }
    assert_eq!(
        checked, expected,
        "the brief puts HIT, and PROX where it fits, on MINE and SALV"
    );
}

#[test]
fn no_field_appears_twice_on_one_page() {
    for deck in &decks() {
        for page in &deck.pages {
            let mut seen = BTreeSet::new();
            for field in page.key.iter().filter_map(|key| key.field.as_deref()) {
                assert!(
                    seen.insert(field),
                    "{} / {}: `{field}` twice",
                    deck.name,
                    page.name
                );
            }
        }
    }
}

#[test]
fn the_mobile_shows_the_mk2_pages() {
    assert_eq!(deck("mobile").pages, deck("mk2").pages);
}

#[test]
fn the_virtual_deck_is_the_galleon_without_dials() {
    let (galleon, virtual_deck) = (deck("galleon"), deck("virtual"));
    assert_eq!(virtual_deck.pages.len(), galleon.pages.len());
    for (twin, original) in virtual_deck.pages.iter().zip(&galleon.pages) {
        assert_eq!(twin.name, original.name);
        assert_eq!(twin.key, original.key);
        assert!(twin.dial.is_empty(), "{}", twin.name);
    }
}

#[test]
fn folder_keys_open_the_emote_folders_in_order() {
    for id in RAIL_DECKS {
        let deck = deck(id);
        let social = page(&deck, "Social");
        for (col, target) in [(2, "Signal"), (3, "Happy"), (4, "Hostile"), (5, "Mood")] {
            let key = social
                .key
                .iter()
                .find(|key| at(key) == (col, 0))
                .unwrap_or_else(|| panic!("{id} Social has no key at {col},0"));
            assert_eq!(key.kind, Some(KeyKind::Folder), "{id} {col},0");
            assert_eq!(key.target.as_deref(), Some(target), "{id} {col},0");
            let folder = deck
                .folders
                .iter()
                .find(|folder| folder.name == target)
                .unwrap_or_else(|| panic!("{id} has no folder {target}"));
            assert_eq!(folder.parent, "Social", "{id} {target}");
        }
    }
}
