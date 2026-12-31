//! Item Grid / Regular List / Compact List views, Waterfall sticky collapsible sections,
//! viewport-bounded icon loading (`<= 224`), `DragGuard` drag-reorder/copy targets,
//! hover tooltips (up to 6 lines notes), and empty-category prompts.

use super::{
    DragPayload, DropAction, NavFocus,
    chrome::open_context_menu,
    emit,
    input::{step_icon_size, try_enter_batch_mode},
    preview_entry_drop, selectable_ids_for_view,
};
use crate::icons::fallback_icon;
use crate::state::{CpuiApp, EntryAction, LinkedFolderOp, UiCommand, ViewChange};
use crate::theme::FluentPalette;
use crate::ui_helpers::transparent;
use cpui::{Align, Color, CursorIcon, FontWeight, IconName, Scrollbar, Sizing, Ui};
use raptim_core::{
    i18n,
    icons::{IconKey, target_physical_edge},
    menus::MenuKind,
    model::{EffectiveView, Entry, LayoutMode, Target},
    paths,
    session::{GridLayout, nav_collection_drop_mode},
};
use std::collections::{HashMap, HashSet};
use std::time::Instant;

pub(super) const MAX_VIEWPORT_ICONS: usize = 224;
pub(super) const HEADER_HEIGHT_PX: i32 = 30;
const AUTO_SCROLL_ZONE_DIP: f32 = 30.0;
const AUTO_SCROLL_STEP_DIP: f32 = 10.0;
const GRID_COL_GAP: f32 = 6.0;
const TILE_COL_GAP: f32 = 6.0;
const TILE_MIN_CARD_W: f32 = 136.0;
const TILE_ROW_H: i32 = 48;

/// Computes adaptive column count (`>= 2` in grid mode, `>= 1` in tile cards mode, `1` in list mode)
/// and row height in DIP, matching `raptim_core::session::GridLayout`.
pub(crate) fn grid_metrics(
    viewport_w: f32,
    list_view: bool,
    compact_list: bool,
    tile_view: bool,
    icon_size: u8,
    show_icon_labels: bool,
    single_line_labels: bool,
) -> (usize, i32) {
    if list_view {
        let row_h = if compact_list { 30 } else { 48 };
        return (1, row_h);
    }
    if tile_view {
        let cols = if viewport_w.is_finite() && viewport_w > 0.0 {
            (((viewport_w + TILE_COL_GAP) / (TILE_MIN_CARD_W + TILE_COL_GAP)).floor() as usize)
                .max(1)
        } else {
            2
        };
        return (cols, TILE_ROW_H);
    }
    let min_cell_w: f32 = if show_icon_labels {
        match icon_size {
            0 => 52.0,
            2 => 84.0,
            _ => 66.0,
        }
    } else {
        match icon_size {
            0 => 42.0,
            2 => 64.0,
            _ => 52.0,
        }
    };
    let row_h: i32 = if show_icon_labels {
        if single_line_labels {
            match icon_size {
                0 => 62,
                2 => 88,
                _ => 74,
            }
        } else {
            match icon_size {
                0 => 78,
                2 => 106,
                _ => 92,
            }
        }
    } else {
        match icon_size {
            0 => 44,
            2 => 66,
            _ => 54,
        }
    };
    let cols = if viewport_w.is_finite() && viewport_w > 0.0 {
        ((viewport_w / min_cell_w).floor() as usize).max(2)
    } else {
        4
    };
    (cols, row_h)
}

/// Keep the icon baseline and the row map in sync when labels grow.
fn label_height(single_line: bool, scale: f32) -> f32 {
    let base = if single_line { 18.0 } else { 35.0 };
    (base * scale).ceil()
}

pub(crate) fn scaled_grid_metrics(width: f32, view: EffectiveView, percent: u16) -> (usize, i32) {
    let (columns, height) = grid_metrics(
        width,
        view.list_view,
        view.compact_list,
        view.tile_view,
        view.icon_size,
        view.show_icon_labels,
        view.single_line_icon_labels,
    );
    let scale = f32::from(percent) / 100.0;
    let extra = match view.layout_mode() {
        LayoutMode::RegularList => (38.0 * (scale - 1.0).max(0.0)).ceil(),
        LayoutMode::IconGrid if view.show_icon_labels => {
            let single = view.single_line_icon_labels;
            label_height(single, scale) - label_height(single, 1.0)
        }
        _ => 0.0,
    };
    (columns, height + extra as i32)
}

/// Formats multi-line entry notes for hover tooltips, keeping at most `max_lines` lines.
pub(super) fn format_tooltip_notes(notes: &str, max_lines: usize) -> String {
    let trimmed = notes.trim();
    if trimmed.is_empty() || max_lines == 0 {
        return String::new();
    }
    let mut lines: Vec<&str> = trimmed.lines().collect();
    let truncated = lines.len() > max_lines;
    if truncated {
        lines.truncate(max_lines);
    }
    let mut out = lines.join("\n");
    if truncated {
        out.push('…');
    }
    out
}

/// Returns kind-specific accent tint for fallback icons (matching `ui/app.slint`).
pub(super) fn kind_tint(target: &Target, palette: &FluentPalette) -> Color {
    match target {
        Target::Folder { .. } => Color::hex(0xb68422),
        Target::Url { .. } => Color::hex(0x278879),
        Target::App { .. } => Color::hex(0x8065b9),
        Target::SystemAction { .. } => Color::hex(0x3d7ea6),
        Target::Keystroke { .. } => Color::hex(0xc2633c),
        _ => palette.accent,
    }
}

/// Renders an entry's 1:1 physical `Bitmap` icon, built-in `SystemAction` vector bitmap,
/// or kind-tinted Fluent fallback badge.
#[inline(never)]
pub(super) fn render_entry_icon(
    app: &CpuiApp,
    ui: &mut Ui<'_>,
    entry: &Entry,
    icon_px: f32,
    edge: u32,
    palette: &FluentPalette,
) {
    if let Some(bitmap) = app.icon_store.get_bitmap_best(entry.id, edge) {
        ui.image(&bitmap).size(icon_px, icon_px);
    } else if let Target::SystemAction { action } = entry.target {
        let bitmap = app.icon_store.get_system_action_bitmap(action, edge);
        ui.image(&bitmap).size(icon_px, icon_px);
    } else {
        let tint = kind_tint(&entry.target, palette);
        let bg = palette.surface.mix(tint, 0.13);
        let radius = if icon_px <= 24.0 {
            palette.radius_sm
        } else {
            palette.radius_md
        };
        let inner_px = if icon_px >= 26.0 {
            icon_px - 10.0
        } else if icon_px >= 24.0 {
            16.0
        } else {
            13.0
        };
        ui.row()
            .size(icon_px, icon_px)
            .center()
            .rounded(radius)
            .bg(bg)
            .children(|ui| {
                ui.icon(fallback_icon(&entry.target))
                    .size(inner_px)
                    .text_color(tint);
            });
    }
}

/// Attaches the Fluent rich hover tooltip (name + full path/URL + up to 6 lines of notes).
///
/// Uses `&entry.name` directly as the zero-allocation accessibility summary and defers path/notes
/// formatting into `.children(...)` so non-hovered items perform zero per-frame allocations.
#[inline(never)]
pub(super) fn attach_entry_tooltip(
    app: &CpuiApp,
    ui: &mut Ui<'_>,
    resp: &cpui::Response,
    entry: &Entry,
) {
    ui.tooltip_with(resp, &entry.name).children(|ui| {
        let path_str = match &entry.target {
            Target::SystemAction { action } => action.label().to_string(),
            Target::Keystroke { keys } => keys.clone(),
            _ => paths::display_target(&entry.target, &app.data_dir).to_string(),
        };
        let notes_str = format_tooltip_notes(&entry.notes, 6);
        ui.text(&entry.name).font_semibold().text_size(12);
        if !path_str.is_empty() {
            ui.text(&path_str).text_size(11).muted();
        }
        if !notes_str.is_empty() {
            ui.text(&notes_str).text_size(11).line_clamp(6);
        }
    });
}

struct IconBandParams {
    scroll_offset: f32,
    viewport_h: f32,
    row_height: i32,
    grid_edge: u32,
    search_edge: u32,
    popover_edge: u32,
}

/// Computes the exact bounded visible icon pairs (`<= MAX_VIEWPORT_ICONS = 224`) for the current
/// viewport and search overlay, draining newly decoded icons and requesting missing ones cleanly.
fn sync_viewport_icons(
    app: &mut CpuiApp,
    layout: &GridLayout,
    grid_ids: &[i64],
    params: IconBandParams,
) {
    let IconBandParams {
        scroll_offset,
        viewport_h,
        row_height,
        grid_edge,
        search_edge,
        popover_edge,
    } = params;
    let (vis_start, vis_end) = layout.visible_item_range(
        -scroll_offset,
        viewport_h.max(360.0),
        (row_height * 2) as f32,
    );
    let vis_start = vis_start.min(grid_ids.len());
    let vis_end = vis_end
        .min(vis_start.saturating_add(MAX_VIEWPORT_ICONS))
        .min(grid_ids.len());

    let mut visible_pairs: HashSet<(i64, u32)> = HashSet::with_capacity(MAX_VIEWPORT_ICONS);
    if app.main_view.search_open {
        for &id in app.search_results.iter().take(64) {
            if visible_pairs.len() < MAX_VIEWPORT_ICONS {
                visible_pairs.insert((id, search_edge));
            }
        }
    }
    let popover_open = app.main_view.batch_mode && app.main_view.batch_popover_open;
    if popover_open {
        for &id in &app.browsing.selected {
            if visible_pairs.len() >= MAX_VIEWPORT_ICONS {
                break;
            }
            visible_pairs.insert((id, popover_edge));
        }
    }
    for &id in &grid_ids[vis_start..vis_end] {
        if visible_pairs.len() >= MAX_VIEWPORT_ICONS {
            break;
        }
        visible_pairs.insert((id, grid_edge));
    }

    let sig = (
        app.data_epoch,
        app.group,
        app.collection,
        app.main_view.search_open,
        vis_start,
        vis_end,
        grid_edge,
        app.search_results.len(),
        search_edge,
        popover_open,
        app.browsing.selected.len(),
    );
    let has_missing_in_band = visible_pairs.iter().any(|&(id, edge)| {
        app.has_icon.contains(&id) && app.icon_store.get_bitmap(id, edge).is_none()
    });

    if sig == app.main_view.last_icon_band_sig && !has_missing_in_band {
        return;
    }

    app.icon_store.drain_pairs(&app.icon_index, &visible_pairs);
    let mut missing_pairs = Vec::new();
    let mut missing_ids_set = HashSet::new();
    let budget = app.icon_store.available_slots();
    for &(id, edge) in &visible_pairs {
        if !app.has_icon.contains(&id) {
            continue;
        }
        if let Some(&IconKey { fingerprint, .. }) = app.icon_index.get(&id)
            && missing_pairs.len() < budget
            && !app.icon_store.touch_or_pending_for(id, fingerprint, edge)
        {
            missing_pairs.push((id, edge));
            missing_ids_set.insert(id);
        }
    }
    if !missing_ids_set.is_empty() {
        let missing_ids: Vec<i64> = missing_ids_set.into_iter().collect();
        if let Ok(icons) = app.store.icon_bytes_batch(&missing_ids) {
            let by_id: HashMap<i64, Vec<u8>> = icons.into_iter().collect();
            for (id, edge) in missing_pairs {
                if let Some(bytes) = by_id.get(&id)
                    && let Some(&IconKey { fingerprint, .. }) = app.icon_index.get(&id)
                {
                    app.icon_store
                        .request_owned_for(id, fingerprint, edge, bytes.clone());
                }
            }
        }
    }
    app.visible_icons = visible_pairs;
    app.main_view.last_icon_band_sig = sig;
}

pub(crate) fn grid_area_width(
    surface_w: f32,
    waterfall: bool,
    hide_frame: bool,
    rail_w: f32,
) -> f32 {
    let chrome_w = if hide_frame {
        if waterfall { 0.0 } else { rail_w }
    } else if waterfall {
        12.0
    } else {
        rail_w + 6.0
    };
    (surface_w - chrome_w).max(0.0)
}

fn build_grid_layout(app: &CpuiApp, columns: usize, row_height: i32) -> GridLayout {
    let sections: Vec<_> = app
        .grid_categories()
        .map(|c| (c.id, c.name.as_str(), app.category_entry_ids(c.id).len()))
        .collect();
    GridLayout::build_folded(
        &sections,
        columns,
        row_height,
        HEADER_HEIGHT_PX,
        app.settings.hide_category_rail && sections.len() > 1,
        app.main_view.batch_mode,
        &app.browsing.collapsed,
    )
}

fn linked_display_path(app: &CpuiApp, category: i64) -> String {
    app.settings
        .linked_folder(category)
        .map(|path| {
            paths::absolute(path, &app.data_dir)
                .to_string_lossy()
                .into_owned()
        })
        .unwrap_or_default()
}

/// Renders the main item browsing area (Grid / Regular List / Compact List, standard or waterfall).
#[inline(never)]
pub(super) fn render_entry_area(
    app: &mut CpuiApp,
    ui: &mut Ui<'_>,
    palette: &FluentPalette,
    surface_w: f32,
) {
    let scale = ui.scale_factor().max(0.5);
    let icon_logical = app.grid_icon_logical_px();
    let grid_edge = target_physical_edge(icon_logical, scale);
    let search_edge = target_physical_edge(24, scale);
    let view = app.effective_view();
    let layout_mode = view.layout_mode();
    let list_view = matches!(
        layout_mode,
        LayoutMode::RegularList | LayoutMode::CompactList
    );
    let compact_list = layout_mode == LayoutMode::CompactList;
    let tile_view = layout_mode == LayoutMode::Tile;
    let show_icon_labels = view.show_icon_labels;
    let single_line_labels = view.single_line_icon_labels;
    let waterfall = app.settings.hide_category_rail;
    let hide_frame = app.settings.hide_workspace_frame;
    let grid_scope = (app.group, app.collection, waterfall);
    let scope_changed = app.main_view.last_grid_scope != Some(grid_scope);
    if scope_changed && app.main_view.last_grid_scope.is_some() {
        app.main_view.pending_grid_scroll = Some(0.0);
        app.main_view.last_grid_scroll_offset = 0.0;
    }
    app.main_view.last_grid_scope = Some(grid_scope);
    let batch_mode = app.main_view.batch_mode;
    let interacting = app.main_view.modal_open()
        || app.main_view.inline_edit.is_some()
        || app.tools_state.any_open();
    let sortable = !app.main_view.busy && !batch_mode && !interacting;

    // Determine viewport width and adaptive column count deterministically from the current
    // surface width so horizontal drag-resizing and post-collapse remounts never lag by a frame.
    let rail_w = super::chrome::category_rail_width(app);
    let area_w = grid_area_width(surface_w, waterfall, hide_frame, rail_w);
    let scroll_pl: f32 = 8.0;
    // Keep the scrollbar at least 7 DIP from the right window edge to clear the 5 DIP Win32
    // `HTRIGHT` native resize border even when the 6 DIP outer frame gutter is removed.
    let scroll_mr: f32 = if hide_frame { 7.0 } else { 1.0 };
    let avail_w = (area_w - (scroll_pl + scroll_mr + 14.0)).max(120.0);
    let (columns, row_height) = scaled_grid_metrics(avail_w, view, app.settings.text_scale_percent);

    // Reuse the same row map for paint, scrolling and navigation until its inputs change.
    // Snapshot refresh invalidates the metrics even when counts and IDs stay the same.
    let metrics = (columns, row_height, batch_mode);
    let mut layout = std::mem::take(&mut app.main_view.last_grid_layout);
    let mut grid_ids = std::mem::take(&mut app.main_view.last_grid_ids);
    if scope_changed
        || app.main_view.last_grid_metrics != Some(metrics)
        || layout
            .sections
            .iter()
            .any(|s| s.collapsed != app.browsing.collapsed.contains(&s.category_id))
    {
        layout = build_grid_layout(app, columns, row_height);
        grid_ids.clear();
        grid_ids.reserve(layout.total_items);
        for c in app.grid_categories() {
            if !layout.has_headers || !app.browsing.collapsed.contains(&c.id) {
                grid_ids.extend_from_slice(app.category_entry_ids(c.id));
            }
        }
        app.main_view.last_grid_metrics = Some(metrics);
    }
    let show_headers = layout.has_headers;

    // Sync viewport icons (bounded <= 224)
    let viewport_h = app.main_view.last_grid_viewport_h.max(360.0);
    let max_scroll = (layout.total_height as f32 - viewport_h).max(0.0);
    let scroll_offset = app
        .main_view
        .pending_grid_scroll
        .unwrap_or(app.main_view.last_grid_scroll_offset)
        .clamp(0.0, max_scroll);
    let popover_edge = target_physical_edge(18, scale);
    sync_viewport_icons(
        app,
        &layout,
        &grid_ids,
        IconBandParams {
            scroll_offset,
            viewport_h,
            row_height,
            grid_edge,
            search_edge,
            popover_edge,
        },
    );

    // Compute per-category selected counts for waterfall batch headers
    let selected_counts = if show_headers && batch_mode {
        let mut counts: HashMap<i64, usize> = HashMap::new();
        for &id in &app.browsing.selected {
            if let Some(slot) = app.icon_index.get(&id)
                && let Some(entry) = app.entries.get(slot.index)
            {
                *counts.entry(entry.collection_id).or_default() += 1;
            }
        }
        counts
    } else {
        HashMap::new()
    };

    let pointer = ui.pointer();
    let now = Instant::now();
    let ext_hover = app.main_view.drop_hover;
    let (ext_x, ext_y) = app.main_view.external_pos;

    let mut pending_toggle_fold: Option<i64> = None;
    let mut pending_batch_toggle_cat: Option<i64> = None;
    let mut pending_add_in_cat: Option<i64> = None;
    let mut pending_menu: Option<(MenuKind, i64)> = None;
    let mut pending_drag_press: Option<(DragPayload, cpui::Rect)> = None;
    let mut pending_entry_click: Option<(i64, bool, bool, bool)> = None; // (id, double, ctrl, shift)
    let mut pending_middle_reveal: Option<i64> = None;
    let mut drag_hit_grid_row = false;

    let tail_cat_id = if layout.tail_category_id > 0 {
        layout.tail_category_id
    } else {
        app.collection
    };

    let workspace_bg = if hide_frame {
        palette.navigation
    } else if tile_view {
        palette.workspace_tiles
    } else {
        palette.workspace
    };

    // Outer shell gutter holding the inset rounded Fluent workspace card (or flush seamless
    // surface when `hide_workspace_frame` is enabled). Decouple the outer rounded background and
    // border (no clip) from the inner rectangular `overflow_hidden` viewport so `ui.scroll` does
    // not sit under a rounded clip and can hit CPUI's `moved_area` pixel-shift fast path.
    let (
        (
            (
                (scroll_resp, empty_clicked_add, empty_clicked_scan, empty_linked_act, sticky_bottom),
                inner_clip_resp,
            ),
            area_resp,
        ),
        _,
    ) = ui
        .column()
        .fill()
        .pl(if !hide_frame && waterfall { 6 } else { 0 })
        .pr(if hide_frame { 0 } else { 6 })
        .pb(if hide_frame { 0 } else { 6 })
        .children_with_response(|ui| {
            ui.stack()
                .fill()
                .p(if hide_frame { 0.0 } else { palette.hairline })
                .bg(workspace_bg)
                .border(
                    if hide_frame { 0.0 } else { palette.hairline },
                    if hide_frame {
                        transparent()
                    } else {
                        palette.subtle_stroke
                    },
                )
                .rounded(if hide_frame { 0.0 } else { palette.radius_lg })
                .children_with_response(|ui| {
                    ui.stack().fill().overflow_hidden().children_with_response(|ui| {
            let mut empty_add = false;
            let mut empty_scan = false;
            let mut empty_linked: Option<LinkedFolderOp> = None;

            // Empty single-category prompt (standard mode or 1-category waterfall)
            if grid_ids.is_empty() && !show_headers {
                app.main_view.marquee_clip_rect = cpui::Rect::default();
                app.main_view.grid_scroll_id = None;
                app.main_view.pending_grid_scroll = None;
                app.main_view.last_grid_scroll_offset = 0.0;
                let target_cat = app.collection;
                let linked = app.settings.is_linked_category(target_cat);
                let linked_path = linked_display_path(app, target_cat);

                let (_, empty_resp) = ui
                    .column()
                    .fill()
                    .center()
                    .p(20)
                    .gap(10)
                    .children_with_response(|ui| {
                        if linked {
                            ui.icon(IconName::FolderOpen)
                                .size(28)
                                .text_color(palette.muted);
                            ui.text(i18n::t("关联文件夹为空", "Linked folder is empty"))
                                .text_size(13)
                                .font_semibold()
                                .text_color(palette.muted)
                                .text_align(Align::Center);
                            if !linked_path.is_empty() {
                                ui.text(&linked_path)
                                    .text_size(11)
                                    .text_color(palette.muted)
                                    .text_align(Align::Center)
                                    .line_clamp(2);
                            }
                            ui.row().gap(8).children(|ui| {
                                if ui
                                    .button(i18n::t("刷新文件夹", "Refresh"))
                                    .outline()
                                    .small()
                                    .clicked()
                                {
                                    empty_linked = Some(LinkedFolderOp::Sync);
                                }
                                if ui
                                    .button(i18n::t("打开文件夹", "Open Folder"))
                                    .outline()
                                    .small()
                                    .clicked()
                                {
                                    empty_linked = Some(LinkedFolderOp::OpenInExplorer);
                                }
                            });
                        } else {
                            ui.text(i18n::t("还没有项目", "No items yet"))
                                .text_size(13)
                                .font_semibold()
                                .text_color(palette.muted)
                                .text_align(Align::Center);
                            ui.text(i18n::t(
                                "也可以直接拖入文件、快捷方式或链接",
                                "You can also drop files, shortcuts, or links here",
                            ))
                            .text_size(12)
                            .text_color(palette.muted)
                            .text_align(Align::Center);
                            ui.row().gap(8).mt(4).children(|ui| {
                                if ui
                                    .button(i18n::t("添加项目", "Add Item"))
                                    .primary()
                                    .small()
                                    .clicked()
                                {
                                    empty_add = true;
                                }
                                if ui
                                    .button(i18n::t("扫描导入", "Scan & Import"))
                                    .outline()
                                    .small()
                                    .clicked()
                                {
                                    empty_scan = true;
                                }
                            });
                        }
                    });

                // Internal drop onto empty category
                if let Some(DragPayload::Entry {
                    id: src_id,
                    source_category,
                    ..
                }) = app.main_view.drag.active.clone()
                    && pointer.is_some_and(|(px, py)| empty_resp.rect().contains(px, py))
                {
                    let (valid, clash, hint) = preview_entry_drop(
                        app,
                        src_id,
                        source_category,
                        target_cat,
                        app.main_view.drag.copy_mode,
                    );
                    app.main_view.drag.drop_clash = clash;
                    app.main_view.drag.drop_hint = hint;
                    if valid {
                        app.main_view.drag.drop_action = Some(DropAction::CategoryEnd {
                            dest_cat: target_cat,
                        });
                    }
                }
                if empty_resp.secondary_clicked() && !batch_mode {
                    pending_menu = Some((MenuKind::Blank, target_cat));
                }
                if empty_resp.double_clicked()
                    && app.settings.double_click_add
                    && !interacting
                    && !app.main_view.busy
                    && !linked
                {
                    pending_add_in_cat = Some(target_cat);
                }
                return (empty_resp, empty_add, empty_scan, empty_linked, 0.0f32);
            }

            // Virtualized scrollable content
            let (row_start, row_end) = layout.visible_row_range(
                -scroll_offset,
                viewport_h.max(400.0),
                (row_height * 3) as f32,
            );
            let top_spacer = if row_start > 0 && row_start < layout.rows.len() {
                layout.rows[row_start].y_start as f32
            } else if row_start >= layout.rows.len() {
                layout.total_height as f32
            } else {
                0.0
            };
            let bottom_spacer = if row_end > 0 && row_end < layout.rows.len() {
                (layout.total_height - layout.rows[row_end - 1].y_end).max(0) as f32
            } else {
                0.0
            };

            let (_, scroll_resp) = ui
                .scroll()
                .fill()
                .mr(scroll_mr)
                .pl(scroll_pl)
                .pr(0)
                .py(8)
                .gap(0)
                .scrollbar(Scrollbar::Auto)
                .scrollbar_gutter()
                .children_with_response(|ui| {
                    if top_spacer > 0.0 {
                        ui.row().w_fill().h(top_spacer);
                    }

                    let dragging_entry = match &app.main_view.drag.active {
                        Some(DragPayload::Entry {
                            id,
                            source_category,
                            ..
                        }) => Some((*id, *source_category)),
                        _ => None,
                    };
                    let dragging_col = match &app.main_view.drag.active {
                        Some(DragPayload::Collection { id, .. }) => Some(*id),
                        _ => None,
                    };

                    for (row_idx, row) in layout.rows[row_start..row_end].iter().enumerate() {
                        let abs_row_idx = row_start + row_idx;
                        let row_h = (row.y_end - row.y_start).max(1) as f32;
                        let cat_linked = app.settings.is_linked_category(row.category_id);

                        if row.spacer {
                            ui.row().w_fill().h(row_h);
                            continue;
                        }

                        if row.is_header {
                            let cat_linked_path = linked_display_path(app, row.category_id);
                            let selected_count =
                                selected_counts.get(&row.category_id).copied().unwrap_or(0);
                            ui.key(("whdr", row.category_id), |ui| {
                                render_waterfall_header_bar(
                                    app,
                                    ui,
                                    palette,
                                    WaterfallHeaderProps {
                                        category_id: row.category_id,
                                        title: &row.title,
                                        collapsed: row.collapsed,
                                        total_count: row.section_count,
                                        selected_count,
                                        linked: cat_linked,
                                        linked_path: &cat_linked_path,
                                        batch_mode,
                                        sortable,
                                        sticky: false,
                                        pointer,
                                        dragging_entry,
                                        dragging_col,
                                    },
                                    WaterfallHeaderActions {
                                        on_fold: &mut pending_toggle_fold,
                                        on_batch_toggle: &mut pending_batch_toggle_cat,
                                        on_add: &mut pending_add_in_cat,
                                        on_menu: &mut pending_menu,
                                        on_drag_press: &mut pending_drag_press,
                                        on_drag_hit: &mut drag_hit_grid_row,
                                    },
                                );
                            });
                            continue;
                        }

                        if row.empty_slot {
                            ui.key(("eslot", row.category_id), |ui| {
                                let rect_key = ("eslot_rect", row.category_id);
                                let prev_rect: cpui::Rect = ui.local(rect_key, cpui::Rect::default);
                                let ext_inside = ext_hover
                                    && !cat_linked
                                    && app.main_view.marquee_clip_rect.contains(ext_x, ext_y)
                                    && prev_rect.contains(ext_x, ext_y);
                                let mut slot_drag_valid = false;
                                let mut slot_clash = false;
                                if let Some((src_id, src_cat)) = dragging_entry
                                    && pointer.is_some_and(|(px, py)| prev_rect.contains(px, py))
                                {
                                    drag_hit_grid_row = true;
                                    let (valid, clash, hint) = preview_entry_drop(
                                        app,
                                        src_id,
                                        src_cat,
                                        row.category_id,
                                        app.main_view.drag.copy_mode,
                                    );
                                    slot_drag_valid = valid;
                                    slot_clash = clash;
                                    app.main_view.drag.drop_clash = clash;
                                    app.main_view.drag.drop_hint = hint;
                                    if valid {
                                        app.main_view.drag.drop_action =
                                            Some(DropAction::CategoryEnd {
                                                dest_cat: row.category_id,
                                            });
                                    }
                                }
                                let highlight = ext_inside || slot_drag_valid;
                                let label = if cat_linked {
                                    i18n::t("关联文件夹为空", "Linked folder is empty")
                                } else if batch_mode {
                                    i18n::t("此分类暂无项目", "No items in this category")
                                } else if highlight {
                                    i18n::t("松开放入此分类", "Release to place here")
                                } else {
                                    i18n::t(
                                        "拖入项目或右键添加到此分类",
                                        "Drop items here or right-click to add",
                                    )
                                };
                                let (_, resp) = ui
                                    .row()
                                    .w_fill()
                                    .h(row_h)
                                    .py(3)
                                    .px(2)
                                    .children_with_response(|ui| {
                                        ui.row()
                                            .fill()
                                            .center()
                                            .rounded(palette.radius_md)
                                            .bg(if highlight {
                                                palette.selection
                                            } else {
                                                transparent()
                                            })
                                            .border(
                                                if highlight || slot_clash {
                                                    1.5
                                                } else {
                                                    palette.hairline
                                                },
                                                if slot_clash {
                                                    palette.danger
                                                } else if highlight {
                                                    palette.accent
                                                } else {
                                                    palette.subtle_stroke
                                                },
                                            )
                                            .children(|ui| {
                                                ui.text(label)
                                                    .text_size(12)
                                                    .text_color(if slot_clash {
                                                        palette.danger
                                                    } else if highlight {
                                                        palette.accent
                                                    } else {
                                                        palette.muted
                                                    })
                                                    .truncate();
                                            });
                                    });
                                ui.local_mut(rect_key, cpui::Rect::default, |r| *r = resp.rect());
                                if resp.secondary_clicked() && !batch_mode {
                                    pending_menu = Some((MenuKind::Blank, row.category_id));
                                }
                                if resp.double_clicked()
                                    && app.settings.double_click_add
                                    && !interacting
                                    && !app.main_view.busy
                                    && !cat_linked
                                {
                                    pending_add_in_cat = Some(row.category_id);
                                }
                            });
                            continue;
                        }

                        // Item row (1 item in list mode, up to `columns` items in grid mode)
                        ui.key(
                            ("grow", abs_row_idx, row.category_id, row.item_start),
                            |ui| {
                                let mut trailing_drop_highlight = false;
                                let (_, row_resp) = ui
                                .row()
                                .w_fill()
                                .h(row_h)
                                .gap(if list_view {
                                    0.0
                                } else if tile_view {
                                    TILE_COL_GAP
                                } else {
                                    GRID_COL_GAP
                                })
                                .items_start()
                                .children_with_response(|ui| {
                                    let cell_w = if list_view || columns <= 1 {
                                        Sizing::FILL
                                    } else {
                                        let col_gap = if tile_view {
                                            TILE_COL_GAP
                                        } else {
                                            GRID_COL_GAP
                                        };
                                        let total_gap = col_gap * (columns.saturating_sub(1) as f32);
                                        let w = ((avail_w - total_gap) / columns as f32).max(40.0);
                                        Sizing::Fixed(w)
                                    };
                                    let item_h = row_h
                                        - if list_view && compact_list {
                                            2.0
                                        } else {
                                            6.0
                                        };

                                    for col in 0..row.item_count {
                                        let idx = row.item_start + col;
                                        let Some(&entry_id) = grid_ids.get(idx) else {
                                            continue;
                                        };
                                        let Some(entry_idx) = app
                                            .icon_index
                                            .get(&entry_id)
                                            .map(|slot| slot.index)
                                            .filter(|&i| i < app.entries.len())
                                        else {
                                            continue;
                                        };
                                        let entry_cat = app.entries[entry_idx].collection_id;
                                        let item_linked =
                                            app.settings.is_linked_category(entry_cat);
                                        let selected = app.main_view.selected_id == entry_id;
                                        let checked = app.browsing.selected.contains(&entry_id);
                                        let is_drag_source = matches!(
                                            app.main_view.drag.active,
                                            Some(DragPayload::Entry { id, .. }) if id == entry_id
                                        );

                                        ui.key(("item", entry_id), |ui| {
                                            let item_rect_key = ("item_rect", entry_id);
                                            let prev_rect: cpui::Rect =
                                                ui.local(item_rect_key, cpui::Rect::default);

                                            let mut insert_side: Option<bool> = None; // false=before, true=after
                                            if let Some((src_id, src_cat)) = dragging_entry
                                                && pointer.is_some_and(|(px, py)| {
                                                    prev_rect.contains(px, py)
                                                })
                                            {
                                                drag_hit_grid_row = true;
                                                let copy = app.main_view.drag.copy_mode;
                                                let (valid, clash, hint) = preview_entry_drop(
                                                    app,
                                                    src_id,
                                                    src_cat,
                                                    entry_cat,
                                                    copy,
                                                );
                                                app.main_view.drag.drop_clash = clash;
                                                app.main_view.drag.drop_hint = hint;
                                                if valid
                                                    && !item_linked
                                                    && (src_id != entry_id || copy)
                                                {
                                                    let after = if let Some((px, py)) = pointer {
                                                        if list_view || columns <= 1 {
                                                            py > prev_rect.y + prev_rect.h * 0.5
                                                        } else {
                                                            px > prev_rect.x + prev_rect.w * 0.5
                                                        }
                                                    } else {
                                                        false
                                                    };
                                                    insert_side = Some(after);
                                                    app.main_view.drag.drop_action =
                                                        Some(DropAction::EntrySlot {
                                                            before_id: entry_id,
                                                            after,
                                                            dest_cat: entry_cat,
                                                        });
                                                }
                                            }

                                            let resp = {
                                                let entry = &app.entries[entry_idx];
                                                let resp = if list_view {
                                                    render_list_item(
                                                        app,
                                                        ui,
                                                        entry,
                                                        icon_logical as f32,
                                                        grid_edge,
                                                        item_h,
                                                        compact_list,
                                                        selected,
                                                        app.main_view.keyboard_focus,
                                                        batch_mode,
                                                        checked,
                                                        item_linked,
                                                        is_drag_source,
                                                        insert_side,
                                                        palette,
                                                    )
                                                } else if tile_view {
                                                    render_tile_item(
                                                        app,
                                                        ui,
                                                        entry,
                                                        cell_w,
                                                        item_h,
                                                        icon_logical as f32,
                                                        grid_edge,
                                                        selected,
                                                        app.main_view.keyboard_focus,
                                                        batch_mode,
                                                        checked,
                                                        item_linked,
                                                        is_drag_source,
                                                        insert_side,
                                                        columns <= 1,
                                                        palette,
                                                    )
                                                } else {
                                                    render_grid_item(
                                                        app,
                                                        ui,
                                                        entry,
                                                        cell_w,
                                                        item_h,
                                                        icon_logical as f32,
                                                        grid_edge,
                                                        show_icon_labels,
                                                        single_line_labels,
                                                        selected,
                                                        app.main_view.keyboard_focus,
                                                        batch_mode,
                                                        checked,
                                                        item_linked,
                                                        is_drag_source,
                                                        insert_side,
                                                        palette,
                                                    )
                                                };
                                                if !ext_hover && app.main_view.drag.active.is_none() {
                                                    attach_entry_tooltip(app, ui, &resp, entry);
                                                }
                                                resp
                                            };

                                            ui.local_mut(item_rect_key, cpui::Rect::default, |r| {
                                                *r = resp.rect()
                                            });
                                            app.main_view
                                                .marquee_item_rects
                                                .push((entry_id, resp.rect()));

                                            if resp.hovered() && app.main_view.drag.active.is_none()
                                            {
                                                ui.set_cursor(CursorIcon::Pointer);
                                            }

                                            // Press begins DragGuard candidate for non-linked items
                                            if resp.pressed()
                                                && ui.input().pressed
                                                && sortable
                                                && !item_linked
                                            {
                                                if !app.browsing.selected.contains(&entry_id) {
                                                    app.browsing.clear_selection();
                                                }
                                                let entry = &app.entries[entry_idx];
                                                pending_drag_press = Some((
                                                    DragPayload::Entry {
                                                        id: entry_id,
                                                        name: entry.name.clone(),
                                                        source_category: entry_cat,
                                                        kind: entry.target.kind_index(),
                                                    },
                                                    resp.rect(),
                                                ));
                                            }

                                            // Clicks (suppressed if DragGuard cancelled a fast swipe or completed a drag)
                                            if !app.main_view.drag.suppress_click_until_release {
                                                if resp.double_clicked() {
                                                    pending_entry_click = Some((
                                                        entry_id,
                                                        true,
                                                        ui.input().command,
                                                        ui.input().shift,
                                                    ));
                                                } else if resp.clicked() {
                                                    pending_entry_click = Some((
                                                        entry_id,
                                                        false,
                                                        ui.input().command,
                                                        ui.input().shift,
                                                    ));
                                                }
                                            }

                                            // Middle-click reveal location (when global middle-click summon is off)
                                            if resp.middle_clicked()
                                                && app.settings.middle_reveal
                                                && !app.settings.middle_click_summon
                                                && !batch_mode
                                                && matches!(
                                                    app.entries[entry_idx].target,
                                                    Target::Program { .. }
                                                        | Target::File { .. }
                                                        | Target::Folder { .. }
                                                        | Target::Shortcut { .. }
                                                )
                                            {
                                                pending_middle_reveal = Some(entry_id);
                                            }

                                            // Right-click native Fluent item menu
                                            if resp.secondary_clicked() && !batch_mode {
                                                app.main_view.selected_id = entry_id;
                                                app.main_view.keyboard_focus = true;
                                                app.main_view.nav_focus = None;
                                                pending_menu = Some((MenuKind::Entry, entry_id));
                                            }
                                        });
                                    }

                                    // Trailing empty drop zone on ragged grid rows
                                    if !list_view && row.item_count < columns {
                                        let tail_key = ("rtail_rect", abs_row_idx);
                                        let prev_tail: cpui::Rect =
                                            ui.local(tail_key, cpui::Rect::default);
                                        if let Some((src_id, src_cat)) = dragging_entry
                                            && pointer
                                                .is_some_and(|(px, py)| prev_tail.contains(px, py))
                                        {
                                            drag_hit_grid_row = true;
                                            let (valid, clash, hint) = preview_entry_drop(
                                                app,
                                                src_id,
                                                src_cat,
                                                row.category_id,
                                                app.main_view.drag.copy_mode,
                                            );
                                            app.main_view.drag.drop_clash = clash;
                                            app.main_view.drag.drop_hint = hint;
                                            if valid && !cat_linked {
                                                trailing_drop_highlight = true;
                                                app.main_view.drag.drop_action =
                                                    Some(DropAction::CategoryTail {
                                                        dest_cat: row.category_id,
                                                    });
                                            }
                                        }
                                        let (_, tail_resp) = ui
                                            .row()
                                            .w(Sizing::FILL)
                                            .h(item_h)
                                            .rounded(palette.radius_md)
                                            .bg(if trailing_drop_highlight {
                                                palette.selection.alpha(0.55)
                                            } else {
                                                transparent()
                                            })
                                            .border(
                                                if trailing_drop_highlight { 1.0 } else { 0.0 },
                                                palette.accent.alpha(0.65),
                                            )
                                            .children_with_response(|ui| {
                                                if trailing_drop_highlight {
                                                    ui.column()
                                                        .w(2.0)
                                                        .h_fill()
                                                        .my(4)
                                                        .rounded(1)
                                                        .bg(palette.accent);
                                                }
                                            });
                                        ui.local_mut(tail_key, cpui::Rect::default, |r| {
                                            *r = tail_resp.rect();
                                        });
                                        app.main_view
                                            .marquee_blank_ids_cur
                                            .push(tail_resp.id());
                                        if tail_resp.secondary_clicked() && !batch_mode {
                                            pending_menu = Some((MenuKind::Blank, row.category_id));
                                        }
                                        if tail_resp.double_clicked()
                                            && app.settings.double_click_add
                                            && !interacting
                                            && !app.main_view.busy
                                            && !cat_linked
                                        {
                                            pending_add_in_cat = Some(row.category_id);
                                        }
                                    }
                                });
                                app.main_view.marquee_blank_ids_cur.push(row_resp.id());
                            },
                        );
                    }

                    if bottom_spacer > 0.0 {
                        ui.row().w_fill().h(bottom_spacer);
                    }
                });

            let mut sticky_bottom = 0.0f32;
            // Sticky waterfall header pinned smoothly at the top of the viewport while scrolled inside a section
            if show_headers && scroll_offset > 1.0 {
                let dragging_entry = match &app.main_view.drag.active {
                    Some(DragPayload::Entry {
                        id,
                        source_category,
                        ..
                    }) => Some((*id, *source_category)),
                    _ => None,
                };
                let dragging_col = match &app.main_view.drag.active {
                    Some(DragPayload::Collection { id, .. }) => Some(*id),
                    _ => None,
                };

                for sec in &layout.sections {
                    let y0 = sec.y_start as f32;
                    let y1 = sec.y_end as f32;
                    if y0 < scroll_offset && y1 > scroll_offset {
                        let sticky_top = (y1 - HEADER_HEIGHT_PX as f32 - scroll_offset).min(0.0);
                        sticky_bottom = (sticky_top + HEADER_HEIGHT_PX as f32).max(0.0);
                        let cat_linked = app.settings.is_linked_category(sec.category_id);
                        let cat_linked_path = linked_display_path(app, sec.category_id);
                        let selected_count =
                            selected_counts.get(&sec.category_id).copied().unwrap_or(0);
                        ui.column()
                            .absolute()
                            .left(scroll_pl)
                            .right(scroll_mr + 14.0)
                            .top(sticky_top)
                            .bg(workspace_bg)
                            .children(|ui| {
                                ui.key(("whdr_sticky", sec.category_id), |ui| {
                                    render_waterfall_header_bar(
                                        app,
                                        ui,
                                        palette,
                                        WaterfallHeaderProps {
                                            category_id: sec.category_id,
                                            title: &sec.title,
                                            collapsed: sec.collapsed,
                                            total_count: sec.section_count,
                                            selected_count,
                                            linked: cat_linked,
                                            linked_path: &cat_linked_path,
                                            batch_mode,
                                            sortable,
                                            sticky: true,
                                            pointer,
                                            dragging_entry,
                                            dragging_col,
                                        },
                                        WaterfallHeaderActions {
                                            on_fold: &mut pending_toggle_fold,
                                            on_batch_toggle: &mut pending_batch_toggle_cat,
                                            on_add: &mut pending_add_in_cat,
                                            on_menu: &mut pending_menu,
                                            on_drag_press: &mut pending_drag_press,
                                            on_drag_hit: &mut drag_hit_grid_row,
                                        },
                                    );
                                });
                            });
                        break;
                    }
                }
            }

            // Tail drop target when hovering blank space below the last row during an internal entry drag.
            // Evaluated before rendering the hint banner so tail hints appear immediately.
            let area_rect = app.main_view.grid_area_rect;
            if !drag_hit_grid_row
                && !app.main_view.drag.drop_clash
                && app.main_view.drag.drop_action.is_none()
                && let Some(DragPayload::Entry {
                    id: src_id,
                    source_category,
                    ..
                }) = app.main_view.drag.active.clone()
                && pointer.is_some_and(|(px, py)| {
                    area_rect.contains(px, py)
                        && (py - area_rect.y - 8.0) + scroll_offset >= layout.total_height as f32
                })
                && tail_cat_id > 0
            {
                let (valid, clash, hint) = preview_entry_drop(
                    app,
                    src_id,
                    source_category,
                    tail_cat_id,
                    app.main_view.drag.copy_mode,
                );
                app.main_view.drag.drop_clash = clash;
                app.main_view.drag.drop_hint = hint;
                if valid {
                    app.main_view.drag.drop_action = Some(DropAction::CategoryTail {
                        dest_cat: tail_cat_id,
                    });
                }
            }

            // Internal drag target / clash hint banner (positioned away from pointer)
            if app.main_view.drag.active.is_some()
                && !app.main_view.drop_hover
                && !app.main_view.drag.drop_hint.is_empty()
            {
                let area_rect = app.main_view.grid_area_rect;
                let pointer_in_lower =
                    pointer.is_some_and(|(_, py)| py > area_rect.y + area_rect.h * 0.5);
                let hint_color = if app.main_view.drag.drop_clash {
                    palette.danger
                } else {
                    palette.accent
                };
                let banner = ui
                    .row()
                    .absolute()
                    .left(scroll_pl)
                    .right(scroll_mr + 14.0)
                    .h(28)
                    .px(10)
                    .items_center()
                    .gap(6)
                    .bg(palette.elevated)
                    .border(1.0, hint_color)
                    .rounded(palette.radius_md)
                    .shadow_sm();
                let banner = if pointer_in_lower {
                    banner.top(8)
                } else {
                    banner.bottom(if batch_mode { 56 } else { 8 })
                };
                banner.children(|ui| {
                    ui.icon(if app.main_view.drag.drop_clash {
                        IconName::Alert
                    } else if app.main_view.drag.copy_mode {
                        IconName::Copy
                    } else {
                        IconName::Move
                    })
                    .size(13)
                    .text_color(hint_color);
                    ui.text(&app.main_view.drag.drop_hint)
                        .text_size(12)
                        .text_color(hint_color)
                        .truncate();
                });
            }

            (scroll_resp, empty_add, empty_scan, empty_linked, sticky_bottom)
                    })
                })
        });

    app.main_view.grid_area_rect = area_resp.rect();
    app.main_view.marquee_blank_ids_cur.push(area_resp.id());
    app.main_view
        .marquee_blank_ids_cur
        .push(inner_clip_resp.id());
    // Workspace blank left-drag is reserved for marquee selection; window can still be moved
    // by left-dragging title bar / nav rails blank space.

    // Update scroll metrics & apply pending programmatic scroll requests
    if let Some(metrics) = ui.scroll_metrics(&scroll_resp) {
        let mut clip = scroll_resp.rect();
        if metrics.max_offset() > 0.5 {
            clip.w = (clip.w - 14.0).max(0.0);
        }
        let sticky_inset = sticky_bottom.min(clip.h);
        clip.y += sticky_inset;
        clip.h = (clip.h - sticky_inset).max(0.0);
        app.main_view.marquee_clip_rect = clip;
        app.main_view.grid_scroll_id = Some(scroll_resp.id());
        if let Some(target_scroll) = app.main_view.pending_grid_scroll.take() {
            let clamped = target_scroll.clamp(0.0, metrics.max_offset());
            ui.set_scroll_offset(&scroll_resp, clamped);
            app.main_view.last_grid_scroll_offset = clamped;
        } else {
            if app.main_view.search_open && (ui.input().scroll != 0.0 || ui.input().scroll_x != 0.0)
            {
                ui.set_scroll_offset(
                    &scroll_resp,
                    app.main_view
                        .last_grid_scroll_offset
                        .clamp(0.0, metrics.max_offset()),
                );
            } else {
                app.main_view.last_grid_scroll_offset = metrics.offset;
            }
            if std::mem::take(&mut app.main_view.reveal_selected_entry)
                && let Some(idx) = grid_ids
                    .iter()
                    .position(|&id| id == app.main_view.selected_id)
                && let Some((y0, y1)) = layout.item_y_bounds(idx)
            {
                let inset = if show_headers {
                    HEADER_HEIGHT_PX as f32
                } else {
                    0.0
                };
                let y0 = y0 as f32;
                let y1 = y1 as f32;
                if y0 < metrics.offset + inset {
                    ui.set_scroll_offset(&scroll_resp, (y0 - inset).max(0.0));
                } else if y1 > metrics.offset + metrics.viewport {
                    ui.set_scroll_offset(
                        &scroll_resp,
                        (y1 - metrics.viewport).clamp(0.0, metrics.max_offset()),
                    );
                }
            }
        }
        app.main_view.last_grid_viewport_h = metrics.viewport;

        // Auto-scroll near top/bottom edges while dragging internally or externally
        let auto_scroll_active = (app.main_view.drag.active.is_some() || ext_hover)
            && !interacting
            && metrics.max_offset() > 0.5;
        if auto_scroll_active {
            let drag_pt = if ext_hover {
                Some((ext_x, ext_y))
            } else {
                pointer
            };
            let rect = area_resp.rect();
            if let Some((px, py)) = drag_pt
                && rect.contains(px, py)
            {
                let local_y = py - rect.y;
                if local_y < AUTO_SCROLL_ZONE_DIP && metrics.offset > 0.0 {
                    ui.set_scroll_offset(
                        &scroll_resp,
                        (metrics.offset - AUTO_SCROLL_STEP_DIP).max(0.0),
                    );
                    ui.request_repaint();
                } else if local_y > rect.h - AUTO_SCROLL_ZONE_DIP
                    && metrics.offset < metrics.max_offset()
                {
                    ui.set_scroll_offset(
                        &scroll_resp,
                        (metrics.offset + AUTO_SCROLL_STEP_DIP).min(metrics.max_offset()),
                    );
                    ui.request_repaint();
                }
            }
        }
    } else {
        app.main_view.marquee_clip_rect = scroll_resp.rect();
        app.main_view.grid_scroll_id = Some(scroll_resp.id());
        app.main_view.last_grid_viewport_h = area_resp.rect().h.max(360.0);
        if let Some(target_scroll) = app.main_view.pending_grid_scroll.take() {
            ui.set_scroll_offset(&scroll_resp, target_scroll);
            app.main_view.last_grid_scroll_offset = target_scroll;
        }
    }

    // Ctrl+Wheel / trackpad pinch over grid steps Small / Medium / Large icons cleanly
    if !list_view
        && !tile_view
        && !interacting
        && !app.main_view.search_open
        && let Some(pinch) = ui.pinch_on(&area_resp)
        && pinch.factor.is_finite()
        && pinch.factor > 0.0
    {
        app.main_view.grid_pinch_accum += pinch.factor.ln();
        if app.main_view.grid_pinch_accum.abs() >= 0.14 {
            let zoom_in = app.main_view.grid_pinch_accum > 0.0;
            app.main_view.grid_pinch_accum = 0.0;
            let next = step_icon_size(view.icon_size, zoom_in);
            if next != view.icon_size {
                emit(app, UiCommand::ViewChange(ViewChange::IconSize(next)));
            }
        }
    }

    // Blank area right-click / double-click
    if area_resp.secondary_clicked() && pending_menu.is_none() && !batch_mode {
        pending_menu = Some((MenuKind::Blank, tail_cat_id));
    }
    if area_resp.double_clicked()
        && pending_add_in_cat.is_none()
        && pending_entry_click.is_none()
        && app.settings.double_click_add
        && !interacting
        && !app.main_view.busy
        && !app.settings.is_linked_category(tail_cat_id)
    {
        pending_add_in_cat = Some(tail_cat_id);
    }

    // Save live layout & IDs for keyboard nav
    app.main_view.last_grid_layout = layout;
    app.main_view.last_grid_ids = grid_ids;
    app.main_view.last_grid_columns = columns;

    // Apply deferred actions
    if let Some((payload, rect)) = pending_drag_press
        && let Some(pt) = pointer
    {
        app.main_view.drag.begin_candidate(payload, rect, pt, now);
    }
    if empty_clicked_add {
        emit(app, UiCommand::OpenEditor(0));
    }
    if empty_clicked_scan {
        emit(app, UiCommand::OpenDiscover);
    }
    if let Some(op) = empty_linked_act {
        emit(
            app,
            UiCommand::LinkedFolder {
                category_id: app.collection,
                op,
            },
        );
    }
    if let Some(cat_id) = pending_add_in_cat {
        app.defer_control(move |app, ctrl| {
            let prev = app.collection;
            app.collection = app.category_for(cat_id);
            app.open_editor(0, ctrl);
            app.collection = prev;
        });
    }
    if let Some(cat_id) = pending_toggle_fold {
        let expanded = app.browsing.collapsed.remove(&cat_id);
        if !expanded {
            app.browsing.collapsed.insert(cat_id);
        }
        // Anchor scroll smoothly using `GridLayout::anchored_scroll_y`
        let next_layout = build_grid_layout(app, columns, row_height);
        let anchored_neg = next_layout.anchored_scroll_y(
            &app.main_view.last_grid_layout,
            cat_id,
            -app.main_view.last_grid_scroll_offset,
            app.main_view.last_grid_viewport_h.max(360.0),
        );
        app.main_view.pending_grid_scroll = Some((-anchored_neg).max(0.0));
        ui.request_repaint();
        // Persist collapsed state in `local_state` and sync linked folder when expanding
        let should_sync_linked = expanded && app.settings.is_linked_category(cat_id);
        app.defer_control(move |app, ctrl| {
            app.save_window(true, ctrl);
            app.update_visible_icons(ctrl);
            if should_sync_linked {
                app.handle_ui_command(
                    UiCommand::LinkedFolder {
                        category_id: cat_id,
                        op: LinkedFolderOp::Sync,
                    },
                    ctrl,
                );
            }
        });
    }
    if let Some(cat_id) = pending_batch_toggle_cat
        && batch_mode
        && !app.settings.is_linked_category(cat_id)
    {
        let cat_ids: Vec<i64> = app
            .entries
            .iter()
            .filter(|e| e.collection_id == cat_id)
            .map(|e| e.id)
            .collect();
        if !cat_ids.is_empty() {
            app.browsing.toggle_visible(&cat_ids);
            ui.request_repaint();
        }
    }
    if let Some((id, is_double, ctrl, shift)) = pending_entry_click {
        handle_entry_pointer_click(app, ui, id, is_double, ctrl, shift);
    }
    if let Some(id) = pending_middle_reveal {
        emit(
            app,
            UiCommand::EntryAction {
                id,
                action: EntryAction::RevealInExplorer,
            },
        );
    }
    if let Some((kind, id)) = pending_menu {
        open_context_menu(app, kind, id);
    }
}

pub(super) fn handle_entry_pointer_click(
    app: &mut CpuiApp,
    ui: &mut Ui<'_>,
    id: i64,
    is_double: bool,
    ctrl: bool,
    shift: bool,
) {
    if app.main_view.busy || app.main_view.blocks_background() || app.tools_state.any_open() {
        return;
    }
    let linked = app
        .icon_index
        .get(&id)
        .and_then(|slot| app.entries.get(slot.index))
        .is_some_and(|e| app.settings.is_linked_category(e.collection_id));

    let native_mods = app.native_key_modifiers();
    let multi = ctrl || shift || (native_mods & 6 != 0);
    if multi && !app.main_view.batch_mode {
        if linked {
            return;
        }
        let prev_selected = app.main_view.selected_id;
        try_enter_batch_mode(app);
        if !app.main_view.batch_mode {
            return;
        }
        if (shift || (native_mods & 4 != 0)) && prev_selected != 0 {
            app.browsing.anchor = Some(prev_selected);
        }
    }

    app.main_view.nav_focus = None;
    app.main_view.non_grid_focused = false;
    ui.clear_focus();
    if app.main_view.batch_mode {
        if linked {
            return;
        }
        app.main_view.selected_id = id;
        app.main_view.keyboard_focus = true;
        let selectable = selectable_ids_for_view(app);
        app.browsing
            .toggle(id, shift || (native_mods & 4 != 0), &selectable);
        return;
    }

    app.browsing.clear_selection();
    if app.settings.double_click {
        if is_double {
            app.main_view.selected_id = id;
            emit(
                app,
                UiCommand::LaunchEntry {
                    id,
                    elevated: false,
                    confirmed: false,
                },
            );
        } else {
            app.main_view.selected_id = id;
            app.main_view.keyboard_focus = true;
        }
    } else if !is_double {
        app.main_view.selected_id = 0;
        app.main_view.keyboard_focus = false;
        emit(
            app,
            UiCommand::LaunchEntry {
                id,
                elevated: false,
                confirmed: false,
            },
        );
    }
}

/// Narrow a short, unbroken name only if the normal wrap would strand its last character.
/// CPUI still wraps the original text, preserving accessibility and Unicode boundaries.
fn grid_label_width(ui: &mut Ui<'_>, name: &str, cell: Sizing) -> Sizing {
    let Sizing::Fixed(cell_width) = cell else {
        return Sizing::FILL;
    };
    if name.len() < 4 || name.len() > 96 || name.contains(' ') {
        return Sizing::FILL;
    }
    let fonts = ui.font_system().clone();
    let size = ui.theme().text_size(12);
    let widths = ui.local(
        ("grid_label", name, fonts.revision(), size.to_bits()),
        || {
            if !name
                .chars()
                .all(|c| c.is_ascii_alphanumeric() || ('\u{3400}'..='\u{9fff}').contains(&c))
            {
                return None;
            }
            let count = name.chars().count();
            if !(4..=32).contains(&count) {
                return None;
            }
            let mid = name.char_indices().nth(count / 2)?.0;
            let last = name.char_indices().next_back()?.0;
            let measure = |s| fonts.measure(cpui::Font::ui(size), s);
            let balanced = measure(&name[..mid]).max(measure(&name[mid..])).ceil();
            Some((measure(name), measure(&name[..last]), balanced))
        },
    );
    // The grid card has 4 DIP of padding on each side. CPUI wraps with 0.5 DIP tolerance.
    let available = cell_width - 8.0 + 0.5;
    if let Some((full, prefix, balanced)) = widths
        && full > available
        && prefix <= available
        && balanced + 0.5 < prefix
    {
        return Sizing::Fixed(balanced);
    }
    Sizing::FILL
}

#[allow(clippy::too_many_arguments)]
#[inline(never)]
fn render_grid_item(
    app: &CpuiApp,
    ui: &mut Ui<'_>,
    entry: &Entry,
    cell_w: Sizing,
    item_h: f32,
    icon_px: f32,
    edge: u32,
    show_icon_labels: bool,
    single_line_labels: bool,
    selected: bool,
    keyboard_focus: bool,
    batch_mode: bool,
    checked: bool,
    linked: bool,
    is_drag_source: bool,
    insert_side: Option<bool>,
    palette: &FluentPalette,
) -> cpui::Response {
    let show_sel_bg = checked;
    let show_ring = (keyboard_focus && selected) || checked;
    let border_color = if keyboard_focus && selected {
        palette.accent
    } else if checked {
        palette.accent.alpha(0.5)
    } else {
        transparent()
    };

    let (_, resp) = ui
        .stack()
        .w(cell_w)
        .h(item_h)
        .rounded(palette.radius_md)
        .bg(if show_sel_bg {
            palette.selection
        } else {
            transparent()
        })
        .border(if show_ring { 1.5 } else { 0.0 }, border_color)
        .opacity(if is_drag_source { 0.4 } else { 1.0 })
        .hover(|s| if show_sel_bg { s } else { s.bg(palette.hover) })
        .active(|s| s.bg(palette.active))
        .children_with_response(|ui| {
            ui.column()
                .fill()
                .p(4)
                .gap(if show_icon_labels { 3 } else { 0 })
                .items_center()
                .justify_center()
                .children(|ui| {
                    render_entry_icon(app, ui, entry, icon_px, edge, palette);
                    if show_icon_labels {
                        let slot = label_height(single_line_labels, ui.theme().text_scale);
                        if single_line_labels {
                            ui.column()
                                .w_fill()
                                .h(slot)
                                .items_center()
                                .justify_center()
                                .overflow_hidden()
                                .children(|ui| {
                                    ui.text(&entry.name)
                                        .text_size(12)
                                        .text_color(palette.foreground)
                                        .text_align(Align::Center)
                                        .truncate()
                                        .w_fill();
                                });
                        } else {
                            // A shared two-line label slot keeps one- and two-line tiles
                            // aligned on the exact same icon horizontal baseline.
                            ui.column()
                                .w_fill()
                                .h(slot)
                                .items_center()
                                .justify_start()
                                .overflow_hidden()
                                .children(|ui| {
                                    let width = grid_label_width(ui, &entry.name, cell_w);
                                    ui.text(&entry.name)
                                        .text_size(12)
                                        .text_color(palette.foreground)
                                        .text_align(Align::Center)
                                        .line_clamp(2)
                                        .w(width);
                                });
                        }
                    }
                });

            // Batch checkbox badge in top-left corner
            if batch_mode && !linked {
                render_batch_checkbox_badge(ui, checked, false, Some((5.0, 5.0)), palette);
            }

            // Left/Right insertion indicator bar during drag-reorder
            if let Some(after) = insert_side {
                let bar = ui
                    .column()
                    .absolute()
                    .top(6)
                    .bottom(6)
                    .w(2.0)
                    .rounded(1)
                    .bg(palette.accent);
                if after {
                    bar.right(0);
                } else {
                    bar.left(0);
                }
            }
        });
    resp
}

#[allow(clippy::too_many_arguments)]
#[inline(never)]
fn render_list_item(
    app: &CpuiApp,
    ui: &mut Ui<'_>,
    entry: &Entry,
    icon_px: f32,
    edge: u32,
    item_h: f32,
    compact: bool,
    selected: bool,
    keyboard_focus: bool,
    batch_mode: bool,
    checked: bool,
    linked: bool,
    is_drag_source: bool,
    insert_side: Option<bool>,
    palette: &FluentPalette,
) -> cpui::Response {
    let show_sel_bg = checked;
    let show_ring = (keyboard_focus && selected) || checked;
    let border_color = if keyboard_focus && selected {
        palette.accent
    } else if checked {
        palette.accent.alpha(0.5)
    } else {
        transparent()
    };

    let (_, resp) = ui
        .stack()
        .w_fill()
        .h(item_h)
        .rounded(if compact {
            palette.radius_sm
        } else {
            palette.radius_md
        })
        .bg(if show_sel_bg {
            palette.selection
        } else {
            transparent()
        })
        .border(if show_ring { 1.5 } else { 0.0 }, border_color)
        .opacity(if is_drag_source { 0.4 } else { 1.0 })
        .hover(|s| if show_sel_bg { s } else { s.bg(palette.hover) })
        .active(|s| s.bg(palette.active))
        .children_with_response(|ui| {
            ui.row()
                .fill()
                .px(8)
                .gap(if compact { 7 } else { 8 })
                .items_center()
                .children(|ui| {
                    if batch_mode && !linked {
                        render_batch_checkbox_badge(ui, checked, false, None, palette);
                    }
                    render_entry_icon(app, ui, entry, icon_px, edge, palette);
                    if compact {
                        ui.text(&entry.name)
                            .text_size(13)
                            .text_color(palette.foreground)
                            .w_fill()
                            .truncate();
                    } else {
                        ui.column().w(Sizing::FILL).gap(1).children(|ui| {
                            ui.text(&entry.name)
                                .text_size(13)
                                .text_color(palette.foreground)
                                .truncate();
                            let detail = entry.list_detail();
                            if !detail.is_empty() {
                                ui.text(detail.as_ref())
                                    .text_size(12)
                                    .text_color(palette.muted)
                                    .truncate();
                            }
                        });
                    }
                });

            // Top/Bottom insertion indicator bar in list mode
            if let Some(after) = insert_side {
                let bar = ui
                    .row()
                    .absolute()
                    .left(6)
                    .right(6)
                    .h(2.0)
                    .rounded(1)
                    .bg(palette.accent);
                if after {
                    bar.bottom(0);
                } else {
                    bar.top(0);
                }
            }
        });
    resp
}

#[allow(clippy::too_many_arguments)]
#[inline(never)]
fn render_tile_item(
    app: &CpuiApp,
    ui: &mut Ui<'_>,
    entry: &Entry,
    cell_w: Sizing,
    item_h: f32,
    icon_px: f32,
    edge: u32,
    selected: bool,
    keyboard_focus: bool,
    batch_mode: bool,
    checked: bool,
    linked: bool,
    is_drag_source: bool,
    insert_side: Option<bool>,
    single_column: bool,
    palette: &FluentPalette,
) -> cpui::Response {
    let show_sel_bg = checked;
    let show_ring = (keyboard_focus && selected) || checked;
    let border_color = if keyboard_focus && selected {
        palette.accent
    } else if checked {
        palette.accent.alpha(0.5)
    } else {
        palette.tile_border
    };
    let hover_bg = palette.tile_hover;

    let (_, resp) = ui
        .stack()
        .w(cell_w)
        .h(item_h)
        .rounded(palette.radius_md)
        .bg(if show_sel_bg {
            palette.selection
        } else {
            palette.tile_bg
        })
        .border(if show_ring { 1.5 } else { palette.hairline }, border_color)
        .opacity(if is_drag_source { 0.4 } else { 1.0 })
        .hover(|s| if show_sel_bg { s } else { s.bg(hover_bg) })
        .active(|s| s.bg(palette.active))
        .children_with_response(|ui| {
            ui.row().fill().px(10).gap(8).items_center().children(|ui| {
                if batch_mode && !linked {
                    render_batch_checkbox_badge(ui, checked, false, None, palette);
                }
                render_entry_icon(app, ui, entry, icon_px, edge, palette);
                ui.text(&entry.name)
                    .text_size(13)
                    .text_color(palette.foreground)
                    .w_fill()
                    .truncate();
            });

            if let Some(after) = insert_side {
                if single_column {
                    let bar = ui
                        .row()
                        .absolute()
                        .left(6)
                        .right(6)
                        .h(2.0)
                        .rounded(1)
                        .bg(palette.accent);
                    if after {
                        bar.bottom(0);
                    } else {
                        bar.top(0);
                    }
                } else {
                    let bar = ui
                        .column()
                        .absolute()
                        .top(6)
                        .bottom(6)
                        .w(2.0)
                        .rounded(1)
                        .bg(palette.accent);
                    if after {
                        bar.right(0);
                    } else {
                        bar.left(0);
                    }
                }
            }
        });
    resp
}

fn render_batch_checkbox_badge(
    ui: &mut Ui<'_>,
    checked: bool,
    indeterminate: bool,
    absolute_pos: Option<(f32, f32)>,
    palette: &FluentPalette,
) {
    let filled = checked || indeterminate;
    let mut box_row = ui
        .row()
        .size(14, 14)
        .center()
        .rounded(palette.radius_sm)
        .bg(if filled {
            palette.accent
        } else {
            palette.surface
        })
        .border(
            1.0,
            if filled {
                palette.accent
            } else {
                palette.stroke
            },
        );
    if let Some((x, y)) = absolute_pos {
        box_row = box_row.absolute().left(x).top(y);
    }
    box_row.children(|ui| {
        if checked {
            ui.icon(IconName::Check)
                .size(10)
                .text_color(palette.accent_foreground);
        } else if indeterminate {
            ui.row().w(8).h(2).rounded(1).bg(palette.accent_foreground);
        }
    });
}

struct WaterfallHeaderProps<'a> {
    category_id: i64,
    title: &'a str,
    collapsed: bool,
    total_count: usize,
    selected_count: usize,
    linked: bool,
    linked_path: &'a str,
    batch_mode: bool,
    sortable: bool,
    sticky: bool,
    pointer: Option<(f32, f32)>,
    dragging_entry: Option<(i64, i64)>,
    dragging_col: Option<i64>,
}

struct WaterfallHeaderActions<'a> {
    on_fold: &'a mut Option<i64>,
    on_batch_toggle: &'a mut Option<i64>,
    on_add: &'a mut Option<i64>,
    on_menu: &'a mut Option<(MenuKind, i64)>,
    on_drag_press: &'a mut Option<(DragPayload, cpui::Rect)>,
    on_drag_hit: &'a mut bool,
}

#[inline(never)]
fn render_waterfall_header_bar(
    app: &mut CpuiApp,
    ui: &mut Ui<'_>,
    palette: &FluentPalette,
    props: WaterfallHeaderProps<'_>,
    actions: WaterfallHeaderActions<'_>,
) {
    let rect_key = ("whdr_rect", props.category_id, props.sticky);
    let prev_rect: cpui::Rect = ui.local(rect_key, cpui::Rect::default);

    let pointer_over = props
        .pointer
        .is_some_and(|(px, py)| prev_rect.contains(px, py));
    let mut drop_mode = 0i32;
    let mut insert_after = false;
    let mut clash_here = false;

    if pointer_over {
        if props.dragging_entry.is_some() || props.dragging_col.is_some() {
            *actions.on_drag_hit = true;
        }
        if let Some(src_col) = props.dragging_col {
            drop_mode = nav_collection_drop_mode(&app.collections, src_col, props.category_id);
            if let Some((_, py)) = props.pointer {
                insert_after = py > prev_rect.y + prev_rect.h * 0.5;
            }
            if drop_mode == 1 {
                app.main_view.drag.drop_action = Some(DropAction::ReorderCollection {
                    target_id: props.category_id,
                    after: insert_after,
                });
                app.main_view.drag.drop_clash = false;
                app.main_view.drag.drop_hint.clear();
            }
        } else if let Some((src_id, src_cat)) = props.dragging_entry {
            let (valid, clash, hint) = preview_entry_drop(
                app,
                src_id,
                src_cat,
                props.category_id,
                app.main_view.drag.copy_mode,
            );
            clash_here = clash;
            app.main_view.drag.drop_clash = clash;
            app.main_view.drag.drop_hint = hint;
            if valid {
                drop_mode = 2;
                app.main_view.drag.drop_action = Some(DropAction::CategoryEnd {
                    dest_cat: props.category_id,
                });
            }
        }
    }

    let empty = props.total_count == 0;
    let select_state = if empty || props.selected_count == 0 {
        0
    } else if props.selected_count >= props.total_count {
        2
    } else {
        1
    };
    let highlight = drop_mode >= 2 || (props.batch_mode && select_state == 2);
    let mut add_clicked = false;
    let mut add_pressed = false;

    let (inner, resp) = ui
        .stack()
        .w_fill()
        .h(HEADER_HEIGHT_PX as f32)
        .py(2)
        .children_with_response(|ui| {
            let (_, inner) = ui
                .row()
                .fill()
                .px(4)
                .gap(6)
                .items_center()
                .rounded(palette.radius_sm)
                .bg(if highlight {
                    palette.selection
                } else {
                    transparent()
                })
                .border(
                    if clash_here || drop_mode >= 2 {
                        1.0
                    } else {
                        0.0
                    },
                    if clash_here {
                        palette.danger
                    } else {
                        palette.accent
                    },
                )
                .hover(|s| if highlight { s } else { s.bg(palette.hover) })
                .children_with_response(|ui| {
                    if props.batch_mode && !props.linked {
                        render_batch_checkbox_badge(
                            ui,
                            select_state == 2 && !empty,
                            select_state == 1 && !empty,
                            None,
                            palette,
                        );
                    } else if !props.batch_mode {
                        ui.icon(if props.collapsed {
                            IconName::ChevronRight
                        } else {
                            IconName::ChevronDown
                        })
                        .size(14)
                        .text_color(palette.accent);
                    }

                    if props.linked {
                        ui.icon(IconName::Folder).size(12).text_color(palette.muted);
                    }

                    let col_icon_edge = target_physical_edge(14, ui.scale_factor().max(0.5));
                    if let Some(bmp) = app
                        .settings
                        .collection_icons
                        .get(&props.category_id)
                        .and_then(|icon| {
                            app.icon_store
                                .get_collection_icon_bitmap(icon, col_icon_edge)
                        })
                    {
                        ui.image(&bmp).size(14.0, 14.0);
                    }

                    ui.text(props.title)
                        .text_size(12)
                        .font_semibold()
                        .text_color(if empty && props.batch_mode {
                            palette.muted
                        } else if drop_mode >= 2 {
                            palette.accent
                        } else {
                            palette.foreground
                        })
                        .truncate();

                    if empty {
                        ui.text(i18n::t("（空）", "(Empty)"))
                            .text_size(11)
                            .text_color(palette.muted);
                    } else {
                        let count_label = if props.batch_mode {
                            format!("{}/{}", props.selected_count, props.total_count)
                        } else {
                            props.total_count.to_string()
                        };
                        ui.text(&count_label)
                            .text_size(11)
                            .font_weight(if props.selected_count > 0 {
                                FontWeight::SEMIBOLD
                            } else {
                                FontWeight::NORMAL
                            })
                            .text_color(if props.selected_count > 0 {
                                palette.accent
                            } else {
                                palette.muted
                            });
                    }

                    // Hairline rule spanning remaining width
                    ui.row()
                        .w(Sizing::FILL)
                        .h(palette.hairline)
                        .bg(palette.subtle_stroke);

                    // Quick "+" add button on non-linked section headers (hidden at rest, visible on hover)
                    if !props.batch_mode && !props.linked {
                        let show_add = pointer_over;
                        let tip = i18n::t("添加到此分类", "Add item to this category");
                        let (_, add_resp) = ui
                            .row()
                            .size(22, 22)
                            .center()
                            .rounded(palette.radius_sm)
                            .opacity(if show_add { 1.0 } else { 0.0 })
                            .disabled(!show_add)
                            .bg(transparent())
                            .hover(|s| s.bg(palette.hover))
                            .active(|s| s.bg(palette.active))
                            .children_with_response(|ui| {
                                ui.icon(IconName::Plus)
                                    .size(12)
                                    .text_color(palette.foreground);
                            });
                        if show_add {
                            if add_resp.hovered() {
                                ui.set_cursor(CursorIcon::Pointer);
                            }
                            ui.tooltip(&add_resp, tip);
                            if add_resp.pressed() {
                                add_pressed = true;
                            }
                            if add_resp.clicked() {
                                add_clicked = true;
                            }
                        }
                    }
                });

            // Reorder insertion bar when dragging a subcategory header
            if drop_mode == 1 {
                let bar = ui
                    .row()
                    .absolute()
                    .left(4)
                    .right(4)
                    .h(2.0)
                    .rounded(1)
                    .bg(palette.accent);
                if insert_after {
                    bar.bottom(0);
                } else {
                    bar.top(0);
                }
            }
            inner
        });

    let clicked = inner.clicked() || resp.clicked();
    let secondary_clicked = inner.secondary_clicked() || resp.secondary_clicked();

    ui.local_mut(rect_key, cpui::Rect::default, |r| *r = resp.rect());
    app.main_view
        .marquee_header_rects
        .push((props.category_id, resp.rect()));

    if props.linked && !app.main_view.drop_hover {
        ui.tooltip(
            &resp,
            format!(
                "{}\n{}",
                i18n::t("关联文件夹（只读镜像）", "Linked folder (read-only mirror)"),
                props.linked_path
            ),
        );
    }

    if resp.hovered()
        && !(props.batch_mode && (empty || props.linked))
        && app.main_view.drag.active.is_none()
    {
        ui.set_cursor(CursorIcon::Pointer);
    }

    if add_clicked {
        *actions.on_add = Some(props.category_id);
        return;
    }

    if resp.pressed()
        && ui.input().pressed
        && props.sortable
        && !props.batch_mode
        && props.category_id > 0
        && !add_pressed
    {
        *actions.on_drag_press = Some((
            DragPayload::Collection {
                id: props.category_id,
                name: props.title.to_string(),
                is_group: false,
            },
            resp.rect(),
        ));
    }

    if clicked && !app.main_view.drag.suppress_click_until_release {
        app.main_view.nav_focus = Some(NavFocus::WaterfallHeader(props.category_id));
        if props.batch_mode {
            if !empty && !props.linked {
                *actions.on_batch_toggle = Some(props.category_id);
            }
        } else {
            *actions.on_fold = Some(props.category_id);
        }
    }

    if secondary_clicked && !props.batch_mode {
        app.main_view.nav_focus = Some(NavFocus::WaterfallHeader(props.category_id));
        *actions.on_menu = Some((MenuKind::Category, props.category_id));
    }
}
