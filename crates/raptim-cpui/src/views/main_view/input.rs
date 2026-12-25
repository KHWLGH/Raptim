//! Keyboard navigation, shortcut dispatch, IME composition guard, and wheel/zoom helpers
//! for MainWindow.

use super::{
    DestinationNode, MainViewState, NavFocus, close_search_and_restore, emit, enter_batch_mode,
    exit_batch_mode, open_delete_collection_modal, open_inline_rename, open_search_with_text,
    remove_entries_with_undo, selectable_ids_for_view,
};
use crate::state::{CpuiApp, UiCommand};
use cpui::{Key, KeyCode, Shortcut, Ui};
use raptim_core::{
    hotkey, i18n, platform,
    session::{GridLayout, GridNav, SearchScope},
};

/// Result of pressing Escape through MainWindow's layered dismissal hierarchy.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum EscapeAction {
    CancelledDrag,
    ClosedModal,
    ClosedBatchPopover,
    CancelledInlineName,
    ClosedSearch,
    ExitedBatchMode,
    ClearedSelection,
    DelegateCollapseOrHide,
}

/// Evaluates layered Escape priority over pure view state (excluding tools overlay which is
/// handled separately so `tools_view` can clean up its own buffers first).
pub(super) fn resolve_escape_layer(
    state: &MainViewState,
    has_browsing_selection: bool,
) -> EscapeAction {
    if state.drag.active.is_some() || state.drag.candidate.is_some() {
        EscapeAction::CancelledDrag
    } else if state.confirm_link.is_some()
        || state.confirm_action.is_some()
        || state.relocate_notice.is_some()
        || state.delete_collection.is_some()
        || state.confirm_delete.is_some()
        || state.batch_target_open
        || state.batch_confirm
    {
        EscapeAction::ClosedModal
    } else if state.batch_popover_open {
        EscapeAction::ClosedBatchPopover
    } else if state.inline_kind != 0 {
        EscapeAction::CancelledInlineName
    } else if state.search_open {
        EscapeAction::ClosedSearch
    } else if state.batch_mode {
        EscapeAction::ExitedBatchMode
    } else if state.selected_id != 0 || has_browsing_selection {
        EscapeAction::ClearedSelection
    } else {
        EscapeAction::DelegateCollapseOrHide
    }
}

/// Converts a CPUI `KeyCode` to the canonical key name accepted by `raptim_core::hotkey::Shortcut::matches`.
pub(super) fn cpui_keycode_to_hotkey_name(key: KeyCode) -> Option<String> {
    match key {
        KeyCode::Char(c) if !c.is_whitespace() && !c.is_control() => {
            Some(c.to_ascii_uppercase().to_string())
        }
        KeyCode::Named(named) => match named {
            Key::Space => Some("Space".into()),
            Key::Tab => Some("Tab".into()),
            Key::Enter => Some("Enter".into()),
            Key::Insert => Some("Insert".into()),
            Key::Delete => Some("Delete".into()),
            Key::Backspace => Some("Backspace".into()),
            Key::Home => Some("Home".into()),
            Key::End => Some("End".into()),
            Key::PageUp => Some("PageUp".into()),
            Key::PageDown => Some("PageDown".into()),
            Key::Up => Some("Up".into()),
            Key::Down => Some("Down".into()),
            Key::Left => Some("Left".into()),
            Key::Right => Some("Right".into()),
            Key::F1 => Some("F1".into()),
            Key::F2 => Some("F2".into()),
            Key::F3 => Some("F3".into()),
            Key::F4 => Some("F4".into()),
            Key::F5 => Some("F5".into()),
            Key::F6 => Some("F6".into()),
            Key::F7 => Some("F7".into()),
            Key::F8 => Some("F8".into()),
            Key::F9 => Some("F9".into()),
            Key::F10 => Some("F10".into()),
            Key::F11 => Some("F11".into()),
            Key::F12 => Some("F12".into()),
            _ => None,
        },
        _ => None,
    }
}

/// Checks whether a CPUI shortcut press matches Raptim's configured `pin_shortcut`.
pub(super) fn shortcut_matches_pin(
    cpui_sc: Shortcut,
    win_held: bool,
    pin_text: &str,
    non_grid_focused: bool,
) -> bool {
    let Ok(parsed) = hotkey::parse_pin_shortcut(pin_text) else {
        return false;
    };
    let has_modifier = cpui_sc.mods.ctrl || cpui_sc.mods.alt || win_held;
    if non_grid_focused && !has_modifier {
        return false;
    }
    let Some(name) = cpui_keycode_to_hotkey_name(cpui_sc.key) else {
        return false;
    };
    parsed.matches(
        &name,
        cpui_sc.mods.ctrl,
        cpui_sc.mods.alt,
        cpui_sc.mods.shift,
        win_held,
    )
}

/// Returns a valid single-token seed for type-to-search when text is printable and non-whitespace.
pub(super) fn extract_type_search_seed(
    text: &str,
    ctrl: bool,
    alt: bool,
    win: bool,
) -> Option<&str> {
    if ctrl || alt || win || text.is_empty() {
        return None;
    }
    if text.chars().any(|c| c.is_control() || c.is_whitespace()) {
        return None;
    }
    Some(text)
}

/// Computes next selected index in search results for Up/Down arrows.
pub(super) fn step_search_selection(results: &[i64], current_id: i64, down: bool) -> Option<i64> {
    if results.is_empty() {
        return None;
    }
    let cur = results.iter().position(|&id| id == current_id);
    let next = if down {
        cur.map_or(0, |i| (i + 1).min(results.len() - 1))
    } else {
        cur.map_or(results.len() - 1, |i| i.saturating_sub(1))
    };
    results.get(next).copied()
}

/// Computes next selected entry ID when navigating the main grid/list with arrow/Home/End keys.
pub(super) fn step_grid_selection(
    layout: &GridLayout,
    ids: &[i64],
    current_id: i64,
    dir: GridNav,
) -> Option<i64> {
    if ids.is_empty() || layout.total_items == 0 {
        return None;
    }
    let cur = ids.iter().position(|&id| id == current_id);
    let next = layout.navigate(cur, dir)?;
    ids.get(next).copied()
}

/// Steps icon size (`0` = Small, `1` = Medium, `2` = Large) in response to `Ctrl+Wheel` / pinch.
pub(super) fn step_icon_size(current: u8, zoom_in: bool) -> u8 {
    if zoom_in {
        current.saturating_add(1).min(2)
    } else {
        current.saturating_sub(1)
    }
}

/// Keyboard step action for the batch destination group/category tree.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum TreeKeyStep {
    Cursor {
        next: usize,
        row_id: i64,
        leaf: bool,
    },
    ToggleGroup(i64),
    ActivateLeaf(i64),
}

pub(super) fn step_destination_tree(
    nodes: &[DestinationNode],
    cursor: usize,
    direction: i32,
) -> Option<TreeKeyStep> {
    if nodes.is_empty() {
        return None;
    }
    let index = cursor.min(nodes.len() - 1);
    let node = &nodes[index];
    let last = nodes.len() - 1;
    match direction {
        -1 | 1 => {
            let next = if direction > 0 {
                (index + 1).min(last)
            } else {
                index.saturating_sub(1)
            };
            let target = &nodes[next];
            Some(TreeKeyStep::Cursor {
                next,
                row_id: target.id,
                leaf: target.parent != 0,
            })
        }
        2 if node.parent == 0 => {
            if node.expanded {
                step_destination_tree(nodes, index, 1)
            } else {
                Some(TreeKeyStep::ToggleGroup(node.id))
            }
        }
        -2 if node.parent != 0 => nodes
            .iter()
            .position(|n| n.id == node.parent)
            .map(|parent| TreeKeyStep::Cursor {
                next: parent,
                row_id: node.parent,
                leaf: false,
            }),
        -2 if node.expanded => Some(TreeKeyStep::ToggleGroup(node.id)),
        0 if node.parent == 0 => Some(TreeKeyStep::ToggleGroup(node.id)),
        0 => Some(TreeKeyStep::ActivateLeaf(node.id)),
        _ => None,
    }
}

/// Snapshot of modal/tools visibility captured before rendering so post-render default-Enter
/// and Escape handlers only confirm modals that were already open at the start of the frame.
#[derive(Clone, Copy, Debug)]
pub(super) struct PostRenderKeyContext {
    pub tools_open: bool,
    pub batch_target_open: bool,
    pub confirm_delete: bool,
    pub confirm_action: bool,
    pub batch_confirm: bool,
    pub delete_collection: bool,
}

impl PostRenderKeyContext {
    pub(super) fn capture(app: &CpuiApp) -> Self {
        Self {
            tools_open: app.tools_state.any_open(),
            batch_target_open: app.main_view.batch_target_open,
            confirm_delete: app.main_view.confirm_delete.is_some(),
            confirm_action: app.main_view.confirm_action.is_some(),
            batch_confirm: app.main_view.batch_confirm,
            delete_collection: app.main_view.delete_collection.is_some(),
        }
    }
}

/// Handles all MainWindow keyboard shortcuts and navigation at the start of a frame.
///
/// Escape dismissal and modal default Enter/Space confirmation are deferred to
/// [`handle_post_render_keys`] so open `ui.select` dropdowns and focused Cancel/Close buttons
/// always get first refusal.
pub(super) fn handle_keyboard(app: &mut CpuiApp, ui: &mut Ui<'_>, composing_blocked: bool) {
    // On the exact frame a passive IME composition commits (preedit cleared while committed text
    // arrives), `composing_blocked` is true to guard Enter/Space shortcuts — still capture the
    // committed text into `type_to_search` and return early so no shortcut misfires.
    let composing = !ui.input().preedit.is_empty();
    if !composing
        && (ui.input().ime_committed || app.main_view.was_composing)
        && app.settings.type_to_search
        && !app.tools_state.any_open()
        && !app.main_view.modal_open()
        && app.main_view.inline_kind == 0
        && !app.main_view.search_open
        && !app.main_view.batch_mode
        && !app.main_view.more_open
    {
        let committed = ui.input().text.trim();
        if !committed.is_empty() && !committed.chars().any(char::is_control) {
            let owned = committed.to_string();
            ui.clear_text();
            open_search_with_text(app, owned);
            return;
        }
    }

    if composing_blocked {
        return;
    }

    // Do not hijack keys while a tools overlay (Discover / Broken / Conversion) is active.
    if app.tools_state.any_open() {
        return;
    }

    let shortcuts: Vec<Shortcut> = ui.input().shortcuts.clone();
    let any_alt = shortcuts.iter().any(|s| s.mods.alt);
    let win_held = platform::key_modifiers() & 8 != 0;

    // 1. Active modal arrow navigation (blocks all background launcher shortcuts; Enter/Space
    //    confirmation is handled after modal buttons render).
    if app.main_view.modal_open() {
        handle_modal_pre_render_keys(app, ui);
        return;
    }

    // 3. Inline name prompt blocks background shortcuts (Enter is handled by the TextInput itself)
    if app.main_view.inline_kind != 0 {
        return;
    }

    // 4. Global Ctrl shortcuts
    if ui.shortcut_pressed(Shortcut::command('f')) {
        app.main_view.search_from_typing = false;
        if !app.main_view.search_open {
            app.main_view.search_saved_selection = app.main_view.selected_id;
            app.main_view.search_open = true;
            app.main_view.focus_search_next = true;
            app.main_view.search_select_all_next = true;
            app.refresh_search_results();
        } else {
            app.main_view.focus_search_next = true;
            app.main_view.search_select_all_next = true;
        }
        return;
    }

    if ui.shortcut_pressed(Shortcut::command('a'))
        && app.main_view.batch_mode
        && !app.main_view.search_input_focused
        && !app.main_view.more_open
    {
        let selectable = selectable_ids_for_view(app);
        if !selectable.is_empty() {
            app.browsing.toggle_visible(&selectable);
        }
        return;
    }

    if ui.shortcut_pressed(Shortcut::command('n'))
        && !app.main_view.batch_mode
        && !app.main_view.search_input_focused
    {
        emit(app, UiCommand::OpenEditor(0));
        return;
    }

    if ui.shortcut_pressed(Shortcut::command(',')) {
        emit(app, UiCommand::OpenSettings(None));
        return;
    }

    if ui.shortcut_pressed(Shortcut::command('=')) || ui.shortcut_pressed(Shortcut::command('+')) {
        emit(app, UiCommand::StepUiScale(1));
        return;
    }
    if ui.shortcut_pressed(Shortcut::command('-')) {
        emit(app, UiCommand::StepUiScale(-1));
        return;
    }
    if ui.shortcut_pressed(Shortcut::command('0')) {
        emit(app, UiCommand::StepUiScale(0));
        return;
    }

    // Ctrl+Tab / Ctrl+Shift+Tab switches category (or group in waterfall mode)
    if !app.main_view.batch_mode && !app.main_view.search_open {
        let next_tab = Shortcut::command(Key::Tab);
        let prev_tab = Shortcut::command(Key::Tab).shift();
        if shortcuts.contains(&next_tab) || shortcuts.contains(&prev_tab) {
            let delta = if shortcuts.contains(&prev_tab) { -1 } else { 1 };
            let _ = ui.take_key(Key::Tab);
            if app.settings.hide_category_rail {
                app.main_view.scroll_active_group_into_view = true;
                emit(app, UiCommand::StepGroup(delta));
            } else {
                app.main_view.scroll_active_category_into_view = true;
                emit(app, UiCommand::StepCategory(delta));
            }
            return;
        }
    }

    // 5. Search overlay navigation & activation
    if app.main_view.search_open {
        handle_search_keys(app, ui, &shortcuts);
        return;
    }

    // 6. Main grid / list navigation (Arrows / Home / End)
    if !ui.input().command && !any_alt && !win_held {
        let nav_dir = if ui.key_pressed(Key::Right) {
            Some(GridNav::Right)
        } else if ui.key_pressed(Key::Left) {
            Some(GridNav::Left)
        } else if ui.key_pressed(Key::Down) {
            Some(GridNav::Down)
        } else if ui.key_pressed(Key::Up) {
            Some(GridNav::Up)
        } else if ui.key_pressed(Key::Home) {
            Some(GridNav::Home)
        } else if ui.key_pressed(Key::End) {
            Some(GridNav::End)
        } else {
            None
        };
        if let Some(dir) = nav_dir {
            if let Some(next_id) = step_grid_selection(
                &app.main_view.last_grid_layout,
                &app.main_view.last_grid_ids,
                app.main_view.selected_id,
                dir,
            ) {
                app.main_view.selected_id = next_id;
                app.main_view.keyboard_focus = true;
                app.main_view.nav_focus = None;
                app.main_view.non_grid_focused = false;
                app.main_view.reveal_selected_entry = true;
                ui.clear_focus();
            }
            return;
        }
    }

    let non_grid = app.main_view.non_grid_focused;

    // 7. Batch mode Space / Enter toggles focused item (still allowing modified pin shortcuts below)
    if app.main_view.batch_mode {
        if !non_grid
            && app.main_view.selected_id != 0
            && !ui.input().command
            && !any_alt
            && (ui.key_pressed(Key::Space) || ui.key_pressed(Key::Enter))
        {
            let id = app.main_view.selected_id;
            let selectable = selectable_ids_for_view(app);
            if selectable.contains(&id) {
                app.browsing.toggle(id, ui.input().shift, &selectable);
            }
            return;
        }
        if app.settings.pin_shortcut_enabled && !app.main_view.more_open {
            let pin_text = app.settings.pin_shortcut.clone();
            for &sc in &shortcuts {
                if ui.shortcut_pressed(sc) && shortcut_matches_pin(sc, win_held, &pin_text, true) {
                    emit(app, UiCommand::TogglePin);
                    return;
                }
            }
        }
        return;
    }

    // 8. F2: rename focused nav node (group / category / waterfall header), or edit focused item
    if ui.key_pressed(Key::F2) && !ui.input().command && !any_alt && !ui.input().shift {
        if let Some(nav) = app.main_view.nav_focus {
            let col_id = match nav {
                NavFocus::Group(id) | NavFocus::Category(id) | NavFocus::WaterfallHeader(id) => id,
            };
            open_inline_rename(app, col_id);
            return;
        }
        if app.main_view.selected_id != 0 && app.browsing.selected.is_empty() {
            let id = app.main_view.selected_id;
            if !is_entry_linked(app, id) {
                emit(app, UiCommand::OpenEditor(id));
            }
            return;
        }
    }

    // 9. Enter / Shift+Enter / Alt+Enter / Delete on focused item (or non-batch marquee selection)
    if !non_grid && !app.browsing.selected.is_empty() {
        if ui.key_pressed(Key::Delete) && !ui.input().command && !any_alt && !ui.input().shift {
            app.main_view.batch_popover_open = false;
            app.main_view.batch_error.clear();
            app.main_view.batch_confirm = true;
            return;
        }
    } else if !non_grid && app.main_view.selected_id != 0 {
        let id = app.main_view.selected_id;
        let alt_enter = shortcuts.iter().any(|s| {
            s.key == KeyCode::Named(Key::Enter) && s.mods.alt && !s.mods.ctrl && !s.mods.shift
        });
        let shift_enter = shortcuts.iter().any(|s| {
            s.key == KeyCode::Named(Key::Enter) && s.mods.shift && !s.mods.ctrl && !s.mods.alt
        });
        let plain_enter =
            ui.key_pressed(Key::Enter) && !ui.input().command && !any_alt && !ui.input().shift;

        if alt_enter {
            let _ = ui.take_key(Key::Enter);
            if !is_entry_linked(app, id) {
                emit(app, UiCommand::OpenEditor(id));
            }
            return;
        }
        if shift_enter {
            let _ = ui.take_key(Key::Enter);
            emit(
                app,
                UiCommand::LaunchEntry {
                    id,
                    elevated: true,
                    confirmed: false,
                },
            );
            return;
        }
        if plain_enter {
            emit(
                app,
                UiCommand::LaunchEntry {
                    id,
                    elevated: false,
                    confirmed: false,
                },
            );
            return;
        }

        if ui.key_pressed(Key::Delete) && !ui.input().command && !any_alt && !ui.input().shift {
            if !is_entry_linked(app, id)
                && let Some(entry) = app.entries.iter().find(|e| e.id == id)
            {
                app.main_view.confirm_delete = Some((id, entry.name.clone()));
            }
            return;
        }
    }

    // 10. Customizable pin shortcut (when not typing in a text input or non-grid control)
    if app.settings.pin_shortcut_enabled && !app.main_view.more_open {
        let pin_text = app.settings.pin_shortcut.clone();
        for &sc in &shortcuts {
            if ui.shortcut_pressed(sc) && shortcut_matches_pin(sc, win_held, &pin_text, non_grid) {
                emit(app, UiCommand::TogglePin);
                return;
            }
        }
    }

    // 11. Type-to-search when browsing
    if app.settings.type_to_search
        && !app.main_view.more_open
        && let Some(seed) =
            extract_type_search_seed(&ui.input().text, ui.input().command, any_alt, win_held)
    {
        let owned = seed.to_string();
        ui.clear_text();
        open_search_with_text(app, owned);
    }
}

fn handle_escape(app: &mut CpuiApp, ui: &mut Ui<'_>) {
    let _ = ui.take_key(Key::Escape);
    match resolve_escape_layer(&app.main_view, !app.browsing.selected.is_empty()) {
        EscapeAction::CancelledDrag => {
            app.main_view.drag.cancel();
        }
        EscapeAction::ClosedModal => {
            if app.main_view.confirm_link.is_some() {
                app.main_view.confirm_link = None;
            } else if app.main_view.confirm_action.is_some() {
                app.main_view.confirm_action = None;
            } else if app.main_view.relocate_notice.is_some() {
                app.main_view.relocate_notice = None;
            } else if app.main_view.delete_collection.is_some() {
                app.main_view.delete_collection = None;
            } else if app.main_view.confirm_delete.is_some() {
                app.main_view.confirm_delete = None;
            } else if app.main_view.batch_target_open {
                app.main_view.batch_target_open = false;
                app.main_view.batch_error.clear();
            } else if app.main_view.batch_confirm {
                app.main_view.batch_confirm = false;
                app.main_view.batch_error.clear();
            }
        }
        EscapeAction::ClosedBatchPopover => {
            app.main_view.batch_popover_open = false;
        }
        EscapeAction::CancelledInlineName => {
            emit(app, UiCommand::CancelInlineName);
        }
        EscapeAction::ClosedSearch => {
            close_search_and_restore(app);
            ui.clear_focus();
        }
        EscapeAction::ExitedBatchMode => {
            exit_batch_mode(app);
        }
        EscapeAction::ClearedSelection => {
            app.main_view.selected_id = 0;
            app.main_view.keyboard_focus = false;
            app.main_view.nav_focus = None;
            app.browsing.clear_selection();
        }
        EscapeAction::DelegateCollapseOrHide => {
            emit(app, UiCommand::CollapseOrHideOnEscape);
        }
    }
}

fn handle_modal_pre_render_keys(app: &mut CpuiApp, ui: &mut Ui<'_>) {
    if app.main_view.batch_target_open {
        let nodes = super::overlays::build_destination_nodes(app);
        let dir = if ui.key_pressed(Key::Down) {
            let _ = ui.take_key(Key::Down);
            Some(1)
        } else if ui.key_pressed(Key::Up) {
            let _ = ui.take_key(Key::Up);
            Some(-1)
        } else if ui.key_pressed(Key::Right) {
            let _ = ui.take_key(Key::Right);
            Some(2)
        } else if ui.key_pressed(Key::Left) {
            let _ = ui.take_key(Key::Left);
            Some(-2)
        } else {
            None
        };
        if let Some(d) = dir
            && let Some(step) = step_destination_tree(&nodes, app.main_view.batch_tree_cursor, d)
        {
            match step {
                TreeKeyStep::Cursor { next, row_id, leaf } => {
                    app.main_view.batch_tree_cursor = next;
                    if leaf {
                        app.main_view.batch_destination = row_id;
                        app.main_view.batch_error.clear();
                    }
                }
                TreeKeyStep::ToggleGroup(gid) => {
                    if !app.main_view.batch_expanded.remove(&gid) {
                        app.main_view.batch_expanded.insert(gid);
                    }
                }
                TreeKeyStep::ActivateLeaf(cid) => {
                    app.main_view.batch_destination = cid;
                    super::overlays::execute_batch_move_or_copy(app);
                }
            }
        }
    }
}

/// Handles layered Escape and modal default Enter/Space AFTER widgets, `ui.select` dropdowns,
/// and modal buttons have rendered.
///
/// Any open CPUI popup/select claims `Key::Escape` during render, and any focused modal button,
/// checkbox, or select claims `Key::Enter` / `Key::Space` during render (`ui.key_pressed(...)`
/// returns `false`), preventing destructive accidental confirms when Cancel/Close is focused.
pub(super) fn handle_post_render_keys(
    app: &mut CpuiApp,
    ui: &mut Ui<'_>,
    composing_blocked: bool,
    before: PostRenderKeyContext,
) {
    if composing_blocked {
        return;
    }

    if before.tools_open {
        if app.tools_state.any_open() && ui.key_pressed(Key::Escape) {
            let _ = ui.take_key(Key::Escape);
            crate::views::tools_view::close_all_and_cleanup(app);
        }
        return;
    }

    if ui.key_pressed(Key::Escape) {
        handle_escape(app, ui);
        return;
    }

    if before.batch_target_open && app.main_view.batch_target_open {
        let activate = if ui.key_pressed(Key::Enter) {
            let _ = ui.take_key(Key::Enter);
            true
        } else if ui.key_pressed(Key::Space) {
            let _ = ui.take_key(Key::Space);
            true
        } else {
            false
        };
        if activate {
            let nodes = super::overlays::build_destination_nodes(app);
            if let Some(step) = step_destination_tree(&nodes, app.main_view.batch_tree_cursor, 0) {
                match step {
                    TreeKeyStep::ToggleGroup(gid) => {
                        if !app.main_view.batch_expanded.remove(&gid) {
                            app.main_view.batch_expanded.insert(gid);
                        }
                    }
                    TreeKeyStep::ActivateLeaf(cid) => {
                        app.main_view.batch_destination = cid;
                        super::overlays::execute_batch_move_or_copy(app);
                    }
                    TreeKeyStep::Cursor { .. } => {}
                }
            }
        }
        return;
    }

    if before.confirm_delete
        && let Some((id, _)) = app.main_view.confirm_delete.clone()
    {
        if ui.key_pressed(Key::Enter) {
            let _ = ui.take_key(Key::Enter);
            app.main_view.confirm_delete = None;
            remove_entries_with_undo(app, &[id]);
        }
        return;
    }

    if before.confirm_action && app.main_view.confirm_action.is_some() && ui.key_pressed(Key::Enter)
    {
        let _ = ui.take_key(Key::Enter);
        emit(app, UiCommand::ConfirmDestructiveAction);
        return;
    }

    if before.batch_confirm && app.main_view.batch_confirm && ui.key_pressed(Key::Enter) {
        let _ = ui.take_key(Key::Enter);
        super::overlays::execute_batch_delete(app);
        return;
    }

    if before.delete_collection
        && app.main_view.delete_collection.is_some()
        && ui.key_pressed(Key::Enter)
    {
        let _ = ui.take_key(Key::Enter);
        super::overlays::commit_delete_collection(app);
    }
}

fn handle_search_keys(app: &mut CpuiApp, ui: &mut Ui<'_>, shortcuts: &[Shortcut]) {
    if !app.search_results.is_empty() {
        let down_ok = app.main_view.search_input_focused || ui.key_pressed(Key::Down);
        if down_ok && ui.take_key(Key::Down) {
            if let Some(next) =
                step_search_selection(&app.search_results, app.main_view.selected_id, true)
            {
                app.main_view.selected_id = next;
                app.main_view.reveal_selected_search = true;
            }
            return;
        }
        let up_ok = app.main_view.search_input_focused || ui.key_pressed(Key::Up);
        if up_ok && ui.take_key(Key::Up) {
            if let Some(next) =
                step_search_selection(&app.search_results, app.main_view.selected_id, false)
            {
                app.main_view.selected_id = next;
                app.main_view.reveal_selected_search = true;
            }
            return;
        }
    }

    let id = app.main_view.selected_id;
    if id == 0 || !app.search_results.contains(&id) {
        return;
    }

    if app.main_view.batch_mode {
        if !app.main_view.search_input_focused
            && !ui.input().command
            && (ui.key_pressed(Key::Enter) || ui.key_pressed(Key::Space))
        {
            let selectable = selectable_ids_for_view(app);
            if selectable.contains(&id) {
                app.browsing.toggle(id, ui.input().shift, &selectable);
            }
        }
        return;
    }

    let alt_enter = shortcuts.iter().any(|s| {
        s.key == KeyCode::Named(Key::Enter) && s.mods.alt && !s.mods.ctrl && !s.mods.shift
    });
    let shift_enter = shortcuts.iter().any(|s| {
        s.key == KeyCode::Named(Key::Enter) && s.mods.shift && !s.mods.ctrl && !s.mods.alt
    });

    if alt_enter {
        let _ = ui.take_key(Key::Enter);
        if !is_entry_linked(app, id) {
            emit(app, UiCommand::OpenEditor(id));
        }
        return;
    }
    if shift_enter {
        let _ = ui.take_key(Key::Enter);
        emit(
            app,
            UiCommand::LaunchEntry {
                id,
                elevated: true,
                confirmed: false,
            },
        );
        return;
    }
    if ui.key_pressed(Key::F2) && !ui.input().command && !ui.input().shift {
        if !is_entry_linked(app, id) {
            emit(app, UiCommand::OpenEditor(id));
        }
        return;
    }
    // Plain Enter when search input is NOT focused launches the selected search result.
    // (When search input IS focused, `input_resp.submitted() && !composing` handles Enter.)
    if !app.main_view.search_input_focused && ui.key_pressed(Key::Enter) && !ui.input().command {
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

pub(super) fn is_entry_linked(app: &CpuiApp, entry_id: i64) -> bool {
    app.icon_index
        .get(&entry_id)
        .and_then(|slot| app.entries.get(slot.index))
        .is_some_and(|e| app.settings.is_linked_category(e.collection_id))
}

/// Ensures `search_scope` never stays on `SearchScope::Category` in waterfall mode.
pub(super) fn normalize_search_scope(app: &mut CpuiApp) {
    if app.settings.hide_category_rail && app.main_view.search_scope == SearchScope::Category {
        app.main_view.search_scope = SearchScope::Group;
    }
}

/// Helper used by both chrome & menus to validate entering batch mode cleanly.
pub(super) fn try_enter_batch_mode(app: &mut CpuiApp) {
    if app.editor_state.open || app.importing || app.file_dialog_open() {
        return;
    }
    if !app.settings.hide_category_rail && app.settings.is_linked_category(app.collection) {
        app.status(i18n::t(
            "关联文件夹分类为只读镜像，不支持多选整理",
            "Linked folder category is a read-only mirror; batch editing is disabled",
        ));
        return;
    }
    enter_batch_mode(app);
}

#[allow(dead_code)]
pub(super) fn trigger_collection_delete_dialog(app: &mut CpuiApp, id: i64) {
    open_delete_collection_modal(app, id);
}
