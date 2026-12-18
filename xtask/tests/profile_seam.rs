use std::collections::{BTreeMap, BTreeSet};
use std::io::Read as _;
use std::path::{Path, PathBuf};

use serde_json::Value;

fn bundle() -> PathBuf {
    xtask::plugin_dir()
}

fn manifest() -> Value {
    let path = bundle().join("manifest.json");
    let text = std::fs::read_to_string(&path)
        .unwrap_or_else(|error| panic!("reading {}: {error}", path.display()));
    serde_json::from_str(&text)
        .unwrap_or_else(|error| panic!("{} is not valid JSON: {error}", path.display()))
}

fn declared() -> BTreeMap<String, Value> {
    let manifest = manifest();
    let profiles = manifest["Profiles"].as_array().unwrap_or_else(|| {
        panic!(
            "manifest.json declares no `Profiles` array. The Stream Deck app installs only the \
             profiles a plugin declares, so every bundle in {}/ is invisible and every \
             `switchToProfile` the plugin sends is discarded.",
            xtask::profiles::PROFILES_DIR
        )
    });

    let mut declared = BTreeMap::new();
    for profile in profiles {
        let name = profile["Name"]
            .as_str()
            .unwrap_or_else(|| panic!("a Profiles entry has no string `Name`: {profile}"))
            .to_owned();
        assert!(
            declared.insert(name.clone(), profile.clone()).is_none(),
            "manifest.json declares `{name}` twice"
        );
    }
    declared
}

fn on_disk() -> BTreeSet<String> {
    let dir = bundle().join(xtask::profiles::PROFILES_DIR);
    let entries = std::fs::read_dir(&dir)
        .unwrap_or_else(|error| panic!("reading {}: {error}", dir.display()));

    let mut found = BTreeSet::new();
    for entry in entries {
        let entry = entry.expect("a directory entry");
        let file_name = entry.file_name();
        let name = file_name.to_str().expect("a bundle name is UTF-8");
        let Some(stem) = name.strip_suffix(xtask::profiles::BUNDLE_SUFFIX) else {
            panic!(
                "{} is in {} but is not a bundle; the app is handed whatever it finds there",
                name,
                dir.display()
            );
        };
        assert!(
            entry.path().is_file(),
            "{name} is a directory; a `.streamDeckProfile` is a zip archive"
        );
        assert!(
            !archive(&entry.path()).is_empty(),
            "{name} is an empty archive, so it is a file rather than a profile"
        );
        found.insert(format!("{}/{stem}", xtask::profiles::PROFILES_DIR));
    }
    found
}

fn archive(path: &Path) -> BTreeMap<String, Vec<u8>> {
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

fn generated() -> Vec<xtask::profiles::Declaration> {
    let catalog = xtask::catalog::Catalog::load(&xtask::root()).expect("loading the catalog");
    xtask::profiles::Bundles::load(&xtask::root(), &catalog)
        .expect("loading the profile registry")
        .declarations
}

fn declarations() -> Vec<xtask::profiles::Declaration> {
    generated()
}

#[test]
fn every_bundle_on_disk_is_declared_in_the_manifest() {
    let declared: BTreeSet<String> = declared().into_keys().collect();
    let on_disk = on_disk();

    let undeclared: Vec<&String> = on_disk.difference(&declared).collect();
    assert!(
        undeclared.is_empty(),
        "{} profile bundle(s) exist but manifest.json does not declare them: {undeclared:?}\n\
         An undeclared bundle is never installed and `switchToProfile` naming it does nothing, \
         silently. Declarations come from profiles.toml — run `cargo xtask generate`.",
        undeclared.len()
    );
}

#[test]
fn every_declared_profile_exists_on_disk() {
    let declared: BTreeSet<String> = declared().into_keys().collect();
    let on_disk = on_disk();

    let missing: Vec<&String> = declared.difference(&on_disk).collect();
    assert!(
        missing.is_empty(),
        "manifest.json declares {} profile(s) with no bundle behind them: {missing:?}\n\
         Each `Name` is a path relative to the manifest, so it must resolve to \
         `<Name>{}` in the plugin.",
        missing.len(),
        xtask::profiles::BUNDLE_SUFFIX
    );
}

#[test]
fn the_manifest_declares_exactly_what_the_registry_says() {
    let declared = declared();
    let declarations = declarations();

    assert_eq!(
        declared.len(),
        declarations.len(),
        "profiles.toml has {} profiles and manifest.json declares {}",
        declarations.len(),
        declared.len()
    );

    for declaration in &declarations {
        let entry = declared.get(&declaration.manifest_name).unwrap_or_else(|| {
            panic!(
                "profiles.toml has `{}` but manifest.json declares no `{}`",
                declaration.name, declaration.manifest_name
            )
        });

        assert_eq!(
            entry["DeviceType"].as_u64(),
            Some(u64::from(declaration.device_type)),
            "`{}` is declared for device type {} but profiles.toml says {}. A wrong DeviceType \
             does not fail — it binds the profile to somebody else's deck.",
            declaration.name,
            entry["DeviceType"],
            declaration.device_type
        );

        assert_eq!(
            entry["DontAutoSwitchWhenInstalled"].as_bool(),
            Some(true),
            "`{}` would activate itself on install, replacing whatever the user was looking at",
            declaration.name
        );

        assert_eq!(
            entry.get("AutoInstall"),
            None,
            "`{}` must leave AutoInstall at its default, true, so a fresh install imports it",
            declaration.name
        );
    }
}

#[test]
fn the_manifest_and_the_supervisor_agree() {
    let switched_to: BTreeSet<&str> = sc_streamdeck::profiles::DECK_PROFILES
        .iter()
        .map(|profile| profile.name)
        .collect();
    assert_eq!(
        switched_to.len(),
        sc_streamdeck::profiles::DECK_PROFILES.len(),
        "the supervisor has two profiles with one name"
    );

    let declared: BTreeSet<String> = declared().into_keys().collect();
    let switched_to: BTreeSet<String> = switched_to
        .into_iter()
        .map(sc_streamdeck::profiles::manifest_name)
        .collect();

    assert_eq!(
        declared, switched_to,
        "manifest.json and sc_streamdeck::profiles disagree about which profiles exist. \
         `switchToProfile` matches on the name and reports nothing when it misses, so a profile \
         on only one side of this is a deck that silently never switches."
    );
}

#[test]
fn the_manifest_installs_each_profile_on_the_device_type_the_supervisor_switches() {
    let declared = declared();
    for profile in sc_streamdeck::profiles::DECK_PROFILES {
        let name = sc_streamdeck::profiles::manifest_name(profile.name);
        let entry = declared
            .get(&name)
            .unwrap_or_else(|| panic!("manifest.json declares no `{name}`"));
        assert_eq!(
            entry["DeviceType"].as_u64(),
            Some(u64::from(profile.device_type)),
            "the supervisor switches device type {} to `{name}`, which the manifest installs \
             onto device type {}",
            profile.device_type,
            entry["DeviceType"]
        );
    }
}

#[test]
fn build_rs_and_xtask_list_the_same_pages_for_every_deck() {
    let decks = xtask::decks::load(&xtask::root()).expect("the deck files load");
    let from_xtask: Vec<(&str, Vec<&str>)> = decks
        .iter()
        .map(|deck| (deck.name.as_str(), deck.page_names()))
        .collect();
    let from_build_rs: Vec<(&str, Vec<&str>)> = sc_streamdeck::profiles::DECK_PROFILES
        .iter()
        .map(|profile| (profile.name, profile.pages.to_vec()))
        .collect();
    assert_eq!(from_build_rs, from_xtask);
}

#[test]
fn a_bundle_names_itself_what_the_manifest_calls_it() {
    for declaration in generated() {
        let path = bundle().join(&declaration.bundle_path);
        let entries = archive(&path);

        let (top, contents) = entries
            .iter()
            .find(|(name, _)| {
                name.ends_with(&format!("{}/manifest.json", xtask::profiles::INNER_SUFFIX))
            })
            .unwrap_or_else(|| {
                panic!(
                    "{} holds no `<uuid>{}/manifest.json`; a profile the app can open is one \
                     directory deeper than the archive root",
                    path.display(),
                    xtask::profiles::INNER_SUFFIX
                )
            });
        let inner: Value = serde_json::from_slice(contents)
            .unwrap_or_else(|error| panic!("{}!{top} is not valid JSON: {error}", path.display()));

        for field in ["Name", "PreconfiguredName"] {
            assert_eq!(
                inner[field].as_str(),
                Some(declaration.name.as_str()),
                "{}: {field} is {} but the bundle is `{}`",
                path.display(),
                inner[field],
                declaration.name
            );
        }
    }
}

#[test]
fn every_page_a_shipped_bundle_refers_to_is_stored_where_the_app_looks_for_it() {
    for declaration in generated() {
        let path = bundle().join(&declaration.bundle_path);
        let entries = archive(&path);

        let mut stored = BTreeSet::new();
        let mut referenced = BTreeSet::new();
        for (entry, contents) in &entries {
            let Some((_, inside)) =
                entry.split_once(&format!("{}/", xtask::profiles::INNER_SUFFIX))
            else {
                panic!(
                    "{}!{entry} is not inside the bundle's one directory",
                    path.display()
                );
            };
            let Some(page) = inside
                .strip_prefix("Profiles/")
                .and_then(|rest| rest.split('/').next())
            else {
                continue;
            };
            assert!(
                page.len() == 27
                    && page.ends_with('Z')
                    && page[..26]
                        .bytes()
                        .all(|digit| digit.is_ascii_digit() || (b'A'..=b'W').contains(&digit)),
                "{}: the page directory {page} is not a stored page id — 26 base32 digits and a \
                 terminating Z, which is the only form the app opens",
                path.display()
            );
            stored.insert(page.to_owned());

            if !inside.ends_with("/manifest.json") {
                continue;
            }
            let page: Value = serde_json::from_slice(contents)
                .unwrap_or_else(|error| panic!("{}!{entry} is not JSON: {error}", path.display()));
            for controller in page["Controllers"].as_array().expect("Controllers") {
                let Some(actions) = controller["Actions"].as_object() else {
                    continue;
                };
                for action in actions.values() {
                    if let Some(target) = action["Settings"]["ProfileUUID"].as_str() {
                        referenced.insert(target.to_owned());
                    }
                }
            }
        }

        let top: Value = serde_json::from_slice(
            entries
                .iter()
                .find(|(name, _)| {
                    name.ends_with(&format!("{}/manifest.json", xtask::profiles::INNER_SUFFIX))
                })
                .expect("a bundle has a top-level manifest")
                .1,
        )
        .expect("the top-level manifest is JSON");
        let pages = &top["Pages"];
        for id in [&pages["Current"], &pages["Default"]]
            .into_iter()
            .chain(pages["Pages"].as_array().expect("Pages").iter())
        {
            referenced.insert(id.as_str().expect("a page id is a string").to_owned());
        }

        for uuid in &referenced {
            let directory = xtask::profiles::page_directory(uuid);
            assert!(
                stored.contains(&directory),
                "{}: the page {uuid} is referred to but is not stored at Profiles/{directory}/. \
                 A page is a uuid where it is named and its encoding where it is stored; storing \
                 it under the uuid imports nothing and logs only `no pages in umbrellas`.",
                path.display()
            );
        }

        let carousel: BTreeSet<&str> = pages["Pages"]
            .as_array()
            .expect("Pages")
            .iter()
            .map(|id| id.as_str().expect("a page id is a string"))
            .collect();
        let default = pages["Default"].as_str().expect("a default page");
        assert!(
            !carousel.contains(default),
            "{}: the default-actions page {default} is also one of the carousel pages. The app \
             calls that a loop — `RT ERROR: profile looped` — and drops the page's keys.",
            path.display()
        );
        assert!(
            carousel.contains(pages["Current"].as_str().expect("a current page")),
            "{}: the page the profile opens on is not one of its pages",
            path.display()
        );
    }
}

#[test]
fn the_declared_path_is_a_path_and_not_a_filename() {
    for (name, _) in declared() {
        assert!(
            !name.ends_with(xtask::profiles::BUNDLE_SUFFIX),
            "`{name}` carries its extension; a manifest `Name` omits it"
        );
        let prefix = format!("{}/", xtask::profiles::PROFILES_DIR);
        assert!(
            name.starts_with(&prefix),
            "`{name}` is not under {prefix}, where the bundles are written"
        );
        assert!(
            !Path::new(&name).is_absolute(),
            "`{name}` is absolute; the path is relative to the manifest"
        );
    }
}

#[test]
fn the_runtime_and_xtask_share_one_page_order_holding_the_default_pages() {
    assert_eq!(
        sc_streamdeck::profiles::PAGE_ORDER,
        xtask::decks::PAGE_ORDER
    );
    let rules = sc_streamdeck::switching::SwitchRules::default();
    for name in rules.named_pages() {
        assert!(
            xtask::decks::PAGE_ORDER.contains(&name),
            "the default page `{name}` is not a page name a deck may have"
        );
    }
}
