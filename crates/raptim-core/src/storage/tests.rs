use super::*;

fn entry() -> Entry {
    Entry {
        icon: Vec::new(),
        id: 0,
        collection_id: 2,
        name: "示例".into(),
        aliases: "example".into(),
        notes: String::new(),
        target: Target::Url {
            url: "https://example.com".into(),
        },
        position: 0,
    }
}

#[test]
fn system_action_only_persists_user_selected_icon_bytes() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("raptim.db");
    let mut store = Store::open(&path).unwrap();
    let mut item = Entry {
        target: Target::SystemAction {
            action: SystemAction::ShowDesktop,
        },
        ..entry()
    };
    item.id = store.save_entry(&item).unwrap();
    assert!(store.icon_bytes(item.id).unwrap().is_empty());
    item.icon = crate::icons::encode(crate::icons::RgbaBuffer::new(2, 2)).unwrap();
    store.save_entry(&item).unwrap();
    drop(store);
    let mut store = Store::open(&path).unwrap();
    assert_eq!(store.icon_bytes(item.id).unwrap(), item.icon);
    item.icon.clear();
    store.save_entry(&item).unwrap();
    assert!(store.icon_bytes(item.id).unwrap().is_empty());
}

#[test]
fn undo_retains_only_last_committed_removal_for_this_connection() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("raptim.db");
    let mut store = Store::open(&path).unwrap();
    let second = Entry {
        target: Target::Url {
            url: "https://other.example.com".into(),
        },
        ..entry()
    };
    let (ids, _) = store.add_entries_with_ids(&[entry(), second]).unwrap();
    store.remove_with_undo(&[ids[0]]).unwrap();
    store.remove_with_undo(&[ids[1]]).unwrap();
    assert!(store.remove_with_undo(&[ids[0]]).is_err());
    store.undo_removal().unwrap();
    let restored = store.entries().unwrap();
    assert_eq!(restored.len(), 1);
    assert_eq!(restored[0].id, ids[1]);
    store.remove_with_undo(&[ids[1]]).unwrap();
    drop(store);
    let mut reopened = Store::open(&path).unwrap();
    assert!(reopened.undo_removal().is_err());
    assert!(reopened.entries().unwrap().is_empty());
}

#[test]
fn undo_removal_is_atomic_and_never_overwrites_reused_ids_or_targets() {
    let dir = tempfile::tempdir().unwrap();
    let mut store = Store::open(&dir.path().join("raptim.db")).unwrap();
    let mut first = entry();
    first.icon = vec![3, 4];
    let second = Entry {
        target: Target::Url {
            url: "https://second.example.com".into(),
        },
        ..entry()
    };
    let (ids, _) = store
        .add_entries_with_ids(&[first.clone(), second.clone()])
        .unwrap();
    let original = store.entries().unwrap();
    assert!(store.remove_with_undo(&[ids[0], ids[0]]).is_err());
    assert_eq!(store.entries().unwrap(), original);
    store.remove_with_undo(&ids).unwrap();
    store.undo_removal().unwrap();
    assert_eq!(store.entries().unwrap(), original);
    store.remove_with_undo(&ids).unwrap();
    let replacement = store.save_entry(&second).unwrap();
    assert!(store.undo_removal().is_err());
    assert_eq!(store.entries().unwrap().len(), 1);
    store.delete_entry(replacement).unwrap();
    first.target = Target::Url {
        url: "https://other.example.com".into(),
    };
    store.save_entry(&first).unwrap();
    store.undo_removal().unwrap();
    assert_eq!(store.entries().unwrap().len(), 3);
}
#[test]
fn sqlite_backup_roundtrips_large_live_wal_and_preserves_host_state() {
    use crate::platform::dialogs::write_backup_atomic;
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("raptim.db");
    let backup = dir.path().join("snapshot.db");
    let mut store = Store::open(&path).unwrap();
    store
        .conn
        .pragma_update(None, "wal_autocheckpoint", 0)
        .unwrap();
    write_backup_atomic(&backup, &path).unwrap();
    for i in 1..=129 {
        store
            .save_entry(&Entry {
                icon: vec![i; 256 * 1024],
                target: Target::Url {
                    url: format!("https://example.com/{i}"),
                },
                ..entry()
            })
            .unwrap();
    }
    assert!(dir.path().join("raptim.db-wal").metadata().unwrap().len() > 32 << 20);
    assert!(write_backup_atomic(&path, &path).is_err());
    write_backup_atomic(&backup, &path).unwrap();
    assert!(backup.metadata().unwrap().len() > 32 << 20);
    assert!(!dir.path().join("snapshot.db-wal").exists());
    let restore = PreparedRestore::open(&backup, dir.path()).unwrap();
    assert_eq!(restore.counts(), (2, 129));
    let mut destination = Store::open(&dir.path().join("destination.db")).unwrap();
    destination
        .save_window_state(&crate::session::WindowState {
            always_on_top: true,
            width: 500.0,
            height: 500.0,
            ..Default::default()
        })
        .unwrap();
    restore.apply(&mut destination).unwrap();
    assert!(destination.window_state().unwrap().always_on_top);
    for i in 1..=129 {
        assert_eq!(
            destination.icon_bytes(i.into()).unwrap(),
            vec![i; 256 * 1024]
        );
    }
}

#[test]
fn sqlite_restore_pins_preview_and_rolls_back_failed_replacement() {
    let dir = tempfile::tempdir().unwrap();
    let source = dir.path().join("source.db");
    let mut writer = Store::open(&source).unwrap();
    let id = writer
        .save_entry(&Entry {
            icon: vec![1, 2],
            ..entry()
        })
        .unwrap();
    let prepared = PreparedRestore::open(&source, dir.path()).unwrap();
    writer.save_icon(id, &[3]).unwrap();
    let mut dest = Store::open(&dir.path().join("destination.db")).unwrap();
    dest.save_entry(&Entry {
        name: "Original".into(),
        ..entry()
    })
    .unwrap();
    dest.conn.execute_batch("CREATE TEMP TRIGGER stop_restore BEFORE UPDATE ON settings BEGIN SELECT RAISE(ABORT,'interrupted'); END").unwrap();
    assert!(prepared.apply(&mut dest).is_err());
    assert_eq!(dest.entries().unwrap()[0].name, "Original");
    dest.conn
        .execute_batch("DROP TRIGGER stop_restore")
        .unwrap();
    prepared.apply(&mut dest).unwrap();
    assert_eq!(dest.icon_bytes(id).unwrap(), [1, 2]);
}

#[test]
fn backup_rejects_destination_path_clashes_and_preserves_existing_file_on_error() {
    let dir = tempfile::tempdir().unwrap();
    let other = tempfile::tempdir().unwrap();
    let source = dir.path().join("source.db");
    let backup = dir.path().join("snapshot.db");
    let mut store = Store::open(&source).unwrap();
    for path in [
        r".\app.exe".into(),
        crate::paths::normal_path(other.path())
            .join("app.exe")
            .to_string_lossy()
            .into_owned(),
    ] {
        store
            .save_entry(&Entry {
                target: Target::File { path },
                ..entry()
            })
            .unwrap();
    }
    crate::platform::dialogs::write_backup_atomic(&backup, &source).unwrap();
    assert!(PreparedRestore::open(&backup, other.path()).is_err());
    let original = std::fs::read(&backup).unwrap();
    store.conn.pragma_update(None, "user_version", 99).unwrap();
    assert!(crate::platform::dialogs::write_backup_atomic(&backup, &source).is_err());
    assert_eq!(std::fs::read(&backup).unwrap(), original);
    assert!(PreparedRestore::open(&source, dir.path()).is_err());
}

#[test]
fn legacy_json_restore_accepts_v2_and_keeps_its_size_limit() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("legacy.json");
    let mut store = Store::open(&dir.path().join("raptim.db")).unwrap();
    let id = store
        .save_entry(&Entry {
            icon: vec![7, 8],
            ..entry()
        })
        .unwrap();
    std::fs::write(&path, serde_json::to_vec(&store.export().unwrap()).unwrap()).unwrap();
    let prepared = PreparedRestore::open(&path, dir.path()).unwrap();
    store.save_icon(id, &[4]).unwrap();
    prepared.apply(&mut store).unwrap();
    assert_eq!(store.icon_bytes(id).unwrap(), [7, 8]);
    std::fs::File::create(&path)
        .unwrap()
        .set_len((32 << 20) + 1)
        .unwrap();
    assert!(PreparedRestore::open(&path, dir.path()).is_err());
}

#[test]
fn app_links_deduplicate_per_category_and_round_trip_through_v2() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("links.db");
    let mut store = Store::open(&path).unwrap();
    let other = store.save_collection(None, Some(1), "Other").unwrap();
    let app_link = |url: &str, collection_id| Entry {
        target: Target::Url { url: url.into() },
        collection_id,
        ..entry()
    };
    let first = app_link("steam://run/730//+map%20A/", 2);
    let duplicate = app_link("STEAM://run/730//+map%20A/", 2);
    let distinct = app_link("steam://run/730//+map%20a/", 2);
    let elsewhere = app_link(first.target.value(), other);
    let (ids, skipped) = store
        .add_entries_with_ids(&[first.clone(), duplicate.clone(), distinct])
        .unwrap();
    assert_eq!((ids.len(), skipped), (2, 1));
    assert!(store.save_entry(&duplicate).is_err());
    assert_eq!(
        store.add_entries(std::slice::from_ref(&duplicate)).unwrap(),
        (0, 1)
    );
    assert_eq!(store.add_entries(&[first, elsewhere]).unwrap(), (1, 1));
    let before = store.entries().unwrap();
    let invalid = app_link("file:///C:/bad.exe", 2);
    assert!(
        store
            .add_entries(&[app_link("ms-settings:display", 2), invalid])
            .is_err()
    );
    assert_eq!(store.entries().unwrap(), before);
    drop(store);
    let store = Store::open(&path).unwrap();
    assert_eq!(store.entries().unwrap(), before);
    let json = serde_json::to_string(&store.export().unwrap()).unwrap();
    let mut restored = Store::open(&dir.path().join("restore.db")).unwrap();
    restored
        .restore(&serde_json::from_str(&json).unwrap())
        .unwrap();
    assert_eq!(restored.entries().unwrap(), before);
}

#[test]
fn legacy_duplicates_open_but_cannot_be_added_or_restored() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("db");
    let mut store = Store::open(&path).unwrap();
    store.save_entry(&entry()).unwrap();
    store.conn.execute_batch("INSERT INTO entries(collection_id,payload,position,icon,dup_key) SELECT collection_id,payload,position+1,icon,dup_key FROM entries").unwrap();
    drop(store);
    let mut store = Store::open(&path).unwrap();
    assert_eq!(store.take_initial_state().unwrap().entries.len(), 2);
    assert!(store.save_entry(&entry()).is_err());
    assert!(PreparedRestore::open(&path, dir.path()).is_err());
    assert!(store.restore(&store.export().unwrap()).is_err());
}

#[test]
fn concurrent_adds_claim_a_target_once() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("db");
    let mut single = Store::open(&path).unwrap();
    let mut batch = Store::open(&path).unwrap();
    let barrier = std::sync::Barrier::new(2);
    let results = std::thread::scope(|scope| {
        let one = scope.spawn(|| {
            barrier.wait();
            usize::from(single.save_entry(&entry()).is_ok())
        });
        barrier.wait();
        let (added, _) = batch.add_entries(&[entry()]).unwrap();
        one.join().unwrap() + added
    });
    assert_eq!(results, 1);
    assert_eq!(single.entries().unwrap().len(), 1);
}

#[test]
fn category_repair_refreshes_first_snapshot_and_moves_direct_entries() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("db");
    let mut store = Store::open(&path).unwrap();
    store.save_entry(&entry()).unwrap();
    store
        .conn
        .execute_batch("UPDATE entries SET collection_id=1; DELETE FROM collections WHERE id=2")
        .unwrap();
    drop(store);
    let mut store = Store::open(&path).unwrap();
    store.ensure_categories().unwrap();
    let state = store.take_initial_state().unwrap();
    assert_eq!(state.collections, store.collections().unwrap());
    assert!(
        state
            .collections
            .iter()
            .any(|c| c.id == state.entries[0].collection_id && c.parent_id == Some(1))
    );
}

#[test]
fn restored_names_ids_and_resolved_targets_stay_valid() {
    let dir = tempfile::tempdir().unwrap();
    let db = dir.path().join("db");
    let mut store = Store::open(&db).unwrap();
    let mut data = store.export().unwrap();
    data.collections[1].id = i32::MAX.into();
    data.collections[1].name = " Work ".into();
    let original = Entry {
        id: i32::MAX.into(),
        collection_id: i32::MAX.into(),
        target: Target::File {
            path: r".\one".into(),
        },
        ..entry()
    };
    data.entries.push(original.clone());
    store.restore(&data).unwrap();
    assert_eq!(store.take_initial_state().unwrap().entries.len(), 1);
    assert!(store.save_collection(None, Some(1), "work").is_err());
    let dest = store.save_collection(None, Some(1), "Other").unwrap();
    store
        .batch_entries(&[original.id], Some(dest), true)
        .unwrap();
    data.entries.push(Entry {
        id: 1,
        target: Target::File {
            path: dir.path().join("one").to_string_lossy().into(),
        },
        ..original
    });
    assert!(store.restore(&data).is_err());
    drop(store);
    let reopened = Store::open(&db).unwrap();
    assert_eq!(reopened.entries().unwrap().len(), 2);
    assert_eq!(reopened.collections().unwrap().len(), 3);
}

#[test]
fn adding_a_group_reserves_capacity_for_its_default_category() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("db");
    let mut store = Store::open(&path).unwrap();
    store.conn.execute_batch("WITH RECURSIVE n(i) AS (VALUES(3) UNION ALL SELECT i+1 FROM n WHERE i<9999) INSERT INTO collections SELECT i,1,'category-'||i,i FROM n").unwrap();
    assert!(store.save_collection(None, None, "Extra").is_err());
    store.save_collection(None, Some(1), "Last").unwrap();
    assert!(store.save_collection(None, Some(1), "Overflow").is_err());
    drop(store);
    assert_eq!(
        Store::open(&path).unwrap().collections().unwrap().len(),
        MAX_COLLECTIONS
    );
}

#[test]
fn startup_metadata_loads_icons_on_demand() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("raptim.db");
    let mut store = Store::open(&path).unwrap();
    let mut with_icon = entry();
    with_icon.icon = vec![1, 2, 3];
    let id = store.save_entry(&with_icon).unwrap();
    let mut without_icon = entry();
    without_icon.target = Target::File {
        path: r".\Document.txt".into(),
    };
    let plain_id = store.save_entry(&without_icon).unwrap();
    let settings = store.settings().unwrap();
    drop(store);

    let mut store = Store::open(&path).unwrap();
    let initial = store.take_initial_state().unwrap();
    assert_eq!(initial.collections, store.collections().unwrap());
    assert_eq!(initial.settings, settings);
    assert_eq!(initial.has_icon, HashSet::from([id]));
    assert!(initial.entries.iter().all(|entry| entry.icon.is_empty()));
    assert_eq!(store.take_initial().unwrap().entries[0].icon, [1, 2, 3]);
    assert_eq!(store.icon_bytes(id).unwrap(), [1, 2, 3]);
    assert!(store.icon_bytes(plain_id).unwrap().is_empty());
    assert!(store.icon_bytes(i64::MAX).unwrap().is_empty());

    store.save_icon(plain_id, &[4]).unwrap();
    let (entries, has_icon, dirty_icons, all_icons_dirty) = store.entries_meta().unwrap();
    assert_eq!(entries, initial.entries);
    assert_eq!(has_icon, HashSet::from([id, plain_id]));
    assert_eq!(dirty_icons, HashSet::from([plain_id]));
    assert!(!all_icons_dirty);
    assert_eq!(store.take_initial_state().unwrap().has_icon, has_icon);
    assert!(store.entries_meta().unwrap().2.is_empty());

    let export = store.export().unwrap();
    store.restore(&export).unwrap();
    assert!(store.entries_meta().unwrap().3);
    assert!(!store.entries_meta().unwrap().3);
}

#[test]
fn payload_serialization_matches_an_entry_without_identity_and_icon() {
    let mut original = entry();
    original.icon = vec![1, 2, 3];
    original.id = 8;
    original.collection_id = 12;
    original.position = 4;

    let mut expected = original.clone();
    expected.icon.clear();
    expected.id = 0;
    expected.collection_id = 0;
    expected.position = 0;

    assert_eq!(
        Store::payload_of(&original).unwrap(),
        serde_json::to_string(&expected).unwrap()
    );
}

#[test]
fn startup_rejects_an_oversized_icon() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("raptim.db");
    let mut store = Store::open(&path).unwrap();
    let id = store.save_entry(&entry()).unwrap();
    store
        .conn
        .execute("UPDATE entries SET icon=zeroblob(262145) WHERE id=?1", [id])
        .unwrap();
    drop(store);

    assert!(matches!(Store::open(&path), Err(Error::Invalid(_))));
}

#[test]
fn external_data_version_changes_trigger_dup_key_repair_and_icon_validation() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("raptim.db");
    let mut store = Store::open(&path).unwrap();
    let mut with_icon = entry();
    with_icon.icon = vec![1, 2, 3];
    let id = store.save_entry(&with_icon).unwrap();
    let external = Connection::open(&path).unwrap();
    let version_before_external_write = store.data_version().unwrap();

    external
        .execute("UPDATE entries SET dup_key='stale' WHERE id=?1", [id])
        .unwrap();
    assert_ne!(store.data_version().unwrap(), version_before_external_write);
    let (entries, _, _, all_icons_dirty) = store.entries_meta().unwrap();
    assert!(!entries.is_empty());
    assert!(all_icons_dirty);
    assert!(!store.entries_meta().unwrap().3);
    let repaired: String = external
        .query_row("SELECT dup_key FROM entries WHERE id=?1", [id], |row| {
            row.get(0)
        })
        .unwrap();
    assert_eq!(repaired, Store::storage_key(&store.base, &with_icon.target));

    let version_before_invalid_type = store.data_version().unwrap();
    external
        .execute("UPDATE entries SET icon='invalid' WHERE id=?1", [id])
        .unwrap();
    assert_ne!(store.data_version().unwrap(), version_before_invalid_type);
    assert!(store.entries_meta().is_err());

    let version_before_oversized_icon = store.data_version().unwrap();
    external
        .execute("UPDATE entries SET icon=zeroblob(262145) WHERE id=?1", [id])
        .unwrap();
    assert_ne!(store.data_version().unwrap(), version_before_oversized_icon);
    assert!(matches!(store.entries_meta(), Err(Error::Invalid(_))));
}

#[test]
fn batched_icon_lookup_preserves_ids_and_empty_values() {
    let mut store = Store::open(Path::new(":memory:")).unwrap();
    let mut image = entry();
    image.icon = vec![9, 8, 7];
    let image_id = store.save_entry(&image).unwrap();
    let empty_id = store
        .save_entry(&Entry {
            target: Target::File {
                path: r"C:\other".into(),
            },
            ..entry()
        })
        .unwrap();
    assert_eq!(
        store
            .icon_bytes_batch(&[image_id, empty_id, i64::MAX])
            .unwrap(),
        vec![
            (image_id, vec![9, 8, 7]),
            (empty_id, Vec::new()),
            (i64::MAX, Vec::new())
        ]
    );
}

#[test]
fn duplicate_key_validation_uses_the_covering_index() {
    let store = Store::open(Path::new(":memory:")).unwrap();
    let plan: String = store
        .conn
        .query_row(
            "EXPLAIN QUERY PLAN SELECT id,dup_key FROM entries INDEXED BY entries_collection",
            [],
            |row| row.get(3),
        )
        .unwrap();
    assert!(plan.contains("COVERING INDEX entries_collection"), "{plan}");
}

#[test]
fn metadata_target_updates_preserve_icons_and_relocation_clears_them() {
    let mut store = Store::open(Path::new(":memory:")).unwrap();
    let mut item = entry();
    item.target = Target::File {
        path: r".\a.txt".into(),
    };
    item.icon = vec![1, 2, 3];
    let id = store.save_entry(&item).unwrap();
    let mut other = entry();
    other.target = Target::File {
        path: r".\b.txt".into(),
    };
    store.save_entry(&other).unwrap();

    let (entries, _, _, _) = store.entries_meta().unwrap();
    let original = &entries[0];
    let mut updated = original.clone();
    updated.target = crate::paths::resolve_for_shell(&original.target, &store.base);
    store
        .update_targets_checked(
            std::slice::from_ref(&updated),
            std::slice::from_ref(original),
        )
        .unwrap();
    assert_eq!(store.icon_bytes(id).unwrap(), [1, 2, 3]);
    assert!(store.entries_meta().unwrap().2.is_empty());
    assert!(store.relocate_entry_checked(&updated, original).is_err());

    let original = updated.clone();
    updated.target = other.target;
    assert!(store.relocate_entry_checked(&updated, &original).is_err());
    assert_eq!(store.icon_bytes(id).unwrap(), [1, 2, 3]);

    updated.target = Target::File {
        path: r".\c.txt".into(),
    };
    store.relocate_entry_checked(&updated, &original).unwrap();
    let (entries, has_icon, dirty_icons, _) = store.entries_meta().unwrap();
    assert_eq!(entries[0], updated);
    assert!(!has_icon.contains(&id));
    assert_eq!(dirty_icons, HashSet::from([id]));
    assert!(store.icon_bytes(id).unwrap().is_empty());
}

#[test]
fn target_update_detects_changes_to_a_loaded_icon() {
    let mut store = Store::open(Path::new(":memory:")).unwrap();
    let mut item = entry();
    item.icon = vec![1];
    let id = store.save_entry(&item).unwrap();
    let original = store.entries().unwrap().remove(0);
    store.save_icon(id, &[2]).unwrap();
    let mut updated = original.clone();
    updated.target = Target::File {
        path: r".\a.txt".into(),
    };
    assert!(
        store
            .update_targets_checked(&[updated], &[original])
            .is_err()
    );
    assert_eq!(store.icon_bytes(id).unwrap(), [2]);
}

#[test]
fn storage_keys_match_shell_resolution_for_every_target_kind() {
    let store = Store::open(Path::new(":memory:")).unwrap();
    let cases = [
        Target::Program {
            path: "./Tools/App.EXE".into(),
            arguments: "--Name Value".into(),
            working_dir: "../Data/Working".into(),
            elevated: true,
            show: ShowMode::Maximized,
        },
        Target::Program {
            path: "./Tools/App.EXE".into(),
            arguments: String::new(),
            working_dir: String::new(),
            elevated: false,
            show: ShowMode::Normal,
        },
        Target::Shortcut {
            path: "Tools/App.lnk".into(),
            show: ShowMode::Minimized,
        },
        Target::File {
            path: "../Docs/Readme.TXT".into(),
        },
        Target::Folder {
            path: "./Tools".into(),
        },
        Target::Url {
            url: "https://EXAMPLE.com/Mixed?case=Preserved".into(),
        },
        Target::App {
            aumid: "Example.Package_1.0!App".into(),
        },
    ];
    for target in cases {
        assert_eq!(
            Store::storage_key(&store.base, &target),
            crate::paths::resolve_for_shell(&target, &store.base).duplicate_key(),
            "{target:?}"
        );
    }
}

#[test]
fn entries_crud_dedup_and_ordering() {
    let mut store = Store::open(Path::new(":memory:")).unwrap();
    let first = store.save_entry(&entry()).unwrap();
    assert!(store.save_entry(&entry()).is_err());

    let mut second = entry();
    second.name = "Alpha".into();
    second.icon = vec![9u8; 32];
    second.target = Target::Url {
        url: "https://alpha.example.com".into(),
    };
    let second_id = store.save_entry(&second).unwrap();

    assert!(store.save_icon(first, &vec![0u8; 256 * 1024 + 1]).is_err());
    store.save_icon(first, &[7u8; 64]).unwrap();
    store.move_at(second_id, first, false).unwrap();
    let (mut entries, rehashed) = store.entries_reusing_icons(&mut []).unwrap();
    assert_eq!(rehashed.len(), 2);
    assert_eq!(
        entries.iter().map(|e| e.id).collect::<Vec<_>>(),
        vec![second_id, first]
    );
    assert_eq!(
        entries.iter().find(|e| e.id == first).unwrap().icon,
        vec![7u8; 64]
    );

    // Reordering does not dirty any icon, so incremental refresh reuses in-memory bytes.
    store.move_entry(second_id, 1).unwrap();
    let (mut entries_after_move, rehashed_after_move) =
        store.entries_reusing_icons(&mut entries).unwrap();
    assert!(rehashed_after_move.is_empty());
    assert_eq!(
        entries_after_move.iter().map(|e| e.id).collect::<Vec<_>>(),
        vec![first, second_id]
    );

    let other = store.save_collection(None, Some(1), "另一分类").unwrap();
    let copied = store.copy_to_collection(first, other).unwrap();
    assert_ne!(copied, first);
    store
        .batch_entries(&[second_id], Some(other), false)
        .unwrap();
    let (after_batch, rehashed_batch) = store
        .entries_reusing_icons(&mut entries_after_move)
        .unwrap();
    assert_eq!(rehashed_batch, HashSet::from([copied]));
    assert_eq!(
        after_batch.iter().find(|e| e.id == second_id).unwrap().icon,
        vec![9u8; 32]
    );
    store.delete_entry(first).unwrap();
    assert_eq!(store.entries().unwrap().len(), 2);
}

#[test]
fn collections_hierarchy_and_deletion() {
    let mut store = Store::open(Path::new(":memory:")).unwrap();
    assert_eq!(store.collections().unwrap().len(), 2);

    let group = store.save_collection(None, None, "工作").unwrap();
    let tools = store.save_collection(None, Some(1), "工具").unwrap();
    let mut e = entry();
    e.collection_id = tools;
    store.save_entry(&e).unwrap();

    let long_name = "a".repeat(200);
    store.save_collection(None, Some(1), &long_name).unwrap();
    store
        .save_collection(None, Some(group), &long_name)
        .unwrap();
    store.migrate_delete(1, group).unwrap();
    let collections = store.collections().unwrap();
    assert!(!collections.iter().any(|c| c.id == 1));
    assert_eq!(store.entries().unwrap()[0].collection_id, tools);
    assert!(collections.iter().all(|c| c.name.chars().count() <= 200));

    store.delete_collection_with_contents(tools).unwrap();
    assert!(store.entries().unwrap().is_empty());
}

#[test]
fn export_restore_and_settings_roundtrip() {
    let mut store = Store::open(Path::new(":memory:")).unwrap();
    let mut item = entry();
    item.icon = vec![1, 2, 3, 4];
    store.save_entry(&item).unwrap();

    let mut settings = store.settings().unwrap();
    settings.hotkey = "Ctrl+Shift+F12".into();
    settings.summon_at_cursor = true;
    settings.ui_scale_percent = 125;
    store.save_settings(&settings).unwrap();

    let state = crate::session::WindowState {
        always_on_top: true,
        width: 440.,
        height: 640.,
        group: 1,
        category: 2,
        ..Default::default()
    };
    store.save_window_state(&state).unwrap();

    let exported = serde_json::to_vec(&store.export().unwrap()).unwrap();
    store.delete_entry(1).unwrap();
    store
        .restore(&serde_json::from_slice(&exported).unwrap())
        .unwrap();
    assert_eq!(store.entries().unwrap()[0].icon, vec![1, 2, 3, 4]);
    let restored_settings = store.settings().unwrap();
    assert_eq!(restored_settings.hotkey, "Ctrl+Shift+F12");
    assert!(restored_settings.summon_at_cursor);
    assert_eq!(restored_settings.ui_scale_percent, 125);
    assert_eq!(store.window_state().unwrap(), state);
}

#[test]
fn save_always_on_top_succeeds_on_empty_and_existing_local_state() {
    let mut store = Store::open(Path::new(":memory:")).unwrap();
    // Empty local_state has invalid default (0x0) geometry; save_always_on_top seeds valid
    // default dimensions instead of rejecting with "Invalid window geometry".
    let seeded = store.save_always_on_top(true).unwrap();
    assert!(seeded.always_on_top);
    assert!(seeded.valid_geometry());
    assert_eq!(store.window_state().unwrap(), seeded);

    // Existing docked state is preserved intact when toggling always_on_top.
    let docked = crate::session::WindowState {
        always_on_top: true,
        x: 1520,
        y: 120,
        width: 440.,
        height: 640.,
        monitor: r"\\.\DISPLAY1".into(),
        edge: Some(1),
        group: 1,
        category: 2,
        ..Default::default()
    };
    store.save_window_state(&docked).unwrap();
    let toggled = store.save_always_on_top(false).unwrap();
    assert!(!toggled.always_on_top);
    assert_eq!(toggled.edge, Some(1));
    assert_eq!(toggled.x, 1520);
    assert_eq!(toggled.width, 440.);
    assert_eq!(store.window_state().unwrap(), toggled);
}

#[test]
fn ui_scale_setting_validation_and_legacy_json_defaults() {
    for valid in [80, 90, 100, 115, 125, 150, 175] {
        let s = Settings {
            ui_scale_percent: valid,
            ..Settings::default()
        };
        assert!(validate_settings(&s).is_ok(), "{valid}");
    }
    for invalid in [0, 79, 176] {
        let s = Settings {
            ui_scale_percent: invalid,
            ..Settings::default()
        };
        assert!(validate_settings(&s).is_err(), "{invalid}");
    }

    let legacy: Settings = serde_json::from_str(r#"{"hotkey":"Ctrl+Alt+Space"}"#).unwrap();
    assert_eq!(legacy.ui_scale_percent, DEFAULT_UI_SCALE_PERCENT);
    assert!(!legacy.summon_at_cursor);
    assert!(validate_settings(&legacy).is_ok());
}

#[test]
fn typography_defaults_preserve_legacy_settings_and_custom_values_round_trip() {
    let mut settings: Settings = serde_json::from_str("{}").unwrap();
    assert_eq!(settings.text_scale_percent, 100);
    assert!(settings.font_family.is_empty());
    assert!(!settings.center_category_names);
    let original = serde_json::to_value(&settings).unwrap();
    for key in ["font_family", "text_scale_percent", "center_category_names"] {
        assert!(original.get(key).is_none());
    }
    settings.font_family = "Microsoft YaHei UI".into();
    settings.center_category_names = true;
    for percent in [80, 105, 150] {
        settings.text_scale_percent = percent;
        validate_settings(&settings).unwrap();
        let saved = serde_json::to_string(&settings).unwrap();
        let restored: Settings = serde_json::from_str(&saved).unwrap();
        assert_eq!(restored.font_family, settings.font_family);
        assert_eq!(restored.text_scale_percent, percent);
        assert!(restored.center_category_names);
    }
    for percent in [79, 151] {
        settings.text_scale_percent = percent;
        assert!(validate_settings(&settings).is_err());
    }
    settings.text_scale_percent = 100;
    settings.font_family = "Broken\0Name".into();
    assert!(validate_settings(&settings).is_err());
}

#[test]
fn summon_and_edge_settings_roundtrip_and_validation() {
    let mut store = Store::open(Path::new(":memory:")).unwrap();
    let mut settings = store.settings().unwrap();
    assert!(settings.corner_reveal_only);
    settings.hotkey_enabled = false;
    settings.summon_position = Some(Settings::SUMMON_POSITION_CURSOR_SCREEN);
    settings.middle_click_summon = true;
    settings.middle_click_long_press = false;
    settings.middle_click_scope = Settings::MIDDLE_CLICK_SCOPE_DESKTOP_TASKBAR;
    settings.edge_reveal_delay_ms = 450;
    settings.edge_hover_reveal = false;
    settings.show_icon_labels = false;
    settings.tile_view = true;
    settings.launch_on_cursor_screen = true;
    store.save_settings(&settings).unwrap();

    let loaded = store.settings().unwrap();
    assert!(!loaded.hotkey_enabled);
    assert_eq!(
        loaded.summon_position,
        Some(Settings::SUMMON_POSITION_CURSOR_SCREEN)
    );
    assert!(loaded.middle_click_summon);
    assert!(!loaded.middle_click_long_press);
    assert_eq!(
        loaded.middle_click_scope,
        Settings::MIDDLE_CLICK_SCOPE_DESKTOP_TASKBAR
    );
    assert_eq!(loaded.edge_reveal_delay_ms, 450);
    assert!(!loaded.edge_hover_reveal);
    assert!(!loaded.show_icon_labels);
    assert!(loaded.tile_view);
    assert!(loaded.launch_on_cursor_screen);

    let exported = serde_json::to_vec(&store.export().unwrap()).unwrap();
    store.save_settings(&Settings::default()).unwrap();
    assert!(!store.settings().unwrap().corner_reveal_only);
    let payload: String = store
        .conn
        .query_row("SELECT payload FROM settings WHERE id=1", [], |row| {
            row.get(0)
        })
        .unwrap();
    assert!(!payload.contains("corner_reveal_only"));
    store
        .restore(&serde_json::from_slice(&exported).unwrap())
        .unwrap();
    let restored = store.settings().unwrap();
    assert!(!restored.hotkey_enabled);
    assert_eq!(
        restored.summon_position,
        Some(Settings::SUMMON_POSITION_CURSOR_SCREEN)
    );
    assert!(restored.middle_click_summon);
    assert!(!restored.middle_click_long_press);
    assert_eq!(
        restored.middle_click_scope,
        Settings::MIDDLE_CLICK_SCOPE_DESKTOP_TASKBAR
    );
    assert_eq!(restored.edge_reveal_delay_ms, 450);
    assert!(!restored.edge_hover_reveal);
    assert!(restored.corner_reveal_only);
    assert!(!restored.show_icon_labels);
    assert!(restored.tile_view);
    assert!(restored.launch_on_cursor_screen);

    settings.middle_click_long_press = true;
    store.save_settings(&settings).unwrap();
    assert!(store.settings().unwrap().middle_click_long_press);

    for (raw, expected_pos) in [
        (
            r#"{"hotkey":"Ctrl+Alt+Space","summon_at_cursor":false}"#,
            Settings::SUMMON_POSITION_REMEMBER,
        ),
        (
            r#"{"hotkey":"Ctrl+Alt+Space","summon_at_cursor":true}"#,
            Settings::SUMMON_POSITION_AT_CURSOR,
        ),
    ] {
        let legacy: Settings = serde_json::from_str(raw).unwrap();
        assert!(legacy.hotkey_enabled);
        assert_eq!(legacy.summon_position, None);
        assert!(!legacy.middle_click_summon);
        assert!(legacy.middle_click_long_press);
        assert_eq!(
            legacy.middle_click_scope,
            Settings::MIDDLE_CLICK_SCOPE_GLOBAL
        );
        assert_eq!(legacy.edge_reveal_delay_ms, 120);
        assert!(legacy.edge_hover_reveal);
        assert!(!legacy.corner_reveal_only);
        assert!(legacy.show_icon_labels);
        assert!(!legacy.tile_view);
        assert!(!legacy.launch_on_cursor_screen);
        assert_eq!(legacy.effective_summon_position(), expected_pos);
        assert!(validate_settings(&legacy).is_ok());
    }

    for valid_pos in [
        None,
        Some(Settings::SUMMON_POSITION_REMEMBER),
        Some(Settings::SUMMON_POSITION_CURSOR_SCREEN),
        Some(Settings::SUMMON_POSITION_AT_CURSOR),
    ] {
        let s = Settings {
            summon_position: valid_pos,
            ..Settings::default()
        };
        assert!(validate_settings(&s).is_ok(), "{valid_pos:?}");
    }
    for valid_delay in [0, 120, 1000] {
        let s = Settings {
            edge_reveal_delay_ms: valid_delay,
            ..Settings::default()
        };
        assert!(validate_settings(&s).is_ok(), "{valid_delay}");
    }

    let bad_pos = Settings {
        summon_position: Some(3),
        ..Settings::default()
    };
    assert!(matches!(
        validate_settings(&bad_pos),
        Err(Error::Invalid(_))
    ));

    let bad_scope = Settings {
        middle_click_scope: 2,
        ..Settings::default()
    };
    assert!(matches!(
        validate_settings(&bad_scope),
        Err(Error::Invalid(_))
    ));

    let bad_delay = Settings {
        edge_reveal_delay_ms: 1001,
        ..Settings::default()
    };
    assert!(matches!(
        validate_settings(&bad_delay),
        Err(Error::Invalid(_))
    ));

    let bad_pin = Settings {
        pin_shortcut: "Enter".into(),
        ..Settings::default()
    };
    assert!(matches!(
        validate_settings(&bad_pin),
        Err(Error::Invalid(_))
    ));

    let bad_corners = Settings {
        legacy_corner_mask: 0x10,
        ..Settings::default()
    };
    assert!(matches!(
        validate_settings(&bad_corners),
        Err(Error::Invalid(_))
    ));

    let bad_corner_delay = Settings {
        legacy_corner_delay_ms: 1001,
        ..Settings::default()
    };
    assert!(matches!(
        validate_settings(&bad_corner_delay),
        Err(Error::Invalid(_))
    ));
}

#[test]
fn move_at_or_across_moves_between_categories_and_rejects_duplicates() {
    let dir = tempfile::tempdir().unwrap();
    let mut store = Store::open(&dir.path().join("raptim.db")).unwrap();
    let cat_a = store
        .collections()
        .unwrap()
        .into_iter()
        .find(|c| c.parent_id.is_some())
        .unwrap()
        .id;
    let cat_b = store.save_collection(None, Some(1), "Second").unwrap();

    let make = |cid: i64, name: &str, target: Target| Entry {
        icon: vec![],
        id: 0,
        collection_id: cid,
        name: name.into(),
        aliases: String::new(),
        notes: String::new(),
        target,
        position: 0,
    };

    let a1 = store
        .save_entry(&make(
            cat_a,
            "Show Desktop",
            Target::SystemAction {
                action: SystemAction::ShowDesktop,
            },
        ))
        .unwrap();
    let a2 = store
        .save_entry(&make(
            cat_a,
            "Win+D",
            Target::Keystroke {
                keys: "Win+D".into(),
            },
        ))
        .unwrap();
    let b1 = store
        .save_entry(&make(
            cat_b,
            "Lock",
            Target::SystemAction {
                action: SystemAction::LockScreen,
            },
        ))
        .unwrap();
    let b2 = store
        .save_entry(&make(
            cat_b,
            "Same Keystroke",
            Target::Keystroke {
                keys: "win + d".into(),
            },
        ))
        .unwrap();

    // Moving a1 after b1 across categories succeeds and preserves order.
    store.move_at_or_across(a1, b1, true).unwrap();
    let b_ids: Vec<i64> = store
        .entries()
        .unwrap()
        .into_iter()
        .filter(|e| e.collection_id == cat_b)
        .map(|e| e.id)
        .collect();
    assert_eq!(b_ids, vec![b1, a1, b2]);

    // Moving a2 into cat_b is rejected because b2 has the normalized same keystroke dup_key.
    assert!(store.move_at_or_across(a2, b1, false).is_err());

    // Moving b1 to the end of its own category cat_b reorders it to the tail.
    store.move_to_category_end(b1, cat_b).unwrap();
    let b_ids_after: Vec<i64> = store
        .entries()
        .unwrap()
        .into_iter()
        .filter(|e| e.collection_id == cat_b)
        .map(|e| e.id)
        .collect();
    assert_eq!(b_ids_after, vec![a1, b2, b1]);

    // Moving b1 to the end of another category cat_a appends cleanly.
    store.move_to_category_end(b1, cat_a).unwrap();
    let a_ids_after: Vec<i64> = store
        .entries()
        .unwrap()
        .into_iter()
        .filter(|e| e.collection_id == cat_a)
        .map(|e| e.id)
        .collect();
    assert_eq!(a_ids_after, vec![a2, b1]);

    assert!(!store.drop_clashes(a1, cat_a, true).unwrap());
    let copied = store.place_entry(a1, b1, false, true).unwrap();
    assert_ne!(copied, a1);
    assert!(store.drop_clashes(a1, cat_a, true).unwrap());
    assert!(store.place_entry(a1, b1, true, true).is_err());
    let entries = store.entries().unwrap();
    let ids_in = |category| {
        entries
            .iter()
            .filter(|entry| entry.collection_id == category)
            .map(|entry| entry.id)
            .collect::<Vec<_>>()
    };
    assert_eq!(ids_in(cat_a), vec![a2, copied, b1]);
    assert_eq!(ids_in(cat_b), vec![a1, b2]);
}

#[test]
fn linked_folder_sync_preserves_icons_enforces_readonly_mirror_and_cleans_up() {
    let dir = tempfile::tempdir().unwrap();
    let db = dir.path().join("raptim.db");
    let mut store = Store::open(&db).unwrap();
    let normal_cat = store.save_collection(None, Some(1), "普通").unwrap();
    let linked_cat = store.save_collection(None, Some(1), "镜像").unwrap();

    // Top-level group cannot be linked.
    assert!(
        store
            .set_linked_folder(1, Some(r"C:\Apps".into()), false)
            .is_err()
    );

    let settings = store
        .set_linked_folder(linked_cat, Some(r"C:\Apps".into()), false)
        .unwrap();
    assert_eq!(settings.linked_folder(linked_cat), Some(r"C:\Apps"));

    let mk = |name: &str, target: Target| Entry {
        icon: vec![],
        id: 0,
        collection_id: linked_cat,
        name: name.into(),
        aliases: String::new(),
        notes: String::new(),
        target,
        position: 0,
    };
    let initial = vec![
        mk(
            "Subfolder",
            Target::Folder {
                path: r"C:\Apps\Subfolder".into(),
            },
        ),
        mk(
            "Alpha",
            Target::File {
                path: r"C:\Apps\Alpha.txt".into(),
            },
        ),
        mk(
            "Beta",
            Target::File {
                path: r"C:\Apps\Beta.txt".into(),
            },
        ),
    ];
    let report1 = store
        .sync_linked_folder_entries(linked_cat, &initial)
        .unwrap();
    assert_eq!(report1.added.len(), 3);
    assert_eq!(report1.removed, 0);

    let alpha_id = report1.added[1].0;
    let fake_icon = vec![0x89, b'P', b'N', b'G', 1, 2, 3, 4];
    store.save_icon(alpha_id, &fake_icon).unwrap();

    // Identical rescan is a pure no-op.
    let noop = store
        .sync_linked_folder_entries(linked_cat, &initial)
        .unwrap();
    assert!(noop.added.is_empty());
    assert_eq!(noop.removed, 0);
    assert_eq!(noop.updated, 0);
    assert!(!noop.reordered);

    // Case-only rename or target spelling change (same dup_key) reports `updated == 1`.
    let mut case_renamed = initial.clone();
    case_renamed[1].name = "ALPHA".into();
    case_renamed[1].target = Target::File {
        path: r"C:\Apps\ALPHA.txt".into(),
    };
    let rename_report = store
        .sync_linked_folder_entries(linked_cat, &case_renamed)
        .unwrap();
    assert!(rename_report.added.is_empty());
    assert_eq!(rename_report.removed, 0);
    assert_eq!(rename_report.updated, 1);
    assert!(!rename_report.reordered);
    assert_eq!(store.icon_bytes(alpha_id).unwrap(), fake_icon);
    assert_eq!(
        store
            .entries()
            .unwrap()
            .iter()
            .find(|e| e.id == alpha_id)
            .unwrap()
            .name,
        "ALPHA"
    );
    // Restore original casing before the next diff step.
    let restore_case = store
        .sync_linked_folder_entries(linked_cat, &initial)
        .unwrap();
    assert_eq!(restore_case.updated, 1);

    // Remove Beta, add Gamma: Alpha must preserve its ID and cached icon BLOB.
    let updated = vec![
        initial[0].clone(),
        initial[1].clone(),
        mk(
            "Gamma",
            Target::File {
                path: r"C:\Apps\Gamma.txt".into(),
            },
        ),
    ];
    let report2 = store
        .sync_linked_folder_entries(linked_cat, &updated)
        .unwrap();
    assert_eq!(report2.added.len(), 1);
    assert_eq!(report2.removed, 1);
    assert_eq!(store.icon_bytes(alpha_id).unwrap(), fake_icon);

    // Read-only mirror write guards reject all manual edits/deletes/reorders/moves.
    let mut manual = entry();
    manual.collection_id = linked_cat;
    assert!(store.save_entry(&manual).is_err());
    assert!(store.add_entries(&[manual]).is_err());
    assert!(store.delete_entry(alpha_id).is_err());
    assert!(store.remove_with_undo(&[alpha_id]).is_err());
    assert!(store.move_entry(alpha_id, 1).is_err());
    assert!(store.move_to_collection(alpha_id, normal_cat).is_err());
    assert!(store.move_to_category_end(alpha_id, linked_cat).is_err());
    assert!(store.batch_entries(&[alpha_id], None, false).is_err());
    assert!(
        store
            .batch_entries(&[alpha_id], Some(normal_cat), false)
            .is_err()
    );

    // Copying FROM linked TO a regular category is allowed; copying INTO linked is rejected.
    let copied_id = store.copy_to_collection(alpha_id, normal_cat).unwrap();
    assert!(store.copy_to_collection(copied_id, linked_cat).is_err());

    // Export & restore preserve linked_folders under format_version = 2.
    let exported = store.export().unwrap();
    assert_eq!(exported.format_version, 2);
    assert_eq!(exported.settings.linked_folders.len(), 1);
    store.restore(&exported).unwrap();
    assert_eq!(
        store.settings().unwrap().linked_folder(linked_cat),
        Some(r"C:\Apps")
    );

    // Unlinking with clear_existing = true removes the link and clears mirrored items only,
    // without touching sibling regular categories.
    let unlinked_settings = store.set_linked_folder(linked_cat, None, true).unwrap();
    assert!(unlinked_settings.linked_folders.is_empty());
    assert!(
        !store
            .entries()
            .unwrap()
            .iter()
            .any(|e| e.collection_id == linked_cat)
    );
    assert!(
        store
            .entries()
            .unwrap()
            .iter()
            .any(|e| e.id == copied_id && e.collection_id == normal_cat)
    );

    // Re-link and verify deleting a linked category cleans up its linked_folders record too.
    store
        .set_linked_folder(linked_cat, Some(r"C:\Apps".into()), false)
        .unwrap();
    store.delete_collection_with_contents(linked_cat).unwrap();
    assert!(store.settings().unwrap().linked_folders.is_empty());
}

#[test]
fn group_reorder_moves_to_exact_slot_without_skipping() {
    let dir = tempfile::tempdir().unwrap();
    let db = dir.path().join("raptim.db");
    let mut store = Store::open(&db).unwrap();
    let g1 = 1;
    let g2 = store.save_collection(None, None, "工具").unwrap();
    let g3 = store.save_collection(None, None, "游戏").unwrap();
    let g4 = store.save_collection(None, None, "工作").unwrap();

    let group_ids = |s: &Store| -> Vec<i64> {
        s.collections()
            .unwrap()
            .into_iter()
            .filter(|c| c.parent_id.is_none())
            .map(|c| c.id)
            .collect()
    };
    assert_eq!(group_ids(&store), vec![g1, g2, g3, g4]);

    // Drop g1 after g2 -> [g2, g1, g3, g4]
    store.reorder_collection_at(g1, g2, true).unwrap();
    assert_eq!(group_ids(&store), vec![g2, g1, g3, g4]);

    // Drop g4 before g2 -> [g4, g2, g1, g3]
    store.reorder_collection_at(g4, g2, false).unwrap();
    assert_eq!(group_ids(&store), vec![g4, g2, g1, g3]);

    // Dropping onto itself is a pure no-op.
    store.reorder_collection_at(g1, g1, true).unwrap();
    assert_eq!(group_ids(&store), vec![g4, g2, g1, g3]);

    // Adjacent step left / right via reorder_collection (before).
    store.reorder_collection(g1, g2).unwrap();
    assert_eq!(group_ids(&store), vec![g4, g1, g2, g3]);
    store.reorder_collection(g2, g1).unwrap();
    assert_eq!(group_ids(&store), vec![g4, g2, g1, g3]);
}

#[test]
fn stale_save_settings_and_promotion_cannot_leave_dangling_or_hijacked_linked_folders() {
    let dir = tempfile::tempdir().unwrap();
    let db = dir.path().join("raptim.db");
    let mut store = Store::open(&db).unwrap();
    let linked_cat = store.save_collection(None, Some(1), "镜像").unwrap();
    let stale_settings = store
        .set_linked_folder(linked_cat, Some(r"C:\Apps".into()), false)
        .unwrap();
    assert!(stale_settings.is_linked_category(linked_cat));

    // Deleting the linked category prunes SQLite; saving stale settings must not re-introduce it.
    store.delete_collection_with_contents(linked_cat).unwrap();
    let mut modified = stale_settings.clone();
    modified.list_view = true;
    store.save_settings(&modified).unwrap();
    assert!(store.settings().unwrap().linked_folders.is_empty());
    assert!(store.settings().unwrap().list_view);

    // Reopening must succeed (never bricked by a dangling linked_folders entry).
    drop(store);
    let mut store = Store::open(&db).unwrap();
    assert!(store.settings().unwrap().linked_folders.is_empty());

    // Even if a newly created subcategory reuses the deleted ID, stale settings must not
    // hijack it as a linked folder.
    let reused_id = store.save_collection(None, Some(1), "新普通分类").unwrap();
    assert_eq!(reused_id, linked_cat);
    store.save_settings(&stale_settings).unwrap();
    assert!(!store.settings().unwrap().is_linked_category(reused_id));

    // Promoting a linked subcategory to a top-level group prunes its linked folder record so
    // reopening still passes `validate_library`.
    store
        .set_linked_folder(reused_id, Some(r"C:\Apps".into()), false)
        .unwrap();
    store
        .save_collection(Some(reused_id), None, "提升为分组")
        .unwrap();
    assert!(store.settings().unwrap().linked_folders.is_empty());
    drop(store);
    let reopened = Store::open(&db).unwrap();
    assert!(reopened.settings().unwrap().linked_folders.is_empty());
}

#[test]
fn legacy_json_restore_folds_hot_corner_enabled_into_edge_hide() {
    let dir = tempfile::tempdir().unwrap();
    let db = dir.path().join("raptim.db");
    let json_path = dir.path().join("legacy-corner.json");
    let mut store = Store::open(&db).unwrap();
    let mut raw_export = serde_json::to_value(store.export().unwrap()).unwrap();
    let settings_obj = raw_export["settings"].as_object_mut().unwrap();
    settings_obj.insert("edge_hide".into(), serde_json::Value::Bool(false));
    settings_obj.insert("hot_corner_enabled".into(), serde_json::Value::Bool(true));
    std::fs::write(&json_path, serde_json::to_vec(&raw_export).unwrap()).unwrap();

    let prepared = PreparedRestore::open(&json_path, dir.path()).unwrap();
    assert!(prepared.settings().edge_hide);
    assert!(!prepared.settings().legacy_corner_enabled);
    prepared.apply(&mut store).unwrap();
    assert!(store.settings().unwrap().edge_hide);

    drop(store);
    let reopened = Store::open(&db).unwrap();
    assert!(reopened.settings().unwrap().edge_hide);
}

#[test]
fn save_icons_batch_checked_guards_dup_key_and_non_empty_icons() {
    let dir = tempfile::tempdir().unwrap();
    let mut store = Store::open(&dir.path().join("raptim.db")).unwrap();
    let mut e1 = entry();
    e1.icon.clear();
    let first_id = store.save_entry(&e1).unwrap();

    let mut e_rel = entry();
    e_rel.target = Target::File {
        path: r".\Relative.exe".into(),
    };
    e_rel.icon.clear();
    let rel_id = store.save_entry(&e_rel).unwrap();

    let mut e2 = entry();
    e2.target = Target::File {
        path: r".\Second.txt".into(),
    };
    e2.icon = vec![9, 9];
    let second_id = store.save_entry(&e2).unwrap();

    let wrong_target = Target::File {
        path: r".\Wrong.txt".into(),
    };
    let updated = store
        .save_icons_batch_checked(&[
            (first_id, e1.target.clone(), vec![1, 2]),
            (first_id, wrong_target, vec![7, 7]),
            (rel_id, e_rel.target.clone(), vec![4, 5]),
            (second_id, e2.target.clone(), vec![3, 4]),
        ])
        .unwrap();
    assert_eq!(updated, vec![first_id, rel_id]);
    assert_eq!(store.icon_bytes(first_id).unwrap(), [1, 2]);
    assert_eq!(store.icon_bytes(rel_id).unwrap(), [4, 5]);
    assert_eq!(store.icon_bytes(second_id).unwrap(), [9, 9]);

    assert!(store.save_icons_batch_checked(&[]).unwrap().is_empty());
    assert!(
        store
            .save_icons_batch_checked(&[(first_id, e1.target, vec![0u8; 256 * 1024 + 1])])
            .is_err()
    );
}

#[test]
fn acknowledge_data_version_keeps_fast_path_for_own_writer_only() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("raptim.db");
    let mut main = Store::open(&path).unwrap();
    let mut e1 = entry();
    e1.icon.clear();
    let id = main.save_entry(&e1).unwrap();
    let _ = main.entries_meta().unwrap();

    let mut writer = Store::open_background_writer(&path).unwrap();
    let updated = writer
        .save_icons_batch_checked(&[(id, e1.target.clone(), vec![5, 6, 7])])
        .unwrap();
    assert_eq!(updated, vec![id]);
    drop(writer);

    // Explicit acknowledgment of Raptim's own writer keeps `entries_meta()` on the fast path.
    main.acknowledge_data_version().unwrap();
    let (entries, has_icon, dirty_icons, all_dirty) = main.entries_meta().unwrap();
    assert_eq!(entries.len(), 1);
    assert!(has_icon.contains(&id));
    assert!(!all_dirty);
    assert!(dirty_icons.is_empty());
    assert_eq!(main.icon_bytes(id).unwrap(), [5, 6, 7]);

    // An unacknowledged external modification still triggers full validation & icon reset.
    let mut e2 = entry();
    e2.target = Target::File {
        path: r".\External.txt".into(),
    };
    let mut external = Store::open_background_writer(&path).unwrap();
    external.save_entry(&e2).unwrap();
    drop(external);
    let (entries, _, _, all_dirty) = main.entries_meta().unwrap();
    assert_eq!(entries.len(), 2);
    assert!(all_dirty);
}

#[test]
fn sync_linked_folder_marks_deleted_and_reused_ids_dirty_for_icons() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("raptim.db");
    let mut store = Store::open(&path).unwrap();
    let cat = store.save_collection(None, Some(1), "Mirror").unwrap();
    store
        .set_linked_folder(cat, Some(dir.path().to_string_lossy().into_owned()), false)
        .unwrap();
    let beta = Entry {
        id: 0,
        collection_id: cat,
        name: "Beta.txt".into(),
        aliases: String::new(),
        notes: String::new(),
        target: Target::File {
            path: dir.path().join("Beta.txt").to_string_lossy().into_owned(),
        },
        position: 0,
        icon: vec![1, 2, 3, 4],
    };
    let report = store.sync_linked_folder_entries(cat, &[beta]).unwrap();
    let beta_id = report.added[0].0;
    let (mut prev_entries, _) = store.entries_reusing_icons(&mut Vec::new()).unwrap();
    assert_eq!(
        prev_entries.iter().find(|e| e.id == beta_id).unwrap().icon,
        [1, 2, 3, 4]
    );

    let gamma = Entry {
        id: 0,
        collection_id: cat,
        name: "Gamma.txt".into(),
        aliases: String::new(),
        notes: String::new(),
        target: Target::File {
            path: dir.path().join("Gamma.txt").to_string_lossy().into_owned(),
        },
        position: 0,
        icon: Vec::new(),
    };
    let report2 = store.sync_linked_folder_entries(cat, &[gamma]).unwrap();
    let gamma_id = report2.added[0].0;
    assert_eq!(gamma_id, beta_id, "allocator reuses highest deleted id");
    let (next_entries, _) = store.entries_reusing_icons(&mut prev_entries).unwrap();
    assert!(
        next_entries
            .iter()
            .find(|e| e.id == gamma_id)
            .unwrap()
            .icon
            .is_empty(),
        "replacement entry must not inherit deleted entry's icon bytes"
    );
}

#[test]
fn collection_view_overrides_persist_and_prune_with_collections() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("raptim.db");
    let mut store = Store::open(&path).unwrap();
    let cat = store.save_collection(None, Some(1), "分类1").unwrap();
    let mut settings = store.settings().unwrap();
    let mut list_view = settings.view_for(cat);
    list_view.list_view = true;
    settings.set_view_for(cat, list_view);
    settings.collection_views.insert(
        9999,
        CollectionView {
            list_view: Some(true),
            ..CollectionView::default()
        },
    );
    store.save_settings(&settings).unwrap();

    let reloaded = store.settings().unwrap();
    assert!(reloaded.view_for(cat).list_view);
    assert!(!reloaded.collection_views.contains_key(&9999));

    let mut invalid = reloaded.clone();
    invalid.collection_views.insert(
        cat,
        CollectionView {
            icon_size: Some(9),
            ..CollectionView::default()
        },
    );
    assert!(validate_settings(&invalid).is_err());

    store.delete_collection_with_contents(cat).unwrap();
    assert!(store.settings().unwrap().collection_views.is_empty());
}

#[test]
fn migrate_delete_prunes_collection_views_and_prevents_id_reuse_inheritance() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("raptim.db");
    let mut store = Store::open(&path).unwrap();
    let dest = store.save_collection(None, Some(1), "Dest").unwrap();
    let doomed = store.save_collection(None, Some(1), "Doomed").unwrap();
    let mut settings = store.settings().unwrap();
    let mut view = settings.view_for(doomed);
    view.list_view = true;
    settings.set_view_for(doomed, view);
    store.save_settings(&settings).unwrap();
    assert!(
        store
            .settings()
            .unwrap()
            .collection_views
            .contains_key(&doomed)
    );

    store.migrate_delete(doomed, dest).unwrap();
    assert!(
        !store
            .settings()
            .unwrap()
            .collection_views
            .contains_key(&doomed),
        "migrate_delete must prune view overrides for deleted categories"
    );

    let recreated = store.save_collection(None, Some(1), "Recreated").unwrap();
    assert_eq!(recreated, doomed, "SQLite reuses the freed category ID");
    assert!(
        !store.settings().unwrap().view_for(recreated).list_view,
        "new category reusing a deleted ID must not inherit the old view override"
    );
}

#[test]
fn migrate_delete_group_prunes_dropped_empty_default_category_view() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("raptim.db");
    let mut store = Store::open(&path).unwrap();
    let g2 = store.save_collection(None, None, "Group 2").unwrap();
    let empty_default = store
        .collections()
        .unwrap()
        .into_iter()
        .find(|c| c.parent_id == Some(g2))
        .expect("creating a group auto-creates its default category")
        .id;
    let mut settings = store.settings().unwrap();
    let mut view = settings.view_for(empty_default);
    view.list_view = true;
    view.compact_list = true;
    settings.set_view_for(empty_default, view);
    let mut gview = settings.view_for(g2);
    gview.tile_view = true;
    settings.set_view_for(g2, gview);
    store.save_settings(&settings).unwrap();

    store.migrate_delete(g2, 1).unwrap();
    let after = store.settings().unwrap();
    assert!(!after.collection_views.contains_key(&g2));
    assert!(!after.collection_views.contains_key(&empty_default));
}

#[test]
fn replace_library_prunes_dangling_collection_views() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("raptim.db");
    let mut store = Store::open(&path).unwrap();
    let mut export = store.export().unwrap();
    export.settings.collection_views.insert(
        1,
        CollectionView {
            tile_view: Some(true),
            ..CollectionView::default()
        },
    );
    export.settings.collection_views.insert(
        7777,
        CollectionView {
            list_view: Some(true),
            ..CollectionView::default()
        },
    );
    store.restore(&export).unwrap();
    let restored = store.settings().unwrap();
    assert!(restored.collection_views.contains_key(&1));
    assert!(!restored.collection_views.contains_key(&7777));
}

#[test]
fn batch_drop_clashes_detects_dest_and_intra_batch_duplicates() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("raptim.db");
    let mut store = Store::open(&path).unwrap();
    let src_a = store.save_collection(None, Some(1), "SrcA").unwrap();
    let src_b = store.save_collection(None, Some(1), "SrcB").unwrap();
    let dest = store.save_collection(None, Some(1), "Dest").unwrap();
    let clean = store.save_collection(None, Some(1), "Clean").unwrap();
    let mut save = |cat: i64, name: &str, url: &str| {
        store
            .save_entry(&Entry {
                id: 0,
                collection_id: cat,
                name: name.into(),
                aliases: String::new(),
                notes: String::new(),
                target: Target::Url { url: url.into() },
                position: 0,
                icon: vec![],
            })
            .unwrap()
    };
    let a1 = save(src_a, "A1", "https://example.com/1");
    let a2 = save(src_a, "A2", "https://example.com/2");
    let b2 = save(src_b, "B2", "https://example.com/2");
    let _d2 = save(dest, "D2", "https://example.com/2");

    // Second item in batch clashes with existing item in `dest`.
    assert!(store.batch_drop_clashes(&[a1, a2], dest, false).unwrap());
    // Clean target accepts [a1, a2].
    assert!(!store.batch_drop_clashes(&[a1, a2], clean, false).unwrap());
    // Two items from different categories sharing a dup_key clash with each other.
    assert!(store.batch_drop_clashes(&[a2, b2], clean, false).unwrap());
    assert!(!store.batch_drop_clashes(&[], dest, false).unwrap());
}
