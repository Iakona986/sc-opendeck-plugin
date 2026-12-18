//! The NAV key: the Navigation dial's LOC view upright on a key, animated as the player moves.

use serde_json::Value as Json;

use crate::keys::encoder::{Effect, Gesture, Ignored};
use crate::keys::instruments::navigation::{NavDial, NavInput};
use crate::keys::places::{Fix, Move, Notice, PlaceView};
use crate::keys::quantum_drive::{draw_loop, line, quiet, sunk, Loop};
use crate::keys::KeyInstance;
use crate::outbound::{DrainClass, KeyUpdate};
use crate::render::fit::{fit_in, Slot};
use crate::render::font::Face as FontFace;
use crate::render::svg::{n, Anchor, Svg};
use crate::render::{art, Layer};
use crate::style::{self, Face, FaceKind, Rgb, Role, Shade, Theme};
use crate::tick::RenderContext;

pub mod keys {
    pub const ANIMATE: &str = "nk_animate";
    pub const FRAME: &str = "nk_frame";
    pub const COLOR: &str = "nk_color";
}

const LEFT: f32 = 16.0;
const RIGHT: f32 = 128.0;
const MID: f32 = 72.0;
const HEAD_LEFT: f32 = 20.0;
const HEAD_RIGHT: f32 = 124.0;
const HEAD_BASELINE: f32 = 34.0;
/// Parent, tags and the header: never drawn smaller than this.
const SMALL: f32 = 18.0;
const NAME: f32 = 34.0;
const NAME_TWO_LINES: f32 = 24.0;
const NAME_MIN: f32 = 16.0;
const PARENT_BASELINE: f32 = 56.0;
const PARENT_MIDDLE: f32 = 50.0;
const NAME_MIDDLE: f32 = 84.0;
const UNDER_BASELINE: f32 = 106.0;
const DOTS_Y: f32 = 119.0;
const BANNER_TOP: f32 = 59.0;
const BANNER_HEIGHT: f32 = 53.0;
const DOT_GAP: f32 = 12.0;
/// Moving words stay inside the frame and below the header.
const INSIDE: f32 = 14.0;
const DOT: f32 = 2.75;
const DEEPEST_DOT: f32 = 4.5;
/// UPDATING blinks on and off this many ticks each.
const BLINK_TICKS: u64 = 7;
/// A move plays this many ticks (13.3 Hz); the dial's ENTERED notice then takes over.
pub const MOVE_TICKS: u64 = 10;

#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct NavKeyStyle {
    pub animate: bool,
    pub frame: bool,
    pub color: Rgb,
    pub font: FontFace,
}

impl NavKeyStyle {
    #[must_use]
    pub fn from_settings(settings: &Json) -> Self {
        use crate::render::gauge::keys as gauge_keys;
        Self {
            animate: style::flag(settings, keys::ANIMATE, true),
            frame: style::flag(settings, keys::FRAME, true),
            color: style::color(settings, keys::COLOR, Shade::Role(Role::Accent)),
            font: style::text(settings, gauge_keys::VALUE_FONT)
                .and_then(FontFace::parse)
                .unwrap_or(FontFace::Condensed),
        }
    }
}

/// A press zooms one level out, wrapping past the top; a hold returns to the deepest place.
pub fn apply(
    state: &mut NavDial,
    gesture: Gesture,
    _settings: &Json,
    input: &NavInput<'_>,
) -> Effect {
    let before = *state;
    match gesture {
        Gesture::Release | Gesture::Tap => state.zoom_out_wrapping(input.places.chain.len()),
        Gesture::Hold | Gesture::LongTouch => *state = NavDial::default(),
        Gesture::Press | Gesture::Rotate(_) => {}
    }
    if *state == before {
        Effect::Ignored(Ignored::NoMovement)
    } else {
        Effect::Moved
    }
}

/// Which way the player moved: into a place, back out to a parent, or somewhere else.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Way {
    In,
    Out,
    Across,
}

impl Way {
    #[must_use]
    pub fn of(from: &[String], to: &[String]) -> Self {
        if to.len() > from.len() && to.starts_with(from) {
            Way::In
        } else if to.len() < from.len() && from.starts_with(to) {
            Way::Out
        } else {
            Way::Across
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
struct Playing<'a> {
    from: &'a [String],
    way: Way,
    age: u64,
}

impl Playing<'_> {
    fn out(self) -> f32 {
        ease(progress(self.age, 0, MOVE_TICKS))
    }

    fn into(self) -> f32 {
        ease(progress(self.age, 2, MOVE_TICKS))
    }
}

fn progress(age: u64, from: u64, to: u64) -> f32 {
    #[allow(clippy::cast_precision_loss)] // a few dozen ticks
    let done = age.saturating_sub(from) as f32 / to.saturating_sub(from).max(1) as f32;
    done.clamp(0.0, 1.0)
}

fn ease(x: f32) -> f32 {
    1.0 - (1.0 - x).powi(3)
}

fn pop(x: f32) -> f32 {
    let c = 1.7;
    let y = x - 1.0;
    1.0 + (c + 1.0) * y.powi(3) + c * y.powi(2)
}

fn lerp(a: f32, b: f32, t: f32) -> f32 {
    a + (b - a) * t
}

fn playing<'a>(
    style: &NavKeyStyle,
    places: &PlaceView,
    up: usize,
    moved: Option<&'a Move>,
    tick: u64,
) -> Option<Playing<'a>> {
    let moved = moved?;
    let age = tick.checked_sub(moved.at)?;
    (style.animate
        && up == 0
        && age < MOVE_TICKS
        && places.fix() == Fix::Fixed
        && !moved.from.is_empty()
        && !places.chain.is_empty())
    .then(|| Playing {
        from: &moved.from,
        way: Way::of(&moved.from, &places.chain),
        age,
    })
}

#[must_use]
#[allow(clippy::too_many_arguments)] // the key, its zoom, the places and the last move
pub fn render(
    context: &str,
    key: &KeyInstance,
    ctx: &RenderContext<'_>,
    state: NavDial,
    places: &PlaceView,
    moved: Option<&Move>,
    already_showing: impl FnOnce(&str) -> bool,
) -> Option<KeyUpdate> {
    let style = NavKeyStyle::from_settings(&key.settings);
    let face = Face::from_settings(&key.settings, ctx.dead, FaceKind::Drawn);
    let veil = ctx.veil();
    let stale = veil.is_some();
    let up = state.up(places.chain.len());
    let fix = places.fix();
    let holding = matches!(fix, Fix::Holding(_));
    let blink = if holding && !stale {
        ctx.tick / BLINK_TICKS % 2
    } else {
        0
    };
    let play = if stale {
        None
    } else {
        playing(&style, places, up, moved, ctx.tick)
    };
    let arrived = places.notice == Some(Notice::Arrived);
    let entered = entered(places, up);
    let digest = format!(
        "navkey{up}\u{1f}{:?}\u{1f}{holding}{}\u{1f}{blink}\u{1f}{arrived}{entered:?}\u{1f}{play:?}\u{1f}{:x}\u{1f}{}{}",
        places.chain,
        matches!(fix, Fix::NoData),
        style::hash_of(&style),
        face.digest(),
        crate::render::stale::Veil::digest(veil)
    );
    if already_showing(&digest) {
        return None;
    }
    let image = draw(&style, &face, places, up, play, blink, veil).ok()?;
    Some(KeyUpdate::new(
        DrainClass::Gauge,
        digest,
        vec![sd_protocol::Outbound::set_image(context, image)],
    ))
}

fn draw(
    style: &NavKeyStyle,
    face: &Face,
    places: &PlaceView,
    up: usize,
    play: Option<Playing<'_>>,
    blink: u64,
    veil: Option<crate::render::stale::Veil>,
) -> Result<sd_protocol::ImageSource, crate::render::RenderError> {
    let mut svg = Svg::new();
    svg.face(face, face.color);
    let drawn = location(&mut svg, style, places, up, play, blink);
    if style.frame {
        draw_loop(&mut svg, &drawn, 0.0);
    }
    if face.tinted {
        svg.dead_tint_for(face);
    }
    let background = face.background.as_deref().and_then(art::load_background);
    let layers: Vec<Layer<'_>> = background
        .as_deref()
        .map(Layer::opaque)
        .into_iter()
        .collect();
    svg.finish().png_image_veiled(&layers, veil)
}

fn entered(places: &PlaceView, up: usize) -> Option<bool> {
    match places.notice {
        Some(Notice::Entered { lit, .. }) if up == 0 && places.fix() == Fix::Fixed => Some(lit),
        _ => None,
    }
}

fn header(svg: &mut Svg, color: Rgb, title: &str, count: Option<&str>) {
    let start = count.map_or(HEAD_RIGHT, |text| {
        let slot = Slot::new(56.0, SMALL, SMALL);
        let fitted = fit_in(text, slot, FontFace::Condensed, false);
        line(
            svg,
            FontFace::Condensed,
            HEAD_RIGHT,
            HEAD_BASELINE,
            slot,
            color,
            Anchor::End,
            text,
        );
        HEAD_RIGHT - FontFace::Condensed.width(&fitted.text, fitted.size)
    });
    line(
        svg,
        FontFace::Condensed,
        HEAD_LEFT,
        HEAD_BASELINE,
        Slot::new(start - HEAD_LEFT - 6.0, SMALL, SMALL),
        color,
        Anchor::Start,
        title,
    );
}

fn shifted(
    svg: &mut Svg,
    (dx, dy): (f32, f32),
    (scale, about): (f32, f32),
    opacity: f32,
    paint: impl FnOnce(&mut Svg),
) {
    if opacity <= 0.01 {
        return;
    }
    svg.raw(&format!(
        r#"<g opacity="{}" transform="translate({} {}) translate({MID} {}) scale({}) translate({} {})">"#,
        n(opacity.min(1.0)),
        n(dx),
        n(dy),
        n(about),
        n(scale),
        n(-MID),
        n(-about)
    ));
    paint(svg);
    svg.raw("</g>");
}

fn small(svg: &mut Svg, font: FontFace, baseline: f32, color: Rgb, text: &str) {
    line(
        svg,
        font,
        MID,
        baseline,
        Slot::new(RIGHT - LEFT, SMALL, SMALL),
        color,
        Anchor::Middle,
        text,
    );
}

fn parent(svg: &mut Svg, color: Rgb, text: &str) {
    small(svg, FontFace::Condensed, PARENT_BASELINE, color, text);
}

fn name(svg: &mut Svg, font: FontFace, text: &str, color: Rgb, middle: f32) {
    let width = RIGHT - LEFT;
    let one = fit_in(text, Slot::new(width, NAME, NAME_TWO_LINES), font, false);
    let words: Vec<&str> = text.split_whitespace().collect();
    if one.text == text || words.len() < 2 {
        let fitted = fit_in(text, Slot::new(width, NAME, NAME_MIN), font, false);
        svg.text_in(
            MID,
            middle + fitted.size * font.cap_height() / 2.0,
            fitted.size,
            color,
            Anchor::Middle,
            &fitted.text,
            None,
            font,
            false,
        );
        return;
    }
    for (row, text) in two_lines(&words).iter().enumerate() {
        #[allow(clippy::cast_precision_loss)] // two lines
        let baseline = middle - 2.0 + row as f32 * (NAME_TWO_LINES + 2.0);
        line(
            svg,
            font,
            MID,
            baseline,
            Slot::new(width, NAME_TWO_LINES, NAME_MIN),
            color,
            Anchor::Middle,
            text,
        );
    }
}

fn two_lines(words: &[&str]) -> [String; 2] {
    let split = (1..words.len())
        .min_by_key(|cut| {
            let first = words[..*cut].join(" ").chars().count();
            let second = words[*cut..].join(" ").chars().count();
            first.abs_diff(second)
        })
        .unwrap_or(words.len());
    [words[..split].join(" "), words[split..].join(" ")]
}

fn dot_x(index: usize, count: usize) -> f32 {
    #[allow(clippy::cast_precision_loss)] // a chain is a few places deep
    let gap = DOT_GAP.min(96.0 / count.saturating_sub(1).max(1) as f32);
    #[allow(clippy::cast_precision_loss)] // as above
    let first = MID - gap * count.saturating_sub(1) as f32 / 2.0;
    #[allow(clippy::cast_precision_loss)] // as above
    let x = first + gap * index as f32;
    x
}

fn dot_r(index: usize, count: usize) -> f32 {
    if index + 1 == count {
        DEEPEST_DOT
    } else {
        DOT
    }
}

fn circle(svg: &mut Svg, x: f32, r: f32, fill: &str, stroke: &str) {
    svg.raw(&format!(
        r#"<circle cx="{}" cy="{DOTS_Y}" r="{}" fill="{fill}"{stroke}/>"#,
        n(x),
        n(r.max(0.0))
    ));
}

fn ring(svg: &mut Svg, color: Rgb, x: f32, r: f32, opacity: f32) {
    if opacity > 0.01 {
        circle(
            svg,
            x,
            r,
            "none",
            &format!(
                r#" stroke="{color}" stroke-width="1.5" stroke-opacity="{}""#,
                n(opacity)
            ),
        );
    }
}

fn dots(svg: &mut Svg, color: Rgb, depth: usize, focus: usize, zoomed: bool) {
    let fill = color.to_string();
    let outline = format!(r#" stroke="{color}" stroke-width="1.3""#);
    for index in 0..depth {
        let x = dot_x(index, depth);
        if index == focus && zoomed {
            circle(svg, x, 5.5, "none", &outline);
            circle(svg, x, 3.0, &fill, "");
        } else if index == focus {
            circle(svg, x, DEEPEST_DOT, &fill, "");
        } else if index > focus {
            circle(svg, x, DOT, "none", &outline);
        } else {
            circle(svg, x, DOT, &fill, "");
        }
    }
}

fn moving_dots(svg: &mut Svg, color: Rgb, play: Playing<'_>, depth: usize) {
    let fill = color.to_string();
    let (from, out, into) = (play.from.len(), play.out(), play.into());
    let ripple = 0.9 * (1.0 - into) * (4.0 * into).min(1.0);
    for index in 0..from.max(depth) {
        let (old, new) = (index < from, index < depth);
        match (old, new) {
            (true, true) => {
                let x = lerp(dot_x(index, from), dot_x(index, depth), out);
                let r = lerp(dot_r(index, from), dot_r(index, depth), out);
                circle(svg, x, r, &fill, "");
            }
            (false, true) => {
                let x = dot_x(index, depth);
                circle(svg, x, dot_r(index, depth) * pop(into).max(0.0), &fill, "");
                ring(svg, color, x, lerp(4.0, 18.0, into), ripple);
            }
            (true, false) => {
                let x = dot_x(index, from);
                circle(svg, x, dot_r(index, from) * (1.0 - out), &fill, "");
                ring(
                    svg,
                    color,
                    x,
                    lerp(18.0, 3.0, out),
                    0.8 * (std::f32::consts::PI * out).sin(),
                );
            }
            (false, false) => {}
        }
    }
    if play.way == Way::Across {
        let x = dot_x(depth - 1, depth);
        ring(svg, color, x, lerp(4.0, 18.0, into), ripple);
    }
}

fn moving_words(svg: &mut Svg, style: &NavKeyStyle, play: Playing<'_>, chain: &[String]) {
    let theme = Theme::current();
    let (font, quiet_ink, value) = (style.font, quiet(&theme), theme.get(Role::Value));
    let (out, into) = (play.out(), play.into());
    let from = play.from;
    let old_parent = parent_of(from, from.len() - 1);
    let new_parent = parent_of(chain, chain.len() - 1);
    let (old_name, new_name) = (&from[from.len() - 1], &chain[chain.len() - 1]);
    let shrink = SMALL / NAME;
    let lit = style.color;
    match play.way {
        Way::In => {
            shifted(
                svg,
                (0.0, -16.0 * out),
                (1.0, 0.0),
                1.0 - 2.0 * out,
                |svg| {
                    parent(svg, quiet_ink, old_parent);
                },
            );
            let becomes_parent = chain.len() == from.len() + 1;
            shifted(
                svg,
                (0.0, (PARENT_MIDDLE - NAME_MIDDLE) * out),
                (lerp(1.0, shrink, out), NAME_MIDDLE),
                if becomes_parent { 1.0 } else { 1.0 - out },
                |svg| name(svg, font, old_name, value.mix(quiet_ink, out), NAME_MIDDLE),
            );
            if !becomes_parent {
                shifted(svg, (0.0, 0.0), (1.0, 0.0), into, |svg| {
                    parent(svg, quiet_ink, new_parent);
                });
            }
            shifted(
                svg,
                (0.0, 24.0 * (1.0 - into)),
                (lerp(0.6, 1.0, into), NAME_MIDDLE),
                into,
                |svg| name(svg, font, new_name, lit, NAME_MIDDLE),
            );
        }
        Way::Out => {
            shifted(
                svg,
                (0.0, (DOTS_Y - NAME_MIDDLE) * out),
                (lerp(1.0, 0.3, out), NAME_MIDDLE),
                1.0 - out,
                |svg| name(svg, font, old_name, value, NAME_MIDDLE),
            );
            let was_parent = chain.len() + 1 == from.len();
            if was_parent {
                shifted(
                    svg,
                    (0.0, (NAME_MIDDLE - PARENT_MIDDLE) * out),
                    (lerp(1.0, 1.0 / shrink, out), PARENT_MIDDLE),
                    1.0,
                    |svg| parent(svg, quiet_ink.mix(value, out), old_parent),
                );
            } else {
                shifted(svg, (0.0, -16.0 * out), (1.0, 0.0), 1.0 - out, |svg| {
                    parent(svg, quiet_ink, old_parent);
                });
                shifted(svg, (0.0, 0.0), (1.0, 0.0), into, |svg| {
                    name(svg, font, new_name, value, NAME_MIDDLE);
                });
            }
            shifted(svg, (0.0, -16.0 * (1.0 - into)), (1.0, 0.0), into, |svg| {
                parent(svg, quiet_ink, new_parent);
            });
        }
        Way::Across => {
            if old_parent == new_parent {
                parent(svg, quiet_ink, new_parent);
            } else {
                shifted(svg, (0.0, 0.0), (1.0, 0.0), 1.0 - 2.0 * out, |svg| {
                    parent(svg, quiet_ink, old_parent);
                });
                shifted(svg, (0.0, 0.0), (1.0, 0.0), 2.0 * into - 1.0, |svg| {
                    parent(svg, quiet_ink, new_parent);
                });
            }
            shifted(svg, (-80.0 * out, 0.0), (1.0, 0.0), 1.0 - out, |svg| {
                name(svg, font, old_name, value, NAME_MIDDLE);
            });
            shifted(svg, (80.0 * (1.0 - into), 0.0), (1.0, 0.0), into, |svg| {
                name(svg, font, new_name, lit, NAME_MIDDLE);
            });
        }
    }
}

fn parent_of(chain: &[String], focus: usize) -> &str {
    focus.checked_sub(1).map_or("--", |at| chain[at].as_str())
}

fn location(
    svg: &mut Svg,
    style: &NavKeyStyle,
    places: &PlaceView,
    up: usize,
    play: Option<Playing<'_>>,
    blink: u64,
) -> Loop {
    let theme = Theme::current();
    let font = style.font;
    let quiet_ink = quiet(&theme);
    let absent = theme.get(Role::Absent);
    let chain = &places.chain;
    let depth = chain.len();
    let calm = Loop::Closed(sunk(&theme, style.color, 0.45), 1.0);
    if depth == 0 {
        header(svg, absent, "LOC", None);
        if places.fix() == Fix::NoData {
            name(svg, font, "NO DATA", absent, NAME_MIDDLE);
            return Loop::Closed(sunk(&theme, absent, 0.5), 1.0);
        }
        name(
            svg,
            font,
            "ACQUIRING",
            sunk(&theme, absent, 0.8),
            NAME_MIDDLE,
        );
        let outline = format!(r#" stroke="{absent}" stroke-width="1.3""#);
        for index in 0..3 {
            circle(svg, dot_x(index, 3), DOT, "none", &outline);
        }
        return Loop::Closed(sunk(&theme, absent, 0.5), 1.0);
    }
    let focus = depth - 1 - up;
    let holding = matches!(places.fix(), Fix::Holding(_));
    let count = format!("{}/{depth}", focus + 1);
    let entered = entered(places, up);
    let title = if entered.is_some() { "ENTERED" } else { "LOC" };
    header(svg, style.color, title, Some(&count));

    if let Some(play) = play {
        let lit = style.color;
        svg.define(&format!(
                r#"<clipPath id="navkey-inside"><rect x="{INSIDE}" y="{}" width="{}" height="{}" rx="12"/></clipPath>"#,
                n(HEAD_BASELINE + 2.0),
                n(144.0 - 2.0 * INSIDE),
                n(DOTS_Y - 8.0 - HEAD_BASELINE - 2.0),
            ));
        svg.raw(r#"<g clip-path="url(#navkey-inside)">"#);
        moving_words(svg, style, play, chain);
        svg.raw("</g>");
        moving_dots(svg, lit, play, depth);
        let done = play.out();
        return Loop::Lap {
            track: sunk(&theme, lit, 0.25),
            lap: lit,
            done: if play.way == Way::Out {
                1.0 - done
            } else {
                done
            },
            chase: None,
        };
    }

    if holding {
        svg.raw(r#"<g opacity="0.45">"#);
    }
    let zoomed = up > 0;
    parent(svg, quiet_ink, parent_of(chain, focus));
    let middle = if zoomed { 77.0 } else { NAME_MIDDLE };
    let ink = match entered {
        Some(lit) => banner(svg, style.color, lit),
        None => theme.get(Role::Value),
    };
    name(svg, font, &chain[focus], ink, middle);
    if zoomed {
        small(
            svg,
            FontFace::Condensed,
            UNDER_BASELINE,
            quiet_ink,
            &format!("IN {}", chain[focus + 1]),
        );
    }
    if holding {
        svg.raw("</g>");
        if blink == 0 {
            small(
                svg,
                FontFace::Condensed,
                DOTS_Y + 6.0,
                style.color,
                "UPDATING",
            );
        }
        return Loop::Closed(sunk(&theme, theme.get(Role::Label), 0.3), 1.0);
    }
    if up == 0 && places.notice == Some(Notice::Arrived) {
        chip(svg, font, style.color, "ARRIVED");
        return Loop::Closed(style.color, 1.0);
    }
    dots(svg, style.color, depth, focus, zoomed);
    match entered {
        Some(true) => Loop::Closed(style.color, 1.0),
        Some(false) => Loop::Closed(sunk(&theme, style.color, 0.7), 1.0),
        None => calm,
    }
}

fn banner(svg: &mut Svg, color: Rgb, lit: bool) -> Rgb {
    let (x, y, width, height) = (LEFT - 2.0, BANNER_TOP, RIGHT - LEFT + 4.0, BANNER_HEIGHT);
    if lit {
        svg.rect(x, y, width, height, 3.0, &color.to_string(), 1.0);
        return Theme::current().get(Role::Face);
    }
    svg.raw(&format!(
        r#"<rect x="{}" y="{}" width="{}" height="{}" rx="3" fill="none" stroke="{color}" stroke-width="1.5"/>"#,
        n(x + 0.75),
        n(y + 0.75),
        n(width - 1.5),
        n(height - 1.5),
    ));
    color
}

fn chip(svg: &mut Svg, font: FontFace, color: Rgb, word: &str) {
    let theme = Theme::current();
    let (width, height) = (84.0, 20.0);
    svg.rect(
        MID - width / 2.0,
        DOTS_Y - height / 2.0,
        width,
        height,
        2.0,
        &color.to_string(),
        1.0,
    );
    line(
        svg,
        font,
        MID,
        DOTS_Y + 6.0,
        Slot::new(width - 8.0, 17.0, 12.0),
        theme.get(Role::Face),
        Anchor::Middle,
        word,
    );
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::keys::quantum_travel::Phase;
    use serde_json::json;

    fn chain(places: &[&str]) -> Vec<String> {
        places.iter().map(|&place| place.to_owned()).collect()
    }

    fn places(names: &[&str]) -> PlaceView {
        PlaceView {
            chain: chain(names),
            fix: Some(Fix::Fixed),
            ..PlaceView::default()
        }
    }

    fn input(places: &PlaceView) -> NavInput<'_> {
        NavInput {
            phase: &Phase::Off,
            places,
            mission: &crate::keys::mission::MissionView::NoData,
            tap: None,
        }
    }

    fn style() -> NavKeyStyle {
        NavKeyStyle::from_settings(&json!({}))
    }

    #[test]
    fn a_press_steps_one_level_out_and_wraps_to_the_deepest_place() {
        let lorville = places(&["STANTON", "HURSTON", "LORVILLE"]);
        let mut state = NavDial::default();
        let ups: Vec<usize> = (0..3)
            .map(|_| {
                apply(&mut state, Gesture::Release, &json!({}), &input(&lorville));
                state.up(3)
            })
            .collect();
        assert_eq!(ups, [1, 2, 0]);
    }

    #[test]
    fn a_hold_returns_to_the_deepest_place() {
        let lorville = places(&["STANTON", "HURSTON", "LORVILLE"]);
        let mut state = NavDial::default();
        apply(&mut state, Gesture::Release, &json!({}), &input(&lorville));
        assert_eq!(
            apply(&mut state, Gesture::Hold, &json!({}), &input(&lorville)),
            Effect::Moved
        );
        assert_eq!(state.up(3), 0);
    }

    #[test]
    fn a_press_on_a_single_place_does_nothing() {
        let system = places(&["STANTON"]);
        let mut state = NavDial::default();
        let effect = apply(&mut state, Gesture::Release, &json!({}), &input(&system));
        assert_eq!(effect, Effect::Ignored(Ignored::NoMovement));
    }

    #[test]
    fn a_move_is_in_out_or_across() {
        let hurston = chain(&["STANTON", "HURSTON"]);
        let lorville = chain(&["STANTON", "HURSTON", "LORVILLE"]);
        let daymar = chain(&["STANTON", "CRUSADER", "DAYMAR"]);
        assert_eq!(Way::of(&hurston, &lorville), Way::In);
        assert_eq!(Way::of(&lorville, &hurston), Way::Out);
        assert_eq!(Way::of(&lorville, &daymar), Way::Across);
    }

    #[test]
    fn a_move_plays_only_at_the_deepest_place_with_a_fix_and_until_it_lands() {
        let lorville = places(&["STANTON", "HURSTON", "LORVILLE"]);
        let moved = Move {
            from: chain(&["STANTON", "HURSTON"]),
            at: 100,
        };
        let at = |up, tick| playing(&style(), &lorville, up, Some(&moved), tick).is_some();
        assert!(at(0, 100) && at(0, 100 + MOVE_TICKS - 1));
        assert!(!at(0, 100 + MOVE_TICKS), "over");
        assert!(!at(1, 101), "zoomed out");
        let still = NavKeyStyle::from_settings(&json!({ keys::ANIMATE: false }));
        assert!(playing(&still, &lorville, 0, Some(&moved), 101).is_none());
    }

    #[test]
    fn a_long_name_splits_where_the_lines_come_out_even() {
        assert_eq!(
            two_lines(&["ARC-L1", "WIDE", "FOREST", "STATION"]),
            ["ARC-L1 WIDE", "FOREST STATION"]
        );
    }

    fn svg_of(up: usize, places: &PlaceView, play: Option<Playing<'_>>) -> String {
        let mut svg = Svg::new();
        location(&mut svg, &style(), places, up, play, 0);
        svg.finish().as_str().to_owned()
    }

    #[test]
    fn loc_shows_the_parent_the_place_and_the_depth() {
        let svg = svg_of(0, &places(&["STANTON", "HURSTON", "LORVILLE"]), None);
        assert!(svg.contains(">HURSTON<") && svg.contains(">LORVILLE<"));
        assert!(svg.contains(">3/3<"));
        assert_eq!(svg.matches("<circle").count(), 3);
    }

    #[test]
    fn zoomed_out_names_the_child_under_the_focus() {
        let svg = svg_of(1, &places(&["STANTON", "HURSTON", "LORVILLE"]), None);
        assert!(svg.contains(">STANTON<") && svg.contains(">IN LORVILLE<"));
        assert!(svg.contains(">2/3<"));
    }

    #[test]
    fn a_system_alone_dashes_out_its_parent() {
        let svg = svg_of(0, &places(&["STANTON"]), None);
        assert!(svg.contains(">--<") && svg.contains(">1/1<"));
    }

    #[test]
    fn leaving_a_place_draws_no_left_words() {
        let mut view = places(&["STANTON", "HURSTON"]);
        view.notice = Some(Notice::Left {
            name: "LORVILLE".to_owned(),
        });
        let svg = svg_of(0, &view, None);
        assert!(!svg.contains("LEFT") && !svg.contains("ENTERED"));
    }

    fn entering(lit: bool) -> PlaceView {
        let mut view = places(&["STANTON", "HURSTON", "LORVILLE"]);
        view.notice = Some(Notice::Entered {
            name: "LORVILLE".to_owned(),
            was: Some("HURSTON".to_owned()),
            seconds: 2,
            lit,
        });
        view
    }

    #[test]
    fn entering_boxes_the_name_like_the_dial_and_blinks_it() {
        let lit = svg_of(0, &entering(true), None);
        assert!(lit.contains(">ENTERED<") && lit.contains(">LORVILLE<"));
        assert!(!lit.contains(r#"fill="none" stroke="#));
        let dark = svg_of(0, &entering(false), None);
        assert!(dark.contains(r#"fill="none" stroke="#));
        let zoomed = svg_of(1, &entering(true), None);
        assert!(!zoomed.contains(">ENTERED<"));
    }

    #[test]
    fn mid_move_both_places_are_drawn_and_moving() {
        let view = places(&["STANTON", "HURSTON", "LORVILLE"]);
        let from = chain(&["STANTON", "HURSTON"]);
        let play = Playing {
            from: &from,
            way: Way::In,
            age: MOVE_TICKS / 2,
        };
        let svg = svg_of(0, &view, Some(play));
        assert!(svg.contains(">HURSTON<") && svg.contains(">LORVILLE<"));
        assert!(svg.contains("scale("));
    }

    #[test]
    fn a_lost_fix_dims_and_says_updating_and_none_yet_says_acquiring() {
        let mut view = places(&["STANTON", "HURSTON", "LORVILLE"]);
        view.fix = Some(Fix::Holding(2));
        let svg = svg_of(0, &view, None);
        assert!(svg.contains(r#"opacity="0.45""#) && svg.contains(">UPDATING<"));
        let none = PlaceView {
            fix: Some(Fix::Acquiring),
            ..PlaceView::default()
        };
        assert!(svg_of(0, &none, None).contains(">ACQUIRING<"));
    }

    #[test]
    fn arrival_replaces_the_dots_with_arrived() {
        let mut view = places(&["STANTON", "CRUSADER", "DAYMAR"]);
        view.notice = Some(Notice::Arrived);
        let svg = svg_of(0, &view, None);
        assert!(svg.contains(">ARRIVED<"));
        assert_eq!(svg.matches("<circle").count(), 0);
    }
}
