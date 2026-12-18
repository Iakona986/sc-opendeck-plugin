//! The hold-to-confirm overlay: the action's art behind a wash, ringed by a bar that closes.

use super::{escape, fill, font, Document, WARN_FILL};
use crate::style::{Role, Theme};

const HOLD: &str = include_str!("templates/hold.svg");

pub const STEPS: u8 = 20;

pub const CLEARED: &str = "hold clear";

// Perimeter of the ring in `templates/hold.svg`; a test keeps the two matching.
const RING_SIDE: f32 = 124.0;
const RING_RADIUS: f32 = 16.0;
const RING_PERIMETER: f32 =
    4.0 * (RING_SIDE - 2.0 * RING_RADIUS) + 2.0 * std::f32::consts::PI * RING_RADIUS;

const RING_START: f32 = RING_SIDE / 2.0 - RING_RADIUS;

const CAPTION: &str = "HOLD";
const CAPTION_SIZE: f32 = 22.0;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Overlay {
    /// `0..=STEPS`. Zero is the armed-but-not-yet frame the key shows the instant it is pressed.
    pub step: u8,
}

impl Overlay {
    #[must_use]
    pub fn new(step: u8) -> Self {
        Self {
            step: step.min(STEPS),
        }
    }

    #[must_use]
    pub fn at(elapsed_ms: u128, total_ms: u128) -> Self {
        if total_ms == 0 {
            return Self::new(STEPS);
        }
        let step = elapsed_ms.saturating_mul(u128::from(STEPS)) / total_ms;
        Self::new(u8::try_from(step).unwrap_or(STEPS))
    }

    #[must_use]
    pub fn digest(&self) -> String {
        self.digest_in(&Theme::current())
    }

    fn digest_in(&self, theme: &Theme) -> String {
        format!(
            "hold {} {} {} {}",
            self.step,
            theme.get(Role::Face),
            theme.get(Role::Track),
            theme.get(Role::Value)
        )
    }

    #[must_use]
    pub fn render(&self, over_art: bool) -> Document {
        self.render_in(&Theme::current(), over_art)
    }

    fn render_in(&self, theme: &Theme, over_art: bool) -> Document {
        let face = theme.get(Role::Face);
        let base = if over_art {
            format!(r#"<rect width="144" height="144" fill="{face}" opacity="0.62"/>"#)
        } else {
            format!(r#"<rect width="144" height="144" fill="{face}"/>"#)
        };

        fill(
            HOLD,
            &[
                ("base", &base),
                ("family", font::family()),
                ("track_fill", &theme.get(Role::Track).to_string()),
                ("arc_fill", WARN_FILL),
                ("arc_dash", &self.dash()),
                // A dash offset shifts the pattern backwards, so a forward start is negative.
                ("arc_offset", &format!("{:.2}", -RING_START)),
                ("label", &escape(CAPTION)),
                ("label_size", &format!("{CAPTION_SIZE:.0}")),
                ("label_fill", &theme.get(Role::Value).to_string()),
            ],
        )
    }

    fn dash(&self) -> String {
        let drawn = self.arc_length();
        if self.step >= STEPS {
            return "none".to_owned();
        }
        format!("{drawn:.2} {:.2}", RING_PERIMETER - drawn)
    }

    fn arc_length(&self) -> f32 {
        RING_PERIMETER * f32::from(self.step.min(STEPS)) / f32::from(STEPS)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    use crate::style::Rgb;

    const BASE_FILL: &str = "#0a1220";

    #[test]
    fn the_overlay_follows_the_theme() {
        let theme = Theme::default()
            .with(Role::Face, Rgb(1, 2, 3))
            .with(Role::Track, Rgb(4, 5, 6))
            .with(Role::Value, Rgb(7, 8, 9));
        let overlay = Overlay::new(5);
        let svg = overlay.render_in(&theme, false);
        for colour in ["#010203", "#040506", "#070809"] {
            assert!(svg.as_str().contains(colour), "no {colour}");
        }
        assert_ne!(
            overlay.digest_in(&theme),
            overlay.digest_in(&Theme::default())
        );
    }

    #[test]
    fn a_hold_quantises_to_one_step_per_tick() {
        let total = 1_500u128;
        let steps: std::collections::BTreeSet<u8> = (0..=total)
            .map(|elapsed| Overlay::at(elapsed, total).step)
            .collect();
        assert_eq!(steps.len(), usize::from(STEPS) + 1);
        assert_eq!(Overlay::at(0, total).step, 0);
        assert_eq!(Overlay::at(750, total).step, STEPS / 2);
        assert_eq!(Overlay::at(1_500, total).step, STEPS);
    }

    #[test]
    fn a_hold_past_its_duration_clamps_rather_than_wrapping() {
        assert_eq!(Overlay::at(9_000, 1_500).step, STEPS);
        assert_eq!(Overlay::new(200).step, STEPS);
        assert_eq!(Overlay::at(10, 0).step, STEPS);
    }

    #[test]
    fn each_step_is_its_own_digest_and_nothing_else_is() {
        let digests: std::collections::BTreeSet<String> = (0..=STEPS)
            .map(|step| Overlay::new(step).digest())
            .collect();
        assert_eq!(digests.len(), usize::from(STEPS) + 1);
        assert!(
            !digests.contains(CLEARED),
            "the cleared digest must not collide with a frame, or the revert would be suppressed"
        );
    }

    #[test]
    fn every_frame_composes_a_document_that_parses() {
        for step in 0..=STEPS {
            for over_art in [false, true] {
                let document = Overlay::new(step).render(over_art);
                assert!(
                    super::super::parse_svg(document.as_str()).is_ok(),
                    "step {step} over_art={over_art} produced {}",
                    document.as_str()
                );
                assert_eq!(
                    document.as_str().contains(BASE_FILL) && !document.as_str().contains("opacity"),
                    !over_art,
                    "bundled art must not be painted over"
                );
            }
        }
    }

    #[test]
    fn the_ring_fills_proportionally_and_starts_empty() {
        let close = |step: u8, want: f32| {
            let got = Overlay::new(step).arc_length();
            assert!((got - want).abs() < 1e-3, "step {step}: {got} != {want}");
        };
        assert_eq!(Overlay::new(0).arc_length(), 0.0);
        close(STEPS, RING_PERIMETER);
        close(STEPS / 2, RING_PERIMETER / 2.0);
        close(1, RING_PERIMETER / f32::from(STEPS));
    }

    #[test]
    fn the_dash_pattern_is_exactly_one_perimeter_long() {
        for step in 1..STEPS {
            let dash = Overlay::new(step).dash();
            let (drawn, gap) = dash.split_once(' ').expect("`<dash> <gap>`");
            let total: f32 =
                drawn.parse::<f32>().expect("a number") + gap.parse::<f32>().expect("a number");
            assert!(
                (total - RING_PERIMETER).abs() < 0.02,
                "step {step}: {dash} sums to {total}, not {RING_PERIMETER}"
            );
        }
        assert_eq!(Overlay::new(0).dash(), "0.00 468.53");
        assert_eq!(
            Overlay::new(STEPS).dash(),
            "none",
            "a completed ring is a solid stroke, not a zero-length gap"
        );
    }

    #[test]
    fn the_bar_starts_at_twelve_o_clock() {
        let document = Overlay::new(5).render(false);
        assert!(
            document
                .as_str()
                .contains(&format!(r#"stroke-dashoffset="-{RING_START:.2}""#)),
            "{}",
            document.as_str()
        );
        assert_eq!(RING_START, 46.0, "half the top edge of the ring");
    }

    #[test]
    fn the_ring_geometry_matches_the_template() {
        assert!(
            HOLD.contains(&format!(
                r#"width="{RING_SIDE:.0}" height="{RING_SIDE:.0}""#
            )),
            "the ring is no longer {RING_SIDE} wide: {HOLD}"
        );
        assert!(
            HOLD.contains(&format!(r#"rx="{RING_RADIUS:.0}""#)),
            "the ring's corner radius is no longer {RING_RADIUS}: {HOLD}"
        );
    }
}
