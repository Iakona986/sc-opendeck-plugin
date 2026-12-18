//! The INOP face a key shows when it is pressed while the game is not connected.

use std::sync::OnceLock;

use sd_protocol::ImageSource;

use super::svg::{Anchor, Svg};
use crate::style::Rgb;

const FILL: Rgb = Rgb(0x4a, 0x0c, 0x10);
const EDGE: Rgb = Rgb(0xff, 0x41, 0x36);
const TEXT: Rgb = Rgb(0xff, 0xd6, 0xd2);

/// Drawn once; every INOP key shows the same picture.
#[must_use]
pub fn image() -> Option<ImageSource> {
    static IMAGE: OnceLock<Option<ImageSource>> = OnceLock::new();
    IMAGE
        .get_or_init(|| {
            let mut svg = Svg::new();
            svg.raw(&format!(
                r#"<rect x="5" y="5" width="134" height="134" rx="16" fill="{FILL}" stroke="{EDGE}" stroke-width="8"/>"#
            ));
            svg.text(72.0, 86.0, 42.0, TEXT, Anchor::Middle, "INOP", None);
            svg.finish().png_image(None).ok()
        })
        .clone()
}

#[cfg(test)]
mod tests {
    #[test]
    fn the_inop_face_renders() {
        assert!(super::image().is_some());
    }
}
