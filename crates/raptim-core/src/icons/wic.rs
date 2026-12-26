//! Windows Imaging Component (WIC) codec for PNG, JPEG, and ICO decoding and PNG encoding.

use super::RgbaBuffer;
use std::sync::OnceLock;
use windows::Win32::{
    Foundation::{E_FAIL, E_INVALIDARG, HGLOBAL, RPC_E_CHANGED_MODE},
    Graphics::Imaging::{
        CLSID_WICImagingFactory, GUID_ContainerFormatIco, GUID_ContainerFormatPng,
        GUID_WICPixelFormat32bppBGRA, GUID_WICPixelFormat32bppRGBA, IWICBitmapFrameDecode,
        IWICBitmapFrameEncode, IWICImagingFactory, IWICPalette, WICBitmapDitherTypeNone,
        WICBitmapEncoderNoCache, WICBitmapPaletteTypeCustom, WICDecodeMetadataCacheOnDemand,
    },
    System::{
        Com::{
            CLSCTX_INPROC_SERVER, COINIT_MULTITHREADED, CoCreateInstance, CoIncrementMTAUsage,
            CoInitializeEx, CoUninitialize, STATFLAG_NONAME, STATSTG,
            StructuredStorage::{CreateStreamOnHGlobal, GetHGlobalFromStream, IPropertyBag2},
        },
        Memory::{GlobalLock, GlobalSize, GlobalUnlock},
    },
};

#[derive(Clone, Copy, Debug)]
pub(super) struct DecodeLimits {
    pub max_bytes: usize,
    pub max_edge: u32,
    pub max_alloc: u64,
}

struct ComScope {
    uninit: bool,
}

/// Keeps the process COM MTA active across transient WIC worker pools so creating/dropping
/// MTA worker threads does not repeatedly initialize and tear down the process MTA apartment.
fn ensure_mta_warm() {
    static MTA_COOKIE: OnceLock<usize> = OnceLock::new();
    let _ = MTA_COOKIE.get_or_init(|| {
        unsafe { CoIncrementMTAUsage() }
            .map(|cookie| cookie.0 as usize)
            .unwrap_or(0)
    });
}

impl ComScope {
    fn new() -> windows_core::Result<Self> {
        ensure_mta_warm();
        let hr = unsafe { CoInitializeEx(None, COINIT_MULTITHREADED) };
        if hr.is_ok() {
            Ok(Self { uninit: true })
        } else if hr == RPC_E_CHANGED_MODE {
            // Thread is already initialized (typically STA); COM is active and owned elsewhere.
            Ok(Self { uninit: false })
        } else {
            Err(hr.into())
        }
    }
}

impl Drop for ComScope {
    fn drop(&mut self) {
        if self.uninit {
            unsafe {
                CoUninitialize();
            }
        }
    }
}

/// Scoped COM + `IWICImagingFactory` pair.
///
/// Field declaration order ensures `factory` is released before `_com` calls `CoUninitialize`.
pub(super) struct WicSession {
    factory: IWICImagingFactory,
    _com: ComScope,
}

impl WicSession {
    pub(super) fn new() -> windows_core::Result<Self> {
        let com = ComScope::new()?;
        let factory: IWICImagingFactory =
            unsafe { CoCreateInstance(&CLSID_WICImagingFactory, None, CLSCTX_INPROC_SERVER) }?;
        Ok(Self { factory, _com: com })
    }

    pub(super) fn decode_bytes(
        &self,
        bytes: &[u8],
        limits: DecodeLimits,
    ) -> windows_core::Result<RgbaBuffer> {
        let mut buf = Vec::new();
        let (width, height, bgra) = self.decode_bytes_into(bytes, limits, &mut buf)?;
        if bgra {
            for px in buf.as_chunks_mut::<4>().0 {
                px.swap(0, 2);
            }
        }
        RgbaBuffer::from_raw(width, height, buf)
            .ok_or_else(|| windows_core::Error::from(E_INVALIDARG))
    }

    /// Decodes image bytes into caller-owned reusable buffer `buf`, returning
    /// `(width, height, is_bgra)` so downstream resamplers can skip the full-image `B<->R` swap.
    pub(super) fn decode_bytes_into(
        &self,
        bytes: &[u8],
        limits: DecodeLimits,
        buf: &mut Vec<u8>,
    ) -> windows_core::Result<(u32, u32, bool)> {
        if bytes.is_empty() || bytes.len() > limits.max_bytes {
            return Err(windows_core::Error::from(E_INVALIDARG));
        }

        // `InitializeFromMemory` borrows `bytes` for the lifetime of `stream` and any decoder
        // attached to it; all WIC objects below drop before `decode_bytes_into` returns.
        let stream = unsafe { self.factory.CreateStream() }?;
        unsafe { stream.InitializeFromMemory(bytes) }?;

        // Fast path for stored PNG icons: instantiate the PNG decoder directly instead of
        // probing all registered WIC codecs.
        if bytes.starts_with(b"\x89PNG\r\n\x1a\n") {
            let decoder = unsafe {
                self.factory
                    .CreateDecoder(&GUID_ContainerFormatPng, std::ptr::null())
            }?;
            unsafe { decoder.Initialize(&stream, WICDecodeMetadataCacheOnDemand) }?;
            let frame = unsafe { decoder.GetFrame(0) }?;
            return unsafe { decode_frame_into(&self.factory, &frame, limits, buf) };
        }

        let decoder = unsafe {
            self.factory.CreateDecoderFromStream(
                &stream,
                std::ptr::null(),
                WICDecodeMetadataCacheOnDemand,
            )
        }?;

        let frame_count = unsafe { decoder.GetFrameCount() }?;
        if frame_count == 0 {
            return Err(windows_core::Error::from(E_INVALIDARG));
        }

        let container = unsafe { decoder.GetContainerFormat() }.unwrap_or_default();
        if container == GUID_ContainerFormatIco && frame_count > 1 {
            let scan = frame_count.min(256);
            let mut candidates = Vec::with_capacity(scan as usize);
            for index in 0..scan {
                let Ok(frame) = (unsafe { decoder.GetFrame(index) }) else {
                    continue;
                };
                let (mut w, mut h) = (0u32, 0u32);
                if unsafe { frame.GetSize(&mut w, &mut h) }.is_err()
                    || !dimensions_within_limits(w, h, limits)
                {
                    continue;
                }
                candidates.push(((w.max(h), w.min(h)), index, frame));
            }
            candidates.sort_unstable_by(|a, b| b.0.cmp(&a.0).then_with(|| a.1.cmp(&b.1)));
            let mut fallback: Option<(u32, u32, bool, Vec<u8>)> = None;
            for (_, _, frame) in candidates {
                if let Ok((w, h, bgra)) =
                    unsafe { decode_frame_into(&self.factory, &frame, limits, buf) }
                {
                    // Alpha sits at byte 3 in both RGBA and BGRA.
                    if buf.as_chunks::<4>().0.iter().any(|p| p[3] > 0) {
                        return Ok((w, h, bgra));
                    }
                    if fallback.is_none() {
                        fallback = Some((w, h, bgra, buf.clone()));
                    }
                }
            }
            if let Some((w, h, bgra, saved)) = fallback {
                *buf = saved;
                return Ok((w, h, bgra));
            }
            return Err(windows_core::Error::from(E_FAIL));
        }

        let frame = unsafe { decoder.GetFrame(0) }?;
        unsafe { decode_frame_into(&self.factory, &frame, limits, buf) }
    }

    pub(super) fn encode_png(&self, image: &RgbaBuffer) -> windows_core::Result<Vec<u8>> {
        let (width, height) = image.dimensions();
        if width == 0 || height == 0 {
            return Err(windows_core::Error::from(E_INVALIDARG));
        }
        let stride = width
            .checked_mul(4)
            .ok_or_else(|| windows_core::Error::from(E_INVALIDARG))?;

        let stream = unsafe { CreateStreamOnHGlobal(HGLOBAL::default(), true) }?;
        let encoder = unsafe {
            self.factory
                .CreateEncoder(&GUID_ContainerFormatPng, std::ptr::null())
        }?;
        unsafe { encoder.Initialize(&stream, WICBitmapEncoderNoCache) }?;

        let mut frame: Option<IWICBitmapFrameEncode> = None;
        unsafe { encoder.CreateNewFrame(&mut frame, std::ptr::null_mut()) }?;
        let frame = frame.ok_or_else(|| windows_core::Error::from(E_FAIL))?;
        unsafe { frame.Initialize(None::<&IPropertyBag2>) }?;
        unsafe { frame.SetSize(width, height) }?;

        let mut format = GUID_WICPixelFormat32bppBGRA;
        unsafe { frame.SetPixelFormat(&mut format) }?;
        if format == GUID_WICPixelFormat32bppBGRA {
            let mut bgra = image.as_raw().to_vec();
            for px in bgra.as_chunks_mut::<4>().0 {
                px.swap(0, 2);
            }
            unsafe { frame.WritePixels(height, stride, &bgra) }?;
        } else if format == GUID_WICPixelFormat32bppRGBA {
            unsafe { frame.WritePixels(height, stride, image.as_raw()) }?;
        } else {
            return Err(windows_core::Error::from(E_FAIL));
        }

        unsafe { frame.Commit() }?;
        unsafe { encoder.Commit() }?;
        drop(frame);
        drop(encoder);

        read_hglobal_stream(&stream)
    }
}

fn dimensions_within_limits(width: u32, height: u32, limits: DecodeLimits) -> bool {
    if width == 0 || height == 0 || width > limits.max_edge || height > limits.max_edge {
        return false;
    }
    let Some(total) = u64::from(width)
        .checked_mul(u64::from(height))
        .and_then(|px| px.checked_mul(4))
    else {
        return false;
    };
    total <= limits.max_alloc
}

unsafe fn decode_frame_into(
    factory: &IWICImagingFactory,
    frame: &IWICBitmapFrameDecode,
    limits: DecodeLimits,
    buf: &mut Vec<u8>,
) -> windows_core::Result<(u32, u32, bool)> {
    let (mut width, mut height) = (0u32, 0u32);
    unsafe { frame.GetSize(&mut width, &mut height) }?;
    if !dimensions_within_limits(width, height, limits) {
        return Err(windows_core::Error::from(E_INVALIDARG));
    }

    let stride = width
        .checked_mul(4)
        .ok_or_else(|| windows_core::Error::from(E_INVALIDARG))?;
    let total = usize::try_from(u64::from(stride) * u64::from(height))
        .map_err(|_| windows_core::Error::from(E_INVALIDARG))?;
    if buf.len() < total {
        buf.resize(total, 0);
    }

    let pixel_format = unsafe { frame.GetPixelFormat() }?;
    let is_bgra = if pixel_format == GUID_WICPixelFormat32bppBGRA {
        unsafe { frame.CopyPixels(std::ptr::null(), stride, &mut buf[..total]) }?;
        true
    } else if pixel_format == GUID_WICPixelFormat32bppRGBA {
        unsafe { frame.CopyPixels(std::ptr::null(), stride, &mut buf[..total]) }?;
        false
    } else {
        // Prefer WIC's native 32bppBGRA conversion first: downstream `premultiply_row` handles
        // BGRA in-register at zero extra cost, avoiding an internal WIC channel swap or retry.
        let converter = unsafe { factory.CreateFormatConverter() }?;
        if unsafe {
            converter.Initialize(
                frame,
                &GUID_WICPixelFormat32bppBGRA,
                WICBitmapDitherTypeNone,
                None::<&IWICPalette>,
                0.0,
                WICBitmapPaletteTypeCustom,
            )
        }
        .is_ok()
        {
            unsafe { converter.CopyPixels(std::ptr::null(), stride, &mut buf[..total]) }?;
            true
        } else {
            let converter = unsafe { factory.CreateFormatConverter() }?;
            unsafe {
                converter.Initialize(
                    frame,
                    &GUID_WICPixelFormat32bppRGBA,
                    WICBitmapDitherTypeNone,
                    None::<&IWICPalette>,
                    0.0,
                    WICBitmapPaletteTypeCustom,
                )
            }?;
            unsafe { converter.CopyPixels(std::ptr::null(), stride, &mut buf[..total]) }?;
            false
        }
    };

    buf.truncate(total);
    Ok((width, height, is_bgra))
}

struct GlobalLockGuard {
    hglobal: HGLOBAL,
    ptr: *const u8,
}

impl GlobalLockGuard {
    unsafe fn lock(hglobal: HGLOBAL) -> windows_core::Result<Self> {
        let ptr = unsafe { GlobalLock(hglobal) }.cast::<u8>();
        if ptr.is_null() {
            return Err(windows_core::Error::from_thread());
        }
        Ok(Self { hglobal, ptr })
    }
}

impl Drop for GlobalLockGuard {
    fn drop(&mut self) {
        unsafe {
            let _ = GlobalUnlock(self.hglobal);
        }
    }
}

fn read_hglobal_stream(
    stream: &windows::Win32::System::Com::IStream,
) -> windows_core::Result<Vec<u8>> {
    let mut stat = STATSTG::default();
    unsafe { stream.Stat(&mut stat, STATFLAG_NONAME) }?;
    let len = usize::try_from(stat.cbSize).map_err(|_| windows_core::Error::from(E_FAIL))?;
    if len == 0 {
        return Err(windows_core::Error::from(E_FAIL));
    }

    let hglobal = unsafe { GetHGlobalFromStream(stream) }?;
    let alloc_size = unsafe { GlobalSize(hglobal) };
    if len > alloc_size {
        return Err(windows_core::Error::from(E_FAIL));
    }
    let guard = unsafe { GlobalLockGuard::lock(hglobal) }?;
    let bytes = unsafe { std::slice::from_raw_parts(guard.ptr, len) }.to_vec();
    drop(guard);
    Ok(bytes)
}

pub(super) fn decode_bytes(bytes: &[u8], limits: DecodeLimits) -> windows_core::Result<RgbaBuffer> {
    let session = WicSession::new()?;
    session.decode_bytes(bytes, limits)
}

pub(super) fn encode_png(image: &RgbaBuffer) -> windows_core::Result<Vec<u8>> {
    let session = WicSession::new()?;
    session.encode_png(image)
}

#[cfg(test)]
pub(super) fn encode_24bpp_test_image(
    width: u32,
    height: u32,
    rgb: [u8; 3],
    container: windows_core::GUID,
) -> windows_core::Result<Vec<u8>> {
    use windows::Win32::Graphics::Imaging::GUID_WICPixelFormat24bppBGR;

    let session = WicSession::new()?;
    let stride = width
        .checked_mul(3)
        .ok_or_else(|| windows_core::Error::from(E_INVALIDARG))?;
    let mut bgr = Vec::with_capacity(stride as usize * height as usize);
    for _ in 0..(width as usize * height as usize) {
        bgr.extend_from_slice(&[rgb[2], rgb[1], rgb[0]]);
    }

    let stream = unsafe { CreateStreamOnHGlobal(HGLOBAL::default(), true) }?;
    let encoder = unsafe { session.factory.CreateEncoder(&container, std::ptr::null()) }?;
    unsafe { encoder.Initialize(&stream, WICBitmapEncoderNoCache) }?;
    let mut frame: Option<IWICBitmapFrameEncode> = None;
    unsafe { encoder.CreateNewFrame(&mut frame, std::ptr::null_mut()) }?;
    let frame = frame.ok_or_else(|| windows_core::Error::from(E_FAIL))?;
    unsafe { frame.Initialize(None::<&IPropertyBag2>) }?;
    unsafe { frame.SetSize(width, height) }?;
    let mut format = GUID_WICPixelFormat24bppBGR;
    unsafe { frame.SetPixelFormat(&mut format) }?;
    if format != GUID_WICPixelFormat24bppBGR {
        return Err(windows_core::Error::from(E_FAIL));
    }
    unsafe { frame.WritePixels(height, stride, &bgr) }?;
    unsafe { frame.Commit() }?;
    unsafe { encoder.Commit() }?;
    drop(frame);
    drop(encoder);
    read_hglobal_stream(&stream)
}
