//! The composited face of a styled state toggle; an unstyled one is shown by file path instead.

use sd_protocol::ImageSource;
use serde_json::Value as Json;
use tiny_skia::Pixmap;

use super::fit::{self, Slot};
use super::gauge::{keys as gauge_keys, LabelPos, TextSize};
use super::label;
use super::stale::Veil;
use super::svg::{Anchor, Svg};
use super::switch_face::{self, LeverStyle, Panel, Plate, Position};
use super::trigger_face::PressEffect;
use super::{art, Document, Layer, RenderError};
use crate::style::{self, palette, Face, Rgb, Role, Shade, Theme};

pub mod keys {
    pub const TOGGLE_STYLE: &str = "toggle_style";
    pub const ON_COLOR: &str = "on_color";
    pub const OFF_COLOR: &str = "off_color";
    pub const TRANSIENT_COLOR: &str = "transient_color";
    pub const UNKNOWN_COLOR: &str = "unknown_color";
    pub const BORDER: &str = "border";
    pub const BORDER_WHEN: &str = "border_when";
    pub const SWITCH_LOOK: &str = "switch_look";
    pub const LEVER_STYLE: &str = "lever_style";
    pub const HEADER_SHOW: &str = "header_show";
    pub const HEADER_TEXT: &str = "header_text";
    pub const POS_SHOW: &str = "pos_show";
    pub const POS_TOP: &str = "pos_top";
    pub const POS_BOTTOM: &str = "pos_bottom";
    pub const STATE_TEXT: &str = "state_text";
    pub const MOTION: &str = "transient_motion";
    pub const IMAGE_ON: &str = "image_on";
    pub const IMAGE_OFF: &str = "image_off";
    pub const IMAGE_MOVING: &str = "image_moving";
    pub const IMAGE_UNKNOWN: &str = "image_unknown";
    pub const TRACE: &str = "trace";
    pub const TRACE_COLOR: &str = "trace_color";
}

/// The border trace's colour unless a key sets its own.
pub const TRACE_DEFAULT: Shade = Shade::Role(Role::Active);

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Motion {
    Steady,
    Pulse,
    Blink,
    Chase,
}

impl Motion {
    fn parse(text: &str) -> Option<Self> {
        match text {
            "steady" => Some(Motion::Steady),
            "pulse" => Some(Motion::Pulse),
            "blink" => Some(Motion::Blink),
            "chase" => Some(Motion::Chase),
            _ => None,
        }
    }
}

pub const MOTION_STEPS: u8 = 16;

// The bright segment of a [`Motion::Chase`], as a fraction of the frame.
const CHASE_LENGTH: f32 = 0.25;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum ToggleLook {
    Art,
    Solid,
    Outline,
    Switch,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Border {
    Off,
    Thin,
    Thick,
    Glow,
}

impl Border {
    #[must_use]
    pub fn parse(text: &str) -> Option<Self> {
        match text {
            "none" => Some(Border::Off),
            "thin" => Some(Border::Thin),
            "thick" => Some(Border::Thick),
            "glow" => Some(Border::Glow),
            _ => None,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Lit {
    Unknown,
    Off,
    On,
    Moving,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct ToggleStyle {
    pub look: ToggleLook,
    pub border: Border,
    /// Off and unknown states draw no border.
    pub border_active_only: bool,
    /// Only a moving state draws a border.
    pub border_moving_only: bool,
    pub on: Rgb,
    pub off: Rgb,
    pub moving: Rgb,
    pub unknown: Rgb,
    pub label_show: bool,
    /// The saved label position; unset is the standard spot, or the cap on a push button.
    pub label_pos: Option<LabelPos>,
    pub label_size: TextSize,
    pub label_color: Rgb,
    pub panel: Panel,
    pub lever: LeverStyle,
    pub header_show: bool,
    pub state_text: bool,
    pub motion: Motion,
    /// The light that runs round the border while the toggle changes; `None` turns it off.
    pub trace: Option<Rgb>,
}

impl ToggleStyle {
    #[must_use]
    pub fn from_settings(settings: &Json) -> Self {
        let look = match style::text(settings, keys::TOGGLE_STYLE) {
            Some("solid") => ToggleLook::Solid,
            Some("outline") => ToggleLook::Outline,
            Some("switch") => ToggleLook::Switch,
            _ => ToggleLook::Art,
        };
        let generated = look != ToggleLook::Art;
        let switch = look == ToggleLook::Switch;
        Self {
            look,
            border: style::text(settings, keys::BORDER)
                .and_then(Border::parse)
                .unwrap_or(if generated && !switch {
                    Border::Thin
                } else {
                    Border::Off
                }),
            border_active_only: style::text(settings, keys::BORDER_WHEN) == Some("active"),
            border_moving_only: style::text(settings, keys::BORDER_WHEN) == Some("moving"),
            on: style::color(
                settings,
                keys::ON_COLOR,
                if switch {
                    Shade::Role(Role::Ready)
                } else {
                    Shade::Role(Role::Accent)
                },
            ),
            off: style::color(settings, keys::OFF_COLOR, Shade::Fixed(palette::OFF)),
            moving: style::color(settings, keys::TRANSIENT_COLOR, Shade::Role(Role::Caution)),
            unknown: style::color(settings, keys::UNKNOWN_COLOR, Shade::Role(Role::Absent)),
            label_show: style::flag(settings, gauge_keys::LABEL_SHOW, generated),
            label_pos: style::text(settings, gauge_keys::LABEL_POS).and_then(LabelPos::parse),
            label_size: style::text(settings, gauge_keys::LABEL_SIZE)
                .and_then(TextSize::parse)
                .unwrap_or(TextSize::Auto),
            label_color: style::color(settings, gauge_keys::LABEL_COLOR, Shade::Role(Role::Label)),
            panel: style::text(settings, keys::SWITCH_LOOK)
                .and_then(Panel::parse)
                .unwrap_or_default(),
            lever: style::text(settings, keys::LEVER_STYLE)
                .and_then(LeverStyle::parse)
                .unwrap_or_default(),
            header_show: style::flag(settings, keys::HEADER_SHOW, false),
            state_text: style::flag(settings, keys::STATE_TEXT, generated),
            motion: style::text(settings, keys::MOTION)
                .and_then(Motion::parse)
                .unwrap_or(Motion::Chase),
            trace: style::flag(settings, keys::TRACE, true)
                .then(|| style::color(settings, keys::TRACE_COLOR, TRACE_DEFAULT)),
        }
    }

    #[must_use]
    pub fn animates(&self) -> bool {
        self.motion != Motion::Steady
    }

    #[must_use]
    pub fn is_plain(&self) -> bool {
        self.look == ToggleLook::Art
            && self.border == Border::Off
            && !self.label_show
            && !self.state_text
    }

    fn colour(&self, lit: Lit) -> Rgb {
        match lit {
            Lit::Unknown => self.unknown,
            Lit::Off => self.off,
            Lit::On => self.on,
            Lit::Moving => self.moving,
        }
    }
}

pub struct Toggle<'a> {
    /// The small heading a Switch look draws above its control.
    pub header: &'a str,
    /// Names for a Switch's up and down positions.
    pub positions: Option<(&'a str, &'a str)>,
    pub label: &'a str,
    pub word: &'a str,
    pub lit: Lit,
    pub style: ToggleStyle,
    pub face: &'a Face,
    /// Where in its [`Motion`] cycle a moving key is, `0..MOTION_STEPS`.
    pub step: u8,
    pub reverse: bool,
    pub veil: Option<Veil>,
    pub press: Option<(PressEffect, u8)>,
    /// Runs a light round the border in this colour: the toggle is changing.
    pub trace: Option<Rgb>,
}

impl Toggle<'_> {
    pub fn compose(&self, state_art: Option<&Pixmap>) -> Result<ImageSource, RenderError> {
        let s = &self.style;
        let face = self.face;
        let background = face.background.as_deref().and_then(art::load_background);
        let mut layers = Vec::with_capacity(2);
        if let Some(background) = background.as_deref() {
            layers.push(Layer::opaque(background));
        }

        let state_art = state_art.filter(|_| s.look == ToggleLook::Art);
        if let Some(art) = state_art {
            layers.push(Layer::art(art, face, background.is_some()));
        }
        self.document(state_art.is_some())
            .png_image_veiled(&layers, self.veil)
    }

    fn document(&self, with_art: bool) -> Document {
        let theme = Theme::current();
        let s = &self.style;
        let face = self.face;
        let colour = s.colour(self.lit);

        let mut svg = Svg::new();
        if !with_art {
            svg.face(face, face.color);
        }

        let moving = self.lit == Lit::Moving && s.animates();
        let intensity = if moving { self.intensity() } else { 1.0 };

        let hidden = (s.border_active_only && matches!(self.lit, Lit::Off | Lit::Unknown))
            || (s.border_moving_only && self.lit != Lit::Moving);
        let chase =
            (moving && s.motion == Motion::Chase && self.trace.is_none()).then(|| self.chase());

        if s.look == ToggleLook::Switch {
            let pulse = if moving { self.pulse() } else { 1.0 };
            self.switch(&mut svg, colour, pulse);
            let border = if hidden { Border::Off } else { s.border };
            self.frame(&mut svg, border, colour, intensity, chase);
            self.trace(&mut svg);
            if let Some((effect, frame)) = self.press {
                effect.draw(&mut svg, s.colour(Lit::On), frame);
            }
            if face.tinted {
                svg.dead_tint_for(face);
            }
            return svg.finish();
        }

        if s.look == ToggleLook::Solid {
            let opacity = if self.lit == Lit::On { 0.92 } else { 0.7 };
            svg.bezel_panel(&colour.to_string(), opacity * intensity.max(0.45));
        }

        let mut border = if s.look == ToggleLook::Outline && s.border == Border::Off {
            Border::Thin
        } else {
            s.border
        };
        if moving && border == Border::Off {
            border = Border::Thin;
        }
        if hidden {
            border = Border::Off;
        }
        self.frame(&mut svg, border, colour, intensity, chase);

        let halo = (s.look != ToggleLook::Solid).then_some(face.color);
        let text_colour = if s.look == ToggleLook::Solid {
            theme.get(Role::Value)
        } else {
            colour
        };
        let label_colour = if s.look == ToggleLook::Solid {
            theme.get(Role::Value)
        } else {
            s.label_color
        };
        let shown = s.label_show && !self.label.is_empty();
        let word = (s.state_text && !self.word.is_empty()).then(|| {
            let slot = if with_art {
                Slot::new(TEXT_WIDTH, 20.0, 11.0)
            } else {
                Slot::new(TEXT_WIDTH, 34.0, 12.0)
            };
            fit::fit(self.word, slot)
        });

        let word_y = if s.label_pos.is_some_and(LabelPos::is_bottom) {
            let label_y = if with_art { 122.0 } else { 118.0 };
            if shown {
                let slot = label::slot(s.label_size, label::standard(TEXT_WIDTH), TEXT_WIDTH);
                let label = fit::fit(self.label, slot);
                svg.text(
                    72.0,
                    label_y,
                    label.size,
                    label_colour,
                    Anchor::Middle,
                    &label.text,
                    halo,
                );
            }
            if with_art {
                40.0
            } else {
                70.0
            }
        } else {
            let spot = shown.then(|| label::Spot::fit(self.label, s.label_size));
            if let Some(spot) = &spot {
                spot.draw(&mut svg, label_colour, halo);
            }
            match (with_art, &spot, &word) {
                (true, ..) => 122.0,
                (false, Some(spot), Some(word)) => {
                    (spot.baseline + WORD_BOTTOM) / 2.0 + word.size * 0.37
                }
                (false, ..) => 94.0,
            }
        };
        if let Some(word) = &word {
            svg.text(
                72.0,
                word_y,
                word.size,
                text_colour,
                Anchor::Middle,
                &word.text,
                halo,
            );
        }

        self.trace(&mut svg);
        if let Some((effect, frame)) = self.press {
            effect.draw(&mut svg, s.colour(Lit::On), frame);
        }
        if face.tinted {
            svg.dead_tint_for(face);
        }
        svg.finish()
    }
}

const TRACE_WIDTH: f32 = 4.0;

/// The border trace: a faint ring with a light `offset` of the way round it, 0–1.
pub fn trace_ring(svg: &mut Svg, colour: Rgb, offset: f32) {
    svg.ring(TRACE_WIDTH, colour, 0.18, None, None);
    svg.ring(TRACE_WIDTH, colour, 1.0, Some((CHASE_LENGTH, offset)), None);
}

const TEXT_WIDTH: f32 = 144.0 - 2.0 * (super::svg::BEZEL + 10.0 + 6.0);

/// The lowest a generated look's state word reaches below a label at the standard spot.
const WORD_BOTTOM: f32 = 128.0;

impl Toggle<'_> {
    fn switch(&self, svg: &mut Svg, colour: Rgb, intensity: f32) {
        let s = &self.style;
        let position = match self.lit {
            Lit::On => Position::On,
            Lit::Off => Position::Off,
            Lit::Moving => Position::Moving(!self.reverse),
            Lit::Unknown => Position::Unknown,
        };
        let plate = Plate {
            header: s.header_show.then_some(self.header),
            label: if s.label_show { self.label } else { "" },
            word: if s.state_text { self.word } else { "" },
            positions: self.positions,
            position,
            lit: colour,
            intensity,
            label_color: s.label_color,
            label_size: s.label_size,
            lever: s.lever,
            spot: s
                .label_pos
                .map_or(s.panel != Panel::Button, |pos| !pos.is_bottom()),
        };
        switch_face::draw(svg, s.panel, &plate);
    }

    fn pulse(&self) -> f32 {
        let phase = f32::from(self.step % MOTION_STEPS) / f32::from(MOTION_STEPS);
        0.2 + 0.8 * (0.5 + 0.5 * (std::f32::consts::TAU * phase).cos())
    }

    fn intensity(&self) -> f32 {
        let phase = f32::from(self.step % MOTION_STEPS) / f32::from(MOTION_STEPS);
        match self.style.motion {
            Motion::Pulse => 0.25 + 0.75 * (0.5 + 0.5 * (std::f32::consts::TAU * phase).cos()),
            Motion::Blink if phase >= 0.5 => 0.15,
            _ => 1.0,
        }
    }

    fn chase(&self) -> (f32, f32) {
        let phase = f32::from(self.step % MOTION_STEPS) / f32::from(MOTION_STEPS);
        let offset = if self.reverse { 1.0 - phase } else { phase };
        (CHASE_LENGTH, offset)
    }

    fn trace(&self, svg: &mut Svg) {
        if let Some(colour) = self.trace {
            trace_ring(svg, colour, self.chase().1);
        }
    }

    fn frame(
        &self,
        svg: &mut Svg,
        border: Border,
        colour: Rgb,
        intensity: f32,
        chase: Option<(f32, f32)>,
    ) {
        let width = match border {
            Border::Off => return,
            Border::Thin => 4.0,
            Border::Thick => 8.0,
            Border::Glow => 4.0,
        };
        if chase.is_some() {
            svg.ring(width, colour, 0.22, None, None);
        }
        if border == Border::Glow {
            svg.define(
                r#"<filter id="glow" x="-20%" y="-20%" width="140%" height="140%"><feGaussianBlur stdDeviation="5"/></filter>"#,
            );
            svg.ring(10.0, colour, intensity, chase, Some("glow"));
        }
        svg.ring(width, colour, intensity, chase, None);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::style::FaceKind;
    use serde_json::json;

    #[test]
    fn a_key_with_no_style_settings_stays_on_the_plain_path() {
        assert!(ToggleStyle::from_settings(&json!({})).is_plain());
        assert!(ToggleStyle::from_settings(&json!({ "field_id": "gear" })).is_plain());
        assert!(
            ToggleStyle::from_settings(&json!({ "toggle_style": "art", "border": "none" }))
                .is_plain()
        );
        assert!(!ToggleStyle::from_settings(&json!({ "border": "glow" })).is_plain());
        assert!(!ToggleStyle::from_settings(&json!({ "label_show": true })).is_plain());
        let solid = ToggleStyle::from_settings(&json!({ "toggle_style": "solid" }));
        assert!(!solid.is_plain(), "a generated look is always styled");
        assert!(solid.label_show && solid.state_text);
        assert_eq!(solid.border, Border::Thin);
    }

    #[test]
    fn colours_are_per_kind_of_state() {
        let style = ToggleStyle::from_settings(&json!({
            "toggle_style": "outline",
            "on_color": "#00ff00",
        }));
        assert_eq!(style.colour(Lit::On), Rgb(0, 255, 0));
        assert_eq!(
            style.colour(Lit::Moving),
            Theme::default().get(Role::Caution)
        );
        assert_eq!(
            style.colour(Lit::Unknown),
            Theme::default().get(Role::Absent)
        );
    }

    #[test]
    fn an_active_only_border_leaves_off_and_unknown_bare() {
        let face = Face::plain();
        let draw = |border_when: &str, lit| {
            Toggle {
                header: "GEAR",
                positions: None,
                label: "GEAR",
                word: "",
                lit,
                style: ToggleStyle::from_settings(&json!({
                    "toggle_style": "outline",
                    "border_when": border_when,
                })),
                face: &face,
                step: 0,
                reverse: false,
                veil: None,
                press: None,
                trace: None,
            }
            .compose(None)
            .expect("composes")
        };
        for lit in [Lit::Off, Lit::Unknown] {
            assert_ne!(draw("", lit), draw("active", lit), "{lit:?}");
        }
        assert_eq!(draw("", Lit::On), draw("active", Lit::On));
    }

    #[test]
    fn every_look_composes() {
        let mut art = Pixmap::new(144, 144).expect("a surface");
        art.fill(tiny_skia::Color::from_rgba8(30, 200, 160, 255));
        let alive = Face::plain();
        let dead = Face::from_settings(&json!({}), true, FaceKind::Art);
        for look in ["art", "solid", "outline", "switch"] {
            for border in ["none", "thin", "thick", "glow"] {
                for lit in [Lit::Unknown, Lit::Off, Lit::On, Lit::Moving] {
                    for face in [&alive, &dead] {
                        let style = ToggleStyle::from_settings(&json!({
                            "toggle_style": look,
                            "border": border,
                            "label_show": true,
                            "state_text": true,
                        }));
                        let toggle = Toggle {
                            header: "FLT",
                            positions: None,
                            label: "GEAR",
                            word: "DEPLOYING",
                            lit,
                            style,
                            face,
                            step: 5,
                            reverse: false,
                            veil: None,
                            press: None,
                            trace: None,
                        };
                        assert!(toggle.compose(Some(&art)).is_ok());
                        assert!(toggle.compose(None).is_ok());
                    }
                }
            }
        }
    }

    #[test]
    fn each_switch_look_draws_its_own_face() {
        let face = Face::plain();
        let mut seen = std::collections::HashSet::new();
        for look in ["button", "slide", "rocker", "indicator"] {
            let style = ToggleStyle::from_settings(&json!({
                "toggle_style": "switch",
                "switch_look": look,
            }));
            for lit in [Lit::Unknown, Lit::Off, Lit::On, Lit::Moving] {
                let toggle = Toggle {
                    header: "LTS",
                    positions: None,
                    label: "LIGHTS",
                    word: "ON",
                    lit,
                    style,
                    face: &face,
                    step: 0,
                    reverse: false,
                    veil: None,
                    press: None,
                    trace: None,
                };
                let ImageSource::Base64(image) = toggle.compose(None).expect("composes") else {
                    panic!("a switch is a PNG");
                };
                assert!(seen.insert(image), "{look} {lit:?} looks like another");
            }
        }
    }

    const SIZES: [TextSize; 4] = [
        TextSize::Small,
        TextSize::Medium,
        TextSize::Large,
        TextSize::Huge,
    ];

    fn drawn(look: &str, pos: LabelPos, size: TextSize, with_art: bool) -> Vec<(String, f32, f32)> {
        let face = Face::plain();
        let mut style = ToggleStyle::from_settings(&json!({
            "toggle_style": look,
            "label_show": true,
            "state_text": true,
            "header_show": true,
        }));
        style.label_pos = Some(pos);
        style.label_size = size;
        let toggle = Toggle {
            header: "LTS",
            positions: None,
            label: "GO",
            word: "DOWN",
            lit: Lit::On,
            style,
            face: &face,
            step: 0,
            reverse: false,
            veil: None,
            press: None,
            trace: None,
        };
        label::texts(toggle.document(with_art).as_str())
    }

    fn label_size(texts: &[(String, f32, f32)]) -> f32 {
        texts
            .iter()
            .find(|(content, ..)| content == "GO")
            .expect("the label is drawn")
            .2
    }

    const GENERATED: [(&str, bool); 3] = [("solid", false), ("outline", false), ("art", true)];

    fn document(look: &str, settings: &Json, with_art: bool) -> String {
        let face = Face::plain();
        let mut all = json!({ "toggle_style": look, "label_show": true, "state_text": true });
        for (key, value) in settings.as_object().expect("an object") {
            all[key] = value.clone();
        }
        let toggle = Toggle {
            header: "LTS",
            positions: None,
            label: "GEAR",
            word: "DOWN",
            lit: Lit::On,
            style: ToggleStyle::from_settings(&all),
            face: &face,
            step: 0,
            reverse: false,
            veil: None,
            press: None,
            trace: None,
        };
        toggle.document(with_art).as_str().to_owned()
    }

    #[test]
    fn generated_looks_default_to_the_standard_spot() {
        for (look, with_art) in GENERATED {
            let shown = document(look, &json!({}), with_art);
            label::assert_spot(&shown, "GEAR", label::STANDARD.0);
            label::assert_clear(&shown, "GEAR");
            let small = document(look, &json!({ "label_size": "s" }), with_art);
            label::assert_spot(&small, "GEAR", 16.0);
        }
    }

    #[test]
    fn a_bottom_label_keeps_its_place() {
        for (look, with_art) in GENERATED {
            let shown = document(look, &json!({ "label_pos": "bottom" }), with_art);
            let (_, baseline, size) = label::placed(&shown)
                .into_iter()
                .find(|(content, ..)| content == "GEAR")
                .expect("the label is drawn");
            assert_eq!(baseline, if with_art { 122.0 } else { 118.0 }, "{look}");
            assert_eq!(size, label::STANDARD.0, "{look}");
            assert!(
                shown
                    .split("<text")
                    .any(|tag| tag.starts_with(r#" x="72""#) && tag.contains(">GEAR<")),
                "{look}: centred"
            );
        }
    }

    #[test]
    fn generated_looks_obey_the_label_scale() {
        for (look, with_art) in GENERATED {
            let sizes = SIZES.map(|size| label_size(&drawn(look, LabelPos::Above, size, with_art)));
            assert_eq!(sizes, [16.0, 20.0, 26.0, 32.0], "{look}");
            let auto = label_size(&drawn(look, LabelPos::Above, TextSize::Auto, with_art));
            assert_eq!(auto, label::STANDARD.0, "{look}");
        }
    }

    #[test]
    fn the_label_never_overlaps_the_state_word() {
        for (look, with_art) in GENERATED {
            for pos in [LabelPos::Above, LabelPos::Bottom] {
                for size in [TextSize::Auto, TextSize::Huge, TextSize::Small] {
                    let texts = drawn(look, pos, size, with_art);
                    assert_eq!(texts.len(), 2, "{look} {pos:?}");
                    let boxes: Vec<_> = texts
                        .iter()
                        .map(|(_, baseline, size)| label::cap_box(*baseline, *size))
                        .collect();
                    assert!(
                        !label::overlaps(boxes[0], boxes[1]),
                        "{look} {pos:?} {size:?}: {texts:?}"
                    );
                    for (top, bottom) in boxes {
                        assert!(
                            top >= super::super::svg::BEZEL && bottom <= 136.0,
                            "{texts:?}"
                        );
                    }
                }
            }
        }
    }

    const PANELS: [(&str, f32); 5] = [
        ("button", 36.0),
        ("slide", 38.0),
        ("rocker", 34.0),
        ("indicator", 30.0),
        ("lever", 34.0),
    ];

    fn switch_document(panel: &str, pos: Option<LabelPos>, size: TextSize, header: bool) -> String {
        let face = Face::plain();
        let mut style = ToggleStyle::from_settings(&json!({
            "toggle_style": "switch",
            "switch_look": panel,
            "label_show": true,
            "header_show": header,
        }));
        style.label_pos = pos;
        style.label_size = size;
        let toggle = Toggle {
            header: "LTS",
            positions: None,
            label: "GO",
            word: "ON",
            lit: Lit::On,
            style,
            face: &face,
            step: 0,
            reverse: false,
            veil: None,
            press: None,
            trace: None,
        };
        toggle.document(false).as_str().to_owned()
    }

    fn switch_drawn(panel: &str, size: TextSize, header: bool) -> Vec<(String, f32, f32)> {
        label::texts(&switch_document(
            panel,
            Some(LabelPos::Bottom),
            size,
            header,
        ))
    }

    #[test]
    fn each_switch_panel_obeys_the_label_scale() {
        for (panel, auto) in PANELS {
            let sizes = SIZES.map(|size| label_size(&switch_drawn(panel, size, false)));
            assert_eq!(sizes, [16.0, 20.0, 26.0, 32.0], "{panel}");
            assert_eq!(
                label_size(&switch_drawn(panel, TextSize::Auto, false)),
                auto,
                "{panel}"
            );
            for (size, nominal) in SIZES.into_iter().zip([16.0, 20.0, 26.0, 32.0]) {
                let shown = switch_document(panel, Some(LabelPos::Top), size, false);
                label::assert_spot(&shown, "GO", nominal);
            }
        }
    }

    #[test]
    fn a_push_button_keeps_its_label_on_the_cap_by_default() {
        for size in [TextSize::Auto, TextSize::Small, TextSize::Huge] {
            for header in [false, true] {
                let unset = switch_document("button", None, size, header);
                assert_eq!(
                    unset,
                    switch_document("button", Some(LabelPos::Bottom), size, header),
                    "{size:?}"
                );
                assert!(
                    unset
                        .split("<text")
                        .any(|tag| tag.starts_with(r#" x="72""#) && tag.contains(">GO<")),
                    "centred on the cap"
                );
            }
        }
        let auto = label_size(&label::texts(&switch_document(
            "button",
            None,
            TextSize::Auto,
            false,
        )));
        assert_eq!(auto, 36.0);
        let style =
            ToggleStyle::from_settings(&json!({ "toggle_style": "switch", "label_pos": "top" }));
        let picked = switch_document("button", style.label_pos, TextSize::Auto, false);
        label::assert_spot(&picked, "GO", label::STANDARD.0);
    }

    #[test]
    fn each_switch_panel_but_the_button_defaults_to_the_standard_spot() {
        for (panel, _) in PANELS.into_iter().filter(|(panel, _)| *panel != "button") {
            for header in [false, true] {
                let style = ToggleStyle::from_settings(&json!({
                    "toggle_style": "switch",
                    "switch_look": panel,
                    "label_show": true,
                    "header_show": header,
                }));
                let shown = switch_document(panel, style.label_pos, style.label_size, header);
                label::assert_spot(&shown, "GO", label::STANDARD.0);
                label::assert_clear(&shown, "GO");
                if header {
                    let (_, baseline, _) = label::placed(&shown)
                        .into_iter()
                        .find(|(content, ..)| content == "LTS")
                        .expect("the header is drawn");
                    let spot = label::spot_baseline(label::STANDARD.0);
                    assert!((baseline - spot).abs() < 0.06, "{panel}: {baseline}");
                }
            }
        }
    }

    #[test]
    fn an_xl_switch_label_at_the_spot_clears_the_panel() {
        for (panel, _) in PANELS {
            for header in [false, true] {
                let shown = switch_document(panel, Some(LabelPos::Top), TextSize::Huge, header);
                label::assert_clear(&shown, "GO");
            }
        }
    }

    #[test]
    fn an_xl_switch_label_clears_the_header_and_word() {
        for (panel, _) in PANELS {
            let texts = switch_drawn(panel, TextSize::Huge, true);
            let (_, baseline, size) = texts
                .iter()
                .find(|(content, ..)| content == "GO")
                .expect("the label is drawn");
            let label_box = label::cap_box(*baseline, *size);
            for (content, baseline, size) in texts.iter().filter(|(content, ..)| content != "GO") {
                assert!(
                    !label::overlaps(label_box, label::cap_box(*baseline, *size)),
                    "{panel}: GO overlaps {content} in {texts:?}"
                );
            }
        }
    }
}
