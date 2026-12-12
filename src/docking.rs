use crate::windowing::Rect;
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Edge {
    Left,
    Right,
    Top,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Corner {
    TopLeft,
    TopRight,
    BottomLeft,
    BottomRight,
}

pub const HOT_CORNER_TOP_LEFT: u8 = 1 << 0;
pub const HOT_CORNER_TOP_RIGHT: u8 = 1 << 1;
pub const HOT_CORNER_BOTTOM_LEFT: u8 = 1 << 2;
pub const HOT_CORNER_BOTTOM_RIGHT: u8 = 1 << 3;
pub const HOT_CORNER_ALL: u8 =
    HOT_CORNER_TOP_LEFT | HOT_CORNER_TOP_RIGHT | HOT_CORNER_BOTTOM_LEFT | HOT_CORNER_BOTTOM_RIGHT;

pub const HOT_CORNER_HIT_DIP: f32 = 8.0;
pub const HOT_CORNER_RELEASE_DIP: f32 = 28.0;
pub const HOT_CORNER_MARGIN_DIP: f32 = 8.0;

impl Corner {
    pub const fn bit(self) -> u8 {
        match self {
            Self::TopLeft => HOT_CORNER_TOP_LEFT,
            Self::TopRight => HOT_CORNER_TOP_RIGHT,
            Self::BottomLeft => HOT_CORNER_BOTTOM_LEFT,
            Self::BottomRight => HOT_CORNER_BOTTOM_RIGHT,
        }
    }
}

fn corner_zone(corner: Corner, monitor: Rect, size_px: i32) -> Rect {
    let s = size_px
        .max(1)
        .min(monitor.width.max(1))
        .min(monitor.height.max(1));
    match corner {
        Corner::TopLeft => Rect {
            x: monitor.x,
            y: monitor.y,
            width: s,
            height: s,
        },
        Corner::TopRight => Rect {
            x: monitor.x + monitor.width - s,
            y: monitor.y,
            width: s,
            height: s,
        },
        Corner::BottomLeft => Rect {
            x: monitor.x,
            y: monitor.y + monitor.height - s,
            width: s,
            height: s,
        },
        Corner::BottomRight => Rect {
            x: monitor.x + monitor.width - s,
            y: monitor.y + monitor.height - s,
            width: s,
            height: s,
        },
    }
}

pub fn corner_anchor(corner: Corner, monitor: Rect) -> (i32, i32) {
    let pixel = corner_zone(corner, monitor, 1);
    (pixel.x, pixel.y)
}

pub fn hot_corner_hit_px(os_scale: f32) -> i32 {
    (HOT_CORNER_HIT_DIP * os_scale.max(1.0)).round().max(6.0) as i32
}

pub fn hot_corner_release_px(os_scale: f32) -> i32 {
    (HOT_CORNER_RELEASE_DIP * os_scale.max(1.0))
        .round()
        .max(24.0) as i32
}

pub fn hot_corner_margin_px(os_scale: f32) -> i32 {
    (HOT_CORNER_MARGIN_DIP * os_scale.max(1.0)).round().max(6.0) as i32
}

/// Checks whether `point` lies inside an enabled physical corner of its monitor.
pub fn hit_hot_corner(
    monitors: &[(Rect, f32)],
    point: (i32, i32),
    mask: u8,
) -> Option<(Corner, Rect, f32)> {
    if mask & HOT_CORNER_ALL == 0 {
        return None;
    }
    for &(monitor, scale) in monitors {
        if !contains(monitor, point) {
            continue;
        }
        let hit_px = hot_corner_hit_px(scale);
        for corner in [
            Corner::TopLeft,
            Corner::TopRight,
            Corner::BottomLeft,
            Corner::BottomRight,
        ] {
            if mask & corner.bit() != 0 && contains(corner_zone(corner, monitor, hit_px), point) {
                return Some((corner, monitor, scale));
            }
        }
        return None;
    }
    None
}

/// Larger hysteresis zone around a triggered corner so the pointer must leave it before re-arming.
pub fn in_hot_corner_release_zone(
    corner: Corner,
    monitor: Rect,
    scale: f32,
    point: (i32, i32),
) -> bool {
    contains(
        corner_zone(corner, monitor, hot_corner_release_px(scale)),
        point,
    )
}

/// Places a direct-summon window snugly next to the triggered corner within `work`.
pub fn corner_popup_position(
    corner: Corner,
    size: (i32, i32),
    work: Rect,
    margin_px: i32,
) -> (i32, i32) {
    let margin = margin_px.max(0);
    let max_x = work.x + (work.width - size.0).max(0);
    let max_y = work.y + (work.height - size.1).max(0);
    let x = match corner {
        Corner::TopLeft | Corner::BottomLeft => (work.x + margin).min(max_x),
        Corner::TopRight | Corner::BottomRight => (max_x - margin).max(work.x),
    };
    let y = match corner {
        Corner::TopLeft | Corner::TopRight => (work.y + margin).min(max_y),
        Corner::BottomLeft | Corner::BottomRight => (max_y - margin).max(work.y),
    };
    (x.clamp(work.x, max_x), y.clamp(work.y, max_y))
}
pub fn dock(rect: Rect, work: Rect, threshold: i32) -> Option<(Edge, Rect)> {
    let edge = if rect.x <= work.x + threshold {
        Edge::Left
    } else if rect.x + rect.width >= work.x + work.width - threshold {
        Edge::Right
    } else if rect.y <= work.y + threshold {
        Edge::Top
    } else {
        return None;
    };
    Some((edge, place_at_edge(edge, rect, work)))
}

fn place_at_edge(edge: Edge, mut rect: Rect, work: Rect) -> Rect {
    let right = work.x + (work.width - rect.width).max(0);
    let bottom = work.y + (work.height - rect.height).max(0);
    rect.x = match edge {
        Edge::Left => work.x,
        Edge::Right => right,
        Edge::Top => rect.x.clamp(work.x, right),
    };
    rect.y = if edge == Edge::Top {
        work.y
    } else {
        rect.y.clamp(work.y, bottom)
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
    match edge {
        Edge::Left => Rect {
            x: visible.x - pad,
            y: visible.y,
            width: visible.width + pad,
            height: visible.height,
        },
        Edge::Right => Rect {
            x: visible.x,
            y: visible.y,
            width: visible.width + pad,
            height: visible.height,
        },
        Edge::Top => Rect {
            x: visible.x,
            y: visible.y - pad,
            width: visible.width,
            height: visible.height + pad,
        },
    }
}

pub fn visible_rect_from_hwnd(edge: Edge, hwnd: Rect, overhang: i32) -> Rect {
    let pad = overhang.max(0);
    match edge {
        Edge::Left => Rect {
            x: hwnd.x + pad,
            y: hwnd.y,
            width: (hwnd.width - pad).max(1),
            height: hwnd.height.max(1),
        },
        Edge::Right => Rect {
            x: hwnd.x,
            y: hwnd.y,
            width: (hwnd.width - pad).max(1),
            height: hwnd.height.max(1),
        },
        Edge::Top => Rect {
            x: hwnd.x,
            y: hwnd.y + pad,
            width: hwnd.width.max(1),
            height: (hwnd.height - pad).max(1),
        },
    }
}

pub fn hidden_hwnd_position(edge: Edge, visible: Rect, strip: i32, overhang: i32) -> (i32, i32) {
    let hwnd = docked_hwnd_rect(edge, visible, overhang);
    match edge {
        Edge::Left => (visible.x - hwnd.width + strip, hwnd.y),
        Edge::Right => (visible.x + visible.width - strip, hwnd.y),
        Edge::Top => (hwnd.x, visible.y - hwnd.height + strip),
    }
}
pub fn contains(r: Rect, p: (i32, i32)) -> bool {
    p.0 >= r.x && p.0 < r.x + r.width && p.1 >= r.y && p.1 < r.y + r.height
}

pub const RESIZE_LEFT: u8 = 1 << 0;
pub const RESIZE_RIGHT: u8 = 1 << 1;
pub const RESIZE_TOP: u8 = 1 << 2;
pub const RESIZE_BOTTOM: u8 = 1 << 3;
pub const RESIZE_ALL: u8 = RESIZE_LEFT | RESIZE_RIGHT | RESIZE_TOP | RESIZE_BOTTOM;

pub const RESIZE_BORDER_DIP: f32 = 8.0;
pub const RESIZE_TOP_BORDER_DIP: f32 = 6.0;
pub const RESIZE_CORNER_DIP: f32 = 18.0;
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
    }
}

pub fn resize_border_px(os_scale: f32) -> i32 {
    (RESIZE_BORDER_DIP * os_scale.max(1.0)).round().max(8.0) as i32
}

pub fn resize_top_border_px(os_scale: f32) -> i32 {
    (RESIZE_TOP_BORDER_DIP * os_scale.max(1.0)).round().max(6.0) as i32
}

pub fn resize_corner_px(os_scale: f32) -> i32 {
    (RESIZE_CORNER_DIP * os_scale.max(1.0)).round().max(18.0) as i32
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
    let left_pad = if edge == Edge::Left { 0 } else { m };
    let right_pad = if edge == Edge::Right { 0 } else { m };
    let top_pad = if edge == Edge::Top { 0 } else { m };
    let expanded = Rect {
        x: rect.x - left_pad,
        y: rect.y - top_pad,
        width: rect.width + left_pad + right_pad,
        height: rect.height + top_pad + m,
    };
    contains(expanded, point)
}

pub fn effective_collapse_delay_ms(base_delay_ms: u32, near_edge: bool) -> u64 {
    let base = u64::from(base_delay_ms);
    if near_edge { base.max(250) + 450 } else { base }
}

pub fn should_reveal_edge(
    in_trigger_zone: bool,
    mouse_button_down: bool,
    drag_hover: bool,
    elapsed_ms: u64,
    delay_ms: u32,
) -> bool {
    in_trigger_zone && (!mouse_button_down || drag_hover) && elapsed_ms >= u64::from(delay_ms)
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
    let width = width.max(1);
    match edge {
        Edge::Left => Rect { width, ..rect },
        Edge::Right => Rect {
            x: rect.x + rect.width - width,
            width,
            ..rect
        },
        Edge::Top => Rect {
            height: width,
            ..rect
        },
    }
}

/// The reveal band grown by `margin` and stretched across the whole work area. A collapsed
/// launcher polls at half rate while the pointer is outside this, so it has to span the edge and
/// not just the window: someone sliding along the screen edge from outside the window's reach
/// must be back on the fine rate before the reveal dwell can elapse.
pub fn approach_band(edge: Edge, work: Rect, width: i32, margin: i32) -> Rect {
    let width = (width + margin).max(1);
    match edge {
        Edge::Left => Rect { width, ..work },
        Edge::Right => Rect {
            x: work.x + work.width - width,
            width,
            ..work
        },
        Edge::Top => Rect {
            height: width,
            ..work
        },
    }
}

#[derive(Clone, Copy, Debug)]
pub struct Motion {
    pub from: f32,
    pub to: f32,
    pub started: std::time::Instant,
    pub velocity: f32,
    omega: f32,
}

#[derive(Clone, Copy, Debug)]
pub struct CornerPopup {
    trigger: (i32, i32),
    outside_since: Option<std::time::Instant>,
    motion: Option<Motion>,
}

impl CornerPopup {
    pub fn new(trigger: (i32, i32), now: std::time::Instant, animate: bool) -> Self {
        Self {
            trigger,
            outside_since: None,
            motion: animate.then(|| Motion::new(1., 0., false, now, true)),
        }
    }

    pub fn moving(&self) -> bool {
        self.motion.is_some()
    }

    pub fn contains(&self, window: Rect, cursor: (i32, i32)) -> bool {
        let left = window.x.min(self.trigger.0);
        let top = window.y.min(self.trigger.1);
        let right = (window.x + window.width).max(self.trigger.0 + 1);
        let bottom = (window.y + window.height).max(self.trigger.1 + 1);
        cursor.0 >= left && cursor.0 < right && cursor.1 >= top && cursor.1 < bottom
    }

    pub fn pause(&mut self) {
        self.outside_since = None;
        self.motion = None;
    }

    pub fn opacity(
        &mut self,
        inside: bool,
        delay_ms: u32,
        animate: bool,
        now: std::time::Instant,
    ) -> f32 {
        let hide = if inside {
            self.outside_since = None;
            false
        } else {
            let since = *self.outside_since.get_or_insert(now);
            now.saturating_duration_since(since)
                >= std::time::Duration::from_millis(delay_ms.into())
        };
        if !animate {
            self.motion = None;
            return if hide { 0. } else { 1. };
        }
        let (progress, velocity, done) = self
            .motion
            .map_or((0., 0., true), |motion| motion.sample(now));
        if self.motion.is_some_and(|motion| motion.to == 1.) != hide {
            self.motion = Some(Motion::new(progress, velocity, hide, now, true));
        } else if done {
            self.motion = None;
            return if hide { 0. } else { 1. };
        }
        (1. - progress).max(0.01)
    }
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
            (1. - (elapsed - 0.1) / 0.1).clamp(0., 1.)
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
                if hidden { 44. } else { 48. }
            } else {
                0.
            },
        }
    }
    /// Analytic critically damped motion: independent of frame rate and carrying
    /// velocity through a reversal. No bounce, initial speed jump or linear tail.
    pub fn sample(self, now: std::time::Instant) -> (f32, f32, bool) {
        let t = now.saturating_duration_since(self.started).as_secs_f32();
        if self.omega == 0. || t >= 0.4 {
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
    fn corner_popup_keeps_the_route_from_each_corner_to_the_window_open() {
        let window = Rect {
            x: -800,
            y: 100,
            width: 400,
            height: 500,
        };
        for trigger in [(-810, 0), (-390, 0), (-810, 660), (-390, 660)] {
            let popup = CornerPopup::new(trigger, Instant::now(), false);
            assert!(popup.contains(window, trigger));
            assert!(popup.contains(window, (-600, 350)));
            assert!(popup.contains(window, ((trigger.0 - 600) / 2, trigger.1)));
            assert!(!popup.contains(window, (10, 350)));
        }
    }

    #[test]
    fn corner_popup_delays_collapse_and_reverses_when_reentered() {
        let start = Instant::now();
        let at = |ms| start + Duration::from_millis(ms);
        let mut popup = CornerPopup::new((0, 0), start, true);
        assert!(popup.moving());
        assert_eq!(popup.opacity(true, 250, true, at(400)), 1.);
        assert!(!popup.moving());
        assert_eq!(popup.opacity(false, 250, true, at(410)), 1.);
        assert_eq!(popup.opacity(false, 250, true, at(659)), 1.);
        assert_eq!(popup.opacity(false, 250, true, at(660)), 1.);
        let fading = popup.opacity(false, 250, true, at(700));
        assert!(fading > 0. && fading < 1.);
        assert_eq!(popup.opacity(true, 250, true, at(700)), fading);
        assert_eq!(popup.opacity(true, 250, true, at(1100)), 1.);
        popup.opacity(false, 250, true, at(1200));
        popup.opacity(false, 250, true, at(1450));
        assert_eq!(popup.opacity(false, 250, true, at(1850)), 0.);
    }

    #[test]
    fn corner_popup_pauses_and_respects_disabled_animations() {
        let start = Instant::now();
        let mut popup = CornerPopup::new((0, 0), start, false);
        assert_eq!(popup.opacity(false, 150, false, start), 1.);
        popup.pause();
        let resumed = start + Duration::from_secs(4);
        assert_eq!(popup.opacity(false, 150, false, resumed), 1.);
        assert_eq!(
            popup.opacity(false, 150, false, resumed + Duration::from_millis(150)),
            0.
        );
    }

    #[test]
    fn motion_and_focus_hide_settle() {
        let now = Instant::now();
        let motion = Motion::new(0., 0., true, now, true);
        let (mid, vel, done) = motion.sample(now + Duration::from_millis(25));
        assert!(!done && (0. ..=1.).contains(&mid));
        let rev = Motion::new(mid, vel, false, now + Duration::from_millis(25), true);
        assert_eq!(rev.value(now + Duration::from_millis(400)), (0., true));

        let mut fade = FocusHide::default();
        assert_eq!(fade.opacity(true, false, true, now), 1.);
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
        let rect = Rect {
            x: 100,
            y: 200,
            width: 400,
            height: 500,
        };
        // Center and interior beyond border_px stay client even inside corner_px x corner_px.
        assert_eq!(
            resize_hit_test(rect, (112, 212), 8, 6, 18, RESIZE_ALL),
            ResizeHit::Client
        );
        // Top title-bar area below top_border_px (y=206) stays client so buttons remain crisp.
        assert_eq!(
            resize_hit_test(rect, (250, 206), 8, 6, 18, RESIZE_ALL),
            ResizeHit::Client
        );
        // L-shaped corners trigger when within border_px of one edge and corner_px of the other.
        assert_eq!(
            resize_hit_test(rect, (112, 202), 8, 6, 18, RESIZE_ALL),
            ResizeHit::TopLeft
        );
        assert_eq!(
            resize_hit_test(rect, (497, 212), 8, 6, 18, RESIZE_ALL),
            ResizeHit::TopRight
        );
        assert_eq!(
            resize_hit_test(rect, (103, 688), 8, 6, 18, RESIZE_ALL),
            ResizeHit::BottomLeft
        );
        assert_eq!(
            resize_hit_test(rect, (486, 696), 8, 6, 18, RESIZE_ALL),
            ResizeHit::BottomRight
        );
        // Mid-edges trigger single-axis resize.
        assert_eq!(
            resize_hit_test(rect, (104, 450), 8, 6, 18, RESIZE_ALL),
            ResizeHit::Left
        );
        assert_eq!(
            resize_hit_test(rect, (495, 450), 8, 6, 18, RESIZE_ALL),
            ResizeHit::Right
        );
        // Docked left disables the off-screen left edge and promotes top-left to Top only.
        let left_mask = allowed_resize_edges(Some(Edge::Left), false, false);
        assert_eq!(
            resize_hit_test(rect, (102, 450), 8, 6, 18, left_mask),
            ResizeHit::Client
        );
        assert_eq!(
            resize_hit_test(rect, (102, 202), 8, 6, 18, left_mask),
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
        assert!(!should_reveal_edge(false, false, false, 500, 120));
        assert!(!should_reveal_edge(true, false, false, 119, 120));
        assert!(should_reveal_edge(true, false, false, 120, 120));
        assert!(should_reveal_edge(true, false, false, 0, 0));

        // Held mouse buttons suppress accidental edge reveal unless an OLE drag hover is active.
        assert!(!should_reveal_edge(true, true, false, 500, 120));
        assert!(should_reveal_edge(true, true, true, 120, 120));
        assert!(!should_reveal_edge(true, true, true, 119, 120));
    }

    #[test]
    fn hot_corner_hit_release_and_popup_placement() {
        let m1 = Rect {
            x: 0,
            y: 0,
            width: 1920,
            height: 1080,
        };
        let m2 = Rect {
            x: 1920,
            y: 0,
            width: 2560,
            height: 1440,
        };
        let monitors = [(m1, 1.0), (m2, 1.5)];

        assert_eq!(
            hit_hot_corner(&monitors, (0, 0), HOT_CORNER_TOP_LEFT),
            Some((Corner::TopLeft, m1, 1.0))
        );
        assert_eq!(hit_hot_corner(&monitors, (8, 0), HOT_CORNER_TOP_LEFT), None);
        assert_eq!(
            hit_hot_corner(&monitors, (1919, 0), HOT_CORNER_TOP_LEFT),
            None
        );
        // 150% DPI monitor has 12px corner hit zone.
        assert_eq!(
            hit_hot_corner(&monitors, (1920 + 11, 11), HOT_CORNER_TOP_LEFT),
            Some((Corner::TopLeft, m2, 1.5))
        );
        assert_eq!(
            hit_hot_corner(&monitors, (1920 + 2559, 1439), HOT_CORNER_BOTTOM_RIGHT),
            Some((Corner::BottomRight, m2, 1.5))
        );
        assert!(in_hot_corner_release_zone(
            Corner::TopLeft,
            m1,
            1.0,
            (20, 20)
        ));
        assert!(!in_hot_corner_release_zone(
            Corner::TopLeft,
            m1,
            1.0,
            (35, 10)
        ));

        let work = Rect {
            x: 0,
            y: 0,
            width: 1920,
            height: 1040,
        };
        assert_eq!(
            corner_popup_position(Corner::TopLeft, (400, 500), work, 8),
            (8, 8)
        );
        assert_eq!(
            corner_popup_position(Corner::TopRight, (400, 500), work, 8),
            (1512, 8)
        );
        assert_eq!(
            corner_popup_position(Corner::BottomLeft, (400, 500), work, 8),
            (8, 532)
        );
        assert_eq!(
            corner_popup_position(Corner::BottomRight, (400, 500), work, 8),
            (1512, 532)
        );
    }
}
