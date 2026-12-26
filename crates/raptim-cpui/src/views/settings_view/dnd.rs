//! SettingsWindow Tab 2 — Do Not Disturb (Fullscreen Protection, Session Bypass, Strict
//! Protected Apps list).

use super::{
    card_divider, commit,
    logic::{self, SettingErrorTarget},
    settings_card, switch_row,
};
use crate::state::CpuiApp;
use crate::theme::FluentPalette;
use crate::ui_helpers;
use cpui::{IconName, Ui};
use raptim_core::i18n;

#[inline(never)]
pub(super) fn render_dnd_tab(
    app: &mut CpuiApp,
    ui: &mut Ui<'_>,
    palette: &FluentPalette,
    composing_blocked: bool,
) -> bool {
    let mut ime_active = false;
    // Card 1: Protection policy
    settings_card(
        ui,
        palette,
        i18n::t("保护策略", "Protection"),
        None,
        &mut |ui| {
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
        &mut |ui| {
            let mut add_submitted = false;
            let mut browse_clicked = false;

            ui.column().w_fill().px(14).py(10).gap(8).children(|ui| {
                ui.text(i18n::t(
                    "前台命中任一路径即进入严格保护并卸载中键钩子（相对路径从数据目录解析）",
                    "Matching foreground apps enter strict DND and unhook middle-click (relative paths resolve from data folder)",
                ))
                .text_size(11.5)
                .text_color(palette.muted);

                ui.row().w_fill().h(28).gap(6).items_center().children(|ui| {
                    let input_resp = ui
                        .text_input(&mut app.settings_state.protected_input)
                        .placeholder(i18n::t(
                            "输入程序完整路径或相对路径",
                            "Enter full or relative executable path",
                        ))
                        .w_fill()
                        .response();
                    let field_ime = ui
                        .ime_on(&input_resp)
                        .is_some_and(|ime| !ime.preedit().is_empty());
                    ime_active |= field_ime;
                    if input_resp.submitted() && !composing_blocked && !field_ime {
                        add_submitted = true;
                    }
                    if ui
                        .button(i18n::t("添加", "Add"))
                        .outline()
                        .w(60)
                        .clicked()
                    {
                        add_submitted = true;
                    }
                    let browse_tip = i18n::t("浏览程序文件…", "Browse executable…");
                    if ui_helpers::chrome_icon_button(
                        ui,
                        palette,
                        IconName::Folder,
                        browse_tip,
                        false,
                        false,
                        true,
                    )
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
                ui.column()
                    .w_fill()
                    .pl(8)
                    .pr(14)
                    .py(6)
                    .gap(2)
                    .children(|ui| {
                        for (idx, path) in app.settings.protected_apps.iter().enumerate() {
                            ui.key(("protected_app", idx), |ui| {
                                ui.row()
                                    .w_fill()
                                    .h(28)
                                    .pl(6)
                                    .pr(0)
                                    .gap(6)
                                    .items_center()
                                    .rounded(palette.radius_sm)
                                    .bg(ui_helpers::transparent())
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

                                        let rm_tip =
                                            format!("{}{path}", i18n::t("移除 ", "Remove "));
                                        if ui_helpers::chrome_icon_button(
                                            ui,
                                            palette,
                                            IconName::Close,
                                            &rm_tip,
                                            false,
                                            false,
                                            true,
                                        )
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
    ime_active
}
