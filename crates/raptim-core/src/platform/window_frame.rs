//! Borderless Win32 custom frame subclass (`0xD1A5`), DWM corner/shadow/cloak/dark-mode state
//! deduplication, `WS_EX_TOOLWINDOW` protection, topmost management, work-area region clipping,
//! resize hit-testing, and thresholded launcher dragging.
//!
//! All per-HWND frame bookkeeping lives in a single heap-allocated [`FrameState`] attached via
//! `SetWindowSubclass` `dwRefData` and one `Raptim.FrameState` pointer property, eliminating
//! scattered `GetPropW`/`SetPropW` lookups in hot `WM_MOUSEMOVE` / `WM_NCHITTEST` paths and
//! deterministically freeing all per-window state on `WM_NCDESTROY`.

use super::{
    NativeWindow, geometry, hwnd_from_native, invalidate_monitors,
    monitors::{needs_work_area_clip, system_dark_mode},
};
use windows::{
    Win32::{
        Foundation::{COLORREF, HANDLE, HWND, LPARAM, LRESULT, POINT, RECT, WPARAM},
        Graphics::{
            Dwm::{
                DWMNCRP_DISABLED, DWMNCRP_ENABLED, DWMWA_BORDER_COLOR, DWMWA_CLOAK,
                DWMWA_NCRENDERING_POLICY, DWMWA_TRANSITIONS_FORCEDISABLED,
                DWMWA_USE_IMMERSIVE_DARK_MODE, DWMWA_WINDOW_CORNER_PREFERENCE, DWMWCP_DONOTROUND,
                DWMWCP_ROUND, DwmExtendFrameIntoClientArea, DwmSetWindowAttribute,
            },
            Gdi::{
                CombineRgn, CreateRectRgn, CreateRoundRectRgn, DeleteObject, GetMonitorInfoW,
                MONITOR_DEFAULTTONEAREST, MONITORINFO, MonitorFromWindow, RDW_ALLCHILDREN,
                RDW_INVALIDATE, RGN_AND, RedrawWindow, SetWindowRgn,
            },
        },
        UI::{
            Controls::MARGINS,
            Input::KeyboardAndMouse::{GetCapture, ReleaseCapture, SetCapture},
            Shell::{DefSubclassProc, RemoveWindowSubclass, SetWindowSubclass},
            WindowsAndMessaging::{
                GWL_EXSTYLE, GWL_STYLE, GWLP_HWNDPARENT, GetCursorPos, GetForegroundWindow,
                GetPropW, GetWindowLongPtrW, GetWindowRect, HTBOTTOM, HTBOTTOMLEFT, HTBOTTOMRIGHT,
                HTCAPTION, HTCLIENT, HTLEFT, HTRIGHT, HTTOP, HTTOPLEFT, HTTOPRIGHT, HWND_NOTOPMOST,
                HWND_TOP, HWND_TOPMOST, IsIconic, IsWindow, IsWindowVisible, LWA_ALPHA,
                RemovePropW, SC_MAXIMIZE, SC_MOVE, SET_WINDOW_POS_FLAGS, STYLESTRUCT, SW_RESTORE,
                SW_SHOWNA, SWP_FRAMECHANGED, SWP_NOACTIVATE, SWP_NOMOVE, SWP_NOREDRAW, SWP_NOSIZE,
                SWP_NOZORDER, SetForegroundWindow, SetLayeredWindowAttributes, SetPropW,
                SetWindowLongPtrW, SetWindowPos, ShowWindow, WM_CANCELMODE, WM_CAPTURECHANGED,
                WM_DISPLAYCHANGE, WM_ENTERSIZEMOVE, WM_ERASEBKGND, WM_EXITSIZEMOVE, WM_LBUTTONUP,
                WM_MOUSEMOVE, WM_NCACTIVATE, WM_NCCALCSIZE, WM_NCDESTROY, WM_NCHITTEST,
                WM_NCLBUTTONDBLCLK, WM_NCPAINT, WM_SHOWWINDOW, WM_SIZE, WM_STYLECHANGING,
                WM_SYSCOMMAND, WS_CAPTION, WS_EX_APPWINDOW, WS_EX_LAYERED, WS_EX_NOACTIVATE,
                WS_EX_TOOLWINDOW, WS_EX_TOPMOST, WS_MAXIMIZEBOX, WS_THICKFRAME,
            },
        },
    },
    core::{PCWSTR, w},
};

pub(super) const FRAME_SUBCLASS_ID: usize = 0xD1A5;
const FRAME_STATE_PROP: PCWSTR = w!("Raptim.FrameState");

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum FrameRounding {
    Unset,
    DwmRound,
    RegionFallback,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum EdgeClipState {
    None,
    OffDesktopSlide,
    WorkAreaRegion,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum SizeRegionAction {
    None,
    WorkAreaClip,
    RoundRectFallback,
}

fn size_region_action(
    wparam: usize,
    edge_clip: EdgeClipState,
    rounding: FrameRounding,
) -> SizeRegionAction {
    const SIZE_MINIMIZED: usize = 1;
    if wparam == SIZE_MINIMIZED {
        return SizeRegionAction::None;
    }
    if edge_clip == EdgeClipState::WorkAreaRegion {
        SizeRegionAction::WorkAreaClip
    } else if rounding == FrameRounding::RegionFallback {
        SizeRegionAction::RoundRectFallback
    } else {
        SizeRegionAction::None
    }
}

fn round_rect_diameter_px(scale: f32) -> i32 {
    (16.0 * scale).round().max(1.0) as i32
}

struct LauncherDrag {
    cursor: POINT,
    origin: POINT,
    threshold: i32,
    active: bool,
}

pub(super) struct FrameState {
    custom_frame: bool,
    launcher: bool,
    dark_mode: Option<bool>,
    frame_rounding: FrameRounding,
    has_region: bool,
    region_rect: Option<(u32, u32, i32)>,
    edge_clip: EdgeClipState,
    clip_work: Option<crate::windowing::Rect>,
    shadow_muted: bool,
    cloaked: bool,
    layered_alpha: Option<u8>,
    sizing: bool,
    pub(super) sized: bool,
    resize_mask: u8,
    drag: Option<LauncherDrag>,
    pub(super) drag_moved: bool,
}

impl FrameState {
    const fn new() -> Self {
        Self {
            custom_frame: false,
            launcher: false,
            dark_mode: None,
            frame_rounding: FrameRounding::Unset,
            has_region: false,
            region_rect: None,
            edge_clip: EdgeClipState::None,
            clip_work: None,
            shadow_muted: false,
            cloaked: false,
            layered_alpha: None,
            sizing: false,
            sized: false,
            resize_mask: crate::docking::RESIZE_ALL,
            drag: None,
            drag_moved: false,
        }
    }
}

#[inline]
unsafe fn frame_state_ptr(hwnd: HWND) -> *mut FrameState {
    let handle = unsafe { GetPropW(hwnd, FRAME_STATE_PROP) };
    if handle.is_invalid() {
        std::ptr::null_mut()
    } else {
        handle.0 as *mut FrameState
    }
}

#[inline]
pub(super) unsafe fn frame_state_ref(hwnd: HWND) -> Option<&'static FrameState> {
    let ptr = unsafe { frame_state_ptr(hwnd) };
    (!ptr.is_null()).then(|| unsafe { &*ptr })
}

#[inline]
unsafe fn frame_state_mut_existing(hwnd: HWND) -> Option<&'static mut FrameState> {
    let ptr = unsafe { frame_state_ptr(hwnd) };
    (!ptr.is_null()).then(|| unsafe { &mut *ptr })
}

/// Returns the mutable [`FrameState`] for `hwnd`, lazily allocating it and attaching the
/// `0xD1A5` `WM_NCDESTROY`-aware subclass on first touch so cleanup is guaranteed on window teardown.
pub(super) unsafe fn ensure_frame_state(hwnd: HWND) -> Option<&'static mut FrameState> {
    unsafe {
        let existing = frame_state_ptr(hwnd);
        if !existing.is_null() {
            return Some(&mut *existing);
        }
        let raw = Box::into_raw(Box::new(FrameState::new()));
        if SetPropW(hwnd, FRAME_STATE_PROP, Some(HANDLE(raw as _))).is_err() {
            drop(Box::from_raw(raw));
            return None;
        }
        if !SetWindowSubclass(hwnd, Some(frame_proc), FRAME_SUBCLASS_ID, raw as usize).as_bool() {
            let _ = RemovePropW(hwnd, FRAME_STATE_PROP);
            drop(Box::from_raw(raw));
            return None;
        }
        Some(&mut *raw)
    }
}

pub(super) fn child_insert_after(parent_topmost: bool, child_topmost: bool) -> HWND {
    match (parent_topmost, child_topmost) {
        (true, _) => HWND_TOPMOST,
        (false, true) => HWND_NOTOPMOST,
        // `HWND_NOTOPMOST` is a no-op when the child is already non-topmost, so
        // `HWND_TOP` is required to raise it above its non-topmost owner.
        (false, false) => HWND_TOP,
    }
}

pub fn set_owner(child: NativeWindow, parent: NativeWindow) {
    let (Some(owner), Some(child_hwnd)) = (hwnd_from_native(parent), hwnd_from_native(child))
    else {
        return;
    };
    unsafe {
        SetWindowLongPtrW(child_hwnd, GWLP_HWNDPARENT, owner.0 as isize);
        let pinned = GetWindowLongPtrW(owner, GWL_EXSTYLE) & WS_EX_TOPMOST.0 as isize != 0;
        let child_pinned =
            GetWindowLongPtrW(child_hwnd, GWL_EXSTYLE) & WS_EX_TOPMOST.0 as isize != 0;
        let _ = SetWindowPos(
            child_hwnd,
            Some(child_insert_after(pinned, child_pinned)),
            0,
            0,
            0,
            0,
            SWP_NOMOVE | SWP_NOSIZE | SWP_NOACTIVATE,
        );
    }
}

/// Attempts direct Win32 foreground activation; returns `false` when the caller should fall
/// back to a toolkit-specific focus path.
pub fn focus(window: NativeWindow) -> bool {
    let Some(hwnd) = hwnd_from_native(window) else {
        return false;
    };
    unsafe {
        if IsIconic(hwnd).as_bool() {
            let _ = ShowWindow(hwnd, SW_RESTORE);
        }
        GetForegroundWindow() == hwnd || SetForegroundWindow(hwnd).as_bool()
    }
}

pub fn is_native_visible(window: NativeWindow) -> bool {
    hwnd_from_native(window).is_some_and(|hwnd| unsafe { IsWindowVisible(hwnd).as_bool() })
}

pub fn ensure_shown_no_activate(window: NativeWindow) {
    if let Some(hwnd) = hwnd_from_native(window) {
        unsafe {
            if !IsWindowVisible(hwnd).as_bool() {
                let _ = ShowWindow(hwnd, SW_SHOWNA);
            }
        }
    }
}

pub fn set_bounds(window: NativeWindow, rect: crate::windowing::Rect) -> bool {
    let Some(hwnd) = hwnd_from_native(window) else {
        return false;
    };
    let width = rect.width.max(1);
    let height = rect.height.max(1);
    unsafe {
        let _ = SetWindowPos(
            hwnd,
            None,
            rect.x,
            rect.y,
            width,
            height,
            SWP_NOZORDER | SWP_NOACTIVATE,
        );
    }
    true
}

pub fn set_size_no_activate(window: NativeWindow, width: i32, height: i32) -> bool {
    let Some(hwnd) = hwnd_from_native(window) else {
        return false;
    };
    let width = width.max(1);
    let height = height.max(1);
    unsafe {
        let _ = SetWindowPos(
            hwnd,
            None,
            0,
            0,
            width,
            height,
            SWP_NOMOVE | SWP_NOZORDER | SWP_NOACTIVATE,
        );
    }
    true
}

pub fn restore_position(window: NativeWindow) {
    let Some(hwnd) = hwnd_from_native(window) else {
        return;
    };
    let Some((width, height)) = rect_size(hwnd) else {
        return;
    };
    unsafe {
        let mut info = MONITORINFO {
            cbSize: std::mem::size_of::<MONITORINFO>() as u32,
            ..Default::default()
        };
        if !GetMonitorInfoW(MonitorFromWindow(hwnd, MONITOR_DEFAULTTONEAREST), &mut info).as_bool()
        {
            return;
        }
        let rect = info.rcWork;
        let x = rect.left + ((rect.right - rect.left - width as i32) / 2).max(0);
        let y = rect.top + ((rect.bottom - rect.top - height as i32) / 2).max(0);
        let _ = SetWindowPos(
            hwnd,
            None,
            x,
            y,
            0,
            0,
            SWP_NOSIZE | SWP_NOZORDER | SWP_NOACTIVATE,
        );
    }
}

pub fn native_ready(window: NativeWindow) -> bool {
    hwnd_from_native(window).is_some_and(|hwnd| unsafe { IsWindow(Some(hwnd)).as_bool() })
}

/// Take the window shape back from our own region and hand it to the compositor. Only ever
/// touches a window we actually gave a region to: `SetWindowRgn` rebuilds the frame, so calling it
/// on a window that already has none is what makes corners and shadows jump.
unsafe fn clear_region(hwnd: HWND, state: &mut FrameState) {
    state.region_rect = None;
    state.clip_work = None;
    if state.has_region {
        state.has_region = false;
        unsafe {
            let _ = SetWindowRgn(hwnd, None, true);
        }
    }
}

unsafe fn apply_round_rect_region(
    hwnd: HWND,
    state: &mut FrameState,
    width: u32,
    height: u32,
    os_scale: f32,
    redraw: bool,
) {
    if width == 0 || height == 0 {
        return;
    }
    let diameter = round_rect_diameter_px(effective_hwnd_scale(hwnd, os_scale));
    if state.has_region && state.region_rect == Some((width, height, diameter)) {
        return;
    }
    unsafe {
        let region = CreateRoundRectRgn(
            0,
            0,
            width as i32 + 1,
            height as i32 + 1,
            diameter,
            diameter,
        );
        if SetWindowRgn(hwnd, Some(region), redraw) == 0 {
            state.has_region = false;
            state.region_rect = None;
            let _ = DeleteObject(region.into());
        } else {
            state.has_region = true;
            state.region_rect = Some((width, height, diameter));
        }
    }
}

unsafe fn refresh_frame_region_state(
    hwnd: HWND,
    state: &mut FrameState,
    wparam: usize,
    os_scale: f32,
) {
    match size_region_action(wparam, state.edge_clip, state.frame_rounding) {
        SizeRegionAction::WorkAreaClip => {
            if let Some(work) = state
                .clip_work
                .or_else(|| geometry(hwnd.0 as NativeWindow).map(|(_, w)| w))
            {
                clip_to_work_area(hwnd, state, work, os_scale);
            }
        }
        SizeRegionAction::RoundRectFallback => {
            if let Some((w, h)) = rect_size(hwnd) {
                unsafe { apply_round_rect_region(hwnd, state, w, h, os_scale, true) };
            }
        }
        SizeRegionAction::None => {}
    }
}

/// Refreshes the native window `HRGN` after a DPI or programmatic resize when the window relies
/// on a `WorkAreaRegion` clip or the Win10 `RegionFallback` rounded-rectangle region.
/// No-op for minimized windows and Win11 `DwmRound` non-`WorkAreaRegion` windows.
pub fn refresh_frame_region(window: NativeWindow, os_scale: f32) {
    let Some(hwnd) = hwnd_from_native(window) else {
        return;
    };
    unsafe {
        if IsIconic(hwnd).as_bool() {
            return;
        }
        let Some(state) = frame_state_mut_existing(hwnd) else {
            return;
        };
        refresh_frame_region_state(hwnd, state, 0, os_scale);
    }
}

/// Outer size in physical pixels, or `None` once the native handle is gone.
pub(super) fn rect_size(hwnd: HWND) -> Option<(u32, u32)> {
    unsafe {
        let mut rect = RECT::default();
        GetWindowRect(hwnd, &mut rect).ok().map(|_| {
            (
                (rect.right - rect.left) as u32,
                (rect.bottom - rect.top) as u32,
            )
        })
    }
}

pub fn outer_size_of(window: NativeWindow) -> Option<(u32, u32)> {
    hwnd_from_native(window).and_then(rect_size)
}

/// Runs `show` while `WS_EX_NOACTIVATE` is temporarily applied to `window`, then restores
/// the original extended style.
pub fn with_no_activate<T>(window: NativeWindow, show: impl FnOnce() -> T) -> Option<T> {
    let hwnd = hwnd_from_native(window)?;
    unsafe {
        let ex = GetWindowLongPtrW(hwnd, GWL_EXSTYLE);
        SetWindowLongPtrW(hwnd, GWL_EXSTYLE, ex | WS_EX_NOACTIVATE.0 as isize);
        let result = show();
        SetWindowLongPtrW(hwnd, GWL_EXSTYLE, ex);
        Some(result)
    }
}

/// Restore an existing hidden edge window without activating it or revealing
/// its expanded rectangle. Geometry and clipping must be prepared beforehand.
pub fn show_without_activation(window: NativeWindow) {
    let _ = with_no_activate(window, || ensure_shown_no_activate(window));
}

/// Capture pointer movement without entering Windows' `SC_MOVE` / Aero Snap loop.
/// Waits until movement exceeds `threshold_px` before moving the HWND so clicking the
/// title bar never detaches or nudges a docked window.
pub fn begin_launcher_drag(window: NativeWindow, threshold_px: i32) {
    ensure_launcher(window);
    let Some(hwnd) = hwnd_from_native(window) else {
        return;
    };
    unsafe {
        let Some(state) = ensure_frame_state(hwnd) else {
            return;
        };
        state.drag = None;
        state.drag_moved = false;
        let mut cursor = POINT::default();
        let mut rect = RECT::default();
        if GetCursorPos(&mut cursor).is_err() || GetWindowRect(hwnd, &mut rect).is_err() {
            return;
        }
        state.drag = Some(LauncherDrag {
            cursor,
            origin: POINT {
                x: rect.left,
                y: rect.top,
            },
            threshold: threshold_px.max(1),
            active: false,
        });
        if GetCapture() != hwnd {
            SetCapture(hwnd);
        }
    }
}

pub fn is_launcher_drag_active(window: NativeWindow) -> bool {
    hwnd_from_native(window).is_some_and(|hwnd| unsafe {
        frame_state_ref(hwnd)
            .and_then(|s| s.drag.as_ref())
            .is_some_and(|d| d.active)
    })
}

/// Returns `true` (and resets the flag) if `frame_proc` moved the HWND during the current
/// or just-finished launcher drag, allowing the UI loop to run the active-drag release path
/// even when LMB was released before `DragState::Pending -> Active` ticked.
pub fn take_drag_moved(window: NativeWindow) -> bool {
    let Some(hwnd) = hwnd_from_native(window) else {
        return false;
    };
    unsafe {
        frame_state_mut_existing(hwnd)
            .map(|s| std::mem::replace(&mut s.drag_moved, false))
            .unwrap_or(false)
    }
}

pub fn reanchor_launcher_drag(window: NativeWindow) {
    let Some(hwnd) = hwnd_from_native(window) else {
        return;
    };
    unsafe {
        if let Some(drag) = frame_state_mut_existing(hwnd).and_then(|s| s.drag.as_mut()) {
            let mut cursor = POINT::default();
            let mut rect = RECT::default();
            if GetCursorPos(&mut cursor).is_ok() && GetWindowRect(hwnd, &mut rect).is_ok() {
                drag.cursor = cursor;
                drag.origin = POINT {
                    x: rect.left,
                    y: rect.top,
                };
                drag.active = true;
            }
        }
    }
}

pub fn cancel_launcher_drag(window: NativeWindow) {
    let Some(hwnd) = hwnd_from_native(window) else {
        return;
    };
    unsafe {
        let had_drag = frame_state_mut_existing(hwnd)
            .and_then(|s| s.drag.take())
            .is_some();
        if had_drag && GetCapture() == hwnd {
            let _ = ReleaseCapture();
        }
    }
}

fn hwnd_os_scale(hwnd: HWND) -> f32 {
    unsafe {
        let dpi = windows::Win32::UI::HiDpi::GetDpiForWindow(hwnd);
        if dpi > 0 { dpi as f32 / 96.0 } else { 1.0 }
    }
}

fn resize_hit_for_hwnd(
    hwnd: HWND,
    point: (i32, i32),
    allowed_mask: u8,
) -> Option<crate::docking::ResizeHit> {
    let mut r = RECT::default();
    if unsafe { GetWindowRect(hwnd, &mut r) }.is_err() {
        return None;
    }
    let rect = crate::windowing::Rect {
        x: r.left,
        y: r.top,
        width: r.right - r.left,
        height: r.bottom - r.top,
    };
    if !crate::docking::contains(rect, point) {
        return None;
    }
    if allowed_mask == 0 {
        return Some(crate::docking::ResizeHit::Client);
    }
    let os_scale = hwnd_os_scale(hwnd);
    Some(crate::docking::resize_hit_test(
        rect,
        point,
        crate::docking::resize_border_px(os_scale),
        crate::docking::resize_top_border_px(os_scale),
        crate::docking::resize_corner_px(os_scale),
        allowed_mask,
    ))
}

pub fn set_resize_edges(window: NativeWindow, allowed_mask: u8) {
    if let Some(hwnd) = hwnd_from_native(window) {
        unsafe {
            if let Some(state) = ensure_frame_state(hwnd) {
                state.resize_mask = allowed_mask;
            }
        }
    }
}

pub fn is_sizing(window: NativeWindow) -> bool {
    hwnd_from_native(window)
        .is_some_and(|hwnd| unsafe { frame_state_ref(hwnd).is_some_and(|s| s.sizing) })
}

pub fn take_sized(window: NativeWindow) -> bool {
    let Some(hwnd) = hwnd_from_native(window) else {
        return false;
    };
    unsafe {
        frame_state_mut_existing(hwnd)
            .map(|s| std::mem::replace(&mut s.sized, false))
            .unwrap_or(false)
    }
}

pub fn cursor_on_resize_border(window: NativeWindow, cursor: (i32, i32), allowed_mask: u8) -> bool {
    hwnd_from_native(window).is_some_and(|hwnd| {
        matches!(
            resize_hit_for_hwnd(hwnd, cursor, allowed_mask),
            Some(hit) if hit != crate::docking::ResizeHit::Client
        )
    })
}

pub(super) unsafe extern "system" fn frame_proc(
    hwnd: HWND,
    message: u32,
    wparam: WPARAM,
    lparam: LPARAM,
    id: usize,
    ref_data: usize,
) -> LRESULT {
    unsafe {
        if message == WM_NCDESTROY {
            let ptr = if ref_data != 0 {
                let _ = RemovePropW(hwnd, FRAME_STATE_PROP);
                ref_data as *mut FrameState
            } else {
                RemovePropW(hwnd, FRAME_STATE_PROP).unwrap_or_default().0 as *mut FrameState
            };
            let _ = RemoveWindowSubclass(hwnd, Some(frame_proc), id);
            if !ptr.is_null() {
                drop(Box::from_raw(ptr));
            }
            return DefSubclassProc(hwnd, message, wparam, lparam);
        }

        let state_ptr = if ref_data != 0 {
            ref_data as *mut FrameState
        } else {
            frame_state_ptr(hwnd)
        };
        // If `frame_proc` was installed directly in a test (`ref_data == 0` without `FrameState`),
        // treat custom-frame filtering as active; otherwise honor `state.custom_frame`.
        let custom_frame = state_ptr.is_null() || (*state_ptr).custom_frame;
        if !custom_frame {
            return DefSubclassProc(hwnd, message, wparam, lparam);
        }

        let launcher = !state_ptr.is_null() && (*state_ptr).launcher;
        if launcher {
            let state = &mut *state_ptr;
            match message {
                WM_SYSCOMMAND if matches!(wparam.0 as u32 & 0xfff0, SC_MAXIMIZE | SC_MOVE) => {
                    return LRESULT(0);
                }
                WM_NCLBUTTONDBLCLK if matches!(wparam.0 as u32, HTCAPTION | HTTOP | HTBOTTOM) => {
                    return LRESULT(0);
                }
                WM_MOUSEMOVE => {
                    if let Some(drag) = state.drag.as_mut() {
                        let mut cursor = POINT::default();
                        if GetCursorPos(&mut cursor).is_ok() {
                            if !drag.active
                                && crate::docking::exceeded_drag_threshold(
                                    (drag.cursor.x, drag.cursor.y),
                                    (cursor.x, cursor.y),
                                    drag.threshold,
                                )
                            {
                                drag.active = true;
                            }
                            if drag.active {
                                let _ = SetWindowPos(
                                    hwnd,
                                    None,
                                    drag.origin.x + cursor.x - drag.cursor.x,
                                    drag.origin.y + cursor.y - drag.cursor.y,
                                    0,
                                    0,
                                    SWP_NOSIZE | SWP_NOZORDER | SWP_NOACTIVATE,
                                );
                                state.drag_moved = true;
                            }
                        }
                        return LRESULT(0);
                    }
                }
                WM_LBUTTONUP | WM_CANCELMODE => {
                    if state.drag.take().is_some() {
                        let _ = ReleaseCapture();
                    }
                }
                WM_CAPTURECHANGED if lparam.0 != hwnd.0 as isize => {
                    state.drag = None;
                }
                _ => {}
            }
        }

        match message {
            WM_NCCALCSIZE | WM_NCPAINT => LRESULT(0),
            // Forward WM_NCACTIVATE to winit so WindowState::is_active updates (needed for
            // WindowEvent::Focused, Window::has_focus(), and blinking text carets), while
            // passing LPARAM(-1) so DefWindowProcW skips non-client frame repainting.
            WM_NCACTIVATE => DefSubclassProc(hwnd, message, wparam, LPARAM(-1)),
            WM_ERASEBKGND => LRESULT(1),
            WM_ENTERSIZEMOVE => {
                if !state_ptr.is_null() {
                    (*state_ptr).sizing = true;
                }
                DefSubclassProc(hwnd, message, wparam, lparam)
            }
            WM_EXITSIZEMOVE => {
                if !state_ptr.is_null() {
                    (*state_ptr).sizing = false;
                    (*state_ptr).sized = true;
                }
                DefSubclassProc(hwnd, message, wparam, lparam)
            }
            WM_CANCELMODE => {
                // Ensure an aborted modal move/size loop can never leave `sizing` stuck true.
                if !state_ptr.is_null() {
                    (*state_ptr).sizing = false;
                }
                DefSubclassProc(hwnd, message, wparam, lparam)
            }
            WM_SHOWWINDOW if wparam.0 == 0 => {
                if !state_ptr.is_null() {
                    (*state_ptr).sizing = false;
                }
                DefSubclassProc(hwnd, message, wparam, lparam)
            }
            WM_SIZE if !state_ptr.is_null() => {
                let action = size_region_action(
                    wparam.0,
                    (*state_ptr).edge_clip,
                    (*state_ptr).frame_rounding,
                );
                let res = DefSubclassProc(hwnd, message, wparam, lparam);
                if action != SizeRegionAction::None
                    && let Some(state) = frame_state_mut_existing(hwnd)
                {
                    refresh_frame_region_state(hwnd, state, wparam.0, 0.0);
                }
                res
            }
            WM_NCHITTEST => {
                if launcher && (*state_ptr).drag.is_some() {
                    return LRESULT(HTCLIENT as isize);
                }
                let mask = if state_ptr.is_null() {
                    crate::docking::RESIZE_ALL
                } else {
                    (*state_ptr).resize_mask
                };
                let x = (lparam.0 & 0xffff) as i16 as i32;
                let y = ((lparam.0 >> 16) & 0xffff) as i16 as i32;
                match resize_hit_for_hwnd(hwnd, (x, y), mask) {
                    Some(crate::docking::ResizeHit::Client) => LRESULT(HTCLIENT as isize),
                    Some(crate::docking::ResizeHit::Left) => LRESULT(HTLEFT as isize),
                    Some(crate::docking::ResizeHit::Right) => LRESULT(HTRIGHT as isize),
                    Some(crate::docking::ResizeHit::Top) => LRESULT(HTTOP as isize),
                    Some(crate::docking::ResizeHit::Bottom) => LRESULT(HTBOTTOM as isize),
                    Some(crate::docking::ResizeHit::TopLeft) => LRESULT(HTTOPLEFT as isize),
                    Some(crate::docking::ResizeHit::TopRight) => LRESULT(HTTOPRIGHT as isize),
                    Some(crate::docking::ResizeHit::BottomLeft) => LRESULT(HTBOTTOMLEFT as isize),
                    Some(crate::docking::ResizeHit::BottomRight) => LRESULT(HTBOTTOMRIGHT as isize),
                    None => DefSubclassProc(hwnd, message, wparam, lparam),
                }
            }
            WM_DISPLAYCHANGE => {
                invalidate_monitors();
                DefSubclassProc(hwnd, message, wparam, lparam)
            }
            WM_STYLECHANGING if lparam.0 != 0 => {
                // winit's set_visible / WindowFlags::apply_diff rewrites GWL_STYLE and
                // GWL_EXSTYLE from its own flag cache (restoring WS_CAPTION and dropping
                // WS_EX_TOOLWINDOW). Filter those writes before Windows applies them so
                // showing or hiding a window never triggers a non-client frame/corner pop.
                let styles = &mut *(lparam.0 as *mut STYLESTRUCT);
                if wparam.0 as i32 == GWL_STYLE.0 {
                    let mut style = (styles.styleNew & !WS_CAPTION.0) | WS_THICKFRAME.0;
                    if launcher {
                        style &= !WS_MAXIMIZEBOX.0;
                    }
                    styles.styleNew = style;
                } else if wparam.0 as i32 == GWL_EXSTYLE.0 {
                    let mut ex = (styles.styleNew & !WS_EX_APPWINDOW.0) | WS_EX_TOOLWINDOW.0;
                    if !state_ptr.is_null()
                        && (*state_ptr).layered_alpha.is_some_and(|alpha| alpha < 255)
                    {
                        ex |= WS_EX_LAYERED.0;
                    }
                    styles.styleNew = ex;
                }
                LRESULT(0)
            }
            _ => DefSubclassProc(hwnd, message, wparam, lparam),
        }
    }
}

/// Frame decoration. Called from every show, reveal, un-dock and resize path, so nothing here may
/// assume it is the first call: each write below rebuilds DWM's frame, and every one of them is
/// guarded by the state already applied to this HWND.
pub fn decorate(window: NativeWindow, fallback_size: (u32, u32), os_scale: f32) {
    decorate_inner(window, fallback_size, os_scale, false);
}

fn effective_hwnd_scale(hwnd: HWND, hint: f32) -> f32 {
    if hint.is_finite() && hint > 0.0 {
        hint
    } else {
        hwnd_os_scale(hwnd)
    }
}

fn decorate_inner(
    window: NativeWindow,
    fallback_size: (u32, u32),
    os_scale: f32,
    preserve_edge_clip: bool,
) {
    let Some(hwnd) = hwnd_from_native(window) else {
        return;
    };
    unsafe {
        let Some(state) = ensure_frame_state(hwnd) else {
            return;
        };
        let edge_clip = state.edge_clip;
        let keep_edge_clip = preserve_edge_clip && edge_clip != EdgeClipState::None;
        let preserve_work_clip = preserve_edge_clip && edge_clip == EdgeClipState::WorkAreaRegion;
        let undoing_clip = !keep_edge_clip && edge_clip == EdgeClipState::WorkAreaRegion;
        if !keep_edge_clip && edge_clip != EdgeClipState::None {
            state.edge_clip = EdgeClipState::None;
            state.clip_work = None;
        }
        enable_custom_frame_with(hwnd, state);
        let ex = GetWindowLongPtrW(hwnd, GWL_EXSTYLE);
        let tool = (ex & !(WS_EX_APPWINDOW.0 as isize)) | WS_EX_TOOLWINDOW.0 as isize;
        if ex != tool {
            SetWindowLongPtrW(hwnd, GWL_EXSTYLE, tool);
        }
        // Only seed dark_mode on first decoration so explicit Light/Dark overrides via
        // `apply_native_dark_mode` are never reverted.
        if state.dark_mode.is_none() {
            let dark = system_dark_mode();
            state.dark_mode = Some(dark);
            let immersive = windows::core::BOOL::from(dark);
            let _ = DwmSetWindowAttribute(
                hwnd,
                DWMWA_USE_IMMERSIVE_DARK_MODE,
                &immersive as *const _ as _,
                4,
            );
        }
        if !preserve_work_clip
            && (state.frame_rounding == FrameRounding::Unset
                || undoing_clip
                || state.frame_rounding == FrameRounding::RegionFallback)
        {
            let corner = DWMWCP_ROUND;
            let rounded = DwmSetWindowAttribute(
                hwnd,
                DWMWA_WINDOW_CORNER_PREFERENCE,
                &corner as *const _ as _,
                4,
            )
            .is_ok();
            let policy = DWMNCRP_ENABLED;
            let _ =
                DwmSetWindowAttribute(hwnd, DWMWA_NCRENDERING_POLICY, &policy as *const _ as _, 4);
            state.shadow_muted = false;
            // Disable DWM's show/hide zoom transition so re-summoning maps immediately
            // with DWMWCP_ROUND intact instead of animating a square snapshot.
            let no_transitions = windows::core::BOOL::from(true);
            let _ = DwmSetWindowAttribute(
                hwnd,
                DWMWA_TRANSITIONS_FORCEDISABLED,
                &no_transitions as *const _ as _,
                4,
            );
            let _ = DwmExtendFrameIntoClientArea(hwnd, &MARGINS::default());
            refresh_border(hwnd);
            if rounded {
                clear_region(hwnd, state);
                state.frame_rounding = FrameRounding::DwmRound;
            } else {
                let (width, height) = rect_size(hwnd).unwrap_or(fallback_size);
                apply_round_rect_region(hwnd, state, width, height, os_scale, true);
                state.frame_rounding = FrameRounding::RegionFallback;
            }
        }
    }
}

pub fn skip_taskbar(window: NativeWindow) {
    let Some(hwnd) = hwnd_from_native(window) else {
        return;
    };
    unsafe {
        let ex = GetWindowLongPtrW(hwnd, GWL_EXSTYLE);
        let tool = (ex & !(WS_EX_APPWINDOW.0 as isize)) | WS_EX_TOOLWINDOW.0 as isize;
        if ex != tool {
            SetWindowLongPtrW(hwnd, GWL_EXSTYLE, tool);
        }
    }
}

pub fn ensure_custom_frame(window: NativeWindow) {
    if let Some(hwnd) = hwnd_from_native(window) {
        unsafe {
            if let Some(state) = ensure_frame_state(hwnd) {
                enable_custom_frame_with(hwnd, state);
            }
        }
    }
}

unsafe fn enable_custom_frame_with(hwnd: HWND, state: &mut FrameState) {
    state.custom_frame = true;
    unsafe {
        let old = GetWindowLongPtrW(hwnd, GWL_STYLE);
        let mut style = (old & !(WS_CAPTION.0 as isize)) | WS_THICKFRAME.0 as isize;
        if state.launcher {
            style &= !(WS_MAXIMIZEBOX.0 as isize);
        }
        if old != style {
            SetWindowLongPtrW(hwnd, GWL_STYLE, style);
            let _ = SetWindowPos(
                hwnd,
                None,
                0,
                0,
                0,
                0,
                SWP_NOMOVE | SWP_NOSIZE | SWP_NOZORDER | SWP_NOACTIVATE | SWP_FRAMECHANGED,
            );
        }
    }
}

fn refresh_border(hwnd: HWND) {
    unsafe {
        // DWMWA_COLOR_NONE: no accent tint or active/inactive color changes.
        let color = COLORREF(0xfffffffe);
        let _ = DwmSetWindowAttribute(hwnd, DWMWA_BORDER_COLOR, &color as *const _ as _, 4);
    }
}

pub fn move_clipped(
    window: NativeWindow,
    position: (i32, i32),
    work: crate::windowing::Rect,
    fallback_size: (u32, u32),
    os_scale: f32,
) {
    let Some(hwnd) = hwnd_from_native(window) else {
        return;
    };
    unsafe {
        let Some(state) = ensure_frame_state(hwnd) else {
            return;
        };
        let (width, height) = rect_size(hwnd).unwrap_or(fallback_size);
        let destination = crate::windowing::Rect {
            x: position.0,
            y: position.1,
            width: width as i32,
            height: height as i32,
        };
        // Once a docked slide needs a work-area region, keep that same outline when
        // fully expanded. Swapping an aliased region for DWM on the last frame makes
        // corners and shadows pop. Undocking explicitly calls decorate().
        let retained_clip = state.edge_clip == EdgeClipState::WorkAreaRegion;
        let clip = retained_clip || needs_work_area_clip(destination, work);
        let mut old = RECT::default();
        let moved = GetWindowRect(hwnd, &mut old).is_err() || (old.left, old.top) != position;
        if !clip && state.edge_clip != EdgeClipState::OffDesktopSlide {
            state.edge_clip = EdgeClipState::OffDesktopSlide;
        }
        if moved {
            let _ = SetWindowPos(
                hwnd,
                None,
                position.0,
                position.1,
                0,
                0,
                SWP_NOSIZE
                    | SWP_NOZORDER
                    | SWP_NOACTIVATE
                    | if clip {
                        SWP_NOREDRAW
                    } else {
                        SET_WINDOW_POS_FLAGS(0)
                    },
            );
        }
        if clip {
            clip_to_work_area(hwnd, state, work, os_scale);
        }
    }
}

/// Complete a docked slide without rebuilding its frame/corners on the last tick.
pub fn finish_edge_motion(window: NativeWindow) {
    if let Some(hwnd) = hwnd_from_native(window) {
        unsafe {
            if let Some(state) = frame_state_mut_existing(hwnd)
                && state.edge_clip == EdgeClipState::OffDesktopSlide
            {
                state.edge_clip = EdgeClipState::None;
            }
        }
    }
}

/// Suppresses DWM shadows at rest on a collapsed docked window (either cloaking a
/// 0-pixel hide or disabling NC rendering when only a thin strip remains visible).
/// Returns `true` when the window was uncloaked and the caller should trigger a full redraw.
pub fn set_collapsed_appearance(
    window: NativeWindow,
    appearance: crate::docking::CollapsedAppearance,
) -> bool {
    use crate::docking::CollapsedAppearance;
    let Some(hwnd) = hwnd_from_native(window) else {
        return false;
    };
    unsafe {
        let Some(state) = ensure_frame_state(hwnd) else {
            return false;
        };
        let want_cloaked = appearance == CollapsedAppearance::Cloaked;
        let mut want_muted = appearance == CollapsedAppearance::StripOnly;
        if want_cloaked && !state.cloaked {
            let cloak = windows::core::BOOL::from(true);
            if DwmSetWindowAttribute(hwnd, DWMWA_CLOAK, &cloak as *const _ as _, 4).is_ok() {
                state.cloaked = true;
            } else {
                want_muted = true;
            }
        }

        let edge_clipped = state.edge_clip == EdgeClipState::WorkAreaRegion;
        let region_fallback = state.frame_rounding == FrameRounding::RegionFallback;
        if want_muted && !state.shadow_muted {
            if !edge_clipped {
                let corner = DWMWCP_DONOTROUND;
                let _ = DwmSetWindowAttribute(
                    hwnd,
                    DWMWA_WINDOW_CORNER_PREFERENCE,
                    &corner as *const _ as _,
                    4,
                );
                let policy = DWMNCRP_DISABLED;
                let _ = DwmSetWindowAttribute(
                    hwnd,
                    DWMWA_NCRENDERING_POLICY,
                    &policy as *const _ as _,
                    4,
                );
                state.shadow_muted = true;
            }
        } else if !want_muted && state.shadow_muted {
            state.shadow_muted = false;
            if !edge_clipped && !region_fallback {
                let corner = DWMWCP_ROUND;
                let _ = DwmSetWindowAttribute(
                    hwnd,
                    DWMWA_WINDOW_CORNER_PREFERENCE,
                    &corner as *const _ as _,
                    4,
                );
                let policy = DWMNCRP_ENABLED;
                let _ = DwmSetWindowAttribute(
                    hwnd,
                    DWMWA_NCRENDERING_POLICY,
                    &policy as *const _ as _,
                    4,
                );
                let border = COLORREF(0xfffffffe);
                let _ =
                    DwmSetWindowAttribute(hwnd, DWMWA_BORDER_COLOR, &border as *const _ as _, 4);
                let _ = DwmExtendFrameIntoClientArea(hwnd, &MARGINS::default());
            }
        }

        if !want_cloaked && state.cloaked {
            let cloak = windows::core::BOOL::from(false);
            let _ = DwmSetWindowAttribute(hwnd, DWMWA_CLOAK, &cloak as *const _ as _, 4);
            state.cloaked = false;
            return true;
        }
    }
    false
}

/// Native clip prevents a sliding window leaking onto an adjacent display.
fn clip_to_work_area(
    hwnd: HWND,
    state: &mut FrameState,
    work: crate::windowing::Rect,
    os_scale: f32,
) {
    unsafe {
        let first = state.edge_clip != EdgeClipState::WorkAreaRegion;
        state.edge_clip = EdgeClipState::WorkAreaRegion;
        state.clip_work = Some(work);
        state.region_rect = None;
        let mut r = RECT::default();
        if GetWindowRect(hwnd, &mut r).is_err() {
            return;
        }
        if first {
            let corner = DWMWCP_DONOTROUND;
            let _ = DwmSetWindowAttribute(
                hwnd,
                DWMWA_WINDOW_CORNER_PREFERENCE,
                &corner as *const _ as _,
                4,
            );
            let border = COLORREF(0xfffffffe);
            let _ = DwmSetWindowAttribute(hwnd, DWMWA_BORDER_COLOR, &border as *const _ as _, 4);
            let policy = DWMNCRP_DISABLED;
            let _ =
                DwmSetWindowAttribute(hwnd, DWMWA_NCRENDERING_POLICY, &policy as *const _ as _, 4);
            let _ = DwmExtendFrameIntoClientArea(hwnd, &MARGINS::default());
        }
        let left = r.left.max(work.x);
        let top = r.top.max(work.y);
        let right = r.right.min(work.x + work.width).max(left);
        let bottom = r.bottom.min(work.y + work.height).max(top);
        let region = CreateRectRgn(left - r.left, top - r.top, right - r.left, bottom - r.top);
        if right > left && bottom > top {
            let diameter = round_rect_diameter_px(effective_hwnd_scale(hwnd, os_scale));
            let rounded = CreateRoundRectRgn(
                0,
                0,
                r.right - r.left + 1,
                r.bottom - r.top + 1,
                diameter,
                diameter,
            );
            let _ = CombineRgn(Some(region), Some(region), Some(rounded), RGN_AND);
            let _ = DeleteObject(rounded.into());
        }
        if SetWindowRgn(hwnd, Some(region), true) == 0 {
            let _ = DeleteObject(region.into());
        } else {
            state.has_region = true;
        }
    }
}

/// Updates window layered alpha; returns `true` when `WS_EX_LAYERED` was just cleared on a
/// visible window and the caller should invalidate/repaint.
pub fn set_opacity(window: NativeWindow, opacity: f32, visible: bool) -> bool {
    let Some(hwnd) = hwnd_from_native(window) else {
        return false;
    };
    unsafe {
        let Some(state) = ensure_frame_state(hwnd) else {
            return false;
        };
        let alpha = (opacity.clamp(0., 1.) * 255.).round() as u8;
        let want_layered = alpha < 255;
        let style = GetWindowLongPtrW(hwnd, GWL_EXSTYLE);
        let has_layered = style & WS_EX_LAYERED.0 as isize != 0;
        if !want_layered {
            if !has_layered && state.layered_alpha.is_none() {
                return false;
            }
            state.layered_alpha = None;
            if has_layered {
                let _ = SetLayeredWindowAttributes(hwnd, COLORREF(0), 255, LWA_ALPHA);
                SetWindowLongPtrW(hwnd, GWL_EXSTYLE, style & !(WS_EX_LAYERED.0 as isize));
                if visible {
                    let _ = RedrawWindow(Some(hwnd), None, None, RDW_INVALIDATE | RDW_ALLCHILDREN);
                    return true;
                }
            }
        } else {
            if state.layered_alpha == Some(alpha) && has_layered {
                return false;
            }
            state.layered_alpha = Some(alpha);
            if !has_layered {
                SetWindowLongPtrW(hwnd, GWL_EXSTYLE, style | WS_EX_LAYERED.0 as isize);
            }
            let _ = SetLayeredWindowAttributes(hwnd, COLORREF(0), alpha, LWA_ALPHA);
        }
    }
    false
}

pub fn is_topmost(window: NativeWindow) -> bool {
    hwnd_from_native(window).is_some_and(|hwnd| unsafe {
        GetWindowLongPtrW(hwnd, GWL_EXSTYLE) & WS_EX_TOPMOST.0 as isize != 0
    })
}

pub fn topmost(window: NativeWindow, enabled: bool) {
    let Some(hwnd) = hwnd_from_native(window) else {
        return;
    };
    unsafe {
        let ex = GetWindowLongPtrW(hwnd, GWL_EXSTYLE);
        if (ex & WS_EX_TOPMOST.0 as isize != 0) == enabled {
            return;
        }
        let order = if enabled {
            HWND_TOPMOST
        } else {
            HWND_NOTOPMOST
        };
        // A newly created hidden HWND can report success before its topmost bit changes.
        // Check the actual style before retrying once, without activating the window.
        let apply = |order| {
            SetWindowPos(
                hwnd,
                Some(order),
                0,
                0,
                0,
                0,
                SWP_NOMOVE | SWP_NOSIZE | SWP_NOACTIVATE,
            )
        };
        if apply(order).is_ok() && enabled && !is_topmost(window) && !is_native_visible(window) {
            let _ = apply(HWND_NOTOPMOST);
            let _ = apply(HWND_TOPMOST);
        }
        if let Some(state) = ensure_frame_state(hwnd) {
            enable_custom_frame_with(hwnd, state);
        }
    }
}

pub fn launcher_window(window: NativeWindow, fallback_size: (u32, u32), os_scale: f32) {
    if let Some(hwnd) = hwnd_from_native(window) {
        unsafe {
            if let Some(state) = ensure_frame_state(hwnd) {
                state.launcher = true;
            }
        }
    }
    skip_taskbar(window);
    decorate_inner(window, fallback_size, os_scale, true);
}

fn ensure_launcher(window: NativeWindow) {
    if hwnd_from_native(window)
        .is_some_and(|hwnd| unsafe { !frame_state_ref(hwnd).is_some_and(|s| s.launcher) })
    {
        launcher_window(window, (0, 0), 0.0);
    }
}

/// Updates `DWMWA_USE_IMMERSIVE_DARK_MODE` on `window` when the dark flag changed.
/// Returns `true` if the native HWND attribute was updated.
pub fn apply_native_dark_mode(window: NativeWindow, dark: bool) -> bool {
    let Some(hwnd) = hwnd_from_native(window) else {
        return false;
    };
    unsafe {
        let Some(state) = ensure_frame_state(hwnd) else {
            return false;
        };
        if state.dark_mode != Some(dark) {
            state.dark_mode = Some(dark);
            let immersive = windows::core::BOOL::from(dark);
            let _ = DwmSetWindowAttribute(
                hwnd,
                DWMWA_USE_IMMERSIVE_DARK_MODE,
                &immersive as *const _ as _,
                4,
            );
            return true;
        }
    }
    false
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn size_region_action_dispatches_all_state_combinations() {
        const SIZE_RESTORED: usize = 0;
        const SIZE_MINIMIZED: usize = 1;
        const SIZE_MAXIMIZED: usize = 2;

        let clips = [
            EdgeClipState::None,
            EdgeClipState::OffDesktopSlide,
            EdgeClipState::WorkAreaRegion,
        ];
        let roundings = [
            FrameRounding::Unset,
            FrameRounding::DwmRound,
            FrameRounding::RegionFallback,
        ];

        for clip in clips {
            for rounding in roundings {
                assert_eq!(
                    size_region_action(SIZE_MINIMIZED, clip, rounding),
                    SizeRegionAction::None,
                    "minimized must skip region refresh for clip={clip:?} rounding={rounding:?}"
                );
            }
        }

        for wparam in [SIZE_RESTORED, SIZE_MAXIMIZED] {
            for rounding in roundings {
                assert_eq!(
                    size_region_action(wparam, EdgeClipState::WorkAreaRegion, rounding),
                    SizeRegionAction::WorkAreaClip,
                    "WorkAreaRegion must win for wparam={wparam} rounding={rounding:?}"
                );
            }
            for clip in [EdgeClipState::None, EdgeClipState::OffDesktopSlide] {
                assert_eq!(
                    size_region_action(wparam, clip, FrameRounding::RegionFallback),
                    SizeRegionAction::RoundRectFallback,
                    "RegionFallback must refresh for wparam={wparam} clip={clip:?}"
                );
                assert_eq!(
                    size_region_action(wparam, clip, FrameRounding::DwmRound),
                    SizeRegionAction::None,
                    "DwmRound must never set region for wparam={wparam} clip={clip:?}"
                );
                assert_eq!(
                    size_region_action(wparam, clip, FrameRounding::Unset),
                    SizeRegionAction::None,
                    "Unset must not set region for wparam={wparam} clip={clip:?}"
                );
            }
        }
    }

    #[test]
    fn round_rect_diameter_px_scales_and_clamps_minimum() {
        assert_eq!(round_rect_diameter_px(0.0), 1);
        assert_eq!(round_rect_diameter_px(-1.0), 1);
        assert_eq!(round_rect_diameter_px(0.01), 1);
        assert_eq!(round_rect_diameter_px(1.0), 16);
        assert_eq!(round_rect_diameter_px(1.1), 18);
        assert_eq!(round_rect_diameter_px(1.25), 20);
        assert_eq!(round_rect_diameter_px(1.5), 24);
        assert_eq!(round_rect_diameter_px(1.75), 28);
        assert_eq!(round_rect_diameter_px(2.0), 32);
    }
}
