//! Full M4 SettingsWindow view (472x492 on-demand child window with 0.80 damped per-window
//! `window_zoom`, destroyed on close, remembers last selected tab).

mod logic;

use crate::shell;
use crate::state::{AppEvent, CpuiApp, UiCommand};
use crate::theme::FluentPalette;
use cpui::{Align, CursorIcon, IconName, Key, Scrollbar, Shortcut, Sizing, Ui};
use logic::{
    CaptureAction, SAVED_INDICATOR_DURATION, SettingErrorTarget, URL_CHANGELOG, URL_CPUI,
    URL_ISSUES, URL_REPO, URL_RUST,
};
use raptim_core::{
    diagnostics, hotkey, i18n,
    model::{
        DEFAULT_UI_SCALE_PERCENT, Settings, UI_SCALE_UI_MAX_PERCENT, UI_SCALE_UI_MIN_PERCENT,
        step_ui_scale_percent,
    },
    paths, platform,
};
use std::time::Instant;

/// Settings child window state (owned by `views/settings_view.rs`).
#[derive(Default)]
#[allow(dead_code)]
pub struct SettingsState {
    pub open: bool,
    pub page: i32,
    pub status: String,
    pub recording_hotkey: bool,
    pub recording_pin_shortcut: bool,
    pub restore_confirm: bool,
    pub legal_open: bool,
    pub checking_update: bool,
    pub update_version: String,
    pub update_release_url: Option<String>,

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
    pub(crate) legal_tab: i32,
    pub(crate) legal_show_raw_notices: bool,
    pub(crate) legal_license_lines: Vec<&'static str>,
    pub(crate) legal_notices_lines: Vec<&'static str>,
    pub(crate) update_check_generation: u64,
    pub(crate) update_notice_expires: Option<Instant>,
    pub(crate) last_locale_en: Option<bool>,
}

impl SettingsState {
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

fn commit(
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
    logic::stop_recording(app);
    logic::dismiss_update_notice(app, true);
    app.settings_state.close_legal();
    logic::cancel_restore(app);
    app.settings_state.hotkey_error.clear();
    app.settings_state.pin_shortcut_error.clear();
    app.settings_state.protected_error.clear();
    app.settings_state.saved_until = None;
    app.settings_state.ui_scale_draft = None;
    app.settings_state.strip_width_draft = None;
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
        app.settings_state.ui_scale_draft = None;
        app.settings_state.strip_width_draft = None;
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

    // Drive 15s update banner auto-dismissal cleanly without polling.
    if let Some(expires) = app.settings_state.update_notice_expires {
        let now = Instant::now();
        if now >= expires {
            logic::dismiss_update_notice(app, false);
        } else {
            ui.request_repaint_after(expires.saturating_duration_since(now));
        }
    }
}

fn handle_keyboard(app: &mut CpuiApp, ui: &mut Ui<'_>) -> bool {
    if !ui.input().preedit.is_empty() {
        return false;
    }

    if app.settings_state.recording_hotkey || app.settings_state.recording_pin_shortcut {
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
        return false;
    }

    if ui.take_key(Key::Escape) {
        if app.settings_state.legal_open {
            app.settings_state.close_legal();
        } else if app.settings_state.restore_confirm {
            logic::cancel_restore(app);
        } else {
            request_close_settings(app);
            return true;
        }
        return false;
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
    false
}

pub fn render(app: &mut CpuiApp, ui: &mut Ui<'_>) {
    sync_window_session(app, ui);

    let dark = ui.theme().is_dark();
    let palette = FluentPalette::for_mode(dark, ui.zoom());

    if handle_keyboard(app, ui) {
        return;
    }

    ui.stack()
        .fill()
        .bg(palette.navigation)
        .border(palette.hairline, palette.stroke)
        .children(|ui| {
            ui.column().fill().children(|ui| {
                render_header(app, ui, &palette);

                let page = app.settings_state.page.clamp(0, 3);
                ui.key(("settings_page", page), |ui| {
                    ui.scroll()
                        .fill()
                        .scrollbar(Scrollbar::Hover)
                        .px(14)
                        .pt(6)
                        .pb(14)
                        .gap(12)
                        .children(|ui| match page {
                            0 => render_general_tab(app, ui, &palette),
                            1 => render_summon_window_tab(app, ui, &palette),
                            2 => render_dnd_tab(app, ui, &palette),
                            _ => render_data_about_tab(app, ui, &palette),
                        });
                });
            });

            if !app.settings_state.status.is_empty()
                && !app.settings_state.restore_confirm
                && !app.settings_state.legal_open
            {
                render_status_toast(app, ui, &palette);
            }

            if app.settings_state.restore_confirm {
                render_restore_confirm_modal(app, ui, &palette);
            }

            if app.settings_state.legal_open {
                render_legal_modal(app, ui, &palette);
            }
        });
}

fn render_header(app: &mut CpuiApp, ui: &mut Ui<'_>, palette: &FluentPalette) {
    let mut page = app.settings_state.page.clamp(0, 3);
    let saved_visible =
        app.settings_state.saved_until.is_some() && !app.settings_state.has_inline_error();

    ui.column().w_fill().children(|ui| {
        ui.row()
            .w_fill()
            .h(46)
            .px(14)
            .gap(8)
            .items_center()
            .bg(palette.navigation)
            .children(|ui| {
                // 4 segmented pill tabs in the unified top bar.
                let changed = ui
                    .segmented(&mut page)
                    .small()
                    .aria_label(i18n::t("设置分组", "Settings tabs"))
                    .children(|group| {
                        group
                            .item(0, i18n::t("常规", "General"))
                            .tooltip(i18n::t("常规", "General"));
                        group
                            .item(1, i18n::t("呼出与窗口", "Window"))
                            .tooltip(i18n::t("呼出与窗口", "Summon & Window"));
                        group
                            .item(2, i18n::t("勿扰", "DND"))
                            .tooltip(i18n::t("游戏勿扰", "Do Not Disturb"));
                        group
                            .item(3, i18n::t("数据与关于", "Data & About"))
                            .tooltip(i18n::t("数据与关于", "Data & About"));
                    });
                if changed {
                    if page != 3
                        && (app.settings_state.checking_update
                            || !app.settings_state.update_version.is_empty())
                    {
                        logic::dismiss_update_notice(app, true);
                    }
                    logic::stop_recording(app);
                    if page == 0 {
                        logic::refresh_autostart_warning(app);
                    } else if page == 3 {
                        logic::refresh_error_log_flag(app);
                    }
                    app.settings_state.page = page;
                }

                // Draggable titlebar spacer + transient "Saved" indicator.
                ui.row()
                    .w(Sizing::FILL)
                    .h(30)
                    .gap(4)
                    .justify_end()
                    .items_center()
                    .drag_window()
                    .children(|ui| {
                        if saved_visible {
                            ui.icon(IconName::Check).size(13).text_color(palette.accent);
                            ui.text(i18n::t("已保存", "Saved"))
                                .text_size(12)
                                .text_color(palette.muted);
                        }
                    });

                let close = i18n::t("关闭", "Close");
                if ui
                    .button(close)
                    .icon(IconName::Close)
                    .icon_only()
                    .ghost()
                    .small()
                    .tab_stop(false)
                    .tooltip(close)
                    .clicked()
                {
                    request_close_settings(app);
                }
            });

        ui.row()
            .w_fill()
            .h(palette.hairline)
            .bg(palette.subtle_stroke);
    });
}

// =============================================================================
// Shared Fluent Card & Row Building Blocks
// =============================================================================

fn settings_card(
    ui: &mut Ui<'_>,
    palette: &FluentPalette,
    title: &str,
    meta: Option<&str>,
    body: impl FnOnce(&mut Ui<'_>),
) {
    ui.column().w_fill().gap(6).children(|ui| {
        ui.row()
            .w_fill()
            .px(2)
            .justify_between()
            .items_center()
            .children(|ui| {
                ui.text(title)
                    .text_size(12)
                    .font_semibold()
                    .text_color(palette.muted);
                if let Some(meta) = meta {
                    ui.text(meta).text_size(11).text_color(palette.muted);
                }
            });

        ui.column()
            .w_fill()
            .bg(palette.elevated)
            .border(palette.hairline, palette.subtle_stroke)
            .rounded(palette.radius_lg)
            .children(body);
    });
}

fn card_divider(ui: &mut Ui<'_>, palette: &FluentPalette) {
    ui.row().w_fill().px(14).children(|ui| {
        ui.row()
            .w_fill()
            .h(palette.hairline)
            .bg(palette.subtle_stroke);
    });
}

fn setting_row(
    ui: &mut Ui<'_>,
    palette: &FluentPalette,
    label: &str,
    description: Option<&str>,
    divider: bool,
    control: impl FnOnce(&mut Ui<'_>),
) {
    ui.row()
        .w_fill()
        .px(14)
        .py(9)
        .gap(10)
        .justify_between()
        .items_center()
        .children(|ui| {
            ui.column().w(Sizing::FILL).gap(2).children(|ui| {
                ui.text(label).text_size(13).text_color(palette.foreground);
                if let Some(desc) = description
                    && !desc.is_empty()
                {
                    ui.text(desc).text_size(11.5).text_color(palette.muted);
                }
            });
            ui.row().gap(6).items_center().children(control);
        });
    if divider {
        card_divider(ui, palette);
    }
}

fn switch_row(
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

// =============================================================================
// Tab 0 — General
// =============================================================================

fn render_general_tab(app: &mut CpuiApp, ui: &mut Ui<'_>, palette: &FluentPalette) {
    // Card 1: Appearance
    settings_card(ui, palette, i18n::t("外观", "Appearance"), None, |ui| {
        // Theme mode
        let mut theme_mode = app.settings.theme_mode.min(2);
        setting_row(
            ui,
            palette,
            i18n::t("外观主题", "Theme"),
            None,
            true,
            |ui| {
                if ui
                    .segmented(&mut theme_mode)
                    .small()
                    .aria_label(i18n::t("外观主题", "Theme"))
                    .children(|g| {
                        g.item(0, i18n::t("自动", "Auto"));
                        g.item(1, i18n::t("浅色", "Light"));
                        g.item(2, i18n::t("深色", "Dark"));
                    })
                {
                    let mut draft = app.settings.clone();
                    draft.theme_mode = theme_mode;
                    commit(app, draft, SettingErrorTarget::Status, false);
                }
            },
        );

        // Language
        let mut lang = app.settings.language.min(2);
        setting_row(
            ui,
            palette,
            i18n::t("界面语言", "Language"),
            None,
            true,
            |ui| {
                if ui
                    .segmented(&mut lang)
                    .small()
                    .aria_label(i18n::t("界面语言", "Language"))
                    .children(|g| {
                        g.item(0, i18n::t("自动", "Auto"));
                        g.item(1, "中文");
                        g.item(2, "EN");
                    })
                {
                    let mut draft = app.settings.clone();
                    draft.language = lang;
                    commit(app, draft, SettingErrorTarget::Status, false);
                }
            },
        );

        // UI Scale (80%–150%, 5% step, slider preview-on-drag & commit-on-release + -/+ + reset)
        let applied_scale = app.settings.ui_scale_percent;
        let mut draft_scale = app
            .settings_state
            .ui_scale_draft
            .unwrap_or(applied_scale)
            .clamp(UI_SCALE_UI_MIN_PERCENT, UI_SCALE_UI_MAX_PERCENT);

        setting_row(
            ui,
            palette,
            i18n::t("界面大小", "UI Scale"),
            None,
            true,
            |ui| {
                let slider_resp = ui
                    .slider(
                        &mut draft_scale,
                        UI_SCALE_UI_MIN_PERCENT..=UI_SCALE_UI_MAX_PERCENT,
                    )
                    .step(5)
                    .w(88)
                    .response();
                if slider_resp.pressed() {
                    app.settings_state.ui_scale_draft = Some(draft_scale);
                }
                if slider_resp.released() || (slider_resp.changed() && !slider_resp.pressed()) {
                    app.settings_state.ui_scale_draft = None;
                    if draft_scale != applied_scale {
                        let mut draft = app.settings.clone();
                        draft.ui_scale_percent = draft_scale;
                        commit(app, draft, SettingErrorTarget::Status, false);
                    }
                }

                if ui
                    .button("−")
                    .outline()
                    .small()
                    .w(26)
                    .disabled(applied_scale <= UI_SCALE_UI_MIN_PERCENT)
                    .tooltip(i18n::t("缩小界面大小", "Decrease UI scale"))
                    .clicked()
                {
                    let next = step_ui_scale_percent(applied_scale, -1);
                    let mut draft = app.settings.clone();
                    draft.ui_scale_percent = next;
                    commit(app, draft, SettingErrorTarget::Status, false);
                }

                let shown_scale = app.settings_state.ui_scale_draft.unwrap_or(applied_scale);
                let pct_text = format!("{shown_scale}%");
                let pct_tip = if applied_scale != DEFAULT_UI_SCALE_PERCENT {
                    i18n::t("点击重置为 100%", "Click to reset to 100%")
                } else {
                    i18n::t("100% 默认 · Ctrl+0 重置", "100% Default · Ctrl+0 to reset")
                };
                let pct_btn = ui
                    .button(&pct_text)
                    .small()
                    .w(50)
                    .disabled(applied_scale == DEFAULT_UI_SCALE_PERCENT)
                    .tooltip(pct_tip);
                let pct_btn = if shown_scale != DEFAULT_UI_SCALE_PERCENT {
                    pct_btn.primary()
                } else {
                    pct_btn.outline()
                };
                if pct_btn.clicked() {
                    let mut draft = app.settings.clone();
                    draft.ui_scale_percent = DEFAULT_UI_SCALE_PERCENT;
                    commit(app, draft, SettingErrorTarget::Status, false);
                }

                if ui
                    .button("+")
                    .outline()
                    .small()
                    .w(26)
                    .disabled(applied_scale >= UI_SCALE_UI_MAX_PERCENT)
                    .tooltip(i18n::t("放大界面大小", "Increase UI scale"))
                    .clicked()
                {
                    let next = step_ui_scale_percent(applied_scale, 1);
                    let mut draft = app.settings.clone();
                    draft.ui_scale_percent = next;
                    commit(app, draft, SettingErrorTarget::Status, false);
                }
            },
        );

        // Show icon labels (icon mode)
        if let Some(v) = switch_row(
            ui,
            palette,
            i18n::t("显示图标名称（图标模式）", "Show icon labels (grid view)"),
            None,
            app.settings.show_icon_labels,
            true,
            true,
        ) {
            let mut draft = app.settings.clone();
            draft.show_icon_labels = v;
            commit(app, draft, SettingErrorTarget::Status, false);
        }

        // Waterfall mode (`hide_category_rail`)
        if let Some(v) = switch_row(
            ui,
            palette,
            i18n::t(
                "瀑布流显示（隐藏左侧分类栏）",
                "Waterfall view (hide sidebar)",
            ),
            None,
            app.settings.hide_category_rail,
            true,
            false,
        ) {
            let mut draft = app.settings.clone();
            draft.hide_category_rail = v;
            commit(app, draft, SettingErrorTarget::Status, false);
        }
    });

    // Card 2: Launch & System
    settings_card(
        ui,
        palette,
        i18n::t("启动与系统", "Launch & System"),
        None,
        |ui| {
            // Launch mode
            let mut dbl = app.settings.double_click;
            setting_row(
                ui,
                palette,
                i18n::t("启动方式", "Launch mode"),
                None,
                true,
                |ui| {
                    if ui
                        .segmented(&mut dbl)
                        .small()
                        .aria_label(i18n::t("启动方式", "Launch mode"))
                        .children(|g| {
                            g.item(false, i18n::t("单击", "Single click"));
                            g.item(true, i18n::t("双击", "Double click"));
                        })
                    {
                        let mut draft = app.settings.clone();
                        draft.double_click = dbl;
                        commit(app, draft, SettingErrorTarget::Status, false);
                    }
                },
            );

            // Hide after launch
            if let Some(v) = switch_row(
                ui,
                palette,
                i18n::t("打开项目后隐藏", "Hide after launch"),
                None,
                app.settings.hide_after_launch,
                true,
                true,
            ) {
                let mut draft = app.settings.clone();
                draft.hide_after_launch = v;
                commit(app, draft, SettingErrorTarget::Status, false);
            }

            // Launch on cursor screen
            if let Some(v) = switch_row(
                ui,
                palette,
                i18n::t(
                    "在光标所在屏幕打开目标程序",
                    "Open launched apps on cursor screen",
                ),
                Some(i18n::t(
                    "已有窗口和管理员窗口除外",
                    "Excludes existing and elevated windows",
                )),
                app.settings.launch_on_cursor_screen,
                true,
                true,
            ) {
                let mut draft = app.settings.clone();
                draft.launch_on_cursor_screen = v;
                commit(app, draft, SettingErrorTarget::Status, false);
            }

            // Autostart + live red mismatch warning banner
            if let Some(v) = switch_row(
                ui,
                palette,
                i18n::t("开机自动启动", "Launch at startup"),
                None,
                app.settings.autostart,
                true,
                false,
            ) {
                let mut draft = app.settings.clone();
                draft.autostart = v;
                commit(app, draft, SettingErrorTarget::Status, false);
            }

            if !app.settings_state.autostart_warning.is_empty() {
                ui.row().w_fill().px(14).pb(10).children(|ui| {
                    ui.row()
                        .w_fill()
                        .px(10)
                        .py(6)
                        .gap(6)
                        .items_center()
                        .bg(palette.navigation)
                        .border(palette.hairline, palette.danger)
                        .rounded(palette.radius_sm)
                        .children(|ui| {
                            ui.icon(IconName::Warning)
                                .size(14)
                                .text_color(palette.danger);
                            ui.text(&app.settings_state.autostart_warning)
                                .text_size(12)
                                .text_color(palette.danger)
                                .w_fill();
                        });
                });
            }
        },
    );

    // Card 3: Search & Mouse
    settings_card(
        ui,
        palette,
        i18n::t("搜索与鼠标", "Search & Mouse"),
        None,
        |ui| {
            if let Some(v) = switch_row(
                ui,
                palette,
                i18n::t("获焦后直接打字搜索", "Type to search when focused"),
                None,
                app.settings.type_to_search,
                true,
                true,
            ) {
                let mut draft = app.settings.clone();
                draft.type_to_search = v;
                commit(app, draft, SettingErrorTarget::Status, false);
            }

            if let Some(v) = switch_row(
                ui,
                palette,
                i18n::t("显示最近使用", "Show recent items"),
                Some(i18n::t(
                    "仅保留本次运行的最近 10 项，关闭即清空",
                    "Last 10 launches this session; off clears history",
                )),
                app.settings.recent_items,
                true,
                true,
            ) {
                let mut draft = app.settings.clone();
                draft.recent_items = v;
                commit(app, draft, SettingErrorTarget::Status, false);
            }

            if let Some(v) = switch_row(
                ui,
                palette,
                i18n::t("双击项目区空白添加项目", "Double-click empty space to add"),
                None,
                app.settings.double_click_add,
                true,
                true,
            ) {
                let mut draft = app.settings.clone();
                draft.double_click_add = v;
                commit(app, draft, SettingErrorTarget::Status, false);
            }

            let middle_reveal_enabled = !app.settings.middle_click_summon;
            let middle_reveal_desc = app.settings.middle_click_summon.then(|| {
                i18n::t(
                    "请先关闭鼠标中键呼出与隐藏",
                    "Disable middle-click summon first",
                )
            });
            if let Some(v) = switch_row(
                ui,
                palette,
                i18n::t("中键打开项目所在位置", "Middle-click to reveal location"),
                middle_reveal_desc,
                app.settings.middle_reveal,
                middle_reveal_enabled,
                true,
            ) {
                let mut draft = app.settings.clone();
                draft.middle_reveal = v;
                commit(app, draft, SettingErrorTarget::Status, false);
            }

            if let Some(v) = switch_row(
                ui,
                palette,
                i18n::t("导航栏滚轮循环切页", "Switch tabs with scroll wheel"),
                None,
                app.settings.wheel_switch_tabs,
                true,
                true,
            ) {
                let mut draft = app.settings.clone();
                draft.wheel_switch_tabs = v;
                commit(app, draft, SettingErrorTarget::Status, false);
            }

            let hover_on = app.settings.hover_switch;
            if let Some(v) = switch_row(
                ui,
                palette,
                i18n::t("悬停切换分类", "Switch categories on hover"),
                None,
                hover_on,
                true,
                hover_on,
            ) {
                let mut draft = app.settings.clone();
                draft.hover_switch = v;
                commit(app, draft, SettingErrorTarget::Status, false);
            }

            if hover_on {
                let mut delay = match app.settings.hover_delay_ms {
                    0..=250 => 200u32,
                    500.. => 600u32,
                    _ => 350u32,
                };
                setting_row(
                    ui,
                    palette,
                    i18n::t("悬停延迟", "Hover delay"),
                    None,
                    false,
                    |ui| {
                        if ui
                            .segmented(&mut delay)
                            .small()
                            .aria_label(i18n::t("悬停延迟", "Hover delay"))
                            .children(|g| {
                                g.item(200u32, "200 ms");
                                g.item(350u32, "350 ms");
                                g.item(600u32, "600 ms");
                            })
                        {
                            let mut draft = app.settings.clone();
                            draft.hover_delay_ms = delay;
                            commit(app, draft, SettingErrorTarget::Status, false);
                        }
                    },
                );
            }
        },
    );
}

// =============================================================================
// Tab 1 — Summon & Window
// =============================================================================

fn render_summon_window_tab(app: &mut CpuiApp, ui: &mut Ui<'_>, palette: &FluentPalette) {
    // Card 1: Summon
    settings_card(ui, palette, i18n::t("呼出方式", "Summon"), None, |ui| {
        if let Some(v) = switch_row(
            ui,
            palette,
            i18n::t("启用呼出热键", "Enable global hotkey"),
            None,
            app.settings.hotkey_enabled,
            true,
            true,
        ) {
            let mut draft = app.settings.clone();
            draft.hotkey_enabled = v;
            commit(app, draft, SettingErrorTarget::Hotkey, v);
        }

        if app.settings.hotkey_enabled {
            let recording = app.settings_state.recording_hotkey;
            let rec_label = if recording {
                i18n::t("按组合键 · Esc", "Press keys · Esc").to_string()
            } else {
                app.settings.hotkey.clone()
            };
            setting_row(
                ui,
                palette,
                i18n::t("呼出热键", "Global hotkey"),
                None,
                true,
                |ui| {
                    let rec_btn = ui.button(&rec_label).small().w(128);
                    let rec_btn = if recording {
                        rec_btn.primary()
                    } else {
                        rec_btn.outline()
                    };
                    if rec_btn.clicked() {
                        logic::begin_recording(app, false);
                    }
                    if ui
                        .button(i18n::t("恢复默认", "Reset"))
                        .outline()
                        .small()
                        .w(74)
                        .clicked()
                    {
                        logic::stop_recording(app);
                        let mut draft = app.settings.clone();
                        draft.hotkey = hotkey::DEFAULT.to_string();
                        commit(app, draft, SettingErrorTarget::Hotkey, true);
                    }
                },
            );
        }

        if !app.settings_state.hotkey_error.is_empty() {
            ui.row().w_fill().px(14).py(4).children(|ui| {
                ui.text(&app.settings_state.hotkey_error)
                    .text_size(12)
                    .text_color(palette.danger)
                    .w_fill();
            });
            card_divider(ui, palette);
        }

        let mid_on = app.settings.middle_click_summon;
        if let Some(v) = switch_row(
            ui,
            palette,
            i18n::t("鼠标中键呼出与隐藏", "Middle-click summon"),
            None,
            mid_on,
            true,
            true,
        ) {
            let mut draft = app.settings.clone();
            draft.middle_click_summon = v;
            commit(app, draft, SettingErrorTarget::Status, false);
        }

        if mid_on {
            let mut long_press = app.settings.middle_click_long_press;
            setting_row(
                ui,
                palette,
                i18n::t("触发方式", "Trigger mode"),
                None,
                true,
                |ui| {
                    if ui
                        .segmented(&mut long_press)
                        .small()
                        .aria_label(i18n::t("触发方式", "Trigger mode"))
                        .children(|g| {
                            g.item(true, i18n::t("长按（推荐）", "Long press"));
                            g.item(false, i18n::t("单击", "Click"));
                        })
                    {
                        let mut draft = app.settings.clone();
                        draft.middle_click_long_press = long_press;
                        commit(app, draft, SettingErrorTarget::Status, false);
                    }
                },
            );

            let mut scope = app.settings.middle_click_scope.min(1);
            setting_row(
                ui,
                palette,
                i18n::t("生效范围", "Scope"),
                None,
                true,
                |ui| {
                    if ui
                        .segmented(&mut scope)
                        .small()
                        .aria_label(i18n::t("生效范围", "Scope"))
                        .children(|g| {
                            g.item(
                                Settings::MIDDLE_CLICK_SCOPE_GLOBAL,
                                i18n::t("全局", "Global"),
                            );
                            g.item(
                                Settings::MIDDLE_CLICK_SCOPE_DESKTOP_TASKBAR,
                                i18n::t("桌面与任务栏", "Desktop & taskbar"),
                            );
                        })
                    {
                        let mut draft = app.settings.clone();
                        draft.middle_click_scope = scope;
                        commit(app, draft, SettingErrorTarget::Status, false);
                    }
                },
            );
        }

        let mut summon_pos = app.settings.effective_summon_position();
        setting_row(
            ui,
            palette,
            i18n::t("呼出位置", "Summon position"),
            None,
            false,
            |ui| {
                if ui
                    .segmented(&mut summon_pos)
                    .small()
                    .aria_label(i18n::t("呼出位置", "Summon position"))
                    .children(|g| {
                        g.item(
                            Settings::SUMMON_POSITION_REMEMBER,
                            i18n::t("上次位置", "Remember"),
                        );
                        g.item(
                            Settings::SUMMON_POSITION_CURSOR_SCREEN,
                            i18n::t("屏幕居中", "Center"),
                        );
                        g.item(
                            Settings::SUMMON_POSITION_AT_CURSOR,
                            i18n::t("跟随光标", "At cursor"),
                        );
                    })
                {
                    let mut draft = app.settings.clone();
                    draft.summon_position = Some(summon_pos);
                    draft.summon_at_cursor = summon_pos == Settings::SUMMON_POSITION_AT_CURSOR;
                    commit(app, draft, SettingErrorTarget::Status, false);
                }
            },
        );
    });

    // Card 2: Edge Docking
    settings_card(
        ui,
        palette,
        i18n::t("贴边收纳", "Edge Docking"),
        None,
        |ui| {
            let edge_on = app.settings.effective_edge_hide();
            if let Some(v) = switch_row(
                ui,
                palette,
                i18n::t("边缘与四角自动收纳", "Edge & corner auto-hide"),
                None,
                edge_on,
                true,
                edge_on,
            ) {
                let mut draft = app.settings.clone();
                draft.edge_hide = v;
                draft.legacy_corner_enabled = false;
                commit(app, draft, SettingErrorTarget::Status, false);
            }

            if edge_on {
                let strip_vis = app.settings.edge_strip_visible;
                if let Some(v) = switch_row(
                    ui,
                    palette,
                    i18n::t("显示露边", "Show edge strip"),
                    None,
                    strip_vis,
                    true,
                    true,
                ) {
                    let mut draft = app.settings.clone();
                    draft.edge_strip_visible = v;
                    commit(app, draft, SettingErrorTarget::Status, false);
                }

                let strip_desc = if app.settings.edge_hover_reveal {
                    i18n::t(
                        "物理像素；关闭露边后悬停边缘仍可展开",
                        "Physical px; hover still expands when hidden",
                    )
                } else {
                    i18n::t(
                        "物理像素；关闭悬停呼出时仅作停靠提示",
                        "Physical px; dock indicator when hover reveal is off",
                    )
                };
                let applied_width = app.settings.edge_strip_width_px.clamp(1, 12);
                let mut draft_width = app
                    .settings_state
                    .strip_width_draft
                    .unwrap_or(applied_width)
                    .clamp(1, 12);
                setting_row(
                    ui,
                    palette,
                    i18n::t("露边宽度", "Strip width"),
                    Some(strip_desc),
                    true,
                    |ui| {
                        let resp = ui
                            .slider(&mut draft_width, 1u32..=12u32)
                            .step(1)
                            .w(84)
                            .disabled(!strip_vis)
                            .response();
                        if resp.pressed() {
                            app.settings_state.strip_width_draft = Some(draft_width);
                        }
                        if resp.released() || (resp.changed() && !resp.pressed()) {
                            app.settings_state.strip_width_draft = None;
                            if draft_width != applied_width {
                                let mut draft = app.settings.clone();
                                draft.edge_strip_width_px = draft_width;
                                commit(app, draft, SettingErrorTarget::Status, false);
                            }
                        }
                        if ui
                            .button("−")
                            .outline()
                            .small()
                            .w(24)
                            .disabled(!strip_vis || applied_width <= 1)
                            .tooltip(i18n::t("减小露边宽度", "Decrease strip width"))
                            .clicked()
                        {
                            let mut draft = app.settings.clone();
                            draft.edge_strip_width_px = applied_width.saturating_sub(1).max(1);
                            commit(app, draft, SettingErrorTarget::Status, false);
                        }
                        let shown_w = app
                            .settings_state
                            .strip_width_draft
                            .unwrap_or(applied_width);
                        ui.text(format!("{shown_w} px"))
                            .text_size(12)
                            .tabular_nums(true)
                            .text_color(if strip_vis {
                                palette.foreground
                            } else {
                                palette.muted
                            })
                            .w(36)
                            .text_align(Align::Center);
                        if ui
                            .button("+")
                            .outline()
                            .small()
                            .w(24)
                            .disabled(!strip_vis || applied_width >= 12)
                            .tooltip(i18n::t("增大露边宽度", "Increase strip width"))
                            .clicked()
                        {
                            let mut draft = app.settings.clone();
                            draft.edge_strip_width_px = (applied_width + 1).min(12);
                            commit(app, draft, SettingErrorTarget::Status, false);
                        }
                    },
                );

                // Hover reveal preset select (`Off` / `24 / 120 / 240 / 400 ms`)
                let mut preset = logic::edge_reveal_preset_index(&app.settings);
                let reveal_options = [
                    (0usize, i18n::t("24 ms（灵敏）", "24 ms (Fast)")),
                    (1usize, i18n::t("120 ms（默认）", "120 ms (Default)")),
                    (2usize, i18n::t("240 ms（防误触）", "240 ms (Medium)")),
                    (3usize, i18n::t("400 ms（保守）", "400 ms (Slow)")),
                    (4usize, i18n::t("关闭（仅主动呼出）", "Off (Manual only)")),
                ];
                setting_row(
                    ui,
                    palette,
                    i18n::t("悬停呼出", "Hover reveal"),
                    None,
                    true,
                    |ui| {
                        if ui
                            .select(&mut preset, &reveal_options)
                            .small()
                            .w(168)
                            .changed()
                        {
                            let mut draft = app.settings.clone();
                            logic::apply_edge_reveal_preset(&mut draft, preset);
                            commit(app, draft, SettingErrorTarget::Status, false);
                        }
                    },
                );

                // Collapse delay (`150 / 250 / 450 ms`)
                let mut collapse_ms = match app.settings.edge_collapse_delay_ms {
                    0..=150 => 150u32,
                    450.. => 450u32,
                    _ => 250u32,
                };
                setting_row(
                    ui,
                    palette,
                    i18n::t("收起延迟", "Collapse delay"),
                    None,
                    false,
                    |ui| {
                        if ui
                            .segmented(&mut collapse_ms)
                            .small()
                            .aria_label(i18n::t("收起延迟", "Collapse delay"))
                            .children(|g| {
                                g.item(150u32, "150 ms");
                                g.item(250u32, "250 ms");
                                g.item(450u32, "450 ms");
                            })
                        {
                            let mut draft = app.settings.clone();
                            draft.edge_collapse_delay_ms = collapse_ms;
                            commit(app, draft, SettingErrorTarget::Status, false);
                        }
                    },
                );
            }
        },
    );

    // Card 3: Window & Pin
    settings_card(
        ui,
        palette,
        i18n::t("窗口与固定", "Window & Pin"),
        None,
        |ui| {
            // Always on top (persisted independently in local_state, uses platform::topmost only)
            if let Some(v) = switch_row(
                ui,
                palette,
                i18n::t("窗口始终置顶", "Always on top"),
                None,
                app.saved_window.always_on_top,
                true,
                true,
            ) {
                app.defer_control(move |app, ctrl| {
                    logic::apply_keep_topmost(app, ctrl, v);
                });
            }

            if let Some(v) = switch_row(
                ui,
                palette,
                i18n::t("失去焦点时隐藏", "Hide on focus loss"),
                None,
                app.settings.hide_on_focus_loss,
                true,
                true,
            ) {
                let mut draft = app.settings.clone();
                draft.hide_on_focus_loss = v;
                commit(app, draft, SettingErrorTarget::Status, false);
            }

            if let Some(v) = switch_row(
                ui,
                palette,
                i18n::t("启用临时固定快捷键", "Enable pin shortcut"),
                None,
                app.settings.pin_shortcut_enabled,
                true,
                true,
            ) {
                let mut draft = app.settings.clone();
                draft.pin_shortcut_enabled = v;
                commit(app, draft, SettingErrorTarget::PinShortcut, false);
            }

            if app.settings.pin_shortcut_enabled {
                let recording = app.settings_state.recording_pin_shortcut;
                let rec_label = if recording {
                    i18n::t("按按键 · Esc", "Press key · Esc").to_string()
                } else {
                    app.settings.pin_shortcut.clone()
                };
                setting_row(
                    ui,
                    palette,
                    i18n::t("固定快捷键", "Pin shortcut"),
                    None,
                    true,
                    |ui| {
                        let rec_btn = ui.button(&rec_label).small().w(128);
                        let rec_btn = if recording {
                            rec_btn.primary()
                        } else {
                            rec_btn.outline()
                        };
                        if rec_btn.clicked() {
                            logic::begin_recording(app, true);
                        }
                        if ui
                            .button(i18n::t("恢复默认", "Reset"))
                            .outline()
                            .small()
                            .w(74)
                            .clicked()
                        {
                            logic::stop_recording(app);
                            app.settings_state.pin_shortcut_error.clear();
                            let mut draft = app.settings.clone();
                            draft.pin_shortcut = hotkey::DEFAULT_PIN.to_string();
                            commit(app, draft, SettingErrorTarget::PinShortcut, false);
                        }
                    },
                );
            }

            if !app.settings_state.pin_shortcut_error.is_empty() {
                ui.row().w_fill().px(14).py(4).children(|ui| {
                    ui.text(&app.settings_state.pin_shortcut_error)
                        .text_size(12)
                        .text_color(palette.danger)
                        .w_fill();
                });
                card_divider(ui, palette);
            }

            setting_row(
                ui,
                palette,
                i18n::t("主窗口位置", "Main window position"),
                None,
                false,
                |ui| {
                    if ui
                        .button(i18n::t("恢复窗口位置", "Restore window position"))
                        .outline()
                        .small()
                        .clicked()
                    {
                        app.events
                            .send(AppEvent::UiCommand(UiCommand::RestoreMainPosition));
                    }
                },
            );
        },
    );
}

// =============================================================================
// Tab 2 — Do Not Disturb
// =============================================================================

fn render_dnd_tab(app: &mut CpuiApp, ui: &mut Ui<'_>, palette: &FluentPalette) {
    // Card 1: Protection policy
    settings_card(
        ui,
        palette,
        i18n::t("保护策略", "Protection"),
        None,
        |ui| {
            if let Some(v) = switch_row(
                ui,
                palette,
                i18n::t("全屏保护", "Fullscreen protection"),
                None,
                app.settings.fullscreen_protection,
                true,
                true,
            ) {
                let mut draft = app.settings.clone();
                draft.fullscreen_protection = v;
                commit(app, draft, SettingErrorTarget::Status, false);
            }

            // Pause Game DND (session-only, synced with tray & DisplayPolicy)
            let bypass = app.policy.bypass();
            if let Some(v) = switch_row(
                ui,
                palette,
                i18n::t("暂停游戏勿扰", "Pause Game DND"),
                Some(i18n::t(
                    "仅本次运行有效，退出后自动恢复",
                    "This session only; resumes automatically on exit",
                )),
                bypass,
                true,
                true,
            ) && v != bypass
            {
                app.defer_control(|app, ctrl| {
                    app.toggle_protection_bypass(ctrl);
                });
            }

            if let Some(v) = switch_row(
                ui,
                palette,
                i18n::t("记录保护判定", "Record protection log"),
                Some(i18n::t(
                    "写入数据目录 protection-log.csv，分享前请检查本地路径",
                    "Writes protection-log.csv in data folder; check paths before sharing",
                )),
                app.settings.protection_log,
                true,
                false,
            ) {
                let mut draft = app.settings.clone();
                draft.protection_log = v;
                commit(app, draft, SettingErrorTarget::Status, false);
            }
        },
    );

    // Card 2: Strict protected apps (up to 100 entries)
    let count_meta = format!(
        "{} / {}",
        app.settings.protected_apps.len(),
        logic::MAX_PROTECTED_APPS
    );
    settings_card(
        ui,
        palette,
        i18n::t("严格保护程序", "Strict Protected Apps"),
        Some(&count_meta),
        |ui| {
            let mut add_submitted = false;
            let mut browse_clicked = false;

            ui.column().w_fill().px(14).py(10).gap(8).children(|ui| {
                ui.text(i18n::t(
                    "前台命中任一路径即进入严格保护并卸载中键钩子（相对路径从数据目录解析）",
                    "Matching foreground apps enter strict DND and unhook middle-click (relative paths resolve from data folder)",
                ))
                .text_size(11.5)
                .text_color(palette.muted);

                ui.row().w_fill().gap(6).items_center().children(|ui| {
                    let composing = !ui.input().preedit.is_empty();
                    let input_resp = ui
                        .text_input(&mut app.settings_state.protected_input)
                        .placeholder(i18n::t(
                            "输入程序完整路径或相对路径",
                            "Enter full or relative executable path",
                        ))
                        .small()
                        .w_fill()
                        .response();
                    if input_resp.submitted() && !composing {
                        add_submitted = true;
                    }
                    if ui
                        .button(i18n::t("添加", "Add"))
                        .outline()
                        .small()
                        .clicked()
                    {
                        add_submitted = true;
                    }
                    let browse_tip = i18n::t("浏览程序文件…", "Browse executable…");
                    if ui
                        .button(browse_tip)
                        .icon(IconName::Folder)
                        .icon_only()
                        .outline()
                        .small()
                        .tooltip(browse_tip)
                        .clicked()
                    {
                        browse_clicked = true;
                    }
                });

                if !app.settings_state.protected_error.is_empty() {
                    ui.text(&app.settings_state.protected_error)
                        .text_size(12)
                        .text_color(palette.danger);
                }
            });

            if add_submitted {
                let raw = app.settings_state.protected_input.clone();
                logic::add_protected_app(app, raw, true);
            }
            if browse_clicked {
                logic::open_protected_app_dialog(app);
            }

            card_divider(ui, palette);

            if app.settings.protected_apps.is_empty() {
                ui.row().w_fill().px(14).py(10).children(|ui| {
                    ui.text(i18n::t(
                        "尚未添加严格保护的程序",
                        "No strict protected apps added",
                    ))
                    .text_size(12)
                    .text_color(palette.muted);
                });
            } else {
                let mut remove_idx = None;
                ui.column().w_fill().px(8).py(6).gap(2).children(|ui| {
                    for (idx, path) in app.settings.protected_apps.iter().enumerate() {
                        ui.key(("protected_app", idx), |ui| {
                            ui.row()
                                .w_fill()
                                .px(6)
                                .py(3)
                                .gap(6)
                                .items_center()
                                .rounded(palette.radius_sm)
                                .hover(|s| s.bg(palette.hover))
                                .children(|ui| {
                                    let text_resp = ui
                                        .text(path)
                                        .text_size(12)
                                        .text_color(palette.foreground)
                                        .w_fill()
                                        .truncate()
                                        .response();
                                    ui.tooltip(&text_resp, path);

                                    let rm_tip = format!("{}{path}", i18n::t("移除 ", "Remove "));
                                    if ui
                                        .button(&rm_tip)
                                        .icon(IconName::Close)
                                        .icon_only()
                                        .ghost()
                                        .small()
                                        .tooltip(&rm_tip)
                                        .clicked()
                                    {
                                        remove_idx = Some(idx);
                                    }
                                });
                        });
                    }
                });
                if let Some(idx) = remove_idx {
                    logic::remove_protected_app(app, idx);
                }
            }
        },
    );
}

// =============================================================================
// Tab 3 — Data & About
// =============================================================================

fn render_data_about_tab(app: &mut CpuiApp, ui: &mut Ui<'_>, palette: &FluentPalette) {
    // Card 1: Data & Backup
    settings_card(
        ui,
        palette,
        i18n::t("数据与备份", "Data & Backup"),
        None,
        |ui| {
            let data_path = paths::normal_path(&app.data_dir)
                .to_string_lossy()
                .into_owned();
            setting_row(
                ui,
                palette,
                i18n::t("数据目录", "Data folder"),
                None,
                true,
                |ui| {
                    let (_, pill_resp) = ui
                        .row()
                        .w(180)
                        .h(26)
                        .px(8)
                        .items_center()
                        .bg(palette.navigation)
                        .border(palette.hairline, palette.subtle_stroke)
                        .rounded(palette.radius_sm)
                        .children_with_response(|ui| {
                            ui.text(&data_path)
                                .text_size(12)
                                .text_color(palette.muted)
                                .w_fill()
                                .truncate();
                        });
                    ui.tooltip(&pill_resp, &data_path);

                    let open_tip = i18n::t("打开数据目录", "Open data folder");
                    if ui
                        .button(open_tip)
                        .icon(IconName::FolderOpen)
                        .icon_only()
                        .outline()
                        .small()
                        .tooltip(open_tip)
                        .clicked()
                    {
                        app.events.send(AppEvent::UiCommand(UiCommand::OpenDataDir));
                    }
                },
            );

            if let Some(v) = switch_row(
                ui,
                palette,
                i18n::t(
                    "新增项目优先使用相对路径",
                    "Prefer relative paths for new items",
                ),
                None,
                app.settings.relative_paths,
                true,
                true,
            ) {
                let mut draft = app.settings.clone();
                draft.relative_paths = v;
                commit(app, draft, SettingErrorTarget::Status, false);
            }

            let mut start_backup = false;
            let mut start_restore = false;
            let mut open_err_log = false;
            let has_error_log = app.settings_state.has_error_log;
            let dialog_busy = app.file_dialog_open();

            ui.row().w_fill().px(14).py(9).gap(8).children(|ui| {
                if ui
                    .button(i18n::t("备份数据库", "Backup database"))
                    .outline()
                    .small()
                    .w_fill()
                    .disabled(dialog_busy)
                    .clicked()
                {
                    start_backup = true;
                }
                if ui
                    .button(i18n::t("恢复备份", "Restore backup"))
                    .outline()
                    .small()
                    .w_fill()
                    .disabled(dialog_busy)
                    .clicked()
                {
                    start_restore = true;
                }
                if has_error_log
                    && ui
                        .button(i18n::t("查看错误日志", "View error log"))
                        .outline()
                        .small()
                        .w_fill()
                        .clicked()
                {
                    open_err_log = true;
                }
            });

            if start_backup {
                logic::open_backup_dialog(app);
            }
            if start_restore {
                logic::open_restore_dialog(app);
            }
            if open_err_log {
                if let Some(path) = diagnostics::error_log_path().filter(|p| p.exists()) {
                    let sink = app.events.clone();
                    std::thread::spawn(move || {
                        if let Err(err) = platform::reveal_file(&path) {
                            sink.send(AppEvent::Callback(Box::new(move |app| {
                                app.settings_state.status = err;
                            })));
                        }
                    });
                } else {
                    app.settings_state.has_error_log = false;
                }
            }
        },
    );

    // Card 2: About
    settings_card(ui, palette, i18n::t("关于", "About"), None, |ui| {
        let mut check_updates_clicked = false;
        let mut open_release_clicked = false;
        let mut dismiss_update_clicked = false;
        let mut open_url: Option<&'static str> = None;
        let mut copy_env_clicked = false;
        let mut open_legal_tab: Option<i32> = None;

        // App title + version badge + Check updates button
        ui.column().w_fill().px(14).py(10).gap(8).children(|ui| {
            ui.row()
                .w_fill()
                .gap(8)
                .justify_between()
                .items_center()
                .children(|ui| {
                    ui.column().w(Sizing::FILL).gap(2).children(|ui| {
                        ui.row().gap(6).items_center().children(|ui| {
                            ui.text("Raptim")
                                .text_size(15)
                                .font_semibold()
                                .text_color(palette.foreground);
                            ui.row()
                                .px(6)
                                .py(1)
                                .bg(palette.navigation)
                                .border(palette.hairline, palette.stroke)
                                .rounded(palette.radius_sm)
                                .children(|ui| {
                                    ui.text(format!("v{}", env!("CARGO_PKG_VERSION")))
                                        .text_size(11)
                                        .text_color(palette.muted);
                                });
                        });
                        ui.text(i18n::t(
                            "面向 Windows 的轻量本地启动器",
                            "Lightweight local launcher for Windows",
                        ))
                        .text_size(11.5)
                        .text_color(palette.muted);
                    });

                    let check_label = if app.settings_state.checking_update {
                        i18n::t("检查中…", "Checking…")
                    } else {
                        i18n::t("检查更新", "Check for updates")
                    };
                    if ui
                        .button(check_label)
                        .outline()
                        .small()
                        .loading(app.settings_state.checking_update)
                        .clicked()
                    {
                        check_updates_clicked = true;
                    }
                });

            // Transient dismissible update banner (auto-clears after 15s / tab-switch / close)
            if !app.settings_state.update_version.is_empty() {
                ui.row()
                    .w_fill()
                    .px(10)
                    .py(6)
                    .gap(6)
                    .items_center()
                    .bg(palette.selection)
                    .border(palette.hairline, palette.accent)
                    .rounded(palette.radius_md)
                    .children(|ui| {
                        let msg = format!(
                            "{}{}",
                            i18n::t("发现新版本：v", "New release: v"),
                            app.settings_state.update_version
                        );
                        ui.text(&msg)
                            .text_size(12)
                            .font_semibold()
                            .text_color(palette.foreground)
                            .w_fill()
                            .truncate();
                        if ui
                            .button(i18n::t("前往下载", "Download"))
                            .primary()
                            .small()
                            .clicked()
                        {
                            open_release_clicked = true;
                        }
                        let dismiss_tip = i18n::t("关闭提示", "Dismiss");
                        if ui
                            .button(dismiss_tip)
                            .icon(IconName::Close)
                            .icon_only()
                            .ghost()
                            .small()
                            .tooltip(dismiss_tip)
                            .clicked()
                        {
                            dismiss_update_clicked = true;
                        }
                    });
            }

            // External links + Copy env info
            ui.row().w_fill().gap(6).children(|ui| {
                if ui.button("GitHub").outline().small().w_fill().clicked() {
                    open_url = Some(URL_REPO);
                }
                if ui
                    .button(i18n::t("反馈问题", "Issues"))
                    .outline()
                    .small()
                    .w_fill()
                    .clicked()
                {
                    open_url = Some(URL_ISSUES);
                }
                if ui
                    .button(i18n::t("更新日志", "Changelog"))
                    .outline()
                    .small()
                    .w_fill()
                    .clicked()
                {
                    open_url = Some(URL_CHANGELOG);
                }
                if ui
                    .button(i18n::t("复制环境", "Copy env"))
                    .outline()
                    .small()
                    .w_fill()
                    .clicked()
                {
                    copy_env_clicked = true;
                }
            });
        });

        card_divider(ui, palette);

        // License & Third-Party modals row
        ui.row()
            .w_fill()
            .px(14)
            .py(8)
            .gap(8)
            .justify_between()
            .items_center()
            .children(|ui| {
                ui.column().w(Sizing::FILL).gap(2).children(|ui| {
                    ui.text("GPL-3.0-only")
                        .text_size(12.5)
                        .font_semibold()
                        .text_color(palette.foreground);
                    ui.text("Copyright (C) 2026 KHWLGH")
                        .text_size(11)
                        .text_color(palette.muted);
                });
                ui.row().gap(6).children(|ui| {
                    if ui
                        .button(i18n::t("许可证", "License"))
                        .outline()
                        .small()
                        .w(88)
                        .clicked()
                    {
                        open_legal_tab = Some(0);
                    }
                    if ui
                        .button(i18n::t("第三方组件", "Third-party"))
                        .outline()
                        .small()
                        .w(96)
                        .clicked()
                    {
                        open_legal_tab = Some(1);
                    }
                });
            });

        card_divider(ui, palette);

        // Clean Rust + CPUI (Apache-2.0) technology attribution footer (NO AboutSlint).
        ui.row().w_fill().px(10).py(8).gap(8).children(|ui| {
            let (_, rust_resp) = ui
                .column()
                .w(Sizing::FILL)
                .px(10)
                .py(10)
                .gap(3)
                .center()
                .rounded(palette.radius_md)
                .bg(palette.navigation)
                .border(palette.hairline, palette.subtle_stroke)
                .hover(|s| s.bg(palette.hover))
                .children_with_response(|ui| {
                    ui.icon(IconName::Terminal)
                        .size(18)
                        .text_color(palette.foreground);
                    ui.text(format!("Rust {}", logic::rust_version()))
                        .text_size(12.5)
                        .font_semibold()
                        .text_color(palette.foreground);
                    ui.text("rust-lang.org")
                        .text_size(11)
                        .text_color(palette.muted);
                });
            ui.tooltip(&rust_resp, URL_RUST);
            if rust_resp.hovered() {
                ui.set_cursor(CursorIcon::Pointer);
            }
            if rust_resp.clicked() {
                open_url = Some(URL_RUST);
            }

            let (_, cpui_resp) = ui
                .column()
                .w(Sizing::FILL)
                .px(10)
                .py(10)
                .gap(3)
                .center()
                .rounded(palette.radius_md)
                .bg(palette.navigation)
                .border(palette.hairline, palette.subtle_stroke)
                .hover(|s| s.bg(palette.hover))
                .children_with_response(|ui| {
                    ui.icon(IconName::Sparkle)
                        .size(18)
                        .text_color(palette.accent);
                    ui.text("CPUI 0.4.0")
                        .text_size(12.5)
                        .font_semibold()
                        .text_color(palette.foreground);
                    ui.text("Apache-2.0 · CPU Renderer")
                        .text_size(11)
                        .text_color(palette.muted);
                });
            ui.tooltip(&cpui_resp, URL_CPUI);
            if cpui_resp.hovered() {
                ui.set_cursor(CursorIcon::Pointer);
            }
            if cpui_resp.clicked() {
                open_url = Some(URL_CPUI);
            }
        });

        if check_updates_clicked {
            logic::start_update_check(app);
        }
        if open_release_clicked && let Some(url) = app.settings_state.update_release_url.clone() {
            logic::dismiss_update_notice(app, false);
            logic::open_external_url(app, url);
        }
        if dismiss_update_clicked {
            logic::dismiss_update_notice(app, true);
        }
        if let Some(url) = open_url {
            logic::open_external_url(app, url.to_string());
        }
        if copy_env_clicked {
            match platform::set_clipboard_text(&logic::environment_summary()) {
                Ok(()) => {
                    app.settings_state.status =
                        i18n::t("已复制环境信息", "Environment info copied").into();
                }
                Err(err) => {
                    app.settings_state.status =
                        format!("{}: {err}", i18n::t("复制失败", "Copy failed"));
                }
            }
        }
        if let Some(tab) = open_legal_tab {
            app.settings_state.open_legal(tab);
        }
    });
}

// =============================================================================
// Modals & Status Bar
// =============================================================================

fn render_restore_confirm_modal(app: &mut CpuiApp, ui: &mut Ui<'_>, palette: &FluentPalette) {
    let counts = app.pending_import.as_ref().map(|p| p.counts());
    let mut confirm = false;
    let mut cancel = false;

    ui.column()
        .fill()
        .p(18)
        .center()
        .bg(palette.scrim)
        .children(|ui| {
            ui.column()
                .w_fill()
                .max_w(360)
                .p(16)
                .gap(10)
                .bg(palette.elevated)
                .border(palette.hairline, palette.elevated_stroke)
                .rounded(palette.radius_lg)
                .children(|ui| {
                    ui.text(i18n::t("确认恢复备份？", "Restore backup?"))
                        .text_size(14)
                        .font_semibold()
                        .text_color(palette.foreground);

                    if let Some((collections, entries)) = counts {
                        let summary = if i18n::is_en() {
                            format!(
                                "Will restore {collections} group(s)/category(ies) and {entries} item(s)."
                            )
                        } else {
                            format!("将恢复 {collections} 个分组/分类、{entries} 个项目。")
                        };
                        ui.row()
                            .w_fill()
                            .px(10)
                            .py(7)
                            .bg(palette.navigation)
                            .border(palette.hairline, palette.subtle_stroke)
                            .rounded(palette.radius_sm)
                            .children(|ui| {
                                ui.text(&summary)
                                    .text_size(12.5)
                                    .font_semibold()
                                    .text_color(palette.foreground);
                            });
                    }

                    ui.text(i18n::t(
                        "当前分组、项目、图标与设置将被替换，本机窗口位置、停靠与置顶状态保持不变。建议先备份当前数据。",
                        "Current groups, items, icons, and settings will be replaced atomically while preserving local window position, docking, and always-on-top state.",
                    ))
                    .text_size(12)
                    .text_color(palette.muted);

                    ui.row().w_fill().gap(8).justify_end().children(|ui| {
                        if ui.button(i18n::t("取消", "Cancel")).outline().small().clicked() {
                            cancel = true;
                        }
                        if ui
                            .button(i18n::t("确认恢复", "Restore"))
                            .primary()
                            .small()
                            .clicked()
                        {
                            confirm = true;
                        }
                    });
                });
        });

    if cancel {
        logic::cancel_restore(app);
    } else if confirm {
        app.defer_control(|app, ctrl| {
            if let Err(err) = logic::apply_restore(app, ctrl) {
                app.settings_state.status = err;
            }
        });
    }
}

fn render_legal_modal(app: &mut CpuiApp, ui: &mut Ui<'_>, palette: &FluentPalette) {
    let mut next_tab = app.settings_state.legal_tab.clamp(0, 1);
    let mut copy_license = false;
    let mut close_modal = false;

    // Ensure lazy cache is populated for active tab.
    if next_tab == 0 && app.settings_state.legal_license_lines.is_empty() {
        app.settings_state.legal_license_lines = logic::license_text().lines().collect();
    } else if next_tab == 1 && app.settings_state.legal_notices_lines.is_empty() {
        app.settings_state.legal_notices_lines =
            logic::third_party_notices_text().lines().collect();
    }

    ui.column()
        .fill()
        .p(12)
        .bg(palette.scrim)
        .children(|ui| {
            ui.column()
                .fill()
                .p(12)
                .gap(8)
                .bg(palette.elevated)
                .border(palette.hairline, palette.elevated_stroke)
                .rounded(palette.radius_lg)
                .children(|ui| {
                    // Header tabs + Copy + Close
                    ui.row().w_fill().gap(6).items_center().children(|ui| {
                        ui.segmented(&mut next_tab)
                            .small()
                            .aria_label(i18n::t("许可与声明", "License and notices"))
                            .children(|g| {
                                g.item(0, i18n::t("GPL-3.0 许可证", "GPL-3.0"));
                                g.item(1, i18n::t("第三方组件", "Third-party"));
                            });
                        ui.spacer();
                        if next_tab == 0
                            && ui
                                .button(i18n::t("复制全文", "Copy"))
                                .outline()
                                .small()
                                .clicked()
                        {
                            copy_license = true;
                        } else if next_tab == 1 {
                            let toggle_label = if app.settings_state.legal_show_raw_notices {
                                i18n::t("组件清单", "Summary")
                            } else {
                                i18n::t("完整原文", "Full text")
                            };
                            if ui.button(toggle_label).outline().small().clicked() {
                                app.settings_state.legal_show_raw_notices =
                                    !app.settings_state.legal_show_raw_notices;
                            }
                        }
                        let close = i18n::t("关闭", "Close");
                        if ui
                            .button(close)
                            .icon(IconName::Close)
                            .icon_only()
                            .ghost()
                            .small()
                            .tooltip(close)
                            .clicked()
                        {
                            close_modal = true;
                        }
                    });

                    // Body
                    if next_tab == 0 {
                        let lines = &app.settings_state.legal_license_lines;
                        ui.column()
                            .fill()
                            .p(6)
                            .bg(palette.canvas)
                            .border(palette.hairline, palette.subtle_stroke)
                            .rounded(palette.radius_md)
                            .children(|ui| {
                                ui.scroll()
                                    .flex_row()
                                    .fill()
                                    .scrollbar(Scrollbar::Auto)
                                    .children(|ui| {
                                        ui.list(lines.len())
                                            .row_height(17)
                                            .w(580)
                                            .h_fill()
                                            .scrollbar(Scrollbar::Auto)
                                            .show(|ui, row| {
                                                ui.text(lines[row])
                                                    .mono()
                                                    .text_size(11)
                                                    .text_color(palette.foreground);
                                            });
                                    });
                            });
                    } else if app.settings_state.legal_show_raw_notices {
                        let lines = &app.settings_state.legal_notices_lines;
                        ui.column()
                            .fill()
                            .p(6)
                            .bg(palette.canvas)
                            .border(palette.hairline, palette.subtle_stroke)
                            .rounded(palette.radius_md)
                            .children(|ui| {
                                ui.list(lines.len())
                                    .estimated_row_height(18)
                                    .fill()
                                    .scrollbar(Scrollbar::Auto)
                                    .show(|ui, row| {
                                        ui.text(lines[row])
                                            .mono()
                                            .text_size(11)
                                            .text_color(palette.foreground);
                                    });
                            });
                    } else {
                        let entries = logic::third_party_entries();
                        ui.scroll()
                            .fill()
                            .p(6)
                            .gap(6)
                            .bg(palette.canvas)
                            .border(palette.hairline, palette.subtle_stroke)
                            .rounded(palette.radius_md)
                            .scrollbar(Scrollbar::Auto)
                            .children(|ui| {
                                for entry in entries {
                                    ui.column()
                                        .w_fill()
                                        .px(10)
                                        .py(7)
                                        .gap(3)
                                        .bg(palette.navigation)
                                        .border(palette.hairline, palette.subtle_stroke)
                                        .rounded(palette.radius_md)
                                        .children(|ui| {
                                            ui.row()
                                                .w_fill()
                                                .gap(6)
                                                .items_center()
                                                .children(|ui| {
                                                    ui.text(entry.name)
                                                        .text_size(12.5)
                                                        .font_semibold()
                                                        .text_color(palette.foreground);
                                                    ui.text(entry.version)
                                                        .text_size(11.5)
                                                        .text_color(palette.muted);
                                                    ui.spacer();
                                                    ui.text(entry.license)
                                                        .text_size(11)
                                                        .text_color(palette.accent);
                                                });
                                            ui.text(i18n::t(entry.detail_zh, entry.detail_en))
                                                .text_size(11.5)
                                                .text_color(palette.muted);
                                        });
                                }
                            });

                        ui.text(i18n::t(
                            "其余传递依赖均采用与 GPL-3.0-only 兼容的宽松开源许可。运行期提取的本机与网页图标仅保存在本地数据库中，不随软件分发。",
                            "All other transitive dependencies use permissive licenses compatible with GPL-3.0-only. Icons extracted at runtime stay in your local database and are not redistributed.",
                        ))
                        .text_size(11)
                        .text_color(palette.muted);
                    }
                });
        });

    if close_modal {
        app.settings_state.close_legal();
    } else if next_tab != app.settings_state.legal_tab {
        app.settings_state.open_legal(next_tab);
    }
    if copy_license {
        match platform::set_clipboard_text(logic::license_text()) {
            Ok(()) => {
                app.settings_state.status =
                    i18n::t("已复制 GPL-3.0 许可证全文", "GPL-3.0 license copied").into();
            }
            Err(err) => {
                app.settings_state.status =
                    format!("{}: {err}", i18n::t("复制失败", "Copy failed"));
            }
        }
    }
}

fn render_status_toast(app: &mut CpuiApp, ui: &mut Ui<'_>, palette: &FluentPalette) {
    let mut dismiss = false;
    ui.row()
        .absolute()
        .left(14)
        .right(14)
        .bottom(10)
        .px(10)
        .py(7)
        .gap(8)
        .items_center()
        .bg(palette.elevated)
        .border(palette.hairline, palette.elevated_stroke)
        .rounded(palette.radius_md)
        .children(|ui| {
            ui.text(&app.settings_state.status)
                .text_size(12)
                .text_color(palette.foreground)
                .w_fill();
            let close = i18n::t("关闭提示", "Dismiss");
            if ui
                .button(close)
                .icon(IconName::Close)
                .icon_only()
                .ghost()
                .small()
                .tooltip(close)
                .clicked()
            {
                dismiss = true;
            }
        });
    if dismiss {
        app.settings_state.status.clear();
    }
}
