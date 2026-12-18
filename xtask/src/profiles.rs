//! Generates one multi-page profile bundle per deck and the `manifest.json` declarations for them.

use std::collections::BTreeMap;
use std::path::Path;

use anyhow::{bail, Context as _, Result};
use serde::Serialize;
use serde_json::{Map, Value};

use crate::assets;
use crate::catalog::Catalog;
use crate::decks::{self, Deck, Dial, Folder, Key, KeyKind, ICON_ROLE, SD_PAGE, SD_PROFILE};
use crate::folder_art;
use crate::generate::Output;
use crate::manifest::{self, PLUGIN_UUID};
use crate::presets::{self, Kind, Preset};

pub use crate::decks::PROFILES_DIR;

pub const BUNDLE_SUFFIX: &str = ".streamDeckProfile";

pub const INNER_SUFFIX: &str = ".sdProfile";

// Base32 over `0-9A-Z` without `U`, `X`, `Y`, `Z`; a trailing `Z` ends every page directory name.
const PAGE_DIGITS: &[u8; 32] = b"0123456789ABCDEFGHIJKLMNOPQRSTVW";

#[must_use]
pub fn page_directory(uuid: &str) -> String {
    let hex: String = uuid.chars().filter(|digit| *digit != '-').collect();
    let mut value = u128::from_str_radix(&hex, 16)
        .unwrap_or_else(|error| panic!("{uuid} is not a page uuid: {error}"));

    let mut digits = [0u8; 26];
    // 26 x 5 bits is 130, so the last digit carries the id's low three bits in its high two.
    digits[25] = PAGE_DIGITS[((value & 0b111) as usize) << 2];
    value >>= 3;
    for digit in digits[..25].iter_mut().rev() {
        *digit = PAGE_DIGITS[(value & 31) as usize];
        value >>= 5;
    }

    let mut name = String::from_utf8(digits.to_vec()).expect("the digits are ASCII");
    name.push('Z');
    name
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Declaration {
    pub name: String,
    pub manifest_name: String,
    pub bundle_path: String,
    pub device_type: u32,
}

impl Declaration {
    fn of(deck: &Deck) -> Result<Self> {
        let Some(device_type) = deck.device.profile_device_type else {
            bail!(
                "profiles.toml gives the {} no `profile_device_type`, so `{}` cannot be declared \
                 in manifest.json, and the app installs only declared profiles",
                deck.device.label,
                deck.name
            );
        };
        Ok(Declaration {
            name: deck.name.clone(), // clone: the deck keeps its name for the bundle
            manifest_name: format!("{PROFILES_DIR}/{}", deck.name),
            bundle_path: format!("{PROFILES_DIR}/{}{BUNDLE_SUFFIX}", deck.name),
            device_type,
        })
    }
}

// Stays "2.0" although the app's store is V3: "3.0" selects a reader that rejects these bundles.
const FORMAT_VERSION: &str = "2.0";

const ACTION_NAME: &str = "action_name";
const FIELD_ID: &str = "field_id";
const ICON_STYLE: &str = "icon_style";
const SEE_THROUGH: &str = "see_through";
const GLYPH: &str = "glyph";
const NAV_PAGE: &str = "nav_page";
const NAV_LABEL: &str = "nav_label";
const NAV_ALSO: &str = "nav_also";

type Derived = (Map<String, Value>, Vec<StateEntry>);

#[derive(Serialize)]
#[serde(rename_all = "PascalCase")]
struct BundleManifest {
    device: DeviceBinding,
    #[serde(rename = "InstalledByPluginUUID")]
    installed_by: String,
    name: String,
    pages: Pages,
    preconfigured_name: String,
    version: String,
}

#[derive(Serialize)]
#[serde(rename_all = "PascalCase")]
struct DeviceBinding {
    model: String,
    #[serde(rename = "UUID")]
    uuid: String,
}

#[derive(Serialize)]
#[serde(rename_all = "PascalCase")]
struct Pages {
    current: String,
    default: String,
    pages: Vec<String>,
}

#[derive(Serialize)]
#[serde(rename_all = "PascalCase")]
struct PageManifest {
    controllers: Vec<Controller>,
    icon: String,
    name: String,
}

#[derive(Serialize)]
#[serde(rename_all = "PascalCase")]
struct Controller {
    actions: Option<BTreeMap<String, ActionEntry>>,
    #[serde(rename = "Type")]
    kind: String,
}

#[derive(Serialize)]
#[serde(rename_all = "PascalCase")]
struct ActionEntry {
    #[serde(rename = "ActionID")]
    action_id: String,
    #[serde(rename = "UUID")]
    uuid: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    plugin: Option<PluginRef>,
    name: String,
    settings: Value,
    state: u32,
    states: Vec<StateEntry>,
    #[serde(skip_serializing_if = "Option::is_none")]
    auto_exit: Option<AutoExit>,
    #[serde(skip_serializing_if = "Option::is_none")]
    linked_title: Option<bool>,
    #[serde(skip_serializing_if = "Option::is_none")]
    resources: Option<Value>,
}

#[derive(Serialize)]
#[serde(rename_all = "PascalCase")]
struct AutoExit {
    delay: u32,
    enabled: bool,
}

#[derive(Serialize)]
#[serde(rename_all = "PascalCase")]
struct PluginRef {
    name: String,
    #[serde(rename = "UUID")]
    uuid: String,
    version: String,
}

#[derive(Clone, Serialize)]
#[serde(rename_all = "PascalCase")]
struct StateEntry {
    #[serde(skip_serializing_if = "Option::is_none")]
    title: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    image: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    show_title: Option<bool>,
}

// A profile image overrides everything the plugin draws, so every state inherits the manifest's.
const INHERIT: StateEntry = StateEntry {
    title: None,
    image: None,
    show_title: None,
};

const OPEN_CHILD: &str = "com.elgato.streamdeck.profile.openchild";
const BACK_TO_PARENT: &str = "com.elgato.streamdeck.profile.backtoparent";

pub struct Bundles {
    pub files: Vec<Output>,
    pub images: Vec<(String, Vec<u8>)>,
    pub declarations: Vec<Declaration>,
    pub summary: Vec<String>,
}

impl Bundles {
    pub fn load(root: &Path, catalog: &Catalog) -> Result<Self> {
        let decks = decks::load(root)?;
        let presets = presets::load(root, catalog)?;

        let mut files = Vec::new();
        let mut images = Vec::new();
        let mut declarations = Vec::new();
        let mut summary = Vec::new();

        for deck in &decks {
            declarations.push(Declaration::of(deck)?);
            let mut bundle = Bundle::build(deck, catalog, &presets)
                .with_context(|| format!("building `{}`", deck.name))?;
            summary.push(bundle.describe(deck));
            files.append(&mut bundle.files);
            images.append(&mut bundle.images);
        }

        Ok(Bundles {
            files,
            images,
            declarations,
            summary,
        })
    }
}

// A folder key's image, relative to the page that holds the key.
fn folder_image(folder: &Folder) -> String {
    format!("Images/folder-{}.png", folder.name.to_lowercase())
}

#[must_use]
pub fn split(relative_path: &str) -> Option<(&str, &str)> {
    let (archive, inside) = relative_path.split_once(&format!("{BUNDLE_SUFFIX}/"))?;
    let end = archive.len() + BUNDLE_SUFFIX.len();
    Some((&relative_path[..end], inside))
}

#[derive(Debug)]
struct Bundle {
    files: Vec<Output>,
    images: Vec<(String, Vec<u8>)>,
    profile: String,
    prefix: String,
    model: String,
    keys: usize,
    dials: usize,
}

impl Bundle {
    fn build(deck: &Deck, catalog: &Catalog, presets: &[Preset]) -> Result<Self> {
        let name = deck.name.as_str();
        let Some(model) = deck.device.model.as_deref() else {
            bail!(
                "profiles.toml gives the {} no `model`, so this bundle could only be emitted with \
                 a guessed hardware id, and a profile bound to the wrong model installs onto \
                 somebody else's deck",
                deck.device.label
            );
        };

        let inner = derived_uuid(&[name, "archive"]);
        let mut bundle = Bundle {
            files: Vec::new(),
            images: Vec::new(),
            profile: name.to_owned(),
            prefix: format!("{PROFILES_DIR}/{name}{BUNDLE_SUFFIX}/{inner}{INNER_SUFFIX}"),
            model: model.to_owned(),
            keys: 0,
            dials: 0,
        };

        let ids: Vec<String> = deck
            .pages
            .iter()
            .map(|page| derived_uuid(&[name, "page", &page.name]))
            .collect();
        for (index, (page, id)) in deck.pages.iter().zip(&ids).enumerate() {
            let controllers = bundle
                .page_controllers(deck, &page.key, &page.dial, index, id, catalog, presets)
                .with_context(|| format!("page `{}`", page.name))?;
            bundle.page(id, &page.name, controllers);
        }
        for folder in &deck.folders {
            bundle
                .folder_page(deck, folder, catalog, presets)
                .with_context(|| format!("folder `{}`", folder.name))?;
        }

        let mut surfaces = vec!["Keypad".to_owned()];
        let pages_dials = deck.pages.iter().map(|page| &page.dial);
        let folders_dials = deck.folders.iter().map(|folder| &folder.dial);
        if pages_dials
            .chain(folders_dials)
            .any(|dials| !dials.is_empty())
        {
            surfaces.push("Encoder".to_owned());
        }
        let default_page = derived_uuid(&[name, "default actions"]);
        bundle.default_actions_page(&default_page, &surfaces);

        // clone: the first page is also listed below
        let current = ids.first().context("a deck has at least one page")?.clone();
        bundle.files.push(Output {
            relative_path: format!("{}/manifest.json", bundle.prefix),
            contents: json(&BundleManifest {
                device: DeviceBinding {
                    model: model.to_owned(),
                    uuid: String::new(),
                },
                installed_by: PLUGIN_UUID.to_owned(),
                name: name.to_owned(),
                pages: Pages {
                    current,
                    default: default_page,
                    pages: ids,
                },
                preconfigured_name: name.to_owned(),
                version: FORMAT_VERSION.to_owned(),
            }),
        });

        Ok(bundle)
    }

    fn folder_page(
        &mut self,
        deck: &Deck,
        folder: &Folder,
        catalog: &Catalog,
        presets: &[Preset],
    ) -> Result<()> {
        let id = folder_id(&self.profile, &folder.name);
        let parent = deck
            .page_index(&folder.parent)
            .with_context(|| format!("its parent `{}` is a page this deck lacks", folder.parent))?;
        let mut controllers = self.page_controllers(
            deck,
            &folder.key,
            &folder.dial,
            parent,
            &id,
            catalog,
            presets,
        )?;
        let keypad = controllers
            .first_mut()
            .and_then(|controller| controller.actions.as_mut())
            .context("a page has a keypad")?;
        insert(keypad, (0, 0), self.back_key(&id), &self.profile)?;
        self.page(&id, &folder.name, controllers);
        Ok(())
    }

    #[allow(clippy::too_many_arguments)] // a page's keys and dials, and where they are placed
    fn page_controllers(
        &mut self,
        deck: &Deck,
        keys: &[Key],
        dials: &[Dial],
        index: usize,
        page_id: &str,
        catalog: &Catalog,
        presets: &[Preset],
    ) -> Result<Vec<Controller>> {
        let mut keypad: BTreeMap<String, ActionEntry> = BTreeMap::new();
        for key in keys {
            let at = decks::parse_position(&key.at)?;
            let entry = self.key(deck, page_id, index, at, key, catalog)?;
            insert(&mut keypad, at, entry, &self.profile)?;
            if key.kind == Some(KeyKind::Folder) {
                self.folder_art(deck, page_id, key)?;
            }
            self.keys += 1;
        }

        let mut controllers = vec![Controller {
            actions: Some(keypad),
            kind: "Keypad".to_owned(),
        }];
        if !dials.is_empty() {
            let mut encoder: BTreeMap<String, ActionEntry> = BTreeMap::new();
            for dial in dials {
                let at = deck.dial_position(dial.at)?;
                let entry = self.dial(page_id, index, at, dial, presets)?;
                insert(&mut encoder, at, entry, &self.profile)?;
                self.dials += 1;
            }
            controllers.push(Controller {
                actions: Some(encoder),
                kind: "Encoder".to_owned(),
            });
        }
        Ok(controllers)
    }

    fn key(
        &self,
        deck: &Deck,
        page_id: &str,
        index: usize,
        at: (u32, u32),
        key: &Key,
        catalog: &Catalog,
    ) -> Result<ActionEntry> {
        let (id, (mut settings, states)) = if let Some(kind) = key.kind {
            let Some(id) = kind.action() else {
                return self.opens_folder(deck, page_id, at, key);
            };
            (id, self.shorthand(deck, kind, id, key, catalog)?)
        } else {
            let action = key
                .action
                .as_deref()
                .with_context(|| format!("the key at {} names no `action`", key.at))?;
            if KeyKind::ALL
                .iter()
                .any(|kind| kind.action() == Some(action))
            {
                bail!(
                    "the key at {} names `{action}`; use `kind` so its settings are derived",
                    key.at
                );
            }
            if manifest::is_dial(action)? {
                bail!("the key at {} names `{action}`, which is a dial", key.at);
            }
            only(key, &[])?;
            (action, (Map::new(), inherited(action)?))
        };
        settings.insert(SEE_THROUGH.to_owned(), Value::Bool(true));
        if let (Some(KeyKind::Trigger), Some(game_action)) = (key.kind, key.game_action.as_deref())
        {
            let category = catalog
                .actions
                .iter()
                .find(|action| action.name == game_action)
                .map(|action| action.category.as_str());
            let page = deck.pages.get(index).map(|page| page.name.as_str());
            let danger = catalog
                .assets
                .iter()
                .any(|asset| asset.action == game_action && asset.danger);
            let role = if danger {
                Some("danger")
            } else {
                page.zip(category).and_then(|(p, c)| mode_role(p, c))
            };
            if let Some(role) = role {
                settings.insert(ICON_ROLE.to_owned(), Value::from(role));
            }
        }
        merge(&mut settings, &key.settings)?;
        self.place(&mut settings, index);
        self.entry(page_id, at, id, Value::Object(settings), states)
    }

    fn shorthand(
        &self,
        deck: &Deck,
        kind: KeyKind,
        id: &str,
        key: &Key,
        catalog: &Catalog,
    ) -> Result<Derived> {
        match kind {
            KeyKind::Trigger => {
                only(key, &["game_action"])?;
                let action = key
                    .game_action
                    .as_deref()
                    .with_context(|| format!("the trigger at {} names no `game_action`", key.at))?;
                trigger(id, action, catalog)
            }
            KeyKind::StateToggle | KeyKind::Gauge | KeyKind::Annunciator => {
                only(key, &["field"])?;
                field_key(kind, id, key, catalog)
            }
            KeyKind::Status => {
                only(key, &[])?;
                Ok((Map::new(), inherited(id)?))
            }
            KeyKind::Page => {
                only(key, &["target", "also", "label"])?;
                Ok((page_settings(deck, key)?, inherited(id)?))
            }
            KeyKind::Folder => bail!("the folder key at {} is not a plugin action", key.at),
        }
    }

    fn dial(
        &self,
        page_id: &str,
        index: usize,
        at: (u32, u32),
        dial: &Dial,
        presets: &[Preset],
    ) -> Result<ActionEntry> {
        let mut settings = Map::new();
        let id = if let Some(action) = &dial.dial {
            if !manifest::is_dial(action)? {
                bail!(
                    "dial {} names `{action}`, which is a key, not a dial",
                    dial.at
                );
            }
            action.as_str()
        } else {
            let cited = dial
                .preset
                .as_ref()
                .with_context(|| format!("dial {} names no `dial` and no `preset`", dial.at))?;
            let preset = presets
                .iter()
                .find(|preset| &preset.id == cited)
                .with_context(|| {
                    format!(
                        "dial {} cites the preset `{cited}`, which presets.toml lacks",
                        dial.at
                    )
                })?;
            match preset.kind {
                Kind::Instruments => {
                    if let Some(first) = preset.items.first() {
                        settings.insert("fd_start".to_owned(), Value::String(first.to_owned()));
                    }
                    "encoder-instruments"
                }
            }
        };
        settings.insert(SEE_THROUGH.to_owned(), Value::Bool(true));
        merge(&mut settings, &dial.settings)?;
        self.place(&mut settings, index);
        self.entry(page_id, at, id, Value::Object(settings), inherited(id)?)
    }

    fn place(&self, settings: &mut Map<String, Value>, index: usize) {
        settings.insert(SD_PAGE.to_owned(), Value::from(index));
        settings.insert(SD_PROFILE.to_owned(), Value::from(self.profile.as_str()));
    }

    fn entry(
        &self,
        page_id: &str,
        at: (u32, u32),
        id: &str,
        settings: Value,
        states: Vec<StateEntry>,
    ) -> Result<ActionEntry> {
        let uuid = manifest::action_uuid(id);
        Ok(ActionEntry {
            action_id: derived_uuid(&[&self.profile, page_id, &key_of(at), &uuid]),
            uuid,
            plugin: Some(plugin_ref()),
            name: manifest::action_name(id)?.to_owned(),
            settings,
            state: 0,
            states,
            auto_exit: None,
            linked_title: None,
            resources: None,
        })
    }

    fn opens_folder(
        &self,
        deck: &Deck,
        page_id: &str,
        at: (u32, u32),
        key: &Key,
    ) -> Result<ActionEntry> {
        only(key, &["target"])?;
        if !key.settings.is_empty() {
            bail!("the folder key at {} sets `settings`", key.at);
        }
        let target = key
            .target
            .as_deref()
            .with_context(|| format!("the folder key at {} has no `target`", key.at))?;
        let folder = deck
            .folders
            .iter()
            .find(|folder| folder.name == target)
            .with_context(|| {
                format!(
                    "the folder key at {} opens `{target}`, a folder this deck does not have",
                    key.at
                )
            })?;
        Ok(self.folder_key(page_id, at, folder))
    }

    fn folder_art(&mut self, deck: &Deck, page_id: &str, key: &Key) -> Result<()> {
        let Some(folder) = key
            .target
            .as_deref()
            .and_then(|target| deck.folders.iter().find(|folder| folder.name == target))
        else {
            return Ok(());
        };
        let Some(icon) = folder.icon.as_deref() else {
            return Ok(());
        };
        let png = folder_art::render(&crate::root(), icon, &folder.label)
            .with_context(|| format!("drawing the `{}` folder key", folder.name))?;
        self.images.push((
            format!(
                "{}/Profiles/{}/{}",
                self.prefix,
                page_directory(page_id),
                folder_image(folder)
            ),
            png,
        ));
        Ok(())
    }

    fn folder_key(&self, page_id: &str, at: (u32, u32), folder: &Folder) -> ActionEntry {
        let folder_id = folder_id(&self.profile, &folder.name);
        let mut settings = Map::new();
        settings.insert("ProfileUUID".to_owned(), Value::from(folder_id.as_str()));
        ActionEntry {
            action_id: derived_uuid(&[&self.profile, page_id, &key_of(at), OPEN_CHILD]),
            uuid: OPEN_CHILD.to_owned(),
            plugin: Some(elgato_ref("Create Folder", OPEN_CHILD)),
            name: "Create Folder".to_owned(),
            settings: Value::Object(settings),
            state: 0,
            states: vec![StateEntry {
                title: Some(folder.label.clone()),
                image: folder.icon.as_ref().map(|_| folder_image(folder)),
                show_title: folder.icon.as_ref().map(|_| false),
            }],
            auto_exit: None,
            linked_title: Some(true),
            resources: Some(Value::Null),
        }
    }

    fn back_key(&self, page_id: &str) -> ActionEntry {
        ActionEntry {
            action_id: derived_uuid(&[&self.profile, page_id, &key_of((0, 0)), BACK_TO_PARENT]),
            uuid: BACK_TO_PARENT.to_owned(),
            plugin: Some(elgato_ref("Open Parent Folder", BACK_TO_PARENT)),
            name: "Parent Folder".to_owned(),
            settings: Value::Object(Map::new()),
            state: 0,
            states: vec![INHERIT],
            auto_exit: Some(AutoExit {
                delay: 10,
                enabled: false,
            }),
            linked_title: Some(true),
            resources: Some(Value::Null),
        }
    }

    fn page(&mut self, id: &str, name: &str, controllers: Vec<Controller>) {
        self.files.push(Output {
            relative_path: format!(
                "{}/Profiles/{}/manifest.json",
                self.prefix,
                page_directory(id)
            ),
            contents: json(&PageManifest {
                controllers,
                icon: String::new(),
                name: name.to_owned(),
            }),
        });
    }

    fn default_actions_page(&mut self, id: &str, surfaces: &[String]) {
        let controllers = surfaces
            .iter()
            .map(|kind| Controller {
                actions: None,
                kind: kind.to_owned(),
            })
            .collect();
        self.page(id, "", controllers);
    }

    fn describe(&self, deck: &Deck) -> String {
        format!(
            "{}: {} pages, {} keys, {} dials — {}, model {}",
            deck.name,
            deck.pages.len(),
            self.keys,
            self.dials,
            deck.device.label,
            self.model,
        )
    }
}

fn mode_role(page: &str, category: &str) -> Option<&'static str> {
    let own = match page {
        "Scanning" => &["spaceship_scanning", "spaceship_radar"][..],
        "Mining" => &["spaceship_mining"],
        "Salvage" => &["spaceship_salvage"],
        _ => return None,
    };
    own.contains(&category).then_some("mode")
}

fn trigger(id: &str, action: &str, catalog: &Catalog) -> Result<Derived> {
    if !catalog.assets.iter().any(|asset| asset.action == action) {
        bail!(
            "`{action}` has no assets.toml row, so it has neither a label nor an icon; \
             actions.toml is a snapshot of the game's action list, so this is a typo"
        );
    }
    let mut settings = Map::new();
    settings.insert(ACTION_NAME.to_owned(), Value::String(action.to_owned()));
    settings.insert(ICON_STYLE.to_owned(), Value::from(GLYPH));
    Ok((settings, inherited(id)?))
}

fn field_key(kind: KeyKind, id: &str, key: &Key, catalog: &Catalog) -> Result<Derived> {
    let field = key
        .field
        .as_deref()
        .with_context(|| format!("the {id} at {} names no `field`", key.at))?;
    let definition = catalog
        .fields
        .iter()
        .find(|candidate| candidate.id == field)
        .with_context(|| {
            format!(
                "the {id} at {} cites `{field}`, which is not a fields.toml `id`",
                key.at
            )
        })?;

    let mut settings = Map::new();
    settings.insert(FIELD_ID.to_owned(), Value::String(field.to_owned()));
    match kind {
        KeyKind::StateToggle => {
            if definition.access.tag() == "ReadOnly" {
                bail!(
                    "the state-toggle at {} is bound to `{field}`, which is ReadOnly",
                    key.at
                );
            }
            if assets::shape(field).is_none() {
                bail!("`{field}` is toggleable but `assets::STATE_ART` gives it no shape");
            }
        }
        KeyKind::Annunciator if !field.starts_with("ann_") => {
            bail!(
                "the annunciator at {} is bound to `{field}`, which is not an `ann_*` lamp",
                key.at
            );
        }
        _ => {}
    }
    Ok((settings, inherited(id)?))
}

fn page_settings(deck: &Deck, key: &Key) -> Result<Map<String, Value>> {
    let index_of = |name: &str| {
        deck.page_index(name).with_context(|| {
            format!(
                "the page key at {} names `{name}`, a page this deck does not have",
                key.at
            )
        })
    };
    let target = key
        .target
        .as_deref()
        .with_context(|| format!("the page key at {} has no `target`", key.at))?;
    let index = index_of(target)?;

    let mut settings = Map::new();
    settings.insert(NAV_PAGE.to_owned(), Value::from(index + 1));
    let label = key.label.as_deref().unwrap_or(&deck.pages[index].label);
    settings.insert(NAV_LABEL.to_owned(), Value::String(label.to_owned()));
    if !key.also.is_empty() {
        let also = key
            .also
            .iter()
            .map(|name| index_of(name).map(|index| (index + 1).to_string()))
            .collect::<Result<Vec<_>>>()?;
        settings.insert(NAV_ALSO.to_owned(), Value::String(also.join(",")));
    }
    Ok(settings)
}

fn only(key: &Key, allowed: &[&str]) -> Result<()> {
    let present = [
        ("game_action", key.game_action.is_some()),
        ("field", key.field.is_some()),
        ("target", key.target.is_some()),
        ("also", !key.also.is_empty()),
        ("label", key.label.is_some()),
    ];
    for (name, set) in present {
        if set && !allowed.contains(&name) {
            bail!(
                "the key at {} sets `{name}`, which its kind does not use",
                key.at
            );
        }
    }
    Ok(())
}

fn merge(settings: &mut Map<String, Value>, extra: &toml::Table) -> Result<()> {
    for (name, value) in extra {
        let value = serde_json::to_value(value)
            .with_context(|| format!("the setting `{name}` has no JSON form"))?;
        settings.insert(name.to_owned(), value);
    }
    Ok(())
}

fn inherited(id: &str) -> Result<Vec<StateEntry>> {
    Ok(vec![INHERIT; manifest::state_count(id)?])
}

fn plugin_ref() -> PluginRef {
    PluginRef {
        name: manifest::PLUGIN_NAME.to_owned(),
        uuid: PLUGIN_UUID.to_owned(),
        version: manifest::version(),
    }
}

fn elgato_ref(name: &str, uuid: &str) -> PluginRef {
    PluginRef {
        name: name.to_owned(),
        uuid: uuid.to_owned(),
        version: "1.0".to_owned(),
    }
}

fn folder_id(profile: &str, folder: &str) -> String {
    derived_uuid(&[profile, "folder", folder])
}

fn key_of(at: (u32, u32)) -> String {
    format!("{},{}", at.0, at.1)
}

fn insert(
    into: &mut BTreeMap<String, ActionEntry>,
    at: (u32, u32),
    action: ActionEntry,
    profile: &str,
) -> Result<()> {
    if into.insert(key_of(at), action).is_some() {
        bail!(
            "{profile} places two things on slot {}; the second would silently replace the first",
            key_of(at)
        );
    }
    Ok(())
}

fn derived_uuid(parts: &[&str]) -> String {
    const PRIME: u64 = 0x0000_0100_0000_01b3;
    const OFFSETS: [u64; 2] = [0xcbf2_9ce4_8422_2325, 0x9e37_79b9_7f4a_7c15];

    let mut halves = [0u64; 2];
    for (half, offset) in halves.iter_mut().zip(OFFSETS) {
        let mut hash = offset;
        for part in parts {
            for byte in part.as_bytes() {
                hash ^= u64::from(*byte);
                hash = hash.wrapping_mul(PRIME);
            }
            hash ^= 0xff;
            hash = hash.wrapping_mul(PRIME);
        }
        *half = hash;
    }

    let hex = format!("{:016x}{:016x}", halves[0], halves[1]);
    format!(
        "{}-{}-{}-{}-{}",
        &hex[0..8],
        &hex[8..12],
        &hex[12..16],
        &hex[16..20],
        &hex[20..32]
    )
}

fn json<T: Serialize>(value: &T) -> String {
    let mut text = serde_json::to_string_pretty(value).expect("a profile cannot fail to serialise");
    text.push('\n');
    text
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::root;

    fn catalog() -> Catalog {
        Catalog::load(&root()).expect("the checked-in input files parse")
    }

    #[test]
    fn one_bundle_per_deck_with_a_page_manifest_per_page() {
        let decks = decks::load(&root()).expect("the deck files load");
        let bundles = Bundles::load(&root(), &catalog()).expect("the profiles build");
        assert_eq!(bundles.summary.len(), decks.len(), "{:?}", bundles.summary);

        let expected: usize = decks
            .iter()
            .map(|deck| deck.pages.len() + deck.folders.len() + 1)
            .sum();
        let written = bundles
            .files
            .iter()
            .filter(|file| {
                file.relative_path.contains("/Profiles/")
                    && file.relative_path.ends_with("/manifest.json")
            })
            .count();
        assert_eq!(
            written, expected,
            "every page and folder, plus one default-actions page a bundle"
        );
    }

    #[test]
    fn a_derived_id_is_stable_and_distinguishes_its_parts() {
        assert_eq!(derived_uuid(&["a", "b"]), derived_uuid(&["a", "b"]));
        assert_ne!(derived_uuid(&["ab", ""]), derived_uuid(&["a", "b"]));
        assert_eq!(derived_uuid(&["a"]).len(), 36);
    }

    #[test]
    fn a_page_directory_is_spelled_the_way_the_app_spells_it() {
        const WRITTEN_BY_THE_APP: [&str; 8] = [
            "192bcafe-044c-4650-ba51-f346d132d7b1 34LSLWG49H351EIHVD3D2CMNM4Z",
            "478ea26d-e256-4a38-8c9a-934f673255f0 8V7A4RF2AP53H34QID7MECILV0Z",
            "4bef4244-4e25-4f4d-a587-bd6531fc6a72 9FNK4H2E4L7KR9C7NLIJ3W3AE8Z",
            "6018e3ce-8de9-4d37-afb7-581e12aefd53 C0CE7JKDT56JFBTNB0F15BNTACZ",
            "6163c87d-6634-43ae-9ba3-5c979bc7efdc C5HSGWB66H1QT6T3BIBPNHWFRGZ",
            "73b70d38-6b1f-44e7-9e06-63376d6e9152 EERGQE3B3T2EF7G6CCRMQRKHA8Z",
            "b9f2948a-c0e1-4b74-bd69-081ba9daff42 N7P992M0S55N9FB910DQJMNW88Z",
            "f75031d0-c296-4139-a8a3-38454f24c873 VT833K62IP0JJA53712KV968ECZ",
        ];

        for pair in WRITTEN_BY_THE_APP {
            let (uuid, directory) = pair.split_once(' ').expect("a uuid and its directory");
            assert_eq!(page_directory(uuid), directory, "for {uuid}");
        }
    }

    #[test]
    fn a_deck_with_no_confirmed_model_cannot_be_emitted() {
        let mut deck = decks::load(&root()).expect("the deck files load").remove(0);
        deck.device.model = None;
        let error = Bundle::build(&deck, &catalog(), &[]).expect_err("no model, no bundle");
        assert!(error.to_string().contains("no `model`"), "{error}");
    }

    #[test]
    fn the_pilot_tab_opens_flight_and_lights_for_the_sub_modes() {
        let decks = decks::load(&root()).expect("the deck files load");
        let plus_xl = decks
            .iter()
            .find(|deck| deck.device.id == "plus-xl")
            .expect("the + XL");
        let tab = plus_xl.pages[0]
            .key
            .iter()
            .find(|key| key.target.as_deref() == Some("Flight"))
            .expect("the PILOT tab");
        let settings = page_settings(plus_xl, tab).expect("a valid tab");
        assert_eq!(settings[NAV_PAGE], 1);
        assert_eq!(settings[NAV_LABEL], "PILOT");
        assert_eq!(settings[NAV_ALSO], "7,8,9");
    }

    #[test]
    fn mode_page_trigger_gets_the_mode_role() {
        assert_eq!(mode_role("Mining", "spaceship_mining"), Some("mode"));
    }

    #[test]
    fn other_triggers_on_a_mode_page_stay_untagged() {
        assert_eq!(mode_role("Mining", "spaceship_movement"), None);
    }

    #[test]
    fn the_same_action_off_its_page_stays_untagged() {
        assert_eq!(mode_role("Flight", "spaceship_radar"), None);
    }

    #[test]
    fn ping_is_a_scanning_key() {
        assert_eq!(mode_role("Scanning", "spaceship_radar"), Some("mode"));
    }

    #[test]
    fn a_built_key_carries_the_role_only_on_its_own_page() {
        let catalog = catalog();
        let decks = decks::load(&root()).expect("the deck files load");
        let deck = decks
            .iter()
            .find(|d| d.device.id == "plus-xl")
            .expect("the + XL");
        let bundle = Bundle::build(deck, &catalog, &[]).expect("the + XL builds");
        let role = |page: &str, action: &str| {
            let index = deck.pages.iter().position(|p| p.name == page)?;
            let key = deck.pages[index]
                .key
                .iter()
                .find(|k| k.game_action.as_deref() == Some(action))?;
            let entry = bundle
                .key(deck, "page", index, (0, 0), key, &catalog)
                .ok()?;
            Some(entry.settings.get(ICON_ROLE).cloned())
        };
        assert_eq!(
            role("Scanning", "v_invoke_ping"),
            Some(Some(Value::from("mode")))
        );
        assert_eq!(role("Flight", "v_invoke_ping"), Some(None));
        assert_eq!(
            role("Mining", "v_mining_use_consumable1"),
            Some(Some(Value::from("mode")))
        );
        assert_eq!(role("Mining", "v_atc_request"), Some(None));
    }

    #[test]
    fn danger_triggers_get_the_danger_role() {
        let catalog = catalog();
        let decks = decks::load(&root()).expect("the deck files load");
        let deck = decks
            .iter()
            .find(|d| d.device.id == "plus-xl")
            .expect("the + XL");
        let bundle = Bundle::build(deck, &catalog, &[]).expect("the + XL builds");
        let index = deck
            .pages
            .iter()
            .position(|p| p.name == "Ship")
            .expect("a Ship page");
        let key = deck.pages[index]
            .key
            .iter()
            .find(|k| k.game_action.as_deref() == Some("v_eject"))
            .expect("EJECT on Ship");
        let entry = bundle
            .key(deck, "page", index, (0, 0), key, &catalog)
            .expect("the key builds");
        assert_eq!(entry.settings.get(ICON_ROLE), Some(&Value::from("danger")));
    }

    fn folder_deck() -> Deck {
        #[derive(serde::Deserialize)]
        struct File {
            page: Vec<decks::Page>,
            folder: Vec<decks::Folder>,
        }
        let file: File = toml::from_str(
            "[[page]]\nname = \"Flight\"\nlabel = \"FLY\"\nkey = [{ at = \"0,0\", kind = \"status\" }]\n\
             [[page]]\nname = \"Social\"\nlabel = \"SOC\"\n\
             key = [{ at = \"1,0\", kind = \"folder\", target = \"Hostile\" }]\n\
             [[folder]]\nname = \"Hostile\"\nlabel = \"HOSTILE\"\nparent = \"Social\"\n\
             key = [{ at = \"1,0\", kind = \"status\" }]\n",
        )
        .expect("the test deck parses");
        Deck {
            name: "T".to_owned(),
            device: decks::DeviceRow {
                id: "test".to_owned(),
                label: "test deck".to_owned(),
                keys: 6,
                columns: 3,
                rows: 2,
                encoders: 0,
                model: Some("TEST".to_owned()),
                profile_device_type: Some(0),
                device_type: None,
                twin_of: None,
                twin_name: None,
                dial_positions: Vec::new(),
            },
            pages: file.page,
            folders: file.folder,
        }
    }

    fn built_folder_deck() -> Bundle {
        Bundle::build(&folder_deck(), &catalog(), &[]).expect("the folder deck builds")
    }

    fn hostile_id() -> String {
        derived_uuid(&["T", "folder", "Hostile"])
    }

    fn written_page(bundle: &Bundle, id: &str) -> Option<Value> {
        let suffix = format!("/Profiles/{}/manifest.json", page_directory(id));
        bundle
            .files
            .iter()
            .find(|file| file.relative_path.ends_with(&suffix))
            .map(|file| serde_json::from_str(&file.contents).expect("a page is JSON"))
    }

    fn keypad(page: &Value) -> &Value {
        &page["Controllers"][0]["Actions"]
    }

    #[test]
    fn folder_page_is_written_but_not_listed() {
        let bundle = built_folder_deck();
        assert!(written_page(&bundle, &hostile_id()).is_some());
        let top: Value = bundle
            .files
            .iter()
            .find(|file| !file.relative_path.contains("/Profiles/"))
            .map(|file| serde_json::from_str(&file.contents).expect("the manifest is JSON"))
            .expect("a bundle manifest");
        let listed = top["Pages"]["Pages"].as_array().expect("Pages");
        assert_eq!(listed.len(), 2);
        assert!(!listed.contains(&Value::from(hostile_id())));
    }

    #[test]
    fn folder_has_back_key_at_origin_with_auto_exit_off() {
        let page = written_page(&built_folder_deck(), &hostile_id()).expect("the folder page");
        let back = &keypad(&page)["0,0"];
        assert_eq!(back["UUID"], BACK_TO_PARENT);
        assert_eq!(back["Plugin"]["UUID"], BACK_TO_PARENT);
        assert_eq!(back["Name"], "Parent Folder");
        assert_eq!(
            back["AutoExit"],
            serde_json::json!({ "Delay": 10, "Enabled": false })
        );
        assert_eq!(back["States"], serde_json::json!([{}]));
        assert_eq!(back.get("Resources"), Some(&Value::Null));
    }

    #[test]
    fn folder_key_names_the_folder_page_uuid() {
        let bundle = built_folder_deck();
        let social = written_page(&bundle, &derived_uuid(&["T", "page", "Social"]))
            .expect("the Social page");
        let key = &keypad(&social)["1,0"];
        assert_eq!(key["UUID"], OPEN_CHILD);
        assert_eq!(key["Plugin"]["UUID"], OPEN_CHILD);
        assert_eq!(key["Settings"]["ProfileUUID"], Value::from(hostile_id()));
        assert_eq!(key["States"], serde_json::json!([{ "Title": "HOSTILE" }]));
        assert_eq!(key["LinkedTitle"], true);
        assert_eq!(key.get("Resources"), Some(&Value::Null));
        assert!(key.get("AutoExit").is_none());

        let flight = written_page(&bundle, &derived_uuid(&["T", "page", "Flight"]))
            .expect("the Flight page");
        let status = &keypad(&flight)["0,0"];
        assert!(status.get("LinkedTitle").is_none() && status.get("Resources").is_none());
        let states = status["States"].as_array().expect("States");
        assert!(states.iter().all(|state| *state == serde_json::json!({})));
    }

    #[test]
    fn folder_keys_carry_parent_sd_page() {
        let page = written_page(&built_folder_deck(), &hostile_id()).expect("the folder page");
        let status = &keypad(&page)["1,0"];
        assert_eq!(status["UUID"], manifest::action_uuid("status"));
        assert_eq!(status["Settings"][SD_PAGE], 1);
        assert_eq!(status["Settings"][SD_PROFILE], "T");
    }

    #[test]
    fn deck_file_colour_wins() {
        let catalog = catalog();
        let decks = decks::load(&root()).expect("the deck files load");
        let deck = decks
            .iter()
            .find(|d| d.device.id == "plus-xl")
            .expect("the + XL");
        let bundle = Bundle::build(deck, &catalog, &[]).expect("the + XL builds");
        let index = deck
            .pages
            .iter()
            .position(|p| p.name == "Scanning")
            .expect("a Scanning page");
        let mut key = deck.pages[index]
            .key
            .iter()
            .find(|k| k.game_action.as_deref() == Some("v_invoke_ping"))
            .expect("PING on Scanning")
            .clone();
        key.settings
            .insert("icon_color".to_owned(), toml::Value::from("#ffffff"));
        let entry = bundle
            .key(deck, "page", index, (0, 0), &key, &catalog)
            .expect("the key builds");
        assert_eq!(
            entry.settings.get("icon_color"),
            Some(&Value::from("#ffffff"))
        );
    }
}
