//! MainWindow overlays: In-Window Search Overlay, Batch Multi-Select bar & popover & tree modal,
//! inline name prompt, delete collection/item/action/link/relocate modals, 8s Undo toast,
//! 4.2s Status toast, floating drag preview, and external OLE drop feedback.

use super::{
    DestinationNode, DragPayload, begin_relocate_dialog,
    chrome::{apply_linked_folder_binding, open_context_menu},
    close_search_and_restore, commit_inline_name, emit, exit_batch_mode,
    grid::{attach_entry_tooltip, handle_entry_pointer_click, render_entry_icon},
    remove_entries_with_undo, selectable_ids_for_view,
};
use crate::state::{CpuiApp, UiCommand};
use crate::theme::FluentPalette;
use cpui::{Align, Color, CursorIcon, FontWeight, IconName, Place, Sizing, Ui};
use raptim_core::{
    i18n,
    icons::target_physical_edge,
    model::{Error, Target},
    paths,
    policy::Protection,
    search,
    session::SearchScope,
};
use std::time::{Duration, Instant};

pub(super) const UNDO_DURATION: Duration = Duration::from_secs(8);
pub(super) const STATUS_DURATION: Duration = Duration::from_millis(4200);

fn transparent() -> Color {
    Color::hex(0x000000).alpha(0.0)
}

/// Builds the flat expandable Group -> Category tree for batch Move/Copy, skipping read-only
/// linked folder categories and groups with no writable categories.
pub(super) fn build_destination_nodes(app: &CpuiApp) -> Vec<DestinationNode> {
    build_destination_nodes_from(&app.collections, &app.main_view.batch_expanded, |cat_id| {
        app.settings.is_linked_category(cat_id)
    })
}

pub(super) fn build_destination_nodes_from(
    collections: &[raptim_core::model::Collection],
    expanded: &std::collections::HashSet<i64>,
    is_linked: impl Fn(i64) -> bool,
) -> Vec<DestinationNode> {
    let mut nodes = Vec::new();
    for group in collections.iter().filter(|c| c.parent_id.is_none()) {
        let children: Vec<_> = collections
            .iter()
            .filter(|c| c.parent_id == Some(group.id) && !is_linked(c.id))
            .collect();
        if children.is_empty() {
            continue;
        }
        let is_expanded = expanded.contains(&group.id);
        nodes.push(DestinationNode {
            id: group.id,
            parent: 0,
            name: group.name.clone(),
            expanded: is_expanded,
        });
        if is_expanded {
            for c in children {
                nodes.push(DestinationNode {
                    id: c.id,
                    parent: group.id,
                    name: c.name.clone(),
                    expanded: false,
                });
            }
        }
    }
    nodes
}

/// Computes `(total_selected, hidden_outside_current_view, all_visible_selected)`.
pub(super) fn batch_selection_summary(app: &CpuiApp) -> (usize, usize, bool) {
    let selectable = selectable_ids_for_view(app);
    let visible_selected = selectable
        .iter()
        .filter(|id| app.browsing.selected.contains(id))
        .count();
    let total = app.browsing.selected.len();
    let hidden = total.saturating_sub(visible_selected);
    let all_selected = !selectable.is_empty() && visible_selected == selectable.len();
    (total, hidden, all_selected)
}

/// Advances a hover-pausable countdown timer.
///
/// Returns `Ok(Some(remaining))` when still active and unpaused (caller should schedule a wakeup),
/// `Ok(None)` when paused on hover, or `Err(())` when expired.
pub(super) fn advance_pausable_timer(
    started_at: &mut Option<Instant>,
    elapsed_before_pause: &mut Duration,
    hovered: bool,
    limit: Duration,
    now: Instant,
) -> Result<Option<Duration>, ()> {
    if hovered {
        if let Some(started) = started_at.take() {
            *elapsed_before_pause =
                elapsed_before_pause.saturating_add(now.saturating_duration_since(started));
        }
        Ok(None)
    } else {
        let started = *started_at.get_or_insert(now);
        let total = elapsed_before_pause.saturating_add(now.saturating_duration_since(started));
        if total >= limit {
            Err(())
        } else {
            Ok(Some(limit - total))
        }
    }
}

/// Advances the 8s Undo toast and 4.2s Status toast timers, pausing cleanly on hover and
/// scheduling exact zero-polling wakeups via `ui.request_repaint_after`.
pub(super) fn tick_toast_timers(app: &mut CpuiApp, ui: &mut Ui<'_>, now: Instant) {
    // Discard stale undo banner if data epoch changed (e.g. backup restore in SettingsWindow).
    if app.main_view.undo_toast.count > 0 && app.main_view.undo_toast.data_epoch != app.data_epoch {
        app.main_view.undo_toast.count = 0;
        app.main_view.undo_toast.error.clear();
        app.main_view.undo_toast.started_at = None;
    }

    // Drain any deduplicated deferred notices once protection is back to Normal.
    if app.main_view.status.is_empty() && app.policy.protection() == Protection::Normal {
        let pending = app.notices.take();
        if !pending.is_empty() {
            app.main_view.status = pending;
        }
    }

    // Sync status toast timer whenever `app.main_view.status` changes
    if app.main_view.status != app.main_view.status_toast.last_text {
        app.main_view.status_toast.last_text = app.main_view.status.clone();
        if app.main_view.status.is_empty() {
            app.main_view.status_toast.started_at = None;
            app.main_view.status_toast.elapsed_before_pause = Duration::ZERO;
        } else {
            app.main_view.status_toast.started_at = Some(now);
            app.main_view.status_toast.elapsed_before_pause = Duration::ZERO;
        }
    }

    // Tick 4.2s status toast
    if !app.main_view.status.is_empty() {
        let toast = &mut app.main_view.status_toast;
        match advance_pausable_timer(
            &mut toast.started_at,
            &mut toast.elapsed_before_pause,
            toast.hovered,
            STATUS_DURATION,
            now,
        ) {
            Ok(Some(rem)) => ui.request_repaint_after(rem),
            Ok(None) => {}
            Err(()) => {
                app.main_view.status.clear();
                app.main_view.status_toast.last_text.clear();
                app.main_view.status_toast.started_at = None;
                app.main_view.status_toast.elapsed_before_pause = Duration::ZERO;
            }
        }
    }

    // Tick 8s undo toast (auto-pauses on hover)
    if app.main_view.undo_toast.count > 0 {
        let undo = &mut app.main_view.undo_toast;
        match advance_pausable_timer(
            &mut undo.started_at,
            &mut undo.elapsed_before_pause,
            undo.hovered,
            UNDO_DURATION,
            now,
        ) {
            Ok(Some(rem)) => ui.request_repaint_after(rem),
            Ok(None) => {}
            Err(()) => app.main_view.discard_undo_banner(&app.store),
        }
    }
}

// -----------------------------------------------------------------------------
// 1. In-Window Search Overlay
// -----------------------------------------------------------------------------

pub(super) fn render_search_overlay(
    app: &mut CpuiApp,
    ui: &mut Ui<'_>,
    palette: &FluentPalette,
    composing_blocked: bool,
) {
    let waterfall = app.settings.hide_category_rail;
    let batch_mode = app.main_view.batch_mode;
    let scale = ui.scale_factor().max(0.5);
    let edge = target_physical_edge(24, scale);

    let mut dismiss_clicked = false;
    let mut clear_recent_clicked = false;
    let mut query_changed = false;
    let mut submitted = false;
    let mut next_scope: Option<SearchScope> = None;
    let mut pending_entry_click: Option<(i64, bool, bool, bool)> = None;
    let mut pending_middle: Option<i64> = None;
    let mut pending_menu: Option<i64> = None;
    let mut empty_add = false;
    let mut empty_scan = false;

    // Scrim covering body area below the 36px titlebar
    let (_, scrim_resp) = ui
        .column()
        .absolute()
        .top(36)
        .left(0)
        .right(0)
        .bottom(0)
        .pt(6)
        .px(8)
        .pb(if batch_mode { 56 } else { 10 })
        .bg(palette.scrim)
        .children_with_response(|ui| {
            // Elevated search card (consumes pointer so clicks inside card do NOT hit scrim)
            let (_, card_resp) = ui
                .column()
                .fill()
                .p(8)
                .gap(6)
                .bg(palette.elevated)
                .border(palette.hairline, palette.elevated_stroke)
                .rounded(palette.radius_lg)
                .shadow_md()
                .children_with_response(|ui| {
                    // Search controls row: scope select + input + close/clear
                    ui.row().w_fill().gap(6).items_center().children(|ui| {
                        let scope_options: Vec<(SearchScope, &str)> = if waterfall {
                            vec![
                                (SearchScope::All, i18n::t("全部", "All")),
                                (SearchScope::Group, i18n::t("当前分组", "Group")),
                            ]
                        } else {
                            vec![
                                (SearchScope::All, i18n::t("全部", "All")),
                                (SearchScope::Group, i18n::t("当前分组", "Group")),
                                (SearchScope::Category, i18n::t("当前分类", "Category")),
                            ]
                        };
                        let mut scope_val = app.main_view.search_scope;
                        let sel_resp = ui
                            .select(&mut scope_val, &scope_options)
                            .small()
                            .w(94)
                            .aria_label(i18n::t("搜索范围", "Search scope"))
                            .response();
                        if sel_resp.focused() {
                            app.main_view.non_grid_focused = true;
                        }
                        if sel_resp.changed() {
                            next_scope = Some(scope_val);
                        }

                        let placeholder = i18n::t(
                            "搜索名称、拼音、别名或备注…",
                            "Search name, pinyin, alias or notes…",
                        );
                        let input_resp = ui
                            .text_input(&mut app.main_view.search_query)
                            .placeholder(placeholder)
                            .small()
                            .clearable()
                            .w_fill()
                            .response();

                        // Also check `ui.ime_on(&input_resp)` explicitly for IME composition guard
                        let input_ime_active = ui
                            .ime_on(&input_resp)
                            .is_some_and(|ime| !ime.preedit().is_empty());
                        if input_ime_active {
                            app.main_view.composing = true;
                        }
                        app.main_view.search_input_focused = input_resp.focused();

                        if std::mem::take(&mut app.main_view.focus_search_next) {
                            ui.focus(&input_resp);
                            let len = app.main_view.search_query.len();
                            if std::mem::take(&mut app.main_view.search_caret_end_next) {
                                ui.select_text(&input_resp, len..len);
                            } else if std::mem::take(&mut app.main_view.search_select_all_next) {
                                ui.select_text(&input_resp, 0..len);
                            }
                        }
                        if input_resp.changed() {
                            query_changed = true;
                        }
                        if input_resp.submitted() && !composing_blocked && !input_ime_active {
                            submitted = true;
                        }

                        let close_tip = i18n::t("关闭搜索 (Esc)", "Close Search (Esc)");
                        if ui
                            .button(close_tip)
                            .icon(IconName::Close)
                            .icon_only()
                            .ghost()
                            .small()
                            .tooltip(close_tip)
                            .clicked()
                        {
                            dismiss_clicked = true;
                        }
                    });

                    ui.row()
                        .w_fill()
                        .h(palette.hairline)
                        .bg(palette.subtle_stroke);

                    let query = app.main_view.search_query.trim().to_string();

                    // Recent header when query is empty and recent items are present
                    if query.is_empty()
                        && app.settings.recent_items
                        && !app.search_results.is_empty()
                    {
                        ui.row()
                            .w_fill()
                            .px(4)
                            .h(24)
                            .justify_between()
                            .items_center()
                            .children(|ui| {
                                ui.text(i18n::t("最近使用 · 本次运行", "Recent · This session"))
                                    .text_size(12)
                                    .font_semibold()
                                    .text_color(palette.muted);
                                if ui
                                    .button(i18n::t("清空", "Clear"))
                                    .ghost()
                                    .small()
                                    .clicked()
                                {
                                    clear_recent_clicked = true;
                                }
                            });
                    }

                    // Empty state with actionable buttons
                    if app.search_results.is_empty() {
                        ui.column().fill().center().p(16).gap(10).children(|ui| {
                            let msg = if query.is_empty() {
                                i18n::t(
                                    "输入名称、拼音首字母、别名或备注搜索",
                                    "Search by name, pinyin, alias or notes",
                                )
                            } else {
                                i18n::t("没有匹配的项目", "No matching items")
                            };
                            ui.text(msg)
                                .text_size(12)
                                .text_color(palette.muted)
                                .text_align(Align::Center);

                            if app.main_view.search_scope != SearchScope::All
                                && ui
                                    .button(i18n::t("搜索全部分组", "Search All Groups"))
                                    .outline()
                                    .small()
                                    .clicked()
                            {
                                next_scope = Some(SearchScope::All);
                            }
                            if !batch_mode && !query.is_empty() {
                                ui.row().gap(8).children(|ui| {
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
                    } else {
                        // Scrollable search results
                        let mut selected_row_resp: Option<cpui::Response> = None;
                        let results_snapshot: Vec<i64> = app.search_results.clone();
                        ui.scroll().fill().gap(2).children(|ui| {
                            for id in results_snapshot {
                                let Some(entry) = app
                                    .icon_index
                                    .get(&id)
                                    .and_then(|slot| app.entries.get(slot.index))
                                    .cloned()
                                else {
                                    continue;
                                };
                                let selected = app.main_view.selected_id == id;
                                let checked = app.browsing.selected.contains(&id);
                                let linked = app.settings.is_linked_category(entry.collection_id);
                                let col_name = app.collection_name(entry.collection_id).to_string();
                                let hint = search::match_hint(&entry, &query);

                                ui.key(("sr", id), |ui| {
                                    let (_, resp) = ui
                                        .row()
                                        .w_fill()
                                        .h(48)
                                        .px(8)
                                        .gap(8)
                                        .items_center()
                                        .rounded(palette.radius_md)
                                        .bg(if selected || (batch_mode && checked) {
                                            palette.selection
                                        } else {
                                            transparent()
                                        })
                                        .border(
                                            if selected { 1.0 } else { 0.0 },
                                            if selected {
                                                palette.accent.alpha(0.55)
                                            } else {
                                                transparent()
                                            },
                                        )
                                        .hover(|s| {
                                            if selected || (batch_mode && checked) {
                                                s
                                            } else {
                                                s.bg(palette.hover)
                                            }
                                        })
                                        .active(|s| s.bg(palette.active))
                                        .children_with_response(|ui| {
                                            if batch_mode && !linked {
                                                render_small_checkbox(ui, checked, palette);
                                            }
                                            render_entry_icon(app, ui, &entry, 24.0, edge, palette);
                                            ui.column().w(Sizing::FILL).gap(2).children(|ui| {
                                                render_highlighted_name(
                                                    ui,
                                                    &entry.name,
                                                    &query,
                                                    palette,
                                                );
                                                ui.row().w_fill().gap(6).items_center().children(
                                                    |ui| {
                                                        if let Some(h) = &hint {
                                                            ui.row()
                                                                .px(5)
                                                                .py(1)
                                                                .rounded(palette.radius_sm)
                                                                .bg(palette.selection)
                                                                .children(|ui| {
                                                                    ui.text(h)
                                                                        .text_size(10)
                                                                        .text_color(palette.accent)
                                                                        .truncate();
                                                                });
                                                        }
                                                        ui.text(&col_name)
                                                            .text_size(11)
                                                            .text_color(palette.muted)
                                                            .truncate();
                                                    },
                                                );
                                            });
                                        });
                                    if selected {
                                        selected_row_resp = Some(resp);
                                    }
                                    attach_entry_tooltip(app, ui, &resp, &entry);
                                    if resp.hovered() {
                                        ui.set_cursor(CursorIcon::Pointer);
                                    }
                                    if resp.double_clicked() {
                                        pending_entry_click =
                                            Some((id, true, ui.input().command, ui.input().shift));
                                    } else if resp.clicked() {
                                        pending_entry_click =
                                            Some((id, false, ui.input().command, ui.input().shift));
                                    }
                                    if resp.middle_clicked()
                                        && app.settings.middle_reveal
                                        && !app.settings.middle_click_summon
                                        && !batch_mode
                                        && matches!(
                                            entry.target,
                                            Target::Program { .. }
                                                | Target::File { .. }
                                                | Target::Folder { .. }
                                                | Target::Shortcut { .. }
                                        )
                                    {
                                        pending_middle = Some(id);
                                    }
                                    if resp.secondary_clicked() && !batch_mode {
                                        pending_menu = Some(id);
                                    }
                                });
                            }
                        });

                        if std::mem::take(&mut app.main_view.reveal_selected_search)
                            && let Some(row_resp) = selected_row_resp
                        {
                            ui.scroll_into_view(&row_resp);
                        }

                        // Keyboard navigation hint footer
                        let hint_footer = if batch_mode {
                            i18n::t(
                                "↑↓ 选择   Enter / Space 勾选",
                                "↑↓ Navigate   Enter / Space Select",
                            )
                        } else {
                            i18n::t(
                                "↑↓ 选择   Enter 打开   Shift+Enter 管理员   Alt+Enter 编辑",
                                "↑↓ Navigate   Enter Open   Shift+Enter Admin   Alt+Enter Edit",
                            )
                        };
                        ui.text(hint_footer)
                            .text_size(11)
                            .text_color(palette.muted)
                            .text_align(Align::Center)
                            .w_fill()
                            .truncate();
                    }
                });
            let _ = card_resp;
        });

    if scrim_resp.clicked() {
        dismiss_clicked = true;
    }

    // Apply search overlay actions
    if dismiss_clicked {
        close_search_and_restore(app);
        return;
    }
    if clear_recent_clicked {
        emit(app, UiCommand::ClearRecent);
    }
    if let Some(scope) = next_scope {
        app.main_view.search_scope = scope;
        app.refresh_search_results();
        app.main_view.focus_search_next = true;
        emit(app, UiCommand::SetSearchScope(scope));
    } else if query_changed {
        app.refresh_search_results();
    }
    if empty_add {
        close_search_and_restore(app);
        emit(app, UiCommand::OpenEditor(0));
        return;
    }
    if empty_scan {
        close_search_and_restore(app);
        emit(app, UiCommand::OpenDiscover);
        return;
    }
    if submitted {
        let launch_id = if app.main_view.selected_id != 0
            && app.search_results.contains(&app.main_view.selected_id)
        {
            app.main_view.selected_id
        } else {
            app.search_results.first().copied().unwrap_or(0)
        };
        if launch_id != 0 {
            if batch_mode {
                let selectable = selectable_ids_for_view(app);
                if selectable.contains(&launch_id) {
                    app.browsing.toggle(launch_id, false, &selectable);
                }
            } else {
                emit(
                    app,
                    UiCommand::LaunchEntry {
                        id: launch_id,
                        elevated: ui.input().shift,
                        confirmed: false,
                    },
                );
            }
        }
    }
    if let Some((id, is_double, ctrl, shift)) = pending_entry_click {
        handle_entry_pointer_click(app, id, is_double, ctrl, shift);
    }
    if let Some(id) = pending_middle {
        emit(app, UiCommand::ItemAction { id, action: 0 });
    }
    if let Some(id) = pending_menu {
        app.main_view.selected_id = id;
        open_context_menu(app, 1, id);
    }
}

fn render_highlighted_name(ui: &mut Ui<'_>, name: &str, query: &str, palette: &FluentPalette) {
    if !query.is_empty()
        && let Some((before, hit, after)) = search::highlight_parts(name, query)
    {
        ui.row().w_fill().gap(0).items_center().children(|ui| {
            if !before.is_empty() {
                ui.text(before)
                    .text_size(13)
                    .text_color(palette.foreground)
                    .truncate();
            }
            ui.text(hit)
                .text_size(13)
                .font_semibold()
                .text_color(palette.accent);
            if !after.is_empty() {
                ui.text(after)
                    .text_size(13)
                    .text_color(palette.foreground)
                    .truncate();
            }
        });
    } else {
        ui.text(name)
            .text_size(13)
            .text_color(palette.foreground)
            .truncate();
    }
}

fn render_small_checkbox(ui: &mut Ui<'_>, checked: bool, palette: &FluentPalette) {
    ui.row()
        .size(14, 14)
        .center()
        .rounded(palette.radius_sm)
        .bg(if checked {
            palette.accent
        } else {
            palette.surface
        })
        .border(
            1.0,
            if checked {
                palette.accent
            } else {
                palette.stroke
            },
        )
        .children(|ui| {
            if checked {
                ui.icon(IconName::Check)
                    .size(10)
                    .text_color(palette.accent_foreground);
            }
        });
}

// -----------------------------------------------------------------------------
// 2. Batch Multi-Select Bottom Bar + Selected-Items Popover
// -----------------------------------------------------------------------------

pub(super) fn render_batch_bar(app: &mut CpuiApp, ui: &mut Ui<'_>, palette: &FluentPalette) {
    let (count, hidden, all_selected) = batch_selection_summary(app);
    if count == 0 {
        app.main_view.batch_popover_open = false;
    }

    // Selected items popover anchored right above the bottom batch bar
    if app.main_view.batch_popover_open && count > 0 {
        render_batch_selection_popover(app, ui, palette, count);
    }

    let mut toggle_popover = false;
    let mut toggle_all = false;
    let mut open_move = false;
    let mut open_copy = false;
    let mut open_delete = false;
    let mut close_batch = false;

    ui.row()
        .absolute()
        .left(10)
        .right(10)
        .bottom(8)
        .h(40)
        .px(8)
        .gap(4)
        .items_center()
        .bg(palette.elevated)
        .border(palette.hairline, palette.elevated_stroke)
        .rounded(palette.radius_lg)
        .shadow_md()
        .children(|ui| {
            // Clickable selected count pill -> toggles selected items popover
            let count_label = if hidden > 0 {
                if i18n::is_en() {
                    format!("{count} · {hidden} hidden")
                } else {
                    format!("已选 {count} · 隐藏 {hidden}")
                }
            } else if i18n::is_en() {
                format!("{count} selected")
            } else {
                format!("已选 {count}")
            };
            let (_, pill_resp) = ui
                .row()
                .h(24)
                .px(8)
                .gap(4)
                .items_center()
                .rounded(palette.radius_md)
                .bg(if count > 0 {
                    palette.accent
                } else {
                    palette.hover
                })
                .children_with_response(|ui| {
                    ui.text(&count_label)
                        .text_size(12)
                        .font_semibold()
                        .text_color(if count > 0 {
                            palette.accent_foreground
                        } else {
                            palette.foreground
                        })
                        .truncate();
                    if count > 0 {
                        ui.icon(if app.main_view.batch_popover_open {
                            IconName::ChevronDown
                        } else {
                            IconName::ChevronUp
                        })
                        .size(11)
                        .text_color(palette.accent_foreground);
                    }
                });
            if count > 0 {
                if pill_resp.hovered() {
                    ui.set_cursor(CursorIcon::Pointer);
                }
                ui.tooltip(
                    &pill_resp,
                    i18n::t(
                        "点击查看或移除已选项目",
                        "Click to inspect or remove selected items",
                    ),
                );
                if pill_resp.clicked() {
                    toggle_popover = true;
                }
            }

            // Select All / Clear current view
            let all_label = if all_selected {
                i18n::t("全不选", "Clear")
            } else {
                i18n::t("全选", "All")
            };
            if ui
                .button(all_label)
                .ghost()
                .small()
                .tooltip("Ctrl+A")
                .clicked()
            {
                toggle_all = true;
            }

            ui.spacer();

            // Move to...
            if ui
                .button(i18n::t("移动", "Move"))
                .ghost()
                .small()
                .disabled(count == 0)
                .clicked()
            {
                open_move = true;
            }
            // Copy to...
            if ui
                .button(i18n::t("复制", "Copy"))
                .ghost()
                .small()
                .disabled(count == 0)
                .clicked()
            {
                open_copy = true;
            }
            // Delete
            if ui
                .button(i18n::t("删除", "Delete"))
                .danger()
                .small()
                .disabled(count == 0)
                .clicked()
            {
                open_delete = true;
            }

            ui.column().w(palette.hairline).h(16).bg(palette.stroke);

            // Done (exit batch mode)
            let done_tip = i18n::t("完成 · Esc", "Done · Esc");
            if ui
                .button(done_tip)
                .icon(IconName::Close)
                .icon_only()
                .ghost()
                .small()
                .tooltip(done_tip)
                .clicked()
            {
                close_batch = true;
            }
        });

    if toggle_popover {
        app.main_view.batch_popover_open = !app.main_view.batch_popover_open;
    }
    if toggle_all {
        let selectable = selectable_ids_for_view(app);
        app.browsing.toggle_visible(&selectable);
    }
    if open_move {
        open_batch_target_modal(app, 0);
    }
    if open_copy {
        open_batch_target_modal(app, 1);
    }
    if open_delete {
        app.main_view.batch_popover_open = false;
        app.main_view.batch_error.clear();
        app.main_view.batch_confirm = true;
    }
    if close_batch {
        exit_batch_mode(app);
    }
}

fn render_batch_selection_popover(
    app: &mut CpuiApp,
    ui: &mut Ui<'_>,
    palette: &FluentPalette,
    count: usize,
) {
    let scale = ui.scale_factor().max(0.5);
    let edge = target_physical_edge(18, scale);
    let visible_ids = if app.main_view.search_open {
        app.search_results.clone()
    } else {
        app.main_view.last_grid_ids.clone()
    };
    let ordered = app
        .browsing
        .ordered_selection(&visible_ids, app.entries.iter().map(|e| e.id));

    let mut remove_id: Option<i64> = None;
    let mut clear_all = false;
    let mut close_pop = false;

    ui.column()
        .absolute()
        .left(10)
        .right(10)
        .bottom(54)
        .max_h(240)
        .p(8)
        .gap(6)
        .bg(palette.elevated)
        .border(palette.hairline, palette.elevated_stroke)
        .rounded(palette.radius_lg)
        .shadow_md()
        .children(|ui| {
            ui.row()
                .w_fill()
                .justify_between()
                .items_center()
                .children(|ui| {
                    let heading = if i18n::is_en() {
                        format!("Selected items ({count})")
                    } else {
                        format!("已选项目（{count}）")
                    };
                    ui.text(&heading)
                        .text_size(12)
                        .font_semibold()
                        .text_color(palette.foreground);
                    ui.row().gap(4).items_center().children(|ui| {
                        if ui
                            .button(i18n::t("清空全部", "Clear All"))
                            .ghost()
                            .small()
                            .clicked()
                        {
                            clear_all = true;
                        }
                        if ui
                            .button(i18n::t("关闭", "Close"))
                            .icon(IconName::Close)
                            .icon_only()
                            .ghost()
                            .small()
                            .clicked()
                        {
                            close_pop = true;
                        }
                    });
                });

            ui.row()
                .w_fill()
                .h(palette.hairline)
                .bg(palette.subtle_stroke);

            ui.scroll().w_fill().max_h(178).gap(2).children(|ui| {
                for id in ordered {
                    let Some(entry) = app
                        .icon_index
                        .get(&id)
                        .and_then(|slot| app.entries.get(slot.index))
                    else {
                        continue;
                    };
                    let col_name = app.collection_name(entry.collection_id);
                    ui.key(("bsel", id), |ui| {
                        ui.row()
                            .w_fill()
                            .h(30)
                            .px(6)
                            .gap(6)
                            .items_center()
                            .rounded(palette.radius_sm)
                            .hover(|s| s.bg(palette.hover))
                            .children(|ui| {
                                render_entry_icon(app, ui, entry, 18.0, edge, palette);
                                ui.text(&entry.name)
                                    .text_size(12)
                                    .text_color(palette.foreground)
                                    .w(Sizing::FILL)
                                    .truncate();
                                ui.text(col_name)
                                    .text_size(11)
                                    .text_color(palette.muted)
                                    .truncate();
                                if ui
                                    .button(i18n::t("移除选择", "Remove"))
                                    .icon(IconName::Close)
                                    .icon_only()
                                    .ghost()
                                    .small()
                                    .clicked()
                                {
                                    remove_id = Some(id);
                                }
                            });
                    });
                }
            });
        });

    if let Some(id) = remove_id {
        app.browsing.selected.remove(&id);
        if app.browsing.selected.is_empty() {
            app.main_view.batch_popover_open = false;
        }
    }
    if clear_all {
        app.browsing.clear_selection();
        app.main_view.batch_popover_open = false;
    }
    if close_pop {
        app.main_view.batch_popover_open = false;
    }
}

pub(super) fn open_batch_target_modal(app: &mut CpuiApp, action: i32) {
    if app.browsing.selected.is_empty() || !app.main_view.batch_mode {
        return;
    }
    app.main_view.batch_popover_open = false;
    app.main_view.batch_expanded.clear();
    app.main_view.batch_expanded.insert(app.group);
    app.main_view.batch_action = action;
    app.main_view.batch_destination = 0;
    app.main_view.batch_error.clear();
    let nodes = build_destination_nodes(app);
    app.main_view.batch_tree_cursor = nodes.iter().position(|n| n.id == app.group).unwrap_or(0);
    app.main_view.batch_target_open = true;
}

pub(super) fn execute_batch_move_or_copy(app: &mut CpuiApp) {
    if !app.main_view.batch_mode || app.browsing.selected.is_empty() {
        return;
    }
    let dest = app.main_view.batch_destination;
    if dest == 0 {
        return;
    }
    if app.editor_state.open || app.importing || app.file_dialog_open() {
        app.main_view.batch_error = i18n::t(
            "请先完成编辑或收录",
            "Finish editing or importing items first",
        )
        .into();
        return;
    }
    let visible = if app.main_view.search_open {
        app.search_results.clone()
    } else {
        app.main_view.last_grid_ids.clone()
    };
    let ids = app
        .browsing
        .ordered_selection(&visible, app.entries.iter().map(|e| e.id));
    if ids.len() != app.browsing.selected.len() {
        app.main_view.batch_error = i18n::t(
            "项目已变化，请重新选择",
            "Items changed; please select again",
        )
        .into();
        return;
    }
    let copy = app.main_view.batch_action == 1;
    match app.store.batch_entries(&ids, Some(dest), copy) {
        Ok(()) => {
            let processed = ids.len();
            app.browsing.clear_selection();
            app.main_view.batch_target_open = false;
            app.main_view.batch_error.clear();
            app.defer_control(move |app, ctrl| {
                app.report_refresh(ctrl);
                app.status(if i18n::is_en() {
                    format!("Processed {processed} item(s)")
                } else {
                    format!("已处理 {processed} 项")
                });
            });
        }
        Err(e) => {
            // Atomic batch cancel: keep selection intact and show clash error inline!
            app.main_view.batch_error = e.to_string();
        }
    }
}

pub(super) fn execute_batch_delete(app: &mut CpuiApp) {
    if !app.main_view.batch_mode || app.browsing.selected.is_empty() {
        return;
    }
    if app.editor_state.open || app.importing || app.file_dialog_open() {
        app.main_view.batch_error = i18n::t(
            "请先完成编辑或收录",
            "Finish editing or importing items first",
        )
        .into();
        return;
    }
    let visible = if app.main_view.search_open {
        app.search_results.clone()
    } else {
        app.main_view.last_grid_ids.clone()
    };
    let ids = app
        .browsing
        .ordered_selection(&visible, app.entries.iter().map(|e| e.id));
    if ids.len() != app.browsing.selected.len() {
        app.main_view.batch_error = i18n::t(
            "项目已变化，请重新选择",
            "Items changed; please select again",
        )
        .into();
        return;
    }
    if remove_entries_with_undo(app, &ids) {
        app.browsing.clear_selection();
        app.main_view.batch_confirm = false;
        app.main_view.batch_error.clear();
    }
}

// -----------------------------------------------------------------------------
// 3. Modals (Scrim + Elevated Fluent Dialog Card)
// -----------------------------------------------------------------------------

pub(super) fn render_modals(
    app: &mut CpuiApp,
    ui: &mut Ui<'_>,
    palette: &FluentPalette,
    composing_blocked: bool,
) {
    if app.main_view.inline_kind != 0 {
        render_inline_name_modal(app, ui, palette, composing_blocked);
    }
    if app.main_view.batch_target_open {
        render_batch_target_modal(app, ui, palette);
    }
    if app.main_view.batch_confirm {
        render_batch_confirm_modal(app, ui, palette);
    }
    if app.main_view.delete_collection.is_some() {
        render_delete_collection_modal(app, ui, palette);
    }
    if app.main_view.confirm_delete.is_some() {
        render_delete_item_modal(app, ui, palette);
    }
    if app.main_view.confirm_action.is_some() {
        render_confirm_action_modal(app, ui, palette);
    }
    if app.main_view.confirm_link.is_some() {
        render_confirm_link_modal(app, ui, palette);
    }
    if app.main_view.relocate_notice.is_some() {
        render_relocate_modal(app, ui, palette);
    }
}

fn render_inline_name_modal(
    app: &mut CpuiApp,
    ui: &mut Ui<'_>,
    palette: &FluentPalette,
    composing_blocked: bool,
) {
    let title = match app.main_view.inline_kind {
        1 => i18n::t("修改名称", "Rename"),
        3 => i18n::t("新建分组", "New Group"),
        _ => i18n::t("新建子分类", "New Category"),
    };
    let mut commit = false;
    let mut cancel = false;

    ui.column()
        .absolute()
        .inset(0)
        .center()
        .p(16)
        .bg(palette.scrim)
        .children(|ui| {
            ui.column()
                .w_fill()
                .max_w(320)
                .p(16)
                .gap(10)
                .bg(palette.elevated)
                .border(palette.hairline, palette.elevated_stroke)
                .rounded(palette.radius_lg)
                .shadow_md()
                .children(|ui| {
                    ui.text(title)
                        .text_size(14)
                        .font_semibold()
                        .text_color(palette.foreground);

                    let resp = ui
                        .text_input(&mut app.main_view.inline_text)
                        .placeholder(i18n::t("输入名称", "Enter name"))
                        .w_fill()
                        .response();
                    let ime_active = ui
                        .ime_on(&resp)
                        .is_some_and(|ime| !ime.preedit().is_empty());
                    if std::mem::take(&mut app.main_view.focus_inline_next) {
                        ui.focus(&resp);
                        let len = app.main_view.inline_text.len();
                        ui.select_text(&resp, 0..len);
                    }
                    if resp.submitted() && !composing_blocked && !ime_active {
                        commit = true;
                    }

                    if !app.main_view.inline_error.is_empty() {
                        ui.text(&app.main_view.inline_error)
                            .text_size(12)
                            .text_color(palette.danger);
                    }

                    ui.row().w_fill().justify_end().gap(8).children(|ui| {
                        if ui
                            .button(i18n::t("取消", "Cancel"))
                            .ghost()
                            .small()
                            .clicked()
                        {
                            cancel = true;
                        }
                        if ui
                            .button(i18n::t("确定", "OK"))
                            .primary()
                            .small()
                            .disabled(app.main_view.inline_text.trim().is_empty())
                            .clicked()
                        {
                            commit = true;
                        }
                    });
                });
        });

    if commit {
        commit_inline_name(app);
    } else if cancel {
        emit(app, UiCommand::CancelInlineName);
    }
}

fn render_batch_target_modal(app: &mut CpuiApp, ui: &mut Ui<'_>, palette: &FluentPalette) {
    let nodes = build_destination_nodes(app);
    let (_, hidden, _) = batch_selection_summary(app);
    let is_copy = app.main_view.batch_action == 1;
    let title = if is_copy {
        i18n::t("复制到", "Copy to")
    } else {
        i18n::t("移动到", "Move to")
    };
    let target_name = if app.main_view.batch_destination != 0 {
        app.collection_name(app.main_view.batch_destination)
            .to_string()
    } else {
        i18n::t("请选择目标分类", "Select a destination category").to_string()
    };

    let mut close_modal = false;
    let mut execute = false;
    let mut clicked_node: Option<(i64, i64, usize)> = None;

    ui.column()
        .absolute()
        .inset(0)
        .p(12)
        .pt(38)
        .bg(palette.scrim)
        .children(|ui| {
            ui.column()
                .fill()
                .p(12)
                .gap(8)
                .bg(palette.elevated)
                .border(palette.hairline, palette.elevated_stroke)
                .rounded(palette.radius_lg)
                .shadow_md()
                .children(|ui| {
                    ui.row()
                        .w_fill()
                        .justify_between()
                        .items_center()
                        .children(|ui| {
                            ui.text(title)
                                .text_size(14)
                                .font_semibold()
                                .text_color(palette.foreground);
                            if ui
                                .button(i18n::t("关闭", "Close"))
                                .icon(IconName::Close)
                                .icon_only()
                                .ghost()
                                .small()
                                .clicked()
                            {
                                close_modal = true;
                            }
                        });

                    if hidden > 0 {
                        let warn = if i18n::is_en() {
                            format!("{hidden} selected outside this view")
                        } else {
                            format!("含当前视图外的 {hidden} 个已选项目")
                        };
                        ui.text(&warn).text_size(12).text_color(palette.danger);
                    }

                    // Expandable Group -> Category tree
                    ui.scroll()
                        .w_fill()
                        .h(Sizing::FILL)
                        .p(4)
                        .gap(2)
                        .bg(palette.navigation)
                        .border(palette.hairline, palette.subtle_stroke)
                        .rounded(palette.radius_md)
                        .children(|ui| {
                            if nodes.is_empty() {
                                ui.column().fill().center().p(12).children(|ui| {
                                    ui.text(i18n::t(
                                        "没有可用的非只读目标分类",
                                        "No writable destination categories available",
                                    ))
                                    .text_size(12)
                                    .text_color(palette.muted);
                                });
                            }
                            for (index, node) in nodes.iter().enumerate() {
                                let is_group = node.parent == 0;
                                let selected =
                                    !is_group && app.main_view.batch_destination == node.id;
                                let cursor = index == app.main_view.batch_tree_cursor;
                                ui.key(("bt", node.id), |ui| {
                                    let (_, resp) = ui
                                        .row()
                                        .w_fill()
                                        .h(28)
                                        .pl(if is_group { 6 } else { 22 })
                                        .pr(8)
                                        .gap(6)
                                        .items_center()
                                        .rounded(palette.radius_sm)
                                        .bg(if selected {
                                            palette.selection
                                        } else {
                                            transparent()
                                        })
                                        .border(if cursor { 1.0 } else { 0.0 }, palette.stroke)
                                        .hover(|s| if selected { s } else { s.bg(palette.hover) })
                                        .children_with_response(|ui| {
                                            ui.icon(if is_group {
                                                if node.expanded {
                                                    IconName::ChevronDown
                                                } else {
                                                    IconName::ChevronRight
                                                }
                                            } else {
                                                IconName::Folder
                                            })
                                            .size(13)
                                            .text_color(if selected {
                                                palette.accent
                                            } else {
                                                palette.foreground
                                            });
                                            ui.text(&node.name)
                                                .text_size(13)
                                                .font_weight(if selected || is_group {
                                                    FontWeight::SEMIBOLD
                                                } else {
                                                    FontWeight::NORMAL
                                                })
                                                .text_color(if selected {
                                                    palette.accent
                                                } else {
                                                    palette.foreground
                                                })
                                                .truncate();
                                        });
                                    if resp.hovered() {
                                        ui.set_cursor(CursorIcon::Pointer);
                                    }
                                    if resp.clicked() {
                                        clicked_node = Some((node.id, node.parent, index));
                                    }
                                });
                            }
                        });

                    // Destination readout box
                    ui.row()
                        .w_fill()
                        .px(10)
                        .py(6)
                        .bg(palette.navigation)
                        .border(palette.hairline, palette.subtle_stroke)
                        .rounded(palette.radius_sm)
                        .children(|ui| {
                            ui.text(&target_name)
                                .text_size(12)
                                .text_color(if app.main_view.batch_destination != 0 {
                                    palette.foreground
                                } else {
                                    palette.muted
                                })
                                .truncate();
                        });

                    if !app.main_view.batch_error.is_empty() {
                        ui.text(&app.main_view.batch_error)
                            .text_size(12)
                            .text_color(palette.danger);
                    }

                    ui.row().w_fill().justify_end().gap(8).children(|ui| {
                        if ui
                            .button(i18n::t("取消", "Cancel"))
                            .ghost()
                            .small()
                            .clicked()
                        {
                            close_modal = true;
                        }
                        if ui
                            .button(if is_copy {
                                i18n::t("复制", "Copy")
                            } else {
                                i18n::t("移动", "Move")
                            })
                            .primary()
                            .small()
                            .disabled(app.main_view.batch_destination == 0)
                            .clicked()
                        {
                            execute = true;
                        }
                    });
                });
        });

    if let Some((id, parent, index)) = clicked_node {
        app.main_view.batch_tree_cursor = index;
        if parent == 0 {
            if !app.main_view.batch_expanded.remove(&id) {
                app.main_view.batch_expanded.insert(id);
            }
        } else {
            app.main_view.batch_destination = id;
            app.main_view.batch_error.clear();
        }
    }
    if close_modal {
        app.main_view.batch_target_open = false;
        app.main_view.batch_error.clear();
    } else if execute {
        execute_batch_move_or_copy(app);
    }
}

fn render_batch_confirm_modal(app: &mut CpuiApp, ui: &mut Ui<'_>, palette: &FluentPalette) {
    let (count, hidden, _) = batch_selection_summary(app);
    let title = if i18n::is_en() {
        format!(
            "Delete {count} {}?",
            if count == 1 {
                "selected item"
            } else {
                "selected items"
            }
        )
    } else {
        format!("删除选中的 {count} 个项目？")
    };
    let mut cancel = false;
    let mut confirm = false;

    ui.column()
        .absolute()
        .inset(0)
        .center()
        .p(16)
        .bg(palette.scrim)
        .children(|ui| {
            ui.column()
                .w_fill()
                .max_w(340)
                .p(16)
                .gap(10)
                .bg(palette.elevated)
                .border(palette.hairline, palette.elevated_stroke)
                .rounded(palette.radius_lg)
                .shadow_md()
                .children(|ui| {
                    ui.text(&title)
                        .text_size(14)
                        .font_semibold()
                        .text_color(palette.foreground);
                    ui.text(i18n::t(
                        "只删除启动器记录，原文件保留。删除后 8 秒内可撤销。",
                        "Only launcher entries are removed; original files remain. Undo is available for 8 seconds.",
                    ))
                    .text_size(12)
                    .text_color(palette.muted);

                    if hidden > 0 {
                        let warn = if i18n::is_en() {
                            format!("{hidden} selected outside this view")
                        } else {
                            format!("含当前视图外的 {hidden} 个已选项目")
                        };
                        ui.text(&warn).text_size(12).text_color(palette.danger);
                    }
                    if !app.main_view.batch_error.is_empty() {
                        ui.text(&app.main_view.batch_error)
                            .text_size(12)
                            .text_color(palette.danger);
                    }

                    ui.row()
                        .w_fill()
                        .justify_end()
                        .gap(8)
                        .children(|ui| {
                            if ui.button(i18n::t("取消", "Cancel")).ghost().small().clicked() {
                                cancel = true;
                            }
                            if ui.button(i18n::t("删除", "Delete")).danger().small().clicked() {
                                confirm = true;
                            }
                        });
                });
        });

    if cancel {
        app.main_view.batch_confirm = false;
        app.main_view.batch_error.clear();
    } else if confirm {
        execute_batch_delete(app);
    }
}

fn render_delete_collection_modal(app: &mut CpuiApp, ui: &mut Ui<'_>, palette: &FluentPalette) {
    let Some(mut modal) = app.main_view.delete_collection.clone() else {
        return;
    };
    let group_count = app
        .collections
        .iter()
        .filter(|c| c.parent_id.is_none())
        .count();
    let blocked_last_group = modal.is_group && group_count <= 1;

    let title = if modal.is_group {
        i18n::t("删除分组？", "Delete group?")
    } else {
        i18n::t("删除分类？", "Delete category?")
    };

    let mut cancel = false;
    let mut confirm = false;

    ui.column()
        .absolute()
        .inset(0)
        .center()
        .p(16)
        .bg(palette.scrim)
        .children(|ui| {
            ui.column()
                .w_fill()
                .max_w(340)
                .p(16)
                .gap(10)
                .bg(palette.elevated)
                .border(palette.hairline, palette.elevated_stroke)
                .rounded(palette.radius_lg)
                .shadow_md()
                .children(|ui| {
                    ui.text(title)
                        .text_size(14)
                        .font_semibold()
                        .text_color(palette.foreground);

                    ui.row()
                        .w_fill()
                        .px(10)
                        .py(6)
                        .bg(palette.navigation)
                        .border(palette.hairline, palette.subtle_stroke)
                        .rounded(palette.radius_sm)
                        .children(|ui| {
                            ui.text(&modal.name)
                                .text_size(13)
                                .font_semibold()
                                .text_color(palette.foreground)
                                .truncate();
                        });

                    if blocked_last_group {
                        ui.text(i18n::t(
                            "系统至少需要保留一个一级分组，无法删除最后一个分组。",
                            "At least one top-level group must remain; cannot delete the last group.",
                        ))
                        .text_size(12)
                        .text_color(palette.danger);
                    } else {
                        let desc = if !modal.has_content {
                            i18n::t(
                                "此位置没有内容，可以直接删除。",
                                "This container is empty and can be deleted directly.",
                            )
                        } else if modal.discard {
                            i18n::t(
                                "项目和子分类将一并从 Raptim 移除，原文件不会被删除（整组/整类删除无法撤销）。",
                                "Items and subcategories will be removed from Raptim. Original files remain (cannot be undone).",
                            )
                        } else {
                            i18n::t(
                                "将内容迁移到下列位置，然后删除。",
                                "Move contents to the destination below, then delete.",
                            )
                        };
                        ui.text(desc).text_size(12).text_color(palette.muted);

                        if modal.has_content && !modal.discard {
                            if modal.destinations.is_empty() {
                                ui.text(i18n::t(
                                    "没有可用的迁移目标，请勾选下方选项直接删除或先新建目标。",
                                    "No migration destination available; check below to delete without moving.",
                                ))
                                .text_size(12)
                                .text_color(palette.danger);
                            } else {
                                let opts: Vec<(usize, String)> = modal
                                    .destinations
                                    .iter()
                                    .enumerate()
                                    .map(|(i, (_, label))| (i, label.clone()))
                                    .collect();
                                ui.select(&mut modal.selected_dest, &opts)
                                    .w_fill()
                                    .small()
                                    .aria_label(i18n::t("内容迁移到", "Move contents to"));
                            }
                        }

                        if modal.has_content {
                            ui.checkbox(
                                &mut modal.discard,
                                i18n::t(
                                    "不迁移，直接删除其中的项目和子分类",
                                    "Delete items and subcategories without moving",
                                ),
                            );
                        }
                    }

                    if !modal.error.is_empty() {
                        ui.text(&modal.error)
                            .text_size(12)
                            .text_color(palette.danger);
                    }

                    let confirm_disabled = blocked_last_group
                        || (modal.has_content && !modal.discard && modal.destinations.is_empty());
                    let confirm_label = if modal.has_content && !modal.discard {
                        i18n::t("迁移并删除", "Move & Delete")
                    } else {
                        i18n::t("删除", "Delete")
                    };

                    ui.row()
                        .w_fill()
                        .justify_end()
                        .gap(8)
                        .children(|ui| {
                            if ui.button(i18n::t("取消", "Cancel")).ghost().small().clicked() {
                                cancel = true;
                            }
                            if ui
                                .button(confirm_label)
                                .danger()
                                .small()
                                .disabled(confirm_disabled)
                                .clicked()
                            {
                                confirm = true;
                            }
                        });
                });
        });

    app.main_view.delete_collection = Some(modal);

    if cancel {
        app.main_view.delete_collection = None;
    } else if confirm {
        commit_delete_collection(app);
    }
}

pub(super) fn commit_delete_collection(app: &mut CpuiApp) {
    let Some(modal) = app.main_view.delete_collection.clone() else {
        return;
    };
    let group_count = app
        .collections
        .iter()
        .filter(|c| c.parent_id.is_none())
        .count();
    if modal.is_group && group_count <= 1 {
        if let Some(m) = app.main_view.delete_collection.as_mut() {
            m.error = i18n::t("至少保留一个分组", "Keep at least one group").into();
        }
        return;
    }
    let id = modal.id;
    let empty = !app.entries.iter().any(|e| e.collection_id == id)
        && !app.collections.iter().any(|c| c.parent_id == Some(id));
    let result = if empty {
        app.store.delete_collection(id)
    } else if modal.discard {
        app.store.delete_collection_with_contents(id)
    } else if let Some(&(dest_id, _)) = modal.destinations.get(modal.selected_dest) {
        app.store.migrate_delete(id, dest_id)
    } else {
        Err(Error::Invalid(
            i18n::t(
                "没有可用迁移目标，至少保留一个分组",
                "No destination available; keep at least one group",
            )
            .into(),
        ))
    };
    match result {
        Ok(()) => {
            app.main_view.delete_collection = None;
            app.main_view.discard_undo_banner(&app.store);
            if let Ok(mut settings) = app.store.settings() {
                paths::resolve_protected_apps(&mut settings, &app.data_dir);
                app.settings = settings;
            }
            app.defer_control(|app, ctrl| {
                app.report_refresh(ctrl);
            });
        }
        Err(e) => {
            if let Some(m) = app.main_view.delete_collection.as_mut() {
                m.error = e.to_string();
            }
        }
    }
}

fn render_delete_item_modal(app: &mut CpuiApp, ui: &mut Ui<'_>, palette: &FluentPalette) {
    let Some((id, name)) = app.main_view.confirm_delete.clone() else {
        return;
    };
    let mut cancel = false;
    let mut confirm = false;

    ui.column()
        .absolute()
        .inset(0)
        .center()
        .p(16)
        .bg(palette.scrim)
        .children(|ui| {
            ui.column()
                .w_fill()
                .max_w(330)
                .p(16)
                .gap(10)
                .bg(palette.elevated)
                .border(palette.hairline, palette.elevated_stroke)
                .rounded(palette.radius_lg)
                .shadow_md()
                .children(|ui| {
                    ui.text(i18n::t("删除项目？", "Delete item?"))
                        .text_size(14)
                        .font_semibold()
                        .text_color(palette.foreground);
                    ui.row()
                        .w_fill()
                        .px(10)
                        .py(6)
                        .bg(palette.navigation)
                        .border(palette.hairline, palette.subtle_stroke)
                        .rounded(palette.radius_sm)
                        .children(|ui| {
                            ui.text(&name)
                                .text_size(13)
                                .font_semibold()
                                .text_color(palette.foreground)
                                .truncate();
                        });
                    ui.text(i18n::t(
                        "仅从 Raptim 移除，原文件不会被删除。移除后 8 秒内可撤销。",
                        "Only removed from Raptim; original files remain. Undo is available for 8 seconds.",
                    ))
                    .text_size(12)
                    .text_color(palette.muted);

                    ui.row()
                        .w_fill()
                        .justify_end()
                        .gap(8)
                        .children(|ui| {
                            if ui.button(i18n::t("取消", "Cancel")).ghost().small().clicked() {
                                cancel = true;
                            }
                            if ui.button(i18n::t("删除", "Delete")).danger().small().clicked() {
                                confirm = true;
                            }
                        });
                });
        });

    if cancel {
        app.main_view.confirm_delete = None;
    } else if confirm {
        app.main_view.confirm_delete = None;
        remove_entries_with_undo(app, &[id]);
    }
}

fn render_confirm_action_modal(app: &mut CpuiApp, ui: &mut Ui<'_>, palette: &FluentPalette) {
    let Some((_, label)) = app.main_view.confirm_action.clone() else {
        return;
    };
    let mut cancel = false;
    let mut confirm = false;

    ui.column()
        .absolute()
        .inset(0)
        .center()
        .p(16)
        .bg(palette.scrim)
        .children(|ui| {
            ui.column()
                .w_fill()
                .max_w(340)
                .p(16)
                .gap(10)
                .bg(palette.elevated)
                .border(palette.hairline, palette.elevated_stroke)
                .rounded(palette.radius_lg)
                .shadow_md()
                .children(|ui| {
                    ui.text(i18n::t("执行系统操作？", "Run system action?"))
                        .text_size(14)
                        .font_semibold()
                        .text_color(palette.foreground);
                    ui.row()
                        .w_fill()
                        .px(10)
                        .py(6)
                        .bg(palette.navigation)
                        .border(palette.hairline, palette.subtle_stroke)
                        .rounded(palette.radius_sm)
                        .children(|ui| {
                            ui.text(&label)
                                .text_size(13)
                                .font_semibold()
                                .text_color(palette.danger)
                                .truncate();
                        });
                    ui.text(i18n::t(
                        "此操作会立即注销、重启或关闭计算机，请确认未保存的工作已妥善保存。",
                        "This action will immediately sign out, restart, or shut down your computer.",
                    ))
                    .text_size(12)
                    .text_color(palette.muted);

                    ui.row()
                        .w_fill()
                        .justify_end()
                        .gap(8)
                        .children(|ui| {
                            if ui.button(i18n::t("取消", "Cancel")).ghost().small().clicked() {
                                cancel = true;
                            }
                            if ui
                                .button(i18n::t("确认执行", "Confirm"))
                                .danger()
                                .small()
                                .clicked()
                            {
                                confirm = true;
                            }
                        });
                });
        });

    if cancel {
        emit(app, UiCommand::CancelDestructiveAction);
    } else if confirm {
        emit(app, UiCommand::ConfirmDestructiveAction);
    }
}

fn render_confirm_link_modal(app: &mut CpuiApp, ui: &mut Ui<'_>, palette: &FluentPalette) {
    let Some(modal) = app.main_view.confirm_link.clone() else {
        return;
    };
    let heading = if i18n::is_en() {
        format!("Link \"{}\" to folder?", modal.category_name)
    } else {
        format!("将「{}」关联到文件夹？", modal.category_name)
    };
    let body = if i18n::is_en() {
        format!(
            "This category currently has {} item(s). Linking switches it to a read-only folder mirror, clearing those launcher records without deleting original files.",
            modal.existing_count
        )
    } else {
        format!(
            "该分类当前已有 {} 个项目。关联后将改为只读文件夹镜像，清空原有启动器记录（不删除磁盘原文件）并自动加载该文件夹内容。",
            modal.existing_count
        )
    };
    let mut cancel = false;
    let mut confirm = false;

    ui.column()
        .absolute()
        .inset(0)
        .center()
        .p(16)
        .bg(palette.scrim)
        .children(|ui| {
            ui.column()
                .w_fill()
                .max_w(350)
                .p(16)
                .gap(10)
                .bg(palette.elevated)
                .border(palette.hairline, palette.elevated_stroke)
                .rounded(palette.radius_lg)
                .shadow_md()
                .children(|ui| {
                    ui.text(&heading)
                        .text_size(14)
                        .font_semibold()
                        .text_color(palette.foreground);
                    ui.row()
                        .w_fill()
                        .px(10)
                        .py(6)
                        .bg(palette.navigation)
                        .border(palette.hairline, palette.subtle_stroke)
                        .rounded(palette.radius_sm)
                        .children(|ui| {
                            ui.text(&modal.path)
                                .text_size(12)
                                .text_color(palette.foreground)
                                .truncate();
                        });
                    ui.text(&body).text_size(12).text_color(palette.muted);
                    ui.row().w_fill().justify_end().gap(8).children(|ui| {
                        if ui
                            .button(i18n::t("取消", "Cancel"))
                            .ghost()
                            .small()
                            .clicked()
                        {
                            cancel = true;
                        }
                        if ui
                            .button(i18n::t("确认关联", "Link Folder"))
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
        app.main_view.confirm_link = None;
    } else if confirm {
        app.main_view.confirm_link = None;
        apply_linked_folder_binding(app, modal.category_id, modal.path, true);
    }
}

fn render_relocate_modal(app: &mut CpuiApp, ui: &mut Ui<'_>, palette: &FluentPalette) {
    let Some((entry_id, message, relocatable)) = app.main_view.relocate_notice.clone() else {
        return;
    };
    let (entry_name, entry_target, linked) = app
        .entries
        .iter()
        .find(|e| e.id == entry_id)
        .map(|e| {
            (
                e.name.clone(),
                paths::display_target(&e.target, &app.data_dir),
                app.settings.is_linked_category(e.collection_id),
            )
        })
        .unwrap_or_default();

    let title = if relocatable && !linked {
        if i18n::is_en() {
            format!("Relocate \"{entry_name}\"")
        } else {
            format!("重新定位「{entry_name}」")
        }
    } else if i18n::is_en() {
        format!("Could not launch \"{entry_name}\"")
    } else {
        format!("无法启动「{entry_name}」")
    };

    let mut cancel = false;
    let mut choose = false;
    let mut edit = false;

    ui.column()
        .absolute()
        .inset(0)
        .center()
        .p(16)
        .bg(palette.scrim)
        .children(|ui| {
            ui.column()
                .w_fill()
                .max_w(350)
                .p(16)
                .gap(10)
                .bg(palette.elevated)
                .border(palette.hairline, palette.elevated_stroke)
                .rounded(palette.radius_lg)
                .shadow_md()
                .children(|ui| {
                    ui.text(&title)
                        .text_size(14)
                        .font_semibold()
                        .text_color(palette.foreground);
                    if !entry_target.is_empty() {
                        ui.row()
                            .w_fill()
                            .px(10)
                            .py(6)
                            .bg(palette.navigation)
                            .border(palette.hairline, palette.subtle_stroke)
                            .rounded(palette.radius_sm)
                            .children(|ui| {
                                ui.text(&entry_target)
                                    .text_size(12)
                                    .text_color(palette.muted)
                                    .line_clamp(3);
                            });
                    }
                    ui.text(&message).text_size(12).text_color(palette.danger);

                    ui.row().w_fill().justify_end().gap(8).children(|ui| {
                        if ui
                            .button(i18n::t("关闭", "Dismiss"))
                            .ghost()
                            .small()
                            .clicked()
                        {
                            cancel = true;
                        }
                        if !linked
                            && entry_id != 0
                            && ui
                                .button(i18n::t("编辑", "Edit"))
                                .outline()
                                .small()
                                .clicked()
                        {
                            edit = true;
                        }
                        if relocatable
                            && !linked
                            && entry_id != 0
                            && ui
                                .button(i18n::t("选择新目标", "Choose Target"))
                                .primary()
                                .small()
                                .clicked()
                        {
                            choose = true;
                        }
                    });
                });
        });

    if cancel {
        app.main_view.relocate_notice = None;
    } else if edit {
        app.main_view.relocate_notice = None;
        emit(app, UiCommand::OpenEditor(entry_id));
    } else if choose {
        begin_relocate_dialog(app, entry_id);
    }
}

// -----------------------------------------------------------------------------
// 4. 8-Second Undo Toast & 4.2-Second Status Toast
// -----------------------------------------------------------------------------

pub(super) fn render_undo_toast(app: &mut CpuiApp, ui: &mut Ui<'_>, palette: &FluentPalette) {
    let count = app.main_view.undo_toast.count;
    if count == 0
        || app.main_view.modal_open()
        || app.main_view.inline_kind != 0
        || app.tools_state.discover_open
        || app.tools_state.conversion_open
    {
        return;
    }

    let bottom_offset = if app.main_view.batch_mode || app.tools_state.broken_open {
        56.0
    } else {
        12.0
    };
    let text = if !app.main_view.undo_toast.error.is_empty() {
        app.main_view.undo_toast.error.clone()
    } else if i18n::is_en() {
        format!("Removed {count} from Raptim")
    } else {
        format!("已从 Raptim 移除 {count} 项")
    };
    let has_error = !app.main_view.undo_toast.error.is_empty();

    let mut do_undo = false;
    let mut do_dismiss = false;

    let (_, resp) = ui
        .row()
        .absolute()
        .left(12)
        .right(12)
        .bottom(bottom_offset)
        .min_h(40)
        .px(10)
        .py(6)
        .gap(8)
        .items_center()
        .bg(palette.elevated)
        .border(1.0, palette.elevated_stroke)
        .rounded(palette.radius_lg)
        .shadow_md()
        .children_with_response(|ui| {
            ui.row().w(3).h(16).rounded(1.5).bg(if has_error {
                palette.danger
            } else {
                palette.accent
            });
            ui.text(&text)
                .text_size(12)
                .w(Sizing::FILL)
                .text_color(if has_error {
                    palette.danger
                } else {
                    palette.foreground
                })
                .truncate();
            if ui
                .button(i18n::t("撤销", "Undo"))
                .outline()
                .small()
                .clicked()
            {
                do_undo = true;
            }
            let close_tip = i18n::t("关闭提示", "Dismiss");
            if ui
                .button(close_tip)
                .icon(IconName::Close)
                .icon_only()
                .ghost()
                .small()
                .tooltip(close_tip)
                .clicked()
            {
                do_dismiss = true;
            }
        });

    app.main_view.undo_toast.hovered = resp.hovered();

    if do_undo {
        match app.store.undo_removal() {
            Ok(()) => {
                app.main_view.undo_toast.count = 0;
                app.main_view.undo_toast.error.clear();
                app.main_view.undo_toast.started_at = None;
                app.defer_control(|app, ctrl| {
                    app.report_refresh(ctrl);
                });
            }
            Err(e) => {
                app.main_view.undo_toast.error = e.to_string();
            }
        }
    } else if do_dismiss {
        app.main_view.discard_undo_banner(&app.store);
    }
}

pub(super) fn render_status_toast(app: &mut CpuiApp, ui: &mut Ui<'_>, palette: &FluentPalette) {
    if app.main_view.status.is_empty() {
        return;
    }
    let undo_visible = app.main_view.undo_toast.count > 0 && !app.main_view.modal_open();
    let bottom_offset = if app.main_view.batch_mode && undo_visible {
        104.0
    } else if app.main_view.batch_mode || undo_visible {
        56.0
    } else {
        10.0
    };

    let mut dismiss = false;
    let (_, resp) = ui
        .row()
        .absolute()
        .left(10)
        .right(10)
        .bottom(bottom_offset)
        .min_h(34)
        .px(10)
        .py(6)
        .gap(8)
        .items_center()
        .bg(palette.elevated)
        .border(palette.hairline, palette.elevated_stroke)
        .rounded(palette.radius_lg)
        .shadow_md()
        .children_with_response(|ui| {
            ui.row().w(3).h(14).rounded(1.5).bg(palette.accent);
            ui.text(&app.main_view.status)
                .text_size(12)
                .w(Sizing::FILL)
                .text_color(palette.foreground)
                .line_clamp(2);
            let close_tip = i18n::t("关闭提示", "Dismiss");
            if ui
                .button(close_tip)
                .icon(IconName::Close)
                .icon_only()
                .ghost()
                .small()
                .tooltip(close_tip)
                .clicked()
            {
                dismiss = true;
            }
        });

    app.main_view.status_toast.hovered = resp.hovered();

    if dismiss {
        app.main_view.status.clear();
        app.main_view.status_toast.last_text.clear();
        app.main_view.status_toast.started_at = None;
    }
}

// -----------------------------------------------------------------------------
// 5. Floating Drag Preview & External OLE Drop Highlight
// -----------------------------------------------------------------------------

pub(super) fn render_drag_preview(app: &CpuiApp, ui: &mut Ui<'_>, palette: &FluentPalette) {
    let Some(payload) = &app.main_view.drag.active else {
        return;
    };
    let (px, py) = app.main_view.drag.pointer;
    let copy = app.main_view.drag.copy_mode;
    let scale = ui.scale_factor().max(0.5);
    let edge = target_physical_edge(18, scale);

    // Offset away from (px, py) so the pointer never intersects the preview box
    ui.overlay(Place::At(px + 14.0, py + 14.0))
        .px(8)
        .py(5)
        .bg(palette.elevated)
        .border(
            1.0,
            if app.main_view.drag.drop_clash {
                palette.danger
            } else {
                palette.accent
            },
        )
        .rounded(palette.radius_md)
        .shadow_md()
        .opacity(0.94)
        .children(|ui| {
            ui.row()
                .gap(6)
                .items_center()
                .max_w(210)
                .children(|ui| match payload {
                    DragPayload::Entry { id, name, .. } => {
                        if let Some(entry) = app
                            .icon_index
                            .get(id)
                            .and_then(|slot| app.entries.get(slot.index))
                        {
                            render_entry_icon(app, ui, entry, 18.0, edge, palette);
                        }
                        ui.text(name)
                            .text_size(12)
                            .font_semibold()
                            .text_color(palette.foreground)
                            .truncate();
                        if copy {
                            ui.row()
                                .px(5)
                                .py(1)
                                .rounded(palette.radius_sm)
                                .bg(palette.accent)
                                .children(|ui| {
                                    ui.text(i18n::t("复制", "Copy"))
                                        .text_size(10)
                                        .font_semibold()
                                        .text_color(palette.accent_foreground);
                                });
                        }
                    }
                    DragPayload::Collection { name, is_group, .. } => {
                        ui.icon(if *is_group {
                            IconName::Folders
                        } else {
                            IconName::Folder
                        })
                        .size(14)
                        .text_color(palette.accent);
                        ui.text(name)
                            .text_size(12)
                            .font_semibold()
                            .text_color(palette.foreground)
                            .truncate();
                    }
                });
        });
}

pub(super) fn render_external_drop_frame(app: &CpuiApp, ui: &mut Ui<'_>, palette: &FluentPalette) {
    let dest_cat = if app.main_view.external_category != 0 {
        app.category_for(app.main_view.external_category)
    } else {
        app.collection
    };
    let linked = app.settings.is_linked_category(dest_cat);
    let dest_name = app.collection_name(dest_cat);
    let border_color = if linked {
        palette.danger
    } else {
        palette.accent
    };
    let label = if linked {
        i18n::t(
            "关联文件夹为只读镜像，请直接放入对应文件夹",
            "Linked folder is read-only; drop files directly into the folder",
        )
        .to_string()
    } else if i18n::is_en() {
        format!("Drop to add into: {dest_name}")
    } else {
        format!("松开添加到：{dest_name}")
    };

    // Subtle non-obstructive translucent border around the launcher + bottom target pill
    ui.column()
        .absolute()
        .inset(0)
        .bg(border_color.alpha(0.08))
        .border(2.0, border_color)
        .rounded(palette.radius_lg)
        .justify_end()
        .items_center()
        .pb(14)
        .children(|ui| {
            ui.row()
                .px(12)
                .py(6)
                .gap(6)
                .items_center()
                .bg(palette.elevated)
                .border(1.0, border_color)
                .rounded(palette.radius_md)
                .shadow_md()
                .children(|ui| {
                    ui.icon(if linked {
                        IconName::Alert
                    } else {
                        IconName::PlusCircle
                    })
                    .size(15)
                    .text_color(border_color);
                    ui.text(&label)
                        .text_size(12)
                        .font_semibold()
                        .text_color(border_color)
                        .truncate();
                });
        });
}
