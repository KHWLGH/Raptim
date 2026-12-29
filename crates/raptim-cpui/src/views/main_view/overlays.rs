//! MainWindow overlays: In-Window Search Overlay, Batch Multi-Select bar & popover & tree modal,
//! inline name prompt, delete collection/item/action/link/relocate modals, 8s Undo toast,
//! 4.2s Status toast, floating drag preview, and external OLE drop feedback.

use super::{
    BatchAction, BatchTargetModal, ConfirmLinkModal, DeleteCollectionModal, DragPayload,
    InlineEdit, MainModal, begin_relocate_dialog,
    chrome::{apply_linked_folder_binding, open_context_menu},
    close_search_and_restore, commit_inline_name, emit, exit_batch_mode,
    grid::{attach_entry_tooltip, handle_entry_pointer_click, render_entry_icon},
    remove_entries_with_undo, selectable_ids_for_view,
};
use crate::state::{CpuiApp, EntryAction, UiCommand};
use crate::theme::FluentPalette;
use crate::ui_helpers::{
    self, CategoryTreeNode, build_writable_category_tree, render_category_tree_list, transparent,
};
use cpui::{
    Align, CursorIcon, FontWeight, IconName, Key, Place, Rect, Scrollbar, Side, Sizing, Ui,
};
use raptim_core::{
    i18n,
    icons::{self, target_physical_edge},
    menus::MenuKind,
    model::{
        COLLECTION_ICON_PRESETS, CollectionIcon, Error, MAX_COLLECTION_ICON_EDGE,
        MAX_COLLECTION_ICON_PNG_BYTES, Target, encode_collection_icon_png,
    },
    paths, platform,
    policy::Protection,
    search,
    session::SearchScope,
};
use std::time::{Duration, Instant};

pub(super) const UNDO_DURATION: Duration = Duration::from_secs(8);
pub(super) const STATUS_DURATION: Duration = Duration::from_millis(4200);

/// Builds the flat expandable Group -> Category tree for batch Move/Copy, skipping read-only
/// linked folder categories and groups with no writable categories.
pub(super) fn build_destination_nodes(app: &CpuiApp) -> Vec<CategoryTreeNode> {
    let empty = std::collections::HashSet::new();
    let expanded = match &app.main_view.modal {
        Some(MainModal::BatchTarget(m)) => &m.expanded,
        _ => &empty,
    };
    build_writable_category_tree(&app.collections, expanded, &mut |cat_id| {
        app.settings.is_linked_category(cat_id)
    })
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
        app.main_view.undo_toast.elapsed_before_pause = Duration::ZERO;
        app.main_view.undo_toast.hovered = false;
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

#[inline(never)]
pub(super) fn render_search_overlay(
    app: &mut CpuiApp,
    ui: &mut Ui<'_>,
    palette: &FluentPalette,
    progress: f32,
) {
    let t = progress.clamp(0.0, 1.0);
    let batch_mode = app.main_view.batch_mode;
    let scale = ui.scale_factor().max(0.5);
    let edge = target_physical_edge(24, scale);

    let mut dismiss_clicked = false;
    let mut clear_recent_clicked = false;
    let mut next_scope: Option<SearchScope> = None;
    let mut pending_entry_click: Option<(i64, bool, bool, bool)> = None;
    let mut pending_middle: Option<i64> = None;
    let mut pending_menu: Option<i64> = None;
    let mut empty_add = false;
    let mut empty_scan = false;

    let overlay_w = (ui.available_width() - 2.0 * palette.hairline).max(0.0);
    let wide_card_w = super::chrome::wide_search_bar_layout(overlay_w)
        .map(|(bar_w, _, _)| bar_w.max(440.0).min((overlay_w - 24.0).max(280.0)));
    const SEARCH_ROW_H: f32 = 50.0;
    const RESULT_KEYS: [&str; 9] = [
        "Alt+1", "Alt+2", "Alt+3", "Alt+4", "Alt+5", "Alt+6", "Alt+7", "Alt+8", "Alt+9",
    ];
    let recent = app.main_view.search_query.trim().is_empty()
        && app.settings.recent_items
        && !app.search_results.is_empty();
    // Leave room for vertical padding, footer, row gaps and the optional recent-items header.
    let card_height = if app.search_results.is_empty() {
        184.0
    } else {
        app.search_results.len() as f32 * SEARCH_ROW_H + 42.0 + if recent { 34.0 } else { 0.0 }
    };
    let mut search_menu_anchor = None;

    // Scrim covering body area below the inline-search titlebar
    let mut scrim = ui
        .column()
        .absolute()
        .top(super::chrome::TITLEBAR_H)
        .left(palette.hairline)
        .right(palette.hairline)
        .bottom(palette.hairline)
        .pt(6)
        .px(if wide_card_w.is_some() { 12 } else { 8 })
        .pb(if batch_mode { 56 } else { 8 })
        .bg(palette.scrim.alpha(palette.scrim.a * t));
    if wide_card_w.is_some() {
        scrim = scrim.items_center();
    }
    let (_, scrim_resp) = scrim.children_with_response(|ui| {
        // Elevated search results card (consumes pointer so clicks inside card do NOT hit scrim)
        let mut card = ui
            .column()
            .p(8)
            .gap(6)
            .bg(palette.elevated)
            .border(palette.hairline, palette.stroke)
            .rounded(palette.radius_lg)
            .shadow_md()
            .opacity(t)
            .offset(0.0, (1.0 - t) * -8.0);
        card = if let Some(card_w) = wide_card_w {
            card.w(card_w).h_fill()
        } else {
            card.fill()
        };
        let (_, card_resp) = card.max_h(card_height).children_with_response(|ui| {
            let query = app.main_view.search_query.trim();
            // Recent header when query is empty and recent items are present
            if recent {
                ui.row()
                    .w_fill()
                    .px(4)
                    .h(28)
                    .justify_between()
                    .items_center()
                    .children(|ui| {
                        ui.text(i18n::t("最近使用 · 本次运行", "Recent · This session"))
                            .text_size(12)
                            .text_color(palette.muted);
                        if ui
                            .button(i18n::t("清空", "Clear"))
                            .outline()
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
                // Virtualized scrollable search results (`48px` row + `2px` bottom gap = `50px`).
                let list_resp = ui
                    .list(app.search_results.len())
                    .row_height(SEARCH_ROW_H)
                    .fill()
                    .scrollbar(Scrollbar::Auto)
                    .scrollbar_gutter()
                    .show(|ui, row| {
                        let id = app.search_results[row];
                        let Some(entry_idx) = app
                            .icon_index
                            .get(&id)
                            .map(|slot| slot.index)
                            .filter(|&i| i < app.entries.len())
                        else {
                            return;
                        };
                        let entry = &app.entries[entry_idx];
                        let selected = app.main_view.selected_id == id;
                        let checked = app.browsing.selected.contains(&id);
                        let linked = app.settings.is_linked_category(entry.collection_id);
                        let col_name = app.collection_name(entry.collection_id);
                        let hint = search::match_hint(entry, query);
                        let row_batch_checked = batch_mode && checked;

                        ui.key(("sr", id), |ui| {
                            ui.row().w_fill().h(SEARCH_ROW_H).pb(2).children(|ui| {
                                let (_, resp) = ui
                                    .row()
                                    .w_fill()
                                    .h(48)
                                    .px(8)
                                    .gap(8)
                                    .items_center()
                                    .rounded(palette.radius_md)
                                    .bg(if selected || row_batch_checked {
                                        palette.selection
                                    } else {
                                        transparent()
                                    })
                                    .border(
                                        if row_batch_checked { 1.5 } else { 0.0 },
                                        if row_batch_checked {
                                            palette.accent.alpha(0.5)
                                        } else {
                                            transparent()
                                        },
                                    )
                                    .hover(|s| {
                                        if selected || row_batch_checked {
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
                                        render_entry_icon(app, ui, entry, 24.0, edge, palette);
                                        ui.column().w(Sizing::FILL).gap(1).children(|ui| {
                                            render_highlighted_name(
                                                ui,
                                                &entry.name,
                                                query,
                                                palette,
                                            );
                                            if let Some(h) = &hint {
                                                let detail_line = if col_name.is_empty() {
                                                    h.clone()
                                                } else {
                                                    format!("{h} · {col_name}")
                                                };
                                                ui.text(&detail_line)
                                                    .text_size(12)
                                                    .text_color(palette.muted)
                                                    .w_fill()
                                                    .truncate();
                                            } else {
                                                ui.text(col_name)
                                                    .text_size(12)
                                                    .text_color(palette.muted)
                                                    .w_fill()
                                                    .truncate();
                                            }
                                        });
                                        if !batch_mode && let Some(key) = RESULT_KEYS.get(row) {
                                            ui.text(key).text_size(11).text_color(palette.muted);
                                        }
                                    });
                                if selected {
                                    let rect = resp.rect();
                                    search_menu_anchor =
                                        Some((id, (rect.x + rect.w * 0.5, rect.y + rect.h * 0.5)));
                                }
                                attach_entry_tooltip(app, ui, &resp, entry);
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
                        });
                    });

                if std::mem::take(&mut app.main_view.reveal_selected_search)
                    && let Some(selected_idx) = app
                        .search_results
                        .iter()
                        .position(|&id| id == app.main_view.selected_id)
                {
                    let row_top = selected_idx as f32 * SEARCH_ROW_H;
                    let row_bottom = row_top + SEARCH_ROW_H;
                    if let Some(metrics) = ui.scroll_metrics(&list_resp) {
                        if row_top < metrics.offset {
                            ui.set_scroll_offset(&list_resp, row_top.max(0.0));
                        } else if row_bottom > metrics.offset + metrics.viewport {
                            ui.set_scroll_offset(
                                &list_resp,
                                (row_bottom - metrics.viewport).clamp(0.0, metrics.max_offset()),
                            );
                        }
                    } else {
                        ui.scroll_to_row(&list_resp, selected_idx);
                    }
                }

                // Keyboard navigation hint footer
                let hint_footer = if batch_mode {
                    i18n::t("↑↓ 选择   Enter 勾选", "↑↓ Navigate   Enter Select")
                } else {
                    i18n::t(
                        "↑↓ 选择   Enter 打开   Ctrl+K 更多操作",
                        "↑↓ Navigate   Enter Open   Ctrl+K Actions",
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
    app.main_view.search_menu_anchor = search_menu_anchor;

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
        super::restart_search(app);
        app.main_view.focus_search_next = true;
        emit(app, UiCommand::SetSearchScope(scope));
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
    if let Some((id, is_double, ctrl, shift)) = pending_entry_click {
        handle_entry_pointer_click(app, ui, id, is_double, ctrl, shift);
    }
    if let Some(id) = pending_middle {
        emit(
            app,
            UiCommand::EntryAction {
                id,
                action: EntryAction::RevealInExplorer,
            },
        );
    }
    if let Some(id) = pending_menu {
        app.main_view.selected_id = id;
        open_context_menu(app, MenuKind::Entry, id);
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

/// Compact `26px` Fluent ghost button used in the floating batch action bar (`BatchActionButton`).
///
/// Uses a focusable `Role::Button` background canvas inside a `stack` so Tab focus, Enter/Space
/// activation, AccessKit button semantics, and hover/active/danger-hover fills match `chrome.slint`
/// while the foreground `ui.text()` sizes the button intrinsically.
#[inline(never)]
pub(super) fn batch_action_button(
    ui: &mut Ui<'_>,
    palette: &FluentPalette,
    label: &str,
    tooltip: Option<&str>,
    danger: bool,
    enabled: bool,
) -> cpui::Response {
    let text_color = if !enabled {
        palette.muted
    } else if danger {
        palette.danger
    } else {
        palette.foreground
    };
    ui.stack().h(26).children(|ui| {
        let resp = ui
            .row()
            .absolute()
            .inset(0)
            .disabled(!enabled)
            .children(|ui| {
                ui.canvas(Sizing::FILL, Sizing::FILL)
                    .focusable()
                    .keys(&[Key::Enter, Key::Space])
                    .rounded(palette.radius_md)
                    .aria_role(cpui::accesskit::Role::Button)
                    .aria_label(label)
                    .paint(|p| {
                        let hovered = enabled && p.response().hovered();
                        let pressed = enabled && p.response().pressed();
                        let bg = if pressed {
                            if danger {
                                palette.danger_hover
                            } else {
                                palette.active
                            }
                        } else if hovered {
                            if danger {
                                palette.danger_hover
                            } else {
                                palette.hover
                            }
                        } else {
                            transparent()
                        };
                        if bg.a > 0.0 {
                            let (w, h) = p.size();
                            p.rounded(Rect::new(0.0, 0.0, w, h), palette.radius_md, bg);
                        }
                    })
            });
        ui.row().h(26).px(7).center().children(|ui| {
            ui.text(label)
                .text_size(12)
                .font_weight(FontWeight::MEDIUM)
                .text_color(text_color);
        });
        if enabled && resp.hovered() {
            ui.set_cursor(CursorIcon::Pointer);
        }
        if let Some(tip) = tooltip {
            ui.tooltip(&resp, tip);
        }
        resp
    })
}

/// Compact `22x22` ghost close button (`11px` close icon, matching `ToastBar`).
#[inline(never)]
pub(super) fn toast_close_button(
    ui: &mut Ui<'_>,
    palette: &FluentPalette,
    tooltip: &str,
) -> cpui::Response {
    let resp = ui
        .canvas(22, 22)
        .focusable()
        .keys(&[Key::Enter, Key::Space])
        .rounded(palette.radius_md)
        .aria_role(cpui::accesskit::Role::Button)
        .aria_label(tooltip)
        .paint(|p| {
            let hovered = p.response().hovered();
            let pressed = p.response().pressed();
            let bg = if pressed {
                palette.active
            } else if hovered {
                palette.hover
            } else {
                transparent()
            };
            if bg.a > 0.0 {
                p.rounded(Rect::new(0.0, 0.0, 22.0, 22.0), palette.radius_md, bg);
            }
            p.icon(
                IconName::Close,
                Rect::new(5.5, 5.5, 11.0, 11.0),
                palette.muted,
            );
        });
    if resp.hovered() {
        ui.set_cursor(CursorIcon::Pointer);
    }
    if !tooltip.is_empty() {
        ui.tooltip(&resp, tooltip);
    }
    resp
}

// -----------------------------------------------------------------------------
// 2. Batch Multi-Select Bottom Bar + Selected-Items Popover
// -----------------------------------------------------------------------------

#[inline(never)]
pub(super) fn render_batch_bar(
    app: &mut CpuiApp,
    ui: &mut Ui<'_>,
    palette: &FluentPalette,
    progress: f32,
) {
    let t = progress.clamp(0.0, 1.0);
    let (count, hidden, all_selected) = batch_selection_summary(app);
    if count == 0 {
        app.main_view.batch_popover_open = false;
    }

    // Selected items popover anchored right above the bottom batch bar
    let pop_open = app.main_view.batch_popover_open && count > 0;
    let pop_t = ui.animate_enter("batch_popover", pop_open, crate::theme::motion_overlay());
    if pop_open {
        render_batch_selection_popover(app, ui, palette, count, pop_t);
    }

    let mut toggle_popover = false;
    let mut toggle_all = false;
    let mut open_move = false;
    let mut open_copy = false;
    let mut open_delete = false;
    let mut close_batch = false;

    let pill_max_w = (ui.available_width() - 262.0).max(44.0);

    let _ = ui
        .row()
        .absolute()
        .left(10)
        .right(10)
        .bottom(8)
        .h(40)
        .pl(8)
        .pr(4)
        .gap(3)
        .items_center()
        .bg(palette.elevated)
        .border(palette.hairline, palette.elevated_stroke)
        .rounded(palette.radius_lg)
        .shadow_md()
        .opacity(t)
        .offset(0.0, (1.0 - t) * 10.0)
        .children_with_response(|ui| {
            // Clickable selected count pill (no chevron icon inside) -> toggles selected items popover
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
                .max_w(pill_max_w)
                .px(7)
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
            let all_resp = batch_action_button(ui, palette, all_label, Some("Ctrl+A"), false, true);
            if all_resp.focused() {
                app.main_view.non_grid_focused = true;
            }
            if all_resp.clicked() {
                toggle_all = true;
            }

            ui.spacer();

            // Move to...
            let move_resp =
                batch_action_button(ui, palette, i18n::t("移动", "Move"), None, false, count > 0);
            if move_resp.focused() {
                app.main_view.non_grid_focused = true;
            }
            if move_resp.clicked() {
                open_move = true;
            }
            // Copy to...
            let copy_resp =
                batch_action_button(ui, palette, i18n::t("复制", "Copy"), None, false, count > 0);
            if copy_resp.focused() {
                app.main_view.non_grid_focused = true;
            }
            if copy_resp.clicked() {
                open_copy = true;
            }
            // Delete (ghost danger text + danger_hover on hover, NOT solid red fill)
            let delete_resp = batch_action_button(
                ui,
                palette,
                i18n::t("删除", "Delete"),
                None,
                true,
                count > 0,
            );
            if delete_resp.focused() {
                app.main_view.non_grid_focused = true;
            }
            if delete_resp.clicked() {
                open_delete = true;
            }

            ui.column().w(palette.hairline).h(16).bg(palette.stroke);

            // Done (exit batch mode, 28x28 chrome icon button)
            let done_tip = i18n::t("完成 · Esc", "Done · Esc");
            let done_resp = ui_helpers::chrome_icon_button(
                ui,
                palette,
                IconName::Close,
                done_tip,
                false,
                false,
                true,
            );
            if done_resp.focused() {
                app.main_view.non_grid_focused = true;
            }
            if done_resp.clicked() {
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
        open_batch_target_modal(app, BatchAction::Move);
    }
    if open_copy {
        open_batch_target_modal(app, BatchAction::Copy);
    }
    if open_delete {
        app.main_view.batch_popover_open = false;
        if app.settings.skip_entry_delete_confirm {
            execute_batch_delete(app);
        } else {
            app.main_view.modal = Some(MainModal::BatchDeleteConfirm {
                error: String::new(),
            });
        }
    }
    if close_batch {
        exit_batch_mode(app);
    }
}

#[inline(never)]
fn render_batch_selection_popover(
    app: &mut CpuiApp,
    ui: &mut Ui<'_>,
    palette: &FluentPalette,
    count: usize,
    progress: f32,
) {
    let t = progress.clamp(0.0, 1.0);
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

    let _ = ui
        .column()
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
        .opacity(t)
        .offset(0.0, (1.0 - t) * 6.0)
        .children_with_response(|ui| {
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
                        if toast_close_button(ui, palette, i18n::t("关闭", "Close")).clicked() {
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

pub(super) fn open_batch_target_modal(app: &mut CpuiApp, action: BatchAction) {
    if app.browsing.selected.is_empty() || !app.main_view.batch_mode {
        return;
    }
    app.main_view.batch_popover_open = false;
    let expanded = std::collections::HashSet::from([app.group]);
    let nodes = build_writable_category_tree(&app.collections, &expanded, &mut |cat_id| {
        app.settings.is_linked_category(cat_id)
    });
    let cursor = nodes.iter().position(|n| n.id == app.group).unwrap_or(0);
    app.main_view.modal = Some(MainModal::BatchTarget(BatchTargetModal {
        action,
        destination: 0,
        expanded,
        cursor,
        error: String::new(),
    }));
}

fn set_active_batch_error(app: &mut CpuiApp, msg: String) {
    match &mut app.main_view.modal {
        Some(MainModal::BatchTarget(m)) => m.error = msg,
        Some(MainModal::BatchDeleteConfirm { error }) => *error = msg,
        _ => app.status(msg),
    }
}

pub(super) fn execute_batch_move_or_copy(app: &mut CpuiApp) {
    if !app.main_view.batch_mode || app.browsing.selected.is_empty() {
        return;
    }
    let (dest, copy) = match &app.main_view.modal {
        Some(MainModal::BatchTarget(m)) => (m.destination, m.action == BatchAction::Copy),
        _ => return,
    };
    if dest == 0 {
        return;
    }
    if app.editor_state.open || app.importing || app.file_dialog_open() {
        set_active_batch_error(
            app,
            i18n::t(
                "请先完成编辑或收录",
                "Finish editing or importing items first",
            )
            .into(),
        );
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
        set_active_batch_error(
            app,
            i18n::t(
                "项目已变化，请重新选择",
                "Items changed; please select again",
            )
            .into(),
        );
        return;
    }
    match app.store.batch_entries(&ids, Some(dest), copy) {
        Ok(()) => {
            let processed = ids.len();
            app.browsing.clear_selection();
            app.main_view.clear_batch_modals();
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
            set_active_batch_error(app, e.to_string());
        }
    }
}

pub(super) fn execute_batch_delete(app: &mut CpuiApp) {
    if app.browsing.selected.is_empty() {
        return;
    }
    if app.editor_state.open || app.importing || app.file_dialog_open() {
        set_active_batch_error(
            app,
            i18n::t(
                "请先完成编辑或收录",
                "Finish editing or importing items first",
            )
            .into(),
        );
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
        set_active_batch_error(
            app,
            i18n::t(
                "项目已变化，请重新选择",
                "Items changed; please select again",
            )
            .into(),
        );
        return;
    }
    if remove_entries_with_undo(app, &ids) {
        app.browsing.clear_selection();
        app.main_view.clear_batch_modals();
    }
}

// -----------------------------------------------------------------------------
// 3. Modals (Scrim + Elevated Fluent Dialog Card)
// -----------------------------------------------------------------------------

#[inline(never)]
pub(super) fn render_modals(
    app: &mut CpuiApp,
    ui: &mut Ui<'_>,
    palette: &FluentPalette,
    composing_blocked: bool,
    progress: f32,
) {
    if let Some(edit) = app.main_view.inline_edit {
        render_inline_name_modal(app, ui, palette, edit, composing_blocked, progress);
        return;
    }
    let Some(modal) = app.main_view.modal.clone() else {
        return;
    };
    match modal {
        MainModal::BatchTarget(state) => {
            render_batch_target_modal(app, ui, palette, state, progress);
        }
        MainModal::BatchDeleteConfirm { error } => {
            render_batch_confirm_modal(app, ui, palette, &error, progress);
        }
        MainModal::DeleteCollection(state) => {
            render_delete_collection_modal(app, ui, palette, state, progress);
        }
        MainModal::CollectionIconPicker { id, name, error } => {
            render_collection_icon_picker_modal(app, ui, palette, id, &name, &error, progress);
        }
        MainModal::DeleteEntry { id, name } => {
            render_delete_item_modal(app, ui, palette, id, &name, progress);
        }
        MainModal::ConfirmSystemAction { label, .. } => {
            render_confirm_action_modal(app, ui, palette, &label, progress);
        }
        MainModal::ConfirmLinkFolder(state) => {
            render_confirm_link_modal(app, ui, palette, state, progress);
        }
        MainModal::RelocateEntry {
            id,
            message,
            relocatable,
        } => {
            render_relocate_modal(app, ui, palette, id, &message, relocatable, progress);
        }
    }
}

#[inline(never)]
fn render_inline_name_modal(
    app: &mut CpuiApp,
    ui: &mut Ui<'_>,
    palette: &FluentPalette,
    edit: InlineEdit,
    composing_blocked: bool,
    progress: f32,
) {
    let title = match edit {
        InlineEdit::RenameCollection(_) => i18n::t("修改名称", "Rename"),
        InlineEdit::NewGroup => i18n::t("新建分组", "New Group"),
        InlineEdit::NewCategory { .. } => i18n::t("新建子分类", "New Category"),
    };
    let mut commit = false;
    let mut cancel = false;

    ui_helpers::centered_modal_card_animated(ui, palette, 320.0, progress, &mut |ui| {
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
        if ime_active {
            app.main_view.composing = true;
        }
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
                .outline()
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

    if commit {
        commit_inline_name(app);
    } else if cancel {
        emit(app, UiCommand::CancelInlineName);
    }
}

#[inline(never)]
fn render_batch_target_modal(
    app: &mut CpuiApp,
    ui: &mut Ui<'_>,
    palette: &FluentPalette,
    state: BatchTargetModal,
    progress: f32,
) {
    let nodes = build_writable_category_tree(&app.collections, &state.expanded, &mut |cat_id| {
        app.settings.is_linked_category(cat_id)
    });
    let (_, hidden, _) = batch_selection_summary(app);
    let is_copy = state.action == BatchAction::Copy;
    let title = if is_copy {
        i18n::t("复制到", "Copy to")
    } else {
        i18n::t("移动到", "Move to")
    };
    let target_name = if state.destination != 0 {
        app.collection_name(state.destination).to_string()
    } else {
        i18n::t("请选择目标分类", "Select a destination category").to_string()
    };

    let mut close_modal = false;
    let mut execute = false;
    let mut clicked_node: Option<(usize, i64, bool)> = None;

    let (pad_l, pad_r, pad_t, pad_b) =
        super::dock_insets(app.main_view.dock_edge, app.main_view.dock_overhang_dip);

    let t = progress.clamp(0.0, 1.0);
    let _ = ui
        .overlay(Place::Fill)
        .pl(12.0 + pad_l)
        .pr(12.0 + pad_r)
        .pt(38.0 + pad_t)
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
                    if ui_helpers::modal_header(ui, palette, title) {
                        close_modal = true;
                    }

                    if hidden > 0 {
                        let warn = if i18n::is_en() {
                            format!("{hidden} selected outside this view")
                        } else {
                            format!("含当前视图外的 {hidden} 个已选项目")
                        };
                        ui.text(&warn).text_size(12).text_color(palette.danger);
                    }

                    clicked_node = render_category_tree_list(
                        ui,
                        palette,
                        &nodes,
                        state.destination,
                        state.cursor,
                        false,
                        i18n::t(
                            "没有可用的非只读目标分类",
                            "No writable destination categories available",
                        ),
                    );

                    // Destination readout box
                    ui_helpers::callout_box(
                        ui,
                        palette,
                        &target_name,
                        12.0,
                        false,
                        if state.destination != 0 {
                            palette.foreground
                        } else {
                            palette.muted
                        },
                        true,
                    );

                    if !state.error.is_empty() {
                        ui.text(&state.error)
                            .text_size(12)
                            .text_color(palette.danger);
                    }

                    ui.row().w_fill().justify_end().gap(8).children(|ui| {
                        if ui
                            .button(i18n::t("取消", "Cancel"))
                            .outline()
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
                            .disabled(state.destination == 0)
                            .clicked()
                        {
                            execute = true;
                        }
                    });
                });
        });

    if let Some((index, id, is_group)) = clicked_node
        && let Some(MainModal::BatchTarget(m)) = &mut app.main_view.modal
    {
        m.cursor = index;
        if is_group {
            if !m.expanded.remove(&id) {
                m.expanded.insert(id);
            }
        } else {
            m.destination = id;
            m.error.clear();
        }
    }
    if close_modal {
        app.main_view.dismiss_modal();
    } else if execute {
        execute_batch_move_or_copy(app);
    }
}

#[inline(never)]
fn render_batch_confirm_modal(
    app: &mut CpuiApp,
    ui: &mut Ui<'_>,
    palette: &FluentPalette,
    error: &str,
    progress: f32,
) {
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

    ui_helpers::centered_modal_card_animated(ui, palette, 340.0, progress, &mut |ui| {
        ui_helpers::text_styled(ui, &title, 14.0, true, palette.foreground);
        ui_helpers::text_styled(
            ui,
            i18n::t(
                "只删除启动器记录，原文件保留。删除后 8 秒内可撤销。",
                "Only launcher entries are removed; original files remain. Undo is available for 8 seconds.",
            ),
            12.0,
            false,
            palette.muted,
        );

        if hidden > 0 {
            let warn = if i18n::is_en() {
                format!("{hidden} selected outside this view")
            } else {
                format!("含当前视图外的 {hidden} 个已选项目")
            };
            ui_helpers::text_styled(ui, &warn, 12.0, false, palette.danger);
        }
        if !error.is_empty() {
            ui_helpers::text_styled(ui, error, 12.0, false, palette.danger);
        }

        let (c, ok) = ui_helpers::confirm_footer(
            ui,
            i18n::t("取消", "Cancel"),
            i18n::t("删除", "Delete"),
            true,
            true,
            true,
        );
        cancel = c;
        confirm = ok;
    });

    if cancel {
        app.main_view.dismiss_modal();
    } else if confirm {
        execute_batch_delete(app);
    }
}

#[inline(never)]
fn render_delete_collection_modal(
    app: &mut CpuiApp,
    ui: &mut Ui<'_>,
    palette: &FluentPalette,
    mut modal: DeleteCollectionModal,
    progress: f32,
) {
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

    ui_helpers::centered_modal_card_animated(ui, palette, 340.0, progress, &mut |ui| {
        ui.text(title)
            .text_size(14)
            .font_semibold()
            .text_color(palette.foreground);

        ui_helpers::callout_box(
            ui,
            palette,
            &modal.name,
            13.0,
            true,
            palette.foreground,
            true,
        );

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

        ui.row().w_fill().justify_end().gap(8).children(|ui| {
            if ui
                .button(i18n::t("取消", "Cancel"))
                .outline()
                .small()
                .clicked()
            {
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

    app.main_view.modal = Some(MainModal::DeleteCollection(modal));

    if cancel {
        app.main_view.dismiss_modal();
    } else if confirm {
        commit_delete_collection(app);
    }
}

pub(super) fn commit_delete_collection(app: &mut CpuiApp) {
    let Some(MainModal::DeleteCollection(modal)) = app.main_view.modal.clone() else {
        return;
    };
    let group_count = app
        .collections
        .iter()
        .filter(|c| c.parent_id.is_none())
        .count();
    if modal.is_group && group_count <= 1 {
        if let Some(MainModal::DeleteCollection(m)) = &mut app.main_view.modal {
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
            app.main_view.dismiss_modal();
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
            if let Some(MainModal::DeleteCollection(m)) = &mut app.main_view.modal {
                m.error = e.to_string();
            }
        }
    }
}

pub(super) fn save_collection_icon(
    app: &mut CpuiApp,
    id: i64,
    icon: Option<CollectionIcon>,
) -> Result<(), String> {
    let mut draft = app.settings.clone();
    match icon {
        Some(icon) => {
            draft.collection_icons.insert(id, icon);
        }
        None => {
            draft.collection_icons.remove(&id);
        }
    }
    app.store.save_settings(&draft).map_err(|e| e.to_string())?;
    app.settings.collection_icons = app
        .store
        .settings()
        .map(|s| s.collection_icons)
        .unwrap_or(draft.collection_icons);
    app.mark_redraw();
    Ok(())
}

fn begin_custom_collection_icon_pick(app: &mut CpuiApp, id: i64) {
    let label = i18n::t("图标与程序", "Icons & Programs").to_string();
    let started = app.run_file_dialog(
        move || {
            platform::pick_file_with_filters(
                None,
                &[(
                    label.as_str(),
                    &["png", "ico", "jpg", "jpeg", "bmp", "exe", "dll"],
                )],
            )
        },
        move |app, picked| {
            let Some(path) = picked else {
                return;
            };
            if !app.spawn_callback(
                "raptim-col-icon",
                move || {
                    icons::from_file_sized(&path, MAX_COLLECTION_ICON_EDGE)
                        .map_err(|e| e.to_string())
                },
                move |app, result| {
                    let outcome = result.and_then(|bytes| {
                        if bytes.len() > MAX_COLLECTION_ICON_PNG_BYTES {
                            return Err(i18n::t(
                                "自定义分组图标过大（最大 16 KB）",
                                "Custom collection icon is too large (max 16 KB)",
                            )
                            .into());
                        }
                        save_collection_icon(
                            app,
                            id,
                            Some(CollectionIcon::CustomPng {
                                png_base64: encode_collection_icon_png(&bytes),
                            }),
                        )
                    });
                    match outcome {
                        Ok(()) => {
                            if matches!(
                                app.main_view.modal,
                                Some(MainModal::CollectionIconPicker { id: mid, .. }) if mid == id
                            ) {
                                app.main_view.dismiss_modal();
                            }
                        }
                        Err(err) => {
                            if let Some(MainModal::CollectionIconPicker { id: mid, error, .. }) =
                                &mut app.main_view.modal
                                && *mid == id
                            {
                                *error = err;
                            } else {
                                app.status(err);
                            }
                        }
                    }
                },
            ) {
                let err = i18n::t("无法读取图标文件", "Failed to load icon file").to_string();
                if let Some(MainModal::CollectionIconPicker { id: mid, error, .. }) =
                    &mut app.main_view.modal
                    && *mid == id
                {
                    *error = err;
                } else {
                    app.status(err);
                }
            }
        },
    );
    if !started {
        let err = i18n::t(
            "请先关闭当前打开的文件对话框",
            "Close the active file dialog first",
        )
        .to_string();
        if let Some(MainModal::CollectionIconPicker { id: mid, error, .. }) =
            &mut app.main_view.modal
            && *mid == id
        {
            *error = err;
        } else {
            app.status(err);
        }
    }
}

#[inline(never)]
fn render_collection_icon_picker_modal(
    app: &mut CpuiApp,
    ui: &mut Ui<'_>,
    palette: &FluentPalette,
    id: i64,
    name: &str,
    error: &str,
    progress: f32,
) {
    let active_preset = match app.settings.collection_icons.get(&id) {
        Some(CollectionIcon::Preset { id }) => Some(id.as_str()),
        _ => None,
    };
    let has_icon = app.settings.collection_icons.contains_key(&id);
    let badge_edge = target_physical_edge(18, ui.scale_factor().max(0.5));
    let mut picked_preset: Option<&'static str> = None;
    let mut pick_custom = false;
    let mut clear_icon = false;
    let mut cancel = false;

    ui_helpers::centered_modal_card_animated(ui, palette, 320.0, progress, &mut |ui| {
        ui_helpers::text_styled(
            ui,
            i18n::t("设置图标", "Set Icon"),
            14.0,
            true,
            palette.foreground,
        );
        ui_helpers::callout_box(ui, palette, name, 12.5, true, palette.foreground, true);

        const COLS: usize = 6;
        ui.column().w_fill().gap(6).items_center().children(|ui| {
            for chunk in COLLECTION_ICON_PRESETS.chunks(COLS) {
                ui.row().gap(6).items_center().children(|ui| {
                    for &(preset_id, action, zh, en) in chunk {
                        let is_active = active_preset == Some(preset_id);
                        let bmp = app.icon_store.get_system_action_bitmap(action, badge_edge);
                        let (_, resp) = ui
                            .row()
                            .size(28, 28)
                            .center()
                            .rounded(palette.radius_md)
                            .bg(if is_active {
                                palette.selection
                            } else {
                                palette.navigation
                            })
                            .border(
                                if is_active { 1.5 } else { palette.hairline },
                                if is_active {
                                    palette.accent
                                } else {
                                    palette.subtle_stroke
                                },
                            )
                            .hover(|s| if is_active { s } else { s.bg(palette.hover) })
                            .active(|s| s.bg(palette.active))
                            .children_with_response(|ui| {
                                ui.image(&bmp).size(18.0, 18.0);
                            });
                        if resp.hovered() {
                            ui.set_cursor(CursorIcon::Pointer);
                        }
                        ui.tooltip(&resp, i18n::t(zh, en));
                        if resp.clicked() {
                            picked_preset = Some(preset_id);
                        }
                    }
                });
            }
        });

        if !error.is_empty() {
            ui_helpers::text_styled(ui, error, 12.0, false, palette.danger);
        }

        ui.row()
            .w_fill()
            .gap(6)
            .justify_between()
            .items_center()
            .children(|ui| {
                ui.row().gap(6).items_center().children(|ui| {
                    if ui
                        .button(i18n::t("自定义图标…", "Custom Icon…"))
                        .outline()
                        .small()
                        .clicked()
                    {
                        pick_custom = true;
                    }
                    if has_icon
                        && ui
                            .button(i18n::t("清除图标", "Clear Icon"))
                            .ghost()
                            .small()
                            .clicked()
                    {
                        clear_icon = true;
                    }
                });
                if ui
                    .button(i18n::t("取消", "Cancel"))
                    .outline()
                    .small()
                    .clicked()
                {
                    cancel = true;
                }
            });
    });

    if let Some(preset_id) = picked_preset {
        match save_collection_icon(
            app,
            id,
            Some(CollectionIcon::Preset {
                id: preset_id.to_string(),
            }),
        ) {
            Ok(()) => app.main_view.dismiss_modal(),
            Err(err) => {
                if let Some(MainModal::CollectionIconPicker { error, .. }) =
                    &mut app.main_view.modal
                {
                    *error = err;
                }
            }
        }
    } else if pick_custom {
        begin_custom_collection_icon_pick(app, id);
    } else if clear_icon {
        match save_collection_icon(app, id, None) {
            Ok(()) => app.main_view.dismiss_modal(),
            Err(err) => {
                if let Some(MainModal::CollectionIconPicker { error, .. }) =
                    &mut app.main_view.modal
                {
                    *error = err;
                }
            }
        }
    } else if cancel {
        app.main_view.dismiss_modal();
    }
}

#[inline(never)]
fn render_delete_item_modal(
    app: &mut CpuiApp,
    ui: &mut Ui<'_>,
    palette: &FluentPalette,
    id: i64,
    name: &str,
    progress: f32,
) {
    let mut cancel = false;
    let mut confirm = false;

    ui_helpers::centered_modal_card_animated(ui, palette, 330.0, progress, &mut |ui| {
        ui_helpers::text_styled(
            ui,
            i18n::t("删除项目？", "Delete item?"),
            14.0,
            true,
            palette.foreground,
        );
        ui_helpers::callout_box(ui, palette, name, 13.0, true, palette.foreground, true);
        ui_helpers::text_styled(
            ui,
            i18n::t(
                "仅从 Raptim 移除，原文件不会被删除。移除后 8 秒内可撤销。",
                "Only removed from Raptim; original files remain. Undo is available for 8 seconds.",
            ),
            12.0,
            false,
            palette.muted,
        );
        let (c, ok) = ui_helpers::confirm_footer(
            ui,
            i18n::t("取消", "Cancel"),
            i18n::t("删除", "Delete"),
            true,
            true,
            true,
        );
        cancel = c;
        confirm = ok;
    });

    if cancel {
        app.main_view.dismiss_modal();
    } else if confirm {
        app.main_view.dismiss_modal();
        remove_entries_with_undo(app, &[id]);
    }
}

#[inline(never)]
fn render_confirm_action_modal(
    app: &mut CpuiApp,
    ui: &mut Ui<'_>,
    palette: &FluentPalette,
    label: &str,
    progress: f32,
) {
    let mut cancel = false;
    let mut confirm = false;

    ui_helpers::centered_modal_card_animated(ui, palette, 340.0, progress, &mut |ui| {
        ui_helpers::text_styled(
            ui,
            i18n::t("执行系统操作？", "Run system action?"),
            14.0,
            true,
            palette.foreground,
        );
        ui_helpers::callout_box(ui, palette, label, 13.0, true, palette.danger, true);
        ui_helpers::text_styled(
            ui,
            i18n::t(
                "此操作会立即注销、重启或关闭计算机，请确认未保存的工作已妥善保存。",
                "This action will immediately sign out, restart, or shut down your computer.",
            ),
            12.0,
            false,
            palette.muted,
        );
        let (c, ok) = ui_helpers::confirm_footer(
            ui,
            i18n::t("取消", "Cancel"),
            i18n::t("确认执行", "Confirm"),
            true,
            true,
            true,
        );
        cancel = c;
        confirm = ok;
    });

    if cancel {
        app.main_view.dismiss_modal();
    } else if confirm {
        emit(app, UiCommand::ConfirmDestructiveAction);
    }
}

#[inline(never)]
fn render_confirm_link_modal(
    app: &mut CpuiApp,
    ui: &mut Ui<'_>,
    palette: &FluentPalette,
    modal: ConfirmLinkModal,
    progress: f32,
) {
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

    ui_helpers::centered_modal_card_animated(ui, palette, 350.0, progress, &mut |ui| {
        ui_helpers::text_styled(ui, &heading, 14.0, true, palette.foreground);
        ui_helpers::callout_box(
            ui,
            palette,
            &modal.path,
            12.0,
            false,
            palette.foreground,
            true,
        );
        ui_helpers::text_styled(ui, &body, 12.0, false, palette.muted);
        let (c, ok) = ui_helpers::confirm_footer(
            ui,
            i18n::t("取消", "Cancel"),
            i18n::t("确认关联", "Link Folder"),
            true,
            false,
            true,
        );
        cancel = c;
        confirm = ok;
    });

    if cancel {
        app.main_view.dismiss_modal();
    } else if confirm {
        app.main_view.dismiss_modal();
        apply_linked_folder_binding(app, modal.category_id, modal.path, true);
    }
}

#[inline(never)]
#[allow(clippy::too_many_arguments)]
fn render_relocate_modal(
    app: &mut CpuiApp,
    ui: &mut Ui<'_>,
    palette: &FluentPalette,
    entry_id: i64,
    message: &str,
    relocatable: bool,
    progress: f32,
) {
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

    ui_helpers::centered_modal_card_animated(ui, palette, 350.0, progress, &mut |ui| {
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
        ui.text(message).text_size(12).text_color(palette.danger);

        ui.row().w_fill().justify_end().gap(8).children(|ui| {
            if ui
                .button(i18n::t("关闭", "Dismiss"))
                .outline()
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

    if cancel {
        app.main_view.dismiss_modal();
    } else if edit {
        app.main_view.dismiss_modal();
        emit(app, UiCommand::OpenEditor(entry_id));
    } else if choose {
        begin_relocate_dialog(app, entry_id);
    }
}

// -----------------------------------------------------------------------------
// 4. 8-Second Undo Toast & 4.2-Second Status Toast
// -----------------------------------------------------------------------------

#[inline(never)]
pub(super) fn render_undo_toast(app: &mut CpuiApp, ui: &mut Ui<'_>, palette: &FluentPalette) {
    let count = app.main_view.undo_toast.count;
    let visible = count > 0
        && !app.main_view.modal_open()
        && app.main_view.inline_edit.is_none()
        && !app.tools_state.discover_open
        && !app.tools_state.conversion_open
        && !app.tools_state.import_open;
    let t = ui.animate_enter("undo_toast", visible, crate::theme::motion_overlay());
    if !visible {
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
    let mut hovered = false;

    let (pad_l, pad_r, _, pad_b) =
        super::dock_insets(app.main_view.dock_edge, app.main_view.dock_overhang_dip);
    let (win_w, _) = ui.window_size();
    let toast_w = (win_w - pad_l - pad_r - 24.0).max(120.0);

    ui.overlay(Place::Edge(Side::Bottom))
        .offset(pad_l + 12.0, -(pad_b + bottom_offset) + (1.0 - t) * 8.0)
        .children(|ui| {
            let (_, resp) = ui
                .row()
                .w(toast_w)
                .min_h(40)
                .px(10)
                .py(6)
                .gap(8)
                .items_center()
                .bg(palette.elevated)
                .border(1.0, palette.elevated_stroke)
                .rounded(palette.radius_lg)
                .shadow_md()
                .opacity(t)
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
                    if toast_close_button(ui, palette, close_tip).clicked() {
                        do_dismiss = true;
                    }
                });
            hovered = resp.hovered();
        });

    app.main_view.undo_toast.hovered = hovered;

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

#[inline(never)]
pub(super) fn render_status_toast(app: &mut CpuiApp, ui: &mut Ui<'_>, palette: &FluentPalette) {
    let visible = !app.main_view.status.is_empty();
    let t = ui.animate_enter("status_toast", visible, crate::theme::motion_overlay());
    if !visible {
        return;
    }
    let undo_visible = app.main_view.undo_toast.count > 0
        && !app.main_view.blocks_background()
        && !app.tools_state.discover_open
        && !app.tools_state.conversion_open;
    let bottom_offset = if app.main_view.batch_mode && undo_visible {
        104.0
    } else if app.main_view.batch_mode || undo_visible {
        56.0
    } else {
        10.0
    };

    let mut dismiss = false;
    let mut hovered = false;
    let (pad_l, pad_r, _, pad_b) =
        super::dock_insets(app.main_view.dock_edge, app.main_view.dock_overhang_dip);
    let (win_w, _) = ui.window_size();
    let toast_w = (win_w - pad_l - pad_r - 20.0).max(120.0);

    ui.overlay(Place::Edge(Side::Bottom))
        .offset(pad_l + 10.0, -(pad_b + bottom_offset) + (1.0 - t) * 8.0)
        .children(|ui| {
            let (_, resp) = ui
                .row()
                .w(toast_w)
                .min_h(32)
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
                .children_with_response(|ui| {
                    ui.row().w(3).h(14).rounded(1.5).bg(palette.accent);
                    ui.text(&app.main_view.status)
                        .text_size(12)
                        .w(Sizing::FILL)
                        .text_color(palette.foreground)
                        .line_clamp(2);
                    let close_tip = i18n::t("关闭提示", "Dismiss");
                    if toast_close_button(ui, palette, close_tip).clicked() {
                        dismiss = true;
                    }
                });
            hovered = resp.hovered();
        });

    app.main_view.status_toast.hovered = hovered;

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

pub(super) fn render_external_drop(app: &CpuiApp, ui: &mut Ui<'_>, palette: &FluentPalette) {
    let view = &app.main_view;
    let (marker, color, icon, action, name) =
        if let Some((entry, rect)) = super::external_program(app) {
            (
                Some(rect),
                ui.theme().success.mix(palette.foreground, 0.18),
                IconName::ExternalLink,
                i18n::t("打开方式", "Open with"),
                entry.name.as_str(),
            )
        } else {
            let id = super::external_drop_category(app);
            let (color, icon, action) = if app.settings.is_linked_category(id) {
                (
                    palette.danger,
                    IconName::Alert,
                    i18n::t("只读分类", "Read-only"),
                )
            } else {
                (
                    palette.accent,
                    IconName::PlusCircle,
                    i18n::t("松开添加到", "Add to"),
                )
            };
            (
                view.drop_category_rect(id),
                color,
                icon,
                action,
                app.collection_name(id),
            )
        };

    // Hit rectangles are window-relative. These markers live inside the dock insets.
    let (left, right, top, bottom) = super::dock_insets(view.dock_edge, view.dock_overhang_dip);
    if let Some(rect) = marker {
        ui.row()
            .absolute()
            .left(rect.x - left)
            .top(rect.y - top)
            .w(rect.w)
            .h(rect.h)
            .bg(color.alpha(0.07))
            .border(2.0, color)
            .rounded(palette.radius_md);
    }

    let (width, height) = ui.window_size();
    let hint_top = height - bottom - 56.0;
    let near_bottom =
        view.external_pos.1 > hint_top || marker.is_some_and(|r| r.bottom() > hint_top);
    let bottom_busy = view.batch_mode || !view.status.is_empty() || view.undo_toast.count > 0;
    let hint = ui.row().absolute().left(12).right(12).justify_center();
    let hint = if near_bottom || bottom_busy {
        hint.top(10)
    } else {
        hint.bottom(14)
    };
    hint.children(|ui| {
        ui.row()
            .max_w(width - left - right - 24.0)
            .px(12)
            .py(6)
            .gap(6)
            .items_center()
            .bg(palette.elevated)
            .border(1.0, color)
            .rounded(palette.radius_md)
            .shadow_sm()
            .children(|ui| {
                ui.icon(icon).size(15).text_color(color);
                ui.text(format_args!("{action} {name}"))
                    .text_size(12)
                    .font_semibold()
                    .text_color(palette.foreground)
                    .truncate();
            });
    });
}
