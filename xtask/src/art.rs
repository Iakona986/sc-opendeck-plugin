//! The key art, drawn with the integer maths and rounding of Pillow 10.2, which drew it first.

pub mod action;
pub mod annunciator;
pub mod draw;
pub mod image;
pub mod placeholder;
pub mod resample;
pub mod text;

use std::path::{Path, PathBuf};

use anyhow::Result;

/// The @2x key size. Every tile is square.
pub const SIZE: usize = 144;

pub fn font_path(root: &Path) -> PathBuf {
    root.join("crates/sc-streamdeck/assets/fonts/SairaCondensed-SemiBold.ttf")
}

pub fn typeface(root: &Path) -> Result<text::Typeface> {
    text::Typeface::load(&font_path(root))
}

/// Draw the glyphs, fallback icons and action/state tiles into the plugin bundle.
pub fn asset_art() -> Result<()> {
    let root = crate::root();
    let bundle = crate::plugin_dir();
    let glyphs = crate::assets::render_glyphs(&root, &bundle)?;
    println!("rendered {glyphs} glyphs to {}", crate::assets::GLYPH_DIR);
    let plan = crate::assets::plan(&root, &bundle)?;
    action::run(&root, &plan)
}

/// Python's `round` on a float: halves go to the even neighbour.
#[must_use]
pub fn round_half_even(value: f64) -> i64 {
    value.round_ties_even() as i64
}

/// Breaks `text` on whitespace only; a single long word comes back as one over-wide line.
pub fn wrap(
    text: &str,
    max_width: f64,
    length: impl Fn(&str) -> Result<f64>,
) -> Result<Vec<String>> {
    let mut lines = Vec::new();
    let mut current = String::new();
    for word in text.split_whitespace() {
        let candidate = if current.is_empty() {
            word.to_string()
        } else {
            format!("{current} {word}")
        };
        if !current.is_empty() && length(&candidate)? > max_width {
            lines.push(std::mem::replace(&mut current, word.to_string()));
        } else {
            current = candidate;
        }
    }
    if !current.is_empty() {
        lines.push(current);
    }
    Ok(lines)
}
