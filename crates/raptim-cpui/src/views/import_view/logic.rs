//! Background parse dispatch and native file picker for the import window.

use crate::state::{AppEvent, CpuiApp, ImportApplyPayload};
use raptim_core::{data_import, i18n, platform};
use std::path::{Path, PathBuf};

/// Opens the native file picker for `source_id`, then parses the selected file off the UI thread.
pub fn begin_file_pick(app: &mut CpuiApp, source_id: &str) {
    if app.import_state.is_busy() || app.file_dialog_open() {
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
    let generation = app.import_state.generation;

    app.run_file_dialog(
        move || {
            let filters: [(&str, &[&str]); 1] = [(&filter_label, extensions)];
            platform::pick_file_with_filters(initial_dir.as_deref(), &filters)
        },
        move |app, picked| {
            let Some(path) = picked else {
                return;
            };
            if generation != app.import_state.generation || !app.import_state.open {
                return;
            }
            app.import_state.busy_source = Some(source_id_owned.clone());
            let sink = app.events.clone();
            let source_id = source_id_owned.clone();
            let generation = app.import_state.generation;
            std::thread::spawn(move || {
                let result =
                    data_import::parse_import_file(&source_id, &path).map_err(|e| e.to_string());
                sink.send(AppEvent::ImportParsed {
                    generation,
                    source_id,
                    path,
                    result,
                });
            });
        },
    );
}

/// Decodes each importer's bundled launcher icon once into a `cpui::Bitmap`, so the source list
/// shows the launcher's own icon even when the launcher is not installed on this machine.
pub fn ensure_importer_icons(app: &mut CpuiApp) {
    for importer in data_import::importers() {
        let desc = importer.descriptor();
        if app.import_state.importer_icons.contains_key(desc.id) || desc.icon_png.is_empty() {
            continue;
        }
        if let Some(bitmap) = crate::icons::display_bitmap(desc.icon_png) {
            app.import_state
                .importer_icons
                .insert(desc.id.to_string(), bitmap);
        }
    }
}

/// Schedules the database apply of a parsed import on a background thread. The UI thread never
/// touches SQLite for the import: the worker opens its own writer connection, applies the
/// transaction, and sends back an in-memory snapshot.
pub fn begin_import_apply(
    app: &mut CpuiApp,
    source_id: String,
    path: PathBuf,
    data: data_import::ImportedData,
) {
    app.import_task_seq = app.import_task_seq.wrapping_add(1).max(1);
    let task_id = app.import_task_seq;
    let db_path = app.data_dir.join("raptim.db");
    let relative_base = app.settings.relative_paths.then(|| app.data_dir.clone());
    let group_count = data
        .categories
        .iter()
        .filter(|category| !category.entries.is_empty())
        .count();
    let warnings = data.warnings.len();
    let sink = app.events.clone();
    std::thread::spawn(move || {
        let result = data_import::apply_import_in_database(
            &db_path,
            &data,
            data_import::ImportPlacement::SourceGroups,
            relative_base.as_deref(),
        )
        .map(|snapshot| ImportApplyPayload {
            snapshot,
            source_id,
            path,
            group_count,
            warnings,
        })
        .map_err(|error| error.to_string());
        sink.send(AppEvent::ImportApplied { task_id, result });
    });
}

/// Applies the background snapshot to the in-memory UI state (no database access), selects the
/// imported group, kicks off background icon extraction and returns the toast message.
pub fn apply_import_completion(app: &mut CpuiApp, payload: ImportApplyPayload) -> String {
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
    app.apply_library_snapshot(collections, entries, has_icon, dirty_icons, all_icons_dirty);
    if let Some(group_id) = summary.group_id {
        app.group = group_id;
        if let Some(category_id) = summary.first_category_id {
            app.collection = category_id;
        }
        app.rebuild_navigation();
    }
    app.fill_icons_with_sources(icon_jobs);
    format_summary(&source_id, &path, group_count, warnings, &summary)
}

fn format_summary(
    source_id: &str,
    path: &Path,
    group_count: usize,
    warnings: usize,
    summary: &data_import::ImportSummary,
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
    let title = if i18n::is_en() {
        if summary.entries_added == 0 {
            "Nothing imported".to_string()
        } else {
            format!("Imported {} item(s)", summary.entries_added)
        }
    } else if summary.entries_added == 0 {
        "未导入新项目".to_string()
    } else {
        format!("已导入 {} 个项目", summary.entries_added)
    };
    format!("{title}\n{message}")
}
