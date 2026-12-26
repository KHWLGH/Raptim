//! Display/monitor enumeration & caching, window geometry queries, saved-window restore planning,
//! pointer/modifier input probes, and OS theme/locale/animation preference readers.

use super::{NativeWindow, hwnd_from_native};
use std::{
    cell::RefCell,
    sync::atomic::{AtomicU8, Ordering},
};
use windows::{
    Win32::{
        Foundation::{ERROR_SUCCESS, LPARAM, POINT, RECT},
        Graphics::Gdi::{
            EnumDisplayMonitors, GetMonitorInfoW, HDC, HMONITOR, MONITOR_DEFAULTTONEAREST,
            MONITORINFO, MONITORINFOEXW, MonitorFromPoint, MonitorFromRect, MonitorFromWindow,
        },
        System::Threading::GetCurrentProcessId,
        UI::{
            Input::KeyboardAndMouse::{
                GetAsyncKeyState, GetCapture, GetKeyState, VK_CONTROL, VK_LBUTTON, VK_LWIN,
                VK_MBUTTON, VK_MENU, VK_RBUTTON, VK_RWIN, VK_SHIFT,
            },
            WindowsAndMessaging::{
                GetCursorPos, GetForegroundWindow, GetSystemMetrics, GetWindowRect,
                GetWindowThreadProcessId, SM_SWAPBUTTON, SPI_GETCLIENTAREAANIMATION,
                SYSTEM_PARAMETERS_INFO_UPDATE_FLAGS, SystemParametersInfoW,
            },
        },
    },
    core::{PCWSTR, w},
};

pub fn try_cursor() -> Option<(i32, i32)> {
    unsafe {
        let mut p = POINT::default();
        GetCursorPos(&mut p).is_ok().then_some((p.x, p.y))
    }
}

pub fn cursor() -> (i32, i32) {
    try_cursor().unwrap_or((0, 0))
}

pub fn mouse_down() -> bool {
    unsafe {
        let primary = if GetSystemMetrics(SM_SWAPBUTTON) != 0 {
            VK_RBUTTON
        } else {
            VK_LBUTTON
        };
        GetAsyncKeyState(i32::from(primary.0)) < 0
    }
}

pub fn any_mouse_button_down() -> bool {
    unsafe {
        [VK_LBUTTON, VK_RBUTTON, VK_MBUTTON]
            .into_iter()
            .any(|vk| (GetAsyncKeyState(i32::from(vk.0)) as u16 & 0x8000) != 0)
    }
}

pub fn has_mouse_capture(window: NativeWindow) -> bool {
    hwnd_from_native(window).is_some_and(|hwnd| unsafe { GetCapture() == hwnd })
}

pub fn key_modifiers() -> u32 {
    unsafe {
        let mut flags = 0;
        for (key, bit) in [
            (VK_CONTROL, 2),
            (VK_MENU, 1),
            (VK_SHIFT, 4),
            (VK_LWIN, 8),
            (VK_RWIN, 8),
        ] {
            if GetKeyState(key.0 as i32) < 0 {
                flags |= bit;
            }
        }
        flags
    }
}

pub fn app_has_focus() -> bool {
    unsafe {
        let mut pid = 0;
        GetWindowThreadProcessId(GetForegroundWindow(), Some(&mut pid));
        pid == GetCurrentProcessId()
    }
}

pub fn window_active(window: NativeWindow) -> bool {
    hwnd_from_native(window).is_some_and(|hwnd| unsafe { GetForegroundWindow() == hwnd })
}

pub fn os_scale_factor(window: NativeWindow) -> Option<f32> {
    let hwnd = hwnd_from_native(window)?;
    let dpi = unsafe { windows::Win32::UI::HiDpi::GetDpiForWindow(hwnd) };
    (dpi > 0).then_some(dpi as f32 / 96.0)
}

/// Computes the physical screen position that centers a child of `child_size` on `parent`'s
/// monitor, including negative monitor origins.
pub fn centered_child_position(parent: NativeWindow, child_size: (i32, i32)) -> Option<(i32, i32)> {
    let (parent_rect, work) = geometry(parent)?;
    Some(crate::windowing::centered_position(
        parent_rect,
        child_size,
        work,
    ))
}

pub fn monitor_work_and_scale_at(
    point: (i32, i32),
) -> Option<(crate::windowing::Rect, Option<f32>)> {
    use windows::Win32::UI::HiDpi::{GetDpiForMonitor, MDT_EFFECTIVE_DPI};
    unsafe {
        let monitor = MonitorFromPoint(
            POINT {
                x: point.0,
                y: point.1,
            },
            MONITOR_DEFAULTTONEAREST,
        );
        let mut info = MONITORINFO {
            cbSize: std::mem::size_of::<MONITORINFO>() as u32,
            ..Default::default()
        };
        if !GetMonitorInfoW(monitor, &mut info).as_bool() {
            return None;
        }
        let mut dpi_x = 0u32;
        let mut dpi_y = 0u32;
        let scale = (GetDpiForMonitor(monitor, MDT_EFFECTIVE_DPI, &mut dpi_x, &mut dpi_y).is_ok()
            && dpi_x > 0)
            .then_some(dpi_x as f32 / 96.0);
        let r = info.rcWork;
        Some((
            crate::windowing::Rect {
                x: r.left,
                y: r.top,
                width: r.right - r.left,
                height: r.bottom - r.top,
            },
            scale,
        ))
    }
}

#[derive(Clone, Copy, Debug)]
pub struct CursorScreenPlacement {
    pub x: i32,
    pub y: i32,
    pub width: u32,
    pub height: u32,
    pub min_width: u32,
    pub min_height: u32,
    pub effective_scale: f32,
}

pub fn plan_cursor_screen_placement(
    fallback_os_scale: f32,
    forced_scale: Option<f32>,
    logical_size: (f32, f32),
    min_logical: (f32, f32),
    at_cursor: bool,
) -> Option<CursorScreenPlacement> {
    let point = cursor();
    let (work, monitor_scale) = monitor_work_and_scale_at(point)?;
    let os_scale = monitor_scale.unwrap_or(fallback_os_scale);
    let effective_scale = forced_scale.unwrap_or_else(|| {
        crate::windowing::effective_scale_factor_for_work(
            os_scale,
            crate::windowing::ui_scale_percent(),
            Some(work),
        )
    });
    let (width, height) = crate::windowing::scaled_physical_size(
        logical_size.0.max(min_logical.0),
        logical_size.1.max(min_logical.1),
        effective_scale,
        work,
    );
    let (min_width, min_height) = crate::windowing::scaled_min_physical_size(
        min_logical.0,
        min_logical.1,
        effective_scale,
        Some(work),
    );
    let size = (width as i32, height as i32);
    let (x, y) = if at_cursor {
        crate::windowing::cursor_position(point, size, work)
    } else {
        crate::windowing::centered_position(work, size, work)
    };
    Some(CursorScreenPlacement {
        x,
        y,
        width,
        height,
        min_width,
        min_height,
        effective_scale,
    })
}

thread_local! {
    static MONITOR_CACHE: RefCell<Option<Vec<crate::windowing::Rect>>> = const { RefCell::new(None) };
}

pub fn invalidate_monitors() {
    MONITOR_CACHE.with(|cache| *cache.borrow_mut() = None);
}

unsafe extern "system" fn collect_monitor_rect(
    _: HMONITOR,
    _: HDC,
    rect: *mut RECT,
    data: LPARAM,
) -> windows::core::BOOL {
    if !rect.is_null() {
        let list = unsafe { &mut *(data.0 as *mut Vec<crate::windowing::Rect>) };
        let r = unsafe { *rect };
        list.push(crate::windowing::Rect {
            x: r.left,
            y: r.top,
            width: r.right - r.left,
            height: r.bottom - r.top,
        });
    }
    true.into()
}

pub fn all_monitor_rects() -> Vec<crate::windowing::Rect> {
    MONITOR_CACHE.with(|cache| {
        let mut cached = cache.borrow_mut();
        cached
            .get_or_insert_with(|| {
                let mut list = Vec::new();
                unsafe {
                    let _ = EnumDisplayMonitors(
                        None,
                        None,
                        Some(collect_monitor_rect),
                        LPARAM(&mut list as *mut Vec<crate::windowing::Rect> as isize),
                    );
                }
                list
            })
            .clone()
    })
}

pub fn needs_work_area_clip(window: crate::windowing::Rect, work: crate::windowing::Rect) -> bool {
    crate::docking::needs_work_clip(window, work, all_monitor_rects())
}

static ANIMATIONS_CACHE: AtomicU8 = AtomicU8::new(0);

pub fn invalidate_animations_cache() {
    ANIMATIONS_CACHE.store(0, Ordering::Relaxed);
}

pub fn animations_enabled() -> bool {
    match ANIMATIONS_CACHE.load(Ordering::Relaxed) {
        1 => false,
        2 => true,
        _ => {
            let mut enabled = windows::core::BOOL(1);
            unsafe {
                let _ = SystemParametersInfoW(
                    SPI_GETCLIENTAREAANIMATION,
                    0,
                    Some(&mut enabled as *mut _ as _),
                    SYSTEM_PARAMETERS_INFO_UPDATE_FLAGS(0),
                );
            }
            let result = enabled.as_bool();
            ANIMATIONS_CACHE.store(if result { 2 } else { 1 }, Ordering::Relaxed);
            result
        }
    }
}

/// Reads Windows' app light/dark preference directly from the registry so collapsed
/// or cloaked windows never depend on DWM/winit window-visibility state.
static SYSTEM_DARK_MODE: AtomicU8 = AtomicU8::new(0);

pub fn invalidate_system_dark_mode() {
    SYSTEM_DARK_MODE.store(0, Ordering::Relaxed);
}

pub(super) fn system_dark_mode() -> bool {
    match SYSTEM_DARK_MODE.load(Ordering::Relaxed) {
        1 => return false,
        2 => return true,
        _ => {}
    }
    use windows::Win32::System::Registry::*;
    let mut value = 1u32;
    let mut size = std::mem::size_of::<u32>() as u32;
    let status = unsafe {
        RegGetValueW(
            HKEY_CURRENT_USER,
            w!("Software\\Microsoft\\Windows\\CurrentVersion\\Themes\\Personalize"),
            w!("AppsUseLightTheme"),
            RRF_RT_REG_DWORD,
            None,
            Some((&mut value as *mut u32).cast()),
            Some(&mut size),
        )
    };
    let dark = status == ERROR_SUCCESS && value == 0;
    SYSTEM_DARK_MODE.store(if dark { 2 } else { 1 }, Ordering::Relaxed);
    dark
}

pub fn resolve_dark_mode(theme_mode: u8) -> bool {
    match theme_mode {
        1 => false,
        2 => true,
        _ => system_dark_mode(),
    }
}

fn reg_string_tag(
    subkey: PCWSTR,
    name: PCWSTR,
    flags: windows::Win32::System::Registry::REG_ROUTINE_FLAGS,
) -> Option<String> {
    use windows::Win32::System::Registry::*;
    let mut size = 0u32;
    let status = unsafe {
        RegGetValueW(
            HKEY_CURRENT_USER,
            subkey,
            name,
            flags,
            None,
            None,
            Some(&mut size),
        )
    };
    if status != ERROR_SUCCESS || size < 2 {
        return None;
    }
    let mut buf = vec![0u16; (size as usize).div_ceil(2)];
    let mut read = size;
    let status = unsafe {
        RegGetValueW(
            HKEY_CURRENT_USER,
            subkey,
            name,
            flags,
            None,
            Some(buf.as_mut_ptr().cast()),
            Some(&mut read),
        )
    };
    if status != ERROR_SUCCESS || read < 2 {
        return None;
    }
    let len = (read as usize / 2).min(buf.len());
    let first = buf[..len].split(|&c| c == 0).next().unwrap_or(&[]);
    let text = String::from_utf16_lossy(first).trim().to_string();
    (!text.is_empty()).then_some(text)
}

static SYSTEM_LOCALE: AtomicU8 = AtomicU8::new(0);

pub fn invalidate_system_locale_cache() {
    SYSTEM_LOCALE.store(0, Ordering::Relaxed);
}

pub fn system_locale() -> crate::i18n::Locale {
    match SYSTEM_LOCALE.load(Ordering::Relaxed) {
        1 => return crate::i18n::Locale::ZhCn,
        2 => return crate::i18n::Locale::EnUs,
        _ => {}
    }
    use windows::Win32::System::Registry::{RRF_RT_REG_MULTI_SZ, RRF_RT_REG_SZ};
    let tag = reg_string_tag(
        w!("Control Panel\\Desktop"),
        w!("PreferredUILanguages"),
        RRF_RT_REG_MULTI_SZ,
    )
    .or_else(|| {
        reg_string_tag(
            w!("Control Panel\\International\\UserProfile"),
            w!("Languages"),
            RRF_RT_REG_MULTI_SZ,
        )
    })
    .or_else(|| {
        reg_string_tag(
            w!("Control Panel\\International"),
            w!("LocaleName"),
            RRF_RT_REG_SZ,
        )
    });
    let locale = tag
        .as_deref()
        .map_or(crate::i18n::Locale::EnUs, crate::i18n::parse_locale_tag);
    SYSTEM_LOCALE.store(
        match locale {
            crate::i18n::Locale::ZhCn => 1,
            crate::i18n::Locale::EnUs => 2,
        },
        Ordering::Relaxed,
    );
    locale
}

pub fn geometry(window: NativeWindow) -> Option<(crate::windowing::Rect, crate::windowing::Rect)> {
    geometry_for_dock(window, None)
}

fn monitor_for_rect(rect: crate::windowing::Rect) -> HMONITOR {
    let bounds = RECT {
        left: rect.x,
        top: rect.y,
        right: rect.x.saturating_add(rect.width),
        bottom: rect.y.saturating_add(rect.height),
    };
    unsafe { MonitorFromRect(&bounds, MONITOR_DEFAULTTONEAREST) }
}

pub fn geometry_for_dock(
    window: NativeWindow,
    expanded: Option<crate::windowing::Rect>,
) -> Option<(crate::windowing::Rect, crate::windowing::Rect)> {
    let hwnd = hwnd_from_native(window)?;
    unsafe {
        let mut r = RECT::default();
        GetWindowRect(hwnd, &mut r).ok()?;
        let monitor = expanded.map_or_else(
            || MonitorFromWindow(hwnd, MONITOR_DEFAULTTONEAREST),
            monitor_for_rect,
        );
        let mut info = MONITORINFO {
            cbSize: std::mem::size_of::<MONITORINFO>() as u32,
            ..Default::default()
        };
        if !GetMonitorInfoW(monitor, &mut info).as_bool() {
            return None;
        }
        let cv = |r: RECT| crate::windowing::Rect {
            x: r.left,
            y: r.top,
            width: r.right - r.left,
            height: r.bottom - r.top,
        };
        Some((cv(r), cv(info.rcWork)))
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct MonitorInfo {
    pub work: crate::windowing::Rect,
    pub bounds: crate::windowing::Rect,
    pub os_scale: f32,
    pub name: String,
}

fn monitor_info_from_handle(monitor: HMONITOR) -> Option<MonitorInfo> {
    use windows::Win32::UI::HiDpi::{GetDpiForMonitor, MDT_EFFECTIVE_DPI};
    unsafe {
        let mut info = MONITORINFOEXW::default();
        info.monitorInfo.cbSize = std::mem::size_of::<MONITORINFOEXW>() as u32;
        if !GetMonitorInfoW(monitor, (&raw mut info).cast()).as_bool() {
            return None;
        }
        let mut dpi_x = 0u32;
        let mut dpi_y = 0u32;
        let scale = if GetDpiForMonitor(monitor, MDT_EFFECTIVE_DPI, &mut dpi_x, &mut dpi_y).is_ok()
            && dpi_x > 0
        {
            dpi_x as f32 / 96.0
        } else {
            1.0
        };
        let cv = |r: RECT| crate::windowing::Rect {
            x: r.left,
            y: r.top,
            width: r.right - r.left,
            height: r.bottom - r.top,
        };
        let len = info.szDevice.iter().take_while(|&&c| c != 0).count();
        let name = String::from_utf16_lossy(&info.szDevice[..len]);
        Some(MonitorInfo {
            work: cv(info.monitorInfo.rcWork),
            bounds: cv(info.monitorInfo.rcMonitor),
            os_scale: scale,
            name,
        })
    }
}

pub fn monitor_info_for_rect(rect: crate::windowing::Rect) -> Option<MonitorInfo> {
    monitor_info_from_handle(monitor_for_rect(rect))
}

unsafe extern "system" fn find_monitor_by_name(
    monitor: HMONITOR,
    _: HDC,
    _: *mut RECT,
    data: LPARAM,
) -> windows::core::BOOL {
    let ctx = unsafe { &mut *(data.0 as *mut (&str, Option<MonitorInfo>)) };
    if let Some(info) = monitor_info_from_handle(monitor)
        && info.name == ctx.0
    {
        ctx.1 = Some(info);
        return false.into();
    }
    true.into()
}

pub fn monitor_info_for_name(name: &str) -> Option<MonitorInfo> {
    if name.is_empty() {
        return None;
    }
    let mut ctx: (&str, Option<MonitorInfo>) = (name, None);
    unsafe {
        let _ = EnumDisplayMonitors(
            None,
            None,
            Some(find_monitor_by_name),
            LPARAM((&raw mut ctx) as isize),
        );
    }
    ctx.1
}

pub fn monitor_name(rect: crate::windowing::Rect) -> String {
    monitor_info_for_rect(rect)
        .map(|info| info.name)
        .unwrap_or_default()
}

#[derive(Clone, Debug)]
pub struct RestorePlan {
    pub target_rect: crate::windowing::Rect,
    pub work: crate::windowing::Rect,
    pub monitor_bounds: crate::windowing::Rect,
    pub os_scale: f32,
    pub effective_scale: f32,
    pub min_width: u32,
    pub min_height: u32,
    pub monitor: String,
}

pub fn plan_restore_saved(
    state: &crate::session::WindowState,
    forced_scale: Option<f32>,
) -> Option<RestorePlan> {
    if !state.valid_geometry() {
        return None;
    }
    let MonitorInfo {
        work,
        bounds: monitor_bounds,
        os_scale,
        name: resolved_monitor,
    } = monitor_info_for_name(&state.monitor).or_else(|| {
        let probe = crate::windowing::Rect {
            x: state.x,
            y: state.y,
            width: 1,
            height: 1,
        };
        monitor_info_for_rect(probe)
    })?;
    let target_scale = crate::windowing::effective_scale_factor_for_work(
        os_scale,
        crate::windowing::ui_scale_percent(),
        Some(work),
    );
    let effective_scale = forced_scale.unwrap_or(target_scale);
    let (width_u, height_u) =
        crate::windowing::scaled_physical_size(state.width, state.height, effective_scale, work);
    let (min_width, min_height) =
        crate::windowing::scaled_min_physical_size(320.0, 360.0, effective_scale, Some(work));
    let width = width_u as i32;
    let height = height_u as i32;
    let mut x = state.x.clamp(work.x, work.x + (work.width - width).max(0));
    let mut y = state
        .y
        .clamp(work.y, work.y + (work.height - height).max(0));
    if let Some(edge) = state.edge.and_then(crate::docking::Edge::from_id) {
        let aligned = crate::docking::align_to_edge(
            edge,
            crate::windowing::Rect {
                x,
                y,
                width,
                height,
            },
            work,
        );
        (x, y) = (aligned.x, aligned.y);
    }
    Some(RestorePlan {
        target_rect: crate::windowing::Rect {
            x,
            y,
            width,
            height,
        },
        work,
        monitor_bounds,
        os_scale,
        effective_scale,
        min_width,
        min_height,
        monitor: resolved_monitor,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn system_locale_cache_populates_and_invalidates_cleanly() {
        invalidate_system_locale_cache();
        assert_eq!(SYSTEM_LOCALE.load(Ordering::Relaxed), 0);
        let first = system_locale();
        assert_ne!(SYSTEM_LOCALE.load(Ordering::Relaxed), 0);
        let second = system_locale();
        assert_eq!(first, second);
        invalidate_system_locale_cache();
        assert_eq!(SYSTEM_LOCALE.load(Ordering::Relaxed), 0);
        assert_eq!(system_locale(), first);
    }
}
