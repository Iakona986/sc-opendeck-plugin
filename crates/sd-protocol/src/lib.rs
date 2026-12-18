//! The Stream Deck plugin protocol: inbound events, outbound commands, the registration handshake.

pub mod conn;
pub mod inbound;
pub mod outbound;

pub use conn::{
    connect, ApplicationInfo, ArgsError, Colors, ConnectError, DeckSink, DeckSocket, DeckStream,
    PluginArgs, PluginInfo, RegistrationInfo,
};
pub use inbound::{
    event_name, ActionEvent, AppearPayload, ApplicationEvent, ApplicationPayload, Controller,
    Coordinates, DeviceDidConnect, DeviceDidDisconnect, DeviceInfo, DeviceSize, DeviceType,
    DialPayload, DialRotatePayload, EventIds, GlobalSettingsEvent, GlobalSettingsPayload, Inbound,
    InvokeMethodPayload, InvokeMethodRequest, KeyPayload, PropertyInspectorEvent,
    SendToPluginEvent, Settings, TitleParameters, TitleParametersPayload, TouchTapPayload,
};
pub use outbound::{
    AssistantReply, ImageSource, LogMessagePayload, OpenUrlPayload, Outbound,
    SetFeedbackLayoutPayload, SetImagePayload, SetStatePayload, SetTitlePayload,
    SwitchToProfilePayload, Target,
};
