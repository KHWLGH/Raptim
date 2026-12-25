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
mod tests;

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
mod scheduling_tests;
