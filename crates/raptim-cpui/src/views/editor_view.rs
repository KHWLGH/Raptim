//! Full M4 EditorWindow view: Fluent chrome, all 8 `Target` kinds, expandable Group -> Category
//! tree (rejecting read-only linked-folder subcategories), grouped 42-item `SystemAction` picker
//! with live vector previews, searchable AUMID installed-app picker, async PE icon library
//! gallery, keystroke modifier/paste parser, URL auto-switch + post-save favicon fetch, unified
//! `Store` validation & `dup_key` parity, and unsaved-changes discard protection.

mod logic;
mod modals;

use crate::state::{AppEvent, CpuiApp};
use crate::theme::FluentPalette;
use crate::ui_helpers;
use cpui::{Bitmap, CursorIcon, IconName, Key, KeyCode, Scrollbar, Ui};
use logic::{
    KeystrokeCapture, PeIconItem, TreeKeyStep, build_category_tree_nodes,
    build_entry_draft_unchecked, builtin_system_action_hint, capture_keystroke,
    detect_target_kind_for_path, first_regular_category, icon_reset_button_label,
    is_default_system_action_name, is_editor_dirty, is_supported_drop_icon_file,
    is_valid_editable_category, keystroke_tokens, keystroke_value, kind_accent_color,
    kind_fallback_icon, kind_options, maybe_auto_switch_url, merge_keystroke_text,
    prepare_entry_for_save, resolve_icon_initial_dir, resolve_target_pe_path,
    should_extract_local_icon, should_fetch_url_favicon, show_mode_options, step_category_tree,
    system_icon_dll,
};
use raptim_core::{
    hotkey::{self, KeystrokeInput},
    i18n, icons,
    model::{Entry, ShowMode, SystemAction, Target, normalize_url, validate_name},
    paths, platform,
};
use std::{collections::HashSet, path::PathBuf};

/// Editor child window state (all pre-existing `pub` fields preserved for `state.rs`/`dock_loop.rs`).
#[derive(Default)]
#[allow(dead_code)]
pub struct EditorState {
    pub open: bool,
    pub editing_id: i64,
    pub generation: u64,
    pub dirty: bool,
    pub name: String,
    pub target: String,
    pub aliases: String,
    pub notes: String,
    pub kind: i32,
    pub collection_id: i64,
    pub error: String,
    pub discard_confirm: bool,
    pub icon_bytes: Vec<u8>,
    pub icon_bitmap: Option<Bitmap>,

    // Typed target fields & hydration snapshot (hydrated on `generation != hydrated_generation`)
    hydrated_generation: u64,
    original: Option<Entry>,
    position: i64,
    arguments: String,
    working_dir: String,
    elevated: bool,
    show_mode: i32,
    system_action_index: i32,
    key_ctrl: bool,
    key_alt: bool,
    key_shift: bool,
    key_win: bool,
    key_input: String,
    pub recording_keystroke: bool,
    key_picker_open: bool,

    // Async icon extraction & save state
    icon_attempted: bool,
    icon_pending: bool,
    icon_epoch: u64,
    force_favicon_refetch: bool,
    saving: bool,
    was_composing: bool,
    last_scale_factor: f32,

    // Expandable Category Tree overlay
    collection_open: bool,
    collection_expanded: HashSet<i64>,
    collection_cursor: usize,

    // Grouped SystemAction picker overlay
    action_picker_open: bool,
    action_filter: String,
    focus_action_filter_next: bool,

    // Installed AUMID app picker overlay
    picker_open: bool,
    picker_loading: bool,
    picker_epoch: u64,
    picker_filter: String,
    picker_selected_aumid: String,
    picker_selected_name: String,
    installed_apps: Vec<(String, String)>,
    focus_picker_filter_next: bool,

    // PE Icon Library gallery overlay
    icon_picker_open: bool,
    icon_picker_loading: bool,
    icon_picker_epoch: u64,
    icon_picker_source: Option<PathBuf>,
    icon_picker_error: String,
    icon_picker_items: Vec<PeIconItem>,
    icon_picker_selected: i32,
    icon_picker_reset_scroll: bool,

    // Deferred focus requests
    focus_name_next: bool,
    focus_key_input_next: bool,
}

impl EditorState {
    /// Marks editor state hydrated for headless offscreen previews so `editor_view::render`
    /// renders the populated fields directly without spawning async icon extraction threads.
    #[inline(never)]
    pub fn mark_preview_hydrated(&mut self) {
        self.hydrated_generation = self.generation;
        self.focus_name_next = false;
        self.focus_key_input_next = false;
        self.focus_action_filter_next = false;
        self.focus_picker_filter_next = false;
    }

    /// Populates program/shortcut launch fields for headless offscreen previews.
    #[inline(never)]
    pub fn set_preview_program_fields(
        &mut self,
        arguments: String,
        working_dir: String,
        elevated: bool,
        show_mode: i32,
    ) {
        self.arguments = arguments;
        self.working_dir = working_dir;
        self.elevated = elevated;
        self.show_mode = show_mode;
    }

    /// Populates system action fields for headless offscreen previews.
    #[inline(never)]
    pub fn set_preview_system_action(&mut self, action: SystemAction) {
        self.kind = 6;
        self.target = action.code().to_string();
        self.system_action_index = action.index() as i32;
    }

    /// Populates keystroke fields for headless offscreen previews.
    #[inline(never)]
    pub fn set_preview_keystroke(
        &mut self,
        win: bool,
        ctrl: bool,
        alt: bool,
        shift: bool,
        key: String,
    ) {
        self.kind = 7;
        self.key_win = win;
        self.key_ctrl = ctrl;
        self.key_alt = alt;
        self.key_shift = shift;
        self.key_input = key;
    }

    /// Opens the expandable category tree overlay for headless offscreen previews.
    #[inline(never)]
    pub fn open_preview_collection_tree(&mut self, expanded: HashSet<i64>, cursor: usize) {
        self.collection_expanded = expanded;
        self.collection_cursor = cursor;
        self.collection_open = true;
    }

    /// Opens the installed-app AUMID picker overlay for headless offscreen previews.
    #[inline(never)]
    pub fn open_preview_app_picker(&mut self, apps: Vec<(String, String)>, selected_index: usize) {
        self.installed_apps = apps;
        if let Some((aumid, name)) = self.installed_apps.get(selected_index) {
            self.picker_selected_aumid = aumid.clone();
            self.picker_selected_name = name.clone();
        }
        self.picker_loading = false;
        self.picker_filter.clear();
        self.picker_open = true;
    }

    /// Opens the EXE/DLL icon library gallery overlay for headless offscreen previews.
    #[inline(never)]
    pub fn open_preview_icon_picker(
        &mut self,
        source: PathBuf,
        icons: Vec<(i32, Bitmap)>,
        selected_index: i32,
    ) {
        self.icon_picker_source = Some(source);
        self.icon_picker_items = icons
            .into_iter()
            .map(|(index, bitmap)| PeIconItem { index, bitmap })
            .collect();
        self.icon_picker_selected = selected_index;
        self.icon_picker_loading = false;
        self.icon_picker_error.clear();
        self.icon_picker_open = true;
    }

    fn any_overlay_open(&self) -> bool {
        self.discard_confirm
            || self.collection_open
            || self.action_picker_open
            || self.key_picker_open
            || self.icon_picker_open
            || self.picker_open
    }

    fn reset_transient_overlays(&mut self) {
        self.discard_confirm = false;
        self.collection_open = false;
        self.collection_expanded.clear();
        self.collection_cursor = 0;
        self.action_picker_open = false;
        self.action_filter.clear();
        self.focus_action_filter_next = false;
        self.recording_keystroke = false;
        self.key_picker_open = false;
        self.picker_open = false;
        self.picker_loading = false;
        self.picker_epoch = self.picker_epoch.wrapping_add(1);
        self.picker_filter.clear();
        self.picker_selected_aumid.clear();
        self.picker_selected_name.clear();
        self.installed_apps.clear();
        self.installed_apps.shrink_to_fit();
        self.focus_picker_filter_next = false;
        self.icon_picker_open = false;
        self.icon_picker_loading = false;
        self.icon_picker_epoch = self.icon_picker_epoch.wrapping_add(1);
        self.icon_picker_source = None;
        self.icon_picker_error.clear();
        self.icon_picker_items.clear();
        self.icon_picker_items.shrink_to_fit();
        self.icon_picker_selected = -1;
        self.icon_picker_reset_scroll = false;
        self.icon_epoch = self.icon_epoch.wrapping_add(1);
        self.icon_pending = false;
        self.icon_attempted = false;
        self.force_favicon_refetch = false;
        self.saving = false;
        self.was_composing = false;
        self.focus_key_input_next = false;
    }
}

/// Hydrates full typed target fields and original dirty-tracking snapshot whenever
/// `dock_loop.rs::open_editor` bumps `editor_state.generation`.
fn hydrate_if_needed(app: &mut CpuiApp) {
    if app.editor_state.hydrated_generation == app.editor_state.generation {
        return;
    }
    app.editor_state.hydrated_generation = app.editor_state.generation;
    app.editor_state.reset_transient_overlays();
    app.editor_state.error.clear();
    app.editor_state.focus_name_next = true;

    let editing_id = app.editor_state.editing_id;
    let existing = if editing_id != 0 {
        app.entries.iter().find(|e| e.id == editing_id).cloned()
    } else {
        None
    };

    if let Some(entry) = existing {
        app.editor_state.position = entry.position;
        app.editor_state.arguments.clear();
        app.editor_state.working_dir.clear();
        app.editor_state.elevated = false;
        app.editor_state.show_mode = 0;
        app.editor_state.system_action_index = 0;
        app.editor_state.key_ctrl = false;
        app.editor_state.key_alt = false;
        app.editor_state.key_shift = false;
        app.editor_state.key_win = false;
        app.editor_state.key_input.clear();

        match &entry.target {
            Target::Program {
                path,
                arguments,
                working_dir,
                elevated,
                show,
            } => {
                app.editor_state.target = path.clone();
                app.editor_state.arguments = arguments.clone();
                app.editor_state.working_dir = working_dir.clone();
                app.editor_state.elevated = *elevated;
                app.editor_state.show_mode = show.index();
            }
            Target::File { path } | Target::Folder { path } => {
                app.editor_state.target = path.clone();
            }
            Target::Url { url } => {
                app.editor_state.target = url.clone();
            }
            Target::Shortcut { path, show } => {
                app.editor_state.target = path.clone();
                app.editor_state.show_mode = show.index();
            }
            Target::App { aumid } => {
                app.editor_state.target = aumid.clone();
            }
            Target::SystemAction { action } => {
                app.editor_state.target = action.code().to_string();
                app.editor_state.system_action_index = action.index() as i32;
            }
            Target::Keystroke { keys } => {
                let parsed = KeystrokeInput::from_keys(keys);
                app.editor_state.key_ctrl = parsed.ctrl;
                app.editor_state.key_alt = parsed.alt;
                app.editor_state.key_shift = parsed.shift;
                app.editor_state.key_win = parsed.win;
                app.editor_state.key_input = parsed.primary;
                app.editor_state.target = keys.clone();
            }
        }
        // Only keep custom icon bitmap when real custom icon bytes exist; SystemAction falls back
        // to live `icon_store.get_system_action_bitmap` during render so switching action updates it.
        app.editor_state.icon_bitmap = crate::icons::display_bitmap(&app.editor_state.icon_bytes);
        let snapshot = build_entry_draft_unchecked(&app.editor_state);
        app.editor_state.original = Some(snapshot);

        if app.settings.is_linked_category(entry.collection_id) {
            app.editor_state.error = i18n::t(
                "关联文件夹分类为只读镜像，不支持编辑项目",
                "Linked folder categories are read-only mirrors; items cannot be edited.",
            )
            .into();
        } else if !matches!(app.editor_state.kind, 3 | 6 | 7)
            && app.editor_state.icon_bytes.is_empty()
            && !app.editor_state.target.trim().is_empty()
        {
            extract_local_icon_preview(app, true);
        }
    } else {
        app.editor_state.editing_id = 0;
        app.editor_state.position = app.entries.len() as i64;
        app.editor_state.arguments.clear();
        app.editor_state.working_dir.clear();
        app.editor_state.elevated = false;
        app.editor_state.show_mode = ShowMode::Normal.index();
        app.editor_state.system_action_index = 0;
        app.editor_state.key_ctrl = false;
        app.editor_state.key_alt = false;
        app.editor_state.key_shift = false;
        app.editor_state.key_win = false;
        app.editor_state.key_input.clear();
        app.editor_state.icon_bytes.clear();
        app.editor_state.icon_bitmap = None;

        if !is_valid_editable_category(
            &app.collections,
            &app.settings,
            app.editor_state.collection_id,
        ) {
            if let Some(fallback) = first_regular_category(&app.collections, &app.settings) {
                app.editor_state.collection_id = fallback;
            } else {
                app.editor_state.error = i18n::t(
                    "所有子分类均已关联文件夹，请先新建普通子分类",
                    "All subcategories are linked to folders; create a regular category first.",
                )
                .into();
            }
        }
        let snapshot = build_entry_draft_unchecked(&app.editor_state);
        app.editor_state.original = Some(snapshot);
    }

    app.editor_state.dirty = false;
}

/// Main EditorWindow render entry point called from `views::render_window`.
#[inline(never)]
pub fn render(app: &mut CpuiApp, ui: &mut Ui<'_>) {
    hydrate_if_needed(app);

    let dark = ui.theme().is_dark();
    let palette = FluentPalette::for_mode(dark, ui.zoom());
    let editing = app.editor_state.editing_id != 0;
    let title = if editing {
        i18n::t("编辑项目", "Edit Item")
    } else {
        i18n::t("添加项目", "Add Item")
    };
    ui.set_title(title);

    app.editor_state.dirty = is_editor_dirty(&app.editor_state);

    // Track IME composition across frames so Enter on the exact commit frame never saves or
    // triggers shortcuts prematurely.
    let composing = !ui.input().preedit.is_empty();
    let composing_blocked =
        composing || (app.editor_state.was_composing && !ui.input().text.is_empty());
    let any_overlay = app.editor_state.any_overlay_open();
    let collection_open_before = app.editor_state.collection_open;
    let was_recording = app.editor_state.recording_keystroke;
    app.editor_state.last_scale_factor = ui.scale_factor();

    // Handle drag-and-drop of an image or PE icon container onto the editor window.
    if !ui.dropped_files().is_empty() {
        let dropped = ui.dropped_files().to_vec();
        apply_dropped_icon_paths(app, &dropped);
    }

    // Handle Keystroke recording before Ctrl+Enter save so Ctrl+Enter itself can be captured.
    // Otherwise handle Ctrl+Enter and arrow keys inside the category tree modal. Escape and
    // modal Enter are handled AFTER rendering so open popups and focused Cancel buttons win.
    if !composing_blocked {
        if app.editor_state.recording_keystroke {
            ui.clear_focus();
            if any_overlay || app.editor_state.kind != 7 || app.editor_state.saving {
                app.editor_state.recording_keystroke = false;
                app.defer_control(|app, _| app.sync_summon_inputs());
            } else if let Some(&sc) = ui.input().shortcuts.first() {
                let native_mods = platform::key_modifiers();
                match capture_keystroke(sc, native_mods) {
                    KeystrokeCapture::Cancel => {
                        app.editor_state.recording_keystroke = false;
                        let _ = ui.take_key(Key::Escape);
                        app.defer_control(|app, _| app.sync_summon_inputs());
                    }
                    KeystrokeCapture::Captured {
                        ctrl,
                        alt,
                        shift,
                        win,
                        primary,
                    } => {
                        if let KeyCode::Named(key) = sc.key {
                            let _ = ui.take_key(key);
                        }
                        app.editor_state.key_ctrl = ctrl;
                        app.editor_state.key_alt = alt;
                        app.editor_state.key_shift = shift;
                        app.editor_state.key_win = win;
                        app.editor_state.key_input = primary;
                        app.editor_state.error.clear();
                        app.editor_state.recording_keystroke = false;
                        app.defer_control(|app, _| app.sync_summon_inputs());
                    }
                    KeystrokeCapture::Ignore => {}
                }
            }
        } else {
            let ctrl_enter = ui
                .input()
                .shortcuts
                .iter()
                .any(|s| s.key == KeyCode::Named(Key::Enter) && s.mods.ctrl && !s.mods.alt);
            if ctrl_enter && !any_overlay && !app.editor_state.saving && !app.file_dialog_open() {
                ui.take_key(Key::Enter);
                save_editor(app);
            }

            if app.editor_state.collection_open {
                if ui.key_pressed(Key::Up) {
                    ui.take_key(Key::Up);
                    step_category_modal_key(app, -1);
                } else if ui.key_pressed(Key::Down) {
                    ui.take_key(Key::Down);
                    step_category_modal_key(app, 1);
                } else if ui.key_pressed(Key::Right) {
                    ui.take_key(Key::Right);
                    step_category_modal_key(app, 2);
                } else if ui.key_pressed(Key::Left) {
                    ui.take_key(Key::Left);
                    step_category_modal_key(app, -2);
                }
            }
        }
    }

    let any_overlay = app.editor_state.any_overlay_open();
    let label_width = if i18n::is_en() { 78.0 } else { 56.0 };
    let icon_edge = icons::target_physical_edge(22, ui.scale_factor());
    let pe_preview_edge = icons::target_physical_edge(32, ui.scale_factor()).clamp(32, 64);

    // Pre-fetch SystemAction bitmap before borrowing `&mut app.editor_state` inside closures.
    let current_sys_action = SystemAction::from_index(app.editor_state.system_action_index);
    let system_action_preview_bmp = (app.editor_state.kind == 6).then(|| {
        app.icon_store
            .get_system_action_bitmap(current_sys_action, icon_edge)
    });
    let system_action_row_bmp = (app.editor_state.kind == 6).then(|| {
        let small_edge = icons::target_physical_edge(18, ui.scale_factor());
        app.icon_store
            .get_system_action_bitmap(current_sys_action, small_edge)
    });

    let category_valid = is_valid_editable_category(
        &app.collections,
        &app.settings,
        app.editor_state.collection_id,
    );
    let category_is_linked = app
        .settings
        .is_linked_category(app.editor_state.collection_id);
    let category_display = {
        let name = app.collection_name(app.editor_state.collection_id);
        if name.is_empty() {
            i18n::t("请选择分类", "Choose category").to_string()
        } else if category_is_linked {
            format!("{name} ({})", i18n::t("只读关联目录", "Read-only linked"))
        } else {
            name.to_string()
        }
    };

    let actions = render_form_shell(
        &mut app.editor_state,
        ui,
        &palette,
        title,
        editing,
        composing_blocked,
        any_overlay,
        label_width,
        category_valid,
        &category_display,
        system_action_preview_bmp.as_ref(),
        system_action_row_bmp.as_ref(),
    );

    // Apply form reactions collected during render
    if let Some(new_kind) = actions.kind_changed_to {
        app.editor_state.error.clear();
        app.editor_state.icon_attempted = false;
        if new_kind != 3 {
            app.editor_state.force_favicon_refetch = false;
        }
        if new_kind != 7 && app.editor_state.recording_keystroke {
            app.editor_state.recording_keystroke = false;
            app.defer_control(|app, _| app.sync_summon_inputs());
        }
        if new_kind == 6 {
            let action = SystemAction::from_index(app.editor_state.system_action_index);
            select_system_action(app, action);
        }
    }
    if actions.recording_changed {
        app.defer_control(|app, _| app.sync_summon_inputs());
    }
    if actions.target_edited {
        app.editor_state.error.clear();
        app.editor_state.icon_attempted = false;
        if !composing_blocked {
            let _ = maybe_auto_switch_url(
                editing,
                &mut app.editor_state.kind,
                &app.editor_state.target,
            );
        }
    }
    if actions.keystroke_edited || actions.keystroke_realigned {
        app.editor_state.error.clear();
    }
    if let Some(relative) = actions.convert_path {
        convert_editor_path(app, relative);
    }
    if actions.browse_icon {
        start_browse_icon(app, pe_preview_edge);
    } else if actions.open_icon_library {
        open_icon_picker(app, pe_preview_edge);
    } else if actions.default_icon {
        reset_to_default_icon(app);
    } else if actions.open_category {
        open_category_picker(app);
    } else if actions.open_system_action {
        app.editor_state.action_filter.clear();
        app.editor_state.action_picker_open = true;
        app.editor_state.focus_action_filter_next = true;
    } else if actions.open_key_picker {
        if app.editor_state.recording_keystroke {
            app.editor_state.recording_keystroke = false;
            app.defer_control(|app, _| app.sync_summon_inputs());
        }
        app.editor_state.key_picker_open = true;
    } else if actions.browse_target {
        start_browse_target(app);
    } else if actions.browse_working_dir {
        start_browse_working_dir(app);
    } else if actions.open_app_picker {
        open_app_picker(app);
    } else if actions.save {
        save_editor(app);
    } else if actions.cancel {
        request_cancel(app);
    }

    // Recompute dirty state after mutations so overlays see exact dirty status.
    app.editor_state.dirty = is_editor_dirty(&app.editor_state);

    // Render active modal overlay on top of full-window scrim.
    if app.editor_state.any_overlay_open() {
        modals::render_active_modal(app, ui, &palette);
    }

    // Handle modal default Enter and top-level Escape AFTER rendering widgets and modals so open
    // `ui.select` dropdowns consume Escape first and focused modal Cancel/Close buttons consume
    // Enter before any default confirm runs.
    if !composing_blocked && !was_recording && !app.editor_state.recording_keystroke {
        if collection_open_before && app.editor_state.collection_open && ui.key_pressed(Key::Enter)
        {
            let _ = ui.take_key(Key::Enter);
            step_category_modal_key(app, 0);
        } else if ui.key_pressed(Key::Escape) {
            let _ = ui.take_key(Key::Escape);
            if app.editor_state.any_overlay_open() {
                close_top_overlay(app);
            } else {
                request_cancel(app);
            }
        }
    }

    app.editor_state.dirty = is_editor_dirty(&app.editor_state);
    app.editor_state.was_composing = composing || actions.ime_active;
}

#[derive(Default)]
struct FormActions {
    cancel: bool,
    save: bool,
    browse_icon: bool,
    open_icon_library: bool,
    default_icon: bool,
    open_category: bool,
    open_system_action: bool,
    open_key_picker: bool,
    recording_changed: bool,
    browse_target: bool,
    browse_working_dir: bool,
    open_app_picker: bool,
    convert_path: Option<bool>,
    kind_changed_to: Option<i32>,
    target_edited: bool,
    keystroke_edited: bool,
    keystroke_realigned: bool,
    ime_active: bool,
}

#[inline(never)]
#[allow(clippy::too_many_arguments)]
fn render_form_shell(
    state: &mut EditorState,
    ui: &mut Ui<'_>,
    palette: &FluentPalette,
    title: &str,
    editing: bool,
    composing: bool,
    any_overlay: bool,
    label_width: f32,
    category_valid: bool,
    category_display: &str,
    system_action_preview_bmp: Option<&Bitmap>,
    system_action_row_bmp: Option<&Bitmap>,
) -> FormActions {
    let mut actions = FormActions::default();
    let current_sys_action = SystemAction::from_index(state.system_action_index);

    ui.column()
        .fill()
        .bg(palette.navigation)
        .border(palette.hairline, palette.stroke)
        .disabled(any_overlay)
        .children(|ui| {
            // Custom Fluent draggable titlebar (flows seamlessly into form cards with no divider)
            ui.row()
                .w_fill()
                .h(36)
                .px(14)
                .py(4)
                .gap(8)
                .items_center()
                .drag_window()
                .children(|ui| {
                    ui_helpers::text_truncate(ui, title, 14.0, true, palette.foreground);
                    let close_label = i18n::t("关闭", "Close");
                    if ui_helpers::chrome_icon_button(
                        ui,
                        palette,
                        IconName::Close,
                        close_label,
                        false,
                        true,
                        true,
                    )
                    .clicked()
                    {
                        actions.cancel = true;
                    }
                });

            // Scrollable form body + inline error banner (outer pr(5) keeps the 14 DIP scrollbar
            // gutter cleanly clear of the 5 DIP native right resize edge).
            ui.column().fill().pr(5).children(|ui| {
                ui.scroll()
                    .fill()
                    .pl(14)
                    .pr(0)
                    .pt(2)
                    .pb(6)
                    .gap(8)
                    .scrollbar(Scrollbar::Auto)
                    .scrollbar_gutter()
                    .children(|ui| {
                        let saving = state.saving;
                        let control_border = ui.theme().border;

                        // ---------------------------------------------------------
                        // Card 1: Basic Info
                        // ---------------------------------------------------------
                        render_card(ui, palette, i18n::t("基本信息", "Basics"), |ui| {
                            // Name row
                            field_row(ui, palette, label_width, i18n::t("名称", "Name"), |ui| {
                                let resp = ui
                                    .text_input(&mut state.name)
                                    .placeholder(i18n::t("项目名称", "Item name"))
                                    .disabled(saving)
                                    .w_fill()
                                    .response();
                                let field_ime = ui
                                    .ime_on(&resp)
                                    .is_some_and(|ime| !ime.preedit().is_empty());
                                actions.ime_active |= field_ime;
                                if std::mem::take(&mut state.focus_name_next) {
                                    ui.focus(&resp);
                                }
                                if resp.changed() {
                                    state.error.clear();
                                }
                                if resp.submitted()
                                    && !composing
                                    && !field_ime
                                    && !any_overlay
                                    && !saving
                                {
                                    actions.save = true;
                                }
                            });

                            // Icon row
                            field_row(ui, palette, label_width, i18n::t("图标", "Icon"), |ui| {
                                ui.row().w_fill().gap(5).items_center().children(|ui| {
                                    // Compact 28x28 icon preview box with 22x22 inner icon
                                    ui.column()
                                        .size(28, 28)
                                        .center()
                                        .bg(palette.navigation)
                                        .border(palette.hairline, palette.subtle_stroke)
                                        .rounded(palette.radius_sm)
                                        .children(|ui| {
                                            if !state.icon_bytes.is_empty()
                                                && let Some(bmp) = &state.icon_bitmap
                                            {
                                                ui.image(bmp).size(22, 22);
                                            } else if let Some(bmp) = system_action_preview_bmp {
                                                ui.image(bmp).size(22, 22);
                                            } else {
                                                ui.icon(kind_fallback_icon(state.kind))
                                                    .size(20)
                                                    .text_color(kind_accent_color(
                                                        state.kind, palette,
                                                    ));
                                            }
                                        });

                                    if ui
                                        .button(i18n::t("选择文件", "Browse"))
                                        .outline()
                                        .w_fill()
                                        .disabled(saving)
                                        .clicked()
                                    {
                                        actions.browse_icon = true;
                                    }
                                    if ui
                                        .button(i18n::t("图标库", "EXE/DLL"))
                                        .outline()
                                        .w_fill()
                                        .disabled(saving)
                                        .clicked()
                                    {
                                        actions.open_icon_library = true;
                                    }
                                    if let Some(reset_label) = icon_reset_button_label(
                                        state.kind,
                                        !state.icon_bytes.is_empty(),
                                    ) && ui
                                        .button(reset_label)
                                        .outline()
                                        .w_fill()
                                        .disabled(saving)
                                        .clicked()
                                    {
                                        actions.default_icon = true;
                                    }
                                });
                            });

                            // Target kind selector (all 8 kinds)
                            field_row(ui, palette, label_width, i18n::t("类型", "Type"), |ui| {
                                let options = kind_options();
                                if ui
                                    .select(&mut state.kind, &options)
                                    .w_fill()
                                    .disabled(saving)
                                    .changed()
                                {
                                    actions.kind_changed_to = Some(state.kind);
                                }
                            });

                            // Expandable Category Tree selector button
                            field_row(
                                ui,
                                palette,
                                label_width,
                                i18n::t("所属分类", "Category"),
                                |ui| {
                                    let border = if !category_valid {
                                        palette.danger
                                    } else {
                                        control_border
                                    };
                                    let (_, cat_resp) = ui
                                        .row()
                                        .w_fill()
                                        .h(28)
                                        .px(10)
                                        .gap(8)
                                        .items_center()
                                        .bg(palette.control_bg)
                                        .border(1, border)
                                        .rounded(palette.radius_sm)
                                        .hover(|s| s.bg(palette.hover))
                                        .children_with_response(|ui| {
                                            ui.text(category_display)
                                                .text_size(13)
                                                .text_color(if !category_valid {
                                                    palette.danger
                                                } else {
                                                    palette.foreground
                                                })
                                                .w_fill()
                                                .truncate();
                                            ui.icon(IconName::ChevronRight)
                                                .size(12)
                                                .text_color(palette.muted);
                                        });
                                    if cat_resp.hovered() {
                                        ui.set_cursor(CursorIcon::Pointer);
                                    }
                                    if cat_resp.clicked() && !saving {
                                        actions.open_category = true;
                                    }
                                },
                            );
                        });

                        // ---------------------------------------------------------
                        // Card 2: Target-Specific Fields (All 8 Kinds)
                        // ---------------------------------------------------------
                        let target_card_title = match state.kind {
                            0 | 4 => i18n::t("目标与启动", "Target & launch"),
                            _ => i18n::t("目标", "Target"),
                        };
                        let is_program = state.kind == 0;
                        render_target_card(
                            ui,
                            palette,
                            target_card_title,
                            is_program,
                            |ui| {
                                let kind = state.kind;
                                match kind {
                                    6 => {
                                        // SystemAction grouped selector with live icon preview
                                        field_row(
                                            ui,
                                            palette,
                                            label_width,
                                            i18n::t("系统功能", "Action"),
                                            |ui| {
                                                let label = current_sys_action.dropdown_label();
                                                let (_, resp) = ui
                                                    .row()
                                                    .w_fill()
                                                    .h(28)
                                                    .px(10)
                                                    .gap(8)
                                                    .items_center()
                                                    .bg(palette.control_bg)
                                                    .border(1, control_border)
                                                    .rounded(palette.radius_sm)
                                                    .hover(|s| s.bg(palette.hover))
                                                    .children_with_response(|ui| {
                                                        if let Some(bmp) = system_action_row_bmp {
                                                            ui.image(bmp).size(18, 18);
                                                        }
                                                        ui.text(&label)
                                                            .text_size(13)
                                                            .text_color(palette.foreground)
                                                            .w_fill()
                                                            .truncate();
                                                        if current_sys_action.is_destructive() {
                                                            ui.badge(i18n::t("需确认", "Confirm"))
                                                                .warning();
                                                        }
                                                        ui.icon(IconName::ChevronDown)
                                                            .size(12)
                                                            .text_color(palette.muted);
                                                    });
                                                if resp.hovered() {
                                                    ui.set_cursor(CursorIcon::Pointer);
                                                }
                                                if resp.clicked() && !saving {
                                                    actions.open_system_action = true;
                                                }
                                            },
                                        );
                                    }
                                    7 => {
                                        // Keystroke: one-click keycap recorder + bi-directional
                                        // modifier toggles + primary text input & special-key picker
                                        let tokens = keystroke_tokens(
                                            state.key_ctrl,
                                            state.key_alt,
                                            state.key_shift,
                                            state.key_win,
                                            &state.key_input,
                                        );
                                        let has_combo = !tokens.is_empty();
                                        let recording = state.recording_keystroke;
                                        field_row(
                                            ui,
                                            palette,
                                            label_width,
                                            i18n::t("快捷键", "Shortcut"),
                                            |ui| {
                                                ui.row()
                                                    .w_fill()
                                                    .gap(6)
                                                    .items_center()
                                                    .children(|ui| {
                                                        let bg = if recording {
                                                            palette.selection
                                                        } else {
                                                            palette.control_bg
                                                        };
                                                        let border = if recording {
                                                            palette.accent
                                                        } else {
                                                            control_border
                                                        };
                                                        let (_, rec_resp) = ui
                                                            .row()
                                                            .w_fill()
                                                            .h(32)
                                                            .px(10)
                                                            .gap(4)
                                                            .items_center()
                                                            .bg(bg)
                                                            .border(palette.hairline, border)
                                                            .rounded(palette.radius_sm)
                                                            .hover(|s| {
                                                                if saving || recording {
                                                                    s
                                                                } else {
                                                                    s.bg(palette.hover)
                                                                }
                                                            })
                                                            .children_with_response(|ui| {
                                                                if recording {
                                                                    ui.icon(IconName::Keyboard)
                                                                        .size(14)
                                                                        .text_color(palette.accent);
                                                                    ui.text(i18n::t(
                                                                        "请按下快捷键…（Esc 取消）",
                                                                        "Press shortcut… (Esc to cancel)",
                                                                    ))
                                                                    .text_size(12)
                                                                    .text_color(palette.accent)
                                                                    .w_fill()
                                                                    .truncate();
                                                                } else if has_combo {
                                                                    for (i, tok) in
                                                                        tokens.iter().enumerate()
                                                                    {
                                                                        if i > 0 {
                                                                            ui.text("+")
                                                                                .text_size(11)
                                                                                .text_color(
                                                                                    palette.muted,
                                                                                );
                                                                        }
                                                                        ui.row()
                                                                            .px(6)
                                                                            .py(2)
                                                                            .bg(palette.navigation)
                                                                            .border(
                                                                                palette.hairline,
                                                                                palette.stroke,
                                                                            )
                                                                            .rounded(
                                                                                palette.radius_sm,
                                                                            )
                                                                            .children(|ui| {
                                                                                ui.text(tok)
                                                                                    .mono()
                                                                                    .text_size(11.5)
                                                                                    .text_color(
                                                                                        palette
                                                                                            .foreground,
                                                                                    );
                                                                            });
                                                                    }
                                                                } else {
                                                                    ui.icon(IconName::Keyboard)
                                                                        .size(14)
                                                                        .text_color(palette.muted);
                                                                    ui.text(i18n::t(
                                                                        "点击按下录制快捷键，或使用下方组合",
                                                                        "Click to record, or compose below",
                                                                    ))
                                                                    .text_size(12)
                                                                    .text_color(palette.muted)
                                                                    .w_fill()
                                                                    .truncate();
                                                                }
                                                            });
                                                        if !saving && rec_resp.hovered() {
                                                            ui.set_cursor(CursorIcon::Pointer);
                                                            ui.tooltip(
                                                                &rec_resp,
                                                                i18n::t(
                                                                    "点击录制快捷键（系统拦截键可用下方修饰键与选择按键）",
                                                                    "Click to record shortcut (use modifiers and Keys below for OS-reserved combos)",
                                                                ),
                                                            );
                                                        }
                                                        if !saving && rec_resp.clicked() {
                                                            state.recording_keystroke = !recording;
                                                            state.error.clear();
                                                            actions.recording_changed = true;
                                                        }
                                                        let clear_tip =
                                                            i18n::t("清空", "Clear");
                                                        if ui_helpers::chrome_icon_button(
                                                            ui,
                                                            palette,
                                                            IconName::Close,
                                                            clear_tip,
                                                            false,
                                                            false,
                                                            !saving && (has_combo || recording),
                                                        )
                                                        .clicked()
                                                        {
                                                            state.key_ctrl = false;
                                                            state.key_alt = false;
                                                            state.key_shift = false;
                                                            state.key_win = false;
                                                            state.key_input.clear();
                                                            state.error.clear();
                                                            if state.recording_keystroke {
                                                                state.recording_keystroke = false;
                                                                actions.recording_changed = true;
                                                            }
                                                        }
                                                    });
                                            },
                                        );
                                        field_row(
                                            ui,
                                            palette,
                                            label_width,
                                            i18n::t("修饰键", "Modifiers"),
                                            |ui| {
                                                ui.row().w_fill().gap(5).children(|ui| {
                                                    for (label, flag) in [
                                                        ("Win", &mut state.key_win),
                                                        ("Ctrl", &mut state.key_ctrl),
                                                        ("Alt", &mut state.key_alt),
                                                        ("Shift", &mut state.key_shift),
                                                    ] {
                                                        let btn = if *flag {
                                                            ui.button(label).primary()
                                                        } else {
                                                            ui.button(label).outline()
                                                        };
                                                        if btn.w_fill().disabled(saving).clicked() {
                                                            *flag = !*flag;
                                                            state.error.clear();
                                                            if state.recording_keystroke {
                                                                state.recording_keystroke = false;
                                                                actions.recording_changed = true;
                                                            }
                                                        }
                                                    }
                                                });
                                            },
                                        );
                                        field_row(
                                            ui,
                                            palette,
                                            label_width,
                                            i18n::t("主键", "Key"),
                                            |ui| {
                                                ui.row()
                                                    .w_fill()
                                                    .gap(6)
                                                    .items_center()
                                                    .children(|ui| {
                                                        let key_resp = ui
                                                            .text_input(&mut state.key_input)
                                                            .placeholder(i18n::t(
                                                                "例如 D、F12、Space",
                                                                "e.g. D, F12, Space",
                                                            ))
                                                            .disabled(saving)
                                                            .w_fill()
                                                            .response();
                                                        let field_ime = ui
                                                            .ime_on(&key_resp)
                                                            .is_some_and(|ime| {
                                                                !ime.preedit().is_empty()
                                                            });
                                                        actions.ime_active |= field_ime;
                                                        if std::mem::take(
                                                            &mut state.focus_key_input_next,
                                                        ) {
                                                            ui.focus(&key_resp);
                                                        }
                                                        if key_resp.changed() {
                                                            actions.keystroke_edited = true;
                                                            if state.recording_keystroke {
                                                                state.recording_keystroke = false;
                                                                actions.recording_changed = true;
                                                            }
                                                            if merge_keystroke_text(
                                                                &mut state.key_ctrl,
                                                                &mut state.key_alt,
                                                                &mut state.key_shift,
                                                                &mut state.key_win,
                                                                &mut state.key_input,
                                                                composing || field_ime,
                                                            ) {
                                                                let end = state.key_input.len();
                                                                ui.select_text(
                                                                    &key_resp,
                                                                    end..end,
                                                                );
                                                                actions.keystroke_realigned = true;
                                                            }
                                                        }
                                                        if key_resp.submitted()
                                                            && !composing
                                                            && !field_ime
                                                            && !any_overlay
                                                            && !saving
                                                        {
                                                            actions.save = true;
                                                        }
                                                        if ui
                                                            .button(i18n::t("选择按键", "Keys"))
                                                            .outline()
                                                            .disabled(saving)
                                                            .clicked()
                                                        {
                                                            actions.open_key_picker = true;
                                                        }
                                                    });
                                            },
                                        );
                                        // Compact inline validation error or built-in System Action hint
                                        let preview = keystroke_value(
                                            state.key_ctrl,
                                            state.key_alt,
                                            state.key_shift,
                                            state.key_win,
                                            &state.key_input,
                                        );
                                        if !preview.is_empty() {
                                            match hotkey::parse_keystroke(&preview) {
                                                Err(err) => {
                                                    ui.row()
                                                        .w_fill()
                                                        .pl(label_width + 10.0)
                                                        .children(|ui| {
                                                            ui.text(&err)
                                                                .text_size(11)
                                                                .text_color(palette.danger);
                                                        });
                                                }
                                                Ok(sc) => {
                                                    if let Some(hint) =
                                                        builtin_system_action_hint(&sc.label)
                                                    {
                                                        ui.row()
                                                            .w_fill()
                                                            .pl(label_width + 10.0)
                                                            .children(|ui| {
                                                                ui.text(hint)
                                                                    .text_size(11)
                                                                    .text_color(palette.muted);
                                                            });
                                                    }
                                                }
                                            }
                                        }
                                    }
                                    _ => {
                                        // Program (0), File (1), Folder (2), Url (3), Shortcut (4), App (5)
                                        let target_label = match kind {
                                            3 => i18n::t("网址", "URL"),
                                            5 => i18n::t("应用标识", "App ID"),
                                            _ => i18n::t("目标路径", "Target path"),
                                        };
                                        let placeholder = match kind {
                                            3 => i18n::t(
                                                "https://example.com 或 example.com",
                                                "https://example.com or example.com",
                                            ),
                                            4 => i18n::t(
                                                "选择或输入 .lnk 快捷方式路径",
                                                "Choose or enter .lnk shortcut path",
                                            ),
                                            5 => i18n::t(
                                                "输入 AUMID 或从已安装应用选择",
                                                "Enter AUMID or choose from installed apps",
                                            ),
                                            _ => i18n::t("选择或输入目标", "Choose or enter target"),
                                        };
                                        field_row(ui, palette, label_width, target_label, |ui| {
                                            ui.row().w_fill().gap(6).items_center().children(|ui| {
                                                let t_resp = ui
                                                    .text_input(&mut state.target)
                                                    .placeholder(placeholder)
                                                    .disabled(saving)
                                                    .w_fill()
                                                    .response();
                                                let field_ime = ui
                                                    .ime_on(&t_resp)
                                                    .is_some_and(|ime| !ime.preedit().is_empty());
                                                actions.ime_active |= field_ime;
                                                if t_resp.hovered()
                                                    && !state.target.trim().is_empty()
                                                {
                                                    ui.tooltip(&t_resp, &state.target);
                                                }
                                                if t_resp.changed() {
                                                    actions.target_edited = true;
                                                }
                                                if t_resp.submitted()
                                                    && !composing
                                                    && !field_ime
                                                    && !any_overlay
                                                    && !saving
                                                {
                                                    actions.save = true;
                                                }
                                                if kind == 5 {
                                                    let pick_tip = i18n::t(
                                                        "从已安装应用选择",
                                                        "Choose from installed apps",
                                                    );
                                                    if ui_helpers::chrome_icon_button(
                                                        ui,
                                                        palette,
                                                        IconName::Sparkle,
                                                        pick_tip,
                                                        false,
                                                        false,
                                                        !saving,
                                                    )
                                                    .clicked()
                                                    {
                                                        actions.open_app_picker = true;
                                                    }
                                                } else if kind != 3 {
                                                    let browse_tip = if kind == 2 {
                                                        i18n::t("选择文件夹…", "Browse folder…")
                                                    } else {
                                                        i18n::t("浏览目标…", "Browse target…")
                                                    };
                                                    if ui_helpers::chrome_icon_button(
                                                        ui,
                                                        palette,
                                                        IconName::Folder,
                                                        browse_tip,
                                                        false,
                                                        false,
                                                        !saving,
                                                    )
                                                    .clicked()
                                                    {
                                                        actions.browse_target = true;
                                                    }
                                                }
                                            });
                                        });

                                        // Normalized URL preview hint for Url targets
                                        if kind == 3 && !state.target.trim().is_empty() {
                                            let raw = state.target.trim();
                                            ui.row().w_fill().pl(label_width + 10.0).children(
                                                |ui| {
                                                    if let Some(norm) = normalize_url(raw) {
                                                        if norm != raw {
                                                            ui.text(format!("-> {norm}"))
                                                                .text_size(11)
                                                                .text_color(palette.muted)
                                                                .w_fill()
                                                                .truncate();
                                                        }
                                                    } else {
                                                        ui.text(i18n::t(
                                                            "网址仅支持 http:// 或 https://（可省略协议）",
                                                            "URLs support http:// or https:// (scheme optional)",
                                                        ))
                                                        .text_size(11)
                                                        .text_color(palette.danger);
                                                    }
                                                },
                                            );
                                        }

                                        // Path conversion row for local path targets (0, 1, 2, 4)
                                        if matches!(kind, 0 | 1 | 2 | 4) {
                                            field_row(
                                                ui,
                                                palette,
                                                label_width,
                                                i18n::t("路径转换", "Path format"),
                                                |ui| {
                                                    ui.row().w_fill().gap(6).children(|ui| {
                                                        if ui
                                                            .button(i18n::t(
                                                                "转为相对路径",
                                                                "To relative",
                                                            ))
                                                            .outline()
                                                            .w_fill()
                                                            .disabled(saving)
                                                            .clicked()
                                                        {
                                                            actions.convert_path = Some(true);
                                                        }
                                                        if ui
                                                            .button(i18n::t(
                                                                "转为绝对路径",
                                                                "To absolute",
                                                            ))
                                                            .outline()
                                                            .w_fill()
                                                            .disabled(saving)
                                                            .clicked()
                                                        {
                                                            actions.convert_path = Some(false);
                                                        }
                                                    });
                                                },
                                            );
                                        }

                                        // Program-specific fields: Arguments & Working Directory
                                        if kind == 0 {
                                            field_row(
                                                ui,
                                                palette,
                                                label_width,
                                                i18n::t("启动参数", "Arguments"),
                                                |ui| {
                                                    let arg_resp = ui
                                                        .text_input(&mut state.arguments)
                                                        .placeholder(i18n::t(
                                                            "可选命令行参数",
                                                            "Optional launch flags",
                                                        ))
                                                        .disabled(saving)
                                                        .w_fill()
                                                        .response();
                                                    let field_ime = ui.ime_on(&arg_resp).is_some_and(
                                                        |ime| !ime.preedit().is_empty(),
                                                    );
                                                    actions.ime_active |= field_ime;
                                                    if arg_resp.submitted()
                                                        && !composing
                                                        && !field_ime
                                                        && !any_overlay
                                                        && !saving
                                                    {
                                                        actions.save = true;
                                                    }
                                                },
                                            );
                                            field_row(
                                                ui,
                                                palette,
                                                label_width,
                                                i18n::t("工作目录", "Working dir"),
                                                |ui| {
                                                    ui.row()
                                                        .w_fill()
                                                        .gap(6)
                                                        .items_center()
                                                        .children(|ui| {
                                                            let wd_resp = ui
                                                                .text_input(&mut state.working_dir)
                                                                .placeholder(i18n::t(
                                                                    "留空默认目标所在目录",
                                                                    "Default: target folder",
                                                                ))
                                                                .disabled(saving)
                                                                .w_fill()
                                                                .response();
                                                            let field_ime = ui
                                                                .ime_on(&wd_resp)
                                                                .is_some_and(|ime| {
                                                                    !ime.preedit().is_empty()
                                                                });
                                                            actions.ime_active |= field_ime;
                                                            if wd_resp.submitted()
                                                                && !composing
                                                                && !field_ime
                                                                && !any_overlay
                                                                && !saving
                                                            {
                                                                actions.save = true;
                                                            }
                                                            let wd_tip = i18n::t(
                                                                "选择工作目录…",
                                                                "Browse working directory…",
                                                            );
                                                            if ui_helpers::chrome_icon_button(
                                                                ui,
                                                                palette,
                                                                IconName::Folder,
                                                                wd_tip,
                                                                false,
                                                                false,
                                                                !saving,
                                                            )
                                                            .clicked()
                                                            {
                                                                actions.browse_working_dir = true;
                                                            }
                                                        });
                                                },
                                            );
                                        }

                                        // Window mode (Program & Shortcut)
                                        if kind == 0 || kind == 4 {
                                            field_row(
                                                ui,
                                                palette,
                                                label_width,
                                                i18n::t("打开方式", "Run mode"),
                                                |ui| {
                                                    let modes = show_mode_options();
                                                    ui.segmented(&mut state.show_mode)
                                                        .w_fill()
                                                        .aria_label(i18n::t(
                                                            "打开方式",
                                                            "Run mode",
                                                        ))
                                                        .children(|group| {
                                                            for (idx, label) in modes {
                                                                group
                                                                    .item(idx, label)
                                                                    .disabled(saving);
                                                            }
                                                        });
                                                },
                                            );
                                        }
                                    }
                                }
                            },
                            |ui| {
                                // Program only: inset hairline divider + flush h(40) SwitchRow
                                ui_helpers::card_divider(ui, palette);
                                ui_helpers::setting_row(
                                    ui,
                                    palette,
                                    i18n::t("以管理员身份运行", "Run as administrator"),
                                    None,
                                    false,
                                    &mut |ui| {
                                        ui.switch(&mut state.elevated, "")
                                            .aria_label(i18n::t(
                                                "以管理员身份运行",
                                                "Run as administrator",
                                            ))
                                            .disabled(saving);
                                    },
                                );
                            },
                        );

                        // ---------------------------------------------------------
                        // Card 3: Search & Notes (Aliases + Multiline Notes)
                        // ---------------------------------------------------------
                        render_card(ui, palette, i18n::t("搜索与备注", "Search & notes"), |ui| {
                            field_row(ui, palette, label_width, i18n::t("别名", "Aliases"), |ui| {
                                let alias_resp = ui
                                    .text_input(&mut state.aliases)
                                    .placeholder(i18n::t(
                                        "搜索关键词，用逗号或空格分隔",
                                        "Keywords for search",
                                    ))
                                    .disabled(saving)
                                    .w_fill()
                                    .response();
                                let field_ime = ui
                                    .ime_on(&alias_resp)
                                    .is_some_and(|ime| !ime.preedit().is_empty());
                                actions.ime_active |= field_ime;
                                if alias_resp.submitted()
                                    && !composing
                                    && !field_ime
                                    && !any_overlay
                                    && !saving
                                {
                                    actions.save = true;
                                }
                            });
                            ui.row().w_fill().gap(10).items_start().children(|ui| {
                                ui.row()
                                    .w(label_width)
                                    .h(28)
                                    .items_center()
                                    .children(|ui| {
                                        ui.text(i18n::t("备注", "Notes"))
                                            .text_size(13)
                                            .text_color(palette.foreground);
                                    });
                                ui.textarea(&mut state.notes)
                                    .aria_label(i18n::t("备注", "Notes"))
                                    .h(60)
                                    .disabled(saving)
                                    .w_fill();
                            });
                        });
                    });

                // Inline error banner above sticky footer
                if !state.error.is_empty() {
                    ui.row().w_fill().pl(14).pr(9).pb(8).children(|ui| {
                        ui_helpers::error_banner(ui, palette, &state.error);
                    });
                }
            });

            // Sticky bottom footer
            ui_helpers::hairline_h(ui, palette, palette.subtle_stroke);
            ui.row()
                .w_fill()
                .h(40)
                .px(14)
                .py(6)
                .gap(8)
                .items_center()
                .justify_end()
                .bg(palette.navigation)
                .children(|ui| {
                    ui.column().min_w(72).children(|ui| {
                        if ui
                            .button(i18n::t("取消", "Cancel"))
                            .outline()
                            .w_fill()
                            .clicked()
                        {
                            actions.cancel = true;
                        }
                    });
                    let primary_label = if state.saving {
                        i18n::t("正在保存…", "Saving…")
                    } else if editing {
                        i18n::t("保存", "Save")
                    } else {
                        i18n::t("添加", "Add")
                    };
                    ui.column().min_w(72).children(|ui| {
                        if ui
                            .button(primary_label)
                            .primary()
                            .w_fill()
                            .disabled(state.saving)
                            .clicked()
                        {
                            actions.save = true;
                        }
                    });
                });
        });

    actions
}

fn render_card(
    ui: &mut Ui<'_>,
    palette: &FluentPalette,
    title: &str,
    content: impl FnOnce(&mut Ui<'_>),
) {
    let mut content = Some(content);
    ui_helpers::editor_card(ui, palette, title, &mut |ui| {
        if let Some(content) = content.take() {
            content(ui);
        }
    });
}

fn render_target_card(
    ui: &mut Ui<'_>,
    palette: &FluentPalette,
    title: &str,
    with_flush_footer: bool,
    fields: impl FnOnce(&mut Ui<'_>),
    flush_footer: impl FnOnce(&mut Ui<'_>),
) {
    if !with_flush_footer {
        render_card(ui, palette, title, fields);
        return;
    }
    let mut fields = Some(fields);
    let mut flush_footer = Some(flush_footer);
    ui_helpers::section_card(ui, palette, title, None, 0.0, 0.0, &mut |ui| {
        ui.column().w_fill().px(14).py(6).gap(6).children(|ui| {
            if let Some(fields) = fields.take() {
                fields(ui);
            }
        });
        if let Some(flush_footer) = flush_footer.take() {
            flush_footer(ui);
        }
    });
}

fn field_row(
    ui: &mut Ui<'_>,
    palette: &FluentPalette,
    label_width: f32,
    label: &str,
    control: impl FnOnce(&mut Ui<'_>),
) {
    let mut control = Some(control);
    ui_helpers::field_row(ui, palette, label_width, label, &mut |ui| {
        if let Some(control) = control.take() {
            control(ui);
        }
    });
}

// =============================================================================
// Editor Actions, Dialogs, Icon Extraction & Save / Cancel Flow
// =============================================================================

fn close_top_overlay(app: &mut CpuiApp) {
    if app.editor_state.discard_confirm {
        app.editor_state.discard_confirm = false;
        app.editor_state.focus_name_next = true;
    } else if app.editor_state.collection_open {
        app.editor_state.collection_open = false;
        app.editor_state.focus_name_next = true;
    } else if app.editor_state.action_picker_open {
        app.editor_state.action_picker_open = false;
    } else if app.editor_state.key_picker_open {
        app.editor_state.key_picker_open = false;
    } else if app.editor_state.icon_picker_open {
        close_icon_picker(app);
    } else if app.editor_state.picker_open {
        close_app_picker(app);
    }
}

fn request_cancel(app: &mut CpuiApp) {
    if app.file_dialog_open() {
        app.status(i18n::t(
            "请先关闭文件选择窗口",
            "Please close the file dialog first",
        ));
        return;
    }
    if app.editor_state.any_overlay_open() {
        close_top_overlay(app);
        return;
    }
    if is_editor_dirty(&app.editor_state) {
        app.editor_state.discard_confirm = true;
    } else {
        close_editor_clean(app);
    }
}

pub(super) fn close_editor_clean(app: &mut CpuiApp) {
    app.editor_state.reset_transient_overlays();
    app.editor_state.original = None;
    app.editor_state.dirty = false;
    app.defer_control(|app, ctrl| {
        app.close_editor(ctrl);
    });
}

pub(super) fn select_system_action(app: &mut CpuiApp, action: SystemAction) {
    app.editor_state.system_action_index = action.index() as i32;
    app.editor_state.target = action.code().to_string();
    if is_default_system_action_name(&app.editor_state.name) {
        app.editor_state.name = action.label().to_string();
    }
    app.editor_state.error.clear();
}

fn open_category_picker(app: &mut CpuiApp) {
    app.editor_state.collection_expanded.clear();
    let current_id = app.editor_state.collection_id;
    if let Some(cat) = app.collections.iter().find(|c| c.id == current_id) {
        if let Some(parent) = cat.parent_id {
            app.editor_state.collection_expanded.insert(parent);
        } else {
            app.editor_state.collection_expanded.insert(cat.id);
        }
    } else if let Some(first_group) = app.collections.iter().find(|c| c.parent_id.is_none()) {
        app.editor_state.collection_expanded.insert(first_group.id);
    }
    let nodes = build_category_tree_nodes(
        &app.collections,
        &app.settings,
        &app.editor_state.collection_expanded,
    );
    app.editor_state.collection_cursor = nodes.iter().position(|n| n.id == current_id).unwrap_or(0);
    app.editor_state.collection_open = true;
}

pub(super) fn toggle_category_group(app: &mut CpuiApp, group_id: i64) {
    if !app.editor_state.collection_expanded.remove(&group_id) {
        app.editor_state.collection_expanded.insert(group_id);
    }
    let nodes = build_category_tree_nodes(
        &app.collections,
        &app.settings,
        &app.editor_state.collection_expanded,
    );
    if !nodes.is_empty() {
        app.editor_state.collection_cursor =
            app.editor_state.collection_cursor.min(nodes.len() - 1);
    }
}

pub(super) fn select_category(app: &mut CpuiApp, category_id: i64) {
    if app.settings.is_linked_category(category_id) {
        app.editor_state.error = i18n::t(
            "关联文件夹分类为只读镜像，不能选择该分类",
            "Linked folder categories are read-only mirrors and cannot be selected.",
        )
        .into();
        return;
    }
    if !is_valid_editable_category(&app.collections, &app.settings, category_id) {
        return;
    }
    app.editor_state.collection_id = category_id;
    app.editor_state.collection_open = false;
    app.editor_state.error.clear();
    app.editor_state.focus_name_next = true;
}

fn step_category_modal_key(app: &mut CpuiApp, direction: i32) {
    let nodes = build_category_tree_nodes(
        &app.collections,
        &app.settings,
        &app.editor_state.collection_expanded,
    );
    let Some(step) = step_category_tree(&nodes, app.editor_state.collection_cursor, direction)
    else {
        return;
    };
    match step {
        TreeKeyStep::Cursor(next) => app.editor_state.collection_cursor = next,
        TreeKeyStep::ToggleGroup(group_id) => toggle_category_group(app, group_id),
        TreeKeyStep::ActivateLeaf(cat_id) => select_category(app, cat_id),
    }
}

fn convert_editor_path(app: &mut CpuiApp, relative: bool) {
    let draft = build_entry_draft_unchecked(&app.editor_state);
    match paths::convert_target(&draft.target, &app.data_dir, relative) {
        Ok(converted) => {
            app.editor_state.target = converted.value().to_string();
            if let Target::Program { working_dir, .. } = converted {
                app.editor_state.working_dir = working_dir;
            }
            app.editor_state.error.clear();
        }
        Err(e) => {
            app.editor_state.error = e.to_string();
        }
    }
}

fn reset_to_default_icon(app: &mut CpuiApp) {
    app.editor_state.icon_epoch = app.editor_state.icon_epoch.wrapping_add(1);
    app.editor_state.icon_pending = false;
    app.editor_state.icon_bytes.clear();
    app.editor_state.icon_bitmap = None;
    app.editor_state.icon_attempted = false;
    app.editor_state.force_favicon_refetch = app.editor_state.kind == 3;
    app.editor_state.error.clear();
    if !matches!(app.editor_state.kind, 3 | 6 | 7) {
        extract_local_icon_preview(app, false);
    }
}

/// Extracts a local file/app icon preview asynchronously (NEVER hits the network).
fn extract_local_icon_preview(app: &mut CpuiApp, is_initial_hydrate: bool) {
    let kind = app.editor_state.kind;
    if matches!(kind, 3 | 6 | 7) {
        return;
    }
    let requested_target = app.editor_state.target.clone();
    let trimmed = requested_target.trim().trim_matches('"').to_string();
    if trimmed.is_empty() {
        return;
    }
    let target = match kind {
        5 => Target::App { aumid: trimmed },
        _ => Target::File { path: trimmed },
    };

    app.editor_state.icon_epoch = app.editor_state.icon_epoch.wrapping_add(1);
    app.editor_state.icon_pending = true;
    app.editor_state.icon_attempted = true;
    let epoch = app.editor_state.icon_epoch;
    let generation = app.editor_state.generation;
    let base = app.data_dir.clone();
    let sink = app.events.clone();
    std::thread::spawn(move || {
        let icon = platform::icon_for(&target, &base);
        sink.send(AppEvent::Callback(Box::new(move |app| {
            if !app.editor_state.open
                || app.editor_state.generation != generation
                || app.editor_state.icon_epoch != epoch
            {
                return;
            }
            app.editor_state.icon_pending = false;
            if matches!(app.editor_state.kind, 3 | 6 | 7)
                || app.editor_state.target != requested_target
            {
                app.editor_state.icon_attempted = false;
                return;
            }
            let was_clean = is_initial_hydrate && !is_editor_dirty(&app.editor_state);
            app.editor_state.icon_bitmap = crate::icons::display_bitmap(&icon);
            app.editor_state.icon_bytes = icon;
            if was_clean && let Some(orig) = &mut app.editor_state.original {
                orig.icon = app.editor_state.icon_bytes.clone();
            }
            app.editor_state.dirty = is_editor_dirty(&app.editor_state);
        })));
    });
}

fn start_browse_target(app: &mut CpuiApp) {
    let kind = app.editor_state.kind;
    let generation = app.editor_state.generation;
    let is_folder = kind == 2;
    let is_shortcut = kind == 4;
    let shortcut_filter_label = i18n::t("快捷方式", "Shortcuts").to_string();
    let all_files_label = i18n::t("所有文件", "All files").to_string();

    app.run_file_dialog(
        move || {
            if is_folder {
                platform::pick_folder()
            } else if is_shortcut {
                platform::pick_file_with_filters(
                    None,
                    &[
                        (shortcut_filter_label.as_str(), &["lnk", "url"]),
                        (all_files_label.as_str(), &["*"]),
                    ],
                )
            } else {
                platform::pick_file(None)
            }
        },
        move |app, picked| {
            let Some(path) = picked else {
                return;
            };
            if !app.editor_state.open || app.editor_state.generation != generation {
                return;
            }
            let editing = app.editor_state.editing_id != 0;
            app.editor_state.target = path.to_string_lossy().into_owned();
            if app.editor_state.name.trim().is_empty()
                && let Some(stem) = path.file_stem()
            {
                app.editor_state.name = stem.to_string_lossy().into_owned();
            }
            app.editor_state.kind =
                detect_target_kind_for_path(&path, editing, app.editor_state.kind);
            app.editor_state.error.clear();
            app.editor_state.icon_attempted = false;
            extract_local_icon_preview(app, false);
        },
    );
}

fn start_browse_working_dir(app: &mut CpuiApp) {
    let generation = app.editor_state.generation;
    app.run_file_dialog(platform::pick_folder, move |app, picked| {
        let Some(path) = picked else {
            return;
        };
        if !app.editor_state.open || app.editor_state.generation != generation {
            return;
        }
        app.editor_state.working_dir = path.to_string_lossy().into_owned();
        app.editor_state.error.clear();
    });
}

fn start_browse_icon(app: &mut CpuiApp, preview_edge: u32) {
    let generation = app.editor_state.generation;
    let initial_dir = resolve_icon_initial_dir(
        app.editor_state.kind,
        &app.editor_state.target,
        app.editor_state.icon_picker_source.as_deref(),
        &app.data_dir,
    );
    let label_both = i18n::t("图标与程序", "Icons & Programs").to_string();
    let label_images = i18n::t("图片与图标", "Images & Icons").to_string();
    let label_pe = i18n::t("程序与图标库", "Programs & Icon Libraries").to_string();

    app.run_file_dialog(
        move || {
            platform::pick_file_with_filters(
                initial_dir.as_deref(),
                &[
                    (
                        label_both.as_str(),
                        &[
                            "png", "jpg", "jpeg", "ico", "exe", "dll", "icl", "cpl", "scr", "ocx",
                            "mun",
                        ],
                    ),
                    (label_images.as_str(), &["png", "jpg", "jpeg", "ico"]),
                    (
                        label_pe.as_str(),
                        &["exe", "dll", "icl", "cpl", "scr", "ocx", "mun"],
                    ),
                ],
            )
        },
        move |app, picked| {
            let Some(path) = picked else {
                return;
            };
            if !app.editor_state.open || app.editor_state.generation != generation {
                return;
            }
            let auto_apply_single = !app.editor_state.icon_picker_open;
            apply_icon_file(app, path, preview_edge, auto_apply_single);
        },
    );
}

pub(super) fn start_browse_pe_source(app: &mut CpuiApp, preview_edge: u32) {
    let generation = app.editor_state.generation;
    let initial_dir = resolve_icon_initial_dir(
        app.editor_state.kind,
        &app.editor_state.target,
        app.editor_state.icon_picker_source.as_deref(),
        &app.data_dir,
    );
    let label_pe = i18n::t("程序与图标库", "Programs & Icon Libraries").to_string();

    app.run_file_dialog(
        move || {
            platform::pick_file_with_filters(
                initial_dir.as_deref(),
                &[(
                    label_pe.as_str(),
                    &["exe", "dll", "icl", "cpl", "scr", "ocx", "mun", "ico"],
                )],
            )
        },
        move |app, picked| {
            let Some(path) = picked else {
                return;
            };
            if !app.editor_state.open || app.editor_state.generation != generation {
                return;
            }
            apply_icon_file(app, path, preview_edge, false);
        },
    );
}

/// Applies the first supported image or PE icon container dropped onto `EditorWindow`.
///
/// Called both from native Win32 OLE `DropTarget` events on `WINDOW_EDITOR` and from
/// `ui.dropped_files()` when CPUI's built-in drop target is enabled.
pub(crate) fn apply_dropped_icon_paths(app: &mut CpuiApp, paths: &[std::path::PathBuf]) {
    if !app.editor_state.open
        || app.editor_state.any_overlay_open()
        || app.editor_state.saving
        || app.file_dialog_open()
    {
        return;
    }
    hydrate_if_needed(app);
    let Some(path) = paths
        .iter()
        .find(|p| is_supported_drop_icon_file(p))
        .cloned()
    else {
        return;
    };
    let scale = if app.editor_state.last_scale_factor > 0.0 {
        app.editor_state.last_scale_factor
    } else {
        app.main_effective_scale.max(1.0)
    };
    let preview_edge = icons::target_physical_edge(32, scale).clamp(32, 64);
    apply_icon_file(app, path, preview_edge, true);
}

fn apply_icon_file(app: &mut CpuiApp, path: PathBuf, preview_edge: u32, auto_apply_single: bool) {
    if icons::is_pe_icon_container(&path) {
        load_pe_icons(app, path, preview_edge, auto_apply_single);
        return;
    }

    app.editor_state.icon_epoch = app.editor_state.icon_epoch.wrapping_add(1);
    app.editor_state.icon_pending = true;
    let epoch = app.editor_state.icon_epoch;
    let generation = app.editor_state.generation;
    let sink = app.events.clone();
    std::thread::spawn(move || {
        let result = icons::from_file(&path).map_err(|e| e.to_string());
        sink.send(AppEvent::Callback(Box::new(move |app| {
            if !app.editor_state.open
                || app.editor_state.generation != generation
                || app.editor_state.icon_epoch != epoch
            {
                return;
            }
            app.editor_state.icon_pending = false;
            match result {
                Ok(bytes) => {
                    app.editor_state.icon_bitmap = crate::icons::display_bitmap(&bytes);
                    app.editor_state.icon_bytes = bytes;
                    app.editor_state.icon_attempted = true;
                    app.editor_state.force_favicon_refetch = false;
                    app.editor_state.error.clear();
                    if app.editor_state.icon_picker_open {
                        close_icon_picker(app);
                    }
                }
                Err(err) => {
                    app.editor_state.error = err;
                }
            }
        })));
    });
}

fn open_icon_picker(app: &mut CpuiApp, preview_edge: u32) {
    let initial = resolve_target_pe_path(
        app.editor_state.kind,
        &app.editor_state.target,
        &app.data_dir,
    )
    .unwrap_or_else(|| system_icon_dll("shell32.dll"));
    load_pe_icons(app, initial, preview_edge, false);
}

pub(super) fn load_pe_icons(
    app: &mut CpuiApp,
    path: PathBuf,
    preview_edge: u32,
    auto_apply_single: bool,
) {
    app.editor_state.icon_picker_epoch = app.editor_state.icon_picker_epoch.wrapping_add(1);
    app.editor_state.icon_picker_source = Some(path.clone());
    app.editor_state.icon_picker_error.clear();
    app.editor_state.icon_picker_selected = -1;
    app.editor_state.icon_picker_items.clear();
    app.editor_state.icon_picker_loading = true;
    app.editor_state.icon_picker_open = true;
    app.editor_state.icon_picker_reset_scroll = true;

    let epoch = app.editor_state.icon_picker_epoch;
    let generation = app.editor_state.generation;
    let sink = app.events.clone();
    std::thread::spawn(move || {
        let result =
            icons::list_pe_icon_previews(&path, preview_edge, 1024).map_err(|e| e.to_string());
        sink.send(AppEvent::Callback(Box::new(move |app| {
            if !app.editor_state.open
                || app.editor_state.generation != generation
                || app.editor_state.icon_picker_epoch != epoch
                || !app.editor_state.icon_picker_open
            {
                return;
            }
            match result {
                Ok(previews) => {
                    if auto_apply_single && previews.len() == 1 {
                        let only_index = previews[0].index;
                        app.editor_state.icon_picker_source = Some(path);
                        apply_pe_icon(app, only_index);
                        return;
                    }
                    let items: Vec<PeIconItem> = previews
                        .into_iter()
                        .filter_map(|p| {
                            let bitmap = crate::icons::decoded_to_bitmap(&p.pixels)?;
                            Some(PeIconItem {
                                index: p.index,
                                bitmap,
                            })
                        })
                        .collect();
                    let first_selected = items.first().map_or(-1, |o| o.index);
                    app.editor_state.icon_picker_source = Some(path);
                    app.editor_state.icon_picker_loading = false;
                    app.editor_state.icon_picker_error.clear();
                    app.editor_state.icon_picker_selected = first_selected;
                    app.editor_state.icon_picker_items = items;
                    app.editor_state.icon_picker_reset_scroll = true;
                }
                Err(err) => {
                    app.editor_state.icon_picker_loading = false;
                    app.editor_state.icon_picker_error = err;
                    app.editor_state.icon_picker_items.clear();
                    app.editor_state.icon_picker_selected = -1;
                }
            }
        })));
    });
}

pub(super) fn apply_pe_icon(app: &mut CpuiApp, index: i32) {
    if index < 0 {
        return;
    }
    let Some(source) = app.editor_state.icon_picker_source.clone() else {
        return;
    };
    app.editor_state.icon_picker_epoch = app.editor_state.icon_picker_epoch.wrapping_add(1);
    app.editor_state.icon_picker_loading = true;
    app.editor_state.icon_picker_error.clear();
    let epoch = app.editor_state.icon_picker_epoch;
    let generation = app.editor_state.generation;
    let sink = app.events.clone();
    std::thread::spawn(move || {
        let result = icons::extract_pe_icon_encoded(&source, index).map_err(|e| e.to_string());
        sink.send(AppEvent::Callback(Box::new(move |app| {
            if !app.editor_state.open
                || app.editor_state.generation != generation
                || app.editor_state.icon_picker_epoch != epoch
            {
                return;
            }
            match result {
                Ok(bytes) => {
                    app.editor_state.icon_epoch = app.editor_state.icon_epoch.wrapping_add(1);
                    app.editor_state.icon_pending = false;
                    app.editor_state.icon_bitmap = crate::icons::display_bitmap(&bytes);
                    app.editor_state.icon_bytes = bytes;
                    app.editor_state.icon_attempted = true;
                    app.editor_state.force_favicon_refetch = false;
                    app.editor_state.error.clear();
                    close_icon_picker(app);
                }
                Err(err) => {
                    app.editor_state.icon_picker_loading = false;
                    app.editor_state.icon_picker_error = err;
                }
            }
        })));
    });
}

pub(super) fn close_icon_picker(app: &mut CpuiApp) {
    app.editor_state.icon_picker_epoch = app.editor_state.icon_picker_epoch.wrapping_add(1);
    app.editor_state.icon_picker_open = false;
    app.editor_state.icon_picker_loading = false;
    app.editor_state.icon_picker_error.clear();
    app.editor_state.icon_picker_selected = -1;
    app.editor_state.icon_picker_items.clear();
    app.editor_state.icon_picker_items.shrink_to_fit();
}

fn open_app_picker(app: &mut CpuiApp) {
    app.editor_state.picker_epoch = app.editor_state.picker_epoch.wrapping_add(1);
    app.editor_state.picker_filter.clear();
    app.editor_state.picker_selected_aumid.clear();
    app.editor_state.picker_selected_name.clear();
    app.editor_state.picker_loading = true;
    app.editor_state.picker_open = true;
    app.editor_state.focus_picker_filter_next = true;

    let epoch = app.editor_state.picker_epoch;
    let generation = app.editor_state.generation;
    let sink = app.events.clone();
    std::thread::spawn(move || {
        let apps = platform::installed_apps();
        sink.send(AppEvent::Callback(Box::new(move |app| {
            if !app.editor_state.open
                || app.editor_state.generation != generation
                || app.editor_state.picker_epoch != epoch
                || !app.editor_state.picker_open
            {
                return;
            }
            app.editor_state.installed_apps = apps;
            app.editor_state.picker_loading = false;
        })));
    });
}

pub(super) fn close_app_picker(app: &mut CpuiApp) {
    app.editor_state.picker_epoch = app.editor_state.picker_epoch.wrapping_add(1);
    app.editor_state.picker_open = false;
    app.editor_state.picker_loading = false;
}

pub(super) fn confirm_app_picker(app: &mut CpuiApp, aumid: String, name: String) {
    close_app_picker(app);
    app.editor_state.target = aumid;
    if app.editor_state.name.trim().is_empty() {
        app.editor_state.name = name;
    }
    app.editor_state.error.clear();
    if app.editor_state.icon_bytes.is_empty() {
        extract_local_icon_preview(app, false);
    }
}

fn save_editor(app: &mut CpuiApp) {
    if app.editor_state.any_overlay_open() || app.editor_state.saving || app.file_dialog_open() {
        return;
    }
    if app.editor_state.icon_pending {
        app.editor_state.error = i18n::t(
            "正在读取图标，请稍候保存",
            "Loading icon; please wait before saving",
        )
        .into();
        return;
    }

    let entry = match prepare_entry_for_save(
        &app.editor_state,
        &app.collections,
        &app.settings,
        &app.data_dir,
    ) {
        Ok(entry) => entry,
        Err(err) => {
            if validate_name(&app.editor_state.name).is_err() && app.editor_state.kind != 7 {
                app.editor_state.focus_name_next = true;
            }
            app.editor_state.error = err;
            return;
        }
    };

    let is_new = entry.id == 0;
    let fetch_favicon = should_fetch_url_favicon(
        &entry,
        app.editor_state.original.as_ref(),
        app.editor_state.force_favicon_refetch,
    );
    let extract_local = should_extract_local_icon(&entry);

    match app.store.save_entry(&entry) {
        Ok(saved_id) => {
            // Synchronously refresh `entries`, `has_icon`, `icon_revs`, `icon_index`,
            // `search_dirty` BEFORE spawning background icon workers so no worker can race ahead.
            if let Err(err) = app.refresh() {
                app.status(err);
            }

            if fetch_favicon || extract_local {
                spawn_post_save_icon_fill(app, saved_id, entry.target.clone());
            }

            app.status(if is_new {
                i18n::t("已添加项目", "Item added")
            } else {
                i18n::t("已保存项目", "Item saved")
            });

            app.editor_state.reset_transient_overlays();
            app.editor_state.original = None;
            app.editor_state.dirty = false;
            app.defer_control(|app, ctrl| {
                app.close_editor(ctrl);
                app.update_visible_icons(ctrl);
            });
        }
        Err(err) => {
            app.editor_state.error = err.to_string();
        }
    }
}

/// Fetches a URL favicon (only after explicit save!) or extracts a missing native local/app icon
/// on a background thread and applies it to the DB & UI via `AppEvent::Callback`.
fn spawn_post_save_icon_fill(app: &CpuiApp, saved_id: i64, target: Target) {
    let base = app.data_dir.clone();
    let epoch = app.data_epoch;
    let expected_key = target.duplicate_key();
    let sink = app.events.clone();
    std::thread::spawn(move || {
        let icon = platform::icon_for(&target, &base);
        if icon.is_empty() {
            return;
        }
        sink.send(AppEvent::Callback(Box::new(move |app| {
            if app.data_epoch != epoch {
                return;
            }
            let usable = app
                .icon_index
                .get(&saved_id)
                .and_then(|slot| app.entries.get(slot.index))
                .is_some_and(|e| {
                    !app.has_icon.contains(&saved_id) && e.target.duplicate_key() == expected_key
                });
            if usable && app.replace_icon(saved_id, icon) {
                app.defer_control(|app, ctrl| {
                    app.update_visible_icons(ctrl);
                });
            }
        })));
    });
}

#[cfg(test)]
mod tests {
    use super::logic::*;
    use super::*;
    use raptim_core::{
        model::{Collection, LinkedFolder, Settings, ShowMode, SystemAction, Target},
        storage::Store,
    };
    use std::path::Path;

    fn sample_collections() -> Vec<Collection> {
        vec![
            Collection {
                id: 1,
                parent_id: None,
                name: "Work".into(),
                position: 0,
            },
            Collection {
                id: 2,
                parent_id: Some(1),
                name: "Apps".into(),
                position: 0,
            },
            Collection {
                id: 3,
                parent_id: Some(1),
                name: "Mirror".into(),
                position: 1,
            },
            Collection {
                id: 4,
                parent_id: None,
                name: "LinkedOnlyGroup".into(),
                position: 1,
            },
            Collection {
                id: 5,
                parent_id: Some(4),
                name: "Mirror2".into(),
                position: 0,
            },
        ]
    }

    fn sample_settings_with_linked() -> Settings {
        let mut s = Settings::default();
        s.linked_folders.push(LinkedFolder {
            collection_id: 3,
            path: r"C:\Temp\Mirror".into(),
        });
        s.linked_folders.push(LinkedFolder {
            collection_id: 5,
            path: r"C:\Temp\Mirror2".into(),
        });
        s
    }

    #[test]
    fn keystroke_modifier_toggles_and_paste_merging() {
        let mut ctrl = false;
        let mut alt = false;
        let mut shift = false;
        let mut win = false;
        let mut primary = String::from("Ctrl+Shift+S");

        // Composing IME must not parse or rewrite input
        assert!(!merge_keystroke_text(
            &mut ctrl,
            &mut alt,
            &mut shift,
            &mut win,
            &mut primary,
            true
        ));
        assert!(!ctrl && !shift && primary == "Ctrl+Shift+S");

        // Non-composing paste merges modifiers and leaves bare primary key
        assert!(merge_keystroke_text(
            &mut ctrl,
            &mut alt,
            &mut shift,
            &mut win,
            &mut primary,
            false
        ));
        assert!(ctrl && shift && !alt && !win);
        assert_eq!(primary, "S");
        assert_eq!(
            keystroke_value(ctrl, alt, shift, win, &primary),
            "Ctrl+Shift+S"
        );

        // Merging additional modifiers preserves already-selected toggles without duplication
        primary = "meta + alt + space".into();
        assert!(merge_keystroke_text(
            &mut ctrl,
            &mut alt,
            &mut shift,
            &mut win,
            &mut primary,
            false
        ));
        assert!(ctrl && alt && shift && win);
        assert_eq!(primary, "space");
        assert_eq!(
            keystroke_value(ctrl, alt, shift, win, &primary),
            "Ctrl+Alt+Shift+Win+Space"
        );

        // Standalone single modifier is valid for keystroke items
        assert_eq!(keystroke_value(false, false, false, true, ""), "Win");
        assert!(hotkey::parse_keystroke("Win").is_ok());
    }

    #[test]
    fn keystroke_capture_tokens_hints_and_special_key_catalog() {
        use cpui::{Mods, Shortcut};

        assert_eq!(
            capture_keystroke(Shortcut::new(Key::Escape), 0),
            KeystrokeCapture::Cancel
        );
        assert_eq!(
            capture_keystroke(
                Shortcut {
                    mods: Mods {
                        ctrl: true,
                        shift: true,
                        ..Mods::default()
                    },
                    key: KeyCode::Named(Key::Escape),
                },
                0
            ),
            KeystrokeCapture::Captured {
                ctrl: true,
                alt: false,
                shift: true,
                win: false,
                primary: "Esc".into(),
            }
        );
        assert_eq!(
            capture_keystroke(Shortcut::new(Key::Space), 1),
            KeystrokeCapture::Captured {
                ctrl: false,
                alt: true,
                shift: false,
                win: false,
                primary: "Space".into(),
            }
        );
        assert_eq!(
            capture_keystroke(
                Shortcut {
                    mods: Mods {
                        ctrl: true,
                        ..Mods::default()
                    },
                    key: KeyCode::Named(Key::Enter),
                },
                0
            ),
            KeystrokeCapture::Captured {
                ctrl: true,
                alt: false,
                shift: false,
                win: false,
                primary: "Enter".into(),
            }
        );
        assert_eq!(
            capture_keystroke(Shortcut::new('v'), 2 | 4),
            KeystrokeCapture::Captured {
                ctrl: true,
                alt: false,
                shift: true,
                win: false,
                primary: "V".into(),
            }
        );

        assert_eq!(
            keystroke_tokens(true, false, true, false, "v"),
            vec!["Ctrl", "Shift", "V"]
        );
        assert!(keystroke_tokens(false, false, false, false, "").is_empty());

        assert!(builtin_system_action_hint("Win+D").is_some());
        assert!(builtin_system_action_hint("Win+V").is_some());
        assert!(builtin_system_action_hint("Win+.").is_some());
        assert!(builtin_system_action_hint("Win+Tab").is_some());
        assert!(builtin_system_action_hint("Ctrl+Shift+V").is_none());

        for (_, items) in logic::special_key_groups() {
            for &(token, _, _) in items {
                assert!(
                    hotkey::parse_keystroke(token).is_ok(),
                    "special key token must be valid: {token}"
                );
            }
        }
    }

    #[test]
    fn keystroke_validation_rejects_reserved_and_global_hotkey_and_autofills_name() {
        let cols = sample_collections();
        let mut settings = Settings {
            hotkey_enabled: true,
            hotkey: "Ctrl+Alt+Space".into(),
            ..Settings::default()
        };
        let base = Path::new(r"C:\Raptim");

        // Win+L rejected
        let mut state = EditorState {
            collection_id: 2,
            kind: 7,
            key_win: true,
            key_input: "L".into(),
            ..Default::default()
        };
        assert!(prepare_entry_for_save(&state, &cols, &settings, base).is_err());

        // Ctrl+Alt+Delete rejected
        state.key_win = false;
        state.key_ctrl = true;
        state.key_alt = true;
        state.key_input = "Delete".into();
        assert!(prepare_entry_for_save(&state, &cols, &settings, base).is_err());

        // Global summon hotkey collision rejected when hotkey_enabled = true
        state.key_input = "Space".into();
        assert!(prepare_entry_for_save(&state, &cols, &settings, base).is_err());

        // Allowed once global hotkey is disabled, and blank name auto-fills canonical combo
        settings.hotkey_enabled = false;
        let saved = prepare_entry_for_save(&state, &cols, &settings, base).unwrap();
        assert_eq!(saved.name, "Ctrl+Alt+Space");
        assert_eq!(
            saved.target,
            Target::Keystroke {
                keys: "Ctrl+Alt+Space".into()
            }
        );

        // Editing a keystroke whose name matched its original combo keeps name synced; custom name stays
        let mut edit_state = EditorState {
            editing_id: 9,
            collection_id: 2,
            name: "Win+D".into(),
            kind: 7,
            key_win: true,
            key_input: "D".into(),
            ..Default::default()
        };
        edit_state.original = Some(build_entry_draft_unchecked(&edit_state));
        edit_state.key_input = "E".into();
        let renamed = prepare_entry_for_save(&edit_state, &cols, &settings, base).unwrap();
        assert_eq!(renamed.name, "Win+E");

        edit_state.name = "My Shortcut".into();
        let custom = prepare_entry_for_save(&edit_state, &cols, &settings, base).unwrap();
        assert_eq!(custom.name, "My Shortcut");
    }

    #[test]
    fn url_auto_switch_only_in_add_mode_for_path_kinds() {
        let mut kind = 0;
        assert!(maybe_auto_switch_url(
            false,
            &mut kind,
            "https://example.com"
        ));
        assert_eq!(kind, 3);

        // Case-insensitive http:// on File kind
        let mut kind = 1;
        assert!(maybe_auto_switch_url(
            false,
            &mut kind,
            "  HTTP://localhost:8080/test "
        ));
        assert_eq!(kind, 3);

        // Does NOT auto-switch in edit mode
        let mut kind = 0;
        assert!(!maybe_auto_switch_url(
            true,
            &mut kind,
            "https://example.com"
        ));
        assert_eq!(kind, 0);

        // Does NOT auto-switch on invalid URLs (spaces) or non-path kinds
        let mut kind = 2;
        assert!(!maybe_auto_switch_url(
            false,
            &mut kind,
            "https://bad url.com"
        ));
        assert_eq!(kind, 2);

        let mut kind = 5;
        assert!(!maybe_auto_switch_url(
            false,
            &mut kind,
            "https://example.com"
        ));
        assert_eq!(kind, 5);
    }

    #[test]
    fn dirty_snapshot_tracks_all_typed_fields_and_reverts_cleanly() {
        let mut state = EditorState {
            editing_id: 42,
            collection_id: 2,
            name: "Editor".into(),
            kind: 0,
            target: r"C:\Tools\app.exe".into(),
            arguments: "--fast".into(),
            working_dir: r"C:\Tools".into(),
            elevated: false,
            show_mode: ShowMode::Normal.index(),
            aliases: "ed".into(),
            notes: "Initial".into(),
            position: 1,
            ..Default::default()
        };
        state.original = Some(build_entry_draft_unchecked(&state));
        assert!(!is_editor_dirty(&state));

        // Modifying each typed field triggers dirty; restoring clears dirty
        state.arguments.push_str(" --verbose");
        assert!(is_editor_dirty(&state));
        state.arguments = "--fast".into();
        assert!(!is_editor_dirty(&state));

        state.elevated = true;
        assert!(is_editor_dirty(&state));
        state.elevated = false;
        assert!(!is_editor_dirty(&state));

        state.show_mode = ShowMode::Maximized.index();
        assert!(is_editor_dirty(&state));
        state.show_mode = ShowMode::Normal.index();
        assert!(!is_editor_dirty(&state));

        state.working_dir = r"C:\Other".into();
        assert!(is_editor_dirty(&state));
        state.working_dir = r"C:\Tools".into();
        assert!(!is_editor_dirty(&state));

        state.collection_id = 3;
        assert!(is_editor_dirty(&state));
        state.collection_id = 2;
        assert!(!is_editor_dirty(&state));

        state.icon_bytes = vec![1, 2, 3];
        assert!(is_editor_dirty(&state));
        state.icon_bytes.clear();
        assert!(!is_editor_dirty(&state));

        state.notes.push_str("\nline 2");
        assert!(is_editor_dirty(&state));
        state.notes = "Initial".into();
        assert!(!is_editor_dirty(&state));
    }

    #[test]
    fn all_eight_target_kinds_validate_serialize_and_enforce_store_dup_key() {
        let temp = tempfile::tempdir().unwrap();
        let db = temp.path().join("raptim.db");
        let mut store = Store::open(&db).unwrap();
        store.ensure_categories().unwrap();
        let collections = store.collections().unwrap();
        let cat_id = collections
            .iter()
            .find(|c| c.parent_id.is_some())
            .unwrap()
            .id;
        let settings = Settings::default();

        let cases: Vec<EditorState> = vec![
            EditorState {
                collection_id: cat_id,
                name: "Prog".into(),
                kind: 0,
                target: r"C:\Windows\System32\notepad.exe".into(),
                arguments: "/A".into(),
                working_dir: r"C:\Windows".into(),
                elevated: true,
                show_mode: 1,
                ..Default::default()
            },
            EditorState {
                collection_id: cat_id,
                name: "Doc".into(),
                kind: 1,
                target: r"C:\Docs\readme.txt".into(),
                ..Default::default()
            },
            EditorState {
                collection_id: cat_id,
                name: "Dir".into(),
                kind: 2,
                target: r"C:\Docs".into(),
                ..Default::default()
            },
            EditorState {
                collection_id: cat_id,
                name: "Site".into(),
                kind: 3,
                target: "example.com/docs".into(),
                ..Default::default()
            },
            EditorState {
                collection_id: cat_id,
                name: "Link".into(),
                kind: 4,
                target: r"C:\Links\tool.lnk".into(),
                show_mode: 2,
                ..Default::default()
            },
            EditorState {
                collection_id: cat_id,
                name: "Calc".into(),
                kind: 5,
                target: "Microsoft.WindowsCalculator_8wekyb3d8bbwe!App".into(),
                ..Default::default()
            },
            EditorState {
                collection_id: cat_id,
                name: "Lock".into(),
                kind: 6,
                system_action_index: SystemAction::LockScreen.index() as i32,
                ..Default::default()
            },
            EditorState {
                collection_id: cat_id,
                name: String::new(),
                kind: 7,
                key_win: true,
                key_input: "d".into(),
                ..Default::default()
            },
        ];

        for state in &cases {
            let entry = prepare_entry_for_save(state, &collections, &settings, temp.path())
                .expect("valid target kind");
            if state.kind == 3 {
                assert_eq!(
                    entry.target,
                    Target::Url {
                        url: "https://example.com/docs".into()
                    }
                );
            }
            if state.kind == 7 {
                assert_eq!(entry.name, "Win+D");
            }
            store.save_entry(&entry).expect("save first occurrence");
            // Unified dup_key check rejects saving the same target twice in the same category
            assert!(store.save_entry(&entry).is_err());
        }

        // Linked-folder subcategory is rejected before touching Store
        let linked_cols = sample_collections();
        let linked_settings = sample_settings_with_linked();
        let linked_state = EditorState {
            collection_id: 3,
            name: "Blocked".into(),
            kind: 1,
            target: r"C:\Docs\a.txt".into(),
            ..Default::default()
        };
        assert!(
            prepare_entry_for_save(&linked_state, &linked_cols, &linked_settings, temp.path())
                .is_err()
        );
    }

    #[test]
    fn category_tree_excludes_linked_folders_and_navigates_with_keyboard() {
        let cols = sample_collections();
        let settings = sample_settings_with_linked();
        let mut expanded = HashSet::new();

        // Collapsed: only group 1 ("Work") appears; group 4 has only linked folders so omitted
        let nodes = build_category_tree_nodes(&cols, &settings, &expanded);
        assert_eq!(nodes.len(), 1);
        assert_eq!(nodes[0].id, 1);

        // Right arrow expands group 1
        assert_eq!(
            step_category_tree(&nodes, 0, 2),
            Some(TreeKeyStep::ToggleGroup(1))
        );
        expanded.insert(1);

        // Expanded: group 1 + non-linked child 2 ("Apps"), linked child 3 excluded
        let nodes = build_category_tree_nodes(&cols, &settings, &expanded);
        assert_eq!(nodes.len(), 2);
        assert_eq!(nodes[1].id, 2);
        assert_eq!(nodes[1].parent_id, Some(1));

        // Down moves to leaf, Enter selects leaf, Left jumps back to parent group
        assert_eq!(
            step_category_tree(&nodes, 0, 1),
            Some(TreeKeyStep::Cursor(1))
        );
        assert_eq!(
            step_category_tree(&nodes, 1, 0),
            Some(TreeKeyStep::ActivateLeaf(2))
        );
        assert_eq!(
            step_category_tree(&nodes, 1, -2),
            Some(TreeKeyStep::Cursor(0))
        );
        assert_eq!(
            step_category_tree(&nodes, 0, -2),
            Some(TreeKeyStep::ToggleGroup(1))
        );
    }

    #[test]
    fn favicon_and_local_icon_triggers_respect_offline_first_boundary() {
        let new_url = Entry {
            id: 0,
            collection_id: 2,
            name: "Example".into(),
            aliases: String::new(),
            notes: String::new(),
            target: Target::Url {
                url: "https://example.com".into(),
            },
            icon: Vec::new(),
            position: 0,
        };
        assert!(should_fetch_url_favicon(&new_url, None, false));
        assert!(!should_extract_local_icon(&new_url));

        // Editing only notes on an existing iconless URL does NOT re-hit the network unless
        // the user explicitly clicked "Web" (`force_refetch = true`).
        let existing_iconless = Entry {
            id: 10,
            ..new_url.clone()
        };
        let notes_edited = Entry {
            notes: "Updated".into(),
            ..existing_iconless.clone()
        };
        assert!(!should_fetch_url_favicon(
            &notes_edited,
            Some(&existing_iconless),
            false,
        ));
        assert!(should_fetch_url_favicon(
            &notes_edited,
            Some(&existing_iconless),
            true,
        ));

        // Changing the URL or clearing a previous custom icon DOES trigger post-save favicon fetch
        let url_changed = Entry {
            target: Target::Url {
                url: "https://rust-lang.org".into(),
            },
            ..existing_iconless.clone()
        };
        assert!(should_fetch_url_favicon(
            &url_changed,
            Some(&existing_iconless),
            false,
        ));

        let with_custom_icon = Entry {
            icon: vec![1, 2, 3],
            ..existing_iconless.clone()
        };
        assert!(!should_fetch_url_favicon(
            &with_custom_icon,
            Some(&existing_iconless),
            false,
        ));
        assert!(!should_fetch_url_favicon(
            &with_custom_icon,
            Some(&existing_iconless),
            true,
        ));
        assert!(should_fetch_url_favicon(
            &existing_iconless,
            Some(&with_custom_icon),
            false,
        ));

        // Local file with empty icon extracts locally; SystemAction & Keystroke never do
        let local = Entry {
            target: Target::File {
                path: r"C:\a.txt".into(),
            },
            ..existing_iconless.clone()
        };
        assert!(should_extract_local_icon(&local));
        let sys = Entry {
            target: Target::SystemAction {
                action: SystemAction::LockScreen,
            },
            ..existing_iconless
        };
        assert!(!should_extract_local_icon(&sys));
    }

    #[test]
    fn system_action_groups_cover_all_42_actions_and_filter() {
        let groups = system_action_groups("");
        assert_eq!(groups.len(), 5);
        let total: usize = groups.iter().map(|(_, items)| items.len()).sum();
        assert_eq!(total, SystemAction::ALL.len());
        assert_eq!(total, 42);

        let filtered = system_action_groups("lock");
        assert!(
            filtered
                .iter()
                .flat_map(|(_, items)| items.iter())
                .any(|&a| a == SystemAction::LockScreen)
        );
    }

    #[test]
    fn icon_reset_button_hides_only_for_builtin_kinds_without_custom_icon() {
        for kind in 0..=5 {
            assert!(icon_reset_button_label(kind, false).is_some());
            assert!(icon_reset_button_label(kind, true).is_some());
        }
        assert!(icon_reset_button_label(6, false).is_none());
        assert!(icon_reset_button_label(7, false).is_none());
        assert!(icon_reset_button_label(6, true).is_some());
        assert!(icon_reset_button_label(7, true).is_some());
    }

    #[test]
    fn web_icon_reset_sets_force_favicon_refetch_and_ime_commit_blocks_submit() {
        use cpui::{App, Context, Offscreen};

        struct EditorHarness(CpuiApp);
        impl App for EditorHarness {
            fn ui(&mut self, ui: &mut Ui<'_>) {
                render(&mut self.0, ui);
            }
        }

        let dir = tempfile::tempdir().unwrap();
        let mut app = CpuiApp::new_headless_for_preview(dir.path().to_path_buf(), false, true)
            .expect("headless app");
        app.store.ensure_categories().unwrap();
        app.refresh().unwrap();
        let cat_id = app
            .collections
            .iter()
            .find(|c| c.parent_id.is_some())
            .unwrap()
            .id;

        // Clicking "Web" on a URL item sets `force_favicon_refetch`; non-URL clears it.
        app.editor_state.open = true;
        app.editor_state.generation = 1;
        app.editor_state.hydrated_generation = 1;
        app.editor_state.collection_id = cat_id;
        app.editor_state.kind = 3;
        app.editor_state.name = "Docs".into();
        app.editor_state.target = "https://example.com".into();
        reset_to_default_icon(&mut app);
        assert!(app.editor_state.force_favicon_refetch);

        app.editor_state.kind = 1;
        reset_to_default_icon(&mut app);
        assert!(!app.editor_state.force_favicon_refetch);

        // Same-frame IME commit (preedit emptied on frame N+1 while committed text + Enter arrive)
        // must NOT prematurely trigger save_editor.
        app.editor_state.kind = 3;
        app.editor_state.name = "Docs".into();
        app.editor_state.target = "https://example.com".into();
        app.editor_state.focus_name_next = true;
        let (light, _) = crate::theme::themes();
        let mut renderer = Offscreen::new(460.0, 520.0, 1.0).unwrap();
        let mut ctx = Context::new(light);
        let mut harness = EditorHarness(app);
        ctx.frame(&mut renderer, &mut harness);

        // Frame 1: IME preedit active -> records `was_composing = true`
        ctx.input.preedit = "wen".into();
        ctx.frame(&mut renderer, &mut harness);
        assert!(harness.0.editor_state.was_composing);

        // Frame 2: IME commits text on the same frame as Enter -> must NOT save
        ctx.input.preedit.clear();
        ctx.input.text = "文".into();
        ctx.input.keys.push(Key::Enter);
        ctx.frame(&mut renderer, &mut harness);
        assert!(
            harness.0.store.entries().unwrap().is_empty(),
            "IME commit Enter must not prematurely save Editor"
        );

        // `apply_dropped_icon_paths` must ignore unsupported files and blocked editor states.
        let epoch_before = harness.0.editor_state.icon_epoch;
        apply_dropped_icon_paths(&mut harness.0, &[PathBuf::from(r"C:\notes.txt")]);
        assert_eq!(harness.0.editor_state.icon_epoch, epoch_before);
        harness.0.editor_state.discard_confirm = true;
        apply_dropped_icon_paths(&mut harness.0, &[PathBuf::from(r"C:\icon.png")]);
        assert_eq!(harness.0.editor_state.icon_epoch, epoch_before);
        harness.0.editor_state.discard_confirm = false;
        harness.0.editor_state.open = false;
        apply_dropped_icon_paths(&mut harness.0, &[PathBuf::from(r"C:\icon.png")]);
        assert_eq!(harness.0.editor_state.icon_epoch, epoch_before);
    }
}
