//! A gauge's thresholds: where a reading leaves nominal for warning, danger and critical, on
//! either side.

use sc_field_catalog::FieldDef;
pub use sc_field_catalog::Limits;
use serde_json::Value as Json;

use crate::style;

pub mod keys {
    pub const ZONES: &str = "zones";
    pub const WARN_LOW: &str = "warn_low";
    pub const DANGER_LOW: &str = "danger_low";
    pub const CRIT_LOW: &str = "crit_low";
    pub const WARN_HIGH: &str = "warn_high";
    pub const DANGER_HIGH: &str = "danger_high";
    pub const CRIT_HIGH: &str = "crit_high";
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum Level {
    #[default]
    Nominal,
    Warning,
    Danger,
    Critical,
}

/// Where a key's thresholds come from.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub enum Source {
    #[default]
    Field,
    Custom,
    Off,
}

impl Source {
    #[must_use]
    pub fn from_settings(settings: &Json) -> Self {
        match style::text(settings, keys::ZONES) {
            Some("custom") => Source::Custom,
            Some("off") => Source::Off,
            _ => Source::Field,
        }
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Thresholds {
    pub low: Limits,
    pub high: Limits,
}

impl Thresholds {
    pub const NONE: Thresholds = Thresholds {
        low: Limits::NONE,
        high: Limits::NONE,
    };

    #[must_use]
    pub fn for_key(def: &FieldDef, settings: &Json, source: Source) -> Self {
        match source {
            Source::Field => Self {
                low: def.low,
                high: def.high,
            },
            Source::Custom => Self::custom(settings),
            Source::Off => Self::NONE,
        }
    }

    #[must_use]
    pub fn custom(settings: &Json) -> Self {
        let read = |key| style::number(settings, key);
        Self {
            low: Limits {
                warning: read(keys::WARN_LOW),
                danger: read(keys::DANGER_LOW),
                critical: read(keys::CRIT_LOW),
            },
            high: Limits {
                warning: read(keys::WARN_HIGH),
                danger: read(keys::DANGER_HIGH),
                critical: read(keys::CRIT_HIGH),
            },
        }
    }

    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.low.is_empty() && self.high.is_empty()
    }

    #[must_use]
    pub fn low_level(&self, at: f64) -> Level {
        side_level(&self.low, |limit| at <= limit, at)
    }

    #[must_use]
    pub fn high_level(&self, at: f64) -> Level {
        side_level(&self.high, |limit| at >= limit, at)
    }

    #[must_use]
    pub fn level(&self, at: f64) -> Level {
        self.low_level(at).max(self.high_level(at))
    }

    /// Every threshold value, for a scale to split at.
    pub fn values(&self) -> impl Iterator<Item = f64> {
        [self.low, self.high]
            .into_iter()
            .flat_map(|side| [side.warning, side.danger, side.critical])
            .flatten()
    }
}

fn side_level(limits: &Limits, tripped: impl Fn(f64) -> bool, at: f64) -> Level {
    if !at.is_finite() {
        return Level::Nominal;
    }
    [
        (limits.critical, Level::Critical),
        (limits.danger, Level::Danger),
        (limits.warning, Level::Warning),
    ]
    .into_iter()
    .find(|(limit, _)| limit.is_some_and(&tripped))
    .map_or(Level::Nominal, |(_, level)| level)
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn both() -> Thresholds {
        Thresholds {
            low: Limits {
                warning: Some(35.5),
                danger: Some(35.0),
                critical: Some(34.0),
            },
            high: Limits {
                warning: Some(38.0),
                danger: None,
                critical: Some(40.0),
            },
        }
    }

    #[test]
    fn each_side_trips_toward_its_own_end() {
        let t = both();
        assert_eq!(t.level(37.0), Level::Nominal);
        assert_eq!(t.level(35.5), Level::Warning);
        assert_eq!(t.level(34.9), Level::Danger);
        assert_eq!(t.level(30.0), Level::Critical);
        assert_eq!(t.level(38.0), Level::Warning);
        assert_eq!(t.level(39.9), Level::Warning, "an unset danger is skipped");
        assert_eq!(t.level(41.0), Level::Critical);
        assert_eq!(t.low_level(41.0), Level::Nominal);
        assert_eq!(t.high_level(30.0), Level::Nominal);
    }

    #[test]
    fn a_non_finite_reading_is_nominal() {
        assert_eq!(both().level(f64::NAN), Level::Nominal);
        assert_eq!(both().level(f64::INFINITY), Level::Nominal);
    }

    #[test]
    fn thresholds_out_of_order_still_take_the_worst_tripped() {
        let t = Thresholds {
            low: Limits::NONE,
            high: Limits {
                warning: Some(5.0),
                danger: Some(1.0),
                critical: None,
            },
        };
        assert_eq!(t.level(2.0), Level::Danger);
    }

    #[test]
    fn custom_reads_all_six_settings() {
        let t = Thresholds::custom(&json!({
            "warn_low": "1", "danger_low": 2, "crit_low": "3",
            "warn_high": "4", "danger_high": "5", "crit_high": "6",
        }));
        assert_eq!(t.low.warning, Some(1.0));
        assert_eq!(t.low.danger, Some(2.0));
        assert_eq!(t.low.critical, Some(3.0));
        assert_eq!(t.high.warning, Some(4.0));
        assert_eq!(t.high.danger, Some(5.0));
        assert_eq!(t.high.critical, Some(6.0));
    }

    #[test]
    fn an_unset_mode_uses_the_fields_thresholds() {
        assert_eq!(Source::from_settings(&json!({})), Source::Field);
        assert_eq!(
            Source::from_settings(&json!({ "zones": "" })),
            Source::Field
        );
        assert_eq!(
            Source::from_settings(&json!({ "zones": "custom" })),
            Source::Custom
        );
        assert_eq!(
            Source::from_settings(&json!({ "zones": "off" })),
            Source::Off
        );
    }
}
