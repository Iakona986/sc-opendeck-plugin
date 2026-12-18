//! The key registry, keyed by the app's opaque per-instance `context`, and the key types.

pub mod annunciator;
pub mod boost;
pub mod encoder;
pub mod flight;
pub mod game;
pub mod gauge;
pub mod instruments;
pub mod master_mode;
pub mod mission;
pub mod navigation;
pub mod operator_mode;
pub mod page_nav;
pub mod pilot;
pub mod places;
pub mod quantum_drive;
pub mod quantum_travel;
pub mod ship;
pub mod state_toggle;
pub mod trigger;

use sd_protocol::Settings;

pub const ACTION_PREFIX: &str = concat!(plugin_uuid!(), ".");

pub const TRIGGER: &str = concat!(plugin_uuid!(), ".trigger");
pub const STATE_TOGGLE: &str = concat!(plugin_uuid!(), ".state-toggle");
pub const GAUGE: &str = concat!(plugin_uuid!(), ".gauge");
pub const ANNUNCIATOR: &str = concat!(plugin_uuid!(), ".annunciator");
pub const STATUS: &str = concat!(plugin_uuid!(), ".status");
pub const ENCODER_MASTER_MODE: &str = concat!(plugin_uuid!(), ".encoder-master-mode");
pub const ENCODER_INSTRUMENTS: &str = concat!(plugin_uuid!(), ".encoder-instruments");
pub const ENCODER_NAVIGATION: &str = concat!(plugin_uuid!(), ".encoder-navigation");
pub const BOOST: &str = concat!(plugin_uuid!(), ".boost");
pub const MASTER_MODE: &str = concat!(plugin_uuid!(), ".master-mode");
pub const OPERATOR_MODE: &str = concat!(plugin_uuid!(), ".operator-mode");
pub const QUANTUM_DRIVE: &str = concat!(plugin_uuid!(), ".quantum-drive");
pub const PAGE_NAV: &str = concat!(plugin_uuid!(), ".page-nav");
pub const MISSION: &str = concat!(plugin_uuid!(), ".mission");
pub const ENCODER_MISSION: &str = concat!(plugin_uuid!(), ".encoder-mission");
pub const FLIGHT_INSTRUMENT: &str = concat!(plugin_uuid!(), ".flight-instrument");
pub const PILOT: &str = concat!(plugin_uuid!(), ".pilot");
pub const ENCODER_PILOT: &str = concat!(plugin_uuid!(), ".encoder-pilot");
pub const ENCODER_GAME: &str = concat!(plugin_uuid!(), ".encoder-game");
pub const SHIP_STATUS: &str = concat!(plugin_uuid!(), ".ship-status");
pub const ENCODER_SHIP: &str = concat!(plugin_uuid!(), ".encoder-ship");
pub const NAVIGATION: &str = concat!(plugin_uuid!(), ".navigation");

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum ActionKind {
    Trigger,
    StateToggle,
    Gauge,
    Annunciator,
    Status,
    EncoderMasterMode,
    EncoderInstruments,
    EncoderNavigation,
    Boost,
    MasterMode,
    OperatorMode,
    QuantumDrive,
    PageNav,
    Mission,
    Pilot,
    EncoderPilot,
    EncoderMission,
    FlightInstrument,
    EncoderGame,
    ShipStatus,
    EncoderShip,
    Navigation,
    Other(String),
}

impl ActionKind {
    /// Matched case-insensitively: Stream Deck 7.5 lowercases action UUIDs on the way in.
    pub fn from_uuid(uuid: &str) -> Self {
        let suffix = uuid
            .get(..ACTION_PREFIX.len())
            .filter(|prefix| prefix.eq_ignore_ascii_case(ACTION_PREFIX))
            .map(|_| &uuid[ACTION_PREFIX.len()..]);
        match suffix {
            Some("trigger") => ActionKind::Trigger,
            Some("state-toggle") => ActionKind::StateToggle,
            Some("gauge") => ActionKind::Gauge,
            Some("annunciator") => ActionKind::Annunciator,
            Some("status") => ActionKind::Status,
            Some("encoder-master-mode") => ActionKind::EncoderMasterMode,
            Some("encoder-instruments") => ActionKind::EncoderInstruments,
            Some("encoder-navigation") => ActionKind::EncoderNavigation,
            Some("boost") => ActionKind::Boost,
            Some("master-mode") => ActionKind::MasterMode,
            Some("operator-mode") => ActionKind::OperatorMode,
            Some("quantum-drive") => ActionKind::QuantumDrive,
            Some("pilot") => ActionKind::Pilot,
            Some("encoder-pilot") => ActionKind::EncoderPilot,
            Some("page-nav") => ActionKind::PageNav,
            Some("mission") => ActionKind::Mission,
            Some("encoder-mission") => ActionKind::EncoderMission,
            Some("flight-instrument") => ActionKind::FlightInstrument,
            Some("encoder-game") => ActionKind::EncoderGame,
            Some("ship-status") => ActionKind::ShipStatus,
            Some("encoder-ship") => ActionKind::EncoderShip,
            Some("navigation") => ActionKind::Navigation,
            _ => ActionKind::Other(uuid.to_owned()),
        }
    }

    pub fn as_str(&self) -> &str {
        match self {
            ActionKind::Trigger => "trigger",
            ActionKind::StateToggle => "state-toggle",
            ActionKind::Gauge => "gauge",
            ActionKind::Annunciator => "annunciator",
            ActionKind::Status => "status",
            ActionKind::EncoderMasterMode => "encoder-master-mode",
            ActionKind::EncoderInstruments => "encoder-instruments",
            ActionKind::EncoderNavigation => "encoder-navigation",
            ActionKind::Boost => "boost",
            ActionKind::MasterMode => "master-mode",
            ActionKind::Pilot => "pilot",
            ActionKind::EncoderPilot => "encoder-pilot",
            ActionKind::OperatorMode => "operator-mode",
            ActionKind::QuantumDrive => "quantum-drive",
            ActionKind::PageNav => "page-nav",
            ActionKind::Mission => "mission",
            ActionKind::EncoderMission => "encoder-mission",
            ActionKind::FlightInstrument => "flight-instrument",
            ActionKind::EncoderGame => "encoder-game",
            ActionKind::ShipStatus => "ship-status",
            ActionKind::EncoderShip => "encoder-ship",
            ActionKind::Navigation => "navigation",
            ActionKind::Other(uuid) => uuid,
        }
    }

    pub fn is_implemented(&self) -> bool {
        !matches!(self, ActionKind::Other(_))
    }

    pub fn drain_class(&self) -> crate::outbound::DrainClass {
        match self {
            ActionKind::Annunciator => crate::outbound::DrainClass::Flash,
            _ => crate::outbound::DrainClass::Gauge,
        }
    }
}

#[derive(Clone, Debug)]
pub struct KeyInstance {
    pub kind: ActionKind,
    pub device: String,
    pub settings: Settings,
}

impl KeyInstance {
    pub fn new(action_uuid: &str, device: impl Into<String>, settings: Settings) -> Self {
        Self {
            kind: ActionKind::from_uuid(action_uuid),
            device: device.into(),
            settings,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_declared_action_uuid_maps_to_a_kind() {
        let expected = [
            (
                "org.sc-opendeck.plugin.trigger",
                ActionKind::Trigger,
                TRIGGER,
            ),
            (
                "org.sc-opendeck.plugin.state-toggle",
                ActionKind::StateToggle,
                STATE_TOGGLE,
            ),
            ("org.sc-opendeck.plugin.gauge", ActionKind::Gauge, GAUGE),
            (
                "org.sc-opendeck.plugin.annunciator",
                ActionKind::Annunciator,
                ANNUNCIATOR,
            ),
            ("org.sc-opendeck.plugin.status", ActionKind::Status, STATUS),
            (
                "org.sc-opendeck.plugin.encoder-master-mode",
                ActionKind::EncoderMasterMode,
                ENCODER_MASTER_MODE,
            ),
            (
                "org.sc-opendeck.plugin.encoder-instruments",
                ActionKind::EncoderInstruments,
                ENCODER_INSTRUMENTS,
            ),
            (
                "org.sc-opendeck.plugin.encoder-navigation",
                ActionKind::EncoderNavigation,
                ENCODER_NAVIGATION,
            ),
            ("org.sc-opendeck.plugin.boost", ActionKind::Boost, BOOST),
            (
                "org.sc-opendeck.plugin.master-mode",
                ActionKind::MasterMode,
                MASTER_MODE,
            ),
            (
                "org.sc-opendeck.plugin.operator-mode",
                ActionKind::OperatorMode,
                OPERATOR_MODE,
            ),
            (
                "org.sc-opendeck.plugin.quantum-drive",
                ActionKind::QuantumDrive,
                QUANTUM_DRIVE,
            ),
            (
                "org.sc-opendeck.plugin.page-nav",
                ActionKind::PageNav,
                PAGE_NAV,
            ),
            (
                "org.sc-opendeck.plugin.mission",
                ActionKind::Mission,
                MISSION,
            ),
            (
                "org.sc-opendeck.plugin.encoder-mission",
                ActionKind::EncoderMission,
                ENCODER_MISSION,
            ),
            (
                "org.sc-opendeck.plugin.flight-instrument",
                ActionKind::FlightInstrument,
                FLIGHT_INSTRUMENT,
            ),
            (
                "org.sc-opendeck.plugin.encoder-game",
                ActionKind::EncoderGame,
                ENCODER_GAME,
            ),
            (
                "org.sc-opendeck.plugin.ship-status",
                ActionKind::ShipStatus,
                SHIP_STATUS,
            ),
            (
                "org.sc-opendeck.plugin.encoder-ship",
                ActionKind::EncoderShip,
                ENCODER_SHIP,
            ),
            (
                "org.sc-opendeck.plugin.navigation",
                ActionKind::Navigation,
                NAVIGATION,
            ),
            ("org.sc-opendeck.plugin.pilot", ActionKind::Pilot, PILOT),
            (
                "org.sc-opendeck.plugin.encoder-pilot",
                ActionKind::EncoderPilot,
                ENCODER_PILOT,
            ),
        ];

        for (uuid, kind, constant) in expected {
            assert_eq!(ActionKind::from_uuid(uuid), kind, "{uuid}");
            assert!(kind.is_implemented());
            assert_eq!(format!("{ACTION_PREFIX}{}", kind.as_str()), uuid);
            assert_eq!(constant, uuid, "the exported constant drifted");
        }
    }

    #[test]
    fn the_app_s_casing_of_a_uuid_does_not_matter() {
        assert_eq!(
            ActionKind::from_uuid("ORG.SC-OpenDeck.Plugin.gauge"),
            ActionKind::Gauge
        );
        assert_eq!(
            ActionKind::from_uuid("org.sc-opendeck.plugin.trigger"),
            ActionKind::Trigger
        );
    }

    #[test]
    fn an_unknown_action_uuid_is_kept_verbatim() {
        let kind = ActionKind::from_uuid("org.sc-opendeck.plugin.something-new");
        assert_eq!(kind.as_str(), "org.sc-opendeck.plugin.something-new");
        assert!(!kind.is_implemented());

        let retired = ActionKind::from_uuid("org.sc-opendeck.plugin.game");
        assert!(
            !retired.is_implemented(),
            "the Game key is the status action now"
        );
        for retired in ["placeholder", "encoder-placeholder"] {
            let kind = ActionKind::from_uuid(&format!("{ACTION_PREFIX}{retired}"));
            assert!(!kind.is_implemented(), "{retired}");
        }

        let foreign = ActionKind::from_uuid("com.elgato.hotkey");
        assert_eq!(foreign.as_str(), "com.elgato.hotkey");
        assert!(!foreign.is_implemented());
    }
}
