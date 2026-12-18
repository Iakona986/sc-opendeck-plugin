//! The master mode dial: it shows the mode and switches it.

use crate::keys::master_mode::{self, Mode};
use crate::keys::KeyInstance;
use crate::outbound::KeyUpdate;
use crate::render::svg::{n, Anchor, Svg};
use crate::style::{palette, Role, Theme};
use crate::tick::RenderContext;

use super::paint::{label, Ink};
use super::{publish, segment, Look, Marks, W};

pub const NAV_ACTION: &str = "v_master_mode_set_nav";
pub const SCM_ACTION: &str = "v_master_mode_set_scm";
pub const CYCLE_ACTION: &str = "v_master_mode_cycle";

#[must_use]
pub fn render_master_mode(
    context: &str,
    key: &KeyInstance,
    ctx: &RenderContext<'_>,
    already_showing: impl FnOnce(&str) -> bool,
) -> Option<KeyUpdate> {
    let look = Look::from_settings(&key.settings);
    let reading = ctx.frame.and_then(master_mode::reading);
    let marks = Marks::of(ctx);
    let stale = marks.veiled();
    let digest = format!(
        "mmdial{reading:?}\u{1f}{}\u{1f}{}",
        marks.digest(),
        look.digest()
    );
    if already_showing(&digest) {
        return None;
    }
    let document = segment(&look, reading.is_some(), stale, |svg, ink| {
        modes(svg, ink, &look, reading);
    });
    publish(context, key, digest, &document, marks)
}

fn modes(svg: &mut Svg, ink: &Ink, look: &Look, reading: Option<(Mode, bool)>) {
    let theme = Theme::current();
    label(
        svg,
        10.0,
        15.0,
        11.0,
        ink.label,
        Anchor::Start,
        "MASTER MODE",
    );
    let (mode, spooled) = reading.map_or((Mode::Unknown, false), |(mode, spooled)| (mode, spooled));
    let status = match reading {
        None => ("—", ink.label),
        Some((Mode::Smp, _)) => ("SMP", ink.value),
        Some((_, true)) => ("READY", theme.get(Role::Ready)),
        Some((_, false)) => ("SPOOLING", palette::WARN),
    };
    label(
        svg,
        W - 10.0,
        15.0,
        11.0,
        ink.status(status.1),
        Anchor::End,
        status.0,
    );

    for (left, name, this, color) in [
        (10.0, "SCM", Mode::Scm, theme.get(Role::Caution)),
        (104.0, "NAV", Mode::Nav, look.color),
    ] {
        let active = mode == this && ink.live;
        let color = ink.status(color);
        if active {
            let opacity = if spooled { 0.9 } else { 0.45 };
            svg.raw(&format!(
                r#"<rect x="{}" y="26" width="86" height="44" rx="6" fill="{color}" fill-opacity="{}"/>"#,
                n(left),
                n(opacity)
            ));
        } else {
            svg.raw(&format!(
                r#"<rect x="{}" y="26" width="86" height="44" rx="6" fill="none" stroke="{}" stroke-width="1.5"/>"#,
                n(left + 0.75),
                ink.faded(color, 0.55)
            ));
        }
        let text = if active {
            theme.get(Role::Face)
        } else {
            ink.faded(color, 0.9)
        };
        svg.text_in(
            left + 43.0,
            56.0,
            20.0,
            text,
            Anchor::Middle,
            name,
            None,
            ink.font,
            false,
        );
    }
    svg.raw(&format!(
        r#"<path d="M10 86.5L16 83V90Z M190 86.5L184 83V90Z" fill="{}"/>"#,
        ink.label
    ));
    label(svg, 20.0, 90.0, 10.0, ink.label, Anchor::Start, "SCM");
    label(
        svg,
        W / 2.0,
        90.0,
        10.0,
        ink.label,
        Anchor::Middle,
        "PUSH CYCLES",
    );
    label(svg, W - 20.0, 90.0, 10.0, ink.label, Anchor::End, "NAV");
}
