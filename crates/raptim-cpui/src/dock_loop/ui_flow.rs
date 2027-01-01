//! Drive the same view, command queue, policy and SQLite store as the desktop app.
use super::*;
use crate::test_harness::{ViewHarness, make_url_entry, new_headless_app, seed_url_entries};
use cpui::{Key, Shortcut};
use raptim_core::{
    docking::DockAnchor, importing::ExternalDrop, model::LinkedFolder, platform::MonitorInfo,
    policy::Signals, windowing::Rect,
};

#[test]
fn incremental_and_single_commit_search_launch_the_same_exact_match() {
    for direct in [false, true] {
        for chunks in [&["g", "i", "t"][..], &["git"][..]] {
            let mut app = new_headless_app(false, true);
            app.settings.type_to_search = direct;
            let category = app.collection;
            let mut add = |name, url, position| {
                app.store
                    .save_entry(&make_url_entry(category, name, url, position))
                    .unwrap()
            };
            let partial = add("GitHub Desktop", "https://example.invalid/desktop", 0);
            let exact = add("Git", "https://example.invalid/git", 1);
            app.refresh().unwrap();
            let mut h = ViewHarness::main(app, 396.0, 540.0);
            h.frame();
            if !direct {
                h.press_shortcut(Shortcut::command('f'));
            }
            for chunk in chunks {
                h.type_text(chunk);
                h.frame();
            }
            assert_eq!(h.search_results, [exact, partial]);
            h.press_key(Key::Enter);
            h.pump_updates(4);
            assert_eq!(
                h.test_desktop.as_ref().unwrap().launches,
                [exact],
                "{direct} {chunks:?}"
            );
            assert_eq!(h.recent, [exact]);
        }
    }
}

#[test]
fn ime_confirmation_keeps_search_open_and_manual_selection_survives_refresh() {
    let mut app = new_headless_app(false, true);
    let category = app.collection;
    let ids = seed_url_entries(&mut app, category, 3, "笔记");
    let mut h = ViewHarness::main(app, 396.0, 540.0);
    h.frames(2);
    h.press_key(Key::End);
    h.press_shortcut(Shortcut::command('f'));
    h.ime_preedit("biji");
    h.ime_commit("笔记", true);
    h.pump_updates(4);
    assert!(h.test_desktop.as_ref().unwrap().launches.is_empty());
    assert_eq!(h.main_view.selected_id, ids[0]);
    h.press_key(Key::Down);
    h.refresh().unwrap();
    h.frame();
    h.press_key(Key::Enter);
    h.pump_updates(4);
    assert_eq!(h.test_desktop.as_ref().unwrap().launches, [ids[1]]);
    h.press_key(Key::Escape);
    assert!(!h.main_view.search_open);
    assert_eq!(h.main_view.selected_id, ids[2]);
}

#[test]
fn empty_recent_search_requires_selection_and_keeps_it_across_resize() {
    let mut app = new_headless_app(false, true);
    let category = app.collection;
    let ids = seed_url_entries(&mut app, category, 3, "Item");
    app.recent = ids.clone();
    let mut h = ViewHarness::main(app, 396.0, 540.0);
    h.frames(2);
    h.press_key(Key::End);
    assert_eq!(h.main_view.selected_id, ids[2]);
    h.press_shortcut(Shortcut::command('f'));
    h.frame();
    assert_eq!(h.search_results, ids);
    h.press_key(Key::Enter);
    h.pump_updates(4);
    assert!(h.test_desktop.as_ref().unwrap().launches.is_empty());
    h.type_text("i");
    assert_ne!(h.main_view.selected_id, 0);
    h.press_key(Key::Backspace);
    assert_eq!(h.main_view.selected_id, 0);
    h.press_key(Key::Down);
    h.press_key(Key::Down);
    for (width, scale) in [(780.0, 1.5), (396.0, 2.0), (396.0, 1.0)] {
        h.resize(width, 540.0, scale);
        h.frames(2);
        h.assert_a11y_and_layout_invariants(width, 540.0);
        assert_eq!(h.main_view.selected_id, ids[1]);
    }
    h.press_key(Key::Enter);
    h.pump_updates(4);
    assert_eq!(h.test_desktop.as_ref().unwrap().launches, [ids[1]]);
    assert_eq!(h.recent, [ids[1], ids[0], ids[2]]);
}

#[test]
fn grid_navigation_tracks_reorder_folds_and_category_changes_without_count_changes() {
    let mut app = new_headless_app(false, true);
    let current = app.collection;
    let other = app
        .store
        .save_collection(None, Some(app.group), "Other")
        .unwrap();
    let ids = seed_url_entries(&mut app, current, 2, "One");
    let extra = seed_url_entries(&mut app, other, 2, "Two");
    let mut h = ViewHarness::main(app, 396.0, 540.0);
    h.frames(3);
    assert_eq!(h.main_view.last_grid_ids(), ids);
    h.store.move_entry(ids[1], -1).unwrap();
    h.refresh().unwrap();
    h.frames(2);
    assert_eq!(h.main_view.last_grid_ids(), [ids[1], ids[0]]);
    h.collection = other;
    h.frames(2);
    assert_eq!(h.main_view.last_grid_ids(), extra);
    h.settings.hide_category_rail = true;
    h.browsing.collapsed.insert(other);
    h.frames(2);
    assert_eq!(h.main_view.last_grid_ids(), [ids[1], ids[0]]);
    h.browsing.collapsed.clear();
    h.browsing.collapsed.insert(current);
    h.frames(2);
    assert_eq!(h.main_view.last_grid_ids(), extra);
    h.press_key(Key::Home);
    assert_eq!(h.main_view.selected_id, extra[0]);
}

#[test]
fn search_commands_consume_enter_and_route_only_supported_actions() {
    use crate::state::EntryAction;
    let mut app = new_headless_app(false, true);
    let mut file = make_url_entry(app.collection, "Notes", "", 0);
    file.target = Target::File {
        path: r"C:\Notes.txt".into(),
    };
    let id = app.store.save_entry(&file).unwrap();
    let category = app.collection;
    let urls = seed_url_entries(&mut app, category, 2, "Notes");
    let mut h = ViewHarness::main(app, 396.0, 540.0);
    h.frames(2);
    h.press_shortcut(Shortcut::command('f'));
    h.type_text("notes");
    h.frames(2);
    assert_eq!(h.main_view.selected_id, id);
    h.drain_events();
    for (shortcut, expected) in [
        (Shortcut::command(Key::Enter), EntryAction::RevealInExplorer),
        (Shortcut::command('c').shift(), EntryAction::CopyTarget),
    ] {
        h.press_shortcut(shortcut);
        assert!(matches!(h.drain_events().as_slice(), [
            AppEvent::UiCommand(UiCommand::EntryAction { id: entry, action })
        ] if *entry == id && *action == expected));
    }
    h.press_key(Key::Down);
    assert_eq!(h.main_view.selected_id, urls[0]);
    h.press_shortcut(Shortcut::command(Key::Enter));
    assert!(h.drain_events().is_empty());
    h.press_shortcut(Shortcut::command('c').shift());
    assert!(matches!(h.drain_events().as_slice(), [
        AppEvent::UiCommand(UiCommand::EntryAction { id, action: EntryAction::CopyTarget })
    ] if *id == urls[0]));
    let before = h.deferred_control.len();
    h.press_shortcut(Shortcut::command('k'));
    assert_eq!(h.deferred_control.len(), before + 1);
    assert_eq!(h.main_view.search_query, "notes");
}

#[test]
fn numbered_search_results_respect_ime_batch_and_destructive_confirmation() {
    let mut app = new_headless_app(false, true);
    let category = app.collection;
    let ids = seed_url_entries(&mut app, category, 9, "Note");
    let mut restart = make_url_entry(category, "Restart", "", 9);
    restart.target = Target::SystemAction {
        action: raptim_core::model::SystemAction::Restart,
    };
    let restart_id = app.store.save_entry(&restart).unwrap();
    app.refresh().unwrap();
    app.recent = ids.clone();
    let mut h = ViewHarness::main(app, 396.0, 540.0);
    h.frames(2);
    h.press_shortcut(Shortcut::command('f'));
    h.frame();
    assert_eq!(h.main_view.selected_id, 0);
    h.press_shortcut(Shortcut::new('9').alt());
    h.pump_updates(3);
    assert_eq!(h.test_desktop.as_ref().unwrap().launches, [ids[8]]);
    h.main_view.batch_mode = true;
    h.press_shortcut(Shortcut::new('1').alt());
    h.press_shortcut(Shortcut::command(Key::Enter));
    assert!(h.browsing.selected.is_empty());
    h.main_view.batch_mode = false;
    h.ime_preedit("bi");
    h.press_shortcut(Shortcut::new('2').alt());
    h.pump_updates(3);
    assert_eq!(h.test_desktop.as_ref().unwrap().launches, [ids[8]]);
    h.ime_commit("Note 0", false);
    h.frame();
    assert_eq!(h.search_results, [ids[0]]);
    h.press_shortcut(Shortcut::new('2').alt());
    h.pump_updates(3);
    assert_eq!(h.test_desktop.as_ref().unwrap().launches, [ids[8]]);
    h.main_view.search_query = "Restart".into();
    h.refresh_search_results();
    h.press_shortcut(Shortcut::new('1').alt());
    h.pump_updates(3);
    assert_eq!(h.main_view.take_confirmed_action(), Some(restart_id));
    assert_eq!(h.test_desktop.as_ref().unwrap().launches, [ids[8]]);
}

#[test]
fn browser_drop_preserves_title_deduplicates_and_respects_read_only_categories() {
    let mut app = new_headless_app(false, false);
    let other = app
        .store
        .save_collection(None, Some(app.group), "Links")
        .unwrap();
    let current = app.collection;
    app.refresh().unwrap();
    let mut h = ViewHarness::main(app, 396.0, 540.0);
    h.events.send(AppEvent::ExternalDropHover {
        x: 0,
        y: 0,
        files: false,
    });
    h.pump_update();
    assert!(h.main_view.drop_hover);
    h.events.send(AppEvent::ExternalDropLeave);
    h.pump_update();
    assert!(!h.main_view.drop_hover);
    assert!(h.store.entries().unwrap().is_empty());

    let drop_url = || {
        AppEvent::ExternalDrop(ExternalDrop::BrowserUrl {
            url: "https://example.invalid/42".into(),
            title: "#42 Node.js".into(),
        })
    };
    h.main_view.external_category = other;
    h.events.send(drop_url());
    h.events.send(drop_url());
    h.pump_updates(4);
    let entries = h.store.entries().unwrap();
    assert_eq!(entries.len(), 1);
    assert_eq!(entries[0].name, "#42 Node.js");
    assert_eq!(entries[0].collection_id, other);
    assert_eq!(h.entries[0].id, entries[0].id);

    h.settings.linked_folders.push(LinkedFolder {
        collection_id: current,
        path: r".\ReadOnly".into(),
    });
    h.main_view.external_category = current;
    h.events.send(drop_url());
    h.pump_update();
    assert_eq!(h.store.entries().unwrap(), entries);
}

#[test]
fn app_link_drop_deduplicates_then_launches_the_selected_payload() {
    let mut h = ViewHarness::main(new_headless_app(false, true), 396.0, 540.0);
    h.frame();
    let link = "steam://run/730//+Map%20Dust/?mode=ABC#Part";
    h.events
        .send(AppEvent::ExternalDrop(ExternalDrop::BrowserUrl {
            url: link.into(),
            title: "Counter Strike".into(),
        }));
    h.pump_updates(4);
    let seq = h.library_mutation_seq;
    h.events.send(AppEvent::ExternalDrop(ExternalDrop::Text(
        link.replacen("steam", "STEAM", 1),
    )));
    h.pump_updates(4);
    assert_eq!(h.library_mutation_seq, seq);
    assert_eq!(h.entries.len(), 1);
    let id = h.entries[0].id;
    h.events.send(AppEvent::ExternalDrop(ExternalDrop::Text(
        "ms-settings:display\nDisplay\nsteam://open/library\nLibrary".into(),
    )));
    h.pump_updates(4);
    assert_eq!(h.entries.len(), 3);
    assert!(h.test_desktop.as_ref().unwrap().launches.is_empty());
    h.frames(2);
    h.press_shortcut(Shortcut::command('f'));
    h.type_text("Counter");
    h.frames(2);
    assert_eq!(h.search_results, [id]);
    h.press_key(Key::Enter);
    h.pump_updates(4);
    let desktop = h.test_desktop.as_ref().unwrap();
    assert_eq!(desktop.launches, [id]);
    assert_eq!(desktop.last_target.as_ref().unwrap().value(), link);
}

fn docked_app() -> CpuiApp {
    let mut app = new_headless_app(false, true);
    let work = Rect {
        x: 0,
        y: 0,
        width: 1920,
        height: 1040,
    };
    let window = Rect {
        width: 396,
        height: 540,
        ..work
    };
    let anchor = DockAnchor::new(Edge::BottomRight, window, work, 1.0, "Test".into());
    app.settings.edge_hide = true;
    app.main_base_logical = Some((window.width as f32, window.height as f32));
    app.phase.dock_at(anchor, false);
    app
}

#[test]
fn explicit_corner_hide_requires_fresh_pointer_entry_but_allows_summon() {
    for corner_only in [false, true] {
        let mut app = docked_app();
        let work = Rect {
            x: -1920,
            y: 40,
            width: 1920,
            height: 1040,
        };
        let anchor = DockAnchor::new(
            Edge::TopRight,
            Rect {
                width: 396,
                height: 540,
                ..work
            },
            work,
            1.5,
            "Test".into(),
        );
        app.phase.dock_at(anchor.clone(), false);
        app.settings.corner_reveal_only = corner_only;
        let click = (
            anchor.visible.x + anchor.visible.width - 20,
            anchor.visible.y + 20,
        );
        let outside = (anchor.visible.x - 20, anchor.visible.y + 20);
        let hotzone = anchor.reveal_hotzone_for_scope(1, corner_only);
        let tip = (hotzone.primary.x, hotzone.primary.y);
        let mut h = ViewHarness::main(app, 396.0, 540.0);
        h.frames(2);
        assert!(h.a11y_click_bilingual(None, "隐藏到托盘", "Hide to Tray"));
        h.pump_update();
        assert!(h.phase.is_collapsed());
        assert!(h.edge_motion.is_some());
        assert!(h.edge_dismiss_wait_for_exit);
        // The original X position still blocks reversal even after the HWND has moved away.
        assert!(!h.update_dismissal_hover_gate(click, Some(anchor.visible)));
        assert!(!h.update_dismissal_hover_gate(click, None));
        assert!(!h.update_dismissal_hover_gate(tip, None));
        assert!(h.update_dismissal_hover_gate(outside, None));
        assert!(h.update_dismissal_hover_gate(tip, None));
        // Genuine re-entry can now reverse the animation.
        h.defer_control(|app, ctrl| app.animate_edge(false, ctrl));
        h.pump_update();
        assert!(!h.phase.is_collapsed());
        assert!(!h.edge_dismiss_wait_for_exit);

        // Escape/OS close use the same explicit-dismiss path; a deliberate UI summon bypasses it.
        h.events.send(AppEvent::HideToTray);
        h.pump_update();
        assert!(h.phase.is_collapsed());
        assert!(!h.update_dismissal_hover_gate(click, None));
        h.defer_control(|app, ctrl| app.user_summon_edge(ctrl));
        h.pump_update();
        assert!(!h.phase.is_collapsed());
        assert!(!h.edge_dismiss_wait_for_exit);

        // A passive collapse never arms the explicit-dismiss gate.
        h.defer_control(|app, ctrl| app.animate_edge(true, ctrl));
        h.pump_update();
        assert!(h.phase.is_collapsed());
        assert!(h.update_dismissal_hover_gate(click, Some(anchor.visible)));

        // Drag-and-drop is a deliberate reveal, not a cursor release.
        h.events.send(AppEvent::HideToTray);
        h.pump_update();
        h.main_view.drop_hover = true;
        assert!(h.update_dismissal_hover_gate(click, Some(anchor.visible)));
    }
}

#[track_caller]
fn pump_while_hidden(h: &mut ViewHarness) {
    let report = h.pump_update();
    assert!(
        report.opened.is_empty()
            && report.shown.is_empty()
            && report.shown_unfocused.is_empty()
            && report.focused.is_empty(),
        "{report:?}"
    );
    assert!(h.hidden_windows.contains(&WINDOW_MAIN));
}

#[test]
fn changing_corner_reveal_area_discards_queued_side_hover() {
    use cpui::accesskit::{Role, Toggled};

    let mut app = docked_app();
    app.phase.set_collapsed(true);
    app.edge_progress = 1.0;
    app.settings_state.open = true;
    app.settings_state.page = 1;
    let mut h = ViewHarness::settings(app, 472.0, 1200.0);
    // Only the corner choices depend on the hover switch.
    h.settings.edge_hover_reveal = false;
    h.frames(2);
    let choices = h.a11y_nodes_by_role(Role::RadioButton);
    let choice = |state| {
        choices
            .iter()
            .find(|(_, node)| node.is_disabled() && node.toggled() == Some(state))
            .expect("corner reveal option disabled with hover off")
            .0
    };
    let tip = choice(Toggled::True);
    let side = choice(Toggled::False);
    h.settings.edge_hover_reveal = true;
    h.frames(2);
    assert!(h.a11y_click(side));
    h.defer_control(|app, ctrl| {
        let config = app.edge_watch_config(ctrl).unwrap();
        assert!(config.hotzone.secondary.is_some());
    });
    h.pump_update();
    assert!(!h.store.settings().unwrap().corner_reveal_only);

    let old_generation = h.edge_watch_gen;
    h.frame();
    assert!(h.a11y_click(tip));
    h.defer_control(|app, ctrl| {
        let config = app.edge_watch_config(ctrl).unwrap();
        assert!(config.hover_enabled);
        assert!(config.hotzone.secondary.is_none());
    });
    h.pump_update();
    assert!(h.store.settings().unwrap().corner_reveal_only);
    h.events.send(AppEvent::Native(
        NativeSignal::EdgeHoverReveal(old_generation),
        h.policy.ticket(),
    ));
    h.pump_update();
    assert!(h.phase.is_collapsed());
    assert!(!h.pending_edge_reveal);
    assert_eq!(h.phase.dock_edge(), Some(Edge::BottomRight));

    h.events.send(AppEvent::Native(
        NativeSignal::EdgeHoverReveal(h.edge_watch_gen),
        h.policy.ticket(),
    ));
    h.pump_update();
    assert!(h.pending_edge_reveal);
}

#[test]
fn file_drag_over_a_docked_strip_observes_dwell_cancellation_and_focus_policy() {
    let mut app = docked_app();
    app.phase.set_collapsed(true);
    app.edge_progress = 1.0;
    app.settings.edge_strip_visible = true;
    app.settings.edge_hover_reveal = true;
    app.settings.edge_reveal_delay_ms = 1000;
    app.scheduler = Some(crate::state::Scheduler::new());
    let mut h = ViewHarness::main(app, 396.0, 540.0);
    let hover = || AppEvent::ExternalDropHover {
        x: 0,
        y: 0,
        files: true,
    };
    h.events.send(hover());
    h.pump_update();
    let deadline = h.main_view.drop_reveal.unwrap();
    h.events.send(hover());
    h.pump_update();
    assert_eq!(h.main_view.drop_reveal, Some(deadline));
    assert_eq!(
        h.scheduler.as_ref().unwrap().next_deadline(),
        Some(deadline.0)
    );
    h.events.send(AppEvent::ExternalDropLeave);
    h.pump_update();
    assert!(h.main_view.drop_reveal.is_none());
    assert!(h.phase.is_collapsed());
    h.settings.edge_hover_reveal = false;
    h.events.send(hover());
    h.pump_update();
    assert!(h.main_view.drop_reveal.is_none());
    h.events.send(AppEvent::ExternalDropLeave);
    h.pump_update();
    h.settings.edge_hover_reveal = true;
    h.settings.edge_reveal_delay_ms = 0;
    h.events.send(hover());
    let reveal = h.pump_update();
    assert!(reveal.focused.is_empty());
    assert!(h.pending_edge_reveal);
    assert!(matches!(
        h.next_turn_events.as_slice(),
        [AppEvent::PostShowSync { focus_main: false }]
    ));
    assert!(h.main_view.drop_reveal.is_none());
    h.frame();
    let paint = h.pump_update();
    assert!(paint.focused.is_empty());
    assert!(!h.phase.is_collapsed());
    assert!(h.test_desktop.as_ref().unwrap().launches.is_empty());
}

#[test]
fn collapsed_corner_tracks_monitor_scale_and_taskbar_changes_without_showing() {
    let mut app = docked_app();
    app.phase.set_collapsed(true);
    let mut h = ViewHarness::main(app, 396.0, 540.0);
    h.hidden_windows.push(WINDOW_MAIN);
    let bounds = Rect {
        x: -1920,
        y: 0,
        width: 1920,
        height: 1080,
    };
    for (scale, taskbar_height) in [(1.5, 60), (1.5, 0), (1.0, 40)] {
        let work = Rect {
            height: bounds.height - taskbar_height,
            ..bounds
        };
        h.test_desktop.as_mut().unwrap().monitor = Some(MonitorInfo {
            name: "Other".into(),
            work,
            bounds,
            os_scale: scale,
        });
        h.events.send(AppEvent::Native(
            NativeSignal::DisplayChanged,
            h.policy.ticket(),
        ));
        pump_while_hidden(&mut h);
        assert!(h.phase.is_collapsed());
        let anchor = h.phase.dock_anchor().unwrap();
        assert_eq!(anchor.monitor, "Other");
        assert_eq!(anchor.os_scale, scale);
        assert_eq!(anchor.work, work);
        assert_eq!(anchor.edge, Edge::BottomRight);
        assert_eq!(anchor.visible.x + anchor.visible.width, work.x + work.width);
        assert_eq!(
            anchor.visible.y + anchor.visible.height,
            work.y + work.height
        );
    }
}

fn launch_keystroke_from_dock() -> ViewHarness {
    let mut app = docked_app();
    let mut entry = make_url_entry(app.collection, "Capture", "", 0);
    entry.target = Target::Keystroke {
        keys: "Ctrl+Shift+K".into(),
    };
    let id = app.store.save_entry(&entry).unwrap();
    app.refresh().unwrap();
    let mut h = ViewHarness::main(app, 396.0, 540.0);
    h.frames(2);
    h.press_key(Key::Home);
    h.press_key(Key::Enter);
    let hide = h.pump_update();
    assert!(hide.hidden.contains(&WINDOW_MAIN));
    assert_eq!(h.test_desktop.as_ref().unwrap().launches, [id]);
    assert!(h.main_view.busy);
    h
}

#[test]
fn keystroke_launch_requests_hide_then_restores_dock_without_focus() {
    let mut h = launch_keystroke_from_dock();
    pump_while_hidden(&mut h);
    assert!(!h.main_view.busy);
    assert!(h.phase.is_collapsed());
    assert_eq!(h.phase.dock_edge(), Some(Edge::BottomRight));
}

#[test]
fn game_dnd_starting_during_launch_blocks_the_pending_restore() {
    let mut h = launch_keystroke_from_dock();
    h.test_desktop.as_mut().unwrap().signals.strict_rule = true;
    pump_while_hidden(&mut h);
    assert!(!h.main_view.busy);
    assert_eq!(h.policy.protection(), Protection::Strict);
    assert!(h.restore_dock_after_launch.is_none());
    assert!(h.phase.dock_anchor().is_none());
}

#[test]
fn protection_blocks_summons_and_discards_stale_events_after_recovery() {
    for strict in [false, true] {
        let mut h = ViewHarness::main(docked_app(), 396.0, 540.0);
        let old_ticket = h.policy.ticket();
        h.test_desktop.as_mut().unwrap().signals = Signals {
            fullscreen_geometry: true,
            strict_rule: strict,
            ..Default::default()
        };
        h.last_evaluated -= EVAL_COOLDOWN;
        h.events.send(AppEvent::EvaluateProtection);
        assert!(h.pump_update().hidden.contains(&WINDOW_MAIN));
        assert_eq!(h.policy.hotkey_enabled(), !strict);
        for signal in [
            NativeSignal::Summon(SummonTrigger::Hotkey),
            NativeSignal::Summon(SummonTrigger::MiddleClick),
            NativeSignal::Summon(SummonTrigger::DesktopDoubleClick),
            NativeSignal::Summon(SummonTrigger::TaskbarDoubleClick),
            NativeSignal::EdgeHoverReveal(h.edge_watch_gen),
            NativeSignal::TrayShow,
            NativeSignal::TraySettings,
            NativeSignal::SecondaryInstanceSummon,
        ] {
            h.events.send(AppEvent::Native(signal, h.policy.ticket()));
        }
        pump_while_hidden(&mut h);
        assert!(h.pending_main_ready.is_empty());

        h.test_desktop.as_mut().unwrap().signals = Signals::default();
        h.last_evaluated -= EVAL_COOLDOWN;
        h.events.send(AppEvent::EvaluateProtection);
        pump_while_hidden(&mut h);
        assert_ne!(h.policy.protection(), Protection::Normal);
        h.defer_control(|app, ctrl| {
            app.apply_protection(
                Protection::Normal,
                Instant::now() + Duration::from_secs(1),
                false,
                ctrl,
            );
        });
        pump_while_hidden(&mut h);
        assert_eq!(h.policy.protection(), Protection::Normal);
        assert!(h.phase.is_collapsed());
        h.events
            .send(AppEvent::Native(NativeSignal::TrayShow, old_ticket));
        pump_while_hidden(&mut h);
        assert!(h.pending_main_ready.is_empty());
        // A fresh request reaches the point where the real host would supply an HWND.
        h.events
            .send(AppEvent::Native(NativeSignal::TrayShow, h.policy.ticket()));
        h.pump_update();
        assert!(!h.pending_main_ready.is_empty());
    }
}
