//! SettingsWindow view shell, header tabs, shared Fluent controls, and `SettingsState`.
//!
//! Submodules:
//! - [`general`]: Tab 0 (Appearance, Launch & System, Search & Mouse)
//! - [`summon_window`]: Tab 1 (Keyboard Summon, Mouse Summon, Summon Position & Edge Docking, Window & Pin)
//! - [`dnd`]: Tab 2 (Protection Policy, Strict Protected Apps)
//! - [`data_about`]: Tab 3 (Data & Backup, About, Update Progress Card, Restore & Legal Modals)
//! - [`logic`]: pure business helpers, shortcut capture, backup/restore, and in-place updater bridge

mod data_about;
mod dnd;
mod general;
mod logic;
mod summon_window;

use crate::shell;
use crate::state::{AppEvent, CpuiApp, UiCommand};
use crate::theme::FluentPalette;
use crate::ui_helpers;
use cpui::{Color, CursorIcon, IconName, Key, Scrollbar, Shortcut, Sizing, Ui};
use logic::{CaptureAction, SAVED_INDICATOR_DURATION, SettingErrorTarget};
pub(crate) use logic::{open_backup_dialog, open_restore_dialog};
use raptim_core::{
    i18n,
    model::{DEFAULT_UI_SCALE_PERCENT, Settings},
    platform,
};
use std::{
    sync::{Arc, atomic::AtomicBool},
    time::Instant,
};

/// Crisp Fluent control border visible on both light (`#DDDDDD`) and dark (`#484848` over `#3A3A3A`).
#[inline]
fn control_border(ui: &Ui<'_>, palette: &FluentPalette) -> Color {
    if palette.dark {
        ui.theme().border
    } else {
        palette.stroke
    }
}

/// Transient state machine for direct-connection in-place updates.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum UpdateInstallPhase {
    #[default]
    Idle,
    DownloadingChecksums,
    DownloadingPackage {
        downloaded: u64,
        total: Option<u64>,
    },
    Verifying,
    Extracting,
    SelfChecking,
    BackingUp,
    Restarting,
}

impl UpdateInstallPhase {
    pub fn can_cancel(self) -> bool {
        !matches!(self, Self::Idle | Self::BackingUp | Self::Restarting)
    }

    pub fn progress_ratio(self) -> f32 {
        match self {
            Self::Idle => 0.0,
            Self::DownloadingChecksums => 0.08,
            Self::DownloadingPackage { downloaded, total } => match total {
                Some(t) if t > 0 => {
                    0.10 + 0.72 * ((downloaded as f32) / (t as f32)).clamp(0.0, 1.0)
                }
                _ => 0.38,
            },
            Self::Verifying => 0.85,
            Self::Extracting => 0.90,
            Self::SelfChecking => 0.95,
            Self::BackingUp => 0.98,
            Self::Restarting => 1.0,
        }
    }
}

/// Settings child window state (owned by `views/settings_view.rs`).
#[derive(Default)]
pub struct SettingsState {
    pub open: bool,
    pub page: i32,
    pub(crate) status: String,
    pub(crate) recording_hotkey: bool,
    pub(crate) recording_pin_shortcut: bool,
    pub(crate) restore_confirm: bool,
    pub(crate) legal_open: bool,
    pub(crate) checking_update: bool,
    pub(crate) update_version: String,
    pub(crate) update_release_url: Option<String>,
    pub(crate) update_release: Option<platform::ReleaseInfo>,
    pub(crate) update_install: UpdateInstallPhase,

    // Extended M4 internal state (all `Default`-initialized).
    pub(crate) active_hwnd: isize,
    pub(crate) saved_until: Option<Instant>,
    pub(crate) hotkey_error: String,
    pub(crate) pin_shortcut_error: String,
    pub(crate) protected_input: String,
    pub(crate) protected_error: String,
    pub(crate) autostart_warning: String,
    pub(crate) has_error_log: bool,
    pub(crate) ui_scale_draft: Option<u16>,
    pub(crate) strip_width_draft: Option<u32>,
    pub(crate) hover_delay_draft: Option<u32>,
    pub(crate) edge_reveal_delay_draft: Option<u32>,
    pub(crate) edge_collapse_delay_draft: Option<u32>,
    pub(crate) legal_tab: i32,
    pub(crate) legal_show_raw_notices: bool,
    pub(crate) legal_license_lines: Vec<&'static str>,
    pub(crate) legal_notices_lines: Vec<&'static str>,
    pub(crate) update_check_generation: u64,
    pub(crate) update_install_generation: u64,
    pub(crate) update_cancel: Option<Arc<AtomicBool>>,
    pub(crate) update_notice_expires: Option<Instant>,
    pub(crate) last_locale_en: Option<bool>,
    pub(crate) was_composing: bool,
}

impl SettingsState {
    pub fn is_updating(&self) -> bool {
        self.update_install != UpdateInstallPhase::Idle
    }

    /// Seeds preview locale so `settings_view::render` skips registry autostart probing offscreen.
    #[inline(never)]
    pub fn set_preview_locale(&mut self, en: bool) {
        self.last_locale_en = Some(en);
    }

    /// Displays the transient "Saved" header badge for headless offscreen previews.
    #[inline(never)]
    pub fn show_preview_saved(&mut self) {
        self.mark_saved();
    }

    /// Opens the in-window Apache-2.0 / Third-party legal modal (`0 = License`, `1 = Notices`).
    #[inline(never)]
    pub fn open_preview_legal(&mut self, tab: i32) {
        self.open_legal(tab);
    }

    pub(crate) fn clear_slider_drafts(&mut self) {
        self.ui_scale_draft = None;
        self.strip_width_draft = None;
        self.hover_delay_draft = None;
        self.edge_reveal_delay_draft = None;
        self.edge_collapse_delay_draft = None;
    }

    pub(crate) fn mark_saved(&mut self) {
        self.saved_until = Some(Instant::now() + SAVED_INDICATOR_DURATION);
    }

    pub(crate) fn open_legal(&mut self, tab: i32) {
        let tab = tab.clamp(0, 1);
        self.legal_tab = tab;
        self.legal_open = true;
        if tab == 0 && self.legal_license_lines.is_empty() {
            self.legal_license_lines = logic::license_text().lines().collect();
        } else if tab == 1 && self.legal_notices_lines.is_empty() {
            self.legal_notices_lines = logic::third_party_notices_text().lines().collect();
        }
    }

    pub(crate) fn close_legal(&mut self) {
        self.legal_open = false;
        self.status.clear();
        self.legal_show_raw_notices = false;
        self.legal_license_lines.clear();
        self.legal_license_lines.shrink_to_fit();
        self.legal_notices_lines.clear();
        self.legal_notices_lines.shrink_to_fit();
    }

    pub(crate) fn has_inline_error(&self) -> bool {
        !self.status.is_empty()
            || !self.hotkey_error.is_empty()
            || !self.pin_shortcut_error.is_empty()
            || !self.protected_error.is_empty()
    }
}

pub(super) fn commit(
    app: &mut CpuiApp,
    draft: Settings,
    error_target: SettingErrorTarget,
    force_hotkey_retry: bool,
) {
    app.defer_control(move |app, ctrl| {
        logic::commit_settings(app, ctrl, draft, error_target, force_hotkey_retry);
    });
}

fn request_close_settings(app: &mut CpuiApp) {
    if app.settings_state.is_updating() {
        app.settings_state.status = i18n::t(
            "正在下载或应用更新，请等待完成或先取消",
            "Update in progress; wait or cancel first",
        )
        .into();
        return;
    }
    logic::stop_recording(app);
    logic::dismiss_update_notice(app, true);
    app.settings_state.close_legal();
    logic::cancel_restore(app);
    app.settings_state.hotkey_error.clear();
    app.settings_state.pin_shortcut_error.clear();
    app.settings_state.protected_error.clear();
    app.settings_state.saved_until = None;
    app.settings_state.clear_slider_drafts();
    app.settings_state.was_composing = false;
    app.events
        .send(AppEvent::UiCommand(UiCommand::CloseSettings));
}

fn sync_window_session(app: &mut CpuiApp, ui: &mut Ui<'_>) {
    let hwnd = shell::hwnd_from_ui(ui);
    let en = i18n::is_en();

    if hwnd != 0 && hwnd != app.settings_state.active_hwnd {
        app.settings_state.active_hwnd = hwnd;
        app.settings_state.page = app.settings_state.page.clamp(0, 3);
        app.settings_state.hotkey_error.clear();
        app.settings_state.pin_shortcut_error.clear();
        app.settings_state.protected_error.clear();
        app.settings_state.protected_input.clear();
        app.settings_state.saved_until = None;
        app.settings_state.clear_slider_drafts();
        app.settings_state.was_composing = false;
        app.settings_state.close_legal();
        logic::dismiss_update_notice(app, true);
        logic::refresh_autostart_warning(app);
        logic::refresh_error_log_flag(app);
        ui.set_title(i18n::t("设置 · Raptim", "Settings · Raptim"));
        app.settings_state.last_locale_en = Some(en);
    } else if app.settings_state.last_locale_en != Some(en) {
        app.settings_state.last_locale_en = Some(en);
        ui.set_title(i18n::t("设置 · Raptim", "Settings · Raptim"));
        logic::refresh_autostart_warning(app);
    }

    // Drive transient "Saved" badge expiration cleanly without polling.
    if let Some(until) = app.settings_state.saved_until {
        let now = Instant::now();
        if now >= until {
            app.settings_state.saved_until = None;
        } else {
            ui.request_repaint_after(until.saturating_duration_since(now));
        }
    }

    // Drive 30s update banner auto-dismissal cleanly without polling.
    if !app.settings_state.is_updating()
        && let Some(expires) = app.settings_state.update_notice_expires
    {
        let now = Instant::now();
        if now >= expires {
            logic::dismiss_update_notice(app, false);
        } else {
            ui.request_repaint_after(expires.saturating_duration_since(now));
        }
    }
}

fn handle_pre_render_keyboard(app: &mut CpuiApp, ui: &mut Ui<'_>, composing_blocked: bool) {
    if composing_blocked {
        return;
    }

    if app.settings_state.recording_hotkey || app.settings_state.recording_pin_shortcut {
        let modal_open = app.settings_state.restore_confirm || app.settings_state.legal_open;
        let disabled = (app.settings_state.recording_hotkey && !app.settings.hotkey_enabled)
            || (app.settings_state.recording_pin_shortcut && !app.settings.pin_shortcut_enabled);
        if modal_open || disabled {
            logic::stop_recording(app);
            return;
        }
        ui.clear_focus();
        let is_pin = app.settings_state.recording_pin_shortcut;
        if let Some(&sc) = ui.input().shortcuts.first() {
            let native_mods = platform::key_modifiers();
            match logic::capture_shortcut(sc, native_mods) {
                CaptureAction::Cancel => {
                    logic::stop_recording(app);
                    let _ = ui.take_key(Key::Escape);
                }
                CaptureAction::Captured(raw) => {
                    if let cpui::KeyCode::Named(key) = sc.key {
                        let _ = ui.take_key(key);
                    }
                    logic::apply_captured_shortcut(app, raw, is_pin);
                }
                CaptureAction::Ignore => {}
            }
        }
        return;
    }

    if !app.settings_state.legal_open && !app.settings_state.restore_confirm {
        if ui.shortcut_pressed(Shortcut::command('='))
            || ui.shortcut_pressed(Shortcut::command('+'))
        {
            app.settings_state.ui_scale_draft = None;
            app.events
                .send(AppEvent::UiCommand(UiCommand::StepUiScale(1)));
        } else if ui.shortcut_pressed(Shortcut::command('-')) {
            app.settings_state.ui_scale_draft = None;
            app.events
                .send(AppEvent::UiCommand(UiCommand::StepUiScale(-1)));
        } else if ui.shortcut_pressed(Shortcut::command('0')) {
            app.settings_state.ui_scale_draft = None;
            app.events
                .send(AppEvent::UiCommand(UiCommand::StepUiScale(0)));
        }
    }
}

#[inline(never)]
pub fn render(app: &mut CpuiApp, ui: &mut Ui<'_>) {
    sync_window_session(app, ui);

    let dark = ui.theme().is_dark();
    let palette = FluentPalette::for_mode(dark, ui.zoom());

    let composing = !ui.input().preedit.is_empty();
    let composing_blocked = composing
        || (app.settings_state.was_composing
            && (!ui.input().text.is_empty()
                || ui.input().ime_committed
                || ui.input().keys.contains(&Key::Escape)));
    let was_recording =
        app.settings_state.recording_hotkey || app.settings_state.recording_pin_shortcut;

    handle_pre_render_keyboard(app, ui, composing_blocked);

    let modal_open = app.settings_state.restore_confirm || app.settings_state.legal_open;
    let mut widget_ime_active = false;

    ui.stack()
        .fill()
        .bg(palette.navigation)
        .border(palette.hairline, palette.stroke)
        .children(|ui| {
            ui.column().fill().disabled(modal_open).children(|ui| {
                render_header(app, ui, &palette);

                let page = app.settings_state.page.clamp(0, 3);
                ui.key(("settings_page", page), |ui| {
                    ui.scroll()
                        .fill()
                        .mr(5)
                        .pl(14)
                        .pr(0)
                        .pt(6)
                        .pb(14)
                        .gap(12)
                        .scrollbar(Scrollbar::Auto)
                        .scrollbar_gutter()
                        .children(|ui| match page {
                            0 => general::render_general_tab(app, ui, &palette),
                            1 => summon_window::render_summon_window_tab(app, ui, &palette),
                            2 => {
                                widget_ime_active =
                                    dnd::render_dnd_tab(app, ui, &palette, composing_blocked);
                            }
                            _ => data_about::render_data_about_tab(app, ui, &palette),
                        });
                });
            });

            let overlay_motion = crate::theme::motion_overlay();
            let modal_t = ui.animate_enter("settings_modal", modal_open, overlay_motion);
            let toast_visible = !app.settings_state.status.is_empty()
                && (!app.settings_state.restore_confirm || app.settings_state.legal_open);
            let toast_t = ui.animate_enter("settings_toast", toast_visible, overlay_motion);

            if !app.settings_state.status.is_empty()
                && !app.settings_state.restore_confirm
                && !app.settings_state.legal_open
            {
                data_about::render_status_toast(app, ui, &palette, toast_t);
            }

            if app.settings_state.restore_confirm {
                data_about::render_restore_confirm_modal(app, ui, &palette, modal_t);
            }

            if app.settings_state.legal_open {
                data_about::render_legal_modal(app, ui, &palette, modal_t);
                if !app.settings_state.status.is_empty() {
                    data_about::render_status_toast(app, ui, &palette, toast_t);
                }
            }
        });

    // Handle top-level Escape AFTER rendering tabs & modals so nested overlays consume Escape first.
    if !was_recording
        && !composing_blocked
        && !app.settings_state.recording_hotkey
        && !app.settings_state.recording_pin_shortcut
        && ui.key_pressed(Key::Escape)
    {
        let _ = ui.take_key(Key::Escape);
        if app.settings_state.legal_open {
            app.settings_state.close_legal();
        } else if app.settings_state.restore_confirm {
            logic::cancel_restore(app);
        } else {
            request_close_settings(app);
        }
    }

    let now_recording =
        app.settings_state.recording_hotkey || app.settings_state.recording_pin_shortcut;
    if was_recording || now_recording {
        crate::shell::set_recording_shortcut(crate::shell::hwnd_from_ui(ui), now_recording);
    }

    app.settings_state.was_composing = composing || widget_ime_active;
}

#[inline(never)]
fn header_tab_pill(
    ui: &mut Ui<'_>,
    palette: &FluentPalette,
    label: &str,
    tooltip: &str,
    width: f32,
    active: bool,
) -> (bool, i32, cpui::Response) {
    let resp = ui.stack().w(width).h(26).children(|ui| {
        let resp = ui
            .canvas(width, 26)
            .focusable()
            .keys(&[Key::Enter, Key::Space, Key::Left, Key::Right])
            .rounded(5)
            .aria_role(cpui::accesskit::Role::Tab)
            .aria_label(label)
            .paint(|_| {});
        let bg = if active {
            ui_helpers::transparent()
        } else if resp.hovered() {
            palette.surface
        } else {
            ui_helpers::transparent()
        };
        let pill = ui.row().fill().px(4).center().rounded(5).bg(bg);
        pill.children(|ui| {
            let mut txt = ui
                .text(label)
                .text_size(12)
                .text_color(if active {
                    palette.foreground
                } else {
                    palette.muted
                })
                .truncate();
            if active {
                txt = txt.font_semibold();
            }
            drop(txt);
        });
        resp
    });
    if resp.hovered() {
        ui.set_cursor(CursorIcon::Pointer);
    }
    if !tooltip.is_empty() {
        ui.tooltip(&resp, tooltip);
    }
    let mut step = 0;
    let mut activated = resp.clicked();
    if resp.focused() {
        if ui.take_key(Key::Enter) || ui.take_key(Key::Space) {
            activated = true;
        } else if ui.take_key(Key::Left) {
            step = -1;
        } else if ui.take_key(Key::Right) {
            step = 1;
        }
    }
    (activated, step, resp)
}

#[inline(never)]
fn render_header(app: &mut CpuiApp, ui: &mut Ui<'_>, palette: &FluentPalette) {
    let current_page = app.settings_state.page.clamp(0, 3);
    let mut next_page = current_page;
    let saved_visible =
        app.settings_state.saved_until.is_some() && !app.settings_state.has_inline_error();
    let en = i18n::is_en();
    let tabs: [(i32, &str, &str, f32); 4] = if en {
        [
            (0, "General", "General", 64.0),
            (1, "Window", "Summon & Window", 66.0),
            (2, "DND", "Do Not Disturb", 48.0),
            (3, "Data & About", "Data & About", 94.0),
        ]
    } else {
        [
            (0, "常规", "常规", 52.0),
            (1, "呼出与窗口", "呼出与窗口", 86.0),
            (2, "勿扰", "游戏勿扰", 52.0),
            (3, "数据与关于", "数据与关于", 86.0),
        ]
    };

    ui.row()
        .w_fill()
        .h(46)
        .pl(14)
        .pr(14)
        .pt(8)
        .pb(6)
        .gap(8)
        .items_center()
        .bg(palette.navigation)
        .children(|ui| {
            let target_x: f32 = tabs[..current_page as usize]
                .iter()
                .map(|t| t.3 + 2.0)
                .sum();
            let target_w = tabs[current_page as usize].3;
            let border_col = control_border(ui, palette);
            let prev_en = ui.local("settings_tabs_en", || en);
            ui.row()
                .h(30)
                .p(2)
                .items_center()
                .bg(palette.hover)
                .border(palette.hairline, palette.subtle_stroke)
                .rounded(7)
                .children(|ui| {
                    if prev_en != en {
                        ui.snap_length("settings_tab_x", target_x);
                        ui.snap_length("settings_tab_w", target_w);
                    }
                    let slide = crate::theme::motion_nav_slide();
                    let anim_x = ui.animate_length_with("settings_tab_x", target_x, slide);
                    let anim_w = ui.animate_length_with("settings_tab_w", target_w, slide);
                    ui.stack().h(26).children(|ui| {
                        ui.row()
                            .absolute()
                            .left(anim_x)
                            .top(0)
                            .w(anim_w)
                            .h(26)
                            .rounded(5)
                            .bg(palette.control_bg)
                            .border(palette.hairline, border_col);
                        ui.row().h(26).gap(2).items_center().children(|ui| {
                            for &(idx, label, tip, width) in &tabs {
                                let (activated, step, _) = header_tab_pill(
                                    ui,
                                    palette,
                                    label,
                                    tip,
                                    width,
                                    idx == current_page,
                                );
                                if activated {
                                    next_page = idx;
                                } else if step != 0 {
                                    next_page = (current_page + step + 4) % 4;
                                }
                            }
                        });
                    });
                });
            ui.local_mut("settings_tabs_en", || en, |v| *v = en);

            // Draggable titlebar spacer + transient "Saved" indicator.
            ui.row()
                .w(Sizing::FILL)
                .h(30)
                .pr(2)
                .gap(3)
                .justify_end()
                .items_center()
                .drag_window()
                .children(|ui| {
                    if saved_visible {
                        ui.icon(IconName::Check).size(13).text_color(palette.accent);
                        ui.text(i18n::t("已保存", "Saved"))
                            .text_size(11.5)
                            .text_color(palette.muted);
                    }
                });

            let close = i18n::t("关闭", "Close");
            if ui_helpers::chrome_icon_button(
                ui,
                palette,
                IconName::Close,
                close,
                false,
                true,
                true,
            )
            .clicked()
            {
                request_close_settings(app);
            }
        });

    if next_page != current_page {
        if next_page != 3
            && !app.settings_state.is_updating()
            && (app.settings_state.checking_update || !app.settings_state.update_version.is_empty())
        {
            logic::dismiss_update_notice(app, true);
        }
        logic::stop_recording(app);
        app.settings_state.clear_slider_drafts();
        if next_page == 0 {
            logic::refresh_autostart_warning(app);
        } else if next_page == 3 {
            logic::refresh_error_log_flag(app);
        }
        app.settings_state.page = next_page;
    }
}

// =============================================================================
// Shared Fluent Card & Row Building Blocks
// =============================================================================

pub(super) fn settings_card(
    ui: &mut Ui<'_>,
    palette: &FluentPalette,
    title: &str,
    meta: Option<&str>,
    body: impl FnOnce(&mut Ui<'_>),
) {
    let mut body = Some(body);
    ui_helpers::section_card(ui, palette, title, meta, 0.0, 0.0, &mut |ui| {
        if let Some(body) = body.take() {
            body(ui);
        }
    });
}

pub(super) fn card_divider(ui: &mut Ui<'_>, palette: &FluentPalette) {
    ui_helpers::card_divider(ui, palette);
}

fn setting_row(
    ui: &mut Ui<'_>,
    palette: &FluentPalette,
    label: &str,
    description: Option<&str>,
    divider: bool,
    control: impl FnOnce(&mut Ui<'_>),
) {
    let mut control = Some(control);
    ui_helpers::setting_row(ui, palette, label, description, divider, &mut |ui| {
        if let Some(control) = control.take() {
            control(ui);
        }
    });
}

pub(super) fn setting_row_210(
    ui: &mut Ui<'_>,
    palette: &FluentPalette,
    label: &str,
    description: Option<&str>,
    divider: bool,
    control: impl FnOnce(&mut Ui<'_>),
) {
    let mut control = Some(control);
    ui_helpers::setting_row_210(ui, palette, label, description, divider, &mut |ui| {
        if let Some(control) = control.take() {
            control(ui);
        }
    });
}

/// Compact `26x28` Fluent stepper button (`−` / `+`) matching `ui/chrome.slint`'s `StepperButton`.
#[inline(never)]
pub(super) fn stepper_button(
    ui: &mut Ui<'_>,
    palette: &FluentPalette,
    symbol: &str,
    tooltip: &str,
    enabled: bool,
) -> bool {
    let border_col = control_border(ui, palette);
    ui.row().disabled(!enabled).children(|ui| {
        let resp = ui.stack().w(26).h(28).children(|ui| {
            let resp = ui
                .canvas(26, 28)
                .focusable()
                .keys(&[Key::Enter, Key::Space])
                .rounded(palette.radius_sm)
                .aria_role(cpui::accesskit::Role::Button)
                .aria_label(tooltip)
                .paint(|_| {});
            let hovered = enabled && resp.hovered();
            let pressed = enabled && resp.pressed();
            let bg = if !enabled {
                palette.navigation
            } else if pressed {
                palette.selection
            } else if hovered {
                palette.navigation
            } else {
                palette.control_bg
            };
            let stroke = if enabled && resp.focus_visible() {
                palette.accent
            } else if enabled {
                border_col
            } else {
                palette.subtle_stroke
            };
            ui.row()
                .fill()
                .center()
                .bg(bg)
                .border(1, stroke)
                .rounded(palette.radius_sm)
                .children(|ui| {
                    ui.text(symbol).text_size(13).text_color(if enabled {
                        palette.foreground
                    } else {
                        palette.muted
                    });
                });
            resp
        });
        if enabled && resp.hovered() {
            ui.set_cursor(CursorIcon::Pointer);
        }
        if !tooltip.is_empty() {
            ui.tooltip(&resp, tooltip);
        }
        enabled && resp.clicked()
    })
}

/// `48x28` UI scale percentage box matching `ui/app.slint` (navigation bg + hairline/stroke border;
/// accent semibold text and click-to-reset when `!= 100%`, never a solid blue primary button).
#[inline(never)]
pub(super) fn scale_percent_box(
    ui: &mut Ui<'_>,
    palette: &FluentPalette,
    shown_scale: u16,
    applied_scale: u16,
) -> bool {
    let can_reset = applied_scale != DEFAULT_UI_SCALE_PERCENT;
    let accent_text = shown_scale != DEFAULT_UI_SCALE_PERCENT;
    let pct_text = format!("{shown_scale}%");
    let tooltip = if can_reset {
        i18n::t("点击重置为 100%", "Click to reset to 100%")
    } else {
        i18n::t("100% 默认 · Ctrl+0 重置", "100% Default · Ctrl+0 to reset")
    };
    let aria = i18n::t("重置界面大小为 100%", "Reset UI size to 100%");
    let rest_border = if can_reset {
        control_border(ui, palette)
    } else {
        palette.subtle_stroke
    };
    let resp = ui.stack().w(48).h(28).children(|ui| {
        let mut canvas = ui
            .canvas(48, 28)
            .rounded(palette.radius_sm)
            .aria_role(cpui::accesskit::Role::Button)
            .aria_label(aria)
            .aria_value(&pct_text);
        if can_reset {
            canvas = canvas.focusable().keys(&[Key::Enter, Key::Space]);
        }
        let resp = canvas.paint(|_| {});
        let bg = if can_reset && resp.hovered() {
            palette.hover
        } else {
            palette.navigation
        };
        let border = if can_reset && resp.focus_visible() {
            palette.accent
        } else {
            rest_border
        };
        ui.row()
            .fill()
            .center()
            .bg(bg)
            .border(1, border)
            .rounded(palette.radius_sm)
            .children(|ui| {
                let mut txt = ui
                    .text(&pct_text)
                    .text_size(12)
                    .tabular_nums(true)
                    .text_color(if accent_text {
                        palette.accent
                    } else {
                        palette.foreground
                    });
                if accent_text {
                    txt = txt.font_semibold();
                }
                drop(txt);
            });
        resp
    });
    ui.tooltip(&resp, tooltip);
    if can_reset && resp.hovered() {
        ui.set_cursor(CursorIcon::Pointer);
    }
    can_reset && resp.clicked()
}

/// `48x28` integer value box for edge strip width (`1..=12`, no `"px"` suffix).
#[inline(never)]
pub(super) fn strip_width_value_box(
    ui: &mut Ui<'_>,
    palette: &FluentPalette,
    value: u32,
    enabled: bool,
) {
    let text = format!("{value}");
    let border_col = if enabled {
        control_border(ui, palette)
    } else {
        palette.subtle_stroke
    };
    let (_, resp) = ui
        .row()
        .w(48)
        .h(28)
        .center()
        .bg(if enabled {
            palette.control_bg
        } else {
            palette.navigation
        })
        .border(1, border_col)
        .rounded(palette.radius_sm)
        .children_with_response(|ui| {
            ui.text(&text)
                .text_size(12.5)
                .tabular_nums(true)
                .text_color(if enabled {
                    palette.foreground
                } else {
                    palette.muted
                });
        });
    ui.tooltip(&resp, i18n::t("1–12 个物理像素", "1–12 physical pixels"));
}

pub(super) struct DelaySliderSpec<'a> {
    pub label: &'a str,
    pub description: Option<&'a str>,
    pub min: u32,
    pub max: u32,
    pub step: u32,
    pub default: u32,
    pub dec_tooltip: &'a str,
    pub inc_tooltip: &'a str,
    pub enabled: bool,
    pub divider: bool,
}

/// `56x28` millisecond delay value box with click/keyboard reset to default when non-default.
#[allow(clippy::too_many_arguments)]
#[inline(never)]
fn delay_ms_value_box(
    ui: &mut Ui<'_>,
    palette: &FluentPalette,
    shown: u32,
    applied: u32,
    min: u32,
    max: u32,
    default: u32,
    enabled: bool,
) -> bool {
    let can_reset = enabled && applied != default;
    let accent_text = enabled && shown != default;
    let text = format!("{shown} ms");
    let tooltip = if can_reset {
        if i18n::is_en() {
            format!("Click to reset to {default} ms")
        } else {
            format!("点击重置为 {default} ms")
        }
    } else if i18n::is_en() {
        format!("{min}–{max} ms (Default {default} ms)")
    } else {
        format!("{min}–{max} ms（默认 {default} ms）")
    };
    let aria = if i18n::is_en() {
        format!("Reset delay to {default} ms")
    } else {
        format!("重置延迟为 {default} ms")
    };
    let rest_border = if can_reset {
        control_border(ui, palette)
    } else {
        palette.subtle_stroke
    };
    let resp = ui.stack().w(56).h(28).children(|ui| {
        let mut canvas = ui
            .canvas(56, 28)
            .rounded(palette.radius_sm)
            .aria_role(cpui::accesskit::Role::Button)
            .aria_label(&aria)
            .aria_value(&text);
        if can_reset {
            canvas = canvas.focusable().keys(&[Key::Enter, Key::Space]);
        }
        let resp = canvas.paint(|_| {});
        let bg = if can_reset && resp.hovered() {
            palette.hover
        } else {
            palette.navigation
        };
        let border = if can_reset && resp.focus_visible() {
            palette.accent
        } else {
            rest_border
        };
        ui.row()
            .fill()
            .center()
            .bg(bg)
            .border(1, border)
            .rounded(palette.radius_sm)
            .children(|ui| {
                let mut txt =
                    ui.text(&text)
                        .text_size(12)
                        .tabular_nums(true)
                        .text_color(if !enabled {
                            palette.muted
                        } else if accent_text {
                            palette.accent
                        } else {
                            palette.foreground
                        });
                if accent_text {
                    txt = txt.font_semibold();
                }
                drop(txt);
            });
        resp
    });
    ui.tooltip(&resp, &tooltip);
    if can_reset && resp.hovered() {
        ui.set_cursor(CursorIcon::Pointer);
    }
    can_reset && resp.clicked()
}

/// Non-generic `210px` millisecond delay row (`88px` slider + `6px` gap + `116px` stepper group).
#[inline(never)]
pub(super) fn delay_slider_row(
    ui: &mut Ui<'_>,
    palette: &FluentPalette,
    spec: DelaySliderSpec<'_>,
    applied: u32,
    draft_slot: &mut Option<u32>,
) -> Option<u32> {
    let applied_clamped = applied.clamp(spec.min, spec.max);
    let mut draft_val = draft_slot
        .unwrap_or(applied_clamped)
        .clamp(spec.min, spec.max);
    let mut committed = None;

    setting_row_210(
        ui,
        palette,
        spec.label,
        spec.description,
        spec.divider,
        |ui| {
            let resp = ui
                .slider(&mut draft_val, spec.min..=spec.max)
                .step(spec.step)
                .w(88)
                .min_h(28)
                .aria_label(spec.label)
                .disabled(!spec.enabled)
                .response();
            if spec.enabled && resp.pressed() {
                *draft_slot = Some(draft_val);
            }
            if spec.enabled && (resp.released() || (resp.changed() && !resp.pressed())) {
                *draft_slot = None;
                if draft_val != applied_clamped {
                    committed = Some(draft_val);
                }
            } else if !spec.enabled || !resp.pressed() {
                *draft_slot = None;
            }

            let shown = draft_slot.unwrap_or(applied_clamped);
            ui.row().w(116).h(28).gap(4).items_center().children(|ui| {
                if stepper_button(
                    ui,
                    palette,
                    "−",
                    spec.dec_tooltip,
                    spec.enabled && applied_clamped > spec.min,
                ) {
                    *draft_slot = None;
                    committed = Some(logic::step_delay_ms(
                        applied_clamped,
                        -1,
                        spec.min,
                        spec.max,
                        spec.step,
                        spec.default,
                    ));
                }

                if delay_ms_value_box(
                    ui,
                    palette,
                    shown,
                    applied_clamped,
                    spec.min,
                    spec.max,
                    spec.default,
                    spec.enabled,
                ) {
                    *draft_slot = None;
                    committed = Some(spec.default);
                }

                if stepper_button(
                    ui,
                    palette,
                    "+",
                    spec.inc_tooltip,
                    spec.enabled && applied_clamped < spec.max,
                ) {
                    *draft_slot = None;
                    committed = Some(logic::step_delay_ms(
                        applied_clamped,
                        1,
                        spec.min,
                        spec.max,
                        spec.step,
                        spec.default,
                    ));
                }
            });
        },
    );

    committed
}

#[inline(never)]
pub(super) fn switch_row(
    ui: &mut Ui<'_>,
    palette: &FluentPalette,
    label: &str,
    description: Option<&str>,
    checked: bool,
    enabled: bool,
    divider: bool,
) -> Option<bool> {
    let mut val = checked;
    let mut toggled = None;
    setting_row(ui, palette, label, description, divider, |ui| {
        if ui
            .switch(&mut val, "")
            .aria_label(label)
            .disabled(!enabled)
            .changed()
        {
            toggled = Some(val);
        }
    });
    toggled
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::icons::app_logo_bitmap;
    use cpui::{App, Context, Offscreen};
    use summon_window::should_show_unregistered_hotkey_warning;

    struct SettingsControlsHarness {
        step_enabled: bool,
        step_clicks: u32,
        applied_scale: u16,
        reset_clicks: u32,
        active_tab: i32,
        last_step: i32,
    }

    impl App for SettingsControlsHarness {
        fn ui(&mut self, ui: &mut Ui<'_>) {
            let palette = FluentPalette::for_mode(false, 1.0);
            ui.column().fill().gap(8).p(8).children(|ui| {
                ui.row().gap(2).children(|ui| {
                    let (act, step, _) =
                        header_tab_pill(ui, &palette, "常规", "常规", 52.0, self.active_tab == 0);
                    if act {
                        self.active_tab = 0;
                    }
                    if step != 0 {
                        self.last_step = step;
                    }
                });
                ui.row().gap(4).children(|ui| {
                    if stepper_button(ui, &palette, "+", "Increase", self.step_enabled) {
                        self.step_clicks += 1;
                    }
                    if scale_percent_box(ui, &palette, self.applied_scale, self.applied_scale) {
                        self.reset_clicks += 1;
                    }
                });
            });
        }
    }

    #[test]
    fn settings_app_logo_decodes_and_custom_controls_support_keyboard_activation() {
        let bmp = app_logo_bitmap().expect("embedded app_logo.png should decode");
        assert!(bmp.size().0 > 0 && bmp.size().1 > 0);

        let (light, _) = crate::theme::themes();
        let mut renderer = Offscreen::new(260.0, 120.0, 1.0).unwrap();
        let mut ctx = Context::new(light);
        let mut app = SettingsControlsHarness {
            step_enabled: true,
            step_clicks: 0,
            applied_scale: 100,
            reset_clicks: 0,
            active_tab: 1,
            last_step: 0,
        };

        ctx.frame(&mut renderer, &mut app);

        // Tab 1: focuses header tab pill; Enter selects tab 0, Right steps +1.
        ctx.input.keys.push(Key::Tab);
        ctx.frame(&mut renderer, &mut app);
        ctx.input.keys.push(Key::Enter);
        ctx.frame(&mut renderer, &mut app);
        assert_eq!(app.active_tab, 0);
        ctx.input.keys.push(Key::Right);
        ctx.frame(&mut renderer, &mut app);
        assert_eq!(app.last_step, 1);

        // Tab 2: focuses enabled stepper button; Enter & Space activate.
        ctx.input.keys.push(Key::Tab);
        ctx.frame(&mut renderer, &mut app);
        ctx.input.keys.push(Key::Space);
        ctx.frame(&mut renderer, &mut app);
        assert_eq!(app.step_clicks, 1);

        // At 100%, scale_percent_box is NOT focusable; Tab wraps back to header pill.
        ctx.input.keys.push(Key::Tab);
        ctx.frame(&mut renderer, &mut app);
        ctx.input.keys.push(Key::Enter);
        ctx.frame(&mut renderer, &mut app);
        assert_eq!(app.reset_clicks, 0);

        // At 115%, scale_percent_box becomes focusable and Enter resets it.
        app.applied_scale = 115;
        app.step_enabled = false;
        ctx.frame(&mut renderer, &mut app);
        ctx.input.keys.push(Key::Tab);
        ctx.frame(&mut renderer, &mut app);
        ctx.input.keys.push(Key::Enter);
        ctx.frame(&mut renderer, &mut app);
        assert_eq!(app.reset_clicks, 1);
        assert_eq!(app.step_clicks, 1, "disabled stepper must not activate");
    }

    #[test]
    fn slider_focus_loss_clears_draft_and_modal_disables_background() {
        struct SettingsHarness(CpuiApp);
        impl App for SettingsHarness {
            fn ui(&mut self, ui: &mut Ui<'_>) {
                render(&mut self.0, ui);
            }
        }

        let dir = tempfile::tempdir().unwrap();
        let mut app = CpuiApp::new_headless_for_preview(dir.path().to_path_buf(), false, true)
            .expect("headless app");
        app.settings_state.set_preview_locale(true);
        app.settings_state.open = true;
        app.settings_state.page = 0;
        app.settings.hover_switch = true;
        app.settings_state.ui_scale_draft = Some(135);
        app.settings_state.hover_delay_draft = Some(750);
        app.settings_state.strip_width_draft = Some(9);
        app.settings_state.edge_reveal_delay_draft = Some(440);
        app.settings_state.edge_collapse_delay_draft = Some(850);

        let (light, _) = crate::theme::themes();
        let mut renderer = Offscreen::new(472.0, 492.0, 1.0).unwrap();
        let mut ctx = Context::new(light);
        let mut harness = SettingsHarness(app);

        // Page 0 renders UI Scale & Hover delay sliders while not pressed -> clears their drafts.
        ctx.frame(&mut renderer, &mut harness);
        assert_eq!(
            harness.0.settings_state.ui_scale_draft, None,
            "unpressed UI scale slider must clear stale drag draft"
        );
        assert_eq!(
            harness.0.settings_state.hover_delay_draft, None,
            "unpressed hover delay slider must clear stale drag draft"
        );

        // Page 1 renders Strip Width, Reveal delay, and Collapse delay sliders while not pressed -> clears drafts.
        harness.0.settings.edge_hide = true;
        harness.0.settings.edge_hover_reveal = true;
        harness.0.settings_state.page = 1;
        ctx.frame(&mut renderer, &mut harness);
        assert_eq!(
            harness.0.settings_state.strip_width_draft, None,
            "unpressed strip width slider must clear stale drag draft"
        );
        assert_eq!(
            harness.0.settings_state.edge_reveal_delay_draft, None,
            "unpressed edge reveal delay slider must clear stale drag draft"
        );
        assert_eq!(
            harness.0.settings_state.edge_collapse_delay_draft, None,
            "unpressed edge collapse delay slider must clear stale drag draft"
        );

        // With hover reveal disabled, stale reveal delay draft still clears.
        harness.0.settings.edge_hover_reveal = false;
        harness.0.settings_state.edge_reveal_delay_draft = Some(300);
        ctx.frame(&mut renderer, &mut harness);
        assert_eq!(
            harness.0.settings_state.edge_reveal_delay_draft, None,
            "disabled edge reveal delay slider must clear stale drag draft"
        );

        // With legal modal open, pressing Escape closes the legal modal (not SettingsWindow).
        harness.0.settings_state.open_legal(0);
        ctx.frame(&mut renderer, &mut harness);
        ctx.input.keys.push(Key::Escape);
        ctx.frame(&mut renderer, &mut harness);
        assert!(!harness.0.settings_state.legal_open);
        while let Ok(ev) = harness.0.events_rx.try_recv() {
            assert!(
                !matches!(ev, AppEvent::UiCommand(UiCommand::CloseSettings)),
                "Escape while legal modal is open must not close SettingsWindow"
            );
        }
    }

    #[test]
    fn clicking_settings_tab_hides_focus_ring_while_tab_key_shows_it() {
        struct TabsFocusHarness {
            active: i32,
            tab0_rect: cpui::Rect,
            tab0_focused: bool,
            tab0_focus_visible: bool,
            tab1_focused: bool,
            tab1_focus_visible: bool,
        }

        impl App for TabsFocusHarness {
            fn ui(&mut self, ui: &mut Ui<'_>) {
                let palette = FluentPalette::for_mode(false, 1.0);
                ui.row().p(8).gap(4).children(|ui| {
                    let (act0, _, r0) =
                        header_tab_pill(ui, &palette, "常规", "常规", 52.0, self.active == 0);
                    self.tab0_rect = r0.rect();
                    self.tab0_focused = r0.focused();
                    self.tab0_focus_visible = r0.focus_visible();
                    if act0 {
                        self.active = 0;
                    }

                    let (act1, _, r1) =
                        header_tab_pill(ui, &palette, "勿扰", "勿扰", 52.0, self.active == 1);
                    self.tab1_focused = r1.focused();
                    self.tab1_focus_visible = r1.focus_visible();
                    if act1 {
                        self.active = 1;
                    }
                });
            }
        }

        let (light, _) = crate::theme::themes();
        let mut renderer = Offscreen::new(200.0, 60.0, 1.0).unwrap();
        let mut ctx = Context::new(light);
        let mut app = TabsFocusHarness {
            active: 1,
            tab0_rect: cpui::Rect::default(),
            tab0_focused: false,
            tab0_focus_visible: false,
            tab1_focused: false,
            tab1_focus_visible: false,
        };

        ctx.frame(&mut renderer, &mut app);
        ctx.frame(&mut renderer, &mut app);

        // Pointer click on Tab 0 activates it with ZERO visible focus ring.
        let cx = app.tab0_rect.x + app.tab0_rect.w * 0.5;
        let cy = app.tab0_rect.y + app.tab0_rect.h * 0.5;
        ctx.input.pointer = Some((cx, cy));
        ctx.input.pressed = true;
        ctx.input.down = true;
        ctx.frame(&mut renderer, &mut app);
        ctx.input.released = true;
        ctx.input.down = false;
        ctx.frame(&mut renderer, &mut app);
        assert_eq!(app.active, 0);
        assert!(app.tab0_focused);
        assert!(
            !app.tab0_focus_visible,
            "clicking a Settings tab with mouse must leave focus_visible() == false"
        );

        // Pressing Tab moves keyboard focus to Tab 1 and shows the focus ring.
        ctx.input.keys.push(Key::Tab);
        ctx.frame(&mut renderer, &mut app);
        assert!(app.tab1_focused);
        assert!(
            app.tab1_focus_visible,
            "Tab-focusing a Settings tab must set focus_visible() == true"
        );
    }

    #[test]
    fn delay_ms_value_box_supports_keyboard_reset_only_when_enabled_and_non_default() {
        struct DelayBoxHarness {
            applied: u32,
            enabled: bool,
            resets: u32,
        }

        impl App for DelayBoxHarness {
            fn ui(&mut self, ui: &mut Ui<'_>) {
                let palette = FluentPalette::for_mode(false, 1.0);
                ui.row().p(8).children(|ui| {
                    if delay_ms_value_box(
                        ui,
                        &palette,
                        self.applied,
                        self.applied,
                        0,
                        1000,
                        120,
                        self.enabled,
                    ) {
                        self.resets += 1;
                    }
                });
            }
        }

        let (light, _) = crate::theme::themes();
        let mut renderer = Offscreen::new(120.0, 60.0, 1.0).unwrap();
        let mut ctx = Context::new(light);
        let mut harness = DelayBoxHarness {
            applied: 120,
            enabled: true,
            resets: 0,
        };

        // At default (120 ms), box is not focusable and Enter must not reset.
        ctx.frame(&mut renderer, &mut harness);
        ctx.input.keys.push(Key::Tab);
        ctx.frame(&mut renderer, &mut harness);
        ctx.input.keys.push(Key::Enter);
        ctx.frame(&mut renderer, &mut harness);
        assert_eq!(harness.resets, 0);

        // When disabled even at non-default (240 ms), box is not focusable and Enter must not reset.
        harness.applied = 240;
        harness.enabled = false;
        ctx.frame(&mut renderer, &mut harness);
        ctx.input.keys.push(Key::Tab);
        ctx.frame(&mut renderer, &mut harness);
        ctx.input.keys.push(Key::Enter);
        ctx.frame(&mut renderer, &mut harness);
        assert_eq!(harness.resets, 0);

        // When enabled and non-default (240 ms), Tab + Enter triggers reset.
        harness.enabled = true;
        ctx.frame(&mut renderer, &mut harness);
        ctx.input.keys.push(Key::Tab);
        ctx.frame(&mut renderer, &mut harness);
        ctx.input.keys.push(Key::Enter);
        ctx.frame(&mut renderer, &mut harness);
        assert_eq!(harness.resets, 1);
    }

    #[test]
    fn unregistered_hotkey_warning_suppressed_while_recording_or_paused() {
        // Genuine failure while enabled, allowed, and not recording -> show warning.
        assert!(should_show_unregistered_hotkey_warning(
            true, true, false, true
        ));
        // Recording active -> never show warning even if a prior failure flag was set.
        assert!(!should_show_unregistered_hotkey_warning(
            true, true, true, true
        ));
        // Intentionally suspended (registration_failed == false) -> never show warning.
        assert!(!should_show_unregistered_hotkey_warning(
            true, true, false, false
        ));
        // Disabled or blocked by policy -> never show warning.
        assert!(!should_show_unregistered_hotkey_warning(
            false, true, false, true
        ));
        assert!(!should_show_unregistered_hotkey_warning(
            true, false, false, true
        ));
    }
}
