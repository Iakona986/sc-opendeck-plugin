//! A browser-drawn Stream Deck that hosts the real plugin binary, for work with no deck attached.

mod profile;

use std::collections::{BTreeMap, HashMap, VecDeque};
use std::path::{Component, Path, PathBuf};
use std::sync::Arc;
use std::time::{Duration, SystemTime};

use axum::extract::ws::{Message as BrowserMessage, WebSocket, WebSocketUpgrade};
use axum::extract::{Path as UrlPath, Request, State};
use axum::http::{header, HeaderMap, StatusCode};
use axum::middleware::{self, Next};
use axum::response::{Html, IntoResponse, Response};
use axum::routing::get;
use axum::Router;
use futures_util::{SinkExt, StreamExt};
use serde_json::{json, Map, Value};
use tokio::sync::{broadcast, mpsc, oneshot};
use tokio_tungstenite::tungstenite::Message as PluginMessage;

use profile::{deck_of, dial_grid, Action, Profile};

const PLUGIN_DIR_ENV: &str = "SC_STREAMDECK_PLUGIN_DIR";
const BUNDLE_NAME: &str = "com.cloudimperiumgames.stardeck.sdPlugin";
const UI: &str = include_str!("ui.html");
const LOG_LINES: usize = 300;

struct Args {
    bundle: PathBuf,
    plugin: PathBuf,
    host: String,
    port: u16,
    profile: Option<String>,
    log_level: String,
    edits: Option<PathBuf>,
}

fn usage() -> ! {
    eprintln!(
        "usage: deckview [--plugin <exe>] [--bundle <dir>] [--host 127.0.0.1] [--port 8642] \
         [--profile <name>] [--log debug|info|warn] [--edits <path>]"
    );
    std::process::exit(2)
}

fn args() -> Args {
    let mut plugin = None;
    let mut bundle = None;
    let mut host = "127.0.0.1".to_owned();
    let mut port = 8642;
    let mut profile = None;
    let mut log_level = "info".to_owned();
    let mut edits = None;
    let mut args = std::env::args().skip(1);
    while let Some(flag) = args.next() {
        let mut value = || args.next().unwrap_or_else(|| usage());
        match flag.as_str() {
            "--plugin" => plugin = Some(PathBuf::from(value())),
            "--bundle" => bundle = Some(PathBuf::from(value())),
            "--host" => host = value(),
            "--port" => port = value().parse().unwrap_or_else(|_| usage()),
            "--profile" => profile = Some(value()),
            "--log" => log_level = value(),
            "--edits" => edits = Some(PathBuf::from(value())),
            _ => usage(),
        }
    }
    let bundle = bundle
        .or_else(find_bundle)
        .unwrap_or_else(|| {
            eprintln!("deckview: no {BUNDLE_NAME} here or above; pass --bundle");
            std::process::exit(2)
        });
    let plugin = plugin.unwrap_or_else(|| {
        let repo = bundle.parent().unwrap_or(Path::new("."));
        if cfg!(windows) {
            bundle.join("sc-streamdeck.exe")
        } else {
            repo.join("target/debug/sc-streamdeck")
        }
    });
    Args {
        bundle,
        plugin,
        host,
        port,
        profile,
        log_level,
        edits,
    }
}

fn find_bundle() -> Option<PathBuf> {
    let mut dir = std::env::current_dir().ok()?;
    loop {
        let candidate = dir.join(BUNDLE_NAME);
        if candidate.join("manifest.json").is_file() {
            return Some(candidate);
        }
        if !dir.pop() {
            return None;
        }
    }
}

struct Slot {
    context: String,
    action: Action,
    state: u32,
    images: HashMap<u32, String>,
    titles: HashMap<u32, String>,
    feedback: Map<String, Value>,
    layout: Option<String>,
}

impl Slot {
    fn key(&self, grid: u32) -> String {
        slot_key(&self.action.controller, self.action.column, self.action.row, grid)
    }
}

/// A dial's slot key is its index: its column on a single row of dials, `row * grid + column` on a grid.
fn slot_key(controller: &str, column: u32, row: u32, grid: u32) -> String {
    if controller == "Encoder" {
        format!("e:{}", row * grid + column)
    } else {
        format!("k:{column},{row}")
    }
}

#[derive(Clone)]
struct View {
    profile: usize,
    page: String,
    parents: Vec<String>,
}

enum Event {
    FromPlugin(String),
    PluginUp(mpsc::UnboundedSender<String>),
    PluginDown(String),
    FromBrowser(Value),
    BrowserJoined(oneshot::Sender<String>),
    PluginChanged,
    InspectorUp(String, mpsc::UnboundedSender<String>),
    FromInspector(String, Value),
    InspectorDown(String),
}

struct App {
    bundle: PathBuf,
    plugin_path: PathBuf,
    log_level: String,
    manifest: Value,
    profiles: Vec<Profile>,
    view: View,
    slots: BTreeMap<String, Slot>,
    globals: Value,
    plugin: Option<mpsc::UnboundedSender<String>>,
    plugin_status: String,
    stop_plugin: Option<oneshot::Sender<()>>,
    browsers: broadcast::Sender<String>,
    events: mpsc::UnboundedSender<Event>,
    log: VecDeque<String>,
    next_context: u64,
    device: Option<(String, String)>,
    inspectors: HashMap<String, mpsc::UnboundedSender<String>>,
    edits_path: PathBuf,
    edits: Value,
}

impl App {
    fn dial_grid(&self) -> u32 {
        dial_grid(&self.profiles[self.view.profile].model)
    }

    fn device_of(&self) -> (String, String, u32, u32, u32, u32) {
        let model = &self.profiles[self.view.profile].model;
        let (columns, rows, dials, device_type) =
            deck_of(model).unwrap_or_else(|| self.measured(model));
        let id = format!(
            "{:032x}",
            model
                .bytes()
                .fold(0xcbf2_9ce4_8422_2325u128, |h, b| (h ^ u128::from(b))
                    .wrapping_mul(0x0100_0000_01b3))
        );
        (id, model.clone(), columns, rows, dials, device_type)
    }

    fn measured(&self, _model: &str) -> (u32, u32, u32, u32) {
        let profile = &self.profiles[self.view.profile];
        let mut size = (1, 1, 0);
        for page in profile.page_map.values() {
            for action in &page.actions {
                if action.controller == "Encoder" {
                    let grid = dial_grid(&profile.model);
                    size.2 = size.2.max(action.row * grid + action.column + 1);
                } else {
                    size.0 = size.0.max(action.column + 1);
                    size.1 = size.1.max(action.row + 1);
                }
            }
        }
        (size.0, size.1, size.2, 0)
    }

    fn manifest_action(&self, uuid: &str) -> Option<&Value> {
        self.manifest["Actions"]
            .as_array()?
            .iter()
            .find(|action| action["UUID"].as_str() == Some(uuid))
    }

    fn is_plugin_action(&self, uuid: &str) -> bool {
        self.manifest_action(uuid).is_some()
    }

    fn send_plugin(&self, message: &Value) {
        if let Some(plugin) = &self.plugin {
            let _ = plugin.send(message.to_string());
        }
    }

    fn broadcast(&self, message: &Value) {
        let _ = self.browsers.send(message.to_string());
    }

    fn push_log(&mut self, line: String) {
        if self.log.len() >= LOG_LINES {
            self.log.pop_front();
        }
        self.broadcast(&json!({ "t": "log", "line": line }));
        self.log.push_back(line);
    }

    fn page_actions(&self) -> Vec<Action> {
        let profile = &self.profiles[self.view.profile];
        profile
            .page_map
            .get(&self.view.page)
            .map(|page| page.actions.clone())
            .unwrap_or_default()
    }

    fn appear(&mut self) {
        self.slots.clear();
        let grid = self.dial_grid();
        for action in self.page_actions() {
            self.next_context += 1;
            let slot = Slot {
                context: format!("{:032X}", self.next_context),
                state: 0,
                images: HashMap::new(),
                titles: HashMap::new(),
                feedback: Map::new(),
                layout: None,
                action,
            };
            self.slots.insert(slot.key(grid), slot);
        }
        let keys: Vec<String> = self.slots.keys().cloned().collect();
        for key in keys {
            self.will_appear(&key);
        }
    }

    fn will_appear(&self, key: &str) {
        let Some(slot) = self.slots.get(key) else {
            return;
        };
        if self.is_plugin_action(&slot.action.uuid) {
            self.send_plugin(&self.action_event("willAppear", slot, json!({})));
        }
    }

    fn disappear(&mut self) {
        let slots = std::mem::take(&mut self.slots);
        for slot in slots.values() {
            if self.is_plugin_action(&slot.action.uuid) {
                self.send_plugin(&self.action_event("willDisappear", slot, json!({})));
            }
        }
    }

    fn action_event(&self, event: &str, slot: &Slot, extra: Value) -> Value {
        let (device, ..) = self.device_of();
        let mut payload = json!({
            "settings": slot.action.settings,
            "coordinates": { "column": slot.action.column, "row": slot.action.row },
            "controller": slot.action.controller,
            "state": slot.state,
            "isInMultiAction": false,
        });
        if let (Some(payload), Some(extra)) = (payload.as_object_mut(), extra.as_object()) {
            for (key, value) in extra {
                payload.insert(key.clone(), value.clone());
            }
        }
        json!({
            "event": event,
            "action": slot.action.uuid,
            "context": slot.context,
            "device": device,
            "payload": payload,
        })
    }

    fn show(&mut self, view: View) {
        let old_device = self.device.clone();
        self.disappear();
        self.view = view;
        let (id, model, columns, rows, ..) = self.device_of();
        if old_device.as_ref().map(|(id, _)| id) != Some(&id) {
            if let Some((old, _)) = &old_device {
                self.send_plugin(&json!({ "event": "deviceDidDisconnect", "device": old }));
            }
            self.send_plugin(&self.device_did_connect(&id, &model, columns, rows));
            self.device = Some((id, model));
        }
        self.appear();
        self.broadcast(&self.snapshot());
    }

    fn device_did_connect(&self, id: &str, model: &str, columns: u32, rows: u32) -> Value {
        let (.., device_type) = self.device_of();
        json!({
            "event": "deviceDidConnect",
            "device": id,
            "deviceInfo": {
                "name": format!("deckview {model}"),
                "size": { "columns": columns, "rows": rows },
                "type": device_type,
            }
        })
    }

    fn registration_info(&self) -> Value {
        let (id, model, columns, rows, _, device_type) = self.device_of();
        json!({
            "application": { "platform": "windows", "version": "6.9.0", "language": "en" },
            "plugin": {
                "uuid": self.manifest["UUID"].as_str().unwrap_or("com.cloudimperiumgames.stardeck"),
                "version": self.manifest["Version"],
            },
            "devicePixelRatio": 2,
            "colors": {},
            "devices": [{
                "id": id,
                "name": format!("deckview {model}"),
                "size": { "columns": columns, "rows": rows },
                "type": device_type,
            }],
        })
    }

    fn snapshot(&self) -> Value {
        let (_, model, columns, rows, dials, device_type) = self.device_of();
        let profile = &self.profiles[self.view.profile];
        let actions: Vec<Value> = self.manifest["Actions"]
            .as_array()
            .into_iter()
            .flatten()
            .map(|action| {
                json!({
                    "uuid": action["UUID"],
                    "name": action["Name"],
                    "controllers": action.get("Controllers").cloned().unwrap_or(json!(["Keypad"])),
                })
            })
            .collect();
        json!({
            "t": "snapshot",
            "profiles": self.profiles.iter().map(|p| json!({
                "name": p.name,
                "model": p.model,
                "pages": p.pages.iter().map(|id| json!({
                    "id": id,
                    "name": p.page_map.get(id).map(|page| page.name.as_str()).unwrap_or(""),
                })).collect::<Vec<_>>(),
            })).collect::<Vec<_>>(),
            "view": {
                "profile": self.view.profile,
                "page": self.view.page,
                "folder": self.view.parents.len(),
                "pageName": profile.page_map.get(&self.view.page).map(|p| p.name.clone()),
            },
            "deck": {
                "model": model, "columns": columns, "rows": rows, "dials": dials, "type": device_type,
                "dialGrid": dial_grid(&model),
            },
            "actions": actions,
            "slots": self.slots.values().map(|slot| self.slot_json(slot)).collect::<Vec<_>>(),
            "globals": self.globals,
            "plugin": self.plugin_status,
            "pluginPath": self.plugin_path.display().to_string(),
            "info": self.registration_info(),
            "log": self.log,
        })
    }

    fn slot_json(&self, slot: &Slot) -> Value {
        let manifest = self.manifest_action(&slot.action.uuid);
        let profile = &self.profiles[self.view.profile];
        let page_dir = profile
            .page_map
            .get(&self.view.page)
            .map(|page| page.dir.as_str())
            .unwrap_or("");
        let state = slot.state;
        let profile_state = slot.action.states.get(state as usize);
        let manifest_state = manifest.and_then(|m| m["States"].get(state as usize));

        let image = slot
            .images
            .get(&state)
            .map(|image| asset_url(image))
            .or_else(|| {
                profile_state
                    .and_then(|s| s["Image"].as_str())
                    .filter(|path| !path.is_empty())
                    .map(|path| format!("/profile/{}/{page_dir}/{path}", self.view.profile))
            })
            .or_else(|| {
                manifest_state
                    .and_then(|s| s["Image"].as_str())
                    .map(asset_url)
            });
        let show_title = profile_state
            .and_then(|s| s["ShowTitle"].as_bool())
            .or_else(|| manifest_state.and_then(|s| s["ShowTitle"].as_bool()))
            .unwrap_or(true);
        let title = slot.titles.get(&state).cloned().or_else(|| {
            profile_state
                .and_then(|s| s["Title"].as_str())
                .map(str::to_owned)
        });
        let encoder = manifest.map(|m| &m["Encoder"]);
        let layout = slot
            .layout
            .clone()
            .or_else(|| {
                encoder
                    .and_then(|e| e["layout"].as_str())
                    .map(str::to_owned)
            })
            .unwrap_or_else(|| "$X1".to_owned());
        json!({
            "key": slot.key(self.dial_grid()),
            "context": slot.context,
            "uuid": slot.action.uuid,
            "name": manifest.and_then(|m| m["Name"].as_str()).unwrap_or(&slot.action.name),
            "plugin": manifest.is_some(),
            "controller": slot.action.controller,
            "column": slot.action.column,
            "row": slot.action.row,
            "settings": slot.action.settings,
            "state": state,
            "image": image,
            "title": if show_title { title } else { None },
            "feedback": slot.feedback,
            "layout": if layout.starts_with('$') { layout } else { asset_url(&layout) },
            "icon": encoder.and_then(|e| e["Icon"].as_str()).map(asset_url),
        })
    }

    fn send_inspector(&self, context: &str, message: &Value) {
        if let Some(inspector) = self.inspectors.get(context) {
            let _ = inspector.send(message.to_string());
        }
    }

    fn settings_to_inspector(&self, key: &str) {
        if let Some(slot) = self.slots.get(key) {
            self.send_inspector(&slot.context, &self.action_event("didReceiveSettings", slot, json!({})));
        }
    }

    fn globals_to_inspectors(&self) {
        let message = json!({ "event": "didReceiveGlobalSettings", "payload": { "settings": self.globals } });
        for inspector in self.inspectors.values() {
            let _ = inspector.send(message.to_string());
        }
    }

    fn on_inspector_up(&mut self, context: String, sender: mpsc::UnboundedSender<String>) {
        self.inspectors.insert(context.clone(), sender);
        if let Some(key) = self.by_context(&context) {
            let slot = &self.slots[&key];
            let (device, ..) = self.device_of();
            self.send_plugin(&json!({
                "event": "propertyInspectorDidAppear",
                "action": slot.action.uuid, "context": context, "device": device,
            }));
        }
    }

    fn on_inspector_down(&mut self, context: &str) {
        self.inspectors.remove(context);
        if let Some(key) = self.by_context(context) {
            let slot = &self.slots[&key];
            let (device, ..) = self.device_of();
            self.send_plugin(&json!({
                "event": "propertyInspectorDidDisappear",
                "action": slot.action.uuid, "context": context, "device": device,
            }));
        }
    }

    fn on_inspector(&mut self, context: &str, message: &Value) {
        let key = self.by_context(context);
        let payload = &message["payload"];
        match message["event"].as_str().unwrap_or_default() {
            "setSettings" => {
                let Some(key) = key else { return };
                if let Some(slot) = self.slots.get_mut(&key) {
                    slot.action.settings = payload.clone();
                }
                self.store_settings(&key);
                if let Some(slot) = self.slots.get(&key) {
                    self.send_plugin(&self.action_event("didReceiveSettings", slot, json!({})));
                }
                self.slot_changed(&key);
            }
            "getSettings" => {
                if let Some(key) = key {
                    self.settings_to_inspector(&key);
                }
            }
            "getGlobalSettings" => self.send_inspector(
                context,
                &json!({ "event": "didReceiveGlobalSettings", "payload": { "settings": self.globals } }),
            ),
            "setGlobalSettings" => {
                self.globals = payload.clone();
                self.send_plugin(&json!({
                    "event": "didReceiveGlobalSettings", "payload": { "settings": self.globals },
                }));
                self.broadcast(&json!({ "t": "globals", "globals": self.globals }));
            }
            "sendToPlugin" => {
                let action = key
                    .and_then(|key| self.slots.get(&key))
                    .map(|slot| slot.action.uuid.clone())
                    .unwrap_or_default();
                self.send_plugin(&json!({
                    "event": "sendToPlugin", "action": action, "context": context, "payload": payload,
                }));
            }
            "logMessage" => {
                let line = payload["message"].as_str().unwrap_or_default().to_owned();
                self.push_log(format!("[inspector] {line}"));
            }
            "openUrl" => {
                let url = payload["url"].as_str().unwrap_or_default().to_owned();
                self.push_log(format!("[deckview] the inspector asked to open {url}"));
            }
            _ => {}
        }
    }

    fn slot_changed(&self, key: &str) {
        if let Some(slot) = self.slots.get(key) {
            self.broadcast(&json!({ "t": "slot", "slot": self.slot_json(slot) }));
        }
    }

    fn by_context(&self, context: &str) -> Option<String> {
        self.slots
            .iter()
            .find(|(_, slot)| slot.context == context)
            .map(|(key, _)| key.clone())
    }

    fn store_settings(&mut self, key: &str) {
        let Some(slot) = self.slots.get(key) else {
            return;
        };
        let (controller, column, row) =
            (slot.action.controller.clone(), slot.action.column, slot.action.row);
        let settings = slot.action.settings.clone();
        let uuid = slot.action.uuid.clone();
        let page = self.view.page.clone();
        self.record(key, json!({ "uuid": uuid, "settings": settings }));
        if let Some(page) = self.profiles[self.view.profile].page_map.get_mut(&page) {
            if let Some(action) = page.actions.iter_mut().find(|a| {
                a.controller == controller && a.column == column && a.row == row
            }) {
                action.settings = settings;
                action.uuid = uuid;
            }
        }
    }

    fn on_plugin(&mut self, text: &str) {
        let Ok(message) = serde_json::from_str::<Value>(text) else {
            self.push_log(format!("[deckview] unreadable message from the plugin: {text}"));
            return;
        };
        let event = message["event"].as_str().unwrap_or_default();
        let context = message["context"].as_str().unwrap_or_default();
        let payload = &message["payload"];
        let key = self.by_context(context);
        match event {
            "registerPlugin" => {
                self.plugin_status = "running".to_owned();
                self.broadcast(&json!({ "t": "plugin", "status": self.plugin_status }));
                let (id, model, columns, rows, ..) = self.device_of();
                self.send_plugin(&self.device_did_connect(&id, &model, columns, rows));
                self.device = Some((id, model));
                let keys: Vec<String> = self.slots.keys().cloned().collect();
                for key in keys {
                    self.will_appear(&key);
                }
            }
            "setImage" | "setTitle" => {
                let Some(key) = key else { return };
                let Some(slot) = self.slots.get_mut(&key) else { return };
                let state = payload["state"]
                    .as_u64()
                    .map_or(slot.state, |s| s as u32);
                let field = if event == "setImage" { "image" } else { "title" };
                let map = if event == "setImage" {
                    &mut slot.images
                } else {
                    &mut slot.titles
                };
                match payload[field].as_str().filter(|v| !v.is_empty() || field == "title") {
                    Some(value) => {
                        map.insert(state, value.to_owned());
                    }
                    None => {
                        map.remove(&state);
                    }
                }
                self.slot_changed(&key);
            }
            "setState" => {
                let Some(key) = key else { return };
                if let Some(slot) = self.slots.get_mut(&key) {
                    slot.state = payload["state"].as_u64().unwrap_or(0) as u32;
                }
                self.slot_changed(&key);
            }
            "setFeedback" => {
                let Some(key) = key else { return };
                if let (Some(slot), Some(values)) = (self.slots.get_mut(&key), payload.as_object())
                {
                    for (item, value) in values {
                        slot.feedback.insert(item.clone(), value.clone());
                    }
                }
                self.slot_changed(&key);
            }
            "setFeedbackLayout" => {
                let Some(key) = key else { return };
                if let Some(slot) = self.slots.get_mut(&key) {
                    slot.layout = payload["layout"].as_str().map(str::to_owned);
                    slot.feedback.clear();
                }
                self.slot_changed(&key);
            }
            "showOk" | "showAlert" => {
                if let Some(key) = key {
                    self.broadcast(&json!({
                        "t": "flash", "key": key, "kind": if event == "showOk" { "ok" } else { "alert" },
                    }));
                }
            }
            "setSettings" => {
                let Some(key) = key else { return };
                if let Some(slot) = self.slots.get_mut(&key) {
                    slot.action.settings = payload.clone();
                }
                self.store_settings(&key);
                self.settings_to_inspector(&key);
                self.slot_changed(&key);
            }
            "sendToPropertyInspector" => {
                let action = message["action"].clone();
                self.send_inspector(context, &json!({
                    "event": "sendToPropertyInspector", "action": action, "context": context, "payload": payload,
                }));
            }
            "getSettings" => {
                if let Some(slot) = key.and_then(|key| self.slots.get(&key)) {
                    self.send_plugin(&self.action_event("didReceiveSettings", slot, json!({})));
                }
            }
            "setGlobalSettings" => {
                self.globals = payload.clone();
                self.globals_to_inspectors();
                self.broadcast(&json!({ "t": "globals", "globals": self.globals }));
            }
            "getGlobalSettings" => {
                self.send_plugin(&json!({
                    "event": "didReceiveGlobalSettings",
                    "payload": { "settings": self.globals },
                }));
            }
            "logMessage" => {
                let line = payload["message"].as_str().unwrap_or_default().to_owned();
                self.push_log(line);
            }
            "switchToProfile" => {
                let wanted = payload["profile"].as_str().unwrap_or_default();
                let wanted = wanted.trim_start_matches("profiles/");
                let page = payload["page"].as_u64().unwrap_or(0) as usize;
                self.push_log(format!(
                    "[deckview] the plugin switched to `{wanted}`, page {page}"
                ));
                if let Some(index) = self.profiles.iter().position(|p| p.name == wanted) {
                    let id = self.profiles[index]
                        .pages
                        .get(page)
                        .or_else(|| self.profiles[index].pages.first())
                        .cloned();
                    if let Some(id) = id {
                        self.show(View {
                            profile: index,
                            page: id,
                            parents: Vec::new(),
                        });
                    }
                }
            }
            "openUrl" => {
                let url = payload["url"].as_str().unwrap_or_default().to_owned();
                self.push_log(format!("[deckview] the plugin asked to open {url}"));
            }
            _ => {}
        }
    }

    fn on_browser(&mut self, message: &Value) {
        let kind = message["t"].as_str().unwrap_or_default();
        let key = message["key"].as_str().unwrap_or_default().to_owned();
        match kind {
            "key" => {
                let down = message["down"].as_bool().unwrap_or(false);
                let Some(slot) = self.slots.get(&key) else { return };
                if !self.is_plugin_action(&slot.action.uuid) {
                    if down {
                        self.navigate(&key);
                    }
                    return;
                }
                let event = if down { "keyDown" } else { "keyUp" };
                self.send_plugin(&self.action_event(event, slot, json!({})));
            }
            "rotate" => {
                let ticks = message["ticks"].as_i64().unwrap_or(0);
                if let Some(slot) = self.slots.get(&key) {
                    let pressed = message["pressed"].as_bool().unwrap_or(false);
                    self.send_plugin(&self.action_event(
                        "dialRotate",
                        slot,
                        json!({ "ticks": ticks, "pressed": pressed }),
                    ));
                }
            }
            "dial" => {
                let down = message["down"].as_bool().unwrap_or(false);
                if let Some(slot) = self.slots.get(&key) {
                    let event = if down { "dialDown" } else { "dialUp" };
                    self.send_plugin(&self.action_event(event, slot, json!({})));
                }
            }
            "tap" => {
                if let Some(slot) = self.slots.get(&key) {
                    let hold = message["hold"].as_bool().unwrap_or(false);
                    let position = json!([message["x"].as_u64().unwrap_or(100), message["y"].as_u64().unwrap_or(50)]);
                    self.send_plugin(&self.action_event(
                        "touchTap",
                        slot,
                        json!({ "tapPos": position, "hold": hold }),
                    ));
                }
            }
            "settings" => {
                let settings = message["settings"].clone();
                if !settings.is_object() {
                    return;
                }
                if let Some(slot) = self.slots.get_mut(&key) {
                    slot.action.settings = settings;
                }
                self.store_settings(&key);
                if let Some(slot) = self.slots.get(&key) {
                    if self.is_plugin_action(&slot.action.uuid) {
                        self.send_plugin(&self.action_event("didReceiveSettings", slot, json!({})));
                    }
                }
                self.settings_to_inspector(&key);
                self.slot_changed(&key);
            }
            "assign" => self.assign(&key, message["uuid"].as_str().unwrap_or_default()),
            "view" => {
                let profile = message["profile"].as_u64().unwrap_or(0) as usize;
                if profile >= self.profiles.len() {
                    return;
                }
                let page = message["page"]
                    .as_str()
                    .map(str::to_owned)
                    .filter(|page| self.profiles[profile].page_map.contains_key(page))
                    .or_else(|| self.profiles[profile].pages.first().cloned())
                    .unwrap_or_default();
                self.show(View {
                    profile,
                    page,
                    parents: Vec::new(),
                });
            }
            "globals" => {
                if let Some(changes) = message["globals"].as_object() {
                    if !self.globals.is_object() {
                        self.globals = json!({});
                    }
                    for (name, value) in changes {
                        self.globals[name] = value.clone();
                    }
                }
                self.send_plugin(&json!({
                    "event": "didReceiveGlobalSettings",
                    "payload": { "settings": self.globals },
                }));
                self.globals_to_inspectors();
                self.broadcast(&json!({ "t": "globals", "globals": self.globals }));
            }
            "restart" => self.restart_plugin(),
            "reset" => self.reset_edits(),
            _ => {}
        }
    }

    fn assign(&mut self, key: &str, uuid: &str) {
        let Some((controller, column, row)) = parse_slot_key(key, self.dial_grid()) else { return };
        if let Some(old) = self.slots.remove(key) {
            if self.is_plugin_action(&old.action.uuid) {
                self.send_plugin(&self.action_event("willDisappear", &old, json!({})));
            }
        }
        let action = (!uuid.is_empty()).then(|| Action {
            controller: controller.to_owned(),
            column,
            row,
            uuid: uuid.to_owned(),
            name: String::new(),
            settings: json!({}),
            states: Vec::new(),
        });
        let page_id = self.view.page.clone();
        if let Some(page) = self.profiles[self.view.profile].page_map.get_mut(&page_id) {
            page.actions
                .retain(|a| !(a.controller == controller && a.column == column && a.row == row));
            page.actions.extend(action.clone());
        }
        let edit = match &action {
            Some(_) => json!({ "uuid": uuid, "settings": {} }),
            None => Value::Null,
        };
        if let Some(action) = action {
            self.next_context += 1;
            let slot = Slot {
                context: format!("{:032X}", self.next_context),
                action,
                state: 0,
                images: HashMap::new(),
                titles: HashMap::new(),
                feedback: Map::new(),
                layout: None,
            };
            self.slots.insert(key.to_owned(), slot);
            self.will_appear(key);
        }
        self.record(key, edit);
        self.broadcast(&self.snapshot());
    }

    fn record(&mut self, key: &str, edit: Value) {
        let profile = self.profiles[self.view.profile].name.clone();
        let page = self.view.page.clone();
        if !self.edits.is_object() {
            self.edits = json!({});
        }
        let pages = self.edits.as_object_mut().expect("an object").entry(profile).or_insert(json!({}));
        let slots = pages.as_object_mut().map(|p| p.entry(page).or_insert(json!({})));
        if let Some(Value::Object(slots)) = slots {
            slots.insert(key.to_owned(), edit);
        }
        if let Some(dir) = self.edits_path.parent() {
            let _ = std::fs::create_dir_all(dir);
        }
        let text = serde_json::to_string_pretty(&self.edits).unwrap_or_default();
        if let Err(error) = std::fs::write(&self.edits_path, text) {
            self.push_log(format!("[deckview] cannot save edits to {}: {error}", self.edits_path.display()));
        }
    }

    fn apply_edits(&mut self) {
        let Some(by_profile) = self.edits.as_object() else { return };
        for profile in &mut self.profiles {
            let Some(by_page) = by_profile.get(&profile.name).and_then(Value::as_object) else {
                continue;
            };
            for (page_id, slots) in by_page {
                let Some(page) = profile.page_map.get_mut(page_id) else { continue };
                for (key, edit) in slots.as_object().into_iter().flatten() {
                    let Some((controller, column, row)) = parse_slot_key(key, dial_grid(&profile.model)) else {
                        continue;
                    };
                    page.actions.retain(|a| {
                        !(a.controller == controller && a.column == column && a.row == row)
                    });
                    if let Some(uuid) = edit["uuid"].as_str() {
                        page.actions.push(Action {
                            controller: controller.to_owned(),
                            column,
                            row,
                            uuid: uuid.to_owned(),
                            name: String::new(),
                            settings: edit["settings"].clone(),
                            states: Vec::new(),
                        });
                    }
                }
            }
        }
    }

    fn reset_edits(&mut self) {
        self.edits = json!({});
        let _ = std::fs::remove_file(&self.edits_path);
        self.profiles = profile::load_all(&self.bundle);
        let view = self.view.clone();
        self.show(view);
        self.push_log("[deckview] edits cleared; profiles are as the bundle ships them".to_owned());
    }

    fn navigate(&mut self, key: &str) {
        let Some(slot) = self.slots.get(key) else { return };
        let uuid = slot.action.uuid.clone();
        let settings = slot.action.settings.clone();
        let profile = &self.profiles[self.view.profile];
        let mut view = self.view.clone();
        let index = profile.pages.iter().position(|p| *p == view.page);
        match uuid.as_str() {
            "com.elgato.streamdeck.page.next" | "com.elgato.streamdeck.page.previous" => {
                let Some(index) = index else { return };
                let count = profile.pages.len();
                let next = if uuid.ends_with("next") {
                    (index + 1) % count
                } else {
                    (index + count - 1) % count
                };
                view.page = profile.pages[next].clone();
            }
            "com.elgato.streamdeck.profile.openchild" => {
                let Some(child) = settings["ProfileUUID"].as_str().map(str::to_lowercase) else {
                    return;
                };
                if !profile.page_map.contains_key(&child) {
                    return;
                }
                view.parents.push(view.page.clone());
                view.page = child;
            }
            "com.elgato.streamdeck.profile.backtoparent" => {
                let Some(parent) = view.parents.pop() else { return };
                view.page = parent;
            }
            _ => return,
        }
        self.show(view);
    }

    fn start_plugin(&mut self) {
        let (stop, stopped) = oneshot::channel();
        self.stop_plugin = Some(stop);
        self.plugin_status = "starting".to_owned();
        self.broadcast(&json!({ "t": "plugin", "status": self.plugin_status }));
        tokio::spawn(run_plugin(
            self.plugin_path.clone(),
            self.bundle.clone(),
            self.log_level.clone(),
            self.registration_info(),
            self.events.clone(),
            stopped,
        ));
    }

    fn restart_plugin(&mut self) {
        if let Some(stop) = self.stop_plugin.take() {
            let _ = stop.send(());
        }
        self.plugin = None;
        self.device = None;
        for slot in self.slots.values_mut() {
            slot.images.clear();
            slot.titles.clear();
            slot.feedback.clear();
            slot.layout = None;
            slot.state = 0;
        }
        self.start_plugin();
        self.broadcast(&self.snapshot());
    }
}

fn parse_slot_key(key: &str, grid: u32) -> Option<(&'static str, u32, u32)> {
    match key.split_once(':')? {
        ("e", index) => {
            let index: u32 = index.parse().ok()?;
            Some(if grid > 0 { ("Encoder", index % grid, index / grid) } else { ("Encoder", index, 0) })
        }
        ("k", position) => {
            let (column, row) = position.split_once(',')?;
            Some(("Keypad", column.parse().ok()?, row.parse().ok()?))
        }
        _ => None,
    }
}

fn asset_url(image: &str) -> String {
    if image.starts_with("data:") {
        image.to_owned()
    } else {
        format!("/bundle/{}", image.trim_start_matches('/'))
    }
}

async fn run_plugin(
    exe: PathBuf,
    bundle: PathBuf,
    log_level: String,
    info: Value,
    events: mpsc::UnboundedSender<Event>,
    stop: oneshot::Receiver<()>,
) {
    let down = |why: String| {
        let _ = events.send(Event::PluginDown(why));
    };
    let listener = match tokio::net::TcpListener::bind("127.0.0.1:0").await {
        Ok(listener) => listener,
        Err(error) => return down(format!("cannot listen for the plugin: {error}")),
    };
    let port = listener.local_addr().map(|a| a.port()).unwrap_or(0);
    let child = tokio::process::Command::new(&exe)
        .args(["-port", &port.to_string()])
        .args(["-pluginUUID", "DECKVIEWPLUGINUUID"])
        .args(["-registerEvent", "registerPlugin"])
        .args(["-info", &info.to_string()])
        .env(PLUGIN_DIR_ENV, &bundle)
        .env("SC_STREAMDECK_LOG", &log_level)
        .current_dir(&bundle)
        .kill_on_drop(true)
        .spawn();
    let mut child = match child {
        Ok(child) => child,
        Err(error) => {
            return down(format!(
                "cannot start {}: {error} — build it with `cargo build -p sc-streamdeck`",
                exe.display()
            ))
        }
    };

    let accepted = tokio::time::timeout(Duration::from_secs(15), listener.accept()).await;
    let Ok(Ok((stream, _))) = accepted else {
        let _ = child.kill().await;
        return down("the plugin never connected".to_owned());
    };
    let Ok(socket) = tokio_tungstenite::accept_async(stream).await else {
        let _ = child.kill().await;
        return down("the plugin's WebSocket handshake failed".to_owned());
    };
    let (mut sink, mut stream) = socket.split();
    let (outgoing, mut queue) = mpsc::unbounded_channel::<String>();
    let _ = events.send(Event::PluginUp(outgoing));

    let writer = tokio::spawn(async move {
        while let Some(text) = queue.recv().await {
            if sink.send(PluginMessage::text(text)).await.is_err() {
                break;
            }
        }
    });

    let reason = tokio::select! {
        _ = stop => {
            let _ = child.kill().await;
            None
        }
        status = child.wait() => Some(format!("the plugin exited ({})", status.map(|s| s.to_string()).unwrap_or_default())),
        reason = async {
            while let Some(message) = stream.next().await {
                match message {
                    Ok(PluginMessage::Text(text)) => {
                        let _ = events.send(Event::FromPlugin(text.to_string()));
                    }
                    Ok(PluginMessage::Close(_)) | Err(_) => break,
                    Ok(_) => {}
                }
            }
            "the plugin closed its socket".to_owned()
        } => {
            let _ = child.kill().await;
            Some(reason)
        }
    };
    writer.abort();
    if let Some(reason) = reason {
        down(reason);
    }
}

async fn watch_binary(path: PathBuf, events: mpsc::UnboundedSender<Event>) {
    let modified = |path: &Path| std::fs::metadata(path).and_then(|m| m.modified()).ok();
    let mut last: Option<SystemTime> = modified(&path);
    loop {
        tokio::time::sleep(Duration::from_secs(1)).await;
        let now = modified(&path);
        if now.is_some() && now != last {
            // Let the linker finish writing it.
            tokio::time::sleep(Duration::from_millis(700)).await;
            last = modified(&path);
            if events.send(Event::PluginChanged).is_err() {
                return;
            }
        }
    }
}

#[derive(Clone)]
struct Shared {
    bundle: Arc<PathBuf>,
    files: Arc<Vec<HashMap<String, Vec<u8>>>>,
    events: mpsc::UnboundedSender<Event>,
    browsers: broadcast::Sender<String>,
}

async fn page(
    State(shared): State<Shared>,
    upgrade: Result<WebSocketUpgrade, axum::extract::ws::rejection::WebSocketUpgradeRejection>,
) -> Response {
    match upgrade {
        Ok(upgrade) => upgrade.on_upgrade(move |socket| inspector(socket, shared)),
        Err(_) => Html(UI).into_response(),
    }
}

async fn inspector(socket: WebSocket, shared: Shared) {
    let (mut sink, mut stream) = socket.split();
    let mut context = None;
    let (outgoing, mut queue) = mpsc::unbounded_channel::<String>();
    let writer = tokio::spawn(async move {
        while let Some(text) = queue.recv().await {
            if sink.send(BrowserMessage::Text(text.into())).await.is_err() {
                break;
            }
        }
    });
    while let Some(Ok(message)) = stream.next().await {
        let BrowserMessage::Text(text) = message else { continue };
        let Ok(value) = serde_json::from_str::<Value>(text.as_str()) else { continue };
        if value["event"] == "registerPropertyInspector" {
            let uuid = value["uuid"].as_str().unwrap_or_default().to_owned();
            let _ = shared.events.send(Event::InspectorUp(uuid.clone(), outgoing.clone()));
            context = Some(uuid);
        } else if let Some(context) = &context {
            let _ = shared.events.send(Event::FromInspector(context.clone(), value));
        }
    }
    if let Some(context) = context {
        let _ = shared.events.send(Event::InspectorDown(context));
    }
    writer.abort();
}

fn content_type(path: &str) -> &'static str {
    match path.rsplit('.').next().unwrap_or_default() {
        "png" => "image/png",
        "svg" => "image/svg+xml",
        "gif" => "image/gif",
        "jpg" | "jpeg" => "image/jpeg",
        "json" => "application/json",
        "html" => "text/html; charset=utf-8",
        "js" => "text/javascript",
        "css" => "text/css",
        _ => "application/octet-stream",
    }
}

fn file_response(path: &str, bytes: Vec<u8>) -> Response {
    (
        [
            (header::CONTENT_TYPE, content_type(path)),
            (header::CACHE_CONTROL, "no-cache"),
        ],
        bytes,
    )
        .into_response()
}

async fn bundle_file(State(shared): State<Shared>, UrlPath(path): UrlPath<String>) -> Response {
    if !is_inside_the_bundle(&path) {
        return StatusCode::BAD_REQUEST.into_response();
    }
    for suffix in ["", ".png", ".svg", ".gif", ".jpg", "@2x.png"] {
        let candidate = format!("{path}{suffix}");
        if let Ok(bytes) = tokio::fs::read(shared.bundle.join(&candidate)).await {
            return file_response(&candidate, bytes);
        }
    }
    StatusCode::NOT_FOUND.into_response()
}

async fn profile_file(
    State(shared): State<Shared>,
    UrlPath((index, path)): UrlPath<(usize, String)>,
) -> Response {
    match shared.files.get(index).and_then(|files| files.get(&path)) {
        Some(bytes) => file_response(&path, bytes.clone()),
        None => StatusCode::NOT_FOUND.into_response(),
    }
}

async fn settle(UrlPath(ms): UrlPath<u64>) -> Response {
    tokio::time::sleep(Duration::from_millis(ms.min(30_000))).await;
    file_response("settle.json", b"{}".to_vec())
}

/// Joined onto the bundle directory, so it must stay a plain relative path on every platform.
fn is_inside_the_bundle(path: &str) -> bool {
    !path.is_empty()
        && !path.contains(['\\', ':'])
        && Path::new(path)
            .components()
            .all(|component| matches!(component, Component::Normal(_)))
}

/// The `Host` values a request may carry; empty when deckview listens on every interface.
fn trusted_hosts(host: &str, port: u16) -> Vec<String> {
    match host {
        "127.0.0.1" | "localhost" | "::1" | "[::1]" => ["127.0.0.1", "localhost", "[::1]"]
            .iter()
            .map(|name| format!("{name}:{port}"))
            .collect(),
        "0.0.0.0" | "::" | "[::]" => Vec::new(),
        named => vec![format!("{named}:{port}")],
    }
}

/// A page from another site can reach a local port; only this page may drive the deck.
fn is_trusted(headers: &HeaderMap, hosts: &[String]) -> bool {
    let Some(host) = headers
        .get(header::HOST)
        .and_then(|value| value.to_str().ok())
    else {
        return false;
    };
    if !hosts.is_empty() && !hosts.iter().any(|trusted| trusted == host) {
        return false;
    }
    headers
        .get(header::ORIGIN)
        .and_then(|value| value.to_str().ok())
        .is_none_or(|origin| origin == format!("http://{host}"))
}

async fn socket(State(shared): State<Shared>, upgrade: WebSocketUpgrade) -> Response {
    upgrade.on_upgrade(move |socket| browser(socket, shared))
}

async fn browser(socket: WebSocket, shared: Shared) {
    let (mut sink, mut stream) = socket.split();
    // Subscribed before the snapshot is taken, so nothing falls between the two.
    let mut updates = shared.browsers.subscribe();
    let (reply, snapshot) = oneshot::channel();
    if shared.events.send(Event::BrowserJoined(reply)).is_err() {
        return;
    }
    let Ok(snapshot) = snapshot.await else { return };
    if sink.send(BrowserMessage::Text(snapshot.into())).await.is_err() {
        return;
    }
    let forward = tokio::spawn(async move {
        loop {
            match updates.recv().await {
                Ok(text) => {
                    if sink.send(BrowserMessage::Text(text.into())).await.is_err() {
                        break;
                    }
                }
                Err(broadcast::error::RecvError::Lagged(_)) => continue,
                Err(broadcast::error::RecvError::Closed) => break,
            }
        }
    });
    while let Some(Ok(message)) = stream.next().await {
        if let BrowserMessage::Text(text) = message {
            if let Ok(value) = serde_json::from_str(text.as_str()) {
                let _ = shared.events.send(Event::FromBrowser(value));
            }
        }
    }
    forward.abort();
}

#[tokio::main]
async fn main() {
    let args = args();
    let manifest: Value = std::fs::read_to_string(args.bundle.join("manifest.json"))
        .ok()
        .and_then(|text| serde_json::from_str(text.trim_start_matches('\u{feff}')).ok())
        .unwrap_or_else(|| {
            eprintln!(
                "deckview: {} has no readable manifest.json — run `cargo xtask generate`",
                args.bundle.display()
            );
            std::process::exit(1)
        });
    let profiles = profile::load_all(&args.bundle);
    if profiles.is_empty() {
        eprintln!("deckview: no profiles in {}/profiles — run `cargo xtask generate`", args.bundle.display());
        std::process::exit(1);
    }
    let start = args
        .profile
        .as_deref()
        .and_then(|wanted| profiles.iter().position(|p| p.name == wanted))
        .or_else(|| profiles.iter().position(|p| p.name == "StarDeck Plus"))
        .unwrap_or(0);
    let first_page = profiles[start].pages.first().cloned().unwrap_or_default();
    let files = Arc::new(profiles.iter().map(|p| p.files.clone()).collect::<Vec<_>>());

    let edits_path = args.edits.clone().unwrap_or_else(|| {
        args.bundle
            .parent()
            .unwrap_or(Path::new("."))
            .join("target/deckview/edits.json")
    });
    let (events, mut inbox) = mpsc::unbounded_channel();
    let (browsers, _) = broadcast::channel(1024);
    let mut app = App {
        bundle: args.bundle.clone(),
        plugin_path: args.plugin.clone(),
        log_level: args.log_level.clone(),
        manifest,
        profiles,
        view: View {
            profile: start,
            page: first_page,
            parents: Vec::new(),
        },
        slots: BTreeMap::new(),
        globals: json!({ "demo_mode": "data" }),
        plugin: None,
        plugin_status: "stopped".to_owned(),
        stop_plugin: None,
        browsers: browsers.clone(),
        events: events.clone(),
        log: VecDeque::new(),
        next_context: 0,
        device: None,
        edits: std::fs::read_to_string(&edits_path)
            .ok()
            .and_then(|text| serde_json::from_str(&text).ok())
            .unwrap_or_else(|| json!({})),
        edits_path,
        inspectors: HashMap::new(),
    };
    app.apply_edits();
    app.appear();
    app.start_plugin();
    tokio::spawn(watch_binary(args.plugin.clone(), events.clone()));

    let shared = Shared {
        bundle: Arc::new(args.bundle.clone()),
        files,
        events: events.clone(),
        browsers,
    };
    let router = Router::new()
        .route("/", get(page))
        .route("/ws", get(socket))
        .route("/bundle/{*path}", get(bundle_file))
        .route("/profile/{index}/{*path}", get(profile_file))
        .route("/settle/{ms}", get(settle))
        .with_state(shared)
        .layer(middleware::from_fn({
            let hosts = Arc::new(trusted_hosts(&args.host, args.port));
            move |request: Request, next: Next| {
                let hosts = Arc::clone(&hosts);
                async move {
                    if is_trusted(request.headers(), &hosts) {
                        next.run(request).await
                    } else {
                        StatusCode::FORBIDDEN.into_response()
                    }
                }
            }
        }));
    let address = format!("{}:{}", args.host, args.port);
    let listener = tokio::net::TcpListener::bind(&address)
        .await
        .unwrap_or_else(|error| {
            eprintln!("deckview: cannot listen on {address}: {error}");
            std::process::exit(1)
        });
    println!("deckview: open http://{address}/");
    println!("deckview: plugin {}", args.plugin.display());
    println!("deckview: bundle {}", args.bundle.display());
    tokio::spawn(async move {
        let _ = axum::serve(listener, router).await;
    });

    while let Some(event) = inbox.recv().await {
        match event {
            Event::FromPlugin(text) => app.on_plugin(&text),
            Event::PluginUp(sender) => {
                app.plugin = Some(sender);
                app.push_log("[deckview] plugin connected".to_owned());
            }
            Event::PluginDown(why) => {
                app.plugin = None;
                app.plugin_status = format!("stopped: {why}");
                app.broadcast(&json!({ "t": "plugin", "status": app.plugin_status }));
                app.push_log(format!("[deckview] {why}"));
            }
            Event::FromBrowser(message) => app.on_browser(&message),
            Event::BrowserJoined(reply) => {
                let _ = reply.send(app.snapshot().to_string());
            }
            Event::InspectorUp(context, sender) => app.on_inspector_up(context, sender),
            Event::FromInspector(context, message) => app.on_inspector(&context, &message),
            Event::InspectorDown(context) => app.on_inspector_down(&context),
            Event::PluginChanged => {
                app.push_log("[deckview] the plugin binary changed; restarting it".to_owned());
                app.restart_plugin();
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_bundle_path_that_leaves_the_bundle_is_refused() {
        for escape in [
            "../secrets.png",
            "imgs/../../secrets.png",
            "..\\..\\Windows\\win.ini",
            "C:\\Windows\\win.ini",
            "C:/Windows/win.ini",
            "/etc/passwd",
            "\\\\host\\share\\art.png",
            "",
        ] {
            assert!(!is_inside_the_bundle(escape), "{escape} should be refused");
        }
        for inside in [
            "imgs/plugin.png",
            "propertyinspector/pi.html",
            "profiles/a b.png",
        ] {
            assert!(is_inside_the_bundle(inside), "{inside} should be served");
        }
    }

    fn headers(host: Option<&str>, origin: Option<&str>) -> HeaderMap {
        let mut headers = HeaderMap::new();
        if let Some(host) = host {
            headers.insert(header::HOST, host.parse().expect("header value"));
        }
        if let Some(origin) = origin {
            headers.insert(header::ORIGIN, origin.parse().expect("header value"));
        }
        headers
    }

    #[test]
    fn only_this_page_on_this_machine_may_drive_the_deck() {
        let local = trusted_hosts("127.0.0.1", 8642);
        for host in ["127.0.0.1:8642", "localhost:8642", "[::1]:8642"] {
            assert!(is_trusted(&headers(Some(host), None), &local), "{host}");
            let origin = format!("http://{host}");
            assert!(
                is_trusted(&headers(Some(host), Some(&origin)), &local),
                "{host}"
            );
        }
        for (host, origin) in [
            (Some("127.0.0.1:8642"), Some("https://evil.example")),
            (Some("127.0.0.1:8642"), Some("http://localhost:8642")),
            (Some("evil.example:8642"), Some("http://evil.example:8642")),
            (Some("evil.example:8642"), None),
            (None, None),
        ] {
            assert!(
                !is_trusted(&headers(host, origin), &local),
                "{host:?} {origin:?}"
            );
        }

        let everywhere = trusted_hosts("0.0.0.0", 8642);
        assert!(is_trusted(
            &headers(Some("10.0.0.5:8642"), Some("http://10.0.0.5:8642")),
            &everywhere
        ));
        assert!(!is_trusted(
            &headers(Some("10.0.0.5:8642"), Some("http://evil.example")),
            &everywhere
        ));
    }
}
