//! Answers for the Stream Deck Assistant: each action's settings schema and the lookup methods.

use std::collections::BTreeMap;
use std::path::Path;

use serde_json::{json, Value};

use crate::keys::{ACTION_PREFIX, PAGE_NAV};
use crate::profiles::DECK_PROFILES;
use crate::settings::ACTION_SETTINGS;

const LIST_PAGES: &str = "list_pages";

pub struct Schemas {
    by_action: BTreeMap<String, Result<Value, String>>,
}

impl Schemas {
    /// Reads `<dir>/assistant/<id>.json` for each id; a file that fails is kept as its error.
    pub fn load(dir: &Path, ids: &[&str]) -> Schemas {
        let by_action = ids
            .iter()
            .map(|id| {
                let path = dir.join("assistant").join(format!("{id}.json"));
                let loaded = std::fs::read_to_string(&path)
                    .map_err(|e| format!("{}: {e}", path.display()))
                    .and_then(|text| {
                        serde_json::from_str::<Value>(&text)
                            .map_err(|e| format!("{}: {e}", path.display()))
                    });
                ((*id).to_string(), loaded)
            })
            .collect();
        Schemas { by_action }
    }

    /// Loads every action the plugin declares.
    pub fn load_all(dir: &Path) -> Schemas {
        let ids: Vec<&str> = ACTION_SETTINGS
            .iter()
            .filter_map(|a| a.action.strip_prefix(ACTION_PREFIX))
            .collect();
        Schemas::load(dir, &ids)
    }

    pub fn failures(&self) -> impl Iterator<Item = (&str, &str)> {
        self.by_action
            .iter()
            .filter_map(|(id, r)| r.as_ref().err().map(|e| (id.as_str(), e.as_str())))
    }
}

#[derive(Debug, thiserror::Error)]
pub enum AssistantError {
    #[error("StarDeck has no action {0}")]
    UnknownAction(String),
    #[error("StarDeck has no method {0}")]
    UnknownMethod(String),
    #[error("{0}")]
    InvalidArguments(String),
    #[error("{0}")]
    Internal(String),
}

impl AssistantError {
    pub fn code(&self) -> i32 {
        match self {
            AssistantError::UnknownAction(_) | AssistantError::UnknownMethod(_) => -32601,
            AssistantError::InvalidArguments(_) => -32602,
            AssistantError::Internal(_) => -32603,
        }
    }
}

fn deck_ids() -> Vec<&'static str> {
    DECK_PROFILES.iter().map(|p| p.id).collect()
}

fn list_pages_method() -> Value {
    json!({
        "name": LIST_PAGES,
        "description": "Lists the pages of StarDeck's profile for one Stream Deck model, to set a page tab's nav_page. Use the model of the deck the key is on.",
        "inputSchema": {
            "type": "object",
            "properties": {
                "deck": {
                    "type": "string",
                    "enum": deck_ids(),
                    "description": "The Stream Deck model the key is on.",
                },
            },
            "required": ["deck"],
        },
    })
}

pub fn configuration_context(
    schemas: &Schemas,
    action_uuid: &str,
) -> Result<Value, AssistantError> {
    let unknown = || AssistantError::UnknownAction(action_uuid.to_string());
    let short = action_uuid
        .get(..ACTION_PREFIX.len())
        .filter(|prefix| prefix.eq_ignore_ascii_case(ACTION_PREFIX))
        .map(|_| action_uuid[ACTION_PREFIX.len()..].to_ascii_lowercase())
        .ok_or_else(unknown)?;
    let entry = schemas.by_action.get(&short).ok_or_else(unknown)?;
    let schema = entry.as_ref().map_err(|_| {
        AssistantError::Internal(format!(
            "StarDeck's description of {short} is missing; reinstall the plugin"
        ))
    })?;
    let methods = if short.eq_ignore_ascii_case(&PAGE_NAV[ACTION_PREFIX.len()..]) {
        vec![list_pages_method()]
    } else {
        Vec::new()
    };
    Ok(json!({
        "status": "configure",
        "settingsSchema": schema,
        "methods": methods,
    }))
}

pub fn invoke(name: &str, arguments: &Value) -> Result<Value, AssistantError> {
    if name != LIST_PAGES {
        return Err(AssistantError::UnknownMethod(name.to_string()));
    }
    let valid = || {
        AssistantError::InvalidArguments(format!("deck must be one of: {}", deck_ids().join(", ")))
    };
    let deck = arguments
        .get("deck")
        .and_then(Value::as_str)
        .ok_or_else(valid)?;
    let profile = DECK_PROFILES
        .iter()
        .find(|p| p.id == deck)
        .ok_or_else(valid)?;
    let pages: Vec<Value> = profile
        .pages
        .iter()
        .zip(profile.labels)
        .enumerate()
        .map(|(i, (page, label))| json!({ "const": i + 1, "title": format!("{label} ({page})") }))
        .collect();
    Ok(Value::Array(pages))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn bundle() -> std::path::PathBuf {
        Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("../..")
            .join(crate::BUNDLE_DIR)
    }

    fn real() -> Schemas {
        Schemas::load_all(&bundle())
    }

    fn uuid(short: &str) -> String {
        format!("{ACTION_PREFIX}{short}")
    }

    fn titles(deck: &str) -> Vec<String> {
        invoke(LIST_PAGES, &json!({ "deck": deck }))
            .expect("known deck")
            .as_array()
            .expect("array")
            .iter()
            .map(|e| e["title"].as_str().expect("title").to_string())
            .collect()
    }

    #[test]
    fn an_unknown_action_is_32601() {
        let s = real();
        for id in [
            "com.example.other.gauge".to_string(),
            uuid("game"),
            uuid("nonsense"),
            String::new(),
        ] {
            let e = configuration_context(&s, &id).expect_err("unknown");
            assert_eq!(e.code(), -32601, "{id}");
        }
    }

    #[test]
    fn every_manifest_action_answers_configure() {
        let s = real();
        assert_eq!(s.failures().count(), 0);
        for a in ACTION_SETTINGS {
            let v = configuration_context(&s, a.action).expect(a.action);
            assert_eq!(v["status"], "configure");
            let schema = &v["settingsSchema"];
            assert_eq!(
                schema["$schema"],
                "https://json-schema.org/draft/2020-12/schema"
            );
            assert_eq!(schema["type"], "object");
        }
    }

    #[test]
    fn a_missing_schema_file_is_32603_and_is_reported_once() {
        let dir = std::env::temp_dir().join(format!("stardeck-assistant-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(dir.join("assistant")).expect("scratch dir");
        std::fs::copy(
            bundle().join("assistant/gauge.json"),
            dir.join("assistant/gauge.json"),
        )
        .expect("copy gauge");
        let s = Schemas::load(&dir, &["gauge", "trigger"]);
        let e = configuration_context(&s, &uuid("trigger")).expect_err("missing");
        assert_eq!(e.code(), -32603);
        assert!(configuration_context(&s, &uuid("gauge")).is_ok());
        let failed: Vec<&str> = s.failures().map(|(id, _)| id).collect();
        assert_eq!(failed, ["trigger"]);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn only_the_page_tab_offers_list_pages() {
        let s = real();
        for a in ACTION_SETTINGS {
            let v = configuration_context(&s, a.action).expect(a.action);
            let n = v["methods"].as_array().expect("methods").len();
            assert_eq!(n, usize::from(a.action == PAGE_NAV), "{}", a.action);
        }
        let v = configuration_context(&s, PAGE_NAV).expect("page-nav");
        let m = &v["methods"][0];
        assert_eq!(m["name"], LIST_PAGES);
        assert_eq!(m["inputSchema"]["required"], json!(["deck"]));
        let ids = m["inputSchema"]["properties"]["deck"]["enum"]
            .as_array()
            .expect("enum");
        assert_eq!(ids.len(), DECK_PROFILES.len());
    }

    #[test]
    fn list_pages_lists_the_plus_xl_in_bundle_order() {
        let t = titles("plus-xl");
        assert_eq!(t[0], "PILOT (Flight)");
        let at = DECK_PROFILES
            .iter()
            .find(|p| p.id == "plus-xl")
            .expect("plus-xl")
            .pages
            .iter()
            .position(|p| *p == "On Foot")
            .expect("On Foot");
        assert_eq!(t[at], "SELF (On Foot)");
    }

    #[test]
    fn list_pages_lists_the_virtual_deck_like_the_galleon() {
        assert_eq!(titles("virtual"), titles("galleon"));
    }

    #[test]
    fn list_pages_refuses_an_unknown_deck_with_32602() {
        let e = invoke(LIST_PAGES, &json!({ "deck": "nope" })).expect_err("unknown");
        assert_eq!(e.code(), -32602);
        assert!(!e.to_string().contains("nope"));
        assert!(e.to_string().contains("plus-xl"));
        let e = invoke(LIST_PAGES, &json!({ "deck": 3 })).expect_err("not a string");
        assert_eq!(e.code(), -32602);
    }

    #[test]
    fn list_pages_refuses_a_missing_deck_with_32602() {
        for args in [json!({}), Value::Null] {
            assert_eq!(
                invoke(LIST_PAGES, &args).expect_err("missing").code(),
                -32602
            );
        }
    }

    #[test]
    fn an_unknown_method_is_32601() {
        let e = invoke("nope", &json!({})).expect_err("unknown");
        assert_eq!(e.code(), -32601);
    }
}
