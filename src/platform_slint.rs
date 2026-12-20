//! Thin Slint-to-HWND adapter forwarding window calls to `raptim_core::platform`.

#[cfg(windows)]
mod inner {
    use std::path::Path;

    pub use raptim_core::platform::{
        DiscoveredApp, ForegroundWatch, FrameClock, HookConfig, Hotkey, Instance, MouseHook,
        NativeSignal, NativeWindow, Notify, OsDirty, ProtectionCache, ReleaseInfo, Tray,
        UpdateStatus, animations_enabled, any_mouse_button_down, app_has_focus, autostart_mismatch,
        check_github_release, collect_signals, create_shortcut_in, cursor, desktop_shortcut,
        dialogs, discover_installed_entries, error_message_box, icon_for, installed_apps,
        invalidate_animations_cache, invalidate_monitors, invalidate_system_dark_mode,
        key_modifiers, launch, launch_with_cursor_screen, monitor_info_for_rect, monitor_name,
        monitor_work_and_scale_at, mouse_down, pick_file, pick_file_with_filters, pick_files,
        pick_folder, protection, resolve_lnk_file, resolve_url_file, reveal_file, save_file,
        set_autostart, set_clipboard_text, shell_icon, system_locale, work_area_at,
    };

    pub fn native_window(window: &slint::Window) -> NativeWindow {
        use raw_window_handle::{HasWindowHandle, RawWindowHandle};
        use slint::winit_030::WinitWindowAccessor;
        window
            .with_winit_window(|w| {
                if let RawWindowHandle::Win32(h) = w.window_handle().ok()?.as_raw() {
                    Some(h.hwnd.get())
                } else {
                    None
                }
            })
            .flatten()
            .unwrap_or(0)
    }

    pub mod drop_target {
        use super::native_window;
        pub use raptim_core::platform::drop_target::DropEvent;

        pub struct Registration {
            _inner: raptim_core::platform::drop_target::Registration,
        }

        impl Registration {
            pub fn new(
                window: &slint::Window,
                listener: impl Fn(DropEvent) + 'static,
            ) -> windows::core::Result<Self> {
                raptim_core::platform::drop_target::Registration::new(
                    native_window(window),
                    listener,
                )
                .map(|_inner| Self { _inner })
            }
        }
    }

    pub fn set_owner(child: &slint::Window, parent: &slint::Window) {
        raptim_core::platform::set_owner(native_window(child), native_window(parent));
    }

    pub fn focus(window: &slint::Window) {
        if raptim_core::platform::focus(native_window(window)) {
            return;
        }
        use slint::winit_030::WinitWindowAccessor;
        window.with_winit_window(|w| {
            w.focus_window();
        });
    }

    /// Schedule a native WM_PAINT immediately, bypassing Slint's TimerBasedFrameThrottle
    /// (which otherwise sleeps one display refresh period before requesting a redraw).
    pub fn request_redraw_now(window: &slint::Window) -> bool {
        use slint::winit_030::WinitWindowAccessor;
        window
            .with_winit_window(|w| {
                w.request_redraw();
                true
            })
            .unwrap_or(false)
    }

    pub fn surface_size(window: &slint::Window) -> slint::PhysicalSize {
        use slint::winit_030::WinitWindowAccessor;
        let current = window.size();
        window
            .with_winit_window(|w| {
                let inner = w.inner_size();
                slint::PhysicalSize::new(
                    current.width.max(inner.width),
                    current.height.max(inner.height),
                )
            })
            .unwrap_or(current)
    }

    pub fn is_native_visible(window: &slint::Window) -> bool {
        raptim_core::platform::is_native_visible(native_window(window))
    }

    pub fn show_window(window: &slint::Window) -> Result<(), slint::PlatformError> {
        window.show()?;
        // Slint can already consider the window shown when Windows has hidden its HWND.
        raptim_core::platform::ensure_shown_no_activate(native_window(window));
        Ok(())
    }

    pub fn surface_paintable(window: &slint::Window) -> bool {
        let size = surface_size(window);
        raptim_core::platform::surface_paintable(native_window(window), (size.width, size.height))
    }

    pub fn mark_os_dirty_full(window: &slint::Window) {
        raptim_core::platform::mark_os_dirty_full(native_window(window));
    }

    pub fn clear_os_dirty(window: &slint::Window) {
        raptim_core::platform::clear_os_dirty(native_window(window));
    }

    pub fn take_os_dirty(window: &slint::Window) -> Option<OsDirty> {
        let size = surface_size(window);
        raptim_core::platform::take_os_dirty(native_window(window), (size.width, size.height))
    }

    /// Position in physical pixels on the parent's monitor, including negative origins.
    pub fn center_child(child: &slint::Window, parent: &slint::Window) {
        let size = outer_size_of(child)
            .map(|(w, h)| (w as i32, h as i32))
            .unwrap_or_else(|| {
                let s = child
                    .size()
                    .to_logical(child.scale_factor())
                    .to_physical(os_scale_factor(parent));
                (s.width as i32, s.height as i32)
            });
        if let Some((x, y)) =
            raptim_core::platform::centered_child_position(native_window(parent), size)
        {
            child.set_position(slint::PhysicalPosition::new(x, y));
        }
    }

    pub fn os_scale_factor(window: &slint::Window) -> f32 {
        use slint::winit_030::WinitWindowAccessor;
        window
            .with_winit_window(|w| w.scale_factor() as f32)
            .filter(|s| s.is_finite() && *s > 0.)
            .unwrap_or_else(|| {
                let s = window.scale_factor();
                if s.is_finite() && s > 0. { s } else { 1. }
            })
    }

    pub fn set_min_physical_size(window: &slint::Window, width: u32, height: u32) {
        use slint::winit_030::{WinitWindowAccessor, winit};
        let _ = window.with_winit_window(|w| {
            w.set_min_inner_size(Some(winit::dpi::PhysicalSize::new(
                width.max(1),
                height.max(1),
            )));
        });
    }

    pub fn set_bounds(window: &slint::Window, rect: crate::windowing::Rect) {
        if raptim_core::platform::set_bounds(native_window(window), rect) {
            return;
        }
        window.set_size(slint::PhysicalSize::new(
            rect.width.max(1) as u32,
            rect.height.max(1) as u32,
        ));
        window.set_position(slint::PhysicalPosition::new(rect.x, rect.y));
    }

    pub fn set_size_no_activate(window: &slint::Window, width: i32, height: i32) {
        if raptim_core::platform::set_size_no_activate(native_window(window), width, height) {
            return;
        }
        window.set_size(slint::PhysicalSize::new(
            width.max(1) as u32,
            height.max(1) as u32,
        ));
    }

    pub fn restore_position(window: &slint::Window) {
        raptim_core::platform::restore_position(native_window(window));
    }

    pub fn has_mouse_capture(window: &slint::Window) -> bool {
        raptim_core::platform::has_mouse_capture(native_window(window))
    }

    pub fn native_ready(window: &slint::Window) -> bool {
        raptim_core::platform::native_ready(native_window(window))
    }

    pub fn outer_size_of(window: &slint::Window) -> Option<(u32, u32)> {
        raptim_core::platform::outer_size_of(native_window(window))
    }

    pub fn show_without_activation(window: &slint::Window) -> Result<(), slint::PlatformError> {
        raptim_core::platform::with_no_activate(native_window(window), || show_window(window))
            .unwrap_or(Ok(()))
    }

    fn ensure_close_button_only(window: &slint::Window, hwnd: NativeWindow) {
        if !raptim_core::platform::claim_buttons_init(hwnd) {
            return;
        }
        use slint::winit_030::{WinitWindowAccessor, winit::window::WindowButtons};
        let already_close_only = window
            .with_winit_window(|w| w.enabled_buttons() == WindowButtons::CLOSE)
            .unwrap_or(false);
        if !already_close_only {
            window.with_winit_window(|w| {
                // 窗口隐藏到托盘/贴边即为关闭语义；最小化会让跳过任务栏的窗口无法找回。
                // winit writes GWL_STYLE and re-frames the window to apply this.
                w.set_enabled_buttons(WindowButtons::CLOSE);
            });
        }
    }

    pub fn decorate(window: &slint::Window) {
        let hwnd = native_window(window);
        if hwnd == 0 {
            return;
        }
        raptim_core::platform::ensure_custom_frame(hwnd);
        ensure_close_button_only(window, hwnd);
        let size = surface_size(window);
        raptim_core::platform::decorate(hwnd, (size.width, size.height), os_scale_factor(window));
    }

    pub fn refresh_geometry(window: &slint::Window) {
        let hwnd = native_window(window);
        if hwnd == 0 {
            return;
        }
        raptim_core::platform::ensure_custom_frame(hwnd);
        ensure_close_button_only(window, hwnd);
        let size = surface_size(window);
        raptim_core::platform::refresh_geometry(
            hwnd,
            (size.width, size.height),
            os_scale_factor(window),
        );
    }

    /// Skip the taskbar for a Slint window. Checked against the live style bits rather than
    /// remembered: winit rebuilds both style words from its own idea of the window every time
    /// it applies a style.
    pub fn skip_taskbar(window: &slint::Window) {
        use slint::winit_030::WinitWindowAccessor;
        use slint::winit_030::winit::platform::windows::WindowExtWindows;
        let hwnd = native_window(window);
        if hwnd == 0 || raptim_core::platform::is_skipping_taskbar(hwnd) {
            return;
        }
        window.with_winit_window(|w| w.set_skip_taskbar(true));
    }

    pub fn launcher_window(window: &slint::Window) {
        let hwnd = native_window(window);
        raptim_core::platform::mark_launcher_window(hwnd);
        skip_taskbar(window);
        if hwnd != 0 {
            raptim_core::platform::ensure_custom_frame(hwnd);
            ensure_close_button_only(window, hwnd);
            let size = surface_size(window);
            raptim_core::platform::launcher_window(
                hwnd,
                (size.width, size.height),
                os_scale_factor(window),
            );
        }
    }

    fn ensure_launcher(window: &slint::Window) {
        let hwnd = native_window(window);
        if hwnd != 0 && !raptim_core::platform::is_launcher_window(hwnd) {
            launcher_window(window);
        }
    }

    #[derive(Default)]
    pub struct LauncherProbe(raptim_core::platform::LauncherProbe);

    impl LauncherProbe {
        pub fn ensure(&mut self, window: &slint::Window) {
            if self.0.is_ready() {
                return;
            }
            let hwnd = native_window(window);
            if hwnd == 0 {
                return;
            }
            self.0.track(hwnd);
            if !raptim_core::platform::is_launcher_window(hwnd) {
                launcher_window(window);
            }
        }
    }

    pub fn begin_launcher_drag(window: &slint::Window, threshold_px: i32) {
        ensure_launcher(window);
        raptim_core::platform::begin_launcher_drag(native_window(window), threshold_px);
    }

    pub fn is_launcher_drag_active(window: &slint::Window) -> bool {
        raptim_core::platform::is_launcher_drag_active(native_window(window))
    }

    pub fn reanchor_launcher_drag(window: &slint::Window) {
        raptim_core::platform::reanchor_launcher_drag(native_window(window));
    }

    pub fn cancel_launcher_drag(window: &slint::Window) {
        raptim_core::platform::cancel_launcher_drag(native_window(window));
    }

    pub fn set_resize_edges(window: &slint::Window, allowed_mask: u8) {
        raptim_core::platform::set_resize_edges(native_window(window), allowed_mask);
    }

    pub fn is_sizing(window: &slint::Window) -> bool {
        raptim_core::platform::is_sizing(native_window(window))
    }

    pub fn cursor_on_resize_border(
        window: &slint::Window,
        cursor: (i32, i32),
        allowed_mask: u8,
    ) -> bool {
        raptim_core::platform::cursor_on_resize_border(native_window(window), cursor, allowed_mask)
    }

    pub fn move_to_cursor_screen(
        window: &slint::Window,
        logical_size: (f32, f32),
        min_logical: (f32, f32),
        at_cursor: bool,
    ) -> bool {
        let forced_scale = std::env::var_os("SLINT_SCALE_FACTOR")
            .is_some()
            .then(|| window.scale_factor().max(0.5));
        let Some(plan) = raptim_core::platform::plan_cursor_screen_placement(
            os_scale_factor(window),
            forced_scale,
            logical_size,
            min_logical,
            at_cursor,
        ) else {
            return false;
        };
        crate::windowing::close_popups(window);
        // Move to the cursor's monitor first so Windows associates per-monitor DPI before resizing.
        window.set_position(slint::PhysicalPosition::new(plan.x, plan.y));
        let scale_changed =
            forced_scale.is_none() && (window.scale_factor() - plan.effective_scale).abs() > 0.001;
        let size_changed = outer_size_of(window) != Some((plan.width, plan.height));
        if scale_changed {
            window.dispatch_event(slint::platform::WindowEvent::ScaleFactorChanged {
                scale_factor: plan.effective_scale,
            });
        }
        set_min_physical_size(window, plan.min_width, plan.min_height);
        if size_changed || scale_changed {
            window.set_size(slint::PhysicalSize::new(plan.width, plan.height));
            crate::windowing::sync_logical_size(
                window,
                plan.width,
                plan.height,
                plan.effective_scale,
            );
        }
        if window.position() != slint::PhysicalPosition::new(plan.x, plan.y) {
            window.set_position(slint::PhysicalPosition::new(plan.x, plan.y));
        }
        true
    }

    pub fn move_clipped(
        window: &slint::Window,
        position: (i32, i32),
        work: crate::windowing::Rect,
    ) {
        let size = window.size();
        raptim_core::platform::move_clipped(
            native_window(window),
            position,
            work,
            (size.width, size.height),
            os_scale_factor(window),
        );
    }

    pub fn finish_edge_motion(window: &slint::Window) {
        raptim_core::platform::finish_edge_motion(native_window(window));
    }

    pub fn set_collapsed_appearance(
        window: &slint::Window,
        appearance: crate::docking::CollapsedAppearance,
    ) {
        if raptim_core::platform::set_collapsed_appearance(native_window(window), appearance) {
            crate::windowing::invalidate(window);
        }
    }

    pub fn set_opacity(window: &slint::Window, opacity: f32) {
        if raptim_core::platform::set_opacity(native_window(window), opacity, window.is_visible()) {
            crate::windowing::invalidate(window);
        }
    }

    pub fn is_topmost(window: &slint::Window) -> bool {
        raptim_core::platform::is_topmost(native_window(window))
    }

    pub fn topmost(window: &slint::Window, enabled: bool) {
        raptim_core::platform::topmost(native_window(window), enabled);
    }

    pub fn apply_window_theme(window: &slint::Window, theme_mode: u8, force_redraw: bool) -> bool {
        let dark = raptim_core::platform::resolve_dark_mode(theme_mode);
        use slint::winit_030::{WinitWindowAccessor, winit::window::Theme};
        let scheme = if dark {
            i_slint_core::items::ColorScheme::Dark
        } else {
            i_slint_core::items::ColorScheme::Light
        };
        let inner = i_slint_core::window::WindowInner::from_pub(window);
        let scheme_changed = inner.context().color_scheme(None) != scheme;
        inner.context().set_color_scheme(scheme);
        let hwnd_changed =
            raptim_core::platform::apply_native_dark_mode(native_window(window), dark);
        if scheme_changed || hwnd_changed || force_redraw {
            let _ = window.with_winit_window(|w| {
                w.set_theme(Some(if dark { Theme::Dark } else { Theme::Light }));
            });
            crate::windowing::invalidate(window);
        }
        scheme_changed || hwnd_changed
    }

    pub fn geometry(
        window: &slint::Window,
    ) -> Option<(crate::windowing::Rect, crate::windowing::Rect)> {
        raptim_core::platform::geometry(native_window(window))
    }

    pub fn geometry_for_dock(
        window: &slint::Window,
        expanded: Option<crate::windowing::Rect>,
    ) -> Option<(crate::windowing::Rect, crate::windowing::Rect)> {
        raptim_core::platform::geometry_for_dock(native_window(window), expanded)
    }

    pub fn window_active(window: &slint::Window) -> bool {
        raptim_core::platform::window_active(native_window(window))
    }

    pub fn shell_context_menu(window: &slint::Window, path: &Path) -> Result<(), String> {
        raptim_core::platform::shell_context_menu(native_window(window), path)
    }

    pub fn show_menu(
        window: &slint::Window,
        items: &[crate::menus::MenuItem],
        background: slint::Color,
    ) -> Option<u32> {
        let dark = u32::from(background.red())
            + u32::from(background.green())
            + u32::from(background.blue())
            < 384;
        let os_scale = os_scale_factor(window);
        let scale = crate::windowing::menu_scale_factor(window);
        raptim_core::platform::show_menu(native_window(window), items, scale, os_scale, dark)
    }

    pub fn monitor_info_for_name(
        _window: &slint::Window,
        name: &str,
    ) -> Option<(crate::windowing::Rect, f32, String)> {
        raptim_core::platform::monitor_info_for_name(name)
    }

    pub fn restore_saved(
        window: &slint::Window,
        state: &crate::session::WindowState,
    ) -> Option<(crate::windowing::Rect, crate::windowing::Rect, f32, String)> {
        let forced_scale = std::env::var_os("SLINT_SCALE_FACTOR")
            .is_some()
            .then(|| window.scale_factor().max(0.5));
        let plan = raptim_core::platform::plan_restore_saved(state, forced_scale)?;
        set_min_physical_size(window, plan.min_width, plan.min_height);
        let width_u = plan.target_rect.width as u32;
        let height_u = plan.target_rect.height as u32;
        // Move to the destination monitor first so winit adjusts DPI and minimum-size constraints
        // before resizing across monitors with different scale factors.
        window.set_position(slint::PhysicalPosition::new(
            plan.target_rect.x,
            plan.target_rect.y,
        ));
        if forced_scale.is_none() {
            window.dispatch_event(slint::platform::WindowEvent::ScaleFactorChanged {
                scale_factor: plan.effective_scale,
            });
        }
        window.set_size(slint::PhysicalSize::new(width_u, height_u));
        if outer_size_of(window) != Some((width_u, height_u)) {
            set_bounds(window, plan.target_rect);
        } else {
            window.set_position(slint::PhysicalPosition::new(
                plan.target_rect.x,
                plan.target_rect.y,
            ));
        }
        crate::windowing::sync_logical_size(window, width_u, height_u, plan.effective_scale);
        Some((plan.target_rect, plan.work, plan.os_scale, plan.monitor))
    }
}

#[cfg(windows)]
pub use inner::*;
