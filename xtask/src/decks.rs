//! Reads the deck files: each deck's profile, its pages in the fixed order, every key and dial.

use std::collections::BTreeSet;
use std::path::Path;

use anyhow::{bail, Context as _, Result};
use serde::Deserialize;

pub const PROFILES_DIR: &str = "profiles";

/// Page names in bundle order: the only names auto-switching matches.
pub const PAGE_ORDER: [&str; 9] = [
    "Flight",
    "Ship",
    "Ship Weapons",
    "Ship IFCS",
    "On Foot",
    "Social",
    "Mining",
    "Salvage",
    "Scanning",
];

// A Stream Deck profile holds at most 10 pages.
const _: () = assert!(PAGE_ORDER.len() <= 10);

/// The generator writes this on every plugin placement; a deck file may not.
pub const SD_PAGE: &str = "sd_page";

/// The generator writes the profile's name here on every plugin placement; a deck file may not.
pub const SD_PROFILE: &str = "sd_profile";

/// The generator writes the page's colour role on mode-page triggers; a deck file may not.
pub const ICON_ROLE: &str = "icon_role";

/// Settings only the generator writes.
pub const RESERVED_SETTINGS: [&str; 3] = [SD_PAGE, SD_PROFILE, ICON_ROLE];

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
struct Registry {
    device: Vec<DeviceRow>,
}

#[derive(Debug, Clone, PartialEq, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct DeviceRow {
    pub id: String,
    pub label: String,
    pub keys: u32,
    pub columns: u32,
    pub rows: u32,
    #[serde(default)]
    pub encoders: u32,
    #[serde(default)]
    pub model: Option<String>,
    #[serde(default)]
    pub profile_device_type: Option<u32>,
    #[serde(default)]
    pub device_type: Option<u32>,
    /// The deck whose pages this one shows, without dials.
    #[serde(default)]
    pub twin_of: Option<String>,
    #[serde(default)]
    pub twin_name: Option<String>,
    /// Controller position of each dial by index; empty means `"<index>,0"`.
    #[serde(default)]
    pub dial_positions: Vec<String>,
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
struct DeckFile {
    name: String,
    deck: String,
    page: Vec<Page>,
    #[serde(default)]
    folder: Vec<Folder>,
}

#[derive(Debug, Clone, PartialEq, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Page {
    pub name: String,
    pub label: String,
    #[serde(default)]
    pub key: Vec<Key>,
    #[serde(default)]
    pub dial: Vec<Dial>,
}

/// A folder: a page reached from a key on `parent`, outside the profile's page list.
#[derive(Debug, Clone, PartialEq, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Folder {
    pub name: String,
    pub label: String,
    pub parent: String,
    #[serde(default)]
    pub icon: Option<String>,
    #[serde(default)]
    pub key: Vec<Key>,
    #[serde(default)]
    pub dial: Vec<Dial>,
}

#[derive(Debug, Clone, PartialEq, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Key {
    pub at: String,
    #[serde(default)]
    pub kind: Option<KeyKind>,
    #[serde(default)]
    pub action: Option<String>,
    #[serde(default)]
    pub game_action: Option<String>,
    #[serde(default)]
    pub field: Option<String>,
    #[serde(default)]
    pub target: Option<String>,
    #[serde(default)]
    pub also: Vec<String>,
    #[serde(default)]
    pub label: Option<String>,
    #[serde(default)]
    pub settings: toml::Table,
}

#[derive(Clone, Copy, Debug, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "kebab-case")]
pub enum KeyKind {
    Trigger,
    StateToggle,
    Gauge,
    Annunciator,
    Status,
    Page,
    Folder,
}

impl KeyKind {
    /// Every shorthand for a plugin action, so a key naming one can be told to use `kind`.
    pub const ALL: [KeyKind; 6] = [
        KeyKind::Trigger,
        KeyKind::StateToggle,
        KeyKind::Gauge,
        KeyKind::Annunciator,
        KeyKind::Status,
        KeyKind::Page,
    ];

    /// The plugin action this shorthand places; a folder key is the app's own action.
    #[must_use]
    pub fn action(self) -> Option<&'static str> {
        match self {
            KeyKind::Trigger => Some("trigger"),
            KeyKind::StateToggle => Some("state-toggle"),
            KeyKind::Gauge => Some("gauge"),
            KeyKind::Annunciator => Some("annunciator"),
            KeyKind::Status => Some("status"),
            KeyKind::Page => Some("page-nav"),
            KeyKind::Folder => None,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Dial {
    pub at: u32,
    #[serde(default)]
    pub dial: Option<String>,
    #[serde(default)]
    pub preset: Option<String>,
    #[serde(default)]
    pub settings: toml::Table,
}

#[derive(Debug, Clone)]
pub struct Deck {
    pub name: String,
    pub device: DeviceRow,
    pub pages: Vec<Page>,
    pub folders: Vec<Folder>,
}

impl Deck {
    #[must_use]
    pub fn page_names(&self) -> Vec<&str> {
        self.pages.iter().map(|page| page.name.as_str()).collect()
    }

    /// Zero-based position of `name` in this deck's page order.
    #[must_use]
    pub fn page_index(&self, name: &str) -> Option<usize> {
        self.pages.iter().position(|page| page.name == name)
    }

    /// The controller position of dial `at`: the device row's `dial_positions`, else `"<at>,0"`.
    pub fn dial_position(&self, at: u32) -> Result<(u32, u32)> {
        let listed = usize::try_from(at)
            .ok()
            .and_then(|index| self.device.dial_positions.get(index));
        listed.map_or(Ok((at, 0)), |position| parse_position(position))
    }
}

/// Every deck `profiles.toml` describes, in its order, twins included.
pub fn load(root: &Path) -> Result<Vec<Deck>> {
    let registry: Registry = read_toml(&root.join("profiles.toml"))?;
    validate_registry(&registry)?;
    let inspector = inspector_settings(root)?;

    let mut originals = Vec::new();
    for row in registry.device.iter().filter(|row| row.twin_of.is_none()) {
        let path = root.join(PROFILES_DIR).join(format!("{}.toml", row.id));
        let file: DeckFile = read_toml(&path)?;
        if file.deck != row.id {
            bail!(
                "{} says `deck = \"{}\"`, but its file name says `{}`",
                path.display(),
                file.deck,
                row.id
            );
        }
        let deck = Deck {
            name: file.name,
            device: row.clone(), // clone: each deck owns its row; the registry is read once
            pages: ordered(file.page).with_context(|| format!("reading {}", path.display()))?,
            folders: file.folder,
        };
        check(&deck, &inspector).with_context(|| format!("checking {}", path.display()))?;
        originals.push(deck);
    }
    assemble(&registry, originals, &inspector)
}

fn validate_registry(registry: &Registry) -> Result<()> {
    let mut ids = BTreeSet::new();
    for row in &registry.device {
        if !ids.insert(row.id.as_str()) {
            bail!("profiles.toml describes `{}` twice", row.id);
        }
        if row.columns * row.rows != row.keys {
            bail!(
                "profiles.toml gives the {} {} keys in a {}x{} grid",
                row.label,
                row.keys,
                row.columns,
                row.rows
            );
        }
    }
    for row in &registry.device {
        match (&row.twin_of, &row.twin_name) {
            (None, None) => {}
            (None, Some(_)) => bail!("`{}` has a `twin_name` but no `twin_of`", row.id),
            (Some(_), None) => bail!("`{}` is a twin with no `twin_name`", row.id),
            (Some(source), Some(_)) => {
                let original = registry
                    .device
                    .iter()
                    .find(|candidate| &candidate.id == source)
                    .with_context(|| {
                        format!(
                            "`{}` is a twin of `{source}`, which profiles.toml lacks",
                            row.id
                        )
                    })?;
                if original.twin_of.is_some() {
                    bail!(
                        "`{}` is a twin of `{source}`, which is itself a twin",
                        row.id
                    );
                }
            }
        }
    }
    Ok(())
}

fn assemble(
    registry: &Registry,
    originals: Vec<Deck>,
    inspector: &BTreeSet<String>,
) -> Result<Vec<Deck>> {
    let mut decks = originals;
    let twins = registry
        .device
        .iter()
        .filter_map(|row| row.twin_of.as_deref().map(|source| (row, source)));
    for (row, source) in twins {
        let original = decks
            .iter()
            .find(|deck| deck.device.id == source)
            .with_context(|| {
                format!(
                    "`{}` is a twin of `{source}`, which has no deck file",
                    row.id
                )
            })?;
        // clone: the twin owns copies of its row and of its source's pages and folders
        let twin = Deck {
            name: row
                .twin_name
                .clone()
                .with_context(|| format!("`{}` is a twin with no `twin_name`", row.id))?,
            device: row.clone(),
            pages: original
                .pages
                .iter()
                .map(|page| Page {
                    name: page.name.clone(),
                    label: page.label.clone(),
                    key: page.key.clone(),
                    dial: Vec::new(),
                })
                .collect(),
            folders: original
                .folders
                .iter()
                .map(|folder| Folder {
                    name: folder.name.clone(),
                    label: folder.label.clone(),
                    parent: folder.parent.clone(),
                    icon: folder.icon.clone(),
                    key: folder.key.clone(),
                    dial: Vec::new(),
                })
                .collect(),
        };
        check(&twin, inspector).with_context(|| format!("checking the twin `{}`", row.id))?;
        decks.push(twin);
    }

    decks.sort_by_key(|deck| {
        registry
            .device
            .iter()
            .position(|row| row.id == deck.device.id)
    });

    let mut names = BTreeSet::new();
    for deck in &decks {
        if !names.insert(deck.name.as_str()) {
            bail!(
                "two decks name their profile `{}`; the app keys profiles by name",
                deck.name
            );
        }
    }
    Ok(decks)
}

fn ordered(mut pages: Vec<Page>) -> Result<Vec<Page>> {
    if pages.is_empty() {
        bail!("a deck file has no pages");
    }
    let mut seen = BTreeSet::new();
    for page in &pages {
        if !PAGE_ORDER.contains(&page.name.as_str()) {
            bail!(
                "page `{}` is not one of {PAGE_ORDER:?}, the names auto-switching matches",
                page.name
            );
        }
        if !seen.insert(page.name.as_str()) {
            bail!("page `{}` appears twice", page.name);
        }
    }
    pages.sort_by_key(|page| PAGE_ORDER.iter().position(|name| *name == page.name));
    Ok(pages)
}

fn check(deck: &Deck, inspector: &BTreeSet<String>) -> Result<()> {
    let device = &deck.device;
    if !device.dial_positions.is_empty() {
        if device.dial_positions.len() != usize::try_from(device.encoders)? {
            bail!(
                "profiles.toml lists {} dial positions for the {}'s {} dials",
                device.dial_positions.len(),
                device.label,
                device.encoders
            );
        }
        let distinct: BTreeSet<(u32, u32)> = device
            .dial_positions
            .iter()
            .enumerate()
            .map(|(index, position)| {
                parse_position(position)
                    .with_context(|| format!("profiles.toml: the {}'s dial {index}", device.label))
            })
            .collect::<Result<_>>()?;
        if distinct.len() != device.dial_positions.len() {
            bail!(
                "profiles.toml gives two of the {}'s dials one position",
                device.label
            );
        }
    }
    for page in &deck.pages {
        check_surface(deck, &page.name, &page.key, &page.dial, inspector)?;
    }
    for folder in &deck.folders {
        let place = format!("folder `{}`", folder.name);
        check_surface(deck, &place, &folder.key, &folder.dial, inspector)?;
    }
    check_folders(deck)
}

fn check_surface(
    deck: &Deck,
    place: &str,
    keys: &[Key],
    dials: &[Dial],
    inspector: &BTreeSet<String>,
) -> Result<()> {
    let device = &deck.device;
    let mut used = BTreeSet::new();
    for key in keys {
        let at = parse_position(&key.at).with_context(|| format!("{place}: a key"))?;
        if at.0 >= device.columns || at.1 >= device.rows {
            bail!(
                "{place}: the key at {} is outside the {}'s {}x{} grid",
                key.at,
                device.label,
                device.columns,
                device.rows
            );
        }
        if !used.insert(at) {
            bail!("{place}: two keys at {}", key.at);
        }
        key_shape(key).with_context(|| format!("{place}: the key at {}", key.at))?;
        let opens_folder = key.kind == Some(KeyKind::Folder);
        for target in key.target.iter().chain(&key.also) {
            let (found, what) = if opens_folder {
                (
                    deck.folders.iter().any(|folder| &folder.name == target),
                    "folder",
                )
            } else {
                (deck.page_index(target).is_some(), "page")
            };
            if !found {
                bail!(
                    "{place}: the key at {} opens `{target}`, a {what} this deck does not have",
                    key.at
                );
            }
        }
        settings_exist(&key.settings, inspector)
            .with_context(|| format!("{place}: the key at {}", key.at))?;
    }

    let mut taken = BTreeSet::new();
    for dial in dials {
        if dial.at >= device.encoders {
            bail!(
                "{place}: dial `at = {}` is beyond the {}; `at` counts from 0 and it has {} dials",
                dial.at,
                device.label,
                device.encoders
            );
        }
        if !taken.insert(dial.at) {
            bail!("{place}: two dials at {}", dial.at);
        }
        dial_shape(dial).with_context(|| format!("{place}: dial {}", dial.at))?;
        settings_exist(&dial.settings, inspector)
            .with_context(|| format!("{place}: dial {}", dial.at))?;
    }
    Ok(())
}

fn check_folders(deck: &Deck) -> Result<()> {
    let mut names = BTreeSet::new();
    for folder in &deck.folders {
        if !names.insert(folder.name.as_str()) {
            bail!("folder `{}` appears twice", folder.name);
        }
        if deck.page_index(&folder.parent).is_none() {
            bail!(
                "folder `{}` names `{}` as its parent, a page this deck does not have",
                folder.name,
                folder.parent
            );
        }
        for key in &folder.key {
            if parse_position(&key.at)? == (0, 0) {
                bail!(
                    "folder `{}`: the app drops the key at 0,0 for its back key",
                    folder.name
                );
            }
            if key.kind == Some(KeyKind::Folder) {
                bail!(
                    "folder `{}`: the key at {} opens a folder, and folders do not nest",
                    folder.name,
                    key.at
                );
            }
        }
        let opens = |key: &&Key| {
            key.kind == Some(KeyKind::Folder) && key.target.as_ref() == Some(&folder.name)
        };
        if let Some(stray) = deck
            .pages
            .iter()
            .find(|page| page.name != folder.parent && page.key.iter().any(|key| opens(&key)))
        {
            bail!(
                "folder `{}` is opened from `{}`, but its parent is `{}`",
                folder.name,
                stray.name,
                folder.parent
            );
        }
        let openers = deck
            .pages
            .iter()
            .flat_map(|page| &page.key)
            .filter(opens)
            .count();
        if openers != 1 {
            bail!(
                "folder `{}` is opened by {openers} keys on `{}`; it needs exactly one",
                folder.name,
                folder.parent
            );
        }
    }
    Ok(())
}

fn key_shape(key: &Key) -> Result<()> {
    match (key.kind, &key.action) {
        (Some(KeyKind::Page), None) if key.target.is_none() => bail!("a page key needs a `target`"),
        (Some(KeyKind::Folder), None) if key.target.is_none() => {
            bail!("a folder key needs a `target`")
        }
        (Some(KeyKind::Folder), None) if !key.also.is_empty() => {
            bail!("a folder key takes no `also`")
        }
        (Some(KeyKind::Folder), None) if !key.settings.is_empty() => {
            bail!("a folder key is the app's own action and takes no `settings`")
        }
        (Some(_), None) | (None, Some(_)) => Ok(()),
        _ => bail!("must name exactly one of `kind` and `action`"),
    }
}

fn dial_shape(dial: &Dial) -> Result<()> {
    match (&dial.dial, &dial.preset) {
        (Some(_), None) | (None, Some(_)) => Ok(()),
        _ => bail!("must name exactly one of `dial` and `preset`"),
    }
}

fn settings_exist(settings: &toml::Table, inspector: &BTreeSet<String>) -> Result<()> {
    for name in settings.keys() {
        if RESERVED_SETTINGS.contains(&name.as_str()) {
            bail!("sets `{name}`, which the generator owns");
        }
        if !inspector.contains(name) {
            bail!("sets `{name}`, which no `data-setting` in pi.html writes");
        }
    }
    Ok(())
}

/// Every `data-setting` value in `pi.html`, quoted either way, spaces allowed around `=`.
pub fn inspector_settings(root: &Path) -> Result<BTreeSet<String>> {
    let path = crate::pi_html::path(root);
    let html =
        std::fs::read_to_string(&path).with_context(|| format!("reading {}", path.display()))?;
    crate::pi_html::data_settings(&html).with_context(|| format!("reading {}", path.display()))
}

pub fn parse_position(at: &str) -> Result<(u32, u32)> {
    let (column, row) = at
        .split_once(',')
        .with_context(|| format!("the position {at:?} is not `column,row`"))?;
    let column = column
        .trim()
        .parse()
        .with_context(|| format!("the position {at:?} has a non-numeric column"))?;
    let row = row
        .trim()
        .parse()
        .with_context(|| format!("the position {at:?} has a non-numeric row"))?;
    Ok((column, row))
}

pub(crate) fn read_toml<T: serde::de::DeserializeOwned>(path: &Path) -> Result<T> {
    let text =
        std::fs::read_to_string(path).with_context(|| format!("reading {}", path.display()))?;
    toml::from_str(&text).with_context(|| format!("parsing {}", path.display()))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn device(columns: u32, rows: u32, encoders: u32) -> DeviceRow {
        DeviceRow {
            id: "test".to_owned(),
            label: "test deck".to_owned(),
            keys: columns * rows,
            columns,
            rows,
            encoders,
            model: Some("TEST".to_owned()),
            profile_device_type: Some(0),
            device_type: None,
            twin_of: None,
            twin_name: None,
            dial_positions: Vec::new(),
        }
    }

    fn deck(text: &str, device: DeviceRow) -> Result<Deck> {
        let file: DeckFile = toml::from_str(text)?;
        Ok(Deck {
            name: file.name,
            device,
            pages: ordered(file.page)?,
            folders: file.folder,
        })
    }

    fn inspector() -> BTreeSet<String> {
        BTreeSet::from(["fd_start".to_owned(), "mm_press".to_owned()])
    }

    fn checked(text: &str, device: DeviceRow) -> Result<Deck> {
        let deck = deck(text, device)?;
        check(&deck, &inspector())?;
        Ok(deck)
    }

    const HEAD: &str = "name = \"T\"\ndeck = \"test\"\n";

    #[test]
    fn pages_sort_into_the_fixed_order() {
        let text = format!(
            "{HEAD}[[page]]\nname = \"On Foot\"\nlabel = \"SELF\"\n\
             [[page]]\nname = \"Flight\"\nlabel = \"FLY\"\n"
        );
        let deck = checked(&text, device(2, 1, 0)).expect("a valid deck");
        assert_eq!(deck.page_names(), ["Flight", "On Foot"]);
    }

    #[test]
    fn an_unknown_or_repeated_page_name_is_rejected() {
        let unknown = format!("{HEAD}[[page]]\nname = \"Cockpit\"\nlabel = \"C\"\n");
        assert!(
            format!("{:#}", checked(&unknown, device(2, 1, 0)).unwrap_err()).contains("Cockpit")
        );
        let twice = format!(
            "{HEAD}[[page]]\nname = \"Flight\"\nlabel = \"A\"\n[[page]]\nname = \"Flight\"\nlabel = \"B\"\n"
        );
        assert!(format!("{:#}", checked(&twice, device(2, 1, 0)).unwrap_err()).contains("twice"));
    }

    #[test]
    fn a_key_outside_the_grid_or_on_a_used_slot_is_rejected() {
        let outside = format!(
            "{HEAD}[[page]]\nname = \"Flight\"\nlabel = \"FLY\"\nkey = [{{ at = \"2,0\", kind = \"status\" }}]\n"
        );
        assert!(
            format!("{:#}", checked(&outside, device(2, 1, 0)).unwrap_err()).contains("outside")
        );
        let twice = format!(
            "{HEAD}[[page]]\nname = \"Flight\"\nlabel = \"FLY\"\n\
             key = [{{ at = \"0,0\", kind = \"status\" }}, {{ at = \"0,0\", kind = \"status\" }}]\n"
        );
        assert!(
            format!("{:#}", checked(&twice, device(2, 1, 0)).unwrap_err()).contains("two keys")
        );
    }

    #[test]
    fn a_page_key_to_a_page_the_deck_lacks_is_rejected() {
        let text = format!(
            "{HEAD}[[page]]\nname = \"Flight\"\nlabel = \"FLY\"\nkey = [{{ at = \"0,0\", kind = \"page\", target = \"Ship\" }}]\n"
        );
        assert!(format!("{:#}", checked(&text, device(2, 1, 0)).unwrap_err()).contains("Ship"));
    }

    #[test]
    fn a_setting_no_inspector_control_writes_is_rejected_and_generator_settings_are_reserved() {
        let unknown = format!(
            "{HEAD}[[page]]\nname = \"Flight\"\nlabel = \"FLY\"\n\
             key = [{{ at = \"0,0\", action = \"master-mode\", settings = {{ mm_pres = \"nav\" }} }}]\n"
        );
        assert!(
            format!("{:#}", checked(&unknown, device(2, 1, 0)).unwrap_err()).contains("mm_pres")
        );
        let reserved = format!(
            "{HEAD}[[page]]\nname = \"Flight\"\nlabel = \"FLY\"\n\
             key = [{{ at = \"0,0\", kind = \"status\", settings = {{ sd_page = 0 }} }}]\n"
        );
        assert!(
            format!("{:#}", checked(&reserved, device(2, 1, 0)).unwrap_err()).contains(SD_PAGE)
        );
        let reserved = format!(
            "{HEAD}[[page]]\nname = \"Flight\"\nlabel = \"FLY\"\n\
             key = [{{ at = \"0,0\", kind = \"status\", settings = {{ sd_profile = \"Mine\" }} }}]\n"
        );
        assert!(
            format!("{:#}", checked(&reserved, device(2, 1, 0)).unwrap_err()).contains(SD_PROFILE)
        );
    }

    #[test]
    fn icon_role_is_reserved_in_deck_files() {
        let reserved = format!(
            "{HEAD}[[page]]\nname = \"Flight\"\nlabel = \"FLY\"\n\
             key = [{{ at = \"0,0\", kind = \"status\", settings = {{ icon_role = \"mode\" }} }}]\n"
        );
        assert!(
            format!("{:#}", checked(&reserved, device(2, 1, 0)).unwrap_err()).contains(ICON_ROLE)
        );
    }

    #[test]
    fn a_dial_beyond_the_deck_is_rejected() {
        let text = format!(
            "{HEAD}[[page]]\nname = \"Flight\"\nlabel = \"FLY\"\ndial = [{{ at = 4, dial = \"encoder-pilot\" }}]\n"
        );
        assert!(format!("{:#}", checked(&text, device(4, 2, 4)).unwrap_err()).contains("beyond"));
    }

    #[test]
    fn a_dial_sits_at_its_listed_position_or_on_row_zero() {
        let text = format!("{HEAD}[[page]]\nname = \"Flight\"\nlabel = \"FLY\"\n");
        let mut grid = device(3, 4, 4);
        let plain = deck(&text, grid.clone()).expect("a valid deck");
        assert_eq!(plain.dial_position(2).expect("a position"), (2, 0));
        grid.dial_positions = ["0,0", "1,0", "0,1", "1,1"].map(str::to_owned).to_vec();
        let listed = deck(&text, grid).expect("a valid deck");
        assert_eq!(listed.dial_position(2).expect("a position"), (0, 1));
    }

    fn flight(body: &str) -> String {
        format!("{HEAD}[[page]]\nname = \"Flight\"\nlabel = \"FLY\"\n{body}")
    }

    fn rejected(text: &str, device: DeviceRow) -> String {
        format!(
            "{:#}",
            checked(text, device).expect_err("the deck is rejected")
        )
    }

    #[test]
    fn a_key_names_exactly_one_of_kind_and_action() {
        let both = flight("key = [{ at = \"0,0\", kind = \"status\", action = \"pilot\" }]\n");
        assert!(rejected(&both, device(2, 1, 0)).contains("exactly one of `kind` and `action`"));
        let neither = flight("key = [{ at = \"0,0\" }]\n");
        assert!(rejected(&neither, device(2, 1, 0)).contains("exactly one of `kind` and `action`"));
    }

    #[test]
    fn a_page_key_needs_a_target() {
        let page = flight("key = [{ at = \"0,0\", kind = \"page\" }]\n");
        assert!(rejected(&page, device(2, 1, 0)).contains("`target`"));
    }

    #[test]
    fn a_dial_names_exactly_one_of_dial_and_preset() {
        let message = "exactly one of `dial` and `preset`";
        let both = flight(
            "dial = [{ at = 0, dial = \"encoder-pilot\", preset = \"flight-instruments\" }]\n",
        );
        assert!(rejected(&both, device(4, 2, 4)).contains(message));
        let neither = flight("dial = [{ at = 0 }]\n");
        assert!(rejected(&neither, device(4, 2, 4)).contains(message));
        let retired = flight("dial = [{ at = 0, kind = \"placeholder\", label = \"LASER\" }]\n");
        assert!(rejected(&retired, device(4, 2, 4)).contains("unknown field"));
    }

    #[test]
    fn dial_positions_must_match_the_dials_and_differ() {
        let text = flight("");
        let mut short = device(3, 4, 4);
        short.dial_positions = ["0,0", "1,0"].map(str::to_owned).to_vec();
        assert!(rejected(&text, short).contains("lists 2 dial positions"));
        let mut repeated = device(3, 4, 2);
        repeated.dial_positions = ["0,0", "0,0"].map(str::to_owned).to_vec();
        assert!(rejected(&text, repeated).contains("one position"));
        let mut malformed = device(3, 4, 2);
        malformed.dial_positions = ["0,0", "x,1"].map(str::to_owned).to_vec();
        assert!(rejected(&text, malformed).contains("dial 1"));
    }

    #[test]
    fn two_dials_at_one_slot_or_an_unknown_dial_setting_is_rejected() {
        let twice = flight(
            "dial = [{ at = 1, dial = \"encoder-pilot\" }, { at = 1, dial = \"encoder-game\" }]\n",
        );
        assert!(rejected(&twice, device(4, 2, 4)).contains("two dials at 1"));
        let unknown = flight(
            "dial = [{ at = 0, dial = \"encoder-instruments\", settings = { fd_strat = \"alt\" } }]\n",
        );
        let message = rejected(&unknown, device(4, 2, 4));
        assert!(message.contains("fd_strat") && message.contains("dial 0"));
    }

    fn social(page_keys: &str, folder: &str) -> String {
        format!(
            "{HEAD}[[page]]\nname = \"Social\"\nlabel = \"SOC\"\nkey = [{page_keys}]\n\
             [[folder]]\nname = \"Hostile\"\nlabel = \"HOSTILE\"\nparent = \"Social\"\n{folder}"
        )
    }

    const OPENS_HOSTILE: &str = "{ at = \"1,0\", kind = \"folder\", target = \"Hostile\" }";

    #[test]
    fn a_folder_with_its_key_is_accepted() {
        let text = social(
            OPENS_HOSTILE,
            "key = [{ at = \"1,0\", kind = \"status\" }]\n",
        );
        let deck = checked(&text, device(2, 1, 0)).expect("a valid deck");
        assert_eq!(deck.folders.len(), 1);
    }

    #[test]
    fn folder_key_at_origin_is_rejected() {
        let text = social(
            OPENS_HOSTILE,
            "key = [{ at = \"0,0\", kind = \"status\" }]\n",
        );
        let message = rejected(&text, device(2, 1, 0));
        assert!(
            message.contains("Hostile") && message.contains("0,0"),
            "{message}"
        );
    }

    #[test]
    fn folder_target_must_exist() {
        let text = social(
            "{ at = \"1,0\", kind = \"folder\", target = \"Friendly\" }",
            "",
        );
        let message = rejected(&text, device(2, 1, 0));
        assert!(
            message.contains("`Friendly`, a folder this deck does not have"),
            "{message}"
        );
        let also = social(
            "{ at = \"1,0\", kind = \"folder\", target = \"Hostile\", also = [\"Hostile\"] }",
            "",
        );
        let message = rejected(&also, device(2, 1, 0));
        assert!(
            message.contains("a folder key takes no `also`"),
            "{message}"
        );
    }

    #[test]
    fn untargeted_folder_is_rejected() {
        let none = social("{ at = \"1,0\", kind = \"status\" }", "");
        let message = rejected(&none, device(2, 1, 0));
        assert!(message.contains("Hostile"), "{message}");
        let twice = social(
            &format!(
                "{OPENS_HOSTILE}, {{ at = \"0,0\", kind = \"folder\", target = \"Hostile\" }}"
            ),
            "",
        );
        let message = rejected(&twice, device(2, 1, 0));
        assert!(message.contains("Hostile"), "{message}");
    }

    #[test]
    fn a_folder_parent_must_be_a_page_of_the_deck() {
        let text = social(OPENS_HOSTILE, "").replace("parent = \"Social\"", "parent = \"Mining\"");
        assert!(rejected(&text, device(2, 1, 0)).contains("Mining"));
    }

    #[test]
    fn a_folder_key_outside_the_grid_or_with_an_unknown_setting_is_rejected() {
        let outside = social(
            OPENS_HOSTILE,
            "key = [{ at = \"2,0\", kind = \"status\" }]\n",
        );
        assert!(rejected(&outside, device(2, 1, 0)).contains("outside"));
        let unknown = social(
            OPENS_HOSTILE,
            "key = [{ at = \"1,0\", kind = \"status\", settings = { nope = 1 } }]\n",
        );
        assert!(rejected(&unknown, device(2, 1, 0)).contains("nope"));
    }

    #[test]
    fn folder_opener_must_be_on_its_parent_page() {
        let social = social("", "");
        let text = social.replacen(
            "[[page]]",
            &format!(
                "[[page]]\nname = \"Flight\"\nlabel = \"FLY\"\nkey = [{OPENS_HOSTILE}]\n[[page]]"
            ),
            1,
        );
        let message = rejected(&text, device(2, 1, 0));
        assert!(
            message.contains("Hostile") && message.contains("Social"),
            "{message}"
        );
    }

    #[test]
    fn folders_do_not_nest() {
        let text = social(
            OPENS_HOSTILE,
            "key = [{ at = \"1,0\", kind = \"folder\", target = \"Hostile\" }]\n",
        );
        assert!(rejected(&text, device(2, 1, 0)).contains("nest"));
    }

    #[test]
    fn a_twin_copies_folders_without_their_dials() {
        let registry = registry(ROWS);
        let text = "name = \"Big\"\ndeck = \"big\"\n[[page]]\nname = \"Social\"\nlabel = \"SOC\"\n\
                    key = [{ at = \"1,0\", kind = \"folder\", target = \"Hostile\" }]\n\
                    [[folder]]\nname = \"Hostile\"\nlabel = \"HOSTILE\"\nparent = \"Social\"\n\
                    dial = [{ at = 0, dial = \"encoder-pilot\" }]\n";
        let big = deck(text, registry.device[0].clone()).expect("a valid deck");
        check(&big, &inspector()).expect("a checked deck");
        let decks = assemble(&registry, vec![big], &inspector()).expect("the decks assemble");
        assert_eq!(decks[1].folders[0].name, "Hostile");
        assert!(!decks[0].folders[0].dial.is_empty() && decks[1].folders[0].dial.is_empty());
    }

    #[test]
    fn a_tab_also_lit_for_a_missing_page_is_rejected() {
        let text = flight(
            "key = [{ at = \"0,0\", kind = \"page\", target = \"Flight\", also = [\"Mining\"] }]\n",
        );
        assert!(rejected(&text, device(2, 1, 0)).contains("Mining"));
    }

    #[test]
    fn a_key_past_the_last_row_is_rejected() {
        let text = flight("key = [{ at = \"0,1\", kind = \"status\" }]\n");
        assert!(rejected(&text, device(2, 1, 0)).contains("outside"));
    }

    #[test]
    fn a_malformed_position_is_rejected_with_its_page() {
        for at in ["0", "a,0", "0,b", "-1,0"] {
            let text = flight(&format!("key = [{{ at = \"{at}\", kind = \"status\" }}]\n"));
            let message = rejected(&text, device(2, 1, 0));
            assert!(
                message.contains("Flight: a key") && message.contains(at),
                "{message}"
            );
        }
    }

    const ROWS: &str = "\
        [[device]]\nid = \"big\"\nlabel = \"Big\"\nkeys = 8\ncolumns = 4\nrows = 2\nencoders = 4\n\
        [[device]]\nid = \"copy\"\nlabel = \"Copy\"\nkeys = 8\ncolumns = 4\nrows = 2\n\
        twin_of = \"big\"\ntwin_name = \"Copy\"\n";

    fn registry(text: &str) -> Registry {
        toml::from_str(text).expect("a registry parses")
    }

    fn invalid(text: &str) -> String {
        format!(
            "{:#}",
            validate_registry(&registry(text)).expect_err("the registry is rejected")
        )
    }

    #[test]
    fn the_registry_rejects_bad_rows() {
        validate_registry(&registry(ROWS)).expect("a valid registry");
        let row = "[[device]]\nid = \"big\"\nlabel = \"Again\"\nkeys = 1\ncolumns = 1\nrows = 1\n";
        assert!(invalid(&format!("{ROWS}{row}")).contains("`big` twice"));
        assert!(
            invalid(&ROWS.replace("keys = 8\ncolumns = 4", "keys = 9\ncolumns = 4"))
                .contains("4x2 grid")
        );
        assert!(
            invalid(&ROWS.replace("twin_of = \"big\"", "twin_of = \"gone\"")).contains("lacks")
        );
        assert!(invalid(&ROWS.replace("twin_name = \"Copy\"\n", "")).contains("no `twin_name`"));
        assert!(invalid(&ROWS.replace("twin_of = \"big\"\n", "")).contains("no `twin_of`"));
        let twin_of_twin = "[[device]]\nid = \"third\"\nlabel = \"Third\"\nkeys = 8\ncolumns = 4\n\
                            rows = 2\ntwin_of = \"copy\"\ntwin_name = \"Third\"\n";
        assert!(invalid(&format!("{ROWS}{twin_of_twin}")).contains("itself a twin"));
    }

    fn original(registry: &Registry, name: &str) -> Deck {
        let text = format!(
            "name = \"{name}\"\ndeck = \"big\"\n[[page]]\nname = \"Flight\"\nlabel = \"FLY\"\n\
             key = [{{ at = \"0,0\", kind = \"status\" }}]\n\
             dial = [{{ at = 0, dial = \"encoder-pilot\" }}]\n"
        );
        let deck = deck(&text, registry.device[0].clone()).expect("a valid deck");
        check(&deck, &inspector()).expect("a checked deck");
        deck
    }

    #[test]
    fn a_twin_shows_its_source_pages_without_dials() {
        let registry = registry(ROWS);
        let decks = assemble(&registry, vec![original(&registry, "Big")], &inspector())
            .expect("the decks assemble");
        let names: Vec<&str> = decks.iter().map(|deck| deck.name.as_str()).collect();
        assert_eq!(names, ["Big", "Copy"]);
        assert_eq!(decks[1].pages[0].key, decks[0].pages[0].key);
        assert!(!decks[0].pages[0].dial.is_empty() && decks[1].pages[0].dial.is_empty());
    }

    #[test]
    fn two_decks_with_one_profile_name_are_rejected() {
        let registry = registry(ROWS);
        let error = assemble(&registry, vec![original(&registry, "Copy")], &inspector())
            .expect_err("the names collide");
        assert!(format!("{error:#}").contains("two decks name their profile `Copy`"));
    }

    #[test]
    fn the_inspector_lists_the_settings_it_writes() {
        let settings = inspector_settings(&crate::root()).expect("pi.html reads");
        assert!(settings.contains("nav_page") && settings.contains("fd_start"));
    }
}
