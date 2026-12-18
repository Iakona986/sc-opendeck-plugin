//! The action list icons: white, one colour, on transparent, as Elgato's plugin guidelines ask.

use std::path::Path;

use anyhow::{bail, Context as _, Result};

pub const ACTION_ICON_DIR: &str = "imgs/actions";

/// The box a drawn icon is designed in, in px at 1x.
const BOX: u32 = 20;
const WHITE: &str = "#ffffff";

enum Art {
    /// A `tools/sc-icons` glyph if present locally, else clean geometric line art fallback.
    GlyphOrDrawn {
        path: &'static str,
        fallback: &'static str,
    },
    /// The brand badge, `tools/brand/emblem.svg`.
    Emblem,
    /// Line art in a 20 px box: white strokes on no fill.
    Drawn(&'static str),
}

const INSTRUMENT: &str =
    r#"<circle cx="10" cy="10" r="7.5"/><path d="M2.5 10.5H17.5M6 8H8.5L10 9.5L11.5 8H14"/>"#;
const MODE: &str = r#"<path d="M10 3L17 7L10 11L3 7Z"/><path d="M3 10.5L10 14.5L17 10.5"/>"#;
const TARGET_ICON: &str = r#"<circle cx="10" cy="10" r="5.5"/><path d="M10 2.5V5.5M10 14.5V17.5M2.5 10H5.5M14.5 10H17.5"/>"#;
const QUANTUM_ICON: &str = r#"<circle cx="10" cy="10" r="6.5"/><path d="M10 3.5V16.5M4.5 7.5L15.5 12.5M15.5 7.5L4.5 12.5"/>"#;
const PIN_ICON: &str = r#"<path d="M10 17.5C10 17.5 15.5 12.5 15.5 8.5A5.5 5.5 0 1 0 4.5 8.5C4.5 12.5 10 17.5 10 17.5Z"/><circle cx="10" cy="8.5" r="2"/>"#;
const PILOT_ICON: &str = r#"<circle cx="10" cy="6.5" r="3"/><path d="M4.5 17C4.5 13.8 7 12 10 12C13 12 15.5 13.8 15.5 17"/>"#;
const SHIP_ICON: &str = r#"<path d="M10 3L16 15.5L10 12.5L4 15.5Z"/>"#;

/// Each manifest action's icon.
const ICONS: [(&str, Art); 22] = [
    (
        "trigger",
        Art::Drawn(
            r#"<rect x="3" y="3" width="14" height="14" rx="3"/><circle cx="10" cy="10" r="3" fill="white" stroke="none"/>"#,
        ),
    ),
    (
        "state-toggle",
        Art::Drawn(
            r#"<rect x="2" y="6" width="16" height="8" rx="4"/><circle cx="14" cy="10" r="2.2" fill="white" stroke="none"/>"#,
        ),
    ),
    (
        "gauge",
        Art::Drawn(
            r#"<path d="M3 14.5A7 7 0 0 1 17 14.5"/><path d="M10 14.5L13.5 9.5"/><circle cx="10" cy="14.5" r="1.4" fill="white" stroke="none"/>"#,
        ),
    ),
    (
        "boost",
        Art::Drawn(r#"<path d="M4 5L9 10L4 15M10.5 5L15.5 10L10.5 15"/>"#),
    ),
    ("master-mode", Art::Drawn(MODE)),
    (
        "operator-mode",
        Art::GlyphOrDrawn {
            path: "5-modes/v_set_guns_mode__icon_common_mode_scm_gun.svg",
            fallback: TARGET_ICON,
        },
    ),
    (
        "quantum-drive",
        Art::GlyphOrDrawn {
            path: "8-other/quantum_drive__Engineering_Icon_ItemQuantumDrive.svg",
            fallback: QUANTUM_ICON,
        },
    ),
    (
        "navigation",
        Art::GlyphOrDrawn {
            path: "8-other/location__icon_common_location_pin.svg",
            fallback: PIN_ICON,
        },
    ),
    (
        "mission",
        Art::Drawn(r#"<path d="M5 18V2.5M5 3.5H15L12.5 7L15 10.5H5"/>"#),
    ),
    ("flight-instrument", Art::Drawn(INSTRUMENT)),
    (
        "pilot",
        Art::GlyphOrDrawn {
            path: "2-player/emote_bored__icon_common_user.svg",
            fallback: PILOT_ICON,
        },
    ),
    (
        "ship-status",
        Art::GlyphOrDrawn {
            path: "3-ship/ship_status__ui_icon_vehicle_ship.svg",
            fallback: SHIP_ICON,
        },
    ),
    (
        "page-nav",
        Art::Drawn(
            r#"<path d="M2.5 16.5V5.5H8.5L10 7.5H17.5V16.5Z"/><path d="M7.5 12H12.5M10.5 10L12.5 12L10.5 14"/>"#,
        ),
    ),
    (
        "annunciator",
        Art::Drawn(
            r#"<rect x="2.5" y="4.5" width="15" height="11" rx="2"/><path d="M6 8.5H14M6 11.5H11"/>"#,
        ),
    ),
    ("status", Art::Emblem),
    ("encoder-master-mode", Art::Drawn(MODE)),
    ("encoder-instruments", Art::Drawn(INSTRUMENT)),
    (
        "encoder-navigation",
        Art::GlyphOrDrawn {
            path: "8-other/location__icon_common_location_pin.svg",
            fallback: PIN_ICON,
        },
    ),
    ("encoder-game", Art::Emblem),
    (
        "encoder-mission",
        Art::Drawn(r#"<path d="M5 18V2.5M5 3.5H15L12.5 7L15 10.5H5"/>"#),
    ),
    (
        "encoder-pilot",
        Art::GlyphOrDrawn {
            path: "2-player/emote_bored__icon_common_user.svg",
            fallback: PILOT_ICON,
        },
    ),
    (
        "encoder-ship",
        Art::GlyphOrDrawn {
            path: "3-ship/ship_status__ui_icon_vehicle_ship.svg",
            fallback: SHIP_ICON,
        },
    ),
];

/// The manifest path of an action's icon, extension-less.
#[must_use]
pub fn icon_path(id: &str) -> String {
    format!("{ACTION_ICON_DIR}/{id}")
}

/// Writes every icon at 1x and 2x, replacing the folder.
pub fn write(root: &Path, bundle: &Path) -> Result<usize> {
    let dir = bundle.join(ACTION_ICON_DIR);
    if dir.is_dir() {
        std::fs::remove_dir_all(&dir).with_context(|| format!("clearing {}", dir.display()))?;
    }
    std::fs::create_dir_all(&dir).with_context(|| format!("creating {}", dir.display()))?;
    for (id, art) in &ICONS {
        let svg = compose(root, art).with_context(|| format!("the {id} action icon"))?;
        for (suffix, size) in [("", BOX), ("@2x", 2 * BOX)] {
            let out = dir.join(format!("{id}{suffix}.png"));
            std::fs::write(&out, render(&svg, size)?)
                .with_context(|| format!("writing {}", out.display()))?;
        }
    }
    Ok(ICONS.len())
}

fn compose(root: &Path, art: &Art) -> Result<String> {
    let open = format!(
        r#"<svg xmlns="http://www.w3.org/2000/svg" xmlns:xlink="http://www.w3.org/1999/xlink" width="{BOX}" height="{BOX}" viewBox="0 0 {BOX} {BOX}">"#
    );
    let body = match art {
        Art::Drawn(shapes) => format!(
            r#"<g fill="none" stroke="{WHITE}" stroke-width="1.6" stroke-linecap="round" stroke-linejoin="round">{shapes}</g>"#
        ),
        Art::GlyphOrDrawn { path, fallback } => {
            let full = root.join("tools/sc-icons").join(path);
            if full.is_file() {
                nested(&crate::icons::tintable(&read(
                    root,
                    &format!("tools/sc-icons/{path}"),
                )?))?
            } else {
                format!(
                    r#"<g fill="none" stroke="{WHITE}" stroke-width="1.6" stroke-linecap="round" stroke-linejoin="round">{fallback}</g>"#
                )
            }
        }
        Art::Emblem => nested(&read(root, "tools/brand/emblem.svg")?)?,
    };
    Ok(format!("{open}{body}</svg>"))
}

fn read(root: &Path, relative: &str) -> Result<String> {
    std::fs::read_to_string(root.join(relative)).with_context(|| format!("reading {relative}"))
}

/// The source's shapes fitted into the box with a pixel of margin, every colour white.
fn nested(source: &str) -> Result<String> {
    let Some(at) = source.find("<svg") else {
        bail!("not an <svg> document");
    };
    let rest = &source[at + 4..];
    Ok(format!(
        r#"<svg x="1" y="1" width="{side}" height="{side}" fill="{WHITE}" color="{WHITE}"{rest}"#,
        side = BOX - 2,
    )
    .replace(&format!("fill=\"{}\"", crate::icons::PREVIEW), "")
    .replace(&format!("color=\"{}\"", crate::icons::PREVIEW), ""))
}

fn render(svg: &str, size: u32) -> Result<Vec<u8>> {
    let tree = resvg::usvg::Tree::from_str(svg, &resvg::usvg::Options::default())
        .context("an action icon is not valid SVG")?;
    let mut pixmap = tiny_skia::Pixmap::new(size, size).context("allocating a surface")?;
    let scale = size as f32 / BOX as f32;
    resvg::render(
        &tree,
        tiny_skia::Transform::from_scale(scale, scale),
        &mut pixmap.as_mut(),
    );
    pixmap.encode_png().context("encoding an action icon")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_manifest_action_has_an_icon_and_no_icon_is_spare() {
        let ids: Vec<&str> = ICONS.iter().map(|(id, _)| *id).collect();
        let actions = crate::manifest::action_ids();
        assert_eq!(ids.len(), actions.len());
        for id in actions {
            assert!(ids.contains(&id), "{id} has no action icon");
        }
    }

    #[test]
    fn every_icon_is_white_on_transparent_and_draws_something() {
        let root = crate::root();
        for (id, art) in &ICONS {
            let svg = compose(&root, art).expect("composes");
            let png = render(&svg, 2 * BOX).expect("renders");
            let pixmap = tiny_skia::Pixmap::decode_png(&png).expect("a png");
            let mut inked = 0;
            for pixel in pixmap.pixels() {
                let colour = pixel.demultiply();
                if colour.alpha() < 64 {
                    continue;
                }
                inked += 1;
                assert!(
                    colour.red() > 250 && colour.green() > 250 && colour.blue() > 250,
                    "{id} draws a colour that is not white: {colour:?}"
                );
            }
            assert!(inked > 40, "{id} draws almost nothing");
            let corner = pixmap.pixel(0, 0).expect("in bounds");
            assert_eq!(corner.alpha(), 0, "{id} has a background");
        }
    }
}
