//! Main window docking state machine, spring edge motion, multi-monitor DPI/scale reconciliation,
//! fullscreen & Game DND protection enforcement, summon positioning, and window state persistence.

use super::{
    DockInteractionPlan, EVAL_COOLDOWN, POLL_INTERVAL, can_return_to_dock_on_hide,
    can_save_window_phase, can_toggle_summon_off, eval_throttle_remaining,
    plan_docked_expanded_interaction, should_defer_post_hide_cleanup, should_poll_tick_flags,
    should_reposition_on_summon,
};
use crate::shell::{self, WINDOW_MAIN, window_editor, window_settings};
use crate::state::{AppEvent, CpuiApp, MAIN_DEFAULT_LOGICAL, MAIN_MIN_LOGICAL};
use cpui::AppControl;
use raptim_core::{
    diagnostics,
    docking::{self, CollapsedAppearance, DockAnchor, Edge, Motion},
    i18n,
    model::{Settings, step_ui_scale_percent},
    platform::{self, EdgeWatchConfig, MonitorInfo, MouseHookConfig, NativeWindow, SummonTrigger},
    policy::{AutoHideGuard, Protection, ShowSource, Signals, decide},
    session::{self, DragState, MainWindowPhase, WindowState},
    windowing::{self, Rect, ScaleMode},
};
use std::{
    sync::atomic::Ordering,
    time::{Duration, Instant},
};

pub(super) fn should_mark_main_occluded(
    appearance: CollapsedAppearance,
    pending_edge_reveal: bool,
) -> bool {
    appearance == CollapsedAppearance::Cloaked && !pending_edge_reveal
}

impl CpuiApp {
    pub fn auto_hide_guard(&self, app: &AppControl<'_>) -> AutoHideGuard {
        let hwnd = self.main_hwnd(app);
        AutoHideGuard {
            editor: self.is_editor_visible(app) || self.editor_window.open_pending,
            settings: self.is_settings_visible(app) || self.settings_window.open_pending,
            name: self.main_view.inline_edit.is_some(),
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
            self.settings.edge_strip_width_px.clamp(1, 12) as i32
        } else {
            0
        }
    }

    pub(super) fn edge_watch_config(&self, app: &AppControl<'_>) -> Option<EdgeWatchConfig> {
        let at_rest = self.phase.is_collapsed() && self.edge_motion.is_none();
        if !self.settings.effective_edge_hide()
            || self.policy.protection() != Protection::Normal
            || !(at_rest || self.pending_edge_reveal)
        {
            return None;
        }
        let anchor = self.phase.dock_anchor()?;
        let strip = self.edge_strip_px();
        Some(EdgeWatchConfig {
            generation: self.edge_watch_gen,
            hotzone: anchor.reveal_hotzone_for_scope(strip, self.settings.corner_reveal_only),
            hover_enabled: self.settings.edge_hover_reveal && !self.pending_edge_reveal,
            reveal_delay_ms: self.settings.edge_reveal_delay_ms,
            strip_rect: if self.pending_edge_reveal || !self.is_main_visible(app) {
                anchor.strip_rect(strip)
            } else {
                None
            },
            edge: anchor.edge,
            dark: platform::resolve_dark_mode(self.settings.theme_mode),
            os_scale_x100: (anchor.os_scale * 100.0).round().clamp(50.0, 400.0) as u16,
        })
    }

    /// Reconciles the Raw Input hover sensor and the fallback strip used during cold reveals.
    pub fn sync_edge_watcher(&mut self, app: &AppControl<'_>) {
        let want = self.edge_watch_config(app);
        if let Some(watcher) = &mut self.edge_watcher {
            watcher.configure(want);
        }
    }

    pub fn sync_tray_tooltip(&self) {
        if let Some(tray) = &self.tray {
            let text = match self.policy.protection() {
                Protection::Normal => "Raptim",
                Protection::Fullscreen => {
                    i18n::t("Raptim（全屏保护中）", "Raptim (Fullscreen protection)")
                }
                Protection::Strict => i18n::t("Raptim（游戏勿扰中）", "Raptim (Game DND active)"),
            };
            tray.set_tooltip(text);
        }
    }

    pub fn collapse_or_hide_main(&mut self, app: &mut AppControl<'_>) {
        if self.phase.dock_anchor().is_some()
            && self.settings.effective_edge_hide()
            && !self.main_view.pinned
        {
            self.dismiss_docked_edge(app);
        } else {
            self.hide_all(app);
        }
    }

    pub fn sync_edge_ui(&mut self, app: &AppControl<'_>) {
        let scale = self.main_effective_scale.max(0.5);
        self.main_view.dock_edge = self.phase.dock_edge();
        self.main_view.edge_progress = self.edge_progress;
        self.main_view.edge_strip_dip = self.edge_strip_px() as f32 / scale;
        self.main_view.edge_moving = self.edge_motion.is_some() || self.pending_edge_reveal;
        let hwnd = self.main_hwnd(app);
        if hwnd != 0 {
            let dock_target = self
                .phase
                .dock_anchor()
                .map(|a| (a.monitor.as_str(), a.visible));
            shell::set_dock_state_flags(
                hwnd,
                self.phase.is_collapsed() || self.edge_progress > 0.01,
                self.edge_motion.is_some() || self.pending_edge_reveal,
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
        self.settings_window.target_zoom = shell::window_zoom_for(
            settings_os,
            self.settings.ui_scale_percent,
            settings_work,
            ScaleMode::Damped,
        );
        let editor_hwnd = self.editor_hwnd(app);
        let editor_os = if editor_hwnd != 0 {
            shell::os_scale_factor(editor_hwnd)
        } else {
            os_scale
        };
        let editor_work = platform::geometry(editor_hwnd).map(|(_, w)| w).or(work);
        self.editor_window.target_zoom = shell::window_zoom_for(
            editor_os,
            self.settings.ui_scale_percent,
            editor_work,
            ScaleMode::Full,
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
        let occluded = should_mark_main_occluded(appearance, self.pending_edge_reveal);
        // Applied by `flush_main_occluded` once `on_update` holds `&mut AppControl`.
        self.pending_main_occluded = (occluded != self.main_occluded_applied).then_some(occluded);
        self.sync_main_resize_edges(app);
        self.sync_edge_watcher(app);
    }

    /// Trims decoded icon bitmaps to the last active viewport band and drops rasterized
    /// `SystemAction` bitmaps when the launcher hides or finishes collapsing to a docked edge.
    fn trim_icons_for_inactive_window(&mut self) {
        self.icon_store.retain_pairs(&self.visible_icons);
        self.icon_store.clear_system_bitmaps();
    }

    pub fn apply_theme(&mut self, app: &AppControl<'_>) {
        let mode = self.settings.theme_mode;
        let dark = platform::resolve_dark_mode(mode);
        let hwnds = [
            self.main_hwnd(app),
            self.settings_hwnd(app),
            self.editor_hwnd(app),
        ];
        for (slot, hwnd) in hwnds.into_iter().enumerate() {
            if hwnd != 0 {
                shell::apply_native_dark_mode(hwnd, mode);
                self.applied_dark_mode[slot] = Some((hwnd, dark));
            }
        }
        self.theme_sync_dirty = true;
        self.mark_redraw();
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
                    let next_anchor = old_anchor.with_visible_and_bounds(
                        Rect {
                            x: old_anchor.visible.x,
                            y: old_anchor.visible.y,
                            width: new_w as i32,
                            height: new_h as i32,
                        },
                        work,
                        old_anchor.monitor_bounds,
                        os_sf,
                        None,
                    );
                    let collapsed = self.phase.is_collapsed();
                    self.phase.dock_at(next_anchor.clone(), collapsed);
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

        let settings_hwnd = self.settings_hwnd(app);
        let editor_hwnd = self.editor_hwnd(app);
        let ui_scale_percent = self.settings.ui_scale_percent;
        Self::rescale_child_slot(&mut self.settings_window, settings_hwnd, ui_scale_percent);
        Self::rescale_child_slot(&mut self.editor_window, editor_hwnd, ui_scale_percent);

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
        self.edge_dismiss_wait_for_exit = false;
        let displaced =
            self.phase.is_collapsed() || self.pending_edge_reveal || self.edge_progress > 0.0;
        self.edge_watch_gen = self.edge_watch_gen.wrapping_add(1);
        self.clear_pending_edge_reveal();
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

    fn clear_pending_edge_reveal(&mut self) {
        self.pending_edge_reveal = false;
        self.pending_edge_reveal_animated = false;
        self.pending_main_paint_now = false;
    }

    /// Pre-paints the full expanded launcher UI while the docked HWND remains cloaked or parked
    /// at the strip position, then defers uncloak/slide startup to `PostShowSync` on the next
    /// turn so a cold DIB or purged glyph cache never flashes a blank frame.
    fn prepare_edge_reveal(&mut self, animated: bool, focus_main: bool, app: &mut AppControl<'_>) {
        self.edge_dismiss_wait_for_exit = false;
        if self.pending_edge_reveal {
            self.pending_edge_reveal_animated = animated;
            if focus_main {
                let mut upgraded = false;
                for event in &mut self.next_turn_events {
                    if let AppEvent::PostShowSync { focus_main: f } = event {
                        *f = true;
                        upgraded = true;
                    }
                }
                if !upgraded {
                    self.post_apply(AppEvent::PostShowSync { focus_main: true });
                }
            }
            return;
        }
        self.edge_watch_gen = self.edge_watch_gen.wrapping_add(1);
        self.focus_hide.reset();
        let hwnd = self.main_hwnd(app);
        shell::set_opacity(hwnd, 1.0, true);
        self.pending_edge_reveal = true;
        self.pending_edge_reveal_animated = animated;
        self.pending_main_paint_now = true;
        if self.visible_icons.is_empty() {
            self.update_visible_icons(app);
        }
        self.apply_theme(app);
        self.sync_edge_appearance(app);
        self.edge_since = Instant::now();
        self.post_apply(AppEvent::PostShowSync { focus_main });
        self.schedule_interaction(app);
    }

    /// Starts the deferred edge reveal motion once `Runner::apply` has rebuilt the surface,
    /// painted the full expanded UI, and mapped/un-occluded `WINDOW_MAIN`, keeping `Motion` at
    /// `t = 0` with zero jump or blank flash.
    pub fn start_pending_edge_reveal(&mut self, app: &mut AppControl<'_>) {
        if !self.pending_edge_reveal {
            return;
        }
        let animated = self.pending_edge_reveal_animated;
        self.clear_pending_edge_reveal();
        if self.policy.protection() != Protection::Normal
            || !self.is_main_visible(app)
            || self.phase.dock_anchor().is_none()
        {
            self.sync_edge_appearance(app);
            return;
        }
        if animated {
            self.edge_progress = 1.0;
            self.edge_motion = None;
            self.animate_edge_inner(false, true, app);
        } else {
            self.reveal_edge(app);
        }
        self.edge_since = Instant::now();
        self.schedule_interaction(app);
    }

    pub fn user_summon_edge(&mut self, app: &AppControl<'_>) {
        self.reveal_edge(app);
        self.edge_since = Instant::now();
    }

    pub(super) fn dismiss_docked_edge(&mut self, app: &mut AppControl<'_>) {
        self.collapse_docked_edge_inner(true, app);
    }

    fn collapse_docked_edge(&mut self, app: &mut AppControl<'_>) {
        self.collapse_docked_edge_inner(false, app);
    }

    fn collapse_docked_edge_inner(&mut self, explicit: bool, app: &mut AppControl<'_>) {
        self.edge_dismiss_wait_for_exit = explicit;
        self.clear_pending_edge_reveal();
        self.dismiss_search_state(app);
        self.clear_grid_focus();
        self.settings_state.recording_hotkey = false;
        self.settings_state.recording_pin_shortcut = false;
        self.editor_state.recording_keystroke = false;
        self.sync_summon_inputs();
        self.main_view.more_open = false;
        self.edge_hold.clear();
        self.dock_had_focus = false;
        self.animate_edge(true, app);
        self.edge_since = Instant::now();
        self.schedule_interaction(app);
    }

    /// Observe a genuine departure from the expanded footprint/hotzone, rather than mistaking
    /// the moving window's departure from a stationary cursor for a new hover.
    pub(super) fn update_dismissal_hover_gate(
        &mut self,
        cursor: (i32, i32),
        actual: Option<Rect>,
    ) -> bool {
        if self.edge_dismiss_wait_for_exit {
            let still_inside = self.phase.is_collapsed()
                && self.edge_motion.is_some()
                && self.phase.dock_anchor().is_some_and(|anchor| {
                    docking::contains(anchor.visible, cursor)
                        || anchor
                            .reveal_hotzone_for_scope(
                                self.edge_strip_px(),
                                self.settings.corner_reveal_only,
                            )
                            .contains(cursor)
                        || actual.is_some_and(|rect| {
                            docking::contains(rect, cursor)
                                && docking::contains(anchor.work, cursor)
                        })
                });
            if !still_inside || self.main_view.drop_hover {
                self.edge_dismiss_wait_for_exit = false;
            }
        }
        !self.edge_dismiss_wait_for_exit
    }

    pub fn hide_after_launch_action(&mut self, app: &mut AppControl<'_>) {
        self.dismiss_search_state(app);
        if self.phase.dock_anchor().is_some() && self.settings.effective_edge_hide() {
            self.dismiss_docked_edge(app);
        } else {
            self.hide_all(app);
        }
    }

    pub fn reveal_hovered_edge(&mut self, app: &mut AppControl<'_>) {
        if !self.settings.edge_hover_reveal || !self.phase.is_collapsed() {
            return;
        }
        if !self.allowed(ShowSource::EdgeHover, app) {
            diagnostics::protection(
                "edge-hover-blocked",
                "EdgeHover",
                &format!("{:?}", self.policy.protection()),
                "policy-denied",
            );
            return;
        }
        if self.is_main_visible(app) {
            let hwnd = self.main_hwnd(app);
            if hwnd != 0 && !platform::is_native_visible(hwnd) {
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
            if self.phase.is_collapsed() && self.edge_motion.is_none() && self.edge_progress >= 0.99
            {
                self.prepare_edge_reveal(platform::animations_enabled(), false, app);
                return;
            }
            self.animate_edge(false, app);
            self.edge_since = Instant::now();
            self.schedule_interaction(app);
            return;
        }
        if !self.ensure_main_window_open(app) {
            let generation = self.edge_watch_gen;
            self.pending_main_ready.push(Box::new(move |this, ctrl| {
                if generation == this.edge_watch_gen {
                    this.reveal_hovered_edge_ready(ctrl);
                }
            }));
            return;
        }
        self.reveal_hovered_edge_ready(app);
    }

    fn reveal_hovered_edge_ready(&mut self, app: &mut AppControl<'_>) {
        if !self.settings.edge_hover_reveal
            || !self.phase.is_collapsed()
            || !self
                .policy
                .allows(ShowSource::EdgeHover, self.policy.ticket())
        {
            return;
        }
        let hwnd = self.main_hwnd(app);
        if hwnd == 0 {
            return;
        }
        self.edge_watch_gen = self.edge_watch_gen.wrapping_add(1);
        self.ensure_main_hwnd_subclass(app);
        shell::launcher_window(hwnd);
        if let Some(anchor) = self.phase.dock_anchor().cloned() {
            let resolved = self.reconcile_anchor_bounds(&anchor, hwnd);
            self.phase.dock_at(resolved.clone(), true);
            self.sync_dock_overhang_force(true, app);
            let pad = self.dock_overhang_for(resolved.edge);
            shell::move_clipped(
                hwnd,
                resolved.hidden_position(self.edge_strip_px(), pad),
                resolved.work,
            );
        }
        self.edge_progress = 1.0;
        self.edge_motion = None;
        let animate = platform::animations_enabled();
        self.pending_edge_reveal = animate;
        self.pending_edge_reveal_animated = animate;
        self.pending_main_paint_now = false;
        self.apply_main_topmost(true, app);
        self.sync_edge_appearance(app);
        shell::set_opacity(hwnd, 1.0, false);
        if self.settings_state.open && app.windows().contains(&window_settings()) {
            app.show_window_unfocused(window_settings());
        }
        if self.editor_state.open && app.windows().contains(&window_editor()) {
            app.show_window_unfocused(window_editor());
        }
        self.sync_child_layering(app);
        if self.visible_icons.is_empty() {
            self.update_visible_icons(app);
        }
        if animate {
            shell::apply_native_dark_mode(hwnd, self.settings.theme_mode);
            self.sync_edge_watcher(app);
            app.show_window_unfocused(WINDOW_MAIN);
        } else {
            app.show_window_unfocused(WINDOW_MAIN);
            self.apply_theme(app);
            self.reveal_edge(app);
        }
        self.edge_since = Instant::now();
        self.post_apply(AppEvent::PostShowSync { focus_main: false });
        self.schedule_interaction(app);
        self.sync_poll_timer(app);
    }

    pub fn settle_edge_hidden(&mut self, app: &AppControl<'_>) {
        self.edge_dismiss_wait_for_exit = false;
        self.edge_watch_gen = self.edge_watch_gen.wrapping_add(1);
        self.clear_pending_edge_reveal();
        self.edge_motion = None;
        self.edge_progress = 1.0;
        self.phase.set_collapsed(true);
        self.dock_had_focus = false;
        self.edge_hold.clear();
        self.edge_leave_since = None;
        self.trim_icons_for_inactive_window();
        self.sync_edge_appearance(app);
        self.mark_redraw();
    }

    fn resolve_monitor_for_anchor(&self, anchor: &DockAnchor) -> Option<MonitorInfo> {
        #[cfg(test)]
        if let Some(desktop) = &self.test_desktop {
            return desktop.monitor.clone();
        }
        platform::monitor_info_for_name(&anchor.monitor)
            .or_else(|| platform::monitor_info_for_rect(anchor.visible))
    }

    fn reconcile_anchor_bounds(&mut self, anchor: &DockAnchor, hwnd: NativeWindow) -> DockAnchor {
        let Some(info) = self.resolve_monitor_for_anchor(anchor) else {
            return anchor.clone();
        };
        let eff_scale = shell::effective_scale_for(
            info.os_scale,
            self.settings.ui_scale_percent,
            Some(info.work),
            ScaleMode::Full,
        );
        self.main_effective_scale = eff_scale;
        self.main_target_zoom = (eff_scale / info.os_scale.max(0.5)).clamp(0.5, 3.0);
        let (w, h) = if let Some((base_w, base_h)) = self.main_base_logical {
            windowing::scaled_physical_size(base_w, base_h, eff_scale, info.work)
        } else {
            (
                anchor.visible.width.clamp(1, info.work.width.max(1)) as u32,
                anchor.visible.height.clamp(1, info.work.height.max(1)) as u32,
            )
        };
        if hwnd != 0 {
            let (min_w, min_h) = windowing::scaled_min_physical_size(
                MAIN_MIN_LOGICAL.0,
                MAIN_MIN_LOGICAL.1,
                eff_scale,
                Some(info.work),
            );
            shell::set_min_physical_size(hwnd, min_w, min_h);
        }
        anchor.with_visible_and_bounds(
            Rect {
                x: anchor.visible.x,
                y: anchor.visible.y,
                width: w as i32,
                height: h as i32,
            },
            info.work,
            info.bounds,
            info.os_scale,
            Some(info.name),
        )
    }

    pub(super) fn anchor_from_saved(&self, edge: Edge) -> Option<DockAnchor> {
        if !self.saved_window.valid_geometry() {
            return None;
        }
        let info = platform::monitor_info_for_name(&self.saved_window.monitor).or_else(|| {
            platform::monitor_info_for_rect(Rect {
                x: self.saved_window.x,
                y: self.saved_window.y,
                width: 1,
                height: 1,
            })
        })?;
        let eff_scale = shell::effective_scale_for(
            info.os_scale,
            self.settings.ui_scale_percent,
            Some(info.work),
            ScaleMode::Full,
        );
        let (base_w, base_h) = self
            .main_base_logical
            .unwrap_or((self.saved_window.width, self.saved_window.height));
        let (w, h) = windowing::scaled_physical_size(base_w, base_h, eff_scale, info.work);
        Some(DockAnchor::with_monitor_bounds(
            edge,
            Rect {
                x: self.saved_window.x,
                y: self.saved_window.y,
                width: w as i32,
                height: h as i32,
            },
            info.work,
            info.bounds,
            info.os_scale,
            info.name,
        ))
    }

    pub fn restore_dock_collapsed(
        &mut self,
        anchor_hint: Option<DockAnchor>,
        app: &mut AppControl<'_>,
    ) {
        let hwnd = self.main_hwnd(app);
        let anchor = if let Some(hint) = anchor_hint {
            self.reconcile_anchor_bounds(&hint, hwnd)
        } else {
            let Some(edge) = self.saved_window.edge.and_then(Edge::from_id) else {
                return;
            };
            let Some(saved) = self.anchor_from_saved(edge) else {
                return;
            };
            self.main_base_logical = Some((self.saved_window.width, self.saved_window.height));
            self.reconcile_anchor_bounds(&saved, hwnd)
        };

        self.edge_watch_gen = self.edge_watch_gen.wrapping_add(1);
        self.clear_pending_edge_reveal();
        self.position_restored = true;
        self.phase.dock_at(anchor, true);
        self.edge_dismiss_wait_for_exit = false;
        self.edge_motion = None;
        self.edge_progress = 1.0;
        self.edge_hold.clear();
        self.dock_had_focus = false;
        self.focus_hide.reset();
        self.edge_since = Instant::now();
        self.edge_leave_since = None;
        self.pending_main_ready.clear();
        self.trim_icons_for_inactive_window();
        self.mark_redraw();
        if app.windows().contains(&WINDOW_MAIN) && self.is_main_visible(app) {
            app.hide_window(WINDOW_MAIN);
            if hwnd != 0 && should_defer_post_hide_cleanup(platform::is_native_visible(hwnd)) {
                self.post_apply(AppEvent::PostHideMain);
            } else if hwnd != 0 {
                shell::set_collapsed_appearance(hwnd, CollapsedAppearance::Normal);
                shell::set_opacity(hwnd, 1.0, false);
                shell::topmost(hwnd, false);
            }
        } else if hwnd != 0 {
            shell::set_collapsed_appearance(hwnd, CollapsedAppearance::Normal);
            shell::set_opacity(hwnd, 1.0, false);
            shell::topmost(hwnd, false);
        }
        self.sync_edge_ui(app);
        self.sync_edge_watcher(app);
        self.schedule_interaction(app);
        self.sync_poll_timer(app);
    }

    pub fn reconcile_dock_monitor_scale(&mut self, app: &AppControl<'_>) {
        let Some(anchor) = self.phase.dock_anchor().cloned() else {
            return;
        };
        let Some(info) = self.resolve_monitor_for_anchor(&anchor) else {
            return;
        };
        let (work, bounds, os_scale, monitor) = (info.work, info.bounds, info.os_scale, info.name);
        let hwnd = self.main_hwnd(app);
        let collapsed = self.phase.is_collapsed();
        let eff_scale = shell::effective_scale_for(
            os_scale,
            self.settings.ui_scale_percent,
            Some(work),
            ScaleMode::Full,
        );
        let dpi_changed = (os_scale - anchor.os_scale).abs() > 0.001;
        let scale_drifted = (self.main_effective_scale - eff_scale).abs() > 0.001;
        let work_changed = work != anchor.work || bounds != anchor.monitor_bounds;
        if !dpi_changed && !scale_drifted && !work_changed {
            if collapsed && self.edge_motion.is_none() && hwnd != 0 && self.is_main_visible(app) {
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
        let next = anchor.with_visible_and_bounds(
            Rect {
                width: w as i32,
                height: h as i32,
                ..anchor.visible
            },
            work,
            bounds,
            os_scale,
            Some(monitor),
        );
        self.phase.dock_at(next.clone(), collapsed);
        if hwnd != 0 && self.is_main_visible(app) {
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
        self.animate_edge_inner(hidden, false, app);
    }

    fn animate_edge_inner(&mut self, hidden: bool, pre_painted: bool, app: &AppControl<'_>) {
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
            self.edge_dismiss_wait_for_exit = false;
            self.focus_hide.reset();
            shell::set_opacity(hwnd, 1.0, self.is_main_visible(app));
        }
        if self.phase.is_collapsed() == hidden && self.edge_motion.is_some() {
            return;
        }
        self.edge_watch_gen = self.edge_watch_gen.wrapping_add(1);
        self.clear_pending_edge_reveal();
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
        if !hidden && !pre_painted {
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

    pub(super) fn finish_launcher_drag_release(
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
            let (work, bounds, os_scale, monitor) = platform::monitor_info_for_rect(r)
                .map(|i| (i.work, i.bounds, i.os_scale, i.name))
                .unwrap_or((
                    live_work,
                    live_work,
                    shell::os_scale_factor(hwnd),
                    String::new(),
                ));
            let threshold = (14.0 * os_scale).round() as i32;
            if let Some((edge, aligned)) = docking::dock_at_drag_end(r, work, cursor, threshold) {
                let anchor =
                    DockAnchor::with_monitor_bounds(edge, aligned, work, bounds, os_scale, monitor);
                self.phase.dock_at(anchor, false);
                self.clear_pending_edge_reveal();
                self.edge_progress = 0.0;
                self.edge_motion = None;
                self.sync_dock_overhang_force(true, app);
                self.edge_hold.arm(now, platform::app_has_focus());
                self.sync_edge_watcher(app);
            } else {
                self.phase.float_window();
                self.clear_pending_edge_reveal();
                self.edge_hold.clear();
                self.dock_had_focus = false;
                self.sync_dock_overhang_force(true, app);
                self.sync_edge_watcher(app);
                shell::decorate(hwnd);
            }
        } else {
            self.phase.float_window();
            self.clear_pending_edge_reveal();
            self.edge_hold.clear();
            self.dock_had_focus = false;
            self.sync_dock_overhang_force(true, app);
            self.sync_edge_watcher(app);
            shell::decorate(hwnd);
        }
        self.summon_return_anchor = None;
        self.edge_since = now;
        self.save_window(true, app);
    }

    pub fn tick_window(&mut self, advance_motion: bool, app: &mut AppControl<'_>) -> bool {
        let now = Instant::now();
        let hwnd = self.main_hwnd(app);
        if !self.is_main_visible(app) || self.policy.protection() != Protection::Normal {
            let mut changed = false;
            if self.drag.is_engaged() {
                let _ = platform::take_drag_moved(hwnd);
                platform::cancel_launcher_drag(hwnd);
                self.drag = DragState::Idle;
                changed = true;
            }
            if self.was_sizing {
                changed = true;
            }
            self.was_sizing = false;
            let _ = platform::take_sized(hwnd);
            self.resize_grace_until = None;
            if self.edge_motion.is_some() {
                changed = true;
            }
            self.edge_motion = None;
            self.edge_dismiss_wait_for_exit = false;
            self.edge_hold.clear();
            self.edge_leave_since = None;
            self.dock_had_focus = false;
            self.focus_hide.reset();
            return changed;
        }
        if self.pending_edge_reveal {
            return false;
        }
        // The raw mouse watcher deliberately ignores held buttons. Only a negotiated OLE
        // drag over the visible launcher strip can request a reveal while a button is held.
        if self.drop_reveal_deadline().is_some_and(|at| now >= at) {
            self.main_view.drop_reveal = None;
            self.reveal_hovered_edge(app);
            return true;
        }
        let sizing = platform::is_sizing(hwnd);
        if sizing {
            self.was_sizing = true;
            self.edge_hold.refresh_pending(now);
            self.edge_since = now;
            self.edge_leave_since = None;
            return true;
        }
        let geometry = self.main_geometry(app);
        let finished_sizing = self.was_sizing || platform::take_sized(hwnd);
        let mut ui_changed = finished_sizing;
        if finished_sizing {
            self.was_sizing = false;
            self.resize_grace_until = Some(now + Duration::from_millis(700));
            self.edge_since = now;
            self.edge_leave_since = None;
            if let Some(old_anchor) = self.phase.dock_anchor().cloned()
                && let Some((actual, live_work)) = geometry
            {
                let pad = self.dock_overhang_for(old_anchor.edge);
                let visible = docking::visible_rect_from_hwnd(old_anchor.edge, actual, pad);
                let (work, bounds, os_scale, monitor) = self
                    .resolve_monitor_for_anchor(&old_anchor)
                    .map(|i| (i.work, i.bounds, i.os_scale, i.name))
                    .unwrap_or((
                        live_work,
                        old_anchor.monitor_bounds,
                        old_anchor.os_scale,
                        old_anchor.monitor.clone(),
                    ));
                let next_anchor = old_anchor.with_visible_and_bounds(
                    visible,
                    work,
                    bounds,
                    os_scale,
                    Some(monitor),
                );
                self.phase.dock_at(next_anchor.clone(), false);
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
                    return true;
                } else if platform::is_launcher_drag_active(hwnd)
                    || docking::exceeded_drag_threshold(start_cursor, cursor, threshold_px)
                {
                    self.drag = DragState::Active { saved_anchor };
                    if self.phase.dock_anchor().is_some() {
                        self.reveal_edge(app);
                        self.phase.float_window();
                        self.edge_hold.clear();
                        self.edge_leave_since = None;
                        self.dock_had_focus = false;
                        self.sync_dock_overhang_force(true, app);
                        shell::decorate(hwnd);
                        platform::reanchor_launcher_drag(hwnd);
                    }
                    return true;
                }
                return ui_changed;
            }
            DragState::Active { .. } => {
                if !platform::mouse_down() {
                    let _ = platform::take_drag_moved(hwnd);
                    platform::cancel_launcher_drag(hwnd);
                    self.drag = DragState::Idle;
                    self.finish_launcher_drag_release(hwnd, geometry, cursor, now, app);
                    return true;
                }
                return ui_changed;
            }
            DragState::Idle => {}
        }

        if self.sync_dock_geometry_with(geometry, app) {
            ui_changed = true;
        }
        let guard = self.auto_hide_guard(app);
        let captured = platform::has_mouse_capture(hwnd);
        let hover_reentry_allowed =
            self.update_dismissal_hover_gate(cursor, geometry.map(|(rect, _)| rect));
        let edge_paused = hover_reentry_allowed
            && (guard.blocks_edge_auto_collapse()
                || (platform::mouse_down()
                    && ((captured && self.edge_progress < 0.5)
                        || (self.edge_progress == 0.0
                            && geometry
                                .is_some_and(|(rect, _)| docking::contains(rect, cursor))))));
        let focus_paused = guard.blocks_focus_loss_hide()
            || (platform::mouse_down()
                && ((captured && self.edge_progress < 0.5)
                    || (self.edge_progress == 0.0
                        && geometry.is_some_and(|(rect, _)| docking::contains(rect, cursor)))));
        if self.phase.dock_anchor().is_none() && focus_paused {
            self.focus_hide.reset();
            shell::set_opacity(hwnd, 1.0, true);
            return ui_changed;
        }
        if edge_paused {
            self.edge_leave_since = None;
            if self.edge_progress > 0.0 || self.edge_motion.is_some() {
                self.animate_edge(false, app);
                ui_changed = true;
            } else if self.phase.dock_anchor().is_some() {
                self.edge_hold.refresh_pending(now);
                self.edge_since = now;
                if self.settings.hide_on_focus_loss
                    && !focus_paused
                    && !platform::app_has_focus()
                    && self.dock_had_focus
                {
                    self.collapse_docked_edge(app);
                    return true;
                } else {
                    if platform::app_has_focus() {
                        self.dock_had_focus = true;
                    }
                    return ui_changed;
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
                self.edge_leave_since = None;
                self.dock_had_focus = false;
                self.sync_dock_overhang_force(true, app);
                shell::decorate(hwnd);
                self.save_window(true, app);
                return true;
            }
            let strip = self.edge_strip_px();
            let hotzone = anchor.reveal_hotzone_for_scope(strip, self.settings.corner_reveal_only);
            let collapsed = self.phase.is_collapsed();
            if edge_paused {
                self.edge_hold.refresh_pending(now);
                self.edge_since = now;
                self.edge_leave_since = None;
            } else if collapsed {
                // Collapsed at-rest hover is owned exclusively by `EdgeWatcher`; handle only
                // mid-collapse pointer re-entry reversal here.
                self.edge_hold.clear();
                self.edge_leave_since = None;
                self.dock_had_focus = false;
                let button_down = platform::any_mouse_button_down();
                // A shrinking corner window can leave most of its old footprint empty.
                let corner_only = edge.is_corner() && self.settings.corner_reveal_only;
                if self.edge_motion.is_some()
                    && hover_reentry_allowed
                    && (hotzone.contains(cursor)
                        || (!corner_only && docking::contains(r, cursor))
                        || geometry.is_some_and(|(actual, _)| {
                            docking::contains(actual, cursor)
                                && docking::contains(anchor.work, cursor)
                        }))
                    && (!button_down || self.main_view.drop_hover)
                {
                    self.animate_edge(false, app);
                    self.edge_since = now;
                    ui_changed = true;
                }
            } else {
                let pointer_inside = docking::contains(r, cursor) || hotzone.contains(cursor);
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
                    self.edge_leave_since = None;
                    self.collapse_docked_edge(app);
                    ui_changed = true;
                } else if pointer_inside
                    || on_resize_border
                    || in_resize_grace
                    || holding
                    || self.edge_motion.is_some()
                {
                    self.edge_since = now;
                    self.edge_leave_since = None;
                } else {
                    let leave_start = *self.edge_leave_since.get_or_insert(now);
                    self.edge_since = leave_start;
                    let delay_ms = docking::effective_collapse_delay_ms(
                        self.settings.edge_collapse_delay_ms,
                        near_edge,
                    );
                    if leave_start.elapsed() >= Duration::from_millis(delay_ms) {
                        self.edge_leave_since = None;
                        self.animate_edge(true, app);
                        self.edge_since = now;
                        ui_changed = true;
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
                    self.edge_dismiss_wait_for_exit = false;
                    if collapsed_now {
                        self.edge_watch_gen = self.edge_watch_gen.wrapping_add(1);
                        self.trim_icons_for_inactive_window();
                    } else {
                        shell::finish_edge_motion(hwnd);
                        self.apply_main_topmost(self.wants_topmost(), app);
                    }
                }
                self.sync_edge_appearance(app);
                if done || (strip > 0 && (self.edge_progress > 0.76 || prev_progress > 0.76)) {
                    shell::request_redraw_hwnd(hwnd);
                    ui_changed = true;
                }
            }
        } else {
            self.edge_hold.clear();
            self.edge_leave_since = None;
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
                ui_changed = true;
            } else if shell::set_opacity(hwnd, opacity, true) {
                ui_changed = true;
            }
        }
        ui_changed
    }

    pub fn main_geometry(&self, app: &AppControl<'_>) -> Option<(Rect, Rect)> {
        let hwnd = self.main_hwnd(app);
        let expanded = self.phase.dock_anchor().and_then(|anchor| {
            (self.phase.is_collapsed() || self.edge_motion.is_some()).then_some(anchor.visible)
        });
        platform::geometry_for_dock(hwnd, expanded)
    }

    pub fn sync_dock_geometry(&mut self, app: &AppControl<'_>) -> bool {
        let geom = self.main_geometry(app);
        self.sync_dock_geometry_with(geom, app)
    }

    fn sync_dock_geometry_with(
        &mut self,
        live_geom: Option<(Rect, Rect)>,
        app: &AppControl<'_>,
    ) -> bool {
        let Some(anchor) = self.phase.dock_anchor().cloned() else {
            return false;
        };
        let hwnd = self.main_hwnd(app);
        if platform::is_sizing(hwnd) || self.drag.is_engaged() {
            return false;
        }
        let resolved_anchor = self.resolve_monitor_for_anchor(&anchor);
        let Some((work, bounds, os_scale, monitor)) = resolved_anchor
            .as_ref()
            .map(|i| (i.work, i.bounds, i.os_scale, i.name.clone()))
            .or_else(|| {
                live_geom.map(|(_, w)| {
                    (
                        w,
                        anchor.monitor_bounds,
                        anchor.os_scale,
                        anchor.monitor.clone(),
                    )
                })
            })
        else {
            return false;
        };
        if work.width < 160 || work.height < 160 {
            return false;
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
        let monitor_or_scale_changed = work != anchor.work
            || bounds != anchor.monitor_bounds
            || (os_scale - anchor.os_scale).abs() > 0.001
            || scale_drifted;
        if !monitor_or_scale_changed
            && live_w == expected.width
            && live_h == expected.height
            && applied_pad == wanted_pad
            && !expanded_pos_drifted
        {
            return false;
        }
        if !collapsed && self.edge_motion.is_some() {
            self.reveal_edge(app);
        }
        if resolved_anchor.is_some() && monitor_or_scale_changed {
            self.reconcile_dock_monitor_scale(app);
            return true;
        }
        let next_anchor = anchor.realigned_with_bounds(work, bounds, os_scale, Some(monitor));
        self.phase.dock_at(next_anchor.clone(), collapsed);
        self.sync_dock_overhang_force(true, app);
        let pad = self.dock_overhang_for(edge);
        let rect = next_anchor.hwnd_rect(pad);
        if collapsed {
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
        true
    }

    pub fn focus_hide_active(&self, app: &AppControl<'_>) -> bool {
        self.settings.hide_on_focus_loss
            && !platform::app_has_focus()
            && !self.auto_hide_guard(app).blocks_focus_loss_hide()
    }

    fn drop_reveal_deadline(&self) -> Option<Instant> {
        let (deadline, generation) = self.main_view.drop_reveal?;
        (self.main_view.drop_hover
            && self.phase.is_collapsed()
            && self.settings.edge_hover_reveal
            && !self.pending_edge_reveal
            && generation == self.edge_watch_gen
            && self.policy.protection() == Protection::Normal)
            .then_some(deadline)
    }

    pub fn schedule_interaction(&mut self, app: &AppControl<'_>) {
        let visible = self.is_main_visible(app);
        let docked = self.phase.dock_anchor().is_some();
        let focus_hide = !docked && self.focus_hide_active(app);
        let focus_fading = focus_hide && platform::animations_enabled();
        let want_anim = visible && (self.edge_motion.is_some() || focus_fading);
        let clock_active = match &self.frame_clock {
            Some(fc) => fc.set_active(want_anim),
            None => false,
        };
        if clock_active {
            if let Some(sched) = &mut self.scheduler {
                sched.set_interaction(None);
            }
            return;
        }
        if !visible {
            if let Some(sched) = &mut self.scheduler {
                sched.set_interaction(None);
            }
            return;
        }
        let hwnd = self.main_hwnd(app);
        let active_drag_or_size =
            self.drag.is_engaged() || self.was_sizing || (hwnd != 0 && platform::is_sizing(hwnd));
        if want_anim || focus_hide || active_drag_or_size {
            let interval = session::interaction_interval(
                true,
                want_anim || focus_hide,
                active_drag_or_size,
                false,
            );
            if let Some(sched) = &mut self.scheduler {
                sched.set_interaction(interval.map(Duration::from_millis));
            }
            return;
        }
        if let Some(deadline) = self.drop_reveal_deadline() {
            if let Some(sched) = &mut self.scheduler {
                sched.set_interaction_once(deadline);
            }
            return;
        }
        // At rest the collapsed dock is watched by `EdgeWatcher` (Raw Input 0 Hz).
        // Expanded dock avoids 62.5 Hz polling: parks at 0 Hz when auto-collapse is blocked
        // (pinned / search / modal / child), uses a gentle 250 ms fallback while the pointer
        // rests inside (paired with instant `WM_MOUSELEAVE` wakeup), and schedules a single
        // exact `wake_at` deadline during leave-collapse countdown.
        if let Some(anchor) = self.phase.dock_anchor().cloned()
            && !self.phase.is_collapsed()
        {
            let now = Instant::now();
            let guard = self.auto_hide_guard(app);
            let cursor = platform::cursor();
            let strip = self.edge_strip_px();
            let hotzone = anchor.reveal_hotzone_for_scope(strip, self.settings.corner_reveal_only);
            let pointer_inside =
                docking::contains(anchor.visible, cursor) || hotzone.contains(cursor);
            let on_resize_border =
                platform::cursor_on_resize_border(hwnd, cursor, self.main_resize_mask());
            let near_edge = docking::near_expanded_edge(
                anchor.visible,
                anchor.edge,
                cursor,
                docking::edge_near_margin_px(anchor.os_scale),
            );
            let delay_ms = docking::effective_collapse_delay_ms(
                self.settings.edge_collapse_delay_ms,
                near_edge,
            );
            let plan = plan_docked_expanded_interaction(
                self.settings.effective_edge_hide(),
                guard.blocks_edge_auto_collapse(),
                pointer_inside || on_resize_border,
                self.edge_hold.is_active(),
                self.resize_grace_until,
                self.edge_leave_since,
                delay_ms,
                now,
            );
            if let Some(sched) = &mut self.scheduler {
                match plan {
                    DockInteractionPlan::None => sched.set_interaction(None),
                    DockInteractionPlan::Fallback(d) => sched.set_interaction(Some(d)),
                    DockInteractionPlan::OneShot(at) => sched.set_interaction_once(at),
                }
            }
            return;
        }
        if let Some(sched) = &mut self.scheduler {
            sched.set_interaction(None);
        }
    }

    pub fn should_poll_tick(&self, app: &AppControl<'_>) -> bool {
        should_poll_tick_flags(
            self.is_main_visible(app),
            self.is_settings_visible(app),
            self.is_editor_visible(app),
            self.any_child_pending(),
            self.phase.dock_anchor().is_some(),
            self.settings.effective_edge_hide(),
            self.phase.is_collapsed(),
            self.edge_motion.is_some(),
            self.edge_strip_px(),
            self.policy.protection() != Protection::Normal,
            self.phase.has_protection_resume(),
        )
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

    fn foreground_signals(&mut self) -> Signals {
        #[cfg(test)]
        if let Some(desktop) = &self.test_desktop {
            return desktop.signals;
        }
        platform::collect_signals(&self.settings, &mut self.protection_cache)
    }

    pub fn evaluate(&mut self, app: &mut AppControl<'_>) {
        if let Some(sched) = &mut self.scheduler {
            sched.cancel_eval_debounce();
        }
        let mut signals = self.foreground_signals();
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

    pub(super) fn mouse_hook_config(&self, allowed: bool) -> MouseHookConfig {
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
            && ((self.settings_window.hwnd_initialized
                && shell::is_recording_alt_held(self.settings_hwnd(app)))
                || (self.editor_window.hwnd_initialized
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

    pub(super) fn apply_protection(
        &mut self,
        signal: Protection,
        now: Instant,
        hold: bool,
        app: &mut AppControl<'_>,
    ) {
        let previous = self.policy.protection();
        let changed = self.policy.update(signal, now, hold);
        if changed {
            self.mark_redraw();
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
        self.sync_tray_tooltip();
        self.sync_edge_watcher(app);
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
        self.restore_dock_collapsed(Some(anchor), app);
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
            self.restore_dock_collapsed(Some(anchor), app);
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
        self.edge_dismiss_wait_for_exit = false;
        self.main_view.drop_hover = false;
        self.main_view.drop_reveal = None;
        self.clear_grid_focus();
        self.settings_state.recording_hotkey = false;
        self.settings_state.recording_pin_shortcut = false;
        self.editor_state.recording_keystroke = false;
        self.sync_summon_inputs();
        let was_visible = self.is_main_visible(app);
        self.edge_watch_gen = self.edge_watch_gen.wrapping_add(1);
        self.clear_pending_edge_reveal();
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
        // CPUI's own hide/show resets the view's occlusion, so the next docked appearance must
        // report it again rather than be deduplicated against a stale value.
        self.main_occluded_applied = false;
        self.pending_main_occluded = None;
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
        self.sync_edge_watcher(app);
        for (win, hwnd) in [
            (window_settings(), self.settings_hwnd(app)),
            (window_editor(), self.editor_hwnd(app)),
        ] {
            if app.windows().contains(&win) {
                app.hide_window(win);
                if hwnd != 0 {
                    shell::topmost(hwnd, false);
                }
            }
        }
        self.trim_icons_for_inactive_window();
        self.main_view.more_open = false;
        self.mark_redraw();
        self.sync_poll_timer(app);
    }

    pub(super) fn ensure_main_hwnd_subclass(&mut self, app: &AppControl<'_>) {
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
                    (
                        plan.target_rect,
                        plan.work,
                        plan.monitor_bounds,
                        plan.os_scale,
                        plan.monitor,
                    )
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
                let (m_work, m_bounds, os_scale, monitor) = platform::monitor_info_for_rect(rect)
                    .map(|i| (i.work, i.bounds, i.os_scale, i.name))
                    .unwrap_or((work, work, shell::os_scale_factor(hwnd), String::new()));
                Some((rect, m_work, m_bounds, os_scale, monitor))
            });
            if self.settings.effective_edge_hide()
                && let Some((r, work, bounds, os_scale, monitor)) = resolved
            {
                let saved_edge = self
                    .phase
                    .persisted_edge()
                    .or_else(|| self.saved_window.edge.and_then(Edge::from_id));
                let anchor = saved_edge
                    .map(|edge| {
                        DockAnchor::with_monitor_bounds(
                            edge,
                            r,
                            work,
                            bounds,
                            os_scale,
                            monitor.clone(),
                        )
                    })
                    .or_else(|| {
                        docking::dock(r, work, 0).map(|(edge, aligned)| {
                            DockAnchor::with_monitor_bounds(
                                edge,
                                aligned,
                                work,
                                bounds,
                                os_scale,
                                monitor.clone(),
                            )
                        })
                    });
                if let Some(anchor) = anchor {
                    self.phase.dock_at(anchor, false);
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
        self.edge_watch_gen = self.edge_watch_gen.wrapping_add(1);
        self.clear_pending_edge_reveal();
        self.restore_dock_after_launch = None;
        self.summon_return_anchor = None;
        self.edge_dismiss_wait_for_exit = false;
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
        self.sync_edge_watcher(app);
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
                self.restore_dock_collapsed(None, app);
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
            self.phase.dock_at(anchor, false);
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
        let was_collapsed_dock = !reposition
            && !already_visible
            && self.phase.dock_anchor().is_some()
            && self.phase.is_collapsed();
        let visible_edge = !reposition
            && self.is_main_visible(app)
            && self.phase.dock_anchor().is_some()
            && (self.edge_progress > 0.0 || self.edge_motion.is_some());

        self.edge_dismiss_wait_for_exit = false;
        self.edge_watch_gen = self.edge_watch_gen.wrapping_add(1);
        self.clear_pending_edge_reveal();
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

        let animate_from_edge = was_collapsed_dock
            && platform::animations_enabled()
            && !self.auto_hide_guard(app).auxiliary_open();
        if animate_from_edge && let Some(anchor) = self.phase.dock_anchor().cloned() {
            let resolved = self.reconcile_anchor_bounds(&anchor, hwnd);
            self.phase.dock_at(resolved.clone(), true);
            self.sync_dock_overhang_force(true, app);
            let pad = self.dock_overhang_for(resolved.edge);
            shell::move_clipped(
                hwnd,
                resolved.hidden_position(self.edge_strip_px(), pad),
                resolved.work,
            );
            self.edge_progress = 1.0;
            self.edge_motion = None;
            self.pending_edge_reveal = true;
            self.pending_edge_reveal_animated = true;
            self.pending_main_paint_now = false;
            self.sync_edge_appearance(app);
            shell::set_opacity(hwnd, 1.0, false);
        }

        if !already_visible {
            if platform::native_ready(hwnd) {
                self.apply_main_topmost(animate_from_edge || self.wants_topmost(), app);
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
        } else if animate_from_edge {
            self.edge_progress = 1.0;
            self.edge_motion = None;
            self.edge_since = Instant::now();
            self.sync_edge_watcher(app);
        } else if visible_edge && !self.auto_hide_guard(app).auxiliary_open() {
            if self.phase.is_collapsed() && self.edge_motion.is_none() && self.edge_progress >= 0.99
            {
                self.prepare_edge_reveal(platform::animations_enabled(), true, app);
            } else {
                self.animate_edge(false, app);
                self.edge_since = Instant::now();
            }
        } else {
            self.user_summon_edge(app);
            self.sync_dock_geometry(app);
            if already_visible {
                shell::request_redraw_hwnd(hwnd);
            }
        }

        self.apply_main_topmost(
            self.edge_motion.is_some() || self.pending_edge_reveal || self.wants_topmost(),
            app,
        );
        if already_visible {
            if !self.pending_edge_reveal {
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
            }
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
            self.main_view.inline_edit.is_some(),
            self.main_view.search_open,
            self.main_view.batch_mode,
            self.main_view.more_open,
        );
        if can_toggle_off {
            if self.phase.dock_anchor().is_some()
                && self.settings.effective_edge_hide()
                && !self.main_view.pinned
            {
                self.dismiss_docked_edge(app);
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
            let (work, bounds, os_scale, monitor) = platform::monitor_info_for_rect(actual)
                .map(|i| (i.work, i.bounds, i.os_scale, i.name))
                .unwrap_or((
                    live_work,
                    live_work,
                    shell::os_scale_factor(hwnd),
                    String::new(),
                ));
            let threshold = (14.0 * os_scale).round() as i32;
            if let Some((edge, aligned)) = docking::dock(actual, work, threshold) {
                let anchor =
                    DockAnchor::with_monitor_bounds(edge, aligned, work, bounds, os_scale, monitor);
                self.phase.dock_at(anchor, false);
                self.edge_progress = 0.0;
                self.edge_motion = None;
                self.sync_dock_overhang_force(true, app);
                self.save_window(true, app);
            }
        }

        if self.settings.corner_reveal_only != previous.corner_reveal_only
            && self.phase.dock_edge().is_some_and(Edge::is_corner)
        {
            // Discard queued hover notifications from the previous corner hotzone.
            self.edge_watch_gen = self.edge_watch_gen.wrapping_add(1);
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
        if self.settings.font_family != previous.font_family
            || self.settings.language != previous.language
        {
            app.set_fonts(crate::theme::user_fonts(
                i18n::is_en(),
                &self.settings.font_family,
            ));
        }
        if self.settings.text_scale_percent != previous.text_scale_percent
            || self.settings.font_family != previous.font_family
            || self.settings.center_category_names != previous.center_category_names
        {
            self.mark_redraw();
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
        self.sync_edge_watcher(app);
        self.schedule_interaction(app);
        self.sync_poll_timer(app);
    }
}
