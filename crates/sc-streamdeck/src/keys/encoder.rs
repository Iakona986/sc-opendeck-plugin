//! Stream Deck + dials: gestures and each dial's state.

use std::collections::HashMap;

use sd_protocol::{DialRotatePayload, Inbound};

use crate::keys::{ActionKind, KeyInstance};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Gesture {
    /// A signed delta in items, never a position.
    Rotate(i32),
    Press,
    Release,
    /// A release after the dial was held down; the deck times it, the app does not.
    Hold,
    Tap,
    LongTouch,
}

/// How long a dial stays down before its release counts as a hold.
pub const HOLD_MS: u128 = 500;

/// TODO(verify): whether `ticks` is a signed delta, and if a fast spin is one event or several.
#[must_use]
pub fn detents(rotate: &DialRotatePayload) -> Option<i32> {
    match rotate.ticks {
        0 => None,
        ticks => Some(ticks),
    }
}

#[must_use]
pub fn gesture(event: &Inbound) -> Option<Gesture> {
    match event {
        Inbound::DialRotate(rotate) => detents(&rotate.payload).map(Gesture::Rotate),
        Inbound::DialDown(_) => Some(Gesture::Press),
        Inbound::DialUp(_) => Some(Gesture::Release),
        Inbound::TouchTap(tap) => Some(if tap.payload.hold {
            Gesture::LongTouch
        } else {
            Gesture::Tap
        }),
        _ => None,
    }
}

#[must_use]
pub fn is_encoder_event(event: &Inbound) -> bool {
    matches!(
        event,
        Inbound::DialRotate(_) | Inbound::DialDown(_) | Inbound::DialUp(_) | Inbound::TouchTap(_)
    )
}

#[must_use]
pub fn is_encoder_surface(event: &Inbound) -> bool {
    let on_an_encoder = |controller: &Option<sd_protocol::Controller>| {
        matches!(controller, Some(sd_protocol::Controller::Encoder))
    };
    match event {
        Inbound::WillAppear(event)
        | Inbound::WillDisappear(event)
        | Inbound::DidReceiveSettings(event) => on_an_encoder(&event.payload.controller),
        other => is_encoder_event(other),
    }
}

#[derive(Debug, Default)]
pub struct Encoders {
    navs: HashMap<String, crate::keys::instruments::navigation::NavDial>,
    missions: HashMap<String, crate::keys::instruments::mission::MissionDial>,
    flights: HashMap<String, crate::keys::instruments::flight_dial::FlightDial>,
    games: HashMap<String, crate::keys::instruments::game_dial::GameDial>,
    flight: crate::keys::instruments::flight_dial::Sense,
    pilots: HashMap<String, crate::keys::instruments::pilot::PilotDial>,
    pilot: crate::keys::instruments::pilot::Sense,
    ships: HashMap<String, crate::keys::instruments::ship_dial::ShipDial>,
    ship: crate::keys::instruments::ship_dial::Sense,
    game_keys: HashMap<String, crate::keys::game::key::View>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Effect {
    Moved,
    OwnPress,
    /// Fire this game action.
    Fire(&'static str),
    /// Run the dial's turn action this many times.
    Turn {
        clockwise: bool,
        count: u8,
    },
    Ignored(Ignored),
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Ignored {
    Unconfigured,
    NoMovement,
    Release,
}

impl Encoders {
    pub fn forget(&mut self, context: &str) {
        self.navs.remove(context);
        self.missions.remove(context);
        self.flights.remove(context);
        self.games.remove(context);
        self.pilots.remove(context);
        self.ships.remove(context);
        // A Game key's pressed view outlives page turns, which each send willDisappear.
    }

    /// The view a Game key was pressed to, if it was; it lasts until the plugin restarts.
    #[must_use]
    pub fn game_key(&self, context: &str) -> Option<crate::keys::game::key::View> {
        self.game_keys.get(context).copied()
    }

    /// Steps a Game key to its next view, from `starting` if it was never pressed.
    pub fn cycle_game_key(
        &mut self,
        context: &str,
        starting: crate::keys::game::key::View,
    ) -> crate::keys::game::key::View {
        let view = self.game_key(context).unwrap_or(starting).next();
        self.game_keys.insert(context.to_owned(), view);
        view
    }

    /// The last critical edge, for the Ship dials' next gesture.
    pub fn sense_ship(&mut self, sense: crate::keys::instruments::ship_dial::Sense) {
        self.ship = sense;
    }

    #[must_use]
    pub fn ship(&self, context: &str) -> crate::keys::instruments::ship_dial::ShipDial {
        self.ships.get(context).copied().unwrap_or_default()
    }

    /// What the Flight Instruments dials need to know about the flight for the next gesture.
    /// When the CrimeStat last moved, for the Pilot dials' next gesture.
    pub fn sense_pilot(&mut self, sense: crate::keys::instruments::pilot::Sense) {
        self.pilot = sense;
    }

    #[must_use]
    pub fn pilot(&self, context: &str) -> crate::keys::instruments::pilot::PilotDial {
        self.pilots.get(context).copied().unwrap_or_default()
    }

    pub fn sense_flight(&mut self, sense: crate::keys::instruments::flight_dial::Sense) {
        self.flight = sense;
    }

    #[must_use]
    pub fn game(&self, context: &str) -> crate::keys::instruments::game_dial::GameDial {
        self.games.get(context).copied().unwrap_or_default()
    }

    #[must_use]
    pub fn flight(&self, context: &str) -> crate::keys::instruments::flight_dial::FlightDial {
        self.flights.get(context).copied().unwrap_or_default()
    }

    #[must_use]
    pub fn mission(&self, context: &str) -> crate::keys::instruments::mission::MissionDial {
        self.missions.get(context).copied().unwrap_or_default()
    }

    #[must_use]
    pub fn nav(&self, context: &str) -> crate::keys::instruments::navigation::NavDial {
        self.navs.get(context).copied().unwrap_or_default()
    }

    /// `apply_with` for a dial that reads no travel or location.
    pub fn apply(&mut self, context: &str, key: &KeyInstance, gesture: Gesture) -> Effect {
        let places = crate::keys::places::PlaceView::default();
        let input = crate::keys::instruments::navigation::NavInput {
            phase: &crate::keys::quantum_travel::Phase::NoData,
            places: &places,
            mission: &crate::keys::mission::MissionView::NoData,
            tap: None,
        };
        self.apply_with(context, key, gesture, &input)
    }

    pub fn apply_with(
        &mut self,
        context: &str,
        key: &KeyInstance,
        gesture: Gesture,
        input: &crate::keys::instruments::navigation::NavInput<'_>,
    ) -> Effect {
        match key.kind {
            ActionKind::EncoderInstruments => {
                let dial = self.flights.entry(context.to_owned()).or_default();
                let push_is_set = crate::press::PressSettings::from_settings(&key.settings)
                    .action()
                    != crate::press::PressAction::Nothing;
                let turn_is_set = crate::keys::instruments::turns(&key.settings);
                crate::keys::instruments::flight_dial::apply(
                    dial,
                    gesture,
                    &key.settings,
                    self.flight,
                    input.tap,
                    push_is_set,
                    turn_is_set,
                )
            }
            ActionKind::EncoderShip => {
                let dial = self.ships.entry(context.to_owned()).or_default();
                let push_is_set = crate::press::PressSettings::from_settings(&key.settings)
                    .action()
                    != crate::press::PressAction::Nothing;
                let turn_is_set = crate::keys::instruments::turns(&key.settings);
                crate::keys::instruments::ship_dial::apply(
                    dial,
                    gesture,
                    &key.settings,
                    self.ship,
                    input.tap,
                    push_is_set,
                    turn_is_set,
                )
            }
            ActionKind::EncoderMasterMode => master_mode(gesture),
            ActionKind::EncoderNavigation => {
                let dial = self.navs.entry(context.to_owned()).or_default();
                crate::keys::instruments::navigation::apply(dial, gesture, &key.settings, input)
            }
            ActionKind::Navigation => {
                let state = self.navs.entry(context.to_owned()).or_default();
                crate::keys::navigation::apply(state, gesture, &key.settings, input)
            }
            ActionKind::EncoderGame => {
                let dial = self.games.entry(context.to_owned()).or_default();
                crate::keys::instruments::game_dial::apply(
                    dial,
                    gesture,
                    &key.settings,
                    self.flight.tick,
                    input.tap,
                )
            }
            ActionKind::EncoderPilot => {
                let dial = self.pilots.entry(context.to_owned()).or_default();
                crate::keys::instruments::pilot::apply(
                    dial,
                    gesture,
                    &key.settings,
                    self.pilot,
                    input.tap,
                )
            }
            ActionKind::EncoderMission => {
                let dial = self.missions.entry(context.to_owned()).or_default();
                crate::keys::instruments::mission::apply(
                    dial,
                    gesture,
                    &key.settings,
                    input.mission,
                    input.tap,
                )
            }
            _ => Effect::Ignored(Ignored::Unconfigured),
        }
    }
}

/// Turn right for NAV, left for SCM; push or tap cycles.
fn master_mode(gesture: Gesture) -> Effect {
    use crate::keys::instruments::dials::{CYCLE_ACTION, NAV_ACTION, SCM_ACTION};
    match gesture {
        Gesture::Rotate(ticks) if ticks > 0 => Effect::Fire(NAV_ACTION),
        Gesture::Rotate(_) => Effect::Fire(SCM_ACTION),
        Gesture::Press | Gesture::Tap => Effect::Fire(CYCLE_ACTION),
        Gesture::LongTouch => Effect::Ignored(Ignored::NoMovement),
        Gesture::Release | Gesture::Hold => Effect::Ignored(Ignored::Release),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::{json, Value as Json};

    fn parse(raw: &str) -> Inbound {
        serde_json::from_str(raw).expect("a well-formed event")
    }

    fn rotate(ticks: i32) -> Inbound {
        parse(&format!(
            r#"{{"event":"dialRotate","action":"com.cloudimperiumgames.stardeck.encoder-instruments",
                "context":"ctx","device":"dev",
                "payload":{{"controller":"Encoder","settings":{{}},"ticks":{ticks},
                "pressed":false}}}}"#
        ))
    }

    fn touch(hold: bool) -> Inbound {
        parse(&format!(
            r#"{{"event":"touchTap","action":"com.cloudimperiumgames.stardeck.encoder-instruments",
                "context":"ctx","device":"dev",
                "payload":{{"controller":"Encoder","settings":{{}},"tapPos":[124,60],
                "hold":{hold}}}}}"#
        ))
    }

    fn dial(event: &str) -> Inbound {
        parse(&format!(
            r#"{{"event":"{event}","action":"com.cloudimperiumgames.stardeck.encoder-instruments",
                "context":"ctx","device":"dev",
                "payload":{{"controller":"Encoder","settings":{{}}}}}}"#
        ))
    }

    #[test]
    fn every_encoder_event_maps_to_a_gesture() {
        assert_eq!(gesture(&rotate(1)), Some(Gesture::Rotate(1)));
        assert_eq!(gesture(&rotate(-3)), Some(Gesture::Rotate(-3)));
        assert_eq!(gesture(&dial("dialDown")), Some(Gesture::Press));
        assert_eq!(gesture(&dial("dialUp")), Some(Gesture::Release));
        assert_eq!(gesture(&touch(false)), Some(Gesture::Tap));
        assert_eq!(gesture(&touch(true)), Some(Gesture::LongTouch));

        for event in [
            rotate(1),
            dial("dialDown"),
            dial("dialUp"),
            touch(false),
            touch(true),
        ] {
            assert!(is_encoder_event(&event));
        }
    }

    #[test]
    fn a_zero_tick_rotation_is_not_a_gesture_but_is_still_an_encoder_event() {
        assert_eq!(gesture(&rotate(0)), None);
        assert!(is_encoder_event(&rotate(0)));
    }

    #[test]
    fn a_keypad_event_is_not_an_encoder_gesture() {
        let key_down = parse(
            r#"{"event":"keyDown","action":"com.cloudimperiumgames.stardeck.trigger","context":"ctx",
                "device":"dev","payload":{"settings":{}}}"#,
        );
        assert_eq!(gesture(&key_down), None);
        assert!(!is_encoder_event(&key_down));
        assert!(!is_encoder_event(&parse(r#"{"event":"systemDidWakeUp"}"#)));
    }

    fn rotation(ticks: i32) -> DialRotatePayload {
        DialRotatePayload {
            controller: Some(sd_protocol::Controller::Encoder),
            coordinates: None,
            settings: Json::Null,
            ticks,
            pressed: false,
        }
    }

    #[test]
    fn the_rotation_delta_is_the_signed_tick_count() {
        assert_eq!(detents(&rotation(1)), Some(1));
        assert_eq!(
            detents(&rotation(-1)),
            Some(-1),
            "anticlockwise is negative"
        );
        assert_eq!(detents(&rotation(3)), Some(3));
        assert_eq!(detents(&rotation(-4)), Some(-4));
        assert_eq!(detents(&rotation(0)), None, "no movement is not a gesture");
    }

    #[test]
    fn the_rotation_gesture_carries_exactly_what_detents_read() {
        for ticks in [-12, -3, -1, 1, 2, 7] {
            assert_eq!(
                gesture(&rotate(ticks)),
                detents(&rotation(ticks)).map(Gesture::Rotate),
                "{ticks}"
            );
        }
        assert_eq!(
            gesture(&rotate(0)),
            detents(&rotation(0)).map(Gesture::Rotate)
        );
    }

    #[test]
    fn the_dial_coming_back_up_does_nothing() {
        let key = KeyInstance::new(crate::keys::ENCODER_MASTER_MODE, "DEVICE0", json!({}));
        let mut encoders = Encoders::default();
        assert_eq!(
            encoders.apply("ctx", &key, Gesture::Release),
            Effect::Ignored(Ignored::Release)
        );
    }

    #[test]
    fn a_key_that_is_not_a_dial_ignores_every_gesture() {
        let key = KeyInstance::new(crate::keys::GAUGE, "DEVICE0", json!({}));
        let mut encoders = Encoders::default();
        for gesture in [
            Gesture::Rotate(2),
            Gesture::Press,
            Gesture::Tap,
            Gesture::LongTouch,
        ] {
            assert_eq!(
                encoders.apply("ctx", &key, gesture),
                Effect::Ignored(Ignored::Unconfigured),
                "{gesture:?}"
            );
        }
    }

    #[test]
    fn the_master_mode_dial_turns_to_nav_or_scm_and_cycles_on_a_push() {
        let key = KeyInstance::new(crate::keys::ENCODER_MASTER_MODE, "DEVICE0", json!({}));
        let mut encoders = Encoders::default();
        let mut fire = |gesture| encoders.apply("ctx", &key, gesture);
        assert_eq!(
            fire(Gesture::Rotate(2)),
            Effect::Fire("v_master_mode_set_nav")
        );
        assert_eq!(
            fire(Gesture::Rotate(-1)),
            Effect::Fire("v_master_mode_set_scm")
        );
        assert_eq!(fire(Gesture::Press), Effect::Fire("v_master_mode_cycle"));
        assert_eq!(fire(Gesture::Tap), Effect::Fire("v_master_mode_cycle"));
    }
}
