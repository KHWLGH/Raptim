//! Full M3 MainWindow UI & interaction parity for Raptim CPUI:
//! - Dock overhang insets + collapsed edge strip / corner indicator (`edge_progress`, `edge_strip_dip`)
//! - Draggable custom Fluent titlebar (`begin_launcher_drag` threshold drag, inline Search, Search/Add/Pin/More/Close)
//! - Horizontal scrollable group tab bar (wheel-switch or horizontal scroll, hover-switch, `+`, `F2`, right-click, drag-reorder, drop/spring-load)
//! - Left category rail + Waterfall mode (`hide_category_rail`) with sticky collapsible headers, linked-folder badge, hover-switch, drag-reorder, internal & OLE drop highlights
//! - Adaptive Item Grid / Regular List / Compact List views with 1:1 physical `Bitmap` icons + `SystemAction` vector bitmaps + bounded viewport icon loading (`<= 224`) + `Ctrl+Wheel` icon sizing + 6-line note tooltips + empty category prompts
//! - `DragGuard` (180 ms + 12 DIP) internal drag-reorder & `Ctrl` copy with insertion bars, floating drag preview, clash hints, and auto-scroll
//! - In-window Search Overlay (`Ctrl+F` & `type_to_search`, scope switcher, Recent + Clear, `highlight_parts` + match source badge, IME composition guard)
//! - Batch Multi-Select Mode (clickable count popover, expandable Group->Category Move/Copy tree modal skipping linked folders, atomic clash cancel, Delete + 8s Undo)
//! - Inline modals, scrims, 8s Undo toast + 4.2s Status toast (pause-on-hover), broken-launch relocate dialog, full keyboard navigation & layered `Esc`, and `tools_view::render_overlays`

mod chrome;
mod grid;
mod input;
mod overlays;

use crate::state::{AppEvent, CpuiApp, UiCommand};
use crate::theme::FluentPalette;
use crate::views::tools_view;
use cpui::{CursorIcon, Place, Rect, Ui};
use raptim_core::{
    docking::Edge,
    gestures::DragGuard,
    i18n,
    model::{Error, Target},
    paths, platform,
    session::{GridLayout, SearchScope},
    storage::Store,
};
use std::{
    collections::HashSet,
    time::{Duration, Instant},
};

pub(super) type IconBandSig = (
    u64,
    i64,
    i64,
    bool,
    usize,
    usize,
    u32,
    usize,
    u32,
    bool,
    usize,
);

/// Active inline collection name prompt mode.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum InlineEdit {
    RenameCollection(i64),
    NewGroup,
    NewCategory { group_id: i64 },
}

/// Operation mode for the batch destination picker modal.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum BatchAction {
    #[default]
    Move,
    Copy,
}

/// Which navigation control most recently received focus (for `F2` rename and `Delete`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum NavFocus {
    Group(i64),
    Category(i64),
    WaterfallHeader(i64),
}

/// Payload currently being dragged inside MainWindow (protected by `DragGuard`).
#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) enum DragPayload {
    Entry {
        id: i64,
        name: String,
        source_category: i64,
        kind: i32,
    },
    Collection {
        id: i64,
        name: String,
        is_group: bool,
    },
}

/// Resolved drop target for the active internal drag on the current frame.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum DropAction {
    EntrySlot {
        before_id: i64,
        after: bool,
        dest_cat: i64,
    },
    CategoryEnd {
        dest_cat: i64,
    },
    CategoryTail {
        dest_cat: i64,
    },
    ReorderCollection {
        target_id: i64,
        after: bool,
    },
    MoveCategoryToGroup {
        group_id: i64,
    },
}

/// State machine for `DragGuard`-protected internal drag-reorder and `Ctrl`-copy.
#[derive(Default)]
pub(super) struct InternalDragState {
    pub guard: DragGuard,
    pub candidate: Option<DragPayload>,
    pub active: Option<DragPayload>,
    pub press_time: Option<Instant>,
    pub pointer: (f32, f32),
    pub copy_mode: bool,
    pub drop_action: Option<DropAction>,
    pub drop_clash: bool,
    pub drop_hint: String,
    pub spring_target: Option<(i64, bool, Instant)>,
    pub suppress_click_until_release: bool,
}

impl InternalDragState {
    pub(super) fn begin_candidate(
        &mut self,
        payload: DragPayload,
        _source_rect: Rect,
        pointer: (f32, f32),
        now: Instant,
    ) {
        self.guard.press((pointer.0 as f64, pointer.1 as f64), now);
        self.candidate = Some(payload);
        self.active = None;
        self.press_time = Some(now);
        self.pointer = pointer;
        self.drop_action = None;
        self.drop_clash = false;
        self.drop_hint.clear();
        self.spring_target = None;
        self.suppress_click_until_release = false;
    }

    /// Cancels an active or pending drag (e.g. on `Esc` or window focus loss) while keeping
    /// click suppression armed until pointer release so releasing never misfires a launch.
    pub(super) fn cancel(&mut self) {
        let was_holding = self.active.is_some() || self.candidate.is_some();
        self.guard.reset();
        self.candidate = None;
        self.active = None;
        self.press_time = None;
        self.drop_action = None;
        self.drop_clash = false;
        self.drop_hint.clear();
        self.spring_target = None;
        if was_holding {
            self.suppress_click_until_release = true;
        }
    }

    /// Pure state transition driven on each frame before widgets render.
    ///
    /// Returns `Some((payload, action, copy))` when a valid active drag was just released.
    pub(super) fn step(
        &mut self,
        pointer: Option<(f32, f32)>,
        down: bool,
        released: bool,
        cancelled: bool,
        copy_mode: bool,
        now: Instant,
    ) -> (Option<(DragPayload, DropAction, bool)>, Option<Duration>) {
        self.copy_mode = copy_mode;
        if let Some(pt) = pointer {
            self.pointer = pt;
        }

        if cancelled {
            self.cancel();
            return (None, None);
        }

        if self.active.is_some() {
            if !down {
                let payload = self.active.take();
                let action = self.drop_action.take();
                let clash = self.drop_clash;
                self.guard.reset();
                self.press_time = None;
                self.drop_clash = false;
                self.drop_hint.clear();
                self.spring_target = None;
                self.suppress_click_until_release = true;
                if let (Some(payload), Some(action)) = (payload, action)
                    && !clash
                {
                    return (Some((payload, action, copy_mode)), None);
                }
                return (None, None);
            }
            // Fresh per-frame hit testing by rendered drop targets.
            self.drop_action = None;
            self.drop_clash = false;
            self.drop_hint.clear();
            return (None, None);
        }

        if self.candidate.is_some() {
            if !down {
                let cancel_click = self.guard.release();
                self.candidate = None;
                self.press_time = None;
                self.drop_action = None;
                self.drop_clash = false;
                self.drop_hint.clear();
                self.spring_target = None;
                self.suppress_click_until_release = cancel_click;
                return (None, None);
            }
            let (px, py) = self.pointer;
            let suppressed = self.guard.suppress_move((px as f64, py as f64), now);
            if !suppressed {
                self.active = self.candidate.take();
                self.press_time = None;
                self.drop_action = None;
                self.drop_clash = false;
                self.drop_hint.clear();
                return (None, None);
            }
            if let Some(pressed_at) = self.press_time {
                let hold = Duration::from_millis(180);
                let elapsed = now.saturating_duration_since(pressed_at);
                if elapsed < hold {
                    return (None, Some(hold - elapsed));
                }
            }
            return (None, None);
        }

        if !down && !released {
            self.suppress_click_until_release = false;
        }
        (None, None)
    }
}

/// Modal state for deleting a group or subcategory (migrate target picker + discard option).
#[derive(Clone, Debug)]
pub(crate) struct DeleteCollectionModal {
    pub id: i64,
    pub name: String,
    pub is_group: bool,
    pub has_content: bool,
    pub destinations: Vec<(i64, String)>,
    pub selected_dest: usize,
    pub discard: bool,
    pub error: String,
}

/// Confirmation modal when linking a non-empty subcategory to a local folder.
#[derive(Clone, Debug)]
pub(crate) struct ConfirmLinkModal {
    pub category_id: i64,
    pub category_name: String,
    pub path: String,
    pub existing_count: usize,
}

/// Expandable destination tree modal state for batch Move / Copy.
#[derive(Clone, Debug)]
pub(crate) struct BatchTargetModal {
    pub action: BatchAction,
    pub destination: i64,
    pub expanded: HashSet<i64>,
    pub cursor: usize,
    pub error: String,
}

/// Discriminant tag for [`MainModal`] used to snapshot pre-render modal state.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum MainModalKind {
    DeleteEntry,
    ConfirmSystemAction,
    RelocateEntry,
    DeleteCollection,
    ConfirmLinkFolder,
    BatchTarget,
    BatchDeleteConfirm,
}

/// Single mutually exclusive active modal dialog on MainWindow.
#[derive(Clone, Debug)]
pub(crate) enum MainModal {
    DeleteEntry {
        id: i64,
        name: String,
    },
    ConfirmSystemAction {
        id: i64,
        label: String,
    },
    RelocateEntry {
        id: i64,
        message: String,
        relocatable: bool,
    },
    DeleteCollection(DeleteCollectionModal),
    ConfirmLinkFolder(ConfirmLinkModal),
    BatchTarget(BatchTargetModal),
    BatchDeleteConfirm {
        error: String,
    },
}

impl MainModal {
    pub(crate) const fn kind(&self) -> MainModalKind {
        match self {
            Self::DeleteEntry { .. } => MainModalKind::DeleteEntry,
            Self::ConfirmSystemAction { .. } => MainModalKind::ConfirmSystemAction,
            Self::RelocateEntry { .. } => MainModalKind::RelocateEntry,
            Self::DeleteCollection(_) => MainModalKind::DeleteCollection,
            Self::ConfirmLinkFolder(_) => MainModalKind::ConfirmLinkFolder,
            Self::BatchTarget(_) => MainModalKind::BatchTarget,
            Self::BatchDeleteConfirm { .. } => MainModalKind::BatchDeleteConfirm,
        }
    }
}

/// Auto-dismiss timer for the 4.2s status toast (auto-pauses on hover).
#[derive(Default, Clone, Debug)]
pub(super) struct ToastTimerState {
    pub last_text: String,
    pub started_at: Option<Instant>,
    pub elapsed_before_pause: Duration,
    pub hovered: bool,
}

/// Auto-dismiss timer and banner state for the 8s deletion Undo toast.
#[derive(Default, Clone, Debug)]
pub(super) struct UndoToastState {
    pub count: usize,
    pub data_epoch: u64,
    pub error: String,
    pub started_at: Option<Instant>,
    pub elapsed_before_pause: Duration,
    pub hovered: bool,
}

/// Main launcher UI view state (owned by `views/main_view.rs`).
///
/// All existing `pub` fields and `modal_open(&self)` are preserved for `state.rs` & `dock_loop.rs`.
#[derive(Default)]
pub struct MainViewState {
    // --- Public preview & cross-module fields ---
    pub pinned: bool,
    pub search_open: bool,
    /// `true` when the active search overlay was opened automatically by `type_to_search`.
    pub(crate) search_from_typing: bool,
    pub search_query: String,
    pub search_scope: SearchScope,
    pub(crate) focus_search_next: bool,
    pub(crate) composing: bool,
    pub selected_id: i64,
    pub keyboard_focus: bool,
    pub batch_mode: bool,
    pub(crate) busy: bool,
    pub(crate) more_open: bool,
    pub(crate) drop_hover: bool,
    pub(crate) external_pos: (f32, f32),
    pub(crate) external_category: i64,
    pub(crate) status: String,
    pub(crate) dock_edge: Option<Edge>,
    pub(crate) dock_overhang_dip: f32,
    pub(crate) edge_progress: f32,
    pub(crate) edge_strip_dip: f32,
    pub(crate) edge_moving: bool,
    pub inline_edit: Option<InlineEdit>,
    pub inline_text: String,
    pub(crate) inline_error: String,
    pub(crate) modal: Option<MainModal>,
    pub(crate) titlebar_pressed: bool,

    // --- M3 internal UI/interaction state (all Default) ---
    pub(crate) was_composing: bool,
    pub(crate) clear_focus_next: bool,
    pub(super) passive_ime_anchor: Option<cpui::Rect>,
    pub(crate) search_select_all_next: bool,
    pub(crate) search_caret_end_next: bool,
    pub(super) search_saved_selection: i64,
    pub(crate) search_input_focused: bool,
    pub(super) focus_inline_next: bool,
    pub(super) nav_focus: Option<NavFocus>,
    pub(super) non_grid_focused: bool,
    pub(super) hover_switch_target: Option<(i64, bool, Instant)>,
    pub(super) group_wheel_accum: f32,
    pub(super) cat_wheel_accum: f32,
    pub(super) grid_pinch_accum: f32,
    pub(super) scroll_group_to_end_next: bool,
    pub(super) scroll_active_group_into_view: bool,
    pub(super) scroll_active_category_into_view: bool,
    pub(super) last_active_group: i64,
    pub(super) last_active_category: i64,
    pub(super) last_group_scroll_offset: f32,
    pub(super) last_cat_scroll_offset: f32,
    pub(super) pending_group_scroll: Option<f32>,
    pub(super) pending_cat_scroll: Option<f32>,
    pub(super) group_scroll_drag: Option<f32>,
    pub(super) cat_scroll_drag: Option<f32>,
    pub(super) was_fully_collapsed: bool,
    pub(super) last_grid_scope: Option<(i64, i64, bool)>,
    pub(super) last_grid_layout: GridLayout,
    pub(super) last_grid_ids: Vec<i64>,
    pub(crate) last_grid_columns: usize,
    pub(super) last_grid_scroll_offset: f32,
    pub(super) last_grid_viewport_h: f32,
    pub(super) pending_grid_scroll: Option<f32>,
    pub(super) reveal_selected_entry: bool,
    pub(super) reveal_selected_search: bool,
    pub(super) last_icon_band_sig: IconBandSig,
    pub(super) drag: InternalDragState,
    pub(super) batch_popover_open: bool,
    pub(super) status_toast: ToastTimerState,
    pub(super) undo_toast: UndoToastState,
    pub(super) group_bar_rect: Rect,
    pub(super) group_strip_rect: Rect,
    pub(super) group_rects: std::collections::HashMap<i64, Rect>,
    pub(super) group_slider_count: usize,
    pub(super) group_slider_snap: bool,
    pub(super) cat_rail_rect: Rect,
    pub(super) cat_list_rect: Rect,
    pub(super) cat_rects: std::collections::HashMap<i64, Rect>,
    pub(super) cat_slider_group: i64,
    pub(super) cat_slider_count: usize,
    pub(super) cat_slider_snap: bool,
    pub(super) grid_area_rect: Rect,
    /// Blank background widget ids collected during the current frame's render; swapped into
    /// `blank_drag_zones_prev` on the next frame so hit-testing matches the last completed layout.
    pub(super) blank_drag_zones_cur: Vec<cpui::Id>,
    pub(super) blank_drag_zones_prev: Vec<cpui::Id>,
    pub(super) marquee_blank_ids_cur: Vec<cpui::Id>,
    pub(super) marquee_blank_ids_prev: Vec<cpui::Id>,
    pub(super) grid_scroll_id: Option<cpui::Id>,
    pub(super) marquee_clip_rect: cpui::Rect,
    pub(super) marquee_origin: Option<(f32, f32)>,
    pub(super) marquee_active: bool,
    pub(super) marquee_additive: bool,
    pub(super) marquee_base: Vec<i64>,
    pub(super) marquee_rect: Option<cpui::Rect>,
    pub(super) marquee_item_rects: Vec<(i64, cpui::Rect)>,
    pub(super) marquee_header_rects: Vec<cpui::Rect>,
    drop_clash_cache: Option<(u64, i64, i64, bool, u64, bool)>,
}

impl MainViewState {
    pub fn modal_open(&self) -> bool {
        self.modal.is_some()
    }

    pub(crate) fn modal_kind(&self) -> Option<MainModalKind> {
        self.modal.as_ref().map(MainModal::kind)
    }

    pub(crate) fn dismiss_modal(&mut self) {
        self.modal = None;
    }

    pub(crate) fn clear_batch_modals(&mut self) {
        if matches!(
            self.modal,
            Some(MainModal::BatchTarget(_) | MainModal::BatchDeleteConfirm { .. })
        ) {
            self.modal = None;
        }
    }

    pub(crate) fn take_confirmed_action(&mut self) -> Option<i64> {
        if let Some(MainModal::ConfirmSystemAction { id, .. }) = self.modal {
            self.modal = None;
            Some(id)
        } else {
            None
        }
    }

    pub(crate) fn clear_relocate_modal(&mut self) {
        if matches!(self.modal, Some(MainModal::RelocateEntry { .. })) {
            self.modal = None;
        }
    }

    pub(crate) fn clear_single_focus(&mut self) {
        self.selected_id = 0;
        self.keyboard_focus = false;
        self.nav_focus = None;
    }

    pub(crate) fn clear_grid_focus(&mut self) {
        self.keyboard_focus = false;
        self.nav_focus = None;
        if !self.search_open {
            self.selected_id = 0;
        }
    }

    /// Returns `true` when any MainWindow modal or inline name prompt blocks background input.
    pub(super) fn blocks_background(&self) -> bool {
        self.modal_open() || self.inline_edit.is_some()
    }

    /// Clears all transient modals, batch state, inline name prompt, drag state, and focus
    /// bookmarks when replacing database contents via backup restore.
    pub(crate) fn reset_transient_state_on_restore(&mut self) {
        self.modal = None;
        self.inline_edit = None;
        self.inline_text.clear();
        self.inline_error.clear();
        self.focus_inline_next = false;
        self.batch_mode = false;
        self.batch_popover_open = false;
        self.drop_hover = false;
        self.external_category = 0;
        self.clear_single_focus();
        self.non_grid_focused = false;
        self.clear_focus_next = false;
        self.hover_switch_target = None;
        self.drag.cancel();
        self.drag.suppress_click_until_release = false;
        self.drop_clash_cache = None;
        self.pending_grid_scroll = Some(0.0);
        self.last_grid_scroll_offset = 0.0;
        self.pending_cat_scroll = Some(0.0);
        self.last_cat_scroll_offset = 0.0;
        self.pending_group_scroll = Some(0.0);
        self.last_group_scroll_offset = 0.0;
        self.group_scroll_drag = None;
        self.cat_scroll_drag = None;
        self.group_rects.clear();
        self.group_slider_snap = true;
        self.cat_rects.clear();
        self.cat_slider_snap = true;
        self.undo_toast = UndoToastState::default();
    }

    /// Configures the expandable batch destination picker modal for headless offscreen previews.
    #[inline(never)]
    pub fn open_preview_batch_target(
        &mut self,
        action: BatchAction,
        expanded: HashSet<i64>,
        destination: i64,
        cursor: usize,
    ) {
        self.batch_mode = true;
        self.batch_popover_open = false;
        self.modal = Some(MainModal::BatchTarget(BatchTargetModal {
            action,
            destination,
            expanded,
            cursor,
            error: String::new(),
        }));
    }

    /// Configures the delete/migrate collection modal for headless offscreen previews.
    #[inline(never)]
    pub fn open_preview_delete_collection(
        &mut self,
        id: i64,
        name: String,
        is_group: bool,
        destinations: Vec<(i64, String)>,
    ) {
        self.modal = Some(MainModal::DeleteCollection(DeleteCollectionModal {
            id,
            name,
            is_group,
            has_content: true,
            destinations,
            selected_dest: 0,
            discard: false,
            error: String::new(),
        }));
    }

    pub(super) fn discard_undo_banner(&mut self, store: &Store) {
        if self.undo_toast.count > 0 {
            let _ = store.discard_undo();
        }
        self.undo_toast.count = 0;
        self.undo_toast.error.clear();
        self.undo_toast.started_at = None;
        self.undo_toast.elapsed_before_pause = Duration::ZERO;
        self.undo_toast.hovered = false;
    }
}

pub(super) fn emit(app: &CpuiApp, cmd: UiCommand) {
    app.events.send(AppEvent::UiCommand(cmd));
}

pub(crate) fn dock_insets(edge: Option<Edge>, overhang: f32) -> (f32, f32, f32, f32) {
    if overhang <= 0.0 {
        return (0.0, 0.0, 0.0, 0.0);
    }
    match edge {
        Some(Edge::Left) => (overhang, 0.0, 0.0, 0.0),
        Some(Edge::Right) => (0.0, overhang, 0.0, 0.0),
        Some(Edge::Top) => (0.0, 0.0, overhang, 0.0),
        Some(Edge::TopLeft) => (overhang, 0.0, overhang, 0.0),
        Some(Edge::TopRight) => (0.0, overhang, overhang, 0.0),
        Some(Edge::BottomLeft) => (overhang, 0.0, 0.0, overhang),
        Some(Edge::BottomRight) => (0.0, overhang, 0.0, overhang),
        None => (0.0, 0.0, 0.0, 0.0),
    }
}

pub(crate) fn main_surface_width(window_w: f32, edge: Option<Edge>, overhang_dip: f32) -> f32 {
    let (pad_l, pad_r, _, _) = dock_insets(edge, overhang_dip);
    (window_w - pad_l - pad_r).max(0.0)
}

/// Top-level MainWindow render entry called by `CpuiApp::render`.
#[inline(never)]
pub fn render(app: &mut CpuiApp, ui: &mut Ui<'_>) {
    std::mem::swap(
        &mut app.main_view.blank_drag_zones_prev,
        &mut app.main_view.blank_drag_zones_cur,
    );
    app.main_view.blank_drag_zones_cur.clear();
    std::mem::swap(
        &mut app.main_view.marquee_blank_ids_prev,
        &mut app.main_view.marquee_blank_ids_cur,
    );
    app.main_view.marquee_blank_ids_cur.clear();
    app.main_view.marquee_item_rects.clear();
    app.main_view.marquee_header_rects.clear();
    let now = Instant::now();
    let dark = ui.theme().is_dark();
    let palette = FluentPalette::for_mode(dark, ui.zoom());

    let (pad_l, pad_r, pad_t, pad_b) =
        dock_insets(app.main_view.dock_edge, app.main_view.dock_overhang_dip);
    let surface_w = main_surface_width(
        ui.window_size().0,
        app.main_view.dock_edge,
        app.main_view.dock_overhang_dip,
    );

    // Fast path when fully collapsed into the docked edge/corner strip: render only the crisp
    // edge/corner indicator and skip the entire hidden chrome/grid tree.
    let fully_collapsed = app.main_view.dock_edge.is_some()
        && !app.main_view.edge_moving
        && app.main_view.edge_progress >= 0.99;
    if fully_collapsed {
        if !app.main_view.was_fully_collapsed {
            app.main_view.was_fully_collapsed = true;
            if app.main_view.pending_grid_scroll.is_none()
                && app.main_view.last_grid_scroll_offset > 0.0
            {
                app.main_view.pending_grid_scroll = Some(app.main_view.last_grid_scroll_offset);
            }
            if app.main_view.pending_cat_scroll.is_none()
                && app.main_view.last_cat_scroll_offset > 0.0
            {
                app.main_view.pending_cat_scroll = Some(app.main_view.last_cat_scroll_offset);
            }
            if app.main_view.pending_group_scroll.is_none()
                && app.main_view.last_group_scroll_offset > 0.0
            {
                app.main_view.pending_group_scroll = Some(app.main_view.last_group_scroll_offset);
            }
        }
        app.main_view.drag.cancel();
        app.main_view.hover_switch_target = None;
        app.main_view.group_slider_snap = true;
        app.main_view.cat_slider_snap = true;
        ui.stack().fill().bg(palette.navigation).children(|ui| {
            render_collapsed_edge_overlay(app, ui, &palette);
        });
        return;
    }
    app.main_view.was_fully_collapsed = false;
    if app.settings.hide_category_rail {
        app.main_view.pending_cat_scroll = None;
    }

    if std::mem::take(&mut app.main_view.clear_focus_next)
        && !app.main_view.search_open
        && !app.main_view.blocks_background()
        && !app.tools_state.any_open()
    {
        ui.clear_focus();
        app.main_view.non_grid_focused = false;
    }

    // Track IME composition across frames so Enter during composition (or on the exact frame a
    // candidate commits into `input.text`) never launches an item or triggers shortcuts.
    let composing = !ui.input().preedit.is_empty();
    let ime_committed = ui.input().ime_committed;
    let composing_blocked = composing
        || ime_committed
        || (app.main_view.was_composing
            && (!ui.input().text.is_empty() || ui.input().keys.contains(&cpui::Key::Escape)));
    app.main_view.composing = composing;

    // Normalize scope when waterfall mode hides the category rail.
    input::normalize_search_scope(app);

    // Advance 4.2s Status & 8s Undo toast timers (with hover pause).
    overlays::tick_toast_timers(app, ui, now);

    // Advance internal DragGuard state machine and execute dropped actions before rendering.
    tick_drag_before_render(app, ui, now);

    // Reset external OLE drop target category before rail/grid hit-testing each frame so
    // dragging onto the titlebar/group bar or ending OLE drag never retains a stale category.
    app.main_view.external_category = 0;
    app.main_view.passive_ime_anchor = None;

    // Capture modal/tools open state BEFORE pre-render keys and widget clicks so post-render
    // default-Enter/Escape handlers only act on overlays that were already open at frame start.
    let post_key_ctx = input::PostRenderKeyContext::capture(app);

    // Handle MainWindow keyboard shortcuts and navigation (unless tools overlay owns keys).
    // Escape and modal default Enter/Space are handled AFTER rendering widgets & modals so open
    // `ui.select` dropdowns and focused Cancel/Close buttons take precedence.
    if !app.tools_state.any_open() {
        input::handle_keyboard(app, ui, composing_blocked);
    }

    // Reset per-frame non-grid focus tracker from persistent nav focus; titlebar/search widgets
    // set it back to `true` during this frame if any of them currently holds keyboard focus.
    app.main_view.non_grid_focused = app.main_view.nav_focus.is_some();

    let modal_or_tools_open = app.main_view.blocks_background() || app.tools_state.any_open();
    let edge_fade_visible = app.main_view.dock_edge.is_some()
        && app.main_view.edge_progress > 0.78
        && app.main_view.edge_strip_dip > 0.0;

    ui.stack().fill().bg(palette.navigation).children(|ui| {
        // Inset frame so docked edges keep crisp hairline borders outside the off-screen overhang.
        ui.column()
            .fill()
            .pl(pad_l)
            .pr(pad_r)
            .pt(pad_t)
            .pb(pad_b)
            .children(|ui| {
                ui.stack().fill().children(|ui| {
                    // Main launcher surface (disabled while any modal, inline prompt, or tool
                    // overlay is open so pointer hits and Tab focus cannot leak behind scrims).
                    ui.column()
                        .fill()
                        .bg(palette.navigation)
                        .border(palette.hairline, palette.stroke)
                        .disabled(modal_or_tools_open)
                        .children(|ui| {
                            chrome::render_titlebar(
                                app,
                                ui,
                                &palette,
                                surface_w,
                                composing_blocked,
                            );
                            // Disable group bar, category rail, and grid while Search overlay
                            // covers the body below the titlebar.
                            ui.column()
                                .fill()
                                .disabled(app.main_view.search_open)
                                .children(|ui| {
                                    chrome::render_group_tabs(app, ui, &palette);
                                    ui.row().fill().children(|ui| {
                                        if !app.settings.hide_category_rail {
                                            chrome::render_category_rail(app, ui, &palette);
                                        }
                                        grid::render_entry_area(app, ui, &palette, surface_w);
                                    });
                                });
                        });

                    // Track entrance animations unconditionally so closed views seed at 0.0.
                    let overlay_motion = crate::theme::motion_overlay();
                    let search_t =
                        ui.animate_enter("main_search", app.main_view.search_open, overlay_motion);
                    let batch_t =
                        ui.animate_enter("main_batch", app.main_view.batch_mode, overlay_motion);
                    let modal_t = ui.animate_enter(
                        "main_modal",
                        app.main_view.blocks_background(),
                        overlay_motion,
                    );
                    let tools_t =
                        ui.animate_enter("main_tools", app.tools_state.any_open(), overlay_motion);

                    // In-window Search Overlay (floating scrim + card over the body)
                    if app.main_view.search_open {
                        ui.stack()
                            .absolute()
                            .inset(0)
                            .disabled(modal_or_tools_open)
                            .children(|ui| {
                                overlays::render_search_overlay(app, ui, &palette, search_t);
                            });
                    }

                    // Batch Multi-Select bottom bar + clickable selection popover
                    if app.main_view.batch_mode {
                        ui.stack()
                            .absolute()
                            .inset(0)
                            .disabled(modal_or_tools_open)
                            .children(|ui| {
                                overlays::render_batch_bar(app, ui, &palette, batch_t);
                            });
                    }

                    // External OLE drop target border & status banner
                    if app.main_view.drop_hover {
                        overlays::render_external_drop_frame(app, ui, &palette);
                    }

                    // Inline name / batch target / delete / confirm / link / relocate modals
                    overlays::render_modals(app, ui, &palette, composing_blocked, modal_t);

                    // Embedded tools overlays (Scan & Import, Broken Links, Path Conversion)
                    if app.tools_state.any_open() {
                        tools_view::render_overlays(app, ui, &palette, tools_t);
                    }

                    // 8s Undo toast & 4.2s Status toast rendered AFTER modals & tools overlays
                    // so status notices emitted inside tools overlays are always visible on top.
                    overlays::render_undo_toast(app, ui, &palette);
                    overlays::render_status_toast(app, ui, &palette);

                    // Floating drag preview rendered topmost and offset away from pointer
                    overlays::render_drag_preview(app, ui, &palette);
                    if let Some(mr) = app.main_view.marquee_rect
                        && mr.w > 0.0
                        && mr.h > 0.0
                    {
                        ui.overlay(Place::At(mr.x, mr.y))
                            .w(mr.w)
                            .h(mr.h)
                            .bg(palette.accent.alpha(0.14))
                            .border(1.0, palette.accent)
                            .children(|_| {});
                    }
                });
            });

        // Smooth fading collapsed strip/corner indicator while sliding into dock (`0.65..1.0`).
        if edge_fade_visible {
            render_collapsed_edge_overlay(app, ui, &palette);
        }
    });

    if app.main_view.drag.active.is_some() {
        let cursor = if app.main_view.drag.drop_clash {
            CursorIcon::NotAllowed
        } else if app.main_view.drag.copy_mode {
            CursorIcon::Copy
        } else {
            CursorIcon::Grabbing
        };
        ui.set_cursor(cursor);
    }

    handle_marquee_selection(app, ui);
    handle_blank_window_drag(app, ui);

    // Post-render Escape & modal default-confirm keys (after widgets, `ui.select`, and buttons).
    input::handle_post_render_keys(app, ui, composing_blocked, post_key_ctx);

    // Arm passive window-level IME when `type_to_search` is enabled and no overlay/modal owns
    // input, enabling Chinese IME composition right from the idle launcher (even if a non-text
    // button or nav tab held focus) without stealing keys or adding visual clutter.
    if app.settings.type_to_search
        && !app.main_view.search_open
        && !modal_or_tools_open
        && !app.main_view.batch_mode
        && !app.main_view.more_open
    {
        let anchor = app
            .main_view
            .passive_ime_anchor
            .filter(|r| r.w > 0.0 && r.h > 0.0)
            .unwrap_or(cpui::Rect::new(12.0, 6.0, 28.0, 28.0));
        ui.enable_passive_ime(anchor);
    }

    // Update IME composition memory for next frame (also capturing widget-level IME if active).
    app.main_view.was_composing = app.main_view.composing;
}

fn blank_window_drag_allowed(
    pressed: bool,
    down: bool,
    command: bool,
    blocked: bool,
    has_topmost_hit: bool,
    hit_is_blank_background: bool,
) -> bool {
    pressed && down && !command && !blocked && (!has_topmost_hit || hit_is_blank_background)
}

fn handle_blank_window_drag(app: &mut CpuiApp, ui: &mut Ui<'_>) {
    let blocked = app.main_view.blocks_background()
        || app.tools_state.any_open()
        || app.main_view.search_open
        || app.main_view.batch_mode
        || app.main_view.more_open
        || app.main_view.titlebar_pressed
        || app.main_view.drag.active.is_some();
    let topmost_id = ui
        .input()
        .pointer
        .and_then(|(px, py)| ui.topmost_widget_at(px, py));
    let hit_is_blank =
        topmost_id.is_none_or(|id| app.main_view.blank_drag_zones_prev.contains(&id));
    if blank_window_drag_allowed(
        ui.input().pressed,
        ui.input().down,
        ui.input().command,
        blocked,
        topmost_id.is_some(),
        hit_is_blank,
    ) {
        emit(app, UiCommand::StartBlankDrag);
    }
}

fn point_in_rect(r: &cpui::Rect, x: f32, y: f32) -> bool {
    x >= r.x && x < r.x + r.w && y >= r.y && y < r.y + r.h
}

fn rects_intersect(a: &cpui::Rect, b: &cpui::Rect) -> bool {
    a.x < b.x + b.w && a.x + a.w > b.x && a.y < b.y + b.h && a.y + a.h > b.y
}

fn rect_intersection(a: cpui::Rect, b: cpui::Rect) -> Option<cpui::Rect> {
    let x0 = a.x.max(b.x);
    let y0 = a.y.max(b.y);
    let x1 = (a.x + a.w).min(b.x + b.w);
    let y1 = (a.y + a.h).min(b.y + b.h);
    if x1 > x0 && y1 > y0 {
        Some(cpui::Rect::new(x0, y0, x1 - x0, y1 - y0))
    } else {
        None
    }
}

fn marquee_selection_ids_clipped(
    item_rects: &[(i64, cpui::Rect)],
    marquee: cpui::Rect,
    clip: cpui::Rect,
    base: &[i64],
) -> std::collections::HashSet<i64> {
    let mut out: std::collections::HashSet<i64> = base.iter().copied().collect();
    let Some(clipped_marquee) = rect_intersection(marquee, clip) else {
        return out;
    };
    for &(id, r) in item_rects {
        if let Some(vis_r) = rect_intersection(r, clip)
            && rects_intersect(&vis_r, &clipped_marquee)
        {
            out.insert(id);
        }
    }
    out
}

fn handle_marquee_selection(app: &mut CpuiApp, ui: &mut Ui<'_>) {
    let blocked = app.main_view.blocks_background()
        || app.tools_state.any_open()
        || app.main_view.titlebar_pressed
        || app.main_view.drag.active.is_some()
        || app.main_view.batch_mode
        || app.main_view.search_open
        || app.main_view.more_open;

    let pointer = ui.input().pointer;
    if ui.input().cancel || (ui.input().released && !ui.input().down) {
        app.main_view.marquee_origin = None;
        app.main_view.marquee_active = false;
        app.main_view.marquee_rect = None;
        return;
    }

    let clip = app.main_view.marquee_clip_rect;
    if ui.input().pressed {
        let hit_grid_blank = !blocked
            && clip.w > 0.0
            && clip.h > 0.0
            && pointer.is_some_and(|(px, py)| {
                let top = ui.topmost_widget_at(px, py);
                let top_ok = top.is_none()
                    || top == app.main_view.grid_scroll_id
                    || top.is_some_and(|id| app.main_view.marquee_blank_ids_prev.contains(&id));
                top_ok
                    && point_in_rect(&clip, px, py)
                    && !app
                        .main_view
                        .marquee_item_rects
                        .iter()
                        .any(|(_, r)| point_in_rect(r, px, py))
                    && !app
                        .main_view
                        .marquee_header_rects
                        .iter()
                        .any(|r| point_in_rect(r, px, py))
            });
        if let (true, Some(pt)) = (hit_grid_blank, pointer) {
            let additive = ui.input().command || (platform::key_modifiers() & 2 != 0);
            app.main_view.marquee_origin = Some(pt);
            app.main_view.marquee_active = false;
            app.main_view.marquee_additive = additive;
            app.main_view.marquee_base = app.browsing.selected.iter().copied().collect::<Vec<_>>();
            app.main_view.marquee_rect = None;
            if !additive {
                app.browsing.clear_selection();
            }
        } else {
            app.main_view.marquee_origin = None;
            app.main_view.marquee_active = false;
            app.main_view.marquee_rect = None;
        }
        return;
    }

    if blocked || !ui.input().down || app.main_view.marquee_origin.is_none() {
        if blocked || !ui.input().down {
            app.main_view.marquee_origin = None;
            app.main_view.marquee_active = false;
            app.main_view.marquee_rect = None;
        }
        return;
    }

    let Some((ox, oy)) = app.main_view.marquee_origin else {
        return;
    };
    let Some((px, py)) = pointer else {
        return;
    };
    if !app.main_view.marquee_active && ((px - ox).abs() > 4.0 || (py - oy).abs() > 4.0) {
        app.main_view.marquee_active = true;
    }
    if !app.main_view.marquee_active {
        return;
    }

    let raw_mr = cpui::Rect::new(ox.min(px), oy.min(py), (px - ox).abs(), (py - oy).abs());
    let Some(mr) = rect_intersection(raw_mr, clip) else {
        app.main_view.marquee_rect = None;
        return;
    };
    let base: Vec<i64> = if app.main_view.marquee_additive {
        app.main_view.marquee_base.clone()
    } else {
        Vec::new()
    };
    let mut selected =
        marquee_selection_ids_clipped(&app.main_view.marquee_item_rects, mr, clip, &base);
    // Keep read-only linked-folder mirror entries out of multi-selection, matching batch rules.
    let item_ids: Vec<i64> = selected.iter().copied().collect();
    for id in item_ids {
        let linked = app
            .icon_index
            .get(&id)
            .and_then(|slot| app.entries.get(slot.index))
            .is_some_and(|e| app.settings.is_linked_category(e.collection_id));
        if linked {
            selected.remove(&id);
        }
    }
    app.browsing.selected = selected;
    app.main_view.selected_id = 0;
    app.main_view.keyboard_focus = false;
    app.main_view.nav_focus = None;
    app.main_view.marquee_rect = Some(mr);
    ui.request_repaint();
}

/// Renders the docked edge strip or corner indicator matching `ui/app.slint` lines 1667-1700.
#[inline(never)]
fn render_collapsed_edge_overlay(app: &CpuiApp, ui: &mut Ui<'_>, palette: &FluentPalette) {
    let Some(edge) = app.main_view.dock_edge else {
        return;
    };
    let strip = app.main_view.edge_strip_dip;
    if strip <= 0.0 || app.main_view.edge_progress <= 0.78 {
        return;
    }
    let opacity = ((app.main_view.edge_progress - 0.78) / 0.22).clamp(0.0, 1.0);
    let hairline = palette.hairline;

    match edge {
        Edge::TopLeft | Edge::TopRight | Edge::BottomLeft | Edge::BottomRight => {
            let dock_left = matches!(edge, Edge::TopLeft | Edge::BottomLeft);
            let dock_top = matches!(edge, Edge::TopLeft | Edge::TopRight);
            let mut box_ = ui
                .column()
                .absolute()
                .w(strip)
                .h(strip)
                .bg(palette.accent)
                .opacity(opacity);
            box_ = if dock_left {
                box_.right(0)
            } else {
                box_.left(0)
            };
            box_ = if dock_top {
                box_.bottom(0)
            } else {
                box_.top(0)
            };
            box_.children(|_| {});
        }
        Edge::Left | Edge::Right | Edge::Top => {
            let strip_bg = palette.navigation.mix(palette.accent, 0.12);
            let stroke_bg = palette.stroke.mix(palette.accent, 0.45);
            let show_pill = strip >= 3.0 * hairline;
            let pill_thickness = (strip - 2.5 * hairline).clamp(hairline, 2.5);

            let mut container = ui.stack().absolute().bg(strip_bg).opacity(opacity);
            container = match edge {
                Edge::Left => container.right(0).top(0).bottom(0).w(strip),
                Edge::Right => container.left(0).top(0).bottom(0).w(strip),
                Edge::Top => container.left(0).right(0).bottom(0).h(strip),
                _ => container,
            };
            container.children(|ui| {
                // Subtle 1-physical-px outer stroke keeps even a 1px strip legible on any wallpaper.
                match edge {
                    Edge::Left => {
                        ui.column()
                            .absolute()
                            .bg(stroke_bg)
                            .right(0)
                            .top(0)
                            .bottom(0)
                            .w(hairline)
                            .children(|_| {});
                    }
                    Edge::Right => {
                        ui.column()
                            .absolute()
                            .bg(stroke_bg)
                            .left(0)
                            .top(0)
                            .bottom(0)
                            .w(hairline)
                            .children(|_| {});
                    }
                    Edge::Top => {
                        ui.column()
                            .absolute()
                            .bg(stroke_bg)
                            .left(0)
                            .right(0)
                            .bottom(0)
                            .h(hairline)
                            .children(|_| {});
                    }
                    _ => {}
                }

                // Centered accent grabber pill when strip width is >= 3 physical pixels.
                if show_pill {
                    let pill_color = palette.accent.alpha(0.55);
                    ui.column().fill().center().children(|ui| match edge {
                        Edge::Top => {
                            ui.column()
                                .w(36.0)
                                .h(pill_thickness)
                                .rounded(pill_thickness * 0.5)
                                .bg(pill_color)
                                .children(|_| {});
                        }
                        _ => {
                            ui.column()
                                .w(pill_thickness)
                                .h(36.0)
                                .rounded(pill_thickness * 0.5)
                                .bg(pill_color)
                                .children(|_| {});
                        }
                    });
                }
            });
        }
    }
}

/// Advances `InternalDragState` before rendering widgets and executes completed drops.
fn tick_drag_before_render(app: &mut CpuiApp, ui: &mut Ui<'_>, now: Instant) {
    let copy_mode = ui.input().command || (platform::key_modifiers() & 2 != 0);
    let pointer = ui.input().pointer;
    let down = ui.input().down;
    let released = ui.input().released;
    let cancelled = ui.input().cancel
        || ui.input().secondary
        || app.main_view.modal_open()
        || app.main_view.search_open
        || app.main_view.batch_mode
        || app.main_view.inline_edit.is_some()
        || app.tools_state.any_open();

    let (dropped, repaint_after) = app
        .main_view
        .drag
        .step(pointer, down, released, cancelled, copy_mode, now);

    if let Some(delay) = repaint_after {
        ui.request_repaint_after(delay);
    }

    if app.main_view.drag.active.is_none() {
        app.main_view.drop_clash_cache = None;
    }

    if let Some((payload, action, copy)) = dropped {
        execute_internal_drop(app, payload, action, copy);
    }
}

fn multi_selection_drop_ids(app: &CpuiApp, dest_cat: i64, copy: bool) -> Vec<i64> {
    app.entries
        .iter()
        .filter(|e| app.browsing.selected.contains(&e.id))
        .filter(|e| e.collection_id != dest_cat)
        .filter(|e| copy || !app.settings.is_linked_category(e.collection_id))
        .map(|e| e.id)
        .collect()
}

fn hash_ids_fingerprint(ids: &[i64]) -> u64 {
    use std::hash::{Hash, Hasher};
    let mut hasher = std::collections::hash_map::DefaultHasher::new();
    ids.hash(&mut hasher);
    hasher.finish()
}

fn execute_multi_drop(app: &mut CpuiApp, ids: Vec<i64>, dest_cat: i64, copy: bool) {
    if ids.is_empty() {
        return;
    }
    match app.store.batch_entries(&ids, Some(dest_cat), copy) {
        Ok(()) => {
            let n = ids.len();
            app.browsing.clear_selection();
            app.main_view.selected_id = 0;
            app.browsing.collapsed.remove(&dest_cat);
            app.main_view.drop_clash_cache = None;
            app.defer_control(move |app, ctrl| {
                app.report_refresh(ctrl);
                app.status(if i18n::is_en() {
                    format!("Processed {n} item(s)")
                } else {
                    format!("{}{} 个项目", if copy { "已复制 " } else { "已移动 " }, n)
                });
            });
        }
        Err(e) => app.status(e),
    }
}

fn execute_internal_drop(app: &mut CpuiApp, payload: DragPayload, action: DropAction, copy: bool) {
    match (payload, action) {
        (
            DragPayload::Entry {
                id,
                source_category,
                ..
            },
            DropAction::EntrySlot {
                before_id,
                after,
                dest_cat,
            },
        ) => {
            if app.settings.is_linked_category(dest_cat) {
                app.status(i18n::t(
                    "关联文件夹分类为只读镜像，不能拖入或拖出",
                    "Linked folder categories are read-only mirrors",
                ));
                return;
            }
            if app.browsing.selected.contains(&id) && app.browsing.selected.len() > 1 {
                let ids = multi_selection_drop_ids(app, dest_cat, copy);
                execute_multi_drop(app, ids, dest_cat, copy);
                return;
            }
            if app.settings.is_linked_category(source_category) {
                app.status(i18n::t(
                    "关联文件夹分类为只读镜像，不能拖入或拖出",
                    "Linked folder categories are read-only mirrors",
                ));
                return;
            }
            if id == before_id && !copy {
                return;
            }
            match app.store.place_entry(id, before_id, after, copy) {
                Ok(placed_id) => {
                    app.main_view.selected_id = placed_id;
                    app.browsing.collapsed.remove(&dest_cat);
                    app.main_view.drop_clash_cache = None;
                    app.defer_control(|app, ctrl| {
                        app.report_refresh(ctrl);
                        app.save_window(false, ctrl);
                    });
                }
                Err(e) => app.status(e),
            }
        }
        (
            DragPayload::Entry {
                id,
                source_category,
                ..
            },
            action @ (DropAction::CategoryEnd { dest_cat } | DropAction::CategoryTail { dest_cat }),
        ) => {
            if app.settings.is_linked_category(dest_cat) {
                app.status(i18n::t(
                    "关联文件夹分类为只读镜像，不能拖入或拖出",
                    "Linked folder categories are read-only mirrors",
                ));
                return;
            }
            // Multi-selection drag: dropping one of the selected cards onto a group/category
            // tab or category drop zone moves (or Ctrl-copies) the whole selection atomically.
            if app.browsing.selected.contains(&id) && app.browsing.selected.len() > 1 {
                let ids = multi_selection_drop_ids(app, dest_cat, copy);
                execute_multi_drop(app, ids, dest_cat, copy);
                return;
            }
            if app.settings.is_linked_category(source_category) {
                app.status(i18n::t(
                    "关联文件夹分类为只读镜像，不能拖入或拖出",
                    "Linked folder categories are read-only mirrors",
                ));
                return;
            }
            let allow_same_cat = matches!(action, DropAction::CategoryTail { .. });
            let result = if copy {
                app.store.copy_to_collection(id, dest_cat).map(Some)
            } else if source_category == dest_cat && !allow_same_cat {
                return;
            } else {
                app.store
                    .move_to_category_end(id, dest_cat)
                    .map(|()| Some(id))
            };
            match result {
                Ok(new_id) => {
                    if let Some(eid) = new_id {
                        app.main_view.selected_id = eid;
                    }
                    app.browsing.collapsed.remove(&dest_cat);
                    app.main_view.drop_clash_cache = None;
                    app.defer_control(|app, ctrl| {
                        app.report_refresh(ctrl);
                        app.save_window(false, ctrl);
                    });
                }
                Err(e) => app.status(e),
            }
        }
        (
            DragPayload::Collection { id, .. },
            DropAction::ReorderCollection { target_id, after },
        ) => {
            if id == target_id {
                return;
            }
            match app.store.reorder_collection_at(id, target_id, after) {
                Ok(()) => {
                    app.defer_control(|app, ctrl| {
                        app.report_refresh(ctrl);
                    });
                }
                Err(e) => app.status(e),
            }
        }
        (
            DragPayload::Collection {
                id,
                name,
                is_group: false,
            },
            DropAction::MoveCategoryToGroup { group_id },
        ) => match app.store.save_collection(Some(id), Some(group_id), &name) {
            Ok(_) => {
                app.group = group_id;
                app.collection = id;
                app.defer_control(|app, ctrl| {
                    app.report_refresh(ctrl);
                    app.save_window(false, ctrl);
                });
            }
            Err(e) => app.status(e),
        },
        _ => {}
    }
}

/// Evaluates whether dropping `entry_id` from `source_category` into `dest_cat` (as move or copy)
/// is valid or clashes with a duplicate `dup_key` in the destination category.
///
/// Returns `(can_drop, is_clash, status_hint)`. Uses a single-slot `(data_epoch, entry, dest, copy)`
/// cache so dragging over the same target never re-queries SQLite every frame.
pub(super) fn preview_entry_drop(
    app: &mut CpuiApp,
    entry_id: i64,
    source_category: i64,
    dest_cat: i64,
    copy: bool,
) -> (bool, bool, String) {
    if dest_cat == 0 {
        return (false, false, String::new());
    }
    if app.settings.is_linked_category(dest_cat) {
        return (
            false,
            true,
            i18n::t(
                "关联文件夹分类为只读镜像",
                "Linked folder category is read-only",
            )
            .into(),
        );
    }
    let multi = app.browsing.selected.contains(&entry_id) && app.browsing.selected.len() > 1;
    if !multi && app.settings.is_linked_category(source_category) {
        return (
            false,
            true,
            i18n::t(
                "关联文件夹分类为只读镜像",
                "Linked folder category is read-only",
            )
            .into(),
        );
    }
    let multi_ids = if multi {
        let ids = multi_selection_drop_ids(app, dest_cat, copy);
        if ids.is_empty() {
            return (false, false, String::new());
        }
        Some(ids)
    } else {
        None
    };
    let sel_hash = multi_ids.as_deref().map_or(0u64, hash_ids_fingerprint);
    let clashes = if let Some((epoch, cid, cdest, ccopy, chash, cached)) =
        app.main_view.drop_clash_cache
        && epoch == app.data_epoch
        && cid == entry_id
        && cdest == dest_cat
        && ccopy == copy
        && chash == sel_hash
    {
        cached
    } else {
        let computed = if let Some(ref ids) = multi_ids {
            app.store
                .batch_drop_clashes(ids, dest_cat, copy)
                .unwrap_or(false)
        } else {
            app.store
                .drop_clashes(entry_id, dest_cat, copy)
                .unwrap_or(false)
        };
        app.main_view.drop_clash_cache =
            Some((app.data_epoch, entry_id, dest_cat, copy, sel_hash, computed));
        computed
    };
    if clashes {
        let hint = if copy {
            i18n::t(
                "目标分类已有相同项目，无法复制",
                "Duplicate item exists in target",
            )
        } else {
            i18n::t(
                "目标分类已有相同项目，无法移入",
                "Duplicate item exists in target",
            )
        };
        return (false, true, hint.into());
    }
    let dest_name = app.collection_name(dest_cat);
    let hint = if let Some(ref ids) = multi_ids {
        let n = ids.len();
        if i18n::is_en() {
            format!(
                "{} {n} items · {dest_name}",
                if copy { "Copy" } else { "Move" }
            )
        } else {
            format!(
                "{} {n} 项到 · {dest_name}",
                if copy { "复制" } else { "移动" }
            )
        }
    } else if copy {
        format!("{} · {dest_name}", i18n::t("复制到", "Copy to"))
    } else if source_category != dest_cat {
        format!("{} · {dest_name}", i18n::t("移动到", "Move to"))
    } else {
        String::new()
    };
    (true, false, hint)
}

/// Returns all non-linked entry IDs currently visible in the active view (search results when
/// search is open, waterfall categories when rail is hidden, else active subcategory).
pub(super) fn selectable_ids_for_view(app: &CpuiApp) -> Vec<i64> {
    if app.main_view.search_open {
        return app
            .search_results
            .iter()
            .copied()
            .filter(|&id| !input::is_entry_linked(app, id))
            .collect();
    }
    if app.settings.hide_category_rail {
        let mut out = Vec::new();
        for cat in app
            .collections
            .iter()
            .filter(|c| c.parent_id == Some(app.group))
        {
            if app.settings.is_linked_category(cat.id) {
                continue;
            }
            for e in app.entries.iter().filter(|e| e.collection_id == cat.id) {
                out.push(e.id);
            }
        }
        out
    } else if app.settings.is_linked_category(app.collection) {
        Vec::new()
    } else {
        app.entries
            .iter()
            .filter(|e| e.collection_id == app.collection)
            .map(|e| e.id)
            .collect()
    }
}

/// Opens the inline name prompt to create a new group (`is_group == true`) or subcategory.
pub(super) fn open_inline_new(app: &mut CpuiApp, is_group: bool, parent_id: i64) {
    app.main_view.inline_error.clear();
    app.main_view.inline_text.clear();
    app.main_view.inline_edit = Some(if is_group {
        InlineEdit::NewGroup
    } else {
        InlineEdit::NewCategory {
            group_id: if parent_id != 0 { parent_id } else { app.group },
        }
    });
    app.main_view.focus_inline_next = true;
}

/// Opens the inline name prompt to rename an existing group or subcategory.
pub(super) fn open_inline_rename(app: &mut CpuiApp, id: i64) {
    let Some(col) = app.collections.iter().find(|c| c.id == id).cloned() else {
        return;
    };
    app.main_view.inline_error.clear();
    app.main_view.inline_edit = Some(InlineEdit::RenameCollection(id));
    app.main_view.inline_text = col.name;
    app.main_view.focus_inline_next = true;
}

/// Commits the inline new/rename group or subcategory modal directly against `app.store`.
pub(super) fn commit_inline_name(app: &mut CpuiApp) {
    let Some(edit) = app.main_view.inline_edit else {
        return;
    };
    let name = app.main_view.inline_text.clone();
    let result = match edit {
        InlineEdit::RenameCollection(id) => app
            .collections
            .iter()
            .find(|c| c.id == id)
            .cloned()
            .ok_or_else(|| {
                Error::Invalid(i18n::t("分类已不存在", "Category no longer exists").into())
            })
            .and_then(|c| app.store.save_collection(Some(id), c.parent_id, &name)),
        InlineEdit::NewGroup => app.store.save_collection(None, None, &name),
        InlineEdit::NewCategory { group_id } => {
            app.store.save_collection(None, Some(group_id), &name)
        }
    };
    match result {
        Ok(created) => {
            match edit {
                InlineEdit::NewGroup => {
                    app.group = created;
                    app.collection = created;
                    app.main_view.scroll_group_to_end_next = true;
                }
                InlineEdit::NewCategory { group_id } => {
                    app.group = group_id;
                    app.collection = created;
                    app.main_view.scroll_active_category_into_view = true;
                }
                InlineEdit::RenameCollection(_) => {}
            }
            app.main_view.inline_edit = None;
            app.main_view.inline_error.clear();
            app.main_view.inline_text.clear();
            app.defer_control(|app, ctrl| {
                app.report_refresh(ctrl);
                app.save_window(false, ctrl);
            });
        }
        Err(e) => {
            app.main_view.inline_error = e.to_string();
        }
    }
}

/// Opens the delete group/category dialog with migration destinations and discard option.
pub(super) fn open_delete_collection_modal(app: &mut CpuiApp, id: i64) {
    let Some(col) = app.collections.iter().find(|c| c.id == id).cloned() else {
        return;
    };
    let is_group = col.parent_id.is_none();
    let has_content = app.entries.iter().any(|e| e.collection_id == col.id)
        || app.collections.iter().any(|d| d.parent_id == Some(col.id));
    let destinations: Vec<(i64, String)> = app
        .collections
        .iter()
        .filter(|d| {
            d.id != col.id
                && d.parent_id != Some(col.id)
                && if is_group {
                    d.parent_id.is_none()
                } else {
                    d.parent_id.is_some() && !app.settings.is_linked_category(d.id)
                }
        })
        .map(|d| (d.id, app.collection_name(d.id).to_string()))
        .collect();
    app.main_view.modal = Some(MainModal::DeleteCollection(DeleteCollectionModal {
        id: col.id,
        name: col.name,
        is_group,
        has_content,
        destinations,
        selected_dest: 0,
        discard: false,
        error: String::new(),
    }));
}

/// Opens the in-window search overlay seeded with `initial` text (used by `type_to_search`).
pub(super) fn open_search_with_text(app: &mut CpuiApp, initial: String) {
    if !app.main_view.search_open {
        app.main_view.search_saved_selection = app.main_view.selected_id;
    }
    app.clear_non_batch_selection();
    app.main_view.nav_focus = None;
    app.main_view.non_grid_focused = false;
    app.main_view.search_open = true;
    app.main_view.search_from_typing = true;
    app.main_view.search_query = initial;
    app.main_view.focus_search_next = true;
    app.main_view.search_select_all_next = false;
    app.main_view.search_caret_end_next = true;
    input::normalize_search_scope(app);
    app.refresh_search_results();
}

/// Closes the search overlay and restores the pre-search grid selection when still valid.
pub(super) fn close_search_and_restore(app: &mut CpuiApp) {
    let restore = app.main_view.search_saved_selection;
    app.main_view.search_open = false;
    app.main_view.search_from_typing = false;
    app.main_view.focus_search_next = false;
    app.main_view.search_query.clear();
    app.main_view.search_input_focused = false;
    app.main_view.search_select_all_next = false;
    app.main_view.search_caret_end_next = false;
    app.search_results.clear();
    if restore != 0 && app.icon_index.contains_key(&restore) {
        app.main_view.selected_id = restore;
    } else if !app.icon_index.contains_key(&app.main_view.selected_id) {
        app.main_view.selected_id = 0;
    }
}

/// Enters batch multi-select mode cleanly.
pub(super) fn enter_batch_mode(app: &mut CpuiApp) {
    app.main_view.drag.cancel();
    app.main_view.batch_mode = true;
    app.main_view.batch_popover_open = false;
    app.main_view.clear_batch_modals();
}

/// Exits batch multi-select mode and clears all batch modal/selection state.
pub(super) fn exit_batch_mode(app: &mut CpuiApp) {
    app.main_view.batch_mode = false;
    app.main_view.batch_popover_open = false;
    app.main_view.clear_batch_modals();
    app.browsing.clear_selection();
}

/// Deletes `ids` via `Store::remove_with_undo` and arms the 8-second Undo toast banner.
/// Returns `true` when items were removed and the undo banner was armed.
pub(super) fn remove_entries_with_undo(app: &mut CpuiApp, ids: &[i64]) -> bool {
    let writable: Vec<i64> = ids
        .iter()
        .copied()
        .filter(|&id| !input::is_entry_linked(app, id))
        .collect();
    if writable.is_empty() {
        return false;
    }
    if app.editor_state.open && writable.contains(&app.editor_state.editing_id) {
        app.status(i18n::t(
            "请先关闭此项目的编辑窗口",
            "Close the editor window for this item first",
        ));
        return false;
    }
    let count = writable.len();
    match app.store.remove_with_undo(&writable) {
        Ok(()) => {
            let now = Instant::now();
            app.tools_state.undo_count = 0;
            app.tools_state.undo_error.clear();
            app.tools_state.undo_expires_at = None;
            app.main_view.undo_toast = UndoToastState {
                count,
                data_epoch: app.data_epoch,
                error: String::new(),
                started_at: Some(now),
                elapsed_before_pause: Duration::ZERO,
                hovered: false,
            };
            app.main_view.drop_clash_cache = None;
            app.defer_control(|app, ctrl| {
                app.report_refresh(ctrl);
            });
            true
        }
        Err(e) => {
            app.status(e);
            false
        }
    }
}

/// Launches a native file/folder picker on a background thread via `app.run_file_dialog` to
/// relocate a broken target and refresh its icon.
pub(super) fn begin_relocate_dialog(app: &mut CpuiApp, id: i64) {
    if app.editor_state.open && app.editor_state.editing_id == id {
        app.status(i18n::t(
            "请先关闭此项目的编辑窗口",
            "Close the editor for this item first",
        ));
        return;
    }
    let Some(entry) = app.entries.iter().find(|e| e.id == id).cloned() else {
        app.main_view.clear_relocate_modal();
        return;
    };
    let is_folder = matches!(entry.target, Target::Folder { .. });
    let relative = app.settings.relative_paths;
    let started = app.run_file_dialog(
        move || {
            if is_folder {
                platform::pick_folder()
            } else {
                platform::pick_file(None)
            }
        },
        move |app, picked| {
            let Some(path) = picked else {
                return;
            };
            if app.editor_state.open && app.editor_state.editing_id == id {
                app.status(i18n::t(
                    "请先关闭此项目的编辑窗口",
                    "Close the editor for this item first",
                ));
                return;
            }
            let Some(original) = app.entries.iter().find(|e| e.id == id).cloned() else {
                app.main_view.clear_relocate_modal();
                return;
            };
            let raw = path.to_string_lossy().into_owned();
            let stored = paths::convert(&raw, &app.data_dir, relative).unwrap_or(raw);
            let mut updated = original.clone();
            match original.target.with_path(&stored).and_then(|target| {
                updated.target = target;
                app.store.relocate_entry_checked(&updated, &original)
            }) {
                Ok(()) => {
                    app.main_view.clear_relocate_modal();
                    app.tools_state.broken_items.retain(|item| item.id != id);
                    app.status(i18n::t("已更新目标路径", "Target path updated"));
                    let target_for_icon = updated.target.clone();
                    app.defer_control(move |app, ctrl| {
                        app.report_refresh(ctrl);
                        app.fill_icons(vec![(id, target_for_icon)]);
                    });
                }
                Err(e) => app.status(e),
            }
        },
    );
    if !started {
        app.status(i18n::t(
            "请先关闭当前打开的文件对话框",
            "Close the active file dialog first",
        ));
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use cpui::{Key, KeyCode, Shortcut};
    use raptim_core::{
        model::{Collection, Entry, Target},
        session::{GridLayout, GridNav},
    };
    use tempfile::tempdir;

    #[test]
    fn blank_window_drag_allowed_only_on_blank_background_press() {
        // Plain press on a pure background (no hit widget) or a whitelisted blank container.
        assert!(blank_window_drag_allowed(
            true, true, false, false, false, false
        ));
        assert!(blank_window_drag_allowed(
            true, true, false, false, true, true
        ));

        // Press on an interactive widget (tab, card, button, scrollbar) never drags the window.
        assert!(!blank_window_drag_allowed(
            true, true, false, false, true, false
        ));
        // No primary-button press, Ctrl held, or modal/overlay blocking background.
        assert!(!blank_window_drag_allowed(
            false, true, false, false, false, true
        ));
        assert!(!blank_window_drag_allowed(
            true, false, false, false, false, true
        ));
        assert!(!blank_window_drag_allowed(
            true, true, true, false, false, true
        ));
        assert!(!blank_window_drag_allowed(
            true, true, false, true, false, true
        ));
    }

    #[test]
    fn blank_window_drag_zones_exclude_group_and_category_tabs() {
        use cpui::{App, Context, Offscreen};

        struct DragZoneHarness {
            app: CpuiApp,
            probes: Vec<(f32, f32)>,
            topmost_ids: Vec<Option<cpui::Id>>,
        }
        impl App for DragZoneHarness {
            fn ui(&mut self, ui: &mut Ui<'_>) {
                render(&mut self.app, ui);
                self.topmost_ids = self
                    .probes
                    .iter()
                    .map(|&(x, y)| ui.topmost_widget_at(x, y))
                    .collect();
            }
        }

        let dir = tempdir().unwrap();
        let mut app = CpuiApp::new_headless_for_preview(dir.path().to_path_buf(), false, true)
            .expect("headless app");
        app.store.ensure_categories().unwrap();
        app.refresh().unwrap();

        let (light, _) = crate::theme::themes();
        let mut surface = Offscreen::new(720.0, 420.0, 1.0).unwrap();
        let mut ctx = Context::new(light);
        let mut harness = DragZoneHarness {
            app,
            probes: Vec::new(),
            topmost_ids: Vec::new(),
        };
        for _ in 0..3 {
            ctx.frame(&mut surface, &mut harness);
        }

        let blanks = harness.app.main_view.blank_drag_zones_prev.clone();
        assert!(
            !blanks.is_empty(),
            "blank background widgets should register"
        );

        let mut tab_centers = Vec::new();
        for r in harness.app.main_view.group_rects.values() {
            tab_centers.push((r.x + r.w * 0.5, r.y + r.h * 0.5));
        }
        for r in harness.app.main_view.cat_rects.values() {
            tab_centers.push((r.x + r.w * 0.5, r.y + r.h * 0.5));
        }
        assert!(!tab_centers.is_empty(), "group/category tab rects exist");

        // Sample a grid of points over the window: find ones that qualify as blank background.
        let area = harness.app.main_view.grid_area_rect;
        assert!(area.w > 0.0 && area.h > 0.0);
        let mut blank_samples = Vec::new();
        for i in 1..8 {
            for j in 1..8 {
                blank_samples.push((
                    area.x + area.w * i as f32 / 8.0,
                    area.y + area.h * j as f32 / 8.0,
                ));
            }
        }

        let n_tabs = tab_centers.len();
        harness.probes = tab_centers.into_iter().chain(blank_samples).collect();
        ctx.frame(&mut surface, &mut harness);
        for (i, top) in harness.topmost_ids[..n_tabs].iter().enumerate() {
            assert!(
                top.is_none_or(|id| !blanks.contains(&id)),
                "tab #{i} at {:?} must not be a blank drag zone",
                harness.probes[i]
            );
        }
        let blank_hits = harness.topmost_ids[n_tabs..]
            .iter()
            .filter(|top| top.is_none_or(|id| blanks.contains(&id)))
            .count();
        assert_eq!(
            blank_hits, 0,
            "workspace left-drag is reserved for marquee, not window move"
        );
    }

    #[test]
    fn marquee_selection_ids_unions_base_and_intersections() {
        let items = vec![
            (1, cpui::Rect::new(10.0, 10.0, 50.0, 50.0)),
            (2, cpui::Rect::new(70.0, 10.0, 50.0, 50.0)),
            (3, cpui::Rect::new(130.0, 10.0, 50.0, 50.0)),
            (4, cpui::Rect::new(10.0, -60.0, 50.0, 50.0)),
        ];
        let clip = cpui::Rect::new(0.0, 0.0, 200.0, 100.0);
        // Box covers item 1 fully, overlaps item 2 slightly, extends above clip to touch hidden item 4.
        let m = cpui::Rect::new(5.0, -20.0, 70.0, 65.0);
        let sel = marquee_selection_ids_clipped(&items, m, clip, &[]);
        assert_eq!(sel, std::collections::HashSet::from([1, 2]));
        let additive = marquee_selection_ids_clipped(&items, m, clip, &[3]);
        assert_eq!(additive, std::collections::HashSet::from([1, 2, 3]));
    }

    #[test]
    fn multi_selected_drop_to_category_moves_batch_and_preserves_on_clash() {
        let dir = tempdir().unwrap();
        let mut app =
            CpuiApp::new_headless_for_preview(dir.path().to_path_buf(), false, true).unwrap();
        app.store.ensure_categories().unwrap();
        app.refresh().unwrap();
        let cat_a = app.collection;
        let group_id = app
            .collections
            .iter()
            .find(|c| c.id == cat_a)
            .and_then(|c| c.parent_id)
            .unwrap();
        let cat_b = app
            .store
            .save_collection(None, Some(group_id), "DestB")
            .unwrap();
        let cat_c = app
            .store
            .save_collection(None, Some(group_id), "DestC")
            .unwrap();

        let mut save = |cat: i64, name: &str, url: &str| -> i64 {
            app.store
                .save_entry(&Entry {
                    id: 0,
                    collection_id: cat,
                    name: name.into(),
                    target: Target::Url { url: url.into() },
                    icon: Vec::new(),
                    aliases: String::new(),
                    notes: String::new(),
                    position: 0,
                })
                .unwrap()
        };
        let id1 = save(cat_a, "One", "https://example.com/one");
        let id2 = save(cat_a, "Two", "https://example.com/two");
        let id3 = save(cat_a, "Three", "https://example.com/three");
        let id4 = save(cat_a, "Four", "https://example.com/four");
        save(cat_c, "DupThree", "https://example.com/three");
        app.refresh().unwrap();

        // Normal multi-selection drag to cat_b moves both selected items and clears selection.
        app.browsing.selected = std::collections::HashSet::from([id1, id2]);
        execute_internal_drop(
            &mut app,
            DragPayload::Entry {
                id: id1,
                name: "One".into(),
                source_category: cat_a,
                kind: 5,
            },
            DropAction::CategoryEnd { dest_cat: cat_b },
            false,
        );
        let entries = app.store.entries().unwrap();
        assert_eq!(
            entries.iter().find(|e| e.id == id1).unwrap().collection_id,
            cat_b
        );
        assert_eq!(
            entries.iter().find(|e| e.id == id2).unwrap().collection_id,
            cat_b
        );
        assert!(app.browsing.selected.is_empty());

        // Conflicting batch drop to cat_c is atomic: preview flags clash and neither moves.
        app.browsing.selected = std::collections::HashSet::from([id3, id4]);
        let (preview_valid, preview_clash, _) =
            preview_entry_drop(&mut app, id4, cat_a, cat_c, false);
        assert!(
            !preview_valid,
            "batch preview must report clash on sibling item"
        );
        assert!(preview_clash, "batch preview must mark clash=true");

        execute_internal_drop(
            &mut app,
            DragPayload::Entry {
                id: id3,
                name: "Three".into(),
                source_category: cat_a,
                kind: 5,
            },
            DropAction::CategoryEnd { dest_cat: cat_c },
            false,
        );
        let entries = app.store.entries().unwrap();
        assert_eq!(
            entries.iter().find(|e| e.id == id3).unwrap().collection_id,
            cat_a
        );
        assert_eq!(
            entries.iter().find(|e| e.id == id4).unwrap().collection_id,
            cat_a
        );
        assert_eq!(app.browsing.selected.len(), 2);

        // Cross-category drop onto a card slot (`EntrySlot`) also moves the entire selection atomically.
        let anchor_id = entries.iter().find(|e| e.id == id1).unwrap().id;
        execute_internal_drop(
            &mut app,
            DragPayload::Entry {
                id: id3,
                name: "Three".into(),
                source_category: cat_a,
                kind: 5,
            },
            DropAction::EntrySlot {
                before_id: anchor_id,
                after: false,
                dest_cat: cat_b,
            },
            false,
        );
        let entries = app.store.entries().unwrap();
        assert_eq!(
            entries.iter().find(|e| e.id == id3).unwrap().collection_id,
            cat_b
        );
        assert_eq!(
            entries.iter().find(|e| e.id == id4).unwrap().collection_id,
            cat_b
        );
        assert!(app.browsing.selected.is_empty());
    }

    #[test]
    fn marquee_drag_on_workspace_blank_selects_items_without_window_drag() {
        use cpui::{App, Context, Offscreen};

        struct MH {
            app: CpuiApp,
        }
        impl App for MH {
            fn ui(&mut self, ui: &mut Ui<'_>) {
                render(&mut self.app, ui);
            }
        }

        let dir = tempdir().unwrap();
        let mut app =
            CpuiApp::new_headless_for_preview(dir.path().to_path_buf(), false, true).unwrap();
        app.store.ensure_categories().unwrap();
        app.refresh().unwrap();
        let cat_a = app.collection;
        for k in 0..4 {
            app.store
                .save_entry(&Entry {
                    id: 0,
                    collection_id: cat_a,
                    name: format!("Item {k}"),
                    target: Target::Url {
                        url: format!("https://example.com/{k}"),
                    },
                    icon: Vec::new(),
                    aliases: String::new(),
                    notes: String::new(),
                    position: k,
                })
                .unwrap();
        }
        app.refresh().unwrap();

        let (light, _) = crate::theme::themes();
        let mut surface = Offscreen::new(720.0, 420.0, 1.0).unwrap();
        let mut ctx = Context::new(light);
        let mut h = MH { app };
        for _ in 0..4 {
            ctx.frame(&mut surface, &mut h);
        }

        let mut ir: Vec<(i64, cpui::Rect)> = h.app.main_view.marquee_item_rects.clone();
        assert!(ir.len() >= 4, "expected at least 4 rendered item cards");
        ir.sort_by_key(|(id, _)| *id);
        // Choose a start point strictly inside `marquee_clip_rect` and outside every item rect
        // without assuming a specific inter-card gap width.
        let target_a = ir[0];
        let r0 = target_a.1;
        let clip = h.app.main_view.marquee_clip_rect;
        let x0 = (r0.x + clip.x) * 0.5;
        let y0 = (r0.y + clip.y) * 0.5;
        let x1 = r0.x + r0.w * 0.5;
        let y1 = r0.y + r0.h * 0.5;
        let on_item = h
            .app
            .main_view
            .marquee_item_rects
            .iter()
            .any(|(_, r)| point_in_rect(r, x0, y0));
        assert!(
            point_in_rect(&clip, x0, y0) && !on_item,
            "start corner must be blank inside clip"
        );
        let (sx, sy) = (x0, y0);

        while h.app.events_rx.try_recv().is_ok() {}
        ctx.input.pointer = Some((sx, sy));
        ctx.input.pressed = true;
        ctx.input.down = true;
        ctx.frame(&mut surface, &mut h);
        ctx.input.pressed = false;
        // Drag into target_a center so we never touch neighboring cards.
        ctx.input.pointer = Some((x0, y0));
        ctx.frame(&mut surface, &mut h);
        ctx.input.pointer = Some((x1, y1));
        ctx.frame(&mut surface, &mut h);
        ctx.input.pointer = Some((x1, y1));
        ctx.input.released = true;
        ctx.input.down = false;
        ctx.frame(&mut surface, &mut h);
        ctx.input.released = false;

        let mut got_window_drag = false;
        while let Ok(ev) = h.app.events_rx.try_recv() {
            if matches!(ev, AppEvent::UiCommand(UiCommand::StartBlankDrag)) {
                got_window_drag = true;
            }
        }
        assert!(!got_window_drag, "marquee must not start window drag");
        assert!(
            h.app.main_view.marquee_rect.is_none(),
            "marquee box cleared on release"
        );
        assert_eq!(
            h.app.browsing.selected.len(),
            1,
            "marquee enclosing one item rect should select exactly that 1 item"
        );
        assert!(h.app.browsing.selected.contains(&target_a.0));
    }

    #[test]
    fn marquee_clears_keyboard_focus_so_enter_cannot_launch_stale_item_and_escape_clears_selection()
    {
        use cpui::{App, Context, Offscreen};
        struct MH {
            app: CpuiApp,
        }
        impl App for MH {
            fn ui(&mut self, ui: &mut Ui<'_>) {
                render(&mut self.app, ui);
            }
        }

        let dir = tempdir().unwrap();
        let mut app =
            CpuiApp::new_headless_for_preview(dir.path().to_path_buf(), false, true).unwrap();
        app.store.ensure_categories().unwrap();
        app.refresh().unwrap();
        let cat_a = app.collection;
        let mut ids = Vec::new();
        for k in 0..4 {
            let id = app
                .store
                .save_entry(&Entry {
                    id: 0,
                    collection_id: cat_a,
                    name: format!("Item {k}"),
                    target: Target::Url {
                        url: format!("https://example.com/focus/{k}"),
                    },
                    icon: Vec::new(),
                    aliases: String::new(),
                    notes: String::new(),
                    position: k,
                })
                .unwrap();
            ids.push(id);
        }
        app.refresh().unwrap();
        app.main_view.selected_id = ids[0];
        app.main_view.keyboard_focus = true;

        let (light, _) = crate::theme::themes();
        let mut surface = Offscreen::new(720.0, 420.0, 1.0).unwrap();
        let mut ctx = Context::new(light);
        let mut h = MH { app };
        for _ in 0..4 {
            ctx.frame(&mut surface, &mut h);
        }

        let clip = h.app.main_view.marquee_clip_rect;
        let r1 = h
            .app
            .main_view
            .marquee_item_rects
            .iter()
            .find(|(id, _)| *id == ids[1])
            .map(|(_, r)| *r)
            .unwrap();
        let sx = (clip.x + r1.x) * 0.5;
        let sy = (clip.y + r1.y) * 0.5;
        while h.app.events_rx.try_recv().is_ok() {}
        ctx.input.pointer = Some((sx, sy));
        ctx.input.pressed = true;
        ctx.input.down = true;
        ctx.frame(&mut surface, &mut h);
        ctx.input.pressed = false;
        ctx.input.pointer = Some((r1.x + r1.w * 0.5, r1.y + r1.h * 0.5));
        ctx.frame(&mut surface, &mut h);
        ctx.frame(&mut surface, &mut h);
        ctx.input.released = true;
        ctx.input.down = false;
        ctx.frame(&mut surface, &mut h);
        ctx.input.released = false;

        assert!(!h.app.browsing.selected.is_empty());
        assert_eq!(h.app.main_view.selected_id, 0);
        assert!(!h.app.main_view.keyboard_focus);

        // Press Enter: must NOT launch the previously focused item ids[0].
        while h.app.events_rx.try_recv().is_ok() {}
        ctx.input.keys.push(cpui::Key::Enter);
        ctx.frame(&mut surface, &mut h);
        ctx.input.keys.clear();
        let mut launched = Vec::new();
        while let Ok(ev) = h.app.events_rx.try_recv() {
            if let AppEvent::UiCommand(UiCommand::LaunchEntry { id, .. }) = ev {
                launched.push(id);
            }
        }
        assert!(
            launched.is_empty(),
            "Enter must not launch stale item: {launched:?}"
        );

        // Press Escape: must clear marquee selection without emitting CollapseOrHideOnEscape.
        ctx.input.keys.push(cpui::Key::Escape);
        ctx.frame(&mut surface, &mut h);
        ctx.input.keys.clear();
        let mut hid = false;
        while let Ok(ev) = h.app.events_rx.try_recv() {
            if matches!(ev, AppEvent::UiCommand(UiCommand::CollapseOrHideOnEscape)) {
                hid = true;
            }
        }
        assert!(!hid, "Escape must clear marquee selection before hiding");
        assert!(h.app.browsing.selected.is_empty());
    }

    #[test]
    fn batch_scrollbar_drag_does_not_arm_marquee_or_clear_checks() {
        use cpui::{App, Context, Offscreen};
        struct MH {
            app: CpuiApp,
        }
        impl App for MH {
            fn ui(&mut self, ui: &mut Ui<'_>) {
                render(&mut self.app, ui);
            }
        }

        let dir = tempdir().unwrap();
        let mut app =
            CpuiApp::new_headless_for_preview(dir.path().to_path_buf(), false, true).unwrap();
        app.store.ensure_categories().unwrap();
        app.refresh().unwrap();
        let cat_a = app.collection;
        let mut first_id = 0;
        for k in 0..40 {
            let id = app
                .store
                .save_entry(&Entry {
                    id: 0,
                    collection_id: cat_a,
                    name: format!("ScrollItem {k}"),
                    target: Target::Url {
                        url: format!("https://example.com/scroll/{k}"),
                    },
                    icon: Vec::new(),
                    aliases: String::new(),
                    notes: String::new(),
                    position: k,
                })
                .unwrap();
            if k == 0 {
                first_id = id;
            }
        }
        app.refresh().unwrap();
        app.main_view.batch_mode = true;
        app.browsing.selected.insert(first_id);

        let (light, _) = crate::theme::themes();
        let mut surface = Offscreen::new(560.0, 320.0, 1.0).unwrap();
        let mut ctx = Context::new(light);
        let mut h = MH { app };
        for _ in 0..4 {
            ctx.frame(&mut surface, &mut h);
        }

        let area = h.app.main_view.grid_area_rect;
        let sb_x = area.right() - 6.0;
        let sb_y = area.y + 40.0;
        ctx.input.pointer = Some((sb_x, sb_y));
        ctx.input.pressed = true;
        ctx.input.down = true;
        ctx.frame(&mut surface, &mut h);
        ctx.input.pressed = false;
        ctx.input.pointer = Some((sb_x, sb_y + 120.0));
        ctx.frame(&mut surface, &mut h);
        ctx.frame(&mut surface, &mut h);
        assert!(!h.app.main_view.marquee_active);
        assert!(h.app.browsing.selected.contains(&first_id));
        ctx.input.released = true;
        ctx.input.down = false;
        ctx.frame(&mut surface, &mut h);
        ctx.input.released = false;
        assert!(h.app.browsing.selected.contains(&first_id));
    }

    #[test]
    fn scrolled_marquee_excludes_cards_above_viewport_clip() {
        use cpui::{App, Context, Offscreen};
        struct MH {
            app: CpuiApp,
        }
        impl App for MH {
            fn ui(&mut self, ui: &mut Ui<'_>) {
                render(&mut self.app, ui);
            }
        }

        let dir = tempdir().unwrap();
        let mut app =
            CpuiApp::new_headless_for_preview(dir.path().to_path_buf(), false, true).unwrap();
        app.store.ensure_categories().unwrap();
        app.refresh().unwrap();
        let cat_a = app.collection;
        for k in 0..60 {
            app.store
                .save_entry(&Entry {
                    id: 0,
                    collection_id: cat_a,
                    name: format!("ClipItem {k}"),
                    target: Target::Url {
                        url: format!("https://example.com/clip/{k}"),
                    },
                    icon: Vec::new(),
                    aliases: String::new(),
                    notes: String::new(),
                    position: k,
                })
                .unwrap();
        }
        app.refresh().unwrap();
        app.main_view.pending_grid_scroll = Some(220.0);

        let (light, _) = crate::theme::themes();
        let mut surface = Offscreen::new(560.0, 320.0, 1.0).unwrap();
        let mut ctx = Context::new(light);
        let mut h = MH { app };
        for _ in 0..6 {
            ctx.frame(&mut surface, &mut h);
        }

        let clip = h.app.main_view.marquee_clip_rect;
        let offscreen_ids: Vec<i64> = h
            .app
            .main_view
            .marquee_item_rects
            .iter()
            .filter(|(_, r)| r.bottom() <= clip.y)
            .map(|(id, _)| *id)
            .collect();
        assert!(
            !offscreen_ids.is_empty(),
            "expected virtualized overscan cards above viewport"
        );

        let sx = clip.x + 2.0;
        let sy = clip.y + 20.0;
        ctx.input.pointer = Some((sx, sy));
        ctx.input.pressed = true;
        ctx.input.down = true;
        ctx.frame(&mut surface, &mut h);
        ctx.input.pressed = false;
        // Drag far above the viewport clip (toward title bar).
        ctx.input.pointer = Some((clip.x + clip.w * 0.8, 0.0));
        ctx.frame(&mut surface, &mut h);
        ctx.frame(&mut surface, &mut h);
        for oid in offscreen_ids {
            assert!(
                !h.app.browsing.selected.contains(&oid),
                "off-screen card {oid} above clip must not be marquee-selected"
            );
        }
        ctx.input.released = true;
        ctx.input.down = false;
        ctx.frame(&mut surface, &mut h);
        ctx.input.released = false;
    }

    #[test]
    fn app_logo_ico_decodes_into_bitmap() {
        let bmp = crate::icons::app_logo_bitmap().expect("embedded raptim.ico should decode");
        let (w, h) = bmp.size();
        assert!(w > 0 && h > 0);
    }

    #[test]
    fn dock_insets_cover_all_edges_and_corners() {
        assert_eq!(dock_insets(Some(Edge::Left), 8.0), (8.0, 0.0, 0.0, 0.0));
        assert_eq!(dock_insets(Some(Edge::Right), 8.0), (0.0, 8.0, 0.0, 0.0));
        assert_eq!(dock_insets(Some(Edge::Top), 8.0), (0.0, 0.0, 8.0, 0.0));
        assert_eq!(dock_insets(Some(Edge::TopLeft), 8.0), (8.0, 0.0, 8.0, 0.0));
        assert_eq!(dock_insets(Some(Edge::TopRight), 8.0), (0.0, 8.0, 8.0, 0.0));
        assert_eq!(
            dock_insets(Some(Edge::BottomLeft), 8.0),
            (8.0, 0.0, 0.0, 8.0)
        );
        assert_eq!(
            dock_insets(Some(Edge::BottomRight), 8.0),
            (0.0, 8.0, 0.0, 8.0)
        );
        assert_eq!(dock_insets(None, 8.0), (0.0, 0.0, 0.0, 0.0));
        assert_eq!(dock_insets(Some(Edge::Left), 0.0), (0.0, 0.0, 0.0, 0.0));
    }

    #[test]
    fn escape_layer_priority_matches_spec() {
        let mut s = MainViewState::default();
        assert_eq!(
            input::resolve_escape_layer(&s, false),
            input::EscapeAction::DelegateCollapseOrHide
        );

        assert_eq!(
            input::resolve_escape_layer(&s, true),
            input::EscapeAction::ClearedSelection
        );

        s.selected_id = 42;
        assert_eq!(
            input::resolve_escape_layer(&s, false),
            input::EscapeAction::ClearedSelection
        );

        s.batch_mode = true;
        assert_eq!(
            input::resolve_escape_layer(&s, true),
            input::EscapeAction::ExitedBatchMode
        );

        s.search_open = true;
        assert_eq!(
            input::resolve_escape_layer(&s, false),
            input::EscapeAction::ClosedSearch
        );

        s.inline_edit = Some(InlineEdit::RenameCollection(1));
        assert_eq!(
            input::resolve_escape_layer(&s, false),
            input::EscapeAction::CancelledInlineName
        );

        s.batch_popover_open = true;
        assert_eq!(
            input::resolve_escape_layer(&s, false),
            input::EscapeAction::ClosedBatchPopover
        );

        s.modal = Some(MainModal::DeleteEntry {
            id: 7,
            name: "Item".into(),
        });
        assert!(s.modal_open());
        assert_eq!(
            input::resolve_escape_layer(&s, false),
            input::EscapeAction::ClosedModal
        );

        s.drag.active = Some(DragPayload::Entry {
            id: 7,
            name: "Item".into(),
            source_category: 2,
            kind: 0,
        });
        assert_eq!(
            input::resolve_escape_layer(&s, false),
            input::EscapeAction::CancelledDrag
        );
    }

    #[test]
    fn modal_open_covers_all_m3_modals() {
        let mut s = MainViewState::default();
        assert!(!s.modal_open());

        for (modal, expected_kind) in [
            (
                MainModal::DeleteEntry {
                    id: 1,
                    name: "Item".into(),
                },
                MainModalKind::DeleteEntry,
            ),
            (
                MainModal::ConfirmSystemAction {
                    id: 2,
                    label: "Shutdown".into(),
                },
                MainModalKind::ConfirmSystemAction,
            ),
            (
                MainModal::RelocateEntry {
                    id: 3,
                    message: "Missing".into(),
                    relocatable: true,
                },
                MainModalKind::RelocateEntry,
            ),
            (
                MainModal::DeleteCollection(DeleteCollectionModal {
                    id: 1,
                    name: "G".into(),
                    is_group: true,
                    has_content: false,
                    destinations: vec![],
                    selected_dest: 0,
                    discard: false,
                    error: String::new(),
                }),
                MainModalKind::DeleteCollection,
            ),
            (
                MainModal::ConfirmLinkFolder(ConfirmLinkModal {
                    category_id: 2,
                    category_name: "Cat".into(),
                    path: "C:\\Tools".into(),
                    existing_count: 3,
                }),
                MainModalKind::ConfirmLinkFolder,
            ),
            (
                MainModal::BatchTarget(BatchTargetModal {
                    action: BatchAction::Move,
                    destination: 0,
                    expanded: HashSet::new(),
                    cursor: 0,
                    error: String::new(),
                }),
                MainModalKind::BatchTarget,
            ),
            (
                MainModal::BatchDeleteConfirm {
                    error: String::new(),
                },
                MainModalKind::BatchDeleteConfirm,
            ),
        ] {
            s.modal = Some(modal);
            assert!(s.modal_open());
            assert_eq!(s.modal_kind(), Some(expected_kind));
            s.dismiss_modal();
            assert!(!s.modal_open());
        }
    }

    #[test]
    fn internal_drag_guard_fast_swipe_suppresses_click_and_deliberate_drag_executes_drop() {
        let now = Instant::now();
        let payload = DragPayload::Entry {
            id: 10,
            name: "App".into(),
            source_category: 2,
            kind: 0,
        };
        let mut drag = InternalDragState::default();

        // 1. Fast swipe (< 180ms, >= 12 DIP) neither launches nor drags; suppresses click on release.
        drag.begin_candidate(payload.clone(), Rect::default(), (10.0, 10.0), now);
        let (drop1, repaint1) = drag.step(
            Some((60.0, 10.0)),
            true,
            false,
            false,
            false,
            now + Duration::from_millis(40),
        );
        assert!(drop1.is_none());
        assert!(drag.active.is_none());
        assert!(repaint1.is_some());

        let (drop2, _) = drag.step(
            Some((60.0, 10.0)),
            false,
            true,
            false,
            false,
            now + Duration::from_millis(60),
        );
        assert!(drop2.is_none());
        assert!(drag.suppress_click_until_release);

        // Next idle frame clears click suppression.
        drag.step(
            Some((60.0, 10.0)),
            false,
            false,
            false,
            false,
            now + Duration::from_millis(80),
        );
        assert!(!drag.suppress_click_until_release);

        // 2. Deliberate hold (>= 180ms) + move (>= 12 DIP) arms active drag and delivers drop on release.
        drag.begin_candidate(payload.clone(), Rect::default(), (10.0, 10.0), now);
        let (drop3, _) = drag.step(
            Some((30.0, 10.0)),
            true,
            false,
            false,
            true,
            now + Duration::from_millis(200),
        );
        assert!(drop3.is_none());
        assert_eq!(drag.active, Some(payload.clone()));
        assert!(drag.copy_mode);

        drag.drop_action = Some(DropAction::CategoryEnd { dest_cat: 5 });
        let (drop4, _) = drag.step(
            Some((30.0, 10.0)),
            false,
            true,
            false,
            true,
            now + Duration::from_millis(240),
        );
        assert_eq!(
            drop4,
            Some((
                payload.clone(),
                DropAction::CategoryEnd { dest_cat: 5 },
                true
            ))
        );
        assert!(drag.suppress_click_until_release);

        // 3. Escape cancellation mid-drag suppresses click until release.
        drag.begin_candidate(payload, Rect::default(), (0.0, 0.0), now);
        drag.step(
            Some((25.0, 0.0)),
            true,
            false,
            false,
            false,
            now + Duration::from_millis(210),
        );
        assert!(drag.active.is_some());
        drag.cancel();
        assert!(drag.active.is_none());
        assert!(drag.suppress_click_until_release);
        // Still held -> suppression remains active.
        drag.step(
            Some((25.0, 0.0)),
            true,
            false,
            false,
            false,
            now + Duration::from_millis(230),
        );
        assert!(drag.suppress_click_until_release);
        // Release frame -> suppression remains active for that release frame.
        drag.step(
            Some((25.0, 0.0)),
            false,
            true,
            false,
            false,
            now + Duration::from_millis(250),
        );
        assert!(drag.suppress_click_until_release);
        // Frame after release -> cleared.
        drag.step(
            Some((25.0, 0.0)),
            false,
            false,
            false,
            false,
            now + Duration::from_millis(270),
        );
        assert!(!drag.suppress_click_until_release);
    }

    #[test]
    fn pin_shortcut_respects_non_grid_focus_and_modifiers() {
        let space = Shortcut::new(Key::Space);
        assert!(input::shortcut_matches_pin(space, false, "Space", false));
        assert!(
            !input::shortcut_matches_pin(space, false, "Space", true),
            "bare Space must not fire pin when a non-grid control is focused"
        );

        let ctrl_p = Shortcut::new('p').ctrl();
        assert!(input::shortcut_matches_pin(ctrl_p, false, "Ctrl+P", false));
        assert!(
            input::shortcut_matches_pin(ctrl_p, false, "Ctrl+P", true),
            "modified shortcut works even when a non-grid control is focused"
        );
        assert!(!input::shortcut_matches_pin(
            Shortcut::new('p'),
            false,
            "Ctrl+P",
            false
        ));
        assert!(!input::shortcut_matches_pin(
            ctrl_p,
            false,
            "NotAValidShortcut",
            false
        ));

        assert_eq!(
            input::cpui_keycode_to_hotkey_name(KeyCode::Named(Key::F2)).as_deref(),
            Some("F2")
        );
        assert_eq!(
            input::cpui_keycode_to_hotkey_name(KeyCode::Char('a')).as_deref(),
            Some("A")
        );
    }

    #[test]
    fn type_search_seed_accepts_printable_and_rejects_control_or_whitespace() {
        assert_eq!(
            input::extract_type_search_seed("ab", false, false, false),
            Some("ab")
        );
        assert_eq!(
            input::extract_type_search_seed("笔记", false, false, false),
            Some("笔记")
        );
        assert!(input::extract_type_search_seed("   ", false, false, false).is_none());
        assert!(input::extract_type_search_seed("\n", false, false, false).is_none());
        assert!(input::extract_type_search_seed("a", true, false, false).is_none());
        assert!(input::extract_type_search_seed("a", false, true, false).is_none());
        assert!(input::extract_type_search_seed("a", false, false, true).is_none());
    }

    #[test]
    fn grid_and_search_keyboard_navigation_and_icon_size_stepping() {
        // Search selection steps with clamping
        let results = vec![10, 20, 30];
        assert_eq!(input::step_search_selection(&results, 0, true), Some(10));
        assert_eq!(input::step_search_selection(&results, 10, true), Some(20));
        assert_eq!(input::step_search_selection(&results, 30, true), Some(30));
        assert_eq!(input::step_search_selection(&results, 20, false), Some(10));
        assert_eq!(input::step_search_selection(&results, 0, false), Some(30));
        assert_eq!(input::step_search_selection(&[], 0, true), None);

        // Ragged waterfall layout: section 1 has 3 items (2 cols => row0=[1,2], row1=[3]),
        // section 2 has 2 items (row2=[4,5]).
        let layout = GridLayout::build(&[(10, "A", 3), (20, "B", 2)], 2, 92, 30, true, false);
        let ids = vec![1, 2, 3, 4, 5];
        assert_eq!(
            input::step_grid_selection(&layout, &ids, 0, GridNav::Right),
            Some(1)
        );
        assert_eq!(
            input::step_grid_selection(&layout, &ids, 2, GridNav::Down),
            Some(3)
        );
        assert_eq!(
            input::step_grid_selection(&layout, &ids, 3, GridNav::Down),
            Some(4)
        );
        assert_eq!(
            input::step_grid_selection(&layout, &ids, 1, GridNav::End),
            Some(5)
        );
        assert_eq!(
            input::step_grid_selection(&layout, &ids, 5, GridNav::Home),
            Some(1)
        );

        // Ctrl+Wheel icon size stepping clamps in 0..=2
        assert_eq!(input::step_icon_size(0, false), 0);
        assert_eq!(input::step_icon_size(0, true), 1);
        assert_eq!(input::step_icon_size(1, true), 2);
        assert_eq!(input::step_icon_size(2, true), 2);
        assert_eq!(input::step_icon_size(2, false), 1);
    }

    #[test]
    fn grid_metrics_and_tooltip_notes_clamp_match_spec() {
        // List modes always return 1 column with exact row heights
        assert_eq!(
            grid::grid_metrics(400.0, true, false, false, 1, true),
            (1, 48)
        );
        assert_eq!(
            grid::grid_metrics(400.0, true, true, false, 1, true),
            (1, 30)
        );
        // List view takes precedence if both list_view and tile_view are set
        assert_eq!(
            grid::grid_metrics(600.0, true, false, true, 1, true),
            (1, 48)
        );

        // Tile cards adapt columns from >= 1 up as width grows with fixed 48 DIP row height
        assert_eq!(
            grid::grid_metrics(200.0, false, false, true, 1, true),
            (1, 48)
        );
        assert_eq!(
            grid::grid_metrics(290.0, false, false, true, 1, true),
            (2, 48)
        );
        assert_eq!(
            grid::grid_metrics(434.0, false, false, true, 1, true),
            (3, 48)
        );
        assert_eq!(
            grid::grid_metrics(694.0, false, false, true, 1, true),
            (4, 48)
        );

        // Grid mode always enforces >= 2 columns even in narrow viewport
        let (cols_narrow, row_h_med) = grid::grid_metrics(60.0, false, false, false, 1, true);
        assert_eq!(cols_narrow, 2);
        assert_eq!(row_h_med, 92);

        // Hiding labels reduces row height and increases column density
        let (cols_labels, h_labels) = grid::grid_metrics(300.0, false, false, false, 1, true);
        let (cols_compact, h_compact) = grid::grid_metrics(300.0, false, false, false, 1, false);
        assert!(cols_compact >= cols_labels);
        assert!(h_compact < h_labels);

        // Tooltip notes clamp at 6 lines with trailing ellipsis
        assert_eq!(grid::format_tooltip_notes("   ", 6), "");
        assert_eq!(grid::format_tooltip_notes("a\nb\nc", 6), "a\nb\nc");
        let eight_lines = "1\n2\n3\n4\n5\n6\n7\n8";
        assert_eq!(
            grid::format_tooltip_notes(eight_lines, 6),
            "1\n2\n3\n4\n5\n6…"
        );
    }

    #[test]
    fn wide_search_bar_layout_hides_on_narrow_and_centers_proportionally_on_wide() {
        assert_eq!(chrome::wide_search_bar_layout(f32::NAN), None);
        assert_eq!(chrome::wide_search_bar_layout(320.0), None);
        assert_eq!(chrome::wide_search_bar_layout(396.0), None);
        assert_eq!(chrome::wide_search_bar_layout(519.0), None);

        let (b520, l520, r520) = chrome::wide_search_bar_layout(520.0).expect("wide at 520");
        assert!(b520 >= 260.0, "got {b520}");
        assert!(l520 >= 40.0, "got left {l520}");
        assert!(r520 >= 24.0, "got right {r520}");

        for w in [680.0f32, 820.0] {
            let (bar_w, left_drag, right_drag) =
                chrome::wide_search_bar_layout(w).expect("wide layout");
            let left_edge = 8.0 + left_drag;
            let right_margin = w - left_edge - bar_w;
            assert!(
                (left_edge - right_margin).abs() < 1.0,
                "expected centered at {w}: left={left_edge}, right={right_margin}, bar={bar_w}"
            );
            assert!(right_drag >= 24.0);
            assert!((bar_w - (w * 0.52).clamp(260.0, 540.0)).abs() < 1.0);
        }

        let (b1200, l1200, r1200) = chrome::wide_search_bar_layout(1200.0).expect("wide at 1200");
        assert_eq!(b1200, 540.0);
        assert!(((8.0 + l1200) - (1200.0 - 8.0 - l1200 - b1200)).abs() < 1.0);
        assert!(r1200 >= 24.0);
    }

    #[test]
    fn clicking_titlebar_search_pill_opens_search_and_tiles_render_cleanly() {
        use cpui::{App, Context, Offscreen};

        struct MainHarness(CpuiApp);
        impl App for MainHarness {
            fn ui(&mut self, ui: &mut Ui<'_>) {
                render(&mut self.0, ui);
            }
        }

        let dir = tempdir().unwrap();
        let mut app = CpuiApp::new_headless_for_preview(dir.path().to_path_buf(), false, true)
            .expect("headless app");
        app.store.ensure_categories().unwrap();
        app.refresh().unwrap();
        let cat_id = app
            .collections
            .iter()
            .find(|c| c.parent_id.is_some())
            .unwrap()
            .id;
        app.collection = cat_id;
        for i in 0..8 {
            app.store
                .save_entry(&Entry {
                    id: 0,
                    collection_id: cat_id,
                    name: format!("Tile App {i}"),
                    aliases: String::new(),
                    notes: String::new(),
                    target: Target::Url {
                        url: format!("https://example.com/tile-{i}"),
                    },
                    position: i,
                    icon: vec![],
                })
                .unwrap();
        }
        app.settings.tile_view = true;
        app.refresh().unwrap();
        assert_eq!(app.grid_icon_logical_px(), 24);

        let (light, _) = crate::theme::themes();
        let mut wide = Offscreen::new(720.0, 420.0, 1.0).unwrap();
        let mut ctx = Context::new(light);
        let mut harness = MainHarness(app);
        ctx.frame(&mut wide, &mut harness);
        ctx.frame(&mut wide, &mut harness);
        assert!(harness.0.main_view.last_grid_columns >= 4);
        assert!(!harness.0.main_view.search_open);

        // Click inside the centered wide-window search bar.
        let (bar_w, left_drag, _) = chrome::wide_search_bar_layout(720.0).unwrap();
        let pill_cx = 8.0 + left_drag + bar_w * 0.5;
        ctx.input.pointer = Some((pill_cx, 19.0));
        ctx.input.pressed = true;
        ctx.input.down = true;
        ctx.frame(&mut wide, &mut harness);
        ctx.input.pressed = false;
        ctx.input.down = false;
        ctx.input.released = true;
        ctx.frame(&mut wide, &mut harness);
        ctx.input.released = false;
        ctx.frame(&mut wide, &mut harness);

        assert!(harness.0.main_view.search_open);
        assert!(harness.0.main_view.search_input_focused);

        // Clicking the left blank titlebar drag area dismisses the search overlay cleanly.
        ctx.input.pointer = Some((20.0, 19.0));
        ctx.input.pressed = true;
        ctx.input.down = true;
        ctx.frame(&mut wide, &mut harness);
        ctx.input.pressed = false;
        ctx.input.down = false;
        ctx.input.released = true;
        ctx.frame(&mut wide, &mut harness);
        ctx.input.released = false;
        ctx.frame(&mut wide, &mut harness);
        assert!(!harness.0.main_view.search_open);

        // Narrow window renders compact magnifying-glass button without panic.
        let mut narrow = Offscreen::new(396.0, 420.0, 1.0).unwrap();
        let mut narrow_ctx = Context::new(light);
        narrow_ctx.frame(&mut narrow, &mut harness);
        narrow_ctx.frame(&mut narrow, &mut harness);
        assert!(!harness.0.main_view.search_open);
    }

    #[test]
    fn destination_tree_skips_linked_categories_and_navigates_with_keyboard() {
        let collections = vec![
            Collection {
                id: 1,
                parent_id: None,
                name: "Work".into(),
                position: 0,
            },
            Collection {
                id: 11,
                parent_id: Some(1),
                name: "Linked".into(),
                position: 0,
            },
            Collection {
                id: 12,
                parent_id: Some(1),
                name: "Apps".into(),
                position: 1,
            },
            Collection {
                id: 2,
                parent_id: None,
                name: "OnlyLinked".into(),
                position: 1,
            },
            Collection {
                id: 21,
                parent_id: Some(2),
                name: "Synced".into(),
                position: 0,
            },
        ];
        let expanded = HashSet::from([1i64]);
        let nodes =
            crate::ui_helpers::build_writable_category_tree(&collections, &expanded, &mut |id| {
                id == 11 || id == 21
            });
        // Group 2 has only linked categories so it must be omitted; category 11 must be omitted.
        assert_eq!(nodes.len(), 2);
        assert_eq!(nodes[0].id, 1);
        assert_eq!(nodes[0].parent_id, None);
        assert_eq!(nodes[1].id, 12);
        assert_eq!(nodes[1].parent_id, Some(1));

        // Keyboard navigation: Down (+1) moves from group 1 (idx 0) to category 12 (idx 1).
        assert_eq!(
            crate::ui_helpers::step_category_tree(&nodes, 0, 1),
            Some(crate::ui_helpers::TreeKeyStep::Cursor {
                index: 1,
                id: 12,
                is_leaf: true,
            })
        );
        // Left (-2) from child jumps back to parent group header.
        assert_eq!(
            crate::ui_helpers::step_category_tree(&nodes, 1, -2),
            Some(crate::ui_helpers::TreeKeyStep::Cursor {
                index: 0,
                id: 1,
                is_leaf: false,
            })
        );
        // Left (-2) on expanded group collapses it.
        assert_eq!(
            crate::ui_helpers::step_category_tree(&nodes, 0, -2),
            Some(crate::ui_helpers::TreeKeyStep::ToggleGroup(1))
        );
        // Enter (0) on leaf activates leaf destination.
        assert_eq!(
            crate::ui_helpers::step_category_tree(&nodes, 1, 0),
            Some(crate::ui_helpers::TreeKeyStep::ActivateLeaf(12))
        );
        // Right (+2) on collapsed group expands it.
        let collapsed_nodes = crate::ui_helpers::build_writable_category_tree(
            &collections,
            &HashSet::new(),
            &mut |id| id == 11 || id == 21,
        );
        assert_eq!(
            crate::ui_helpers::step_category_tree(&collapsed_nodes, 0, 2),
            Some(crate::ui_helpers::TreeKeyStep::ToggleGroup(1))
        );
    }

    #[test]
    fn batch_atomic_clash_and_undo_remove_work_against_sqlite_store() {
        let dir = tempdir().expect("tempdir");
        let mut store = Store::open(&dir.path().join("raptim.db")).expect("open store");
        let cols = store.collections().expect("collections");
        let group_id = cols.iter().find(|c| c.parent_id.is_none()).unwrap().id;
        let cat_a = cols
            .iter()
            .find(|c| c.parent_id == Some(group_id))
            .unwrap()
            .id;
        let cat_b = store
            .save_collection(None, Some(group_id), "Dest")
            .expect("create dest category");

        let make_entry = |cat: i64, name: &str, url: &str| Entry {
            id: 0,
            collection_id: cat,
            name: name.into(),
            target: Target::Url { url: url.into() },
            icon: Vec::new(),
            aliases: String::new(),
            notes: String::new(),
            position: 0,
        };

        let id1 = store
            .save_entry(&make_entry(cat_a, "Docs", "https://example.com/docs"))
            .expect("save e1");
        let id2 = store
            .save_entry(&make_entry(cat_a, "Repo", "https://example.com/repo"))
            .expect("save e2");
        // Seed duplicate in dest category to verify atomic batch cancellation.
        let _dup = store
            .save_entry(&make_entry(cat_b, "DocsDup", "https://example.com/docs"))
            .expect("save dup");

        assert!(store.drop_clashes(id1, cat_b, false).unwrap());
        assert!(!store.drop_clashes(id2, cat_b, false).unwrap());

        // Atomic batch move of [id1, id2] to cat_b must fail without moving id2.
        assert!(
            store
                .batch_entries(&[id1, id2], Some(cat_b), false)
                .is_err()
        );
        let after_clash = store.entries().unwrap();
        assert_eq!(
            after_clash
                .iter()
                .find(|e| e.id == id2)
                .unwrap()
                .collection_id,
            cat_a
        );

        // Remove with undo + restore brings items back intact.
        store
            .remove_with_undo(&[id1, id2])
            .expect("remove with undo");
        assert!(
            store
                .entries()
                .unwrap()
                .iter()
                .all(|e| e.id != id1 && e.id != id2)
        );
        store.undo_removal().expect("undo removal");
        let restored = store.entries().unwrap();
        assert!(restored.iter().any(|e| e.id == id1));
        assert!(restored.iter().any(|e| e.id == id2));
    }

    #[test]
    fn toast_timer_pauses_on_hover_and_expires_after_limit() {
        let t0 = Instant::now();
        let mut started = Some(t0);
        let mut elapsed = Duration::ZERO;
        let limit = overlays::UNDO_DURATION;

        // 3s elapsed unhovered -> 5s remaining
        assert_eq!(
            overlays::advance_pausable_timer(
                &mut started,
                &mut elapsed,
                false,
                limit,
                t0 + Duration::from_secs(3),
            ),
            Ok(Some(Duration::from_secs(5)))
        );

        // Hover at 4s -> freezes 4s elapsed and pauses countdown
        assert_eq!(
            overlays::advance_pausable_timer(
                &mut started,
                &mut elapsed,
                true,
                limit,
                t0 + Duration::from_secs(4),
            ),
            Ok(None)
        );
        assert_eq!(elapsed, Duration::from_secs(4));
        assert!(started.is_none());

        // Still hovered 20s later -> never expires while hovered
        assert_eq!(
            overlays::advance_pausable_timer(
                &mut started,
                &mut elapsed,
                true,
                limit,
                t0 + Duration::from_secs(24),
            ),
            Ok(None)
        );

        // Unhover at 24s -> resumes with 4s remaining
        assert_eq!(
            overlays::advance_pausable_timer(
                &mut started,
                &mut elapsed,
                false,
                limit,
                t0 + Duration::from_secs(24),
            ),
            Ok(Some(Duration::from_secs(4)))
        );

        // 4s after unhover (28s) -> expires cleanly
        assert_eq!(
            overlays::advance_pausable_timer(
                &mut started,
                &mut elapsed,
                false,
                limit,
                t0 + Duration::from_secs(28),
            ),
            Err(())
        );
    }

    #[test]
    fn browsing_batch_select_preserves_off_view_selection_and_waterfall_fold_skips_collapsed() {
        use raptim_core::session::Browsing;

        let mut browsing = Browsing::default();
        // Off-view item 99 selected in another category
        browsing.selected.insert(99);
        // Toggle all visible [1, 2, 3] on -> keeps 99 intact
        browsing.toggle_visible(&[1, 2, 3]);
        assert!(browsing.selected.contains(&99));
        assert!(browsing.selected.contains(&1));
        assert!(browsing.selected.contains(&2));
        assert!(browsing.selected.contains(&3));
        // Toggle visible again -> deselects [1, 2, 3] while still keeping off-view 99
        browsing.toggle_visible(&[1, 2, 3]);
        assert!(browsing.selected.contains(&99));
        assert!(!browsing.selected.contains(&1));

        // Waterfall layout with section 10 collapsed only exposes section 20 items
        let collapsed = HashSet::from([10i64]);
        let folded = GridLayout::build_folded(
            &[(10, "Collapsed", 4), (20, "Open", 3)],
            2,
            92,
            30,
            true,
            false,
            &collapsed,
        );
        assert_eq!(folded.total_items, 3);
        let visible_ids = vec![201, 202, 203];
        assert_eq!(
            input::step_grid_selection(&folded, &visible_ids, 201, GridNav::Down),
            Some(203)
        );
        assert_eq!(
            input::step_grid_selection(&folded, &visible_ids, 203, GridNav::Home),
            Some(201)
        );
    }

    #[test]
    fn batch_action_and_toast_close_buttons_support_focus_activation_and_sizing() {
        use cpui::{App, Context, Offscreen};

        struct Harness {
            enabled: bool,
            delete_rect: Rect,
            delete_focused: bool,
            delete_clicks: u32,
            close_rect: Rect,
            close_focused: bool,
            close_clicks: u32,
        }

        impl App for Harness {
            fn ui(&mut self, ui: &mut Ui<'_>) {
                let palette = FluentPalette::for_mode(false, 1.0);
                ui.row().gap(6).p(8).children(|ui| {
                    let del = overlays::batch_action_button(
                        ui,
                        &palette,
                        "Delete",
                        None,
                        true,
                        self.enabled,
                    );
                    self.delete_rect = del.rect();
                    self.delete_focused = del.focused();
                    if del.clicked() {
                        self.delete_clicks += 1;
                    }
                    let close = overlays::toast_close_button(ui, &palette, "Dismiss");
                    self.close_rect = close.rect();
                    self.close_focused = close.focused();
                    if close.clicked() {
                        self.close_clicks += 1;
                    }
                });
            }
        }

        let (light, _) = crate::theme::themes();
        let mut renderer = Offscreen::new(200.0, 60.0, 1.0).unwrap();
        let mut ctx = Context::new(light);
        let mut app = Harness {
            enabled: true,
            delete_rect: Rect::default(),
            delete_focused: false,
            delete_clicks: 0,
            close_rect: Rect::default(),
            close_focused: false,
            close_clicks: 0,
        };

        ctx.frame(&mut renderer, &mut app);
        ctx.frame(&mut renderer, &mut app);
        assert!(
            app.delete_rect.w > 24.0 && (app.delete_rect.h - 26.0).abs() < 0.5,
            "batch_action_button should size to its text label and 26px height, got {:?}",
            app.delete_rect
        );
        assert!(
            (app.close_rect.w - 22.0).abs() < 0.5 && (app.close_rect.h - 22.0).abs() < 0.5,
            "toast_close_button should be 22x22, got {:?}",
            app.close_rect
        );

        // Pointer click inside batch_action_button activates it
        let cx = app.delete_rect.x + app.delete_rect.w * 0.5;
        let cy = app.delete_rect.y + app.delete_rect.h * 0.5;
        ctx.input.pointer = Some((cx, cy));
        ctx.input.pressed = true;
        ctx.input.down = true;
        ctx.frame(&mut renderer, &mut app);
        ctx.input.pressed = false;
        ctx.input.down = false;
        ctx.input.released = true;
        ctx.frame(&mut renderer, &mut app);
        ctx.input.released = false;
        ctx.input.pointer = None;
        assert_eq!(app.delete_clicks, 1);

        // Keyboard Enter/Space activation on focused batch_action_button
        ctx.input.keys.push(Key::Enter);
        ctx.frame(&mut renderer, &mut app);
        assert!(app.delete_focused);
        assert_eq!(app.delete_clicks, 2);

        ctx.input.keys.push(Key::Space);
        ctx.frame(&mut renderer, &mut app);
        assert_eq!(app.delete_clicks, 3);

        // Tab moves focus to toast_close_button and Enter activates it
        ctx.input.keys.push(Key::Tab);
        ctx.frame(&mut renderer, &mut app);
        assert!(app.close_focused);

        ctx.input.keys.push(Key::Enter);
        ctx.frame(&mut renderer, &mut app);
        assert_eq!(app.close_clicks, 1);

        // Disabling batch_action_button prevents Tab focus and activation
        app.enabled = false;
        ctx.input.keys.push(Key::Tab);
        ctx.frame(&mut renderer, &mut app);
        assert!(!app.delete_focused);
        ctx.input.keys.push(Key::Enter);
        ctx.frame(&mut renderer, &mut app);
        assert_eq!(app.delete_clicks, 3);
    }

    #[test]
    fn undo_toast_survives_multi_pass_render_and_blocks_delete_while_editor_open() {
        use cpui::{App, Context, Offscreen};

        struct MainHarness(CpuiApp);
        impl App for MainHarness {
            fn ui(&mut self, ui: &mut Ui<'_>) {
                render(&mut self.0, ui);
            }
        }

        let dir = tempdir().unwrap();
        let mut app = CpuiApp::new_headless_for_preview(dir.path().to_path_buf(), false, true)
            .expect("headless app");
        app.store.ensure_categories().unwrap();
        app.refresh().unwrap();
        let cat_id = app
            .collections
            .iter()
            .find(|c| c.parent_id.is_some())
            .unwrap()
            .id;
        app.collection = cat_id;

        let id = app
            .store
            .save_entry(&Entry {
                id: 0,
                collection_id: cat_id,
                name: "Item A".into(),
                aliases: String::new(),
                notes: String::new(),
                target: Target::Url {
                    url: "https://example.com/a".into(),
                },
                position: 0,
                icon: vec![],
            })
            .unwrap();
        app.refresh().unwrap();

        // Guard: deleting an item currently open in EditorWindow must be refused.
        app.editor_state.open = true;
        app.editor_state.editing_id = id;
        assert!(!remove_entries_with_undo(&mut app, &[id]));
        assert_eq!(app.main_view.undo_toast.count, 0);
        assert!(!app.main_view.status.is_empty());
        assert_eq!(app.store.entries().unwrap().len(), 1);

        // Once Editor closes, removal arms the 8s Undo toast with matching `data_epoch`
        // and survives CPUI multi-pass rendering without being wiped on Pass 2.
        app.editor_state.open = false;
        app.main_view.status.clear();
        assert!(remove_entries_with_undo(&mut app, &[id]));
        assert_eq!(app.main_view.undo_toast.count, 1);
        assert_eq!(app.main_view.undo_toast.data_epoch, app.data_epoch);
        assert!(app.store.entries().unwrap().is_empty());

        let (light, _) = crate::theme::themes();
        let mut renderer = Offscreen::new(560.0, 420.0, 1.0).unwrap();
        let mut ctx = Context::new(light);
        let mut harness = MainHarness(app);
        ctx.frame(&mut renderer, &mut harness);
        ctx.frame(&mut renderer, &mut harness);
        assert_eq!(
            harness.0.main_view.undo_toast.count, 1,
            "8-second Undo toast must survive multi-pass render frames"
        );
    }

    #[test]
    fn modal_cancel_tab_enter_cancels_safely_and_escape_closes_select_first() {
        use cpui::{App, Context, Key, Offscreen};

        struct MainHarness(CpuiApp);
        impl App for MainHarness {
            fn ui(&mut self, ui: &mut Ui<'_>) {
                render(&mut self.0, ui);
            }
        }

        let dir = tempdir().unwrap();
        let mut app = CpuiApp::new_headless_for_preview(dir.path().to_path_buf(), false, true)
            .expect("headless app");
        app.store.ensure_categories().unwrap();
        let g2 = app.store.save_collection(None, None, "Group 2").unwrap();
        let _c2 = app.store.save_collection(None, Some(g2), "Cat 2").unwrap();
        app.refresh().unwrap();
        let cat_id = app
            .collections
            .iter()
            .find(|c| c.parent_id.is_some())
            .unwrap()
            .id;
        app.collection = cat_id;
        let id = app
            .store
            .save_entry(&Entry {
                id: 0,
                collection_id: cat_id,
                name: "KeepMe".into(),
                aliases: String::new(),
                notes: String::new(),
                target: Target::Url {
                    url: "https://example.com/keep".into(),
                },
                position: 0,
                icon: vec![],
            })
            .unwrap();
        app.refresh().unwrap();

        let (light, _) = crate::theme::themes();
        let mut renderer = Offscreen::new(560.0, 420.0, 1.0).unwrap();
        let mut ctx = Context::new(light);

        // Open DeleteEntry modal, Tab to the first modal button (Cancel), and press Enter.
        // Background controls are disabled so Tab lands directly on Cancel, and Enter must
        // cancel cleanly instead of deleting the entry.
        app.main_view.modal = Some(MainModal::DeleteEntry {
            id,
            name: "KeepMe".into(),
        });
        let mut harness = MainHarness(app);
        ctx.frame(&mut renderer, &mut harness);

        ctx.input.keys.push(Key::Tab);
        ctx.frame(&mut renderer, &mut harness);

        ctx.input.keys.push(Key::Enter);
        ctx.frame(&mut renderer, &mut harness);

        assert!(!harness.0.main_view.modal_open());
        assert_eq!(
            harness.0.main_view.undo_toast.count, 0,
            "Tabbing to Cancel + Enter must NOT delete the item"
        );
        assert_eq!(harness.0.store.entries().unwrap().len(), 1);

        // Open delete_collection modal with migration destinations (`ui.select`), Tab to the
        // select dropdown, open it with Space, press Escape -> dropdown closes while modal stays
        // open; press Escape again -> modal closes.
        open_delete_collection_modal(&mut harness.0, cat_id);
        assert_eq!(
            harness.0.main_view.modal_kind(),
            Some(MainModalKind::DeleteCollection)
        );
        ctx.frame(&mut renderer, &mut harness);

        // First Tab stop in delete_collection modal is the migration target `ui.select`.
        ctx.input.keys.push(Key::Tab);
        ctx.frame(&mut renderer, &mut harness);
        ctx.input.keys.push(Key::Space);
        ctx.frame(&mut renderer, &mut harness);

        // First Escape closes only the `ui.select` dropdown.
        ctx.input.keys.push(Key::Escape);
        ctx.frame(&mut renderer, &mut harness);
        assert_eq!(
            harness.0.main_view.modal_kind(),
            Some(MainModalKind::DeleteCollection),
            "Escape with open Select dropdown must not close Delete Collection modal"
        );

        // Second Escape closes the modal itself.
        ctx.input.keys.push(Key::Escape);
        ctx.frame(&mut renderer, &mut harness);
        assert!(
            !harness.0.main_view.modal_open(),
            "Second Escape after dropdown closes should dismiss Delete Collection modal"
        );
    }

    #[test]
    fn reset_transient_state_on_restore_clears_all_modals_and_external_drop_resets() {
        let mut state = MainViewState {
            modal: Some(MainModal::DeleteCollection(DeleteCollectionModal {
                id: 4,
                name: "Work".into(),
                is_group: false,
                has_content: true,
                destinations: vec![],
                selected_dest: 0,
                discard: false,
                error: "err".into(),
            })),
            inline_edit: Some(InlineEdit::RenameCollection(5)),
            inline_text: "Renamed".into(),
            inline_error: "dup".into(),
            batch_mode: true,
            batch_popover_open: true,
            nav_focus: Some(NavFocus::Category(5)),
            non_grid_focused: true,
            external_category: 5,
            undo_toast: UndoToastState {
                count: 3,
                ..Default::default()
            },
            ..Default::default()
        };

        assert!(state.modal_open());
        assert!(state.blocks_background());

        state.reset_transient_state_on_restore();

        assert!(!state.modal_open());
        assert!(!state.blocks_background());
        assert!(!state.batch_mode);
        assert!(!state.batch_popover_open);
        assert!(state.inline_edit.is_none());
        assert!(state.inline_text.is_empty());
        assert!(state.nav_focus.is_none());
        assert!(!state.non_grid_focused);
        assert_eq!(state.external_category, 0);
        assert_eq!(state.undo_toast.count, 0);
    }

    #[test]
    fn search_input_autofocuses_and_renders_selection_cleanly() {
        use cpui::{App, Context, Offscreen};

        struct MainHarness(CpuiApp);
        impl App for MainHarness {
            fn ui(&mut self, ui: &mut Ui<'_>) {
                render(&mut self.0, ui);
            }
        }

        let dir = tempdir().unwrap();
        let mut app = CpuiApp::new_headless_for_preview(dir.path().to_path_buf(), false, true)
            .expect("headless app");
        app.store.ensure_categories().unwrap();
        app.refresh().unwrap();
        app.main_view.search_open = true;
        app.main_view.search_query = "code".into();
        app.main_view.focus_search_next = true;
        app.main_view.search_select_all_next = true;
        app.refresh_search_results();

        let (light, _) = crate::theme::themes();
        let mut renderer = Offscreen::new(396.0, 540.0, 1.0).unwrap();
        let mut ctx = Context::new(light);
        let mut harness = MainHarness(app);
        ctx.frame(&mut renderer, &mut harness);
        ctx.frame(&mut renderer, &mut harness);
        assert!(harness.0.main_view.search_input_focused);
        assert!(!harness.0.main_view.focus_search_next);
        assert!(!harness.0.main_view.search_select_all_next);
    }

    #[test]
    fn type_to_search_passive_ime_commits_without_duplication_and_clears_back_to_grid() {
        use cpui::{App, Context, Offscreen};

        struct MainHarness(CpuiApp);
        impl App for MainHarness {
            fn ui(&mut self, ui: &mut Ui<'_>) {
                render(&mut self.0, ui);
            }
        }

        let dir = tempdir().unwrap();
        let mut app = CpuiApp::new_headless_for_preview(dir.path().to_path_buf(), false, true)
            .expect("headless app");
        app.store.ensure_categories().unwrap();
        app.refresh().unwrap();
        app.settings.type_to_search = true;

        let (light, _) = crate::theme::themes();
        let mut renderer = Offscreen::new(396.0, 540.0, 1.0).unwrap();
        let mut ctx = Context::new(light);
        let mut harness = MainHarness(app);

        // Idle frame enables passive IME without taking widget focus or opening search.
        let out = ctx.frame(&mut renderer, &mut harness);
        assert!(out.ime);
        assert!(out.ime_area.is_some());
        assert!(!harness.0.main_view.search_open);
        assert!(!harness.0.main_view.search_input_focused);

        // IME preedit keeps titlebar calm (no overlay yet) and arms `was_composing`.
        ctx.input.preedit = "biji".into();
        ctx.frame(&mut renderer, &mut harness);
        assert!(harness.0.main_view.was_composing);
        assert!(!harness.0.main_view.search_open);

        // IME commit opens typing-initiated search once with exact committed text.
        ctx.input.preedit.clear();
        ctx.input.text = "笔记".into();
        ctx.frame(&mut renderer, &mut harness);
        assert!(harness.0.main_view.search_open);
        assert!(harness.0.main_view.search_from_typing);
        assert_eq!(harness.0.main_view.search_query, "笔记");

        // Next idle frame verifies committed text was not appended a second time.
        ctx.frame(&mut renderer, &mut harness);
        assert_eq!(harness.0.main_view.search_query, "笔记");
        assert!(harness.0.main_view.search_input_focused);

        // Deleting back to empty while `search_from_typing` collapses search back to the grid.
        ctx.input.keys.push(Key::Backspace);
        ctx.frame(&mut renderer, &mut harness);
        ctx.input.keys.push(Key::Backspace);
        ctx.frame(&mut renderer, &mut harness);
        assert!(
            harness.0.main_view.search_query.is_empty(),
            "query={:?}",
            harness.0.main_view.search_query
        );
        assert!(!harness.0.main_view.search_open);
        assert!(!harness.0.main_view.search_from_typing);
        assert!(!harness.0.main_view.search_input_focused);

        // Manual Ctrl+F clears `search_from_typing` and stays open on empty query.
        harness.0.main_view.search_open = true;
        harness.0.main_view.search_from_typing = false;
        harness.0.main_view.search_query.clear();
        harness.0.refresh_search_results();
        assert!(harness.0.main_view.search_open);

        // `dismiss_search_state` clears transient focus flags cleanly.
        let waker = cpui::Waker::new(|| {});
        let _ = cpui::doctest::update_with(&[crate::shell::WINDOW_MAIN], &[], &waker, |ctrl| {
            harness.0.dismiss_search_state(ctrl);
        });
        assert!(!harness.0.main_view.search_open);
        assert!(!harness.0.main_view.search_from_typing);
        assert!(!harness.0.main_view.search_input_focused);
        assert!(!harness.0.main_view.focus_search_next);

        // Printable ASCII `type_to_search` also consumes `input.text` once (no "vv" duplication).
        ctx.input.text = "v".into();
        ctx.frame(&mut renderer, &mut harness);
        ctx.frame(&mut renderer, &mut harness);
        assert!(harness.0.main_view.search_open);
        assert!(harness.0.main_view.search_from_typing);
        assert_eq!(harness.0.main_view.search_query, "v");
    }

    #[test]
    fn type_to_search_works_with_nav_focus_direct_ime_commit_and_escape_cancel() {
        use cpui::{App, Context, Offscreen};

        struct MainHarness(CpuiApp);
        impl App for MainHarness {
            fn ui(&mut self, ui: &mut Ui<'_>) {
                render(&mut self.0, ui);
            }
        }

        let dir = tempdir().unwrap();
        let mut app = CpuiApp::new_headless_for_preview(dir.path().to_path_buf(), false, true)
            .expect("headless app");
        app.store.ensure_categories().unwrap();
        app.refresh().unwrap();
        let cat_id = app
            .collections
            .iter()
            .find(|c| c.parent_id.is_some())
            .unwrap()
            .id;
        app.settings.type_to_search = true;
        // Simulate clicking a category tab or toolbar button leaving non-grid focus active.
        app.main_view.nav_focus = Some(NavFocus::Category(cat_id));
        app.main_view.non_grid_focused = true;

        let (light, _) = crate::theme::themes();
        let mut renderer = Offscreen::new(396.0, 540.0, 1.0).unwrap();
        let mut ctx = Context::new(light);
        let mut harness = MainHarness(app);

        // Passive IME remains armed even when nav_focus / non_grid_focused is set.
        let out = ctx.frame(&mut renderer, &mut harness);
        assert!(out.ime);
        assert!(out.ime_area.is_some());

        // Focus a non-text titlebar button via Tab and confirm passive IME stays enabled.
        ctx.input.keys.push(Key::Tab);
        let out = ctx.frame(&mut renderer, &mut harness);
        assert!(out.ime);
        assert!(harness.0.main_view.non_grid_focused);

        // Escape right after IME preedit must cancel composition without hiding the launcher.
        ctx.input.preedit = "zhong".into();
        ctx.frame(&mut renderer, &mut harness);
        assert!(harness.0.main_view.was_composing);
        // Drain any events before testing Escape cancel.
        while harness.0.events_rx.try_recv().is_ok() {}
        ctx.input.preedit.clear();
        ctx.input.keys.push(Key::Escape);
        ctx.frame(&mut renderer, &mut harness);
        let mut hid_on_escape = false;
        while let Ok(ev) = harness.0.events_rx.try_recv() {
            if matches!(ev, AppEvent::UiCommand(UiCommand::CollapseOrHideOnEscape)) {
                hid_on_escape = true;
            }
        }
        assert!(
            !hid_on_escape,
            "Escape cancelling IME preedit must not hide/collapse MainWindow"
        );

        // Direct IME commit with `was_composing == false` and space inside phrase opens search.
        harness.0.main_view.was_composing = false;
        harness.0.main_view.nav_focus = Some(NavFocus::Category(cat_id));
        harness.0.main_view.non_grid_focused = true;
        ctx.input.ime_committed = true;
        ctx.input.text = "VS Code".into();
        ctx.frame(&mut renderer, &mut harness);
        ctx.frame(&mut renderer, &mut harness);
        assert!(harness.0.main_view.search_open);
        assert!(harness.0.main_view.search_from_typing);
        assert_eq!(harness.0.main_view.search_query, "VS Code");
        assert!(harness.0.main_view.nav_focus.is_none());
        assert!(!harness.0.main_view.non_grid_focused);

        // ASCII typing while `nav_focus` is set also opens search without duplication.
        harness.0.main_view.search_open = false;
        harness.0.main_view.search_from_typing = false;
        harness.0.main_view.search_query.clear();
        harness.0.main_view.nav_focus = Some(NavFocus::Category(cat_id));
        harness.0.main_view.non_grid_focused = true;
        ctx.input.text = "x".into();
        ctx.frame(&mut renderer, &mut harness);
        ctx.frame(&mut renderer, &mut harness);
        assert!(harness.0.main_view.search_open);
        assert_eq!(harness.0.main_view.search_query, "x");
    }

    #[test]
    fn dock_collapse_and_expand_preserves_grid_category_and_group_scroll_offsets() {
        use cpui::{App, Context, Offscreen};

        struct MainHarness(CpuiApp);
        impl App for MainHarness {
            fn ui(&mut self, ui: &mut Ui<'_>) {
                render(&mut self.0, ui);
            }
        }

        let dir = tempdir().unwrap();
        let mut app = CpuiApp::new_headless_for_preview(dir.path().to_path_buf(), false, true)
            .expect("headless app");
        app.store.ensure_categories().unwrap();
        app.refresh().unwrap();
        let group1 = app
            .collections
            .iter()
            .find(|c| c.parent_id.is_none())
            .unwrap()
            .id;
        let cat1 = app
            .collections
            .iter()
            .find(|c| c.parent_id == Some(group1))
            .unwrap()
            .id;
        for g in 2..=14 {
            app.store
                .save_collection(None, None, &format!("Group {g}"))
                .unwrap();
        }
        let mut cat2 = 0;
        for c in 2..=20 {
            let cid = app
                .store
                .save_collection(None, Some(group1), &format!("Cat {c}"))
                .unwrap();
            if c == 2 {
                cat2 = cid;
            }
        }
        for i in 0..60 {
            app.store
                .save_entry(&Entry {
                    id: 0,
                    collection_id: cat1,
                    name: format!("Item {i:02}"),
                    aliases: String::new(),
                    notes: String::new(),
                    target: Target::Url {
                        url: format!("https://example.com/item-{i}"),
                    },
                    position: i,
                    icon: vec![],
                })
                .unwrap();
        }
        app.settings.wheel_switch_tabs = false;
        app.group = group1;
        app.collection = cat1;
        app.main_view.dock_edge = Some(Edge::Right);
        app.main_view.edge_progress = 0.0;
        app.refresh().unwrap();

        let (light, _) = crate::theme::themes();
        let mut renderer = Offscreen::new(396.0, 420.0, 1.0).unwrap();
        let mut ctx = Context::new(light);
        let mut harness = MainHarness(app);

        // Initial layout frame to settle container rects.
        ctx.frame(&mut renderer, &mut harness);

        let grid_rect = harness.0.main_view.grid_area_rect;
        let cat_rect = harness.0.main_view.cat_rail_rect;
        let group_rect = harness.0.main_view.group_bar_rect;

        // Scroll grid, category rail, and group tab bar with direct wheel deltas.
        ctx.input.scroll_notches = false;
        ctx.input.pointer = Some((
            grid_rect.x + grid_rect.w * 0.5,
            grid_rect.y + grid_rect.h * 0.5,
        ));
        ctx.input.scroll = 160.0;
        ctx.frame(&mut renderer, &mut harness);

        ctx.input.pointer = Some((cat_rect.x + cat_rect.w * 0.5, cat_rect.y + cat_rect.h * 0.5));
        ctx.input.scroll = 160.0;
        ctx.frame(&mut renderer, &mut harness);

        ctx.input.pointer = Some((group_rect.x + 24.0, group_rect.y + group_rect.h * 0.5));
        ctx.input.scroll = 160.0;
        ctx.frame(&mut renderer, &mut harness);

        // Settle with no pointer input and record offsets.
        ctx.input.pointer = None;
        ctx.input.scroll = 0.0;
        ctx.frame(&mut renderer, &mut harness);

        let saved_grid = harness.0.main_view.last_grid_scroll_offset;
        let saved_cat = harness.0.main_view.last_cat_scroll_offset;
        let saved_group = harness.0.main_view.last_group_scroll_offset;
        assert!(
            saved_grid > 20.0,
            "expected grid scroll > 20, got {saved_grid}"
        );
        assert!(
            saved_cat > 20.0,
            "expected cat scroll > 20, got {saved_cat}"
        );
        assert!(
            saved_group > 20.0,
            "expected group scroll > 20, got {saved_group}"
        );

        // Collapse fully so main_view returns early and CPUI evicts ScrollState entries.
        harness.0.main_view.edge_progress = 1.0;
        ctx.frame(&mut renderer, &mut harness);
        ctx.frame(&mut renderer, &mut harness);

        // Expand back and verify all three scroll positions are preserved.
        harness.0.main_view.edge_progress = 0.0;
        ctx.frame(&mut renderer, &mut harness);
        ctx.frame(&mut renderer, &mut harness);

        assert!(
            (harness.0.main_view.last_grid_scroll_offset - saved_grid).abs() <= 1.0,
            "grid scroll reset: before={saved_grid}, after={}",
            harness.0.main_view.last_grid_scroll_offset
        );
        assert!(
            (harness.0.main_view.last_cat_scroll_offset - saved_cat).abs() <= 1.0,
            "cat scroll reset: before={saved_cat}, after={}",
            harness.0.main_view.last_cat_scroll_offset
        );
        assert!(
            (harness.0.main_view.last_group_scroll_offset - saved_group).abs() <= 1.0,
            "group scroll reset: before={saved_group}, after={}",
            harness.0.main_view.last_group_scroll_offset
        );
        assert!(harness.0.main_view.pending_grid_scroll.is_none());
        assert!(harness.0.main_view.pending_cat_scroll.is_none());
        assert!(harness.0.main_view.pending_group_scroll.is_none());

        // Switching category still resets grid scroll to the top.
        harness.0.collection = cat2;
        ctx.frame(&mut renderer, &mut harness);
        assert_eq!(harness.0.main_view.last_grid_scroll_offset, 0.0);
    }

    #[test]
    fn docked_resize_updates_columns_immediately_and_skips_collapse_mid_motion() {
        use cpui::{App, Context, Offscreen};
        struct MainHarness(CpuiApp);
        impl App for MainHarness {
            fn ui(&mut self, ui: &mut Ui<'_>) {
                render(&mut self.0, ui);
            }
        }

        let dir = tempfile::tempdir().unwrap();
        let mut app =
            CpuiApp::new_headless_for_preview(dir.path().to_path_buf(), false, false).unwrap();
        let group = app.store.save_collection(None, None, "G1").unwrap();
        let cat = app.store.save_collection(None, Some(group), "C1").unwrap();
        for i in 0..12 {
            app.store
                .save_entry(&Entry {
                    id: 0,
                    collection_id: cat,
                    name: format!("Item {i}"),
                    aliases: String::new(),
                    notes: String::new(),
                    target: Target::Url {
                        url: format!("https://example.com/{i}"),
                    },
                    position: i,
                    icon: vec![],
                })
                .unwrap();
        }
        app.group = group;
        app.collection = cat;
        app.settings.hide_category_rail = false;
        app.settings.list_view = false;
        app.settings.tile_view = false;
        app.settings.icon_size = 1; // min_cell_w = 66.0 when labels shown
        app.settings.show_icon_labels = true;
        app.main_view.dock_edge = Some(Edge::Left);
        app.main_view.dock_overhang_dip = 10.0;
        app.main_view.edge_progress = 0.0;
        app.main_view.edge_moving = false;
        app.refresh().unwrap();

        let (light, _) = crate::theme::themes();
        let mut ctx = Context::new(light);
        let mut harness = MainHarness(app);

        // At window_w = 376, surface_w = 366, area_w = 289, avail_w = 262 -> floor(262/66) = 3 cols.
        let mut narrow = Offscreen::new(376.0, 420.0, 1.0).unwrap();
        ctx.frame(&mut narrow, &mut harness);
        assert_eq!(harness.0.main_view.last_grid_columns, 3);

        // Grow by +12 DIP (< 24 DIP threshold that previously pinned stale grid_area_rect.w):
        // window_w = 388, surface_w = 378, area_w = 301, avail_w = 274 -> floor(274/66) = 4 cols.
        let mut wide = Offscreen::new(388.0, 420.0, 1.0).unwrap();
        ctx.frame(&mut wide, &mut harness);
        assert_eq!(harness.0.main_view.last_grid_columns, 4);

        // Shrink back by -12 DIP -> must drop straight back to 3 cols on the very first frame.
        ctx.frame(&mut narrow, &mut harness);
        assert_eq!(harness.0.main_view.last_grid_columns, 3);

        // While animating (edge_moving == true), progress >= 0.99 must NOT enter fully_collapsed.
        harness.0.main_view.edge_moving = true;
        harness.0.main_view.edge_progress = 0.995;
        ctx.frame(&mut narrow, &mut harness);
        assert!(!harness.0.main_view.was_fully_collapsed);

        // Once settled at rest (edge_moving == false), progress >= 0.99 enters fully_collapsed.
        harness.0.main_view.edge_moving = false;
        harness.0.main_view.edge_progress = 1.0;
        ctx.frame(&mut narrow, &mut harness);
        assert!(harness.0.main_view.was_fully_collapsed);
    }

    #[test]
    fn sliding_nav_indicators_settle_cleanly_and_tabs_remain_clickable_with_motion_enabled() {
        use cpui::{App, Context, Offscreen};
        struct MainHarness(CpuiApp);
        impl App for MainHarness {
            fn ui(&mut self, ui: &mut Ui<'_>) {
                render(&mut self.0, ui);
            }
        }

        let dir = tempfile::tempdir().unwrap();
        let mut app =
            CpuiApp::new_headless_for_preview(dir.path().to_path_buf(), false, false).unwrap();
        let g1 = app.store.save_collection(None, None, "工作").unwrap();
        let g2 = app.store.save_collection(None, None, "效率").unwrap();
        let c1 = app
            .store
            .save_collection(None, Some(g1), "日常应用")
            .unwrap();
        let c2 = app
            .store
            .save_collection(None, Some(g1), "开发工具")
            .unwrap();
        let c3 = app.store.save_collection(None, Some(g2), "终端").unwrap();
        app.group = g1;
        app.collection = c1;
        app.settings.hide_category_rail = false;
        app.refresh().unwrap();

        // Use real live theme (`motion > 0`) to verify sliding indicators settle and do not twitch.
        let (light, _) = crate::theme::themes();
        assert!(light.motion > 0.0);
        let mut ctx = Context::new(light);
        let mut target = Offscreen::new(396.0, 540.0, 1.0).unwrap();
        let mut harness = MainHarness(app);
        let mut clock = Instant::now();

        let step = |ctx: &mut Context,
                    target: &mut Offscreen,
                    harness: &mut MainHarness,
                    clock: &mut Instant| {
            *clock += Duration::from_millis(16);
            ctx.input.time = Some(*clock);
            ctx.frame(target, harness)
        };

        // Initial settle frames: rects populate and sliding indicators must stop requesting repaints.
        let mut settled = false;
        for _ in 0..25 {
            let out = step(&mut ctx, &mut target, &mut harness, &mut clock);
            if !out.repaint && harness.0.main_view.group_rects.contains_key(&g2) {
                settled = true;
                break;
            }
        }
        assert!(
            settled,
            "sliding group/category indicators must settle with repaint == false (no twitching)"
        );

        // Clicking 2nd group tab must emit SelectGroup(g2).
        let g2_rect = harness.0.main_view.group_rects[&g2];
        assert!(g2_rect.w > 20.0 && g2_rect.h > 10.0);
        let gx = g2_rect.x + g2_rect.w * 0.5;
        let gy = g2_rect.y + g2_rect.h * 0.5;
        ctx.input.pointer = Some((gx, gy));
        step(&mut ctx, &mut target, &mut harness, &mut clock);
        ctx.input.pressed = true;
        ctx.input.down = true;
        step(&mut ctx, &mut target, &mut harness, &mut clock);
        ctx.input.pressed = false;
        ctx.input.down = false;
        ctx.input.released = true;
        step(&mut ctx, &mut target, &mut harness, &mut clock);
        ctx.input.released = false;
        ctx.input.pointer = None;

        let mut selected_group = None;
        while let Ok(ev) = harness.0.events_rx.try_recv() {
            if let AppEvent::UiCommand(UiCommand::SelectGroup(id)) = ev {
                selected_group = Some(id);
            }
        }
        assert_eq!(selected_group, Some(g2), "clicking 2nd group tab must work");

        // Clicking 2nd category while on g1 must emit SelectCategory(c2).
        let c2_rect = harness.0.main_view.cat_rects[&c2];
        assert!(c2_rect.w > 20.0 && c2_rect.h > 10.0);
        let cx = c2_rect.x + c2_rect.w * 0.5;
        let cy = c2_rect.y + c2_rect.h * 0.5;
        ctx.input.pointer = Some((cx, cy));
        step(&mut ctx, &mut target, &mut harness, &mut clock);
        ctx.input.pressed = true;
        ctx.input.down = true;
        step(&mut ctx, &mut target, &mut harness, &mut clock);
        ctx.input.pressed = false;
        ctx.input.down = false;
        ctx.input.released = true;
        step(&mut ctx, &mut target, &mut harness, &mut clock);
        ctx.input.released = false;
        ctx.input.pointer = None;

        let mut selected_cat = None;
        while let Ok(ev) = harness.0.events_rx.try_recv() {
            if let AppEvent::UiCommand(UiCommand::SelectCategory(id)) = ev {
                selected_cat = Some(id);
            }
        }
        assert_eq!(selected_cat, Some(c2), "clicking 2nd category must work");

        // Switch active category & group and verify indicators glide and then cleanly settle.
        harness.0.collection = c2;
        let mut cat_settled = false;
        for _ in 0..30 {
            let out = step(&mut ctx, &mut target, &mut harness, &mut clock);
            if !out.repaint {
                cat_settled = true;
                break;
            }
        }
        assert!(cat_settled, "category indicator must settle after switch");

        harness.0.group = g2;
        harness.0.collection = c3;
        let mut group_settled = false;
        for _ in 0..30 {
            let out = step(&mut ctx, &mut target, &mut harness, &mut clock);
            if !out.repaint {
                group_settled = true;
                break;
            }
        }
        assert!(group_settled, "group indicator must settle after switch");
    }

    #[test]
    fn overflowing_nav_scrollbars_never_block_group_or_category_selection_and_support_drag() {
        use cpui::{App, Context, Offscreen};
        struct MainHarness(CpuiApp);
        impl App for MainHarness {
            fn ui(&mut self, ui: &mut Ui<'_>) {
                render(&mut self.0, ui);
            }
        }

        let dir = tempfile::tempdir().unwrap();
        let mut app =
            CpuiApp::new_headless_for_preview(dir.path().to_path_buf(), false, false).unwrap();
        app.store.ensure_categories().unwrap();
        app.refresh().unwrap();
        let g1 = app
            .collections
            .iter()
            .find(|c| c.parent_id.is_none())
            .unwrap()
            .id;
        let c1 = app
            .collections
            .iter()
            .find(|c| c.parent_id == Some(g1))
            .unwrap()
            .id;
        let mut g2 = 0;
        for g in 2..=12 {
            let gid = app
                .store
                .save_collection(None, None, &format!("Group {g}"))
                .unwrap();
            if g == 2 {
                g2 = gid;
            }
        }
        let mut c2 = 0;
        for c in 2..=16 {
            let cid = app
                .store
                .save_collection(None, Some(g1), &format!("Cat {c}"))
                .unwrap();
            if c == 2 {
                c2 = cid;
            }
        }
        app.settings.wheel_switch_tabs = false;
        app.settings.hide_category_rail = false;
        app.group = g1;
        app.collection = c1;
        app.refresh().unwrap();

        let (light, _) = crate::theme::themes();
        assert!(light.motion > 0.0);
        let mut ctx = Context::new(light);
        let mut target = Offscreen::new(396.0, 420.0, 1.0).unwrap();
        let mut harness = MainHarness(app);
        let mut clock = Instant::now();

        let step = |ctx: &mut Context,
                    target: &mut Offscreen,
                    harness: &mut MainHarness,
                    clock: &mut Instant| {
            *clock += Duration::from_millis(16);
            ctx.input.time = Some(*clock);
            ctx.frame(target, harness)
        };

        let mut settled = false;
        for _ in 0..30 {
            let out = step(&mut ctx, &mut target, &mut harness, &mut clock);
            if !out.repaint && harness.0.main_view.group_rects.contains_key(&g2) {
                settled = true;
                break;
            }
        }
        assert!(settled, "initial layout and indicators must settle");

        // Clicking the very bottom edge of the 2nd group tab must emit SelectGroup(g2).
        let g2_rect = harness.0.main_view.group_rects[&g2];
        assert!(g2_rect.w > 20.0 && g2_rect.h > 10.0);
        let gx = g2_rect.x + g2_rect.w * 0.5;
        let gy = g2_rect.bottom() - 2.0;
        ctx.input.pointer = Some((gx, gy));
        step(&mut ctx, &mut target, &mut harness, &mut clock);
        ctx.input.pressed = true;
        ctx.input.down = true;
        step(&mut ctx, &mut target, &mut harness, &mut clock);
        ctx.input.pressed = false;
        ctx.input.down = false;
        ctx.input.released = true;
        step(&mut ctx, &mut target, &mut harness, &mut clock);
        ctx.input.released = false;
        ctx.input.pointer = None;

        let mut selected_group = None;
        while let Ok(ev) = harness.0.events_rx.try_recv() {
            if let AppEvent::UiCommand(UiCommand::SelectGroup(id)) = ev {
                selected_group = Some(id);
            }
        }
        assert_eq!(
            selected_group,
            Some(g2),
            "bottom edge of overflowing group tab must remain clickable"
        );

        // Clicking the very right edge of the 2nd category pill must emit SelectCategory(c2).
        let c2_rect = harness.0.main_view.cat_rects[&c2];
        assert!(c2_rect.w > 20.0 && c2_rect.h > 10.0);
        let cx = c2_rect.right() - 2.0;
        let cy = c2_rect.y + c2_rect.h * 0.5;
        ctx.input.pointer = Some((cx, cy));
        step(&mut ctx, &mut target, &mut harness, &mut clock);
        ctx.input.pressed = true;
        ctx.input.down = true;
        step(&mut ctx, &mut target, &mut harness, &mut clock);
        ctx.input.pressed = false;
        ctx.input.down = false;
        ctx.input.released = true;
        step(&mut ctx, &mut target, &mut harness, &mut clock);
        ctx.input.released = false;
        ctx.input.pointer = None;

        let mut selected_cat = None;
        while let Ok(ev) = harness.0.events_rx.try_recv() {
            if let AppEvent::UiCommand(UiCommand::SelectCategory(id)) = ev {
                selected_cat = Some(id);
            }
        }
        assert_eq!(
            selected_cat,
            Some(c2),
            "right edge of overflowing category pill must remain clickable"
        );

        // Drag the dedicated 6 DIP horizontal group scrollbar track.
        let bar_rect = harness.0.main_view.group_bar_rect;
        let g_track_y = bar_rect.bottom() - 3.0;
        let g_start_x = bar_rect.x + 24.0;
        let g_end_x = bar_rect.right() - 48.0;
        ctx.input.pointer = Some((g_start_x, g_track_y));
        step(&mut ctx, &mut target, &mut harness, &mut clock);
        ctx.input.pressed = true;
        ctx.input.down = true;
        step(&mut ctx, &mut target, &mut harness, &mut clock);
        ctx.input.pressed = false;
        ctx.input.pointer = Some((g_end_x, g_track_y));
        step(&mut ctx, &mut target, &mut harness, &mut clock);
        ctx.input.down = false;
        ctx.input.released = true;
        step(&mut ctx, &mut target, &mut harness, &mut clock);
        ctx.input.released = false;
        ctx.input.pointer = None;

        assert!(
            harness.0.main_view.last_group_scroll_offset > 20.0,
            "dragging slim group scrollbar must scroll, got {}",
            harness.0.main_view.last_group_scroll_offset
        );
        while let Ok(ev) = harness.0.events_rx.try_recv() {
            assert!(
                !matches!(ev, AppEvent::UiCommand(UiCommand::SelectGroup(_))),
                "dragging group scrollbar must not emit SelectGroup"
            );
        }

        // Drag the dedicated 6 DIP vertical category scrollbar track.
        let rail_rect = harness.0.main_view.cat_rail_rect;
        let c_track_x = rail_rect.right() - 3.0;
        let c_start_y = rail_rect.y + 20.0;
        let c_end_y = rail_rect.bottom() - 48.0;
        ctx.input.pointer = Some((c_track_x, c_start_y));
        step(&mut ctx, &mut target, &mut harness, &mut clock);
        ctx.input.pressed = true;
        ctx.input.down = true;
        step(&mut ctx, &mut target, &mut harness, &mut clock);
        ctx.input.pressed = false;
        ctx.input.pointer = Some((c_track_x, c_end_y));
        step(&mut ctx, &mut target, &mut harness, &mut clock);
        ctx.input.down = false;
        ctx.input.released = true;
        step(&mut ctx, &mut target, &mut harness, &mut clock);
        ctx.input.released = false;
        ctx.input.pointer = None;

        assert!(
            harness.0.main_view.last_cat_scroll_offset > 20.0,
            "dragging slim category scrollbar must scroll, got {}",
            harness.0.main_view.last_cat_scroll_offset
        );
        while let Ok(ev) = harness.0.events_rx.try_recv() {
            assert!(
                !matches!(ev, AppEvent::UiCommand(UiCommand::SelectCategory(_))),
                "dragging category scrollbar must not emit SelectCategory"
            );
        }

        // Animations and auto-hide linger timer must settle cleanly after pointer release.
        let mut final_settled = false;
        for _ in 0..60 {
            let out = step(&mut ctx, &mut target, &mut harness, &mut clock);
            if !out.repaint {
                final_settled = true;
                break;
            }
        }
        assert!(final_settled, "slim scrollbars must settle after release");
    }

    #[test]
    fn waterfall_header_click_toggles_collapse_and_expand() {
        use cpui::{App, Context, Offscreen};
        struct MainHarness(CpuiApp);
        impl App for MainHarness {
            fn ui(&mut self, ui: &mut Ui<'_>) {
                render(&mut self.0, ui);
            }
        }

        let dir = tempfile::tempdir().unwrap();
        let mut app =
            CpuiApp::new_headless_for_preview(dir.path().to_path_buf(), false, false).unwrap();
        let g1 = app.store.save_collection(None, None, "Group 1").unwrap();
        let c1 = app.store.save_collection(None, Some(g1), "Cat 1").unwrap();
        let c2 = app.store.save_collection(None, Some(g1), "Cat 2").unwrap();
        let mut c1_ids = Vec::new();
        for i in 0..12 {
            let id = app
                .store
                .save_entry(&Entry {
                    id: 0,
                    collection_id: c1,
                    name: format!("C1 Item {i}"),
                    aliases: String::new(),
                    notes: String::new(),
                    target: Target::Url {
                        url: format!("https://example.com/c1/{i}"),
                    },
                    position: i,
                    icon: vec![],
                })
                .unwrap();
            c1_ids.push(id);
        }
        for i in 0..2 {
            app.store
                .save_entry(&Entry {
                    id: 0,
                    collection_id: c2,
                    name: format!("C2 Item {i}"),
                    aliases: String::new(),
                    notes: String::new(),
                    target: Target::Url {
                        url: format!("https://example.com/c2/{i}"),
                    },
                    position: i,
                    icon: vec![],
                })
                .unwrap();
        }
        app.settings.hide_category_rail = true;
        app.settings.list_view = false;
        app.settings.tile_view = false;
        app.group = g1;
        app.collection = c1;
        app.refresh().unwrap();

        let (light, _) = crate::theme::themes();
        let mut ctx = Context::new(light);
        let mut target = Offscreen::new(400.0, 320.0, 1.0).unwrap();
        let mut harness = MainHarness(app);
        let mut clock = Instant::now();

        let step = |ctx: &mut Context,
                    target: &mut Offscreen,
                    harness: &mut MainHarness,
                    clock: &mut Instant| {
            *clock += Duration::from_millis(16);
            ctx.input.time = Some(*clock);
            ctx.frame(target, harness)
        };
        let click = |ctx: &mut Context,
                     target: &mut Offscreen,
                     harness: &mut MainHarness,
                     clock: &mut Instant,
                     x: f32,
                     y: f32| {
            ctx.input.pointer = Some((x, y));
            step(ctx, target, harness, clock);
            ctx.input.pressed = true;
            ctx.input.down = true;
            step(ctx, target, harness, clock);
            ctx.input.pressed = false;
            ctx.input.down = false;
            ctx.input.released = true;
            step(ctx, target, harness, clock);
            ctx.input.released = false;
            // Let the updated fold/selection render on the following frame.
            step(ctx, target, harness, clock);
        };

        for _ in 0..8 {
            step(&mut ctx, &mut target, &mut harness, &mut clock);
        }
        let area = harness.0.main_view.grid_area_rect;
        assert!(area.w > 100.0 && area.h > 100.0);
        let hdr_x = area.x + 80.0;
        let header_y_for = |app: &CpuiApp, cat_id: i64| {
            let sec_y = app.main_view.last_grid_layout.section_y(cat_id).unwrap() as f32;
            area.y
                + 8.0
                + (sec_y - app.main_view.last_grid_scroll_offset)
                + grid::HEADER_HEIGHT_PX as f32 * 0.5
        };
        assert!(
            harness
                .0
                .main_view
                .last_grid_ids
                .iter()
                .any(|id| c1_ids.contains(id)),
            "c1 entries must start expanded"
        );

        // 1. Click center of c1's waterfall header to collapse it.
        let hdr_y = header_y_for(&harness.0, c1);
        click(
            &mut ctx,
            &mut target,
            &mut harness,
            &mut clock,
            hdr_x,
            hdr_y,
        );
        assert!(
            harness.0.browsing.collapsed.contains(&c1),
            "clicking waterfall header must collapse c1"
        );
        assert!(
            harness
                .0
                .main_view
                .last_grid_ids
                .iter()
                .all(|id| !c1_ids.contains(id)),
            "collapsing c1 must remove its items from last_grid_ids"
        );

        // 2. Click c1's header again to expand it (move away briefly to avoid double-click).
        ctx.input.pointer = None;
        clock += Duration::from_millis(500);
        step(&mut ctx, &mut target, &mut harness, &mut clock);
        let hdr_y = header_y_for(&harness.0, c1);
        click(
            &mut ctx,
            &mut target,
            &mut harness,
            &mut clock,
            hdr_x,
            hdr_y,
        );
        assert!(
            !harness.0.browsing.collapsed.contains(&c1),
            "clicking collapsed waterfall header must expand c1"
        );
        assert!(
            harness
                .0
                .main_view
                .last_grid_ids
                .iter()
                .any(|id| c1_ids.contains(id)),
            "expanding c1 must restore its items in last_grid_ids"
        );

        // 3. Scroll down inside c1 so its sticky header is active, then click the sticky header.
        let c1_y = harness.0.main_view.last_grid_layout.section_y(c1).unwrap() as f32;
        harness.0.main_view.pending_grid_scroll = Some(c1_y + 48.0);
        for _ in 0..4 {
            step(&mut ctx, &mut target, &mut harness, &mut clock);
        }
        assert!(
            harness.0.main_view.last_grid_scroll_offset > c1_y + 10.0,
            "grid must scroll into c1 so sticky header activates, got {} (c1_y={c1_y})",
            harness.0.main_view.last_grid_scroll_offset
        );
        let sticky_y = area.y + grid::HEADER_HEIGHT_PX as f32 * 0.5;
        ctx.input.pointer = None;
        clock += Duration::from_millis(500);
        step(&mut ctx, &mut target, &mut harness, &mut clock);
        click(
            &mut ctx,
            &mut target,
            &mut harness,
            &mut clock,
            hdr_x,
            sticky_y,
        );
        assert!(
            harness.0.browsing.collapsed.contains(&c1),
            "clicking sticky waterfall header must collapse c1"
        );

        // 4. Expand c1 again, hover its header to reveal `+`, and verify clicking `+` adds
        //    instead of collapsing.
        ctx.input.pointer = None;
        clock += Duration::from_millis(500);
        step(&mut ctx, &mut target, &mut harness, &mut clock);
        let hdr_y = header_y_for(&harness.0, c1);
        click(
            &mut ctx,
            &mut target,
            &mut harness,
            &mut clock,
            hdr_x,
            hdr_y,
        );
        assert!(!harness.0.browsing.collapsed.contains(&c1));
        harness.0.deferred_control.clear();
        let hdr_y = header_y_for(&harness.0, c1);
        let add_x = area.right() - 15.0 - 15.0;
        clock += Duration::from_millis(500);
        ctx.input.pointer = Some((add_x, hdr_y));
        step(&mut ctx, &mut target, &mut harness, &mut clock);
        click(
            &mut ctx,
            &mut target,
            &mut harness,
            &mut clock,
            add_x,
            hdr_y,
        );
        assert!(
            !harness.0.browsing.collapsed.contains(&c1),
            "clicking quick-add '+' button must not collapse c1"
        );
        assert!(
            !harness.0.deferred_control.is_empty(),
            "clicking quick-add '+' button must enqueue deferred open_editor action"
        );
    }

    #[test]
    fn hide_workspace_frame_removes_outer_gutter_while_preserving_layout() {
        use cpui::{App, Context, Offscreen};
        struct MainHarness(CpuiApp);
        impl App for MainHarness {
            fn ui(&mut self, ui: &mut Ui<'_>) {
                render(&mut self.0, ui);
            }
        }

        let dir = tempfile::tempdir().unwrap();
        let mut app =
            CpuiApp::new_headless_for_preview(dir.path().to_path_buf(), false, false).unwrap();
        let g1 = app.store.save_collection(None, None, "Group 1").unwrap();
        let c1 = app.store.save_collection(None, Some(g1), "Cat 1").unwrap();
        app.settings.hide_category_rail = true;
        app.settings.hide_workspace_frame = false;
        app.settings.list_view = false;
        app.settings.tile_view = false;
        app.group = g1;
        app.collection = c1;
        app.refresh().unwrap();

        let (light, _) = crate::theme::themes();
        let mut ctx = Context::new(light);
        let mut target = Offscreen::new(400.0, 320.0, 1.0).unwrap();
        let mut harness = MainHarness(app);

        for _ in 0..4 {
            ctx.frame(&mut target, &mut harness);
        }
        let framed_waterfall = harness.0.main_view.grid_area_rect;
        let framed_waterfall_cols = harness.0.main_view.last_grid_columns;

        harness.0.settings.hide_workspace_frame = true;
        for _ in 0..4 {
            ctx.frame(&mut target, &mut harness);
        }
        let flat_waterfall = harness.0.main_view.grid_area_rect;
        assert!(flat_waterfall.x < framed_waterfall.x);
        assert!(flat_waterfall.right() > framed_waterfall.right());
        assert!(flat_waterfall.bottom() > framed_waterfall.bottom());
        assert!(flat_waterfall.w > framed_waterfall.w + 10.0);
        assert_eq!(harness.0.main_view.last_grid_columns, framed_waterfall_cols);

        // Sidebar mode also drops the right & bottom 6 DIP gutters while keeping column count.
        harness.0.settings.hide_category_rail = false;
        harness.0.settings.hide_workspace_frame = false;
        for _ in 0..4 {
            ctx.frame(&mut target, &mut harness);
        }
        let framed_sidebar = harness.0.main_view.grid_area_rect;
        let framed_sidebar_cols = harness.0.main_view.last_grid_columns;

        harness.0.settings.hide_workspace_frame = true;
        for _ in 0..4 {
            ctx.frame(&mut target, &mut harness);
        }
        let flat_sidebar = harness.0.main_view.grid_area_rect;
        assert!((flat_sidebar.x - framed_sidebar.x).abs() < 0.1);
        assert!(flat_sidebar.right() > framed_sidebar.right());
        assert!(flat_sidebar.bottom() > framed_sidebar.bottom());
        assert_eq!(harness.0.main_view.last_grid_columns, framed_sidebar_cols);
    }

    #[test]
    fn marquee_skips_waterfall_headers_and_adapts_to_borderless_workspace() {
        use cpui::{App, Context, Offscreen};
        struct MainHarness(CpuiApp);
        impl App for MainHarness {
            fn ui(&mut self, ui: &mut Ui<'_>) {
                render(&mut self.0, ui);
            }
        }

        let dir = tempfile::tempdir().unwrap();
        let mut app =
            CpuiApp::new_headless_for_preview(dir.path().to_path_buf(), false, false).unwrap();
        app.store.ensure_categories().unwrap();
        let g1 = app.store.save_collection(None, None, "Group 1").unwrap();
        let c1 = app.store.save_collection(None, Some(g1), "Cat 1").unwrap();
        let mut entry_id = 0;
        for i in 0..6 {
            let id = app
                .store
                .save_entry(&Entry {
                    id: 0,
                    collection_id: c1,
                    name: format!("Item {i}"),
                    aliases: String::new(),
                    notes: String::new(),
                    target: Target::Url {
                        url: format!("https://example.com/borderless/{i}"),
                    },
                    position: i,
                    icon: vec![],
                })
                .unwrap();
            if i == 0 {
                entry_id = id;
            }
        }
        app.settings.hide_category_rail = true;
        app.settings.hide_workspace_frame = true;
        app.settings.list_view = false;
        app.settings.tile_view = false;
        app.group = g1;
        app.collection = c1;
        app.refresh().unwrap();
        app.browsing.selected = std::collections::HashSet::from([entry_id]);

        let (light, _) = crate::theme::themes();
        let mut target = Offscreen::new(640.0, 420.0, 1.0).unwrap();
        let mut ctx = Context::new(light);
        let mut harness = MainHarness(app);
        for _ in 0..8 {
            ctx.frame(&mut target, &mut harness);
        }

        let area = harness.0.main_view.grid_area_rect;
        assert!(area.w > 100.0 && area.h > 100.0);
        assert!(
            !harness.0.main_view.marquee_header_rects.is_empty(),
            "waterfall headers must register exclusion rects"
        );

        // 1. Press and drag starting on a waterfall header: marquee must not arm or clear selection.
        let header = harness.0.main_view.marquee_header_rects[0];
        let (hx, hy) = (header.x + header.w * 0.5, header.y + header.h * 0.5);
        ctx.input.pointer = Some((hx, hy));
        ctx.input.pressed = true;
        ctx.input.down = true;
        ctx.frame(&mut target, &mut harness);
        ctx.input.pressed = false;
        ctx.input.pointer = Some((hx + 60.0, hy + 40.0));
        for _ in 0..3 {
            ctx.frame(&mut target, &mut harness);
        }
        assert!(!harness.0.main_view.marquee_active);
        assert!(harness.0.main_view.marquee_origin.is_none());
        ctx.input.released = true;
        ctx.input.down = false;
        ctx.frame(&mut target, &mut harness);
        ctx.input.released = false;
        assert!(
            harness.0.browsing.selected.contains(&entry_id),
            "dragging from waterfall header must not clear existing selection"
        );

        // 2. Drag in borderless grid blank space: marquee still works within expanded grid_area_rect.
        let r0 = harness
            .0
            .main_view
            .marquee_item_rects
            .iter()
            .find(|(id, _)| *id == entry_id)
            .map(|(_, r)| *r)
            .expect("target entry rendered");
        let clip = harness.0.main_view.marquee_clip_rect;
        let sx = (clip.x + r0.x) * 0.5;
        let sy = (clip.y + r0.y) * 0.5;
        assert!(
            point_in_rect(&clip, sx, sy)
                && !harness
                    .0
                    .main_view
                    .marquee_header_rects
                    .iter()
                    .any(|r| point_in_rect(r, sx, sy))
                && !harness
                    .0
                    .main_view
                    .marquee_item_rects
                    .iter()
                    .any(|(_, r)| point_in_rect(r, sx, sy))
        );
        harness.0.browsing.clear_selection();
        ctx.input.pointer = Some((sx, sy));
        ctx.input.pressed = true;
        ctx.input.down = true;
        ctx.frame(&mut target, &mut harness);
        ctx.input.pressed = false;
        ctx.input.pointer = Some((r0.x + r0.w * 0.5, r0.y + r0.h * 0.5));
        ctx.frame(&mut target, &mut harness);
        ctx.frame(&mut target, &mut harness);
        assert!(harness.0.main_view.marquee_active);
        assert!(harness.0.browsing.selected.contains(&entry_id));
        ctx.input.released = true;
        ctx.input.down = false;
        ctx.frame(&mut target, &mut harness);
        ctx.input.released = false;
    }
}
