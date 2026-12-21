//! Offscreen headless rendering and preview `CpuiApp` construction for `examples/ui_preview`
//! and headless UI tests.
//!
//! Renders the real Raptim CPUI views (`main_view`, `editor_view`, `settings_view`, `tools_view`)
//! directly in memory using `cpui::Offscreen` and Raptim's Fluent light/dark themes and font stack
//! without creating any Win32 HWND, tray icon, global hotkey, mouse hook, foreground watcher,
//! mutex instance, scheduler thread, or network call.

use crate::icons::IconStore;
use crate::state::{
    CpuiApp, EDITOR_DEFAULT_LOGICAL, EventSink, IMPORT_DEFAULT_LOGICAL, SETTINGS_DEFAULT_LOGICAL,
};
use crate::theme;
use cpui::{App, Context, Locale, Offscreen, Theme, Ui};
use raptim_core::{
    icons::IconKey,
    model::Settings,
    platform::ProtectionCache,
    policy::DisplayPolicy,
    session::{Browsing, DragState, MainWindowPhase, WindowState},
    storage::Store,
};
use std::{
    collections::{HashMap, HashSet},
    path::{Path, PathBuf},
    sync::{Arc, Mutex, atomic::AtomicU64, mpsc},
    time::Instant,
};

struct ClosureApp<F>(F);

impl<F: FnMut(&mut Ui<'_>) + 'static> App for ClosureApp<F> {
    fn ui(&mut self, ui: &mut Ui<'_>) {
        (self.0)(ui);
    }
}

struct PreviewApp<F> {
    app: CpuiApp,
    draw: F,
}

impl<F: FnMut(&mut CpuiApp, &mut Ui<'_>) + 'static> App for PreviewApp<F> {
    fn ui(&mut self, ui: &mut Ui<'_>) {
        (self.draw)(&mut self.app, ui);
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
/// frames and returns `(width_px, height_px, pixels_rgba)`.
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

/// Renders a real headless [`CpuiApp`] view offscreen for two settle frames and returns
/// `(width_px, height_px, rgb8)`.
pub fn render_app_rgb(
    app: CpuiApp,
    width: f32,
    height: f32,
    scale: f32,
    dark: bool,
    en: bool,
    draw: impl FnMut(&mut CpuiApp, &mut Ui<'_>) + 'static,
) -> Result<(u32, u32, Vec<u8>), cpui::Error> {
    let fonts = theme::font_set(en);
    let mut target = Offscreen::with_fonts(width, height, scale, &fonts)?;
    let mut ctx = context(dark, en);
    let mut preview = PreviewApp { app, draw };
    ctx.frame(&mut target, &mut preview);
    target.invalidate();
    ctx.frame(&mut target, &mut preview);
    let snap = target.snapshot();
    let mut rgb = Vec::with_capacity(snap.pixels.len() * 3);
    for &px in &snap.pixels {
        rgb.push(((px >> 16) & 0xff) as u8);
        rgb.push(((px >> 8) & 0xff) as u8);
        rgb.push((px & 0xff) as u8);
    }
    Ok((snap.width, snap.height, rgb))
}

impl CpuiApp {
    /// Constructs a completely headless [`CpuiApp`] backed by an in-memory SQLite [`Store`] with
    /// all live Windows platform hooks disabled (zero tray icon, zero global hotkeys, zero mouse
    /// hook, zero Win32 foreground watcher, zero frame clock, zero scheduler thread, zero mutex
    /// instance, zero live HWNDs, and zero network calls).
    #[inline(never)]
    pub fn new_headless_for_preview(
        data_dir: PathBuf,
        dark: bool,
        en: bool,
    ) -> Result<Self, String> {
        let store = Store::open(Path::new(":memory:")).map_err(|e| e.to_string())?;
        let (events_tx, events_rx) = mpsc::channel();
        let events = EventSink::new(events_tx);

        let settings = Settings {
            theme_mode: if dark { 2 } else { 1 },
            language: if en { 2 } else { 1 },
            ..Settings::default()
        };

        let mut app = Self {
            bootstrapped: true,
            main_opened: false,
            quitting: false,
            events,
            events_rx,
            scheduler: None,
            store,
            data_dir,
            initial: None,
            data_epoch: 1,
            collections: Vec::new(),
            entries: Vec::new(),
            settings,
            group: 0,
            collection: 0,
            recent: Vec::new(),
            browsing: Browsing::default(),
            search_index: Default::default(),
            search_dirty: false,
            search_results: Vec::new(),
            icon_store: IconStore::new(|| {}),
            icon_index: HashMap::new(),
            has_icon: HashSet::new(),
            icon_revs: HashMap::new(),
            icon_rev_counter: 1,
            visible_icons: HashSet::new(),
            collection_names: HashMap::new(),
            policy: DisplayPolicy::default(),
            protection_cache: ProtectionCache::default(),
            native_epoch: Arc::new(AtomicU64::new(0)),
            native_notify: None,
            startup_error: Arc::new(Mutex::new(None)),
            hotkey: None,
            mouse_hook: None,
            _foreground: None,
            frame_clock: None,
            tray: None,
            _instance: None,
            external_drop: None,
            editor_drop: None,
            last_evaluated: Instant::now(),
            notices: Default::default(),
            silent_startup: true,
            position_restored: true,
            main_hwnd_initialized: false,
            settings_hwnd_initialized: false,
            editor_hwnd_initialized: false,
            import_hwnd_initialized: false,
            settings_open_pending: false,
            editor_open_pending: false,
            import_open_pending: false,
            saved_window: WindowState::default(),
            window_candidate: None,
            main_base_logical: None,
            settings_base_logical: SETTINGS_DEFAULT_LOGICAL,
            editor_base_logical: EDITOR_DEFAULT_LOGICAL,
            import_base_logical: IMPORT_DEFAULT_LOGICAL,
            main_effective_scale: 1.0,
            main_target_zoom: 1.0,
            settings_target_zoom: 1.0,
            import_target_zoom: 1.0,
            theme_sync_dirty: false,
            locale_sync_dirty: false,
            phase: MainWindowPhase::hidden(None),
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
            pending_file_dialog: false,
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
            next_turn_events: Vec::new(),
            pending_main_ready: Vec::new(),
            main_view: Default::default(),
            editor_state: Default::default(),
            settings_state: Default::default(),
            tools_state: Default::default(),
            import_state: Default::default(),
            pending_toast: None,
            icon_task_total: 0,
            icon_task_done: 0,
            import_task_seq: 0,
        };
        app.settings_state.set_preview_locale(en);
        Ok(app)
    }

    /// Rebuilds in-memory lookup maps (`icon_index`, `collection_names`, `search_index`) from
    /// `self.collections` and `self.entries` for headless offscreen preview rendering.
    #[inline(never)]
    pub fn sync_preview_indices(&mut self) {
        self.data_epoch = self.data_epoch.wrapping_add(1).max(1);
        self.icon_index = self
            .entries
            .iter()
            .enumerate()
            .map(|(index, e)| {
                (
                    e.id,
                    IconKey {
                        fingerprint: 0,
                        index,
                    },
                )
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
                let name = match c.parent_id.and_then(|pid| parents.get(&pid)) {
                    Some(parent) => format!("{parent} / {}", c.name),
                    None => c.name.clone(),
                };
                (c.id, name)
            })
            .collect();
        self.search_index.sync(&self.entries);
        self.search_dirty = false;
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::views::{editor_view, import_view, main_view, settings_view};
    use raptim_core::model::{Collection, Entry, Target};

    #[test]
    fn headless_preview_app_renders_real_main_editor_and_settings_views() {
        let mut app =
            CpuiApp::new_headless_for_preview(PathBuf::from(r"D:\Tools\Raptim"), false, true)
                .expect("headless preview app");
        assert!(app.scheduler.is_none());
        assert!(app.hotkey.is_none());
        assert!(app.mouse_hook.is_none());
        assert!(app.tray.is_none());
        app.collections = vec![
            Collection {
                id: 1,
                parent_id: None,
                name: "Common".into(),
                position: 0,
            },
            Collection {
                id: 11,
                parent_id: Some(1),
                name: "Daily Apps".into(),
                position: 0,
            },
        ];
        app.entries = vec![Entry {
            id: 1,
            collection_id: 11,
            name: "VS Code".into(),
            aliases: String::new(),
            notes: "Code editor".into(),
            target: Target::Program {
                path: r"C:\Program Files\Microsoft VS Code\Code.exe".into(),
                arguments: String::new(),
                working_dir: String::new(),
                elevated: false,
                show: Default::default(),
            },
            position: 0,
            icon: Vec::new(),
        }];
        app.group = 1;
        app.collection = 11;
        app.sync_preview_indices();

        let (mw, mh, mrgb) = render_app_rgb(app, 396.0, 540.0, 1.0, false, true, |app, ui| {
            main_view::render(app, ui);
        })
        .expect("render real main_view");
        assert_eq!((mw, mh), (396, 540));
        assert_eq!(mrgb.len(), 396 * 540 * 3);

        // Verify grid column calculation accounts for the 76px category rail vs waterfall mode.
        let mut col_app =
            CpuiApp::new_headless_for_preview(PathBuf::from(r"D:\Tools\Raptim"), false, true)
                .expect("headless col app");
        col_app.collections = vec![
            Collection {
                id: 1,
                parent_id: None,
                name: "Common".into(),
                position: 0,
            },
            Collection {
                id: 11,
                parent_id: Some(1),
                name: "Daily".into(),
                position: 0,
            },
        ];
        col_app.group = 1;
        col_app.collection = 11;
        col_app.sync_preview_indices();
        let fonts = theme::font_set(true);
        let mut target = Offscreen::with_fonts(396.0, 540.0, 1.0, &fonts).unwrap();
        let mut ctx = context(false, true);
        let mut preview = PreviewApp {
            app: col_app,
            draw: main_view::render,
        };
        ctx.frame(&mut target, &mut preview);
        target.invalidate();
        ctx.frame(&mut target, &mut preview);
        assert_eq!(preview.app.main_view.last_grid_columns, 4);
        preview.app.settings.hide_category_rail = true;
        target.invalidate();
        ctx.frame(&mut target, &mut preview);
        target.invalidate();
        ctx.frame(&mut target, &mut preview);
        assert_eq!(preview.app.main_view.last_grid_columns, 5);

        let mut ed_app =
            CpuiApp::new_headless_for_preview(PathBuf::from(r"D:\Tools\Raptim"), true, true)
                .expect("headless editor app");
        ed_app.editor_state.editing_id = 1;
        ed_app.editor_state.name = "VS Code".into();
        ed_app.editor_state.mark_preview_hydrated();
        let (ew, eh, ergb) = render_app_rgb(ed_app, 400.0, 448.0, 1.0, true, true, |app, ui| {
            editor_view::render(app, ui);
        })
        .expect("render real editor_view");
        assert_eq!((ew, eh), (400, 448));
        assert_eq!(ergb.len(), 400 * 448 * 3);

        let set_app =
            CpuiApp::new_headless_for_preview(PathBuf::from(r"D:\Tools\Raptim"), false, false)
                .expect("headless settings app");
        let (sw, sh, srgb) = render_app_rgb(set_app, 472.0, 492.0, 1.0, false, false, |app, ui| {
            settings_view::render(app, ui);
        })
        .expect("render real settings_view");
        assert_eq!((sw, sh), (472, 492));
        assert_eq!(srgb.len(), 472 * 492 * 3);

        let import_app =
            CpuiApp::new_headless_for_preview(PathBuf::from(r"D:\Tools\Raptim"), false, false)
                .expect("headless import app");
        let (iw, ih, irgb) =
            render_app_rgb(import_app, 472.0, 492.0, 1.0, false, false, |app, ui| {
                import_view::render(app, ui);
            })
            .expect("render real import_view");
        assert_eq!((iw, ih), (472, 492));
        assert_eq!(irgb.len(), 472 * 492 * 3);

        // A queued CPUI toast is declared by MainWindow and cleared after that frame.
        let mut toast_app =
            CpuiApp::new_headless_for_preview(PathBuf::from(r"D:\Tools\Raptim"), false, false)
                .expect("headless toast app");
        toast_app.collections = toast_app_collections();
        toast_app.group = 1;
        toast_app.collection = 2;
        toast_app.sync_preview_indices();
        toast_app.pending_toast = Some(crate::state::ToastNotice::success(
            "已导入 186 个项目",
            "已从 Rolan（Rolan.cfg）导入 186 项到 5 个分组",
        ));
        let (tw, th, trgb) =
            render_app_rgb(toast_app, 396.0, 540.0, 1.0, false, false, |app, ui| {
                main_view::render(app, ui);
            })
            .expect("render main_view with toast");
        assert_eq!((tw, th), (396, 540));
        assert_eq!(trgb.len(), 396 * 540 * 3);

        // The toast must actually paint: its frame differs from a toast-less frame.
        let mut plain_app =
            CpuiApp::new_headless_for_preview(PathBuf::from(r"D:\Tools\Raptim"), false, false)
                .expect("headless plain app");
        plain_app.collections = toast_app_collections();
        plain_app.group = 1;
        plain_app.collection = 2;
        plain_app.sync_preview_indices();
        let (_, _, plain) =
            render_app_rgb(plain_app, 396.0, 540.0, 1.0, false, false, |app, ui| {
                main_view::render(app, ui);
            })
            .expect("render plain main_view");
        assert_ne!(trgb, plain, "queued toast should change the rendered frame");

        // The circular background-task progress ring paints in the titlebar while icon work runs.
        let mut progress_app =
            CpuiApp::new_headless_for_preview(PathBuf::from(r"D:\Tools\Raptim"), false, false)
                .expect("headless progress app");
        progress_app.collections = toast_app_collections();
        progress_app.group = 1;
        progress_app.collection = 2;
        progress_app.sync_preview_indices();
        progress_app.icon_task_total = 12;
        progress_app.icon_task_done = 3;
        let (_, _, progress_rgb) =
            render_app_rgb(progress_app, 396.0, 540.0, 1.0, false, false, |app, ui| {
                main_view::render(app, ui);
            })
            .expect("render main_view with icon task progress");
        assert_ne!(
            progress_rgb, plain,
            "icon task progress ring should change the rendered frame"
        );
    }

    fn toast_app_collections() -> Vec<Collection> {
        vec![
            Collection {
                id: 1,
                parent_id: None,
                name: "常用".into(),
                position: 0,
            },
            Collection {
                id: 2,
                parent_id: Some(1),
                name: "默认分类".into(),
                position: 0,
            },
        ]
    }
}
