#![allow(dead_code)]

// SPDX-FileCopyrightText: Cloud Imperium Games
//
// SPDX-License-Identifier: LicenseRef-StarCitizen-Developer-Terms

use sc_field_catalog::{FieldDef, Shape, Value};

pub const PROBES: [(&str, f32); 10] = [
    ("nominal", 42.5),
    ("zero", 0.0),
    ("negative", -137.25),
    ("flt_max", f32::MAX),
    ("nan", f32::NAN),
    ("inf", f32::INFINITY),
    ("9999", 9_999.0),
    ("10000", 10_000.0),
    ("999999", 999_999.0),
    ("1000000", 1_000_000.0),
];

pub fn probe_value(def: &FieldDef, index: usize, probe: f32) -> Value<'static> {
    match def.shape {
        Shape::F32 => Value::F32(probe),
        Shape::Bool => Value::Bool(probe != 0.0 && !probe.is_nan()),
        Shape::I32 => Value::I32(probe as i32),
        Shape::I64 => Value::I64(probe as i64),
        Shape::U32 => Value::U32(probe.max(0.0) as u32),
        Shape::Str => {
            if probe == 0.0 || probe.is_nan() {
                Value::Str("")
            } else {
                Value::Str("Aurora MR")
            }
        }
        Shape::Enum(states) => Value::enum_at(states, index as i32),
        Shape::Gauge => Value::Gauge {
            current: probe,
            max: 100.0,
        },
        Shape::Availability => Value::Availability {
            enabled: probe != 0.0 && !probe.is_nan(),
            active: probe > 0.0,
        },
    }
}

pub struct Prng(u64);

impl Prng {
    pub fn new(seed: u64) -> Self {
        Prng(seed | 1)
    }

    pub fn next_u64(&mut self) -> u64 {
        let mut x = self.0;
        x ^= x >> 12;
        x ^= x << 25;
        x ^= x >> 27;
        self.0 = x;
        x.wrapping_mul(0x2545_F491_4F6C_DD1D)
    }

    pub fn next_ordinal(&mut self) -> usize {
        (self.next_u64() % 12) as usize
    }

    pub fn next_probe(&mut self) -> f32 {
        let bits = self.next_u64();
        match bits % 16 {
            0 => 0.0,
            1 => f32::NAN,
            2 => f32::INFINITY,
            3 => f32::NEG_INFINITY,
            4 => f32::MAX,
            5 => 10_000.0,
            6 => 1_000_000.0,
            7 => 999_999.0,
            _ => {
                let unit = (bits >> 8) as f64 / f64::from(u32::MAX);
                ((unit * 4e6 - 2e6) * 1000.0).round() as f32 / 1000.0
            }
        }
    }
}
