// SPDX-FileCopyrightText: Cloud Imperium Games
//
// SPDX-License-Identifier: LicenseRef-StarCitizen-Developer-Terms

//! Display formatting. Rule order is load-bearing: sentinel, transform, deadband, summarize, precision.
//! A key then swaps a word for its `short` form.

use crate::{CompactStyle, FieldDef, Kind, Summarize, Value};

/// The text for a value that cannot be shown: a non-finite number, or an empty string on a field
/// without a `zero_sentinel`.
pub const NO_DATA: &str = "—";

const UNKNOWN: &str = "UNKNOWN";

const UNSPECIFIED: &str = "UNSPECIFIED";

/// Where the text appears. The surface decides whether [`format()`] uses the compact key rules
/// and shows the unit.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Surface {
    /// A 72 px Stream Deck key. The text is compact: it applies the field's `compact` overrides
    /// and `short` word forms, and omits the unit except `%`.
    Key,
    /// The Stream Deck touch strip. The text shows the full precision, full words and the unit.
    Touch,
    /// A title or label with room for full text. The text matches [`Surface::Touch`].
    Title,
}

impl Surface {
    fn compact(self) -> bool {
        self == Surface::Key
    }

    fn shows_unit(self) -> bool {
        self != Surface::Key
    }
}

/// Renders `value` as display text with the rules of `def`.
///
/// A number goes through `sentinel`, `transform`, `deadband`, `summarize`, `precision` and
/// `unit`, in that order. A zero number with a `zero_sentinel` and a number with `levels`
/// render as words before `transform`. A bool, enum or string renders as a word.
/// On [`Surface::Key`] the text is compact and has no unit except `%`; [`Surface::Touch`] and
/// [`Surface::Title`] show the unit.
#[must_use]
pub fn format(def: &FieldDef, value: Value<'_>, surface: Surface) -> String {
    let text = full(def, value, surface);
    if surface.compact() {
        if let Some(short) = lookup(def.short, &text) {
            return short.to_string();
        }
    }
    text
}

fn lookup(table: &[(&str, &'static str)], word: &str) -> Option<&'static str> {
    table
        .iter()
        .find(|(from, _)| *from == word)
        .map(|(_, to)| *to)
}

fn full(def: &FieldDef, value: Value<'_>, surface: Surface) -> String {
    match value {
        Value::F32(v) => numeric(def, f64::from(v), surface),
        Value::I32(v) => numeric(def, f64::from(v), surface),
        Value::U32(v) => numeric(def, f64::from(v), surface),
        #[allow(clippy::cast_precision_loss)] // beyond 2^53 aUEC the display is the least of it
        Value::I64(v) => numeric(def, v as f64, surface),
        Value::Gauge { current, .. } => numeric(def, f64::from(current), surface),
        Value::Bool(v) => {
            let word = on_off(v);
            lookup(def.words, word).unwrap_or(word).to_string()
        }
        Value::Availability { enabled, active } => {
            if enabled {
                on_off(active).to_string()
            } else {
                "N/I".to_string()
            }
        }
        Value::Str(v) => {
            let trimmed = v.trim();
            if trimmed.is_empty() {
                def.zero_sentinel.unwrap_or(NO_DATA).to_string()
            } else {
                trimmed.to_string()
            }
        }
        Value::Enum { ordinal, name } => {
            if let Some(word) = name.and_then(|name| lookup(def.words, name)) {
                return word.to_string();
            }
            if ordinal == 0 {
                if let Some(sentinel) = def.zero_sentinel {
                    return sentinel.to_string();
                }
            }
            match name {
                None => UNKNOWN.to_string(),
                Some(UNSPECIFIED) => UNKNOWN.to_string(),
                Some(name) => name.replace('_', " "),
            }
        }
    }
}

/// Returns the same text as [`format()`]. Compare digests to detect a change in what a surface
/// shows.
#[must_use]
pub fn digest(def: &FieldDef, value: Value<'_>, surface: Surface) -> String {
    format(def, value, surface)
}

fn on_off(v: bool) -> &'static str {
    if v {
        "ON"
    } else {
        "OFF"
    }
}

fn numeric(def: &FieldDef, raw: f64, surface: Surface) -> String {
    let compact = surface.compact().then_some(def.compact).flatten();

    if raw == 0.0 {
        if let Some(sentinel) = def.zero_sentinel {
            return sentinel.to_string();
        }
    }
    if let Some(sentinel) = def.sentinel {
        if sentinel.also_non_finite && !raw.is_finite() {
            return sentinel.render.to_string();
        }
        if sentinel.abs_ge.is_some_and(|limit| raw.abs() >= limit) {
            return sentinel.render.to_string();
        }
    }
    if !raw.is_finite() {
        return NO_DATA.to_string();
    }
    if let Some(last) = def.levels.len().checked_sub(1) {
        #[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)] // clamped first
        let index = raw.floor().clamp(0.0, last as f64) as usize;
        return def.levels[index].to_string();
    }

    let mut value = raw;
    if let Some(transform) = def.transform {
        value *= transform.multiply;
    }

    if def.deadband.is_some_and(|band| value.abs() < band) {
        value = 0.0;
    }

    if compact.and_then(|c| c.style) == Some(CompactStyle::SiSuffix) {
        return si_suffix(value);
    }
    let mut precision = compact
        .and_then(|c| c.precision)
        .or(def.precision)
        .unwrap_or(0);
    let mut suffix = "";
    match def.summarize {
        Some(Summarize::Duration) => return duration(value),
        Some(Summarize::Distance) => return distance(value, surface.compact()),
        Some(Summarize::Scale {
            threshold,
            divisor,
            suffix: scale_suffix,
            precision: scale_precision,
        }) if value.abs() >= threshold => {
            value /= divisor;
            suffix = scale_suffix;
            precision = compact
                .and_then(|c| c.summarize_precision)
                .unwrap_or(scale_precision);
        }
        _ => {}
    }

    let group = def.kind == Kind::Count && suffix.is_empty();
    let mut out = fixed(value, usize::from(precision), group);
    out.push_str(suffix);

    if suffix.is_empty() && (surface.shows_unit() || def.unit == Some("%")) {
        if let Some(unit) = def.unit {
            if !unit.starts_with(['°', '%']) {
                out.push(' ');
            }
            out.push_str(unit);
        }
    }
    out
}

fn duration(seconds: f64) -> String {
    #[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)] // clamped to zero first
    let total = seconds.ceil().max(0.0) as u64;
    let (hours, minutes, seconds) = (total / 3600, total % 3600 / 60, total % 60);
    if hours > 0 {
        format!("{hours}:{minutes:02}:{seconds:02}")
    } else {
        format!("{minutes}:{seconds:02}")
    }
}

// Picks the unit on the unrounded value, so 999,960 m reads `1000.0 km`.
fn distance(metres: f64, compact: bool) -> String {
    let metres = if metres > 0.0 { metres } else { 0.0 };
    let (number, unit) = if metres >= 1e9 {
        (to_fixed(metres / 1e9, 2), "Gm")
    } else if metres >= 1e6 {
        (to_fixed(metres / 1e6, 2), "Mm")
    } else if metres >= 1e3 {
        (to_fixed(metres / 1e3, 1), "km")
    } else {
        (to_fixed(metres, 0), "m")
    };
    let gap = if compact { "" } else { " " };
    format!("{number}{gap}{unit}")
}

// JavaScript `toFixed` for a non-negative value: an exact tie rounds up, where Rust rounds to even.
fn to_fixed(value: f64, digits: u8) -> String {
    let value = if is_tie(value, digits) {
        value.next_up()
    } else {
        value
    };
    format!("{value:.*}", usize::from(digits))
}

// Whether `value · 2 · 10^digits` is an odd integer, read exactly from the bits.
fn is_tie(value: f64, digits: u8) -> bool {
    if value <= 0.0 || !value.is_finite() {
        return false;
    }
    let bits = value.to_bits();
    let biased = ((bits >> 52) & 0x7ff) as i32;
    let fraction = bits & ((1u64 << 52) - 1);
    let (mantissa, exponent) = if biased == 0 {
        (fraction, -1074)
    } else {
        (fraction | (1u64 << 52), biased - 1075)
    };
    exponent + mantissa.trailing_zeros() as i32 + 1 + i32::from(digits) == 0
}

/// Formats `value` with `precision` decimals, and with comma thousands separators when `group`
/// is `true`. A non-finite value returns [`NO_DATA`], and a value that rounds to zero has no
/// minus sign.
#[must_use]
pub fn fixed_point(value: f64, precision: u8, group: bool) -> String {
    if !value.is_finite() {
        return NO_DATA.to_string();
    }
    fixed(value, usize::from(precision), group)
}

/// `1_234_567` → `1.23M`: three significant digits, or `precision` decimals. No suffix below 1000.
#[must_use]
pub fn short(value: f64, precision: Option<u8>) -> String {
    if !value.is_finite() {
        return NO_DATA.to_string();
    }
    let Some(precision) = precision else {
        return si_suffix(value);
    };
    const SUFFIXES: [&str; 5] = ["", "k", "M", "B", "T"];
    let mut magnitude = value.abs();
    let mut step = 0;
    while magnitude >= 1000.0 && step + 1 < SUFFIXES.len() {
        magnitude /= 1000.0;
        step += 1;
    }
    let sign = if value < 0.0 { -1.0 } else { 1.0 };
    let mut out = fixed(sign * magnitude, usize::from(precision), false);
    out.push_str(SUFFIXES[step]);
    out
}

fn fixed(value: f64, precision: usize, group: bool) -> String {
    let mut out = format!("{value:.precision$}");
    if out.starts_with('-') && out[1..].chars().all(|c| c == '0' || c == '.') {
        out.remove(0);
    }
    if !group {
        return out;
    }

    let (sign, digits) = match out.strip_prefix('-') {
        Some(rest) => ("-", rest),
        None => ("", out.as_str()),
    };
    let (int, frac) = digits.split_once('.').unwrap_or((digits, ""));
    let mut grouped = String::with_capacity(digits.len() + digits.len() / 3 + 1);
    for (i, c) in int.chars().enumerate() {
        if i > 0 && (int.len() - i) % 3 == 0 {
            grouped.push(',');
        }
        grouped.push(c);
    }
    if frac.is_empty() {
        format!("{sign}{grouped}")
    } else {
        format!("{sign}{grouped}.{frac}")
    }
}

fn si_suffix(value: f64) -> String {
    const SUFFIXES: [&str; 5] = ["", "k", "M", "B", "T"];

    let sign = if value < 0.0 { "-" } else { "" };
    let mut magnitude = value.abs();
    let mut step = 0;
    while magnitude >= 1000.0 && step + 1 < SUFFIXES.len() {
        magnitude /= 1000.0;
        step += 1;
    }
    if step == 0 {
        return fixed(value, 0, false);
    }

    // Re-check after rounding: 9.999 carries to 10.0, and 999.999 into the next suffix.
    let mut precision = significant_precision(magnitude);
    let mut rounded = round_to(magnitude, precision);
    if rounded >= 1000.0 && step + 1 < SUFFIXES.len() {
        magnitude /= 1000.0;
        step += 1;
        precision = significant_precision(magnitude);
        rounded = round_to(magnitude, precision);
    } else if rounded >= 10f64.powi(i32::from(digits_before_point(magnitude))) {
        precision = significant_precision(rounded);
    }

    format!(
        "{sign}{:.*}{}",
        usize::from(precision),
        rounded,
        SUFFIXES[step]
    )
}

fn digits_before_point(value: f64) -> u8 {
    if value >= 100.0 {
        3
    } else if value >= 10.0 {
        2
    } else {
        1
    }
}

fn significant_precision(value: f64) -> u8 {
    3u8.saturating_sub(digits_before_point(value))
}

fn round_to(value: f64, precision: u8) -> f64 {
    let scale = 10f64.powi(i32::from(precision));
    (value * scale).round() / scale
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::field;

    fn def(id: &str) -> &'static FieldDef {
        field(id).unwrap_or_else(|| panic!("`{id}` is in fields.toml"))
    }

    #[test]
    fn scalar_uses_the_base_precision() {
        assert_eq!(format(def("alt"), Value::F32(1417.3), Surface::Key), "1417");
        assert_eq!(
            format(def("radar_alt"), Value::F32(1417.36), Surface::Touch),
            "1417.4 m"
        );
        assert_eq!(
            format(def("radar_alt"), Value::F32(1417.36), Surface::Key),
            "1417"
        );
        assert_eq!(
            format(def("atmo_density"), Value::F32(1.234_6), Surface::Touch),
            "1.235 kg/m³"
        );
    }

    #[test]
    fn compact_overrides_apply_to_keys_only() {
        assert_eq!(format(def("speed"), Value::F32(42.34), Surface::Key), "152");
        assert_eq!(
            format(def("speed"), Value::F32(42.34), Surface::Touch),
            "152.4 km/h"
        );
        assert_eq!(
            format(def("speed"), Value::F32(42.34), Surface::Title),
            "152.4 km/h"
        );
    }

    #[test]
    fn a_gauge_formats_its_current_value() {
        assert_eq!(
            format(
                def("health"),
                Value::Gauge {
                    current: 87.25,
                    max: 100.0
                },
                Surface::Key
            ),
            "87.2"
        );
    }

    #[test]
    fn magnitude_and_non_finite_sentinels_win() {
        assert_eq!(format(def("alt"), Value::F32(f32::MAX), Surface::Key), "—");
        assert_eq!(
            format(def("alt"), Value::F32(1_500_000.0), Surface::Key),
            "—"
        );
        assert_eq!(
            format(def("alt"), Value::F32(f32::NAN), Surface::Touch),
            "—"
        );
        assert_eq!(
            format(def("vsi"), Value::F32(f32::INFINITY), Surface::Key),
            "—"
        );
        assert_eq!(
            format(def("vsi"), Value::F32(2_000_000.0), Surface::Key),
            "2000000.0"
        );
    }

    #[test]
    fn a_field_with_no_sentinel_still_never_prints_a_non_finite() {
        assert_eq!(
            format(def("speed"), Value::F32(f32::INFINITY), Surface::Key),
            "—"
        );
    }

    #[test]
    fn deadband_snaps_to_zero() {
        assert_eq!(format(def("vsi"), Value::F32(0.03), Surface::Key), "0.0");
        assert_eq!(format(def("vsi"), Value::F32(-0.03), Surface::Key), "0.0");
        assert_eq!(format(def("vsi"), Value::F32(0.06), Surface::Key), "0.1");
    }

    #[test]
    fn transform_scales_before_display() {
        assert_eq!(
            format(def("pressure"), Value::F32(1.0), Surface::Touch),
            "1013 hPa"
        );
        assert_eq!(
            format(def("pressure"), Value::F32(1.0), Surface::Key),
            "1013"
        );
        assert_eq!(
            format(def("h2_fuel"), Value::F32(0.734), Surface::Touch),
            "73%"
        );
    }

    #[test]
    fn summarize_collapses_large_magnitudes() {
        assert_eq!(
            format(def("alt"), Value::F32(170_000.0), Surface::Key),
            "170k"
        );
        assert_eq!(
            format(def("alt"), Value::F32(170_000.0), Surface::Touch),
            "170.0k"
        );
        assert_eq!(
            format(def("alt"), Value::F32(9_999.0), Surface::Key),
            "9999"
        );
    }

    #[test]
    fn zero_sentinels_read_as_unknown() {
        assert_eq!(format(def("uec"), Value::I64(0), Surface::Key), "---");
        assert_eq!(
            format(def("crew_role"), Value::enum_at(&[], 0), Surface::Key),
            "---"
        );
        assert_eq!(format(def("veh_name"), Value::Str(""), Surface::Key), "---");
    }

    #[test]
    fn si_suffix_compacts_counts_on_keys() {
        assert_eq!(
            format(def("uec"), Value::I64(1_234_567), Surface::Key),
            "1.23M"
        );
        assert_eq!(
            format(def("uec"), Value::I64(1_234_567), Surface::Touch),
            "1,234,567 aUEC"
        );
        assert_eq!(format(def("uec"), Value::I64(842), Surface::Key), "842");
    }

    #[test]
    fn enums_render_their_member_name() {
        let gear = def("gear");
        let states = gear.states().expect("`gear` resolves to a proto enum");
        assert_eq!(
            format(gear, Value::enum_at(states, 3), Surface::Key),
            "DEPLOYED"
        );
        assert_eq!(
            format(gear, Value::enum_at(states, 0), Surface::Key),
            "UNKNOWN"
        );
        assert_eq!(
            format(gear, Value::enum_at(states, 99), Surface::Key),
            "UNKNOWN"
        );
        assert_eq!(
            format(
                def("locomotion"),
                Value::enum_at(def("locomotion").states().expect("proto enum"), 1),
                Surface::Key
            ),
            "ON FOOT"
        );
    }

    #[test]
    fn bools_and_tri_states() {
        assert_eq!(
            format(def("pwr_shields"), Value::Bool(true), Surface::Key),
            "ON"
        );
        assert_eq!(
            format(def("pwr_shields"), Value::Bool(false), Surface::Key),
            "OFF"
        );
        let coupled = def("ifcs_coupled");
        assert_eq!(
            format(
                coupled,
                Value::Availability {
                    enabled: true,
                    active: true
                },
                Surface::Key
            ),
            "ON"
        );
        assert_eq!(
            format(
                coupled,
                Value::Availability {
                    enabled: true,
                    active: false
                },
                Surface::Key
            ),
            "OFF"
        );
        assert_eq!(
            format(
                coupled,
                Value::Availability {
                    enabled: false,
                    active: false
                },
                Surface::Key
            ),
            "N/I"
        );
    }

    #[test]
    fn the_sentinel_sees_the_untransformed_value() {
        let d = probe(|p| {
            p.transform = Some(crate::Transform { multiply: 100.0 });
            p.sentinel = Some(crate::Sentinel {
                abs_ge: Some(1000.0),
                also_non_finite: true,
                render: "—",
            });
        });
        assert_eq!(format(&d, Value::F32(1000.0), Surface::Key), "—");
        assert_eq!(format(&d, Value::F32(100.0), Surface::Key), "10000");
    }

    #[test]
    fn the_deadband_sees_the_transformed_value() {
        let d = probe(|p| {
            p.transform = Some(crate::Transform { multiply: 100.0 });
            p.deadband = Some(0.5);
            p.precision = Some(1);
        });
        assert_eq!(format(&d, Value::F32(0.004), Surface::Key), "0.0");
        assert_eq!(format(&d, Value::F32(0.006), Surface::Key), "0.6");
    }

    #[test]
    fn summarize_runs_before_precision() {
        let d = probe(|p| {
            p.precision = Some(0);
            p.summarize = Some(crate::Summarize::Scale {
                threshold: 1000.0,
                divisor: 1000.0,
                suffix: "k",
                precision: 2,
            });
        });
        assert_eq!(format(&d, Value::F32(1500.0), Surface::Key), "1.50k");
        assert_eq!(format(&d, Value::F32(999.0), Surface::Key), "999");
    }

    fn on_every_surface(id: &str, value: Value<'_>) -> [String; 3] {
        [Surface::Title, Surface::Touch, Surface::Key].map(|s| format(def(id), value, s))
    }

    #[test]
    fn quantum_eta_reads_as_a_clock_rounded_up() {
        for (seconds, shown) in [
            (0.0, "0:00"),
            (42.2, "0:43"),
            (59.01, "1:00"),
            (3599.5, "1:00:00"),
            (3725.0, "1:02:05"),
            (36_000.0, "10:00:00"),
            (-5.0, "0:00"),
        ] {
            assert_eq!(on_every_surface("qt_eta", Value::F32(seconds)), [shown; 3]);
        }
        let empty = sc_telemetry_proto::v1::TelemetryStreamResponse::default();
        assert_eq!(def("qt_eta").read(&empty), None, "absent stays no data");
    }

    #[test]
    fn quantum_distance_reads_in_hud_units() {
        for (metres, title, key) in [
            (0.0, "0 m", "0m"),
            (-12.0, "0 m", "0m"),
            (998.5, "999 m", "999m"),
            (999.6, "1000 m", "1000m"),
            (1000.0, "1.0 km", "1.0km"),
            (1250.0, "1.3 km", "1.3km"),
            (999_960.0, "1000.0 km", "1000.0km"),
            (1_000_000.0, "1.00 Mm", "1.00Mm"),
            (2.5e9, "2.50 Gm", "2.50Gm"),
        ] {
            let [t, touch, k] = on_every_surface("qt_dist", Value::F32(metres));
            assert_eq!(
                (t.as_str(), touch.as_str(), k.as_str()),
                (title, title, key)
            );
        }
        let empty = sc_telemetry_proto::v1::TelemetryStreamResponse::default();
        assert_eq!(def("qt_dist").read(&empty), None, "absent stays no data");
    }

    #[test]
    fn bools_with_words_and_their_key_forms() {
        for (id, on, off, key_on, key_off) in [
            ("boost_engaged", "ENGAGED", "OFF", "ENGAGED", "OFF"),
            ("boost_critical", "CRITICAL", "NO", "CRITICAL", "NO"),
            ("master_spooled", "READY", "SPOOLING", "READY", "SPOOLING"),
            ("is_landed", "LND", "AIR", "LND", "AIR"),
            ("breathable", "BREATHABLE", "HAZARDOUS", "AIR OK", "HAZARD"),
            ("armistice_zone", "ARMISTICE", "OPEN", "ARMSTICE", "OPEN"),
            ("pwr_shields", "ON", "OFF", "ON", "OFF"),
        ] {
            assert_eq!(
                on_every_surface(id, Value::Bool(true)),
                [on, on, key_on],
                "`{id}` on"
            );
            assert_eq!(
                on_every_surface(id, Value::Bool(false)),
                [off, off, key_off],
                "`{id}` off"
            );
        }
    }

    #[test]
    fn intoxication_reads_as_a_word_by_clamped_level() {
        for (level, full, key) in [
            (-1, "SOBER", "SOBER"),
            (0, "SOBER", "SOBER"),
            (1, "MILD", "MILD"),
            (2, "INTOXICATED", "INTOX"),
            (3, "OVERDOSED", "OVERDOSE"),
            (7, "OVERDOSED", "OVERDOSE"),
        ] {
            assert_eq!(
                on_every_surface("intoxication", Value::I32(level)),
                [full, full, key],
                "level {level}"
            );
        }
        assert!(def("intoxication").is_textual());
    }

    #[test]
    fn master_mode_names_smp_and_shortens_on_keys() {
        let mode = def("master_mode");
        let states = mode.states().expect("`master_mode` is a proto enum");
        for (ordinal, full, key) in [
            (0, "SMP", "SMP"),
            (1, "NAVIGATION", "NAV"),
            (2, "SCM", "SCM"),
            (3, "STEALTH", "STEALTH"),
            (99, "UNKNOWN", "UNKNOWN"),
        ] {
            assert_eq!(
                on_every_surface("master_mode", Value::enum_at(states, ordinal)),
                [full, full, key],
                "ordinal {ordinal}"
            );
        }
    }

    #[test]
    fn to_fixed_rounds_an_exact_tie_up_like_javascript() {
        assert_eq!(to_fixed(2.5, 0), "3");
        assert_eq!(to_fixed(998.5, 0), "999");
        assert_eq!(to_fixed(1.25, 1), "1.3");
        assert_eq!(to_fixed(0.125, 2), "0.13");
        assert_eq!(to_fixed(1.5, 1), "1.5");
        assert_eq!(
            to_fixed(1.005, 2),
            "1.00",
            "1.005 is below the tie in binary"
        );
        assert_eq!(to_fixed(0.0, 2), "0.00");
    }

    #[test]
    fn words_levels_and_short_forms() {
        let switch = probe(|p| {
            p.kind = Kind::Bool;
            p.words = &[("ON", "LONGWORDING"), ("OFF", "NO")];
            p.short = &[("LONGWORDING", "LONG")];
        });
        assert_eq!(
            format(&switch, Value::Bool(true), Surface::Title),
            "LONGWORDING"
        );
        assert_eq!(
            format(&switch, Value::Bool(true), Surface::Touch),
            "LONGWORDING"
        );
        assert_eq!(format(&switch, Value::Bool(true), Surface::Key), "LONG");
        assert_eq!(format(&switch, Value::Bool(false), Surface::Key), "NO");

        let level = probe(|p| {
            p.kind = Kind::Count;
            p.unit = Some("u");
            p.levels = &["A", "B", "C"];
        });
        assert_eq!(format(&level, Value::I32(-4), Surface::Title), "A");
        assert_eq!(format(&level, Value::I32(1), Surface::Title), "B");
        assert_eq!(format(&level, Value::I32(9), Surface::Key), "C");
        assert_eq!(format(&level, Value::F32(f32::NAN), Surface::Key), NO_DATA);
    }

    fn probe(configure: impl FnOnce(&mut FieldDef)) -> FieldDef {
        fn nothing(_: &sc_telemetry_proto::v1::TelemetryStreamResponse) -> Option<Value<'_>> {
            None
        }
        let mut p = FieldDef {
            id: "probe",
            source: crate::Source::Path("probe"),
            label: "PROBE",
            long_label: None,
            unit: None,
            kind: crate::Kind::Scalar,
            access: crate::Access::ReadOnly,
            shape: crate::Shape::F32,
            precision: Some(0),
            transform: None,
            deadband: None,
            sentinel: None,
            zero_sentinel: None,
            summarize: None,
            compact: None,
            words: &[],
            levels: &[],
            short: &[],
            low: crate::Limits::NONE,
            high: crate::Limits::NONE,
            accessor: nothing,
        };
        configure(&mut p);
        p
    }
}
