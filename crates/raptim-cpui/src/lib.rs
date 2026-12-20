//! Raptim CPUI desktop frontend library entry and offscreen preview hooks.

mod dock_loop;
pub mod icons;
pub mod shell;
pub mod state;
pub mod theme;
pub mod ui_helpers;
pub mod views;

pub use cpui;
pub use raptim_core;

use crate::icons::IconStore;
use crate::shell::{WINDOW_MAIN, window_editor, window_settings};
use crate::state::{
    AppEvent, CpuiApp, EDITOR_DEFAULT_LOGICAL, EventSink, SETTINGS_DEFAULT_LOGICAL, Scheduler,
};
use cpui::{App, AppControl, Ui, Window};
use raptim_core::{
    diagnostics,
    docking::Edge,
    i18n,
    model::{Error, Settings},
    paths,
    platform::{self, HookConfig, ProtectionCache},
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
        Arc,
        atomic::{AtomicU64, Ordering},
        mpsc,
    },
    time::Instant,
};

/// Offscreen headless rendering helpers for `examples/ui_preview` and headless UI tests.
///
/// Renders CPUI views directly in memory with Raptim's Fluent light/dark themes and font stack
/// without creating any Win32 HWND or stealing focus.
pub mod offscreen {
    use crate::theme;
    use cpui::{App, Context, Locale, Offscreen, Theme, Ui};

    struct ClosureApp<F>(F);

    impl<F: FnMut(&mut Ui<'_>) + 'static> App for ClosureApp<F> {
        fn ui(&mut self, ui: &mut Ui<'_>) {
            (self.0)(ui);
        }
    }

    /// Creates a `cpui::Context` configured with Raptim's Fluent theme (with motion disabled for
    /// deterministic snapshots) and locale.
    pub fn context(dark: bool, en: bool) -> Context {
        let (light, dark_theme) = theme::themes();
        let mut t: Theme = if dark { dark_theme } else { light };
        t.motion = 0.0;
        let mut ctx = Context::new(t);
        ctx.set_locale(if en { Locale::en() } else { Locale::zh_cn() });
        ctx
    }

    /// Renders an offscreen `Offscreen` surface with Raptim's Fluent font stack for two settle
    /// frames and returns `(width_px, height_px, pixels_argb)` (`0xAARRGGBB` per pixel).
    pub fn render_argb(
        width: f32,
        height: f32,
        scale: f32,
        dark: bool,
        en: bool,
        draw: impl FnMut(&mut Ui<'_>) + 'static,
    ) -> Result<(u32, u32, Vec<u8>), cpui::Error> {
        let fonts = theme::font_set(en);
        let mut target = Offscreen::with_fonts(width, height, scale, &fonts)?;
        let mut ctx = context(dark, en);
        let mut app = ClosureApp(draw);
        ctx.frame(&mut target, &mut app);
        target.invalidate();
        ctx.frame(&mut target, &mut app);
        let snap = target.snapshot();
        let mut rgba = Vec::with_capacity(snap.pixels.len() * 4);
        for &px in &snap.pixels {
            rgba.push(((px >> 16) & 0xff) as u8);
            rgba.push(((px >> 8) & 0xff) as u8);
            rgba.push((px & 0xff) as u8);
            rgba.push(((px >> 24) & 0xff) as u8);
        }
        Ok((snap.width, snap.height, rgba))
    }

    /// Renders `draw` offscreen for two settle frames and returns `(width_px, height_px, rgb8)`.
    pub fn render_rgb(
        width: f32,
        height: f32,
        scale: f32,
        dark: bool,
        en: bool,
        draw: impl FnMut(&mut Ui<'_>) + 'static,
    ) -> Result<(u32, u32, Vec<u8>), cpui::Error> {
        let fonts = theme::font_set(en);
        let mut target = Offscreen::with_fonts(width, height, scale, &fonts)?;
        let mut ctx = context(dark, en);
        let mut app = ClosureApp(draw);
        ctx.frame(&mut target, &mut app);
        target.invalidate();
        ctx.frame(&mut target, &mut app);
        let snap = target.snapshot();
        let mut rgb = Vec::with_capacity(snap.pixels.len() * 3);
        for &px in &snap.pixels {
            rgb.push(((px >> 16) & 0xff) as u8);
            rgb.push(((px >> 8) & 0xff) as u8);
            rgb.push((px & 0xff) as u8);
        }
        Ok((snap.width, snap.height, rgb))
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
struct CliArgs {
    data_dir: Option<PathBuf>,
    portable: bool,
    silent: bool,
}

fn parse_cli_args<I>(args: I) -> std::result::Result<CliArgs, String>
where
    I: IntoIterator<Item = OsString>,
{
    let mut data_dir = None;
    let mut portable = false;
    let mut silent = false;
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

    fn close_requested(&mut self, window: Window) -> bool {
        if window == WINDOW_MAIN {
            // Closing MainWindow hides to tray (preserving docked anchor) instead of quitting.
            self.events.send(AppEvent::HideToTray);
            return false;
        }
        if window == window_settings() {
            if matches!(
                self.file_dialog_kind,
                Some(
                    state::DialogKind::ProtectedApp
                        | state::DialogKind::BackupDatabase
                        | state::DialogKind::RestoreBackup
                )
            ) {
                self.status(i18n::t(
                    "请先关闭文件选择窗口",
                    "Please close the file dialog first",
                ));
                return false;
            }
            self.settings_state.open = false;
            self.settings_state.recording_hotkey = false;
            self.settings_state.recording_pin_shortcut = false;
            self.settings_state.restore_confirm = false;
            self.settings_state.legal_open = false;
            self.settings_hwnd_initialized = false;
            self.pending_import = None;
            return true;
        }
        if window == window_editor() {
            self.editor_state.open = false;
            self.editor_state.dirty = false;
            self.editor_state.discard_confirm = false;
            self.editor_hwnd_initialized = false;
            return true;
        }
        true
    }
}

/// Starts Raptim using command-line arguments, returning any fatal startup error.
pub fn try_run() -> std::result::Result<(), Box<dyn std::error::Error>> {
    i18n::apply_language_mode(i18n::LANGUAGE_SYSTEM);
    let cli = parse_cli_args(std::env::args_os().skip(1))?;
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
    run_at_with_mode(data_dir, cli.silent)
}

/// Starts Raptim at a specific data directory and startup visibility mode.
pub fn run_at_with_mode(
    data_dir: PathBuf,
    silent_startup: bool,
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
    let signals = platform::collect_signals(&settings, &mut ProtectionCache::default());
    policy.update(decide(signals), Instant::now(), signals.hold_release());
    let native_epoch = Arc::new(AtomicU64::new(policy.ticket()));

    let (events_tx, events_rx) = mpsc::channel();
    let events = EventSink::new(events_tx);
    let scheduler = Scheduler::new(events.clone()).map_err(Error::Invalid)?;

    let epoch = Arc::clone(&native_epoch);
    let notify_sink = events.clone();
    let notify: platform::Notify = Arc::new(move |signal| {
        let ticket = epoch.load(Ordering::SeqCst);
        notify_sink.send(AppEvent::Native(signal, ticket));
    });

    let hotkey = platform::Hotkey::new(
        Arc::clone(&notify),
        settings.hotkey_enabled && policy.hotkey_enabled(),
        &settings.hotkey,
    )
    .map_err(Error::Invalid)?;

    let mut mouse_hook = platform::MouseHook::new(Arc::clone(&notify));
    mouse_hook.configure(HookConfig {
        enabled: settings.middle_click_summon && policy.hotkey_enabled(),
        long_press: settings.middle_click_long_press,
        desktop_taskbar_only: settings.middle_click_scope
            == Settings::MIDDLE_CLICK_SCOPE_DESKTOP_TASKBAR,
    });

    instance.listen(Arc::clone(&notify));
    let foreground = platform::ForegroundWatch::new(Arc::clone(&notify)).map_err(Error::Invalid)?;
    let frame_clock = platform::FrameClock::new(Arc::clone(&notify)).map_err(Error::Invalid)?;
    let tray = platform::Tray::new(notify).map_err(Error::Invalid)?;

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
        scheduler,
        store,
        data_dir,
        initial: Some(initial),
        data_epoch: 0,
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
        has_icon: HashSet::new(),
        icon_revs: HashMap::new(),
        icon_rev_counter: 1,
        visible_icons: HashSet::new(),
        collection_names: HashMap::new(),
        policy,
        protection_cache: ProtectionCache::default(),
        native_epoch,
        hotkey,
        mouse_hook,
        _foreground: foreground,
        frame_clock,
        tray,
        _instance: instance,
        external_drop: None,
        last_evaluated: Instant::now(),
        notices: Default::default(),
        silent_startup,
        position_restored: false,
        main_hwnd_initialized: false,
        settings_hwnd_initialized: false,
        editor_hwnd_initialized: false,
        main_base_logical: saved_window
            .valid_geometry()
            .then_some((saved_window.width, saved_window.height)),
        settings_base_logical: SETTINGS_DEFAULT_LOGICAL,
        editor_base_logical: EDITOR_DEFAULT_LOGICAL,
        saved_window,
        window_candidate: None,
        main_effective_scale: initial_zoom,
        main_target_zoom: initial_zoom,
        settings_target_zoom: initial_settings_zoom,
        theme_sync_dirty: false,
        locale_sync_dirty: false,
        phase: MainWindowPhase::hidden(initial_dock),
        drag: DragState::Idle,
        was_sizing: false,
        resize_grace_until: None,
        dock_overhang: None,
        restore_dock_after_launch: None,
        collapsed_far: false,
        dock_had_focus: false,
        edge_progress: 0.0,
        edge_motion: None,
        focus_hide: Default::default(),
        edge_hold: Default::default(),
        edge_since: Instant::now(),
        file_dialog_kind: None,
        custom_file_dialog_open: false,
        dialog_collection: 0,
        pending_files: Vec::new(),
        last_drop: Instant::now(),
        importing: false,
        pending_import: None,
        restore_generation: 0,
        linked_sync_inflight: HashSet::new(),
        linked_sync_last: HashMap::new(),
        linked_sync_gen: HashMap::new(),
        linked_sync_seq: 0,
        deferred_control: Vec::new(),
        main_view: Default::default(),
        editor_state: Default::default(),
        settings_state: Default::default(),
        tools_state: Default::default(),
    };
    cpui_app.refresh()?;

    cpui::run_in_background(bg_options, cpui_app)?;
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

        // Mutual exclusion & validation
        assert!(parse_cli_args(os_args(&["--portable", "--data-dir", r"C:\Temp"])).is_err());
        assert!(parse_cli_args(os_args(&["--data-dir"])).is_err());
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
}
