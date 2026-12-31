//! MainWindow chrome: Fluent titlebar, horizontal group tab bar, left category rail,
//! and full M3 native Fluent context-menu routing.

use super::{
    ConfirmLinkModal, DragPayload, DropAction, MainModal, MainModalKind, NavFocus,
    begin_relocate_dialog, close_search_and_restore, emit, exit_batch_mode,
    input::try_enter_batch_mode, open_delete_collection_modal, open_inline_new, open_inline_rename,
    open_search, preview_entry_drop, remove_entries_with_undo, restart_search,
    selectable_ids_for_view,
};
use crate::shell;
use crate::state::{CpuiApp, EntryAction, LinkedFolderOp, UiCommand, ViewChange};
use crate::theme::FluentPalette;
use crate::ui_helpers::{self, transparent};
use cpui::{Align, CursorIcon, FontWeight, IconName, Scrollbar, Sizing, Ui};
use raptim_core::{
    i18n,
    icons::target_physical_edge,
    menus::{self, MenuCommand, MenuContext, MenuDestination, MenuEntry, MenuKind, MenuNode},
    paths, platform,
    policy::ShowSource,
    session::{SearchScope, nav_collection_drop_mode},
};
use std::time::{Duration, Instant};

const SPRING_LOAD_MS: u64 = 350;

fn movement(ids: &[i64], id: i64) -> (bool, bool) {
    match ids.iter().position(|other| *other == id) {
        Some(index) => (index > 0, index + 1 < ids.len()),
        None => (false, false),
    }
}

pub(super) const TITLEBAR_H: f32 = 38.0;
pub(super) const WIDE_SEARCH_MIN_W: f32 = 520.0;

/// Returns `(bar_width, left_drag_width, right_drag_width)` for the centered wide-window
/// titlebar search bar (`titlebar_w >= 520 DIP`), or `None` on narrow windows (which keep
/// the compact magnifying-glass button on the left).
pub(super) fn wide_search_bar_layout(titlebar_w: f32) -> Option<(f32, f32, f32)> {
    if !titlebar_w.is_finite() || titlebar_w < WIDE_SEARCH_MIN_W {
        return None;
    }
    const LEFT_PAD_W: f32 = 8.0;
    const RIGHT_CLUSTER_W: f32 = 124.0; // 4*28 + 3*2 + pr(6)
    const MIN_LEFT_DRAG: f32 = 40.0;
    const MIN_RIGHT_DRAG: f32 = 24.0;

    let desired = (titlebar_w * 0.52).clamp(260.0, 540.0);
    let inner_free = (titlebar_w - LEFT_PAD_W - RIGHT_CLUSTER_W).max(0.0);
    let max_total = (inner_free - MIN_LEFT_DRAG - MIN_RIGHT_DRAG).max(0.0);
    let bar_w = desired.min(max_total);
    if bar_w < 240.0 {
        return None;
    }

    let ideal_left_edge = (titlebar_w - bar_w) * 0.5;
    let max_left_edge = titlebar_w - RIGHT_CLUSTER_W - MIN_RIGHT_DRAG - bar_w;
    let left_edge = ideal_left_edge
        .min(max_left_edge)
        .max(LEFT_PAD_W + MIN_LEFT_DRAG);
    let left_drag = (left_edge - LEFT_PAD_W).max(0.0);
    let right_drag = (titlebar_w - RIGHT_CLUSTER_W - left_edge - bar_w).max(0.0);
    Some((bar_w, left_drag, right_drag))
}

#[allow(clippy::too_many_arguments)]
fn render_active_search_controls(
    app: &mut CpuiApp,
    ui: &mut Ui<'_>,
    palette: &FluentPalette,
    composing_blocked: bool,
    waterfall: bool,
    next_scope: &mut Option<SearchScope>,
    query_changed: &mut bool,
    submitted: &mut bool,
    clear_or_close_search: &mut bool,
) {
    let placeholder = i18n::t("搜索项目", "Search items");
    let search_disabled = app.main_view.modal_kind() == Some(MainModalKind::BatchDeleteConfirm);
    let input_resp = ui
        .text_input(&mut app.main_view.search_query)
        .icon(IconName::Search)
        .placeholder(placeholder)
        .autofocus()
        .w_fill()
        .disabled(search_disabled)
        .aria_label(i18n::t("搜索已收录项目", "Search saved items"))
        .response();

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
        *query_changed = true;
    }
    if input_resp.submitted() && !composing_blocked && !input_ime_active {
        *submitted = true;
    }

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
        .w(96)
        .aria_label(i18n::t("搜索范围", "Search scope"))
        .response();
    if sel_resp.focused() {
        app.main_view.non_grid_focused = true;
    }
    if sel_resp.changed() {
        *next_scope = Some(scope_val);
    }

    let clear_tip = if app.main_view.search_query.is_empty() {
        i18n::t("关闭搜索", "Close search")
    } else {
        i18n::t("清空搜索", "Clear search")
    };
    let clear_resp =
        ui_helpers::chrome_icon_button(ui, palette, IconName::Close, clear_tip, false, false, true);
    if clear_resp.focused() {
        app.main_view.non_grid_focused = true;
    }
    if clear_resp.clicked() {
        *clear_or_close_search = true;
    }
}

/// Renders the seamless custom Fluent titlebar (38px, `palette.canvas`, no app logo/title text,
/// no bottom divider). Uses a compact search icon button on narrow windows (`< 520 DIP`) and a
/// centered crisp Fluent search bar on wide windows (`>= 520 DIP`), keeping `+` and `Pin` anchored
/// on wide windows when search expands.
#[inline(never)]
pub(super) fn render_titlebar(
    app: &mut CpuiApp,
    ui: &mut Ui<'_>,
    palette: &FluentPalette,
    surface_w: f32,
    composing_blocked: bool,
) {
    let search_open = app.main_view.search_open;
    let waterfall = app.settings.hide_category_rail;
    let batch_mode = app.main_view.batch_mode;
    let titlebar_w = if surface_w > 0.0 {
        surface_w
    } else {
        ui.available_width()
    };
    let wide_layout = wide_search_bar_layout(titlebar_w);
    let show_add_pin = wide_layout.is_some() || !search_open;

    let mut next_scope: Option<SearchScope> = None;
    let mut query_changed = false;
    let mut submitted = false;
    let mut clear_or_close_search = false;
    let mut dismiss_search_clicked = false;
    let mut open_search_clicked = false;
    let mut open_add_clicked = false;
    let mut toggle_pin_clicked = false;
    let mut open_more_clicked = false;
    let mut close_window_clicked = false;

    ui.row()
        .w_fill()
        .h(TITLEBAR_H)
        .pl(8)
        .pr(6)
        .pt(5)
        .pb(5)
        .gap(0)
        .items_center()
        .bg(palette.navigation)
        .children(|ui| {
            let search_tip = i18n::t("搜索 · Ctrl+F", "Search · Ctrl+F");
            let idle_preedit = (app.settings.type_to_search
                && !search_open
                && !batch_mode
                && !app.main_view.more_open
                && !app.main_view.modal_open()
                && !app.tools_state.any_open()
                && app.main_view.inline_edit.is_none()
                && !ui.input().preedit.is_empty())
            .then(|| ui.input().preedit.clone());
            if let Some((bar_w, left_drag, _)) = wide_layout {
                let (_, left_resp) = ui.row().w(left_drag).h(28).children_with_response(|_| {});
                if search_open {
                    ui.row()
                        .w(bar_w)
                        .h(28)
                        .gap(4)
                        .items_center()
                        .children(|ui| {
                            render_active_search_controls(
                                app,
                                ui,
                                palette,
                                composing_blocked,
                                waterfall,
                                &mut next_scope,
                                &mut query_changed,
                                &mut submitted,
                                &mut clear_or_close_search,
                            );
                        });
                } else {
                    let search_resp = if let Some(preedit) = &idle_preedit {
                        let (_, resp) = ui
                            .row()
                            .w(bar_w)
                            .h(28)
                            .px(10)
                            .gap(7)
                            .items_center()
                            .bg(if palette.dark {
                                palette.elevated
                            } else {
                                palette.control_bg
                            })
                            .border(palette.hairline, palette.accent)
                            .rounded(palette.radius_md)
                            .children_with_response(|ui| {
                                ui.icon(IconName::Search)
                                    .size(13.5)
                                    .text_color(palette.accent);
                                ui_helpers::text_truncate(
                                    ui,
                                    preedit,
                                    12.5,
                                    false,
                                    palette.foreground,
                                );
                            });
                        resp
                    } else {
                        ui_helpers::titlebar_search_pill(
                            ui,
                            palette,
                            bar_w,
                            i18n::t("搜索项目", "Search items"),
                            search_tip,
                        )
                    };
                    app.main_view.passive_ime_anchor = Some(search_resp.rect());
                    if search_resp.focused() {
                        app.main_view.non_grid_focused = true;
                    }
                    if search_resp.clicked() {
                        open_search_clicked = true;
                    }
                }
                let (_, right_resp) = ui
                    .row()
                    .w(Sizing::FILL)
                    .h(28)
                    .children_with_response(|_| {});
                if search_open {
                    app.main_view.titlebar_pressed = false;
                    if left_resp.clicked() || right_resp.clicked() {
                        dismiss_search_clicked = true;
                    }
                } else {
                    let any_drag_pressed = left_resp.pressed() || right_resp.pressed();
                    if any_drag_pressed && !app.main_view.titlebar_pressed {
                        app.main_view.titlebar_pressed = true;
                        emit(app, UiCommand::StartTitleDrag);
                    } else if !any_drag_pressed {
                        app.main_view.titlebar_pressed = false;
                    }
                    if left_resp.secondary_clicked() || right_resp.secondary_clicked() {
                        open_more_clicked = true;
                    }
                }
            } else if search_open {
                app.main_view.titlebar_pressed = false;
                ui.row()
                    .w(Sizing::FILL)
                    .h(28)
                    .gap(4)
                    .items_center()
                    .children(|ui| {
                        render_active_search_controls(
                            app,
                            ui,
                            palette,
                            composing_blocked,
                            waterfall,
                            &mut next_scope,
                            &mut query_changed,
                            &mut submitted,
                            &mut clear_or_close_search,
                        );
                    });
                ui.row().w(4);
            } else {
                let search_resp = ui_helpers::chrome_icon_button(
                    ui,
                    palette,
                    IconName::Search,
                    search_tip,
                    idle_preedit.is_some(),
                    false,
                    true,
                );
                let sr = search_resp.rect();
                if sr.w > 0.0 && sr.h > 0.0 {
                    app.main_view.passive_ime_anchor =
                        Some(cpui::Rect::new(sr.right() + 6.0, sr.y + 4.0, 2.0, 20.0));
                }
                if search_resp.focused() {
                    app.main_view.non_grid_focused = true;
                }
                if search_resp.clicked() {
                    open_search_clicked = true;
                }

                // Draggable blank spacer (`begin_launcher_drag` w/ DRAG_THRESHOLD_DIP)
                let (_, drag_resp) = ui
                    .row()
                    .w(Sizing::FILL)
                    .h(28)
                    .pl(6)
                    .pr(4)
                    .items_center()
                    .children_with_response(|ui| {
                        if let Some(preedit) = &idle_preedit {
                            ui.row()
                                .w_fill()
                                .h(26)
                                .px(8)
                                .gap(5)
                                .items_center()
                                .bg(if palette.dark {
                                    palette.elevated
                                } else {
                                    palette.control_bg
                                })
                                .border(palette.hairline, palette.accent)
                                .rounded(palette.radius_md)
                                .children(|ui| {
                                    ui_helpers::text_truncate(
                                        ui,
                                        preedit,
                                        12.5,
                                        false,
                                        palette.foreground,
                                    );
                                });
                        }
                    });
                if drag_resp.pressed() && !app.main_view.titlebar_pressed {
                    app.main_view.titlebar_pressed = true;
                    emit(app, UiCommand::StartTitleDrag);
                } else if !drag_resp.pressed() {
                    app.main_view.titlebar_pressed = false;
                }
                if drag_resp.secondary_clicked() {
                    open_more_clicked = true;
                }
            }

            ui.row().gap(2).items_center().children(|ui| {
                if show_add_pin {
                    // Add (+) button
                    let add_tip = i18n::t("添加项目 · Ctrl+N", "Add Item · Ctrl+N");
                    let add_resp = ui_helpers::chrome_icon_button(
                        ui,
                        palette,
                        IconName::Plus,
                        add_tip,
                        false,
                        false,
                        true,
                    );
                    if add_resp.focused() {
                        app.main_view.non_grid_focused = true;
                    }
                    if add_resp.clicked() {
                        open_add_clicked = true;
                    }

                    // Pin toggle (always `IconName::Pin`, borderless checked style)
                    let pin_base = if app.main_view.pinned {
                        i18n::t("取消固定", "Unpin Window")
                    } else {
                        i18n::t("临时固定（暂停自动隐藏）", "Pin Window (Pause Auto-Hide)")
                    };
                    let pin_tip = if app.settings.pin_shortcut_enabled
                        && !app.settings.pin_shortcut.trim().is_empty()
                    {
                        format!("{pin_base} · {}", app.settings.pin_shortcut.trim())
                    } else {
                        pin_base.to_string()
                    };
                    let pin_resp = ui_helpers::chrome_icon_button(
                        ui,
                        palette,
                        IconName::Pin,
                        &pin_tip,
                        app.main_view.pinned,
                        false,
                        true,
                    );
                    if pin_resp.focused() {
                        app.main_view.non_grid_focused = true;
                    }
                    if pin_resp.clicked() {
                        toggle_pin_clicked = true;
                    }
                }

                // More button -> native Win32 Fluent menu (kind = 0)
                let more_tip = i18n::t("更多", "More");
                let more_resp = ui_helpers::chrome_icon_button(
                    ui,
                    palette,
                    IconName::More,
                    more_tip,
                    app.main_view.more_open,
                    false,
                    true,
                );
                if more_resp.focused() {
                    app.main_view.non_grid_focused = true;
                }
                if more_resp.clicked() {
                    open_more_clicked = true;
                }

                // Close button (hides main window to tray; red hover)
                let close_tip = i18n::t("隐藏到托盘", "Hide to Tray");
                let close_resp = ui_helpers::chrome_icon_button(
                    ui,
                    palette,
                    IconName::Close,
                    close_tip,
                    false,
                    true,
                    true,
                );
                if close_resp.focused() {
                    app.main_view.non_grid_focused = true;
                }
                if close_resp.clicked() {
                    close_window_clicked = true;
                }
            });
        });

    // Apply deferred titlebar & inline-search actions
    if dismiss_search_clicked {
        close_search_and_restore(app);
        ui.clear_focus();
        return;
    }
    if open_search_clicked {
        open_search(app, None);
    }
    if clear_or_close_search {
        if app.main_view.search_query.is_empty() || app.main_view.search_from_typing {
            close_search_and_restore(app);
            ui.clear_focus();
        } else {
            app.main_view.search_query.clear();
            restart_search(app);
            app.main_view.focus_search_next = true;
        }
    }
    if let Some(scope) = next_scope {
        app.main_view.search_from_typing = false;
        app.main_view.search_scope = scope;
        restart_search(app);
        app.main_view.focus_search_next = true;
        emit(app, UiCommand::SetSearchScope(scope));
    } else if query_changed {
        if app.main_view.search_from_typing
            && app.main_view.search_query.trim().is_empty()
            && !composing_blocked
            && !app.main_view.composing
        {
            close_search_and_restore(app);
            ui.clear_focus();
        } else {
            restart_search(app);
        }
    }
    let launch_id = app.main_view.selected_id;
    if submitted && launch_id != 0 && app.search_results.contains(&launch_id) {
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
    if open_add_clicked {
        ui.clear_focus();
        emit(app, UiCommand::OpenEditor(0));
    }
    if toggle_pin_clicked {
        ui.clear_focus();
        emit(app, UiCommand::TogglePin);
    }
    if open_more_clicked {
        ui.clear_focus();
        open_context_menu(app, MenuKind::More, 0);
    }
    if close_window_clicked {
        ui.clear_focus();
        emit(app, UiCommand::RequestHideMain);
    }
}

const SLIM_SB_GUTTER: f32 = 6.0;
const SLIM_SB_PAD: f32 = 2.0;
const SLIM_SB_MIN_THUMB: f32 = 24.0;
const SLIM_SB_LINGER: Duration = Duration::from_millis(500);

struct SlimScrollbar<'a> {
    key: &'static str,
    horizontal: bool,
    scroll_resp: &'a cpui::Response,
    container_hovered: bool,
    disabled: bool,
    allow_wheel: bool,
    drag_grab: &'a mut Option<f32>,
    last_offset: &'a mut f32,
    palette: &'a FluentPalette,
}

/// Renders a dedicated 6 DIP scrollbar strictly outside a navigation scroll viewport so the thumb
/// and its hit strip never overlap tab/category labels or steal pointer clicks.
fn render_slim_scrollbar(ui: &mut Ui<'_>, args: SlimScrollbar<'_>) -> bool {
    let metrics = ui.scroll_metrics(args.scroll_resp);
    let max_offset = metrics.map_or(0.0, |m| m.max_offset());
    let overflows = max_offset > 0.5;
    if !overflows || args.disabled {
        *args.drag_grab = None;
    }

    let mut interacted = false;
    ui.key(args.key, |ui| {
        if !overflows {
            if args.horizontal {
                ui.row().w_fill().h(SLIM_SB_GUTTER);
            } else {
                ui.column().w(SLIM_SB_GUTTER).h_fill();
            }
            return;
        }
        let Some(m) = metrics else {
            return;
        };

        let sr = args.scroll_resp.rect();
        let fallback_rect = if args.horizontal {
            cpui::Rect::new(sr.x, sr.bottom(), sr.w, SLIM_SB_GUTTER)
        } else {
            cpui::Rect::new(sr.right(), sr.y, SLIM_SB_GUTTER, sr.h)
        };
        let saved_rect: cpui::Rect = ui.local(("sb_rect", args.key), cpui::Rect::default);
        let rect = if saved_rect.w > 0.0 && saved_rect.h > 0.0 {
            saved_rect
        } else {
            fallback_rect
        };

        let track_len = if args.horizontal { rect.w } else { rect.h };
        let usable = (track_len - 2.0 * SLIM_SB_PAD).max(0.0);
        let thumb_len = if usable > 0.0 && m.extent > 0.0 {
            ((m.viewport / m.extent) * usable).clamp(SLIM_SB_MIN_THUMB.min(usable), usable)
        } else {
            0.0
        };
        let travel = (usable - thumb_len).max(0.0);

        let pointer = ui.pointer();
        let over_track = !args.disabled && pointer.is_some_and(|(px, py)| rect.contains(px, py));
        let mut current_offset = m.offset;

        if let Some(grab) = *args.drag_grab {
            if !ui.input().down || ui.input().cancel {
                *args.drag_grab = None;
            } else if let Some((px, py)) = pointer
                && travel > 0.0
            {
                let coord = if args.horizontal {
                    px - rect.x - SLIM_SB_PAD
                } else {
                    py - rect.y - SLIM_SB_PAD
                };
                let t = ((coord - grab) / travel).clamp(0.0, 1.0);
                let next = t * max_offset;
                ui.set_scroll_offset(args.scroll_resp, next);
                *args.last_offset = next;
                current_offset = next;
                interacted = true;
            }
        } else if over_track
            && ui.input().pressed
            && let Some((px, py)) = pointer
            && travel > 0.0
        {
            let coord = if args.horizontal {
                px - rect.x - SLIM_SB_PAD
            } else {
                py - rect.y - SLIM_SB_PAD
            };
            let cur_start = m.progress() * travel;
            if coord >= cur_start && coord <= cur_start + thumb_len {
                *args.drag_grab = Some(coord - cur_start);
            } else {
                let grab = thumb_len * 0.5;
                *args.drag_grab = Some(grab);
                let t = ((coord - grab) / travel).clamp(0.0, 1.0);
                let next = t * max_offset;
                ui.set_scroll_offset(args.scroll_resp, next);
                *args.last_offset = next;
                current_offset = next;
                interacted = true;
            }
        } else if over_track
            && args.allow_wheel
            && (ui.input().scroll != 0.0 || ui.input().scroll_x != 0.0)
        {
            let delta = if args.horizontal {
                if ui.input().scroll_x != 0.0 {
                    ui.input().scroll_x
                } else {
                    ui.input().scroll
                }
            } else {
                ui.input().scroll
            };
            let next = (m.offset + delta).clamp(0.0, max_offset);
            ui.set_scroll_offset(args.scroll_resp, next);
            *args.last_offset = next;
            current_offset = next;
            interacted = true;
        }

        let now = ui.input().time.unwrap_or_else(Instant::now);
        let moved_at = ui.local_mut(
            ("sb_moved", args.key),
            || (current_offset, None::<Instant>),
            |state| {
                if (current_offset - state.0).abs() > 0.5 {
                    state.0 = current_offset;
                    state.1 = Some(now);
                }
                state.1
            },
        );
        let emphasized = over_track || args.drag_grab.is_some();
        let wanted = !args.disabled && (args.container_hovered || emphasized);
        let lingers = !args.disabled
            && moved_at.is_some_and(|at| now.saturating_duration_since(at) < SLIM_SB_LINGER);
        if lingers
            && !wanted
            && let Some(at) = moved_at
        {
            ui.request_repaint_after(
                SLIM_SB_LINGER.saturating_sub(now.saturating_duration_since(at)),
            );
        }
        let shown = wanted || lingers;
        let vis_t = ui.animate("vis", if shown { 1.0 } else { 0.0 });
        let emp_t = ui.animate("emp", if emphasized { 1.0 } else { 0.0 });
        let thickness = 3.5 + 1.5 * emp_t;
        let alpha = (0.34 + 0.20 * emp_t) * vis_t;
        let inset = (SLIM_SB_GUTTER - thickness) * 0.5;
        let start = SLIM_SB_PAD + (current_offset / max_offset).clamp(0.0, 1.0) * travel;
        let thumb_color = args.palette.foreground.alpha(alpha);

        let track = if args.horizontal {
            ui.stack().w_fill().h(SLIM_SB_GUTTER)
        } else {
            ui.stack().w(SLIM_SB_GUTTER).h_fill()
        };
        let (_, track_resp) = track.children_with_response(|ui| {
            if thumb_len > 0.0 && alpha > 0.004 {
                if args.horizontal {
                    ui.row()
                        .absolute()
                        .left(start)
                        .top(inset)
                        .w(thumb_len)
                        .h(thickness)
                        .rounded(thickness * 0.5)
                        .bg(thumb_color);
                } else {
                    ui.column()
                        .absolute()
                        .left(inset)
                        .top(start)
                        .w(thickness)
                        .h(thumb_len)
                        .rounded(thickness * 0.5)
                        .bg(thumb_color);
                }
            }
        });
        let measured = track_resp.rect();
        if measured.w > 0.0 && measured.h > 0.0 {
            ui.local_mut(("sb_rect", args.key), cpui::Rect::default, |r| {
                *r = measured
            });
        }
    });
    interacted
}

/// Returns the left category rail width in DIP: `92` when any category in the active group
/// has a custom icon assigned, else `76`.
pub(crate) fn category_rail_width(app: &CpuiApp) -> f32 {
    let any_has_icon = app.collections.iter().any(|c| {
        c.parent_id == Some(app.group) && app.settings.collection_icons.contains_key(&c.id)
    });
    if any_has_icon { 92.0 } else { 76.0 }
}

/// Renders the horizontal scrollable Group Tab Bar + `+` new group button.
#[inline(never)]
pub(super) fn render_group_tabs(app: &mut CpuiApp, ui: &mut Ui<'_>, palette: &FluentPalette) {
    let col_icon_edge = target_physical_edge(14, ui.scale_factor().max(0.5));
    let groups: Vec<(i64, String)> = app
        .collections
        .iter()
        .filter(|c| c.parent_id.is_none())
        .map(|c| (c.id, c.name.clone()))
        .collect();

    let interacting = app.main_view.modal_open()
        || app.main_view.inline_edit.is_some()
        || app.tools_state.any_open();
    let dragging_active = app.main_view.drag.active.is_some();
    let pointer = ui.pointer();
    let now = Instant::now();

    let mut pending_select: Option<i64> = None;
    let mut pending_menu: Option<i64> = None;
    let mut pending_drag_press: Option<(DragPayload, cpui::Rect)> = None;
    let mut active_tab_resp: Option<cpui::Response> = None;
    let mut hovered_tab_for_switch: Option<i64> = None;
    let mut hovered_spring_group: Option<i64> = None;

    ui.column().w_fill().children(|ui| {
        let mut group_strip_bg_id: Option<cpui::Id> = None;
        let ((scroll_resp, slim_interacted), bar_resp) = ui
            .row()
            .w_fill()
            .h(34)
            .pl(6)
            .pr(6)
            .gap(4)
            .items_start()
            .bg(palette.navigation)
            .children_with_response(|ui| {
                let (scroll_resp, slim_interacted) =
                    ui.column().w(Sizing::FILL).h(34).gap(0).children(|ui| {
                        let (_, scroll_resp) = ui
                            .scroll()
                            .flex_row()
                            .w_fill()
                            .h(28)
                            .gap(0)
                            .items_center()
                            .scrollbar(Scrollbar::Never)
                            .children_with_response(|ui| {
                                let dragging_group = matches!(
                                    app.main_view.drag.active,
                                    Some(DragPayload::Collection { is_group: true, .. })
                                );
                                let strip_rect = app.main_view.group_strip_rect;
                                let active_rect =
                                    app.main_view.group_rects.get(&app.group).copied();
                                let has_slider = !dragging_group
                                    && strip_rect.w > 0.0
                                    && active_rect.is_some_and(|r| r.w > 0.0);
                                let (_, strip_resp) =
                                    ui.stack().h(28).children_with_response(|ui| {
                                        ui.key("grp_slider", |ui| {
                                            if has_slider && let Some(ar) = active_rect {
                                                let rel_x = (((ar.x - strip_rect.x).max(0.0))
                                                    * 2.0)
                                                    .round()
                                                    * 0.5;
                                                let rel_w = (ar.w * 2.0).round() * 0.5;
                                                if app.main_view.group_slider_snap
                                                    || app.main_view.group_slider_count
                                                        != groups.len()
                                                {
                                                    ui.snap_length("grp_x", rel_x);
                                                    ui.snap_length("grp_w", rel_w);
                                                    app.main_view.group_slider_snap = false;
                                                }
                                                let slide = crate::theme::motion_nav_slide();
                                                let sx =
                                                    ui.animate_length_with("grp_x", rel_x, slide);
                                                let sw =
                                                    ui.animate_length_with("grp_w", rel_w, slide);
                                                let bar_w = (sw - 20.0).clamp(14.0, 28.0);
                                                ui.stack()
                                                    .absolute()
                                                    .left(sx)
                                                    .top(0)
                                                    .w(sw)
                                                    .h(28)
                                                    .rounded(palette.radius_md)
                                                    .bg(palette.nav_active_bg)
                                                    .border(
                                                        palette.hairline,
                                                        palette.nav_active_border,
                                                    )
                                                    .children(|ui| {
                                                        ui.row()
                                                            .absolute()
                                                            .left((sw - bar_w) * 0.5)
                                                            .bottom(1)
                                                            .w(bar_w)
                                                            .h(2.5)
                                                            .rounded(1.5)
                                                            .bg(palette.accent);
                                                    });
                                            }
                                        });
                                        ui.key("grp_tabs_row", |ui| {
                                            ui.row().h(28).gap(4).items_center().children(|ui| {
                                                for (id, name) in &groups {
                                                    let id = *id;
                                                    let active = id == app.group;

                                                    // Check if current active drag targets this group tab
                                                    let mut drop_mode = 0i32;
                                                    let mut insert_after = false;
                                                    let mut entry_clash = false;

                                                    ui.key(("group", id), |ui| {
                                        // Peek drop state based on previous frame's rect if pointer is inside
                                        let tab_id_key = ("group_rect", id);
                                        let prev_rect: cpui::Rect =
                                            ui.local(tab_id_key, cpui::Rect::default);
                                        let pointer_over = pointer
                                            .is_some_and(|(px, py)| prev_rect.contains(px, py));

                                        if pointer_over
                                            && let Some(payload) = app.main_view.drag.active.clone()
                                        {
                                            match payload {
                                                DragPayload::Collection { id: src_id, .. } => {
                                                    drop_mode = nav_collection_drop_mode(
                                                        &app.collections,
                                                        src_id,
                                                        id,
                                                    );
                                                    if let Some((px, _)) = pointer {
                                                        insert_after =
                                                            px > prev_rect.x + prev_rect.w * 0.5;
                                                    }
                                                    if drop_mode == 1 {
                                                        app.main_view.drag.drop_action =
                                                            Some(DropAction::ReorderCollection {
                                                                target_id: id,
                                                                after: insert_after,
                                                            });
                                                        app.main_view.drag.drop_clash = false;
                                                        app.main_view.drag.drop_hint.clear();
                                                    } else if drop_mode == 3 {
                                                        app.main_view.drag.drop_action =
                                                            Some(DropAction::MoveCategoryToGroup {
                                                                group_id: id,
                                                            });
                                                        app.main_view.drag.drop_clash = false;
                                                        app.main_view.drag.drop_hint = format!(
                                                            "{} · {name}",
                                                            i18n::t("移动到分组", "Move to group")
                                                        );
                                                    }
                                                }
                                                DragPayload::Entry {
                                                    id: entry_id,
                                                    source_category,
                                                    ..
                                                } => {
                                                    let dest_cat = app.category_for(id);
                                                    let copy = app.main_view.drag.copy_mode;
                                                    let (valid, clash, hint) = preview_entry_drop(
                                                        app,
                                                        entry_id,
                                                        source_category,
                                                        dest_cat,
                                                        copy,
                                                    );
                                                    entry_clash = clash;
                                                    app.main_view.drag.drop_clash = clash;
                                                    app.main_view.drag.drop_hint = hint;
                                                    if valid {
                                                        drop_mode = 2;
                                                        app.main_view.drag.drop_action =
                                                            Some(DropAction::CategoryEnd {
                                                                dest_cat,
                                                            });
                                                        if !active {
                                                            hovered_spring_group = Some(id);
                                                        }
                                                    }
                                                }
                                            }
                                        }

                                        let highlight_drop = drop_mode >= 2;
                                        let bg_color = if highlight_drop {
                                            palette.selection
                                        } else if active && !has_slider {
                                            palette.nav_active_bg
                                        } else {
                                            transparent()
                                        };
                                        let border_color =
                                            if entry_clash && pointer_over && dragging_active {
                                                palette.danger
                                            } else if highlight_drop {
                                                palette.accent
                                            } else if active && !has_slider {
                                                palette.nav_active_border
                                            } else {
                                                transparent()
                                            };
                                        let border_w = if highlight_drop
                                            || (entry_clash && pointer_over && dragging_active)
                                        {
                                            1.0
                                        } else if active && !has_slider {
                                            palette.hairline
                                        } else {
                                            0.0
                                        };

                                        let (_, resp) = ui
                                            .stack()
                                            .min_w(52)
                                            .h(28)
                                            .center()
                                            .rounded(palette.radius_md)
                                            .bg(bg_color)
                                            .border(border_w, border_color)
                                            .hover(|s| {
                                                if active || highlight_drop {
                                                    s
                                                } else {
                                                    s.bg(palette.hover)
                                                }
                                            })
                                            .active(|s| s.bg(palette.active))
                                            .children_with_response(|ui| {
                                                ui.row()
                                                    .min_w(52)
                                                    .h(28)
                                                    .px(10)
                                                    .gap(5)
                                                    .items_center()
                                                    .justify_center()
                                                    .children(|ui| {
                                                        if let Some(bmp) = app
                                                            .settings
                                                            .collection_icons
                                                            .get(&id)
                                                            .and_then(|icon| {
                                                                app.icon_store
                                                                    .get_collection_icon_bitmap(
                                                                        icon,
                                                                        col_icon_edge,
                                                                    )
                                                            })
                                                        {
                                                            ui.image(&bmp).size(14.0, 14.0);
                                                        }
                                                        ui.text(name)
                                                            .text_size(13)
                                                            .text_color(if highlight_drop {
                                                                palette.accent
                                                            } else if active {
                                                                palette.foreground
                                                            } else {
                                                                palette.muted
                                                            })
                                                            .font_weight(if active {
                                                                FontWeight::SEMIBOLD
                                                            } else {
                                                                FontWeight::NORMAL
                                                            })
                                                            .truncate();
                                                    });
                                                // Fallback underline when slider rect is unavailable
                                                if active && !has_slider {
                                                    ui.row()
                                                        .absolute()
                                                        .left(10)
                                                        .right(10)
                                                        .bottom(1)
                                                        .h(2.5)
                                                        .rounded(1.5)
                                                        .bg(palette.accent);
                                                }
                                                // Reorder insertion bar
                                                if drop_mode == 1 {
                                                    let bar = ui
                                                        .column()
                                                        .absolute()
                                                        .top(3)
                                                        .bottom(3)
                                                        .w(2.0)
                                                        .rounded(1)
                                                        .bg(palette.accent);
                                                    if insert_after {
                                                        bar.right(0);
                                                    } else {
                                                        bar.left(0);
                                                    }
                                                }
                                            });

                                        let tab_rect = resp.rect();
                                        ui.local_mut(tab_id_key, cpui::Rect::default, |r| {
                                            *r = tab_rect
                                        });
                                        if tab_rect.w > 0.0 && tab_rect.h > 0.0 {
                                            app.main_view.group_rects.insert(id, tab_rect);
                                        }

                                        if active {
                                            active_tab_resp = Some(resp);
                                        }
                                        if resp.hovered() {
                                            if app.main_view.drag.active.is_none() {
                                                ui.set_cursor(CursorIcon::Pointer);
                                            }
                                            if app.settings.hover_switch
                                                && !interacting
                                                && !dragging_active
                                                && !active
                                                && !app.main_view.search_open
                                                && app.main_view.group_scroll_drag.is_none()
                                            {
                                                hovered_tab_for_switch = Some(id);
                                            }
                                        }
                                        if resp.pressed()
                                            && ui.input().pressed
                                            && !interacting
                                            && !app.main_view.batch_mode
                                            && !app.main_view.search_open
                                        {
                                            pending_drag_press = Some((
                                                DragPayload::Collection {
                                                    id,
                                                    name: name.clone(),
                                                    is_group: true,
                                                },
                                                resp.rect(),
                                            ));
                                        }
                                        if resp.clicked()
                                            && !app.main_view.drag.suppress_click_until_release
                                        {
                                            app.main_view.nav_focus = Some(NavFocus::Group(id));
                                            app.main_view.non_grid_focused = true;
                                            if !active {
                                                pending_select = Some(id);
                                            }
                                        }
                                        if resp.secondary_clicked() {
                                            app.main_view.nav_focus = Some(NavFocus::Group(id));
                                            pending_menu = Some(id);
                                        }
                                    });
                                                }
                                            });
                                        });
                                    });
                                let sr = strip_resp.rect();
                                group_strip_bg_id = Some(strip_resp.id());
                                if sr.w > 0.0 && sr.h > 0.0 {
                                    app.main_view.group_strip_rect = sr;
                                }
                                app.main_view.group_slider_count = groups.len();
                                if app.main_view.group_rects.len() > groups.len() * 2 {
                                    app.main_view
                                        .group_rects
                                        .retain(|gid, _| groups.iter().any(|(id, _)| id == gid));
                                }
                            });

                        let bar_hovered = pointer
                            .is_some_and(|(px, py)| app.main_view.group_bar_rect.contains(px, py));
                        let slim_interacted = render_slim_scrollbar(
                            ui,
                            SlimScrollbar {
                                key: "grp_slim_sb",
                                horizontal: true,
                                scroll_resp: &scroll_resp,
                                container_hovered: bar_hovered,
                                disabled: interacting
                                    || dragging_active
                                    || app.main_view.search_open,
                                allow_wheel: !app.settings.wheel_switch_tabs,
                                drag_grab: &mut app.main_view.group_scroll_drag,
                                last_offset: &mut app.main_view.last_group_scroll_offset,
                                palette,
                            },
                        );
                        (scroll_resp, slim_interacted)
                    });

                // Fixed "+" new group button (28x28 chrome icon button)
                let add_group_tip = i18n::t("新建分组", "New Group");
                let add_btn = ui_helpers::chrome_icon_button(
                    ui,
                    palette,
                    IconName::Plus,
                    add_group_tip,
                    false,
                    false,
                    true,
                );
                if add_btn.focused() {
                    app.main_view.non_grid_focused = true;
                }
                if add_btn.clicked() {
                    open_inline_new(app, true, 0);
                }

                (scroll_resp, slim_interacted)
            });

        app.main_view.group_bar_rect = bar_resp.rect();
        app.main_view
            .blank_drag_zones_cur
            .extend([bar_resp.id(), scroll_resp.id()]);
        if let Some(id) = group_strip_bg_id {
            app.main_view.blank_drag_zones_cur.push(id);
        }

        if app.group != app.main_view.last_active_group {
            if app.main_view.last_active_group != 0 {
                app.main_view.scroll_active_group_into_view = true;
            }
            app.main_view.last_active_group = app.group;
        }

        let scroll_group_end = std::mem::take(&mut app.main_view.scroll_group_to_end_next);
        let scroll_active_group = std::mem::take(&mut app.main_view.scroll_active_group_into_view);
        if scroll_group_end || scroll_active_group {
            app.main_view.pending_group_scroll = None;
        }

        // Handle mouse wheel over the group bar:
        // When `wheel_switch_tabs` is enabled, inhibit CPUI's wheel glide scroll on the tab
        // bar and step active groups cleanly instead.
        // When disabled, CPUI's native horizontal `scroll().flex_row()` converts vertical wheel
        // and horizontal trackpad deltas into smooth horizontal scrolling automatically.
        let over_group_bar = pointer.is_some_and(|(px, py)| bar_resp.rect().contains(px, py));
        let wheel_switch_group = over_group_bar
            && app.settings.wheel_switch_tabs
            && !interacting
            && !app.main_view.search_open
            && !ui.input().command
            && (ui.input().scroll != 0.0 || ui.input().scroll_x != 0.0);
        if slim_interacted {
            // Drag or wheel interaction on the slim scrollbar already updated scroll offset.
        } else if let Some(target) = app.main_view.pending_group_scroll.take() {
            let clamped = ui
                .scroll_metrics(&scroll_resp)
                .map_or(target, |m| target.clamp(0.0, m.max_offset()));
            ui.set_scroll_offset(&scroll_resp, clamped);
            app.main_view.last_group_scroll_offset = clamped;
        } else if wheel_switch_group {
            ui.set_scroll_offset(&scroll_resp, app.main_view.last_group_scroll_offset);
            let delta = if ui.input().scroll.abs() >= ui.input().scroll_x.abs() {
                ui.input().scroll
            } else {
                ui.input().scroll_x
            };
            if ui.input().scroll_notches {
                app.main_view.group_wheel_accum = 0.0;
                if delta > 0.0 {
                    app.main_view.scroll_active_group_into_view = true;
                    emit(app, UiCommand::StepGroup(1));
                } else if delta < 0.0 {
                    app.main_view.scroll_active_group_into_view = true;
                    emit(app, UiCommand::StepGroup(-1));
                }
            } else {
                app.main_view.group_wheel_accum += delta;
                if app.main_view.group_wheel_accum >= 32.0 {
                    app.main_view.group_wheel_accum = 0.0;
                    app.main_view.scroll_active_group_into_view = true;
                    emit(app, UiCommand::StepGroup(1));
                } else if app.main_view.group_wheel_accum <= -32.0 {
                    app.main_view.group_wheel_accum = 0.0;
                    app.main_view.scroll_active_group_into_view = true;
                    emit(app, UiCommand::StepGroup(-1));
                }
            }
        } else if app.main_view.search_open
            && (ui.input().scroll != 0.0 || ui.input().scroll_x != 0.0)
        {
            ui.set_scroll_offset(&scroll_resp, app.main_view.last_group_scroll_offset);
        } else if let Some(metrics) = ui.scroll_metrics(&scroll_resp) {
            app.main_view.last_group_scroll_offset = metrics.offset;
        }

        // Scroll active or newly created group tab into view
        if scroll_group_end {
            ui.scroll_to_end(&scroll_resp);
        } else if scroll_active_group && let Some(tab) = active_tab_resp {
            ui.scroll_into_view(&tab);
        }
    });

    // Apply deferred actions from group tabs
    if let Some((payload, rect)) = pending_drag_press
        && let Some(pt) = pointer
    {
        app.main_view.drag.begin_candidate(payload, rect, pt, now);
    }
    if let Some(id) = pending_select {
        app.main_view.scroll_active_group_into_view = true;
        emit(app, UiCommand::SelectGroup(id));
    }
    if let Some(id) = pending_menu {
        open_context_menu(app, MenuKind::Group, id);
    }

    // Hover-to-switch group timer
    if let Some(target_id) = hovered_tab_for_switch {
        update_hover_switch(app, ui, target_id, true, now);
    } else if matches!(app.main_view.hover_switch_target, Some((_, true, _))) {
        app.main_view.hover_switch_target = None;
    }

    // Spring-load group during entry drag
    if let Some(group_id) = hovered_spring_group {
        update_spring_load(app, ui, group_id, true, now);
    } else if matches!(app.main_view.drag.spring_target, Some((_, true, _))) {
        app.main_view.drag.spring_target = None;
    }
}

/// Renders the vertical Left Category Rail (standard mode when `!settings.hide_category_rail`).
#[inline(never)]
pub(super) fn render_category_rail(app: &mut CpuiApp, ui: &mut Ui<'_>, palette: &FluentPalette) {
    let categories: Vec<(i64, String, bool, String)> = app
        .collections
        .iter()
        .filter(|c| c.parent_id == Some(app.group))
        .map(|c| {
            let linked_path = app
                .settings
                .linked_folder(c.id)
                .map(|p| {
                    paths::absolute(p, &app.data_dir)
                        .to_string_lossy()
                        .into_owned()
                })
                .unwrap_or_default();
            (c.id, c.name.clone(), !linked_path.is_empty(), linked_path)
        })
        .collect();

    let interacting = app.main_view.modal_open()
        || app.main_view.inline_edit.is_some()
        || app.tools_state.any_open();
    let dragging_active = app.main_view.drag.active.is_some();
    let pointer = ui.pointer();
    let now = Instant::now();
    let ext_hover = app.main_view.drop_hover;

    let mut pending_select: Option<i64> = None;
    let mut pending_menu: Option<i64> = None;
    let mut pending_drag_press: Option<(DragPayload, cpui::Rect)> = None;
    let mut active_cat_resp: Option<cpui::Response> = None;
    let mut hovered_cat_for_switch: Option<i64> = None;
    let mut hovered_spring_cat: Option<i64> = None;

    if app.main_view.cat_slider_group != app.group {
        app.main_view.cat_slider_group = app.group;
        app.main_view.cat_rects.clear();
        app.main_view.cat_slider_snap = true;
    }

    let rail_w = category_rail_width(app);
    let name_align = if app.settings.center_category_names {
        Align::Center
    } else {
        Align::Start
    };
    let col_icon_edge = target_physical_edge(14, ui.scale_factor().max(0.5));
    let mut cat_list_bg_id: Option<cpui::Id> = None;
    let ((scroll_resp, slim_interacted), rail_resp) = ui
        .column()
        .w(rail_w)
        .h_fill()
        .pl(6)
        .pr(0)
        .pt(0)
        .pb(6)
        .gap(2)
        .bg(palette.navigation)
        .children_with_response(|ui| {
            let (scroll_resp, slim_interacted) =
                ui.row().w_fill().h(Sizing::FILL).gap(0).children(|ui| {
                    let (_, scroll_resp) =
                        ui.scroll()
                            .w(Sizing::FILL)
                            .h_fill()
                            .gap(0)
                            .scrollbar(Scrollbar::Never)
                            .children_with_response(|ui| {
                                let dragging_cat = matches!(
                                    app.main_view.drag.active,
                                    Some(DragPayload::Collection {
                                        is_group: false,
                                        ..
                                    })
                                );
                                let list_rect = app.main_view.cat_list_rect;
                                let active_rect =
                                    app.main_view.cat_rects.get(&app.collection).copied();
                                // Only the tabs in this frame can receive a drop.
                                app.main_view.cat_rects.clear();
                                let has_slider = !dragging_cat
                                    && list_rect.h > 0.0
                                    && active_rect.is_some_and(|r| r.h > 0.0);
                                let mut slider_yh: Option<(f32, f32)> = None;
                                let (_, list_resp) =
                                    ui.stack().w_fill().children_with_response(|ui| {
                                        ui.key("cat_slider_bg", |ui| {
                                            if has_slider && let Some(ar) = active_rect {
                                                let rel_y = (((ar.y - list_rect.y).max(0.0)) * 2.0)
                                                    .round()
                                                    * 0.5;
                                                let rel_h = (ar.h * 2.0).round() * 0.5;
                                                if app.main_view.cat_slider_snap
                                                    || app.main_view.cat_slider_count
                                                        != categories.len()
                                                {
                                                    ui.snap_length("cat_y", rel_y);
                                                    ui.snap_length("cat_h", rel_h);
                                                    app.main_view.cat_slider_snap = false;
                                                }
                                                let slide = crate::theme::motion_nav_slide();
                                                let sy =
                                                    ui.animate_length_with("cat_y", rel_y, slide);
                                                let sh =
                                                    ui.animate_length_with("cat_h", rel_h, slide);
                                                slider_yh = Some((sy, sh));
                                                ui.row()
                                                    .absolute()
                                                    .left(0)
                                                    .right(0)
                                                    .top(sy)
                                                    .h(sh)
                                                    .rounded(palette.radius_md)
                                                    .bg(palette.nav_active_bg)
                                                    .border(
                                                        palette.hairline,
                                                        palette.nav_active_border,
                                                    );
                                            }
                                        });
                                        ui.key("cat_list_col", |ui| {
                                            ui.column().w_fill().gap(2).children(|ui| {
                                                for (id, name, linked, linked_path) in &categories {
                                                    let id = *id;
                                                    let linked = *linked;
                                                    let active = id == app.collection;

                                                    ui.key(("cat", id), |ui| {
                                        let rect_key = ("cat_rect", id);
                                        let prev_rect: cpui::Rect =
                                            ui.local(rect_key, cpui::Rect::default);
                                        let pointer_over = pointer
                                            .is_some_and(|(px, py)| prev_rect.contains(px, py));

                                        let mut drop_mode = 0i32;
                                        let mut insert_after = false;
                                        let mut entry_clash = false;

                                        if pointer_over
                                            && let Some(payload) = app.main_view.drag.active.clone()
                                        {
                                            match payload {
                                                DragPayload::Collection { id: src_id, .. } => {
                                                    drop_mode = nav_collection_drop_mode(
                                                        &app.collections,
                                                        src_id,
                                                        id,
                                                    );
                                                    if let Some((_, py)) = pointer {
                                                        insert_after =
                                                            py > prev_rect.y + prev_rect.h * 0.5;
                                                    }
                                                    if drop_mode == 1 {
                                                        app.main_view.drag.drop_action =
                                                            Some(DropAction::ReorderCollection {
                                                                target_id: id,
                                                                after: insert_after,
                                                            });
                                                        app.main_view.drag.drop_clash = false;
                                                        app.main_view.drag.drop_hint.clear();
                                                    }
                                                }
                                                DragPayload::Entry {
                                                    id: entry_id,
                                                    source_category,
                                                    ..
                                                } => {
                                                    let copy = app.main_view.drag.copy_mode;
                                                    let (valid, clash, hint) = preview_entry_drop(
                                                        app,
                                                        entry_id,
                                                        source_category,
                                                        id,
                                                        copy,
                                                    );
                                                    entry_clash = clash;
                                                    app.main_view.drag.drop_clash = clash;
                                                    app.main_view.drag.drop_hint = hint;
                                                    if valid {
                                                        drop_mode = 2;
                                                        app.main_view.drag.drop_action =
                                                            Some(DropAction::CategoryEnd {
                                                                dest_cat: id,
                                                            });
                                                        if !active {
                                                            hovered_spring_cat = Some(id);
                                                        }
                                                    }
                                                }
                                            }
                                        }

                                        let drop_highlight = drop_mode >= 2;
                                        let bg = if drop_highlight {
                                            palette.selection
                                        } else if active && !has_slider {
                                            palette.nav_active_bg
                                        } else {
                                            transparent()
                                        };
                                        let border_color = if entry_clash {
                                            palette.danger
                                        } else if drop_highlight {
                                            palette.accent
                                        } else if active && !has_slider {
                                            palette.nav_active_border
                                        } else {
                                            transparent()
                                        };
                                        let border_w = if drop_highlight || entry_clash {
                                            1.0
                                        } else if active && !has_slider {
                                            palette.hairline
                                        } else {
                                            0.0
                                        };

                                        let pill_min_h = if linked { 38 } else { 28 };
                                        let (_, resp) = ui
                                            .stack()
                                            .w_fill()
                                            .min_h(pill_min_h)
                                            .rounded(palette.radius_md)
                                            .bg(bg)
                                            .border(border_w, border_color)
                                            .hover(|s| {
                                                if active || drop_highlight {
                                                    s
                                                } else {
                                                    s.bg(palette.hover)
                                                }
                                            })
                                            .active(|s| s.bg(palette.active))
                                            .children_with_response(|ui| {
                                                ui.column()
                                                    .w_fill()
                                                    .min_h(pill_min_h)
                                                    .pl(7)
                                                    .pr(5)
                                                    .py(4)
                                                    .gap(2)
                                                    .justify_center()
                                                    .children(|ui| {
                                                        // Wrapping category name (never truncated single-line)
                                                        if let Some(bmp) = app
                                                            .settings
                                                            .collection_icons
                                                            .get(&id)
                                                            .and_then(|icon| {
                                                                app.icon_store
                                                                    .get_collection_icon_bitmap(
                                                                        icon,
                                                                        col_icon_edge,
                                                                    )
                                                            })
                                                        {
                                                            ui.row()
                                                                .w_fill()
                                                                .gap(4)
                                                                .items_center()
                                                                .children(|ui| {
                                                                    ui.image(&bmp)
                                                                        .size(14.0, 14.0);
                                                                    ui.text(name)
                                                                        .text_size(12.5)
                                                                        .text_align(name_align)
                                                                        .w(Sizing::FILL)
                                                                        .text_color(
                                                                            if drop_highlight {
                                                                                palette.accent
                                                                            } else {
                                                                                palette.foreground
                                                                            },
                                                                        )
                                                                        .font_weight(if active {
                                                                            FontWeight::SEMIBOLD
                                                                        } else {
                                                                            FontWeight::NORMAL
                                                                        });
                                                                });
                                                        } else {
                                                            ui.text(name)
                                                                .text_size(12.5)
                                                                .text_align(name_align)
                                                                .w_fill()
                                                                .text_color(if drop_highlight {
                                                                    palette.accent
                                                                } else {
                                                                    palette.foreground
                                                                })
                                                                .font_weight(if active {
                                                                    FontWeight::SEMIBOLD
                                                                } else {
                                                                    FontWeight::NORMAL
                                                                });
                                                        }
                                                        if linked {
                                                            ui.row()
                                                                .w_fill()
                                                                .gap(3)
                                                                .items_center()
                                                                .children(|ui| {
                                                                    ui.icon(IconName::Folder)
                                                                        .size(9)
                                                                        .text_color(
                                                                            if active
                                                                                || drop_highlight
                                                                            {
                                                                                palette.accent
                                                                            } else {
                                                                                palette.muted
                                                                            },
                                                                        );
                                                                    ui.text(i18n::t(
                                                                        "镜像", "Link",
                                                                    ))
                                                                    .text_size(9.5)
                                                                    .text_color(
                                                                        if active || drop_highlight
                                                                        {
                                                                            palette.accent
                                                                        } else {
                                                                            palette.muted
                                                                        },
                                                                    )
                                                                    .truncate();
                                                                });
                                                        }
                                                    });
                                                // Fallback active vertical accent pill when slider rect unavailable
                                                if active && !has_slider {
                                                    ui.column()
                                                        .absolute()
                                                        .left(0)
                                                        .top(0)
                                                        .bottom(0)
                                                        .w(3)
                                                        .justify_center()
                                                        .children(|ui| {
                                                            ui.row()
                                                                .w(3)
                                                                .h(16)
                                                                .rounded(1.5)
                                                                .bg(palette.accent);
                                                        });
                                                }
                                                // Reorder insertion bar
                                                if drop_mode == 1 {
                                                    let bar = ui
                                                        .row()
                                                        .absolute()
                                                        .left(2)
                                                        .right(2)
                                                        .h(2.0)
                                                        .rounded(1)
                                                        .bg(palette.accent);
                                                    if insert_after {
                                                        bar.bottom(0);
                                                    } else {
                                                        bar.top(0);
                                                    }
                                                }
                                            });

                                        let cat_rect = resp.rect();
                                        ui.local_mut(rect_key, cpui::Rect::default, |r| {
                                            *r = cat_rect
                                        });
                                        if cat_rect.w > 0.0 && cat_rect.h > 0.0 {
                                            app.main_view.cat_rects.insert(id, cat_rect);
                                        }

                                        if active {
                                            active_cat_resp = Some(resp);
                                        }

                                        if linked && !ext_hover {
                                            ui.tooltip(
                                                &resp,
                                                format!(
                                                    "{}\n{linked_path}",
                                                    i18n::t(
                                                        "关联文件夹（只读镜像）",
                                                        "Linked folder (read-only)"
                                                    )
                                                ),
                                            );
                                        } else if resp.hovered() && !ext_hover {
                                            ui.tooltip(&resp, name);
                                        }

                                        if resp.hovered() {
                                            if app.main_view.drag.active.is_none() {
                                                ui.set_cursor(CursorIcon::Pointer);
                                            }
                                            if app.settings.hover_switch
                                                && !interacting
                                                && !dragging_active
                                                && !active
                                                && !app.main_view.search_open
                                                && app.main_view.cat_scroll_drag.is_none()
                                            {
                                                hovered_cat_for_switch = Some(id);
                                            }
                                        }
                                        if resp.pressed()
                                            && ui.input().pressed
                                            && !interacting
                                            && !app.main_view.batch_mode
                                            && !app.main_view.search_open
                                        {
                                            pending_drag_press = Some((
                                                DragPayload::Collection {
                                                    id,
                                                    name: name.clone(),
                                                    is_group: false,
                                                },
                                                resp.rect(),
                                            ));
                                        }
                                        if resp.clicked()
                                            && !app.main_view.drag.suppress_click_until_release
                                        {
                                            app.main_view.nav_focus = Some(NavFocus::Category(id));
                                            app.main_view.non_grid_focused = true;
                                            if !active {
                                                pending_select = Some(id);
                                            }
                                        }
                                        if resp.secondary_clicked() {
                                            app.main_view.nav_focus = Some(NavFocus::Category(id));
                                            pending_menu = Some(id);
                                        }
                                    });
                                                }
                                            });
                                        });
                                        ui.key("cat_slider_bar", |ui| {
                                            if let Some((sy, sh)) = slider_yh {
                                                ui.row()
                                                    .absolute()
                                                    .left(0)
                                                    .top(sy + (sh - 16.0).max(0.0) * 0.5)
                                                    .w(3)
                                                    .h(16)
                                                    .rounded(1.5)
                                                    .bg(palette.accent);
                                            }
                                        });
                                    });
                                let lr = list_resp.rect();
                                cat_list_bg_id = Some(list_resp.id());
                                if lr.w > 0.0 && lr.h > 0.0 {
                                    app.main_view.cat_list_rect = lr;
                                }
                                app.main_view.cat_slider_count = categories.len();
                            });
                    let rail_hovered = pointer
                        .is_some_and(|(px, py)| app.main_view.cat_rail_rect.contains(px, py));
                    let slim_interacted = render_slim_scrollbar(
                        ui,
                        SlimScrollbar {
                            key: "cat_slim_sb",
                            horizontal: false,
                            scroll_resp: &scroll_resp,
                            container_hovered: rail_hovered,
                            disabled: interacting || dragging_active || app.main_view.search_open,
                            allow_wheel: !app.settings.wheel_switch_tabs,
                            drag_grab: &mut app.main_view.cat_scroll_drag,
                            last_offset: &mut app.main_view.last_cat_scroll_offset,
                            palette,
                        },
                    );
                    (scroll_resp, slim_interacted)
                });
            // Bottom left-aligned 28x28 chrome icon button to create a new subcategory
            let add_cat_tip = i18n::t("新建子分类", "New Category");
            let add_btn = ui_helpers::chrome_icon_button(
                ui,
                palette,
                IconName::FolderPlus,
                add_cat_tip,
                false,
                false,
                true,
            );
            if add_btn.focused() {
                app.main_view.non_grid_focused = true;
            }
            if add_btn.clicked() {
                open_inline_new(app, false, app.group);
            }

            (scroll_resp, slim_interacted)
        });

    app.main_view.cat_rail_rect = rail_resp.rect();
    app.main_view.cat_scroll_rect = scroll_resp.rect();
    app.main_view
        .blank_drag_zones_cur
        .extend([rail_resp.id(), scroll_resp.id()]);
    if let Some(id) = cat_list_bg_id {
        app.main_view.blank_drag_zones_cur.push(id);
    }

    if app.collection != app.main_view.last_active_category {
        if app.main_view.last_active_category != 0 {
            app.main_view.scroll_active_category_into_view = true;
        }
        app.main_view.last_active_category = app.collection;
    }

    let scroll_active_cat = std::mem::take(&mut app.main_view.scroll_active_category_into_view);
    if scroll_active_cat {
        app.main_view.pending_cat_scroll = None;
    }

    // Wheel-switch categories when hovering rail with `wheel_switch_tabs` enabled, inhibiting
    // simultaneous scroll-area glide inertia so tab switches stay crisp.
    let over_rail = pointer.is_some_and(|(px, py)| rail_resp.rect().contains(px, py));
    let wheel_switch_cat = over_rail
        && app.settings.wheel_switch_tabs
        && !interacting
        && !app.main_view.search_open
        && !ui.input().command
        && ui.input().scroll != 0.0;
    if slim_interacted {
        // Drag or wheel interaction on the slim scrollbar already updated scroll offset.
    } else if let Some(target) = app.main_view.pending_cat_scroll.take() {
        let clamped = ui
            .scroll_metrics(&scroll_resp)
            .map_or(target, |m| target.clamp(0.0, m.max_offset()));
        ui.set_scroll_offset(&scroll_resp, clamped);
        app.main_view.last_cat_scroll_offset = clamped;
    } else if wheel_switch_cat {
        ui.set_scroll_offset(&scroll_resp, app.main_view.last_cat_scroll_offset);
        let delta = ui.input().scroll;
        if ui.input().scroll_notches {
            app.main_view.cat_wheel_accum = 0.0;
            app.main_view.scroll_active_category_into_view = true;
            emit(
                app,
                UiCommand::StepCategory(if delta > 0.0 { 1 } else { -1 }),
            );
        } else {
            app.main_view.cat_wheel_accum += delta;
            if app.main_view.cat_wheel_accum >= 32.0 {
                app.main_view.cat_wheel_accum = 0.0;
                app.main_view.scroll_active_category_into_view = true;
                emit(app, UiCommand::StepCategory(1));
            } else if app.main_view.cat_wheel_accum <= -32.0 {
                app.main_view.cat_wheel_accum = 0.0;
                app.main_view.scroll_active_category_into_view = true;
                emit(app, UiCommand::StepCategory(-1));
            }
        }
    } else if app.main_view.search_open && (ui.input().scroll != 0.0 || ui.input().scroll_x != 0.0)
    {
        ui.set_scroll_offset(&scroll_resp, app.main_view.last_cat_scroll_offset);
    } else if let Some(metrics) = ui.scroll_metrics(&scroll_resp) {
        app.main_view.last_cat_scroll_offset = metrics.offset;
    }

    if scroll_active_cat && let Some(cat_resp) = active_cat_resp {
        ui.scroll_into_view(&cat_resp);
    }

    if let Some((payload, rect)) = pending_drag_press
        && let Some(pt) = pointer
    {
        app.main_view.drag.begin_candidate(payload, rect, pt, now);
    }
    if let Some(id) = pending_select {
        app.main_view.scroll_active_category_into_view = true;
        emit(app, UiCommand::SelectCategory(id));
    }
    if let Some(id) = pending_menu {
        open_context_menu(app, MenuKind::Category, id);
    }

    // Hover-to-switch category timer
    if let Some(target_id) = hovered_cat_for_switch {
        update_hover_switch(app, ui, target_id, false, now);
    } else if matches!(app.main_view.hover_switch_target, Some((_, false, _))) {
        app.main_view.hover_switch_target = None;
    }

    // Spring-load category during entry drag
    if let Some(cat_id) = hovered_spring_cat {
        update_spring_load(app, ui, cat_id, false, now);
    } else if matches!(app.main_view.drag.spring_target, Some((_, false, _))) {
        app.main_view.drag.spring_target = None;
    }
}

fn update_hover_switch(
    app: &mut CpuiApp,
    ui: &mut Ui<'_>,
    target_id: i64,
    is_group: bool,
    now: Instant,
) {
    let delay = Duration::from_millis(u64::from(app.settings.hover_delay_ms.max(50)));
    match app.main_view.hover_switch_target {
        Some((prev_id, prev_group, since)) if prev_id == target_id && prev_group == is_group => {
            let elapsed = now.saturating_duration_since(since);
            if elapsed >= delay {
                app.main_view.hover_switch_target = None;
                if is_group {
                    app.main_view.scroll_active_group_into_view = true;
                    emit(app, UiCommand::SelectGroup(target_id));
                } else {
                    emit(app, UiCommand::SelectCategory(target_id));
                }
            } else {
                ui.request_repaint_after(delay - elapsed);
            }
        }
        _ => {
            app.main_view.hover_switch_target = Some((target_id, is_group, now));
            ui.request_repaint_after(delay);
        }
    }
}

fn update_spring_load(
    app: &mut CpuiApp,
    ui: &mut Ui<'_>,
    target_id: i64,
    is_group: bool,
    now: Instant,
) {
    let delay = Duration::from_millis(SPRING_LOAD_MS);
    match app.main_view.drag.spring_target {
        Some((prev_id, prev_group, since)) if prev_id == target_id && prev_group == is_group => {
            let elapsed = now.saturating_duration_since(since);
            if elapsed >= delay {
                app.main_view.drag.spring_target = None;
                if is_group {
                    app.main_view.scroll_active_group_into_view = true;
                    emit(app, UiCommand::SelectGroup(target_id));
                } else {
                    emit(app, UiCommand::SelectCategory(target_id));
                }
            } else {
                ui.request_repaint_after(delay - elapsed);
            }
        }
        _ => {
            app.main_view.drag.spring_target = Some((target_id, is_group, now));
            ui.request_repaint_after(delay);
        }
    }
}

// -----------------------------------------------------------------------------
// Full M3 Native Fluent Context Menu Integration (via `app.defer_control`)
// -----------------------------------------------------------------------------

fn build_menu_context(app: &CpuiApp, kind: MenuKind, id: i64) -> MenuContext {
    let selected = app
        .icon_index
        .get(&id)
        .and_then(|key| app.entries.get(key.index));
    let destinations = app
        .collections
        .iter()
        .filter_map(|c| Some((c, c.parent_id?)))
        .map(|(c, parent)| MenuDestination {
            id: c.id,
            name: c.name.clone(),
            parent,
            holds_entry: selected.is_some_and(|entry| entry.collection_id == c.id),
            linked: app.settings.is_linked_category(c.id),
        })
        .collect();
    let linked_target = match kind {
        MenuKind::Entry => {
            selected.is_some_and(|e| app.settings.is_linked_category(e.collection_id))
        }
        MenuKind::Category => app.settings.is_linked_category(id),
        MenuKind::Blank => {
            let target_cat = if id > 0 {
                app.category_for(id)
            } else {
                app.collection
            };
            app.settings.is_linked_category(target_cat)
        }
        MenuKind::More | MenuKind::Group => false,
    };
    let (target, can_move_up, can_move_down) = match kind {
        MenuKind::Entry => match selected {
            Some(entry) => {
                let (up, down) = movement(app.category_entry_ids(entry.collection_id), id);
                (
                    Some(MenuEntry {
                        kind: entry.target.kind_index(),
                    }),
                    up,
                    down,
                )
            }
            None => (None, false, false),
        },
        MenuKind::Group | MenuKind::Category => match app.collections.iter().find(|c| c.id == id) {
            Some(col) => {
                let ids: Vec<i64> = app
                    .collections
                    .iter()
                    .filter(|c| c.parent_id == col.parent_id)
                    .map(|c| c.id)
                    .collect();
                let (up, down) = movement(&ids, id);
                (None, up, down)
            }
            None => (None, false, false),
        },
        MenuKind::More | MenuKind::Blank => (None, false, false),
    };
    let view = app.effective_view();
    MenuContext {
        target,
        layout: view.layout_mode(),
        show_icon_labels: view.show_icon_labels,
        single_line_icon_labels: view.single_line_icon_labels,
        hide_category_rail: app.settings.hide_category_rail,
        icon_size: view.icon_size,
        skip_entry_delete_confirm: app.settings.skip_entry_delete_confirm,
        has_collection_icon: matches!(kind, MenuKind::Group | MenuKind::Category)
            && app.settings.collection_icons.contains_key(&id),
        batch_blocked: app.editor_state.open || app.importing || app.file_dialog_open(),
        can_move_up,
        can_move_down,
        linked_target,
        groups: app
            .collections
            .iter()
            .filter(|c| c.parent_id.is_none())
            .map(|c| MenuNode {
                id: c.id,
                name: c.name.clone(),
            })
            .collect(),
        destinations,
    }
}

/// Opens the native Win32 Fluent popup menu via `app.defer_control` and dispatches the selected
/// strongly typed [`MenuCommand`].
pub(super) fn open_context_menu(app: &mut CpuiApp, kind: MenuKind, id: i64) {
    open_context_menu_at(app, kind, id, None);
}

pub(super) fn open_context_menu_at(
    app: &mut CpuiApp,
    kind: MenuKind,
    id: i64,
    anchor: Option<(f32, f32)>,
) {
    if kind == MenuKind::Entry && app.main_view.batch_mode {
        return;
    }
    app.defer_control(move |app, ctrl| {
        if !app.allowed(ShowSource::NativeMenu, ctrl) {
            return;
        }
        let hwnd = app.main_hwnd(ctrl);
        if hwnd == 0 {
            return;
        }
        let ctx = build_menu_context(app, kind, id);
        let menu = menus::build(kind, &ctx);
        if menu.is_empty() {
            return;
        }
        let entry_name = app
            .entry_by_id(id)
            .map(|e| e.name.clone())
            .unwrap_or_default();

        app.main_view.more_open = true;
        let selected = shell::show_fluent_menu(
            hwnd,
            &menu.items,
            app.main_effective_scale,
            app.is_dark(),
            anchor,
        );
        app.main_view.more_open = false;
        let Some(cmd) = selected.and_then(|raw| menu.resolve(raw)) else {
            return;
        };

        let blank_target_cat = if kind == MenuKind::Blank && id > 0 {
            app.category_for(id)
        } else {
            app.collection
        };

        match cmd {
            MenuCommand::AddItem => {
                if kind == MenuKind::Blank && id > 0 && app.settings.hide_category_rail {
                    let prev = app.collection;
                    app.collection = blank_target_cat;
                    app.open_editor(0, ctrl);
                    app.collection = prev;
                } else {
                    app.open_editor(0, ctrl);
                }
            }
            MenuCommand::AddFiles => {
                app.pick_and_add_files(blank_target_cat);
            }
            MenuCommand::ScanInstalledApps => {
                if kind == MenuKind::Blank && id > 0 && app.settings.hide_category_rail {
                    crate::views::tools_view::close_all_and_cleanup(app);
                    app.tools_state.discover_collection = blank_target_cat;
                    crate::views::tools_view::start_discover_scan(app);
                } else {
                    app.handle_ui_command(UiCommand::OpenDiscover, ctrl);
                }
            }
            MenuCommand::ToggleBatchMode => {
                if app.main_view.batch_mode {
                    exit_batch_mode(app);
                } else {
                    try_enter_batch_mode(app);
                }
            }
            MenuCommand::SortByName => {
                app.handle_ui_command(UiCommand::SortCurrentScope, ctrl);
            }
            MenuCommand::SetIconSize(size) => {
                app.handle_ui_command(UiCommand::ViewChange(ViewChange::IconSize(size)), ctrl);
            }
            MenuCommand::ToggleIconLabels => {
                app.handle_ui_command(UiCommand::ViewChange(ViewChange::ToggleIconLabels), ctrl);
            }
            MenuCommand::ToggleSingleLineIconLabels => {
                app.handle_ui_command(
                    UiCommand::ViewChange(ViewChange::ToggleSingleLineIconLabels),
                    ctrl,
                );
            }
            MenuCommand::SetLayout(mode) => {
                app.handle_ui_command(UiCommand::ViewChange(ViewChange::Layout(mode)), ctrl);
            }
            MenuCommand::ToggleWaterfall => {
                app.handle_ui_command(UiCommand::ViewChange(ViewChange::ToggleWaterfall), ctrl);
            }
            MenuCommand::SetWaterfallFoldAll { collapsed } => {
                app.handle_ui_command(
                    UiCommand::ViewChange(ViewChange::SetWaterfallFoldAll { collapsed }),
                    ctrl,
                );
                app.save_window(true, ctrl);
            }
            MenuCommand::BackupDatabase => {
                app.open_settings(Some(3), ctrl);
                crate::views::settings_view::open_backup_dialog(app);
            }
            MenuCommand::RestoreBackup => {
                app.open_settings(Some(3), ctrl);
                crate::views::settings_view::open_restore_dialog(app);
            }
            MenuCommand::ImportData => {
                app.handle_ui_command(UiCommand::OpenImport, ctrl);
            }
            MenuCommand::CheckBrokenItems => {
                app.handle_ui_command(UiCommand::OpenBroken, ctrl);
            }
            MenuCommand::ConvertPaths { relative } => {
                app.handle_ui_command(UiCommand::OpenConversion(relative), ctrl);
            }
            MenuCommand::OpenDataFolder => {
                app.handle_ui_command(UiCommand::OpenDataDir, ctrl);
            }
            MenuCommand::RestoreWindowPosition => {
                app.restore_main_position(ctrl);
            }
            MenuCommand::OpenSettings => {
                app.open_settings(None, ctrl);
            }
            MenuCommand::Quit => {
                app.request_quit(ctrl);
            }
            MenuCommand::OpenEntry => {
                app.launch_entry(id, false, false, ctrl);
            }
            MenuCommand::RunEntryAsAdmin => {
                app.handle_ui_command(
                    UiCommand::EntryAction {
                        id,
                        action: EntryAction::RunAsAdmin,
                    },
                    ctrl,
                );
            }
            MenuCommand::OpenEntryLocation => {
                app.handle_ui_command(
                    UiCommand::EntryAction {
                        id,
                        action: EntryAction::RevealInExplorer,
                    },
                    ctrl,
                );
            }
            MenuCommand::CopyEntryTarget => {
                app.handle_ui_command(
                    UiCommand::EntryAction {
                        id,
                        action: EntryAction::CopyTarget,
                    },
                    ctrl,
                );
            }
            MenuCommand::EditEntry => {
                app.open_editor(id, ctrl);
            }
            MenuCommand::MoveEntryTo(destination) => {
                app.handle_ui_command(UiCommand::MoveEntryTo { id, destination }, ctrl);
            }
            MenuCommand::CopyEntryTo(destination) => {
                app.handle_ui_command(UiCommand::CopyEntryTo { id, destination }, ctrl);
            }
            MenuCommand::ReorderEntry(direction) => {
                app.handle_ui_command(UiCommand::MoveEntry { id, direction }, ctrl);
            }
            MenuCommand::NativeContextMenu => {
                app.handle_ui_command(
                    UiCommand::EntryAction {
                        id,
                        action: EntryAction::ShellContextMenu,
                    },
                    ctrl,
                );
            }
            MenuCommand::RelocateEntry => {
                begin_relocate_dialog(app, id);
            }
            MenuCommand::CreateDesktopShortcut => {
                app.handle_ui_command(
                    UiCommand::EntryAction {
                        id,
                        action: EntryAction::CreateDesktopShortcut,
                    },
                    ctrl,
                );
            }
            MenuCommand::RefreshEntryIcon => {
                app.handle_ui_command(
                    UiCommand::EntryAction {
                        id,
                        action: EntryAction::RefreshIcon,
                    },
                    ctrl,
                );
            }
            MenuCommand::ConvertEntryPath { relative } => {
                convert_single_entry_path(app, id, relative, ctrl);
            }
            MenuCommand::DeleteEntry => {
                if app.settings.skip_entry_delete_confirm {
                    remove_entries_with_undo(app, &[id]);
                } else {
                    app.main_view.modal = Some(MainModal::DeleteEntry {
                        id,
                        name: entry_name,
                    });
                }
            }
            MenuCommand::NewGroup => {
                open_inline_new(app, true, 0);
            }
            MenuCommand::NewSiblingCategory => {
                let group_id = if kind == MenuKind::Category {
                    app.collections
                        .iter()
                        .find(|c| c.id == id)
                        .and_then(|c| c.parent_id)
                        .unwrap_or(app.group)
                } else {
                    app.group
                };
                open_inline_new(app, false, group_id);
            }
            MenuCommand::NewChildCategory => {
                open_inline_new(app, false, id);
            }
            MenuCommand::RenameCollection => {
                open_inline_rename(app, id);
            }
            MenuCommand::SetCollectionIcon => {
                if let Some(col) = app.collections.iter().find(|c| c.id == id) {
                    app.main_view.modal = Some(MainModal::CollectionIconPicker {
                        id,
                        name: col.name.clone(),
                        error: String::new(),
                    });
                }
            }
            MenuCommand::ClearCollectionIcon => {
                if let Err(err) = super::overlays::save_collection_icon(app, id, None) {
                    app.status(err);
                }
            }
            MenuCommand::ReorderCollection(direction) => {
                app.handle_ui_command(UiCommand::ReorderCollection { id, direction }, ctrl);
            }
            MenuCommand::MoveCategoryToGroup(group_id) => {
                app.handle_ui_command(
                    UiCommand::MoveCategoryToGroup {
                        category_id: id,
                        group_id,
                    },
                    ctrl,
                );
            }
            MenuCommand::DeleteCollection => {
                open_delete_collection_modal(app, id);
            }
            MenuCommand::LinkFolder => {
                begin_link_folder_pick(app, id);
            }
            MenuCommand::RefreshLinkedFolder => {
                let category_id = if kind == MenuKind::Blank {
                    blank_target_cat
                } else {
                    id
                };
                app.handle_ui_command(
                    UiCommand::LinkedFolder {
                        category_id,
                        op: LinkedFolderOp::Sync,
                    },
                    ctrl,
                );
            }
            MenuCommand::OpenLinkedFolder => {
                let category_id = if kind == MenuKind::Blank {
                    blank_target_cat
                } else {
                    id
                };
                app.handle_ui_command(
                    UiCommand::LinkedFolder {
                        category_id,
                        op: LinkedFolderOp::OpenInExplorer,
                    },
                    ctrl,
                );
            }
            MenuCommand::UnlinkFolder => {
                if app.editor_state.open {
                    app.status(i18n::t("请先完成项目编辑", "Finish editing the item first"));
                } else {
                    app.main_view.discard_undo_banner(&app.store);
                    app.handle_ui_command(
                        UiCommand::LinkedFolder {
                            category_id: id,
                            op: LinkedFolderOp::Unlink,
                        },
                        ctrl,
                    );
                }
            }
        }
    });
}

fn convert_single_entry_path(
    app: &mut CpuiApp,
    id: i64,
    relative: bool,
    ctrl: &cpui::AppControl<'_>,
) {
    if app.editor_state.open {
        app.status(i18n::t("请先完成当前编辑", "Finish editing first"));
        return;
    }
    if let Some(original) = app.entries.iter().find(|e| e.id == id).cloned() {
        match paths::convert_target(&original.target, &app.data_dir, relative) {
            Ok(target) => {
                let mut entry = original.clone();
                entry.target = target;
                if let Err(e) = app
                    .store
                    .update_targets_checked(&[entry], std::slice::from_ref(&original))
                {
                    app.status(e);
                }
                app.report_refresh(ctrl);
            }
            Err(e) => app.status(e),
        }
    }
}

fn begin_link_folder_pick(app: &mut CpuiApp, category_id: i64) {
    if app.editor_state.open {
        app.status(i18n::t("请先完成项目编辑", "Finish editing the item first"));
        return;
    }
    app.run_file_dialog(platform::pick_folder, move |app, picked| {
        let Some(path) = picked else {
            return;
        };
        let raw = path.to_string_lossy().into_owned();
        let stored = if app.settings.relative_paths {
            paths::convert(&raw, &app.data_dir, true).unwrap_or(raw)
        } else {
            raw
        };
        let existing_count = app
            .entries
            .iter()
            .filter(|e| e.collection_id == category_id)
            .count();
        let already_linked = app.settings.is_linked_category(category_id);
        if existing_count > 0 && !already_linked {
            let category_name = app
                .collections
                .iter()
                .find(|c| c.id == category_id)
                .map(|c| c.name.clone())
                .unwrap_or_default();
            app.main_view.modal = Some(MainModal::ConfirmLinkFolder(ConfirmLinkModal {
                category_id,
                category_name,
                path: stored,
                existing_count,
            }));
        } else {
            apply_linked_folder_binding(app, category_id, stored, true);
        }
    });
}

pub(super) fn apply_linked_folder_binding(
    app: &mut CpuiApp,
    category_id: i64,
    path: String,
    clear_existing: bool,
) {
    match app
        .store
        .set_linked_folder(category_id, Some(path), clear_existing)
    {
        Ok(mut settings) => {
            paths::resolve_protected_apps(&mut settings, &app.data_dir);
            app.settings = settings;
            app.main_view.discard_undo_banner(&app.store);
            app.browsing.selected.retain(|id| {
                app.icon_index
                    .get(id)
                    .and_then(|slot| app.entries.get(slot.index))
                    .is_none_or(|e| e.collection_id != category_id)
            });
            app.defer_control(move |app, ctrl| {
                app.report_refresh(ctrl);
                app.clear_linked_sync_throttle(category_id);
                app.handle_ui_command(
                    UiCommand::LinkedFolder {
                        category_id,
                        op: LinkedFolderOp::Sync,
                    },
                    ctrl,
                );
            });
        }
        Err(e) => app.status(e),
    }
}
