// SPDX-FileCopyrightText: Cloud Imperium Games
//
// SPDX-License-Identifier: LicenseRef-StarCitizen-Developer-Terms

mod common;

use common::{probe_value, Prng, PROBES};
use sc_field_catalog::{digest, format, Surface, FIELDS};

const SURFACES: [Surface; 3] = [Surface::Key, Surface::Touch, Surface::Title];

const PAIRS_PER_FIELD: usize = 4096;

const SEED: u64 = 0x5C5D_1234_0000;

#[test]
fn digest_changes_exactly_when_the_rendering_changes() {
    let mut rng = Prng::new(SEED);
    for def in FIELDS {
        for surface in SURFACES {
            for _ in 0..PAIRS_PER_FIELD {
                let a = probe_value(def, rng.next_ordinal(), rng.next_probe());
                let b = probe_value(def, rng.next_ordinal(), rng.next_probe());

                let (da, db) = (digest(def, a, surface), digest(def, b, surface));
                let (fa, fb) = (format(def, a, surface), format(def, b, surface));

                assert_eq!(
                    da != db,
                    fa != fb,
                    "`{}` on {surface:?}: digest {da:?}/{db:?} disagrees with \
                     rendering {fa:?}/{fb:?} for {a:?} and {b:?}",
                    def.id
                );
            }
        }
    }
}

#[test]
fn formatting_is_deterministic() {
    let mut rng = Prng::new(SEED ^ 0xFFFF);
    for def in FIELDS {
        for surface in SURFACES {
            for _ in 0..256 {
                let value = probe_value(def, rng.next_ordinal(), rng.next_probe());
                let first = format(def, value, surface);
                let second = format(def, value, surface);
                assert_eq!(
                    first, second,
                    "`{}` on {surface:?} rendered {value:?} two different ways",
                    def.id
                );
            }
        }
    }
}

#[test]
fn the_fixed_probe_set_agrees_too() {
    for def in FIELDS {
        for (index, (_, probe)) in PROBES.into_iter().enumerate() {
            let value = probe_value(def, index, probe);
            for surface in SURFACES {
                assert_eq!(digest(def, value, surface), format(def, value, surface));
            }
        }
    }
}

#[test]
fn near_identical_readings_collapse_to_one_digest() {
    let alt = sc_field_catalog::field("alt").expect("alt is in fields.toml");
    let a = probe_value(alt, 0, 1417.3);
    let b = probe_value(alt, 0, 1417.4);
    assert_ne!(a, b, "the two readings really are different values");
    assert_eq!(
        digest(alt, a, Surface::Key),
        digest(alt, b, Surface::Key),
        "a 0.5 m difference should not repaint a 72 px key"
    );

    let c = probe_value(alt, 0, 1418.6);
    assert_ne!(digest(alt, a, Surface::Key), digest(alt, c, Surface::Key));
}
