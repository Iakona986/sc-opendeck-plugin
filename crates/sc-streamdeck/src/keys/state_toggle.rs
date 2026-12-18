//! The state-mirroring toggle: shows the bound field's state and fires the action that changes it.

use sc_field_catalog::{Access, FieldDef, Value, NO_DATA};
use sc_telemetry_proto::v1::TelemetryStreamResponse;
use sd_protocol::{ImageSource, Outbound};

use crate::keys::KeyInstance;
use crate::outbound::{DrainClass, KeyUpdate, COMPOSITED};
use crate::render::art;
use crate::render::gauge::keys as gauge_keys;
use crate::render::stale::Veil;
use crate::render::toggle::{keys as toggle_keys, Lit, Toggle, ToggleStyle, MOTION_STEPS};
use crate::render::trigger_face::PressEffect;
use crate::settings;
use crate::style::{self, Face, FaceKind};
use crate::tick::RenderContext;

pub const SLOT_UNKNOWN: u32 = 0;
pub const SLOT_OFF: u32 = 1;
pub const SLOT_ON: u32 = 2;
pub const SLOT_DEPLOYING: u32 = 3;
pub const SLOT_RETRACTING: u32 = 4;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Mirrored {
    Unknown,
    Off,
    On,
    Deploying,
    Retracting,
}

impl Mirrored {
    #[must_use]
    pub fn slot(self) -> u32 {
        match self {
            Mirrored::Unknown => SLOT_UNKNOWN,
            Mirrored::Off => SLOT_OFF,
            Mirrored::On => SLOT_ON,
            Mirrored::Deploying => SLOT_DEPLOYING,
            Mirrored::Retracting => SLOT_RETRACTING,
        }
    }

    #[must_use]
    pub fn as_str(self) -> &'static str {
        match self {
            Mirrored::Unknown => "unknown",
            Mirrored::Off => "off",
            Mirrored::On => "on",
            Mirrored::Deploying => "deploying",
            Mirrored::Retracting => "retracting",
        }
    }

    #[must_use]
    pub fn is_transient(self) -> bool {
        matches!(self, Mirrored::Deploying | Mirrored::Retracting)
    }

    #[must_use]
    pub fn of(value: Option<Value<'_>>, invert: bool) -> Self {
        let base = match value {
            None => Mirrored::Unknown,
            Some(Value::Bool(on)) => Mirrored::of_bool(on),
            Some(Value::Availability { enabled, .. }) => Mirrored::of_bool(enabled),
            Some(Value::Enum { name, .. }) => name.map_or(Mirrored::Unknown, Mirrored::of_enum),
            Some(_) => Mirrored::Unknown,
        };

        if invert {
            base.complement()
        } else {
            base
        }
    }

    fn of_bool(on: bool) -> Self {
        if on {
            Mirrored::On
        } else {
            Mirrored::Off
        }
    }

    fn of_enum(name: &str) -> Self {
        match name {
            "RETRACTED" => Mirrored::Off,
            "DEPLOYED" => Mirrored::On,
            "DEPLOYING" => Mirrored::Deploying,
            "RETRACTING" => Mirrored::Retracting,
            "OPENED" => Mirrored::On,
            "CLOSED" => Mirrored::Off,
            // `DoorLockState`: the action locks, so LOCKED is On. Opposite of OPENED; not a typo.
            "UNLOCKED" => Mirrored::Off,
            "LOCKED" => Mirrored::On,
            _ => Mirrored::Unknown,
        }
    }

    fn complement(self) -> Self {
        match self {
            Mirrored::Unknown => Mirrored::Unknown,
            Mirrored::Off => Mirrored::On,
            Mirrored::On => Mirrored::Off,
            Mirrored::Deploying => Mirrored::Retracting,
            Mirrored::Retracting => Mirrored::Deploying,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Press {
    Fire(&'static str),
    Swallow(Swallowed),
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Swallowed {
    Unknown,
    Transient,
    NotToggleable,
}

#[must_use]
pub fn state(def: &FieldDef, frame: Option<&TelemetryStreamResponse>) -> Mirrored {
    state_of(def, frame.and_then(|frame| def.read(frame)))
}

/// Whether an `Availability` field is in effect now; raw `active`, `invert` not applied.
#[must_use]
pub fn engaged(def: &FieldDef, frame: Option<&TelemetryStreamResponse>) -> Option<bool> {
    match frame.and_then(|frame| def.read(frame)) {
        Some(Value::Availability { active, .. }) => Some(active),
        _ => None,
    }
}

#[must_use]
pub fn press(def: &FieldDef, state: Mirrored) -> Press {
    match def.access {
        Access::ReadOnly => Press::Swallow(Swallowed::NotToggleable),
        Access::Toggle { action, .. } => match state {
            Mirrored::Off | Mirrored::On => Press::Fire(action),
            Mirrored::Unknown => Press::Swallow(Swallowed::Unknown),
            Mirrored::Deploying | Mirrored::Retracting => Press::Swallow(Swallowed::Transient),
        },
        Access::Cycle { forward, back } => match state {
            Mirrored::Off => Press::Fire(forward),
            Mirrored::On => Press::Fire(back),
            Mirrored::Unknown => Press::Swallow(Swallowed::Unknown),
            Mirrored::Deploying | Mirrored::Retracting => Press::Swallow(Swallowed::Transient),
        },
    }
}

/// How long a press waits for the game to flip the toggle, tracing the border, in ticks: three seconds.
pub const TRACE_WAIT_TICKS: u64 = 40;

/// A press that fired the toggle's action: when, and the state it found.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Fired {
    pub at: u64,
    pub before: Mirrored,
}

/// What the key shows, or `None` until a field is bound.
pub fn render(
    context: &str,
    key: &KeyInstance,
    ctx: &RenderContext<'_>,
    press: Option<u8>,
    fired: Option<Fired>,
    composited: impl FnOnce() -> bool,
    already_showing: impl FnOnce(&str) -> bool,
) -> Option<KeyUpdate> {
    let effect = PressEffect::from_settings(&key.settings);
    let press = press
        .filter(|_| !effect.uses_app_check())
        .map(|frame| (effect, frame));
    let Some(def) = settings::field_id(&key.settings).and_then(sc_field_catalog::field) else {
        return unbound(context, key, ctx, composited, already_showing);
    };
    let value = ctx.frame.and_then(|frame| def.read(frame));
    let state = state_of(def, value);

    let style = ToggleStyle::from_settings(&key.settings);
    let face = Face::from_settings(&key.settings, ctx.dead, FaceKind::Art);
    let veil = ctx.veil();
    let stale = veil.is_some();
    let waiting = fired.is_some_and(|fired| {
        fired.before == state && ctx.tick.saturating_sub(fired.at) < TRACE_WAIT_TICKS
    });
    let trace = style
        .trace
        .filter(|_| (state.is_transient() || waiting) && !stale);
    let animating = ((state.is_transient() && style.animates()) || trace.is_some()) && !stale;
    let custom = custom_image(&key.settings, state);
    if style.is_plain()
        && custom.is_none()
        && !face.needs_compositing()
        && !animating
        && !stale
        && press.is_none()
        && !ctx.must_draw
    {
        if let Some(path) = derived_path(def, state) {
            let digest = format!("{COMPOSITED}art:{path}");
            if already_showing(&digest) {
                return None;
            }
            return Some(KeyUpdate::new(
                DrainClass::Gauge,
                digest,
                vec![Outbound::set_image(context, ImageSource::Path(path))],
            ));
        }
        let mut commands = Vec::with_capacity(2);
        if composited() {
            commands.push(Outbound::set_image(context, ImageSource::Clear));
        }
        commands.push(Outbound::set_state(context, state.slot()));
        return Some(KeyUpdate::new(DrainClass::Gauge, state.as_str(), commands));
    }

    let label = style::text(&key.settings, gauge_keys::LABEL_TEXT).unwrap_or(def.label);
    let header = style::text(&key.settings, toggle_keys::HEADER_TEXT).unwrap_or(header_of(def.id));
    let positions = style::flag(&key.settings, toggle_keys::POS_SHOW, false).then(|| {
        (
            style::text(&key.settings, toggle_keys::POS_TOP).unwrap_or("ON"),
            style::text(&key.settings, toggle_keys::POS_BOTTOM).unwrap_or("OFF"),
        )
    });
    let word = word(value, state);
    #[allow(clippy::cast_possible_truncation)] // reduced modulo MOTION_STEPS first
    let step = if animating {
        (ctx.tick % u64::from(MOTION_STEPS)) as u8
    } else {
        0
    };
    let digest = format!(
        "{COMPOSITED}{}\u{1f}{word}\u{1f}{label}\u{1f}{header}\u{1f}{positions:?}\u{1f}{}\u{1f}{:x}\u{1f}{}\u{1f}{step}{}{}{}",
        state.as_str(),
        custom.unwrap_or(""),
        style::hash_of(&style),
        face.digest(),
        Veil::digest(veil),
        press.map_or_else(String::new, |(_, frame)| format!("~press{frame}")),
        if trace.is_some() { "~trace" } else { "" }
    );
    if already_showing(&digest) {
        return None;
    }

    let state_art = match custom {
        Some(path) => art::load_background(path),
        None => derived_path(def, state).and_then(|path| art::load(&path)),
    };
    let toggle = Toggle {
        header,
        positions,
        label,
        word: &word,
        lit: lit(state),
        style,
        face: &face,
        step,
        reverse: state == Mirrored::Retracting,
        veil,
        press,
        trace,
    };
    let image = toggle.compose(state_art.as_deref()).ok()?;
    Some(KeyUpdate::new(
        DrainClass::Gauge,
        digest,
        vec![Outbound::set_image(context, image)],
    ))
}

fn unbound(
    context: &str,
    key: &KeyInstance,
    ctx: &RenderContext<'_>,
    composited: impl FnOnce() -> bool,
    already_showing: impl FnOnce(&str) -> bool,
) -> Option<KeyUpdate> {
    if !(ctx.stale && ctx.live) {
        return composited().then(|| {
            KeyUpdate::new(
                DrainClass::Gauge,
                "unbound",
                vec![Outbound::set_image(context, ImageSource::Clear)],
            )
        });
    }
    let digest = format!("{COMPOSITED}unbound~stale");
    if already_showing(&digest) {
        return None;
    }
    let face = Face::from_settings(&key.settings, ctx.dead, FaceKind::Art);
    let placeholder = art::load(&format!("imgs/key/state-toggle-{SLOT_UNKNOWN}.png"));
    let image = Toggle {
        header: "",
        positions: None,
        label: "",
        word: "",
        lit: Lit::Unknown,
        style: ToggleStyle::from_settings(&key.settings),
        face: &face,
        step: 0,
        reverse: false,
        veil: Some(Veil::Stale),
        press: None,
        trace: None,
    }
    .compose(placeholder.as_deref())
    .ok()?;
    Some(KeyUpdate::new(
        DrainClass::Gauge,
        digest,
        vec![Outbound::set_image(context, image)],
    ))
}

/// The user's own .png for this state, picked in the Property Inspector.
fn custom_image(settings: &serde_json::Value, state: Mirrored) -> Option<&str> {
    let key = match state {
        Mirrored::On => toggle_keys::IMAGE_ON,
        Mirrored::Off => toggle_keys::IMAGE_OFF,
        Mirrored::Deploying | Mirrored::Retracting => toggle_keys::IMAGE_MOVING,
        Mirrored::Unknown => toggle_keys::IMAGE_UNKNOWN,
    };
    style::text(settings, key)
}

/// The bound action's art for this state, when `asset-art` drew one.
fn derived_path(def: &FieldDef, state: Mirrored) -> Option<String> {
    let path = format!("imgs/derived/{}_{}.png", def.id, state.as_str());
    art::load(&path).is_some().then_some(path)
}

fn state_of(def: &FieldDef, value: Option<Value<'_>>) -> Mirrored {
    let invert = matches!(def.access, Access::Toggle { invert: true, .. });
    Mirrored::of(value, invert)
}

fn word(value: Option<Value<'_>>, state: Mirrored) -> String {
    match (value, state) {
        (_, Mirrored::Unknown) => NO_DATA.to_owned(),
        (
            Some(Value::Enum {
                name: Some(name), ..
            }),
            _,
        ) => name.to_owned(),
        (_, Mirrored::On) => "ON".to_owned(),
        (_, Mirrored::Off) => "OFF".to_owned(),
        (_, other) => other.as_str().to_uppercase(),
    }
}

fn lit(state: Mirrored) -> Lit {
    match state {
        Mirrored::Unknown => Lit::Unknown,
        Mirrored::Off => Lit::Off,
        Mirrored::On => Lit::On,
        Mirrored::Deploying | Mirrored::Retracting => Lit::Moving,
    }
}

/// The system a toggle belongs to, as a Switch look's header.
#[must_use]
pub fn header_of(field: &str) -> &'static str {
    match field {
        "lights" | "light_amp" | "flight_light_amp" => "LTS",
        "gear" | "vtol" | "transformation" => "FLT",
        "doors_open" | "doors_lock" => "DOOR",
        "hud_adv_scm" | "hud_adv_nav" | "hud_labels" | "course_prediction" => "HUD",
        id if id.starts_with("ifcs_") => "IFCS",
        id if id.starts_with("pwr_") => "PWR",
        _ => "SYS",
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use sc_field_catalog::{field, Shape};
    use sc_telemetry_proto::v1::{
        vehicle_door_state::{DoorLockState, DoorOpenState},
        Availability, TurretFrame, VehicleComponentDeploymentState, VehicleDoorState,
        VehicleFlight, VehicleFlightSettings, VehicleFlightState, VehicleFrame, VehiclePowerState,
        VehicleState, WeaponsFrame, WeaponsSettings,
    };
    use serde_json::json;

    fn def(id: &str) -> &'static FieldDef {
        field(id).unwrap_or_else(|| panic!("`{id}` is in fields.toml"))
    }

    fn slot_of(id: &str, frame: &TelemetryStreamResponse) -> u32 {
        state(def(id), Some(frame)).slot()
    }

    fn vehicle(state: VehicleState) -> TelemetryStreamResponse {
        TelemetryStreamResponse {
            vehicle: Some(VehicleFrame { state: Some(state) }),
            ..TelemetryStreamResponse::default()
        }
    }

    fn doors(open: DoorOpenState, lock: DoorLockState) -> TelemetryStreamResponse {
        vehicle(VehicleState {
            doors: Some(VehicleDoorState {
                open_state: open as i32,
                lock_state: lock as i32,
            }),
            ..VehicleState::default()
        })
    }

    fn deployment(gear: VehicleComponentDeploymentState) -> TelemetryStreamResponse {
        deployment_ordinal(gear as i32)
    }

    fn deployment_ordinal(gear: i32) -> TelemetryStreamResponse {
        vehicle(VehicleState {
            flight: Some(VehicleFlight {
                state: Some(VehicleFlightState {
                    gear: Some(gear),
                    ..VehicleFlightState::default()
                }),
                ..VehicleFlight::default()
            }),
            ..VehicleState::default()
        })
    }

    fn flight_settings(settings: VehicleFlightSettings) -> TelemetryStreamResponse {
        vehicle(VehicleState {
            flight: Some(VehicleFlight {
                settings: Some(settings),
                ..VehicleFlight::default()
            }),
            ..VehicleState::default()
        })
    }

    fn coupled(enabled: bool, active: bool) -> TelemetryStreamResponse {
        flight_settings(VehicleFlightSettings {
            ifcs_coupled: Some(Availability { enabled, active }),
            ..VehicleFlightSettings::default()
        })
    }

    #[test]
    fn the_five_slots_are_the_manifest_order() {
        assert_eq!(
            [
                SLOT_UNKNOWN,
                SLOT_OFF,
                SLOT_ON,
                SLOT_DEPLOYING,
                SLOT_RETRACTING
            ],
            [0, 1, 2, 3, 4]
        );
    }

    #[test]
    fn deployment_transposes_deploying_and_deployed() {
        use VehicleComponentDeploymentState as D;
        let expected = [
            (D::Unspecified, SLOT_UNKNOWN),
            (D::Retracted, SLOT_OFF),
            (D::Deploying, SLOT_DEPLOYING),
            (D::Deployed, SLOT_ON),
            (D::Retracting, SLOT_RETRACTING),
        ];
        for (value, want) in expected {
            assert_eq!(
                slot_of("gear", &deployment(value)),
                want,
                "{} (ordinal {}) landed on the wrong slot",
                value.as_str_name(),
                value as i32
            );
        }

        assert_eq!(
            def("gear").states().map(<[_]>::len),
            Some(5),
            "the deployment enum has five members"
        );
    }

    #[test]
    fn every_deployment_field_shares_the_mapping() {
        for id in ["gear", "vtol", "transformation"] {
            assert_eq!(def(id).shape, def("gear").shape, "`{id}`");
        }
    }

    #[test]
    fn a_door_that_is_open_is_on_and_a_door_that_is_locked_is_on() {
        let open_unlocked = doors(DoorOpenState::Opened, DoorLockState::Unlocked);
        assert_eq!(slot_of("doors_open", &open_unlocked), SLOT_ON);
        assert_eq!(slot_of("doors_lock", &open_unlocked), SLOT_OFF);

        let closed_locked = doors(DoorOpenState::Closed, DoorLockState::Locked);
        assert_eq!(slot_of("doors_open", &closed_locked), SLOT_OFF);
        assert_eq!(slot_of("doors_lock", &closed_locked), SLOT_ON);
    }

    #[test]
    fn the_two_door_enums_map_differently_despite_identical_shape() {
        let open = def("doors_open").states().expect("an enum");
        let lock = def("doors_lock").states().expect("an enum");
        assert_eq!(
            open.iter().map(|s| s.ordinal).collect::<Vec<_>>(),
            lock.iter().map(|s| s.ordinal).collect::<Vec<_>>(),
            "the two enums have the same ordinals, which is exactly why this test exists"
        );

        let ordinal_1 = doors(DoorOpenState::Opened, DoorLockState::Unlocked);
        assert_eq!(slot_of("doors_open", &ordinal_1), SLOT_ON);
        assert_eq!(slot_of("doors_lock", &ordinal_1), SLOT_OFF);

        let ordinal_2 = doors(DoorOpenState::Closed, DoorLockState::Locked);
        assert_eq!(
            slot_of("doors_open", &ordinal_2),
            SLOT_OFF,
            "CLOSED = 2 must land on slot 1"
        );
        assert_eq!(
            slot_of("doors_lock", &ordinal_2),
            SLOT_ON,
            "LOCKED = 2 must land on slot 2"
        );
    }

    #[test]
    fn unspecified_doors_are_unknown_in_both_enums() {
        let unset = doors(DoorOpenState::Unspecified, DoorLockState::Unspecified);
        assert_eq!(slot_of("doors_open", &unset), SLOT_UNKNOWN);
        assert_eq!(slot_of("doors_lock", &unset), SLOT_UNKNOWN);
    }

    #[test]
    fn availability_is_off_or_on_and_only_an_absent_section_is_unknown() {
        assert_eq!(slot_of("ifcs_g_safe", &g_safe(false, false)), SLOT_OFF);
        assert_eq!(slot_of("ifcs_g_safe", &g_safe(false, true)), SLOT_OFF);
        assert_eq!(slot_of("ifcs_g_safe", &g_safe(true, false)), SLOT_ON);
        assert_eq!(slot_of("ifcs_g_safe", &g_safe(true, true)), SLOT_ON);

        let no_settings = flight_settings(VehicleFlightSettings::default());
        assert_eq!(slot_of("ifcs_g_safe", &no_settings), SLOT_UNKNOWN);
        assert_eq!(
            slot_of("ifcs_g_safe", &TelemetryStreamResponse::default()),
            SLOT_UNKNOWN,
            "no frame at all is no data either"
        );
    }

    #[test]
    fn enabled_is_the_pilots_setting_not_whether_it_is_installed() {
        let g_safe_def = def("ifcs_g_safe");
        let action = "v_ifcs_toggle_gforce_safety";

        for active in [false, true] {
            let state = state(g_safe_def, Some(&g_safe(false, active)));
            assert_eq!(state, Mirrored::Off, "enabled=false, active={active}");
            assert_eq!(press(g_safe_def, state), Press::Fire(action));
        }

        for active in [false, true] {
            let state = state(g_safe_def, Some(&g_safe(true, active)));
            assert_eq!(state, Mirrored::On, "enabled=true, active={active}");
            assert_eq!(press(g_safe_def, state), Press::Fire(action));
        }
    }

    #[test]
    fn active_is_kept_for_the_engaged_badge_and_kept_out_of_the_slot() {
        let g_safe_def = def("ifcs_g_safe");
        assert_eq!(engaged(g_safe_def, Some(&g_safe(true, false))), Some(false));
        assert_eq!(engaged(g_safe_def, Some(&g_safe(true, true))), Some(true));
        assert_eq!(engaged(g_safe_def, Some(&g_safe(false, true))), Some(true));

        assert_eq!(engaged(g_safe_def, None), None);
        assert_eq!(
            engaged(
                g_safe_def,
                Some(&flight_settings(VehicleFlightSettings::default()))
            ),
            None
        );
        assert_eq!(
            engaged(
                def("gear"),
                Some(&deployment(VehicleComponentDeploymentState::Deployed))
            ),
            None
        );
    }

    fn g_safe(enabled: bool, active: bool) -> TelemetryStreamResponse {
        flight_settings(VehicleFlightSettings {
            ifcs_g_safe: Some(Availability { enabled, active }),
            ..VehicleFlightSettings::default()
        })
    }

    #[test]
    fn a_plain_bool_is_off_or_on_and_absent_is_unknown() {
        let lights_on = vehicle(VehicleState {
            lights_enabled: true,
            ..VehicleState::default()
        });
        assert_eq!(slot_of("lights", &lights_on), SLOT_ON);

        let lights_off = vehicle(VehicleState::default());
        assert_eq!(slot_of("lights", &lights_off), SLOT_OFF);

        assert_eq!(
            slot_of("lights", &TelemetryStreamResponse::default()),
            SLOT_UNKNOWN
        );
    }

    #[test]
    fn the_power_bools_mirror_their_own_member() {
        let power = vehicle(VehicleState {
            power: Some(VehiclePowerState {
                shield_generators: true,
                engines: true,
                ..VehiclePowerState::default()
            }),
            ..VehicleState::default()
        });
        assert_eq!(slot_of("pwr_shields", &power), SLOT_ON);
        assert_eq!(slot_of("pwr_engines", &power), SLOT_ON);
        assert_eq!(slot_of("pwr_weapons", &power), SLOT_OFF);
    }

    #[test]
    fn light_amp_mirrors_whichever_seat_the_player_is_in() {
        let mut in_turret = flight_settings(VehicleFlightSettings {
            flight_light_amplification: true,
            ..VehicleFlightSettings::default()
        });
        in_turret.turret = Some(TurretFrame {
            light_amplification: false,
        });
        assert_eq!(slot_of("light_amp", &in_turret), SLOT_OFF);

        let in_cockpit = flight_settings(VehicleFlightSettings {
            flight_light_amplification: true,
            ..VehicleFlightSettings::default()
        });
        assert_eq!(slot_of("light_amp", &in_cockpit), SLOT_ON);

        assert_eq!(
            slot_of("light_amp", &TelemetryStreamResponse::default()),
            SLOT_UNKNOWN,
            "no seat data is unknown, never off"
        );
    }

    #[test]
    fn invert_applies_to_the_value_and_only_ifcs_coupled_and_wpn_gimbal_carry_it() {
        assert!(matches!(
            def("ifcs_coupled").access,
            Access::Toggle { invert: true, .. }
        ));
        assert_eq!(slot_of("ifcs_coupled", &coupled(true, true)), SLOT_OFF);
        assert_eq!(slot_of("ifcs_coupled", &coupled(true, false)), SLOT_OFF);
        assert_eq!(slot_of("ifcs_coupled", &coupled(false, false)), SLOT_ON);
        assert_eq!(slot_of("ifcs_coupled", &coupled(false, true)), SLOT_ON);

        assert_eq!(
            slot_of(
                "ifcs_coupled",
                &flight_settings(VehicleFlightSettings::default())
            ),
            SLOT_UNKNOWN
        );
        assert_eq!(
            slot_of("ifcs_coupled", &TelemetryStreamResponse::default()),
            SLOT_UNKNOWN
        );

        for def in sc_field_catalog::FIELDS {
            if let Access::Toggle { action, invert } = def.access {
                assert_eq!(
                    invert,
                    matches!(def.id, "ifcs_coupled" | "wpn_gimbal"),
                    "`{}` (action `{action}`) has an unexpected `invert`",
                    def.id
                );
            }
        }
    }

    fn avail(on: bool) -> Option<Availability> {
        Some(Availability {
            enabled: on,
            active: on,
        })
    }

    fn weapons(settings: WeaponsSettings) -> TelemetryStreamResponse {
        TelemetryStreamResponse {
            weapons: Some(WeaponsFrame {
                settings: Some(settings),
                ..WeaponsFrame::default()
            }),
            ..TelemetryStreamResponse::default()
        }
    }

    #[test]
    fn ifcs_cruise_toggles_throttle_swap() {
        assert!(matches!(
            def("ifcs_cruise").access,
            Access::Toggle {
                action: "v_ifcs_throttle_swap_mode",
                invert: false
            }
        ));
        let cruise = |on| {
            flight_settings(VehicleFlightSettings {
                ifcs_cruise_mode: avail(on),
                ..VehicleFlightSettings::default()
            })
        };
        assert_eq!(slot_of("ifcs_cruise", &cruise(true)), SLOT_ON);
        assert_eq!(slot_of("ifcs_cruise", &cruise(false)), SLOT_OFF);
        assert_eq!(
            slot_of("ifcs_cruise", &TelemetryStreamResponse::default()),
            SLOT_UNKNOWN
        );
    }

    #[test]
    fn ifcs_core_command_stability_gravity_wind_limiter_toggle() {
        let cases = [
            ("ifcs_core", "v_ifcs_core_toggle"),
            ("ifcs_command_behaviour", "v_ifcs_command_toggle"),
            ("ifcs_stability", "v_ifcs_stability_toggle"),
            ("ifcs_gravity_comp", "v_ifcs_gravity_compensation_toggle"),
            ("ifcs_wind_comp", "v_ifcs_wind_compensation_toggle"),
            ("ifcs_speed_limiter", "v_ifcs_speed_limiter_toggle"),
        ];
        for (id, expected) in cases {
            assert!(
                matches!(def(id).access, Access::Toggle { action, invert: false } if action == expected),
                "`{id}` should toggle `{expected}`"
            );
        }
        let on = flight_settings(VehicleFlightSettings {
            ifcs_core: avail(true),
            ifcs_command_behaviour: avail(true),
            ifcs_stability: avail(true),
            ifcs_gravity_compensation: avail(true),
            ifcs_wind_compensation: avail(true),
            ifcs_speed_limiter: avail(true),
            ..VehicleFlightSettings::default()
        });
        for (id, _) in cases {
            assert_eq!(slot_of(id, &on), SLOT_ON, "`{id}`");
            assert_eq!(
                slot_of(id, &flight_settings(VehicleFlightSettings::default())),
                SLOT_UNKNOWN,
                "`{id}`"
            );
        }
    }

    #[test]
    fn weapons_settings_fields_resolve() {
        let all_on = weapons(WeaponsSettings {
            staggered_fire: true,
            precision_lines: true,
            use_single_pips: true,
            use_lag_pips: true,
            use_fading_pips: true,
            magnified_ui: true,
            gimbals_locked: false,
            ..WeaponsSettings::default()
        });
        let all_off = weapons(WeaponsSettings {
            gimbals_locked: true,
            ..WeaponsSettings::default()
        });
        for id in [
            "wpn_gimbal",
            "wpn_stagger",
            "wpn_prec_lines",
            "wpn_single_pip",
            "wpn_lag_pip",
            "wpn_pip_fade",
            "wpn_magnified",
        ] {
            assert_eq!(slot_of(id, &all_on), SLOT_ON, "`{id}`");
            assert_eq!(slot_of(id, &all_off), SLOT_OFF, "`{id}`");
            assert_eq!(
                slot_of(id, &TelemetryStreamResponse::default()),
                SLOT_UNKNOWN,
                "`{id}`"
            );
        }
    }

    #[test]
    fn wpn_gimbal_is_on_when_unlocked() {
        let gimbals = |locked| {
            weapons(WeaponsSettings {
                gimbals_locked: locked,
                ..WeaponsSettings::default()
            })
        };
        assert_eq!(slot_of("wpn_gimbal", &gimbals(false)), SLOT_ON);
        assert_eq!(slot_of("wpn_gimbal", &gimbals(true)), SLOT_OFF);
    }

    #[test]
    fn inverting_never_touches_the_slot_index() {
        assert_eq!(Mirrored::of(None, true), Mirrored::Unknown);
        assert_eq!(
            Mirrored::of(
                Some(Value::Availability {
                    enabled: false,
                    active: true
                }),
                true
            ),
            Mirrored::On
        );
        assert_eq!(
            Mirrored::of(
                Some(Value::Enum {
                    ordinal: 2,
                    name: Some("DEPLOYING")
                }),
                true
            ),
            Mirrored::Retracting,
            "an inverted reading of 'moving towards engaged' is 'moving towards disengaged'"
        );
    }

    #[test]
    fn a_press_in_a_known_state_fires_the_bound_action() {
        let gear = def("gear");
        assert_eq!(
            press(gear, Mirrored::Off),
            Press::Fire("v_toggle_landing_system")
        );
        assert_eq!(
            press(gear, Mirrored::On),
            Press::Fire("v_toggle_landing_system")
        );
    }

    #[test]
    fn a_press_mid_travel_is_swallowed() {
        let gear = def("gear");
        for state in [Mirrored::Deploying, Mirrored::Retracting] {
            assert_eq!(
                press(gear, state),
                Press::Swallow(Swallowed::Transient),
                "{state:?}"
            );
        }
    }

    #[test]
    fn a_press_in_the_unknown_state_is_swallowed_and_never_treated_as_off() {
        assert_eq!(
            press(def("gear"), Mirrored::Unknown),
            Press::Swallow(Swallowed::Unknown)
        );
        assert_eq!(
            press(def("ifcs_coupled"), Mirrored::Unknown),
            Press::Swallow(Swallowed::Unknown)
        );

        let unspecified = deployment(VehicleComponentDeploymentState::Unspecified);
        let state = state(def("gear"), Some(&unspecified));
        assert_eq!(state, Mirrored::Unknown);
        assert_eq!(
            press(def("gear"), state),
            Press::Swallow(Swallowed::Unknown)
        );
    }

    #[test]
    fn an_ordinal_this_build_predates_is_unknown_and_swallows() {
        let future = deployment_ordinal(9);
        let state = state(def("gear"), Some(&future));
        assert_eq!(state, Mirrored::Unknown);
        assert_eq!(
            press(def("gear"), state),
            Press::Swallow(Swallowed::Unknown)
        );
    }

    #[test]
    fn a_cycle_field_picks_its_direction_from_the_state() {
        let transformation = def("transformation");
        assert!(matches!(transformation.access, Access::Cycle { .. }));
        assert_eq!(
            press(transformation, Mirrored::Off),
            Press::Fire("v_transform_deploy")
        );
        assert_eq!(
            press(transformation, Mirrored::On),
            Press::Fire("v_transform_retract")
        );
        assert_eq!(
            press(transformation, Mirrored::Deploying),
            Press::Swallow(Swallowed::Transient),
            "a cycle key mid-travel must not be told to reverse"
        );
    }

    #[test]
    fn a_read_only_field_has_nothing_to_press() {
        let read_only = def("pwr_coolers");
        assert_eq!(read_only.access, Access::ReadOnly);
        assert_eq!(
            press(read_only, Mirrored::On),
            Press::Swallow(Swallowed::NotToggleable)
        );
    }

    #[test]
    fn a_field_that_is_not_a_toggle_shape_reads_as_unknown() {
        let altitude = def("alt");
        assert!(matches!(altitude.shape, Shape::F32));
        assert_eq!(
            Mirrored::of(Some(Value::F32(1417.0)), false),
            Mirrored::Unknown
        );
        assert_eq!(
            Mirrored::of(Some(Value::Str("Aurora MR")), false),
            Mirrored::Unknown
        );

        assert_eq!(
            press(altitude, Mirrored::Unknown),
            Press::Swallow(Swallowed::NotToggleable)
        );
        assert_eq!(
            press(def("gear"), Mirrored::Unknown),
            Press::Swallow(Swallowed::Unknown)
        );
    }

    fn toggle_key(field_id: &str) -> KeyInstance {
        KeyInstance::new(
            crate::keys::STATE_TOGGLE,
            "DEVICE0",
            json!({ "field_id": field_id }),
        )
    }

    fn context_for(frame: &TelemetryStreamResponse) -> RenderContext<'_> {
        RenderContext {
            frame: Some(frame),
            phase: crate::tick::FlashPhase::at(0),
            stale: false,
            live: true,
            dead: false,
            tick: 0,
            must_draw: false,
        }
    }

    #[test]
    fn the_border_traces_from_a_press_until_the_game_flips_the_toggle() {
        let _art = art::exclusive();
        let key = toggle_key("gear");
        let down = deployment(VehicleComponentDeploymentState::Deployed);
        let up = deployment(VehicleComponentDeploymentState::Retracted);
        let fired = Some(Fired {
            at: 0,
            before: Mirrored::On,
        });
        let traced = |frame: &TelemetryStreamResponse, tick: u64, key: &KeyInstance| {
            let ctx = RenderContext {
                tick,
                ..context_for(frame)
            };
            render("key-1", key, &ctx, None, fired, || false, |_| false)
                .expect("a configured key paints")
                .digest
                .ends_with("~trace")
        };
        assert!(traced(&down, 5, &key), "waiting for the game");
        assert!(!traced(&up, 5, &key), "the game flipped it");
        assert!(!traced(&down, TRACE_WAIT_TICKS, &key), "gave up waiting");
        let moving = deployment(VehicleComponentDeploymentState::Retracting);
        assert!(traced(&moving, 500, &key), "the game reports it moving");
        let off = KeyInstance::new(
            crate::keys::STATE_TOGGLE,
            "DEVICE0",
            json!({ "field_id": "gear", "trace": false }),
        );
        assert!(!traced(&down, 5, &off));
    }

    #[test]
    fn a_render_is_one_set_state_on_the_gauge_class() {
        let _art = art::exclusive();
        let frame = deployment(VehicleComponentDeploymentState::Deployed);
        let update = render(
            "key-1",
            &toggle_key("gear"),
            &context_for(&frame),
            None,
            None,
            || false,
            |_| false,
        )
        .expect("a configured key paints");

        assert_eq!(update.class, DrainClass::Gauge);
        assert_eq!(update.digest, "on");
        assert_eq!(
            update.commands,
            vec![Outbound::set_state("key-1", SLOT_ON)],
            "with no derived art on disk, a plain key falls back to the manifest slot"
        );
    }

    #[test]
    fn a_plain_key_shows_the_derived_art_for_its_state_by_path() {
        let art = art::exclusive();
        art.plant("imgs/derived/gear_on.png");
        let frame = deployment(VehicleComponentDeploymentState::Deployed);
        let key = toggle_key("gear");
        let ctx = context_for(&frame);

        let update = render("key-1", &key, &ctx, None, None, || false, |_| false).expect("paints");
        assert_eq!(
            update.digest,
            format!("{COMPOSITED}art:imgs/derived/gear_on.png")
        );
        assert_eq!(
            update.commands,
            vec![Outbound::set_image(
                "key-1",
                ImageSource::Path("imgs/derived/gear_on.png".to_owned())
            )]
        );
        let digest = update.digest;
        assert!(render(
            "key-1",
            &key,
            &ctx,
            None,
            None,
            || true,
            |shown| shown == digest
        )
        .is_none());

        let moving = deployment(VehicleComponentDeploymentState::Retracting);
        let fallback = render(
            "key-1",
            &key,
            &context_for(&moving),
            None,
            None,
            || true,
            |_| false,
        )
        .expect("paints");
        assert!(
            matches!(&fallback.commands[..], [Outbound::SetImage { .. }]),
            "a state with no derived art still animates over the slot art"
        );
    }

    #[test]
    fn a_custom_image_replaces_only_its_own_state() {
        let art = art::exclusive();
        art.plant("imgs/custom/down.png");
        art.plant("imgs/derived/gear_off.png");
        let key = KeyInstance::new(
            crate::keys::STATE_TOGGLE,
            "DEVICE0",
            json!({ "field_id": "gear", "image_on": "imgs/custom/down.png" }),
        );

        let on = deployment(VehicleComponentDeploymentState::Deployed);
        let update = render(
            "key-1",
            &key,
            &context_for(&on),
            None,
            None,
            || false,
            |_| false,
        )
        .expect("paints");
        assert!(update.digest.starts_with(COMPOSITED), "{}", update.digest);
        assert!(
            update.digest.contains("imgs/custom/down.png"),
            "{}",
            update.digest
        );
        assert!(matches!(&update.commands[..], [Outbound::SetImage { .. }]));

        let off = deployment(VehicleComponentDeploymentState::Retracted);
        let update = render(
            "key-1",
            &key,
            &context_for(&off),
            None,
            None,
            || true,
            |_| false,
        )
        .expect("paints");
        assert_eq!(
            update.digest,
            format!("{COMPOSITED}art:imgs/derived/gear_off.png")
        );
    }

    #[test]
    fn a_press_effect_composites_while_it_plays_then_hands_back() {
        let _art = art::exclusive();
        let frame = deployment(VehicleComponentDeploymentState::Deployed);
        let key = KeyInstance::new(
            crate::keys::STATE_TOGGLE,
            "DEVICE0",
            json!({ "field_id": "gear", "press_effect": "ripple" }),
        );
        let ctx = context_for(&frame);
        let first =
            render("key-1", &key, &ctx, Some(0), None, || false, |_| false).expect("paints");
        let later = render("key-1", &key, &ctx, Some(4), None, || true, |_| false).expect("paints");
        assert!(first.digest.ends_with("~press0"), "{}", first.digest);
        assert_ne!(first.digest, later.digest, "the effect moves");
        assert!(matches!(&first.commands[..], [Outbound::SetImage { .. }]));
        let rest = render("key-1", &key, &ctx, None, None, || true, |_| false).expect("paints");
        assert_eq!(
            rest.commands,
            vec![
                Outbound::set_image("key-1", ImageSource::Clear),
                Outbound::set_state("key-1", SLOT_ON)
            ]
        );
    }

    #[test]
    fn the_app_check_draws_nothing_of_its_own() {
        let _art = art::exclusive();
        let frame = deployment(VehicleComponentDeploymentState::Deployed);
        let key = KeyInstance::new(
            crate::keys::STATE_TOGGLE,
            "DEVICE0",
            json!({ "field_id": "gear", "press_effect": "check" }),
        );
        let update = render(
            "key-1",
            &key,
            &context_for(&frame),
            Some(0),
            None,
            || false,
            |_| false,
        )
        .expect("paints");
        assert_eq!(update.commands, vec![Outbound::set_state("key-1", SLOT_ON)]);
    }

    #[test]
    fn an_unconfigured_key_paints_nothing() {
        let frame = deployment(VehicleComponentDeploymentState::Deployed);
        let ctx = context_for(&frame);

        let blank = KeyInstance::new(crate::keys::STATE_TOGGLE, "DEVICE0", json!({}));
        assert!(render("key-1", &blank, &ctx, None, None, || false, |_| false).is_none());

        let unknown_field = toggle_key("a_field_that_does_not_exist");
        assert!(render(
            "key-1",
            &unknown_field,
            &ctx,
            None,
            None,
            || false,
            |_| false
        )
        .is_none());
    }

    #[test]
    fn no_frame_at_all_renders_the_unknown_slot() {
        let _art = art::exclusive();
        let ctx = RenderContext {
            frame: None,
            phase: crate::tick::FlashPhase::at(0),
            stale: false,
            live: true,
            dead: false,
            tick: 0,
            must_draw: false,
        };
        let update = render(
            "key-1",
            &toggle_key("gear"),
            &ctx,
            None,
            None,
            || false,
            |_| false,
        )
        .expect("a configured key paints");
        assert_eq!(update.digest, "unknown");
        assert_eq!(update.commands, vec![Outbound::set_state("key-1", 0)]);
    }

    #[test]
    fn the_digest_names_the_slot_it_paints() {
        for (state, slot) in [
            (Mirrored::Unknown, SLOT_UNKNOWN),
            (Mirrored::Off, SLOT_OFF),
            (Mirrored::On, SLOT_ON),
            (Mirrored::Deploying, SLOT_DEPLOYING),
            (Mirrored::Retracting, SLOT_RETRACTING),
        ] {
            assert_eq!(state.slot(), slot);
            assert!(!state.as_str().is_empty());
        }
        assert_eq!(
            [
                Mirrored::Unknown,
                Mirrored::Off,
                Mirrored::On,
                Mirrored::Deploying,
                Mirrored::Retracting
            ]
            .map(Mirrored::as_str),
            ["unknown", "off", "on", "deploying", "retracting"]
        );
    }

    #[test]
    fn only_the_transients_are_transient() {
        assert!(Mirrored::Deploying.is_transient());
        assert!(Mirrored::Retracting.is_transient());
        for settled in [Mirrored::Unknown, Mirrored::Off, Mirrored::On] {
            assert!(!settled.is_transient(), "{settled:?}");
        }
    }

    #[test]
    fn a_styled_toggle_composites_and_a_plain_one_restores_its_art_first() {
        let _art = art::exclusive();
        let frame = deployment(VehicleComponentDeploymentState::Deploying);
        let styled = KeyInstance::new(
            crate::keys::STATE_TOGGLE,
            "DEVICE0",
            json!({ "field_id": "gear", "toggle_style": "outline" }),
        );
        let update = render(
            "key-1",
            &styled,
            &context_for(&frame),
            None,
            None,
            || false,
            |_| false,
        )
        .expect("a configured key paints");
        assert!(update.digest.starts_with(COMPOSITED), "{:?}", update.digest);
        assert!(
            update.digest.contains("DEPLOYING"),
            "the state word is the enum member"
        );
        assert!(matches!(&update.commands[..], [Outbound::SetImage { .. }]));

        let plain = KeyInstance::new(
            crate::keys::STATE_TOGGLE,
            "DEVICE0",
            json!({ "field_id": "gear", "transient_motion": "steady", "trace": false }),
        );
        let update = render(
            "key-1",
            &plain,
            &context_for(&frame),
            None,
            None,
            || true,
            |_| false,
        )
        .expect("a configured key paints");
        assert_eq!(
            update.commands,
            vec![
                Outbound::set_image("key-1", ImageSource::Clear),
                Outbound::set_state("key-1", SLOT_DEPLOYING),
            ]
        );
    }

    #[test]
    fn a_plain_key_animates_while_moving_and_settles_back_to_its_art() {
        let _art = art::exclusive();
        let moving = deployment(VehicleComponentDeploymentState::Deploying);
        let digests: std::collections::BTreeSet<String> = (0..u64::from(MOTION_STEPS))
            .map(|tick| {
                let ctx = RenderContext {
                    tick,
                    ..context_for(&moving)
                };
                let update = render(
                    "key-1",
                    &toggle_key("gear"),
                    &ctx,
                    None,
                    None,
                    || false,
                    |_| false,
                )
                .expect("a configured key paints");
                assert!(matches!(&update.commands[..], [Outbound::SetImage { .. }]));
                update.digest
            })
            .collect();
        assert_eq!(
            digests.len(),
            usize::from(MOTION_STEPS),
            "every step of the animation is its own frame"
        );

        let settled = deployment(VehicleComponentDeploymentState::Deployed);
        let update = render(
            "key-1",
            &toggle_key("gear"),
            &context_for(&settled),
            None,
            None,
            || true,
            |_| false,
        )
        .expect("a configured key paints");
        assert_eq!(
            update.commands,
            vec![
                Outbound::set_image("key-1", ImageSource::Clear),
                Outbound::set_state("key-1", SLOT_ON),
            ]
        );
    }

    #[test]
    fn an_unconfigured_toggle_goes_stale_and_comes_back() {
        let frame = deployment(VehicleComponentDeploymentState::Deployed);
        let blank = KeyInstance::new(crate::keys::STATE_TOGGLE, "DEVICE0", json!({}));
        let stale = RenderContext {
            stale: true,
            ..context_for(&frame)
        };
        let update = render("key-1", &blank, &stale, None, None, || false, |_| false)
            .expect("a stale stream marks even an unbound key");
        assert!(update.digest.ends_with("~stale"));
        assert!(matches!(&update.commands[..], [Outbound::SetImage { .. }]));

        let update = render(
            "key-1",
            &blank,
            &context_for(&frame),
            None,
            None,
            || true,
            |_| false,
        )
        .expect("restored");
        assert_eq!(
            update.commands,
            vec![Outbound::set_image("key-1", ImageSource::Clear)]
        );
        assert!(render(
            "key-1",
            &blank,
            &context_for(&frame),
            None,
            None,
            || false,
            |_| false
        )
        .is_none());
    }

    #[test]
    fn a_death_composites_even_an_unstyled_toggle() {
        let _art = art::exclusive();
        let frame = deployment(VehicleComponentDeploymentState::Deployed);
        let dead = RenderContext {
            dead: true,
            ..context_for(&frame)
        };
        let update = render(
            "key-1",
            &toggle_key("gear"),
            &dead,
            None,
            None,
            || false,
            |_| false,
        )
        .expect("a configured key paints");
        assert!(update.digest.starts_with(COMPOSITED));

        let opted_out = KeyInstance::new(
            crate::keys::STATE_TOGGLE,
            "DEVICE0",
            json!({ "field_id": "gear", "dead_tint": false }),
        );
        let update = render("key-1", &opted_out, &dead, None, None, || false, |_| false)
            .expect("a configured key paints");
        assert_eq!(update.digest, "on");
    }
}
