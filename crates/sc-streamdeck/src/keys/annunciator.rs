//! The annunciator key: one warning-panel lamp drawn from bundled art by file-path `setImage`.

use sc_field_catalog::Value;
use sd_protocol::{ImageSource, Outbound};

use crate::keys::KeyInstance;
use crate::outbound::{DrainClass, KeyUpdate};
use crate::render::{art, overlay};
use crate::settings;
use crate::style::{Face, FaceKind};
use crate::tick::RenderContext;

/// The lamp systems, in `VehicleAnnunciator` field order.
pub const SYSTEMS: [&str; 10] = [
    "pwr", "wpn", "thr", "shld", "cool", "qdrv", "radr", "prox", "hit", "misl",
];

pub const FIELD_PREFIX: &str = "ann_";

/// Where the pre-rendered frames live in the bundle; must match `xtask::ann::DIR`.
pub const ART_DIR: &str = "imgs/ann";

pub mod keys {
    pub const IMAGE_OFF: &str = "image_off";
    pub const IMAGE_NOMINAL: &str = "image_nominal";
    pub const IMAGE_CAUTION: &str = "image_caution";
    pub const IMAGE_WARNING: &str = "image_warning";
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum State {
    Off,
    Nominal,
    Caution,
    Warning,
    FlashMinor,
    FlashMajor,
}

impl State {
    #[must_use]
    pub fn from_value(value: Option<Value<'_>>) -> Self {
        let Some(Value::Enum { name, .. }) = value else {
            return State::Off;
        };
        match name {
            Some("NOMINAL") => State::Nominal,
            Some("MINOR_ON") => State::Caution,
            Some("MINOR_FLASHING") => State::FlashMinor,
            Some("MAJOR_ON") => State::Warning,
            Some("MAJOR_FLASHING") => State::FlashMajor,
            _ => State::Off,
        }
    }

    /// The filename component. Matches `xtask::ann::STATES`.
    #[must_use]
    pub fn as_str(self) -> &'static str {
        match self {
            State::Off => "off",
            State::Nominal => "nominal",
            State::Caution => "caution",
            State::Warning => "warning",
            State::FlashMinor => "flash-minor",
            State::FlashMajor => "flash-major",
        }
    }

    #[must_use]
    pub fn is_flashing(self) -> bool {
        matches!(self, State::FlashMinor | State::FlashMajor)
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Phase {
    Steady,
    Lit,
    Dark,
    Stale,
}

impl Phase {
    #[must_use]
    pub fn as_str(self) -> &'static str {
        match self {
            Phase::Steady => "steady",
            Phase::Lit => "on",
            Phase::Dark => "off",
            Phase::Stale => "stale",
        }
    }

    #[must_use]
    pub fn resolve(state: State, phase: crate::tick::FlashPhase, stale: bool) -> Self {
        if stale {
            return Phase::Stale;
        }
        match state {
            State::FlashMajor if phase.major => Phase::Lit,
            State::FlashMinor if phase.minor => Phase::Lit,
            State::FlashMajor | State::FlashMinor => Phase::Dark,
            _ => Phase::Steady,
        }
    }
}

#[must_use]
pub fn image_path(system: &str, state: State, phase: Phase) -> String {
    format!(
        "{ART_DIR}/{system}_{}_{}.png",
        state.as_str(),
        phase.as_str()
    )
}

/// What this key should show, or `None` before a system is chosen; the digest is the art path.
pub fn render(
    context: &str,
    key: &KeyInstance,
    ctx: &RenderContext<'_>,
    already_showing: impl FnOnce(&str) -> bool,
) -> Option<KeyUpdate> {
    let system = settings::annunciator_system(&key.settings)?;
    let def = sc_field_catalog::field(&format!("{FIELD_PREFIX}{system}"))?;

    let state = State::from_value(ctx.frame.and_then(|frame| def.read(frame)));
    let path = image_path(
        system,
        state,
        Phase::resolve(state, ctx.phase, ctx.stale || !ctx.live),
    );

    let face = Face::from_settings(&key.settings, ctx.dead, FaceKind::Art);
    let phase = Phase::resolve(state, ctx.phase, ctx.stale || !ctx.live);

    if let Some(custom) = custom_image(&key.settings, state, phase) {
        let stale = phase == Phase::Stale;
        let digest = format!(
            "{}{}",
            overlay::digest(custom, &face),
            if stale { "~stale" } else { "" }
        );
        if already_showing(&digest) {
            return None;
        }
        let image = art::load_background(custom);
        let image = overlay::compose_marked(&face, image.as_deref(), stale).ok()?;
        return Some(KeyUpdate::new(
            DrainClass::Flash,
            digest,
            vec![Outbound::set_image(context, image)],
        ));
    }

    if let Some(label) = label_of(&key.settings, def.label) {
        let digest = format!(
            "{}lamp\u{1f}{}\u{1f}{}\u{1f}{:x}\u{1f}{}",
            crate::outbound::COMPOSITED,
            state.as_str(),
            phase.as_str(),
            crate::style::hash_of(&label),
            face.digest()
        );
        if already_showing(&digest) {
            return None;
        }
        let image = crate::render::lamp::draw(&label, state, phase, &face).ok()?;
        return Some(KeyUpdate::new(
            DrainClass::Flash,
            digest,
            vec![Outbound::set_image(context, image)],
        ));
    }

    if face.needs_compositing() || ctx.must_draw {
        let digest = overlay::digest(&path, &face);
        if already_showing(&digest) {
            return None;
        }
        let lamp = art::load(&path);
        let image = overlay::compose(&face, lamp.as_deref()).ok()?;
        return Some(KeyUpdate::new(
            DrainClass::Flash,
            digest,
            vec![Outbound::set_image(context, image)],
        ));
    }

    Some(KeyUpdate::new(
        DrainClass::Flash,
        path.clone(),
        vec![Outbound::set_image(context, ImageSource::Path(path))],
    ))
}

/// The user's own .png for this state; the dark half of a flash shows the Off image.
#[must_use]
pub fn custom_image(settings: &serde_json::Value, state: State, phase: Phase) -> Option<&str> {
    let key = match (state, phase) {
        (_, Phase::Dark) | (State::Off, _) => keys::IMAGE_OFF,
        (State::Nominal, _) => keys::IMAGE_NOMINAL,
        (State::Caution | State::FlashMinor, _) => keys::IMAGE_CAUTION,
        (State::Warning | State::FlashMajor, _) => keys::IMAGE_WARNING,
    };
    crate::style::text(settings, key)
}

#[must_use]
pub fn label_of(
    settings: &serde_json::Value,
    system_label: &str,
) -> Option<crate::render::lamp::LampLabel> {
    use crate::render::font::Face as FontFace;
    use crate::render::gauge::{keys as gauge_keys, TextSize};
    use crate::style::text;

    let custom = text(settings, gauge_keys::LABEL_TEXT);
    let size = text(settings, gauge_keys::LABEL_SIZE).and_then(TextSize::parse);
    let font = text(settings, gauge_keys::VALUE_FONT).and_then(FontFace::parse);
    if custom.is_none() && size.is_none() && font.is_none() {
        return None;
    }
    Some(crate::render::lamp::LampLabel {
        text: custom.unwrap_or(system_label).to_owned(),
        size: size.unwrap_or(TextSize::Auto),
        font: font.unwrap_or(FontFace::Condensed),
    })
}

#[cfg(test)]
fn bundle() -> std::path::PathBuf {
    std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../..")
        .join(crate::BUNDLE_DIR)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::HashMap;

    use sc_telemetry_proto::v1::{
        vehicle_annunciator::AnnunciatorState, TelemetryStreamResponse, VehicleAnnunciator,
        VehicleFrame, VehicleState,
    };
    use serde_json::json;
    use tokio::time::Instant;

    use crate::keys::ANNUNCIATOR;
    use crate::outbound::Outbox;
    use crate::tick::{FlashPhase, RenderTick, TICK};

    fn key(system: &str) -> KeyInstance {
        KeyInstance::new(
            ANNUNCIATOR,
            "DEVICE0",
            json!({ "field_id": format!("{FIELD_PREFIX}{system}") }),
        )
    }

    #[test]
    fn a_renamed_lamp_is_drawn_and_still_blinks() {
        let key = KeyInstance::new(
            ANNUNCIATOR,
            "DEVICE0",
            json!({ "field_id": "ann_shld", "label_text": "SHIELD" }),
        );
        let frame = panel(AnnunciatorState::MajorFlashing);
        let at = |major: bool| RenderContext {
            frame: Some(&frame),
            phase: FlashPhase {
                major,
                ..FlashPhase::at(0)
            },
            stale: false,
            live: true,
            dead: false,
            tick: 0,
            must_draw: false,
        };
        let lit = render("k", &key, &at(true), |_| false).expect("paints");
        let dark = render("k", &key, &at(false), |_| false).expect("paints");
        assert!(lit.digest.contains("lamp"), "{}", lit.digest);
        assert_ne!(lit.digest, dark.digest, "the blink still runs");
        let Outbound::SetImage { payload, .. } = &lit.commands[0] else {
            panic!("a setImage");
        };
        assert!(
            matches!(&payload.image, ImageSource::Base64(uri) if uri.starts_with("data:image/png")),
            "drawn, not a bundled path"
        );
    }

    #[test]
    fn a_custom_warning_image_flashes_against_the_off_image() {
        let art = art::exclusive();
        art.plant("imgs/custom/red.png");
        art.plant("imgs/custom/dark.png");
        let key = KeyInstance::new(
            ANNUNCIATOR,
            "DEVICE0",
            json!({
                "field_id": "ann_shld",
                "image_warning": "imgs/custom/red.png",
                "image_off": "imgs/custom/dark.png",
            }),
        );
        let frame = panel(AnnunciatorState::MajorFlashing);
        let at = |major: bool, stale: bool| RenderContext {
            frame: Some(&frame),
            phase: FlashPhase {
                major,
                ..FlashPhase::at(0)
            },
            stale,
            live: true,
            dead: false,
            tick: 0,
            must_draw: false,
        };
        let lit = render("k", &key, &at(true, false), |_| false).expect("paints");
        let dark = render("k", &key, &at(false, false), |_| false).expect("paints");
        let stale = render("k", &key, &at(true, true), |_| false).expect("paints");
        assert!(lit.digest.contains("imgs/custom/red.png"), "{}", lit.digest);
        assert!(
            dark.digest.contains("imgs/custom/dark.png"),
            "{}",
            dark.digest
        );
        assert!(stale.digest.ends_with("~stale"), "{}", stale.digest);
        assert!(matches!(&lit.commands[..], [Outbound::SetImage { .. }]));

        let nominal = panel(AnnunciatorState::Nominal);
        let ctx = RenderContext {
            frame: Some(&nominal),
            ..at(true, false)
        };
        let stock = render("k", &key, &ctx, |_| false).expect("paints");
        assert_eq!(stock.digest, "imgs/ann/shld_nominal_steady.png");
    }

    #[test]
    fn a_lamp_with_no_label_options_keeps_the_bundled_art() {
        assert!(label_of(&json!({ "field_id": "ann_shld" }), "SHLD").is_none());
        let label = label_of(&json!({ "label_size": "l" }), "SHLD").expect("a label");
        assert_eq!(
            label.text, "SHLD",
            "the system's own name when only the size is set"
        );
    }

    fn panel(state: AnnunciatorState) -> TelemetryStreamResponse {
        let raw = state as i32;
        TelemetryStreamResponse {
            vehicle: Some(VehicleFrame {
                state: Some(VehicleState {
                    annunciators: Some(VehicleAnnunciator {
                        pwr: raw,
                        wpn: raw,
                        thr: raw,
                        shld: raw,
                        cool: raw,
                        qdrv: raw,
                        radr: raw,
                        prox: raw,
                        hit: raw,
                        misl: raw,
                    }),
                    ..VehicleState::default()
                }),
            }),
            ..TelemetryStreamResponse::default()
        }
    }

    fn read(system: &str, frame: &TelemetryStreamResponse) -> State {
        let def = sc_field_catalog::field(&format!("{FIELD_PREFIX}{system}")).expect("a lamp");
        State::from_value(def.read(frame))
    }

    fn registry(systems: &[&str]) -> HashMap<String, KeyInstance> {
        systems
            .iter()
            .map(|system| ((*system).to_owned(), key(system)))
            .collect()
    }

    fn drain(outbox: &Outbox) -> Vec<(String, String)> {
        let mut seen = Vec::new();
        while let Some((context, update)) = outbox.take_next() {
            assert_eq!(
                update.class,
                DrainClass::Flash,
                "annunciators drain on the flash class"
            );
            outbox.commit(&context, &update.digest);
            seen.push((context, update.digest));
        }
        seen
    }

    #[test]
    fn a_key_saved_by_the_property_inspector_paints_bundled_art() {
        let saved = json!({ "field_id": "ann_shld" });
        let key = KeyInstance::new(ANNUNCIATOR, "DEVICE0", saved);
        let frame = panel(AnnunciatorState::MajorOn);
        let ctx = RenderContext {
            frame: Some(&frame),
            phase: FlashPhase::at(0),
            stale: false,
            live: true,
            dead: false,
            tick: 0,
            must_draw: false,
        };

        let update =
            render("SHLD-KEY", &key, &ctx, |_| false).expect("a configured annunciator paints");
        assert_eq!(update.class, DrainClass::Flash);
        assert_eq!(update.digest, "imgs/ann/shld_warning_steady.png");
        assert_eq!(
            update.commands,
            vec![Outbound::set_image(
                "SHLD-KEY",
                ImageSource::Path(update.digest.clone())
            )]
        );
        assert!(
            super::bundle().join(&update.digest).is_file(),
            "{} is not in the bundle",
            update.digest
        );
    }

    #[test]
    fn every_proto_state_maps_the_way_the_viewer_maps_it() {
        let expected = [
            (AnnunciatorState::Unspecified, State::Off),
            (AnnunciatorState::Nominal, State::Nominal),
            (AnnunciatorState::Off, State::Off),
            (AnnunciatorState::MinorFlashing, State::FlashMinor),
            (AnnunciatorState::MinorOn, State::Caution),
            (AnnunciatorState::MajorFlashing, State::FlashMajor),
            (AnnunciatorState::MajorOn, State::Warning),
        ];
        for (raw, state) in expected {
            assert_eq!(read("pwr", &panel(raw)), state, "{raw:?}");
        }
    }

    #[test]
    fn unspecified_reads_off_and_is_never_confused_with_nominal() {
        assert_eq!(
            read("pwr", &panel(AnnunciatorState::Unspecified)),
            State::Off
        );
        assert_ne!(
            read("pwr", &panel(AnnunciatorState::Unspecified)),
            State::Nominal
        );
        assert_eq!(
            image_path("pwr", State::Off, Phase::Steady),
            "imgs/ann/pwr_off_steady.png"
        );
    }

    #[test]
    fn an_ordinal_this_build_has_never_heard_of_reads_off() {
        let mut frame = panel(AnnunciatorState::MajorOn);
        frame
            .vehicle
            .as_mut()
            .and_then(|v| v.state.as_mut())
            .and_then(|s| s.annunciators.as_mut())
            .expect("the panel is present")
            .pwr = 99;
        assert_eq!(read("pwr", &frame), State::Off);
    }

    #[test]
    fn an_absent_vehicle_reads_off_rather_than_inventing_a_lamp() {
        assert_eq!(
            read("pwr", &TelemetryStreamResponse::default()),
            State::Off,
            "an absent section must not light a lamp"
        );
    }

    #[test]
    fn the_ten_systems_are_exactly_the_catalogs_lamps() {
        let from_catalog: Vec<&str> = sc_field_catalog::FIELDS
            .iter()
            .filter_map(|def| def.id.strip_prefix(FIELD_PREFIX))
            .collect();
        assert_eq!(from_catalog, SYSTEMS);
    }

    #[tokio::test(start_paused = true)]
    async fn the_major_phase_flips_every_tick_and_the_minor_every_second_tick() {
        let mut tick = RenderTick::new();
        let outbox = Outbox::default();

        let keys = registry(&["pwr", "wpn"]);
        for context in keys.keys() {
            outbox.register(context);
        }

        let mut major = Vec::new();
        let mut minor = Vec::new();
        let frame = panel(AnnunciatorState::MajorFlashing);
        let start = Instant::now();

        for pass in 0..8u64 {
            let at = start + TICK * u32::try_from(pass).expect("fits");
            tick.pass(Some(&frame), true, &keys, &outbox, at);

            let phase = FlashPhase::at(pass);
            major.push(Phase::resolve(State::FlashMajor, phase, false));
            minor.push(Phase::resolve(State::FlashMinor, phase, false));
        }

        use Phase::{Dark, Lit};
        assert_eq!(major, [Lit, Dark, Lit, Dark, Lit, Dark, Lit, Dark]);
        assert_eq!(minor, [Lit, Lit, Dark, Dark, Lit, Lit, Dark, Dark]);
    }

    #[tokio::test(start_paused = true)]
    async fn a_flashing_lamp_repaints_on_every_tick_and_a_steady_one_only_once() {
        let mut tick = RenderTick::new();
        let outbox = Outbox::default();
        let keys = registry(&["pwr"]);
        outbox.register("pwr");

        let flashing = panel(AnnunciatorState::MajorFlashing);
        let start = Instant::now();
        let mut paths = Vec::new();
        for pass in 0..4u64 {
            let at = start + TICK * u32::try_from(pass).expect("fits");
            tick.pass(Some(&flashing), true, &keys, &outbox, at);
            paths.extend(drain(&outbox).into_iter().map(|(_, path)| path));
        }
        assert_eq!(
            paths,
            [
                "imgs/ann/pwr_flash-major_on.png",
                "imgs/ann/pwr_flash-major_off.png",
                "imgs/ann/pwr_flash-major_on.png",
                "imgs/ann/pwr_flash-major_off.png",
            ]
        );

        let steady = panel(AnnunciatorState::MajorOn);
        tick.pass(Some(&steady), true, &keys, &outbox, start);
        assert_eq!(
            drain(&outbox),
            vec![(
                "pwr".to_owned(),
                "imgs/ann/pwr_warning_steady.png".to_owned()
            )]
        );
        for pass in 5..20u64 {
            let at = start + TICK * u32::try_from(pass).expect("fits");
            tick.pass(Some(&steady), true, &keys, &outbox, at);
        }
        assert!(
            drain(&outbox).is_empty(),
            "a steady lamp must not repaint on the flash clock"
        );
    }

    #[tokio::test(start_paused = true)]
    async fn every_flashing_key_shares_one_phase() {
        let mut tick = RenderTick::new();
        let outbox = Outbox::default();
        let keys = registry(&SYSTEMS);
        for context in keys.keys() {
            outbox.register(context);
        }

        let frame = panel(AnnunciatorState::MajorFlashing);
        let start = Instant::now();
        for pass in 0..6u64 {
            let at = start + TICK * u32::try_from(pass).expect("fits");
            tick.pass(Some(&frame), true, &keys, &outbox, at);

            let shown = drain(&outbox);
            assert_eq!(shown.len(), SYSTEMS.len(), "pass {pass}");

            let phases: std::collections::BTreeSet<&str> = shown
                .iter()
                .map(|(_, path)| {
                    path.rsplit_once('_')
                        .expect("<system>_<state>_<phase>.png")
                        .1
                })
                .collect();
            assert_eq!(phases.len(), 1, "pass {pass}: keys skewed — {shown:?}");
        }
    }

    #[tokio::test(start_paused = true)]
    async fn stale_emits_once_to_art_that_is_not_the_major_on_art() {
        let mut tick = RenderTick::new();
        let outbox = Outbox::default();
        let keys = registry(&SYSTEMS);
        for context in keys.keys() {
            outbox.register(context);
        }

        let frozen = panel(AnnunciatorState::MajorFlashing);
        let start = Instant::now();
        let mut after_stale = Vec::new();
        let mut stale_pass = None;

        for pass in 0..200u64 {
            let at = start + TICK * u32::try_from(pass).expect("fits");
            let outcome = tick.pass(Some(&frozen), true, &keys, &outbox, at);
            if outcome.stale_changed == Some(true) {
                stale_pass = Some(pass);
            }
            let shown = drain(&outbox);
            if stale_pass.is_some() {
                after_stale.push((pass, shown));
            }
        }

        let stale_pass = stale_pass.expect("a frozen frame goes stale");
        let (transition, transition_shown) = after_stale.remove(0);
        assert_eq!(transition, stale_pass);
        assert_eq!(
            transition_shown.len(),
            SYSTEMS.len(),
            "exactly one emit per annunciator on the STALE transition"
        );

        for (context, path) in &transition_shown {
            assert_eq!(path, &format!("imgs/ann/{context}_flash-major_stale.png"));
            assert_ne!(
                path,
                &image_path(context, State::Warning, Phase::Steady),
                "the stale frame must not be the `major_on` art"
            );
            assert_ne!(path, &image_path(context, State::FlashMajor, Phase::Lit));
            assert_ne!(path, &image_path(context, State::FlashMajor, Phase::Dark));
        }

        for (pass, shown) in &after_stale {
            assert!(
                shown.is_empty(),
                "pass {pass} kept emitting while stale: {shown:?}"
            );
        }
    }

    #[tokio::test(start_paused = true)]
    async fn fresh_data_starts_the_blink_again() {
        let mut tick = RenderTick::new();
        let outbox = Outbox::default();
        let keys = registry(&["pwr"]);
        outbox.register("pwr");

        let frozen = panel(AnnunciatorState::MajorFlashing);
        let start = Instant::now();
        for pass in 0..100u64 {
            let at = start + TICK * u32::try_from(pass).expect("fits");
            tick.pass(Some(&frozen), true, &keys, &outbox, at);
            drain(&outbox);
        }
        assert!(tick.is_stale());

        let moving = panel(AnnunciatorState::MinorFlashing);
        let at = start + TICK * 101;
        tick.pass(Some(&moving), true, &keys, &outbox, at);
        assert!(!tick.is_stale());
        assert_eq!(
            drain(&outbox)
                .into_iter()
                .map(|(_, path)| path)
                .collect::<Vec<_>>(),
            ["imgs/ann/pwr_flash-minor_on.png"]
        );
    }

    #[tokio::test(start_paused = true)]
    async fn a_key_with_no_system_chosen_paints_nothing() {
        let mut tick = RenderTick::new();
        let outbox = Outbox::default();
        let keys: HashMap<String, KeyInstance> = [
            (
                "unconfigured".to_owned(),
                KeyInstance::new(ANNUNCIATOR, "DEVICE0", json!({})),
            ),
            ("nonsense".to_owned(), key("not_a_system")),
        ]
        .into_iter()
        .collect();
        for context in keys.keys() {
            outbox.register(context);
        }

        let outcome = tick.pass(
            Some(&panel(AnnunciatorState::MajorOn)),
            true,
            &keys,
            &outbox,
            Instant::now(),
        );
        assert_eq!(outcome.enqueued, 0);
    }

    #[test]
    fn every_frame_the_key_can_ask_for_is_bundled() {
        let bundle = super::bundle();
        let states = [
            State::Off,
            State::Nominal,
            State::Caution,
            State::Warning,
            State::FlashMinor,
            State::FlashMajor,
        ];

        let mut missing = Vec::new();
        let mut checked = 0;
        for system in SYSTEMS {
            for state in states {
                let phases: &[Phase] = if state.is_flashing() {
                    &[Phase::Lit, Phase::Dark, Phase::Stale]
                } else {
                    &[Phase::Steady, Phase::Stale]
                };
                for phase in phases {
                    let relative = image_path(system, state, *phase);
                    checked += 1;
                    if !bundle.join(&relative).is_file() {
                        missing.push(relative);
                    }
                }
            }
        }

        assert_eq!(checked, 140, "10 systems x (8 live + 6 stale)");
        assert!(
            missing.is_empty(),
            "run `cargo xtask ann-art`; missing {missing:?}"
        );
    }

    #[test]
    fn the_stale_art_differs_from_the_live_art_on_disk() {
        let bundle = super::bundle();
        let read = |relative: String| std::fs::read(bundle.join(relative)).expect("bundled art");

        for system in SYSTEMS {
            let stale = read(image_path(system, State::FlashMajor, Phase::Stale));
            assert_ne!(
                stale,
                read(image_path(system, State::Warning, Phase::Steady)),
                "{system}: the stale frame is byte-identical to `major_on`"
            );
            assert_ne!(
                stale,
                read(image_path(system, State::FlashMajor, Phase::Lit)),
                "{system}: the stale frame is the lit blink frame"
            );
            assert_ne!(
                stale,
                read(image_path(system, State::Off, Phase::Steady)),
                "{system}: the stale frame is an unlit lamp"
            );
        }
    }
}
