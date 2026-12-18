//! The one label size scale every key face shares.

use std::cell::Cell;

use serde_json::Value as Json;

use super::fit::{self, Slot};
use super::gauge::{keys, TextSize};
use super::svg::{n, Anchor, Svg, BEZEL, SIZE};
use crate::style::{self, Rgb};

/// Capital height as a share of the font size.
const CAP: f32 = 0.74;

/// Nominal and minimum size of the common faces' Auto label.
pub const STANDARD: (f32, f32) = (32.0, 14.0);

/// An explicit size takes the shared scale at `width`; Auto keeps the face's own `auto` slot.
#[must_use]
pub fn slot(size: TextSize, auto: Slot, width: f32) -> Slot {
    let (nominal, min) = match size {
        TextSize::Auto => return auto,
        TextSize::Small => (16.0, 11.0),
        TextSize::Medium => (20.0, 12.0),
        TextSize::Large => (26.0, 13.0),
        TextSize::Huge => STANDARD,
    };
    Slot::new(width, nominal, min)
}

/// The common faces' Auto slot at `width`.
#[must_use]
pub const fn standard(width: f32) -> Slot {
    Slot::new(width, STANDARD.0, STANDARD.1)
}

/// The standard label spot's left edge; a label there is drawn left-anchored.
pub const SPOT_X: f32 = BEZEL + 8.0;

/// The width a label at the standard spot fits to.
pub const SPOT_WIDTH: f32 = SIZE - 2.0 * SPOT_X;

/// Where a label centred on the spot's row is anchored.
pub const CENTRE: f32 = SIZE / 2.0;

/// The standard label spot's baseline for a label drawn at `size` px: its capitals touch the top.
#[must_use]
pub fn spot_baseline(size: f32) -> f32 {
    SPOT_X + size * CAP
}

/// The default label of every face that has one: top edge, standard size at Auto.
#[derive(Clone, Debug, PartialEq)]
pub struct Spot {
    pub text: String,
    pub size: f32,
    pub baseline: f32,
}

impl Spot {
    /// `text` fitted to the standard spot in the label size `size`, Auto being [`STANDARD`].
    #[must_use]
    pub fn fit(text: &str, size: TextSize) -> Self {
        Self::fit_in(text, size, SPOT_WIDTH)
    }

    /// As [`Spot::fit_in`], set on `baseline`: the row it shares with content to its right.
    #[must_use]
    pub fn fit_on(text: &str, size: TextSize, width: f32, baseline: f32) -> Self {
        Self {
            baseline,
            ..Self::fit_in(text, size, width)
        }
    }

    /// As [`Spot::fit`], narrowed to `width` for a face with content beside its label.
    #[must_use]
    pub fn fit_in(text: &str, size: TextSize, width: f32) -> Self {
        let fitted = fit::fit(text, slot(size, standard(width), width));
        Self {
            baseline: spot_baseline(fitted.size),
            text: fitted.text,
            size: fitted.size,
        }
    }

    /// Draws the label at the spot.
    pub fn draw(&self, svg: &mut Svg, colour: Rgb, halo: Option<Rgb>) {
        self.draw_at(svg, (SPOT_X, Anchor::Start), colour, halo);
    }

    /// Draws the label on the spot's row, centred on the key.
    pub fn draw_centred(&self, svg: &mut Svg, colour: Rgb, halo: Option<Rgb>) {
        self.draw_at(svg, (CENTRE, Anchor::Middle), colour, halo);
    }

    /// Draws the label on the spot's row, anchored at `at` instead of the spot's left edge.
    pub fn draw_at(&self, svg: &mut Svg, at: (f32, Anchor), colour: Rgb, halo: Option<Rgb>) {
        svg.text(
            at.0,
            self.baseline,
            self.size,
            colour,
            at.1,
            &self.text,
            halo,
        );
    }
}

/// A label on the row of a tag: centred on the key, or in the free span when that would shrink it.
#[derive(Clone, Debug, PartialEq)]
pub struct Beside {
    pub spot: Spot,
    pub x: f32,
}

impl Beside {
    /// `text` fitted on `baseline`, reaching no further right than `right`.
    #[must_use]
    pub fn fit(text: &str, size: TextSize, right: f32, baseline: f32) -> Self {
        let centred = (2.0 * (right - CENTRE)).clamp(0.0, SPOT_WIDTH);
        let on_key = Spot::fit_on(text, size, centred, baseline);
        let free = Spot::fit_on(text, size, (right - SPOT_X).max(0.0), baseline);
        if on_key.size < free.size || on_key.text != free.text {
            Self {
                spot: free,
                x: (SPOT_X + right) / 2.0,
            }
        } else {
            Self {
                spot: on_key,
                x: CENTRE,
            }
        }
    }

    /// Draws the label centred on its `x`.
    pub fn draw(&self, svg: &mut Svg, colour: Rgb, halo: Option<Rgb>) {
        self.spot
            .draw_at(svg, (self.x, Anchor::Middle), colour, halo);
    }
}

/// The key's label size setting; unset or unknown is Auto.
#[must_use]
pub fn setting(settings: &Json) -> TextSize {
    style::text(settings, keys::LABEL_SIZE)
        .and_then(TextSize::parse)
        .unwrap_or(TextSize::Auto)
}

/// Fits a designed key's body below a label grown past Auto; with nothing grown it writes nothing.
#[derive(Debug)]
pub struct Room {
    pub baseline: f32,
    open: Option<String>,
    body: Cell<bool>,
}

impl Room {
    /// Room below `text` at the standard spot for a body laid out under a header at `anchor`.
    #[must_use]
    pub fn below_spot(text: &str, size: TextSize, anchor: f32) -> Self {
        Self::grown(anchor, Spot::fit(text, size).baseline - anchor)
    }

    /// Room for a label whose baseline sits `extra` below `anchor`.
    #[must_use]
    pub fn grown(anchor: f32, extra: f32) -> Self {
        Self::above(anchor, extra, SIZE)
    }

    /// As [`Room::grown`], with the body's lowest point held at `bottom`.
    #[must_use]
    pub fn above(anchor: f32, extra: f32, bottom: f32) -> Self {
        let open = (extra > 0.0).then(|| {
            let k = (bottom - anchor - extra) / (bottom - anchor);
            format!(
                r#"<g transform="matrix({k:.4} 0 0 {k:.4} {} {})">"#,
                n(SIZE / 2.0 * (1.0 - k)),
                n(anchor + extra - anchor * k)
            )
        });
        Self {
            baseline: anchor + extra,
            open,
            body: Cell::new(false),
        }
    }

    /// Draws header content; whatever is drawn after it, up to [`Room::end`], is the body.
    pub fn header(&self, svg: &mut Svg, draw: impl FnOnce(&mut Svg)) {
        self.end(svg);
        draw(svg);
        if let Some(open) = &self.open {
            svg.raw(open);
            self.body.set(true);
        }
    }

    /// Ends the body.
    pub fn end(&self, svg: &mut Svg) {
        if self.body.replace(false) {
            svg.raw("</g>");
        }
    }
}

/// Every `<text>` in an SVG document as (content without markup, baseline, font size); test support.
#[cfg(test)]
pub fn texts(document: &str) -> Vec<(String, f32, f32)> {
    let number = |chunk: &str, name: &str| -> f32 {
        let start = chunk.find(name).expect("the attribute is drawn") + name.len();
        let rest = &chunk[start..];
        rest[..rest.find('"').expect("closed")]
            .parse()
            .expect("a number")
    };
    document
        .split("<text")
        .skip(1)
        .map(|chunk| {
            let chunk = &chunk[..chunk.find("</text>").expect("closed")];
            let mut content = String::new();
            let mut in_tag = false;
            for ch in chunk[chunk.find('>').expect("an open tag") + 1..].chars() {
                match ch {
                    '<' => in_tag = true,
                    '>' => in_tag = false,
                    _ if !in_tag => content.push(ch),
                    _ => {}
                }
            }
            (
                content,
                number(chunk, " y=\""),
                number(chunk, "font-size=\""),
            )
        })
        .collect()
}

/// Every `<text>` as [`texts`] reads it, its groups' vertical scale and offset applied; test support.
#[cfg(test)]
pub fn placed(document: &str) -> Vec<(String, f32, f32)> {
    let mut stack: Vec<(f32, f32)> = vec![(1.0, 0.0)];
    let mut out = Vec::new();
    let mut rest = document;
    loop {
        let next = ["<g ", "<g>", "</g>", "<text"]
            .iter()
            .filter_map(|tag| rest.find(tag).map(|at| (at, *tag)))
            .min_by_key(|(at, _)| *at);
        let Some((at, tag)) = next else { break };
        let here = &rest[at..];
        let (scale, offset) = *stack.last().expect("the root");
        match tag {
            "</g>" => {
                stack.pop();
            }
            "<text" => {
                let end = here.find("</text>").expect("closed") + 7;
                for (content, baseline, size) in texts(&here[..end]) {
                    out.push((content, scale * baseline + offset, scale * size));
                }
            }
            _ => {
                let open = &here[..here.find('>').expect("closed")];
                let (k, f) = open.find("matrix(").map_or((1.0, 0.0), |start| {
                    let body = &open[start + 7..];
                    let terms: Vec<f32> = body[..body.find(')').expect("closed")]
                        .split([' ', ','])
                        .filter(|term| !term.is_empty())
                        .map(|term| term.parse().expect("a number"))
                        .collect();
                    (terms[3], terms[5])
                });
                stack.push((scale * k, scale * f + offset));
            }
        }
        rest = &rest[at + tag.len()..];
    }
    out
}

/// The drawn font size of the text `label`; test support.
#[cfg(test)]
pub fn size_of(document: &str, label: &str) -> f32 {
    placed(document)
        .into_iter()
        .find(|(content, ..)| content == label)
        .map(|(_, _, size)| size)
        .unwrap_or_else(|| panic!("{label} is drawn in {document}"))
}

/// Asserts the text `label` stays on the key and clears every text drawn below it; test support.
#[cfg(test)]
pub fn assert_clear(document: &str, label: &str) {
    let drawn = placed(document);
    let (_, baseline, size) = drawn
        .iter()
        .find(|(content, ..)| content == label)
        .unwrap_or_else(|| panic!("{label} is drawn in {document}"));
    let label_box = cap_box(*baseline, *size);
    assert!(label_box.0 >= 0.0, "{label} leaves the top");
    for (content, at, drawn_size) in &drawn {
        assert!(*at <= SIZE, "{content} at {at} leaves the bottom");
        if *at > baseline + 1.0 {
            assert!(
                !overlaps(label_box, cap_box(*at, *drawn_size)),
                "{content} at {at} meets {label} at {baseline}"
            );
        }
    }
}

/// The capitals' vertical extent of a text drawn at `baseline` in `size`; test support.
#[cfg(test)]
pub fn cap_box(baseline: f32, size: f32) -> (f32, f32) {
    (baseline - size * CAP, baseline)
}

/// Whether two vertical extents share any height; test support.
#[cfg(test)]
pub fn overlaps(a: (f32, f32), b: (f32, f32)) -> bool {
    a.0 < b.1 && b.0 < a.1
}

/// The baseline and size of `label`, asserted to start at the standard spot; test support.
#[cfg(test)]
pub fn at_spot(document: &str, label: &str) -> (f32, f32) {
    on_row(document, label, SPOT_X, "start")
}

/// The baseline and size of `label`, asserted to be centred on the key; test support.
#[cfg(test)]
pub fn at_centre(document: &str, label: &str) -> (f32, f32) {
    on_row(document, label, CENTRE, "middle")
}

#[cfg(test)]
fn on_row(document: &str, label: &str, x: f32, anchor: &str) -> (f32, f32) {
    let tag = document
        .split("<text")
        .find(|chunk| chunk.contains(&format!(">{label}</text>")))
        .unwrap_or_else(|| panic!("{label} is drawn in {document}"));
    assert!(
        tag.starts_with(&format!(r#" x="{}""#, n(x)))
            && tag.contains(&format!(r#"text-anchor="{anchor}""#)),
        "{label} is not at x {x}, anchored {anchor}: {tag}"
    );
    placed(document)
        .into_iter()
        .find(|(content, ..)| content == label)
        .map(|(_, baseline, size)| (baseline, size))
        .expect("drawn")
}

/// The left and right edges of the text `label` as drawn; test support.
#[cfg(test)]
pub fn span(document: &str, label: &str) -> (f32, f32) {
    let tag = document
        .split("<text")
        .find(|chunk| chunk.contains(&format!(">{label}</text>")))
        .unwrap_or_else(|| panic!("{label} is drawn in {document}"));
    let number = |name: &str| -> f32 {
        let start = tag.find(name).expect("the attribute is drawn") + name.len();
        let rest = &tag[start..];
        rest[..rest.find('"').expect("closed")]
            .parse()
            .expect("a number")
    };
    let (x, size) = (number(" x=\""), number("font-size=\""));
    let width = super::font::Face::Condensed.width(label, size);
    if tag.contains(r#"text-anchor="middle""#) {
        (x - width / 2.0, x + width / 2.0)
    } else if tag.contains(r#"text-anchor="end""#) {
        (x - width, x)
    } else {
        (x, x + width)
    }
}

/// Asserts the Auto label `label` is centred, at full size, between the spot and `right`; test support.
#[cfg(test)]
pub fn assert_in_free_span(document: &str, label: &str, right: f32) {
    let (left, end) = span(document, label);
    assert!(
        left >= SPOT_X - 0.05 && end <= right + 0.05,
        "{label} spans {left}..{end}, past {SPOT_X}..{right}"
    );
    assert!(
        ((left + end) / 2.0 - (SPOT_X + right) / 2.0).abs() < 0.05,
        "{label} is not centred in {SPOT_X}..{right}"
    );
    let free = Spot::fit_in(label, TextSize::Auto, right - SPOT_X).size;
    let crowded = Spot::fit_in(label, TextSize::Auto, 2.0 * (right - CENTRE)).size;
    assert!(
        free > crowded,
        "{label} would not shrink centred on the key"
    );
    assert_eq!(size_of(document, label), free, "{label}'s size");
}

/// Asserts the text `label` is drawn at the standard spot in `size` px; test support.
#[cfg(test)]
pub fn assert_spot(document: &str, label: &str, size: f32) {
    assert_on_spot_row(at_spot(document, label), label, size);
}

/// Asserts the text `label` is drawn centred on the spot's row in `size` px; test support.
#[cfg(test)]
pub fn assert_centred(document: &str, label: &str, size: f32) {
    assert_on_spot_row(at_centre(document, label), label, size);
}

#[cfg(test)]
fn assert_on_spot_row((baseline, drawn): (f32, f32), label: &str, size: f32) {
    assert_eq!(drawn, size, "{label}'s size");
    assert!(
        (baseline - spot_baseline(size)).abs() < 0.06,
        "{label} sits on {baseline}, not the spot's {}",
        spot_baseline(size)
    );
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_scale_matches_the_spec() {
        let auto = Slot::new(1.0, 2.0, 1.0);
        for (size, nominal, min) in [
            (TextSize::Small, 16.0, 11.0),
            (TextSize::Medium, 20.0, 12.0),
            (TextSize::Large, 26.0, 13.0),
            (TextSize::Huge, 32.0, 14.0),
        ] {
            assert_eq!(
                slot(size, auto, 90.0),
                Slot::new(90.0, nominal, min),
                "{size:?}"
            );
        }
        assert_eq!(standard(120.0), Slot::new(120.0, 32.0, 14.0));
    }

    #[test]
    fn a_label_beside_a_tag_centres_on_the_key_only_while_that_keeps_its_size() {
        let short = Beside::fit("HDG", TextSize::Auto, 110.0, 30.0);
        assert_eq!((short.x, short.spot.size), (CENTRE, STANDARD.0));
        let long = Beside::fit("MISSION", TextSize::Auto, 96.0, 30.0);
        assert_eq!(long.x, (SPOT_X + 96.0) / 2.0);
        assert_eq!(
            long.spot,
            Spot::fit_on("MISSION", TextSize::Auto, 96.0 - SPOT_X, 30.0)
        );
        let open = Beside::fit("MISSION", TextSize::Auto, SIZE - SPOT_X, 30.0);
        assert_eq!((open.x, open.spot.size), (CENTRE, STANDARD.0));
    }

    #[test]
    fn auto_passes_the_faces_own_slot_through() {
        let own = Slot::new(100.0, 18.0, 10.0);
        assert_eq!(slot(TextSize::Auto, own, 40.0), own);
    }
}
