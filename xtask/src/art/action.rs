//! The fallback action icons and the per-state variants of the toggle art.

use std::collections::BTreeMap;
use std::path::Path;

use anyhow::{bail, Context as _, Result};

use super::draw::{self, rounded_rectangle};
use super::image::Rgba;
use super::text::{Anchor, Font, Typeface};
use super::{round_half_even, wrap, SIZE};
use crate::assets::{DerivedJob, FallbackJob, Plan};

const TEXT: [u8; 3] = [236, 240, 246];
const DANGER: [u8; 3] = [255, 65, 54];
const EDGE: i32 = SIZE as i32 - 1;

const TEXT_PAD: usize = 4;
const GLYPH_BOX: usize = 72;
const GLYPH_TOP: usize = 14;
const GLYPH_LABEL_BASELINE: f64 = 127.0;
const GLYPH_LABEL_SIZES: std::ops::RangeInclusive<u32> = 16..=26;
/// The plugin draws its border over the tile's edge, so the label keeps clear of it.
const GLYPH_LABEL_PAD: usize = 12;

/// 16 px here is 8 px on a 72 px key; labels are budgeted at 8 characters to stay above it.
const MIN_FONT: u32 = 16;
/// A provisional label spells out a whole action name, so it may shrink further.
const MIN_PROVISIONAL_FONT: u32 = 11;

const DEAD: [u8; 3] = [58, 68, 82];
const SLATE: [u8; 3] = [140, 155, 170];
const NOMINAL: [u8; 3] = [0, 238, 188];
const AMBER_LIGHT: [u8; 3] = [250, 200, 72];
const AMBER_DEEP: [u8; 3] = [232, 140, 40];

const EDGE_WIDTH: i32 = 3;
const STRIP_HEIGHT: i32 = 10;
const BAND_HEIGHT: i32 = 34;
const BAND_FILL: [u8; 3] = [18, 24, 34];
const BAND_RULE: [u8; 3] = [58, 68, 82];
const BAND_TEXT: [u8; 3] = [125, 136, 148];
const UNKNOWN_CAPTION: &str = "NO DATA";
const CHEVRON: i32 = 40;
const CHEVRON_MARGIN: i32 = 6;

/// Background per `actions.toml` category; one luminance band, so the hue alone tells them apart.
fn category(name: &str) -> Option<[u8; 3]> {
    Some(match name {
        "spaceship_power" => [14, 26, 42],
        "spaceship_movement" => [12, 34, 36],
        "spaceship_general" => [26, 30, 38],
        "spaceship_docking" => [20, 22, 46],
        "spaceship_quantum" => [8, 36, 52],
        "spaceship_radar" => [14, 32, 24],
        "spaceship_target_hailing" => [32, 20, 42],
        "spaceship_weapons" => [42, 20, 20],
        "spaceship_mining" => [40, 28, 12],
        "spaceship_salvage" => [30, 32, 14],
        "spaceship_scanning" => [12, 30, 44],
        "lights_controller" => [38, 30, 14],
        "seat_general" => [40, 26, 16],
        "player" => [16, 24, 40],
        "player_emotes" => [36, 20, 32],
        "player_choice" => [16, 30, 36],
        "player_input_optical_tracking" => [24, 22, 44],
        "vehicle_general" => [22, 30, 30],
        _ => return None,
    })
}

/// A state's look: desaturation, brightness, tint and its strength, edge colour.
struct Look {
    desaturate: f32,
    brightness: f64,
    tint: Option<[u8; 3]>,
    strength: f32,
    edge: [u8; 3],
}

/// `unknown` and `off` differ on every axis, so "no data" never reads as a fact about the ship.
fn look(state: &str) -> Result<Look> {
    let look = |desaturate, brightness, tint, strength, edge| Look {
        desaturate,
        brightness,
        tint,
        strength,
        edge,
    };
    Ok(match state {
        "unknown" => look(1.00, 0.34, None, 0.00, DEAD),
        "off" => look(0.30, 0.60, None, 0.00, SLATE),
        "on" => look(0.00, 1.00, Some(NOMINAL), 0.12, NOMINAL),
        "deploying" => look(0.00, 0.92, Some(AMBER_LIGHT), 0.18, AMBER_LIGHT),
        "retracting" => look(0.00, 0.92, Some(AMBER_DEEP), 0.18, AMBER_DEEP),
        _ => bail!("no look for state `{state}`"),
    })
}

fn opaque([r, g, b]: [u8; 3]) -> [u8; 4] {
    [r, g, b, 255]
}

/// The largest size at which `text` fits in at most three lines, with those lines.
fn fitted(
    typeface: &Typeface,
    text: &str,
    max_width: f64,
    floor: u32,
) -> Result<Option<(u32, Font, Vec<String>)>> {
    for size in (floor..=34).rev() {
        let font = typeface.at(size)?;
        let lines = wrap(text, max_width, |line| font.length(line))?;
        let mut widest = 0f64;
        for line in &lines {
            widest = widest.max(font.length(line)?);
        }
        if lines.len() <= 3 && widest <= max_width {
            return Ok(Some((size, font, lines)));
        }
    }
    Ok(None)
}

fn draw_fallback(
    typeface: &Typeface,
    job: &FallbackJob,
    bundle: &Path,
    background: [u8; 3],
) -> Result<u32> {
    let mut image = Rgba::new(SIZE, SIZE, opaque(background));
    if let Some(glyph) = &job.glyph {
        return draw_glyph(typeface, job, glyph, bundle, image);
    }

    let floor = if job.provisional {
        MIN_PROVISIONAL_FONT
    } else {
        MIN_FONT
    };
    let max_width = (SIZE - 2 * TEXT_PAD) as f64;
    let Some((size, font, lines)) = fitted(typeface, &job.label, max_width, floor)? else {
        bail!(
            "`{}` label {:?} does not fit a {SIZE} px tile at {floor} px or larger, so it would ship \
             unreadable at 72 px.\nLabels are budgeted at 8 characters — shorten it in assets.toml.",
            job.action,
            job.label
        );
    };

    let line_height = size as i64 + 4;
    let mut y = (SIZE as i64 - line_height * lines.len() as i64).div_euclid(2);
    for line in &lines {
        let x = ((SIZE as f64 - font.length(line)?) / 2.0).floor();
        image.draw_text((x, y as f64), line, &font, Anchor::Ascender, opaque(TEXT))?;
        y += line_height;
    }
    image.save(&bundle.join(&job.file))?;
    Ok(size)
}

fn draw_glyph(
    typeface: &Typeface,
    job: &FallbackJob,
    glyph: &str,
    bundle: &Path,
    mut image: Rgba,
) -> Result<u32> {
    let mask = Rgba::load(&bundle.join(glyph))?.alpha();
    let Some(bbox) = mask.bbox() else {
        bail!("`{}` glyph {glyph} is empty", job.action);
    };
    let mask = mask.crop(bbox);
    let scale = GLYPH_BOX as f64 / mask.width.max(mask.height) as f64;
    let scaled = |side: usize| round_half_even(side as f64 * scale).max(1) as usize;
    let mask = mask.resize(scaled(mask.width), scaled(mask.height));
    let left = (SIZE - mask.width).div_euclid(2);
    let top = GLYPH_TOP + (GLYPH_BOX - mask.height).div_euclid(2);
    let ink = opaque(if job.danger { DANGER } else { TEXT });
    image.paste_through(
        &Rgba::new(mask.width, mask.height, ink),
        &mask,
        left as i64,
        top as i64,
    );

    let max_width = (SIZE - 2 * GLYPH_LABEL_PAD) as f64;
    let mut chosen = None;
    for size in GLYPH_LABEL_SIZES.rev() {
        let font = typeface.at(size)?;
        let length = font.length(&job.label)?;
        if length <= max_width {
            chosen = Some((size, font, length));
            break;
        }
    }
    let Some((size, font, length)) = chosen else {
        bail!(
            "`{}` label {:?} does not fit under its glyph",
            job.action,
            job.label
        );
    };
    let x = ((SIZE as f64 - length) / 2.0).floor();
    image.draw_text(
        (x, GLYPH_LABEL_BASELINE),
        &job.label,
        &font,
        Anchor::Baseline,
        ink,
    )?;
    image.save(&bundle.join(&job.file))?;
    Ok(size)
}

/// The base icon at key size, flattened onto near-black so dimming and tinting reach every pixel.
fn load_source(path: &Path) -> Result<Rgba> {
    let source = Rgba::load(path)?.resize(SIZE, SIZE);
    Ok(Rgba::new(SIZE, SIZE, [10, 14, 22, 255])
        .composite(&source)
        .opaque())
}

fn draw_derived(typeface: &Typeface, job: &DerivedJob, bundle: &Path) -> Result<()> {
    let look = look(&job.state)?;
    let mut image = load_source(&bundle.join(&job.source))?;
    if look.desaturate != 0.0 {
        image = image.blend(&image.luma().to_rgb(), look.desaturate);
    }
    if let Some(tint) = look.tint {
        image = image.blend(&Rgba::new(SIZE, SIZE, opaque(tint)), look.strength);
    }
    if look.brightness != 1.0 {
        image =
            image.map_colour(|channel| round_half_even(f64::from(channel) * look.brightness) as u8);
    }
    let mut image = image.opaque();

    let edge = opaque(look.edge);
    draw::rectangle(&mut image, [0, EDGE + 1 - STRIP_HEIGHT, EDGE, EDGE], edge);
    draw::rectangle_outline(&mut image, [0, 0, EDGE, EDGE], edge, EDGE_WIDTH);

    match job.state.as_str() {
        "unknown" => draw_band(typeface, &mut image, UNKNOWN_CAPTION)?,
        "deploying" => draw_chevron(&mut image, true, edge),
        "retracting" => draw_chevron(&mut image, false, edge),
        _ => {}
    }
    image.save(&bundle.join(&job.file))
}

/// The annunciator's stale badge, reused so "the plugin does not know" looks the same everywhere.
fn draw_band(typeface: &Typeface, image: &mut Rgba, caption: &str) -> Result<()> {
    let top = EDGE + 1 - BAND_HEIGHT;
    draw::rectangle(image, [0, top, EDGE, EDGE], opaque(BAND_FILL));
    draw::wide_line(image, [0, top, EDGE, top], opaque(BAND_RULE), 2);

    let font = typeface.at(17)?;
    let (left, _, right, _) = font.bbox(caption)?;
    image.draw_text(
        (
            (SIZE as f64 - (right - left) as f64) / 2.0 - left as f64,
            f64::from(top + 7),
        ),
        caption,
        &font,
        Anchor::Ascender,
        opaque(BAND_TEXT),
    )
}

/// Top right, clear of the caption band many icons carry along their bottom edge.
fn draw_chevron(image: &mut Rgba, up: bool, colour: [u8; 4]) {
    let right = EDGE + 1 - CHEVRON_MARGIN - EDGE_WIDTH;
    let left = right - CHEVRON;
    let top = CHEVRON_MARGIN + EDGE_WIDTH;
    let bottom = top + CHEVRON;
    rounded_rectangle(
        image,
        [left, top, right, bottom],
        8,
        Some([12, 16, 24, 235]),
        None,
        1,
    );

    let inset = 9;
    let mid = (f64::from(left + right) / 2.0) as i32;
    let points = if up {
        [
            (mid, top + inset),
            (right - inset, bottom - inset),
            (left + inset, bottom - inset),
        ]
    } else {
        [
            (mid, bottom - inset),
            (right - inset, top + inset),
            (left + inset, top + inset),
        ]
    };
    draw::polygon(image, &points, colour);
}

/// `cargo xtask asset-art`'s drawing passes, fallback first because derived art reads it.
pub fn run(root: &Path, plan: &Plan) -> Result<()> {
    let bundle = Path::new(&plan.bundle);
    let mut unknown: Vec<&str> = plan
        .fallback
        .iter()
        .map(|job| job.category.as_str())
        .filter(|name| category(name).is_none())
        .collect();
    unknown.sort_unstable();
    unknown.dedup();
    if !unknown.is_empty() {
        bail!(
            "actions.toml uses {} categories this script has no tint for: {}.\nA new category is a \
             real change: add it to the category table rather than letting those actions share a colour.",
            unknown.len(),
            unknown.join(", ")
        );
    }

    let typeface = super::typeface(root)?;
    let mut smallest = SIZE as u32;
    let mut provisional = 0;
    for job in &plan.fallback {
        let background = category(&job.category).context("categories were checked above")?;
        let size = draw_fallback(&typeface, job, bundle, background)?;
        if job.provisional {
            provisional += 1;
        } else {
            smallest = smallest.min(size);
        }
    }
    println!(
        "wrote {} fallback icons to imgs/fallback (smallest curated label drawn at {smallest} px, \
         {provisional} provisional)",
        plan.fallback.len()
    );

    let mut fields: BTreeMap<&str, usize> = BTreeMap::new();
    for job in &plan.derived {
        draw_derived(&typeface, job, bundle)?;
        *fields.entry(job.field.as_str()).or_default() += 1;
    }
    println!(
        "wrote {} derived state images to imgs/derived",
        plan.derived.len()
    );
    for (field, count) in fields {
        println!("  {field}: {count}");
    }
    Ok(())
}
