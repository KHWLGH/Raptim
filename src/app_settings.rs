// Settings window creation, synchronization and validation.
use super::*;

pub(super) const SETTINGS_MIN_LOGICAL: (f32, f32) = (420.0, 380.0);
pub(super) const SETTINGS_DEFAULT_LOGICAL: (f32, f32) = (472.0, 492.0);
pub(super) const SETTINGS_PAGE_DATA_ABOUT: i32 = 3;

impl App {
    pub(super) fn show_settings(&mut self) {
        if !self.allowed(ShowSource::Settings) {
            return;
        }
        self.user_summon_edge();
        let created = self.settings_ui.is_none();
        if created {
            let parent_os_scale = platform::os_scale_factor(self.main.window());
            let parent_work = platform::geometry(self.main.window()).map(|(_, w)| w);
            match create_settings(
                &self.weak_self.upgrade().expect("live application"),
                self.events.clone(),
                &self.data_dir,
                self.settings_page.clamp(0, SETTINGS_PAGE_DATA_ABOUT),
                self.settings_base_logical,
                parent_os_scale,
                parent_work,
            ) {
                Ok(ui) => {
                    self.settings_ui = Some(ui);
                }
                Err(e) => {
                    self.status(e);
                    return;
                }
            }
        }
        self.sync_settings_ui();
        let silent = std::mem::take(&mut self.silent_startup);
        self.show_main_after_allowed(ShowSource::Settings, silent);
        self.settings_open = true;
        let show_result = if let Some(ui) = self.settings_ui.as_ref() {
            ui.set_topmost_window(self.child_topmost());
            self.show_child_window(
                ui.window(),
                windowing::ChildScale {
                    initial: created.then_some(self.settings_base_logical),
                    min: SETTINGS_MIN_LOGICAL,
                    mode: windowing::ScaleMode::Damped,
                },
            )
        } else {
            return;
        };
        if let Err(error) = show_result {
            self.settings_open = false;
            self.status(error);
        } else {
            self.sync_all_scale_themes();
            self.apply_theme();
        }
        self.sync_poll_timer();
    }

    pub(super) fn close_settings(&mut self) {
        if matches!(
            self.file_dialog_kind,
            Some(DialogKind::ProtectedApp | DialogKind::BackupDatabase | DialogKind::RestoreBackup)
        ) {
            self.status(raptim::i18n::t(
                "请先关闭文件选择窗口",
                "Please close the file dialog first",
            ));
            return;
        }
        let Some((page, logical_size)) = self.settings_ui.as_ref().map(|ui| {
            let logical_size = platform::geometry(ui.window()).map(|(rect, work)| {
                windowing::reconcile_base_logical(
                    Some(self.settings_base_logical),
                    rect,
                    work,
                    ui.window().scale_factor().max(0.5),
                    SETTINGS_MIN_LOGICAL,
                )
            });
            (
                ui.get_page().clamp(0, SETTINGS_PAGE_DATA_ABOUT),
                logical_size,
            )
        }) else {
            self.settings_open = false;
            return;
        };
        self.settings_page = page;
        if let Some(logical_size) = logical_size {
            self.settings_base_logical = logical_size;
        }
        self.dismiss_update_notice(true);
        self.restore_generation = self.restore_generation.wrapping_add(1);
        self.pending_import = None;
        self.focus_hide.reset();
        self.edge_since = Instant::now();
        let close_result = if let Some(ui) = self.settings_ui.as_ref() {
            ui.set_recording_hotkey(false);
            ui.set_recording_pin_shortcut(false);
            ui.set_legal_open(false);
            ui.set_status("".into());
            windowing::close_child(ui.window(), self.main.window())
        } else {
            Ok(())
        };
        let ui = self.settings_ui.take();
        slint::Timer::single_shot(Duration::ZERO, move || drop(ui));
        self.settings_open = false;
        if let Err(error) = close_result {
            self.status(error);
        }
        self.evaluate();
        self.schedule_interaction();
        self.sync_poll_timer();
    }

    pub(super) fn start_update_check(&mut self) {
        if self
            .settings_ui
            .as_ref()
            .is_none_or(SettingsWindow::get_checking_update)
        {
            return;
        }
        self.dismiss_update_notice(true);
        let generation = self.update_check_generation;
        if let Some(ui) = self.settings_ui.as_ref() {
            ui.set_checking_update(true);
            ui.set_status("".into());
        }
        let sink = self.events.clone();
        std::thread::spawn(move || {
            let status = platform::check_github_release(env!("CARGO_PKG_VERSION"));
            sink.send(AppEvent::UpdateCheckReady { generation, status });
        });
    }

    pub(super) fn dismiss_update_notice(&mut self, cancel_in_flight: bool) {
        if cancel_in_flight {
            self.update_check_generation = self.update_check_generation.wrapping_add(1);
        }
        self.update_notice_timer.stop();
        self.update_release_url = None;
        if let Some(ui) = self.settings_ui.as_ref() {
            if cancel_in_flight {
                ui.set_checking_update(false);
            }
            ui.set_update_version("".into());
        }
    }

    pub(super) fn open_update_release(&mut self) {
        let Some(url) = self.update_release_url.clone() else {
            return;
        };
        self.dismiss_update_notice(false);
        let weak = self.settings_ui.as_ref().map(SettingsWindow::as_weak);
        std::thread::spawn(move || {
            if let Err(e) = platform::launch(&Target::Url { url })
                && let Some(weak) = weak
            {
                let message = e.message();
                let _ = weak.upgrade_in_event_loop(move |ui| {
                    ui.set_status(message.into());
                });
            }
        });
    }

    pub(super) fn finish_update_check(&mut self, generation: u64, status: platform::UpdateStatus) {
        if generation != self.update_check_generation {
            return;
        }
        let Some(ui) = self.settings_ui.as_ref() else {
            return;
        };
        ui.set_checking_update(false);
        let about_visible = ui.get_page() == SETTINGS_PAGE_DATA_ABOUT;
        if !self.settings_open || !ui.window().is_visible() || !about_visible {
            return;
        }
        match status {
            platform::UpdateStatus::Available(info) => {
                self.update_release_url = Some(info.html_url);
                ui.set_update_version(info.version.into());
                ui.set_status("".into());
                let weak = self.weak_self.clone();
                self.update_notice_timer.start(
                    slint::TimerMode::SingleShot,
                    Duration::from_secs(15),
                    move || {
                        if let Some(app) = weak.upgrade() {
                            if let Ok(mut app) = app.try_borrow_mut() {
                                app.dismiss_update_notice(false);
                            } else {
                                let retry = weak.clone();
                                slint::Timer::single_shot(Duration::ZERO, move || {
                                    if let Some(app) = retry.upgrade()
                                        && let Ok(mut app) = app.try_borrow_mut()
                                    {
                                        app.dismiss_update_notice(false);
                                    }
                                });
                            }
                        }
                    },
                );
            }
            platform::UpdateStatus::UpToDate { latest } => {
                ui.set_status(
                    format!(
                        "{} (v{latest})",
                        raptim::i18n::t("当前已是最新版本", "You are up to date")
                    )
                    .into(),
                );
            }
            platform::UpdateStatus::NoRelease => {
                ui.set_status(
                    raptim::i18n::t(
                        "未找到已发布的 GitHub Release",
                        "No published GitHub Release found",
                    )
                    .into(),
                );
            }
            platform::UpdateStatus::RateLimited => {
                ui.set_status(
                    raptim::i18n::t(
                        "GitHub 接口请求受限，请稍后再试",
                        "GitHub API rate limit reached; try again later",
                    )
                    .into(),
                );
            }
            platform::UpdateStatus::Failed(detail) => {
                ui.set_status(
                    format!(
                        "{}: {detail}",
                        raptim::i18n::t("检查更新失败", "Update check failed")
                    )
                    .into(),
                );
            }
        }
    }

    pub(super) fn sync_main_settings(&self) {
        self.main.set_double_click(self.settings.double_click);
        self.main
            .set_middle_reveal(self.settings.middle_reveal && !self.settings.middle_click_summon);
        self.main
            .set_double_click_add(self.settings.double_click_add);
        self.main.set_type_to_search(self.settings.type_to_search);
        self.main.set_icon_size(i32::from(self.settings.icon_size));
        self.main
            .set_show_icon_labels(self.settings.show_icon_labels);
        self.main.set_list_view(self.settings.list_view);
        self.main.set_compact_list(self.settings.compact_list);
        self.main
            .set_hide_category_rail(self.settings.hide_category_rail);
        self.main.set_hover_switch(self.settings.hover_switch);
        self.main
            .set_hover_delay(self.settings.hover_delay_ms as i32);
        self.main
            .set_wheel_switch_tabs(self.settings.wheel_switch_tabs);
        self.main
            .set_pin_shortcut_enabled(self.settings.pin_shortcut_enabled);
        self.main
            .set_pin_shortcut_text(self.settings.pin_shortcut.clone().into());
        self.sync_edge_ui();
        let tooltip = if self.settings.hotkey_enabled {
            format!("Raptim · {}", self.settings.hotkey)
        } else if self.settings.middle_click_summon {
            format!("Raptim · {}", raptim::i18n::t("鼠标中键", "Middle-click"))
        } else {
            "Raptim".to_string()
        };
        self.tray.set_tooltip(&tooltip);
    }

    pub(super) fn sync_settings_ui(&self) {
        self.sync_main_settings();
        let Some(ui) = self.settings_ui.as_ref() else {
            return;
        };
        ui.set_hotkey_text(self.settings.hotkey.clone().into());
        ui.set_hotkey_enabled(self.settings.hotkey_enabled);
        ui.set_pin_shortcut_enabled(self.settings.pin_shortcut_enabled);
        ui.set_pin_shortcut_text(self.settings.pin_shortcut.clone().into());
        ui.set_pin_shortcut_error("".into());
        ui.set_wheel_switch_tabs(self.settings.wheel_switch_tabs);
        ui.set_hide_category_rail(self.settings.hide_category_rail);
        ui.set_show_icon_labels(self.settings.show_icon_labels);
        ui.set_middle_click_summon(self.settings.middle_click_summon);
        ui.set_middle_click_long_press(self.settings.middle_click_long_press);
        ui.set_middle_click_scope(i32::from(self.settings.middle_click_scope));
        ui.set_summon_position(i32::from(self.settings.effective_summon_position()));
        ui.set_edge_hover_reveal(self.settings.edge_hover_reveal);
        ui.set_edge_reveal_delay(self.settings.edge_reveal_delay_ms as i32);
        ui.set_protected_error("".into());
        ui.set_theme_mode(i32::from(self.settings.theme_mode));
        ui.set_language_mode(i32::from(self.settings.language));
        ui.set_ui_scale_percent(i32::from(self.settings.ui_scale_percent));
        ui.set_autostart(self.settings.autostart);
        ui.set_autostart_warning(
            platform::autostart_mismatch(&self.data_dir, self.settings.autostart)
                .unwrap_or_default()
                .into(),
        );
        ui.set_double_click(self.settings.double_click);
        ui.set_type_to_search(self.settings.type_to_search);
        ui.set_recent_items(self.settings.recent_items);
        ui.set_middle_reveal(self.settings.middle_reveal);
        ui.set_double_click_add(self.settings.double_click_add);
        ui.set_edge_hide(self.settings.effective_edge_hide());
        ui.set_keep_topmost(self.saved_window.always_on_top);
        ui.set_edge_strip_visible(self.settings.edge_strip_visible);
        ui.set_edge_strip_width(self.settings.edge_strip_width_px as i32);
        ui.set_edge_collapse_delay(self.settings.edge_collapse_delay_ms as i32);
        ui.set_hide_on_focus_loss(self.settings.hide_on_focus_loss);
        ui.set_hover_switch(self.settings.hover_switch);
        ui.set_hover_delay(self.settings.hover_delay_ms as i32);
        ui.set_relative_paths(self.settings.relative_paths);
        ui.set_hide_after_launch(self.settings.hide_after_launch);
        ui.set_launch_on_cursor_screen(self.settings.launch_on_cursor_screen);
        ui.set_protection_log(self.settings.protection_log);
        ui.set_protection_bypass(self.policy.bypass());
        ui.set_fullscreen_protection(self.settings.fullscreen_protection);
        ui.set_protected_apps(strings(self.settings.protected_apps.clone()));
        ui.set_has_error_log(raptim::diagnostics::error_log_path().is_some_and(|p| p.exists()));
    }

    pub(super) fn apply_keep_topmost(&mut self, keep_topmost: bool) {
        if self.settings_ui.is_none() {
            return;
        }
        self.save_window(true);
        match self.store.save_always_on_top(keep_topmost) {
            Ok(state) => {
                self.saved_window = state;
                self.window_candidate = None;
                self.apply_main_topmost(
                    self.wants_topmost()
                        || (self.policy.protection() == Protection::Normal
                            && self.phase.is_collapsed()),
                );
                if let Some(ui) = self.settings_ui.as_ref() {
                    ui.set_keep_topmost(self.saved_window.always_on_top);
                    ui.set_status("".into());
                    ui.invoke_saved();
                }
            }
            Err(e) => {
                if let Some(ui) = self.settings_ui.as_ref() {
                    ui.set_keep_topmost(self.saved_window.always_on_top);
                    ui.set_status(e.to_string().into());
                }
            }
        }
    }

    pub(super) fn apply_bool_setting(&mut self, key: &str, value: bool) {
        if key == "keep_topmost" {
            self.apply_keep_topmost(value);
            return;
        }
        let mut draft = self.settings.clone();
        let mut error_target = SettingErrorTarget::Status;
        let mut force_hotkey_retry = false;
        match key {
            "show_icon_labels" => draft.show_icon_labels = value,
            "hide_category_rail" => draft.hide_category_rail = value,
            "double_click" => draft.double_click = value,
            "hide_after_launch" => draft.hide_after_launch = value,
            "launch_on_cursor_screen" => draft.launch_on_cursor_screen = value,
            "autostart" => draft.autostart = value,
            "type_to_search" => draft.type_to_search = value,
            "recent_items" => draft.recent_items = value,
            "double_click_add" => draft.double_click_add = value,
            "middle_reveal" => draft.middle_reveal = value,
            "wheel_switch_tabs" => draft.wheel_switch_tabs = value,
            "hover_switch" => draft.hover_switch = value,
            "hotkey_enabled" => {
                draft.hotkey_enabled = value;
                error_target = SettingErrorTarget::Hotkey;
                force_hotkey_retry = value;
            }
            "middle_click_summon" => draft.middle_click_summon = value,
            "middle_click_long_press" => draft.middle_click_long_press = value,
            "edge_hide" => {
                draft.edge_hide = value;
                draft.legacy_corner_enabled = false;
            }
            "edge_strip_visible" => draft.edge_strip_visible = value,
            "hide_on_focus_loss" => draft.hide_on_focus_loss = value,
            "pin_shortcut_enabled" => {
                draft.pin_shortcut_enabled = value;
                error_target = SettingErrorTarget::PinShortcut;
            }
            "fullscreen_protection" => draft.fullscreen_protection = value,
            "protection_log" => draft.protection_log = value,
            "relative_paths" => draft.relative_paths = value,
            _ => return,
        }
        self.commit_settings(draft, error_target, force_hotkey_retry);
    }

    pub(super) fn apply_int_setting(&mut self, key: &str, value: i32) {
        let mut draft = self.settings.clone();
        match key {
            "theme_mode" => draft.theme_mode = value.clamp(0, 2) as u8,
            "language_mode" => draft.language = value.clamp(0, 2) as u8,
            "ui_scale_percent" => {
                draft.ui_scale_percent = value.clamp(
                    i32::from(UI_SCALE_MIN_PERCENT),
                    i32::from(UI_SCALE_MAX_PERCENT),
                ) as u16;
            }
            "hover_delay" => draft.hover_delay_ms = value.max(0) as u32,
            "middle_click_scope" => draft.middle_click_scope = value.clamp(0, 1) as u8,
            "summon_position" => {
                let pos = value.clamp(
                    i32::from(Settings::SUMMON_POSITION_REMEMBER),
                    i32::from(Settings::SUMMON_POSITION_AT_CURSOR),
                ) as u8;
                draft.summon_position = Some(pos);
                draft.summon_at_cursor = pos == Settings::SUMMON_POSITION_AT_CURSOR;
            }
            "edge_strip_width" => draft.edge_strip_width_px = value.clamp(1, 12) as u32,
            "edge_reveal_preset" => {
                if value == 4 {
                    draft.edge_hover_reveal = false;
                } else {
                    draft.edge_hover_reveal = true;
                    draft.edge_reveal_delay_ms = match value {
                        0 => 24,
                        1 => 120,
                        2 => 240,
                        _ => 400,
                    };
                }
            }
            "edge_collapse_delay" => draft.edge_collapse_delay_ms = value.max(0) as u32,
            _ => return,
        }
        self.commit_settings(draft, SettingErrorTarget::Status, false);
    }

    fn hook_config_for(&self, settings: &Settings) -> platform::HookConfig {
        platform::HookConfig {
            enabled: settings.middle_click_summon && self.policy.hotkey_enabled(),
            long_press: settings.middle_click_long_press,
            desktop_taskbar_only: settings.middle_click_scope
                == Settings::MIDDLE_CLICK_SCOPE_DESKTOP_TASKBAR,
        }
    }

    fn commit_settings(
        &mut self,
        mut draft: Settings,
        error_target: SettingErrorTarget,
        force_hotkey_retry: bool,
    ) {
        if draft.pin_shortcut_enabled
            && (draft.pin_shortcut != self.settings.pin_shortcut
                || !self.settings.pin_shortcut_enabled
                || draft.hotkey != self.settings.hotkey
                || draft.hotkey_enabled != self.settings.hotkey_enabled)
            && let Ok(pin) = raptim::hotkey::parse_pin_shortcut(&draft.pin_shortcut)
            && let Some(error) = raptim::hotkey::pin_conflict(
                &pin,
                raptim::hotkey::parse(&draft.hotkey)
                    .ok()
                    .filter(|_| draft.hotkey_enabled)
                    .as_ref(),
            )
        {
            let global_changed = draft.hotkey != self.settings.hotkey
                || draft.hotkey_enabled != self.settings.hotkey_enabled;
            self.sync_settings_ui();
            if let Some(ui) = self.settings_ui.as_ref() {
                if global_changed {
                    ui.set_hotkey_error(
                        raptim::i18n::t(
                            "请先解决临时固定快捷键冲突",
                            "Resolve the pin shortcut conflict first.",
                        )
                        .into(),
                    );
                }
                ui.set_pin_shortcut_error(error.into());
            }
            return;
        }
        if let Err(e) = raptim::storage::validate_settings(&draft) {
            self.sync_settings_ui();
            if let Some(ui) = self.settings_ui.as_ref() {
                match error_target {
                    SettingErrorTarget::ProtectedApps => {
                        ui.set_protected_error(e.to_string().into());
                    }
                    SettingErrorTarget::Hotkey => ui.set_hotkey_error(e.to_string().into()),
                    SettingErrorTarget::PinShortcut => {
                        ui.set_pin_shortcut_error(e.to_string().into());
                    }
                    SettingErrorTarget::Status => ui.set_status(e.to_string().into()),
                }
            }
            return;
        }
        raptim::paths::resolve_protected_apps(&mut draft, &self.data_dir);
        if error_target == SettingErrorTarget::ProtectedApps
            && let Some(ui) = self.settings_ui.as_ref()
        {
            ui.set_protected_error("".into());
        }
        let hotkey_changed = force_hotkey_retry
            || draft.hotkey_enabled != self.settings.hotkey_enabled
            || draft.hotkey != self.settings.hotkey
            || (draft.hotkey_enabled
                && self.policy.hotkey_enabled()
                && !self.hotkey.is_registered());
        let hook_changed = draft.middle_click_summon != self.settings.middle_click_summon
            || draft.middle_click_long_press != self.settings.middle_click_long_press
            || draft.middle_click_scope != self.settings.middle_click_scope;
        if draft == self.settings && !hotkey_changed && !hook_changed {
            if let Some(ui) = self.settings_ui.as_ref() {
                ui.set_status("".into());
            }
            return;
        }
        if hotkey_changed {
            if draft.hotkey_enabled {
                if let Err(error) = self
                    .hotkey
                    .configure(&draft.hotkey, self.policy.hotkey_enabled())
                {
                    self.sync_settings_ui();
                    if let Some(ui) = self.settings_ui.as_ref() {
                        ui.set_hotkey_error(error.into());
                    }
                    return;
                }
            } else {
                self.hotkey.set_enabled(&draft.hotkey, false);
                if let Some(ui) = self.settings_ui.as_ref() {
                    ui.set_recording_hotkey(false);
                }
            }
        }
        if hook_changed {
            let next_hook = self.hook_config_for(&draft);
            if let Err(error) = self.mouse_hook.configure_checked(next_hook) {
                if hotkey_changed {
                    let _ = self.hotkey.configure(
                        &self.settings.hotkey,
                        self.settings.hotkey_enabled && self.policy.hotkey_enabled(),
                    );
                }
                self.sync_settings_ui();
                if let Some(ui) = self.settings_ui.as_ref() {
                    ui.set_status(error.into());
                }
                return;
            }
        }
        let autostart_changed = draft.autostart != self.settings.autostart;
        if autostart_changed
            && let Err(e) = platform::set_autostart(draft.autostart, &self.data_dir)
        {
            if hotkey_changed {
                let _ = self.hotkey.configure(
                    &self.settings.hotkey,
                    self.settings.hotkey_enabled && self.policy.hotkey_enabled(),
                );
            }
            if hook_changed {
                let _ = self
                    .mouse_hook
                    .configure_checked(self.hook_config_for(&self.settings));
            }
            self.sync_settings_ui();
            if let Some(ui) = self.settings_ui.as_ref() {
                ui.set_status(e.into());
            }
            return;
        }
        match self.store.save_settings(&draft) {
            Ok(()) => {
                let previous = std::mem::replace(&mut self.settings, draft);
                self.reconcile_settings(&previous);
                self.sync_settings_ui();
                if let Some(ui) = self.settings_ui.as_ref() {
                    ui.set_hotkey_error("".into());
                    ui.set_pin_shortcut_error("".into());
                    ui.set_status("".into());
                    ui.invoke_saved();
                }
            }
            Err(e) => {
                if hotkey_changed {
                    let _ = self.hotkey.configure(
                        &self.settings.hotkey,
                        self.settings.hotkey_enabled && self.policy.hotkey_enabled(),
                    );
                }
                if hook_changed {
                    let _ = self
                        .mouse_hook
                        .configure_checked(self.hook_config_for(&self.settings));
                }
                if autostart_changed {
                    let _ = platform::set_autostart(self.settings.autostart, &self.data_dir);
                }
                self.sync_settings_ui();
                if let Some(ui) = self.settings_ui.as_ref() {
                    ui.set_status(e.to_string().into());
                }
            }
        }
    }

    /// Single idempotent runtime reconciler applied after `self.settings` changes (either via the
    /// Settings UI or after restoring a backup).
    pub(super) fn reconcile_settings(&mut self, previous: &Settings) {
        let was_edge_hide = previous.effective_edge_hide();
        let now_edge_hide = self.settings.effective_edge_hide();
        if was_edge_hide && !now_edge_hide {
            self.user_summon_edge();
            self.phase.clear_dock_memory();
            if self.main.window().is_visible() {
                self.phase.float_window();
            }
            self.edge_motion = None;
            self.edge_progress = 0.;
            self.edge_hold.clear();
            self.dock_had_focus = false;
            self.sync_dock_overhang_force(true);
            platform::decorate(self.main.window());
            self.sync_edge_appearance();
            self.save_window(true);
        } else if !was_edge_hide
            && now_edge_hide
            && self.phase.dock_anchor().is_none()
            && self.main.window().is_visible()
            && let Some((actual, live_work)) = platform::geometry(self.main.window())
        {
            let (work, os_scale, monitor) = platform::monitor_info_for_rect(actual).unwrap_or((
                live_work,
                platform::os_scale_factor(self.main.window()),
                String::new(),
            ));
            let threshold = (14. * os_scale).round() as i32;
            if let Some((edge, aligned)) = raptim::docking::dock(actual, work, threshold) {
                let anchor =
                    raptim::docking::DockAnchor::new(edge, aligned, work, os_scale, monitor);
                self.phase.dock_at(anchor, false, false);
                self.edge_progress = 0.;
                self.edge_motion = None;
                self.sync_dock_overhang_force(true);
                self.save_window(true);
            }
        }
        let edge_tuning_changed = self.settings.edge_strip_visible != previous.edge_strip_visible
            || self.settings.edge_strip_width_px != previous.edge_strip_width_px
            || self.settings.edge_hover_reveal != previous.edge_hover_reveal
            || self.settings.edge_reveal_delay_ms != previous.edge_reveal_delay_ms
            || self.settings.edge_collapse_delay_ms != previous.edge_collapse_delay_ms;
        if edge_tuning_changed && now_edge_hide {
            self.sync_dock_overhang();
            self.sync_edge_appearance();
            if let Some(anchor) = self.phase.dock_anchor().cloned()
                && self.phase.is_collapsed()
                && self.edge_motion.is_none()
            {
                let pad = self.dock_overhang_for(anchor.edge);
                platform::move_clipped(
                    self.main.window(),
                    anchor.hidden_position(self.edge_strip_px(), pad),
                    anchor.work,
                );
                windowing::invalidate(self.main.window());
            }
            self.edge_since = Instant::now();
        }
        if self.settings.hide_on_focus_loss != previous.hide_on_focus_loss {
            self.focus_hide.reset();
            self.dock_had_focus = platform::app_has_focus();
        }
        if !self.settings.recent_items && !self.recent.is_empty() {
            self.clear_recent();
        }
        if self.settings.language != previous.language {
            self.apply_language();
        }
        if self.settings.ui_scale_percent != previous.ui_scale_percent {
            self.apply_ui_scale();
        }
        if self.settings.theme_mode != previous.theme_mode {
            platform::invalidate_system_dark_mode();
            self.apply_theme();
        }
        self.sync_dock_overhang();
        raptim::diagnostics::set_protection_log(self.settings.protection_log);
        self.sync_main_settings();
        if self.settings.hide_category_rail != previous.hide_category_rail {
            self.change_rail();
        } else if self.settings.show_icon_labels != previous.show_icon_labels
            || self.settings.list_view != previous.list_view
            || self.settings.compact_list != previous.compact_list
            || self.settings.icon_size != previous.icon_size
        {
            let layout_changed = self.rebuild_grid_rows();
            let icons_changed = self.update_visible_icons();
            if layout_changed || icons_changed {
                self.main.window().request_redraw();
            }
        }
        self.evaluate();
        self.schedule_interaction();
        self.sync_poll_timer();
    }

    pub(super) fn add_protected_app(&mut self, path: String) {
        let normalize = |path: &str| -> String {
            path.trim()
                .trim_matches('"')
                .replace('/', "\\")
                .to_lowercase()
        };
        let path = path.trim().trim_matches('"').to_string();
        let path = if (Target::File { path: path.clone() }).validate().is_ok() {
            raptim::paths::absolute(&path, &self.data_dir)
                .to_string_lossy()
                .into_owned()
        } else {
            path
        };
        if path.is_empty() {
            return;
        }
        if self
            .settings
            .protected_apps
            .iter()
            .any(|existing| normalize(existing) == normalize(&path))
        {
            if let Some(ui) = self.settings_ui.as_ref() {
                ui.set_protected_error(
                    raptim::i18n::t(
                        "该程序已在保护列表中",
                        "This program is already in the list",
                    )
                    .into(),
                );
            }
            return;
        }
        if self.settings.protected_apps.len() >= 100 {
            if let Some(ui) = self.settings_ui.as_ref() {
                ui.set_protected_error(
                    raptim::i18n::t(
                        "严格保护程序最多 100 项",
                        "At most 100 strict protected apps allowed",
                    )
                    .into(),
                );
            }
            return;
        }
        let mut draft = self.settings.clone();
        draft.protected_apps.push(path);
        self.commit_settings(draft, SettingErrorTarget::ProtectedApps, false);
    }

    pub(super) fn remove_protected(&mut self, index: i32) {
        if index < 0 {
            return;
        }
        let mut draft = self.settings.clone();
        if (index as usize) >= draft.protected_apps.len() {
            return;
        }
        draft.protected_apps.remove(index as usize);
        self.commit_settings(draft, SettingErrorTarget::ProtectedApps, false);
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum SettingErrorTarget {
    Status,
    Hotkey,
    PinShortcut,
    ProtectedApps,
}

const LICENSE_TEXT: &str = include_str!("../LICENSE");

pub(super) fn notice_items() -> ModelRc<NoticeItem> {
    let items = [
        (
            "slint / i-slint-core / slint-build",
            "1.18.0",
            "GPL-3.0-only",
            raptim::i18n::t(
                "界面框架与 Fluent 软件渲染后端",
                "UI framework and Fluent software renderer",
            ),
        ),
        (
            "rusqlite",
            "0.37.0",
            "MIT",
            raptim::i18n::t(
                "SQLite 存储封装，内置 SQLite 源码编译",
                "SQLite wrapper with bundled SQLite source",
            ),
        ),
        (
            "windows / windows-core",
            "0.62.2",
            "MIT OR Apache-2.0",
            raptim::i18n::t(
                "Win32 窗口、Shell、拖放、热键与网络接口",
                "Win32 windowing, Shell, drag-and-drop, hotkeys, and HTTP bindings",
            ),
        ),
        (
            "image",
            "0.25.10",
            "MIT OR Apache-2.0",
            raptim::i18n::t(
                "PNG、JPEG 与 ICO 图标的解码、缩放与编码",
                "PNG, JPEG, and ICO image decoding, scaling, and encoding",
            ),
        ),
        (
            "Lucide",
            "0.468.0",
            "ISC",
            raptim::i18n::t("系统功能图标", "System Action icons"),
        ),
        (
            "pinyin",
            "0.10.0",
            "MIT",
            raptim::i18n::t(
                "离线中文全拼与首字母搜索",
                "Offline Chinese Pinyin and initial-letter search",
            ),
        ),
        (
            "base64",
            "0.23.1",
            "MIT OR Apache-2.0",
            raptim::i18n::t(
                "旧 JSON 备份的图标 Base64 兼容",
                "Base64 icons in legacy JSON backups",
            ),
        ),
        (
            "serde / serde_json",
            "1.0.229 / 1.0.151",
            "MIT OR Apache-2.0",
            raptim::i18n::t(
                "配置、本机窗口状态与旧 JSON 备份的序列化",
                "Serialization for settings, window state, and legacy JSON backups",
            ),
        ),
        (
            "url",
            "2.5.8",
            "MIT OR Apache-2.0",
            raptim::i18n::t(
                "网址解析与网页图标地址拼接",
                "URL parsing and favicon URL resolution",
            ),
        ),
        (
            "thiserror",
            "2.0.20",
            "MIT OR Apache-2.0",
            raptim::i18n::t("错误类型定义", "Error type derivation"),
        ),
        (
            "raw-window-handle",
            "0.6.2",
            "MIT OR Apache-2.0 OR Zlib",
            raptim::i18n::t(
                "获取窗口底层 Win32 HWND 句柄",
                "Raw Win32 HWND handle access",
            ),
        ),
    ]
    .into_iter()
    .map(|(name, version, license, detail)| NoticeItem {
        name: name.into(),
        version: version.into(),
        license: license.into(),
        detail: detail.into(),
    })
    .collect::<Vec<_>>();
    Rc::new(VecModel::from(items)).into()
}

fn environment_summary() -> String {
    format!(
        "Raptim {} | Rust {} | Slint 1.18.0 (Fluent / Software) | SQLite WAL | Windows ({})",
        env!("CARGO_PKG_VERSION"),
        env!("RAPTIM_RUST_VERSION"),
        std::env::consts::ARCH
    )
}

fn create_settings(
    app: &Rc<RefCell<App>>,
    events: EventSink,
    data: &std::path::Path,
    initial_page: i32,
    base_logical: (f32, f32),
    parent_os_scale: f32,
    parent_work: Option<windowing::Rect>,
) -> std::result::Result<SettingsWindow, slint::PlatformError> {
    let settings_ui = SettingsWindow::new()?;
    settings_ui.set_page(initial_page.clamp(0, SETTINGS_PAGE_DATA_ABOUT));
    settings_ui.global::<I18n>().set_en(raptim::i18n::is_en());
    App::sync_theme_scale_for(
        settings_ui.window(),
        &settings_ui.global::<Theme>(),
        windowing::ScaleMode::Damped,
    );
    settings_ui.set_app_version(env!("CARGO_PKG_VERSION").into());
    settings_ui.set_rust_version(env!("RAPTIM_RUST_VERSION").into());
    settings_ui.set_data_path(
        raptim::paths::normal_path(data)
            .to_string_lossy()
            .as_ref()
            .into(),
    );
    let (init_w, init_h) = windowing::initial_child_logical_size_for_work(
        base_logical,
        parent_os_scale,
        windowing::ui_scale_percent(),
        parent_work,
        windowing::ScaleMode::Damped,
    );
    settings_ui
        .window()
        .set_size(slint::LogicalSize::new(init_w, init_h));
    install_settings_keys(&settings_ui, events);
    macro_rules! bind {
        ($ui:ident, $callback:ident, |$s:ident $(,$arg:ident)*| $body:block) => {{
            let weak = Rc::downgrade(app);
            $ui.$callback(move |$($arg),*| {
                if let Some(app) = weak.upgrade() {
                    #[allow(unused_mut)]
                    let mut $s = app.borrow_mut();
                    $body
                }
            });
        }};
    }
    let settings_weak = settings_ui.as_weak();
    let bind_url = move |url: &'static str| {
        let weak = settings_weak.clone();
        move || {
            let weak = weak.clone();
            std::thread::spawn(move || {
                if let Err(e) = platform::launch(&Target::Url { url: url.into() }) {
                    let message = e.message();
                    let _ = weak.upgrade_in_event_loop(move |ui| {
                        ui.set_status(message.into());
                    });
                }
            });
        }
    };
    settings_ui.on_open_rust(bind_url("https://www.rust-lang.org/"));
    settings_ui.on_open_slint(bind_url("https://slint.dev/"));
    settings_ui.on_open_repo(bind_url("https://github.com/KHWLGH/Raptim"));
    settings_ui.on_open_issues(bind_url("https://github.com/KHWLGH/Raptim/issues"));
    settings_ui.on_open_changelog(bind_url(
        "https://github.com/KHWLGH/Raptim/blob/main/CHANGELOG.md",
    ));
    let weak = Rc::downgrade(app);
    settings_ui.on_open_legal(move |tab| {
        if !(0..=1).contains(&tab) {
            return;
        }
        let Some(app) = weak.upgrade() else {
            return;
        };
        let app = app.borrow();
        let Some(ui) = app.settings_ui.as_ref() else {
            return;
        };
        if tab == 0 && ui.get_license_lines().row_count() == 0 {
            ui.set_license_lines(strings(LICENSE_TEXT.lines().map(str::to_string)));
        }
        if tab == 1 && ui.get_notice_items().row_count() == 0 {
            ui.set_notice_items(notice_items());
        }
        ui.set_legal_tab(tab);
        ui.set_legal_open(true);
    });
    let legal_ui = settings_ui.as_weak();
    settings_ui.on_legal_closed(move || {
        if let Some(ui) = legal_ui.upgrade() {
            ui.set_license_lines(ModelRc::default());
            ui.set_notice_items(ModelRc::default());
        }
    });
    let weak = Rc::downgrade(app);
    settings_ui.on_cancel_restore(move || {
        if let Some(app) = weak.upgrade() {
            let mut app = app.borrow_mut();
            app.pending_import = None;
            if let Some(ui) = app.settings_ui.as_ref() {
                ui.set_restore_confirm(false);
            }
        }
    });
    bind!(settings_ui, on_check_updates, |s| {
        s.start_update_check();
    });
    bind!(settings_ui, on_open_update_release, |s| {
        s.open_update_release();
    });
    bind!(settings_ui, on_dismiss_update, |s| {
        s.dismiss_update_notice(true);
    });
    let copy_text =
        |ui: &SettingsWindow, text: String, ok_zh: &'static str, ok_en: &'static str| {
            match platform::set_clipboard_text(&text) {
                Ok(()) => ui.set_status(raptim::i18n::t(ok_zh, ok_en).into()),
                Err(error) => ui.set_status(
                    format!("{}: {error}", raptim::i18n::t("复制失败", "Copy failed")).into(),
                ),
            }
        };
    let env_ui = settings_ui.as_weak();
    settings_ui.on_copy_env_info(move || {
        if let Some(ui) = env_ui.upgrade() {
            copy_text(
                &ui,
                environment_summary(),
                "已复制环境信息",
                "Environment info copied",
            );
        }
    });
    let license_ui = settings_ui.as_weak();
    settings_ui.on_copy_license(move || {
        if let Some(ui) = license_ui.upgrade() {
            copy_text(
                &ui,
                LICENSE_TEXT.to_string(),
                "已复制 GPL-3.0 许可证全文",
                "GPL-3.0 license copied",
            );
        }
    });
    bind!(settings_ui, on_record_hotkey, |s| {
        if !s.allowed(ShowSource::Settings) {
            return;
        }
        if let Some(ui) = s.settings_ui.as_ref() {
            let recording = !ui.get_recording_hotkey();
            ui.set_recording_hotkey(recording);
            ui.set_recording_pin_shortcut(false);
            ui.set_hotkey_error("".into());
            platform::focus(ui.window());
        }
        s.sync_summon_inputs();
    });
    bind!(settings_ui, on_reset_hotkey, |s| {
        if let Some(ui) = s.settings_ui.as_ref() {
            ui.set_recording_hotkey(false);
        }
        let mut draft = s.settings.clone();
        draft.hotkey = raptim::hotkey::DEFAULT.to_string();
        s.commit_settings(draft, SettingErrorTarget::Hotkey, true);
    });
    bind!(settings_ui, on_captured_hotkey, |s, value| {
        let Some(ui) = s.settings_ui.as_ref() else {
            return;
        };
        ui.set_recording_hotkey(false);
        if !value.is_empty() {
            match raptim::hotkey::parse(&value) {
                Ok(shortcut) => {
                    let mut draft = s.settings.clone();
                    draft.hotkey = shortcut.label;
                    s.commit_settings(draft, SettingErrorTarget::Hotkey, true);
                }
                Err(error) => {
                    ui.set_hotkey_error(error.into());
                    ui.set_recording_hotkey(true);
                }
            }
        }
        s.evaluate();
    });
    bind!(settings_ui, on_record_pin_shortcut, |s| {
        if !s.allowed(ShowSource::Settings) {
            return;
        }
        if let Some(ui) = s.settings_ui.as_ref() {
            let recording = !ui.get_recording_pin_shortcut();
            ui.set_recording_pin_shortcut(recording);
            ui.set_recording_hotkey(false);
            ui.set_pin_shortcut_error("".into());
            platform::focus(ui.window());
        }
        s.sync_summon_inputs();
    });
    bind!(settings_ui, on_reset_pin_shortcut, |s| {
        if let Some(ui) = s.settings_ui.as_ref() {
            ui.set_recording_pin_shortcut(false);
            ui.set_pin_shortcut_error("".into());
        }
        let mut draft = s.settings.clone();
        draft.pin_shortcut = raptim::hotkey::DEFAULT_PIN.to_string();
        s.commit_settings(draft, SettingErrorTarget::PinShortcut, false);
    });
    bind!(settings_ui, on_captured_pin_shortcut, |s, value| {
        let Some(ui) = s.settings_ui.as_ref() else {
            return;
        };
        ui.set_recording_pin_shortcut(false);
        if !value.is_empty() {
            match raptim::hotkey::parse_pin_shortcut(&value) {
                Ok(shortcut) => {
                    let mut draft = s.settings.clone();
                    draft.pin_shortcut = shortcut.label;
                    s.commit_settings(draft, SettingErrorTarget::PinShortcut, false);
                }
                Err(error) => {
                    ui.set_pin_shortcut_error(error.into());
                    ui.set_recording_pin_shortcut(true);
                }
            }
        }
        s.evaluate();
    });
    bind!(settings_ui, on_protection_bypass_changed, |s, enabled| {
        if s.policy.bypass() != enabled {
            s.toggle_protection_bypass();
        }
    });
    bind!(settings_ui, on_set_bool_setting, |s, key, value| {
        s.apply_bool_setting(key.as_str(), value);
    });
    bind!(settings_ui, on_set_int_setting, |s, key, value| {
        s.apply_int_setting(key.as_str(), value);
    });
    bind!(settings_ui, on_browse_game, |s| {
        s.dialog(DialogKind::ProtectedApp);
    });
    bind!(settings_ui, on_add_protected_app, |s, value| {
        let previous = s.settings.protected_apps.len();
        s.add_protected_app(value.to_string());
        if s.settings.protected_apps.len() > previous
            && let Some(ui) = s.settings_ui.as_ref()
        {
            ui.set_protected_input("".into());
        }
    });
    bind!(settings_ui, on_remove_protected_app, |s, index| {
        s.remove_protected(index);
    });
    bind!(settings_ui, on_export_data, |s| {
        s.dialog(DialogKind::BackupDatabase);
    });
    bind!(settings_ui, on_import_data, |s| {
        s.dialog(DialogKind::RestoreBackup);
    });
    bind!(settings_ui, on_confirm_restore, |s| {
        if let Err(e) = s.restore()
            && let Some(ui) = s.settings_ui.as_ref()
        {
            ui.set_status(e.to_string().into());
        }
    });
    bind!(settings_ui, on_restore_position, |s| {
        s.restore_main_position();
    });
    bind!(settings_ui, on_open_data_dir, |s| {
        let data_dir = s.data_dir.clone();
        let weak = s.settings_ui.as_ref().map(SettingsWindow::as_weak);
        std::thread::spawn(move || {
            if let Err(e) = platform::launch(&Target::Folder {
                path: data_dir.to_string_lossy().into_owned(),
            }) && let Some(weak) = weak
            {
                let message = e.message();
                let _ = weak.upgrade_in_event_loop(move |ui| {
                    ui.set_status(message.into());
                });
            }
        });
    });
    bind!(settings_ui, on_open_error_log, |s| {
        let weak = s.settings_ui.as_ref().map(SettingsWindow::as_weak);
        if let Some(path) = raptim::diagnostics::error_log_path()
            && path.exists()
        {
            std::thread::spawn(move || {
                if let Err(e) = platform::reveal_file(&path)
                    && let Some(weak) = weak
                {
                    let _ = weak.upgrade_in_event_loop(move |ui| {
                        ui.set_status(e.into());
                    });
                }
            });
        } else {
            if let Some(ui) = s.settings_ui.as_ref() {
                ui.set_has_error_log(false);
            }
        }
    });
    bind!(settings_ui, on_cancel, |s| {
        s.close_settings();
    });
    let weak = Rc::downgrade(app);
    settings_ui.window().on_close_requested(move || {
        if let Some(app) = weak.upgrade() {
            if let Ok(mut app) = app.try_borrow_mut() {
                app.close_settings();
            } else {
                let retry = weak.clone();
                slint::Timer::single_shot(Duration::ZERO, move || {
                    if let Some(app) = retry.upgrade()
                        && let Ok(mut app) = app.try_borrow_mut()
                    {
                        app.close_settings();
                    }
                });
            }
        }
        slint::CloseRequestResponse::KeepWindowShown
    });
    Ok(settings_ui)
}
