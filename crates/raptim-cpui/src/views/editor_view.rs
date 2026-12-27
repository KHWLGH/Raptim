//! Full M4 EditorWindow view: Fluent chrome, all 8 `Target` kinds, expandable Group -> Category
//! tree (rejecting read-only linked-folder subcategories), grouped 42-item `SystemAction` picker
//! with live vector previews, searchable AUMID installed-app picker, async PE icon library
//! gallery, keystroke modifier/paste parser, URL auto-switch + post-save favicon fetch, unified
//! `Store` validation & `dup_key` parity, and unsaved-changes discard protection.

mod logic;
mod modals;

use crate::state::CpuiApp;
use crate::theme::FluentPalette;
use crate::ui_helpers::{self, TreeKeyStep, step_category_tree};
use cpui::{Bitmap, CursorIcon, IconName, Key, KeyCode, Scrollbar, Ui};
use logic::{
    KeystrokeCapture, PeIconItem, build_category_tree_nodes, build_entry_draft_unchecked,
    builtin_system_action_hint, capture_keystroke, detect_target_kind_for_path,
    draft_fallback_icon, first_regular_category, icon_reset_button_label,
    is_default_system_action_name, is_editor_dirty, is_supported_drop_icon_file,
    is_valid_editable_category, keystroke_tokens, keystroke_value, kind_accent_color, kind_options,
    maybe_auto_switch_url, prepare_entry_for_save, resolve_icon_initial_dir,
    resolve_target_pe_path, should_extract_local_icon, should_fetch_url_favicon, show_mode_options,
    system_icon_dll,
};
use raptim_core::{
    hotkey::{self, KeystrokeInput},
    i18n, icons,
    importing::ExternalDrop,
    model::{Entry, ShowMode, SystemAction, Target, normalize_url_input, validate_name},
    paths, platform,
};
use std::{collections::HashSet, path::PathBuf};

/// Editor child window state (all pre-existing `pub` fields preserved for `state.rs`/`dock_loop.rs`).
#[derive(Default)]
pub struct EditorState {
    pub open: bool,
    pub editing_id: i64,
    pub generation: u64,
    pub(crate) dirty: bool,
    pub name: String,
    pub target: String,
    pub aliases: String,
    pub(crate) notes: String,
    pub kind: i32,
    pub collection_id: i64,
    pub(crate) error: String,
    pub(crate) discard_confirm: bool,
    pub icon_bytes: Vec<u8>,
    pub icon_bitmap: Option<Bitmap>,

    // Typed target fields & hydration snapshot (hydrated on `generation != hydrated_generation`)
    hydrated_generation: u64,
    pub(crate) original: Option<Entry>,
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
    pub(crate) recording_keystroke: bool,
    key_picker_open: bool,
    key_picker_filter: String,

    // Async icon extraction & save state
    icon_attempted: bool,
    icon_pending: bool,
    icon_auto_extracted: bool,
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
    focus_key_picker_filter_next: bool,
}

impl EditorState {
    fn load_target(&mut self, target: Target) {
        self.kind = target.kind_index();
        match target {
            Target::Program {
                path,
                arguments,
                working_dir,
                elevated,
                show,
            } => {
                self.target = path;
                self.arguments = arguments;
                self.working_dir = working_dir;
                self.elevated = elevated;
                self.show_mode = show.index();
            }
            Target::File { path } | Target::Folder { path } => self.target = path,
            Target::Url { url } => self.target = url,
            Target::Shortcut { path, show } => {
                self.target = path;
                self.show_mode = show.index();
            }
            Target::App { aumid } => self.target = aumid,
            Target::SystemAction { action } => {
                self.target.clear();
                self.system_action_index = action.index() as i32;
            }
            Target::Keystroke { keys } => {
                let parsed = KeystrokeInput::from_keys(&keys);
                self.key_ctrl = parsed.ctrl;
                self.key_alt = parsed.alt;
                self.key_shift = parsed.shift;
                self.key_win = parsed.win;
                self.key_input = parsed.primary;
                self.target.clear();
            }
        }
    }

    /// Marks editor state hydrated for headless offscreen previews so `editor_view::render`
    /// renders the populated fields directly without spawning async icon extraction threads.
    #[inline(never)]
    pub fn mark_preview_hydrated(&mut self) {
        self.hydrated_generation = self.generation;
        self.focus_name_next = false;
        self.focus_key_picker_filter_next = false;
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

    pub(crate) fn reset_transient_overlays(&mut self) {
        self.discard_confirm = false;
        self.collection_open = false;
        self.collection_expanded.clear();
        self.collection_cursor = 0;
        self.action_picker_open = false;
        self.action_filter.clear();
        self.focus_action_filter_next = false;
        self.recording_keystroke = false;
        self.key_picker_open = false;
        self.key_picker_filter.clear();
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
        self.icon_auto_extracted = false;
        self.icon_attempted = false;
        self.force_favicon_refetch = false;
        self.saving = false;
        self.was_composing = false;
        self.focus_key_picker_filter_next = false;
    }
}

/// Hydrates full typed target fields and original dirty-tracking snapshot whenever
/// `dock_loop.rs::open_editor` bumps `editor_state.generation`.
fn hydrate_if_needed(app: &mut CpuiApp) {
    if app.editor_state.hydrated_generation == app.editor_state.generation {
        return;
    }
    app.editor_state.hydrated_generation = app.editor_state.generation;
    let was_recording = app.editor_state.recording_keystroke;
    app.editor_state.reset_transient_overlays();
    if was_recording {
        app.defer_control(|app, _| app.sync_summon_inputs());
    }
    app.editor_state.error.clear();
    app.editor_state.focus_name_next = true;

    let editing_id = app.editor_state.editing_id;
    let existing = if editing_id != 0 {
        app.entry_by_id(editing_id).cloned()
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

        app.editor_state.load_target(entry.target);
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

    // Track IME composition across frames so Enter on the exact commit frame never saves or
    // triggers shortcuts prematurely.
    let composing = !ui.input().preedit.is_empty();
    let composing_blocked = composing
        || (app.editor_state.was_composing
            && (!ui.input().text.is_empty()
                || ui.input().ime_committed
                || ui.input().keys.contains(&Key::Escape)));
    let any_overlay = app.editor_state.any_overlay_open();
    let collection_open_before = app.editor_state.collection_open;
    let was_recording = app.editor_state.recording_keystroke;
    app.editor_state.last_scale_factor = ui.scale_factor();

    if !ui.dropped_files().is_empty() {
        apply_editor_drop(app, ExternalDrop::Files(ui.dropped_files().to_vec()));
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
                let native_mods = app.native_key_modifiers();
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

    let prev_kind = app.editor_state.kind;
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
    if actions.target_edited && !composing_blocked {
        maybe_auto_switch_url(
            editing,
            &mut app.editor_state.kind,
            &app.editor_state.target,
        );
    }
    let new_kind = app.editor_state.kind;
    if actions.target_edited || new_kind != prev_kind {
        app.editor_state.error.clear();
        app.editor_state.icon_attempted = false;
        if app.editor_state.icon_auto_extracted && (prev_kind == 3 || matches!(new_kind, 3 | 6 | 7))
        {
            app.editor_state.icon_bytes.clear();
            app.editor_state.icon_bitmap = None;
            app.editor_state.icon_auto_extracted = false;
        }
    }
    if new_kind != prev_kind {
        if prev_kind == 6 && new_kind != 6 && is_default_system_action_name(&app.editor_state.name)
        {
            app.editor_state.name.clear();
        }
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
        app.editor_state.key_picker_filter.clear();
        app.editor_state.key_picker_open = true;
        app.editor_state.focus_key_picker_filter_next = true;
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

    // Render active modal overlay on top of full-window scrim.
    let modal_t = ui.animate_enter(
        "editor_modal",
        app.editor_state.any_overlay_open(),
        crate::theme::motion_overlay(),
    );
    if app.editor_state.any_overlay_open() {
        modals::render_active_modal(app, ui, &palette, modal_t);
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

    let now_recording = app.editor_state.recording_keystroke;
    if was_recording || now_recording {
        crate::shell::set_recording_shortcut(crate::shell::hwnd_from_ui(ui), now_recording);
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
    target_edited: bool,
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
                        ui_helpers::editor_card(
                            ui,
                            palette,
                            i18n::t("基本信息", "Basics"),
                            &mut |ui| {
                                // Name row
                                ui_helpers::field_row(
                                    ui,
                                    palette,
                                    label_width,
                                    i18n::t("名称", "Name"),
                                    &mut |ui| {
                                let can_paste_link = !editing && matches!(state.kind, 0..=3)
                                    && state.target.is_empty() && state.name.is_empty();
                                let name_hint = if can_paste_link {
                                    i18n::t("输入名称或粘贴链接", "Enter a name or paste a link")
                                } else if state.kind == 3 {
                                    i18n::t("留空自动命名", "Leave blank for an automatic name")
                                } else {
                                    i18n::t("项目名称", "Item name")
                                };
                                let resp = ui
                                    .text_input(&mut state.name)
                                    .placeholder(name_hint)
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
                                    if can_paste_link && resp.pasted() && !composing && !field_ime
                                        && raptim_core::model::is_explicit_url(&state.name)
                                    {
                                        state.target = std::mem::take(&mut state.name);
                                        state.kind = 3;
                                    }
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
                            ui_helpers::field_row(
                                ui,
                                palette,
                                label_width,
                                i18n::t("图标", "Icon"),
                                &mut |ui| {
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
                                                ui.icon(draft_fallback_icon(state))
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
                            ui_helpers::field_row(
                                ui,
                                palette,
                                label_width,
                                i18n::t("类型", "Type"),
                                &mut |ui| {
                                    ui.select(&mut state.kind, &kind_options())
                                        .w_fill()
                                        .disabled(saving);
                                },
                            );

                            // Expandable Category Tree selector button
                            ui_helpers::field_row(
                                ui,
                                palette,
                                label_width,
                                i18n::t("所属分类", "Category"),
                                &mut |ui| {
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
                            &mut |ui| {
                                let kind = state.kind;
                                match kind {
                                    6 => {
                                        // SystemAction grouped selector with live icon preview
                                        ui_helpers::field_row(
                                            ui,
                                            palette,
                                            label_width,
                                            i18n::t("系统功能", "Action"),
                                            &mut |ui| {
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
                                        // Keystroke: streamlined 2-row layout — clickable keycap
                                        // recorder + searchable full-key picker + clear button, and
                                        // bi-directional modifier toggles (for OS-reserved combos).
                                        let tokens = keystroke_tokens(
                                            state.key_ctrl,
                                            state.key_alt,
                                            state.key_shift,
                                            state.key_win,
                                            &state.key_input,
                                        );
                                        let has_combo = !tokens.is_empty();
                                        let recording = state.recording_keystroke;
                                        ui_helpers::field_row(
                                            ui,
                                            palette,
                                            label_width,
                                            i18n::t("快捷键", "Shortcut"),
                                            &mut |ui| {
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
                                                                        "点击录制快捷键",
                                                                        "Click to record shortcut",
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
                                                                    "点击录制快捷键；系统拦截键请用右侧「选择按键」与下方修饰键组合",
                                                                    "Click to record shortcut; for OS-reserved combos, use Keys and the modifiers below",
                                                                ),
                                                            );
                                                        }
                                                        if !saving && rec_resp.clicked() {
                                                            state.recording_keystroke = !recording;
                                                            state.error.clear();
                                                            actions.recording_changed = true;
                                                        }
                                                        if ui
                                                            .button(i18n::t("选择按键", "Keys"))
                                                            .outline()
                                                            .disabled(saving)
                                                            .clicked()
                                                        {
                                                            actions.open_key_picker = true;
                                                        }
                                                        let clear_tip = i18n::t("清空", "Clear");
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
                                        ui_helpers::field_row(
                                            ui,
                                            palette,
                                            label_width,
                                            i18n::t("修饰键", "Modifiers"),
                                            &mut |ui| {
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
                                            3 => i18n::t("链接地址", "Link"),
                                            5 => i18n::t("应用标识", "App ID"),
                                            _ => i18n::t("目标路径", "Target path"),
                                        };
                                        let placeholder = match kind {
                                            3 => i18n::t(
                                                "example.com 或 steam://run/730",
                                                "example.com or steam://run/730",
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
                                        ui_helpers::field_row(
                                            ui,
                                            palette,
                                            label_width,
                                            target_label,
                                            &mut |ui| {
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
                                                    if let Some(norm) = normalize_url_input(raw) {
                                                        if norm != raw {
                                                            ui.text(format!("-> {norm}"))
                                                                .text_size(11)
                                                                .text_color(palette.muted)
                                                                .w_fill()
                                                                .truncate();
                                                        }
                                                    } else {
                                                        ui.text(i18n::t(
                                                            "请检查链接格式和协议",
                                                            "Check the link format and scheme.",
                                                        ))
                                                        .text_size(11)
                                                        .text_color(palette.danger);
                                                    }
                                                },
                                            );
                                        }

                                        // Path conversion row for local path targets (0, 1, 2, 4)
                                        if matches!(kind, 0 | 1 | 2 | 4) {
                                            ui_helpers::field_row(
                                                ui,
                                                palette,
                                                label_width,
                                                i18n::t("路径转换", "Path format"),
                                                &mut |ui| {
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
                                            ui_helpers::field_row(
                                                ui,
                                                palette,
                                                label_width,
                                                i18n::t("启动参数", "Arguments"),
                                                &mut |ui| {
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
                                            ui_helpers::field_row(
                                                ui,
                                                palette,
                                                label_width,
                                                i18n::t("工作目录", "Working dir"),
                                                &mut |ui| {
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
                                            ui_helpers::field_row(
                                                ui,
                                                palette,
                                                label_width,
                                                i18n::t("打开方式", "Run mode"),
                                                &mut |ui| {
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
                            &mut |ui| {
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
                        ui_helpers::editor_card(
                            ui,
                            palette,
                            i18n::t("搜索与备注", "Search & notes"),
                            &mut |ui| {
                                ui_helpers::field_row(
                                    ui,
                                    palette,
                                    label_width,
                                    i18n::t("别名", "Aliases"),
                                    &mut |ui| {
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

fn render_target_card(
    ui: &mut Ui<'_>,
    palette: &FluentPalette,
    title: &str,
    with_flush_footer: bool,
    fields: &mut dyn FnMut(&mut Ui<'_>),
    flush_footer: &mut dyn FnMut(&mut Ui<'_>),
) {
    if !with_flush_footer {
        ui_helpers::editor_card(ui, palette, title, fields);
        return;
    }
    ui_helpers::section_card(ui, palette, title, None, 0.0, 0.0, &mut |ui| {
        ui.column().w_fill().px(14).py(6).gap(6).children(|ui| {
            fields(ui);
        });
        flush_footer(ui);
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
        TreeKeyStep::Cursor { index, .. } => app.editor_state.collection_cursor = index,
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
    app.editor_state.icon_auto_extracted = false;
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
    if !app.spawn_callback(
        "raptim-editor-icon",
        move || platform::icon_for(&target, &base),
        move |app, icon| {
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
            app.editor_state.icon_auto_extracted = !app.editor_state.icon_bytes.is_empty();
            if was_clean && let Some(orig) = &mut app.editor_state.original {
                orig.icon = app.editor_state.icon_bytes.clone();
            }
            app.editor_state.dirty = is_editor_dirty(&app.editor_state);
        },
    ) {
        app.editor_state.icon_pending = false;
    }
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

fn accepts_dropped_target(state: &EditorState) -> bool {
    state.open
        && state.editing_id == 0
        && matches!(state.kind, 0..=4)
        && state.target.is_empty()
        && state.arguments.is_empty()
        && state.working_dir.is_empty()
        && !state.elevated
        && state.show_mode == 0
        && !state.was_composing
        && !state.saving
        && !state.any_overlay_open()
}

/// Import into the draft only. File reads and native icon extraction stay off the UI thread.
pub(crate) fn apply_editor_drop(app: &mut CpuiApp, data: ExternalDrop) {
    if !app.editor_state.open
        || app.editor_state.any_overlay_open()
        || app.editor_state.saving
        || app.file_dialog_open()
    {
        return;
    }
    hydrate_if_needed(app);
    let single_item_hint = i18n::t(
        "批量添加请拖到主窗口的分类或空白处",
        "Drop multiple items on a category or blank space in the main window.",
    );
    if let ExternalDrop::Files(paths) = &data {
        let shortcut = |path: &PathBuf| {
            path.extension().is_some_and(|ext| {
                ext.eq_ignore_ascii_case("url") || ext.eq_ignore_ascii_case("lnk")
            })
        };
        if paths.is_empty() || !paths.iter().all(shortcut) {
            apply_dropped_icon_paths(app, paths);
            return;
        }
        if paths.len() > 1 {
            app.editor_state.error = single_item_hint.into();
            return;
        }
    }
    let state = &mut app.editor_state;
    if !accepts_dropped_target(state) {
        return;
    }
    let collection = state.collection_id;
    let generation = state.generation;
    let kind = state.kind;
    state.icon_epoch = state.icon_epoch.wrapping_add(1);
    let epoch = state.icon_epoch;
    state.icon_pending = true;
    if !app.spawn_callback(
        "raptim-editor-drop",
        move || data.into_entries(collection),
        move |app, result| {
            let dialog_open = app.file_dialog_open();
            let state = &mut app.editor_state;
            if state.generation != generation || state.icon_epoch != epoch {
                return;
            }
            state.icon_pending = false;
            if dialog_open || state.kind != kind || !accepts_dropped_target(state) {
                return;
            }
            let entry = match result {
                Ok(mut entries) if entries.len() == 1 => entries.pop().unwrap(),
                Ok(_) => {
                    state.error = single_item_hint.into();
                    return;
                }
                Err(error) => {
                    state.error = error.to_string();
                    return;
                }
            };
            state.load_target(entry.target);
            if state.name.trim().is_empty() {
                state.name = entry.name;
            }
            if state.icon_bytes.is_empty() || state.icon_auto_extracted {
                state.icon_bitmap = crate::icons::display_bitmap(&entry.icon);
                state.icon_bytes = entry.icon;
                state.icon_auto_extracted = !state.icon_bytes.is_empty();
            }
            state.error.clear();
            state.dirty = is_editor_dirty(state);
        },
    ) {
        app.editor_state.icon_pending = false;
    }
}

/// Applies the first supported image or PE icon container dropped onto `EditorWindow`.
fn apply_dropped_icon_paths(app: &mut CpuiApp, paths: &[PathBuf]) {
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
    if !app.spawn_callback(
        "raptim-editor-icon-file",
        move || icons::from_file(&path).map_err(|e| e.to_string()),
        move |app, result| {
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
                    app.editor_state.icon_auto_extracted = false;
                    app.editor_state.icon_attempted = true;
                    app.editor_state.force_favicon_refetch = false;
                    app.editor_state.error.clear();
                    if app.editor_state.icon_picker_open {
                        close_icon_picker(app);
                    }
                }
                Err(err) => {
                    if app.editor_state.icon_picker_open {
                        app.editor_state.icon_picker_error = err;
                    } else {
                        app.editor_state.error = err;
                    }
                }
            }
        },
    ) {
        app.editor_state.icon_pending = false;
    }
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
    let path_for_work = path.clone();
    if !app.spawn_callback(
        "raptim-pe-icons",
        move || {
            icons::list_pe_icon_previews(&path_for_work, preview_edge, 1024)
                .map_err(|e| e.to_string())
        },
        move |app, result| {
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
        },
    ) {
        app.editor_state.icon_picker_loading = false;
    }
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
    if !app.spawn_callback(
        "raptim-pe-icon-apply",
        move || icons::extract_pe_icon_encoded(&source, index).map_err(|e| e.to_string()),
        move |app, result| {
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
                    app.editor_state.icon_auto_extracted = false;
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
        },
    ) {
        app.editor_state.icon_picker_loading = false;
    }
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
    if !app.spawn_callback(
        "raptim-app-picker",
        platform::installed_apps,
        move |app, apps| {
            if !app.editor_state.open
                || app.editor_state.generation != generation
                || app.editor_state.picker_epoch != epoch
                || !app.editor_state.picker_open
            {
                return;
            }
            app.editor_state.installed_apps = apps;
            app.editor_state.picker_loading = false;
        },
    ) {
        app.editor_state.picker_loading = false;
    }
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
            if validate_name(&app.editor_state.name).is_err()
                && !matches!(app.editor_state.kind, 3 | 7)
            {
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
    #[cfg(test)]
    if app.test_desktop.is_some() {
        return;
    }
    let base = app.data_dir.clone();
    let epoch = app.data_epoch;
    let expected_key = target.duplicate_key();
    app.spawn_callback(
        "raptim-post-save-icon",
        move || platform::icon_for(&target, &base),
        move |app, icon| {
            if icon.is_empty() || app.data_epoch != epoch {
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
        },
    );
}

#[cfg(test)]
mod tests;
