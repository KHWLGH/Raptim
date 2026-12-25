//! Settings business logic: hotkey capture & conflict validation, atomic settings commit with
//! rollback, independent topmost persistence, atomic backup restore, update checks, and lazy
//! offline legal text helpers.

use crate::state::{AppEvent, CpuiApp};
use crate::views::{settings_view::UpdateInstallPhase, tools_view};
use cpui::{AppControl, Key, KeyCode, Shortcut};
use raptim_core::{
    diagnostics, hotkey, i18n,
    model::{Settings, Target},
    paths,
    platform::{self, MouseHookConfig, UpdateError, UpdateStage, UpdateStatus},
    policy::{Protection, ShowSource},
    storage,
};
use std::{
    path::Path,
    sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
    },
    time::{Duration, Instant},
};

pub const SAVED_INDICATOR_DURATION: Duration = Duration::from_millis(1600);
pub const UPDATE_NOTICE_DURATION: Duration = Duration::from_secs(30);
pub const MAX_PROTECTED_APPS: usize = 100;

pub const URL_RUST: &str = "https://www.rust-lang.org/";
pub const URL_CPUI: &str = "https://cpui.io/";
pub const URL_REPO: &str = "https://github.com/KHWLGH/Raptim";
pub const URL_ISSUES: &str = "https://github.com/KHWLGH/Raptim/issues";
pub const URL_CHANGELOG: &str = "https://github.com/KHWLGH/Raptim/blob/main/CHANGELOG.md";

const LICENSE_TEXT: &str = include_str!(concat!(env!("CARGO_MANIFEST_DIR"), "/../../LICENSE"));
const THIRD_PARTY_NOTICES_TEXT: &str = include_str!(concat!(
    env!("CARGO_MANIFEST_DIR"),
    "/../../THIRD_PARTY_NOTICES.md"
));

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SettingErrorTarget {
    Status,
    Hotkey,
    PinShortcut,
    ProtectedApps,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum CaptureAction {
    Ignore,
    Cancel,
    Captured(String),
}

#[derive(Clone, Copy, Debug)]
pub struct NoticeEntry {
    pub name: &'static str,
    pub version: &'static str,
    pub license: &'static str,
    pub detail_zh: &'static str,
    pub detail_en: &'static str,
}

pub fn license_text() -> &'static str {
    LICENSE_TEXT
}

pub fn third_party_notices_text() -> &'static str {
    THIRD_PARTY_NOTICES_TEXT
}

pub fn rust_version() -> &'static str {
    option_env!("RAPTIM_RUST_VERSION").unwrap_or("1.92+")
}

pub fn environment_summary() -> String {
    format!(
        "Raptim {} | Rust {} | CPUI 0.4.0 (Software) | SQLite WAL | Windows ({})",
        env!("CARGO_PKG_VERSION"),
        rust_version(),
        std::env::consts::ARCH
    )
}

pub fn third_party_entries() -> &'static [NoticeEntry] {
    &[
        NoticeEntry {
            name: "cpui / cpui-render",
            version: "0.4.0",
            license: "Apache-2.0",
            detail_zh: "纯 CPU 渲染即时模式界面框架（关于页 CPUI 标志仅作 Built with CPUI 指称性归属，受上游 TRADEMARKS.md 保护）",
            detail_en: "CPU-rendered immediate-mode UI framework (CPUI logo shown for referential \"Built with CPUI\" attribution per upstream TRADEMARKS.md)",
        },
        NoticeEntry {
            name: "Rust Logo",
            version: "rust-artwork",
            license: "CC BY 4.0",
            detail_zh: "Rust 项目官方标志（Rust Foundation），用于关于页 Rust 技术归属展示",
            detail_en: "Official Rust project logo (Rust Foundation), used for Rust attribution on the About page",
        },
        NoticeEntry {
            name: "rusqlite",
            version: "0.37.0",
            license: "MIT",
            detail_zh: "SQLite 存储封装，内置 SQLite 源码编译与在线备份",
            detail_en: "SQLite wrapper with bundled SQLite source and online backup",
        },
        NoticeEntry {
            name: "windows / windows-core",
            version: "0.62.2",
            license: "MIT OR Apache-2.0",
            detail_zh: "Win32 窗口、Shell、WIC 图像、拖放、热键、托盘与网络接口",
            detail_en: "Win32 windowing, Shell, WIC imaging, drag-and-drop, hotkeys, tray, and HTTP bindings",
        },
        NoticeEntry {
            name: "Lucide",
            version: "0.468.0",
            license: "ISC",
            detail_zh: "系统功能矢量图标来源",
            detail_en: "System Action vector icons",
        },
        NoticeEntry {
            name: "mozillazg/pinyin-data",
            version: "0.13.0",
            license: "MIT",
            detail_zh: "内嵌离线无声调中文全拼与首字母查表",
            detail_en: "Embedded offline plain Pinyin and initial-letter search table",
        },
        NoticeEntry {
            name: "base64",
            version: "0.23.1",
            license: "MIT OR Apache-2.0",
            detail_zh: "旧 JSON 备份的图标 Base64 兼容",
            detail_en: "Base64 icons in legacy JSON backups",
        },
        NoticeEntry {
            name: "serde / serde_json",
            version: "1.0.229 / 1.0.151",
            license: "MIT OR Apache-2.0",
            detail_zh: "配置、本机窗口状态与旧 JSON 备份的序列化",
            detail_en: "Serialization for settings, window state, and legacy JSON backups",
        },
        NoticeEntry {
            name: "thiserror",
            version: "2.0.20",
            license: "MIT OR Apache-2.0",
            detail_zh: "错误类型定义",
            detail_en: "Error type derivation",
        },
        NoticeEntry {
            name: "raw-window-handle",
            version: "0.6.2",
            license: "MIT OR Apache-2.0 OR Zlib",
            detail_zh: "获取窗口底层 Win32 HWND 句柄",
            detail_en: "Raw Win32 HWND handle access",
        },
    ]
}

/// Converts a CPUI key event plus native Windows modifier bitmask into a capture action.
///
/// `native_mods` bit layout matches `raptim_core::platform::key_modifiers()`:
/// bit 1 = Alt, bit 2 = Ctrl, bit 4 = Shift, bit 8 = Win.
pub fn capture_shortcut(shortcut: Shortcut, native_mods: u32) -> CaptureAction {
    let key_token: String = match shortcut.key {
        KeyCode::Named(Key::Escape) => return CaptureAction::Cancel,
        KeyCode::Named(Key::Space) | KeyCode::Char(' ') => "Space".into(),
        KeyCode::Named(Key::Tab) => "Tab".into(),
        KeyCode::Named(Key::Enter) => "Enter".into(),
        KeyCode::Named(Key::Insert) => "Insert".into(),
        KeyCode::Named(Key::Delete) => "Delete".into(),
        KeyCode::Named(Key::Home) => "Home".into(),
        KeyCode::Named(Key::End) => "End".into(),
        KeyCode::Named(Key::PageUp) => "PageUp".into(),
        KeyCode::Named(Key::PageDown) => "PageDown".into(),
        KeyCode::Named(Key::Backspace) => "Backspace".into(),
        KeyCode::Named(Key::Up) => "Up".into(),
        KeyCode::Named(Key::Down) => "Down".into(),
        KeyCode::Named(Key::Left) => "Left".into(),
        KeyCode::Named(Key::Right) => "Right".into(),
        KeyCode::Named(Key::F1) => "F1".into(),
        KeyCode::Named(Key::F2) => "F2".into(),
        KeyCode::Named(Key::F3) => "F3".into(),
        KeyCode::Named(Key::F4) => "F4".into(),
        KeyCode::Named(Key::F5) => "F5".into(),
        KeyCode::Named(Key::F6) => "F6".into(),
        KeyCode::Named(Key::F7) => "F7".into(),
        KeyCode::Named(Key::F8) => "F8".into(),
        KeyCode::Named(Key::F9) => "F9".into(),
        KeyCode::Named(Key::F10) => "F10".into(),
        KeyCode::Named(Key::F11) => "F11".into(),
        KeyCode::Named(Key::F12) => "F12".into(),
        KeyCode::Char(c) if c.is_ascii_alphanumeric() => c.to_ascii_uppercase().to_string(),
        KeyCode::Char(c)
            if matches!(
                c,
                '`' | '-' | '=' | '[' | ']' | '\\' | ';' | '\'' | ',' | '.' | '/'
            ) =>
        {
            c.to_string()
        }
        _ => return CaptureAction::Ignore,
    };

    let mut parts = Vec::with_capacity(5);
    if shortcut.mods.ctrl || (native_mods & 2 != 0) {
        parts.push("Ctrl".to_string());
    }
    if shortcut.mods.alt || (native_mods & 1 != 0) {
        parts.push("Alt".to_string());
    }
    if shortcut.mods.shift || (native_mods & 4 != 0) {
        parts.push("Shift".to_string());
    }
    if native_mods & 8 != 0 {
        parts.push("Win".to_string());
    }
    parts.push(key_token);
    CaptureAction::Captured(parts.join("+"))
}

/// Validates a captured shortcut string for either the global hotkey or the local pin shortcut.
pub fn validate_captured_shortcut(
    raw: &str,
    is_pin: bool,
    current_settings: &Settings,
) -> Result<String, String> {
    if is_pin {
        let pin = hotkey::parse_pin_shortcut(raw)?;
        let global = hotkey::parse(&current_settings.hotkey)
            .ok()
            .filter(|_| current_settings.hotkey_enabled);
        if let Some(conflict) = hotkey::pin_conflict(&pin, global.as_ref()) {
            return Err(conflict.into());
        }
        Ok(pin.label)
    } else {
        let global = hotkey::parse(raw)?;
        if current_settings.pin_shortcut_enabled
            && let Ok(pin) = hotkey::parse_pin_shortcut(&current_settings.pin_shortcut)
            && hotkey::pin_conflict(&pin, Some(&global)).is_some()
        {
            return Err(i18n::t(
                "与当前临时固定快捷键冲突，请先修改或关闭临时固定快捷键",
                "Conflicts with the active pin shortcut; change or disable pin shortcut first.",
            )
            .into());
        }
        Ok(global.label)
    }
}

/// Checks cross-field hotkey/pin conflicts before persisting a `Settings` draft.
///
/// Returns `Err((global_error, pin_error))` when enabling or changing either shortcut creates a
/// conflict with the other or with a reserved launcher shortcut.
pub fn check_pin_hotkey_conflict(
    draft: &Settings,
    current: &Settings,
) -> Result<(), (Option<String>, String)> {
    let relevant_change = draft.pin_shortcut != current.pin_shortcut
        || !current.pin_shortcut_enabled
        || draft.hotkey != current.hotkey
        || draft.hotkey_enabled != current.hotkey_enabled;
    if !draft.pin_shortcut_enabled || !relevant_change {
        return Ok(());
    }
    if let Ok(pin) = hotkey::parse_pin_shortcut(&draft.pin_shortcut)
        && let Some(error) = hotkey::pin_conflict(
            &pin,
            hotkey::parse(&draft.hotkey)
                .ok()
                .filter(|_| draft.hotkey_enabled)
                .as_ref(),
        )
    {
        let global_changed =
            draft.hotkey != current.hotkey || draft.hotkey_enabled != current.hotkey_enabled;
        let global_err = global_changed.then(|| {
            i18n::t(
                "请先解决临时固定快捷键冲突",
                "Resolve the pin shortcut conflict first.",
            )
            .to_string()
        });
        return Err((global_err, error.to_string()));
    }
    Ok(())
}

/// Normalizes, validates, deduplicates, and checks the 100-item cap for a new strict protected app.
pub fn prepare_protected_app_addition(
    existing: &[String],
    raw: &str,
    data_dir: &Path,
) -> Result<Option<String>, String> {
    let normalize = |path: &str| -> String {
        path.trim()
            .trim_matches('"')
            .replace('/', "\\")
            .to_lowercase()
    };
    let trimmed = raw.trim().trim_matches('"').to_string();
    if trimmed.is_empty() {
        return Ok(None);
    }
    let resolved = if (Target::File {
        path: trimmed.clone(),
    })
    .validate()
    .is_ok()
    {
        paths::absolute(&trimmed, data_dir)
            .to_string_lossy()
            .into_owned()
    } else {
        trimmed
    };
    if existing
        .iter()
        .any(|item| normalize(item) == normalize(&resolved))
    {
        return Err(i18n::t(
            "该程序已在保护列表中",
            "This program is already in the list",
        )
        .into());
    }
    if existing.len() >= MAX_PROTECTED_APPS {
        return Err(i18n::t(
            "严格保护程序最多 100 项",
            "At most 100 strict protected apps allowed",
        )
        .into());
    }
    Ok(Some(resolved))
}

/// Steps a millisecond delay setting cleanly along its grid (`min + k * step`), clamping to
/// `min..=max` and resetting to `default` when `delta == 0`.
pub fn step_delay_ms(current: u32, delta: i32, min: u32, max: u32, step: u32, default: u32) -> u32 {
    if delta == 0 {
        return default.clamp(min, max);
    }
    let step = step.max(1);
    if delta > 0 {
        if current >= max {
            return max;
        }
        let clamped = current.max(min);
        let offset = clamped - min;
        let next_offset = ((offset / step) + 1).saturating_mul(step);
        min.saturating_add(next_offset).min(max)
    } else {
        if current <= min {
            return min;
        }
        if current > max {
            return max;
        }
        let offset = current - min;
        let prev_offset = if offset.is_multiple_of(step) {
            offset.saturating_sub(step)
        } else {
            (offset / step) * step
        };
        min.saturating_add(prev_offset)
    }
}

pub fn sync_tray_tooltip(app: &CpuiApp) {
    let tooltip = if app.settings.hotkey_enabled {
        format!("Raptim · {}", app.settings.hotkey)
    } else if app.settings.middle_click_summon {
        format!("Raptim · {}", i18n::t("鼠标中键", "Middle-click"))
    } else if app.settings.double_click_desktop_summon && app.settings.double_click_taskbar_summon {
        format!(
            "Raptim · {}",
            i18n::t("双击桌面/任务栏", "Double-click shell")
        )
    } else if app.settings.double_click_desktop_summon {
        format!("Raptim · {}", i18n::t("双击桌面", "Double-click desktop"))
    } else if app.settings.double_click_taskbar_summon {
        format!("Raptim · {}", i18n::t("双击任务栏", "Double-click taskbar"))
    } else {
        "Raptim".to_string()
    };
    if let Some(tray) = &app.tray {
        tray.set_tooltip(&tooltip);
    }
}

pub fn refresh_autostart_warning(app: &mut CpuiApp) {
    app.settings_state.autostart_warning =
        platform::autostart_mismatch(&app.data_dir, app.settings.autostart).unwrap_or_default();
}

pub fn refresh_error_log_flag(app: &mut CpuiApp) {
    app.settings_state.has_error_log = diagnostics::error_log_path().is_some_and(|p| p.exists());
}

fn hook_config_for(app: &CpuiApp, settings: &Settings) -> MouseHookConfig {
    let allowed = app.policy.hotkey_enabled();
    MouseHookConfig {
        middle_click: settings.middle_click_summon && allowed,
        middle_long_press: settings.middle_click_long_press,
        middle_desktop_taskbar_only: settings.middle_click_scope
            == Settings::MIDDLE_CLICK_SCOPE_DESKTOP_TASKBAR,
        double_click_desktop: settings.double_click_desktop_summon && allowed,
        double_click_taskbar: settings.double_click_taskbar_summon && allowed,
    }
}

/// Validates and commits a modified `Settings` draft with atomic rollback of global hotkey,
/// mouse hook, and Windows `Run` autostart registry state on any error.
pub(crate) fn should_reconfigure_hotkey(
    force_retry: bool,
    draft: &Settings,
    current: &Settings,
) -> bool {
    force_retry || draft.hotkey_enabled != current.hotkey_enabled || draft.hotkey != current.hotkey
}

pub fn commit_settings(
    app: &mut CpuiApp,
    ctrl: &mut AppControl<'_>,
    mut draft: Settings,
    error_target: SettingErrorTarget,
    force_hotkey_retry: bool,
) {
    if let Err((global_err, pin_err)) = check_pin_hotkey_conflict(&draft, &app.settings) {
        if let Some(err) = global_err {
            app.settings_state.hotkey_error = err;
        }
        app.settings_state.pin_shortcut_error = pin_err;
        return;
    }

    if let Err(e) = storage::validate_settings(&draft) {
        let msg = e.to_string();
        match error_target {
            SettingErrorTarget::ProtectedApps => app.settings_state.protected_error = msg,
            SettingErrorTarget::Hotkey => app.settings_state.hotkey_error = msg,
            SettingErrorTarget::PinShortcut => app.settings_state.pin_shortcut_error = msg,
            SettingErrorTarget::Status => app.settings_state.status = msg,
        }
        return;
    }

    paths::resolve_protected_apps(&mut draft, &app.data_dir);
    if error_target == SettingErrorTarget::ProtectedApps {
        app.settings_state.protected_error.clear();
    }

    let hotkey_changed = should_reconfigure_hotkey(force_hotkey_retry, &draft, &app.settings);
    let hook_changed = draft.middle_click_summon != app.settings.middle_click_summon
        || draft.middle_click_long_press != app.settings.middle_click_long_press
        || draft.middle_click_scope != app.settings.middle_click_scope
        || draft.double_click_desktop_summon != app.settings.double_click_desktop_summon
        || draft.double_click_taskbar_summon != app.settings.double_click_taskbar_summon;

    if draft == app.settings && !hotkey_changed && !hook_changed {
        app.settings_state.status.clear();
        return;
    }

    if !draft.pin_shortcut_enabled {
        app.settings_state.recording_pin_shortcut = false;
    }

    if hotkey_changed {
        if draft.hotkey_enabled {
            if let Some(hotkey) = &mut app.hotkey
                && let Err(error) = hotkey.configure(&draft.hotkey, app.policy.hotkey_enabled())
            {
                app.settings_state.hotkey_error = error;
                return;
            }
        } else {
            if let Some(hotkey) = &mut app.hotkey {
                hotkey.set_enabled(&draft.hotkey, false);
            }
            app.settings_state.recording_hotkey = false;
        }
    }

    if hook_changed {
        let next_hook = hook_config_for(app, &draft);
        if let Some(mouse_hook) = &mut app.mouse_hook
            && let Err(error) = mouse_hook.configure_checked(next_hook)
        {
            if hotkey_changed && let Some(hotkey) = &mut app.hotkey {
                let _ = hotkey.configure(
                    &app.settings.hotkey,
                    app.settings.hotkey_enabled && app.policy.hotkey_enabled(),
                );
            }
            app.settings_state.status = error;
            return;
        }
    }

    let autostart_changed = draft.autostart != app.settings.autostart;
    if autostart_changed && let Err(error) = platform::set_autostart(draft.autostart, &app.data_dir)
    {
        if hotkey_changed && let Some(hotkey) = &mut app.hotkey {
            let _ = hotkey.configure(
                &app.settings.hotkey,
                app.settings.hotkey_enabled && app.policy.hotkey_enabled(),
            );
        }
        if hook_changed {
            let prev_hook = hook_config_for(app, &app.settings);
            if let Some(mouse_hook) = &mut app.mouse_hook {
                let _ = mouse_hook.configure_checked(prev_hook);
            }
        }
        app.settings_state.status = error;
        refresh_autostart_warning(app);
        return;
    }

    match app.store.save_settings(&draft) {
        Ok(()) => {
            let previous = std::mem::replace(&mut app.settings, draft);
            let pin_changed = app.settings.pin_shortcut != previous.pin_shortcut
                || app.settings.pin_shortcut_enabled != previous.pin_shortcut_enabled;
            let protected_changed = app.settings.protected_apps != previous.protected_apps;
            app.reconcile_settings(&previous, ctrl);
            sync_tray_tooltip(app);
            refresh_autostart_warning(app);
            if hotkey_changed || error_target == SettingErrorTarget::Hotkey {
                app.settings_state.hotkey_error.clear();
            }
            if pin_changed || error_target == SettingErrorTarget::PinShortcut {
                app.settings_state.pin_shortcut_error.clear();
            }
            if protected_changed || error_target == SettingErrorTarget::ProtectedApps {
                app.settings_state.protected_error.clear();
            }
            app.settings_state.status.clear();
            app.settings_state.clear_slider_drafts();
            app.settings_state.mark_saved();
        }
        Err(e) => {
            if hotkey_changed && let Some(hotkey) = &mut app.hotkey {
                let _ = hotkey.configure(
                    &app.settings.hotkey,
                    app.settings.hotkey_enabled && app.policy.hotkey_enabled(),
                );
            }
            if hook_changed {
                let prev_hook = hook_config_for(app, &app.settings);
                if let Some(mouse_hook) = &mut app.mouse_hook {
                    let _ = mouse_hook.configure_checked(prev_hook);
                }
            }
            if autostart_changed {
                let _ = platform::set_autostart(app.settings.autostart, &app.data_dir);
            }
            refresh_autostart_warning(app);
            app.settings_state.status = e.to_string();
        }
    }
}

/// Persists `always_on_top` independently in `local_state` and updates native Win32 topmost Z-order
/// via `platform::topmost` (NEVER `winit::set_window_level`).
pub fn apply_keep_topmost(app: &mut CpuiApp, ctrl: &mut AppControl<'_>, keep_topmost: bool) {
    app.save_window(true, ctrl);
    match app.store.save_always_on_top(keep_topmost) {
        Ok(state) => {
            app.saved_window = state;
            app.window_candidate = None;
            app.apply_main_topmost(
                app.wants_topmost()
                    || (app.policy.protection() == Protection::Normal && app.phase.is_collapsed()),
                ctrl,
            );
            app.settings_state.status.clear();
            app.settings_state.mark_saved();
        }
        Err(e) => {
            app.settings_state.status = e.to_string();
        }
    }
}

/// Atomically restores the prepared backup in `app.pending_import`, preserving local window state
/// (`local_state`) and reconciling all runtime subsystems.
pub fn apply_restore(app: &mut CpuiApp, ctrl: &mut AppControl<'_>) -> Result<(), String> {
    if app.settings_state.is_updating() {
        return Err(i18n::t(
            "正在下载或应用更新，请等待完成或先取消",
            "Update in progress; wait or cancel first",
        )
        .into());
    }
    if app.file_dialog_open() {
        return Err(i18n::t("请先关闭文件选择窗口", "Please close the file dialog first").into());
    }
    if app.importing
        || app.is_data_import_busy()
        || !app.pending_files.is_empty()
        || app.main_view.busy
    {
        return Err(i18n::t(
            "请先等待文件收录或数据导入完成，再恢复数据",
            "Wait for file or data import to finish before restoring data",
        )
        .into());
    }
    if app.editor_state.open {
        return Err(i18n::t(
            "请先保存或取消项目编辑",
            "Save or discard the current item edit first",
        )
        .into());
    }
    let Some(data) = app.pending_import.as_ref() else {
        app.settings_state.restore_confirm = false;
        return Ok(());
    };
    let old_hotkey = app.settings.hotkey.clone();
    let old_hotkey_enabled = app.settings.hotkey_enabled;
    if let Some(hotkey) = &mut app.hotkey {
        hotkey
            .configure(
                &data.settings().hotkey,
                data.settings().hotkey_enabled && app.policy.hotkey_enabled(),
            )
            .map_err(|e| e.to_string())?;
    }
    if let Err(error) = data.apply(&mut app.store) {
        if let Some(hotkey) = &mut app.hotkey {
            let _ = hotkey.configure(
                &old_hotkey,
                old_hotkey_enabled && app.policy.hotkey_enabled(),
            );
        }
        return Err(error.to_string());
    }

    app.bump_data_epoch();
    let _ = app.store.discard_undo();
    app.recent.clear();
    app.browsing.collapsed.clear();
    app.browsing.selected.clear();
    app.browsing.group_categories.clear();

    // Close and clean all tool overlays & transient main-window modals/batch/inline/nav state.
    tools_view::close_all_and_cleanup(app);
    app.main_view.reset_transient_state_on_restore();
    app.dismiss_search_state(ctrl);
    app.restore_dock_after_launch = None;

    let previous_settings = app.settings.clone();
    app.settings = app.store.settings().map_err(|e| e.to_string())?;
    paths::resolve_protected_apps(&mut app.settings, &app.data_dir);
    app.refresh().map_err(|e| e.to_string())?;
    app.reconcile_settings(&previous_settings, ctrl);
    sync_tray_tooltip(app);
    refresh_autostart_warning(app);
    platform::invalidate_system_dark_mode();
    app.apply_theme(ctrl);

    app.pending_import = None;
    app.settings_state.restore_confirm = false;
    app.linked_sync_inflight.clear();
    app.linked_sync_last.clear();
    app.linked_sync_gen.clear();
    app.sync_all_linked_categories();

    app.settings_state.status = i18n::t("已恢复", "Restored").into();
    app.settings_state.mark_saved();
    app.evaluate(ctrl);
    Ok(())
}

pub fn cancel_restore(app: &mut CpuiApp) {
    app.restore_generation = app.restore_generation.wrapping_add(1);
    app.pending_import = None;
    app.settings_state.restore_confirm = false;
    app.settings_state.status.clear();
}

pub fn dismiss_update_notice(app: &mut CpuiApp, cancel_in_flight: bool) {
    if cancel_in_flight {
        app.settings_state.update_check_generation =
            app.settings_state.update_check_generation.wrapping_add(1);
        app.settings_state.checking_update = false;
    }
    if app.settings_state.is_updating() {
        return;
    }
    app.settings_state.update_version.clear();
    app.settings_state.update_release_url = None;
    app.settings_state.update_release = None;
    app.settings_state.update_notice_expires = None;
}

pub fn format_update_phase(phase: UpdateInstallPhase) -> String {
    match phase {
        UpdateInstallPhase::Idle => String::new(),
        UpdateInstallPhase::DownloadingChecksums => {
            i18n::t("正在获取校验信息…", "Fetching checksums…").into()
        }
        UpdateInstallPhase::DownloadingPackage { downloaded, total } => {
            let dl_mib = (downloaded as f64) / (1024.0 * 1024.0);
            if let Some(t) = total
                && t > 0
            {
                let total_mib = (t as f64) / (1024.0 * 1024.0);
                let pct = ((downloaded as f64 / t as f64) * 100.0).clamp(0.0, 100.0);
                format!(
                    "{} {dl_mib:.1} / {total_mib:.1} MiB ({pct:.0}%)",
                    i18n::t("正在下载更新…", "Downloading update…")
                )
            } else {
                format!(
                    "{} {dl_mib:.1} MiB",
                    i18n::t("正在下载更新…", "Downloading update…")
                )
            }
        }
        UpdateInstallPhase::Verifying => i18n::t("正在校验 SHA-256…", "Verifying SHA-256…").into(),
        UpdateInstallPhase::Extracting => i18n::t("正在解压更新包…", "Extracting package…").into(),
        UpdateInstallPhase::SelfChecking => {
            i18n::t("正在校验新版本启动…", "Running self-check…").into()
        }
        UpdateInstallPhase::BackingUp => i18n::t("正在备份数据库…", "Backing up database…").into(),
        UpdateInstallPhase::Restarting => {
            i18n::t("正在重启应用更新…", "Restarting to apply update…").into()
        }
    }
}

pub fn start_update_check(app: &mut CpuiApp) {
    if app.settings_state.checking_update || app.settings_state.is_updating() {
        return;
    }
    dismiss_update_notice(app, true);
    let generation = app.settings_state.update_check_generation;
    app.settings_state.checking_update = true;
    app.settings_state.status.clear();
    if !app.spawn_callback(
        "raptim-check-update",
        || platform::check_github_release(env!("CARGO_PKG_VERSION")),
        move |app, status| {
            finish_update_check(app, generation, status);
        },
    ) {
        app.settings_state.checking_update = false;
    }
}

pub fn finish_update_check(app: &mut CpuiApp, generation: u64, status: UpdateStatus) {
    if generation != app.settings_state.update_check_generation {
        return;
    }
    app.settings_state.checking_update = false;
    if !app.settings_state.open || app.settings_state.page != 3 {
        return;
    }
    match status {
        UpdateStatus::Available(info) => {
            app.settings_state.update_version = info.version.clone();
            app.settings_state.update_release_url = Some(info.html_url.clone());
            app.settings_state.update_release = Some(info);
            app.settings_state.update_notice_expires =
                Some(Instant::now() + UPDATE_NOTICE_DURATION);
            app.settings_state.status.clear();
        }
        UpdateStatus::UpToDate { latest } => {
            app.settings_state.status = format!(
                "{} (v{latest})",
                i18n::t("当前已是最新版本", "You are up to date")
            );
        }
        UpdateStatus::NoRelease => {
            app.settings_state.status = i18n::t(
                "未找到已发布的 GitHub Release",
                "No published GitHub Release found",
            )
            .into();
        }
        UpdateStatus::RateLimited => {
            app.settings_state.status = i18n::t(
                "GitHub 接口请求受限，请稍后再试",
                "GitHub API rate limit reached; try again later",
            )
            .into();
        }
        UpdateStatus::Failed(detail) => {
            app.settings_state.status = format!(
                "{}: {detail}",
                i18n::t("检查更新失败", "Update check failed")
            );
        }
    }
}

fn update_busy_blocker(app: &CpuiApp) -> Option<&'static str> {
    if app.importing || app.is_data_import_busy() || !app.pending_files.is_empty() {
        return Some(i18n::t(
            "请先等待文件收录或数据导入完成",
            "Wait for file or data import to finish first",
        ));
    }
    if app.file_dialog_open() {
        return Some(i18n::t(
            "请先关闭文件选择窗口",
            "Please close the file dialog first",
        ));
    }
    if app.editor_state.dirty {
        return Some(i18n::t(
            "请先保存或放弃编辑窗口中的未保存改动",
            "Save or discard unsaved changes in the editor first",
        ));
    }
    None
}

pub fn start_in_place_update(app: &mut CpuiApp) {
    if app.settings_state.is_updating() {
        return;
    }
    if let Some(reason) = update_busy_blocker(app) {
        app.settings_state.status = reason.into();
        return;
    }
    let Some(info) = app.settings_state.update_release.clone() else {
        return;
    };
    if !info.can_in_place_update() {
        return;
    }

    app.settings_state.update_install_generation =
        app.settings_state.update_install_generation.wrapping_add(1);
    let generation = app.settings_state.update_install_generation;
    let cancel = Arc::new(AtomicBool::new(false));
    app.settings_state.update_cancel = Some(Arc::clone(&cancel));
    app.settings_state.update_notice_expires = None;
    app.settings_state.status.clear();
    app.settings_state.update_install = UpdateInstallPhase::DownloadingChecksums;

    let sink = app.events.clone();
    if !crate::state::spawn_bg("raptim-stage-update", move || {
        let sink_progress = sink.clone();
        let result = platform::stage_in_place_update(
            &info,
            env!("CARGO_PKG_VERSION"),
            &cancel,
            &mut |stage| {
                let phase = match stage {
                    UpdateStage::DownloadingChecksums => UpdateInstallPhase::DownloadingChecksums,
                    UpdateStage::DownloadingPackage { downloaded, total } => {
                        UpdateInstallPhase::DownloadingPackage { downloaded, total }
                    }
                    UpdateStage::Verifying => UpdateInstallPhase::Verifying,
                    UpdateStage::Extracting => UpdateInstallPhase::Extracting,
                    UpdateStage::SelfChecking => UpdateInstallPhase::SelfChecking,
                };
                sink_progress.send(AppEvent::Callback(Box::new(move |app| {
                    if app.settings_state.update_install_generation == generation
                        && app.settings_state.is_updating()
                        && !matches!(
                            app.settings_state.update_install,
                            UpdateInstallPhase::BackingUp | UpdateInstallPhase::Restarting
                        )
                    {
                        app.settings_state.update_install = phase;
                    }
                })));
            },
        );
        sink.send(AppEvent::Callback(Box::new(move |app| {
            finish_update_staging(app, generation, result);
        })));
    }) {
        app.settings_state.update_cancel = None;
        app.settings_state.update_install = UpdateInstallPhase::Idle;
    }
}

fn finish_update_staging(
    app: &mut CpuiApp,
    generation: u64,
    result: Result<platform::StagedUpdate, UpdateError>,
) {
    if generation != app.settings_state.update_install_generation {
        if let Ok(staged) = result {
            staged.cleanup();
        }
        return;
    }
    match result {
        Ok(staged) => {
            let cancelled = app
                .settings_state
                .update_cancel
                .as_ref()
                .is_some_and(|c| c.load(Ordering::SeqCst));
            if cancelled {
                staged.cleanup();
                app.settings_state.update_cancel = None;
                app.settings_state.update_install = UpdateInstallPhase::Idle;
                app.settings_state.status = i18n::t("已取消更新", "Update cancelled").into();
                return;
            }
            if let Some(reason) = update_busy_blocker(app) {
                staged.cleanup();
                app.settings_state.update_cancel = None;
                app.settings_state.update_install = UpdateInstallPhase::Idle;
                app.settings_state.status = reason.into();
                return;
            }
            app.settings_state.update_install = UpdateInstallPhase::BackingUp;
            app.settings_state.update_cancel = None;
            let data_dir = app.data_dir.clone();
            app.spawn_callback(
                "raptim-pre-update-backup",
                move || (staged, platform::write_pre_update_backup(&data_dir)),
                move |app, (staged, backup)| {
                    if generation != app.settings_state.update_install_generation {
                        staged.cleanup();
                        return;
                    }
                    match backup {
                        Ok(()) => {
                            app.settings_state.update_install = UpdateInstallPhase::Restarting;
                            app.defer_control(move |app, ctrl| {
                                app.begin_update_restart(ctrl, staged);
                            });
                        }
                        Err(err) => {
                            staged.cleanup();
                            app.settings_state.update_install = UpdateInstallPhase::Idle;
                            app.settings_state.status = format!(
                                "{}: {err}",
                                i18n::t(
                                    "更新前备份数据库失败，已中止更新",
                                    "Pre-update database backup failed; update aborted"
                                )
                            );
                        }
                    }
                },
            );
        }
        Err(UpdateError::Cancelled) => {
            app.settings_state.update_cancel = None;
            app.settings_state.update_install = UpdateInstallPhase::Idle;
            app.settings_state.status = i18n::t("已取消更新", "Update cancelled").into();
        }
        Err(UpdateError::Failed(msg)) => {
            app.settings_state.update_cancel = None;
            app.settings_state.update_install = UpdateInstallPhase::Idle;
            app.settings_state.update_notice_expires = None;
            app.settings_state.status = format!("{}: {msg}", i18n::t("更新失败", "Update failed"));
        }
    }
}

pub fn cancel_in_place_update(app: &mut CpuiApp) {
    if !app.settings_state.update_install.can_cancel() {
        return;
    }
    if let Some(cancel) = app.settings_state.update_cancel.take() {
        cancel.store(true, Ordering::SeqCst);
    }
    app.settings_state.update_install_generation =
        app.settings_state.update_install_generation.wrapping_add(1);
    app.settings_state.update_install = UpdateInstallPhase::Idle;
    app.settings_state.status = i18n::t("已取消更新", "Update cancelled").into();
}

pub fn open_external_url(app: &CpuiApp, url: String) {
    app.spawn_callback(
        "raptim-open-url",
        move || platform::launch(&Target::Url { url }),
        |app, res| {
            if let Err(e) = res {
                app.settings_state.status = e.message();
            }
        },
    );
}

pub fn open_backup_dialog(app: &mut CpuiApp) {
    let database = app.data_dir.join("raptim.db");
    let filter_label = i18n::t("Raptim 备份", "Raptim backup").to_string();
    app.run_file_dialog(
        move || platform::save_file(Some((&filter_label, &["db"])), "raptim-backup.db"),
        move |app, picked| {
            let Some(path) = picked else {
                return;
            };
            app.settings_state.status = i18n::t("正在备份…", "Backing up…").into();
            app.spawn_callback(
                "raptim-backup-db",
                move || {
                    platform::dialogs::write_backup_atomic(&path, &database)
                        .map_err(|e| e.to_string())
                },
                |app, result| match result {
                    Ok(()) => {
                        app.settings_state.status = i18n::t("已备份", "Backup saved").into();
                        app.settings_state.mark_saved();
                    }
                    Err(error) => {
                        app.settings_state.status = error;
                    }
                },
            );
        },
    );
}

pub fn open_restore_dialog(app: &mut CpuiApp) {
    if app.settings_state.is_updating() {
        app.settings_state.status = i18n::t(
            "正在下载或应用更新，请等待完成或先取消",
            "Update in progress; wait or cancel first",
        )
        .into();
        return;
    }
    if app.is_data_import_busy() {
        app.settings_state.status = i18n::t(
            "请先等待数据导入完成",
            "Wait for data import to finish first",
        )
        .into();
        return;
    }
    app.restore_generation = app.restore_generation.wrapping_add(1);
    app.pending_import = None;
    app.settings_state.restore_confirm = false;
    let generation = app.restore_generation;
    let base = app.data_dir.clone();
    let filter_label = i18n::t("Raptim 备份", "Raptim backup").to_string();
    app.run_file_dialog(
        move || platform::pick_file(Some((&filter_label, &["db", "json"]))),
        move |app, picked| {
            let Some(path) = picked else {
                return;
            };
            if generation != app.restore_generation {
                return;
            }
            app.settings_state.status = i18n::t("正在校验备份…", "Checking backup…").into();
            let sink = app.events.clone();
            crate::state::spawn_bg("raptim-prepare-restore", move || {
                let result = storage::PreparedRestore::open(&path, &base)
                    .map(Box::new)
                    .map_err(|e| e.to_string());
                sink.send(AppEvent::RestorePrepared { generation, result });
            });
        },
    );
}

pub fn open_protected_app_dialog(app: &mut CpuiApp) {
    let filter_label = i18n::t("程序", "Programs").to_string();
    app.run_file_dialog(
        move || platform::pick_file(Some((&filter_label, &["exe"]))),
        move |app, picked| {
            let Some(path) = picked else {
                return;
            };
            let raw = path.to_string_lossy().into_owned();
            add_protected_app(app, raw, false);
        },
    );
}

pub fn add_protected_app(app: &mut CpuiApp, raw: String, clear_input_on_success: bool) {
    match prepare_protected_app_addition(&app.settings.protected_apps, &raw, &app.data_dir) {
        Ok(None) => {}
        Ok(Some(resolved)) => {
            let mut draft = app.settings.clone();
            draft.protected_apps.push(resolved);
            let before_len = app.settings.protected_apps.len();
            app.defer_control(move |app, ctrl| {
                commit_settings(app, ctrl, draft, SettingErrorTarget::ProtectedApps, false);
                if clear_input_on_success && app.settings.protected_apps.len() > before_len {
                    app.settings_state.protected_input.clear();
                }
            });
        }
        Err(error) => {
            app.settings_state.protected_error = error;
        }
    }
}

pub fn remove_protected_app(app: &mut CpuiApp, index: usize) {
    if index >= app.settings.protected_apps.len() {
        return;
    }
    let mut draft = app.settings.clone();
    draft.protected_apps.remove(index);
    app.defer_control(move |app, ctrl| {
        commit_settings(app, ctrl, draft, SettingErrorTarget::ProtectedApps, false);
    });
}

pub fn begin_recording(app: &mut CpuiApp, is_pin: bool) {
    if is_pin {
        let next = !app.settings_state.recording_pin_shortcut;
        app.settings_state.recording_pin_shortcut = next;
        app.settings_state.recording_hotkey = false;
        app.settings_state.pin_shortcut_error.clear();
    } else {
        let next = !app.settings_state.recording_hotkey;
        app.settings_state.recording_hotkey = next;
        app.settings_state.recording_pin_shortcut = false;
        app.settings_state.hotkey_error.clear();
    }
    app.defer_control(move |app, ctrl| {
        if !app.allowed(ShowSource::Settings, ctrl) {
            app.settings_state.recording_hotkey = false;
            app.settings_state.recording_pin_shortcut = false;
        }
        app.sync_summon_inputs();
    });
}

pub fn stop_recording(app: &mut CpuiApp) {
    if app.settings_state.recording_hotkey || app.settings_state.recording_pin_shortcut {
        app.settings_state.recording_hotkey = false;
        app.settings_state.recording_pin_shortcut = false;
        app.defer_control(|app, _| {
            app.sync_summon_inputs();
        });
    }
}

pub fn apply_captured_shortcut(app: &mut CpuiApp, raw: String, is_pin: bool) {
    match validate_captured_shortcut(&raw, is_pin, &app.settings) {
        Ok(canonical) => {
            app.settings_state.recording_hotkey = false;
            app.settings_state.recording_pin_shortcut = false;
            let mut draft = app.settings.clone();
            if is_pin {
                draft.pin_shortcut = canonical;
                app.defer_control(move |app, ctrl| {
                    commit_settings(app, ctrl, draft, SettingErrorTarget::PinShortcut, false);
                    app.sync_summon_inputs();
                });
            } else {
                draft.hotkey = canonical;
                app.defer_control(move |app, ctrl| {
                    commit_settings(app, ctrl, draft, SettingErrorTarget::Hotkey, true);
                    app.sync_summon_inputs();
                });
            }
        }
        Err(error) => {
            if is_pin {
                app.settings_state.pin_shortcut_error = error;
                app.settings_state.recording_pin_shortcut = true;
            } else {
                app.settings_state.hotkey_error = error;
                app.settings_state.recording_hotkey = true;
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use cpui::Mods;

    #[test]
    fn capture_shortcut_maps_keys_escape_and_native_modifiers() {
        assert_eq!(
            capture_shortcut(Shortcut::new(Key::Escape), 0),
            CaptureAction::Cancel
        );

        assert_eq!(
            capture_shortcut(Shortcut::new(Key::Space), 1),
            CaptureAction::Captured("Alt+Space".into())
        );
        assert!(validate_captured_shortcut("Alt+Space", false, &Settings::default()).is_ok());

        let ctrl_alt_space = Shortcut {
            mods: Mods {
                ctrl: true,
                alt: true,
                shift: false,
                cmd: false,
            },
            key: KeyCode::Named(Key::Space),
        };
        assert_eq!(
            capture_shortcut(ctrl_alt_space, 0),
            CaptureAction::Captured("Ctrl+Alt+Space".into())
        );

        // Native Win modifier (bit 8) merges with CPUI key code.
        let win_k = Shortcut {
            mods: Mods::default(),
            key: KeyCode::Char('k'),
        };
        assert_eq!(
            capture_shortcut(win_k, 8),
            CaptureAction::Captured("Win+K".into())
        );

        // Native Alt+Shift (bits 1 | 4) + function key.
        let alt_shift_f12 = Shortcut::new(Key::F12);
        assert_eq!(
            capture_shortcut(alt_shift_f12, 1 | 4),
            CaptureAction::Captured("Alt+Shift+F12".into())
        );

        // Punctuation supported by Windows RegisterHotKey.
        let ctrl_backquote = Shortcut::new('`').ctrl();
        assert_eq!(
            capture_shortcut(ctrl_backquote, 0),
            CaptureAction::Captured("Ctrl+`".into())
        );
    }

    #[test]
    fn hotkey_and_pin_shortcut_validation_rejects_invalid_and_conflicts() {
        let mut settings = Settings::default();
        assert_eq!(settings.hotkey, "Ctrl+Alt+Space");
        assert_eq!(settings.pin_shortcut, "Space");

        // Bare key is rejected for global hotkey.
        assert!(validate_captured_shortcut("K", false, &settings).is_err());
        assert!(validate_captured_shortcut("Shift+K", false, &settings).is_err());

        // Valid global hotkey accepted and canonicalized.
        assert_eq!(
            validate_captured_shortcut("alt+ctrl+k", false, &settings).unwrap(),
            "Ctrl+Alt+K"
        );

        // Pin shortcut conflicting with enabled global hotkey is rejected.
        assert!(validate_captured_shortcut("Ctrl+Alt+Space", true, &settings).is_err());
        // Reserved launcher shortcuts are rejected for pin shortcut.
        for reserved in ["Ctrl+F", "Ctrl+N", "Ctrl+0", "Ctrl+,", "Alt+Enter", "F2"] {
            assert!(
                validate_captured_shortcut(reserved, true, &settings).is_err(),
                "expected {reserved} to be rejected"
            );
        }
        // Valid pin shortcut accepted.
        assert_eq!(
            validate_captured_shortcut("ctrl+p", true, &settings).unwrap(),
            "Ctrl+P"
        );

        // Changing global hotkey to match active pin shortcut is rejected.
        settings.pin_shortcut = "Ctrl+P".into();
        settings.pin_shortcut_enabled = true;
        assert!(validate_captured_shortcut("Ctrl+P", false, &settings).is_err());

        // Disabling pin shortcut removes the conflict.
        settings.pin_shortcut_enabled = false;
        assert_eq!(
            validate_captured_shortcut("Ctrl+P", false, &settings).unwrap(),
            "Ctrl+P"
        );
    }

    #[test]
    fn check_pin_hotkey_conflict_detects_cross_field_conflicts_on_re_enable() {
        let current = Settings {
            hotkey: "Ctrl+P".into(),
            hotkey_enabled: true,
            pin_shortcut: "Ctrl+P".into(),
            pin_shortcut_enabled: false,
            ..Settings::default()
        };
        let mut draft = current.clone();
        draft.pin_shortcut_enabled = true;
        let err = check_pin_hotkey_conflict(&draft, &current).unwrap_err();
        assert!(err.0.is_none());
        assert!(!err.1.is_empty());

        // Re-enabling global hotkey that matches enabled pin shortcut flags both.
        let current2 = Settings {
            hotkey: "Ctrl+P".into(),
            hotkey_enabled: false,
            pin_shortcut: "Ctrl+P".into(),
            pin_shortcut_enabled: true,
            ..Settings::default()
        };
        let mut draft2 = current2.clone();
        draft2.hotkey_enabled = true;
        let err2 = check_pin_hotkey_conflict(&draft2, &current2).unwrap_err();
        assert!(err2.0.is_some());
        assert!(!err2.1.is_empty());
    }

    #[test]
    fn protected_app_addition_resolves_relative_dedups_and_enforces_cap() {
        let base = Path::new(r"C:\Apps\Raptim");
        assert_eq!(
            prepare_protected_app_addition(&[], "   ", base).unwrap(),
            None
        );

        let added = prepare_protected_app_addition(&[], r#"".\Games\game.exe""#, base)
            .unwrap()
            .unwrap();
        assert_eq!(added, r"C:\Apps\Raptim\Games\game.exe");

        // Case-insensitive and slash-normalized duplicate rejection.
        let existing = vec![added];
        assert!(
            prepare_protected_app_addition(&existing, "c:/apps/raptim/games/GAME.EXE", base)
                .is_err()
        );

        // 100-item cap enforcement.
        let full: Vec<String> = (0..MAX_PROTECTED_APPS)
            .map(|i| format!(r"C:\Games\game_{i}.exe"))
            .collect();
        assert!(prepare_protected_app_addition(&full, r"C:\Games\extra.exe", base).is_err());
    }

    #[test]
    fn step_delay_ms_handles_grid_legacy_and_bounds() {
        // Edge reveal delay: 0..=1000, step 20, default 120.
        assert_eq!(step_delay_ms(0, -1, 0, 1000, 20, 120), 0);
        assert_eq!(step_delay_ms(0, 1, 0, 1000, 20, 120), 20);
        assert_eq!(step_delay_ms(24, -1, 0, 1000, 20, 120), 20);
        assert_eq!(step_delay_ms(24, 1, 0, 1000, 20, 120), 40);
        assert_eq!(step_delay_ms(120, 1, 0, 1000, 20, 120), 140);
        assert_eq!(step_delay_ms(120, -1, 0, 1000, 20, 120), 100);
        assert_eq!(step_delay_ms(1000, 1, 0, 1000, 20, 120), 1000);
        assert_eq!(step_delay_ms(400, 0, 0, 1000, 20, 120), 120);

        // Collapse delay: 100..=2000, step 50, default 250.
        assert_eq!(step_delay_ms(100, -1, 100, 2000, 50, 250), 100);
        assert_eq!(step_delay_ms(100, 1, 100, 2000, 50, 250), 150);
        assert_eq!(step_delay_ms(260, -1, 100, 2000, 50, 250), 250);
        assert_eq!(step_delay_ms(260, 1, 100, 2000, 50, 250), 300);
        assert_eq!(step_delay_ms(2000, 1, 100, 2000, 50, 250), 2000);
        assert_eq!(step_delay_ms(900, 0, 100, 2000, 50, 250), 250);
    }

    #[test]
    fn legal_texts_and_environment_summary_are_offline_and_cpui_branded() {
        assert!(license_text().contains("Apache License"));
        assert!(license_text().contains("Version 2.0, January 2004"));
        assert!(third_party_notices_text().contains("Apache-2.0"));
        let env = environment_summary();
        assert!(env.contains("Raptim "));
        assert!(env.contains("CPUI 0.4.0"));
        assert!(!env.contains("Slint"));
        assert!(
            third_party_entries()
                .iter()
                .any(|e| e.name.contains("cpui") && e.license == "Apache-2.0")
        );
        assert!(
            !third_party_entries()
                .iter()
                .any(|e| e.name.to_ascii_lowercase().contains("slint") || e.name == "image")
        );
    }

    #[test]
    fn settings_state_lazy_legal_lines_populate_on_open_and_release_on_close() {
        let mut state = crate::views::settings_view::SettingsState::default();
        assert!(!state.legal_open);
        assert!(state.legal_license_lines.is_empty());
        assert!(state.legal_notices_lines.is_empty());

        state.open_legal(0);
        assert!(state.legal_open);
        assert_eq!(state.legal_tab, 0);
        assert!(state.legal_license_lines.len() > 100);
        assert!(state.legal_notices_lines.is_empty());

        state.open_legal(1);
        assert_eq!(state.legal_tab, 1);
        assert!(!state.legal_notices_lines.is_empty());

        state.close_legal();
        assert!(!state.legal_open);
        assert!(state.legal_license_lines.is_empty());
        assert!(state.legal_notices_lines.is_empty());

        assert!(!state.has_inline_error());
        state.hotkey_error = "conflict".into();
        assert!(state.has_inline_error());
        state.hotkey_error.clear();
        state.mark_saved();
        assert!(state.saved_until.is_some());
    }

    #[test]
    fn should_reconfigure_hotkey_ignores_unrelated_settings_changes() {
        let current = Settings::default();
        let mut theme_draft = current.clone();
        theme_draft.theme_mode = 1;
        assert!(!should_reconfigure_hotkey(false, &theme_draft, &current));
        assert!(should_reconfigure_hotkey(true, &theme_draft, &current));

        let mut hotkey_draft = current.clone();
        hotkey_draft.hotkey = "Ctrl+Alt+K".into();
        assert!(should_reconfigure_hotkey(false, &hotkey_draft, &current));

        let mut toggle_draft = current.clone();
        toggle_draft.hotkey_enabled = !current.hotkey_enabled;
        assert!(should_reconfigure_hotkey(false, &toggle_draft, &current));
    }

    #[test]
    fn update_install_phase_progress_labels_and_cancel_guard() {
        let mut state = crate::views::settings_view::SettingsState::default();
        assert!(!state.is_updating());
        assert!(!UpdateInstallPhase::Idle.can_cancel());
        assert_eq!(UpdateInstallPhase::Idle.progress_ratio(), 0.0);

        state.update_install = UpdateInstallPhase::DownloadingPackage {
            downloaded: 1024 * 1024,
            total: Some(2 * 1024 * 1024),
        };
        assert!(state.is_updating());
        assert!(state.update_install.can_cancel());
        let ratio = state.update_install.progress_ratio();
        assert!(ratio > 0.45 && ratio < 0.47, "got {ratio}");
        let label = format_update_phase(state.update_install);
        assert!(label.contains("1.0 / 2.0 MiB") && label.contains("50%"));

        // Backing up and restarting are non-cancellable critical sections.
        let cancel = Arc::new(AtomicBool::new(false));
        state.update_cancel = Some(Arc::clone(&cancel));
        state.update_install = UpdateInstallPhase::BackingUp;
        assert!(!state.update_install.can_cancel());
        assert!(!UpdateInstallPhase::Restarting.can_cancel());
        assert!(UpdateInstallPhase::Restarting.progress_ratio() == 1.0);
    }
}
