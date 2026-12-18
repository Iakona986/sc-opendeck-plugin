#![allow(dead_code)]

use std::collections::HashMap;
use std::sync::Arc;
use std::time::Duration;

use futures_util::{SinkExt, StreamExt};
use sc_streamdeck::deck::{spawn_writer, DeckHandle, Plugin};
use sc_streamdeck::keys::KeyInstance;
use sc_streamdeck::log::Logger;
use sc_streamdeck::outbound;
use sc_telemetry_proto::v1::{
    ActorFrame, ActorVitals, Gauge, TelemetryStreamResponse, VehicleFlight,
    VehicleFlightInstruments, VehicleFrame, VehicleState,
};
use sd_protocol::PluginArgs;
use serde_json::{json, Value};
use tokio::net::{TcpListener, TcpStream};
use tokio::sync::mpsc::{channel, unbounded_channel};
use tokio::task::JoinHandle;
use tokio_tungstenite::tungstenite::Message;
use tokio_tungstenite::WebSocketStream;

pub const PLUGIN_UUID: &str = sc_streamdeck::PLUGIN_UUID;
pub const TRIGGER: &str = sc_streamdeck::keys::TRIGGER;
pub const STATUS: &str = sc_streamdeck::keys::STATUS;
pub const GAUGE: &str = sc_streamdeck::keys::GAUGE;
pub const STATE_TOGGLE: &str = sc_streamdeck::keys::STATE_TOGGLE;
pub const ANNUNCIATOR: &str = sc_streamdeck::keys::ANNUNCIATOR;
pub const ENCODER_MASTER_MODE: &str = sc_streamdeck::keys::ENCODER_MASTER_MODE;

pub const REGISTER_EVENT: &str = "registerPlugin";
pub const DEVICE: &str = "DEVICE0000000000000000000000000";

pub const DEVICE_A: &str = "DEVICE0000000000000000000000000";
pub const DEVICE_B: &str = "DEVICE1111111111111111111111111";

pub const DEVICE_TYPE_PLUS: u32 = 7;

pub const DEVICE_TYPE_UNKNOWN: u32 = 200;

pub const PATIENCE: Duration = Duration::from_secs(5);

pub const QUIET: Duration = Duration::from_millis(400);

/// How the plugin under test is built; by default it finds no game profile.
#[derive(Default)]
pub struct Setup {
    pub game_root: Option<std::path::PathBuf>,
    pub launch_window: Option<Duration>,
    /// Where the Assistant schemas load from; the bundle when unset.
    pub plugin_dir: Option<std::path::PathBuf>,
}

pub struct FakeApp {
    socket: WebSocketStream<TcpStream>,
    plugin: JoinHandle<anyhow::Result<()>>,
    writer: JoinHandle<()>,
    coalescer: JoinHandle<()>,
}

impl FakeApp {
    pub async fn start() -> Self {
        FakeApp::start_with_devices(&[]).await
    }

    pub async fn start_with_devices(devices: &[(&str, u32)]) -> Self {
        FakeApp::start_with(devices, Setup::default()).await
    }

    pub async fn start_with(devices: &[(&str, u32)], setup: Setup) -> Self {
        let devices: Vec<Value> = devices
            .iter()
            .map(|(id, device_type)| {
                json!({
                    "id": id,
                    "name": "Stream Deck +",
                    "size": { "columns": 4, "rows": 2 },
                    "type": device_type,
                })
            })
            .collect();
        FakeApp::start_reporting(Value::Array(devices), setup).await
    }

    async fn start_reporting(devices: Value, setup: Setup) -> Self {
        let listener = TcpListener::bind("127.0.0.1:0")
            .await
            .expect("bind an ephemeral loopback port");
        let port = listener
            .local_addr()
            .expect("read back the bound address")
            .port();

        let accepting = tokio::spawn(async move {
            let (stream, _peer) = listener.accept().await.expect("the plugin connects");
            tokio_tungstenite::accept_async(stream)
                .await
                .expect("the plugin speaks websocket")
        });

        let args = PluginArgs {
            port,
            plugin_uuid: PLUGIN_UUID.to_owned(),
            register_event: REGISTER_EVENT.to_owned(),
            info: json!({
                "application": { "platform": "windows", "version": "7.0.3.22071" },
                "devices": devices,
            })
            .to_string(),
        };

        let (sink, events) = sd_protocol::connect(&args).await.expect("plugin connects");
        let (out, queue) = unbounded_channel();
        let (render_tx, render_rx) = channel(outbound::RENDER_QUEUE_DEPTH);
        let writer = spawn_writer(sink, queue, render_rx);
        let logger = Arc::new(Logger::new(out.clone()));
        let deck = DeckHandle::new(out, Arc::clone(&logger));

        let mut plugin = Plugin::new(args, deck)
            .with_game_root(
                setup
                    .game_root
                    .unwrap_or_else(|| std::env::temp_dir().join("stardeck-tests-no-game")),
            )
            .with_plugin_dir(setup.plugin_dir.unwrap_or_else(bundle));
        if let Some(window) = setup.launch_window {
            plugin = plugin.with_launch_window(window);
        }
        let coalescer = outbound::spawn(plugin.outbox(), render_tx, logger);
        plugin.request_global_settings();
        let plugin = tokio::spawn(plugin.run(events));

        let mut app = Self {
            socket: accepting.await.expect("accept task"),
            plugin,
            writer,
            coalescer,
        };

        let registration = app.next_command().await;
        assert_eq!(
            registration,
            json!({ "event": REGISTER_EVENT, "uuid": PLUGIN_UUID }),
            "the registration frame must be the first thing on the socket"
        );
        app
    }

    pub async fn send(&mut self, event: Value) {
        self.socket
            .send(Message::text(event.to_string()))
            .await
            .expect("send an event to the plugin");
    }

    pub async fn next_command(&mut self) -> Value {
        match tokio::time::timeout(PATIENCE, self.socket.next()).await {
            Ok(Some(Ok(Message::Text(text)))) => {
                serde_json::from_str(&text.to_string()).expect("plugin commands are JSON")
            }
            Ok(Some(Ok(other))) => panic!("expected a text frame, got {other:?}"),
            Ok(Some(Err(error))) => panic!("socket error: {error}"),
            Ok(None) => panic!("the plugin closed the socket"),
            Err(_) => panic!("no command arrived within {PATIENCE:?}"),
        }
    }

    pub async fn wait_for(&mut self, wanted: impl Fn(&Value) -> bool) -> Value {
        let deadline = tokio::time::Instant::now() + PATIENCE;
        loop {
            let remaining = deadline.saturating_duration_since(tokio::time::Instant::now());
            assert!(
                !remaining.is_zero(),
                "no matching command within {PATIENCE:?}"
            );
            match tokio::time::timeout(remaining, self.socket.next()).await {
                Ok(Some(Ok(Message::Text(text)))) => {
                    let command: Value =
                        serde_json::from_str(&text.to_string()).expect("plugin commands are JSON");
                    if wanted(&command) {
                        return command;
                    }
                }
                Ok(Some(Ok(_))) => {}
                Ok(Some(Err(error))) => panic!("socket error: {error}"),
                Ok(None) => panic!("the plugin closed the socket"),
                Err(_) => panic!("no matching command within {PATIENCE:?}"),
            }
        }
    }

    pub async fn collect_quietly(&mut self) -> Vec<Value> {
        self.collect_for(QUIET).await
    }

    pub async fn collect_for(&mut self, window: Duration) -> Vec<Value> {
        let mut seen = Vec::new();
        let deadline = tokio::time::Instant::now() + window;
        loop {
            let remaining = deadline.saturating_duration_since(tokio::time::Instant::now());
            if remaining.is_zero() {
                return seen;
            }
            match tokio::time::timeout(remaining, self.socket.next()).await {
                Ok(Some(Ok(Message::Text(text)))) => {
                    seen.push(serde_json::from_str(&text.to_string()).expect("JSON"));
                }
                Ok(Some(Ok(_))) => {}
                Ok(Some(Err(error))) => panic!("socket error: {error}"),
                Ok(None) => panic!("the plugin closed the socket"),
                Err(_) => return seen,
            }
        }
    }

    pub async fn send_global_settings(&mut self, addr: &str, log_level: &str) {
        let (host, port) = addr.rsplit_once(':').expect("host:port");
        self.send(json!({
            "event": "didReceiveGlobalSettings",
            "payload": { "settings": {
                "host": host,
                "port": port.parse::<u16>().expect("a port number"),
                "log_level": log_level,
            }},
        }))
        .await;
    }

    pub async fn send_global_settings_json(&mut self, settings: Value) {
        self.send(json!({
            "event": "didReceiveGlobalSettings",
            "payload": { "settings": settings },
        }))
        .await;
    }

    pub async fn device_did_connect(&mut self, device: &str, device_type: u32) {
        self.send(json!({
            "event": "deviceDidConnect",
            "device": device,
            "deviceInfo": {
                "name": "Stream Deck +",
                "size": { "columns": 4, "rows": 2 },
                "type": device_type,
            },
        }))
        .await;
    }

    pub async fn application_did_launch(&mut self, application: &str) {
        self.send(json!({
            "event": "applicationDidLaunch",
            "payload": { "application": application },
        }))
        .await;
    }

    pub async fn application_did_terminate(&mut self, application: &str) {
        self.send(json!({
            "event": "applicationDidTerminate",
            "payload": { "application": application },
        }))
        .await;
    }

    pub async fn device_did_disconnect(&mut self, device: &str) {
        self.send(json!({ "event": "deviceDidDisconnect", "device": device }))
            .await;
    }

    pub async fn will_appear(&mut self, action: &str, context: &str, settings: Value) {
        self.send(json!({
            "event": "willAppear",
            "action": action,
            "context": context,
            "device": DEVICE,
            "payload": {
                "controller": "Keypad",
                "coordinates": { "column": 0, "row": 0 },
                "isInMultiAction": false,
                "settings": settings,
                "state": 0,
            },
        }))
        .await;
    }

    pub async fn will_disappear(&mut self, action: &str, context: &str) {
        self.send(json!({
            "event": "willDisappear",
            "action": action,
            "context": context,
            "device": DEVICE,
            "payload": {
                "controller": "Keypad",
                "coordinates": { "column": 0, "row": 0 },
                "isInMultiAction": false,
                "settings": {},
                "state": 0,
            },
        }))
        .await;
    }

    /// TODO(verify): payload from the docs; sends only fields the plugin reads, no `userDesiredState`.
    pub async fn key_down(&mut self, action: &str, context: &str, settings: Value) {
        self.send(json!({
            "event": "keyDown",
            "action": action,
            "context": context,
            "device": DEVICE,
            "payload": {
                "coordinates": { "column": 0, "row": 0 },
                "isInMultiAction": false,
                "settings": settings,
            },
        }))
        .await;
    }

    pub async fn key_up(&mut self, action: &str, context: &str, settings: Value) {
        self.send(json!({
            "event": "keyUp",
            "action": action,
            "context": context,
            "device": DEVICE,
            "payload": {
                "coordinates": { "column": 0, "row": 0 },
                "isInMultiAction": false,
                "settings": settings,
            },
        }))
        .await;
    }

    pub async fn encoder_will_appear(&mut self, action: &str, context: &str, settings: Value) {
        self.send(json!({
            "event": "willAppear",
            "action": action,
            "context": context,
            "device": DEVICE,
            "payload": {
                "controller": "Encoder",
                "coordinates": { "column": 0, "row": 0 },
                "isInMultiAction": false,
                "settings": settings,
                "state": 0,
            },
        }))
        .await;
    }

    pub async fn dial_rotate(&mut self, action: &str, context: &str, ticks: i32) {
        self.encoder_event(
            action,
            context,
            "dialRotate",
            json!({ "ticks": ticks, "pressed": false }),
        )
        .await;
    }

    pub async fn dial_down(&mut self, action: &str, context: &str) {
        self.encoder_event(action, context, "dialDown", json!({}))
            .await;
    }

    pub async fn dial_up(&mut self, action: &str, context: &str) {
        self.encoder_event(action, context, "dialUp", json!({}))
            .await;
    }

    pub async fn touch_tap(&mut self, action: &str, context: &str, hold: bool) {
        self.encoder_event(
            action,
            context,
            "touchTap",
            json!({ "tapPos": [124, 60], "hold": hold }),
        )
        .await;
    }

    async fn encoder_event(&mut self, action: &str, context: &str, event: &str, extra: Value) {
        let mut payload = json!({
            "controller": "Encoder",
            "coordinates": { "column": 0, "row": 0 },
            "settings": {},
        });
        for (key, value) in extra.as_object().expect("an object").clone() {
            payload[key] = value;
        }
        self.send(json!({
            "event": event,
            "action": action,
            "context": context,
            "device": DEVICE,
            "payload": payload,
        }))
        .await;
    }

    pub async fn shutdown(mut self) {
        let _ = self.socket.close(None).await;
        let exit = tokio::time::timeout(PATIENCE, self.plugin)
            .await
            .expect("the plugin exits when the socket closes")
            .expect("the plugin task does not panic");
        assert!(exit.is_ok(), "a closed socket is a clean exit: {exit:?}");
        self.coalescer.abort();
        self.writer.abort();
    }
}

pub fn bundle() -> std::path::PathBuf {
    std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../..")
        .join(sc_streamdeck::BUNDLE_DIR)
}

pub fn is_set_state(command: &Value, context: &str) -> bool {
    command["event"] == "setState" && command["context"] == context
}

pub fn is_set_title(command: &Value, context: &str) -> bool {
    command["event"] == "setTitle" && command["context"] == context
}

pub fn is_set_image(command: &Value, context: &str) -> bool {
    command["event"] == "setImage" && command["context"] == context
}

pub fn is_switch_to_profile(command: &Value, device: &str) -> bool {
    command["event"] == "switchToProfile" && command["device"] == device
}

pub fn profile_of(command: &Value) -> &str {
    command["payload"]["profile"]
        .as_str()
        .expect("switchToProfile carries a profile name")
}

pub fn is_set_feedback(command: &Value, context: &str) -> bool {
    command["event"] == "setFeedback" && command["context"] == context
}

pub fn feedback_of(command: &Value) -> &Value {
    &command["payload"]
}

pub fn image_of(command: &Value) -> &str {
    command["payload"]["image"]
        .as_str()
        .expect("setImage carries an image")
}

pub fn state_of(command: &Value) -> u64 {
    command["payload"]["state"]
        .as_u64()
        .expect("setState carries a state index")
}

pub fn log_line(command: &Value) -> Option<&str> {
    if command["event"] == "logMessage" {
        command["payload"]["message"].as_str()
    } else {
        None
    }
}

#[derive(Clone, Debug)]
pub struct Written {
    pub context: String,
    pub shown: String,
    pub at: tokio::time::Instant,
}

pub fn shown_of(command: &sd_protocol::Outbound) -> (String, String) {
    match command {
        sd_protocol::Outbound::SetTitle { context, payload } => {
            (context.clone(), payload.title.clone().unwrap_or_default())
        }
        sd_protocol::Outbound::SetImage { context, payload } => (
            context.clone(),
            format!(
                "image:{:016x}",
                fingerprint(&format!("{:?}", payload.image))
            ),
        ),
        sd_protocol::Outbound::SetState { context, payload } => {
            (context.clone(), payload.state.to_string())
        }
        other => panic!("unexpected render command {other:?}"),
    }
}

fn fingerprint(text: &str) -> u64 {
    let mut hash = 0xcbf2_9ce4_8422_2325u64;
    for byte in text.as_bytes() {
        hash ^= u64::from(*byte);
        hash = hash.wrapping_mul(0x100_0000_01b3);
    }
    hash
}

pub struct SlowSink {
    written: Arc<parking_lot::Mutex<Vec<Written>>>,
    cost: Duration,
}

#[derive(Clone)]
pub struct SinkLog(Arc<parking_lot::Mutex<Vec<Written>>>);

impl SlowSink {
    pub fn new(cost: Duration) -> (Self, SinkLog) {
        let written = Arc::new(parking_lot::Mutex::new(Vec::new()));
        (
            Self {
                written: Arc::clone(&written),
                cost,
            },
            SinkLog(written),
        )
    }
}

impl outbound::CommandSink for SlowSink {
    async fn send(&mut self, command: sd_protocol::Outbound) -> Result<(), outbound::SinkClosed> {
        if !self.cost.is_zero() {
            tokio::time::sleep(self.cost).await;
        }
        let (context, shown) = shown_of(&command);
        self.written.lock().push(Written {
            context,
            shown,
            at: tokio::time::Instant::now(),
        });
        Ok(())
    }
}

impl SinkLog {
    pub fn all(&self) -> Vec<Written> {
        self.0.lock().clone()
    }

    pub fn len(&self) -> usize {
        self.0.lock().len()
    }

    pub fn showing(&self) -> HashMap<String, String> {
        let mut showing = HashMap::new();
        for write in self.0.lock().iter() {
            showing.insert(write.context.clone(), write.shown.clone());
        }
        showing
    }

    pub fn for_context(&self, context: &str) -> Vec<Written> {
        self.0
            .lock()
            .iter()
            .filter(|write| write.context == context)
            .cloned()
            .collect()
    }
}

pub const VARYING_FIELDS: [&str; 10] = [
    "heart_rate",
    "gravity",
    "pressure",
    "intoxication",
    "health",
    "oxygen",
    "hunger",
    "thirst",
    "body_temp",
    "alt",
];

pub fn varying_frame(round: u32) -> TelemetryStreamResponse {
    #[allow(clippy::cast_precision_loss)]
    let step = round as f32;
    let gauge = |scale: f32| {
        Some(Gauge {
            current: step * scale,
            max: 100.0,
        })
    };

    TelemetryStreamResponse {
        actor: Some(ActorFrame {
            vitals: Some(ActorVitals {
                health: gauge(0.5),
                oxygen: gauge(0.5),
                hunger: gauge(0.5),
                thirst: gauge(0.5),
                body_temperature: gauge(0.5),
                heart_rate: 60.0 + step,
                gravity: step * 0.01,
                pressure: step * 0.01,
                // Its text is a word per level, clamped, so cycle the four levels.
                intoxication_level: i32::try_from(round % 4).expect("below four"),
            }),
            ..ActorFrame::default()
        }),
        vehicle: Some(VehicleFrame {
            state: Some(VehicleState {
                flight: Some(VehicleFlight {
                    instruments: Some(VehicleFlightInstruments {
                        altitude: Some(1000.0 + step),
                        ..VehicleFlightInstruments::default()
                    }),
                    ..VehicleFlight::default()
                }),
                ..VehicleState::default()
            }),
        }),
        ..TelemetryStreamResponse::default()
    }
}

pub fn expected_readout(
    field_id: &str,
    frame: &TelemetryStreamResponse,
) -> sc_streamdeck::keys::gauge::Readout {
    readout_of(field_id, Some(frame), true)
}

pub fn offline_readout(field_id: &str) -> sc_streamdeck::keys::gauge::Readout {
    readout_of(field_id, None, false)
}

fn readout_of(
    field_id: &str,
    frame: Option<&TelemetryStreamResponse>,
    live: bool,
) -> sc_streamdeck::keys::gauge::Readout {
    let context = sc_streamdeck::tick::RenderContext {
        frame,
        phase: sc_streamdeck::tick::FlashPhase::at(0),
        stale: false,
        live,
        dead: false,
        tick: 0,
        must_draw: false,
    };
    let key = KeyInstance::new(
        GAUGE,
        DEVICE_A,
        json!({ "field_id": field_id, "crit_effect": "steady" }),
    );
    sc_streamdeck::keys::gauge::evaluate(&key, &context).expect("the test binds catalog fields")
}

pub fn expected_digest(field_id: &str, frame: &TelemetryStreamResponse) -> String {
    expected_readout(field_id, frame).digest()
}

pub fn expected_shown(field_id: &str, frame: &TelemetryStreamResponse) -> String {
    shown_of(&expected_command(field_id, frame)).1
}

pub fn expected_image(field_id: &str, frame: &TelemetryStreamResponse) -> String {
    data_uri(expected_command(field_id, frame))
}

/// The Game key states an integration test can bring about.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum GameFace {
    InGame,
    Stale,
    Offline,
    Starting,
}

/// Every picture a default Game key shows in `face`, over a full lap and breath.
pub fn game_faces(face: GameFace, demo: bool) -> std::collections::HashSet<String> {
    use sc_streamdeck::keys::game::key::{render, Inputs};
    let key = KeyInstance::new(STATUS, DEVICE_A, json!({}));
    let watch = sc_streamdeck::keys::game::Watch::default();
    (0..64)
        .filter_map(|tick| {
            let ctx = sc_streamdeck::tick::RenderContext {
                frame: None,
                phase: sc_streamdeck::tick::FlashPhase::at(tick),
                stale: face == GameFace::Stale,
                live: matches!(face, GameFace::InGame | GameFace::Stale),
                dead: false,
                tick,
                must_draw: false,
            };
            let inputs = Inputs {
                starting: face == GameFace::Starting,
                demo,
                chosen: None,
            };
            let update = render("expected", &key, &ctx, &watch, inputs, |_| false)?;
            let [command] = update.commands.as_slice() else {
                return None;
            };
            Some(data_uri(command.clone()))
        })
        .collect()
}

/// A Game key picture for `context` showing `face`.
pub fn shows_game_face(
    command: &Value,
    context: &str,
    faces: &std::collections::HashSet<String>,
) -> bool {
    is_set_image(command, context) && faces.contains(image_of(command))
}

pub fn offline_image(field_id: &str) -> String {
    data_uri(command_of(offline_readout(field_id)))
}

pub fn offline_toggle_image(field_id: &str) -> String {
    let context = sc_streamdeck::tick::RenderContext {
        frame: None,
        phase: sc_streamdeck::tick::FlashPhase::at(0),
        stale: false,
        live: false,
        dead: false,
        tick: 0,
        must_draw: false,
    };
    let key = KeyInstance::new(STATE_TOGGLE, DEVICE_A, json!({ "field_id": field_id }));
    let update = sc_streamdeck::keys::state_toggle::render(
        "expected",
        &key,
        &context,
        None,
        None,
        || false,
        |_| false,
    )
    .expect("the test binds catalog fields");
    let [command] = update.commands.as_slice() else {
        panic!("an offline toggle paints with exactly one command, got {update:?}");
    };
    data_uri(command.clone())
}

fn data_uri(command: sd_protocol::Outbound) -> String {
    match command {
        sd_protocol::Outbound::SetImage { payload, .. } => match payload.image {
            sd_protocol::ImageSource::Base64(uri) => uri,
            other => panic!("a gauge sends a data URI, got {other:?}"),
        },
        other => panic!("a gauge paints with setImage, got {other:?}"),
    }
}

fn expected_command(field_id: &str, frame: &TelemetryStreamResponse) -> sd_protocol::Outbound {
    command_of(expected_readout(field_id, frame))
}

fn command_of(readout: sc_streamdeck::keys::gauge::Readout) -> sd_protocol::Outbound {
    let commands = readout
        .commands("expected")
        .expect("the gauge template renders");
    let [command] = commands.as_slice() else {
        panic!("a gauge paints with exactly one command, got {commands:?}");
    };
    command.clone()
}

pub fn gauge_registry(count: usize) -> HashMap<String, KeyInstance> {
    (0..count)
        .map(|index| {
            let device = if index % 2 == 0 { DEVICE_A } else { DEVICE_B };
            let field = VARYING_FIELDS[index % VARYING_FIELDS.len()];
            (
                format!("key-{index}"),
                KeyInstance::new(
                    GAUGE,
                    device,
                    json!({ "field_id": field, "crit_effect": "steady" }),
                ),
            )
        })
        .collect()
}

pub fn field_of(index: usize) -> &'static str {
    VARYING_FIELDS[index % VARYING_FIELDS.len()]
}

pub fn silent_logger() -> Arc<Logger> {
    Arc::new(Logger::new(unbounded_channel().0))
}
