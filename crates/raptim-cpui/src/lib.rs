//! Raptim CPUI desktop frontend library entry and offscreen preview hooks.

mod dock_loop;
pub mod icons;
pub mod offscreen;
pub(crate) mod shell;
pub mod state;
#[cfg(test)]
pub(crate) mod test_harness;
pub(crate) mod theme;
pub(crate) mod ui_helpers;
pub mod views;

pub use cpui;
pub use raptim_core;

use crate::icons::IconStore;
use crate::shell::{WINDOW_MAIN, window_editor, window_settings};
use crate::state::{AppEvent, ChildWindowSlot, CpuiApp, EventSink, Scheduler, UiCommand};
use cpui::{App, AppControl, Ui, Window};
use raptim_core::{
    diagnostics,
    docking::Edge,
    i18n,
    model::{Error, Settings},
    paths,
    platform::{self, MouseHookConfig, ProtectionCache},
    policy::{DisplayPolicy, decide},
    session::{Browsing, DragState, MainWindowPhase},
    storage::Store,
    windowing::{self, ScaleMode},
};
use std::{
    collections::{HashMap, HashSet},
    ffi::OsString,
    path::PathBuf,
    sync::{
        Arc, Mutex,
        atomic::{AtomicU64, Ordering},
        mpsc,
    },
    time::Instant,
};

#[derive(Clone, Debug, PartialEq, Eq)]
struct CliArgs {
    data_dir: Option<PathBuf>,
    portable: bool,
    silent: bool,
    self_check: bool,
    wait_pid: Option<u32>,
    cleanup_old: Option<String>,
    updated_from: Option<String>,
}

fn parse_cli_args<I>(args: I) -> std::result::Result<CliArgs, String>
where
    I: IntoIterator<Item = OsString>,
{
    let mut data_dir = None;
    let mut portable = false;
    let mut silent = false;
    let mut self_check = false;
    let mut wait_pid = None;
    let mut cleanup_old = None;
    let mut updated_from = None;
    let mut iter = args.into_iter();
    while let Some(arg) = iter.next() {
        if arg == "--data-dir" {
            let dir = iter.next().ok_or_else(|| {
                i18n::t("--data-dir 需要目录", "--data-dir requires a directory").to_string()
            })?;
            data_dir = Some(PathBuf::from(dir));
        } else if arg == "--portable" {
            portable = true;
        } else if arg == "--silent" {
            silent = true;
        } else if arg == "--self-check" {
            self_check = true;
        } else if arg == "--wait-pid" {
            let raw = iter.next().ok_or_else(|| {
                i18n::t("--wait-pid 需要进程 ID", "--wait-pid requires a PID").to_string()
            })?;
            let pid = raw
                .to_str()
                .and_then(|s| s.parse::<u32>().ok())
                .filter(|&p| p > 0)
                .ok_or_else(|| {
                    i18n::t("--wait-pid 参数无效", "Invalid --wait-pid value").to_string()
                })?;
            wait_pid = Some(pid);
        } else if arg == "--cleanup-old" {
            let raw = iter.next().ok_or_else(|| {
                i18n::t(
                    "--cleanup-old 需要文件名",
                    "--cleanup-old requires a filename",
                )
                .to_string()
            })?;
            cleanup_old = Some(raw.to_string_lossy().into_owned());
        } else if arg == "--updated-from" {
            let raw = iter.next().ok_or_else(|| {
                i18n::t(
                    "--updated-from 需要版本号",
                    "--updated-from requires a version",
                )
                .to_string()
            })?;
            updated_from = Some(raw.to_string_lossy().into_owned());
        } else {
            return Err(format!(
                "{}: {}",
                i18n::t("未知参数", "Unknown argument"),
                arg.to_string_lossy()
            ));
        }
    }
    if portable && data_dir.is_some() {
        return Err(i18n::t(
            "--portable 与 --data-dir 不能同时使用",
            "--portable and --data-dir cannot be used together",
        )
        .to_string());
    }
    Ok(CliArgs {
        data_dir,
        portable,
        silent,
        self_check,
        wait_pid,
        cleanup_old,
        updated_from,
    })
}

fn is_permission_error(message: &str) -> bool {
    let low = message.to_lowercase();
    low.contains("access is denied")
        || low.contains("permission denied")
        || low.contains("readonly")
        || low.contains("read-only")
        || low.contains("拒绝访问")
        || low.contains("只读")
}

fn error_log_detail() -> String {
    diagnostics::error_log_path()
        .map(|path| format!("\n{}: {}", i18n::t("详细记录", "Error log"), path.display()))
        .unwrap_or_default()
}

impl App for CpuiApp {
    fn ui(&mut self, ui: &mut Ui<'_>) {
        views::render_window(self, ui);
    }

    fn update(&mut self, app: &mut AppControl<'_>) {
        self.on_update(app);
    }

    /// Background wakeups (timers, worker callbacks) repaint only when `on_update` changed state
    /// a view reads; user input still repaints through CPUI's own input path.
    fn update_needs_redraw(&mut self) -> bool {
        self.take_redraw_needed()
    }

    fn close_requested(&mut self, window: Window) -> bool {
        if window == WINDOW_MAIN {
            // Closing MainWindow hides to tray (preserving docked anchor) instead of quitting.
            self.events.send(AppEvent::HideToTray);
            return false;
        }
        if window == window_settings() {
            if self.file_dialog_open() {
                let msg = i18n::t("请先关闭文件选择窗口", "Please close the file dialog first");
                self.settings_state.status = msg.into();
                self.status(msg);
                return false;
            }
            if self.settings_state.is_updating() {
                let msg = i18n::t(
                    "正在下载或应用更新，请等待完成或先取消",
                    "Update in progress; wait or cancel first",
                );
                self.settings_state.status = msg.into();
                self.status(msg);
                return false;
            }
            self.events
                .send(AppEvent::UiCommand(UiCommand::CloseSettings));
            return false;
        }
        if window == window_editor() {
            if self.file_dialog_open() {
                self.status(i18n::t(
                    "请先关闭文件选择窗口",
                    "Please close the file dialog first",
                ));
                return false;
            }
            if self.editor_state.dirty {
                self.editor_state.discard_confirm = true;
                return false;
            }
            self.events
                .send(AppEvent::UiCommand(UiCommand::CloseEditor));
            return false;
        }
        true
    }
}

/// Starts Raptim using command-line arguments, returning any fatal startup error.
pub fn try_run() -> std::result::Result<(), Box<dyn std::error::Error>> {
    i18n::apply_language_mode(i18n::LANGUAGE_SYSTEM);
    let cli = parse_cli_args(std::env::args_os().skip(1))?;
    if cli.self_check {
        println!("raptim {}", env!("CARGO_PKG_VERSION"));
        return Ok(());
    }
    if cli.wait_pid.is_some() || cli.cleanup_old.is_some() {
        platform::finish_in_place_update_handoff(cli.wait_pid, cli.cleanup_old.as_deref());
    } else {
        platform::sweep_leftover_update_files();
    }
    let relaunch = platform::RelaunchArgs {
        data_dir: cli.data_dir.clone(),
        portable: cli.portable,
    };
    let data_dir = match cli.data_dir {
        Some(path) => path,
        None => std::env::current_exe()?
            .parent()
            .ok_or(i18n::t(
                "无法确定程序目录",
                "Unable to determine application directory",
            ))?
            .to_path_buf(),
    };
    run_at_with_launch(data_dir, cli.silent, relaunch, cli.updated_from)
}

/// Starts Raptim at a specific data directory and startup visibility mode.
pub fn run_at_with_mode(
    data_dir: PathBuf,
    silent_startup: bool,
) -> std::result::Result<(), Box<dyn std::error::Error>> {
    run_at_with_launch(
        data_dir,
        silent_startup,
        platform::RelaunchArgs::default(),
        None,
    )
}

fn run_at_with_launch(
    data_dir: PathBuf,
    silent_startup: bool,
    relaunch: platform::RelaunchArgs,
    updated_from_version: Option<String>,
) -> std::result::Result<(), Box<dyn std::error::Error>> {
    std::fs::create_dir_all(&data_dir)?;
    let data_dir = data_dir.canonicalize()?;
    diagnostics::attach(&data_dir);
    std::panic::set_hook(Box::new(|info| {
        let location = info.location().map_or_else(
            || i18n::t("<未知位置>", "<unknown location>").into(),
            |l| format!("{}:{}", l.file(), l.line()),
        );
        let payload = info
            .payload()
            .downcast_ref::<&str>()
            .map(|s| s.to_string())
            .or_else(|| info.payload().downcast_ref::<String>().cloned())
            .unwrap_or_else(|| i18n::t("<非字符串 panic>", "<non-string panic>").into());
        eprintln!("panic at {location}: {payload}");
        diagnostics::error("panic", &format!("{location} {payload}"));
        platform::error_message_box(
            i18n::t("Raptim 运行中断", "Raptim stopped unexpectedly"),
            &format!("{payload}{}", error_log_detail()),
        );
    }));

    let Some(mut instance) = platform::Instance::acquire(&data_dir).map_err(Error::Invalid)? else {
        return Ok(());
    };

    let mut store = Store::open(&data_dir.join("raptim.db"))?;
    store.ensure_categories()?;
    let initial = store.take_initial_state()?;
    let mut settings = initial.settings.clone();
    paths::resolve_protected_apps(&mut settings, &data_dir);
    windowing::set_ui_scale_percent(settings.ui_scale_percent);
    i18n::apply_language_mode(settings.language);
    diagnostics::set_protection_log(settings.protection_log);
    let saved_window = store.window_state()?;

    let mut policy = DisplayPolicy::default();
    let mut protection_cache = ProtectionCache::default();
    if silent_startup {
        let signals = platform::collect_signals(&settings, &mut protection_cache);
        policy.update(decide(signals), Instant::now(), signals.hold_release());
    }
    let native_epoch = Arc::new(AtomicU64::new(policy.ticket()));

    let (events_tx, events_rx) = mpsc::channel();
    let events = EventSink::new(events_tx);
    let scheduler = Scheduler::new();

    let epoch = Arc::clone(&native_epoch);
    let notify_sink = events.clone();
    let notify: platform::Notify = Arc::new(move |signal| {
        let ticket = epoch.load(Ordering::SeqCst);
        notify_sink.send(AppEvent::Native(signal, ticket));
    });

    // On `--silent`, create the tray host (and native hooks) BEFORE entering the event loop so
    // `Raptim.TrayHost` is live immediately even while `WINDOW_MAIN` stays lazily unopened.
    // On visible startup, defer `Tray::new()` (whose `Shell_NotifyIconW(NIM_ADD)` IPC takes
    // ~12–15 ms) and hooks until right after `WINDOW_MAIN` is mapped and painted.
    let (hotkey, mouse_hook, foreground, frame_clock, edge_watcher, tray, native_notify) =
        if silent_startup {
            let hotkey = platform::Hotkey::new(
                Arc::clone(&notify),
                settings.hotkey_enabled && policy.hotkey_enabled(),
                &settings.hotkey,
            )
            .map_err(Error::Invalid)?;

            let mut mouse_hook = platform::MouseHook::new(Arc::clone(&notify));
            mouse_hook.configure(MouseHookConfig {
                middle_click: settings.middle_click_summon && policy.hotkey_enabled(),
                middle_long_press: settings.middle_click_long_press,
                middle_desktop_taskbar_only: settings.middle_click_scope
                    == Settings::MIDDLE_CLICK_SCOPE_DESKTOP_TASKBAR,
                double_click_desktop: settings.double_click_desktop_summon
                    && policy.hotkey_enabled(),
                double_click_taskbar: settings.double_click_taskbar_summon
                    && policy.hotkey_enabled(),
            });

            instance.listen(Arc::clone(&notify));
            let foreground =
                platform::ForegroundWatch::new(Arc::clone(&notify)).map_err(Error::Invalid)?;
            let frame_clock =
                platform::FrameClock::new(Arc::clone(&notify)).map_err(Error::Invalid)?;
            let edge_watcher = platform::EdgeWatcher::new(Arc::clone(&notify));
            let tray = platform::Tray::new(notify).map_err(Error::Invalid)?;
            (
                Some(hotkey),
                Some(mouse_hook),
                Some(foreground),
                Some(frame_clock),
                Some(edge_watcher),
                Some(tray),
                None,
            )
        } else {
            (None, None, None, None, None, None, Some(notify))
        };

    let startup_error: Arc<Mutex<Option<String>>> = Arc::new(Mutex::new(None));
    let pending_update: Arc<Mutex<Option<platform::StagedUpdate>>> = Arc::new(Mutex::new(None));
    let icon_sink = events.clone();
    let initial_dock = saved_window.edge.and_then(Edge::from_id);
    let initial_zoom =
        shell::window_zoom_for(1.0, settings.ui_scale_percent, None, ScaleMode::Full);
    let initial_settings_zoom =
        shell::window_zoom_for(1.0, settings.ui_scale_percent, None, ScaleMode::Damped);

    let bg_options = shell::background_options(
        settings.theme_mode,
        settings.ui_scale_percent,
        i18n::is_en(),
    );

    let mut cpui_app = CpuiApp {
        bootstrapped: false,
        main_opened: false,
        quitting: false,
        events,
        events_rx,
        scheduler: Some(scheduler),
        store,
        data_dir,
        initial: Some(initial),
        data_epoch: 0,
        data_epoch_atomic: Arc::new(AtomicU64::new(0)),
        collections: Vec::new(),
        entries: Vec::new(),
        settings,
        group: saved_window.group,
        collection: saved_window.category,
        recent: Vec::new(),
        browsing: Browsing {
            collapsed: saved_window.collapsed.clone(),
            ..Default::default()
        },
        search_index: Default::default(),
        search_dirty: true,
        search_results: Vec::new(),
        icon_store: IconStore::new(move || {
            icon_sink.send(AppEvent::IconsDecoded);
        }),
        icon_index: HashMap::new(),
        category_entries: HashMap::new(),
        has_icon: HashSet::new(),
        icon_revs: HashMap::new(),
        icon_rev_counter: 1,
        visible_icons: HashSet::new(),
        collection_names: HashMap::new(),
        #[cfg(test)]
        test_desktop: None,
        policy,
        protection_cache,
        native_epoch,
        native_notify,
        startup_error: Arc::clone(&startup_error),
        hotkey,
        mouse_hook,
        _foreground: foreground,
        frame_clock,
        edge_watcher,
        tray,
        _instance: Some(instance),
        external_drop: None,
        editor_drop: None,
        last_evaluated: Instant::now(),
        notices: Default::default(),
        silent_startup,
        position_restored: false,
        main_hwnd_initialized: false,
        settings_window: ChildWindowSlot::settings(initial_settings_zoom),
        editor_window: ChildWindowSlot::editor(initial_zoom),
        main_base_logical: saved_window
            .valid_geometry()
            .then_some((saved_window.width, saved_window.height)),
        saved_window,
        window_candidate: None,
        main_effective_scale: initial_zoom,
        main_target_zoom: initial_zoom,
        theme_sync_dirty: false,
        locale_sync_dirty: false,
        redraw_needed: true,
        applied_dark_mode: [None; 3],
        main_occluded_applied: false,
        pending_main_occluded: None,
        phase: MainWindowPhase::hidden(initial_dock),
        drag: DragState::Idle,
        was_sizing: false,
        resize_grace_until: None,
        dock_overhang: None,
        restore_dock_after_launch: None,
        summon_return_anchor: None,
        dock_had_focus: false,
        edge_progress: 0.0,
        edge_motion: None,
        pending_edge_reveal: false,
        pending_edge_reveal_animated: false,
        pending_main_paint_now: false,
        edge_watch_gen: 0,
        focus_hide: Default::default(),
        edge_hold: Default::default(),
        edge_since: Instant::now(),
        edge_leave_since: None,
        file_dialog_active: false,
        pending_file_dialog: false,
        pending_files: Vec::new(),
        last_drop: Instant::now(),
        importing: false,
        pending_import: None,
        pending_update: Arc::clone(&pending_update),
        updated_from_version,
        restore_generation: 0,
        import_task_seq: 0,
        import_apply_inflight: false,
        library_mutation_seq: 0,
        import_apply_start_seq: 0,
        linked_sync_inflight: HashSet::new(),
        linked_sync_last: HashMap::new(),
        linked_sync_gen: HashMap::new(),
        linked_sync_seq: 0,
        deferred_control: Vec::new(),
        next_turn_events: Vec::new(),
        pending_main_ready: Vec::new(),
        main_view: Default::default(),
        editor_state: Default::default(),
        settings_state: Default::default(),
        tools_state: Default::default(),
    };
    cpui_app.refresh()?;

    cpui::run_in_background(bg_options, cpui_app)?;
    if let Some(err) = startup_error.lock().unwrap().take() {
        return Err(Error::Invalid(err).into());
    }
    if let Some(staged) = pending_update.lock().unwrap().take()
        && let Err(err) = platform::apply_staged_update_and_relaunch(&staged, &relaunch)
    {
        diagnostics::error("update", &err);
        platform::error_message_box(i18n::t("Raptim 更新失败", "Raptim update failed"), &err);
        platform::relaunch_current_exe(&staged.exe_path, &relaunch);
    }
    Ok(())
}

/// Top-level launcher entry point invoked by `main.rs`, reporting fatal startup errors via a
/// native Windows message box.
pub fn run() {
    if let Err(error) = try_run() {
        eprintln!("Raptim: {error}");
        let message = error.to_string();
        let permission_hint = if is_permission_error(&message) {
            i18n::t(
                "\n\n提示：当前数据目录可能只读或缺少写入权限，可通过 `--data-dir <可写目录>` 指定数据位置，或将程序放到用户有写入权限的文件夹。",
                "\n\nTip: The data folder may be read-only or lack write permissions. Pass `--data-dir <writable-dir>` or move Raptim to a writable folder.",
            )
        } else {
            ""
        };
        platform::error_message_box(
            i18n::t("Raptim 无法启动", "Raptim could not start"),
            &format!("{message}{}{permission_hint}", error_log_detail()),
        );
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn os_args(items: &[&str]) -> Vec<OsString> {
        items.iter().map(OsString::from).collect()
    }

    #[test]
    fn cli_parser_matches_v023_contract() {
        let empty = parse_cli_args(os_args(&[])).unwrap();
        assert_eq!(
            empty,
            CliArgs {
                data_dir: None,
                portable: false,
                silent: false,
                self_check: false,
                wait_pid: None,
                cleanup_old: None,
                updated_from: None,
            }
        );

        let portable = parse_cli_args(os_args(&["--portable", "--silent"])).unwrap();
        assert!(portable.portable);
        assert!(portable.silent);
        assert!(portable.data_dir.is_none());

        let custom = parse_cli_args(os_args(&["--data-dir", r"C:\Temp\demo", "--silent"])).unwrap();
        assert_eq!(custom.data_dir, Some(PathBuf::from(r"C:\Temp\demo")));
        assert!(custom.silent);
        assert!(!custom.portable);

        let handoff = parse_cli_args(os_args(&[
            "--self-check",
            "--wait-pid",
            "4321",
            "--cleanup-old",
            "raptim.exe.old.4321",
            "--updated-from",
            "0.3.4",
        ]))
        .unwrap();
        assert!(handoff.self_check);
        assert_eq!(handoff.wait_pid, Some(4321));
        assert_eq!(handoff.cleanup_old.as_deref(), Some("raptim.exe.old.4321"));
        assert_eq!(handoff.updated_from.as_deref(), Some("0.3.4"));

        // Mutual exclusion & validation
        assert!(parse_cli_args(os_args(&["--portable", "--data-dir", r"C:\Temp"])).is_err());
        assert!(parse_cli_args(os_args(&["--data-dir"])).is_err());
        assert!(parse_cli_args(os_args(&["--wait-pid", "0"])).is_err());
        assert!(parse_cli_args(os_args(&["--wait-pid", "not-a-pid"])).is_err());
        assert!(parse_cli_args(os_args(&["--cleanup-old"])).is_err());
        assert!(parse_cli_args(os_args(&["--updated-from"])).is_err());
        assert!(parse_cli_args(os_args(&["--unknown-flag"])).is_err());
    }

    #[test]
    fn permission_error_detector_matches_zh_and_en() {
        assert!(is_permission_error("attempt to write a readonly database"));
        assert!(is_permission_error("拒绝访问"));
        assert!(!is_permission_error("invalid input"));
    }

    #[test]
    fn store_bootstrap_in_tempdir_opens_and_reads_initial_state() {
        let dir = tempfile::tempdir().unwrap();
        let db = dir.path().join("raptim.db");
        let mut store = Store::open(&db).unwrap();
        store.ensure_categories().unwrap();
        let initial = store.take_initial_state().unwrap();
        assert!(!initial.collections.is_empty());
        assert_eq!(initial.settings.ui_scale_percent, 100);
    }

    #[test]
    fn offscreen_render_rgb_produces_non_empty_pixels() {
        let palette = theme::FluentPalette::for_mode(false, 1.0);
        let (w, h, rgb) = offscreen::render_rgb(200.0, 120.0, 1.0, false, true, move |ui| {
            ui_helpers::section_card(
                ui,
                &palette,
                "Preview",
                Some("v0.2.3"),
                8.0,
                4.0,
                &mut |ui| {
                    ui_helpers::text_styled(ui, "Raptim CPUI", 13.0, true, palette.foreground);
                },
            );
        })
        .expect("offscreen render");
        assert_eq!((w, h), (200, 120));
        assert_eq!(rgb.len(), 200 * 120 * 3);
    }

    #[test]
    fn close_requested_guards_file_dialogs_dirty_editor_and_routes_child_closes() {
        let mut app = CpuiApp::new_headless_for_preview(PathBuf::from(r"C:\Temp"), false, true)
            .expect("headless app");

        // MainWindow routes OS close to HideToTray without closing the window.
        assert!(!app.close_requested(WINDOW_MAIN));
        assert!(matches!(app.events_rx.try_recv(), Ok(AppEvent::HideToTray)));

        // SettingsWindow rejects close while a native file dialog (`run_file_dialog`) is open.
        app.settings_state.open = true;
        app.file_dialog_active = true;
        assert!(!app.close_requested(window_settings()));
        assert!(app.events_rx.try_recv().is_err());
        assert!(!app.main_view.status.is_empty());

        // SettingsWindow routes clean close through `UiCommand::CloseSettings`.
        app.file_dialog_active = false;
        assert!(!app.close_requested(window_settings()));
        assert!(matches!(
            app.events_rx.try_recv(),
            Ok(AppEvent::UiCommand(UiCommand::CloseSettings))
        ));

        // EditorWindow rejects close while a file dialog is open.
        app.editor_state.open = true;
        app.file_dialog_active = true;
        assert!(!app.close_requested(window_editor()));
        assert!(app.events_rx.try_recv().is_err());

        // EditorWindow with unsaved edits raises `discard_confirm` instead of closing.
        app.file_dialog_active = false;
        app.editor_state.dirty = true;
        app.editor_state.discard_confirm = false;
        assert!(!app.close_requested(window_editor()));
        assert!(app.editor_state.discard_confirm);
        assert!(app.events_rx.try_recv().is_err());

        // Clean EditorWindow routes through `UiCommand::CloseEditor`.
        app.editor_state.dirty = false;
        app.editor_state.discard_confirm = false;
        assert!(!app.close_requested(window_editor()));
        assert!(matches!(
            app.events_rx.try_recv(),
            Ok(AppEvent::UiCommand(UiCommand::CloseEditor))
        ));
    }
}
