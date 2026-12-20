//! Compact separable 2-pass premultiplied-alpha RGBA resampler (Lanczos3 & CatmullRom).

use super::RgbaBuffer;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum ResampleFilter {
    Lanczos3,
    CatmullRom,
}

impl ResampleFilter {
    fn support(self) -> f64 {
        match self {
            Self::Lanczos3 => 3.0,
            Self::CatmullRom => 2.0,
        }
    }

    fn eval(self, x: f64) -> f64 {
        let ax = x.abs();
        match self {
            Self::Lanczos3 => {
                if ax < 1e-7 {
                    1.0
                } else if ax < 3.0 {
                    let px = std::f64::consts::PI * ax;
                    let px3 = px / 3.0;
                    (px.sin() / px) * (px3.sin() / px3)
                } else {
                    0.0
                }
            }
            Self::CatmullRom => {
                if ax < 1.0 {
                    0.5 * (3.0 * ax * ax * ax - 5.0 * ax * ax + 2.0)
                } else if ax < 2.0 {
                    0.5 * (-ax * ax * ax + 5.0 * ax * ax - 8.0 * ax + 4.0)
                } else {
                    0.0
                }
            }
        }
    }
}

struct AxisTaps {
    starts: Vec<usize>,
    ranges: Vec<(usize, usize)>,
    weights: Vec<f32>,
}

fn build_taps(src_len: usize, dst_len: usize, filter: ResampleFilter) -> AxisTaps {
    let ratio = src_len as f64 / dst_len as f64;
    let scale = ratio.max(1.0);
    let radius = filter.support() * scale;
    let mut starts = Vec::with_capacity(dst_len);
    let mut ranges = Vec::with_capacity(dst_len);
    let mut weights = Vec::new();
    let mut row_w = Vec::new();

    for dst_i in 0..dst_len {
        let center = (dst_i as f64 + 0.5) * ratio - 0.5;
        let left = ((center - radius).ceil() as isize).max(0) as usize;
        let right = ((center + radius).floor() as isize).min(src_len as isize - 1);
        let offset = weights.len();
        row_w.clear();

        if right < left as isize {
            let nearest = center.round().clamp(0.0, (src_len - 1) as f64) as usize;
            starts.push(nearest);
            weights.push(1.0);
            ranges.push((offset, 1));
            continue;
        }

        let right = right as usize;
        for src_j in left..=right {
            row_w.push(filter.eval((src_j as f64 - center) / scale));
        }

        let first_nz = row_w.iter().position(|w| w.abs() > 1e-12);
        let last_nz = row_w.iter().rposition(|w| w.abs() > 1e-12);
        let (trim_start, trimmed) = match (first_nz, last_nz) {
            (Some(lo), Some(hi)) => (left + lo, &row_w[lo..=hi]),
            _ => {
                let nearest = center.round().clamp(0.0, (src_len - 1) as f64) as usize;
                starts.push(nearest);
                weights.push(1.0);
                ranges.push((offset, 1));
                continue;
            }
        };

        let sum: f64 = trimmed.iter().sum();
        starts.push(trim_start);
        if sum.abs() > 1e-9 {
            let inv = 1.0 / sum;
            for &w in trimmed {
                weights.push((w * inv) as f32);
            }
        } else {
            let uniform = 1.0 / trimmed.len() as f32;
            weights.extend(std::iter::repeat_n(uniform, trimmed.len()));
        }
        ranges.push((offset, trimmed.len()));
    }

    AxisTaps {
        starts,
        ranges,
        weights,
    }
}

#[inline]
fn clamp_u16(v: f32) -> u16 {
    v.round().clamp(0.0, 65535.0) as u16
}

/// Resamples `image` to `(target_width, target_height)` in premultiplied `Rgba<u16>` space
/// using a separable 2-pass filter so semi-transparent icon edges stay free of dark halos.
pub(super) fn resample_premultiplied_rgba(
    image: &RgbaBuffer,
    target_width: u32,
    target_height: u32,
    filter: ResampleFilter,
) -> RgbaBuffer {
    let (src_w_u32, src_h_u32) = image.dimensions();
    if src_w_u32 == 0 || src_h_u32 == 0 || target_width == 0 || target_height == 0 {
        return RgbaBuffer::new(0, 0);
    }
    let src_w = src_w_u32 as usize;
    let src_h = src_h_u32 as usize;
    let dst_w = target_width as usize;
    let dst_h = target_height as usize;

    let h_taps = build_taps(src_w, dst_w, filter);
    let v_taps = build_taps(src_h, dst_h, filter);

    // Pass 1: premultiply each source row into 16-bit space and resample horizontally.
    let mut row_premul = vec![[0.0f32; 4]; src_w];
    let mut horiz = vec![[0u16; 4]; dst_w * src_h];
    let raw = image.as_raw();

    for y in 0..src_h {
        let row_bytes = &raw[y * src_w * 4..(y + 1) * src_w * 4];
        for (dst_px, src_px) in row_premul.iter_mut().zip(row_bytes.as_chunks::<4>().0) {
            let [r, g, b, a] = *src_px;
            let a_u32 = u32::from(a);
            let a16 = a_u32 * 257;
            let premul = |c: u8| -> f32 { ((u32::from(c) * a16 + 127) / 255) as f32 };
            *dst_px = [premul(r), premul(g), premul(b), a16 as f32];
        }

        let dst_row = &mut horiz[y * dst_w..(y + 1) * dst_w];
        for (x, dst_px) in dst_row.iter_mut().enumerate() {
            let start = h_taps.starts[x];
            let (off, len) = h_taps.ranges[x];
            let mut acc = [0.0f32; 4];
            for (src_px, &w) in row_premul[start..start + len]
                .iter()
                .zip(&h_taps.weights[off..off + len])
            {
                acc[0] += src_px[0] * w;
                acc[1] += src_px[1] * w;
                acc[2] += src_px[2] * w;
                acc[3] += src_px[3] * w;
            }
            *dst_px = [
                clamp_u16(acc[0]),
                clamp_u16(acc[1]),
                clamp_u16(acc[2]),
                clamp_u16(acc[3]),
            ];
        }
    }

    // Pass 2: resample vertically row-by-row for cache locality, then unpremultiply to RGBA8.
    let mut acc_row = vec![[0.0f32; 4]; dst_w];
    let mut output = vec![0u8; dst_w * dst_h * 4];

    for y in 0..dst_h {
        acc_row.fill([0.0; 4]);
        let start = v_taps.starts[y];
        let (off, len) = v_taps.ranges[y];
        for (sy, &w) in (start..start + len).zip(&v_taps.weights[off..off + len]) {
            let src_row = &horiz[sy * dst_w..(sy + 1) * dst_w];
            for (acc, src_px) in acc_row.iter_mut().zip(src_row.iter()) {
                acc[0] += f32::from(src_px[0]) * w;
                acc[1] += f32::from(src_px[1]) * w;
                acc[2] += f32::from(src_px[2]) * w;
                acc[3] += f32::from(src_px[3]) * w;
            }
        }

        let dst_bytes = &mut output[y * dst_w * 4..(y + 1) * dst_w * 4];
        for (dst_px, acc) in dst_bytes.as_chunks_mut::<4>().0.iter_mut().zip(&acc_row) {
            let r16 = clamp_u16(acc[0]);
            let g16 = clamp_u16(acc[1]);
            let b16 = clamp_u16(acc[2]);
            let a16 = clamp_u16(acc[3]);
            let a8 = ((u32::from(a16) + 128) / 257).min(255) as u8;
            *dst_px = if a8 == 0 {
                [0, 0, 0, 0]
            } else {
                let a_u32 = u32::from(a16);
                let unpremul = |c16: u16| -> u8 {
                    ((u32::from(c16) * 255 + a_u32 / 2) / a_u32).min(255) as u8
                };
                [unpremul(r16), unpremul(g16), unpremul(b16), a8]
            };
        }
    }

    RgbaBuffer::from_raw(target_width, target_height, output)
        .expect("resampled buffer matches target dimensions")
}
