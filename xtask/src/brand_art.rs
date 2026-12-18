//! `cargo xtask brand-art`: the plugin icon, category icon and Game key, drawn from the brand badge.

use std::path::Path;

use anyhow::{bail, Context as _, Result};

const SIZE: u32 = 144;
const BEZEL: f32 = 8.0;
const BEZEL_RADIUS: f32 = 20.0;
const FRAME: f32 = 4.0;
const BADGE_WIDTH: f32 = 96.0;
const BARE_BADGE_WIDTH: f32 = 136.0;

const FACE: &str = "#0a1220";
const ACCENT: &str = "#3d9df2";
// The Absent role's default: the plugin's offline Game key.
const OFFLINE: &str = "#4f6378";

const BADGE: &str = "tools/brand/emblem.svg";

struct Tile {
    path: &'static str,
    size: u32,
    tint: &'static str,
    opacity: f32,
    bezel: Option<&'static str>,
}

const fn connected(path: &'static str, size: u32) -> Tile {
    Tile {
        path,
        size,
        tint: ACCENT,
        opacity: 1.0,
        bezel: Some(ACCENT),
    }
}

const fn bare(path: &'static str, size: u32) -> Tile {
    Tile {
        path,
        size,
        tint: "#ffffff",
        opacity: 1.0,
        bezel: None,
    }
}

const TILES: [Tile; 6] = [
    Tile {
        path: "imgs/key/status-0",
        size: SIZE,
        tint: OFFLINE,
        opacity: 1.0,
        bezel: Some(OFFLINE),
    },
    connected("imgs/key/status", SIZE),
    connected("imgs/plugin", 256),
    connected("imgs/plugin@2x", 512),
    bare("imgs/category", 28),
    bare("imgs/category@2x", 56),
];

pub fn run() -> Result<()> {
    let logo = std::fs::read_to_string(crate::root().join(BADGE))
        .with_context(|| format!("reading {BADGE}"))?;
    let bundle = crate::plugin_dir();
    for tile in &TILES {
        let png = render(&compose(&logo, tile)?, tile.size)?;
        let out = bundle.join(format!("{}.png", tile.path));
        write(&out, &png)?;
        println!("wrote {}", out.display());
    }
    Ok(())
}

fn compose(logo: &str, tile: &Tile) -> Result<String> {
    let Some(rest) = logo.trim_start().strip_prefix("<svg") else {
        bail!("{BADGE} is not an <svg> document");
    };

    let (view, ink) = bounds(logo)?;
    let target = if tile.bezel.is_some() {
        BADGE_WIDTH
    } else {
        BARE_BADGE_WIDTH
    };
    let scale = target / ink.width();
    let (width, height) = (view.width() * scale, view.height() * scale);
    let centre = SIZE as f32 / 2.0;
    let x = centre - (ink.left() + ink.width() / 2.0 - view.left()) * scale;
    let y = centre - (ink.top() + ink.height() / 2.0 - view.top()) * scale;

    let badge = format!(
        r#"<svg x="{x:.2}" y="{y:.2}" width="{width:.2}" height="{height:.2}" color="{}" opacity="{}"{rest}"#,
        tile.tint, tile.opacity
    );
    let open = format!(
        r#"<svg xmlns="http://www.w3.org/2000/svg" width="{SIZE}" height="{SIZE}" viewBox="0 0 {SIZE} {SIZE}">"#
    );
    let Some(bezel) = tile.bezel else {
        return Ok(format!("{open}{badge}</svg>"));
    };
    let inset = BEZEL + FRAME / 2.0;
    Ok(format!(
        r#"{open}<rect width="{SIZE}" height="{SIZE}" fill="{FACE}"/>{badge}<rect x="{inset}" y="{inset}" width="{side}" height="{side}" rx="{rx}" fill="none" stroke="{bezel}" stroke-width="{FRAME}"/></svg>"#,
        side = SIZE as f32 - 2.0 * inset,
        rx = BEZEL_RADIUS - FRAME / 2.0,
    ))
}

fn bounds(logo: &str) -> Result<(tiny_skia::Rect, tiny_skia::Rect)> {
    let tree = resvg::usvg::Tree::from_str(logo, &resvg::usvg::Options::default())
        .with_context(|| format!("{BADGE} is not valid SVG"))?;
    let size = tree.size();
    let view = tiny_skia::Rect::from_xywh(0.0, 0.0, size.width(), size.height())
        .context("the logo has no size")?;
    let whole = tree.root().abs_bounding_box();
    let area = |rect: tiny_skia::Rect| rect.width() * rect.height();
    let ink = tree
        .root()
        .children()
        .iter()
        .map(resvg::usvg::Node::abs_bounding_box)
        .filter(|rect| area(*rect) >= area(whole) * 0.01)
        .reduce(|a, b| {
            tiny_skia::Rect::from_ltrb(
                a.left().min(b.left()),
                a.top().min(b.top()),
                a.right().max(b.right()),
                a.bottom().max(b.bottom()),
            )
            .expect("a union of valid rects")
        })
        .unwrap_or(whole);
    Ok((view, ink))
}

fn render(svg: &str, size: u32) -> Result<Vec<u8>> {
    let tree = resvg::usvg::Tree::from_str(svg, &resvg::usvg::Options::default())
        .context("the composed brand tile is not valid SVG")?;
    let mut pixmap = tiny_skia::Pixmap::new(size, size).context("allocating a surface")?;
    let scale = size as f32 / SIZE as f32;
    resvg::render(
        &tree,
        tiny_skia::Transform::from_scale(scale, scale),
        &mut pixmap.as_mut(),
    );
    pixmap.encode_png().context("encoding the brand tile")
}

fn write(path: &Path, bytes: &[u8]) -> Result<()> {
    if let Some(parent) = path.parent() {
        std::fs::create_dir_all(parent)
            .with_context(|| format!("creating {}", parent.display()))?;
    }
    std::fs::write(path, bytes).with_context(|| format!("writing {}", path.display()))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_tile_composes_and_renders_from_the_checked_in_logos() {
        let logo = std::fs::read_to_string(crate::root().join(BADGE)).expect("the logo");
        for tile in &TILES {
            let png = render(&compose(&logo, tile).expect("composes"), tile.size).expect("renders");
            let pixmap = tiny_skia::Pixmap::decode_png(&png).expect("a png");
            assert_eq!(pixmap.width(), tile.size, "{}", tile.path);
            assert!(png.starts_with(b"\x89PNG"), "{}", tile.path);
        }
    }

    #[test]
    fn the_badge_is_centred_on_what_it_draws() {
        let logo = std::fs::read_to_string(crate::root().join(BADGE)).expect("the logo");
        let png = render(&compose(&logo, &TILES[1]).expect("composes"), SIZE).expect("renders");
        let pixmap = tiny_skia::Pixmap::decode_png(&png).expect("a png");

        let face = pixmap.pixel(72, 20).expect("in bounds");
        let interior = (BEZEL + FRAME + 2.0) as u32..SIZE - (BEZEL + FRAME + 2.0) as u32;
        let (mut left, mut right, mut top, mut bottom) = (SIZE, 0, SIZE, 0);
        for y in interior.clone() {
            for x in interior.clone() {
                if pixmap.pixel(x, y).expect("in bounds") != face {
                    left = left.min(x);
                    right = right.max(x);
                    top = top.min(y);
                    bottom = bottom.max(y);
                }
            }
        }
        let centre = |a: u32, b: u32| f64::from(a + b) / 2.0;
        assert!(
            (centre(left, right) - 71.5).abs() <= 4.0,
            "x {left}..{right}"
        );
        assert!(
            (centre(top, bottom) - 71.5).abs() <= 1.0,
            "y {top}..{bottom}"
        );
    }

    #[test]
    fn the_category_icon_is_a_white_badge_on_transparent() {
        let logo = std::fs::read_to_string(crate::root().join(BADGE)).expect("the logo");
        let tile = TILES
            .iter()
            .find(|tile| tile.path == "imgs/category")
            .expect("a category icon");
        let png = render(&compose(&logo, tile).expect("composes"), tile.size).expect("renders");
        let pixmap = tiny_skia::Pixmap::decode_png(&png).expect("a png");
        let corner = pixmap.pixel(0, 0).expect("in bounds");
        assert_eq!(corner.alpha(), 0, "transparent where the badge is not");
        assert!(pixmap.pixels().iter().all(|p| {
            let c = p.demultiply();
            p.alpha() == 0 || (c.red() == 255 && c.green() == 255 && c.blue() == 255)
        }));
    }

    #[test]
    fn the_game_key_s_one_state_is_the_offline_emblem() {
        let paths: Vec<&str> = TILES.iter().map(|tile| tile.path).collect();
        assert!(paths.contains(&"imgs/key/status-0"));
        assert!(!paths
            .iter()
            .any(|path| path.starts_with("imgs/key/status-1")));
        assert_eq!(crate::manifest::state_count("status").expect("declared"), 1);
    }
}
