//! The last-resort value-width fit: shrink first, ellipsise only below a legible size.

use super::font;

pub const ELLIPSIS: char = '\u{2026}';

const SIZE_STEP: f32 = 0.5;

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Slot {
    /// User units available.
    pub width: f32,
    pub nominal: f32,
    pub min: f32,
}

impl Slot {
    #[must_use]
    pub const fn new(width: f32, nominal: f32, min: f32) -> Self {
        Self {
            width,
            nominal,
            min,
        }
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct Fitted {
    pub text: String,
    pub size: f32,
    pub truncated: bool,
}

#[must_use]
pub fn fit(text: &str, slot: Slot) -> Fitted {
    fit_in(text, slot, font::Face::Condensed, false)
}

#[must_use]
pub fn fit_in(text: &str, slot: Slot, face: font::Face, tabular: bool) -> Fitted {
    let measure = |text: &str, size: f32| {
        if tabular {
            face.tabular_width(text, size)
        } else {
            face.width(text, size)
        }
    };
    let natural = measure(text, slot.nominal);
    if natural <= slot.width || natural <= 0.0 {
        return Fitted {
            text: text.to_owned(),
            size: slot.nominal,
            truncated: false,
        };
    }

    // Snap down so rounding can never push the run back over the edge.
    let scaled = slot.nominal * slot.width / natural;
    let size = (scaled / SIZE_STEP).floor() * SIZE_STEP;
    if size >= slot.min {
        return Fitted {
            text: text.to_owned(),
            size,
            truncated: false,
        };
    }

    Fitted {
        text: ellipsise(text, slot.width, slot.min, &measure),
        size: slot.min,
        truncated: true,
    }
}

fn ellipsise(text: &str, width: f32, size: f32, measure: &dyn Fn(&str, f32) -> f32) -> String {
    let mut kept: Vec<char> = text.chars().collect();
    while !kept.is_empty() {
        kept.pop();
        let mut candidate: String = kept.iter().collect();
        candidate.push(ELLIPSIS);
        if measure(&candidate, size) <= width {
            return candidate;
        }
    }
    ELLIPSIS.to_string()
}

#[cfg(test)]
mod tests {
    use super::*;

    const VALUE: Slot = Slot::new(128.0, 56.0, 18.0);

    #[test]
    fn a_short_value_keeps_the_nominal_size() {
        let fitted = fit("1417", VALUE);
        assert_eq!(fitted.text, "1417");
        assert_eq!(fitted.size, VALUE.nominal);
        assert!(!fitted.truncated);
    }

    #[test]
    fn a_long_value_shrinks_before_it_is_cut() {
        let fitted = fit("1234567890", VALUE);
        assert_eq!(fitted.text, "1234567890", "nothing may be thrown away yet");
        assert!(fitted.size < VALUE.nominal);
        assert!(fitted.size >= VALUE.min);
        assert!(!fitted.truncated);
    }

    #[test]
    fn thirty_nine_digits_stay_inside_the_slot() {
        let huge = format!("{:.1}", f64::from(f32::MAX));
        assert!(huge.chars().count() >= 39, "{huge}");

        let fitted = fit(&huge, VALUE);
        assert!(fitted.truncated, "39 digits cannot fit legibly");
        assert!(fitted.text.ends_with(ELLIPSIS));
        assert!(font::width(&fitted.text, fitted.size) <= VALUE.width);
        assert_eq!(fitted.size, VALUE.min);
    }

    #[test]
    fn a_twenty_character_name_stays_inside_the_slot() {
        let name = "Constellation Andrmd";
        assert_eq!(name.chars().count(), 20);

        let fitted = fit(name, VALUE);
        assert!(font::width(&fitted.text, fitted.size) <= VALUE.width);
        assert!(fitted.size >= VALUE.min);
    }

    #[test]
    fn nothing_ever_measures_wider_than_its_slot() {
        let slots = [
            Slot::new(128.0, 56.0, 18.0),
            Slot::new(128.0, 48.0, 16.0),
            Slot::new(128.0, 22.0, 12.0),
            Slot::new(40.0, 20.0, 10.0),
        ];
        for slot in slots {
            for length in 1..=100 {
                for glyph in ['8', 'W', '.', '\u{2014}'] {
                    let text: String = std::iter::repeat_n(glyph, length).collect();
                    let fitted = fit(&text, slot);
                    assert!(
                        font::width(&fitted.text, fitted.size) <= slot.width + f32::EPSILON,
                        "{length}×{glyph:?} overflowed {slot:?} as {:?}@{}",
                        fitted.text,
                        fitted.size
                    );
                    assert!(fitted.size >= slot.min);
                }
            }
        }
    }

    #[test]
    fn an_empty_string_is_left_alone() {
        let fitted = fit("", VALUE);
        assert_eq!(fitted.text, "");
        assert_eq!(fitted.size, VALUE.nominal);
    }

    #[test]
    fn the_fitted_size_is_quantised_so_one_digest_is_one_image() {
        for text in ["12345678", "88888888", "1234567890123"] {
            let size = fit(text, VALUE).size;
            assert!(
                (size / SIZE_STEP).fract().abs() < 1e-4,
                "{text} fitted to {size}"
            );
        }
    }

    #[test]
    fn cutting_never_splits_a_character() {
        let wide = "é".repeat(80);
        let fitted = fit(&wide, VALUE);
        assert!(fitted.text.chars().all(|c| c == 'é' || c == ELLIPSIS));
    }
}
