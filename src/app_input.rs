// Winit window event hooks, IME composition guard, and keyboard navigation bindings.
use super::*;

pub(super) struct KeyAction<'a> {
    pub(super) logical: &'a slint::winit_030::winit::keyboard::Key,
    pub(super) physical: slint::winit_030::winit::keyboard::PhysicalKey,
    pub(super) modifiers: slint::winit_030::winit::keyboard::ModifiersState,
}

pub(super) fn type_search_char<'a>(key: &'a KeyAction<'a>) -> Option<&'a str> {
    if key.modifiers.control_key() || key.modifiers.alt_key() || key.modifiers.super_key() {
        return None;
    }
    let slint::winit_030::winit::keyboard::Key::Character(text) = key.logical else {
        return None;
    };
    if text.is_empty() || text.chars().any(|c| c.is_control() || c.is_whitespace()) {
        return None;
    }
    Some(text.as_str())
}

fn apply_common_winit_event(
    window: &slint::Window,
    event: &slint::winit_030::winit::event::WindowEvent,
    events: &EventSink,
    full_frame_pending: &mut bool,
    modifiers: &mut slint::winit_030::winit::keyboard::ModifiersState,
    scale: ((f32, f32), windowing::ScaleMode),
    main: Option<&slint::Weak<MainWindow>>,
) -> Option<slint::winit_030::EventResult> {
    let (min_logical, scale_mode) = scale;
    use slint::winit_030::{EventResult, winit::event::WindowEvent};
    match event {
        WindowEvent::ModifiersChanged(value) => *modifiers = value.state(),
        WindowEvent::ThemeChanged(_) => {
            events.send(AppEvent::ThemeChanged);
            return Some(EventResult::PreventDefault);
        }
        WindowEvent::Resized(_) => {
            windowing::close_popups(window);
            platform::refresh_geometry(window);
            *full_frame_pending = true;
        }
        WindowEvent::ScaleFactorChanged {
            scale_factor,
            inner_size_writer,
        } => {
            platform::refresh_geometry(window);
            *full_frame_pending = true;
            if std::env::var_os("SLINT_SCALE_FACTOR").is_none() {
                let dock_ui = main.and_then(slint::Weak::upgrade);
                // When the main launcher is collapsed or sliding at a docked edge, >50% of the
                // off-screen HWND can protrude onto an adjacent monitor with a different DPI.
                // Never adopt the neighboring monitor's scale factor; let App reconcile against
                // the authoritative DockAnchor monitor instead.
                if let Some(ui) = dock_ui.as_ref()
                    && ui.get_dock_edge() >= 0
                    && ui.get_edge_progress() > 0.01
                {
                    events.send(AppEvent::DockMonitorSync);
                    return Some(EventResult::PreventDefault);
                }
                let old_sf = window.scale_factor().max(0.5);
                let geom = platform::geometry(window);
                let current_phys = geom
                    .map(|(r, _)| (r.width.max(1) as u32, r.height.max(1) as u32))
                    .unwrap_or_else(|| {
                        let s = platform::surface_size(window);
                        (s.width.max(1), s.height.max(1))
                    });
                let work = geom.map(|(_, w)| w);
                let eff = windowing::effective_scale_factor_for_mode(
                    *scale_factor as f32,
                    windowing::ui_scale_percent(),
                    work,
                    scale_mode,
                );
                let dock = dock_ui.and_then(|ui| {
                    use raptim::docking::Edge;
                    let edge = Edge::from_id(ui.get_dock_edge().try_into().ok()?)?;
                    Some((edge, (ui.get_dock_overhang() * old_sf).round() as u32))
                });
                let old_pad = dock.map_or((0, 0), |(edge, pad)| edge.pad_axes(pad));
                let (visible_w, visible_h) = windowing::dpi_changed_physical_size(
                    (
                        current_phys.0.saturating_sub(old_pad.0),
                        current_phys.1.saturating_sub(old_pad.1),
                    ),
                    old_sf,
                    eff,
                    min_logical,
                    work,
                );
                let (min_w, min_h) =
                    windowing::scaled_min_physical_size(min_logical.0, min_logical.1, eff, work);
                let new_pad = dock.map_or((0, 0), |(edge, _)| {
                    edge.pad_axes(raptim::docking::overhang_px(*scale_factor as f32) as u32)
                });
                let (target_w, target_h) = (visible_w + new_pad.0, visible_h + new_pad.1);
                let (min_w, min_h) = (min_w + new_pad.0, min_h + new_pad.1);
                let pre_min = windowing::pre_resize_min_physical_size(current_phys, (min_w, min_h));
                platform::set_min_physical_size(window, pre_min.0, pre_min.1);
                let mut inner_size_writer = inner_size_writer.clone();
                let _ = inner_size_writer.request_inner_size(
                    slint::winit_030::winit::dpi::PhysicalSize::new(target_w, target_h),
                );
                windowing::close_popups(window);
                window.dispatch_event(slint::platform::WindowEvent::ScaleFactorChanged {
                    scale_factor: eff,
                });
                let cur_adapter = window.size();
                if cur_adapter.width > 0 && cur_adapter.height > 0 {
                    windowing::sync_logical_size(
                        window,
                        cur_adapter.width,
                        cur_adapter.height,
                        eff,
                    );
                } else {
                    windowing::sync_logical_size(window, target_w, target_h, eff);
                }
                if pre_min != (min_w, min_h) {
                    let weak = Rc::downgrade(
                        &i_slint_core::window::WindowInner::from_pub(window).window_adapter(),
                    );
                    slint::Timer::single_shot(Duration::ZERO, move || {
                        if let Some(adapter) = weak.upgrade() {
                            platform::set_min_physical_size(adapter.window(), min_w, min_h);
                        }
                    });
                }
                windowing::invalidate(window);
                if let Some((edge, _)) = dock {
                    events.send(AppEvent::DockDpiChanged(
                        edge,
                        visible_w,
                        visible_h,
                        *scale_factor as f32,
                    ));
                }
                events.send(AppEvent::ScaleChanged);
                return Some(EventResult::PreventDefault);
            }
        }
        WindowEvent::Occluded(false) => {
            *full_frame_pending = true;
        }
        WindowEvent::RedrawRequested => {
            windowing::prepare_tooltips(window);
            if *full_frame_pending {
                if platform::surface_paintable(window) {
                    *full_frame_pending = false;
                    platform::clear_os_dirty(window);
                    windowing::mark_full_frame(window);
                }
            } else if let Some(dirty) = platform::take_os_dirty(window) {
                match dirty {
                    platform::OsDirty::Full => windowing::mark_full_frame(window),
                    platform::OsDirty::Rect {
                        left,
                        top,
                        right,
                        bottom,
                    } => windowing::mark_physical_rect(window, left, top, right, bottom),
                }
            }
        }
        _ => {}
    }
    None
}

fn apply_ime_signal(
    composition: &mut raptim::gestures::CompositionGuard,
    value: &slint::winit_030::winit::event::Ime,
) -> bool {
    use raptim::gestures::ImeSignal;
    use slint::winit_030::winit::event::Ime;
    let signal = match value {
        Ime::Preedit(_, cursor) => ImeSignal::Preedit {
            has_cursor: cursor.is_some(),
        },
        Ime::Commit(_) => ImeSignal::Commit,
        Ime::Enabled | Ime::Disabled => ImeSignal::Disabled,
    };
    composition.apply(signal)
}

pub(super) fn install_keys(
    window: &slint::Window,
    events: EventSink,
    action: impl Fn(&KeyAction) -> bool + 'static,
    event_action: impl Fn(&slint::winit_030::winit::event::WindowEvent) + 'static,
    compose_sink: impl Fn(bool) + 'static,
    drag_guard: Option<slint::Weak<MainWindow>>,
) {
    use slint::winit_030::{
        EventResult, WinitWindowAccessor,
        winit::{
            event::{ElementState, WindowEvent},
            keyboard::{Key, ModifiersState, NamedKey},
        },
    };
    let guard_drag = drag_guard.is_some();
    let min_logical = if guard_drag {
        (320.0, 360.0)
    } else {
        app_editor::EDITOR_MIN_LOGICAL
    };
    let mut gesture = raptim::gestures::DragGuard::default();
    let mut pointer = (0., 0.);
    let mut wheel_accum = 0.0f64;
    // Force a full repaint on the first RedrawRequested after register_window; Slint's
    // ShownFirstTime pre-renders before ShowWindow, which DWM discards on Windows.
    let mut full_frame_pending = true;
    let mut composition = raptim::gestures::CompositionGuard::default();
    let mut modifiers = ModifiersState::empty();
    let mut launcher = platform::LauncherProbe::default();
    window.on_winit_window_event(move |window, event| {
        if guard_drag {
            launcher.ensure(window);
        }
        event_action(event);
        if guard_drag {
            use slint::winit_030::winit::event::MouseButton;
            match event {
                WindowEvent::CursorMoved { position, .. } => {
                    let p = position.to_logical::<f64>(window.scale_factor() as f64);
                    pointer = (p.x, p.y);
                    if let Some(ui) = drag_guard.as_ref().and_then(|weak| weak.upgrade())
                        && ui.get_dragged_item() > 0
                    {
                        ui.set_drag_x(p.x as f32);
                        ui.set_drag_y(p.y as f32);
                    }
                    if gesture.suppress_move(pointer, Instant::now()) {
                        return EventResult::PreventDefault;
                    }
                }
                WindowEvent::MouseInput {
                    state,
                    button: MouseButton::Left,
                    ..
                } => {
                    if *state == ElementState::Released
                        && let Some(ui) = drag_guard.as_ref().and_then(|weak| weak.upgrade())
                    {
                        ui.set_dragged_item(0);
                        ui.set_drag_y(-1.);
                    }
                    let top = drag_guard
                        .as_ref()
                        .and_then(|w| w.upgrade())
                        .map_or(34., |ui| {
                            34. + if ui.get_dock_top() {
                                f64::from(ui.get_dock_overhang())
                            } else {
                                0.
                            }
                        });
                    if *state == ElementState::Pressed
                        && pointer.1 >= top
                        && windowing::hit_test_drag_area(window, pointer.0 as f32, pointer.1 as f32)
                    {
                        gesture.press(pointer, Instant::now());
                    } else if *state == ElementState::Released && gesture.release() {
                        window.dispatch_event(slint::platform::WindowEvent::PointerExited);
                    }
                }
                WindowEvent::Focused(false) | WindowEvent::CursorLeft { .. } => {
                    if let Some(ui) = drag_guard.as_ref().and_then(|weak| weak.upgrade()) {
                        ui.set_drag_y(-1.);
                    }
                    gesture.reset();
                    wheel_accum = 0.0;
                }
                WindowEvent::MouseWheel { delta, .. } => {
                    if let Some(ui) = drag_guard.as_ref().and_then(|w| w.upgrade())
                        && !ui.get_interacting()
                        && ui.get_inline_kind() == 0
                        && !windowing::has_popup(window)
                    {
                        use slint::winit_030::winit::event::MouseScrollDelta;
                        let inset_top = if ui.get_dock_top() {
                            f64::from(ui.get_dock_overhang())
                        } else {
                            0.0
                        };
                        let inset_left = if ui.get_dock_left() {
                            f64::from(ui.get_dock_overhang())
                        } else {
                            0.0
                        };
                        let group_bottom = inset_top
                            + if ui.get_group_bar_overflow() {
                                75.0
                            } else {
                                69.0
                            };
                        let over_groups = pointer.1 >= inset_top + 34.0 && pointer.1 < group_bottom;
                        // When wheel tab-switching is off, scrolling over an overflowing group bar
                        // pans the horizontal group strip directly instead of dropping the wheel event.
                        if over_groups
                            && !modifiers.control_key()
                            && !ui.get_wheel_switch_tabs()
                            && ui.get_group_bar_overflow()
                        {
                            let px = match delta {
                                MouseScrollDelta::LineDelta(x, y) => {
                                    raptim::session::horizontal_wheel_delta(*x, *y, 48.0)
                                }
                                MouseScrollDelta::PixelDelta(pos) => {
                                    let sf = window.scale_factor().max(0.5);
                                    raptim::session::horizontal_wheel_delta(
                                        pos.x as f32 / sf,
                                        pos.y as f32 / sf,
                                        1.0,
                                    )
                                }
                            };
                            if px.abs() > 0.01 {
                                ui.invoke_scroll_groups_by(px);
                                return EventResult::PreventDefault;
                            }
                            return EventResult::Propagate;
                        }
                        if ui.get_wheel_switch_tabs() || modifiers.control_key() {
                            let step = match delta {
                                MouseScrollDelta::LineDelta(_, y) => {
                                    wheel_accum = 0.0;
                                    if *y > 0.0 {
                                        -1
                                    } else if *y < 0.0 {
                                        1
                                    } else {
                                        0
                                    }
                                }
                                MouseScrollDelta::PixelDelta(pos) => {
                                    wheel_accum += pos.y;
                                    if wheel_accum >= 32.0 {
                                        wheel_accum = 0.0;
                                        -1
                                    } else if wheel_accum <= -32.0 {
                                        wheel_accum = 0.0;
                                        1
                                    } else {
                                        0
                                    }
                                }
                            };
                            if step != 0 {
                                if modifiers.control_key() {
                                    if !ui.get_list_view()
                                        && pointer.1 >= group_bottom
                                        && (ui.get_hide_category_rail()
                                            || pointer.0 >= inset_left + 76.0)
                                    {
                                        let size = (ui.get_icon_size() - step).clamp(0, 2);
                                        if size != ui.get_icon_size() {
                                            ui.invoke_view_change(size);
                                        }
                                        return EventResult::PreventDefault;
                                    }
                                    return EventResult::Propagate;
                                }
                                if over_groups {
                                    events.send(AppEvent::StepGroup(step));
                                    return EventResult::PreventDefault;
                                }
                                if !ui.get_hide_category_rail()
                                    && pointer.1 >= group_bottom
                                    && pointer.0 >= inset_left
                                    && pointer.0 < inset_left + 76.0
                                {
                                    events.send(AppEvent::StepCategory(step));
                                    return EventResult::PreventDefault;
                                }
                            }
                        }
                    }
                }
                _ => {}
            }
        }
        if let Some(result) = apply_common_winit_event(
            window,
            event,
            &events,
            &mut full_frame_pending,
            &mut modifiers,
            (min_logical, windowing::ScaleMode::Full),
            drag_guard.as_ref(),
        ) {
            return result;
        }
        match event {
            WindowEvent::Ime(value) => {
                compose_sink(apply_ime_signal(&mut composition, value));
            }
            WindowEvent::KeyboardInput { event, .. } if event.state == ElementState::Pressed => {
                if composition.active() {
                    // Enter belongs to the candidate window while composing; characters must
                    // still reach the focused editor, which is the only commit-text channel.
                    return if matches!(event.logical_key, Key::Named(NamedKey::Enter)) {
                        EventResult::PreventDefault
                    } else {
                        EventResult::Propagate
                    };
                }
                if windowing::has_popup(window) {
                    return EventResult::Propagate;
                }
                if action(&KeyAction {
                    logical: &event.logical_key,
                    physical: event.physical_key,
                    modifiers,
                }) {
                    return EventResult::PreventDefault;
                }
            }
            _ => {}
        }
        EventResult::Propagate
    });
}

pub(super) fn install_settings_keys(ui: &SettingsWindow, events: EventSink) {
    use slint::winit_030::{
        EventResult, WinitWindowAccessor,
        winit::{
            event::{ElementState, WindowEvent},
            keyboard::{Key, NamedKey, PhysicalKey},
        },
    };
    let weak = ui.as_weak();
    let mut modifiers = slint::winit_030::winit::keyboard::ModifiersState::empty();
    let mut composition = raptim::gestures::CompositionGuard::default();
    let mut full_frame_pending = true;
    ui.window().on_winit_window_event(move |window, event| {
        if let Some(result) = apply_common_winit_event(
            window,
            event,
            &events,
            &mut full_frame_pending,
            &mut modifiers,
            (
                app_settings::SETTINGS_MIN_LOGICAL,
                windowing::ScaleMode::Damped,
            ),
            None,
        ) {
            return result;
        }
        match event {
            WindowEvent::Ime(value) => {
                let active = apply_ime_signal(&mut composition, value);
                if let Some(ui) = weak.upgrade() {
                    ui.set_composing(active);
                }
            }
            WindowEvent::KeyboardInput { event, .. } if event.state == ElementState::Pressed => {
                if let Some(ui) = weak.upgrade() {
                    if ui.get_recording_hotkey() || ui.get_recording_pin_shortcut() {
                        // A key pressed while composing belongs to the input method, not to the
                        // shortcut being recorded.
                        if composition.active() {
                            return EventResult::PreventDefault;
                        }
                        let is_pin = ui.get_recording_pin_shortcut();
                        if event.logical_key == Key::Named(NamedKey::Escape) {
                            if is_pin {
                                ui.invoke_captured_pin_shortcut("".into());
                            } else {
                                ui.invoke_captured_hotkey("".into());
                            }
                            return EventResult::PreventDefault;
                        }
                        let name = match event.physical_key {
                            PhysicalKey::Code(code) => {
                                let code_str = format!("{code:?}");
                                if is_pin {
                                    raptim::hotkey::physical_key_name(&code_str, false)
                                } else {
                                    raptim::hotkey::physical_name(&code_str)
                                }
                            }
                            _ => None,
                        };
                        let Some(name) = name else {
                            return EventResult::PreventDefault;
                        };
                        // Query at keydown as well: some layouts consume Alt/Ctrl modifier events.
                        let native_modifiers = platform::key_modifiers();
                        let mut parts = vec![];
                        if modifiers.control_key() || native_modifiers & 2 != 0 {
                            parts.push("Ctrl".to_string());
                        }
                        if modifiers.alt_key() || native_modifiers & 1 != 0 {
                            parts.push("Alt".to_string());
                        }
                        if modifiers.shift_key() || native_modifiers & 4 != 0 {
                            parts.push("Shift".to_string());
                        }
                        if modifiers.super_key() || native_modifiers & 8 != 0 {
                            parts.push("Win".to_string());
                        }
                        parts.push(name);
                        let captured = parts.join("+");
                        if is_pin {
                            ui.invoke_captured_pin_shortcut(captured.into());
                        } else {
                            ui.invoke_captured_hotkey(captured.into());
                        }
                        return EventResult::PreventDefault;
                    }
                    if !composition.active()
                        && modifiers.control_key()
                        && !modifiers.alt_key()
                        && !modifiers.super_key()
                        && !ui.get_legal_open()
                        && !ui.get_restore_confirm()
                        && let Key::Character(c) = &event.logical_key
                    {
                        if matches!(c.as_str(), "=" | "+") {
                            events.send(AppEvent::StepUiScale(1));
                            return EventResult::PreventDefault;
                        }
                        if c.as_str() == "-" {
                            events.send(AppEvent::StepUiScale(-1));
                            return EventResult::PreventDefault;
                        }
                        if c.as_str() == "0" {
                            events.send(AppEvent::StepUiScale(0));
                            return EventResult::PreventDefault;
                        }
                    }
                    if !composition.active()
                        && event.logical_key == Key::Named(NamedKey::Escape)
                        && !windowing::has_popup(window)
                    {
                        if ui.get_legal_open() {
                            ui.set_legal_open(false);
                        } else if ui.get_restore_confirm() {
                            ui.invoke_cancel_restore();
                        } else {
                            ui.invoke_cancel();
                        }
                        return EventResult::PreventDefault;
                    }
                }
            }
            _ => {}
        }
        EventResult::Propagate
    });
}

pub(super) fn bind_main_input(main: &MainWindow, events: EventSink) {
    let weak = main.as_weak();
    let step_events = events.clone();
    let window_events = events.clone();
    let compose_weak = main.as_weak();
    install_keys(
        main.window(),
        events,
        move |key| {
            use slint::winit_030::winit::keyboard::{Key, NamedKey};
            let Some(ui) = weak.upgrade() else {
                return false;
            };
            let control = key.modifiers.control_key();
            let shift = key.modifiers.shift_key();
            let alt = key.modifiers.alt_key();
            let super_key = key.modifiers.super_key();

            if ui.get_discover_open() || ui.get_broken_open() {
                if key.logical == &Key::Named(NamedKey::Escape) {
                    ui.invoke_escape();
                    return true;
                }
                return false;
            }
            if ui.get_batch_target_open() || ui.get_batch_confirm() {
                if key.logical == &Key::Named(NamedKey::Escape) {
                    ui.invoke_escape();
                    return true;
                }
                return control
                    && matches!(
                        key.logical,
                        Key::Character(c) if c.eq_ignore_ascii_case("a") || c.eq_ignore_ascii_case("f")
                    );
            }
            if ui.get_collection_delete()
                || ui.get_confirm_delete()
                || ui.get_confirm_link_open()
                || ui.get_confirm_action_open()
                || ui.get_relocate_open()
                || ui.get_conversion_open()
            {
                if key.logical == &Key::Named(NamedKey::Escape) {
                    ui.invoke_escape();
                    return true;
                }
                return false;
            }
            if key.logical == &Key::Named(NamedKey::Escape) {
                ui.invoke_escape();
                return true;
            }
            if control
                && !alt
                && !super_key
                && ui.get_inline_kind() == 0
                && matches!(key.logical, Key::Character(c) if c.eq_ignore_ascii_case("f"))
            {
                ui.invoke_focus_search();
                return true;
            }
            if control
                && !alt
                && !super_key
                && matches!(key.logical, Key::Character(c) if c.eq_ignore_ascii_case("a"))
                && ui.get_batch_mode()
                && !ui.get_search_focused()
                && ui.get_inline_kind() == 0
                && !ui.get_more_open()
            {
                if !ui.get_batch_all_selected() {
                    ui.invoke_batch_all();
                }
                return true;
            }
            if control
                && !alt
                && !super_key
                && matches!(key.logical, Key::Character(c) if c.eq_ignore_ascii_case("n"))
                && ui.get_inline_kind() == 0
                && !ui.get_batch_mode()
                && !ui.get_search_focused()
            {
                ui.invoke_add();
                return true;
            }
            if control
                && !alt
                && !super_key
                && matches!(key.logical, Key::Character(c) if c.as_str() == ",")
                && ui.get_inline_kind() == 0
            {
                ui.invoke_settings();
                return true;
            }
            if control
                && !alt
                && !super_key
                && ui.get_inline_kind() == 0
                && let Key::Character(c) = key.logical
            {
                if matches!(c.as_str(), "=" | "+") {
                    step_events.send(AppEvent::StepUiScale(1));
                    return true;
                }
                if c.as_str() == "-" {
                    step_events.send(AppEvent::StepUiScale(-1));
                    return true;
                }
                if c.as_str() == "0" {
                    step_events.send(AppEvent::StepUiScale(0));
                    return true;
                }
            }
            if control
                && !alt
                && !super_key
                && key.logical == &Key::Named(NamedKey::Tab)
                && ui.get_inline_kind() == 0
                && !ui.get_batch_mode()
                && !ui.get_search_open()
            {
                let delta = if shift { -1 } else { 1 };
                if ui.get_hide_category_rail() {
                    step_events.send(AppEvent::StepGroup(delta));
                } else {
                    step_events.send(AppEvent::StepCategory(delta));
                }
                return true;
            }
            if ui.get_inline_kind() != 0 {
                return false;
            }
            let non_grid = ui.get_non_grid_control_focused();
            if ui.get_search_open() {
                if !non_grid
                    && matches!(
                        key.logical,
                        Key::Named(NamedKey::ArrowUp | NamedKey::ArrowDown)
                    )
                {
                    let items = ui.get_results();
                    let count = items.row_count();
                    if count == 0 {
                        return true;
                    }
                    let current = (0..count).find(|i| {
                        items
                            .row_data(*i)
                            .is_some_and(|item| item.id == ui.get_selected_id())
                    });
                    let next = if key.logical == &Key::Named(NamedKey::ArrowDown) {
                        current.map_or(0, |i| (i + 1).min(count - 1))
                    } else {
                        current.map_or(count - 1, |i| i.saturating_sub(1))
                    };
                    if let Some(item) = items.row_data(next) {
                        ui.set_selected_id(item.id);
                        ui.invoke_reveal_result(next as i32);
                    }
                    return true;
                }
                if ui.get_batch_mode() {
                    if !non_grid
                        && !ui.get_search_focused()
                        && !control
                        && !alt
                        && !shift
                        && ui.get_selected_id() != 0
                        && (matches!(key.logical, Key::Named(NamedKey::Enter | NamedKey::Space))
                            || matches!(key.logical, Key::Character(c) if c.as_str() == " "))
                    {
                        ui.invoke_launch(ui.get_selected_id());
                        return true;
                    }
                    return false;
                }
                if !non_grid
                    && key.logical == &Key::Named(NamedKey::Enter)
                    && ui.get_selected_id() != 0
                {
                    if shift && !control && !alt {
                        ui.invoke_item_action(ui.get_selected_id(), 3);
                        return true;
                    }
                    if alt && !control && !shift {
                        ui.invoke_edit(ui.get_selected_id());
                        return true;
                    }
                    if !ui.get_search_focused() && !control && !alt && !shift {
                        ui.invoke_launch(ui.get_selected_id());
                        return true;
                    }
                }
                if !non_grid
                    && !control
                    && !alt
                    && !shift
                    && key.logical == &Key::Named(NamedKey::F2)
                    && ui.get_selected_id() != 0
                {
                    ui.invoke_edit(ui.get_selected_id());
                    return true;
                }
                return false;
            }

            if matches!(
                key.logical,
                Key::Named(
                    NamedKey::ArrowLeft
                        | NamedKey::ArrowRight
                        | NamedKey::ArrowUp
                        | NamedKey::ArrowDown
                        | NamedKey::Home
                        | NamedKey::End
                )
            ) && !control
                && !alt
            {
                if ui.get_items().row_count() == 0 {
                    return false;
                }
                let dir = match key.logical {
                    Key::Named(NamedKey::ArrowRight) => raptim::session::GridNav::Right,
                    Key::Named(NamedKey::ArrowLeft) => raptim::session::GridNav::Left,
                    Key::Named(NamedKey::ArrowDown) => raptim::session::GridNav::Down,
                    Key::Named(NamedKey::ArrowUp) => raptim::session::GridNav::Up,
                    Key::Named(NamedKey::Home) => raptim::session::GridNav::Home,
                    _ => raptim::session::GridNav::End,
                };
                step_events.send(AppEvent::NavigateGrid(dir));
                return true;
            }

            if ui.get_batch_mode() {
                if !non_grid
                    && matches!(key.logical, Key::Named(NamedKey::Space | NamedKey::Enter))
                    && !control
                    && !alt
                    && ui.get_selected_id() != 0
                {
                    ui.invoke_launch(ui.get_selected_id());
                    return true;
                }
                return false;
            }

            if !non_grid && ui.get_selected_id() != 0 {
                if key.logical == &Key::Named(NamedKey::Enter) {
                    if shift && !control && !alt {
                        ui.invoke_item_action(ui.get_selected_id(), 3);
                        return true;
                    }
                    if alt && !control && !shift {
                        ui.invoke_edit(ui.get_selected_id());
                        return true;
                    }
                    if !control && !alt && !shift {
                        ui.invoke_launch(ui.get_selected_id());
                        return true;
                    }
                }
                if key.logical == &Key::Named(NamedKey::F2) && !control && !alt && !shift {
                    ui.invoke_edit(ui.get_selected_id());
                    return true;
                }
                if key.logical == &Key::Named(NamedKey::Delete) && !control && !alt && !shift {
                    let items = ui.get_items();
                    let found = (0..items.row_count()).find_map(|i| {
                        items
                            .row_data(i)
                            .filter(|item| item.id == ui.get_selected_id())
                    });
                    let Some(item) = found else {
                        return true;
                    };
                    if item.linked || item.name.is_empty() {
                        return true;
                    }
                    ui.set_delete_item_id(ui.get_selected_id());
                    ui.set_delete_name(item.name);
                    ui.set_inline_error("".into());
                    ui.set_confirm_delete(true);
                    return true;
                }
            }

            if ui.get_pin_shortcut_enabled()
                && !ui.get_more_open()
                && (!non_grid || control || alt || super_key)
                && let slint::winit_030::winit::keyboard::PhysicalKey::Code(code) = key.physical
                && let Some(key_name) =
                    raptim::hotkey::physical_key_name(&format!("{code:?}"), false)
                && let Ok(shortcut) =
                    raptim::hotkey::parse_pin_shortcut(&ui.get_pin_shortcut_text())
                && shortcut.matches(&key_name, control, alt, shift, super_key)
            {
                ui.set_pinned(!ui.get_pinned());
                ui.invoke_pin_changed();
                return true;
            }

            if ui.get_type_to_search()
                && !ui.get_more_open()
                && let Some(ch) = type_search_char(key)
            {
                ui.invoke_start_type_search(ch.into());
                return true;
            }
            false
        },
        move |event| {
            use slint::winit_030::winit::event::WindowEvent;
            match event {
                WindowEvent::Moved(_) => window_events.send(AppEvent::WindowMoved),
                WindowEvent::Focused(_) | WindowEvent::Resized(_) => {
                    window_events.send(AppEvent::WindowInteraction);
                }
                _ => {}
            }
        },
        move |active| {
            if let Some(ui) = compose_weak.upgrade() {
                ui.set_composing(active);
            }
        },
        Some(main.as_weak()),
    );
}
