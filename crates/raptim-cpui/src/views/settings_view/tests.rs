use super::*;
use crate::icons::app_logo_bitmap;
use cpui::{App, Context, Offscreen};
use summon_window::should_show_unregistered_hotkey_warning;

struct SettingsControlsHarness {
    step_enabled: bool,
    step_clicks: u32,
    applied_scale: u16,
    reset_clicks: u32,
    active_tab: i32,
    last_step: i32,
}

impl App for SettingsControlsHarness {
    fn ui(&mut self, ui: &mut Ui<'_>) {
        let palette = FluentPalette::for_mode(false, 1.0);
        ui.column().fill().gap(8).p(8).children(|ui| {
            ui.row().gap(2).children(|ui| {
                let (act, step, _) =
                    header_tab_pill(ui, &palette, "常规", "常规", 52.0, self.active_tab == 0);
                if act {
                    self.active_tab = 0;
                }
                if step != 0 {
                    self.last_step = step;
                }
            });
            ui.row().gap(4).children(|ui| {
                if stepper_button(ui, &palette, "+", "Increase", self.step_enabled) {
                    self.step_clicks += 1;
                }
                if scale_percent_box(
                    ui,
                    &palette,
                    self.applied_scale,
                    self.applied_scale,
                    "Reset",
                ) {
                    self.reset_clicks += 1;
                }
            });
        });
    }
}

#[test]
fn settings_app_logo_decodes_and_custom_controls_support_keyboard_activation() {
    let bmp = app_logo_bitmap().expect("embedded app_logo.png should decode");
    assert!(bmp.size().0 > 0 && bmp.size().1 > 0);

    let (light, _) = crate::theme::themes();
    let mut renderer = Offscreen::new(260.0, 120.0, 1.0).unwrap();
    let mut ctx = Context::new(light);
    let mut app = SettingsControlsHarness {
        step_enabled: true,
        step_clicks: 0,
        applied_scale: 100,
        reset_clicks: 0,
        active_tab: 1,
        last_step: 0,
    };

    ctx.frame(&mut renderer, &mut app);

    // Tab 1: focuses header tab pill; Enter selects tab 0, Right steps +1.
    ctx.input.keys.push(Key::Tab);
    ctx.frame(&mut renderer, &mut app);
    ctx.input.keys.push(Key::Enter);
    ctx.frame(&mut renderer, &mut app);
    assert_eq!(app.active_tab, 0);
    ctx.input.keys.push(Key::Right);
    ctx.frame(&mut renderer, &mut app);
    assert_eq!(app.last_step, 1);

    // Tab 2: focuses enabled stepper button; Enter & Space activate.
    ctx.input.keys.push(Key::Tab);
    ctx.frame(&mut renderer, &mut app);
    ctx.input.keys.push(Key::Space);
    ctx.frame(&mut renderer, &mut app);
    assert_eq!(app.step_clicks, 1);

    // At 100%, scale_percent_box is NOT focusable; Tab wraps back to header pill.
    ctx.input.keys.push(Key::Tab);
    ctx.frame(&mut renderer, &mut app);
    ctx.input.keys.push(Key::Enter);
    ctx.frame(&mut renderer, &mut app);
    assert_eq!(app.reset_clicks, 0);

    // At 115%, scale_percent_box becomes focusable and Enter resets it.
    app.applied_scale = 115;
    app.step_enabled = false;
    ctx.frame(&mut renderer, &mut app);
    ctx.input.keys.push(Key::Tab);
    ctx.frame(&mut renderer, &mut app);
    ctx.input.keys.push(Key::Enter);
    ctx.frame(&mut renderer, &mut app);
    assert_eq!(app.reset_clicks, 1);
    assert_eq!(app.step_clicks, 1, "disabled stepper must not activate");
}

#[test]
fn slider_focus_loss_clears_draft_and_modal_disables_background() {
    use crate::test_harness::{ViewHarness, new_headless_app};

    let mut app = new_headless_app(false, true);
    app.settings_state.set_preview_locale(true);
    app.settings_state.open = true;
    app.settings_state.page = 0;
    app.settings.hover_switch = true;
    app.settings_state.ui_scale_draft = Some(135);
    app.settings_state.text_scale_draft = Some(125);
    app.settings_state.hover_delay_draft = Some(750);
    app.settings_state.strip_width_draft = Some(9);
    app.settings_state.edge_reveal_delay_draft = Some(440);
    app.settings_state.edge_collapse_delay_draft = Some(850);

    let mut h = ViewHarness::settings(app, 472.0, 492.0);

    // Page 0 renders UI Scale & Hover delay sliders while not pressed -> clears their drafts.
    h.frame();
    assert_eq!(h.settings_state.text_scale_draft, None);
    assert_eq!(
        h.settings_state.ui_scale_draft, None,
        "unpressed UI scale slider must clear stale drag draft"
    );
    assert_eq!(
        h.settings_state.hover_delay_draft, None,
        "unpressed hover delay slider must clear stale drag draft"
    );

    // Page 1 renders Strip Width, Reveal delay, and Collapse delay sliders while not pressed -> clears drafts.
    h.settings.edge_hide = true;
    h.settings.edge_hover_reveal = true;
    h.settings_state.page = 1;
    h.frame();
    assert_eq!(
        h.settings_state.strip_width_draft, None,
        "unpressed strip width slider must clear stale drag draft"
    );
    assert_eq!(
        h.settings_state.edge_reveal_delay_draft, None,
        "unpressed edge reveal delay slider must clear stale drag draft"
    );
    assert_eq!(
        h.settings_state.edge_collapse_delay_draft, None,
        "unpressed edge collapse delay slider must clear stale drag draft"
    );

    // With hover reveal disabled, stale reveal delay draft still clears.
    h.settings.edge_hover_reveal = false;
    h.settings_state.edge_reveal_delay_draft = Some(300);
    h.frame();
    assert_eq!(
        h.settings_state.edge_reveal_delay_draft, None,
        "disabled edge reveal delay slider must clear stale drag draft"
    );

    // With legal modal open, pressing Escape closes the legal modal (not SettingsWindow).
    h.settings_state.open_legal(0);
    h.frame();
    h.press_key(Key::Escape);
    assert!(!h.settings_state.legal_open);
    for ev in h.drain_events() {
        assert!(
            !matches!(ev, AppEvent::UiCommand(UiCommand::CloseSettings)),
            "Escape while legal modal is open must not close SettingsWindow"
        );
    }
}

#[test]
fn clicking_settings_tab_hides_focus_ring_while_tab_key_shows_it() {
    struct TabsFocusHarness {
        active: i32,
        tab0_rect: cpui::Rect,
        tab0_focused: bool,
        tab0_focus_visible: bool,
        tab1_focused: bool,
        tab1_focus_visible: bool,
    }

    impl App for TabsFocusHarness {
        fn ui(&mut self, ui: &mut Ui<'_>) {
            let palette = FluentPalette::for_mode(false, 1.0);
            ui.row().p(8).gap(4).children(|ui| {
                let (act0, _, r0) =
                    header_tab_pill(ui, &palette, "常规", "常规", 52.0, self.active == 0);
                self.tab0_rect = r0.rect();
                self.tab0_focused = r0.focused();
                self.tab0_focus_visible = r0.focus_visible();
                if act0 {
                    self.active = 0;
                }

                let (act1, _, r1) =
                    header_tab_pill(ui, &palette, "勿扰", "勿扰", 52.0, self.active == 1);
                self.tab1_focused = r1.focused();
                self.tab1_focus_visible = r1.focus_visible();
                if act1 {
                    self.active = 1;
                }
            });
        }
    }

    let (light, _) = crate::theme::themes();
    let mut renderer = Offscreen::new(200.0, 60.0, 1.0).unwrap();
    let mut ctx = Context::new(light);
    let mut app = TabsFocusHarness {
        active: 1,
        tab0_rect: cpui::Rect::default(),
        tab0_focused: false,
        tab0_focus_visible: false,
        tab1_focused: false,
        tab1_focus_visible: false,
    };

    ctx.frame(&mut renderer, &mut app);
    ctx.frame(&mut renderer, &mut app);

    // Pointer click on Tab 0 activates it with ZERO visible focus ring.
    let cx = app.tab0_rect.x + app.tab0_rect.w * 0.5;
    let cy = app.tab0_rect.y + app.tab0_rect.h * 0.5;
    ctx.input.pointer = Some((cx, cy));
    ctx.input.pressed = true;
    ctx.input.down = true;
    ctx.frame(&mut renderer, &mut app);
    ctx.input.released = true;
    ctx.input.down = false;
    ctx.frame(&mut renderer, &mut app);
    assert_eq!(app.active, 0);
    assert!(app.tab0_focused);
    assert!(
        !app.tab0_focus_visible,
        "clicking a Settings tab with mouse must leave focus_visible() == false"
    );

    // Pressing Tab moves keyboard focus to Tab 1 and shows the focus ring.
    ctx.input.keys.push(Key::Tab);
    ctx.frame(&mut renderer, &mut app);
    assert!(app.tab1_focused);
    assert!(
        app.tab1_focus_visible,
        "Tab-focusing a Settings tab must set focus_visible() == true"
    );
}

#[test]
fn delay_ms_value_box_supports_keyboard_reset_only_when_enabled_and_non_default() {
    struct DelayBoxHarness {
        applied: u32,
        enabled: bool,
        resets: u32,
    }

    impl App for DelayBoxHarness {
        fn ui(&mut self, ui: &mut Ui<'_>) {
            let palette = FluentPalette::for_mode(false, 1.0);
            ui.row().p(8).children(|ui| {
                if delay_ms_value_box(
                    ui,
                    &palette,
                    self.applied,
                    self.applied,
                    0,
                    1000,
                    120,
                    self.enabled,
                ) {
                    self.resets += 1;
                }
            });
        }
    }

    let (light, _) = crate::theme::themes();
    let mut renderer = Offscreen::new(120.0, 60.0, 1.0).unwrap();
    let mut ctx = Context::new(light);
    let mut harness = DelayBoxHarness {
        applied: 120,
        enabled: true,
        resets: 0,
    };

    // At default (120 ms), box is not focusable and Enter must not reset.
    ctx.frame(&mut renderer, &mut harness);
    ctx.input.keys.push(Key::Tab);
    ctx.frame(&mut renderer, &mut harness);
    ctx.input.keys.push(Key::Enter);
    ctx.frame(&mut renderer, &mut harness);
    assert_eq!(harness.resets, 0);

    // When disabled even at non-default (240 ms), box is not focusable and Enter must not reset.
    harness.applied = 240;
    harness.enabled = false;
    ctx.frame(&mut renderer, &mut harness);
    ctx.input.keys.push(Key::Tab);
    ctx.frame(&mut renderer, &mut harness);
    ctx.input.keys.push(Key::Enter);
    ctx.frame(&mut renderer, &mut harness);
    assert_eq!(harness.resets, 0);

    // When enabled and non-default (240 ms), Tab + Enter triggers reset.
    harness.enabled = true;
    ctx.frame(&mut renderer, &mut harness);
    ctx.input.keys.push(Key::Tab);
    ctx.frame(&mut renderer, &mut harness);
    ctx.input.keys.push(Key::Enter);
    ctx.frame(&mut renderer, &mut harness);
    assert_eq!(harness.resets, 1);
}

#[test]
fn ui_flow_shortcut_recording_rejects_conflicts_cancels_and_persists() {
    use crate::test_harness::{ViewHarness, new_headless_app};

    let mut app = new_headless_app(false, true);
    app.settings_state.open = true;
    app.settings_state.page = 1;
    let mut h = ViewHarness::settings(app, 472.0, 492.0);
    h.frames(2);
    let original_pin = h.settings.pin_shortcut.clone();
    let summon = Shortcut::command('k').alt();
    logic::begin_recording(&mut h, false);
    h.pump_update();
    h.press_shortcut(summon);
    h.pump_updates(4);
    assert!(!h.settings_state.recording_hotkey);
    assert_eq!(h.store.settings().unwrap().hotkey, "Ctrl+Alt+K");

    logic::begin_recording(&mut h, true);
    h.pump_update();
    h.press_shortcut(summon);
    assert!(h.settings_state.recording_pin_shortcut);
    assert!(!h.settings_state.pin_shortcut_error.is_empty());
    h.press_shortcut(Shortcut::new(Key::Escape));
    h.pump_updates(4);
    assert!(!h.settings_state.recording_pin_shortcut);
    assert!(h.settings_state.open);
    assert_eq!(h.store.settings().unwrap().pin_shortcut, original_pin);

    logic::begin_recording(&mut h, true);
    h.pump_update();
    h.press_shortcut(Shortcut::command('p'));
    h.pump_updates(4);
    assert!(h.settings_state.pin_shortcut_error.is_empty());
    assert_eq!(h.store.settings().unwrap().pin_shortcut, "Ctrl+P");
}

#[test]
fn unregistered_hotkey_warning_suppressed_while_recording_or_paused() {
    // Genuine failure while enabled, allowed, and not recording -> show warning.
    assert!(should_show_unregistered_hotkey_warning(
        true, true, false, true
    ));
    // Recording active -> never show warning even if a prior failure flag was set.
    assert!(!should_show_unregistered_hotkey_warning(
        true, true, true, true
    ));
    // Intentionally suspended (registration_failed == false) -> never show warning.
    assert!(!should_show_unregistered_hotkey_warning(
        true, true, false, false
    ));
    // Disabled or blocked by policy -> never show warning.
    assert!(!should_show_unregistered_hotkey_warning(
        false, true, false, true
    ));
    assert!(!should_show_unregistered_hotkey_warning(
        true, false, false, true
    ));
}

#[test]
fn all_four_settings_tabs_settle_and_pass_a11y_invariants_across_sizes_and_scales() {
    use crate::test_harness::{ViewHarness, new_headless_app};

    for dark in [false, true] {
        for &(w, h_px, scale) in &[
            (472.0, 492.0, 1.0),
            (420.0, 380.0, 1.0),
            (472.0, 492.0, 1.5),
        ] {
            for page in 0..=3 {
                let mut app = new_headless_app(dark, false);
                app.settings_state.set_preview_locale(false);
                app.settings_state.open = true;
                app.settings_state.page = page;
                app.settings.edge_hide = true;
                app.settings.edge_hover_reveal = true;
                app.settings.hover_switch = true;

                let mut h = ViewHarness::new(app, w, h_px, scale, dark, false, true, render);
                if scale > 1.0 {
                    h.ctx.set_text_scale(cpui::TextScale::Fixed(1.5));
                }
                assert!(
                    h.settle(30).is_ok(),
                    "settings tab {page} (dark={dark}, {w}x{h_px}@{scale}) failed to settle"
                );
                let idle = h.frame();
                assert_eq!(
                    idle.damaged, 0.0,
                    "settled settings tab {page} (dark={dark}, {w}x{h_px}@{scale}) must have 0 damaged area"
                );
                h.assert_a11y_and_layout_invariants(w, h_px);
            }
        }
    }
}

#[test]
fn ui_flow_font_picker_filters_selects_and_restores_default() {
    use crate::test_harness::{ViewHarness, new_headless_app};
    use cpui::accesskit::Role;

    let mut app = new_headless_app(false, true);
    app.settings_state.open = true;
    app.settings_state.set_preview_locale(true);
    let mut h = ViewHarness::settings(app, 472.0, 492.0);
    h.frames(2);
    let field = h
        .a11y_nodes_by_role(Role::ComboBox)
        .remove(0)
        .1
        .bounds()
        .unwrap();
    let open = |h: &mut ViewHarness| {
        h.click_at(
            ((field.x0 + field.x1) / 2.0) as f32,
            ((field.y0 + field.y1) / 2.0) as f32,
        );
    };
    open(&mut h);
    assert!(h.settings_state.font_scan_started);
    h.pump_until(|app| app.settings_state.font_options.len() > 1);
    h.frames(2);
    let name = h.settings_state.font_options[1].0;
    h.type_text(name);
    h.press_key(Key::Enter);
    h.pump_updates(4);
    assert_eq!(h.store.settings().unwrap().font_family, name);
    h.frames(2);
    open(&mut h);
    h.press_key(Key::Up);
    h.press_key(Key::Enter);
    h.pump_updates(4);
    assert!(h.store.settings().unwrap().font_family.is_empty());
}

#[test]
fn ui_flow_typography_settings_commit_and_reset_independently() {
    use crate::test_harness::{ViewHarness, new_headless_app};
    use cpui::accesskit::Role;

    let mut app = new_headless_app(false, true);
    app.settings_state.open = true;
    app.settings_state.set_preview_locale(true);
    let mut h = ViewHarness::settings(app, 472.0, 492.0);
    h.frames(2);
    assert!(!h.settings_state.font_scan_started);
    assert!(h.a11y_click_bilingual(Some(Role::Button), "放大文字", "Increase text size"));
    h.pump_updates(4);
    let settings = h.store.settings().unwrap();
    assert_eq!(settings.text_scale_percent, 105);
    assert_eq!(settings.ui_scale_percent, 100);
    h.frames(2);
    assert!(h.a11y_click_bilingual(Some(Role::RadioButton), "居中", "Center"));
    h.pump_updates(4);
    h.frames(2);
    assert!(h.a11y_click_bilingual(
        Some(Role::Button),
        "重置文字大小为 100%",
        "Reset text size to 100%"
    ));
    h.pump_updates(4);
    let saved = h.store.settings().unwrap();
    assert!(saved.center_category_names);
    assert_eq!(saved.text_scale_percent, 100);
    assert!(!h.settings_state.font_scan_started);
}

#[test]
fn settings_switch_toggles_via_accesskit_commit_through_on_update_and_persist_to_store() {
    use crate::test_harness::{ViewHarness, new_headless_app};
    use cpui::accesskit::{Role, Toggled};

    let mut app = new_headless_app(false, false);
    app.settings_state.set_preview_locale(false);
    app.settings_state.open = true;
    app.settings_state.page = 0;
    app.settings.double_click = false;

    let mut h = ViewHarness::settings(app, 472.0, 492.0);
    assert!(h.settle(30).is_ok());
    assert!(
        !h.a11y_nodes_by_role(Role::Switch).is_empty(),
        "Settings Tab 0 must expose Switch nodes in AccessKit tree"
    );

    // Toggle instance-local `show_icon_labels` switch on Tab 0 via AccessKit and pump `on_update`.
    let (lbl_id, lbl_node) = h
        .a11y_find_bilingual(Some(Role::Switch), "显示图标名称", "Show icon labels")
        .expect("Show icon labels switch in AccessKit tree");
    let before = h.settings.show_icon_labels;
    let expected_before = if before {
        Toggled::True
    } else {
        Toggled::False
    };
    let expected_after = if before {
        Toggled::False
    } else {
        Toggled::True
    };
    assert_eq!(lbl_node.toggled(), Some(expected_before));
    assert!(h.a11y_click(lbl_id));
    h.pump_updates(4);
    assert_eq!(h.settings.show_icon_labels, !before);
    assert_eq!(h.store.settings().unwrap().show_icon_labels, !before);

    h.frame();
    let (_, lbl_after) = h
        .a11y_find_bilingual(Some(Role::Switch), "显示图标名称", "Show icon labels")
        .expect("Show icon labels switch after toggle");
    assert_eq!(lbl_after.toggled(), Some(expected_after));

    // Toggle Tab 2 session-only `Pause Game DND` switch via AccessKit and verify DisplayPolicy.
    h.settings_state.page = 2;
    assert!(h.settle(30).is_ok());
    assert!(!h.policy.bypass());
    assert!(
        h.a11y_click_bilingual(Some(Role::Switch), "暂停游戏勿扰", "Pause Game DND"),
        "Pause Game DND switch in Tab 2 AccessKit tree"
    );
    h.pump_updates(4);
    assert!(h.policy.bypass());

    // Open Tab 3 legal modal: background `Double-click` / `Pause Game DND` switches are hidden
    // behind AccessKit's modal floor, and Escape closes the legal modal cleanly.
    h.settings_state.page = 3;
    h.settings_state.open_legal(0);
    assert!(h.settle(30).is_ok());
    h.assert_a11y_and_layout_invariants(472.0, 492.0);
    assert!(
        h.a11y_find_bilingual(Some(Role::Switch), "暂停游戏勿扰", "Pause Game DND")
            .is_none(),
        "legal modal must mask background controls from AccessKit tree"
    );
    h.press_key(Key::Escape);
    assert!(!h.settings_state.legal_open);
}
