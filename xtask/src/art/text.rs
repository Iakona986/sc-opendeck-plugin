//! Pillow 10.2's TrueType text with raqm layout: lengths, boxes and glyph masks.
#![allow(clippy::unnecessary_cast, clippy::useless_conversion)] // FreeType's `FT_Pos` is 32 bits on Windows.

use std::path::Path;
use std::rc::Rc;

use anyhow::{anyhow, Context as _, Result};
use freetype::face::LoadFlag;

use super::image::{Gray, Rgba};

/// The vertical point of the text that lands on the given `y`; the left edge lands on `x`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Anchor {
    /// Pillow's `la`.
    Ascender,
    /// Pillow's `ls`.
    Baseline,
}

/// FreeType's `PIXEL`: 26.6 fixed point rounded to whole pixels.
fn pixel(x: i64) -> i64 {
    ((x + 32) & -64) >> 6
}

/// FreeType's `FT_MulDiv`: rounds to nearest, symmetric in sign.
fn mul_div(a: i64, b: i64, c: i64) -> i64 {
    let sign = if (a < 0) != (b < 0) { -1 } else { 1 };
    sign * ((a.abs() * b.abs() + c / 2) / c)
}

struct Glyph {
    index: u32,
    x_advance: i64,
    x_offset: i64,
}

pub struct Typeface {
    library: freetype::Library,
    data: Rc<Vec<u8>>,
}

impl Typeface {
    pub fn load(path: &Path) -> Result<Self> {
        let data = std::fs::read(path).with_context(|| {
            format!(
                "{} is missing; it is the plugin's own Saira Condensed, bundled with the crate",
                path.display()
            )
        })?;
        let library = freetype::Library::init().context("starting FreeType")?;
        Ok(Typeface {
            library,
            data: Rc::new(data),
        })
    }

    /// `ImageFont.truetype(path, size)`.
    pub fn at(&self, size: u32) -> Result<Font> {
        // clone: FreeType keeps its own handle on the font bytes.
        let face = self.library.new_memory_face(Rc::clone(&self.data), 0)?;
        face.set_pixel_sizes(0, size)?;
        Ok(Font {
            face,
            data: Rc::clone(&self.data),
        })
    }
}

pub struct Font {
    face: freetype::Face,
    data: Rc<Vec<u8>>,
}

impl Font {
    fn metrics(&self) -> Result<freetype::ffi::FT_Size_Metrics> {
        self.face
            .size_metrics()
            .ok_or_else(|| anyhow!("the font has no size"))
    }

    /// Shapes as raqm does through hb-ft: FreeType's unhinted advances plus GPOS adjustments.
    fn layout(&self, text: &str) -> Result<Vec<Glyph>> {
        let metrics = self.metrics()?;
        let shaper = rustybuzz::Face::from_slice(&self.data, 0).context("parsing the font")?;
        let upem = i64::from(self.face.em_size());
        let x_scale = (metrics.x_scale as i64 * upem + (1 << 15)) >> 16;
        let x_mult = (x_scale << 16) / upem;
        let em = |v: i64| (v * x_mult + 32768) >> 16;

        let mut buffer = rustybuzz::UnicodeBuffer::new();
        buffer.push_str(text);
        buffer.guess_segment_properties();
        let shaped = rustybuzz::shape(&shaper, &[], buffer);
        Ok(shaped
            .glyph_infos()
            .iter()
            .zip(shaped.glyph_positions())
            .map(|(info, position)| {
                let units = i64::from(
                    shaper
                        .glyph_hor_advance(rustybuzz::ttf_parser::GlyphId(info.glyph_id as u16))
                        .unwrap_or(0),
                );
                let advance = (mul_div(units, metrics.x_scale as i64, 64) + (1 << 9)) >> 10;
                let kern = i64::from(position.x_advance) - units;
                Glyph {
                    index: info.glyph_id,
                    x_advance: advance + em(kern),
                    x_offset: em(i64::from(position.x_offset)),
                }
            })
            .collect())
    }

    /// `FreeTypeFont.getlength`.
    pub fn length(&self, text: &str) -> Result<f64> {
        let total: i64 = self.layout(text)?.iter().map(|g| g.x_advance).sum();
        Ok(total as f64 / 64.0)
    }

    /// `bounding_box_and_anchors`: the size and the offset of the box from the anchor.
    fn bounds(&self, glyphs: &[Glyph], anchor: Anchor) -> Result<((i64, i64), (i64, i64))> {
        let (mut position, mut x_min, mut x_max, mut y_min, mut y_max) =
            (0i64, 0i64, 0i64, 0i64, 0i64);
        for glyph in glyphs {
            let px = pixel(position + glyph.x_offset);
            position += glyph.x_advance;
            x_max = x_max.max(pixel(position));
            self.face.load_glyph(glyph.index, LoadFlag::DEFAULT)?;
            let outline = self.face.glyph().get_glyph()?;
            let cbox = outline.get_cbox(freetype::ffi::FT_GLYPH_BBOX_PIXELS);
            x_max = x_max.max(i64::from(cbox.xMax) + px);
            x_min = x_min.min(i64::from(cbox.xMin) + px);
            y_max = y_max.max(i64::from(cbox.yMax));
            y_min = y_min.min(i64::from(cbox.yMin));
        }
        let y_anchor = if glyphs.is_empty() {
            0
        } else {
            match anchor {
                Anchor::Ascender => pixel(self.metrics()?.ascender as i64),
                Anchor::Baseline => 0,
            }
        };
        Ok(((x_max - x_min, y_max - y_min), (x_min, y_anchor - y_max)))
    }

    /// `FreeTypeFont.getbbox(text)` with the default anchor.
    pub fn bbox(&self, text: &str) -> Result<(i64, i64, i64, i64)> {
        let ((width, height), (left, top)) = self.bounds(&self.layout(text)?, Anchor::Ascender)?;
        Ok((left, top, left + width, top + height))
    }

    /// `FreeTypeFont.getmask2(text, "L", anchor=…, start=…)`: the mask and its offset.
    pub fn mask(
        &self,
        text: &str,
        anchor: Anchor,
        start: (f64, f64),
    ) -> Result<(Gray, (i64, i64))> {
        let glyphs = self.layout(text)?;
        let ((width, height), offset) = self.bounds(&glyphs, anchor)?;
        let width = (width as f64 + start.0).ceil() as usize;
        let height = (height as f64 + start.1).ceil() as usize;
        let mut mask = Gray::new(width, height, 0);
        if width == 0 || height == 0 {
            return Ok((mask, offset));
        }

        let (mut pen, mut x_min, mut y_max) = (0i64, 0i64, 0i64);
        for glyph in &glyphs {
            let px = pixel(pen + glyph.x_offset);
            self.face
                .load_glyph(glyph.index, LoadFlag::DEFAULT | LoadFlag::RENDER)?;
            let slot = self.face.glyph();
            y_max = y_max.max(i64::from(slot.bitmap_top()));
            x_min = x_min.min(i64::from(slot.bitmap_left()) + px);
            pen += glyph.x_advance;
        }

        let mut x = (((-x_min) as f64 + start.0) * 64.0) as i64;
        let y = (((-y_max) as f64 - start.1) * 64.0) as i64;
        for glyph in &glyphs {
            let px = pixel(x + glyph.x_offset);
            let py = pixel(y);
            self.face
                .load_glyph(glyph.index, LoadFlag::DEFAULT | LoadFlag::RENDER)?;
            let slot = self.face.glyph();
            let bitmap = slot.bitmap();
            let left = px + i64::from(slot.bitmap_left());
            let top = -(py + i64::from(slot.bitmap_top()));
            let columns = i64::from(bitmap.width());
            let pitch = i64::from(bitmap.pitch());
            let buffer = bitmap.buffer();
            let first = if left < 0 { -left } else { 0 };
            let last = if left + columns > width as i64 {
                width as i64 - left
            } else {
                columns
            };
            for row in 0..i64::from(bitmap.rows()) {
                let yy = top + row;
                if yy < 0 || yy >= height as i64 {
                    continue;
                }
                for k in first..last {
                    let source = u32::from(buffer[(row * pitch + k) as usize]);
                    if source == 0 {
                        continue;
                    }
                    let target = &mut mask.pixels[yy as usize * width + (left + k) as usize];
                    *target = if *target > 0 {
                        let tmp = u32::from(*target) * (255 - source) + 128;
                        (source + ((tmp + (tmp >> 8)) >> 8)).min(255) as u8
                    } else {
                        source as u8
                    };
                }
            }
            x += glyph.x_advance;
        }
        Ok((mask, offset))
    }
}

impl Rgba {
    /// `ImageDraw.text(xy, text, fill=ink, font=font, anchor=…)`.
    pub fn draw_text(
        &mut self,
        xy: (f64, f64),
        text: &str,
        font: &Font,
        anchor: Anchor,
        ink: [u8; 4],
    ) -> Result<()> {
        let coord = (xy.0.trunc(), xy.1.trunc());
        let start = (xy.0 - coord.0, xy.1 - coord.1);
        let (mask, offset) = font.mask(text, anchor, start)?;
        self.fill_through(
            ink,
            &mask,
            coord.0 as i64 + offset.0,
            coord.1 as i64 + offset.1,
        );
        Ok(())
    }
}
