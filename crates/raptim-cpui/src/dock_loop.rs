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
    diagnostics,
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

pub(super) const POLL_INTERVAL: Duration = Duration::from_millis(500);
pub(super) const EVAL_COOLDOWN: Duration = Duration::from_millis(120);
pub(super) const DOCK_INSIDE_FALLBACK_INTERVAL: Duration = Duration::from_millis(250);

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum DockInteractionPlan {
    /// Parked at 0 Hz (pinned, search/modal/child open, or edge-hide disabled).
    None,
    /// Gentle safety-net fallback while pointer rests inside the expanded docked window,
    /// guarding against missed `WM_MOUSELEAVE` without 62.5 Hz polling.
    Fallback(Duration),
    /// Single exact `wake_at` deadline during leave-collapse countdown or resize-grace expiry.
    OneShot(Instant),
}

#[allow(clippy::too_many_arguments)]
pub(crate) fn plan_docked_expanded_interaction(
    edge_hide_enabled: bool,
    blocks_edge_auto_collapse: bool,
    pointer_inside_or_border: bool,
    holding: bool,
    resize_grace_until: Option<Instant>,
    edge_leave_since: Option<Instant>,
    collapse_delay_ms: u64,
    now: Instant,
) -> DockInteractionPlan {
    if !edge_hide_enabled || blocks_edge_auto_collapse {
        return DockInteractionPlan::None;
    }
    if pointer_inside_or_border {
        return DockInteractionPlan::Fallback(DOCK_INSIDE_FALLBACK_INTERVAL);
    }
    if let Some(until) = resize_grace_until
        && now < until
    {
        return DockInteractionPlan::OneShot(until);
    }
    if holding {
        return DockInteractionPlan::Fallback(DOCK_INSIDE_FALLBACK_INTERVAL);
    }
    let start = edge_leave_since.unwrap_or(now);
    let deadline = start + Duration::from_millis(collapse_delay_ms);
    DockInteractionPlan::OneShot(deadline.max(now + Duration::from_millis(1)))
}

#[allow(clippy::too_many_arguments)]
pub(crate) fn should_poll_tick_flags(
    main_visible: bool,
    settings_visible: bool,
    editor_visible: bool,
    any_child_pending: bool,
    docked: bool,
    edge_hide_enabled: bool,
    collapsed: bool,
    edge_motion_active: bool,
    edge_strip_px: i32,
    protection_active: bool,
    has_protection_resume: bool,
) -> bool {
    let cloaked_dock =
        docked && edge_hide_enabled && collapsed && !edge_motion_active && edge_strip_px == 0;
    let main_on_screen = main_visible && !cloaked_dock;
    let visible_strip = docked && edge_hide_enabled && edge_strip_px > 0;
    main_on_screen
        || settings_visible
        || editor_visible
        || any_child_pending
        || visible_strip
        || protection_active
        || has_protection_resume
}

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

    /// Delivers a pending `WINDOW_MAIN` occlusion change recorded by `sync_edge_appearance`, then
    /// requests a synchronous pre-paint when an edge reveal needs the expanded UI presented before
    /// the HWND is uncloaked or slid into view.
    fn flush_main_occluded(&mut self, app: &mut AppControl<'_>) {
        if let Some(occluded) = self.pending_main_occluded.take()
            && app.windows().contains(&WINDOW_MAIN)
        {
            app.set_window_occluded(WINDOW_MAIN, occluded);
            self.main_occluded_applied = occluded;
            if !occluded {
                self.mark_redraw();
            }
        }
        if std::mem::take(&mut self.pending_main_paint_now) && app.windows().contains(&WINDOW_MAIN)
        {
            app.paint_window_now(WINDOW_MAIN);
        }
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
            let edge_watcher = platform::EdgeWatcher::new(Arc::clone(&notify));
            let tray = platform::Tray::new(notify)?;
            self.hotkey = Some(hotkey);
            self.mouse_hook = Some(mouse_hook);
            self._foreground = Some(foreground);
            self.frame_clock = Some(frame_clock);
            self.edge_watcher = Some(edge_watcher);
            self.tray = Some(tray);
            self.sync_tray_states();
            self.sync_tray_tooltip();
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
            if !self.silent_startup {
                self.ensure_main_window_open(app);
                // Wake on the very next pass once `Runner::apply` has created the hidden HWND.
                self.post_apply(AppEvent::StartupShow);
                self.events.wake_now();
                self.sync_wake_deadline(app);
                return;
            }
            // `--silent`: keep `WINDOW_MAIN` lazily unopened even when restoring a docked edge.
            // `EdgeWatcher` provides the click-through strip & Raw Input hover sensor directly.
            self.silent_startup = false;
            if startup_dock {
                if self.policy.protection() == Protection::Normal {
                    self.restore_dock_collapsed(None, app);
                } else if let Some(edge) = self.saved_window.edge.and_then(Edge::from_id)
                    && let Some(anchor) = self.anchor_from_saved(edge)
                {
                    self.phase
                        .enter_protection(false, true, self.main_view.pinned, Some(anchor));
                    self.sync_tray_tooltip();
                    self.sync_edge_watcher(app);
                }
            }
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
                self.mark_redraw();
                let batch = std::mem::take(&mut self.deferred_control);
                for task in batch {
                    task(self, app);
                }
            }
            if self.main_hwnd(app) != 0 && !self.pending_main_ready.is_empty() {
                progressed = true;
                self.mark_redraw();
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
        self.flush_main_occluded(app);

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
                self.mark_redraw();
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
                self.mark_redraw();
                if !self.is_main_visible(app) {
                    return;
                }
                let hwnd = self.main_hwnd(app);
                if hwnd == 0 {
                    // Offscreen windows have completed their paint without a native handle.
                    #[cfg(test)]
                    if self.test_desktop.is_some() && self.pending_edge_reveal {
                        self.start_pending_edge_reveal(app);
                    }
                    return;
                }
                if self.pending_edge_reveal {
                    self.start_pending_edge_reveal(app);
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
                    shell::topmost(hwnd, false);
                }
            }
            AppEvent::HideToTray => {
                self.mark_redraw();
                self.collapse_or_hide_main(app);
            }
            AppEvent::UiCommand(cmd) => {
                self.mark_redraw();
                self.handle_ui_command(cmd, app);
            }
            AppEvent::Native(signal, ticket) => {
                if signal.requires_ticket() {
                    self.evaluate(app);
                    if ticket != self.policy.ticket() {
                        if matches!(signal, NativeSignal::EdgeHoverReveal(_)) {
                            diagnostics::protection(
                                "edge-hover-blocked",
                                "EdgeHover",
                                &format!("{:?}", self.policy.protection()),
                                &format!("ticket={ticket} current={}", self.policy.ticket()),
                            );
                        }
                        return;
                    }
                }
                match signal {
                    NativeSignal::Summon(trigger) => {
                        self.mark_redraw();
                        self.handle_summon(trigger, app);
                    }
                    NativeSignal::EdgeHoverReveal(generation) => {
                        if generation == self.edge_watch_gen {
                            self.mark_redraw();
                            self.reveal_hovered_edge(app);
                        }
                    }
                    NativeSignal::StatusMessage(text) => {
                        self.mark_redraw();
                        self.status(text);
                    }
                    NativeSignal::TrayShow => {
                        self.mark_redraw();
                        self.show_main(ShowSource::Tray, app);
                    }
                    NativeSignal::TraySettings => {
                        self.mark_redraw();
                        self.open_settings(None, app);
                    }
                    NativeSignal::TrayQuit => {
                        self.mark_redraw();
                        self.request_quit(app);
                    }
                    NativeSignal::TrayRestorePosition => {
                        self.mark_redraw();
                        self.restore_main_position(app);
                    }
                    NativeSignal::SecondaryInstanceSummon => {
                        self.mark_redraw();
                        self.show_main(ShowSource::SecondaryInstance, app);
                    }
                    NativeSignal::FrameClockTick(generation) => {
                        if self
                            .frame_clock
                            .as_ref()
                            .is_some_and(|fc| fc.acknowledge(generation))
                        {
                            if self.tick_window(true, app) {
                                self.mark_redraw();
                            }
                            self.schedule_interaction(app);
                        }
                    }
                    NativeSignal::ForegroundChanged => {
                        self.evaluate_suggested(app);
                        self.schedule_interaction(app);
                    }
                    NativeSignal::DisplayChanged => {
                        self.mark_redraw();
                        platform::invalidate_monitors();
                        self.sync_dock_geometry(app);
                        self.sync_edge_watcher(app);
                        self.evaluate_suggested(app);
                    }
                    NativeSignal::TrayTogglePin => {
                        self.mark_redraw();
                        self.main_view.pinned = !self.main_view.pinned;
                        self.apply_pin(ShowSource::Tray, app);
                    }
                    NativeSignal::TrayToggleProtectionBypass => {
                        self.mark_redraw();
                        self.toggle_protection_bypass(app);
                    }
                    NativeSignal::SystemThemeChanged => {
                        platform::invalidate_system_dark_mode();
                        platform::invalidate_animations_cache();
                        platform::invalidate_system_locale_cache();
                        self.apply_theme(app);
                        self.sync_edge_watcher(app);
                        self.mark_redraw();
                    }
                    NativeSignal::SessionEnding => {
                        self.mark_redraw();
                        self.save_window(true, app);
                        if let Some(watcher) = &mut self.edge_watcher {
                            watcher.configure(None);
                        }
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
                if self.settings.effective_edge_hide()
                    && self.phase.is_collapsed()
                    && self.edge_motion.is_none()
                    && !self.drag.is_engaged()
                    && self
                        .policy
                        .allows(ShowSource::Restore, self.policy.ticket())
                    && self.sync_dock_geometry(app)
                {
                    self.mark_redraw();
                }
                if !self.pending_files.is_empty() {
                    self.process_files();
                    self.mark_redraw();
                }
                self.save_window(false, app);
                self.sync_poll_timer(app);
            }
            AppEvent::InteractionTick => {
                if self.tick_window(true, app) {
                    self.mark_redraw();
                }
                self.schedule_interaction(app);
            }
            AppEvent::EvaluateProtection => {
                self.evaluate_suggested(app);
                self.schedule_interaction(app);
            }
            AppEvent::WindowInteraction => {
                self.initialize_native_state(app);
                if self.tick_window(false, app) {
                    self.mark_redraw();
                }
                self.schedule_interaction(app);
            }
            AppEvent::WindowMoved => {
                self.initialize_native_state(app);
                if self.edge_motion.is_none() {
                    if self.tick_window(false, app) {
                        self.mark_redraw();
                    }
                    self.schedule_interaction(app);
                }
            }
            AppEvent::ScaleChanged => {
                self.mark_redraw();
                self.sync_zoom_targets(app);
                self.sync_all_min_physical_sizes(app);
                self.sync_edge_watcher(app);
                self.update_visible_icons(app);
            }
            AppEvent::DockMonitorSync => {
                self.mark_redraw();
                self.reconcile_dock_monitor_scale(app);
            }
            AppEvent::IconsDecoded => {
                if self.update_visible_icons(app) {
                    self.mark_redraw();
                }
            }
            AppEvent::ExternalDropHover { x, y, files } => {
                self.mark_redraw();
                let entering = !self.main_view.drop_hover;
                let hwnd = self.main_hwnd(app);
                let origin = platform::geometry(hwnd).map(|(r, _)| (r.x, r.y));
                #[cfg(test)]
                let origin = origin.or_else(|| self.test_desktop.as_ref().map(|_| (0, 0)));
                if let Some((left, top)) = origin {
                    let scale = self.main_effective_scale.max(0.5);
                    self.main_view.external_hover(
                        (x - left) as f32 / scale,
                        (y - top) as f32 / scale,
                        files,
                    );
                    if entering
                        && self.phase.is_collapsed()
                        && self.settings.edge_hover_reveal
                        && self.edge_strip_px() > 0
                    {
                        let delay =
                            Duration::from_millis(u64::from(self.settings.edge_reveal_delay_ms));
                        self.main_view.drop_reveal =
                            Some((Instant::now() + delay, self.edge_watch_gen));
                        self.schedule_interaction(app);
                    }
                } else {
                    self.main_view.drop_hover = false;
                    self.main_view.drop_reveal = None;
                    self.main_view.external_category = 0;
                }
            }
            AppEvent::ExternalDropLeave => {
                self.mark_redraw();
                self.main_view.drop_hover = false;
                self.main_view.drop_reveal = None;
                self.schedule_interaction(app);
            }
            AppEvent::ExternalDrop(drop_data) => {
                self.mark_redraw();
                self.main_view.drop_reveal = None;
                self.handle_external_drop(drop_data, app);
                self.schedule_interaction(app);
            }
            AppEvent::EditorDrop(data) => {
                self.mark_redraw();
                self.handle_editor_drop(data, app);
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
                    self.mark_redraw();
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
                self.mark_redraw();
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
                    self.store
                        .add_entries_with_ids(&entries)
                        .map_err(|e| e.to_string())
                });
                match outcome {
                    Ok((ids, duplicates)) => self.finish_drop(ids, duplicates, false, app),
                    Err(e) => self.status(format!("{}: {e}", i18n::t("未添加", "Not added"))),
                }
            }
            AppEvent::RestorePrepared { generation, result } => {
                if generation == self.restore_generation {
                    self.mark_redraw();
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
                self.mark_redraw();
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
                self.mark_redraw();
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
                self.mark_redraw();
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
                            self.restore_dock_collapsed(Some(anchor), app);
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
                self.mark_redraw();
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
                    self.mark_redraw();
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
                self.mark_redraw();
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
                self.collapse_or_hide_main(app);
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
        self.mark_redraw();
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
mod tests;
#[cfg(test)]
mod ui_flow;
