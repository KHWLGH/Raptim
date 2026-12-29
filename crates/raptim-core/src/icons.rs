use crate::model::{Error, Result};
mod resample;
pub mod system;
#[cfg(windows)]
mod wic;
#[cfg(not(windows))]
mod wic {
    use super::RgbaBuffer;

    #[derive(Clone, Copy, Debug)]
    pub(super) struct DecodeLimits {
        pub max_bytes: usize,
        pub max_edge: u32,
        pub max_alloc: u64,
    }

    pub(super) struct WicSession;

    impl WicSession {
        pub(super) fn new() -> Result<Self, &'static str> {
            Err("WIC is only available on Windows")
        }

        pub(super) fn decode_bytes(
            &self,
            _bytes: &[u8],
            _limits: DecodeLimits,
        ) -> Result<RgbaBuffer, &'static str> {
            Err("WIC is only available on Windows")
        }

        pub(super) fn decode_bytes_into(
            &self,
            _bytes: &[u8],
            _limits: DecodeLimits,
            _buf: &mut Vec<u8>,
        ) -> Result<(u32, u32, bool), &'static str> {
            Err("WIC is only available on Windows")
        }
    }

    pub(super) fn decode_bytes(
        _bytes: &[u8],
        _limits: DecodeLimits,
    ) -> Result<RgbaBuffer, &'static str> {
        Err("WIC is only available on Windows")
    }

    pub(super) fn encode_png(_image: &RgbaBuffer) -> Result<Vec<u8>, &'static str> {
        Err("WIC is only available on Windows")
    }
}
use std::{
    collections::VecDeque,
    io::{Read, Seek, SeekFrom},
    path::Path,
    sync::atomic::{AtomicBool, AtomicU64, Ordering},
    sync::{Arc, Condvar, Mutex, OnceLock},
};

/// Owned straight-alpha 8-bit RGBA pixel buffer (`width * height * 4` bytes).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct RgbaBuffer {
    width: u32,
    height: u32,
    rgba: Vec<u8>,
}

impl RgbaBuffer {
    pub fn new(width: u32, height: u32) -> Self {
        let len = (width as usize)
            .checked_mul(height as usize)
            .and_then(|px| px.checked_mul(4))
            .expect("RGBA buffer dimensions overflow");
        Self {
            width,
            height,
            rgba: vec![0; len],
        }
    }

    pub fn from_pixel(width: u32, height: u32, pixel: [u8; 4]) -> Self {
        let count = (width as usize)
            .checked_mul(height as usize)
            .expect("RGBA buffer dimensions overflow");
        let len = count.checked_mul(4).expect("RGBA buffer byte len overflow");
        let mut rgba = Vec::with_capacity(len);
        for _ in 0..count {
            rgba.extend_from_slice(&pixel);
        }
        Self {
            width,
            height,
            rgba,
        }
    }

    pub fn from_raw(width: u32, height: u32, rgba: Vec<u8>) -> Option<Self> {
        let expected = usize::try_from(width)
            .ok()?
            .checked_mul(usize::try_from(height).ok()?)?
            .checked_mul(4)?;
        (rgba.len() == expected).then_some(Self {
            width,
            height,
            rgba,
        })
    }

    pub fn width(&self) -> u32 {
        self.width
    }

    pub fn height(&self) -> u32 {
        self.height
    }

    pub fn dimensions(&self) -> (u32, u32) {
        (self.width, self.height)
    }

    pub fn as_raw(&self) -> &[u8] {
        &self.rgba
    }

    pub fn into_raw(self) -> Vec<u8> {
        self.rgba
    }

    #[inline]
    pub fn get_pixel(&self, x: u32, y: u32) -> [u8; 4] {
        let off = (y as usize * self.width as usize + x as usize) * 4;
        [
            self.rgba[off],
            self.rgba[off + 1],
            self.rgba[off + 2],
            self.rgba[off + 3],
        ]
    }

    #[inline]
    pub fn put_pixel(&mut self, x: u32, y: u32, pixel: [u8; 4]) {
        let off = (y as usize * self.width as usize + x as usize) * 4;
        self.rgba[off..off + 4].copy_from_slice(&pixel);
    }

    pub fn pixels(&self) -> std::iter::Copied<std::slice::Iter<'_, [u8; 4]>> {
        self.rgba.as_chunks::<4>().0.iter().copied()
    }

    pub fn enumerate_pixels(&self) -> impl Iterator<Item = (u32, u32, [u8; 4])> + '_ {
        let width = self.width;
        self.rgba
            .as_chunks::<4>()
            .0
            .iter()
            .enumerate()
            .map(move |(idx, &px)| {
                let idx = idx as u32;
                (idx % width, idx / width, px)
            })
    }

    pub fn crop(&self, x0: u32, y0: u32, width: u32, height: u32) -> Self {
        let w = width.min(self.width.saturating_sub(x0));
        let h = height.min(self.height.saturating_sub(y0));
        if w == 0 || h == 0 {
            return Self::new(0, 0);
        }
        let mut out = Vec::with_capacity(w as usize * h as usize * 4);
        let src_stride = self.width as usize * 4;
        let row_bytes = w as usize * 4;
        let x_off = x0 as usize * 4;
        for y in y0..(y0 + h) {
            let start = y as usize * src_stride + x_off;
            out.extend_from_slice(&self.rgba[start..start + row_bytes]);
        }
        Self {
            width: w,
            height: h,
            rgba: out,
        }
    }

    pub fn into_decoded(self) -> DecodedRgba {
        DecodedRgba::from_rgba_vec(self.width, self.height, self.rgba)
    }
}

/// Tiles render at most 48 logical pixels, so 128 covers 200%+ DPI without carrying a
/// full-size bitmap per entry in memory. Older databases still hold 256px blobs.
pub const STORE_MAX: u32 = 128;

/// Selects the target physical display edge for an icon at the given logical size and DPI scale.
pub fn target_physical_edge(logical_px: u32, scale_factor: f32) -> u32 {
    let scale = if scale_factor.is_nan() {
        1.0
    } else {
        scale_factor.clamp(0.5, 4.0)
    };
    (logical_px as f32 * scale)
        .round()
        .clamp(16.0, STORE_MAX as f32) as u32
}

/// Selects the smallest decode size that covers an icon's physical display size.
pub fn decode_bucket(logical_px: u32, scale_factor: f32) -> u32 {
    let physical_px = (logical_px as f32 * scale_factor.clamp(0.5, 4.0)).ceil() as u32;
    [32, 48, 64, 96, STORE_MAX]
        .into_iter()
        .find(|&bucket| physical_px <= bucket)
        .unwrap_or(STORE_MAX)
}

const MAX_SOURCE_BYTES: u64 = 16 * 1024 * 1024;
const MAX_SOURCE_EDGE: u32 = 4096;
const MAX_SOURCE_ALLOC: u64 = 64 * 1024 * 1024;
const PNG_SIGNATURE: [u8; 8] = [0x89, b'P', b'N', b'G', b'\r', b'\n', 0x1A, b'\n'];

const SOURCE_LIMITS: wic::DecodeLimits = wic::DecodeLimits {
    max_bytes: MAX_SOURCE_BYTES as usize,
    max_edge: MAX_SOURCE_EDGE,
    max_alloc: MAX_SOURCE_ALLOC,
};

const STORED_LIMITS: wic::DecodeLimits = wic::DecodeLimits {
    max_bytes: MAX_SOURCE_BYTES as usize,
    max_edge: 256,
    max_alloc: 1024 * 1024,
};

pub(crate) fn decode_source_bytes(
    bytes: &[u8],
    max_edge: u32,
    max_alloc: u64,
) -> Option<RgbaBuffer> {
    wic::decode_bytes(
        bytes,
        wic::DecodeLimits {
            max_bytes: MAX_SOURCE_BYTES as usize,
            max_edge,
            max_alloc,
        },
    )
    .ok()
}

fn downscale_rgba(image: RgbaBuffer, max_edge: u32) -> RgbaBuffer {
    let (width, height) = image.dimensions();
    if width <= max_edge && height <= max_edge {
        return image;
    }
    let scale = max_edge as f64 / width.max(height) as f64;
    let new_width = ((width as f64 * scale).round() as u32).clamp(1, max_edge);
    let new_height = ((height as f64 * scale).round() as u32).clamp(1, max_edge);
    resample::resample_premultiplied_rgba(
        &image,
        new_width,
        new_height,
        resample::ResampleFilter::Lanczos3,
    )
}

pub fn encode(image: RgbaBuffer) -> Result<Vec<u8>> {
    let image = downscale_rgba(image, STORE_MAX);
    wic::encode_png(&image).map_err(|e| Error::Invalid(e.to_string()))
}

/// Encodes straight-alpha 8-bit RGBA pixels directly to PNG without downscaling to `STORE_MAX`.
pub fn encode_png(width: u32, height: u32, rgba: &[u8]) -> Result<Vec<u8>> {
    let image = RgbaBuffer::from_raw(width, height, rgba.to_vec())
        .ok_or_else(|| Error::Invalid("invalid RGBA buffer dimensions".into()))?;
    wic::encode_png(&image).map_err(|e| Error::Invalid(e.to_string()))
}

/// Windows `SHIL_JUMBO` often draws legacy 32/48px icons (or DPI-scaled 72/96px icons)
/// in the top-left corner of a 256px canvas. Trim that corner box back to its natural standard
/// bucket so downscaling keeps the icon crisp.
pub fn trim_jumbo_corner_padding(image: RgbaBuffer) -> RgbaBuffer {
    let (width, height) = image.dimensions();
    if width < 128 || height < 128 {
        return image;
    }
    let corner_limit = (width.min(height) / 2).min(96) as usize;
    let w = width as usize;
    let h = height as usize;
    let stride = w * 4;
    let raw = image.as_raw();

    // Fast rejection: any visible pixel outside the top-left corner box means this is a full-bleed
    // icon, avoiding full-canvas coordinate divisions on normal 256px icons.
    for y in corner_limit..h {
        let row = &raw[y * stride..(y + 1) * stride];
        if row.as_chunks::<4>().0.iter().any(|px| px[3] > 8) {
            return image;
        }
    }
    for y in 0..corner_limit {
        let row = &raw[y * stride + corner_limit * 4..(y + 1) * stride];
        if row.as_chunks::<4>().0.iter().any(|px| px[3] > 8) {
            return image;
        }
    }

    let mut max_x = None;
    let mut max_y = 0u32;
    for y in 0..corner_limit {
        let row = &raw[y * stride..y * stride + corner_limit * 4];
        for (x, px) in row.as_chunks::<4>().0.iter().enumerate() {
            if px[3] > 8 {
                let x = x as u32;
                max_x = Some(max_x.map_or(x, |cur: u32| cur.max(x)));
                max_y = y as u32;
            }
        }
    }
    let Some(max_x) = max_x else {
        return image;
    };
    let extent = (max_x + 1).max(max_y + 1);
    let side = [32u32, 48, 64, 72, 96]
        .into_iter()
        .find(|&bucket| extent <= bucket)
        .unwrap_or(corner_limit as u32)
        .min(width.min(height));
    image.crop(0, 0, side, side)
}

fn shell_ring_stats(image: &RgbaBuffer, d: u32) -> (u32, u32, u32, u32) {
    let (width, height) = (image.width(), image.height());
    let mut total = 0u32;
    let mut opaque = 0u32;
    let mut translucent = 0u32;
    let mut visible = 0u32;
    let mut sample = |a: u8| {
        total += 1;
        if a > 128 {
            opaque += 1;
            visible += 1;
        } else if a > 0 {
            translucent += 1;
            if a > 16 {
                visible += 1;
            }
        }
    };
    let y_top = d;
    let y_bottom = height - 1 - d;
    for x in d..width - d {
        sample(image.get_pixel(x, y_top)[3]);
        if y_bottom != y_top {
            sample(image.get_pixel(x, y_bottom)[3]);
        }
    }
    let x_left = d;
    let x_right = width - 1 - d;
    for y in d + 1..y_bottom {
        sample(image.get_pixel(x_left, y)[3]);
        if x_right != x_left {
            sample(image.get_pixel(x_right, y)[3]);
        }
    }
    (total, opaque, translucent, visible)
}

/// Scans inward from the outer perimeter to measure Explorer's translucent thumbnail frame
/// (which is 5px+ thick on Windows 10/11 and thicker at high DPI) up to the transparent moat
/// separating the frame from the centered icon.
///
/// Returns `Some((inset, has_translucent_frame))` when the border is either completely empty
/// (`inset == 0, has_translucent_frame == false`) or consists solely of a translucent frame
/// bounded on the inside by a transparent moat (`inset > 0, has_translucent_frame == true`).
fn shell_frame_inset(image: &RgbaBuffer) -> Option<(u32, bool)> {
    let min_dim = image.width().min(image.height());
    if min_dim < 16 {
        return None;
    }
    let max_frame = (min_dim / 8).clamp(4, 24);
    let mut saw_frame_ring = false;
    for d in 0..=max_frame {
        let (total, opaque, translucent, visible) = shell_ring_stats(image, d);
        if opaque > total / 16 {
            return None;
        }
        if d == 0 && opaque == 0 && translucent == 0 {
            return Some((0, false));
        }
        if d > 0 && visible == 0 {
            return saw_frame_ring.then_some((d, true));
        }
        if translucent >= total / 2 {
            saw_frame_ring = true;
        }
    }
    None
}

/// Returns true when a re-queried Shell bitmap (e.g. 64px) still carries Explorer's translucent
/// thumbnail frame separated from the icon body by a transparent moat.
pub fn has_translucent_shell_frame(image: &RgbaBuffer) -> bool {
    let Some((inset, true)) = shell_frame_inset(image) else {
        return false;
    };
    let (width, height) = (image.width(), image.height());
    for y in inset..height.saturating_sub(inset) {
        for x in inset..width.saturating_sub(inset) {
            if image.get_pixel(x, y)[3] > 16 {
                return true;
            }
        }
    }
    false
}

/// Detects when `IShellItemImageFactory` at 128/256px wrapped a legacy small icon (such as `.vbs`
/// or 48px system icons) in the center of a large canvas, optionally with Explorer's multi-pixel
/// translucent thumbnail frame around the outer perimeter.
///
/// Returns the recommended standard icon side (32..=96) to re-request or crop.
pub fn legacy_shell_frame_core_side(image: &RgbaBuffer) -> Option<u32> {
    let (width, height) = (image.width(), image.height());
    let min_dim = width.min(height);
    if min_dim < 128 {
        return None;
    }
    let (inset, _) = shell_frame_inset(image)?;

    let max_core = (min_dim * 2) / 5;
    let margin_x = width / 5;
    let margin_y = height / 5;
    let raw = image.as_raw();
    let stride = width as usize * 4;
    let mut min_x = width;
    let mut min_y = height;
    let mut max_x = 0u32;
    let mut max_y = 0u32;
    let mut any_interior = false;
    for y in inset..height - inset {
        let row = &raw[y as usize * stride + inset as usize * 4
            ..y as usize * stride + (width - inset) as usize * 4];
        for (dx, px) in row.as_chunks::<4>().0.iter().enumerate() {
            if px[3] > 16 {
                let x = inset + dx as u32;
                if x < margin_x || x >= width - margin_x || y < margin_y || y >= height - margin_y {
                    return None;
                }
                any_interior = true;
                min_x = min_x.min(x);
                min_y = min_y.min(y);
                max_x = max_x.max(x);
                max_y = max_y.max(y);
            }
        }
    }
    if !any_interior {
        return None;
    }
    let span = (max_x - min_x + 1).max(max_y - min_y + 1);
    if span > max_core {
        return None;
    }
    Some(
        [32u32, 48, 64, 72, 96]
            .into_iter()
            .find(|&bucket| span <= bucket)
            .unwrap_or(96),
    )
}

/// Crops the centered legacy icon out of a framed 256px Shell bitmap as a fallback when re-querying
/// at native icon size is unavailable.
pub fn crop_centered_shell_core(image: &RgbaBuffer, side: u32) -> RgbaBuffer {
    let (width, height) = image.dimensions();
    let side = side.min(width.min(height)).max(1);
    let inset = shell_frame_inset(image)
        .map(|(d, _)| d)
        .unwrap_or(4)
        .min(width / 4)
        .min(height / 4);
    let mut min_x = width;
    let mut min_y = height;
    let mut max_x = 0u32;
    let mut max_y = 0u32;
    let mut found = false;
    for y in inset..height.saturating_sub(inset) {
        for x in inset..width.saturating_sub(inset) {
            if image.get_pixel(x, y)[3] > 16 {
                found = true;
                min_x = min_x.min(x);
                min_y = min_y.min(y);
                max_x = max_x.max(x);
                max_y = max_y.max(y);
            }
        }
    }
    let (cx, cy) = if found {
        ((min_x + max_x).div_ceil(2), (min_y + max_y).div_ceil(2))
    } else {
        (width / 2, height / 2)
    };
    let x0 = cx.saturating_sub(side / 2).min(width - side);
    let y0 = cy.saturating_sub(side / 2).min(height - side);
    image.crop(x0, y0, side, side)
}

fn icon_rank(
    width: u8,
    height: u8,
    color_count: u8,
    bit_count: u16,
    bytes_in_res: u32,
) -> (u32, u32, u16, u32) {
    let rw = if width == 0 { 256 } else { u32::from(width) };
    let rh = if height == 0 { 256 } else { u32::from(height) };
    let effective_bpp = if bit_count > 0 {
        bit_count
    } else if color_count == 0 {
        32
    } else {
        8
    };
    (rw.max(rh), rw.min(rh), effective_bpp, bytes_in_res)
}

fn decode_icon_frame(
    session: &wic::WicSession,
    raw: &[u8],
    width: u8,
    height: u8,
    color_count: u8,
    planes: u16,
    bit_count: u16,
) -> Option<RgbaBuffer> {
    let res_len = u32::try_from(raw.len()).ok()?;
    if res_len < 8 || u64::from(res_len) > MAX_SOURCE_BYTES {
        return None;
    }
    if raw.starts_with(&PNG_SIGNATURE) {
        return session.decode_bytes(raw, SOURCE_LIMITS).ok();
    }
    let mut wrapped = Vec::with_capacity(22 + raw.len());
    wrapped.extend_from_slice(&[0, 0, 1, 0, 1, 0]);
    wrapped.push(width);
    wrapped.push(height);
    wrapped.push(color_count);
    wrapped.push(0);
    wrapped.extend_from_slice(&planes.to_le_bytes());
    wrapped.extend_from_slice(&bit_count.to_le_bytes());
    wrapped.extend_from_slice(&res_len.to_le_bytes());
    wrapped.extend_from_slice(&22u32.to_le_bytes());
    wrapped.extend_from_slice(raw);
    session.decode_bytes(&wrapped, SOURCE_LIMITS).ok()
}

pub fn decode_best_ico(bytes: &[u8]) -> Option<RgbaBuffer> {
    if bytes.len() < 6 {
        return None;
    }
    let reserved = u16::from_le_bytes([bytes[0], bytes[1]]);
    let kind = u16::from_le_bytes([bytes[2], bytes[3]]);
    let count = usize::from(u16::from_le_bytes([bytes[4], bytes[5]]));
    if reserved != 0 || kind != 1 || count == 0 || count > 1024 {
        return None;
    }
    let dir_end = 6usize.checked_add(count.checked_mul(16)?)?;
    if dir_end > bytes.len() {
        return None;
    }
    let mut candidates = Vec::with_capacity(count);
    for entry in bytes[6..dir_end].as_chunks::<16>().0 {
        let width = entry[0];
        let height = entry[1];
        let color_count = entry[2];
        let planes = u16::from_le_bytes([entry[4], entry[5]]);
        let bit_count = u16::from_le_bytes([entry[6], entry[7]]);
        let bytes_in_res = u32::from_le_bytes([entry[8], entry[9], entry[10], entry[11]]);
        let offset = u32::from_le_bytes([entry[12], entry[13], entry[14], entry[15]]);
        let start = usize::try_from(offset).ok()?;
        let len = usize::try_from(bytes_in_res).ok()?;
        let Some(end) = start.checked_add(len) else {
            continue;
        };
        if len < 8 || end > bytes.len() {
            continue;
        }
        candidates.push((
            icon_rank(width, height, color_count, bit_count, bytes_in_res),
            width,
            height,
            color_count,
            planes,
            bit_count,
            start,
            end,
        ));
    }
    candidates.sort_unstable_by(|a, b| b.0.cmp(&a.0).then_with(|| a.6.cmp(&b.6)));
    let session = wic::WicSession::new().ok()?;
    candidates.into_iter().find_map(|c| {
        decode_icon_frame(&session, &bytes[c.6..c.7], c.1, c.2, c.3, c.4, c.5)
            .filter(|img| img.pixels().any(|p| p[3] > 0))
    })
}

struct PeSection {
    virtual_address: u32,
    size_of_raw_data: u32,
    pointer_to_raw_data: u32,
}

fn read_exact_at<R: Read + Seek>(reader: &mut R, offset: u64, buf: &mut [u8]) -> Option<()> {
    reader.seek(SeekFrom::Start(offset)).ok()?;
    reader.read_exact(buf).ok()
}

fn u16_le(bytes: &[u8], at: usize) -> Option<u16> {
    let slice = bytes.get(at..at + 2)?;
    Some(u16::from_le_bytes([slice[0], slice[1]]))
}

fn u32_le(bytes: &[u8], at: usize) -> Option<u32> {
    let slice = bytes.get(at..at + 4)?;
    Some(u32::from_le_bytes([slice[0], slice[1], slice[2], slice[3]]))
}

fn rva_to_offset(sections: &[PeSection], rva: u32) -> Option<u64> {
    for section in sections {
        if section.pointer_to_raw_data == 0 || section.size_of_raw_data == 0 {
            continue;
        }
        if let Some(rel) = rva.checked_sub(section.virtual_address)
            && rel < section.size_of_raw_data
        {
            return u64::from(section.pointer_to_raw_data).checked_add(u64::from(rel));
        }
    }
    None
}

fn read_rva_bytes<R: Read + Seek>(
    reader: &mut R,
    sections: &[PeSection],
    rva: u32,
    size: u32,
    max_size: usize,
) -> Option<Vec<u8>> {
    let len = usize::try_from(size).ok()?;
    if len == 0 || len > max_size {
        return None;
    }
    let section = sections.iter().find(|s| {
        s.pointer_to_raw_data > 0
            && s.size_of_raw_data > 0
            && rva.checked_sub(s.virtual_address).is_some_and(|rel| {
                u64::from(rel) + u64::from(size) <= u64::from(s.size_of_raw_data)
            })
    })?;
    let rel = rva - section.virtual_address;
    let offset = u64::from(section.pointer_to_raw_data) + u64::from(rel);
    let mut out = vec![0u8; len];
    read_exact_at(reader, offset, &mut out)?;
    Some(out)
}

#[derive(Clone, Copy)]
struct ResourceEntry {
    is_named: bool,
    id: u32,
    offset_to_data: u32,
}

fn read_resource_dir<R: Read + Seek>(
    reader: &mut R,
    sections: &[PeSection],
    rsrc_rva: u32,
    sub_offset: u32,
) -> Option<Vec<ResourceEntry>> {
    let dir_rva = rsrc_rva.checked_add(sub_offset & 0x7FFF_FFFF)?;
    let dir_off = rva_to_offset(sections, dir_rva)?;
    let mut header = [0u8; 16];
    read_exact_at(reader, dir_off, &mut header)?;
    let named = usize::from(u16_le(&header, 12)?);
    let id_count = usize::from(u16_le(&header, 14)?);
    let total = named.checked_add(id_count)?;
    if total == 0 || total > 4096 {
        return None;
    }
    let mut raw = vec![0u8; total * 8];
    read_exact_at(reader, dir_off + 16, &mut raw)?;
    let mut entries = Vec::with_capacity(total);
    for (idx, chunk) in raw.as_chunks::<8>().0.iter().enumerate() {
        entries.push(ResourceEntry {
            is_named: idx < named,
            id: u32_le(chunk, 0)? & 0x7FFF_FFFF,
            offset_to_data: u32_le(chunk, 4)?,
        });
    }
    Some(entries)
}

fn first_resource_data<R: Read + Seek>(
    reader: &mut R,
    sections: &[PeSection],
    rsrc_rva: u32,
    offset_to_data: u32,
    depth: u8,
) -> Option<(u32, u32)> {
    if offset_to_data & 0x8000_0000 == 0 {
        let leaf_rva = rsrc_rva.checked_add(offset_to_data)?;
        let leaf_off = rva_to_offset(sections, leaf_rva)?;
        let mut entry = [0u8; 16];
        read_exact_at(reader, leaf_off, &mut entry)?;
        return Some((u32_le(&entry, 0)?, u32_le(&entry, 4)?));
    }
    if depth >= 4 {
        return None;
    }
    let children = read_resource_dir(reader, sections, rsrc_rva, offset_to_data)?;
    for child in children {
        if let Some(found) =
            first_resource_data(reader, sections, rsrc_rva, child.offset_to_data, depth + 1)
        {
            return Some(found);
        }
    }
    None
}

pub fn is_pe_icon_container(path: &Path) -> bool {
    path.extension()
        .and_then(|e| e.to_str())
        .is_some_and(|ext| {
            matches!(
                ext.to_ascii_lowercase().as_str(),
                "exe" | "dll" | "icl" | "cpl" | "scr" | "ocx" | "mun"
            )
        })
}

/// On Windows 10 1903+ and Windows 11, system PE binaries (such as `shell32.dll` and
/// `imageres.dll`) store their language-neutral icon resources in companion `.mun` files under
/// `%SystemRoot%\SystemResources\`.
pub fn resolve_pe_mun_fallback(path: &Path) -> Option<std::path::PathBuf> {
    if path
        .extension()
        .and_then(|e| e.to_str())
        .is_some_and(|ext| ext.eq_ignore_ascii_case("mun"))
    {
        return None;
    }
    let file_name = path.file_name()?.to_os_string();
    let mut mun_name = file_name;
    mun_name.push(".mun");
    if let Some(parent) = path.parent() {
        let sibling = parent.join(&mun_name);
        if sibling.is_file() {
            return Some(sibling);
        }
    }
    let sys_root = std::env::var("SystemRoot").unwrap_or_else(|_| String::from(r"C:\Windows"));
    let normalized = path.to_string_lossy().replace('/', "\\");
    let root_norm = sys_root.trim_end_matches(['\\', '/']).replace('/', "\\");
    let under_sys_root = normalized.len() > root_norm.len()
        && normalized
            .get(..root_norm.len())
            .is_some_and(|prefix| prefix.eq_ignore_ascii_case(&root_norm))
        && normalized.as_bytes().get(root_norm.len()) == Some(&b'\\');
    if under_sys_root {
        let candidate = Path::new(&root_norm)
            .join("SystemResources")
            .join(&mun_name);
        if candidate.is_file() {
            return Some(candidate);
        }
    }
    None
}

struct PeIconTable<R> {
    reader: R,
    sections: Vec<PeSection>,
    rsrc_rva: u32,
    groups: Vec<ResourceEntry>,
    rt_icons: Vec<ResourceEntry>,
}

impl<R: Read + Seek> PeIconTable<R> {
    fn open(mut reader: R) -> Option<Self> {
        let mut dos = [0u8; 64];
        read_exact_at(&mut reader, 0, &mut dos)?;
        if &dos[0..2] != b"MZ" {
            return None;
        }
        let e_lfanew = u64::from(u32_le(&dos, 0x3C)?);
        let mut coff = [0u8; 24];
        read_exact_at(&mut reader, e_lfanew, &mut coff)?;
        if &coff[0..4] != b"PE\0\0" {
            return None;
        }
        let section_count = usize::from(u16_le(&coff, 6)?);
        let opt_size = u16_le(&coff, 20)?;
        if !(1..=256).contains(&section_count) || !(120..=4096).contains(&opt_size) {
            return None;
        }
        let opt_off = e_lfanew + 24;
        let mut opt = vec![0u8; usize::from(opt_size)];
        read_exact_at(&mut reader, opt_off, &mut opt)?;
        let (rsrc_dir_at, num_dirs_at) = match u16_le(&opt, 0)? {
            0x010B => (112usize, 92usize),
            0x020B => (128usize, 108usize),
            _ => return None,
        };
        if u32_le(&opt, num_dirs_at)? <= 2 {
            return None;
        }
        let rsrc_rva = u32_le(&opt, rsrc_dir_at)?;
        let rsrc_size = u32_le(&opt, rsrc_dir_at + 4)?;
        if rsrc_rva == 0 || rsrc_size == 0 {
            return None;
        }

        let mut raw_sections = vec![0u8; section_count * 40];
        read_exact_at(
            &mut reader,
            opt_off + u64::from(opt_size),
            &mut raw_sections,
        )?;
        let mut sections = Vec::with_capacity(section_count);
        for chunk in raw_sections.as_chunks::<40>().0 {
            sections.push(PeSection {
                virtual_address: u32_le(chunk, 12)?,
                size_of_raw_data: u32_le(chunk, 16)?,
                pointer_to_raw_data: u32_le(chunk, 20)?,
            });
        }

        let root = read_resource_dir(&mut reader, &sections, rsrc_rva, 0)?;
        let group_type = root
            .iter()
            .find(|e| !e.is_named && e.id == 14 && (e.offset_to_data & 0x8000_0000 != 0))?;
        let icon_type = root
            .iter()
            .find(|e| !e.is_named && e.id == 3 && (e.offset_to_data & 0x8000_0000 != 0))?;

        let groups =
            read_resource_dir(&mut reader, &sections, rsrc_rva, group_type.offset_to_data)?;
        let rt_icons =
            read_resource_dir(&mut reader, &sections, rsrc_rva, icon_type.offset_to_data)?;
        Some(Self {
            reader,
            sections,
            rsrc_rva,
            groups,
            rt_icons,
        })
    }

    fn extract_group(
        &mut self,
        session: &wic::WicSession,
        chosen_group: ResourceEntry,
        prefer_edge: Option<u32>,
    ) -> Option<RgbaBuffer> {
        let (grp_rva, grp_size) = first_resource_data(
            &mut self.reader,
            &self.sections,
            self.rsrc_rva,
            chosen_group.offset_to_data,
            1,
        )?;
        let grp_bytes = read_rva_bytes(
            &mut self.reader,
            &self.sections,
            grp_rva,
            grp_size,
            64 * 1024,
        )?;
        if grp_bytes.len() < 6 {
            return None;
        }
        let reserved = u16_le(&grp_bytes, 0)?;
        let kind = u16_le(&grp_bytes, 2)?;
        let count = usize::from(u16_le(&grp_bytes, 4)?);
        if reserved != 0
            || kind != 1
            || count == 0
            || 6usize.checked_add(count.checked_mul(14)?)? > grp_bytes.len()
        {
            return None;
        }

        let mut frames = Vec::with_capacity(count);
        for chunk in grp_bytes[6..6 + count * 14].as_chunks::<14>().0 {
            let width = chunk[0];
            let height = chunk[1];
            let color_count = chunk[2];
            let planes = u16_le(chunk, 4)?;
            let bit_count = u16_le(chunk, 6)?;
            let bytes_in_res = u32_le(chunk, 8)?;
            let res_id = u32::from(u16_le(chunk, 12)?);
            frames.push((
                icon_rank(width, height, color_count, bit_count, bytes_in_res),
                width,
                height,
                color_count,
                planes,
                bit_count,
                res_id,
            ));
        }
        if let Some(target_edge) = prefer_edge {
            // For grid preview thumbnails, prefer the smallest frame >= target_edge (with highest
            // color depth) so decoding hundreds of DLL icons avoids decompressing 256px PNGs when
            // crisp 48/64px frames already exist; fall back to the largest smaller frame.
            frames.sort_unstable_by_key(|f| {
                let dim = f.0.0;
                let covers = dim >= target_edge;
                let dist = if covers {
                    dim - target_edge
                } else {
                    target_edge - dim
                };
                (
                    !covers,
                    dist,
                    std::cmp::Reverse(f.0.2),
                    std::cmp::Reverse(f.0.3),
                    f.6,
                )
            });
        } else {
            frames.sort_unstable_by(|a, b| b.0.cmp(&a.0).then_with(|| a.6.cmp(&b.6)));
        }

        for frame in frames {
            let Some(icon_entry) = self
                .rt_icons
                .iter()
                .find(|e| !e.is_named && e.id == frame.6)
            else {
                continue;
            };
            let Some((data_rva, data_size)) = first_resource_data(
                &mut self.reader,
                &self.sections,
                self.rsrc_rva,
                icon_entry.offset_to_data,
                1,
            ) else {
                continue;
            };
            let Some(raw) = read_rva_bytes(
                &mut self.reader,
                &self.sections,
                data_rva,
                data_size,
                4 * 1024 * 1024,
            ) else {
                continue;
            };
            if let Some(decoded) =
                decode_icon_frame(session, &raw, frame.1, frame.2, frame.3, frame.4, frame.5)
                    .filter(|img| img.pixels().any(|p| p[3] > 0))
            {
                return Some(decoded);
            }
        }
        None
    }

    fn extract_by_index(&mut self, icon_index: i32) -> Option<RgbaBuffer> {
        let chosen_group = if icon_index < 0 {
            let target_id = icon_index.unsigned_abs();
            *self
                .groups
                .iter()
                .find(|e| !e.is_named && e.id == target_id)?
        } else {
            *self.groups.get(usize::try_from(icon_index).ok()?)?
        };
        let session = wic::WicSession::new().ok()?;
        self.extract_group(&session, chosen_group, None)
    }
}

fn open_pe_icon_table(path: &Path) -> Option<PeIconTable<std::fs::File>> {
    if let Ok(file) = std::fs::File::open(path)
        && let Some(table) = PeIconTable::open(file)
    {
        return Some(table);
    }
    let fallback = resolve_pe_mun_fallback(path)?;
    let file = std::fs::File::open(fallback).ok()?;
    PeIconTable::open(file)
}

pub fn extract_pe_icon(path: &Path, icon_index: i32) -> Option<RgbaBuffer> {
    let mut table = open_pe_icon_table(path)?;
    table.extract_by_index(icon_index)
}

pub fn extract_pe_icon_encoded(path: &Path, icon_index: i32) -> Result<Vec<u8>> {
    let image = extract_pe_icon(path, icon_index).ok_or_else(|| {
        Error::Invalid(
            crate::i18n::t(
                "无法从该文件提取所选图标",
                "Failed to extract the selected icon from this file.",
            )
            .into(),
        )
    })?;
    encode(image)
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct DecodedRgba {
    pub width: u32,
    pub height: u32,
    pub rgba: Arc<[u8]>,
}

impl Default for DecodedRgba {
    fn default() -> Self {
        Self {
            width: 0,
            height: 0,
            rgba: Arc::from([]),
        }
    }
}

impl DecodedRgba {
    pub fn empty() -> Self {
        Self::default()
    }

    pub fn from_rgba_vec(width: u32, height: u32, rgba: Vec<u8>) -> Self {
        debug_assert_eq!(rgba.len(), width as usize * height as usize * 4);
        Self {
            width,
            height,
            rgba: Arc::from(rgba),
        }
    }

    pub fn is_empty(&self) -> bool {
        self.width == 0 || self.height == 0 || self.rgba.is_empty()
    }

    pub fn byte_len(&self) -> usize {
        self.rgba.len()
    }

    pub fn dimensions(&self) -> (u32, u32) {
        (self.width, self.height)
    }
}

#[derive(Clone)]
pub struct PeIconPreview {
    pub index: i32,
    pub pixels: DecodedRgba,
}

/// Extracts scaled RGBA previews for all icon groups in a PE file (including `.mun` companions).
pub fn list_pe_icon_previews(
    path: &Path,
    preview_edge: u32,
    max_icons: usize,
) -> Result<Vec<PeIconPreview>> {
    let Some(mut table) = open_pe_icon_table(path) else {
        return Ok(Vec::new());
    };
    let Ok(session) = wic::WicSession::new() else {
        return Ok(Vec::new());
    };
    let edge = preview_edge.clamp(24, STORE_MAX);
    let count = table.groups.len().min(max_icons);
    let mut previews = Vec::with_capacity(count);
    for idx in 0..count {
        let group = table.groups[idx];
        let Some(img) = table.extract_group(&session, group, Some(edge)) else {
            continue;
        };
        let resized = downscale_for_display(img, edge);
        previews.push(PeIconPreview {
            index: idx as i32,
            pixels: resized,
        });
    }
    Ok(previews)
}

#[cfg(test)]
fn extract_pe_icon_from_reader<R: Read + Seek>(
    reader: &mut R,
    icon_index: i32,
) -> Option<RgbaBuffer> {
    let mut table = PeIconTable::open(reader)?;
    table.extract_by_index(icon_index)
}

pub fn from_file(path: &Path) -> Result<Vec<u8>> {
    from_file_sized(path, STORE_MAX)
}

/// Reads an image, `.ico`, or PE icon container (`.exe`/`.dll`/etc.) and encodes it as a PNG
/// downscaled so its longest edge does not exceed `max_edge`.
pub fn from_file_sized(path: &Path, max_edge: u32) -> Result<Vec<u8>> {
    let max_edge = max_edge.clamp(1, STORE_MAX);
    if is_pe_icon_container(path) {
        let image = extract_pe_icon(path, 0).ok_or_else(|| {
            Error::Invalid(
                crate::i18n::t(
                    "无法从该文件提取图标",
                    "Failed to extract an icon from this file.",
                )
                .into(),
            )
        })?;
        let image = downscale_rgba(image, max_edge);
        return wic::encode_png(&image).map_err(|e| Error::Invalid(e.to_string()));
    }
    if std::fs::metadata(path)?.len() > MAX_SOURCE_BYTES {
        return Err(Error::Invalid(
            crate::i18n::t("图标文件不能超过 16 MB", "Icon file must not exceed 16 MB.").into(),
        ));
    }
    let bytes = std::fs::read(path)?;
    if bytes.len() as u64 > MAX_SOURCE_BYTES {
        return Err(Error::Invalid(
            crate::i18n::t("图标文件不能超过 16 MB", "Icon file must not exceed 16 MB.").into(),
        ));
    }
    if path
        .extension()
        .and_then(|e| e.to_str())
        .is_some_and(|ext| ext.eq_ignore_ascii_case("ico"))
        && let Some(image) = decode_best_ico(&bytes)
    {
        let image = downscale_rgba(image, max_edge);
        return wic::encode_png(&image).map_err(|e| Error::Invalid(e.to_string()));
    }
    let image = wic::decode_bytes(&bytes, SOURCE_LIMITS).map_err(|e| {
        Error::Invalid(format!(
            "{}{e}",
            crate::i18n::t("无法读取图标：", "Failed to read icon: ")
        ))
    })?;
    let image = downscale_rgba(image, max_edge);
    wic::encode_png(&image).map_err(|e| Error::Invalid(e.to_string()))
}

fn decode(bytes: &[u8]) -> Option<RgbaBuffer> {
    if bytes.is_empty() {
        return None;
    }
    wic::decode_bytes(bytes, STORED_LIMITS).ok()
}

pub fn fingerprint(bytes: &[u8]) -> u64 {
    use std::hash::{Hash, Hasher};
    let mut h = std::collections::hash_map::DefaultHasher::new();
    bytes.hash(&mut h);
    h.finish()
}

/// A blob's fingerprint plus its slot in the entry list. Scrolling asks for the same few dozen
/// icons over and over, so both are precomputed once per refresh instead of re-hashing the PNG
/// and rescanning the whole library on every viewport change.
#[derive(Clone, Copy, PartialEq, Eq)]
pub struct IconKey {
    pub fingerprint: u64,
    pub index: usize,
}

struct Job {
    id: i64,
    key: u64,
    edge: u32,
    generation: u64,
    data: Vec<u8>,
}

const WORKER_IDLE_TIMEOUT: std::time::Duration = std::time::Duration::from_secs(5);

#[derive(Default)]
struct JobQueue {
    jobs: VecDeque<Job>,
    shutdown: bool,
    live_workers: usize,
    exited_slots: Vec<usize>,
}

type SharedQueue = Arc<(Mutex<JobQueue>, Condvar)>;

fn to_decoded_rgba(img: RgbaBuffer) -> DecodedRgba {
    img.into_decoded()
}

struct Decoded {
    id: i64,
    key: u64,
    edge: u32,
    generation: u64,
    image: Option<DecodedRgba>,
}
struct Cached {
    key: u64,
    image: DecodedRgba,
    ghost: OnceLock<DecodedRgba>,
    size: usize,
    touched: u64,
}

impl Cached {
    fn ghost(&self) -> DecodedRgba {
        if self.image.is_empty() || (self.image.width <= 48 && self.image.height <= 48) {
            return self.image.clone();
        }
        self.ghost
            .get_or_init(|| {
                let (w, h) = target_dimensions(self.image.width, self.image.height, 36);
                let filter = resample_filter_for(self.image.width, self.image.height, w, h);
                let mut scratch = resample::ResampleScratch::default();
                resample::resample_premultiplied_raw(
                    &self.image.rgba,
                    self.image.width,
                    self.image.height,
                    false,
                    w,
                    h,
                    filter,
                    &mut scratch,
                )
                .into_decoded()
            })
            .clone()
    }
}

fn target_dimensions(source_width: u32, source_height: u32, target_edge: u32) -> (u32, u32) {
    let target_edge = target_edge.clamp(1, STORE_MAX);
    let scale = target_edge as f64 / source_width.max(source_height) as f64;
    let target_width = ((source_width as f64 * scale).round() as u32).clamp(1, target_edge);
    let target_height = ((source_height as f64 * scale).round() as u32).clamp(1, target_edge);
    (target_width, target_height)
}

#[inline]
fn resample_filter_for(
    source_width: u32,
    source_height: u32,
    target_width: u32,
    target_height: u32,
) -> resample::ResampleFilter {
    if source_width.max(source_height) > target_width.max(target_height).saturating_mul(2) {
        resample::ResampleFilter::Lanczos3
    } else {
        resample::ResampleFilter::CatmullRom
    }
}

fn resample_premultiplied(
    image: &RgbaBuffer,
    target_width: u32,
    target_height: u32,
) -> DecodedRgba {
    let (source_width, source_height) = image.dimensions();
    if source_width == 0 || source_height == 0 || target_width == 0 || target_height == 0 {
        return DecodedRgba::empty();
    }
    let filter = resample_filter_for(source_width, source_height, target_width, target_height);
    resample::resample_premultiplied_rgba(image, target_width, target_height, filter).into_decoded()
}

pub fn downscale_for_display(image: RgbaBuffer, target_edge: u32) -> DecodedRgba {
    let target_edge = target_edge.clamp(1, STORE_MAX);
    let (source_width, source_height) = image.dimensions();
    if source_width == 0 || source_height == 0 {
        return to_decoded_rgba(image);
    }
    let (target_width, target_height) = target_dimensions(source_width, source_height, target_edge);
    if (source_width, source_height) == (target_width, target_height) {
        to_decoded_rgba(image)
    } else {
        resample_premultiplied(&image, target_width, target_height)
    }
}

pub struct Cache {
    queue: SharedQueue,
    sender: std::sync::mpsc::Sender<Decoded>,
    receiver: std::sync::mpsc::Receiver<Decoded>,
    workers: Vec<Option<std::thread::JoinHandle<()>>>,
    max_workers: usize,
    idle_timeout: std::time::Duration,
    notify: Arc<Mutex<Box<dyn Fn() + Send>>>,
    active_generation: Arc<AtomicU64>,
    notified: Arc<AtomicBool>,
    pending: std::collections::HashSet<(i64, u64, u32, u64)>,
    entries: std::collections::HashMap<(i64, u32), Cached>,
    clock: u64,
    bytes: usize,
    target_edge: u32,
    generation: u64,
}
impl Cache {
    pub fn new(notify: impl Fn() + Send + 'static) -> Self {
        let (output, receiver) = std::sync::mpsc::channel();
        let max_workers = std::thread::available_parallelism().map_or(2, |n| n.get().clamp(2, 4));
        Self {
            queue: Arc::new((Mutex::new(JobQueue::default()), Condvar::new())),
            sender: output,
            receiver,
            workers: Vec::new(),
            max_workers,
            idle_timeout: WORKER_IDLE_TIMEOUT,
            notify: Arc::new(Mutex::new(Box::new(notify))),
            active_generation: Arc::new(AtomicU64::new(0)),
            notified: Arc::new(AtomicBool::new(false)),
            pending: Default::default(),
            entries: Default::default(),
            clock: 0,
            bytes: 0,
            target_edge: STORE_MAX,
            generation: 0,
        }
    }
    pub fn set_target_edge(&mut self, edge: u32) -> bool {
        let edge = edge.clamp(32, STORE_MAX);
        if self.target_edge == edge {
            return false;
        }
        self.target_edge = edge;
        self.generation = self.generation.wrapping_add(1);
        self.active_generation
            .store(self.generation, Ordering::Release);
        {
            let (lock, _) = &*self.queue;
            lock.lock().unwrap().jobs.clear();
        }
        self.entries.clear();
        self.pending.clear();
        self.bytes = 0;
        true
    }
    pub fn touch_or_pending_for(&mut self, id: i64, key: u64, edge: u32) -> bool {
        let edge = edge.clamp(16, STORE_MAX);
        self.clock += 1;
        if let Some(e) = self.entries.get_mut(&(id, edge))
            && e.key == key
        {
            e.touched = self.clock;
            return true;
        }
        self.remove_pair(id, edge);
        self.pending.contains(&(id, key, edge, self.generation))
    }
    pub fn request(&mut self, id: i64, key: u64, bytes: &[u8]) {
        self.request_owned(id, key, bytes.to_vec());
    }
    pub fn request_owned(&mut self, id: i64, key: u64, bytes: Vec<u8>) {
        self.request_owned_for(id, key, self.target_edge, bytes);
    }
    pub fn available_slots(&self) -> usize {
        64usize.saturating_sub(self.pending.len())
    }
    pub fn request_owned_for(&mut self, id: i64, key: u64, edge: u32, bytes: Vec<u8>) {
        let edge = edge.clamp(16, STORE_MAX);
        if self.touch_or_pending_for(id, key, edge) || bytes.is_empty() || self.pending.len() >= 64
        {
            return;
        }
        let generation = self.generation;
        if !self.ensure_workers() {
            return;
        }
        let (queue_lock, condition) = &*self.queue;
        let mut respawn_needed = false;
        {
            let mut queue = queue_lock.lock().unwrap();
            if queue.shutdown || queue.jobs.len() >= 64 {
                return;
            }
            queue.jobs.push_back(Job {
                id,
                key,
                edge,
                generation,
                data: bytes,
            });
            self.pending.insert((id, key, edge, generation));
            if queue.live_workers == 0 {
                respawn_needed = true;
            } else {
                condition.notify_one();
            }
        }
        if respawn_needed {
            // A worker timed out in the brief window between `ensure_workers` and pushing the job;
            // re-spawn so the newly queued job is never stranded.
            let _ = self.ensure_workers();
            let (_, condition) = &*self.queue;
            condition.notify_one();
        }
    }

    fn ensure_workers(&mut self) -> bool {
        let exited = {
            let (lock, _) = &*self.queue;
            let mut queue = lock.lock().unwrap();
            if queue.shutdown {
                return false;
            }
            let exited = std::mem::take(&mut queue.exited_slots);
            if exited.is_empty() && queue.live_workers >= self.max_workers {
                return true;
            }
            exited
        };
        if self.workers.len() < self.max_workers {
            self.workers.resize_with(self.max_workers, || None);
        }
        for slot in exited {
            if let Some(handle) = self.workers.get_mut(slot).and_then(Option::take) {
                let _ = handle.join();
            }
        }
        for slot in 0..self.max_workers {
            if self.workers[slot].is_some() {
                continue;
            }
            {
                let (lock, _) = &*self.queue;
                let mut queue = lock.lock().unwrap();
                if queue.shutdown {
                    return false;
                }
                queue.live_workers += 1;
            }
            let queue = Arc::clone(&self.queue);
            let output = self.sender.clone();
            let active_generation = Arc::clone(&self.active_generation);
            let notified = Arc::clone(&self.notified);
            let notify = Arc::clone(&self.notify);
            let idle_timeout = self.idle_timeout;
            match std::thread::Builder::new()
                .name(format!("icon-decode-{slot}"))
                .stack_size(256 * 1024)
                .spawn(move || {
                    icon_worker(
                        slot,
                        idle_timeout,
                        queue,
                        output,
                        active_generation,
                        notified,
                        notify,
                    );
                }) {
                Ok(worker) => {
                    self.workers[slot] = Some(worker);
                }
                Err(_) => {
                    let (lock, _) = &*self.queue;
                    let mut queue = lock.lock().unwrap();
                    queue.live_workers = queue.live_workers.saturating_sub(1);
                }
            }
        }
        let (lock, _) = &*self.queue;
        let live = lock.lock().unwrap().live_workers;
        live > 0
    }
    pub fn target_edge(&self) -> u32 {
        self.target_edge
    }
    pub fn contains_pair(&self, id: i64, edge: u32) -> bool {
        let edge = edge.clamp(16, STORE_MAX);
        self.entries.contains_key(&(id, edge))
    }
    pub fn get_for(&self, id: i64, edge: u32) -> (DecodedRgba, DecodedRgba) {
        let edge = edge.clamp(16, STORE_MAX);
        self.entries
            .get(&(id, edge))
            .map(|e| (e.image.clone(), e.ghost()))
            .unwrap_or_default()
    }
    pub fn get(&self, id: i64) -> (DecodedRgba, DecodedRgba) {
        self.get_for(id, self.target_edge)
    }
    /// Returns only the display bitmap without materializing the lazy drag ghost.
    pub fn get_image_for(&self, id: i64, edge: u32) -> DecodedRgba {
        let edge = edge.clamp(16, STORE_MAX);
        self.entries
            .get(&(id, edge))
            .map(|e| e.image.clone())
            .unwrap_or_default()
    }
    pub fn get_image(&self, id: i64) -> DecodedRgba {
        self.get_image_for(id, self.target_edge)
    }
    fn remove_pair(&mut self, id: i64, edge: u32) {
        if let Some(e) = self.entries.remove(&(id, edge)) {
            self.bytes -= e.size;
        }
    }
    pub fn remove_all(&mut self, id: &i64) {
        let mut removed = 0usize;
        self.entries.retain(|&(entry_id, _), e| {
            if entry_id == *id {
                removed += e.size;
                false
            } else {
                true
            }
        });
        self.bytes -= removed;
    }
    pub fn retain_pairs(&mut self, keep: &std::collections::HashSet<(i64, u32)>) {
        self.entries.retain(|pair, _| keep.contains(pair));
        self.bytes = self.entries.values().map(|e| e.size).sum();
    }
    pub fn retain(&mut self, ids: &std::collections::HashSet<i64>) {
        self.entries.retain(|(id, _), _| ids.contains(id));
        self.bytes = self.entries.values().map(|e| e.size).sum();
    }
    pub fn drain_pairs(
        &mut self,
        keys: &std::collections::HashMap<i64, IconKey>,
        visible: &std::collections::HashSet<(i64, u32)>,
    ) -> Vec<(i64, u32)> {
        self.notified
            .store(false, std::sync::atomic::Ordering::SeqCst);
        let mut changed = Vec::new();
        while let Ok(result) = self.receiver.try_recv() {
            let edge = result.edge.clamp(16, STORE_MAX);
            self.pending
                .remove(&(result.id, result.key, edge, result.generation));
            if result.generation != self.generation
                || keys.get(&result.id).map(|k| k.fingerprint) != Some(result.key)
            {
                continue;
            }
            let image = result.image.unwrap_or_default();
            let size = image.byte_len();
            self.remove_pair(result.id, edge);
            self.entries.insert(
                (result.id, edge),
                Cached {
                    key: result.key,
                    image,
                    ghost: OnceLock::new(),
                    size,
                    touched: self.clock,
                },
            );
            self.bytes += size;
            changed.push((result.id, edge));
        }
        while self.bytes > 16 * 1024 * 1024 {
            let oldest = self
                .entries
                .iter()
                .filter(|(pair, _)| !visible.contains(pair))
                .min_by_key(|(_, e)| e.touched)
                .map(|(pair, _)| *pair);
            let Some((id, edge)) = oldest else {
                break;
            };
            self.remove_pair(id, edge);
        }
        changed
    }
    pub fn drain(
        &mut self,
        keys: &std::collections::HashMap<i64, IconKey>,
        visible: &std::collections::HashSet<i64>,
    ) -> Vec<i64> {
        let visible_pairs: std::collections::HashSet<(i64, u32)> =
            visible.iter().map(|&id| (id, self.target_edge)).collect();
        self.drain_pairs(keys, &visible_pairs)
            .into_iter()
            .map(|(id, _)| id)
            .collect()
    }
}

fn icon_worker(
    slot: usize,
    idle_timeout: std::time::Duration,
    queue: SharedQueue,
    output: std::sync::mpsc::Sender<Decoded>,
    active_generation: Arc<AtomicU64>,
    notified: Arc<AtomicBool>,
    notify: Arc<Mutex<Box<dyn Fn() + Send>>>,
) {
    struct WorkerExitGuard {
        slot: usize,
        queue: SharedQueue,
    }
    impl Drop for WorkerExitGuard {
        fn drop(&mut self) {
            let (lock, _) = &*self.queue;
            if let Ok(mut queue) = lock.lock() {
                queue.live_workers = queue.live_workers.saturating_sub(1);
                queue.exited_slots.push(self.slot);
            }
        }
    }
    let _exit_guard = WorkerExitGuard {
        slot,
        queue: Arc::clone(&queue),
    };
    let session = wic::WicSession::new().ok();
    let mut decode_buf = Vec::new();
    let mut scratch = resample::ResampleScratch::default();
    loop {
        let job = {
            let (lock, condition) = &*queue;
            let mut queue = lock.lock().unwrap();
            loop {
                if let Some(job) = queue.jobs.pop_front() {
                    break job;
                }
                if queue.shutdown {
                    return;
                }
                let (next_q, wait_res) = condition.wait_timeout(queue, idle_timeout).unwrap();
                queue = next_q;
                if wait_res.timed_out() && queue.jobs.is_empty() {
                    return;
                }
            }
        };
        if active_generation.load(Ordering::Acquire) != job.generation {
            continue;
        }
        let decoded_raw = if job.data.is_empty() {
            None
        } else {
            session.as_ref().and_then(|s| {
                s.decode_bytes_into(&job.data, STORED_LIMITS, &mut decode_buf)
                    .ok()
            })
        };
        let decoded = if let Some((source_width, source_height, bgra)) = decoded_raw {
            if active_generation.load(Ordering::Acquire) != job.generation {
                continue;
            }
            let target_edge = job.edge.clamp(1, STORE_MAX);
            let display = if source_width == 0 || source_height == 0 {
                DecodedRgba::empty()
            } else {
                let (target_width, target_height) =
                    target_dimensions(source_width, source_height, target_edge);
                if (source_width, source_height) == (target_width, target_height) {
                    let mut rgba = decode_buf.clone();
                    if bgra {
                        for px in rgba.as_chunks_mut::<4>().0 {
                            px.swap(0, 2);
                        }
                    }
                    DecodedRgba::from_rgba_vec(source_width, source_height, rgba)
                } else {
                    let filter = resample_filter_for(
                        source_width,
                        source_height,
                        target_width,
                        target_height,
                    );
                    resample::resample_premultiplied_raw(
                        &decode_buf,
                        source_width,
                        source_height,
                        bgra,
                        target_width,
                        target_height,
                        filter,
                        &mut scratch,
                    )
                    .into_decoded()
                }
            };
            Decoded {
                id: job.id,
                key: job.key,
                edge: job.edge,
                generation: job.generation,
                image: Some(display),
            }
        } else {
            Decoded {
                id: job.id,
                key: job.key,
                edge: job.edge,
                generation: job.generation,
                image: None,
            }
        };
        if output.send(decoded).is_err() {
            return;
        }
        if !notified.swap(true, Ordering::SeqCst) {
            (notify.lock().unwrap())();
        }
    }
}

impl Drop for Cache {
    fn drop(&mut self) {
        {
            let (queue, condition) = &*self.queue;
            let mut queue = queue.lock().unwrap();
            queue.shutdown = true;
            queue.jobs.clear();
            condition.notify_all();
        }
        for worker in self.workers.drain(..).flatten() {
            let _ = worker.join();
        }
    }
}

pub fn decode_rgba(bytes: &[u8]) -> Option<DecodedRgba> {
    decode(bytes).map(to_decoded_rgba)
}
#[cfg(test)]
mod cache_tests;
