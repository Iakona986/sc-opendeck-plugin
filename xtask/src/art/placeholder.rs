//! The tiles a key shows before its first frame, one per manifest image, read from `manifest.json`.

use std::collections::BTreeMap;
use std::path::Path;

use anyhow::{Context as _, Result};
use serde::Deserialize;

use super::image::Rgba;
use super::text::{Anchor, Typeface};
use super::{wrap, SIZE};

const NEUTRAL: [u8; 3] = [32, 36, 44];
const BRAND: [u8; 3] = [14, 22, 38];
const CAPTION: [u8; 4] = [236, 240, 246, 255];
const CAPTION_SIZES: [u32; 8] = [30, 26, 22, 19, 16, 14, 12, 10];

fn background(path: &str) -> [u8; 3] {
    match path {
        "imgs/plugin"
        | "imgs/category"
        | "imgs/key/trigger-0"
        | "imgs/key/gauge-0"
        | "imgs/key/page-nav-0"
        | "imgs/key/navigation-0"
        | "imgs/key/encoder-master-mode-0"
        | "imgs/key/encoder-instruments-0"
        | "imgs/key/encoder-navigation-0"
        | "imgs/key/encoder-mission-0"
        | "imgs/key/encoder-pilot-0"
        | "imgs/key/encoder-ship-0"
        | "imgs/key/encoder-game-0" => BRAND,
        "imgs/key/state-toggle-2" | "imgs/key/annunciator-1" => [22, 46, 32],
        "imgs/key/state-toggle-3" | "imgs/key/state-toggle-4" => [46, 40, 20],
        "imgs/key/annunciator-0" => [24, 26, 30],
        "imgs/key/annunciator-2" | "imgs/key/annunciator-3" => [48, 40, 18],
        "imgs/key/annunciator-4" | "imgs/key/annunciator-5" => [52, 24, 24],
        _ => NEUTRAL,
    }
}

#[derive(Deserialize)]
#[serde(rename_all = "PascalCase")]
struct Manifest {
    icon: String,
    category_icon: String,
    actions: Vec<Action>,
}

#[derive(Deserialize)]
#[serde(rename_all = "PascalCase")]
struct Action {
    icon: String,
    name: String,
    encoder: Option<Encoder>,
    states: Vec<State>,
}

#[derive(Deserialize)]
#[serde(rename_all = "PascalCase")]
struct Encoder {
    icon: String,
}

#[derive(Deserialize)]
#[serde(rename_all = "PascalCase")]
struct State {
    image: String,
    name: String,
}

/// Every placeholder image and its caption; a one-state action's tile has none.
fn tiles(manifest: &Manifest) -> BTreeMap<String, String> {
    let mut tiles = BTreeMap::new();
    tiles.insert(manifest.icon.clone(), "SC".to_string());
    tiles.insert(manifest.category_icon.clone(), "STAR CITIZEN".to_string());
    for action in &manifest.actions {
        tiles.insert(action.icon.clone(), action.name.clone());
        if let Some(encoder) = &action.encoder {
            tiles.insert(encoder.icon.clone(), action.name.clone());
        }
        let single = action.states.len() == 1;
        for state in &action.states {
            let caption = if single {
                String::new()
            } else {
                state.name.clone()
            };
            tiles.insert(state.image.clone(), caption);
        }
    }
    // The brand badge draws these from SVG; a placeholder would overwrite it.
    let branded = [
        manifest.icon.as_str(),
        manifest.category_icon.as_str(),
        "imgs/key/status",
    ];
    tiles.retain(|path, _| !branded.iter().any(|prefix| path.starts_with(prefix)));
    tiles
}

fn draw_tile(typeface: &Typeface, path: &str, caption: &str) -> Result<Rgba> {
    let [r, g, b] = background(path);
    let mut image = Rgba::new(SIZE, SIZE, [r, g, b, 255]);
    if caption.is_empty() {
        return Ok(image);
    }

    let text_width = (SIZE - 2 * 8) as f64;
    let mut chosen = None;
    for size in CAPTION_SIZES {
        let font = typeface.at(size)?;
        let lines = wrap(caption, text_width, |text| font.length(text))?;
        let mut widest = 0f64;
        for line in &lines {
            widest = widest.max(font.length(line)?);
        }
        let fits = lines.len() <= 3 && widest <= text_width;
        chosen = Some((size, font, lines));
        if fits {
            break;
        }
    }
    let (size, font, lines) = chosen.expect("the size list is not empty");

    let line_height = size as i64 + 4;
    let mut y = (SIZE as i64 - line_height * lines.len() as i64).div_euclid(2);
    for line in &lines {
        let x = ((SIZE as f64 - font.length(line)?) / 2.0).floor();
        image.draw_text((x, y as f64), line, &font, Anchor::Ascender, CAPTION)?;
        y += line_height;
    }
    Ok(image)
}

/// `cargo xtask placeholder-art`.
pub fn run(root: &Path, bundle: &Path) -> Result<()> {
    let manifest_path = bundle.join("manifest.json");
    let text = std::fs::read_to_string(&manifest_path).with_context(|| {
        format!(
            "{} is missing — run `cargo xtask generate` first",
            manifest_path.display()
        )
    })?;
    let manifest: Manifest = serde_json::from_str(&text)
        .with_context(|| format!("reading {}", manifest_path.display()))?;
    let typeface = super::typeface(root)?;

    let tiles = tiles(&manifest);
    for (path, caption) in &tiles {
        let out = bundle.join(format!("{path}.png"));
        draw_tile(&typeface, path, caption)?.save(&out)?;
        let shown = out.strip_prefix(root).unwrap_or(&out);
        println!("wrote {}", shown.display());
    }
    println!("{} placeholder tiles", tiles.len());
    Ok(())
}
