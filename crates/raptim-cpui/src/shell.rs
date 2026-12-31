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
/// shared zoom). Disables CPUI's background appearance-watcher thread because Raptim tracks
/// `WM_SETTINGCHANGE` via its tray host and winit's `WindowEvent::ThemeChanged`.
pub fn background_options(settings: &raptim_core::model::Settings, en: bool) -> Options {
    let (light, dark) = theme::themes_for_animations(platform::animations_enabled());
    let zoom = window_zoom_for(1.0, settings.ui_scale_percent, None, ScaleMode::Full);
    Options::new("Raptim")
        .themes(light, dark)
        .appearance(theme::resolved_appearance(platform::resolve_dark_mode(
            settings.theme_mode,
        )))
        .text_scale(TextScale::Fixed(
            f32::from(settings.text_scale_percent) / 100.0,
        ))
        .fonts(theme::user_fonts(en, &settings.font_family))
        .locale(if en { Locale::en() } else { Locale::zh_cn() })
        .zoom(zoom)
        .native_appearance_watch(false)
        .app_id("Raptim.Launcher")
}

/// `Options` for `Window::MAIN`: borderless, initially invisible and unfocused, with CPUI's
/// native drop target and native frame hooks disabled so Raptim's Win32 shell layer owns
/// `RegisterDragDrop`, `frame_proc` (`0xD1A5`), and `WS_EX_TOOLWINDOW` taskbar hiding (avoiding
/// winit's synchronous `CoCreateInstance(CLSID_TaskbarList)` Explorer COM IPC on window creation).
pub fn main_window_options(size: (f32, f32)) -> Options {
    Options::new("Raptim")
        .size(size.0.max(320.0), size.1.max(360.0))
        .resizable(true)
        .decorations(false)
        .skip_taskbar(false)
        .visible(false)
        .focused(false)
        .native_drop_target(false)
        .native_frame_hooks(false)
}

/// `Options` for `SettingsWindow`: borderless tool window with per-window damped zoom override
/// (`windowing::settings_scale_ratio`, 0.80 damped curve). Taskbar exclusion is enforced before
/// first show via `platform::decorate` (`WS_EX_TOOLWINDOW` + owner HWND).
pub fn settings_window_options(title: &str, size: (f32, f32), damped_zoom: f32) -> Options {
    Options::new(title)
        .size(size.0.max(420.0), size.1.max(380.0))
        .resizable(true)
        .decorations(false)
        .skip_taskbar(false)
        .visible(false)
        .focused(true)
        .native_drop_target(false)
        .native_frame_hooks(false)
        .window_zoom(damped_zoom)
}

/// `Options` for `EditorWindow`: borderless tool window inheriting shared zoom (`window_zoom: None`).
/// Native drop target stays disabled because Raptim registers its own Win32 OLE drop target on
/// `WINDOW_EDITOR` (`CpuiApp::editor_drop`) and revokes it cleanly before teardown. Taskbar
/// exclusion is enforced before first show via `platform::decorate` (`WS_EX_TOOLWINDOW` + owner).
pub fn editor_window_options(title: &str, size: (f32, f32)) -> Options {
    Options::new(title)
        .size(size.0.max(420.0), size.1.max(380.0))
        .resizable(true)
        .decorations(false)
        .skip_taskbar(false)
        .visible(false)
        .focused(true)
        .native_drop_target(false)
        .native_frame_hooks(false)
}

/// Returns whether `WM_DPICHANGED` with `msg_dpi` should be swallowed while the main launcher is
/// collapsed or sliding at a docked edge.
///
/// Swallows spurious neighbor-monitor overhang hijacks where `msg_dpi` disagrees with the anchored
/// monitor's live DPI, while forwarding genuine DPI changes on the anchored monitor so winit
/// updates its cached `scale_factor()`.
pub(crate) fn should_swallow_docked_dpi_change(msg_dpi: u32, docked_live_dpi: Option<u32>) -> bool {
    match docked_live_dpi {
        Some(live) if live > 0 && msg_dpi > 0 => msg_dpi != live,
        _ => true,
    }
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
    anchor: Option<(f32, f32)>,
) -> Option<u32> {
    if hwnd == 0 {
        return None;
    }
    let os_scale = os_scale_factor(hwnd);
    let menu_scale = windowing::menu_scale_factor_for(effective_scale, os_scale);
    let position = anchor.and_then(|(x, y)| {
        let (bounds, _) = platform::geometry(hwnd)?;
        Some((
            bounds.x + (x * effective_scale).round() as i32,
            bounds.y + (y * effective_scale).round() as i32,
        ))
    });
    platform::show_menu_at(hwnd, items, menu_scale, os_scale, dark, position)
}

pub fn register_drop_target(
    hwnd: NativeWindow,
    listener: impl Fn(DropEvent, bool) + 'static,
) -> Result<Registration, String> {
    Registration::with_file_hint(hwnd, listener).map_err(|e| e.to_string())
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

/// Returns whether a `WM_SYSCOMMAND` message should be swallowed to prevent the system menu or
/// Windows menu beep from interrupting shortcut recording (including auto-repeats held until
/// `Alt` is released) or an `Alt+Space` local pin shortcut.
pub(crate) fn should_suppress_syscommand(
    cmd: u32,
    lparam: isize,
    recording_shortcut: bool,
    suppress_keymenu_until_alt_up: bool,
    suppress_alt_space_menu: bool,
) -> bool {
    const SC_KEYMENU_CMD: u32 = 0xF100;
    if cmd != SC_KEYMENU_CMD {
        return false;
    }
    recording_shortcut
        || suppress_keymenu_until_alt_up
        || (suppress_alt_space_menu && lparam == 0x20)
}

/// Computes the next `suppress_keymenu_until_alt_up` latch state when `recording_shortcut`
/// changes, keeping `SC_KEYMENU` suppressed across auto-repeat frames if `Alt` is still held.
pub(crate) fn next_suppress_keymenu_on_recording_change(
    was_recording: bool,
    now_recording: bool,
    was_suppressed: bool,
    alt_held: bool,
) -> bool {
    if now_recording {
        was_suppressed
    } else if was_recording && alt_held {
        true
    } else {
        was_suppressed && alt_held
    }
}

#[cfg(windows)]
mod win32_subclass {
    use super::*;
    use windows::{
        Win32::{
            Foundation::{HANDLE, HWND, LPARAM, LRESULT, WPARAM},
            Graphics::Gdi::InvalidateRect,
            UI::{
                Controls::WM_MOUSELEAVE,
                Input::KeyboardAndMouse::{
                    GetAsyncKeyState, GetKeyState, TME_LEAVE, TRACKMOUSEEVENT, TrackMouseEvent,
                    VK_MENU,
                },
                Shell::{DefSubclassProc, RemoveWindowSubclass, SetWindowSubclass},
                WindowsAndMessaging::{
                    GetPropW, MINMAXINFO, RemovePropW, SC_KEYMENU, SWP_NOMOVE, SWP_NOSIZE,
                    SetPropW, WA_INACTIVE, WINDOWPOS, WM_ACTIVATE, WM_DESTROY, WM_DPICHANGED,
                    WM_EXITSIZEMOVE, WM_GETMINMAXINFO, WM_KEYDOWN, WM_KEYUP, WM_KILLFOCUS,
                    WM_MOUSEMOVE, WM_MOVE, WM_NCDESTROY, WM_SIZE, WM_SYSCOMMAND, WM_SYSKEYUP,
                    WM_WINDOWPOSCHANGING,
                },
            },
        },
        core::{PCWSTR, w},
    };

    const SUBCLASS_ID: usize = 0xD1A6;

    #[link(name = "ole32")]
    unsafe extern "system" {
        fn RevokeDragDrop(hwnd: *mut core::ffi::c_void) -> i32;
    }

    struct ShellSubclass {
        recording_shortcut: bool,
        suppress_keymenu_until_alt_up: bool,
        suppress_alt_space_menu: bool,
        is_main: bool,
        events: EventSink,
        dock_monitor: String,
        dock_visible: Option<Rect>,
        suppress_dpi_reposition: bool,
        tracking_mouse_leave: bool,
    }

    unsafe fn is_alt_held() -> bool {
        unsafe {
            (GetAsyncKeyState(i32::from(VK_MENU.0)) as u16 & 0x8000) != 0
                || (GetKeyState(i32::from(VK_MENU.0)) as u16 & 0x8000) != 0
        }
    }

    struct SuppressDpiMoveGuard(*mut ShellSubclass);

    impl Drop for SuppressDpiMoveGuard {
        fn drop(&mut self) {
            if !self.0.is_null() {
                unsafe {
                    (*self.0).suppress_dpi_reposition = false;
                }
            }
        }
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
    /// physical minimum size (`WM_GETMINMAXINFO`), move/resize/deactivation notices, OLE teardown
    /// safety net, and collapsed-dock `WM_DPICHANGED` protection.
    pub(crate) fn install_shell_subclass(window: NativeWindow, is_main: bool, events: EventSink) {
        let Some(hwnd) = to_hwnd(window) else {
            return;
        };
        unsafe {
            let marker = w!("Raptim.CpuiShell");
            if !GetPropW(hwnd, marker).is_invalid() {
                return;
            }
            let data = Box::into_raw(Box::new(ShellSubclass {
                recording_shortcut: false,
                suppress_keymenu_until_alt_up: false,
                suppress_alt_space_menu: false,
                is_main,
                events,
                dock_monitor: String::new(),
                dock_visible: None,
                suppress_dpi_reposition: false,
                tracking_mouse_leave: false,
            }));
            if SetWindowSubclass(hwnd, Some(shell_proc), SUBCLASS_ID, data as usize).as_bool() {
                let _ = SetPropW(hwnd, marker, Some(HANDLE(data as _)));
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

    /// Marks whether this window is actively recording a keyboard shortcut so `SC_KEYMENU`
    /// system menu popups and menu beeps do not interrupt `Alt+*` capture, latching suppression
    /// until `Alt` is released when capture finishes while `Alt` is still held.
    pub fn set_recording_shortcut(window: NativeWindow, recording: bool) {
        let Some(hwnd) = to_hwnd(window) else {
            return;
        };
        unsafe {
            let prop = GetPropW(hwnd, w!("Raptim.CpuiShell"));
            if !prop.is_invalid() && !prop.0.is_null() {
                let state = &mut *(prop.0 as *mut ShellSubclass);
                let was_recording = state.recording_shortcut;
                state.recording_shortcut = recording;
                state.suppress_keymenu_until_alt_up = next_suppress_keymenu_on_recording_change(
                    was_recording,
                    recording,
                    state.suppress_keymenu_until_alt_up,
                    is_alt_held(),
                );
            }
        }
    }

    /// Returns whether this window is still holding the post-recording `Alt` release latch
    /// (clearing the latch immediately if `Alt` is no longer physically pressed).
    pub fn is_recording_alt_held(window: NativeWindow) -> bool {
        let Some(hwnd) = to_hwnd(window) else {
            return false;
        };
        unsafe {
            let prop = GetPropW(hwnd, w!("Raptim.CpuiShell"));
            if !prop.is_invalid() && !prop.0.is_null() {
                let state = &mut *(prop.0 as *mut ShellSubclass);
                if state.suppress_keymenu_until_alt_up {
                    if is_alt_held() {
                        return true;
                    }
                    state.suppress_keymenu_until_alt_up = false;
                }
            }
        }
        false
    }

    /// Marks whether the main launcher should suppress `Alt+Space` system menu activation
    /// when `Alt+Space` is configured as the local pin shortcut.
    pub fn set_suppress_alt_space_menu(window: NativeWindow, suppress: bool) {
        let Some(hwnd) = to_hwnd(window) else {
            return;
        };
        unsafe {
            let prop = GetPropW(hwnd, w!("Raptim.CpuiShell"));
            if !prop.is_invalid() && !prop.0.is_null() {
                let state = &mut *(prop.0 as *mut ShellSubclass);
                state.suppress_alt_space_menu = suppress;
            }
        }
    }

    /// Marks whether the main launcher is currently collapsed or sliding at a docked edge and
    /// records the anchored monitor identity so `WM_DPICHANGED` can distinguish spurious
    /// neighbor-monitor overhang hijacks from genuine anchored-monitor DPI changes.
    pub fn set_dock_state_flags(
        window: NativeWindow,
        collapsed: bool,
        moving: bool,
        dock_target: Option<(&str, Rect)>,
    ) {
        let Some(hwnd) = to_hwnd(window) else {
            return;
        };
        unsafe {
            set_prop_usize(hwnd, w!("Raptim.DockCollapsed"), usize::from(collapsed));
            set_prop_usize(hwnd, w!("Raptim.EdgeMoving"), usize::from(moving));
            let prop = GetPropW(hwnd, w!("Raptim.CpuiShell"));
            if !prop.is_invalid() && !prop.0.is_null() {
                let state = &mut *(prop.0 as *mut ShellSubclass);
                match dock_target {
                    Some((monitor, visible)) => {
                        if state.dock_monitor != monitor {
                            state.dock_monitor.clear();
                            state.dock_monitor.push_str(monitor);
                        }
                        state.dock_visible = Some(visible);
                    }
                    None => {
                        state.dock_monitor.clear();
                        state.dock_visible = None;
                    }
                }
            }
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

    unsafe fn docked_monitor_live_dpi(state: &ShellSubclass) -> Option<u32> {
        let info = if !state.dock_monitor.is_empty() {
            platform::monitor_info_for_name(&state.dock_monitor)
                .or_else(|| state.dock_visible.and_then(platform::monitor_info_for_rect))
        } else {
            state.dock_visible.and_then(platform::monitor_info_for_rect)
        };
        info.map(|i| (i.os_scale * 96.0).round() as u32)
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
                // Let winit decode the system key and character; suppress only SC_KEYMENU while
                // recording shortcuts (all Alt+* combos + bare Alt), across auto-repeats until Alt
                // release, or for an Alt+Space pin key.
                WM_SYSCOMMAND
                    if !state.is_null()
                        && should_suppress_syscommand(
                            wparam.0 as u32 & 0xfff0,
                            lparam.0,
                            (*state).recording_shortcut,
                            (*state).suppress_keymenu_until_alt_up,
                            (*state).suppress_alt_space_menu,
                        ) =>
                {
                    let _ = SC_KEYMENU;
                    if (*state).recording_shortcut && is_alt_held() {
                        (*state).suppress_keymenu_until_alt_up = true;
                    }
                    return LRESULT(0);
                }
                WM_KEYUP | WM_SYSKEYUP
                    if !state.is_null() && wparam.0 == usize::from(VK_MENU.0) =>
                {
                    // Let DefWindowProcW run first so any synchronous SC_KEYMENU(0) on Alt-up
                    // is swallowed before clearing the latch.
                    let result = DefSubclassProc(hwnd, message, wparam, lparam);
                    (*state).suppress_keymenu_until_alt_up = false;
                    return result;
                }
                WM_KEYDOWN
                    if !state.is_null()
                        && (*state).suppress_keymenu_until_alt_up
                        && !is_alt_held() =>
                {
                    (*state).suppress_keymenu_until_alt_up = false;
                }
                WM_KILLFOCUS => {
                    if !state.is_null() {
                        (*state).suppress_keymenu_until_alt_up = false;
                    }
                }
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
                WM_WINDOWPOSCHANGING if lparam.0 != 0 => {
                    if !state.is_null() && (*state).suppress_dpi_reposition {
                        let wp = &mut *(lparam.0 as *mut WINDOWPOS);
                        wp.flags |= SWP_NOMOVE | SWP_NOSIZE;
                    }
                }
                WM_DPICHANGED => {
                    if !state.is_null() && (*state).is_main {
                        let collapsed = prop_usize(hwnd, w!("Raptim.DockCollapsed")) != 0;
                        let moving = prop_usize(hwnd, w!("Raptim.EdgeMoving")) != 0;
                        if collapsed || moving {
                            let msg_dpi = (wparam.0 & 0xFFFF) as u32;
                            let live_dpi = docked_monitor_live_dpi(&*state);
                            if should_swallow_docked_dpi_change(msg_dpi, live_dpi) {
                                (*state).events.send(AppEvent::DockMonitorSync);
                                return LRESULT(0);
                            }
                            // Genuine DPI change on the anchored monitor: forward to winit so its
                            // cached `scale_factor()` updates, while suppressing winit's suggested
                            // reposition via `WM_WINDOWPOSCHANGING`.
                            (*state).suppress_dpi_reposition = true;
                            let _guard = SuppressDpiMoveGuard(state);
                            let result = DefSubclassProc(hwnd, message, wparam, lparam);
                            drop(_guard);
                            let scale = ((wparam.0 & 0xFFFF) as f32) / 96.0;
                            raptim_core::platform::refresh_frame_region(
                                hwnd.0 as raptim_core::platform::NativeWindow,
                                scale,
                            );
                            (*state).events.send(AppEvent::DockMonitorSync);
                            return result;
                        }
                        let result = DefSubclassProc(hwnd, message, wparam, lparam);
                        let scale = ((wparam.0 & 0xFFFF) as f32) / 96.0;
                        raptim_core::platform::refresh_frame_region(
                            hwnd.0 as raptim_core::platform::NativeWindow,
                            scale,
                        );
                        (*state).events.send(AppEvent::ScaleChanged);
                        return result;
                    }
                    let result = DefSubclassProc(hwnd, message, wparam, lparam);
                    let scale = ((wparam.0 & 0xFFFF) as f32) / 96.0;
                    raptim_core::platform::refresh_frame_region(
                        hwnd.0 as raptim_core::platform::NativeWindow,
                        scale,
                    );
                    if !state.is_null() {
                        (*state).events.send(AppEvent::ScaleChanged);
                    }
                    return result;
                }
                WM_ACTIVATE => {
                    if !state.is_null() && (wparam.0 & 0xFFFF) == WA_INACTIVE as usize {
                        (*state).suppress_keymenu_until_alt_up = false;
                        if (*state).is_main {
                            (*state).events.send(AppEvent::WindowInteraction);
                        }
                    }
                }
                WM_MOVE => {
                    if !state.is_null() && (*state).is_main {
                        let moving = prop_usize(hwnd, w!("Raptim.EdgeMoving")) != 0;
                        if !moving {
                            (*state).events.send(AppEvent::WindowMoved);
                        }
                    }
                }
                WM_MOUSEMOVE => {
                    if !state.is_null()
                        && (*state).is_main
                        && !(*state).tracking_mouse_leave
                        && (*state).dock_visible.is_some()
                        && prop_usize(hwnd, w!("Raptim.DockCollapsed")) == 0
                    {
                        let mut tme = TRACKMOUSEEVENT {
                            cbSize: std::mem::size_of::<TRACKMOUSEEVENT>() as u32,
                            dwFlags: TME_LEAVE,
                            hwndTrack: hwnd,
                            dwHoverTime: 0,
                        };
                        if TrackMouseEvent(&mut tme).is_ok() {
                            (*state).tracking_mouse_leave = true;
                        }
                        (*state).events.send(AppEvent::WindowInteraction);
                    }
                }
                WM_MOUSELEAVE => {
                    if !state.is_null() && (*state).is_main {
                        (*state).tracking_mouse_leave = false;
                        if (*state).dock_visible.is_some()
                            && prop_usize(hwnd, w!("Raptim.DockCollapsed")) == 0
                        {
                            (*state).events.send(AppEvent::WindowInteraction);
                        }
                    }
                }
                WM_SIZE | WM_EXITSIZEMOVE => {
                    if !state.is_null() && (*state).is_main {
                        (*state).events.send(AppEvent::WindowInteraction);
                    }
                }
                WM_DESTROY => {
                    // Safety net: revoke any lingering OLE drop registration on MainWindow or
                    // EditorWindow before HWND teardown (`RevokeDragDrop` is idempotent).
                    let _ = RevokeDragDrop(hwnd.0);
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
pub(crate) use win32_subclass::{
    install_shell_subclass, is_recording_alt_held, request_redraw_hwnd, set_dock_state_flags,
    set_min_physical_size, set_recording_shortcut, set_suppress_alt_space_menu,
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
        let bg = background_options(&Default::default(), true);
        assert!(!bg.native_appearance_watch);

        let main = main_window_options((396.0, 540.0));
        assert!(!main.decorations);
        assert!(!main.skip_taskbar);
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
        assert!(!settings.skip_taskbar);
        assert_eq!(settings.window_zoom, Some(damped));

        assert_eq!(
            crate::state::EDITOR_DEFAULT_LOGICAL,
            crate::state::SETTINGS_DEFAULT_LOGICAL
        );
        assert_eq!(
            crate::state::EDITOR_MIN_LOGICAL,
            crate::state::SETTINGS_MIN_LOGICAL
        );
        let editor = editor_window_options("Editor", crate::state::EDITOR_DEFAULT_LOGICAL);
        assert_eq!(editor.size, (472.0, 492.0));
        assert!(!editor.native_drop_target);
        assert!(!editor.native_frame_hooks);
        assert!(!editor.decorations);
        assert!(!editor.skip_taskbar);
        assert_eq!(editor.window_zoom, None);
    }

    #[test]
    fn docked_dpi_filter_swallows_neighbor_hijack_and_forwards_genuine_change() {
        // Spurious neighbor monitor DPI (96) while anchored monitor is still at 144 -> swallow.
        assert!(should_swallow_docked_dpi_change(96, Some(144)));
        // Genuine DPI change on anchored monitor (both now 144) -> forward to winit.
        assert!(!should_swallow_docked_dpi_change(144, Some(144)));
        // Unknown anchored monitor live DPI -> swallow conservatively.
        assert!(should_swallow_docked_dpi_change(144, None));
        assert!(should_swallow_docked_dpi_change(0, Some(96)));
    }

    #[test]
    fn syscommand_filter_suppresses_keymenu_during_recording_and_alt_space_pin() {
        const SC_KEYMENU: u32 = 0xF100;
        const SC_CLOSE: u32 = 0xF060;
        const SC_MINIMIZE: u32 = 0xF020;

        // Recording mode swallows all SC_KEYMENU (Alt+Space, Alt+P, bare Alt) only.
        assert!(should_suppress_syscommand(
            SC_KEYMENU, 0x20, true, false, false
        ));
        assert!(should_suppress_syscommand(
            SC_KEYMENU,
            b'p' as isize,
            true,
            false,
            false
        ));
        assert!(should_suppress_syscommand(
            SC_KEYMENU, 0, true, false, false
        ));
        assert!(!should_suppress_syscommand(SC_CLOSE, 0, true, false, false));
        assert!(!should_suppress_syscommand(
            SC_MINIMIZE,
            0,
            true,
            false,
            false
        ));

        // Post-recording Alt-up latch keeps SC_KEYMENU suppressed across auto-repeats.
        assert!(should_suppress_syscommand(
            SC_KEYMENU, 0x20, false, true, false
        ));
        assert!(should_suppress_syscommand(
            SC_KEYMENU, 0, false, true, false
        ));
        assert!(!should_suppress_syscommand(SC_CLOSE, 0, false, true, false));

        // Local Alt+Space pin shortcut swallows only SC_KEYMENU with lparam == 0x20.
        assert!(should_suppress_syscommand(
            SC_KEYMENU, 0x20, false, false, true
        ));
        assert!(!should_suppress_syscommand(
            SC_KEYMENU,
            b'p' as isize,
            false,
            false,
            true
        ));
        assert!(!should_suppress_syscommand(
            SC_KEYMENU, 0, false, false, true
        ));
        assert!(!should_suppress_syscommand(
            SC_CLOSE, 0x20, false, false, true
        ));

        // Neither active -> never swallow.
        assert!(!should_suppress_syscommand(
            SC_KEYMENU, 0x20, false, false, false
        ));
        assert!(!should_suppress_syscommand(
            SC_KEYMENU,
            b'p' as isize,
            false,
            false,
            false
        ));
    }

    #[test]
    fn recording_alt_latch_persists_until_alt_release() {
        // Capture completes while Alt is still held -> arm latch.
        assert!(next_suppress_keymenu_on_recording_change(
            true, false, false, true
        ));
        // Capture completes after Alt already released -> do not arm latch.
        assert!(!next_suppress_keymenu_on_recording_change(
            true, false, false, false
        ));
        // Already latched while Alt remains held -> keep latched.
        assert!(next_suppress_keymenu_on_recording_change(
            false, false, true, true
        ));
        // Already latched and Alt released -> clear latch.
        assert!(!next_suppress_keymenu_on_recording_change(
            false, false, true, false
        ));
        // Re-entering recording preserves prior latch state.
        assert!(next_suppress_keymenu_on_recording_change(
            false, true, true, false
        ));
        assert!(!next_suppress_keymenu_on_recording_change(
            false, true, false, true
        ));
    }
}
