//! Lays a press effect over the finished picture of a key that does not draw its own.

use base64::{engine::general_purpose::STANDARD, Engine as _};
use sd_protocol::{ImageSource, Outbound};
use tiny_skia::Pixmap;

use super::svg::Svg;
use super::trigger_face::PressEffect;
use super::Layer;
use crate::outbound::{KeyUpdate, COMPOSITED};
use crate::style::Rgb;

#[must_use]
pub fn stage(mut update: KeyUpdate, effect: PressEffect, colour: Rgb, frame: u8) -> KeyUpdate {
    let mut staged = false;
    for command in &mut update.commands {
        let Outbound::SetImage { payload, .. } = command else {
            continue;
        };
        let ImageSource::Base64(uri) = &payload.image else {
            continue;
        };
        let Some(pixmap) = uri
            .strip_prefix("data:image/png;base64,")
            .and_then(|encoded| STANDARD.decode(encoded).ok())
            .and_then(|png| Pixmap::decode_png(&png).ok())
        else {
            continue;
        };
        let mut svg = Svg::new();
        effect.draw(&mut svg, colour, frame);
        if let Ok(image) = svg.finish().png_image_over(&[Layer::opaque(&pixmap)]) {
            payload.image = image;
            staged = true;
        }
    }
    if staged {
        let digest = update.digest.trim_start_matches(COMPOSITED);
        update.digest = format!("{COMPOSITED}{digest}~press{frame}");
    }
    update
}
