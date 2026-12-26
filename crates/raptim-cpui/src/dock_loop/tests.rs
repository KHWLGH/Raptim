use super::*;
use raptim_core::{docking::DockAnchor, windowing::Rect};
use std::sync::atomic::Ordering;

#[test]
fn save_window_phase_guards_hidden_and_protected() {
    let rect = Rect {
        x: 0,
        y: 0,
        width: 400,
        height: 540,
    };
    let work = Rect {
        x: 0,
        y: 0,
        width: 1920,
        height: 1040,
    };
    let anchor = DockAnchor::new(Edge::Right, rect, work, 1.0, "DISPLAY1".into());
    let mut phase = MainWindowPhase::hidden(Some(Edge::Right));
    assert!(!can_save_window_phase(&phase));
    phase.dock_at(anchor, false);
    assert!(can_save_window_phase(&phase));
    phase.enter_protection(true, true, false, None);
    assert!(!can_save_window_phase(&phase));
    phase.float_window();
    assert!(can_save_window_phase(&phase));
    phase.hide_to_tray();
    assert!(!can_save_window_phase(&phase));
}

#[test]
fn eval_throttle_and_linked_sync_guards_behave_deterministically() {
    assert_eq!(
        eval_throttle_remaining(Duration::from_millis(40), EVAL_COOLDOWN),
        Some(Duration::from_millis(80))
    );
    assert_eq!(
        eval_throttle_remaining(Duration::from_millis(120), EVAL_COOLDOWN),
        None
    );
    assert!(linked_sync_matches(3, 3, Some(9), 9));
    assert!(!linked_sync_matches(4, 3, Some(9), 9));
    assert!(!linked_sync_matches(3, 3, Some(10), 9));
    assert!(!linked_sync_matches(3, 3, None, 9));
}

#[test]
fn step_category_in_group_wraps_without_crossing_groups() {
    let cols = vec![
        Collection {
            id: 1,
            parent_id: None,
            name: "G1".into(),
            position: 0,
        },
        Collection {
            id: 11,
            parent_id: Some(1),
            name: "A".into(),
            position: 0,
        },
        Collection {
            id: 12,
            parent_id: Some(1),
            name: "B".into(),
            position: 1,
        },
        Collection {
            id: 2,
            parent_id: None,
            name: "G2".into(),
            position: 1,
        },
        Collection {
            id: 21,
            parent_id: Some(2),
            name: "C".into(),
            position: 0,
        },
        Collection {
            id: 22,
            parent_id: Some(2),
            name: "D".into(),
            position: 1,
        },
        Collection {
            id: 3,
            parent_id: None,
            name: "G3".into(),
            position: 2,
        },
        Collection {
            id: 31,
            parent_id: Some(3),
            name: "Only".into(),
            position: 0,
        },
    ];

    // Forward wraps inside group 1 and never lands on group 2's categories.
    assert_eq!(step_category_in_group(&cols, 1, 11, 1), Some(12));
    assert_eq!(step_category_in_group(&cols, 1, 12, 1), Some(11));
    // Backward wraps inside group 1 only.
    assert_eq!(step_category_in_group(&cols, 1, 11, -1), Some(12));
    assert_eq!(step_category_in_group(&cols, 1, 12, -1), Some(11));

    // A single-subcategory group never steps out to another group.
    assert_eq!(step_category_in_group(&cols, 3, 31, 1), None);
    assert_eq!(step_category_in_group(&cols, 3, 31, -1), None);
    // Group with no subcategories is a no-op.
    assert_eq!(step_category_in_group(&cols, 999, 0, 1), None);
}

#[test]
fn resolve_discover_target_category_skips_linked_folders_and_groups() {
    use raptim_core::model::LinkedFolder;

    let cols = vec![
        Collection {
            id: 1,
            parent_id: None,
            name: "Work".into(),
            position: 0,
        },
        Collection {
            id: 10,
            parent_id: Some(1),
            name: "Linked".into(),
            position: 0,
        },
        Collection {
            id: 11,
            parent_id: Some(1),
            name: "Regular".into(),
            position: 1,
        },
    ];
    let mut settings = Settings::default();
    settings.linked_folders.push(LinkedFolder {
        collection_id: 10,
        path: r"C:\Demo".into(),
    });

    // Preferred writable category is preserved.
    assert_eq!(
        resolve_discover_target_category(11, &cols, &settings),
        Some(11)
    );
    // Preferred linked category or group ID falls back to the first writable subcategory.
    assert_eq!(
        resolve_discover_target_category(10, &cols, &settings),
        Some(11)
    );
    assert_eq!(
        resolve_discover_target_category(1, &cols, &settings),
        Some(11)
    );

    // When every subcategory is linked, returns None.
    settings.linked_folders.push(LinkedFolder {
        collection_id: 11,
        path: r"C:\Demo2".into(),
    });
    assert_eq!(resolve_discover_target_category(11, &cols, &settings), None);
}

#[test]
fn settings_opens_and_focuses_on_first_click_across_apply_turns() {
    let (mut app, waker, wakes) = crate::test_harness::new_headless_app_with_waker(false, true);
    app.main_opened = true;

    // Turn 1: trigger Settings open twice in the same update turn (before `Runner::apply`).
    app.defer_control(|this, ctrl| {
        this.request_open_settings_window(ctrl);
        this.request_open_settings_window(ctrl);
    });
    wakes.store(0, Ordering::SeqCst);
    let turn1 = cpui::doctest::update_with(&[WINDOW_MAIN], &[], &waker, |ctrl| {
        app.on_update(ctrl);
    });
    assert_eq!(
        turn1.opened,
        vec![window_settings()],
        "should queue open_window exactly once"
    );
    assert!(
        app.settings_state.open,
        "post-loop ensure_child_windows_decorated must preserve settings_state.open while pending"
    );
    assert!(app.settings_window.open_pending);
    assert!(
        wakes.load(Ordering::SeqCst) >= 1,
        "on_update must wake the next turn after mark_flushed so Turn 2 shows the window"
    );

    // Turn 2: `Runner::apply` created `window_settings()` hidden.
    wakes.store(0, Ordering::SeqCst);
    let turn2 = cpui::doctest::update_with(
        &[WINDOW_MAIN, window_settings()],
        &[window_settings()],
        &waker,
        |ctrl| app.on_update(ctrl),
    );
    assert!(!app.settings_window.open_pending);
    assert!(app.settings_state.open);
    assert_eq!(turn2.shown, vec![window_settings()]);
    assert_eq!(turn2.focused, vec![window_settings()]);
    assert_eq!(
        wakes.load(Ordering::SeqCst),
        0,
        "Turn 2 must not re-wake once pending open is cleared"
    );

    // File-dialog open variant shows Settings unfocused instead of stealing focus.
    let (mut app_fd, waker_fd, _) = crate::test_harness::new_headless_app_with_waker(false, true);
    app_fd.main_opened = true;
    app_fd.file_dialog_active = true;
    app_fd.defer_control(|this, ctrl| this.request_open_settings_window(ctrl));
    let _ = cpui::doctest::update_with(&[WINDOW_MAIN], &[], &waker_fd, |ctrl| {
        app_fd.on_update(ctrl);
    });
    let turn2_fd = cpui::doctest::update_with(
        &[WINDOW_MAIN, window_settings()],
        &[window_settings()],
        &waker_fd,
        |ctrl| app_fd.on_update(ctrl),
    );
    assert_eq!(turn2_fd.shown_unfocused, vec![window_settings()]);
    assert!(turn2_fd.focused.is_empty());
}

#[test]
fn editor_opens_and_focuses_on_first_click_across_apply_turns() {
    let (mut app, waker, wakes) = crate::test_harness::new_headless_app_with_waker(false, true);
    app.main_opened = true;

    // Turn 1: trigger Editor open twice in the same update turn.
    app.defer_control(|this, ctrl| {
        this.request_open_editor_window(0, ctrl);
        this.request_open_editor_window(42, ctrl);
    });
    wakes.store(0, Ordering::SeqCst);
    let turn1 = cpui::doctest::update_with(&[WINDOW_MAIN], &[], &waker, |ctrl| {
        app.on_update(ctrl);
    });
    assert_eq!(
        turn1.opened,
        vec![window_editor()],
        "should queue open_window exactly once"
    );
    assert!(
        app.editor_state.open,
        "post-loop ensure_child_windows_decorated must preserve editor_state.open while pending"
    );
    assert!(app.editor_window.open_pending);
    assert!(
        wakes.load(Ordering::SeqCst) >= 1,
        "on_update must wake Turn 2 when editor_window.open_pending is true"
    );

    // Turn 2: `Runner::apply` created `window_editor()` hidden.
    wakes.store(0, Ordering::SeqCst);
    let turn2 = cpui::doctest::update_with(
        &[WINDOW_MAIN, window_editor()],
        &[window_editor()],
        &waker,
        |ctrl| app.on_update(ctrl),
    );
    assert!(!app.editor_window.open_pending);
    assert!(app.editor_state.open);
    assert_eq!(turn2.shown, vec![window_editor()]);
    assert_eq!(turn2.focused, vec![window_editor()]);
    assert_eq!(wakes.load(Ordering::SeqCst), 0);
}

#[test]
fn child_window_open_failure_and_close_clear_pending_without_spin() {
    let (mut app, waker, wakes) = crate::test_harness::new_headless_app_with_waker(false, true);
    app.main_opened = true;

    // Turn 1: request both Settings and Editor.
    app.defer_control(|this, ctrl| {
        this.request_open_settings_window(ctrl);
        this.request_open_editor_window(0, ctrl);
    });
    let _ = cpui::doctest::update_with(&[WINDOW_MAIN], &[], &waker, |ctrl| {
        app.on_update(ctrl);
    });
    assert!(app.settings_window.open_pending && app.settings_state.open);
    assert!(app.editor_window.open_pending && app.editor_state.open);

    // Turn 2: simulate `open_window` failing so neither window exists after `Runner::apply`.
    wakes.store(0, Ordering::SeqCst);
    let turn2 = cpui::doctest::update_with(&[WINDOW_MAIN], &[], &waker, |ctrl| {
        app.on_update(ctrl);
    });
    assert!(!app.settings_window.open_pending);
    assert!(!app.settings_state.open);
    assert!(!app.editor_window.open_pending);
    assert!(!app.editor_state.open);
    assert!(turn2.shown.is_empty());
    assert_eq!(
        wakes.load(Ordering::SeqCst),
        0,
        "failed child window creation must not spin"
    );

    // Closing while pending clears `open_pending`.
    app.settings_window.open_pending = true;
    app.settings_state.open = true;
    app.editor_window.open_pending = true;
    app.editor_state.open = true;
    let _ = cpui::doctest::update_with(&[WINDOW_MAIN], &[], &waker, |ctrl| {
        app.close_settings(ctrl);
        app.close_editor(ctrl);
    });
    assert!(!app.settings_window.open_pending && !app.settings_state.open);
    assert!(!app.editor_window.open_pending && !app.editor_state.open);
}

#[test]
fn post_show_sync_does_not_steal_focus_while_child_open_or_pending() {
    let (mut app, _, _) = crate::test_harness::new_headless_app_with_waker(false, true);
    assert!(app.should_focus_main_on_post_show());

    app.settings_state.open = true;
    assert!(!app.should_focus_main_on_post_show());
    app.settings_state.open = false;

    app.editor_state.open = true;
    assert!(!app.should_focus_main_on_post_show());
    app.editor_state.open = false;

    app.settings_window.open_pending = true;
    assert!(!app.should_focus_main_on_post_show());
    app.settings_window.open_pending = false;

    app.editor_window.open_pending = true;
    assert!(!app.should_focus_main_on_post_show());
    app.editor_window.open_pending = false;

    assert!(app.should_focus_main_on_post_show());
}

#[test]
fn should_reposition_on_summon_matches_v022_contract() {
    for source in [
        ShowSource::Hotkey,
        ShowSource::MiddleClick,
        ShowSource::DesktopDoubleClick,
        ShowSource::TaskbarDoubleClick,
    ] {
        assert!(!should_reposition_on_summon(
            source,
            Settings::SUMMON_POSITION_REMEMBER,
            false,
            false,
            false
        ));
        for pos in [
            Settings::SUMMON_POSITION_CURSOR_SCREEN,
            Settings::SUMMON_POSITION_AT_CURSOR,
        ] {
            assert!(should_reposition_on_summon(
                source, pos, false, false, false
            ));
            assert!(!should_reposition_on_summon(
                source, pos, true, false, false
            ));
            assert!(!should_reposition_on_summon(
                source, pos, false, true, false
            ));
            assert!(!should_reposition_on_summon(
                source, pos, false, false, true
            ));
        }
    }
    for source in [
        ShowSource::Startup,
        ShowSource::Tray,
        ShowSource::EdgeHover,
        ShowSource::Restore,
        ShowSource::Settings,
        ShowSource::Editor,
        ShowSource::SecondaryInstance,
    ] {
        assert!(!should_reposition_on_summon(
            source,
            Settings::SUMMON_POSITION_CURSOR_SCREEN,
            false,
            false,
            false
        ));
        assert!(!should_reposition_on_summon(
            source,
            Settings::SUMMON_POSITION_AT_CURSOR,
            false,
            false,
            false
        ));
    }
}

#[test]
fn reconcile_settings_clears_dock_when_switching_to_center_or_cursor() {
    for next_pos in [
        Settings::SUMMON_POSITION_CURSOR_SCREEN,
        Settings::SUMMON_POSITION_AT_CURSOR,
    ] {
        let (mut app, waker, _) = crate::test_harness::new_headless_app_with_waker(false, true);
        let rect = Rect {
            x: 1520,
            y: 200,
            width: 400,
            height: 540,
        };
        let work = Rect {
            x: 0,
            y: 0,
            width: 1920,
            height: 1040,
        };
        let anchor = DockAnchor::new(Edge::Right, rect, work, 1.0, "DISPLAY1".into());
        app.saved_window.edge = Some(Edge::Right as u8);
        app.phase.dock_at(anchor, true);
        app.main_view.dock_edge = Some(Edge::Right);
        app.settings.summon_position = Some(Settings::SUMMON_POSITION_REMEMBER);

        let previous = app.settings.clone();
        app.settings.summon_position = Some(next_pos);
        let _ = cpui::doctest::update_with(&[WINDOW_MAIN], &[], &waker, |ctrl| {
            app.reconcile_settings(&previous, ctrl);
        });

        assert_eq!(app.phase.dock_anchor(), None);
        assert_eq!(app.phase.persisted_edge(), None);
        assert_eq!(app.saved_window.edge, None);
        assert_eq!(app.main_view.dock_edge, None);
    }
}

#[test]
fn reconcile_settings_keeps_corner_dock_when_keep_dock_on_summon_enabled() {
    for next_pos in [
        Settings::SUMMON_POSITION_CURSOR_SCREEN,
        Settings::SUMMON_POSITION_AT_CURSOR,
    ] {
        let (mut app, waker, _) = crate::test_harness::new_headless_app_with_waker(false, true);
        let rect = Rect {
            x: 0,
            y: 0,
            width: 400,
            height: 540,
        };
        let work = Rect {
            x: 0,
            y: 0,
            width: 1920,
            height: 1040,
        };
        let anchor = DockAnchor::new(Edge::TopLeft, rect, work, 1.0, "DISPLAY1".into());
        app.saved_window.edge = Some(Edge::TopLeft as u8);
        app.saved_window.x = anchor.visible.x;
        app.saved_window.y = anchor.visible.y;
        app.saved_window.width = anchor.visible.width as f32;
        app.saved_window.height = anchor.visible.height as f32;
        app.saved_window.monitor = "DISPLAY1".into();
        app.phase.dock_at(anchor.clone(), true);
        app.main_view.dock_edge = Some(Edge::TopLeft);
        app.settings.keep_dock_on_summon = true;
        app.settings.edge_hide = true;
        app.settings.summon_position = Some(Settings::SUMMON_POSITION_REMEMBER);

        let previous = app.settings.clone();
        app.settings.summon_position = Some(next_pos);
        let _ = cpui::doctest::update_with(&[WINDOW_MAIN], &[], &waker, |ctrl| {
            app.reconcile_settings(&previous, ctrl);
        });

        assert_eq!(app.phase.dock_anchor(), Some(&anchor));
        assert_eq!(app.saved_window.edge, Some(Edge::TopLeft as u8));
        assert_eq!(app.main_view.dock_edge, Some(Edge::TopLeft));

        // Disabling keep_dock_on_summon while summon position is non-remember detaches cleanly.
        let previous = app.settings.clone();
        app.settings.keep_dock_on_summon = false;
        let _ = cpui::doctest::update_with(&[WINDOW_MAIN], &[], &waker, |ctrl| {
            app.reconcile_settings(&previous, ctrl);
        });
        assert_eq!(app.saved_window.edge, None);
    }
}

#[test]
fn can_return_to_dock_on_hide_respects_all_guards() {
    assert!(can_return_to_dock_on_hide(
        true, true, false, true, true, false
    ));
    for flag_off in 0..6 {
        let mut args = [true, true, false, true, true, false];
        args[flag_off] = !args[flag_off];
        assert!(
            !can_return_to_dock_on_hide(args[0], args[1], args[2], args[3], args[4], args[5]),
            "guard index {flag_off} must block return-to-dock"
        );
    }
}

#[test]
fn can_toggle_summon_off_respects_interacting_states() {
    assert!(can_toggle_summon_off(
        ShowSource::Hotkey,
        true,
        false,
        0.0,
        false,
        true,
        true,
        false,
        false,
        false,
        false,
        false,
        false,
        false,
        false,
        false
    ));
    assert!(can_toggle_summon_off(
        ShowSource::Hotkey,
        true,
        false,
        0.0,
        false,
        true,
        true,
        false,
        false,
        false,
        false,
        false,
        false,
        true,
        false,
        false
    ));
    assert!(!can_toggle_summon_off(
        ShowSource::MiddleClick,
        true,
        false,
        0.0,
        false,
        true,
        true,
        false,
        false,
        false,
        false,
        false,
        false,
        true,
        false,
        false
    ));
    assert!(!can_toggle_summon_off(
        ShowSource::Hotkey,
        true,
        false,
        0.0,
        false,
        true,
        true,
        false,
        false,
        false,
        false,
        false,
        false,
        false,
        true,
        false
    ));
    assert!(!can_toggle_summon_off(
        ShowSource::Hotkey,
        true,
        false,
        0.0,
        false,
        true,
        true,
        false,
        false,
        false,
        false,
        false,
        false,
        false,
        false,
        true
    ));
}

#[test]
fn post_hide_cleanup_defers_only_while_native_window_is_visible() {
    assert!(should_defer_post_hide_cleanup(true));
    assert!(!should_defer_post_hide_cleanup(false));
}

#[test]
fn hide_all_clears_search_and_respects_policy_gate_with_summon_return_anchor() {
    let (mut app, waker, _) = crate::test_harness::new_headless_app_with_waker(false, true);
    let rect = Rect {
        x: 0,
        y: 0,
        width: 400,
        height: 540,
    };
    let work = Rect {
        x: 0,
        y: 0,
        width: 1920,
        height: 1040,
    };
    let anchor = DockAnchor::new(Edge::Left, rect, work, 1.0, "DISPLAY1".into());
    app.settings.keep_dock_on_summon = true;
    app.settings.edge_hide = true;
    app.position_restored = true;
    app.summon_return_anchor = Some(anchor.clone());
    app.main_view.search_open = true;
    app.main_view.search_query = "note".into();
    app.main_view.selected_id = 7;
    app.main_view.keyboard_focus = true;
    app.phase.float_window();

    // While protection blocks ShowSource::Restore, hide_all must NOT call restore_dock_collapsed.
    app.policy
        .update(Protection::Fullscreen, Instant::now(), false);
    let _ = cpui::doctest::update_with(&[WINDOW_MAIN], &[], &waker, |ctrl| {
        app.hide_all(ctrl);
    });
    assert!(!app.main_view.search_open);
    assert_eq!(app.main_view.selected_id, 0);
    assert!(!app.main_view.keyboard_focus);
    assert_eq!(app.phase.persisted_edge(), Some(Edge::Left));
    assert!(matches!(app.phase, MainWindowPhase::Hidden { .. }));
}

#[test]
fn hide_for_focus_release_hides_window_and_preserves_return_anchor() {
    let (mut app, waker, _) = crate::test_harness::new_headless_app_with_waker(false, true);
    let rect = Rect {
        x: 0,
        y: 0,
        width: 400,
        height: 540,
    };
    let work = Rect {
        x: 0,
        y: 0,
        width: 1920,
        height: 1040,
    };
    let anchor = DockAnchor::new(Edge::Right, rect, work, 1.0, "DISPLAY1".into());
    app.settings.keep_dock_on_summon = true;
    app.settings.edge_hide = true;
    app.position_restored = true;
    app.summon_return_anchor = Some(anchor.clone());
    app.main_view.search_open = true;
    app.phase.float_window();

    let _ = cpui::doctest::update_with(&[WINDOW_MAIN], &[], &waker, |ctrl| {
        app.hide_for_focus_release(ctrl);
    });
    assert!(matches!(app.phase, MainWindowPhase::Hidden { .. }));
    assert_eq!(app.restore_dock_after_launch, Some(anchor));
    assert!(!app.main_view.search_open);
}

#[test]
fn collapse_or_hide_main_on_docked_unpinned_window_collapses_instead_of_hiding_to_tray() {
    let (mut app, waker, _) = crate::test_harness::new_headless_app_with_waker(false, true);
    let rect = Rect {
        x: 1520,
        y: 200,
        width: 400,
        height: 540,
    };
    let work = Rect {
        x: 0,
        y: 0,
        width: 1920,
        height: 1040,
    };
    let anchor = DockAnchor::new(Edge::Right, rect, work, 1.0, "DISPLAY1".into());
    app.settings.edge_hide = true;
    app.position_restored = true;
    app.main_view.pinned = false;
    app.phase.dock_at(anchor.clone(), false);

    let _ = cpui::doctest::update_with(&[WINDOW_MAIN], &[], &waker, |ctrl| {
        app.collapse_or_hide_main(ctrl);
    });
    assert!(app.phase.is_collapsed());
    assert_eq!(app.phase.dock_anchor(), Some(&anchor));

    // When pinned, OS/titlebar close falls back to hiding to tray without clearing dock memory.
    app.main_view.pinned = true;
    app.phase.dock_at(anchor, false);
    let _ = cpui::doctest::update_with(&[WINDOW_MAIN], &[], &waker, |ctrl| {
        app.collapse_or_hide_main(ctrl);
    });
    assert!(matches!(
        app.phase,
        MainWindowPhase::Hidden {
            last_dock: Some(Edge::Right)
        }
    ));
}

#[test]
fn restore_dock_collapsed_keeps_main_window_hidden_while_docked() {
    let (mut app, waker, _) = crate::test_harness::new_headless_app_with_waker(false, true);
    let rect = Rect {
        x: 0,
        y: 120,
        width: 400,
        height: 540,
    };
    let work = Rect {
        x: 0,
        y: 0,
        width: 1920,
        height: 1040,
    };
    let anchor = DockAnchor::new(Edge::Left, rect, work, 1.0, "DISPLAY1".into());
    app.settings.edge_hide = true;
    app.position_restored = true;

    let req = cpui::doctest::update_with(&[WINDOW_MAIN], &[], &waker, |ctrl| {
        app.restore_dock_collapsed(Some(anchor), ctrl);
    });
    assert!(app.phase.is_collapsed());
    assert_eq!(app.phase.dock_edge(), Some(Edge::Left));
    assert_eq!(app.main_view.dock_edge, Some(Edge::Left));
    assert!(req.hidden.contains(&WINDOW_MAIN));
    assert!(req.shown.is_empty());
    assert!(req.shown_unfocused.is_empty());
}

#[test]
fn protection_suspend_and_resume_preserves_collapsed_dock_anchor() {
    let (mut app, waker, _) = crate::test_harness::new_headless_app_with_waker(false, true);
    let rect = Rect {
        x: 1520,
        y: 120,
        width: 400,
        height: 540,
    };
    let work = Rect {
        x: 0,
        y: 0,
        width: 1920,
        height: 1040,
    };
    let anchor = DockAnchor::new(Edge::Right, rect, work, 1.0, "DISPLAY1".into());
    app.settings.edge_hide = true;
    app.position_restored = true;
    app.main_view.pinned = false;
    app.phase.dock_at(anchor.clone(), true);

    let t0 = Instant::now();
    let _ = cpui::doctest::update_with(&[WINDOW_MAIN], &[WINDOW_MAIN], &waker, |ctrl| {
        app.apply_protection(Protection::Fullscreen, t0, false, ctrl);
    });
    assert_eq!(app.policy.protection(), Protection::Fullscreen);
    assert!(app.phase.has_protection_resume());

    let _ = cpui::doctest::update_with(&[WINDOW_MAIN], &[WINDOW_MAIN], &waker, |ctrl| {
        app.apply_protection(Protection::Normal, t0 + Duration::from_secs(1), false, ctrl);
    });
    assert_eq!(app.policy.protection(), Protection::Fullscreen);
    let _ = cpui::doctest::update_with(&[WINDOW_MAIN], &[WINDOW_MAIN], &waker, |ctrl| {
        app.apply_protection(Protection::Normal, t0 + Duration::from_secs(2), false, ctrl);
    });
    assert_eq!(app.policy.protection(), Protection::Normal);
    assert!(app.phase.is_collapsed());
    assert_eq!(app.phase.dock_edge(), Some(Edge::Right));
    assert_eq!(app.phase.dock_anchor().map(|a| a.edge), Some(anchor.edge));
}

#[test]
fn pending_edge_reveal_defers_motion_until_post_show_sync() {
    let (mut app, waker, _) = crate::test_harness::new_headless_app_with_waker(false, true);
    let rect = Rect {
        x: 1520,
        y: 120,
        width: 400,
        height: 540,
    };
    let work = Rect {
        x: 0,
        y: 0,
        width: 1920,
        height: 1040,
    };
    let anchor = DockAnchor::new(Edge::Right, rect, work, 1.0, "DISPLAY1".into());
    app.settings.edge_hide = true;
    app.position_restored = true;
    app.phase.dock_at(anchor, true);
    app.pending_edge_reveal = true;
    app.pending_edge_reveal_animated = true;
    app.edge_progress = 1.0;
    app.edge_motion = None;

    // Intermediate ticks before `PostShowSync` must leave motion unarmed and window collapsed.
    let _ = cpui::doctest::update_with(&[WINDOW_MAIN], &[], &waker, |ctrl| {
        app.tick_window(true, ctrl);
    });
    assert!(app.pending_edge_reveal);
    assert!(app.edge_motion.is_none());
    assert!(app.phase.is_collapsed());

    // Once `PostShowSync` invokes `start_pending_edge_reveal`, motion starts cleanly from 1.0 -> 0.0.
    let _ = cpui::doctest::update_with(&[WINDOW_MAIN], &[], &waker, |ctrl| {
        app.start_pending_edge_reveal(ctrl);
    });
    assert!(!app.pending_edge_reveal);
    assert!(!app.phase.is_collapsed());
    let motion = app.edge_motion.expect("edge motion should be armed");
    assert_eq!(motion.from, 1.0);
    assert_eq!(motion.to, 0.0);
}

#[test]
fn manual_undock_clears_summon_return_anchor() {
    let (mut app, waker, _) = crate::test_harness::new_headless_app_with_waker(false, true);
    let rect = Rect {
        x: 500,
        y: 250,
        width: 400,
        height: 540,
    };
    let work = Rect {
        x: 0,
        y: 0,
        width: 1920,
        height: 1040,
    };
    let anchor = DockAnchor::new(
        Edge::TopRight,
        Rect {
            x: 1520,
            y: 0,
            width: 400,
            height: 540,
        },
        work,
        1.0,
        "DISPLAY1".into(),
    );
    app.settings.keep_dock_on_summon = true;
    app.settings.edge_hide = true;
    app.position_restored = true;
    app.summon_return_anchor = Some(anchor);
    app.phase.float_window();

    let _ = cpui::doctest::update_with(&[WINDOW_MAIN], &[], &waker, |ctrl| {
        app.finish_launcher_drag_release(0, Some((rect, work)), (700, 300), Instant::now(), ctrl);
    });
    assert_eq!(app.summon_return_anchor, None);
}

#[test]
fn multi_window_open_editor_save_keystroke_updates_store_and_main_grid() {
    use crate::test_harness::{MultiWindowHarness, first_group_and_category, new_headless_app};
    use cpui::accesskit::Role;

    let app = new_headless_app(false, false);
    let (_, cat_id) = first_group_and_category(&app);
    let mut mh = MultiWindowHarness::new(app);
    mh.collection = cat_id;
    mh.frame_main();

    // Open EditorWindow via UiCommand -> on_update -> Runner::apply simulation.
    // `MultiWindowHarness` simulates a headless host without Win32 HWNDs: `open_editor`
    // queues `pending_main_ready` (waiting for `main_hwnd != 0`), so verify the event
    // flows through `on_update` and drive `request_open_editor_window` directly across
    // the two-turn `Runner::apply` handshake.
    mh.open_windows.push(WINDOW_MAIN);
    mh.events
        .send(AppEvent::UiCommand(UiCommand::OpenEditor(0)));
    mh.pump_updates(2);
    assert!(
        !mh.pending_main_ready.is_empty(),
        "without a live main HWND, OpenEditor defers cleanly onto pending_main_ready"
    );
    mh.pending_main_ready.clear();
    mh.editor_state.collection_id = cat_id;
    mh.editor_state.generation = mh.editor_state.generation.wrapping_add(1);
    mh.editor_state.editing_id = 0;
    mh.editor_state.dirty = false;
    mh.editor_state.discard_confirm = false;
    mh.defer_control(|this, ctrl| {
        this.request_open_editor_window(0, ctrl);
    });
    mh.pump_updates(4);
    assert!(mh.is_visible(window_editor()));

    // First editor frame hydrates a new item; configure a Keystroke entry (synchronous save).
    mh.frame_editor();
    mh.editor_state.kind = 7;
    mh.editor_state.name = "Quick Shot".into();
    mh.editor_state.collection_id = cat_id;
    mh.editor_state
        .set_preview_keystroke(false, true, false, true, "K".into());
    mh.frame_editor();
    mh.frame_editor();

    // Click Add/Save via AccessKit and pump on_update so Editor closes cleanly.
    assert!(
        mh.a11y_click_bilingual_in(window_editor(), Some(Role::Button), "添加", "Add"),
        "expected Add button in EditorWindow AccessKit tree"
    );
    mh.pump_updates(4);
    assert!(!mh.is_visible(window_editor()));

    let entries = mh.store.entries().unwrap();
    assert_eq!(entries.len(), 1);
    let saved = &entries[0];
    assert_eq!(saved.name, "Quick Shot");
    assert_eq!(
        saved.target,
        Target::Keystroke {
            keys: "Ctrl+Shift+K".into(),
        }
    );

    // MainWindow renders the newly saved entry on its next frame.
    mh.frame_main();
    assert!(
        mh.main_view.last_grid_ids().contains(&saved.id),
        "saved entry id {} must appear in MainWindow grid {:?}",
        saved.id,
        mh.main_view.last_grid_ids()
    );
}

#[test]
fn multi_window_open_settings_toggle_switch_persists_to_store() {
    use crate::test_harness::{MultiWindowHarness, new_headless_app};
    use cpui::accesskit::Role;

    let app = new_headless_app(false, false);
    let mut mh = MultiWindowHarness::new(app);
    mh.settings_state.set_preview_locale(false);
    mh.settings.double_click = false;
    mh.frame_main();

    mh.open_windows.push(WINDOW_MAIN);
    mh.defer_control(|this, ctrl| {
        this.request_open_settings_window(ctrl);
    });
    mh.pump_updates(4);
    assert!(mh.is_visible(window_settings()));

    mh.frame_settings();
    assert!(
        mh.a11y_click_bilingual_in(
            window_settings(),
            Some(Role::Switch),
            "显示图标名称",
            "Show icon labels"
        ),
        "expected Show icon labels switch in SettingsWindow AccessKit tree"
    );
    mh.pump_updates(4);
    assert!(!mh.settings.show_icon_labels);
    assert!(!mh.store.settings().unwrap().show_icon_labels);
}

#[test]
fn multi_window_dirty_editor_close_opens_discard_modal_and_escape_keeps_editor_open() {
    use crate::test_harness::{MultiWindowHarness, assert_tree_invariants, new_headless_app};
    use cpui::{App, Key};

    let app = new_headless_app(false, false);
    let mut mh = MultiWindowHarness::new(app);
    mh.open_windows.push(WINDOW_MAIN);
    mh.editor_state.collection_id = mh.collection;
    mh.editor_state.generation = mh.editor_state.generation.wrapping_add(1);
    mh.editor_state.editing_id = 0;
    mh.editor_state.dirty = false;
    mh.editor_state.discard_confirm = false;
    mh.defer_control(|this, ctrl| {
        this.request_open_editor_window(0, ctrl);
    });
    mh.pump_updates(4);
    assert!(mh.is_visible(window_editor()));

    // Hydrate new entry and mark it dirty via real editor frame.
    mh.frame_editor();
    mh.editor_state.name = "Unsaved Draft".into();
    mh.frame_editor();
    assert!(mh.editor_state.dirty);

    // Requesting OS close opens the in-window discard confirmation modal instead of closing.
    assert!(!mh.close_requested(window_editor()));
    assert!(mh.editor_state.discard_confirm);
    assert!(mh.is_visible(window_editor()));

    mh.frame_editor();
    let tree = mh.a11y_tree_for(window_editor());
    assert_tree_invariants(&tree, 472.0, 492.0);

    // Pressing Escape dismisses only the discard confirmation modal while keeping Editor open.
    mh.editor_ctx.input.keys.push(Key::Escape);
    mh.frame_editor();
    mh.editor_ctx.input.keys.clear();
    assert!(!mh.editor_state.discard_confirm);
    assert!(mh.editor_state.open);
    assert!(mh.is_visible(window_editor()));
}

#[test]
fn docked_expanded_interaction_plan_eliminates_idle_62hz_polling() {
    let now = Instant::now();

    // Disabled edge-hide or blocked auto-collapse (pinned / search / modal / child) -> 0 Hz.
    assert_eq!(
        plan_docked_expanded_interaction(false, false, false, false, None, None, 300, now),
        DockInteractionPlan::None
    );
    assert_eq!(
        plan_docked_expanded_interaction(true, true, true, false, None, None, 300, now),
        DockInteractionPlan::None
    );

    // Pointer inside main client area -> gentle 250 ms fallback (not 16 ms).
    assert_eq!(
        plan_docked_expanded_interaction(true, false, true, false, None, None, 300, now),
        DockInteractionPlan::Fallback(DOCK_INSIDE_FALLBACK_INTERVAL)
    );

    // Active resize grace -> exact one-shot wakeup at grace deadline.
    let grace = now + Duration::from_millis(500);
    assert_eq!(
        plan_docked_expanded_interaction(true, false, false, false, Some(grace), None, 300, now),
        DockInteractionPlan::OneShot(grace)
    );

    // Pointer outside during leave-collapse countdown -> exact single wake_at deadline.
    let left_at = now - Duration::from_millis(120);
    assert_eq!(
        plan_docked_expanded_interaction(true, false, false, false, None, Some(left_at), 300, now),
        DockInteractionPlan::OneShot(left_at + Duration::from_millis(300))
    );
}

#[test]
fn should_poll_tick_flags_stops_poll_in_cloaked_dock_and_keeps_visible_strip_check() {
    // Cloak collapsed (`strip == 0`), normal protection, no child windows -> 0 Hz poll.
    assert!(!should_poll_tick_flags(
        true, false, false, false, true, true, true, false, 0, false, false
    ));
    // Visible edge strip (`strip > 0`) -> keeps lightweight 500 ms fullscreen rect check.
    assert!(should_poll_tick_flags(
        true, false, false, false, true, true, true, false, 4, false, false
    ));
    // Cloak collapsed while protection is active -> keeps poll to detect fullscreen exit.
    assert!(should_poll_tick_flags(
        false, false, false, false, true, true, true, false, 0, true, false
    ));
    // Expanded docked window -> keeps poll.
    assert!(should_poll_tick_flags(
        true, false, false, false, true, true, false, false, 0, false, false
    ));
    // Hidden to tray (not docked, normal protection) -> 0 Hz poll.
    assert!(!should_poll_tick_flags(
        false, false, false, false, false, true, false, false, 0, false, false
    ));
}

#[test]
fn redraw_dirty_flag_stays_clean_on_noop_poll_and_marks_on_state_change() {
    let (mut app, waker, _wakes) = crate::test_harness::new_headless_app_with_waker(false, true);
    app.main_opened = true;
    // Consume initial startup dirty bit.
    assert!(app.take_redraw_needed());
    assert!(!app.take_redraw_needed());

    // No-op PollTick on hidden/idle window must NOT request a CPUI redraw.
    app.events.send(AppEvent::PollTick);
    let _ = cpui::doctest::update_with(&[WINDOW_MAIN], &[WINDOW_MAIN], &waker, |ctrl| {
        app.on_update(ctrl);
    });
    assert!(!app.take_redraw_needed());

    // State-changing StatusMessage must request a CPUI redraw.
    app.events.send(AppEvent::Native(
        NativeSignal::StatusMessage("ok".into()),
        0,
    ));
    let _ = cpui::doctest::update_with(&[WINDOW_MAIN], &[WINDOW_MAIN], &waker, |ctrl| {
        app.on_update(ctrl);
    });
    assert!(app.take_redraw_needed());
    assert!(!app.take_redraw_needed());
}

#[test]
fn initial_icon_prefetch_limit_stays_tight_and_dark_mode_sync_deduplicates() {
    use raptim_core::model::LayoutMode;

    let mut app = crate::test_harness::new_headless_app(false, true);
    for mode in [
        LayoutMode::IconGrid,
        LayoutMode::Tile,
        LayoutMode::RegularList,
        LayoutMode::CompactList,
    ] {
        app.settings.set_default_layout_mode(mode);
        let limit = app.initial_icon_prefetch_limit();
        assert!(
            (48..=64).contains(&limit),
            "expected tight initial prefetch in 48..=64 for {mode:?}, got {limit}"
        );
    }

    // Native dark-mode sync only fires on first HWND bind, polarity change, or HWND change.
    assert!(app.should_sync_native_dark_mode(Some(0), 1001, false));
    assert!(!app.should_sync_native_dark_mode(Some(0), 1001, false));
    assert!(app.should_sync_native_dark_mode(Some(0), 1001, true));
    assert!(!app.should_sync_native_dark_mode(Some(0), 1001, true));
    assert!(app.should_sync_native_dark_mode(Some(0), 2002, true));
    assert!(app.should_sync_native_dark_mode(Some(1), 3003, false));
    assert!(!app.should_sync_native_dark_mode(Some(1), 3003, false));
}

#[test]
fn pending_edge_reveal_unoccludes_and_exits_collapsed_fast_path() {
    assert!(window_ops::should_mark_main_occluded(
        CollapsedAppearance::Cloaked,
        false
    ));
    assert!(!window_ops::should_mark_main_occluded(
        CollapsedAppearance::Cloaked,
        true
    ));
    assert!(!window_ops::should_mark_main_occluded(
        CollapsedAppearance::StripOnly,
        false
    ));
    assert!(!window_ops::should_mark_main_occluded(
        CollapsedAppearance::Normal,
        false
    ));

    let (mut app, waker, _) = crate::test_harness::new_headless_app_with_waker(false, true);
    let rect = Rect {
        x: 1520,
        y: 120,
        width: 400,
        height: 540,
    };
    let work = Rect {
        x: 0,
        y: 0,
        width: 1920,
        height: 1040,
    };
    let anchor = DockAnchor::new(Edge::Right, rect, work, 1.0, "DISPLAY1".into());
    app.settings.edge_hide = true;
    app.settings.edge_strip_visible = false;
    app.position_restored = true;
    app.phase.dock_at(anchor, true);
    app.edge_progress = 1.0;
    app.edge_motion = None;
    app.main_occluded_applied = true;

    let _ = cpui::doctest::update_with(&[WINDOW_MAIN], &[], &waker, |ctrl| {
        app.pending_edge_reveal = true;
        app.pending_edge_reveal_animated = true;
        app.sync_edge_appearance(ctrl);
    });
    assert!(
        app.main_view.edge_moving,
        "pending_edge_reveal must clear main_view's fully_collapsed blank fast path"
    );
    assert_eq!(app.pending_main_occluded, Some(false));
}
