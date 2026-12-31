//! Modular CPUI view router designed for parallel Wave 3 implementation:
//! - `main_view`: launcher MainWindow
//! - `editor_view`: item EditorWindow
//! - `settings_view`: SettingsWindow (with per-window damped zoom)
//! - `tools_view`: discovery, broken-item check, and path-conversion overlays

pub mod editor_view;
pub mod main_view;
pub mod settings_view;
pub mod tools_view;

use crate::shell::{self, WINDOW_MAIN, window_editor, window_settings};
use crate::state::CpuiApp;
use crate::theme;
use cpui::{Locale, Ui};
use raptim_core::{i18n, platform};

/// Synchronizes shared appearance, locale, native DWM dark mode, and per-window zoom on every
/// rendered frame before delegating to the active window's view module.
pub fn render_window(app: &mut CpuiApp, ui: &mut Ui<'_>) {
    let scale = f32::from(app.settings.text_scale_percent) / 100.0;
    if (ui.theme().text_scale - scale).abs() > 0.001 {
        ui.set_text_scale(cpui::TextScale::Fixed(scale));
    }
    let hwnd = shell::hwnd_from_ui(ui);
    if app.theme_sync_dirty {
        app.theme_sync_dirty = false;
        ui.set_appearance(theme::resolved_appearance(app.is_dark()));
        if hwnd != 0 {
            let want_anim = platform::animations_enabled();
            if (ui.theme().motion > 0.0) != want_anim {
                let (light, dark) = theme::themes_for_animations(want_anim);
                ui.set_themes(light, dark);
            }
        }
    }
    if app.locale_sync_dirty {
        app.locale_sync_dirty = false;
        ui.set_locale(if i18n::is_en() {
            Locale::en()
        } else {
            Locale::zh_cn()
        });
    }

    let window = ui.window();
    let dark_slot = if window == WINDOW_MAIN {
        Some(0)
    } else if window == window_settings() {
        Some(1)
    } else if window == window_editor() {
        Some(2)
    } else {
        None
    };
    let dark = ui.theme().is_dark();
    if hwnd != 0 && app.should_sync_native_dark_mode(dark_slot, hwnd, dark) {
        platform::apply_native_dark_mode(hwnd, dark);
    }

    if window == WINDOW_MAIN {
        if (ui.zoom() - app.main_target_zoom).abs() > 0.001 {
            ui.set_zoom(app.main_target_zoom);
        }
        main_view::render(app, ui);
    } else if window == window_settings() {
        // SettingsWindow keeps its own 0.80 damped zoom override independent of shared zoom.
        if ui
            .window_zoom()
            .is_none_or(|z| (z - app.settings_window.target_zoom).abs() > 0.001)
        {
            ui.set_window_zoom(Some(app.settings_window.target_zoom));
        }
        settings_view::render(app, ui);
    } else if window == window_editor() {
        // EditorWindow inherits shared zoom (`window_zoom == None`).
        if ui.window_zoom().is_some() {
            ui.set_window_zoom(None);
        }
        editor_view::render(app, ui);
    } else {
        tools_view::render_fallback_window(app, ui);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use cpui::{App, Context, Offscreen};

    #[test]
    fn render_window_syncs_resolved_appearance_across_theme_modes() {
        struct RouterHarness {
            app: CpuiApp,
            observed_dark: bool,
        }

        impl App for RouterHarness {
            fn ui(&mut self, ui: &mut Ui<'_>) {
                render_window(&mut self.app, ui);
                self.observed_dark = ui.theme().is_dark();
            }
        }

        let dir = tempfile::tempdir().unwrap();
        let mut app =
            CpuiApp::new_headless_for_preview(dir.path().to_path_buf(), false, false).unwrap();
        app.settings.theme_mode = 0;
        let system_dark = platform::resolve_dark_mode(0);
        let (mut light, mut dark) = theme::themes();
        // Disable fade animation in this unit test so resolved polarity applies immediately.
        light.motion = 0.0;
        dark.motion = 0.0;
        let mut ctx = Context::new(light);
        ctx.set_themes(light, dark);
        let mut renderer = Offscreen::new(396.0, 420.0, 1.0).unwrap();
        let mut harness = RouterHarness {
            app,
            observed_dark: false,
        };

        // mode 0 (Auto) -> resolved system polarity
        harness.app.theme_sync_dirty = true;
        ctx.frame(&mut renderer, &mut harness);
        ctx.frame(&mut renderer, &mut harness);
        assert_eq!(ctx.appearance(), theme::resolved_appearance(system_dark));
        assert_eq!(harness.observed_dark, system_dark);

        // mode 1 (Light)
        harness.app.settings.theme_mode = 1;
        harness.app.theme_sync_dirty = true;
        ctx.frame(&mut renderer, &mut harness);
        ctx.frame(&mut renderer, &mut harness);
        assert_eq!(ctx.appearance(), cpui::Appearance::Light);
        assert!(!harness.observed_dark);

        // mode 2 (Dark)
        harness.app.settings.theme_mode = 2;
        harness.app.theme_sync_dirty = true;
        ctx.frame(&mut renderer, &mut harness);
        ctx.frame(&mut renderer, &mut harness);
        assert_eq!(ctx.appearance(), cpui::Appearance::Dark);
        assert!(harness.observed_dark);

        // mode 0 (Auto) again -> follows resolved system polarity
        harness.app.settings.theme_mode = 0;
        harness.app.theme_sync_dirty = true;
        ctx.frame(&mut renderer, &mut harness);
        ctx.frame(&mut renderer, &mut harness);
        assert_eq!(ctx.appearance(), theme::resolved_appearance(system_dark));
        assert_eq!(harness.observed_dark, system_dark);
    }
}
