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
    if app.theme_sync_dirty {
        app.theme_sync_dirty = false;
        ui.set_appearance(theme::appearance_for_theme_mode(app.settings.theme_mode));
    }
    if app.locale_sync_dirty {
        app.locale_sync_dirty = false;
        ui.set_locale(if i18n::is_en() {
            Locale::en()
        } else {
            Locale::zh_cn()
        });
    }

    let hwnd = shell::hwnd_from_ui(ui);
    if hwnd != 0 {
        platform::apply_native_dark_mode(hwnd, ui.theme().is_dark());
    }

    let window = ui.window();
    if window == WINDOW_MAIN {
        if (ui.zoom() - app.main_target_zoom).abs() > 0.001 {
            ui.set_zoom(app.main_target_zoom);
        }
        main_view::render(app, ui);
    } else if window == window_settings() {
        // SettingsWindow keeps its own 0.80 damped zoom override independent of shared zoom.
        if ui
            .window_zoom()
            .is_none_or(|z| (z - app.settings_target_zoom).abs() > 0.001)
        {
            ui.set_window_zoom(Some(app.settings_target_zoom));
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
