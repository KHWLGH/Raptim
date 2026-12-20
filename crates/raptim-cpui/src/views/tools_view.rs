//! Full M4 tools overlays rendered inside MainWindow:
//! 1. Scan & Import Software (`discover_open`)
//! 2. Check Broken Items (`broken_open`) with Relocate, Edit, and Remove + 8s Undo
//! 3. Batch Path Conversion (`conversion_open`) with Relative/Absolute toggle, expandable
//!    Group/Category tri-state checkbox tree, live before->after preview table, and atomic apply

mod logic;

use crate::state::{AppEvent, CpuiApp, UiCommand};
use crate::theme::FluentPalette;
use cpui::{Align, Color, CursorIcon, IconName, Key, Scrollbar, Sizing, Ui};
use logic::TriState;
use raptim_core::{commands::ConversionPreview, i18n, platform::DiscoveredApp};
use std::{
    collections::{HashMap, HashSet},
    time::Instant,
};

#[derive(Clone, Debug, Default)]
#[allow(dead_code)]
pub struct BrokenItem {
    pub id: i64,
    pub name: String,
    pub target: String,
    pub reason: String,
    pub relocatable: bool,
}

/// Tools overlay state (owned by `views/tools_view.rs`).
#[derive(Default)]
#[allow(dead_code)]
pub struct ToolsState {
    pub discover_open: bool,
    pub discover_loading: bool,
    pub discover_filter: String,
    pub discovered: Vec<DiscoveredApp>,
    pub discovered_checked: Vec<bool>,
    pub discover_generation: u64,
    pub discover_collection: i64,
    pub broken_open: bool,
    pub broken_loading: bool,
    pub broken_items: Vec<BrokenItem>,
    pub broken_generation: u64,
    pub conversion_open: bool,
    pub conversion_relative: bool,
    pub conversion_preview: Option<ConversionPreview>,

    // Extended M4 internal state (all `Default`-initialized).
    pub(crate) discover_init_gen: u64,
    pub(crate) discover_filtered_gen: u64,
    pub(crate) discover_focus_filter: bool,
    pub(crate) broken_started: bool,
    pub(crate) undo_count: usize,
    pub(crate) undo_error: String,
    pub(crate) undo_expires_at: Option<Instant>,
    pub(crate) conversion_initialized: bool,
    pub(crate) conversion_scope: HashSet<i64>,
    pub(crate) conversion_expanded: HashSet<i64>,
    pub(crate) conversion_status: String,
}

impl ToolsState {
    pub fn any_open(&self) -> bool {
        self.discover_open || self.broken_open || self.conversion_open
    }
}

pub(crate) fn close_all_and_cleanup(app: &mut CpuiApp) {
    logic::close_all_and_cleanup(app);
}

pub fn render_overlays(app: &mut CpuiApp, ui: &mut Ui<'_>, palette: &FluentPalette) {
    // Ensure buffers are cleaned up even when MainWindow handles Escape and closes overlays.
    if ui.input().preedit.is_empty() && ui.key_pressed(Key::Escape) {
        logic::close_all_and_cleanup(app);
        return;
    }

    if app.tools_state.discover_open {
        render_discover_overlay(app, ui, palette);
    } else if app.tools_state.broken_open {
        render_broken_overlay(app, ui, palette);
    } else if app.tools_state.conversion_open {
        render_conversion_overlay(app, ui, palette);
    }
}

// =============================================================================
// 1. Scan & Import Software Overlay
// =============================================================================

fn render_discover_overlay(app: &mut CpuiApp, ui: &mut Ui<'_>, palette: &FluentPalette) {
    // Sync when opened via `UiCommand::OpenDiscover` in `dock_loop.rs`.
    if app.tools_state.discover_init_gen != app.tools_state.discover_generation {
        app.tools_state.discover_init_gen = app.tools_state.discover_generation;
        app.tools_state.discover_filtered_gen = 0;
        app.tools_state.discover_filter.clear();
        app.tools_state.discover_focus_filter = true;
        let preferred = if app.tools_state.discover_collection != 0 {
            app.tools_state.discover_collection
        } else {
            app.collection
        };
        if let Some(target) =
            logic::resolve_discover_target_category(preferred, &app.collections, &app.settings)
        {
            app.tools_state.discover_collection = target;
        } else {
            app.status(i18n::t(
                "所有子分类均已关联文件夹，请先新建普通子分类",
                "All subcategories are linked to folders; create a regular category first",
            ));
            logic::close_discover(app);
            return;
        }
    }

    // Exclude targets already present in the target category once background scan completes.
    if !app.tools_state.discover_loading
        && app.tools_state.discover_filtered_gen != app.tools_state.discover_generation
    {
        let target_col = app.tools_state.discover_collection;
        logic::filter_existing_discovered(
            &mut app.tools_state.discovered,
            &app.entries,
            target_col,
            &app.data_dir,
        );
        app.tools_state.discovered_checked = vec![false; app.tools_state.discovered.len()];
        app.tools_state.discover_filtered_gen = app.tools_state.discover_generation;
    }

    let target_name = app
        .collection_name(app.tools_state.discover_collection)
        .to_string();
    let loading = app.tools_state.discover_loading;
    let visible = logic::matching_discovered_indices(
        &app.tools_state.discovered,
        &app.tools_state.discover_filter,
    );
    let selected_count = app
        .tools_state
        .discovered_checked
        .iter()
        .filter(|&&c| c)
        .count();

    let mut do_close = false;
    let mut do_rescan = false;
    let mut do_select_all: Option<bool> = None;
    let mut do_import = false;
    let mut toggle_index: Option<usize> = None;

    ui.column()
        .fill()
        .p(12)
        .center()
        .bg(palette.scrim)
        .children(|ui| {
            ui.column()
                .fill()
                .max_w(460)
                .p(12)
                .gap(8)
                .bg(palette.elevated)
                .border(palette.hairline, palette.elevated_stroke)
                .rounded(palette.radius_lg)
                .children(|ui| {
                    // Header
                    ui.row()
                        .w_fill()
                        .gap(6)
                        .items_center()
                        .children(|ui| {
                            ui.text(i18n::t("扫描导入已安装软件", "Scan & Import Installed Apps"))
                                .text_size(14)
                                .font_semibold()
                                .text_color(palette.foreground)
                                .w_fill()
                                .truncate();

                            let rescan_tip = i18n::t("重新扫描", "Rescan");
                            if ui
                                .button(rescan_tip)
                                .icon(IconName::Refresh)
                                .icon_only()
                                .ghost()
                                .small()
                                .disabled(loading)
                                .tooltip(rescan_tip)
                                .clicked()
                            {
                                do_rescan = true;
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
                                do_close = true;
                            }
                        });

                    // Keyword filter box
                    let filter_resp = ui
                        .text_input(&mut app.tools_state.discover_filter)
                        .placeholder(i18n::t("按名称或路径筛选…", "Filter by name or path…"))
                        .small()
                        .clearable()
                        .w_fill()
                        .response();
                    if std::mem::take(&mut app.tools_state.discover_focus_filter) {
                        ui.focus(&filter_resp);
                    }

                    // Select All / Clear + counter
                    ui.row().w_fill().gap(6).items_center().children(|ui| {
                        if ui
                            .button(i18n::t("全选", "Select All"))
                            .outline()
                            .small()
                            .disabled(loading || visible.is_empty())
                            .clicked()
                        {
                            do_select_all = Some(true);
                        }
                        if ui
                            .button(i18n::t("清空", "Clear"))
                            .outline()
                            .small()
                            .disabled(loading || visible.is_empty())
                            .clicked()
                        {
                            do_select_all = Some(false);
                        }
                        let counter = if loading {
                            i18n::t("正在扫描系统已安装软件…", "Scanning installed apps…").to_string()
                        } else if i18n::is_en() {
                            format!("{selected_count} / {} selected", visible.len())
                        } else {
                            format!("已选 {selected_count} / {} 项", visible.len())
                        };
                        ui.text(&counter)
                            .text_size(12)
                            .text_color(palette.muted)
                            .w_fill()
                            .text_align(Align::End)
                            .truncate();
                    });

                    // Scrollable checkbox list
                    ui.column()
                        .fill()
                        .p(4)
                        .bg(palette.navigation)
                        .border(palette.hairline, palette.subtle_stroke)
                        .rounded(palette.radius_md)
                        .children(|ui| {
                            if loading {
                                ui.column().fill().center().p(16).children(|ui| {
                                    ui.text(i18n::t(
                                        "正在扫描开始菜单与应用列表…",
                                        "Scanning Start Menu shortcuts and installed apps…",
                                    ))
                                    .text_size(12)
                                    .text_color(palette.muted)
                                    .text_align(Align::Center);
                                });
                            } else if visible.is_empty() {
                                ui.column().fill().center().p(16).children(|ui| {
                                    let msg = if app.tools_state.discovered.is_empty() {
                                        i18n::t(
                                            "没有可导入的新软件（均已存在于当前分类）",
                                            "No new apps to import (all already in target category)",
                                        )
                                    } else {
                                        i18n::t("没有匹配的软件", "No matching apps")
                                    };
                                    ui.text(msg)
                                        .text_size(12)
                                        .text_color(palette.muted)
                                        .text_align(Align::Center);
                                });
                            } else {
                                ui.list(visible.len())
                                    .row_height(44)
                                    .fill()
                                    .scrollbar(Scrollbar::Auto)
                                    .show(|ui, row| {
                                        let idx = visible[row];
                                        let item = &app.tools_state.discovered[idx];
                                        let checked = app
                                            .tools_state
                                            .discovered_checked
                                            .get(idx)
                                            .copied()
                                            .unwrap_or(false);
                                        let mut cb = checked;
                                        let (_, row_resp) = ui
                                            .row()
                                            .w_fill()
                                            .h(40)
                                            .px(8)
                                            .gap(8)
                                            .items_center()
                                            .rounded(palette.radius_md)
                                            .bg(if checked {
                                                palette.selection
                                            } else {
                                                Color::hex(0x000000).alpha(0.0)
                                            })
                                            .hover(|s| {
                                                if checked { s } else { s.bg(palette.hover) }
                                            })
                                            .children_with_response(|ui| {
                                                if ui
                                                    .checkbox(&mut cb, "")
                                                    .aria_label(&item.name)
                                                    .changed()
                                                {
                                                    toggle_index = Some(idx);
                                                }
                                                ui.column()
                                                    .w(Sizing::FILL)
                                                    .gap(1)
                                                    .children(|ui| {
                                                        ui.text(&item.name)
                                                            .text_size(12.5)
                                                            .text_color(palette.foreground)
                                                            .truncate();
                                                        ui.text(&item.detail)
                                                            .text_size(11)
                                                            .text_color(palette.muted)
                                                            .truncate();
                                                    });
                                            });
                                        ui.tooltip(
                                            &row_resp,
                                            format!("{}\n{}", item.name, item.detail),
                                        );
                                        if row_resp.hovered() {
                                            ui.set_cursor(CursorIcon::Pointer);
                                        }
                                        if row_resp.clicked() && toggle_index.is_none() {
                                            toggle_index = Some(idx);
                                        }
                                    });
                            }
                        });

                    // Footer: target category + Cancel + Import Selected
                    ui.row().w_fill().gap(8).items_center().children(|ui| {
                        let dest_text =
                            format!("{}{target_name}", i18n::t("导入至：", "To: "));
                        let dest_resp = ui
                            .text(&dest_text)
                            .text_size(11.5)
                            .text_color(palette.muted)
                            .w_fill()
                            .truncate()
                            .response();
                        ui.tooltip(&dest_resp, &target_name);

                        if ui
                            .button(i18n::t("取消", "Cancel"))
                            .outline()
                            .small()
                            .clicked()
                        {
                            do_close = true;
                        }
                        if ui
                            .button(i18n::t("导入所选", "Import Selected"))
                            .primary()
                            .small()
                            .disabled(loading || selected_count == 0)
                            .clicked()
                        {
                            do_import = true;
                        }
                    });
                });
        });

    if let Some(idx) = toggle_index
        && let Some(slot) = app.tools_state.discovered_checked.get_mut(idx)
    {
        *slot = !*slot;
    }
    if let Some(val) = do_select_all {
        logic::set_filtered_discovered_checked(
            &app.tools_state.discovered,
            &mut app.tools_state.discovered_checked,
            &app.tools_state.discover_filter,
            val,
        );
    }
    if do_rescan {
        logic::start_discover_scan(app);
    } else if do_import {
        logic::import_selected_discovered(app);
    } else if do_close {
        logic::close_discover(app);
    }
}

// =============================================================================
// 2. Check Broken Items Overlay
// =============================================================================

fn render_broken_overlay(app: &mut CpuiApp, ui: &mut Ui<'_>, palette: &FluentPalette) {
    // Automatically kick off background inspection on open.
    if !app.tools_state.broken_started {
        logic::start_broken_check(app);
    }

    // Expire 8-second undo timer cleanly without polling.
    if let Some(expires) = app.tools_state.undo_expires_at {
        let now = Instant::now();
        if now >= expires {
            logic::expire_broken_undo(app);
        } else {
            ui.request_repaint_after(expires.saturating_duration_since(now));
        }
    }

    let loading = app.tools_state.broken_loading;
    let count = app.tools_state.broken_items.len();

    let mut do_recheck = false;
    let mut do_close = false;
    let mut relocate_id: Option<i64> = None;
    let mut edit_id: Option<i64> = None;
    let mut remove_id: Option<i64> = None;
    let mut do_undo = false;
    let mut do_dismiss_undo = false;

    ui.column()
        .fill()
        .p(12)
        .center()
        .bg(palette.scrim)
        .children(|ui| {
            ui.column()
                .fill()
                .max_w(480)
                .p(12)
                .gap(8)
                .bg(palette.elevated)
                .border(palette.hairline, palette.elevated_stroke)
                .rounded(palette.radius_lg)
                .children(|ui| {
                    // Header
                    ui.row().w_fill().gap(6).items_center().children(|ui| {
                        ui.text(i18n::t("检查失效项目", "Check Broken Items"))
                            .text_size(14)
                            .font_semibold()
                            .text_color(palette.foreground)
                            .w_fill()
                            .truncate();

                        if ui
                            .button(i18n::t("重新检查", "Re-check"))
                            .outline()
                            .small()
                            .loading(loading)
                            .clicked()
                        {
                            do_recheck = true;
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
                            do_close = true;
                        }
                    });

                    // Summary description
                    let summary = if loading {
                        i18n::t(
                            "正在检查本地路径、PATH 命令与已安装应用…",
                            "Checking local paths, PATH commands, and installed apps…",
                        )
                        .to_string()
                    } else if count == 0 {
                        i18n::t(
                            "所有本地路径与应用目标均有效（已跳过网址）。",
                            "All local paths and app targets are valid (URLs skipped).",
                        )
                        .to_string()
                    } else if i18n::is_en() {
                        format!(
                            "Found {count} broken {} (URLs skipped):",
                            if count == 1 { "target" } else { "targets" }
                        )
                    } else {
                        format!("发现 {count} 个失效目标（未检查网页地址）：")
                    };
                    ui.text(&summary).text_size(12).text_color(palette.muted);

                    // Scrollable broken item list
                    ui.column()
                        .fill()
                        .p(6)
                        .bg(palette.navigation)
                        .border(palette.hairline, palette.subtle_stroke)
                        .rounded(palette.radius_md)
                        .children(|ui| {
                            if loading {
                                ui.column().fill().center().p(16).children(|ui| {
                                    ui.text(i18n::t("正在检查…", "Inspecting…"))
                                        .text_size(12)
                                        .text_color(palette.muted);
                                });
                            } else if count == 0 {
                                ui.column().fill().center().p(16).gap(6).children(|ui| {
                                    ui.icon(IconName::Check).size(20).text_color(palette.accent);
                                    ui.text(i18n::t("未发现失效项目", "No broken items found"))
                                        .text_size(12.5)
                                        .text_color(palette.muted);
                                });
                            } else {
                                ui.list(count)
                                    .row_height(80)
                                    .fill()
                                    .scrollbar(Scrollbar::Auto)
                                    .show(|ui, row| {
                                        let item = &app.tools_state.broken_items[row];
                                        let (_, card_resp) = ui
                                            .column()
                                            .w_fill()
                                            .h(74)
                                            .px(10)
                                            .py(6)
                                            .gap(3)
                                            .bg(palette.elevated)
                                            .border(palette.hairline, palette.subtle_stroke)
                                            .rounded(palette.radius_md)
                                            .children_with_response(|ui| {
                                                ui.row().w_fill().gap(4).items_center().children(
                                                    |ui| {
                                                        ui.text(&item.name)
                                                            .text_size(12.5)
                                                            .font_semibold()
                                                            .text_color(palette.foreground)
                                                            .w_fill()
                                                            .truncate();
                                                        if item.relocatable
                                                            && ui
                                                                .button(i18n::t(
                                                                    "重定位…",
                                                                    "Relocate…",
                                                                ))
                                                                .outline()
                                                                .small()
                                                                .clicked()
                                                        {
                                                            relocate_id = Some(item.id);
                                                        }
                                                        if ui
                                                            .button(i18n::t("编辑…", "Edit…"))
                                                            .outline()
                                                            .small()
                                                            .clicked()
                                                        {
                                                            edit_id = Some(item.id);
                                                        }
                                                        if ui
                                                            .button(i18n::t("移除", "Remove"))
                                                            .ghost()
                                                            .small()
                                                            .clicked()
                                                        {
                                                            remove_id = Some(item.id);
                                                        }
                                                    },
                                                );

                                                ui.text(&item.target)
                                                    .text_size(11)
                                                    .text_color(palette.muted)
                                                    .w_fill()
                                                    .truncate();

                                                ui.text(&item.reason)
                                                    .text_size(11)
                                                    .text_color(palette.danger)
                                                    .w_fill()
                                                    .truncate();
                                            });
                                        ui.tooltip(
                                            &card_resp,
                                            format!(
                                                "{}\n{}\n{}",
                                                item.name, item.target, item.reason
                                            ),
                                        );
                                    });
                            }
                        });

                    // 8-second Undo banner after removing an item
                    if app.tools_state.undo_count > 0 {
                        let undo_msg = if !app.tools_state.undo_error.is_empty() {
                            app.tools_state.undo_error.clone()
                        } else if i18n::is_en() {
                            format!(
                                "Removed {} item(s) from Raptim (undo within 8s)",
                                app.tools_state.undo_count
                            )
                        } else {
                            format!(
                                "已从 Raptim 移除 {} 项（8 秒内可撤销）",
                                app.tools_state.undo_count
                            )
                        };
                        ui.row()
                            .w_fill()
                            .px(10)
                            .py(6)
                            .gap(6)
                            .items_center()
                            .bg(palette.navigation)
                            .border(palette.hairline, palette.elevated_stroke)
                            .rounded(palette.radius_md)
                            .children(|ui| {
                                ui.text(&undo_msg)
                                    .text_size(12)
                                    .text_color(if app.tools_state.undo_error.is_empty() {
                                        palette.foreground
                                    } else {
                                        palette.danger
                                    })
                                    .w_fill()
                                    .truncate();
                                if ui
                                    .button(i18n::t("撤销", "Undo"))
                                    .primary()
                                    .small()
                                    .clicked()
                                {
                                    do_undo = true;
                                }
                                let dismiss = i18n::t("关闭提示", "Dismiss");
                                if ui
                                    .button(dismiss)
                                    .icon(IconName::Close)
                                    .icon_only()
                                    .ghost()
                                    .small()
                                    .tooltip(dismiss)
                                    .clicked()
                                {
                                    do_dismiss_undo = true;
                                }
                            });
                    }
                });
        });

    if let Some(id) = relocate_id {
        logic::relocate_broken_item(app, id);
    } else if let Some(id) = edit_id {
        app.events
            .send(AppEvent::UiCommand(UiCommand::OpenEditor(id)));
    } else if let Some(id) = remove_id {
        logic::remove_broken_item(app, id);
    } else if do_undo {
        logic::undo_broken_removal(app);
    } else if do_dismiss_undo {
        logic::expire_broken_undo(app);
    } else if do_recheck {
        logic::start_broken_check(app);
    } else if do_close {
        logic::close_broken(app);
    }
}

// =============================================================================
// 3. Batch Path Conversion Overlay
// =============================================================================

fn render_conversion_overlay(app: &mut CpuiApp, ui: &mut Ui<'_>, palette: &FluentPalette) {
    if !app.tools_state.conversion_initialized {
        logic::init_conversion_session(app);
        if !app.tools_state.conversion_open {
            return;
        }
    }

    let mut relative = app.tools_state.conversion_relative;
    let mut mode_changed = false;
    let mut select_all: Option<bool> = None;
    let mut toggle_expand_group: Option<i64> = None;
    let mut toggle_group_id: Option<i64> = None;
    let mut toggle_cat_id: Option<i64> = None;
    let mut do_apply = false;
    let mut do_close = false;

    let tree = logic::build_conversion_tree(
        &app.collections,
        &app.settings,
        &app.tools_state.conversion_scope,
        &app.tools_state.conversion_expanded,
    );

    let orig_by_id: HashMap<i64, &str> = app
        .tools_state
        .conversion_preview
        .as_ref()
        .map(|p| {
            p.selected
                .iter()
                .map(|e| (e.id, e.target.value()))
                .collect()
        })
        .unwrap_or_default();

    let (selected_items, convertible_count, unchanged_count, skipped_count) = app
        .tools_state
        .conversion_preview
        .as_ref()
        .map_or((0, 0, 0, 0), |p| {
            (
                p.selected.len(),
                p.entries.len(),
                p.unchanged,
                p.skipped.len(),
            )
        });
    let can_apply = !app.tools_state.conversion_scope.is_empty()
        && convertible_count > 0
        && !app.main_view.busy
        && !app.importing;

    ui.column()
        .fill()
        .p(12)
        .center()
        .bg(palette.scrim)
        .children(|ui| {
            ui.column()
                .fill()
                .max_w(480)
                .p(12)
                .gap(8)
                .bg(palette.elevated)
                .border(palette.hairline, palette.elevated_stroke)
                .rounded(palette.radius_lg)
                .children(|ui| {
                    // Header
                    ui.row().w_fill().gap(6).items_center().children(|ui| {
                        ui.text(i18n::t("批量转换路径", "Batch Path Conversion"))
                            .text_size(14)
                            .font_semibold()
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
                            .tooltip(close)
                            .clicked()
                        {
                            do_close = true;
                        }
                    });

                    // Relative vs Absolute mode toggle + Select All / Clear
                    ui.row().w_fill().gap(6).items_center().children(|ui| {
                        if ui
                            .segmented(&mut relative)
                            .small()
                            .aria_label(i18n::t("路径转换模式", "Path conversion mode"))
                            .children(|g| {
                                g.item(true, i18n::t("转为相对路径", "Relative"));
                                g.item(false, i18n::t("转为绝对路径", "Absolute"));
                            })
                        {
                            mode_changed = true;
                        }
                        ui.spacer();
                        if ui.button(i18n::t("全选", "All")).outline().small().clicked() {
                            select_all = Some(true);
                        }
                        if ui.button(i18n::t("清空", "Clear")).outline().small().clicked() {
                            select_all = Some(false);
                        }
                    });

                    // Expandable Group/Category tri-state checkbox tree
                    ui.scroll()
                        .w_fill()
                        .h(124)
                        .p(6)
                        .gap(2)
                        .bg(palette.navigation)
                        .border(palette.hairline, palette.subtle_stroke)
                        .rounded(palette.radius_md)
                        .scrollbar(Scrollbar::Auto)
                        .children(|ui| {
                            if tree.is_empty() {
                                ui.text(i18n::t(
                                    "没有可转换的普通分类（已跳过只读关联文件夹）",
                                    "No writable categories available (linked folders skipped)",
                                ))
                                .text_size(12)
                                .text_color(palette.muted);
                            }
                            for group in &tree {
                                ui.key(("conv_grp", group.id), |ui| {
                                    ui.row()
                                        .w_fill()
                                        .px(4)
                                        .py(3)
                                        .gap(4)
                                        .items_center()
                                        .rounded(palette.radius_sm)
                                        .hover(|s| s.bg(palette.hover))
                                        .children(|ui| {
                                            let chevron = if group.expanded {
                                                IconName::ChevronDown
                                            } else {
                                                IconName::ChevronRight
                                            };
                                            let exp_tip = if group.expanded {
                                                i18n::t("收起分组", "Collapse group")
                                            } else {
                                                i18n::t("展开分组", "Expand group")
                                            };
                                            if ui
                                                .button(exp_tip)
                                                .icon(chevron)
                                                .icon_only()
                                                .ghost()
                                                .small()
                                                .tooltip(exp_tip)
                                                .clicked()
                                            {
                                                toggle_expand_group = Some(group.id);
                                            }

                                            let mut checked = group.state == TriState::Checked;
                                            let partial = group.state == TriState::Indeterminate;
                                            if ui
                                                .checkbox(&mut checked, &group.name)
                                                .indeterminate(partial)
                                                .changed()
                                            {
                                                toggle_group_id = Some(group.id);
                                            }
                                        });

                                    if group.expanded {
                                        for (cat_id, cat_name, is_checked) in &group.children {
                                            ui.key(("conv_cat", *cat_id), |ui| {
                                                ui.row()
                                                    .w_fill()
                                                    .pl(30)
                                                    .pr(6)
                                                    .py(3)
                                                    .items_center()
                                                    .rounded(palette.radius_sm)
                                                    .hover(|s| s.bg(palette.hover))
                                                    .children(|ui| {
                                                        let mut cb = *is_checked;
                                                        if ui.checkbox(&mut cb, cat_name).changed()
                                                        {
                                                            toggle_cat_id = Some(*cat_id);
                                                        }
                                                    });
                                            });
                                        }
                                    }
                                });
                            }
                        });

                    // Live conversion preview summary + preview table
                    ui.column()
                        .fill()
                        .p(8)
                        .gap(6)
                        .bg(palette.navigation)
                        .border(palette.hairline, palette.subtle_stroke)
                        .rounded(palette.radius_md)
                        .children(|ui| {
                            let summary = if i18n::is_en() {
                                format!(
                                    "Selected {} scope(s) · {selected_items} item(s) | Convertible {convertible_count} · Unchanged {unchanged_count} · Skipped {skipped_count}",
                                    app.tools_state.conversion_scope.len()
                                )
                            } else {
                                format!(
                                    "已选 {} 个分类 · {selected_items} 项 | 可转换 {convertible_count} · 无需修改 {unchanged_count} · 跨盘/跳过 {skipped_count}",
                                    app.tools_state.conversion_scope.len()
                                )
                            };
                            ui.text(&summary)
                                .text_size(12)
                                .font_semibold()
                                .text_color(palette.foreground);

                            if !app.tools_state.conversion_status.is_empty() {
                                ui.text(&app.tools_state.conversion_status)
                                    .text_size(11.5)
                                    .text_color(palette.accent);
                            }

                            if let Some(preview) = &app.tools_state.conversion_preview {
                                ui.scroll()
                                    .fill()
                                    .gap(4)
                                    .scrollbar(Scrollbar::Auto)
                                    .children(|ui| {
                                        if preview.entries.is_empty() && preview.skipped.is_empty()
                                        {
                                            ui.text(i18n::t(
                                                "当前选中范围内没有需要修改的项目。",
                                                "No items need path conversion in the selected scope.",
                                            ))
                                            .text_size(11.5)
                                            .text_color(palette.muted);
                                        }

                                        for entry in &preview.entries {
                                            let before = orig_by_id
                                                .get(&entry.id)
                                                .copied()
                                                .unwrap_or_default();
                                            let after = entry.target.value();
                                            ui.column()
                                                .w_fill()
                                                .px(8)
                                                .py(5)
                                                .gap(2)
                                                .bg(palette.elevated)
                                                .border(palette.hairline, palette.subtle_stroke)
                                                .rounded(palette.radius_sm)
                                                .children(|ui| {
                                                    ui.text(&entry.name)
                                                        .text_size(12)
                                                        .font_semibold()
                                                        .text_color(palette.foreground)
                                                        .truncate();
                                                    ui.text(before)
                                                        .mono()
                                                        .text_size(11)
                                                        .text_color(palette.muted)
                                                        .truncate();
                                                    ui.text(format!("-> {after}"))
                                                        .mono()
                                                        .text_size(11)
                                                        .text_color(palette.accent)
                                                        .truncate();
                                                });
                                        }

                                        if !preview.skipped.is_empty() {
                                            ui.text(i18n::t(
                                                "跳过项目（跨驱动器或无文件路径）：",
                                                "Skipped items (cross-drive or non-path):",
                                            ))
                                            .text_size(11.5)
                                            .font_semibold()
                                            .text_color(palette.muted);
                                            for skipped in &preview.skipped {
                                                ui.text(skipped)
                                                    .text_size(11)
                                                    .text_color(palette.danger);
                                            }
                                        }
                                    });
                            }
                        });

                    // Footer buttons
                    ui.row().w_fill().gap(8).justify_end().children(|ui| {
                        if ui
                            .button(i18n::t("取消", "Cancel"))
                            .outline()
                            .small()
                            .clicked()
                        {
                            do_close = true;
                        }
                        if ui
                            .button(i18n::t("应用转换", "Apply"))
                            .primary()
                            .small()
                            .disabled(!can_apply)
                            .clicked()
                        {
                            do_apply = true;
                        }
                    });
                });
        });

    if let Some(group_id) = toggle_expand_group
        && !app.tools_state.conversion_expanded.remove(&group_id)
    {
        app.tools_state.conversion_expanded.insert(group_id);
    }
    let mut needs_recompute = false;
    if mode_changed {
        app.tools_state.conversion_relative = relative;
        app.tools_state.conversion_status.clear();
        needs_recompute = true;
    }
    if let Some(all) = select_all {
        logic::set_all_conversion_scope(
            &mut app.tools_state.conversion_scope,
            &app.collections,
            &app.settings,
            all,
        );
        app.tools_state.conversion_status.clear();
        needs_recompute = true;
    }
    if let Some(group_id) = toggle_group_id {
        logic::toggle_conversion_group(
            &mut app.tools_state.conversion_scope,
            &app.collections,
            &app.settings,
            group_id,
        );
        app.tools_state.conversion_status.clear();
        needs_recompute = true;
    }
    if let Some(cat_id) = toggle_cat_id {
        logic::toggle_conversion_category(
            &mut app.tools_state.conversion_scope,
            &app.settings,
            cat_id,
        );
        app.tools_state.conversion_status.clear();
        needs_recompute = true;
    }
    if needs_recompute {
        logic::recompute_conversion_preview(app);
    }

    if do_apply {
        logic::apply_conversion(app);
    } else if do_close {
        logic::close_conversion(app);
    }
}

pub fn render_fallback_window(_app: &mut CpuiApp, ui: &mut Ui<'_>) {
    ui.column().fill().center().p(16).children(|ui| {
        ui.text("Raptim");
    });
}
