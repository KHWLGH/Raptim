// Typed event channel between background workers / native hooks and the Slint UI thread.
use super::*;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum DialogKind {
    EditorTarget,
    ProtectedApp,
    BackupDatabase,
    RestoreBackup,
    AddFiles,
    EditorIcon,
    EditorPeIcon,
    RelocateTarget,
    EditorWorkingDir,
    LinkFolder,
}

pub(super) enum AppEvent {
    Native(platform::NativeSignal, u64),
    WindowInteraction,
    WindowMoved,
    ViewportChanged,
    GridColumnsChanged,
    MainPanelClosed(i32),
    ThemeChanged,
    EnsureEditorDrop(u64),
    EditorImageDropped {
        generation: u64,
        path: String,
    },
    ExternalDrop(raptim::importing::ExternalDrop),
    StepGroup(i32),
    StepCategory(i32),
    NavigateGrid(raptim::session::GridNav),
    StepUiScale(i32),
    ScaleChanged,
    DockDpiChanged(raptim::docking::Edge, u32, u32, f32),
    DockMonitorSync,
    EvaluateProtection,
    EditorIconReady {
        epoch: u64,
        requested_target: String,
        icon: Vec<u8>,
    },
    EditorPeIconsReady {
        generation: u64,
        epoch: u64,
        source: PathBuf,
        auto_apply_single: bool,
        result: std::result::Result<Vec<raptim::icons::PeIconPreview>, String>,
    },
    EditorPeIconApplied {
        generation: u64,
        epoch: u64,
        result: std::result::Result<Vec<u8>, String>,
    },
    LinkedFolderScanned {
        epoch: u64,
        generation: u64,
        collection_id: i64,
        path: String,
        manual: bool,
        result: std::result::Result<raptim::importing::ScannedFolder, String>,
    },
    BatchIconsReady {
        epoch: u64,
        icons: Vec<(i64, String, Vec<u8>)>,
    },
    RefreshIconReady {
        epoch: u64,
        id: i64,
        key: String,
        old_rev: u64,
        new_icon: Vec<u8>,
    },
    FilesReady(std::result::Result<Vec<Entry>, String>),
    FileSelected {
        kind: DialogKind,
        value: String,
    },
    FilesPicked(Vec<PathBuf>),
    RestorePrepared {
        generation: u64,
        result: std::result::Result<Box<PreparedRestore>, String>,
    },
    BackupFinished(std::result::Result<(), String>),
    LaunchFinished(i64, Option<Failure>),
    DiscoveredAppsReady {
        generation: u64,
        collection_id: i64,
        apps: Vec<platform::DiscoveredApp>,
    },
    InstalledAppsReady {
        generation: u64,
        apps: Vec<(String, String)>,
    },
    BrokenCheckReady {
        epoch: u64,
        items: Vec<BrokenEntry>,
    },
    UpdateCheckReady {
        generation: u64,
        status: platform::UpdateStatus,
    },
}

#[derive(Clone)]
pub(super) struct EventSink {
    tx: std::sync::mpsc::Sender<AppEvent>,
    ui: slint::Weak<MainWindow>,
    wake_pending: std::sync::Arc<std::sync::atomic::AtomicBool>,
}

impl EventSink {
    pub(super) fn new(tx: std::sync::mpsc::Sender<AppEvent>, ui: slint::Weak<MainWindow>) -> Self {
        Self {
            tx,
            ui,
            wake_pending: std::sync::Arc::new(std::sync::atomic::AtomicBool::new(false)),
        }
    }

    pub(super) fn send(&self, event: AppEvent) {
        if self.tx.send(event).is_ok() {
            std::sync::atomic::fence(std::sync::atomic::Ordering::SeqCst);
            self.try_schedule_wake();
        }
    }

    fn try_schedule_wake(&self) {
        if should_schedule_wake(&self.wake_pending) {
            let _ = self.ui.upgrade_in_event_loop(|ui| ui.invoke_flush_events());
        }
    }

    pub(super) fn mark_flushed(&self) {
        self.wake_pending
            .store(false, std::sync::atomic::Ordering::SeqCst);
        std::sync::atomic::fence(std::sync::atomic::Ordering::SeqCst);
    }

    pub(super) fn mark_scheduled(&self) {
        self.wake_pending
            .store(true, std::sync::atomic::Ordering::SeqCst);
    }
}

fn should_schedule_wake(pending: &std::sync::atomic::AtomicBool) -> bool {
    !pending.swap(true, std::sync::atomic::Ordering::SeqCst)
}

impl App {
    pub(super) fn handle_event(&mut self, event: AppEvent) {
        match event {
            AppEvent::Native(signal, ticket) => {
                if signal.requires_ticket() {
                    self.evaluate();
                    if ticket != self.policy.ticket() {
                        return;
                    }
                }
                use platform::NativeSignal;
                match signal {
                    NativeSignal::HotkeyPressed => {
                        self.toggle_summon_visibility(ShowSource::Hotkey)
                    }
                    NativeSignal::MiddleClickSummon => {
                        self.toggle_summon_visibility(ShowSource::MiddleClick)
                    }
                    NativeSignal::StatusMessage(text) => self.status(text),
                    NativeSignal::TrayShow => self.show_main(ShowSource::Tray),
                    NativeSignal::TraySettings => self.show_settings(),
                    NativeSignal::TrayQuit => self.request_quit(),
                    NativeSignal::TrayRestorePosition => self.restore_main_position(),
                    NativeSignal::SecondaryInstanceSummon => {
                        self.show_main(ShowSource::SecondaryInstance)
                    }
                    NativeSignal::FrameClockTick(generation) => {
                        if self.frame_clock.acknowledge(generation) {
                            self.tick_window(true);
                            self.schedule_interaction();
                        }
                    }
                    NativeSignal::ForegroundChanged => self.evaluate_suggested(),
                    NativeSignal::DisplayChanged => {
                        platform::invalidate_monitors();
                        self.sync_dock_geometry();
                        self.evaluate_suggested();
                    }
                    NativeSignal::TrayTogglePin => {
                        self.main.set_pinned(!self.main.get_pinned());
                        self.apply_pin();
                    }
                    NativeSignal::TrayToggleProtectionBypass => self.toggle_protection_bypass(),
                    NativeSignal::SystemThemeChanged => {
                        platform::invalidate_system_dark_mode();
                        platform::invalidate_animations_cache();
                        self.apply_theme();
                    }
                    NativeSignal::SessionEnding => {
                        self.save_window(true);
                    }
                }
            }
            AppEvent::WindowInteraction => {
                self.initialize_native_state();
                self.tick_window(false);
                self.schedule_interaction();
            }
            AppEvent::WindowMoved => {
                self.initialize_native_state();
                // SetWindowPos during animation generates Moved events. Feeding
                // those back into tick_window creates a frame-per-message loop.
                if self.edge_motion.is_none() {
                    self.tick_window(false);
                    self.schedule_interaction();
                }
            }
            AppEvent::ViewportChanged => {
                let rows_changed = self.sync_visible_grid_rows(false);
                let icons_changed = self.update_visible_icons();
                if rows_changed || icons_changed {
                    self.main.window().request_redraw();
                }
            }
            AppEvent::GridColumnsChanged => {
                if self.rebuild_grid_rows() {
                    self.update_visible_icons();
                    self.main.window().request_redraw();
                }
            }
            AppEvent::MainPanelClosed(panel) => match panel {
                0 if !self.main.get_discover_open() => {
                    self.discovered_apps.clear();
                    self.discovered_apps.shrink_to_fit();
                    self.discovered_checked.clear();
                    self.discovered_checked.shrink_to_fit();
                    self.main.set_discover_items(ModelRc::default());
                }
                1 if !self.main.get_broken_open() => {
                    self.broken_items.clear();
                    self.broken_items.shrink_to_fit();
                    self.main.set_broken_items(ModelRc::default());
                }
                2 if !self.main.get_conversion_open() => {
                    self.conversion_preview = None;
                    self.scope_selection.clear();
                    self.main.set_scopes(ModelRc::default());
                    self.main.set_conversion_summary("".into());
                    self.main.set_conversion_details("".into());
                }
                _ => {}
            },
            AppEvent::ThemeChanged => {
                platform::invalidate_system_dark_mode();
                self.apply_theme();
            }
            AppEvent::EnsureEditorDrop(generation) => self.install_editor_drop(generation),
            AppEvent::EditorImageDropped { generation, path } => {
                if self
                    .editor
                    .as_ref()
                    .is_some_and(|e| e.generation == generation && !e.window.get_discard_confirm())
                    && !self.file_dialog_open()
                    && !self.saving_editor
                    && let Err(e) = self.file_selected(DialogKind::EditorIcon, path)
                    && let Some(editor) = &self.editor
                {
                    editor.window.set_error(e.to_string().into());
                }
            }
            AppEvent::ExternalDrop(drop_data) => self.handle_external_drop(drop_data),
            AppEvent::StepGroup(step) => self.step_group(step),
            AppEvent::StepCategory(step) => self.step_category(step),
            AppEvent::NavigateGrid(dir) => self.navigate_grid(dir),
            AppEvent::StepUiScale(delta) => self.step_ui_scale(delta),
            AppEvent::DockDpiChanged(edge, width, height, os_scale) => {
                if let Some(old_anchor) = self.phase.dock_anchor().cloned()
                    && old_anchor.edge == edge
                {
                    let (work, resolved_scale, monitor) = self
                        .resolve_monitor_for_anchor(&old_anchor)
                        .unwrap_or((old_anchor.work, os_scale, old_anchor.monitor.clone()));
                    let next_scale = if os_scale.is_finite() && os_scale > 0. {
                        os_scale
                    } else {
                        resolved_scale
                    };
                    let updated = old_anchor.with_visible(
                        windowing::Rect {
                            width: width as i32,
                            height: height as i32,
                            ..old_anchor.visible
                        },
                        work,
                        next_scale,
                        Some(monitor),
                    );
                    let collapsed = self.phase.is_collapsed();
                    let waiting = self.phase.is_waiting_hover_after_protection();
                    self.phase.dock_at(updated.clone(), collapsed, waiting);
                    self.sync_dock_overhang_force(true);
                    if collapsed && self.edge_motion.is_none() {
                        let pos = updated
                            .hidden_position(self.edge_strip_px(), self.dock_overhang_for(edge));
                        platform::move_clipped(self.main.window(), pos, updated.work);
                    } else if self.edge_motion.is_none() {
                        let bounds = updated.hwnd_rect(self.dock_overhang_for(edge));
                        if platform::geometry(self.main.window())
                            .is_some_and(|(actual, _)| actual != bounds)
                        {
                            platform::set_bounds(self.main.window(), bounds);
                        }
                        platform::move_clipped(
                            self.main.window(),
                            (bounds.x, bounds.y),
                            updated.work,
                        );
                    }
                    self.save_window(true);
                }
            }
            AppEvent::DockMonitorSync => {
                self.reconcile_dock_monitor_scale();
            }
            AppEvent::EvaluateProtection => {
                self.evaluate_suggested();
            }
            AppEvent::ScaleChanged => {
                self.sync_dock_overhang();
                self.sync_edge_ui();
                self.sync_all_scale_themes();
                self.update_visible_icons();
            }
            AppEvent::EditorIconReady {
                epoch,
                requested_target,
                icon,
            } => {
                if epoch != self.icon_epoch {
                    return;
                }
                self.icon_pending = false;
                if let Some(session) = &mut self.editor {
                    if session.window.get_kind() >= 6
                        || session.window.get_target().as_str() != requested_target
                    {
                        session.icon_attempted = false;
                        session.window.set_saving(false);
                        if self.saving_editor {
                            session.window.set_error(
                                raptim::i18n::t(
                                    "目标已更改，请重新保存",
                                    "Target changed; please save again",
                                )
                                .into(),
                            );
                        }
                        self.saving_editor = false;
                        return;
                    }
                    session.window.set_entry_icon(raptim::icons::display(&icon));
                    session.icon = icon;
                    session.window.set_saving(false);
                }
                if self.saving_editor {
                    self.saving_editor = false;
                    self.save_editor();
                }
            }
            AppEvent::EditorPeIconsReady {
                generation,
                epoch,
                source,
                auto_apply_single,
                result,
            } => {
                self.finish_pe_icons_loaded(generation, epoch, source, auto_apply_single, result);
            }
            AppEvent::EditorPeIconApplied {
                generation,
                epoch,
                result,
            } => {
                self.finish_pe_icon_applied(generation, epoch, result);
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
                );
            }
            AppEvent::BatchIconsReady { epoch, icons } => {
                if epoch != self.data_epoch {
                    return;
                }
                let mut applied = false;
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
                    applied |= self.replace_icon(id, icon);
                }
                if applied {
                    self.update_visible_icons();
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
                    self.status(raptim::i18n::t(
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
                    self.update_visible_icons();
                    self.status(raptim::i18n::t("图标缓存已刷新", "Icon cache refreshed"));
                }
            }
            AppEvent::FilesReady(result) => {
                self.importing = false;
                let outcome = result.and_then(|mut entries| {
                    if self.settings.relative_paths {
                        for entry in &mut entries {
                            if let Ok(t) =
                                raptim::paths::convert_target(&entry.target, &self.data_dir, true)
                            {
                                entry.target = t;
                            }
                        }
                    }
                    self.store.add_entries(&entries).map_err(|e| e.to_string())
                });
                match outcome {
                    Ok((added, duplicates)) => {
                        self.status(if raptim::i18n::is_en() {
                            format!("Added {added} item(s), skipped {duplicates} duplicate(s)")
                        } else {
                            format!("已添加 {added} 项，跳过 {duplicates} 项重复目标")
                        });
                        self.report_refresh();
                    }
                    Err(e) => {
                        self.status(format!("{}: {e}", raptim::i18n::t("未添加", "Not added")))
                    }
                }
            }
            AppEvent::FileSelected { kind, value } => {
                if let Err(e) = self.file_selected(kind, value) {
                    self.report_dialog_error(&e);
                }
            }
            AppEvent::FilesPicked(paths) => {
                self.file_dialog_kind = None;
                self.restore_topmost_after_dialog();
                self.focus_hide.reset();
                self.edge_since = Instant::now();
                if !paths.is_empty()
                    && let Err(e) = self.queue_files(paths, self.dialog_collection)
                {
                    self.report_dialog_error(&e);
                }
            }
            AppEvent::RestorePrepared { generation, result } => {
                if generation == self.restore_generation
                    && let Some(ui) = &self.settings_ui
                {
                    match result {
                        Ok(data) => {
                            let (collections, entries) = data.counts();
                            ui.set_status(if raptim::i18n::is_en() {
                                format!("Will restore {collections} collection(s) and {entries} item(s)")
                            } else {
                                format!("将恢复 {collections} 个分组/分类、{entries} 个项目")
                            }.into());
                            self.pending_import = Some(*data);
                            ui.set_restore_confirm(true);
                        }
                        Err(error) => ui.set_status(error.into()),
                    }
                }
            }
            AppEvent::BackupFinished(result) => {
                if let Some(ui) = self.settings_ui.as_ref() {
                    match result {
                        Ok(()) => ui.set_status(raptim::i18n::t("已备份", "Backup saved").into()),
                        Err(error) => ui.set_status(error.into()),
                    }
                }
            }
            AppEvent::LaunchFinished(id, failure) => {
                let restore_anchor = self.restore_dock_after_launch.take();
                self.main.set_busy(false);
                self.evaluate();
                match failure {
                    None => {
                        if let Some(anchor) = restore_anchor
                            && matches!(self.phase, raptim::session::MainWindowPhase::Hidden { .. })
                            && !self.main.window().is_visible()
                            && self.settings.effective_edge_hide()
                            && !self.main.get_pinned()
                            && self
                                .policy
                                .allows(ShowSource::Restore, self.policy.ticket())
                        {
                            self.restore_dock_collapsed(Some(anchor), false);
                        }
                        if self.settings.recent_items && self.icon_index.contains_key(&id) {
                            self.recent.retain(|item| *item != id);
                            self.recent.insert(0, id);
                            self.recent.truncate(10);
                            if self.main.get_search_open()
                                && self.main.get_query().trim().is_empty()
                            {
                                self.render_search();
                                self.update_visible_icons();
                            }
                        }
                    }
                    Some(failure) => {
                        // Launch hiding happens upfront; if launch failed, bring the launcher back
                        // (subject to DisplayPolicy) so the user sees the error and relocate prompt.
                        if (!self.main.window().is_visible() || self.phase.is_collapsed())
                            && self.allowed(ShowSource::Restore)
                        {
                            self.show_main_after_allowed(ShowSource::Restore, false);
                        }
                        self.status(failure.message.clone());
                        self.show_relocate(failure.entry, &failure.message, failure.relocatable);
                    }
                }
            }
            AppEvent::DiscoveredAppsReady {
                generation,
                collection_id,
                apps,
            } => {
                if self.main.get_discover_open() && generation == self.discover_generation {
                    self.discover_collection = collection_id;
                    self.discovered_checked = vec![false; apps.len()];
                    self.discovered_apps = apps;
                    self.main.set_discover_loading(false);
                    self.render_discover_list();
                    self.main.invoke_focus_discover_filter();
                }
            }
            AppEvent::InstalledAppsReady { generation, apps } => {
                if self
                    .editor
                    .as_ref()
                    .is_some_and(|e| e.generation == generation && e.window.get_picker_open())
                {
                    self.installed_apps = apps;
                    self.refresh_app_list();
                }
            }
            AppEvent::BrokenCheckReady { epoch, items } => {
                if epoch == self.broken_generation && self.main.get_broken_open() {
                    self.broken_items = items;
                    self.main.set_broken_loading(false);
                    self.sync_broken_ui();
                }
            }
            AppEvent::UpdateCheckReady { generation, status } => {
                self.finish_update_check(generation, status);
            }
        }
    }

    fn report_dialog_error(&self, e: &Error) {
        self.status(e);
        if let Some(ui) = self.settings_ui.as_ref() {
            ui.set_status(e.to_string().into());
        }
        if let Some(editor) = &self.editor {
            editor.window.set_error(e.to_string().into());
        }
    }
}

#[cfg(test)]
mod event_pump_tests {
    use super::*;

    #[test]
    fn wakeups_coalesce_until_flush_and_events_remain_fifo() {
        let pending = std::sync::atomic::AtomicBool::new(false);
        assert!(should_schedule_wake(&pending));
        assert!(!should_schedule_wake(&pending));
        pending.store(false, std::sync::atomic::Ordering::Release);
        assert!(should_schedule_wake(&pending));

        let (sender, receiver) = std::sync::mpsc::channel();
        sender.send(1).unwrap();
        sender.send(2).unwrap();
        assert_eq!(receiver.try_recv().unwrap(), 1);
        assert_eq!(receiver.try_recv().unwrap(), 2);
        assert!(matches!(
            receiver.try_recv(),
            Err(std::sync::mpsc::TryRecvError::Empty)
        ));
    }
}
