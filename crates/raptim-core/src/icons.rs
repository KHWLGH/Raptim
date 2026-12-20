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
    let mut max_x = None;
    let mut max_y = 0u32;
    for (x, y, px) in image.enumerate_pixels() {
        if px[3] > 8 {
            max_x = Some(max_x.map_or(x, |cur: u32| cur.max(x)));
            max_y = max_y.max(y);
        }
    }
    let Some(max_x) = max_x else {
        return image;
    };
    let corner_limit = (width.min(height) / 2).min(96);
    if max_x < corner_limit && max_y < corner_limit {
        let extent = (max_x + 1).max(max_y + 1);
        let side = [32u32, 48, 64, 72, 96]
            .into_iter()
            .find(|&bucket| extent <= bucket)
            .unwrap_or(corner_limit)
            .min(width.min(height));
        return image.crop(0, 0, side, side);
    }
    image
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

    let mut min_x = width;
    let mut min_y = height;
    let mut max_x = 0u32;
    let mut max_y = 0u32;
    let mut any_interior = false;
    for y in inset..height - inset {
        for x in inset..width - inset {
            if image.get_pixel(x, y)[3] > 16 {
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
    let max_core = (min_dim * 2) / 5;
    let margin_x = width / 5;
    let margin_y = height / 5;
    if span > max_core
        || min_x < margin_x
        || max_x >= width - margin_x
        || min_y < margin_y
        || max_y >= height - margin_y
    {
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
    candidates.sort_by_key(|c| std::cmp::Reverse(c.0));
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
            frames.sort_by_key(|f| {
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
                )
            });
        } else {
            frames.sort_by_key(|f| std::cmp::Reverse(f.0));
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
        return encode(image);
    }
    let image = wic::decode_bytes(&bytes, SOURCE_LIMITS).map_err(|e| {
        Error::Invalid(format!(
            "{}{e}",
            crate::i18n::t("无法读取图标：", "Failed to read icon: ")
        ))
    })?;
    encode(image)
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

#[derive(Default)]
struct JobQueue {
    jobs: VecDeque<Job>,
    shutdown: bool,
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
    workers: Vec<std::thread::JoinHandle<()>>,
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
        Self {
            queue: Arc::new((Mutex::new(JobQueue::default()), Condvar::new())),
            sender: output,
            receiver,
            workers: Vec::new(),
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
        self.ensure_workers();
        if self.workers.is_empty() {
            return;
        }
        let (queue, condition) = &*self.queue;
        let mut queue = queue.lock().unwrap();
        if !queue.shutdown && queue.jobs.len() < 64 {
            queue.jobs.push_back(Job {
                id,
                key,
                edge,
                generation,
                data: bytes,
            });
            self.pending.insert((id, key, edge, generation));
            condition.notify_one();
        }
    }

    fn ensure_workers(&mut self) {
        if !self.workers.is_empty() {
            return;
        }
        let count = std::thread::available_parallelism().map_or(2, |n| n.get().clamp(2, 4));
        for worker_index in 0..count {
            let queue = Arc::clone(&self.queue);
            let output = self.sender.clone();
            let active_generation = Arc::clone(&self.active_generation);
            let notified = Arc::clone(&self.notified);
            let notify = Arc::clone(&self.notify);
            if let Ok(worker) = std::thread::Builder::new()
                .name(format!("icon-decode-{worker_index}"))
                .stack_size(256 * 1024)
                .spawn(move || {
                    icon_worker(queue, output, active_generation, notified, notify);
                })
            {
                self.workers.push(worker);
            }
        }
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
    queue: SharedQueue,
    output: std::sync::mpsc::Sender<Decoded>,
    active_generation: Arc<AtomicU64>,
    notified: Arc<AtomicBool>,
    notify: Arc<Mutex<Box<dyn Fn() + Send>>>,
) {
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
                queue = condition.wait(queue).unwrap();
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
        for worker in self.workers.drain(..) {
            let _ = worker.join();
        }
    }
}

pub fn decode_rgba(bytes: &[u8]) -> Option<DecodedRgba> {
    decode(bytes).map(to_decoded_rgba)
}
#[cfg(test)]
mod cache_tests {
    use super::*;
    #[test]
    fn stale_decodes_are_rejected_and_offscreen_entries_are_evicted() {
        let (tx, rx) = std::sync::mpsc::channel();
        let mut cache = Cache::new(move || {
            let _ = tx.send(());
        });
        cache.request(1, fingerprint(b"invalid old icon"), b"invalid old icon");
        rx.recv_timeout(std::time::Duration::from_secs(2)).unwrap();
        cache.drain(
            &std::collections::HashMap::from([(
                1,
                IconKey {
                    fingerprint: fingerprint(b"new icon"),
                    index: 0,
                },
            )]),
            &Default::default(),
        );
        assert!(cache.entries.is_empty());
        assert!(cache.pending.is_empty());
        for id in 1..=3 {
            cache.entries.insert(
                (id, STORE_MAX),
                Cached {
                    key: 0,
                    image: Default::default(),
                    ghost: OnceLock::new(),
                    size: 12 * 1024 * 1024,
                    touched: id as u64,
                },
            );
        }
        cache.bytes = 36 * 1024 * 1024;
        cache.drain(&Default::default(), &std::collections::HashSet::from([1]));
        assert!(cache.entries.contains_key(&(1, STORE_MAX)));
        assert!(!cache.entries.contains_key(&(2, STORE_MAX)));
        assert_eq!(cache.bytes, 12 * 1024 * 1024);
    }

    #[test]
    fn decode_bucket_chooses_smallest_covering_bucket_and_clamps_scale() {
        assert_eq!(decode_bucket(24, 1.0), 32);
        assert_eq!(decode_bucket(33, 1.0), 48);
        assert_eq!(decode_bucket(48, 1.0), 48);
        assert_eq!(decode_bucket(49, 1.0), 64);
        assert_eq!(decode_bucket(65, 1.0), 96);
        assert_eq!(decode_bucket(97, 1.0), 128);
        assert_eq!(decode_bucket(128, 4.0), 128);
        assert_eq!(decode_bucket(48, 0.1), 32);
    }

    #[test]
    fn target_physical_edge_rounds_and_clamps_to_store_bounds() {
        assert_eq!(target_physical_edge(36, 1.2), 43);
        assert_eq!(target_physical_edge(24, 1.2), 29);
        assert_eq!(target_physical_edge(48, 1.5), 72);
        assert_eq!(target_physical_edge(16, 0.5), 16);
        assert_eq!(target_physical_edge(18, 0.1), 16);
        assert_eq!(target_physical_edge(48, 4.0), 128);
        assert_eq!(target_physical_edge(128, 2.0), 128);
    }

    #[test]
    fn small_images_reuse_the_decoded_image_as_the_ghost() {
        let png = encode_png_rgba(48, 48);
        let decoded = decode(&png).unwrap();
        assert!(decoded.width() <= 48 && decoded.height() <= 48);
        let ghost = (decoded.width() > 48 || decoded.height() > 48)
            .then(|| resample_premultiplied(&decoded, 36, 36));
        assert!(ghost.is_none());

        let (tx, rx) = std::sync::mpsc::channel();
        let mut cache = Cache::new(move || {
            let _ = tx.send(());
        });
        cache.set_target_edge(48);
        assert!(cache.workers.is_empty());
        let key = fingerprint(&png);
        cache.request_owned(7, key, png.clone());
        assert!(cache.workers.len() >= 2);
        rx.recv_timeout(std::time::Duration::from_secs(2)).unwrap();
        let changed = cache.drain(
            &std::collections::HashMap::from([(
                7,
                IconKey {
                    fingerprint: key,
                    index: 0,
                },
            )]),
            &std::collections::HashSet::from([7]),
        );
        assert_eq!(changed, [7]);
        assert_eq!(cache.entries[&(7, 48)].size, 48 * 48 * 4);
        assert_eq!(cache.get(7).0.dimensions(), cache.get(7).1.dimensions());
    }

    #[test]
    fn display_downscale_preserves_dimensions_aspect_alpha_and_solid_pixels() {
        let solid = RgbaBuffer::from_pixel(128, 128, [31, 72, 119, 143]);
        let square = downscale_for_display(solid, 48);
        assert_eq!(square.dimensions(), (48, 48));
        assert!(
            square
                .rgba
                .as_chunks::<4>()
                .0
                .iter()
                .all(|pixel| *pixel == [31, 72, 119, 143])
        );

        let wide = RgbaBuffer::from_pixel(256, 64, [10, 20, 30, 80]);
        let clamped = downscale_for_display(wide, 48);
        assert_eq!(clamped.dimensions(), (48, 12));
        assert!(
            clamped
                .rgba
                .as_chunks::<4>()
                .0
                .iter()
                .all(|pixel| pixel[3] == 80)
        );

        let small = RgbaBuffer::from_pixel(32, 32, [50, 100, 150, 200]);
        let upscaled = downscale_for_display(small, 43);
        assert_eq!(upscaled.dimensions(), (43, 43));
        assert!(
            upscaled
                .rgba
                .as_chunks::<4>()
                .0
                .iter()
                .all(|pixel| *pixel == [50, 100, 150, 200])
        );
    }

    #[test]
    fn premultiplied_resampling_preserves_white_edges_without_dark_fringe() {
        for (src_edge, dst_edge) in [(128u32, 43u32), (64, 43), (32, 43)] {
            let mut img = RgbaBuffer::from_pixel(src_edge, src_edge, [0, 0, 0, 0]);
            let lo = src_edge / 4;
            let hi = src_edge - lo;
            for y in lo..hi {
                for x in lo..hi {
                    img.put_pixel(x, y, [255, 255, 255, 255]);
                }
            }
            let out = downscale_for_display(img, dst_edge);
            assert_eq!(out.dimensions(), (dst_edge, dst_edge));
            let mut semi_transparent = 0usize;
            for px in out.rgba.as_chunks::<4>().0 {
                if px[3] == 0 {
                    assert_eq!(*px, [0, 0, 0, 0]);
                } else if px[3] < 255 {
                    semi_transparent += 1;
                    assert!(
                        px[0] >= 245 && px[1] >= 245 && px[2] >= 245,
                        "expected bright white semi-transparent pixel at {src_edge}->{dst_edge}, got {px:?}"
                    );
                }
            }
            assert!(
                semi_transparent > 0,
                "expected semi-transparent edge pixels for {src_edge}->{dst_edge}"
            );
        }
    }

    #[test]
    fn multi_edge_cache_coexists_and_remove_all_clears_all_edges() {
        let (tx, rx) = std::sync::mpsc::channel();
        let mut cache = Cache::new(move || {
            let _ = tx.send(());
        });
        let png = encode_png_rgba(128, 64);
        let key = fingerprint(&png);
        let keys = std::collections::HashMap::from([(
            7,
            IconKey {
                fingerprint: key,
                index: 0,
            },
        )]);
        let visible = std::collections::HashSet::from([(7, 43), (7, 29), (7, 72)]);

        assert!(!cache.touch_or_pending_for(7, key, 43));
        assert!(!cache.touch_or_pending_for(7, key, 29));
        assert!(!cache.touch_or_pending_for(7, key, 72));
        cache.request_owned_for(7, key, 43, png.clone());
        cache.request_owned_for(7, key, 29, png.clone());
        cache.request_owned_for(7, key, 72, png);
        assert!(cache.touch_or_pending_for(7, key, 43));
        assert!(cache.touch_or_pending_for(7, key, 29));
        assert!(cache.touch_or_pending_for(7, key, 72));

        let mut drained = std::collections::HashSet::new();
        let deadline = std::time::Instant::now() + std::time::Duration::from_secs(3);
        while drained.len() < 3 {
            for pair in cache.drain_pairs(&keys, &visible) {
                drained.insert(pair);
            }
            if drained.len() == 3 {
                break;
            }
            let remaining = deadline.saturating_duration_since(std::time::Instant::now());
            assert!(
                !remaining.is_zero(),
                "timed out waiting for multi-edge icon decode"
            );
            rx.recv_timeout(remaining).unwrap();
        }
        assert_eq!(drained, visible);
        let (img43, ghost43) = cache.get_for(7, 43);
        let (img29, ghost29) = cache.get_for(7, 29);
        // Accessing `get_image_for` does not eagerly materialize the lazy ghost for `edge > 48`.
        let img72_only = cache.get_image_for(7, 72);
        assert_eq!(img72_only.dimensions(), (72, 36));
        assert!(cache.entries[&(7, 72)].ghost.get().is_none());
        let (img72, ghost72) = cache.get_for(7, 72);
        assert!(cache.entries[&(7, 72)].ghost.get().is_some());
        assert_eq!(img43.dimensions(), (43, 22));
        assert_eq!(ghost43.dimensions(), (43, 22));
        assert_eq!(img29.dimensions(), (29, 15));
        assert_eq!(ghost29.dimensions(), (29, 15));
        assert_eq!(img72.dimensions(), (72, 36));
        assert_eq!(ghost72.dimensions(), (36, 18));
        assert!(cache.touch_or_pending_for(7, key, 43));
        assert!(cache.touch_or_pending_for(7, key, 29));
        assert!(cache.touch_or_pending_for(7, key, 72));

        cache.retain_pairs(&std::collections::HashSet::from([(7, 43), (7, 29)]));
        assert_eq!(cache.entries.len(), 2);

        cache.remove_all(&7);
        assert!(cache.entries.is_empty());
        assert_eq!(cache.bytes, 0);
        assert_eq!(cache.get_for(7, 43).0.width, 0);
        assert_eq!(cache.get_for(7, 29).0.width, 0);
        assert_eq!(cache.get_for(7, 72).0.width, 0);

        for (id, edge, touched) in [(1, 43, 1), (2, 29, 2)] {
            cache.entries.insert(
                (id, edge),
                Cached {
                    key: 0,
                    image: Default::default(),
                    ghost: OnceLock::new(),
                    size: 10 * 1024 * 1024,
                    touched,
                },
            );
        }
        cache.bytes = 20 * 1024 * 1024;
        cache.drain_pairs(
            &Default::default(),
            &std::collections::HashSet::from([(2, 29)]),
        );
        assert!(!cache.entries.contains_key(&(1, 43)));
        assert!(cache.entries.contains_key(&(2, 29)));
        assert_eq!(cache.bytes, 10 * 1024 * 1024);
    }

    #[test]
    fn stale_generation_jobs_are_discarded_without_aba_blank_overwrite() {
        let queue = Arc::new((Mutex::new(JobQueue::default()), Condvar::new()));
        {
            let mut jobs = queue.0.lock().unwrap();
            jobs.jobs.push_back(Job {
                id: 4,
                key: 9,
                edge: 48,
                generation: 1,
                data: b"invalid png data".to_vec(),
            });
            jobs.shutdown = true;
        }
        let active_generation = Arc::new(AtomicU64::new(3));
        let (tx, rx) = std::sync::mpsc::channel();
        icon_worker(
            queue,
            tx,
            active_generation,
            Arc::new(AtomicBool::new(false)),
            Arc::new(Mutex::new(Box::new(|| {}))),
        );
        assert!(rx.try_recv().is_err());

        // Even if a stale result from an earlier generation with the same edge (ABA: 48->64->48)
        // arrives after a valid decode for the current generation, `drain` rejects it.
        let mut cache = Cache::new(|| {});
        cache.set_target_edge(48);
        let old_gen = cache.generation;
        cache.set_target_edge(64);
        cache.set_target_edge(48);
        let current_gen = cache.generation;
        assert_ne!(old_gen, current_gen);

        let png = encode_png_rgba(128, 128);
        let key = fingerprint(&png);
        let good = downscale_for_display(decode(&png).unwrap(), 48);
        cache
            .sender
            .send(Decoded {
                id: 7,
                key,
                edge: 48,
                generation: current_gen,
                image: Some(good),
            })
            .unwrap();
        cache
            .sender
            .send(Decoded {
                id: 7,
                key,
                edge: 48,
                generation: old_gen,
                image: None,
            })
            .unwrap();
        let changed = cache.drain(
            &std::collections::HashMap::from([(
                7,
                IconKey {
                    fingerprint: key,
                    index: 0,
                },
            )]),
            &std::collections::HashSet::from([7]),
        );
        assert_eq!(changed, [7]);
        let (img, ghost) = cache.get(7);
        assert_eq!(img.dimensions(), (48, 48));
        assert_eq!(img.dimensions(), ghost.dimensions());
    }

    #[test]
    fn changing_target_edge_invalidates_cached_queued_and_pending_icons() {
        let mut cache = Cache::new(|| {});
        cache.entries.insert(
            (3, STORE_MAX),
            Cached {
                key: 9,
                image: Default::default(),
                ghost: OnceLock::new(),
                size: 24,
                touched: 1,
            },
        );
        cache.pending.insert((4, 10, STORE_MAX, cache.generation));
        cache.queue.0.lock().unwrap().jobs.push_back(Job {
            id: 4,
            key: 10,
            edge: STORE_MAX,
            generation: cache.generation,
            data: vec![1, 2, 3],
        });
        cache.bytes = 24;

        assert!(cache.set_target_edge(64));
        assert_eq!(cache.target_edge, 64);
        assert!(cache.entries.is_empty());
        assert!(cache.pending.is_empty());
        assert!(cache.queue.0.lock().unwrap().jobs.is_empty());
        assert_eq!(cache.bytes, 0);
        assert!(!cache.set_target_edge(64));
        assert!(cache.set_target_edge(0));
        assert_eq!(cache.target_edge, 32);
        assert!(cache.set_target_edge(u32::MAX));
        assert_eq!(cache.target_edge, STORE_MAX);
    }

    fn encode_png_rgba(width: u32, height: u32) -> Vec<u8> {
        let img = RgbaBuffer::from_pixel(width, height, [0, 120, 212, 255]);
        wic::encode_png(&img).unwrap()
    }

    fn encode_png_rgb(width: u32, height: u32) -> Vec<u8> {
        #[cfg(windows)]
        {
            wic::encode_24bpp_test_image(
                width,
                height,
                [16, 124, 16],
                windows::Win32::Graphics::Imaging::GUID_ContainerFormatPng,
            )
            .unwrap()
        }
        #[cfg(not(windows))]
        {
            encode_png_rgba(width, height)
        }
    }

    fn write_dir_entry(buf: &mut [u8], is_named: bool, id: u32, offset_to_data: u32) {
        let name_or_id = if is_named { id | 0x8000_0000 } else { id };
        buf[0..4].copy_from_slice(&name_or_id.to_le_bytes());
        buf[4..8].copy_from_slice(&offset_to_data.to_le_bytes());
    }

    fn write_grp_icon_entry(buf: &mut [u8], edge: u8, bytes_len: u32, res_id: u16) {
        buf[0] = edge;
        buf[1] = edge;
        buf[2] = 0;
        buf[3] = 0;
        buf[4..6].copy_from_slice(&1u16.to_le_bytes());
        buf[6..8].copy_from_slice(&32u16.to_le_bytes());
        buf[8..12].copy_from_slice(&bytes_len.to_le_bytes());
        buf[12..14].copy_from_slice(&res_id.to_le_bytes());
    }

    #[test]
    fn encode_downscales_with_lanczos3_preserving_aspect_ratio() {
        let wide = RgbaBuffer::from_pixel(256, 128, [10, 20, 30, 255]);
        let png = encode(wide).unwrap();
        let decoded = decode(&png).unwrap();
        assert_eq!((decoded.width(), decoded.height()), (128, 64));
        assert_eq!(decoded.get_pixel(0, 0), [10, 20, 30, 255]);
    }

    #[test]
    fn bundled_ico_decodes_at_full_resolution() {
        let icon = decode_best_ico(include_bytes!("../../../ui/icons/raptim.ico")).unwrap();
        assert_eq!(icon.dimensions(), (256, 256));
    }

    #[test]
    fn decode_best_ico_prefers_highest_resolution_and_handles_rgb_png() {
        let small = encode_png_rgba(16, 16);
        let large = encode_png_rgb(256, 256);
        let offset1 = 6 + 2 * 16;
        let offset2 = offset1 + small.len();

        let mut ico = Vec::new();
        ico.extend_from_slice(&[0, 0, 1, 0, 2, 0]);
        for (edge, len, off) in [(16u8, small.len(), offset1), (0u8, large.len(), offset2)] {
            ico.extend_from_slice(&[edge, edge, 0, 0]);
            ico.extend_from_slice(&1u16.to_le_bytes());
            ico.extend_from_slice(&32u16.to_le_bytes());
            ico.extend_from_slice(&(len as u32).to_le_bytes());
            ico.extend_from_slice(&(off as u32).to_le_bytes());
        }
        ico.extend_from_slice(&small);
        ico.extend_from_slice(&large);

        let decoded = decode_best_ico(&ico).unwrap();
        assert_eq!((decoded.width(), decoded.height()), (256, 256));
        assert_eq!(decoded.get_pixel(0, 0), [16, 124, 16, 255]);
    }

    #[test]
    fn extract_pe_icon_selects_highest_resolution_by_index_and_negative_id() {
        use std::io::Cursor;

        let png16 = encode_png_rgba(16, 16);
        let png256 = encode_png_rgba(256, 256);
        let png48 = encode_png_rgba(48, 48);

        // Layout a minimal PE32+ image with a single `.rsrc` section at RVA 0x2000, file 0x200.
        let rsrc_rva = 0x2000u32;
        let rsrc_file = 0x200u32;
        let mut rsrc = vec![0u8; 0x2000];

        // Directory table at rel 0x000 (root, 2 entries: RT_ICON=3, RT_GROUP_ICON=14)
        // rel 0x030: RT_GROUP_ICON dir (2 entries: ID 1 -> rel 0x060, ID 101 -> rel 0x080)
        // rel 0x060..0x0C0: language dirs + data entries
        rsrc[14..16].copy_from_slice(&2u16.to_le_bytes());
        write_dir_entry(&mut rsrc[16..24], false, 3, 0x8000_0050);
        write_dir_entry(&mut rsrc[24..32], false, 14, 0x8000_0030);

        // RT_GROUP_ICON dir at 0x30 (2 id entries)
        rsrc[0x30 + 14..0x30 + 16].copy_from_slice(&2u16.to_le_bytes());
        write_dir_entry(&mut rsrc[0x40..0x48], false, 1, 0x8000_00A0);
        write_dir_entry(&mut rsrc[0x48..0x50], false, 101, 0x8000_00C0);

        // RT_ICON dir at 0x50 (3 id entries: 1, 2, 3)
        rsrc[0x50 + 14..0x50 + 16].copy_from_slice(&3u16.to_le_bytes());
        write_dir_entry(&mut rsrc[0x60..0x68], false, 1, 0x8000_00E0);
        write_dir_entry(&mut rsrc[0x68..0x70], false, 2, 0x8000_0100);
        write_dir_entry(&mut rsrc[0x70..0x78], false, 3, 0x8000_0120);

        // Language dirs (1 id entry each) pointing directly to 16-byte data leaves.
        for (dir_rel, leaf_rel) in [
            (0x0A0usize, 0x160usize),
            (0x0C0, 0x170),
            (0x0E0, 0x180),
            (0x100, 0x190),
            (0x120, 0x1A0),
        ] {
            rsrc[dir_rel + 14..dir_rel + 16].copy_from_slice(&1u16.to_le_bytes());
            write_dir_entry(
                &mut rsrc[dir_rel + 16..dir_rel + 24],
                false,
                1033,
                leaf_rel as u32,
            );
        }

        // Write payloads starting at rel 0x200 inside .rsrc.
        let mut payload_cursor = 0x200usize;
        let mut push_payload = |rsrc: &mut [u8], leaf_rel: usize, bytes: &[u8]| {
            let end = payload_cursor + bytes.len();
            rsrc[payload_cursor..end].copy_from_slice(bytes);
            rsrc[leaf_rel..leaf_rel + 4]
                .copy_from_slice(&(rsrc_rva + payload_cursor as u32).to_le_bytes());
            rsrc[leaf_rel + 4..leaf_rel + 8].copy_from_slice(&(bytes.len() as u32).to_le_bytes());
            payload_cursor = (end + 3) & !3;
        };

        let mut grp0 = vec![0u8; 6 + 2 * 14];
        grp0[2..6].copy_from_slice(&[1, 0, 2, 0]);
        write_grp_icon_entry(&mut grp0[6..20], 16, png16.len() as u32, 1);
        write_grp_icon_entry(&mut grp0[20..34], 0, png256.len() as u32, 2);

        let mut grp1 = vec![0u8; 6 + 14];
        grp1[2..6].copy_from_slice(&[1, 0, 1, 0]);
        write_grp_icon_entry(&mut grp1[6..20], 48, png48.len() as u32, 3);

        push_payload(&mut rsrc, 0x160, &grp0);
        push_payload(&mut rsrc, 0x170, &grp1);
        push_payload(&mut rsrc, 0x180, &png16);
        push_payload(&mut rsrc, 0x190, &png256);
        push_payload(&mut rsrc, 0x1A0, &png48);

        let pe_off = 0x80usize;
        let opt_size = 240u16;
        let section_off = pe_off + 24 + usize::from(opt_size);
        let rsrc_len = payload_cursor;
        let mut pe = vec![0u8; rsrc_file as usize + rsrc_len];
        pe[0..2].copy_from_slice(b"MZ");
        pe[0x3C..0x40].copy_from_slice(&(pe_off as u32).to_le_bytes());
        pe[pe_off..pe_off + 4].copy_from_slice(b"PE\0\0");
        pe[pe_off + 6..pe_off + 8].copy_from_slice(&1u16.to_le_bytes());
        pe[pe_off + 20..pe_off + 22].copy_from_slice(&opt_size.to_le_bytes());

        let opt_off = pe_off + 24;
        pe[opt_off..opt_off + 2].copy_from_slice(&0x020Bu16.to_le_bytes());
        pe[opt_off + 108..opt_off + 112].copy_from_slice(&16u32.to_le_bytes());
        pe[opt_off + 128..opt_off + 132].copy_from_slice(&rsrc_rva.to_le_bytes());
        pe[opt_off + 132..opt_off + 136].copy_from_slice(&(rsrc_len as u32).to_le_bytes());

        pe[section_off..section_off + 5].copy_from_slice(b".rsrc");
        pe[section_off + 8..section_off + 12].copy_from_slice(&(rsrc_len as u32).to_le_bytes());
        pe[section_off + 12..section_off + 16].copy_from_slice(&rsrc_rva.to_le_bytes());
        pe[section_off + 16..section_off + 20].copy_from_slice(&(rsrc_len as u32).to_le_bytes());
        pe[section_off + 20..section_off + 24].copy_from_slice(&rsrc_file.to_le_bytes());
        pe[rsrc_file as usize..].copy_from_slice(&rsrc[..rsrc_len]);

        let img0 = extract_pe_icon_from_reader(&mut Cursor::new(&pe), 0).unwrap();
        assert_eq!((img0.width(), img0.height()), (256, 256));
        let img1 = extract_pe_icon_from_reader(&mut Cursor::new(&pe), 1).unwrap();
        assert_eq!((img1.width(), img1.height()), (48, 48));
        let img_neg = extract_pe_icon_from_reader(&mut Cursor::new(&pe), -101).unwrap();
        assert_eq!((img_neg.width(), img_neg.height()), (48, 48));
    }

    #[test]
    fn trim_jumbo_corner_padding_crops_small_corner_icon_but_preserves_full_canvas() {
        let mut corner = RgbaBuffer::from_pixel(256, 256, [0, 0, 0, 0]);
        for y in 0..32 {
            for x in 0..32 {
                corner.put_pixel(x, y, [255, 0, 0, 255]);
            }
        }
        let cropped = trim_jumbo_corner_padding(corner);
        assert_eq!((cropped.width(), cropped.height()), (32, 32));

        let mut full = RgbaBuffer::from_pixel(256, 256, [0, 0, 0, 0]);
        for y in 16..240 {
            for x in 16..240 {
                full.put_pixel(x, y, [0, 255, 0, 255]);
            }
        }
        let kept = trim_jumbo_corner_padding(full);
        assert_eq!((kept.width(), kept.height()), (256, 256));

        // High-DPI SHIL_JUMBO corner (e.g. 72/96px at 150-200% scaling) trims to 96px.
        let mut dpi_corner = RgbaBuffer::from_pixel(256, 256, [0, 0, 0, 0]);
        for y in 0..84 {
            for x in 0..84 {
                dpi_corner.put_pixel(x, y, [0, 128, 255, 255]);
            }
        }
        let cropped_dpi = trim_jumbo_corner_padding(dpi_corner);
        assert_eq!((cropped_dpi.width(), cropped_dpi.height()), (96, 96));
    }

    #[test]
    fn legacy_shell_frame_detector_identifies_framed_centered_icon_and_ignores_full_art() {
        let mut framed = RgbaBuffer::from_pixel(256, 256, [0, 0, 0, 0]);
        // Real Windows 10/11 Explorer 5px translucent outer border around legacy 48px icons (.vbs).
        for (d, alpha) in [38u8, 38, 77, 51, 26].into_iter().enumerate() {
            let d = d as u32;
            for x in d..256 - d {
                framed.put_pixel(x, d, [0, 0, 0, alpha]);
                framed.put_pixel(x, 255 - d, [0, 0, 0, alpha]);
            }
            for y in d..256 - d {
                framed.put_pixel(d, y, [0, 0, 0, alpha]);
                framed.put_pixel(255 - d, y, [0, 0, 0, alpha]);
            }
        }
        for y in 104..152 {
            for x in 108..149 {
                framed.put_pixel(x, y, [0, 128, 128, 255]);
            }
        }
        assert_eq!(legacy_shell_frame_core_side(&framed), Some(48));
        assert!(has_translucent_shell_frame(&framed));
        let cropped = crop_centered_shell_core(&framed, 48);
        assert_eq!((cropped.width(), cropped.height()), (48, 48));
        assert!(cropped.pixels().any(|p| p[3] == 255));

        // 64px re-query that still wraps a 48px icon in a translucent Explorer border is rejected.
        let mut framed_64 = RgbaBuffer::from_pixel(64, 64, [0, 0, 0, 0]);
        for (d, alpha) in [51u8, 40, 24].into_iter().enumerate() {
            let d = d as u32;
            for x in d..64 - d {
                framed_64.put_pixel(x, d, [0, 0, 0, alpha]);
                framed_64.put_pixel(x, 63 - d, [0, 0, 0, alpha]);
            }
            for y in d..64 - d {
                framed_64.put_pixel(d, y, [0, 0, 0, alpha]);
                framed_64.put_pixel(63 - d, y, [0, 0, 0, alpha]);
            }
        }
        for y in 8..56 {
            for x in 12..52 {
                framed_64.put_pixel(x, y, [0, 128, 128, 255]);
            }
        }
        assert!(has_translucent_shell_frame(&framed_64));

        // Native unframed 48px icon touching top/bottom edges is accepted.
        let mut native_48 = RgbaBuffer::from_pixel(48, 48, [0, 0, 0, 0]);
        for y in 0..48 {
            for x in 4..44 {
                native_48.put_pixel(x, y, [0, 128, 128, 255]);
            }
        }
        assert!(!has_translucent_shell_frame(&native_48));

        // High-DPI (e.g. 200%) 10px outer frame around a 72px centered core still detects cleanly.
        let mut hidpi_framed = RgbaBuffer::from_pixel(256, 256, [0, 0, 0, 0]);
        for d in 0..10u32 {
            let alpha = 72u8.saturating_sub((d as u8) * 5);
            for x in d..256 - d {
                hidpi_framed.put_pixel(x, d, [0, 0, 0, alpha]);
                hidpi_framed.put_pixel(x, 255 - d, [0, 0, 0, alpha]);
            }
            for y in d..256 - d {
                hidpi_framed.put_pixel(d, y, [0, 0, 0, alpha]);
                hidpi_framed.put_pixel(255 - d, y, [0, 0, 0, alpha]);
            }
        }
        for y in 92..164 {
            for x in 92..164 {
                hidpi_framed.put_pixel(x, y, [40, 140, 220, 255]);
            }
        }
        assert_eq!(legacy_shell_frame_core_side(&hidpi_framed), Some(72));

        let mut full = RgbaBuffer::from_pixel(256, 256, [0, 0, 0, 0]);
        for y in 16..240 {
            for x in 45..212 {
                full.put_pixel(x, y, [240, 240, 240, 255]);
            }
        }
        assert_eq!(legacy_shell_frame_core_side(&full), None);
        assert!(!has_translucent_shell_frame(&full));
    }

    #[cfg(windows)]
    #[test]
    fn wic_png_roundtrip_preserves_exact_straight_rgba_and_alpha() {
        let mut src = RgbaBuffer::new(4, 2);
        let samples = [
            [0, 0, 0, 0],
            [255, 10, 200, 1],
            [12, 34, 56, 128],
            [255, 0, 0, 255],
            [0, 255, 0, 255],
            [0, 0, 255, 255],
            [200, 100, 50, 17],
            [255, 255, 255, 255],
        ];
        for (i, px) in samples.into_iter().enumerate() {
            src.put_pixel((i % 4) as u32, (i / 4) as u32, px);
        }
        let png = encode(src.clone()).unwrap();
        assert!(png.starts_with(&PNG_SIGNATURE));
        let decoded = decode(&png).unwrap();
        assert_eq!(decoded, src);
    }

    #[cfg(windows)]
    #[test]
    fn wic_decodes_jpeg_and_enforces_pre_decode_limits() {
        use windows::Win32::Graphics::Imaging::GUID_ContainerFormatJpeg;

        let jpeg =
            wic::encode_24bpp_test_image(64, 48, [220, 40, 30], GUID_ContainerFormatJpeg).unwrap();
        let decoded = decode_source_bytes(&jpeg, MAX_SOURCE_EDGE, MAX_SOURCE_ALLOC).unwrap();
        assert_eq!(decoded.dimensions(), (64, 48));
        let px = decoded.get_pixel(32, 24);
        assert!(px[0] > 200 && px[1] < 60 && px[2] < 60 && px[3] == 255);

        // Exceeding `max_edge` or `max_alloc` fails before pixel allocation.
        assert!(decode_source_bytes(&jpeg, 32, MAX_SOURCE_ALLOC).is_none());
        assert!(decode_source_bytes(&jpeg, MAX_SOURCE_EDGE, 1024).is_none());

        // A crafted PNG IHDR claiming 5000x5000 (> MAX_SOURCE_EDGE) is rejected via GetSize()
        // before CopyPixels allocates pixel memory.
        let mut bomb = encode_png_rgba(1, 1);
        bomb[16..20].copy_from_slice(&5000u32.to_be_bytes());
        bomb[20..24].copy_from_slice(&5000u32.to_be_bytes());
        let crc = crc32_ieee(&bomb[12..29]);
        bomb[29..33].copy_from_slice(&crc.to_be_bytes());
        assert!(decode_source_bytes(&bomb, MAX_SOURCE_EDGE, MAX_SOURCE_ALLOC).is_none());

        // Stored icon decode caps dimensions at 256x256.
        let png300 = encode_png_rgba(300, 300);
        assert!(decode(&png300).is_none());
        assert_eq!(
            decode_source_bytes(&png300, MAX_SOURCE_EDGE, MAX_SOURCE_ALLOC)
                .unwrap()
                .dimensions(),
            (300, 300)
        );

        // Extreme aspect ratios and 1x1 resampling stay clean.
        let tiny = RgbaBuffer::from_pixel(1, 1, [42, 84, 126, 200]);
        let up = downscale_for_display(tiny, 32);
        assert_eq!(up.dimensions(), (32, 32));
        assert!(
            up.rgba
                .as_chunks::<4>()
                .0
                .iter()
                .all(|p| *p == [42, 84, 126, 200])
        );
    }

    #[cfg(windows)]
    fn crc32_ieee(bytes: &[u8]) -> u32 {
        let mut crc = 0xFFFF_FFFFu32;
        for &b in bytes {
            crc ^= u32::from(b);
            for _ in 0..8 {
                crc = if crc & 1 != 0 {
                    (crc >> 1) ^ 0xEDB8_8320
                } else {
                    crc >> 1
                };
            }
        }
        !crc
    }

    #[cfg(windows)]
    #[test]
    fn wic_handles_dib_ico_and_sta_com_apartment() {
        use windows::Win32::System::Com::{
            COINIT_APARTMENTTHREADED, CoInitializeEx, CoUninitialize,
        };

        // Build a 1-frame 2x2 32bpp DIB ICO (bottom-up BGRA + 1-bit AND mask).
        let mut dib = Vec::new();
        dib.extend_from_slice(&40u32.to_le_bytes()); // biSize
        dib.extend_from_slice(&2i32.to_le_bytes()); // biWidth
        dib.extend_from_slice(&4i32.to_le_bytes()); // biHeight (2 * height for XOR + AND)
        dib.extend_from_slice(&1u16.to_le_bytes()); // biPlanes
        dib.extend_from_slice(&32u16.to_le_bytes()); // biBitCount
        dib.extend_from_slice(&0u32.to_le_bytes()); // BI_RGB
        dib.extend_from_slice(&0u32.to_le_bytes()); // biSizeImage
        dib.extend_from_slice(&[0u8; 16]); // XPels, YPels, ClrUsed, ClrImportant
        // Bottom row (y=1): two pixels BGRA -> RGBA [10, 20, 30, 255] and [40, 50, 60, 128]
        dib.extend_from_slice(&[30, 20, 10, 255, 60, 50, 40, 128]);
        // Top row (y=0): two pixels BGRA -> RGBA [200, 100, 50, 255] and [0, 0, 0, 0]
        dib.extend_from_slice(&[50, 100, 200, 255, 0, 0, 0, 0]);
        // 1-bit AND mask: 2 rows, each padded to 4 bytes
        dib.extend_from_slice(&[0, 0, 0, 0, 0, 0, 0, 0]);

        let mut ico = Vec::new();
        ico.extend_from_slice(&[0, 0, 1, 0, 1, 0]);
        ico.extend_from_slice(&[2, 2, 0, 0]);
        ico.extend_from_slice(&1u16.to_le_bytes());
        ico.extend_from_slice(&32u16.to_le_bytes());
        ico.extend_from_slice(&(dib.len() as u32).to_le_bytes());
        ico.extend_from_slice(&22u32.to_le_bytes());
        ico.extend_from_slice(&dib);

        let decoded = decode_best_ico(&ico).unwrap();
        assert_eq!(decoded.dimensions(), (2, 2));
        assert_eq!(decoded.get_pixel(0, 0), [200, 100, 50, 255]);
        assert_eq!(decoded.get_pixel(1, 0), [0, 0, 0, 0]);
        assert_eq!(decoded.get_pixel(0, 1), [10, 20, 30, 255]);
        assert_eq!(decoded.get_pixel(1, 1), [40, 50, 60, 128]);

        // Verify WIC works safely on a thread already initialized as STA (RPC_E_CHANGED_MODE).
        let sta_result = std::thread::spawn(move || {
            let hr = unsafe { CoInitializeEx(None, COINIT_APARTMENTTHREADED) };
            assert!(hr.is_ok(), "STA init failed: {hr:?}");
            let img = decode_best_ico(&ico).expect("decode ICO on STA thread");
            let png = encode(img).expect("encode PNG on STA thread");
            let roundtrip = decode(&png).expect("decode PNG on STA thread");
            unsafe { CoUninitialize() };
            roundtrip.dimensions()
        })
        .join()
        .unwrap();
        assert_eq!(sta_result, (2, 2));
    }

    #[cfg(windows)]
    #[test]
    fn from_file_handles_png_jpeg_ico_and_rejects_oversized_files() {
        use windows::Win32::Graphics::Imaging::GUID_ContainerFormatJpeg;

        let dir = tempfile::tempdir().unwrap();
        let png_path = dir.path().join("sample.png");
        let jpg_path = dir.path().join("sample.jpg");
        let ico_path = dir.path().join("sample.ico");

        std::fs::write(&png_path, encode_png_rgba(200, 100)).unwrap();
        std::fs::write(
            &jpg_path,
            wic::encode_24bpp_test_image(200, 100, [10, 80, 190], GUID_ContainerFormatJpeg)
                .unwrap(),
        )
        .unwrap();
        std::fs::write(&ico_path, include_bytes!("../../../ui/icons/raptim.ico")).unwrap();

        let from_png = decode(&from_file(&png_path).unwrap()).unwrap();
        assert_eq!(from_png.dimensions(), (128, 64));

        let from_jpg = decode(&from_file(&jpg_path).unwrap()).unwrap();
        assert_eq!(from_jpg.dimensions(), (128, 64));

        let from_ico = decode(&from_file(&ico_path).unwrap()).unwrap();
        assert_eq!(from_ico.dimensions(), (128, 128));

        // Multi-frame ICO without `.ico` extension still selects largest frame via WIC decoder.
        let renamed_ico = dir.path().join("sample.dat");
        std::fs::write(&renamed_ico, include_bytes!("../../../ui/icons/raptim.ico")).unwrap();
        let from_renamed = decode(&from_file(&renamed_ico).unwrap()).unwrap();
        assert_eq!(from_renamed.dimensions(), (128, 128));

        // Files larger than MAX_SOURCE_BYTES (16 MiB) are rejected before reading pixels.
        let huge_path = dir.path().join("huge.png");
        let huge_file = std::fs::File::create(&huge_path).unwrap();
        huge_file.set_len(MAX_SOURCE_BYTES + 1).unwrap();
        drop(huge_file);
        assert!(matches!(from_file(&huge_path), Err(Error::Invalid(_))));
    }

    #[cfg(windows)]
    #[test]
    fn shell32_pe_icon_extracts_via_mun_fallback() {
        let shell32 = Path::new(r"C:\Windows\System32\shell32.dll");
        if shell32.is_file() {
            let icon = extract_pe_icon(shell32, 0).expect("shell32.dll should resolve via .mun");
            assert!(icon.width() >= 32 && icon.height() >= 32);
            let previews = list_pe_icon_previews(shell32, 32, 16).unwrap();
            assert!(!previews.is_empty());
        }
    }

    #[test]
    fn bgra_resample_matches_rgba_resample_bit_for_bit() {
        let mut rgba = RgbaBuffer::new(96, 64);
        let mut bgra = Vec::with_capacity(96 * 64 * 4);
        for y in 0..64u32 {
            for x in 0..96u32 {
                let r = ((x * 5 + y * 3) & 0xFF) as u8;
                let g = ((x * 2 + y * 7) & 0xFF) as u8;
                let b = ((x * 11 + y) & 0xFF) as u8;
                let a = if (x + y) % 5 == 0 {
                    0
                } else if (x + y) % 3 == 0 {
                    143
                } else {
                    255
                };
                rgba.put_pixel(x, y, [r, g, b, a]);
                bgra.extend_from_slice(&[b, g, r, a]);
            }
        }
        let mut scratch = resample::ResampleScratch::default();
        for (dst_w, dst_h, filter) in [
            (48, 32, resample::ResampleFilter::CatmullRom),
            (37, 25, resample::ResampleFilter::Lanczos3),
            (43, 29, resample::ResampleFilter::Lanczos3),
        ] {
            let from_rgba = resample::resample_premultiplied_rgba(&rgba, dst_w, dst_h, filter);
            let from_bgra = resample::resample_premultiplied_raw(
                &bgra,
                96,
                64,
                true,
                dst_w,
                dst_h,
                filter,
                &mut scratch,
            );
            assert_eq!(from_bgra, from_rgba, "{dst_w}x{dst_h} {filter:?}");
        }
    }
}
