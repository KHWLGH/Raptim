//! SettingsWindow Tab 0 — General (Appearance, View, Launch & System, Search & Mouse).

use super::{
    DelaySliderSpec, commit, delay_slider_row, logic::SettingErrorTarget, scale_percent_box,
    settings_card, stepper_button, switch_row,
};
use crate::state::CpuiApp;
use crate::theme::FluentPalette;
use crate::ui_helpers;
use cpui::{IconName, Ui};
use raptim_core::{
    i18n,
    model::{
        DEFAULT_UI_SCALE_PERCENT, LayoutMode, Settings, UI_SCALE_UI_MAX_PERCENT,
        UI_SCALE_UI_MIN_PERCENT, step_ui_scale_percent,
    },
};

#[inline(never)]
pub(super) fn render_general_tab(app: &mut CpuiApp, ui: &mut Ui<'_>, palette: &FluentPalette) {
    // Card 1: Appearance
    settings_card(
        ui,
        palette,
        i18n::t("外观", "Appearance"),
        None,
        &mut |ui| {
            // Theme mode
            let mut theme_mode = app.settings.theme_mode.min(2);
            ui_helpers::setting_row_210(
                ui,
                palette,
                i18n::t("外观主题", "Theme"),
                None,
                true,
                &mut |ui| {
                    if ui
                        .segmented(&mut theme_mode)
                        .w_fill()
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
            ui_helpers::setting_row_210(
                ui,
                palette,
                i18n::t("界面语言", "Language"),
                None,
                true,
                &mut |ui| {
                    if ui
                        .segmented(&mut lang)
                        .w_fill()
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

            scale_row(app, ui, palette, ScaleTarget::Interface);
            font_row(app, ui, palette);
            scale_row(app, ui, palette, ScaleTarget::Text);

            let mut centered = app.settings.center_category_names;
            let label = i18n::t("分类名称对齐", "Category alignment");
            ui_helpers::setting_row_210(ui, palette, label, None, true, &mut |ui| {
                if ui
                    .segmented(&mut centered)
                    .w_fill()
                    .aria_label(label)
                    .children(|g| {
                        g.item(false, i18n::t("左对齐", "Left"));
                        g.item(true, i18n::t("居中", "Center"));
                    })
                {
                    let mut draft = app.settings.clone();
                    draft.center_category_names = centered;
                    commit(app, draft, SettingErrorTarget::Status, false);
                }
            });

            // Seamless borderless workspace (`hide_workspace_frame`)
            if let Some(v) = switch_row(
                ui,
                palette,
                i18n::t(
                    "隐藏内容区边框（一体背景）",
                    "Hide workspace border (seamless background)",
                ),
                None,
                app.settings.hide_workspace_frame,
                true,
                false,
            ) {
                let mut draft = app.settings.clone();
                draft.hide_workspace_frame = v;
                commit(app, draft, SettingErrorTarget::Status, false);
            }
        },
    );

    // Card 2: View
    settings_card(ui, palette, i18n::t("视图", "View"), None, &mut |ui| {
        // Global default view mode (used by collections without an independent override)
        let mut default_mode = app.settings.default_layout_mode();
        ui_helpers::setting_row_210(
            ui,
            palette,
            i18n::t("默认视图模式", "Default view mode"),
            None,
            true,
            &mut |ui| {
                if ui
                    .segmented(&mut default_mode)
                    .w_fill()
                    .aria_label(i18n::t("默认视图模式", "Default view mode"))
                    .children(|g| {
                        g.item(LayoutMode::IconGrid, i18n::t("图标", "Grid"));
                        g.item(LayoutMode::Tile, i18n::t("平铺", "Tile"));
                        g.item(LayoutMode::RegularList, i18n::t("列表", "List"));
                        g.item(LayoutMode::CompactList, i18n::t("紧凑", "Slim"));
                    })
                {
                    let mut draft = app.settings.clone();
                    draft.set_default_layout_mode(default_mode);
                    commit(app, draft, SettingErrorTarget::Status, false);
                }
            },
        );

        // Global default icon size (shown when default view is icon grid)
        if default_mode == LayoutMode::IconGrid {
            let mut default_icon_size = app.settings.icon_size.min(2);
            ui_helpers::setting_row_210(
                ui,
                palette,
                i18n::t("默认图标大小", "Default icon size"),
                None,
                true,
                &mut |ui| {
                    if ui
                        .segmented(&mut default_icon_size)
                        .w_fill()
                        .aria_label(i18n::t("默认图标大小", "Default icon size"))
                        .children(|g| {
                            g.item(0u8, i18n::t("小", "Small"));
                            g.item(1u8, i18n::t("中", "Medium"));
                            g.item(2u8, i18n::t("大", "Large"));
                        })
                    {
                        let mut draft = app.settings.clone();
                        draft.icon_size = default_icon_size;
                        commit(app, draft, SettingErrorTarget::Status, false);
                    }
                },
            );
        }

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

        // Single-line icon labels (icon mode)
        if let Some(v) = switch_row(
            ui,
            palette,
            i18n::t(
                "图标名称单行显示（图标模式）",
                "Single-line icon labels (grid view)",
            ),
            Some(i18n::t(
                "统一行高与间距，超长标题自动省略，悬停可看全称",
                "Uniform compact rows with ellipsis; hover shows the full name",
            )),
            app.settings.single_line_icon_labels,
            app.settings.show_icon_labels,
            true,
        ) {
            let mut draft = app.settings.clone();
            draft.single_line_icon_labels = v;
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
            true,
        ) {
            let mut draft = app.settings.clone();
            draft.hide_category_rail = v;
            commit(app, draft, SettingErrorTarget::Status, false);
        }

        // Per-collection view overrides note & reset
        ui.column().w_fill().gap(8).px(14).pt(8).pb(10).children(|ui| {
            ui_helpers::text_styled(
                ui,
                i18n::t(
                    "「视图」菜单与 Ctrl+滚轮仅调整当前分类（瀑布流下为当前分组）的视图；以上默认视图模式、图标大小与图标名称为未单独设置分类的全局默认。",
                    "The View menu and Ctrl+wheel only change the current category (or group in waterfall mode); default view mode, icon size, and icon labels above apply to categories without their own override.",
                ),
                11.5,
                false,
                palette.muted,
            );
            if !app.settings.collection_views.is_empty()
                && ui
                    .button(i18n::t("重置各分类独立视图", "Reset per-category views"))
                    .outline()
                    .clicked()
            {
                let mut draft = app.settings.clone();
                draft.collection_views.clear();
                commit(app, draft, SettingErrorTarget::Status, false);
            }
        });
    });

    // Card 3: Launch & System
    settings_card(
        ui,
        palette,
        i18n::t("启动与系统", "Launch & System"),
        None,
        &mut |ui| {
            // Launch mode
            let mut dbl = app.settings.double_click;
            ui_helpers::setting_row_210(
                ui,
                palette,
                i18n::t("启动方式", "Launch mode"),
                None,
                true,
                &mut |ui| {
                    if ui
                        .segmented(&mut dbl)
                        .w_fill()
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

            // Skip entry delete confirmation
            if let Some(v) = switch_row(
                ui,
                palette,
                i18n::t(
                    "删除项目时不弹出确认提示",
                    "Delete items without confirmation",
                ),
                Some(i18n::t(
                    "删除后仍可通过底部提示在 8 秒内撤销；删除分组或分类仍需确认",
                    "Deleted items can still be undone for 8 seconds; deleting groups or categories still asks to confirm",
                )),
                app.settings.skip_entry_delete_confirm,
                true,
                true,
            ) {
                let mut draft = app.settings.clone();
                draft.skip_entry_delete_confirm = v;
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

    // Card 4: Search & Mouse
    settings_card(
        ui,
        palette,
        i18n::t("搜索与鼠标", "Search & Mouse"),
        None,
        &mut |ui| {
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
                let applied = app.settings.hover_delay_ms;
                if let Some(next_ms) = delay_slider_row(
                    ui,
                    palette,
                    DelaySliderSpec {
                        label: i18n::t("悬停延迟", "Hover delay"),
                        description: None,
                        min: Settings::HOVER_DELAY_MIN_MS,
                        max: Settings::HOVER_DELAY_MAX_MS,
                        step: Settings::HOVER_DELAY_STEP_MS,
                        default: Settings::DEFAULT_HOVER_DELAY_MS,
                        dec_tooltip: i18n::t("缩短悬停延迟", "Decrease hover delay"),
                        inc_tooltip: i18n::t("延长悬停延迟", "Increase hover delay"),
                        enabled: true,
                        divider: false,
                    },
                    applied,
                    &mut app.settings_state.hover_delay_draft,
                ) {
                    let mut draft = app.settings.clone();
                    draft.hover_delay_ms = next_ms;
                    commit(app, draft, SettingErrorTarget::Status, false);
                }
            } else {
                app.settings_state.hover_delay_draft = None;
            }
        },
    );
}

#[derive(Clone, Copy)]
enum ScaleTarget {
    Interface,
    Text,
}

#[inline(never)]
fn scale_row(app: &mut CpuiApp, ui: &mut Ui<'_>, palette: &FluentPalette, target: ScaleTarget) {
    let state = &mut app.settings_state;
    let (label, smaller, larger, reset, applied, preview) = match target {
        ScaleTarget::Interface => (
            i18n::t("界面大小", "UI Scale"),
            i18n::t("缩小界面大小", "Decrease UI scale"),
            i18n::t("放大界面大小", "Increase UI scale"),
            i18n::t("重置界面大小为 100%", "Reset UI size to 100%"),
            app.settings.ui_scale_percent,
            &mut state.ui_scale_draft,
        ),
        ScaleTarget::Text => (
            i18n::t("文字大小", "Text size"),
            i18n::t("缩小文字", "Decrease text size"),
            i18n::t("放大文字", "Increase text size"),
            i18n::t("重置文字大小为 100%", "Reset text size to 100%"),
            app.settings.text_scale_percent,
            &mut state.text_scale_draft,
        ),
    };
    let mut next = applied;
    ui_helpers::setting_row_210(ui, palette, label, None, true, &mut |ui| {
        let range = UI_SCALE_UI_MIN_PERCENT..=UI_SCALE_UI_MAX_PERCENT;
        let mut shown = preview
            .unwrap_or(applied)
            .clamp(*range.start(), *range.end());
        let slider_width = if ui.theme().text_scale > 1.15 {
            cpui::Sizing::FILL
        } else {
            cpui::Sizing::Fixed(96.0)
        };
        let slider = ui
            .slider(&mut shown, range)
            .step(5)
            .w(slider_width)
            .min_h(28)
            .aria_label(label)
            .response();
        *preview = slider.pressed().then_some(shown);
        if slider.released() || (slider.changed() && !slider.pressed()) {
            *preview = None;
            next = shown;
        }
        ui.row().w(108).h(28).gap(4).items_center().children(|ui| {
            if stepper_button(ui, palette, "−", smaller, applied > UI_SCALE_UI_MIN_PERCENT) {
                next = step_ui_scale_percent(applied, -1);
            }
            if scale_percent_box(ui, palette, preview.unwrap_or(applied), applied, reset) {
                next = DEFAULT_UI_SCALE_PERCENT;
            }
            if stepper_button(ui, palette, "+", larger, applied < UI_SCALE_UI_MAX_PERCENT) {
                next = step_ui_scale_percent(applied, 1);
            }
        });
    });
    if next != applied {
        let mut draft = app.settings.clone();
        match target {
            ScaleTarget::Interface => draft.ui_scale_percent = next,
            ScaleTarget::Text => draft.text_scale_percent = next,
        }
        commit(app, draft, SettingErrorTarget::Status, false);
    }
}

#[inline(never)]
fn font_row(app: &mut CpuiApp, ui: &mut Ui<'_>, palette: &FluentPalette) {
    let label = i18n::t("界面字体", "UI font");
    let default = i18n::t("默认字体", "Default");
    let options = &mut app.settings_state.font_options;
    if options.is_empty() {
        options.push(("", default));
    }
    options[0].1 = default;
    let mut family = app.settings.font_family.as_str();
    let mut changed = false;
    let mut focused = false;
    ui_helpers::setting_row_210(ui, palette, label, None, true, &mut |ui| {
        let response = ui
            .combobox(&mut family, options)
            .w_fill()
            .placeholder(&app.settings.font_family)
            .aria_label(label)
            .response();
        changed = response.changed();
        focused = response.focused();
    });
    if changed {
        let mut draft = app.settings.clone();
        draft.font_family = family.to_owned();
        commit(app, draft, SettingErrorTarget::Status, false);
    }
    // Query the cached CPUI catalog only on first use, outside the window event loop.
    if focused && !app.settings_state.font_scan_started {
        app.settings_state.font_scan_started =
            app.events
                .spawn_callback("raptim-fonts", cpui::installed_fonts, |app, families| {
                    let options = &mut app.settings_state.font_options;
                    options.extend(families.iter().map(|f| (f.name.as_str(), f.name.as_str())));
                });
    }
}
