//! SettingsWindow Tab 1 — Summon & Window (Keyboard Summon, Mouse Summon, Summon Position &
//! Edge Docking, Window & Pin).

use super::{
    DelaySliderSpec, card_divider, commit, delay_slider_row,
    logic::{self, SettingErrorTarget},
    settings_card, stepper_button, strip_width_value_box, switch_row,
};
use crate::state::{AppEvent, CpuiApp, UiCommand};
use crate::theme::FluentPalette;
use crate::ui_helpers;
use cpui::Ui;
use raptim_core::{hotkey, i18n, model::Settings};

pub(super) fn should_show_unregistered_hotkey_warning(
    hotkey_enabled: bool,
    policy_allows: bool,
    recording_any: bool,
    registration_failed: bool,
) -> bool {
    hotkey_enabled && policy_allows && !recording_any && registration_failed
}

#[inline(never)]
pub(super) fn render_summon_window_tab(
    app: &mut CpuiApp,
    ui: &mut Ui<'_>,
    palette: &FluentPalette,
) {
    // Card 1: Keyboard Summon
    settings_card(
        ui,
        palette,
        i18n::t("键盘呼出", "Keyboard Summon"),
        None,
        &mut |ui| {
            let recording_any = app.settings_state.recording_hotkey
                || app.settings_state.recording_pin_shortcut
                || app.editor_state.recording_keystroke;
            let show_warning = !app.settings_state.hotkey_error.is_empty()
                || should_show_unregistered_hotkey_warning(
                    app.settings.hotkey_enabled,
                    app.policy.hotkey_enabled(),
                    recording_any,
                    app.hotkey
                        .as_ref()
                        .is_some_and(|hk| hk.is_registration_failed()),
                );
            if let Some(v) = switch_row(
                ui,
                palette,
                i18n::t("启用呼出热键", "Enable global hotkey"),
                None,
                app.settings.hotkey_enabled,
                true,
                app.settings.hotkey_enabled || show_warning,
            ) {
                let mut draft = app.settings.clone();
                draft.hotkey_enabled = v;
                if !v {
                    logic::stop_recording(app);
                }
                commit(app, draft, SettingErrorTarget::Hotkey, v);
            }

            if app.settings.hotkey_enabled {
                let recording = app.settings_state.recording_hotkey;
                let rec_label = if recording {
                    i18n::t("按组合键 · Esc", "Press keys · Esc").to_string()
                } else {
                    app.settings.hotkey.clone()
                };
                ui_helpers::setting_row_210(
                    ui,
                    palette,
                    i18n::t("呼出热键", "Global hotkey"),
                    None,
                    show_warning,
                    &mut |ui| {
                        let rec_btn = ui.button(&rec_label).w_fill();
                        let rec_btn = if recording {
                            rec_btn.primary()
                        } else {
                            rec_btn.outline()
                        };
                        if rec_btn.clicked() {
                            logic::begin_recording(app, false);
                        }
                        let reset_width = (76.0 * ui.theme().text_scale.max(1.0)).ceil();
                        if ui
                            .button(i18n::t("恢复默认", "Reset"))
                            .outline()
                            .w(reset_width)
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
            } else if should_show_unregistered_hotkey_warning(
                app.settings.hotkey_enabled,
                app.policy.hotkey_enabled(),
                recording_any,
                app.hotkey
                    .as_ref()
                    .is_some_and(|hk| hk.is_registration_failed()),
            ) {
                ui.row()
                    .w_fill()
                    .px(14)
                    .py(4)
                    .gap(8)
                    .items_center()
                    .children(|ui| {
                        ui.text(i18n::t(
                            "当前呼出热键未注册，可能已被其他程序占用。",
                            "Global hotkey is not registered; it may be occupied by another app.",
                        ))
                        .text_size(12)
                        .text_color(palette.danger)
                        .w_fill();
                        if ui
                            .button(i18n::t("重试", "Retry"))
                            .outline()
                            .small()
                            .clicked()
                        {
                            commit(app, app.settings.clone(), SettingErrorTarget::Hotkey, true);
                        }
                    });
            }
        },
    );

    // Card 2: Mouse Summon
    settings_card(
        ui,
        palette,
        i18n::t("鼠标呼出", "Mouse Summon"),
        None,
        &mut |ui| {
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
                ui_helpers::setting_row_210(
                    ui,
                    palette,
                    i18n::t("触发方式", "Trigger mode"),
                    None,
                    true,
                    &mut |ui| {
                        if ui
                            .segmented(&mut long_press)
                            .w_fill()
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
                ui_helpers::setting_row_210(
                    ui,
                    palette,
                    i18n::t("生效范围", "Scope"),
                    None,
                    true,
                    &mut |ui| {
                        if ui
                            .segmented(&mut scope)
                            .w_fill()
                            .aria_label(i18n::t("生效范围", "Scope"))
                            .children(|g| {
                                g.item(
                                    Settings::MIDDLE_CLICK_SCOPE_GLOBAL,
                                    i18n::t("全局", "Anywhere"),
                                );
                                g.item(
                                    Settings::MIDDLE_CLICK_SCOPE_DESKTOP_TASKBAR,
                                    i18n::t("桌面与任务栏", "Desktop"),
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

            if let Some(v) = switch_row(
                ui,
                palette,
                i18n::t(
                    "双击桌面空白处呼出与隐藏",
                    "Double-click blank desktop to summon",
                ),
                Some(i18n::t(
                    "仅在桌面空白处生效，不影响双击打开桌面图标",
                    "Only on blank desktop space; desktop icons work normally",
                )),
                app.settings.double_click_desktop_summon,
                true,
                true,
            ) {
                let mut draft = app.settings.clone();
                draft.double_click_desktop_summon = v;
                commit(app, draft, SettingErrorTarget::Status, false);
            }

            if let Some(v) = switch_row(
                ui,
                palette,
                i18n::t(
                    "双击任务栏空白处呼出与隐藏",
                    "Double-click blank taskbar to summon",
                ),
                Some(i18n::t(
                    "仅在任务栏空白处生效，不影响任务栏按钮与托盘",
                    "Only on blank taskbar space; taskbar buttons and tray work normally",
                )),
                app.settings.double_click_taskbar_summon,
                true,
                false,
            ) {
                let mut draft = app.settings.clone();
                draft.double_click_taskbar_summon = v;
                commit(app, draft, SettingErrorTarget::Status, false);
            }
        },
    );

    // Card 3: Summon Position & Edge Docking
    settings_card(
        ui,
        palette,
        i18n::t("呼出位置与贴边收纳", "Summon Position & Edge Docking"),
        None,
        &mut |ui| {
            let mut summon_pos = app.settings.effective_summon_position();
            ui_helpers::setting_row_210(
                ui,
                palette,
                i18n::t("呼出位置", "Summon position"),
                None,
                true,
                &mut |ui| {
                    if ui
                        .segmented(&mut summon_pos)
                        .w_fill()
                        .aria_label(i18n::t("呼出位置", "Summon position"))
                        .children(|g| {
                            g.item(
                                Settings::SUMMON_POSITION_REMEMBER,
                                i18n::t("上次位置", "Last"),
                            );
                            g.item(
                                Settings::SUMMON_POSITION_CURSOR_SCREEN,
                                i18n::t("屏幕居中", "Center"),
                            );
                            g.item(
                                Settings::SUMMON_POSITION_AT_CURSOR,
                                i18n::t("跟随光标", "Cursor"),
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
                if let Some(v) = switch_row(
                    ui,
                    palette,
                    i18n::t("保持贴边/四角收纳位置", "Keep docked edge/corner position"),
                    Some(i18n::t(
                        "呼出可居中或跟随光标，隐藏后回到原收纳边/角；手动拖离或重停靠时更新",
                        "Summon to center/cursor and return to saved edge/corner on hide; manual drag updates it",
                    )),
                    app.settings.keep_dock_on_summon,
                    true,
                    true,
                ) {
                    let mut draft = app.settings.clone();
                    draft.keep_dock_on_summon = v;
                    commit(app, draft, SettingErrorTarget::Status, false);
                }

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
                        "物理像素；关闭后悬停边缘仍可展开",
                        "Physical px; hover expands when off",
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
                ui_helpers::setting_row_210(
                    ui,
                    palette,
                    i18n::t("露边宽度", "Strip width"),
                    Some(strip_desc),
                    true,
                    &mut |ui| {
                        let resp = ui
                            .slider(&mut draft_width, 1u32..=12u32)
                            .step(1)
                            .w(96)
                            .min_h(28)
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
                        } else if !resp.pressed() {
                            app.settings_state.strip_width_draft = None;
                        }
                        let shown_w = app
                            .settings_state
                            .strip_width_draft
                            .unwrap_or(applied_width);
                        ui.row().w(108).h(28).gap(4).items_center().children(|ui| {
                            if stepper_button(
                                ui,
                                palette,
                                "−",
                                i18n::t("减小露边宽度", "Decrease strip width"),
                                strip_vis && applied_width > 1,
                            ) {
                                let mut draft = app.settings.clone();
                                draft.edge_strip_width_px = applied_width.saturating_sub(1).max(1);
                                commit(app, draft, SettingErrorTarget::Status, false);
                            }
                            strip_width_value_box(ui, palette, shown_w, strip_vis);
                            if stepper_button(
                                ui,
                                palette,
                                "+",
                                i18n::t("增大露边宽度", "Increase strip width"),
                                strip_vis && applied_width < 12,
                            ) {
                                let mut draft = app.settings.clone();
                                draft.edge_strip_width_px = (applied_width + 1).min(12);
                                commit(app, draft, SettingErrorTarget::Status, false);
                            }
                        });
                    },
                );

                // Dedicated hover reveal switch paired with continuous delay slider (`0..=1000 ms`, 20 ms step).
                let hover_reveal = app.settings.edge_hover_reveal;
                if let Some(v) = switch_row(
                    ui,
                    palette,
                    i18n::t("悬停边缘呼出", "Hover to reveal"),
                    Some(i18n::t(
                        "关闭后仅通过热键、鼠标或托盘主动呼出",
                        "When off, summon manually via hotkey, mouse, or tray",
                    )),
                    hover_reveal,
                    true,
                    true,
                ) {
                    let mut draft = app.settings.clone();
                    draft.edge_hover_reveal = v;
                    commit(app, draft, SettingErrorTarget::Status, false);
                }

                let scope_label = i18n::t("四角停靠呼出范围", "Corner reveal area");
                let mut corner_only = app.settings.corner_reveal_only;
                ui_helpers::setting_row_210(ui, palette, scope_label, None, true, &mut |ui| {
                    ui.row().w_fill().disabled(!hover_reveal).children(|ui| {
                        if ui
                            .segmented(&mut corner_only)
                            .w_fill()
                            .aria_label(scope_label)
                            .children(|g| {
                                g.item(true, i18n::t("仅角落", "Corner only"));
                                g.item(false, i18n::t("角落及相邻侧边", "Corner + side"));
                            })
                        {
                            let mut draft = app.settings.clone();
                            draft.corner_reveal_only = corner_only;
                            commit(app, draft, SettingErrorTarget::Status, false);
                        }
                    });
                });

                let applied_reveal = app.settings.edge_reveal_delay_ms;
                if let Some(next_ms) = delay_slider_row(
                    ui,
                    palette,
                    DelaySliderSpec {
                        label: i18n::t("悬停呼出延迟", "Hover reveal delay"),
                        description: None,
                        min: Settings::EDGE_REVEAL_DELAY_MIN_MS,
                        max: Settings::EDGE_REVEAL_DELAY_MAX_MS,
                        step: Settings::EDGE_REVEAL_DELAY_STEP_MS,
                        default: Settings::DEFAULT_EDGE_REVEAL_DELAY_MS,
                        dec_tooltip: i18n::t("缩短悬停呼出延迟", "Decrease reveal delay"),
                        inc_tooltip: i18n::t("延长悬停呼出延迟", "Increase reveal delay"),
                        enabled: hover_reveal,
                        divider: true,
                    },
                    applied_reveal,
                    &mut app.settings_state.edge_reveal_delay_draft,
                ) {
                    let mut draft = app.settings.clone();
                    draft.edge_reveal_delay_ms = next_ms;
                    commit(app, draft, SettingErrorTarget::Status, false);
                }

                // Collapse delay slider (`100..=2000 ms`, 50 ms step).
                let applied_collapse = app.settings.edge_collapse_delay_ms;
                if let Some(next_ms) = delay_slider_row(
                    ui,
                    palette,
                    DelaySliderSpec {
                        label: i18n::t("收起延迟", "Collapse delay"),
                        description: None,
                        min: Settings::EDGE_COLLAPSE_DELAY_MIN_MS,
                        max: Settings::EDGE_COLLAPSE_DELAY_MAX_MS,
                        step: Settings::EDGE_COLLAPSE_DELAY_STEP_MS,
                        default: Settings::DEFAULT_EDGE_COLLAPSE_DELAY_MS,
                        dec_tooltip: i18n::t("缩短收起延迟", "Decrease collapse delay"),
                        inc_tooltip: i18n::t("延长收起延迟", "Increase collapse delay"),
                        enabled: true,
                        divider: false,
                    },
                    applied_collapse,
                    &mut app.settings_state.edge_collapse_delay_draft,
                ) {
                    let mut draft = app.settings.clone();
                    draft.edge_collapse_delay_ms = next_ms;
                    commit(app, draft, SettingErrorTarget::Status, false);
                }
            } else {
                app.settings_state.strip_width_draft = None;
                app.settings_state.edge_reveal_delay_draft = None;
                app.settings_state.edge_collapse_delay_draft = None;
            }
        },
    );

    // Card 4: Window & Pin
    settings_card(
        ui,
        palette,
        i18n::t("窗口与固定", "Window & Pin"),
        None,
        &mut |ui| {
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
                if !v {
                    logic::stop_recording(app);
                }
                commit(app, draft, SettingErrorTarget::PinShortcut, false);
            }

            if app.settings.pin_shortcut_enabled {
                let recording = app.settings_state.recording_pin_shortcut;
                let rec_label = if recording {
                    i18n::t("按按键 · Esc", "Press key · Esc").to_string()
                } else {
                    app.settings.pin_shortcut.clone()
                };
                ui_helpers::setting_row_210(
                    ui,
                    palette,
                    i18n::t("固定快捷键", "Pin shortcut"),
                    None,
                    true,
                    &mut |ui| {
                        let rec_btn = ui.button(&rec_label).w_fill();
                        let rec_btn = if recording {
                            rec_btn.primary()
                        } else {
                            rec_btn.outline()
                        };
                        if rec_btn.clicked() {
                            logic::begin_recording(app, true);
                        }
                        let reset_width = (76.0 * ui.theme().text_scale.max(1.0)).ceil();
                        if ui
                            .button(i18n::t("恢复默认", "Reset"))
                            .outline()
                            .w(reset_width)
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

            ui_helpers::setting_row_210(
                ui,
                palette,
                i18n::t("主窗口位置", "Main window position"),
                None,
                false,
                &mut |ui| {
                    if ui
                        .button(i18n::t("恢复窗口位置", "Restore window position"))
                        .outline()
                        .w_fill()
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
