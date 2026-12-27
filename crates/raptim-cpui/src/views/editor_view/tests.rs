use super::logic::*;
use super::*;
use raptim_core::{
    model::{Collection, LinkedFolder, Settings, ShowMode, SystemAction, Target},
    storage::Store,
};
use std::path::Path;

fn sample_collections() -> Vec<Collection> {
    vec![
        Collection {
            id: 1,
            parent_id: None,
            name: "Work".into(),
            position: 0,
        },
        Collection {
            id: 2,
            parent_id: Some(1),
            name: "Apps".into(),
            position: 0,
        },
        Collection {
            id: 3,
            parent_id: Some(1),
            name: "Mirror".into(),
            position: 1,
        },
        Collection {
            id: 4,
            parent_id: None,
            name: "LinkedOnlyGroup".into(),
            position: 1,
        },
        Collection {
            id: 5,
            parent_id: Some(4),
            name: "Mirror2".into(),
            position: 0,
        },
    ]
}

fn sample_settings_with_linked() -> Settings {
    let mut s = Settings::default();
    s.linked_folders.push(LinkedFolder {
        collection_id: 3,
        path: r"C:\Temp\Mirror".into(),
    });
    s.linked_folders.push(LinkedFolder {
        collection_id: 5,
        path: r"C:\Temp\Mirror2".into(),
    });
    s
}

#[test]
fn keystroke_value_and_standalone_modifiers() {
    // Canonical modifier ordering + primary key formatting.
    assert_eq!(
        keystroke_value(true, false, true, false, "s"),
        "Ctrl+Shift+S"
    );
    assert_eq!(
        keystroke_value(true, true, true, true, "space"),
        "Ctrl+Alt+Shift+Win+Space"
    );

    // Hydration round-trip preserves modifiers and primary key.
    let parsed = KeystrokeInput::from_keys("meta + d");
    assert!(parsed.win && !parsed.ctrl && !parsed.alt && !parsed.shift);
    assert_eq!(parsed.primary, "d");
    assert_eq!(
        keystroke_value(
            parsed.ctrl,
            parsed.alt,
            parsed.shift,
            parsed.win,
            &parsed.primary
        ),
        "Win+D"
    );

    // Standalone single modifier is valid for keystroke items.
    for (ctrl, alt, shift, win, label) in [
        (false, false, false, true, "Win"),
        (true, false, false, false, "Ctrl"),
        (false, true, false, false, "Alt"),
        (false, false, true, false, "Shift"),
    ] {
        let value = keystroke_value(ctrl, alt, shift, win, "");
        assert_eq!(value, label);
        assert!(hotkey::parse_keystroke(&value).is_ok());
    }
}

#[test]
fn keystroke_capture_tokens_hints_and_special_key_catalog() {
    use cpui::{Mods, Shortcut};

    assert_eq!(
        capture_keystroke(Shortcut::new(Key::Escape), 0),
        KeystrokeCapture::Cancel
    );
    assert_eq!(
        capture_keystroke(
            Shortcut {
                mods: Mods {
                    ctrl: true,
                    shift: true,
                    ..Mods::default()
                },
                key: KeyCode::Named(Key::Escape),
            },
            0
        ),
        KeystrokeCapture::Captured {
            ctrl: true,
            alt: false,
            shift: true,
            win: false,
            primary: "Esc".into(),
        }
    );
    assert_eq!(
        capture_keystroke(Shortcut::new(Key::Space), 1),
        KeystrokeCapture::Captured {
            ctrl: false,
            alt: true,
            shift: false,
            win: false,
            primary: "Space".into(),
        }
    );
    assert_eq!(
        capture_keystroke(
            Shortcut {
                mods: Mods {
                    ctrl: true,
                    ..Mods::default()
                },
                key: KeyCode::Named(Key::Enter),
            },
            0
        ),
        KeystrokeCapture::Captured {
            ctrl: true,
            alt: false,
            shift: false,
            win: false,
            primary: "Enter".into(),
        }
    );
    assert_eq!(
        capture_keystroke(Shortcut::new('v'), 2 | 4),
        KeystrokeCapture::Captured {
            ctrl: true,
            alt: false,
            shift: true,
            win: false,
            primary: "V".into(),
        }
    );

    assert_eq!(
        keystroke_tokens(true, false, true, false, "v"),
        vec!["Ctrl", "Shift", "V"]
    );
    assert!(keystroke_tokens(false, false, false, false, "").is_empty());

    assert!(builtin_system_action_hint("Win+D").is_some());
    assert!(builtin_system_action_hint("Win+V").is_some());
    assert!(builtin_system_action_hint("Win+.").is_some());
    assert!(builtin_system_action_hint("Win+Tab").is_some());
    assert!(builtin_system_action_hint("Ctrl+Shift+V").is_none());

    let groups = logic::key_picker_groups("");
    assert_eq!(groups.len(), 6);
    let mut total = 0usize;
    for (_, items) in &groups {
        for &(token, _, _) in items {
            total += 1;
            assert!(
                hotkey::parse_keystroke(token).is_ok(),
                "key picker token must be valid: {token}"
            );
        }
    }
    assert_eq!(total, 107);

    let f13 = logic::key_picker_groups("f13");
    assert!(
        f13.iter()
            .flat_map(|(_, items)| items.iter())
            .any(|&(tok, _, _)| tok == "F13")
    );
    let mute = logic::key_picker_groups("静音");
    assert!(
        mute.iter()
            .flat_map(|(_, items)| items.iter())
            .any(|&(tok, _, _)| tok == "VolumeMute")
    );
    let letter_e = logic::key_picker_groups("e");
    assert!(
        letter_e
            .iter()
            .flat_map(|(_, items)| items.iter())
            .any(|&(tok, _, _)| tok == "E")
    );
    let period = logic::key_picker_groups(".");
    assert!(
        period
            .iter()
            .flat_map(|(_, items)| items.iter())
            .any(|&(tok, _, _)| tok == ".")
    );
}

#[test]
fn keystroke_validation_rejects_reserved_and_global_hotkey_and_autofills_name() {
    let cols = sample_collections();
    let mut settings = Settings {
        hotkey_enabled: true,
        hotkey: "Ctrl+Alt+Space".into(),
        ..Settings::default()
    };
    let base = Path::new(r"C:\Raptim");

    // Win+L rejected
    let mut state = EditorState {
        collection_id: 2,
        kind: 7,
        key_win: true,
        key_input: "L".into(),
        ..Default::default()
    };
    assert!(prepare_entry_for_save(&state, &cols, &settings, base).is_err());

    // Ctrl+Alt+Delete rejected
    state.key_win = false;
    state.key_ctrl = true;
    state.key_alt = true;
    state.key_input = "Delete".into();
    assert!(prepare_entry_for_save(&state, &cols, &settings, base).is_err());

    // Global summon hotkey collision rejected when hotkey_enabled = true
    state.key_input = "Space".into();
    assert!(prepare_entry_for_save(&state, &cols, &settings, base).is_err());

    // Allowed once global hotkey is disabled, and blank name auto-fills canonical combo
    settings.hotkey_enabled = false;
    let saved = prepare_entry_for_save(&state, &cols, &settings, base).unwrap();
    assert_eq!(saved.name, "Ctrl+Alt+Space");
    assert_eq!(
        saved.target,
        Target::Keystroke {
            keys: "Ctrl+Alt+Space".into()
        }
    );

    // Editing a keystroke whose name matched its original combo keeps name synced; custom name stays
    let mut edit_state = EditorState {
        editing_id: 9,
        collection_id: 2,
        name: "Win+D".into(),
        kind: 7,
        key_win: true,
        key_input: "D".into(),
        ..Default::default()
    };
    edit_state.original = Some(build_entry_draft_unchecked(&edit_state));
    edit_state.key_input = "E".into();
    let renamed = prepare_entry_for_save(&edit_state, &cols, &settings, base).unwrap();
    assert_eq!(renamed.name, "Win+E");

    edit_state.name = "My Shortcut".into();
    let custom = prepare_entry_for_save(&edit_state, &cols, &settings, base).unwrap();
    assert_eq!(custom.name, "My Shortcut");
}

#[test]
fn url_auto_switch_only_in_add_mode_for_path_kinds() {
    for link in [
        "steam://rungameid/730",
        "MS-SETTINGS:display",
        "mailto:me@example.com",
        "vscode://file/C:/Main.rs",
    ] {
        let mut kind = 0;
        assert!(maybe_auto_switch_url(false, &mut kind, link));
        assert_eq!(kind, 3);
    }
    for path in [
        "C:/Apps/game.exe",
        "C://Apps/game.exe",
        "host.example:8080",
        "program.exe",
        "file:///C:/bad.exe",
        "steam://run/7 30",
    ] {
        let mut kind = 0;
        assert!(!maybe_auto_switch_url(false, &mut kind, path));
        assert_eq!(kind, 0);
    }
    let mut kind = 0;
    assert!(maybe_auto_switch_url(
        false,
        &mut kind,
        "https://example.com"
    ));
    assert_eq!(kind, 3);

    // Case-insensitive http:// on File kind
    let mut kind = 1;
    assert!(maybe_auto_switch_url(
        false,
        &mut kind,
        "  HTTP://localhost:8080/test "
    ));
    assert_eq!(kind, 3);

    // Does NOT auto-switch in edit mode
    let mut kind = 0;
    assert!(!maybe_auto_switch_url(
        true,
        &mut kind,
        "https://example.com"
    ));
    assert_eq!(kind, 0);

    // Does NOT auto-switch on invalid URLs (spaces) or non-path kinds
    let mut kind = 2;
    assert!(!maybe_auto_switch_url(
        false,
        &mut kind,
        "https://bad url.com"
    ));
    assert_eq!(kind, 2);

    let mut kind = 5;
    assert!(!maybe_auto_switch_url(
        false,
        &mut kind,
        "https://example.com"
    ));
    assert_eq!(kind, 5);
}

#[test]
fn dirty_snapshot_tracks_all_typed_fields_and_reverts_cleanly() {
    let mut state = EditorState {
        editing_id: 42,
        collection_id: 2,
        name: "Editor".into(),
        kind: 0,
        target: r"C:\Tools\app.exe".into(),
        arguments: "--fast".into(),
        working_dir: r"C:\Tools".into(),
        elevated: false,
        show_mode: ShowMode::Normal.index(),
        aliases: "ed".into(),
        notes: "Initial".into(),
        position: 1,
        ..Default::default()
    };
    state.original = Some(build_entry_draft_unchecked(&state));
    assert!(!is_editor_dirty(&state));

    // Modifying each typed field triggers dirty; restoring clears dirty
    state.arguments.push_str(" --verbose");
    assert!(is_editor_dirty(&state));
    state.arguments = "--fast".into();
    assert!(!is_editor_dirty(&state));

    state.elevated = true;
    assert!(is_editor_dirty(&state));
    state.elevated = false;
    assert!(!is_editor_dirty(&state));

    state.show_mode = ShowMode::Maximized.index();
    assert!(is_editor_dirty(&state));
    state.show_mode = ShowMode::Normal.index();
    assert!(!is_editor_dirty(&state));

    state.working_dir = r"C:\Other".into();
    assert!(is_editor_dirty(&state));
    state.working_dir = r"C:\Tools".into();
    assert!(!is_editor_dirty(&state));

    state.collection_id = 3;
    assert!(is_editor_dirty(&state));
    state.collection_id = 2;
    assert!(!is_editor_dirty(&state));

    state.icon_bytes = vec![1, 2, 3];
    assert!(is_editor_dirty(&state));
    state.icon_bytes.clear();
    assert!(!is_editor_dirty(&state));

    state.notes.push_str("\nline 2");
    assert!(is_editor_dirty(&state));
    state.notes = "Initial".into();
    assert!(!is_editor_dirty(&state));
}

#[test]
fn all_eight_target_kinds_validate_serialize_and_enforce_store_dup_key() {
    let temp = tempfile::tempdir().unwrap();
    let db = temp.path().join("raptim.db");
    let mut store = Store::open(&db).unwrap();
    store.ensure_categories().unwrap();
    let collections = store.collections().unwrap();
    let cat_id = collections
        .iter()
        .find(|c| c.parent_id.is_some())
        .unwrap()
        .id;
    let settings = Settings::default();

    let cases: Vec<EditorState> = vec![
        EditorState {
            collection_id: cat_id,
            name: "Prog".into(),
            kind: 0,
            target: r"C:\Windows\System32\notepad.exe".into(),
            arguments: "/A".into(),
            working_dir: r"C:\Windows".into(),
            elevated: true,
            show_mode: 1,
            ..Default::default()
        },
        EditorState {
            collection_id: cat_id,
            name: "Doc".into(),
            kind: 1,
            target: r"C:\Docs\readme.txt".into(),
            ..Default::default()
        },
        EditorState {
            collection_id: cat_id,
            name: "Dir".into(),
            kind: 2,
            target: r"C:\Docs".into(),
            ..Default::default()
        },
        EditorState {
            collection_id: cat_id,
            name: "Site".into(),
            kind: 3,
            target: "example.com/docs".into(),
            ..Default::default()
        },
        EditorState {
            collection_id: cat_id,
            name: "Link".into(),
            kind: 4,
            target: r"C:\Links\tool.lnk".into(),
            show_mode: 2,
            ..Default::default()
        },
        EditorState {
            collection_id: cat_id,
            name: "Calc".into(),
            kind: 5,
            target: "Microsoft.WindowsCalculator_8wekyb3d8bbwe!App".into(),
            ..Default::default()
        },
        EditorState {
            collection_id: cat_id,
            name: "Lock".into(),
            kind: 6,
            system_action_index: SystemAction::LockScreen.index() as i32,
            ..Default::default()
        },
        EditorState {
            collection_id: cat_id,
            name: String::new(),
            kind: 7,
            key_win: true,
            key_input: "d".into(),
            ..Default::default()
        },
    ];

    for state in &cases {
        let entry = prepare_entry_for_save(state, &collections, &settings, temp.path())
            .expect("valid target kind");
        if state.kind == 3 {
            assert_eq!(
                entry.target,
                Target::Url {
                    url: "https://example.com/docs".into()
                }
            );
        }
        if state.kind == 7 {
            assert_eq!(entry.name, "Win+D");
        }
        store.save_entry(&entry).expect("save first occurrence");
        // Unified dup_key check rejects saving the same target twice in the same category
        assert!(store.save_entry(&entry).is_err());
    }

    // Linked-folder subcategory is rejected before touching Store
    let linked_cols = sample_collections();
    let linked_settings = sample_settings_with_linked();
    let linked_state = EditorState {
        collection_id: 3,
        name: "Blocked".into(),
        kind: 1,
        target: r"C:\Docs\a.txt".into(),
        ..Default::default()
    };
    assert!(
        prepare_entry_for_save(&linked_state, &linked_cols, &linked_settings, temp.path()).is_err()
    );
}

#[test]
fn category_tree_excludes_linked_folders_and_navigates_with_keyboard() {
    let cols = sample_collections();
    let settings = sample_settings_with_linked();
    let mut expanded = HashSet::new();

    // Collapsed: only group 1 ("Work") appears; group 4 has only linked folders so omitted
    let nodes = build_category_tree_nodes(&cols, &settings, &expanded);
    assert_eq!(nodes.len(), 1);
    assert_eq!(nodes[0].id, 1);

    // Right arrow expands group 1
    assert_eq!(
        step_category_tree(&nodes, 0, 2),
        Some(TreeKeyStep::ToggleGroup(1))
    );
    expanded.insert(1);

    // Expanded: group 1 + non-linked child 2 ("Apps"), linked child 3 excluded
    let nodes = build_category_tree_nodes(&cols, &settings, &expanded);
    assert_eq!(nodes.len(), 2);
    assert_eq!(nodes[1].id, 2);
    assert_eq!(nodes[1].parent_id, Some(1));

    // Down moves to leaf, Enter selects leaf, Left jumps back to parent group
    assert_eq!(
        step_category_tree(&nodes, 0, 1),
        Some(TreeKeyStep::Cursor {
            index: 1,
            id: 2,
            is_leaf: true
        })
    );
    assert_eq!(
        step_category_tree(&nodes, 1, 0),
        Some(TreeKeyStep::ActivateLeaf(2))
    );
    assert_eq!(
        step_category_tree(&nodes, 1, -2),
        Some(TreeKeyStep::Cursor {
            index: 0,
            id: 1,
            is_leaf: false
        })
    );
    assert_eq!(
        step_category_tree(&nodes, 0, -2),
        Some(TreeKeyStep::ToggleGroup(1))
    );
}

#[test]
fn favicon_and_local_icon_triggers_respect_offline_first_boundary() {
    let new_url = Entry {
        id: 0,
        collection_id: 2,
        name: "Example".into(),
        aliases: String::new(),
        notes: String::new(),
        target: Target::Url {
            url: "https://example.com".into(),
        },
        icon: Vec::new(),
        position: 0,
    };
    assert!(should_fetch_url_favicon(&new_url, None, false));
    assert!(!should_extract_local_icon(&new_url));

    // Editing only notes on an existing iconless URL does NOT re-hit the network unless
    // the user explicitly clicked "Web" (`force_refetch = true`).
    let existing_iconless = Entry {
        id: 10,
        ..new_url.clone()
    };
    let notes_edited = Entry {
        notes: "Updated".into(),
        ..existing_iconless.clone()
    };
    assert!(!should_fetch_url_favicon(
        &notes_edited,
        Some(&existing_iconless),
        false,
    ));
    assert!(should_fetch_url_favicon(
        &notes_edited,
        Some(&existing_iconless),
        true,
    ));

    // Changing the URL or clearing a previous custom icon DOES trigger post-save favicon fetch
    let url_changed = Entry {
        target: Target::Url {
            url: "https://rust-lang.org".into(),
        },
        ..existing_iconless.clone()
    };
    assert!(should_fetch_url_favicon(
        &url_changed,
        Some(&existing_iconless),
        false,
    ));

    let with_custom_icon = Entry {
        icon: vec![1, 2, 3],
        ..existing_iconless.clone()
    };
    assert!(!should_fetch_url_favicon(
        &with_custom_icon,
        Some(&existing_iconless),
        false,
    ));
    assert!(!should_fetch_url_favicon(
        &with_custom_icon,
        Some(&existing_iconless),
        true,
    ));
    assert!(should_fetch_url_favicon(
        &existing_iconless,
        Some(&with_custom_icon),
        false,
    ));

    let steam = Entry {
        target: Target::Url {
            url: "steam://open/library".into(),
        },
        ..existing_iconless.clone()
    };
    assert!(!should_fetch_url_favicon(&steam, None, true));
    assert!(should_extract_local_icon(&steam));

    for (link, expected) in [
        ("steam://open/library", IconName::ExternalLink),
        ("MS-SETTINGS:display", IconName::Settings),
        ("localhost:8080", IconName::Globe),
        ("HTTPS://example.com/?next=steam://run/730", IconName::Globe),
    ] {
        let draft = EditorState {
            kind: 3,
            target: link.into(),
            ..Default::default()
        };
        assert_eq!(draft_fallback_icon(&draft), expected);
        assert_eq!(crate::icons::fallback_icon(&build_target(&draft)), expected);
    }

    // Local file with empty icon extracts locally; SystemAction & Keystroke never do
    let local = Entry {
        target: Target::File {
            path: r"C:\a.txt".into(),
        },
        ..existing_iconless.clone()
    };
    assert!(should_extract_local_icon(&local));
    let sys = Entry {
        target: Target::SystemAction {
            action: SystemAction::LockScreen,
        },
        ..existing_iconless
    };
    assert!(!should_extract_local_icon(&sys));
}

#[test]
fn system_action_groups_cover_all_42_actions_and_filter() {
    let groups = system_action_groups("");
    assert_eq!(groups.len(), 5);
    let total: usize = groups.iter().map(|(_, items)| items.len()).sum();
    assert_eq!(total, SystemAction::ALL.len());
    assert_eq!(total, 42);

    let filtered = system_action_groups("lock");
    assert!(
        filtered
            .iter()
            .flat_map(|(_, items)| items.iter())
            .any(|&a| a == SystemAction::LockScreen)
    );
}

#[test]
fn icon_reset_button_hides_only_for_builtin_kinds_without_custom_icon() {
    for kind in 0..=5 {
        assert!(icon_reset_button_label(kind, false).is_some());
        assert!(icon_reset_button_label(kind, true).is_some());
    }
    assert!(icon_reset_button_label(6, false).is_none());
    assert!(icon_reset_button_label(7, false).is_none());
    assert!(icon_reset_button_label(6, true).is_some());
    assert!(icon_reset_button_label(7, true).is_some());
}

#[test]
fn ui_flow_first_field_accepts_a_pasted_link_and_keeps_the_name_editable() {
    use crate::test_harness::{ViewHarness, new_headless_app};
    use cpui::Shortcut;

    let mut app = new_headless_app(false, true);
    app.editor_state.open = true;
    app.editor_state.generation = 1;
    app.editor_state.collection_id = app.collection;
    let mut h = ViewHarness::editor(app, 472.0, 492.0);
    h.frames(2);
    let link = "steam://open/library";
    // Simulate CPUI's already-delivered paste event, without the system clipboard.
    h.ctx.input.text = link.into();
    h.press_shortcut(Shortcut::command('v'));
    h.ctx.input.text.clear();
    h.frame();
    assert_eq!(h.editor_state.kind, 3);
    assert_eq!(h.editor_state.target, link);
    assert!(h.editor_state.name.is_empty());
    h.type_text("My games");
    h.press_shortcut(Shortcut::command(Key::Enter));
    h.pump_updates(4);
    let saved = h.store.entries().unwrap().pop().unwrap();
    assert_eq!(saved.name, "My games");
    assert_eq!(saved.target.value(), link);
}

#[test]
fn ui_flow_drop_shortcut_fills_only_an_empty_draft_and_waits_for_save() {
    use crate::state::AppEvent;
    use crate::test_harness::{ViewHarness, new_headless_app};
    use cpui::Shortcut;

    let dir = tempfile::tempdir().unwrap();
    let link = "steam://rungameid/730";
    let path = dir.path().join("游戏 730.url");
    std::fs::write(&path, format!("[InternetShortcut]\r\nURL={link}\r\n")).unwrap();
    let mut app = new_headless_app(false, true);
    app.editor_state.open = true;
    app.editor_state.generation = 1;
    app.editor_state.collection_id = app.collection;
    let mut h = ViewHarness::editor(app, 472.0, 492.0);
    h.frames(2);
    h.events
        .send(AppEvent::EditorDrop(ExternalDrop::Files(vec![path])));
    h.pump_until(|app| !app.editor_state.icon_pending);
    h.frame();
    assert_eq!(h.editor_state.kind, 3);
    assert_eq!(h.editor_state.name, "游戏 730");
    assert_eq!(h.editor_state.target, link);
    assert!(h.editor_state.dirty);
    assert!(h.store.entries().unwrap().is_empty());
    h.events.send(AppEvent::EditorDrop(ExternalDrop::Text(
        "ms-settings:display".into(),
    )));
    h.pump_update();
    assert_eq!(h.editor_state.target, link);
    assert!(!h.editor_state.icon_pending);
    h.press_shortcut(Shortcut::command(Key::Enter));
    h.pump_updates(4);
    let saved = h.store.entries().unwrap().pop().unwrap();
    assert_eq!(saved.target.value(), link);
    assert!(h.test_desktop.as_ref().unwrap().launches.is_empty());
}

#[test]
fn ui_flow_late_shortcut_results_preserve_newer_draft_edits() {
    use crate::test_harness::{ViewHarness, new_headless_app};

    let mut app = new_headless_app(false, true);
    app.editor_state.open = true;
    app.editor_state.generation = 1;
    app.editor_state.collection_id = app.collection;
    let mut h = ViewHarness::editor(app, 472.0, 492.0);
    h.frames(2);
    let shortcut = || ExternalDrop::BrowserUrl {
        url: "steam://run/730".into(),
        title: "Game".into(),
    };
    apply_editor_drop(&mut h, shortcut());
    h.editor_state.target = r"C:\Tools\App.exe".into();
    h.pump_until(|app| !app.editor_state.icon_pending);
    assert_eq!(h.editor_state.kind, 0);
    assert_eq!(h.editor_state.target, r"C:\Tools\App.exe");
    h.editor_state.target.clear();
    h.editor_state.name = "My game".into();
    h.editor_state.icon_bytes = vec![1, 2, 3];
    apply_editor_drop(&mut h, shortcut());
    h.pump_until(|app| !app.editor_state.icon_pending);
    assert_eq!(h.editor_state.target, "steam://run/730");
    assert_eq!(h.editor_state.name, "My game");
    assert_eq!(h.editor_state.icon_bytes, [1, 2, 3]);
}

#[test]
fn ui_flow_pasted_steam_link_switches_type_saves_and_reopens() {
    use crate::test_harness::{ViewHarness, new_headless_app};
    use cpui::{Shortcut, accesskit::Role};

    let mut app = new_headless_app(false, true);
    app.editor_state = EditorState {
        open: true,
        generation: 1,
        collection_id: app.collection,
        target: "target-seed".into(),
        ..Default::default()
    };
    let mut h = ViewHarness::editor(app, 472.0, 640.0);
    h.frames(2);
    let (field, _) = h
        .a11y_nodes_by_role(Role::TextInput)
        .into_iter()
        .find(|(_, node)| node.value() == Some("target-seed"))
        .unwrap();
    let link = "steam://rungameid/730";
    assert!(h.a11y_set_value(field, link));
    assert_eq!(h.editor_state.kind, 3);
    assert!(h.editor_state.dirty);
    h.press_shortcut(Shortcut::command(Key::Enter));
    h.pump_updates(4);
    assert!(!h.editor_state.open);
    let saved = h.store.entries().unwrap().pop().unwrap();
    assert_eq!(saved.target.value(), link);
    assert!(saved.name.contains("730"));
    h.editor_state = EditorState {
        open: true,
        generation: 2,
        editing_id: saved.id,
        collection_id: saved.collection_id,
        kind: saved.target.kind_index(),
        name: saved.name.clone(),
        ..Default::default()
    };
    h.frame();
    assert!(!h.editor_state.dirty);
    assert_eq!(build_entry_draft_unchecked(&h.editor_state), saved);
    h.editor_state.target = "steam://open/library".into();
    h.frame();
    assert!(h.editor_state.dirty);
}

#[test]
fn ui_flow_ctrl_enter_records_then_saves_and_reloads_a_keystroke() {
    use crate::test_harness::{ViewHarness, new_headless_app};
    use cpui::Shortcut;

    let mut app = new_headless_app(false, true);
    app.editor_state.open = true;
    app.editor_state.generation = 1;
    app.editor_state.collection_id = app.collection;
    app.editor_state.kind = 7;
    let mut h = ViewHarness::editor(app, 472.0, 492.0);
    h.frames(2);
    h.editor_state.recording_keystroke = true;
    h.press_shortcut(Shortcut::command(Key::Enter));
    h.pump_updates(4);
    assert!(!h.editor_state.recording_keystroke);
    assert!(h.editor_state.open);
    assert!(h.store.entries().unwrap().is_empty());

    h.editor_state.recording_keystroke = true;
    h.press_shortcut(Shortcut::new(Key::Escape));
    assert!(!h.editor_state.recording_keystroke);
    assert!(!h.editor_state.discard_confirm);
    h.press_shortcut(Shortcut::command(Key::Enter));
    h.pump_updates(4);
    assert!(!h.editor_state.open);
    let entries = h.store.entries().unwrap();
    assert_eq!(entries.len(), 1);
    let saved = &entries[0];
    assert_eq!(
        saved.target,
        Target::Keystroke {
            keys: "Ctrl+Enter".into()
        }
    );

    h.editor_state = EditorState {
        open: true,
        generation: 1,
        editing_id: saved.id,
        collection_id: saved.collection_id,
        kind: saved.target.kind_index(),
        name: saved.name.clone(),
        ..Default::default()
    };
    h.frame();
    assert_eq!(build_entry_draft_unchecked(&h.editor_state), *saved);
}

#[test]
fn web_icon_reset_sets_force_favicon_refetch_and_ime_commit_blocks_submit() {
    use crate::test_harness::{ViewHarness, new_headless_app};

    let mut app = new_headless_app(false, true);
    let cat_id = app
        .collections
        .iter()
        .find(|c| c.parent_id.is_some())
        .unwrap()
        .id;

    // Resetting a web icon requests a fresh favicon when saving.
    app.editor_state.open = true;
    app.editor_state.generation = 1;
    app.editor_state.hydrated_generation = 1;
    app.editor_state.collection_id = cat_id;
    app.editor_state.kind = 3;
    app.editor_state.name = "Docs".into();
    app.editor_state.target = "https://example.com".into();
    reset_to_default_icon(&mut app);
    assert!(app.editor_state.force_favicon_refetch);

    app.editor_state.kind = 1;
    reset_to_default_icon(&mut app);
    assert!(!app.editor_state.force_favicon_refetch);

    // Same-frame IME commit (preedit emptied on frame N+1 while committed text + Enter arrive)
    // must NOT prematurely trigger save_editor.
    app.editor_state.kind = 3;
    app.editor_state.name = "Docs".into();
    app.editor_state.target = "https://example.com".into();
    app.editor_state.focus_name_next = true;
    let mut h = ViewHarness::editor(app, 460.0, 520.0);
    h.frame();

    // Frame 1: IME preedit active -> records `was_composing = true`
    h.ime_preedit("wen");
    assert!(h.editor_state.was_composing);

    // Frame 2: IME commits text on the same frame as Enter -> must NOT save
    h.ime_commit("文", true);
    assert!(
        h.store.entries().unwrap().is_empty(),
        "IME commit Enter must not prematurely save Editor"
    );

    // Dropped icons must ignore unsupported files and blocked editor states.
    let epoch_before = h.editor_state.icon_epoch;
    apply_editor_drop(&mut h, ExternalDrop::Files(vec![r"C:\notes.txt".into()]));
    assert_eq!(h.editor_state.icon_epoch, epoch_before);
    h.editor_state.discard_confirm = true;
    apply_editor_drop(&mut h, ExternalDrop::Files(vec![r"C:\icon.png".into()]));
    assert_eq!(h.editor_state.icon_epoch, epoch_before);
    h.editor_state.discard_confirm = false;
    h.editor_state.open = false;
    apply_editor_drop(&mut h, ExternalDrop::Files(vec![r"C:\icon.png".into()]));
    assert_eq!(h.editor_state.icon_epoch, epoch_before);
}

#[test]
fn all_eight_target_kinds_and_overlays_render_settle_and_pass_a11y_invariants() {
    use crate::test_harness::{ViewHarness, first_group_and_category, new_headless_app};

    for &(w, h_px) in &[(472.0, 492.0), (420.0, 380.0)] {
        for kind in 0..=7 {
            let mut app = new_headless_app(kind % 2 == 1, false);
            let (_, cat_id) = first_group_and_category(&app);
            app.editor_state.open = true;
            app.editor_state.generation = 1;
            app.editor_state.collection_id = cat_id;
            app.editor_state.kind = kind;
            app.editor_state.name = format!("Kind {kind}");
            app.editor_state.mark_preview_hydrated();

            let mut h = ViewHarness::new(app, w, h_px, 1.0, kind % 2 == 1, false, true, render);
            assert!(
                h.settle(30).is_ok(),
                "editor kind {kind} ({w}x{h_px}) failed to settle"
            );
            h.assert_a11y_and_layout_invariants(w, h_px);
        }
    }

    // Category tree overlay
    let mut app = new_headless_app(false, false);
    let (_, cat_id) = first_group_and_category(&app);
    app.editor_state.open = true;
    app.editor_state.generation = 1;
    app.editor_state.collection_id = cat_id;
    app.editor_state.kind = 0;
    app.editor_state.collection_open = true;
    app.editor_state.mark_preview_hydrated();
    let mut h = ViewHarness::editor(app, 472.0, 492.0);
    assert!(h.settle(30).is_ok());
    h.assert_a11y_and_layout_invariants(472.0, 492.0);
    h.press_key(Key::Escape);
    assert!(!h.editor_state.collection_open);

    // SystemAction picker overlay
    h.editor_state.kind = 6;
    h.editor_state.action_picker_open = true;
    assert!(h.settle(30).is_ok());
    h.assert_a11y_and_layout_invariants(472.0, 492.0);
    h.press_key(Key::Escape);
    assert!(!h.editor_state.action_picker_open);

    // Keystroke picker overlay
    h.editor_state.kind = 7;
    h.editor_state.key_picker_open = true;
    assert!(h.settle(30).is_ok());
    h.assert_a11y_and_layout_invariants(472.0, 492.0);
    h.press_key(Key::Escape);
    assert!(!h.editor_state.key_picker_open);
}
