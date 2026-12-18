//! Events the Stream Deck app sends to the plugin.

use serde::Deserialize;
use serde_json::Value;

pub type Settings = Value;

/// One event from the Stream Deck app; unknown events parse as [`Inbound::Unknown`], never as an error.
#[derive(Debug, Clone, PartialEq, Deserialize)]
#[serde(tag = "event", rename_all = "camelCase")]
pub enum Inbound {
    WillAppear(ActionEvent<AppearPayload>),
    WillDisappear(ActionEvent<AppearPayload>),
    /// TODO(verify): docs-only; no key press captured, `userDesiredState` unconfirmed.
    KeyDown(ActionEvent<KeyPayload>),
    /// TODO(verify): docs-only, as [`Inbound::KeyDown`].
    KeyUp(ActionEvent<KeyPayload>),
    /// TODO(verify): docs-only; `ticks` and `pressed` unconfirmed.
    DialRotate(ActionEvent<DialRotatePayload>),
    /// TODO(verify): docs-only, as [`Inbound::DialRotate`].
    DialDown(ActionEvent<DialPayload>),
    /// TODO(verify): docs-only, as [`Inbound::DialRotate`].
    DialUp(ActionEvent<DialPayload>),
    /// TODO(verify): docs-only. `tapPos` and `hold` are unconfirmed.
    TouchTap(ActionEvent<TouchTapPayload>),
    /// TODO(verify): docs-only; payload assumed identical to the captured `willAppear`.
    DidReceiveSettings(ActionEvent<AppearPayload>),
    /// TODO(verify): docs-only.
    DidReceiveGlobalSettings(GlobalSettingsEvent),
    /// TODO(verify): docs-only.
    PropertyInspectorDidAppear(PropertyInspectorEvent),
    /// TODO(verify): docs-only.
    PropertyInspectorDidDisappear(PropertyInspectorEvent),
    /// TODO(verify): docs-only.
    SendToPlugin(SendToPluginEvent),
    DeviceDidConnect(DeviceDidConnect),
    DeviceDidDisconnect(DeviceDidDisconnect),
    SystemDidWakeUp,
    /// TODO(verify): docs-only.
    ApplicationDidLaunch(ApplicationEvent),
    /// TODO(verify): docs-only.
    ApplicationDidTerminate(ApplicationEvent),
    TitleParametersDidChange(ActionEvent<TitleParametersPayload>),
    /// Verified on Stream Deck 8.0.0.24582 through its MCP server.
    GetConfigurationContext(ConfigurationContextRequest),
    /// Verified on Stream Deck 8.0.0.24582 through its MCP server.
    InvokeMethod(InvokeMethodRequest),
    #[serde(other)]
    Unknown,
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct EventIds<'a> {
    pub action: Option<&'a str>,
    pub context: Option<&'a str>,
    pub device: Option<&'a str>,
}

impl Inbound {
    pub fn ids(&self) -> EventIds<'_> {
        match self {
            Inbound::WillAppear(event) => event.ids(),
            Inbound::WillDisappear(event) => event.ids(),
            Inbound::KeyDown(event) => event.ids(),
            Inbound::KeyUp(event) => event.ids(),
            Inbound::DialRotate(event) => event.ids(),
            Inbound::DialDown(event) => event.ids(),
            Inbound::DialUp(event) => event.ids(),
            Inbound::TouchTap(event) => event.ids(),
            Inbound::DidReceiveSettings(event) => event.ids(),
            Inbound::TitleParametersDidChange(event) => event.ids(),
            Inbound::PropertyInspectorDidAppear(event)
            | Inbound::PropertyInspectorDidDisappear(event) => EventIds {
                action: Some(&event.action),
                context: Some(&event.context),
                device: Some(&event.device),
            },
            Inbound::SendToPlugin(event) => EventIds {
                action: Some(&event.action),
                context: Some(&event.context),
                device: None,
            },
            Inbound::GetConfigurationContext(request) => EventIds {
                action: Some(&request.action),
                ..EventIds::default()
            },
            Inbound::DeviceDidConnect(event) => EventIds {
                device: Some(&event.device),
                ..EventIds::default()
            },
            Inbound::DeviceDidDisconnect(event) => EventIds {
                device: Some(&event.device),
                ..EventIds::default()
            },
            Inbound::DidReceiveGlobalSettings(_)
            | Inbound::SystemDidWakeUp
            | Inbound::ApplicationDidLaunch(_)
            | Inbound::ApplicationDidTerminate(_)
            | Inbound::InvokeMethod(_)
            | Inbound::Unknown => EventIds::default(),
        }
    }

    pub fn context(&self) -> Option<&str> {
        self.ids().context
    }

    pub fn action(&self) -> Option<&str> {
        self.ids().action
    }

    pub fn device(&self) -> Option<&str> {
        self.ids().device
    }
}

/// `getConfigurationContext`: the Assistant asks what settings an action takes.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
pub struct ConfigurationContextRequest {
    pub id: String,
    pub action: String,
}

/// `invokeMethod`: the Assistant calls a named method.
#[derive(Debug, Clone, PartialEq, Deserialize)]
pub struct InvokeMethodRequest {
    pub id: String,
    pub payload: InvokeMethodPayload,
}

#[derive(Debug, Clone, PartialEq, Deserialize)]
pub struct InvokeMethodPayload {
    pub name: String,
    /// `Null` when the call sends none.
    #[serde(default)]
    pub arguments: Value,
}

pub fn event_name(raw: &str) -> Option<String> {
    #[derive(Deserialize)]
    struct Envelope {
        event: Option<String>,
    }

    serde_json::from_str::<Envelope>(raw).ok()?.event
}

#[derive(Debug, Clone, PartialEq, Deserialize)]
pub struct ActionEvent<P> {
    pub action: String,
    pub context: String,
    pub device: String,
    pub payload: P,
}

impl<P> ActionEvent<P> {
    fn ids(&self) -> EventIds<'_> {
        EventIds {
            action: Some(&self.action),
            context: Some(&self.context),
            device: Some(&self.device),
        }
    }
}

#[derive(Debug, Clone, PartialEq, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct AppearPayload {
    #[serde(default)]
    pub controller: Option<Controller>,
    #[serde(default)]
    pub coordinates: Option<Coordinates>,
    #[serde(default)]
    pub is_in_multi_action: bool,
    #[serde(default)]
    pub settings: Settings,
    #[serde(default)]
    pub state: Option<u32>,
}

/// TODO(verify): docs-only; `userDesiredState` was never observed.
#[derive(Debug, Clone, PartialEq, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct KeyPayload {
    #[serde(default)]
    pub coordinates: Option<Coordinates>,
    #[serde(default)]
    pub is_in_multi_action: bool,
    #[serde(default)]
    pub settings: Settings,
    #[serde(default)]
    pub state: Option<u32>,
    /// TODO(verify): unconfirmed field.
    #[serde(default)]
    pub user_desired_state: Option<u32>,
}

/// TODO(verify): docs-only; `ticks` (negative anticlockwise) and `pressed` unconfirmed.
#[derive(Debug, Clone, PartialEq, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct DialRotatePayload {
    #[serde(default)]
    pub controller: Option<Controller>,
    #[serde(default)]
    pub coordinates: Option<Coordinates>,
    #[serde(default)]
    pub settings: Settings,
    /// TODO(verify): unconfirmed field.
    #[serde(default)]
    pub ticks: i32,
    /// TODO(verify): unconfirmed field.
    #[serde(default)]
    pub pressed: bool,
}

/// Payload of `dialDown` and `dialUp`. TODO(verify): docs-only.
#[derive(Debug, Clone, PartialEq, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct DialPayload {
    #[serde(default)]
    pub controller: Option<Controller>,
    #[serde(default)]
    pub coordinates: Option<Coordinates>,
    #[serde(default)]
    pub settings: Settings,
}

/// TODO(verify): docs-only; `tapPos` (`[x, y]` in the 200x100 slot) and `hold` unconfirmed.
#[derive(Debug, Clone, PartialEq, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct TouchTapPayload {
    #[serde(default)]
    pub controller: Option<Controller>,
    #[serde(default)]
    pub coordinates: Option<Coordinates>,
    #[serde(default)]
    pub settings: Settings,
    /// TODO(verify): unconfirmed field.
    #[serde(default)]
    pub tap_pos: Option<[u32; 2]>,
    /// TODO(verify): unconfirmed field.
    #[serde(default)]
    pub hold: bool,
}

#[derive(Debug, Clone, PartialEq, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct TitleParametersPayload {
    #[serde(default)]
    pub controller: Option<Controller>,
    #[serde(default)]
    pub coordinates: Option<Coordinates>,
    #[serde(default)]
    pub settings: Settings,
    #[serde(default)]
    pub state: Option<u32>,
    #[serde(default)]
    pub title: String,
    #[serde(default)]
    pub title_parameters: TitleParameters,
}

#[derive(Debug, Clone, Default, PartialEq, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct TitleParameters {
    #[serde(default)]
    pub font_family: String,
    #[serde(default)]
    pub font_size: u32,
    #[serde(default)]
    pub font_style: String,
    #[serde(default)]
    pub font_underline: bool,
    #[serde(default)]
    pub show_title: bool,
    #[serde(default)]
    pub title_alignment: String,
    /// `#rrggbb`.
    #[serde(default)]
    pub title_color: String,
}

/// `didReceiveGlobalSettings`. TODO(verify): docs-only.
#[derive(Debug, Clone, PartialEq, Deserialize)]
pub struct GlobalSettingsEvent {
    pub payload: GlobalSettingsPayload,
}

/// TODO(verify): docs-only.
#[derive(Debug, Clone, PartialEq, Deserialize)]
pub struct GlobalSettingsPayload {
    #[serde(default)]
    pub settings: Settings,
}

/// `propertyInspectorDidAppear` / `propertyInspectorDidDisappear`. TODO(verify): docs-only.
#[derive(Debug, Clone, PartialEq, Deserialize)]
pub struct PropertyInspectorEvent {
    pub action: String,
    pub context: String,
    pub device: String,
}

/// `sendToPlugin` from our property inspector; it has no `device`. TODO(verify): docs-only.
#[derive(Debug, Clone, PartialEq, Deserialize)]
pub struct SendToPluginEvent {
    pub action: String,
    pub context: String,
    #[serde(default)]
    pub payload: Value,
}

#[derive(Debug, Clone, PartialEq, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct DeviceDidConnect {
    pub device: String,
    pub device_info: DeviceInfo,
}

#[derive(Debug, Clone, PartialEq, Deserialize)]
pub struct DeviceDidDisconnect {
    pub device: String,
}

/// `applicationDidLaunch` / `applicationDidTerminate`. TODO(verify): docs-only.
#[derive(Debug, Clone, PartialEq, Deserialize)]
pub struct ApplicationEvent {
    pub payload: ApplicationPayload,
}

/// TODO(verify): docs-only. `application` is the monitored executable name.
#[derive(Debug, Clone, PartialEq, Deserialize)]
pub struct ApplicationPayload {
    #[serde(default)]
    pub application: String,
}

#[derive(Debug, Clone, PartialEq, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct DeviceInfo {
    /// Present in `-info` `devices[]`, absent inside `deviceDidConnect` (both captured).
    #[serde(default)]
    pub id: Option<String>,
    pub name: String,
    pub size: DeviceSize,
    #[serde(rename = "type")]
    pub device_type: DeviceType,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize)]
pub struct DeviceSize {
    pub columns: u32,
    pub rows: u32,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Deserialize)]
#[serde(transparent)]
pub struct DeviceType(pub u32);

impl DeviceType {
    pub const STREAM_DECK_PLUS: DeviceType = DeviceType(7);

    pub fn is_stream_deck_plus(self) -> bool {
        self == DeviceType::STREAM_DECK_PLUS
    }
}

impl std::fmt::Display for DeviceType {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match *self {
            DeviceType::STREAM_DECK_PLUS => f.write_str("Stream Deck +"),
            DeviceType(other) => write!(f, "device type {other}"),
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
#[serde(from = "String")]
pub enum Controller {
    Keypad,
    Encoder,
    Unknown(String),
}

impl From<String> for Controller {
    fn from(value: String) -> Self {
        match value.as_str() {
            "Keypad" => Controller::Keypad,
            "Encoder" => Controller::Encoder,
            _ => Controller::Unknown(value),
        }
    }
}

/// Position on the key grid, origin top-left.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Deserialize)]
pub struct Coordinates {
    pub column: u32,
    pub row: u32,
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn parse(value: Value) -> Inbound {
        serde_json::from_value(value).expect("test JSON is a valid event")
    }

    #[test]
    fn a_configuration_context_request_parses() {
        let event = parse(json!({
            "event": "getConfigurationContext",
            "id": "r1",
            "action": "com.cloudimperiumgames.stardeck.gauge"
        }));
        assert_eq!(
            event,
            Inbound::GetConfigurationContext(ConfigurationContextRequest {
                id: "r1".into(),
                action: "com.cloudimperiumgames.stardeck.gauge".into(),
            })
        );
        assert_eq!(
            event.ids().action,
            Some("com.cloudimperiumgames.stardeck.gauge")
        );
    }

    #[test]
    fn an_invoke_method_request_parses() {
        let event = parse(json!({
            "event": "invokeMethod",
            "id": "r2",
            "payload": {"name": "list_pages", "arguments": {"deck": "plus"}}
        }));
        assert_eq!(
            event,
            Inbound::InvokeMethod(InvokeMethodRequest {
                id: "r2".into(),
                payload: InvokeMethodPayload {
                    name: "list_pages".into(),
                    arguments: json!({"deck": "plus"}),
                },
            })
        );
        assert_eq!(event.ids(), EventIds::default());

        let bare = parse(json!({
            "event": "invokeMethod",
            "id": "r3",
            "payload": {"name": "list_pages"}
        }));
        let Inbound::InvokeMethod(request) = bare else {
            panic!("not an invokeMethod");
        };
        assert_eq!(request.payload.arguments, Value::Null);
    }

    #[test]
    fn an_unknown_event_still_parses_as_unknown() {
        assert_eq!(parse(json!({"event": "somethingNew"})), Inbound::Unknown);
    }
}
