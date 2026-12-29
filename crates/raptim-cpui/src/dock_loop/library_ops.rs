//! Library snapshot hydration, search index synchronization, visible icon pre-decoding,
//! background offline icon backfill, entry execution, OLE external drop, and linked-folder sync.

use super::{linked_sync_matches, step_category_in_group};
use crate::shell;
use crate::state::{
    AppEvent, CpuiApp, EntryAction, EventSink, LinkedFolderOp, MAIN_DEFAULT_LOGICAL, ViewChange,
    spawn_bg,
};
use cpui::AppControl;
use raptim_core::{
    i18n,
    icons::{self, IconKey},
    importing::{self, ExternalDrop, ScannedFolder},
    launch::Failure,
    model::{Collection, Entry, Error, LayoutMode, Result, Target},
    paths,
    platform::{self, NativeSignal, drop_target::DropEvent},
    policy::{Protection, ShowSource},
    session::SearchScope,
    storage::Store,
};
use std::{
    collections::{HashMap, HashSet},
    path::PathBuf,
    sync::{Arc, atomic::Ordering},
    time::{Duration, Instant},
};

fn flush_icon_batch(
    writer: &mut Option<Store>,
    db_path: &std::path::Path,
    sink: &EventSink,
    epoch: u64,
    epoch_atomic: &std::sync::atomic::AtomicU64,
    batch: &mut Vec<(i64, Target, Vec<u8>)>,
) -> bool {
    if batch.is_empty() {
        return epoch_atomic.load(Ordering::Acquire) == epoch;
    }
    if epoch_atomic.load(Ordering::Acquire) != epoch {
        batch.clear();
        return false;
    }
    if writer.is_none()
        && let Ok(store) = Store::open_background_writer(db_path)
    {
        *writer = Some(store);
    }
    let mut icons = Vec::new();
    if let Some(store) = writer.as_mut() {
        match store.save_icons_batch_checked(batch) {
            Ok(updated_ids) => {
                if !updated_ids.is_empty() {
                    let updated: HashSet<i64> = updated_ids.into_iter().collect();
                    icons = std::mem::take(batch)
                        .into_iter()
                        .filter_map(|(id, target, icon)| {
                            updated
                                .contains(&id)
                                .then(|| (id, target.duplicate_key(), icon))
                        })
                        .collect();
                } else {
                    batch.clear();
                }
            }
            Err(_) => {
                *writer = None;
                batch.clear();
            }
        }
    } else {
        batch.clear();
    }
    if epoch_atomic.load(Ordering::Acquire) != epoch {
        return false;
    }
    if !icons.is_empty() {
        sink.send(AppEvent::BatchIconsReady { epoch, icons });
    }
    true
}

impl CpuiApp {
    pub fn install_external_drop(&mut self, app: &AppControl<'_>) {
        if self.external_drop.is_some() {
            return;
        }
        let hwnd = self.main_hwnd(app);
        if hwnd == 0 {
            return;
        }
        let sink = self.events.clone();
        match shell::register_drop_target(hwnd, move |event, files| match event {
            DropEvent::Hover(x, y) => sink.send(AppEvent::ExternalDropHover { x, y, files }),
            DropEvent::Leave => sink.send(AppEvent::ExternalDropLeave),
            DropEvent::Data(value, x, y) => {
                sink.send(AppEvent::ExternalDropHover { x, y, files });
                sink.send(AppEvent::ExternalDrop(value));
            }
        }) {
            Ok(registration) => self.external_drop = Some(registration),
            Err(e) => self.status(format!(
                "{}: {e}",
                i18n::t("外部拖入不可用", "External drop unavailable")
            )),
        }
    }

    pub fn handle_external_drop(&mut self, drop_data: ExternalDrop, app: &mut AppControl<'_>) {
        if !self.allowed(ShowSource::Editor, app) {
            self.main_view.drop_hover = false;
            return;
        }
        if let ExternalDrop::Files(paths) = &drop_data
            && !paths.is_empty()
            && let Some((entry, _)) = crate::views::main_view::external_program(self)
        {
            let id = entry.id;
            self.main_view.drop_hover = false;
            self.launch_with_files(id, false, false, paths, app);
            return;
        }
        let destination = crate::views::main_view::external_drop_category(self);
        self.main_view.drop_hover = false;
        if self.settings.is_linked_category(destination) {
            self.status(i18n::t(
                "关联文件夹分类为只读镜像，请直接将文件放入对应文件夹",
                "Linked folder category is a read-only mirror; place files directly in the folder",
            ));
            return;
        }
        match drop_data {
            ExternalDrop::Files(paths) => {
                if paths.is_empty() {
                    self.status(i18n::t(
                        "每次最多添加 500 项",
                        "You can add at most 500 items at once",
                    ));
                } else if let Err(e) = self.queue_files(paths, destination, app) {
                    self.status(e);
                }
            }
            links => {
                let result = links
                    .into_entries(destination)
                    .and_then(|entries| self.store.add_entries_with_ids(&entries));
                match result {
                    Ok((ids, duplicates)) => self.finish_drop(ids, duplicates, true, app),
                    Err(e) => self.status(e),
                }
            }
        }
    }

    pub(super) fn finish_drop(
        &mut self,
        ids: Vec<i64>,
        duplicates: usize,
        fetch_favicons: bool,
        app: &AppControl<'_>,
    ) {
        let added = ids.len();
        self.status(if i18n::is_en() {
            format!("Added {added} item(s), skipped {duplicates} duplicate(s)")
        } else {
            format!("已添加 {added} 项，跳过 {duplicates} 项重复目标")
        });
        if ids.is_empty() {
            return;
        }
        self.report_refresh(app);
        let wanted = ids
            .into_iter()
            .filter(|id| !self.has_icon.contains(id))
            .filter_map(|id| self.entry_by_id(id))
            .filter(|entry| {
                matches!(entry.target, Target::Url { .. })
                    && (fetch_favicons || !entry.target.is_web_url())
            })
            .map(|entry| (entry.id, entry.target.clone()))
            .collect();
        self.fill_icons(wanted);
    }

    pub fn launch_entry(
        &mut self,
        id: i64,
        elevated: bool,
        confirmed_destructive: bool,
        app: &mut AppControl<'_>,
    ) {
        self.launch_with_files(id, elevated, confirmed_destructive, &[], app);
    }

    fn launch_with_files(
        &mut self,
        id: i64,
        elevated: bool,
        confirmed_destructive: bool,
        files: &[PathBuf],
        app: &mut AppControl<'_>,
    ) {
        if self.main_view.busy
            || self.main_view.modal_open()
            || !self.allowed(ShowSource::Hotkey, app)
        {
            return;
        }
        let Some(entry) = self.entry_by_id(id) else {
            return;
        };
        if !confirmed_destructive
            && let Target::SystemAction { action } = entry.target
            && action.is_destructive()
        {
            self.main_view.modal = Some(crate::views::main_view::MainModal::ConfirmSystemAction {
                id,
                label: format!("{} · {}", entry.name, action.label()),
            });
            return;
        }
        let mut target = paths::resolve_for_shell(&entry.target, &self.data_dir);
        if !files.is_empty() {
            target = match platform::drop_target::with_files(target, files) {
                Ok(target) => target,
                Err(error) => {
                    self.status(error);
                    return;
                }
            };
        }
        if elevated {
            target = match target {
                Target::Program {
                    path,
                    arguments,
                    working_dir,
                    show,
                    ..
                } => Target::Program {
                    path,
                    arguments,
                    working_dir,
                    elevated: true,
                    show,
                },
                Target::Shortcut { path, show } => Target::Program {
                    path,
                    arguments: String::new(),
                    working_dir: String::new(),
                    elevated: true,
                    show,
                },
                _ => {
                    self.status(i18n::t(
                        "该类型不支持管理员打开",
                        "This target type does not support running as administrator",
                    ));
                    return;
                }
            };
        }
        let release_focus = matches!(target, Target::Keystroke { .. })
            || matches!(target, Target::SystemAction { action } if action.needs_hide_before_run());
        if release_focus {
            self.hide_for_focus_release(app);
        } else if self.settings.hide_after_launch && !self.auto_hide_guard(app).blocks_launch_hide()
        {
            self.hide_after_launch_action(app);
        }
        self.main_view.busy = true;
        self.main_view.status.clear();
        // Exercise policy, hide and completion across separate turns without launching a target.
        #[cfg(test)]
        if let Some(desktop) = &mut self.test_desktop {
            desktop.launches.push(id);
            desktop.last_target = Some(target);
            self.post_apply(AppEvent::LaunchFinished(id, None));
            return;
        }
        let sink = self.events.clone();
        let settings = self.settings.clone();
        let bypass = self.policy.bypass();
        let cursor_point = platform::cursor();
        if !spawn_bg("raptim-launch", move || {
            let failure = if bypass || platform::protection(&settings) == Protection::Normal {
                platform::launch_with_cursor_screen(
                    &target,
                    cursor_point,
                    settings.launch_on_cursor_screen,
                    &settings.protected_apps,
                )
                .err()
                .map(|error| Failure {
                    entry: id,
                    message: error.message(),
                    relocatable: error.relocatable(),
                })
            } else {
                Some(Failure {
                    entry: id,
                    message: i18n::t(
                        "当前处于全屏或游戏保护，已取消启动",
                        "Launch canceled: fullscreen or Game DND protection active",
                    )
                    .into(),
                    relocatable: false,
                })
            };
            sink.send(AppEvent::LaunchFinished(id, failure));
        }) {
            self.main_view.busy = false;
        }
    }

    pub fn refresh(&mut self) -> Result<()> {
        if let Some(initial) = self.initial.take() {
            self.collections = initial.collections;
            self.entries = initial.entries;
            self.has_icon = initial.has_icon;
            self.icon_revs
                .extend(self.has_icon.iter().map(|&id| (id, 1)));
            self.rebuild_derived_library_state();
        } else {
            let collections = self.store.collections()?;
            let (entries, has_icon, dirty_icons, all_dirty) = self.store.entries_meta()?;
            self.apply_library_snapshot(collections, entries, has_icon, dirty_icons, all_dirty);
        }
        Ok(())
    }

    /// Swaps a validated library snapshot into memory and rebuilds derived indices without
    /// touching SQLite.
    pub(crate) fn apply_library_snapshot(
        &mut self,
        collections: Vec<Collection>,
        entries: Vec<Entry>,
        has_icon: HashSet<i64>,
        dirty_icons: HashSet<i64>,
        all_dirty: bool,
    ) {
        self.collections = collections;
        self.entries = entries;
        self.has_icon = has_icon;
        if all_dirty {
            self.icon_store.retain_pairs(&HashSet::new());
            self.icon_revs.clear();
            self.icon_rev_counter = self.icon_rev_counter.wrapping_add(1).max(1);
            self.icon_revs
                .extend(self.has_icon.iter().map(|&id| (id, self.icon_rev_counter)));
        } else {
            for id in dirty_icons {
                self.icon_store.remove_all(&id);
                if self.has_icon.contains(&id) {
                    self.bump_icon_rev(id);
                }
            }
            self.icon_revs.retain(|id, _| self.has_icon.contains(id));
            for &id in &self.has_icon {
                self.icon_revs.entry(id).or_insert_with(|| {
                    self.icon_rev_counter = self.icon_rev_counter.wrapping_add(1).max(1);
                    self.icon_rev_counter
                });
            }
        }
        self.rebuild_derived_library_state();
        self.library_mutation_seq = self.library_mutation_seq.wrapping_add(1);
    }

    pub(crate) fn rebuild_library_lookups(&mut self) {
        self.main_view.last_grid_metrics = None;
        self.category_entries = HashMap::with_capacity(self.collections.len());
        self.icon_index = HashMap::with_capacity(self.entries.len());
        for (index, entry) in self.entries.iter().enumerate() {
            let fingerprint = self.icon_revs.get(&entry.id).copied().unwrap_or(0);
            self.icon_index
                .insert(entry.id, IconKey { fingerprint, index });
            self.category_entries
                .entry(entry.collection_id)
                .or_default()
                .push(entry.id);
        }
        let parents: HashMap<i64, &str> = self
            .collections
            .iter()
            .filter(|c| c.parent_id.is_none())
            .map(|c| (c.id, c.name.as_str()))
            .collect();
        self.collection_names = self
            .collections
            .iter()
            .map(|c| {
                let name = match c.parent_id.and_then(|id| parents.get(&id)) {
                    Some(parent) => format!("{parent} / {}", c.name),
                    None => c.name.clone(),
                };
                (c.id, name)
            })
            .collect();
    }

    pub(crate) fn entry_by_id(&self, id: i64) -> Option<&Entry> {
        self.entries
            .get(self.icon_index.get(&id)?.index)
            .filter(|e| e.id == id)
    }

    pub(crate) fn category_entry_ids(&self, category: i64) -> &[i64] {
        self.category_entries
            .get(&category)
            .map(Vec::as_slice)
            .unwrap_or_default()
    }

    fn rebuild_derived_library_state(&mut self) {
        self.search_dirty = true;
        let ids: HashSet<_> = self.entries.iter().map(|e| e.id).collect();
        self.icon_store.retain(&ids);
        self.rebuild_library_lookups();
        self.browsing.selected.retain(|id| ids.contains(id));
        self.recent.retain(|id| ids.contains(id));
        let categories: HashSet<_> = self
            .collections
            .iter()
            .filter(|c| c.parent_id.is_some())
            .map(|c| c.id)
            .collect();
        self.browsing.collapsed.retain(|id| categories.contains(id));
        self.rebuild_navigation();
        if self.main_view.search_open {
            self.refresh_search_results();
        }
    }

    pub fn report_refresh(&mut self, app: &AppControl<'_>) {
        if let Err(e) = self.refresh() {
            self.status(e);
        }
        self.update_visible_icons(app);
    }

    pub fn rebuild_navigation(&mut self) {
        if !self
            .collections
            .iter()
            .any(|c| c.id == self.group && c.parent_id.is_none())
            && let Some(first_group) = self.collections.iter().find(|c| c.parent_id.is_none())
        {
            self.group = first_group.id;
        }
        if !self
            .collections
            .iter()
            .any(|c| c.id == self.collection && c.parent_id == Some(self.group))
            && let Some(first_cat) = self
                .collections
                .iter()
                .find(|c| c.parent_id == Some(self.group))
        {
            self.collection = first_cat.id;
        }
    }

    pub fn refresh_search_results(&mut self) {
        if !self.main_view.search_open {
            self.search_results.clear();
            return;
        }
        let query = self.main_view.search_query.trim();
        let scope = if self.settings.hide_category_rail
            && self.main_view.search_scope == SearchScope::Category
        {
            SearchScope::Group
        } else {
            self.main_view.search_scope
        };
        let includes = scope.category_filter(&self.collections, self.group, self.collection);
        if query.is_empty() {
            self.search_results = self
                .recent
                .iter()
                .copied()
                .filter(|id| {
                    self.icon_index
                        .get(id)
                        .and_then(|slot| self.entries.get(slot.index))
                        .is_some_and(|e| includes(e.collection_id))
                })
                .collect();
        } else {
            if self.search_dirty {
                self.search_index.sync(&self.entries);
                self.search_dirty = false;
            }
            self.search_results = if scope == SearchScope::All {
                self.search_index.query(query, &self.entries)
            } else {
                self.search_index
                    .query_filtered(query, &self.entries, |entry| includes(entry.collection_id))
            };
        }
        if !self.search_results.contains(&self.main_view.selected_id) {
            self.main_view.selected_id = if query.is_empty() {
                0
            } else {
                self.search_results.first().copied().unwrap_or(0)
            };
        }
    }

    pub(crate) fn grid_categories(&self) -> impl Iterator<Item = &Collection> + Clone {
        self.collections.iter().filter(|c| {
            if self.settings.hide_category_rail {
                c.parent_id == Some(self.group)
            } else {
                c.id == self.collection
            }
        })
    }

    fn visible_entries(&self) -> impl Iterator<Item = i64> {
        let categories = self.grid_categories();
        let headers = self.settings.hide_category_rail && categories.clone().nth(1).is_some();
        categories
            .filter(move |c| !headers || !self.browsing.collapsed.contains(&c.id))
            .flat_map(|c| self.category_entry_ids(c.id).iter().copied())
    }

    pub fn visible_entry_ids(&self) -> Vec<i64> {
        self.visible_entries().collect()
    }

    /// Estimates first-screen item capacity plus 2 overscan rows (clamped to 48..=64) so cold
    /// startup and scope switches prefetch only what is near the viewport instead of blindly
    /// decoding 256 icons up front.
    pub(crate) fn initial_icon_prefetch_limit(&self) -> usize {
        let (base_w, base_h) = self.main_base_logical.unwrap_or(MAIN_DEFAULT_LOGICAL);
        let view = self.effective_view();
        let layout_mode = view.layout_mode();
        let list_view = matches!(
            layout_mode,
            LayoutMode::RegularList | LayoutMode::CompactList
        );
        let compact_list = layout_mode == LayoutMode::CompactList;
        let tile_view = layout_mode == LayoutMode::Tile;
        let waterfall = self.settings.hide_category_rail;
        let hide_frame = self.settings.hide_workspace_frame;
        let rail_w = crate::views::main_view::category_rail_width(self);
        let area_w =
            crate::views::main_view::grid::grid_area_width(base_w, waterfall, hide_frame, rail_w);
        let scroll_mr: f32 = if hide_frame { 7.0 } else { 1.0 };
        let avail_w = (area_w - (8.0 + scroll_mr + 14.0)).max(120.0);
        let (cols, row_h) = crate::views::main_view::grid::grid_metrics(
            avail_w,
            list_view,
            compact_list,
            tile_view,
            view.icon_size,
            view.show_icon_labels,
            view.single_line_icon_labels,
        );
        let viewport_h = (base_h - 46.0).max(200.0);
        let visible_rows = (viewport_h / row_h.max(1) as f32).ceil() as usize;
        cols.saturating_mul(visible_rows.saturating_add(2))
            .clamp(48, 64)
    }

    pub fn update_visible_icons(&mut self, app: &AppControl<'_>) -> bool {
        self.update_visible_icons_with_prefetched(app, &HashMap::new())
    }

    pub(super) fn update_visible_icons_with_prefetched(
        &mut self,
        app: &AppControl<'_>,
        prefetched: &HashMap<i64, Vec<u8>>,
    ) -> bool {
        if !self.is_main_visible(app) && self.visible_icons.is_empty() {
            return false;
        }
        let scale = self.main_effective_scale.max(0.5);
        let grid_edge = icons::target_physical_edge(self.grid_icon_logical_px(), scale);
        let search_edge = icons::target_physical_edge(24, scale);
        let grid_limit = self.initial_icon_prefetch_limit();
        let mut visible_pairs = HashSet::with_capacity(grid_limit);
        for id in self.visible_entries().take(grid_limit) {
            visible_pairs.insert((id, grid_edge));
        }
        if self.main_view.search_open {
            for &id in self.search_results.iter().take(48) {
                visible_pairs.insert((id, search_edge));
            }
        }
        let changed = self
            .icon_store
            .drain_pairs(&self.icon_index, &visible_pairs);
        let mut missing_pairs = Vec::new();
        let mut missing_ids_set = HashSet::new();
        let mut ready_pairs = Vec::new();
        for &(id, edge) in &visible_pairs {
            if !self.has_icon.contains(&id) {
                self.icon_store.remove_all(&id);
                continue;
            }
            if let Some(&IconKey { fingerprint, .. }) = self.icon_index.get(&id)
                && missing_pairs.len() + ready_pairs.len() < self.icon_store.available_slots()
                && !self.icon_store.touch_or_pending_for(id, fingerprint, edge)
            {
                if prefetched.contains_key(&id) {
                    ready_pairs.push((id, edge));
                } else {
                    missing_pairs.push((id, edge));
                    missing_ids_set.insert(id);
                }
            }
        }
        for (id, edge) in ready_pairs {
            if let Some(bytes) = prefetched.get(&id)
                && let Some(&IconKey { fingerprint, .. }) = self.icon_index.get(&id)
            {
                self.icon_store
                    .request_owned_for(id, fingerprint, edge, bytes.clone());
            }
        }
        if !missing_ids_set.is_empty() {
            let missing_ids: Vec<i64> = missing_ids_set.into_iter().collect();
            if let Ok(icons) = self.store.icon_bytes_batch(&missing_ids) {
                let by_id: HashMap<i64, Vec<u8>> = icons.into_iter().collect();
                for (id, edge) in missing_pairs {
                    if let Some(bytes) = by_id.get(&id)
                        && let Some(&IconKey { fingerprint, .. }) = self.icon_index.get(&id)
                    {
                        self.icon_store
                            .request_owned_for(id, fingerprint, edge, bytes.clone());
                    }
                }
            }
        }
        let pairs_changed = visible_pairs != self.visible_icons;
        self.visible_icons = visible_pairs;
        !changed.is_empty() || pairs_changed
    }

    pub(super) fn bump_icon_rev(&mut self, id: i64) -> u64 {
        self.icon_rev_counter = self.icon_rev_counter.wrapping_add(1).max(1);
        self.icon_revs.insert(id, self.icon_rev_counter);
        self.icon_rev_counter
    }

    pub fn replace_icon(&mut self, id: i64, icon: Vec<u8>) -> bool {
        if !self.icon_index.contains_key(&id) {
            return false;
        }
        if let Err(error) = self.store.save_icon(id, &icon) {
            self.status(error);
            return false;
        }
        self.store.clear_dirty_icon(id);
        let revision = if icon.is_empty() {
            self.has_icon.remove(&id);
            self.icon_revs.remove(&id);
            0
        } else {
            self.has_icon.insert(id);
            self.bump_icon_rev(id)
        };
        if let Some(key) = self.icon_index.get_mut(&id) {
            key.fingerprint = revision;
        }
        self.icon_store.remove_all(&id);
        self.library_mutation_seq = self.library_mutation_seq.wrapping_add(1);
        true
    }

    /// Startup icon backfill only uses local files and application associations.
    pub fn start_initial_icon_backfill(&self) {
        let wanted: Vec<_> = self
            .entries
            .iter()
            .filter(|e| !self.has_icon.contains(&e.id) && e.target.supports_local_icon())
            .map(|e| (e.id, e.target.clone()))
            .collect();
        self.fill_icons(wanted);
    }

    pub fn fill_icons(&self, wanted: Vec<(i64, Target)>) {
        let wanted = wanted
            .into_iter()
            .map(|(id, target)| (id, target, None))
            .collect();
        self.fill_icons_with_sources(wanted);
    }

    /// Extracts icons on a background thread and commits batches through a dedicated writer
    /// connection guarded by `data_epoch_atomic` and `(id, dup_key, length(icon) = 0)`.
    pub fn fill_icons_with_sources(&self, wanted: Vec<(i64, Target, Option<PathBuf>)>) {
        // A simulated drop must not fetch a favicon or open a disk writer for the in-memory DB.
        #[cfg(test)]
        if self.test_desktop.is_some() {
            return;
        }
        if wanted.is_empty() {
            return;
        }
        let base = self.data_dir.clone();
        let db_path = self.data_dir.join("raptim.db");
        let epoch = self.data_epoch;
        let epoch_atomic = Arc::clone(&self.data_epoch_atomic);
        let sink = self.events.clone();
        spawn_bg("raptim-icon-backfill", move || {
            let mut writer: Option<Store> = None;
            let mut batch = Vec::new();
            let mut protocol_icons = HashMap::new();
            for (id, target, source) in wanted {
                if epoch_atomic.load(Ordering::Acquire) != epoch {
                    return;
                }
                let mut icon = source
                    .as_deref()
                    .map(platform::shell_icon)
                    .unwrap_or_default();
                if icon.is_empty() {
                    if let Some(scheme) = target.app_protocol() {
                        // Steam shortcuts may have distinct game icons. Only share the
                        // handler fallback, including misses, within this batch.
                        icon = protocol_icons
                            .entry(scheme.into_owned())
                            .or_insert_with(|| platform::icon_for(&target, &base))
                            .clone();
                    } else if source.is_none() || target.supports_local_icon() {
                        // A missing source from bulk import must never trigger a web fetch.
                        icon = platform::icon_for(&target, &base);
                    }
                }
                if !icon.is_empty() {
                    batch.push((id, target, icon));
                }
                if batch.len() >= 16
                    && !flush_icon_batch(
                        &mut writer,
                        &db_path,
                        &sink,
                        epoch,
                        &epoch_atomic,
                        &mut batch,
                    )
                {
                    return;
                }
            }
            if !batch.is_empty() {
                let _ = flush_icon_batch(
                    &mut writer,
                    &db_path,
                    &sink,
                    epoch,
                    &epoch_atomic,
                    &mut batch,
                );
            }
        });
    }

    pub(super) fn apply_view_change(&mut self, change: ViewChange, app: &AppControl<'_>) {
        if let ViewChange::SetWaterfallFoldAll { collapsed } = change {
            if self.settings.hide_category_rail {
                let categories: Vec<i64> = self
                    .collections
                    .iter()
                    .filter(|c| c.parent_id == Some(self.group))
                    .map(|c| c.id)
                    .collect();
                for id in categories {
                    if collapsed {
                        self.browsing.collapsed.insert(id);
                    } else {
                        self.browsing.collapsed.remove(&id);
                    }
                }
                self.update_visible_icons(app);
            }
            return;
        }
        let mut settings = self.settings.clone();
        if change == ViewChange::ToggleWaterfall {
            settings.hide_category_rail = !settings.hide_category_rail;
        } else {
            let target = self.active_view_collection();
            let mut view = settings.view_for(target);
            match change {
                ViewChange::IconSize(size) => view.set_icon_grid_size(size),
                ViewChange::Layout(mode) => view.set_layout_mode(mode),
                ViewChange::ToggleIconLabels => view.show_icon_labels = !view.show_icon_labels,
                ViewChange::ToggleSingleLineIconLabels => {
                    view.single_line_icon_labels = !view.single_line_icon_labels
                }
                ViewChange::ToggleWaterfall | ViewChange::SetWaterfallFoldAll { .. } => {
                    unreachable!()
                }
            }
            settings.set_view_for(target, view);
        }
        match self.store.save_settings(&settings) {
            Ok(()) => {
                self.settings = settings;
                self.update_visible_icons(app);
            }
            Err(e) => self.status(e),
        }
    }

    pub(super) fn handle_entry_action(
        &mut self,
        id: i64,
        action: EntryAction,
        app: &mut AppControl<'_>,
    ) {
        let Some(entry) = self.entry_by_id(id) else {
            return;
        };
        match action {
            EntryAction::RevealInExplorer => {
                let path = paths::absolute(entry.target.value(), &self.data_dir);
                let sink = self.events.clone();
                spawn_bg("raptim-reveal-file", move || {
                    if let Err(error) = platform::reveal_file(&path) {
                        sink.send(AppEvent::Native(NativeSignal::StatusMessage(error), 0));
                    }
                });
            }
            EntryAction::CopyTarget => {
                if let Err(error) = platform::set_clipboard_text(entry.target.value()) {
                    self.status(error);
                } else {
                    self.status(i18n::t("已复制", "Copied"));
                }
            }
            EntryAction::RunAsAdmin => self.launch_entry(id, true, true, app),
            EntryAction::ShellContextMenu => {
                let path = paths::absolute(entry.target.value(), &self.data_dir);
                let hwnd = self.main_hwnd(app);
                if let Err(error) = shell::shell_context_menu(hwnd, &path) {
                    self.status(error);
                }
            }
            EntryAction::CreateDesktopShortcut => {
                let target = paths::resolve_for_shell(&entry.target, &self.data_dir);
                let name = entry.name.clone();
                let sink = self.events.clone();
                spawn_bg("raptim-desktop-shortcut", move || {
                    let msg = match platform::desktop_shortcut(&name, &target) {
                        Ok(_path) => {
                            i18n::t("已创建桌面快捷方式", "Desktop shortcut created").into()
                        }
                        Err(err) => err,
                    };
                    sink.send(AppEvent::Native(NativeSignal::StatusMessage(msg), 0));
                });
            }
            EntryAction::RefreshIcon => {
                let epoch = self.data_epoch;
                let key = entry.target.duplicate_key();
                let old_rev = self.icon_revs.get(&id).copied().unwrap_or(0);
                let target = entry.target.clone();
                let base = self.data_dir.clone();
                let sink = self.events.clone();
                spawn_bg("raptim-refresh-icon", move || {
                    let new_icon = platform::icon_for(&target, &base);
                    sink.send(AppEvent::RefreshIconReady {
                        epoch,
                        id,
                        key,
                        old_rev,
                        new_icon,
                    });
                });
            }
        }
    }

    pub(super) fn move_category_to_group(
        &mut self,
        category_id: i64,
        group_id: i64,
        app: &mut AppControl<'_>,
    ) {
        if !self.allowed(ShowSource::Editor, app) {
            return;
        }
        if let Some(c) = self
            .collections
            .iter()
            .find(|c| c.id == category_id && c.parent_id.is_some())
            .cloned()
        {
            if let Err(e) = self
                .store
                .save_collection(Some(c.id), Some(group_id), &c.name)
            {
                self.status(e);
            }
            self.report_refresh(app);
        }
    }

    pub(super) fn reorder_collection_step(
        &mut self,
        id: i64,
        direction: i32,
        app: &mut AppControl<'_>,
    ) {
        if !self.allowed(ShowSource::Editor, app) {
            return;
        }
        let Some(c) = self.collections.iter().find(|c| c.id == id).cloned() else {
            return;
        };
        let siblings: Vec<i64> = self
            .collections
            .iter()
            .filter(|d| d.parent_id == c.parent_id)
            .map(|d| d.id)
            .collect();
        if let Some(i) = siblings.iter().position(|d| *d == c.id) {
            let result = if direction < 0 && i > 0 {
                self.store.reorder_collection(c.id, siblings[i - 1])
            } else if direction > 0 && i + 1 < siblings.len() {
                self.store.reorder_collection(siblings[i + 1], c.id)
            } else {
                Ok(())
            };
            if let Err(e) = result {
                self.status(e);
            }
            self.report_refresh(app);
        }
    }

    pub(super) fn step_group(&mut self, step: i32, app: &AppControl<'_>) {
        let groups: Vec<i64> = self
            .collections
            .iter()
            .filter(|c| c.parent_id.is_none())
            .map(|c| c.id)
            .collect();
        if groups.len() <= 1 {
            return;
        }
        let current = groups.iter().position(|&g| g == self.group).unwrap_or(0);
        let next = if step >= 0 {
            (current + 1) % groups.len()
        } else {
            (current + groups.len() - 1) % groups.len()
        };
        self.group = groups[next];
        self.collection = self
            .browsing
            .group_categories
            .get(&self.group)
            .copied()
            .unwrap_or(self.group);
        self.rebuild_navigation();
        self.update_visible_icons(app);
        self.sync_visible_linked_categories(false);
    }

    pub(super) fn step_category(&mut self, step: i32, app: &AppControl<'_>) {
        let Some(category) =
            step_category_in_group(&self.collections, self.group, self.collection, step)
        else {
            return;
        };
        self.collection = category;
        self.browsing.group_categories.insert(self.group, category);
        self.clear_non_batch_selection();
        self.rebuild_navigation();
        self.update_visible_icons(app);
        self.sync_visible_linked_categories(false);
    }

    pub(crate) fn pick_and_add_files(&mut self, destination: i64) {
        if self.settings.is_linked_category(destination) {
            self.status(i18n::t(
                "关联文件夹分类为只读镜像，请直接将文件放入对应文件夹",
                "Linked folder category is a read-only mirror; place files directly in the folder",
            ));
            return;
        }
        self.run_file_dialog(platform::pick_files, move |app, paths| {
            if paths.is_empty() {
                return;
            }
            app.defer_control(move |app, ctrl| {
                if let Err(e) = app.queue_files(paths, destination, ctrl) {
                    app.status(e);
                }
            });
        });
    }

    pub(super) fn queue_files(
        &mut self,
        paths: Vec<PathBuf>,
        collection: i64,
        app: &AppControl<'_>,
    ) -> Result<()> {
        let overflow = self.pending_files.len() + paths.len() > 500;
        let capacity = 501usize.saturating_sub(self.pending_files.len());
        self.pending_files
            .extend(paths.into_iter().take(capacity).map(|p| (p, collection)));
        self.last_drop = Instant::now();
        self.sync_poll_timer(app);
        if overflow {
            return Err(Error::Invalid(
                i18n::t(
                    "每次最多添加 500 项，请分批拖入",
                    "You can add at most 500 items at once; drop in smaller batches",
                )
                .into(),
            ));
        }
        Ok(())
    }

    pub(super) fn process_files(&mut self) {
        if self.importing
            || self.pending_files.is_empty()
            || self.last_drop.elapsed() < Duration::from_millis(120)
        {
            return;
        }
        self.importing = true;
        self.status(i18n::t("正在读取文件…", "Reading files…"));
        let paths = std::mem::take(&mut self.pending_files);
        let sink = self.events.clone();
        if !spawn_bg("raptim-import-files", move || {
            let result = importing::file_entries(paths).map_err(|e| e.to_string());
            sink.send(AppEvent::FilesReady(result));
        }) {
            self.importing = false;
        }
    }

    pub(crate) fn clear_linked_sync_throttle(&mut self, cat_id: i64) {
        self.linked_sync_inflight.remove(&cat_id);
        self.linked_sync_last.remove(&cat_id);
    }

    fn next_linked_sync_gen(&mut self, collection_id: i64) -> u64 {
        self.linked_sync_seq = self.linked_sync_seq.wrapping_add(1);
        let generation = self.linked_sync_seq;
        self.linked_sync_gen.insert(collection_id, generation);
        generation
    }

    pub(super) fn handle_linked_folder_op(
        &mut self,
        cat_id: i64,
        op: LinkedFolderOp,
        app: &mut AppControl<'_>,
    ) {
        match op {
            LinkedFolderOp::Sync => self.sync_linked_category(cat_id, true),
            LinkedFolderOp::OpenInExplorer => {
                let Some(raw) = self.settings.linked_folder(cat_id) else {
                    return;
                };
                let abs = paths::absolute(raw, &self.data_dir);
                let sink = self.events.clone();
                spawn_bg("raptim-open-linked", move || {
                    if let Err(e) = platform::launch(&Target::Folder {
                        path: abs.to_string_lossy().into_owned(),
                    }) {
                        sink.send(AppEvent::Native(
                            NativeSignal::StatusMessage(e.message()),
                            0,
                        ));
                    }
                });
            }
            LinkedFolderOp::Unlink => {
                if !self.settings.is_linked_category(cat_id) {
                    return;
                }
                match self.store.set_linked_folder(cat_id, None, true) {
                    Ok(mut settings) => {
                        paths::resolve_protected_apps(&mut settings, &self.data_dir);
                        self.settings = settings;
                        self.linked_sync_gen.remove(&cat_id);
                        self.linked_sync_inflight.remove(&cat_id);
                        self.linked_sync_last.remove(&cat_id);
                        self.report_refresh(app);
                        self.status(i18n::t(
                            "已取消文件夹关联并清空镜像列表（原文件保留）",
                            "Folder link removed and mirrored list cleared (original files untouched)",
                        ));
                    }
                    Err(e) => self.status(e),
                }
            }
        }
    }

    pub(super) fn sync_linked_category(&mut self, collection_id: i64, manual: bool) {
        const COOLDOWN: Duration = Duration::from_millis(1500);
        let Some(raw_path) = self
            .settings
            .linked_folder(collection_id)
            .map(str::to_owned)
        else {
            return;
        };
        if self.linked_sync_inflight.contains(&collection_id) {
            return;
        }
        let now = Instant::now();
        if !manual
            && self
                .linked_sync_last
                .get(&collection_id)
                .is_some_and(|prev| now.duration_since(*prev) < COOLDOWN)
        {
            return;
        }
        let epoch = self.data_epoch;
        let generation = self.next_linked_sync_gen(collection_id);
        self.linked_sync_inflight.insert(collection_id);
        self.linked_sync_last.insert(collection_id, now);
        let abs_dir = paths::absolute(&raw_path, &self.data_dir);
        let relative_base = self.settings.relative_paths.then(|| self.data_dir.clone());
        let sink = self.events.clone();
        if !spawn_bg("raptim-linked-sync", move || {
            let result =
                importing::scan_linked_folder(&abs_dir, collection_id, relative_base.as_deref())
                    .map_err(|e| e.to_string());
            sink.send(AppEvent::LinkedFolderScanned {
                epoch,
                generation,
                collection_id,
                path: raw_path,
                manual,
                result,
            });
        }) {
            self.linked_sync_inflight.remove(&collection_id);
        }
    }

    pub(super) fn sync_visible_linked_categories(&mut self, manual: bool) {
        if self.settings.linked_folders.is_empty() {
            return;
        }
        if self.settings.hide_category_rail {
            let targets: Vec<i64> = self
                .collections
                .iter()
                .filter(|c| {
                    c.parent_id == Some(self.group)
                        && self.settings.is_linked_category(c.id)
                        && !self.browsing.collapsed.contains(&c.id)
                })
                .map(|c| c.id)
                .collect();
            for id in targets {
                self.sync_linked_category(id, manual);
            }
        } else if self.settings.is_linked_category(self.collection) {
            self.sync_linked_category(self.collection, manual);
        }
    }

    pub fn sync_all_linked_categories(&mut self) {
        if self.settings.linked_folders.is_empty() {
            return;
        }
        let now = Instant::now();
        let epoch = self.data_epoch;
        let links = self.settings.linked_folders.clone();
        let mut jobs = Vec::new();
        for link in links {
            if self.linked_sync_inflight.insert(link.collection_id) {
                let generation = self.next_linked_sync_gen(link.collection_id);
                self.linked_sync_last.insert(link.collection_id, now);
                jobs.push((
                    generation,
                    link.collection_id,
                    link.path.clone(),
                    paths::absolute(&link.path, &self.data_dir),
                ));
            }
        }
        if jobs.is_empty() {
            return;
        }
        let relative_base = self.settings.relative_paths.then(|| self.data_dir.clone());
        let sink = self.events.clone();
        if !spawn_bg("raptim-linked-sync-all", move || {
            for (generation, collection_id, raw_path, abs_dir) in jobs {
                let result = importing::scan_linked_folder(
                    &abs_dir,
                    collection_id,
                    relative_base.as_deref(),
                )
                .map_err(|e| e.to_string());
                sink.send(AppEvent::LinkedFolderScanned {
                    epoch,
                    generation,
                    collection_id,
                    path: raw_path,
                    manual: false,
                    result,
                });
            }
        }) {
            self.linked_sync_inflight.clear();
        }
    }

    #[allow(clippy::too_many_arguments)]
    pub(super) fn finish_linked_folder_scan(
        &mut self,
        epoch: u64,
        generation: u64,
        collection_id: i64,
        path: String,
        manual: bool,
        result: std::result::Result<ScannedFolder, String>,
        app: &AppControl<'_>,
    ) {
        if !linked_sync_matches(
            self.data_epoch,
            epoch,
            self.linked_sync_gen.get(&collection_id).copied(),
            generation,
        ) {
            return;
        }
        self.linked_sync_inflight.remove(&collection_id);
        if self.settings.linked_folder(collection_id) != Some(path.as_str()) {
            return;
        }
        match result {
            Ok(scanned) => match self
                .store
                .sync_linked_folder_entries(collection_id, &scanned.entries)
            {
                Ok(report) => {
                    let changed = !report.added.is_empty()
                        || report.removed > 0
                        || report.updated > 0
                        || report.reordered;
                    if changed {
                        self.report_refresh(app);
                        if !report.added.is_empty() {
                            self.fill_icons(report.added);
                        }
                    }
                    if manual {
                        self.status(i18n::t("关联文件夹已同步", "Linked folder synced"));
                    }
                }
                Err(e) => {
                    if manual {
                        self.status(e);
                    }
                }
            },
            Err(err) => {
                if manual {
                    self.status(format!(
                        "{}{err}",
                        i18n::t("无法读取关联文件夹：", "Cannot read linked folder: ")
                    ));
                }
            }
        }
    }
}
