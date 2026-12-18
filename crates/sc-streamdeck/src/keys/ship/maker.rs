//! Optional ship makers' logos, loaded at runtime if the user supplies CIG icons locally.
//!
//! No CIG maker logos are bundled in this repository (see `LICENSE` Section 3).
//! When local icon files exist under `<plugin_dir>/imgs/icons/11-makers/` or
//! `<plugin_dir>/sc-icons/11-makers/`, they are loaded automatically; otherwise `logo()` returns
//! `None` and the dial falls back to the maker's text code.

use std::path::PathBuf;
use std::sync::LazyLock;

use crate::render::svg::{n, Svg};
use crate::style::Rgb;

const MAKER_FILES: &[(&str, &str)] = &[
    ("AEGS", "aegs__icon_brand_aegis.svg"),
    ("ANVL", "anvl__icon_brand_anvil.svg"),
    ("XNAA", "xnaa__icon_brand_aopoa.svg"),
    ("ARGO", "argo__icon_brand_argo.svg"),
    ("BANU", "banu__icon_brand_banu.svg"),
    ("CNOU", "cnou__icon_brand_consolidated_outland.svg"),
    ("CRUS", "crus__icon_brand_crusader.svg"),
    ("DRAK", "drak__icon_brand_drake.svg"),
    ("ESPR", "espr__logo_esperia_a.svg"),
    ("GAMA", "gama__icon_brand_gatac.svg"),
    ("GRIN", "grin__icon_brand_grey_cat.svg"),
    ("KRIG", "krig__icon_brand_kruger.svg"),
    ("MRAI", "mrai__icon_brand_mirai.svg"),
    ("MISC", "misc__icon_brand_misc.svg"),
    ("ORIG", "orig__icon_brand_origin.svg"),
    ("RSI", "rsi__icon_brand_rsi.svg"),
    ("TMBL", "tmbl__icon_brand_tumbril.svg"),
];

const FILL: &str = r##"fill="#"##;

/// One maker's logo: its cropped view box and its shapes.
pub struct Logo {
    view: (f32, f32, f32, f32),
    body: String,
    tinted: String,
}

impl Logo {
    /// Width over height of the logo's view box.
    #[must_use]
    pub fn aspect(&self) -> f32 {
        self.view.2 / self.view.3
    }

    fn parse(source: &str) -> Option<Self> {
        let start = source.find("<svg")?;
        let tag_end = start + source[start..].find('>')?;
        let end = source.rfind("</svg>")?;
        let tag = &source[start..tag_end];
        let view = tag.split("viewBox=\"").nth(1)?.split('"').next()?;
        let mut numbers = view.split_whitespace().map(|v| v.parse::<f32>().ok());
        let view = (
            numbers.next()??,
            numbers.next()??,
            numbers.next()??,
            numbers.next()??,
        );
        if view.2 <= 0.0 || view.3 <= 0.0 {
            return None;
        }
        let body = strip_ids(&source[tag_end + 1..end].replace("\r\n", "\n"));
        let tinted = tint(&body);
        Some(Self { view, body, tinted })
    }
}

fn strip_ids(body: &str) -> String {
    let mut out = String::with_capacity(body.len());
    let mut rest = body;
    while let Some(at) = rest.find(" id=\"") {
        out.push_str(&rest[..at]);
        let value = &rest[at + 5..];
        rest = value.find('"').map_or("", |close| &value[close + 1..]);
    }
    out.push_str(rest);
    let mut from = 0;
    while let Some(found) = out[from..].find("<g>") {
        let open = from + found;
        let after = open + 3;
        match out[after..].find("</g>") {
            Some(close) if out[after..after + close].trim().is_empty() => {
                out.replace_range(open..after + close + 4, "");
            }
            _ => from = after,
        }
    }
    out
}

fn tint(body: &str) -> String {
    let mut out = String::with_capacity(body.len());
    let mut rest = body;
    while let Some(at) = rest.find(FILL) {
        out.push_str(&rest[..at]);
        out.push_str(r#"fill="currentColor""#);
        let value = &rest[at + FILL.len()..];
        rest = value.find('"').map_or("", |close| &value[close + 1..]);
    }
    out.push_str(rest);
    out
}

fn maker_dirs() -> Vec<PathBuf> {
    let mut dirs = Vec::new();
    if let Ok(exe) = std::env::current_exe() {
        if let Some(dir) = exe.parent() {
            dirs.push(dir.join("imgs").join("icons").join("11-makers"));
            dirs.push(dir.join("sc-icons").join("11-makers"));
        }
    }
    if let Ok(cwd) = std::env::current_dir() {
        dirs.push(cwd.join("imgs").join("icons").join("11-makers"));
        dirs.push(cwd.join("sc-icons").join("11-makers"));
    }
    dirs
}

static LOGOS: LazyLock<Vec<(&'static str, Logo)>> = LazyLock::new(|| {
    let dirs = maker_dirs();
    MAKER_FILES
        .iter()
        .filter_map(|(code, file)| {
            let source = dirs
                .iter()
                .find_map(|dir| std::fs::read_to_string(dir.join(file)).ok())?;
            Logo::parse(&source).map(|logo| (*code, logo))
        })
        .collect()
});

/// The logo of the maker with this code, if locally installed.
#[must_use]
pub fn logo(code: &str) -> Option<&'static Logo> {
    LOGOS
        .iter()
        .find(|(known, _)| *known == code)
        .map(|(_, logo)| logo)
}

/// How a logo is coloured.
#[derive(Clone, Copy)]
pub enum Paint {
    Tint(Rgb),
    /// The source's colours; paths without one take `unfilled`.
    Brand {
        unfilled: Rgb,
    },
}

/// Draws the logo contained and centred in the box `(x, y, w, h)`.
pub fn draw(svg: &mut Svg, logo: &Logo, (x, y, w, h): (f32, f32, f32, f32), paint: Paint) {
    let (vx, vy, vw, vh) = logo.view;
    let nested = format!(
        r#"<svg x="{}" y="{}" width="{}" height="{}" viewBox="{} {} {} {}" preserveAspectRatio="xMidYMid meet""#,
        n(x),
        n(y),
        n(w),
        n(h),
        n(vx),
        n(vy),
        n(vw),
        n(vh)
    );
    match paint {
        Paint::Tint(color) => {
            svg.raw(&format!(
                r#"<g color="{color}">{nested} fill="currentColor">"#
            ));
            svg.raw(&logo.tinted);
            svg.raw("</svg></g>");
        }
        Paint::Brand { unfilled } => {
            svg.raw(&format!(r#"{nested} fill="{unfilled}">"#));
            svg.raw(&logo.body);
            svg.raw("</svg>");
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const MARK: Rgb = Rgb(1, 2, 3);
    const SAMPLE_SVG: &str = r##"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 128 64"><path id="p1" fill="#ff0000" d="M0 0 H128 V64 H0 Z"/><g></g></svg>"##;

    #[test]
    fn an_unknown_code_has_none() {
        assert!(logo("ZZZZ").is_none());
        assert!(logo("").is_none());
    }

    #[test]
    fn parsed_logo_strips_ids_and_tints_fills() {
        let parsed = Logo::parse(SAMPLE_SVG).expect("parses");
        assert!((parsed.aspect() - 2.0).abs() < 0.01);
        assert!(!parsed.body.contains(" id=\""));
        assert!(!parsed.body.contains("<g></g>"));
        assert!(!parsed.tinted.contains(FILL));
        assert!(parsed.tinted.contains(r#"fill="currentColor""#));

        let mut svg = Svg::new();
        draw(
            &mut svg,
            &parsed,
            (0.0, 0.0, 100.0, 100.0),
            Paint::Tint(MARK),
        );
        let rendered = svg.finish().as_str().to_owned();
        assert!(rendered.contains(r##"color="#010203""##));
    }

    #[test]
    fn brand_paint_preserves_fills() {
        let parsed = Logo::parse(SAMPLE_SVG).expect("parses");
        let mut svg = Svg::new();
        draw(
            &mut svg,
            &parsed,
            (0.0, 0.0, 100.0, 100.0),
            Paint::Brand { unfilled: MARK },
        );
        let rendered = svg.finish().as_str().to_owned();
        assert!(rendered.contains(FILL));
        assert!(rendered.contains(r##"fill="#010203""##));
    }
}
