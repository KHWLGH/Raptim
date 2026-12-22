//! Import write pipeline: turns a parsed [`ImportedData`] into groups, categories and entries in a
//! single SQLite transaction, using the same validation and `dup_key` deduplication rules as the
//! rest of Raptim.

use super::{
    ImportOptions, ImportPlacement, ImportedData, ImportedEntry, parse_import_file,
    portable::entry_name,
};
use crate::{
    i18n,
    model::{Collection, Entry, Error, Result, Target},
    paths,
    storage::{ImportTx, Store},
};
use std::{
    collections::{HashMap, HashSet},
    path::{Path, PathBuf},
};
/// Result of applying an [`ImportedData`] payload to the store.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct ImportSummary {
    pub group_id: Option<i64>,
    pub group_created: bool,
    pub groups_created: usize,
    pub first_category_id: Option<i64>,
    pub categories_created: usize,
    pub entries_added: usize,
    pub entries_skipped: usize,
    pub entries_failed: usize,
    pub added_ids: Vec<i64>,
}

fn collection_name(raw: &str, fallback: &str) -> String {
    let picked = {
        let trimmed = raw.trim();
        if trimmed.is_empty() {
            fallback.trim()
        } else {
            trimmed
        }
    };
    let cleaned: String = picked
        .chars()
        .filter(|ch| !ch.is_control() && *ch != '\0')
        .take(200)
        .collect();
    let trimmed = cleaned.trim();
    if trimmed.is_empty() {
        "Imported".to_string()
    } else {
        trimmed.to_string()
    }
}

fn find_or_create_writable_category(
    tx: &mut ImportTx<'_>,
    group_id: i64,
    preferred_name: &str,
    summary: &mut ImportSummary,
) -> Result<i64> {
    let collections = tx.collections()?;
    let linked = tx.linked_set()?;
    let preferred_lower = preferred_name.trim().to_lowercase();
    if let Some(existing) = collections.iter().find(|c| {
        c.parent_id == Some(group_id)
            && !linked.contains(&c.id)
            && c.name.trim().to_lowercase() == preferred_lower
    }) {
        return Ok(existing.id);
    }
    let candidate =
        if collections.iter().any(|c| {
            c.parent_id == Some(group_id) && c.name.trim().to_lowercase() == preferred_lower
        }) {
            let mut idx = 2usize;
            loop {
                let tail = format!(" {idx}");
                let stem: String = preferred_name
                    .chars()
                    .take(200usize.saturating_sub(tail.chars().count()))
                    .collect();
                let alt = format!("{}{tail}", stem.trim_end());
                let alt_lower = alt.trim().to_lowercase();
                if !collections.iter().any(|c| {
                    c.parent_id == Some(group_id) && c.name.trim().to_lowercase() == alt_lower
                }) {
                    break alt;
                }
                idx += 1;
            }
        } else {
            preferred_name.to_string()
        };
    let id = tx.create_category(group_id, &candidate)?;
    summary.categories_created += 1;
    Ok(id)
}

fn append_entries_in_tx(
    tx: &mut ImportTx<'_>,
    collection_id: i64,
    entries: &[ImportedEntry],
    relative_base: Option<&Path>,
    summary: &mut ImportSummary,
) -> Result<()> {
    let mut candidates = Vec::with_capacity(entries.len());
    for imported in entries {
        let mut target = imported.target.clone();
        if let Some(base) = relative_base
            && let Ok(relative) = paths::convert_target(&target, base, true)
        {
            target = relative;
        }
        let entry = Entry {
            id: 0,
            collection_id,
            name: entry_name(&imported.name, &target),
            aliases: imported.aliases.trim().to_string(),
            notes: imported.notes.trim().to_string(),
            target,
            position: 0,
            icon: Vec::new(),
        };
        if entry.validate().is_err() {
            summary.entries_failed += 1;
            continue;
        }
        candidates.push(entry);
    }
    if candidates.is_empty() {
        return Ok(());
    }
    let (ids, skipped) = tx.add_entries_with_ids(&candidates)?;
    summary.entries_added += ids.len();
    summary.entries_skipped += skipped;
    summary.added_ids.extend(ids);
    Ok(())
}

/// Applies parsed data atomically inside a single SQLite transaction. Duplicate targets are
/// skipped using the shared `dup_key` index; read-only linked folder categories are bypassed in
/// `Group` and `SourceGroups` modes and rejected in `Category` mode.
pub fn apply_import(
    store: &mut Store,
    data: &ImportedData,
    options: &ImportOptions<'_>,
) -> Result<ImportSummary> {
    store.in_import_transaction(|tx| {
        let mut summary = ImportSummary::default();
        match &options.placement {
            ImportPlacement::Group { name } => {
                let fallback = if data.suggested_group_name.trim().is_empty() {
                    data.source_id.as_str()
                } else {
                    data.suggested_group_name.as_str()
                };
                let group_name = collection_name(name, fallback);
                let group_lower = group_name.to_lowercase();
                let collections = tx.collections()?;
                let mut auto_category = None;
                let group_id = if let Some(existing) = collections
                    .iter()
                    .find(|c| c.parent_id.is_none() && c.name.trim().to_lowercase() == group_lower)
                {
                    existing.id
                } else {
                    let (id, default_cat) = tx.create_group(&group_name)?;
                    auto_category = Some(default_cat);
                    summary.group_created = true;
                    summary.groups_created += 1;
                    id
                };
                summary.group_id = Some(group_id);
                let mut used_auto_category = false;

                for category in &data.categories {
                    if category.entries.is_empty() {
                        continue;
                    }
                    let fallback_name = if data.suggested_group_name.trim().is_empty() {
                        "Imported"
                    } else {
                        data.suggested_group_name.as_str()
                    };
                    let category_name = collection_name(&category.name, fallback_name);
                    let category_id =
                        find_or_create_writable_category(tx, group_id, &category_name, &mut summary)?;
                    if auto_category == Some(category_id) {
                        used_auto_category = true;
                    }
                    if summary.first_category_id.is_none() {
                        summary.first_category_id = Some(category_id);
                    }
                    append_entries_in_tx(
                        tx,
                        category_id,
                        &category.entries,
                        options.relative_base,
                        &mut summary,
                    )?;
                }

                if let Some(auto_id) = auto_category
                    && !used_auto_category
                    && summary.first_category_id.is_some()
                {
                    tx.delete_empty_category(auto_id)?;
                }
            }
            ImportPlacement::SourceGroups => {
                let fallback = if data.suggested_group_name.trim().is_empty() {
                    data.source_id.as_str()
                } else {
                    data.suggested_group_name.as_str()
                };
                for category in &data.categories {
                    if category.entries.is_empty() {
                        continue;
                    }
                    let group_name = collection_name(&category.name, fallback);
                    let group_lower = group_name.to_lowercase();
                    let collections = tx.collections()?;
                    let linked = tx.linked_set()?;
                    let mut auto_category = None;
                    let group_id = if let Some(existing) = collections.iter().find(|c| {
                        c.parent_id.is_none() && c.name.trim().to_lowercase() == group_lower
                    }) {
                        existing.id
                    } else {
                        let (id, default_cat) = tx.create_group(&group_name)?;
                        auto_category = Some(default_cat);
                        summary.group_created = true;
                        summary.groups_created += 1;
                        id
                    };
                    let category_id = if let Some(auto) = auto_category {
                        auto
                    } else if let Some(existing) = collections.iter().find(|c| {
                        c.parent_id == Some(group_id)
                            && !linked.contains(&c.id)
                            && (i18n::is_default_category_name(&c.name)
                                || c.name.trim().eq_ignore_ascii_case("Default"))
                    }) {
                        existing.id
                    } else if let Some(existing_writable) = collections
                        .iter()
                        .find(|c| c.parent_id == Some(group_id) && !linked.contains(&c.id))
                    {
                        existing_writable.id
                    } else {
                        let import_cat_name = i18n::t("导入", "Imported");
                        find_or_create_writable_category(
                            tx,
                            group_id,
                            import_cat_name,
                            &mut summary,
                        )?
                    };
                    summary.group_id.get_or_insert(group_id);
                    summary.first_category_id.get_or_insert(category_id);
                    append_entries_in_tx(
                        tx,
                        category_id,
                        &category.entries,
                        options.relative_base,
                        &mut summary,
                    )?;
                }
            }
            ImportPlacement::Category { id } => {
                let collections = tx.collections()?;
                let linked = tx.linked_set()?;
                if !collections
                    .iter()
                    .any(|c| c.id == *id && c.parent_id.is_some())
                {
                    return Err(Error::Invalid(
                        i18n::t("目标分类不存在", "Target category does not exist").into(),
                    ));
                }
                if linked.contains(id) {
                    return Err(Error::Invalid(
                        i18n::t(
                            "关联文件夹分类为只读镜像，无法导入到该分类",
                            "Linked folder category is a read-only mirror and cannot be imported into",
                        )
                        .into(),
                    ));
                }
                summary.first_category_id = Some(*id);
                for category in &data.categories {
                    append_entries_in_tx(
                        tx,
                        *id,
                        &category.entries,
                        options.relative_base,
                        &mut summary,
                    )?;
                }
            }
        }
        Ok(summary)
    })
}

/// Reads `path`, parses it with importer `id`, and writes it atomically into `store`.
pub fn import_file(
    store: &mut Store,
    id: &str,
    path: &Path,
    options: &ImportOptions<'_>,
) -> Result<(ImportedData, ImportSummary)> {
    let data = parse_import_file(id, path)?;
    let summary = apply_import(store, &data, options)?;
    Ok((data, summary))
}

/// In-memory snapshot returned after committing an import on a background writer connection.
pub struct ImportSnapshot {
    pub summary: ImportSummary,
    pub collections: Vec<Collection>,
    pub entries: Vec<Entry>,
    pub has_icon: HashSet<i64>,
    pub dirty_icons: HashSet<i64>,
    pub all_icons_dirty: bool,
    /// Newly added entries awaiting offline background icon extraction.
    pub icon_jobs: Vec<(i64, Target, Option<PathBuf>)>,
}

/// Applies `data` on a dedicated background writer connection and returns the resulting library
/// snapshot so the UI thread never blocks on import SQLite transactions.
pub fn apply_import_in_database(
    db_path: &Path,
    data: &ImportedData,
    placement: ImportPlacement,
    relative_base: Option<&Path>,
) -> Result<ImportSnapshot> {
    let mut store = Store::open_background_writer(db_path)?;
    let options = ImportOptions {
        placement,
        relative_base,
    };
    let summary = apply_import(&mut store, data, &options)?;
    let collections = store.collections()?;
    let (entries, has_icon, dirty_icons, all_icons_dirty) = store.entries_meta()?;
    let icon_sources = data.icon_sources_for(relative_base);
    let by_id: HashMap<i64, usize> = entries
        .iter()
        .enumerate()
        .map(|(index, entry)| (entry.id, index))
        .collect();
    let icon_jobs = summary
        .added_ids
        .iter()
        .filter_map(|&id| {
            let entry = entries.get(*by_id.get(&id)?)?;
            let source = icon_sources.get(&entry.target.duplicate_key()).cloned();
            Some((id, entry.target.clone(), source))
        })
        .collect();
    Ok(ImportSnapshot {
        summary,
        collections,
        entries,
        has_icon,
        dirty_icons,
        all_icons_dirty,
        icon_jobs,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::data_import::{ImportedCategory, ImportedData, ImportedEntry};

    #[test]
    fn apply_import_handles_unicode_case_folding_and_long_linked_category_suffix() {
        let dir = tempfile::tempdir().unwrap();
        let mut store = Store::open(&dir.path().join("raptim.db")).unwrap();
        let group_id = store.save_collection(None, None, "Café").unwrap();
        let long_name = "a".repeat(200);
        let linked_cat = store
            .save_collection(None, Some(group_id), &long_name)
            .unwrap();
        store
            .set_linked_folder(
                linked_cat,
                Some(dir.path().to_string_lossy().into_owned()),
                false,
            )
            .unwrap();

        let data = ImportedData {
            source_id: "test".into(),
            suggested_group_name: "Café".into(),
            categories: vec![
                ImportedCategory {
                    name: long_name.clone(),
                    entries: vec![ImportedEntry {
                        name: "One".into(),
                        target: Target::Url {
                            url: "https://example.com/1".into(),
                        },
                        aliases: String::new(),
                        notes: String::new(),
                        icon_source: None,
                    }],
                },
                ImportedCategory {
                    name: "Übung".into(),
                    entries: vec![ImportedEntry {
                        name: "Two".into(),
                        target: Target::Url {
                            url: "https://example.com/2".into(),
                        },
                        aliases: String::new(),
                        notes: String::new(),
                        icon_source: None,
                    }],
                },
                ImportedCategory {
                    name: "übung".into(),
                    entries: vec![ImportedEntry {
                        name: "Three".into(),
                        target: Target::Url {
                            url: "https://example.com/3".into(),
                        },
                        aliases: String::new(),
                        notes: String::new(),
                        icon_source: None,
                    }],
                },
            ],
            warnings: Vec::new(),
        };

        let summary = apply_import(
            &mut store,
            &data,
            &ImportOptions {
                placement: ImportPlacement::Group {
                    name: "café".into(),
                },
                relative_base: None,
            },
        )
        .unwrap();
        assert_eq!(summary.group_id, Some(group_id));
        assert_eq!(summary.entries_added, 3);
        let cols = store.collections().unwrap();
        assert!(
            cols.iter()
                .any(|c| c.name.len() == 200 && c.name.ends_with(" 2"))
        );
    }
}
