// Project editor window session, icon extraction and form lifecycle.
use super::*;

pub(super) const EDITOR_MIN_LOGICAL: (f32, f32) = (400.0, 420.0);
pub(super) const EDITOR_DEFAULT_LOGICAL: (f32, f32) = (400.0, 448.0);

pub(super) struct EditorSession {
    pub(super) _drop: Option<platform::drop_target::Registration>,
    pub(super) drop_failed: bool,
    pub(super) drop_settled: std::sync::Arc<std::sync::atomic::AtomicBool>,
    pub(super) generation: u64,
    pub(super) window: EditorWindow,
    pub(super) original: Entry,
    pub(super) icon: Vec<u8>,
    pub(super) icon_attempted: bool,
    pub(super) icon_picker_epoch: u64,
    pub(super) icon_picker_source: Option<PathBuf>,
}

pub(super) fn system_action_labels() -> ModelRc<SharedString> {
    strings(SystemAction::ALL.iter().map(|a| a.dropdown_label()))
}

impl App {
    pub(super) fn convert_editor_path(&mut self, relative: bool) {
        let Some(entry) = self.editor_draft() else {
            return;
        };
        match raptim::paths::convert_target(&entry.target, &self.data_dir, relative) {
            Ok(target) => {
                if let Some(session) = &self.editor {
                    session.window.set_target(target.value().into());
                    if let Target::Program { working_dir, .. } = target {
                        session.window.set_working_dir(working_dir.into());
                    }
                    session.window.set_error("".into());
                }
            }
            Err(e) => {
                if let Some(session) = &self.editor {
                    session.window.set_error(e.to_string().into());
                }
            }
        }
    }

    pub(super) fn extract_editor_icon(&mut self) {
        let Some(session) = &mut self.editor else {
            return;
        };
        let kind = session.window.get_kind();
        if kind >= 6 {
            self.icon_epoch += 1;
            self.icon_pending = false;
            session.icon.clear();
            session.icon_attempted = true;
            session.window.set_entry_icon(Default::default());
            session.window.set_error("".into());
            return;
        }
        session.icon_attempted = true;
        let requested_target = session.window.get_target().to_string();
        // The lookup only ever needs the target string, so the path kinds share one variant here.
        let target = match kind {
            3 => {
                let raw = requested_target.trim();
                let Some(url) = normalize_url(raw) else {
                    session.icon_attempted = false;
                    session.window.set_error(
                        raptim::i18n::t("请输入有效的网页地址", "Enter a valid web address").into(),
                    );
                    return;
                };
                Target::Url { url }
            }
            5 => Target::App {
                aumid: requested_target.trim().trim_matches('"').to_string(),
            },
            _ => Target::File {
                path: requested_target.trim().trim_matches('"').to_string(),
            },
        };
        self.icon_epoch += 1;
        self.icon_pending = true;
        let epoch = self.icon_epoch;
        let base = self.data_dir.clone();
        let sink = self.events.clone();
        std::thread::spawn(move || {
            let icon = platform::icon_for(&target, &base);
            sink.send(AppEvent::EditorIconReady {
                epoch,
                requested_target,
                icon,
            });
        });
    }

    pub(super) fn editor_draft(&self) -> Option<Entry> {
        let session = self.editor.as_ref()?;
        let ui = &session.window;
        let raw_target = ui.get_target();
        let value = raw_target.trim().trim_matches('"').to_string();
        let target = match ui.get_kind() {
            0 => Target::Program {
                path: value,
                arguments: ui.get_arguments().to_string(),
                working_dir: ui.get_working_dir().trim().trim_matches('"').into(),
                elevated: ui.get_elevated(),
                show: ShowMode::from_index(ui.get_show_mode()),
            },
            1 => Target::File { path: value },
            2 => Target::Folder { path: value },
            3 => {
                let raw_url = raw_target.trim();
                Target::Url {
                    url: normalize_url(raw_url).unwrap_or_else(|| raw_url.to_string()),
                }
            }
            4 => Target::Shortcut {
                path: value,
                show: ShowMode::from_index(ui.get_show_mode()),
            },
            5 => Target::App { aumid: value },
            6 => Target::SystemAction {
                action: SystemAction::from_index(ui.get_system_action_index()),
            },
            _ => Target::Keystroke {
                keys: keystroke_fields(ui).keys(),
            },
        };
        let collection_id = i64::from(ui.get_collection_id());
        if !self.collections.iter().any(|c| {
            c.id == collection_id
                && c.parent_id.is_some()
                && !self.settings.is_linked_category(c.id)
        }) {
            return None;
        }
        Some(Entry {
            icon: session.icon.clone(),
            id: session.original.id,
            position: session.original.position,
            collection_id,
            name: ui.get_entry_name().trim().into(),
            aliases: ui.get_aliases().to_string(),
            notes: ui.get_notes().to_string(),
            target,
        })
    }

    pub(super) fn editor_dirty(&self) -> bool {
        self.editor
            .as_ref()
            .is_some_and(|e| self.editor_draft().as_ref() != Some(&e.original))
    }

    pub(super) fn save_editor(&mut self) {
        if self.editor.as_ref().is_some_and(|e| {
            e.window.get_discard_confirm()
                || e.window.get_icon_picker_open()
                || e.window.get_picker_open()
                || e.window.get_collection_open()
        }) {
            return;
        }
        if self.icon_pending {
            if let Some(e) = &self.editor {
                e.window.set_error(
                    raptim::i18n::t(
                        "正在读取图标，请稍候保存",
                        "Loading icon; please wait before saving",
                    )
                    .into(),
                );
            }
            return;
        }
        if self.file_dialog_open() {
            return;
        }
        let Some(mut entry) = self.editor_draft() else {
            return;
        };
        if let Target::Keystroke { keys } = &entry.target
            && (entry.name.is_empty() || self.editor.as_ref().is_some_and(|session| {
                matches!(&session.original.target, Target::Keystroke { keys } if *keys == entry.name)
            }))
        {
            entry.name.clone_from(keys);
        }
        if entry.id == 0
            && self.settings.relative_paths
            && let Ok(target) = raptim::paths::convert_target(&entry.target, &self.data_dir, true)
        {
            entry.target = target;
        }
        if let Err(e) = entry.validate() {
            if let Some(session) = &self.editor {
                if validate_name(&entry.name).is_err() {
                    session.window.invoke_focus_name();
                }
                session.window.set_error(e.to_string().into());
            }
            return;
        }
        if let Target::Keystroke { keys } = &entry.target
            && self.settings.hotkey_enabled
            && let (Ok(k), Ok(global)) = (
                raptim::hotkey::parse_keystroke(keys),
                raptim::hotkey::parse(&self.settings.hotkey),
            )
            && k.modifiers == global.modifiers
            && k.key == global.key
        {
            if let Some(session) = &self.editor {
                session.window.set_error(
                    raptim::i18n::t(
                        "该快捷键与 Raptim 全局呼出热键相同，会触发自身而非目标窗口",
                        "This keystroke matches Raptim's global hotkey and would summon Raptim itself",
                    )
                    .into(),
                );
            }
            return;
        }
        let skip_sync_icon = matches!(
            entry.target,
            Target::Url { .. } | Target::SystemAction { .. } | Target::Keystroke { .. }
        );
        let fetch_url_icon = matches!(entry.target, Target::Url { .. })
            && self
                .editor
                .as_ref()
                .is_some_and(|session| !session.icon_attempted && session.icon.is_empty());
        if !skip_sync_icon
            && self
                .editor
                .as_ref()
                .is_some_and(|session| !session.icon_attempted && session.icon.is_empty())
        {
            self.saving_editor = true;
            if let Some(session) = &self.editor {
                session.window.set_saving(true);
            }
            self.extract_editor_icon();
            return;
        }
        match self.store.save_entry(&entry) {
            Ok(saved_id) => {
                let target = entry.target.clone();
                self.drop_editor();
                self.report_refresh();
                if fetch_url_icon {
                    self.fill_icons(vec![(saved_id, target)]);
                }
                if self.quitting {
                    self.request_quit();
                }
            }
            Err(e) => {
                if let Some(session) = &self.editor {
                    session.window.set_error(e.to_string().into());
                }
            }
        }
    }

    pub(super) fn cancel_editor(&mut self) {
        if self.saving_editor {
            self.saving_editor = false;
            self.icon_epoch += 1;
            self.icon_pending = false;
            if let Some(session) = &mut self.editor {
                session.icon_attempted = false;
                session.window.set_saving(false);
            }
        }
        if self.file_dialog_open() {
            return;
        }
        if self
            .editor
            .as_ref()
            .is_some_and(|session| session.window.get_discard_confirm())
        {
            if let Some(session) = &self.editor {
                session.window.set_discard_confirm(false);
                session.window.invoke_focus_name();
            }
            self.quitting = false;
            return;
        }
        if self
            .editor
            .as_ref()
            .is_some_and(|session| session.window.get_collection_open())
        {
            if let Some(session) = &self.editor {
                session.window.set_collection_open(false);
                session.window.invoke_focus_name();
            }
            return;
        }
        if self
            .editor
            .as_ref()
            .is_some_and(|session| session.window.get_icon_picker_open())
        {
            self.close_icon_picker();
            return;
        }
        if self
            .editor
            .as_ref()
            .is_some_and(|session| session.window.get_picker_open())
        {
            self.close_app_picker();
            return;
        }
        if self.editor_dirty() {
            self.editor
                .as_ref()
                .unwrap()
                .window
                .set_discard_confirm(true);
        } else {
            self.drop_editor();
            if self.quitting {
                self.request_quit();
            }
        }
    }

    pub(super) fn drop_editor(&mut self) {
        self.focus_hide.reset();
        self.edge_since = Instant::now();
        self.installed_apps.clear();
        self.installed_apps.shrink_to_fit();
        self.editor_expanded.clear();
        self.icon_epoch += 1;
        self.icon_pending = false;
        self.saving_editor = false;
        self.editor_generation = self.editor_generation.wrapping_add(1);
        if let Some(mut session) = self.editor.take() {
            if let Some((rect, work)) = platform::geometry(session.window.window()) {
                let sf = session.window.window().scale_factor().max(0.5);
                self.editor_base_logical = windowing::reconcile_base_logical(
                    Some(self.editor_base_logical),
                    rect,
                    work,
                    sf,
                    EDITOR_MIN_LOGICAL,
                );
            }
            session.window.set_icon_picker_items(ModelRc::default());
            session._drop.take();
            let _ = windowing::close_child(session.window.window(), self.main.window());
            let window = session.window;
            slint::Timer::single_shot(Duration::ZERO, move || drop(window));
        }
        self.schedule_interaction();
        self.sync_poll_timer();
    }

    pub(super) fn editor_target_pe_path(&self) -> Option<PathBuf> {
        let session = self.editor.as_ref()?;
        let kind = session.window.get_kind();
        if !matches!(kind, 0 | 1 | 4) {
            return None;
        }
        let raw = session
            .window
            .get_target()
            .trim()
            .trim_matches('"')
            .to_string();
        if raw.is_empty() {
            return None;
        }
        let abs = raptim::paths::absolute(&raw, &self.data_dir);
        if raptim::icons::is_pe_icon_container(&abs) && abs.is_file() {
            return Some(abs);
        }
        if abs
            .extension()
            .and_then(|e| e.to_str())
            .is_some_and(|e| e.eq_ignore_ascii_case("lnk"))
            && let Some(resolved) = platform::resolve_lnk_file(&abs)
        {
            let target_abs = raptim::paths::absolute(resolved.value(), &self.data_dir);
            if raptim::icons::is_pe_icon_container(&target_abs) && target_abs.is_file() {
                return Some(target_abs);
            }
        }
        None
    }

    pub(super) fn editor_icon_initial_dir(&self) -> Option<PathBuf> {
        let session = self.editor.as_ref()?;
        if let Some(source) = &session.icon_picker_source
            && let Some(parent) = source.parent()
            && parent.is_dir()
        {
            return Some(parent.to_path_buf());
        }
        let kind = session.window.get_kind();
        if !matches!(kind, 0..=2 | 4) {
            return None;
        }
        let raw = session
            .window
            .get_target()
            .trim()
            .trim_matches('"')
            .to_string();
        if raw.is_empty() {
            return None;
        }
        let abs = raptim::paths::absolute(&raw, &self.data_dir);
        if abs.is_dir() {
            Some(abs)
        } else {
            abs.parent().filter(|p| p.is_dir()).map(PathBuf::from)
        }
    }

    fn system_icon_dll(name: &str) -> PathBuf {
        let root = std::env::var("SystemRoot").unwrap_or_else(|_| String::from(r"C:\Windows"));
        std::path::Path::new(&root).join("System32").join(name)
    }

    pub(super) fn open_icon_picker(&mut self) {
        let target_pe = self.editor_target_pe_path();
        let initial = target_pe
            .clone()
            .unwrap_or_else(|| Self::system_icon_dll("shell32.dll"));
        if let Some(session) = &self.editor {
            session
                .window
                .set_icon_picker_has_target(target_pe.is_some());
        }
        self.load_pe_icons_in_picker(initial, false);
    }

    pub(super) fn icon_picker_source_action(&mut self, action: i32) {
        match action {
            0 => self.dialog(DialogKind::EditorPeIcon),
            1 => {
                if let Some(path) = self.editor_target_pe_path() {
                    self.load_pe_icons_in_picker(path, false);
                }
            }
            2 => self.load_pe_icons_in_picker(Self::system_icon_dll("shell32.dll"), false),
            3 => self.load_pe_icons_in_picker(Self::system_icon_dll("imageres.dll"), false),
            _ => {}
        }
    }

    pub(super) fn load_pe_icons_in_picker(&mut self, path: PathBuf, auto_apply_single: bool) {
        let has_target = self.editor_target_pe_path().is_some();
        let Some(session) = &mut self.editor else {
            return;
        };
        session.icon_picker_epoch = session.icon_picker_epoch.wrapping_add(1);
        session.icon_picker_source = Some(path.clone());
        let epoch = session.icon_picker_epoch;
        let generation = session.generation;
        let scale = session.window.window().scale_factor().max(1.0);
        let preview_edge = raptim::icons::target_physical_edge(32, scale).clamp(32, 64);
        session.window.set_icon_picker_has_target(has_target);
        session
            .window
            .set_icon_picker_source(path.to_string_lossy().as_ref().into());
        session.window.set_icon_picker_error("".into());
        session.window.set_icon_picker_selected(-1);
        session.window.set_icon_picker_items(ModelRc::default());
        session.window.set_icon_picker_loading(true);
        session.window.set_icon_picker_open(true);
        session.window.invoke_reset_icon_picker_scroll();
        session.window.invoke_focus_icon_picker();
        let sink = self.events.clone();
        std::thread::spawn(move || {
            let result = raptim::icons::list_pe_icon_previews(&path, preview_edge, 1024)
                .map_err(|e| e.to_string());
            sink.send(AppEvent::EditorPeIconsReady {
                generation,
                epoch,
                source: path,
                auto_apply_single,
                result,
            });
        });
    }

    pub(super) fn finish_pe_icons_loaded(
        &mut self,
        generation: u64,
        epoch: u64,
        source: PathBuf,
        auto_apply_single: bool,
        result: std::result::Result<Vec<raptim::icons::PeIconPreview>, String>,
    ) {
        let matches = self.editor.as_ref().is_some_and(|s| {
            s.generation == generation
                && s.icon_picker_epoch == epoch
                && s.window.get_icon_picker_open()
        });
        if !matches {
            return;
        }
        match result {
            Ok(previews) => {
                if auto_apply_single && previews.len() == 1 {
                    let only_index = previews[0].index;
                    if let Some(session) = &mut self.editor {
                        session.icon_picker_source = Some(source);
                    }
                    self.apply_pe_icon_from_picker(only_index);
                    return;
                }
                let options: Vec<PeIconOption> = previews
                    .into_iter()
                    .map(|p| PeIconOption {
                        index: p.index,
                        image: raptim::icons::to_slint_image(&p.pixels),
                    })
                    .collect();
                let first_selected = options.first().map_or(-1, |o| o.index);
                if let Some(session) = &mut self.editor {
                    session.icon_picker_source = Some(source);
                    session.window.set_icon_picker_loading(false);
                    session.window.set_icon_picker_error("".into());
                    session.window.set_icon_picker_selected(first_selected);
                    session
                        .window
                        .set_icon_picker_items(Rc::new(VecModel::from(options)).into());
                    session.window.invoke_reset_icon_picker_scroll();
                }
            }
            Err(err) => {
                if let Some(session) = &self.editor {
                    session.window.set_icon_picker_loading(false);
                    session.window.set_icon_picker_error(err.into());
                    session.window.set_icon_picker_items(ModelRc::default());
                    session.window.set_icon_picker_selected(-1);
                }
            }
        }
    }

    pub(super) fn apply_pe_icon_from_picker(&mut self, index: i32) {
        if index < 0 {
            return;
        }
        let Some(session) = &mut self.editor else {
            return;
        };
        let Some(source) = session.icon_picker_source.clone() else {
            return;
        };
        session.icon_picker_epoch = session.icon_picker_epoch.wrapping_add(1);
        let epoch = session.icon_picker_epoch;
        let generation = session.generation;
        session.window.set_icon_picker_loading(true);
        session.window.set_icon_picker_error("".into());
        let sink = self.events.clone();
        std::thread::spawn(move || {
            let result =
                raptim::icons::extract_pe_icon_encoded(&source, index).map_err(|e| e.to_string());
            sink.send(AppEvent::EditorPeIconApplied {
                generation,
                epoch,
                result,
            });
        });
    }

    pub(super) fn finish_pe_icon_applied(
        &mut self,
        generation: u64,
        epoch: u64,
        result: std::result::Result<Vec<u8>, String>,
    ) {
        let matches = self
            .editor
            .as_ref()
            .is_some_and(|s| s.generation == generation && s.icon_picker_epoch == epoch);
        if !matches {
            return;
        }
        match result {
            Ok(icon) => {
                self.icon_epoch += 1;
                self.icon_pending = false;
                if let Some(session) = &mut self.editor {
                    session.window.set_entry_icon(raptim::icons::display(&icon));
                    session.icon = icon;
                    session.icon_attempted = true;
                    session.window.set_error("".into());
                }
                self.close_icon_picker();
            }
            Err(err) => {
                if let Some(session) = &self.editor {
                    session.window.set_icon_picker_loading(false);
                    session.window.set_icon_picker_error(err.into());
                }
            }
        }
    }

    pub(super) fn close_icon_picker(&mut self) {
        if let Some(session) = &mut self.editor {
            session.icon_picker_epoch = session.icon_picker_epoch.wrapping_add(1);
            session.window.set_icon_picker_open(false);
            session.window.set_icon_picker_loading(false);
            session.window.set_icon_picker_error("".into());
            session.window.set_icon_picker_selected(-1);
            session.window.set_icon_picker_items(ModelRc::default());
            session.window.invoke_focus_name();
        }
    }
}

fn keystroke_fields(ui: &EditorWindow) -> raptim::hotkey::KeystrokeInput {
    raptim::hotkey::KeystrokeInput {
        ctrl: ui.get_key_ctrl(),
        alt: ui.get_key_alt(),
        shift: ui.get_key_shift(),
        win: ui.get_key_win(),
        primary: ui.get_key_input().trim().into(),
    }
}

fn set_keystroke_fields(ui: &EditorWindow, input: raptim::hotkey::KeystrokeInput) {
    ui.set_key_ctrl(input.ctrl);
    ui.set_key_alt(input.alt);
    ui.set_key_shift(input.shift);
    ui.set_key_win(input.win);
    ui.set_key_input(input.primary.into());
}

pub(super) fn open_editor(app: &Rc<RefCell<App>>, id: i64) -> bool {
    open_editor_in(app, id, None)
}

pub(super) fn open_editor_in(app: &Rc<RefCell<App>>, id: i64, destination: Option<i64>) -> bool {
    let mut state = app.borrow_mut();
    if id != 0 && state.main.get_batch_mode() {
        return false;
    }
    if state.file_dialog_open() {
        state.status(raptim::i18n::t(
            "请先关闭文件选择窗口",
            "Please close the file dialog first",
        ));
        return false;
    }
    if !state.allowed(ShowSource::Editor) {
        return false;
    }
    state.user_summon_edge();
    if let Some(session) = &state.editor
        && (session.original.id == id || state.editor_dirty())
    {
        if session.original.id != id {
            session.window.set_error(
                raptim::i18n::t(
                    "请先保存或取消当前编辑",
                    "Save or discard the current edit first",
                )
                .into(),
            );
        }
        session.window.set_topmost_window(state.child_topmost());
        let _ = state.show_child_window(
            session.window.window(),
            windowing::ChildScale {
                initial: None,
                min: EDITOR_MIN_LOGICAL,
                mode: windowing::ScaleMode::Full,
            },
        );
        state.sync_all_scale_themes();
        state.apply_theme();
        return session.original.id == id;
    }
    if id != 0
        && state
            .entries
            .iter()
            .find(|e| e.id == id)
            .is_some_and(|e| state.settings.is_linked_category(e.collection_id))
    {
        state.status(raptim::i18n::t(
            "关联文件夹分类为只读镜像，不支持编辑项目",
            "Linked folder categories are read-only mirrors; items cannot be edited",
        ));
        return false;
    }
    let default_category = if id == 0 {
        let requested = destination.map(|category| state.category_for(category));
        if let Some(cat) = requested {
            if state.settings.is_linked_category(cat) {
                state.status(raptim::i18n::t(
                    "关联文件夹分类为只读镜像，不能手动添加项目",
                    "Linked folder categories are read-only mirrors; cannot add items manually",
                ));
                return false;
            }
            cat
        } else if !state.settings.is_linked_category(state.collection) {
            state.collection
        } else if let Some(fallback) = state
            .collections
            .iter()
            .find(|c| c.parent_id.is_some() && !state.settings.is_linked_category(c.id))
            .map(|c| c.id)
        {
            fallback
        } else {
            state.status(raptim::i18n::t(
                "所有子分类均已关联文件夹，请先新建普通子分类",
                "All subcategories are linked to folders; create a regular category first",
            ));
            return false;
        }
    } else {
        state.collection
    };
    state.drop_editor();
    let entry = if id == 0 {
        Entry {
            icon: Vec::new(),
            id: 0,
            collection_id: default_category,
            name: String::new(),
            aliases: String::new(),
            notes: String::new(),
            target: Target::Program {
                path: String::new(),
                arguments: String::new(),
                working_dir: String::new(),
                elevated: false,
                show: ShowMode::default(),
            },
            position: 0,
        }
    } else {
        let Some(mut entry) = state.entries.iter().find(|e| e.id == id).cloned() else {
            return false;
        };
        entry.icon = match state.store.icon_bytes(id) {
            Ok(icon) => icon,
            Err(error) => {
                state.status(error);
                return false;
            }
        };
        entry
    };
    let ui = match EditorWindow::new() {
        Ok(ui) => ui,
        Err(e) => {
            state.status(e);
            return false;
        }
    };
    ui.global::<I18n>().set_en(raptim::i18n::is_en());
    App::sync_theme_scale_for(
        ui.window(),
        &ui.global::<Theme>(),
        windowing::ScaleMode::Full,
    );
    ui.set_entry_icon(raptim::icons::display(&entry.icon));
    ui.set_entry_name(entry.name.clone().into());
    if let Target::Keystroke { keys } = &entry.target {
        set_keystroke_fields(&ui, raptim::hotkey::KeystrokeInput::from_keys(keys));
    } else {
        ui.set_target(entry.target.value().into());
    }
    ui.set_aliases(entry.aliases.clone().into());
    ui.set_notes(entry.notes.clone().into());
    ui.set_editing(id != 0);
    ui.set_kind(entry.target.kind_index());
    ui.set_system_action_names(system_action_labels());
    ui.set_system_action_icons(
        Rc::new(VecModel::from(
            SystemAction::ALL
                .iter()
                .copied()
                .map(raptim::icons::system_action_icon)
                .collect::<Vec<_>>(),
        ))
        .into(),
    );
    ui.set_system_action_index(match &entry.target {
        Target::SystemAction { action } => action.index() as i32,
        _ => 0,
    });
    ui.set_show_mode(match &entry.target {
        Target::Program { show, .. } | Target::Shortcut { show, .. } => show.index(),
        _ => 0,
    });
    if let Target::Program {
        arguments,
        working_dir,
        elevated,
        ..
    } = &entry.target
    {
        ui.set_arguments(arguments.clone().into());
        ui.set_working_dir(working_dir.clone().into());
        ui.set_elevated(*elevated);
    }
    let editor = ui.as_weak();
    ui.on_target_edited(move || {
        if let Some(window) = editor.upgrade()
            && !window.get_editing()
            && matches!(window.get_kind(), 0..=2)
        {
            let target = window.get_target();
            let value = target.trim().to_ascii_lowercase();
            if (value.starts_with("https://") || value.starts_with("http://"))
                && normalize_url(&value).is_some()
            {
                window.set_kind(3);
            }
        }
    });
    ui.set_collection_id(entry.collection_id as i32);
    ui.set_collection_name(state.collection_name(entry.collection_id));
    ui.set_collection_open(false);
    ui.set_collection_cursor(0);
    macro_rules! bind {
        ($method:ident, $action:expr) => {{
            let weak = Rc::downgrade(app);
            ui.$method(move || {
                if let Some(app) = weak.upgrade() {
                    ($action)(&mut app.borrow_mut());
                }
            });
        }};
    }
    bind!(on_pick_app, |s: &mut App| s.open_app_picker());
    {
        let weak = Rc::downgrade(app);
        ui.on_system_action_changed(move |idx| {
            if let Some(app) = weak.upgrade() {
                let s = app.borrow_mut();
                if let Some(session) = &s.editor {
                    let action = SystemAction::from_index(idx);
                    session.window.set_target(action.code().into());
                    let cur_name = session.window.get_entry_name();
                    let is_default_or_empty = cur_name.trim().is_empty()
                        || SystemAction::ALL.iter().any(|a| {
                            a.label_for(raptim::i18n::Locale::ZhCn) == cur_name.as_str()
                                || a.label_for(raptim::i18n::Locale::EnUs) == cur_name.as_str()
                        });
                    if is_default_or_empty {
                        session.window.set_entry_name(action.label().into());
                    }
                    session.window.set_error("".into());
                }
            }
        });
    }
    let editor = ui.as_weak();
    ui.on_key_edited(move |text| {
        if let Some(ui) = editor.upgrade()
            && text.contains('+')
            && !ui.get_composing()
        {
            let mut input = keystroke_fields(&ui);
            input.merge_keys(&text);
            if input.primary != text.as_str() {
                set_keystroke_fields(&ui, input);
            }
        }
    });
    bind!(on_pick_collection, |s: &mut App| s.pick_collection());
    bind!(on_picker_refilter, |s: &mut App| s.refresh_app_list());
    {
        let weak = Rc::downgrade(app);
        ui.on_picker_confirm(move |aumid, name| {
            if let Some(app) = weak.upgrade() {
                app.borrow_mut()
                    .choose_app(aumid.to_string(), name.to_string());
            }
        });
    }
    {
        let weak = Rc::downgrade(app);
        ui.on_collection_node(move |id| {
            if let Some(app) = weak.upgrade() {
                app.borrow_mut().collection_node(id);
            }
        });
        let weak = Rc::downgrade(app);
        ui.on_collection_key(move |delta| {
            if let Some(app) = weak.upgrade() {
                app.borrow_mut().collection_key(delta);
            }
        });
    }
    bind!(on_save, |s: &mut App| s.save_editor());
    bind!(on_cancel, |s: &mut App| s.cancel_editor());
    bind!(on_browse, |s: &mut App| s.dialog(DialogKind::EditorTarget));
    bind!(on_browse_working_dir, |s: &mut App| s
        .dialog(DialogKind::EditorWorkingDir));
    bind!(on_browse_icon, |s: &mut App| s
        .dialog(DialogKind::EditorIcon));
    bind!(on_open_icon_picker, |s: &mut App| s.open_icon_picker());
    {
        let weak = Rc::downgrade(app);
        ui.on_icon_picker_source_action(move |action| {
            if let Some(app) = weak.upgrade() {
                app.borrow_mut().icon_picker_source_action(action);
            }
        });
    }
    {
        let weak = Rc::downgrade(app);
        ui.on_icon_picker_confirm(move |index| {
            if let Some(app) = weak.upgrade() {
                app.borrow_mut().apply_pe_icon_from_picker(index);
            }
        });
    }
    bind!(on_icon_picker_close, |s: &mut App| s.close_icon_picker());
    bind!(on_reset_icon, |s: &mut App| s.extract_editor_icon());
    let weak = Rc::downgrade(app);
    ui.on_convert_path(move |relative| {
        if let Some(app) = weak.upgrade() {
            app.borrow_mut().convert_editor_path(relative);
        }
    });
    bind!(on_discard, |s: &mut App| {
        s.drop_editor();
        if s.quitting {
            s.request_quit();
        }
    });
    bind!(on_keep_editing, |s: &mut App| {
        s.quitting = false;
        if let Some(session) = &s.editor {
            session.window.invoke_focus_name();
        }
    });
    let weak = Rc::downgrade(app);
    ui.window().on_close_requested(move || {
        if let Some(app) = weak.upgrade() {
            if let Ok(mut app) = app.try_borrow_mut() {
                app.cancel_editor();
            } else {
                let retry = weak.clone();
                slint::Timer::single_shot(Duration::ZERO, move || {
                    if let Some(app) = retry.upgrade()
                        && let Ok(mut app) = app.try_borrow_mut()
                    {
                        app.cancel_editor();
                    }
                });
            }
        }
        slint::CloseRequestResponse::KeepWindowShown
    });
    let drop_sink = state.events.clone();
    let generation = state.editor_generation;
    let drop_settled = std::sync::Arc::new(std::sync::atomic::AtomicBool::new(false));
    let frame_drop_settled = std::sync::Arc::clone(&drop_settled);
    let weak = ui.as_weak();
    let compose_weak = ui.as_weak();
    install_keys(
        ui.window(),
        state.events.clone(),
        move |key| {
            use slint::winit_030::winit::keyboard::{Key, NamedKey};
            let Some(ui) = weak.upgrade() else {
                return false;
            };
            if key.logical == &Key::Named(NamedKey::Escape) {
                ui.invoke_cancel();
                true
            } else if key.modifiers.control_key()
                && !key.modifiers.alt_key()
                && key.logical == &Key::Named(NamedKey::Enter)
                && !ui.get_discard_confirm()
                && !ui.get_collection_open()
                && !ui.get_picker_open()
                && !ui.get_icon_picker_open()
            {
                ui.invoke_save();
                true
            } else {
                false
            }
        },
        move |event| {
            if !frame_drop_settled.load(std::sync::atomic::Ordering::Relaxed)
                && matches!(
                    event,
                    slint::winit_030::winit::event::WindowEvent::Focused(_)
                        | slint::winit_030::winit::event::WindowEvent::Resized(_)
                        | slint::winit_030::winit::event::WindowEvent::RedrawRequested
                )
            {
                drop_sink.send(AppEvent::EnsureEditorDrop(generation));
            }
        },
        move |active| {
            if let Some(ui) = compose_weak.upgrade() {
                ui.set_composing(active);
            }
        },
        None,
    );
    ui.set_topmost_window(state.child_topmost());
    let editor_initial = state.editor_base_logical;
    let parent_work = platform::geometry(state.main.window()).map(|(_, w)| w);
    let parent_os_scale = platform::os_scale_factor(state.main.window());
    let (init_w, init_h) = windowing::initial_child_logical_size_for_work(
        editor_initial,
        parent_os_scale,
        windowing::ui_scale_percent(),
        parent_work,
        windowing::ScaleMode::Full,
    );
    ui.window()
        .set_size(slint::LogicalSize::new(init_w, init_h));
    state.editor = Some(EditorSession {
        _drop: None,
        drop_failed: false,
        drop_settled,
        generation,
        window: ui.clone_strong(),
        icon: entry.icon.clone(),
        icon_attempted: false,
        icon_picker_epoch: 0,
        icon_picker_source: None,
        original: entry,
    });
    if let Err(e) = state.show_child_window(
        ui.window(),
        windowing::ChildScale {
            initial: Some(editor_initial),
            min: EDITOR_MIN_LOGICAL,
            mode: windowing::ScaleMode::Full,
        },
    ) {
        state.drop_editor();
        state.status(e);
        return false;
    }
    state.sync_all_scale_themes();
    state.apply_theme();
    state.sync_poll_timer();
    let sink = state.events.clone();
    slint::Timer::single_shot(Duration::ZERO, move || {
        sink.send(AppEvent::EnsureEditorDrop(generation));
    });
    if state.editor.as_ref().is_some_and(|e| {
        !matches!(e.window.get_kind(), 3 | 6 | 7)
            && e.icon.is_empty()
            && !e.window.get_target().is_empty()
    }) {
        state.extract_editor_icon();
    }
    true
}
