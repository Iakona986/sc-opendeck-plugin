//! Draws a folder key's image: the Profile Navigation tab's look with a folder tag.

use std::path::Path;
use std::sync::Arc;

use anyhow::{Context as _, Result};
use resvg::usvg::{self, fontdb};

use crate::assets;

const SIZE: u32 = 144;
// The default theme's Face and Value roles, as a navigation tab draws them.
const FACE: &str = "#0a1220";
const VALUE: (u8, u8, u8) = (0xea, 0xf4, 0xff);
const FONT: &str = "crates/sc-streamdeck/assets/fonts/SairaCondensed-SemiBold.ttf";
const LABEL_WIDTH: f32 = 122.0;
const LABEL_MAX: f32 = 30.0;
const LABEL_MIN: f32 = 13.0;
const GLYPH_SIZE: f32 = 46.0;

/// The PNG for a folder key showing `icon` (under `tools/sc-icons/`, if present locally) above `label`.
pub fn render(root: &Path, icon: &str, label: &str) -> Result<Vec<u8>> {
    let source = root.join(assets::GLYPH_SOURCES).join(icon);
    let mut tile = tiny_skia::Pixmap::new(SIZE, SIZE).context("allocating a folder tile")?;
    let options = options(root)?;
    paint(&mut tile, &face_layer(), &options)?;
    if source.is_file() {
        let glyph = assets::render_svg(&source)?;
        let tinted = tint(&glyph)?;
        #[allow(clippy::cast_precision_loss)] // a glyph side in pixels
        let scale = GLYPH_SIZE / glyph.width().max(1) as f32;
        tile.draw_pixmap(
            0,
            0,
            tinted.as_ref(),
            &tiny_skia::PixmapPaint {
                quality: tiny_skia::FilterQuality::Bilinear,
                ..tiny_skia::PixmapPaint::default()
            },
            tiny_skia::Transform::from_row(scale, 0.0, 0.0, scale, 49.0, 28.0),
            None,
        );
    }
    let size = label_size(label, &options)?;
    paint(&mut tile, &tag_layer(label, size), &options)?;
    tile.encode_png().context("encoding a folder tile")
}

fn value() -> String {
    let (r, g, b) = VALUE;
    format!("#{r:02x}{g:02x}{b:02x}")
}

fn document(body: &str) -> String {
    format!(
        r#"<svg xmlns="http://www.w3.org/2000/svg" width="{SIZE}" height="{SIZE}" viewBox="0 0 {SIZE} {SIZE}">{body}</svg>"#
    )
}

fn face_layer() -> String {
    document(&format!(
        r#"<rect x="4" y="4" width="136" height="136" rx="16" fill="{FACE}"/>"#
    ))
}

fn tag_layer(label: &str, size: f32) -> String {
    let ink = value();
    let squares: String = (0..6)
        .map(|k| {
            format!(
                r#"<rect x="{}" y="124" width="5" height="5" rx="1" fill="{ink}" opacity="0.7"/>"#,
                47 + k * 9
            )
        })
        .collect();
    document(&format!(
        r#"<path d="M76 12 h5 l2 2 h7 v8 h-14z" fill="none" stroke="{ink}" stroke-width="1.5" stroke-linejoin="round"/><text x="128" y="21" text-anchor="end" font-family="sans-serif" font-size="13" fill="{ink}">FOLDER</text><text x="72" y="108" text-anchor="middle" font-family="sans-serif" font-size="{size}" fill="{ink}">{label}</text>{squares}"#
    ))
}

fn paint(tile: &mut tiny_skia::Pixmap, svg: &str, options: &usvg::Options<'_>) -> Result<()> {
    let tree = usvg::Tree::from_str(svg, options).context("drawing a folder tile")?;
    resvg::render(&tree, tiny_skia::Transform::identity(), &mut tile.as_mut());
    Ok(())
}

fn tint(glyph: &tiny_skia::Pixmap) -> Result<tiny_skia::Pixmap> {
    let mut out =
        tiny_skia::Pixmap::new(glyph.width(), glyph.height()).context("allocating a glyph")?;
    let (r, g, b) = VALUE;
    for (pixel, from) in out.pixels_mut().iter_mut().zip(glyph.pixels()) {
        let alpha = from.alpha();
        let scale = |c: u8| (u16::from(c) * u16::from(alpha) / 255) as u8;
        *pixel = tiny_skia::PremultipliedColorU8::from_rgba(scale(r), scale(g), scale(b), alpha)
            .expect("a colour premultiplied by its own alpha is valid");
    }
    Ok(out)
}

fn options(root: &Path) -> Result<usvg::Options<'static>> {
    let path = root.join(FONT);
    let data = std::fs::read(&path).with_context(|| format!("reading {}", path.display()))?;
    let mut db = fontdb::Database::new();
    db.load_font_data(data);
    let family = db
        .faces()
        .next()
        .and_then(|face| face.families.first())
        .map(|(name, _)| name.clone())
        .context("the label font has no family")?;
    db.set_sans_serif_family(family);
    Ok(usvg::Options {
        fontdb: Arc::new(db),
        ..usvg::Options::default()
    })
}

fn label_size(label: &str, options: &usvg::Options<'_>) -> Result<f32> {
    let mut size = LABEL_MAX;
    loop {
        let text = document(&format!(
            r#"<text x="0" y="40" font-family="sans-serif" font-size="{size}">{label}</text>"#
        ));
        let tree = usvg::Tree::from_str(&text, options).context("measuring a label")?;
        let wide = tree
            .root()
            .children()
            .last()
            .map_or(0.0, |text| text.abs_bounding_box().width());
        if wide <= LABEL_WIDTH || size <= LABEL_MIN {
            return Ok(size);
        }
        size -= 1.0;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const GLYPH: &str = "2-player/emote_wave__icon_common_hand.svg";

    fn tile(label: &str) -> tiny_skia::Pixmap {
        let png = render(&crate::root(), GLYPH, label).expect("renders");
        tiny_skia::Pixmap::decode_png(&png).expect("a PNG")
    }

    #[test]
    fn a_folder_tile_is_a_navigation_face_on_transparent() {
        let tile = tile("HOSTILE");
        assert_eq!((tile.width(), tile.height()), (SIZE, SIZE));
        assert_eq!(tile.pixel(1, 1).expect("on the tile").alpha(), 0);
        let face = tile.pixel(20, 60).expect("on the tile");
        assert_eq!(face.alpha(), 255);
        assert_eq!((face.red(), face.green(), face.blue()), (0x0a, 0x12, 0x20));
    }

    #[test]
    fn a_folder_tile_draws_glyph_label_tag_and_squares() {
        let tile = tile("HOSTILE");
        let ink = |x: u32, y: u32| tile.pixel(x, y).expect("on the tile").red() > 0x80;
        if crate::root()
            .join(assets::GLYPH_SOURCES)
            .join(GLYPH)
            .is_file()
        {
            assert!((49..95).any(|x| ink(x, 50)), "the glyph");
        }
        assert!((30..114).any(|x| ink(x, 100)), "the label");
        assert!((95..128).any(|x| ink(x, 17)), "the FOLDER text");
        assert!((76..90).any(|x| ink(x, 12)), "the folder outline");
        for k in 0..6 {
            assert!(ink(49 + k * 9, 126), "square {k}");
        }
        assert!(!ink(44, 126), "nothing left of the first square");
        assert!(!ink(103, 126), "nothing right of the sixth square");
    }

    #[test]
    fn the_tag_layer_names_the_folder_and_draws_six_squares() {
        let layer = tag_layer("MOOD", 30.0);
        assert!(layer.contains(">FOLDER</text>"));
        assert_eq!(layer.matches(r#"width="5" height="5""#).count(), 6);
    }
}
