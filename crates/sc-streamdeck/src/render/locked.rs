//! The face every game key shows while the game refuses the telemetry passphrase.

use std::sync::OnceLock;

use sd_protocol::ImageSource;

use super::svg::{Anchor, Svg};
use crate::keys::ActionKind;
use crate::style::Rgb;

const FILL: Rgb = Rgb(0x1c, 0x14, 0x04);
const EDGE: Rgb = Rgb(0xf0, 0xa0, 0x20);
const TEXT: Rgb = Rgb(0xff, 0xe2, 0xb0);

/// Keys that need the game; page tabs and dials keep their own faces.
#[must_use]
pub fn shows_lock(kind: &ActionKind) -> bool {
    !matches!(
        kind,
        ActionKind::PageNav
            | ActionKind::Other(_)
            | ActionKind::EncoderMasterMode
            | ActionKind::EncoderInstruments
            | ActionKind::EncoderNavigation
            | ActionKind::EncoderPilot
            | ActionKind::EncoderMission
            | ActionKind::EncoderGame
            | ActionKind::EncoderShip
    )
}

/// Drawn once; every locked key shows the same picture.
#[must_use]
pub fn image() -> Option<ImageSource> {
    static IMAGE: OnceLock<Option<ImageSource>> = OnceLock::new();
    IMAGE
        .get_or_init(|| {
            let mut svg = Svg::new();
            svg.raw(&format!(
                r#"<rect x="5" y="5" width="134" height="134" rx="16" fill="{FILL}" stroke="{EDGE}" stroke-width="6"/><path d="M58 58 v-12 a14 14 0 0 1 28 0 v12" fill="none" stroke="{EDGE}" stroke-width="7"/><rect x="50" y="56" width="44" height="34" rx="5" fill="{EDGE}"/><circle cx="72" cy="70" r="5" fill="{FILL}"/><rect x="70" y="72" width="4" height="10" fill="{FILL}"/>"#
            ));
            svg.text(72.0, 118.0, 20.0, TEXT, Anchor::Middle, "PASSPHRASE", None);
            svg.finish().png_image(None).ok()
        })
        .clone()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_locked_face_renders() {
        assert!(image().is_some());
    }

    #[test]
    fn game_keys_lock_and_navigation_keeps_its_face() {
        assert!(shows_lock(&ActionKind::Trigger));
        assert!(shows_lock(&ActionKind::Status));
        assert!(shows_lock(&ActionKind::Gauge));
        assert!(!shows_lock(&ActionKind::PageNav));
        assert!(!shows_lock(&ActionKind::EncoderShip));
    }
}
