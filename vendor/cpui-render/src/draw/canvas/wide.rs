//! Span blending kernels.
//!
//! Uses explicit x86-64 baseline SSE2 intrinsics (4 pixels per iteration) on `x86_64` targets so
//! SIMD vectorization remains active even under `opt-level = "z"`, with bit-exact `div255`
//! rounding matching the scalar reference functions.

#![allow(unsafe_code)]

use super::{Falloff, blend, blend_alpha, div255, lerp, lerp_alpha, mix, mix_alpha};

#[cfg(target_arch = "x86_64")]
mod sse2 {
    use core::arch::x86_64::{
        __m128i, _mm_add_epi16, _mm_and_si128, _mm_cmpeq_epi32, _mm_cvtsi32_si128, _mm_loadu_si128,
        _mm_movemask_epi8, _mm_mullo_epi16, _mm_or_si128, _mm_packus_epi16, _mm_set_epi16,
        _mm_set1_epi16, _mm_set1_epi32, _mm_setzero_si128, _mm_shufflehi_epi16,
        _mm_shufflelo_epi16, _mm_srli_epi16, _mm_storeu_si128, _mm_sub_epi16, _mm_unpackhi_epi8,
        _mm_unpackhi_epi32, _mm_unpacklo_epi8, _mm_unpacklo_epi16, _mm_unpacklo_epi32,
    };

    /// Exact `div255` on eight unsigned 16-bit lanes (`0..=65025`):
    /// `(x + 128 + ((x + 128) >> 8)) >> 8`.
    #[inline]
    #[target_feature(enable = "sse2")]
    fn div255_epi16(x: __m128i) -> __m128i {
        let bias = _mm_set1_epi16(128);
        let t = _mm_add_epi16(x, bias);
        _mm_srli_epi16(_mm_add_epi16(t, _mm_srli_epi16(t, 8)), 8)
    }

    /// Blends `color` at `sa` (`1..=254`) into `row` (opaque output) in 4-pixel SSE2 chunks,
    /// returning the count of pixels processed.
    #[inline]
    pub(super) fn mix_span_opaque(row: &mut [u32], color: u32, sa: u32) -> usize {
        let chunks = row.len() & !3;
        if chunks == 0 {
            return 0;
        }
        // SAFETY: SSE2 is guaranteed on all x86_64 targets; all reads/writes stay within
        // `row[..chunks]`.
        unsafe {
            let zero = _mm_setzero_si128();
            let v_da = _mm_set1_epi16((255 - sa) as i16);
            let src_px = _mm_set1_epi32((color & 0x00ff_ffff) as i32);
            let src_16 = _mm_unpacklo_epi8(src_px, zero);
            let src_mul = _mm_mullo_epi16(src_16, _mm_set1_epi16(sa as i16));
            let opaque = _mm_set1_epi32(0xff00_0000_u32 as i32);

            let mut ptr = row.as_mut_ptr().cast::<__m128i>();
            let end = ptr.add(chunks / 4);
            while ptr < end {
                let dst = _mm_loadu_si128(ptr);
                let lo = _mm_unpacklo_epi8(dst, zero);
                let hi = _mm_unpackhi_epi8(dst, zero);
                let lo = div255_epi16(_mm_add_epi16(src_mul, _mm_mullo_epi16(lo, v_da)));
                let hi = div255_epi16(_mm_add_epi16(src_mul, _mm_mullo_epi16(hi, v_da)));
                let out = _mm_or_si128(_mm_packus_epi16(lo, hi), opaque);
                _mm_storeu_si128(ptr, out);
                ptr = ptr.add(1);
            }
        }
        chunks
    }

    /// Blends `color` at `sa` (`1..=254`) into premultiplied `row` in 4-pixel SSE2 chunks,
    /// returning the count of pixels processed.
    #[inline]
    pub(super) fn mix_span_alpha(row: &mut [u32], color: u32, sa: u32) -> usize {
        let chunks = row.len() & !3;
        if chunks == 0 {
            return 0;
        }
        // SAFETY: SSE2 is guaranteed on all x86_64 targets; all reads/writes stay within
        // `row[..chunks]`.
        unsafe {
            let zero = _mm_setzero_si128();
            let v_da = _mm_set1_epi16((255 - sa) as i16);
            let src_px = _mm_set1_epi32((color & 0x00ff_ffff) as i32);
            let src_16 = _mm_unpacklo_epi8(src_px, zero);
            let src_mul = _mm_mullo_epi16(src_16, _mm_set1_epi16(sa as i16));
            let sa_alpha = _mm_set_epi16(sa as i16, 0, 0, 0, sa as i16, 0, 0, 0);

            let mut ptr = row.as_mut_ptr().cast::<__m128i>();
            let end = ptr.add(chunks / 4);
            while ptr < end {
                let dst = _mm_loadu_si128(ptr);
                let lo = _mm_unpacklo_epi8(dst, zero);
                let hi = _mm_unpackhi_epi8(dst, zero);
                let lo = _mm_add_epi16(
                    div255_epi16(_mm_add_epi16(src_mul, _mm_mullo_epi16(lo, v_da))),
                    sa_alpha,
                );
                let hi = _mm_add_epi16(
                    div255_epi16(_mm_add_epi16(src_mul, _mm_mullo_epi16(hi, v_da))),
                    sa_alpha,
                );
                _mm_storeu_si128(ptr, _mm_packus_epi16(lo, hi));
                ptr = ptr.add(1);
            }
        }
        chunks
    }

    /// Blends an 8-bit coverage `mask` in `color` at `opacity` (`1..=255`) into `row` in 4-pixel
    /// SSE2 chunks, skipping 4-byte zero spans and storing opaque runs directly.
    #[inline]
    pub(super) fn coverage_span<const ALPHA: bool>(
        row: &mut [u32],
        mask: &[u8],
        color: u32,
        opacity: u32,
    ) -> usize {
        let len = row.len().min(mask.len());
        let chunks = len & !3;
        if chunks == 0 {
            return 0;
        }
        // SAFETY: SSE2 is guaranteed on all x86_64 targets; all reads/writes stay within
        // `row[..chunks]` and `mask[..chunks]`.
        unsafe {
            let zero = _mm_setzero_si128();
            let v_255 = _mm_set1_epi16(255);
            let v_op = _mm_set1_epi16(opacity as i16);
            let src_px = _mm_set1_epi32((color & 0x00ff_ffff) as i32);
            let src_16 = _mm_unpacklo_epi8(src_px, zero);
            let opaque_px = _mm_set1_epi32((color | 0xff00_0000) as i32);
            let opaque_mask = _mm_set1_epi32(0xff00_0000_u32 as i32);
            let alpha_lane_mask = _mm_set_epi16(-1, 0, 0, 0, -1, 0, 0, 0);

            let mut i = 0;
            while i < chunks {
                let m4 = u32::from_ne_bytes([mask[i], mask[i + 1], mask[i + 2], mask[i + 3]]);
                if m4 == 0 {
                    i += 4;
                    continue;
                }
                let ptr = row.as_mut_ptr().add(i).cast::<__m128i>();
                if opacity == 255 && m4 == u32::MAX {
                    _mm_storeu_si128(ptr, opaque_px);
                    i += 4;
                    continue;
                }

                let m_u16 = _mm_unpacklo_epi8(_mm_cvtsi32_si128(m4 as i32), zero);
                let sa_u16 = if opacity == 255 {
                    m_u16
                } else {
                    div255_epi16(_mm_mullo_epi16(m_u16, v_op))
                };
                let dup2 = _mm_unpacklo_epi16(sa_u16, sa_u16);
                let sa_lo = _mm_unpacklo_epi32(dup2, dup2);
                let sa_hi = _mm_unpackhi_epi32(dup2, dup2);
                let da_lo = _mm_sub_epi16(v_255, sa_lo);
                let da_hi = _mm_sub_epi16(v_255, sa_hi);

                let dst = _mm_loadu_si128(ptr);
                let dst_lo = _mm_unpacklo_epi8(dst, zero);
                let dst_hi = _mm_unpackhi_epi8(dst, zero);

                let mut lo = div255_epi16(_mm_add_epi16(
                    _mm_mullo_epi16(src_16, sa_lo),
                    _mm_mullo_epi16(dst_lo, da_lo),
                ));
                let mut hi = div255_epi16(_mm_add_epi16(
                    _mm_mullo_epi16(src_16, sa_hi),
                    _mm_mullo_epi16(dst_hi, da_hi),
                ));

                let out = if ALPHA {
                    lo = _mm_add_epi16(lo, _mm_and_si128(sa_lo, alpha_lane_mask));
                    hi = _mm_add_epi16(hi, _mm_and_si128(sa_hi, alpha_lane_mask));
                    _mm_packus_epi16(lo, hi)
                } else {
                    _mm_or_si128(_mm_packus_epi16(lo, hi), opaque_mask)
                };
                _mm_storeu_si128(ptr, out);
                i += 4;
            }
        }
        chunks
    }

    /// Blends non-premultiplied RGBA8 `rgba` bytes at `opacity` (`1..=255`) into `row`
    /// (`0xAARRGGBB`) in 4-pixel SSE2 chunks, skipping 4-pixel fully transparent spans.
    #[inline]
    pub(super) fn rgba_span<const ALPHA: bool>(
        row: &mut [u32],
        rgba: &[u8],
        opacity: u32,
    ) -> usize {
        let len = row.len().min(rgba.len() / 4);
        let chunks = len & !3;
        if chunks == 0 {
            return 0;
        }
        // SAFETY: SSE2 is guaranteed on all x86_64 targets; all reads/writes stay within
        // `row[..chunks]` and `rgba[..chunks * 4]`.
        unsafe {
            let zero = _mm_setzero_si128();
            let v_255 = _mm_set1_epi16(255);
            let v_op = _mm_set1_epi16(opacity as i16);
            let alpha_byte_mask = _mm_set1_epi32(0xff00_0000_u32 as i32);
            let opaque_mask = alpha_byte_mask;
            let rgb_lane_mask = _mm_set_epi16(0, -1, -1, -1, 0, -1, -1, -1);
            let alpha_lane_mask = _mm_set_epi16(-1, 0, 0, 0, -1, 0, 0, 0);

            let mut i = 0;
            while i < chunks {
                let src_ptr = rgba.as_ptr().add(i * 4).cast::<__m128i>();
                let src_rgba = _mm_loadu_si128(src_ptr);
                let alphas = _mm_and_si128(src_rgba, alpha_byte_mask);
                if _mm_movemask_epi8(_mm_cmpeq_epi32(alphas, zero)) == 0xffff {
                    i += 4;
                    continue;
                }

                let lo_rgba = _mm_unpacklo_epi8(src_rgba, zero);
                let hi_rgba = _mm_unpackhi_epi8(src_rgba, zero);

                // Broadcast each pixel's alpha across its 4 lanes: [A0,A0,A0,A0, A1,A1,A1,A1].
                let mut sa_lo = _mm_shufflehi_epi16::<0xFF>(_mm_shufflelo_epi16::<0xFF>(lo_rgba));
                let mut sa_hi = _mm_shufflehi_epi16::<0xFF>(_mm_shufflelo_epi16::<0xFF>(hi_rgba));
                if opacity < 255 {
                    sa_lo = div255_epi16(_mm_mullo_epi16(sa_lo, v_op));
                    sa_hi = div255_epi16(_mm_mullo_epi16(sa_hi, v_op));
                }

                // Swizzle [R, G, B, A] -> [B, G, R, 0] in 16-bit lanes (`0xC6` = [2, 1, 0, 3]).
                let src_lo = _mm_and_si128(
                    _mm_shufflehi_epi16::<0xC6>(_mm_shufflelo_epi16::<0xC6>(lo_rgba)),
                    rgb_lane_mask,
                );
                let src_hi = _mm_and_si128(
                    _mm_shufflehi_epi16::<0xC6>(_mm_shufflelo_epi16::<0xC6>(hi_rgba)),
                    rgb_lane_mask,
                );

                let da_lo = _mm_sub_epi16(v_255, sa_lo);
                let da_hi = _mm_sub_epi16(v_255, sa_hi);

                let dst_ptr = row.as_mut_ptr().add(i).cast::<__m128i>();
                let dst = _mm_loadu_si128(dst_ptr);
                let dst_lo = _mm_unpacklo_epi8(dst, zero);
                let dst_hi = _mm_unpackhi_epi8(dst, zero);

                let mut lo = div255_epi16(_mm_add_epi16(
                    _mm_mullo_epi16(src_lo, sa_lo),
                    _mm_mullo_epi16(dst_lo, da_lo),
                ));
                let mut hi = div255_epi16(_mm_add_epi16(
                    _mm_mullo_epi16(src_hi, sa_hi),
                    _mm_mullo_epi16(dst_hi, da_hi),
                ));

                let out = if ALPHA {
                    lo = _mm_add_epi16(lo, _mm_and_si128(sa_lo, alpha_lane_mask));
                    hi = _mm_add_epi16(hi, _mm_and_si128(sa_hi, alpha_lane_mask));
                    _mm_packus_epi16(lo, hi)
                } else {
                    _mm_or_si128(_mm_packus_epi16(lo, hi), opaque_mask)
                };
                _mm_storeu_si128(dst_ptr, out);
                i += 4;
            }
        }
        chunks
    }
}

/// [`mix`]es `color` at alpha `sa` into every pixel of `row`.
pub(super) fn mix_span(row: &mut [u32], color: u32, sa: u32) {
    if sa == 0 {
        return;
    }
    if sa >= 255 {
        row.fill(color | 0xff00_0000);
        return;
    }
    #[cfg(target_arch = "x86_64")]
    let start = sse2::mix_span_opaque(row, color, sa);
    #[cfg(not(target_arch = "x86_64"))]
    let start = 0;

    for p in &mut row[start..] {
        *p = mix(*p, color, sa);
    }
}

/// [`mix_alpha`]s `color` at alpha `sa` into every pixel of `row`.
pub(super) fn mix_span_alpha(row: &mut [u32], color: u32, sa: u32) {
    if sa == 0 {
        return;
    }
    if sa >= 255 {
        row.fill(color | 0xff00_0000);
        return;
    }
    #[cfg(target_arch = "x86_64")]
    let start = sse2::mix_span_alpha(row, color, sa);
    #[cfg(not(target_arch = "x86_64"))]
    let start = 0;

    for p in &mut row[start..] {
        *p = mix_alpha(*p, color, sa);
    }
}

/// Blends an 8-bit coverage `mask` in `color` at `opacity` (`0..=255`) into `row`.
pub(super) fn coverage_span<const ALPHA: bool>(
    row: &mut [u32],
    mask: &[u8],
    color: u32,
    opacity: u32,
) {
    if opacity == 0 {
        return;
    }
    #[cfg(target_arch = "x86_64")]
    let start = sse2::coverage_span::<ALPHA>(row, mask, color, opacity);
    #[cfg(not(target_arch = "x86_64"))]
    let start = 0;

    let opaque = color | 0xff00_0000;
    if opacity == 255 {
        for (p, &m) in row[start..].iter_mut().zip(&mask[start..]) {
            if m == 0 {
                continue;
            }
            if m == 255 {
                *p = opaque;
            } else {
                *p = if ALPHA {
                    mix_alpha(*p, color, u32::from(m))
                } else {
                    mix(*p, color, u32::from(m))
                };
            }
        }
    } else {
        for (p, &m) in row[start..].iter_mut().zip(&mask[start..]) {
            if m == 0 {
                continue;
            }
            let sa = div255(opacity * u32::from(m));
            if sa == 0 {
                continue;
            }
            *p = if ALPHA {
                mix_alpha(*p, color, sa)
            } else {
                mix(*p, color, sa)
            };
        }
    }
}

/// Blends non-premultiplied RGBA8 `rgba` bytes at `opacity` (`0..=255`) into `row`.
pub(super) fn rgba_span<const ALPHA: bool>(row: &mut [u32], rgba: &[u8], opacity: u32) {
    if opacity == 0 {
        return;
    }
    #[cfg(target_arch = "x86_64")]
    let start = sse2::rgba_span::<ALPHA>(row, rgba, opacity);
    #[cfg(not(target_arch = "x86_64"))]
    let start = 0;

    for (p, px) in row[start..]
        .iter_mut()
        .zip(rgba[start * 4..].as_chunks::<4>().0)
    {
        if px[3] == 0 {
            continue;
        }
        let [r, g, b, a] = px.map(u32::from);
        let color = (a << 24) | (r << 16) | (g << 8) | b;
        *p = if ALPHA {
            blend_alpha(*p, color, opacity)
        } else {
            blend(*p, color, opacity)
        };
    }
}

/// [`mix`]es `color` into `row`, whose first pixel is column `x`, as strong as `falloff`
/// there.
pub(super) fn mix_falloff(row: &mut [u32], x: i32, falloff: Falloff, color: u32) {
    for (i, p) in row.iter_mut().enumerate() {
        let sa = falloff.at(x + i as i32);
        if sa > 0 {
            *p = mix(*p, color, sa);
        }
    }
}

/// [`mix_alpha`]s `color` into `row` as [`mix_falloff`] [`mix`]es it.
pub(super) fn mix_falloff_alpha(row: &mut [u32], x: i32, falloff: Falloff, color: u32) {
    for (i, p) in row.iter_mut().enumerate() {
        let sa = falloff.at(x + i as i32);
        if sa > 0 {
            *p = mix_alpha(*p, color, sa);
        }
    }
}

/// Sets each pixel of `out` to the matching pixel of `src` moved toward `color` by weight `a`;
/// see [`lerp`].
pub(super) fn lerp_to_color(out: &mut [u32], src: &[u32], color: u32, a: u32) {
    for (p, &s) in out.iter_mut().zip(src) {
        *p = lerp(s, color, a);
    }
}

/// Sets each pixel of `out` to `first` moved toward `second` by weight `a`.
pub(super) fn lerp_rows(out: &mut [u32], first: &[u32], second: &[u32], a: u32) {
    for ((p, &f), &s) in out.iter_mut().zip(first).zip(second) {
        *p = lerp(f, s, a);
    }
}

/// Moves each pixel of `row` toward the matching pixel of `top` by weight `a`.
pub(super) fn lerp_onto(row: &mut [u32], top: &[u32], a: u32) {
    for (p, &t) in row.iter_mut().zip(top) {
        *p = lerp(*p, t, a);
    }
}

/// Mixes `first` and `second` by their `weights`, then moves `row` toward the result by `a`.
pub(super) fn lerp_pairs_onto(
    row: &mut [u32],
    first: &[u32],
    second: &[u32],
    weights: &[u32],
    a: u32,
) {
    for (((p, &f), &s), &w) in row.iter_mut().zip(first).zip(second).zip(weights) {
        *p = lerp(*p, lerp(f, s, w), a);
    }
}

/// As [`lerp_to_color`], with the alpha channel: `color` becomes opaque.
pub(super) fn lerp_to_color_alpha(out: &mut [u32], src: &[u32], color: u32, a: u32) {
    let color = color | 0xff00_0000;
    for (p, &s) in out.iter_mut().zip(src) {
        *p = lerp_alpha(s, color, a);
    }
}

/// As [`lerp_rows`], with the alpha channel.
pub(super) fn lerp_rows_alpha(out: &mut [u32], first: &[u32], second: &[u32], a: u32) {
    for ((p, &f), &s) in out.iter_mut().zip(first).zip(second) {
        *p = lerp_alpha(f, s, a);
    }
}

/// As [`lerp_onto`], with the alpha channel.
pub(super) fn lerp_onto_alpha(row: &mut [u32], top: &[u32], a: u32) {
    for (p, &t) in row.iter_mut().zip(top) {
        *p = lerp_alpha(*p, t, a);
    }
}

/// As [`lerp_pairs_onto`], with the alpha channel.
pub(super) fn lerp_pairs_onto_alpha(
    row: &mut [u32],
    first: &[u32],
    second: &[u32],
    weights: &[u32],
    a: u32,
) {
    for (((p, &f), &s), &w) in row.iter_mut().zip(first).zip(second).zip(weights) {
        *p = lerp_alpha(*p, lerp_alpha(f, s, w), a);
    }
}
