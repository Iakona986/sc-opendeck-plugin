//! Reads the bundle's 2.0 and 3.0 profiles: which action sits where, with its settings and art.

use std::collections::HashMap;
use std::io::Read as _;
use std::path::Path;

use serde_json::Value;

pub struct Profile {
    pub name: String,
    pub model: String,
    pub pages: Vec<String>,
    pub page_map: HashMap<String, Page>,
    pub files: HashMap<String, Vec<u8>>,
}

pub struct Page {
    pub dir: String,
    pub name: String,
    pub actions: Vec<Action>,
}

#[derive(Clone)]
pub struct Action {
    pub controller: String,
    pub column: u32,
    pub row: u32,
    pub uuid: String,
    pub name: String,
    pub settings: Value,
    pub states: Vec<Value>,
}

#[must_use]
pub fn deck_of(model: &str) -> Option<(u32, u32, u32, u32)> {
    Some(match model {
        "20GBA9901" => (5, 3, 0, 0),
        "20GAT9901" => (8, 4, 0, 2),
        "20GBD9901" => (4, 2, 4, 7),
        "GRETSCH" => (3, 4, 4, 12),
        "UI Stream Deck" => (3, 4, 0, 11),
        "20GBX9901" => (9, 4, 6, 13),
        "20GAI9901" => (3, 2, 0, 1),
        "20GBJ9901" => (4, 2, 0, 9),
        "VSD/WiFi" => (5, 3, 0, 3),
        _ => return None,
    })
}

/// Columns of the dial grid above the keys; 0 draws the dials as one strip below them.
#[must_use]
pub fn dial_grid(model: &str) -> u32 {
    if model == "GRETSCH" {
        2
    } else {
        0
    }
}

pub fn load_all(bundle: &Path) -> Vec<Profile> {
    let dir = bundle.join("profiles");
    let mut paths: Vec<_> = std::fs::read_dir(&dir)
        .map(|entries| {
            entries
                .filter_map(|entry| entry.ok().map(|entry| entry.path()))
                .filter(|path| path.extension().is_some_and(|ext| ext == "streamDeckProfile"))
                .collect()
        })
        .unwrap_or_default();
    paths.sort();
    let mut profiles = Vec::new();
    for path in paths {
        match load(&path) {
            Ok(profile) => profiles.push(profile),
            Err(error) => eprintln!("deckview: skipping {}: {error}", path.display()),
        }
    }
    profiles
}

fn load(path: &Path) -> Result<Profile, String> {
    let file = std::fs::File::open(path).map_err(|e| e.to_string())?;
    let mut zip = zip::ZipArchive::new(file).map_err(|e| e.to_string())?;
    let mut entries = HashMap::new();
    for index in 0..zip.len() {
        let mut entry = zip.by_index(index).map_err(|e| e.to_string())?;
        if entry.is_dir() {
            continue;
        }
        let mut bytes = Vec::new();
        entry.read_to_end(&mut bytes).map_err(|e| e.to_string())?;
        entries.insert(entry.name().to_owned(), bytes);
    }

    let top_name = entries
        .keys()
        .find(|name| {
            let parts: Vec<&str> = name.split('/').collect();
            parts.last() == Some(&"manifest.json")
                && parts.len() >= 2
                && parts[parts.len() - 2].ends_with(".sdProfile")
        })
        .ok_or("no profile manifest")?
        .clone();
    let root = top_name.trim_end_matches("manifest.json");
    let top = json(&entries[&top_name])?;
    let pages_dir = format!("{root}Profiles/");

    let mut files = HashMap::new();
    let mut page_map = HashMap::new();
    for (name, bytes) in &entries {
        let Some(relative) = name.strip_prefix(&pages_dir) else {
            continue;
        };
        files.insert(relative.to_owned(), bytes.clone());
        let Some(dir) = relative.strip_suffix("/manifest.json") else {
            continue;
        };
        if dir.contains('/') {
            continue;
        }
        let Some(id) = page_uuid(dir) else {
            continue;
        };
        let manifest = json(bytes)?;
        page_map.insert(
            id,
            Page {
                dir: dir.to_owned(),
                name: manifest["Name"].as_str().unwrap_or_default().to_owned(),
                actions: actions(&manifest),
            },
        );
    }

    let pages = top["Pages"]["Pages"]
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(Value::as_str)
        .map(str::to_lowercase)
        .filter(|id| page_map.contains_key(id))
        .collect();
    let name = top["Name"].as_str().unwrap_or_default();
    Ok(Profile {
        name: name.trim_start_matches("profiles/").to_owned(),
        model: top["Device"]["Model"].as_str().unwrap_or_default().to_owned(),
        pages,
        page_map,
        files,
    })
}

fn json(bytes: &[u8]) -> Result<Value, String> {
    let text = String::from_utf8_lossy(bytes);
    serde_json::from_str(text.trim_start_matches('\u{feff}')).map_err(|e| e.to_string())
}

fn actions(page: &Value) -> Vec<Action> {
    let mut out = Vec::new();
    for controller in page["Controllers"].as_array().into_iter().flatten() {
        let kind = controller["Type"].as_str().unwrap_or("Keypad");
        let Some(placed) = controller["Actions"].as_object() else {
            continue;
        };
        for (position, action) in placed {
            let mut parts = position.split(',').map(|n| n.trim().parse::<u32>().ok());
            let (Some(Some(column)), Some(Some(row))) = (parts.next(), parts.next()) else {
                continue;
            };
            out.push(Action {
                controller: kind.to_owned(),
                column,
                row,
                uuid: action["UUID"].as_str().unwrap_or_default().to_owned(),
                name: action["Name"].as_str().unwrap_or_default().to_owned(),
                settings: action
                    .get("Settings")
                    .filter(|s| s.is_object())
                    .cloned()
                    .unwrap_or_else(|| Value::Object(Default::default())),
                states: action["States"].as_array().cloned().unwrap_or_default(),
            });
        }
    }
    out
}

const PAGE_DIGITS: &[u8; 32] = b"0123456789ABCDEFGHIJKLMNOPQRSTVW";

fn page_uuid(dir: &str) -> Option<String> {
    let hex: String = if dir.len() == 36 {
        dir.chars().filter(|c| *c != '-').collect()
    } else if dir.len() == 27 && dir.ends_with('Z') {
        let digit = |b: u8| PAGE_DIGITS.iter().position(|d| *d == b).map(|i| i as u128);
        let bytes = dir.as_bytes();
        let mut value: u128 = 0;
        for b in &bytes[..25] {
            value = (value << 5) | digit(*b)?;
        }
        value = (value << 3) | (digit(bytes[25])? >> 2);
        format!("{value:032x}")
    } else {
        return None;
    };
    if hex.len() != 32 || !hex.chars().all(|c| c.is_ascii_hexdigit()) {
        return None;
    }
    let hex = hex.to_lowercase();
    Some(format!(
        "{}-{}-{}-{}-{}",
        &hex[0..8],
        &hex[8..12],
        &hex[12..16],
        &hex[16..20],
        &hex[20..32]
    ))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_shipped_deck_has_a_shape() {
        assert_eq!(deck_of("20GBX9901"), Some((9, 4, 6, 13)));
        assert_eq!(deck_of("20GAI9901"), Some((3, 2, 0, 1)));
        assert_eq!(deck_of("20GBJ9901"), Some((4, 2, 0, 9)));
        assert_eq!(deck_of("VSD/WiFi"), Some((5, 3, 0, 3)));
    }

    #[test]
    fn both_directory_spellings_name_the_same_page() {
        assert_eq!(
            page_uuid("3MW1D80I109RT5RMRTBELFI6HOZ").as_deref(),
            Some("1dbe16a0-1208-13be-9776-df56eabe468e")
        );
        assert_eq!(
            page_uuid("7C5FE17D-527C-481D-93DF-E784B28EA186").as_deref(),
            Some("7c5fe17d-527c-481d-93df-e784b28ea186")
        );
        assert_eq!(page_uuid("Images"), None);
    }
}
