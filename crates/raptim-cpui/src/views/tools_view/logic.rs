//! Business logic and pure testable helpers for Wave 3 tool overlays:
//! - Software discovery filtering, target category resolution, duplicate exclusion, and batch import
//! - Broken-item classification (skipping URLs/virtual targets, checking local paths, PATH commands,
//!   and installed AUMIDs), relocation preserving target metadata, and 8-second undo removal
//! - Expandable Group/Category tri-state checkbox tree and atomic batch path conversion
//! - Deterministic buffer cleanup on overlay close

use crate::state::{AppEvent, CpuiApp, ImportApplyPayload};
use crate::views::tools_view::{BrokenItem, ToolsState};
use raptim_core::{
    commands, data_import, i18n,
    model::{Collection, Entry, Settings, Target},
    paths,
    platform::{self, DiscoveredApp},
};
use std::{
    collections::{HashMap, HashSet},
    ffi::OsStr,
    path::{Path, PathBuf},
    time::{Duration, Instant},
};

pub const UNDO_DURATION: Duration = Duration::from_secs(8);

// =============================================================================
// Discover & Import Software
// =============================================================================

/// Resolves the best writable target category for importing discovered software.
/// Falls back to the first non-linked category when `preferred` is a read-only linked folder.
pub fn resolve_discover_target_category(
    preferred: i64,
    collections: &[Collection],
    settings: &Settings,
) -> Option<i64> {
    if collections
        .iter()
        .any(|c| c.id == preferred && c.parent_id.is_some() && !settings.is_linked_category(c.id))
    {
        return Some(preferred);
    }
    collections
        .iter()
        .find(|c| c.parent_id.is_some() && !settings.is_linked_category(c.id))
        .map(|c| c.id)
}

/// Removes discovered apps whose normalized target already exists in `target_collection`.
pub fn filter_existing_discovered(
    apps: &mut Vec<DiscoveredApp>,
    entries: &[Entry],
    target_collection: i64,
    data_dir: &Path,
) {
    let existing: HashSet<String> = entries
        .iter()
        .filter(|e| e.collection_id == target_collection)
        .map(|e| paths::resolve_for_shell(&e.target, data_dir).duplicate_key())
        .collect();
    apps.retain(|app| {
        let key = paths::resolve_for_shell(&app.target, data_dir).duplicate_key();
        !existing.contains(&key)
    });
}

/// Returns indices into `apps` matching the case-insensitive keyword filter.
pub fn matching_discovered_indices(apps: &[DiscoveredApp], filter: &str) -> Vec<usize> {
    let needle = filter.trim().to_lowercase();
    apps.iter()
        .enumerate()
        .filter_map(|(idx, app)| {
            if needle.is_empty()
                || app.name.to_lowercase().contains(&needle)
                || app.detail.to_lowercase().contains(&needle)
            {
                Some(idx)
            } else {
                None
            }
        })
        .collect()
}

pub fn set_filtered_discovered_checked(
    apps: &[DiscoveredApp],
    checked: &mut [bool],
    filter: &str,
    value: bool,
) {
    for idx in matching_discovered_indices(apps, filter) {
        if let Some(slot) = checked.get_mut(idx) {
            *slot = value;
        }
    }
}

pub fn start_discover_scan(app: &mut CpuiApp) {
    let preferred = if app.tools_state.discover_collection != 0 {
        app.tools_state.discover_collection
    } else {
        app.collection
    };
    let Some(target) = resolve_discover_target_category(preferred, &app.collections, &app.settings)
    else {
        app.status(i18n::t(
            "所有子分类均已关联文件夹，请先新建普通子分类",
            "All subcategories are linked to folders; create a regular category first",
        ));
        close_discover(app);
        return;
    };

    app.tools_state.discover_open = true;
    app.tools_state.discover_loading = true;
    app.tools_state.discover_collection = target;
    app.tools_state.discover_filter.clear();
    app.tools_state.discover_focus_filter = true;
    app.tools_state.discovered.clear();
    app.tools_state.discovered_checked.clear();
    app.tools_state.discover_generation = app.tools_state.discover_generation.wrapping_add(1);
    app.tools_state.discover_init_gen = app.tools_state.discover_generation;
    app.tools_state.discover_filtered_gen = 0;

    let generation = app.tools_state.discover_generation;
    let sink = app.events.clone();
    if !crate::state::spawn_bg("raptim-discover-apps", move || {
        let apps = platform::discover_installed_entries();
        sink.send(AppEvent::DiscoveredAppsReady {
            generation,
            collection_id: target,
            apps,
        });
    }) {
        app.tools_state.discover_loading = false;
    }
}

/// Imports all checked discovered apps into the resolved target category and kicks off
/// background icon extraction (using shortcut `.lnk` icon sources when available).
pub fn import_selected_discovered(app: &mut CpuiApp) {
    if app.tools_state.discovered.is_empty() {
        return;
    }
    let Some(target_collection) = resolve_discover_target_category(
        app.tools_state.discover_collection,
        &app.collections,
        &app.settings,
    ) else {
        app.status(i18n::t(
            "所有子分类均已关联文件夹，请先新建普通子分类",
            "All subcategories are linked to folders; create a regular category first",
        ));
        return;
    };

    let mut new_entries = Vec::new();
    let mut icon_sources: HashMap<String, PathBuf> = HashMap::new();
    for (idx, discovered) in app.tools_state.discovered.iter().enumerate() {
        if !app
            .tools_state
            .discovered_checked
            .get(idx)
            .copied()
            .unwrap_or(false)
        {
            continue;
        }
        let mut target = discovered.target.clone();
        if app.settings.relative_paths
            && let Ok(rel) = paths::convert_target(&target, &app.data_dir, true)
        {
            target = rel;
        }
        if let Some(source) = &discovered.icon_source {
            let key = paths::resolve_for_shell(&target, &app.data_dir).duplicate_key();
            icon_sources.insert(key, source.clone());
        }
        new_entries.push(Entry {
            id: 0,
            collection_id: target_collection,
            name: discovered.name.chars().take(200).collect(),
            aliases: String::new(),
            notes: String::new(),
            target,
            position: 0,
            icon: Vec::new(),
        });
    }

    if new_entries.is_empty() {
        app.status(i18n::t(
            "请先勾选要导入的软件",
            "Select at least one app to import",
        ));
        return;
    }

    match app.store.add_entries(&new_entries) {
        Ok((added, skipped)) => {
            close_discover(app);
            let msg = if i18n::is_en() {
                if skipped > 0 {
                    format!("Imported {added} item(s), skipped {skipped} duplicate(s)")
                } else {
                    format!("Imported {added} app(s)")
                }
            } else if skipped > 0 {
                format!("已导入 {added} 项，跳过 {skipped} 项重复")
            } else {
                format!("已导入 {added} 项软件")
            };
            app.status(msg);
            app.defer_control(move |app, ctrl| {
                app.report_refresh(ctrl);
                let wanted: Vec<(i64, Target, Option<PathBuf>)> = app
                    .entries
                    .iter()
                    .filter(|e| {
                        e.collection_id == target_collection
                            && !app.has_icon.contains(&e.id)
                            && !matches!(
                                e.target,
                                Target::Url { .. }
                                    | Target::SystemAction { .. }
                                    | Target::Keystroke { .. }
                            )
                    })
                    .map(|e| {
                        let key =
                            paths::resolve_for_shell(&e.target, &app.data_dir).duplicate_key();
                        (e.id, e.target.clone(), icon_sources.get(&key).cloned())
                    })
                    .collect();
                app.fill_icons_with_sources(wanted);
            });
        }
        Err(e) => app.status(e),
    }
}

// =============================================================================
// External Launcher Data Import
// =============================================================================

pub fn begin_external_import_pick(app: &mut CpuiApp, source_id: &str) {
    if app.is_data_import_busy() || app.file_dialog_open() {
        return;
    }
    let Some(importer) = data_import::find_importer(source_id) else {
        return;
    };
    let desc = importer.descriptor();
    let source_id_owned = desc.id.to_string();
    let filter_label = i18n::t("配置文件", "Config files").to_string();
    let initial_dir = importer
        .detected_path()
        .and_then(|path| path.parent().map(Path::to_path_buf))
        .filter(|path| path.is_dir());
    let extensions = desc.extensions;
    let generation = app.tools_state.import_generation;

    app.run_file_dialog(
        move || {
            let filters: [(&str, &[&str]); 1] = [(&filter_label, extensions)];
            platform::pick_file_with_filters(initial_dir.as_deref(), &filters)
        },
        move |app, picked| {
            let Some(path) = picked else {
                return;
            };
            if generation != app.tools_state.import_generation || !app.tools_state.import_open {
                return;
            }
            app.tools_state.import_busy_source = Some(source_id_owned.clone());
            let sink = app.events.clone();
            let source_id = source_id_owned.clone();
            let generation = app.tools_state.import_generation;
            if !crate::state::spawn_bg("raptim-parse-import", move || {
                let result =
                    data_import::parse_import_file(&source_id, &path).map_err(|e| e.to_string());
                sink.send(AppEvent::ImportParsed {
                    generation,
                    source_id,
                    path,
                    result,
                });
            }) {
                app.tools_state.import_busy_source = None;
            }
        },
    );
}

pub fn begin_external_import_apply(
    app: &mut CpuiApp,
    source_id: String,
    path: PathBuf,
    data: data_import::ImportedData,
) {
    app.import_task_seq = app.import_task_seq.wrapping_add(1).max(1);
    app.import_apply_inflight = true;
    app.import_apply_start_seq = app.library_mutation_seq;
    let task_id = app.import_task_seq;
    let epoch = app.data_epoch;
    let db_path = app.data_dir.join("raptim.db");
    let relative_base = app.settings.relative_paths.then(|| app.data_dir.clone());
    let group_count = data
        .categories
        .iter()
        .filter(|category| !category.entries.is_empty())
        .count();
    let warnings = data.warnings.len();
    let sink = app.events.clone();
    if !crate::state::spawn_bg("raptim-apply-import", move || {
        let result = data_import::apply_import_in_database(
            &db_path,
            &data,
            data_import::ImportPlacement::SourceGroups,
            relative_base.as_deref(),
        )
        .map(|snapshot| {
            Box::new(ImportApplyPayload {
                snapshot,
                source_id,
                path,
                group_count,
                warnings,
            })
        })
        .map_err(|error| error.to_string());
        sink.send(AppEvent::ImportApplied {
            task_id,
            epoch,
            result,
        });
    }) {
        app.import_apply_inflight = false;
        app.tools_state.import_busy_source = None;
    }
}

pub fn apply_external_import_completion(app: &mut CpuiApp, payload: ImportApplyPayload) -> String {
    let ImportApplyPayload {
        snapshot,
        source_id,
        path,
        group_count,
        warnings,
    } = payload;
    let data_import::ImportSnapshot {
        summary,
        collections,
        entries,
        has_icon,
        dirty_icons,
        all_icons_dirty,
        icon_jobs,
    } = snapshot;
    let entry_count = entries.len();
    if app.library_mutation_seq != app.import_apply_start_seq {
        let _ = app.refresh();
    } else {
        app.apply_library_snapshot(collections, entries, has_icon, dirty_icons, all_icons_dirty);
        let _ = app.store.sync_after_background_snapshot(entry_count);
    }
    if let Some(group_id) = summary.group_id {
        app.group = group_id;
        if let Some(category_id) = summary.first_category_id {
            app.collection = category_id;
        }
        app.rebuild_navigation();
    }
    // Keep bulk import backfill strictly offline-first so dead/intranet URLs cannot stall the
    // background icon thread (explicit local `icon_source` paths are still honored).
    let local_jobs: Vec<(i64, Target, Option<PathBuf>)> = icon_jobs
        .into_iter()
        .filter(|(_, target, source)| {
            source.is_some()
                || !matches!(
                    target,
                    Target::Url { .. } | Target::SystemAction { .. } | Target::Keystroke { .. }
                )
        })
        .collect();
    let loading_icons = !local_jobs.is_empty();
    app.fill_icons_with_sources(local_jobs);
    format_external_import_summary(
        &source_id,
        &path,
        group_count,
        warnings,
        &summary,
        loading_icons,
    )
}

fn format_external_import_summary(
    source_id: &str,
    path: &Path,
    group_count: usize,
    warnings: usize,
    summary: &data_import::ImportSummary,
    loading_icons: bool,
) -> String {
    let source_name = data_import::find_importer(source_id)
        .map(|importer| importer.descriptor().name())
        .unwrap_or(source_id);
    let file_name = path
        .file_name()
        .map(|name| name.to_string_lossy().into_owned())
        .unwrap_or_else(|| source_id.to_string());
    let ignored = warnings + summary.entries_failed;
    let mut message = if i18n::is_en() {
        if summary.entries_added == 0 {
            format!("No new items imported from {source_name} ({file_name})")
        } else {
            format!(
                "Imported {} item(s) from {source_name} ({file_name}) into {group_count} group(s)",
                summary.entries_added
            )
        }
    } else if summary.entries_added == 0 {
        format!("未从 {source_name}（{file_name}）导入新项目")
    } else {
        format!(
            "已从 {source_name}（{file_name}）导入 {} 项到 {group_count} 个分组",
            summary.entries_added
        )
    };
    if summary.entries_skipped > 0 {
        if i18n::is_en() {
            message.push_str(&format!(
                ", skipped {} duplicate(s)",
                summary.entries_skipped
            ));
        } else {
            message.push_str(&format!("，跳过 {} 项重复", summary.entries_skipped));
        }
    }
    if ignored > 0 {
        if i18n::is_en() {
            message.push_str(&format!(", ignored {ignored} invalid record(s)"));
        } else {
            message.push_str(&format!("，忽略 {ignored} 条异常记录"));
        }
    }
    if loading_icons {
        message.push_str(i18n::t(
            "，正在后台补充图标",
            ", loading icons in background",
        ));
    }
    message
}

// =============================================================================
// Broken Items Inspection, Relocate, and 8s Undo
// =============================================================================

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum BrokenReason {
    App,
    Folder,
    File,
}

impl BrokenReason {
    pub fn label(self) -> &'static str {
        match self {
            Self::App => i18n::t("未找到对应的已安装应用", "Installed app not found"),
            Self::Folder => i18n::t("目标文件夹不存在", "Target folder does not exist"),
            Self::File => i18n::t(
                "目标文件或快捷方式不存在",
                "Target file or shortcut does not exist",
            ),
        }
    }
}

/// Checks whether a bare command name (e.g. `notepad` or `cmd.exe`) exists in `PATH`.
pub fn exists_in_path(
    command: &str,
    path_env: Option<&OsStr>,
    pathext_env: Option<&OsStr>,
) -> bool {
    let trimmed = command.trim().trim_matches('"');
    if trimmed.is_empty() || trimmed.contains(['\\', '/', ':']) {
        return false;
    }
    let Some(path_env) = path_env else {
        return false;
    };
    let exts: Vec<String> = pathext_env
        .and_then(|v| v.to_str())
        .map(|s| {
            s.split(';')
                .map(str::trim)
                .filter(|ext| !ext.is_empty())
                .map(str::to_string)
                .collect()
        })
        .filter(|v: &Vec<String>| !v.is_empty())
        .unwrap_or_else(|| vec![".EXE".into(), ".COM".into(), ".BAT".into(), ".CMD".into()]);

    let has_ext = Path::new(trimmed).extension().is_some();
    for dir in std::env::split_paths(path_env) {
        if dir.as_os_str().is_empty() {
            continue;
        }
        let direct = dir.join(trimmed);
        if direct.is_file() {
            return true;
        }
        if !has_ext {
            for ext in &exts {
                let with_ext = dir.join(format!("{trimmed}{ext}"));
                if with_ext.is_file() {
                    return true;
                }
            }
        }
    }
    false
}

/// Pure broken-item classifier: skips `Target::Url`, `Target::SystemAction`, and
/// `Target::Keystroke`; validates `Target::App` against `installed_aumids`, `Target::Folder` as a
/// directory, `Target::Program` as a local file or `PATH` command, and `Target::File`/`Shortcut`
/// as a local file.
pub fn classify_broken_target(
    target: &Target,
    data_dir: &Path,
    installed_aumids: &HashSet<String>,
    path_env: Option<&OsStr>,
    pathext_env: Option<&OsStr>,
) -> Option<BrokenReason> {
    let resolved = paths::resolve_for_shell(target, data_dir);
    match &resolved {
        Target::Url { .. } | Target::SystemAction { .. } | Target::Keystroke { .. } => None,
        Target::App { aumid } => {
            if installed_aumids.contains(&aumid.to_lowercase()) {
                None
            } else {
                Some(BrokenReason::App)
            }
        }
        Target::Folder { path } => {
            if Path::new(path).is_dir() {
                None
            } else {
                Some(BrokenReason::Folder)
            }
        }
        Target::Program { path, .. } => {
            if Path::new(path).is_file() || exists_in_path(target.value(), path_env, pathext_env) {
                None
            } else {
                Some(BrokenReason::File)
            }
        }
        Target::File { path } | Target::Shortcut { path, .. } => {
            if Path::new(path).is_file() {
                None
            } else {
                Some(BrokenReason::File)
            }
        }
    }
}

pub fn start_broken_check(app: &mut CpuiApp) {
    app.tools_state.broken_open = true;
    app.tools_state.broken_started = true;
    app.tools_state.broken_loading = true;
    app.tools_state.broken_items.clear();
    app.tools_state.broken_generation = app.tools_state.broken_generation.wrapping_add(1);
    let generation = app.tools_state.broken_generation;

    let entries: Vec<(i64, String, Target)> = app
        .entries
        .iter()
        .filter(|e| !app.settings.is_linked_category(e.collection_id))
        .map(|e| (e.id, e.name.clone(), e.target.clone()))
        .collect();
    let data_dir = app.data_dir.clone();
    if !app.spawn_callback(
        "raptim-broken-scan",
        move || {
            let needs_apps = entries
                .iter()
                .any(|(_, _, target)| matches!(target, Target::App { .. }));
            let installed: HashSet<String> = if needs_apps {
                platform::installed_apps()
                    .into_iter()
                    .map(|(aumid, _)| aumid.to_lowercase())
                    .collect()
            } else {
                HashSet::new()
            };
            let path_env = std::env::var_os("PATH");
            let pathext_env = std::env::var_os("PATHEXT");

            let mut found = Vec::new();
            for (id, name, target) in entries {
                if let Some(reason) = classify_broken_target(
                    &target,
                    &data_dir,
                    &installed,
                    path_env.as_deref(),
                    pathext_env.as_deref(),
                ) {
                    found.push(BrokenItem {
                        id,
                        name,
                        target: target.value().to_string(),
                        reason: reason.label().to_string(),
                        relocatable: target.relocatable(),
                    });
                }
            }
            found
        },
        move |app, found| {
            if app.tools_state.broken_open && app.tools_state.broken_generation == generation {
                app.tools_state.broken_items = found;
                app.tools_state.broken_loading = false;
            }
        },
    ) {
        app.tools_state.broken_loading = false;
    }
}

/// Opens a native file or folder picker to relocate a broken item, keeping `arguments`,
/// `working_dir`, `show`, and `elevated` intact and clearing the old cached icon.
pub fn relocate_broken_item(app: &mut CpuiApp, id: i64) {
    if app.editor_state.open && app.editor_state.editing_id == id {
        app.status(i18n::t(
            "请先关闭此项目的编辑窗口",
            "Close the editor for this item first",
        ));
        return;
    }
    let Some(original) = app.entries.iter().find(|e| e.id == id).cloned() else {
        app.tools_state.broken_items.retain(|item| item.id != id);
        return;
    };
    if !original.target.relocatable() {
        return;
    }
    let is_folder = matches!(original.target, Target::Folder { .. });
    app.run_file_dialog(
        move || {
            if is_folder {
                platform::pick_folder()
            } else {
                platform::pick_file(None)
            }
        },
        move |app, picked| {
            let Some(path) = picked else {
                return;
            };
            if app.editor_state.open && app.editor_state.editing_id == id {
                app.status(i18n::t(
                    "请先关闭此项目的编辑窗口",
                    "Close the editor for this item first",
                ));
                return;
            }
            let Some(current) = app.entries.iter().find(|e| e.id == id).cloned() else {
                app.tools_state.broken_items.retain(|item| item.id != id);
                return;
            };
            let new_path = path.to_string_lossy().into_owned();
            let mut updated = current.clone();
            match current.target.with_path(&new_path) {
                Ok(mut target) => {
                    if app.settings.relative_paths
                        && let Ok(rel) = paths::convert_target(&target, &app.data_dir, true)
                    {
                        target = rel;
                    }
                    updated.target = target;
                }
                Err(e) => {
                    app.status(e);
                    return;
                }
            }
            match app.store.relocate_entry_checked(&updated, &current) {
                Ok(()) => {
                    let target = updated.target.clone();
                    app.tools_state.broken_items.retain(|item| item.id != id);
                    app.status(i18n::t("已重新定位目标", "Target relocated"));
                    app.defer_control(move |app, ctrl| {
                        app.report_refresh(ctrl);
                        app.fill_icons(vec![(id, target)]);
                    });
                }
                Err(e) => app.status(e),
            }
        },
    );
}

pub fn remove_broken_item(app: &mut CpuiApp, id: i64) {
    let Some(item) = app
        .tools_state
        .broken_items
        .iter()
        .find(|item| item.id == id)
        .cloned()
    else {
        return;
    };
    if !app.entries.iter().any(|entry| {
        entry.id == id && entry.name == item.name && entry.target.value() == item.target
    }) {
        app.tools_state.broken_items.retain(|b| b.id != id);
        app.status(i18n::t(
            "项目已变化，请重新检查失效项目",
            "The item changed. Check for broken items again.",
        ));
        return;
    }
    if app.editor_state.open && app.editor_state.editing_id == id {
        app.status(i18n::t(
            "请先关闭此项目的编辑窗口",
            "Close the editor window for this item first",
        ));
        return;
    }
    if let Err(e) = app.store.remove_with_undo(&[id]) {
        app.status(e);
        return;
    }
    app.tools_state.broken_items.retain(|b| b.id != id);
    app.main_view.undo_toast = Default::default();
    app.tools_state.undo_count = 1;
    app.tools_state.undo_error.clear();
    app.tools_state.undo_expires_at = Some(Instant::now() + UNDO_DURATION);
    if app.main_view.selected_id == id {
        app.main_view.selected_id = 0;
    }
    app.defer_control(|app, ctrl| {
        app.report_refresh(ctrl);
    });
}

pub fn undo_broken_removal(app: &mut CpuiApp) {
    match app.store.undo_removal() {
        Ok(()) => {
            app.tools_state.undo_count = 0;
            app.tools_state.undo_error.clear();
            app.tools_state.undo_expires_at = None;
            app.defer_control(|app, ctrl| {
                app.report_refresh(ctrl);
                if app.tools_state.broken_open {
                    start_broken_check(app);
                }
            });
        }
        Err(e) => {
            app.tools_state.undo_error = e.to_string();
        }
    }
}

pub fn expire_broken_undo(app: &mut CpuiApp) {
    if app.tools_state.undo_count > 0 || app.tools_state.undo_expires_at.is_some() {
        app.tools_state.undo_count = 0;
        app.tools_state.undo_error.clear();
        app.tools_state.undo_expires_at = None;
        let _ = app.store.discard_undo();
    }
}

// =============================================================================
// Batch Path Conversion & Tri-State Group/Category Tree
// =============================================================================

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum TriState {
    Unchecked,
    Indeterminate,
    Checked,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ConversionGroupNode {
    pub id: i64,
    pub name: String,
    pub state: TriState,
    pub expanded: bool,
    pub children: Vec<(i64, String, bool)>,
}

/// Builds the expandable Group/Category tri-state tree, excluding read-only linked categories.
pub fn build_conversion_tree(
    collections: &[Collection],
    settings: &Settings,
    selected: &HashSet<i64>,
    expanded: &HashSet<i64>,
) -> Vec<ConversionGroupNode> {
    let mut nodes = Vec::new();
    for group in collections.iter().filter(|c| c.parent_id.is_none()) {
        let children: Vec<(i64, String, bool)> = collections
            .iter()
            .filter(|c| c.parent_id == Some(group.id) && !settings.is_linked_category(c.id))
            .map(|c| (c.id, c.name.clone(), selected.contains(&c.id)))
            .collect();
        if children.is_empty() {
            continue;
        }
        let checked_count = children.iter().filter(|(_, _, c)| *c).count();
        let state = if checked_count == 0 {
            TriState::Unchecked
        } else if checked_count == children.len() {
            TriState::Checked
        } else {
            TriState::Indeterminate
        };
        nodes.push(ConversionGroupNode {
            id: group.id,
            name: group.name.clone(),
            state,
            expanded: expanded.contains(&group.id),
            children,
        });
    }
    nodes
}

/// Toggles all writable child categories of `group_id`.
/// Clicking an unchecked or indeterminate group checks all children; clicking a fully checked group
/// unchecks all children.
pub fn toggle_conversion_group(
    selected: &mut HashSet<i64>,
    collections: &[Collection],
    settings: &Settings,
    group_id: i64,
) {
    let child_ids: Vec<i64> = collections
        .iter()
        .filter(|c| c.parent_id == Some(group_id) && !settings.is_linked_category(c.id))
        .map(|c| c.id)
        .collect();
    if child_ids.is_empty() {
        return;
    }
    let all_selected = child_ids.iter().all(|id| selected.contains(id));
    if all_selected {
        for id in child_ids {
            selected.remove(&id);
        }
    } else {
        for id in child_ids {
            selected.insert(id);
        }
    }
}

pub fn toggle_conversion_category(
    selected: &mut HashSet<i64>,
    settings: &Settings,
    category_id: i64,
) {
    if settings.is_linked_category(category_id) {
        return;
    }
    if !selected.remove(&category_id) {
        selected.insert(category_id);
    }
}

pub fn set_all_conversion_scope(
    selected: &mut HashSet<i64>,
    collections: &[Collection],
    settings: &Settings,
    check_all: bool,
) {
    selected.clear();
    if check_all {
        for col in collections {
            if col.parent_id.is_some() && !settings.is_linked_category(col.id) {
                selected.insert(col.id);
            }
        }
    }
}

pub fn init_conversion_session(app: &mut CpuiApp) {
    if app.editor_state.open {
        app.status(i18n::t("请先完成项目编辑", "Finish editing the item first"));
        close_conversion(app);
        return;
    }
    app.tools_state.conversion_scope = app
        .current_scope()
        .into_iter()
        .filter(|id| !app.settings.is_linked_category(*id))
        .collect();
    app.tools_state.conversion_expanded = app
        .collections
        .iter()
        .filter(|c| c.parent_id.is_none())
        .map(|c| c.id)
        .collect();
    app.tools_state.conversion_status.clear();
    app.tools_state.conversion_initialized = true;
    recompute_conversion_preview(app);
}

pub fn recompute_conversion_preview(app: &mut CpuiApp) {
    let preview = commands::conversion_preview(
        &app.entries,
        &app.tools_state.conversion_scope,
        &app.data_dir,
        app.tools_state.conversion_relative,
    );
    app.tools_state.conversion_preview = Some(preview);
}

pub fn apply_conversion(app: &mut CpuiApp) {
    if app.importing || app.is_data_import_busy() || app.editor_state.open {
        app.tools_state.conversion_status = i18n::t(
            "请先完成收录、导入或项目编辑",
            "Finish importing or editing first",
        )
        .into();
        return;
    }
    let old = app.tools_state.conversion_preview.clone();
    if let Err(e) = app.refresh() {
        app.tools_state.conversion_status = e.to_string();
        return;
    }
    recompute_conversion_preview(app);
    if old != app.tools_state.conversion_preview {
        app.tools_state.conversion_status = i18n::t(
            "数据已变化，预览已更新，请核对后重新转换",
            "Data changed and preview updated; review before converting",
        )
        .into();
        return;
    }
    let Some(preview) = app.tools_state.conversion_preview.clone() else {
        return;
    };
    if preview.entries.is_empty() {
        return;
    }
    match app
        .store
        .update_targets_checked(&preview.entries, &preview.selected)
    {
        Ok(()) => {
            let converted = preview.entries.len();
            let skipped = preview.skipped.len();
            let _ = app.refresh();
            recompute_conversion_preview(app);
            app.tools_state.conversion_status = if i18n::is_en() {
                format!("Converted {converted} item(s), skipped {skipped} item(s)")
            } else {
                format!("已转换 {converted} 项，跳过 {skipped} 项")
            };
            app.defer_control(|app, ctrl| {
                app.report_refresh(ctrl);
            });
        }
        Err(e) => {
            app.tools_state.conversion_status = e.to_string();
        }
    }
}

// =============================================================================
// Buffer Cleanup on Close
// =============================================================================

pub fn clear_discover_buffers(state: &mut ToolsState) {
    state.discover_open = false;
    state.discover_loading = false;
    state.discover_collection = 0;
    state.discover_generation = state.discover_generation.wrapping_add(1);
    state.discover_init_gen = 0;
    state.discover_filtered_gen = 0;
    state.discover_filter.clear();
    state.discover_filter.shrink_to_fit();
    state.discovered.clear();
    state.discovered.shrink_to_fit();
    state.discovered_checked.clear();
    state.discovered_checked.shrink_to_fit();
    state.discover_focus_filter = false;
}

pub fn clear_broken_buffers(state: &mut ToolsState) {
    state.broken_open = false;
    state.broken_loading = false;
    state.broken_started = false;
    state.broken_generation = state.broken_generation.wrapping_add(1);
    state.broken_items.clear();
    state.broken_items.shrink_to_fit();
    state.undo_count = 0;
    state.undo_error.clear();
    state.undo_expires_at = None;
}

pub fn clear_conversion_buffers(state: &mut ToolsState) {
    state.conversion_open = false;
    state.conversion_initialized = false;
    state.conversion_preview = None;
    state.conversion_scope.clear();
    state.conversion_scope.shrink_to_fit();
    state.conversion_expanded.clear();
    state.conversion_expanded.shrink_to_fit();
    state.conversion_status.clear();
    state.conversion_status.shrink_to_fit();
}

pub fn clear_import_buffers(state: &mut ToolsState) {
    state.import_open = false;
    state.import_busy_source = None;
    state.import_generation = state.import_generation.wrapping_add(1);
    state.import_detected_paths.clear();
    state.import_detected_paths.shrink_to_fit();
}

pub fn close_discover(app: &mut CpuiApp) {
    clear_discover_buffers(&mut app.tools_state);
}

pub fn close_broken(app: &mut CpuiApp) {
    expire_broken_undo(app);
    clear_broken_buffers(&mut app.tools_state);
}

pub fn close_conversion(app: &mut CpuiApp) {
    clear_conversion_buffers(&mut app.tools_state);
}

pub fn close_import(app: &mut CpuiApp) {
    clear_import_buffers(&mut app.tools_state);
}

pub fn close_all_and_cleanup(app: &mut CpuiApp) {
    close_discover(app);
    close_broken(app);
    close_conversion(app);
    if !app.is_data_import_busy() && !app.file_dialog_open() {
        close_import(app);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use raptim_core::model::{LinkedFolder, ShowMode, SystemAction};

    fn sample_collections() -> Vec<Collection> {
        vec![
            Collection {
                id: 1,
                parent_id: None,
                name: "Work".into(),
                position: 0,
            },
            Collection {
                id: 10,
                parent_id: Some(1),
                name: "Editors".into(),
                position: 0,
            },
            Collection {
                id: 11,
                parent_id: Some(1),
                name: "Terminals".into(),
                position: 1,
            },
            Collection {
                id: 12,
                parent_id: Some(1),
                name: "Linked Mirror".into(),
                position: 2,
            },
            Collection {
                id: 2,
                parent_id: None,
                name: "Media".into(),
                position: 1,
            },
            Collection {
                id: 20,
                parent_id: Some(2),
                name: "Players".into(),
                position: 0,
            },
        ]
    }

    #[test]
    fn tri_state_tree_selection_tracks_unchecked_partial_checked_and_skips_linked() {
        let cols = sample_collections();
        let settings = Settings {
            linked_folders: vec![LinkedFolder {
                collection_id: 12,
                path: r"C:\Mirror".into(),
            }],
            ..Settings::default()
        };
        let expanded: HashSet<i64> = [1, 2].into_iter().collect();
        let mut selected = HashSet::new();

        // Initially unchecked, linked category 12 excluded from group 1.
        let tree = build_conversion_tree(&cols, &settings, &selected, &expanded);
        assert_eq!(tree.len(), 2);
        assert_eq!(tree[0].state, TriState::Unchecked);
        assert_eq!(tree[0].children.len(), 2);
        assert!(tree[0].children.iter().all(|(id, _, _)| *id != 12));

        // Selecting one child puts group 1 into Indeterminate state.
        toggle_conversion_category(&mut selected, &settings, 10);
        let tree = build_conversion_tree(&cols, &settings, &selected, &expanded);
        assert_eq!(tree[0].state, TriState::Indeterminate);

        // Attempting to toggle a linked category is a no-op.
        toggle_conversion_category(&mut selected, &settings, 12);
        assert!(!selected.contains(&12));

        // Clicking indeterminate group selects all non-linked children -> Checked.
        toggle_conversion_group(&mut selected, &cols, &settings, 1);
        assert!(selected.contains(&10) && selected.contains(&11));
        assert!(!selected.contains(&12));
        let tree = build_conversion_tree(&cols, &settings, &selected, &expanded);
        assert_eq!(tree[0].state, TriState::Checked);

        // Clicking fully checked group unchecks all children -> Unchecked.
        toggle_conversion_group(&mut selected, &cols, &settings, 1);
        assert!(!selected.contains(&10) && !selected.contains(&11));
        let tree = build_conversion_tree(&cols, &settings, &selected, &expanded);
        assert_eq!(tree[0].state, TriState::Unchecked);

        // Select All / Clear cover all writable categories across groups.
        set_all_conversion_scope(&mut selected, &cols, &settings, true);
        assert_eq!(selected, [10, 11, 20].into_iter().collect());
        set_all_conversion_scope(&mut selected, &cols, &settings, false);
        assert!(selected.is_empty());
    }

    #[test]
    fn broken_item_classification_skips_urls_and_verifies_files_folders_path_and_aumids() {
        let dir = tempfile::tempdir().unwrap();
        let data_dir = dir.path();
        let existing_file = data_dir.join("tool.exe");
        std::fs::write(&existing_file, b"stub").unwrap();
        let sub_dir = data_dir.join("sub");
        std::fs::create_dir(&sub_dir).unwrap();
        let path_cmd_dir = data_dir.join("bin");
        std::fs::create_dir(&path_cmd_dir).unwrap();
        std::fs::write(path_cmd_dir.join("mycmd.EXE"), b"stub").unwrap();

        let installed: HashSet<String> = ["microsoft.windowscalculator_8wekyb3d8bbwe!app".into()]
            .into_iter()
            .collect();
        let path_env = path_cmd_dir.as_os_str();
        let pathext = OsStr::new(".EXE;.BAT");

        // URLs, SystemActions, and Keystrokes are always skipped.
        assert_eq!(
            classify_broken_target(
                &Target::Url {
                    url: "https://example.invalid".into()
                },
                data_dir,
                &installed,
                Some(path_env),
                Some(pathext),
            ),
            None
        );
        assert_eq!(
            classify_broken_target(
                &Target::SystemAction {
                    action: SystemAction::LockScreen
                },
                data_dir,
                &installed,
                Some(path_env),
                Some(pathext),
            ),
            None
        );
        assert_eq!(
            classify_broken_target(
                &Target::Keystroke {
                    keys: "Win+D".into()
                },
                data_dir,
                &installed,
                Some(path_env),
                Some(pathext),
            ),
            None
        );

        // Existing relative file & folder pass; missing ones are classified accurately.
        assert_eq!(
            classify_broken_target(
                &Target::File {
                    path: r".\tool.exe".into()
                },
                data_dir,
                &installed,
                Some(path_env),
                Some(pathext),
            ),
            None
        );
        assert_eq!(
            classify_broken_target(
                &Target::File {
                    path: r".\missing.txt".into()
                },
                data_dir,
                &installed,
                Some(path_env),
                Some(pathext),
            ),
            Some(BrokenReason::File)
        );
        assert_eq!(
            classify_broken_target(
                &Target::Folder {
                    path: r".\sub".into()
                },
                data_dir,
                &installed,
                Some(path_env),
                Some(pathext),
            ),
            None
        );
        assert_eq!(
            classify_broken_target(
                &Target::Folder {
                    path: r".\no_such_dir".into()
                },
                data_dir,
                &installed,
                Some(path_env),
                Some(pathext),
            ),
            Some(BrokenReason::Folder)
        );

        // Bare PATH command resolves via PATH + PATHEXT.
        assert_eq!(
            classify_broken_target(
                &Target::Program {
                    path: "mycmd".into(),
                    arguments: String::new(),
                    working_dir: String::new(),
                    elevated: false,
                    show: ShowMode::Normal,
                },
                data_dir,
                &installed,
                Some(path_env),
                Some(pathext),
            ),
            None
        );
        assert_eq!(
            classify_broken_target(
                &Target::Program {
                    path: "no_such_cmd".into(),
                    arguments: String::new(),
                    working_dir: String::new(),
                    elevated: false,
                    show: ShowMode::Normal,
                },
                data_dir,
                &installed,
                Some(path_env),
                Some(pathext),
            ),
            Some(BrokenReason::File)
        );

        // Packaged App AUMID check is case-insensitive.
        assert_eq!(
            classify_broken_target(
                &Target::App {
                    aumid: "Microsoft.WindowsCalculator_8wekyb3d8bbwe!App".into()
                },
                data_dir,
                &installed,
                Some(path_env),
                Some(pathext),
            ),
            None
        );
        assert_eq!(
            classify_broken_target(
                &Target::App {
                    aumid: "Missing.App_1.0!Entry".into()
                },
                data_dir,
                &installed,
                Some(path_env),
                Some(pathext),
            ),
            Some(BrokenReason::App)
        );
    }

    #[test]
    fn discover_filter_excludes_existing_targets_and_matches_keywords() {
        let base = Path::new(r"C:\Portable\Raptim");
        let existing_entries = vec![Entry {
            id: 1,
            collection_id: 10,
            name: "Existing".into(),
            aliases: String::new(),
            notes: String::new(),
            target: Target::File {
                path: r".\Tools\app.exe".into(),
            },
            position: 0,
            icon: vec![],
        }];
        let mut discovered = vec![
            DiscoveredApp {
                name: "Existing App".into(),
                detail: r"C:\Portable\Raptim\Tools\app.exe".into(),
                target: Target::File {
                    path: r"C:\Portable\Raptim\Tools\app.exe".into(),
                },
                icon_source: None,
            },
            DiscoveredApp {
                name: "RustRover".into(),
                detail: r"C:\Apps\RustRover\bin\rustrover64.exe".into(),
                target: Target::File {
                    path: r"C:\Apps\RustRover\bin\rustrover64.exe".into(),
                },
                icon_source: None,
            },
            DiscoveredApp {
                name: "Calculator".into(),
                detail: "Microsoft.WindowsCalculator!App".into(),
                target: Target::App {
                    aumid: "Microsoft.WindowsCalculator!App".into(),
                },
                icon_source: None,
            },
        ];

        filter_existing_discovered(&mut discovered, &existing_entries, 10, base);
        assert_eq!(discovered.len(), 2);
        assert_eq!(matching_discovered_indices(&discovered, "rust"), vec![0]);
        assert_eq!(matching_discovered_indices(&discovered, "calc"), vec![1]);

        let mut checked = vec![false; discovered.len()];
        set_filtered_discovered_checked(&discovered, &mut checked, "rust", true);
        assert_eq!(checked, vec![true, false]);
    }

    #[test]
    fn buffer_cleanup_clears_all_tool_overlay_buffers_and_generations() {
        let mut state = ToolsState {
            discover_open: true,
            discover_loading: true,
            discover_filter: "code".into(),
            discovered: vec![DiscoveredApp {
                name: "VS Code".into(),
                detail: r"C:\Code\Code.exe".into(),
                target: Target::File {
                    path: r"C:\Code\Code.exe".into(),
                },
                icon_source: None,
            }],
            discovered_checked: vec![true],
            discover_generation: 3,
            broken_open: true,
            broken_loading: false,
            broken_started: true,
            broken_items: vec![BrokenItem {
                id: 5,
                name: "Old".into(),
                target: r"C:\missing.exe".into(),
                reason: "Missing".into(),
                relocatable: true,
            }],
            broken_generation: 7,
            undo_count: 1,
            undo_expires_at: Some(Instant::now() + UNDO_DURATION),
            conversion_open: true,
            conversion_initialized: true,
            conversion_scope: [10, 11].into_iter().collect(),
            conversion_expanded: [1].into_iter().collect(),
            conversion_status: "Converted 2".into(),
            ..Default::default()
        };

        clear_discover_buffers(&mut state);
        assert!(!state.discover_open);
        assert!(state.discovered.is_empty());
        assert!(state.discovered_checked.is_empty());
        assert!(state.discover_filter.is_empty());
        assert_eq!(state.discover_generation, 4);

        clear_broken_buffers(&mut state);
        assert!(!state.broken_open);
        assert!(!state.broken_started);
        assert!(state.broken_items.is_empty());
        assert_eq!(state.undo_count, 0);
        assert!(state.undo_expires_at.is_none());
        assert_eq!(state.broken_generation, 8);

        clear_conversion_buffers(&mut state);
        assert!(!state.conversion_open);
        assert!(!state.conversion_initialized);
        assert!(state.conversion_preview.is_none());
        assert!(state.conversion_scope.is_empty());
        assert!(state.conversion_expanded.is_empty());
        assert!(state.conversion_status.is_empty());
        assert!(!state.any_open());
    }

    #[test]
    fn relocate_preserves_program_metadata_clears_old_icon_and_undo_restores_removed() {
        let dir = tempfile::tempdir().unwrap();
        let db = dir.path().join("raptim.db");
        let mut store = raptim_core::storage::Store::open(&db).unwrap();
        store.ensure_categories().unwrap();
        let cols = store.collections().unwrap();
        let cat_id = cols.iter().find(|c| c.parent_id.is_some()).unwrap().id;

        let original = Entry {
            id: 0,
            collection_id: cat_id,
            name: "Editor".into(),
            aliases: "ed".into(),
            notes: "note".into(),
            target: Target::Program {
                path: r"C:\Old\editor.exe".into(),
                arguments: "--wait".into(),
                working_dir: r"C:\Work".into(),
                elevated: true,
                show: ShowMode::Maximized,
            },
            position: 0,
            icon: vec![1, 2, 3, 4],
        };
        let id = store.save_entry(&original).unwrap();
        let saved = store
            .entries()
            .unwrap()
            .into_iter()
            .find(|e| e.id == id)
            .unwrap();
        assert_eq!(store.icon_bytes(id).unwrap(), vec![1, 2, 3, 4]);

        let mut relocated = saved.clone();
        relocated.target = saved.target.with_path(r"C:\New\editor.exe").unwrap();
        store.relocate_entry_checked(&relocated, &saved).unwrap();

        let after = store
            .entries()
            .unwrap()
            .into_iter()
            .find(|e| e.id == id)
            .unwrap();
        assert_eq!(
            after.target,
            Target::Program {
                path: r"C:\New\editor.exe".into(),
                arguments: "--wait".into(),
                working_dir: r"C:\Work".into(),
                elevated: true,
                show: ShowMode::Maximized,
            }
        );
        assert!(
            store.icon_bytes(id).unwrap().is_empty(),
            "relocate_entry_checked must clear stale cached icon"
        );

        // Remove with undo and verify restoration.
        store.remove_with_undo(&[id]).unwrap();
        assert!(store.entries().unwrap().is_empty());
        store.undo_removal().unwrap();
        assert_eq!(store.entries().unwrap().len(), 1);
    }

    #[test]
    fn batch_conversion_preview_converts_same_drive_skips_cross_drive_and_applies_checked() {
        let dir = tempfile::tempdir().unwrap();
        let base = dir.path();
        let db = base.join("raptim.db");
        let mut store = raptim_core::storage::Store::open(&db).unwrap();
        store.ensure_categories().unwrap();
        let cols = store.collections().unwrap();
        let cat_id = cols.iter().find(|c| c.parent_id.is_some()).unwrap().id;

        let same_drive = base.join("tools").join("app.exe");
        let same_drive_str = same_drive.to_string_lossy().into_owned();
        let other_drive = if same_drive_str.to_ascii_uppercase().starts_with("Z:") {
            r"Y:\External\other.exe"
        } else {
            r"Z:\External\other.exe"
        };

        let id1 = store
            .save_entry(&Entry {
                id: 0,
                collection_id: cat_id,
                name: "LocalApp".into(),
                aliases: String::new(),
                notes: String::new(),
                target: Target::File {
                    path: same_drive_str,
                },
                position: 0,
                icon: vec![],
            })
            .unwrap();
        let _id2 = store
            .save_entry(&Entry {
                id: 0,
                collection_id: cat_id,
                name: "OtherDrive".into(),
                aliases: String::new(),
                notes: String::new(),
                target: Target::File {
                    path: other_drive.into(),
                },
                position: 1,
                icon: vec![],
            })
            .unwrap();

        let entries = store.entries().unwrap();
        let scope: HashSet<i64> = [cat_id].into_iter().collect();
        let preview = commands::conversion_preview(&entries, &scope, base, true);
        assert_eq!(preview.entries.len(), 1);
        assert_eq!(preview.entries[0].id, id1);
        assert_eq!(preview.entries[0].target.value(), r".\tools\app.exe");
        assert_eq!(preview.skipped.len(), 1);

        store
            .update_targets_checked(&preview.entries, &preview.selected)
            .unwrap();
        let refreshed = store.entries().unwrap();
        let updated = refreshed.iter().find(|e| e.id == id1).unwrap();
        assert_eq!(updated.target.value(), r".\tools\app.exe");
    }

    #[test]
    fn clear_discover_buffers_resets_collection_and_preferred_target_is_preserved() {
        let cols = sample_collections();
        let settings = Settings {
            linked_folders: vec![LinkedFolder {
                collection_id: 12,
                path: r"C:\Mirror".into(),
            }],
            ..Settings::default()
        };

        let mut state = ToolsState {
            discover_open: true,
            discover_collection: 11,
            discover_filter: "code".into(),
            ..Default::default()
        };
        clear_discover_buffers(&mut state);
        assert!(!state.discover_open);
        assert_eq!(
            state.discover_collection, 0,
            "closing Discover must reset discover_collection to avoid stale targets on reopen"
        );

        // When discover_collection is nonzero and writable (e.g. opened from a Waterfall
        // category other than `app.collection`), Rescan preserves it; if linked/invalid it
        // falls back to the first writable category (10).
        assert_eq!(
            resolve_discover_target_category(11, &cols, &settings),
            Some(11)
        );
        assert_eq!(
            resolve_discover_target_category(12, &cols, &settings),
            Some(10)
        );
        assert_eq!(
            resolve_discover_target_category(0, &cols, &settings),
            Some(10)
        );
    }
}
