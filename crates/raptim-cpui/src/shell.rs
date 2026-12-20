//! Native Windows HWND bridge, CPUI window option builders, scaling compatibility,
//! and Win32 subclass integration (`WM_GETMINMAXINFO` / `WM_MOVE` / `WM_SIZE` / `WM_DPICHANGED`).
//!
//! CRITICAL INVARIANT: Never mutate winit `WindowFlags` (such as `set_always_on_top` /
//! `set_window_level`) on windows that may be shown unfocused or tool-windowed; always go through
//! `raptim_core::platform::topmost` and direct Win32 HWND APIs.

use crate::state::{AppEvent, EventSink};
use crate::theme;
use cpui::{
    AppControl, Locale, Options, TextScale, Ui, Window,
    raw_window_handle::{HandleError, HasWindowHandle, RawWindowHandle, WindowHandle},
};
use raptim_core::{
    docking::CollapsedAppearance,
    menus::MenuItem,
    platform::{
        self, CursorScreenPlacement, NativeWindow, RestorePlan,
        drop_target::{DropEvent, Registration},
    },
    session::WindowState,
    windowing::{self, Rect, ScaleMode},
};
use std::path::Path;

pub const WINDOW_MAIN: Window = Window::MAIN;

pub fn window_settings() -> Window {
    Window::named("settings")
}

pub fn window_editor() -> Window {
    Window::named("editor")
}

/// Extracts a raw Win32 `HWND` (`NativeWindow = isize`) from a `raw-window-handle` result.
pub fn hwnd_from_handle(handle: Result<WindowHandle<'_>, HandleError>) -> NativeWindow {
    match handle.map(|h| h.as_raw()) {
        Ok(RawWindowHandle::Win32(win32)) => win32.hwnd.get(),
        _ => 0,
    }
}

/// Extracts a live `NativeWindow` for any open window via `AppControl::window_handle`,
/// including while hidden or minimized.
pub fn hwnd_from_control(app: &AppControl<'_>, window: Window) -> NativeWindow {
    hwnd_from_handle(app.window_handle(window))
}

/// Extracts the live `NativeWindow` for the window currently building in `App::ui`.
pub fn hwnd_from_ui(ui: &Ui<'_>) -> NativeWindow {
    hwnd_from_handle(ui.window_handle())
}

/// Reads optional explicit scale factor override from `RAPTIM_SCALE_FACTOR` (preferred) or
/// legacy `SLINT_SCALE_FACTOR` for environment compatibility.
pub fn forced_scale_factor() -> Option<f32> {
    parse_forced_scale(
        std::env::var("RAPTIM_SCALE_FACTOR")
            .ok()
            .or_else(|| std::env::var("SLINT_SCALE_FACTOR").ok())
            .as_deref(),
    )
}

pub(crate) fn parse_forced_scale(raw: Option<&str>) -> Option<f32> {
    raw.and_then(|s| s.trim().parse::<f32>().ok())
        .filter(|v| v.is_finite() && *v > 0.0)
        .map(|v| v.clamp(0.5, 4.0))
}

/// Computes the target effective scale factor (`physical_px / logical_px`) for `mode`.
pub fn effective_scale_for(
    os_scale: f32,
    ui_scale_percent: u16,
    work: Option<Rect>,
    mode: ScaleMode,
) -> f32 {
    if let Some(forced) = forced_scale_factor() {
        return forced;
    }
    windowing::effective_scale_factor_for_mode(os_scale, ui_scale_percent, work, mode)
}

/// Computes the CPUI `zoom` factor (`effective_scale / os_scale`) for a window.
///
/// For `ScaleMode::Full` (Main / Editor), this matches `ui_scale_percent / 100.0` (capped to work
/// area). For `ScaleMode::Damped` (Settings), this follows `windowing::settings_scale_ratio`
/// (the 0.80 damped curve).
pub fn window_zoom_for(
    os_scale: f32,
    ui_scale_percent: u16,
    work: Option<Rect>,
    mode: ScaleMode,
) -> f32 {
    let os = if os_scale.is_finite() && os_scale > 0.0 {
        os_scale
    } else {
        1.0
    };
    let effective = effective_scale_for(os, ui_scale_percent, work, mode);
    (effective / os).clamp(0.5, 3.0)
}

/// Shared CPUI `Options` passed to `cpui::run_in_background` (theme, appearance, fonts, locale,
/// shared zoom).
pub fn background_options(theme_mode: u8, ui_scale_percent: u16, en: bool) -> Options {
    let (light, dark) = theme::themes();
    let zoom = window_zoom_for(1.0, ui_scale_percent, None, ScaleMode::Full);
    Options::new("Raptim")
        .themes(light, dark)
        .appearance(theme::appearance_for_theme_mode(theme_mode))
        .text_scale(TextScale::Fixed(1.0))
        .fonts(theme::font_set(en))
        .locale(if en { Locale::en() } else { Locale::zh_cn() })
        .zoom(zoom)
        .app_id("Raptim.Launcher")
}

/// `Options` for `Window::MAIN`: borderless, skipped from taskbar, initially invisible and
/// unfocused, with CPUI's native drop target and native frame hooks disabled so Raptim's Win32
/// shell layer owns `RegisterDragDrop` and `frame_proc` (`0xD1A5`).
pub fn main_window_options(size: (f32, f32)) -> Options {
    Options::new("Raptim")
        .size(size.0.max(320.0), size.1.max(360.0))
        .resizable(true)
        .decorations(false)
        .skip_taskbar(true)
        .visible(false)
        .focused(false)
        .native_drop_target(false)
        .native_frame_hooks(false)
}

/// `Options` for `SettingsWindow`: borderless tool window with per-window damped zoom override
/// (`windowing::settings_scale_ratio`, 0.80 damped curve).
pub fn settings_window_options(title: &str, size: (f32, f32), damped_zoom: f32) -> Options {
    Options::new(title)
        .size(size.0.max(420.0), size.1.max(380.0))
        .resizable(true)
        .decorations(false)
        .skip_taskbar(true)
        .visible(false)
        .focused(true)
        .native_drop_target(false)
        .native_frame_hooks(false)
        .window_zoom(damped_zoom)
}

/// `Options` for `EditorWindow`: borderless tool window inheriting shared zoom (`window_zoom: None`).
pub fn editor_window_options(title: &str, size: (f32, f32)) -> Options {
    Options::new(title)
        .size(size.0.max(420.0), size.1.max(440.0))
        .resizable(true)
        .decorations(false)
        .skip_taskbar(true)
        .visible(false)
        .focused(true)
        .native_drop_target(false)
        .native_frame_hooks(false)
}

pub fn os_scale_factor(hwnd: NativeWindow) -> f32 {
    platform::os_scale_factor(hwnd).unwrap_or(1.0)
}

pub fn launcher_window(hwnd: NativeWindow) {
    if hwnd == 0 {
        return;
    }
    let os_scale = os_scale_factor(hwnd);
    let size = platform::outer_size_of(hwnd).unwrap_or((396, 540));
    platform::ensure_custom_frame(hwnd);
    platform::launcher_window(hwnd, size, os_scale);
}

pub fn decorate(hwnd: NativeWindow) {
    if hwnd == 0 {
        return;
    }
    let os_scale = os_scale_factor(hwnd);
    let size = platform::outer_size_of(hwnd).unwrap_or((396, 540));
    platform::ensure_custom_frame(hwnd);
    platform::decorate(hwnd, size, os_scale);
}

pub fn topmost(hwnd: NativeWindow, enabled: bool) {
    platform::topmost(hwnd, enabled);
}

pub fn is_topmost(hwnd: NativeWindow) -> bool {
    platform::is_topmost(hwnd)
}

pub fn set_owner(child: NativeWindow, parent: NativeWindow) {
    platform::set_owner(child, parent);
}

pub fn focus(hwnd: NativeWindow) -> bool {
    platform::focus(hwnd)
}

pub fn show_without_activation(hwnd: NativeWindow) {
    platform::show_without_activation(hwnd);
}

pub fn move_clipped(hwnd: NativeWindow, position: (i32, i32), work: Rect) {
    if hwnd == 0 {
        return;
    }
    let size = platform::outer_size_of(hwnd).unwrap_or((396, 540));
    platform::move_clipped(hwnd, position, work, size, os_scale_factor(hwnd));
}

pub fn finish_edge_motion(hwnd: NativeWindow) {
    platform::finish_edge_motion(hwnd);
}

pub fn set_bounds(hwnd: NativeWindow, rect: Rect) -> bool {
    platform::set_bounds(hwnd, rect)
}

pub fn set_size_no_activate(hwnd: NativeWindow, width: i32, height: i32) -> bool {
    platform::set_size_no_activate(hwnd, width, height)
}

pub fn set_resize_edges(hwnd: NativeWindow, allowed_mask: u8) {
    platform::set_resize_edges(hwnd, allowed_mask);
}

pub fn set_collapsed_appearance(hwnd: NativeWindow, appearance: CollapsedAppearance) -> bool {
    let uncloaked = platform::set_collapsed_appearance(hwnd, appearance);
    if uncloaked {
        request_redraw_hwnd(hwnd);
    }
    uncloaked
}

pub fn set_opacity(hwnd: NativeWindow, opacity: f32, visible: bool) -> bool {
    let invalidated = platform::set_opacity(hwnd, opacity, visible);
    if invalidated {
        request_redraw_hwnd(hwnd);
    }
    invalidated
}

pub fn apply_native_dark_mode(hwnd: NativeWindow, theme_mode: u8) -> bool {
    let dark = platform::resolve_dark_mode(theme_mode);
    platform::apply_native_dark_mode(hwnd, dark)
}

pub fn show_fluent_menu(
    hwnd: NativeWindow,
    items: &[MenuItem],
    effective_scale: f32,
    dark: bool,
) -> Option<u32> {
    if hwnd == 0 {
        return None;
    }
    let os_scale = os_scale_factor(hwnd);
    let menu_scale = windowing::menu_scale_factor_for(effective_scale, os_scale);
    platform::show_menu(hwnd, items, menu_scale, os_scale, dark)
}

pub fn register_drop_target(
    hwnd: NativeWindow,
    listener: impl Fn(DropEvent) + 'static,
) -> Result<Registration, String> {
    Registration::new(hwnd, listener).map_err(|e| e.to_string())
}

pub fn restore_saved(hwnd: NativeWindow, state: &WindowState) -> Option<RestorePlan> {
    let plan = platform::plan_restore_saved(state, forced_scale_factor())?;
    set_min_physical_size(hwnd, plan.min_width, plan.min_height);
    platform::set_bounds(hwnd, plan.target_rect);
    Some(plan)
}

pub fn move_to_cursor_screen(
    hwnd: NativeWindow,
    logical_size: (f32, f32),
    min_logical: (f32, f32),
    at_cursor: bool,
) -> Option<CursorScreenPlacement> {
    let plan = platform::plan_cursor_screen_placement(
        os_scale_factor(hwnd),
        forced_scale_factor(),
        logical_size,
        min_logical,
        at_cursor,
    )?;
    set_min_physical_size(hwnd, plan.min_width, plan.min_height);
    platform::set_bounds(
        hwnd,
        Rect {
            x: plan.x,
            y: plan.y,
            width: plan.width as i32,
            height: plan.height as i32,
        },
    );
    Some(plan)
}

pub fn center_child(child: NativeWindow, parent: NativeWindow) {
    let Some((w, h)) = platform::outer_size_of(child) else {
        return;
    };
    if let Some((x, y)) = platform::centered_child_position(parent, (w as i32, h as i32)) {
        platform::set_bounds(
            child,
            Rect {
                x,
                y,
                width: w as i32,
                height: h as i32,
            },
        );
    }
}

pub fn shell_context_menu(hwnd: NativeWindow, path: &Path) -> Result<(), String> {
    platform::shell_context_menu(hwnd, path)
}

#[cfg(windows)]
mod win32_subclass {
    use super::*;
    use windows::{
        Win32::{
            Foundation::{HANDLE, HWND, LPARAM, LRESULT, WPARAM},
            Graphics::Gdi::InvalidateRect,
            UI::{
                Shell::{DefSubclassProc, RemoveWindowSubclass, SetWindowSubclass},
                WindowsAndMessaging::{
                    GetPropW, MINMAXINFO, RemovePropW, SetPropW, WM_DPICHANGED, WM_EXITSIZEMOVE,
                    WM_GETMINMAXINFO, WM_MOVE, WM_NCDESTROY, WM_SIZE,
                },
            },
        },
        core::{PCWSTR, w},
    };

    const SUBCLASS_ID: usize = 0xD1A6;

    struct ShellSubclass {
        is_main: bool,
        events: EventSink,
    }

    fn to_hwnd(window: NativeWindow) -> Option<HWND> {
        (window != 0).then_some(HWND(window as *mut core::ffi::c_void))
    }

    unsafe fn prop_usize(hwnd: HWND, name: PCWSTR) -> usize {
        unsafe { GetPropW(hwnd, name).0 as usize }
    }

    unsafe fn set_prop_usize(hwnd: HWND, name: PCWSTR, value: usize) {
        unsafe {
            let _ = SetPropW(hwnd, name, Some(HANDLE(value as _)));
        }
    }

    /// Installs the lightweight CPUI shell subclass (`0xD1A6`) once per HWND for dynamic
    /// physical minimum size (`WM_GETMINMAXINFO`), move/resize notices, and collapsed-dock
    /// `WM_DPICHANGED` protection.
    pub fn install_shell_subclass(window: NativeWindow, is_main: bool, events: EventSink) {
        let Some(hwnd) = to_hwnd(window) else {
            return;
        };
        unsafe {
            let marker = w!("Raptim.CpuiShell");
            if !GetPropW(hwnd, marker).is_invalid() {
                return;
            }
            let data = Box::into_raw(Box::new(ShellSubclass { is_main, events }));
            if SetWindowSubclass(hwnd, Some(shell_proc), SUBCLASS_ID, data as usize).as_bool() {
                let _ = SetPropW(hwnd, marker, Some(HANDLE(1usize as _)));
            } else {
                drop(Box::from_raw(data));
            }
        }
    }

    /// Sets dynamic minimum physical client/outer dimensions enforced in `WM_GETMINMAXINFO`.
    pub fn set_min_physical_size(window: NativeWindow, width: u32, height: u32) {
        let Some(hwnd) = to_hwnd(window) else {
            return;
        };
        unsafe {
            set_prop_usize(hwnd, w!("Raptim.MinW"), width.max(1) as usize);
            set_prop_usize(hwnd, w!("Raptim.MinH"), height.max(1) as usize);
        }
    }

    /// Marks whether the main launcher is currently collapsed or sliding at a docked edge,
    /// guarding `WM_DPICHANGED` against adjacent-monitor DPI hijacking.
    pub fn set_dock_state_flags(window: NativeWindow, collapsed: bool, moving: bool) {
        let Some(hwnd) = to_hwnd(window) else {
            return;
        };
        unsafe {
            set_prop_usize(hwnd, w!("Raptim.DockCollapsed"), usize::from(collapsed));
            set_prop_usize(hwnd, w!("Raptim.EdgeMoving"), usize::from(moving));
        }
    }

    /// Invalidates the HWND client area directly so Windows schedules a repaint.
    pub fn request_redraw_hwnd(window: NativeWindow) {
        if let Some(hwnd) = to_hwnd(window) {
            unsafe {
                let _ = InvalidateRect(Some(hwnd), None, false);
            }
        }
    }

    unsafe extern "system" fn shell_proc(
        hwnd: HWND,
        message: u32,
        wparam: WPARAM,
        lparam: LPARAM,
        id: usize,
        ref_data: usize,
    ) -> LRESULT {
        unsafe {
            let state = ref_data as *mut ShellSubclass;
            match message {
                WM_GETMINMAXINFO if lparam.0 != 0 => {
                    let result = DefSubclassProc(hwnd, message, wparam, lparam);
                    let min_w = prop_usize(hwnd, w!("Raptim.MinW")) as i32;
                    let min_h = prop_usize(hwnd, w!("Raptim.MinH")) as i32;
                    if min_w > 0 || min_h > 0 {
                        let mmi = &mut *(lparam.0 as *mut MINMAXINFO);
                        if min_w > 0 {
                            mmi.ptMinTrackSize.x = min_w;
                        }
                        if min_h > 0 {
                            mmi.ptMinTrackSize.y = min_h;
                        }
                    }
                    return result;
                }
                WM_DPICHANGED => {
                    if !state.is_null() && (*state).is_main {
                        let collapsed = prop_usize(hwnd, w!("Raptim.DockCollapsed")) != 0;
                        let moving = prop_usize(hwnd, w!("Raptim.EdgeMoving")) != 0;
                        if collapsed || moving {
                            (*state).events.send(AppEvent::DockMonitorSync);
                            return LRESULT(0);
                        }
                        let result = DefSubclassProc(hwnd, message, wparam, lparam);
                        (*state).events.send(AppEvent::ScaleChanged);
                        return result;
                    }
                    let result = DefSubclassProc(hwnd, message, wparam, lparam);
                    if !state.is_null() {
                        (*state).events.send(AppEvent::ScaleChanged);
                    }
                    return result;
                }
                WM_MOVE => {
                    if !state.is_null() && (*state).is_main {
                        let moving = prop_usize(hwnd, w!("Raptim.EdgeMoving")) != 0;
                        if !moving {
                            (*state).events.send(AppEvent::WindowMoved);
                        }
                    }
                }
                WM_SIZE | WM_EXITSIZEMOVE => {
                    if !state.is_null() && (*state).is_main {
                        (*state).events.send(AppEvent::WindowInteraction);
                    }
                }
                WM_NCDESTROY => {
                    let _ = RemovePropW(hwnd, w!("Raptim.CpuiShell"));
                    let _ = RemovePropW(hwnd, w!("Raptim.MinW"));
                    let _ = RemovePropW(hwnd, w!("Raptim.MinH"));
                    let _ = RemovePropW(hwnd, w!("Raptim.DockCollapsed"));
                    let _ = RemovePropW(hwnd, w!("Raptim.EdgeMoving"));
                    let _ = RemoveWindowSubclass(hwnd, Some(shell_proc), id);
                    if !state.is_null() {
                        drop(Box::from_raw(state));
                    }
                    return DefSubclassProc(hwnd, message, wparam, lparam);
                }
                _ => {}
            }
            DefSubclassProc(hwnd, message, wparam, lparam)
        }
    }
}

#[cfg(windows)]
pub use win32_subclass::{
    install_shell_subclass, request_redraw_hwnd, set_dock_state_flags, set_min_physical_size,
};

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn forced_scale_parser_validates_and_clamps() {
        assert_eq!(parse_forced_scale(None), None);
        assert_eq!(parse_forced_scale(Some("")), None);
        assert_eq!(parse_forced_scale(Some("abc")), None);
        assert_eq!(parse_forced_scale(Some("NaN")), None);
        assert_eq!(parse_forced_scale(Some("-1.0")), None);
        assert_eq!(parse_forced_scale(Some("0")), None);
        assert_eq!(parse_forced_scale(Some("0.2")), Some(0.5));
        assert_eq!(parse_forced_scale(Some("1.25")), Some(1.25));
        assert_eq!(parse_forced_scale(Some("9.0")), Some(4.0));
    }

    #[test]
    fn main_and_settings_window_options_honor_windows_patches_and_damped_zoom() {
        let main = main_window_options((396.0, 540.0));
        assert!(!main.decorations);
        assert!(main.skip_taskbar);
        assert!(!main.visible);
        assert!(!main.focused);
        assert!(!main.native_drop_target);
        assert!(!main.native_frame_hooks);
        assert_eq!(main.window_zoom, None);

        // At 120% UI scale on 100% OS DPI, settings uses the 0.80 damped curve -> 1.16.
        let damped = window_zoom_for(1.0, 120, None, ScaleMode::Damped);
        assert!((damped - 1.16).abs() < 1e-4, "damped={damped}");
        let settings = settings_window_options("Settings", (472.0, 492.0), damped);
        assert!(!settings.native_drop_target);
        assert!(!settings.native_frame_hooks);
        assert!(!settings.decorations);
        assert!(settings.skip_taskbar);
        assert_eq!(settings.window_zoom, Some(damped));
    }
}
