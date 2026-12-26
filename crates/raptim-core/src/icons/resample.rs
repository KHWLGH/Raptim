//! Fast separable 2-pass premultiplied-alpha RGBA resampler (Lanczos3 & CatmullRom).
//!
//! Uses baseline `x86_64` SSE2 intrinsics in the horizontal/vertical MAC and unpremultiply
//! hot loops so `raptim-core` stays vectorised even under `opt-level = "z"`.

use super::RgbaBuffer;
use std::cell::RefCell;

const TAP_CACHE_SLOTS: usize = 8;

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

struct TapSlot {
    key: (usize, usize, ResampleFilter),
    taps: AxisTaps,
}

/// Per-worker reusable scratch buffers and 8-slot tap cache.
#[derive(Default)]
pub(super) struct ResampleScratch {
    row_premul: Vec<[f32; 4]>,
    horiz: Vec<[f32; 4]>,
    row_opaque: Vec<bool>,
    acc_row: Vec<[f32; 4]>,
    tap_slots: Vec<TapSlot>,
    tap_cursor: usize,
}

impl ResampleScratch {
    fn get_or_build_taps(
        &mut self,
        src_len: usize,
        dst_len: usize,
        filter: ResampleFilter,
        avoid_slot: Option<usize>,
    ) -> usize {
        let key = (src_len, dst_len, filter);
        if let Some(pos) = self.tap_slots.iter().position(|slot| slot.key == key) {
            return pos;
        }
        let taps = build_taps(src_len, dst_len, filter);
        if self.tap_slots.len() < TAP_CACHE_SLOTS {
            self.tap_slots.push(TapSlot { key, taps });
            return self.tap_slots.len() - 1;
        }
        if Some(self.tap_cursor) == avoid_slot {
            self.tap_cursor = (self.tap_cursor + 1) % TAP_CACHE_SLOTS;
        }
        let idx = self.tap_cursor;
        self.tap_cursor = (self.tap_cursor + 1) % TAP_CACHE_SLOTS;
        self.tap_slots[idx] = TapSlot { key, taps };
        idx
    }
}

thread_local! {
    static THREAD_SCRATCH: RefCell<ResampleScratch> = RefCell::new(ResampleScratch::default());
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

    debug_assert_eq!(starts.len(), dst_len);
    debug_assert_eq!(ranges.len(), dst_len);
    for (&start, &(off, len)) in starts.iter().zip(&ranges) {
        assert!(len >= 1 && start + len <= src_len && off + len <= weights.len());
    }

    AxisTaps {
        starts,
        ranges,
        weights,
    }
}

#[cfg(target_arch = "x86_64")]
#[inline(always)]
fn premultiply_row(src_bytes: &[u8], dst: &mut [[f32; 4]], bgra: bool) -> bool {
    use std::arch::x86_64::*;

    const INV_255: f32 = 1.0 / 255.0;
    let n = dst.len();
    debug_assert_eq!(src_bytes.len(), n * 4);
    let mut all_opaque = true;

    // SAFETY: SSE2 is baseline on x86_64; `src_bytes` has `n * 4` bytes and `dst` has `n` elements.
    unsafe {
        let zero_i = _mm_setzero_si128();
        let zero_f = _mm_setzero_ps();
        let inv255 = _mm_set1_ps(INV_255);
        let alpha_mask = _mm_castsi128_ps(_mm_set_epi32(-1, 0, 0, 0));
        let sp = src_bytes.as_ptr() as *const i32;
        let dp = dst.as_mut_ptr() as *mut f32;

        let mut i = 0usize;
        while i + 4 <= n {
            let p0 = sp.add(i).read_unaligned();
            let p1 = sp.add(i + 1).read_unaligned();
            let p2 = sp.add(i + 2).read_unaligned();
            let p3 = sp.add(i + 3).read_unaligned();
            if ((p0 & p1 & p2 & p3) as u32 & 0xFF00_0000) == 0xFF00_0000 {
                let packed = _mm_set_epi32(p3, p2, p1, p0);
                let lo16 = _mm_unpacklo_epi8(packed, zero_i);
                let hi16 = _mm_unpackhi_epi8(packed, zero_i);
                let mut f0 = _mm_unpacklo_epi16(lo16, zero_i);
                let mut f1 = _mm_unpackhi_epi16(lo16, zero_i);
                let mut f2 = _mm_unpacklo_epi16(hi16, zero_i);
                let mut f3 = _mm_unpackhi_epi16(hi16, zero_i);
                if bgra {
                    f0 = _mm_shuffle_epi32::<0xC6>(f0);
                    f1 = _mm_shuffle_epi32::<0xC6>(f1);
                    f2 = _mm_shuffle_epi32::<0xC6>(f2);
                    f3 = _mm_shuffle_epi32::<0xC6>(f3);
                }
                _mm_storeu_ps(dp.add(i * 4), _mm_cvtepi32_ps(f0));
                _mm_storeu_ps(dp.add((i + 1) * 4), _mm_cvtepi32_ps(f1));
                _mm_storeu_ps(dp.add((i + 2) * 4), _mm_cvtepi32_ps(f2));
                _mm_storeu_ps(dp.add((i + 3) * 4), _mm_cvtepi32_ps(f3));
                i += 4;
                continue;
            }
            all_opaque = false;
            for k in 0..4 {
                let word = sp.add(i + k).read_unaligned();
                let a = (word as u32) >> 24;
                if a == 0 {
                    _mm_storeu_ps(dp.add((i + k) * 4), zero_f);
                } else {
                    let v = _mm_cvtsi32_si128(word);
                    let v16 = _mm_unpacklo_epi8(v, zero_i);
                    let mut v32 = _mm_unpacklo_epi16(v16, zero_i);
                    if bgra {
                        v32 = _mm_shuffle_epi32::<0xC6>(v32);
                    }
                    let vf = _mm_cvtepi32_ps(v32);
                    if a == 255 {
                        _mm_storeu_ps(dp.add((i + k) * 4), vf);
                    } else {
                        let af = _mm_mul_ps(_mm_shuffle_ps::<0xFF>(vf, vf), inv255);
                        let pm = _mm_mul_ps(vf, af);
                        let res =
                            _mm_or_ps(_mm_andnot_ps(alpha_mask, pm), _mm_and_ps(alpha_mask, vf));
                        _mm_storeu_ps(dp.add((i + k) * 4), res);
                    }
                }
            }
            i += 4;
        }
        while i < n {
            let word = sp.add(i).read_unaligned();
            let a = (word as u32) >> 24;
            if a == 0 {
                all_opaque = false;
                _mm_storeu_ps(dp.add(i * 4), zero_f);
            } else {
                let v = _mm_cvtsi32_si128(word);
                let v16 = _mm_unpacklo_epi8(v, zero_i);
                let mut v32 = _mm_unpacklo_epi16(v16, zero_i);
                if bgra {
                    v32 = _mm_shuffle_epi32::<0xC6>(v32);
                }
                let vf = _mm_cvtepi32_ps(v32);
                if a == 255 {
                    _mm_storeu_ps(dp.add(i * 4), vf);
                } else {
                    all_opaque = false;
                    let af = _mm_mul_ps(_mm_shuffle_ps::<0xFF>(vf, vf), inv255);
                    let pm = _mm_mul_ps(vf, af);
                    let res = _mm_or_ps(_mm_andnot_ps(alpha_mask, pm), _mm_and_ps(alpha_mask, vf));
                    _mm_storeu_ps(dp.add(i * 4), res);
                }
            }
            i += 1;
        }
    }
    all_opaque
}

#[cfg(not(target_arch = "x86_64"))]
#[inline(always)]
fn premultiply_row(src_bytes: &[u8], dst: &mut [[f32; 4]], bgra: bool) -> bool {
    const INV_255: f32 = 1.0 / 255.0;
    let mut all_opaque = true;
    let chunks = src_bytes.as_chunks::<4>().0;
    if bgra {
        for (out, px) in dst.iter_mut().zip(chunks) {
            let a = px[3];
            *out = if a == 255 {
                [f32::from(px[2]), f32::from(px[1]), f32::from(px[0]), 255.0]
            } else if a == 0 {
                all_opaque = false;
                [0.0; 4]
            } else {
                all_opaque = false;
                let af = f32::from(a) * INV_255;
                [
                    f32::from(px[2]) * af,
                    f32::from(px[1]) * af,
                    f32::from(px[0]) * af,
                    f32::from(a),
                ]
            };
        }
    } else {
        for (out, px) in dst.iter_mut().zip(chunks) {
            let a = px[3];
            *out = if a == 255 {
                [f32::from(px[0]), f32::from(px[1]), f32::from(px[2]), 255.0]
            } else if a == 0 {
                all_opaque = false;
                [0.0; 4]
            } else {
                all_opaque = false;
                let af = f32::from(a) * INV_255;
                [
                    f32::from(px[0]) * af,
                    f32::from(px[1]) * af,
                    f32::from(px[2]) * af,
                    f32::from(a),
                ]
            };
        }
    }
    all_opaque
}

#[cfg(target_arch = "x86_64")]
#[inline(always)]
fn horiz_pass_row(row_premul: &[[f32; 4]], dst_row: &mut [[f32; 4]], h_taps: &AxisTaps) {
    use std::arch::x86_64::*;

    let dst_w = dst_row.len();
    debug_assert_eq!(h_taps.starts.len(), dst_w);
    let src_base = row_premul.as_ptr() as *const f32;
    let w_base = h_taps.weights.as_ptr();
    let dst_base = dst_row.as_mut_ptr() as *mut f32;

    // SAFETY: `build_taps` verified `start + len <= row_premul.len()` and
    // `off + len <= h_taps.weights.len()` for every `x < dst_w`; SSE2 is baseline on x86_64.
    unsafe {
        for x in 0..dst_w {
            let start = *h_taps.starts.get_unchecked(x);
            let (off, len) = *h_taps.ranges.get_unchecked(x);
            let mut sp = src_base.add(start * 4);
            let mut wp = w_base.add(off);
            let mut acc0 = _mm_setzero_ps();
            let mut acc1 = _mm_setzero_ps();
            let mut acc2 = _mm_setzero_ps();
            let mut acc3 = _mm_setzero_ps();
            let mut rem = len;
            while rem >= 4 {
                acc0 = _mm_add_ps(acc0, _mm_mul_ps(_mm_loadu_ps(sp), _mm_set1_ps(*wp)));
                acc1 = _mm_add_ps(
                    acc1,
                    _mm_mul_ps(_mm_loadu_ps(sp.add(4)), _mm_set1_ps(*wp.add(1))),
                );
                acc2 = _mm_add_ps(
                    acc2,
                    _mm_mul_ps(_mm_loadu_ps(sp.add(8)), _mm_set1_ps(*wp.add(2))),
                );
                acc3 = _mm_add_ps(
                    acc3,
                    _mm_mul_ps(_mm_loadu_ps(sp.add(12)), _mm_set1_ps(*wp.add(3))),
                );
                sp = sp.add(16);
                wp = wp.add(4);
                rem -= 4;
            }
            let mut acc = _mm_add_ps(_mm_add_ps(acc0, acc1), _mm_add_ps(acc2, acc3));
            while rem > 0 {
                acc = _mm_add_ps(acc, _mm_mul_ps(_mm_loadu_ps(sp), _mm_set1_ps(*wp)));
                sp = sp.add(4);
                wp = wp.add(1);
                rem -= 1;
            }
            _mm_storeu_ps(dst_base.add(x * 4), acc);
        }
    }
}

#[cfg(not(target_arch = "x86_64"))]
#[inline]
fn horiz_pass_row(row_premul: &[[f32; 4]], dst_row: &mut [[f32; 4]], h_taps: &AxisTaps) {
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
        *dst_px = acc;
    }
}

#[cfg(target_arch = "x86_64")]
#[inline(always)]
fn vert_pass_row(
    horiz: &[[f32; 4]],
    ring_mask: Option<usize>,
    dst_w: usize,
    start: usize,
    weights: &[f32],
    acc_row: &mut [[f32; 4]],
) {
    use std::arch::x86_64::*;

    debug_assert!(!weights.is_empty());
    debug_assert_eq!(acc_row.len(), dst_w);
    let acc_base = acc_row.as_mut_ptr() as *mut f32;
    let slot_of = |row: usize| match ring_mask {
        Some(mask) => row & mask,
        None => row,
    };

    // SAFETY: every `(start + k)` slot is populated inside `horiz` before this call;
    // `acc_row.len() == dst_w`; SSE2 is baseline on x86_64.
    unsafe {
        // First tap initializes `acc_row` directly without a separate zeroing pass.
        let w0 = _mm_set1_ps(*weights.get_unchecked(0));
        let src0 = horiz.as_ptr().add(slot_of(start) * dst_w) as *const f32;
        let mut x = 0usize;
        while x + 4 <= dst_w {
            _mm_storeu_ps(
                acc_base.add(x * 4),
                _mm_mul_ps(_mm_loadu_ps(src0.add(x * 4)), w0),
            );
            _mm_storeu_ps(
                acc_base.add((x + 1) * 4),
                _mm_mul_ps(_mm_loadu_ps(src0.add((x + 1) * 4)), w0),
            );
            _mm_storeu_ps(
                acc_base.add((x + 2) * 4),
                _mm_mul_ps(_mm_loadu_ps(src0.add((x + 2) * 4)), w0),
            );
            _mm_storeu_ps(
                acc_base.add((x + 3) * 4),
                _mm_mul_ps(_mm_loadu_ps(src0.add((x + 3) * 4)), w0),
            );
            x += 4;
        }
        while x < dst_w {
            _mm_storeu_ps(
                acc_base.add(x * 4),
                _mm_mul_ps(_mm_loadu_ps(src0.add(x * 4)), w0),
            );
            x += 1;
        }

        for (k, &w) in weights.iter().enumerate().skip(1) {
            let wv = _mm_set1_ps(w);
            let src = horiz.as_ptr().add(slot_of(start + k) * dst_w) as *const f32;
            let mut x = 0usize;
            while x + 4 <= dst_w {
                let a0 = _mm_loadu_ps(acc_base.add(x * 4));
                _mm_storeu_ps(
                    acc_base.add(x * 4),
                    _mm_add_ps(a0, _mm_mul_ps(_mm_loadu_ps(src.add(x * 4)), wv)),
                );
                let a1 = _mm_loadu_ps(acc_base.add((x + 1) * 4));
                _mm_storeu_ps(
                    acc_base.add((x + 1) * 4),
                    _mm_add_ps(a1, _mm_mul_ps(_mm_loadu_ps(src.add((x + 1) * 4)), wv)),
                );
                let a2 = _mm_loadu_ps(acc_base.add((x + 2) * 4));
                _mm_storeu_ps(
                    acc_base.add((x + 2) * 4),
                    _mm_add_ps(a2, _mm_mul_ps(_mm_loadu_ps(src.add((x + 2) * 4)), wv)),
                );
                let a3 = _mm_loadu_ps(acc_base.add((x + 3) * 4));
                _mm_storeu_ps(
                    acc_base.add((x + 3) * 4),
                    _mm_add_ps(a3, _mm_mul_ps(_mm_loadu_ps(src.add((x + 3) * 4)), wv)),
                );
                x += 4;
            }
            while x < dst_w {
                let a0 = _mm_loadu_ps(acc_base.add(x * 4));
                _mm_storeu_ps(
                    acc_base.add(x * 4),
                    _mm_add_ps(a0, _mm_mul_ps(_mm_loadu_ps(src.add(x * 4)), wv)),
                );
                x += 1;
            }
        }
    }
}

#[cfg(not(target_arch = "x86_64"))]
#[inline]
fn vert_pass_row(
    horiz: &[[f32; 4]],
    ring_mask: Option<usize>,
    dst_w: usize,
    start: usize,
    weights: &[f32],
    acc_row: &mut [[f32; 4]],
) {
    let slot_of = |row: usize| match ring_mask {
        Some(mask) => row & mask,
        None => row,
    };
    let w0 = weights[0];
    let s0 = slot_of(start);
    let src0 = &horiz[s0 * dst_w..(s0 + 1) * dst_w];
    for (acc, s) in acc_row.iter_mut().zip(src0) {
        *acc = [s[0] * w0, s[1] * w0, s[2] * w0, s[3] * w0];
    }
    for (k, &w) in weights.iter().enumerate().skip(1) {
        let sk = slot_of(start + k);
        let src = &horiz[sk * dst_w..(sk + 1) * dst_w];
        for (acc, s) in acc_row.iter_mut().zip(src) {
            acc[0] += s[0] * w;
            acc[1] += s[1] * w;
            acc[2] += s[2] * w;
            acc[3] += s[3] * w;
        }
    }
}

#[cfg(target_arch = "x86_64")]
#[inline(always)]
fn unpremul_row(acc_row: &[[f32; 4]], dst_bytes: &mut [u8], all_opaque: bool) {
    use std::arch::x86_64::*;

    let n = acc_row.len();
    let dst_pxs = dst_bytes.as_chunks_mut::<4>().0;
    debug_assert_eq!(n, dst_pxs.len());

    // SAFETY: SSE2 is baseline on x86_64.
    unsafe {
        let zero = _mm_setzero_ps();
        let zero_i = _mm_setzero_si128();
        let v255 = _mm_set1_ps(255.0);
        let half = _mm_set1_ps(0.5);
        let opaque_a = _mm_set1_epi32(0xFF00_0000u32 as i32);
        let ap = acc_row.as_ptr() as *const f32;
        let dp = dst_pxs.as_mut_ptr() as *mut u8;

        if all_opaque {
            let mut x = 0usize;
            while x + 4 <= n {
                let i0 = _mm_cvttps_epi32(_mm_add_ps(
                    _mm_min_ps(_mm_max_ps(_mm_loadu_ps(ap.add(x * 4)), zero), v255),
                    half,
                ));
                let i1 = _mm_cvttps_epi32(_mm_add_ps(
                    _mm_min_ps(_mm_max_ps(_mm_loadu_ps(ap.add((x + 1) * 4)), zero), v255),
                    half,
                ));
                let i2 = _mm_cvttps_epi32(_mm_add_ps(
                    _mm_min_ps(_mm_max_ps(_mm_loadu_ps(ap.add((x + 2) * 4)), zero), v255),
                    half,
                ));
                let i3 = _mm_cvttps_epi32(_mm_add_ps(
                    _mm_min_ps(_mm_max_ps(_mm_loadu_ps(ap.add((x + 3) * 4)), zero), v255),
                    half,
                ));
                let p01 = _mm_packs_epi32(i0, i1);
                let p23 = _mm_packs_epi32(i2, i3);
                let u8s = _mm_or_si128(_mm_packus_epi16(p01, p23), opaque_a);
                _mm_storeu_si128(dp.add(x * 4) as *mut __m128i, u8s);
                x += 4;
            }
            while x < n {
                let v = _mm_loadu_ps(ap.add(x * 4));
                let i32s =
                    _mm_cvttps_epi32(_mm_add_ps(_mm_min_ps(_mm_max_ps(v, zero), v255), half));
                let i16s = _mm_packs_epi32(i32s, i32s);
                let u8s = _mm_packus_epi16(i16s, i16s);
                let packed = (_mm_cvtsi128_si32(u8s) as u32) | 0xFF00_0000;
                dst_pxs[x] = packed.to_ne_bytes();
                x += 1;
            }
            return;
        }

        let v254_5 = _mm_set1_ps(254.5);
        let one = _mm_set1_ps(1.0);
        let alpha_lane_mask = _mm_castsi128_ps(_mm_set_epi32(-1, 0, 0, 0));

        let mut x = 0usize;
        while x + 4 <= n {
            let p0 = _mm_loadu_ps(ap.add(x * 4));
            let p1 = _mm_loadu_ps(ap.add((x + 1) * 4));
            let p2 = _mm_loadu_ps(ap.add((x + 2) * 4));
            let p3 = _mm_loadu_ps(ap.add((x + 3) * 4));

            let a01 = _mm_shuffle_ps::<0xFF>(p0, p1);
            let a23 = _mm_shuffle_ps::<0xFF>(p2, p3);
            let alphas = _mm_shuffle_ps::<0x88>(a01, a23);

            let opaque_cmp = _mm_cmpge_ps(alphas, v254_5);
            let opaque_mask = _mm_movemask_ps(opaque_cmp);
            if opaque_mask == 0xF {
                let i0 = _mm_cvttps_epi32(_mm_add_ps(_mm_min_ps(_mm_max_ps(p0, zero), v255), half));
                let i1 = _mm_cvttps_epi32(_mm_add_ps(_mm_min_ps(_mm_max_ps(p1, zero), v255), half));
                let i2 = _mm_cvttps_epi32(_mm_add_ps(_mm_min_ps(_mm_max_ps(p2, zero), v255), half));
                let i3 = _mm_cvttps_epi32(_mm_add_ps(_mm_min_ps(_mm_max_ps(p3, zero), v255), half));
                let p01 = _mm_packs_epi32(i0, i1);
                let p23 = _mm_packs_epi32(i2, i3);
                let u8s = _mm_or_si128(_mm_packus_epi16(p01, p23), opaque_a);
                _mm_storeu_si128(dp.add(x * 4) as *mut __m128i, u8s);
                x += 4;
                continue;
            }
            let zero_cmp = _mm_cmplt_ps(alphas, half);
            if _mm_movemask_ps(zero_cmp) == 0xF {
                _mm_storeu_si128(dp.add(x * 4) as *mut __m128i, zero_i);
                x += 4;
                continue;
            }

            // Mixed/anti-aliased quad: compute all 4 reciprocals in one vector division and
            // blend exact opaque (scale=1, a=255) / transparent (scale=0, a=0) lanes.
            let mid_mask = _mm_andnot_ps(_mm_or_ps(opaque_cmp, zero_cmp), _mm_cmpeq_ps(zero, zero));
            let safe_a = _mm_max_ps(alphas, half);
            let inv_a = _mm_div_ps(v255, safe_a);
            let scales = _mm_or_ps(_mm_and_ps(opaque_cmp, one), _mm_and_ps(mid_mask, inv_a));
            let out_a = _mm_or_ps(_mm_and_ps(opaque_cmp, v255), _mm_and_ps(mid_mask, alphas));

            let s0 = _mm_shuffle_ps::<0x00>(scales, scales);
            let s1 = _mm_shuffle_ps::<0x55>(scales, scales);
            let s2 = _mm_shuffle_ps::<0xAA>(scales, scales);
            let s3 = _mm_shuffle_ps::<0xFF>(scales, scales);

            let oa0 = _mm_shuffle_ps::<0x00>(out_a, out_a);
            let oa1 = _mm_shuffle_ps::<0x55>(out_a, out_a);
            let oa2 = _mm_shuffle_ps::<0xAA>(out_a, out_a);
            let oa3 = _mm_shuffle_ps::<0xFF>(out_a, out_a);

            let c0 = _mm_or_ps(
                _mm_andnot_ps(alpha_lane_mask, _mm_mul_ps(p0, s0)),
                _mm_and_ps(alpha_lane_mask, oa0),
            );
            let c1 = _mm_or_ps(
                _mm_andnot_ps(alpha_lane_mask, _mm_mul_ps(p1, s1)),
                _mm_and_ps(alpha_lane_mask, oa1),
            );
            let c2 = _mm_or_ps(
                _mm_andnot_ps(alpha_lane_mask, _mm_mul_ps(p2, s2)),
                _mm_and_ps(alpha_lane_mask, oa2),
            );
            let c3 = _mm_or_ps(
                _mm_andnot_ps(alpha_lane_mask, _mm_mul_ps(p3, s3)),
                _mm_and_ps(alpha_lane_mask, oa3),
            );

            let i0 = _mm_cvttps_epi32(_mm_add_ps(_mm_min_ps(_mm_max_ps(c0, zero), v255), half));
            let i1 = _mm_cvttps_epi32(_mm_add_ps(_mm_min_ps(_mm_max_ps(c1, zero), v255), half));
            let i2 = _mm_cvttps_epi32(_mm_add_ps(_mm_min_ps(_mm_max_ps(c2, zero), v255), half));
            let i3 = _mm_cvttps_epi32(_mm_add_ps(_mm_min_ps(_mm_max_ps(c3, zero), v255), half));
            let p01 = _mm_packs_epi32(i0, i1);
            let p23 = _mm_packs_epi32(i2, i3);
            let u8s = _mm_packus_epi16(p01, p23);
            _mm_storeu_si128(dp.add(x * 4) as *mut __m128i, u8s);
            x += 4;
        }

        while x < n {
            let acc = &acc_row[x];
            let a = acc[3];
            if a >= 254.5 {
                let v = _mm_loadu_ps(acc.as_ptr());
                let clamped = _mm_add_ps(_mm_min_ps(_mm_max_ps(v, zero), v255), half);
                let i32s = _mm_cvttps_epi32(clamped);
                let i16s = _mm_packs_epi32(i32s, i32s);
                let u8s = _mm_packus_epi16(i16s, i16s);
                let packed = (_mm_cvtsi128_si32(u8s) as u32) | 0xFF00_0000;
                dst_pxs[x] = packed.to_ne_bytes();
            } else if a < 0.5 {
                dst_pxs[x] = [0, 0, 0, 0];
            } else {
                let inv_a = _mm_set1_ps(255.0 / a);
                let v = _mm_mul_ps(_mm_loadu_ps(acc.as_ptr()), inv_a);
                let clamped = _mm_add_ps(_mm_min_ps(_mm_max_ps(v, zero), v255), half);
                let i32s = _mm_cvttps_epi32(clamped);
                let i16s = _mm_packs_epi32(i32s, i32s);
                let u8s = _mm_packus_epi16(i16s, i16s);
                let a8 = (a + 0.5) as u8;
                let packed =
                    ((_mm_cvtsi128_si32(u8s) as u32) & 0x00FF_FFFF) | (u32::from(a8) << 24);
                dst_pxs[x] = packed.to_ne_bytes();
            }
            x += 1;
        }
    }
}

#[cfg(not(target_arch = "x86_64"))]
#[inline(always)]
fn unpremul_row(acc_row: &[[f32; 4]], dst_bytes: &mut [u8], _all_opaque: bool) {
    #[inline]
    fn to_u8(v: f32) -> u8 {
        (v.clamp(0.0, 255.0) + 0.5) as u8
    }

    for (dst_px, acc) in dst_bytes.as_chunks_mut::<4>().0.iter_mut().zip(acc_row) {
        let a = acc[3];
        *dst_px = if a >= 254.5 {
            [to_u8(acc[0]), to_u8(acc[1]), to_u8(acc[2]), 255]
        } else if a < 0.5 {
            [0, 0, 0, 0]
        } else {
            let inv_a = 255.0 / a;
            let a8 = (a + 0.5) as u8;
            [
                to_u8(acc[0] * inv_a),
                to_u8(acc[1] * inv_a),
                to_u8(acc[2] * inv_a),
                a8,
            ]
        };
    }
}

/// Resamples straight-alpha 8-bit `raw` pixels (`RGBA` or `BGRA` when `bgra == true`) to
/// `(target_width, target_height)` straight-alpha `RGBA8` in premultiplied `f32` space using
/// caller-owned reusable scratch buffers and cached filter taps.
#[allow(clippy::too_many_arguments)]
pub(super) fn resample_premultiplied_raw(
    raw: &[u8],
    src_w_u32: u32,
    src_h_u32: u32,
    bgra: bool,
    target_width: u32,
    target_height: u32,
    filter: ResampleFilter,
    scratch: &mut ResampleScratch,
) -> RgbaBuffer {
    if src_w_u32 == 0 || src_h_u32 == 0 || target_width == 0 || target_height == 0 {
        return RgbaBuffer::new(0, 0);
    }
    let src_w = src_w_u32 as usize;
    let src_h = src_h_u32 as usize;
    let dst_w = target_width as usize;
    let dst_h = target_height as usize;
    assert_eq!(raw.len(), src_w * src_h * 4);

    let h_idx = scratch.get_or_build_taps(src_w, dst_w, filter, None);
    let v_idx = if src_w == src_h && dst_w == dst_h {
        h_idx
    } else {
        scratch.get_or_build_taps(src_h, dst_h, filter, Some(h_idx))
    };

    // Compute exact sliding-window ring capacity so horizontal rows stay inside L1d cache
    // and no source row is overwritten while any current or future destination row needs it.
    let v_taps_ref = &scratch.tap_slots[v_idx].taps;
    let mut min_future_start = src_h;
    let mut max_live_span = 1usize;
    let mut max_end_prefix = vec![0usize; dst_h];
    let mut running_end = 0usize;
    for y in 0..dst_h {
        running_end = running_end.max(v_taps_ref.starts[y] + v_taps_ref.ranges[y].1);
        max_end_prefix[y] = running_end;
    }
    for y in (0..dst_h).rev() {
        min_future_start = min_future_start.min(v_taps_ref.starts[y]);
        max_live_span = max_live_span.max(max_end_prefix[y].saturating_sub(min_future_start));
    }
    let pow2_rows = max_live_span.next_power_of_two();
    let (ring_rows, ring_mask) = if pow2_rows < src_h {
        (pow2_rows, Some(pow2_rows - 1))
    } else {
        (src_h, None)
    };

    if scratch.row_premul.len() < src_w {
        scratch.row_premul.resize(src_w, [0.0; 4]);
    }
    let horiz_len = dst_w * ring_rows;
    if scratch.horiz.len() < horiz_len {
        scratch.horiz.resize(horiz_len, [0.0; 4]);
    }
    if scratch.row_opaque.len() < ring_rows {
        scratch.row_opaque.resize(ring_rows, false);
    }
    if scratch.acc_row.len() < dst_w {
        scratch.acc_row.resize(dst_w, [0.0; 4]);
    }

    let h_taps = &scratch.tap_slots[h_idx].taps;
    let v_taps = &scratch.tap_slots[v_idx].taps;
    let row_premul = &mut scratch.row_premul[..src_w];
    let horiz = &mut scratch.horiz[..horiz_len];
    let row_opaque = &mut scratch.row_opaque[..ring_rows];
    let acc_row = &mut scratch.acc_row[..dst_w];

    // Interleaved sliding-window 2-pass filter: horizontally resample each source row once
    // on demand into the L1d ring buffer, then immediately run vertical MAC + unpremultiply.
    let src_stride = src_w * 4;
    let mut next_src_y = 0usize;
    let mut output = vec![0u8; dst_w * dst_h * 4];
    let dst_stride = dst_w * 4;
    for y in 0..dst_h {
        let start = v_taps.starts[y];
        let (off, len) = v_taps.ranges[y];
        let need_end = start + len;
        while next_src_y < need_end {
            let row_bytes = &raw[next_src_y * src_stride..(next_src_y + 1) * src_stride];
            let opaque = premultiply_row(row_bytes, row_premul, bgra);
            let slot = match ring_mask {
                Some(mask) => next_src_y & mask,
                None => next_src_y,
            };
            let dst_row = &mut horiz[slot * dst_w..(slot + 1) * dst_w];
            horiz_pass_row(row_premul, dst_row, h_taps);
            row_opaque[slot] = opaque;
            next_src_y += 1;
        }
        debug_assert!(start >= next_src_y.saturating_sub(ring_rows));
        let mut dst_all_opaque = true;
        for k in 0..len {
            let slot = match ring_mask {
                Some(mask) => (start + k) & mask,
                None => start + k,
            };
            if !row_opaque[slot] {
                dst_all_opaque = false;
                break;
            }
        }
        vert_pass_row(
            horiz,
            ring_mask,
            dst_w,
            start,
            &v_taps.weights[off..off + len],
            acc_row,
        );
        let dst_bytes = &mut output[y * dst_stride..(y + 1) * dst_stride];
        unpremul_row(acc_row, dst_bytes, dst_all_opaque);
    }

    RgbaBuffer::from_raw(target_width, target_height, output)
        .expect("resampled buffer matches target dimensions")
}

/// Resamples `image` to `(target_width, target_height)` in premultiplied `f32` space
/// using a separable 2-pass filter so semi-transparent icon edges stay free of dark halos.
pub(super) fn resample_premultiplied_rgba(
    image: &RgbaBuffer,
    target_width: u32,
    target_height: u32,
    filter: ResampleFilter,
) -> RgbaBuffer {
    let (src_w, src_h) = image.dimensions();
    THREAD_SCRATCH.with(|cell| {
        let mut scratch = cell.borrow_mut();
        resample_premultiplied_raw(
            image.as_raw(),
            src_w,
            src_h,
            false,
            target_width,
            target_height,
            filter,
            &mut scratch,
        )
    })
}
