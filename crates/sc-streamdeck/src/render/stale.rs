//! Greys, dims and badges a finished key or dial picture as STALE, like the stale lamps.

use tiny_skia::{Pixmap, PremultipliedColorU8, Transform};

use super::svg::{Svg, BEZEL, SIZE};
use super::{font, parse_svg, RenderError};

const BAR: f32 = 30.0;

const GREY: f32 = 0.88;
const DIM: f32 = 0.55;

/// Why a key is greyed out: the stream froze, or no game session is live.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Veil {
    Stale,
    Offline,
}

impl Veil {
    #[must_use]
    pub fn word(self) -> &'static str {
        match self {
            Self::Stale => "STALE",
            Self::Offline => "OFFLINE",
        }
    }

    /// The suffix a key's digest carries, so it repaints once when the veil changes.
    #[must_use]
    pub fn digest(veil: Option<Self>) -> &'static str {
        match veil {
            None => "",
            Some(Self::Stale) => "~stale",
            Some(Self::Offline) => "~offline",
        }
    }
}

pub fn apply(pixmap: &mut Pixmap, veil: Veil) -> Result<(), RenderError> {
    grey(pixmap);

    let mut badge = Svg::new();
    band(&mut badge, veil.word(), BAR_TEXT);
    let tree = parse_svg(badge.finish().as_str())?;
    resvg::render(&tree, Transform::identity(), &mut pixmap.as_mut());
    Ok(())
}

/// Where the band's top edge sits; a face with a band keeps its drawing above it.
pub const BAND_TOP: f32 = SIZE - BEZEL - BAR;

/// The bar along the key's bottom edge that carries a state word, as STALE draws it.
pub fn band(svg: &mut Svg, word: &str, text: impl std::fmt::Display) {
    svg.begin_bezel_clip();
    svg.raw(&format!(
        r##"<rect x="0" y="{BAND_TOP}" width="144" height="40" fill="{BAR_FILL}"/><rect x="0" y="{BAND_TOP}" width="144" height="2" fill="{BAR_EDGE}"/>"##
    ));
    svg.end_clip();
    svg.raw(&format!(
        r##"<text x="72" y="{}" font-family="{}" font-size="18" fill="{text}" text-anchor="middle" letter-spacing="2">{}</text>"##,
        SIZE - BEZEL - 9.0,
        font::family(),
        super::escape(word)
    ));
}

pub fn apply_dial(pixmap: &mut Pixmap, veil: Veil) -> Result<(), RenderError> {
    grey(pixmap);

    let (width, height) = (pixmap.width(), pixmap.height());
    #[allow(clippy::cast_precision_loss)] // a dial segment
    let (w, h) = (width as f32, height as f32);
    let top = h - 1.0 - DIAL_BAR;
    let mut badge = Svg::new();
    badge.define(&format!(
        r#"<clipPath id="dial"><rect x="1" y="1" width="{}" height="{}" rx="{DIAL_RADIUS}"/></clipPath>"#,
        w - 2.0,
        h - 2.0
    ));
    badge.raw(&format!(
        r##"<g clip-path="url(#dial)"><rect x="0" y="{top}" width="{w}" height="{DIAL_BAR}" fill="{BAR_FILL}"/><rect x="0" y="{top}" width="{w}" height="2" fill="{BAR_EDGE}"/></g>"##
    ));
    badge.raw(&format!(
        r##"<text x="{}" y="{}" font-family="{}" font-size="14" fill="{BAR_TEXT}" text-anchor="middle" letter-spacing="2">{}</text>"##,
        w / 2.0,
        h - 6.0,
        font::family(),
        veil.word()
    ));
    let tree = parse_svg(badge.finish_sized(width, height).as_str())?;
    resvg::render(&tree, Transform::identity(), &mut pixmap.as_mut());
    Ok(())
}

const DIAL_BAR: f32 = 20.0;
pub const DIAL_ABOVE_BAR: f32 = 0.8;
pub const DIAL_RADIUS: f32 = 9.0;

const BAR_FILL: &str = "#121822";
const BAR_EDGE: &str = "#3a4452";
const BAR_TEXT: &str = "#7d8894";

fn grey(pixmap: &mut Pixmap) {
    for pixel in pixmap.pixels_mut() {
        let (r, g, b) = (
            f32::from(pixel.red()),
            f32::from(pixel.green()),
            f32::from(pixel.blue()),
        );
        let luminance = 0.299 * r + 0.587 * g + 0.114 * b;
        #[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)] // bounded by the input
        let shade = |c: f32| {
            ((c + (luminance - c) * GREY) * DIM)
                .round()
                .clamp(0.0, 255.0) as u8
        };
        let (r, g, b) = (shade(r), shade(g), shade(b));
        let alpha = pixel.alpha();
        *pixel = PremultipliedColorU8::from_rgba(r.min(alpha), g.min(alpha), b.min(alpha), alpha)
            .unwrap_or(*pixel);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_stale_dial_is_greyed_and_badged_along_its_bottom() {
        let mut pixmap = Pixmap::new(200, 100).expect("a surface");
        pixmap.fill(tiny_skia::Color::from_rgba8(61, 157, 242, 255));
        apply_dial(&mut pixmap, Veil::Stale).expect("applies");

        let top = pixmap.pixel(100, 20).expect("in bounds");
        assert!(
            top.blue() < 157 && top.blue().abs_diff(top.red()) < 40,
            "{top:?}"
        );
        let badge = pixmap.pixel(20, 90).expect("in bounds");
        assert_eq!(
            (badge.red(), badge.green(), badge.blue()),
            (0x12, 0x18, 0x22)
        );
    }

    #[test]
    fn a_stale_picture_is_greyed_dimmed_and_badged() {
        let mut pixmap = Pixmap::new(144, 144).expect("a surface");
        pixmap.fill(tiny_skia::Color::from_rgba8(61, 157, 242, 255));
        apply(&mut pixmap, Veil::Stale).expect("applies");

        let top = pixmap.pixel(72, 20).expect("in bounds");
        assert!(top.blue() < 157, "dimmed: {top:?}");
        let spread = top.blue().abs_diff(top.red());
        assert!(spread < 40, "nearly grey: {top:?}");

        let badge = pixmap.pixel(30, 130).expect("in bounds");
        assert_eq!(
            (badge.red(), badge.green(), badge.blue()),
            (0x12, 0x18, 0x22)
        );
        let corner = pixmap.pixel(1, 142).expect("in bounds");
        assert_ne!(
            (corner.red(), corner.green(), corner.blue()),
            (0x12, 0x18, 0x22)
        );
    }
}
