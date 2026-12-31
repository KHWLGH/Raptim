use super::*;
use cpui::{Key, KeyCode, Shortcut};
use raptim_core::{
    model::{Collection, Entry, Target},
    session::{GridLayout, GridNav},
};
use tempfile::tempdir;

#[test]
fn blank_window_drag_allowed_only_on_blank_background_press() {
    // Plain press on a pure background (no hit widget) or a whitelisted blank container.
    assert!(blank_window_drag_allowed(
        true, true, false, false, false, false
    ));
    assert!(blank_window_drag_allowed(
        true, true, false, false, true, true
    ));

    // Press on an interactive widget (tab, card, button, scrollbar) never drags the window.
    assert!(!blank_window_drag_allowed(
        true, true, false, false, true, false
    ));
    // No primary-button press, Ctrl held, or modal/overlay blocking background.
    assert!(!blank_window_drag_allowed(
        false, true, false, false, false, true
    ));
    assert!(!blank_window_drag_allowed(
        true, false, false, false, false, true
    ));
    assert!(!blank_window_drag_allowed(
        true, true, true, false, false, true
    ));
    assert!(!blank_window_drag_allowed(
        true, true, false, true, false, true
    ));
}

#[test]
fn blank_window_drag_zones_exclude_group_and_category_tabs() {
    use cpui::{App, Context, Offscreen};

    struct DragZoneHarness {
        app: CpuiApp,
        probes: Vec<(f32, f32)>,
        topmost_ids: Vec<Option<cpui::Id>>,
    }
    impl App for DragZoneHarness {
        fn ui(&mut self, ui: &mut Ui<'_>) {
            render(&mut self.app, ui);
            self.topmost_ids = self
                .probes
                .iter()
                .map(|&(x, y)| ui.topmost_widget_at(x, y))
                .collect();
        }
    }

    let app = crate::test_harness::new_headless_app(false, true);

    let (light, _) = crate::theme::themes();
    let mut surface = Offscreen::new(720.0, 420.0, 1.0).unwrap();
    let mut ctx = Context::new(light);
    let mut harness = DragZoneHarness {
        app,
        probes: Vec::new(),
        topmost_ids: Vec::new(),
    };
    for _ in 0..3 {
        ctx.frame(&mut surface, &mut harness);
    }

    let blanks = harness.app.main_view.blank_drag_zones_prev.clone();
    assert!(
        !blanks.is_empty(),
        "blank background widgets should register"
    );

    let mut tab_centers = Vec::new();
    for r in harness.app.main_view.group_rects.values() {
        tab_centers.push((r.x + r.w * 0.5, r.y + r.h * 0.5));
    }
    for r in harness.app.main_view.cat_rects.values() {
        tab_centers.push((r.x + r.w * 0.5, r.y + r.h * 0.5));
    }
    assert!(!tab_centers.is_empty(), "group/category tab rects exist");

    // Sample a grid of points over the window: find ones that qualify as blank background.
    let area = harness.app.main_view.grid_area_rect;
    assert!(area.w > 0.0 && area.h > 0.0);
    let mut blank_samples = Vec::new();
    for i in 1..8 {
        for j in 1..8 {
            blank_samples.push((
                area.x + area.w * i as f32 / 8.0,
                area.y + area.h * j as f32 / 8.0,
            ));
        }
    }

    let n_tabs = tab_centers.len();
    harness.probes = tab_centers.into_iter().chain(blank_samples).collect();
    ctx.frame(&mut surface, &mut harness);
    for (i, top) in harness.topmost_ids[..n_tabs].iter().enumerate() {
        assert!(
            top.is_none_or(|id| !blanks.contains(&id)),
            "tab #{i} at {:?} must not be a blank drag zone",
            harness.probes[i]
        );
    }
    let blank_hits = harness.topmost_ids[n_tabs..]
        .iter()
        .filter(|top| top.is_none_or(|id| blanks.contains(&id)))
        .count();
    assert_eq!(
        blank_hits, 0,
        "workspace left-drag is reserved for marquee, not window move"
    );
}

#[test]
fn marquee_selection_ids_unions_base_and_intersections() {
    let items = vec![
        (1, cpui::Rect::new(10.0, 10.0, 50.0, 50.0)),
        (2, cpui::Rect::new(70.0, 10.0, 50.0, 50.0)),
        (3, cpui::Rect::new(130.0, 10.0, 50.0, 50.0)),
        (4, cpui::Rect::new(10.0, -60.0, 50.0, 50.0)),
    ];
    let clip = cpui::Rect::new(0.0, 0.0, 200.0, 100.0);
    // Box covers item 1 fully, overlaps item 2 slightly, extends above clip to touch hidden item 4.
    let m = cpui::Rect::new(5.0, -20.0, 70.0, 65.0);
    let sel = marquee_selection_ids_clipped(&items, m, clip, &[]);
    assert_eq!(sel, std::collections::HashSet::from([1, 2]));
    let additive = marquee_selection_ids_clipped(&items, m, clip, &[3]);
    assert_eq!(additive, std::collections::HashSet::from([1, 2, 3]));
}

#[test]
fn multi_selected_drop_to_category_moves_batch_and_preserves_on_clash() {
    let dir = tempdir().unwrap();
    let mut app = CpuiApp::new_headless_for_preview(dir.path().to_path_buf(), false, true).unwrap();
    app.store.ensure_categories().unwrap();
    app.refresh().unwrap();
    let cat_a = app.collection;
    let group_id = app
        .collections
        .iter()
        .find(|c| c.id == cat_a)
        .and_then(|c| c.parent_id)
        .unwrap();
    let cat_b = app
        .store
        .save_collection(None, Some(group_id), "DestB")
        .unwrap();
    let cat_c = app
        .store
        .save_collection(None, Some(group_id), "DestC")
        .unwrap();

    let mut save = |cat: i64, name: &str, url: &str| -> i64 {
        app.store
            .save_entry(&Entry {
                id: 0,
                collection_id: cat,
                name: name.into(),
                target: Target::Url { url: url.into() },
                icon: Vec::new(),
                aliases: String::new(),
                notes: String::new(),
                position: 0,
            })
            .unwrap()
    };
    let id1 = save(cat_a, "One", "https://example.com/one");
    let id2 = save(cat_a, "Two", "https://example.com/two");
    let id3 = save(cat_a, "Three", "https://example.com/three");
    let id4 = save(cat_a, "Four", "https://example.com/four");
    save(cat_c, "DupThree", "https://example.com/three");
    app.refresh().unwrap();

    // Normal multi-selection drag to cat_b moves both selected items and clears selection.
    app.browsing.selected = std::collections::HashSet::from([id1, id2]);
    execute_internal_drop(
        &mut app,
        DragPayload::Entry {
            id: id1,
            name: "One".into(),
            source_category: cat_a,
            kind: 5,
        },
        DropAction::CategoryEnd { dest_cat: cat_b },
        false,
    );
    let entries = app.store.entries().unwrap();
    assert_eq!(
        entries.iter().find(|e| e.id == id1).unwrap().collection_id,
        cat_b
    );
    assert_eq!(
        entries.iter().find(|e| e.id == id2).unwrap().collection_id,
        cat_b
    );
    assert!(app.browsing.selected.is_empty());

    // Conflicting batch drop to cat_c is atomic: preview flags clash and neither moves.
    app.browsing.selected = std::collections::HashSet::from([id3, id4]);
    let (preview_valid, preview_clash, _) = preview_entry_drop(&mut app, id4, cat_a, cat_c, false);
    assert!(
        !preview_valid,
        "batch preview must report clash on sibling item"
    );
    assert!(preview_clash, "batch preview must mark clash=true");

    execute_internal_drop(
        &mut app,
        DragPayload::Entry {
            id: id3,
            name: "Three".into(),
            source_category: cat_a,
            kind: 5,
        },
        DropAction::CategoryEnd { dest_cat: cat_c },
        false,
    );
    let entries = app.store.entries().unwrap();
    assert_eq!(
        entries.iter().find(|e| e.id == id3).unwrap().collection_id,
        cat_a
    );
    assert_eq!(
        entries.iter().find(|e| e.id == id4).unwrap().collection_id,
        cat_a
    );
    assert_eq!(app.browsing.selected.len(), 2);

    // Cross-category drop onto a card slot (`EntrySlot`) also moves the entire selection atomically.
    let anchor_id = entries.iter().find(|e| e.id == id1).unwrap().id;
    execute_internal_drop(
        &mut app,
        DragPayload::Entry {
            id: id3,
            name: "Three".into(),
            source_category: cat_a,
            kind: 5,
        },
        DropAction::EntrySlot {
            before_id: anchor_id,
            after: false,
            dest_cat: cat_b,
        },
        false,
    );
    let entries = app.store.entries().unwrap();
    assert_eq!(
        entries.iter().find(|e| e.id == id3).unwrap().collection_id,
        cat_b
    );
    assert_eq!(
        entries.iter().find(|e| e.id == id4).unwrap().collection_id,
        cat_b
    );
    assert!(app.browsing.selected.is_empty());
}

#[test]
fn ui_flow_drop_targets_the_program_under_release_and_preserves_saved_arguments() {
    use crate::test_harness::{ViewHarness, make_url_entry, new_headless_app};
    use raptim_core::importing::ExternalDrop;

    let mut app = new_headless_app(false, true);
    let mut program = make_url_entry(app.collection, "Editor", "", 0);
    let mut ids = Vec::new();
    for name in ["First", "Second"] {
        program.name = name.into();
        program.target = Target::Program {
            path: format!(r".\{name}.exe"),
            arguments: "--new-window".into(),
            working_dir: r".\work".into(),
            elevated: false,
            show: Default::default(),
        };
        ids.push(app.store.save_entry(&program).unwrap());
    }
    app.refresh().unwrap();
    let original = app.store.entries().unwrap();
    let mut h = ViewHarness::main(app, 396.0, 540.0);
    h.frames(4);
    let hover = |rect: Rect, files| AppEvent::ExternalDropHover {
        x: (rect.x + rect.w * 0.5).round() as i32,
        y: (rect.y + rect.h * 0.5).round() as i32,
        files,
    };
    let item = |id| {
        h.main_view
            .marquee_item_rects
            .iter()
            .find(|(key, _)| *key == id)
            .unwrap()
            .1
    };
    let (first, second) = (item(ids[0]), item(ids[1]));
    h.events.send(hover(first, false));
    h.pump_update();
    h.frame();
    assert!(external_program(&h).is_none());
    assert_eq!(external_drop_category(&h), h.collection);
    h.events.send(hover(first, true));
    h.pump_update();
    h.frame();
    let (target, marker) = external_program(&h).unwrap();
    assert_eq!(target.id, ids[0]);
    assert_eq!(marker, first.intersect(h.main_view.marquee_clip_rect));
    let files = || {
        AppEvent::ExternalDrop(ExternalDrop::Files(vec![
            r"C:\中文 文件\A&B.txt".into(),
            r"D:\folder\".into(),
        ]))
    };
    // Move to the other item and release without an intervening paint.
    h.events.send(hover(second, true));
    h.events.send(files());
    h.pump_updates(4);
    let desktop = h.test_desktop.as_ref().unwrap();
    assert_eq!(desktop.launches, [ids[1]]);
    let Some(Target::Program {
        path,
        arguments,
        working_dir,
        ..
    }) = &desktop.last_target
    else {
        panic!("expected a program launch")
    };
    assert!(path.ends_with(r"\Second.exe"));
    assert!(working_dir.ends_with(r"\work"));
    assert_eq!(
        arguments,
        r#"--new-window "C:\中文 文件\A&B.txt" "D:\folder\\""#
    );
    assert!(h.pending_files.is_empty());
    assert_eq!(h.store.entries().unwrap(), original);
    assert_eq!(h.recent, [ids[1]]);

    h.test_desktop.as_mut().unwrap().signals.strict_rule = true;
    h.last_evaluated -= Duration::from_secs(1);
    h.events.send(hover(second, true));
    h.events.send(files());
    h.pump_updates(3);
    assert_eq!(h.test_desktop.as_ref().unwrap().launches, [ids[1]]);
    assert!(h.pending_files.is_empty());
}

#[test]
fn ui_flow_file_drop_on_category_or_blank_space_queues_import() {
    use crate::test_harness::{ViewHarness, new_headless_app};
    use raptim_core::importing::ExternalDrop;
    let mut app = new_headless_app(false, true);
    let current = app.collection;
    let other = app
        .store
        .save_collection(None, Some(app.group), "Other")
        .unwrap();
    app.refresh().unwrap();
    let mut h = ViewHarness::main(app, 396.0, 540.0);
    h.frames(4);
    for (rect, expected) in [
        (h.main_view.cat_rects[&other], other),
        (h.main_view.grid_area_rect, current),
    ] {
        h.events.send(AppEvent::ExternalDropHover {
            x: (rect.x + rect.w * 0.5).round() as i32,
            y: (rect.y + rect.h * 0.5).round() as i32,
            files: true,
        });
        h.pump_update();
        h.frame();
        assert_eq!(external_drop_category(&h), expected);
        assert_eq!(
            h.main_view.drop_category_rect(expected),
            Some(h.main_view.cat_rects[&expected])
        );
        h.events
            .send(AppEvent::ExternalDrop(ExternalDrop::Files(vec![
                r"C:\note.txt".into(),
            ])));
        h.pump_update();
        assert_eq!(
            h.pending_files.pop(),
            Some((r"C:\note.txt".into(), expected))
        );
        assert!(h.test_desktop.as_ref().unwrap().launches.is_empty());
    }
}

#[test]
fn ui_flow_waterfall_drop_marker_follows_the_sticky_header_during_scroll() {
    use crate::test_harness::{ViewHarness, new_headless_app, seed_url_entries};
    use raptim_core::importing::ExternalDrop;

    let mut app = new_headless_app(false, false);
    let first = app.collection;
    let second = app
        .store
        .save_collection(None, Some(app.group), "Games")
        .unwrap();
    seed_url_entries(&mut app, first, 12, "First");
    seed_url_entries(&mut app, second, 30, "Second");
    app.settings.hide_category_rail = true;
    let mut h = ViewHarness::main(app, 396.0, 420.0);
    h.frames(4);

    let (_, item) = h.main_view.marquee_item_rects[0];
    let (x, y) = (item.x + item.w * 0.5, item.y + item.h * 0.5);
    h.main_view.external_hover(x, y, true);
    h.frame();
    assert_eq!(external_drop_category(&h), first);

    // The pointer stays still while the second section scrolls underneath it.
    let start = h.main_view.last_grid_layout.section_y(second).unwrap() as f32;
    h.main_view.pending_grid_scroll = Some(start + item.h);
    h.frames(4);
    assert_eq!(external_drop_category(&h), second);
    let marker = h.main_view.drop_category_rect(second).unwrap();
    assert!(marker.y >= h.main_view.grid_area_rect.y);
    assert!(marker.bottom() <= h.main_view.marquee_clip_rect.y);

    // Release over the pinned header before another paint.
    h.main_view
        .external_hover(marker.x + marker.w * 0.5, marker.y + marker.h * 0.5, true);
    h.events
        .send(AppEvent::ExternalDrop(ExternalDrop::Files(vec![
            r"C:\Game.url".into(),
        ])));
    h.pump_update();
    assert_eq!(h.pending_files.pop(), Some((r"C:\Game.url".into(), second)));
    assert!(!h.main_view.drop_hover);
}

#[test]
fn ui_flow_steam_shortcuts_import_once_with_their_local_game_icon() {
    use crate::test_harness::{ViewHarness, new_headless_app};
    use raptim_core::{icons, importing::ExternalDrop, platform};
    let dir = tempfile::tempdir().unwrap();
    let game = dir.path().join("游戏 730.URL");
    let icon = dir.path().join("game icon.ico");
    std::fs::copy(
        std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../ui/icons/raptim.ico"),
        &icon,
    )
    .unwrap();
    let link = "steam://run/730//+Map%20Dust/?mode=ABC#Part";
    std::fs::write(&game, format!(
        "\u{feff}[InternetShortcut]\r\nURL={link}\r\nIconIndex=0\r\nIconFile=\"game icon.ico\"\r\n"
    )).unwrap();
    let wrapper = platform::create_shortcut_in(
        dir.path(),
        "Game",
        &Target::File {
            path: game.to_string_lossy().into_owned(),
        },
    )
    .unwrap();
    let settings = dir.path().join("显示.url");
    std::fs::write(&settings, "[InternetShortcut]\nURL=ms-settings:display").unwrap();
    let mut app = new_headless_app(false, true);
    let other = app
        .store
        .save_collection(None, Some(app.group), "Other")
        .unwrap();
    app.refresh().unwrap();
    let mut h = ViewHarness::main(app, 396.0, 540.0);
    h.frames(3);
    let category = h.main_view.cat_rects[&other];
    h.events.send(AppEvent::ExternalDropHover {
        x: (category.x + category.w * 0.5) as i32,
        y: (category.y + category.h * 0.5) as i32,
        files: true,
    });
    h.events
        .send(AppEvent::ExternalDrop(ExternalDrop::Files(vec![
            game.clone(),
            wrapper,
            settings,
        ])));
    h.pump_update();
    assert_eq!(h.pending_files.len(), 3);
    h.last_drop -= Duration::from_secs(1);
    h.events.send(AppEvent::PollTick);
    h.pump_until(|app| !app.importing);
    let entries = h.store.entries().unwrap();
    assert_eq!(entries.len(), 2);
    assert!(entries.iter().all(|e| e.collection_id == other));
    let imported = entries.iter().find(|e| e.target.value() == link).unwrap();
    assert_eq!(imported.name, "游戏 730");
    assert_eq!(
        h.store.icon_bytes(imported.id).unwrap(),
        icons::from_file(&icon).unwrap()
    );
    assert!(
        entries
            .iter()
            .any(|e| e.target.value() == "ms-settings:display")
    );
    assert!(game.is_file());
    let seq = h.library_mutation_seq;
    h.main_view.external_category = other;
    h.events
        .send(AppEvent::ExternalDrop(ExternalDrop::Text(link.into())));
    h.pump_update();
    assert_eq!(h.library_mutation_seq, seq);
    assert!(h.test_desktop.as_ref().unwrap().launches.is_empty());
}

#[test]
fn marquee_drag_on_workspace_blank_selects_items_without_window_drag() {
    use crate::test_harness::{ViewHarness, new_headless_app, seed_url_entries};

    let mut app = new_headless_app(false, true);
    let cat_a = app.collection;
    seed_url_entries(&mut app, cat_a, 4, "Item");

    let mut h = ViewHarness::main(app, 720.0, 420.0);
    h.frames(4);

    let mut ir: Vec<(i64, cpui::Rect)> = h.main_view.marquee_item_rects.clone();
    assert!(ir.len() >= 4, "expected at least 4 rendered item cards");
    ir.sort_unstable_by_key(|(id, _)| *id);
    // Choose a start point strictly inside `marquee_clip_rect` and outside every item rect
    // without assuming a specific inter-card gap width.
    let target_a = ir[0];
    let r0 = target_a.1;
    let clip = h.main_view.marquee_clip_rect;
    let x0 = (r0.x + clip.x) * 0.5;
    let y0 = (r0.y + clip.y) * 0.5;
    let x1 = r0.x + r0.w * 0.5;
    let y1 = r0.y + r0.h * 0.5;
    let on_item = h
        .main_view
        .marquee_item_rects
        .iter()
        .any(|(_, r)| point_in_rect(r, x0, y0));
    assert!(
        point_in_rect(&clip, x0, y0) && !on_item,
        "start corner must be blank inside clip"
    );

    h.drain_events();
    // Drag into target_a center so we never touch neighboring cards.
    h.drag((x0, y0), (x1, y1), 2);

    let got_window_drag = h
        .drain_events()
        .into_iter()
        .any(|ev| matches!(ev, AppEvent::UiCommand(UiCommand::StartBlankDrag)));
    assert!(!got_window_drag, "marquee must not start window drag");
    assert!(
        h.main_view.marquee_rect.is_none(),
        "marquee box cleared on release"
    );
    assert_eq!(
        h.browsing.selected.len(),
        1,
        "marquee enclosing one item rect should select exactly that 1 item"
    );
    assert!(h.browsing.selected.contains(&target_a.0));
}

#[test]
fn marquee_clears_keyboard_focus_so_enter_cannot_launch_stale_item_and_escape_clears_selection() {
    use crate::test_harness::{ViewHarness, new_headless_app, seed_url_entries};

    let mut app = new_headless_app(false, true);
    let cat_a = app.collection;
    let ids = seed_url_entries(&mut app, cat_a, 4, "Item");
    app.main_view.selected_id = ids[0];
    app.main_view.keyboard_focus = true;

    let mut h = ViewHarness::main(app, 720.0, 420.0);
    h.frames(4);

    let clip = h.main_view.marquee_clip_rect;
    let r1 = h
        .main_view
        .marquee_item_rects
        .iter()
        .find(|(id, _)| *id == ids[1])
        .map(|(_, r)| *r)
        .unwrap();
    let sx = (clip.x + r1.x) * 0.5;
    let sy = (clip.y + r1.y) * 0.5;
    h.drain_events();
    h.drag((sx, sy), (r1.x + r1.w * 0.5, r1.y + r1.h * 0.5), 2);

    assert!(!h.browsing.selected.is_empty());
    assert_eq!(h.main_view.selected_id, 0);
    assert!(!h.main_view.keyboard_focus);

    // Press Enter: must NOT launch the previously focused item ids[0].
    h.drain_events();
    h.press_key(cpui::Key::Enter);
    let launched: Vec<i64> = h
        .drain_events()
        .into_iter()
        .filter_map(|ev| match ev {
            AppEvent::UiCommand(UiCommand::LaunchEntry { id, .. }) => Some(id),
            _ => None,
        })
        .collect();
    assert!(
        launched.is_empty(),
        "Enter must not launch stale item: {launched:?}"
    );

    // Press Escape: must clear marquee selection without emitting CollapseOrHideOnEscape.
    h.press_key(cpui::Key::Escape);
    let hid = h
        .drain_events()
        .into_iter()
        .any(|ev| matches!(ev, AppEvent::UiCommand(UiCommand::CollapseOrHideOnEscape)));
    assert!(!hid, "Escape must clear marquee selection before hiding");
    assert!(h.browsing.selected.is_empty());
}

#[test]
fn batch_scrollbar_drag_does_not_arm_marquee_or_clear_checks() {
    use crate::test_harness::{ViewHarness, new_headless_app, seed_url_entries};

    let mut app = new_headless_app(false, true);
    let cat_a = app.collection;
    let ids = seed_url_entries(&mut app, cat_a, 40, "ScrollItem");
    let first_id = ids[0];
    app.main_view.batch_mode = true;
    app.browsing.selected.insert(first_id);

    let mut h = ViewHarness::main(app, 560.0, 320.0);
    h.frames(4);

    let area = h.main_view.grid_area_rect;
    let sb_x = area.right() - 6.0;
    let sb_y = area.y + 40.0;
    h.ctx.input.pointer = Some((sb_x, sb_y));
    h.ctx.input.pressed = true;
    h.ctx.input.down = true;
    h.frame();
    h.ctx.input.pressed = false;
    h.ctx.input.pointer = Some((sb_x, sb_y + 120.0));
    h.frames(2);
    assert!(!h.main_view.marquee_active);
    assert!(h.browsing.selected.contains(&first_id));
    h.ctx.input.released = true;
    h.ctx.input.down = false;
    h.frame();
    h.ctx.input.released = false;
    assert!(h.browsing.selected.contains(&first_id));
}

#[test]
fn scrolled_marquee_excludes_cards_above_viewport_clip() {
    use crate::test_harness::{ViewHarness, new_headless_app, seed_url_entries};

    let mut app = new_headless_app(false, true);
    let cat_a = app.collection;
    seed_url_entries(&mut app, cat_a, 60, "ClipItem");
    app.main_view.pending_grid_scroll = Some(220.0);

    let mut h = ViewHarness::main(app, 560.0, 320.0);
    h.frames(6);

    let clip = h.main_view.marquee_clip_rect;
    let offscreen_ids: Vec<i64> = h
        .main_view
        .marquee_item_rects
        .iter()
        .filter(|(_, r)| r.bottom() <= clip.y)
        .map(|(id, _)| *id)
        .collect();
    assert!(
        !offscreen_ids.is_empty(),
        "expected virtualized overscan cards above viewport"
    );

    let sx = clip.x + 2.0;
    let sy = clip.y + 20.0;
    // Drag far above the viewport clip (toward title bar).
    h.drag((sx, sy), (clip.x + clip.w * 0.8, 0.0), 2);
    for oid in offscreen_ids {
        assert!(
            !h.browsing.selected.contains(&oid),
            "off-screen card {oid} above clip must not be marquee-selected"
        );
    }
}

#[test]
fn app_logo_ico_decodes_into_bitmap() {
    let bmp = crate::icons::app_logo_bitmap().expect("embedded raptim.ico should decode");
    let (w, h) = bmp.size();
    assert!(w > 0 && h > 0);
}

#[test]
fn dock_insets_cover_all_edges_and_corners() {
    assert_eq!(dock_insets(Some(Edge::Left), 8.0), (8.0, 0.0, 0.0, 0.0));
    assert_eq!(dock_insets(Some(Edge::Right), 8.0), (0.0, 8.0, 0.0, 0.0));
    assert_eq!(dock_insets(Some(Edge::Top), 8.0), (0.0, 0.0, 8.0, 0.0));
    assert_eq!(dock_insets(Some(Edge::TopLeft), 8.0), (8.0, 0.0, 8.0, 0.0));
    assert_eq!(dock_insets(Some(Edge::TopRight), 8.0), (0.0, 8.0, 8.0, 0.0));
    assert_eq!(
        dock_insets(Some(Edge::BottomLeft), 8.0),
        (8.0, 0.0, 0.0, 8.0)
    );
    assert_eq!(
        dock_insets(Some(Edge::BottomRight), 8.0),
        (0.0, 8.0, 0.0, 8.0)
    );
    assert_eq!(dock_insets(None, 8.0), (0.0, 0.0, 0.0, 0.0));
    assert_eq!(dock_insets(Some(Edge::Left), 0.0), (0.0, 0.0, 0.0, 0.0));
}

#[test]
fn escape_layer_priority_matches_spec() {
    let mut s = MainViewState::default();
    assert_eq!(
        input::resolve_escape_layer(&s, false),
        input::EscapeAction::DelegateCollapseOrHide
    );

    assert_eq!(
        input::resolve_escape_layer(&s, true),
        input::EscapeAction::ClearedSelection
    );

    s.selected_id = 42;
    assert_eq!(
        input::resolve_escape_layer(&s, false),
        input::EscapeAction::ClearedSelection
    );

    s.batch_mode = true;
    assert_eq!(
        input::resolve_escape_layer(&s, true),
        input::EscapeAction::ExitedBatchMode
    );

    s.search_open = true;
    assert_eq!(
        input::resolve_escape_layer(&s, false),
        input::EscapeAction::ClosedSearch
    );

    s.inline_edit = Some(InlineEdit::RenameCollection(1));
    assert_eq!(
        input::resolve_escape_layer(&s, false),
        input::EscapeAction::CancelledInlineName
    );

    s.batch_popover_open = true;
    assert_eq!(
        input::resolve_escape_layer(&s, false),
        input::EscapeAction::ClosedBatchPopover
    );

    s.modal = Some(MainModal::DeleteEntry {
        id: 7,
        name: "Item".into(),
    });
    assert!(s.modal_open());
    assert_eq!(
        input::resolve_escape_layer(&s, false),
        input::EscapeAction::ClosedModal
    );

    s.drag.active = Some(DragPayload::Entry {
        id: 7,
        name: "Item".into(),
        source_category: 2,
        kind: 0,
    });
    assert_eq!(
        input::resolve_escape_layer(&s, false),
        input::EscapeAction::CancelledDrag
    );
}

#[test]
fn modal_open_covers_all_m3_modals() {
    let mut s = MainViewState::default();
    assert!(!s.modal_open());

    for (modal, expected_kind) in [
        (
            MainModal::DeleteEntry {
                id: 1,
                name: "Item".into(),
            },
            MainModalKind::DeleteEntry,
        ),
        (
            MainModal::ConfirmSystemAction {
                id: 2,
                label: "Shutdown".into(),
            },
            MainModalKind::ConfirmSystemAction,
        ),
        (
            MainModal::RelocateEntry {
                id: 3,
                message: "Missing".into(),
                relocatable: true,
            },
            MainModalKind::RelocateEntry,
        ),
        (
            MainModal::DeleteCollection(DeleteCollectionModal {
                id: 1,
                name: "G".into(),
                is_group: true,
                has_content: false,
                destinations: vec![],
                selected_dest: 0,
                discard: false,
                error: String::new(),
            }),
            MainModalKind::DeleteCollection,
        ),
        (
            MainModal::CollectionIconPicker {
                id: 1,
                name: "G".into(),
                error: String::new(),
            },
            MainModalKind::CollectionIconPicker,
        ),
        (
            MainModal::ConfirmLinkFolder(ConfirmLinkModal {
                category_id: 2,
                category_name: "Cat".into(),
                path: "C:\\Tools".into(),
                existing_count: 3,
            }),
            MainModalKind::ConfirmLinkFolder,
        ),
        (
            MainModal::BatchTarget(BatchTargetModal {
                action: BatchAction::Move,
                destination: 0,
                expanded: HashSet::new(),
                cursor: 0,
                error: String::new(),
            }),
            MainModalKind::BatchTarget,
        ),
        (
            MainModal::BatchDeleteConfirm {
                error: String::new(),
            },
            MainModalKind::BatchDeleteConfirm,
        ),
    ] {
        s.modal = Some(modal);
        assert!(s.modal_open());
        assert_eq!(s.modal_kind(), Some(expected_kind));
        s.dismiss_modal();
        assert!(!s.modal_open());
    }
}

#[test]
fn internal_drag_guard_fast_swipe_suppresses_click_and_deliberate_drag_executes_drop() {
    let now = Instant::now();
    let payload = DragPayload::Entry {
        id: 10,
        name: "App".into(),
        source_category: 2,
        kind: 0,
    };
    let mut drag = InternalDragState::default();

    // 1. Fast swipe (< 180ms, >= 12 DIP) neither launches nor drags; suppresses click on release.
    drag.begin_candidate(payload.clone(), Rect::default(), (10.0, 10.0), now);
    let (drop1, repaint1) = drag.step(
        Some((60.0, 10.0)),
        true,
        false,
        false,
        false,
        now + Duration::from_millis(40),
    );
    assert!(drop1.is_none());
    assert!(drag.active.is_none());
    assert!(repaint1.is_some());

    let (drop2, _) = drag.step(
        Some((60.0, 10.0)),
        false,
        true,
        false,
        false,
        now + Duration::from_millis(60),
    );
    assert!(drop2.is_none());
    assert!(drag.suppress_click_until_release);

    // Next idle frame clears click suppression.
    drag.step(
        Some((60.0, 10.0)),
        false,
        false,
        false,
        false,
        now + Duration::from_millis(80),
    );
    assert!(!drag.suppress_click_until_release);

    // 2. Deliberate hold (>= 180ms) + move (>= 12 DIP) arms active drag and delivers drop on release.
    drag.begin_candidate(payload.clone(), Rect::default(), (10.0, 10.0), now);
    let (drop3, _) = drag.step(
        Some((30.0, 10.0)),
        true,
        false,
        false,
        true,
        now + Duration::from_millis(200),
    );
    assert!(drop3.is_none());
    assert_eq!(drag.active, Some(payload.clone()));
    assert!(drag.copy_mode);

    drag.drop_action = Some(DropAction::CategoryEnd { dest_cat: 5 });
    let (drop4, _) = drag.step(
        Some((30.0, 10.0)),
        false,
        true,
        false,
        true,
        now + Duration::from_millis(240),
    );
    assert_eq!(
        drop4,
        Some((
            payload.clone(),
            DropAction::CategoryEnd { dest_cat: 5 },
            true
        ))
    );
    assert!(drag.suppress_click_until_release);

    // 3. Escape cancellation mid-drag suppresses click until release.
    drag.begin_candidate(payload, Rect::default(), (0.0, 0.0), now);
    drag.step(
        Some((25.0, 0.0)),
        true,
        false,
        false,
        false,
        now + Duration::from_millis(210),
    );
    assert!(drag.active.is_some());
    drag.cancel();
    assert!(drag.active.is_none());
    assert!(drag.suppress_click_until_release);
    // Still held -> suppression remains active.
    drag.step(
        Some((25.0, 0.0)),
        true,
        false,
        false,
        false,
        now + Duration::from_millis(230),
    );
    assert!(drag.suppress_click_until_release);
    // Release frame -> suppression remains active for that release frame.
    drag.step(
        Some((25.0, 0.0)),
        false,
        true,
        false,
        false,
        now + Duration::from_millis(250),
    );
    assert!(drag.suppress_click_until_release);
    // Frame after release -> cleared.
    drag.step(
        Some((25.0, 0.0)),
        false,
        false,
        false,
        false,
        now + Duration::from_millis(270),
    );
    assert!(!drag.suppress_click_until_release);
}

#[test]
fn pin_shortcut_respects_non_grid_focus_and_modifiers() {
    let space = Shortcut::new(Key::Space);
    assert!(input::shortcut_matches_pin(space, false, "Space", false));
    assert!(
        !input::shortcut_matches_pin(space, false, "Space", true),
        "bare Space must not fire pin when a non-grid control is focused"
    );

    let ctrl_p = Shortcut::new('p').ctrl();
    assert!(input::shortcut_matches_pin(ctrl_p, false, "Ctrl+P", false));
    assert!(
        input::shortcut_matches_pin(ctrl_p, false, "Ctrl+P", true),
        "modified shortcut works even when a non-grid control is focused"
    );
    assert!(!input::shortcut_matches_pin(
        Shortcut::new('p'),
        false,
        "Ctrl+P",
        false
    ));
    assert!(!input::shortcut_matches_pin(
        ctrl_p,
        false,
        "NotAValidShortcut",
        false
    ));

    assert_eq!(
        input::cpui_keycode_to_hotkey_name(KeyCode::Named(Key::F2)).as_deref(),
        Some("F2")
    );
    assert_eq!(
        input::cpui_keycode_to_hotkey_name(KeyCode::Char('a')).as_deref(),
        Some("A")
    );
}

#[test]
fn type_search_seed_accepts_printable_and_rejects_control_or_whitespace() {
    assert_eq!(
        input::extract_type_search_seed("ab", false, false, false),
        Some("ab")
    );
    assert_eq!(
        input::extract_type_search_seed("笔记", false, false, false),
        Some("笔记")
    );
    assert!(input::extract_type_search_seed("   ", false, false, false).is_none());
    assert!(input::extract_type_search_seed("\n", false, false, false).is_none());
    assert!(input::extract_type_search_seed("a", true, false, false).is_none());
    assert!(input::extract_type_search_seed("a", false, true, false).is_none());
    assert!(input::extract_type_search_seed("a", false, false, true).is_none());
}

#[test]
fn grid_and_search_keyboard_navigation_and_icon_size_stepping() {
    // Search selection steps with clamping
    let results = vec![10, 20, 30];
    assert_eq!(input::step_search_selection(&results, 0, true), Some(10));
    assert_eq!(input::step_search_selection(&results, 10, true), Some(20));
    assert_eq!(input::step_search_selection(&results, 30, true), Some(30));
    assert_eq!(input::step_search_selection(&results, 20, false), Some(10));
    assert_eq!(input::step_search_selection(&results, 0, false), Some(30));
    assert_eq!(input::step_search_selection(&[], 0, true), None);

    // Ragged waterfall layout: section 1 has 3 items (2 cols => row0=[1,2], row1=[3]),
    // section 2 has 2 items (row2=[4,5]).
    let layout = GridLayout::build(&[(10, "A", 3), (20, "B", 2)], 2, 92, 30, true, false);
    let ids = vec![1, 2, 3, 4, 5];
    assert_eq!(
        input::step_grid_selection(&layout, &ids, 0, GridNav::Right),
        Some(1)
    );
    assert_eq!(
        input::step_grid_selection(&layout, &ids, 2, GridNav::Down),
        Some(3)
    );
    assert_eq!(
        input::step_grid_selection(&layout, &ids, 3, GridNav::Down),
        Some(4)
    );
    assert_eq!(
        input::step_grid_selection(&layout, &ids, 1, GridNav::End),
        Some(5)
    );
    assert_eq!(
        input::step_grid_selection(&layout, &ids, 5, GridNav::Home),
        Some(1)
    );

    // Ctrl+Wheel icon size stepping clamps in 0..=2
    assert_eq!(input::step_icon_size(0, false), 0);
    assert_eq!(input::step_icon_size(0, true), 1);
    assert_eq!(input::step_icon_size(1, true), 2);
    assert_eq!(input::step_icon_size(2, true), 2);
    assert_eq!(input::step_icon_size(2, false), 1);
}

#[test]
fn larger_text_grows_label_slots_and_detail_rows_only() {
    let app = crate::test_harness::new_headless_app(false, true);
    let mut view = app.effective_view();
    let metrics = |view, percent| grid::scaled_grid_metrics(400.0, view, percent);
    for single_line in [true, false] {
        view.single_line_icon_labels = single_line;
        view.show_icon_labels = true;
        assert!(metrics(view, 150).1 > metrics(view, 100).1);
        assert!(metrics(view, 80).1 < metrics(view, 100).1);
        view.show_icon_labels = false;
        assert_eq!(metrics(view, 150), metrics(view, 100));
    }
    view.list_view = true;
    assert!(metrics(view, 150).1 > metrics(view, 100).1);
}

#[test]
fn grid_metrics_and_tooltip_notes_clamp_match_spec() {
    // List modes always return 1 column with exact row heights
    assert_eq!(
        grid::grid_metrics(400.0, true, false, false, 1, true, false),
        (1, 48)
    );
    assert_eq!(
        grid::grid_metrics(400.0, true, true, false, 1, true, false),
        (1, 30)
    );
    // List view takes precedence if both list_view and tile_view are set
    assert_eq!(
        grid::grid_metrics(600.0, true, false, true, 1, true, false),
        (1, 48)
    );

    // Tile cards adapt columns from >= 1 up as width grows with fixed 48 DIP row height
    assert_eq!(
        grid::grid_metrics(200.0, false, false, true, 1, true, false),
        (1, 48)
    );
    assert_eq!(
        grid::grid_metrics(290.0, false, false, true, 1, true, false),
        (2, 48)
    );
    assert_eq!(
        grid::grid_metrics(434.0, false, false, true, 1, true, false),
        (3, 48)
    );
    assert_eq!(
        grid::grid_metrics(694.0, false, false, true, 1, true, false),
        (4, 48)
    );

    // Grid mode always enforces >= 2 columns even in narrow viewport
    let (cols_narrow, row_h_med) = grid::grid_metrics(60.0, false, false, false, 1, true, false);
    assert_eq!(cols_narrow, 2);
    assert_eq!(row_h_med, 92);

    // Single-line icon labels use compact uniform row heights while preserving min_cell_w
    assert_eq!(
        grid::grid_metrics(300.0, false, false, false, 0, true, true),
        (
            grid::grid_metrics(300.0, false, false, false, 0, true, false).0,
            62
        )
    );
    assert_eq!(
        grid::grid_metrics(300.0, false, false, false, 1, true, true),
        (
            grid::grid_metrics(300.0, false, false, false, 1, true, false).0,
            74
        )
    );
    assert_eq!(
        grid::grid_metrics(300.0, false, false, false, 2, true, true),
        (
            grid::grid_metrics(300.0, false, false, false, 2, true, false).0,
            88
        )
    );
    // Two-line row heights stay 78 / 92 / 106
    assert_eq!(
        grid::grid_metrics(300.0, false, false, false, 0, true, false).1,
        78
    );
    assert_eq!(
        grid::grid_metrics(300.0, false, false, false, 1, true, false).1,
        92
    );
    assert_eq!(
        grid::grid_metrics(300.0, false, false, false, 2, true, false).1,
        106
    );

    // Hiding labels reduces row height and increases column density (regardless of single-line flag)
    let (cols_labels, h_labels) = grid::grid_metrics(300.0, false, false, false, 1, true, false);
    let (cols_compact, h_compact) = grid::grid_metrics(300.0, false, false, false, 1, false, true);
    assert!(cols_compact >= cols_labels);
    assert!(h_compact < h_labels);

    // Tooltip notes clamp at 6 lines with trailing ellipsis
    assert_eq!(grid::format_tooltip_notes("   ", 6), "");
    assert_eq!(grid::format_tooltip_notes("a\nb\nc", 6), "a\nb\nc");
    let eight_lines = "1\n2\n3\n4\n5\n6\n7\n8";
    assert_eq!(
        grid::format_tooltip_notes(eight_lines, 6),
        "1\n2\n3\n4\n5\n6…"
    );
}

#[test]
fn wide_search_bar_layout_hides_on_narrow_and_centers_proportionally_on_wide() {
    assert_eq!(chrome::wide_search_bar_layout(f32::NAN), None);
    assert_eq!(chrome::wide_search_bar_layout(320.0), None);
    assert_eq!(chrome::wide_search_bar_layout(396.0), None);
    assert_eq!(chrome::wide_search_bar_layout(519.0), None);

    let (b520, l520, r520) = chrome::wide_search_bar_layout(520.0).expect("wide at 520");
    assert!(b520 >= 260.0, "got {b520}");
    assert!(l520 >= 40.0, "got left {l520}");
    assert!(r520 >= 24.0, "got right {r520}");

    for w in [680.0f32, 820.0] {
        let (bar_w, left_drag, right_drag) =
            chrome::wide_search_bar_layout(w).expect("wide layout");
        let left_edge = 8.0 + left_drag;
        let right_margin = w - left_edge - bar_w;
        assert!(
            (left_edge - right_margin).abs() < 1.0,
            "expected centered at {w}: left={left_edge}, right={right_margin}, bar={bar_w}"
        );
        assert!(right_drag >= 24.0);
        assert!((bar_w - (w * 0.52).clamp(260.0, 540.0)).abs() < 1.0);
    }

    let (b1200, l1200, r1200) = chrome::wide_search_bar_layout(1200.0).expect("wide at 1200");
    assert_eq!(b1200, 540.0);
    assert!(((8.0 + l1200) - (1200.0 - 8.0 - l1200 - b1200)).abs() < 1.0);
    assert!(r1200 >= 24.0);
}

#[test]
fn clicking_titlebar_search_pill_opens_search_and_tiles_render_cleanly() {
    use crate::test_harness::{
        ViewHarness, first_group_and_category, new_headless_app, seed_url_entries,
    };

    let mut app = new_headless_app(false, true);
    let (_, cat_id) = first_group_and_category(&app);
    app.collection = cat_id;
    seed_url_entries(&mut app, cat_id, 8, "Tile App");
    app.settings.tile_view = true;
    app.refresh().unwrap();
    assert_eq!(app.grid_icon_logical_px(), 24);

    let mut h = ViewHarness::main(app, 720.0, 420.0);
    h.frames(2);
    assert!(h.main_view.last_grid_columns >= 4);
    assert!(!h.main_view.search_open);

    // Click inside the centered wide-window search bar.
    let (bar_w, left_drag, _) = chrome::wide_search_bar_layout(720.0).unwrap();
    let pill_cx = 8.0 + left_drag + bar_w * 0.5;
    h.click_at(pill_cx, 19.0);
    h.frame();

    assert!(h.main_view.search_open);
    assert!(h.main_view.search_input_focused);

    // Clicking the left blank titlebar drag area dismisses the search overlay cleanly.
    h.click_at(20.0, 19.0);
    h.frame();
    assert!(!h.main_view.search_open);

    // Narrow window renders compact magnifying-glass button without panic.
    h.resize(396.0, 420.0, 1.0);
    h.frames(2);
    assert!(!h.main_view.search_open);
}

#[test]
fn destination_tree_skips_linked_categories_and_navigates_with_keyboard() {
    let collections = vec![
        Collection {
            id: 1,
            parent_id: None,
            name: "Work".into(),
            position: 0,
        },
        Collection {
            id: 11,
            parent_id: Some(1),
            name: "Linked".into(),
            position: 0,
        },
        Collection {
            id: 12,
            parent_id: Some(1),
            name: "Apps".into(),
            position: 1,
        },
        Collection {
            id: 2,
            parent_id: None,
            name: "OnlyLinked".into(),
            position: 1,
        },
        Collection {
            id: 21,
            parent_id: Some(2),
            name: "Synced".into(),
            position: 0,
        },
    ];
    let expanded = HashSet::from([1i64]);
    let nodes =
        crate::ui_helpers::build_writable_category_tree(&collections, &expanded, &mut |id| {
            id == 11 || id == 21
        });
    // Group 2 has only linked categories so it must be omitted; category 11 must be omitted.
    assert_eq!(nodes.len(), 2);
    assert_eq!(nodes[0].id, 1);
    assert_eq!(nodes[0].parent_id, None);
    assert_eq!(nodes[1].id, 12);
    assert_eq!(nodes[1].parent_id, Some(1));

    // Keyboard navigation: Down (+1) moves from group 1 (idx 0) to category 12 (idx 1).
    assert_eq!(
        crate::ui_helpers::step_category_tree(&nodes, 0, 1),
        Some(crate::ui_helpers::TreeKeyStep::Cursor {
            index: 1,
            id: 12,
            is_leaf: true,
        })
    );
    // Left (-2) from child jumps back to parent group header.
    assert_eq!(
        crate::ui_helpers::step_category_tree(&nodes, 1, -2),
        Some(crate::ui_helpers::TreeKeyStep::Cursor {
            index: 0,
            id: 1,
            is_leaf: false,
        })
    );
    // Left (-2) on expanded group collapses it.
    assert_eq!(
        crate::ui_helpers::step_category_tree(&nodes, 0, -2),
        Some(crate::ui_helpers::TreeKeyStep::ToggleGroup(1))
    );
    // Enter (0) on leaf activates leaf destination.
    assert_eq!(
        crate::ui_helpers::step_category_tree(&nodes, 1, 0),
        Some(crate::ui_helpers::TreeKeyStep::ActivateLeaf(12))
    );
    // Right (+2) on collapsed group expands it.
    let collapsed_nodes =
        crate::ui_helpers::build_writable_category_tree(&collections, &HashSet::new(), &mut |id| {
            id == 11 || id == 21
        });
    assert_eq!(
        crate::ui_helpers::step_category_tree(&collapsed_nodes, 0, 2),
        Some(crate::ui_helpers::TreeKeyStep::ToggleGroup(1))
    );
}

#[test]
fn batch_atomic_clash_and_undo_remove_work_against_sqlite_store() {
    let dir = tempdir().expect("tempdir");
    let mut store = Store::open(&dir.path().join("raptim.db")).expect("open store");
    let cols = store.collections().expect("collections");
    let group_id = cols.iter().find(|c| c.parent_id.is_none()).unwrap().id;
    let cat_a = cols
        .iter()
        .find(|c| c.parent_id == Some(group_id))
        .unwrap()
        .id;
    let cat_b = store
        .save_collection(None, Some(group_id), "Dest")
        .expect("create dest category");

    let make_entry = |cat: i64, name: &str, url: &str| Entry {
        id: 0,
        collection_id: cat,
        name: name.into(),
        target: Target::Url { url: url.into() },
        icon: Vec::new(),
        aliases: String::new(),
        notes: String::new(),
        position: 0,
    };

    let id1 = store
        .save_entry(&make_entry(cat_a, "Docs", "https://example.com/docs"))
        .expect("save e1");
    let id2 = store
        .save_entry(&make_entry(cat_a, "Repo", "https://example.com/repo"))
        .expect("save e2");
    // Seed duplicate in dest category to verify atomic batch cancellation.
    let _dup = store
        .save_entry(&make_entry(cat_b, "DocsDup", "https://example.com/docs"))
        .expect("save dup");

    assert!(store.drop_clashes(id1, cat_b, false).unwrap());
    assert!(!store.drop_clashes(id2, cat_b, false).unwrap());

    // Atomic batch move of [id1, id2] to cat_b must fail without moving id2.
    assert!(
        store
            .batch_entries(&[id1, id2], Some(cat_b), false)
            .is_err()
    );
    let after_clash = store.entries().unwrap();
    assert_eq!(
        after_clash
            .iter()
            .find(|e| e.id == id2)
            .unwrap()
            .collection_id,
        cat_a
    );

    // Remove with undo + restore brings items back intact.
    store
        .remove_with_undo(&[id1, id2])
        .expect("remove with undo");
    assert!(
        store
            .entries()
            .unwrap()
            .iter()
            .all(|e| e.id != id1 && e.id != id2)
    );
    store.undo_removal().expect("undo removal");
    let restored = store.entries().unwrap();
    assert!(restored.iter().any(|e| e.id == id1));
    assert!(restored.iter().any(|e| e.id == id2));
}

#[test]
fn toast_timer_pauses_on_hover_and_expires_after_limit() {
    let t0 = Instant::now();
    let mut started = Some(t0);
    let mut elapsed = Duration::ZERO;
    let limit = overlays::UNDO_DURATION;

    // 3s elapsed unhovered -> 5s remaining
    assert_eq!(
        overlays::advance_pausable_timer(
            &mut started,
            &mut elapsed,
            false,
            limit,
            t0 + Duration::from_secs(3),
        ),
        Ok(Some(Duration::from_secs(5)))
    );

    // Hover at 4s -> freezes 4s elapsed and pauses countdown
    assert_eq!(
        overlays::advance_pausable_timer(
            &mut started,
            &mut elapsed,
            true,
            limit,
            t0 + Duration::from_secs(4),
        ),
        Ok(None)
    );
    assert_eq!(elapsed, Duration::from_secs(4));
    assert!(started.is_none());

    // Still hovered 20s later -> never expires while hovered
    assert_eq!(
        overlays::advance_pausable_timer(
            &mut started,
            &mut elapsed,
            true,
            limit,
            t0 + Duration::from_secs(24),
        ),
        Ok(None)
    );

    // Unhover at 24s -> resumes with 4s remaining
    assert_eq!(
        overlays::advance_pausable_timer(
            &mut started,
            &mut elapsed,
            false,
            limit,
            t0 + Duration::from_secs(24),
        ),
        Ok(Some(Duration::from_secs(4)))
    );

    // 4s after unhover (28s) -> expires cleanly
    assert_eq!(
        overlays::advance_pausable_timer(
            &mut started,
            &mut elapsed,
            false,
            limit,
            t0 + Duration::from_secs(28),
        ),
        Err(())
    );
}

#[test]
fn browsing_batch_select_preserves_off_view_selection_and_waterfall_fold_skips_collapsed() {
    use raptim_core::session::Browsing;

    let mut browsing = Browsing::default();
    // Off-view item 99 selected in another category
    browsing.selected.insert(99);
    // Toggle all visible [1, 2, 3] on -> keeps 99 intact
    browsing.toggle_visible(&[1, 2, 3]);
    assert!(browsing.selected.contains(&99));
    assert!(browsing.selected.contains(&1));
    assert!(browsing.selected.contains(&2));
    assert!(browsing.selected.contains(&3));
    // Toggle visible again -> deselects [1, 2, 3] while still keeping off-view 99
    browsing.toggle_visible(&[1, 2, 3]);
    assert!(browsing.selected.contains(&99));
    assert!(!browsing.selected.contains(&1));

    // Waterfall layout with section 10 collapsed only exposes section 20 items
    let collapsed = HashSet::from([10i64]);
    let folded = GridLayout::build_folded(
        &[(10, "Collapsed", 4), (20, "Open", 3)],
        2,
        92,
        30,
        true,
        false,
        &collapsed,
    );
    assert_eq!(folded.total_items, 3);
    let visible_ids = vec![201, 202, 203];
    assert_eq!(
        input::step_grid_selection(&folded, &visible_ids, 201, GridNav::Down),
        Some(203)
    );
    assert_eq!(
        input::step_grid_selection(&folded, &visible_ids, 203, GridNav::Home),
        Some(201)
    );
}

#[test]
fn batch_action_and_toast_close_buttons_support_focus_activation_and_sizing() {
    use cpui::{App, Context, Offscreen};

    struct Harness {
        enabled: bool,
        delete_rect: Rect,
        delete_focused: bool,
        delete_clicks: u32,
        close_rect: Rect,
        close_focused: bool,
        close_clicks: u32,
    }

    impl App for Harness {
        fn ui(&mut self, ui: &mut Ui<'_>) {
            let palette = FluentPalette::for_mode(false, 1.0);
            ui.row().gap(6).p(8).children(|ui| {
                let del =
                    overlays::batch_action_button(ui, &palette, "Delete", None, true, self.enabled);
                self.delete_rect = del.rect();
                self.delete_focused = del.focused();
                if del.clicked() {
                    self.delete_clicks += 1;
                }
                let close = overlays::toast_close_button(ui, &palette, "Dismiss");
                self.close_rect = close.rect();
                self.close_focused = close.focused();
                if close.clicked() {
                    self.close_clicks += 1;
                }
            });
        }
    }

    let (light, _) = crate::theme::themes();
    let mut renderer = Offscreen::new(200.0, 60.0, 1.0).unwrap();
    let mut ctx = Context::new(light);
    let mut app = Harness {
        enabled: true,
        delete_rect: Rect::default(),
        delete_focused: false,
        delete_clicks: 0,
        close_rect: Rect::default(),
        close_focused: false,
        close_clicks: 0,
    };

    ctx.frame(&mut renderer, &mut app);
    ctx.frame(&mut renderer, &mut app);
    assert!(
        app.delete_rect.w > 24.0 && (app.delete_rect.h - 26.0).abs() < 0.5,
        "batch_action_button should size to its text label and 26px height, got {:?}",
        app.delete_rect
    );
    assert!(
        (app.close_rect.w - 22.0).abs() < 0.5 && (app.close_rect.h - 22.0).abs() < 0.5,
        "toast_close_button should be 22x22, got {:?}",
        app.close_rect
    );

    // Pointer click inside batch_action_button activates it
    let cx = app.delete_rect.x + app.delete_rect.w * 0.5;
    let cy = app.delete_rect.y + app.delete_rect.h * 0.5;
    ctx.input.pointer = Some((cx, cy));
    ctx.input.pressed = true;
    ctx.input.down = true;
    ctx.frame(&mut renderer, &mut app);
    ctx.input.pressed = false;
    ctx.input.down = false;
    ctx.input.released = true;
    ctx.frame(&mut renderer, &mut app);
    ctx.input.released = false;
    ctx.input.pointer = None;
    assert_eq!(app.delete_clicks, 1);

    // Keyboard Enter/Space activation on focused batch_action_button
    ctx.input.keys.push(Key::Enter);
    ctx.frame(&mut renderer, &mut app);
    assert!(app.delete_focused);
    assert_eq!(app.delete_clicks, 2);

    ctx.input.keys.push(Key::Space);
    ctx.frame(&mut renderer, &mut app);
    assert_eq!(app.delete_clicks, 3);

    // Tab moves focus to toast_close_button and Enter activates it
    ctx.input.keys.push(Key::Tab);
    ctx.frame(&mut renderer, &mut app);
    assert!(app.close_focused);

    ctx.input.keys.push(Key::Enter);
    ctx.frame(&mut renderer, &mut app);
    assert_eq!(app.close_clicks, 1);

    // Disabling batch_action_button prevents Tab focus and activation
    app.enabled = false;
    ctx.input.keys.push(Key::Tab);
    ctx.frame(&mut renderer, &mut app);
    assert!(!app.delete_focused);
    ctx.input.keys.push(Key::Enter);
    ctx.frame(&mut renderer, &mut app);
    assert_eq!(app.delete_clicks, 3);
}

#[test]
fn undo_toast_survives_multi_pass_render_and_blocks_delete_while_editor_open() {
    use crate::test_harness::{
        ViewHarness, first_group_and_category, new_headless_app, seed_url_entries,
    };

    let mut app = new_headless_app(false, true);
    let (_, cat_id) = first_group_and_category(&app);
    app.collection = cat_id;
    let id = seed_url_entries(&mut app, cat_id, 1, "Item A")[0];

    // Guard: deleting an item currently open in EditorWindow must be refused.
    app.editor_state.open = true;
    app.editor_state.editing_id = id;
    assert!(!remove_entries_with_undo(&mut app, &[id]));
    assert_eq!(app.main_view.undo_toast.count, 0);
    assert!(!app.main_view.status.is_empty());
    assert_eq!(app.store.entries().unwrap().len(), 1);

    // Once Editor closes, removal arms the 8s Undo toast with matching `data_epoch`
    // and survives CPUI multi-pass rendering without being wiped on Pass 2.
    app.editor_state.open = false;
    app.main_view.status.clear();
    assert!(remove_entries_with_undo(&mut app, &[id]));
    assert_eq!(app.main_view.undo_toast.count, 1);
    assert_eq!(app.main_view.undo_toast.data_epoch, app.data_epoch);
    assert!(app.store.entries().unwrap().is_empty());

    let mut h = ViewHarness::main(app, 560.0, 420.0);
    h.frames(2);
    assert_eq!(
        h.main_view.undo_toast.count, 1,
        "8-second Undo toast must survive multi-pass render frames"
    );
}

#[test]
fn modal_cancel_tab_enter_cancels_safely_and_escape_closes_select_first() {
    use crate::test_harness::{
        ViewHarness, first_group_and_category, new_headless_app, seed_url_entries,
    };
    use cpui::Key;

    let mut app = new_headless_app(false, true);
    let g2 = app.store.save_collection(None, None, "Group 2").unwrap();
    let _c2 = app.store.save_collection(None, Some(g2), "Cat 2").unwrap();
    app.refresh().unwrap();
    let (_, cat_id) = first_group_and_category(&app);
    app.collection = cat_id;
    let id = seed_url_entries(&mut app, cat_id, 1, "KeepMe")[0];

    // Open DeleteEntry modal, Tab to the first modal button (Cancel), and press Enter.
    // Background controls are disabled so Tab lands directly on Cancel, and Enter must
    // cancel cleanly instead of deleting the entry.
    app.main_view.modal = Some(MainModal::DeleteEntry {
        id,
        name: "KeepMe".into(),
    });
    let mut h = ViewHarness::main(app, 560.0, 420.0);
    h.frame();
    h.press_key(Key::Tab);
    h.press_key(Key::Enter);

    assert!(!h.main_view.modal_open());
    assert_eq!(
        h.main_view.undo_toast.count, 0,
        "Tabbing to Cancel + Enter must NOT delete the item"
    );
    assert_eq!(h.store.entries().unwrap().len(), 1);

    // Open delete_collection modal with migration destinations (`ui.select`), Tab to the
    // select dropdown, open it with Space, press Escape -> dropdown closes while modal stays
    // open; press Escape again -> modal closes.
    open_delete_collection_modal(&mut h, cat_id);
    assert_eq!(
        h.main_view.modal_kind(),
        Some(MainModalKind::DeleteCollection)
    );
    h.frame();

    // First Tab stop in delete_collection modal is the migration target `ui.select`.
    h.press_key(Key::Tab);
    h.press_key(Key::Space);

    // First Escape closes only the `ui.select` dropdown.
    h.press_key(Key::Escape);
    assert_eq!(
        h.main_view.modal_kind(),
        Some(MainModalKind::DeleteCollection),
        "Escape with open Select dropdown must not close Delete Collection modal"
    );

    // Second Escape closes the modal itself.
    h.press_key(Key::Escape);
    assert!(
        !h.main_view.modal_open(),
        "Second Escape after dropdown closes should dismiss Delete Collection modal"
    );
}

#[test]
fn reset_transient_state_on_restore_clears_all_modals_and_external_drop_resets() {
    let mut state = MainViewState {
        modal: Some(MainModal::DeleteCollection(DeleteCollectionModal {
            id: 4,
            name: "Work".into(),
            is_group: false,
            has_content: true,
            destinations: vec![],
            selected_dest: 0,
            discard: false,
            error: "err".into(),
        })),
        inline_edit: Some(InlineEdit::RenameCollection(5)),
        inline_text: "Renamed".into(),
        inline_error: "dup".into(),
        batch_mode: true,
        batch_popover_open: true,
        nav_focus: Some(NavFocus::Category(5)),
        non_grid_focused: true,
        external_category: 5,
        undo_toast: UndoToastState {
            count: 3,
            ..Default::default()
        },
        ..Default::default()
    };

    assert!(state.modal_open());
    assert!(state.blocks_background());

    state.reset_transient_state_on_restore();

    assert!(!state.modal_open());
    assert!(!state.blocks_background());
    assert!(!state.batch_mode);
    assert!(!state.batch_popover_open);
    assert!(state.inline_edit.is_none());
    assert!(state.inline_text.is_empty());
    assert!(state.nav_focus.is_none());
    assert!(!state.non_grid_focused);
    assert_eq!(state.external_category, 0);
    assert_eq!(state.undo_toast.count, 0);
}

#[test]
fn search_input_autofocuses_and_renders_selection_cleanly() {
    use crate::test_harness::{ViewHarness, new_headless_app};

    let mut app = new_headless_app(false, true);
    app.main_view.search_open = true;
    app.main_view.search_query = "code".into();
    app.main_view.focus_search_next = true;
    app.main_view.search_select_all_next = true;
    app.refresh_search_results();

    let mut h = ViewHarness::main(app, 396.0, 540.0);
    h.frames(2);
    assert!(h.main_view.search_input_focused);
    assert!(!h.main_view.focus_search_next);
    assert!(!h.main_view.search_select_all_next);
}

#[test]
fn type_to_search_passive_ime_commits_without_duplication_and_clears_back_to_grid() {
    use crate::test_harness::{ViewHarness, new_headless_app};

    let mut app = new_headless_app(false, true);
    app.settings.type_to_search = true;

    let mut h = ViewHarness::main(app, 396.0, 540.0);

    // Idle frame enables passive IME without taking widget focus or opening search.
    let out = h.frame();
    assert!(out.ime);
    assert!(out.ime_area.is_some());
    assert!(!h.main_view.search_open);
    assert!(!h.main_view.search_input_focused);

    // IME preedit keeps titlebar calm (no overlay yet) and arms `was_composing`.
    h.ime_preedit("biji");
    assert!(h.main_view.was_composing);
    assert!(!h.main_view.search_open);

    // IME commit opens typing-initiated search once with exact committed text.
    h.ime_commit("笔记", false);
    assert!(h.main_view.search_open);
    assert!(h.main_view.search_from_typing);
    assert_eq!(h.main_view.search_query, "笔记");

    // Next idle frame verifies committed text was not appended a second time.
    h.frame();
    assert_eq!(h.main_view.search_query, "笔记");
    assert!(h.main_view.search_input_focused);

    // Deleting back to empty while `search_from_typing` collapses search back to the grid.
    h.press_key(Key::Backspace);
    h.press_key(Key::Backspace);
    assert!(
        h.main_view.search_query.is_empty(),
        "query={:?}",
        h.main_view.search_query
    );
    assert!(!h.main_view.search_open);
    assert!(!h.main_view.search_from_typing);
    assert!(!h.main_view.search_input_focused);

    // Manual Ctrl+F clears `search_from_typing` and stays open on empty query.
    h.main_view.search_open = true;
    h.main_view.search_from_typing = false;
    h.main_view.search_query.clear();
    h.refresh_search_results();
    assert!(h.main_view.search_open);

    // `dismiss_search_state` clears transient focus flags cleanly.
    let waker = cpui::Waker::new(|| {});
    let _ = cpui::doctest::update_with(&[crate::shell::WINDOW_MAIN], &[], &waker, |ctrl| {
        h.dismiss_search_state(ctrl);
    });
    assert!(!h.main_view.search_open);
    assert!(!h.main_view.search_from_typing);
    assert!(!h.main_view.search_input_focused);
    assert!(!h.main_view.focus_search_next);

    // Printable ASCII `type_to_search` also consumes `input.text` once (no "vv" duplication).
    h.type_text("v");
    h.frame();
    assert!(h.main_view.search_open);
    assert!(h.main_view.search_from_typing);
    assert_eq!(h.main_view.search_query, "v");
}

#[test]
fn type_to_search_works_with_nav_focus_direct_ime_commit_and_escape_cancel() {
    use crate::test_harness::{ViewHarness, first_group_and_category, new_headless_app};

    let mut app = new_headless_app(false, true);
    let (_, cat_id) = first_group_and_category(&app);
    app.settings.type_to_search = true;
    // Simulate clicking a category tab or toolbar button leaving non-grid focus active.
    app.main_view.nav_focus = Some(NavFocus::Category(cat_id));
    app.main_view.non_grid_focused = true;

    let mut h = ViewHarness::main(app, 396.0, 540.0);

    // Passive IME remains armed even when nav_focus / non_grid_focused is set.
    let out = h.frame();
    assert!(out.ime);
    assert!(out.ime_area.is_some());

    // Focus a non-text titlebar button via Tab and confirm passive IME stays enabled.
    let out = h.press_key(Key::Tab);
    assert!(out.ime);
    assert!(h.main_view.non_grid_focused);

    // Escape right after IME preedit must cancel composition without hiding the launcher.
    h.ime_preedit("zhong");
    assert!(h.main_view.was_composing);
    h.drain_events();
    h.ctx.input.preedit.clear();
    h.press_key(Key::Escape);
    let hid_on_escape = h
        .drain_events()
        .into_iter()
        .any(|ev| matches!(ev, AppEvent::UiCommand(UiCommand::CollapseOrHideOnEscape)));
    assert!(
        !hid_on_escape,
        "Escape cancelling IME preedit must not hide/collapse MainWindow"
    );

    // Direct IME commit with `was_composing == false` and space inside phrase opens search.
    h.main_view.was_composing = false;
    h.main_view.nav_focus = Some(NavFocus::Category(cat_id));
    h.main_view.non_grid_focused = true;
    h.ime_commit("VS Code", false);
    h.frame();
    assert!(h.main_view.search_open);
    assert!(h.main_view.search_from_typing);
    assert_eq!(h.main_view.search_query, "VS Code");
    assert!(h.main_view.nav_focus.is_none());
    assert!(!h.main_view.non_grid_focused);

    // ASCII typing while `nav_focus` is set also opens search without duplication.
    h.main_view.search_open = false;
    h.main_view.search_from_typing = false;
    h.main_view.search_query.clear();
    h.main_view.nav_focus = Some(NavFocus::Category(cat_id));
    h.main_view.non_grid_focused = true;
    h.type_text("x");
    h.frame();
    assert!(h.main_view.search_open);
    assert_eq!(h.main_view.search_query, "x");
}

#[test]
fn dock_collapse_and_expand_preserves_grid_category_and_group_scroll_offsets() {
    use crate::test_harness::{
        ViewHarness, first_group_and_category, new_headless_app, seed_url_entries,
    };

    let mut app = new_headless_app(false, true);
    let (group1, cat1) = first_group_and_category(&app);
    for g in 2..=14 {
        app.store
            .save_collection(None, None, &format!("Group {g}"))
            .unwrap();
    }
    let mut cat2 = 0;
    for c in 2..=20 {
        let cid = app
            .store
            .save_collection(None, Some(group1), &format!("Cat {c}"))
            .unwrap();
        if c == 2 {
            cat2 = cid;
        }
    }
    seed_url_entries(&mut app, cat1, 60, "Item");
    app.settings.wheel_switch_tabs = false;
    app.group = group1;
    app.collection = cat1;
    app.main_view.dock_edge = Some(Edge::Right);
    app.main_view.edge_progress = 0.0;
    app.refresh().unwrap();

    let mut h = ViewHarness::main(app, 396.0, 420.0);
    // Initial layout frame to settle container rects.
    h.frame();

    let grid_rect = h.main_view.grid_area_rect;
    let cat_rect = h.main_view.cat_rail_rect;
    let group_rect = h.main_view.group_bar_rect;

    // Scroll grid, category rail, and group tab bar with direct wheel deltas.
    h.wheel_at(
        grid_rect.x + grid_rect.w * 0.5,
        grid_rect.y + grid_rect.h * 0.5,
        160.0,
    );
    h.wheel_at(
        cat_rect.x + cat_rect.w * 0.5,
        cat_rect.y + cat_rect.h * 0.5,
        160.0,
    );
    h.wheel_at(
        group_rect.x + 24.0,
        group_rect.y + group_rect.h * 0.5,
        160.0,
    );

    // Settle with no pointer input and record offsets.
    h.frame();

    let saved_grid = h.main_view.last_grid_scroll_offset;
    let saved_cat = h.main_view.last_cat_scroll_offset;
    let saved_group = h.main_view.last_group_scroll_offset;
    assert!(
        saved_grid > 20.0,
        "expected grid scroll > 20, got {saved_grid}"
    );
    assert!(
        saved_cat > 20.0,
        "expected cat scroll > 20, got {saved_cat}"
    );
    assert!(
        saved_group > 20.0,
        "expected group scroll > 20, got {saved_group}"
    );

    // Collapse fully so main_view returns early and CPUI evicts ScrollState entries.
    h.main_view.edge_progress = 1.0;
    h.frames(2);

    // Expand back and verify all three scroll positions are preserved.
    h.main_view.edge_progress = 0.0;
    h.frames(2);

    assert!(
        (h.main_view.last_grid_scroll_offset - saved_grid).abs() <= 1.0,
        "grid scroll reset: before={saved_grid}, after={}",
        h.main_view.last_grid_scroll_offset
    );
    assert!(
        (h.main_view.last_cat_scroll_offset - saved_cat).abs() <= 1.0,
        "cat scroll reset: before={saved_cat}, after={}",
        h.main_view.last_cat_scroll_offset
    );
    assert!(
        (h.main_view.last_group_scroll_offset - saved_group).abs() <= 1.0,
        "group scroll reset: before={saved_group}, after={}",
        h.main_view.last_group_scroll_offset
    );
    assert!(h.main_view.pending_grid_scroll.is_none());
    assert!(h.main_view.pending_cat_scroll.is_none());
    assert!(h.main_view.pending_group_scroll.is_none());

    // Switching category still resets grid scroll to the top.
    h.collection = cat2;
    h.frame();
    assert_eq!(h.main_view.last_grid_scroll_offset, 0.0);
}

#[test]
fn docked_resize_updates_columns_immediately_and_skips_collapse_mid_motion() {
    use crate::test_harness::{ViewHarness, new_headless_app, seed_url_entries};

    let mut app = new_headless_app(false, false);
    let group = app.store.save_collection(None, None, "G1").unwrap();
    let cat = app.store.save_collection(None, Some(group), "C1").unwrap();
    seed_url_entries(&mut app, cat, 12, "Item");
    app.group = group;
    app.collection = cat;
    app.settings.hide_category_rail = false;
    app.settings.list_view = false;
    app.settings.tile_view = false;
    app.settings.icon_size = 1; // min_cell_w = 66.0 when labels shown
    app.settings.show_icon_labels = true;
    app.main_view.dock_edge = Some(Edge::Left);
    app.main_view.dock_overhang_dip = 10.0;
    app.main_view.edge_progress = 0.0;
    app.main_view.edge_moving = false;
    app.refresh().unwrap();

    // At window_w = 376, surface_w = 366, area_w = 289, avail_w = 262 -> floor(262/66) = 3 cols.
    let mut h = ViewHarness::main(app, 376.0, 420.0);
    h.frame();
    assert_eq!(h.main_view.last_grid_columns, 3);

    // Grow by +12 DIP (< 24 DIP threshold that previously pinned stale grid_area_rect.w):
    // window_w = 388, surface_w = 378, area_w = 301, avail_w = 274 -> floor(274/66) = 4 cols.
    h.resize(388.0, 420.0, 1.0);
    h.frame();
    assert_eq!(h.main_view.last_grid_columns, 4);

    // Shrink back by -12 DIP -> must drop straight back to 3 cols on the very first frame.
    h.resize(376.0, 420.0, 1.0);
    h.frame();
    assert_eq!(h.main_view.last_grid_columns, 3);

    // While animating (edge_moving == true), progress >= 0.99 must NOT enter fully_collapsed.
    h.main_view.edge_moving = true;
    h.main_view.edge_progress = 0.995;
    h.frame();
    assert!(!h.main_view.was_fully_collapsed);

    // Once settled at rest (edge_moving == false), progress >= 0.99 enters fully_collapsed.
    h.main_view.edge_moving = false;
    h.main_view.edge_progress = 1.0;
    h.frame();
    assert!(h.main_view.was_fully_collapsed);
}

#[test]
fn sliding_nav_indicators_settle_cleanly_and_tabs_remain_clickable_with_motion_enabled() {
    use crate::test_harness::{ViewHarness, new_headless_app};

    let mut app = new_headless_app(false, false);
    let g1 = app.store.save_collection(None, None, "工作").unwrap();
    let g2 = app.store.save_collection(None, None, "效率").unwrap();
    let c1 = app
        .store
        .save_collection(None, Some(g1), "日常应用")
        .unwrap();
    let c2 = app
        .store
        .save_collection(None, Some(g1), "开发工具")
        .unwrap();
    let c3 = app.store.save_collection(None, Some(g2), "终端").unwrap();
    app.group = g1;
    app.collection = c1;
    app.settings.hide_category_rail = false;
    app.refresh().unwrap();

    // Use real live theme (`motion > 0`) to verify sliding indicators settle and do not twitch.
    let mut h = ViewHarness::main(app, 396.0, 540.0);
    assert!(h.ctx.theme().motion > 0.0);

    // Initial settle frames: rects populate and sliding indicators must stop requesting repaints.
    assert!(
        h.settle(25).is_ok() && h.main_view.group_rects.contains_key(&g2),
        "sliding group/category indicators must settle with repaint == false (no twitching)"
    );

    // Clicking 2nd group tab must emit SelectGroup(g2).
    let g2_rect = h.main_view.group_rects[&g2];
    assert!(g2_rect.w > 20.0 && g2_rect.h > 10.0);
    h.click_at(g2_rect.x + g2_rect.w * 0.5, g2_rect.y + g2_rect.h * 0.5);

    let selected_group = h.drain_events().into_iter().find_map(|ev| match ev {
        AppEvent::UiCommand(UiCommand::SelectGroup(id)) => Some(id),
        _ => None,
    });
    assert_eq!(selected_group, Some(g2), "clicking 2nd group tab must work");

    // Clicking 2nd category while on g1 must emit SelectCategory(c2).
    let c2_rect = h.main_view.cat_rects[&c2];
    assert!(c2_rect.w > 20.0 && c2_rect.h > 10.0);
    h.click_at(c2_rect.x + c2_rect.w * 0.5, c2_rect.y + c2_rect.h * 0.5);

    let selected_cat = h.drain_events().into_iter().find_map(|ev| match ev {
        AppEvent::UiCommand(UiCommand::SelectCategory(id)) => Some(id),
        _ => None,
    });
    assert_eq!(selected_cat, Some(c2), "clicking 2nd category must work");

    // Switch active category & group and verify indicators glide and then cleanly settle.
    h.collection = c2;
    assert!(
        h.settle(30).is_ok(),
        "category indicator must settle after switch"
    );

    h.group = g2;
    h.collection = c3;
    assert!(
        h.settle(30).is_ok(),
        "group indicator must settle after switch"
    );
}

#[test]
fn overflowing_nav_scrollbars_never_block_group_or_category_selection_and_support_drag() {
    use crate::test_harness::{ViewHarness, first_group_and_category, new_headless_app};

    let mut app = new_headless_app(false, false);
    let (g1, c1) = first_group_and_category(&app);
    let mut g2 = 0;
    for g in 2..=12 {
        let gid = app
            .store
            .save_collection(None, None, &format!("Group {g}"))
            .unwrap();
        if g == 2 {
            g2 = gid;
        }
    }
    let mut c2 = 0;
    for c in 2..=16 {
        let cid = app
            .store
            .save_collection(None, Some(g1), &format!("Cat {c}"))
            .unwrap();
        if c == 2 {
            c2 = cid;
        }
    }
    app.settings.wheel_switch_tabs = false;
    app.settings.hide_category_rail = false;
    app.group = g1;
    app.collection = c1;
    app.refresh().unwrap();

    let mut h = ViewHarness::main(app, 396.0, 420.0);
    assert!(h.ctx.theme().motion > 0.0);
    assert!(
        h.settle(30).is_ok() && h.main_view.group_rects.contains_key(&g2),
        "initial layout and indicators must settle"
    );

    // Clicking the very bottom edge of the 2nd group tab must emit SelectGroup(g2).
    let g2_rect = h.main_view.group_rects[&g2];
    assert!(g2_rect.w > 20.0 && g2_rect.h > 10.0);
    h.click_at(g2_rect.x + g2_rect.w * 0.5, g2_rect.bottom() - 2.0);
    let selected_group = h.drain_events().into_iter().find_map(|ev| match ev {
        AppEvent::UiCommand(UiCommand::SelectGroup(id)) => Some(id),
        _ => None,
    });
    assert_eq!(
        selected_group,
        Some(g2),
        "bottom edge of overflowing group tab must remain clickable"
    );

    // Clicking the very right edge of the 2nd category pill must emit SelectCategory(c2).
    let c2_rect = h.main_view.cat_rects[&c2];
    assert!(c2_rect.w > 20.0 && c2_rect.h > 10.0);
    h.click_at(c2_rect.right() - 2.0, c2_rect.y + c2_rect.h * 0.5);
    let selected_cat = h.drain_events().into_iter().find_map(|ev| match ev {
        AppEvent::UiCommand(UiCommand::SelectCategory(id)) => Some(id),
        _ => None,
    });
    assert_eq!(
        selected_cat,
        Some(c2),
        "right edge of overflowing category pill must remain clickable"
    );

    // Drag the dedicated 6 DIP horizontal group scrollbar track.
    let bar_rect = h.main_view.group_bar_rect;
    let g_track_y = bar_rect.bottom() - 3.0;
    h.drag(
        (bar_rect.x + 24.0, g_track_y),
        (bar_rect.right() - 48.0, g_track_y),
        1,
    );
    assert!(
        h.main_view.last_group_scroll_offset > 20.0,
        "dragging slim group scrollbar must scroll, got {}",
        h.main_view.last_group_scroll_offset
    );
    for ev in h.drain_events() {
        assert!(
            !matches!(ev, AppEvent::UiCommand(UiCommand::SelectGroup(_))),
            "dragging group scrollbar must not emit SelectGroup"
        );
    }

    // Drag the dedicated 6 DIP vertical category scrollbar track.
    let rail_rect = h.main_view.cat_rail_rect;
    let c_track_x = rail_rect.right() - 3.0;
    h.drag(
        (c_track_x, rail_rect.y + 20.0),
        (c_track_x, rail_rect.bottom() - 48.0),
        1,
    );
    assert!(
        h.main_view.last_cat_scroll_offset > 20.0,
        "dragging slim category scrollbar must scroll, got {}",
        h.main_view.last_cat_scroll_offset
    );
    for ev in h.drain_events() {
        assert!(
            !matches!(ev, AppEvent::UiCommand(UiCommand::SelectCategory(_))),
            "dragging category scrollbar must not emit SelectCategory"
        );
    }

    // Animations and auto-hide linger timer must settle cleanly after pointer release.
    assert!(
        h.settle(60).is_ok(),
        "slim scrollbars must settle after release"
    );
}

#[test]
fn waterfall_header_click_toggles_collapse_and_expand() {
    use crate::test_harness::{ViewHarness, new_headless_app, seed_url_entries};

    let mut app = new_headless_app(false, false);
    let g1 = app.store.save_collection(None, None, "Group 1").unwrap();
    let c1 = app.store.save_collection(None, Some(g1), "Cat 1").unwrap();
    let c2 = app.store.save_collection(None, Some(g1), "Cat 2").unwrap();
    let c1_ids = seed_url_entries(&mut app, c1, 12, "C1 Item");
    seed_url_entries(&mut app, c2, 2, "C2 Item");
    app.settings.hide_category_rail = true;
    app.settings.list_view = false;
    app.settings.tile_view = false;
    app.group = g1;
    app.collection = c1;
    app.refresh().unwrap();

    let mut h = ViewHarness::main(app, 400.0, 320.0);
    h.frames(8);
    let area = h.main_view.grid_area_rect;
    assert!(area.w > 100.0 && area.h > 100.0);
    let hdr_x = area.x + 80.0;
    let header_y_for = |app: &CpuiApp, cat_id: i64| {
        let sec_y = app.main_view.last_grid_layout.section_y(cat_id).unwrap() as f32;
        area.y
            + 8.0
            + (sec_y - app.main_view.last_grid_scroll_offset)
            + grid::HEADER_HEIGHT_PX as f32 * 0.5
    };
    assert!(
        h.main_view
            .last_grid_ids
            .iter()
            .any(|id| c1_ids.contains(id)),
        "c1 entries must start expanded"
    );

    // 1. Click center of c1's waterfall header to collapse it.
    let hdr_y = header_y_for(&h, c1);
    h.click_at(hdr_x, hdr_y);
    h.frame();
    assert!(
        h.browsing.collapsed.contains(&c1),
        "clicking waterfall header must collapse c1"
    );
    assert!(
        h.main_view
            .last_grid_ids
            .iter()
            .all(|id| !c1_ids.contains(id)),
        "collapsing c1 must remove its items from last_grid_ids"
    );

    // 2. Click c1's header again to expand it (advance past double-click window).
    h.advance_clock(Duration::from_millis(500));
    h.frame();
    let hdr_y = header_y_for(&h, c1);
    h.click_at(hdr_x, hdr_y);
    h.frame();
    assert!(
        !h.browsing.collapsed.contains(&c1),
        "clicking collapsed waterfall header must expand c1"
    );
    assert!(
        h.main_view
            .last_grid_ids
            .iter()
            .any(|id| c1_ids.contains(id)),
        "expanding c1 must restore its items in last_grid_ids"
    );

    // 3. Scroll down inside c1 so its sticky header is active, then click the sticky header.
    let c1_y = h.main_view.last_grid_layout.section_y(c1).unwrap() as f32;
    h.main_view.pending_grid_scroll = Some(c1_y + 48.0);
    h.frames(4);
    assert!(
        h.main_view.last_grid_scroll_offset > c1_y + 10.0,
        "grid must scroll into c1 so sticky header activates, got {} (c1_y={c1_y})",
        h.main_view.last_grid_scroll_offset
    );
    let sticky_y = area.y + grid::HEADER_HEIGHT_PX as f32 * 0.5;
    h.advance_clock(Duration::from_millis(500));
    h.frame();
    h.click_at(hdr_x, sticky_y);
    h.frame();
    assert!(
        h.browsing.collapsed.contains(&c1),
        "clicking sticky waterfall header must collapse c1"
    );

    // 4. Expand c1 again, hover its header to reveal `+`, and verify clicking `+` adds
    //    instead of collapsing.
    h.advance_clock(Duration::from_millis(500));
    h.frame();
    let hdr_y = header_y_for(&h, c1);
    h.click_at(hdr_x, hdr_y);
    h.frame();
    assert!(!h.browsing.collapsed.contains(&c1));
    h.deferred_control.clear();
    let hdr_y = header_y_for(&h, c1);
    let add_x = area.right() - 15.0 - 15.0;
    h.advance_clock(Duration::from_millis(500));
    h.ctx.input.pointer = Some((add_x, hdr_y));
    h.frame();
    h.click_at(add_x, hdr_y);
    h.frame();
    assert!(
        !h.browsing.collapsed.contains(&c1),
        "clicking quick-add '+' button must not collapse c1"
    );
    assert!(
        !h.deferred_control.is_empty(),
        "clicking quick-add '+' button must enqueue deferred open_editor action"
    );
}

#[test]
fn hide_workspace_frame_removes_outer_gutter_while_preserving_layout() {
    use crate::test_harness::{ViewHarness, new_headless_app};

    let mut app = new_headless_app(false, false);
    let g1 = app.store.save_collection(None, None, "Group 1").unwrap();
    let c1 = app.store.save_collection(None, Some(g1), "Cat 1").unwrap();
    app.settings.hide_category_rail = true;
    app.settings.hide_workspace_frame = false;
    app.settings.list_view = false;
    app.settings.tile_view = false;
    app.group = g1;
    app.collection = c1;
    app.refresh().unwrap();

    let mut h = ViewHarness::main(app, 400.0, 320.0);
    h.frames(4);
    let framed_waterfall = h.main_view.grid_area_rect;
    let framed_waterfall_cols = h.main_view.last_grid_columns;

    h.settings.hide_workspace_frame = true;
    h.frames(4);
    let flat_waterfall = h.main_view.grid_area_rect;
    assert!(flat_waterfall.x < framed_waterfall.x);
    assert!(flat_waterfall.right() > framed_waterfall.right());
    assert!(flat_waterfall.bottom() > framed_waterfall.bottom());
    assert!(flat_waterfall.w > framed_waterfall.w + 10.0);
    assert_eq!(h.main_view.last_grid_columns, framed_waterfall_cols);

    // Sidebar mode also drops the right & bottom 6 DIP gutters while keeping column count.
    h.settings.hide_category_rail = false;
    h.settings.hide_workspace_frame = false;
    h.frames(4);
    let framed_sidebar = h.main_view.grid_area_rect;
    let framed_sidebar_cols = h.main_view.last_grid_columns;

    h.settings.hide_workspace_frame = true;
    h.frames(4);
    let flat_sidebar = h.main_view.grid_area_rect;
    assert!((flat_sidebar.x - framed_sidebar.x).abs() < 0.1);
    assert!(flat_sidebar.right() > framed_sidebar.right());
    assert!(flat_sidebar.bottom() > framed_sidebar.bottom());
    assert_eq!(h.main_view.last_grid_columns, framed_sidebar_cols);
}

#[test]
fn marquee_skips_waterfall_headers_and_adapts_to_borderless_workspace() {
    use crate::test_harness::{ViewHarness, new_headless_app, seed_url_entries};

    let mut app = new_headless_app(false, false);
    let g1 = app.store.save_collection(None, None, "Group 1").unwrap();
    let c1 = app.store.save_collection(None, Some(g1), "Cat 1").unwrap();
    let entry_id = seed_url_entries(&mut app, c1, 6, "Item")[0];
    app.settings.hide_category_rail = true;
    app.settings.hide_workspace_frame = true;
    app.settings.list_view = false;
    app.settings.tile_view = false;
    app.group = g1;
    app.collection = c1;
    app.refresh().unwrap();
    app.browsing.selected = std::collections::HashSet::from([entry_id]);

    let mut h = ViewHarness::main(app, 640.0, 420.0);
    h.frames(8);

    let area = h.main_view.grid_area_rect;
    assert!(area.w > 100.0 && area.h > 100.0);
    assert!(
        !h.main_view.marquee_header_rects.is_empty(),
        "waterfall headers must register exclusion rects"
    );

    // 1. Press and drag starting on a waterfall header: marquee must not arm or clear selection.
    let (_, header) = h.main_view.marquee_header_rects[0];
    let (hx, hy) = (header.x + header.w * 0.5, header.y + header.h * 0.5);
    h.ctx.input.pointer = Some((hx, hy));
    h.ctx.input.pressed = true;
    h.ctx.input.down = true;
    h.frame();
    h.ctx.input.pressed = false;
    h.ctx.input.pointer = Some((hx + 60.0, hy + 40.0));
    h.frames(3);
    assert!(!h.main_view.marquee_active);
    assert!(h.main_view.marquee_origin.is_none());
    h.ctx.input.released = true;
    h.ctx.input.down = false;
    h.frame();
    h.ctx.input.released = false;
    assert!(
        h.browsing.selected.contains(&entry_id),
        "dragging from waterfall header must not clear existing selection"
    );

    // 2. Drag in borderless grid blank space: marquee still works within expanded grid_area_rect.
    let r0 = h
        .main_view
        .marquee_item_rects
        .iter()
        .find(|(id, _)| *id == entry_id)
        .map(|(_, r)| *r)
        .expect("target entry rendered");
    let clip = h.main_view.marquee_clip_rect;
    let sx = (clip.x + r0.x) * 0.5;
    let sy = (clip.y + r0.y) * 0.5;
    assert!(
        point_in_rect(&clip, sx, sy)
            && !h
                .main_view
                .marquee_header_rects
                .iter()
                .any(|(_, r)| point_in_rect(r, sx, sy))
            && !h
                .main_view
                .marquee_item_rects
                .iter()
                .any(|(_, r)| point_in_rect(r, sx, sy))
    );
    h.browsing.clear_selection();
    h.ctx.input.pointer = Some((sx, sy));
    h.ctx.input.pressed = true;
    h.ctx.input.down = true;
    h.frame();
    h.ctx.input.pressed = false;
    h.ctx.input.pointer = Some((r0.x + r0.w * 0.5, r0.y + r0.h * 0.5));
    h.frames(2);
    assert!(h.main_view.marquee_active);
    assert!(h.browsing.selected.contains(&entry_id));
    h.ctx.input.released = true;
    h.ctx.input.down = false;
    h.frame();
    h.ctx.input.released = false;
}

#[test]
fn skip_entry_delete_confirm_deletes_single_and_batch_with_undo_and_status_fallback() {
    use crate::test_harness::{ViewHarness, new_headless_app, seed_url_entries};

    let mut app = new_headless_app(false, false);
    let cat = app.collection;
    let ids = seed_url_entries(&mut app, cat, 3, "Item");
    app.settings.skip_entry_delete_confirm = true;
    app.main_view.selected_id = ids[0];
    app.main_view.keyboard_focus = true;

    let mut h = ViewHarness::main(app, 480.0, 360.0);
    h.frames(2);

    // 1. Single entry Delete key bypasses modal and arms 8s undo toast.
    h.press_key(Key::Delete);
    assert!(!h.main_view.modal_open());
    assert_eq!(h.main_view.undo_toast.count, 1);
    assert_eq!(h.store.entries().unwrap().len(), 2);

    // 2. Batch selection Delete key bypasses confirmation modal and arms 8s undo toast.
    h.browsing.selected = std::collections::HashSet::from([ids[1], ids[2]]);
    h.press_key(Key::Delete);
    assert!(!h.main_view.modal_open());
    assert_eq!(h.main_view.undo_toast.count, 2);
    assert!(h.browsing.selected.is_empty());
    assert!(h.store.entries().unwrap().is_empty());

    // 3. Busy error with no modal open falls back to app.status(...) instead of silent drop.
    let new_ids = seed_url_entries(&mut h, cat, 1, "BusyItem");
    h.refresh().unwrap();
    h.browsing.selected = std::collections::HashSet::from([new_ids[0]]);
    h.editor_state.open = true;
    h.main_view.status.clear();
    h.press_key(Key::Delete);
    assert!(!h.main_view.modal_open());
    assert!(
        !h.main_view.status.is_empty(),
        "busy batch delete without modal must surface error via app.status"
    );
    assert_eq!(h.store.entries().unwrap().len(), 1);

    // 4. Deleting a collection ALWAYS keeps its confirmation modal even when skip is enabled.
    h.editor_state.open = false;
    open_delete_collection_modal(&mut h, cat);
    assert_eq!(
        h.main_view.modal_kind(),
        Some(MainModalKind::DeleteCollection)
    );
}

#[test]
fn category_rail_width_expands_only_when_active_group_category_has_icon() {
    use crate::test_harness::{ViewHarness, new_headless_app, seed_url_entries};
    use raptim_core::model::CollectionIcon;

    let mut app = new_headless_app(false, false);
    let g1 = app.group;
    let c1 = app.collection;
    let g2 = app.store.save_collection(None, None, "OtherGroup").unwrap();
    let c2 = app
        .store
        .save_collection(None, Some(g2), "OtherCat")
        .unwrap();
    seed_url_entries(&mut app, c1, 4, "Item");
    app.settings.hide_category_rail = false;
    app.settings.hide_workspace_frame = false;
    app.refresh().unwrap();

    // No icons: 76 DIP rail.
    assert_eq!(category_rail_width(&app), 76.0);
    assert!((grid::grid_area_width(400.0, false, false, 76.0) - 318.0).abs() < 0.01);
    assert!((grid::grid_area_width(400.0, false, true, 92.0) - 308.0).abs() < 0.01);
    assert!((grid::grid_area_width(400.0, true, false, 92.0) - 388.0).abs() < 0.01);

    // Icon on c2 (in g2) does NOT widen g1's rail.
    app.settings.collection_icons.insert(
        c2,
        CollectionIcon::Preset {
            id: "terminal".into(),
        },
    );
    assert_eq!(category_rail_width(&app), 76.0);

    // Icon on c1 (in active g1) widens rail to 92 DIP and narrows grid_area_rect accordingly.
    let mut h = ViewHarness::main(app, 420.0, 360.0);
    h.frames(3);
    let narrow_grid_w = h.main_view.grid_area_rect.w;
    h.settings
        .collection_icons
        .insert(c1, CollectionIcon::Preset { id: "apps".into() });
    assert_eq!(category_rail_width(&h), 92.0);
    h.frames(3);
    let wide_rail_grid_w = h.main_view.grid_area_rect.w;
    assert!(
        (narrow_grid_w - wide_rail_grid_w - 16.0).abs() < 0.5,
        "expected grid width to shrink by 16 DIP (narrow={narrow_grid_w}, wide_rail={wide_rail_grid_w})"
    );
    assert_eq!(h.group, g1);

    // Single-line icon label rendering & preset picker modal render cleanly without panics.
    h.settings.single_line_icon_labels = true;
    h.main_view.modal = Some(MainModal::CollectionIconPicker {
        id: c1,
        name: "Default".into(),
        error: String::new(),
    });
    h.frames(2);
    assert_eq!(
        h.main_view.modal_kind(),
        Some(MainModalKind::CollectionIconPicker)
    );
}
