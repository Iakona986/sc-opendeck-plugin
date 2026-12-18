//! Pillow 10.2's Lanczos resize, in its fixed-point convolution.

use super::image::{Gray, Rgba};

const PRECISION_BITS: u32 = 32 - 8 - 2;
const SUPPORT: f64 = 3.0;

fn sinc(x: f64) -> f64 {
    if x == 0.0 {
        return 1.0;
    }
    let x = x * std::f64::consts::PI;
    x.sin() / x
}

fn lanczos(x: f64) -> f64 {
    if (-3.0..3.0).contains(&x) {
        sinc(x) * sinc(x / 3.0)
    } else {
        0.0
    }
}

/// Per output pixel: the first input pixel and the fixed-point weights from there.
fn coefficients(in_size: usize, out_size: usize) -> Vec<(usize, Vec<i32>)> {
    let scale = in_size as f32 as f64 / out_size as f64;
    let filterscale = scale.max(1.0);
    let support = SUPPORT * filterscale;
    (0..out_size)
        .map(|xx| {
            let center = (xx as f64 + 0.5) * scale;
            let ss = 1.0 / filterscale;
            let xmin = ((center - support + 0.5) as i32).max(0);
            let xmax = ((center + support + 0.5) as i32).min(in_size as i32) - xmin;
            let weights: Vec<f64> = (0..xmax)
                .map(|x| lanczos((f64::from(x + xmin) - center + 0.5) * ss))
                .collect();
            let total: f64 = weights.iter().sum();
            let fixed = weights
                .iter()
                .map(|w| {
                    let w = if total == 0.0 { *w } else { w / total };
                    let scaled = w * f64::from(1u32 << PRECISION_BITS);
                    if w < 0.0 {
                        (-0.5 + scaled) as i32
                    } else {
                        (0.5 + scaled) as i32
                    }
                })
                .collect();
            (xmin as usize, fixed)
        })
        .collect()
}

fn clip8(sum: i32) -> u8 {
    (sum >> PRECISION_BITS).clamp(0, 255) as u8
}

fn convolve(values: impl Iterator<Item = u8>, weights: &[i32]) -> u8 {
    let mut sum = 1 << (PRECISION_BITS - 1);
    for (value, weight) in values.zip(weights) {
        sum += i32::from(value) * weight;
    }
    clip8(sum)
}

/// Resamples `channels`-byte pixels stored row-major, horizontal pass first.
fn resize_bytes(
    data: &[u8],
    channels: usize,
    (width, height): (usize, usize),
    (out_width, out_height): (usize, usize),
) -> Vec<u8> {
    let mut data = data.to_vec();
    let mut width_now = width;
    if out_width != width {
        let table = coefficients(width, out_width);
        let mut out = vec![0; out_width * height * channels];
        for y in 0..height {
            for (xx, (xmin, weights)) in table.iter().enumerate() {
                for c in 0..channels {
                    let values =
                        (0..weights.len()).map(|x| data[(y * width + xmin + x) * channels + c]);
                    out[(y * out_width + xx) * channels + c] = convolve(values, weights);
                }
            }
        }
        data = out;
        width_now = out_width;
    }
    if out_height != height {
        let table = coefficients(height, out_height);
        let mut out = vec![0; width_now * out_height * channels];
        for (yy, (ymin, weights)) in table.iter().enumerate() {
            for x in 0..width_now {
                for c in 0..channels {
                    let values = (0..weights.len())
                        .map(|y| data[((ymin + y) * width_now + x) * channels + c]);
                    out[(yy * width_now + x) * channels + c] = convolve(values, weights);
                }
            }
        }
        data = out;
    }
    data
}

impl Gray {
    /// `resize((width, height), Image.LANCZOS)`.
    #[must_use]
    pub fn resize(&self, width: usize, height: usize) -> Gray {
        Gray {
            width,
            height,
            pixels: resize_bytes(&self.pixels, 1, (self.width, self.height), (width, height)),
        }
    }
}

impl Rgba {
    /// `resize((width, height), Image.LANCZOS)`, which Pillow runs on premultiplied colour.
    #[must_use]
    pub fn resize(&self, width: usize, height: usize) -> Rgba {
        if (width, height) == (self.width, self.height) {
            return self.clone();
        }
        let premultiplied = self.premultiplied();
        let bytes = resize_bytes(
            premultiplied.pixels.as_flattened(),
            4,
            (self.width, self.height),
            (width, height),
        );
        Rgba {
            width,
            height,
            pixels: bytes
                .as_chunks::<4>()
                .0
                .iter()
                .map(|p| [p[0], p[1], p[2], p[3]])
                .collect(),
        }
        .unpremultiplied()
    }
}
