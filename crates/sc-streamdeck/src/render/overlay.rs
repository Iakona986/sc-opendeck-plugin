//! Composites bundled art with a key's [`Face`]: background, art at the face's opacity, and the death tint.

use sd_protocol::ImageSource;

use super::svg::Svg;
use super::{art, Layer, RenderError};
use crate::outbound::COMPOSITED;
use crate::style::Face;

pub fn compose(face: &Face, art: Option<&tiny_skia::Pixmap>) -> Result<ImageSource, RenderError> {
    compose_marked(face, art, false)
}

/// [`compose`], greyed out when `stale`.
pub fn compose_marked(
    face: &Face,
    art: Option<&tiny_skia::Pixmap>,
    stale: bool,
) -> Result<ImageSource, RenderError> {
    let background = face.background.as_deref().and_then(art::load_background);
    let mut layers = Vec::with_capacity(2);
    if let Some(background) = background.as_deref() {
        layers.push(Layer::opaque(background));
    }

    let mut svg = Svg::new();
    match art {
        Some(art) => layers.push(Layer::art(art, face, background.is_some())),
        None => svg.face(face, face.color),
    }
    if face.tinted {
        svg.dead_tint_for(face);
    }
    svg.finish().png_image_finished(&layers, stale)
}

#[must_use]
pub fn digest(art: &str, face: &Face) -> String {
    format!("{COMPOSITED}{art}\u{1f}{}", face.digest())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::style::FaceKind;
    use serde_json::json;

    fn art() -> tiny_skia::Pixmap {
        let mut pixmap = tiny_skia::Pixmap::new(144, 144).expect("a surface");
        pixmap.fill(tiny_skia::Color::from_rgba8(200, 200, 200, 255));
        pixmap
    }

    #[test]
    fn the_tint_reddens_the_art() {
        let face = Face::from_settings(&json!({}), true, FaceKind::Art);
        let art = art();
        let tinted = compose(&face, Some(&art)).expect("composes");
        let plain = compose(&Face::plain(), Some(&art)).expect("composes");
        assert_ne!(tinted, plain);
    }

    #[test]
    fn the_tint_turns_light_art_red_not_pink() {
        use base64::Engine as _;
        let face = Face::from_settings(&json!({}), true, FaceKind::Art);
        let ImageSource::Base64(uri) = compose(&face, Some(&art())).expect("composes") else {
            panic!("a data URI");
        };
        let png = base64::engine::general_purpose::STANDARD
            .decode(uri.trim_start_matches("data:image/png;base64,"))
            .expect("base64");
        let pixmap = tiny_skia::Pixmap::decode_png(&png).expect("a png");
        let centre = pixmap.pixel(72, 72).expect("in bounds").demultiply();
        assert!(centre.red() > 100, "red: {centre:?}");
        assert!(
            centre.green() < 50 && centre.blue() < 50,
            "not pink — green and blue stay low: {centre:?}"
        );
    }

    fn lamp() -> tiny_skia::Pixmap {
        let mut pixmap = tiny_skia::Pixmap::new(144, 144).expect("a surface");
        pixmap.fill(tiny_skia::Color::from_rgba8(5, 8, 16, 255));
        let paint = |r, g, b| {
            let mut paint = tiny_skia::Paint::default();
            paint.set_color_rgba8(r, g, b, 255);
            paint
        };
        let rect = |x, y, w, h| tiny_skia::Rect::from_xywh(x, y, w, h).expect("a rect");
        let id = tiny_skia::Transform::identity();
        pixmap.fill_rect(rect(10.0, 10.0, 124.0, 124.0), &paint(97, 74, 25), id, None);
        pixmap.fill_rect(
            rect(60.0, 60.0, 24.0, 24.0),
            &paint(240, 240, 240),
            id,
            None,
        );
        pixmap
    }

    fn pixels(image: &ImageSource) -> tiny_skia::Pixmap {
        use base64::Engine as _;
        let ImageSource::Base64(uri) = image else {
            panic!("a data URI");
        };
        let png = base64::engine::general_purpose::STANDARD
            .decode(uri.trim_start_matches("data:image/png;base64,"))
            .expect("base64");
        tiny_skia::Pixmap::decode_png(&png).expect("a png")
    }

    #[test]
    fn see_through_drops_the_backdrop_and_keeps_the_glyph() {
        let face = Face::from_settings(&json!({ "see_through": true }), false, FaceKind::Art);
        assert!(face.needs_compositing());
        let out = pixels(&compose(&face, Some(&lamp())).expect("composes"));
        assert_eq!(out.pixel(2, 2).expect("in bounds").alpha(), 0, "surround");
        let panel = out.pixel(20, 20).expect("in bounds");
        assert!(
            panel.alpha() > 40 && panel.alpha() < 160,
            "panel is a wash: {panel:?}"
        );
        assert!(out.pixel(72, 72).expect("in bounds").alpha() > 200, "glyph");
    }

    #[test]
    fn a_dead_see_through_key_stays_see_through() {
        let face = Face::from_settings(&json!({ "see_through": true }), true, FaceKind::Art);
        let out = pixels(&compose(&face, Some(&lamp())).expect("composes"));
        assert_eq!(
            out.pixel(30, 2).expect("in bounds").alpha(),
            0,
            "no opaque red square"
        );
        let glyph = out.pixel(72, 72).expect("in bounds").demultiply();
        assert!(glyph.red() > 100 && glyph.green() < 50, "red: {glyph:?}");
    }

    #[test]
    fn a_digest_changes_with_the_face_and_is_marked_composited() {
        let alive = Face::from_settings(&json!({ "bg_opacity": 50 }), false, FaceKind::Art);
        let dead = Face::from_settings(&json!({ "bg_opacity": 50 }), true, FaceKind::Art);
        assert_ne!(digest("imgs/a", &alive), digest("imgs/a", &dead));
        assert!(digest("imgs/a", &alive).starts_with(COMPOSITED));
    }
}
