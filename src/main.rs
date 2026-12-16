#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]
use raptim::{
    AppOption, BrokenOption, DestinationNode, DiscoverOption, EditorWindow, GridRow, I18n, Item,
    MainWindow, NavItem, NoticeItem, Palette, PeIconOption, ScopeNode, SettingsWindow, Theme,
    WaterfallSection,
    launch::Failure,
    model::*,
    platform,
    policy::{DisplayPolicy, Protection, ShowSource, decide},
    storage::{InitialState, PreparedRestore, Store},
    windowing,
};
use slint::{ComponentHandle, Model, ModelRc, SharedString, VecModel};
use std::{
    cell::RefCell,
    collections::{HashMap, HashSet},
    path::PathBuf,
    rc::Rc,
    sync::{
        Arc,
        atomic::{AtomicU64, Ordering},
    },
    time::{Duration, Instant},
};

mod app_editor;
mod app_events;
mod app_input;
mod app_session;
mod app_settings;
mod app_tools;
mod ui_commands;

use app_editor::{EditorSession, open_editor};
use app_events::{AppEvent, DialogKind, EventSink};
use app_input::{bind_main_input, install_keys, install_settings_keys};
use app_tools::BrokenEntry;

#[derive(Clone, Copy)]
struct DraggedEntry(i64);
#[derive(Clone, Copy)]
struct DraggedCollection(i64);

fn dragged_id(data: &slint::DataTransfer) -> Option<i64> {
    data.user_data()?
        .downcast_ref::<DraggedEntry>()
        .map(|v| v.0)
}

/// Updates a `VecModel` in place so Slint repeaters preserve existing element instances
/// (keeping live drag-drop state and scroll offsets intact) instead of wiping and recreating them.
fn sync_vec_model<T: Clone + PartialEq + 'static>(model: &VecModel<T>, next: &[T]) {
    let old_len = model.row_count();
    let new_len = next.len();
    let shared = old_len.min(new_len);
    for (i, item) in next.iter().take(shared).enumerate() {
        if model.row_data(i).as_ref() != Some(item) {
            model.set_row_data(i, item.clone());
        }
    }
    if new_len > old_len {
        for item in &next[old_len..] {
            model.push(item.clone());
        }
    } else if old_len > new_len {
        for i in (new_len..old_len).rev() {
            model.remove(i);
        }
    }
}

struct App {
    events: EventSink,
    events_rx: std::sync::mpsc::Receiver<AppEvent>,
    editor_generation: u64,
    batch_expanded: std::collections::HashSet<i64>,
    editor_expanded: std::collections::HashSet<i64>,
    external_drop: Option<platform::drop_target::Registration>,
    main: MainWindow,
    weak_self: std::rc::Weak<RefCell<App>>,
    interaction_timer: slint::Timer,
    poll_timer: slint::Timer,
    eval_debounce_timer: slint::Timer,
    frame_clock: platform::FrameClock,
    position_restored: bool,
    store: Store,
    data_dir: PathBuf,
    collections: Vec<Collection>,
    entries: Vec<Entry>,
    settings: Settings,
    group: i64,
    collection: i64,
    policy: DisplayPolicy,
    protection_cache: platform::ProtectionCache,
    native_epoch: Arc<AtomicU64>,
    hotkey: platform::Hotkey,
    mouse_hook: platform::MouseHook,
    _foreground: platform::ForegroundWatch,
    tray: platform::Tray,
    last_evaluated: Instant,
    notices: std::cell::RefCell<raptim::session::NoticeQueue>,
    _instance: platform::Instance,
    initial: Option<InitialState>,
    data_epoch: u64,
    saved_window: raptim::session::WindowState,
    main_base_logical: Option<(f32, f32)>,
    settings_base_logical: (f32, f32),
    editor_base_logical: (f32, f32),
    window_candidate: Option<(raptim::session::WindowState, Instant)>,
    browsing: raptim::session::Browsing,
    editor: Option<EditorSession>,
    settings_ui: Option<SettingsWindow>,
    settings_open: bool,
    settings_page: i32,
    update_check_generation: u64,
    update_release_url: Option<String>,
    update_notice_timer: slint::Timer,
    installed_apps: Vec<(String, String)>,
    phase: raptim::session::MainWindowPhase,
    drag: raptim::session::DragState,
    was_sizing: bool,
    resize_grace_until: Option<Instant>,
    dock_overhang: Option<(raptim::docking::Edge, i32)>,
    restore_dock_after_launch: Option<raptim::docking::DockAnchor>,
    /// Set by `collapsed_probe` when the pointer is outside the approach margin, so the next
    /// interaction tick can run at half rate.
    collapsed_far: bool,
    /// Tracks whether the currently expanded docked window has held OS focus since expanding,
    /// so `hide_on_focus_loss` collapses immediately when focus leaves without fighting hover-open.
    dock_had_focus: bool,
    edge_progress: f32,
    edge_motion: Option<raptim::docking::Motion>,
    focus_hide: raptim::docking::FocusHide,
    edge_hold: raptim::docking::EdgeHold,
    edge_since: Instant,
    search_index: raptim::search::SearchIndex,
    search_dirty: bool,
    icon_cache: raptim::icons::Cache,
    icon_index: std::collections::HashMap<i64, raptim::icons::IconKey>,
    has_icon: HashSet<i64>,
    icon_revs: HashMap<i64, u64>,
    icon_rev_counter: u64,
    icon_rows_dirty: bool,
    visible_icons: std::collections::HashSet<(i64, u32)>,
    items_signature: Vec<ItemSignature>,
    results_signature: Vec<ItemSignature>,
    groups_model: Rc<VecModel<NavItem>>,
    categories_model: Rc<VecModel<NavItem>>,
    /// Row ids parallel to the `items` and `results` models, so the viewport sweep can read an id
    /// without cloning a whole row. Rebuilt exactly when the matching model is.
    grid_ids: Vec<i64>,
    section_counts: HashMap<i64, usize>,
    recent: Vec<i64>,
    drop_preview: Option<(i64, i64, bool)>,
    grid_layout: raptim::session::GridLayout,
    grid_row_window: (usize, usize),
    grid_linked_snapshot: Vec<LinkedFolder>,
    fold_anchor: Option<i64>,
    linked_sync_inflight: HashSet<i64>,
    linked_sync_last: HashMap<i64, Instant>,
    linked_sync_gen: HashMap<i64, u64>,
    linked_sync_seq: u64,
    pending_link_bind: Option<(i64, String)>,
    result_ids: Vec<i64>,
    icon_bands: Vec<(usize, usize)>,
    /// The on-screen collection's ids. `on_can_drop` fires on every mouse-move of a reorder drag.
    collection_ids: std::collections::HashSet<i64>,
    collection_names: std::collections::HashMap<i64, SharedString>,
    /// Search scope results keyed by (scope, group, collection); only `collections` can change it
    /// underneath, and that happens in `refresh`.
    eligible: Option<((i32, i64, i64), std::collections::HashSet<i64>)>,
    scope_selection: std::collections::HashSet<i64>,
    conversion_preview: Option<raptim::commands::ConversionPreview>,
    inline_id: i64,
    delete_destinations: Vec<i64>,
    delete_collection_id: i64,
    /// Entry the relocate panel is pointing at; 0 when nothing is armed. Kept on the Rust side
    /// so the panel's display properties stay strings and no id crosses the Slint int boundary.
    relocate_pending: i64,
    pending_action_entry: i64,
    pending_import: Option<PreparedRestore>,
    restore_generation: u64,
    quitting: bool,
    file_dialog_kind: Option<DialogKind>,
    dialog_collection: i64,
    pending_files: Vec<(PathBuf, i64)>,
    last_drop: Instant,
    importing: bool,
    icon_epoch: u64,
    icon_pending: bool,
    saving_editor: bool,
    silent_startup: bool,
    discovered_apps: Vec<platform::DiscoveredApp>,
    discovered_checked: Vec<bool>,
    discover_generation: u64,
    discover_collection: i64,
    broken_generation: u64,
    broken_items: Vec<BrokenEntry>,
}

fn strings(values: impl IntoIterator<Item = String>) -> ModelRc<SharedString> {
    Rc::new(VecModel::from(
        values
            .into_iter()
            .map(SharedString::from)
            .collect::<Vec<_>>(),
    ))
    .into()
}

/// Everything a row displays except the icon, which the icon cache owns separately.
type ItemSignature = (
    i32,
    bool,
    bool,
    SharedString,
    SharedString,
    SharedString,
    SharedString,
    i32,
);

fn item_signatures(items: &[Item]) -> Vec<ItemSignature> {
    items
        .iter()
        .map(|i| {
            (
                i.id,
                i.checked,
                i.linked,
                i.name.clone(),
                i.detail.clone(),
                i.tooltip_path.clone(),
                i.tooltip_notes.clone(),
                i.kind,
            )
        })
        .collect()
}

impl App {
    fn file_dialog_open(&self) -> bool {
        self.file_dialog_kind.is_some()
    }

    fn wants_topmost(&self) -> bool {
        !self.file_dialog_open()
            && self.policy.protection() == Protection::Normal
            && (self.saved_window.always_on_top || self.main.get_pinned())
    }

    fn child_topmost(&self) -> bool {
        !self.file_dialog_open()
            && (platform::is_topmost(self.main.window()) || self.wants_topmost())
    }

    fn apply_main_topmost(&self, enabled: bool) {
        let enabled = enabled && !self.file_dialog_open();
        platform::topmost(self.main.window(), enabled);
        self.sync_child_layering();
    }

    fn restore_topmost_after_dialog(&self) {
        if !self.main.window().is_visible() {
            return;
        }
        let want = self.edge_motion.is_some()
            || self.wants_topmost()
            || (self.policy.protection() == Protection::Normal && self.phase.is_collapsed());
        self.apply_main_topmost(want);
    }

    fn sync_child_layering(&self) {
        let main_topmost = !self.file_dialog_open() && platform::is_topmost(self.main.window());
        if let Some(ui) = self.settings_ui.as_ref()
            && ui.window().is_visible()
        {
            ui.set_topmost_window(main_topmost);
            platform::topmost(ui.window(), main_topmost);
            platform::set_owner(ui.window(), self.main.window());
        }
        if let Some(editor) = &self.editor
            && editor.window.window().is_visible()
        {
            editor.window.set_topmost_window(main_topmost);
            platform::topmost(editor.window.window(), main_topmost);
            platform::set_owner(editor.window.window(), self.main.window());
        }
    }

    fn show_child_window(
        &self,
        child: &slint::Window,
        scale: windowing::ChildScale,
    ) -> std::result::Result<(), slint::PlatformError> {
        let weak = self.weak_self.clone();
        let sink = self.events.clone();
        windowing::show_child_with(child, self.main.window(), scale, move || {
            if let Some(app) = weak.upgrade()
                && let Ok(s) = app.try_borrow()
            {
                s.sync_all_scale_themes();
                s.apply_theme();
            } else {
                sink.send(AppEvent::ScaleChanged);
                sink.send(AppEvent::ThemeChanged);
            }
        })
    }

    fn auto_hide_guard(&self) -> raptim::policy::AutoHideGuard {
        raptim::policy::AutoHideGuard {
            editor: self
                .editor
                .as_ref()
                .is_some_and(|e| e.window.window().is_visible()),
            settings: self
                .settings_ui
                .as_ref()
                .is_some_and(|ui| ui.window().is_visible()),
            name: self.main.get_inline_kind() != 0,
            file_dialog: self.file_dialog_open(),
            pinned: self.main.get_pinned(),
            modal: self.main.get_browser_blocked(),
            search_open: self.main.get_search_open(),
            batch_mode: self.main.get_batch_mode(),
            drop_hover: self.main.get_drop_hover() && !self.phase.is_collapsed(),
            dragging_or_sizing: self.drag.is_engaged() || platform::is_sizing(self.main.window()),
            popup: windowing::has_popup(self.main.window()),
        }
    }

    fn dock_overhang_for(&self, edge: raptim::docking::Edge) -> i32 {
        match self.dock_overhang {
            Some((applied, pad)) if applied == edge => pad,
            _ => 0,
        }
    }

    fn main_resize_mask(&self) -> u8 {
        raptim::docking::allowed_resize_edges(
            self.phase.dock_edge(),
            self.phase.is_collapsed(),
            self.edge_motion.is_some(),
        )
    }

    fn sync_main_resize_edges(&self) {
        platform::set_resize_edges(self.main.window(), self.main_resize_mask());
    }

    fn sync_dock_overhang(&mut self) {
        self.sync_dock_overhang_force(false);
    }

    fn sync_dock_overhang_force(&mut self, force: bool) {
        let scale = self.main.window().scale_factor().max(0.5);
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
                platform::outer_size_of(self.main.window())
                    .is_some_and(|(w, h)| w as i32 == expected.width && h as i32 == expected.height)
            }
            (None, _) => prev.is_none(),
            _ => false,
        };
        self.sync_main_resize_edges();
        if !force && wanted == prev && size_matches {
            return;
        }
        self.dock_overhang = wanted;
        let (pad_w, pad_h) = wanted.map_or((0, 0), |(edge, pad)| edge.pad_axes(pad as u32));
        let min_w = 320.0 + pad_w as f32 / scale;
        let min_h = 360.0 + pad_h as f32 / scale;
        let min_work = anchor
            .as_ref()
            .map(|a| a.work)
            .or_else(|| platform::geometry(self.main.window()).map(|(_, w)| w));
        let (min_px_w, min_px_h) =
            windowing::scaled_min_physical_size(min_w, min_h, scale, min_work);
        platform::set_min_physical_size(self.main.window(), min_px_w, min_px_h);
        self.main
            .set_dock_edge(wanted.map_or(-1, |(edge, _)| edge as i32));
        self.main
            .set_dock_overhang(wanted.map_or(0., |(_, pad)| pad as f32 / scale));
        self.sync_edge_ui();
        if let Some((edge, pad)) = wanted
            && let Some(a) = anchor.as_ref()
            && a.edge == edge
        {
            let hwnd = a.hwnd_rect(pad);
            if self.phase.is_collapsed() || self.edge_motion.is_some() {
                platform::set_size_no_activate(self.main.window(), hwnd.width, hwnd.height);
                windowing::sync_logical_size(
                    self.main.window(),
                    hwnd.width.max(1) as u32,
                    hwnd.height.max(1) as u32,
                    scale,
                );
            } else {
                platform::set_bounds(self.main.window(), hwnd);
                windowing::sync_logical_size(
                    self.main.window(),
                    hwnd.width.max(1) as u32,
                    hwnd.height.max(1) as u32,
                    scale,
                );
                platform::move_clipped(self.main.window(), (hwnd.x, hwnd.y), a.work);
            }
            windowing::invalidate(self.main.window());
        } else if let Some((old_edge, old_pad)) = prev
            && let Some((actual, work)) = platform::geometry(self.main.window())
        {
            let mut visible = raptim::docking::visible_rect_from_hwnd(old_edge, actual, old_pad);
            visible.x = visible
                .x
                .clamp(work.x, work.x + (work.width - visible.width).max(0));
            visible.y = visible
                .y
                .clamp(work.y, work.y + (work.height - visible.height).max(0));
            platform::set_bounds(self.main.window(), visible);
            windowing::sync_logical_size(
                self.main.window(),
                visible.width.max(1) as u32,
                visible.height.max(1) as u32,
                scale,
            );
            windowing::invalidate(self.main.window());
        }
    }

    fn edge_strip_px(&self) -> i32 {
        if self.settings.edge_strip_visible {
            self.settings.edge_strip_width_px as i32
        } else {
            0
        }
    }

    fn sync_edge_ui(&self) {
        let scale = self.main.window().scale_factor().max(0.5);
        self.main.set_edge_progress(self.edge_progress);
        self.main
            .set_edge_strip_size(self.edge_strip_px() as f32 / scale);
    }

    fn apply_theme(&self) {
        let mode = self.settings.theme_mode;
        let changed = platform::apply_window_theme(self.main.window(), mode, false);
        if let Some(ui) = self.settings_ui.as_ref() {
            platform::apply_window_theme(ui.window(), mode, changed);
        }
        if let Some(editor) = &self.editor {
            platform::apply_window_theme(editor.window.window(), mode, changed);
        }
    }

    fn apply_language(&mut self) {
        let en =
            raptim::i18n::apply_language_mode(self.settings.language) == raptim::i18n::Locale::EnUs;
        self.main.global::<I18n>().set_en(en);
        if let Some(ui) = self.settings_ui.as_ref() {
            ui.global::<I18n>().set_en(en);
            if ui.get_legal_open() && ui.get_legal_tab() == 1 {
                ui.set_notice_items(app_settings::notice_items());
            } else {
                ui.set_notice_items(ModelRc::default());
            }
        }
        if let Some(editor) = &self.editor {
            editor.window.global::<I18n>().set_en(en);
            editor
                .window
                .set_system_action_names(app_editor::system_action_labels());
        }
        self.render_items();
        if self.main.get_search_open() {
            self.render_search();
        }
        self.update_visible_icons();
        self.sync_main_settings();
        windowing::invalidate(self.main.window());
        if let Some(ui) = self.settings_ui.as_ref() {
            windowing::invalidate(ui.window());
        }
        if let Some(editor) = &self.editor {
            windowing::invalidate(editor.window.window());
        }
    }

    fn sync_theme_scale_for(window: &slint::Window, theme: &Theme<'_>, mode: windowing::ScaleMode) {
        let global_user_scale = f32::from(windowing::ui_scale_percent()) / 100.0;
        let window_scale = if platform::native_ready(window) {
            let os_sf = platform::os_scale_factor(window);
            let eff_sf = window.scale_factor().max(0.5);
            windowing::user_scale_ratio(eff_sf, os_sf)
        } else {
            windowing::scale_ratio_for_mode(global_user_scale, mode)
        };
        let transient_input = match mode {
            windowing::ScaleMode::Full => window_scale,
            windowing::ScaleMode::Damped => global_user_scale,
        };
        let popup_scale = windowing::dropdown_scale_ratio(transient_input);
        let tooltip_scale = windowing::menu_scale_ratio(transient_input);
        if (theme.get_ui_scale() - window_scale).abs() > 0.001
            || (theme.get_popup_scale() - popup_scale).abs() > 0.001
            || (theme.get_tooltip_scale() - tooltip_scale).abs() > 0.001
        {
            theme.set_ui_scale(window_scale);
            theme.set_popup_scale(popup_scale);
            theme.set_tooltip_scale(tooltip_scale);
            if window.is_visible() {
                windowing::invalidate(window);
            }
        }
    }

    fn sync_all_scale_themes(&self) {
        Self::sync_theme_scale_for(
            self.main.window(),
            &self.main.global::<Theme>(),
            windowing::ScaleMode::Full,
        );
        if let Some(ui) = self.settings_ui.as_ref() {
            Self::sync_theme_scale_for(
                ui.window(),
                &ui.global::<Theme>(),
                windowing::ScaleMode::Damped,
            );
        }
        if let Some(editor) = &self.editor {
            Self::sync_theme_scale_for(
                editor.window.window(),
                &editor.window.global::<Theme>(),
                windowing::ScaleMode::Full,
            );
        }
    }

    fn apply_ui_scale(&mut self) {
        windowing::set_ui_scale_percent(self.settings.ui_scale_percent);
        if std::env::var_os("SLINT_SCALE_FACTOR").is_none()
            && platform::native_ready(self.main.window())
            && let Some((actual_rect, live_work)) = self.main_geometry()
        {
            let old_sf = self.main.window().scale_factor().max(0.5);
            let anchor = self.phase.dock_anchor().cloned();
            let (work, os_sf) = anchor
                .as_ref()
                .map(|a| (a.work, a.os_scale))
                .unwrap_or_else(|| (live_work, platform::os_scale_factor(self.main.window())));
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
                (320.0, 360.0),
            );
            self.main_base_logical = Some(base);
            if (old_sf - new_sf).abs() > 0.001 {
                if let Some(old_anchor) = anchor {
                    windowing::close_popups(self.main.window());
                    self.main.window().dispatch_event(
                        slint::platform::WindowEvent::ScaleFactorChanged {
                            scale_factor: new_sf,
                        },
                    );
                    let (new_w, new_h) =
                        windowing::scaled_physical_size(base.0, base.1, new_sf, work);
                    let next_anchor = old_anchor.with_visible(
                        windowing::Rect {
                            x: old_anchor.visible.x,
                            y: old_anchor.visible.y,
                            width: new_w as i32,
                            height: new_h as i32,
                        },
                        work,
                        os_sf,
                        None,
                    );
                    let collapsed = self.phase.is_collapsed();
                    let waiting = self.phase.is_waiting_hover_after_protection();
                    self.phase.dock_at(next_anchor.clone(), collapsed, waiting);
                    self.sync_dock_overhang_force(true);
                    let pad = self.dock_overhang_for(next_anchor.edge);
                    let hwnd = next_anchor.hwnd_rect(pad);
                    let hwnd_w = hwnd.width.max(1) as u32;
                    let hwnd_h = hwnd.height.max(1) as u32;
                    self.main
                        .window()
                        .set_size(slint::PhysicalSize::new(hwnd_w, hwnd_h));
                    windowing::sync_logical_size(self.main.window(), hwnd_w, hwnd_h, new_sf);
                    if collapsed {
                        let pos = next_anchor.hidden_position(self.edge_strip_px(), pad);
                        platform::move_clipped(self.main.window(), pos, next_anchor.work);
                    } else {
                        platform::set_bounds(self.main.window(), hwnd);
                        platform::move_clipped(
                            self.main.window(),
                            (hwnd.x, hwnd.y),
                            next_anchor.work,
                        );
                    }
                    windowing::invalidate(self.main.window());
                } else {
                    windowing::apply_window_scale(
                        self.main.window(),
                        Some(base),
                        (320.0, 360.0),
                        true,
                    );
                    self.sync_edge_ui();
                }
                self.save_window(true);
            }
        }
        if let Some(ui) = self.settings_ui.as_ref()
            && platform::native_ready(ui.window())
        {
            if let Some((rect, work)) = platform::geometry(ui.window()) {
                let old_sf = ui.window().scale_factor().max(0.5);
                self.settings_base_logical = windowing::reconcile_base_logical(
                    Some(self.settings_base_logical),
                    rect,
                    work,
                    old_sf,
                    app_settings::SETTINGS_MIN_LOGICAL,
                );
            }
            windowing::apply_window_scale_with_mode(
                ui.window(),
                Some(self.settings_base_logical),
                app_settings::SETTINGS_MIN_LOGICAL,
                true,
                windowing::ScaleMode::Damped,
            );
        }
        if let Some(editor) = &self.editor
            && platform::native_ready(editor.window.window())
        {
            if let Some((rect, work)) = platform::geometry(editor.window.window()) {
                let old_sf = editor.window.window().scale_factor().max(0.5);
                self.editor_base_logical = windowing::reconcile_base_logical(
                    Some(self.editor_base_logical),
                    rect,
                    work,
                    old_sf,
                    app_editor::EDITOR_MIN_LOGICAL,
                );
            }
            windowing::apply_window_scale(
                editor.window.window(),
                Some(self.editor_base_logical),
                app_editor::EDITOR_MIN_LOGICAL,
                true,
            );
        }
        self.sync_all_scale_themes();
        self.update_visible_icons();
    }

    fn step_ui_scale(&mut self, delta: i32) {
        let next = step_ui_scale_percent(self.settings.ui_scale_percent, delta);
        let label = format!("{}{next}%", raptim::i18n::t("界面大小：", "UI size: "));
        if next == self.settings.ui_scale_percent {
            self.status(label);
            return;
        }
        let mut draft = self.settings.clone();
        draft.ui_scale_percent = next;
        match self.store.save_settings(&draft) {
            Ok(()) => {
                self.settings = draft;
                self.apply_ui_scale();
                self.sync_settings_ui();
                self.status(label);
            }
            Err(e) => self.status(e),
        }
    }

    fn sync_edge_appearance(&self) {
        self.sync_edge_ui();
        let appearance = raptim::docking::collapsed_appearance(
            self.phase.dock_anchor().is_some() && self.settings.effective_edge_hide(),
            self.phase.is_collapsed(),
            self.edge_progress,
            self.edge_motion.is_some(),
            self.edge_strip_px(),
        );
        platform::set_collapsed_appearance(self.main.window(), appearance);
        self.sync_main_resize_edges();
    }

    /// Appearance only: un-fade and slide the window back to its docked rectangle. Refuses to
    /// touch the window while any protection holds, so a background tick can never reveal it.
    fn reveal_edge(&mut self) {
        if self.policy.protection() != Protection::Normal {
            return;
        }
        let displaced = self.phase.is_collapsed() || self.edge_progress > 0.;
        self.edge_motion = None;
        self.edge_progress = 0.;
        self.phase.set_collapsed(false);
        self.focus_hide.reset();
        platform::set_opacity(self.main.window(), 1.);
        self.sync_edge_appearance();
        if displaced && let Some(anchor) = self.phase.dock_anchor().cloned() {
            let pad = self.dock_overhang_for(anchor.edge);
            let hwnd = anchor.hwnd_rect(pad);
            platform::decorate(self.main.window());
            if pad > 0 {
                platform::move_clipped(self.main.window(), (hwnd.x, hwnd.y), anchor.work);
                platform::finish_edge_motion(self.main.window());
            } else {
                self.main
                    .window()
                    .set_position(slint::PhysicalPosition::new(hwnd.x, hwnd.y));
            }
            windowing::invalidate(self.main.window());
            self.apply_theme();
            self.apply_main_topmost(self.wants_topmost());
        }
    }

    /// A user-initiated summon. Clearing `waiting_hover_after_protection` means "the collapsed
    /// recovery state is consumed", which only this path is allowed to decide.
    fn user_summon_edge(&mut self) {
        self.phase.clear_waiting_hover();
        self.reveal_edge();
        self.edge_since = Instant::now();
    }

    fn collapse_docked_edge(&mut self) {
        self.dismiss_search_state();
        self.edge_hold.clear();
        self.dock_had_focus = false;
        self.animate_edge(true);
        self.edge_since = Instant::now();
        self.schedule_interaction();
    }

    fn hide_after_launch_action(&mut self) {
        self.dismiss_search_state();
        if self.phase.dock_anchor().is_some() && self.settings.effective_edge_hide() {
            self.collapse_docked_edge();
        } else {
            self.hide_all();
        }
    }

    fn reveal_hovered_edge(&mut self) {
        if !self.settings.edge_hover_reveal || !self.allowed(ShowSource::EdgeHover) {
            return;
        }
        if !platform::is_native_visible(self.main.window())
            && let Err(error) = platform::show_without_activation(self.main.window())
        {
            self.status(error);
            return;
        }
        self.animate_edge(false);
        self.edge_since = Instant::now();
    }

    /// Deterministic collapsed state, used when protection interrupts an in-flight slide.
    fn settle_edge_hidden(&mut self) {
        self.edge_motion = None;
        self.edge_progress = 1.;
        self.phase.set_collapsed(true);
        self.dock_had_focus = false;
        self.edge_hold.clear();
        self.sync_edge_appearance();
    }

    fn resolve_monitor_for_anchor(
        &self,
        anchor: &raptim::docking::DockAnchor,
    ) -> Option<(windowing::Rect, f32, String)> {
        platform::monitor_info_for_name(self.main.window(), &anchor.monitor)
            .or_else(|| platform::monitor_info_for_rect(anchor.visible))
    }

    fn anchor_from_saved(
        &self,
        edge: raptim::docking::Edge,
    ) -> Option<raptim::docking::DockAnchor> {
        if !self.saved_window.valid_geometry() {
            return None;
        }
        let (work, os_scale, monitor) =
            platform::monitor_info_for_name(self.main.window(), &self.saved_window.monitor)
                .or_else(|| {
                    platform::monitor_info_for_rect(windowing::Rect {
                        x: self.saved_window.x,
                        y: self.saved_window.y,
                        width: 1,
                        height: 1,
                    })
                })?;
        let eff_scale = if std::env::var_os("SLINT_SCALE_FACTOR").is_some() {
            self.main.window().scale_factor().max(0.5)
        } else {
            windowing::effective_scale_factor_for_work(
                os_scale,
                self.settings.ui_scale_percent,
                Some(work),
            )
        };
        let (base_w, base_h) = self
            .main_base_logical
            .unwrap_or((self.saved_window.width, self.saved_window.height));
        let (w, h) = windowing::scaled_physical_size(base_w, base_h, eff_scale, work);
        Some(raptim::docking::DockAnchor::new(
            edge,
            windowing::Rect {
                x: self.saved_window.x,
                y: self.saved_window.y,
                width: w as i32,
                height: h as i32,
            },
            work,
            os_scale,
            monitor,
        ))
    }

    fn restore_dock_collapsed(
        &mut self,
        anchor_hint: Option<raptim::docking::DockAnchor>,
        waiting_hover: bool,
    ) {
        // Install borderless frame & subclass BEFORE sizing/positioning so AdjustWindowRectExForDpi
        // never inflates the outer frame on silent startup or protection recovery.
        platform::launcher_window(self.main.window());
        let anchor = if let Some(hint) = anchor_hint {
            let (work, os_scale, monitor) = self.resolve_monitor_for_anchor(&hint).unwrap_or((
                hint.work,
                hint.os_scale,
                hint.monitor.clone(),
            ));
            let eff_scale = if std::env::var_os("SLINT_SCALE_FACTOR").is_some() {
                self.main.window().scale_factor().max(0.5)
            } else {
                windowing::effective_scale_factor_for_work(
                    os_scale,
                    self.settings.ui_scale_percent,
                    Some(work),
                )
            };
            let (w, h) = if let Some((base_w, base_h)) = self.main_base_logical {
                windowing::scaled_physical_size(base_w, base_h, eff_scale, work)
            } else {
                (
                    hint.visible.width.clamp(1, work.width.max(1)) as u32,
                    hint.visible.height.clamp(1, work.height.max(1)) as u32,
                )
            };
            if std::env::var_os("SLINT_SCALE_FACTOR").is_none()
                && (self.main.window().scale_factor() - eff_scale).abs() > 0.001
            {
                self.main.window().dispatch_event(
                    slint::platform::WindowEvent::ScaleFactorChanged {
                        scale_factor: eff_scale,
                    },
                );
            }
            raptim::docking::DockAnchor::new(
                hint.edge,
                windowing::Rect {
                    x: hint.visible.x,
                    y: hint.visible.y,
                    width: w as i32,
                    height: h as i32,
                },
                work,
                os_scale,
                monitor,
            )
        } else {
            let Some(edge) = self
                .saved_window
                .edge
                .and_then(raptim::docking::Edge::from_id)
            else {
                return;
            };
            let Some((rect, work, os_scale, monitor)) =
                platform::restore_saved(self.main.window(), &self.saved_window)
            else {
                return;
            };
            self.main_base_logical = Some((self.saved_window.width, self.saved_window.height));
            raptim::docking::DockAnchor::new(edge, rect, work, os_scale, monitor)
        };
        self.position_restored = true;
        self.phase.dock_at(anchor.clone(), true, waiting_hover);
        self.edge_motion = None;
        self.edge_progress = 1.;
        self.edge_hold.clear();
        self.dock_had_focus = false;
        self.focus_hide.reset();
        self.edge_since = Instant::now();
        self.sync_all_scale_themes();
        self.sync_dock_overhang_force(true);
        let strip = self.edge_strip_px();
        let pad = self.dock_overhang_for(anchor.edge);
        platform::move_clipped(
            self.main.window(),
            anchor.hidden_position(strip, pad),
            anchor.work,
        );
        self.apply_main_topmost(true);
        self.sync_edge_appearance();
        if let Err(e) = platform::show_without_activation(self.main.window()) {
            self.status(e);
            return;
        }
        self.apply_theme();
        self.install_external_drop();
        if self.visible_icons.is_empty() {
            self.update_visible_icons();
        }
        windowing::invalidate(self.main.window());
        self.schedule_interaction();
        self.sync_poll_timer();
    }

    fn reconcile_dock_monitor_scale(&mut self) {
        let Some(anchor) = self.phase.dock_anchor().cloned() else {
            return;
        };
        let Some((work, os_scale, monitor)) = self.resolve_monitor_for_anchor(&anchor) else {
            return;
        };
        let collapsed = self.phase.is_collapsed();
        let waiting = self.phase.is_waiting_hover_after_protection();
        let eff_scale = if std::env::var_os("SLINT_SCALE_FACTOR").is_some() {
            self.main.window().scale_factor().max(0.5)
        } else {
            windowing::effective_scale_factor_for_work(
                os_scale,
                self.settings.ui_scale_percent,
                Some(work),
            )
        };
        let dpi_changed = (os_scale - anchor.os_scale).abs() > 0.001;
        let scale_drifted = std::env::var_os("SLINT_SCALE_FACTOR").is_none()
            && (self.main.window().scale_factor() - eff_scale).abs() > 0.001;
        let work_changed = work != anchor.work;
        if !dpi_changed && !scale_drifted && !work_changed {
            // Bogus WM_DPICHANGED triggered by the collapsed HWND protruding onto an adjacent
            // monitor: keep the anchored geometry and clipping untouched.
            if collapsed && self.edge_motion.is_none() {
                let pad = self.dock_overhang_for(anchor.edge);
                platform::move_clipped(
                    self.main.window(),
                    anchor.hidden_position(self.edge_strip_px(), pad),
                    anchor.work,
                );
            }
            return;
        }
        if scale_drifted {
            self.main
                .window()
                .dispatch_event(slint::platform::WindowEvent::ScaleFactorChanged {
                    scale_factor: eff_scale,
                });
        }
        let (w, h) = if let Some((base_w, base_h)) = self.main_base_logical {
            windowing::scaled_physical_size(base_w, base_h, eff_scale, work)
        } else {
            (
                anchor.visible.width.clamp(1, work.width.max(1)) as u32,
                anchor.visible.height.clamp(1, work.height.max(1)) as u32,
            )
        };
        let next = anchor.with_visible(
            windowing::Rect {
                width: w as i32,
                height: h as i32,
                ..anchor.visible
            },
            work,
            os_scale,
            Some(monitor),
        );
        self.phase.dock_at(next.clone(), collapsed, waiting);
        self.sync_all_scale_themes();
        self.sync_dock_overhang_force(true);
        let pad = self.dock_overhang_for(next.edge);
        if collapsed && self.edge_motion.is_none() {
            platform::move_clipped(
                self.main.window(),
                next.hidden_position(self.edge_strip_px(), pad),
                next.work,
            );
        } else if self.edge_motion.is_none() {
            let hwnd = next.hwnd_rect(pad);
            platform::set_bounds(self.main.window(), hwnd);
            platform::move_clipped(self.main.window(), (hwnd.x, hwnd.y), next.work);
        }
        self.sync_edge_appearance();
        self.update_visible_icons();
        self.save_window(true);
    }

    /// Applies the current temporary pin, then refreshes the tray check marks.
    fn apply_pin(&mut self) {
        self.user_summon_edge();
        self.apply_main_topmost(self.wants_topmost());
        self.sync_tray_states();
        self.schedule_interaction();
    }

    fn sync_tray_states(&self) {
        self.tray
            .set_states(self.main.get_pinned(), self.policy.bypass());
    }

    /// Manual override for one run only: the hotkey, tray and edge entries obey it, and it is
    /// never written to the database so a launcher cannot be left invisible over a game.
    fn toggle_protection_bypass(&mut self) {
        self.policy.set_bypass(!self.policy.bypass());
        self.evaluate();
        self.sync_tray_states();
        self.sync_settings_ui();
        self.status(if self.policy.bypass() {
            raptim::i18n::t(
                "已暂停游戏勿扰，仅本次运行有效",
                "Game DND paused for this session",
            )
        } else {
            raptim::i18n::t("已恢复游戏勿扰判定", "Game DND resumed")
        });
    }

    fn animate_edge(&mut self, hidden: bool) {
        if self.policy.protection() != Protection::Normal {
            self.settle_edge_hidden();
            return;
        }
        if hidden {
            self.clear_grid_focus();
            self.edge_hold.clear();
            self.dock_had_focus = false;
        } else {
            self.focus_hide.reset();
            platform::set_opacity(self.main.window(), 1.);
        }
        self.phase.clear_waiting_hover();
        if self.phase.is_collapsed() == hidden && self.edge_motion.is_some() {
            return;
        }
        let now = Instant::now();
        let (position, velocity, _) = self
            .edge_motion
            .map_or((self.edge_progress, 0., true), |motion| motion.sample(now));
        self.edge_progress = position;
        self.phase.set_collapsed(hidden);
        self.edge_motion = Some(raptim::docking::Motion::new(
            position,
            velocity,
            hidden,
            now,
            platform::animations_enabled(),
        ));
        self.sync_edge_appearance();
        if !hidden {
            self.apply_theme();
        }
        // Keep the same z-order throughout the slide; restore the user's level
        // only once the reveal has settled.
        self.apply_main_topmost(true);
    }

    fn tick_window(&mut self, advance_motion: bool) {
        let now = Instant::now();
        // This guard has to stay first: it releases a drag when the window hides or protection
        // escalates so a stranded drag can never block save_window or pin auto_hide_guard.
        if !self.main.window().is_visible() || self.policy.protection() != Protection::Normal {
            if self.drag.is_engaged() {
                platform::cancel_launcher_drag(self.main.window());
                self.drag = raptim::session::DragState::Idle;
            }
            self.was_sizing = false;
            self.resize_grace_until = None;
            self.edge_motion = None;
            self.edge_hold.clear();
            self.dock_had_focus = false;
            self.focus_hide.reset();
            return;
        }
        let sizing = platform::is_sizing(self.main.window());
        if sizing {
            self.was_sizing = true;
            self.edge_hold.refresh_pending(now);
            self.edge_since = now;
            return;
        }
        let geometry = self.main_geometry();
        if self.was_sizing {
            self.was_sizing = false;
            self.resize_grace_until = Some(now + Duration::from_millis(700));
            self.edge_since = now;
            if let Some(old_anchor) = self.phase.dock_anchor().cloned()
                && let Some((actual, live_work)) = geometry
            {
                let pad = self.dock_overhang_for(old_anchor.edge);
                let visible = raptim::docking::visible_rect_from_hwnd(old_anchor.edge, actual, pad);
                let (work, os_scale, monitor) = self
                    .resolve_monitor_for_anchor(&old_anchor)
                    .unwrap_or((live_work, old_anchor.os_scale, old_anchor.monitor.clone()));
                let next_anchor = old_anchor.with_visible(visible, work, os_scale, Some(monitor));
                self.phase.dock_at(next_anchor.clone(), false, false);
                self.sync_dock_overhang_force(true);
                let hwnd = next_anchor.hwnd_rect(self.dock_overhang_for(next_anchor.edge));
                platform::set_bounds(self.main.window(), hwnd);
                platform::move_clipped(self.main.window(), (hwnd.x, hwnd.y), next_anchor.work);
            }
            self.save_window(true);
        }
        let cursor = platform::cursor();
        // Title-bar drag stays Pending until pointer movement crosses the physical drag threshold,
        // so a simple title-bar click never strips overhang or detaches a docked window.
        match self.drag.clone() {
            raptim::session::DragState::Pending {
                start_cursor,
                threshold_px,
                saved_anchor,
            } => {
                if !platform::mouse_down() {
                    platform::cancel_launcher_drag(self.main.window());
                    self.drag = raptim::session::DragState::Idle;
                    self.edge_since = now;
                } else if platform::is_launcher_drag_active(self.main.window())
                    || raptim::docking::exceeded_drag_threshold(start_cursor, cursor, threshold_px)
                {
                    self.drag = raptim::session::DragState::Active { saved_anchor };
                    if self.phase.dock_anchor().is_some() {
                        self.reveal_edge();
                        self.phase.float_window();
                        self.edge_hold.clear();
                        self.dock_had_focus = false;
                        self.sync_dock_overhang_force(true);
                        platform::decorate(self.main.window());
                        platform::reanchor_launcher_drag(self.main.window());
                    }
                }
                return;
            }
            raptim::session::DragState::Active { .. } => {
                if !platform::mouse_down() {
                    platform::cancel_launcher_drag(self.main.window());
                    self.drag = raptim::session::DragState::Idle;
                    if self.settings.effective_edge_hide()
                        && let Some((raw, live_work)) = geometry
                    {
                        let r = if let Some((edge, pad)) = self.dock_overhang {
                            raptim::docking::visible_rect_from_hwnd(edge, raw, pad)
                        } else {
                            raw
                        };
                        let (work, os_scale, monitor) = platform::monitor_info_for_rect(r)
                            .unwrap_or((
                                live_work,
                                platform::os_scale_factor(self.main.window()),
                                String::new(),
                            ));
                        let threshold = (14. * os_scale).round() as i32;
                        if let Some((edge, aligned)) =
                            raptim::docking::dock_at_drag_end(r, work, cursor, threshold)
                        {
                            let anchor = raptim::docking::DockAnchor::new(
                                edge, aligned, work, os_scale, monitor,
                            );
                            self.phase.dock_at(anchor, false, false);
                            self.edge_progress = 0.;
                            self.edge_motion = None;
                            self.sync_dock_overhang_force(true);
                            self.edge_hold.arm(now, platform::app_has_focus());
                        } else {
                            self.phase.float_window();
                            self.sync_dock_overhang_force(true);
                            platform::decorate(self.main.window());
                        }
                    } else {
                        self.phase.float_window();
                        self.sync_dock_overhang_force(true);
                        platform::decorate(self.main.window());
                    }
                    self.edge_since = now;
                    self.save_window(true);
                }
                return;
            }
            raptim::session::DragState::Idle => {}
        }
        // System events (lock/unlock, DP reconnect, taskbar resize, DPI change) never drop an
        // existing dock; sync_dock_geometry_with realigns the window to its anchored edge.
        self.sync_dock_geometry_with(geometry);
        let guard = self.auto_hide_guard();
        let captured = platform::has_mouse_capture(self.main.window());
        let waiting_hover = self.phase.is_waiting_hover_after_protection();
        let edge_paused = (!waiting_hover && guard.blocks_edge_auto_collapse())
            || (platform::mouse_down()
                && ((captured && !waiting_hover && self.edge_progress < 0.5)
                    || (self.edge_progress == 0.
                        && geometry
                            .is_some_and(|(rect, _)| raptim::docking::contains(rect, cursor)))));
        let focus_paused = guard.blocks_focus_loss_hide()
            || (platform::mouse_down()
                && ((captured && self.edge_progress < 0.5)
                    || (self.edge_progress == 0.
                        && geometry
                            .is_some_and(|(rect, _)| raptim::docking::contains(rect, cursor)))));
        if self.phase.dock_anchor().is_none() && focus_paused {
            self.focus_hide.reset();
            platform::set_opacity(self.main.window(), 1.);
            return;
        }
        if edge_paused {
            if self.edge_progress > 0. || self.edge_motion.is_some() {
                self.animate_edge(false);
            } else if self.phase.dock_anchor().is_some() {
                self.edge_hold.refresh_pending(now);
                self.edge_since = now;
                if self.settings.hide_on_focus_loss
                    && !focus_paused
                    && !platform::app_has_focus()
                    && self.dock_had_focus
                {
                    self.collapse_docked_edge();
                    return;
                } else {
                    if platform::app_has_focus() {
                        self.dock_had_focus = true;
                    }
                    return;
                }
            }
        }
        if let Some(anchor) = self.phase.dock_anchor().cloned() {
            let edge = anchor.edge;
            let r = anchor.visible;
            self.focus_hide.reset();
            platform::set_opacity(self.main.window(), 1.);
            if !self.settings.effective_edge_hide() {
                self.reveal_edge();
                self.phase.clear_dock_memory();
                self.edge_hold.clear();
                self.dock_had_focus = false;
                self.sync_dock_overhang_force(true);
                platform::decorate(self.main.window());
                self.save_window(true);
                return;
            }
            let strip = self.edge_strip_px();
            let hotzone = anchor.reveal_hotzone(strip);
            let pointer_inside = raptim::docking::contains(r, cursor);
            let collapsed = self.phase.is_collapsed();
            if edge_paused {
                self.edge_hold.refresh_pending(now);
                self.edge_since = now;
            } else if collapsed {
                self.edge_hold.clear();
                self.dock_had_focus = false;
                if !self.settings.edge_hover_reveal {
                    self.edge_since = now;
                } else {
                    let in_zone = raptim::docking::contains(hotzone, cursor)
                        || (self.edge_motion.is_some()
                            && geometry.is_some_and(|(actual, _)| {
                                raptim::docking::contains(actual, cursor)
                                    && raptim::docking::contains(anchor.work, cursor)
                            }));
                    let button_down = platform::any_mouse_button_down();
                    let drag_hover = self.main.get_drop_hover();
                    if !in_zone || (button_down && !drag_hover) {
                        self.edge_since = now;
                    } else if raptim::docking::should_reveal_edge(
                        self.settings.edge_hover_reveal,
                        in_zone,
                        button_down,
                        drag_hover,
                        self.edge_since.elapsed().as_millis() as u64,
                        self.settings.edge_reveal_delay_ms,
                    ) {
                        self.reveal_hovered_edge();
                    }
                }
            } else {
                let focused = platform::app_has_focus();
                if focused {
                    self.dock_had_focus = true;
                }
                let near_edge = raptim::docking::near_expanded_edge(
                    r,
                    edge,
                    cursor,
                    raptim::docking::edge_near_margin_px(anchor.os_scale),
                );
                let on_resize_border = platform::cursor_on_resize_border(
                    self.main.window(),
                    cursor,
                    self.main_resize_mask(),
                );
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
                    self.collapse_docked_edge();
                } else if pointer_inside
                    || on_resize_border
                    || in_resize_grace
                    || holding
                    || self.edge_motion.is_some()
                {
                    self.edge_since = now;
                } else {
                    let delay_ms = raptim::docking::effective_collapse_delay_ms(
                        self.settings.edge_collapse_delay_ms,
                        near_edge,
                    );
                    if self.edge_since.elapsed() >= Duration::from_millis(delay_ms) {
                        self.animate_edge(true);
                        self.edge_since = now;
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
                self.edge_progress = if done { motion.to } else { value };
                let pos = if done { target_pos } else { (x, y) };
                platform::move_clipped(self.main.window(), pos, anchor.work);
                if done {
                    self.edge_motion = None;
                    if !collapsed_now {
                        platform::finish_edge_motion(self.main.window());
                        self.apply_main_topmost(self.wants_topmost());
                    }
                }
                self.sync_edge_appearance();
                if done && !collapsed_now {
                    windowing::invalidate(self.main.window());
                } else if self.edge_progress > 0.60 || done {
                    platform::request_redraw_now(self.main.window());
                }
            }
        } else {
            self.edge_hold.clear();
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
            platform::set_opacity(self.main.window(), opacity);
            if opacity == 0. && self.settings.hide_on_focus_loss {
                self.hide_all();
                self.focus_hide.reset();
            }
        }
    }

    fn main_geometry(&self) -> Option<(windowing::Rect, windowing::Rect)> {
        // While sliding or collapsed, most of the HWND can lie on the adjacent monitor.
        let expanded = self.phase.dock_anchor().and_then(|anchor| {
            (self.phase.is_collapsed() || self.edge_motion.is_some()).then_some(anchor.visible)
        });
        platform::geometry_for_dock(self.main.window(), expanded)
    }

    fn sync_dock_geometry(&mut self) {
        self.sync_dock_geometry_with(self.main_geometry());
    }

    fn sync_dock_geometry_with(&mut self, live_geom: Option<(windowing::Rect, windowing::Rect)>) {
        let Some(anchor) = self.phase.dock_anchor().cloned() else {
            return;
        };
        if platform::is_sizing(self.main.window()) || self.drag.is_engaged() {
            return;
        }
        let resolved_anchor = self.resolve_monitor_for_anchor(&anchor);
        let Some((work, os_scale, monitor)) = resolved_anchor
            .clone()
            .or_else(|| live_geom.map(|(_, w)| (w, anchor.os_scale, anchor.monitor.clone())))
        else {
            return;
        };
        if work.width < 160 || work.height < 160 {
            return;
        }
        let edge = anchor.edge;
        let applied_pad = self.dock_overhang_for(edge);
        let wanted_pad = if self.settings.effective_edge_hide() {
            raptim::docking::overhang_px(os_scale)
        } else {
            0
        };
        let eff_scale = if std::env::var_os("SLINT_SCALE_FACTOR").is_some() {
            self.main.window().scale_factor().max(0.5)
        } else {
            windowing::effective_scale_factor_for_work(
                os_scale,
                self.settings.ui_scale_percent,
                Some(work),
            )
        };
        let scale_drifted = std::env::var_os("SLINT_SCALE_FACTOR").is_none()
            && (self.main.window().scale_factor() - eff_scale).abs() > 0.001;
        let expected = anchor.hwnd_rect(applied_pad);
        let collapsed = self.phase.is_collapsed();
        let (live_x, live_y, live_w, live_h) = live_geom
            .map(|(actual, _)| (actual.x, actual.y, actual.width, actual.height))
            .unwrap_or((expected.x, expected.y, expected.width, expected.height));
        let expanded_pos_drifted = !collapsed
            && self.edge_motion.is_none()
            && (live_x != expected.x || live_y != expected.y);
        let monitor_or_scale_changed =
            work != anchor.work || (os_scale - anchor.os_scale).abs() > 0.001 || scale_drifted;
        if !monitor_or_scale_changed
            && live_w == expected.width
            && live_h == expected.height
            && applied_pad == wanted_pad
            && !expanded_pos_drifted
        {
            return;
        }
        let stay_hidden = self.phase.is_waiting_hover_after_protection() || collapsed;
        if !stay_hidden && self.edge_motion.is_some() {
            self.reveal_edge();
        }
        if resolved_anchor.is_some() && monitor_or_scale_changed {
            self.reconcile_dock_monitor_scale();
            return;
        }
        let next_anchor = anchor.realigned(work, os_scale, Some(monitor));
        let waiting = self.phase.is_waiting_hover_after_protection();
        self.phase
            .dock_at(next_anchor.clone(), stay_hidden, waiting);
        self.sync_dock_overhang_force(true);
        let pad = self.dock_overhang_for(edge);
        let hwnd = next_anchor.hwnd_rect(pad);
        if stay_hidden {
            if applied_pad != pad || live_w != hwnd.width || live_h != hwnd.height {
                platform::set_size_no_activate(self.main.window(), hwnd.width, hwnd.height);
                windowing::sync_logical_size(
                    self.main.window(),
                    hwnd.width.max(1) as u32,
                    hwnd.height.max(1) as u32,
                    self.main.window().scale_factor(),
                );
            }
            let strip = self.edge_strip_px();
            platform::move_clipped(
                self.main.window(),
                next_anchor.hidden_position(strip, pad),
                next_anchor.work,
            );
            self.sync_edge_appearance();
        } else {
            platform::decorate(self.main.window());
            platform::set_bounds(self.main.window(), hwnd);
            windowing::sync_logical_size(
                self.main.window(),
                hwnd.width.max(1) as u32,
                hwnd.height.max(1) as u32,
                self.main.window().scale_factor(),
            );
            platform::move_clipped(self.main.window(), (hwnd.x, hwnd.y), next_anchor.work);
        }
    }

    /// Cursor distance from the reveal hotzone beyond which the collapsed poll drops to half rate.
    const APPROACH_MARGIN_PX: i32 = 96;

    fn collapsed_probe(&mut self) -> bool {
        self.collapsed_far = false;
        let Some(anchor) = self.phase.dock_anchor().cloned() else {
            return false;
        };
        if !self.phase.is_collapsed() {
            return false;
        }
        if self.edge_motion.is_some()
            || self.drag.is_engaged()
            || self.phase.is_waiting_hover_after_protection()
            || !self.settings.effective_edge_hide()
            || self.main.get_search_open()
            || !self.main.window().is_visible()
            || self.policy.protection() != Protection::Normal
        {
            return false;
        }
        let now = Instant::now();
        self.focus_hide.reset();
        platform::set_opacity(self.main.window(), 1.);
        if self.auto_hide_guard().blocks_edge_auto_collapse() {
            self.edge_since = now;
            return false;
        }
        if !self.settings.edge_hover_reveal {
            self.edge_since = now;
            return true;
        }
        let strip = self.edge_strip_px();
        let cursor = platform::cursor();
        let in_zone = raptim::docking::contains(anchor.reveal_hotzone(strip), cursor);
        let button_down = platform::any_mouse_button_down();
        let drag_hover = self.main.get_drop_hover();
        if !in_zone || (button_down && !drag_hover) {
            self.edge_since = now;
            if !in_zone {
                let approach = anchor.approach_zone(strip, Self::APPROACH_MARGIN_PX);
                self.collapsed_far = !raptim::docking::contains(approach, cursor);
            }
        } else if raptim::docking::should_reveal_edge(
            self.settings.edge_hover_reveal,
            in_zone,
            button_down,
            drag_hover,
            self.edge_since.elapsed().as_millis() as u64,
            self.settings.edge_reveal_delay_ms,
        ) {
            self.reveal_hovered_edge();
        }
        true
    }

    /// Fill the icons of entries that have none. Every lookup blocks — a Shell call or a favicon
    /// fetch — so the work goes to a background thread and lands in batches.
    fn fill_icons(&self, wanted: Vec<(i64, Target)>) {
        let wanted = wanted
            .into_iter()
            .map(|(id, target)| (id, target, None))
            .collect();
        self.fill_icons_with_sources(wanted);
    }

    fn fill_icons_with_sources(&self, wanted: Vec<(i64, Target, Option<PathBuf>)>) {
        if wanted.is_empty() {
            return;
        }
        let base = self.data_dir.clone();
        let epoch = self.data_epoch;
        let sink = self.events.clone();
        std::thread::spawn(move || {
            let mut batch = Vec::new();
            for (id, target, source) in wanted {
                let icon = source
                    .as_deref()
                    .map(platform::shell_icon)
                    .filter(|bytes| !bytes.is_empty())
                    .unwrap_or_else(|| platform::icon_for(&target, &base));
                if !icon.is_empty() {
                    batch.push((id, target.duplicate_key(), icon));
                }
                if batch.len() >= 16 {
                    sink.send(AppEvent::BatchIconsReady {
                        epoch,
                        icons: std::mem::take(&mut batch),
                    });
                }
            }
            if !batch.is_empty() {
                sink.send(AppEvent::BatchIconsReady {
                    epoch,
                    icons: batch,
                });
            }
        });
    }

    fn status(&self, text: impl ToString) {
        let text = text.to_string();
        if self.policy.protection() != Protection::Normal {
            self.notices.borrow_mut().push(text);
            return;
        }
        self.main.set_status(text.into());
    }

    fn bump_icon_rev(&mut self, id: i64) -> u64 {
        self.icon_rev_counter = self.icon_rev_counter.wrapping_add(1).max(1);
        self.icon_revs.insert(id, self.icon_rev_counter);
        self.icon_rev_counter
    }

    fn refresh(&mut self) -> Result<()> {
        if let Some(initial) = self.initial.take() {
            self.collections = initial.collections;
            self.entries = initial.entries;
            self.has_icon = initial.has_icon;
            self.icon_revs
                .extend(self.has_icon.iter().map(|&id| (id, 1)));
        } else {
            let collections = self.store.collections()?;
            let (entries, has_icon, dirty_icons, all_dirty) = self.store.entries_meta()?;
            self.collections = collections;
            self.entries = entries;
            self.has_icon = has_icon;
            self.icon_rows_dirty |= all_dirty
                || self
                    .visible_icons
                    .iter()
                    .any(|(id, _)| dirty_icons.contains(id));
            if all_dirty {
                self.icon_cache.retain_pairs(&HashSet::new());
                self.icon_revs.clear();
                self.icon_rev_counter = self.icon_rev_counter.wrapping_add(1).max(1);
                self.icon_revs
                    .extend(self.has_icon.iter().map(|&id| (id, self.icon_rev_counter)));
            } else {
                for id in dirty_icons {
                    self.icon_cache.remove_all(&id);
                    if self.has_icon.contains(&id) {
                        self.bump_icon_rev(id);
                    }
                }
                self.icon_revs.retain(|id, _| self.has_icon.contains(id));
                for &id in &self.has_icon {
                    self.icon_revs.entry(id).or_insert_with(|| {
                        self.icon_rev_counter = self.icon_rev_counter.wrapping_add(1).max(1);
                        self.icon_rev_counter
                    });
                }
            }
        }
        self.search_dirty = true;
        self.drop_preview = None;
        let ids: HashSet<_> = self.entries.iter().map(|e| e.id).collect();
        self.icon_cache.retain(&ids);
        self.icon_index = self
            .entries
            .iter()
            .enumerate()
            .map(|(index, e)| {
                let fingerprint = self.icon_revs.get(&e.id).copied().unwrap_or(0);
                (e.id, raptim::icons::IconKey { fingerprint, index })
            })
            .collect();
        self.eligible = None;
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
                let name = match c.parent_id.and_then(|id| parents.get(&id)) {
                    Some(parent) => format!("{parent} / {}", c.name).into(),
                    None => c.name.clone().into(),
                };
                (c.id, name)
            })
            .collect();
        self.browsing.selected.retain(|id| ids.contains(id));
        self.recent.retain(|id| ids.contains(id));
        let categories: HashSet<_> = self
            .collections
            .iter()
            .filter(|category| category.parent_id.is_some())
            .map(|category| category.id)
            .collect();
        self.browsing.collapsed.retain(|id| categories.contains(id));
        self.rebuild_navigation()?;
        Ok(())
    }

    fn rebuild_navigation(&mut self) -> Result<()> {
        if !self
            .collections
            .iter()
            .any(|c| c.id == self.group && c.parent_id.is_none())
        {
            self.group = self
                .collections
                .iter()
                .find(|c| c.parent_id.is_none())
                .unwrap()
                .id;
        }
        if !self
            .collections
            .iter()
            .any(|c| c.id == self.collection && c.parent_id == Some(self.group))
        {
            self.collection = self
                .collections
                .iter()
                .find(|c| c.parent_id == Some(self.group))
                .unwrap()
                .id;
        }
        let groups: Vec<_> = self
            .collections
            .iter()
            .filter(|c| c.parent_id.is_none())
            .map(|c| NavItem {
                id: c.id as i32,
                name: c.name.clone().into(),
                linked: false,
                linked_path: "".into(),
            })
            .collect();
        sync_vec_model(&self.groups_model, &groups);
        self.main.set_group_id(self.group as i32);
        let categories: Vec<_> = self
            .collections
            .iter()
            .filter(|c| c.parent_id == Some(self.group))
            .map(|c| {
                let linked_path = self.settings.linked_folder(c.id).unwrap_or_default();
                NavItem {
                    id: c.id as i32,
                    name: c.name.clone().into(),
                    linked: !linked_path.is_empty(),
                    linked_path: linked_path.into(),
                }
            })
            .collect();
        sync_vec_model(&self.categories_model, &categories);
        self.main.set_category_id(self.collection as i32);
        let current_link = self
            .settings
            .linked_folder(self.collection)
            .unwrap_or_default();
        self.main
            .set_current_category_linked(!current_link.is_empty());
        self.main
            .set_current_category_linked_path(current_link.into());
        self.render_items();
        if !self.main.get_search_open() {
            self.restore_view();
        }
        Ok(())
    }

    fn collection_name(&self, id: i64) -> SharedString {
        self.collection_names.get(&id).cloned().unwrap_or_default()
    }

    fn grid_row_height_px(&self) -> i32 {
        if self.main.get_list_view() {
            if self.main.get_compact_list() { 30 } else { 48 }
        } else if self.settings.show_icon_labels {
            match self.settings.icon_size {
                0 => 78,
                1 => 92,
                _ => 106,
            }
        } else {
            match self.settings.icon_size {
                0 => 44,
                1 => 54,
                _ => 66,
            }
        }
    }

    fn rebuild_grid_rows(&mut self) -> bool {
        let cols = if self.main.get_list_view() {
            1usize
        } else {
            self.main.get_grid_columns().max(2) as usize
        };
        let row_h = self.grid_row_height_px();
        let sections: Vec<(i64, String, usize)> = if self.settings.hide_category_rail {
            self.collections
                .iter()
                .filter(|c| c.parent_id == Some(self.group))
                .map(|c| {
                    let count = self.section_counts.get(&c.id).copied().unwrap_or_default();
                    (c.id, c.name.clone(), count)
                })
                .collect()
        } else {
            let name = self
                .collections
                .iter()
                .find(|c| c.id == self.collection)
                .map(|c| c.name.clone())
                .unwrap_or_default();
            let count = self.grid_ids.len();
            vec![(self.collection, name, count)]
        };
        let show_headers = self.settings.hide_category_rail && sections.len() >= 2;
        let section_refs: Vec<(i64, &str, usize)> = sections
            .iter()
            .map(|(id, name, count)| (*id, name.as_str(), *count))
            .collect();
        let next = raptim::session::GridLayout::build_folded(
            &section_refs,
            cols,
            row_h,
            30,
            show_headers,
            self.main.get_batch_mode(),
            &self.browsing.collapsed,
        );
        if next == self.grid_layout && self.grid_linked_snapshot == self.settings.linked_folders {
            return false;
        }
        let old_scroll = self.main.get_grid_scroll();
        let raw_viewport_h = self.main.get_grid_viewport_height();
        let next_scroll = if raw_viewport_h > 1.0 {
            if let Some(anchor) = self.fold_anchor {
                next.anchored_scroll_y(&self.grid_layout, anchor, old_scroll, raw_viewport_h)
            } else {
                next.clamped_scroll_y(old_scroll, raw_viewport_h)
            }
        } else {
            old_scroll.min(0.0)
        };
        let counts = self.selected_counts();
        let ui_sections: Vec<WaterfallSection> = next
            .sections
            .iter()
            .map(|s| {
                let total_count = s.section_count as i32;
                let (select_state, selected_count) =
                    Self::category_selection_stats(s.category_id, total_count, &counts);
                let linked_path = self
                    .settings
                    .linked_folder(s.category_id)
                    .unwrap_or_default();
                WaterfallSection {
                    category_id: s.category_id as i32,
                    title: s.title.clone().into(),
                    collapsed: s.collapsed,
                    empty: s.empty,
                    select_state,
                    selected_count,
                    total_count,
                    y_start: s.y_start as f32,
                    y_end: s.y_end as f32,
                    linked: !linked_path.is_empty(),
                    linked_path: linked_path.into(),
                }
            })
            .collect();
        self.main.set_has_waterfall_headers(next.has_headers);
        self.main.set_tail_category_id(next.tail_category_id as i32);
        self.main.set_grid_content_height(next.total_height as f32);
        self.main
            .set_waterfall_sections(Rc::new(VecModel::from(ui_sections)).into());
        self.grid_layout = next;
        self.grid_linked_snapshot = self.settings.linked_folders.clone();
        if (next_scroll - old_scroll).abs() > 0.5 {
            self.main.set_grid_scroll(next_scroll);
        }
        self.sync_visible_grid_rows(true);
        true
    }

    fn sync_visible_grid_rows(&mut self, force: bool) -> bool {
        let raw_viewport_h = self.main.get_grid_viewport_height();
        let mut scroll_y = self.main.get_grid_scroll_y();
        if raw_viewport_h > 1.0 {
            let clamped = self.grid_layout.clamped_scroll_y(scroll_y, raw_viewport_h);
            if (clamped - scroll_y).abs() > 0.5 {
                scroll_y = clamped;
                self.main.set_grid_scroll(clamped);
            }
        }
        let viewport_h = raw_viewport_h.max(360.0);
        let total_rows = self.grid_layout.rows.len();
        if total_rows == 0 {
            if force || self.grid_row_window != (0, 0) {
                self.grid_row_window = (0, 0);
                self.main.set_grid_rows(ModelRc::default());
                return true;
            }
            return false;
        }
        let view_top = (-scroll_y).max(0.0);
        let view_bottom = view_top + viewport_h;
        if !force {
            let (cur_start, cur_end) = self.grid_row_window;
            let margin = 120.0;
            let top_covered = cur_start == 0
                || self
                    .grid_layout
                    .rows
                    .get(cur_start)
                    .is_some_and(|r| (r.y_start as f32) <= view_top - margin);
            let bottom_covered = cur_end >= total_rows
                || self
                    .grid_layout
                    .rows
                    .get(cur_end.saturating_sub(1))
                    .is_some_and(|r| (r.y_end as f32) >= view_bottom + margin);
            if top_covered && bottom_covered {
                return false;
            }
        }
        let overscan = (viewport_h * 1.5).max(480.0);
        let (start, end) = self
            .grid_layout
            .visible_row_range(scroll_y, viewport_h, overscan);
        if !force && (start, end) == self.grid_row_window {
            return false;
        }
        let ui_rows: Vec<GridRow> = self.grid_layout.rows[start..end]
            .iter()
            .filter(|r| !r.is_header)
            .map(|r| GridRow {
                y_start: r.y_start as f32,
                height: (r.y_end - r.y_start) as f32,
                empty_slot: r.empty_slot,
                spacer: r.spacer,
                category_id: r.category_id as i32,
                item_start: r.item_start as i32,
                item_count: r.item_count as i32,
                linked: self.settings.is_linked_category(r.category_id),
            })
            .collect();
        self.grid_row_window = (start, end);
        self.main
            .set_grid_rows(Rc::new(VecModel::from(ui_rows)).into());
        true
    }

    fn navigate_grid(&mut self, dir: raptim::session::GridNav) {
        if self.grid_ids.is_empty() {
            return;
        }
        let selected = i64::from(self.main.get_selected_id());
        let current = self.grid_ids.iter().position(|&id| id == selected);
        if let Some(next_idx) = self.grid_layout.navigate(current, dir)
            && let Some(&next_id) = self.grid_ids.get(next_idx)
        {
            if self.main.get_non_grid_control_focused() {
                self.main.invoke_focus_browser();
            }
            self.main.set_keyboard_focus(true);
            self.main.set_selected_id(next_id as i32);
            if let Some((y_start, y_end)) = self.grid_layout.item_y_bounds(next_idx) {
                self.main.invoke_reveal_grid_y(y_start as f32, y_end as f32);
            }
            let rows_changed = self.sync_visible_grid_rows(false);
            let icons_changed = self.update_visible_icons();
            if rows_changed || icons_changed {
                self.main.window().request_redraw();
            }
        }
    }

    fn render_items(&mut self) {
        self.section_counts.clear();
        let items: Vec<_> = if self.settings.hide_category_rail {
            let group_cats: Vec<i64> = self
                .collections
                .iter()
                .filter(|c| c.parent_id == Some(self.group))
                .map(|c| c.id)
                .collect();
            let mut by_category: HashMap<i64, Vec<&Entry>> = HashMap::new();
            for entry in &self.entries {
                by_category
                    .entry(entry.collection_id)
                    .or_default()
                    .push(entry);
            }
            let headers = group_cats.len() > 1;
            let mut out = Vec::new();
            for cat_id in group_cats {
                if let Some(entries) = by_category.remove(&cat_id) {
                    self.section_counts.insert(cat_id, entries.len());
                    if !headers || !self.browsing.collapsed.contains(&cat_id) {
                        out.extend(
                            entries
                                .into_iter()
                                .map(|entry| self.display_item(entry, false)),
                        );
                    }
                }
            }
            out
        } else {
            self.entries
                .iter()
                .filter(|e| e.collection_id == self.collection)
                .map(|e| self.display_item(e, false))
                .collect()
        };
        let signature = item_signatures(&items);
        let rows_changed = signature != self.items_signature;
        if rows_changed {
            self.items_signature = signature;
            self.grid_ids = items.iter().map(|i| i64::from(i.id)).collect();
            self.collection_ids = self.grid_ids.iter().copied().collect();
            self.main.set_items(Rc::new(VecModel::from(items)).into());
            self.visible_icons.clear();
            self.icon_bands.clear();
        }
        let layout_changed = self.rebuild_grid_rows() || self.sync_visible_grid_rows(false);
        if !self
            .collection_ids
            .contains(&i64::from(self.main.get_saved_selection()))
        {
            self.main.set_saved_selection(0);
        }
        if !self.main.get_search_open()
            && !self
                .collection_ids
                .contains(&i64::from(self.main.get_selected_id()))
        {
            self.main.set_selected_id(0);
            self.main.set_keyboard_focus(false);
        }
        let search_rows_changed = if self.main.get_search_open() {
            self.render_search()
        } else {
            false
        };
        if self.main.get_batch_mode() {
            self.update_selection();
        }
        let icon_rows_changed = self.update_visible_icons();
        if rows_changed || layout_changed || search_rows_changed || icon_rows_changed {
            self.main.window().request_redraw();
        }
    }

    fn change_rail(&mut self) {
        if self.settings.hide_category_rail && self.main.get_search_scope() == 2 {
            self.main.set_search_scope(1);
        }
        self.main.set_grid_scroll(0.);
        self.main.set_selected_id(0);
        self.main.set_saved_selection(0);
        self.main.set_keyboard_focus(false);
        self.browsing.anchor = None;
        self.render_items();
        self.sync_visible_linked_categories(false);
    }

    fn grid_icon_logical_px(&self) -> u32 {
        if self.main.get_list_view() {
            if self.main.get_compact_list() { 18 } else { 24 }
        } else {
            match self.settings.icon_size {
                0 => 26,
                1 => 34,
                _ => 44,
            }
        }
    }

    fn item_icons(&self, id: i64, edge: u32) -> (slint::Image, slint::Image) {
        let (icon, drag) = self.icon_cache.get_for(id, edge);
        if icon.size().width == 0
            && let Some(slot) = self.icon_index.get(&id)
            && let Some(entry) = self.entries.get(slot.index)
            && let Target::SystemAction { action } = entry.target
        {
            let default = raptim::icons::system_action_icon(action);
            return (default.clone(), default);
        }
        (icon, drag)
    }

    fn display_item(&self, e: &Entry, search: bool) -> Item {
        let logical = if search {
            24
        } else {
            self.grid_icon_logical_px()
        };
        let edge = raptim::icons::target_physical_edge(logical, self.main.window().scale_factor());
        let (icon, drag_icon) = if self.visible_icons.contains(&(e.id, edge)) {
            self.item_icons(e.id, edge)
        } else {
            Default::default()
        };
        Item {
            drag_icon,
            icon,
            checked: self.browsing.selected.contains(&e.id),
            tooltip_path: raptim::paths::display_target(&e.target, &self.data_dir)
                .as_ref()
                .into(),
            tooltip_notes: e.notes.clone().into(),
            id: e.id as i32,
            name: e.name.clone().into(),
            detail: if search {
                self.collection_name(e.collection_id)
            } else {
                e.list_detail().as_ref().into()
            },
            kind: e.target.kind_index(),
            linked: self.settings.is_linked_category(e.collection_id),
        }
    }

    fn clear_recent(&mut self) {
        self.recent.clear();
        if self.main.get_search_open() {
            self.render_search();
            self.update_visible_icons();
            if self.main.get_batch_mode() {
                self.update_selection_count();
            }
        }
    }

    fn render_search(&mut self) -> bool {
        let query = self.main.get_query();
        let recent = query.trim().is_empty();
        let review = self.main.get_review_selected() && self.main.get_batch_mode();
        if !self.main.get_search_open() || (!review && recent && self.recent.is_empty()) {
            if self.main.get_search_open() {
                self.main.set_selected_id(0);
            }
            if self.main.get_results().row_count() == 0 {
                return false;
            }
            self.results_signature.clear();
            self.result_ids.clear();
            self.main.set_results(ModelRc::default());
            return true;
        }
        if !recent && self.search_dirty {
            self.search_index.sync(&self.entries);
            self.search_dirty = false;
        }
        let raw_scope = self.main.get_search_scope();
        let scope = if self.settings.hide_category_rail && raw_scope == 2 {
            1
        } else {
            raw_scope
        };
        let scope_key = (scope, self.group, self.collection);
        if self
            .eligible
            .as_ref()
            .is_none_or(|(key, _)| *key != scope_key)
        {
            let includes = raptim::session::SearchScope::from(scope).category_filter(
                &self.collections,
                self.group,
                self.collection,
            );
            let ids: std::collections::HashSet<_> = self
                .entries
                .iter()
                .filter(|entry| includes(entry.collection_id))
                .map(|e| e.id)
                .collect();
            self.eligible = Some((scope_key, ids));
        }
        let (_, eligible) = self.eligible.as_ref().expect("scope just resolved");
        let matches = if review {
            self.entries
                .iter()
                .filter(|entry| self.browsing.selected.contains(&entry.id))
                .map(|entry| entry.id)
                .collect()
        } else if recent {
            self.recent
                .iter()
                .copied()
                .filter(|id| eligible.contains(id))
                .collect()
        } else {
            self.search_index
                .query_filtered(&query, &self.entries, |entry| eligible.contains(&entry.id))
        };
        let results: Vec<_> = matches
            .iter()
            .filter_map(|id| {
                self.icon_index
                    .get(id)
                    .and_then(|key| self.entries.get(key.index))
                    .map(|entry| {
                        let mut item = self.display_item(entry, true);
                        if let Some(hint) = raptim::search::match_hint(entry, &query) {
                            item.detail = format!("{hint} · {}", item.detail).into();
                        }
                        item
                    })
            })
            .collect();
        if !results
            .iter()
            .any(|item| item.id == self.main.get_selected_id())
        {
            self.main.set_selected_id(if recent {
                0
            } else {
                results.first().map_or(0, |item| item.id)
            });
        }
        let signature = item_signatures(&results);
        let rows_changed = signature != self.results_signature;
        if rows_changed {
            self.results_signature = signature;
            self.result_ids = results.iter().map(|i| i64::from(i.id)).collect();
            self.main
                .set_results(Rc::new(VecModel::from(results)).into());
            self.visible_icons.clear();
            self.icon_bands.clear();
        }
        rows_changed
    }

    fn evaluate(&mut self) {
        self.eval_debounce_timer.stop();
        let mut signals = platform::collect_signals(&self.settings, &mut self.protection_cache);
        signals.auxiliary_open = self.auto_hide_guard().auxiliary_open();
        signals.bypass = self.policy.bypass();
        let hold = signals.hold_release();
        self.apply_protection(decide(signals), Instant::now(), hold);
        self.last_evaluated = Instant::now();
    }

    fn evaluate_suggested(&mut self) {
        const COOLDOWN: Duration = Duration::from_millis(120);
        if let Some(remaining) = eval_throttle_remaining(self.last_evaluated.elapsed(), COOLDOWN) {
            if !self.eval_debounce_timer.running() {
                let sink = self.events.clone();
                self.eval_debounce_timer.start(
                    slint::TimerMode::SingleShot,
                    remaining,
                    move || {
                        sink.send(AppEvent::EvaluateProtection);
                    },
                );
            }
            return;
        }
        self.evaluate();
    }

    fn sync_summon_inputs(&mut self) {
        let recording = self
            .settings_ui
            .as_ref()
            .is_some_and(|ui| ui.get_recording_hotkey() || ui.get_recording_pin_shortcut());
        self.hotkey.set_enabled(
            &self.settings.hotkey,
            self.settings.hotkey_enabled && self.policy.hotkey_enabled() && !recording,
        );
        let hook_allowed = self.policy.hotkey_enabled() && !recording;
        self.mouse_hook.configure(platform::HookConfig {
            enabled: self.settings.middle_click_summon && hook_allowed,
            long_press: self.settings.middle_click_long_press,
            desktop_taskbar_only: self.settings.middle_click_scope
                == Settings::MIDDLE_CLICK_SCOPE_DESKTOP_TASKBAR,
        });
    }

    fn apply_protection(&mut self, signal: Protection, now: Instant, hold: bool) {
        let previous = self.policy.protection();
        let changed = self.policy.update(signal, now, hold);
        if changed {
            raptim::diagnostics::protection(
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
            if previous == Protection::Normal {
                self.save_window(true);
                self.phase.enter_protection(
                    self.main.window().is_visible(),
                    self.settings.effective_edge_hide(),
                    self.main.get_pinned(),
                    None,
                );
            }
            self.hide_windows();
            self.quitting = false;
        } else if changed
            && previous != Protection::Normal
            && self.policy.protection() == Protection::Normal
        {
            self.restore_protected_edge();
            let deferred = self.notices.borrow_mut().take();
            if !deferred.is_empty() {
                self.main.set_status(deferred.into());
            }
        }
        self.sync_poll_timer();
    }

    fn allowed(&mut self, source: ShowSource) -> bool {
        self.evaluate();
        let ticket = self.policy.ticket();
        let allowed = self.policy.allows(source, ticket);
        if !allowed {
            raptim::diagnostics::protection(
                "blocked",
                &format!("{source:?}"),
                &format!("{:?}", self.policy.protection()),
                &format!("ticket={ticket} current={}", self.policy.ticket()),
            );
        }
        allowed
    }

    fn dismiss_search_state(&mut self) {
        if !self.main.get_search_open() {
            return;
        }
        self.main.set_search_open(false);
        self.main.set_review_selected(false);
        self.main.set_query("".into());
        self.render_search();
        self.update_visible_icons();
        self.main.invoke_restore_grid_focus();
        if self.main.get_batch_mode() {
            self.update_selection_count();
        }
    }

    fn hide_all(&mut self) {
        self.save_window(true);
        self.phase.hide_to_tray();
        self.edge_motion = None;
        self.edge_progress = 0.;
        self.dock_had_focus = false;
        self.dismiss_search_state();
        self.hide_windows();
    }

    fn clear_grid_focus(&self) {
        self.main.set_keyboard_focus(false);
        self.main.set_saved_selection(0);
        if !self.main.get_search_open() {
            self.main.set_selected_id(0);
        }
    }

    fn hide_windows(&mut self) {
        self.clear_grid_focus();
        if let Some(ui) = &self.settings_ui {
            ui.set_recording_hotkey(false);
            ui.set_recording_pin_shortcut(false);
        }
        self.sync_summon_inputs();
        let was_visible = self.main.window().is_visible();
        self.edge_hold.clear();
        self.interaction_timer.stop();
        self.frame_clock.set_active(false);
        windowing::close_popups(self.main.window());
        if let Some(ui) = self.settings_ui.as_ref() {
            windowing::close_popups(ui.window());
        }
        // Keep the viewport warm for re-summoning, including after a search model rebuild.
        if was_visible && self.visible_icons.is_empty() {
            self.update_visible_icons();
        }
        let _ = self.main.hide();
        platform::set_collapsed_appearance(
            self.main.window(),
            raptim::docking::CollapsedAppearance::Normal,
        );
        platform::set_opacity(self.main.window(), 1.);
        platform::topmost(self.main.window(), false);
        if let Some(ui) = self.settings_ui.as_ref() {
            let _ = ui.hide();
            ui.set_topmost_window(false);
            platform::topmost(ui.window(), false);
        }
        if let Some(editor) = &self.editor {
            windowing::close_popups(editor.window.window());
            let _ = editor.window.hide();
            editor.window.set_topmost_window(false);
            platform::topmost(editor.window.window(), false);
        }
        self.icon_cache.retain_pairs(&self.visible_icons);
        self.main.invoke_close_popups();
        self.sync_poll_timer();
    }

    fn detach_dock_for_reposition(&mut self, resize_here: bool) {
        if self.position_restored
            && let Some((actual, work)) = platform::geometry(self.main.window())
        {
            let vis = self
                .phase
                .dock_anchor()
                .map_or(actual, |anchor| anchor.visible);
            let scale = self.main.window().scale_factor().max(0.5);
            self.main_base_logical = Some(windowing::reconcile_base_logical(
                self.main_base_logical,
                vis,
                work,
                scale,
                (320.0, 360.0),
            ));
        }
        self.restore_dock_after_launch = None;
        self.edge_motion = None;
        self.edge_progress = 0.;
        self.edge_hold.clear();
        self.dock_had_focus = false;
        self.focus_hide.reset();
        self.phase.clear_dock_memory();
        if self.main.window().is_visible() {
            self.phase.float_window();
        }
        if resize_here {
            self.sync_dock_overhang_force(true);
        } else {
            // The cursor-screen placement applies the destination monitor's size and minimum.
            self.dock_overhang = None;
            self.main.set_dock_edge(-1);
            self.main.set_dock_overhang(0.);
            self.sync_main_resize_edges();
        }
        self.sync_edge_ui();
        platform::set_opacity(self.main.window(), 1.);
    }

    fn restore_main_position(&mut self) {
        if !self.allowed(ShowSource::Restore) {
            return;
        }
        self.show_main_after_allowed(ShowSource::Restore, false);
        if !self.main.window().is_visible() {
            return;
        }
        self.detach_dock_for_reposition(true);
        platform::finish_edge_motion(self.main.window());
        platform::restore_position(self.main.window());
        platform::decorate(self.main.window());
        self.sync_edge_appearance();
        self.apply_main_topmost(self.wants_topmost());
        self.schedule_interaction();
        self.save_window(true);
        windowing::invalidate(self.main.window());
    }

    fn position_main_for_summon(&mut self, at_cursor: bool) -> bool {
        let base = self.main_base_logical.unwrap_or((396.0, 540.0));
        platform::move_to_cursor_screen(self.main.window(), base, (320.0, 360.0), at_cursor)
    }

    fn show_main(&mut self, source: ShowSource) {
        let silent = std::mem::take(&mut self.silent_startup);
        if !self.allowed(source) {
            // If `--silent` startup collides with an active fullscreen/game protection state,
            // arm protection recovery instead of discarding the docked startup intent.
            if source == ShowSource::Startup
                && silent
                && self.settings.effective_edge_hide()
                && !self.main.get_pinned()
                && let Some(edge) = self
                    .saved_window
                    .edge
                    .and_then(raptim::docking::Edge::from_id)
                && let Some(anchor) = self.anchor_from_saved(edge)
            {
                self.phase
                    .enter_protection(false, true, false, Some(anchor));
                self.sync_poll_timer();
            }
            return;
        }
        self.show_main_after_allowed(source, silent);
    }

    fn show_main_after_allowed(&mut self, source: ShowSource, silent: bool) {
        if source == ShowSource::Startup && silent {
            if self.settings.effective_edge_hide()
                && self
                    .saved_window
                    .edge
                    .and_then(raptim::docking::Edge::from_id)
                    .is_some()
            {
                self.restore_dock_collapsed(None, false);
            }
            return;
        }
        let already_visible =
            self.main.window().is_visible() && platform::is_native_visible(self.main.window());
        let summon_pos = self.settings.effective_summon_position();
        // When docked (including hidden-to-tray with a remembered dock), hotkey and middle-click
        // expand from the docked edge instead of silently erasing docking. Only floating windows
        // follow Center / Cursor summon positioning.
        let has_active_dock =
            self.settings.effective_edge_hide() && self.phase.persisted_edge().is_some();
        let reposition = !has_active_dock
            && matches!(source, ShowSource::Hotkey | ShowSource::MiddleClick)
            && summon_pos != Settings::SUMMON_POSITION_REMEMBER
            && !self.auto_hide_guard().auxiliary_open()
            && !self.drag.is_engaged()
            && !platform::is_sizing(self.main.window());
        let at_cursor = summon_pos == Settings::SUMMON_POSITION_AT_CURSOR;
        let mut positioned = false;
        if reposition && platform::native_ready(self.main.window()) {
            self.detach_dock_for_reposition(false);
            positioned = self.position_main_for_summon(at_cursor);
            if positioned {
                self.position_restored = true;
            }
        }
        if !already_visible
            && !reposition
            && self.position_restored
            && self.settings.effective_edge_hide()
            && self.phase.dock_anchor().is_none()
            && let Some(edge) = self.phase.persisted_edge()
            && let Some(anchor) = self.anchor_from_saved(edge)
        {
            platform::launcher_window(self.main.window());
            let eff_scale = if std::env::var_os("SLINT_SCALE_FACTOR").is_some() {
                self.main.window().scale_factor().max(0.5)
            } else {
                windowing::effective_scale_factor_for_work(
                    anchor.os_scale,
                    self.settings.ui_scale_percent,
                    Some(anchor.work),
                )
            };
            if std::env::var_os("SLINT_SCALE_FACTOR").is_none()
                && (self.main.window().scale_factor() - eff_scale).abs() > 0.001
            {
                self.main.window().dispatch_event(
                    slint::platform::WindowEvent::ScaleFactorChanged {
                        scale_factor: eff_scale,
                    },
                );
            }
            self.phase.dock_at(anchor, false, false);
            self.edge_progress = 0.;
            self.edge_motion = None;
            self.sync_dock_overhang_force(true);
        } else if !already_visible
            && !reposition
            && self.position_restored
            && self.phase.dock_anchor().is_none()
        {
            self.phase.float_window();
        }
        let visible_edge = !reposition
            && self.main.window().is_visible()
            && self.phase.dock_anchor().is_some()
            && (self.edge_progress > 0. || self.edge_motion.is_some());
        if !already_visible {
            if platform::native_ready(self.main.window()) {
                self.apply_main_topmost(self.wants_topmost());
            }
            let should_clamp = self.phase.dock_anchor().is_none();
            if let Err(e) = windowing::show_with_clamp(self.main.window(), should_clamp) {
                self.status(e);
                return;
            }
        }
        self.restore_dock_after_launch = None;
        self.initialize_native_state();
        if reposition && !positioned {
            self.detach_dock_for_reposition(false);
            self.position_main_for_summon(at_cursor);
            self.phase.float_window();
        }
        platform::launcher_window(self.main.window());
        if reposition {
            self.edge_since = Instant::now();
            self.sync_edge_appearance();
            platform::decorate(self.main.window());
            windowing::invalidate(self.main.window());
        } else if visible_edge && !self.auto_hide_guard().auxiliary_open() {
            self.animate_edge(false);
            self.edge_since = Instant::now();
        } else {
            self.user_summon_edge();
            self.sync_dock_geometry();
            windowing::invalidate(self.main.window());
        }
        self.apply_main_topmost(self.edge_motion.is_some() || self.wants_topmost());
        platform::focus(self.main.window());
        self.focus_hide.reset();
        self.schedule_interaction();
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
        if self.settings_open
            && let Some(ui) = self.settings_ui.as_ref()
        {
            ui.set_topmost_window(self.child_topmost());
            let _ = self.show_child_window(
                ui.window(),
                windowing::ChildScale {
                    initial: None,
                    min: app_settings::SETTINGS_MIN_LOGICAL,
                    mode: windowing::ScaleMode::Damped,
                },
            );
        }
        if let Some(editor) = &self.editor {
            editor.window.set_topmost_window(self.child_topmost());
            let _ = self.show_child_window(
                editor.window.window(),
                windowing::ChildScale {
                    initial: None,
                    min: app_editor::EDITOR_MIN_LOGICAL,
                    mode: windowing::ScaleMode::Full,
                },
            );
        }
        self.sync_all_scale_themes();
        if self.visible_icons.is_empty() {
            self.update_visible_icons();
        }
        self.apply_theme();
        self.sync_poll_timer();
    }

    fn launch_elevated(&mut self, id: i64) {
        self.launch_entry(id, true, true);
    }

    fn launch(&mut self, id: i64) {
        self.launch_entry(id, false, false);
    }

    fn launch_entry(&mut self, id: i64, elevated: bool, confirmed_destructive: bool) {
        if self.main.get_busy()
            || self.main.get_browser_blocked()
            || !self.allowed(ShowSource::Hotkey)
        {
            return;
        }
        let Some(entry) = self.entries.iter().find(|e| e.id == id) else {
            return;
        };
        if !confirmed_destructive
            && let Target::SystemAction { action } = entry.target
            && action.is_destructive()
        {
            self.pending_action_entry = id;
            self.main
                .set_confirm_action_name(format!("{} · {}", entry.name, action.label()).into());
            self.main.set_confirm_action_open(true);
            return;
        }
        let mut target = raptim::paths::resolve_for_shell(&entry.target, &self.data_dir);
        if elevated {
            target = match target {
                Target::Program {
                    path,
                    arguments,
                    working_dir,
                    show,
                    ..
                } => Target::Program {
                    path,
                    arguments,
                    working_dir,
                    elevated: true,
                    show,
                },
                Target::Shortcut { path, show } => Target::Program {
                    path,
                    arguments: String::new(),
                    working_dir: String::new(),
                    elevated: true,
                    show,
                },
                _ => {
                    self.status(raptim::i18n::t(
                        "该类型不支持管理员打开",
                        "This target type does not support running as administrator",
                    ));
                    return;
                }
            };
        }
        let release_focus = matches!(target, Target::Keystroke { .. })
            || matches!(target, Target::SystemAction { action } if action.needs_hide_before_run());
        if release_focus {
            if self.phase.dock_anchor().is_some()
                && self.settings.effective_edge_hide()
                && !self.main.get_pinned()
            {
                self.restore_dock_after_launch = self.phase.dock_anchor().cloned();
            } else {
                self.restore_dock_after_launch = None;
            }
            self.hide_all();
        } else if self.settings.hide_after_launch && !self.auto_hide_guard().blocks_launch_hide() {
            self.hide_after_launch_action();
        }
        self.main.set_busy(true);
        self.main.set_status("".into());
        let sink = self.events.clone();
        let settings = self.settings.clone();
        let bypass = self.policy.bypass();
        let cursor_point = platform::cursor();
        std::thread::spawn(move || {
            let failure = if bypass || platform::protection(&settings) == Protection::Normal {
                platform::launch_with_cursor_screen(
                    &target,
                    cursor_point,
                    settings.launch_on_cursor_screen,
                    &settings.protected_apps,
                )
                .err()
                .map(|error| Failure {
                    entry: id,
                    message: error.message(),
                    relocatable: error.relocatable(),
                })
            } else {
                Some(Failure {
                    entry: id,
                    message: raptim::i18n::t(
                        "当前处于全屏或游戏保护，已取消启动",
                        "Launch canceled: fullscreen or Game DND protection active",
                    )
                    .into(),
                    relocatable: false,
                })
            };
            sink.send(AppEvent::LaunchFinished(id, failure));
        });
    }

    fn request_quit(&mut self) {
        if self.importing || !self.pending_files.is_empty() {
            self.status(raptim::i18n::t(
                "正在收录文件，请完成后再退出",
                "Importing files; wait until finished before exiting",
            ));
            return;
        }
        if self.file_dialog_open() {
            self.status(raptim::i18n::t(
                "请先关闭文件选择窗口",
                "Please close the file dialog first",
            ));
            return;
        }
        self.quitting = false;
        if self.editor_dirty() {
            if self.allowed(ShowSource::Editor) {
                let topmost = self.child_topmost();
                let editor = self.editor.as_ref().unwrap();
                editor.window.set_topmost_window(topmost);
                let result = self.show_child_window(
                    editor.window.window(),
                    windowing::ChildScale {
                        initial: None,
                        min: app_editor::EDITOR_MIN_LOGICAL,
                        mode: windowing::ScaleMode::Full,
                    },
                );
                match result {
                    Ok(()) => {
                        editor.window.set_picker_open(false);
                        editor.window.set_icon_picker_open(false);
                        editor.window.set_collection_open(false);
                        editor.window.set_discard_confirm(true);
                        self.quitting = true;
                    }
                    Err(error) => self.status(error),
                }
            }
            return;
        }
        self.save_window(true);
        self.phase.hide_to_tray();
        let _ = slint::quit_event_loop();
    }

    fn report_refresh(&mut self) {
        if self.main.get_category_id() as i64 == self.collection {
            self.remember_view();
        }
        if let Err(e) = self.refresh() {
            self.status(e);
        }
    }

    fn dialog(&mut self, kind: DialogKind) {
        self.dialog_in(kind, self.collection);
    }

    fn dialog_in(&mut self, kind: DialogKind, destination: i64) {
        if self.file_dialog_open() || !self.allowed(ShowSource::Settings) {
            return;
        }
        let folder = match kind {
            DialogKind::EditorTarget => self
                .editor
                .as_ref()
                .is_some_and(|s| s.window.get_kind() == 2),
            DialogKind::RelocateTarget => self.entries.iter().any(|e| {
                e.id == self.relocate_pending && matches!(e.target, Target::Folder { .. })
            }),
            _ => false,
        };
        if kind == DialogKind::AddFiles && self.settings.is_linked_category(destination) {
            self.status(raptim::i18n::t(
                "关联文件夹分类为只读镜像，请直接将文件放入对应文件夹",
                "Linked folder category is a read-only mirror; place files directly in the folder",
            ));
            return;
        }
        if kind == DialogKind::RestoreBackup {
            self.restore_generation = self.restore_generation.wrapping_add(1);
            self.pending_import = None;
            if let Some(ui) = &self.settings_ui {
                ui.set_restore_confirm(false);
            }
        }
        self.file_dialog_kind = Some(kind);
        self.user_summon_edge();
        self.apply_main_topmost(self.wants_topmost());
        self.dialog_collection = destination;
        let initial_dir = matches!(kind, DialogKind::EditorIcon | DialogKind::EditorPeIcon)
            .then(|| self.editor_icon_initial_dir())
            .flatten();
        let sink = self.events.clone();
        std::thread::spawn(move || {
            if kind == DialogKind::AddFiles {
                sink.send(AppEvent::FilesPicked(platform::pick_files()));
                return;
            }
            let path = match kind {
                DialogKind::EditorTarget | DialogKind::RelocateTarget if folder => {
                    platform::pick_folder()
                }
                DialogKind::EditorTarget | DialogKind::RelocateTarget => platform::pick_file(None),
                DialogKind::EditorIcon => platform::pick_file_with_filters(
                    initial_dir.as_deref(),
                    &[
                        (
                            raptim::i18n::t("图标与程序", "Icons & Programs"),
                            &[
                                "png", "jpg", "jpeg", "ico", "exe", "dll", "icl", "cpl", "scr",
                                "ocx", "mun",
                            ],
                        ),
                        (
                            raptim::i18n::t("图片与图标", "Images & Icons"),
                            &["png", "jpg", "jpeg", "ico"],
                        ),
                        (
                            raptim::i18n::t("程序与图标库", "Programs & Icon Libraries"),
                            &["exe", "dll", "icl", "cpl", "scr", "ocx", "mun"],
                        ),
                    ],
                ),
                DialogKind::EditorPeIcon => platform::pick_file_with_filters(
                    initial_dir.as_deref(),
                    &[(
                        raptim::i18n::t("程序与图标库", "Programs & Icon Libraries"),
                        &["exe", "dll", "icl", "cpl", "scr", "ocx", "mun", "ico"],
                    )],
                ),
                DialogKind::ProtectedApp => {
                    platform::pick_file(Some((raptim::i18n::t("程序", "Programs"), &["exe"])))
                }
                DialogKind::BackupDatabase => platform::save_file(
                    Some((raptim::i18n::t("Raptim 备份", "Raptim backup"), &["db"])),
                    "raptim-backup.db",
                ),
                DialogKind::EditorWorkingDir | DialogKind::LinkFolder => platform::pick_folder(),
                DialogKind::RestoreBackup => platform::pick_file(Some((
                    raptim::i18n::t("Raptim 备份", "Raptim backup"),
                    &["db", "json"],
                ))),
                DialogKind::AddFiles => unreachable!(),
            };
            let value = path
                .map(|p| p.to_string_lossy().to_string())
                .unwrap_or_default();
            sink.send(AppEvent::FileSelected { kind, value });
        });
    }

    fn file_selected(&mut self, kind: DialogKind, value: String) -> Result<()> {
        self.file_dialog_kind = None;
        self.restore_topmost_after_dialog();
        self.focus_hide.reset();
        self.edge_since = Instant::now();
        if value.is_empty() {
            return Ok(());
        }
        let path = PathBuf::from(&value);
        match kind {
            DialogKind::EditorIcon | DialogKind::EditorPeIcon => {
                if raptim::icons::is_pe_icon_container(&path) {
                    let auto_apply_single = kind == DialogKind::EditorIcon
                        && self
                            .editor
                            .as_ref()
                            .is_none_or(|s| !s.window.get_icon_picker_open());
                    self.load_pe_icons_in_picker(path, auto_apply_single);
                    return Ok(());
                }
                let icon = raptim::icons::from_file(&path)?;
                self.icon_epoch += 1;
                self.icon_pending = false;
                if let Some(session) = &mut self.editor {
                    session.window.set_entry_icon(raptim::icons::display(&icon));
                    session.icon = icon;
                    session.icon_attempted = true;
                }
                self.close_icon_picker();
            }
            DialogKind::AddFiles => unreachable!(),
            DialogKind::EditorTarget => {
                if let Some(session) = &self.editor {
                    session.window.set_target(value.into());
                    if session.window.get_entry_name().is_empty() {
                        session.window.set_entry_name(
                            path.file_stem()
                                .unwrap_or_default()
                                .to_string_lossy()
                                .to_string()
                                .into(),
                        );
                    }
                    let is_shortcut = path.extension().is_some_and(|e| {
                        e.eq_ignore_ascii_case("lnk") || e.eq_ignore_ascii_case("url")
                    });
                    if !session.window.get_editing() {
                        let detected = if path.is_dir() {
                            2
                        } else if is_shortcut {
                            4
                        } else if path.extension().is_some_and(|e| {
                            e.eq_ignore_ascii_case("exe")
                                || e.eq_ignore_ascii_case("bat")
                                || e.eq_ignore_ascii_case("cmd")
                                || e.eq_ignore_ascii_case("msi")
                                || e.eq_ignore_ascii_case("com")
                        }) {
                            0
                        } else {
                            1
                        };
                        session.window.set_kind(detected);
                    } else if is_shortcut {
                        session.window.set_kind(4);
                    }
                }
                self.extract_editor_icon();
            }
            DialogKind::EditorWorkingDir => {
                if let Some(session) = &self.editor {
                    session.window.set_working_dir(value.into());
                }
            }
            DialogKind::LinkFolder => {
                let category_id = self.dialog_collection;
                if !self
                    .collections
                    .iter()
                    .any(|c| c.id == category_id && c.parent_id.is_some())
                {
                    return Ok(());
                }
                let mut stored = value;
                if self.settings.relative_paths
                    && let Ok(Target::Folder { path: rel }) = raptim::paths::convert_target(
                        &Target::Folder {
                            path: stored.clone(),
                        },
                        &self.data_dir,
                        true,
                    )
                {
                    stored = rel;
                }
                let already_linked = self.settings.is_linked_category(category_id);
                let existing_count = self
                    .entries
                    .iter()
                    .filter(|e| e.collection_id == category_id)
                    .count();
                if already_linked || existing_count == 0 {
                    let changed = self.settings.linked_folder(category_id) != Some(stored.as_str());
                    self.apply_linked_folder(category_id, stored, already_linked && changed);
                } else {
                    let cat_name = self
                        .collections
                        .iter()
                        .find(|c| c.id == category_id)
                        .map(|c| c.name.clone())
                        .unwrap_or_default();
                    self.pending_link_bind = Some((category_id, stored.clone()));
                    self.main.set_confirm_link_name(cat_name.into());
                    self.main.set_confirm_link_path(stored.into());
                    self.main.set_confirm_link_count(existing_count as i32);
                    self.main.set_confirm_link_open(true);
                }
            }
            DialogKind::ProtectedApp => {
                self.add_protected_app(value);
            }
            DialogKind::BackupDatabase => {
                let database = self.data_dir.join("raptim.db");
                let sink = self.events.clone();
                std::thread::spawn(move || {
                    let result = platform::dialogs::write_backup_atomic(&path, &database)
                        .map_err(|error| error.to_string());
                    sink.send(AppEvent::BackupFinished(result));
                });
            }
            DialogKind::RelocateTarget => self.apply_relocate(value)?,
            DialogKind::RestoreBackup => {
                if self.editor.is_some() {
                    return Err(Error::Invalid(
                        raptim::i18n::t(
                            "请先保存或取消项目编辑",
                            "Save or discard the current item edit first",
                        )
                        .into(),
                    ));
                }
                let generation = self.restore_generation;
                let base = self.data_dir.clone();
                let sink = self.events.clone();
                if let Some(ui) = &self.settings_ui {
                    ui.set_status(raptim::i18n::t("正在校验备份…", "Checking backup…").into());
                }
                std::thread::spawn(move || {
                    let result = PreparedRestore::open(&path, &base)
                        .map(Box::new)
                        .map_err(|e| e.to_string());
                    sink.send(AppEvent::RestorePrepared { generation, result });
                });
            }
        }
        Ok(())
    }

    fn queue_files(&mut self, paths: Vec<PathBuf>, collection: i64) -> Result<()> {
        let overflow = self.pending_files.len() + paths.len() > 500;
        // Keep one overflow sentinel item so the worker rejects the entire drop,
        // rather than silently committing its first 500 paths.
        let capacity = 501usize.saturating_sub(self.pending_files.len());
        self.pending_files
            .extend(paths.into_iter().take(capacity).map(|p| (p, collection)));
        self.last_drop = Instant::now();
        self.sync_poll_timer();
        if overflow {
            return Err(Error::Invalid(
                raptim::i18n::t(
                    "每次最多添加 500 项，请分批拖入",
                    "You can add at most 500 items at once; drop in smaller batches",
                )
                .into(),
            ));
        }
        Ok(())
    }

    fn process_files(&mut self) {
        if self.importing
            || self.pending_files.is_empty()
            || self.last_drop.elapsed() < Duration::from_millis(120)
        {
            return;
        }
        self.importing = true;
        self.status(raptim::i18n::t("正在读取文件…", "Reading files…"));
        let paths = std::mem::take(&mut self.pending_files);
        let sink = self.events.clone();
        std::thread::spawn(move || {
            let result = raptim::importing::file_entries(paths).map_err(|e| e.to_string());
            sink.send(AppEvent::FilesReady(result));
        });
    }

    fn restore(&mut self) -> Result<()> {
        if self.file_dialog_open() {
            return Err(Error::Invalid(
                raptim::i18n::t("请先关闭文件选择窗口", "Please close the file dialog first")
                    .into(),
            ));
        }
        if self.importing || !self.pending_files.is_empty() || self.main.get_busy() {
            return Err(Error::Invalid(
                raptim::i18n::t(
                    "请先等待文件收录完成，再恢复数据",
                    "Wait for file import to finish before restoring data",
                )
                .into(),
            ));
        }
        if self.editor.is_some() {
            return Err(Error::Invalid(
                raptim::i18n::t(
                    "请先保存或取消项目编辑",
                    "Save or discard the current item edit first",
                )
                .into(),
            ));
        }
        let Some(data) = self.pending_import.as_ref() else {
            return Ok(());
        };
        let old_hotkey = self.settings.hotkey.clone();
        let old_hotkey_enabled = self.settings.hotkey_enabled;
        self.hotkey
            .configure(
                &data.settings().hotkey,
                data.settings().hotkey_enabled && self.policy.hotkey_enabled(),
            )
            .map_err(Error::Invalid)?;
        if let Err(error) = data.apply(&mut self.store) {
            let _ = self.hotkey.configure(
                &old_hotkey,
                old_hotkey_enabled && self.policy.hotkey_enabled(),
            );
            return Err(error);
        }
        self.data_epoch += 1;
        self.discard_undo();
        self.recent.clear();
        self.browsing.collapsed.clear();
        self.broken_generation = self.broken_generation.wrapping_add(1);
        self.discover_generation = self.discover_generation.wrapping_add(1);
        self.main.set_confirm_delete(false);
        self.main.set_collection_delete(false);
        self.main.set_confirm_action_open(false);
        self.main.set_confirm_link_open(false);
        self.main.set_conversion_open(false);
        self.main.set_discover_open(false);
        self.main.set_broken_open(false);
        self.main.set_relocate_open(false);
        self.main.set_inline_kind(0);
        self.main.set_drop_hover(false);
        self.main.invoke_close_popups();
        self.dismiss_search_state();
        self.main.set_selected_id(0);
        self.delete_collection_id = 0;
        self.delete_destinations.clear();
        self.inline_id = 0;
        self.relocate_pending = 0;
        self.pending_action_entry = 0;
        self.restore_dock_after_launch = None;
        self.conversion_preview = None;
        self.scope_selection.clear();
        self.clear_batch();
        self.browsing.views.clear();
        self.browsing.group_categories.clear();
        let previous_settings = self.settings.clone();
        self.settings = self.store.settings()?;
        raptim::paths::resolve_protected_apps(&mut self.settings, &self.data_dir);
        self.sync_main_settings();
        self.refresh()?;
        self.reconcile_settings(&previous_settings);
        self.sync_settings_ui();
        platform::invalidate_system_dark_mode();
        self.apply_theme();
        self.pending_import = None;
        self.pending_link_bind = None;
        self.linked_sync_inflight.clear();
        self.linked_sync_last.clear();
        self.linked_sync_gen.clear();
        self.sync_all_linked_categories();
        if let Some(ui) = self.settings_ui.as_ref() {
            ui.set_restore_confirm(false);
            ui.set_status(raptim::i18n::t("已恢复", "Restored").into());
        }
        self.evaluate();
        Ok(())
    }

    fn should_poll_tick(&self) -> bool {
        self.main.window().is_visible()
            || self
                .settings_ui
                .as_ref()
                .is_some_and(|ui| ui.window().is_visible())
            || self
                .editor
                .as_ref()
                .is_some_and(|e| e.window.window().is_visible())
            || self.policy.protection() != Protection::Normal
            || self.phase.is_waiting_hover_after_protection()
            || self.phase.has_protection_resume()
    }

    fn needs_poll_timer(&self) -> bool {
        self.should_poll_tick() || !self.pending_files.is_empty() || self.window_candidate.is_some()
    }

    fn sync_poll_timer(&self) {
        if self.needs_poll_timer() {
            if self.poll_timer.running() {
                return;
            }
            let weak = self.weak_self.clone();
            self.poll_timer.start(
                slint::TimerMode::Repeated,
                Duration::from_millis(500),
                move || {
                    if let Some(app) = weak.upgrade()
                        && let Ok(mut s) = app.try_borrow_mut()
                    {
                        if s.should_poll_tick() {
                            s.evaluate();
                        }
                        if s.main.window().is_visible()
                            && s.settings.effective_edge_hide()
                            && s.phase.is_collapsed()
                            && s.edge_motion.is_none()
                            && !s.drag.is_engaged()
                            && s.policy.allows(ShowSource::Restore, s.policy.ticket())
                        {
                            s.sync_dock_geometry();
                        }
                        if !s.pending_files.is_empty() {
                            s.process_files();
                        }
                        s.save_window(false);
                        s.sync_poll_timer();
                    }
                },
            );
        } else if self.poll_timer.running() {
            self.poll_timer.stop();
        }
    }

    fn toggle_summon_visibility(&mut self, source: ShowSource) {
        let can_toggle_off = self.main.window().is_visible()
            && !self.phase.is_collapsed()
            && self.edge_progress == 0.
            && self.edge_motion.is_none()
            && platform::window_active(self.main.window())
            && platform::is_native_visible(self.main.window())
            && self.editor.is_none()
            && !self.settings_open
            && !self.file_dialog_open()
            && !self.main.get_interacting()
            && self.main.get_inline_kind() == 0;
        if can_toggle_off {
            if self.phase.dock_anchor().is_some()
                && self.settings.effective_edge_hide()
                && !self.main.get_pinned()
            {
                self.collapse_docked_edge();
            } else {
                self.hide_all();
            }
        } else {
            self.show_main(source);
        }
    }

    fn step_group(&mut self, step: i32) {
        if !self.finish_inline() {
            return;
        }
        let groups: Vec<i64> = self
            .collections
            .iter()
            .filter(|c| c.parent_id.is_none())
            .map(|c| c.id)
            .collect();
        if groups.len() <= 1 {
            return;
        }
        let current = groups.iter().position(|&g| g == self.group).unwrap_or(0);
        let next = if step >= 0 {
            (current + 1) % groups.len()
        } else {
            (current + groups.len() - 1) % groups.len()
        };
        let group = groups[next];
        self.remember_view();
        self.browsing.anchor = None;
        self.group = group;
        self.collection = self
            .browsing
            .group_categories
            .get(&group)
            .copied()
            .unwrap_or(group);
        self.main.set_keyboard_focus(false);
        if let Err(e) = self.rebuild_navigation() {
            self.status(e);
        }
        self.sync_visible_linked_categories(false);
    }

    fn step_category(&mut self, step: i32) {
        if !self.finish_inline() {
            return;
        }
        let mut ordered = Vec::new();
        for group in self.collections.iter().filter(|c| c.parent_id.is_none()) {
            for cat in self
                .collections
                .iter()
                .filter(|c| c.parent_id == Some(group.id))
            {
                ordered.push((group.id, cat.id));
            }
        }
        if ordered.len() <= 1 {
            return;
        }
        let current = ordered
            .iter()
            .position(|&(g, c)| g == self.group && c == self.collection)
            .unwrap_or(0);
        let next = if step >= 0 {
            (current + 1) % ordered.len()
        } else {
            (current + ordered.len() - 1) % ordered.len()
        };
        let (group, category) = ordered[next];
        self.remember_view();
        self.browsing.anchor = None;
        self.group = group;
        self.collection = category;
        self.browsing.group_categories.insert(group, category);
        self.main.set_keyboard_focus(false);
        if let Err(e) = self.rebuild_navigation() {
            self.status(e);
        }
        self.sync_visible_linked_categories(false);
    }

    fn handle_linked_folder_action(&mut self, cat_id: i64, action: i32) {
        if !self
            .collections
            .iter()
            .any(|c| c.id == cat_id && c.parent_id.is_some())
        {
            return;
        }
        match action {
            0 => {
                if self.editor.is_some() {
                    self.status(raptim::i18n::t(
                        "请先完成项目编辑",
                        "Finish editing the item first",
                    ));
                    return;
                }
                self.dialog_in(DialogKind::LinkFolder, cat_id);
            }
            1 => {
                self.sync_linked_category(cat_id, true);
            }
            2 => {
                let Some(raw) = self.settings.linked_folder(cat_id) else {
                    return;
                };
                let abs = raptim::paths::absolute(raw, &self.data_dir);
                let sink = self.events.clone();
                std::thread::spawn(move || {
                    if let Err(e) = platform::launch(&Target::Folder {
                        path: abs.to_string_lossy().into_owned(),
                    }) {
                        sink.send(AppEvent::Native(
                            platform::NativeSignal::StatusMessage(e.message()),
                            0,
                        ));
                    }
                });
            }
            3 => {
                if self.editor.is_some() {
                    self.status(raptim::i18n::t(
                        "请先完成项目编辑",
                        "Finish editing the item first",
                    ));
                    return;
                }
                if !self.settings.is_linked_category(cat_id) {
                    return;
                }
                match self.store.set_linked_folder(cat_id, None, true) {
                    Ok(mut settings) => {
                        raptim::paths::resolve_protected_apps(&mut settings, &self.data_dir);
                        self.settings = settings;
                        self.invalidate_linked_sync(cat_id);
                        self.discard_undo();
                        self.sync_settings_ui();
                        self.report_refresh();
                        self.status(raptim::i18n::t(
                            "已取消文件夹关联并清空镜像列表（原文件保留）",
                            "Folder link removed and mirrored list cleared (original files untouched)",
                        ));
                    }
                    Err(e) => self.status(e),
                }
            }
            _ => {}
        }
    }

    fn next_linked_sync_gen(&mut self, collection_id: i64) -> u64 {
        self.linked_sync_seq = self.linked_sync_seq.wrapping_add(1);
        let generation = self.linked_sync_seq;
        self.linked_sync_gen.insert(collection_id, generation);
        generation
    }

    fn invalidate_linked_sync(&mut self, collection_id: i64) {
        self.linked_sync_seq = self.linked_sync_seq.wrapping_add(1);
        self.linked_sync_gen.remove(&collection_id);
        self.linked_sync_inflight.remove(&collection_id);
        self.linked_sync_last.remove(&collection_id);
    }

    fn prune_linked_sync_state(&mut self) {
        self.linked_sync_inflight
            .retain(|id| self.settings.is_linked_category(*id));
        self.linked_sync_last
            .retain(|id, _| self.settings.is_linked_category(*id));
        self.linked_sync_gen
            .retain(|id, _| self.settings.is_linked_category(*id));
        if let Some((cat_id, _)) = &self.pending_link_bind
            && !self
                .collections
                .iter()
                .any(|c| c.id == *cat_id && c.parent_id.is_some())
        {
            self.pending_link_bind = None;
            self.main.set_confirm_link_open(false);
        }
    }

    fn apply_linked_folder(&mut self, cat_id: i64, path: String, clear_existing: bool) {
        match self
            .store
            .set_linked_folder(cat_id, Some(path), clear_existing)
        {
            Ok(mut settings) => {
                raptim::paths::resolve_protected_apps(&mut settings, &self.data_dir);
                self.settings = settings;
                self.invalidate_linked_sync(cat_id);
                self.discard_undo();
                self.browsing.selected.retain(|id| {
                    self.icon_index
                        .get(id)
                        .and_then(|slot| self.entries.get(slot.index))
                        .is_some_and(|e| e.collection_id != cat_id)
                });
                self.sync_settings_ui();
                self.report_refresh();
                self.sync_linked_category(cat_id, true);
            }
            Err(e) => self.status(e),
        }
    }

    fn sync_linked_category(&mut self, collection_id: i64, manual: bool) {
        const COOLDOWN: Duration = Duration::from_millis(1500);
        let Some(raw_path) = self
            .settings
            .linked_folder(collection_id)
            .map(str::to_owned)
        else {
            return;
        };
        if self.linked_sync_inflight.contains(&collection_id) {
            return;
        }
        let now = Instant::now();
        if !manual
            && self
                .linked_sync_last
                .get(&collection_id)
                .is_some_and(|prev| now.duration_since(*prev) < COOLDOWN)
        {
            return;
        }
        let epoch = self.data_epoch;
        let generation = self.next_linked_sync_gen(collection_id);
        self.linked_sync_inflight.insert(collection_id);
        self.linked_sync_last.insert(collection_id, now);
        let abs_dir = raptim::paths::absolute(&raw_path, &self.data_dir);
        let relative_base = self.settings.relative_paths.then(|| self.data_dir.clone());
        let sink = self.events.clone();
        std::thread::spawn(move || {
            let result = raptim::importing::scan_linked_folder(
                &abs_dir,
                collection_id,
                relative_base.as_deref(),
            )
            .map_err(|e| e.to_string());
            sink.send(AppEvent::LinkedFolderScanned {
                epoch,
                generation,
                collection_id,
                path: raw_path,
                manual,
                result,
            });
        });
    }

    fn sync_visible_linked_categories(&mut self, manual: bool) {
        if self.settings.linked_folders.is_empty() {
            return;
        }
        if self.settings.hide_category_rail {
            let targets: Vec<i64> = self
                .collections
                .iter()
                .filter(|c| {
                    c.parent_id == Some(self.group)
                        && self.settings.is_linked_category(c.id)
                        && !self.browsing.collapsed.contains(&c.id)
                })
                .map(|c| c.id)
                .collect();
            for id in targets {
                self.sync_linked_category(id, manual);
            }
        } else if self.settings.is_linked_category(self.collection) {
            self.sync_linked_category(self.collection, manual);
        }
    }

    fn sync_all_linked_categories(&mut self) {
        if self.settings.linked_folders.is_empty() {
            return;
        }
        let now = Instant::now();
        let epoch = self.data_epoch;
        let links = self.settings.linked_folders.clone();
        let mut jobs = Vec::new();
        for link in links {
            if self.linked_sync_inflight.insert(link.collection_id) {
                let generation = self.next_linked_sync_gen(link.collection_id);
                self.linked_sync_last.insert(link.collection_id, now);
                jobs.push((
                    generation,
                    link.collection_id,
                    link.path.clone(),
                    raptim::paths::absolute(&link.path, &self.data_dir),
                ));
            }
        }
        if jobs.is_empty() {
            return;
        }
        let relative_base = self.settings.relative_paths.then(|| self.data_dir.clone());
        let sink = self.events.clone();
        std::thread::spawn(move || {
            for (generation, collection_id, raw_path, abs_dir) in jobs {
                let result = raptim::importing::scan_linked_folder(
                    &abs_dir,
                    collection_id,
                    relative_base.as_deref(),
                )
                .map_err(|e| e.to_string());
                sink.send(AppEvent::LinkedFolderScanned {
                    epoch,
                    generation,
                    collection_id,
                    path: raw_path,
                    manual: false,
                    result,
                });
            }
        });
    }

    fn finish_linked_folder_scan(
        &mut self,
        epoch: u64,
        generation: u64,
        collection_id: i64,
        path: String,
        manual: bool,
        result: std::result::Result<raptim::importing::ScannedFolder, String>,
    ) {
        if !linked_sync_matches(
            self.data_epoch,
            epoch,
            self.linked_sync_gen.get(&collection_id).copied(),
            generation,
        ) {
            return;
        }
        self.linked_sync_inflight.remove(&collection_id);
        if self.settings.linked_folder(collection_id) != Some(path.as_str()) {
            return;
        }
        let viewing = if self.settings.hide_category_rail {
            self.collections
                .iter()
                .any(|c| c.id == collection_id && c.parent_id == Some(self.group))
        } else {
            self.collection == collection_id
        };
        match result {
            Ok(scanned) => match self
                .store
                .sync_linked_folder_entries(collection_id, &scanned.entries)
            {
                Ok(report) => {
                    let added_count = report.added.len();
                    let removed_count = report.removed;
                    let updated_count = report.updated;
                    let changed = added_count > 0
                        || removed_count > 0
                        || updated_count > 0
                        || report.reordered;
                    if changed {
                        self.report_refresh();
                        if !report.added.is_empty() {
                            self.fill_icons(report.added);
                        }
                    }
                    if scanned.truncated && (manual || viewing) {
                        self.status(raptim::i18n::t(
                            "关联文件夹项目超过 500 项，仅同步前 500 项",
                            "Linked folder exceeds 500 items; only the first 500 are synced",
                        ));
                    } else if manual {
                        self.status(if added_count == 0
                            && removed_count == 0
                            && updated_count == 0
                        {
                            raptim::i18n::t("关联文件夹已是最新", "Linked folder is up to date")
                                .to_string()
                        } else if added_count == 0 && removed_count == 0 {
                            if raptim::i18n::is_en() {
                                format!("Folder synced: {updated_count} updated")
                            } else {
                                format!("已同步文件夹：更新 {updated_count} 项")
                            }
                        } else if updated_count > 0 {
                            if raptim::i18n::is_en() {
                                format!(
                                    "Folder synced: +{added_count} added, -{removed_count} removed, {updated_count} updated"
                                )
                            } else {
                                format!(
                                    "已同步文件夹：新增 {added_count} 项，移除 {removed_count} 项，更新 {updated_count} 项"
                                )
                            }
                        } else if raptim::i18n::is_en() {
                            format!("Folder synced: +{added_count} added, -{removed_count} removed")
                        } else {
                            format!("已同步文件夹：新增 {added_count} 项，移除 {removed_count} 项")
                        });
                    }
                }
                Err(e) => {
                    if manual || viewing {
                        self.status(e);
                    }
                }
            },
            Err(err) => {
                if manual || viewing {
                    self.status(format!(
                        "{}{err}",
                        raptim::i18n::t("无法读取关联文件夹：", "Cannot read linked folder: ")
                    ));
                }
            }
        }
    }
}

fn run() -> std::result::Result<(), Box<dyn std::error::Error>> {
    raptim::i18n::apply_language_mode(raptim::i18n::LANGUAGE_SYSTEM);
    let mut data_dir = None;
    let mut portable = false;
    let mut silent = false;
    let mut args = std::env::args_os().skip(1);
    while let Some(arg) = args.next() {
        if arg == "--data-dir" {
            data_dir = Some(PathBuf::from(args.next().ok_or(raptim::i18n::t(
                "--data-dir 需要目录",
                "--data-dir requires a directory",
            ))?));
        } else if arg == "--portable" {
            portable = true;
        } else if arg == "--silent" {
            silent = true;
        } else {
            return Err(format!(
                "{}: {}",
                raptim::i18n::t("未知参数", "Unknown argument"),
                arg.to_string_lossy()
            )
            .into());
        }
    }
    if portable && data_dir.is_some() {
        return Err(raptim::i18n::t(
            "--portable 与 --data-dir 不能同时使用",
            "--portable and --data-dir cannot be used together",
        )
        .into());
    }
    run_at_with_mode(
        match data_dir {
            Some(path) => path,
            None => std::env::current_exe()?
                .parent()
                .ok_or(raptim::i18n::t(
                    "无法确定程序目录",
                    "Unable to determine application directory",
                ))?
                .to_path_buf(),
        },
        silent,
    )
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

fn run_at_with_mode(
    data_dir: PathBuf,
    silent_startup: bool,
) -> std::result::Result<(), Box<dyn std::error::Error>> {
    std::fs::create_dir_all(&data_dir)?;
    let data_dir = data_dir.canonicalize()?;
    raptim::diagnostics::attach(&data_dir);
    std::panic::set_hook(Box::new(|info| {
        let location = info.location().map_or_else(
            || raptim::i18n::t("<未知位置>", "<unknown location>").into(),
            |l| format!("{}:{}", l.file(), l.line()),
        );
        let payload = info
            .payload()
            .downcast_ref::<&str>()
            .map(|s| s.to_string())
            .or_else(|| info.payload().downcast_ref::<String>().cloned())
            .unwrap_or_else(|| raptim::i18n::t("<非字符串 panic>", "<non-string panic>").into());
        eprintln!("panic at {location}: {payload}");
        raptim::diagnostics::error("panic", &format!("{location} {payload}"));
        platform::error_message_box(
            raptim::i18n::t("Raptim 运行中断", "Raptim stopped unexpectedly"),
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
    raptim::paths::resolve_protected_apps(&mut settings, &data_dir);
    windowing::set_ui_scale_percent(settings.ui_scale_percent);
    raptim::i18n::apply_language_mode(settings.language);
    raptim::diagnostics::set_protection_log(settings.protection_log);
    let saved_window = store.window_state()?;
    let selector = slint::BackendSelector::new()
        .backend_name("winit".into())
        .renderer_name("software".into())
        .with_winit_window_attributes_hook(|attributes| {
            use slint::winit_030::winit::{
                platform::windows::{CornerPreference, WindowAttributesExtWindows},
                window::WindowButtons,
            };
            attributes
                .with_decorations(false)
                .with_transparent(false)
                .with_enabled_buttons(WindowButtons::CLOSE)
                .with_skip_taskbar(true)
                .with_drag_and_drop(false)
                .with_undecorated_shadow(false)
                .with_corner_preference(CornerPreference::Round)
                .with_border_color(None)
        });
    selector.select()?;
    let main = MainWindow::new()?;
    main.global::<I18n>().set_en(raptim::i18n::is_en());
    App::sync_theme_scale_for(
        main.window(),
        &main.global::<Theme>(),
        windowing::ScaleMode::Full,
    );
    let mut policy = DisplayPolicy::default();
    let signals = platform::collect_signals(&settings, &mut platform::ProtectionCache::default());
    policy.update(decide(signals), Instant::now(), signals.hold_release());
    let native_epoch = Arc::new(AtomicU64::new(policy.ticket()));
    let (events_tx, events_rx) = std::sync::mpsc::channel();
    let events = EventSink::new(events_tx, main.as_weak());
    let epoch = native_epoch.clone();
    let notify_sink = events.clone();
    let notify: platform::Notify = Arc::new(move |signal| {
        let ticket = epoch.load(Ordering::SeqCst);
        notify_sink.send(AppEvent::Native(signal, ticket));
    });
    let hotkey = platform::Hotkey::new(
        notify.clone(),
        settings.hotkey_enabled && policy.hotkey_enabled(),
        &settings.hotkey,
    )
    .map_err(Error::Invalid)?;
    let mut mouse_hook = platform::MouseHook::new(notify.clone());
    mouse_hook.configure(platform::HookConfig {
        enabled: settings.middle_click_summon && policy.hotkey_enabled(),
        long_press: settings.middle_click_long_press,
        desktop_taskbar_only: settings.middle_click_scope
            == Settings::MIDDLE_CLICK_SCOPE_DESKTOP_TASKBAR,
    });
    #[cfg(debug_assertions)]
    eprintln!("hotkey worker ready");
    instance.listen(notify.clone());
    let foreground = platform::ForegroundWatch::new(notify.clone()).map_err(Error::Invalid)?;
    let frame_clock = platform::FrameClock::new(notify.clone()).map_err(Error::Invalid)?;
    let tray = platform::Tray::new(notify).map_err(Error::Invalid)?;
    #[cfg(debug_assertions)]
    eprintln!("tray ready");
    let groups_model = Rc::new(VecModel::<NavItem>::default());
    let categories_model = Rc::new(VecModel::<NavItem>::default());
    main.set_groups(groups_model.clone().into());
    main.set_categories(categories_model.clone().into());
    let cache_sink = events.clone();
    let initial_dock = saved_window.edge.and_then(raptim::docking::Edge::from_id);
    let app = Rc::new(RefCell::new(App {
        events: events.clone(),
        events_rx,
        editor_generation: 0,
        batch_expanded: Default::default(),
        editor_expanded: Default::default(),
        external_drop: None,
        main: main.clone_strong(),
        weak_self: Default::default(),
        interaction_timer: Default::default(),
        poll_timer: Default::default(),
        eval_debounce_timer: Default::default(),
        frame_clock,
        position_restored: false,
        store,
        data_dir,
        collections: vec![],
        entries: vec![],
        settings,
        policy,
        protection_cache: Default::default(),
        native_epoch,
        hotkey,
        mouse_hook,
        _foreground: foreground,
        tray,
        last_evaluated: Instant::now(),
        notices: Default::default(),
        _instance: instance,
        initial: Some(initial),
        data_epoch: 0,
        group: saved_window.group,
        collection: saved_window.category,
        main_base_logical: saved_window
            .valid_geometry()
            .then_some((saved_window.width, saved_window.height)),
        settings_base_logical: app_settings::SETTINGS_DEFAULT_LOGICAL,
        editor_base_logical: app_editor::EDITOR_DEFAULT_LOGICAL,
        browsing: raptim::session::Browsing {
            collapsed: saved_window.collapsed.clone(),
            ..Default::default()
        },
        saved_window,
        window_candidate: None,
        section_counts: HashMap::new(),
        recent: Vec::new(),
        drop_preview: None,
        editor: None,
        installed_apps: Vec::new(),
        settings_ui: None,
        settings_open: false,
        settings_page: 0,
        update_check_generation: 0,
        update_release_url: None,
        update_notice_timer: Default::default(),
        phase: raptim::session::MainWindowPhase::hidden(initial_dock),
        drag: raptim::session::DragState::Idle,
        was_sizing: false,
        resize_grace_until: None,
        dock_overhang: None,
        restore_dock_after_launch: None,
        collapsed_far: false,
        dock_had_focus: false,
        edge_progress: 0.,
        edge_motion: None,
        focus_hide: Default::default(),
        edge_hold: Default::default(),
        edge_since: Instant::now(),
        search_index: Default::default(),
        search_dirty: true,
        icon_cache: raptim::icons::Cache::new(move || {
            cache_sink.send(AppEvent::ViewportChanged);
        }),
        icon_index: Default::default(),
        has_icon: Default::default(),
        icon_revs: Default::default(),
        icon_rev_counter: 1,
        icon_rows_dirty: false,
        visible_icons: Default::default(),
        items_signature: Default::default(),
        results_signature: Default::default(),
        groups_model,
        categories_model,
        grid_ids: Default::default(),
        grid_layout: Default::default(),
        grid_row_window: (0, 0),
        grid_linked_snapshot: Vec::new(),
        fold_anchor: None,
        linked_sync_inflight: HashSet::new(),
        linked_sync_last: HashMap::new(),
        linked_sync_gen: HashMap::new(),
        linked_sync_seq: 0,
        pending_link_bind: None,
        result_ids: Default::default(),
        icon_bands: Default::default(),
        collection_ids: Default::default(),
        collection_names: Default::default(),
        eligible: None,
        scope_selection: Default::default(),
        conversion_preview: None,
        inline_id: 0,
        delete_destinations: Vec::new(),
        delete_collection_id: 0,
        relocate_pending: 0,
        pending_action_entry: 0,
        pending_import: None,
        restore_generation: 0,
        quitting: false,
        file_dialog_kind: None,
        dialog_collection: 0,
        pending_files: vec![],
        last_drop: Instant::now(),
        importing: false,
        icon_epoch: 0,
        icon_pending: false,
        saving_editor: false,
        silent_startup,
        discovered_apps: Vec::new(),
        discovered_checked: Vec::new(),
        discover_generation: 0,
        discover_collection: 0,
        broken_generation: 0,
        broken_items: Vec::new(),
    }));
    app.borrow_mut().weak_self = Rc::downgrade(&app);
    {
        let weak = Rc::downgrade(&app);
        let sink = events.clone();
        let retry_pending = Rc::new(std::cell::Cell::new(false));
        let flush_ui = main.as_weak();
        main.on_flush_events(move || {
            let Some(app) = weak.upgrade() else {
                return;
            };
            let retry_flag = Rc::clone(&retry_pending);
            loop {
                let Ok(mut state) = app.try_borrow_mut() else {
                    if !retry_flag.replace(true) {
                        let retry = weak.clone();
                        let retry_flag = Rc::clone(&retry_flag);
                        let retry_ui = flush_ui.clone();
                        slint::Timer::single_shot(Duration::ZERO, move || {
                            retry_flag.set(false);
                            if retry.upgrade().is_some()
                                && let Some(ui) = retry_ui.upgrade()
                            {
                                ui.invoke_flush_events();
                            }
                        });
                    }
                    break;
                };
                match state.events_rx.try_recv() {
                    Ok(event) => state.handle_event(event),
                    Err(std::sync::mpsc::TryRecvError::Empty)
                    | Err(std::sync::mpsc::TryRecvError::Disconnected) => {
                        sink.mark_flushed();
                        match state.events_rx.try_recv() {
                            Ok(event) => {
                                sink.mark_scheduled();
                                state.handle_event(event);
                            }
                            Err(std::sync::mpsc::TryRecvError::Empty)
                            | Err(std::sync::mpsc::TryRecvError::Disconnected) => break,
                        }
                    }
                }
            }
        });
    }
    macro_rules! bind {
        ($ui:ident, $callback:ident, |$s:ident $(,$arg:ident)*| $body:block) => {{
            let weak = Rc::downgrade(&app);
            $ui.$callback(move |$($arg),*| {
                if let Some(app) = weak.upgrade() {
                    #[allow(unused_mut)]
                    let mut $s = app.borrow_mut();
                    $body
                }
            });
        }};
    }
    bind!(main, on_search, |s| {
        s.browsing.anchor = None;
        s.main.set_selected_id(0);
        s.render_search();
        if s.main.get_batch_mode() {
            s.update_selection_count();
        }
        s.main.invoke_reveal_result(0);
        s.update_visible_icons();
    });
    bind!(main, on_clear_recent, |s| {
        s.clear_recent();
    });
    main.on_highlight(|name, query| raptim::search::highlight(&name, &query));
    main.on_make_drag(|id| {
        let mut data = slint::DataTransfer::default();
        data.set_user_data(Rc::new(DraggedEntry(i64::from(id))));
        data
    });
    let weak = Rc::downgrade(&app);
    main.on_can_drop(move |data, category| {
        weak.upgrade()
            .is_some_and(|app| app.borrow_mut().preview_drop(&data, i64::from(category)))
    });
    let weak = Rc::downgrade(&app);
    main.on_drop_before(move |data, before, after| {
        let (Some(app), Some(id)) = (weak.upgrade(), dragged_id(&data)) else {
            return false;
        };
        let mut s = app.borrow_mut();
        if !s.main.get_query().is_empty() || s.main.get_busy() || s.main.get_batch_mode() {
            return false;
        }
        let Some(category) = s
            .icon_index
            .get(&i64::from(before))
            .map(|key| s.entries[key.index].collection_id)
        else {
            return false;
        };
        match s.drop_item(id, category, Some((i64::from(before), after))) {
            Ok(placed) => {
                s.main.set_selected_id(placed as i32);
                s.report_refresh();
                true
            }
            Err(e) => {
                s.status(e);
                false
            }
        }
    });
    let grid_columns_pending = Rc::new(std::cell::Cell::new(false));
    let grid_columns_sink = events.clone();
    let grid_columns_weak = Rc::downgrade(&app);
    main.on_grid_columns_changed(move || {
        if grid_columns_pending.replace(true) {
            return;
        }
        let pending = grid_columns_pending.clone();
        let sink = grid_columns_sink.clone();
        let weak = grid_columns_weak.clone();
        slint::Timer::single_shot(Duration::ZERO, move || {
            pending.set(false);
            if let Some(app) = weak.upgrade()
                && let Ok(mut s) = app.try_borrow_mut()
            {
                if s.rebuild_grid_rows() {
                    s.update_visible_icons();
                    s.main.window().request_redraw();
                }
            } else {
                sink.send(AppEvent::GridColumnsChanged);
            }
        });
    });
    {
        let weak = Rc::downgrade(&app);
        main.on_add_in_category(move |cat_id| {
            if let Some(app) = weak.upgrade() {
                app_editor::open_editor_in(&app, 0, Some(i64::from(cat_id)));
            }
        });
    }
    bind!(main, on_batch_toggle_category, |s, cat_id| {
        s.toggle_batch_category(i64::from(cat_id));
    });
    bind!(main, on_fold_category, |s, cat_id| {
        let id = i64::from(cat_id);
        if !s.grid_layout.has_headers || s.main.get_batch_mode() {
            return;
        }
        let expanded = s.browsing.collapsed.remove(&id);
        if !expanded {
            s.browsing.collapsed.insert(id);
        }
        s.fold_anchor = Some(id);
        s.render_items();
        s.fold_anchor = None;
        if expanded && s.settings.is_linked_category(id) {
            s.sync_linked_category(id, false);
        }
    });
    {
        let weak = Rc::downgrade(&app);
        main.on_can_drop_in_category(move |data, cat_id| {
            weak.upgrade()
                .is_some_and(|app| app.borrow_mut().preview_drop(&data, i64::from(cat_id)))
        });
    }
    {
        let weak = Rc::downgrade(&app);
        main.on_drop_in_category(move |data, cat_id| {
            let (Some(app), Some(id)) = (weak.upgrade(), dragged_id(&data)) else {
                return false;
            };
            let mut s = app.borrow_mut();
            if !s.main.get_query().is_empty()
                || s.main.get_busy()
                || s.main.get_batch_mode()
                || cat_id <= 0
            {
                return false;
            }
            let dest = s.category_for(i64::from(cat_id));
            match s.drop_item(id, dest, None) {
                Ok(placed) => {
                    s.main.set_selected_id(placed as i32);
                    s.report_refresh();
                    true
                }
                Err(e) => {
                    s.status(e);
                    false
                }
            }
        });
    }
    bind!(main, on_add_files, |s| {
        s.dialog(DialogKind::AddFiles);
    });
    bind!(main, on_choose_group, |s, id| {
        if !s.finish_inline() {
            return;
        }
        s.remember_view();
        s.browsing.anchor = None;
        s.group = i64::from(id);
        s.collection = s
            .browsing
            .group_categories
            .get(&s.group)
            .copied()
            .unwrap_or(s.group);
        if let Err(e) = s.rebuild_navigation() {
            s.status(e);
        }
        s.sync_visible_linked_categories(false);
    });
    bind!(main, on_choose_category, |s, id| {
        if !s.finish_inline() {
            return;
        }
        s.remember_view();
        s.browsing.anchor = None;
        s.collection = s.category_for(i64::from(id));
        if let Err(e) = s.rebuild_navigation() {
            s.status(e);
        }
        s.sync_visible_linked_categories(false);
    });
    {
        let weak = Rc::downgrade(&app);
        main.on_pointer_click(move |id, twice| {
            let Some(app) = weak.upgrade() else {
                return;
            };
            let ui = app.borrow().main.clone_strong();
            if ui.get_busy() || ui.get_browser_blocked() {
                return;
            }
            let modifiers = platform::key_modifiers();
            let multi = modifiers & 6 != 0;
            if multi && !ui.get_batch_mode() {
                let is_linked = {
                    let s = app.borrow();
                    s.icon_index
                        .get(&i64::from(id))
                        .and_then(|slot| s.entries.get(slot.index))
                        .is_some_and(|e| s.settings.is_linked_category(e.collection_id))
                };
                if is_linked {
                    return;
                }
                ui.invoke_batch_start();
                if !ui.get_batch_mode() {
                    return;
                }
                if modifiers & 4 != 0 && ui.get_selected_id() != 0 {
                    app.borrow_mut().browsing.anchor = Some(i64::from(ui.get_selected_id()));
                }
            }
            ui.set_selected_id(id);
            if !ui.get_search_open() {
                ui.set_keyboard_focus(ui.get_batch_mode() || (ui.get_double_click() && !twice));
            }
            if ui.get_batch_mode() || !ui.get_double_click() || twice {
                ui.invoke_launch(id);
            }
        });
    }
    bind!(main, on_launch, |s, id| {
        if s.main.get_browser_blocked()
            || !s.displayed_ids().contains(&i64::from(id))
            || !s.finish_inline()
        {
            return;
        }
        if s.main.get_batch_mode() {
            let entry_linked = s
                .icon_index
                .get(&i64::from(id))
                .and_then(|slot| s.entries.get(slot.index))
                .is_some_and(|e| s.settings.is_linked_category(e.collection_id));
            if entry_linked {
                return;
            }
            let selectable: Vec<i64> = s
                .displayed_ids()
                .iter()
                .copied()
                .filter(|eid| {
                    s.icon_index
                        .get(eid)
                        .and_then(|slot| s.entries.get(slot.index))
                        .is_some_and(|e| !s.settings.is_linked_category(e.collection_id))
                })
                .collect();
            s.browsing.toggle(
                i64::from(id),
                platform::key_modifiers() & 4 != 0,
                &selectable,
            );
            s.refresh_review();
            s.update_selection();
        } else {
            if !s.main.get_keyboard_focus() && !s.main.get_search_open() {
                s.main.set_selected_id(0);
            }
            s.launch(i64::from(id));
        }
    });
    bind!(main, on_relocate, |s| {
        s.begin_relocate();
    });
    bind!(main, on_move, |s, id, direction| {
        if let Err(e) = s.store.move_entry(i64::from(id), direction) {
            s.status(e);
        }
        s.report_refresh();
    });
    bind!(main, on_remove, |s, id| {
        if !s.displayed_ids().contains(&i64::from(id)) {
            return;
        }
        if s.editor
            .as_ref()
            .is_some_and(|e| e.original.id == i64::from(id))
        {
            s.status(raptim::i18n::t(
                "请先关闭此项目的编辑窗口",
                "Close the editor window for this item first",
            ));
        } else {
            if let Err(e) = s.remove_items(&[i64::from(id)]) {
                s.status(e);
                return;
            }
            s.main.set_selected_id(0);
            s.report_refresh();
        }
    });
    bind!(main, on_view_change, |s, mode| {
        if matches!(mode, 6 | 7) && s.grid_layout.has_headers {
            let categories: Vec<_> = s
                .collections
                .iter()
                .filter(|category| category.parent_id == Some(s.group))
                .map(|category| category.id)
                .collect();
            for id in categories {
                if mode == 6 {
                    s.browsing.collapsed.remove(&id);
                } else {
                    s.browsing.collapsed.insert(id);
                }
            }
            s.main.set_grid_scroll(0.);
            s.render_items();
            return;
        }
        let mut settings = s.settings.clone();
        let mut rail_toggled = false;
        match mode {
            3 | 4 => {
                settings.list_view = true;
                settings.compact_list = mode == 4;
            }
            0..=2 => {
                settings.icon_size = mode as u8;
                settings.list_view = false;
            }
            5 => {
                settings.hide_category_rail = !settings.hide_category_rail;
                rail_toggled = true;
            }
            8 => {
                settings.show_icon_labels = !settings.show_icon_labels;
            }
            _ => return,
        }
        match s.store.save_settings(&settings) {
            Ok(()) => {
                s.settings = settings;
                s.sync_settings_ui();
                if rail_toggled {
                    s.change_rail();
                } else {
                    let layout_changed = s.rebuild_grid_rows();
                    let icons_changed = s.update_visible_icons();
                    if layout_changed || icons_changed {
                        s.main.window().request_redraw();
                    }
                }
            }
            Err(e) => s.status(e),
        }
    });
    bind!(main, on_pin_changed, |s| {
        s.apply_pin();
    });
    bind!(main, on_drag_start, |s| {
        if s.edge_motion.is_some() || s.phase.is_collapsed() {
            s.reveal_edge();
        }
        let os_scale = s.phase.dock_anchor().map_or_else(
            || platform::os_scale_factor(s.main.window()),
            |a| a.os_scale,
        );
        let threshold_px = raptim::docking::drag_threshold_px(os_scale);
        s.edge_hold.clear();
        s.drag = raptim::session::DragState::Pending {
            start_cursor: platform::cursor(),
            threshold_px,
            saved_anchor: s.phase.dock_anchor().cloned(),
        };
        s.schedule_interaction();
        platform::begin_launcher_drag(s.main.window(), threshold_px);
    });
    bind!(main, on_convert_path, |s, id, relative| {
        if s.editor.is_some() {
            s.status(raptim::i18n::t("请先完成当前编辑", "Finish editing first"));
            return;
        }
        let s = &mut *s;
        if let Some(original) = s.entries.iter().find(|e| e.id == i64::from(id)) {
            match raptim::paths::convert_target(&original.target, &s.data_dir, relative) {
                Ok(target) => {
                    let mut entry = original.clone();
                    entry.target = target;
                    if let Err(e) = s
                        .store
                        .update_targets_checked(&[entry], std::slice::from_ref(original))
                    {
                        s.status(e);
                    }
                    s.report_refresh();
                }
                Err(e) => s.status(e),
            }
        }
    });
    bind!(main, on_settings, |s| {
        s.show_settings();
    });
    let interaction_sink = events.clone();
    main.on_interaction_changed(move || {
        let sink = interaction_sink.clone();
        slint::Timer::single_shot(Duration::ZERO, move || {
            sink.send(AppEvent::WindowInteraction);
        });
    });
    let viewport_pending = Rc::new(std::cell::Cell::new(false));
    let viewport_sink = events.clone();
    let viewport_weak = Rc::downgrade(&app);
    main.on_viewport_changed(move || {
        if viewport_pending.replace(true) {
            return;
        }
        let pending = viewport_pending.clone();
        let sink = viewport_sink.clone();
        let weak = viewport_weak.clone();
        slint::Timer::single_shot(Duration::ZERO, move || {
            pending.set(false);
            if let Some(app) = weak.upgrade()
                && let Ok(mut s) = app.try_borrow_mut()
            {
                let rows_changed = s.sync_visible_grid_rows(false);
                let icons_changed = s.update_visible_icons();
                if rows_changed || icons_changed {
                    s.main.window().request_redraw();
                }
            } else {
                sink.send(AppEvent::ViewportChanged);
            }
        });
    });
    bind!(main, on_search_scope_changed, |s| {
        s.main.set_review_selected(false);
        s.browsing.anchor = None;
        s.main.set_selected_id(0);
        s.render_search();
        if s.main.get_batch_mode() {
            s.update_selection_count();
        }
        s.main.invoke_reveal_result(0);
        s.main.invoke_focus_browser();
        s.update_visible_icons();
    });
    bind!(main, on_batch_start, |s| {
        if s.editor.is_some() || s.importing || s.file_dialog_open() {
            return;
        }
        if !s.settings.hide_category_rail && s.settings.is_linked_category(s.collection) {
            s.status(raptim::i18n::t(
                "关联文件夹分类为只读镜像，不支持多选整理",
                "Linked folder category is a read-only mirror; batch editing is disabled",
            ));
            return;
        }
        s.main.set_batch_mode(true);
        s.rebuild_grid_rows();
        s.update_selection();
    });
    bind!(main, on_batch_all, |s| {
        if !s.main.get_batch_mode() {
            return;
        }
        let selectable: Vec<i64> = s
            .displayed_ids()
            .iter()
            .copied()
            .filter(|eid| {
                s.icon_index
                    .get(eid)
                    .and_then(|slot| s.entries.get(slot.index))
                    .is_some_and(|e| !s.settings.is_linked_category(e.collection_id))
            })
            .collect();
        s.browsing.toggle_visible(&selectable);
        s.refresh_review();
        s.update_selection();
    });
    bind!(main, on_expire_undo, |s| {
        s.discard_undo();
    });
    bind!(main, on_undo_remove, |s| {
        if s.main.get_undo_count() == 0 {
            return;
        }
        if let Err(error) = s.store.undo_removal() {
            s.main.set_undo_error(error.to_string().into());
            return;
        }
        s.main.set_undo_count(0);
        s.report_refresh();
        if s.main.get_broken_open() {
            s.begin_broken_check();
        }
    });
    bind!(main, on_batch_target, |s, action| {
        s.batch_target(action);
    });
    bind!(main, on_batch_node, |s, id| {
        s.batch_node(id);
    });
    bind!(main, on_batch_tree_key, |s, direction| {
        s.batch_tree_key(direction);
    });
    bind!(main, on_batch_cancel, |s| {
        s.clear_batch();
        s.rebuild_grid_rows();
        s.update_selection();
    });
    bind!(main, on_batch_execute, |s, action, destination| {
        s.batch_action(action, destination);
    });
    bind!(main, on_request_hide, |s| {
        s.save_window(true);
        s.hide_all();
    });
    bind!(main, on_move_to, |s, id, destination| {
        if s.editor
            .as_ref()
            .is_some_and(|e| e.original.id == i64::from(id))
        {
            s.status(raptim::i18n::t(
                "请先完成此项目的编辑",
                "Finish editing this item first",
            ));
        } else {
            if let Err(e) = s
                .store
                .move_to_collection(i64::from(id), i64::from(destination))
            {
                s.status(e);
            }
            s.report_refresh();
        }
    });
    bind!(main, on_quit, |s| {
        s.request_quit();
    });
    bind!(main, on_confirm_action_execute, |s| {
        let id = std::mem::take(&mut s.pending_action_entry);
        if id != 0 {
            s.launch_entry(id, false, true);
        }
    });
    bind!(main, on_linked_folder_action, |s, cat_id, action| {
        s.handle_linked_folder_action(i64::from(cat_id), action);
    });
    bind!(main, on_confirm_link_execute, |s| {
        if let Some((cat_id, path)) = s.pending_link_bind.take() {
            s.apply_linked_folder(cat_id, path, true);
        }
        s.main.invoke_focus_browser();
    });
    bind!(main, on_confirm_link_cancel, |s| {
        s.pending_link_bind = None;
        s.main.invoke_focus_browser();
    });
    bind!(main, on_escape, |s| {
        if s.main.get_discover_open() {
            s.main.set_discover_open(false);
            s.main.invoke_focus_browser();
        } else if s.main.get_broken_open() {
            s.main.set_broken_open(false);
            s.main.invoke_focus_browser();
        } else if s.main.get_confirm_link_open() {
            s.main.set_confirm_link_open(false);
            s.pending_link_bind = None;
            s.main.invoke_focus_browser();
        } else if s.main.get_confirm_action_open() {
            s.main.set_confirm_action_open(false);
            s.pending_action_entry = 0;
            s.main.invoke_focus_browser();
        } else if s.main.get_relocate_open() {
            s.main.set_relocate_open(false);
            s.main.invoke_focus_browser();
        } else if s.main.get_batch_target_open() {
            s.main.set_batch_target_open(false);
            s.main.invoke_focus_browser();
        } else if s.main.get_batch_confirm() {
            s.main.set_batch_confirm(false);
            s.main.invoke_focus_browser();
        } else if s.main.get_more_open() {
            s.main.invoke_close_popups();
        } else if s.main.get_inline_kind() != 0 {
            s.cancel_inline();
        } else if s.main.get_conversion_open() {
            s.main.set_conversion_open(false);
            s.main.invoke_focus_browser();
        } else if s.main.get_collection_delete() {
            s.main.set_collection_delete(false);
            s.main.invoke_focus_browser();
        } else if s.main.get_confirm_delete() {
            s.main.set_confirm_delete(false);
            s.main.invoke_focus_browser();
        } else if s.main.get_search_open() {
            s.dismiss_search_state();
        } else if s.main.get_batch_mode() {
            s.clear_batch();
            s.update_selection();
        } else if s.main.get_selected_id() != 0 {
            s.main.set_selected_id(0);
            s.main.set_keyboard_focus(false);
        } else if s.phase.dock_anchor().is_some()
            && s.settings.effective_edge_hide()
            && !s.main.get_pinned()
        {
            s.collapse_docked_edge();
        } else {
            s.hide_all();
        }
    });
    bind!(main, on_discover_apps, |s| {
        s.begin_discover_apps();
    });
    bind!(main, on_discover_refilter, |s| {
        s.render_discover_list();
    });
    bind!(main, on_discover_toggle, |s, idx| {
        s.toggle_discovered(idx);
    });
    bind!(main, on_discover_all, |s, checked| {
        s.select_all_discovered(checked);
    });
    bind!(main, on_discover_import, |s| {
        s.import_discovered();
    });
    let panel_sink = app.borrow().events.clone();
    main.on_panel_closed(move |panel| {
        panel_sink.send(AppEvent::MainPanelClosed(panel));
    });
    bind!(main, on_broken_check, |s| {
        s.begin_broken_check();
    });
    bind!(main, on_broken_relocate, |s, id| {
        s.relocate_pending = i64::from(id);
        s.begin_relocate();
    });
    {
        let weak = Rc::downgrade(&app);
        main.on_broken_edit(move |id| {
            if let Some(app) = weak.upgrade()
                && open_editor(&app, i64::from(id))
                && let Ok(app) = app.try_borrow_mut()
            {
                app.main.set_broken_open(false);
            }
        });
    }
    bind!(main, on_broken_remove, |s, id| {
        s.remove_broken_entry(i64::from(id));
    });
    let weak = Rc::downgrade(&app);
    main.on_add(move || {
        if let Some(app) = weak.upgrade()
            && !app.borrow().main.get_browser_blocked()
        {
            open_editor(&app, 0);
        }
    });
    let weak = Rc::downgrade(&app);
    main.on_edit(move |id| {
        if let Some(app) = weak.upgrade()
            && !app.borrow().main.get_browser_blocked()
        {
            open_editor(&app, i64::from(id));
        }
    });
    let weak = Rc::downgrade(&app);
    main.window().on_close_requested(move || {
        if let Some(app) = weak.upgrade() {
            if let Ok(mut app) = app.try_borrow_mut() {
                app.hide_all();
            } else {
                let retry = weak.clone();
                slint::Timer::single_shot(Duration::ZERO, move || {
                    if let Some(app) = retry.upgrade()
                        && let Ok(mut app) = app.try_borrow_mut()
                    {
                        app.hide_all();
                    }
                });
            }
        }
        slint::CloseRequestResponse::KeepWindowShown
    });
    bind_main_input(&main, events);
    ui_commands::bind_ui_commands(&app);
    {
        let mut s = app.borrow_mut();
        s.refresh()?;
        s.sync_settings_ui();
        s.apply_theme();
    }
    let startup = Rc::downgrade(&app);
    if silent_startup {
        use slint::winit_030::WinitWindowAccessor;

        let main = main.as_weak();
        drop(slint::spawn_local(async move {
            let Some(main) = main.upgrade() else {
                return;
            };
            if let Err(error) = main.window().winit_window().await {
                raptim::diagnostics::error("silent startup", &error.to_string());
                return;
            }
            if let Some(app) = startup.upgrade() {
                let mut app = app.borrow_mut();
                if app.silent_startup {
                    app.show_main(ShowSource::Startup);
                }
            }
        })?);
    } else {
        slint::Timer::single_shot(Duration::ZERO, move || {
            if let Some(app) = startup.upgrade() {
                app.borrow_mut().show_main(ShowSource::Startup);
            }
        });
    }
    {
        let s = app.borrow();
        let wanted: Vec<_> = s
            .entries
            .iter()
            .filter(|e| {
                !s.has_icon.contains(&e.id)
                    && !matches!(
                        e.target,
                        Target::Url { .. } | Target::SystemAction { .. } | Target::Keystroke { .. }
                    )
            })
            .map(|e| (e.id, e.target.clone()))
            .collect();
        s.fill_icons(wanted);
    }
    app.borrow_mut().sync_all_linked_categories();

    app.borrow().sync_poll_timer();
    slint::run_event_loop_until_quit()?;
    app.borrow_mut().save_window(true);
    Ok(())
}

fn error_log_detail() -> String {
    raptim::diagnostics::error_log_path()
        .map(|path| {
            format!(
                "\n{}: {}",
                raptim::i18n::t("详细记录", "Error log"),
                path.display()
            )
        })
        .unwrap_or_default()
}

fn main() {
    unsafe {
        std::env::set_var("SLINT_NO_MUDA", "1");
    }
    if let Err(error) = run() {
        eprintln!("Raptim: {error}");
        let message = error.to_string();
        let permission_hint = if is_permission_error(&message) {
            raptim::i18n::t(
                "\n\n提示：当前数据目录可能只读或缺少写入权限，可通过 `--data-dir <可写目录>` 指定数据位置，或将程序放到用户有写入权限的文件夹。",
                "\n\nTip: The data folder may be read-only or lack write permissions. Pass `--data-dir <writable-dir>` or move Raptim to a writable folder.",
            )
        } else {
            ""
        };
        platform::error_message_box(
            raptim::i18n::t("Raptim 无法启动", "Raptim could not start"),
            &format!("{message}{}{permission_hint}", error_log_detail()),
        );
    }
}

fn eval_throttle_remaining(elapsed: Duration, cooldown: Duration) -> Option<Duration> {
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

fn linked_sync_matches(
    current_epoch: u64,
    reply_epoch: u64,
    active_gen: Option<u64>,
    reply_gen: u64,
) -> bool {
    current_epoch == reply_epoch && active_gen == Some(reply_gen)
}

#[cfg(test)]
mod unit_tests {
    use super::*;
    use app_input::{KeyAction, type_search_char};
    use slint::winit_030::winit::keyboard::{Key, ModifiersState, NamedKey};

    #[test]
    fn type_search_accepts_printable_keys_and_skips_modifiers_or_whitespace() {
        let plain = ModifiersState::empty();
        let shift = ModifiersState::SHIFT;
        let ctrl = ModifiersState::CONTROL;

        let g = Key::Character("g".into());
        let plus = Key::Character("+".into());
        let space = Key::Character(" ".into());
        let tab = Key::Named(NamedKey::Tab);

        let phys = slint::winit_030::winit::keyboard::PhysicalKey::Code(
            slint::winit_030::winit::keyboard::KeyCode::KeyG,
        );
        assert_eq!(
            type_search_char(&KeyAction {
                logical: &g,
                physical: phys,
                modifiers: plain
            }),
            Some("g")
        );
        assert_eq!(
            type_search_char(&KeyAction {
                logical: &plus,
                physical: phys,
                modifiers: shift
            }),
            Some("+")
        );
        assert_eq!(
            type_search_char(&KeyAction {
                logical: &g,
                physical: phys,
                modifiers: ctrl
            }),
            None
        );
        assert_eq!(
            type_search_char(&KeyAction {
                logical: &space,
                physical: phys,
                modifiers: plain
            }),
            None
        );
        assert_eq!(
            type_search_char(&KeyAction {
                logical: &tab,
                physical: phys,
                modifiers: plain
            }),
            None
        );
    }

    #[test]
    fn detects_permission_errors_on_path() {
        assert!(is_permission_error("attempt to write a readonly database"));
        assert!(is_permission_error("拒绝访问"));
        assert!(!is_permission_error("invalid input"));
    }

    #[test]
    fn save_window_phase_skips_hidden_and_protected_states() {
        use raptim::docking::{DockAnchor, Edge};
        use raptim::session::MainWindowPhase;

        let rect = windowing::Rect {
            x: 0,
            y: 0,
            width: 400,
            height: 540,
        };
        let work = windowing::Rect {
            x: 0,
            y: 0,
            width: 1920,
            height: 1040,
        };
        let anchor = DockAnchor::new(Edge::Right, rect, work, 1.0, String::from("DISPLAY1"));

        let mut phase = MainWindowPhase::hidden(Some(Edge::Right));
        assert!(!app_session::can_save_window_phase(&phase));

        phase.dock_at(anchor, false, false);
        assert!(app_session::can_save_window_phase(&phase));

        phase.enter_protection(true, true, false, None);
        assert!(!app_session::can_save_window_phase(&phase));

        phase.float_window();
        assert!(app_session::can_save_window_phase(&phase));

        phase.hide_to_tray();
        assert!(!app_session::can_save_window_phase(&phase));
    }

    #[test]
    fn eval_throttle_returns_remaining_cooldown_until_elapsed() {
        let cooldown = Duration::from_millis(120);
        assert_eq!(
            eval_throttle_remaining(Duration::from_millis(0), cooldown),
            Some(Duration::from_millis(120))
        );
        assert_eq!(
            eval_throttle_remaining(Duration::from_millis(45), cooldown),
            Some(Duration::from_millis(75))
        );
        assert_eq!(
            eval_throttle_remaining(Duration::from_millis(120), cooldown),
            None
        );
        assert_eq!(
            eval_throttle_remaining(Duration::from_millis(250), cooldown),
            None
        );
    }

    #[test]
    fn linked_sync_rejects_stale_epoch_and_generation() {
        assert!(linked_sync_matches(2, 2, Some(5), 5));
        assert!(!linked_sync_matches(3, 2, Some(5), 5));
        assert!(!linked_sync_matches(2, 2, Some(6), 5));
        assert!(!linked_sync_matches(2, 2, None, 5));
    }
}
