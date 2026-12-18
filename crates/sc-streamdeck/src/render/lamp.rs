//! Draws an annunciator lamp with a user-changed label, matching the bundled frames that `cargo xtask ann-art` draws.

use sd_protocol::ImageSource;

use super::fit::{self, Slot};
use super::font::Face as FontFace;
use super::gauge::TextSize;
use super::label as scale;
use super::svg::{Anchor, Svg, BEZEL, BEZEL_RADIUS};
use super::{art, Document, Layer, RenderError};
use crate::keys::annunciator::{Phase, State};
use crate::style::{Face, Rgb};

const GLASS: Rgb = Rgb(5, 8, 16);
const TEXT_MUTED: Rgb = Rgb(77, 88, 104);
const NOMINAL: Rgb = Rgb(0, 238, 188);
const CAUTION: Rgb = Rgb(240, 180, 48);
const WARNING: Rgb = Rgb(239, 68, 66);
const NOMINAL_GLOW: Rgb = Rgb(0, 212, 170);
const CAUTION_GLOW: Rgb = Rgb(224, 165, 38);
const WARNING_GLOW: Rgb = Rgb(218, 54, 51);
const WARNING_HOT: Rgb = Rgb(255, 72, 68);
const BORDER_IDLE: Rgb = Rgb(140, 155, 170);
const BORDER_DARK: Rgb = Rgb(139, 148, 158);
// Boosts the CSS border alphas so the edge reads at 72 px.
const BORDER_BOOST: f32 = 2.4;

// Mirrors the art script's `LOOKS` table: `(fill, fill alpha, border, border alpha, text)`.
fn look(state: State, lit: bool) -> (Rgb, f32, Rgb, f32, Rgb) {
    match (state, lit) {
        (State::Off, _) => (GLASS, 0.0, BORDER_IDLE, 0.13, TEXT_MUTED),
        (State::Nominal, _) => (NOMINAL_GLOW, 0.13, NOMINAL_GLOW, 0.30, NOMINAL),
        (State::Caution, _) => (CAUTION_GLOW, 0.42, CAUTION_GLOW, 0.30, CAUTION),
        (State::Warning, _) => (WARNING_GLOW, 0.46, WARNING_GLOW, 0.35, WARNING),
        (State::FlashMinor, true) => (CAUTION_GLOW, 0.52, CAUTION_GLOW, 0.40, CAUTION),
        (State::FlashMajor, true) => (WARNING_GLOW, 0.62, WARNING_GLOW, 0.50, WARNING_HOT),
        (State::FlashMinor | State::FlashMajor, false) => {
            (GLASS, 0.0, BORDER_DARK, 0.12, TEXT_MUTED)
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct LampLabel {
    pub text: String,
    pub size: TextSize,
    pub font: FontFace,
}

impl LampLabel {
    fn slot(&self) -> Slot {
        let width = 144.0 - 2.0 * (BEZEL + 12.0);
        scale::slot(self.size, scale::standard(width), width)
    }
}

pub fn draw(
    label: &LampLabel,
    state: State,
    phase: Phase,
    face: &Face,
) -> Result<ImageSource, RenderError> {
    let background = face.background.as_deref().and_then(art::load_background);
    let layers: Vec<Layer<'_>> = background
        .as_deref()
        .map(Layer::opaque)
        .into_iter()
        .collect();
    document(label, state, phase, face).png_image_finished(&layers, phase == Phase::Stale)
}

fn document(label: &LampLabel, state: State, phase: Phase, face: &Face) -> Document {
    let lit = matches!(phase, Phase::Lit | Phase::Stale);
    let (fill, fill_alpha, border, border_alpha, text) = look(state, lit);
    let body = GLASS.mix(fill, fill_alpha);

    let mut svg = Svg::new();
    if !face.is_transparent() {
        svg.rect(
            0.0,
            0.0,
            144.0,
            144.0,
            0.0,
            &GLASS.to_string(),
            face.alpha(),
        );
    }
    svg.bezel_panel(&body.to_string(), 1.0);
    for step in 0..8u8 {
        let strength = (1.0 - f32::from(step) / 8.0).powi(2);
        let glow = body.mix(fill, fill_alpha * strength * 0.55);
        let inset = BEZEL + 1.5 + f32::from(step);
        svg.raw(&format!(
            r#"<rect x="{inset:.1}" y="{inset:.1}" width="{w:.1}" height="{w:.1}" rx="{r:.1}" fill="none" stroke="{glow}" stroke-width="1"/>"#,
            w = 144.0 - 2.0 * inset,
            r = (BEZEL_RADIUS - 1.5 - f32::from(step)).max(2.0),
        ));
    }
    let edge = GLASS.mix(border, (border_alpha * BORDER_BOOST).min(1.0));
    svg.raw(&format!(
        r#"<rect x="{i:.1}" y="{i:.1}" width="{w:.1}" height="{w:.1}" rx="{r:.1}" fill="none" stroke="{edge}" stroke-width="4"/>"#,
        i = BEZEL + 2.0,
        w = 144.0 - 2.0 * (BEZEL + 2.0),
        r = BEZEL_RADIUS - 2.0,
    ));

    let fitted = fit::fit_in(&label.text, label.slot(), label.font, false);
    let baseline = 72.0 + fitted.size * label.font.cap_height() / 2.0;
    svg.text_in(
        72.0,
        baseline,
        fitted.size,
        text,
        Anchor::Middle,
        &fitted.text,
        None,
        label.font,
        false,
    );

    if face.tinted {
        svg.dead_tint_for(face);
    }
    svg.finish()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn drawn(size: TextSize) -> (f32, f32) {
        let label = LampLabel {
            text: "GO".to_owned(),
            size,
            font: FontFace::Condensed,
        };
        let texts =
            scale::texts(document(&label, State::Nominal, Phase::Lit, &Face::plain()).as_str());
        assert_eq!(texts.len(), 1);
        (texts[0].1, texts[0].2)
    }

    #[test]
    fn the_lamp_label_obeys_the_label_scale() {
        let sizes = [
            TextSize::Small,
            TextSize::Medium,
            TextSize::Large,
            TextSize::Huge,
        ]
        .map(|size| drawn(size).1);
        assert_eq!(sizes, [16.0, 20.0, 26.0, 32.0]);
        assert_eq!(drawn(TextSize::Auto).1, scale::STANDARD.0);
    }

    #[test]
    fn an_xl_lamp_label_stays_inside_the_glass() {
        let (baseline, size) = drawn(TextSize::Huge);
        let (top, bottom) = scale::cap_box(baseline, size);
        assert!(
            top > BEZEL + 4.0 && bottom < 144.0 - BEZEL - 4.0,
            "{top}..{bottom}"
        );
    }
}
