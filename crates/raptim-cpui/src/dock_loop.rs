//! Complete M2 Windows shell lifecycle, docking state machine, protection policy enforcement,
//! scaling/zoom orchestration, native Fluent menus, external OLE drops, and background workers.

use crate::shell::{self, WINDOW_MAIN, window_editor, window_settings};
use crate::state::{
    AppEvent, CpuiApp, DialogKind, EDITOR_MIN_LOGICAL, EventSink, MAIN_DEFAULT_LOGICAL,
    MAIN_MIN_LOGICAL, SETTINGS_MIN_LOGICAL, UiCommand,
};
use cpui::AppControl;
use raptim_core::{
    diagnostics,
    docking::{self, CollapsedAppearance, DockAnchor, Edge, Motion},
    i18n,
    icons::{self, IconKey},
    importing::{self, ExternalDrop, ScannedFolder},
    launch::Failure,
    menus::{self, MenuContext, MenuDestination, MenuEntry, MenuNode, Region},
    model::{Collection, Entry, Error, Result, Settings, Target, step_ui_scale_percent},
    paths,
    platform::{
        self, MouseHookConfig, NativeSignal, NativeWindow, SummonTrigger, drop_target::DropEvent,
    },
    policy::{AutoHideGuard, Protection, ShowSource, decide},
    session::{self, DragState, MainWindowPhase, SearchScope, WindowState},
    storage::{PreparedRestore, Store},
    windowing::{self, Rect, ScaleMode},
};
use std::{
    collections::{HashMap, HashSet},
    path::PathBuf,
    sync::{Arc, atomic::Ordering},
    time::{Duration, Instant},
};

/// Cursor distance from the reveal hotzone beyond which the collapsed poll drops to half rate.
const APPROACH_MARGIN_PX: i32 = 96;
const POLL_INTERVAL: Duration = Duration::from_millis(500);
const EVAL_COOLDOWN: Duration = Duration::from_millis(120);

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
    inline_kind: i32,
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
        && inline_kind == 0
        && (!search_open
            || trigger_for_source(source).is_some_and(SummonTrigger::dismisses_search_on_toggle))
        && !batch_mode
        && !more_open
}

fn movement(ids: &[i64], id: i64) -> (bool, bool) {
    match ids.iter().position(|other| *other == id) {
        Some(index) => (index > 0, index + 1 < ids.len()),
        None => (false, false),
    }
}

fn flush_icon_batch(
    writer: &mut Option<Store>,
    db_path: &std::path::Path,
    sink: &EventSink,
    epoch: u64,
    epoch_atomic: &std::sync::atomic::AtomicU64,
    batch: &mut Vec<(i64, Target, Vec<u8>)>,
) -> bool {
    if batch.is_empty() {
        return epoch_atomic.load(Ordering::Acquire) == epoch;
    }
    if epoch_atomic.load(Ordering::Acquire) != epoch {
        batch.clear();
        return false;
    }
    if writer.is_none()
        && let Ok(store) = Store::open_background_writer(db_path)
    {
        *writer = Some(store);
    }
    let mut icons = Vec::new();
    if let Some(store) = writer.as_mut() {
        match store.save_icons_batch_checked(batch) {
            Ok(updated_ids) => {
                if !updated_ids.is_empty() {
                    let updated: HashSet<i64> = updated_ids.into_iter().collect();
                    icons = std::mem::take(batch)
                        .into_iter()
                        .filter_map(|(id, target, icon)| {
                            updated
                                .contains(&id)
                                .then(|| (id, target.duplicate_key(), icon))
                        })
                        .collect();
                } else {
                    batch.clear();
                }
            }
            Err(_) => {
                *writer = None;
                batch.clear();
            }
        }
    } else {
        batch.clear();
    }
    if epoch_atomic.load(Ordering::Acquire) != epoch {
        return false;
    }
    if !icons.is_empty() {
        sink.send(AppEvent::BatchIconsReady { epoch, icons });
    }
    true
}

/// Cycles through subcategories of `group_id` only, wrapping inside that group and
/// never switching the active top-level group. Returns `None` when the group has
/// fewer than two subcategories.
fn step_category_in_group(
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
    pub fn post_apply(&mut self, event: AppEvent) {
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
        if self.settings_hwnd_initialized {
            shell::set_recording_shortcut(
                self.settings_hwnd(app),
                self.settings_state.recording_hotkey || self.settings_state.recording_pin_shortcut,
            );
        }
        if self.editor_hwnd_initialized {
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

        if !self.next_turn_events.is_empty()
            || (!self.pending_main_ready.is_empty() && self.main_opened)
            || self.settings_open_pending
            || self.editor_open_pending
        {
            self.events.wake_now();
        }
        self.sync_wake_deadline(app);
    }

    fn ensure_child_windows_decorated(&mut self, app: &mut AppControl<'_>, after_apply: bool) {
        let main_hwnd = self.main_hwnd(app);
        let settings_win = window_settings();
        if app.windows().contains(&settings_win) {
            let was_pending = std::mem::take(&mut self.settings_open_pending);
            let hwnd = self.settings_hwnd(app);
            if !self.settings_hwnd_initialized {
                if hwnd != 0 {
                    self.settings_hwnd_initialized = true;
                    shell::decorate(hwnd);
                    shell::install_shell_subclass(hwnd, false, self.events.clone());
                    if main_hwnd != 0 {
                        shell::set_owner(hwnd, main_hwnd);
                        shell::center_child(hwnd, main_hwnd);
                    }
                    let os_scale = shell::os_scale_factor(hwnd);
                    let work = platform::geometry(hwnd).map(|(_, w)| w);
                    let eff = shell::effective_scale_for(
                        os_scale,
                        self.settings.ui_scale_percent,
                        work,
                        ScaleMode::Damped,
                    );
                    self.settings_target_zoom = (eff / os_scale.max(0.5)).clamp(0.5, 3.0);
                    let (min_w, min_h) = windowing::scaled_min_physical_size(
                        SETTINGS_MIN_LOGICAL.0,
                        SETTINGS_MIN_LOGICAL.1,
                        eff,
                        work,
                    );
                    shell::set_min_physical_size(hwnd, min_w, min_h);
                    shell::topmost(hwnd, self.child_topmost(app));
                    shell::apply_native_dark_mode(hwnd, self.settings.theme_mode);
                }
                if (self.settings_hwnd_initialized || was_pending)
                    && self.settings_state.open
                    && self.is_main_visible(app)
                    && self.policy.protection() == Protection::Normal
                {
                    if self.file_dialog_open() {
                        app.show_window_unfocused(settings_win);
                    } else {
                        app.show_window(settings_win);
                        app.focus_window(settings_win);
                    }
                }
            }
        } else if after_apply || !self.settings_open_pending {
            self.settings_open_pending = false;
            self.settings_hwnd_initialized = false;
            self.settings_state.open = false;
        }

        let editor_win = window_editor();
        if app.windows().contains(&editor_win) {
            let was_pending = std::mem::take(&mut self.editor_open_pending);
            let hwnd = self.editor_hwnd(app);
            if !self.editor_hwnd_initialized {
                if hwnd != 0 {
                    self.editor_hwnd_initialized = true;
                    shell::decorate(hwnd);
                    shell::install_shell_subclass(hwnd, false, self.events.clone());
                    if main_hwnd != 0 {
                        shell::set_owner(hwnd, main_hwnd);
                        shell::center_child(hwnd, main_hwnd);
                    }
                    let os_scale = shell::os_scale_factor(hwnd);
                    let work = platform::geometry(hwnd).map(|(_, w)| w);
                    let eff = shell::effective_scale_for(
                        os_scale,
                        self.settings.ui_scale_percent,
                        work,
                        ScaleMode::Full,
                    );
                    let (min_w, min_h) = windowing::scaled_min_physical_size(
                        EDITOR_MIN_LOGICAL.0,
                        EDITOR_MIN_LOGICAL.1,
                        eff,
                        work,
                    );
                    shell::set_min_physical_size(hwnd, min_w, min_h);
                    shell::topmost(hwnd, self.child_topmost(app));
                    shell::apply_native_dark_mode(hwnd, self.settings.theme_mode);
                    self.install_editor_drop(app);
                }
                if (self.editor_hwnd_initialized || was_pending)
                    && self.editor_state.open
                    && self.is_main_visible(app)
                    && self.policy.protection() == Protection::Normal
                {
                    if self.file_dialog_open() {
                        app.show_window_unfocused(editor_win);
                    } else {
                        app.show_window(editor_win);
                        app.focus_window(editor_win);
                    }
                }
            }
        } else if after_apply || !self.editor_open_pending {
            self.editor_drop = None;
            self.editor_open_pending = false;
            self.editor_hwnd_initialized = false;
            self.editor_state.open = false;
        }
    }

    pub(crate) fn should_focus_main_on_post_show(&self) -> bool {
        !self.settings_state.open
            && !self.editor_state.open
            && !self.settings_open_pending
            && !self.editor_open_pending
    }

    fn sync_all_min_physical_sizes(&self, app: &AppControl<'_>) {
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
        let settings_hwnd = self.settings_hwnd(app);
        if settings_hwnd != 0 {
            let os_scale = shell::os_scale_factor(settings_hwnd);
            let work = platform::geometry(settings_hwnd).map(|(_, w)| w);
            let eff = shell::effective_scale_for(
                os_scale,
                self.settings.ui_scale_percent,
                work,
                ScaleMode::Damped,
            );
            let (min_w, min_h) = windowing::scaled_min_physical_size(
                SETTINGS_MIN_LOGICAL.0,
                SETTINGS_MIN_LOGICAL.1,
                eff,
                work,
            );
            shell::set_min_physical_size(settings_hwnd, min_w, min_h);
        }
        let editor_hwnd = self.editor_hwnd(app);
        if editor_hwnd != 0 {
            let os_scale = shell::os_scale_factor(editor_hwnd);
            let work = platform::geometry(editor_hwnd).map(|(_, w)| w);
            let eff = shell::effective_scale_for(
                os_scale,
                self.settings.ui_scale_percent,
                work,
                ScaleMode::Full,
            );
            let (min_w, min_h) = windowing::scaled_min_physical_size(
                EDITOR_MIN_LOGICAL.0,
                EDITOR_MIN_LOGICAL.1,
                eff,
                work,
            );
            shell::set_min_physical_size(editor_hwnd, min_w, min_h);
        }
    }

    pub fn handle_event(&mut self, event: AppEvent, app: &mut AppControl<'_>) {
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
            AppEvent::FileSelected { kind, value } => {
                self.file_dialog_kind = None;
                self.restore_topmost_after_dialog(app);
                self.focus_hide.reset();
                self.edge_since = Instant::now();
                if let Err(e) = self.handle_file_selected(kind, value, app) {
                    self.status(e);
                }
                self.evaluate(app);
                self.schedule_interaction(app);
                self.sync_poll_timer(app);
            }
            AppEvent::FilesPicked(paths) => {
                self.file_dialog_kind = None;
                self.restore_topmost_after_dialog(app);
                self.focus_hide.reset();
                self.edge_since = Instant::now();
                if !paths.is_empty()
                    && let Err(e) = self.queue_files(paths, self.dialog_collection, app)
                {
                    self.status(e);
                }
                self.evaluate(app);
                self.schedule_interaction(app);
                self.sync_poll_timer(app);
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
            AppEvent::BackupFinished(result) => {
                self.settings_state.status = match result {
                    Ok(()) => i18n::t("已备份", "Backup saved").into(),
                    Err(error) => error,
                };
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
                        self.main_view.relocate_notice =
                            Some((failure.entry, failure.message, failure.relocatable));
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
            AppEvent::UpdateCheckReady { generation, status } => {
                let _ = (generation, status);
                self.settings_state.checking_update = false;
            }
            AppEvent::Callback(cb) => {
                cb(self);
            }
        }
    }

    pub fn handle_ui_command(&mut self, cmd: UiCommand, app: &mut AppControl<'_>) {
        match cmd {
            UiCommand::SelectGroup(id) => {
                self.group = id;
                self.collection = self
                    .browsing
                    .group_categories
                    .get(&id)
                    .copied()
                    .unwrap_or(id);
                if !self.main_view.batch_mode {
                    self.browsing.clear_selection();
                }
                self.rebuild_navigation();
                self.update_visible_icons(app);
                self.sync_visible_linked_categories(false);
            }
            UiCommand::SelectCategory(id) => {
                self.collection = self.category_for(id);
                self.browsing
                    .group_categories
                    .insert(self.group, self.collection);
                if !self.main_view.batch_mode {
                    self.browsing.clear_selection();
                }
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
            UiCommand::ToggleSearch => {
                if self.main_view.search_open {
                    self.dismiss_search_state(app);
                } else {
                    if !self.main_view.batch_mode {
                        self.browsing.clear_selection();
                    }
                    self.main_view.search_open = true;
                    self.main_view.search_from_typing = false;
                    self.main_view.focus_search_next = true;
                    self.refresh_search_results();
                    self.update_visible_icons(app);
                }
            }
            UiCommand::CloseSearch => {
                self.dismiss_search_state(app);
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
            UiCommand::OpenNativeMenu { kind, id } => {
                self.open_native_menu(kind, id, app);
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
            UiCommand::SaveEditor => {
                self.save_editor_basic(app);
            }
            UiCommand::OpenSettings(page) => {
                self.open_settings(page, app);
            }
            UiCommand::CloseSettings => {
                self.close_settings(app);
            }
            UiCommand::SaveSettings(next) => {
                let previous = self.settings.clone();
                match self.store.save_settings(&next) {
                    Ok(()) => {
                        let mut resolved = *next;
                        paths::resolve_protected_apps(&mut resolved, &self.data_dir);
                        self.settings = resolved;
                        self.reconcile_settings(&previous, app);
                    }
                    Err(e) => {
                        self.settings_state.status = e.to_string();
                        self.status(e);
                    }
                }
            }
            UiCommand::StepUiScale(delta) => {
                self.step_ui_scale(delta, app);
            }
            UiCommand::SetViewMode(mode) => {
                self.apply_view_mode(mode, app);
            }
            UiCommand::ToggleWaterfallFold(category_id) => {
                if !self.browsing.collapsed.remove(&category_id) {
                    self.browsing.collapsed.insert(category_id);
                }
                self.update_visible_icons(app);
            }
            UiCommand::StartAddFiles(cat) => {
                self.dialog_in(DialogKind::AddFiles, cat, app);
            }
            UiCommand::OpenDiscover => {
                let requested = if self.tools_state.discover_collection != 0 {
                    self.tools_state.discover_collection
                } else {
                    self.collection
                };
                crate::views::tools_view::close_all_and_cleanup(self);
                let Some(target) =
                    resolve_discover_target_category(requested, &self.collections, &self.settings)
                else {
                    self.status(i18n::t(
                        "所有子分类均已关联文件夹，请先新建普通子分类",
                        "All subcategories are linked to folders; create a regular category first",
                    ));
                    return;
                };
                self.tools_state.discover_open = true;
                self.tools_state.discover_loading = true;
                self.tools_state.discover_collection = target;
                self.tools_state.discover_focus_filter = true;
                self.tools_state.discover_generation =
                    self.tools_state.discover_generation.wrapping_add(1);
                self.tools_state.discover_init_gen = self.tools_state.discover_generation;
                self.tools_state.discover_filtered_gen = 0;
                let generation = self.tools_state.discover_generation;
                let sink = self.events.clone();
                std::thread::spawn(move || {
                    let apps = platform::discover_installed_entries();
                    sink.send(AppEvent::DiscoveredAppsReady {
                        generation,
                        collection_id: target,
                        apps,
                    });
                });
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
            UiCommand::ConfirmDeleteEntry(id, name) => {
                self.main_view.confirm_delete = Some((id, name));
            }
            UiCommand::CancelDeleteEntry => {
                self.main_view.confirm_delete = None;
            }
            UiCommand::RemoveEntry(id) => {
                self.main_view.confirm_delete = None;
                if self.editor_state.open && self.editor_state.editing_id == id {
                    self.status(i18n::t(
                        "请先关闭此项目的编辑窗口",
                        "Close the editor window for this item first",
                    ));
                    return;
                }
                if let Err(e) = self.store.remove_with_undo(&[id]) {
                    self.status(e);
                } else {
                    self.report_refresh(app);
                }
            }
            UiCommand::ConfirmDestructiveAction => {
                if let Some((id, _)) = self.main_view.confirm_action.take() {
                    self.launch_entry(id, false, true, app);
                }
            }
            UiCommand::CancelDestructiveAction => {
                self.main_view.confirm_action = None;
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
                std::thread::spawn(move || {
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
            UiCommand::RequestQuit => {
                self.request_quit(app);
            }
            UiCommand::DismissStatus => {
                self.main_view.status.clear();
                self.main_view.relocate_notice = None;
            }
            UiCommand::NavigateGrid(_) => {}
            UiCommand::StepGroup(step) => {
                self.step_group(step, app);
            }
            UiCommand::StepCategory(step) => {
                self.step_category(step, app);
            }
            UiCommand::ItemAction { id, action } => {
                self.handle_item_action(id, action, app);
            }
            UiCommand::CollectionAction { id, action, target } => {
                self.handle_collection_action(id, action, target, app);
            }
            UiCommand::LinkedFolderAction {
                category_id,
                action,
            } => {
                self.handle_linked_folder_action(category_id, action, app);
            }
            UiCommand::CommitInlineName => {
                self.finish_inline(app);
            }
            UiCommand::CancelInlineName => {
                self.main_view.inline_kind = 0;
                self.main_view.inline_error.clear();
            }
            UiCommand::CloseToolsOverlay => {
                if !self.is_data_import_busy() && !self.file_dialog_open() {
                    crate::views::tools_view::close_all_and_cleanup(self);
                }
            }
            UiCommand::CollapseOrHideOnEscape => {
                if self.tools_state.any_open() {
                    if !self.tools_state.import_open
                        || (!self.is_data_import_busy() && !self.file_dialog_open())
                    {
                        crate::views::tools_view::close_all_and_cleanup(self);
                    }
                } else if self.main_view.confirm_delete.is_some() {
                    self.main_view.confirm_delete = None;
                } else if self.main_view.confirm_action.is_some() {
                    self.main_view.confirm_action = None;
                } else if self.main_view.relocate_notice.is_some() {
                    self.main_view.relocate_notice = None;
                } else if self.main_view.inline_kind != 0 {
                    self.main_view.inline_kind = 0;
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

    #[allow(dead_code)]
    pub fn set_file_dialog_open(&mut self, open: bool, app: &mut AppControl<'_>) {
        self.custom_file_dialog_open = open;
        if open {
            self.user_summon_edge(app);
            self.apply_main_topmost(false, app);
        } else {
            self.focus_hide.reset();
            self.edge_since = Instant::now();
            self.restore_topmost_after_dialog(app);
            self.evaluate(app);
            self.schedule_interaction(app);
            self.sync_poll_timer(app);
        }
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

    pub fn auto_hide_guard(&self, app: &AppControl<'_>) -> AutoHideGuard {
        let hwnd = self.main_hwnd(app);
        AutoHideGuard {
            editor: self.is_editor_visible(app) || self.editor_open_pending,
            settings: self.is_settings_visible(app) || self.settings_open_pending,
            name: self.main_view.inline_kind != 0,
            file_dialog: self.file_dialog_open(),
            pinned: self.main_view.pinned,
            modal: self.main_view.modal_open() || self.tools_state.any_open(),
            search_open: self.main_view.search_open,
            batch_mode: self.main_view.batch_mode,
            drop_hover: self.main_view.drop_hover && !self.phase.is_collapsed(),
            dragging_or_sizing: self.drag.is_engaged() || platform::is_sizing(hwnd),
            popup: self.main_view.more_open,
        }
    }

    pub fn dock_overhang_for(&self, edge: Edge) -> i32 {
        match self.dock_overhang {
            Some((applied, pad)) if applied == edge => pad,
            _ => 0,
        }
    }

    pub fn main_resize_mask(&self) -> u8 {
        docking::allowed_resize_edges(
            self.phase.dock_edge(),
            self.phase.is_collapsed(),
            self.edge_motion.is_some(),
        )
    }

    pub fn sync_main_resize_edges(&self, app: &AppControl<'_>) {
        let hwnd = self.main_hwnd(app);
        if hwnd != 0 {
            shell::set_resize_edges(hwnd, self.main_resize_mask());
        }
    }

    pub fn edge_strip_px(&self) -> i32 {
        if self.settings.edge_strip_visible {
            self.settings.edge_strip_width_px as i32
        } else {
            0
        }
    }

    pub fn sync_edge_ui(&mut self, app: &AppControl<'_>) {
        let scale = self.main_effective_scale.max(0.5);
        self.main_view.edge_progress = self.edge_progress;
        self.main_view.edge_strip_dip = self.edge_strip_px() as f32 / scale;
        self.main_view.edge_moving = self.edge_motion.is_some();
        let hwnd = self.main_hwnd(app);
        if hwnd != 0 {
            let dock_target = self
                .phase
                .dock_anchor()
                .map(|a| (a.monitor.as_str(), a.visible));
            shell::set_dock_state_flags(
                hwnd,
                self.phase.is_collapsed() || self.edge_progress > 0.01,
                self.edge_motion.is_some(),
                dock_target,
            );
        }
    }

    pub fn sync_zoom_targets(&mut self, app: &AppControl<'_>) {
        let hwnd = self.main_hwnd(app);
        let os_scale = self
            .phase
            .dock_anchor()
            .map(|a| a.os_scale)
            .unwrap_or_else(|| {
                if hwnd != 0 {
                    shell::os_scale_factor(hwnd)
                } else {
                    1.0
                }
            });
        let work = self
            .phase
            .dock_anchor()
            .map(|a| a.work)
            .or_else(|| platform::geometry(hwnd).map(|(_, w)| w));
        let eff = shell::effective_scale_for(
            os_scale,
            self.settings.ui_scale_percent,
            work,
            ScaleMode::Full,
        );
        self.main_effective_scale = eff;
        self.main_target_zoom = shell::window_zoom_for(
            os_scale,
            self.settings.ui_scale_percent,
            work,
            ScaleMode::Full,
        );
        let settings_hwnd = self.settings_hwnd(app);
        let settings_os = if settings_hwnd != 0 {
            shell::os_scale_factor(settings_hwnd)
        } else {
            os_scale
        };
        let settings_work = platform::geometry(settings_hwnd).map(|(_, w)| w).or(work);
        self.settings_target_zoom = shell::window_zoom_for(
            settings_os,
            self.settings.ui_scale_percent,
            settings_work,
            ScaleMode::Damped,
        );
    }

    pub fn sync_dock_overhang(&mut self, app: &AppControl<'_>) {
        self.sync_dock_overhang_force(false, app);
    }

    pub fn sync_dock_overhang_force(&mut self, force: bool, app: &AppControl<'_>) {
        let hwnd = self.main_hwnd(app);
        let scale = self.main_effective_scale.max(0.5);
        let anchor = self.phase.dock_anchor().cloned();
        let wanted = if self.settings.effective_edge_hide() {
            anchor.as_ref().map(|a| (a.edge, a.overhang()))
        } else {
            None
        };
        let prev = self.dock_overhang;
        let size_matches = match (wanted, anchor.as_ref()) {
            (Some((edge, pad)), Some(a)) if edge == a.edge => {
                let expected = a.hwnd_rect(pad);
                platform::outer_size_of(hwnd)
                    .is_some_and(|(w, h)| w as i32 == expected.width && h as i32 == expected.height)
            }
            (None, _) => prev.is_none(),
            _ => false,
        };
        self.sync_main_resize_edges(app);
        if !force && wanted == prev && size_matches {
            return;
        }
        self.dock_overhang = wanted;
        let (pad_w, pad_h) = wanted.map_or((0, 0), |(edge, pad)| edge.pad_axes(pad as u32));
        let min_w = MAIN_MIN_LOGICAL.0 + pad_w as f32 / scale;
        let min_h = MAIN_MIN_LOGICAL.1 + pad_h as f32 / scale;
        let min_work = anchor
            .as_ref()
            .map(|a| a.work)
            .or_else(|| platform::geometry(hwnd).map(|(_, w)| w));
        let (min_px_w, min_px_h) =
            windowing::scaled_min_physical_size(min_w, min_h, scale, min_work);
        shell::set_min_physical_size(hwnd, min_px_w, min_px_h);
        self.main_view.dock_edge = wanted.map(|(edge, _)| edge);
        self.main_view.dock_overhang_dip = wanted.map_or(0.0, |(_, pad)| pad as f32 / scale);
        self.sync_edge_ui(app);

        if let Some((edge, pad)) = wanted
            && let Some(a) = anchor.as_ref()
            && a.edge == edge
        {
            let rect = a.hwnd_rect(pad);
            if self.phase.is_collapsed() || self.edge_motion.is_some() {
                shell::set_size_no_activate(hwnd, rect.width, rect.height);
            } else {
                shell::set_bounds(hwnd, rect);
                shell::move_clipped(hwnd, (rect.x, rect.y), a.work);
            }
            shell::request_redraw_hwnd(hwnd);
        } else if let Some((old_edge, old_pad)) = prev
            && let Some((actual, work)) = platform::geometry(hwnd)
        {
            let mut visible = docking::visible_rect_from_hwnd(old_edge, actual, old_pad);
            visible.x = visible
                .x
                .clamp(work.x, work.x + (work.width - visible.width).max(0));
            visible.y = visible
                .y
                .clamp(work.y, work.y + (work.height - visible.height).max(0));
            shell::set_bounds(hwnd, visible);
            shell::request_redraw_hwnd(hwnd);
        }
    }

    pub fn sync_edge_appearance(&mut self, app: &AppControl<'_>) {
        self.sync_edge_ui(app);
        let appearance = docking::collapsed_appearance(
            self.phase.dock_anchor().is_some() && self.settings.effective_edge_hide(),
            self.phase.is_collapsed(),
            self.edge_progress,
            self.edge_motion.is_some(),
            self.edge_strip_px(),
        );
        let hwnd = self.main_hwnd(app);
        if hwnd != 0 {
            shell::set_collapsed_appearance(hwnd, appearance);
        }
        self.sync_main_resize_edges(app);
    }

    pub fn apply_theme(&mut self, app: &AppControl<'_>) {
        let mode = self.settings.theme_mode;
        let main_hwnd = self.main_hwnd(app);
        if main_hwnd != 0 {
            shell::apply_native_dark_mode(main_hwnd, mode);
        }
        let settings_hwnd = self.settings_hwnd(app);
        if settings_hwnd != 0 {
            shell::apply_native_dark_mode(settings_hwnd, mode);
        }
        let editor_hwnd = self.editor_hwnd(app);
        if editor_hwnd != 0 {
            shell::apply_native_dark_mode(editor_hwnd, mode);
        }
        self.theme_sync_dirty = true;
    }

    pub fn apply_language(&mut self, app: &AppControl<'_>) {
        i18n::apply_language_mode(self.settings.language);
        self.locale_sync_dirty = true;
        self.refresh_search_results();
        self.update_visible_icons(app);
    }

    pub fn apply_ui_scale(&mut self, app: &AppControl<'_>) {
        windowing::set_ui_scale_percent(self.settings.ui_scale_percent);
        let hwnd = self.main_hwnd(app);
        if shell::forced_scale_factor().is_none()
            && platform::native_ready(hwnd)
            && let Some((actual_rect, live_work)) = self.main_geometry(app)
        {
            let old_sf = self.main_effective_scale.max(0.5);
            let anchor = self.phase.dock_anchor().cloned();
            let (work, os_sf) = anchor
                .as_ref()
                .map(|a| (a.work, a.os_scale))
                .unwrap_or_else(|| (live_work, shell::os_scale_factor(hwnd)));
            let new_sf = windowing::effective_scale_factor_for_work(
                os_sf,
                self.settings.ui_scale_percent,
                Some(work),
            );
            let vis_rect = anchor.as_ref().map_or(actual_rect, |a| a.visible);
            let base = windowing::reconcile_base_logical(
                self.main_base_logical,
                vis_rect,
                work,
                old_sf,
                MAIN_MIN_LOGICAL,
            );
            self.main_base_logical = Some(base);
            self.main_effective_scale = new_sf;
            self.main_target_zoom = (new_sf / os_sf.max(0.5)).clamp(0.5, 3.0);

            if (old_sf - new_sf).abs() > 0.001 {
                if let Some(old_anchor) = anchor {
                    let (new_w, new_h) =
                        windowing::scaled_physical_size(base.0, base.1, new_sf, work);
                    let next_anchor = old_anchor.with_visible(
                        Rect {
                            x: old_anchor.visible.x,
                            y: old_anchor.visible.y,
                            width: new_w as i32,
                            height: new_h as i32,
                        },
                        work,
                        os_sf,
                        None,
                    );
                    let collapsed = self.phase.is_collapsed();
                    let waiting = self.phase.is_waiting_hover_after_protection();
                    self.phase.dock_at(next_anchor.clone(), collapsed, waiting);
                    self.sync_dock_overhang_force(true, app);
                    let pad = self.dock_overhang_for(next_anchor.edge);
                    let rect = next_anchor.hwnd_rect(pad);
                    if collapsed {
                        shell::set_size_no_activate(hwnd, rect.width, rect.height);
                        let pos = next_anchor.hidden_position(self.edge_strip_px(), pad);
                        shell::move_clipped(hwnd, pos, next_anchor.work);
                    } else {
                        shell::set_bounds(hwnd, rect);
                        shell::move_clipped(hwnd, (rect.x, rect.y), next_anchor.work);
                    }
                    shell::request_redraw_hwnd(hwnd);
                } else {
                    let (new_w, new_h) =
                        windowing::scaled_physical_size(base.0, base.1, new_sf, work);
                    let (min_w, min_h) = windowing::scaled_min_physical_size(
                        MAIN_MIN_LOGICAL.0,
                        MAIN_MIN_LOGICAL.1,
                        new_sf,
                        Some(work),
                    );
                    shell::set_min_physical_size(hwnd, min_w, min_h);
                    let target =
                        windowing::recentered_rect(actual_rect, new_w as i32, new_h as i32, work);
                    shell::set_bounds(hwnd, target);
                    self.sync_edge_ui(app);
                    shell::request_redraw_hwnd(hwnd);
                }
                self.save_window(true, app);
            }
        }

        // Settings window uses the 0.80 damped scale curve via per-window `window_zoom`.
        let settings_hwnd = self.settings_hwnd(app);
        if settings_hwnd != 0
            && platform::native_ready(settings_hwnd)
            && let Some((rect, work)) = platform::geometry(settings_hwnd)
        {
            let os_sf = shell::os_scale_factor(settings_hwnd);
            let old_eff = (os_sf * self.settings_target_zoom).max(0.5);
            self.settings_base_logical = windowing::reconcile_base_logical(
                Some(self.settings_base_logical),
                rect,
                work,
                old_eff,
                SETTINGS_MIN_LOGICAL,
            );
            let new_eff = shell::effective_scale_for(
                os_sf,
                self.settings.ui_scale_percent,
                Some(work),
                ScaleMode::Damped,
            );
            self.settings_target_zoom = (new_eff / os_sf.max(0.5)).clamp(0.5, 3.0);
            let (new_w, new_h) = windowing::scaled_physical_size(
                self.settings_base_logical.0,
                self.settings_base_logical.1,
                new_eff,
                work,
            );
            let (min_w, min_h) = windowing::scaled_min_physical_size(
                SETTINGS_MIN_LOGICAL.0,
                SETTINGS_MIN_LOGICAL.1,
                new_eff,
                Some(work),
            );
            shell::set_min_physical_size(settings_hwnd, min_w, min_h);
            let target = windowing::recentered_rect(rect, new_w as i32, new_h as i32, work);
            shell::set_bounds(settings_hwnd, target);
            shell::request_redraw_hwnd(settings_hwnd);
        }

        // Editor window follows full user scale.
        let editor_hwnd = self.editor_hwnd(app);
        if editor_hwnd != 0
            && platform::native_ready(editor_hwnd)
            && let Some((rect, work)) = platform::geometry(editor_hwnd)
        {
            let os_sf = shell::os_scale_factor(editor_hwnd);
            let new_eff = shell::effective_scale_for(
                os_sf,
                self.settings.ui_scale_percent,
                Some(work),
                ScaleMode::Full,
            );
            let (new_w, new_h) = windowing::scaled_physical_size(
                self.editor_base_logical.0,
                self.editor_base_logical.1,
                new_eff,
                work,
            );
            let (min_w, min_h) = windowing::scaled_min_physical_size(
                EDITOR_MIN_LOGICAL.0,
                EDITOR_MIN_LOGICAL.1,
                new_eff,
                Some(work),
            );
            shell::set_min_physical_size(editor_hwnd, min_w, min_h);
            let target = windowing::recentered_rect(rect, new_w as i32, new_h as i32, work);
            shell::set_bounds(editor_hwnd, target);
            shell::request_redraw_hwnd(editor_hwnd);
        }

        self.sync_zoom_targets(app);
        self.update_visible_icons(app);
    }

    pub fn step_ui_scale(&mut self, delta: i32, app: &AppControl<'_>) {
        let next = step_ui_scale_percent(self.settings.ui_scale_percent, delta);
        let label = format!("{}{next}%", i18n::t("界面大小：", "UI size: "));
        if next == self.settings.ui_scale_percent {
            self.status(label);
            return;
        }
        let mut draft = self.settings.clone();
        draft.ui_scale_percent = next;
        match self.store.save_settings(&draft) {
            Ok(()) => {
                self.settings = draft;
                self.apply_ui_scale(app);
                self.status(label);
            }
            Err(e) => self.status(e),
        }
    }

    pub fn reveal_edge(&mut self, app: &AppControl<'_>) {
        if self.policy.protection() != Protection::Normal {
            return;
        }
        let displaced = self.phase.is_collapsed() || self.edge_progress > 0.0;
        self.edge_motion = None;
        self.edge_progress = 0.0;
        self.phase.set_collapsed(false);
        self.focus_hide.reset();
        let hwnd = self.main_hwnd(app);
        shell::set_opacity(hwnd, 1.0, self.is_main_visible(app));
        self.sync_edge_appearance(app);
        if displaced && let Some(anchor) = self.phase.dock_anchor().cloned() {
            let pad = self.dock_overhang_for(anchor.edge);
            let rect = anchor.hwnd_rect(pad);
            shell::decorate(hwnd);
            if pad > 0 {
                shell::move_clipped(hwnd, (rect.x, rect.y), anchor.work);
                shell::finish_edge_motion(hwnd);
            } else {
                shell::set_bounds(hwnd, rect);
            }
            shell::request_redraw_hwnd(hwnd);
            self.apply_theme(app);
            self.apply_main_topmost(self.wants_topmost(), app);
        }
    }

    pub fn user_summon_edge(&mut self, app: &AppControl<'_>) {
        self.phase.clear_waiting_hover();
        self.reveal_edge(app);
        self.edge_since = Instant::now();
    }

    pub fn collapse_docked_edge(&mut self, app: &mut AppControl<'_>) {
        self.dismiss_search_state(app);
        self.edge_hold.clear();
        self.dock_had_focus = false;
        self.animate_edge(true, app);
        self.edge_since = Instant::now();
        self.schedule_interaction(app);
    }

    pub fn hide_after_launch_action(&mut self, app: &mut AppControl<'_>) {
        self.dismiss_search_state(app);
        if self.phase.dock_anchor().is_some() && self.settings.effective_edge_hide() {
            self.collapse_docked_edge(app);
        } else {
            self.hide_all(app);
        }
    }

    pub fn reveal_hovered_edge(&mut self, app: &mut AppControl<'_>) {
        if !self.settings.edge_hover_reveal || !self.allowed(ShowSource::EdgeHover, app) {
            return;
        }
        let hwnd = self.main_hwnd(app);
        if !platform::is_native_visible(hwnd) {
            app.show_window_unfocused(WINDOW_MAIN);
            shell::show_without_activation(hwnd);
        }
        if self.settings_state.open && app.windows().contains(&window_settings()) {
            app.show_window_unfocused(window_settings());
        }
        if self.editor_state.open && app.windows().contains(&window_editor()) {
            app.show_window_unfocused(window_editor());
        }
        self.sync_child_layering(app);
        self.animate_edge(false, app);
        self.edge_since = Instant::now();
    }

    pub fn settle_edge_hidden(&mut self, app: &AppControl<'_>) {
        self.edge_motion = None;
        self.edge_progress = 1.0;
        self.phase.set_collapsed(true);
        self.dock_had_focus = false;
        self.edge_hold.clear();
        self.sync_edge_appearance(app);
    }

    fn resolve_monitor_for_anchor(&self, anchor: &DockAnchor) -> Option<(Rect, f32, String)> {
        platform::monitor_info_for_name(&anchor.monitor)
            .or_else(|| platform::monitor_info_for_rect(anchor.visible))
    }

    fn anchor_from_saved(&self, edge: Edge) -> Option<DockAnchor> {
        if !self.saved_window.valid_geometry() {
            return None;
        }
        let (work, os_scale, monitor) = platform::monitor_info_for_name(&self.saved_window.monitor)
            .or_else(|| {
                platform::monitor_info_for_rect(Rect {
                    x: self.saved_window.x,
                    y: self.saved_window.y,
                    width: 1,
                    height: 1,
                })
            })?;
        let eff_scale = shell::effective_scale_for(
            os_scale,
            self.settings.ui_scale_percent,
            Some(work),
            ScaleMode::Full,
        );
        let (base_w, base_h) = self
            .main_base_logical
            .unwrap_or((self.saved_window.width, self.saved_window.height));
        let (w, h) = windowing::scaled_physical_size(base_w, base_h, eff_scale, work);
        Some(DockAnchor::new(
            edge,
            Rect {
                x: self.saved_window.x,
                y: self.saved_window.y,
                width: w as i32,
                height: h as i32,
            },
            work,
            os_scale,
            monitor,
        ))
    }

    pub fn restore_dock_collapsed(
        &mut self,
        anchor_hint: Option<DockAnchor>,
        waiting_hover: bool,
        app: &mut AppControl<'_>,
    ) {
        if !self.ensure_main_window_open(app) {
            self.pending_main_ready.push(Box::new(move |this, ctrl| {
                if this
                    .policy
                    .allows(ShowSource::Restore, this.policy.ticket())
                {
                    this.restore_dock_collapsed(anchor_hint, waiting_hover, ctrl);
                }
            }));
            return;
        }
        let hwnd = self.main_hwnd(app);
        if hwnd == 0 {
            return;
        }
        self.ensure_main_hwnd_subclass(app);
        shell::launcher_window(hwnd);

        let anchor = if let Some(hint) = anchor_hint {
            let (work, os_scale, monitor) = self.resolve_monitor_for_anchor(&hint).unwrap_or((
                hint.work,
                hint.os_scale,
                hint.monitor.clone(),
            ));
            let eff_scale = shell::effective_scale_for(
                os_scale,
                self.settings.ui_scale_percent,
                Some(work),
                ScaleMode::Full,
            );
            self.main_effective_scale = eff_scale;
            self.main_target_zoom = (eff_scale / os_scale.max(0.5)).clamp(0.5, 3.0);
            let (w, h) = if let Some((base_w, base_h)) = self.main_base_logical {
                windowing::scaled_physical_size(base_w, base_h, eff_scale, work)
            } else {
                (
                    hint.visible.width.clamp(1, work.width.max(1)) as u32,
                    hint.visible.height.clamp(1, work.height.max(1)) as u32,
                )
            };
            DockAnchor::new(
                hint.edge,
                Rect {
                    x: hint.visible.x,
                    y: hint.visible.y,
                    width: w as i32,
                    height: h as i32,
                },
                work,
                os_scale,
                monitor,
            )
        } else {
            let Some(edge) = self.saved_window.edge.and_then(Edge::from_id) else {
                return;
            };
            let Some(plan) = shell::restore_saved(hwnd, &self.saved_window) else {
                return;
            };
            self.main_base_logical = Some((self.saved_window.width, self.saved_window.height));
            self.main_effective_scale = plan.effective_scale;
            self.main_target_zoom = (plan.effective_scale / plan.os_scale.max(0.5)).clamp(0.5, 3.0);
            DockAnchor::new(
                edge,
                plan.target_rect,
                plan.work,
                plan.os_scale,
                plan.monitor,
            )
        };

        self.position_restored = true;
        self.phase.dock_at(anchor.clone(), true, waiting_hover);
        self.edge_motion = None;
        self.edge_progress = 1.0;
        self.edge_hold.clear();
        self.dock_had_focus = false;
        self.focus_hide.reset();
        self.edge_since = Instant::now();
        self.sync_dock_overhang_force(true, app);
        let strip = self.edge_strip_px();
        let pad = self.dock_overhang_for(anchor.edge);
        shell::move_clipped(hwnd, anchor.hidden_position(strip, pad), anchor.work);
        self.apply_main_topmost(true, app);
        self.sync_edge_appearance(app);
        // Show strictly unfocused via CPUI's Win32 SW_SHOWNOACTIVATE patch, then verify timers
        // and icon visibility once `Runner::apply` has actually mapped the HWND.
        shell::set_opacity(hwnd, 1.0, false);
        app.show_window_unfocused(WINDOW_MAIN);
        self.apply_theme(app);
        self.install_external_drop(app);
        if self.visible_icons.is_empty() {
            self.update_visible_icons(app);
        }
        shell::request_redraw_hwnd(hwnd);
        self.schedule_interaction(app);
        self.sync_poll_timer(app);
        self.post_apply(AppEvent::PostShowSync { focus_main: false });
    }

    pub fn reconcile_dock_monitor_scale(&mut self, app: &AppControl<'_>) {
        let Some(anchor) = self.phase.dock_anchor().cloned() else {
            return;
        };
        let Some((work, os_scale, monitor)) = self.resolve_monitor_for_anchor(&anchor) else {
            return;
        };
        let hwnd = self.main_hwnd(app);
        let collapsed = self.phase.is_collapsed();
        let waiting = self.phase.is_waiting_hover_after_protection();
        let eff_scale = shell::effective_scale_for(
            os_scale,
            self.settings.ui_scale_percent,
            Some(work),
            ScaleMode::Full,
        );
        let dpi_changed = (os_scale - anchor.os_scale).abs() > 0.001;
        let scale_drifted = (self.main_effective_scale - eff_scale).abs() > 0.001;
        let work_changed = work != anchor.work;
        if !dpi_changed && !scale_drifted && !work_changed {
            if collapsed && self.edge_motion.is_none() {
                let pad = self.dock_overhang_for(anchor.edge);
                shell::move_clipped(
                    hwnd,
                    anchor.hidden_position(self.edge_strip_px(), pad),
                    anchor.work,
                );
            }
            return;
        }
        self.main_effective_scale = eff_scale;
        self.main_target_zoom = (eff_scale / os_scale.max(0.5)).clamp(0.5, 3.0);
        let (w, h) = if let Some((base_w, base_h)) = self.main_base_logical {
            windowing::scaled_physical_size(base_w, base_h, eff_scale, work)
        } else {
            (
                anchor.visible.width.clamp(1, work.width.max(1)) as u32,
                anchor.visible.height.clamp(1, work.height.max(1)) as u32,
            )
        };
        let next = anchor.with_visible(
            Rect {
                width: w as i32,
                height: h as i32,
                ..anchor.visible
            },
            work,
            os_scale,
            Some(monitor),
        );
        self.phase.dock_at(next.clone(), collapsed, waiting);
        self.sync_dock_overhang_force(true, app);
        let pad = self.dock_overhang_for(next.edge);
        if collapsed && self.edge_motion.is_none() {
            shell::move_clipped(
                hwnd,
                next.hidden_position(self.edge_strip_px(), pad),
                next.work,
            );
        } else if self.edge_motion.is_none() {
            let rect = next.hwnd_rect(pad);
            shell::set_bounds(hwnd, rect);
            shell::move_clipped(hwnd, (rect.x, rect.y), next.work);
        }
        self.sync_edge_appearance(app);
        self.update_visible_icons(app);
        self.save_window(true, app);
    }

    pub fn apply_pin(&mut self, source: ShowSource, app: &mut AppControl<'_>) {
        if self.allowed(source, app) {
            self.user_summon_edge(app);
        }
        self.apply_main_topmost(self.wants_topmost(), app);
        self.sync_tray_states();
        self.schedule_interaction(app);
    }

    pub fn sync_tray_states(&self) {
        if let Some(tray) = &self.tray {
            tray.set_states(self.main_view.pinned, self.policy.bypass());
        }
    }

    pub fn toggle_protection_bypass(&mut self, app: &mut AppControl<'_>) {
        self.policy.set_bypass(!self.policy.bypass());
        self.evaluate(app);
        self.sync_tray_states();
        self.status(if self.policy.bypass() {
            i18n::t(
                "已暂停游戏勿扰，仅本次运行有效",
                "Game DND paused for this session",
            )
        } else {
            i18n::t("已恢复游戏勿扰判定", "Game DND resumed")
        });
    }

    pub fn animate_edge(&mut self, hidden: bool, app: &AppControl<'_>) {
        if self.policy.protection() != Protection::Normal {
            self.settle_edge_hidden(app);
            return;
        }
        let hwnd = self.main_hwnd(app);
        if hidden {
            self.clear_grid_focus();
            self.edge_hold.clear();
            self.dock_had_focus = false;
        } else {
            self.focus_hide.reset();
            shell::set_opacity(hwnd, 1.0, self.is_main_visible(app));
        }
        self.phase.clear_waiting_hover();
        if self.phase.is_collapsed() == hidden && self.edge_motion.is_some() {
            return;
        }
        let now = Instant::now();
        let (position, velocity, _) = self
            .edge_motion
            .map_or((self.edge_progress, 0.0, true), |motion| motion.sample(now));
        self.edge_progress = position;
        self.phase.set_collapsed(hidden);
        self.edge_motion = Some(Motion::new(
            position,
            velocity,
            hidden,
            now,
            platform::animations_enabled(),
        ));
        self.sync_edge_appearance(app);
        if !hidden {
            // Queue a paint while still parked at the edge so the icon grid replaces any
            // collapsed strip-only canvas before the first slide frame exposes it.
            shell::request_redraw_hwnd(hwnd);
            self.apply_theme(app);
        }
        self.apply_main_topmost(true, app);
    }

    pub fn begin_title_drag(&mut self, app: &AppControl<'_>) {
        let hwnd = self.main_hwnd(app);
        if hwnd == 0 {
            return;
        }
        if self.edge_motion.is_some() || self.phase.is_collapsed() {
            self.reveal_edge(app);
        }
        let os_scale = self
            .phase
            .dock_anchor()
            .map_or_else(|| shell::os_scale_factor(hwnd), |a| a.os_scale);
        let threshold_px = docking::drag_threshold_px(os_scale);
        self.edge_hold.clear();
        self.drag = DragState::Pending {
            start_cursor: platform::cursor(),
            threshold_px,
            saved_anchor: self.phase.dock_anchor().cloned(),
        };
        self.schedule_interaction(app);
        platform::begin_launcher_drag(hwnd, threshold_px);
    }

    fn finish_launcher_drag_release(
        &mut self,
        hwnd: NativeWindow,
        geometry: Option<(Rect, Rect)>,
        cursor: (i32, i32),
        now: Instant,
        app: &AppControl<'_>,
    ) {
        if self.settings.effective_edge_hide()
            && let Some((raw, live_work)) = geometry
        {
            let r = if let Some((edge, pad)) = self.dock_overhang {
                docking::visible_rect_from_hwnd(edge, raw, pad)
            } else {
                raw
            };
            let (work, os_scale, monitor) = platform::monitor_info_for_rect(r).unwrap_or((
                live_work,
                shell::os_scale_factor(hwnd),
                String::new(),
            ));
            let threshold = (14.0 * os_scale).round() as i32;
            if let Some((edge, aligned)) = docking::dock_at_drag_end(r, work, cursor, threshold) {
                let anchor = DockAnchor::new(edge, aligned, work, os_scale, monitor);
                self.phase.dock_at(anchor, false, false);
                self.edge_progress = 0.0;
                self.edge_motion = None;
                self.sync_dock_overhang_force(true, app);
                self.edge_hold.arm(now, platform::app_has_focus());
            } else {
                self.phase.float_window();
                self.edge_hold.clear();
                self.dock_had_focus = false;
                self.sync_dock_overhang_force(true, app);
                shell::decorate(hwnd);
            }
        } else {
            self.phase.float_window();
            self.edge_hold.clear();
            self.dock_had_focus = false;
            self.sync_dock_overhang_force(true, app);
            shell::decorate(hwnd);
        }
        self.summon_return_anchor = None;
        self.edge_since = now;
        self.save_window(true, app);
    }

    pub fn tick_window(&mut self, advance_motion: bool, app: &mut AppControl<'_>) {
        let now = Instant::now();
        let hwnd = self.main_hwnd(app);
        if !self.is_main_visible(app) || self.policy.protection() != Protection::Normal {
            if self.drag.is_engaged() {
                let _ = platform::take_drag_moved(hwnd);
                platform::cancel_launcher_drag(hwnd);
                self.drag = DragState::Idle;
            }
            self.was_sizing = false;
            let _ = platform::take_sized(hwnd);
            self.resize_grace_until = None;
            self.edge_motion = None;
            self.edge_hold.clear();
            self.dock_had_focus = false;
            self.focus_hide.reset();
            return;
        }
        let sizing = platform::is_sizing(hwnd);
        if sizing {
            self.was_sizing = true;
            self.edge_hold.refresh_pending(now);
            self.edge_since = now;
            return;
        }
        let geometry = self.main_geometry(app);
        let finished_sizing = self.was_sizing || platform::take_sized(hwnd);
        if finished_sizing {
            self.was_sizing = false;
            self.resize_grace_until = Some(now + Duration::from_millis(700));
            self.edge_since = now;
            if let Some(old_anchor) = self.phase.dock_anchor().cloned()
                && let Some((actual, live_work)) = geometry
            {
                let pad = self.dock_overhang_for(old_anchor.edge);
                let visible = docking::visible_rect_from_hwnd(old_anchor.edge, actual, pad);
                let (work, os_scale, monitor) = self
                    .resolve_monitor_for_anchor(&old_anchor)
                    .unwrap_or((live_work, old_anchor.os_scale, old_anchor.monitor.clone()));
                let next_anchor = old_anchor.with_visible(visible, work, os_scale, Some(monitor));
                self.phase.dock_at(next_anchor.clone(), false, false);
                self.sync_dock_overhang_force(true, app);
                if self.dock_overhang.is_none() {
                    let rect = next_anchor.hwnd_rect(0);
                    shell::set_bounds(hwnd, rect);
                    shell::move_clipped(hwnd, (rect.x, rect.y), next_anchor.work);
                }
            }
            self.save_window(true, app);
        }
        let cursor = platform::cursor();
        match self.drag.clone() {
            DragState::Pending {
                start_cursor,
                threshold_px,
                saved_anchor,
            } => {
                if !platform::mouse_down() {
                    let moved = platform::take_drag_moved(hwnd);
                    platform::cancel_launcher_drag(hwnd);
                    self.drag = DragState::Idle;
                    if moved {
                        self.finish_launcher_drag_release(hwnd, geometry, cursor, now, app);
                    } else {
                        self.edge_since = now;
                    }
                } else if platform::is_launcher_drag_active(hwnd)
                    || docking::exceeded_drag_threshold(start_cursor, cursor, threshold_px)
                {
                    self.drag = DragState::Active { saved_anchor };
                    if self.phase.dock_anchor().is_some() {
                        self.reveal_edge(app);
                        self.phase.float_window();
                        self.edge_hold.clear();
                        self.dock_had_focus = false;
                        self.sync_dock_overhang_force(true, app);
                        shell::decorate(hwnd);
                        platform::reanchor_launcher_drag(hwnd);
                    }
                }
                return;
            }
            DragState::Active { .. } => {
                if !platform::mouse_down() {
                    let _ = platform::take_drag_moved(hwnd);
                    platform::cancel_launcher_drag(hwnd);
                    self.drag = DragState::Idle;
                    self.finish_launcher_drag_release(hwnd, geometry, cursor, now, app);
                }
                return;
            }
            DragState::Idle => {}
        }

        self.sync_dock_geometry_with(geometry, app);
        let guard = self.auto_hide_guard(app);
        let captured = platform::has_mouse_capture(hwnd);
        let waiting_hover = self.phase.is_waiting_hover_after_protection();
        let edge_paused = (!waiting_hover && guard.blocks_edge_auto_collapse())
            || (platform::mouse_down()
                && ((captured && !waiting_hover && self.edge_progress < 0.5)
                    || (self.edge_progress == 0.0
                        && geometry.is_some_and(|(rect, _)| docking::contains(rect, cursor)))));
        let focus_paused = guard.blocks_focus_loss_hide()
            || (platform::mouse_down()
                && ((captured && self.edge_progress < 0.5)
                    || (self.edge_progress == 0.0
                        && geometry.is_some_and(|(rect, _)| docking::contains(rect, cursor)))));
        if self.phase.dock_anchor().is_none() && focus_paused {
            self.focus_hide.reset();
            shell::set_opacity(hwnd, 1.0, true);
            return;
        }
        if edge_paused {
            if self.edge_progress > 0.0 || self.edge_motion.is_some() {
                self.animate_edge(false, app);
            } else if self.phase.dock_anchor().is_some() {
                self.edge_hold.refresh_pending(now);
                self.edge_since = now;
                if self.settings.hide_on_focus_loss
                    && !focus_paused
                    && !platform::app_has_focus()
                    && self.dock_had_focus
                {
                    self.collapse_docked_edge(app);
                    return;
                } else {
                    if platform::app_has_focus() {
                        self.dock_had_focus = true;
                    }
                    return;
                }
            }
        }

        if let Some(anchor) = self.phase.dock_anchor().cloned() {
            let edge = anchor.edge;
            let r = anchor.visible;
            self.focus_hide.reset();
            shell::set_opacity(hwnd, 1.0, true);
            if !self.settings.effective_edge_hide() {
                self.reveal_edge(app);
                self.phase.clear_dock_memory();
                self.edge_hold.clear();
                self.dock_had_focus = false;
                self.sync_dock_overhang_force(true, app);
                shell::decorate(hwnd);
                self.save_window(true, app);
                return;
            }
            let strip = self.edge_strip_px();
            let hotzone = anchor.reveal_hotzone(strip);
            let pointer_inside = docking::contains(r, cursor);
            let collapsed = self.phase.is_collapsed();
            if edge_paused {
                self.edge_hold.refresh_pending(now);
                self.edge_since = now;
            } else if collapsed {
                self.edge_hold.clear();
                self.dock_had_focus = false;
                if !self.settings.edge_hover_reveal {
                    self.edge_since = now;
                } else {
                    let in_zone = docking::contains(hotzone, cursor)
                        || (self.edge_motion.is_some()
                            && geometry.is_some_and(|(actual, _)| {
                                docking::contains(actual, cursor)
                                    && docking::contains(anchor.work, cursor)
                            }));
                    let button_down = platform::any_mouse_button_down();
                    let drag_hover = self.main_view.drop_hover;
                    if !in_zone || (button_down && !drag_hover) {
                        self.edge_since = now;
                    } else if docking::should_reveal_edge(
                        self.settings.edge_hover_reveal,
                        in_zone,
                        button_down,
                        drag_hover,
                        self.edge_since.elapsed().as_millis() as u64,
                        self.settings.edge_reveal_delay_ms,
                    ) {
                        self.reveal_hovered_edge(app);
                    }
                }
            } else {
                let focused = platform::app_has_focus();
                if focused {
                    self.dock_had_focus = true;
                }
                let near_edge = docking::near_expanded_edge(
                    r,
                    edge,
                    cursor,
                    docking::edge_near_margin_px(anchor.os_scale),
                );
                let on_resize_border =
                    platform::cursor_on_resize_border(hwnd, cursor, self.main_resize_mask());
                let in_resize_grace = self
                    .resize_grace_until
                    .is_some_and(|until| now < until && (pointer_inside || near_edge));
                if !in_resize_grace
                    && self
                        .resize_grace_until
                        .is_some_and(|until| now >= until || (!pointer_inside && !near_edge))
                {
                    self.resize_grace_until = None;
                }
                let holding = self.edge_hold.is_active()
                    && self.edge_hold.hold(
                        pointer_inside,
                        self.edge_motion.is_some(),
                        focused,
                        now,
                    );
                if self.settings.hide_on_focus_loss
                    && !focused
                    && !focus_paused
                    && self.edge_motion.is_none()
                    && !on_resize_border
                    && !in_resize_grace
                    && (self.dock_had_focus || (!pointer_inside && !holding))
                {
                    self.collapse_docked_edge(app);
                } else if pointer_inside
                    || on_resize_border
                    || in_resize_grace
                    || holding
                    || self.edge_motion.is_some()
                {
                    self.edge_since = now;
                } else {
                    let delay_ms = docking::effective_collapse_delay_ms(
                        self.settings.edge_collapse_delay_ms,
                        near_edge,
                    );
                    if self.edge_since.elapsed() >= Duration::from_millis(delay_ms) {
                        self.animate_edge(true, app);
                        self.edge_since = now;
                    }
                }
            }
            if advance_motion && let Some(motion) = self.edge_motion {
                let pad = self.dock_overhang_for(edge);
                let start = anchor.hwnd_rect(pad);
                let end = anchor.hidden_position(strip, pad);
                let (value, sampled_done) = motion.value(now);
                let collapsed_now = self.phase.is_collapsed();
                let target_pos = if collapsed_now {
                    end
                } else {
                    (start.x, start.y)
                };
                let x = (start.x as f32 + (end.0 - start.x) as f32 * value).round() as i32;
                let y = (start.y as f32 + (end.1 - start.y) as f32 * value).round() as i32;
                let done =
                    sampled_done || ((x, y) == target_pos && (value - motion.to).abs() < 0.015);
                let prev_progress = self.edge_progress;
                self.edge_progress = if done { motion.to } else { value };
                let pos = if done { target_pos } else { (x, y) };
                shell::move_clipped(hwnd, pos, anchor.work);
                if done {
                    self.edge_motion = None;
                    if !collapsed_now {
                        shell::finish_edge_motion(hwnd);
                        self.apply_main_topmost(self.wants_topmost(), app);
                    }
                }
                self.sync_edge_appearance(app);
                if done || (strip > 0 && (self.edge_progress > 0.76 || prev_progress > 0.76)) {
                    shell::request_redraw_hwnd(hwnd);
                }
            }
        } else {
            self.edge_hold.clear();
            self.dock_had_focus = false;
            let focused = platform::app_has_focus();
            let animated = if self.settings.hide_on_focus_loss && !focused {
                platform::animations_enabled()
            } else {
                false
            };
            let opacity =
                self.focus_hide
                    .opacity(self.settings.hide_on_focus_loss, focused, animated, now);
            if opacity == 0.0 && self.settings.hide_on_focus_loss {
                if animated {
                    shell::set_opacity(hwnd, 0.0, true);
                }
                self.hide_all(app);
                self.focus_hide.reset();
            } else {
                shell::set_opacity(hwnd, opacity, true);
            }
        }
    }

    pub fn main_geometry(&self, app: &AppControl<'_>) -> Option<(Rect, Rect)> {
        let hwnd = self.main_hwnd(app);
        let expanded = self.phase.dock_anchor().and_then(|anchor| {
            (self.phase.is_collapsed() || self.edge_motion.is_some()).then_some(anchor.visible)
        });
        platform::geometry_for_dock(hwnd, expanded)
    }

    pub fn sync_dock_geometry(&mut self, app: &AppControl<'_>) {
        let geom = self.main_geometry(app);
        self.sync_dock_geometry_with(geom, app);
    }

    fn sync_dock_geometry_with(&mut self, live_geom: Option<(Rect, Rect)>, app: &AppControl<'_>) {
        let Some(anchor) = self.phase.dock_anchor().cloned() else {
            return;
        };
        let hwnd = self.main_hwnd(app);
        if platform::is_sizing(hwnd) || self.drag.is_engaged() {
            return;
        }
        let resolved_anchor = self.resolve_monitor_for_anchor(&anchor);
        let Some((work, os_scale, monitor)) = resolved_anchor
            .clone()
            .or_else(|| live_geom.map(|(_, w)| (w, anchor.os_scale, anchor.monitor.clone())))
        else {
            return;
        };
        if work.width < 160 || work.height < 160 {
            return;
        }
        let edge = anchor.edge;
        let applied_pad = self.dock_overhang_for(edge);
        let wanted_pad = if self.settings.effective_edge_hide() {
            docking::overhang_px(os_scale)
        } else {
            0
        };
        let eff_scale = shell::effective_scale_for(
            os_scale,
            self.settings.ui_scale_percent,
            Some(work),
            ScaleMode::Full,
        );
        let scale_drifted = (self.main_effective_scale - eff_scale).abs() > 0.001;
        let expected = anchor.hwnd_rect(applied_pad);
        let collapsed = self.phase.is_collapsed();
        let (live_x, live_y, live_w, live_h) = live_geom
            .map(|(actual, _)| (actual.x, actual.y, actual.width, actual.height))
            .unwrap_or((expected.x, expected.y, expected.width, expected.height));
        let expanded_pos_drifted = !collapsed
            && self.edge_motion.is_none()
            && (live_x != expected.x || live_y != expected.y);
        let monitor_or_scale_changed =
            work != anchor.work || (os_scale - anchor.os_scale).abs() > 0.001 || scale_drifted;
        if !monitor_or_scale_changed
            && live_w == expected.width
            && live_h == expected.height
            && applied_pad == wanted_pad
            && !expanded_pos_drifted
        {
            return;
        }
        let stay_hidden = self.phase.is_waiting_hover_after_protection() || collapsed;
        if !stay_hidden && self.edge_motion.is_some() {
            self.reveal_edge(app);
        }
        if resolved_anchor.is_some() && monitor_or_scale_changed {
            self.reconcile_dock_monitor_scale(app);
            return;
        }
        let next_anchor = anchor.realigned(work, os_scale, Some(monitor));
        let waiting = self.phase.is_waiting_hover_after_protection();
        self.phase
            .dock_at(next_anchor.clone(), stay_hidden, waiting);
        self.sync_dock_overhang_force(true, app);
        let pad = self.dock_overhang_for(edge);
        let rect = next_anchor.hwnd_rect(pad);
        if stay_hidden {
            if applied_pad != pad || live_w != rect.width || live_h != rect.height {
                shell::set_size_no_activate(hwnd, rect.width, rect.height);
            }
            let strip = self.edge_strip_px();
            shell::move_clipped(
                hwnd,
                next_anchor.hidden_position(strip, pad),
                next_anchor.work,
            );
            self.sync_edge_appearance(app);
        } else {
            shell::decorate(hwnd);
            shell::set_bounds(hwnd, rect);
            shell::move_clipped(hwnd, (rect.x, rect.y), next_anchor.work);
        }
    }

    pub fn collapsed_probe(&mut self, app: &mut AppControl<'_>) -> bool {
        self.collapsed_far = false;
        let Some(anchor) = self.phase.dock_anchor().cloned() else {
            return false;
        };
        if !self.phase.is_collapsed() {
            return false;
        }
        if self.edge_motion.is_some()
            || self.drag.is_engaged()
            || self.phase.is_waiting_hover_after_protection()
            || !self.settings.effective_edge_hide()
            || self.main_view.search_open
            || !self.is_main_visible(app)
            || self.policy.protection() != Protection::Normal
        {
            return false;
        }
        let now = Instant::now();
        let hwnd = self.main_hwnd(app);
        self.focus_hide.reset();
        shell::set_opacity(hwnd, 1.0, true);
        if self.auto_hide_guard(app).blocks_edge_auto_collapse() {
            self.edge_since = now;
            return false;
        }
        if !self.settings.edge_hover_reveal {
            self.edge_since = now;
            return true;
        }
        let strip = self.edge_strip_px();
        let cursor = platform::cursor();
        let in_zone = docking::contains(anchor.reveal_hotzone(strip), cursor);
        let button_down = platform::any_mouse_button_down();
        let drag_hover = self.main_view.drop_hover;
        if !in_zone || (button_down && !drag_hover) {
            self.edge_since = now;
            if !in_zone {
                let approach = anchor.approach_zone(strip, APPROACH_MARGIN_PX);
                self.collapsed_far = !docking::contains(approach, cursor);
            }
        } else if docking::should_reveal_edge(
            self.settings.edge_hover_reveal,
            in_zone,
            button_down,
            drag_hover,
            self.edge_since.elapsed().as_millis() as u64,
            self.settings.edge_reveal_delay_ms,
        ) {
            self.reveal_hovered_edge(app);
        }
        true
    }

    pub fn focus_hide_active(&self, app: &AppControl<'_>) -> bool {
        self.settings.hide_on_focus_loss
            && !platform::app_has_focus()
            && !self.auto_hide_guard(app).blocks_focus_loss_hide()
    }

    pub fn schedule_interaction(&mut self, app: &AppControl<'_>) {
        let visible = self.is_main_visible(app);
        let docked = self.phase.dock_anchor().is_some();
        let focus_hide = !docked && self.focus_hide_active(app);
        let focus_fading = focus_hide && platform::animations_enabled();
        let animating =
            visible && self.frame_clock.is_some() && (self.edge_motion.is_some() || focus_fading);
        if let Some(fc) = &self.frame_clock {
            fc.set_active(animating);
        }
        if animating {
            if let Some(sched) = &mut self.scheduler {
                sched.set_interaction(None);
            }
            return;
        }
        let edge_watch = docking::needs_edge_watch(
            docked,
            self.phase.is_collapsed(),
            self.settings.edge_hover_reveal,
        );
        let hwnd = self.main_hwnd(app);
        let interval = session::interaction_interval(
            visible,
            focus_hide,
            edge_watch || self.drag.is_engaged() || self.was_sizing || platform::is_sizing(hwnd),
            self.collapsed_far,
        );
        if let Some(sched) = &mut self.scheduler {
            sched.set_interaction(interval.map(Duration::from_millis));
        }
    }

    pub fn should_poll_tick(&self, app: &AppControl<'_>) -> bool {
        self.is_main_visible(app)
            || self.is_settings_visible(app)
            || self.is_editor_visible(app)
            || self.settings_open_pending
            || self.editor_open_pending
            || self.policy.protection() != Protection::Normal
            || self.phase.is_waiting_hover_after_protection()
            || self.phase.has_protection_resume()
    }

    pub fn needs_poll_timer(&self, app: &AppControl<'_>) -> bool {
        self.should_poll_tick(app)
            || !self.pending_files.is_empty()
            || self.window_candidate.is_some()
    }

    pub fn sync_poll_timer(&mut self, app: &AppControl<'_>) {
        let needs = self.needs_poll_timer(app);
        if let Some(sched) = &mut self.scheduler {
            if needs {
                sched.set_poll(Some(POLL_INTERVAL));
            } else {
                sched.set_poll(None);
            }
        }
    }

    pub fn evaluate(&mut self, app: &mut AppControl<'_>) {
        if let Some(sched) = &mut self.scheduler {
            sched.cancel_eval_debounce();
        }
        let mut signals = platform::collect_signals(&self.settings, &mut self.protection_cache);
        signals.auxiliary_open = self.auto_hide_guard(app).auxiliary_open();
        signals.bypass = self.policy.bypass();
        let hold = signals.hold_release();
        self.apply_protection(decide(signals), Instant::now(), hold, app);
        self.last_evaluated = Instant::now();
    }

    pub fn evaluate_suggested(&mut self, app: &mut AppControl<'_>) {
        if let Some(remaining) =
            eval_throttle_remaining(self.last_evaluated.elapsed(), EVAL_COOLDOWN)
        {
            if let Some(sched) = &mut self.scheduler {
                sched.arm_eval_debounce(remaining);
            }
            return;
        }
        self.evaluate(app);
    }

    fn mouse_hook_config(&self, allowed: bool) -> MouseHookConfig {
        MouseHookConfig {
            middle_click: self.settings.middle_click_summon && allowed,
            middle_long_press: self.settings.middle_click_long_press,
            middle_desktop_taskbar_only: self.settings.middle_click_scope
                == Settings::MIDDLE_CLICK_SCOPE_DESKTOP_TASKBAR,
            double_click_desktop: self.settings.double_click_desktop_summon && allowed,
            double_click_taskbar: self.settings.double_click_taskbar_summon && allowed,
        }
    }

    pub fn handle_summon(&mut self, trigger: SummonTrigger, app: &mut AppControl<'_>) {
        if trigger == SummonTrigger::Hotkey
            && ((self.settings_hwnd_initialized
                && shell::is_recording_alt_held(self.settings_hwnd(app)))
                || (self.editor_hwnd_initialized
                    && shell::is_recording_alt_held(self.editor_hwnd(app))))
        {
            return;
        }
        if trigger.is_toggleable() {
            self.toggle_summon_visibility(trigger.show_source(), app);
        } else {
            self.show_main(trigger.show_source(), app);
        }
    }

    pub fn sync_summon_inputs(&mut self) {
        let recording = self.settings_state.recording_hotkey
            || self.settings_state.recording_pin_shortcut
            || self.editor_state.recording_keystroke;
        if let Some(hotkey) = &mut self.hotkey {
            hotkey.set_enabled(
                &self.settings.hotkey,
                self.settings.hotkey_enabled && self.policy.hotkey_enabled() && !recording,
            );
        }
        let hook_allowed = self.policy.hotkey_enabled() && !recording;
        let hook_config = self.mouse_hook_config(hook_allowed);
        if let Some(mouse_hook) = &mut self.mouse_hook {
            mouse_hook.configure(hook_config);
        }
    }

    fn apply_protection(
        &mut self,
        signal: Protection,
        now: Instant,
        hold: bool,
        app: &mut AppControl<'_>,
    ) {
        let previous = self.policy.protection();
        let changed = self.policy.update(signal, now, hold);
        if changed {
            diagnostics::protection(
                "transition",
                "",
                &format!("{:?}", self.policy.protection()),
                &format!(
                    "from {previous:?} hold={hold} bypass={}",
                    self.policy.bypass()
                ),
            );
        }
        self.native_epoch
            .store(self.policy.ticket(), Ordering::SeqCst);
        self.sync_summon_inputs();
        if changed && self.policy.protection() != Protection::Normal {
            self.restore_dock_after_launch = None;
            self.pending_main_ready.clear();
            if previous == Protection::Normal {
                self.save_window(true, app);
                self.phase.enter_protection(
                    self.is_main_visible(app),
                    self.settings.effective_edge_hide(),
                    self.main_view.pinned,
                    None,
                );
            }
            self.hide_windows(app);
            self.quitting = false;
        } else if changed
            && previous != Protection::Normal
            && self.policy.protection() == Protection::Normal
        {
            self.restore_protected_edge(app);
            let deferred = self.notices.take();
            if !deferred.is_empty() {
                self.main_view.status = deferred;
            }
        }
        self.schedule_interaction(app);
        self.sync_poll_timer(app);
    }

    pub fn restore_protected_edge(&mut self, app: &mut AppControl<'_>) {
        if !self
            .policy
            .allows(ShowSource::Restore, self.policy.ticket())
        {
            return;
        }
        let Some(anchor) = self
            .phase
            .take_protection_resume(self.settings.effective_edge_hide(), self.main_view.pinned)
        else {
            return;
        };
        self.restore_dock_collapsed(Some(anchor), true, app);
    }

    /// Every UI display / summon / menu / launch gate MUST pass through this check.
    pub fn allowed(&mut self, source: ShowSource, app: &mut AppControl<'_>) -> bool {
        self.evaluate(app);
        let ticket = self.policy.ticket();
        let allowed = self.policy.allows(source, ticket);
        if !allowed {
            diagnostics::protection(
                "blocked",
                &format!("{source:?}"),
                &format!("{:?}", self.policy.protection()),
                &format!("ticket={ticket} current={}", self.policy.ticket()),
            );
        }
        allowed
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
        self.main_view.keyboard_focus = false;
        if !self.main_view.search_open {
            self.main_view.selected_id = 0;
        }
    }

    pub fn hide_for_focus_release(&mut self, app: &mut AppControl<'_>) {
        if self.settings.effective_edge_hide() && !self.main_view.pinned {
            self.restore_dock_after_launch = self
                .phase
                .dock_anchor()
                .cloned()
                .or_else(|| self.summon_return_anchor.clone());
        } else {
            self.restore_dock_after_launch = None;
        }
        self.save_window(true, app);
        self.phase.hide_to_tray();
        self.edge_motion = None;
        self.edge_progress = 0.0;
        self.dock_had_focus = false;
        self.dismiss_search_state(app);
        self.hide_windows(app);
    }

    pub fn hide_all(&mut self, app: &mut AppControl<'_>) {
        self.dismiss_search_state(app);
        self.clear_grid_focus();
        self.settings_state.recording_hotkey = false;
        self.settings_state.recording_pin_shortcut = false;
        self.editor_state.recording_keystroke = false;
        self.sync_summon_inputs();
        self.main_view.more_open = false;

        if let Some(anchor) = self.summon_return_anchor.clone()
            && can_return_to_dock_on_hide(
                self.settings.keep_dock_on_summon,
                self.settings.effective_edge_hide(),
                self.main_view.pinned,
                self.position_restored,
                true,
                self.settings_state.open || self.editor_state.open,
            )
            && self.allowed(ShowSource::Restore, app)
        {
            self.summon_return_anchor = None;
            self.restore_dock_collapsed(Some(anchor), false, app);
            self.save_window(true, app);
            self.schedule_interaction(app);
            return;
        }

        self.save_window(true, app);
        let keep_edge = self
            .summon_return_anchor
            .as_ref()
            .filter(|_| self.settings.keep_dock_on_summon && self.settings.effective_edge_hide())
            .map(|a| a.edge);
        self.phase.hide_to_tray();
        if let Some(edge) = keep_edge {
            self.phase = MainWindowPhase::hidden(Some(edge));
        }
        self.edge_motion = None;
        self.edge_progress = 0.0;
        self.dock_had_focus = false;
        self.hide_windows(app);
    }

    pub fn hide_windows(&mut self, app: &mut AppControl<'_>) {
        self.clear_grid_focus();
        self.settings_state.recording_hotkey = false;
        self.settings_state.recording_pin_shortcut = false;
        self.editor_state.recording_keystroke = false;
        self.sync_summon_inputs();
        let was_visible = self.is_main_visible(app);
        self.edge_hold.clear();
        self.pending_main_ready.clear();
        if let Some(sched) = &mut self.scheduler {
            sched.set_interaction(None);
        }
        if let Some(fc) = &self.frame_clock {
            fc.set_active(false);
        }
        if was_visible && self.visible_icons.is_empty() {
            self.update_visible_icons(app);
        }
        let main_hwnd = self.main_hwnd(app);
        if app.windows().contains(&WINDOW_MAIN) {
            app.hide_window(WINDOW_MAIN);
        }
        if main_hwnd != 0 {
            // CPUI applies the hide request after update. Keep collapsed appearance and final
            // fade alpha until the HWND is hidden so uncloaking or dropping WS_EX_LAYERED cannot
            // flash a frame before SW_HIDE takes effect.
            if should_defer_post_hide_cleanup(platform::is_native_visible(main_hwnd)) {
                self.post_apply(AppEvent::PostHideMain);
            } else {
                shell::set_collapsed_appearance(main_hwnd, CollapsedAppearance::Normal);
                shell::set_opacity(main_hwnd, 1.0, false);
            }
            shell::topmost(main_hwnd, false);
            shell::set_dock_state_flags(main_hwnd, false, false, None);
        }
        let settings_hwnd = self.settings_hwnd(app);
        if app.windows().contains(&window_settings()) {
            app.hide_window(window_settings());
            if settings_hwnd != 0 {
                shell::topmost(settings_hwnd, false);
            }
        }
        let editor_hwnd = self.editor_hwnd(app);
        if app.windows().contains(&window_editor()) {
            app.hide_window(window_editor());
            if editor_hwnd != 0 {
                shell::topmost(editor_hwnd, false);
            }
        }
        self.icon_store.retain_pairs(&self.visible_icons);
        self.main_view.more_open = false;
        self.sync_poll_timer(app);
    }

    fn ensure_main_hwnd_subclass(&mut self, app: &AppControl<'_>) {
        let hwnd = self.main_hwnd(app);
        if hwnd != 0 && !self.main_hwnd_initialized {
            self.main_hwnd_initialized = true;
            shell::launcher_window(hwnd);
            shell::install_shell_subclass(hwnd, true, self.events.clone());
            self.sync_zoom_targets(app);
        }
    }

    pub fn initialize_native_state(&mut self, app: &AppControl<'_>) {
        let hwnd = self.main_hwnd(app);
        if hwnd == 0 || platform::geometry(hwnd).is_none() {
            return;
        }
        self.ensure_main_hwnd_subclass(app);
        if !self.position_restored {
            shell::launcher_window(hwnd);
            let restored = if self.saved_window.valid_geometry() {
                self.main_base_logical = Some((self.saved_window.width, self.saved_window.height));
                shell::restore_saved(hwnd, &self.saved_window).map(|plan| {
                    self.main_effective_scale = plan.effective_scale;
                    self.main_target_zoom =
                        (plan.effective_scale / plan.os_scale.max(0.5)).clamp(0.5, 3.0);
                    (plan.target_rect, plan.work, plan.os_scale, plan.monitor)
                })
            } else {
                self.main_base_logical = Some(MAIN_DEFAULT_LOGICAL);
                let os_sf = shell::os_scale_factor(hwnd);
                let work = platform::geometry(hwnd).map(|(_, w)| w);
                let eff = shell::effective_scale_for(
                    os_sf,
                    self.settings.ui_scale_percent,
                    work,
                    ScaleMode::Full,
                );
                self.main_effective_scale = eff;
                self.main_target_zoom = (eff / os_sf.max(0.5)).clamp(0.5, 3.0);
                let (min_w, min_h) = windowing::scaled_min_physical_size(
                    MAIN_MIN_LOGICAL.0,
                    MAIN_MIN_LOGICAL.1,
                    eff,
                    work,
                );
                shell::set_min_physical_size(hwnd, min_w, min_h);
                if let Some(work) = work {
                    let (w, h) = windowing::scaled_physical_size(
                        MAIN_DEFAULT_LOGICAL.0,
                        MAIN_DEFAULT_LOGICAL.1,
                        eff,
                        work,
                    );
                    let (x, y) = windowing::work_center_position((w as i32, h as i32), work);
                    shell::set_bounds(
                        hwnd,
                        Rect {
                            x,
                            y,
                            width: w as i32,
                            height: h as i32,
                        },
                    );
                }
                None
            };
            let resolved = restored.or_else(|| {
                let (rect, work) = platform::geometry(hwnd)?;
                let (m_work, os_scale, monitor) = platform::monitor_info_for_rect(rect)
                    .unwrap_or((work, shell::os_scale_factor(hwnd), String::new()));
                Some((rect, m_work, os_scale, monitor))
            });
            if self.settings.effective_edge_hide()
                && let Some((r, work, os_scale, monitor)) = resolved
            {
                let saved_edge = self
                    .phase
                    .persisted_edge()
                    .or_else(|| self.saved_window.edge.and_then(Edge::from_id));
                let anchor = saved_edge
                    .map(|edge| DockAnchor::new(edge, r, work, os_scale, monitor.clone()))
                    .or_else(|| {
                        docking::dock(r, work, 0).map(|(edge, aligned)| {
                            DockAnchor::new(edge, aligned, work, os_scale, monitor.clone())
                        })
                    });
                if let Some(anchor) = anchor {
                    self.phase.dock_at(anchor, false, false);
                    self.edge_progress = 0.0;
                    self.edge_motion = None;
                    self.sync_dock_overhang_force(true, app);
                    self.edge_hold
                        .arm(Instant::now(), platform::app_has_focus());
                } else {
                    self.phase.float_window();
                }
            } else {
                self.phase.float_window();
            }
            self.position_restored = true;
            self.apply_main_topmost(self.edge_motion.is_some() || self.wants_topmost(), app);
            shell::apply_native_dark_mode(hwnd, self.settings.theme_mode);
        }
        if platform::is_native_visible(hwnd) {
            self.install_external_drop(app);
        }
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

    pub fn install_external_drop(&mut self, app: &AppControl<'_>) {
        if self.external_drop.is_some() {
            return;
        }
        let hwnd = self.main_hwnd(app);
        if hwnd == 0 {
            return;
        }
        let sink = self.events.clone();
        match shell::register_drop_target(hwnd, move |event| match event {
            DropEvent::Hover(x, y) => sink.send(AppEvent::ExternalDropHover(x, y)),
            DropEvent::Leave => sink.send(AppEvent::ExternalDropLeave),
            DropEvent::Data(value, x, y) => {
                sink.send(AppEvent::ExternalDropHover(x, y));
                sink.send(AppEvent::ExternalDrop(value));
            }
        }) {
            Ok(registration) => self.external_drop = Some(registration),
            Err(e) => self.status(format!(
                "{}: {e}",
                i18n::t("外部拖入不可用", "External drop unavailable")
            )),
        }
    }

    pub fn handle_external_drop(&mut self, drop_data: ExternalDrop, app: &mut AppControl<'_>) {
        if !self.allowed(ShowSource::Editor, app) {
            self.main_view.drop_hover = false;
            return;
        }
        let destination = if self.main_view.external_category != 0 {
            self.category_for(self.main_view.external_category)
        } else {
            self.collection
        };
        self.main_view.drop_hover = false;
        if self.settings.is_linked_category(destination) {
            self.status(i18n::t(
                "关联文件夹分类为只读镜像，请直接将文件放入对应文件夹",
                "Linked folder category is a read-only mirror; place files directly in the folder",
            ));
            return;
        }
        match drop_data {
            ExternalDrop::Files(paths) => {
                if paths.is_empty() {
                    self.status(i18n::t(
                        "每次最多添加 500 项",
                        "You can add at most 500 items at once",
                    ));
                } else if let Err(e) = self.queue_files(paths, destination, app) {
                    self.status(e);
                }
            }
            ExternalDrop::Text(text) => {
                self.add_dropped_url_entries(importing::url_entries(&text, destination), app);
            }
            ExternalDrop::BrowserUrl { url, title } => {
                self.add_dropped_url_entries(
                    importing::browser_url_entry(&url, &title, destination)
                        .map(|entry| vec![entry]),
                    app,
                );
            }
        }
    }

    fn add_dropped_url_entries(&mut self, parsed: Result<Vec<Entry>>, app: &AppControl<'_>) {
        match parsed.and_then(|entries| self.store.add_entries_with_ids(&entries)) {
            Ok((ids, duplicates)) => {
                let added = ids.len();
                self.status(if i18n::is_en() {
                    format!("Added {added} item(s), skipped {duplicates} duplicate(s)")
                } else {
                    format!("已添加 {added} 项，跳过 {duplicates} 项重复目标")
                });
                self.report_refresh(app);
                let wanted = ids
                    .into_iter()
                    .filter_map(|id| {
                        let entry = self.entries.get(self.icon_index.get(&id)?.index)?;
                        Some((id, entry.target.clone()))
                    })
                    .collect();
                self.fill_icons(wanted);
            }
            Err(e) => self.status(e),
        }
    }

    pub fn detach_dock_for_reposition(&mut self, resize_here: bool, app: &AppControl<'_>) {
        let hwnd = self.main_hwnd(app);
        if self.position_restored
            && let Some((actual, work)) = platform::geometry(hwnd)
        {
            let vis = self
                .phase
                .dock_anchor()
                .map_or(actual, |anchor| anchor.visible);
            let scale = self.main_effective_scale.max(0.5);
            self.main_base_logical = Some(windowing::reconcile_base_logical(
                self.main_base_logical,
                vis,
                work,
                scale,
                MAIN_MIN_LOGICAL,
            ));
        }
        self.restore_dock_after_launch = None;
        self.summon_return_anchor = None;
        self.edge_motion = None;
        self.edge_progress = 0.0;
        self.edge_hold.clear();
        self.dock_had_focus = false;
        self.focus_hide.reset();
        self.phase.clear_dock_memory();
        if self.is_main_visible(app) {
            self.phase.float_window();
        }
        if resize_here {
            self.sync_dock_overhang_force(true, app);
        } else {
            self.dock_overhang = None;
            self.main_view.dock_edge = None;
            self.main_view.dock_overhang_dip = 0.0;
            self.sync_main_resize_edges(app);
        }
        self.sync_edge_ui(app);
        shell::set_opacity(hwnd, 1.0, self.is_main_visible(app));
    }

    pub fn restore_main_position(&mut self, app: &mut AppControl<'_>) {
        if !self.allowed(ShowSource::Restore, app) {
            return;
        }
        if !self.ensure_main_window_open(app) {
            self.pending_main_ready.push(Box::new(|this, ctrl| {
                this.restore_main_position(ctrl);
            }));
            return;
        }
        self.show_main_after_allowed(ShowSource::Restore, false, app);
        let hwnd = self.main_hwnd(app);
        if hwnd == 0 {
            return;
        }
        self.detach_dock_for_reposition(true, app);
        shell::finish_edge_motion(hwnd);
        platform::restore_position(hwnd);
        shell::decorate(hwnd);
        self.sync_edge_appearance(app);
        self.apply_main_topmost(self.wants_topmost(), app);
        self.schedule_interaction(app);
        self.save_window(true, app);
        if self.saved_window.edge.is_some() {
            self.saved_window.edge = None;
            let _ = self.store.save_window_state(&self.saved_window);
        }
        shell::request_redraw_hwnd(hwnd);
    }

    pub fn position_main_for_summon(&mut self, at_cursor: bool, app: &AppControl<'_>) -> bool {
        let hwnd = self.main_hwnd(app);
        let base = self.main_base_logical.unwrap_or(MAIN_DEFAULT_LOGICAL);
        if let Some(plan) = shell::move_to_cursor_screen(hwnd, base, MAIN_MIN_LOGICAL, at_cursor) {
            self.main_effective_scale = plan.effective_scale;
            let os = shell::os_scale_factor(hwnd).max(0.5);
            self.main_target_zoom = (plan.effective_scale / os).clamp(0.5, 3.0);
            true
        } else {
            false
        }
    }

    pub fn show_main(&mut self, source: ShowSource, app: &mut AppControl<'_>) {
        let silent = std::mem::take(&mut self.silent_startup);
        if !self.allowed(source, app) {
            // If `--silent` startup collides with an active fullscreen/game protection state,
            // arm protection recovery instead of discarding the docked startup intent.
            if source == ShowSource::Startup
                && silent
                && self.settings.effective_edge_hide()
                && !self.main_view.pinned
                && let Some(edge) = self.saved_window.edge.and_then(Edge::from_id)
                && let Some(anchor) = self.anchor_from_saved(edge)
            {
                self.phase
                    .enter_protection(false, true, false, Some(anchor));
                self.sync_poll_timer(app);
            }
            return;
        }
        self.show_main_after_allowed(source, silent, app);
    }

    pub fn show_main_after_allowed(
        &mut self,
        source: ShowSource,
        silent: bool,
        app: &mut AppControl<'_>,
    ) {
        if source == ShowSource::Startup && silent {
            if self.settings.effective_edge_hide()
                && self.saved_window.edge.and_then(Edge::from_id).is_some()
            {
                self.restore_dock_collapsed(None, false, app);
            }
            return;
        }
        if !self.ensure_main_window_open(app) {
            self.pending_main_ready.push(Box::new(move |this, ctrl| {
                if this.allowed(source, ctrl) {
                    this.show_main_after_allowed(source, false, ctrl);
                }
            }));
            return;
        }
        let hwnd = self.main_hwnd(app);
        if hwnd == 0 {
            return;
        }
        self.ensure_main_hwnd_subclass(app);

        let already_visible = self.is_main_visible(app) && platform::is_native_visible(hwnd);
        let summon_pos = self.settings.effective_summon_position();
        let reposition = should_reposition_on_summon(
            source,
            summon_pos,
            self.auto_hide_guard(app).auxiliary_open(),
            self.drag.is_engaged(),
            platform::is_sizing(hwnd),
        );
        let preserved_anchor = if reposition
            && self.settings.keep_dock_on_summon
            && self.settings.effective_edge_hide()
        {
            self.phase
                .dock_anchor()
                .cloned()
                .or_else(|| self.summon_return_anchor.clone())
                .or_else(|| {
                    self.saved_window
                        .edge
                        .and_then(Edge::from_id)
                        .and_then(|edge| self.anchor_from_saved(edge))
                })
        } else {
            None
        };
        let at_cursor = summon_pos == Settings::SUMMON_POSITION_AT_CURSOR;
        let mut positioned = false;
        if reposition && platform::native_ready(hwnd) {
            self.detach_dock_for_reposition(false, app);
            shell::finish_edge_motion(hwnd);
            positioned = self.position_main_for_summon(at_cursor, app);
            if positioned {
                self.position_restored = true;
                self.phase.float_window();
            }
            self.summon_return_anchor = preserved_anchor.clone();
        }
        if !already_visible
            && !reposition
            && self.position_restored
            && self.settings.effective_edge_hide()
            && self.phase.dock_anchor().is_none()
            && let Some(edge) = self.phase.persisted_edge().or_else(|| {
                (self.settings.keep_dock_on_summon && self.settings.effective_edge_hide())
                    .then(|| self.saved_window.edge.and_then(Edge::from_id))
                    .flatten()
            })
            && let Some(anchor) = self.anchor_from_saved(edge)
        {
            shell::launcher_window(hwnd);
            let eff_scale = shell::effective_scale_for(
                anchor.os_scale,
                self.settings.ui_scale_percent,
                Some(anchor.work),
                ScaleMode::Full,
            );
            self.main_effective_scale = eff_scale;
            self.main_target_zoom = (eff_scale / anchor.os_scale.max(0.5)).clamp(0.5, 3.0);
            self.phase.dock_at(anchor, false, false);
            self.summon_return_anchor = None;
            self.edge_progress = 0.0;
            self.edge_motion = None;
            self.sync_dock_overhang_force(true, app);
        } else if !already_visible
            && !reposition
            && self.position_restored
            && self.phase.dock_anchor().is_none()
        {
            self.phase.float_window();
        }
        let visible_edge = !reposition
            && self.is_main_visible(app)
            && self.phase.dock_anchor().is_some()
            && (self.edge_progress > 0.0 || self.edge_motion.is_some());

        self.restore_dock_after_launch = None;
        self.initialize_native_state(app);
        if reposition && !positioned {
            self.detach_dock_for_reposition(false, app);
            shell::finish_edge_motion(hwnd);
            self.position_main_for_summon(at_cursor, app);
            self.phase.float_window();
            self.summon_return_anchor = preserved_anchor;
        }
        shell::launcher_window(hwnd);

        if !already_visible {
            if platform::native_ready(hwnd) {
                self.apply_main_topmost(self.wants_topmost(), app);
            }
            if self.should_focus_main_on_post_show() {
                self.main_view.clear_focus_next = true;
                app.focus_window(WINDOW_MAIN);
            } else {
                app.show_window_unfocused(WINDOW_MAIN);
            }
        }

        if reposition {
            self.edge_since = Instant::now();
            shell::finish_edge_motion(hwnd);
            self.sync_edge_appearance(app);
            shell::decorate(hwnd);
            if already_visible {
                self.save_window(true, app);
                shell::request_redraw_hwnd(hwnd);
            }
        } else if visible_edge && !self.auto_hide_guard(app).auxiliary_open() {
            self.animate_edge(false, app);
            self.edge_since = Instant::now();
        } else {
            self.user_summon_edge(app);
            self.sync_dock_geometry(app);
            if already_visible {
                shell::request_redraw_hwnd(hwnd);
            }
        }

        self.apply_main_topmost(self.edge_motion.is_some() || self.wants_topmost(), app);
        if already_visible {
            if !shell::focus(hwnd) {
                app.focus_window(WINDOW_MAIN);
            }
            if self.phase.dock_anchor().is_some()
                && self.settings.effective_edge_hide()
                && !self.phase.is_collapsed()
            {
                let focused = platform::app_has_focus();
                if focused {
                    self.dock_had_focus = true;
                }
                self.edge_hold.arm(Instant::now(), focused);
            }
            if self.visible_icons.is_empty() {
                self.update_visible_icons(app);
            }
            self.apply_theme(app);
        } else {
            // Defer Win32 focus, `app_has_focus`, `edge_hold`, OLE drop registration, and async
            // icon decoding until `PostShowSync` (immediately after `Runner::apply` maps and
            // paints Frame 1), keeping visible startup off the `OleInitialize` critical path.
            shell::apply_native_dark_mode(hwnd, self.settings.theme_mode);
            self.post_apply(AppEvent::PostShowSync { focus_main: true });
        }
        self.focus_hide.reset();
        self.schedule_interaction(app);

        if self.settings_state.open && app.windows().contains(&window_settings()) {
            app.show_window(window_settings());
            if !self.editor_state.open {
                app.focus_window(window_settings());
            }
        }
        if self.editor_state.open && app.windows().contains(&window_editor()) {
            app.show_window(window_editor());
            app.focus_window(window_editor());
        }
        self.sync_child_layering(app);
        self.sync_poll_timer(app);
    }

    pub fn toggle_summon_visibility(&mut self, source: ShowSource, app: &mut AppControl<'_>) {
        let hwnd = self.main_hwnd(app);
        let can_toggle_off = can_toggle_summon_off(
            source,
            self.is_main_visible(app),
            self.phase.is_collapsed(),
            self.edge_progress,
            self.edge_motion.is_some(),
            platform::window_active(hwnd),
            platform::is_native_visible(hwnd),
            self.editor_state.open,
            self.settings_state.open,
            self.file_dialog_open(),
            self.main_view.modal_open(),
            self.tools_state.any_open(),
            self.main_view.inline_kind,
            self.main_view.search_open,
            self.main_view.batch_mode,
            self.main_view.more_open,
        );
        if can_toggle_off {
            if self.phase.dock_anchor().is_some()
                && self.settings.effective_edge_hide()
                && !self.main_view.pinned
            {
                self.collapse_docked_edge(app);
            } else {
                self.hide_all(app);
            }
        } else {
            self.show_main(source, app);
        }
    }

    pub fn save_window(&mut self, force: bool, app: &AppControl<'_>) {
        if !self.position_restored || !can_save_window_phase(&self.phase) {
            return;
        }
        let hwnd = self.main_hwnd(app);
        if (!force
            && (self.drag.is_engaged() || self.edge_motion.is_some() || platform::is_sizing(hwnd)))
            || !self.is_main_visible(app)
        {
            return;
        }
        let (rect, work, monitor, edge) = if let Some(anchor) = self.phase.dock_anchor() {
            let monitor = if anchor.monitor.is_empty() {
                platform::monitor_name(anchor.visible)
            } else {
                anchor.monitor.clone()
            };
            (
                anchor.visible,
                anchor.work,
                monitor,
                Some(anchor.edge as u8),
            )
        } else {
            let Some((actual, work)) = self.main_geometry(app) else {
                return;
            };
            if let Some(return_anchor) = self.summon_return_anchor.as_ref()
                && self.settings.keep_dock_on_summon
                && self.settings.effective_edge_hide()
            {
                // Temporary floating position after summon: retain original dock anchor.
                (
                    Rect {
                        x: return_anchor.visible.x,
                        y: return_anchor.visible.y,
                        ..actual
                    },
                    work,
                    if return_anchor.monitor.is_empty() {
                        platform::monitor_name(actual)
                    } else {
                        return_anchor.monitor.clone()
                    },
                    Some(return_anchor.edge as u8),
                )
            } else {
                (actual, work, platform::monitor_name(actual), None)
            }
        };
        if work.width < 160 || work.height < 160 || rect.width < 100 || rect.height < 100 {
            return;
        }
        let scale = self.main_effective_scale.max(0.5);
        let base = windowing::reconcile_base_logical(
            self.main_base_logical,
            rect,
            work,
            scale,
            MAIN_MIN_LOGICAL,
        );
        self.main_base_logical = Some(base);
        let candidate = WindowState {
            always_on_top: self.saved_window.always_on_top,
            x: rect.x,
            y: rect.y,
            width: base.0,
            height: base.1,
            monitor,
            edge,
            group: self.group,
            category: self.collection,
            collapsed: self.browsing.collapsed.clone(),
        };
        if candidate == self.saved_window {
            self.window_candidate = None;
            return;
        }
        if !force
            && self
                .window_candidate
                .as_ref()
                .is_none_or(|(old, _)| old != &candidate)
        {
            self.window_candidate = Some((candidate, Instant::now()));
            return;
        }
        if force
            || self
                .window_candidate
                .as_ref()
                .is_some_and(|(_, since)| since.elapsed() >= Duration::from_millis(500))
        {
            match self.store.save_window_state(&candidate) {
                Ok(()) => {
                    self.saved_window = candidate;
                    self.window_candidate = None;
                }
                Err(e) => self.status(e),
            }
        }
    }

    pub fn reconcile_settings(&mut self, previous: &Settings, app: &mut AppControl<'_>) {
        let hwnd = self.main_hwnd(app);
        let was_edge_hide = previous.effective_edge_hide();
        let now_edge_hide = self.settings.effective_edge_hide();
        if was_edge_hide && !now_edge_hide {
            self.user_summon_edge(app);
            self.phase.clear_dock_memory();
            if self.is_main_visible(app) {
                self.phase.float_window();
            }
            self.edge_motion = None;
            self.edge_progress = 0.0;
            self.edge_hold.clear();
            self.dock_had_focus = false;
            self.sync_dock_overhang_force(true, app);
            shell::decorate(hwnd);
            self.sync_edge_appearance(app);
            self.save_window(true, app);
        } else if !was_edge_hide
            && now_edge_hide
            && self.phase.dock_anchor().is_none()
            && self.is_main_visible(app)
            && let Some((actual, live_work)) = platform::geometry(hwnd)
        {
            let (work, os_scale, monitor) = platform::monitor_info_for_rect(actual).unwrap_or((
                live_work,
                shell::os_scale_factor(hwnd),
                String::new(),
            ));
            let threshold = (14.0 * os_scale).round() as i32;
            if let Some((edge, aligned)) = docking::dock(actual, work, threshold) {
                let anchor = DockAnchor::new(edge, aligned, work, os_scale, monitor);
                self.phase.dock_at(anchor, false, false);
                self.edge_progress = 0.0;
                self.edge_motion = None;
                self.sync_dock_overhang_force(true, app);
                self.save_window(true, app);
            }
        }

        let edge_tuning_changed = self.settings.edge_strip_visible != previous.edge_strip_visible
            || self.settings.edge_strip_width_px != previous.edge_strip_width_px
            || self.settings.edge_hover_reveal != previous.edge_hover_reveal
            || self.settings.edge_reveal_delay_ms != previous.edge_reveal_delay_ms
            || self.settings.edge_collapse_delay_ms != previous.edge_collapse_delay_ms;
        if edge_tuning_changed && now_edge_hide {
            self.sync_dock_overhang(app);
            self.sync_edge_appearance(app);
            if let Some(anchor) = self.phase.dock_anchor().cloned()
                && self.phase.is_collapsed()
                && self.edge_motion.is_none()
            {
                let pad = self.dock_overhang_for(anchor.edge);
                shell::move_clipped(
                    hwnd,
                    anchor.hidden_position(self.edge_strip_px(), pad),
                    anchor.work,
                );
                shell::request_redraw_hwnd(hwnd);
            }
            self.edge_since = Instant::now();
        }
        let keep_dock_active =
            self.settings.keep_dock_on_summon && self.settings.effective_edge_hide();
        if !keep_dock_active {
            self.summon_return_anchor = None;
        }
        if (self.settings.effective_summon_position() != previous.effective_summon_position()
            || (previous.keep_dock_on_summon && !self.settings.keep_dock_on_summon))
            && !keep_dock_active
            && self.settings.effective_summon_position() != Settings::SUMMON_POSITION_REMEMBER
            && (self.phase.dock_anchor().is_some()
                || self.phase.persisted_edge().is_some()
                || self.saved_window.edge.is_some())
        {
            self.detach_dock_for_reposition(true, app);
            if hwnd != 0 {
                shell::finish_edge_motion(hwnd);
                shell::decorate(hwnd);
                self.sync_edge_appearance(app);
                shell::request_redraw_hwnd(hwnd);
            }
            if self.is_main_visible(app) && self.position_restored {
                self.save_window(true, app);
            }
            if self.saved_window.edge.is_some() {
                self.saved_window.edge = None;
                let _ = self.store.save_window_state(&self.saved_window);
            }
        }
        if self.settings.hide_on_focus_loss != previous.hide_on_focus_loss {
            self.focus_hide.reset();
            self.dock_had_focus = platform::app_has_focus();
        }
        if self.settings.type_to_search != previous.type_to_search && hwnd != 0 {
            shell::request_redraw_hwnd(hwnd);
        }
        if !self.settings.recent_items && !self.recent.is_empty() {
            self.recent.clear();
            self.refresh_search_results();
        }
        if self.settings.language != previous.language {
            self.apply_language(app);
        }
        if self.settings.ui_scale_percent != previous.ui_scale_percent {
            self.apply_ui_scale(app);
        }
        if self.settings.theme_mode != previous.theme_mode {
            platform::invalidate_system_dark_mode();
            self.apply_theme(app);
        }
        self.sync_dock_overhang(app);
        diagnostics::set_protection_log(self.settings.protection_log);
        self.update_visible_icons(app);
        self.evaluate(app);
        self.schedule_interaction(app);
        self.sync_poll_timer(app);
    }

    pub fn launch_entry(
        &mut self,
        id: i64,
        elevated: bool,
        confirmed_destructive: bool,
        app: &mut AppControl<'_>,
    ) {
        if self.main_view.busy
            || self.main_view.modal_open()
            || !self.allowed(ShowSource::Hotkey, app)
        {
            return;
        }
        let Some(entry) = self.entries.iter().find(|e| e.id == id).cloned() else {
            return;
        };
        if !confirmed_destructive
            && let Target::SystemAction { action } = entry.target
            && action.is_destructive()
        {
            self.main_view.confirm_action =
                Some((id, format!("{} · {}", entry.name, action.label())));
            return;
        }
        let mut target = paths::resolve_for_shell(&entry.target, &self.data_dir);
        if elevated {
            target = match target {
                Target::Program {
                    path,
                    arguments,
                    working_dir,
                    show,
                    ..
                } => Target::Program {
                    path,
                    arguments,
                    working_dir,
                    elevated: true,
                    show,
                },
                Target::Shortcut { path, show } => Target::Program {
                    path,
                    arguments: String::new(),
                    working_dir: String::new(),
                    elevated: true,
                    show,
                },
                _ => {
                    self.status(i18n::t(
                        "该类型不支持管理员打开",
                        "This target type does not support running as administrator",
                    ));
                    return;
                }
            };
        }
        let release_focus = matches!(target, Target::Keystroke { .. })
            || matches!(target, Target::SystemAction { action } if action.needs_hide_before_run());
        if release_focus {
            self.hide_for_focus_release(app);
        } else if self.settings.hide_after_launch && !self.auto_hide_guard(app).blocks_launch_hide()
        {
            self.hide_after_launch_action(app);
        }
        self.main_view.busy = true;
        self.main_view.status.clear();
        let sink = self.events.clone();
        let settings = self.settings.clone();
        let bypass = self.policy.bypass();
        let cursor_point = platform::cursor();
        std::thread::spawn(move || {
            let failure = if bypass || platform::protection(&settings) == Protection::Normal {
                platform::launch_with_cursor_screen(
                    &target,
                    cursor_point,
                    settings.launch_on_cursor_screen,
                    &settings.protected_apps,
                )
                .err()
                .map(|error| Failure {
                    entry: id,
                    message: error.message(),
                    relocatable: error.relocatable(),
                })
            } else {
                Some(Failure {
                    entry: id,
                    message: i18n::t(
                        "当前处于全屏或游戏保护，已取消启动",
                        "Launch canceled: fullscreen or Game DND protection active",
                    )
                    .into(),
                    relocatable: false,
                })
            };
            sink.send(AppEvent::LaunchFinished(id, failure));
        });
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

    fn request_open_settings_window(&mut self, app: &mut AppControl<'_>) {
        self.settings_state.open = true;
        let win = window_settings();
        if app.windows().contains(&win) {
            self.settings_open_pending = false;
            let hwnd = self.settings_hwnd(app);
            if hwnd != 0 {
                shell::topmost(hwnd, self.child_topmost(app));
                shell::apply_native_dark_mode(hwnd, self.settings.theme_mode);
            }
            if self.file_dialog_open() {
                app.show_window_unfocused(win);
            } else {
                app.show_window(win);
                app.focus_window(win);
            }
        } else if !self.settings_open_pending {
            let main_hwnd = self.main_hwnd(app);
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
            // SettingsWindow ALWAYS uses per-window damped zoom (`ScaleMode::Damped`, 0.80 curve).
            let damped_zoom = shell::window_zoom_for(
                os_scale,
                self.settings.ui_scale_percent,
                work,
                ScaleMode::Damped,
            );
            self.settings_target_zoom = damped_zoom;
            let (init_w, init_h) = windowing::initial_child_logical_size_for_work(
                self.settings_base_logical,
                os_scale,
                self.settings.ui_scale_percent,
                work,
                ScaleMode::Damped,
            );
            let title = i18n::t("设置", "Settings");
            app.open_window(
                win,
                shell::settings_window_options(title, (init_w, init_h), damped_zoom),
            );
            self.settings_open_pending = true;
        }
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
            let eff = (os * self.settings_target_zoom).max(0.5);
            self.settings_base_logical = windowing::reconcile_base_logical(
                Some(self.settings_base_logical),
                rect,
                work,
                eff,
                SETTINGS_MIN_LOGICAL,
            );
        }
        self.settings_state.open = false;
        self.settings_open_pending = false;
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
        self.settings_hwnd_initialized = false;
        self.restore_generation = self.restore_generation.wrapping_add(1);
        self.pending_import = None;
        self.focus_hide.reset();
        self.edge_since = Instant::now();
        app.close_window(window_settings());
        self.evaluate(app);
        if self.policy.protection() == Protection::Normal
            && self.is_main_visible(app)
            && !self.phase.is_collapsed()
            && !self.editor_state.open
            && !self.editor_open_pending
        {
            self.main_view.clear_focus_next = true;
            app.focus_window(WINDOW_MAIN);
            self.post_apply(AppEvent::PostShowSync { focus_main: true });
        }
        self.schedule_interaction(app);
        self.sync_poll_timer(app);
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

    fn request_open_editor_window(&mut self, entry_id: i64, app: &mut AppControl<'_>) {
        self.editor_state.open = true;
        let win = window_editor();
        if app.windows().contains(&win) {
            self.editor_open_pending = false;
            let hwnd = self.editor_hwnd(app);
            if hwnd != 0 {
                shell::topmost(hwnd, self.child_topmost(app));
                shell::apply_native_dark_mode(hwnd, self.settings.theme_mode);
            }
            if self.file_dialog_open() {
                app.show_window_unfocused(win);
            } else {
                app.show_window(win);
                app.focus_window(win);
            }
        } else if !self.editor_open_pending {
            let main_hwnd = self.main_hwnd(app);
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
            let (init_w, init_h) = windowing::initial_child_logical_size_for_work(
                self.editor_base_logical,
                os_scale,
                self.settings.ui_scale_percent,
                work,
                ScaleMode::Full,
            );
            let title = if entry_id == 0 {
                i18n::t("添加项目", "Add Item")
            } else {
                i18n::t("编辑项目", "Edit Item")
            };
            app.open_window(win, shell::editor_window_options(title, (init_w, init_h)));
            self.editor_open_pending = true;
        }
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
        self.editor_open_pending = false;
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
        self.editor_hwnd_initialized = false;
        self.focus_hide.reset();
        self.edge_since = Instant::now();
        app.close_window(window_editor());
        self.evaluate(app);
        if self.policy.protection() == Protection::Normal
            && self.is_main_visible(app)
            && !self.phase.is_collapsed()
            && !self.settings_state.open
            && !self.settings_open_pending
        {
            self.main_view.clear_focus_next = true;
            app.focus_window(WINDOW_MAIN);
            self.post_apply(AppEvent::PostShowSync { focus_main: true });
        }
        self.schedule_interaction(app);
        self.sync_poll_timer(app);
    }

    fn save_editor_basic(&mut self, app: &mut AppControl<'_>) {
        let name = self.editor_state.name.trim().to_string();
        let target_val = self.editor_state.target.trim().to_string();
        if name.is_empty() {
            self.editor_state.error = i18n::t("请输入项目名称", "Please enter an item name").into();
            return;
        }
        if target_val.is_empty() {
            self.editor_state.error =
                i18n::t("请输入目标路径或网址", "Please enter a target").into();
            return;
        }
        let target = if target_val.starts_with("http://") || target_val.starts_with("https://") {
            Target::Url { url: target_val }
        } else if std::path::Path::new(&target_val).is_dir() {
            Target::Folder { path: target_val }
        } else {
            Target::File { path: target_val }
        };
        let entry = Entry {
            id: self.editor_state.editing_id,
            collection_id: self.editor_state.collection_id,
            name,
            aliases: self.editor_state.aliases.trim().to_string(),
            notes: self.editor_state.notes.trim().to_string(),
            target,
            icon: self.editor_state.icon_bytes.clone(),
            position: self
                .entries
                .iter()
                .find(|e| e.id == self.editor_state.editing_id)
                .map_or(self.entries.len() as i64, |e| e.position),
        };
        match self.store.save_entry(&entry) {
            Ok(_) => {
                self.close_editor(app);
                self.report_refresh(app);
            }
            Err(e) => {
                self.editor_state.error = e.to_string();
            }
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

    // -------------------------------------------------------------------------
    // Library data, search, icon cache, and background workers
    // -------------------------------------------------------------------------

    pub fn refresh(&mut self) -> Result<()> {
        if let Some(initial) = self.initial.take() {
            self.collections = initial.collections;
            self.entries = initial.entries;
            self.has_icon = initial.has_icon;
            self.icon_revs
                .extend(self.has_icon.iter().map(|&id| (id, 1)));
            self.rebuild_derived_library_state();
        } else {
            let collections = self.store.collections()?;
            let (entries, has_icon, dirty_icons, all_dirty) = self.store.entries_meta()?;
            self.apply_library_snapshot(collections, entries, has_icon, dirty_icons, all_dirty);
        }
        Ok(())
    }

    /// Swaps a validated library snapshot into memory and rebuilds derived indices without
    /// touching SQLite.
    pub(crate) fn apply_library_snapshot(
        &mut self,
        collections: Vec<Collection>,
        entries: Vec<Entry>,
        has_icon: HashSet<i64>,
        dirty_icons: HashSet<i64>,
        all_dirty: bool,
    ) {
        self.collections = collections;
        self.entries = entries;
        self.has_icon = has_icon;
        if all_dirty {
            self.icon_store.retain_pairs(&HashSet::new());
            self.icon_revs.clear();
            self.icon_rev_counter = self.icon_rev_counter.wrapping_add(1).max(1);
            self.icon_revs
                .extend(self.has_icon.iter().map(|&id| (id, self.icon_rev_counter)));
        } else {
            for id in dirty_icons {
                self.icon_store.remove_all(&id);
                if self.has_icon.contains(&id) {
                    self.bump_icon_rev(id);
                }
            }
            self.icon_revs.retain(|id, _| self.has_icon.contains(id));
            for &id in &self.has_icon {
                self.icon_revs.entry(id).or_insert_with(|| {
                    self.icon_rev_counter = self.icon_rev_counter.wrapping_add(1).max(1);
                    self.icon_rev_counter
                });
            }
        }
        self.rebuild_derived_library_state();
        self.library_mutation_seq = self.library_mutation_seq.wrapping_add(1);
    }

    fn rebuild_derived_library_state(&mut self) {
        self.search_dirty = true;
        let ids: HashSet<_> = self.entries.iter().map(|e| e.id).collect();
        self.icon_store.retain(&ids);
        self.icon_index = self
            .entries
            .iter()
            .enumerate()
            .map(|(index, e)| {
                let fingerprint = self.icon_revs.get(&e.id).copied().unwrap_or(0);
                (e.id, IconKey { fingerprint, index })
            })
            .collect();
        let parents: HashMap<i64, &str> = self
            .collections
            .iter()
            .filter(|c| c.parent_id.is_none())
            .map(|c| (c.id, c.name.as_str()))
            .collect();
        self.collection_names = self
            .collections
            .iter()
            .map(|c| {
                let name = match c.parent_id.and_then(|id| parents.get(&id)) {
                    Some(parent) => format!("{parent} / {}", c.name),
                    None => c.name.clone(),
                };
                (c.id, name)
            })
            .collect();
        self.browsing.selected.retain(|id| ids.contains(id));
        self.recent.retain(|id| ids.contains(id));
        let categories: HashSet<_> = self
            .collections
            .iter()
            .filter(|c| c.parent_id.is_some())
            .map(|c| c.id)
            .collect();
        self.browsing.collapsed.retain(|id| categories.contains(id));
        self.rebuild_navigation();
        if self.main_view.search_open {
            self.refresh_search_results();
        }
    }

    pub fn report_refresh(&mut self, app: &AppControl<'_>) {
        if let Err(e) = self.refresh() {
            self.status(e);
        }
        self.update_visible_icons(app);
    }

    pub fn rebuild_navigation(&mut self) {
        if !self
            .collections
            .iter()
            .any(|c| c.id == self.group && c.parent_id.is_none())
            && let Some(first_group) = self.collections.iter().find(|c| c.parent_id.is_none())
        {
            self.group = first_group.id;
        }
        if !self
            .collections
            .iter()
            .any(|c| c.id == self.collection && c.parent_id == Some(self.group))
            && let Some(first_cat) = self
                .collections
                .iter()
                .find(|c| c.parent_id == Some(self.group))
        {
            self.collection = first_cat.id;
        }
    }

    pub fn refresh_search_results(&mut self) {
        if !self.main_view.search_open {
            self.search_results.clear();
            return;
        }
        let query = self.main_view.search_query.trim().to_string();
        let scope = if self.settings.hide_category_rail
            && self.main_view.search_scope == SearchScope::Category
        {
            SearchScope::Group
        } else {
            self.main_view.search_scope
        };
        let includes = scope.category_filter(&self.collections, self.group, self.collection);
        if query.is_empty() {
            self.search_results = self
                .recent
                .iter()
                .copied()
                .filter(|id| {
                    self.icon_index
                        .get(id)
                        .and_then(|slot| self.entries.get(slot.index))
                        .is_some_and(|e| includes(e.collection_id))
                })
                .collect();
        } else {
            if self.search_dirty {
                self.search_index.sync(&self.entries);
                self.search_dirty = false;
            }
            self.search_results =
                self.search_index
                    .query_filtered(&query, &self.entries, |entry| includes(entry.collection_id));
        }
        if !self.search_results.contains(&self.main_view.selected_id) {
            self.main_view.selected_id = if query.is_empty() {
                0
            } else {
                self.search_results.first().copied().unwrap_or(0)
            };
        }
    }

    pub fn visible_entry_ids(&self) -> Vec<i64> {
        if self.settings.hide_category_rail {
            let group_cats: Vec<i64> = self
                .collections
                .iter()
                .filter(|c| c.parent_id == Some(self.group))
                .map(|c| c.id)
                .collect();
            let headers = group_cats.len() > 1;
            let mut out = Vec::new();
            for cat_id in group_cats {
                if headers && self.browsing.collapsed.contains(&cat_id) {
                    continue;
                }
                out.extend(
                    self.entries
                        .iter()
                        .filter(|e| e.collection_id == cat_id)
                        .map(|e| e.id),
                );
            }
            out
        } else {
            self.entries
                .iter()
                .filter(|e| e.collection_id == self.collection)
                .map(|e| e.id)
                .collect()
        }
    }

    pub fn update_visible_icons(&mut self, app: &AppControl<'_>) -> bool {
        self.update_visible_icons_with_prefetched(app, &HashMap::new())
    }

    fn update_visible_icons_with_prefetched(
        &mut self,
        app: &AppControl<'_>,
        prefetched: &HashMap<i64, Vec<u8>>,
    ) -> bool {
        if !self.is_main_visible(app) && self.visible_icons.is_empty() {
            return false;
        }
        let scale = self.main_effective_scale.max(0.5);
        let grid_edge = icons::target_physical_edge(self.grid_icon_logical_px(), scale);
        let search_edge = icons::target_physical_edge(24, scale);
        let mut visible_pairs = HashSet::new();
        for id in self.visible_entry_ids().into_iter().take(256) {
            visible_pairs.insert((id, grid_edge));
        }
        if self.main_view.search_open {
            for &id in self.search_results.iter().take(128) {
                visible_pairs.insert((id, search_edge));
            }
        }
        let changed = self
            .icon_store
            .drain_pairs(&self.icon_index, &visible_pairs);
        let mut missing_pairs = Vec::new();
        let mut missing_ids_set = HashSet::new();
        let mut ready_pairs = Vec::new();
        for &(id, edge) in &visible_pairs {
            if !self.has_icon.contains(&id) {
                self.icon_store.remove_all(&id);
                continue;
            }
            if let Some(&IconKey { fingerprint, .. }) = self.icon_index.get(&id)
                && missing_pairs.len() + ready_pairs.len() < self.icon_store.available_slots()
                && !self.icon_store.touch_or_pending_for(id, fingerprint, edge)
            {
                if prefetched.contains_key(&id) {
                    ready_pairs.push((id, edge));
                } else {
                    missing_pairs.push((id, edge));
                    missing_ids_set.insert(id);
                }
            }
        }
        for (id, edge) in ready_pairs {
            if let Some(bytes) = prefetched.get(&id)
                && let Some(&IconKey { fingerprint, .. }) = self.icon_index.get(&id)
            {
                self.icon_store
                    .request_owned_for(id, fingerprint, edge, bytes.clone());
            }
        }
        if !missing_ids_set.is_empty() {
            let missing_ids: Vec<i64> = missing_ids_set.into_iter().collect();
            if let Ok(icons) = self.store.icon_bytes_batch(&missing_ids) {
                let by_id: HashMap<i64, Vec<u8>> = icons.into_iter().collect();
                for (id, edge) in missing_pairs {
                    if let Some(bytes) = by_id.get(&id)
                        && let Some(&IconKey { fingerprint, .. }) = self.icon_index.get(&id)
                    {
                        self.icon_store
                            .request_owned_for(id, fingerprint, edge, bytes.clone());
                    }
                }
            }
        }
        let pairs_changed = visible_pairs != self.visible_icons;
        self.visible_icons = visible_pairs;
        !changed.is_empty() || pairs_changed
    }

    fn bump_icon_rev(&mut self, id: i64) -> u64 {
        self.icon_rev_counter = self.icon_rev_counter.wrapping_add(1).max(1);
        self.icon_revs.insert(id, self.icon_rev_counter);
        self.icon_rev_counter
    }

    pub fn replace_icon(&mut self, id: i64, icon: Vec<u8>) -> bool {
        if !self.icon_index.contains_key(&id) {
            return false;
        }
        if let Err(error) = self.store.save_icon(id, &icon) {
            self.status(error);
            return false;
        }
        self.store.clear_dirty_icon(id);
        let revision = if icon.is_empty() {
            self.has_icon.remove(&id);
            self.icon_revs.remove(&id);
            0
        } else {
            self.has_icon.insert(id);
            self.bump_icon_rev(id)
        };
        if let Some(key) = self.icon_index.get_mut(&id) {
            key.fingerprint = revision;
        }
        self.icon_store.remove_all(&id);
        self.library_mutation_seq = self.library_mutation_seq.wrapping_add(1);
        true
    }

    /// Startup icon backfill: strictly offline-first (NEVER fetches `Target::Url` favicons).
    pub fn start_initial_icon_backfill(&self) {
        let wanted: Vec<_> = self
            .entries
            .iter()
            .filter(|e| {
                !self.has_icon.contains(&e.id)
                    && !matches!(
                        e.target,
                        Target::Url { .. } | Target::SystemAction { .. } | Target::Keystroke { .. }
                    )
            })
            .map(|e| (e.id, e.target.clone()))
            .collect();
        self.fill_icons(wanted);
    }

    pub fn fill_icons(&self, wanted: Vec<(i64, Target)>) {
        let wanted = wanted
            .into_iter()
            .map(|(id, target)| (id, target, None))
            .collect();
        self.fill_icons_with_sources(wanted);
    }

    /// Extracts icons on a background thread and commits batches through a dedicated writer
    /// connection guarded by `data_epoch_atomic` and `(id, dup_key, length(icon) = 0)`.
    pub fn fill_icons_with_sources(&self, wanted: Vec<(i64, Target, Option<PathBuf>)>) {
        if wanted.is_empty() {
            return;
        }
        let base = self.data_dir.clone();
        let db_path = self.data_dir.join("raptim.db");
        let epoch = self.data_epoch;
        let epoch_atomic = Arc::clone(&self.data_epoch_atomic);
        let sink = self.events.clone();
        std::thread::spawn(move || {
            let mut writer: Option<Store> = None;
            let mut batch = Vec::new();
            for (id, target, source) in wanted {
                if epoch_atomic.load(Ordering::Acquire) != epoch {
                    return;
                }
                let icon = source
                    .as_deref()
                    .map(platform::shell_icon)
                    .filter(|bytes| !bytes.is_empty())
                    .unwrap_or_else(|| platform::icon_for(&target, &base));
                if !icon.is_empty() {
                    batch.push((id, target, icon));
                }
                if batch.len() >= 16
                    && !flush_icon_batch(
                        &mut writer,
                        &db_path,
                        &sink,
                        epoch,
                        &epoch_atomic,
                        &mut batch,
                    )
                {
                    return;
                }
            }
            if !batch.is_empty() {
                let _ = flush_icon_batch(
                    &mut writer,
                    &db_path,
                    &sink,
                    epoch,
                    &epoch_atomic,
                    &mut batch,
                );
            }
        });
    }

    // -------------------------------------------------------------------------
    // Native Fluent context menu integration & routing
    // -------------------------------------------------------------------------

    fn menu_context(&self, kind: i32, id: i64) -> MenuContext {
        let selected = self
            .icon_index
            .get(&id)
            .and_then(|key| self.entries.get(key.index));
        let destinations = self
            .collections
            .iter()
            .filter_map(|c| Some((c, c.parent_id?)))
            .map(|(c, parent)| MenuDestination {
                id: c.id as i32,
                name: c.name.clone(),
                parent: parent as i32,
                holds_entry: selected.is_some_and(|entry| entry.collection_id == c.id),
                linked: self.settings.is_linked_category(c.id),
            })
            .collect();
        let linked_target = match kind {
            1 => selected.is_some_and(|e| self.settings.is_linked_category(e.collection_id)),
            3 => self.settings.is_linked_category(id),
            4 => {
                let target_cat = if id > 0 {
                    self.category_for(id)
                } else {
                    self.collection
                };
                self.settings.is_linked_category(target_cat)
            }
            _ => false,
        };
        let (target, can_move_up, can_move_down) = match kind {
            1 => match selected {
                Some(entry) => {
                    let ids: Vec<i64> = self
                        .entries
                        .iter()
                        .filter(|s| s.collection_id == entry.collection_id)
                        .map(|s| s.id)
                        .collect();
                    let (up, down) = movement(&ids, id);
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
            2 | 3 => match self.collections.iter().find(|c| c.id == id) {
                Some(col) => {
                    let ids: Vec<i64> = self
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
            _ => (None, false, false),
        };
        let view = self.effective_view();
        MenuContext {
            target,
            list_view: view.list_view,
            compact_list: view.compact_list,
            tile_view: view.tile_view,
            show_icon_labels: view.show_icon_labels,
            hide_category_rail: self.settings.hide_category_rail,
            icon_size: i32::from(view.icon_size),
            batch_blocked: self.editor_state.open || self.importing || self.file_dialog_open(),
            can_move_up,
            can_move_down,
            linked_target,
            groups: self
                .collections
                .iter()
                .filter(|c| c.parent_id.is_none())
                .map(|c| MenuNode {
                    id: c.id as i32,
                    name: c.name.clone(),
                })
                .collect(),
            destinations,
        }
    }

    pub fn open_native_menu(&mut self, kind: i32, id: i64, app: &mut AppControl<'_>) {
        if !self.allowed(ShowSource::NativeMenu, app) {
            return;
        }
        let hwnd = self.main_hwnd(app);
        if hwnd == 0 {
            return;
        }
        let ctx = self.menu_context(kind, id);
        let items = menus::tree(kind, &ctx);
        if items.is_empty() {
            return;
        }
        let entry_name = self
            .entries
            .iter()
            .find(|e| e.id == id)
            .map(|e| e.name.clone())
            .unwrap_or_default();
        self.main_view.more_open = true;
        let selected =
            shell::show_fluent_menu(hwnd, &items, self.main_effective_scale, self.is_dark());
        self.main_view.more_open = false;
        let Some(command) = selected else {
            return;
        };

        if kind == 4 {
            let target_cat = if id > 0 { id } else { self.collection };
            match command {
                53 => {
                    self.handle_linked_folder_action(target_cat, 1, app);
                    return;
                }
                54 => {
                    self.handle_linked_folder_action(target_cat, 2, app);
                    return;
                }
                40 if id > 0 && self.settings.hide_category_rail => {
                    self.collection = self.category_for(id);
                    self.open_editor(0, app);
                    return;
                }
                41 if id > 0 && self.settings.hide_category_rail => {
                    self.dialog_in(DialogKind::AddFiles, target_cat, app);
                    return;
                }
                47 if id > 0 && self.settings.hide_category_rail => {
                    self.tools_state.discover_collection = self.category_for(id);
                    self.handle_ui_command(UiCommand::OpenDiscover, app);
                    return;
                }
                _ => {}
            }
        }

        match menus::region(kind, command) {
            Some(Region::Manage) => match command {
                30 => self.main_view.batch_mode = !self.main_view.batch_mode,
                40 => self.open_editor(0, app),
                41 => self.dialog_in(DialogKind::AddFiles, self.collection, app),
                42..=45 => self.apply_view_mode(command as i32 - 42, app),
                46 => self.handle_ui_command(UiCommand::SortCurrentScope, app),
                47 => self.handle_ui_command(UiCommand::OpenDiscover, app),
                48 => self.apply_view_mode(4, app),
                49 => self.apply_view_mode(5, app),
                50 => self.handle_collection_action(0, 1, 0, app),
                51 | 52 => self.apply_view_mode(command as i32 - 45, app),
                55 => self.apply_view_mode(8, app),
                56 => self.apply_view_mode(9, app),
                _ => {}
            },
            Some(Region::App) => match command {
                1 => {
                    self.open_settings(Some(3), app);
                    self.dialog_in(DialogKind::BackupDatabase, self.collection, app);
                }
                2 => {
                    self.open_settings(Some(3), app);
                    self.dialog_in(DialogKind::RestoreBackup, self.collection, app);
                }
                3 => self.handle_ui_command(UiCommand::OpenBroken, app),
                4 => self.handle_ui_command(UiCommand::OpenDataDir, app),
                5 => self.restore_main_position(app),
                6 | 7 => self.handle_ui_command(UiCommand::OpenConversion(command == 6), app),
                8 => self.open_settings(None, app),
                9 => self.request_quit(app),
                10 => self.handle_ui_command(UiCommand::OpenImport, app),
                _ => {}
            },
            Some(Region::Item) => {
                let target_dest = |base: u32| {
                    ctx.destinations
                        .get((command - base) as usize)
                        .map(|d| i64::from(d.id))
                };
                match command {
                    1 => self.launch_entry(id, false, false, app),
                    2 => self.handle_item_action(id, 0, app),
                    3 => self.handle_item_action(id, 1, app),
                    4 => self.open_editor(id, app),
                    11 => self.handle_item_action(id, 7, app),
                    12..=15 => self.handle_item_action(id, command as i32 - 9, app),
                    6 | 7 => self.convert_entry_path(id, command == 6, app),
                    8 | 9 => self.handle_ui_command(
                        UiCommand::MoveEntry {
                            id,
                            direction: if command == 8 { -1 } else { 1 },
                        },
                        app,
                    ),
                    10 => self.main_view.confirm_delete = Some((id, entry_name)),
                    _ if command >= menus::COPY_BASE => {
                        if let Some(dest) = target_dest(menus::COPY_BASE) {
                            self.handle_ui_command(
                                UiCommand::CopyEntryTo {
                                    id,
                                    destination: dest,
                                },
                                app,
                            );
                        }
                    }
                    _ if command >= menus::MOVE_BASE => {
                        if let Some(dest) = target_dest(menus::MOVE_BASE) {
                            self.handle_ui_command(
                                UiCommand::MoveEntryTo {
                                    id,
                                    destination: dest,
                                },
                                app,
                            );
                        }
                    }
                    _ => {}
                }
            }
            Some(Region::Collection) => match command {
                1 => self.handle_collection_action(id, if kind == 2 { 0 } else { 1 }, 0, app),
                2 => self.handle_collection_action(id, 1, 0, app),
                3 => self.handle_collection_action(id, 2, 0, app),
                4 | 5 => {
                    self.handle_collection_action(id, 5, if command == 4 { -1 } else { 1 }, app)
                }
                6 => self.handle_collection_action(id, 3, 0, app),
                7 => self.handle_linked_folder_action(id, 0, app),
                8 => self.handle_linked_folder_action(id, 1, app),
                9 => self.handle_linked_folder_action(id, 2, app),
                10 => self.handle_linked_folder_action(id, 3, app),
                n if n >= menus::MOVE_BASE => {
                    if let Some(group) = ctx.groups.get((n - menus::MOVE_BASE) as usize) {
                        self.handle_collection_action(id, 4, i64::from(group.id), app);
                    }
                }
                _ => {}
            },
            None => diagnostics::error("menu-unrouted", &format!("kind {kind} command {command}")),
        }
    }

    fn apply_view_mode(&mut self, mode: i32, app: &AppControl<'_>) {
        if matches!(mode, 6 | 7) && self.settings.hide_category_rail {
            let categories: Vec<i64> = self
                .collections
                .iter()
                .filter(|c| c.parent_id == Some(self.group))
                .map(|c| c.id)
                .collect();
            for id in categories {
                if mode == 6 {
                    self.browsing.collapsed.remove(&id);
                } else {
                    self.browsing.collapsed.insert(id);
                }
            }
            self.update_visible_icons(app);
            return;
        }
        let mut settings = self.settings.clone();
        let target = self.active_view_collection();
        let mut view = settings.view_for(target);
        match mode {
            3 | 4 => {
                view.list_view = true;
                view.compact_list = mode == 4;
                view.tile_view = false;
            }
            0..=2 => {
                view.icon_size = mode as u8;
                view.list_view = false;
                view.tile_view = false;
            }
            5 => settings.hide_category_rail = !settings.hide_category_rail,
            8 => view.show_icon_labels = !view.show_icon_labels,
            9 => {
                view.list_view = false;
                view.tile_view = true;
            }
            _ => return,
        }
        if matches!(mode, 0..=4 | 8 | 9) {
            settings.set_view_for(target, view);
        }
        match self.store.save_settings(&settings) {
            Ok(()) => {
                self.settings = settings;
                self.update_visible_icons(app);
            }
            Err(e) => self.status(e),
        }
    }

    fn convert_entry_path(&mut self, id: i64, relative: bool, app: &AppControl<'_>) {
        if let Some(original) = self.entries.iter().find(|e| e.id == id).cloned() {
            match paths::convert_target(&original.target, &self.data_dir, relative) {
                Ok(target) => {
                    let mut entry = original.clone();
                    entry.target = target;
                    if let Err(e) = self
                        .store
                        .update_targets_checked(&[entry], std::slice::from_ref(&original))
                    {
                        self.status(e);
                    }
                    self.report_refresh(app);
                }
                Err(e) => self.status(e),
            }
        }
    }

    fn handle_item_action(&mut self, id: i64, action: i32, app: &mut AppControl<'_>) {
        let Some(entry) = self.entries.iter().find(|e| e.id == id).cloned() else {
            return;
        };
        match action {
            0 => {
                let path = paths::absolute(entry.target.value(), &self.data_dir);
                let sink = self.events.clone();
                std::thread::spawn(move || {
                    if let Err(error) = platform::reveal_file(&path) {
                        sink.send(AppEvent::Native(NativeSignal::StatusMessage(error), 0));
                    }
                });
            }
            1 => {
                if let Err(error) = platform::set_clipboard_text(entry.target.value()) {
                    self.status(error);
                } else {
                    self.status(i18n::t("已复制", "Copied"));
                }
            }
            3 => self.launch_entry(id, true, true, app),
            4 => {
                let path = paths::absolute(entry.target.value(), &self.data_dir);
                let hwnd = self.main_hwnd(app);
                if let Err(error) = shell::shell_context_menu(hwnd, &path) {
                    self.status(error);
                }
            }
            5 => {
                let target = paths::resolve_for_shell(&entry.target, &self.data_dir);
                let name = entry.name.clone();
                let sink = self.events.clone();
                std::thread::spawn(move || {
                    let msg = match platform::desktop_shortcut(&name, &target) {
                        Ok(_path) => {
                            i18n::t("已创建桌面快捷方式", "Desktop shortcut created").into()
                        }
                        Err(err) => err,
                    };
                    sink.send(AppEvent::Native(NativeSignal::StatusMessage(msg), 0));
                });
            }
            6 => {
                let epoch = self.data_epoch;
                let key = entry.target.duplicate_key();
                let old_rev = self.icon_revs.get(&id).copied().unwrap_or(0);
                let target = entry.target.clone();
                let base = self.data_dir.clone();
                let sink = self.events.clone();
                std::thread::spawn(move || {
                    let new_icon = platform::icon_for(&target, &base);
                    sink.send(AppEvent::RefreshIconReady {
                        epoch,
                        id,
                        key,
                        old_rev,
                        new_icon,
                    });
                });
            }
            7 => {
                self.dialog_in(DialogKind::RelocateTarget, self.collection, app);
            }
            _ => {}
        }
    }

    fn handle_collection_action(
        &mut self,
        id: i64,
        action: i32,
        target: i64,
        app: &mut AppControl<'_>,
    ) {
        if !self.allowed(ShowSource::Editor, app) {
            return;
        }
        let source = self.collections.iter().find(|c| c.id == id).cloned();
        self.main_view.inline_error.clear();
        match action {
            0 | 1 => {
                self.main_view.inline_kind = if action == 0 { 3 } else { 4 };
                self.main_view.inline_id = source
                    .as_ref()
                    .map_or(self.group, |c| c.parent_id.unwrap_or(c.id));
                self.main_view.inline_text.clear();
            }
            2 => {
                if let Some(c) = source {
                    self.main_view.inline_kind = 1;
                    self.main_view.inline_id = id;
                    self.main_view.inline_text = c.name;
                }
            }
            3 => {
                if let Some(c) = source {
                    let empty = !self.entries.iter().any(|e| e.collection_id == c.id)
                        && !self.collections.iter().any(|d| d.parent_id == Some(c.id));
                    if empty {
                        if let Err(e) = self.store.delete_collection(c.id) {
                            self.status(e);
                        } else {
                            self.report_refresh(app);
                        }
                    } else {
                        self.status(i18n::t(
                            "该分组/分类下仍有内容，请先移出项目",
                            "Collection is not empty; move items out first",
                        ));
                    }
                }
            }
            4 => {
                if let Some(c) = source
                    && c.parent_id.is_some()
                {
                    if let Err(e) = self
                        .store
                        .save_collection(Some(c.id), Some(target), &c.name)
                    {
                        self.status(e);
                    }
                    self.report_refresh(app);
                }
            }
            5 => {
                if let Some(c) = source {
                    let siblings: Vec<i64> = self
                        .collections
                        .iter()
                        .filter(|d| d.parent_id == c.parent_id)
                        .map(|d| d.id)
                        .collect();
                    if let Some(i) = siblings.iter().position(|d| *d == c.id) {
                        let result = if target < 0 && i > 0 {
                            self.store.reorder_collection(c.id, siblings[i - 1])
                        } else if target > 0 && i + 1 < siblings.len() {
                            self.store.reorder_collection(siblings[i + 1], c.id)
                        } else {
                            Ok(())
                        };
                        if let Err(e) = result {
                            self.status(e);
                        }
                        self.report_refresh(app);
                    }
                }
            }
            _ => {}
        }
    }

    fn finish_inline(&mut self, app: &AppControl<'_>) {
        let kind = self.main_view.inline_kind;
        if kind == 0 {
            return;
        }
        let id = self.main_view.inline_id;
        let name = self.main_view.inline_text.clone();
        let result = match kind {
            1 => self
                .collections
                .iter()
                .find(|c| c.id == id)
                .cloned()
                .ok_or_else(|| {
                    Error::Invalid(i18n::t("分类已不存在", "Category no longer exists").into())
                })
                .and_then(|c| self.store.save_collection(Some(id), c.parent_id, &name)),
            3 => self.store.save_collection(None, None, &name),
            _ => self.store.save_collection(None, Some(id), &name),
        };
        match result {
            Ok(created) => {
                if kind == 3 {
                    self.group = created;
                    self.collection = created;
                }
                if kind == 4 {
                    self.group = id;
                    self.collection = created;
                }
                self.main_view.inline_kind = 0;
                self.main_view.inline_error.clear();
                self.report_refresh(app);
            }
            Err(e) => self.main_view.inline_error = e.to_string(),
        }
    }

    fn step_group(&mut self, step: i32, app: &AppControl<'_>) {
        let groups: Vec<i64> = self
            .collections
            .iter()
            .filter(|c| c.parent_id.is_none())
            .map(|c| c.id)
            .collect();
        if groups.len() <= 1 {
            return;
        }
        let current = groups.iter().position(|&g| g == self.group).unwrap_or(0);
        let next = if step >= 0 {
            (current + 1) % groups.len()
        } else {
            (current + groups.len() - 1) % groups.len()
        };
        self.group = groups[next];
        self.collection = self
            .browsing
            .group_categories
            .get(&self.group)
            .copied()
            .unwrap_or(self.group);
        self.rebuild_navigation();
        self.update_visible_icons(app);
        self.sync_visible_linked_categories(false);
    }

    fn step_category(&mut self, step: i32, app: &AppControl<'_>) {
        let Some(category) =
            step_category_in_group(&self.collections, self.group, self.collection, step)
        else {
            return;
        };
        self.collection = category;
        self.browsing.group_categories.insert(self.group, category);
        if !self.main_view.batch_mode {
            self.browsing.clear_selection();
        }
        self.rebuild_navigation();
        self.update_visible_icons(app);
        self.sync_visible_linked_categories(false);
    }

    // -------------------------------------------------------------------------
    // Dialogs, file import queue, and linked-folder syncing
    // -------------------------------------------------------------------------

    pub fn dialog_in(&mut self, kind: DialogKind, destination: i64, app: &mut AppControl<'_>) {
        if self.file_dialog_open() || !self.allowed(ShowSource::Settings, app) {
            return;
        }
        if kind == DialogKind::AddFiles && self.settings.is_linked_category(destination) {
            self.status(i18n::t(
                "关联文件夹分类为只读镜像，请直接将文件放入对应文件夹",
                "Linked folder category is a read-only mirror; place files directly in the folder",
            ));
            return;
        }
        if kind == DialogKind::RestoreBackup {
            self.restore_generation = self.restore_generation.wrapping_add(1);
            self.pending_import = None;
            self.settings_state.restore_confirm = false;
        }
        self.file_dialog_kind = Some(kind);
        self.user_summon_edge(app);
        self.apply_main_topmost(self.wants_topmost(), app);
        self.dialog_collection = destination;
        let sink = self.events.clone();
        std::thread::spawn(move || {
            struct PanicReset(Option<EventSink>);
            impl Drop for PanicReset {
                fn drop(&mut self) {
                    if let Some(sink) = self.0.take() {
                        sink.send(AppEvent::Callback(Box::new(|app| {
                            app.file_dialog_kind = None;
                            app.focus_hide.reset();
                            app.edge_since = Instant::now();
                            app.defer_control(|app, ctrl| {
                                app.restore_topmost_after_dialog(ctrl);
                                app.evaluate(ctrl);
                                app.schedule_interaction(ctrl);
                                app.sync_poll_timer(ctrl);
                            });
                        })));
                    }
                }
            }
            let mut guard = PanicReset(Some(sink.clone()));
            if kind == DialogKind::AddFiles {
                let files = platform::pick_files();
                guard.0 = None;
                sink.send(AppEvent::FilesPicked(files));
                return;
            }
            let path = match kind {
                DialogKind::EditorTarget | DialogKind::RelocateTarget => platform::pick_file(None),
                DialogKind::ProtectedApp => {
                    platform::pick_file(Some((i18n::t("程序", "Programs"), &["exe"])))
                }
                DialogKind::BackupDatabase => platform::save_file(
                    Some((i18n::t("Raptim 备份", "Raptim backup"), &["db"])),
                    "raptim-backup.db",
                ),
                DialogKind::EditorWorkingDir | DialogKind::LinkFolder => platform::pick_folder(),
                DialogKind::RestoreBackup => platform::pick_file(Some((
                    i18n::t("Raptim 备份", "Raptim backup"),
                    &["db", "json"],
                ))),
                DialogKind::EditorIcon | DialogKind::EditorPeIcon => platform::pick_file(None),
                DialogKind::AddFiles => unreachable!(),
            };
            let value = path
                .map(|p| p.to_string_lossy().to_string())
                .unwrap_or_default();
            guard.0 = None;
            sink.send(AppEvent::FileSelected { kind, value });
        });
    }

    fn handle_file_selected(
        &mut self,
        kind: DialogKind,
        value: String,
        app: &AppControl<'_>,
    ) -> Result<()> {
        if value.is_empty() {
            return Ok(());
        }
        let path = PathBuf::from(&value);
        match kind {
            DialogKind::BackupDatabase => {
                let database = self.data_dir.join("raptim.db");
                let sink = self.events.clone();
                std::thread::spawn(move || {
                    let result = platform::dialogs::write_backup_atomic(&path, &database)
                        .map_err(|error| error.to_string());
                    sink.send(AppEvent::BackupFinished(result));
                });
            }
            DialogKind::RestoreBackup => {
                let generation = self.restore_generation;
                let base = self.data_dir.clone();
                let sink = self.events.clone();
                self.settings_state.status = i18n::t("正在校验备份…", "Checking backup…").into();
                std::thread::spawn(move || {
                    let result = PreparedRestore::open(&path, &base)
                        .map(Box::new)
                        .map_err(|e| e.to_string());
                    sink.send(AppEvent::RestorePrepared { generation, result });
                });
            }
            DialogKind::LinkFolder => {
                let cat_id = self.dialog_collection;
                match self.store.set_linked_folder(cat_id, Some(value), false) {
                    Ok(mut settings) => {
                        paths::resolve_protected_apps(&mut settings, &self.data_dir);
                        self.settings = settings;
                        self.report_refresh(app);
                        self.clear_linked_sync_throttle(cat_id);
                        self.sync_linked_category(cat_id, true);
                    }
                    Err(e) => self.status(e),
                }
            }
            _ => {}
        }
        Ok(())
    }

    fn queue_files(
        &mut self,
        paths: Vec<PathBuf>,
        collection: i64,
        app: &AppControl<'_>,
    ) -> Result<()> {
        let overflow = self.pending_files.len() + paths.len() > 500;
        let capacity = 501usize.saturating_sub(self.pending_files.len());
        self.pending_files
            .extend(paths.into_iter().take(capacity).map(|p| (p, collection)));
        self.last_drop = Instant::now();
        self.sync_poll_timer(app);
        if overflow {
            return Err(Error::Invalid(
                i18n::t(
                    "每次最多添加 500 项，请分批拖入",
                    "You can add at most 500 items at once; drop in smaller batches",
                )
                .into(),
            ));
        }
        Ok(())
    }

    fn process_files(&mut self) {
        if self.importing
            || self.pending_files.is_empty()
            || self.last_drop.elapsed() < Duration::from_millis(120)
        {
            return;
        }
        self.importing = true;
        self.status(i18n::t("正在读取文件…", "Reading files…"));
        let paths = std::mem::take(&mut self.pending_files);
        let sink = self.events.clone();
        std::thread::spawn(move || {
            let result = importing::file_entries(paths).map_err(|e| e.to_string());
            sink.send(AppEvent::FilesReady(result));
        });
    }

    pub(crate) fn clear_linked_sync_throttle(&mut self, cat_id: i64) {
        self.linked_sync_inflight.remove(&cat_id);
        self.linked_sync_last.remove(&cat_id);
    }

    fn next_linked_sync_gen(&mut self, collection_id: i64) -> u64 {
        self.linked_sync_seq = self.linked_sync_seq.wrapping_add(1);
        let generation = self.linked_sync_seq;
        self.linked_sync_gen.insert(collection_id, generation);
        generation
    }

    fn handle_linked_folder_action(&mut self, cat_id: i64, action: i32, app: &mut AppControl<'_>) {
        match action {
            0 => self.dialog_in(DialogKind::LinkFolder, cat_id, app),
            1 => self.sync_linked_category(cat_id, true),
            2 => {
                let Some(raw) = self.settings.linked_folder(cat_id) else {
                    return;
                };
                let abs = paths::absolute(raw, &self.data_dir);
                let sink = self.events.clone();
                std::thread::spawn(move || {
                    if let Err(e) = platform::launch(&Target::Folder {
                        path: abs.to_string_lossy().into_owned(),
                    }) {
                        sink.send(AppEvent::Native(
                            NativeSignal::StatusMessage(e.message()),
                            0,
                        ));
                    }
                });
            }
            3 => {
                if !self.settings.is_linked_category(cat_id) {
                    return;
                }
                match self.store.set_linked_folder(cat_id, None, true) {
                    Ok(mut settings) => {
                        paths::resolve_protected_apps(&mut settings, &self.data_dir);
                        self.settings = settings;
                        self.linked_sync_gen.remove(&cat_id);
                        self.linked_sync_inflight.remove(&cat_id);
                        self.linked_sync_last.remove(&cat_id);
                        self.report_refresh(app);
                        self.status(i18n::t(
                            "已取消文件夹关联并清空镜像列表（原文件保留）",
                            "Folder link removed and mirrored list cleared (original files untouched)",
                        ));
                    }
                    Err(e) => self.status(e),
                }
            }
            _ => {}
        }
    }

    fn sync_linked_category(&mut self, collection_id: i64, manual: bool) {
        const COOLDOWN: Duration = Duration::from_millis(1500);
        let Some(raw_path) = self
            .settings
            .linked_folder(collection_id)
            .map(str::to_owned)
        else {
            return;
        };
        if self.linked_sync_inflight.contains(&collection_id) {
            return;
        }
        let now = Instant::now();
        if !manual
            && self
                .linked_sync_last
                .get(&collection_id)
                .is_some_and(|prev| now.duration_since(*prev) < COOLDOWN)
        {
            return;
        }
        let epoch = self.data_epoch;
        let generation = self.next_linked_sync_gen(collection_id);
        self.linked_sync_inflight.insert(collection_id);
        self.linked_sync_last.insert(collection_id, now);
        let abs_dir = paths::absolute(&raw_path, &self.data_dir);
        let relative_base = self.settings.relative_paths.then(|| self.data_dir.clone());
        let sink = self.events.clone();
        std::thread::spawn(move || {
            let result =
                importing::scan_linked_folder(&abs_dir, collection_id, relative_base.as_deref())
                    .map_err(|e| e.to_string());
            sink.send(AppEvent::LinkedFolderScanned {
                epoch,
                generation,
                collection_id,
                path: raw_path,
                manual,
                result,
            });
        });
    }

    fn sync_visible_linked_categories(&mut self, manual: bool) {
        if self.settings.linked_folders.is_empty() {
            return;
        }
        if self.settings.hide_category_rail {
            let targets: Vec<i64> = self
                .collections
                .iter()
                .filter(|c| {
                    c.parent_id == Some(self.group)
                        && self.settings.is_linked_category(c.id)
                        && !self.browsing.collapsed.contains(&c.id)
                })
                .map(|c| c.id)
                .collect();
            for id in targets {
                self.sync_linked_category(id, manual);
            }
        } else if self.settings.is_linked_category(self.collection) {
            self.sync_linked_category(self.collection, manual);
        }
    }

    pub fn sync_all_linked_categories(&mut self) {
        if self.settings.linked_folders.is_empty() {
            return;
        }
        let now = Instant::now();
        let epoch = self.data_epoch;
        let links = self.settings.linked_folders.clone();
        let mut jobs = Vec::new();
        for link in links {
            if self.linked_sync_inflight.insert(link.collection_id) {
                let generation = self.next_linked_sync_gen(link.collection_id);
                self.linked_sync_last.insert(link.collection_id, now);
                jobs.push((
                    generation,
                    link.collection_id,
                    link.path.clone(),
                    paths::absolute(&link.path, &self.data_dir),
                ));
            }
        }
        if jobs.is_empty() {
            return;
        }
        let relative_base = self.settings.relative_paths.then(|| self.data_dir.clone());
        let sink = self.events.clone();
        std::thread::spawn(move || {
            for (generation, collection_id, raw_path, abs_dir) in jobs {
                let result = importing::scan_linked_folder(
                    &abs_dir,
                    collection_id,
                    relative_base.as_deref(),
                )
                .map_err(|e| e.to_string());
                sink.send(AppEvent::LinkedFolderScanned {
                    epoch,
                    generation,
                    collection_id,
                    path: raw_path,
                    manual: false,
                    result,
                });
            }
        });
    }

    #[allow(clippy::too_many_arguments)]
    fn finish_linked_folder_scan(
        &mut self,
        epoch: u64,
        generation: u64,
        collection_id: i64,
        path: String,
        manual: bool,
        result: std::result::Result<ScannedFolder, String>,
        app: &AppControl<'_>,
    ) {
        if !linked_sync_matches(
            self.data_epoch,
            epoch,
            self.linked_sync_gen.get(&collection_id).copied(),
            generation,
        ) {
            return;
        }
        self.linked_sync_inflight.remove(&collection_id);
        if self.settings.linked_folder(collection_id) != Some(path.as_str()) {
            return;
        }
        match result {
            Ok(scanned) => match self
                .store
                .sync_linked_folder_entries(collection_id, &scanned.entries)
            {
                Ok(report) => {
                    let changed = !report.added.is_empty()
                        || report.removed > 0
                        || report.updated > 0
                        || report.reordered;
                    if changed {
                        self.report_refresh(app);
                        if !report.added.is_empty() {
                            self.fill_icons(report.added);
                        }
                    }
                    if manual {
                        self.status(i18n::t("关联文件夹已同步", "Linked folder synced"));
                    }
                }
                Err(e) => {
                    if manual {
                        self.status(e);
                    }
                }
            },
            Err(err) => {
                if manual {
                    self.status(format!(
                        "{}{err}",
                        i18n::t("无法读取关联文件夹：", "Cannot read linked folder: ")
                    ));
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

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
        assert!(app.settings_open_pending);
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
        assert!(!app.settings_open_pending);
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
        app_fd.file_dialog_kind = Some(DialogKind::BackupDatabase);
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
        assert!(app.editor_open_pending);
        assert!(
            wakes.load(Ordering::SeqCst) >= 1,
            "on_update must wake Turn 2 when editor_open_pending is true"
        );

        // Turn 2: `Runner::apply` created `window_editor()` hidden.
        wakes.store(0, Ordering::SeqCst);
        let turn2 = cpui::doctest::update_with(
            &[WINDOW_MAIN, window_editor()],
            &[window_editor()],
            &waker,
            |ctrl| app.on_update(ctrl),
        );
        assert!(!app.editor_open_pending);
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
        assert!(app.settings_open_pending && app.settings_state.open);
        assert!(app.editor_open_pending && app.editor_state.open);

        // Turn 2: simulate `open_window` failing so neither window exists after `Runner::apply`.
        wakes.store(0, Ordering::SeqCst);
        let turn2 = cpui::doctest::update_with(&[WINDOW_MAIN], &[], &waker, |ctrl| {
            app.on_update(ctrl);
        });
        assert!(!app.settings_open_pending);
        assert!(!app.settings_state.open);
        assert!(!app.editor_open_pending);
        assert!(!app.editor_state.open);
        assert!(turn2.shown.is_empty());
        assert_eq!(
            wakes.load(Ordering::SeqCst),
            0,
            "failed child window creation must not spin"
        );

        // Closing while pending clears `*_open_pending`.
        app.settings_open_pending = true;
        app.settings_state.open = true;
        app.editor_open_pending = true;
        app.editor_state.open = true;
        let _ = cpui::doctest::update_with(&[WINDOW_MAIN], &[], &waker, |ctrl| {
            app.close_settings(ctrl);
            app.close_editor(ctrl);
        });
        assert!(!app.settings_open_pending && !app.settings_state.open);
        assert!(!app.editor_open_pending && !app.editor_state.open);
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

        app.settings_open_pending = true;
        assert!(!app.should_focus_main_on_post_show());
        app.settings_open_pending = false;

        app.editor_open_pending = true;
        assert!(!app.should_focus_main_on_post_show());
        app.editor_open_pending = false;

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
            0,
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
            0,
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
            0,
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
            0,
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
            0,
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
