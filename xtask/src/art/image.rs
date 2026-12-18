//! RGBA and greyscale images with Pillow's conversions, blends, pastes and PNG input and output.

use std::path::Path;

use anyhow::{bail, Context as _, Result};

/// Pillow's `DIV255`: rounds `value / 255` with shifts.
fn div255(value: u32) -> u8 {
    let tmp = value + 128;
    (((tmp >> 8) + tmp) >> 8) as u8
}

fn blend_channel(mask: u8, out: u8, ink: u8) -> u8 {
    div255(u32::from(out) * u32::from(255 - mask) + u32::from(ink) * u32::from(mask))
}

/// Pillow's RGBA image; an RGB image is one whose alpha is held at 255.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Rgba {
    pub width: usize,
    pub height: usize,
    pub pixels: Vec<[u8; 4]>,
}

/// Pillow's mode `L` image.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Gray {
    pub width: usize,
    pub height: usize,
    pub pixels: Vec<u8>,
}

impl Rgba {
    #[must_use]
    pub fn new(width: usize, height: usize, colour: [u8; 4]) -> Self {
        Rgba {
            width,
            height,
            pixels: vec![colour; width * height],
        }
    }

    pub fn load(path: &Path) -> Result<Self> {
        let bytes = std::fs::read(path).with_context(|| format!("reading {}", path.display()))?;
        let mut decoder = png::Decoder::new(std::io::Cursor::new(bytes));
        decoder.set_transformations(png::Transformations::normalize_to_color8());
        let mut reader = decoder
            .read_info()
            .with_context(|| format!("decoding {}", path.display()))?;
        let mut buffer = vec![
            0;
            reader
                .output_buffer_size()
                .context("the PNG is too large to decode")?
        ];
        let info = reader
            .next_frame(&mut buffer)
            .with_context(|| format!("decoding {}", path.display()))?;
        let data = &buffer[..info.buffer_size()];
        let pixels: Vec<[u8; 4]> = match info.color_type {
            png::ColorType::Rgba => data
                .as_chunks::<4>()
                .0
                .iter()
                .map(|p| [p[0], p[1], p[2], p[3]])
                .collect(),
            png::ColorType::Rgb => data
                .as_chunks::<3>()
                .0
                .iter()
                .map(|p| [p[0], p[1], p[2], 255])
                .collect(),
            png::ColorType::GrayscaleAlpha => data
                .as_chunks::<2>()
                .0
                .iter()
                .map(|p| [p[0], p[0], p[0], p[1]])
                .collect(),
            png::ColorType::Grayscale => data.iter().map(|&g| [g, g, g, 255]).collect(),
            png::ColorType::Indexed => bail!("{} kept its palette after expansion", path.display()),
        };
        Ok(Rgba {
            width: info.width as usize,
            height: info.height as usize,
            pixels,
        })
    }

    pub fn save(&self, path: &Path) -> Result<()> {
        if let Some(parent) = path.parent() {
            std::fs::create_dir_all(parent)
                .with_context(|| format!("creating {}", parent.display()))?;
        }
        let file =
            std::fs::File::create(path).with_context(|| format!("writing {}", path.display()))?;
        let mut encoder = png::Encoder::new(
            std::io::BufWriter::new(file),
            self.width as u32,
            self.height as u32,
        );
        encoder.set_color(png::ColorType::Rgba);
        encoder.set_depth(png::BitDepth::Eight);
        let mut writer = encoder
            .write_header()
            .with_context(|| format!("writing {}", path.display()))?;
        writer
            .write_image_data(self.pixels.as_flattened())
            .with_context(|| format!("writing {}", path.display()))?;
        writer
            .finish()
            .with_context(|| format!("writing {}", path.display()))
    }

    /// `convert("RGB")`: the alpha is dropped, not composited.
    #[must_use]
    pub fn opaque(mut self) -> Self {
        for pixel in &mut self.pixels {
            pixel[3] = 255;
        }
        self
    }

    /// `convert("L")`, ITU-R 601-2 luma in Pillow's fixed point.
    #[must_use]
    pub fn luma(&self) -> Gray {
        Gray {
            width: self.width,
            height: self.height,
            pixels: self
                .pixels
                .iter()
                .map(|p| {
                    ((u32::from(p[0]) * 19595
                        + u32::from(p[1]) * 38470
                        + u32::from(p[2]) * 7471
                        + 0x8000)
                        >> 16) as u8
                })
                .collect(),
        }
    }

    #[must_use]
    pub fn alpha(&self) -> Gray {
        Gray {
            width: self.width,
            height: self.height,
            pixels: self.pixels.iter().map(|p| p[3]).collect(),
        }
    }

    /// `Image.blend`: single-precision interpolation, truncated, over every byte.
    #[must_use]
    pub fn blend(&self, other: &Rgba, alpha: f32) -> Rgba {
        if alpha == 0.0 {
            return self.clone();
        }
        if alpha == 1.0 {
            return other.clone();
        }
        let pixels = self
            .pixels
            .iter()
            .zip(&other.pixels)
            .map(|(a, b)| {
                std::array::from_fn(|i| {
                    (f32::from(a[i]) + alpha * (i32::from(b[i]) - i32::from(a[i])) as f32) as u8
                })
            })
            .collect();
        Rgba {
            width: self.width,
            height: self.height,
            pixels,
        }
    }

    /// `Image.eval` on an RGB image: one lookup for the colour channels.
    #[must_use]
    pub fn map_colour(mut self, function: impl Fn(u8) -> u8) -> Self {
        let table: Vec<u8> = (0..=255).map(function).collect();
        for pixel in &mut self.pixels {
            for channel in &mut pixel[..3] {
                *channel = table[usize::from(*channel)];
            }
        }
        self
    }

    /// `Image.alpha_composite(self, over)` for two images of one size.
    #[must_use]
    pub fn composite(&self, over: &Rgba) -> Rgba {
        const BITS: u32 = 7;
        let shift255 = |a: u32| ((a >> 8) + a) >> 8;
        let pixels = self
            .pixels
            .iter()
            .zip(&over.pixels)
            .map(|(dst, src)| {
                if src[3] == 0 {
                    return *dst;
                }
                let (sa, da) = (u32::from(src[3]), u32::from(dst[3]));
                let blend = da * (255 - sa);
                let outa255 = sa * 255 + blend;
                let coef1 = sa * 255 * 255 * (1 << BITS) / outa255;
                let coef2 = 255 * (1 << BITS) - coef1;
                let channel = |i: usize| {
                    let tmp = u32::from(src[i]) * coef1 + u32::from(dst[i]) * coef2;
                    (shift255(tmp + (0x80 << BITS)) >> BITS) as u8
                };
                [
                    channel(0),
                    channel(1),
                    channel(2),
                    shift255(outa255 + 0x80) as u8,
                ]
            })
            .collect();
        Rgba {
            width: self.width,
            height: self.height,
            pixels,
        }
    }

    /// `ImagingFill2` through an `L` mask whose top left lands on `(x, y)`.
    pub fn fill_through(&mut self, ink: [u8; 4], mask: &Gray, x: i64, y: i64) {
        self.for_overlap(mask.width, mask.height, x, y, |out, sx, sy| {
            let m = mask.pixels[sy * mask.width + sx];
            for i in 0..4 {
                let mut channel_mask = m;
                if i != 3 && channel_mask != 0 && out[3] == 0 {
                    channel_mask = 255;
                }
                out[i] = blend_channel(channel_mask, out[i], ink[i]);
            }
        });
    }

    /// `Image.paste(source, (x, y), mask)` with an `L` mask the size of `source`.
    pub fn paste_through(&mut self, source: &Rgba, mask: &Gray, x: i64, y: i64) {
        self.for_overlap(source.width, source.height, x, y, |out, sx, sy| {
            let m = mask.pixels[sy * mask.width + sx];
            let from = source.pixels[sy * source.width + sx];
            for i in 0..4 {
                out[i] = blend_channel(m, out[i], from[i]);
            }
        });
    }

    fn for_overlap(
        &mut self,
        width: usize,
        height: usize,
        x: i64,
        y: i64,
        mut each: impl FnMut(&mut [u8; 4], usize, usize),
    ) {
        let x0 = x.max(0);
        let y0 = y.max(0);
        let x1 = (x + width as i64).min(self.width as i64);
        let y1 = (y + height as i64).min(self.height as i64);
        for dy in y0..y1 {
            for dx in x0..x1 {
                let out = &mut self.pixels[dy as usize * self.width + dx as usize];
                each(out, (dx - x) as usize, (dy - y) as usize);
            }
        }
    }

    /// `convert("RGBa")`: colour premultiplied by alpha.
    #[must_use]
    pub fn premultiplied(&self) -> Rgba {
        let pixels = self
            .pixels
            .iter()
            .map(|p| {
                let a = u32::from(p[3]);
                let mul = |c: u8| div255(u32::from(c) * a);
                [mul(p[0]), mul(p[1]), mul(p[2]), p[3]]
            })
            .collect();
        Rgba {
            width: self.width,
            height: self.height,
            pixels,
        }
    }

    /// `convert("RGBA")` from `RGBa`.
    #[must_use]
    pub fn unpremultiplied(&self) -> Rgba {
        let pixels = self
            .pixels
            .iter()
            .map(|p| {
                let a = u32::from(p[3]);
                if a == 0 || a == 255 {
                    return *p;
                }
                let div = |c: u8| (255 * u32::from(c) / a).min(255) as u8;
                [div(p[0]), div(p[1]), div(p[2]), p[3]]
            })
            .collect();
        Rgba {
            width: self.width,
            height: self.height,
            pixels,
        }
    }
}

impl Gray {
    #[must_use]
    pub fn new(width: usize, height: usize, value: u8) -> Self {
        Gray {
            width,
            height,
            pixels: vec![value; width * height],
        }
    }

    /// `convert("RGB")`.
    #[must_use]
    pub fn to_rgb(&self) -> Rgba {
        Rgba {
            width: self.width,
            height: self.height,
            pixels: self.pixels.iter().map(|&g| [g, g, g, 255]).collect(),
        }
    }

    /// `getbbox()`: the box `(left, top, right, bottom)` of the non-zero pixels, right and bottom exclusive.
    #[must_use]
    pub fn bbox(&self) -> Option<(usize, usize, usize, usize)> {
        let mut found: Option<(usize, usize, usize, usize)> = None;
        for y in 0..self.height {
            for x in 0..self.width {
                if self.pixels[y * self.width + x] != 0 {
                    found = Some(match found {
                        None => (x, y, x + 1, y + 1),
                        Some((l, t, r, b)) => (l.min(x), t.min(y), r.max(x + 1), b.max(y + 1)),
                    });
                }
            }
        }
        found
    }

    #[must_use]
    pub fn crop(&self, (left, top, right, bottom): (usize, usize, usize, usize)) -> Gray {
        let width = right - left;
        let pixels = (top..bottom)
            .flat_map(|y| {
                self.pixels[y * self.width + left..y * self.width + left + width]
                    .iter()
                    .copied()
            })
            .collect();
        Gray {
            width,
            height: bottom - top,
            pixels,
        }
    }
}
