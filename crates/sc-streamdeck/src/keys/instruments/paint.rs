//! Shared drawing helpers for the dials: ink colours and plain labels.

use crate::render::font::Face as FontFace;
use crate::render::svg::{Anchor, Svg};
use crate::style::{Rgb, Role, Theme};

use super::{Look, Style};

pub(super) struct Ink {
    pub live: bool,
    pub accent: Rgb,
    pub value: Rgb,
    pub label: Rgb,
    pub glass: Rgb,
    pub absent: Rgb,
    pub font: FontFace,
}

impl Ink {
    pub fn new(look: &Look, live: bool) -> Self {
        let theme = Theme::current();
        let accent = if live {
            look.color
        } else {
            theme.get(Role::Absent)
        };
        let (value, label) = match (live, look.style) {
            (false, _) => (
                theme.get(Role::Absent).mix(theme.get(Role::Value), 0.35),
                theme.get(Role::Absent),
            ),
            (true, Style::Hud) => (
                accent.mix(Rgb(255, 255, 255), 0.35),
                theme.get(Role::Face).mix(accent, 0.75),
            ),
            (true, _) => (theme.get(Role::Value), theme.get(Role::Label)),
        };
        Self {
            live,
            accent,
            value,
            label,
            glass: theme.get(Role::Face),
            absent: theme.get(Role::Absent),
            font: look.font,
        }
    }

    pub fn faded(&self, color: Rgb, alpha: f32) -> Rgb {
        self.glass.mix(color, alpha)
    }

    pub fn status(&self, color: Rgb) -> Rgb {
        if self.live {
            color
        } else {
            self.absent
        }
    }
}

pub(super) fn label(
    svg: &mut Svg,
    x: f32,
    baseline: f32,
    size: f32,
    color: Rgb,
    anchor: Anchor,
    text: &str,
) {
    svg.text_in(
        x,
        baseline,
        size,
        color,
        anchor,
        text,
        None,
        FontFace::Condensed,
        false,
    );
}
