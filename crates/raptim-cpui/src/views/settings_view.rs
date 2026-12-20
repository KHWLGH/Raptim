//! Modular SettingsWindow view (M2 functional shell verifying per-window 0.80 damped zoom
//! end-to-end; ready for Wave 3 full settings pages expansion).

use crate::state::{AppEvent, CpuiApp, UiCommand};
use crate::theme::FluentPalette;
use cpui::{IconName, Key, Shortcut, Ui};
use raptim_core::i18n;

/// Settings child window state (owned by `views/settings_view.rs` for Wave 3 expansion).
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
}

pub fn render(app: &mut CpuiApp, ui: &mut Ui<'_>) {
    let dark = ui.theme().is_dark();
    let palette = FluentPalette::for_mode(dark, ui.zoom());

    if ui.input().preedit.is_empty() {
        if ui.key_pressed(Key::Escape) {
            app.events
                .send(AppEvent::UiCommand(UiCommand::CloseSettings));
            return;
        }
        if ui.shortcut_pressed(Shortcut::command('='))
            || ui.shortcut_pressed(Shortcut::command('+'))
        {
            app.events
                .send(AppEvent::UiCommand(UiCommand::StepUiScale(1)));
        } else if ui.shortcut_pressed(Shortcut::command('-')) {
            app.events
                .send(AppEvent::UiCommand(UiCommand::StepUiScale(-1)));
        } else if ui.shortcut_pressed(Shortcut::command('0')) {
            app.events
                .send(AppEvent::UiCommand(UiCommand::StepUiScale(0)));
        }
    }

    let tabs = [
        i18n::t("常规", "General"),
        i18n::t("外观与交互", "Appearance"),
        i18n::t("游戏勿扰", "Game DND"),
        i18n::t("数据与关于", "Data & About"),
    ];

    ui.column()
        .fill()
        .bg(palette.canvas)
        .border(palette.hairline, palette.stroke)
        .children(|ui| {
            // Draggable titlebar
            ui.row()
                .w_fill()
                .h(36)
                .pl(12)
                .pr(6)
                .gap(4)
                .items_center()
                .drag_window()
                .children(|ui| {
                    ui.text(i18n::t("设置", "Settings"))
                        .font_semibold()
                        .text_size(13)
                        .text_color(palette.foreground)
                        .w_fill()
                        .truncate();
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
                        app.events
                            .send(AppEvent::UiCommand(UiCommand::CloseSettings));
                    }
                });
            ui.row().w_fill().h(palette.hairline).bg(palette.stroke);

            // Section tabs
            ui.row()
                .w_fill()
                .px(12)
                .py(6)
                .gap(6)
                .bg(palette.navigation)
                .children(|ui| {
                    for (idx, label) in tabs.iter().enumerate() {
                        let active = app.settings_state.page == idx as i32;
                        let btn = ui.button(*label).small();
                        let btn = if active { btn.primary() } else { btn.ghost() };
                        if btn.clicked() {
                            app.settings_state.page = idx as i32;
                        }
                    }
                });
            ui.row()
                .w_fill()
                .h(palette.hairline)
                .bg(palette.subtle_stroke);

            ui.scroll().fill().p(16).gap(12).children(|ui| {
                // Live theme, language, and UI scale controls verifying per-window damped zoom.
                ui.column()
                    .w_fill()
                    .p(14)
                    .gap(10)
                    .bg(palette.elevated)
                    .border(palette.hairline, palette.subtle_stroke)
                    .rounded(palette.radius_lg)
                    .children(|ui| {
                        ui.text(i18n::t("外观与缩放", "Appearance & Scaling"))
                            .text_size(13)
                            .font_semibold()
                            .text_color(palette.foreground);

                        ui.row()
                            .w_fill()
                            .justify_between()
                            .items_center()
                            .children(|ui| {
                                ui.text(i18n::t("主题模式", "Theme"))
                                    .text_size(13)
                                    .text_color(palette.foreground);
                                ui.row().gap(4).children(|ui| {
                                    for (mode, label) in [
                                        (0u8, i18n::t("跟随系统", "System")),
                                        (1u8, i18n::t("浅色", "Light")),
                                        (2u8, i18n::t("深色", "Dark")),
                                    ] {
                                        let btn = ui.button(label).small();
                                        let btn = if app.settings.theme_mode == mode {
                                            btn.primary()
                                        } else {
                                            btn.outline()
                                        };
                                        if btn.clicked() && app.settings.theme_mode != mode {
                                            let mut next = app.settings.clone();
                                            next.theme_mode = mode;
                                            app.events.send(AppEvent::UiCommand(
                                                UiCommand::SaveSettings(Box::new(next)),
                                            ));
                                        }
                                    }
                                });
                            });

                        ui.row()
                            .w_fill()
                            .justify_between()
                            .items_center()
                            .children(|ui| {
                                ui.text(i18n::t("界面语言", "Language"))
                                    .text_size(13)
                                    .text_color(palette.foreground);
                                ui.row().gap(4).children(|ui| {
                                    for (lang, label) in [
                                        (0u8, i18n::t("跟随系统", "System")),
                                        (1u8, "简体中文"),
                                        (2u8, "English"),
                                    ] {
                                        let btn = ui.button(label).small();
                                        let btn = if app.settings.language == lang {
                                            btn.primary()
                                        } else {
                                            btn.outline()
                                        };
                                        if btn.clicked() && app.settings.language != lang {
                                            let mut next = app.settings.clone();
                                            next.language = lang;
                                            app.events.send(AppEvent::UiCommand(
                                                UiCommand::SaveSettings(Box::new(next)),
                                            ));
                                        }
                                    }
                                });
                            });

                        ui.row()
                            .w_fill()
                            .justify_between()
                            .items_center()
                            .children(|ui| {
                                ui.column().gap(2).children(|ui| {
                                    ui.text(i18n::t("界面大小", "UI Scale"))
                                        .text_size(13)
                                        .text_color(palette.foreground);
                                    ui.text(format!(
                                        "{}% · settings zoom {:.0}%",
                                        app.settings.ui_scale_percent,
                                        ui.zoom() * 100.0
                                    ))
                                    .text_size(12)
                                    .text_color(palette.muted);
                                });
                                ui.row().gap(4).children(|ui| {
                                    if ui.button("-").outline().small().clicked() {
                                        app.events
                                            .send(AppEvent::UiCommand(UiCommand::StepUiScale(-1)));
                                    }
                                    if ui.button("100%").outline().small().clicked() {
                                        app.events
                                            .send(AppEvent::UiCommand(UiCommand::StepUiScale(0)));
                                    }
                                    if ui.button("+").outline().small().clicked() {
                                        app.events
                                            .send(AppEvent::UiCommand(UiCommand::StepUiScale(1)));
                                    }
                                });
                            });
                    });

                ui.column()
                    .w_fill()
                    .p(14)
                    .gap(4)
                    .bg(palette.elevated)
                    .border(palette.hairline, palette.subtle_stroke)
                    .rounded(palette.radius_lg)
                    .children(|ui| {
                        ui.text(format!("Raptim v{}", env!("CARGO_PKG_VERSION")))
                            .text_size(13)
                            .font_semibold()
                            .text_color(palette.foreground);
                        ui.text(format!(
                            "Rust {} · CPUI Software Renderer · GPL-3.0-only",
                            env!("RAPTIM_RUST_VERSION")
                        ))
                        .text_size(12)
                        .text_color(palette.muted);
                    });

                if !app.settings_state.status.is_empty() {
                    ui.text(&app.settings_state.status)
                        .text_size(12)
                        .text_color(palette.accent);
                }
            });
        });
}
