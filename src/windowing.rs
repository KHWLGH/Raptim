//! Window lifecycle shared by every application window.
//!
//! Slint 1.18 / winit software rendering can reuse a cleared Windows surface after
//! hide/show without a dirty region. request_redraw alone then presents no pixels.
//! Keep this small bridge pinned to the exact Slint version, and remove it once
//! upstream guarantees a full redraw on remapping (see the native regression case).
use std::sync::atomic::{AtomicU16, Ordering};

static ACTIVE_UI_SCALE_PERCENT: AtomicU16 = AtomicU16::new(crate::model::DEFAULT_UI_SCALE_PERCENT);

pub fn set_ui_scale_percent(percent: u16) {
    let clamped = percent.clamp(
        crate::model::UI_SCALE_MIN_PERCENT,
        crate::model::UI_SCALE_MAX_PERCENT,
    );
    ACTIVE_UI_SCALE_PERCENT.store(clamped, Ordering::Relaxed);
}

pub fn ui_scale_percent() -> u16 {
    ACTIVE_UI_SCALE_PERCENT.load(Ordering::Relaxed)
}

const WORK_FIT_REF_WIDTH: f32 = 470.0;
const WORK_FIT_REF_HEIGHT: f32 = 420.0;
const WORK_FIT_RATIO: f32 = 0.95;

pub fn effective_scale_factor(os_scale: f32, ui_scale_percent: u16) -> f32 {
    let base = if os_scale.is_finite() && os_scale > 0. {
        os_scale
    } else {
        1.0
    };
    let clamped = ui_scale_percent.clamp(
        crate::model::UI_SCALE_MIN_PERCENT,
        crate::model::UI_SCALE_MAX_PERCENT,
    );
    (base * f32::from(clamped) / 100.0).max(0.5)
}

/// Settings window follows an OS-DPI-anchored gentle damping curve closely matched to
/// dropdowns and context menus so adjusting UI size stays smooth and proportionate without
/// shrinking controls below legibility or inflating the settings dialog across the screen.
pub fn settings_scale_ratio(user_scale: f32) -> f32 {
    let u = if user_scale.is_finite() && user_scale > 0. {
        user_scale
    } else {
        1.0
    };
    (1.0 + (u - 1.0) * 0.80).clamp(0.84, 1.40)
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ScaleMode {
    /// Follows the user's chosen UI scale percentage directly (main and editor windows).
    Full,
    /// Applies OS-DPI-anchored natural damping automatically derived from UI scale (settings window).
    Damped,
}

pub fn scale_ratio_for_mode(user_scale: f32, mode: ScaleMode) -> f32 {
    let u = if user_scale.is_finite() && user_scale > 0. {
        user_scale
    } else {
        1.0
    };
    match mode {
        ScaleMode::Full => u,
        ScaleMode::Damped => settings_scale_ratio(u),
    }
}

/// Computes a child window's initial logical size scaled by `ui_scale_percent` under `mode`.
pub fn initial_child_logical_size(
    base_logical: (f32, f32),
    ui_scale_percent: u16,
    mode: ScaleMode,
) -> (f32, f32) {
    let ratio = scale_ratio_for_mode(
        f32::from(ui_scale_percent.clamp(
            crate::model::UI_SCALE_MIN_PERCENT,
            crate::model::UI_SCALE_MAX_PERCENT,
        )) / 100.0,
        mode,
    );
    (base_logical.0 * ratio, base_logical.1 * ratio)
}

/// Computes a child window's pre-creation logical size for winit (`os_scale`-relative) so its
/// initial native physical client area matches `base_logical` at `ui_scale_percent` under `mode`,
/// clamped to `work`.
pub fn initial_child_logical_size_for_work(
    base_logical: (f32, f32),
    os_scale: f32,
    ui_scale_percent: u16,
    work: Option<Rect>,
    mode: ScaleMode,
) -> (f32, f32) {
    let Some(work) = work.filter(|w| w.width >= 160 && w.height >= 160) else {
        return initial_child_logical_size(base_logical, ui_scale_percent, mode);
    };
    let os = if os_scale.is_finite() && os_scale > 0. {
        os_scale
    } else {
        1.0
    };
    let eff = effective_scale_factor_for_mode(os, ui_scale_percent, Some(work), mode);
    let (phys_w, phys_h) = scaled_physical_size(base_logical.0, base_logical.1, eff, work);
    (phys_w as f32 / os, phys_h as f32 / os)
}

/// Computes the effective window scale factor while preventing large UI presets from
/// pushing minimum window layouts past the active monitor's work area.
pub fn effective_scale_factor_for_work(
    os_scale: f32,
    ui_scale_percent: u16,
    work: Option<Rect>,
) -> f32 {
    effective_scale_factor_for_mode(os_scale, ui_scale_percent, work, ScaleMode::Full)
}

pub fn effective_scale_factor_for_mode(
    os_scale: f32,
    ui_scale_percent: u16,
    work: Option<Rect>,
    mode: ScaleMode,
) -> f32 {
    let base = if os_scale.is_finite() && os_scale > 0. {
        os_scale
    } else {
        1.0
    };
    let clamped = ui_scale_percent.clamp(
        crate::model::UI_SCALE_MIN_PERCENT,
        crate::model::UI_SCALE_MAX_PERCENT,
    );
    let desired = (base * scale_ratio_for_mode(f32::from(clamped) / 100.0, mode)).max(0.5);
    let Some(work) = work else {
        return desired;
    };
    if desired <= base || work.width <= 0 || work.height <= 0 {
        return desired;
    }
    let max_w = (work.width as f32 * WORK_FIT_RATIO) / WORK_FIT_REF_WIDTH;
    let max_h = (work.height as f32 * WORK_FIT_RATIO) / WORK_FIT_REF_HEIGHT;
    let cap = max_w.min(max_h).max(base);
    desired.min(cap).max(0.5)
}

pub fn user_scale_ratio(effective_scale: f32, os_scale: f32) -> f32 {
    let eff = if effective_scale.is_finite() && effective_scale > 0. {
        effective_scale
    } else {
        1.0
    };
    let os = if os_scale.is_finite() && os_scale > 0. {
        os_scale
    } else {
        1.0
    };
    (eff / os).clamp(0.5, 2.5)
}

/// Context menus and hover tooltips stay anchored to OS DPI with gentle damping so
/// scaling the UI up or down never produces tiny illegible text or oversized menus.
pub fn menu_scale_ratio(user_scale: f32) -> f32 {
    let u = if user_scale.is_finite() && user_scale > 0. {
        user_scale
    } else {
        1.0
    };
    (1.0 + (u - 1.0) * 0.45).clamp(0.92, 1.24)
}

/// In-window dropdown popups use a closely matched OS-anchored damping curve so
/// dropdown options remain crisp, readable, and proportionate to their triggers.
pub fn dropdown_scale_ratio(user_scale: f32) -> f32 {
    let u = if user_scale.is_finite() && user_scale > 0. {
        user_scale
    } else {
        1.0
    };
    (1.0 + (u - 1.0) * 0.70).clamp(0.92, 1.35)
}

pub fn menu_scale_factor(window: &slint::Window) -> f32 {
    let os_sf = crate::platform::os_scale_factor(window);
    let eff_sf = window.scale_factor().max(0.5);
    let u = user_scale_ratio(eff_sf, os_sf);
    (os_sf * menu_scale_ratio(u)).max(0.5)
}

/// Updates the stored un-clamped logical size only on axes that are not currently
/// clamped to the monitor work area, preventing irreversible shrinkage after scaling up.
pub fn reconcile_base_logical(
    stored: Option<(f32, f32)>,
    rect: Rect,
    work: Rect,
    old_scale: f32,
    min_logical: (f32, f32),
) -> (f32, f32) {
    if let Some(prev) = stored
        && (work.width < 160 || work.height < 160 || rect.width < 100 || rect.height < 100)
    {
        return (prev.0.max(min_logical.0), prev.1.max(min_logical.1));
    }
    let scale = if old_scale.is_finite() && old_scale > 0. {
        old_scale
    } else {
        1.0
    };
    let live_w = (rect.width as f32 / scale).max(min_logical.0);
    let live_h = (rect.height as f32 / scale).max(min_logical.1);
    let Some((prev_w, prev_h)) = stored else {
        return (live_w, live_h);
    };
    let clamped_w = rect.width >= work.width - 2 && prev_w > live_w + 1.0;
    let clamped_h = rect.height >= work.height - 2 && prev_h > live_h + 1.0;
    (
        if clamped_w {
            prev_w.max(min_logical.0)
        } else {
            live_w
        },
        if clamped_h {
            prev_h.max(min_logical.1)
        } else {
            live_h
        },
    )
}

pub fn sync_logical_size(
    window: &slint::Window,
    physical_w: u32,
    physical_h: u32,
    scale_factor: f32,
) {
    let sf = if scale_factor.is_finite() && scale_factor > 0. {
        scale_factor
    } else {
        1.0
    };
    let logical = slint::PhysicalSize::new(physical_w.max(1), physical_h.max(1)).to_logical(sf);
    window.dispatch_event(slint::platform::WindowEvent::Resized { size: logical });
}

pub fn scaled_physical_size(logical_w: f32, logical_h: f32, scale: f32, work: Rect) -> (u32, u32) {
    let scale = if scale.is_finite() && scale > 0. {
        scale
    } else {
        1.0
    };
    let w = (logical_w * scale)
        .round()
        .clamp(1.0, work.width.max(1) as f32) as u32;
    let h = (logical_h * scale)
        .round()
        .clamp(1.0, work.height.max(1) as f32) as u32;
    (w, h)
}

pub fn scaled_min_physical_size(
    min_w: f32,
    min_h: f32,
    scale: f32,
    work: Option<Rect>,
) -> (u32, u32) {
    let scale = if scale.is_finite() && scale > 0. {
        scale
    } else {
        1.0
    };
    let mut w = (min_w * scale).ceil().max(1.0) as u32;
    let mut h = (min_h * scale).ceil().max(1.0) as u32;
    if let Some(work) = work {
        w = w.min(work.width.max(1) as u32);
        h = h.min(work.height.max(1) as u32);
    }
    (w, h)
}

/// Caps a pre-resize native min-size hint to the window's current physical size so calling
/// `set_min_inner_size` before a resize unblocks shrinking without triggering a premature grow.
pub fn pre_resize_min_physical_size(
    current_phys: (u32, u32),
    target_min: (u32, u32),
) -> (u32, u32) {
    (
        target_min.0.min(current_phys.0.max(1)).max(1),
        target_min.1.min(current_phys.1.max(1)).max(1),
    )
}
pub fn dpi_changed_physical_size(
    current_phys: (u32, u32),
    old_sf: f32,
    new_sf: f32,
    min_logical: (f32, f32),
    work: Option<Rect>,
) -> (u32, u32) {
    let old = if old_sf.is_finite() && old_sf > 0. {
        old_sf
    } else {
        1.0
    };
    let new = if new_sf.is_finite() && new_sf > 0. {
        new_sf
    } else {
        1.0
    };
    let logical_w = (current_phys.0.max(1) as f32 / old).max(min_logical.0);
    let logical_h = (current_phys.1.max(1) as f32 / old).max(min_logical.1);
    let (min_w, min_h) = scaled_min_physical_size(min_logical.0, min_logical.1, new, work);
    let mut w = ((logical_w * new).round().max(1.0) as u32).max(min_w);
    let mut h = ((logical_h * new).round().max(1.0) as u32).max(min_h);
    if let Some(work) = work
        && work.width > 0
        && work.height > 0
    {
        w = w.min(work.width as u32);
        h = h.min(work.height as u32);
    }
    (w, h)
}

pub fn recentered_rect(old: Rect, new_w: i32, new_h: i32, work: Rect) -> Rect {
    let w = new_w.clamp(1, work.width.max(1));
    let h = new_h.clamp(1, work.height.max(1));
    let cx = old.x + old.width / 2;
    let cy = old.y + old.height / 2;
    let x = (cx - w / 2).clamp(work.x, work.x + (work.width - w).max(0));
    let y = (cy - h / 2).clamp(work.y, work.y + (work.height - h).max(0));
    Rect {
        x,
        y,
        width: w,
        height: h,
    }
}

#[derive(Clone, Copy, Debug)]
pub struct ChildScale {
    pub initial: Option<(f32, f32)>,
    pub min: (f32, f32),
    pub mode: ScaleMode,
}

pub fn apply_window_scale(
    window: &slint::Window,
    base_logical: Option<(f32, f32)>,
    min_logical: (f32, f32),
    preserve_center: bool,
) -> bool {
    apply_window_scale_with_mode(
        window,
        base_logical,
        min_logical,
        preserve_center,
        ScaleMode::Full,
    )
}

pub fn apply_window_scale_with_mode(
    window: &slint::Window,
    base_logical: Option<(f32, f32)>,
    min_logical: (f32, f32),
    preserve_center: bool,
    mode: ScaleMode,
) -> bool {
    if std::env::var_os("SLINT_SCALE_FACTOR").is_some() || !crate::platform::native_ready(window) {
        return false;
    }
    let Some((rect, work)) = crate::platform::geometry(window) else {
        return false;
    };
    let old_sf = window.scale_factor().max(0.5);
    let os_sf = crate::platform::os_scale_factor(window);
    let target_sf = effective_scale_factor_for_mode(os_sf, ui_scale_percent(), Some(work), mode);
    let (min_w, min_h) =
        scaled_min_physical_size(min_logical.0, min_logical.1, target_sf, Some(work));
    let (logical_w, logical_h) = base_logical.unwrap_or((
        (rect.width as f32 / old_sf).max(min_logical.0),
        (rect.height as f32 / old_sf).max(min_logical.1),
    ));
    let (raw_w, raw_h) = scaled_physical_size(logical_w, logical_h, target_sf, work);
    let new_w = raw_w.max(min_w).min(work.width.max(1) as u32);
    let new_h = raw_h.max(min_h).min(work.height.max(1) as u32);
    let scale_changed = (old_sf - target_sf).abs() > 0.001;
    let size_changed = rect.width != new_w as i32 || rect.height != new_h as i32;
    if !scale_changed && (base_logical.is_none() || !size_changed) {
        crate::platform::set_min_physical_size(window, min_w, min_h);
        return false;
    }
    close_popups(window);
    let current_phys = (rect.width.max(1) as u32, rect.height.max(1) as u32);
    let pre_min = pre_resize_min_physical_size(current_phys, (min_w, min_h));
    crate::platform::set_min_physical_size(window, pre_min.0, pre_min.1);
    window.dispatch_event(slint::platform::WindowEvent::ScaleFactorChanged {
        scale_factor: target_sf,
    });
    let cur_adapter = window.size();
    if cur_adapter.width > 0 && cur_adapter.height > 0 {
        sync_logical_size(window, cur_adapter.width, cur_adapter.height, target_sf);
    } else if !size_changed {
        sync_logical_size(window, new_w, new_h, target_sf);
    }
    if size_changed {
        window.set_size(slint::PhysicalSize::new(new_w, new_h));
    }
    if pre_min != (min_w, min_h) {
        crate::platform::set_min_physical_size(window, min_w, min_h);
    }
    if preserve_center {
        let new_rect = recentered_rect(rect, new_w as i32, new_h as i32, work);
        window.set_position(slint::PhysicalPosition::new(new_rect.x, new_rect.y));
    }
    invalidate(window);
    true
}

pub fn invalidate(window: &slint::Window) {
    crate::platform::mark_os_dirty_full(window);
    mark_full_frame(window);
    if !crate::platform::request_redraw_now(window) {
        window.request_redraw();
    }
}

/// Call before a software frame is rendered when Windows may have replaced the backing
/// surface (resize, scale-factor and theme changes); a partial dirty region can otherwise
/// retain old tiles. This deliberately does not request another frame.
pub fn mark_full_frame(window: &slint::Window) {
    use i_slint_core::{
        lengths::{LogicalPoint, LogicalRect, LogicalSize},
        window::WindowInner,
    };
    let size = crate::platform::surface_size(window);
    let (phys_w, phys_h) = physical_rect_to_logical(
        0,
        0,
        size.width as i32,
        size.height as i32,
        window.scale_factor(),
    )
    .map(|(_, _, w, h)| (w, h))
    .unwrap_or((0., 0.));
    let window_inner = WindowInner::from_pub(window);
    let (item_w, item_h) = window_inner
        .window_item()
        .map(|item| {
            let item = item.as_pin_ref();
            (item.width().get().max(0.), item.height().get().max(0.))
        })
        .unwrap_or((0., 0.));
    let width = phys_w.max(item_w);
    let height = phys_h.max(item_h);
    if width <= 0. || height <= 0. {
        return;
    }
    let region = LogicalRect::new(LogicalPoint::new(0., 0.), LogicalSize::new(width, height));
    window_inner
        .window_adapter()
        .renderer()
        .mark_dirty_region(region.into());
}

pub fn mark_physical_rect(window: &slint::Window, left: i32, top: i32, right: i32, bottom: i32) {
    let Some((x, y, width, height)) =
        physical_rect_to_logical(left, top, right, bottom, window.scale_factor())
    else {
        return;
    };
    use i_slint_core::{
        lengths::{LogicalPoint, LogicalRect, LogicalSize},
        window::WindowInner,
    };
    let region = LogicalRect::new(LogicalPoint::new(x, y), LogicalSize::new(width, height));
    WindowInner::from_pub(window)
        .window_adapter()
        .renderer()
        .mark_dirty_region(region.into());
}

fn physical_rect_to_logical(
    left: i32,
    top: i32,
    right: i32,
    bottom: i32,
    scale_factor: f32,
) -> Option<(f32, f32, f32, f32)> {
    if right <= left || bottom <= top || right <= 0 || bottom <= 0 {
        return None;
    }
    let scale = if scale_factor.is_finite() && scale_factor > 0. {
        scale_factor
    } else {
        1.
    };
    let x0 = (left.max(0) as f32 / scale).floor();
    let y0 = (top.max(0) as f32 / scale).floor();
    let x1 = (right as f32 / scale).ceil();
    let y1 = (bottom as f32 / scale).ceil();
    Some((x0, y0, (x1 - x0).max(1.), (y1 - y0).max(1.)))
}

fn clear_outline_brushes(
    background: core::pin::Pin<&i_slint_core::Property<i_slint_core::Brush>>,
    border_color: core::pin::Pin<&i_slint_core::Property<i_slint_core::Brush>>,
) {
    // Clear only the non-constant brush bindings so the software renderer skips painting without
    // mutating ToolTipImpl's constant border_width/border_radius properties.
    background.set(Default::default());
    border_color.set(Default::default());
}

fn strip_tooltip_outline(item: core::pin::Pin<i_slint_core::items::ItemRef<'_>>) -> bool {
    use i_slint_core::items::{BasicBorderRectangle, BorderRectangle, ItemRef};
    if let Some(outline) = ItemRef::downcast_pin::<BasicBorderRectangle>(item) {
        clear_outline_brushes(
            BasicBorderRectangle::FIELD_OFFSETS
                .background()
                .apply_pin(outline),
            BasicBorderRectangle::FIELD_OFFSETS
                .border_color()
                .apply_pin(outline),
        );
        return true;
    }
    if let Some(outline) = ItemRef::downcast_pin::<BorderRectangle>(item) {
        clear_outline_brushes(
            BorderRectangle::FIELD_OFFSETS
                .background()
                .apply_pin(outline),
            BorderRectangle::FIELD_OFFSETS
                .border_color()
                .apply_pin(outline),
        );
        return true;
    }
    false
}

/// Slint 1.18 wraps custom Tooltip content in ToolTipImpl, which lowers uniform rounded borders
/// into BasicBorderRectangle with constant border_width/border_radius. Clear only that first
/// outer wrapper's brushes before painting so HintSurface owns the card surface without corners
/// peeking through or mutating constant properties.
pub fn prepare_tooltips(window: &slint::Window) {
    use i_slint_core::{
        item_tree::{ItemVisitorResult, visit_items},
        window::{WindowInner, WindowKind},
    };
    let window_inner = WindowInner::from_pub(window);
    let popups = window_inner.active_popups();
    if popups.is_empty() {
        return;
    }
    for popup in popups
        .iter()
        .filter(|p| matches!(p.window_kind, WindowKind::ToolTip))
    {
        visit_items(
            &popup.component,
            i_slint_core::item_tree::TraversalOrder::BackToFront,
            |_, item, _, &()| {
                if strip_tooltip_outline(item) {
                    ItemVisitorResult::Abort
                } else {
                    ItemVisitorResult::Continue(())
                }
            },
            (),
        );
    }
}

fn clamp_to_work_area(window: &slint::Window) {
    let Some((rect, work)) = crate::platform::geometry(window) else {
        return;
    };
    if work.width < 160 || work.height < 160 {
        return;
    }
    if rect.width > work.width || rect.height > work.height {
        let w = rect.width.min(work.width).max(1) as u32;
        let h = rect.height.min(work.height).max(1) as u32;
        window.set_size(slint::PhysicalSize::new(w, h));
    }
}

pub fn show(window: &slint::Window) -> Result<(), slint::PlatformError> {
    show_with_clamp(window, true)
}

pub fn show_with_clamp(window: &slint::Window, clamp: bool) -> Result<(), slint::PlatformError> {
    let existed = crate::platform::native_ready(window);
    crate::platform::skip_taskbar(window);
    if existed {
        // Prepare frame attributes and full dirty region before ShowWindow so the very first
        // WM_PAINT presents complete pixels with DWMWCP_ROUND intact and zero style thrash.
        crate::platform::decorate(window);
        mark_full_frame(window);
    }
    crate::platform::show_window(window)?;
    crate::platform::decorate(window);
    if clamp {
        clamp_to_work_area(window);
    }
    invalidate(window);
    Ok(())
}
pub fn has_popup(window: &slint::Window) -> bool {
    i_slint_core::window::WindowInner::from_pub(window)
        .active_popups()
        .iter()
        .any(|p| !matches!(p.window_kind, i_slint_core::window::WindowKind::ToolTip))
}
pub fn close_popups(window: &slint::Window) {
    i_slint_core::window::WindowInner::from_pub(window).close_all_popups();
}

/// Returns true only when `(x, y)` (logical coordinates) hits an interactive item inside an
/// enabled `DragArea` — never scrollbars, text inputs, overlays, popups, or blank areas.
pub fn hit_test_drag_area(window: &slint::Window, x: f32, y: f32) -> bool {
    if has_popup(window) {
        return false;
    }
    use i_slint_core::{
        item_tree::{ItemRc, ItemVisitorResult, TraversalOrder, visit_items},
        items::{DragArea, ItemRef, TextInput, TouchArea, WindowMoveArea},
        lengths::LogicalPoint,
        window::WindowInner,
    };
    let Some(component) = WindowInner::from_pub(window).try_component() else {
        return false;
    };
    let mut hit_drag = false;
    visit_items(
        &component,
        TraversalOrder::FrontToBack,
        |item_tree, item, index, &(pos, in_drag_area)| {
            let item_rc = ItemRc::new(item_tree.clone(), index);
            let geom = item_rc.geometry();
            let contains = geom.contains(pos);
            if !contains && item.as_ref().clips_children() {
                return ItemVisitorResult::SkipChildren;
            }
            let next_pos = pos - geom.origin.to_vector();
            if contains {
                if let Some(touch) = ItemRef::downcast_pin::<TouchArea>(item)
                    && touch.enabled()
                {
                    hit_drag = in_drag_area;
                    return ItemVisitorResult::Abort;
                }
                if let Some(input) = ItemRef::downcast_pin::<TextInput>(item)
                    && input.enabled()
                {
                    hit_drag = false;
                    return ItemVisitorResult::Abort;
                }
                if let Some(move_area) = ItemRef::downcast_pin::<WindowMoveArea>(item)
                    && move_area.enabled()
                {
                    hit_drag = false;
                    return ItemVisitorResult::Abort;
                }
            }
            let next_drag = in_drag_area
                || (contains
                    && ItemRef::downcast_pin::<DragArea>(item).is_some_and(|drag| drag.enabled()));
            ItemVisitorResult::Continue((next_pos, next_drag))
        },
        (LogicalPoint::new(x, y), false),
    );
    hit_drag
}

fn finish_child_show(child: &slint::Window, parent: &slint::Window, scale: ChildScale) {
    crate::platform::skip_taskbar(child);
    crate::platform::decorate(child);
    crate::platform::set_owner(child, parent);
    crate::platform::center_child(child, parent);
    apply_window_scale_with_mode(child, scale.initial, scale.min, false, scale.mode);
    clamp_to_work_area(child);
    crate::platform::center_child(child, parent);
    crate::platform::decorate(child);
    crate::platform::focus(child);
    invalidate(child);
}

fn schedule_child_finish(
    child_adapter: std::rc::Weak<dyn i_slint_core::window::WindowAdapter>,
    parent_adapter: std::rc::Weak<dyn i_slint_core::window::WindowAdapter>,
    scale: ChildScale,
    delay: std::time::Duration,
    attempts_left: u8,
    on_async_ready: impl FnOnce() + 'static,
) {
    slint::Timer::single_shot(delay, move || {
        let (Some(child_adapter_rc), Some(parent_adapter_rc)) =
            (child_adapter.upgrade(), parent_adapter.upgrade())
        else {
            return;
        };
        let child = child_adapter_rc.window();
        let parent = parent_adapter_rc.window();
        if !child.is_visible() {
            return;
        }
        if crate::platform::native_ready(child) {
            finish_child_show(child, parent, scale);
            on_async_ready();
        } else if attempts_left > 0 {
            schedule_child_finish(
                child_adapter,
                parent_adapter,
                scale,
                std::time::Duration::from_millis(16),
                attempts_left - 1,
                on_async_ready,
            );
        }
    });
}

pub fn show_child_with(
    child: &slint::Window,
    parent: &slint::Window,
    scale: ChildScale,
    on_async_ready: impl FnOnce() + 'static,
) -> Result<(), slint::PlatformError> {
    crate::platform::center_child(child, parent);
    crate::platform::set_owner(child, parent);
    show(child)?;
    if crate::platform::native_ready(child) {
        finish_child_show(child, parent, scale);
        return Ok(());
    }
    // Slint's winit backend defers HWND creation until the event loop's next
    // about_to_wait pass, so owner, decoration and foreground must run once it exists.
    use i_slint_core::window::WindowInner;
    let child_adapter = std::rc::Rc::downgrade(&WindowInner::from_pub(child).window_adapter());
    let parent_adapter = std::rc::Rc::downgrade(&WindowInner::from_pub(parent).window_adapter());
    schedule_child_finish(
        child_adapter,
        parent_adapter,
        scale,
        std::time::Duration::ZERO,
        20,
        on_async_ready,
    );
    Ok(())
}

/// Hand an active child's foreground back before hiding it. Otherwise Windows
/// may activate an unrelated window, leaving the owner behind it (and making
/// the next focus/fullscreen policy tick treat closing the child as app loss).
/// Never recall a hidden owner or steal focus when the child is in background.
pub fn close_child(
    child: &slint::Window,
    parent: &slint::Window,
) -> Result<(), slint::PlatformError> {
    let return_focus = parent.is_visible() && crate::platform::window_active(child);
    if return_focus {
        crate::platform::focus(parent);
    }
    child.hide()?;
    if return_focus {
        // Complete the handoff after the native hide has processed activation.
        crate::platform::focus(parent);
        invalidate(parent);
    }
    Ok(())
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Rect {
    pub x: i32,
    pub y: i32,
    pub width: i32,
    pub height: i32,
}

/// Physical screen coordinates throughout, including negative monitor origins.
pub fn centered_position(parent: Rect, child: (i32, i32), work: Rect) -> (i32, i32) {
    let x = parent.x + (parent.width - child.0) / 2;
    let y = parent.y + (parent.height - child.1) / 2;
    (
        x.clamp(work.x, work.x + (work.width - child.0).max(0)),
        y.clamp(work.y, work.y + (work.height - child.1).max(0)),
    )
}

/// Centers a window of physical `size` within `work`, clamped inside `work`.
pub fn work_center_position(size: (i32, i32), work: Rect) -> (i32, i32) {
    centered_position(work, size, work)
}

/// Centers a window of physical `size` on `cursor`, clamped inside the target monitor's `work` area.
pub fn cursor_position(cursor: (i32, i32), size: (i32, i32), work: Rect) -> (i32, i32) {
    let w = size.0.max(1);
    let h = size.1.max(1);
    let x = (cursor.0 - w / 2).clamp(work.x, work.x + (work.width - w).max(0));
    let y = (cursor.1 - h / 2).clamp(work.y, work.y + (work.height - h).max(0));
    (x, y)
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn centers_on_main_window_instead_of_primary_screen() {
        assert_eq!(
            centered_position(
                Rect {
                    x: -1500,
                    y: 180,
                    width: 600,
                    height: 960
                },
                (690, 750),
                Rect {
                    x: -1920,
                    y: 0,
                    width: 1920,
                    height: 1200
                }
            ),
            (-1545, 285)
        );
    }
    #[test]
    fn clamps_to_work_area_near_taskbar_and_removed_screen() {
        assert_eq!(
            centered_position(
                Rect {
                    x: 1800,
                    y: 900,
                    width: 400,
                    height: 640
                },
                (520, 600),
                Rect {
                    x: 0,
                    y: 0,
                    width: 1920,
                    height: 1040
                }
            ),
            (1400, 440)
        );
    }

    #[test]
    fn converts_physical_update_rects_outward_to_logical_bounds() {
        assert_eq!(physical_rect_to_logical(0, 0, 0, 100, 1.5), None);
        assert_eq!(
            physical_rect_to_logical(1, 0, 50, 200, 1.5),
            Some((0., 0., 34., 134.))
        );
        assert_eq!(
            physical_rect_to_logical(-5, -3, 10, 10, 1.25),
            Some((0., 0., 8., 8.))
        );
    }

    #[test]
    fn strips_basic_border_rectangle_tooltip_outline_without_touching_constants() {
        use i_slint_core::{
            Brush, Color, Property, items::BasicBorderRectangle, lengths::LogicalLength,
        };
        use slint::private_unstable_api::re_exports::VRef;

        let theme_bg = std::rc::Rc::pin(Property::new(Brush::SolidColor(Color::from_argb_u8(
            255, 243, 243, 243,
        ))));
        let outline = std::pin::pin!(BasicBorderRectangle::default());
        BasicBorderRectangle::FIELD_OFFSETS
            .background()
            .apply_pin(outline.as_ref())
            .set_binding({
                let theme_bg = theme_bg.clone();
                move || theme_bg.as_ref().get()
            });
        BasicBorderRectangle::FIELD_OFFSETS
            .border_color()
            .apply_pin(outline.as_ref())
            .set(Brush::SolidColor(Color::from_argb_u8(255, 180, 180, 180)));

        let border_width = BasicBorderRectangle::FIELD_OFFSETS
            .border_width()
            .apply_pin(outline.as_ref());
        border_width.set(LogicalLength::new(1.0));
        border_width.set_constant();

        let border_radius = BasicBorderRectangle::FIELD_OFFSETS
            .border_radius()
            .apply_pin(outline.as_ref());
        border_radius.set(LogicalLength::new(4.0));
        border_radius.set_constant();

        let item = VRef::new_pin(outline.as_ref());
        assert!(strip_tooltip_outline(item));
        assert!(strip_tooltip_outline(item));

        // Reactive palette changes must not revive the cleared outline.
        theme_bg
            .as_ref()
            .set(Brush::SolidColor(Color::from_argb_u8(255, 32, 32, 32)));
        assert_eq!(outline.as_ref().background(), Brush::default());
        assert_eq!(outline.as_ref().border_color(), Brush::default());
    }

    #[test]
    fn strips_border_rectangle_tooltip_outline_without_touching_constants() {
        use i_slint_core::{Brush, Color, items::BorderRectangle, lengths::LogicalLength};
        use slint::private_unstable_api::re_exports::VRef;

        let outline = std::pin::pin!(BorderRectangle::default());
        BorderRectangle::FIELD_OFFSETS
            .background()
            .apply_pin(outline.as_ref())
            .set(Brush::SolidColor(Color::from_argb_u8(255, 240, 240, 240)));
        BorderRectangle::FIELD_OFFSETS
            .border_color()
            .apply_pin(outline.as_ref())
            .set(Brush::SolidColor(Color::from_argb_u8(255, 190, 190, 190)));

        let border_width = BorderRectangle::FIELD_OFFSETS
            .border_width()
            .apply_pin(outline.as_ref());
        border_width.set(LogicalLength::new(1.0));
        border_width.set_constant();

        let item = VRef::new_pin(outline.as_ref());
        assert!(strip_tooltip_outline(item));
        assert!(strip_tooltip_outline(item));
        assert_eq!(outline.as_ref().background(), Brush::default());
        assert_eq!(outline.as_ref().border_color(), Brush::default());
    }

    #[test]
    fn effective_scale_and_size_math_clamp_cleanly() {
        assert!((effective_scale_factor(1.0, 100) - 1.0).abs() < 1e-5);
        assert!((effective_scale_factor(1.5, 125) - 1.875).abs() < 1e-5);
        assert!((effective_scale_factor(1.0, 40) - 0.8).abs() < 1e-5);
        assert!((effective_scale_factor(1.0, 300) - 1.75).abs() < 1e-5);
        assert!((effective_scale_factor(f32::NAN, 125) - 1.25).abs() < 1e-5);
        assert!((effective_scale_factor(0.5, 80) - 0.5).abs() < 1e-5);

        let work = Rect {
            x: 0,
            y: 0,
            width: 1920,
            height: 1040,
        };
        assert_eq!(scaled_physical_size(396.0, 540.0, 1.25, work), (495, 675));
        assert_eq!(
            scaled_physical_size(2000.0, 1500.0, 1.5, work),
            (1920, 1040)
        );
        assert_eq!(
            scaled_min_physical_size(320.0, 360.0, 1.25, Some(work)),
            (400, 450)
        );
        assert_eq!(
            scaled_min_physical_size(2000.0, 2000.0, 1.5, Some(work)),
            (1920, 1040)
        );

        assert_eq!(
            recentered_rect(
                Rect {
                    x: 100,
                    y: 100,
                    width: 400,
                    height: 500
                },
                600,
                700,
                work
            ),
            Rect {
                x: 0,
                y: 0,
                width: 600,
                height: 700
            }
        );
        assert_eq!(
            recentered_rect(
                Rect {
                    x: 1600,
                    y: 500,
                    width: 300,
                    height: 400
                },
                500,
                700,
                work
            ),
            Rect {
                x: 1420,
                y: 340,
                width: 500,
                height: 700
            }
        );
    }

    #[test]
    fn damped_transient_scales_and_work_area_fitting_stay_bounded() {
        // 100% UI scale stays identity across all tiers.
        assert!((menu_scale_ratio(1.0) - 1.0).abs() < 1e-5);
        assert!((dropdown_scale_ratio(1.0) - 1.0).abs() < 1e-5);

        // Downscaling guards the legibility floor; upscaling prevents giant menus.
        assert!((menu_scale_ratio(0.80) - 0.92).abs() < 1e-5);
        assert!((menu_scale_ratio(0.90) - 0.955).abs() < 1e-5);
        assert!((menu_scale_ratio(1.20) - 1.09).abs() < 1e-5);
        assert!((menu_scale_ratio(1.50) - 1.225).abs() < 1e-5);
        assert!((menu_scale_ratio(1.75) - 1.24).abs() < 1e-5);

        assert!((dropdown_scale_ratio(0.80) - 0.92).abs() < 1e-5);
        assert!((dropdown_scale_ratio(0.90) - 0.93).abs() < 1e-5);
        assert!((dropdown_scale_ratio(1.20) - 1.14).abs() < 1e-5);
        assert!((dropdown_scale_ratio(1.50) - 1.35).abs() < 1e-5);
        assert!((dropdown_scale_ratio(1.75) - 1.35).abs() < 1e-5);

        // Settings window uses an OS-anchored natural damping curve without dead zones across 80-150%.
        assert!((settings_scale_ratio(1.0) - 1.0).abs() < 1e-5);
        assert!((settings_scale_ratio(0.80) - 0.84).abs() < 1e-5);
        assert!((settings_scale_ratio(0.90) - 0.92).abs() < 1e-5);
        assert!((settings_scale_ratio(1.20) - 1.16).abs() < 1e-5);
        assert!((settings_scale_ratio(1.25) - 1.20).abs() < 1e-5);
        assert!((settings_scale_ratio(1.40) - 1.32).abs() < 1e-5);
        assert!((settings_scale_ratio(1.50) - 1.40).abs() < 1e-5);
        assert!((settings_scale_ratio(1.75) - 1.40).abs() < 1e-5);
        assert!((settings_scale_ratio(f32::NAN) - 1.0).abs() < 1e-5);
        let mut prev_settings_ratio = 0.0f32;
        for pct in (80u16..=150).step_by(5) {
            let ratio = settings_scale_ratio(f32::from(pct) / 100.0);
            assert!(
                ratio > prev_settings_ratio,
                "expected monotonic settings damping at {pct}%: {ratio} <= {prev_settings_ratio}"
            );
            prev_settings_ratio = ratio;
        }

        // 1080p@100% keeps full 150% for Main while Settings stays gently damped.
        let fhd = Rect {
            x: 0,
            y: 0,
            width: 1920,
            height: 1040,
        };
        let hd = Rect {
            x: 0,
            y: 0,
            width: 1366,
            height: 728,
        };
        assert!((effective_scale_factor_for_work(1.0, 150, Some(fhd)) - 1.5).abs() < 1e-5);
        assert!((effective_scale_factor_for_work(1.25, 150, Some(fhd)) - 1.875).abs() < 1e-5);
        assert!((effective_scale_factor_for_work(1.5, 150, Some(fhd)) - 2.25).abs() < 1e-5);
        assert!(
            (effective_scale_factor_for_mode(1.0, 150, Some(fhd), ScaleMode::Damped) - 1.40).abs()
                < 1e-5
        );
        assert!(
            (effective_scale_factor_for_mode(1.5, 150, Some(fhd), ScaleMode::Damped) - 2.10).abs()
                < 1e-5
        );
        assert!(
            (effective_scale_factor_for_mode(1.25, 80, Some(fhd), ScaleMode::Damped) - 1.05).abs()
                < 1e-5
        );
        assert!(
            (effective_scale_factor_for_mode(1.25, 100, Some(hd), ScaleMode::Damped) - 1.25).abs()
                < 1e-5
        );
        let hd_150 = effective_scale_factor_for_work(1.25, 150, Some(hd));
        assert!(hd_150 < 1.875 && hd_150 > 1.5, "hd_150={hd_150}");
        // 100% always equals pure OS scale even on tight displays.
        assert!((effective_scale_factor_for_work(1.5, 100, Some(hd)) - 1.5).abs() < 1e-5);

        // Work-area clamping on height preserves the un-clamped logical height.
        let fhd_150 = Rect {
            x: 0,
            y: 0,
            width: 1920,
            height: 1032,
        };
        let clamped_rect = Rect {
            x: 100,
            y: 0,
            width: 816,
            height: 1032,
        };
        let restored = reconcile_base_logical(
            Some((396.0, 540.0)),
            clamped_rect,
            fhd_150,
            2.06,
            (320.0, 360.0),
        );
        assert!((restored.0 - 396.1).abs() < 0.2);
        assert!((restored.1 - 540.0).abs() < 1e-4);

        // Manual resize below work area updates the stored base logical size.
        let manual_rect = Rect {
            x: 100,
            y: 50,
            width: 900,
            height: 800,
        };
        let resized = reconcile_base_logical(
            Some((396.0, 540.0)),
            manual_rect,
            fhd_150,
            2.0,
            (320.0, 360.0),
        );
        assert!((resized.0 - 450.0).abs() < 1e-4);
        assert!((resized.1 - 400.0).abs() < 1e-4);
    }

    #[test]
    fn cursor_position_centers_on_pointer_and_clamps_to_monitor_work_area() {
        let primary = Rect {
            x: 0,
            y: 0,
            width: 1920,
            height: 1040,
        };
        assert_eq!(cursor_position((960, 520), (400, 540), primary), (760, 250));
        // Near top-left corner clamps inside work area.
        assert_eq!(cursor_position((50, 40), (400, 540), primary), (0, 0));
        // Near bottom-right corner above taskbar clamps inside work area.
        assert_eq!(
            cursor_position((1900, 1020), (400, 540), primary),
            (1520, 500)
        );
        // Secondary monitor with negative origin.
        let left_monitor = Rect {
            x: -1920,
            y: 120,
            width: 1920,
            height: 1080,
        };
        assert_eq!(
            cursor_position((-1000, 600), (400, 540), left_monitor),
            (-1200, 330)
        );
        assert_eq!(
            cursor_position((-1910, 130), (400, 540), left_monitor),
            (-1920, 120)
        );
        // Window larger than work area pins to work origin without panicking.
        let tiny = Rect {
            x: 10,
            y: 20,
            width: 300,
            height: 300,
        };
        assert_eq!(cursor_position((150, 150), (400, 540), tiny), (10, 20));
    }

    #[test]
    fn work_center_position_handles_normal_negative_and_oversized_rects() {
        let primary = Rect {
            x: 0,
            y: 0,
            width: 1920,
            height: 1040,
        };
        assert_eq!(work_center_position((400, 540), primary), (760, 250));

        let left_monitor = Rect {
            x: -1920,
            y: 120,
            width: 1920,
            height: 1080,
        };
        assert_eq!(work_center_position((600, 700), left_monitor), (-1260, 310));

        let tiny = Rect {
            x: 10,
            y: 20,
            width: 300,
            height: 300,
        };
        assert_eq!(work_center_position((500, 700), tiny), (10, 20));
    }

    #[test]
    fn initial_child_logical_size_respects_scale_mode() {
        let (dw, dh) = initial_child_logical_size((520.0, 400.0), 120, ScaleMode::Damped);
        assert!((dw - 603.2).abs() < 1e-3);
        assert!((dh - 464.0).abs() < 1e-3);

        let (fw, fh) = initial_child_logical_size((520.0, 400.0), 120, ScaleMode::Full);
        assert!((fw - 624.0).abs() < 1e-4);
        assert!((fh - 480.0).abs() < 1e-4);
    }

    #[test]
    fn dpi_changed_physical_size_preserves_logical_size_and_clamps_to_work() {
        let fhd = Rect {
            x: 0,
            y: 0,
            width: 1920,
            height: 1040,
        };
        // 100% -> 150% OS DPI at 120% UI scale (1.2 -> 1.8)
        assert_eq!(
            dpi_changed_physical_size((480, 600), 1.2, 1.8, (320.0, 360.0), Some(fhd)),
            (720, 900)
        );
        // 150% -> 100% OS DPI at 120% UI scale (1.8 -> 1.2)
        assert_eq!(
            dpi_changed_physical_size((720, 900), 1.8, 1.2, (320.0, 360.0), Some(fhd)),
            (480, 600)
        );
        // Work-area clamp on small display
        let hd = Rect {
            x: 0,
            y: 0,
            width: 1366,
            height: 728,
        };
        assert_eq!(
            dpi_changed_physical_size((800, 900), 1.0, 2.0, (320.0, 360.0), Some(hd)),
            (1366, 728)
        );
    }

    #[test]
    fn reconcile_base_logical_ignores_transient_tiny_rects() {
        let normal_work = Rect {
            x: 0,
            y: 0,
            width: 1920,
            height: 1040,
        };
        let normal_rect = Rect {
            x: 100,
            y: 100,
            width: 840,
            height: 1000,
        };
        // Minimized / zero-sized window rect does not overwrite stored size.
        let preserved = reconcile_base_logical(
            Some((420.0, 560.0)),
            Rect {
                x: -32000,
                y: -32000,
                width: 160,
                height: 28,
            },
            normal_work,
            1.5,
            (320.0, 360.0),
        );
        assert!((preserved.0 - 420.0).abs() < 1e-4);
        assert!((preserved.1 - 560.0).abs() < 1e-4);

        // Tiny / collapsed work area during display switch does not overwrite stored size.
        let preserved_work = reconcile_base_logical(
            Some((420.0, 560.0)),
            normal_rect,
            Rect {
                x: 0,
                y: 0,
                width: 100,
                height: 100,
            },
            1.5,
            (320.0, 360.0),
        );
        assert!((preserved_work.0 - 420.0).abs() < 1e-4);
        assert!((preserved_work.1 - 560.0).abs() < 1e-4);

        // Stored size below min_logical is still floored to min_logical.
        let floored = reconcile_base_logical(
            Some((200.0, 250.0)),
            Rect {
                x: 0,
                y: 0,
                width: 0,
                height: 0,
            },
            normal_work,
            1.0,
            (320.0, 360.0),
        );
        assert!((floored.0 - 320.0).abs() < 1e-4);
        assert!((floored.1 - 360.0).abs() < 1e-4);
    }

    #[test]
    fn initial_child_logical_size_for_work_fits_target_display_and_mode() {
        let fhd = Rect {
            x: 0,
            y: 0,
            width: 1920,
            height: 1040,
        };
        assert_eq!(
            initial_child_logical_size_for_work(
                (430.0, 510.0),
                1.0,
                100,
                Some(fhd),
                ScaleMode::Full
            ),
            (430.0, 510.0)
        );
        assert_eq!(
            initial_child_logical_size_for_work(
                (430.0, 510.0),
                1.0,
                125,
                Some(fhd),
                ScaleMode::Full
            ),
            (538.0, 638.0)
        );
        assert_eq!(
            initial_child_logical_size_for_work(
                (520.0, 400.0),
                1.0,
                125,
                Some(fhd),
                ScaleMode::Damped
            ),
            (624.0, 480.0)
        );

        // 1080p@150% OS DPI with 150% UI scale clamps EditorWindow height inside work area.
        let fhd_150 = Rect {
            x: 0,
            y: 0,
            width: 1920,
            height: 1032,
        };
        let (cw, ch) = initial_child_logical_size_for_work(
            (430.0, 510.0),
            1.5,
            150,
            Some(fhd_150),
            ScaleMode::Full,
        );
        assert!((cw * 1.5 - 968.0).abs() < 1e-2);
        assert!((ch * 1.5 - 1032.0).abs() < 1e-2);

        // Compact 1366x728@125% display at 150% UI scale keeps both axes within work area.
        let hd = Rect {
            x: 0,
            y: 0,
            width: 1366,
            height: 728,
        };
        let (hw, hh) = initial_child_logical_size_for_work(
            (430.0, 510.0),
            1.25,
            150,
            Some(hd),
            ScaleMode::Full,
        );
        assert!((hw * 1.25).round() <= 1366.0);
        assert!((hh * 1.25).round() <= 728.0);

        // Missing or transient tiny work area falls back to mode scaling without clamping to 0.
        let tiny = Rect {
            x: 0,
            y: 0,
            width: 100,
            height: 100,
        };
        assert_eq!(
            initial_child_logical_size_for_work((520.0, 400.0), 1.5, 120, None, ScaleMode::Damped),
            initial_child_logical_size((520.0, 400.0), 120, ScaleMode::Damped)
        );
        assert_eq!(
            initial_child_logical_size_for_work(
                (430.0, 510.0),
                1.5,
                120,
                Some(tiny),
                ScaleMode::Full
            ),
            initial_child_logical_size((430.0, 510.0), 120, ScaleMode::Full)
        );
    }

    #[test]
    fn pre_resize_min_physical_size_never_exceeds_current_and_floors_at_one() {
        // Growing window keeps pre-resize min bounded by current size so set_min_inner_size
        // never triggers a premature intermediate resize.
        assert_eq!(
            pre_resize_min_physical_size((430, 510), (475, 525)),
            (430, 510)
        );
        // Shrinking window lowers min ahead of resize so OS does not block shrinking.
        assert_eq!(
            pre_resize_min_physical_size((645, 765), (380, 420)),
            (380, 420)
        );
        // Mixed axes clamp independently.
        assert_eq!(
            pre_resize_min_physical_size((400, 600), (480, 420)),
            (400, 420)
        );
        // Degenerate inputs still satisfy the >= 1 physical pixel invariant.
        assert_eq!(pre_resize_min_physical_size((0, 0), (0, 100)), (1, 1));
    }
}
