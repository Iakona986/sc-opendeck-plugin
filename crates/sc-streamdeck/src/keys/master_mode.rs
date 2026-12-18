//! The master mode key: shows the ship's master mode and spool state; a press switches mode.

use sc_telemetry_proto::v1::{TelemetryStreamResponse, VehicleMasterMode};
use serde_json::Value as Json;

use crate::keys::KeyInstance;
use crate::outbound::{DrainClass, KeyUpdate};
use crate::render::fit::{self, Slot};
use crate::render::font::Face as FontFace;
use crate::render::gauge::TextSize;
use crate::render::label::{self, Room};
use crate::render::svg::{Anchor, Svg, BEZEL};
use crate::render::toggle;
use crate::render::{art, Layer};
use crate::style::{self, Face, FaceKind, Rgb, Role, Shade, Theme};
use crate::tick::RenderContext;

pub mod keys {
    pub const PRESS: &str = "mm_press";
    pub const WORDS: &str = "mm_words";
    pub const STRIP: &str = "mm_strip";
    pub const FRAME: &str = "mm_frame";
    pub const NAV_COLOR: &str = "nav_color";
    pub const SCM_COLOR: &str = "scm_color";
    /// The third colour: SMP, or Stealth where reported. Named for saved-settings compatibility.
    pub const STEALTH_COLOR: &str = "stealth_color";
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Mode {
    Unknown,
    Nav,
    Scm,
    Stealth,
    Smp,
}

impl Mode {
    fn of(value: i32) -> Self {
        match VehicleMasterMode::try_from(value) {
            Ok(VehicleMasterMode::Navigation) => Mode::Nav,
            Ok(VehicleMasterMode::Scm) => Mode::Scm,
            Ok(VehicleMasterMode::Stealth) => Mode::Stealth,
            Ok(VehicleMasterMode::Unspecified) => Mode::Smp,
            Err(_) => Mode::Unknown,
        }
    }

    #[must_use]
    pub fn short(self) -> &'static str {
        match self {
            Mode::Unknown => "---",
            Mode::Nav => "NAV",
            Mode::Scm => "SCM",
            Mode::Stealth => "STEALTH",
            Mode::Smp => "SMP",
        }
    }

    fn full(self) -> &'static str {
        match self {
            Mode::Unknown => "---",
            Mode::Nav => "NAVIGATION",
            Mode::Scm => "SCM",
            Mode::Stealth => "STEALTH",
            Mode::Smp => "SMP",
        }
    }
}

/// The mode and whether spooling finished; `None` with no master-mode section, never a mode.
#[must_use]
pub fn reading(frame: &TelemetryStreamResponse) -> Option<(Mode, bool)> {
    let state = frame
        .vehicle
        .as_ref()?
        .state
        .as_ref()?
        .master_mode
        .as_ref()?;
    Some((Mode::of(state.mode), state.spooled))
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub enum Press {
    #[default]
    Cycle,
    Nav,
    Scm,
    NavScm,
}

impl Press {
    fn parse(text: &str) -> Option<Self> {
        Some(match text {
            "cycle" => Press::Cycle,
            "nav" => Press::Nav,
            "scm" => Press::Scm,
            "nav_scm" => Press::NavScm,
            "stealth" => Press::Scm,
            "scm_stealth" | "nav_stealth" => Press::NavScm,
            _ => return None,
        })
    }

    #[must_use]
    pub fn action(self, current: Option<Mode>) -> &'static str {
        match self {
            Press::Cycle => "v_master_mode_cycle",
            Press::Nav => "v_master_mode_set_nav",
            Press::Scm => "v_master_mode_set_scm",
            Press::NavScm if current == Some(Mode::Nav) => "v_master_mode_set_scm",
            Press::NavScm => "v_master_mode_set_nav",
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct MasterStyle {
    pub press: Press,
    pub full_words: bool,
    pub strip: bool,
    pub frame: bool,
    pub colours: [Rgb; 3],
    pub label_show: bool,
    pub label_size: TextSize,
    pub label: String,
    pub label_color: Rgb,
    pub font: FontFace,
    /// The border trace while the new mode spools; `None` pulses the key instead.
    pub trace: Option<Rgb>,
}

impl MasterStyle {
    #[must_use]
    pub fn from_settings(settings: &Json) -> Self {
        use crate::render::gauge::keys as gauge_keys;
        Self {
            press: style::text(settings, keys::PRESS)
                .and_then(Press::parse)
                .unwrap_or_default(),
            full_words: style::text(settings, keys::WORDS) == Some("full"),
            strip: style::flag(settings, keys::STRIP, true),
            frame: style::flag(settings, keys::FRAME, true),
            colours: [
                style::color(settings, keys::NAV_COLOR, Shade::Role(Role::Accent)),
                style::color(settings, keys::SCM_COLOR, Shade::Role(Role::Caution)),
                style::color(settings, keys::STEALTH_COLOR, Shade::Role(Role::Mode)),
            ],
            label_show: style::flag(settings, gauge_keys::LABEL_SHOW, true),
            label_size: label::setting(settings),
            label: style::text(settings, gauge_keys::LABEL_TEXT)
                .unwrap_or("MASTR")
                .to_owned(),
            label_color: style::color(settings, gauge_keys::LABEL_COLOR, Shade::Role(Role::Label)),
            font: style::text(settings, gauge_keys::VALUE_FONT)
                .and_then(FontFace::parse)
                .unwrap_or(FontFace::Condensed),
            trace: style::flag(settings, toggle::keys::TRACE, true)
                .then(|| style::color(settings, toggle::keys::TRACE_COLOR, toggle::TRACE_DEFAULT)),
        }
    }

    fn colour(&self, mode: Mode) -> Rgb {
        let theme = Theme::current();
        match mode {
            Mode::Unknown => theme.get(Role::Absent),
            Mode::Nav => self.colours[0],
            Mode::Scm => self.colours[1],
            Mode::Stealth | Mode::Smp => self.colours[2],
        }
    }
}

const PULSE_STEPS: u64 = 12;

#[must_use]
pub fn render(
    context: &str,
    key: &KeyInstance,
    ctx: &RenderContext<'_>,
    already_showing: impl FnOnce(&str) -> bool,
) -> Option<KeyUpdate> {
    let style = MasterStyle::from_settings(&key.settings);
    let face = Face::from_settings(&key.settings, ctx.dead, FaceKind::Drawn);
    let reading = ctx.frame.and_then(reading);
    let veil = ctx.veil();
    let stale = veil.is_some();
    let mode = reading.map_or(Mode::Unknown, |(mode, _)| mode);
    let spooling =
        reading.is_some_and(|(mode, spooled)| mode != Mode::Unknown && !spooled) && !stale;
    let steps = if style.trace.is_some() {
        u64::from(toggle::MOTION_STEPS)
    } else {
        PULSE_STEPS
    };
    let step = if spooling { ctx.tick % steps } else { 0 };

    let digest = format!(
        "mm{mode:?}{}\u{1f}{step}\u{1f}{:x}\u{1f}{}{}",
        if spooling { "~spool" } else { "" },
        style::hash_of(&style),
        face.digest(),
        crate::render::stale::Veil::digest(veil)
    );
    if already_showing(&digest) {
        return None;
    }

    #[allow(clippy::cast_precision_loss)] // below the step count
    let phase = step as f32 / steps as f32;
    let pulse = if spooling && style.trace.is_none() {
        0.4 + 0.6 * (0.5 + 0.5 * (std::f32::consts::TAU * phase).cos())
    } else {
        1.0
    };
    let trace = style
        .trace
        .filter(|_| spooling)
        .map(|colour| (colour, phase));
    let image = draw(&style, &face, mode, spooling, pulse, trace, veil).ok()?;
    Some(KeyUpdate::new(
        DrainClass::Gauge,
        digest,
        vec![sd_protocol::Outbound::set_image(context, image)],
    ))
}

fn draw(
    style: &MasterStyle,
    face: &Face,
    mode: Mode,
    spooling: bool,
    pulse: f32,
    trace: Option<(Rgb, f32)>,
    veil: Option<crate::render::stale::Veil>,
) -> Result<sd_protocol::ImageSource, crate::render::RenderError> {
    let svg = drawing(style, face, mode, spooling, pulse, trace);
    let background = face.background.as_deref().and_then(art::load_background);
    let layers: Vec<Layer<'_>> = background
        .as_deref()
        .map(Layer::opaque)
        .into_iter()
        .collect();
    svg.finish().png_image_veiled(&layers, veil)
}

fn drawing(
    style: &MasterStyle,
    face: &Face,
    mode: Mode,
    spooling: bool,
    pulse: f32,
    trace: Option<(Rgb, f32)>,
) -> Svg {
    let theme = Theme::current();
    const INSET: f32 = BEZEL + 8.0;
    const WIDTH: f32 = 144.0 - 2.0 * INSET;
    const BODY_TOP: f32 = INSET + 12.0;

    let colour = style.colour(mode);
    let lit = face.color.mix(colour, pulse);
    let halo = Some(face.color);
    let mut svg = Svg::new();
    svg.face(face, face.color);

    if let Some((trace, offset)) = trace {
        toggle::trace_ring(&mut svg, trace, offset);
    } else if style.frame && mode != Mode::Unknown {
        svg.border(3.0, colour, 0.85 * pulse.max(0.5));
    }

    let mut room = Room::grown(INSET, 0.0);
    if style.label_show && !style.label.is_empty() {
        let spot = label::Spot::fit(&style.label, style.label_size);
        room = Room::above(BODY_TOP, spot.baseline - BODY_TOP, 144.0 - INSET);
        room.header(&mut svg, |svg| {
            spot.draw_centred(svg, style.label_color, halo)
        });
    }

    let word = if style.full_words {
        mode.full()
    } else {
        mode.short()
    };
    let word = fit::fit_in(word, Slot::new(WIDTH, 40.0, 16.0), style.font, false);
    let baseline = if style.strip { 77.0 } else { 90.0 };
    svg.text_in(
        72.0,
        baseline,
        word.size,
        lit,
        Anchor::Middle,
        &word.text,
        halo,
        style.font,
        false,
    );

    if spooling {
        svg.text(
            72.0,
            baseline + 17.0,
            13.0,
            lit,
            Anchor::Middle,
            "SPOOLING",
            halo,
        );
    }

    if style.strip {
        let gap = 4.0;
        let cell = (WIDTH - 2.0 * gap) / 3.0;
        let height = 24.0;
        let top = 144.0 - INSET - height;
        for (index, (segment, name)) in [(Mode::Nav, "NAV"), (Mode::Scm, "SCM"), (Mode::Smp, "SMP")]
            .into_iter()
            .enumerate()
        {
            #[allow(clippy::cast_precision_loss)] // 0..3
            let x = INSET + index as f32 * (cell + gap);
            let on = segment == mode;
            let tone = style.colour(segment);
            if on {
                svg.rect(x, top, cell, height, 3.0, &lit.to_string(), 0.9);
            } else {
                svg.rect(
                    x,
                    top,
                    cell,
                    height,
                    3.0,
                    &theme.get(Role::Track).to_string(),
                    1.0,
                );
            }
            svg.text_in(
                x + cell / 2.0,
                top + 18.0,
                17.0,
                if on {
                    face.color
                } else {
                    tone.mix(theme.get(Role::Track), 0.2)
                },
                Anchor::Middle,
                name,
                None,
                FontFace::Condensed,
                false,
            );
        }
    }
    room.end(&mut svg);

    if face.tinted {
        svg.dead_tint_for(face);
    }
    svg
}

#[cfg(test)]
mod tests {
    use super::*;
    use sc_telemetry_proto::v1::{VehicleFrame, VehicleMasterModeState, VehicleState};
    use serde_json::json;

    use crate::tick::FlashPhase;

    fn frame(mode: VehicleMasterMode, spooled: bool) -> TelemetryStreamResponse {
        TelemetryStreamResponse {
            vehicle: Some(VehicleFrame {
                state: Some(VehicleState {
                    master_mode: Some(VehicleMasterModeState {
                        mode: mode as i32,
                        spooled,
                    }),
                    ..VehicleState::default()
                }),
            }),
            ..TelemetryStreamResponse::default()
        }
    }

    fn ctx(frame: Option<&TelemetryStreamResponse>, tick: u64) -> RenderContext<'_> {
        RenderContext {
            frame,
            phase: FlashPhase::at(0),
            stale: false,
            live: true,
            dead: false,
            tick,
            must_draw: false,
        }
    }

    fn key() -> KeyInstance {
        KeyInstance::new(crate::keys::MASTER_MODE, "DEVICE0", json!({}))
    }

    #[test]
    fn each_mode_reads_as_itself_and_no_section_is_unknown() {
        let digest = |frame: Option<&TelemetryStreamResponse>| {
            render("k", &key(), &ctx(frame, 0), |_| false)
                .expect("paints")
                .digest
        };
        assert!(digest(Some(&frame(VehicleMasterMode::Scm, true))).starts_with("mmScm"));
        assert!(digest(Some(&frame(VehicleMasterMode::Stealth, true))).starts_with("mmStealth"));
        assert!(digest(None).starts_with("mmUnknown"));
        assert!(digest(Some(&frame(VehicleMasterMode::Unspecified, true))).starts_with("mmSmp"));
    }

    #[test]
    fn spooling_pulses_and_a_settled_mode_holds_still() {
        let spooling = frame(VehicleMasterMode::Navigation, false);
        let a = render("k", &key(), &ctx(Some(&spooling), 0), |_| false).expect("paints");
        let b = render("k", &key(), &ctx(Some(&spooling), 3), |_| false).expect("paints");
        assert_ne!(a.digest, b.digest, "a spool pulses");
        assert!(a.digest.contains("~spool"));

        let settled = frame(VehicleMasterMode::Navigation, true);
        let c = render("k", &key(), &ctx(Some(&settled), 0), |_| false).expect("paints");
        let d = render("k", &key(), &ctx(Some(&settled), 3), |_| false).expect("paints");
        assert_eq!(c.digest, d.digest);
    }

    #[test]
    fn a_press_fires_the_action_its_setting_names() {
        assert_eq!(Press::Cycle.action(Some(Mode::Nav)), "v_master_mode_cycle");
        assert_eq!(
            Press::NavScm.action(Some(Mode::Nav)),
            "v_master_mode_set_scm"
        );
        assert_eq!(
            Press::NavScm.action(Some(Mode::Scm)),
            "v_master_mode_set_nav"
        );
        assert_eq!(
            Press::NavScm.action(Some(Mode::Smp)),
            "v_master_mode_set_nav"
        );
    }

    #[test]
    fn retired_stealth_presses_fall_back_to_what_sc_allows() {
        assert_eq!(Press::parse("stealth"), Some(Press::Scm));
        assert_eq!(Press::parse("scm_stealth"), Some(Press::NavScm));
        assert_eq!(Press::parse("nav_stealth"), Some(Press::NavScm));
    }

    #[test]
    fn every_action_a_press_can_fire_is_in_the_allowlist() {
        for press in [Press::Cycle, Press::Nav, Press::Scm, Press::NavScm] {
            for mode in [
                None,
                Some(Mode::Nav),
                Some(Mode::Scm),
                Some(Mode::Stealth),
                Some(Mode::Smp),
            ] {
                let action = press.action(mode);
                assert!(
                    crate::actions::known()
                        .iter()
                        .any(|known| known.name == action),
                    "`{action}` is not in actions.toml"
                );
            }
        }
    }

    fn drawn(settings: &Json, mode: Mode, spooling: bool) -> String {
        let style = MasterStyle::from_settings(settings);
        let face = Face::from_settings(&json!({}), false, FaceKind::Drawn);
        drawing(&style, &face, mode, spooling, 1.0, None)
            .finish()
            .as_str()
            .to_owned()
    }

    #[test]
    fn master_label_obeys_an_explicit_size() {
        for (size, nominal) in [("s", 16.0), ("m", 20.0), ("l", 26.0), ("xl", 32.0)] {
            let settings = json!({ "label_size": size, "label_text": "MODE" });
            let document = drawn(&settings, Mode::Nav, false);
            assert_eq!(label::size_of(&document, "MODE"), nominal, "{size}");
        }
    }

    #[test]
    fn master_auto_label_is_centred_on_the_spot_row() {
        let document = drawn(&json!({}), Mode::Nav, false);
        label::assert_centred(&document, "MASTR", label::STANDARD.0);
        label::assert_clear(&document, "MASTR");
        let long = drawn(&json!({ "label_text": "MASTER MODE" }), Mode::Nav, false);
        let (baseline, size) = label::at_centre(&long, "MASTER MODE");
        assert!(
            (baseline - label::spot_baseline(size)).abs() < 0.06,
            "{baseline}"
        );
        label::assert_clear(&long, "MASTER MODE");
    }

    #[test]
    fn master_xl_label_clears_the_body() {
        for text in ["MODE", "MASTER MODE"] {
            for strip in [true, false] {
                for full in ["", "full"] {
                    let settings = json!({
                        "label_size": "xl",
                        "label_text": text,
                        "mm_strip": strip,
                        "mm_words": full,
                    });
                    for spooling in [false, true] {
                        let document = drawn(&settings, Mode::Scm, spooling);
                        label::assert_clear(&document, text);
                        let strip_baseline = label::placed(&document)
                            .iter()
                            .filter(|(content, ..)| content == "NAV")
                            .map(|(_, baseline, size)| label::cap_box(*baseline, *size).1)
                            .fold(0.0, f32::max);
                        assert!(strip_baseline <= 144.0 - BEZEL - 8.0, "{strip_baseline}");
                    }
                }
            }
        }
    }
}
