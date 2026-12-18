//! Blood spatter on a transparent canvas; a fixed seed means rising intensity only adds drops.

use super::svg::{n, Svg};
use crate::style::Rgb;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct Spatter {
    pub color: Rgb,
    pub haze: bool,
    pub seed: u32,
}

// Per 144 × 144 of canvas; a wider canvas gets proportionally more.
const DROPS_PER_KEY: f32 = 460.0;

/// Draw the spatter at `intensity` (0 clean – 1 drowned) over a `width` × `height` canvas.
pub fn draw(svg: &mut Svg, width: f32, height: f32, intensity: f32, spatter: &Spatter) {
    if intensity <= 0.0 {
        return;
    }
    let colour = spatter.color;

    if spatter.haze {
        svg.define(&format!(
            r#"<radialGradient id="haze" cx="0.5" cy="0.5" r="0.75"><stop offset="0.35" stop-color="{colour}" stop-opacity="0"/><stop offset="1" stop-color="{colour}" stop-opacity="{:.2}"/></radialGradient>"#,
            0.7 * intensity
        ));
        svg.raw(&format!(
            r#"<rect width="{}" height="{}" fill="url(#haze)"/>"#,
            n(width),
            n(height)
        ));
    }
    svg.rect(
        0.0,
        0.0,
        width,
        height,
        0.0,
        &colour.to_string(),
        0.22 * intensity,
    );

    #[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)] // a small positive count
    let drops = (DROPS_PER_KEY * width * height / (144.0 * 144.0)).round() as u32;
    let mut random = Lcg::new(spatter.seed);
    for _ in 0..drops {
        // Draw every value whether or not the drop shows, so no drop depends on the ones before it.
        let threshold = random.next();
        let (x, y) = (random.next() * width, random.next() * height);
        let size = random.next();
        let shade = random.next();
        let opacity = 0.6 + 0.38 * random.next();
        let spray: [(f32, f32, f32); 4] =
            std::array::from_fn(|_| (random.next(), random.next(), random.next()));
        if threshold > intensity {
            continue;
        }
        let radius = 0.5 + 1.6 * size * size + 6.5 * size.powi(12);
        let drop = mix(colour, Rgb(0x3a, 0x02, 0x05), 0.45 * shade);
        svg.raw(&format!(
            r#"<circle cx="{}" cy="{}" r="{}" fill="{drop}" fill-opacity="{opacity:.2}"/>"#,
            n(x),
            n(y),
            n(radius)
        ));
        if radius > 3.0 {
            for (angle, distance, droplet) in spray {
                let angle = angle * std::f32::consts::TAU;
                let distance = radius * (1.3 + 1.2 * distance);
                svg.raw(&format!(
                    r#"<circle cx="{}" cy="{}" r="{}" fill="{drop}" fill-opacity="{opacity:.2}"/>"#,
                    n(x + angle.cos() * distance),
                    n(y + angle.sin() * distance),
                    n(0.6 + radius * 0.22 * droplet)
                ));
            }
        }
    }
}

struct Lcg(u32);

impl Lcg {
    fn new(seed: u32) -> Self {
        Self(seed.wrapping_mul(2_654_435_761).wrapping_add(0x9e37_79b9))
    }

    fn next(&mut self) -> f32 {
        self.0 = self.0.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
        #[allow(clippy::cast_precision_loss)] // 24 bits fit an f32 exactly
        let value = (self.0 >> 8) as f32 / (1u32 << 24) as f32;
        value
    }
}

fn mix(from: Rgb, to: Rgb, amount: f32) -> Rgb {
    #[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)] // between two u8s
    let channel =
        |a: u8, b: u8| (f32::from(a) + (f32::from(b) - f32::from(a)) * amount).round() as u8;
    Rgb(
        channel(from.0, to.0),
        channel(from.1, to.1),
        channel(from.2, to.2),
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    fn spatter() -> Spatter {
        Spatter {
            color: Rgb(200, 18, 28),
            haze: true,
            seed: 1,
        }
    }

    fn circles(intensity: f32) -> usize {
        let mut svg = Svg::new();
        draw(&mut svg, 144.0, 144.0, intensity, &spatter());
        svg.finish().as_str().matches("<circle").count()
    }

    #[test]
    fn clean_at_zero_and_heavier_as_it_rises() {
        assert_eq!(circles(0.0), 0);
        let some = circles(0.3);
        let lots = circles(1.0);
        assert!(0 < some && some < lots, "{some} then {lots}");
    }

    #[test]
    fn the_same_seed_is_the_same_picture_and_it_only_grows() {
        let picture = |intensity| {
            let mut svg = Svg::new();
            draw(&mut svg, 144.0, 144.0, intensity, &spatter());
            svg.finish().as_str().to_owned()
        };
        assert_eq!(picture(0.5), picture(0.5));
        let early = picture(0.4);
        let later = picture(0.8);
        for drop in early.split("<circle").skip(1) {
            let position = drop.split(" r=").next().expect("a position");
            assert!(later.contains(position), "a drop vanished: {position}");
        }
    }
}
