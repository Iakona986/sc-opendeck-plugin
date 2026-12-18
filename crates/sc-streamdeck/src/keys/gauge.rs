//! The gauge / readout key: one catalog field, always rasterised; absence never renders as `0`.

use std::collections::{HashMap, VecDeque};

use sc_field_catalog::{FieldDef, Value, NO_DATA};
use serde_json::Value as Json;

use crate::keys::KeyInstance;
use crate::outbound::KeyUpdate;
use crate::render::gauge::{self, keys, Band, Gauge, GaugeStyle, Layout};
use crate::render::stale::Veil;
use crate::render::zones::Thresholds;
use crate::render::{art, meter, Layer};
use crate::style::{self, Face, FaceKind};
use crate::tick::{RenderContext, TICK};

#[derive(Clone, Debug, PartialEq)]
pub struct Readout {
    value: String,
    label: String,
    label_custom: bool,
    caption: String,
    bucket: Option<u8>,
    band: Band,
    style: GaugeStyle,
    history: Vec<Option<u8>>,
    face: Face,
    veil: Option<Veil>,
    ekg: Option<gauge::Ekg>,
    trail: Option<gauge::Trail>,
    tape: Option<gauge::TapeReading>,
    meter: Option<meter::Reading>,
    effect_step: Option<u8>,
}

impl Readout {
    #[must_use]
    pub fn digest(&self) -> String {
        let mut digest = self.as_gauge().digest();
        if self.style.label_show && self.label_custom {
            digest.push('\u{1f}');
            digest.push_str(&self.label);
        }
        if self.veil.is_some() {
            digest.push('\u{1f}');
            digest.push_str(Veil::digest(self.veil));
        }
        digest
    }

    #[must_use]
    pub fn commands(&self, context: &str) -> Option<Vec<sd_protocol::Outbound>> {
        let beneath = self
            .face
            .background
            .as_deref()
            .and_then(art::load_background);
        let fallback;
        let mut gauge = self.as_gauge();
        if beneath.is_none() && self.face.background.is_some() {
            fallback = Face {
                background: None,
                opacity: crate::style::DEFAULT_OPACITY,
                ..self.face.clone() // clone: the rare missing-file path, never the steady state
            };
            gauge.face = Some(&fallback);
        }
        let document = gauge.render(beneath.is_some());

        let layers: Vec<_> = beneath.as_deref().map(Layer::opaque).into_iter().collect();
        match document.png_image_veiled(&layers, self.veil) {
            Ok(image) => Some(vec![sd_protocol::Outbound::set_image(context, image)]),
            Err(error) => {
                debug_assert!(false, "the gauge document failed to render: {error}");
                None
            }
        }
    }

    fn as_gauge(&self) -> Gauge<'_> {
        Gauge {
            label: &self.label,
            value: &self.value,
            caption: &self.caption,
            bucket: self.bucket,
            band: self.band,
            style: self.style,
            history: &self.history,
            face: Some(&self.face),
            ekg: self.ekg,
            trail: self.trail,
            tape: self.tape,
            meter: self.meter,
            effect_step: self.effect_step,
        }
    }
}

#[derive(Debug, Default)]
pub struct Histories {
    keys: HashMap<String, History>,
}

#[derive(Debug, Default)]
struct History {
    samples: VecDeque<Option<f64>>,
    last: Option<u64>,
    beat: Option<(u64, f64)>,
    droop: Option<Droop>,
}

#[derive(Debug, Clone, Copy)]
struct Droop {
    fill: f32,
    lead: f32,
    hold: u8,
    rising: u8,
}

impl Droop {
    const HOLD: u8 = 6;
    const RISING: u8 = 12;
    const EPSILON: f32 = 0.0005;

    fn at(fill: f32) -> Self {
        Self {
            fill,
            lead: fill,
            hold: 0,
            rising: 0,
        }
    }

    fn advance(&mut self, target: f32) {
        if target < self.fill - Self::EPSILON {
            self.lead = self.lead.max(self.fill);
            self.fill = target;
            self.hold = Self::HOLD;
            self.rising = 0;
        } else if target > self.fill + Self::EPSILON {
            self.lead = target;
            self.rising = Self::RISING;
            self.fill = (self.fill + ((target - self.fill) * 0.15).max(0.006)).min(target);
        } else {
            self.fill = target;
            self.rising = self.rising.saturating_sub(1);
        }

        if self.rising > 0 {
            self.lead = self.lead.max(self.fill);
        } else if self.hold > 0 {
            self.hold -= 1;
        } else if self.lead > self.fill {
            self.lead = (self.lead - ((self.lead - self.fill) * 0.2).max(0.008)).max(self.fill);
        }
    }

    fn trail(self) -> gauge::Trail {
        gauge::Trail {
            fill: self.fill,
            lead: self.lead.max(self.fill),
            rising: self.rising > 0,
        }
    }
}

impl Histories {
    pub fn retain(&mut self, live: impl Fn(&str) -> bool) {
        self.keys.retain(|context, _| live(context));
    }

    fn sample(
        &mut self,
        context: &str,
        reading: Option<f64>,
        tick: u64,
        interval_ticks: u64,
        capacity: usize,
        range: Option<(f64, f64)>,
    ) -> Vec<Option<u8>> {
        let history = match self.keys.get_mut(context) {
            Some(history) => history,
            None => self.keys.entry(context.to_owned()).or_default(),
        };
        let due = history
            .last
            .is_none_or(|last| tick.wrapping_sub(last) >= interval_ticks);
        if due {
            history.last = Some(tick);
            history.samples.push_back(reading);
        } else if let (Some(newest), Some(reading)) = (history.samples.back_mut(), reading) {
            *newest = Some(reading);
        }
        while history.samples.len() > capacity {
            history.samples.pop_front();
        }
        levels(&history.samples, range)
    }

    fn beats(&mut self, context: &str, tick: u64, bpm: f64) -> f64 {
        let history = match self.keys.get_mut(context) {
            Some(history) => history,
            None => self.keys.entry(context.to_owned()).or_default(),
        };
        let (last, beats) = history.beat.unwrap_or((tick, 0.0));
        #[allow(clippy::cast_precision_loss)] // ticks since the last pass
        let elapsed = tick.wrapping_sub(last) as f64 * TICK.as_secs_f64();
        let beats = beats + elapsed * bpm / 60.0;
        history.beat = Some((tick, beats));
        beats
    }

    fn droop(&mut self, context: &str, target: Option<f32>, frozen: bool) -> Option<gauge::Trail> {
        let history = match self.keys.get_mut(context) {
            Some(history) => history,
            None => self.keys.entry(context.to_owned()).or_default(),
        };
        let Some(target) = target else {
            history.droop = None;
            return None;
        };
        let droop = history.droop.get_or_insert_with(|| Droop::at(target));
        if !frozen {
            droop.advance(target);
        }
        Some(droop.trail())
    }

    #[cfg(test)]
    fn len(&self, context: &str) -> usize {
        self.keys
            .get(context)
            .map_or(0, |history| history.samples.len())
    }
}

fn levels(samples: &VecDeque<Option<f64>>, range: Option<(f64, f64)>) -> Vec<Option<u8>> {
    let (low, high) = range.unwrap_or_else(|| {
        let (low, high) = samples
            .iter()
            .flatten()
            .fold((f64::INFINITY, f64::NEG_INFINITY), |(lo, hi), v| {
                (lo.min(*v), hi.max(*v))
            });
        if !low.is_finite() {
            return (0.0, 1.0);
        }
        let span = (high - low).max(high.abs().max(1.0) * 0.02);
        (low - span * 0.08, high + span * 0.08)
    });
    let span = (high - low).max(f64::EPSILON);
    samples
        .iter()
        .map(|sample| {
            #[allow(clippy::cast_possible_truncation)] // a fraction of full scale
            sample.map(|value| gauge::level(((value - low) / span) as f32))
        })
        .collect()
}

/// What this key should show, or `None` with no field configured, leaving the manifest art.
#[must_use]
pub fn evaluate(key: &KeyInstance, ctx: &RenderContext<'_>) -> Option<Readout> {
    let def = sc_field_catalog::field(crate::settings::field_id(&key.settings)?)?;
    let value = ctx.frame.and_then(|frame| def.read(frame));
    let style = GaugeStyle::from_settings(&key.settings, Layout::default_for(def));
    let mut readout = readout(def, value, &key.settings, style, ctx.dead, Vec::new());
    readout.veil = ctx.veil();
    Some(readout)
}

fn readout(
    def: &'static FieldDef,
    value: Option<Value<'_>>,
    settings: &Json,
    style: GaugeStyle,
    dead: bool,
    history: Vec<Option<u8>>,
) -> Readout {
    let face = Face::from_settings(settings, dead, FaceKind::Drawn);
    let custom = style::text(settings, keys::LABEL_TEXT);
    let label = custom.unwrap_or(def.label).to_owned();
    let label_custom = custom.is_some();
    let caption = style::text(settings, keys::CAPTION)
        .unwrap_or_default()
        .to_owned();

    let Some(value) = value else {
        return Readout {
            value: NO_DATA.to_owned(),
            label,
            label_custom,
            caption,
            bucket: None,
            band: Band::Absent,
            style,
            history,
            face,
            veil: None,
            ekg: None,
            trail: None,
            tape: None,
            meter: None,
            effect_step: None,
        };
    };

    let text = crate::number::NumberFormat::from_settings(settings)
        .format(def, value, |text| is_absent(def, text));
    let absent = is_absent(def, &text);

    Readout {
        value: text,
        label,
        label_custom,
        caption,
        bucket: (!absent).then(|| fill(def, value, settings)).flatten(),
        band: if absent {
            Band::Absent
        } else {
            gauge::displayed(def, value).map_or(Band::Nominal, |shown| {
                Thresholds::for_key(def, settings, style.zones)
                    .level(shown)
                    .into()
            })
        },
        style,
        history,
        face,
        veil: None,
        ekg: None,
        trail: None,
        tape: None,
        meter: None,
        effect_step: None,
    }
}

fn fill(def: &FieldDef, value: Value<'_>, settings: &Json) -> Option<u8> {
    fraction(def, value, settings).map(gauge::bucket)
}

fn fraction(def: &FieldDef, value: Value<'_>, settings: &Json) -> Option<f32> {
    if let (Some(range), Some(shown)) = (bounds(settings), gauge::displayed(def, value)) {
        #[allow(clippy::cast_possible_truncation)] // a fraction of full scale
        return Some(((shown - range.0) / (range.1 - range.0)) as f32);
    }
    gauge::fraction(def, value)
}

fn bounds(settings: &Json) -> Option<(f64, f64)> {
    let low = style::number(settings, keys::RANGE_MIN)?;
    let high = style::number(settings, keys::RANGE_MAX)?;
    (high > low).then_some((low, high))
}

fn meter_reading(
    def: &FieldDef,
    value: Value<'_>,
    settings: &Json,
    style: &GaugeStyle,
    now: f64,
    moving: bool,
) -> Option<meter::Reading> {
    let shown = gauge::displayed(def, value)?;
    let range = bounds(settings).or_else(|| gauge::natural_range(def, value));
    let needle = matches!(style.visual, gauge::Visual::Vu | gauge::Visual::Led);
    let log = style.meter_log.unwrap_or(needle && range.is_none());
    let (low, high) = range.unwrap_or(if log {
        (0.001, 10.0)
    } else {
        (0.0, (shown.abs() * 2.0).max(1.0))
    });
    let words = if def.id == "body_temp" {
        ["HYPO", "NORMAL", "HYPER"]
    } else if def.unit.is_some_and(|unit| unit.contains('°')) {
        ["COLD", "NORMAL", "HOT"]
    } else {
        ["LOW", "NORMAL", "HIGH"]
    };
    Some(meter::Reading {
        value: shown,
        low,
        high,
        log,
        thresholds: Thresholds::for_key(def, settings, style.zones),
        words,
        unit: def.unit,
        now,
        moving,
    })
}

fn is_absent(def: &FieldDef, text: &str) -> bool {
    text == NO_DATA
        || def.zero_sentinel == Some(text)
        || def.sentinel.is_some_and(|s| s.render == text)
}

#[must_use]
pub fn render(
    context: &str,
    key: &KeyInstance,
    ctx: &RenderContext<'_>,
    histories: &mut Histories,
    already_showing: impl FnOnce(&str) -> bool,
) -> Option<KeyUpdate> {
    let def = sc_field_catalog::field(crate::settings::field_id(&key.settings)?)?;
    let value = ctx.frame.and_then(|frame| def.read(frame));

    let style = GaugeStyle::from_settings(&key.settings, Layout::default_for(def));
    let history = if style.is_graph() {
        use sc_field_catalog::Shape;
        let graphable = matches!(
            def.shape,
            Shape::F32 | Shape::I32 | Shape::I64 | Shape::U32 | Shape::Gauge
        );
        if graphable {
            let reading = value.and_then(|value| gauge::displayed(def, value));
            let range =
                bounds(&key.settings).or_else(|| value.and_then(|v| gauge::natural_range(def, v)));
            let interval =
                (gauge::graph_interval_ms(&key.settings) / TICK.as_millis() as u64).max(1);
            histories.sample(
                context,
                reading,
                ctx.tick,
                interval,
                usize::from(style.graph_points),
                range,
            )
        } else {
            Vec::new()
        }
    } else {
        Vec::new()
    };

    let mut readout = readout(def, value, &key.settings, style, ctx.dead, history);
    readout.veil = ctx.veil();
    if readout.band == Band::Crit && style.crit_effect != gauge::CritEffect::Steady && !ctx.stale {
        #[allow(clippy::cast_possible_truncation)] // below EFFECT_STEPS
        let step = (ctx.tick % u64::from(gauge::EFFECT_STEPS)) as u8;
        readout.effect_step = Some(step);
    }
    if style.droop && matches!(style.visual, gauge::Visual::Progress | gauge::Visual::Ring) {
        let target = value
            .filter(|_| readout.bucket.is_some())
            .and_then(|value| fraction(def, value, &key.settings))
            .map(|fraction| fraction.clamp(0.0, 1.0));
        readout.trail = histories.droop(context, target, ctx.stale);
    }
    if style.visual == gauge::Visual::Tape && readout.band != Band::Absent {
        readout.tape = value.and_then(|value| {
            let shown = gauge::displayed(def, value)?;
            let range = bounds(&key.settings).or_else(|| gauge::natural_range(def, value));
            #[allow(clippy::cast_possible_truncation)] // a step on a key's scale
            let step = range.map_or_else(
                || crate::render::tape::step_for(shown as f32),
                |(low, high)| crate::render::tape::nice_step(((high - low) / 10.0) as f32),
            );
            Some(gauge::TapeReading {
                value: shown,
                step: f64::from(step),
                unit: def.unit,
            })
        });
    }
    if style.visual == gauge::Visual::Ekg {
        let bpm = if ctx.dead {
            0.0
        } else {
            value
                .and_then(|value| gauge::displayed(def, value))
                .filter(|bpm| bpm.is_finite() && *bpm > 0.0)
                .map_or(0.0, |bpm| bpm.min(300.0))
        };
        #[allow(clippy::cast_precision_loss)] // the render clock, in seconds
        let now = ctx.tick as f64 * TICK.as_secs_f64();
        readout.ekg = Some(gauge::Ekg {
            bpm,
            beats: histories.beats(context, ctx.tick, bpm),
            now,
            moving: value.is_some() && !ctx.stale,
        });
    }
    if style.is_meter() && readout.band != Band::Absent {
        #[allow(clippy::cast_precision_loss)] // the render clock, in seconds
        let now = ctx.tick as f64 * TICK.as_secs_f64();
        readout.meter = value.and_then(|value| {
            meter_reading(
                def,
                value,
                &key.settings,
                &style,
                now,
                !ctx.stale && !ctx.dead,
            )
        });
    }
    let digest = readout.digest();
    if already_showing(&digest) {
        return None;
    }

    Some(KeyUpdate::new(
        key.kind.drain_class(),
        digest,
        readout.commands(context)?,
    ))
}

#[cfg(test)]
mod tests {
    use super::*;
    use sc_telemetry_proto::v1::{
        ActorFrame, ActorState, ActorVitals, TelemetryStreamResponse, VehicleFlight,
        VehicleFlightInstruments, VehicleFrame, VehicleState,
    };
    use sd_protocol::{ImageSource, Outbound};
    use serde_json::json;

    use crate::tick::FlashPhase;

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
        KeyInstance::new(crate::keys::GAUGE, "DEVICE0", settings)
    }

    fn fuel(ratio: f32) -> TelemetryStreamResponse {
        TelemetryStreamResponse {
            vehicle: Some(VehicleFrame {
                state: Some(VehicleState {
                    flight: Some(VehicleFlight {
                        instruments: Some(VehicleFlightInstruments {
                            hydrogen_fuel: ratio,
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

    fn vitals(heart_rate: f32) -> TelemetryStreamResponse {
        TelemetryStreamResponse {
            actor: Some(ActorFrame {
                vitals: Some(ActorVitals {
                    heart_rate,
                    ..ActorVitals::default()
                }),
                ..ActorFrame::default()
            }),
            ..TelemetryStreamResponse::default()
        }
    }

    fn never_showing(_: &str) -> bool {
        false
    }

    #[test]
    fn a_field_is_chosen_by_id_and_read_only_is_fine() {
        let frame = fuel(0.734);
        let readout = evaluate(&key(json!({ "field_id": "h2_fuel" })), &ctx(Some(&frame)))
            .expect("h2_fuel is in the catalog");
        assert_eq!(readout.value, "73%");
        assert_eq!(readout.label, "H2 FUEL");
        assert_eq!(readout.bucket, Some(15));
        assert_eq!(readout.band, Band::Nominal);
    }

    #[test]
    fn an_unconfigured_or_unknown_field_paints_nothing() {
        let frame = fuel(0.5);
        assert!(evaluate(&key(json!({})), &ctx(Some(&frame))).is_none());
        assert!(evaluate(&key(json!({ "field_id": "nope" })), &ctx(Some(&frame))).is_none());
    }

    #[test]
    fn an_absent_section_reads_no_data_and_never_a_zero() {
        let frame = vitals(60.0);
        let readout = evaluate(&key(json!({ "field_id": "h2_fuel" })), &ctx(Some(&frame)))
            .expect("configured");
        assert_eq!(readout.value, NO_DATA);
        assert_ne!(readout.value, "0");
        assert_eq!(readout.bucket, None, "an empty bar is a reading");
        assert_eq!(readout.band, Band::Absent);
        assert_eq!(readout.digest(), NO_DATA);
    }

    #[test]
    fn no_frame_at_all_reads_no_data_too() {
        let readout = evaluate(&key(json!({ "field_id": "alt" })), &ctx(None)).expect("configured");
        assert_eq!(readout.value, NO_DATA);
        assert_eq!(readout.band, Band::Absent);
    }

    #[test]
    fn a_zero_the_catalog_reads_as_unknown_is_absent_not_a_balance_of_zero() {
        let frame = TelemetryStreamResponse {
            actor: Some(ActorFrame {
                state: Some(ActorState::default()),
                ..ActorFrame::default()
            }),
            ..TelemetryStreamResponse::default()
        };
        let readout =
            evaluate(&key(json!({ "field_id": "uec" })), &ctx(Some(&frame))).expect("configured");
        assert_eq!(readout.value, "---");
        assert_eq!(readout.band, Band::Absent);
        assert_eq!(readout.bucket, None);
    }

    #[test]
    fn an_altitude_in_space_is_absent_rather_than_nominal() {
        let frame = TelemetryStreamResponse {
            vehicle: Some(VehicleFrame {
                state: Some(VehicleState {
                    flight: Some(VehicleFlight {
                        instruments: Some(VehicleFlightInstruments {
                            altitude: None,
                            ..VehicleFlightInstruments::default()
                        }),
                        ..VehicleFlight::default()
                    }),
                    ..VehicleState::default()
                }),
            }),
            ..TelemetryStreamResponse::default()
        };
        let readout =
            evaluate(&key(json!({ "field_id": "alt" })), &ctx(Some(&frame))).expect("configured");
        assert_eq!(readout.value, NO_DATA);
        assert_eq!(readout.band, Band::Absent);
    }

    #[test]
    fn the_layout_defaults_by_kind_and_can_be_overridden() {
        let frame = fuel(0.5);
        let by_kind = evaluate(&key(json!({ "field_id": "h2_fuel" })), &ctx(Some(&frame)))
            .expect("configured");
        assert_eq!(by_kind.style, GaugeStyle::from_layout(Layout::NumberBar));

        let chosen = evaluate(
            &key(json!({ "field_id": "h2_fuel", "layout": "bar" })),
            &ctx(Some(&frame)),
        )
        .expect("configured");
        assert_eq!(chosen.style, GaugeStyle::from_layout(Layout::Bar));

        let unknown = evaluate(
            &key(json!({ "field_id": "h2_fuel", "layout": "hologram" })),
            &ctx(Some(&frame)),
        )
        .expect("configured");
        assert_eq!(unknown.style, GaugeStyle::from_layout(Layout::NumberBar));
    }

    #[test]
    fn the_key_emits_a_rasterised_png_and_nothing_else() {
        let frame = fuel(0.734);
        let update = render(
            "ctx-1",
            &key(json!({ "field_id": "h2_fuel" })),
            &ctx(Some(&frame)),
            &mut Histories::default(),
            never_showing,
        )
        .expect("a configured gauge paints");

        assert_eq!(update.digest, "73%\u{1f}b15");
        assert_eq!(update.commands.len(), 1);
        match &update.commands[0] {
            Outbound::SetImage { context, payload } => {
                assert_eq!(context, "ctx-1");
                match &payload.image {
                    ImageSource::Base64(uri) => {
                        assert!(uri.starts_with("data:image/png;base64,"), "{uri:.40}");
                    }
                    other => panic!("expected a data URI, got {other:?}"),
                }
            }
            other => panic!("expected setImage, got {other:?}"),
        }
    }

    #[test]
    fn a_key_already_showing_the_digest_is_not_rasterised_again() {
        let frame = fuel(0.734);
        let skipped = render(
            "ctx-1",
            &key(json!({ "field_id": "h2_fuel" })),
            &ctx(Some(&frame)),
            &mut Histories::default(),
            |digest| digest == "73%\u{1f}b15",
        );
        assert!(skipped.is_none());
    }

    #[test]
    fn a_missing_background_still_paints_the_readout() {
        let _art = art::exclusive();

        let frame = fuel(0.5);
        let update = render(
            "ctx-1",
            &key(json!({ "field_id": "h2_fuel", "background": "imgs/bg/not-here.png" })),
            &ctx(Some(&frame)),
            &mut Histories::default(),
            never_showing,
        )
        .expect("the readout survives its missing art");
        assert_eq!(update.commands.len(), 1);
    }

    #[test]
    fn changing_the_background_changes_the_digest() {
        let frame = fuel(0.5);
        let plain = evaluate(&key(json!({ "field_id": "h2_fuel" })), &ctx(Some(&frame)))
            .expect("configured");
        let dressed = evaluate(
            &key(json!({ "field_id": "h2_fuel", "background": "imgs/bg/cockpit.png" })),
            &ctx(Some(&frame)),
        )
        .expect("configured");
        assert_ne!(plain.digest(), dressed.digest());
    }

    #[test]
    fn sub_bucket_drift_produces_one_digest() {
        let mut digests = std::collections::HashSet::new();
        for step in 0..500 {
            let frame = fuel(step as f32 / 500.0);
            let readout = evaluate(
                &key(json!({ "field_id": "h2_fuel", "layout": "bar", "zones": "off" })),
                &ctx(Some(&frame)),
            )
            .expect("configured");
            digests.insert(readout.digest());
        }
        assert_eq!(digests.len(), usize::from(gauge::BAR_BUCKETS) + 1);
    }

    #[test]
    fn an_overlong_value_still_produces_a_key_sized_image() {
        let readout = Readout {
            value: format!("{:.1}", f64::from(f32::MAX)),
            label: "VSI".to_owned(),
            label_custom: false,
            caption: String::new(),
            bucket: None,
            band: Band::Nominal,
            style: GaugeStyle::default(),
            history: Vec::new(),
            face: Face::plain(),
            veil: None,
            ekg: None,
            trail: None,
            tape: None,
            meter: None,
            effect_step: None,
        };
        let commands = readout.commands("ctx-1").expect("renders");
        assert_eq!(commands.len(), 1);
    }

    #[tokio::test(start_paused = true)]
    async fn a_graph_samples_on_its_interval_and_keeps_its_window() {
        let mut histories = Histories::default();
        let key = key(json!({
            "field_id": "h2_fuel",
            "visual": "line",
            "graph_points": 6,
            "graph_interval_ms": 150,
        }));
        let mut digests = Vec::new();
        for tick in 0..40u64 {
            let frame = fuel((tick as f32 / 40.0).min(1.0));
            let context = RenderContext {
                tick,
                ..ctx(Some(&frame))
            };
            if let Some(update) = render("g", &key, &context, &mut histories, never_showing) {
                digests.push(update.digest);
            }
        }
        assert_eq!(histories.len("g"), 6);
        assert!(digests.iter().all(|d| d.contains("\u{1f}h")), "{digests:?}");

        histories.retain(|_| false);
        assert_eq!(histories.len("g"), 0);
    }

    fn run(droop: &mut Droop, target: f32, passes: usize) -> Vec<gauge::Trail> {
        (0..passes)
            .map(|_| {
                droop.advance(target);
                droop.trail()
            })
            .collect()
    }

    #[test]
    fn a_loss_drops_the_fill_at_once_lingers_then_drains() {
        let mut droop = Droop::at(0.8);
        let trails = run(&mut droop, 0.5, 40);
        assert!(
            (trails[0].fill - 0.5).abs() < 1e-6,
            "the fill drops at once"
        );
        assert!(!trails[0].rising);
        let held = usize::from(Droop::HOLD);
        assert!(trails[..held].iter().all(|t| (t.lead - 0.8).abs() < 1e-6));
        assert!(trails[held].lead < 0.8);
        assert!(trails.windows(2).all(|pair| pair[1].lead <= pair[0].lead));
        assert!(
            (trails[39].lead - 0.5).abs() < 1e-6,
            "drained: {:?}",
            trails[39]
        );
    }

    #[test]
    fn a_gain_flows_up_in_the_regen_colour_and_settles() {
        let mut droop = Droop::at(0.3);
        let trails = run(&mut droop, 0.7, 60);
        assert!(trails[0].rising);
        assert!(
            (trails[0].lead - 0.7).abs() < 1e-6,
            "the far end jumps to the value"
        );
        assert!(
            trails[0].fill > 0.3 && trails[0].fill < 0.7,
            "the fill flows"
        );
        assert!(trails.windows(2).all(|pair| pair[1].fill >= pair[0].fill));
        let last = trails[59];
        assert!(
            (last.fill - 0.7).abs() < 1e-6 && !last.rising,
            "settled: {last:?}"
        );
    }

    #[test]
    fn a_steady_regeneration_stays_in_the_regen_colour() {
        let mut droop = Droop::at(0.2);
        let mut target = 0.2;
        for pass in 0..60 {
            if pass % 3 == 0 {
                target += 0.002;
            }
            droop.advance(target);
            if pass > 0 {
                assert!(droop.trail().rising, "pass {pass}");
            }
        }
    }

    #[test]
    fn a_drooping_key_animates_its_digest_and_a_frozen_one_holds() {
        let key =
            key(json!({ "field_id": "h2_fuel", "visual": "progress", "bar_motion": "droop" }));
        let mut histories = Histories::default();
        let full = fuel(0.9);
        let low = fuel(0.4);
        let at = |histories: &mut Histories, frame, tick, stale| {
            let context = RenderContext {
                tick,
                stale,
                ..ctx(Some(frame))
            };
            render("d", &key, &context, histories, never_showing)
                .expect("paints")
                .digest
        };
        let rest = at(&mut histories, &full, 0, false);
        let hit = at(&mut histories, &low, 1, false);
        assert_ne!(rest, hit);
        let frozen = at(&mut histories, &low, 2, true);
        assert_eq!(frozen, at(&mut histories, &low, 3, true));
        let mut seen = vec![frozen];
        for tick in 4..40 {
            seen.push(at(&mut histories, &low, tick, false));
        }
        seen.dedup();
        assert!(seen.len() > 5, "{seen:?}");
        assert_eq!(
            seen.last(),
            Some(&at(&mut histories, &low, 41, false)),
            "settled"
        );
    }

    fn ekg_at(
        histories: &mut Histories,
        frame: Option<&TelemetryStreamResponse>,
        tick: u64,
        tweak: impl FnOnce(&mut RenderContext<'_>),
    ) -> KeyUpdate {
        let key = key(json!({ "field_id": "heart_rate", "visual": "ekg" }));
        let mut context = RenderContext { tick, ..ctx(frame) };
        tweak(&mut context);
        render("e", &key, &context, histories, never_showing).expect("paints")
    }

    #[test]
    fn an_ekg_moves_every_frame_and_its_beat_survives_a_change_of_rate() {
        let mut histories = Histories::default();
        let calm = vitals(60.0);
        let first = ekg_at(&mut histories, Some(&calm), 0, |_| {});
        let second = ekg_at(&mut histories, Some(&calm), 1, |_| {});
        assert_ne!(first.digest, second.digest, "a live trace moves");

        for tick in 2..=40 {
            ekg_at(&mut histories, Some(&calm), tick, |_| {});
        }
        let racing = vitals(120.0);
        ekg_at(&mut histories, Some(&racing), 41, |_| {});
        let (_, beats) = histories.keys["e"].beat.expect("counted");
        assert!((beats - (3.0 + 0.075 * 2.0)).abs() < 1e-6, "{beats}");
    }

    #[test]
    fn an_ekg_flatlines_when_dead_and_holds_still_when_stale_or_absent() {
        let mut histories = Histories::default();
        let frame = vitals(80.0);
        let dead = ekg_at(&mut histories, Some(&frame), 5, |c| c.dead = true);
        let dead_later = ekg_at(&mut histories, Some(&frame), 6, |c| c.dead = true);
        assert_ne!(dead.digest, dead_later.digest);
        let stale = |tick| {
            ekg_at(&mut Histories::default(), Some(&frame), tick, |c| {
                c.stale = true
            })
        };
        assert_eq!(stale(7).digest, stale(8).digest);
        let absent = |tick| ekg_at(&mut Histories::default(), None, tick, |_| {});
        assert_eq!(absent(7).digest, absent(8).digest);
    }

    #[test]
    fn a_text_field_has_nothing_to_graph_and_shows_its_number() {
        let mut histories = Histories::default();
        let frame = fuel(0.5);
        let update = render(
            "g",
            &key(json!({ "field_id": "veh_name", "visual": "bars" })),
            &ctx(Some(&frame)),
            &mut histories,
            never_showing,
        )
        .expect("configured");
        assert!(!update.digest.contains("\u{1f}h"), "{}", update.digest);
        assert_eq!(histories.len("g"), 0);
    }

    #[test]
    fn user_bounds_drive_the_fill_of_an_unbounded_field() {
        let frame = TelemetryStreamResponse {
            vehicle: Some(VehicleFrame {
                state: Some(VehicleState {
                    flight: Some(VehicleFlight {
                        instruments: Some(VehicleFlightInstruments {
                            altitude: Some(500.0),
                            ..VehicleFlightInstruments::default()
                        }),
                        ..VehicleFlight::default()
                    }),
                    ..VehicleState::default()
                }),
            }),
            ..TelemetryStreamResponse::default()
        };
        let plain =
            evaluate(&key(json!({ "field_id": "alt" })), &ctx(Some(&frame))).expect("configured");
        assert_eq!(plain.bucket, None, "altitude has no natural range");

        let bounded = evaluate(
            &key(json!({ "field_id": "alt", "visual": "progress", "range_min": 0, "range_max": "1000" })),
            &ctx(Some(&frame)),
        )
        .expect("configured");
        assert_eq!(bounded.bucket, Some(BAR_HALF));
    }

    const BAR_HALF: u8 = gauge::BAR_BUCKETS / 2;

    #[test]
    fn the_death_tint_changes_the_picture() {
        let frame = fuel(0.5);
        let alive = evaluate(&key(json!({ "field_id": "h2_fuel" })), &ctx(Some(&frame)))
            .expect("configured");
        let dead = evaluate(
            &key(json!({ "field_id": "h2_fuel" })),
            &RenderContext {
                dead: true,
                ..ctx(Some(&frame))
            },
        )
        .expect("configured");
        assert_ne!(alive.digest(), dead.digest());

        let opted_out = evaluate(
            &key(json!({ "field_id": "h2_fuel", "dead_tint": false })),
            &RenderContext {
                dead: true,
                ..ctx(Some(&frame))
            },
        )
        .expect("configured");
        assert_eq!(alive.digest(), opted_out.digest());
    }

    #[test]
    fn a_frozen_stream_holds_the_value_and_marks_it_stale() {
        let frame = fuel(0.5);
        let live = evaluate(&key(json!({ "field_id": "h2_fuel" })), &ctx(Some(&frame)))
            .expect("configured");
        let stale = evaluate(
            &key(json!({ "field_id": "h2_fuel" })),
            &RenderContext {
                stale: true,
                ..ctx(Some(&frame))
            },
        )
        .expect("configured");
        assert_eq!(stale.value, live.value, "a stale frame holds the value");
        assert_ne!(stale.digest(), live.digest(), "and repaints it once, stale");
        assert!(stale.commands("ctx").is_some());
    }

    #[test]
    fn a_custom_label_is_shown_and_digested() {
        let frame = fuel(0.5);
        let custom = evaluate(
            &key(json!({ "field_id": "h2_fuel", "label_text": "Hydrogen" })),
            &ctx(Some(&frame)),
        )
        .expect("configured");
        assert_eq!(custom.label, "Hydrogen");
        assert!(custom.digest().ends_with("Hydrogen"));
    }

    #[test]
    fn the_fields_thresholds_band_a_reading_until_the_key_sets_its_own() {
        let frame = fuel(0.3);
        let band = |settings: Json| {
            evaluate(&key(settings), &ctx(Some(&frame)))
                .expect("configured")
                .band
        };
        assert_eq!(band(json!({ "field_id": "h2_fuel" })), Band::Warn);
        assert_eq!(
            band(json!({ "field_id": "h2_fuel", "zones": "off" })),
            Band::Nominal
        );
        assert_eq!(
            band(json!({ "field_id": "h2_fuel", "zones": "custom", "crit_low": "40" })),
            Band::Crit
        );
        assert_eq!(
            band(json!({ "field_id": "h2_fuel", "zones": "custom" })),
            Band::Nominal,
            "custom with every box empty has no zones"
        );
    }
}
