//! An element-by-element SVG builder for documents whose shape depends on settings.

use super::{escape, font, Document, KEY_SIZE};
use crate::style::{palette, Face, Rgb};

pub const SIZE: f32 = KEY_SIZE as f32;

/// The frame inset; the Stream Deck's own larger key corner clips a frame drawn at the edge.
pub const BEZEL: f32 = 8.0;
pub const BEZEL_RADIUS: f32 = 20.0;

#[must_use]
pub fn n(value: f32) -> String {
    if (value.fract()).abs() < 1e-4 {
        format!("{}", value.round() as i64)
    } else {
        format!("{value:.1}")
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Anchor {
    Start,
    Middle,
    End,
}

impl Anchor {
    fn as_str(self) -> &'static str {
        match self {
            Anchor::Start => "start",
            Anchor::Middle => "middle",
            Anchor::End => "end",
        }
    }
}

pub struct Svg {
    out: String,
    defs: String,
}

pub const DEAD_MATRIX: [f32; 20] = {
    const R: f32 = 0xb0 as f32 / 255.0;
    const G: f32 = 0x14 as f32 / 255.0;
    const B: f32 = 0x1c as f32 / 255.0;
    [
        0.78 * R,
        0.0,
        0.0,
        0.0,
        0.22 * R, //
        0.0,
        0.78 * G,
        0.0,
        0.0,
        0.22 * G, //
        0.0,
        0.0,
        0.78 * B,
        0.0,
        0.22 * B, //
        0.0,
        0.0,
        0.0,
        1.0,
        0.0,
    ]
};

impl Default for Svg {
    fn default() -> Self {
        Self::new()
    }
}

impl Svg {
    #[must_use]
    pub fn new() -> Self {
        Self {
            out: String::with_capacity(1024),
            defs: String::new(),
        }
    }

    /// A hash of everything drawn so far, to skip rasterising a picture already on the key.
    #[must_use]
    pub fn digest(&self) -> u64 {
        crate::style::hash_of(&(&self.out, &self.defs))
    }

    /// A raw fragment. Callers pass only markup they built from numbers and constants.
    pub fn raw(&mut self, fragment: &str) {
        self.out.push_str(fragment);
    }

    pub fn vertical_gradient(&mut self, id: &str, color: Rgb, top: f32, bottom: f32) {
        self.defs.push_str(&format!(
            r#"<linearGradient id="{id}" x1="0" y1="0" x2="0" y2="1"><stop offset="0" stop-color="{color}" stop-opacity="{}"/><stop offset="1" stop-color="{color}" stop-opacity="{}"/></linearGradient>"#,
            n2(top),
            n2(bottom)
        ));
    }

    /// A definition already present is not added twice.
    pub fn define(&mut self, definition: &str) {
        if !self.defs.contains(definition) {
            self.defs.push_str(definition);
        }
    }

    pub fn face(&mut self, face: &Face, color: Rgb) {
        if face.opacity == 0 || face.see_through {
            return;
        }
        self.out.push_str(&format!(
            r#"<rect width="144" height="144" fill="{color}"{}/>"#,
            opacity_attr("fill-opacity", face.alpha())
        ));
    }

    #[allow(clippy::too_many_arguments)] // geometry is five numbers, and naming them is clearer
    pub fn rect(&mut self, x: f32, y: f32, w: f32, h: f32, rx: f32, fill: &str, opacity: f32) {
        if w <= 0.0 || h <= 0.0 {
            return;
        }
        self.out.push_str(&format!(
            r#"<rect x="{}" y="{}" width="{}" height="{}"{} fill="{fill}"{}/>"#,
            n(x),
            n(y),
            n(w),
            n(h),
            if rx > 0.0 {
                format!(r#" rx="{}""#, n(rx))
            } else {
                String::new()
            },
            opacity_attr("fill-opacity", opacity)
        ));
    }

    pub fn bezel_panel(&mut self, fill: &str, opacity: f32) {
        self.out.push_str(&format!(
            r#"<rect x="{0}" y="{0}" width="{1}" height="{1}" rx="{2}" fill="{fill}"{3}/>"#,
            n(BEZEL),
            n(SIZE - 2.0 * BEZEL),
            n(BEZEL_RADIUS),
            opacity_attr("fill-opacity", opacity)
        ));
    }

    pub fn begin_bezel_clip(&mut self) {
        if !self.defs.contains(r#"id="bezel""#) {
            self.defs.push_str(&format!(
                r#"<clipPath id="bezel"><rect x="{0}" y="{0}" width="{1}" height="{1}" rx="{2}"/></clipPath>"#,
                n(BEZEL),
                n(SIZE - 2.0 * BEZEL),
                n(BEZEL_RADIUS)
            ));
        }
        self.out.push_str(r#"<g clip-path="url(#bezel)">"#);
    }

    pub fn end_clip(&mut self) {
        self.out.push_str("</g>");
    }

    pub fn border(&mut self, width: f32, color: Rgb, opacity: f32) {
        self.ring(width, color, opacity, None, None);
    }

    /// [`Svg::border`] as one dash `(length, offset)`, in fractions of the perimeter, clockwise.
    pub fn ring(
        &mut self,
        width: f32,
        color: Rgb,
        opacity: f32,
        dash: Option<(f32, f32)>,
        filter: Option<&str>,
    ) {
        let inset = BEZEL + width / 2.0;
        let side = SIZE - 2.0 * inset;
        let radius = BEZEL_RADIUS - width / 2.0;
        let dash = dash.map_or_else(String::new, |(length, offset)| {
            let perimeter = 4.0 * (side - 2.0 * radius) + 2.0 * std::f32::consts::PI * radius;
            format!(
                r#" stroke-dasharray="{} {}" stroke-dashoffset="{}""#,
                n(perimeter * length),
                n(perimeter * (1.0 - length)),
                n(-perimeter * offset)
            )
        });
        let filter = filter.map_or_else(String::new, |id| format!(r#" filter="url(#{id})""#));
        self.out.push_str(&format!(
            r#"<rect x="{0}" y="{0}" width="{1}" height="{1}" rx="{2}" fill="none" stroke="{color}" stroke-width="{3}"{4}{dash}{filter}/>"#,
            n(inset),
            n(side),
            n(radius),
            n(width),
            opacity_attr("stroke-opacity", opacity)
        ));
    }

    /// A dash `length` long from `start` past twelve o'clock, clockwise; both are fractions.
    pub fn ring_from_top(
        &mut self,
        width: f32,
        color: Rgb,
        opacity: f32,
        start: f32,
        length: f32,
        filter: Option<&str>,
    ) {
        // The rect's path starts after the top-left corner; twelve o'clock is half the top edge on.
        let inset = BEZEL + width / 2.0;
        let side = SIZE - 2.0 * inset;
        let radius = BEZEL_RADIUS - width / 2.0;
        let perimeter = 4.0 * (side - 2.0 * radius) + 2.0 * std::f32::consts::PI * radius;
        let top = (side - 2.0 * radius) / 2.0 / perimeter;
        self.ring(
            width,
            color,
            opacity,
            Some((length.min(1.0), top + start)),
            filter,
        );
    }

    #[allow(clippy::too_many_arguments)]
    pub fn text(
        &mut self,
        x: f32,
        baseline: f32,
        size: f32,
        fill: Rgb,
        anchor: Anchor,
        content: &str,
        halo: Option<Rgb>,
    ) {
        self.text_in(
            x,
            baseline,
            size,
            fill,
            anchor,
            content,
            halo,
            font::Face::Condensed,
            false,
        );
    }

    #[allow(clippy::too_many_arguments)]
    pub fn text_in(
        &mut self,
        x: f32,
        baseline: f32,
        size: f32,
        fill: Rgb,
        anchor: Anchor,
        content: &str,
        halo: Option<Rgb>,
        face: font::Face,
        tabular: bool,
    ) {
        if content.is_empty() {
            return;
        }
        let halo = halo.map_or_else(String::new, |colour| {
            format!(
                r#" stroke="{colour}" stroke-width="{}" stroke-linejoin="round" paint-order="stroke""#,
                n((size / 7.0).max(2.0))
            )
        });

        if face == font::Face::Condensed && !tabular {
            self.out.push_str(&format!(
                r#"<text x="{}" y="{}" font-family="{}" font-size="{}" fill="{fill}" text-anchor="{}"{halo}>{}</text>"#,
                n(x),
                n(baseline),
                face.family(),
                n(size),
                anchor.as_str(),
                escape(content)
            ));
            return;
        }

        let glyphs = face.layout(content, tabular);
        let total = glyphs.last().map_or(0.0, |glyph| glyph.x + glyph.advance) * size;
        let start = match anchor {
            Anchor::Start => x,
            Anchor::Middle => x - total / 2.0,
            Anchor::End => x - total,
        };
        self.out.push_str(&format!(
            r#"<text y="{}" font-size="{}" fill="{fill}"{halo}>"#,
            n(baseline),
            n(size)
        ));
        for glyph in glyphs {
            if glyph.ch.is_whitespace() {
                continue;
            }
            self.out.push_str(&format!(
                r#"<tspan x="{:.2}" font-family="{}" font-weight="{}">{}</tspan>"#,
                start + (glyph.x + glyph.inset) * size,
                glyph.face.family(),
                glyph.face.weight(),
                escape(&glyph.ch.to_string())
            ));
        }
        self.out.push_str("</text>");
    }

    pub fn dead_tint(&mut self) {
        let red = palette::DEAD;
        self.out.push_str(&format!(
            r#"<rect width="144" height="144" fill="{red}" style="mix-blend-mode:multiply"/><rect width="144" height="144" fill="{red}" fill-opacity="0.22"/>"#
        ));
        self.border(4.0, palette::DEAD_FRAME, 1.0);
    }

    pub fn dead_tint_for(&mut self, face: &Face) {
        if !face.is_transparent() {
            self.dead_tint();
            return;
        }
        self.defs.push_str(&format!(
            r#"<filter id="dead" x="0" y="0" width="1" height="1" color-interpolation-filters="sRGB"><feColorMatrix type="matrix" values="{}"/></filter>"#,
            DEAD_MATRIX
                .iter()
                .map(|v| n2(*v))
                .collect::<Vec<_>>()
                .join(" ")
        ));
        self.out = format!(r#"<g filter="url(#dead)">{}</g>"#, self.out);
        self.border(4.0, palette::DEAD_FRAME, 1.0);
    }

    #[must_use]
    pub fn finish(self) -> Document {
        self.finish_sized(KEY_SIZE, KEY_SIZE)
    }

    #[must_use]
    pub fn finish_sized(self, width: u32, height: u32) -> Document {
        let mut document = String::with_capacity(self.out.len() + self.defs.len() + 160);
        document.push_str(&format!(
            r#"<svg xmlns="http://www.w3.org/2000/svg" width="{width}" height="{height}" viewBox="0 0 {width} {height}">"#
        ));
        if !self.defs.is_empty() {
            document.push_str("<defs>");
            document.push_str(&self.defs);
            document.push_str("</defs>");
        }
        document.push_str(&self.out);
        document.push_str("</svg>");
        Document(document)
    }
}

// Two places for opacities, which one place would visibly band.
fn n2(value: f32) -> String {
    let rounded = (value * 100.0).round() / 100.0;
    if (rounded.fract()).abs() < 1e-4 {
        format!("{}", rounded as i64)
    } else {
        format!("{rounded:.2}")
    }
}

fn opacity_attr(name: &str, opacity: f32) -> String {
    if opacity >= 1.0 {
        String::new()
    } else {
        format!(r#" {name}="{}""#, n2(opacity.max(0.0)))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::style::{Role, Theme};

    #[test]
    fn a_see_through_face_paints_nothing() {
        let face = Face::from_settings(
            &serde_json::json!({ "see_through": true, "bg_opacity": 100 }),
            false,
            crate::style::FaceKind::Drawn,
        );
        let mut svg = Svg::new();
        svg.face(&face, Theme::default().get(Role::Face));
        let pixmap = svg.finish().rasterise(None).expect("renders");
        assert!(pixmap.pixels().iter().all(|p| p.alpha() == 0));
    }

    #[test]
    fn a_built_document_parses() {
        let mut svg = Svg::new();
        svg.vertical_gradient("g", Theme::default().get(Role::Accent), 0.6, 0.0);
        svg.face(&Face::plain(), Theme::default().get(Role::Face));
        svg.rect(8.0, 8.0, 20.0, 20.0, 3.0, "url(#g)", 0.5);
        svg.border(4.0, Theme::default().get(Role::Accent), 1.0);
        svg.text(
            72.0,
            80.0,
            40.0,
            Theme::default().get(Role::Value),
            Anchor::Middle,
            "<A&B>",
            Some(Theme::default().get(Role::Face)),
        );
        svg.dead_tint();
        let document = svg.finish();
        assert!(
            super::super::parse_svg(document.as_str()).is_ok(),
            "{}",
            document.as_str()
        );
    }

    #[test]
    fn numbers_print_stably() {
        assert_eq!(n(12.0), "12");
        assert_eq!(n(12.26), "12.3");
        assert_eq!(n2(0.333), "0.33");
        assert_eq!(n2(1.0), "1");
    }
}
