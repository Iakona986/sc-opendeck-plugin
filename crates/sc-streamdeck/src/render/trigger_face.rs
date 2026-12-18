//! A trigger key's face: how its action is drawn, and what a press looks like.

use sd_protocol::ImageSource;
use serde_json::Value as Json;
use tiny_skia::{Pixmap, PixmapPaint, Transform};

use super::fit;
use super::gauge::{keys as gauge_keys, TextSize};
use super::label;
use super::stale::Veil;
use super::svg::{Anchor, Svg, SIZE};
use super::toggle::{keys as toggle_keys, Border};
use super::{art, Document, Layer, RenderError, KEY_SIZE};
use crate::style::{self, Face, Rgb, Shade, Theme};

pub mod keys {
    pub const ICON_STYLE: &str = "icon_style";
    pub const ICON_IMAGE: &str = "icon_image";
    pub const ICON_COLOR: &str = "icon_color";
    pub const ICON_ROLE: &str = "icon_role";
    pub const PRESS_EFFECT: &str = "press_effect";
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum IconStyle {
    App,
    Art,
    Glyph,
    GlyphLabel,
    Label,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum PressEffect {
    Check,
    Flash,
    Ripple,
    Glow,
    Quiet,
}

impl PressEffect {
    #[must_use]
    pub fn from_settings(settings: &Json) -> Self {
        Self::parse(settings).unwrap_or(PressEffect::Flash)
    }

    /// A dial push draws nothing of its own, so it keeps the app's check unless told otherwise.
    #[must_use]
    pub fn for_dial(settings: &Json) -> Self {
        Self::parse(settings).unwrap_or(PressEffect::Check)
    }

    fn parse(settings: &Json) -> Option<Self> {
        match style::text(settings, keys::PRESS_EFFECT)? {
            "check" => Some(PressEffect::Check),
            "flash" => Some(PressEffect::Flash),
            "ripple" => Some(PressEffect::Ripple),
            "glow" => Some(PressEffect::Glow),
            "none" => Some(PressEffect::Quiet),
            _ => None,
        }
    }

    #[must_use]
    pub fn uses_app_check(self) -> bool {
        self == PressEffect::Check
    }

    #[must_use]
    pub fn draws(self) -> bool {
        !matches!(self, PressEffect::Check | PressEffect::Quiet)
    }

    /// One frame of the effect, `0..PRESS_FRAMES`, in `colour`, over whatever the key shows.
    pub fn draw(self, svg: &mut Svg, colour: Rgb, frame: u8) {
        let t = f32::from(frame.min(PRESS_FRAMES)) / f32::from(PRESS_FRAMES);
        let fade = 1.0 - t;
        match self {
            PressEffect::Flash => svg.bezel_panel(&colour.to_string(), 0.6 * fade),
            PressEffect::Ripple => {
                let radius = 14.0 + 66.0 * t;
                svg.raw(&format!(
                    r#"<circle cx="72" cy="72" r="{radius:.1}" fill="none" stroke="{colour}" stroke-width="{:.1}" stroke-opacity="{:.2}"/>"#,
                    10.0 * fade + 2.0,
                    fade
                ));
            }
            PressEffect::Glow => {
                svg.define(
                    r#"<filter id="press" x="-20%" y="-20%" width="140%" height="140%"><feGaussianBlur stdDeviation="6"/></filter>"#,
                );
                svg.ring(12.0, colour, fade, None, Some("press"));
                svg.ring(4.0, colour, fade, None, None);
            }
            PressEffect::Check | PressEffect::Quiet => {}
        }
    }
}

pub const PRESS_FRAMES: u8 = 8;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct TriggerStyle {
    pub icon: IconStyle,
    pub color: Rgb,
    pub border: Border,
    pub effect: PressEffect,
    pub label_size: TextSize,
}

impl TriggerStyle {
    #[must_use]
    pub fn from_settings(settings: &Json, theme: &Theme, default: Shade) -> Self {
        let icon = match style::text(settings, keys::ICON_STYLE) {
            Some("app") => IconStyle::App,
            Some("glyph") => IconStyle::Glyph,
            Some("glyph_label") => IconStyle::GlyphLabel,
            Some("label") => IconStyle::Label,
            _ => IconStyle::Art,
        };
        let drawn = matches!(
            icon,
            IconStyle::Glyph | IconStyle::GlyphLabel | IconStyle::Label
        );
        Self {
            icon,
            color: theme.color(settings, keys::ICON_COLOR, default),
            border: style::text(settings, toggle_keys::BORDER)
                .and_then(Border::parse)
                .unwrap_or(if drawn { Border::Thin } else { Border::Off }),
            effect: PressEffect::from_settings(settings),
            label_size: style::text(settings, gauge_keys::LABEL_SIZE)
                .and_then(TextSize::parse)
                .unwrap_or(TextSize::Auto),
        }
    }

    #[must_use]
    pub fn uses_app_check(&self) -> bool {
        self.effect.uses_app_check()
    }

    #[must_use]
    pub fn is_drawn(&self) -> bool {
        matches!(
            self.icon,
            IconStyle::Glyph | IconStyle::GlyphLabel | IconStyle::Label
        ) || self.border != Border::Off
    }
}

pub struct TriggerFace<'a> {
    pub label: &'a str,
    pub style: TriggerStyle,
    pub face: &'a Face,
    pub press: Option<u8>,
    pub veil: Option<Veil>,
}

impl TriggerFace<'_> {
    pub fn compose(&self, icon: Option<&Pixmap>) -> Result<ImageSource, RenderError> {
        let s = &self.style;
        let face = self.face;
        let background = face.background.as_deref().and_then(art::load_background);
        let mut layers: Vec<Layer<'_>> = Vec::with_capacity(2);
        if let Some(background) = background.as_deref() {
            layers.push(Layer::opaque(background));
        }

        let (document, placement) = self.document(icon.is_some());
        let (base, glyph);
        match (placement, icon) {
            (Some((x, y, size)), Some(icon)) => {
                if !face.see_through {
                    base = solid(face.color)?;
                    layers.push(Layer {
                        art: &base,
                        opacity: face.alpha(),
                        screen: false,
                        knockout: false,
                        tint: false,
                    });
                }
                glyph = place_glyph(icon, s.color, x, y, size)?;
                layers.push(Layer {
                    tint: face.tinted && face.is_transparent(),
                    ..Layer::opaque(&glyph)
                });
            }
            (None, Some(icon)) if s.icon != IconStyle::Label => {
                layers.push(Layer::art(icon, face, background.is_some()));
            }
            _ => {}
        }
        document.png_image_veiled(&layers, self.veil)
    }

    fn document(&self, with_icon: bool) -> (Document, Option<(f32, f32, f32)>) {
        let s = &self.style;
        let face = self.face;
        let spot = (s.icon == IconStyle::GlyphLabel && !self.label.is_empty())
            .then(|| label::Spot::fit(self.label, s.label_size));
        let caption = match s.icon {
            IconStyle::GlyphLabel => None,
            IconStyle::Label => Some(centred(self.label, s.label_size)),
            _ if !with_icon => Some(centred(self.label, s.label_size)),
            _ => None,
        };
        let placement = match s.icon {
            IconStyle::Glyph => Some((18.0, 18.0, 108.0)),
            IconStyle::GlyphLabel => {
                let top = spot
                    .as_ref()
                    .map_or(GLYPH_TOP, |spot| spot.baseline + GLYPH_GAP);
                let size = (SIZE - GLYPH_BOTTOM - top).min(GLYPH);
                let top = top + (SIZE - GLYPH_BOTTOM - top - size) / 2.0;
                Some(((SIZE - size) / 2.0, top, size))
            }
            _ => None,
        };

        let mut svg = Svg::new();
        if !(with_icon && s.icon != IconStyle::Label) {
            svg.face(face, face.color);
        }

        let width = match s.border {
            Border::Off => None,
            Border::Thin | Border::Glow => Some(4.0),
            Border::Thick => Some(8.0),
        };
        if s.border == Border::Glow {
            svg.define(
                r#"<filter id="glow" x="-20%" y="-20%" width="140%" height="140%"><feGaussianBlur stdDeviation="5"/></filter>"#,
            );
            svg.ring(10.0, s.color, 1.0, None, Some("glow"));
        }
        if let Some(width) = width {
            svg.ring(width, s.color, 1.0, None, None);
        }

        if let Some(spot) = &spot {
            spot.draw(&mut svg, s.color, Some(face.color));
        }
        if let Some((text, baseline)) = caption {
            let halo = (s.icon != IconStyle::Label).then_some(face.color);
            svg.text(
                SIZE / 2.0,
                baseline,
                text.size,
                s.color,
                Anchor::Middle,
                &text.text,
                halo,
            );
        }

        if let Some(frame) = self.press {
            self.style.effect.draw(&mut svg, self.style.color, frame);
        }
        if face.tinted {
            svg.dead_tint_for(face);
        }
        (svg.finish(), placement)
    }
}

const CAP: f32 = 0.74;
const GLYPH: f32 = 84.0;
const GLYPH_TOP: f32 = 16.0;
const GLYPH_GAP: f32 = 7.0;
const GLYPH_BOTTOM: f32 = 16.0;

fn centred(text: &str, size: TextSize) -> (fit::Fitted, f32) {
    let fitted = fit::fit(text, label::slot(size, label::standard(104.0), 104.0));
    let baseline = SIZE / 2.0 + fitted.size * CAP / 2.0;
    (fitted, baseline)
}

/// The icon recoloured to `colour`, scaled to `size` and placed at (`x`, `y`) on a key.
pub fn place_glyph(
    icon: &Pixmap,
    colour: Rgb,
    x: f32,
    y: f32,
    size: f32,
) -> Result<Pixmap, RenderError> {
    let mut mask = Pixmap::new(icon.width(), icon.height()).ok_or(RenderError::Allocate)?;
    let (r, g, b) = (colour.0, colour.1, colour.2);
    for (out, pixel) in mask.pixels_mut().iter_mut().zip(icon.pixels()) {
        let lit = pixel.demultiply();
        let bright = f32::from(lit.red().max(lit.green()).max(lit.blue())) / 255.0;
        let coverage = ((bright - 0.12) / 0.55).clamp(0.0, 1.0) * f32::from(lit.alpha()) / 255.0;
        #[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)]
        let channel = |c: u8| (f32::from(c) * coverage).round() as u8;
        #[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)]
        let alpha = (coverage * 255.0).round() as u8;
        *out =
            tiny_skia::PremultipliedColorU8::from_rgba(channel(r), channel(g), channel(b), alpha)
                .unwrap_or(tiny_skia::PremultipliedColorU8::TRANSPARENT);
    }

    let mut placed = Pixmap::new(KEY_SIZE, KEY_SIZE).ok_or(RenderError::Allocate)?;
    let scale = size / icon.width().max(1) as f32;
    placed.draw_pixmap(
        0,
        0,
        mask.as_ref(),
        &PixmapPaint {
            quality: tiny_skia::FilterQuality::Bilinear,
            ..PixmapPaint::default()
        },
        Transform::from_row(scale, 0.0, 0.0, scale, x, y),
        None,
    );
    Ok(placed)
}

/// The image in its own colours, scaled to fit a `size` square at (`x`, `y`) on a key.
pub fn place_art(art: &Pixmap, x: f32, y: f32, size: f32) -> Result<Pixmap, RenderError> {
    let mut placed = Pixmap::new(KEY_SIZE, KEY_SIZE).ok_or(RenderError::Allocate)?;
    #[allow(clippy::cast_precision_loss)] // image sides in pixels
    let (width, height) = (art.width().max(1) as f32, art.height().max(1) as f32);
    let scale = size / width.max(height);
    placed.draw_pixmap(
        0,
        0,
        art.as_ref(),
        &PixmapPaint {
            quality: tiny_skia::FilterQuality::Bilinear,
            ..PixmapPaint::default()
        },
        Transform::from_row(
            scale,
            0.0,
            0.0,
            scale,
            x + (size - width * scale) / 2.0,
            y + (size - height * scale) / 2.0,
        ),
        None,
    );
    Ok(placed)
}

fn solid(colour: Rgb) -> Result<Pixmap, RenderError> {
    let mut pixmap = Pixmap::new(KEY_SIZE, KEY_SIZE).ok_or(RenderError::Allocate)?;
    pixmap.fill(tiny_skia::Color::from_rgba8(
        colour.0, colour.1, colour.2, 255,
    ));
    Ok(pixmap)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::style::Role;
    use serde_json::json;

    fn style_of(settings: &Json) -> TriggerStyle {
        TriggerStyle::from_settings(settings, &Theme::default(), Shade::Role(Role::Accent))
    }

    fn icon() -> Pixmap {
        let mut pixmap = Pixmap::new(144, 144).expect("a surface");
        pixmap.fill(tiny_skia::Color::from_rgba8(4, 6, 8, 255));
        let mut paint = tiny_skia::Paint::default();
        paint.set_color_rgba8(230, 240, 250, 255);
        for rect in [
            tiny_skia::Rect::from_xywh(62.0, 20.0, 20.0, 104.0),
            tiny_skia::Rect::from_xywh(20.0, 62.0, 104.0, 20.0),
        ] {
            pixmap.fill_rect(rect.expect("valid"), &paint, Transform::identity(), None);
        }
        pixmap
    }

    #[test]
    fn defaults_are_the_icon_as_drawn_with_a_flash() {
        let style = style_of(&json!({}));
        assert_eq!(style.icon, IconStyle::Art);
        assert_eq!(style.effect, PressEffect::Flash);
        assert!(!style.uses_app_check());
        assert!(!style.is_drawn());
        assert_eq!(
            PressEffect::for_dial(&json!({})),
            PressEffect::Check,
            "a dial push keeps the app's check"
        );
        let check = style_of(&json!({ "press_effect": "check" }));
        assert!(check.uses_app_check());

        let glyph = style_of(&json!({ "icon_style": "glyph" }));
        assert!(glyph.is_drawn());
        assert_eq!(glyph.border, Border::Thin);
        assert!(!style_of(&json!({ "press_effect": "ripple" })).uses_app_check());
    }

    #[test]
    fn the_glyph_keeps_the_symbol_and_drops_the_square() {
        let placed = place_glyph(&icon(), Rgb(0, 128, 255), 0.0, 0.0, 144.0).expect("places");
        let corner = placed.pixel(2, 2).expect("in bounds");
        assert_eq!(corner.alpha(), 0, "the dark square is gone");
        let centre = placed.pixel(72, 72).expect("in bounds").demultiply();
        assert!(
            centre.alpha() > 200 && centre.blue() > 200 && centre.red() < 20,
            "{centre:?}"
        );
    }

    #[test]
    fn a_glyph_key_actually_shows_its_glyph() {
        use base64::Engine as _;
        let trigger = TriggerFace {
            label: "LIGHTS",
            style: style_of(&json!({ "icon_style": "glyph" })),
            face: &Face::plain(),
            press: None,
            veil: None,
        };
        let ImageSource::Base64(uri) = trigger.compose(Some(&icon())).expect("composes") else {
            panic!("a data URI");
        };
        let png = base64::engine::general_purpose::STANDARD
            .decode(uri.trim_start_matches("data:image/png;base64,"))
            .expect("base64");
        let pixmap = Pixmap::decode_png(&png).expect("a png");
        let centre = pixmap.pixel(72, 72).expect("in bounds").demultiply();
        let accent = Theme::default().get(Role::Accent);
        assert!(
            centre.blue().abs_diff(accent.2) < 30 && centre.red().abs_diff(accent.0) < 30,
            "the glyph's colour at the centre, got {centre:?}"
        );
    }

    #[test]
    fn every_style_and_effect_composes() {
        let icon = icon();
        let plain = Face::plain();
        let dead = Face::from_settings(&json!({}), true, crate::style::FaceKind::Art);
        for style in ["art", "glyph", "glyph_label", "label", "app"] {
            for effect in ["check", "flash", "ripple", "glow", "none"] {
                for border in ["none", "thin", "thick", "glow"] {
                    for face in [&plain, &dead] {
                        for press in [None, Some(0), Some(4), Some(PRESS_FRAMES - 1)] {
                            let trigger = TriggerFace {
                                label: "LIGHTS",
                                style: style_of(&json!({
                                    "icon_style": style,
                                    "press_effect": effect,
                                    "border": border,
                                })),
                                face,
                                press,
                                veil: (press == Some(4)).then_some(Veil::Stale),
                            };
                            assert!(trigger.compose(Some(&icon)).is_ok());
                            assert!(trigger.compose(None).is_ok());
                        }
                    }
                }
            }
        }
    }

    const SIZES: [TextSize; 4] = [
        TextSize::Small,
        TextSize::Medium,
        TextSize::Large,
        TextSize::Huge,
    ];

    fn drawn(
        icon_style: &str,
        size: TextSize,
        with_icon: bool,
    ) -> (f32, f32, Option<(f32, f32, f32)>) {
        let mut style = style_of(&json!({ "icon_style": icon_style }));
        style.label_size = size;
        let trigger = TriggerFace {
            label: "GO",
            style,
            face: &Face::plain(),
            press: None,
            veil: None,
        };
        let (document, placement) = trigger.document(with_icon);
        let texts = label::texts(document.as_str());
        assert_eq!(texts.len(), 1, "{icon_style}");
        (texts[0].1, texts[0].2, placement)
    }

    #[test]
    fn the_label_look_and_the_fallback_obey_the_label_scale() {
        for (icon_style, with_icon) in [("label", true), ("label", false), ("art", false)] {
            let sizes = SIZES.map(|size| drawn(icon_style, size, with_icon).1);
            assert_eq!(sizes, [16.0, 20.0, 26.0, 32.0], "{icon_style}");
            assert_eq!(
                drawn(icon_style, TextSize::Auto, with_icon).1,
                label::STANDARD.0
            );
            for size in SIZES {
                let (baseline, size, _) = drawn(icon_style, size, with_icon);
                let (top, bottom) = label::cap_box(baseline, size);
                assert!(
                    (top + bottom - SIZE).abs() < 0.2,
                    "centred: {top}..{bottom}"
                );
            }
        }
    }

    fn glyph_label(size: TextSize) -> (String, Option<(f32, f32, f32)>) {
        let mut style = style_of(&json!({ "icon_style": "glyph_label" }));
        style.label_size = size;
        let trigger = TriggerFace {
            label: "GO",
            style,
            face: &Face::plain(),
            press: None,
            veil: None,
        };
        let (document, placement) = trigger.document(true);
        (document.as_str().to_owned(), placement)
    }

    #[test]
    fn the_glyph_label_sits_at_the_standard_spot_in_every_size() {
        for (size, nominal) in [TextSize::Auto].into_iter().chain(SIZES).zip([
            label::STANDARD.0,
            16.0,
            20.0,
            26.0,
            32.0,
        ]) {
            let (document, _) = glyph_label(size);
            label::assert_spot(&document, "GO", nominal);
        }
    }

    #[test]
    fn the_glyph_sits_centred_below_the_label() {
        for size in [TextSize::Auto, TextSize::Small, TextSize::Huge] {
            let (document, placement) = glyph_label(size);
            let (baseline, _) = label::at_spot(&document, "GO");
            let (x, y, side) = placement.expect("a glyph");
            assert!(
                y > baseline && y + side <= SIZE - 8.0,
                "{size:?}: glyph {y}..{}",
                y + side
            );
            assert!(
                (x + side / 2.0 - SIZE / 2.0).abs() < 0.01,
                "the glyph stays centred"
            );
        }
    }
}
