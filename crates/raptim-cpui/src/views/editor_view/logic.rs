//! Pure domain logic, validation, target serialization, keystroke parsing, category tree
//! helpers, and dirty-state tracking for `editor_view`.

use super::EditorState;
use crate::theme::FluentPalette;
use cpui::{Bitmap, Color, IconName};
use raptim_core::{
    hotkey::{self, KeystrokeInput},
    i18n, icons,
    model::{Collection, Entry, Settings, ShowMode, SystemAction, Target, normalize_url},
    paths, platform,
};
use std::{
    collections::HashSet,
    path::{Path, PathBuf},
};

/// Decoded PE icon thumbnail kept in `EditorState` for the icon gallery grid.
#[derive(Clone)]
pub(super) struct PeIconItem {
    pub index: i32,
    pub bitmap: Bitmap,
}

/// Flattened row of the expandable Group -> Category tree selector.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) struct CategoryTreeNode {
    pub id: i64,
    pub parent_id: Option<i64>,
    pub name: String,
    pub expanded: bool,
}

/// Keyboard navigation outcome inside the expandable Category Tree modal.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum TreeKeyStep {
    Cursor(usize),
    ToggleGroup(i64),
    ActivateLeaf(i64),
}

/// All 8 target kinds in canonical `Target::kind_index()` order (`0..=7`).
pub(super) fn kind_options() -> [(i32, &'static str); 8] {
    [
        (0, i18n::t("程序", "Program")),
        (1, i18n::t("文件", "File")),
        (2, i18n::t("文件夹", "Folder")),
        (3, i18n::t("网址", "URL")),
        (4, i18n::t("快捷方式", "Shortcut")),
        (5, i18n::t("应用 AUMID", "App AUMID")),
        (6, i18n::t("系统功能", "System Action")),
        (7, i18n::t("快捷键", "Keystroke")),
    ]
}

/// Window show modes for `Program` and `Shortcut` targets.
pub(super) fn show_mode_options() -> [(i32, &'static str); 3] {
    [
        (0, i18n::t("普通", "Normal")),
        (1, i18n::t("最大化", "Maximized")),
        (2, i18n::t("最小化", "Minimized")),
    ]
}

/// Conditional 3rd icon action button label.
///
/// Hidden (`None`) for `SystemAction`/`Keystroke` (`kind >= 6`) when no custom icon is set;
/// otherwise shows target-appropriate label (`Auto`/`Web`/`App`/`Reset`).
pub(super) fn icon_reset_button_label(kind: i32, has_custom_icon: bool) -> Option<&'static str> {
    if kind >= 6 && !has_custom_icon {
        return None;
    }
    Some(if kind >= 6 {
        i18n::t("默认图标", "Reset")
    } else if kind == 3 {
        i18n::t("网页图标", "Web")
    } else if kind == 5 {
        i18n::t("应用图标", "App")
    } else {
        i18n::t("目标图标", "Auto")
    })
}

/// Fallback vector icon matching each `Target` kind when no custom/native bitmap is present.
pub(super) fn kind_fallback_icon(kind: i32) -> IconName {
    match kind {
        0 => IconName::Terminal,
        1 => IconName::File,
        2 => IconName::Folder,
        3 => IconName::Globe,
        4 => IconName::ExternalLink,
        5 => IconName::Sparkle,
        6 => IconName::Settings,
        _ => IconName::Keyboard,
    }
}

/// Semantic accent tint for fallback vector icons matching `ui/app.slint`.
pub(super) fn kind_accent_color(kind: i32, palette: &FluentPalette) -> Color {
    match kind {
        2 => Color::hex(0xb68422),
        3 => Color::hex(0x278879),
        5 => Color::hex(0x8065b9),
        6 => Color::hex(0x3d7ea6),
        7 => Color::hex(0xc2633c),
        _ => palette.accent,
    }
}

/// In add mode, automatically switches `Program`/`File`/`Folder` to `Url` (`kind = 3`) when
/// the user pastes or types a valid `http://` or `https://` URL.
pub(super) fn maybe_auto_switch_url(editing: bool, kind: &mut i32, raw_target: &str) -> bool {
    if editing || !matches!(*kind, 0..=2) {
        return false;
    }
    let value = raw_target.trim().to_ascii_lowercase();
    if (value.starts_with("https://") || value.starts_with("http://"))
        && normalize_url(&value).is_some()
    {
        *kind = 3;
        return true;
    }
    false
}

/// Parses and merges combo text (e.g. `Ctrl+Shift+S`) typed or pasted into the keystroke primary
/// field into the modifier toggle booleans + primary key text. Skips while IME is composing.
pub(super) fn merge_keystroke_text(
    ctrl: &mut bool,
    alt: &mut bool,
    shift: &mut bool,
    win: &mut bool,
    primary: &mut String,
    composing: bool,
) -> bool {
    if composing || !primary.contains('+') {
        return false;
    }
    let mut input = KeystrokeInput {
        ctrl: *ctrl,
        alt: *alt,
        shift: *shift,
        win: *win,
        primary: String::new(),
    };
    input.merge_keys(primary);
    let changed = input.ctrl != *ctrl
        || input.alt != *alt
        || input.shift != *shift
        || input.win != *win
        || input.primary != *primary;
    if changed {
        *ctrl = input.ctrl;
        *alt = input.alt;
        *shift = input.shift;
        *win = input.win;
        *primary = input.primary;
    }
    changed
}

/// Produces the canonical or raw keystroke string from the 4 modifier toggles and primary key text.
pub(super) fn keystroke_value(
    ctrl: bool,
    alt: bool,
    shift: bool,
    win: bool,
    primary: &str,
) -> String {
    KeystrokeInput {
        ctrl,
        alt,
        shift,
        win,
        primary: primary.trim().to_string(),
    }
    .keys()
}

/// Returns `true` iff `collection_id` is an existing, regular (non-linked-folder) subcategory.
pub(super) fn is_valid_editable_category(
    collections: &[Collection],
    settings: &Settings,
    collection_id: i64,
) -> bool {
    collections.iter().any(|c| {
        c.id == collection_id && c.parent_id.is_some() && !settings.is_linked_category(c.id)
    })
}

/// Finds the first non-linked subcategory for default selection when the current category is linked.
pub(super) fn first_regular_category(
    collections: &[Collection],
    settings: &Settings,
) -> Option<i64> {
    collections
        .iter()
        .find(|c| c.parent_id.is_some() && !settings.is_linked_category(c.id))
        .map(|c| c.id)
}

/// Builds the expandable Group -> Category tree excluding read-only linked-folder subcategories
/// and groups that have no regular subcategories.
pub(super) fn build_category_tree_nodes(
    collections: &[Collection],
    settings: &Settings,
    expanded: &HashSet<i64>,
) -> Vec<CategoryTreeNode> {
    let mut nodes = Vec::new();
    for group in collections.iter().filter(|c| c.parent_id.is_none()) {
        let children: Vec<_> = collections
            .iter()
            .filter(|c| c.parent_id == Some(group.id) && !settings.is_linked_category(c.id))
            .collect();
        if children.is_empty() {
            continue;
        }
        let is_expanded = expanded.contains(&group.id);
        nodes.push(CategoryTreeNode {
            id: group.id,
            parent_id: None,
            name: group.name.clone(),
            expanded: is_expanded,
        });
        if is_expanded {
            for child in children {
                nodes.push(CategoryTreeNode {
                    id: child.id,
                    parent_id: Some(group.id),
                    name: child.name.clone(),
                    expanded: false,
                });
            }
        }
    }
    nodes
}

/// Handles keyboard stepping in the category tree (`-1` Up, `1` Down, `2` Right, `-2` Left,
/// `0` Enter).
pub(super) fn step_category_tree(
    nodes: &[CategoryTreeNode],
    cursor: usize,
    direction: i32,
) -> Option<TreeKeyStep> {
    if nodes.is_empty() {
        return None;
    }
    let idx = cursor.min(nodes.len() - 1);
    let node = &nodes[idx];
    let last = nodes.len() - 1;
    match direction {
        -1 => Some(TreeKeyStep::Cursor(idx.saturating_sub(1))),
        1 => Some(TreeKeyStep::Cursor((idx + 1).min(last))),
        2 if node.parent_id.is_none() => {
            if node.expanded {
                (idx + 1 < nodes.len()).then_some(TreeKeyStep::Cursor(idx + 1))
            } else {
                Some(TreeKeyStep::ToggleGroup(node.id))
            }
        }
        -2 if node.parent_id.is_some() => {
            let parent = node.parent_id?;
            nodes
                .iter()
                .position(|n| n.id == parent)
                .map(TreeKeyStep::Cursor)
        }
        -2 if node.expanded => Some(TreeKeyStep::ToggleGroup(node.id)),
        0 => {
            if node.parent_id.is_none() {
                Some(TreeKeyStep::ToggleGroup(node.id))
            } else {
                Some(TreeKeyStep::ActivateLeaf(node.id))
            }
        }
        _ => None,
    }
}

/// Auto-detects target kind when the user picks a file/folder through Browse.
pub(super) fn detect_target_kind_for_path(path: &Path, editing: bool, current_kind: i32) -> i32 {
    let is_shortcut = path
        .extension()
        .and_then(|e| e.to_str())
        .is_some_and(|e| e.eq_ignore_ascii_case("lnk") || e.eq_ignore_ascii_case("url"));
    if !editing {
        if path.is_dir() {
            2
        } else if is_shortcut {
            4
        } else if path.extension().and_then(|e| e.to_str()).is_some_and(|e| {
            e.eq_ignore_ascii_case("exe")
                || e.eq_ignore_ascii_case("bat")
                || e.eq_ignore_ascii_case("cmd")
                || e.eq_ignore_ascii_case("msi")
                || e.eq_ignore_ascii_case("com")
        }) {
            0
        } else {
            1
        }
    } else if is_shortcut {
        4
    } else {
        current_kind
    }
}

/// Returns `true` if `name` is empty or equals any built-in `SystemAction` default label (zh/en).
pub(super) fn is_default_system_action_name(name: &str) -> bool {
    let trimmed = name.trim();
    trimmed.is_empty()
        || SystemAction::ALL.iter().any(|a| {
            a.label_for(i18n::Locale::ZhCn) == trimmed || a.label_for(i18n::Locale::EnUs) == trimmed
        })
}

/// Groups all 42 `SystemAction::ALL` items into their 5 semantic groups, optionally filtered by
/// case-insensitive substring match across both Chinese and English names, groups, and codes.
pub(super) fn system_action_groups(filter: &str) -> Vec<(&'static str, Vec<SystemAction>)> {
    let q = filter.trim().to_lowercase();
    let locale = i18n::locale();
    let mut groups: Vec<(&'static str, Vec<SystemAction>)> = Vec::new();
    for &action in SystemAction::ALL {
        let group_label = action.group_label_for(locale);
        if !q.is_empty() {
            let matches = action
                .label_for(i18n::Locale::ZhCn)
                .to_lowercase()
                .contains(&q)
                || action
                    .label_for(i18n::Locale::EnUs)
                    .to_lowercase()
                    .contains(&q)
                || action
                    .group_label_for(i18n::Locale::ZhCn)
                    .to_lowercase()
                    .contains(&q)
                || action
                    .group_label_for(i18n::Locale::EnUs)
                    .to_lowercase()
                    .contains(&q)
                || action.code().contains(&q);
            if !matches {
                continue;
            }
        }
        if let Some((_, items)) = groups.iter_mut().find(|(label, _)| *label == group_label) {
            items.push(action);
        } else {
            groups.push((group_label, vec![action]));
        }
    }
    groups
}

/// Filters installed `(aumid, display_name)` entries by case-insensitive name or AUMID substring.
pub(super) fn filter_installed_apps<'a>(
    apps: &'a [(String, String)],
    filter: &str,
) -> Vec<&'a (String, String)> {
    let q = filter.trim().to_lowercase();
    apps.iter()
        .filter(|(aumid, name)| {
            q.is_empty() || name.to_lowercase().contains(&q) || aumid.to_lowercase().contains(&q)
        })
        .collect()
}

/// Constructs a typed `Target` from the current `EditorState` form fields.
pub(super) fn build_target(state: &EditorState) -> Target {
    let raw_target = state.target.as_str();
    let value = raw_target.trim().trim_matches('"').to_string();
    match state.kind {
        0 => Target::Program {
            path: value,
            arguments: state.arguments.clone(),
            working_dir: state.working_dir.trim().trim_matches('"').to_string(),
            elevated: state.elevated,
            show: ShowMode::from_index(state.show_mode),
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
            show: ShowMode::from_index(state.show_mode),
        },
        5 => Target::App { aumid: value },
        6 => Target::SystemAction {
            action: SystemAction::from_index(state.system_action_index),
        },
        _ => Target::Keystroke {
            keys: keystroke_value(
                state.key_ctrl,
                state.key_alt,
                state.key_shift,
                state.key_win,
                &state.key_input,
            ),
        },
    }
}

/// Constructs an `Entry` snapshot from the current `EditorState` without checking category
/// mutability (used for exact dirty snapshot comparison and path conversion).
pub(super) fn build_entry_draft_unchecked(state: &EditorState) -> Entry {
    Entry {
        icon: state.icon_bytes.clone(),
        id: state.editing_id,
        collection_id: state.collection_id,
        name: state.name.trim().to_string(),
        aliases: state.aliases.clone(),
        notes: state.notes.clone(),
        target: build_target(state),
        position: state.position,
    }
}

/// Returns `true` iff any editable field (including typed target fields, category, icon, aliases,
/// notes) differs from the initial hydrated snapshot.
pub(super) fn is_editor_dirty(state: &EditorState) -> bool {
    let Some(original) = state.original.as_ref() else {
        return false;
    };
    build_entry_draft_unchecked(state) != *original
}

/// Builds, normalizes, and validates an `Entry` for persistence via `Store::save_entry`.
///
/// Enforces:
/// - Real-time rejection of read-only linked-folder subcategories and missing categories.
/// - Keystroke auto-name when blank (or when editing a keystroke whose name matched its old keys).
/// - Relative-path auto-conversion on newly added entries when `settings.relative_paths` is set.
/// - Unified `Entry::validate` (`validate_name`, URL validation, path validation, `parse_keystroke`
///   including rejection of `Win+L` and `Ctrl+Alt+Delete`).
/// - Rejection of keystrokes colliding with Raptim's enabled global summon hotkey.
pub(super) fn prepare_entry_for_save(
    state: &EditorState,
    collections: &[Collection],
    settings: &Settings,
    data_dir: &Path,
) -> std::result::Result<Entry, String> {
    if settings.is_linked_category(state.collection_id) {
        return Err(i18n::t(
            "关联文件夹分类为只读镜像，不能保存项目到该分类",
            "Linked folder categories are read-only mirrors; items cannot be saved here.",
        )
        .into());
    }
    if !is_valid_editable_category(collections, settings, state.collection_id) {
        return Err(i18n::t(
            "请选择有效的普通子分类",
            "Please select a valid regular subcategory.",
        )
        .into());
    }
    if let Some(orig) = &state.original
        && orig.id != 0
        && settings.is_linked_category(orig.collection_id)
    {
        return Err(i18n::t(
            "关联文件夹分类为只读镜像，不支持编辑项目",
            "Linked folder categories are read-only mirrors; items cannot be edited.",
        )
        .into());
    }

    let mut entry = build_entry_draft_unchecked(state);

    if let Target::Keystroke { keys } = &entry.target
        && (entry.name.is_empty()
            || state.original.as_ref().is_some_and(|orig| {
                matches!(&orig.target, Target::Keystroke { keys: old } if *old == entry.name)
            }))
    {
        entry.name.clone_from(keys);
    }

    if entry.id == 0
        && settings.relative_paths
        && let Ok(converted) = paths::convert_target(&entry.target, data_dir, true)
    {
        entry.target = converted;
    }

    entry.validate().map_err(|e| e.to_string())?;

    if let Target::Keystroke { keys } = &entry.target
        && settings.hotkey_enabled
        && let (Ok(k), Ok(global)) = (
            hotkey::parse_keystroke(keys),
            hotkey::parse(&settings.hotkey),
        )
        && k.modifiers == global.modifiers
        && k.key == global.key
    {
        return Err(i18n::t(
            "该快捷键与 Raptim 全局呼出热键相同，会触发自身而非目标窗口",
            "This keystroke matches Raptim's global hotkey and would summon Raptim itself.",
        )
        .into());
    }

    Ok(entry)
}

/// Whether explicit save should trigger an online favicon fetch in the background.
/// Respects offline-first policy: only after saving a new URL, a changed URL, a URL whose
/// custom icon was cleared to default, or when the user explicitly clicked "Web" (`force_refetch`).
pub(super) fn should_fetch_url_favicon(
    saved: &Entry,
    original: Option<&Entry>,
    force_refetch: bool,
) -> bool {
    if !matches!(saved.target, Target::Url { .. }) || !saved.icon.is_empty() {
        return false;
    }
    if force_refetch {
        return true;
    }
    match original {
        None => true,
        Some(orig) if orig.id == 0 => true,
        Some(orig) => orig.target != saved.target || !orig.icon.is_empty(),
    }
}

/// Whether explicit save should trigger background local native icon extraction.
pub(super) fn should_extract_local_icon(saved: &Entry) -> bool {
    saved.icon.is_empty()
        && !matches!(
            saved.target,
            Target::Url { .. } | Target::SystemAction { .. } | Target::Keystroke { .. }
        )
}

/// Resolves the current target (or `.lnk` target) to an existing PE icon container if available.
pub(super) fn resolve_target_pe_path(kind: i32, target: &str, data_dir: &Path) -> Option<PathBuf> {
    if !matches!(kind, 0 | 1 | 4) {
        return None;
    }
    let raw = target.trim().trim_matches('"');
    if raw.is_empty() {
        return None;
    }
    let abs = paths::absolute(raw, data_dir);
    if icons::is_pe_icon_container(&abs) && abs.is_file() {
        return Some(abs);
    }
    if abs
        .extension()
        .and_then(|e| e.to_str())
        .is_some_and(|e| e.eq_ignore_ascii_case("lnk"))
        && let Some(resolved) = platform::resolve_lnk_file(&abs)
    {
        let target_abs = paths::absolute(resolved.value(), data_dir);
        if icons::is_pe_icon_container(&target_abs) && target_abs.is_file() {
            return Some(target_abs);
        }
    }
    None
}

/// Picks the best initial directory for icon file/PE dialogs.
pub(super) fn resolve_icon_initial_dir(
    kind: i32,
    target: &str,
    icon_picker_source: Option<&Path>,
    data_dir: &Path,
) -> Option<PathBuf> {
    if let Some(source) = icon_picker_source
        && let Some(parent) = source.parent()
        && parent.is_dir()
    {
        return Some(parent.to_path_buf());
    }
    if !matches!(kind, 0..=2 | 4) {
        return None;
    }
    let raw = target.trim().trim_matches('"');
    if raw.is_empty() {
        return None;
    }
    let abs = paths::absolute(raw, data_dir);
    if abs.is_dir() {
        Some(abs)
    } else {
        abs.parent().filter(|p| p.is_dir()).map(PathBuf::from)
    }
}

/// Returns `%SystemRoot%\System32\<name>` for system icon libraries (`shell32.dll`, `imageres.dll`).
pub(super) fn system_icon_dll(name: &str) -> PathBuf {
    let root = std::env::var("SystemRoot").unwrap_or_else(|_| String::from(r"C:\Windows"));
    Path::new(&root).join("System32").join(name)
}

/// Returns `true` when a dropped file is a supported custom icon image or PE icon container.
pub(super) fn is_supported_drop_icon_file(path: &Path) -> bool {
    if icons::is_pe_icon_container(path) {
        return true;
    }
    path.extension()
        .and_then(|e| e.to_str())
        .is_some_and(|ext| {
            matches!(
                ext.to_ascii_lowercase().as_str(),
                "png" | "jpg" | "jpeg" | "ico"
            )
        })
}
