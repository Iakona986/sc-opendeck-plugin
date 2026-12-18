use std::collections::{BTreeMap, BTreeSet};
use std::fmt::Write as _;
use std::io::Read as _;
use std::path::{Path, PathBuf};

use serde_json::Value;

const MAX_DIFF_LINES: usize = 20;

const PROFILES: &str = "profiles";

const OPEN_CHILD: &str = "com.elgato.streamdeck.profile.openchild";
const BACK_TO_PARENT: &str = "com.elgato.streamdeck.profile.backtoparent";

fn snapshot_dir() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("tests")
        .join("snapshots")
}

#[test]
fn generated_files_match_their_snapshots() {
    let temp = tempfile::tempdir().expect("creating a temp dir");
    xtask::generate::run(temp.path()).expect("generation failed");

    for output in xtask::generate::render().expect("rendering failed") {
        if let Some((archive, inside)) = xtask::profiles::split(&output.relative_path) {
            let packed = packed(&temp.path().join(archive));
            let written = packed.get(inside).unwrap_or_else(|| {
                panic!("{archive} does not contain {inside}, which generation rendered")
            });
            assert_eq!(
                std::str::from_utf8(written).expect("a rendered profile file is UTF-8"),
                output.contents,
                "{} differs between render() and run()",
                output.relative_path
            );
            continue;
        }

        let written = std::fs::read_to_string(temp.path().join(&output.relative_path))
            .expect("generation did not write the file it rendered");
        assert_eq!(
            written, output.contents,
            "{} differs between render() and run()",
            output.relative_path
        );

        let snapshot_path = snapshot_dir().join(&output.relative_path);
        let expected = std::fs::read_to_string(&snapshot_path).unwrap_or_else(|error| {
            panic!(
                "cannot read the snapshot {}: {error}\n{}",
                snapshot_path.display(),
                rebless_instructions()
            )
        });
        let expected = expected.replace("\r\n", "\n");

        if expected != output.contents {
            panic!(
                "{} does not match its snapshot.\n\n{}\n{}",
                output.relative_path,
                diff(&expected, &output.contents),
                rebless_instructions()
            );
        }
    }
}

#[test]
fn bundle_art_is_complete() {
    let bundle = xtask::plugin_dir();
    for reference in xtask::manifest::image_paths() {
        assert!(
            Path::new(&reference).extension().is_none(),
            "manifest image path {reference:?} carries an extension; \
             plugin manifests are extension-less and profiles are not"
        );
        let file = bundle.join(format!("{reference}.png"));
        assert!(
            file.is_file(),
            "manifest names {reference:?} but {} does not exist",
            file.display()
        );
    }
}

#[test]
fn generation_writes_a_tintable_copy_of_every_listed_icon() {
    let temp = tempfile::tempdir().expect("creating a temp dir");
    xtask::generate::run(temp.path()).expect("generation failed");

    let icons = xtask::icons::catalogue(&xtask::root()).expect("the catalogue loads");
    let js = std::fs::read_to_string(temp.path().join("propertyinspector/icons.js"))
        .expect("generation wrote icons.js");
    let mut written = 0;
    for icon in &icons {
        assert_eq!(
            js.matches(&format!("\"id\":\"{}\"", icon.id)).count(),
            1,
            "icons.js lists {} once",
            icon.id
        );
        let svg = std::fs::read_to_string(temp.path().join(xtask::icons::icon_path(&icon.id)))
            .unwrap_or_else(|error| panic!("no copy of {}: {error}", icon.id));
        assert_eq!(svg, icon.svg);
        written += 1;
    }
    let on_disk = walk(&temp.path().join(xtask::icons::ICON_DIR));
    assert_eq!(on_disk, written, "imgs/icons holds only listed icons");
}

fn walk(dir: &Path) -> usize {
    if !dir.is_dir() {
        return 0;
    }
    std::fs::read_dir(dir)
        .expect("listing a generated folder")
        .map(|entry| entry.expect("a directory entry").path())
        .map(|path| if path.is_dir() { walk(&path) } else { 1 })
        .sum()
}

#[test]
fn the_profiles_match_their_digest() {
    let digest = digest();
    let path = snapshot_dir().join("profiles.txt");

    if std::env::var_os("BLESS_PROFILES").is_some() {
        std::fs::write(&path, &digest).expect("writing the profile digest");
        println!("blessed {}", path.display());
        return;
    }

    let expected = std::fs::read_to_string(&path).unwrap_or_else(|error| {
        panic!(
            "cannot read the profile digest {}: {error}\n{}",
            path.display(),
            profile_rebless_instructions()
        )
    });
    let expected = expected.replace("\r\n", "\n");

    if expected != digest {
        panic!(
            "the profiles do not match their digest.\n\n{}\n{}",
            diff(&expected, &digest),
            profile_rebless_instructions()
        );
    }
}

#[test]
fn one_bundle_per_deck() {
    let bundles = profiles();
    let decks = xtask::decks::load(&xtask::root()).expect("the deck files load");
    let names: BTreeSet<&str> = decks.iter().map(|deck| deck.name.as_str()).collect();
    let built: BTreeSet<&str> = bundles.keys().map(String::as_str).collect();
    assert_eq!(built, names);
    for (name, bundle) in &bundles {
        assert_eq!(
            bundle.top["Name"].as_str(),
            Some(name.as_str()),
            "{name}: the bundle's own `Name` has to be the string switchToProfile carries"
        );
    }
}

#[test]
fn every_action_a_profile_names_is_one_that_exists() {
    let declared: BTreeSet<String> = xtask::manifest::action_uuids().into_iter().collect();

    for (name, bundle) in profiles() {
        for (page, entry) in bundle.entries() {
            let uuid = entry["UUID"].as_str().expect("every entry has a UUID");
            if [OPEN_CHILD, BACK_TO_PARENT].contains(&uuid) {
                assert_eq!(
                    entry["Plugin"]["UUID"].as_str(),
                    Some(uuid),
                    "{name} / {page}: the app's own {uuid} names its own plugin"
                );
                continue;
            }
            assert!(
                declared.contains(uuid),
                "{name} / {page} names the action {uuid}, which manifest.json does not declare"
            );
            assert_eq!(
                entry["Plugin"]["UUID"].as_str(),
                Some(xtask::manifest::PLUGIN_UUID),
                "{name} / {page}: {uuid} claims the wrong plugin"
            );
        }
    }
}

#[test]
fn every_settings_key_a_profile_writes_is_one_the_property_inspector_writes() {
    let sections = property_inspector_sections();

    for (name, bundle) in profiles() {
        for (page, entry) in bundle.entries() {
            let uuid = entry["UUID"].as_str().expect("every entry has a UUID");
            let Some(expected) = sections.get(uuid) else {
                continue;
            };
            let written: BTreeSet<String> = entry["Settings"]
                .as_object()
                .expect("every entry has a Settings object")
                .keys()
                .filter(|key| !xtask::decks::RESERVED_SETTINGS.contains(&key.as_str()))
                .cloned()
                .collect();

            assert!(
                written.is_subset(expected),
                "{name} / {page}: a {uuid} key writes {written:?}, and the Property Inspector only \
                 writes {expected:?} — a settings key nothing reads is a key that does nothing"
            );
        }
    }
}

#[test]
fn a_configurable_key_is_configured_and_the_status_key_carries_only_its_placement_and_see_through()
{
    let required: BTreeMap<String, &str> = [
        ("trigger", "action_name"),
        ("state-toggle", "field_id"),
        ("gauge", "field_id"),
        ("annunciator", "field_id"),
        ("encoder-gauge", "field_ids"),
        ("page-nav", "nav_page"),
    ]
    .into_iter()
    .map(|(id, setting)| (xtask::manifest::action_uuid(id), setting))
    .collect();

    for (name, bundle) in profiles() {
        for (page, entry) in bundle.entries() {
            let uuid = entry["UUID"].as_str().expect("every entry has a UUID");
            if let Some(key) = required.get(uuid) {
                assert!(
                    entry["Settings"].get(key).is_some(),
                    "{name} / {page}: a {uuid} key carries no `{key}`, so it is unconfigured — the \
                     state a freshly dragged-out key is in, which is not a state a shipped profile \
                     may be in"
                );
            }
            if uuid == xtask::manifest::action_uuid("status") {
                let keys: Vec<&str> = entry["Settings"]
                    .as_object()
                    .expect("every entry has a Settings object")
                    .keys()
                    .map(String::as_str)
                    .collect();
                assert_eq!(
                    keys,
                    [
                        xtask::decks::SD_PAGE,
                        xtask::decks::SD_PROFILE,
                        "see_through"
                    ],
                    "{name} / {page}: the status key has only see-through to configure"
                );
            }
        }
    }
}

#[test]
fn no_root_page_holds_an_emote() {
    let emotes = actions_in_category("Emotes");
    assert_eq!(emotes.len(), 34, "assets.toml no longer has 34 emotes");

    for (name, bundle) in profiles() {
        for entry in bundle.root_entries() {
            if let Some(action) = entry["Settings"]["action_name"].as_str() {
                assert!(
                    !emotes.contains(action),
                    "{name}'s root page holds the emote `{action}`"
                );
            }
        }
    }
}

#[test]
fn every_page_is_listed_or_is_the_default_actions_page() {
    for (name, bundle) in profiles() {
        let mut listed: Vec<String> = bundle.listed_ids();
        listed.push(bundle.default_actions_id());
        let folders = bundle.folder_ids();
        for (folder, openers) in &folders {
            assert_eq!(*openers, 1, "{name}: folder {folder} needs exactly one key");
            assert!(
                !listed.contains(folder),
                "{name}: folder {folder} is listed"
            );
        }
        listed.extend(folders.into_keys());
        let expected: BTreeSet<&str> = listed.iter().map(String::as_str).collect();
        let stored: BTreeSet<&str> = bundle.pages.keys().map(String::as_str).collect();
        assert_eq!(
            stored, expected,
            "{name}: a page nothing lists or opens is unreachable"
        );
    }
}

#[test]
fn only_a_folder_key_carries_a_state_image_and_its_image_is_packed() {
    let catalog = xtask::catalog::Catalog::load(&xtask::root()).expect("the catalog loads");
    let packed = xtask::profiles::Bundles::load(&xtask::root(), &catalog)
        .expect("the bundles build")
        .images;
    for (name, bundle) in profiles() {
        for (page, entry) in bundle.entries() {
            let states = entry["States"].as_array().expect("States is an array");
            for (slot, state) in states.iter().enumerate() {
                let Some(image) = state.get("Image").and_then(Value::as_str) else {
                    continue;
                };
                assert_eq!(
                    entry["UUID"], OPEN_CHILD,
                    "{name} / {page} slot {slot}: a profile image hides everything the plugin draws"
                );
                let suffix = format!("/Profiles/{page}/{image}");
                assert!(
                    packed.iter().any(|(path, _)| path.ends_with(&suffix)),
                    "{name} / {page}: the folder image {image} is not in the bundle"
                );
            }
        }
    }
}

#[test]
fn every_key_is_inside_the_deck_it_was_written_for() {
    let decks = xtask::decks::load(&xtask::root()).expect("the deck files load");
    for (name, bundle) in profiles() {
        let deck = decks
            .iter()
            .find(|deck| deck.name == name)
            .unwrap_or_else(|| panic!("{name} is no deck's profile"));
        let device = &deck.device;

        for page in bundle.pages.values() {
            for controller in page["Controllers"].as_array().expect("Controllers") {
                let encoder = controller["Type"] == "Encoder";
                for (position, _) in actions_of(controller) {
                    let (column, row) = position.split_once(',').expect("`column,row`");
                    let column: u32 = column.parse().expect("a numeric column");
                    let row: u32 = row.parse().expect("a numeric row");
                    if encoder {
                        assert!(
                            (0..device.encoders)
                                .any(|at| deck.dial_position(at).ok() == Some((column, row))),
                            "{name}: a dial at {position}"
                        );
                    } else {
                        assert!(
                            column < device.columns && row < device.rows,
                            "{name}: a key at {position} is outside {}x{}",
                            device.columns,
                            device.rows
                        );
                    }
                }
            }
        }
    }
}

#[test]
fn every_plugin_placement_carries_its_profile_and_the_index_of_its_page() {
    for (name, bundle) in profiles() {
        for (index, directory) in bundle.listed_ids().iter().enumerate() {
            let want = u64::try_from(index).expect("few pages");
            let mut surfaces = vec![directory.clone()];
            surfaces.extend(bundle.folders_opened_from(directory));
            let controllers = surfaces.iter().flat_map(|surface| {
                bundle.pages[surface]["Controllers"]
                    .as_array()
                    .expect("Controllers")
            });
            for controller in controllers {
                for (position, entry) in actions_of(controller) {
                    if [OPEN_CHILD, BACK_TO_PARENT].contains(&entry["UUID"].as_str().unwrap_or(""))
                    {
                        continue;
                    }
                    assert_eq!(
                        entry["Settings"][xtask::decks::SD_PAGE].as_u64(),
                        Some(want),
                        "{name} / page {index} / {position}"
                    );
                    assert_eq!(
                        entry["Settings"][xtask::decks::SD_PROFILE].as_str(),
                        Some(name.as_str()),
                        "{name} / page {index} / {position}"
                    );
                }
            }
        }
    }
}

#[test]
fn the_virtual_bundle_is_the_galleon_s_keys_without_dial_slots() {
    let bundles = profiles();
    let keys = |name: &str| -> Vec<(String, Value)> {
        let bundle = &bundles[name];
        let mut keys = Vec::new();
        for directory in bundle.listed_ids() {
            for controller in bundle.pages[&directory]["Controllers"]
                .as_array()
                .expect("Controllers")
            {
                if controller["Type"] != "Keypad" {
                    continue;
                }
                for (position, entry) in actions_of(controller) {
                    let mut settings = entry["Settings"].clone(); // clone: the profile name is compared apart
                    let profile = settings
                        .as_object_mut()
                        .expect("every entry has a Settings object")
                        .remove(xtask::decks::SD_PROFILE);
                    assert_eq!(profile.as_ref().and_then(Value::as_str), Some(name));
                    keys.push((
                        position.to_owned(),
                        serde_json::json!({
                            "UUID": entry["UUID"],
                            "Settings": settings,
                            "States": entry["States"],
                        }),
                    ));
                }
            }
        }
        keys
    };
    assert_eq!(keys("SC OpenDeck Virtual"), keys("SC OpenDeck Galleon"));
    for page in bundles["SC OpenDeck Virtual"].pages.values() {
        assert!(
            page["Controllers"]
                .as_array()
                .expect("Controllers")
                .iter()
                .all(|controller| controller["Type"] != "Encoder"),
            "the Virtual deck has no dial slots"
        );
    }
}

struct Profile {
    top: Value,
    pages: BTreeMap<String, Value>,
}

impl Profile {
    fn listed_ids(&self) -> Vec<String> {
        self.top["Pages"]["Pages"]
            .as_array()
            .expect("Pages")
            .iter()
            .map(|id| xtask::profiles::page_directory(id.as_str().expect("a page id")))
            .collect()
    }

    fn folder_ids(&self) -> BTreeMap<String, usize> {
        let mut openers = BTreeMap::new();
        for (_, folder) in self.folder_keys() {
            *openers.entry(folder).or_insert(0) += 1;
        }
        openers
    }

    fn folders_opened_from(&self, page: &str) -> Vec<String> {
        self.folder_keys()
            .into_iter()
            .filter(|(from, _)| from == page)
            .map(|(_, folder)| folder)
            .collect()
    }

    fn folder_keys(&self) -> Vec<(String, String)> {
        self.entries()
            .into_iter()
            .filter(|(_, entry)| entry["UUID"] == OPEN_CHILD)
            .map(|(page, entry)| {
                let id = entry["Settings"]["ProfileUUID"]
                    .as_str()
                    .expect("a folder key names its page");
                (page, xtask::profiles::page_directory(id))
            })
            .collect()
    }

    fn root_id(&self) -> String {
        let uuid = self.top["Pages"]["Current"]
            .as_str()
            .expect("a bundle names its current page");
        xtask::profiles::page_directory(uuid)
    }

    fn default_actions_id(&self) -> String {
        let uuid = self.top["Pages"]["Default"]
            .as_str()
            .expect("a bundle names its default-actions page");
        xtask::profiles::page_directory(uuid)
    }

    fn entries(&self) -> Vec<(String, &Value)> {
        let mut all = Vec::new();
        for (id, page) in &self.pages {
            for controller in page["Controllers"].as_array().expect("Controllers") {
                for (_, entry) in actions_of(controller) {
                    all.push((id.clone(), entry));
                }
            }
        }
        all
    }

    fn root_entries(&self) -> Vec<&Value> {
        let root = self.root_id();
        self.entries()
            .into_iter()
            .filter(|(page, _)| *page == root)
            .map(|(_, entry)| entry)
            .collect()
    }
}

fn actions_of(controller: &Value) -> impl Iterator<Item = (&String, &Value)> {
    controller["Actions"].as_object().into_iter().flatten()
}

fn packed(path: &Path) -> BTreeMap<String, Vec<u8>> {
    let file = std::fs::File::open(path)
        .unwrap_or_else(|error| panic!("opening {}: {error}", path.display()));
    let mut zip = zip::ZipArchive::new(file)
        .unwrap_or_else(|error| panic!("{} is not a zip archive: {error}", path.display()));

    let mut entries = BTreeMap::new();
    for index in 0..zip.len() {
        let mut file = zip.by_index(index).expect("an archive entry");
        if file.is_dir() {
            continue;
        }
        let name = file.name().to_owned();
        let mut contents = Vec::new();
        file.read_to_end(&mut contents)
            .unwrap_or_else(|error| panic!("reading {name} from {}: {error}", path.display()));
        entries.insert(name, contents);
    }
    entries
}

fn profiles() -> BTreeMap<String, Profile> {
    let mut bundles: BTreeMap<String, Profile> = BTreeMap::new();

    for output in xtask::generate::render().expect("rendering failed") {
        let Some((archive, inside)) = xtask::profiles::split(&output.relative_path) else {
            continue;
        };
        let name = archive
            .strip_prefix(&format!("{PROFILES}/"))
            .and_then(|path| path.strip_suffix(xtask::profiles::BUNDLE_SUFFIX))
            .unwrap_or_else(|| panic!("{archive} is not a bundle under {PROFILES}/"));
        let rest = inside
            .split_once(&format!("{}/", xtask::profiles::INNER_SUFFIX))
            .map(|(_, rest)| rest)
            .unwrap_or_else(|| {
                panic!(
                    "{} is not inside a `<uuid>{}/` directory",
                    output.relative_path,
                    xtask::profiles::INNER_SUFFIX
                )
            });
        let value: Value = serde_json::from_str(&output.contents)
            .unwrap_or_else(|error| panic!("{} is not JSON: {error}", output.relative_path));

        let entry = bundles.entry(name.to_owned()).or_insert_with(|| Profile {
            top: Value::Null,
            pages: BTreeMap::new(),
        });
        match rest.strip_prefix("Profiles/") {
            Some(page) => {
                let id = page
                    .strip_suffix("/manifest.json")
                    .expect("a page path ends in manifest.json");
                entry.pages.insert(id.to_owned(), value);
            }
            None => entry.top = value,
        }
    }

    for (name, bundle) in &bundles {
        assert!(!bundle.top.is_null(), "{name} has no top-level manifest");
    }
    bundles
}

fn property_inspector_sections() -> BTreeMap<String, BTreeSet<String>> {
    const OPEN: &str = "<section data-action=\"";
    let path = xtask::plugin_dir().join("propertyinspector/pi.html");
    let html = std::fs::read_to_string(&path)
        .unwrap_or_else(|error| panic!("reading {}: {error}", path.display()));

    let mut sections = BTreeMap::new();
    for (at, _) in html.match_indices(OPEN) {
        let rest = &html[at + OPEN.len()..];
        let (action, rest) = rest.split_once('"').expect("an unterminated data-action");
        let body = rest.split_once("</section>").map_or(rest, |(body, _)| body);
        sections.insert(action.to_owned(), attribute_values(body, "data-setting"));
    }
    assert!(!sections.is_empty(), "pi.html has no per-action sections");
    sections
}

fn attribute_values(text: &str, attribute: &str) -> BTreeSet<String> {
    let needle = format!("{attribute}=\"");
    text.match_indices(&needle)
        .filter_map(|(at, _)| {
            let rest = &text[at + needle.len()..];
            rest.find('"').map(|end| rest[..end].to_owned())
        })
        .collect()
}

fn actions_in_category(category: &str) -> BTreeSet<String> {
    #[derive(serde::Deserialize)]
    struct Assets {
        asset: Vec<Asset>,
    }
    #[derive(serde::Deserialize)]
    struct Asset {
        action: String,
        category: String,
    }

    let path = xtask::root().join("assets.toml");
    let text = std::fs::read_to_string(&path).expect("reading assets.toml");
    let assets: Assets = toml::from_str(&text).expect("parsing assets.toml");
    assets
        .asset
        .into_iter()
        .filter(|asset| asset.category == category)
        .map(|asset| asset.action)
        .collect()
}

fn digest() -> String {
    let mut out = String::new();

    for (name, bundle) in profiles() {
        let root = bundle.root_id();
        writeln!(
            out,
            "== {name}  model={}  pages={}",
            bundle.top["Device"]["Model"].as_str().unwrap_or("?"),
            bundle.pages.len()
        )
        .expect("writing to a String cannot fail");

        let default_actions = bundle.default_actions_id();
        let folders = bundle.folder_ids();
        let mut ids = bundle.listed_ids();
        ids.extend(folders.keys().cloned());
        ids.push(default_actions.clone());

        for id in &ids {
            let page = &bundle.pages[id];
            let note = match id {
                _ if *id == root => "  [root]",
                _ if *id == default_actions => "  [default actions]",
                _ if folders.contains_key(id) => "  [folder]",
                _ => "",
            };
            writeln!(
                out,
                "   page {id} {:?}{note}",
                page["Name"].as_str().unwrap_or(""),
            )
            .expect("writing to a String cannot fail");

            for controller in page["Controllers"].as_array().expect("Controllers") {
                let kind = controller["Type"].as_str().unwrap_or("?");
                for (position, entry) in actions_of(controller) {
                    let states = entry["States"].as_array().expect("States").len();
                    writeln!(
                        out,
                        "     {kind:<7} {position:<4} {:<44} {}  [{states} states]",
                        short(entry["UUID"].as_str().unwrap_or("?")),
                        compact(&entry["Settings"]),
                    )
                    .expect("writing to a String cannot fail");
                }
            }
        }
    }

    out
}

fn short(uuid: &str) -> String {
    uuid.strip_prefix(xtask::manifest::PLUGIN_UUID)
        .and_then(|rest| rest.strip_prefix('.'))
        .map(|id| format!("sc:{id}"))
        .or_else(|| {
            uuid.strip_prefix("com.elgato.streamdeck.")
                .map(|id| format!("elgato:{id}"))
        })
        .unwrap_or_else(|| uuid.to_owned())
}

fn compact(settings: &Value) -> String {
    serde_json::to_string(settings).expect("settings cannot fail to serialise")
}

fn rebless_instructions() -> String {
    format!(
        "Review the change. If it is intended, re-bless the snapshots with:\n  \
         cargo xtask generate --skip-profiles --out {}",
        snapshot_dir().display()
    )
}

fn profile_rebless_instructions() -> String {
    format!(
        "Review the change key by key — a profile is what a player's hardware does, and a moved \
         key is not a formatting difference. If it is intended, re-bless with:\n  \
         BLESS_PROFILES=1 cargo test -p xtask --test snapshot\n\
         (writes {})",
        snapshot_dir().join("profiles.txt").display()
    )
}

fn diff(expected: &str, actual: &str) -> String {
    let expected: Vec<&str> = expected.lines().collect();
    let actual: Vec<&str> = actual.lines().collect();

    let mut out = String::new();
    let mut shown = 0;
    for line in 0..expected.len().max(actual.len()) {
        let old = expected.get(line).copied();
        let new = actual.get(line).copied();
        if old == new {
            continue;
        }
        if shown == MAX_DIFF_LINES {
            out.push_str("  ... (further differences suppressed)\n");
            break;
        }
        shown += 1;
        if let Some(old) = old {
            out.push_str(&format!("  {:>4} -{old}\n", line + 1));
        }
        if let Some(new) = new {
            out.push_str(&format!("  {:>4} +{new}\n", line + 1));
        }
    }
    out
}
