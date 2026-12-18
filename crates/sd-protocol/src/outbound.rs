//! Commands the plugin sends to the Stream Deck app.

use serde::{Serialize, Serializer};
use serde_json::Value;

#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(tag = "event", rename_all = "camelCase")]
pub enum Outbound {
    SetImage {
        context: String,
        payload: SetImagePayload,
    },
    SetTitle {
        context: String,
        payload: SetTitlePayload,
    },
    SetState {
        context: String,
        payload: SetStatePayload,
    },
    /// SD+ touch-strip values by layout item key. TODO(verify): docs-only.
    SetFeedback {
        context: String,
        payload: Value,
    },
    /// TODO(verify): docs-only.
    SetFeedbackLayout {
        context: String,
        payload: SetFeedbackLayoutPayload,
    },
    /// Success checkmark. TODO(verify): docs-only.
    ShowOk {
        context: String,
    },
    /// Failure triangle. TODO(verify): docs-only.
    ShowAlert {
        context: String,
    },
    /// Persist per-instance settings. TODO(verify): docs-only.
    SetSettings {
        context: String,
        payload: Value,
    },
    /// `context` is the plugin UUID, not an action instance. TODO(verify): docs-only.
    SetGlobalSettings {
        context: String,
        payload: Value,
    },
    /// `context` is the plugin UUID; the reply echoes `id`. TODO(verify): docs-only.
    GetGlobalSettings {
        context: String,
        id: String,
    },
    /// Message to our own property inspector. TODO(verify): docs-only.
    SendToPropertyInspector {
        action: String,
        context: String,
        payload: Value,
    },
    /// Switches to a profile the plugin ships. TODO(verify): if the app rejects `context`, drop it.
    SwitchToProfile {
        context: String,
        device: String,
        payload: SwitchToProfilePayload,
    },
    /// Verified on Stream Deck 8.0.0.24582 through its MCP server.
    DidReceiveConfigurationContext {
        id: String,
        payload: AssistantReply,
    },
    /// Verified on Stream Deck 8.0.0.24582 through its MCP server.
    DidInvokeMethod {
        id: String,
        payload: AssistantReply,
    },
    LogMessage {
        payload: LogMessagePayload,
    },
    /// Has no context. TODO(verify): docs-only.
    OpenUrl {
        payload: OpenUrlPayload,
    },
}

impl Outbound {
    pub fn set_image(context: impl Into<String>, image: ImageSource) -> Self {
        Outbound::SetImage {
            context: context.into(),
            payload: SetImagePayload {
                image,
                target: None,
                state: None,
            },
        }
    }

    /// Paints one state's image only; without a state, `setImage` paints every state.
    pub fn set_image_for_state(context: impl Into<String>, image: ImageSource, state: u32) -> Self {
        Outbound::SetImage {
            context: context.into(),
            payload: SetImagePayload {
                image,
                target: None,
                state: Some(state),
            },
        }
    }

    pub fn set_title(context: impl Into<String>, title: impl Into<String>) -> Self {
        Outbound::SetTitle {
            context: context.into(),
            payload: SetTitlePayload {
                title: Some(title.into()),
                target: None,
                state: None,
            },
        }
    }

    pub fn clear_title(context: impl Into<String>) -> Self {
        Outbound::SetTitle {
            context: context.into(),
            payload: SetTitlePayload {
                title: None,
                target: None,
                state: None,
            },
        }
    }

    pub fn set_feedback(context: impl Into<String>, payload: Value) -> Self {
        Outbound::SetFeedback {
            context: context.into(),
            payload,
        }
    }

    pub fn set_feedback_layout(context: impl Into<String>, layout: impl Into<String>) -> Self {
        Outbound::SetFeedbackLayout {
            context: context.into(),
            payload: SetFeedbackLayoutPayload {
                layout: layout.into(),
            },
        }
    }

    pub fn set_state(context: impl Into<String>, state: u32) -> Self {
        Outbound::SetState {
            context: context.into(),
            payload: SetStatePayload { state },
        }
    }

    pub fn show_ok(context: impl Into<String>) -> Self {
        Outbound::ShowOk {
            context: context.into(),
        }
    }

    pub fn show_alert(context: impl Into<String>) -> Self {
        Outbound::ShowAlert {
            context: context.into(),
        }
    }

    pub fn log_message(message: impl Into<String>) -> Self {
        Outbound::LogMessage {
            payload: LogMessagePayload {
                message: message.into(),
            },
        }
    }

    pub fn open_url(url: impl Into<String>) -> Self {
        Outbound::OpenUrl {
            payload: OpenUrlPayload { url: url.into() },
        }
    }

    pub fn configuration_context(id: impl Into<String>, reply: AssistantReply) -> Self {
        Outbound::DidReceiveConfigurationContext {
            id: id.into(),
            payload: reply,
        }
    }

    pub fn method_result(id: impl Into<String>, reply: AssistantReply) -> Self {
        Outbound::DidInvokeMethod {
            id: id.into(),
            payload: reply,
        }
    }

    pub fn to_json(&self) -> Result<String, serde_json::Error> {
        serde_json::to_string(self)
    }
}

/// The payload of an Assistant reply: `{"result": …}` or `{"error": {"code", "message"}}`.
#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum AssistantReply {
    Result(Value),
    Error { code: i32, message: String },
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Target {
    Both,
    HardwareOnly,
    SoftwareOnly,
}

impl Serialize for Target {
    fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        let code = match self {
            Target::Both => 0u8,
            Target::HardwareOnly => 1,
            Target::SoftwareOnly => 2,
        };
        serializer.serialize_u8(code)
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ImageSource {
    Path(String),
    Base64(String),
    Clear,
}

impl ImageSource {
    pub fn png_base64(encoded: &str) -> Self {
        ImageSource::Base64(format!("data:image/png;base64,{encoded}"))
    }

    pub fn svg_base64(encoded: &str) -> Self {
        ImageSource::Base64(format!("data:image/svg+xml;base64,{encoded}"))
    }
}

impl Serialize for ImageSource {
    fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        match self {
            ImageSource::Path(path) => serializer.serialize_str(path),
            ImageSource::Base64(data_uri) => serializer.serialize_str(data_uri),
            ImageSource::Clear => serializer.serialize_none(),
        }
    }
}

#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct SetImagePayload {
    pub image: ImageSource,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub target: Option<Target>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub state: Option<u32>,
}

#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct SetTitlePayload {
    /// `None` restores the user-configured title.
    pub title: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub target: Option<Target>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub state: Option<u32>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
pub struct SetStatePayload {
    pub state: u32,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct SetFeedbackLayoutPayload {
    pub layout: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct SwitchToProfilePayload {
    pub profile: String,
    /// Zero-based page within the profile.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub page: Option<u32>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct LogMessagePayload {
    pub message: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct OpenUrlPayload {
    pub url: String,
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn to_value(outbound: &Outbound) -> Value {
        serde_json::from_str(&outbound.to_json().expect("serialises")).expect("is JSON")
    }

    #[test]
    fn a_result_reply_serialises_without_context() {
        let reply = Outbound::configuration_context("r1", AssistantReply::Result(json!({"a": 1})));
        let value = to_value(&reply);
        assert_eq!(
            value,
            json!({
                "event": "didReceiveConfigurationContext",
                "id": "r1",
                "payload": {"result": {"a": 1}}
            })
        );
        assert!(value.get("context").is_none());
    }

    #[test]
    fn an_error_reply_carries_code_and_message() {
        let reply = Outbound::method_result(
            "r2",
            AssistantReply::Error {
                code: -32601,
                message: "no such method".into(),
            },
        );
        let value = to_value(&reply);
        assert_eq!(value["event"], "didInvokeMethod");
        assert_eq!(
            value["payload"],
            json!({"error": {"code": -32601, "message": "no such method"}})
        );
        assert!(value["payload"].get("result").is_none());
    }
}
