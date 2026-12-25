//! Unified secondary window (`SettingsWindow` / `EditorWindow`) lifecycle, decoration, layering,
//! scaling, OLE drop attachment, and clean application shutdown / update handoff.

use crate::shell::{self, WINDOW_MAIN, window_editor, window_settings};
use crate::state::{AppEvent, ChildWindowSlot, CpuiApp, EventSink, MAIN_MIN_LOGICAL};
use cpui::{AppControl, Options, Window};
use raptim_core::{
    i18n,
    importing::ExternalDrop,
    model::Target,
    platform::{self, NativeWindow, drop_target::DropEvent},
    policy::{Protection, ShowSource},
    windowing,
};
use std::{path::PathBuf, sync::atomic::Ordering, time::Instant};

struct ChildDecorateCtx {
    main_hwnd: NativeWindow,
    main_visible: bool,
    protection_normal: bool,
    file_dialog_open: bool,
    child_topmost: bool,
    ui_scale_percent: u16,
    theme_mode: u8,
    after_apply: bool,
}

struct ChildSlotOutcome {
    initialized_hwnd: bool,
    closed: bool,
}

fn sync_child_slot(
    slot: &mut ChildWindowSlot,
    state_open: &mut bool,
    win: Window,
    events: &EventSink,
    ctx: &ChildDecorateCtx,
    app: &mut AppControl<'_>,
) -> ChildSlotOutcome {
    let mut outcome = ChildSlotOutcome {
        initialized_hwnd: false,
        closed: false,
    };
    if app.windows().contains(&win) {
        let was_pending = std::mem::take(&mut slot.open_pending);
        let hwnd = shell::hwnd_from_control(app, win);
        if !slot.hwnd_initialized {
            if hwnd != 0 {
                slot.hwnd_initialized = true;
                outcome.initialized_hwnd = true;
                shell::decorate(hwnd);
                shell::install_shell_subclass(hwnd, false, events.clone());
                if ctx.main_hwnd != 0 {
                    shell::set_owner(hwnd, ctx.main_hwnd);
                    shell::center_child(hwnd, ctx.main_hwnd);
                }
                let os_scale = shell::os_scale_factor(hwnd);
                let work = platform::geometry(hwnd).map(|(_, w)| w);
                let eff = shell::effective_scale_for(
                    os_scale,
                    ctx.ui_scale_percent,
                    work,
                    slot.scale_mode,
                );
                slot.target_zoom = (eff / os_scale.max(0.5)).clamp(0.5, 3.0);
                let (min_w, min_h) = windowing::scaled_min_physical_size(
                    slot.min_logical.0,
                    slot.min_logical.1,
                    eff,
                    work,
                );
                shell::set_min_physical_size(hwnd, min_w, min_h);
                shell::topmost(hwnd, ctx.child_topmost);
                shell::apply_native_dark_mode(hwnd, ctx.theme_mode);
            }
            if (slot.hwnd_initialized || was_pending)
                && *state_open
                && ctx.main_visible
                && ctx.protection_normal
            {
                if ctx.file_dialog_open {
                    app.show_window_unfocused(win);
                } else {
                    app.show_window(win);
                    app.focus_window(win);
                }
            }
        }
    } else if ctx.after_apply || !slot.open_pending {
        slot.mark_closed();
        *state_open = false;
        outcome.closed = true;
    }
    outcome
}

fn sync_slot_min_physical_size(slot: &ChildWindowSlot, hwnd: NativeWindow, ui_scale_percent: u16) {
    if hwnd == 0 {
        return;
    }
    let os_scale = shell::os_scale_factor(hwnd);
    let work = platform::geometry(hwnd).map(|(_, w)| w);
    let eff = shell::effective_scale_for(os_scale, ui_scale_percent, work, slot.scale_mode);
    let (min_w, min_h) =
        windowing::scaled_min_physical_size(slot.min_logical.0, slot.min_logical.1, eff, work);
    shell::set_min_physical_size(hwnd, min_w, min_h);
}

#[allow(clippy::too_many_arguments)]
fn request_open_child_slot(
    slot: &mut ChildWindowSlot,
    state_open: &mut bool,
    win: Window,
    title: &str,
    main_hwnd: NativeWindow,
    child_hwnd: NativeWindow,
    ui_scale_percent: u16,
    theme_mode: u8,
    child_topmost: bool,
    file_dialog_open: bool,
    build_options: fn(&str, (f32, f32), f32) -> Options,
    app: &mut AppControl<'_>,
) {
    *state_open = true;
    if app.windows().contains(&win) {
        slot.open_pending = false;
        if child_hwnd != 0 {
            shell::topmost(child_hwnd, child_topmost);
            shell::apply_native_dark_mode(child_hwnd, theme_mode);
        }
        if file_dialog_open {
            app.show_window_unfocused(win);
        } else {
            app.show_window(win);
            app.focus_window(win);
        }
    } else if !slot.open_pending {
        let os_scale = if main_hwnd != 0 {
            shell::os_scale_factor(main_hwnd)
        } else {
            1.0
        };
        let work = if main_hwnd != 0 {
            platform::geometry(main_hwnd).map(|(_, w)| w)
        } else {
            None
        };
        let zoom = shell::window_zoom_for(os_scale, ui_scale_percent, work, slot.scale_mode);
        slot.target_zoom = zoom;
        let init_size = windowing::initial_child_logical_size_for_work(
            slot.base_logical,
            os_scale,
            ui_scale_percent,
            work,
            slot.scale_mode,
        );
        app.open_window(win, build_options(title, init_size, zoom));
        slot.open_pending = true;
    }
}

fn editor_options_adapter(title: &str, size: (f32, f32), _zoom: f32) -> Options {
    shell::editor_window_options(title, size)
}

impl CpuiApp {
    pub(super) fn ensure_child_windows_decorated(
        &mut self,
        app: &mut AppControl<'_>,
        after_apply: bool,
    ) {
        let ctx = ChildDecorateCtx {
            main_hwnd: self.main_hwnd(app),
            main_visible: self.is_main_visible(app),
            protection_normal: self.policy.protection() == Protection::Normal,
            file_dialog_open: self.file_dialog_open(),
            child_topmost: self.child_topmost(app),
            ui_scale_percent: self.settings.ui_scale_percent,
            theme_mode: self.settings.theme_mode,
            after_apply,
        };
        let events = self.events.clone();
        let _ = sync_child_slot(
            &mut self.settings_window,
            &mut self.settings_state.open,
            window_settings(),
            &events,
            &ctx,
            app,
        );
        let editor_outcome = sync_child_slot(
            &mut self.editor_window,
            &mut self.editor_state.open,
            window_editor(),
            &events,
            &ctx,
            app,
        );
        if editor_outcome.initialized_hwnd {
            self.install_editor_drop(app);
        } else if editor_outcome.closed {
            self.editor_drop = None;
        }
    }

    pub(super) fn sync_shortcut_recording_flags(&self, app: &AppControl<'_>) {
        if self.settings_window.hwnd_initialized {
            shell::set_recording_shortcut(
                self.settings_hwnd(app),
                self.settings_state.recording_hotkey || self.settings_state.recording_pin_shortcut,
            );
        }
        if self.editor_window.hwnd_initialized {
            shell::set_recording_shortcut(
                self.editor_hwnd(app),
                self.editor_state.recording_keystroke,
            );
        }
        if self.main_hwnd_initialized {
            let suppress_alt_space = self.settings.pin_shortcut_enabled
                && raptim_core::hotkey::parse_pin_shortcut(&self.settings.pin_shortcut)
                    .is_ok_and(|sc| sc.modifiers == 1 && sc.key == 0x20);
            shell::set_suppress_alt_space_menu(self.main_hwnd(app), suppress_alt_space);
        }
    }

    pub(crate) fn should_focus_main_on_post_show(&self) -> bool {
        !self.any_child_open_or_pending()
    }

    pub(super) fn sync_all_min_physical_sizes(&self, app: &AppControl<'_>) {
        let main_hwnd = self.main_hwnd(app);
        if main_hwnd != 0 && self.dock_overhang.is_none() {
            let work = platform::geometry(main_hwnd).map(|(_, w)| w);
            let (min_w, min_h) = windowing::scaled_min_physical_size(
                MAIN_MIN_LOGICAL.0,
                MAIN_MIN_LOGICAL.1,
                self.main_effective_scale.max(0.5),
                work,
            );
            shell::set_min_physical_size(main_hwnd, min_w, min_h);
        }
        sync_slot_min_physical_size(
            &self.settings_window,
            self.settings_hwnd(app),
            self.settings.ui_scale_percent,
        );
        sync_slot_min_physical_size(
            &self.editor_window,
            self.editor_hwnd(app),
            self.settings.ui_scale_percent,
        );
    }

    pub(super) fn rescale_child_slot(
        slot: &mut ChildWindowSlot,
        hwnd: NativeWindow,
        ui_scale_percent: u16,
    ) {
        if hwnd == 0 || !platform::native_ready(hwnd) {
            return;
        }
        let Some((rect, work)) = platform::geometry(hwnd) else {
            return;
        };
        let os_sf = shell::os_scale_factor(hwnd);
        if slot.reconcile_base {
            let old_eff = (os_sf * slot.target_zoom).max(0.5);
            slot.base_logical = windowing::reconcile_base_logical(
                Some(slot.base_logical),
                rect,
                work,
                old_eff,
                slot.min_logical,
            );
        }
        let new_eff =
            shell::effective_scale_for(os_sf, ui_scale_percent, Some(work), slot.scale_mode);
        slot.target_zoom = (new_eff / os_sf.max(0.5)).clamp(0.5, 3.0);
        let (new_w, new_h) = windowing::scaled_physical_size(
            slot.base_logical.0,
            slot.base_logical.1,
            new_eff,
            work,
        );
        let (min_w, min_h) = windowing::scaled_min_physical_size(
            slot.min_logical.0,
            slot.min_logical.1,
            new_eff,
            Some(work),
        );
        shell::set_min_physical_size(hwnd, min_w, min_h);
        let target = windowing::recentered_rect(rect, new_w as i32, new_h as i32, work);
        shell::set_bounds(hwnd, target);
        shell::request_redraw_hwnd(hwnd);
    }

    pub fn wants_topmost(&self) -> bool {
        !self.file_dialog_open()
            && self.policy.protection() == Protection::Normal
            && (self.saved_window.always_on_top || self.main_view.pinned)
    }

    pub fn child_topmost(&self, app: &AppControl<'_>) -> bool {
        let hwnd = self.main_hwnd(app);
        !self.file_dialog_open() && (shell::is_topmost(hwnd) || self.wants_topmost())
    }

    pub fn apply_main_topmost(&self, enabled: bool, app: &AppControl<'_>) {
        let enabled = enabled && !self.file_dialog_open();
        let hwnd = self.main_hwnd(app);
        if hwnd != 0 {
            shell::topmost(hwnd, enabled);
        }
        self.sync_child_layering(app);
    }

    pub fn restore_topmost_after_dialog(&self, app: &AppControl<'_>) {
        if !self.is_main_visible(app) {
            return;
        }
        let want = self.edge_motion.is_some()
            || self.wants_topmost()
            || (self.policy.protection() == Protection::Normal && self.phase.is_collapsed());
        self.apply_main_topmost(want, app);
    }

    pub fn sync_child_layering(&self, app: &AppControl<'_>) {
        let main_hwnd = self.main_hwnd(app);
        let main_topmost = !self.file_dialog_open() && shell::is_topmost(main_hwnd);
        let settings_hwnd = self.settings_hwnd(app);
        if settings_hwnd != 0 && self.is_settings_visible(app) {
            shell::topmost(settings_hwnd, main_topmost);
            if main_hwnd != 0 {
                shell::set_owner(settings_hwnd, main_hwnd);
            }
        }
        let editor_hwnd = self.editor_hwnd(app);
        if editor_hwnd != 0 && self.is_editor_visible(app) {
            shell::topmost(editor_hwnd, main_topmost);
            if main_hwnd != 0 {
                shell::set_owner(editor_hwnd, main_hwnd);
            }
        }
    }

    pub fn open_settings(&mut self, page: Option<i32>, app: &mut AppControl<'_>) {
        if !self.allowed(ShowSource::Settings, app) {
            return;
        }
        if !self.ensure_main_window_open(app) {
            self.pending_main_ready.push(Box::new(move |this, ctrl| {
                this.open_settings(page, ctrl);
            }));
            return;
        }
        if self.settings_state.open && page.is_some() {
            if self.settings_state.recording_hotkey || self.settings_state.recording_pin_shortcut {
                self.settings_state.recording_hotkey = false;
                self.settings_state.recording_pin_shortcut = false;
                self.sync_summon_inputs();
            }
            if self.settings_state.legal_open {
                self.settings_state.close_legal();
            }
        }
        if let Some(p) = page {
            self.settings_state.page = p.clamp(0, 3);
        }
        self.user_summon_edge(app);
        let silent = std::mem::take(&mut self.silent_startup);
        self.show_main_after_allowed(ShowSource::Settings, silent, app);
        self.request_open_settings_window(app);
        self.sync_poll_timer(app);
    }

    pub(super) fn request_open_settings_window(&mut self, app: &mut AppControl<'_>) {
        let main_hwnd = self.main_hwnd(app);
        let settings_hwnd = self.settings_hwnd(app);
        let child_topmost = self.child_topmost(app);
        let file_dialog_open = self.file_dialog_open();
        let ui_scale_percent = self.settings.ui_scale_percent;
        let theme_mode = self.settings.theme_mode;
        let title = i18n::t("设置", "Settings");
        request_open_child_slot(
            &mut self.settings_window,
            &mut self.settings_state.open,
            window_settings(),
            title,
            main_hwnd,
            settings_hwnd,
            ui_scale_percent,
            theme_mode,
            child_topmost,
            file_dialog_open,
            shell::settings_window_options,
            app,
        );
    }

    fn finish_child_close(&mut self, win: Window, app: &mut AppControl<'_>) {
        self.focus_hide.reset();
        self.edge_since = Instant::now();
        app.close_window(win);
        self.evaluate(app);
        if self.policy.protection() == Protection::Normal
            && self.is_main_visible(app)
            && !self.phase.is_collapsed()
            && !self.any_child_open_or_pending()
        {
            self.main_view.clear_focus_next = true;
            app.focus_window(WINDOW_MAIN);
            self.post_apply(AppEvent::PostShowSync { focus_main: true });
        }
        self.schedule_interaction(app);
        self.sync_poll_timer(app);
    }

    pub fn close_settings(&mut self, app: &mut AppControl<'_>) {
        if self.file_dialog_open() {
            let msg = i18n::t("请先关闭文件选择窗口", "Please close the file dialog first");
            self.settings_state.status = msg.into();
            self.status(msg);
            return;
        }
        let hwnd = self.settings_hwnd(app);
        if hwnd != 0
            && let Some((rect, work)) = platform::geometry(hwnd)
        {
            let os = shell::os_scale_factor(hwnd);
            let eff = (os * self.settings_window.target_zoom).max(0.5);
            self.settings_window.base_logical = windowing::reconcile_base_logical(
                Some(self.settings_window.base_logical),
                rect,
                work,
                eff,
                self.settings_window.min_logical,
            );
        }
        self.settings_state.open = false;
        self.settings_window.mark_closed();
        self.settings_state.recording_hotkey = false;
        self.settings_state.recording_pin_shortcut = false;
        self.sync_summon_inputs();
        self.settings_state.close_legal();
        self.settings_state.restore_confirm = false;
        self.settings_state.status.clear();
        self.settings_state.hotkey_error.clear();
        self.settings_state.pin_shortcut_error.clear();
        self.settings_state.protected_error.clear();
        self.settings_state.saved_until = None;
        self.settings_state.ui_scale_draft = None;
        self.settings_state.strip_width_draft = None;
        self.settings_state.update_check_generation =
            self.settings_state.update_check_generation.wrapping_add(1);
        self.settings_state.checking_update = false;
        self.settings_state.update_version.clear();
        self.settings_state.update_release_url = None;
        self.settings_state.update_release = None;
        self.settings_state.update_notice_expires = None;
        if let Some(cancel) = self.settings_state.update_cancel.take() {
            cancel.store(true, Ordering::SeqCst);
        }
        self.settings_state.update_install_generation = self
            .settings_state
            .update_install_generation
            .wrapping_add(1);
        self.settings_state.update_install = crate::views::settings_view::UpdateInstallPhase::Idle;
        self.restore_generation = self.restore_generation.wrapping_add(1);
        self.pending_import = None;
        self.finish_child_close(window_settings(), app);
    }

    pub fn open_editor(&mut self, entry_id: i64, app: &mut AppControl<'_>) {
        if self.is_data_import_busy() {
            self.status(i18n::t(
                "正在导入数据，请完成后再编辑项目",
                "Wait for data import to finish before editing items",
            ));
            return;
        }
        if self.file_dialog_open() {
            self.status(i18n::t(
                "请先关闭文件选择窗口",
                "Please close the file dialog first",
            ));
            return;
        }
        if !self.allowed(ShowSource::Editor, app) {
            return;
        }
        if !self.ensure_main_window_open(app) {
            self.pending_main_ready.push(Box::new(move |this, ctrl| {
                this.open_editor(entry_id, ctrl);
            }));
            return;
        }
        if self.editor_state.open && self.editor_state.dirty {
            let win = window_editor();
            if app.windows().contains(&win) {
                app.show_window(win);
                app.focus_window(win);
            }
            self.status(i18n::t(
                "请先保存或放弃当前正在编辑的项目",
                "Save or discard the current unsaved item edit first",
            ));
            return;
        }
        if !self.settings.hide_category_rail
            && entry_id == 0
            && self.settings.is_linked_category(self.collection)
        {
            self.status(i18n::t(
                "关联文件夹分类为只读镜像，无法手动添加项目",
                "Linked folder category is a read-only mirror; cannot add items manually",
            ));
            return;
        }
        if self.editor_state.recording_keystroke {
            self.editor_state.recording_keystroke = false;
            self.sync_summon_inputs();
        }
        self.user_summon_edge(app);
        self.editor_state.generation = self.editor_state.generation.wrapping_add(1);
        self.editor_state.error.clear();
        self.editor_state.discard_confirm = false;
        self.editor_state.dirty = false;
        if let Some(existing) = self.entries.iter().find(|e| e.id == entry_id).cloned() {
            self.editor_state.editing_id = existing.id;
            self.editor_state.name = existing.name;
            self.editor_state.aliases = existing.aliases;
            self.editor_state.notes = existing.notes;
            self.editor_state.kind = existing.target.kind_index();
            self.editor_state.target = existing.target.value().to_string();
            self.editor_state.collection_id = existing.collection_id;
            let bytes = self.store.icon_bytes(existing.id).unwrap_or_default();
            self.editor_state.icon_bitmap =
                crate::icons::display_bitmap(&bytes).or_else(|| match existing.target {
                    Target::SystemAction { action } => {
                        Some(self.icon_store.system_action_bitmap(action, 48))
                    }
                    _ => None,
                });
            self.editor_state.icon_bytes = bytes;
        } else {
            self.editor_state.editing_id = 0;
            self.editor_state.name.clear();
            self.editor_state.aliases.clear();
            self.editor_state.notes.clear();
            self.editor_state.kind = 0;
            self.editor_state.target.clear();
            self.editor_state.collection_id = self.collection;
            self.editor_state.icon_bytes.clear();
            self.editor_state.icon_bitmap = None;
        }
        self.request_open_editor_window(entry_id, app);
        self.sync_poll_timer(app);
    }

    pub(super) fn request_open_editor_window(&mut self, entry_id: i64, app: &mut AppControl<'_>) {
        let main_hwnd = self.main_hwnd(app);
        let editor_hwnd = self.editor_hwnd(app);
        let child_topmost = self.child_topmost(app);
        let file_dialog_open = self.file_dialog_open();
        let ui_scale_percent = self.settings.ui_scale_percent;
        let theme_mode = self.settings.theme_mode;
        let title = if entry_id == 0 {
            i18n::t("添加项目", "Add Item")
        } else {
            i18n::t("编辑项目", "Edit Item")
        };
        request_open_child_slot(
            &mut self.editor_window,
            &mut self.editor_state.open,
            window_editor(),
            title,
            main_hwnd,
            editor_hwnd,
            ui_scale_percent,
            theme_mode,
            child_topmost,
            file_dialog_open,
            editor_options_adapter,
            app,
        );
    }

    pub fn close_editor(&mut self, app: &mut AppControl<'_>) {
        if self.file_dialog_open() {
            self.status(i18n::t(
                "请先关闭文件选择窗口",
                "Please close the file dialog first",
            ));
            return;
        }
        self.editor_drop = None;
        self.editor_state.open = false;
        self.editor_window.mark_closed();
        self.editor_state.dirty = false;
        self.editor_state.discard_confirm = false;
        self.editor_state.reset_transient_overlays();
        self.editor_state.original = None;
        self.editor_state.recording_keystroke = false;
        self.sync_summon_inputs();
        self.editor_state.error.clear();
        self.editor_state.icon_bytes.clear();
        self.editor_state.icon_bitmap = None;
        self.editor_state.generation = self.editor_state.generation.wrapping_add(1);
        self.finish_child_close(window_editor(), app);
    }

    pub fn install_editor_drop(&mut self, app: &AppControl<'_>) {
        if self.editor_drop.is_some() {
            return;
        }
        let hwnd = self.editor_hwnd(app);
        if hwnd == 0 {
            return;
        }
        let sink = self.events.clone();
        if let Ok(registration) = shell::register_drop_target(hwnd, move |event| {
            if let DropEvent::Data(ExternalDrop::Files(paths), _, _) = event
                && !paths.is_empty()
            {
                sink.send(AppEvent::EditorDrop(paths));
            }
        }) {
            self.editor_drop = Some(registration);
        }
    }

    /// Handles file paths dropped onto `WINDOW_EDITOR` via Raptim's Win32 OLE drop target,
    /// delegating to `editor_view::apply_dropped_icon_paths` for both image files and PE icon
    /// containers and requesting an immediate EditorWindow redraw.
    pub fn handle_editor_drop(&mut self, paths: Vec<PathBuf>, app: &AppControl<'_>) {
        if !self.editor_state.open || self.file_dialog_open() || paths.is_empty() {
            return;
        }
        crate::views::editor_view::apply_dropped_icon_paths(self, &paths);
        let hwnd = self.editor_hwnd(app);
        if hwnd != 0 {
            shell::request_redraw_hwnd(hwnd);
        }
    }

    pub fn request_quit(&mut self, app: &mut AppControl<'_>) {
        if self.settings_state.is_updating() && self.pending_update.lock().unwrap().is_none() {
            self.status(i18n::t(
                "正在下载或应用更新，请等待完成或先取消",
                "Update in progress; wait or cancel first",
            ));
            return;
        }
        if self.importing || self.is_data_import_busy() || !self.pending_files.is_empty() {
            self.status(i18n::t(
                "正在收录或导入数据，请完成后再退出",
                "Importing data; wait until finished before exiting",
            ));
            return;
        }
        if self.file_dialog_open() {
            self.status(i18n::t(
                "请先关闭文件选择窗口",
                "Please close the file dialog first",
            ));
            return;
        }
        self.save_window(true, app);
        // Revoke OLE drop targets BEFORE `app.quit()` tears down HWNDs (`DestroyWindow`).
        self.editor_drop = None;
        self.external_drop = None;
        self.phase.hide_to_tray();
        self.quitting = true;
        app.quit();
    }

    /// Commits a verified, backed-up staged update and exits the event loop cleanly so the
    /// post-exit handler can rename-in-place and launch the new executable.
    pub fn begin_update_restart(
        &mut self,
        app: &mut AppControl<'_>,
        staged: platform::StagedUpdate,
    ) {
        *self.pending_update.lock().unwrap() = Some(staged);
        self.save_window(true, app);
        self.editor_drop = None;
        self.external_drop = None;
        self.phase.hide_to_tray();
        self.quitting = true;
        app.quit();
    }
}
