use crate::windowing::Rect;
pub const CORNER_TIP_PX: i32 = 12;
pub const DRAG_THRESHOLD_DIP: f32 = 6.0;
const SIDE_HOTZONE_MIN_DIP: f32 = 4.0;
const CORNER_HOTZONE_MIN_DIP: f32 = 14.0;

#[derive(Clone, Debug, PartialEq)]
pub struct DockAnchor {
    pub edge: Edge,
    pub visible: Rect,
    pub work: Rect,
    pub os_scale: f32,
    pub monitor: String,
}

fn normalized_scale(os_scale: f32) -> f32 {
    if os_scale.is_finite() && os_scale > 0. {
        os_scale
    } else {
        1.0
    }
}

impl DockAnchor {
    pub fn new(edge: Edge, rect: Rect, work: Rect, os_scale: f32, monitor: String) -> Self {
        Self {
            edge,
            visible: align_to_edge(edge, rect, work),
            work,
            os_scale: normalized_scale(os_scale),
            monitor,
        }
    }

    pub fn realigned(&self, work: Rect, os_scale: f32, monitor: Option<String>) -> Self {
        Self {
            edge: self.edge,
            visible: align_to_edge(self.edge, self.visible, work),
            work,
            os_scale: normalized_scale(os_scale),
            monitor: monitor
                .filter(|name| !name.is_empty())
                .unwrap_or_else(|| self.monitor.clone()),
        }
    }

    pub fn with_visible(
        &self,
        visible: Rect,
        work: Rect,
        os_scale: f32,
        monitor: Option<String>,
    ) -> Self {
        Self {
            edge: self.edge,
            visible: align_to_edge(self.edge, visible, work),
            work,
            os_scale: normalized_scale(os_scale),
            monitor: monitor
                .filter(|name| !name.is_empty())
                .unwrap_or_else(|| self.monitor.clone()),
        }
    }

    pub fn overhang(&self) -> i32 {
        overhang_px(self.os_scale)
    }

    pub fn hwnd_rect(&self, overhang: i32) -> Rect {
        docked_hwnd_rect(self.edge, self.visible, overhang)
    }

    pub fn hidden_position(&self, strip: i32, overhang: i32) -> (i32, i32) {
        hidden_hwnd_position(self.edge, self.visible, strip, overhang)
    }

    pub fn reveal_hotzone(&self, strip: i32) -> Rect {
        reveal_hotzone(self.edge, self.visible, self.work, strip, self.os_scale)
    }

    pub fn approach_zone(&self, strip: i32, margin: i32) -> Rect {
        approach_band(
            self.edge,
            self.work,
            hotzone_thickness_px(self.edge, strip, self.os_scale),
            margin,
        )
    }
}

pub fn drag_threshold_px(os_scale: f32) -> i32 {
    (DRAG_THRESHOLD_DIP * normalized_scale(os_scale))
        .round()
        .max(4.0) as i32
}

pub fn exceeded_drag_threshold(origin: (i32, i32), current: (i32, i32), threshold_px: i32) -> bool {
    let dx = (current.0 - origin.0).abs();
    let dy = (current.1 - origin.1).abs();
    dx.max(dy) >= threshold_px.max(1)
}
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[repr(u8)]
pub enum Edge {
    Left = 0,
    Right = 1,
    Top = 2,
    TopLeft = 3,
    TopRight = 4,
    BottomLeft = 5,
    BottomRight = 6,
}

impl Edge {
    pub fn from_id(id: u8) -> Option<Self> {
        match id {
            0 => Some(Self::Left),
            1 => Some(Self::Right),
            2 => Some(Self::Top),
            3 => Some(Self::TopLeft),
            4 => Some(Self::TopRight),
            5 => Some(Self::BottomLeft),
            6 => Some(Self::BottomRight),
            _ => None,
        }
    }

    fn axes(self) -> (i32, i32) {
        match self {
            Self::Left => (-1, 0),
            Self::Right => (1, 0),
            Self::Top => (0, -1),
            Self::TopLeft => (-1, -1),
            Self::TopRight => (1, -1),
            Self::BottomLeft => (-1, 1),
            Self::BottomRight => (1, 1),
        }
    }

    pub fn pad_axes(self, pad: u32) -> (u32, u32) {
        let (horizontal, vertical) = self.axes();
        (
            horizontal.unsigned_abs() * pad,
            vertical.unsigned_abs() * pad,
        )
    }

    pub fn is_corner(self) -> bool {
        let (horizontal, vertical) = self.axes();
        horizontal != 0 && vertical != 0
    }
}

pub fn dock(rect: Rect, work: Rect, threshold: i32) -> Option<(Edge, Rect)> {
    let left = rect.x - work.x;
    let right = work.x + work.width - rect.x - rect.width;
    let top = rect.y - work.y;
    let bottom = work.y + work.height - rect.y - rect.height;
    let side = (left.min(right) <= threshold).then_some(left <= right);
    // Require meaningful vertical slack and bounded overshoot so a tall side-docked window or a
    // casually placed window overhanging the taskbar is not hijacked into a bottom/top corner.
    let corner_clearance = (threshold.max(0) * 4).max(48);
    let allow_corner = rect.height + corner_clearance <= work.height;
    let overshoot = if threshold > 0 {
        (threshold * 2).max(24)
    } else {
        0
    };
    let near_top = top >= -overshoot && top <= threshold;
    let near_bottom = bottom >= -overshoot && bottom <= threshold;
    let vertical = if allow_corner {
        match (near_top, near_bottom) {
            (true, false) => Some(true),
            (false, true) => Some(false),
            (true, true) => Some(top <= bottom),
            (false, false) => None,
        }
    } else {
        None
    };
    let edge = match (side, vertical) {
        (Some(true), Some(true)) => Edge::TopLeft,
        (Some(false), Some(true)) => Edge::TopRight,
        (Some(true), Some(false)) => Edge::BottomLeft,
        (Some(false), Some(false)) => Edge::BottomRight,
        (Some(true), None) => Edge::Left,
        (Some(false), None) => Edge::Right,
        (None, _) if top <= threshold => Edge::Top,
        _ => return None,
    };
    Some((edge, align_to_edge(edge, rect, work)))
}

/// Resolves docking when the user releases a title-bar drag. Honors explicit corner pushes where
/// the pointer itself lands in a work-area corner (including the taskbar strip directly beneath a
/// bottom corner), while preserving `dock()`'s guard against accidental corner capture on side drags.
pub fn dock_at_drag_end(
    rect: Rect,
    work: Rect,
    cursor: (i32, i32),
    threshold: i32,
) -> Option<(Edge, Rect)> {
    let corner_clearance = (threshold.max(0) * 4).max(48);
    if rect.height + corner_clearance <= work.height {
        let corner_zone = (threshold.max(1) * 2).max(24);
        let work_right = work.x + work.width - 1;
        let work_bottom = work.y + work.height - 1;
        let cursor_left = cursor.0 >= work.x - corner_zone && cursor.0 <= work.x + corner_zone;
        let cursor_right =
            cursor.0 >= work_right - corner_zone && cursor.0 <= work_right + corner_zone;
        let cursor_top = cursor.1 >= work.y - corner_zone && cursor.1 <= work.y + corner_zone;
        let cursor_bottom = cursor.1 >= work_bottom - corner_zone && cursor.1 <= work_bottom + 96;
        let corner = match (cursor_left, cursor_right, cursor_top, cursor_bottom) {
            (true, _, true, _) => Some(Edge::TopLeft),
            (_, true, true, _) => Some(Edge::TopRight),
            (true, _, _, true) => Some(Edge::BottomLeft),
            (_, true, _, true) => Some(Edge::BottomRight),
            _ => None,
        };
        if let Some(edge) = corner {
            return Some((edge, align_to_edge(edge, rect, work)));
        }
    }
    dock(rect, work, threshold)
}

fn place_at_edge(edge: Edge, mut rect: Rect, work: Rect) -> Rect {
    let right = work.x + (work.width - rect.width).max(0);
    let bottom = work.y + (work.height - rect.height).max(0);
    let (horizontal, vertical) = edge.axes();
    rect.x = match horizontal {
        -1 => work.x,
        1 => right,
        _ => rect.x.clamp(work.x, right),
    };
    rect.y = match vertical {
        -1 => work.y,
        1 => bottom,
        _ => rect.y.clamp(work.y, bottom),
    };
    rect
}

pub fn align_to_edge(edge: Edge, mut rect: Rect, work: Rect) -> Rect {
    rect.width = rect.width.min(work.width.max(1));
    rect.height = rect.height.min(work.height.max(1));
    place_at_edge(edge, rect, work)
}
const DOCK_OVERHANG_DIP: f32 = 10.0;

pub fn overhang_px(scale: f32) -> i32 {
    (DOCK_OVERHANG_DIP * scale.max(1.0)).round() as i32
}

/// Extends the native window past the docked screen edge so its compositor-rounded
/// corners on that edge stay off-screen throughout both rest and sliding.
pub fn docked_hwnd_rect(edge: Edge, visible: Rect, overhang: i32) -> Rect {
    let pad = overhang.max(0);
    let (horizontal, vertical) = edge.axes();
    Rect {
        x: visible.x + horizontal.min(0) * pad,
        y: visible.y + vertical.min(0) * pad,
        width: visible.width + horizontal.abs() * pad,
        height: visible.height + vertical.abs() * pad,
    }
}

pub fn visible_rect_from_hwnd(edge: Edge, hwnd: Rect, overhang: i32) -> Rect {
    let pad = overhang.max(0);
    let (horizontal, vertical) = edge.axes();
    Rect {
        x: hwnd.x - horizontal.min(0) * pad,
        y: hwnd.y - vertical.min(0) * pad,
        width: (hwnd.width - horizontal.abs() * pad).max(1),
        height: (hwnd.height - vertical.abs() * pad).max(1),
    }
}

pub fn hidden_hwnd_position(edge: Edge, visible: Rect, strip: i32, overhang: i32) -> (i32, i32) {
    let hwnd = docked_hwnd_rect(edge, visible, overhang);
    let (horizontal, vertical) = edge.axes();
    (
        hwnd.x + horizontal * (visible.width - strip),
        hwnd.y + vertical * (visible.height - strip),
    )
}
pub fn contains(r: Rect, p: (i32, i32)) -> bool {
    p.0 >= r.x && p.0 < r.x + r.width && p.1 >= r.y && p.1 < r.y + r.height
}

pub const RESIZE_LEFT: u8 = 1 << 0;
pub const RESIZE_RIGHT: u8 = 1 << 1;
pub const RESIZE_TOP: u8 = 1 << 2;
pub const RESIZE_BOTTOM: u8 = 1 << 3;
pub const RESIZE_ALL: u8 = RESIZE_LEFT | RESIZE_RIGHT | RESIZE_TOP | RESIZE_BOTTOM;

pub const RESIZE_BORDER_DIP: f32 = 5.0;
pub const RESIZE_TOP_BORDER_DIP: f32 = 5.0;
pub const RESIZE_CORNER_DIP: f32 = 16.0;
pub const EDGE_NEAR_MARGIN_DIP: f32 = 16.0;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ResizeHit {
    Client,
    Left,
    Right,
    Top,
    Bottom,
    TopLeft,
    TopRight,
    BottomLeft,
    BottomRight,
}

pub fn allowed_resize_edges(dock: Option<Edge>, hidden: bool, moving: bool) -> u8 {
    if hidden || moving {
        return 0;
    }
    match dock {
        None => RESIZE_ALL,
        Some(Edge::Left) => RESIZE_RIGHT | RESIZE_TOP | RESIZE_BOTTOM,
        Some(Edge::Right) => RESIZE_LEFT | RESIZE_TOP | RESIZE_BOTTOM,
        Some(Edge::Top) => RESIZE_LEFT | RESIZE_RIGHT | RESIZE_BOTTOM,
        Some(Edge::TopLeft) => RESIZE_RIGHT | RESIZE_BOTTOM,
        Some(Edge::TopRight) => RESIZE_LEFT | RESIZE_BOTTOM,
        Some(Edge::BottomLeft) => RESIZE_RIGHT | RESIZE_TOP,
        Some(Edge::BottomRight) => RESIZE_LEFT | RESIZE_TOP,
    }
}

pub fn resize_border_px(os_scale: f32) -> i32 {
    (RESIZE_BORDER_DIP * os_scale.max(1.0)).round().max(5.0) as i32
}

pub fn resize_top_border_px(os_scale: f32) -> i32 {
    (RESIZE_TOP_BORDER_DIP * os_scale.max(1.0)).round().max(5.0) as i32
}

pub fn resize_corner_px(os_scale: f32) -> i32 {
    (RESIZE_CORNER_DIP * os_scale.max(1.0)).round().max(16.0) as i32
}

pub fn edge_near_margin_px(os_scale: f32) -> i32 {
    (EDGE_NEAR_MARGIN_DIP * os_scale.max(1.0)).round().max(16.0) as i32
}

/// Hit-tests native resize edges using an L-shaped corner region so edges and corners are
/// easy to grab without encroaching on interior controls beyond `border_px`.
pub fn resize_hit_test(
    rect: Rect,
    point: (i32, i32),
    border_px: i32,
    top_border_px: i32,
    corner_px: i32,
    allowed_mask: u8,
) -> ResizeHit {
    if allowed_mask == 0 || !contains(rect, point) {
        return ResizeHit::Client;
    }
    let border = border_px.max(1);
    let top_border = top_border_px.max(1);
    let corner = corner_px.max(border).max(top_border);
    let dl = point.0 - rect.x;
    let dr = rect.x + rect.width - 1 - point.0;
    let dt = point.1 - rect.y;
    let db = rect.y + rect.height - 1 - point.1;

    let allow_l = allowed_mask & RESIZE_LEFT != 0;
    let allow_r = allowed_mask & RESIZE_RIGHT != 0;
    let allow_t = allowed_mask & RESIZE_TOP != 0;
    let allow_b = allowed_mask & RESIZE_BOTTOM != 0;

    let on_l = allow_l && dl < border;
    let on_r = allow_r && dr < border;
    let on_t = allow_t && dt < top_border;
    let on_b = allow_b && db < border;
    if !(on_l || on_r || on_t || on_b) {
        return ResizeHit::Client;
    }

    let near_l = allow_l && dl < corner;
    let near_r = allow_r && dr < corner;
    let near_t = allow_t && dt < corner;
    let near_b = allow_b && db < corner;
    let horz = match (near_l, near_r) {
        (true, true) => Some(if dl <= dr { -1 } else { 1 }),
        (true, false) => Some(-1),
        (false, true) => Some(1),
        (false, false) => None,
    };
    let vert = match (near_t, near_b) {
        (true, true) => Some(if dt <= db { -1 } else { 1 }),
        (true, false) => Some(-1),
        (false, true) => Some(1),
        (false, false) => None,
    };
    match (horz, vert) {
        (Some(-1), Some(-1)) => ResizeHit::TopLeft,
        (Some(1), Some(-1)) => ResizeHit::TopRight,
        (Some(-1), Some(1)) => ResizeHit::BottomLeft,
        (Some(1), Some(1)) => ResizeHit::BottomRight,
        (Some(-1), None) => ResizeHit::Left,
        (Some(1), None) => ResizeHit::Right,
        (None, Some(-1)) => ResizeHit::Top,
        (None, Some(1)) => ResizeHit::Bottom,
        _ => ResizeHit::Client,
    }
}

/// Returns true when `point` sits just outside an expanded docked window's free edges
/// (within `margin_px`), giving the pointer room to aim at resize handles without
/// triggering an immediate auto-collapse.
pub fn near_expanded_edge(rect: Rect, edge: Edge, point: (i32, i32), margin_px: i32) -> bool {
    if contains(rect, point) {
        return false;
    }
    let m = margin_px.max(0);
    let (horizontal, vertical) = edge.axes();
    let left_pad = if horizontal == -1 { 0 } else { m };
    let right_pad = if horizontal == 1 { 0 } else { m };
    let top_pad = if vertical == -1 { 0 } else { m };
    let bottom_pad = if vertical == 1 { 0 } else { m };
    let expanded = Rect {
        x: rect.x - left_pad,
        y: rect.y - top_pad,
        width: rect.width + left_pad + right_pad,
        height: rect.height + top_pad + bottom_pad,
    };
    contains(expanded, point)
}

pub fn effective_collapse_delay_ms(base_delay_ms: u32, near_edge: bool) -> u64 {
    let base = u64::from(base_delay_ms);
    if near_edge { base.max(250) + 450 } else { base }
}

pub fn should_reveal_edge(
    hover_reveal_enabled: bool,
    in_trigger_zone: bool,
    mouse_button_down: bool,
    drag_hover: bool,
    elapsed_ms: u64,
    delay_ms: u32,
) -> bool {
    hover_reveal_enabled
        && in_trigger_zone
        && (!mouse_button_down || drag_hover)
        && elapsed_ms >= u64::from(delay_ms)
}

/// Returns whether the high-rate interaction timer needs to poll for edge state transitions.
/// A collapsed docked window with hover reveal disabled waits passively for manual summon.
pub fn needs_edge_watch(docked: bool, edge_hidden: bool, hover_reveal_enabled: bool) -> bool {
    docked && (!edge_hidden || hover_reveal_enabled)
}

/// Clip only pixels that would actually be visible outside the chosen work area.
/// Off-desktop pixels need no HRGN, so DWM can keep anti-aliased corners while sliding.
pub fn needs_work_clip(window: Rect, work: Rect, monitors: impl IntoIterator<Item = Rect>) -> bool {
    monitors.into_iter().any(|monitor| {
        let left = window.x.max(monitor.x);
        let top = window.y.max(monitor.y);
        let right = (window.x + window.width).min(monitor.x + monitor.width);
        let bottom = (window.y + window.height).min(monitor.y + monitor.height);
        left < right
            && top < bottom
            && (left < work.x
                || top < work.y
                || right > work.x + work.width
                || bottom > work.y + work.height)
    })
}

pub fn reveal_band(edge: Edge, rect: Rect, width: i32) -> Rect {
    let size = if edge.is_corner() {
        width.max(CORNER_TIP_PX)
    } else {
        width.max(1)
    };
    let (horizontal, vertical) = edge.axes();
    let band = Rect {
        width: if horizontal == 0 {
            rect.width
        } else {
            size.min(rect.width)
        },
        height: if vertical == 0 {
            rect.height
        } else {
            size.min(rect.height)
        },
        ..rect
    };
    place_at_edge(edge, band, rect)
}

/// Minimum physical trigger thickness decoupled from the visible edge strip width, scaled by OS DPI
/// so 0 px (hidden strip) and 1 px strips remain effortless to trigger at 100%–200% display scaling.
pub fn hotzone_thickness_px(edge: Edge, strip: i32, os_scale: f32) -> i32 {
    let scale = normalized_scale(os_scale);
    let min_px = if edge.is_corner() {
        (CORNER_HOTZONE_MIN_DIP * scale)
            .round()
            .max(CORNER_TIP_PX as f32) as i32
    } else {
        (SIDE_HOTZONE_MIN_DIP * scale).round().max(4.0) as i32
    };
    strip.max(min_px)
}

/// Hover trigger zone strictly aligned inside `work` on the docked monitor, independent of the
/// visual strip thickness (`0..=12` px).
pub fn reveal_hotzone(edge: Edge, visible: Rect, work: Rect, strip: i32, os_scale: f32) -> Rect {
    let aligned = align_to_edge(edge, visible, work);
    let size = hotzone_thickness_px(edge, strip, os_scale);
    let (horizontal, vertical) = edge.axes();
    let band = Rect {
        width: if horizontal == 0 {
            aligned.width
        } else {
            size.min(aligned.width)
        },
        height: if vertical == 0 {
            aligned.height
        } else {
            size.min(aligned.height)
        },
        ..aligned
    };
    place_at_edge(edge, band, aligned)
}

/// The reveal band grown by `margin` and stretched across the whole work area. A collapsed
/// launcher polls at half rate while the pointer is outside this, so it has to span the edge and
/// not just the window: someone sliding along the screen edge from outside the window's reach
/// must be back on the fine rate before the reveal dwell can elapse.
pub fn approach_band(edge: Edge, work: Rect, width: i32, margin: i32) -> Rect {
    reveal_band(edge, work, width + margin)
}

#[derive(Clone, Copy, Debug)]
pub struct Motion {
    pub from: f32,
    pub to: f32,
    pub started: std::time::Instant,
    pub velocity: f32,
    omega: f32,
}

/// A focus transition cannot outlive the setting or an application interaction.
#[derive(Default)]
pub struct FocusHide {
    lost_at: Option<std::time::Instant>,
}
impl FocusHide {
    pub fn reset(&mut self) {
        self.lost_at = None;
    }
    pub fn opacity(
        &mut self,
        enabled: bool,
        focused: bool,
        animations: bool,
        now: std::time::Instant,
    ) -> f32 {
        if !enabled || focused {
            self.reset();
            return 1.;
        }
        let start = *self.lost_at.get_or_insert(now);
        let elapsed = now.saturating_duration_since(start).as_secs_f32();
        if elapsed < 0.1 {
            1.
        } else if animations {
            let u = ((elapsed - 0.1) / 0.13).clamp(0., 1.);
            (1. - u) * (1. - u)
        } else {
            0.
        }
    }
}

/// Keeps an explicitly summoned (hotkey / tray / secondary instance / startup)
/// docked window expanded while the pointer starts outside it, instead of
/// immediately auto-collapsing after `edge_collapse_delay_ms`.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum EdgeHold {
    #[default]
    Idle,
    /// Summoned explicitly; waiting for focus confirmation or a post-settle grace timeout.
    Pending(std::time::Instant),
    /// Focus was confirmed after summon; holds until focus is lost or the pointer enters.
    Focused,
}

impl EdgeHold {
    /// Post-settle grace window when OS foreground activation is delayed or blocked (e.g. UIPI).
    const PENDING_GRACE: std::time::Duration = std::time::Duration::from_millis(1500);

    pub fn arm(&mut self, now: std::time::Instant, focused: bool) {
        *self = if focused {
            Self::Focused
        } else {
            Self::Pending(now)
        };
    }

    pub fn clear(&mut self) {
        *self = Self::Idle;
    }

    pub fn is_active(self) -> bool {
        !matches!(self, Self::Idle)
    }

    /// Keeps a pending grace timer from aging out while auto-hide is paused.
    pub fn refresh_pending(&mut self, now: std::time::Instant) {
        if matches!(self, Self::Pending(_)) {
            *self = Self::Pending(now);
        }
    }

    /// Advances the hold state for one expanded docked tick.
    /// Returns `true` when auto-collapse should be suppressed for this tick.
    pub fn hold(
        &mut self,
        pointer_inside: bool,
        moving: bool,
        focused: bool,
        now: std::time::Instant,
    ) -> bool {
        match *self {
            Self::Idle => false,
            Self::Pending(since) => {
                if focused {
                    if !moving && pointer_inside {
                        *self = Self::Idle;
                        false
                    } else {
                        *self = Self::Focused;
                        true
                    }
                } else if moving {
                    *self = Self::Pending(now);
                    true
                } else if pointer_inside
                    || now.saturating_duration_since(since) >= Self::PENDING_GRACE
                {
                    *self = Self::Idle;
                    false
                } else {
                    true
                }
            }
            Self::Focused => {
                if !focused || (!moving && pointer_inside) {
                    *self = Self::Idle;
                    false
                } else {
                    true
                }
            }
        }
    }
}

/// Visual frame state for a docked window so resting collapsed strips never cast
/// a DWM drop shadow onto the desktop edge, while keeping rounded corners intact
/// throughout both sliding and expanded rest.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum CollapsedAppearance {
    /// Expanded, sliding, or undocked: DWM rounded corners and shadow enabled, uncloaked.
    #[default]
    Normal,
    /// Collapsed at rest with a visible edge strip (`strip > 0`): uncloaked, with DWM
    /// non-client rendering/shadow disabled so only the thin strip appears.
    StripOnly,
    /// Collapsed at rest with zero visible strip (`strip == 0`): cloaked in DWM so
    /// neither window pixels nor shadow appear on the screen edge.
    Cloaked,
}

pub fn collapsed_appearance(
    docked: bool,
    edge_hidden: bool,
    progress: f32,
    moving: bool,
    strip: i32,
) -> CollapsedAppearance {
    if !docked {
        return CollapsedAppearance::Normal;
    }
    if strip <= 0 {
        return if edge_hidden && !moving {
            CollapsedAppearance::Cloaked
        } else {
            CollapsedAppearance::Normal
        };
    }
    // StripOnly drops DWM rounded corners and drop shadow in the tail band of motion so
    // resting strip appearance engages while gliding rather than popping once settled.
    let strip_only = if moving {
        if edge_hidden {
            progress >= 0.82
        } else {
            progress > 0.85
        }
    } else {
        edge_hidden
    };
    if strip_only {
        CollapsedAppearance::StripOnly
    } else {
        CollapsedAppearance::Normal
    }
}

impl Motion {
    pub fn new(
        from: f32,
        velocity: f32,
        hidden: bool,
        now: std::time::Instant,
        animated: bool,
    ) -> Self {
        Self {
            from,
            velocity,
            to: if hidden { 1. } else { 0. },
            started: now,
            omega: if animated {
                if hidden { 30. } else { 32. }
            } else {
                0.
            },
        }
    }
    /// Analytic critically damped motion: independent of frame rate and carrying
    /// velocity through a reversal. No bounce, initial speed jump or linear tail.
    pub fn sample(self, now: std::time::Instant) -> (f32, f32, bool) {
        let t = now.saturating_duration_since(self.started).as_secs_f32();
        if self.omega == 0. || t >= 0.55 {
            return (self.to, 0., true);
        }
        if t == 0. && (self.from - self.to).abs() >= 0.0018 {
            return (self.from, self.velocity, false);
        }
        let displacement = self.from - self.to;
        let b = self.velocity + self.omega * displacement;
        let decay = (-self.omega * t).exp();
        let position = self.to + (displacement + b * t) * decay;
        let velocity = (self.velocity - self.omega * b * t) * decay;
        if (position - self.to).abs() < 0.0018 && velocity.abs() < 0.06 {
            return (self.to, 0., true);
        }
        // A reversal near a physical edge may still carry outward momentum.
        // Keep the real window inside its travel limits without overshoot.
        (
            position.clamp(0., 1.),
            if !(0. ..=1.).contains(&position) {
                0.
            } else {
                velocity
            },
            false,
        )
    }
    pub fn value(self, now: std::time::Instant) -> (f32, bool) {
        let (position, _, done) = self.sample(now);
        (position, done)
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    use std::time::{Duration, Instant};

    #[test]
    fn corners_snap_slide_and_reveal_only_on_the_docked_monitor() {
        let work = Rect {
            x: -1600,
            y: 40,
            width: 1600,
            height: 860,
        };
        for (edge, position, free) in [
            (Edge::TopLeft, (-1600, 40), RESIZE_RIGHT | RESIZE_BOTTOM),
            (Edge::TopRight, (-360, 40), RESIZE_LEFT | RESIZE_BOTTOM),
            (Edge::BottomLeft, (-1600, 400), RESIZE_RIGHT | RESIZE_TOP),
            (Edge::BottomRight, (-360, 400), RESIZE_LEFT | RESIZE_TOP),
        ] {
            let (horizontal, vertical) = edge.axes();
            let near = Rect {
                x: position.0 - horizontal * 10,
                y: position.1 - vertical * 10,
                width: 360,
                height: 500,
            };
            let (snapped, rect) = dock(near, work, 14).unwrap();
            assert_eq!(snapped, edge);
            assert_eq!((rect.x, rect.y), position);
            assert_eq!(Edge::from_id(edge as u8), Some(edge));
            assert_eq!(allowed_resize_edges(Some(edge), false, false), free);
            let native = docked_hwnd_rect(edge, rect, 15);
            assert_eq!(visible_rect_from_hwnd(edge, native, 15), rect);
            for strip in [0, 1, 12] {
                let (left, top) = hidden_hwnd_position(edge, rect, strip, 15);
                let visible_width =
                    (left + native.width).min(work.x + work.width) - left.max(work.x);
                let visible_height =
                    (top + native.height).min(work.y + work.height) - top.max(work.y);
                assert_eq!((visible_width, visible_height), (strip, strip));
                let band = reveal_band(edge, rect, strip);
                let tip = (
                    if horizontal < 0 { work.x } else { -1 },
                    if vertical < 0 { work.y } else { 899 },
                );
                assert!(contains(band, tip));
                assert!(!contains(band, (tip.0 + horizontal, tip.1)));
                assert!(!contains(band, (tip.0, rect.y + rect.height / 2)));
                assert!(contains(approach_band(edge, work, strip, 96), tip));
            }
        }
        assert_eq!(Edge::from_id(7), None);
        let bottom = Rect {
            x: -800,
            y: 400,
            width: 360,
            height: 500,
        };
        assert!(dock(bottom, work, 14).is_none());
        assert_eq!(
            dock(
                Rect {
                    x: -1600,
                    y: 100,
                    ..bottom
                },
                work,
                14
            )
            .unwrap()
            .0,
            Edge::Left
        );
        assert_eq!(
            dock(Rect { y: 40, ..bottom }, work, 14).unwrap().0,
            Edge::Top
        );
    }

    #[test]
    fn dock_and_overhang_geometry() {
        let work = Rect {
            x: 0,
            y: 0,
            width: 1920,
            height: 1040,
        };
        let rect = Rect {
            x: 4,
            y: 100,
            width: 440,
            height: 640,
        };
        let (edge, docked) = dock(rect, work, 12).unwrap();
        assert_eq!(edge, Edge::Left);
        assert_eq!(docked.x, 0);

        let pad = overhang_px(1.5);
        let hwnd = docked_hwnd_rect(edge, docked, pad);
        assert_eq!(visible_rect_from_hwnd(edge, hwnd, pad), docked);
        let hidden = hidden_hwnd_position(edge, docked, 6, pad);
        assert_eq!(hidden.0 + hwnd.width - docked.x, 6);
        assert_eq!(reveal_band(edge, docked, 6).width, 6);
    }

    #[test]
    fn collapsed_reveal_band_follows_the_current_work_area() {
        let previous = Rect {
            x: 1480,
            y: 300,
            width: 440,
            height: 640,
        };
        let work = Rect {
            x: 0,
            y: 40,
            width: 1600,
            height: 860,
        };
        for (edge, cursor) in [
            (Edge::Left, (0, 300)),
            (Edge::Right, (1599, 300)),
            (Edge::Top, (1160, 40)),
        ] {
            let docked = align_to_edge(edge, previous, work);
            assert!(contains(reveal_band(edge, docked, 0), cursor));
        }
    }

    #[test]
    fn motion_and_focus_hide_settle() {
        let now = Instant::now();
        let motion = Motion::new(0., 0., true, now, true);
        let (mid, vel, done) = motion.sample(now + Duration::from_millis(25));
        assert!(!done && (0. ..=1.).contains(&mid));
        let rev = Motion::new(mid, vel, false, now + Duration::from_millis(25), true);
        assert_eq!(rev.value(now + Duration::from_millis(600)), (0., true));

        let mut fade = FocusHide::default();
        assert_eq!(fade.opacity(true, false, true, now), 1.);
        let mid_fade = fade.opacity(true, false, true, now + Duration::from_millis(165));
        assert!(
            (0.0..0.5).contains(&mid_fade),
            "ease-out midpoint should be below 0.5, got {mid_fade}"
        );
        assert_eq!(
            fade.opacity(true, false, true, now + Duration::from_millis(230)),
            0.
        );
        assert_eq!(
            fade.opacity(true, false, true, now + Duration::from_millis(300)),
            0.
        );
        assert_eq!(
            fade.opacity(true, true, true, now + Duration::from_secs(1)),
            1.
        );
    }

    #[test]
    fn resize_hit_test_and_docked_edge_grace_behave_cleanly() {
        assert_eq!(resize_border_px(1.0), 5);
        assert_eq!(resize_top_border_px(1.0), 5);
        assert_eq!(resize_corner_px(1.0), 16);

        let rect = Rect {
            x: 100,
            y: 200,
            width: 400,
            height: 500,
        };
        // Center and interior beyond border_px stay client even inside corner_px x corner_px.
        assert_eq!(
            resize_hit_test(rect, (112, 212), 5, 5, 16, RESIZE_ALL),
            ResizeHit::Client
        );
        // Interior scrollbars inset >= 6 px from the right edge stay strictly Client.
        assert_eq!(
            resize_hit_test(rect, (494, 450), 5, 5, 16, RESIZE_ALL),
            ResizeHit::Client
        );
        // Top title-bar area below top_border_px (y=205) stays client so buttons remain crisp.
        assert_eq!(
            resize_hit_test(rect, (250, 205), 5, 5, 16, RESIZE_ALL),
            ResizeHit::Client
        );
        // L-shaped corners trigger when within border_px of one edge and corner_px of the other.
        assert_eq!(
            resize_hit_test(rect, (112, 202), 5, 5, 16, RESIZE_ALL),
            ResizeHit::TopLeft
        );
        assert_eq!(
            resize_hit_test(rect, (497, 212), 5, 5, 16, RESIZE_ALL),
            ResizeHit::TopRight
        );
        assert_eq!(
            resize_hit_test(rect, (103, 688), 5, 5, 16, RESIZE_ALL),
            ResizeHit::BottomLeft
        );
        assert_eq!(
            resize_hit_test(rect, (486, 696), 5, 5, 16, RESIZE_ALL),
            ResizeHit::BottomRight
        );
        // Mid-edges trigger single-axis resize inside the 5 px border.
        assert_eq!(
            resize_hit_test(rect, (104, 450), 5, 5, 16, RESIZE_ALL),
            ResizeHit::Left
        );
        assert_eq!(
            resize_hit_test(rect, (495, 450), 5, 5, 16, RESIZE_ALL),
            ResizeHit::Right
        );
        // Docked left disables the off-screen left edge and promotes top-left to Top only.
        let left_mask = allowed_resize_edges(Some(Edge::Left), false, false);
        assert_eq!(
            resize_hit_test(rect, (102, 450), 5, 5, 16, left_mask),
            ResizeHit::Client
        );
        assert_eq!(
            resize_hit_test(rect, (102, 202), 5, 5, 16, left_mask),
            ResizeHit::Top
        );
        // Hidden or sliding windows disable resize completely.
        assert_eq!(allowed_resize_edges(Some(Edge::Left), true, false), 0);
        assert_eq!(allowed_resize_edges(Some(Edge::Left), false, true), 0);

        // Outer edge-grab cushion extends collapse delay near free edges only.
        let docked = Rect {
            x: 0,
            y: 100,
            width: 400,
            height: 500,
        };
        assert!(!near_expanded_edge(docked, Edge::Left, (399, 300), 16));
        assert!(near_expanded_edge(docked, Edge::Left, (408, 300), 16));
        assert!(near_expanded_edge(docked, Edge::Left, (200, 90), 16));
        assert!(near_expanded_edge(docked, Edge::Left, (200, 610), 16));
        assert!(!near_expanded_edge(docked, Edge::Left, (430, 300), 16));
        assert_eq!(effective_collapse_delay_ms(150, false), 150);
        assert_eq!(effective_collapse_delay_ms(150, true), 700);
        assert_eq!(effective_collapse_delay_ms(450, true), 900);
    }

    #[test]
    fn should_reveal_edge_gates_dwell_mouse_button_and_drag_hover() {
        assert!(!should_reveal_edge(true, false, false, false, 500, 120));
        assert!(!should_reveal_edge(true, true, false, false, 119, 120));
        assert!(should_reveal_edge(true, true, false, false, 120, 120));
        assert!(should_reveal_edge(true, true, false, false, 0, 0));

        // Held mouse buttons suppress accidental edge reveal unless an OLE drag hover is active.
        assert!(!should_reveal_edge(true, true, true, false, 500, 120));
        assert!(should_reveal_edge(true, true, true, true, 120, 120));
        assert!(!should_reveal_edge(true, true, true, true, 119, 120));

        // Disabling hover reveal blocks both plain pointer hover and OLE drag hover.
        assert!(!should_reveal_edge(false, true, false, false, 500, 120));
        assert!(!should_reveal_edge(false, true, true, true, 500, 0));
    }

    #[test]
    fn needs_edge_watch_stops_polling_when_collapsed_without_hover_reveal() {
        assert!(!needs_edge_watch(false, false, true));
        assert!(!needs_edge_watch(false, true, true));
        assert!(needs_edge_watch(true, false, true));
        assert!(needs_edge_watch(true, false, false));
        assert!(needs_edge_watch(true, true, true));
        assert!(!needs_edge_watch(true, true, false));
    }

    #[test]
    fn tall_and_overshooting_side_drags_do_not_hijack_corners() {
        let work = Rect {
            x: 0,
            y: 0,
            width: 1920,
            height: 1040,
        };
        // A tall window docked near the right edge must snap to Right, never BottomRight/TopRight.
        let tall_right = Rect {
            x: 1515,
            y: 30,
            width: 400,
            height: 1005,
        };
        assert_eq!(dock(tall_right, work, 21).unwrap().0, Edge::Right);

        // A normal-height window pushed casually to the right edge with its bottom hanging well
        // past the taskbar (while cursor is mid-screen) stays Right instead of hijacking BottomRight.
        let overhanging_right = Rect {
            x: 1518,
            y: 620,
            width: 400,
            height: 540,
        };
        assert_eq!(
            dock_at_drag_end(overhanging_right, work, (1700, 636), 14)
                .unwrap()
                .0,
            Edge::Right
        );

        // Deliberately flinging the cursor into the bottom-right corner (even onto the taskbar)
        // cleanly snaps to BottomRight.
        assert_eq!(
            dock_at_drag_end(overhanging_right, work, (1915, 1060), 14)
                .unwrap()
                .0,
            Edge::BottomRight
        );
        // Deliberate placement right at the bottom-left corner still snaps cleanly.
        let bottom_left = Rect {
            x: 4,
            y: 496,
            width: 400,
            height: 540,
        };
        assert_eq!(dock(bottom_left, work, 14).unwrap().0, Edge::BottomLeft);
    }

    #[test]
    fn reveal_hotzone_decouples_from_strip_width_and_scales_with_dpi() {
        let work = Rect {
            x: 0,
            y: 0,
            width: 2560,
            height: 1400,
        };
        let right = Rect {
            x: 2160,
            y: 200,
            width: 400,
            height: 600,
        };
        for (scale, min_side, min_corner) in [(1.0_f32, 4, 14), (1.5, 6, 21), (2.0, 8, 28)] {
            for strip in [0, 1, 12] {
                let side_zone = reveal_hotzone(Edge::Right, right, work, strip, scale);
                assert_eq!(side_zone.width, strip.max(min_side));
                assert_eq!(side_zone.x + side_zone.width, work.x + work.width);
                assert!(contains(side_zone, (work.x + work.width - 1, 400)));

                let corner_zone = reveal_hotzone(Edge::BottomRight, right, work, strip, scale);
                assert_eq!(corner_zone.width, strip.max(min_corner));
                assert_eq!(corner_zone.height, strip.max(min_corner));
                assert_eq!(corner_zone.x + corner_zone.width, work.x + work.width);
                assert_eq!(corner_zone.y + corner_zone.height, work.y + work.height);
                assert!(contains(
                    corner_zone,
                    (work.x + work.width - 1, work.y + work.height - 1)
                ));
            }
        }

        // DockAnchor preserves its edge and realigns cleanly when work area or DPI shifts.
        let anchor = DockAnchor::new(Edge::Right, right, work, 1.5, r"\\.\DISPLAY1".into());
        let smaller_work = Rect {
            x: 0,
            y: 0,
            width: 1920,
            height: 1040,
        };
        let realigned = anchor.realigned(smaller_work, 1.0, None);
        assert_eq!(realigned.edge, Edge::Right);
        assert_eq!(realigned.visible.x + realigned.visible.width, 1920);
        assert_eq!(realigned.monitor, r"\\.\DISPLAY1");
        assert_eq!(realigned.os_scale, 1.0);
    }

    #[test]
    fn drag_threshold_gates_accidental_titlebar_clicks() {
        let th_100 = drag_threshold_px(1.0);
        let th_150 = drag_threshold_px(1.5);
        assert!(th_150 > th_100);
        assert!(!exceeded_drag_threshold((100, 100), (103, 102), th_100));
        assert!(exceeded_drag_threshold(
            (100, 100),
            (100 + th_100, 100),
            th_100
        ));
    }
}
