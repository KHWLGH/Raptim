//! Top-level CPUI event-loop coordinator (`on_update`, `handle_event`, `handle_ui_command`),
//! pure lifecycle guards, and headless multi-turn integration tests.
//!
//! Submodules:
//! - [`child_windows`]: unified `SettingsWindow` / `EditorWindow` lifecycle, layering, and quit/update handoff
//! - [`window_ops`]: main window docking, spring motion, DPI/scale, protection policy, and summon/hide
//! - [`library_ops`]: library hydration, search, icon cache/backfill, item launching, drops, and linked folders

mod child_windows;
mod library_ops;
mod window_ops;

use crate::shell::{self, WINDOW_MAIN, window_editor, window_settings};
use crate::state::{
    AppEvent, CpuiApp, MAIN_DEFAULT_LOGICAL, MAIN_MIN_LOGICAL, UiCommand, spawn_bg,
};
use cpui::AppControl;
use raptim_core::{
    docking::{self, CollapsedAppearance, Edge},
    i18n,
    model::{Collection, Settings, Target},
    paths,
    platform::{self, NativeSignal, NativeWindow, SummonTrigger},
    policy::{Protection, ShowSource},
    session::MainWindowPhase,
};
use std::{
    collections::HashMap,
    sync::Arc,
    time::{Duration, Instant},
};

/// Cursor distance from the reveal hotzone beyond which the collapsed poll drops to half rate.
pub(super) const APPROACH_MARGIN_PX: i32 = 96;
pub(super) const POLL_INTERVAL: Duration = Duration::from_millis(500);
pub(super) const EVAL_COOLDOWN: Duration = Duration::from_millis(120);

pub fn can_save_window_phase(phase: &MainWindowPhase) -> bool {
    !matches!(
        phase,
        MainWindowPhase::Hidden { .. } | MainWindowPhase::ProtectedSuspended { .. }
    )
}

pub fn eval_throttle_remaining(elapsed: Duration, cooldown: Duration) -> Option<Duration> {
    if elapsed < cooldown {
        Some(
            cooldown
                .saturating_sub(elapsed)
                .max(Duration::from_millis(1)),
        )
    } else {
        None
    }
}

pub fn linked_sync_matches(
    current_epoch: u64,
    reply_epoch: u64,
    active_gen: Option<u64>,
    reply_gen: u64,
) -> bool {
    current_epoch == reply_epoch && active_gen == Some(reply_gen)
}

pub(crate) fn can_return_to_dock_on_hide(
    keep_dock_on_summon: bool,
    edge_hide: bool,
    pinned: bool,
    position_restored: bool,
    protection_normal: bool,
    auxiliary_open: bool,
) -> bool {
    keep_dock_on_summon
        && edge_hide
        && !pinned
        && position_restored
        && protection_normal
        && !auxiliary_open
}

pub(crate) fn should_defer_post_hide_cleanup(native_visible: bool) -> bool {
    native_visible
}

fn trigger_for_source(source: ShowSource) -> Option<SummonTrigger> {
    match source {
        ShowSource::Hotkey => Some(SummonTrigger::Hotkey),
        ShowSource::MiddleClick => Some(SummonTrigger::MiddleClick),
        ShowSource::DesktopDoubleClick => Some(SummonTrigger::DesktopDoubleClick),
        ShowSource::TaskbarDoubleClick => Some(SummonTrigger::TaskbarDoubleClick),
        ShowSource::EdgeHover => Some(SummonTrigger::EdgeHover),
        ShowSource::Tray => Some(SummonTrigger::Tray),
        ShowSource::SecondaryInstance => Some(SummonTrigger::SecondaryInstance),
        _ => None,
    }
}

pub(crate) fn should_reposition_on_summon(
    source: ShowSource,
    summon_pos: u8,
    auxiliary_open: bool,
    dragging: bool,
    sizing: bool,
) -> bool {
    trigger_for_source(source).is_some_and(SummonTrigger::applies_summon_position)
        && summon_pos != Settings::SUMMON_POSITION_REMEMBER
        && !auxiliary_open
        && !dragging
        && !sizing
}

#[allow(clippy::too_many_arguments)]
pub(crate) fn can_toggle_summon_off(
    source: ShowSource,
    main_visible: bool,
    collapsed: bool,
    edge_progress: f32,
    edge_motion_active: bool,
    window_active: bool,
    native_visible: bool,
    editor_open: bool,
    settings_open: bool,
    file_dialog_open: bool,
    modal_open: bool,
    tools_open: bool,
    inline_editing: bool,
    search_open: bool,
    batch_mode: bool,
    more_open: bool,
) -> bool {
    main_visible
        && !collapsed
        && edge_progress == 0.0
        && !edge_motion_active
        && window_active
        && native_visible
        && !editor_open
        && !settings_open
        && !file_dialog_open
        && !modal_open
        && !tools_open
        && !inline_editing
        && (!search_open
            || trigger_for_source(source).is_some_and(SummonTrigger::dismisses_search_on_toggle))
        && !batch_mode
        && !more_open
}

/// Cycles through subcategories of `group_id` only, wrapping inside that group and
/// never switching the active top-level group. Returns `None` when the group has
/// fewer than two subcategories.
pub(super) fn step_category_in_group(
    collections: &[Collection],
    group_id: i64,
    current_category: i64,
    step: i32,
) -> Option<i64> {
    let ids: Vec<i64> = collections
        .iter()
        .filter(|c| c.parent_id == Some(group_id))
        .map(|c| c.id)
        .collect();
    if ids.len() <= 1 {
        return None;
    }
    let current = ids
        .iter()
        .position(|&id| id == current_category)
        .unwrap_or(0);
    let next = if step >= 0 {
        (current + 1) % ids.len()
    } else {
        (current + ids.len() - 1) % ids.len()
    };
    Some(ids[next])
}

/// Resolves the best writable target category for importing discovered software,
/// falling back to the first non-linked subcategory when `preferred` is read-only.
pub(crate) fn resolve_discover_target_category(
    preferred: i64,
    collections: &[Collection],
    settings: &Settings,
) -> Option<i64> {
    if collections
        .iter()
        .any(|c| c.id == preferred && c.parent_id.is_some() && !settings.is_linked_category(c.id))
    {
        return Some(preferred);
    }
    collections
        .iter()
        .find(|c| c.parent_id.is_some() && !settings.is_linked_category(c.id))
        .map(|c| c.id)
}

impl CpuiApp {
    pub fn main_hwnd(&self, app: &AppControl<'_>) -> NativeWindow {
        shell::hwnd_from_control(app, WINDOW_MAIN)
    }

    pub fn settings_hwnd(&self, app: &AppControl<'_>) -> NativeWindow {
        shell::hwnd_from_control(app, window_settings())
    }

    pub fn editor_hwnd(&self, app: &AppControl<'_>) -> NativeWindow {
        shell::hwnd_from_control(app, window_editor())
    }

    pub fn is_main_visible(&self, app: &AppControl<'_>) -> bool {
        app.is_window_visible(WINDOW_MAIN)
    }

    pub fn is_settings_visible(&self, app: &AppControl<'_>) -> bool {
        app.is_window_visible(window_settings())
    }

    pub fn is_editor_visible(&self, app: &AppControl<'_>) -> bool {
        app.is_window_visible(window_editor())
    }

    /// Queues an event strictly for the next `App::update` turn (after `Runner::apply` completes
    /// any pending window creation, `ShowWindow`, or focus changes from this turn).
    pub(crate) fn post_apply(&mut self, event: AppEvent) {
        self.next_turn_events.push(event);
    }

    fn sync_wake_deadline(&self, app: &mut AppControl<'_>) {
        let deadline = self
            .scheduler
            .as_ref()
            .and_then(|sched| sched.next_deadline());
        app.wake_at(deadline);
    }

    /// Ensures `WINDOW_MAIN` is open and has a live Win32 HWND.
    ///
    /// Returns `true` when `WINDOW_MAIN`'s HWND already exists. When `WINDOW_MAIN` was kept lazily
    /// unopened on `--silent`, queues `app.open_window(WINDOW_MAIN, ...)` once and returns `false`
    /// so the caller can queue its continuation in `self.pending_main_ready` for the next turn.
    pub fn ensure_main_window_open(&mut self, app: &mut AppControl<'_>) -> bool {
        if self.main_hwnd(app) != 0 {
            self.main_opened = true;
            return true;
        }
        if !self.main_opened {
            let initial_size = self
                .main_base_logical
                .filter(|&(w, h)| w >= MAIN_MIN_LOGICAL.0 && h >= MAIN_MIN_LOGICAL.1)
                .unwrap_or(MAIN_DEFAULT_LOGICAL);
            app.open_window(WINDOW_MAIN, shell::main_window_options(initial_size));
            self.main_opened = true;
        }
        false
    }

    fn init_native_services(&mut self, app: &mut AppControl<'_>) -> bool {
        let Some(notify) = self.native_notify.take() else {
            return true;
        };
        let init = (|| -> std::result::Result<(), String> {
            let hotkey = platform::Hotkey::new(
                Arc::clone(&notify),
                self.settings.hotkey_enabled && self.policy.hotkey_enabled(),
                &self.settings.hotkey,
            )?;
            let mut mouse_hook = platform::MouseHook::new(Arc::clone(&notify));
            mouse_hook.configure(self.mouse_hook_config(self.policy.hotkey_enabled()));
            if let Some(instance) = &mut self._instance {
                instance.listen(Arc::clone(&notify));
            }
            let foreground = platform::ForegroundWatch::new(Arc::clone(&notify))?;
            let frame_clock = platform::FrameClock::new(Arc::clone(&notify))?;
            let tray = platform::Tray::new(notify)?;
            self.hotkey = Some(hotkey);
            self.mouse_hook = Some(mouse_hook);
            self._foreground = Some(foreground);
            self.frame_clock = Some(frame_clock);
            self.tray = Some(tray);
            self.sync_tray_states();
            Ok(())
        })();
        if let Err(err) = init {
            *self.startup_error.lock().unwrap() = Some(err);
            self.quitting = true;
            app.quit();
            return false;
        }
        true
    }

    /// Runs on every CPUI `App::update` wakeup: lazily opens `Window::MAIN` when needed, drains
    /// post-`apply` continuations, due zero-thread timer slots, and queued FIFO events, decorates
    /// child windows, and updates `app.wake_at(...)` to the earliest armed timer deadline.
    pub fn on_update(&mut self, app: &mut AppControl<'_>) {
        if !self.bootstrapped {
            self.bootstrapped = true;
            self.events.attach_waker(app.waker());
            let startup_dock = self.settings.effective_edge_hide()
                && self.saved_window.edge.and_then(Edge::from_id).is_some();
            if !self.silent_startup || startup_dock {
                self.ensure_main_window_open(app);
                // Wake on the very next pass once `Runner::apply` has created the hidden HWND.
                self.post_apply(AppEvent::StartupShow);
                self.events.wake_now();
                self.sync_wake_deadline(app);
                return;
            }
            // `--silent` with no docked edge to restore: keep `WINDOW_MAIN` lazily unopened
            // (`cpui::run_in_background` runs cleanly with 0 windows while `Raptim.TrayHost`
            // handles tray/hotkey/middle-click/single-instance events).
            self.silent_startup = false;
            self.start_initial_icon_backfill();
            self.sync_all_linked_categories();
            self.sync_poll_timer(app);
        }

        // Drain events strictly deferred until after the previous turn's `Runner::apply`.
        let turn_events = std::mem::take(&mut self.next_turn_events);
        for event in turn_events {
            self.handle_event(event, app);
        }

        // Drain actions that were waiting for `WINDOW_MAIN`'s HWND to be created.
        if self.main_hwnd(app) != 0 {
            if !self.pending_main_ready.is_empty() {
                let ready = std::mem::take(&mut self.pending_main_ready);
                for task in ready {
                    task(self, app);
                }
            }
        } else if self.main_opened && !app.windows().contains(&WINDOW_MAIN) {
            // Guard against spin if `open_window(WINDOW_MAIN)` ever failed.
            self.main_opened = false;
            self.pending_main_ready.clear();
        }

        self.ensure_child_windows_decorated(app, true);

        loop {
            let mut progressed = false;
            if let Some(sched) = &mut self.scheduler {
                let due = sched.take_due(Instant::now());
                if due.eval {
                    progressed = true;
                    self.handle_event(AppEvent::EvaluateProtection, app);
                }
                if due.interaction {
                    progressed = true;
                    self.handle_event(AppEvent::InteractionTick, app);
                }
                if due.poll {
                    progressed = true;
                    self.handle_event(AppEvent::PollTick, app);
                }
            }
            while let Ok(event) = self.events_rx.try_recv() {
                progressed = true;
                self.handle_event(event, app);
            }
            while !self.deferred_control.is_empty() {
                progressed = true;
                let batch = std::mem::take(&mut self.deferred_control);
                for task in batch {
                    task(self, app);
                }
            }
            if self.main_hwnd(app) != 0 && !self.pending_main_ready.is_empty() {
                progressed = true;
                let ready = std::mem::take(&mut self.pending_main_ready);
                for task in ready {
                    task(self, app);
                }
            }
            if !progressed {
                self.events.mark_flushed();
                if let Ok(event) = self.events_rx.try_recv() {
                    self.events.mark_scheduled();
                    self.handle_event(event, app);
                    continue;
                }
                if !self.deferred_control.is_empty() {
                    self.events.mark_scheduled();
                    continue;
                }
                break;
            }
        }

        // Re-check child decoration if a command in this batch opened settings/editor.
        // Because `app.open_window` is deferred until `Runner::apply` runs AFTER `on_update`
        // returns, pass `after_apply = false` so newly pending windows keep `*_state.open = true`.
        self.ensure_child_windows_decorated(app, false);
        self.sync_shortcut_recording_flags(app);

        if !self.next_turn_events.is_empty()
            || (!self.pending_main_ready.is_empty() && self.main_opened)
            || self.any_child_pending()
        {
            self.events.wake_now();
        }
        self.sync_wake_deadline(app);
    }

    pub(crate) fn handle_event(&mut self, event: AppEvent, app: &mut AppControl<'_>) {
        match event {
            AppEvent::StartupShow => {
                self.ensure_main_hwnd_subclass(app);
                self.show_main(ShowSource::Startup, app);
                if let Some(prev) = self.updated_from_version.take() {
                    let curr = env!("CARGO_PKG_VERSION");
                    self.status(if i18n::is_en() {
                        format!("Updated from v{prev} to v{curr}")
                    } else {
                        format!("已从 v{prev} 更新至 v{curr}")
                    });
                }
                if self.native_notify.is_some() {
                    // Visible launch: defer `Tray::new()` (and native hooks) until the next turn
                    // AFTER `Runner::apply` has mapped and painted `WINDOW_MAIN`.
                    self.post_apply(AppEvent::FinishStartup);
                } else {
                    self.start_initial_icon_backfill();
                    self.sync_all_linked_categories();
                    self.sync_poll_timer(app);
                }
            }
            AppEvent::FinishStartup => {
                if self.quitting {
                    return;
                }
                if !self.init_native_services(app) {
                    return;
                }
                self.start_initial_icon_backfill();
                self.sync_all_linked_categories();
                self.schedule_interaction(app);
                self.sync_poll_timer(app);
            }
            AppEvent::PostShowSync { focus_main } => {
                if !self.is_main_visible(app) {
                    return;
                }
                let hwnd = self.main_hwnd(app);
                if hwnd == 0 {
                    return;
                }
                if focus_main && !self.phase.is_collapsed() && !self.file_dialog_open() {
                    if self.should_focus_main_on_post_show()
                        && !platform::app_has_focus()
                        && !shell::focus(hwnd)
                    {
                        app.focus_window(WINDOW_MAIN);
                    }
                    if self.phase.dock_anchor().is_some() && self.settings.effective_edge_hide() {
                        let focused = platform::app_has_focus();
                        if focused {
                            self.dock_had_focus = true;
                        }
                        self.edge_hold.arm(Instant::now(), focused);
                    }
                }
                if self.phase.dock_anchor().is_none() && self.saved_window.edge.is_some() {
                    self.save_window(true, app);
                }
                self.install_external_drop(app);
                self.sync_child_layering(app);
                if self.visible_icons.is_empty() {
                    self.update_visible_icons(app);
                }
                self.schedule_interaction(app);
                self.sync_poll_timer(app);
            }
            AppEvent::PostHideMain => {
                let hwnd = self.main_hwnd(app);
                if hwnd != 0 && !platform::is_native_visible(hwnd) {
                    shell::set_collapsed_appearance(hwnd, CollapsedAppearance::Normal);
                    shell::set_opacity(hwnd, 1.0, false);
                }
            }
            AppEvent::HideToTray => {
                self.hide_all(app);
            }
            AppEvent::UiCommand(cmd) => {
                self.handle_ui_command(cmd, app);
            }
            AppEvent::Native(signal, ticket) => {
                if signal.requires_ticket() {
                    self.evaluate(app);
                    if ticket != self.policy.ticket() {
                        return;
                    }
                }
                match signal {
                    NativeSignal::Summon(trigger) => {
                        self.handle_summon(trigger, app);
                    }
                    NativeSignal::StatusMessage(text) => self.status(text),
                    NativeSignal::TrayShow => self.show_main(ShowSource::Tray, app),
                    NativeSignal::TraySettings => self.open_settings(None, app),
                    NativeSignal::TrayQuit => self.request_quit(app),
                    NativeSignal::TrayRestorePosition => self.restore_main_position(app),
                    NativeSignal::SecondaryInstanceSummon => {
                        self.show_main(ShowSource::SecondaryInstance, app)
                    }
                    NativeSignal::FrameClockTick(generation) => {
                        if self
                            .frame_clock
                            .as_ref()
                            .is_some_and(|fc| fc.acknowledge(generation))
                        {
                            self.tick_window(true, app);
                            self.schedule_interaction(app);
                        }
                    }
                    NativeSignal::ForegroundChanged => {
                        self.evaluate_suggested(app);
                        self.schedule_interaction(app);
                    }
                    NativeSignal::DisplayChanged => {
                        platform::invalidate_monitors();
                        self.sync_dock_geometry(app);
                        self.evaluate_suggested(app);
                    }
                    NativeSignal::TrayTogglePin => {
                        self.main_view.pinned = !self.main_view.pinned;
                        self.apply_pin(ShowSource::Tray, app);
                    }
                    NativeSignal::TrayToggleProtectionBypass => {
                        self.toggle_protection_bypass(app);
                    }
                    NativeSignal::SystemThemeChanged => {
                        platform::invalidate_system_dark_mode();
                        platform::invalidate_animations_cache();
                        self.apply_theme(app);
                    }
                    NativeSignal::SessionEnding => {
                        self.save_window(true, app);
                        self.editor_drop = None;
                        self.external_drop = None;
                        self.phase.hide_to_tray();
                        self.quitting = true;
                        if let Some(tray) = &self.tray {
                            tray.ack_session_ending();
                        }
                        app.quit();
                    }
                }
            }
            AppEvent::PollTick => {
                if self.should_poll_tick(app) {
                    self.evaluate(app);
                }
                if self.is_main_visible(app)
                    && self.settings.effective_edge_hide()
                    && self.phase.is_collapsed()
                    && self.edge_motion.is_none()
                    && !self.drag.is_engaged()
                    && self
                        .policy
                        .allows(ShowSource::Restore, self.policy.ticket())
                {
                    self.sync_dock_geometry(app);
                }
                if !self.pending_files.is_empty() {
                    self.process_files();
                }
                self.save_window(false, app);
                self.sync_poll_timer(app);
            }
            AppEvent::InteractionTick => {
                if !self.collapsed_probe(app) {
                    self.tick_window(true, app);
                }
                self.schedule_interaction(app);
            }
            AppEvent::EvaluateProtection => {
                self.evaluate_suggested(app);
                self.schedule_interaction(app);
            }
            AppEvent::WindowInteraction => {
                self.initialize_native_state(app);
                self.tick_window(false, app);
                self.schedule_interaction(app);
            }
            AppEvent::WindowMoved => {
                self.initialize_native_state(app);
                if self.edge_motion.is_none() {
                    self.tick_window(false, app);
                    self.schedule_interaction(app);
                }
            }
            AppEvent::ScaleChanged => {
                self.sync_zoom_targets(app);
                self.sync_dock_overhang(app);
                self.sync_all_min_physical_sizes(app);
                self.sync_edge_ui(app);
                self.update_visible_icons(app);
            }
            AppEvent::DockMonitorSync => {
                self.reconcile_dock_monitor_scale(app);
            }
            AppEvent::IconsDecoded => {
                self.update_visible_icons(app);
            }
            AppEvent::ExternalDropHover(screen_x, screen_y) => {
                let hwnd = self.main_hwnd(app);
                if let Some((r, _)) = platform::geometry(hwnd) {
                    let scale = self.main_effective_scale.max(0.5);
                    self.main_view.external_pos = (
                        (screen_x - r.x) as f32 / scale,
                        (screen_y - r.y) as f32 / scale,
                    );
                }
                self.main_view.drop_hover = true;
            }
            AppEvent::ExternalDropLeave => {
                self.main_view.drop_hover = false;
            }
            AppEvent::ExternalDrop(drop_data) => {
                self.handle_external_drop(drop_data, app);
            }
            AppEvent::EditorDrop(paths) => {
                self.handle_editor_drop(paths, app);
            }
            AppEvent::BatchIconsReady { epoch, icons } => {
                if epoch != self.data_epoch {
                    return;
                }
                let _ = self.store.acknowledge_data_version();
                let mut prefetched: HashMap<i64, Vec<u8>> = HashMap::new();
                for (id, key, icon) in icons {
                    let stale = self
                        .icon_index
                        .get(&id)
                        .and_then(|slot| self.entries.get(slot.index))
                        .is_none_or(|e| {
                            self.has_icon.contains(&id) || e.target.duplicate_key() != key
                        });
                    if stale {
                        continue;
                    }
                    self.has_icon.insert(id);
                    let revision = self.bump_icon_rev(id);
                    if let Some(slot) = self.icon_index.get_mut(&id) {
                        slot.fingerprint = revision;
                    }
                    self.icon_store.remove_all(&id);
                    prefetched.insert(id, icon);
                }
                if !prefetched.is_empty() {
                    self.library_mutation_seq = self.library_mutation_seq.wrapping_add(1);
                    self.update_visible_icons_with_prefetched(app, &prefetched);
                }
            }
            AppEvent::RefreshIconReady {
                epoch,
                id,
                key,
                old_rev,
                new_icon,
            } => {
                if epoch != self.data_epoch {
                    return;
                }
                if new_icon.is_empty() {
                    self.status(i18n::t(
                        "无法从目标提取图标，保留当前图标",
                        "Could not extract icon from target; kept existing icon",
                    ));
                    return;
                }
                let usable = self
                    .icon_index
                    .get(&id)
                    .and_then(|slot| self.entries.get(slot.index))
                    .is_some_and(|e| {
                        self.icon_revs.get(&id).copied().unwrap_or(0) == old_rev
                            && e.target.duplicate_key() == key
                    });
                if usable && self.replace_icon(id, new_icon) {
                    self.update_visible_icons(app);
                    self.status(i18n::t("图标缓存已刷新", "Icon cache refreshed"));
                }
            }
            AppEvent::FilesReady(result) => {
                self.importing = false;
                let outcome = result.and_then(|mut entries| {
                    if self.settings.relative_paths {
                        for entry in &mut entries {
                            if let Ok(t) =
                                paths::convert_target(&entry.target, &self.data_dir, true)
                            {
                                entry.target = t;
                            }
                        }
                    }
                    self.store.add_entries(&entries).map_err(|e| e.to_string())
                });
                match outcome {
                    Ok((added, duplicates)) => {
                        self.library_mutation_seq = self.library_mutation_seq.wrapping_add(1);
                        self.status(if i18n::is_en() {
                            format!("Added {added} item(s), skipped {duplicates} duplicate(s)")
                        } else {
                            format!("已添加 {added} 项，跳过 {duplicates} 项重复目标")
                        });
                        self.report_refresh(app);
                    }
                    Err(e) => self.status(format!("{}: {e}", i18n::t("未添加", "Not added"))),
                }
            }
            AppEvent::RestorePrepared { generation, result } => {
                if generation == self.restore_generation {
                    match result {
                        Ok(data) => {
                            self.settings_state.recording_hotkey = false;
                            self.settings_state.recording_pin_shortcut = false;
                            self.sync_summon_inputs();
                            self.settings_state.status.clear();
                            self.pending_import = Some(*data);
                            self.settings_state.restore_confirm = true;
                        }
                        Err(error) => self.settings_state.status = error,
                    }
                }
            }
            AppEvent::ImportParsed {
                generation,
                source_id,
                path,
                result,
            } => {
                if !self.tools_state.import_open || generation != self.tools_state.import_generation
                {
                    return;
                }
                match result {
                    Ok(data) => {
                        crate::views::tools_view::logic::begin_external_import_apply(
                            self, source_id, path, data,
                        );
                    }
                    Err(error) => {
                        crate::views::tools_view::logic::close_import(self);
                        self.status(error);
                    }
                }
                self.sync_poll_timer(app);
            }
            AppEvent::ImportApplied {
                task_id,
                epoch,
                result,
            } => {
                self.import_apply_inflight = false;
                self.tools_state.import_busy_source = None;
                if task_id != self.import_task_seq || epoch != self.data_epoch {
                    return;
                }
                match result {
                    Ok(payload) => {
                        let message =
                            crate::views::tools_view::logic::apply_external_import_completion(
                                self, *payload,
                            );
                        crate::views::tools_view::logic::close_import(self);
                        self.update_visible_icons(app);
                        self.status(message);
                    }
                    Err(error) => {
                        crate::views::tools_view::logic::close_import(self);
                        self.status(error);
                    }
                }
                self.sync_poll_timer(app);
            }
            AppEvent::LaunchFinished(id, failure) => {
                let restore_anchor = self.restore_dock_after_launch.take();
                self.main_view.busy = false;
                self.evaluate(app);
                match failure {
                    None => {
                        if let Some(anchor) = restore_anchor
                            && matches!(self.phase, MainWindowPhase::Hidden { .. })
                            && !self.is_main_visible(app)
                            && self.settings.effective_edge_hide()
                            && !self.main_view.pinned
                            && self
                                .policy
                                .allows(ShowSource::Restore, self.policy.ticket())
                        {
                            self.summon_return_anchor = None;
                            self.restore_dock_collapsed(Some(anchor), false, app);
                        }
                        if self.settings.recent_items && self.icon_index.contains_key(&id) {
                            self.recent.retain(|item| *item != id);
                            self.recent.insert(0, id);
                            self.recent.truncate(10);
                            if self.main_view.search_open
                                && self.main_view.search_query.trim().is_empty()
                            {
                                self.refresh_search_results();
                                self.update_visible_icons(app);
                            }
                        }
                    }
                    Some(failure) => {
                        if (!self.is_main_visible(app) || self.phase.is_collapsed())
                            && self.allowed(ShowSource::Restore, app)
                        {
                            self.show_main_after_allowed(ShowSource::Restore, false, app);
                        }
                        self.status(failure.message.clone());
                        self.main_view.modal =
                            Some(crate::views::main_view::MainModal::RelocateEntry {
                                id: failure.entry,
                                message: failure.message,
                                relocatable: failure.relocatable,
                            });
                    }
                }
            }
            AppEvent::LinkedFolderScanned {
                epoch,
                generation,
                collection_id,
                path,
                manual,
                result,
            } => {
                self.finish_linked_folder_scan(
                    epoch,
                    generation,
                    collection_id,
                    path,
                    manual,
                    result,
                    app,
                );
            }
            AppEvent::DiscoveredAppsReady {
                generation,
                collection_id,
                apps,
            } => {
                if self.tools_state.discover_open
                    && generation == self.tools_state.discover_generation
                {
                    let preferred = if self.tools_state.discover_collection != 0 {
                        self.tools_state.discover_collection
                    } else {
                        collection_id
                    };
                    if let Some(resolved) = resolve_discover_target_category(
                        preferred,
                        &self.collections,
                        &self.settings,
                    ) {
                        self.tools_state.discover_collection = resolved;
                    }
                    self.tools_state.discovered_checked = vec![false; apps.len()];
                    self.tools_state.discovered = apps;
                    self.tools_state.discover_loading = false;
                }
            }
            AppEvent::Callback(cb) => {
                cb(self);
            }
        }
    }

    pub(crate) fn handle_ui_command(&mut self, cmd: UiCommand, app: &mut AppControl<'_>) {
        match cmd {
            UiCommand::SelectGroup(id) => {
                self.group = id;
                self.collection = self
                    .browsing
                    .group_categories
                    .get(&id)
                    .copied()
                    .unwrap_or(id);
                self.clear_non_batch_selection();
                self.rebuild_navigation();
                self.update_visible_icons(app);
                self.sync_visible_linked_categories(false);
            }
            UiCommand::SelectCategory(id) => {
                self.collection = self.category_for(id);
                self.browsing
                    .group_categories
                    .insert(self.group, self.collection);
                self.clear_non_batch_selection();
                self.rebuild_navigation();
                self.update_visible_icons(app);
                self.sync_visible_linked_categories(false);
            }
            UiCommand::LaunchEntry {
                id,
                elevated,
                confirmed,
            } => {
                self.launch_entry(id, elevated, confirmed, app);
            }
            UiCommand::SetSearchScope(scope) => {
                self.main_view.search_scope = scope;
                self.refresh_search_results();
                self.update_visible_icons(app);
            }
            UiCommand::ClearRecent => {
                self.recent.clear();
                self.refresh_search_results();
                self.update_visible_icons(app);
            }
            UiCommand::TogglePin => {
                self.main_view.pinned = !self.main_view.pinned;
                self.apply_pin(ShowSource::Hotkey, app);
            }
            UiCommand::StartTitleDrag => {
                self.begin_title_drag(app);
            }
            UiCommand::StartBlankDrag => {
                let hwnd = self.main_hwnd(app);
                if hwnd != 0 && !self.drag.is_engaged() {
                    let cursor = platform::cursor();
                    let inside_client =
                        platform::geometry(hwnd).is_some_and(|(r, _)| docking::contains(r, cursor));
                    if inside_client
                        && !platform::cursor_on_resize_border(hwnd, cursor, self.main_resize_mask())
                    {
                        self.begin_title_drag(app);
                    }
                }
            }
            UiCommand::RequestHideMain => {
                self.hide_all(app);
            }
            UiCommand::OpenEditor(id) => {
                self.open_editor(id, app);
            }
            UiCommand::CloseEditor => {
                if self.file_dialog_open() {
                    self.status(i18n::t(
                        "请先关闭文件选择窗口",
                        "Please close the file dialog first",
                    ));
                } else if self.editor_state.dirty {
                    self.editor_state.discard_confirm = true;
                } else {
                    self.close_editor(app);
                }
            }
            UiCommand::OpenSettings(page) => {
                self.open_settings(page, app);
            }
            UiCommand::CloseSettings => {
                self.close_settings(app);
            }
            UiCommand::StepUiScale(delta) => {
                self.step_ui_scale(delta, app);
            }
            UiCommand::ViewChange(change) => {
                self.apply_view_change(change, app);
            }
            UiCommand::OpenDiscover => {
                let requested = if self.tools_state.discover_collection != 0 {
                    self.tools_state.discover_collection
                } else {
                    self.collection
                };
                crate::views::tools_view::close_all_and_cleanup(self);
                self.tools_state.discover_collection = requested;
                crate::views::tools_view::start_discover_scan(self);
            }
            UiCommand::OpenBroken => {
                crate::views::tools_view::close_all_and_cleanup(self);
                self.tools_state.broken_open = true;
                self.tools_state.broken_loading = false;
            }
            UiCommand::OpenConversion(relative) => {
                crate::views::tools_view::close_all_and_cleanup(self);
                self.tools_state.conversion_open = true;
                self.tools_state.conversion_relative = relative;
                let scope = self.current_scope();
                self.tools_state.conversion_preview =
                    Some(raptim_core::commands::conversion_preview(
                        &self.entries,
                        &scope,
                        &self.data_dir,
                        relative,
                    ));
            }
            UiCommand::OpenImport => {
                if self.file_dialog_open() {
                    self.status(i18n::t(
                        "请先关闭文件选择窗口",
                        "Please close the file dialog first",
                    ));
                    return;
                }
                if self.editor_state.open {
                    self.status(i18n::t(
                        "请先保存或取消项目编辑",
                        "Save or discard the current item edit first",
                    ));
                    return;
                }
                if self.is_data_import_busy() {
                    self.status(i18n::t(
                        "正在导入数据，请稍候",
                        "Data import is already running",
                    ));
                    return;
                }
                if self.settings_state.open {
                    self.close_settings(app);
                }
                if !self.is_main_visible(app) {
                    self.user_summon_edge(app);
                    self.show_main_after_allowed(ShowSource::Settings, false, app);
                }
                crate::views::tools_view::close_all_and_cleanup(self);
                self.tools_state.open_preview_import();
                app.focus_window(WINDOW_MAIN);
            }
            UiCommand::ConfirmDestructiveAction => {
                if let Some(id) = self.main_view.take_confirmed_action() {
                    self.launch_entry(id, false, true, app);
                }
            }
            UiCommand::MoveEntry { id, direction } => {
                if let Err(e) = self.store.move_entry(id, direction) {
                    self.status(e);
                }
                self.report_refresh(app);
            }
            UiCommand::MoveEntryTo { id, destination } => {
                if let Err(e) = self.store.move_to_collection(id, destination) {
                    self.status(e);
                }
                self.report_refresh(app);
            }
            UiCommand::CopyEntryTo { id, destination } => {
                match self.store.copy_to_collection(id, destination) {
                    Ok(_) => {
                        self.report_refresh(app);
                        self.status(i18n::t("已复制到所选分类", "Copied to selected category"));
                    }
                    Err(e) => self.status(e),
                }
            }
            UiCommand::SortCurrentScope => {
                let scope = self.current_scope();
                if let Err(e) = self.store.sort_names(&scope) {
                    self.status(e);
                }
                self.report_refresh(app);
            }
            UiCommand::RestoreMainPosition => {
                self.restore_main_position(app);
            }
            UiCommand::OpenDataDir => {
                let data_dir = self.data_dir.clone();
                let sink = self.events.clone();
                spawn_bg("raptim-open-data-dir", move || {
                    if let Err(e) = platform::launch(&Target::Folder {
                        path: data_dir.to_string_lossy().into_owned(),
                    }) {
                        sink.send(AppEvent::Native(
                            NativeSignal::StatusMessage(e.message()),
                            0,
                        ));
                    }
                });
            }
            UiCommand::StepGroup(step) => {
                self.step_group(step, app);
            }
            UiCommand::StepCategory(step) => {
                self.step_category(step, app);
            }
            UiCommand::EntryAction { id, action } => {
                self.handle_entry_action(id, action, app);
            }
            UiCommand::MoveCategoryToGroup {
                category_id,
                group_id,
            } => {
                self.move_category_to_group(category_id, group_id, app);
            }
            UiCommand::ReorderCollection { id, direction } => {
                self.reorder_collection_step(id, direction, app);
            }
            UiCommand::LinkedFolder { category_id, op } => {
                self.handle_linked_folder_op(category_id, op, app);
            }
            UiCommand::CancelInlineName => {
                self.main_view.inline_edit = None;
                self.main_view.inline_error.clear();
            }
            UiCommand::CollapseOrHideOnEscape => {
                if self.tools_state.any_open() {
                    if !self.tools_state.import_open
                        || (!self.is_data_import_busy() && !self.file_dialog_open())
                    {
                        crate::views::tools_view::close_all_and_cleanup(self);
                    }
                } else if self.main_view.modal_open() {
                    self.main_view.dismiss_modal();
                } else if self.main_view.inline_edit.is_some() {
                    self.main_view.inline_edit = None;
                    self.main_view.inline_error.clear();
                } else if self.main_view.search_open {
                    self.dismiss_search_state(app);
                } else if self.main_view.selected_id != 0 {
                    self.main_view.selected_id = 0;
                    self.main_view.keyboard_focus = false;
                } else if self.phase.dock_anchor().is_some()
                    && self.settings.effective_edge_hide()
                    && !self.main_view.pinned
                {
                    self.collapse_docked_edge(app);
                } else {
                    self.hide_all(app);
                }
            }
        }
    }

    pub fn status(&mut self, text: impl ToString) {
        let text = text.to_string();
        if self.policy.protection() != Protection::Normal {
            self.notices.push(text);
            return;
        }
        self.main_view.status = text;
    }

    pub fn dismiss_search_state(&mut self, app: &AppControl<'_>) {
        if !self.main_view.search_open
            && !self.main_view.search_from_typing
            && !self.main_view.search_input_focused
            && !self.main_view.focus_search_next
        {
            return;
        }
        self.main_view.search_open = false;
        self.main_view.search_from_typing = false;
        self.main_view.focus_search_next = false;
        self.main_view.search_input_focused = false;
        self.main_view.search_select_all_next = false;
        self.main_view.search_caret_end_next = false;
        self.main_view.search_query.clear();
        self.search_results.clear();
        self.update_visible_icons(app);
    }

    pub fn clear_grid_focus(&mut self) {
        self.main_view.clear_grid_focus();
        self.clear_non_batch_selection();
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use raptim_core::{docking::DockAnchor, windowing::Rect};
    use std::{path::PathBuf, sync::atomic::Ordering};

    #[test]
    fn save_window_phase_guards_hidden_and_protected() {
        let rect = Rect {
            x: 0,
            y: 0,
            width: 400,
            height: 540,
        };
        let work = Rect {
            x: 0,
            y: 0,
            width: 1920,
            height: 1040,
        };
        let anchor = DockAnchor::new(Edge::Right, rect, work, 1.0, "DISPLAY1".into());
        let mut phase = MainWindowPhase::hidden(Some(Edge::Right));
        assert!(!can_save_window_phase(&phase));
        phase.dock_at(anchor, false, false);
        assert!(can_save_window_phase(&phase));
        phase.enter_protection(true, true, false, None);
        assert!(!can_save_window_phase(&phase));
        phase.float_window();
        assert!(can_save_window_phase(&phase));
        phase.hide_to_tray();
        assert!(!can_save_window_phase(&phase));
    }

    #[test]
    fn eval_throttle_and_linked_sync_guards_behave_deterministically() {
        assert_eq!(
            eval_throttle_remaining(Duration::from_millis(40), EVAL_COOLDOWN),
            Some(Duration::from_millis(80))
        );
        assert_eq!(
            eval_throttle_remaining(Duration::from_millis(120), EVAL_COOLDOWN),
            None
        );
        assert!(linked_sync_matches(3, 3, Some(9), 9));
        assert!(!linked_sync_matches(4, 3, Some(9), 9));
        assert!(!linked_sync_matches(3, 3, Some(10), 9));
        assert!(!linked_sync_matches(3, 3, None, 9));
    }

    #[test]
    fn step_category_in_group_wraps_without_crossing_groups() {
        let cols = vec![
            Collection {
                id: 1,
                parent_id: None,
                name: "G1".into(),
                position: 0,
            },
            Collection {
                id: 11,
                parent_id: Some(1),
                name: "A".into(),
                position: 0,
            },
            Collection {
                id: 12,
                parent_id: Some(1),
                name: "B".into(),
                position: 1,
            },
            Collection {
                id: 2,
                parent_id: None,
                name: "G2".into(),
                position: 1,
            },
            Collection {
                id: 21,
                parent_id: Some(2),
                name: "C".into(),
                position: 0,
            },
            Collection {
                id: 22,
                parent_id: Some(2),
                name: "D".into(),
                position: 1,
            },
            Collection {
                id: 3,
                parent_id: None,
                name: "G3".into(),
                position: 2,
            },
            Collection {
                id: 31,
                parent_id: Some(3),
                name: "Only".into(),
                position: 0,
            },
        ];

        // Forward wraps inside group 1 and never lands on group 2's categories.
        assert_eq!(step_category_in_group(&cols, 1, 11, 1), Some(12));
        assert_eq!(step_category_in_group(&cols, 1, 12, 1), Some(11));
        // Backward wraps inside group 1 only.
        assert_eq!(step_category_in_group(&cols, 1, 11, -1), Some(12));
        assert_eq!(step_category_in_group(&cols, 1, 12, -1), Some(11));

        // A single-subcategory group never steps out to another group.
        assert_eq!(step_category_in_group(&cols, 3, 31, 1), None);
        assert_eq!(step_category_in_group(&cols, 3, 31, -1), None);
        // Group with no subcategories is a no-op.
        assert_eq!(step_category_in_group(&cols, 999, 0, 1), None);
    }

    #[test]
    fn resolve_discover_target_category_skips_linked_folders_and_groups() {
        use raptim_core::model::LinkedFolder;

        let cols = vec![
            Collection {
                id: 1,
                parent_id: None,
                name: "Work".into(),
                position: 0,
            },
            Collection {
                id: 10,
                parent_id: Some(1),
                name: "Linked".into(),
                position: 0,
            },
            Collection {
                id: 11,
                parent_id: Some(1),
                name: "Regular".into(),
                position: 1,
            },
        ];
        let mut settings = Settings::default();
        settings.linked_folders.push(LinkedFolder {
            collection_id: 10,
            path: r"C:\Demo".into(),
        });

        // Preferred writable category is preserved.
        assert_eq!(
            resolve_discover_target_category(11, &cols, &settings),
            Some(11)
        );
        // Preferred linked category or group ID falls back to the first writable subcategory.
        assert_eq!(
            resolve_discover_target_category(10, &cols, &settings),
            Some(11)
        );
        assert_eq!(
            resolve_discover_target_category(1, &cols, &settings),
            Some(11)
        );

        // When every subcategory is linked, returns None.
        settings.linked_folders.push(LinkedFolder {
            collection_id: 11,
            path: r"C:\Demo2".into(),
        });
        assert_eq!(resolve_discover_target_category(11, &cols, &settings), None);
    }

    fn headless_with_waker() -> (CpuiApp, cpui::Waker, Arc<std::sync::atomic::AtomicUsize>) {
        let app = CpuiApp::new_headless_for_preview(PathBuf::from(r"D:\Tools\Raptim"), false, true)
            .expect("headless app");
        let wakes = Arc::new(std::sync::atomic::AtomicUsize::new(0));
        let wakes_ref = Arc::clone(&wakes);
        let waker = cpui::Waker::new(move || {
            wakes_ref.fetch_add(1, Ordering::SeqCst);
        });
        app.events.attach_waker(waker.clone());
        (app, waker, wakes)
    }

    #[test]
    fn settings_opens_and_focuses_on_first_click_across_apply_turns() {
        let (mut app, waker, wakes) = headless_with_waker();
        app.main_opened = true;

        // Turn 1: trigger Settings open twice in the same update turn (before `Runner::apply`).
        app.defer_control(|this, ctrl| {
            this.request_open_settings_window(ctrl);
            this.request_open_settings_window(ctrl);
        });
        wakes.store(0, Ordering::SeqCst);
        let turn1 = cpui::doctest::update_with(&[WINDOW_MAIN], &[], &waker, |ctrl| {
            app.on_update(ctrl);
        });
        assert_eq!(
            turn1.opened,
            vec![window_settings()],
            "should queue open_window exactly once"
        );
        assert!(
            app.settings_state.open,
            "post-loop ensure_child_windows_decorated must preserve settings_state.open while pending"
        );
        assert!(app.settings_window.open_pending);
        assert!(
            wakes.load(Ordering::SeqCst) >= 1,
            "on_update must wake the next turn after mark_flushed so Turn 2 shows the window"
        );

        // Turn 2: `Runner::apply` created `window_settings()` hidden.
        wakes.store(0, Ordering::SeqCst);
        let turn2 = cpui::doctest::update_with(
            &[WINDOW_MAIN, window_settings()],
            &[window_settings()],
            &waker,
            |ctrl| app.on_update(ctrl),
        );
        assert!(!app.settings_window.open_pending);
        assert!(app.settings_state.open);
        assert_eq!(turn2.shown, vec![window_settings()]);
        assert_eq!(turn2.focused, vec![window_settings()]);
        assert_eq!(
            wakes.load(Ordering::SeqCst),
            0,
            "Turn 2 must not re-wake once pending open is cleared"
        );

        // File-dialog open variant shows Settings unfocused instead of stealing focus.
        let (mut app_fd, waker_fd, _) = headless_with_waker();
        app_fd.main_opened = true;
        app_fd.file_dialog_active = true;
        app_fd.defer_control(|this, ctrl| this.request_open_settings_window(ctrl));
        let _ = cpui::doctest::update_with(&[WINDOW_MAIN], &[], &waker_fd, |ctrl| {
            app_fd.on_update(ctrl);
        });
        let turn2_fd = cpui::doctest::update_with(
            &[WINDOW_MAIN, window_settings()],
            &[window_settings()],
            &waker_fd,
            |ctrl| app_fd.on_update(ctrl),
        );
        assert_eq!(turn2_fd.shown_unfocused, vec![window_settings()]);
        assert!(turn2_fd.focused.is_empty());
    }

    #[test]
    fn editor_opens_and_focuses_on_first_click_across_apply_turns() {
        let (mut app, waker, wakes) = headless_with_waker();
        app.main_opened = true;

        // Turn 1: trigger Editor open twice in the same update turn.
        app.defer_control(|this, ctrl| {
            this.request_open_editor_window(0, ctrl);
            this.request_open_editor_window(42, ctrl);
        });
        wakes.store(0, Ordering::SeqCst);
        let turn1 = cpui::doctest::update_with(&[WINDOW_MAIN], &[], &waker, |ctrl| {
            app.on_update(ctrl);
        });
        assert_eq!(
            turn1.opened,
            vec![window_editor()],
            "should queue open_window exactly once"
        );
        assert!(
            app.editor_state.open,
            "post-loop ensure_child_windows_decorated must preserve editor_state.open while pending"
        );
        assert!(app.editor_window.open_pending);
        assert!(
            wakes.load(Ordering::SeqCst) >= 1,
            "on_update must wake Turn 2 when editor_window.open_pending is true"
        );

        // Turn 2: `Runner::apply` created `window_editor()` hidden.
        wakes.store(0, Ordering::SeqCst);
        let turn2 = cpui::doctest::update_with(
            &[WINDOW_MAIN, window_editor()],
            &[window_editor()],
            &waker,
            |ctrl| app.on_update(ctrl),
        );
        assert!(!app.editor_window.open_pending);
        assert!(app.editor_state.open);
        assert_eq!(turn2.shown, vec![window_editor()]);
        assert_eq!(turn2.focused, vec![window_editor()]);
        assert_eq!(wakes.load(Ordering::SeqCst), 0);
    }

    #[test]
    fn child_window_open_failure_and_close_clear_pending_without_spin() {
        let (mut app, waker, wakes) = headless_with_waker();
        app.main_opened = true;

        // Turn 1: request both Settings and Editor.
        app.defer_control(|this, ctrl| {
            this.request_open_settings_window(ctrl);
            this.request_open_editor_window(0, ctrl);
        });
        let _ = cpui::doctest::update_with(&[WINDOW_MAIN], &[], &waker, |ctrl| {
            app.on_update(ctrl);
        });
        assert!(app.settings_window.open_pending && app.settings_state.open);
        assert!(app.editor_window.open_pending && app.editor_state.open);

        // Turn 2: simulate `open_window` failing so neither window exists after `Runner::apply`.
        wakes.store(0, Ordering::SeqCst);
        let turn2 = cpui::doctest::update_with(&[WINDOW_MAIN], &[], &waker, |ctrl| {
            app.on_update(ctrl);
        });
        assert!(!app.settings_window.open_pending);
        assert!(!app.settings_state.open);
        assert!(!app.editor_window.open_pending);
        assert!(!app.editor_state.open);
        assert!(turn2.shown.is_empty());
        assert_eq!(
            wakes.load(Ordering::SeqCst),
            0,
            "failed child window creation must not spin"
        );

        // Closing while pending clears `open_pending`.
        app.settings_window.open_pending = true;
        app.settings_state.open = true;
        app.editor_window.open_pending = true;
        app.editor_state.open = true;
        let _ = cpui::doctest::update_with(&[WINDOW_MAIN], &[], &waker, |ctrl| {
            app.close_settings(ctrl);
            app.close_editor(ctrl);
        });
        assert!(!app.settings_window.open_pending && !app.settings_state.open);
        assert!(!app.editor_window.open_pending && !app.editor_state.open);
    }

    #[test]
    fn post_show_sync_does_not_steal_focus_while_child_open_or_pending() {
        let (mut app, _, _) = headless_with_waker();
        assert!(app.should_focus_main_on_post_show());

        app.settings_state.open = true;
        assert!(!app.should_focus_main_on_post_show());
        app.settings_state.open = false;

        app.editor_state.open = true;
        assert!(!app.should_focus_main_on_post_show());
        app.editor_state.open = false;

        app.settings_window.open_pending = true;
        assert!(!app.should_focus_main_on_post_show());
        app.settings_window.open_pending = false;

        app.editor_window.open_pending = true;
        assert!(!app.should_focus_main_on_post_show());
        app.editor_window.open_pending = false;

        assert!(app.should_focus_main_on_post_show());
    }

    #[test]
    fn should_reposition_on_summon_matches_v022_contract() {
        for source in [
            ShowSource::Hotkey,
            ShowSource::MiddleClick,
            ShowSource::DesktopDoubleClick,
            ShowSource::TaskbarDoubleClick,
        ] {
            assert!(!should_reposition_on_summon(
                source,
                Settings::SUMMON_POSITION_REMEMBER,
                false,
                false,
                false
            ));
            for pos in [
                Settings::SUMMON_POSITION_CURSOR_SCREEN,
                Settings::SUMMON_POSITION_AT_CURSOR,
            ] {
                assert!(should_reposition_on_summon(
                    source, pos, false, false, false
                ));
                assert!(!should_reposition_on_summon(
                    source, pos, true, false, false
                ));
                assert!(!should_reposition_on_summon(
                    source, pos, false, true, false
                ));
                assert!(!should_reposition_on_summon(
                    source, pos, false, false, true
                ));
            }
        }
        for source in [
            ShowSource::Startup,
            ShowSource::Tray,
            ShowSource::EdgeHover,
            ShowSource::Restore,
            ShowSource::Settings,
            ShowSource::Editor,
            ShowSource::SecondaryInstance,
        ] {
            assert!(!should_reposition_on_summon(
                source,
                Settings::SUMMON_POSITION_CURSOR_SCREEN,
                false,
                false,
                false
            ));
            assert!(!should_reposition_on_summon(
                source,
                Settings::SUMMON_POSITION_AT_CURSOR,
                false,
                false,
                false
            ));
        }
    }

    #[test]
    fn reconcile_settings_clears_dock_when_switching_to_center_or_cursor() {
        for next_pos in [
            Settings::SUMMON_POSITION_CURSOR_SCREEN,
            Settings::SUMMON_POSITION_AT_CURSOR,
        ] {
            let (mut app, waker, _) = headless_with_waker();
            let rect = Rect {
                x: 1520,
                y: 200,
                width: 400,
                height: 540,
            };
            let work = Rect {
                x: 0,
                y: 0,
                width: 1920,
                height: 1040,
            };
            let anchor = DockAnchor::new(Edge::Right, rect, work, 1.0, "DISPLAY1".into());
            app.saved_window.edge = Some(Edge::Right as u8);
            app.phase.dock_at(anchor, true, false);
            app.main_view.dock_edge = Some(Edge::Right);
            app.settings.summon_position = Some(Settings::SUMMON_POSITION_REMEMBER);

            let previous = app.settings.clone();
            app.settings.summon_position = Some(next_pos);
            let _ = cpui::doctest::update_with(&[WINDOW_MAIN], &[], &waker, |ctrl| {
                app.reconcile_settings(&previous, ctrl);
            });

            assert_eq!(app.phase.dock_anchor(), None);
            assert_eq!(app.phase.persisted_edge(), None);
            assert_eq!(app.saved_window.edge, None);
            assert_eq!(app.main_view.dock_edge, None);
        }
    }

    #[test]
    fn reconcile_settings_keeps_corner_dock_when_keep_dock_on_summon_enabled() {
        for next_pos in [
            Settings::SUMMON_POSITION_CURSOR_SCREEN,
            Settings::SUMMON_POSITION_AT_CURSOR,
        ] {
            let (mut app, waker, _) = headless_with_waker();
            let rect = Rect {
                x: 0,
                y: 0,
                width: 400,
                height: 540,
            };
            let work = Rect {
                x: 0,
                y: 0,
                width: 1920,
                height: 1040,
            };
            let anchor = DockAnchor::new(Edge::TopLeft, rect, work, 1.0, "DISPLAY1".into());
            app.saved_window.edge = Some(Edge::TopLeft as u8);
            app.saved_window.x = anchor.visible.x;
            app.saved_window.y = anchor.visible.y;
            app.saved_window.width = anchor.visible.width as f32;
            app.saved_window.height = anchor.visible.height as f32;
            app.saved_window.monitor = "DISPLAY1".into();
            app.phase.dock_at(anchor.clone(), true, false);
            app.main_view.dock_edge = Some(Edge::TopLeft);
            app.settings.keep_dock_on_summon = true;
            app.settings.edge_hide = true;
            app.settings.summon_position = Some(Settings::SUMMON_POSITION_REMEMBER);

            let previous = app.settings.clone();
            app.settings.summon_position = Some(next_pos);
            let _ = cpui::doctest::update_with(&[WINDOW_MAIN], &[], &waker, |ctrl| {
                app.reconcile_settings(&previous, ctrl);
            });

            assert_eq!(app.phase.dock_anchor(), Some(&anchor));
            assert_eq!(app.saved_window.edge, Some(Edge::TopLeft as u8));
            assert_eq!(app.main_view.dock_edge, Some(Edge::TopLeft));

            // Disabling keep_dock_on_summon while summon position is non-remember detaches cleanly.
            let previous = app.settings.clone();
            app.settings.keep_dock_on_summon = false;
            let _ = cpui::doctest::update_with(&[WINDOW_MAIN], &[], &waker, |ctrl| {
                app.reconcile_settings(&previous, ctrl);
            });
            assert_eq!(app.saved_window.edge, None);
        }
    }

    #[test]
    fn can_return_to_dock_on_hide_respects_all_guards() {
        assert!(can_return_to_dock_on_hide(
            true, true, false, true, true, false
        ));
        for flag_off in 0..6 {
            let mut args = [true, true, false, true, true, false];
            args[flag_off] = !args[flag_off];
            assert!(
                !can_return_to_dock_on_hide(args[0], args[1], args[2], args[3], args[4], args[5]),
                "guard index {flag_off} must block return-to-dock"
            );
        }
    }

    #[test]
    fn can_toggle_summon_off_respects_interacting_states() {
        assert!(can_toggle_summon_off(
            ShowSource::Hotkey,
            true,
            false,
            0.0,
            false,
            true,
            true,
            false,
            false,
            false,
            false,
            false,
            false,
            false,
            false,
            false
        ));
        assert!(can_toggle_summon_off(
            ShowSource::Hotkey,
            true,
            false,
            0.0,
            false,
            true,
            true,
            false,
            false,
            false,
            false,
            false,
            false,
            true,
            false,
            false
        ));
        assert!(!can_toggle_summon_off(
            ShowSource::MiddleClick,
            true,
            false,
            0.0,
            false,
            true,
            true,
            false,
            false,
            false,
            false,
            false,
            false,
            true,
            false,
            false
        ));
        assert!(!can_toggle_summon_off(
            ShowSource::Hotkey,
            true,
            false,
            0.0,
            false,
            true,
            true,
            false,
            false,
            false,
            false,
            false,
            false,
            false,
            true,
            false
        ));
        assert!(!can_toggle_summon_off(
            ShowSource::Hotkey,
            true,
            false,
            0.0,
            false,
            true,
            true,
            false,
            false,
            false,
            false,
            false,
            false,
            false,
            false,
            true
        ));
    }

    #[test]
    fn post_hide_cleanup_defers_only_while_native_window_is_visible() {
        assert!(should_defer_post_hide_cleanup(true));
        assert!(!should_defer_post_hide_cleanup(false));
    }

    #[test]
    fn hide_all_clears_search_and_respects_policy_gate_with_summon_return_anchor() {
        let (mut app, waker, _) = headless_with_waker();
        let rect = Rect {
            x: 0,
            y: 0,
            width: 400,
            height: 540,
        };
        let work = Rect {
            x: 0,
            y: 0,
            width: 1920,
            height: 1040,
        };
        let anchor = DockAnchor::new(Edge::Left, rect, work, 1.0, "DISPLAY1".into());
        app.settings.keep_dock_on_summon = true;
        app.settings.edge_hide = true;
        app.position_restored = true;
        app.summon_return_anchor = Some(anchor.clone());
        app.main_view.search_open = true;
        app.main_view.search_query = "note".into();
        app.main_view.selected_id = 7;
        app.main_view.keyboard_focus = true;
        app.phase.float_window();

        // While protection blocks ShowSource::Restore, hide_all must NOT call restore_dock_collapsed.
        app.policy
            .update(Protection::Fullscreen, Instant::now(), false);
        let _ = cpui::doctest::update_with(&[WINDOW_MAIN], &[], &waker, |ctrl| {
            app.hide_all(ctrl);
        });
        assert!(!app.main_view.search_open);
        assert_eq!(app.main_view.selected_id, 0);
        assert!(!app.main_view.keyboard_focus);
        assert_eq!(app.phase.persisted_edge(), Some(Edge::Left));
        assert!(matches!(app.phase, MainWindowPhase::Hidden { .. }));
    }

    #[test]
    fn hide_for_focus_release_hides_window_and_preserves_return_anchor() {
        let (mut app, waker, _) = headless_with_waker();
        let rect = Rect {
            x: 0,
            y: 0,
            width: 400,
            height: 540,
        };
        let work = Rect {
            x: 0,
            y: 0,
            width: 1920,
            height: 1040,
        };
        let anchor = DockAnchor::new(Edge::Right, rect, work, 1.0, "DISPLAY1".into());
        app.settings.keep_dock_on_summon = true;
        app.settings.edge_hide = true;
        app.position_restored = true;
        app.summon_return_anchor = Some(anchor.clone());
        app.main_view.search_open = true;
        app.phase.float_window();

        let _ = cpui::doctest::update_with(&[WINDOW_MAIN], &[], &waker, |ctrl| {
            app.hide_for_focus_release(ctrl);
        });
        assert!(matches!(app.phase, MainWindowPhase::Hidden { .. }));
        assert_eq!(app.restore_dock_after_launch, Some(anchor));
        assert!(!app.main_view.search_open);
    }

    #[test]
    fn manual_undock_clears_summon_return_anchor() {
        let (mut app, waker, _) = headless_with_waker();
        let rect = Rect {
            x: 500,
            y: 250,
            width: 400,
            height: 540,
        };
        let work = Rect {
            x: 0,
            y: 0,
            width: 1920,
            height: 1040,
        };
        let anchor = DockAnchor::new(
            Edge::TopRight,
            Rect {
                x: 1520,
                y: 0,
                width: 400,
                height: 540,
            },
            work,
            1.0,
            "DISPLAY1".into(),
        );
        app.settings.keep_dock_on_summon = true;
        app.settings.edge_hide = true;
        app.position_restored = true;
        app.summon_return_anchor = Some(anchor);
        app.phase.float_window();

        let _ = cpui::doctest::update_with(&[WINDOW_MAIN], &[], &waker, |ctrl| {
            app.finish_launcher_drag_release(
                0,
                Some((rect, work)),
                (700, 300),
                Instant::now(),
                ctrl,
            );
        });
        assert_eq!(app.summon_return_anchor, None);
    }
}
