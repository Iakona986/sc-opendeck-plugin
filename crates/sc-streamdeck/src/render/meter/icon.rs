//! The icon on a VU meter's pivot or in an LED arc: a built-in hazard, a shipped icon or a file.

use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::sync::{Arc, LazyLock};

use base64::engine::general_purpose::STANDARD;
use base64::Engine as _;
use parking_lot::Mutex;
use tiny_skia::{FilterQuality, Pixmap, PixmapPaint, Transform};

use crate::render::art;
use crate::render::svg::{n, Svg};
use crate::style::Rgb;

/// One of the game's hazard icons compiled into the plugin.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Hazard {
    Visor,
    Common,
    Ringed,
    Damage,
    Suit,
    Skull,
}

/// The icon drawn on a VU meter's pivot or in an LED arc.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Icon {
    None,
    Builtin(Hazard),
    /// A catalogue icon from the bundle's `imgs/icons`, tinted.
    Shipped(Handle),
    /// A player's file: an SVG is tinted, a PNG keeps its own colours.
    Custom(Handle),
}

/// A saved value, interned so the icon stays `Copy` and loads once per value.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct Handle(u32);

/// The bundle-relative folder of the shipped catalogue.
pub const SHIPPED_DIR: &str = "imgs/icons";
/// A custom file larger than this is refused rather than read.
const MAX_FILE_BYTES: u64 = 4 << 20;
/// A custom PNG is shrunk to fit this square, so the key's SVG stays small.
const MAX_IMAGE_PX: u32 = 96;

impl Icon {
    pub const DEFAULT: Icon = Icon::Builtin(Hazard::Visor);

    /// A built-in name, `none`, `sc:<folder>/<stem>` or `file:<path>`.
    #[must_use]
    pub fn parse(text: &str) -> Option<Self> {
        let hazard = match text {
            "none" => return Some(Icon::None),
            "visor" => Hazard::Visor,
            "common" => Hazard::Common,
            "ringed" => Hazard::Ringed,
            "damage" => Hazard::Damage,
            "suit" => Hazard::Suit,
            "skull" => Hazard::Skull,
            _ => {
                if let Some(id) = text.strip_prefix("sc:") {
                    return is_catalogue_id(id).then(|| Icon::Shipped(intern(text)));
                }
                let path = text.strip_prefix("file:")?;
                return (!path.trim().is_empty()).then(|| Icon::Custom(intern(text)));
            }
        };
        Some(Icon::Builtin(hazard))
    }

    /// The saved value's icon; an unknown value draws the default and is reported once.
    #[must_use]
    pub fn read(text: Option<&str>) -> Self {
        let Some(text) = text else {
            return Self::DEFAULT;
        };
        Self::parse(text).unwrap_or_else(|| {
            report(text, || {
                format!("meter icon {text:?} is not one the plugin knows")
            });
            Self::DEFAULT
        })
    }

    #[must_use]
    pub fn is_none(self) -> bool {
        self == Icon::None
    }

    /// Draws the icon centred on `(cx, cy)`, inside a `size` square.
    pub fn draw(self, svg: &mut Svg, cx: f32, cy: f32, size: f32, color: Rgb) {
        match self {
            Icon::None => {}
            Icon::Builtin(hazard) => hazard.art().draw(svg, cx, cy, size, color),
            Icon::Shipped(handle) | Icon::Custom(handle) => match loaded(handle, art::plugin_dir) {
                Some(icon) => icon.draw(svg, cx, cy, size, color),
                None => Hazard::Visor.art().draw(svg, cx, cy, size, color),
            },
        }
    }
}

impl Hazard {
    fn art(self) -> &'static Art {
        let index = match self {
            Hazard::Visor => 0,
            Hazard::Common => 1,
            Hazard::Ringed => 2,
            Hazard::Damage => 3,
            Hazard::Suit => 4,
            Hazard::Skull => 5,
        };
        &BUILTIN[index]
    }
}

/// Load failures and unknown values not yet logged, each reported once.
#[must_use]
pub fn take_problems() -> Vec<String> {
    std::mem::take(&mut REGISTRY.lock().problems)
}

fn is_catalogue_id(id: &str) -> bool {
    let Some((folder, stem)) = id.split_once('/') else {
        return false;
    };
    !folder.is_empty()
        && !stem.is_empty()
        && !id.contains("..")
        && !stem.contains('/')
        && id
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || "_-.+/".contains(c))
}

// Original geometric hazard placeholder icons (no CIG art assets bundled).
// All use filled `<path>` shapes so tinting matches the renderer contract.
// Users who restore icons locally can also reference any catalogue icon via `sc:<id>`.
const SOURCES: [&str; 6] = [
    r#"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 64 64"><path d="M32 24 A8 8 0 1 0 32 40 A8 8 0 1 0 32 24 Z M32 6 A26 26 0 0 1 54.5 19 L44 25 A14 14 0 0 0 32 18 Z M54.5 45 A26 26 0 0 1 32 58 L32 46 A14 14 0 0 0 44 39 Z M9.5 45 A26 26 0 0 1 9.5 19 L20 25 A14 14 0 0 0 20 39 Z"/></svg>"#,
    r#"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 64 64"><path fill-rule="evenodd" d="M32 8 L56 52 L8 52 Z M32 18 L48 47 L16 47 Z M29 28 H35 V39 H29 Z M29 41 H35 V45 H29 Z"/></svg>"#,
    r#"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 64 64"><path fill-rule="evenodd" d="M32 10 A12 12 0 1 0 32 34 A12 12 0 1 0 32 10 Z M32 15 A7 7 0 1 1 32 29 A7 7 0 1 1 32 15 Z M20 30 A12 12 0 1 0 20 54 A12 12 0 1 0 20 30 Z M44 30 A12 12 0 1 0 44 54 A12 12 0 1 0 44 30 Z"/></svg>"#,
    r#"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 64 64"><path fill-rule="evenodd" d="M32 6 L58 32 L32 58 L6 32 Z M32 14 L50 32 L32 50 L14 32 Z M29 20 H35 V36 H29 Z M29 39 H35 V45 H29 Z"/></svg>"#,
    r#"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 64 64"><path d="M32 10 A8 8 0 1 0 32 26 A8 8 0 1 0 32 10 Z M22 29 H42 V44 H37 V56 H27 V44 H22 Z"/></svg>"#,
    r#"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 64 64"><path fill-rule="evenodd" d="M32 8 L58 54 L6 54 Z M32 18 L49 48 L15 48 Z M29 25 H35 V39 H29 Z M29 42 H35 V46 H29 Z"/></svg>"#,
];

static BUILTIN: LazyLock<Vec<Art>> =
    LazyLock::new(|| SOURCES.iter().map(|s| Art::from(s)).collect());

#[derive(Default)]
struct Registry {
    values: Vec<Box<str>>,
    handles: HashMap<Box<str>, u32>,
    loaded: HashMap<u32, Option<Arc<Loaded>>>,
    reported: HashSet<Box<str>>,
    problems: Vec<String>,
}

static REGISTRY: LazyLock<Mutex<Registry>> = LazyLock::new(Mutex::default);

fn intern(value: &str) -> Handle {
    let mut registry = REGISTRY.lock();
    if let Some(&index) = registry.handles.get(value) {
        return Handle(index);
    }
    let index = u32::try_from(registry.values.len()).unwrap_or(u32::MAX);
    registry.values.push(value.into());
    registry.handles.insert(value.into(), index);
    Handle(index)
}

fn report(value: &str, message: impl FnOnce() -> String) {
    let mut registry = REGISTRY.lock();
    if registry.reported.insert(value.into()) {
        registry.problems.push(message());
    }
}

/// The handle's icon, loaded on first use; `None` once it has failed.
fn loaded(handle: Handle, bundle: impl FnOnce() -> Option<PathBuf>) -> Option<Arc<Loaded>> {
    let value = {
        let registry = REGISTRY.lock();
        if let Some(cached) = registry.loaded.get(&handle.0) {
            return cached.clone();
        }
        registry.values.get(handle.0 as usize)?.to_string()
    };
    let result = load(&value, bundle().as_deref()).map(Arc::new);
    let mut registry = REGISTRY.lock();
    let entry = match result {
        Ok(icon) => Some(icon),
        Err(why) => {
            if registry.reported.insert(value.as_str().into()) {
                registry.problems.push(format!(
                    "meter icon {value:?} drew the default instead: {why}"
                ));
            }
            None
        }
    };
    registry.loaded.insert(handle.0, entry.clone());
    entry
}

fn load(value: &str, bundle: Option<&Path>) -> Result<Loaded, String> {
    if let Some(id) = value.strip_prefix("sc:") {
        let bundle = bundle.ok_or("the plugin folder is unknown")?;
        let path = bundle.join(SHIPPED_DIR).join(format!("{id}.svg"));
        return vector(&String::from_utf8_lossy(&read(&path)?));
    }
    let given = value.strip_prefix("file:").unwrap_or(value).trim();
    let path = if Path::new(given).is_absolute() {
        PathBuf::from(given)
    } else if art::is_contained(given) {
        bundle.ok_or("the plugin folder is unknown")?.join(given)
    } else {
        return Err("the path is neither absolute nor inside the plugin".to_owned());
    };
    let extension = path
        .extension()
        .and_then(|e| e.to_str())
        .map(str::to_ascii_lowercase);
    match extension.as_deref() {
        Some("svg") => vector(&String::from_utf8_lossy(&read(&path)?)),
        Some("png") => raster(&read(&path)?),
        _ => Err("only .svg and .png files are drawn".to_owned()),
    }
}

fn read(path: &Path) -> Result<Vec<u8>, String> {
    let size = std::fs::metadata(path)
        .map_err(|error| format!("{}: {error}", path.display()))?
        .len();
    if size > MAX_FILE_BYTES {
        return Err(format!("{} is larger than 4 MB", path.display()));
    }
    std::fs::read(path).map_err(|error| format!("{}: {error}", path.display()))
}

fn vector(source: &str) -> Result<Loaded, String> {
    let art = Art::from(source);
    if art.body.trim().is_empty() {
        return Err("the SVG has no shapes".to_owned());
    }
    resvg::usvg::Tree::from_str(&art.standalone(), &resvg::usvg::Options::default())
        .map_err(|error| format!("the SVG does not parse: {error}"))?;
    Ok(Loaded::Art(art))
}

fn raster(bytes: &[u8]) -> Result<Loaded, String> {
    let image =
        Pixmap::decode_png(bytes).map_err(|error| format!("the PNG does not decode: {error}"))?;
    let longest = image.width().max(image.height());
    let image = if longest > MAX_IMAGE_PX {
        #[allow(clippy::cast_precision_loss)] // pixel counts
        let scale = MAX_IMAGE_PX as f32 / longest as f32;
        let side = |px: u32| ((px * MAX_IMAGE_PX).div_ceil(longest)).max(1);
        let mut small = Pixmap::new(side(image.width()), side(image.height()))
            .ok_or("the PNG cannot be shrunk")?;
        small.draw_pixmap(
            0,
            0,
            image.as_ref(),
            &PixmapPaint {
                quality: FilterQuality::Bicubic,
                ..PixmapPaint::default()
            },
            Transform::from_scale(scale, scale),
            None,
        );
        small
    } else {
        image
    };
    let png = image
        .encode_png()
        .map_err(|error| format!("the PNG does not encode: {error}"))?;
    Ok(Loaded::Image(format!(
        "data:image/png;base64,{}",
        STANDARD.encode(png)
    )))
}

#[derive(Debug)]
enum Loaded {
    Art(Art),
    /// A `data:` URI, drawn in its own colours.
    Image(String),
}

impl Loaded {
    fn draw(&self, svg: &mut Svg, cx: f32, cy: f32, size: f32, color: Rgb) {
        match self {
            Loaded::Art(art) => art.draw(svg, cx, cy, size, color),
            Loaded::Image(uri) => svg.raw(&format!(
                r#"<image x="{}" y="{}" width="{}" height="{}" href="{uri}"/>"#,
                n(cx - size / 2.0),
                n(cy - size / 2.0),
                n(size),
                n(size)
            )),
        }
    }
}

/// An SVG's shapes, ready to tint: fills dropped, strokes `currentColor`, `fill="none"` kept.
#[derive(Debug)]
struct Art {
    body: String,
    origin: (f32, f32),
    size: (f32, f32),
}

impl Art {
    fn from(source: &str) -> Self {
        let view_box = attribute(source, "viewBox").unwrap_or("0 0 64 64");
        let numbers: Vec<f32> = view_box
            .split([' ', ','])
            .filter_map(|part| part.parse().ok())
            .collect();
        let (origin, size) = match numbers[..] {
            [x, y, w, h] if w > 0.0 && h > 0.0 => ((x, y), (w, h)),
            _ => ((0.0, 0.0), (64.0, 64.0)),
        };
        let open = source.find("<svg").map_or(0, |at| at + 4);
        let start = source[open..].find('>').map_or(open, |at| open + at + 1);
        let end = source.rfind("</svg>").unwrap_or(source.len()).max(start);
        let mut body = strip_comments(&source[start..end]);
        for tag in ["style", "image", "script"] {
            body = strip_element(&body, tag);
        }
        for name in ["class", "style"] {
            body = rewrite_attribute(&body, name, |_| None);
        }
        body = rewrite_attribute(&body, "fill", |value| (value == "none").then_some("none"));
        body = rewrite_attribute(&body, "stroke", |value| {
            Some(if value == "none" {
                "none"
            } else {
                "currentColor"
            })
        });
        Self { body, origin, size }
    }

    /// The top-left corner and the scale that fit the art inside a `size` square at `(cx, cy)`.
    fn placed(&self, cx: f32, cy: f32, size: f32) -> (f32, f32, f32) {
        let scale = size / self.size.0.max(self.size.1);
        let x = cx - (self.origin.0 + self.size.0 / 2.0) * scale;
        let y = cy - (self.origin.1 + self.size.1 / 2.0) * scale;
        (x, y, scale)
    }

    fn draw(&self, svg: &mut Svg, cx: f32, cy: f32, size: f32, color: Rgb) {
        let (x, y, scale) = self.placed(cx, cy, size);
        svg.raw(&format!(
            r#"<g transform="translate({} {}) scale({scale})" fill="{color}" color="{color}">{}</g>"#,
            n(x),
            n(y),
            self.body
        ));
    }

    fn standalone(&self) -> String {
        format!(
            r#"<svg xmlns="http://www.w3.org/2000/svg" xmlns:xlink="http://www.w3.org/1999/xlink" viewBox="{} {} {} {}">{}</svg>"#,
            self.origin.0, self.origin.1, self.size.0, self.size.1, self.body
        )
    }
}

fn attribute<'s>(source: &'s str, name: &str) -> Option<&'s str> {
    let key = format!("{name}=\"");
    let from = source.find(&key)? + key.len();
    let to = source[from..].find('"')? + from;
    Some(&source[from..to])
}

/// Rewrites every ` name="…"` to `keep(value)`, or drops it where that is `None`.
fn rewrite_attribute(body: &str, name: &str, keep: impl Fn(&str) -> Option<&str>) -> String {
    let key = format!("{name}=\"");
    let mut out = String::with_capacity(body.len());
    let mut rest = body;
    while let Some(at) = find_attribute(rest, &key) {
        out.push_str(&rest[..at]);
        let after = &rest[at + 1 + key.len()..];
        let Some(end) = after.find('"') else {
            rest = "";
            break;
        };
        if let Some(value) = keep(&after[..end]) {
            out.push_str(&format!(" {name}=\"{value}\""));
        }
        rest = &after[end + 1..];
    }
    out.push_str(rest);
    out
}

/// The offset of the whitespace before `key`, which must open an attribute.
fn find_attribute(text: &str, key: &str) -> Option<usize> {
    let mut from = 0;
    while let Some(found) = text[from..].find(key) {
        let at = from + found;
        if at > 0 && text.as_bytes()[at - 1].is_ascii_whitespace() {
            return Some(at - 1);
        }
        from = at + key.len();
    }
    None
}

fn strip_element(body: &str, tag: &str) -> String {
    let (open, close) = (format!("<{tag}"), format!("</{tag}>"));
    let mut out = String::with_capacity(body.len());
    let mut rest = body;
    while let Some(at) = rest.find(&open) {
        out.push_str(&rest[..at]);
        let tail = &rest[at..];
        let Some(head_end) = tail.find('>') else {
            rest = "";
            break;
        };
        rest = if tail[..head_end].ends_with('/') {
            &tail[head_end + 1..]
        } else {
            tail.find(&close)
                .map_or("", |end| &tail[end + close.len()..])
        };
    }
    out.push_str(rest);
    out
}

fn strip_comments(body: &str) -> String {
    let mut out = String::with_capacity(body.len());
    let mut rest = body;
    while let Some(at) = rest.find("<!--") {
        out.push_str(&rest[..at]);
        rest = rest[at..]
            .find("-->")
            .map_or("", |end| &rest[at + end + 3..]);
    }
    out.push_str(rest);
    out
}

#[cfg(test)]
pub(super) mod tests {
    use super::*;
    use crate::style::Rgb;

    /// A scratch folder that is removed when dropped.
    pub(in crate::render) struct Scratch(pub PathBuf);

    impl Scratch {
        pub fn new(name: &str) -> Self {
            let dir = std::env::temp_dir()
                .join(format!("sc-streamdeck-icon-{name}-{}", std::process::id()));
            std::fs::create_dir_all(&dir).expect("creating a scratch folder");
            Self(dir)
        }

        pub fn write(&self, relative: &str, bytes: &[u8]) -> PathBuf {
            let path = self.0.join(relative);
            std::fs::create_dir_all(path.parent().expect("a parent")).expect("creating folders");
            std::fs::write(&path, bytes).expect("writing a scratch file");
            path
        }
    }

    impl Drop for Scratch {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.0);
        }
    }

    /// Loads `icon` from `bundle` ahead of drawing, as the plugin would from its own folder.
    pub(in crate::render) fn preload(icon: Icon, bundle: &Path) {
        if let Icon::Shipped(handle) | Icon::Custom(handle) = icon {
            let _ = loaded(handle, || Some(bundle.to_path_buf()));
        }
    }

    pub(in crate::render) fn drawn(icon: Icon, color: Rgb) -> String {
        let mut svg = Svg::new();
        icon.draw(&mut svg, 72.0, 72.0, 30.0, color);
        svg.finish().as_str().to_owned()
    }

    pub(in crate::render) fn red_png(width: u32, height: u32) -> Vec<u8> {
        let mut pixmap = Pixmap::new(width, height).expect("a pixmap");
        pixmap.fill(tiny_skia::Color::from_rgba8(220, 30, 40, 255));
        pixmap.encode_png().expect("encoding a PNG")
    }

    const SHIPPED: &str = "sc:11-hazard/radiation__Radiation";

    #[test]
    fn the_old_values_name_the_same_art() {
        for (text, hazard, index) in [
            ("visor", Hazard::Visor, 0),
            ("common", Hazard::Common, 1),
            ("ringed", Hazard::Ringed, 2),
            ("damage", Hazard::Damage, 3),
            ("suit", Hazard::Suit, 4),
            ("skull", Hazard::Skull, 5),
        ] {
            assert_eq!(Icon::parse(text), Some(Icon::Builtin(hazard)));
            assert!(std::ptr::eq(hazard.art(), &BUILTIN[index]));
        }
        assert_eq!(Icon::parse("none"), Some(Icon::None));
        assert_eq!(Icon::read(None), Icon::DEFAULT);
    }

    #[test]
    fn every_builtin_parses_out_of_its_source() {
        for art in BUILTIN.iter() {
            assert!(art.body.contains("<path"), "{art:?} has shapes");
            assert!(!art.body.contains("fill=\"#"), "{art:?} keeps a fill");
            assert!(!art.body.contains("<style"), "{art:?} keeps its stylesheet");
            assert!(art.size.0 > 0.0 && art.size.1 > 0.0);
        }
    }

    #[test]
    fn shipped_and_file_values_parse_and_intern() {
        let shipped = Icon::parse(SHIPPED).expect("a catalogue id");
        assert!(matches!(shipped, Icon::Shipped(_)));
        assert_eq!(Icon::parse(SHIPPED), Some(shipped), "one handle per value");
        assert!(matches!(
            Icon::parse(r"file:C:\Users\me\icon.png"),
            Some(Icon::Custom(_))
        ));
        assert_ne!(
            Icon::parse("file:/a.svg"),
            Icon::parse("file:/b.svg"),
            "two files are two icons"
        );
        for refused in [
            "sc:",
            "sc:noslash",
            "sc:../etc/passwd",
            "sc:a/../b",
            "sc:a/b/c",
            "file:",
            "file:  ",
            "skulls",
        ] {
            assert_eq!(Icon::parse(refused), None, "{refused}");
        }
    }

    #[test]
    fn an_unknown_value_draws_the_default_and_is_reported_once() {
        let value = "definitely-not-an-icon";
        assert_eq!(Icon::read(Some(value)), Icon::DEFAULT);
        assert_eq!(Icon::read(Some(value)), Icon::DEFAULT);
        assert!(REGISTRY.lock().reported.contains(value));
    }

    #[test]
    fn a_shipped_icon_draws_its_shapes_in_the_zone_colour() {
        let bundle = Scratch::new("shipped");
        let source = SOURCES[0];
        bundle.write(
            "imgs/icons/11-hazard/radiation__Radiation.svg",
            source.as_bytes(),
        );
        let icon = Icon::parse(SHIPPED).expect("a catalogue id");
        preload(icon, &bundle.0);
        let colour = Rgb(0x12, 0x34, 0x56);
        let svg = drawn(icon, colour);
        assert!(svg.contains("<path"), "{svg}");
        assert!(svg.contains(&format!("fill=\"{colour}\"")), "{svg}");
        assert_eq!(svg, drawn(Icon::Builtin(Hazard::Visor), colour));
    }

    #[test]
    fn a_custom_svg_is_tinted_and_keeps_its_outlines() {
        let dir = Scratch::new("custom-svg");
        let path = dir.write(
            "mine.svg",
            br##"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 20 10"><rect fill="#00ff00" width="20" height="10"/><circle fill="none" stroke="#ffffff" r="4"/></svg>"##,
        );
        let icon = Icon::parse(&format!("file:{}", path.display())).expect("a file value");
        let colour = Rgb(0xff, 0x41, 0x36);
        let svg = drawn(icon, colour);
        assert!(svg.contains("<rect width=\"20\""), "{svg}");
        assert!(!svg.contains("#00ff00"), "{svg}");
        assert!(
            svg.contains("<circle fill=\"none\" stroke=\"currentColor\""),
            "{svg}"
        );
        assert!(svg.contains(&format!("color=\"{colour}\"")), "{svg}");
    }

    #[test]
    fn a_custom_png_is_embedded_untinted_and_shrunk() {
        let dir = Scratch::new("custom-png");
        let path = dir.write("mine.PNG", &red_png(400, 200));
        let icon = Icon::parse(&format!("file:{}", path.display())).expect("a file value");
        let svg = drawn(icon, Rgb(0xff, 0x41, 0x36));
        assert!(
            svg.contains(
                r#"<image x="57" y="57" width="30" height="30" href="data:image/png;base64,"#
            ),
            "{svg}"
        );
        assert!(!svg.contains("#ff4136"), "a PNG keeps its own colours");
        let image = loaded(handle_of(icon), || None);
        let Some(Loaded::Image(uri)) = image.as_deref() else {
            panic!("a PNG loads as an image");
        };
        let png = STANDARD
            .decode(uri.trim_start_matches("data:image/png;base64,"))
            .expect("base64");
        let small = Pixmap::decode_png(&png).expect("a PNG");
        assert_eq!((small.width(), small.height()), (96, 48));
        let mut key = Svg::new();
        icon.draw(&mut key, 72.0, 72.0, 30.0, Rgb(0xff, 0x41, 0x36));
        let pixels = key.finish().rasterise(None).expect("the key renders");
        let centre = pixels.pixel(72, 72).expect("a pixel");
        assert_eq!(
            (centre.red(), centre.green(), centre.blue()),
            (220, 30, 40),
            "the PNG is drawn in its own colours"
        );
    }

    fn handle_of(icon: Icon) -> Handle {
        match icon {
            Icon::Shipped(handle) | Icon::Custom(handle) => handle,
            _ => panic!("{icon:?} has no handle"),
        }
    }

    #[test]
    fn a_missing_or_broken_file_draws_the_default() {
        let dir = Scratch::new("broken");
        let broken = dir.write("broken.svg", b"<svg><path d=");
        let text = dir.write("notes.txt", b"hello");
        let colour = Rgb(1, 2, 3);
        let default = drawn(Icon::DEFAULT, colour);
        for value in [
            "file:/definitely/not/here.svg".to_owned(),
            format!("file:{}", broken.display()),
            format!("file:{}", text.display()),
            "file:../outside.png".to_owned(),
        ] {
            let icon = Icon::parse(&value).expect("a file value");
            assert_eq!(drawn(icon, colour), default, "{value}");
            assert!(REGISTRY.lock().reported.contains(value.as_str()), "{value}");
        }
    }

    #[test]
    fn the_art_fits_inside_its_square_whatever_its_shape() {
        for view_box in ["0 0 64 64", "10 -5 200 40", "0 0 12 300"] {
            let art = Art::from(&format!(
                r#"<svg viewBox="{view_box}"><path d="M0 0"/></svg>"#
            ));
            let (x, y, scale) = art.placed(50.0, 60.0, 20.0);
            let left = x + art.origin.0 * scale;
            let top = y + art.origin.1 * scale;
            let (right, bottom) = (left + art.size.0 * scale, top + art.size.1 * scale);
            assert!(left >= 40.0 - 1e-3 && right <= 60.0 + 1e-3, "{view_box}");
            assert!(top >= 50.0 - 1e-3 && bottom <= 70.0 + 1e-3, "{view_box}");
            assert!((right - left).max(bottom - top) > 20.0 - 1e-3, "{view_box}");
        }
    }
}
