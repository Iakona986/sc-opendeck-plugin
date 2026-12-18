//! The "res in" effect drawn over a key's finished picture when the key first appears.

use base64::{engine::general_purpose::STANDARD, Engine as _};
use sd_protocol::{ImageSource, Outbound};
use tiny_skia::{Pixmap, PremultipliedColorU8};

use super::encode_png;
use crate::outbound::{KeyUpdate, COMPOSITED};
use crate::style::{Rgb, Role, Shade, Theme};

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum IntroStyle {
    Off,
    Scan,
    Wipe,
    Squares,
    Dissolve,
    Digital,
    Glitch,
    Iris,
    #[default]
    Power,
    Fade,
    Random,
}

const DRAWN: [IntroStyle; 9] = [
    IntroStyle::Scan,
    IntroStyle::Wipe,
    IntroStyle::Squares,
    IntroStyle::Dissolve,
    IntroStyle::Digital,
    IntroStyle::Glitch,
    IntroStyle::Iris,
    IntroStyle::Power,
    IntroStyle::Fade,
];

impl IntroStyle {
    #[must_use]
    pub fn parse(text: &str) -> Option<Self> {
        Some(match text {
            "off" => IntroStyle::Off,
            "scan" => IntroStyle::Scan,
            "wipe" => IntroStyle::Wipe,
            "squares" => IntroStyle::Squares,
            "dissolve" => IntroStyle::Dissolve,
            "digital" => IntroStyle::Digital,
            "glitch" => IntroStyle::Glitch,
            "iris" => IntroStyle::Iris,
            "power" => IntroStyle::Power,
            "fade" => IntroStyle::Fade,
            "random" => IntroStyle::Random,
            _ => return None,
        })
    }

    /// The style a key plays: [`IntroStyle::Random`] resolved by `seed`, any other style itself.
    #[must_use]
    pub fn resolve(self, seed: u32) -> Self {
        match self {
            IntroStyle::Random => DRAWN[(seed as usize) % DRAWN.len()],
            other => other,
        }
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Speed {
    #[default]
    Fast,
    Normal,
    Slow,
}

impl Speed {
    /// Render passes, 75 ms each.
    #[must_use]
    pub fn frames(self) -> u8 {
        match self {
            Speed::Fast => 6,
            Speed::Normal => 9,
            Speed::Slow => 15,
        }
    }

    #[must_use]
    pub fn parse(text: &str) -> Option<Self> {
        Some(match text {
            "fast" => Speed::Fast,
            "normal" => Speed::Normal,
            "slow" => Speed::Slow,
            _ => return None,
        })
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Direction {
    #[default]
    Down,
    Up,
    Right,
    Left,
}

impl Direction {
    #[must_use]
    pub fn parse(text: &str) -> Option<Self> {
        Some(match text {
            "down" => Direction::Down,
            "up" => Direction::Up,
            "right" => Direction::Right,
            "left" => Direction::Left,
            _ => return None,
        })
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Size {
    Small,
    Medium,
    #[default]
    Large,
}

impl Size {
    fn px(self) -> f32 {
        match self {
            Size::Small => 4.0,
            Size::Medium => 8.0,
            Size::Large => 16.0,
        }
    }

    #[must_use]
    pub fn parse(text: &str) -> Option<Self> {
        Some(match text {
            "small" => Size::Small,
            "medium" => Size::Medium,
            "large" => Size::Large,
            _ => return None,
        })
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Wave {
    Diagonal,
    Rows,
    Columns,
    Scattered,
    #[default]
    Together,
}

impl Wave {
    #[must_use]
    pub fn parse(text: &str) -> Option<Self> {
        Some(match text {
            "diagonal" => Wave::Diagonal,
            "rows" => Wave::Rows,
            "columns" => Wave::Columns,
            "scattered" => Wave::Scattered,
            "together" => Wave::Together,
            _ => return None,
        })
    }

    /// Passes before the key at `column`, `row` starts; `seed` for [`Wave::Scattered`].
    #[must_use]
    pub fn delay(self, column: u32, row: u32, seed: u32) -> u8 {
        let delay = match self {
            Wave::Diagonal => column + row,
            Wave::Rows => row * 2,
            Wave::Columns => column,
            Wave::Scattered => seed % 7,
            Wave::Together => 0,
        };
        u8::try_from(delay.min(14)).unwrap_or(14)
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct IntroConfig {
    pub style: IntroStyle,
    pub speed: Speed,
    pub direction: Direction,
    pub size: Size,
    pub color: Shade,
    pub wave: Wave,
}

impl Default for IntroConfig {
    fn default() -> Self {
        Self {
            style: IntroStyle::default(),
            speed: Speed::default(),
            direction: Direction::default(),
            size: Size::default(),
            color: Shade::Role(Role::Accent),
            wave: Wave::default(),
        }
    }
}

impl IntroConfig {
    /// The sweep's colour under `theme`; a role follows the theme.
    #[must_use]
    pub fn colour_in(&self, theme: &Theme) -> Rgb {
        theme.resolve(self.color)
    }

    #[must_use]
    pub fn is_off(&self) -> bool {
        self.style == IntroStyle::Off
    }

    #[must_use]
    pub fn frames(&self) -> u8 {
        self.speed.frames()
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Playing {
    pub style: IntroStyle,
    pub seed: u32,
}

/// An update with no PNG in it is returned unchanged.
#[must_use]
pub fn stage(
    mut update: KeyUpdate,
    config: &IntroConfig,
    playing: Playing,
    frame: u8,
) -> KeyUpdate {
    if playing.style == IntroStyle::Off {
        return update;
    }
    let mut staged = false;
    for command in &mut update.commands {
        let Outbound::SetImage { payload, .. } = command else {
            continue;
        };
        let ImageSource::Base64(uri) = &payload.image else {
            continue;
        };
        let Some(encoded) = uri.strip_prefix("data:image/png;base64,") else {
            continue;
        };
        let Some(mut pixmap) = STANDARD
            .decode(encoded)
            .ok()
            .and_then(|png| Pixmap::decode_png(&png).ok())
        else {
            continue;
        };
        apply(&mut pixmap, config, playing, frame);
        if let Ok(png) = encode_png(&pixmap) {
            payload.image = ImageSource::png_base64(&STANDARD.encode(png));
            staged = true;
        }
    }
    if staged {
        let digest = update.digest.trim_start_matches(COMPOSITED);
        update.digest = format!("{COMPOSITED}{digest}~intro{frame}");
    }
    update
}

pub fn apply(pixmap: &mut Pixmap, config: &IntroConfig, playing: Playing, frame: u8) {
    let last = config.frames().saturating_sub(1).max(1);
    let t = f32::from(frame.min(last)) / f32::from(last);
    if t >= 1.0 {
        return;
    }
    let colour = config.colour_in(&Theme::current());
    let style = playing.style.resolve(playing.seed);
    if style == IntroStyle::Digital {
        digital(pixmap, config, colour, playing.seed, t);
        return;
    }
    // clone: glitch reads pixels from elsewhere in the original picture
    let source = (style == IntroStyle::Glitch).then(|| pixmap.clone());
    let width = pixmap.width();
    let glow = colour.mix(Rgb(0xff, 0xff, 0xff), 0.6);
    for (index, pixel) in pixmap.pixels_mut().iter_mut().enumerate() {
        #[allow(clippy::cast_possible_truncation, clippy::cast_precision_loss)] // a 144-pixel key
        let (x, y) = ((index as u32 % width) as f32, (index as u32 / width) as f32);
        *pixel = match (style, &source) {
            (IntroStyle::Scan, _) => scan(*pixel, along(config.direction, x, y), t, glow),
            (IntroStyle::Wipe, _) => wipe(*pixel, along(config.direction, x, y), t),
            (IntroStyle::Squares, _) => squares(*pixel, x, y, t, config, colour),
            (IntroStyle::Dissolve, _) => dissolve(*pixel, x, y, t, config, colour, playing.seed),
            (IntroStyle::Glitch, Some(source)) => glitch(source, x, y, t, frame, playing.seed),
            (IntroStyle::Iris, _) => iris(*pixel, x, y, t, glow),
            (IntroStyle::Power, _) => power(*pixel, y, t, frame, glow),
            (IntroStyle::Fade, _) => fade(*pixel, t * t),
            _ => *pixel,
        };
    }
}

fn along(direction: Direction, x: f32, y: f32) -> f32 {
    match direction {
        Direction::Down => y,
        Direction::Up => 143.0 - y,
        Direction::Right => x,
        Direction::Left => 143.0 - x,
    }
}

fn scan(pixel: PremultipliedColorU8, at: f32, t: f32, glow: Rgb) -> PremultipliedColorU8 {
    let line = -10.0 + t * 170.0;
    let distance = (at - line).abs();
    if distance < 5.0 {
        return over(pixel, glow, 0.9 * (1.0 - distance / 5.0));
    }
    if at > line {
        return PremultipliedColorU8::TRANSPARENT;
    }
    #[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)] // a row index
    let dim = if (at as u32).is_multiple_of(3) {
        0.35 * (1.0 - t)
    } else {
        0.0
    };
    scale(pixel, 1.0 - dim)
}

fn wipe(pixel: PremultipliedColorU8, at: f32, t: f32) -> PremultipliedColorU8 {
    let edge = -24.0 + t * 192.0;
    fade(pixel, ((edge - at) / 24.0).clamp(0.0, 1.0))
}

fn squares(
    pixel: PremultipliedColorU8,
    x: f32,
    y: f32,
    t: f32,
    config: &IntroConfig,
    colour: Rgb,
) -> PremultipliedColorU8 {
    let cell = config.size.px().max(6.0) * 1.5;
    let (cx, cy) = ((x / cell).floor(), (y / cell).floor());
    let cells = (144.0 / cell).ceil();
    let order = (cx + cy) / (2.0 * cells - 2.0).max(1.0);
    let local = ((t - order * 0.6) / 0.4).clamp(0.0, 1.0);
    if local <= 0.0 {
        return PremultipliedColorU8::TRANSPARENT;
    }
    let half = cell / 2.0 * local;
    let (dx, dy) = ((x - (cx + 0.5) * cell).abs(), (y - (cy + 0.5) * cell).abs());
    if dx > half || dy > half {
        return PremultipliedColorU8::TRANSPARENT;
    }
    if local < 1.0 && half - dx.max(dy) < 1.2 {
        return over(pixel, colour, 0.8);
    }
    over(pixel, colour, 0.45 * (1.0 - local))
}

fn dissolve(
    pixel: PremultipliedColorU8,
    x: f32,
    y: f32,
    t: f32,
    config: &IntroConfig,
    colour: Rgb,
    seed: u32,
) -> PremultipliedColorU8 {
    let size = config.size.px();
    #[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)] // block coordinates
    let (bx, by) = ((x / size) as u32, (y / size) as u32);
    let since = t - hash(bx, by, seed) * 0.8;
    if since < 0.0 {
        return PremultipliedColorU8::TRANSPARENT;
    }
    over(pixel, colour, 0.7 * (1.0 - since / 0.25).max(0.0))
}

fn digital(pixmap: &mut Pixmap, config: &IntroConfig, colour: Rgb, seed: u32, t: f32) {
    let start = config.size.px() * 3.0;
    #[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)] // 1..=48
    let block = ((start * (1.0 - t).powi(2)).round() as u32).max(1);
    let source = pixmap.clone(); // clone: every block averages the original pixels
    let (width, height) = (pixmap.width(), pixmap.height());
    let tint = 0.5 * (1.0 - t);
    for by in (0..height).step_by(block as usize) {
        for bx in (0..width).step_by(block as usize) {
            let (w, h) = (block.min(width - bx), block.min(height - by));
            let mut sum = [0u32; 4];
            for y in by..by + h {
                for x in bx..bx + w {
                    let p = source
                        .pixel(x, y)
                        .unwrap_or(PremultipliedColorU8::TRANSPARENT);
                    sum[0] += u32::from(p.red());
                    sum[1] += u32::from(p.green());
                    sum[2] += u32::from(p.blue());
                    sum[3] += u32::from(p.alpha());
                }
            }
            let n = (w * h).max(1);
            let average = |sum: u32| u8::try_from(sum / n).unwrap_or(u8::MAX);
            let block_colour = PremultipliedColorU8::from_rgba(
                average(sum[0]),
                average(sum[1]),
                average(sum[2]),
                average(sum[3]),
            )
            .unwrap_or(PremultipliedColorU8::TRANSPARENT);
            let missing = hash(bx / block, by / block, seed) > t * 1.6;
            let shown = if missing {
                PremultipliedColorU8::TRANSPARENT
            } else {
                over(block_colour, colour, tint)
            };
            for y in by..by + h {
                for x in bx..bx + w {
                    pixmap.pixels_mut()[(y * width + x) as usize] = shown;
                }
            }
        }
    }
}

fn glitch(source: &Pixmap, x: f32, y: f32, t: f32, frame: u8, seed: u32) -> PremultipliedColorU8 {
    let calm = 1.0 - t;
    #[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)] // a slice index
    let slice = (y / 9.0) as u32;
    let jolt = hash(slice, u32::from(frame), seed);
    if jolt > t * 1.4 {
        return PremultipliedColorU8::TRANSPARENT;
    }
    let shift = (jolt - 0.5) * 40.0 * calm * calm;
    let split = 6.0 * calm;
    let read = |dx: f32| {
        #[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)] // clamped to the key
        let (sx, sy) = (
            (x + dx).clamp(0.0, 143.0) as u32,
            y.clamp(0.0, 143.0) as u32,
        );
        source
            .pixel(sx, sy)
            .unwrap_or(PremultipliedColorU8::TRANSPARENT)
    };
    let (red, mid, blue) = (read(shift - split), read(shift), read(shift + split));
    let alpha = red.alpha().max(mid.alpha()).max(blue.alpha());
    PremultipliedColorU8::from_rgba(
        red.red().min(alpha),
        mid.green().min(alpha),
        blue.blue().min(alpha),
        alpha,
    )
    .unwrap_or(mid)
}

fn iris(pixel: PremultipliedColorU8, x: f32, y: f32, t: f32, glow: Rgb) -> PremultipliedColorU8 {
    let radius = t * 108.0;
    let distance = ((x - 71.5).powi(2) + (y - 71.5).powi(2)).sqrt();
    let edge = (distance - radius).abs();
    if edge < 3.5 {
        return over(pixel, glow, 0.85 * (1.0 - edge / 3.5));
    }
    if distance > radius {
        PremultipliedColorU8::TRANSPARENT
    } else {
        pixel
    }
}

fn power(
    pixel: PremultipliedColorU8,
    y: f32,
    t: f32,
    frame: u8,
    glow: Rgb,
) -> PremultipliedColorU8 {
    let from_middle = (y - 72.0).abs();
    if t < 0.25 {
        let half = 1.5 + t / 0.25 * 3.0;
        return if from_middle <= half {
            over(PremultipliedColorU8::TRANSPARENT, glow, 1.0)
        } else {
            PremultipliedColorU8::TRANSPARENT
        };
    }
    let opened = ((t - 0.25) / 0.45).min(1.0);
    if from_middle > 4.0 + opened * 72.0 {
        return PremultipliedColorU8::TRANSPARENT;
    }
    let exposure = 1.0 + 0.9 * (1.0 - t);
    let flicker = if frame % 2 == 1 { 0.8 } else { 1.0 };
    scale(over(pixel, glow, 0.35 * (1.0 - t)), exposure * flicker)
}

fn over(pixel: PremultipliedColorU8, colour: Rgb, amount: f32) -> PremultipliedColorU8 {
    let amount = amount.clamp(0.0, 1.0);
    let keep = 1.0 - amount;
    #[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)] // clamped
    let mix = |under: u8, top: u8| {
        (f32::from(under) * keep + f32::from(top) * amount)
            .round()
            .clamp(0.0, 255.0) as u8
    };
    let alpha = mix(pixel.alpha(), 255);
    let channel = |under: u8, top: u8| mix(under, top).min(alpha);
    PremultipliedColorU8::from_rgba(
        channel(pixel.red(), colour.0),
        channel(pixel.green(), colour.1),
        channel(pixel.blue(), colour.2),
        alpha,
    )
    .unwrap_or(pixel)
}

fn scale(pixel: PremultipliedColorU8, factor: f32) -> PremultipliedColorU8 {
    let alpha = pixel.alpha();
    #[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)] // clamped
    let channel = |c: u8| (f32::from(c) * factor).round().clamp(0.0, f32::from(alpha)) as u8;
    PremultipliedColorU8::from_rgba(
        channel(pixel.red()),
        channel(pixel.green()),
        channel(pixel.blue()),
        alpha,
    )
    .unwrap_or(pixel)
}

fn fade(pixel: PremultipliedColorU8, amount: f32) -> PremultipliedColorU8 {
    let amount = amount.clamp(0.0, 1.0);
    #[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)] // clamped
    let channel = |c: u8| (f32::from(c) * amount).round().clamp(0.0, 255.0) as u8;
    PremultipliedColorU8::from_rgba(
        channel(pixel.red()),
        channel(pixel.green()),
        channel(pixel.blue()),
        channel(pixel.alpha()),
    )
    .unwrap_or(pixel)
}

fn hash(x: u32, y: u32, seed: u32) -> f32 {
    let mut h =
        x.wrapping_mul(0x27d4_eb2d) ^ y.wrapping_mul(0x1656_67b1) ^ seed.wrapping_mul(0x9e37_79b9);
    h ^= h >> 15;
    h = h.wrapping_mul(0x85eb_ca6b);
    h ^= h >> 13;
    f32::from(u16::try_from(h & 0xffff).unwrap_or(0)) / 65535.0
}

#[must_use]
pub fn seed_of(context: &str, tick: u64) -> u32 {
    let tick = u32::try_from(tick & 0xffff_ffff).unwrap_or(0);
    context.bytes().fold(0x811c_9dc5_u32 ^ tick, |hash, byte| {
        (hash ^ u32::from(byte)).wrapping_mul(0x0100_0193)
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn picture() -> Pixmap {
        let mut pixmap = Pixmap::new(144, 144).expect("a surface");
        pixmap.fill(tiny_skia::Color::from_rgba8(61, 157, 242, 255));
        pixmap
    }

    fn playing(style: IntroStyle) -> Playing {
        Playing { style, seed: 7 }
    }

    #[test]
    fn intro_colour_follows_the_theme() {
        let red = Rgb(0xff, 0x00, 0x00);
        let theme = Theme::default().with(Role::Accent, red);
        let themed = IntroConfig {
            color: Shade::Role(Role::Accent),
            ..IntroConfig::default()
        };
        assert_eq!(themed.colour_in(&theme), red);
        assert_eq!(IntroConfig::default().colour_in(&theme), red);
        let fixed = IntroConfig {
            color: Shade::Fixed(Rgb(0, 0xff, 0)),
            ..IntroConfig::default()
        };
        assert_eq!(fixed.colour_in(&theme), Rgb(0, 0xff, 0));
    }

    #[test]
    fn every_style_and_speed_starts_dark_and_ends_on_the_picture() {
        for speed in [Speed::Fast, Speed::Normal, Speed::Slow] {
            let config = IntroConfig {
                speed,
                ..IntroConfig::default()
            };
            for style in DRAWN {
                let mut first = picture();
                apply(&mut first, &config, playing(style), 0);
                let lit = first.pixels().iter().filter(|p| p.alpha() > 0).count();
                assert!(
                    lit < 144 * 144 / 4,
                    "{style:?} at {speed:?}: frame 0 shows {lit} pixels"
                );

                let mut last = picture();
                apply(&mut last, &config, playing(style), config.frames() - 1);
                assert!(
                    last == picture(),
                    "{style:?} at {speed:?} ends on the picture"
                );
            }
        }
    }

    #[test]
    fn a_scan_goes_the_way_it_is_told() {
        let half = |direction| {
            let mut pixmap = picture();
            let config = IntroConfig {
                direction,
                ..IntroConfig::default()
            };
            apply(
                &mut pixmap,
                &config,
                playing(IntroStyle::Scan),
                config.frames() / 2,
            );
            pixmap
        };
        let down = half(Direction::Down);
        assert!(down.pixel(72, 10).expect("in bounds").alpha() > 0);
        assert_eq!(down.pixel(72, 140).expect("in bounds").alpha(), 0);
        let left = half(Direction::Left);
        assert!(left.pixel(140, 72).expect("in bounds").alpha() > 0);
        assert_eq!(left.pixel(4, 72).expect("in bounds").alpha(), 0);
    }

    #[test]
    fn random_picks_a_drawn_style_from_the_seed() {
        let picked: std::collections::BTreeSet<String> = (0..60)
            .map(|seed| format!("{:?}", IntroStyle::Random.resolve(seed)))
            .collect();
        assert!(picked.len() > 4, "{picked:?}");
        assert!(!picked.contains("Random") && !picked.contains("Off"));
    }

    #[test]
    fn waves_stagger_as_named() {
        assert_eq!(Wave::Together.delay(3, 1, 5), 0);
        assert_eq!(Wave::Columns.delay(3, 1, 5), 3);
        assert_eq!(Wave::Rows.delay(3, 1, 5), 2);
        assert_eq!(Wave::Diagonal.delay(3, 1, 5), 4);
    }

    #[test]
    fn a_staged_update_is_marked_composited_and_per_frame() {
        let png = encode_png(&picture()).expect("encodes");
        let update = KeyUpdate::new(
            crate::outbound::DrainClass::Gauge,
            "73%",
            vec![Outbound::set_image(
                "k",
                ImageSource::png_base64(&STANDARD.encode(png)),
            )],
        );
        let staged = stage(
            update,
            &IntroConfig::default(),
            playing(IntroStyle::Scan),
            3,
        );
        assert_eq!(staged.digest, format!("{COMPOSITED}73%~intro3"));

        let stock = KeyUpdate::new(
            crate::outbound::DrainClass::Gauge,
            "on",
            vec![Outbound::set_state("k", 1)],
        );
        let stock = stage(stock, &IntroConfig::default(), playing(IntroStyle::Scan), 3);
        assert_eq!(stock.digest, "on");
    }
}
