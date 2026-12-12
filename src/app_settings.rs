// Settings window creation, synchronization and validation.
use super::*;

const SETTINGS_SECTIONS: [&str; 17] = [
    "常规 外观主题 浅色 深色 界面语言 大小 缩放 隐藏左侧分类栏 瀑布流 图标 general appearance theme light dark language size zoom scale hide category sidebar waterfall icons",
    "常规 项目启动 启动方式 单击 双击 打开项目后隐藏 光标所在屏幕 general launch launching items single double click hide cursor screen",
    "常规 系统 开机启动 自启动 general system startup autostart",
    "呼出方式 键盘 全局热键 快捷键 呼出热键 summon keyboard global hotkey shortcut",
    "呼出方式 鼠标中键 长按 单击 生效范围 桌面 任务栏 summon mouse middle click long press scope desktop taskbar",
    "呼出方式 呼出位置 光标 屏幕 居中 summon position cursor screen center",
    "贴边与窗口 屏幕热角 热角收纳 贴边收纳 收纳模式 自动收纳 左上角 右上角 左下角 右下角 露边宽度 呼出延迟 收起延迟 延迟预览 edge window auto-hide hot corners trigger strip width reveal collapse delay preview top bottom left right",
    "贴边与窗口 窗口行为 始终置顶 失去焦点时隐藏 失焦 恢复窗口位置 恢复位置 window always on top hide focus reset position",
    "游戏勿扰 保护策略 全屏 暂停 判定日志 game dnd fullscreen protection pause log",
    "游戏勿扰 严格保护程序 路径 game dnd strict protection apps path",
    "数据 存储与路径 数据目录 相对路径 data storage folder directory relative paths",
    "数据 备份 恢复 数据库 日志 data backup back up restore database logs",
    "关于 更新 版本 许可 第三方 about updates version license notices rust slint",
    "常规 搜索 获焦后直接打字搜索 最近使用 历史记录 general type to search recent items history",
    "常规 鼠标与导航 滚轮循环切页 悬停切换分类 悬停延迟 双击 中键 定位 所在位置 空白 添加 general mouse navigation wheel tabs hover delay double middle reveal location blank add",
    "呼出方式 主窗口快捷键 常用快捷键 管理员 编辑 搜索 添加 打开 summon main window shortcuts ctrl+f ctrl+n f2 shift+enter edit search administrator add open",
    "贴边与窗口 临时固定快捷键 热键 window temporary pin shortcut hotkey",
];

fn settings_match(query: &str, section: i32) -> bool {
    let matches = |keywords: &&str| {
        query
            .split_whitespace()
            .all(|word| keywords.contains(&word.to_lowercase()))
    };
    if section < 0 {
        SETTINGS_SECTIONS.iter().any(matches)
    } else {
        SETTINGS_SECTIONS.get(section as usize).is_some_and(matches)
    }
}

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
                self.settings_page,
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
                    min: (470.0, 340.0),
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
                    (470.0, 340.0),
                )
            });
            (ui.get_page(), logical_size)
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
        let filter = ui.get_filter_text();
        let about_visible = if filter.is_empty() {
            ui.get_page() == 5
        } else {
            settings_match(&filter, 12)
        };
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
        } else if self.settings.hot_corner_enabled {
            format!("Raptim · {}", raptim::i18n::t("热角呼出", "Hot corner"))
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
        ui.set_middle_click_summon(self.settings.middle_click_summon);
        ui.set_middle_click_long_press(self.settings.middle_click_long_press);
        ui.set_middle_click_scope(i32::from(self.settings.middle_click_scope));
        ui.set_summon_position(i32::from(self.settings.effective_summon_position()));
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
        ui.set_hot_corner_enabled(self.settings.hot_corner_enabled);
        let corners = self.settings.effective_hot_corners();
        ui.set_hot_corner_tl(corners & raptim::docking::HOT_CORNER_TOP_LEFT != 0);
        ui.set_hot_corner_tr(corners & raptim::docking::HOT_CORNER_TOP_RIGHT != 0);
        ui.set_hot_corner_bl(corners & raptim::docking::HOT_CORNER_BOTTOM_LEFT != 0);
        ui.set_hot_corner_br(corners & raptim::docking::HOT_CORNER_BOTTOM_RIGHT != 0);
        ui.set_hot_corner_delay(self.settings.hot_corner_delay_ms as i32);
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

    fn settings_value(&self) -> Option<Settings> {
        let ui = self.settings_ui.as_ref()?;
        let mut draft = self.settings.clone();
        draft.hotkey = ui.get_hotkey_text().to_string();
        draft.hotkey_enabled = ui.get_hotkey_enabled();
        draft.pin_shortcut_enabled = ui.get_pin_shortcut_enabled();
        draft.pin_shortcut = ui.get_pin_shortcut_text().to_string();
        draft.wheel_switch_tabs = ui.get_wheel_switch_tabs();
        draft.hide_category_rail = ui.get_hide_category_rail();
        draft.middle_click_summon = ui.get_middle_click_summon();
        draft.middle_click_long_press = ui.get_middle_click_long_press();
        draft.middle_click_scope = ui.get_middle_click_scope().clamp(0, 1) as u8;
        let pos = ui.get_summon_position().clamp(
            i32::from(Settings::SUMMON_POSITION_REMEMBER),
            i32::from(Settings::SUMMON_POSITION_AT_CURSOR),
        ) as u8;
        draft.summon_position = Some(pos);
        draft.summon_at_cursor = pos == Settings::SUMMON_POSITION_AT_CURSOR;
        draft.theme_mode = ui.get_theme_mode().clamp(0, 2) as u8;
        draft.language = ui.get_language_mode().clamp(0, 2) as u8;
        draft.ui_scale_percent = ui.get_ui_scale_percent().clamp(
            i32::from(UI_SCALE_MIN_PERCENT),
            i32::from(UI_SCALE_MAX_PERCENT),
        ) as u16;
        draft.autostart = ui.get_autostart();
        draft.double_click = ui.get_double_click();
        draft.type_to_search = ui.get_type_to_search();
        draft.recent_items = ui.get_recent_items();
        draft.middle_reveal = ui.get_middle_reveal();
        draft.double_click_add = ui.get_double_click_add();
        draft.hot_corner_enabled = ui.get_hot_corner_enabled();
        draft.edge_hide = ui.get_edge_hide() && !draft.hot_corner_enabled;
        let mut corners = 0u8;
        if ui.get_hot_corner_tl() {
            corners |= raptim::docking::HOT_CORNER_TOP_LEFT;
        }
        if ui.get_hot_corner_tr() {
            corners |= raptim::docking::HOT_CORNER_TOP_RIGHT;
        }
        if ui.get_hot_corner_bl() {
            corners |= raptim::docking::HOT_CORNER_BOTTOM_LEFT;
        }
        if ui.get_hot_corner_br() {
            corners |= raptim::docking::HOT_CORNER_BOTTOM_RIGHT;
        }
        draft.hot_corners = corners;
        draft.hot_corner_delay_ms = ui.get_hot_corner_delay().max(0) as u32;
        draft.edge_strip_visible = ui.get_edge_strip_visible();
        draft.edge_strip_width_px = ui.get_edge_strip_width() as u32;
        draft.edge_reveal_delay_ms = ui.get_edge_reveal_delay().max(0) as u32;
        draft.edge_collapse_delay_ms = ui.get_edge_collapse_delay() as u32;
        draft.hide_on_focus_loss = ui.get_hide_on_focus_loss();
        draft.hover_switch = ui.get_hover_switch();
        draft.hover_delay_ms = ui.get_hover_delay() as u32;
        draft.relative_paths = ui.get_relative_paths();
        draft.hide_after_launch = ui.get_hide_after_launch();
        draft.launch_on_cursor_screen = ui.get_launch_on_cursor_screen();
        draft.fullscreen_protection = ui.get_fullscreen_protection();
        draft.protection_log = ui.get_protection_log();
        draft.protected_apps = ui
            .get_protected_apps()
            .iter()
            .map(|path| path.trim().trim_matches('"').to_string())
            .filter(|path| !path.is_empty())
            .collect();
        Some(draft)
    }

    pub(super) fn apply_settings(&mut self, field: i32) {
        if self.settings_ui.is_none() {
            return;
        }
        if field == 3 {
            self.save_window(true);
            let mut state = self.saved_window.clone();
            let Some(keep_topmost) = self
                .settings_ui
                .as_ref()
                .map(SettingsWindow::get_keep_topmost)
            else {
                return;
            };
            state.always_on_top = keep_topmost;
            match self.store.save_window_state(&state) {
                Ok(()) => {
                    self.saved_window = state;
                    self.window_candidate = None;
                    self.apply_main_topmost(
                        self.wants_topmost()
                            || (self.policy.protection() == Protection::Normal && self.edge_hidden),
                    );
                    if let Some(ui) = self.settings_ui.as_ref() {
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
            return;
        }
        let Some(mut draft) = self.settings_value() else {
            return;
        };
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
            && let Some(ui) = self.settings_ui.as_ref()
        {
            let global_changed = draft.hotkey != self.settings.hotkey
                || draft.hotkey_enabled != self.settings.hotkey_enabled;
            self.sync_settings_ui();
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
            return;
        }
        if let Err(e) = raptim::storage::validate_settings(&draft) {
            if field == 1 {
                // Roll the list back so an invalid entry cannot leak into the
                // next settings_value read from another field's apply.
                if let Some(ui) = self.settings_ui.as_ref() {
                    ui.set_protected_apps(strings(self.settings.protected_apps.clone()));
                    ui.set_protected_error(e.to_string().into());
                }
            } else {
                if let Some(ui) = self.settings_ui.as_ref() {
                    ui.set_status(e.to_string().into());
                }
            }
            return;
        }
        raptim::paths::resolve_protected_apps(&mut draft, &self.data_dir);
        if field == 1
            && let Some(ui) = self.settings_ui.as_ref()
        {
            ui.set_protected_error("".into());
        }
        if draft == self.settings {
            if let Some(ui) = self.settings_ui.as_ref() {
                ui.set_status("".into());
            }
            return;
        }
        let hotkey_changed = draft.hotkey_enabled != self.settings.hotkey_enabled
            || draft.hotkey != self.settings.hotkey;
        if hotkey_changed {
            if draft.hotkey_enabled {
                if let Err(error) = self
                    .hotkey
                    .configure(&draft.hotkey, self.policy.hotkey_enabled())
                {
                    if let Some(ui) = self.settings_ui.as_ref() {
                        ui.set_hotkey_text(self.settings.hotkey.clone().into());
                        ui.set_hotkey_enabled(self.settings.hotkey_enabled);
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
        if draft.autostart != self.settings.autostart
            && let Err(e) = platform::set_autostart(draft.autostart, &self.data_dir)
        {
            if hotkey_changed {
                let _ = self.hotkey.configure(
                    &self.settings.hotkey,
                    self.settings.hotkey_enabled && self.policy.hotkey_enabled(),
                );
            }
            self.sync_settings_ui();
            if let Some(ui) = self.settings_ui.as_ref() {
                ui.set_status(e.into());
            }
            return;
        }
        match self.store.save_settings(&draft) {
            Ok(()) => {
                self.user_summon_edge();
                if !draft.hot_corner_enabled && self.corner_popup.take().is_some() {
                    platform::set_opacity(self.main.window(), 1.);
                    self.apply_main_topmost(self.wants_topmost());
                }
                if !draft.effective_edge_hide() {
                    self.protection_resume.cancel();
                    self.dock = None;
                    self.edge_hidden = false;
                    self.edge_progress = 0.;
                    self.edge_motion = None;
                    self.edge_hold.clear();
                }
                let lang_changed = draft.language != self.settings.language;
                let scale_changed = draft.ui_scale_percent != self.settings.ui_scale_percent;
                let rail_changed = draft.hide_category_rail != self.settings.hide_category_rail;
                self.settings = draft;
                if !self.settings.recent_items && !self.recent.is_empty() {
                    self.clear_recent();
                }
                if lang_changed {
                    self.apply_language();
                }
                if scale_changed {
                    self.apply_ui_scale();
                }
                self.sync_dock_overhang();
                if !self.settings.effective_edge_hide() {
                    platform::decorate(self.main.window());
                }
                raptim::diagnostics::set_protection_log(self.settings.protection_log);
                if let Some(ui) = self.settings_ui.as_ref() {
                    ui.set_hotkey_error("".into());
                    ui.set_pin_shortcut_error("".into());
                    ui.set_autostart_warning(
                        platform::autostart_mismatch(&self.data_dir, self.settings.autostart)
                            .unwrap_or_default()
                            .into(),
                    );
                    ui.set_status("".into());
                    ui.invoke_saved();
                }
                self.sync_main_settings();
                if rail_changed {
                    self.change_rail();
                }
                self.apply_theme();
                self.evaluate();
                self.schedule_interaction();
            }
            Err(e) => {
                if hotkey_changed {
                    let _ = self.hotkey.configure(
                        &self.settings.hotkey,
                        self.settings.hotkey_enabled && self.policy.hotkey_enabled(),
                    );
                }
                if draft.autostart != self.settings.autostart {
                    let _ = platform::set_autostart(self.settings.autostart, &self.data_dir);
                }
                self.sync_settings_ui();
                if let Some(ui) = self.settings_ui.as_ref() {
                    ui.set_status(e.to_string().into());
                }
            }
        }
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
        let mut list = self.settings.protected_apps.clone();
        list.push(path);
        if let Some(ui) = self.settings_ui.as_ref() {
            ui.set_protected_apps(strings(list));
        }
        self.apply_settings(1);
    }

    pub(super) fn remove_protected(&mut self, index: i32) {
        if index < 0 {
            return;
        }
        let mut list = self.settings.protected_apps.clone();
        if (index as usize) >= list.len() {
            return;
        }
        list.remove(index as usize);
        if let Some(ui) = self.settings_ui.as_ref() {
            ui.set_protected_apps(strings(list));
        }
        self.apply_settings(1);
    }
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
    settings_ui.on_matches_section(|query, section| settings_match(&query, section));
    settings_ui.set_page(initial_page);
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
        let Some(ui) = s.settings_ui.as_ref() else {
            return;
        };
        ui.set_recording_hotkey(false);
        ui.set_hotkey_text(raptim::hotkey::DEFAULT.into());
        if s.settings.hotkey == raptim::hotkey::DEFAULT {
            let enabled = s.settings.hotkey_enabled && s.policy.hotkey_enabled();
            let err = s
                .hotkey
                .configure(raptim::hotkey::DEFAULT, enabled)
                .err()
                .unwrap_or_default();
            if let Some(ui) = s.settings_ui.as_ref() {
                ui.set_hotkey_error(err.into());
            }
            s.evaluate();
        } else {
            s.apply_settings(0);
        }
    });
    bind!(settings_ui, on_captured_hotkey, |s, value| {
        let Some(ui) = s.settings_ui.as_ref() else {
            return;
        };
        ui.set_recording_hotkey(false);
        if !value.is_empty() {
            match raptim::hotkey::parse(&value) {
                Ok(shortcut) => {
                    ui.set_hotkey_text(shortcut.label.into());
                    s.apply_settings(0);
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
        let Some(ui) = s.settings_ui.as_ref() else {
            return;
        };
        ui.set_recording_pin_shortcut(false);
        ui.set_pin_shortcut_error("".into());
        ui.set_pin_shortcut_text(raptim::hotkey::DEFAULT_PIN.into());
        s.apply_settings(0);
    });
    bind!(settings_ui, on_captured_pin_shortcut, |s, value| {
        let Some(ui) = s.settings_ui.as_ref() else {
            return;
        };
        ui.set_recording_pin_shortcut(false);
        if !value.is_empty() {
            match raptim::hotkey::parse_pin_shortcut(&value) {
                Ok(shortcut) => {
                    ui.set_pin_shortcut_text(shortcut.label.into());
                    ui.set_pin_shortcut_error("".into());
                    s.apply_settings(0);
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
    bind!(settings_ui, on_change, |s, field| {
        s.apply_settings(field);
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

#[cfg(test)]
mod tests {
    use super::settings_match;

    #[test]
    fn filters_match_all_words_in_one_section_across_languages() {
        assert!(settings_match("  MiDdLe  定位  ", 14));
        assert!(settings_match("CTRL+F 快捷键", 15));
        assert!(settings_match("最近使用", 13));
        assert!(!settings_match("最近使用", 1));
        assert!(settings_match("热角收纳", 6));
        assert!(settings_match("临时固定", 16));
        assert!(settings_match("热角  delay", -1));
        assert!(!settings_match("热角 backup", -1));
        assert!(!settings_match(
            "theme",
            super::SETTINGS_SECTIONS.len() as i32
        ));
    }
}
