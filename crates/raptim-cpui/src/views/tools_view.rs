//! Modular tools overlays (software discovery, broken items, path conversion) ready for
//! independent Wave 3 implementation without touching `main.rs`, `shell.rs`, or `dock_loop.rs`.

use crate::state::{AppEvent, CpuiApp, UiCommand};
use crate::theme::FluentPalette;
use cpui::{IconName, Ui};
use raptim_core::i18n;

pub fn render_overlays(app: &CpuiApp, ui: &mut Ui<'_>, palette: &FluentPalette) {
    let title = if app.tools_state.discover_open {
        i18n::t("扫描导入已安装软件", "Scan Installed Apps")
    } else if app.tools_state.broken_open {
        i18n::t("检查失效项目", "Check Broken Items")
    } else {
        i18n::t("批量转换路径", "Batch Path Conversion")
    };

    ui.column()
        .fill()
        .p(14)
        .center()
        .bg(palette.scrim)
        .children(|ui| {
            ui.column()
                .w_fill()
                .max_w(360)
                .p(14)
                .gap(10)
                .bg(palette.elevated)
                .border(palette.hairline, palette.elevated_stroke)
                .rounded(palette.radius_lg)
                .children(|ui| {
                    ui.row()
                        .w_fill()
                        .justify_between()
                        .items_center()
                        .children(|ui| {
                            ui.text(title)
                                .text_size(13)
                                .font_semibold()
                                .text_color(palette.foreground);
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
                                app.events
                                    .send(AppEvent::UiCommand(UiCommand::CloseToolsOverlay));
                            }
                        });

                    if app.tools_state.discover_open {
                        let summary = if app.tools_state.discover_loading {
                            i18n::t(
                                "正在扫描系统已安装软件…",
                                "Scanning installed applications…",
                            )
                            .to_string()
                        } else if i18n::is_en() {
                            format!(
                                "Found {} installed app(s).",
                                app.tools_state.discovered.len()
                            )
                        } else {
                            format!("共发现 {} 个已安装软件。", app.tools_state.discovered.len())
                        };
                        ui.text(&summary).text_size(12).text_color(palette.muted);
                    } else if app.tools_state.conversion_open
                        && let Some(preview) = &app.tools_state.conversion_preview
                    {
                        let summary = if i18n::is_en() {
                            format!(
                                "Convertible {} · Unchanged {} · Skipped {}",
                                preview.entries.len(),
                                preview.unchanged,
                                preview.skipped.len()
                            )
                        } else {
                            format!(
                                "可转换 {} · 无需修改 {} · 跳过 {}",
                                preview.entries.len(),
                                preview.unchanged,
                                preview.skipped.len()
                            )
                        };
                        ui.text(&summary).text_size(12).text_color(palette.muted);
                    } else {
                        ui.text(i18n::t("工具面板已就绪。", "Maintenance tool panel ready."))
                            .text_size(12)
                            .text_color(palette.muted);
                    }
                });
        });
}

pub fn render_fallback_window(_app: &mut CpuiApp, ui: &mut Ui<'_>) {
    ui.column().fill().center().p(16).children(|ui| {
        ui.text("Raptim");
    });
}
