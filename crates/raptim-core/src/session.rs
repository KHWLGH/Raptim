//! Local window state and transient browsing state; never exported as business data.
use serde::{Deserialize, Serialize};
use std::collections::{HashMap, HashSet};

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct WindowState {
    pub always_on_top: bool,
    pub x: i32,
    pub y: i32,
    pub width: f32,
    pub height: f32,
    pub monitor: String,
    pub edge: Option<u8>,
    pub group: i64,
    pub category: i64,
    #[serde(skip_serializing_if = "HashSet::is_empty")]
    pub collapsed: HashSet<i64>,
}

#[derive(Clone, Debug, PartialEq)]
pub enum MainWindowPhase {
    /// Hidden to tray; remembers the last docked edge so the next summon can restore docking.
    Hidden {
        last_dock: Option<crate::docking::Edge>,
    },
    /// Visible as an undocked floating window.
    Floating,
    /// Visible and anchored to a monitor edge or corner.
    Docked {
        anchor: crate::docking::DockAnchor,
        collapsed: bool,
        waiting_hover_after_protection: bool,
    },
    /// Suspended because fullscreen / strict Game DND protection became active.
    /// Holds the live `DockAnchor` in memory so release restores without depending on debounced disk saves.
    ProtectedSuspended {
        resume_anchor: Option<crate::docking::DockAnchor>,
        last_dock: Option<crate::docking::Edge>,
    },
}

impl Default for MainWindowPhase {
    fn default() -> Self {
        Self::Hidden { last_dock: None }
    }
}

impl MainWindowPhase {
    pub fn hidden(last_dock: Option<crate::docking::Edge>) -> Self {
        Self::Hidden { last_dock }
    }

    pub fn dock_anchor(&self) -> Option<&crate::docking::DockAnchor> {
        match self {
            Self::Docked { anchor, .. } => Some(anchor),
            _ => None,
        }
    }

    pub fn dock_anchor_mut(&mut self) -> Option<&mut crate::docking::DockAnchor> {
        match self {
            Self::Docked { anchor, .. } => Some(anchor),
            _ => None,
        }
    }

    pub fn dock_edge(&self) -> Option<crate::docking::Edge> {
        self.dock_anchor().map(|a| a.edge)
    }

    pub fn persisted_edge(&self) -> Option<crate::docking::Edge> {
        match self {
            Self::Docked { anchor, .. } => Some(anchor.edge),
            Self::ProtectedSuspended {
                resume_anchor,
                last_dock,
            } => resume_anchor.as_ref().map(|a| a.edge).or(*last_dock),
            Self::Hidden { last_dock } => *last_dock,
            Self::Floating => None,
        }
    }

    pub fn is_collapsed(&self) -> bool {
        matches!(
            self,
            Self::Docked {
                collapsed: true,
                ..
            }
        )
    }

    pub fn is_waiting_hover_after_protection(&self) -> bool {
        matches!(
            self,
            Self::Docked {
                waiting_hover_after_protection: true,
                ..
            }
        )
    }

    pub fn has_protection_resume(&self) -> bool {
        matches!(
            self,
            Self::ProtectedSuspended {
                resume_anchor: Some(_),
                ..
            }
        )
    }

    pub fn dock_at(
        &mut self,
        anchor: crate::docking::DockAnchor,
        collapsed: bool,
        waiting_hover_after_protection: bool,
    ) {
        *self = Self::Docked {
            anchor,
            collapsed,
            waiting_hover_after_protection,
        };
    }

    pub fn float_window(&mut self) {
        *self = Self::Floating;
    }

    pub fn set_collapsed(&mut self, collapsed: bool) {
        if let Self::Docked {
            collapsed: state,
            waiting_hover_after_protection,
            ..
        } = self
        {
            *state = collapsed;
            if !collapsed {
                *waiting_hover_after_protection = false;
            }
        }
    }

    pub fn clear_waiting_hover(&mut self) {
        if let Self::Docked {
            waiting_hover_after_protection,
            ..
        } = self
        {
            *waiting_hover_after_protection = false;
        }
    }

    pub fn hide_to_tray(&mut self) {
        let last_dock = self.persisted_edge();
        *self = Self::Hidden { last_dock };
    }

    pub fn clear_dock_memory(&mut self) {
        match self {
            Self::Hidden { last_dock } => *last_dock = None,
            Self::ProtectedSuspended {
                resume_anchor,
                last_dock,
            } => {
                *resume_anchor = None;
                *last_dock = None;
            }
            Self::Docked { .. } => *self = Self::Floating,
            Self::Floating => {}
        }
    }

    /// Transitions into protection suspension. If already suspended, keeps the existing
    /// `resume_anchor` intact so Strict <-> Fullscreen transitions never lose recovery state.
    pub fn enter_protection(
        &mut self,
        visible: bool,
        edge_hide: bool,
        pinned: bool,
        fallback_anchor: Option<crate::docking::DockAnchor>,
    ) {
        if matches!(self, Self::ProtectedSuspended { .. }) {
            return;
        }
        let last_dock = self
            .persisted_edge()
            .or_else(|| fallback_anchor.as_ref().map(|a| a.edge));
        let resume_anchor = if edge_hide && !pinned {
            match self {
                Self::Docked { anchor, .. } if visible => Some(anchor.clone()),
                Self::Hidden { .. } if !visible => fallback_anchor,
                _ => None,
            }
        } else {
            None
        };
        *self = Self::ProtectedSuspended {
            resume_anchor,
            last_dock,
        };
    }

    /// Consumes the suspended protection anchor once protection drops back to `Normal`.
    pub fn take_protection_resume(
        &mut self,
        edge_hide: bool,
        pinned: bool,
    ) -> Option<crate::docking::DockAnchor> {
        let Self::ProtectedSuspended {
            resume_anchor,
            last_dock,
        } = self
        else {
            return None;
        };
        let taken = resume_anchor.take().filter(|_| edge_hide && !pinned);
        let remembered = taken.as_ref().map(|a| a.edge).or(*last_dock);
        *self = Self::Hidden {
            last_dock: remembered,
        };
        taken
    }
}

#[derive(Clone, Debug, Default, PartialEq)]
pub enum DragState {
    #[default]
    Idle,
    /// Left button pressed on title bar; waiting for pointer movement past `threshold_px`
    /// before detaching an existing dock anchor.
    Pending {
        start_cursor: (i32, i32),
        threshold_px: i32,
        saved_anchor: Option<crate::docking::DockAnchor>,
    },
    /// Actively moving the main window.
    Active {
        saved_anchor: Option<crate::docking::DockAnchor>,
    },
}

impl DragState {
    pub fn is_engaged(&self) -> bool {
        !matches!(self, Self::Idle)
    }

    pub fn is_active(&self) -> bool {
        matches!(self, Self::Active { .. })
    }
}

#[derive(Default)]
pub struct ProtectionResume(pub Option<WindowState>);
impl ProtectionResume {
    pub fn enter(&mut self, visible: bool, edge_hide: bool, pinned: bool, state: &WindowState) {
        self.0 = (visible && edge_hide && !pinned && state.edge.is_some()).then(|| state.clone());
    }
    pub fn cancel(&mut self) {
        self.0 = None;
    }
    pub fn take(&mut self, edge_hide: bool, pinned: bool) -> Option<WindowState> {
        self.0.take().filter(|_| edge_hide && !pinned)
    }
}
impl WindowState {
    pub fn valid_geometry(&self) -> bool {
        self.width.is_finite()
            && self.height.is_finite()
            && (320.0..=10000.0).contains(&self.width)
            && (360.0..=10000.0).contains(&self.height)
            && self
                .edge
                .is_none_or(|id| crate::docking::Edge::from_id(id).is_some())
    }
}

#[derive(Clone, Copy, Default, PartialEq, Eq)]
pub enum SearchScope {
    #[default]
    All,
    Group,
    Category,
}
impl SearchScope {
    pub fn category_filter(
        self,
        collections: &[crate::model::Collection],
        group: i64,
        category: i64,
    ) -> impl Fn(i64) -> bool + use<> {
        let group_categories: HashSet<_> = if self == Self::Group {
            collections
                .iter()
                .filter(|node| node.parent_id == Some(group))
                .map(|node| node.id)
                .collect()
        } else {
            HashSet::new()
        };
        move |entry_category| match self {
            Self::All => true,
            Self::Category => entry_category == category,
            Self::Group => group_categories.contains(&entry_category),
        }
    }
}
impl From<i32> for SearchScope {
    fn from(value: i32) -> Self {
        match value {
            1 => Self::Group,
            2 => Self::Category,
            _ => Self::All,
        }
    }
}
#[derive(Default)]
pub struct Browsing {
    pub collapsed: HashSet<i64>,
    pub views: HashMap<i64, (f32, i32)>,
    pub group_categories: HashMap<i64, i64>,
    pub selected: HashSet<i64>,
    pub anchor: Option<i64>,
}
impl Browsing {
    pub fn toggle_visible(&mut self, visible: &[i64]) {
        let selected = !visible.is_empty() && visible.iter().all(|id| self.selected.contains(id));
        if selected {
            for id in visible {
                self.selected.remove(id);
            }
        } else {
            self.selected.extend(visible);
        }
        self.anchor = None;
    }

    pub fn ordered_selection(&self, visible: &[i64], all: impl Iterator<Item = i64>) -> Vec<i64> {
        let mut remaining = self.selected.clone();
        visible
            .iter()
            .copied()
            .chain(all)
            .filter(|id| remaining.remove(id))
            .collect()
    }

    pub fn clear_selection(&mut self) {
        self.selected.clear();
        self.anchor = None;
    }
    pub fn toggle(&mut self, id: i64, extend: bool, ordered: &[i64]) {
        if !ordered.contains(&id) {
            return;
        }
        if extend
            && let Some(a) = self
                .anchor
                .and_then(|a| ordered.iter().position(|i| *i == a))
            && let Some(b) = ordered.iter().position(|i| *i == id)
        {
            self.selected.extend(&ordered[a.min(b)..=a.max(b)]);
        } else {
            if !self.selected.remove(&id) {
                self.selected.insert(id);
            }
            self.anchor = Some(id);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn selection_spans_filters_without_changing_hidden_checks() {
        let mut browsing = Browsing::default();
        browsing.toggle_visible(&[2, 4]);
        browsing.toggle_visible(&[1, 3]);
        assert_eq!(browsing.ordered_selection(&[3, 1], 1..=5), [3, 1, 2, 4]);
        browsing.toggle_visible(&[1, 3]);
        assert_eq!(browsing.ordered_selection(&[], 1..=5), [2, 4]);
        browsing.toggle(5, true, &[1, 5]);
        assert_eq!(browsing.ordered_selection(&[5], 1..=5), [5, 2, 4]);
    }
    #[test]
    fn protection_resume_requires_visible_unpinned_docked_window_and_is_consumed() {
        let state = WindowState {
            width: 440.,
            height: 640.,
            edge: Some(0),
            ..Default::default()
        };
        let mut resume = ProtectionResume::default();
        for (visible, enabled, pinned) in [
            (false, true, false),
            (true, false, false),
            (true, true, true),
        ] {
            resume.enter(visible, enabled, pinned, &state);
            assert!(resume.take(true, false).is_none());
        }
        resume.enter(
            true,
            true,
            false,
            &WindowState {
                edge: None,
                ..state.clone()
            },
        );
        assert!(resume.take(true, false).is_none());
        resume.enter(true, true, false, &state);
        assert_eq!(resume.take(true, false), Some(state.clone()));
        assert!(resume.take(true, false).is_none());
        resume.enter(true, true, false, &state);
        resume.cancel();
        assert!(resume.take(true, false).is_none());
        resume.enter(true, true, false, &state);
        assert!(resume.take(false, false).is_none());
        resume.enter(true, true, false, &state);
        assert!(resume.take(true, true).is_none());
        let old: WindowState = serde_json::from_str(r#"{"width":440,"height":640}"#).unwrap();
        assert!(!old.always_on_top);
        assert!(old.collapsed.is_empty());
    }
    #[test]
    fn search_scope_excludes_sibling_groups_and_stale_categories() {
        let collections = [
            (1, None),
            (2, Some(1)),
            (3, Some(1)),
            (4, None),
            (5, Some(4)),
        ]
        .into_iter()
        .map(|(id, parent_id)| crate::model::Collection {
            id,
            parent_id,
            name: id.to_string(),
            position: id,
        })
        .collect::<Vec<_>>();
        let eligible = |scope: SearchScope| {
            let includes = scope.category_filter(&collections, 1, 2);
            [2, 3, 5]
                .into_iter()
                .filter(|id| includes(*id))
                .collect::<Vec<_>>()
        };
        assert_eq!(eligible(SearchScope::All), [2, 3, 5]);
        assert_eq!(eligible(SearchScope::Group), [2, 3]);
        assert_eq!(eligible(SearchScope::Category), [2]);
        assert!(!SearchScope::Group.category_filter(&collections, 1, 2)(99));
        assert!(!SearchScope::Group.category_filter(&collections, 99, 2)(2));
    }
    #[test]
    fn ranges_follow_display_order_and_ignore_stale_ids() {
        let mut b = Browsing::default();
        b.toggle(5, false, &[8, 5, 2, 9]);
        b.toggle(9, true, &[8, 5, 2, 9]);
        assert_eq!(b.selected, HashSet::from([5, 2, 9]));
        b.toggle(99, false, &[8, 5, 2, 9]);
        assert_eq!(b.selected.len(), 3);
        b.clear_selection();
        assert!(b.anchor.is_none());
    }
    #[test]
    fn invalid_geometry_is_not_restored() {
        let mut s = WindowState {
            width: 320.,
            height: 360.,
            ..Default::default()
        };
        assert!(s.valid_geometry());
        for id in 0..=6 {
            s.edge = Some(id);
            assert!(s.valid_geometry());
        }
        s.edge = Some(7);
        assert!(!s.valid_geometry());
        s.edge = None;
        s.width = 319.;
        assert!(!s.valid_geometry());
        s.width = 320.;
        s.height = 359.;
        assert!(!s.valid_geometry());
        s.height = 360.;
        s.width = f32::NAN;
        assert!(!s.valid_geometry());
    }

    #[test]
    fn main_window_phase_lifecycle_and_protection_resume_invariants() {
        use crate::docking::{DockAnchor, Edge};
        use crate::windowing::Rect;

        let work = Rect {
            x: 0,
            y: 0,
            width: 1920,
            height: 1040,
        };
        let anchor = DockAnchor::new(
            Edge::Right,
            Rect {
                x: 1520,
                y: 200,
                width: 400,
                height: 540,
            },
            work,
            1.5,
            r"\\.\DISPLAY1".into(),
        );

        let mut phase = MainWindowPhase::hidden(Some(Edge::Right));
        assert_eq!(phase.persisted_edge(), Some(Edge::Right));
        assert!(phase.dock_anchor().is_none());

        // Silent startup blocked by protection arms resume directly via fallback_anchor.
        phase.enter_protection(false, true, false, Some(anchor.clone()));
        assert!(phase.has_protection_resume());
        // Secondary Strict <-> Fullscreen transition does not overwrite existing resume_anchor.
        phase.enter_protection(false, true, false, None);
        assert!(phase.has_protection_resume());
        assert_eq!(
            phase.take_protection_resume(true, false),
            Some(anchor.clone())
        );
        assert!(!phase.has_protection_resume());
        assert_eq!(phase.persisted_edge(), Some(Edge::Right));

        // Active docked window preserves live anchor into protection and restores on release.
        phase.dock_at(anchor.clone(), false, false);
        assert_eq!(phase.dock_edge(), Some(Edge::Right));
        phase.enter_protection(true, true, false, None);
        assert_eq!(
            phase.take_protection_resume(true, false),
            Some(anchor.clone())
        );

        // Pinned docked window does not auto-resume collapsed after protection.
        phase.dock_at(anchor.clone(), false, false);
        phase.enter_protection(true, true, true, None);
        assert!(phase.take_protection_resume(true, false).is_none());
        assert_eq!(phase.persisted_edge(), Some(Edge::Right));

        // Clicking X hides to tray while remembering the last docked edge; clearing dock memory
        // wipes it completely.
        phase.dock_at(anchor.clone(), false, false);
        phase.hide_to_tray();
        assert_eq!(
            phase,
            MainWindowPhase::Hidden {
                last_dock: Some(Edge::Right)
            }
        );
        phase.clear_dock_memory();
        assert_eq!(phase, MainWindowPhase::Hidden { last_dock: None });

        // DragState tracks pending vs active cleanly.
        let mut drag = DragState::Idle;
        assert!(!drag.is_engaged());
        drag = DragState::Pending {
            start_cursor: (100, 100),
            threshold_px: 6,
            saved_anchor: Some(anchor),
        };
        assert!(drag.is_engaged());
        assert!(!drag.is_active());
    }
}

/// Interval selection is independent of rendering and has no hidden-window wakeups.
/// `pointer_far` halves the docked rate while the cursor is nowhere near the collapsed strip;
/// crossing the approach margin puts the fine rate back before the reveal dwell can elapse.
pub fn interaction_interval(
    visible: bool,
    animated: bool,
    edge_or_drag: bool,
    pointer_far: bool,
) -> Option<u64> {
    if !visible {
        None
    } else if animated {
        Some(8)
    } else if edge_or_drag {
        Some(if pointer_far { 32 } else { 16 })
    } else {
        None
    }
}
/// Notices raised while protection is active cannot be shown, and re-showing them all later
/// would stack in a single-row strip. Identical text moves to the back instead of duplicating.
#[derive(Default)]
pub struct NoticeQueue {
    items: std::collections::VecDeque<String>,
    dropped: usize,
}
impl NoticeQueue {
    const LIMIT: usize = 8;
    pub fn push(&mut self, text: String) {
        if let Some(index) = self.items.iter().position(|kept| *kept == text) {
            if let Some(kept) = self.items.remove(index) {
                self.items.push_back(kept);
            }
            return;
        }
        if self.items.len() == Self::LIMIT {
            self.items.pop_front();
            self.dropped += 1;
        }
        self.items.push_back(text);
    }
    /// Returns the most recent notice with a count of what it stands in for, and clears the queue.
    pub fn take(&mut self) -> String {
        self.take_for(crate::i18n::locale())
    }

    fn take_for(&mut self, locale: crate::i18n::Locale) -> String {
        let Some(text) = self.items.pop_back() else {
            self.dropped = 0;
            return String::new();
        };
        let mut text = text;
        let more = std::mem::take(&mut self.items).len();
        if more > 0 {
            text.push_str(&match locale {
                crate::i18n::Locale::ZhCn => format!("（另有 {more} 条提示）"),
                crate::i18n::Locale::EnUs => format!(" (+{more} more)"),
            });
        }
        if self.dropped > 0 {
            text.push_str(&match locale {
                crate::i18n::Locale::ZhCn => format!("，已省略 {} 条", self.dropped),
                crate::i18n::Locale::EnUs => format!(", {} omitted", self.dropped),
            });
            self.dropped = 0;
        }
        text
    }
}
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum GridNav {
    Left,
    Right,
    Up,
    Down,
    Home,
    End,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct GridRowSpec {
    pub is_header: bool,
    pub header_index: Option<usize>,
    pub collapsed: bool,
    pub section_count: usize,
    pub empty_slot: bool,
    pub spacer: bool,
    pub category_id: i64,
    pub title: String,
    pub empty: bool,
    pub item_start: usize,
    pub item_count: usize,
    pub y_start: i32,
    pub y_end: i32,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct WaterfallSectionSpec {
    pub category_id: i64,
    pub title: String,
    pub collapsed: bool,
    pub empty: bool,
    pub section_count: usize,
    pub y_start: i32,
    pub y_end: i32,
}

pub const EMPTY_SLOT_HEIGHT_PX: i32 = 44;

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct GridLayout {
    pub rows: Vec<GridRowSpec>,
    pub sections: Vec<WaterfallSectionSpec>,
    pub total_height: i32,
    pub total_items: usize,
    pub has_headers: bool,
    pub tail_category_id: i64,
    item_row_col: Vec<(usize, usize)>,
}

impl GridLayout {
    pub fn build(
        sections: &[(i64, &str, usize)],
        columns: usize,
        row_height: i32,
        header_height: i32,
        show_headers: bool,
        batch_spacer: bool,
    ) -> Self {
        Self::build_folded(
            sections,
            columns,
            row_height,
            header_height,
            show_headers,
            batch_spacer,
            &HashSet::new(),
        )
    }

    pub fn build_folded(
        sections: &[(i64, &str, usize)],
        columns: usize,
        row_height: i32,
        header_height: i32,
        show_headers: bool,
        batch_spacer: bool,
        collapsed: &HashSet<i64>,
    ) -> Self {
        let cols = columns.max(1);
        let row_h = row_height.max(1);
        let header_h = header_height.max(1);
        let mut rows = Vec::new();
        let mut section_specs = Vec::new();
        let mut item_row_col = Vec::new();
        let mut cursor = 0usize;
        let mut y = 0i32;
        let tail_category_id = sections.last().map_or(0, |&(id, _, _)| id);

        for &(category_id, title, count) in sections {
            let section_start = y;
            let header_index = show_headers.then_some(rows.len());
            let is_collapsed = show_headers && collapsed.contains(&category_id);
            if show_headers {
                rows.push(GridRowSpec {
                    is_header: true,
                    header_index,
                    collapsed: is_collapsed,
                    section_count: count,
                    empty_slot: false,
                    spacer: false,
                    category_id,
                    title: title.to_string(),
                    empty: count == 0,
                    item_start: cursor,
                    item_count: 0,
                    y_start: y,
                    y_end: y + header_h,
                });
                y += header_h;
                if is_collapsed {
                    section_specs.push(WaterfallSectionSpec {
                        category_id,
                        title: title.to_string(),
                        collapsed: true,
                        empty: count == 0,
                        section_count: count,
                        y_start: section_start,
                        y_end: y,
                    });
                    continue;
                }
                if count == 0 {
                    rows.push(GridRowSpec {
                        is_header: false,
                        header_index,
                        collapsed: false,
                        section_count: 0,
                        empty_slot: true,
                        spacer: false,
                        category_id,
                        title: String::new(),
                        empty: true,
                        item_start: cursor,
                        item_count: 0,
                        y_start: y,
                        y_end: y + EMPTY_SLOT_HEIGHT_PX,
                    });
                    y += EMPTY_SLOT_HEIGHT_PX;
                }
            }
            let mut remaining = count;
            while remaining > 0 {
                let take = remaining.min(cols);
                let row_idx = rows.len();
                rows.push(GridRowSpec {
                    is_header: false,
                    header_index,
                    collapsed: false,
                    section_count: 0,
                    empty_slot: false,
                    spacer: false,
                    category_id,
                    title: String::new(),
                    empty: false,
                    item_start: cursor,
                    item_count: take,
                    y_start: y,
                    y_end: y + row_h,
                });
                for col in 0..take {
                    item_row_col.push((row_idx, col));
                }
                cursor += take;
                remaining -= take;
                y += row_h;
            }
            if show_headers {
                section_specs.push(WaterfallSectionSpec {
                    category_id,
                    title: title.to_string(),
                    collapsed: false,
                    empty: count == 0,
                    section_count: count,
                    y_start: section_start,
                    y_end: y,
                });
            }
        }
        if batch_spacer && cursor > 0 {
            rows.push(GridRowSpec {
                is_header: false,
                header_index: None,
                collapsed: false,
                section_count: 0,
                empty_slot: false,
                spacer: true,
                category_id: 0,
                title: String::new(),
                empty: false,
                item_start: cursor,
                item_count: 0,
                y_start: y,
                y_end: y + 48,
            });
            y += 48;
        }
        Self {
            rows,
            sections: section_specs,
            total_height: y,
            total_items: cursor,
            has_headers: show_headers && !sections.is_empty(),
            tail_category_id,
            item_row_col,
        }
    }

    pub fn section_y(&self, category_id: i64) -> Option<i32> {
        self.sections
            .iter()
            .find(|section| section.category_id == category_id)
            .map(|section| section.y_start)
    }

    pub fn clamped_scroll_y(&self, scroll_y: f32, viewport_h: f32) -> f32 {
        let min_y = -((self.total_height as f32) - viewport_h.max(0.0)).max(0.0);
        scroll_y.clamp(min_y, 0.0)
    }

    /// Preserves the visual position of a toggled waterfall section header, or pins it to the top
    /// when it was clicked while sticky, then clamps into the new valid scroll range.
    pub fn anchored_scroll_y(
        &self,
        previous: &Self,
        anchor_category_id: i64,
        old_scroll_y: f32,
        viewport_h: f32,
    ) -> f32 {
        let desired = match (
            previous.section_y(anchor_category_id),
            self.section_y(anchor_category_id),
        ) {
            (Some(old_y), Some(new_y)) => {
                if (old_y as f32) + old_scroll_y < 0.0 {
                    -(new_y as f32)
                } else {
                    old_scroll_y + (old_y - new_y) as f32
                }
            }
            _ => old_scroll_y,
        };
        self.clamped_scroll_y(desired, viewport_h)
    }

    pub fn visible_row_range(
        &self,
        scroll_y: f32,
        viewport_h: f32,
        overscan: f32,
    ) -> (usize, usize) {
        if self.rows.is_empty() {
            return (0, 0);
        }
        let top = ((-scroll_y) - overscan.max(0.0)).max(0.0);
        let bottom = ((-scroll_y) + viewport_h.max(1.0) + overscan.max(0.0)).max(top);
        let first = self.rows.partition_point(|r| (r.y_end as f32) <= top);
        let end = self.rows.partition_point(|r| (r.y_start as f32) < bottom);
        (
            first.min(self.rows.len()),
            end.max(first).min(self.rows.len()),
        )
    }

    pub fn visible_item_range(
        &self,
        scroll_y: f32,
        viewport_h: f32,
        overscan: f32,
    ) -> (usize, usize) {
        if self.total_items == 0 || self.rows.is_empty() {
            return (0, 0);
        }
        let top = ((-scroll_y) - overscan.max(0.0)).max(0.0);
        let bottom = ((-scroll_y) + viewport_h.max(1.0) + overscan.max(0.0)).max(top);
        let first_row = self.rows.partition_point(|r| (r.y_end as f32) <= top);
        let mut start = None;
        let mut end = 0usize;
        for row in self.rows.iter().skip(first_row) {
            if (row.y_start as f32) >= bottom {
                break;
            }
            if row.item_count > 0 {
                if start.is_none() {
                    start = Some(row.item_start);
                }
                end = row.item_start + row.item_count;
            }
        }
        match start {
            Some(s) => (s, end),
            None => (0, 0),
        }
    }

    pub fn item_y_bounds(&self, item_idx: usize) -> Option<(i32, i32)> {
        let &(row_idx, _) = self.item_row_col.get(item_idx)?;
        let row = self.rows.get(row_idx)?;
        Some((row.y_start, row.y_end))
    }

    pub fn navigate(&self, current: Option<usize>, dir: GridNav) -> Option<usize> {
        if self.total_items == 0 {
            return None;
        }
        match dir {
            GridNav::Home => Some(0),
            GridNav::End => Some(self.total_items - 1),
            GridNav::Right => Some(current.map_or(0, |i| (i + 1).min(self.total_items - 1))),
            GridNav::Left => Some(current.map_or(self.total_items - 1, |i| i.saturating_sub(1))),
            GridNav::Down => {
                let Some(cur) = current else {
                    return Some(0);
                };
                let &(row_idx, col) = self.item_row_col.get(cur)?;
                for row in self.rows.iter().skip(row_idx + 1) {
                    if row.item_count > 0 {
                        return Some(row.item_start + col.min(row.item_count - 1));
                    }
                }
                Some(cur)
            }
            GridNav::Up => {
                let Some(cur) = current else {
                    return Some(self.total_items - 1);
                };
                let &(row_idx, col) = self.item_row_col.get(cur)?;
                for row in self.rows[..row_idx].iter().rev() {
                    if row.item_count > 0 {
                        return Some(row.item_start + col.min(row.item_count - 1));
                    }
                }
                Some(cur)
            }
        }
    }

    pub fn category_at_y(&self, content_y_pos: f32) -> Option<i64> {
        let index = self
            .rows
            .partition_point(|row| row.y_end as f32 <= content_y_pos);
        self.rows
            .get(index)
            .map(|row| row.category_id)
            .filter(|id| *id > 0)
            .or_else(|| (self.tail_category_id > 0).then_some(self.tail_category_id))
    }
}

/// Classifies dragging one collection (`source`) onto another navigation node (`dest`):
/// `0` = rejected (missing, self-drop, group onto subcategory, or subcategory onto its current group),
/// `1` = same-level reorder (group over group, or subcategory over sibling subcategory),
/// `3` = move subcategory into a different top-level group.
/// (`2` is reserved for dropping an entry item into a group or subcategory, which permits spring-loading.)
pub fn nav_collection_drop_mode(
    collections: &[crate::model::Collection],
    source: i64,
    dest: i64,
) -> i32 {
    if source == dest {
        return 0;
    }
    let Some(src) = collections.iter().find(|c| c.id == source) else {
        return 0;
    };
    let Some(dst) = collections.iter().find(|c| c.id == dest) else {
        return 0;
    };
    if src.parent_id == dst.parent_id {
        1
    } else if src.parent_id.is_some() && dst.parent_id.is_none() && src.parent_id != Some(dst.id) {
        3
    } else {
        0
    }
}

/// Computes the minimal horizontal `content_x` adjustment needed to bring a tab `[tab_x, tab_x + tab_w]`
/// into view without jumping when it is already visible.
pub fn reveal_tab_scroll_x(
    content_x: f32,
    visible_w: f32,
    content_w: f32,
    tab_x: f32,
    tab_w: f32,
) -> f32 {
    if tab_w <= 0.0 || visible_w <= 0.0 {
        return content_x;
    }
    let min_x = (visible_w - content_w).min(0.0);
    if tab_x < -content_x || tab_w >= visible_w {
        (-tab_x).clamp(min_x, 0.0)
    } else if tab_x + tab_w > -content_x + visible_w {
        (visible_w - (tab_x + tab_w)).clamp(min_x, 0.0)
    } else {
        content_x
    }
}

/// Converts a 2D mouse-wheel delta into a horizontal group-bar scroll offset in logical pixels.
/// Prefers explicit horizontal tilt/trackpad deltas when dominant, otherwise maps vertical wheel
/// ticks so wheel-down (`dy < 0`) pans right (`content_x` more negative).
pub fn horizontal_wheel_delta(dx: f32, dy: f32, step_px: f32) -> f32 {
    if !dx.is_finite() || !dy.is_finite() || !step_px.is_finite() {
        return 0.0;
    }
    let primary = if dx.abs() > dy.abs() { dx } else { dy };
    primary * step_px
}

#[cfg(test)]
mod scheduling_tests {
    #[test]
    fn notices_coalesce_replace_and_lose_the_oldest_when_full() {
        use super::NoticeQueue;
        let mut queue = NoticeQueue::default();
        assert_eq!(queue.take(), "");
        queue.push("第一条".into());
        queue.push("第一条".into());
        assert_eq!(queue.take(), "第一条", "repeats do not duplicate");
        for index in 0..10 {
            queue.push(format!("提示{index}"));
        }
        let flushed = queue.take();
        assert!(flushed.starts_with("提示9"), "{flushed}");
        assert!(flushed.contains("另有 7 条"), "{flushed}");
        assert!(flushed.contains("已省略 2 条"), "{flushed}");
        assert_eq!(queue.take(), "", "one flush drains the queue");
    }
    #[test]
    fn hidden_is_stopped_and_motion_has_priority() {
        use super::interaction_interval as interval;
        assert_eq!(interval(false, true, true, false), None);
        assert_eq!(interval(true, true, true, false), Some(8));
        assert_eq!(interval(true, false, true, false), Some(16));
        assert_eq!(interval(true, false, true, true), Some(32));
        assert_eq!(interval(true, false, false, true), None);
    }

    #[test]
    fn folded_sections_leave_only_navigable_items_in_the_index() {
        use super::{GridLayout, GridNav};
        let layout = GridLayout::build_folded(
            &[(1, "A", 3), (2, "B", 5), (3, "C", 1)],
            2,
            90,
            30,
            true,
            false,
            &[2].into(),
        );
        assert_eq!(layout.total_items, 4);
        let folded = layout.rows.iter().find(|row| row.collapsed).unwrap();
        assert_eq!((folded.section_count, folded.item_count), (5, 0));
        assert_eq!(layout.navigate(Some(2), GridNav::Down), Some(3));
        assert_eq!(layout.category_at_y(216.), Some(2));
        assert_eq!(layout.rows[2].header_index, Some(0));
        assert_eq!(folded.header_index, Some(3));
        assert_eq!(layout.rows[5].header_index, Some(4));
        assert_eq!(layout.category_at_y(1000.), Some(3));
    }

    #[test]
    fn waterfall_rows_reference_their_own_heading_except_spacers_and_plain_grids() {
        use super::GridLayout;
        let sections = [(10, "First", 9), (20, "Empty", 0), (30, "Last", 8)];
        for (columns, row_height) in [(1, 30), (1, 48), (4, 92)] {
            let layout = GridLayout::build(&sections, columns, row_height, 30, true, true);
            for (index, row) in layout.rows.iter().enumerate() {
                if row.spacer {
                    assert_eq!(row.header_index, None);
                    continue;
                }
                let header_index = row.header_index.unwrap();
                let header = &layout.rows[header_index];
                assert!(header.is_header && header_index <= index);
                assert_eq!(header.category_id, row.category_id);
                assert_eq!(header_index == index, row.is_header);
            }
            let plain = GridLayout::build(&sections[..1], columns, row_height, 30, false, false);
            assert!(plain.rows.iter().all(|row| row.header_index.is_none()));
        }
    }
    #[test]
    fn waterfall_grid_layout_slices_navigates_and_resolves_visibility() {
        use super::{GridLayout, GridNav};
        let layout = GridLayout::build(
            &[(10, "Tools", 5), (20, "Empty", 0), (30, "Games", 3)],
            3,
            90,
            30,
            true,
            false,
        );
        assert_eq!(layout.total_items, 8);
        assert!(layout.has_headers);
        assert_eq!(layout.tail_category_id, 30);
        // Header(10) + 2 rows(3+2) + Header(20, empty) + EmptySlot(20) + Header(30) + 1 row(3) = 7 rows.
        assert_eq!(layout.rows.len(), 7);
        assert!(layout.rows[0].is_header && layout.rows[0].category_id == 10);
        assert_eq!(
            (layout.rows[1].item_start, layout.rows[1].item_count),
            (0, 3)
        );
        assert_eq!(
            (layout.rows[2].item_start, layout.rows[2].item_count),
            (3, 2)
        );
        assert!(
            layout.rows[3].is_header && layout.rows[3].empty && layout.rows[3].category_id == 20
        );
        assert!(layout.rows[4].empty_slot && layout.rows[4].category_id == 20);
        assert!(
            layout.rows[5].is_header && !layout.rows[5].empty && layout.rows[5].category_id == 30
        );
        assert_eq!(
            (layout.rows[6].item_start, layout.rows[6].item_count),
            (5, 3)
        );

        // Down from col 2 on row 1 (item 2) clamps to col 1 on ragged row 2 (item 4).
        assert_eq!(layout.navigate(Some(2), GridNav::Down), Some(4));
        // Down from item 4 skips empty section header(20), empty slot(20) and header(30) to col 1 on Games (item 6).
        assert_eq!(layout.navigate(Some(4), GridNav::Down), Some(6));
        // Up from item 7 (Games col 2) skips headers & empty slot back to ragged Tools col 1 (item 4).
        assert_eq!(layout.navigate(Some(7), GridNav::Up), Some(4));
        assert_eq!(layout.navigate(None, GridNav::Home), Some(0));
        assert_eq!(layout.navigate(None, GridNav::End), Some(7));

        // Visible item range at scroll 0, viewport 150px (covers header 0..30 + row1 30..120 + row2 120..210).
        assert_eq!(layout.visible_item_range(0.0, 150.0, 0.0), (0, 5));
        // Scrolled down past Tools & empty slot into Games (header 284..314, row 314..404).
        assert_eq!(layout.visible_item_range(-284.0, 200.0, 0.0), (5, 8));
        // Category hit-testing by content Y.
        assert_eq!(layout.category_at_y(15.0), Some(10));
        assert_eq!(layout.category_at_y(225.0), Some(20));
        assert_eq!(layout.category_at_y(260.0), Some(20));
        assert_eq!(layout.category_at_y(320.0), Some(30));
    }

    #[test]
    fn waterfall_collapse_clamps_and_anchors_scroll_and_slices_visible_rows() {
        use super::GridLayout;
        let mut collapsed = std::collections::HashSet::new();
        let sections = [
            (1, "Cat 1", 8),
            (2, "Cat 2", 8),
            (3, "Cat 3", 8),
            (4, "Cat 4", 8),
        ];
        // 4 cols, row_h=92, header_h=30 => each expanded section is 30 + 2*92 = 214px; total = 856px.
        let expanded = GridLayout::build_folded(&sections, 4, 92, 30, true, false, &collapsed);
        assert_eq!(expanded.total_height, 856);
        assert_eq!(expanded.sections.len(), 4);
        assert_eq!(expanded.section_y(4), Some(642));

        // Scrolled near bottom (viewport=400, scroll=-456); collapsing Cat 4 shrinks total to 672px.
        collapsed.insert(4);
        let folded_bottom = GridLayout::build_folded(&sections, 4, 92, 30, true, false, &collapsed);
        assert_eq!(folded_bottom.total_height, 672);
        let anchored = folded_bottom.anchored_scroll_y(&expanded, 4, -456.0, 400.0);
        assert_eq!(anchored, -272.0);

        // Collapsing while a section header was sticky (scrolled partway into Cat 3 at scroll=-520)
        // brings Cat 3's header cleanly to the top instead of leaving it off-screen above.
        collapsed.insert(3);
        let folded_sticky = GridLayout::build_folded(&sections, 4, 92, 30, true, false, &collapsed);
        assert_eq!(folded_sticky.total_height, 488);
        let sticky_anchored = folded_sticky.anchored_scroll_y(&expanded, 3, -520.0, 400.0);
        assert_eq!(sticky_anchored, -88.0);

        // Collapsing further until total_height (304px) < viewport (400px) always clamps back to 0.
        collapsed.insert(2);
        let shorter = GridLayout::build_folded(&sections, 4, 92, 30, true, false, &collapsed);
        assert_eq!(shorter.total_height, 304);
        assert_eq!(shorter.clamped_scroll_y(-456.0, 400.0), 0.0);
        assert_eq!(shorter.anchored_scroll_y(&expanded, 2, -456.0, 400.0), 0.0);

        // Row windowing slices exact intersecting rows with overscan.
        let (start, end) = expanded.visible_row_range(-214.0, 214.0, 0.0);
        assert_eq!((start, end), (3, 6));
    }

    #[test]
    fn nav_drop_mode_and_tab_scroll_avoid_spurious_jumps() {
        use super::{nav_collection_drop_mode, reveal_tab_scroll_x};
        use crate::model::Collection;

        let cols = vec![
            Collection {
                id: 1,
                parent_id: None,
                name: "G1".into(),
                position: 0,
            },
            Collection {
                id: 2,
                parent_id: None,
                name: "G2".into(),
                position: 1,
            },
            Collection {
                id: 10,
                parent_id: Some(1),
                name: "C1".into(),
                position: 0,
            },
            Collection {
                id: 11,
                parent_id: Some(1),
                name: "C2".into(),
                position: 1,
            },
            Collection {
                id: 20,
                parent_id: Some(2),
                name: "C3".into(),
                position: 0,
            },
        ];

        // Self-drop is always rejected.
        assert_eq!(nav_collection_drop_mode(&cols, 1, 1), 0);
        assert_eq!(nav_collection_drop_mode(&cols, 10, 10), 0);
        // Same-level reorder returns 1 (never spring-loads).
        assert_eq!(nav_collection_drop_mode(&cols, 1, 2), 1);
        assert_eq!(nav_collection_drop_mode(&cols, 10, 11), 1);
        // Subcategory onto a different group returns 3; onto its current group is rejected.
        assert_eq!(nav_collection_drop_mode(&cols, 10, 2), 3);
        assert_eq!(nav_collection_drop_mode(&cols, 10, 1), 0);
        // Group onto subcategory or subcategory across parents is rejected.
        assert_eq!(nav_collection_drop_mode(&cols, 1, 10), 0);
        assert_eq!(nav_collection_drop_mode(&cols, 10, 20), 0);

        // Tab already fully visible inside [100, 400] (content_x = -100, visible_w = 300) must not jump.
        assert_eq!(
            reveal_tab_scroll_x(-100.0, 300.0, 600.0, 160.0, 70.0),
            -100.0
        );
        // Tab clipped on left scrolls minimally so left edge aligns.
        assert_eq!(reveal_tab_scroll_x(-100.0, 300.0, 600.0, 60.0, 70.0), -60.0);
        // Tab clipped on right scrolls minimally so right edge aligns.
        assert_eq!(
            reveal_tab_scroll_x(-100.0, 300.0, 600.0, 380.0, 70.0),
            -150.0
        );
        // Non-overflowing bar never scrolls.
        assert_eq!(reveal_tab_scroll_x(0.0, 300.0, 240.0, 120.0, 60.0), 0.0);

        // Horizontal wheel helper prefers dominant horizontal axis and maps vertical wheel-down to negative (pan right).
        assert_eq!(super::horizontal_wheel_delta(0.0, -1.0, 48.0), -48.0);
        assert_eq!(super::horizontal_wheel_delta(0.0, 1.0, 48.0), 48.0);
        assert_eq!(super::horizontal_wheel_delta(-2.0, 0.5, 48.0), -96.0);
        assert_eq!(super::horizontal_wheel_delta(f32::NAN, 1.0, 48.0), 0.0);
    }
}
