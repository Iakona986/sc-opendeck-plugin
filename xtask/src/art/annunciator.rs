//! The annunciator frames: every system in every state and phase, stale frames included.

use std::path::Path;

use anyhow::Result;

use super::draw::{self, rounded_rectangle};
use super::image::{Gray, Rgba};
use super::text::{Anchor, Font, Typeface};
use super::{round_half_even, SIZE};
use crate::ann;
use crate::catalog::Catalog;

const CORNER: i32 = 28;
const FRAME: i32 = 8;
const PAD: i32 = 12;
const EDGE: i32 = SIZE as i32 - 1;

const GLASS: [u8; 3] = [5, 8, 16];
const TEXT_MUTED: [u8; 3] = [77, 88, 104];
const NOMINAL: [u8; 3] = [0, 238, 188];
const CAUTION: [u8; 3] = [240, 180, 48];
const WARNING: [u8; 3] = [239, 68, 66];
const NOMINAL_GLOW: [u8; 3] = [0, 212, 170];
const CAUTION_GLOW: [u8; 3] = [224, 165, 38];
const WARNING_GLOW: [u8; 3] = [218, 54, 51];
const WARNING_HOT: [u8; 3] = [255, 72, 68];
const BORDER_IDLE: [u8; 3] = [140, 155, 170];
const BORDER_DARK: [u8; 3] = [139, 148, 158];

/// The viewer's border alphas read too faint on a key across a room.
const BORDER_BOOST: f64 = 2.4;

const STALE_GREY: f32 = 0.88;
const STALE_DIM: f64 = 0.55;
const BADGE_HEIGHT: i32 = 30;
const BADGE_FILL: [u8; 3] = [18, 24, 34];
const BADGE_RULE: [u8; 3] = [58, 68, 82];
const BADGE_TEXT: [u8; 3] = [125, 136, 148];
const BADGE_CAPTION: &str = "STALE";

const LABEL_SIZES: [u32; 8] = [46, 42, 38, 34, 30, 26, 22, 18];

/// One lamp's look: fill, fill alpha, border, border alpha, text.
#[derive(Clone, Copy)]
pub struct Look {
    fill: [u8; 3],
    fill_alpha: f64,
    border: [u8; 3],
    border_alpha: f64,
    text: [u8; 3],
}

const fn look(
    fill: [u8; 3],
    fill_alpha: f64,
    border: [u8; 3],
    border_alpha: f64,
    text: [u8; 3],
) -> Look {
    Look {
        fill,
        fill_alpha,
        border,
        border_alpha,
        text,
    }
}

/// Fill alphas are authored per state, quiet when nominal and loud when failing; a flash's dark half is `off`.
const LOOKS: [(&str, &str, Look); 8] = [
    (
        "off",
        "steady",
        look(GLASS, 0.00, BORDER_IDLE, 0.13, TEXT_MUTED),
    ),
    (
        "nominal",
        "steady",
        look(NOMINAL_GLOW, 0.13, NOMINAL_GLOW, 0.30, NOMINAL),
    ),
    (
        "caution",
        "steady",
        look(CAUTION_GLOW, 0.42, CAUTION_GLOW, 0.30, CAUTION),
    ),
    (
        "warning",
        "steady",
        look(WARNING_GLOW, 0.46, WARNING_GLOW, 0.35, WARNING),
    ),
    (
        "flash-minor",
        "on",
        look(CAUTION_GLOW, 0.52, CAUTION_GLOW, 0.40, CAUTION),
    ),
    (
        "flash-minor",
        "off",
        look(GLASS, 0.00, BORDER_DARK, 0.12, TEXT_MUTED),
    ),
    (
        "flash-major",
        "on",
        look(WARNING_GLOW, 0.62, WARNING_GLOW, 0.50, WARNING_HOT),
    ),
    (
        "flash-major",
        "off",
        look(GLASS, 0.00, BORDER_DARK, 0.12, TEXT_MUTED),
    ),
];

/// The phase a stale frame copies: a flash's lit half, which still names the state.
const STALE_SOURCE: [(&str, &str); 6] = [
    ("off", "steady"),
    ("nominal", "steady"),
    ("caution", "steady"),
    ("warning", "steady"),
    ("flash-minor", "on"),
    ("flash-major", "on"),
];

fn blend(base: [u8; 3], colour: [u8; 3], alpha: f64) -> [u8; 3] {
    std::array::from_fn(|i| {
        round_half_even(
            f64::from(base[i]) + f64::from(i32::from(colour[i]) - i32::from(base[i])) * alpha,
        ) as u8
    })
}

fn opaque([r, g, b]: [u8; 3]) -> [u8; 4] {
    [r, g, b, 255]
}

fn inset_box(inset: i32) -> [i32; 4] {
    [inset, inset, EDGE - inset, EDGE - inset]
}

fn rounded(
    image: &mut Rgba,
    inset: i32,
    fill: Option<[u8; 3]>,
    outline: Option<[u8; 3]>,
    width: i32,
) {
    rounded_rectangle(
        image,
        inset_box(inset),
        (CORNER - inset).max(2),
        fill.map(opaque),
        outline.map(opaque),
        width,
    );
}

fn fitted_font(typeface: &Typeface, text: &str, max_width: f64) -> Result<Font> {
    for size in LABEL_SIZES {
        let font = typeface.at(size)?;
        if font.length(text)? <= max_width {
            return Ok(font);
        }
    }
    typeface.at(18)
}

fn draw_lamp(typeface: &Typeface, label: &str, look: &Look) -> Result<Rgba> {
    let body = blend(GLASS, look.fill, look.fill_alpha);
    let mut image = Rgba::new(SIZE, SIZE, opaque(GLASS));
    rounded(&mut image, FRAME, Some(body), None, 1);

    for step in 0..8 {
        let strength = (1.0 - f64::from(step) / 8.0).powi(2);
        let glow = blend(body, look.fill, look.fill_alpha * strength * 0.55);
        rounded(&mut image, FRAME + 1 + step, None, Some(glow), 1);
    }

    let edge = blend(
        GLASS,
        look.border,
        (look.border_alpha * BORDER_BOOST).min(1.0),
    );
    rounded(&mut image, FRAME, None, Some(edge), 4);

    let font = fitted_font(typeface, label, f64::from(SIZE as i32 - 2 * (FRAME + PAD)))?;
    let (left, top, right, bottom) = font.bbox(label)?;
    let size = SIZE as f64;
    image.draw_text(
        (
            (size - (right - left) as f64) / 2.0 - left as f64,
            (size - (bottom - top) as f64) / 2.0 - top as f64,
        ),
        label,
        &font,
        Anchor::Ascender,
        opaque(look.text),
    )?;
    Ok(image)
}

fn draw_stale(typeface: &Typeface, label: &str, look: &Look) -> Result<Rgba> {
    let lamp = draw_lamp(typeface, label, look)?.opaque();
    let grey = lamp.luma().to_rgb();
    let mut image = lamp
        .blend(&grey, STALE_GREY)
        .map_colour(|channel| round_half_even(f64::from(channel) * STALE_DIM) as u8)
        .opaque();

    let top = EDGE + 1 - FRAME - BADGE_HEIGHT;
    let mut mask = Gray::new(SIZE, SIZE, 0);
    rounded_rectangle(
        &mut mask,
        inset_box(FRAME),
        CORNER - FRAME,
        Some(255),
        None,
        1,
    );
    draw::rectangle(&mut mask, [0, 0, EDGE, top - 1], 0);
    image.fill_through(opaque(BADGE_FILL), &mask, 0, 0);
    draw::wide_line(
        &mut image,
        [FRAME, top, EDGE - FRAME, top],
        opaque(BADGE_RULE),
        2,
    );

    let font = typeface.at(17)?;
    let (left, _, right, _) = font.bbox(BADGE_CAPTION)?;
    image.draw_text(
        (
            (SIZE as f64 - (right - left) as f64) / 2.0 - left as f64,
            f64::from(top + 6),
        ),
        BADGE_CAPTION,
        &font,
        Anchor::Ascender,
        opaque(BADGE_TEXT),
    )?;
    Ok(image)
}

/// `cargo xtask ann-art`.
pub fn run(root: &Path, bundle: &Path) -> Result<()> {
    let catalog = Catalog::load(root)?;
    let typeface = super::typeface(root)?;
    let mut written = 0;
    for system in ann::systems(&catalog)? {
        let label = ann::label(&catalog, system).expect("a system is named after its own field");
        for (state, phase, look) in &LOOKS {
            draw_lamp(&typeface, label, look)?
                .save(&bundle.join(ann::frame_path(system, state, phase)))?;
            written += 1;
        }
        for (state, source) in STALE_SOURCE {
            let (_, _, look) = LOOKS
                .iter()
                .find(|(s, p, _)| *s == state && *p == source)
                .expect("every stale source is a look");
            draw_stale(&typeface, label, look)?.save(&bundle.join(ann::frame_path(
                system,
                state,
                ann::STALE_PHASE,
            )))?;
            written += 1;
        }
    }
    let dir = bundle.join(ann::DIR);
    println!(
        "wrote {written} annunciator frames to {}",
        dir.strip_prefix(root).unwrap_or(&dir).display()
    );
    Ok(())
}
