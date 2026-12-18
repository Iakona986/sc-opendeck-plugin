//! Key rendering: SVG templates sent to the app as SVG, or rasterised here to PNG.

pub mod art;
pub mod fit;
pub mod font;
pub mod gauge;
pub mod hold;
pub mod inop;
pub mod intro;
pub mod label;
pub mod lamp;
pub mod locked;
pub mod meter;
pub mod overlay;
pub mod press_overlay;
pub mod quantum_face;
pub mod spatter;
pub mod stale;
pub mod svg;
pub mod switch_face;
pub mod tape;
pub mod toggle;
pub mod trigger_face;
pub mod zones;

use base64::engine::general_purpose::STANDARD;
use base64::Engine as _;
use resvg::usvg;
use sd_protocol::ImageSource;
use tiny_skia::{Pixmap, PixmapPaint, Transform};

use crate::keys::ActionKind;

/// The @2x key size; everything is authored at this scale and the app downsamples for @1x.
pub const KEY_SIZE: u32 = 144;

pub const BASE_FILL: &str = "#0a1220";
pub const WARN_FILL: &str = "#f0a020";

#[derive(Clone, Copy)]
pub struct Layer<'a> {
    pub art: &'a Pixmap,
    /// 0 to 1.
    pub opacity: f32,
    pub screen: bool,
    pub knockout: bool,
    pub tint: bool,
}

impl<'a> Layer<'a> {
    #[must_use]
    pub fn opaque(art: &'a Pixmap) -> Self {
        Self {
            art,
            opacity: 1.0,
            screen: false,
            knockout: false,
            tint: false,
        }
    }

    #[must_use]
    pub fn art(art: &'a Pixmap, face: &crate::style::Face, over_background: bool) -> Self {
        let screen = face.screen && over_background;
        Self {
            art,
            opacity: face.alpha(),
            screen,
            knockout: face.see_through && !screen,
            tint: face.tinted && face.is_transparent(),
        }
    }
}

// Premultiplied: the constant column scales by alpha, so a transparent pixel stays transparent.
fn tint_dead(pixmap: &mut Pixmap) {
    let m = svg::DEAD_MATRIX;
    for pixel in pixmap.pixels_mut() {
        let a = f32::from(pixel.alpha());
        #[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)] // clamped
        let channel = |c: u8, row: usize| -> u8 {
            (f32::from(c) * m[row * 5 + row] + a * m[row * 5 + 4])
                .round()
                .clamp(0.0, a) as u8
        };
        let (r, g, b) = (
            channel(pixel.red(), 0),
            channel(pixel.green(), 1),
            channel(pixel.blue(), 2),
        );
        *pixel =
            tiny_skia::PremultipliedColorU8::from_rgba(r, g, b, pixel.alpha()).unwrap_or(*pixel);
    }
}

// Below this a channel counts as backdrop; bundled art sits on near-black, not true black.
const KNOCKOUT_FLOOR: u8 = 24;

#[must_use]
pub fn knockout(art: &Pixmap) -> Pixmap {
    let mut out = art.clone(); // clone: the art is cached and shared; this is a one-off variant
    let floor = u16::from(KNOCKOUT_FLOOR);
    for pixel in out.pixels_mut() {
        let lift = |c: u8| -> u8 {
            let c = u16::from(c).saturating_sub(floor);
            #[allow(clippy::cast_possible_truncation)] // at most 255
            let lifted = (c * 255 / (255 - floor)) as u8;
            lifted
        };
        let alpha = u16::from(pixel.alpha());
        let scale = |c: u8| -> u8 {
            #[allow(clippy::cast_possible_truncation)] // at most 255
            let scaled = (u16::from(lift(c)) * alpha / 255) as u8;
            scaled
        };
        let (r, g, b) = (
            scale(pixel.red()),
            scale(pixel.green()),
            scale(pixel.blue()),
        );
        let a = r.max(g).max(b);
        *pixel = tiny_skia::PremultipliedColorU8::from_rgba(r, g, b, a).unwrap_or(*pixel);
    }
    out
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum OutputPath {
    Svg,
    Png,
}

#[must_use]
pub fn output_path(kind: &ActionKind) -> Option<OutputPath> {
    match kind {
        ActionKind::Gauge
        | ActionKind::Boost
        | ActionKind::MasterMode
        | ActionKind::OperatorMode
        | ActionKind::QuantumDrive
        | ActionKind::Mission
        | ActionKind::FlightInstrument
        | ActionKind::Status
        | ActionKind::Pilot
        | ActionKind::ShipStatus
        | ActionKind::Navigation => Some(OutputPath::Png),

        ActionKind::EncoderMasterMode
        | ActionKind::EncoderNavigation
        | ActionKind::EncoderMission
        | ActionKind::EncoderGame
        | ActionKind::EncoderPilot
        | ActionKind::EncoderShip
        | ActionKind::EncoderInstruments => Some(OutputPath::Png),

        ActionKind::Trigger | ActionKind::PageNav => Some(OutputPath::Png),

        ActionKind::StateToggle | ActionKind::Annunciator | ActionKind::Other(_) => None,
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Document(String);

impl Document {
    #[must_use]
    pub fn as_str(&self) -> &str {
        &self.0
    }

    pub fn into_svg_image(self) -> Result<ImageSource, RenderError> {
        parse_svg(&self.0)?;
        Ok(ImageSource::svg_base64(&STANDARD.encode(self.0)))
    }

    pub fn png_image(&self, beneath: Option<&Pixmap>) -> Result<ImageSource, RenderError> {
        Ok(ImageSource::png_base64(
            &STANDARD.encode(self.png_bytes(beneath)?),
        ))
    }

    pub fn png_image_over(&self, layers: &[Layer<'_>]) -> Result<ImageSource, RenderError> {
        self.png_image_finished(layers, false)
    }

    pub fn png_image_finished(
        &self,
        layers: &[Layer<'_>],
        stale: bool,
    ) -> Result<ImageSource, RenderError> {
        self.png_image_veiled(layers, stale.then_some(stale::Veil::Stale))
    }

    pub fn png_image_veiled(
        &self,
        layers: &[Layer<'_>],
        veil: Option<stale::Veil>,
    ) -> Result<ImageSource, RenderError> {
        self.png_image_marked(layers, veil, false)
    }

    /// The finished key, tinted red for death and then greyed under `veil`.
    pub fn png_image_marked(
        &self,
        layers: &[Layer<'_>],
        veil: Option<stale::Veil>,
        dead: bool,
    ) -> Result<ImageSource, RenderError> {
        let mut pixmap = self.rasterise_layers(layers)?;
        if dead {
            tint_dead(&mut pixmap);
            let mut frame = svg::Svg::new();
            frame.border(4.0, crate::style::palette::DEAD_FRAME, 1.0);
            draw_over(&mut pixmap, &frame.finish())?;
        }
        if let Some(veil) = veil {
            stale::apply(&mut pixmap, veil)?;
        }
        Ok(ImageSource::png_base64(
            &STANDARD.encode(encode_png(&pixmap)?),
        ))
    }

    pub fn png_image_dial(
        &self,
        width: u32,
        height: u32,
        veil: Option<stale::Veil>,
        dead: bool,
    ) -> Result<ImageSource, RenderError> {
        let tree = parse_svg(&self.0)?;
        let mut pixmap = Pixmap::new(width, height).ok_or(RenderError::Allocate)?;
        resvg::render(&tree, Transform::identity(), &mut pixmap.as_mut());
        if dead {
            tint_dead(&mut pixmap);
            let mut frame = svg::Svg::new();
            #[allow(clippy::cast_precision_loss)] // a dial segment
            let (w, h) = (width as f32, height as f32);
            frame.raw(&format!(
                r#"<rect x="2" y="2" width="{}" height="{}" rx="{}" fill="none" stroke="{}" stroke-width="3"/>"#,
                w - 4.0,
                h - 4.0,
                stale::DIAL_RADIUS,
                crate::style::palette::DEAD_FRAME
            ));
            draw_over(&mut pixmap, &frame.finish_sized(width, height))?;
        }
        if let Some(veil) = veil {
            stale::apply_dial(&mut pixmap, veil)?;
        }
        Ok(ImageSource::png_base64(
            &STANDARD.encode(encode_png(&pixmap)?),
        ))
    }

    pub fn png_bytes(&self, beneath: Option<&Pixmap>) -> Result<Vec<u8>, RenderError> {
        encode_png(&self.rasterise(beneath)?)
    }

    pub fn rasterise(&self, beneath: Option<&Pixmap>) -> Result<Pixmap, RenderError> {
        match beneath {
            Some(art) => self.rasterise_layers(&[Layer::opaque(art)]),
            None => self.rasterise_layers(&[]),
        }
    }

    pub fn rasterise_layers(&self, layers: &[Layer<'_>]) -> Result<Pixmap, RenderError> {
        let tree = parse_svg(&self.0)?;
        let mut pixmap = Pixmap::new(KEY_SIZE, KEY_SIZE).ok_or(RenderError::Allocate)?;

        for layer in layers {
            if layer.opacity <= 0.0 {
                continue;
            }
            let knocked;
            let art = if layer.knockout || layer.tint {
                let mut art = if layer.knockout {
                    knockout(layer.art)
                } else {
                    layer.art.clone() // clone: tinted in place; the cached art stays clean
                };
                if layer.tint {
                    tint_dead(&mut art);
                }
                knocked = art;
                &knocked
            } else {
                layer.art
            };
            let scale_x = KEY_SIZE as f32 / art.width() as f32;
            let scale_y = KEY_SIZE as f32 / art.height() as f32;
            let paint = PixmapPaint {
                opacity: layer.opacity.min(1.0),
                quality: tiny_skia::FilterQuality::Bilinear,
                blend_mode: if layer.screen {
                    tiny_skia::BlendMode::Screen
                } else {
                    tiny_skia::BlendMode::SourceOver
                },
            };
            pixmap.draw_pixmap(
                0,
                0,
                art.as_ref(),
                &paint,
                Transform::from_scale(scale_x, scale_y),
                None,
            );
        }

        resvg::render(&tree, Transform::identity(), &mut pixmap.as_mut());
        Ok(pixmap)
    }
}

fn draw_over(pixmap: &mut Pixmap, document: &Document) -> Result<(), RenderError> {
    let tree = parse_svg(document.as_str())?;
    resvg::render(&tree, Transform::identity(), &mut pixmap.as_mut());
    Ok(())
}

fn encode_png(pixmap: &Pixmap) -> Result<Vec<u8>, RenderError> {
    // `Pixmap` stores premultiplied alpha; PNG wants straight.
    let mut rgba = Vec::with_capacity(pixmap.data().len());
    for pixel in pixmap.pixels() {
        let colour = pixel.demultiply();
        rgba.extend_from_slice(&[colour.red(), colour.green(), colour.blue(), colour.alpha()]);
    }

    let mut out = Vec::with_capacity(rgba.len() / 4);
    let mut encoder = png::Encoder::new(&mut out, pixmap.width(), pixmap.height());
    encoder.set_color(png::ColorType::Rgba);
    encoder.set_depth(png::BitDepth::Eight);
    encoder.set_compression(png::Compression::Fast);
    encoder
        .write_header()
        .and_then(|mut writer| writer.write_image_data(&rgba))
        .map_err(|error| RenderError::Encode(error.to_string()))?;
    Ok(out)
}

pub fn parse_svg(svg: &str) -> Result<usvg::Tree, RenderError> {
    let options = usvg::Options {
        font_family: font::family().to_owned(),
        fontdb: font::database(),
        ..usvg::Options::default()
    };
    usvg::Tree::from_str(svg, &options).map_err(RenderError::Parse)
}

#[derive(Debug, thiserror::Error)]
pub enum RenderError {
    #[error("the composed document is not valid SVG: {0}")]
    Parse(#[source] usvg::Error),
    #[error("could not allocate a {KEY_SIZE}×{KEY_SIZE} surface")]
    Allocate,
    #[error("could not encode the key image: {0}")]
    Encode(String),
}

#[must_use]
pub fn escape(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    for ch in text.chars() {
        match ch {
            '&' => out.push_str("&amp;"),
            '<' => out.push_str("&lt;"),
            '>' => out.push_str("&gt;"),
            '"' => out.push_str("&quot;"),
            '\'' => out.push_str("&apos;"),
            // Control characters are not representable in XML 1.0, escaped or not.
            c if (c as u32) < 0x20 && c != '\t' && c != '\n' && c != '\r' => out.push(' '),
            c => out.push(c),
        }
    }
    out
}

fn fill(template: &str, holes: &[(&str, &str)]) -> Document {
    let mut out = String::with_capacity(template.len() + 256);
    let mut rest = template;

    while let Some(start) = rest.find("{{") {
        let Some(end) = rest[start..].find("}}").map(|offset| start + offset) else {
            break;
        };
        let name = &rest[start + 2..end];
        out.push_str(&rest[..start]);
        match holes.iter().find(|(hole, _)| *hole == name) {
            Some((_, value)) => out.push_str(value),
            None => debug_assert!(false, "template hole `{name}` was not filled"),
        }
        rest = &rest[end + 2..];
    }
    out.push_str(rest);

    Document(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_output_path_is_a_property_of_the_key_type() {
        assert_eq!(output_path(&ActionKind::Gauge), Some(OutputPath::Png));
        assert_eq!(
            output_path(&ActionKind::EncoderMasterMode),
            Some(OutputPath::Png)
        );
        assert_eq!(output_path(&ActionKind::Trigger), Some(OutputPath::Png));
        assert_eq!(output_path(&ActionKind::Status), Some(OutputPath::Png));
        for bundled in [ActionKind::StateToggle, ActionKind::Annunciator] {
            assert_eq!(output_path(&bundled), None, "{bundled:?}");
        }
    }

    #[test]
    fn escaping_survives_a_ship_name_that_is_also_markup() {
        assert_eq!(escape("A & B"), "A &amp; B");
        assert_eq!(escape("<script>"), "&lt;script&gt;");
        assert_eq!(escape("it's \"fine\""), "it&apos;s &quot;fine&quot;");
        assert_eq!(escape("bell\u{7}here"), "bell here");
        assert_eq!(escape("Aurora MR"), "Aurora MR");
    }

    #[test]
    fn substitution_is_single_pass() {
        let doc = fill("<a>{{one}}</a>", &[("one", "{{two}}"), ("two", "no")]);
        assert_eq!(doc.as_str(), "<a>{{two}}</a>");
    }
}
