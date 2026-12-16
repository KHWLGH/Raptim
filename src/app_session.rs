// Window lifecycle and browsing state helpers for `App`.
use super::*;

impl App {
    pub(super) fn preview_drop(&mut self, data: &slint::DataTransfer, category: i64) -> bool {
        let Some(id) = dragged_id(data) else {
            return false;
        };
        if category <= 0
            || self.main.get_busy()
            || self.main.get_interacting()
            || !self.icon_index.contains_key(&id)
        {
            return false;
        }
        let copy = platform::key_modifiers() & 2 != 0;
        let source_linked = self
            .icon_index
            .get(&id)
            .and_then(|slot| self.entries.get(slot.index))
            .is_some_and(|e| self.settings.is_linked_category(e.collection_id));
        if self.settings.is_linked_category(category) || (!copy && source_linked) {
            self.drop_preview = None;
            self.main.set_drop_clash(true);
            self.main.set_drop_hint(
                raptim::i18n::t(
                    "关联文件夹分类为只读镜像，不支持拖放修改",
                    "Linked folder category is a read-only mirror",
                )
                .into(),
            );
            return false;
        }
        let key = (id, category, copy);
        if self.drop_preview != Some(key) {
            self.drop_preview = Some(key);
            let clash = self.store.drop_clashes(id, category, copy).unwrap_or(true);
            self.main.set_drop_clash(clash);
            let label = if clash {
                raptim::i18n::t("目标已存在", "Already exists")
            } else if copy {
                raptim::i18n::t("复制到", "Copy to")
            } else {
                raptim::i18n::t("移动到", "Move to")
            };
            self.main
                .set_drop_hint(format!("{label} · {}", self.collection_name(category)).into());
        }
        !self.main.get_drop_clash()
    }
    pub(super) fn drop_item(
        &mut self,
        id: i64,
        category: i64,
        anchor: Option<(i64, bool)>,
    ) -> Result<i64> {
        let copy = platform::key_modifiers() & 2 != 0;
        let result = if let Some((before, after)) = anchor {
            self.store.place_entry(id, before, after, copy)?
        } else if copy {
            self.store.copy_to_collection(id, category)?
        } else {
            self.store.move_to_category_end(id, category)?;
            id
        };
        self.browsing.collapsed.remove(&category);
        Ok(result)
    }
    pub(super) fn restore_protected_edge(&mut self) {
        // Re-checked here: this collapses the window onto the edge strip and raises it, which is
        // still a covering topmost. Returning before `take_protection_resume` keeps the anchor for
        // a later genuine release (Strict -> Fullscreen is a de-escalation, not a release).
        if !self
            .policy
            .allows(ShowSource::Restore, self.policy.ticket())
        {
            return;
        }
        let Some(anchor) = self
            .phase
            .take_protection_resume(self.settings.effective_edge_hide(), self.main.get_pinned())
        else {
            return;
        };
        self.restore_dock_collapsed(Some(anchor), true);
    }

    pub(super) fn install_editor_drop(&mut self, generation: u64) {
        let Some(session) = self.editor.as_ref().filter(|s| s.generation == generation) else {
            return;
        };
        if session._drop.is_some() || session.drop_failed {
            session
                .drop_settled
                .store(true, std::sync::atomic::Ordering::Relaxed);
            return;
        }
        if !platform::native_ready(session.window.window()) {
            return;
        }
        let sink = self.events.clone();
        let result =
            platform::drop_target::Registration::new(session.window.window(), move |event| {
                if let platform::drop_target::DropEvent::Data(
                    raptim::importing::ExternalDrop::Files(paths),
                    _,
                    _,
                ) = event
                    && paths.len() == 1
                {
                    sink.send(AppEvent::EditorImageDropped {
                        generation,
                        path: paths[0].to_string_lossy().into_owned(),
                    });
                }
            });
        if let Some(session) = self.editor.as_mut().filter(|s| s.generation == generation) {
            match result {
                Ok(registration) => {
                    session._drop = Some(registration);
                }
                Err(error) => {
                    session.drop_failed = true;
                    session.window.set_error(
                        format!(
                            "{}: {error}",
                            raptim::i18n::t("图片拖入不可用", "Image drop unavailable")
                        )
                        .into(),
                    );
                }
            }
            session.drop_settled.store(
                session._drop.is_some() || session.drop_failed,
                std::sync::atomic::Ordering::Relaxed,
            );
        }
    }
    pub(super) fn initialize_native_state(&mut self) {
        // The first show can precede winit's resumed event. Do not convert saved
        // DIP sizes or register OLE until the native window and its DPI exist.
        if !self.main.window().is_visible() || platform::geometry(self.main.window()).is_none() {
            return;
        }
        if !self.position_restored {
            platform::launcher_window(self.main.window());
            let restored = if self.saved_window.valid_geometry() {
                self.main_base_logical = Some((self.saved_window.width, self.saved_window.height));
                platform::restore_saved(self.main.window(), &self.saved_window)
            } else {
                self.main_base_logical = Some((396.0, 540.0));
                windowing::apply_window_scale(
                    self.main.window(),
                    Some((396.0, 540.0)),
                    (320.0, 360.0),
                    true,
                );
                None
            };
            self.sync_all_scale_themes();
            let resolved = restored.or_else(|| {
                let (rect, work) = platform::geometry(self.main.window())?;
                let (m_work, os_scale, monitor) =
                    platform::monitor_info_for_rect(rect).unwrap_or((
                        work,
                        platform::os_scale_factor(self.main.window()),
                        String::new(),
                    ));
                Some((rect, m_work, os_scale, monitor))
            });
            if self.settings.effective_edge_hide()
                && let Some((r, work, os_scale, monitor)) = resolved
            {
                let saved_edge = self.phase.persisted_edge().or_else(|| {
                    self.saved_window
                        .edge
                        .and_then(raptim::docking::Edge::from_id)
                });
                let anchor = saved_edge
                    .map(|edge| {
                        raptim::docking::DockAnchor::new(edge, r, work, os_scale, monitor.clone())
                    })
                    .or_else(|| {
                        raptim::docking::dock(r, work, 0).map(|(edge, aligned)| {
                            raptim::docking::DockAnchor::new(
                                edge,
                                aligned,
                                work,
                                os_scale,
                                monitor.clone(),
                            )
                        })
                    });
                if let Some(anchor) = anchor {
                    self.phase.dock_at(anchor, false, false);
                    self.edge_progress = 0.;
                    self.edge_motion = None;
                    self.sync_dock_overhang_force(true);
                    self.edge_hold
                        .arm(Instant::now(), platform::app_has_focus());
                } else {
                    self.phase.float_window();
                }
            } else {
                self.phase.float_window();
            }
            self.position_restored = true;
            self.apply_main_topmost(self.edge_motion.is_some() || self.wants_topmost());
            self.apply_theme();
        }
        self.install_external_drop();
    }

    pub(super) fn install_external_drop(&mut self) {
        if self.external_drop.is_some() {
            return;
        }
        let weak = self.main.as_weak();
        let sink = self.events.clone();
        match platform::drop_target::Registration::new(self.main.window(), move |event| {
            use platform::drop_target::DropEvent;
            let sink = sink.clone();
            let _ = weak.upgrade_in_event_loop(move |ui| match event {
                DropEvent::Hover(x, y) | DropEvent::Data(_, x, y) => {
                    if let Some((r, _)) = platform::geometry(ui.window()) {
                        ui.set_external_x((x - r.x) as f32 / ui.window().scale_factor());
                        ui.set_external_y((y - r.y) as f32 / ui.window().scale_factor());
                    }
                    ui.set_drop_hover(true);
                    if let DropEvent::Data(value, _, _) = event {
                        slint::Timer::single_shot(Duration::ZERO, move || {
                            sink.send(AppEvent::ExternalDrop(value));
                        });
                    }
                }
                DropEvent::Leave => ui.set_drop_hover(false),
            });
        }) {
            Ok(r) => self.external_drop = Some(r),
            Err(e) => self.status(format!(
                "{}: {e}",
                raptim::i18n::t("外部拖入不可用", "External drop unavailable")
            )),
        }
    }

    pub(super) fn handle_external_drop(&mut self, drop_data: raptim::importing::ExternalDrop) {
        if !self.allowed(ShowSource::Editor) {
            self.main.set_drop_hover(false);
            return;
        }
        let destination = if self.main.get_external_category() != 0 {
            self.category_for(i64::from(self.main.get_external_category()))
        } else if self.settings.hide_category_rail && self.grid_layout.has_headers {
            let inset_top = if self.main.get_dock_top() {
                self.main.get_dock_overhang()
            } else {
                0.0
            };
            let local_y = self.main.get_external_y() - inset_top - 77.0;
            let content_y = -self.main.get_grid_scroll_y() + local_y.max(0.0);
            self.grid_layout
                .category_at_y(content_y)
                .map(|id| self.category_for(id))
                .unwrap_or(self.collection)
        } else {
            self.collection
        };
        self.main.set_drop_hover(false);
        if self.settings.is_linked_category(destination) {
            self.status(raptim::i18n::t(
                "关联文件夹分类为只读镜像，请直接将文件放入对应文件夹",
                "Linked folder category is a read-only mirror; place files directly in the folder",
            ));
            return;
        }
        match drop_data {
            raptim::importing::ExternalDrop::Files(paths) => {
                if paths.is_empty() {
                    self.status(raptim::i18n::t(
                        "每次最多添加 500 项",
                        "You can add at most 500 items at once",
                    ));
                } else if let Err(e) = self.queue_files(paths, destination) {
                    self.status(e);
                }
            }
            raptim::importing::ExternalDrop::Text(text) => {
                self.add_dropped_url_entries(raptim::importing::url_entries(&text, destination));
            }
            raptim::importing::ExternalDrop::BrowserUrl { url, title } => {
                self.add_dropped_url_entries(
                    raptim::importing::browser_url_entry(&url, &title, destination)
                        .map(|entry| vec![entry]),
                );
            }
        }
    }

    fn add_dropped_url_entries(&mut self, parsed: Result<Vec<Entry>>) {
        match parsed.and_then(|entries| self.store.add_entries_with_ids(&entries)) {
            Ok((ids, duplicates)) => {
                let added = ids.len();
                self.status(if raptim::i18n::is_en() {
                    format!("Added {added} item(s), skipped {duplicates} duplicate(s)")
                } else {
                    format!("已添加 {added} 项，跳过 {duplicates} 项重复目标")
                });
                self.report_refresh();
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

    /// A backfilled or refreshed icon replaces one blob in place, then asks the band sweep to
    /// re-decode just that row. The previous shape ran `save_entry` plus a full `refresh()` per
    /// reply, so a 300-row startup backfill re-read the whole library about twenty times right
    /// after the first paint.
    pub(super) fn replace_icon(&mut self, id: i64, icon: Vec<u8>) -> bool {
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
        self.icon_cache.remove_all(&id);
        self.icon_rows_dirty |= self.visible_icons.iter().any(|(vid, _)| *vid == id);
        true
    }
    pub(super) fn update_visible_icons(&mut self) -> bool {
        if !self.main.window().is_visible() && self.visible_icons.is_empty() {
            return false;
        }
        let scale_factor = self.main.window().scale_factor();
        let grid_edge =
            raptim::icons::target_physical_edge(self.grid_icon_logical_px(), scale_factor);
        let search_edge = raptim::icons::target_physical_edge(24, scale_factor);
        let (grid_start, grid_end) = self.grid_layout.visible_item_range(
            self.main.get_grid_scroll_y(),
            self.main.get_grid_viewport_height().max(360.0),
            (self.grid_row_height_px() * 2) as f32,
        );
        let mut bands = vec![(
            self.main.get_items(),
            &self.grid_ids[..],
            grid_start.min(self.grid_ids.len()),
            grid_end.min(grid_start + 512).min(self.grid_ids.len()),
            grid_edge,
        )];
        if self.main.get_search_open() {
            let start = (self.main.get_search_first().max(0) as usize).min(self.result_ids.len());
            let count = self.main.get_search_visible_count().clamp(12, 512) as usize;
            let end = (start + count).min(self.result_ids.len());
            bands.push((
                self.main.get_results(),
                &self.result_ids[..],
                start,
                end,
                search_edge,
            ));
        }
        let mut visible_pairs = std::collections::HashSet::new();
        for (_, ids, start, end, edge) in &bands {
            for &id in &ids[*start..*end] {
                if visible_pairs.len() < 512 {
                    visible_pairs.insert((id, *edge));
                }
            }
        }
        let changed_rows = self
            .icon_cache
            .drain_pairs(&self.icon_index, &visible_pairs);
        let changed =
            (!changed_rows.is_empty()).then(|| changed_rows.into_iter().collect::<HashSet<_>>());
        let mut missing_pairs = Vec::new();
        let mut missing_ids_set = std::collections::HashSet::new();
        for &(id, edge) in &visible_pairs {
            if !self.has_icon.contains(&id) {
                self.icon_cache.remove_all(&id);
                continue;
            }
            if let Some(&raptim::icons::IconKey { fingerprint, .. }) = self.icon_index.get(&id)
                && missing_pairs.len() < self.icon_cache.available_slots()
                && !self.icon_cache.touch_or_pending_for(id, fingerprint, edge)
            {
                missing_pairs.push((id, edge));
                missing_ids_set.insert(id);
            }
        }
        if !missing_ids_set.is_empty() {
            let missing_ids: Vec<i64> = missing_ids_set.into_iter().collect();
            if let Ok(icons) = self.store.icon_bytes_batch(&missing_ids) {
                let by_id: HashMap<i64, Vec<u8>> = icons.into_iter().collect();
                for (id, edge) in missing_pairs {
                    if let Some(bytes) = by_id.get(&id)
                        && let Some(&raptim::icons::IconKey { fingerprint, .. }) =
                            self.icon_index.get(&id)
                    {
                        self.icon_cache
                            .request_owned_for(id, fingerprint, edge, bytes.clone());
                    }
                }
            }
        }
        let icons_invalidated = std::mem::take(&mut self.icon_rows_dirty);
        if visible_pairs == self.visible_icons && changed.is_none() && !icons_invalidated {
            return false;
        }
        // Rows hold their icon reference until they leave the band, so the sweep covers the
        // previous band too.
        let previous = std::mem::take(&mut self.icon_bands);
        let mut rows_changed = false;
        for (index, (model, ids, start, end, edge)) in bands.iter().enumerate() {
            // A band with no history means its model was just rebuilt: `display_item` ran before
            // `visible_icons` was cleared, so those rows carry icons from the old band and every
            // row in range has to be rewritten.
            let tracked = previous.get(index).is_some();
            let (was_start, was_end) = previous.get(index).copied().unwrap_or((*start, *end));
            for i in (*start).min(was_start)..(*end).max(was_end) {
                let Some(&id) = ids.get(i) else {
                    continue;
                };
                let pair = (id, *edge);
                let now_in = (*start..*end).contains(&i) && visible_pairs.contains(&pair);
                let was_in =
                    (was_start..was_end).contains(&i) && self.visible_icons.contains(&pair);
                if tracked
                    && now_in == was_in
                    && !icons_invalidated
                    && !changed.as_ref().is_some_and(|rows| rows.contains(&pair))
                {
                    continue;
                }
                if let Some(mut item) = model.row_data(i) {
                    let (icon, drag) = if now_in {
                        self.item_icons(id, *edge)
                    } else {
                        Default::default()
                    };
                    if item.icon != icon || item.drag_icon != drag {
                        item.icon = icon;
                        item.drag_icon = drag;
                        model.set_row_data(i, item);
                        rows_changed = true;
                    }
                }
            }
            self.icon_bands.push((*start, *end));
        }
        self.visible_icons = visible_pairs;
        rows_changed
    }
    pub(super) fn schedule_interaction(&self) {
        let animating = self.main.window().is_visible() && self.edge_motion.is_some();
        self.frame_clock.set_active(animating);
        if animating {
            self.interaction_timer.stop();
            return;
        }
        let docked = self.phase.dock_anchor().is_some();
        let edge_watch = raptim::docking::needs_edge_watch(
            docked,
            self.phase.is_collapsed(),
            self.settings.edge_hover_reveal,
        );
        let Some(delay) = raptim::session::interaction_interval(
            self.main.window().is_visible(),
            // The focus fade only runs in the undocked branch of tick_window; an expanded docked
            // launcher already runs on the 16 ms edge-watch cadence.
            !docked && self.focus_hide_active(),
            edge_watch
                || self.drag.is_engaged()
                || self.was_sizing
                || platform::is_sizing(self.main.window()),
            self.collapsed_far,
        ) else {
            self.interaction_timer.stop();
            return;
        };
        // Keep the probe armed even when a nested native event loop has the App borrowed.
        let delay = Duration::from_millis(delay);
        if self.interaction_timer.running() && self.interaction_timer.interval() == delay {
            return;
        }
        self.interaction_timer.stop();
        let weak = self.weak_self.clone();
        self.interaction_timer
            .start(slint::TimerMode::Repeated, delay, move || {
                if let Some(app) = weak.upgrade()
                    && let Ok(mut app) = app.try_borrow_mut()
                {
                    if !app.collapsed_probe() {
                        app.tick_window(true);
                    }
                    app.schedule_interaction();
                }
            });
    }
    pub(super) fn focus_hide_active(&self) -> bool {
        self.settings.hide_on_focus_loss
            && !platform::app_has_focus()
            && !self.auto_hide_guard().blocks_focus_loss_hide()
    }
    pub(super) fn save_window(&mut self, force: bool) {
        // Never overwrite persisted dock/position state before initial native restoration completes,
        // or after the window has already transitioned to Hidden / ProtectedSuspended.
        if !self.position_restored || !can_save_window_phase(&self.phase) {
            return;
        }
        if (!force
            && (self.drag.is_engaged()
                || self.edge_motion.is_some()
                || platform::is_sizing(self.main.window())))
            || !self.main.window().is_visible()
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
            let Some((actual, work)) = self.main_geometry() else {
                return;
            };
            (actual, work, platform::monitor_name(actual), None)
        };
        if work.width < 160 || work.height < 160 || rect.width < 100 || rect.height < 100 {
            return;
        }
        let scale = self.main.window().scale_factor().max(0.5);
        let base = windowing::reconcile_base_logical(
            self.main_base_logical,
            rect,
            work,
            scale,
            (320.0, 360.0),
        );
        self.main_base_logical = Some(base);
        let candidate = raptim::session::WindowState {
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
    pub(super) fn remember_view(&mut self) {
        let focus = if self.main.get_search_open() {
            self.main.get_saved_selection()
        } else {
            self.main.get_selected_id()
        };
        let view_key = if self.settings.hide_category_rail {
            -self.group
        } else {
            self.collection
        };
        self.browsing
            .views
            .insert(view_key, (self.main.get_grid_scroll(), focus));
        self.browsing
            .group_categories
            .insert(self.group, self.collection);
    }
    pub(super) fn restore_view(&mut self) {
        let view_key = if self.settings.hide_category_rail {
            -self.group
        } else {
            self.collection
        };
        let (scroll, focus) = self
            .browsing
            .views
            .get(&view_key)
            .copied()
            .unwrap_or_default();
        let viewport_h = self.main.get_grid_viewport_height();
        let clamped = if viewport_h > 1.0 {
            self.grid_layout.clamped_scroll_y(scroll, viewport_h)
        } else {
            scroll.min(0.0)
        };
        self.main.set_grid_scroll(clamped);
        self.sync_visible_grid_rows(false);
        let id =
            if self.collection_ids.contains(&i64::from(focus)) && self.main.get_keyboard_focus() {
                focus
            } else {
                0
            };
        self.main.set_selected_id(id);
    }
    pub(super) fn displayed_ids(&self) -> &[i64] {
        if self.main.get_search_open() {
            &self.result_ids
        } else {
            &self.grid_ids
        }
    }
    pub(super) fn clear_batch(&mut self) {
        self.reset_batch_selection();
        self.main.set_batch_mode(false);
        self.clear_grid_focus();
        self.rebuild_grid_rows();
    }
    pub(super) fn refresh_review(&mut self) {
        if self.main.get_review_selected() {
            if self.browsing.selected.is_empty() {
                self.dismiss_search_state();
            } else {
                self.render_search();
                self.update_visible_icons();
            }
        }
    }
    pub(super) fn reset_batch_selection(&mut self) {
        if self.main.get_review_selected() {
            self.dismiss_search_state();
        }
        let row_flags = !self.browsing.selected.is_empty() || self.main.get_batch_count() != 0;
        self.browsing.clear_selection();
        self.main.set_batch_count(0);
        self.main.set_batch_confirm(false);
        self.main.set_batch_target_open(false);
        self.main.set_batch_error("".into());
        self.main.set_batch_all_selected(false);
        if row_flags {
            self.update_selection();
        }
    }
    pub(super) fn selected_counts(&self) -> HashMap<i64, i32> {
        let mut counts = HashMap::new();
        if self.settings.hide_category_rail && self.main.get_batch_mode() {
            for id in &self.browsing.selected {
                if let Some(key) = self.icon_index.get(id) {
                    *counts
                        .entry(self.entries[key.index].collection_id)
                        .or_default() += 1;
                }
            }
        }
        counts
    }
    pub(super) fn category_selection_stats(
        category_id: i64,
        total: i32,
        counts: &HashMap<i64, i32>,
    ) -> (i32, i32) {
        let selected = counts.get(&category_id).copied().unwrap_or_default();
        let state = if total == 0 || selected == 0 {
            0
        } else if selected == total {
            2
        } else {
            1
        };
        (state, selected)
    }
    pub(super) fn toggle_batch_category(&mut self, category_id: i64) {
        if !self.main.get_batch_mode() || self.settings.is_linked_category(category_id) {
            return;
        }
        let cat_ids: Vec<i64> = self
            .entries
            .iter()
            .filter(|e| e.collection_id == category_id)
            .map(|e| e.id)
            .collect();
        if cat_ids.is_empty() {
            return;
        }
        self.browsing.toggle_visible(&cat_ids);
        self.update_selection();
    }
    pub(super) fn update_selection(&self) {
        for model in [self.main.get_items(), self.main.get_results()] {
            for i in 0..model.row_count() {
                if let Some(mut item) = model.row_data(i) {
                    let checked = self.browsing.selected.contains(&i64::from(item.id));
                    if item.checked != checked {
                        item.checked = checked;
                        model.set_row_data(i, item);
                    }
                }
            }
        }
        let sections = self.main.get_waterfall_sections();
        let counts = self.selected_counts();
        for i in 0..sections.row_count() {
            if let Some(mut section) = sections.row_data(i) {
                let (state, selected) = Self::category_selection_stats(
                    i64::from(section.category_id),
                    section.total_count,
                    &counts,
                );
                if section.select_state != state || section.selected_count != selected {
                    section.select_state = state;
                    section.selected_count = selected;
                    sections.set_row_data(i, section);
                }
            }
        }
        self.update_selection_count();
    }
    pub(super) fn update_selection_count(&self) {
        let selectable: Vec<i64> = self
            .displayed_ids()
            .iter()
            .copied()
            .filter(|id| {
                self.icon_index
                    .get(id)
                    .and_then(|slot| self.entries.get(slot.index))
                    .is_some_and(|e| !self.settings.is_linked_category(e.collection_id))
            })
            .collect();
        let visible = selectable
            .iter()
            .filter(|id| self.browsing.selected.contains(id))
            .count();
        self.main
            .set_batch_count(self.browsing.selected.len() as i32);
        self.main
            .set_batch_hidden(self.browsing.selected.len().saturating_sub(visible) as i32);
        self.main
            .set_batch_all_selected(!selectable.is_empty() && visible == selectable.len());
    }
    fn build_destination_nodes(
        &self,
        expanded: &std::collections::HashSet<i64>,
    ) -> Vec<DestinationNode> {
        let mut nodes = Vec::new();
        for group in self.collections.iter().filter(|c| c.parent_id.is_none()) {
            let children: Vec<_> = self
                .collections
                .iter()
                .filter(|c| {
                    c.parent_id == Some(group.id) && !self.settings.is_linked_category(c.id)
                })
                .collect();
            if children.is_empty() {
                continue;
            }
            let is_expanded = expanded.contains(&group.id);
            nodes.push(DestinationNode {
                id: group.id as i32,
                parent: 0,
                name: group.name.clone().into(),
                expanded: is_expanded,
            });
            if is_expanded {
                nodes.extend(children.into_iter().map(|c| DestinationNode {
                    id: c.id as i32,
                    parent: group.id as i32,
                    name: c.name.clone().into(),
                    expanded: false,
                }));
            }
        }
        nodes
    }
    fn batch_tree(&self) {
        let nodes = self.build_destination_nodes(&self.batch_expanded);
        self.main
            .set_batch_nodes(Rc::new(VecModel::from(nodes)).into());
    }
    /// The same group/category tree the organizer uses, driven by the editor's own expansion set.
    fn collection_tree(&mut self) {
        let nodes = self.build_destination_nodes(&self.editor_expanded);
        let count = nodes.len() as i32;
        let editor = match self.editor.as_ref() {
            Some(session) => session.window.clone_strong(),
            None => return,
        };
        editor.set_collection_nodes(Rc::new(VecModel::from(nodes)).into());
        editor.set_collection_cursor(editor.get_collection_cursor().clamp(0, (count - 1).max(0)));
    }
    pub(super) fn pick_collection(&mut self) {
        let current = self.collections.iter().find(|c| {
            c.id == i64::from(
                self.editor
                    .as_ref()
                    .map_or(0, |e| e.window.get_collection_id()),
            )
        });
        self.editor_expanded.clear();
        if let Some(category) = current
            && let Some(parent) = category.parent_id
        {
            self.editor_expanded.insert(parent);
        } else if let Some(group) = current {
            self.editor_expanded.insert(group.id);
        }
        if let Some(session) = self.editor.as_ref() {
            session.window.set_collection_open(true);
        }
        self.collection_tree();
        if let Some(session) = self.editor.as_ref() {
            let selected = session.window.get_collection_id();
            let index = session
                .window
                .get_collection_nodes()
                .iter()
                .position(|n| n.id == selected)
                .unwrap_or(0) as i32;
            session.window.set_collection_cursor(index);
            session.window.invoke_focus_collection_tree();
        }
    }
    pub(super) fn collection_node(&mut self, id: i32) {
        let Some(session) = self.editor.as_ref() else {
            return;
        };
        let id = i64::from(id);
        let window = session.window.clone_strong();
        let Some(collection) = self.collections.iter().find(|c| c.id == id).cloned() else {
            return;
        };
        if collection.parent_id.is_none() {
            if !self.editor_expanded.remove(&id) {
                self.editor_expanded.insert(id);
            }
            self.collection_tree();
            return;
        }
        window.set_collection_id(id as i32);
        window.set_collection_name(self.collection_name(id));
        window.set_collection_open(false);
        window.invoke_focus_name();
    }
    pub(super) fn collection_key(&mut self, direction: i32) {
        let Some(session) = self.editor.as_ref() else {
            return;
        };
        let window = session.window.clone_strong();
        let nodes = window.get_collection_nodes();
        let Some(step) = step_destination_tree(&nodes, window.get_collection_cursor(), direction)
        else {
            return;
        };
        match step {
            TreeKeyStep::Cursor { next, .. } => window.set_collection_cursor(next),
            TreeKeyStep::ToggleGroup(id) | TreeKeyStep::ActivateLeaf(id) => {
                self.collection_node(id);
            }
        }
    }
    /// Filtered list handed to the picker. Filtering stays here so the view only renders the
    /// result rather than testing every installed app on each keystroke.
    pub(super) fn refresh_app_list(&mut self) {
        let Some(session) = &self.editor else {
            return;
        };
        let filter = session.window.get_picker_filter().to_lowercase();
        let shown: Vec<AppOption> = self
            .installed_apps
            .iter()
            .filter(|(aumid, name)| {
                filter.is_empty()
                    || name.to_lowercase().contains(&filter)
                    || aumid.to_lowercase().contains(&filter)
            })
            .map(|(aumid, name)| AppOption {
                name: name.clone().into(),
                aumid: aumid.clone().into(),
            })
            .collect();
        session
            .window
            .set_picker_shown(Rc::new(VecModel::from(shown)).into());
    }
    pub(super) fn open_app_picker(&mut self) {
        if !self.allowed(ShowSource::Editor) {
            return;
        }
        let Some(session) = &self.editor else {
            return;
        };
        session.window.set_picker_filter("".into());
        session.window.set_picker_aumid("".into());
        session.window.set_picker_name("".into());
        self.refresh_app_list();
        let Some(session) = &self.editor else {
            return;
        };
        session.window.set_picker_open(true);
        session.window.invoke_focus_picker_filter();
        let generation = session.generation;
        let sink = self.events.clone();
        std::thread::spawn(move || {
            let apps = platform::installed_apps();
            sink.send(AppEvent::InstalledAppsReady { generation, apps });
        });
    }
    pub(super) fn close_app_picker(&mut self) {
        let Some(session) = &self.editor else {
            return;
        };
        if !session.window.get_picker_open() {
            return;
        }
        session.window.set_picker_open(false);
        self.focus_editor_after_picker();
    }
    /// Dismissing the picker must leave the caret in the editor, not on the desktop.
    fn focus_editor_after_picker(&self) {
        if let Some(session) = &self.editor {
            platform::focus(session.window.window());
        }
    }
    pub(super) fn choose_app(&mut self, aumid: String, name: String) {
        self.close_app_picker();
        let Some(session) = &self.editor else {
            return;
        };
        session.window.set_target(aumid.into());
        if session.window.get_entry_name().trim().is_empty() {
            session.window.set_entry_name(name.into());
        }
        // Only a form that still has no icon gets the preview; a picked custom icon stays picked.
        let preview = session.icon.is_empty();
        if preview {
            self.extract_editor_icon();
        }
    }
    pub(super) fn batch_target(&mut self, action: i32) {
        if self.browsing.selected.is_empty() || !self.main.get_batch_mode() {
            return;
        }
        self.batch_expanded.clear();
        self.batch_expanded.insert(self.group);
        self.main.set_batch_action(action);
        self.main.set_batch_destination(0);
        self.main.set_batch_target_name("".into());
        self.main.set_batch_error("".into());
        self.batch_tree();
        self.main.set_batch_tree_index(
            self.main
                .get_batch_nodes()
                .iter()
                .position(|n| n.id == self.group as i32)
                .unwrap_or(0) as i32,
        );
        self.main.set_batch_target_open(true);
        self.main.invoke_focus_batch_tree();
    }
    pub(super) fn batch_node(&mut self, id: i32) {
        let Some(node) = self.collections.iter().find(|n| n.id == i64::from(id)) else {
            return;
        };
        if node.parent_id.is_none() {
            if !self.batch_expanded.remove(&node.id) {
                self.batch_expanded.insert(node.id);
            }
            self.batch_tree();
        } else {
            self.main.set_batch_destination(id);
            self.main
                .set_batch_target_name(self.collection_name(i64::from(id)));
            self.main.set_batch_error("".into());
        }
        self.main.set_batch_tree_index(
            self.main
                .get_batch_nodes()
                .iter()
                .position(|n| n.id == id)
                .unwrap_or(0) as i32,
        );
    }
    pub(super) fn batch_tree_key(&mut self, direction: i32) {
        let nodes = self.main.get_batch_nodes();
        let Some(step) = step_destination_tree(&nodes, self.main.get_batch_tree_index(), direction)
        else {
            return;
        };
        match step {
            TreeKeyStep::Cursor { next, row_id, leaf } => {
                self.main.set_batch_tree_index(next);
                if leaf && matches!(direction, -1 | 1 | 2) {
                    self.batch_node(row_id);
                }
            }
            TreeKeyStep::ToggleGroup(id) => self.batch_node(id),
            TreeKeyStep::ActivateLeaf(id) => {
                self.batch_node(id);
                self.batch_action(self.main.get_batch_action(), id);
            }
        }
    }
    pub(super) fn batch_action(&mut self, action: i32, destination: i32) {
        if !self.main.get_batch_mode()
            || self.browsing.selected.is_empty()
            || !(0..=2).contains(&action)
        {
            return;
        }
        if self.editor.is_some() || self.importing || self.file_dialog_open() {
            self.main.set_batch_error(
                raptim::i18n::t(
                    "请先完成编辑或收录",
                    "Finish editing or importing items first",
                )
                .into(),
            );
            return;
        }
        let ids = self.browsing.ordered_selection(
            self.displayed_ids(),
            self.entries.iter().map(|entry| entry.id),
        );
        if ids.len() != self.browsing.selected.len() {
            self.main.set_batch_error(
                raptim::i18n::t(
                    "项目已变化，请重新选择",
                    "Items changed; please select again",
                )
                .into(),
            );
            return;
        }
        let dest = (action != 2).then_some(i64::from(destination));
        let result = if action == 2 {
            self.remove_items(&ids)
        } else {
            self.store.batch_entries(&ids, dest, action == 1)
        };
        match result {
            Ok(()) => {
                self.remember_view();
                self.reset_batch_selection();
                self.report_refresh();
                self.update_selection();
                self.main.invoke_focus_browser();
                if action == 2 {
                    return;
                }
                self.status(if raptim::i18n::is_en() {
                    format!("Processed {} item(s)", ids.len())
                } else {
                    format!("已处理 {} 项", ids.len())
                });
            }
            Err(e) => self.main.set_batch_error(e.to_string().into()),
        }
    }
}

pub(super) fn can_save_window_phase(phase: &raptim::session::MainWindowPhase) -> bool {
    !matches!(
        phase,
        raptim::session::MainWindowPhase::Hidden { .. }
            | raptim::session::MainWindowPhase::ProtectedSuspended { .. }
    )
}

enum TreeKeyStep {
    Cursor { next: i32, row_id: i32, leaf: bool },
    ToggleGroup(i32),
    ActivateLeaf(i32),
}

fn step_destination_tree(
    nodes: &ModelRc<DestinationNode>,
    cursor: i32,
    direction: i32,
) -> Option<TreeKeyStep> {
    let index = cursor.max(0) as usize;
    let node = nodes.row_data(index)?;
    let last = i32::try_from(nodes.row_count())
        .unwrap_or(1)
        .saturating_sub(1);
    match direction {
        -1 | 1 => {
            let next = (cursor + direction).clamp(0, last);
            let target = nodes.row_data(next as usize)?;
            Some(TreeKeyStep::Cursor {
                next,
                row_id: target.id,
                leaf: target.parent != 0,
            })
        }
        2 if node.parent == 0 => {
            if node.expanded {
                step_destination_tree(nodes, index as i32, 1)
            } else {
                Some(TreeKeyStep::ToggleGroup(node.id))
            }
        }
        -2 if node.parent != 0 => nodes
            .iter()
            .position(|n| n.id == node.parent)
            .map(|parent| TreeKeyStep::Cursor {
                next: parent as i32,
                row_id: node.parent,
                leaf: false,
            }),
        -2 if node.expanded => Some(TreeKeyStep::ToggleGroup(node.id)),
        0 if node.parent == 0 => Some(TreeKeyStep::ToggleGroup(node.id)),
        0 => Some(TreeKeyStep::ActivateLeaf(node.id)),
        _ => None,
    }
}
