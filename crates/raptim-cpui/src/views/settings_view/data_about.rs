//! SettingsWindow Tab 3 — Data & About (Data & Backup, In-place Update Progress Card, About &
//! Brand Attribution, Restore Confirm Modal, Legal Modal, and Status Toast).

use super::{
    card_divider, commit,
    logic::{self, SettingErrorTarget, URL_CHANGELOG, URL_CPUI, URL_ISSUES, URL_REPO, URL_RUST},
    settings_card, switch_row,
};
use crate::icons::app_logo_bitmap;
use crate::state::{AppEvent, CpuiApp, UiCommand};
use crate::theme::FluentPalette;
use crate::ui_helpers;
use cpui::{Bitmap, Color, CursorIcon, IconName, Scrollbar, Sizing, Ui};
use raptim_core::{diagnostics, i18n, paths, platform};
use std::{
    collections::HashMap,
    sync::{Arc, Mutex, OnceLock},
};

fn color_to_rgb(c: Color) -> [u8; 3] {
    [
        (c.r.clamp(0.0, 1.0) * 255.0 + 0.5) as u8,
        (c.g.clamp(0.0, 1.0) * 255.0 + 0.5) as u8,
        (c.b.clamp(0.0, 1.0) * 255.0 + 0.5) as u8,
    ]
}

type BrandBitmapCache<K> = OnceLock<Mutex<HashMap<K, Bitmap>>>;

/// Returns a cached HiDPI `Bitmap` of the official Rust logo colorized to `rgb`.
fn rust_logo_bitmap(rgb: [u8; 3], edge: u32) -> Option<Bitmap> {
    static CACHE: BrandBitmapCache<([u8; 3], u32)> = OnceLock::new();
    let map = CACHE.get_or_init(|| Mutex::new(HashMap::new()));
    let mut guard = map.lock().unwrap();
    if let Some(bmp) = guard.get(&(rgb, edge)) {
        return Some(bmp.clone());
    }
    if guard.len() >= 16 {
        guard.clear();
    }
    let (w, h, rgba) = raptim_icons_vec::rasterize_rust_logo_rgba(edge, rgb);
    let bmp = Bitmap::from_rgba(w, h, Arc::<[u8]>::from(rgba))?;
    guard.insert((rgb, edge), bmp.clone());
    Some(bmp)
}

/// Returns a cached HiDPI `Bitmap` of the official CPUI isometric 3D "C" logo for `dark` mode.
fn cpui_logo_bitmap(dark: bool, edge: u32) -> Option<Bitmap> {
    static CACHE: BrandBitmapCache<(bool, u32)> = OnceLock::new();
    let map = CACHE.get_or_init(|| Mutex::new(HashMap::new()));
    let mut guard = map.lock().unwrap();
    if let Some(bmp) = guard.get(&(dark, edge)) {
        return Some(bmp.clone());
    }
    if guard.len() >= 16 {
        guard.clear();
    }
    let (w, h, rgba) = raptim_icons_vec::rasterize_cpui_logo_rgba(edge, dark);
    let bmp = Bitmap::from_rgba(w, h, Arc::<[u8]>::from(rgba))?;
    guard.insert((dark, edge), bmp.clone());
    Some(bmp)
}

#[inline(never)]
pub(super) fn render_data_about_tab(app: &mut CpuiApp, ui: &mut Ui<'_>, palette: &FluentPalette) {
    // Card 1: Data & Backup
    settings_card(
        ui,
        palette,
        i18n::t("数据与备份", "Data & Backup"),
        None,
        &mut |ui| {
            let data_path = paths::normal_path(&app.data_dir)
                .to_string_lossy()
                .into_owned();
            ui_helpers::setting_row_210(
                ui,
                palette,
                i18n::t("数据目录", "Data folder"),
                None,
                true,
                &mut |ui| {
                    let (_, pill_resp) = ui
                        .row()
                        .w(176)
                        .h(28)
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
                    if ui_helpers::chrome_icon_button(
                        ui,
                        palette,
                        IconName::Folder,
                        open_tip,
                        false,
                        false,
                        true,
                    )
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
            let mut start_import = false;
            let mut open_err_log = false;
            let has_error_log = app.settings_state.has_error_log;
            let dialog_busy = app.file_dialog_open() || app.is_data_import_busy();

            ui.row().w_fill().px(14).py(7).gap(8).children(|ui| {
                if ui
                    .button(i18n::t("备份数据库", "Backup database"))
                    .outline()
                    .w_fill()
                    .disabled(dialog_busy)
                    .clicked()
                {
                    start_backup = true;
                }
                if ui
                    .button(i18n::t("恢复备份", "Restore backup"))
                    .outline()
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
                        .w_fill()
                        .clicked()
                {
                    open_err_log = true;
                }
            });

            ui.row().w_fill().px(14).pb(7).gap(8).children(|ui| {
                if ui
                    .button(i18n::t("导入数据", "Import data"))
                    .outline()
                    .w_fill()
                    .disabled(dialog_busy)
                    .clicked()
                {
                    start_import = true;
                }
            });

            if start_backup {
                logic::open_backup_dialog(app);
            }
            if start_restore {
                logic::open_restore_dialog(app);
            }
            if start_import {
                app.events.send(AppEvent::UiCommand(UiCommand::OpenImport));
            }
            if open_err_log {
                if let Some(path) = diagnostics::error_log_path().filter(|p| p.exists()) {
                    app.spawn_callback(
                        "raptim-reveal-log",
                        move || platform::reveal_file(&path),
                        |app, res| {
                            if let Err(err) = res {
                                app.settings_state.status = err;
                            }
                        },
                    );
                } else {
                    app.settings_state.has_error_log = false;
                }
            }
        },
    );

    // Card 2: About
    settings_card(ui, palette, i18n::t("关于", "About"), None, &mut |ui| {
        let mut check_updates_clicked = false;
        let mut start_update_clicked = false;
        let mut cancel_update_clicked = false;
        let mut open_release_clicked = false;
        let mut dismiss_update_clicked = false;
        let mut open_url: Option<&'static str> = None;
        let mut copy_env_clicked = false;
        let mut open_legal_tab: Option<i32> = None;

        // App logo + title + version badge + Check updates button
        let logo = app_logo_bitmap();
        ui.column()
            .w_fill()
            .px(14)
            .pt(8)
            .pb(7)
            .gap(7)
            .children(|ui| {
                ui.row().w_fill().gap(10).items_center().children(|ui| {
                    if let Some(bmp) = &logo {
                        ui.image(bmp).size(32.0, 32.0);
                    } else {
                        ui.icon(IconName::Rocket)
                            .size(24)
                            .text_color(palette.accent);
                    }
                    ui.column().w(Sizing::FILL).gap(2).children(|ui| {
                        ui.row().gap(6).items_center().children(|ui| {
                            ui.text("Raptim")
                                .text_size(15)
                                .font_semibold()
                                .text_color(palette.foreground);
                            ui.row()
                                .h(19)
                                .px(6)
                                .items_center()
                                .bg(palette.navigation)
                                .border(palette.hairline, palette.stroke)
                                .rounded(4)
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
                        .text_color(palette.muted)
                        .truncate();
                    });

                    let is_updating = app.settings_state.is_updating();
                    let check_label = if app.settings_state.checking_update {
                        i18n::t("检查中…", "Checking…")
                    } else if is_updating {
                        i18n::t("更新中…", "Updating…")
                    } else {
                        i18n::t("检查更新", "Check for updates")
                    };
                    if ui
                        .button(check_label)
                        .outline()
                        .disabled(is_updating)
                        .loading(app.settings_state.checking_update)
                        .clicked()
                    {
                        check_updates_clicked = true;
                    }
                });

                // In-place update progress card or transient update notice banner
                if app.settings_state.is_updating() {
                    let phase = app.settings_state.update_install;
                    let phase_text = logic::format_update_phase(phase);
                    let ratio = phase.progress_ratio().clamp(0.0, 1.0);
                    let can_cancel = phase.can_cancel();
                    ui.column()
                        .w_fill()
                        .px(10)
                        .py(7)
                        .gap(6)
                        .bg(palette.selection)
                        .border(palette.hairline, palette.accent)
                        .rounded(palette.radius_md)
                        .children(|ui| {
                            ui.row().w_fill().gap(6).items_center().children(|ui| {
                                ui.text(&phase_text)
                                    .text_size(12)
                                    .font_semibold()
                                    .text_color(palette.foreground)
                                    .w_fill()
                                    .truncate();
                                if ui
                                    .button(i18n::t("取消", "Cancel"))
                                    .outline()
                                    .small()
                                    .disabled(!can_cancel)
                                    .clicked()
                                    && can_cancel
                                {
                                    cancel_update_clicked = true;
                                }
                            });
                            ui.row()
                                .w_fill()
                                .h(4)
                                .rounded(2)
                                .bg(palette.subtle_stroke)
                                .overflow_hidden()
                                .children(|ui| {
                                    if ratio > 0.0 {
                                        ui.row()
                                            .w(Sizing::Percent(ratio))
                                            .h(4)
                                            .rounded(2)
                                            .bg(palette.accent);
                                    }
                                });
                        });
                } else if !app.settings_state.update_version.is_empty() {
                    let can_in_place = app
                        .settings_state
                        .update_release
                        .as_ref()
                        .is_some_and(platform::ReleaseInfo::can_in_place_update);
                    let pkg_size = app
                        .settings_state
                        .update_release
                        .as_ref()
                        .map_or(0, |r| r.package_size);
                    ui.row()
                        .w_fill()
                        .pl(10)
                        .pr(4)
                        .py(4)
                        .gap(6)
                        .items_center()
                        .bg(palette.selection)
                        .border(palette.hairline, palette.accent)
                        .rounded(palette.radius_md)
                        .children(|ui| {
                            let msg = if pkg_size > 0 {
                                format!(
                                    "{}{} · {:.1} MiB",
                                    i18n::t("发现新版本：v", "New release: v"),
                                    app.settings_state.update_version,
                                    (pkg_size as f64) / (1024.0 * 1024.0)
                                )
                            } else {
                                format!(
                                    "{}{}",
                                    i18n::t("发现新版本：v", "New release: v"),
                                    app.settings_state.update_version
                                )
                            };
                            ui.text(&msg)
                                .text_size(12)
                                .font_semibold()
                                .text_color(palette.foreground)
                                .w_fill()
                                .truncate();
                            if can_in_place {
                                if ui
                                    .button(i18n::t("立即更新", "Update now"))
                                    .primary()
                                    .small()
                                    .clicked()
                                {
                                    start_update_clicked = true;
                                }
                                if ui
                                    .button(i18n::t("下载页", "Release"))
                                    .outline()
                                    .small()
                                    .clicked()
                                {
                                    open_release_clicked = true;
                                }
                            } else if ui
                                .button(i18n::t("前往下载", "Download"))
                                .primary()
                                .small()
                                .clicked()
                            {
                                open_release_clicked = true;
                            }
                            let dismiss_tip = i18n::t("关闭提示", "Dismiss");
                            if ui_helpers::chrome_icon_button(
                                ui,
                                palette,
                                IconName::Close,
                                dismiss_tip,
                                false,
                                false,
                                true,
                            )
                            .clicked()
                            {
                                dismiss_update_clicked = true;
                            }
                        });
                }

                // External links + Copy env info
                ui.row().w_fill().gap(6).children(|ui| {
                    if ui.button("GitHub").outline().w_fill().clicked() {
                        open_url = Some(URL_REPO);
                    }
                    if ui
                        .button(i18n::t("反馈问题", "Issues"))
                        .outline()
                        .w_fill()
                        .clicked()
                    {
                        open_url = Some(URL_ISSUES);
                    }
                    if ui
                        .button(i18n::t("更新日志", "Changelog"))
                        .outline()
                        .w_fill()
                        .clicked()
                    {
                        open_url = Some(URL_CHANGELOG);
                    }
                    if ui
                        .button(i18n::t("复制环境", "Copy env"))
                        .outline()
                        .w_fill()
                        .clicked()
                    {
                        copy_env_clicked = true;
                    }
                });
            });

        card_divider(ui, palette);

        // License & Third-Party modals row (`210px` right group matching setting rows)
        ui.row()
            .w_fill()
            .px(14)
            .py(7)
            .gap(8)
            .justify_between()
            .items_center()
            .children(|ui| {
                ui.column().w(Sizing::FILL).gap(2).children(|ui| {
                    ui.text("Apache-2.0")
                        .text_size(12.5)
                        .font_semibold()
                        .text_color(palette.foreground);
                    ui.text("Copyright (C) 2026 KHWLGH")
                        .text_size(11)
                        .text_color(palette.muted)
                        .truncate();
                });
                ui.row().w(210).gap(6).items_center().children(|ui| {
                    if ui
                        .button(i18n::t("许可证", "License"))
                        .outline()
                        .w_fill()
                        .clicked()
                    {
                        open_legal_tab = Some(0);
                    }
                    if ui
                        .button(i18n::t("第三方组件", "Third-party"))
                        .outline()
                        .w_fill()
                        .clicked()
                    {
                        open_legal_tab = Some(1);
                    }
                });
            });

        card_divider(ui, palette);

        // Clean flat 2-column Rust + CPUI (Apache-2.0) attribution footer.
        let brand_edge = (32.0 * ui.scale_factor().max(1.0))
            .round()
            .clamp(32.0, 128.0) as u32;
        let rust_logo = rust_logo_bitmap(color_to_rgb(palette.foreground), brand_edge);
        let cpui_logo = cpui_logo_bitmap(palette.dark, brand_edge);

        ui.row()
            .w_fill()
            .h(100)
            .px(6)
            .py(4)
            .gap(6)
            .items_center()
            .children(|ui| {
                let (_, rust_resp) = ui
                    .column()
                    .w(Sizing::FILL)
                    .h_fill()
                    .p(8)
                    .gap(4)
                    .center()
                    .rounded(palette.radius_md)
                    .bg(ui_helpers::transparent())
                    .hover(|s| s.bg(palette.hover))
                    .children_with_response(|ui| {
                        if let Some(bmp) = &rust_logo {
                            ui.image(bmp).size(32.0, 32.0);
                        } else {
                            ui.icon(IconName::Terminal)
                                .size(24)
                                .text_color(palette.foreground);
                        }
                        ui.text(format!("Rust {}", logic::rust_version()))
                            .text_size(12)
                            .font_semibold()
                            .text_color(palette.foreground);
                        ui.text("rust-lang.org")
                            .text_size(11)
                            .text_color(palette.muted)
                            .truncate();
                    });
                ui.tooltip(&rust_resp, URL_RUST);
                if rust_resp.hovered() {
                    ui.set_cursor(CursorIcon::Pointer);
                }
                if rust_resp.clicked() {
                    open_url = Some(URL_RUST);
                }

                ui.column()
                    .w(palette.hairline)
                    .h(68)
                    .bg(palette.subtle_stroke);

                let (_, cpui_resp) = ui
                    .column()
                    .w(Sizing::FILL)
                    .h_fill()
                    .p(8)
                    .gap(4)
                    .center()
                    .rounded(palette.radius_md)
                    .bg(ui_helpers::transparent())
                    .hover(|s| s.bg(palette.hover))
                    .children_with_response(|ui| {
                        if let Some(bmp) = &cpui_logo {
                            ui.image(bmp).size(32.0, 32.0);
                        } else {
                            ui.icon(IconName::Sparkle)
                                .size(24)
                                .text_color(palette.accent);
                        }
                        ui.text("CPUI 0.4.0")
                            .text_size(12)
                            .font_semibold()
                            .text_color(palette.foreground);
                        ui.text("Apache-2.0 · CPU Renderer")
                            .text_size(11)
                            .text_color(palette.muted)
                            .truncate();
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
        if start_update_clicked {
            logic::start_in_place_update(app);
        }
        if cancel_update_clicked {
            logic::cancel_in_place_update(app);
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

#[inline(never)]
pub(super) fn render_restore_confirm_modal(
    app: &mut CpuiApp,
    ui: &mut Ui<'_>,
    palette: &FluentPalette,
    progress: f32,
) {
    let counts = app.pending_import.as_ref().map(|p| p.counts());
    let mut confirm = false;
    let mut cancel = false;

    ui_helpers::centered_modal_card_animated(ui, palette, 360.0, progress, &mut |ui| {
        ui_helpers::text_styled(
            ui,
            i18n::t("确认恢复备份？", "Restore backup?"),
            14.0,
            true,
            palette.foreground,
        );

        if let Some((collections, entries)) = counts {
            let summary = if i18n::is_en() {
                format!("Will restore {collections} group(s)/category(ies) and {entries} item(s).")
            } else {
                format!("将恢复 {collections} 个分组/分类、{entries} 个项目。")
            };
            ui_helpers::callout_box(ui, palette, &summary, 12.5, true, palette.foreground, false);
        }

        ui_helpers::text_styled(
            ui,
            i18n::t(
                "当前分组、项目、图标与设置将被替换，本机窗口位置、停靠与置顶状态保持不变。建议先备份当前数据。",
                "Current groups, items, icons, and settings will be replaced atomically while preserving local window position, docking, and always-on-top state.",
            ),
            12.0,
            false,
            palette.muted,
        );

        if !app.settings_state.status.is_empty() {
            ui_helpers::callout_box(
                ui,
                palette,
                &app.settings_state.status,
                12.0,
                false,
                palette.danger,
                true,
            );
        }

        let (c, ok) = ui_helpers::confirm_footer(
            ui,
            i18n::t("取消", "Cancel"),
            i18n::t("确认恢复", "Restore"),
            false,
            false,
            false,
        );
        cancel = c;
        confirm = ok;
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

#[inline(never)]
pub(super) fn render_legal_modal(
    app: &mut CpuiApp,
    ui: &mut Ui<'_>,
    palette: &FluentPalette,
    progress: f32,
) {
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

    let _ = ui_helpers::scrim_modal_animated(
        ui,
        palette,
        12.0,
        false,
        0.0,
        12.0,
        8.0,
        progress,
        &mut |ui| {
            // Header tabs + Copy + Close
            ui.row()
                .w_fill()
                .h(28)
                .gap(6)
                .items_center()
                .children(|ui| {
                    ui.segmented(&mut next_tab)
                        .aria_label(i18n::t("许可与声明", "License and notices"))
                        .children(|g| {
                            g.item(0, i18n::t("Apache-2.0 许可证", "Apache-2.0"));
                            g.item(1, i18n::t("第三方组件", "Third-party"));
                        });
                    ui.spacer();
                    if next_tab == 0 && ui.button(i18n::t("复制全文", "Copy")).outline().clicked()
                    {
                        copy_license = true;
                    } else if next_tab == 1 {
                        let toggle_label = if app.settings_state.legal_show_raw_notices {
                            i18n::t("组件清单", "Summary")
                        } else {
                            i18n::t("完整原文", "Full text")
                        };
                        if ui.button(toggle_label).outline().clicked() {
                            app.settings_state.legal_show_raw_notices =
                                !app.settings_state.legal_show_raw_notices;
                        }
                    }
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
                                    ui.row().w_fill().gap(6).items_center().children(|ui| {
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
                    "其余传递依赖均采用与 Apache-2.0 兼容的宽松开源许可。Rust 标志采用 CC BY 4.0，CPUI 标志仅作「Built with CPUI」指称性归属（受上游 TRADEMARKS.md 保护）。运行期提取的本机与网页图标仅保存在本地数据库中，不随软件分发。",
                    "All other transitive dependencies use permissive licenses compatible with Apache-2.0. The Rust logo is CC BY 4.0 and the CPUI logo is shown for referential \"Built with CPUI\" attribution per upstream TRADEMARKS.md. Icons extracted at runtime stay in your local database and are not redistributed.",
                ))
                .text_size(11)
                .text_color(palette.muted);
            }
        },
    );

    if close_modal {
        app.settings_state.close_legal();
    } else if next_tab != app.settings_state.legal_tab {
        app.settings_state.open_legal(next_tab);
    }
    if copy_license {
        match platform::set_clipboard_text(logic::license_text()) {
            Ok(()) => {
                app.settings_state.status =
                    i18n::t("已复制 Apache-2.0 许可证全文", "Apache-2.0 license copied").into();
            }
            Err(err) => {
                app.settings_state.status =
                    format!("{}: {err}", i18n::t("复制失败", "Copy failed"));
            }
        }
    }
}

#[inline(never)]
pub(super) fn render_status_toast(
    app: &mut CpuiApp,
    ui: &mut Ui<'_>,
    palette: &FluentPalette,
    progress: f32,
) {
    let t = progress.clamp(0.0, 1.0);
    let mut dismiss = false;
    ui.row()
        .absolute()
        .left(14)
        .right(14)
        .bottom(10)
        .min_h(34)
        .pl(9)
        .pr(5)
        .py(6)
        .gap(6)
        .items_center()
        .bg(palette.elevated)
        .border(palette.hairline, palette.elevated_stroke)
        .rounded(palette.radius_lg)
        .shadow_md()
        .opacity(t)
        .offset(0.0, (1.0 - t) * 8.0)
        .children(|ui| {
            ui.row().w(3).h(14).rounded(1.5).bg(palette.accent);
            ui.text(&app.settings_state.status)
                .text_size(12)
                .text_color(palette.foreground)
                .w_fill()
                .line_clamp(2);
            let close = i18n::t("关闭提示", "Dismiss");
            if ui_helpers::chrome_icon_button(
                ui,
                palette,
                IconName::Close,
                close,
                false,
                false,
                true,
            )
            .clicked()
            {
                dismiss = true;
            }
        });
    if dismiss {
        app.settings_state.status.clear();
    }
}
