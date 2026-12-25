//! Full M4 tools overlays rendered inside MainWindow:
//! 1. Scan & Import Software (`discover_open`)
//! 2. Check Broken Items (`broken_open`) with Relocate, Edit, and Remove + 8s Undo
//! 3. Batch Path Conversion (`conversion_open`) with Relative/Absolute toggle, expandable
//!    Group/Category tri-state checkbox tree, live before->after preview table, and atomic apply

pub(crate) mod logic;

use crate::state::{AppEvent, CpuiApp, UiCommand};
use crate::theme::FluentPalette;
use crate::ui_helpers;
use cpui::{Align, CursorIcon, IconName, Key, Place, Scrollbar, Sizing, Ui};
use logic::TriState;
use raptim_core::{commands::ConversionPreview, i18n, platform::DiscoveredApp};
use std::{
    collections::{HashMap, HashSet},
    time::Instant,
};

#[derive(Clone, Debug, Default)]
pub struct BrokenItem {
    pub id: i64,
    pub name: String,
    pub target: String,
    pub reason: String,
    pub relocatable: bool,
}

/// Tools overlay state (owned by `views/tools_view.rs`).
#[derive(Default)]
pub struct ToolsState {
    pub(crate) discover_open: bool,
    pub(crate) discover_loading: bool,
    pub(crate) discover_filter: String,
    pub(crate) discovered: Vec<DiscoveredApp>,
    pub(crate) discovered_checked: Vec<bool>,
    pub(crate) discover_generation: u64,
    pub(crate) discover_collection: i64,
    pub(crate) broken_open: bool,
    pub(crate) broken_loading: bool,
    pub(crate) broken_items: Vec<BrokenItem>,
    pub(crate) broken_generation: u64,
    pub(crate) conversion_open: bool,
    pub(crate) conversion_relative: bool,
    pub(crate) conversion_preview: Option<ConversionPreview>,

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
    pub(crate) import_open: bool,
    pub(crate) import_busy_source: Option<String>,
    pub(crate) import_generation: u64,
    pub(crate) import_detected_paths: Vec<(String, Option<std::path::PathBuf>)>,
}

impl ToolsState {
    pub fn any_open(&self) -> bool {
        self.discover_open || self.broken_open || self.conversion_open || self.import_open
    }

    /// Opens the external-launcher Import Data overlay without querying disk paths.
    #[inline(never)]
    pub fn open_preview_import(&mut self) {
        self.import_generation = self.import_generation.wrapping_add(1).max(1);
        self.import_busy_source = None;
        self.import_detected_paths.clear();
        self.import_open = true;
    }

    /// Opens the Scan & Import overlay with pre-populated rows without spawning a system scan.
    #[inline(never)]
    pub fn open_preview_discover(
        &mut self,
        collection_id: i64,
        apps: Vec<DiscoveredApp>,
        checked: Vec<bool>,
    ) {
        self.discover_generation = self.discover_generation.wrapping_add(1).max(1);
        self.discover_init_gen = self.discover_generation;
        self.discover_filtered_gen = self.discover_generation;
        self.discover_collection = collection_id;
        self.discover_loading = false;
        self.discover_filter.clear();
        self.discover_focus_filter = false;
        self.discovered = apps;
        self.discovered_checked = checked;
        self.discover_open = true;
    }

    /// Opens the Broken Items overlay with pre-populated items without spawning a disk probe.
    #[inline(never)]
    pub fn open_preview_broken(&mut self, items: Vec<BrokenItem>) {
        self.broken_started = true;
        self.broken_loading = false;
        self.broken_items = items;
        self.broken_open = true;
    }

    /// Opens the Batch Path Conversion overlay with pre-computed scope and preview.
    #[inline(never)]
    pub fn open_preview_conversion(
        &mut self,
        relative: bool,
        scope: HashSet<i64>,
        expanded: HashSet<i64>,
        preview: ConversionPreview,
    ) {
        self.conversion_initialized = true;
        self.conversion_relative = relative;
        self.conversion_scope = scope;
        self.conversion_expanded = expanded;
        self.conversion_preview = Some(preview);
        self.conversion_status.clear();
        self.conversion_open = true;
    }
}

pub(crate) fn close_all_and_cleanup(app: &mut CpuiApp) {
    logic::close_all_and_cleanup(app);
}

pub(crate) fn start_discover_scan(app: &mut CpuiApp) {
    logic::start_discover_scan(app);
}

/// Full-window scrim + elevated Fluent tools modal positioned below the titlebar at
/// `top(38).left(12).right(12).bottom(12)` matching `ui/app.slint`. Returns `true` if the outer
/// scrim backdrop was clicked.
#[inline(never)]
fn tools_modal_card(
    ui: &mut Ui<'_>,
    palette: &FluentPalette,
    insets: (f32, f32, f32, f32),
    progress: f32,
    body: &mut dyn FnMut(&mut Ui<'_>),
) -> bool {
    let t = progress.clamp(0.0, 1.0);
    let (pad_l, pad_r, pad_t, pad_b) = insets;
    let (_, scrim_resp) = ui
        .overlay(Place::Fill)
        .pt(38.0 + pad_t)
        .pl(12.0 + pad_l)
        .pr(12.0 + pad_r)
        .pb(12.0 + pad_b)
        .bg(palette.scrim.alpha(palette.scrim.a * t))
        .children_with_response(|ui| {
            let _ = ui
                .column()
                .fill()
                .p(12)
                .gap(8)
                .bg(palette.elevated)
                .border(palette.hairline, palette.elevated_stroke)
                .rounded(palette.radius_lg)
                .shadow_md()
                .opacity(t)
                .offset(0.0, (1.0 - t) * 8.0)
                .children_with_response(|ui| {
                    body(ui);
                });
        });
    scrim_resp.clicked()
}

/// Compact `h(24)` Fluent outline button (`Relocate` / `Edit` / `Remove` in broken-item cards).
#[inline(never)]
fn compact_outline_button(ui: &mut Ui<'_>, palette: &FluentPalette, label: &str) -> bool {
    let t = ui.theme();
    let resp = ui.stack().h(24).children(|ui| {
        let resp = ui
            .canvas(Sizing::FILL, 24)
            .focusable()
            .keys(&[Key::Enter, Key::Space])
            .rounded(palette.radius_sm)
            .aria_role(cpui::accesskit::Role::Button)
            .aria_label(label)
            .paint(|_| {});
        let bg = if resp.pressed() {
            palette.active
        } else if resp.hovered() {
            palette.navigation
        } else {
            palette.control_bg
        };
        let border = if resp.focus_visible() {
            palette.accent
        } else if resp.hovered() {
            t.border_strong
        } else {
            t.border
        };
        ui.row()
            .h(24)
            .px(8)
            .center()
            .bg(bg)
            .border(1, border)
            .rounded(palette.radius_sm)
            .children(|ui| {
                ui.text(label).text_size(12).text_color(palette.foreground);
            });
        resp
    });
    if resp.hovered() {
        ui.set_cursor(CursorIcon::Pointer);
    }
    resp.clicked()
}

#[inline(never)]
pub fn render_overlays(app: &mut CpuiApp, ui: &mut Ui<'_>, palette: &FluentPalette, progress: f32) {
    let was_open = app.tools_state.any_open();
    if app.tools_state.discover_open {
        render_discover_overlay(app, ui, palette, progress);
    } else if app.tools_state.broken_open {
        render_broken_overlay(app, ui, palette, progress);
    } else if app.tools_state.conversion_open {
        render_conversion_overlay(app, ui, palette, progress);
    } else if app.tools_state.import_open {
        render_import_overlay(app, ui, palette, progress);
    }

    // Handle Escape AFTER rendering widgets so any CPUI popup/select inside a tools overlay
    // closes first, and honor cross-frame IME commit guard.
    let composing_blocked = !ui.input().preedit.is_empty()
        || (app.main_view.was_composing
            && (!ui.input().text.is_empty()
                || ui.input().ime_committed
                || ui.input().keys.contains(&Key::Escape)));
    let import_blocked =
        app.tools_state.import_open && (app.is_data_import_busy() || app.file_dialog_open());
    if was_open
        && app.tools_state.any_open()
        && !composing_blocked
        && !import_blocked
        && ui.key_pressed(Key::Escape)
    {
        let _ = ui.take_key(Key::Escape);
        logic::close_all_and_cleanup(app);
    }
}

// =============================================================================
// 1. Scan & Import Software Overlay
// =============================================================================

#[inline(never)]
fn render_discover_overlay(
    app: &mut CpuiApp,
    ui: &mut Ui<'_>,
    palette: &FluentPalette,
    progress: f32,
) {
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

    let insets = crate::views::main_view::dock_insets(
        app.main_view.dock_edge,
        app.main_view.dock_overhang_dip,
    );
    let backdrop_clicked = tools_modal_card(ui, palette, insets, progress, &mut |ui| {
        // Header
        ui.row()
            .w_fill()
            .h(28)
            .gap(6)
            .items_center()
            .children(|ui| {
                ui_helpers::text_truncate(
                    ui,
                    i18n::t("扫描导入已安装软件", "Scan & Import Installed Apps"),
                    14.0,
                    true,
                    palette.foreground,
                );

                if ui_helpers::chrome_icon_button(
                    ui,
                    palette,
                    IconName::Refresh,
                    i18n::t("重新扫描", "Rescan"),
                    false,
                    false,
                    !loading,
                )
                .clicked()
                {
                    do_rescan = true;
                }

                if ui_helpers::chrome_icon_button(
                    ui,
                    palette,
                    IconName::Close,
                    i18n::t("关闭", "Close"),
                    false,
                    true,
                    true,
                )
                .clicked()
                {
                    do_close = true;
                }
            });

        // Keyword filter box (`h(28)`)
        let filter_resp = ui
            .text_input(&mut app.tools_state.discover_filter)
            .placeholder(i18n::t("按名称或路径筛选…", "Filter by name or path…"))
            .clearable()
            .w_fill()
            .response();
        if std::mem::take(&mut app.tools_state.discover_focus_filter) {
            ui.focus(&filter_resp);
        }

        // Select All / Select None (`h(26)` outline) + counter
        ui.row()
            .w_fill()
            .h(26)
            .gap(6)
            .items_center()
            .children(|ui| {
                if ui
                    .button(i18n::t("全选", "All"))
                    .outline()
                    .small()
                    .disabled(loading || visible.is_empty())
                    .clicked()
                {
                    do_select_all = Some(true);
                }
                if ui
                    .button(i18n::t("全不选", "None"))
                    .outline()
                    .small()
                    .disabled(loading || visible.is_empty())
                    .clicked()
                {
                    do_select_all = Some(false);
                }
                let total_count = app.tools_state.discovered.len();
                let counter = if loading {
                    i18n::t("正在扫描系统已安装软件…", "Scanning installed apps…").to_string()
                } else if app.tools_state.discover_filter.trim().is_empty() {
                    if i18n::is_en() {
                        format!("{selected_count} / {total_count} selected")
                    } else {
                        format!("已选 {selected_count} / {total_count} 项")
                    }
                } else if i18n::is_en() {
                    format!(
                        "{selected_count} / {total_count} selected ({} shown)",
                        visible.len()
                    )
                } else {
                    format!(
                        "已选 {selected_count} / {total_count} 项（显示 {} 项）",
                        visible.len()
                    )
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
                        .row_height(42)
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
                                    ui_helpers::transparent()
                                })
                                .hover(|s| if checked { s } else { s.bg(palette.hover) })
                                .children_with_response(|ui| {
                                    if ui.checkbox(&mut cb, "").aria_label(&item.name).changed() {
                                        toggle_index = Some(idx);
                                    }
                                    ui.column().w(Sizing::FILL).gap(1).children(|ui| {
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
                            ui.tooltip(&row_resp, format!("{}\n{}", item.name, item.detail));
                            if row_resp.hovered() {
                                ui.set_cursor(CursorIcon::Pointer);
                            }
                            if row_resp.clicked() && toggle_index.is_none() {
                                toggle_index = Some(idx);
                            }
                        });
                }
            });

        // Footer: target category + `outline` Cancel + `primary` Import
        ui.row()
            .w_fill()
            .h(28)
            .gap(8)
            .items_center()
            .children(|ui| {
                let dest_text = format!("{}{target_name}", i18n::t("导入至：", "To: "));
                let dest_resp = ui
                    .text(&dest_text)
                    .text_size(11.5)
                    .text_color(palette.muted)
                    .w_fill()
                    .truncate()
                    .response();
                ui.tooltip(&dest_resp, &target_name);

                ui.column().min_w(68).children(|ui| {
                    if ui
                        .button(i18n::t("取消", "Cancel"))
                        .outline()
                        .w_fill()
                        .clicked()
                    {
                        do_close = true;
                    }
                });
                ui.column().min_w(76).children(|ui| {
                    if ui
                        .button(i18n::t("导入所选", "Import"))
                        .primary()
                        .w_fill()
                        .disabled(loading || selected_count == 0)
                        .clicked()
                    {
                        do_import = true;
                    }
                });
            });
    });
    if backdrop_clicked {
        do_close = true;
    }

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

#[inline(never)]
fn render_broken_overlay(
    app: &mut CpuiApp,
    ui: &mut Ui<'_>,
    palette: &FluentPalette,
    progress: f32,
) {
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

    let insets = crate::views::main_view::dock_insets(
        app.main_view.dock_edge,
        app.main_view.dock_overhang_dip,
    );
    let backdrop_clicked = tools_modal_card(ui, palette, insets, progress, &mut |ui| {
        // Header
        ui.row()
            .w_fill()
            .h(28)
            .gap(6)
            .items_center()
            .children(|ui| {
                ui_helpers::text_truncate(
                    ui,
                    i18n::t("检查失效项目", "Check Broken Items"),
                    14.0,
                    true,
                    palette.foreground,
                );

                if ui
                    .button(i18n::t("重新检查", "Re-check"))
                    .outline()
                    .small()
                    .loading(loading)
                    .clicked()
                {
                    do_recheck = true;
                }

                if ui_helpers::chrome_icon_button(
                    ui,
                    palette,
                    IconName::Close,
                    i18n::t("关闭", "Close"),
                    false,
                    true,
                    true,
                )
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

        // Scrollable broken item list (`h(72)` elevated item cards on `bg(navigation)`)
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
                        .row_height(78)
                        .fill()
                        .scrollbar(Scrollbar::Auto)
                        .show(|ui, row| {
                            let item = &app.tools_state.broken_items[row];
                            let (_, card_resp) =
                                ui.column()
                                    .w_fill()
                                    .h(72)
                                    .pl(10)
                                    .pr(8)
                                    .py(6)
                                    .gap(3)
                                    .bg(palette.elevated)
                                    .border(palette.hairline, palette.subtle_stroke)
                                    .rounded(palette.radius_md)
                                    .children_with_response(|ui| {
                                        ui.row().w_fill().h(24).gap(6).items_center().children(
                                            |ui| {
                                                ui.text(&item.name)
                                                    .text_size(13)
                                                    .font_semibold()
                                                    .text_color(palette.foreground)
                                                    .w_fill()
                                                    .truncate();
                                                if item.relocatable
                                                    && compact_outline_button(
                                                        ui,
                                                        palette,
                                                        i18n::t("重定位", "Relocate"),
                                                    )
                                                {
                                                    relocate_id = Some(item.id);
                                                }
                                                if compact_outline_button(
                                                    ui,
                                                    palette,
                                                    i18n::t("编辑", "Edit"),
                                                ) {
                                                    edit_id = Some(item.id);
                                                }
                                                if compact_outline_button(
                                                    ui,
                                                    palette,
                                                    i18n::t("移除", "Remove"),
                                                ) {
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
                                format!("{}\n{}\n{}", item.name, item.target, item.reason),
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
                    if ui_helpers::chrome_icon_button(
                        ui,
                        palette,
                        IconName::Close,
                        i18n::t("关闭提示", "Dismiss"),
                        false,
                        false,
                        true,
                    )
                    .clicked()
                    {
                        do_dismiss_undo = true;
                    }
                });
        }
    });
    if backdrop_clicked {
        do_close = true;
    }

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

#[inline(never)]
fn render_conversion_overlay(
    app: &mut CpuiApp,
    ui: &mut Ui<'_>,
    palette: &FluentPalette,
    progress: f32,
) {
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

    let insets = crate::views::main_view::dock_insets(
        app.main_view.dock_edge,
        app.main_view.dock_overhang_dip,
    );
    let backdrop_clicked = tools_modal_card(ui, palette, insets, progress, &mut |ui| {
        if ui_helpers::modal_header(
            ui,
            palette,
            i18n::t("批量转换路径", "Batch Path Conversion"),
        ) {
            do_close = true;
        }

        // Relative vs Absolute mode toggle (`h(28)`) + `h(26)` outline Select All / Clear
        ui.row()
            .w_fill()
            .h(28)
            .gap(6)
            .items_center()
            .children(|ui| {
                if ui
                    .segmented(&mut relative)
                    .aria_label(i18n::t("路径转换模式", "Path conversion mode"))
                    .children(|g| {
                        g.item(true, i18n::t("转为相对路径", "Relative"));
                        g.item(false, i18n::t("转为绝对路径", "Absolute"));
                    })
                {
                    mode_changed = true;
                }
                ui.spacer();
                if ui
                    .button(i18n::t("全选", "All"))
                    .outline()
                    .small()
                    .clicked()
                {
                    select_all = Some(true);
                }
                if ui
                    .button(i18n::t("清空", "Clear"))
                    .outline()
                    .small()
                    .clicked()
                {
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
            .scrollbar_gutter()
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
                                            if ui.checkbox(&mut cb, cat_name).changed() {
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
                                    .scrollbar_gutter()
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

        // Footer buttons (`outline` Cancel + `primary` Apply at `h(28)`)
        ui.row().w_fill().gap(8).justify_end().children(|ui| {
            ui.column().min_w(72).children(|ui| {
                if ui
                    .button(i18n::t("取消", "Cancel"))
                    .outline()
                    .w_fill()
                    .clicked()
                {
                    do_close = true;
                }
            });
            ui.column().min_w(72).children(|ui| {
                if ui
                    .button(i18n::t("应用转换", "Apply"))
                    .primary()
                    .w_fill()
                    .disabled(!can_apply)
                    .clicked()
                {
                    do_apply = true;
                }
            });
        });
    });
    if backdrop_clicked {
        do_close = true;
    }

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

// =============================================================================
// 4. External Launcher Data Import Overlay (pure-text source list)
// =============================================================================

#[inline(never)]
fn render_import_overlay(
    app: &mut CpuiApp,
    ui: &mut Ui<'_>,
    palette: &FluentPalette,
    progress: f32,
) {
    let importers = raptim_core::data_import::importers();
    if app.tools_state.import_detected_paths.len() != importers.len() {
        app.tools_state.import_detected_paths = importers
            .iter()
            .map(|imp| (imp.descriptor().id.to_string(), imp.detected_path()))
            .collect();
    }

    let import_busy = app.is_data_import_busy();
    let dialog_busy = app.file_dialog_open() || import_busy;
    let insets = crate::views::main_view::dock_insets(
        app.main_view.dock_edge,
        app.main_view.dock_overhang_dip,
    );

    let mut do_close = false;
    let mut picked_source: Option<&'static str> = None;

    let backdrop_clicked = tools_modal_card(ui, palette, insets, progress, &mut |ui| {
        // Header row
        ui.row()
            .w_fill()
            .gap(8)
            .items_center()
            .justify_between()
            .children(|ui| {
                ui.row().gap(6).items_center().children(|ui| {
                    ui.icon(IconName::FolderOpen)
                        .size(16)
                        .text_color(palette.accent);
                    ui.text(i18n::t("导入数据", "Import Data"))
                        .text_size(14)
                        .font_semibold()
                        .text_color(palette.foreground);
                });
                if !dialog_busy
                    && ui_helpers::chrome_icon_button(
                        ui,
                        palette,
                        IconName::Close,
                        i18n::t("关闭", "Close"),
                        false,
                        false,
                        true,
                    )
                    .clicked()
                {
                    do_close = true;
                }
            });

        ui.text(i18n::t(
            "选择要导入数据的软件，然后选择它保存数据的文件。每个来源分组会创建或复用同名分组，重复项目会自动跳过。",
            "Choose a launcher and select its data file. Each source group maps to a Raptim group with the same name, and duplicates are skipped.",
        ))
        .text_size(12)
        .text_color(palette.muted);

        ui.scroll()
            .fill()
            .gap(8)
            .scrollbar(Scrollbar::Auto)
            .children(|ui| {
                for importer in importers {
                    let desc = importer.descriptor();
                    let is_this_busy = app
                        .tools_state
                        .import_busy_source
                        .as_deref()
                        .is_some_and(|id| id == desc.id);
                    let detected = app
                        .tools_state
                        .import_detected_paths
                        .iter()
                        .find(|(id, _)| id == desc.id)
                        .and_then(|(_, path)| path.as_ref());

                    ui.column()
                        .w_fill()
                        .gap(6)
                        .p(10)
                        .bg(palette.surface)
                        .border(palette.hairline, palette.subtle_stroke)
                        .rounded(palette.radius_md)
                        .children(|ui| {
                            ui.row()
                                .w_fill()
                                .gap(8)
                                .items_center()
                                .justify_between()
                                .children(|ui| {
                                    ui.text(desc.name())
                                        .text_size(13)
                                        .font_semibold()
                                        .text_color(palette.foreground)
                                        .truncate();
                                    ui.row()
                                        .px(6)
                                        .py(2)
                                        .bg(palette.control_bg)
                                        .border(palette.hairline, palette.subtle_stroke)
                                        .rounded(palette.radius_sm)
                                        .children(|ui| {
                                            ui.text(desc.data_file_name())
                                                .mono()
                                                .text_size(11)
                                                .text_color(palette.muted);
                                        });
                                });

                            let location_line = format!(
                                "{}{}",
                                i18n::t("存储位置：", "Location: "),
                                desc.location()
                            );
                            let loc_resp = ui
                                .text(&location_line)
                                .text_size(11.5)
                                .text_color(palette.muted)
                                .w_fill()
                                .response();
                            ui.tooltip(&loc_resp, &location_line);

                            if let Some(path) = detected {
                                let path_text = path.to_string_lossy().into_owned();
                                let detected_line = format!(
                                    "{}{}",
                                    i18n::t("已检测到：", "Detected at: "),
                                    path_text
                                );
                                let det_resp = ui
                                    .text(&detected_line)
                                    .text_size(11)
                                    .text_color(palette.accent)
                                    .w_fill()
                                    .truncate()
                                    .response();
                                ui.tooltip(&det_resp, &path_text);
                            }

                            let btn_label = if is_this_busy {
                                i18n::t("正在导入…", "Importing…")
                            } else {
                                i18n::t("选择文件并导入", "Choose file & import")
                            };
                            if ui
                                .button(btn_label)
                                .outline()
                                .w_fill()
                                .loading(is_this_busy)
                                .disabled(dialog_busy)
                                .clicked()
                            {
                                picked_source = Some(desc.id);
                            }
                        });
                }
            });
    });

    if let Some(source_id) = picked_source {
        logic::begin_external_import_pick(app, source_id);
    } else if (backdrop_clicked || do_close) && !dialog_busy {
        logic::close_import(app);
    }
}

#[inline(never)]
pub fn render_fallback_window(_app: &mut CpuiApp, ui: &mut Ui<'_>) {
    ui.column().fill().center().p(16).children(|ui| {
        ui.text("Raptim");
    });
}

#[cfg(test)]
mod tests {
    use super::*;
    use cpui::{App, Context, Offscreen};

    struct ToolsControlsHarness {
        backdrop_clicks: u32,
        btn_clicks: u32,
        btn_rect: cpui::Rect,
    }

    impl App for ToolsControlsHarness {
        fn ui(&mut self, ui: &mut Ui<'_>) {
            let palette = FluentPalette::for_mode(false, 1.0);
            ui.stack().fill().bg(palette.canvas).children(|ui| {
                let clicked_bg =
                    tools_modal_card(ui, &palette, (0.0, 0.0, 0.0, 0.0), 1.0, &mut |ui| {
                        let (_, r) = ui.row().children_with_response(|ui| {
                            if compact_outline_button(ui, &palette, "重定位") {
                                self.btn_clicks += 1;
                            }
                        });
                        self.btn_rect = r.rect();
                    });
                if clicked_bg {
                    self.backdrop_clicks += 1;
                }
            });
        }
    }

    #[test]
    fn tools_modal_and_compact_outline_button_support_keyboard_and_bounds() {
        let (light, _) = crate::theme::themes();
        let mut renderer = Offscreen::new(396.0, 540.0, 1.0).unwrap();
        let mut ctx = Context::new(light);
        let mut app = ToolsControlsHarness {
            backdrop_clicks: 0,
            btn_clicks: 0,
            btn_rect: cpui::Rect::default(),
        };

        ctx.frame(&mut renderer, &mut app);
        ctx.frame(&mut renderer, &mut app);
        assert!(
            app.btn_rect.w > 24.0 && (app.btn_rect.h - 24.0).abs() < 0.5,
            "compact_outline_button should size to text width and 24px height, got {:?}",
            app.btn_rect
        );

        // Tab focuses compact_outline_button and Enter/Space activates it.
        ctx.input.keys.push(Key::Tab);
        ctx.frame(&mut renderer, &mut app);
        ctx.input.keys.push(Key::Enter);
        ctx.frame(&mut renderer, &mut app);
        assert_eq!(app.btn_clicks, 1);

        ctx.input.keys.push(Key::Space);
        ctx.frame(&mut renderer, &mut app);
        assert_eq!(app.btn_clicks, 2);
    }
}
