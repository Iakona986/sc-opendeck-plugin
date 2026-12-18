//! A gauge key's per-key number format over the catalog's; absent readings pass through untouched.

use sc_field_catalog::{FieldDef, Surface, Value};
use serde_json::Value as Json;

use crate::style;

pub mod keys {
    pub const VALUE_FORMAT: &str = "value_format";
    pub const VALUE_DECIMALS: &str = "value_decimals";
    pub const VALUE_UNIT: &str = "value_unit";
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Scale {
    #[default]
    Field,
    Full,
    Short,
    Thousands,
    Millions,
    Percent,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Unit {
    #[default]
    Auto,
    Show,
    Hide,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct NumberFormat {
    pub scale: Scale,
    /// `None` is the scale's own choice.
    pub decimals: Option<u8>,
    pub unit: Unit,
}

impl NumberFormat {
    #[must_use]
    pub fn from_settings(settings: &Json) -> Self {
        let scale = match style::text(settings, keys::VALUE_FORMAT) {
            Some("full") => Scale::Full,
            Some("short") => Scale::Short,
            Some("thousands") => Scale::Thousands,
            Some("millions") => Scale::Millions,
            Some("percent") => Scale::Percent,
            _ => Scale::Field,
        };
        #[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)] // clamped first
        let decimals = style::number(settings, keys::VALUE_DECIMALS)
            .map(|decimals| decimals.clamp(0.0, 4.0).round() as u8);
        let unit = match style::text(settings, keys::VALUE_UNIT) {
            Some("show") => Unit::Show,
            Some("hide") => Unit::Hide,
            _ => Unit::Auto,
        };
        Self {
            scale,
            decimals,
            unit,
        }
    }

    #[must_use]
    pub fn format(
        &self,
        def: &FieldDef,
        value: Value<'_>,
        absent: impl Fn(&str) -> bool,
    ) -> String {
        let catalog = sc_field_catalog::format(def, value, Surface::Key);
        if *self == Self::default() || def.is_textual() || absent(&catalog) {
            return catalog;
        }
        let Some(raw) = raw(value) else {
            return catalog;
        };
        let shown = match self.scale {
            Scale::Percent => raw * 100.0,
            _ => def
                .transform
                .map_or(raw, |transform| raw * transform.multiply),
        };
        let base = match def.compact {
            Some(compact) if compact.precision.is_some() => compact.precision,
            Some(compact) if compact.style.is_some() => Some(0),
            _ => def.precision,
        }
        .unwrap_or(0);

        let (mut out, suffixed) = match self.scale {
            Scale::Field => match self.decimals {
                None => {
                    let number = catalog.trim_end_matches('%').to_owned();
                    let suffixed = number.ends_with(char::is_alphabetic);
                    (number, suffixed)
                }
                Some(decimals) => (sc_field_catalog::fixed_point(shown, decimals, false), false),
            },
            Scale::Full => (
                sc_field_catalog::fixed_point(shown, self.decimals.unwrap_or(base), true),
                false,
            ),
            Scale::Short => {
                let out = sc_field_catalog::short(shown, self.decimals);
                let suffixed = out.ends_with(char::is_alphabetic);
                (out, suffixed)
            }
            Scale::Thousands => (
                sc_field_catalog::fixed_point(shown / 1e3, self.decimals.unwrap_or(1), false) + "k",
                true,
            ),
            Scale::Millions => (
                sc_field_catalog::fixed_point(shown / 1e6, self.decimals.unwrap_or(2), false) + "M",
                true,
            ),
            Scale::Percent => (
                sc_field_catalog::fixed_point(shown, self.decimals.unwrap_or(0), false),
                false,
            ),
        };

        if suffixed {
            return out;
        }
        let unit = if self.scale == Scale::Percent {
            Some("%")
        } else {
            def.unit
        };
        let wanted = match self.unit {
            Unit::Hide => false,
            Unit::Show => true,
            Unit::Auto => unit == Some("%"),
        };
        if let (true, Some(unit)) = (wanted, unit) {
            if !unit.starts_with(['%', '°']) {
                out.push(' ');
            }
            out.push_str(unit);
        }
        out
    }
}

fn raw(value: Value<'_>) -> Option<f64> {
    #[allow(clippy::cast_precision_loss)] // beyond 2^53 the display is the least of it
    let raw = match value {
        Value::F32(v) => f64::from(v),
        Value::I32(v) => f64::from(v),
        Value::U32(v) => f64::from(v),
        Value::I64(v) => v as f64,
        Value::Gauge { current, .. } => f64::from(current),
        _ => return None,
    };
    raw.is_finite().then_some(raw)
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn def(id: &str) -> &'static FieldDef {
        sc_field_catalog::field(id).unwrap_or_else(|| panic!("`{id}` is in fields.toml"))
    }

    fn shown(settings: Json, id: &str, value: Value<'_>) -> String {
        NumberFormat::from_settings(&settings).format(def(id), value, |text| text == "—")
    }

    const QUANTUM: Value<'static> = Value::F32(347_222.2);

    #[test]
    fn nothing_set_is_the_catalog_exactly() {
        assert_eq!(shown(json!({}), "speed", QUANTUM), "1.25M");
        assert_eq!(shown(json!({}), "speed", Value::F32(60.0)), "216");
    }

    #[test]
    fn word_and_clock_text_ignores_the_number_format() {
        let custom =
            || json!({ "value_format": "full", "value_decimals": 2, "value_unit": "show" });
        assert_eq!(shown(custom(), "intoxication", Value::I32(2)), "INTOX");
        assert_eq!(shown(custom(), "qt_eta", Value::F32(42.2)), "0:43");
        assert_eq!(shown(custom(), "qt_dist", Value::F32(2.5e9)), "2.50Gm");
    }

    #[test]
    fn every_scale_reads_as_its_name_says() {
        let at = |format: &str| shown(json!({ "value_format": format }), "speed", QUANTUM);
        assert_eq!(at("full"), "1,250,000");
        assert_eq!(at("short"), "1.25M");
        assert_eq!(at("thousands"), "1250.0k");
        assert_eq!(at("millions"), "1.25M");
        assert_eq!(
            shown(
                json!({ "value_format": "thousands", "value_decimals": 0 }),
                "speed",
                QUANTUM
            ),
            "1250k"
        );
    }

    #[test]
    fn percent_reads_a_fraction_out_of_a_hundred() {
        let gauge = Value::Gauge {
            current: 0.42,
            max: 1.0,
        };
        assert_eq!(
            shown(json!({ "value_format": "percent" }), "health", gauge),
            "42%"
        );
        assert_eq!(
            shown(
                json!({ "value_format": "percent", "value_unit": "hide" }),
                "health",
                gauge
            ),
            "42"
        );
        assert_eq!(shown(json!({}), "oxygen", gauge), "42%");
    }

    #[test]
    fn the_unit_can_be_shown_or_hidden() {
        assert_eq!(
            shown(json!({ "value_unit": "show" }), "speed", Value::F32(60.0)),
            "216 km/h"
        );
        assert_eq!(
            shown(json!({ "value_unit": "show" }), "speed", QUANTUM),
            "1.25M"
        );
        assert_eq!(
            shown(json!({ "value_unit": "hide" }), "h2_fuel", Value::F32(0.5)),
            "50"
        );
    }

    #[test]
    fn absence_is_never_reformatted() {
        assert_eq!(
            shown(
                json!({ "value_format": "full" }),
                "alt",
                Value::F32(5_000_000.0)
            ),
            "—"
        );
    }
}
