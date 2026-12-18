//! Registration arguments and the websocket handshake.

use std::collections::BTreeMap;
use std::num::ParseIntError;

use futures_util::stream::{SplitSink, SplitStream};
use futures_util::{SinkExt, StreamExt};
use serde::Deserialize;
use thiserror::Error;
use tokio::net::TcpStream;
use tokio_tungstenite::tungstenite::{Error as WsError, Message};
use tokio_tungstenite::{MaybeTlsStream, WebSocketStream};

use crate::inbound::DeviceInfo;

pub type DeckSocket = WebSocketStream<MaybeTlsStream<TcpStream>>;
pub type DeckSink = SplitSink<DeckSocket, Message>;
pub type DeckStream = SplitStream<DeckSocket>;

#[derive(Debug, Error)]
pub enum ArgsError {
    #[error("missing required argument -{0}")]
    Missing(&'static str),
    #[error("argument -{flag} is missing its value")]
    MissingValue { flag: String },
    #[error("-port {value:?} is not a valid port number")]
    Port {
        value: String,
        #[source]
        source: ParseIntError,
    },
    #[error("-info is not valid registration JSON")]
    Info {
        #[from]
        source: serde_json::Error,
    },
}

#[derive(Debug, Error)]
pub enum ConnectError {
    #[error("websocket connect to {url} failed")]
    Connect {
        url: String,
        #[source]
        source: WsError,
    },
    #[error("sending the {event} registration frame failed")]
    Register {
        event: String,
        #[source]
        source: WsError,
    },
}

fn next_value<I>(args: &mut I, flag: &'static str) -> Result<String, ArgsError>
where
    I: Iterator<Item = String>,
{
    args.next().ok_or(ArgsError::MissingValue {
        flag: flag.to_owned(),
    })
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PluginArgs {
    pub port: u16,
    pub plugin_uuid: String,
    pub register_event: String,
    pub info: String,
}

impl PluginArgs {
    pub fn from_env() -> Result<Self, ArgsError> {
        PluginArgs::from_args(std::env::args().skip(1))
    }

    /// Parses `-flag value` pairs in any order, ignoring unknown tokens.
    pub fn from_args<I>(args: I) -> Result<Self, ArgsError>
    where
        I: IntoIterator<Item = String>,
    {
        PluginArgs::from_args_reporting_extras(args).map(|(args, _extras)| args)
    }

    pub fn from_args_reporting_extras<I>(args: I) -> Result<(Self, Vec<String>), ArgsError>
    where
        I: IntoIterator<Item = String>,
    {
        let mut port = None;
        let mut plugin_uuid = None;
        let mut register_event = None;
        let mut info = None;
        let mut extras = Vec::new();

        let mut args = args.into_iter();
        while let Some(flag) = args.next() {
            match flag.trim_start_matches('-') {
                "port" => port = Some(next_value(&mut args, "port")?),
                "pluginUUID" => plugin_uuid = Some(next_value(&mut args, "pluginUUID")?),
                "registerEvent" => register_event = Some(next_value(&mut args, "registerEvent")?),
                "info" => info = Some(next_value(&mut args, "info")?),
                _ => extras.push(flag),
            }
        }

        let port = port.ok_or(ArgsError::Missing("port"))?;
        let parsed = PluginArgs {
            port: port.parse().map_err(|source| ArgsError::Port {
                value: port.clone(),
                source,
            })?,
            plugin_uuid: plugin_uuid.ok_or(ArgsError::Missing("pluginUUID"))?,
            register_event: register_event.ok_or(ArgsError::Missing("registerEvent"))?,
            info: info.ok_or(ArgsError::Missing("info"))?,
        };
        Ok((parsed, extras))
    }

    pub fn parse_info(&self) -> Result<RegistrationInfo, ArgsError> {
        Ok(serde_json::from_str(&self.info)?)
    }

    pub fn url(&self) -> String {
        format!("ws://127.0.0.1:{}", self.port)
    }

    pub fn registration_frame(&self) -> String {
        serde_json::json!({ "event": self.register_event, "uuid": self.plugin_uuid }).to_string()
    }
}

pub async fn connect(args: &PluginArgs) -> Result<(DeckSink, DeckStream), ConnectError> {
    let url = args.url();
    let (mut socket, _response) = tokio_tungstenite::connect_async(url.as_str())
        .await
        .map_err(|source| ConnectError::Connect {
            url: url.clone(),
            source,
        })?;

    socket
        .send(Message::text(args.registration_frame()))
        .await
        .map_err(|source| ConnectError::Register {
            event: args.register_event.clone(),
            source,
        })?;

    Ok(socket.split())
}

#[derive(Debug, Clone, Default, PartialEq, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct RegistrationInfo {
    #[serde(default)]
    pub application: ApplicationInfo,
    #[serde(default)]
    pub devices: Vec<DeviceInfo>,
    #[serde(default)]
    pub colors: Colors,
    #[serde(default)]
    pub device_pixel_ratio: Option<u32>,
    #[serde(default)]
    pub plugin: Option<PluginInfo>,
}

impl RegistrationInfo {
    pub fn device(&self, id: &str) -> Option<&DeviceInfo> {
        self.devices
            .iter()
            .find(|device| device.id.as_deref() == Some(id))
    }
}

#[derive(Debug, Clone, Default, PartialEq, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ApplicationInfo {
    #[serde(default)]
    pub platform: String,
    #[serde(default)]
    pub platform_version: Option<String>,
    #[serde(default)]
    pub version: Option<String>,
    #[serde(default)]
    pub language: Option<String>,
    #[serde(default)]
    pub font: Option<String>,
}

/// Property-inspector theme colours, `#rrggbbaa`; `other` keeps entries the app adds later.
#[derive(Debug, Clone, Default, PartialEq, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Colors {
    #[serde(default)]
    pub button_mouse_over_background_color: Option<String>,
    #[serde(default)]
    pub button_pressed_background_color: Option<String>,
    #[serde(default)]
    pub button_pressed_border_color: Option<String>,
    #[serde(default)]
    pub button_pressed_text_color: Option<String>,
    #[serde(default)]
    pub highlight_color: Option<String>,
    #[serde(flatten)]
    pub other: BTreeMap<String, String>,
}

#[derive(Debug, Clone, Default, PartialEq, Deserialize)]
pub struct PluginInfo {
    #[serde(default)]
    pub uuid: String,
    #[serde(default)]
    pub version: String,
}
