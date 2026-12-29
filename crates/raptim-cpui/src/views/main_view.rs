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
pub(crate) use chrome::category_rail_width;
pub(crate) mod grid;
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
    model::{Entry, Error, Target},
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
    CollectionIconPicker,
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
    CollectionIconPicker {
        id: i64,
        name: String,
        error: String,
    },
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
            Self::CollectionIconPicker { .. } => MainModalKind::CollectionIconPicker,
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
    pub(crate) drop_reveal: Option<(Instant, u64)>,
    pub(crate) external_pos: (f32, f32),
    pub(crate) external_files: bool,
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
    pub(crate) last_grid_metrics: Option<(usize, i32, bool)>,
    pub(super) last_grid_layout: GridLayout,
    pub(super) last_grid_ids: Vec<i64>,
    pub(crate) last_grid_columns: usize,
    pub(super) last_grid_scroll_offset: f32,
    pub(super) last_grid_viewport_h: f32,
    pub(super) pending_grid_scroll: Option<f32>,
    pub(super) reveal_selected_entry: bool,
    pub(super) reveal_selected_search: bool,
    pub(super) search_menu_anchor: Option<(i64, (f32, f32))>,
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
    pub(super) cat_scroll_rect: Rect,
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
    pub(super) marquee_header_rects: Vec<(i64, cpui::Rect)>,
    drop_clash_cache: Option<(u64, i64, i64, bool, u64, bool)>,
}

impl MainViewState {
    /// A final OLE DragOver and Drop can arrive in the same event-loop turn.
    /// Resolve a changed point against the last painted frame even without another repaint.
    pub(crate) fn external_hover(&mut self, x: f32, y: f32, files: bool) {
        if !self.drop_hover || self.external_pos != (x, y) {
            self.external_category = self.drop_category_at(x, y);
        }
        self.drop_hover = true;
        self.external_pos = (x, y);
        self.external_files = files;
    }

    fn drop_category_at(&self, x: f32, y: f32) -> i64 {
        if self.last_grid_layout.has_headers && self.grid_area_rect.contains(x, y) {
            // Sticky headers are painted last and cover the scrolled rows beneath them.
            if let Some(&(id, _)) = self
                .marquee_header_rects
                .iter()
                .rfind(|(_, r)| r.contains(x, y))
            {
                return id;
            }
            let local_y = (y - self.grid_area_rect.y - 8.0).max(0.0);
            return self
                .last_grid_layout
                .category_at_y(self.last_grid_scroll_offset + local_y)
                .unwrap_or(0);
        }
        if self
            .last_grid_scope
            .is_some_and(|(_, _, waterfall)| !waterfall)
            && self.cat_scroll_rect.contains(x, y)
        {
            return self
                .cat_rects
                .iter()
                .find_map(|(&id, r)| r.contains(x, y).then_some(id))
                .unwrap_or(0);
        }
        0
    }

    fn drop_category_rect(&self, id: i64) -> Option<Rect> {
        if self.search_open || self.blocks_background() {
            return None;
        }
        let (_, _, waterfall) = self.last_grid_scope?;
        if waterfall {
            let (_, rect) = self
                .marquee_header_rects
                .iter()
                .rfind(|(cat, _)| *cat == id)?;
            rect_intersection(rect.inset(0.0, 2.0), self.grid_area_rect)
        } else {
            rect_intersection(*self.cat_rects.get(&id)?, self.cat_scroll_rect)
        }
    }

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

    #[cfg(test)]
    pub(crate) fn last_grid_ids(&self) -> &[i64] {
        &self.last_grid_ids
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
        self.drop_reveal = None;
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

    /// Configures the collection icon picker modal for headless offscreen previews.
    #[doc(hidden)]
    #[inline(never)]
    pub fn open_preview_collection_icon_picker(&mut self, id: i64, name: String) {
        self.modal = Some(MainModal::CollectionIconPicker {
            id,
            name,
            error: String::new(),
        });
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

pub(crate) fn external_drop_category(app: &CpuiApp) -> i64 {
    if app.main_view.external_category != 0 {
        app.category_for(app.main_view.external_category)
    } else {
        app.collection
    }
}

/// The preview and the eventual drop use the same hit test, including partially visible cards.
pub(crate) fn external_program(app: &CpuiApp) -> Option<(&Entry, Rect)> {
    let view = &app.main_view;
    let (x, y) = view.external_pos;
    if !view.drop_hover
        || !view.external_files
        || view.search_open
        || view.batch_mode
        || app.phase.is_collapsed()
        || view.blocks_background()
        || view.more_open
        || app.tools_state.any_open()
        || view.last_grid_metrics.is_none()
        || view.last_grid_scope
            != Some((app.group, app.collection, app.settings.hide_category_rail))
        || !view.marquee_clip_rect.contains(x, y)
        || view
            .marquee_header_rects
            .iter()
            .any(|(_, r)| r.contains(x, y))
    {
        return None;
    }
    let &(id, rect) = view
        .marquee_item_rects
        .iter()
        .find(|(_, r)| r.contains(x, y))?;
    let entry = app.entry_by_id(id)?;
    (!app.settings.is_linked_category(entry.collection_id)
        && platform::drop_target::can_open_files(&entry.target))
    .then(|| (entry, rect.intersect(view.marquee_clip_rect)))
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

/// Use the first offscreen layout to hover a file over a visible program on the next frame.
pub fn render_preview_file_drop(app: &mut CpuiApp, ui: &mut Ui<'_>) {
    let view = &app.main_view;
    if let Some((_, rect)) = view.marquee_item_rects.iter().find(|(id, _)| {
        app.entry_by_id(*id)
            .is_some_and(|entry| platform::drop_target::can_open_files(&entry.target))
    }) {
        let rect = rect.intersect(view.marquee_clip_rect);
        app.main_view
            .external_hover(rect.x + rect.w * 0.5, rect.y + rect.h * 0.5, true);
    }
    render(app, ui);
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

                    // Auto-scroll can change the drop target even with a stationary pointer.
                    if app.main_view.drop_hover {
                        let (x, y) = app.main_view.external_pos;
                        app.main_view.external_category = app.main_view.drop_category_at(x, y);
                        overlays::render_external_drop(app, ui, &palette);
                    } else {
                        app.main_view.external_category = 0;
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
                        .any(|(_, r)| point_in_rect(r, px, py))
            });
        if let (true, Some(pt)) = (hit_grid_blank, pointer) {
            let additive = ui.input().command || (app.native_key_modifiers() & 2 != 0);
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
    let copy_mode = ui.input().command || (app.native_key_modifiers() & 2 != 0);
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
    app.grid_categories()
        .filter(|c| !app.settings.is_linked_category(c.id))
        .flat_map(|c| app.category_entry_ids(c.id).iter().copied())
        .collect()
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

/// Ctrl+F and the titlebar refocus an existing search. Type-to-search seeds a new one.
fn open_search(app: &mut CpuiApp, initial: Option<String>) {
    app.main_view.focus_search_next = true;
    app.main_view.search_from_typing = initial.is_some();
    app.main_view.search_select_all_next = initial.is_none();
    app.main_view.search_caret_end_next = initial.is_some();
    if app.main_view.search_open {
        return;
    }
    app.main_view.search_saved_selection = app.main_view.selected_id;
    app.main_view.search_open = true;
    if let Some(text) = initial {
        app.clear_non_batch_selection();
        app.main_view.nav_focus = None;
        app.main_view.non_grid_focused = false;
        app.main_view.search_query = text;
    }
    input::normalize_search_scope(app);
    restart_search(app);
}

/// A new query or scope starts at the best match (no selection for recent items).
/// Background refreshes use `refresh_search_results` directly to keep manual selections.
fn restart_search(app: &mut CpuiApp) {
    app.main_view.selected_id = 0;
    app.refresh_search_results();
    app.main_view.reveal_selected_search = app.main_view.selected_id != 0;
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
mod tests;
