//! The Boost key: one display-only key following the boost cycle, with a label and colour per phase.

use sc_field_catalog::{Value, NO_DATA};
use sc_telemetry_proto::v1::TelemetryStreamResponse;
use serde_json::Value as Json;

use crate::keys::KeyInstance;
use crate::outbound::{DrainClass, KeyUpdate};
use crate::render::art;
use crate::render::gauge::{self, Band, Gauge, GaugeStyle, Layout, Visual};
use crate::render::Layer;
use crate::style::{self, Face, FaceKind, Rgb, Role, Shade};
use crate::tick::RenderContext;

pub mod keys {
    pub const IDLE_LABEL: &str = "idle_label";
    pub const SPOOL_LABEL: &str = "spool_label";
    pub const ACTIVE_LABEL: &str = "active_label";
    pub const CRITICAL_LABEL: &str = "critical_label";
    pub const IDLE_COLOR: &str = "idle_color";
    pub const SPOOL_COLOR: &str = "spool_color";
    pub const ACTIVE_COLOR: &str = "active_color";
    pub const CRITICAL_COLOR: &str = "critical_color";
    pub const SWITCH_AT: &str = "switch_at";
    pub const IDLE_SHOW: &str = "idle_show";
    pub const CRITICAL_EFFECT: &str = "critical_effect";
    pub const PERCENT: &str = "percent";
    pub const RECHARGE_LABEL: &str = "recharge_label";
    pub const RECHARGE_COLOR: &str = "recharge_color";
    pub const RECHARGE_EFFECT: &str = "recharge_effect";
    pub const CRITICAL_AT_REST: &str = "critical_at_rest";
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Phase {
    NoData,
    Idle,
    Spooling,
    Active,
    Critical,
    Recharging,
}

impl Phase {
    fn as_str(self) -> &'static str {
        match self {
            Phase::NoData => "none",
            Phase::Idle => "idle",
            Phase::Spooling => "spool",
            Phase::Active => "active",
            Phase::Critical => "critical",
            Phase::Recharging => "recharge",
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Reading {
    pub output: f32,
    pub reserves: f32,
    pub engaged: bool,
    pub critical: bool,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum IdleShow {
    Reserves,
    Ready,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum CriticalEffect {
    Steady,
    Blink,
    Pulse,
}

const EFFECT_STEPS: u64 = 8;

// A sensor never reads exactly zero.
const AT_REST: f32 = 0.01;

#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct BoostStyle {
    pub gauge: GaugeStyle,
    pub labels: [String; 5],
    pub colours: [Rgb; 5],
    pub switch_at: u8,
    pub idle_show: IdleShow,
    pub critical_effect: CriticalEffect,
    pub recharge_effect: CriticalEffect,
    pub critical_at_rest: bool,
    pub percent: bool,
}

impl BoostStyle {
    #[must_use]
    pub fn from_settings(settings: &Json) -> Self {
        let label =
            |key: &str, default: &str| style::text(settings, key).unwrap_or(default).to_owned();
        let mut gauge = GaugeStyle::from_settings(settings, Layout::NumberBar);
        if matches!(gauge.visual, Visual::Line | Visual::Bars) {
            gauge.visual = Visual::Progress;
        }
        Self {
            gauge,
            labels: [
                label(keys::IDLE_LABEL, "BOOST"),
                label(keys::SPOOL_LABEL, "SPOOL"),
                label(keys::ACTIVE_LABEL, "BOOST"),
                label(keys::CRITICAL_LABEL, "BOOST LOW"),
                label(keys::RECHARGE_LABEL, "RECHARGE"),
            ],
            colours: [
                style::color(settings, keys::IDLE_COLOR, Shade::Role(Role::Label)),
                style::color(settings, keys::SPOOL_COLOR, Shade::Role(Role::Caution)),
                style::color(settings, keys::ACTIVE_COLOR, Shade::Role(Role::Accent)),
                style::color(settings, keys::CRITICAL_COLOR, Shade::Role(Role::Danger)),
                style::color(settings, keys::RECHARGE_COLOR, Shade::Role(Role::Charge)),
            ],
            #[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)] // clamped first
            switch_at: style::number(settings, keys::SWITCH_AT)
                .map_or(98, |at| at.clamp(1.0, 100.0) as u8),
            idle_show: match style::text(settings, keys::IDLE_SHOW) {
                Some("ready") => IdleShow::Ready,
                _ => IdleShow::Reserves,
            },
            critical_effect: match style::text(settings, keys::CRITICAL_EFFECT) {
                Some("steady") => CriticalEffect::Steady,
                Some("pulse") => CriticalEffect::Pulse,
                _ => CriticalEffect::Blink,
            },
            recharge_effect: match style::text(settings, keys::RECHARGE_EFFECT) {
                Some("steady") => CriticalEffect::Steady,
                Some("blink") => CriticalEffect::Blink,
                _ => CriticalEffect::Pulse,
            },
            critical_at_rest: style::flag(settings, keys::CRITICAL_AT_REST, false),
            percent: style::flag(settings, keys::PERCENT, true),
        }
    }

    fn slot(phase: Phase) -> usize {
        match phase {
            Phase::Idle => 0,
            Phase::Spooling => 1,
            Phase::Active | Phase::NoData => 2,
            Phase::Critical => 3,
            Phase::Recharging => 4,
        }
    }
}

/// The four fields, or `None` when the frame has no vehicle boost; never a zero.
#[must_use]
pub fn reading(frame: &TelemetryStreamResponse) -> Option<Reading> {
    let read = |id: &str| sc_field_catalog::field(id).and_then(|def| def.read(frame));
    let ratio = |id: &str| match read(id) {
        Some(Value::F32(value)) if value.is_finite() => Some(value),
        _ => None,
    };
    let flag = |id: &str| match read(id) {
        Some(Value::Bool(on)) => Some(on),
        _ => None,
    };
    Some(Reading {
        output: ratio("boost_output")?,
        reserves: ratio("boost_reserves")?,
        engaged: flag("boost_engaged").unwrap_or(false),
        critical: flag("boost_critical").unwrap_or(false),
    })
}

// A sensor never reads exactly one.
const FULL: f32 = 0.995;

#[must_use]
pub fn phase(reading: Option<Reading>, switch_at: u8, critical_at_rest: bool) -> Phase {
    let Some(reading) = reading else {
        return Phase::NoData;
    };
    let at_rest = reading.output <= AT_REST && !reading.engaged;
    if at_rest {
        if reading.critical && critical_at_rest {
            Phase::Critical
        } else if reading.reserves < FULL {
            Phase::Recharging
        } else {
            Phase::Idle
        }
    } else if reading.critical {
        Phase::Critical
    } else if reading.output * 100.0 >= f32::from(switch_at) {
        Phase::Active
    } else {
        Phase::Spooling
    }
}

#[must_use]
pub fn render(
    context: &str,
    key: &KeyInstance,
    ctx: &RenderContext<'_>,
    already_showing: impl FnOnce(&str) -> bool,
) -> Option<KeyUpdate> {
    let style = BoostStyle::from_settings(&key.settings);
    let face = Face::from_settings(&key.settings, ctx.dead, FaceKind::Drawn);
    let reading = ctx.frame.and_then(reading);
    let phase = phase(reading, style.switch_at, style.critical_at_rest);
    let veil = ctx.veil();
    let stale = veil.is_some();

    let effect = match phase {
        Phase::Critical => style.critical_effect,
        Phase::Recharging => style.recharge_effect,
        _ => CriticalEffect::Steady,
    };
    let effect_step =
        (effect != CriticalEffect::Steady && !stale).then_some(ctx.tick % EFFECT_STEPS);

    let slot = BoostStyle::slot(phase);
    let mut colour = style.colours[slot];
    if let Some(step) = effect_step {
        #[allow(clippy::cast_precision_loss)] // at most EFFECT_STEPS
        let strength = match effect {
            CriticalEffect::Blink if step >= EFFECT_STEPS / 2 => 0.5,
            CriticalEffect::Pulse => {
                let phase = step as f32 / EFFECT_STEPS as f32;
                0.55 + 0.45 * (0.5 + 0.5 * (std::f32::consts::TAU * phase).cos())
            }
            _ => 1.0,
        };
        colour = face.color.mix(colour, strength);
    }

    let shown = match (phase, reading) {
        (Phase::Spooling, Some(reading)) => Some(reading.output),
        (Phase::NoData, _) | (Phase::Idle, _) if style.idle_show == IdleShow::Ready => None,
        (_, Some(reading)) => Some(reading.reserves),
        (_, None) => None,
    };
    let value = match (phase, shown) {
        (Phase::NoData, _) => NO_DATA.to_owned(),
        (_, Some(ratio)) => format!(
            "{:.0}{}",
            (ratio.clamp(0.0, 1.0) * 100.0),
            if style.percent { "%" } else { "" }
        ),
        (_, None) => String::new(),
    };
    let ready = phase == Phase::Idle && style.idle_show == IdleShow::Ready;

    let mut gauge_style = style.gauge;
    gauge_style.accent = colour;
    if phase == Phase::Critical {
        gauge_style.value_color = colour;
    }
    if ready {
        gauge_style.visual = Visual::Plain;
        gauge_style.label_show = false;
        gauge_style.value_color = colour;
    }
    let label = &style.labels[slot];
    let shown_value = if ready {
        label.as_str()
    } else {
        value.as_str()
    };
    let gauge = Gauge {
        label,
        value: shown_value,
        caption: "",
        bucket: shown.map(gauge::bucket),
        band: if phase == Phase::NoData {
            Band::Absent
        } else {
            Band::Nominal
        },
        style: gauge_style,
        history: &[],
        face: Some(&face),
        ekg: None,
        trail: None,
        tape: None,
        meter: None,
        effect_step: None,
    };

    let digest = format!(
        "{}\u{1f}{}\u{1f}{:x}{}{}",
        gauge.digest(),
        phase.as_str(),
        style::hash_of(&style),
        effect_step.map_or_else(String::new, |step| format!("\u{1f}e{step}")),
        crate::render::stale::Veil::digest(veil)
    );
    if already_showing(&digest) {
        return None;
    }

    let beneath = face.background.as_deref().and_then(art::load_background);
    let layers: Vec<_> = beneath.as_deref().map(Layer::opaque).into_iter().collect();
    let image = gauge
        .render(beneath.is_some())
        .png_image_veiled(&layers, veil)
        .ok()?;
    Some(KeyUpdate::new(
        DrainClass::Gauge,
        digest,
        vec![sd_protocol::Outbound::set_image(context, image)],
    ))
}

#[cfg(test)]
mod tests {
    use super::*;
    use sc_telemetry_proto::v1::{
        VehicleFlight, VehicleFlightInstruments, VehicleFrame, VehicleState, VehicleThrusterBoost,
    };
    use serde_json::json;

    use crate::tick::FlashPhase;

    fn frame(output: f32, reserves: f32, engaged: bool, critical: bool) -> TelemetryStreamResponse {
        TelemetryStreamResponse {
            vehicle: Some(VehicleFrame {
                state: Some(VehicleState {
                    flight: Some(VehicleFlight {
                        instruments: Some(VehicleFlightInstruments {
                            boost: Some(VehicleThrusterBoost {
                                engaged,
                                output,
                                reserves,
                                critical,
                            }),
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

    fn ctx(frame: Option<&TelemetryStreamResponse>) -> RenderContext<'_> {
        RenderContext {
            frame,
            phase: FlashPhase::at(0),
            stale: false,
            live: true,
            dead: false,
            tick: 0,
            must_draw: false,
        }
    }

    fn key(settings: Json) -> KeyInstance {
        KeyInstance::new(crate::keys::BOOST, "DEVICE0", settings)
    }

    #[test]
    fn the_phase_follows_the_boost_cycle() {
        let at = |output, reserves, engaged, critical| {
            phase(
                reading(&frame(output, reserves, engaged, critical)),
                98,
                false,
            )
        };
        assert_eq!(
            at(0.0, 0.8, false, false),
            Phase::Recharging,
            "at rest, refilling"
        );
        assert_eq!(at(0.0, 1.0, false, false), Phase::Idle, "at rest and full");
        assert_eq!(at(0.4, 0.8, true, false), Phase::Spooling);
        assert_eq!(
            at(0.0, 0.8, true, false),
            Phase::Spooling,
            "engaged, not yet spinning"
        );
        assert_eq!(at(1.0, 0.8, true, false), Phase::Active);
        assert_eq!(at(1.0, 0.1, true, true), Phase::Critical);
        assert_eq!(
            at(0.0, 0.1, false, true),
            Phase::Recharging,
            "the critical flag left over from a burn does not paint a resting key red"
        );
        assert_eq!(
            phase(reading(&frame(0.0, 0.1, false, true)), 98, true),
            Phase::Critical,
            "unless asked to"
        );
        assert_eq!(
            phase(reading(&TelemetryStreamResponse::default()), 98, false),
            Phase::NoData
        );
    }

    #[test]
    fn the_switch_point_is_configurable() {
        let spinning = reading(&frame(0.3, 0.8, true, false));
        assert_eq!(phase(spinning, 98, false), Phase::Spooling);
        assert_eq!(
            phase(spinning, 1, false),
            Phase::Active,
            "switch as soon as output moves"
        );
    }

    #[test]
    fn spooling_shows_output_and_active_shows_reserves() {
        let digest = |f: &TelemetryStreamResponse| {
            render("k", &key(json!({})), &ctx(Some(f)), |_| false)
                .expect("paints")
                .digest
        };
        let spooling = digest(&frame(0.4, 0.75, true, false));
        assert!(spooling.starts_with("40%"), "{spooling}");
        assert!(spooling.contains("\u{1f}spool"), "{spooling}");
        let active = digest(&frame(1.0, 0.75, true, false));
        assert!(active.starts_with("75%"), "{active}");
        assert!(active.contains("\u{1f}active"), "{active}");
    }

    #[test]
    fn no_boost_in_the_frame_is_no_data_never_a_zero() {
        let update = render("k", &key(json!({})), &ctx(None), |_| false).expect("paints");
        assert!(update.digest.starts_with(NO_DATA), "{}", update.digest);
    }

    #[test]
    fn a_critical_blink_repaints_and_a_steady_one_settles() {
        let critical = frame(1.0, 0.1, true, true);
        let digests = |settings: Json| -> std::collections::BTreeSet<String> {
            (0..EFFECT_STEPS)
                .map(|tick| {
                    let context = RenderContext {
                        tick,
                        ..ctx(Some(&critical))
                    };
                    render("k", &key(settings.clone()), &context, |_| false)
                        .expect("paints")
                        .digest
                })
                .collect()
        };
        assert!(digests(json!({})).len() > 1, "blink is the default");
        assert_eq!(digests(json!({ "critical_effect": "steady" })).len(), 1);
    }

    #[test]
    fn idle_can_show_ready_instead_of_reserves() {
        let idle = frame(0.0, 1.0, false, false);
        let ready = render(
            "k",
            &key(json!({ "idle_show": "ready", "idle_label": "READY" })),
            &ctx(Some(&idle)),
            |_| false,
        )
        .expect("paints");
        assert!(ready.digest.starts_with("READY"), "{}", ready.digest);
    }

    #[test]
    fn recharging_pulses_and_never_fades_to_the_face() {
        let refilling = frame(0.0, 0.4, false, true);
        let digests: std::collections::BTreeSet<String> = (0..EFFECT_STEPS)
            .map(|tick| {
                let context = RenderContext {
                    tick,
                    ..ctx(Some(&refilling))
                };
                render("k", &key(json!({})), &context, |_| false)
                    .expect("paints")
                    .digest
            })
            .collect();
        assert!(digests.len() > 1, "it pulses");
        assert!(
            digests.iter().all(|d| d.contains("\u{1f}recharge")),
            "{digests:?}"
        );
    }

    #[test]
    fn every_option_renders() {
        for visual in ["none", "progress", "ring", "line"] {
            for effect in ["steady", "blink", "pulse"] {
                for show in ["reserves", "ready"] {
                    for (o, r, e, c) in [
                        (0.0, 0.5, false, false),
                        (0.5, 0.5, true, false),
                        (1.0, 0.5, true, false),
                        (1.0, 0.05, true, true),
                    ] {
                        let settings = json!({
                            "visual": visual,
                            "critical_effect": effect,
                            "idle_show": show,
                            "percent": false,
                        });
                        let f = frame(o, r, e, c);
                        assert!(render("k", &key(settings), &ctx(Some(&f)), |_| false).is_some());
                    }
                }
            }
        }
    }
}
