//! Backward-compatibility regression suite locking down Raptim v0.2.3 on-disk contracts:
//! SQLite v2 schema (`user_version = 2`, plain non-unique `entries_collection` index),
//! JSON v2 export/restore (`format_version = 2`, Base64 icons, legacy settings folding),
//! strict v0.2.3 `#[serde(deny_unknown_fields)]` wire compatibility, and OS/path invariants.

use raptim::{
    diagnostics,
    model::{
        Collection, Entry, Error, Export, LinkedFolder, Settings, ShowMode, SystemAction, Target,
    },
    paths,
    platform::{Instance, autostart_mismatch},
    session::WindowState,
    storage::{PreparedRestore, Store},
};
use rusqlite::{Connection, OpenFlags};
use std::{
    collections::{HashMap, HashSet},
    path::{Path, PathBuf},
};

fn fixtures_dir() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("tests")
        .join("fixtures")
}

fn copy_fixture_to_temp(name: &str) -> (tempfile::TempDir, PathBuf) {
    let dir = tempfile::tempdir().expect("create tempdir");
    let dest = dir.path().join(name);
    std::fs::copy(fixtures_dir().join(name), &dest).expect("copy fixture to tempdir");
    (dir, dest)
}

fn png_dimensions(bytes: &[u8]) -> (u32, u32) {
    assert!(
        bytes.starts_with(b"\x89PNG\r\n\x1a\n"),
        "icon blob must start with PNG signature"
    );
    let img = raptim::icons::decode_rgba(bytes).expect("icon blob must be a valid PNG");
    (img.width, img.height)
}

/// Frozen mirror of Raptim v0.2.3's strict `#[serde(deny_unknown_fields)]` serialized schema.
///
/// Deserializing newly serialized output into these types guarantees that future refactors never
/// emit unknown JSON fields (or leak `skip_serializing` legacy fields) that would fail to parse
/// on v0.2.3.
#[allow(dead_code)]
mod v023_schema {
    use serde::Deserialize;
    use std::collections::HashSet;

    #[derive(Debug, Deserialize)]
    #[serde(rename_all = "snake_case")]
    pub enum V023ShowMode {
        Normal,
        Maximized,
        Minimized,
    }

    #[derive(Debug, Deserialize)]
    #[serde(rename_all = "snake_case")]
    pub enum V023SystemAction {
        ShowDesktop,
        TaskView,
        Screenshot,
        ClipboardHistory,
        EmojiPanel,
        LockScreen,
        ScreenOff,
        Sleep,
        Hibernate,
        SignOut,
        Restart,
        Shutdown,
        VolumeMute,
        VolumeUp,
        VolumeDown,
        MediaPlayPause,
        MediaNext,
        MediaPrev,
        FileExplorer,
        RecycleBin,
        EmptyRecycleBin,
        TaskManager,
        Calculator,
        Notepad,
        CommandPrompt,
        PowerShell,
        RemoteDesktop,
        OnScreenKeyboard,
        Magnifier,
        WindowsSettings,
        ControlPanel,
        NetworkSettings,
        BluetoothSettings,
        SoundSettings,
        DisplaySettings,
        PowerSettings,
        AppsSettings,
        StartupApps,
        DeviceManager,
        Services,
        DiskCleanup,
        RegistryEditor,
    }

    #[derive(Debug, Deserialize)]
    #[serde(tag = "kind", rename_all = "snake_case", deny_unknown_fields)]
    pub enum V023Target {
        Program {
            path: String,
            arguments: String,
            working_dir: String,
            elevated: bool,
            show: V023ShowMode,
        },
        File {
            path: String,
        },
        Folder {
            path: String,
        },
        Url {
            url: String,
        },
        Shortcut {
            path: String,
            show: V023ShowMode,
        },
        App {
            aumid: String,
        },
        SystemAction {
            action: V023SystemAction,
        },
        Keystroke {
            keys: String,
        },
    }

    #[derive(Debug, Deserialize)]
    #[serde(deny_unknown_fields)]
    pub struct V023Collection {
        pub id: i64,
        pub parent_id: Option<i64>,
        pub name: String,
        pub position: i64,
    }

    #[derive(Debug, Deserialize)]
    #[serde(deny_unknown_fields)]
    pub struct V023Entry {
        #[serde(default)]
        pub icon: String,
        pub id: i64,
        pub collection_id: i64,
        pub name: String,
        pub aliases: String,
        pub notes: String,
        pub target: V023Target,
        pub position: i64,
    }

    #[derive(Debug, Deserialize)]
    #[serde(deny_unknown_fields)]
    pub struct V023LinkedFolder {
        pub collection_id: i64,
        pub path: String,
    }

    /// Deliberately omits the `skip_serializing` `hot_corner_*` aliases so any accidental
    /// re-emission is caught immediately.
    #[derive(Debug, Deserialize)]
    #[serde(deny_unknown_fields)]
    pub struct V023Settings {
        pub hotkey: String,
        pub hotkey_enabled: bool,
        pub pin_shortcut_enabled: bool,
        pub pin_shortcut: String,
        pub summon_at_cursor: bool,
        pub summon_position: Option<u8>,
        pub middle_click_summon: bool,
        pub middle_click_long_press: bool,
        pub middle_click_scope: u8,
        pub autostart: bool,
        pub theme_mode: u8,
        pub language: u8,
        pub ui_scale_percent: u16,
        pub double_click: bool,
        pub type_to_search: bool,
        pub recent_items: bool,
        pub middle_reveal: bool,
        pub double_click_add: bool,
        pub icon_size: u8,
        pub show_icon_labels: bool,
        pub list_view: bool,
        pub compact_list: bool,
        pub hide_category_rail: bool,
        pub edge_hide: bool,
        pub edge_hover_reveal: bool,
        pub edge_strip_visible: bool,
        pub edge_strip_width_px: u32,
        pub edge_reveal_delay_ms: u32,
        pub edge_collapse_delay_ms: u32,
        pub hide_on_focus_loss: bool,
        pub hover_switch: bool,
        pub hover_delay_ms: u32,
        pub wheel_switch_tabs: bool,
        pub relative_paths: bool,
        pub hide_after_launch: bool,
        pub launch_on_cursor_screen: bool,
        pub fullscreen_protection: bool,
        pub protection_log: bool,
        pub protected_apps: Vec<String>,
        #[serde(default)]
        pub linked_folders: Vec<V023LinkedFolder>,
    }

    #[derive(Debug, Deserialize)]
    #[serde(deny_unknown_fields)]
    pub struct V023Export {
        pub format_version: u32,
        pub collections: Vec<V023Collection>,
        pub entries: Vec<V023Entry>,
        pub settings: V023Settings,
    }

    #[derive(Debug, Deserialize)]
    #[serde(deny_unknown_fields)]
    pub struct V023WindowState {
        pub always_on_top: bool,
        pub x: i32,
        pub y: i32,
        pub width: f32,
        pub height: f32,
        pub monitor: String,
        pub edge: Option<u8>,
        pub group: i64,
        pub category: i64,
        #[serde(default)]
        pub collapsed: HashSet<i64>,
    }
}

fn assert_rich_settings_core(settings: &Settings, expect_summon_position: Option<u8>) {
    assert_eq!(settings.hotkey, "Ctrl+Shift+F9");
    assert!(settings.hotkey_enabled);
    assert!(settings.pin_shortcut_enabled);
    assert_eq!(settings.pin_shortcut, "Alt+P");
    assert_eq!(settings.summon_position, expect_summon_position);
    assert!(settings.middle_click_summon);
    assert!(!settings.middle_click_long_press);
    assert_eq!(
        settings.middle_click_scope,
        Settings::MIDDLE_CLICK_SCOPE_DESKTOP_TASKBAR
    );
    assert!(!settings.autostart);
    assert_eq!(settings.theme_mode, 2);
    assert_eq!(settings.language, 1);
    assert_eq!(settings.ui_scale_percent, 135);
    assert!(settings.double_click);
    assert!(settings.type_to_search);
    assert!(settings.recent_items);
    assert!(settings.middle_reveal);
    assert!(settings.double_click_add);
    assert_eq!(settings.icon_size, 2);
    assert!(!settings.show_icon_labels);
    assert!(settings.list_view);
    assert!(settings.compact_list);
    assert!(settings.hide_category_rail);
    assert!(settings.edge_hide);
    assert!(settings.edge_hover_reveal);
    assert!(settings.edge_strip_visible);
    assert_eq!(settings.edge_strip_width_px, 4);
    assert_eq!(settings.edge_reveal_delay_ms, 280);
    assert_eq!(settings.edge_collapse_delay_ms, 420);
    assert!(!settings.legacy_corner_enabled);
    assert!(settings.hide_on_focus_loss);
    assert!(settings.hover_switch);
    assert_eq!(settings.hover_delay_ms, 500);
    assert!(settings.wheel_switch_tabs);
    assert!(settings.relative_paths);
    assert!(settings.hide_after_launch);
    assert!(settings.launch_on_cursor_screen);
    assert!(settings.fullscreen_protection);
    assert!(settings.protection_log);
    assert_eq!(
        settings.protected_apps,
        vec![
            r"C:\Games\ExampleGame\game.exe".to_string(),
            r"C:\Apps\OBS\obs64.exe".to_string(),
        ]
    );
    assert_eq!(
        settings.linked_folders,
        vec![LinkedFolder {
            collection_id: 6,
            path: r"C:\Linked\Mirror".to_string(),
        }]
    );
}

fn assert_all_eight_target_kinds_and_icons(
    store: &Store,
    entries: &[Entry],
    has_icon: &HashSet<i64>,
) {
    let by_name: HashMap<&str, &Entry> = entries.iter().map(|e| (e.name.as_str(), e)).collect();

    // 1. Program (elevated, Maximized, args + working_dir, legacy 256px PNG icon)
    let builder = by_name["构建控制台"];
    assert_eq!(builder.collection_id, 2);
    assert_eq!(builder.aliases, "build;cmd;dev");
    assert_eq!(builder.notes, "以管理员身份启动\n带自定义工作目录");
    assert_eq!(
        builder.target,
        Target::Program {
            path: r"C:\Apps\Builder\builder.exe".into(),
            arguments: "--profile release --color=always".into(),
            working_dir: r"C:\Apps\Builder".into(),
            elevated: true,
            show: ShowMode::Maximized,
        }
    );
    assert!(has_icon.contains(&builder.id));
    assert_eq!(
        png_dimensions(&store.icon_bytes(builder.id).unwrap()),
        (256, 256)
    );

    // 1b. Program (relative path, Minimized, 128px PNG icon)
    let portable = by_name["Portable Tool"];
    assert_eq!(portable.collection_id, 3);
    assert_eq!(
        portable.target,
        Target::Program {
            path: r".\Tools\helper.exe".into(),
            arguments: "--quiet".into(),
            working_dir: r".\Tools".into(),
            elevated: false,
            show: ShowMode::Minimized,
        }
    );
    assert!(has_icon.contains(&portable.id));
    assert_eq!(
        png_dimensions(&store.icon_bytes(portable.id).unwrap()),
        (128, 128)
    );

    // 2. File (32px PNG icon)
    let manual = by_name["使用手册"];
    assert_eq!(
        manual.target,
        Target::File {
            path: r"C:\Docs\手册.pdf".into(),
        }
    );
    assert_eq!(
        png_dimensions(&store.icon_bytes(manual.id).unwrap()),
        (32, 32)
    );

    // 3. Folder (root-relative path, 16px PNG icon)
    let folder = by_name["Raptim 源码"];
    assert_eq!(
        folder.target,
        Target::Folder {
            path: r"\Projects\Raptim".into(),
        }
    );
    assert_eq!(
        png_dimensions(&store.icon_bytes(folder.id).unwrap()),
        (16, 16)
    );

    // 4. Url (case-sensitive path/query, 16px PNG icon)
    let url = by_name["Raptim Docs"];
    assert_eq!(
        url.target,
        Target::Url {
            url: "https://example.com/Raptim/Docs?Ver=0.2.3#Compat".into(),
        }
    );
    assert_eq!(png_dimensions(&store.icon_bytes(url.id).unwrap()), (16, 16));

    // 5. Shortcut (Minimized, 32px PNG icon)
    let shortcut = by_name["Editor Link"];
    assert_eq!(
        shortcut.target,
        Target::Shortcut {
            path: r"C:\Links\editor.lnk".into(),
            show: ShowMode::Minimized,
        }
    );
    assert_eq!(
        png_dimensions(&store.icon_bytes(shortcut.id).unwrap()),
        (32, 32)
    );

    // 6. App (AUMID, 16px PNG icon)
    let app = by_name["Windows Terminal"];
    assert_eq!(
        app.target,
        Target::App {
            aumid: "Microsoft.WindowsTerminal_8wekyb3d8bbwe!App".into(),
        }
    );
    assert_eq!(png_dimensions(&store.icon_bytes(app.id).unwrap()), (16, 16));

    // 7. SystemAction (several variants, empty default icons + custom icon override)
    let show_desktop = by_name["显示桌面"];
    assert_eq!(
        show_desktop.target,
        Target::SystemAction {
            action: SystemAction::ShowDesktop,
        }
    );
    assert!(!has_icon.contains(&show_desktop.id));
    assert!(store.icon_bytes(show_desktop.id).unwrap().is_empty());

    assert_eq!(
        by_name["锁定屏幕"].target,
        Target::SystemAction {
            action: SystemAction::LockScreen,
        }
    );
    assert_eq!(
        by_name["注册表编辑器"].target,
        Target::SystemAction {
            action: SystemAction::RegistryEditor,
        }
    );
    let taskmgr = by_name["任务管理器"];
    assert_eq!(
        taskmgr.target,
        Target::SystemAction {
            action: SystemAction::TaskManager,
        }
    );
    assert_eq!(
        png_dimensions(&store.icon_bytes(taskmgr.id).unwrap()),
        (16, 16)
    );

    // 8. Keystroke (empty icon + custom 16px PNG icon)
    let keystroke_empty = by_name["快捷截图"];
    assert_eq!(
        keystroke_empty.target,
        Target::Keystroke {
            keys: "Ctrl+Shift+S".into(),
        }
    );
    assert!(store.icon_bytes(keystroke_empty.id).unwrap().is_empty());

    let keystroke_icon = by_name["剪贴板快捷键"];
    assert_eq!(
        keystroke_icon.target,
        Target::Keystroke {
            keys: "Win+V".into(),
        }
    );
    assert_eq!(
        png_dimensions(&store.icon_bytes(keystroke_icon.id).unwrap()),
        (16, 16)
    );

    // LinkedFolder mirrored entries in subcategory 6
    let mirror_dir = by_name["Mirror Subdir"];
    assert_eq!(mirror_dir.collection_id, 6);
    assert_eq!(
        mirror_dir.target,
        Target::Folder {
            path: r"C:\Linked\Mirror\Subdir".into(),
        }
    );
    assert!(store.icon_bytes(mirror_dir.id).unwrap().is_empty());

    let mirror_file = by_name["Mirror Note"];
    assert_eq!(mirror_file.collection_id, 6);
    assert_eq!(
        mirror_file.target,
        Target::File {
            path: r"C:\Linked\Mirror\note.txt".into(),
        }
    );
    assert_eq!(
        png_dimensions(&store.icon_bytes(mirror_file.id).unwrap()),
        (16, 16)
    );

    // Double check all 8 Target::kind_index values (0..=7) are covered.
    let kinds: HashSet<i32> = entries.iter().map(|e| e.target.kind_index()).collect();
    assert_eq!(kinds, (0..=7).collect());
}

#[test]
fn v023_fixture_files_are_compact_clean_and_authentic() {
    let dir = fixtures_dir();
    for entry in std::fs::read_dir(&dir).unwrap() {
        let name = entry.unwrap().file_name().to_string_lossy().into_owned();
        assert!(
            !name.ends_with("-wal") && !name.ends_with("-shm") && !name.ends_with("-journal"),
            "SQLite sidecar file must not be committed: {name}"
        );
    }

    for db_name in ["v023_library.db", "v023_snapshot.db"] {
        let path = dir.join(db_name);
        let size = std::fs::metadata(&path).unwrap().len();
        assert!(
            size > 0 && size < 60 * 1024,
            "{db_name} must be compact (< 60 KiB), got {size} bytes"
        );
        let conn = Connection::open_with_flags(&path, OpenFlags::SQLITE_OPEN_READ_ONLY).unwrap();
        let user_version: u32 = conn
            .pragma_query_value(None, "user_version", |r| r.get(0))
            .unwrap();
        assert_eq!(user_version, 2, "{db_name} user_version");
        let journal_mode: String = conn
            .pragma_query_value(None, "journal_mode", |r| r.get(0))
            .unwrap();
        assert_eq!(
            journal_mode.to_ascii_lowercase(),
            "delete",
            "{db_name} must be checkpointed single-file journal_mode=DELETE"
        );
        let integrity: String = conn
            .query_row("PRAGMA integrity_check", [], |r| r.get(0))
            .unwrap();
        assert_eq!(integrity, "ok", "{db_name} integrity_check");

        // Verify the plain non-unique `entries_collection(collection_id, dup_key)` index invariant.
        let mut stmt = conn.prepare("PRAGMA index_list('entries')").unwrap();
        let indexes: Vec<(String, i64)> = stmt
            .query_map([], |r| Ok((r.get(1)?, r.get(2)?)))
            .unwrap()
            .collect::<rusqlite::Result<_>>()
            .unwrap();
        assert!(
            indexes
                .iter()
                .any(|(name, unique)| name == "entries_collection" && *unique == 0),
            "{db_name} must keep entries_collection as a non-unique index: {indexes:?}"
        );
    }

    // Confirm `v023_library.db` carries a genuine pre-existing duplicate `(collection_id, dup_key)`.
    let lib_conn = Connection::open_with_flags(
        dir.join("v023_library.db"),
        OpenFlags::SQLITE_OPEN_READ_ONLY,
    )
    .unwrap();
    let dup_groups: Vec<(i64, String, i64)> = lib_conn
        .prepare(
            "SELECT collection_id, dup_key, count(*) \
             FROM entries GROUP BY collection_id, dup_key HAVING count(*) > 1",
        )
        .unwrap()
        .query_map([], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)))
        .unwrap()
        .collect::<rusqlite::Result<_>>()
        .unwrap();
    assert_eq!(
        dup_groups,
        vec![(2, r"1|c:\docs\legacy-dup.txt".to_string(), 2)]
    );
}

#[test]
fn v023_library_db_opens_preserving_all_data_icons_state_and_historical_duplicate() {
    let (_dir, db_path) = copy_fixture_to_temp("v023_library.db");
    let mut store = Store::open(&db_path).expect("v0.2.3 library with historical dup must open");

    let initial = store.take_initial_state().unwrap();
    assert_eq!(initial.collections.len(), 6);
    assert_eq!(
        initial
            .collections
            .iter()
            .filter(|c| c.parent_id.is_none())
            .count(),
        2
    );
    assert_eq!(
        initial
            .collections
            .iter()
            .filter(|c| c.parent_id.is_some())
            .count(),
        4
    );
    assert_eq!(initial.entries.len(), 17);

    assert_all_eight_target_kinds_and_icons(&store, &initial.entries, &initial.has_icon);
    assert_rich_settings_core(
        &initial.settings,
        Some(Settings::SUMMON_POSITION_CURSOR_SCREEN),
    );
    assert_eq!(
        initial.settings.effective_summon_position(),
        Settings::SUMMON_POSITION_CURSOR_SCREEN
    );

    // Historical duplicate pair `{14, 17}` survives intact in category 2.
    let dup_rows: Vec<&Entry> = initial
        .entries
        .iter()
        .filter(|e| {
            e.collection_id == 2
                && e.target
                    == Target::File {
                        path: r"C:\Docs\legacy-dup.txt".into(),
                    }
        })
        .collect();
    assert_eq!(dup_rows.len(), 2);
    assert_eq!(dup_rows[0].name, "历史重复项 A");
    assert_eq!(dup_rows[1].name, "历史重复项 B");

    // Local WindowState (edge, always_on_top, collapsed, monitor) survives intact.
    assert_eq!(
        store.window_state().unwrap(),
        WindowState {
            always_on_top: true,
            x: 1480,
            y: 160,
            width: 440.0,
            height: 620.0,
            monitor: r"\\.\DISPLAY2".into(),
            edge: Some(1),
            group: 1,
            category: 2,
            collapsed: HashSet::from([3, 5]),
        }
    );

    // LinkedFolder mirror remains read-only for manual edits.
    assert!(
        store
            .save_entry(&Entry {
                icon: Vec::new(),
                id: 0,
                collection_id: 6,
                name: "Blocked Manual".into(),
                aliases: String::new(),
                notes: String::new(),
                target: Target::Url {
                    url: "https://blocked.example.com".into(),
                },
                position: 0,
            })
            .is_err()
    );

    // NEW duplicates must still be blocked across all write paths.
    let new_dup_file = Entry {
        icon: Vec::new(),
        id: 0,
        collection_id: 2,
        name: "Blocked Third Copy".into(),
        aliases: String::new(),
        notes: String::new(),
        target: Target::File {
            path: "c:/docs/LEGACY-DUP.TXT".into(),
        },
        position: 0,
    };
    assert!(matches!(
        store.save_entry(&new_dup_file),
        Err(Error::Invalid(_))
    ));
    assert_eq!(store.add_entries(&[new_dup_file]).unwrap(), (0, 1));

    let dup_keystroke = Entry {
        icon: Vec::new(),
        id: 0,
        collection_id: 5,
        name: "Dup Keystroke".into(),
        aliases: String::new(),
        notes: String::new(),
        target: Target::Keystroke {
            keys: "shift + ctrl + s".into(),
        },
        position: 0,
    };
    assert!(matches!(
        store.save_entry(&dup_keystroke),
        Err(Error::Invalid(_))
    ));

    // Confirm `user_version == 2` and non-unique index persist after opening & probing.
    drop(store);
    let conn = Connection::open(&db_path).unwrap();
    let version: u32 = conn
        .pragma_query_value(None, "user_version", |r| r.get(0))
        .unwrap();
    assert_eq!(version, 2);
}

#[test]
fn prepared_restore_from_v023_sqlite_snapshot_and_deduplicated_library() {
    let dest_dir = tempfile::tempdir().unwrap();
    let dest_db = dest_dir.path().join("raptim.db");
    let mut dest = Store::open(&dest_db).unwrap();
    let host_state = WindowState {
        always_on_top: false,
        x: 100,
        y: 120,
        width: 396.0,
        height: 540.0,
        monitor: r"\\.\DISPLAY1".into(),
        edge: Some(0),
        group: 1,
        category: 2,
        collapsed: HashSet::new(),
    };
    dest.save_window_state(&host_state).unwrap();

    // 1) Pre-existing duplicate in `v023_library.db` is rejected by `PreparedRestore::open`
    //    (matching v0.2.3's `legacy_duplicates_open_but_cannot_be_added_or_restored` contract).
    assert!(matches!(
        PreparedRestore::open(&fixtures_dir().join("v023_library.db"), dest_dir.path()),
        Err(Error::Invalid(_))
    ));

    // 2) Removing the single historical duplicate row from a tempdir copy of `v023_library.db`
    //    allows `PreparedRestore::open` + `apply` to succeed cleanly.
    let (_lib_dir, lib_copy) = copy_fixture_to_temp("v023_library.db");
    {
        let mut lib_store = Store::open(&lib_copy).unwrap();
        let dup_b_id = lib_store
            .entries()
            .unwrap()
            .into_iter()
            .find(|e| e.name == "历史重复项 B")
            .unwrap()
            .id;
        lib_store.delete_entry(dup_b_id).unwrap();
    }
    let prepared_lib = PreparedRestore::open(&lib_copy, dest_dir.path()).unwrap();
    assert_eq!(prepared_lib.counts(), (6, 16));
    prepared_lib.apply(&mut dest).unwrap();
    assert_eq!(dest.entries().unwrap().len(), 16);
    assert_eq!(dest.window_state().unwrap(), host_state);

    // 3) Directly restoring the untouched read-only `v023_snapshot.db` fixture succeeds and
    //    preserves destination host-local `WindowState`.
    let dest2_dir = tempfile::tempdir().unwrap();
    let mut dest2 = Store::open(&dest2_dir.path().join("raptim.db")).unwrap();
    dest2.save_window_state(&host_state).unwrap();

    let snapshot = fixtures_dir().join("v023_snapshot.db");
    let prepared = PreparedRestore::open(&snapshot, dest2_dir.path()).unwrap();
    assert_eq!(prepared.counts(), (6, 16));
    assert_rich_settings_core(
        prepared.settings(),
        Some(Settings::SUMMON_POSITION_CURSOR_SCREEN),
    );
    prepared.apply(&mut dest2).unwrap();

    let restored = dest2.take_initial_state().unwrap();
    assert_eq!(restored.collections.len(), 6);
    assert_eq!(restored.entries.len(), 16);
    assert_all_eight_target_kinds_and_icons(&dest2, &restored.entries, &restored.has_icon);
    assert_rich_settings_core(
        &restored.settings,
        Some(Settings::SUMMON_POSITION_CURSOR_SCREEN),
    );
    assert_eq!(dest2.window_state().unwrap(), host_state);
}

#[test]
fn prepared_restore_from_v023_json_export_and_legacy_field_folding() {
    let json_path = fixtures_dir().join("v023_export.json");
    let raw_text = std::fs::read_to_string(&json_path).unwrap();
    let raw_value: serde_json::Value = serde_json::from_str(&raw_text).unwrap();

    // Confirm the fixture carries authentic v2 JSON + Base64 icons + legacy compatibility keys.
    assert_eq!(raw_value["format_version"], 2);
    assert_eq!(raw_value["settings"]["edge_hide"], false);
    assert_eq!(raw_value["settings"]["hot_corner_enabled"], true);
    assert_eq!(raw_value["settings"]["hot_corners"], 9);
    assert_eq!(raw_value["settings"]["hot_corner_delay_ms"], 160);
    assert_eq!(raw_value["settings"]["summon_at_cursor"], true);
    assert!(raw_value["settings"]["summon_position"].is_null());
    assert!(
        raw_value["entries"]
            .as_array()
            .unwrap()
            .iter()
            .any(|e| e["icon"].as_str().is_some_and(|s| !s.is_empty()))
    );

    let dest_dir = tempfile::tempdir().unwrap();
    let dest_db = dest_dir.path().join("raptim.db");
    let mut dest = Store::open(&dest_db).unwrap();

    let prepared = PreparedRestore::open(&json_path, dest_dir.path()).unwrap();
    assert_eq!(prepared.counts(), (6, 16));
    // Legacy `hot_corner_enabled = true` must fold into `edge_hide = true`.
    assert!(prepared.settings().edge_hide);
    assert!(!prepared.settings().legacy_corner_enabled);
    assert!(prepared.settings().summon_at_cursor);
    assert_eq!(prepared.settings().summon_position, None);
    assert_eq!(
        prepared.settings().effective_summon_position(),
        Settings::SUMMON_POSITION_AT_CURSOR
    );

    prepared.apply(&mut dest).unwrap();
    drop(dest);

    // Reopen from disk to verify folded settings and Base64 icons persisted cleanly.
    let mut reopened = Store::open(&dest_db).unwrap();
    let state = reopened.take_initial_state().unwrap();
    assert_eq!(state.collections.len(), 6);
    assert_eq!(state.entries.len(), 16);
    assert_all_eight_target_kinds_and_icons(&reopened, &state.entries, &state.has_icon);
    assert_rich_settings_core(&state.settings, None);
    assert!(state.settings.summon_at_cursor);
    assert_eq!(
        state.settings.effective_summon_position(),
        Settings::SUMMON_POSITION_AT_CURSOR
    );

    // Persisted SQLite settings JSON must never re-emit legacy `hot_corner_*` keys.
    drop(reopened);
    let conn = Connection::open(&dest_db).unwrap();
    let persisted_settings_json: String = conn
        .query_row("SELECT payload FROM settings WHERE id=1", [], |r| r.get(0))
        .unwrap();
    assert!(!persisted_settings_json.contains("hot_corner"));
    let _: v023_schema::V023Settings = serde_json::from_str(&persisted_settings_json)
        .expect("persisted settings JSON must satisfy frozen v0.2.3 deny_unknown_fields schema");
}

#[test]
fn serialization_roundtrip_emits_no_unknown_fields_for_v023_strict_parsers() {
    let (_dir, db_path) = copy_fixture_to_temp("v023_snapshot.db");
    let mut store = Store::open(&db_path).unwrap();

    // 1) Rich Export -> JSON -> frozen v0.2.3 strict schema (deny_unknown_fields).
    let export = store.export().unwrap();
    assert_eq!(export.format_version, 2);
    let export_json = serde_json::to_string(&export).unwrap();
    assert!(!export_json.contains("hot_corner"));
    let parsed_export: v023_schema::V023Export = serde_json::from_str(&export_json)
        .expect("Export serialization must stay 100% compatible with v0.2.3 deny_unknown_fields");
    assert_eq!(parsed_export.format_version, 2);
    assert_eq!(parsed_export.collections.len(), 6);
    assert_eq!(parsed_export.entries.len(), 16);
    assert_eq!(parsed_export.settings.ui_scale_percent, 135);
    assert_eq!(parsed_export.settings.linked_folders.len(), 1);

    // 2) WindowState (non-empty and empty collapsed) -> frozen v0.2.3 strict schema.
    let populated_state = store.window_state().unwrap();
    let populated_state_json = serde_json::to_string(&populated_state).unwrap();
    let parsed_ws: v023_schema::V023WindowState = serde_json::from_str(&populated_state_json)
        .expect("populated WindowState must satisfy frozen v0.2.3 deny_unknown_fields");
    assert_eq!(parsed_ws.collapsed, HashSet::from([3, 5]));

    let default_state_json = serde_json::to_string(&WindowState::default()).unwrap();
    assert!(
        !default_state_json.contains("collapsed"),
        "empty collapsed set must be omitted (skip_serializing_if)"
    );
    let _: v023_schema::V023WindowState = serde_json::from_str(&default_state_json).unwrap();

    // 3) Default Settings omits `linked_folders` when empty and parses strictly.
    let default_settings_json = serde_json::to_string(&Settings::default()).unwrap();
    assert!(
        !default_settings_json.contains("linked_folders"),
        "empty linked_folders must be omitted (skip_serializing_if)"
    );
    assert!(!default_settings_json.contains("hot_corner"));
    let _: v023_schema::V023Settings = serde_json::from_str(&default_settings_json).unwrap();

    // 4) Every single SystemAction (all 42) serializes to a valid v0.2.3 Target payload.
    assert_eq!(SystemAction::ALL.len(), 42);
    for &action in SystemAction::ALL {
        let target = Target::SystemAction { action };
        let json = serde_json::to_string(&target).unwrap();
        let _: v023_schema::V023Target = serde_json::from_str(&json)
            .unwrap_or_else(|e| panic!("SystemAction::{action:?} broke v0.2.3 wire schema: {e}"));
    }

    // 5) Re-saving through Store writes SQLite payloads that also satisfy v0.2.3 strict parsers.
    let mut settings = store.settings().unwrap();
    settings.edge_reveal_delay_ms = 300;
    store.save_settings(&settings).unwrap();
    store.save_window_state(&populated_state).unwrap();
    drop(store);

    let conn = Connection::open(&db_path).unwrap();
    let mut stmt = conn.prepare("SELECT payload FROM entries").unwrap();
    let entry_payloads: Vec<String> = stmt
        .query_map([], |r| r.get(0))
        .unwrap()
        .collect::<rusqlite::Result<_>>()
        .unwrap();
    assert_eq!(entry_payloads.len(), 16);
    for payload in &entry_payloads {
        let _: v023_schema::V023Entry = serde_json::from_str(payload)
            .expect("SQLite entries.payload must satisfy v0.2.3 deny_unknown_fields");
    }
    let settings_payload: String = conn
        .query_row("SELECT payload FROM settings WHERE id=1", [], |r| r.get(0))
        .unwrap();
    let _: v023_schema::V023Settings = serde_json::from_str(&settings_payload).unwrap();
    let local_payload: String = conn
        .query_row("SELECT payload FROM local_state WHERE id=1", [], |r| {
            r.get(0)
        })
        .unwrap();
    let _: v023_schema::V023WindowState = serde_json::from_str(&local_payload).unwrap();

    // 6) Current parsers continue to enforce `#[serde(deny_unknown_fields)]`.
    assert!(serde_json::from_str::<Settings>(r#"{"future_unknown_flag":true}"#).is_err());
    assert!(serde_json::from_str::<WindowState>(r#"{"future_unknown_field":1}"#).is_err());
    assert!(
        serde_json::from_str::<Collection>(
            r#"{"id":1,"parent_id":null,"name":"A","position":0,"extra":1}"#
        )
        .is_err()
    );
    assert!(serde_json::from_str::<Target>(r#"{"kind":"file","path":"C:\\a","extra":1}"#).is_err());
    assert!(
        serde_json::from_str::<Export>(
            r#"{"format_version":2,"collections":[],"entries":[],"settings":{},"extra":1}"#
        )
        .is_err()
    );
}

#[test]
fn storage_rejects_incompatible_versions_without_modifying_files() {
    // Unknown SQLite user_version must fail cleanly and leave bytes untouched.
    let (_dir, db_path) = copy_fixture_to_temp("v023_snapshot.db");
    {
        let conn = Connection::open(&db_path).unwrap();
        conn.pragma_update(None, "user_version", 99u32).unwrap();
    }
    let bytes_before = std::fs::read(&db_path).unwrap();
    assert!(matches!(Store::open(&db_path), Err(Error::Invalid(_))));
    assert!(matches!(
        PreparedRestore::open(&db_path, db_path.parent().unwrap()),
        Err(Error::Invalid(_))
    ));
    assert_eq!(std::fs::read(&db_path).unwrap(), bytes_before);

    // Unsupported JSON format_version (1 or 3) must fail cleanly.
    let tmp = tempfile::tempdir().unwrap();
    let mut value: serde_json::Value = serde_json::from_str(
        &std::fs::read_to_string(fixtures_dir().join("v023_export.json")).unwrap(),
    )
    .unwrap();
    for bad_version in [1u64, 3u64] {
        value["format_version"] = serde_json::Value::from(bad_version);
        let bad_path = tmp.path().join(format!("export_v{bad_version}.json"));
        std::fs::write(&bad_path, serde_json::to_vec(&value).unwrap()).unwrap();
        assert!(
            matches!(
                PreparedRestore::open(&bad_path, tmp.path()),
                Err(Error::Invalid(_))
            ),
            "format_version={bad_version} must be rejected"
        );
    }
}

#[test]
fn os_contracts_paths_roundtrip_autostart_instance_and_redaction() {
    // 1) Path normalization & relative / root-relative conversion round-trip.
    assert_eq!(
        paths::normal_path(Path::new(r"\\?\C:\Portable\Raptim")),
        Path::new(r"C:\Portable\Raptim")
    );
    assert_eq!(
        paths::normal_path(Path::new(r"\\?\UNC\server\share\Raptim")),
        Path::new(r"\\server\share\Raptim")
    );
    assert!(paths::is_clean_drive_absolute(r"C:\Apps\tool.exe"));
    assert!(!paths::is_clean_drive_absolute(r".\Tools\tool.exe"));
    assert!(!paths::is_clean_drive_absolute(r"\Program Files\tool.exe"));

    let cases = [
        (r"C:\Portable\Raptim", r"C:\Portable\Raptim", r".\"),
        (
            r"\\?\C:\Portable\Raptim",
            r"C:\Portable\Raptim\Tools\app.exe",
            r".\Tools\app.exe",
        ),
        (
            r"C:\Portable\Raptim",
            r"C:\Portable\Tools\app.exe",
            r"..\Tools\app.exe",
        ),
        (
            r"C:\Portable\Apps\Raptim",
            r"C:\Portable\Tools\app.exe",
            r"..\..\Tools\app.exe",
        ),
        (
            r"C:\Users\alice\Desktop\Raptim",
            r"C:\Program Files\App\app.exe",
            r"\Program Files\App\app.exe",
        ),
        (
            r"\\server\share\a\b\c",
            r"\\server\share\d\e.exe",
            r"\d\e.exe",
        ),
        (r"C:\a\b", r"C:\", r"\"),
    ];
    for (base_str, abs_target, expected_rel) in cases {
        let base = Path::new(base_str);
        let rel = paths::convert(abs_target, base, true).unwrap();
        assert_eq!(rel, expected_rel, "{base_str} -> {abs_target}");
        assert_eq!(paths::absolute(&rel, base), Path::new(abs_target));
        assert_eq!(paths::convert(&rel, base, false).unwrap(), abs_target);
    }
    assert_eq!(
        paths::convert("", Path::new(r"C:\Portable\Raptim"), true).unwrap(),
        ""
    );
    assert!(paths::convert(r"D:\Other\app.exe", Path::new(r"C:\Portable\Raptim"), true).is_err());

    // Target-level conversion round-trip across all 8 Target variants.
    let base = Path::new(r"C:\Portable\Raptim");
    let path_targets = [
        Target::Program {
            path: r"C:\Portable\Raptim\Tools\app.exe".into(),
            arguments: "--flag".into(),
            working_dir: r"C:\Portable\Raptim\Tools".into(),
            elevated: true,
            show: ShowMode::Maximized,
        },
        Target::File {
            path: r"C:\Program Files\Docs\manual.pdf".into(),
        },
        Target::Folder {
            path: r"C:\Portable\Projects".into(),
        },
        Target::Shortcut {
            path: r"C:\Portable\Raptim\Links\tool.lnk".into(),
            show: ShowMode::Minimized,
        },
    ];
    for original in &path_targets {
        let relative = paths::convert_target(original, base, true).unwrap();
        relative.validate().unwrap();
        assert_eq!(paths::resolve_for_shell(&relative, base), *original);
        assert_eq!(
            paths::convert_target(&relative, base, false).unwrap(),
            *original
        );
    }
    for pathless in [
        Target::Url {
            url: "https://example.com/Path".into(),
        },
        Target::App {
            aumid: "Microsoft.WindowsTerminal_8wekyb3d8bbwe!App".into(),
        },
        Target::SystemAction {
            action: SystemAction::ShowDesktop,
        },
        Target::Keystroke {
            keys: "Ctrl+Shift+S".into(),
        },
    ] {
        assert!(paths::convert_target(&pathless, base, true).is_err());
        assert_eq!(paths::resolve_for_shell(&pathless, base), pathless);
    }

    let mut protected = Settings {
        protected_apps: vec![r".\Games\demo.exe".into(), r"\Program Files\app.exe".into()],
        ..Settings::default()
    };
    paths::resolve_protected_apps(&mut protected, base);
    assert_eq!(
        protected.protected_apps,
        vec![
            r"C:\Portable\Raptim\Games\demo.exe".to_string(),
            r"C:\Program Files\app.exe".to_string(),
        ]
    );

    // 2) Autostart OS contract:
    //    `autostart_command` in `src/platform/autostart.rs` is module-private; the documented
    //    Windows Run registry contract is:
    //      HKCU\Software\Microsoft\Windows\CurrentVersion\Run\Raptim =
    //      "<exe>" --data-dir "<normal_path(data_dir)>" --silent
    //    with Task Manager approval tracked under `Explorer\StartupApproved\Run\Raptim`.
    //    When autostart is disabled, `autostart_mismatch` must return `None` without mutating
    //    the registry.
    let tmp_a = tempfile::tempdir().unwrap();
    let tmp_b = tempfile::tempdir().unwrap();
    assert_eq!(autostart_mismatch(tmp_a.path(), false), None);

    // 3) Single-instance OS mutex contract (`Local\Raptim-<hash>` per case-folded data_dir).
    let inst_a = Instance::acquire(tmp_a.path())
        .expect("acquire first instance")
        .expect("first instance must own the lock");
    let upper_a = PathBuf::from(tmp_a.path().to_string_lossy().to_uppercase());
    assert!(
        Instance::acquire(&upper_a)
            .expect("second acquire on same data dir")
            .is_none(),
        "same data dir (case-insensitive) must be blocked by single-instance mutex"
    );
    let inst_b = Instance::acquire(tmp_b.path())
        .expect("acquire distinct data dir")
        .expect("distinct data dir must acquire independently");
    drop(inst_b);
    drop(inst_a);
    let reacquired = Instance::acquire(tmp_a.path()).expect("reacquire after drop");
    assert!(reacquired.is_some(), "dropping Instance must release mutex");

    // 4) Diagnostics redaction contract: USERPROFILE is redacted while filenames survive.
    if let Ok(home) = std::env::var("USERPROFILE")
        && !home.is_empty()
    {
        let sample = format!(
            r"failed opening {}\Apps\tool.exe and {}\cfg.db",
            home,
            home.to_ascii_lowercase()
        );
        let redacted = diagnostics::redact(&sample);
        assert!(
            !redacted
                .to_ascii_lowercase()
                .contains(&home.to_ascii_lowercase()),
            "USERPROFILE must be redacted: {redacted}"
        );
        assert!(redacted.contains("tool.exe"));
        assert!(redacted.contains("cfg.db"));
    }
}
