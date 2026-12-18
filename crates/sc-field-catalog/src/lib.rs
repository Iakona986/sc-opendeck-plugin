// SPDX-FileCopyrightText: Cloud Imperium Games
//
// SPDX-License-Identifier: LicenseRef-StarCitizen-Developer-Terms

//! Display definitions for Star Citizen telemetry fields.
//!
//! The build script compiles `fields.toml` into [`FIELDS`], one [`FieldDef`] for each field. A
//! definition has a stable `id`, a label, a unit, limits, an accessor that reads the value from a
//! telemetry frame, and the rules that [`format()`] uses to show the value. The build fails if a
//! field path in `fields.toml` doesn't exist in the schemas.
//!
//! Use the catalog instead of reading frame fields yourself: your tool then shows the same values
//! as the Telemetry Viewer and StarDeck.
//!
//! ```no_run
//! use sc_field_catalog::{field, format, Surface, NO_DATA};
//! use sc_telemetry_proto::v1::TelemetryStreamResponse;
//!
//! fn show(frame: &TelemetryStreamResponse) {
//!     let def = field("alt").expect("the id is in fields.toml");
//!     // `None` means that the frame has no data for the field. It doesn't mean zero.
//!     let text = def
//!         .read(frame)
//!         .map_or(NO_DATA.to_owned(), |value| format(def, value, Surface::Title));
//!     println!("{} {text}", def.label);
//! }
//! ```

#![warn(clippy::all)]

use std::collections::HashMap;
use std::sync::LazyLock;

use sc_telemetry_proto::v1::TelemetryStreamResponse;

pub mod extract;
mod format;

pub use format::{digest, fixed_point, format, short, Surface, NO_DATA};

/// Reads one field out of a decoded frame. `None` means "no data", never zero.
pub type Accessor = for<'a> fn(&'a TelemetryStreamResponse) -> Option<Value<'a>>;

/// What a field measures. `kind` in `fields.toml` sets it, and the build checks it against the
/// type of the value the field reads.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Kind {
    /// A continuous number, read as `f32`.
    Scalar,
    /// A fraction from 0 to 1, read as `f32`. A `transform` usually scales it to a percentage.
    Ratio01,
    /// A `current` value with a `max`, read as [`Value::Gauge`]. The text shows `current` only.
    Gauge,
    /// Symbolic text: a proto enum, a proto string, or an [`Value::Availability`] tri-state.
    Enum,
    /// An on/off state, rendered as `ON` or `OFF` unless `words` replaces them.
    Bool,
    /// A whole number, read as `i32`, `i64` or `u32`. The text groups thousands with commas.
    Count,
}

/// Where a field's value comes from in a frame.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Source {
    /// A dotted proto path rooted at `TelemetryStreamResponse`, such as
    /// `vehicle.state.flight.instruments.altitude`. The build generates its accessor.
    Path(&'static str),
    /// The name of a hand-written extractor in [`extract`], such as `ShieldFace(FRONT)`.
    /// It reads values that a plain path cannot reach: repeated fields, aggregates and lookups.
    Extract(&'static str),
}

/// Whether a key can change the field in game, and which input action does it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Access {
    /// No action changes the field. Gauge and status keys can show it; toggle keys cannot bind it.
    ReadOnly,
    /// One action flips the state between two values.
    Toggle {
        /// The game input action that flips the state.
        action: &'static str,
        /// `true` when the action names the opposite of what the field reads: the field
        /// `ifcs_coupled` reads "coupled", and its action toggles "decoupled".
        invert: bool,
    },
    /// Two actions step through the states of an enum, one in each direction.
    Cycle {
        /// The game input action that moves to the next state.
        forward: &'static str,
        /// The game input action that moves to the previous state.
        back: &'static str,
    },
}

/// One member of a proto enum, with the `SCREAMING_TYPE_NAME_` prefix stripped.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct EnumState {
    /// The numeric value of the member in the proto.
    pub ordinal: i32,
    /// The member name without its type prefix, such as `DEPLOYED`.
    pub name: &'static str,
}

/// The Rust type of the value that a field's accessor returns. The build derives it from the
/// proto type at the field's path, or from `kind` for an extractor.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Shape {
    /// Reads [`Value::F32`].
    F32,
    /// Reads [`Value::Bool`].
    Bool,
    /// Reads [`Value::I32`].
    I32,
    /// Reads [`Value::I64`].
    I64,
    /// Reads [`Value::U32`].
    U32,
    /// Reads [`Value::Str`].
    Str,
    /// Reads [`Value::Enum`]. The slice lists every member the proto defines.
    Enum(&'static [EnumState]),
    /// Reads [`Value::Gauge`].
    Gauge,
    /// Reads [`Value::Availability`].
    Availability,
}

/// A linear scale from the proto's unit to the unit shown.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Transform {
    /// The factor applied to the raw value, such as `3.6` for m/s to km/h.
    pub multiply: f64,
}

/// A raw value that means "no reading" and renders as fixed text instead of a number.
/// The formatter tests it before `transform`, on the raw value.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Sentinel {
    /// When set, a raw value whose magnitude is at or above this limit renders as `render`.
    pub abs_ge: Option<f64>,
    /// When `true`, NaN and infinity also render as `render`. Otherwise they render as
    /// [`NO_DATA`].
    pub also_non_finite: bool,
    /// The text shown in place of the number.
    pub render: &'static str,
}

/// A rule that rewrites a large or special number into a shorter text.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Summarize {
    /// At or above `threshold`, divide by `divisor` and append `suffix`.
    /// The suffix replaces the unit: `170.0k`, not `170.0k m`.
    Scale {
        /// The magnitude, after `transform`, from which the rule applies.
        threshold: f64,
        /// The number the value is divided by.
        divisor: f64,
        /// The text appended to the divided value, such as `k`.
        suffix: &'static str,
        /// The decimals shown for the divided value. `Compact::summarize_precision` overrides
        /// it on a key.
        precision: u8,
    },
    /// Seconds as `m:ss`, or `h:mm:ss` from an hour, rounded up.
    Duration,
    /// Metres in the in-game HUD's units: m, km, Mm, Gm.
    Distance,
}

/// An alternative number style for [`Surface::Key`].
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum CompactStyle {
    /// Three significant digits with a `k`, `M`, `B` or `T` suffix, such as `1.23M`.
    /// Values below 1000 show no decimals and no suffix. It replaces `summarize`, `precision`
    /// and the unit.
    SiSuffix,
}

/// Overrides that apply only on [`Surface::Key`], where a 72 px key has room for about
/// 8 characters.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Compact {
    /// When set, replaces `FieldDef::precision` on a key.
    pub precision: Option<u8>,
    /// When set, replaces the `precision` of `Summarize::Scale` on a key.
    pub summarize_precision: Option<u8>,
    /// When set, renders the number in this style on a key.
    pub style: Option<CompactStyle>,
}

/// The values at which one side of a reading turns warning, danger and critical.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Limits {
    /// The value at which the reading turns warning.
    pub warning: Option<f64>,
    /// The value at which the reading turns danger.
    pub danger: Option<f64>,
    /// The value at which the reading turns critical.
    pub critical: Option<f64>,
}

impl Limits {
    /// No limits: the reading never turns warning, danger or critical on this side.
    pub const NONE: Limits = Limits {
        warning: None,
        danger: None,
        critical: None,
    };

    /// Returns `true` when no limit is set.
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.warning.is_none() && self.danger.is_none() && self.critical.is_none()
    }
}

/// One telemetry field: where to read it, how to display it, and how a key can change it.
/// The build generates one `FieldDef` for each `[[field]]` entry in `fields.toml`.
///
/// The formatter applies the display rules in this order:
/// `sentinel` -> `transform` -> `deadband` -> `summarize` -> `precision` -> `unit`.
pub struct FieldDef {
    /// Stable and never derived from `path`; bindings and presets cite it.
    pub id: &'static str,
    /// Where the value comes from: a proto path or a hand-written extractor.
    pub source: Source,
    /// Must fit a key: 8 characters maximum.
    pub label: &'static str,
    /// The full name, for surfaces with room for it.
    pub long_label: Option<&'static str>,
    /// The unit shown after the number, after `transform`. [`Surface::Key`] omits it, except `%`.
    pub unit: Option<&'static str>,
    /// What the field measures.
    pub kind: Kind,
    /// Whether a key can change the field in game, and with which action.
    pub access: Access,
    /// The variant of [`Value`] that the accessor returns.
    pub shape: Shape,
    /// The decimals shown. `None` shows no decimals.
    pub precision: Option<u8>,
    /// A scale from the proto's unit to the unit shown. It applies after `sentinel`.
    pub transform: Option<Transform>,
    /// A transformed value whose magnitude is below this band shows as zero.
    pub deadband: Option<f64>,
    /// Raw values that mean "no reading" and render as fixed text.
    pub sentinel: Option<Sentinel>,
    /// The text for a zero number, an empty string or an enum at ordinal 0, when that value
    /// means "unknown" and not zero. Proto3 cannot tell an absent value from zero.
    pub zero_sentinel: Option<&'static str>,
    /// A rule that shortens large numbers or renders them as a clock or a distance.
    pub summarize: Option<Summarize>,
    /// Overrides for [`Surface::Key`].
    pub compact: Option<Compact>,
    /// Replaces a rendered word: `ON`/`OFF` for a bool, a state name for an enum.
    pub words: &'static [(&'static str, &'static str)],
    /// A number rendered as the word at its clamped integer index.
    pub levels: &'static [&'static str],
    /// A rendered word's form on a key, for words wider than a key.
    pub short: &'static [(&'static str, &'static str)],
    /// Where the reading turns bad as it falls, in the units shown.
    pub low: Limits,
    /// Where the reading turns bad as it rises, in the units shown.
    pub high: Limits,
    /// The function that reads the value out of a frame. Call it through [`FieldDef::read`].
    pub accessor: Accessor,
}

impl FieldDef {
    /// Reads this field out of a decoded frame. Returns `None` when the frame does not carry
    /// the value; `None` means "no data", never zero.
    #[must_use]
    pub fn read<'a>(&self, frame: &'a TelemetryStreamResponse) -> Option<Value<'a>> {
        (self.accessor)(frame)
    }

    /// Returns the members of the proto enum that this field reads, or `None` when the field
    /// is not a proto enum.
    #[must_use]
    pub fn states(&self) -> Option<&'static [EnumState]> {
        match self.shape {
            Shape::Enum(states) => Some(states),
            _ => None,
        }
    }

    /// Whether the text is a word or a clock rather than a number a key may reformat.
    #[must_use]
    pub fn is_textual(&self) -> bool {
        !self.levels.is_empty()
            || matches!(
                self.summarize,
                Some(Summarize::Duration | Summarize::Distance)
            )
    }
}

impl std::fmt::Debug for FieldDef {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("FieldDef")
            .field("id", &self.id)
            .field("source", &self.source)
            .field("kind", &self.kind)
            .field("shape", &self.shape)
            .finish_non_exhaustive()
    }
}

/// One value read out of a frame. Pass it to [`format()`] for display text.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Value<'a> {
    /// A proto `float`.
    F32(f32),
    /// A proto `bool`.
    Bool(bool),
    /// A proto `int32`.
    I32(i32),
    /// A proto `int64`.
    I64(i64),
    /// A proto `uint32`, or a count from an extractor.
    U32(u32),
    /// A proto `string`, borrowed from the frame.
    Str(&'a str),
    /// `name` is `None` for an ordinal the proto does not define; never read it as the zero member.
    Enum {
        /// The numeric value in the frame.
        ordinal: i32,
        /// The member name without its type prefix, or `None` for an undefined ordinal.
        name: Option<&'static str>,
    },
    /// A reading with its upper bound.
    Gauge {
        /// The present reading.
        current: f32,
        /// The highest value the reading can take.
        max: f32,
    },
    /// A setting that a vehicle might not have installed.
    Availability {
        /// `false` when the vehicle does not have the setting. [`format()`] renders `N/I`.
        enabled: bool,
        /// Whether the setting is on. [`format()`] renders `ON` or `OFF`.
        active: bool,
    },
}

impl<'a> Value<'a> {
    /// Builds a [`Value::Enum`] for `ordinal`, with the member name from `states`.
    /// The name is `None` when `states` has no member with that ordinal.
    #[must_use]
    pub fn enum_at(states: &'static [EnumState], ordinal: i32) -> Value<'a> {
        Value::Enum {
            ordinal,
            name: states.iter().find(|s| s.ordinal == ordinal).map(|s| s.name),
        }
    }
}

#[allow(unused_imports, clippy::all, clippy::pedantic)]
mod generated {
    include!(concat!(env!("OUT_DIR"), "/catalog.rs"));
}

pub use generated::FIELDS;

static BY_ID: LazyLock<HashMap<&'static str, &'static FieldDef>> =
    LazyLock::new(|| FIELDS.iter().map(|f| (f.id, f)).collect());

/// Returns the field with this `id`, or `None` when `fields.toml` has no such field.
#[must_use]
pub fn field(id: &str) -> Option<&'static FieldDef> {
    BY_ID.get(id).copied()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_id_is_unique_and_resolvable() {
        for def in FIELDS {
            assert_eq!(
                field(def.id).map(|f| f.id),
                Some(def.id),
                "`{}` is not reachable by id",
                def.id
            );
        }
        assert_eq!(BY_ID.len(), FIELDS.len(), "duplicate ids in FIELDS");
    }

    #[test]
    fn labels_fit_a_72px_key() {
        for def in FIELDS {
            assert!(
                def.label.chars().count() <= 8,
                "`{}` has an {}-character label `{}`",
                def.id,
                def.label.chars().count(),
                def.label
            );
        }
    }

    #[test]
    fn absent_frames_read_as_no_data() {
        let empty = TelemetryStreamResponse::default();
        for def in FIELDS {
            assert_eq!(
                def.read(&empty),
                None,
                "`{}` invented a value for an absent frame",
                def.id
            );
        }
    }

    #[test]
    fn present_frames_read_through() {
        use sc_telemetry_proto::v1::{VehicleFrame, VehiclePowerState, VehicleState};

        let frame = TelemetryStreamResponse {
            vehicle: Some(VehicleFrame {
                state: Some(VehicleState {
                    power: Some(VehiclePowerState {
                        shield_generators: true,
                        ..VehiclePowerState::default()
                    }),
                    ..VehicleState::default()
                }),
            }),
            ..TelemetryStreamResponse::default()
        };

        let shields = field("pwr_shields").expect("pwr_shields is in fields.toml");
        assert_eq!(shields.read(&frame), Some(Value::Bool(true)));

        let coolers = field("pwr_coolers").expect("pwr_coolers is in fields.toml");
        assert_eq!(coolers.read(&frame), Some(Value::Bool(false)));

        let alt = field("alt").expect("alt is in fields.toml");
        assert_eq!(alt.read(&frame), None);
    }
}
