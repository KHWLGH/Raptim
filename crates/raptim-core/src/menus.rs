//! Owned Fluent popup trees; native tracking keeps keyboard and monitor placement reliable.
//!
//! Trees are built here from plain typed data so their contents and strongly typed [`MenuCommand`]
//! bindings are provable without a window: `fluent_menu::show` requires a live HWND, while [`build`]
//! assigns sequential `1..=N` Win32 command IDs and [`BuiltMenu::resolve`] maps the chosen ID back
//! to its exact [`MenuCommand`] in O(1) without fragile integer base arithmetic.

use crate::model::LayoutMode;

/// A context menu row that shows a contact card is a bug, not a default: every action must name
/// its own glyph. Kept as a constant so tests can forbid it.
const DEFAULT_ICON: char = '\u{e8a5}';

/// Which surface opened the native popup menu.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum MenuKind {
    /// Titlebar "More" (`...`) menu.
    More,
    /// Right-click or context key on a single project entry.
    Entry,
    /// Right-click on a top-level group tab.
    Group,
    /// Right-click on a subcategory row or waterfall section header.
    Category,
    /// Right-click on blank workspace area.
    Blank,
}

/// Strongly typed action bound to a leaf [`MenuItem`].
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum MenuCommand {
    // Manage & view commands
    AddItem,
    AddFiles,
    ScanInstalledApps,
    ToggleBatchMode,
    SortByName,
    SetIconSize(u8),
    ToggleIconLabels,
    ToggleSingleLineIconLabels,
    SetLayout(LayoutMode),
    ToggleWaterfall,
    SetWaterfallFoldAll { collapsed: bool },

    // App & maintenance commands
    BackupDatabase,
    RestoreBackup,
    ImportData,
    CheckBrokenItems,
    ConvertPaths { relative: bool },
    OpenDataFolder,
    RestoreWindowPosition,
    OpenSettings,
    Quit,

    // Entry commands
    OpenEntry,
    RunEntryAsAdmin,
    OpenEntryLocation,
    CopyEntryTarget,
    EditEntry,
    MoveEntryTo(i64),
    CopyEntryTo(i64),
    ReorderEntry(i32),
    NativeContextMenu,
    RelocateEntry,
    CreateDesktopShortcut,
    RefreshEntryIcon,
    ConvertEntryPath { relative: bool },
    DeleteEntry,

    // Collection & linked-folder commands
    NewGroup,
    NewSiblingCategory,
    NewChildCategory,
    RenameCollection,
    SetCollectionIcon,
    ClearCollectionIcon,
    ReorderCollection(i32),
    MoveCategoryToGroup(i64),
    DeleteCollection,
    LinkFolder,
    RefreshLinkedFolder,
    OpenLinkedFolder,
    UnlinkFolder,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct MenuItem {
    pub label: String,
    pub command: u32,
    pub enabled: bool,
    pub children: Vec<MenuItem>,
    pub icon: char,
    /// A thin rule between sections. Drawn by us rather than `MFT_SEPARATOR` alone so it follows
    /// the Fluent palette, and kept disabled so menu tracking skips it.
    pub separator: bool,
}

impl MenuItem {
    pub fn action(label: impl Into<String>, command: u32) -> Self {
        Self {
            label: label.into(),
            command,
            enabled: true,
            children: vec![],
            icon: DEFAULT_ICON,
            separator: false,
        }
    }

    fn submenu(label: impl Into<String>, children: Vec<Self>) -> Self {
        Self {
            label: label.into(),
            command: 0,
            enabled: true,
            children,
            icon: '\u{e8b7}',
            separator: false,
        }
    }

    pub fn separator() -> Self {
        Self {
            label: String::new(),
            command: 0,
            enabled: false,
            children: vec![],
            icon: ' ',
            separator: true,
        }
    }

    pub fn disabled(mut self, disabled: bool) -> Self {
        self.enabled = !disabled;
        self
    }

    pub fn icon(mut self, icon: char) -> Self {
        self.icon = icon;
        self
    }
}

/// Top-level group node for "Move to" / "Move to Group" submenus.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct MenuNode {
    pub id: i64,
    pub name: String,
}

/// Selectable subcategory destination for "Move to" / "Copy to" submenus.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct MenuDestination {
    pub id: i64,
    pub name: String,
    pub parent: i64,
    /// The entry this menu is about already lives here, so moving or copying to it is a no-op.
    pub holds_entry: bool,
    /// Destination category is a read-only linked folder mirror.
    pub linked: bool,
}

/// The project a context menu was opened on (`kind` is `Target::kind_index`: 0..=7).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct MenuEntry {
    pub kind: i32,
}

/// Snapshot of UI state needed to construct a popup menu tree without holding borrows while the
/// modal Win32 menu loop runs.
#[derive(Clone, Debug, Default)]
pub struct MenuContext {
    pub target: Option<MenuEntry>,
    pub layout: LayoutMode,
    pub show_icon_labels: bool,
    pub single_line_icon_labels: bool,
    pub hide_category_rail: bool,
    pub icon_size: u8,
    pub skip_entry_delete_confirm: bool,
    pub has_collection_icon: bool,
    /// An editor session, an import or a file dialog is open, so batch mode cannot start.
    pub batch_blocked: bool,
    pub can_move_up: bool,
    pub can_move_down: bool,
    /// True when the targeted category or item's category is a read-only linked folder mirror.
    pub linked_target: bool,
    pub groups: Vec<MenuNode>,
    pub destinations: Vec<MenuDestination>,
}

/// Popup menu tree paired with its sequential `1..=N` Win32 command lookup table.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct BuiltMenu {
    pub items: Vec<MenuItem>,
    commands: Vec<MenuCommand>,
}

impl BuiltMenu {
    pub fn is_empty(&self) -> bool {
        self.items.is_empty()
    }

    pub fn resolve(&self, id: u32) -> Option<MenuCommand> {
        id.checked_sub(1)
            .and_then(|idx| self.commands.get(idx as usize).copied())
    }
}

#[derive(Default)]
struct MenuAlloc {
    commands: Vec<MenuCommand>,
}

impl MenuAlloc {
    fn action(&mut self, label: impl Into<String>, cmd: MenuCommand, icon: char) -> MenuItem {
        self.commands.push(cmd);
        let id = u32::try_from(self.commands.len()).expect("menu item count fits u32");
        MenuItem::action(label, id).icon(icon)
    }
}

/// Builds the popup menu tree and typed command table for `kind` in the active locale.
pub fn build(kind: MenuKind, ctx: &MenuContext) -> BuiltMenu {
    build_for_locale(kind, ctx, crate::i18n::locale())
}

pub fn build_for_locale(
    kind: MenuKind,
    ctx: &MenuContext,
    locale: crate::i18n::Locale,
) -> BuiltMenu {
    let mut alloc = MenuAlloc::default();
    let items = build_items(kind, ctx, locale, &mut alloc);
    BuiltMenu {
        items,
        commands: alloc.commands,
    }
}

fn view_submenu(ctx: &MenuContext, locale: crate::i18n::Locale, alloc: &mut MenuAlloc) -> MenuItem {
    let s = |zh, en| crate::i18n::t_for(locale, zh, en);
    let check = |active: bool, fallback: char| if active { '\u{e73e}' } else { fallback };
    let grid = ctx.layout == LayoutMode::IconGrid;
    let mut options = vec![
        alloc.action(
            s("小图标", "Small Icons"),
            MenuCommand::SetIconSize(0),
            check(grid && ctx.icon_size == 0, '\u{e80a}'),
        ),
        alloc.action(
            s("中图标", "Medium Icons"),
            MenuCommand::SetIconSize(1),
            check(grid && ctx.icon_size == 1, '\u{e80a}'),
        ),
        alloc.action(
            s("大图标", "Large Icons"),
            MenuCommand::SetIconSize(2),
            check(grid && ctx.icon_size == 2, '\u{e80a}'),
        ),
        alloc
            .action(
                s("显示图标名称", "Show Icon Labels"),
                MenuCommand::ToggleIconLabels,
                check(ctx.show_icon_labels, '\u{e8d2}'),
            )
            .disabled(!grid),
        alloc
            .action(
                s("单行图标名称", "Single-Line Icon Labels"),
                MenuCommand::ToggleSingleLineIconLabels,
                check(ctx.single_line_icon_labels, '\u{e8d2}'),
            )
            .disabled(!grid || !ctx.show_icon_labels),
        MenuItem::separator(),
        alloc.action(
            s("平铺卡片 · 多列", "Tile Cards · Grid"),
            MenuCommand::SetLayout(LayoutMode::Tile),
            check(ctx.layout == LayoutMode::Tile, '\u{eca5}'),
        ),
        alloc.action(
            s("常规列表 · 双行", "Standard List · 2 Lines"),
            MenuCommand::SetLayout(LayoutMode::RegularList),
            check(ctx.layout == LayoutMode::RegularList, '\u{e8fd}'),
        ),
        alloc.action(
            s("紧凑列表 · 单行", "Compact List · 1 Line"),
            MenuCommand::SetLayout(LayoutMode::CompactList),
            check(ctx.layout == LayoutMode::CompactList, '\u{e8fd}'),
        ),
        MenuItem::separator(),
        alloc.action(
            s("隐藏左侧分类栏（瀑布流）", "Hide Sidebar (Waterfall)"),
            MenuCommand::ToggleWaterfall,
            check(ctx.hide_category_rail, '\u{e8a9}'),
        ),
    ];
    if ctx.hide_category_rail {
        options.push(alloc.action(
            s("展开全部分类", "Expand All Categories"),
            MenuCommand::SetWaterfallFoldAll { collapsed: false },
            '\u{e70d}',
        ));
        options.push(alloc.action(
            s("折叠全部分类", "Collapse All Categories"),
            MenuCommand::SetWaterfallFoldAll { collapsed: true },
            '\u{e70e}',
        ));
    }
    MenuItem::submenu(s("视图", "View"), options).icon('\u{e80a}')
}

fn add_items(
    ctx: &MenuContext,
    locale: crate::i18n::Locale,
    alloc: &mut MenuAlloc,
) -> Vec<MenuItem> {
    let s = |zh, en| crate::i18n::t_for(locale, zh, en);
    let mut items = vec![
        alloc.action(
            s("添加项目…", "Add Item…"),
            MenuCommand::AddItem,
            '\u{e710}',
        ),
        alloc.action(
            s("添加文件…", "Add Files…"),
            MenuCommand::AddFiles,
            '\u{e8b7}',
        ),
        alloc.action(
            s("扫描导入软件…", "Scan Installed Apps…"),
            MenuCommand::ScanInstalledApps,
            '\u{e773}',
        ),
    ];
    if ctx.hide_category_rail {
        items.push(MenuItem::separator());
        items.push(alloc.action(
            s("新建子分类", "New Category"),
            MenuCommand::NewSiblingCategory,
            '\u{e8f4}',
        ));
    }
    items
}

fn build_items(
    kind: MenuKind,
    ctx: &MenuContext,
    locale: crate::i18n::Locale,
    alloc: &mut MenuAlloc,
) -> Vec<MenuItem> {
    let s = |zh, en| crate::i18n::t_for(locale, zh, en);
    match kind {
        MenuKind::More => {
            let add = add_items(ctx, locale, alloc);
            let batch = alloc
                .action(
                    s("多选整理", "Select Multiple"),
                    MenuCommand::ToggleBatchMode,
                    '\u{e73a}',
                )
                .disabled(ctx.batch_blocked);
            let sort = alloc.action(
                s("按名称排序", "Sort by Name"),
                MenuCommand::SortByName,
                '\u{e8cb}',
            );
            let view = view_submenu(ctx, locale, alloc);
            let data_tools = vec![
                alloc.action(
                    s("备份数据库…", "Back up Database…"),
                    MenuCommand::BackupDatabase,
                    '\u{e74e}',
                ),
                alloc.action(
                    s("恢复备份…", "Restore Backup…"),
                    MenuCommand::RestoreBackup,
                    '\u{e8e5}',
                ),
                alloc.action(
                    s("导入数据…", "Import Data…"),
                    MenuCommand::ImportData,
                    '\u{e8b5}',
                ),
                MenuItem::separator(),
                alloc.action(
                    s("检查失效项目…", "Check Broken Items…"),
                    MenuCommand::CheckBrokenItems,
                    '\u{e9ce}',
                ),
                alloc.action(
                    s("转换为相对路径…", "Convert to Relative Paths…"),
                    MenuCommand::ConvertPaths { relative: true },
                    '\u{e8ab}',
                ),
                alloc.action(
                    s("转换为绝对路径…", "Convert to Absolute Paths…"),
                    MenuCommand::ConvertPaths { relative: false },
                    '\u{e8ab}',
                ),
                MenuItem::separator(),
                alloc.action(
                    s("打开数据目录", "Open Data Folder"),
                    MenuCommand::OpenDataFolder,
                    '\u{e8b7}',
                ),
            ];
            vec![
                MenuItem::submenu(s("添加", "Add"), add).icon('\u{e710}'),
                batch,
                sort,
                view,
                MenuItem::separator(),
                MenuItem::submenu(s("数据与维护", "Data & Tools"), data_tools).icon('\u{e81e}'),
                alloc.action(
                    s("恢复窗口位置", "Restore Window Position"),
                    MenuCommand::RestoreWindowPosition,
                    '\u{e8a7}',
                ),
                alloc.action(
                    s("设置…", "Settings…"),
                    MenuCommand::OpenSettings,
                    '\u{e713}',
                ),
                MenuItem::separator(),
                alloc.action(s("退出", "Quit"), MenuCommand::Quit, '\u{f3b1}'),
            ]
        }
        MenuKind::Entry => item_menu(ctx, locale, alloc),
        MenuKind::Group => collection_menu(ctx, true, locale, alloc),
        MenuKind::Category => collection_menu(ctx, false, locale, alloc),
        MenuKind::Blank => {
            if ctx.linked_target {
                let mut items = vec![
                    alloc.action(
                        s("刷新关联文件夹", "Refresh Linked Folder"),
                        MenuCommand::RefreshLinkedFolder,
                        '\u{e72c}',
                    ),
                    alloc.action(
                        s("打开关联文件夹", "Open Linked Folder"),
                        MenuCommand::OpenLinkedFolder,
                        '\u{e8da}',
                    ),
                ];
                if ctx.hide_category_rail {
                    items.push(MenuItem::separator());
                    items.push(alloc.action(
                        s("新建子分类", "New Category"),
                        MenuCommand::NewSiblingCategory,
                        '\u{e8f4}',
                    ));
                }
                items.push(MenuItem::separator());
                items.push(view_submenu(ctx, locale, alloc));
                items
            } else {
                let mut items = add_items(ctx, locale, alloc);
                items.push(MenuItem::separator());
                items.push(
                    alloc
                        .action(
                            s("多选整理", "Select Multiple"),
                            MenuCommand::ToggleBatchMode,
                            '\u{e73a}',
                        )
                        .disabled(ctx.batch_blocked),
                );
                items.push(alloc.action(
                    s("按名称排序", "Sort by Name"),
                    MenuCommand::SortByName,
                    '\u{e8cb}',
                ));
                items.push(MenuItem::separator());
                items.push(view_submenu(ctx, locale, alloc));
                items
            }
        }
    }
}

/// Group -> Category destination cascade submenu. Groups without destinations are omitted.
fn cascade(
    ctx: &MenuContext,
    label: &str,
    icon: char,
    alloc: &mut MenuAlloc,
    make_cmd: impl Fn(i64) -> MenuCommand,
    disabled: impl Fn(&MenuDestination) -> bool,
) -> MenuItem {
    let mut groups = Vec::new();
    for group in &ctx.groups {
        let mut children = Vec::new();
        for d in ctx.destinations.iter().filter(|d| d.parent == group.id) {
            children.push(
                alloc
                    .action(d.name.clone(), make_cmd(d.id), ' ')
                    .disabled(disabled(d)),
            );
        }
        if !children.is_empty() {
            groups.push(MenuItem::submenu(group.name.clone(), children));
        }
    }
    MenuItem::submenu(label, groups).icon(icon)
}

fn item_menu(
    ctx: &MenuContext,
    locale: crate::i18n::Locale,
    alloc: &mut MenuAlloc,
) -> Vec<MenuItem> {
    let s = |zh, en| crate::i18n::t_for(locale, zh, en);
    let kind = ctx.target.as_ref().map(|entry| entry.kind).unwrap_or(0);
    let file = !matches!(kind, 3 | 5 | 6 | 7);
    let virtual_action = matches!(kind, 6 | 7);
    let run_as_admin = matches!(kind, 0 | 4);
    let copy_label = match kind {
        3 => s("复制链接", "Copy link"),
        5 => s("复制应用标识", "Copy App ID"),
        _ => s("复制路径", "Copy Path"),
    };

    let mut items = vec![alloc.action(s("打开", "Open"), MenuCommand::OpenEntry, '\u{e768}')];
    if run_as_admin {
        items.push(alloc.action(
            s("使用管理员打开", "Run as Administrator"),
            MenuCommand::RunEntryAsAdmin,
            '\u{e7ef}',
        ));
    }
    if file {
        items.push(alloc.action(
            s("打开所在位置", "Open File Location"),
            MenuCommand::OpenEntryLocation,
            '\u{e8b7}',
        ));
    }
    if !virtual_action {
        items.push(alloc.action(copy_label, MenuCommand::CopyEntryTarget, '\u{e8c8}'));
    }

    items.push(MenuItem::separator());
    if ctx.linked_target {
        items.push(cascade(
            ctx,
            s("复制到", "Copy to"),
            '\u{e8c8}',
            alloc,
            MenuCommand::CopyEntryTo,
            |d| d.holds_entry || d.linked,
        ));
    } else {
        let edit = alloc.action(s("编辑…", "Edit…"), MenuCommand::EditEntry, '\u{e70f}');
        let move_to = cascade(
            ctx,
            s("移动到", "Move to"),
            '\u{e8de}',
            alloc,
            MenuCommand::MoveEntryTo,
            |d| d.holds_entry || d.linked,
        );
        let copy_to = cascade(
            ctx,
            s("复制到", "Copy to"),
            '\u{e8c8}',
            alloc,
            MenuCommand::CopyEntryTo,
            |d| d.holds_entry || d.linked,
        );
        let reorder_children = vec![
            alloc
                .action(
                    s("前移", "Move Earlier"),
                    MenuCommand::ReorderEntry(-1),
                    '\u{e70e}',
                )
                .disabled(!ctx.can_move_up),
            alloc
                .action(
                    s("后移", "Move Later"),
                    MenuCommand::ReorderEntry(1),
                    '\u{e70d}',
                )
                .disabled(!ctx.can_move_down),
        ];
        items.extend([
            edit,
            move_to,
            copy_to,
            MenuItem::submenu(s("排序", "Reorder"), reorder_children).icon('\u{e8cb}'),
        ]);
    }

    if !virtual_action {
        let mut tools = Vec::new();
        if file {
            tools.push(alloc.action(
                s("Windows 原生菜单", "Windows Context Menu"),
                MenuCommand::NativeContextMenu,
                '\u{e700}',
            ));
            if !ctx.linked_target {
                tools.push(alloc.action(
                    s("重新定位…", "Relocate…"),
                    MenuCommand::RelocateEntry,
                    '\u{e8b7}',
                ));
            }
        }
        tools.push(alloc.action(
            s("创建桌面快捷方式", "Create Desktop Shortcut"),
            MenuCommand::CreateDesktopShortcut,
            '\u{e8a7}',
        ));
        tools.push(alloc.action(
            s("刷新图标缓存", "Refresh Icon"),
            MenuCommand::RefreshEntryIcon,
            '\u{e72c}',
        ));
        if file && !ctx.linked_target {
            tools.push(MenuItem::separator());
            tools.push(alloc.action(
                s("转为相对路径", "Make Relative"),
                MenuCommand::ConvertEntryPath { relative: true },
                '\u{e8ab}',
            ));
            tools.push(alloc.action(
                s("转为绝对路径", "Make Absolute"),
                MenuCommand::ConvertEntryPath { relative: false },
                '\u{e8ab}',
            ));
        }
        items.push(MenuItem::separator());
        items.push(MenuItem::submenu(s("更多操作", "More Actions"), tools).icon('\u{e712}'));
    }

    if !ctx.linked_target {
        items.push(MenuItem::separator());
        let delete_label = if ctx.skip_entry_delete_confirm {
            s("删除", "Delete")
        } else {
            s("删除…", "Delete…")
        };
        items.push(alloc.action(delete_label, MenuCommand::DeleteEntry, '\u{e74d}'));
    }
    items
}

fn collection_menu(
    ctx: &MenuContext,
    is_group: bool,
    locale: crate::i18n::Locale,
    alloc: &mut MenuAlloc,
) -> Vec<MenuItem> {
    let s = |zh, en| crate::i18n::t_for(locale, zh, en);
    let mut items = vec![if is_group {
        alloc.action(
            s("新建分组", "New Group"),
            MenuCommand::NewGroup,
            '\u{e710}',
        )
    } else {
        alloc.action(
            s("新建子分类", "New Category"),
            MenuCommand::NewSiblingCategory,
            '\u{e710}',
        )
    }];
    if is_group {
        items.push(alloc.action(
            s("新建子分类", "New Category"),
            MenuCommand::NewChildCategory,
            '\u{e8f4}',
        ));
    }
    items.push(MenuItem::separator());
    items.push(alloc.action(
        s("重命名…", "Rename…"),
        MenuCommand::RenameCollection,
        '\u{e70f}',
    ));
    items.push(alloc.action(
        s("设置图标…", "Set Icon…"),
        MenuCommand::SetCollectionIcon,
        '\u{e91b}',
    ));
    if ctx.has_collection_icon {
        items.push(alloc.action(
            s("清除图标", "Clear Icon"),
            MenuCommand::ClearCollectionIcon,
            '\u{e894}',
        ));
    }
    let reorder_children = vec![
        alloc
            .action(
                s("前移", "Move Earlier"),
                MenuCommand::ReorderCollection(-1),
                '\u{e70e}',
            )
            .disabled(!ctx.can_move_up),
        alloc
            .action(
                s("后移", "Move Later"),
                MenuCommand::ReorderCollection(1),
                '\u{e70d}',
            )
            .disabled(!ctx.can_move_down),
    ];
    items.push(MenuItem::submenu(s("排序", "Reorder"), reorder_children).icon('\u{e8cb}'));

    if !is_group {
        let groups: Vec<_> = ctx
            .groups
            .iter()
            .map(|group| {
                alloc.action(
                    group.name.clone(),
                    MenuCommand::MoveCategoryToGroup(group.id),
                    ' ',
                )
            })
            .collect();
        items.push(MenuItem::submenu(s("移动到分组", "Move to Group"), groups).icon('\u{e8de}'));
        items.push(MenuItem::separator());
        if ctx.linked_target {
            items.push(alloc.action(
                s("刷新关联文件夹", "Refresh Linked Folder"),
                MenuCommand::RefreshLinkedFolder,
                '\u{e72c}',
            ));
            items.push(alloc.action(
                s("打开关联文件夹", "Open Linked Folder"),
                MenuCommand::OpenLinkedFolder,
                '\u{e8da}',
            ));
            items.push(alloc.action(
                s("更改关联文件夹…", "Change Linked Folder…"),
                MenuCommand::LinkFolder,
                '\u{e8b7}',
            ));
            items.push(alloc.action(
                s("取消关联文件夹", "Unlink Folder"),
                MenuCommand::UnlinkFolder,
                '\u{e711}',
            ));
        } else {
            items.push(alloc.action(
                s("关联文件夹…", "Link Folder…"),
                MenuCommand::LinkFolder,
                '\u{e8b7}',
            ));
        }
    }
    items.push(MenuItem::separator());
    items.push(
        alloc
            .action(
                s("删除…", "Delete…"),
                MenuCommand::DeleteCollection,
                '\u{e74d}',
            )
            .disabled(is_group && ctx.groups.len() == 1),
    );
    items
}

#[cfg(test)]
mod tests {
    use super::*;

    const ALL_KINDS: [MenuKind; 5] = [
        MenuKind::More,
        MenuKind::Entry,
        MenuKind::Group,
        MenuKind::Category,
        MenuKind::Blank,
    ];

    fn walk<'a>(items: &'a [MenuItem], visit: &mut impl FnMut(&'a MenuItem)) {
        for item in items {
            visit(item);
            walk(&item.children, visit);
        }
    }

    #[test]
    fn actionable_commands_are_unique_sequential_and_never_use_default_icon() {
        let ctx = MenuContext {
            target: Some(MenuEntry { kind: 0 }),
            groups: vec![
                MenuNode {
                    id: 1,
                    name: "常用".into(),
                },
                MenuNode {
                    id: 3,
                    name: "工作".into(),
                },
            ],
            destinations: vec![
                MenuDestination {
                    id: 2,
                    name: "默认分类".into(),
                    parent: 1,
                    holds_entry: false,
                    linked: false,
                },
                MenuDestination {
                    id: 4,
                    name: "工具".into(),
                    parent: 1,
                    holds_entry: true,
                    linked: false,
                },
            ],
            ..Default::default()
        };
        for locale in [crate::i18n::Locale::ZhCn, crate::i18n::Locale::EnUs] {
            for kind in ALL_KINDS {
                let menu = build_for_locale(kind, &ctx, locale);
                assert_eq!(menu.resolve(0), None);
                let mut seen = Vec::new();
                walk(&menu.items, &mut |item| {
                    assert_ne!(item.icon, DEFAULT_ICON, "missing icon on '{}'", item.label);
                    if !item.separator && item.children.is_empty() {
                        assert_ne!(item.command, 0);
                        let cmd = menu
                            .resolve(item.command)
                            .expect("every leaf ID must resolve");
                        seen.push(item.command);
                        let is_dynamic_dest = matches!(
                            cmd,
                            MenuCommand::MoveEntryTo(_)
                                | MenuCommand::CopyEntryTo(_)
                                | MenuCommand::MoveCategoryToGroup(_)
                        );
                        if locale == crate::i18n::Locale::EnUs && !is_dynamic_dest {
                            assert!(
                                !item
                                    .label
                                    .chars()
                                    .any(|c| ('\u{4e00}'..='\u{9fff}').contains(&c)),
                                "unexpected CJK in English menu: {}",
                                item.label
                            );
                        }
                    } else {
                        assert_eq!(item.command, 0);
                    }
                });
                let total = seen.len();
                assert_eq!(menu.resolve(total as u32 + 1), None);
                seen.sort_unstable();
                seen.dedup();
                assert_eq!(seen.len(), total);
            }
        }
    }

    #[test]
    fn move_and_copy_commands_carry_exact_ids_at_library_capacity() {
        let count = crate::storage::MAX_COLLECTIONS - 1;
        let ctx = MenuContext {
            groups: vec![MenuNode {
                id: 1,
                name: "root".into(),
            }],
            destinations: (0..count)
                .map(|index| MenuDestination {
                    id: index as i64 + 100_000,
                    parent: 1,
                    name: index.to_string(),
                    holds_entry: false,
                    linked: false,
                })
                .collect(),
            ..Default::default()
        };
        let menu = build(MenuKind::Entry, &ctx);
        let mut moved = Vec::new();
        let mut copied = Vec::new();
        walk(&menu.items, &mut |item| {
            if let Some(cmd) = menu.resolve(item.command) {
                match cmd {
                    MenuCommand::MoveEntryTo(dest) => moved.push((dest, item.label.clone())),
                    MenuCommand::CopyEntryTo(dest) => copied.push((dest, item.label.clone())),
                    _ => {}
                }
            }
        });
        assert_eq!(moved.len(), count);
        assert_eq!(copied.len(), count);
        assert_eq!(moved[0], (100_000, "0".to_string()));
        assert_eq!(
            copied[count - 1],
            (100_000 + count as i64 - 1, (count - 1).to_string())
        );
    }

    #[test]
    fn manage_menus_check_only_the_active_layout_mode() {
        for kind in [MenuKind::More, MenuKind::Blank] {
            for (layout, show_icon_labels) in [
                (LayoutMode::IconGrid, true),
                (LayoutMode::IconGrid, false),
                (LayoutMode::Tile, true),
                (LayoutMode::RegularList, true),
                (LayoutMode::CompactList, false),
            ] {
                let ctx = MenuContext {
                    layout,
                    show_icon_labels,
                    icon_size: 1,
                    ..Default::default()
                };
                let menu = build_for_locale(kind, &ctx, crate::i18n::Locale::EnUs);
                let mut found_labels = false;
                let mut found_tile = false;
                let mut found_regular = false;
                let mut found_compact = false;
                walk(&menu.items, &mut |item| {
                    let Some(cmd) = menu.resolve(item.command) else {
                        return;
                    };
                    match cmd {
                        MenuCommand::ToggleIconLabels => {
                            found_labels = true;
                            assert_eq!(item.enabled, layout == LayoutMode::IconGrid);
                            assert_eq!(
                                item.icon,
                                if show_icon_labels {
                                    '\u{e73e}'
                                } else {
                                    '\u{e8d2}'
                                }
                            );
                        }
                        MenuCommand::SetLayout(LayoutMode::Tile) => {
                            found_tile = true;
                            assert_eq!(
                                item.icon,
                                if layout == LayoutMode::Tile {
                                    '\u{e73e}'
                                } else {
                                    '\u{eca5}'
                                }
                            );
                        }
                        MenuCommand::SetLayout(LayoutMode::RegularList) => {
                            found_regular = true;
                            assert_eq!(
                                item.icon,
                                if layout == LayoutMode::RegularList {
                                    '\u{e73e}'
                                } else {
                                    '\u{e8fd}'
                                }
                            );
                        }
                        MenuCommand::SetLayout(LayoutMode::CompactList) => {
                            found_compact = true;
                            assert_eq!(
                                item.icon,
                                if layout == LayoutMode::CompactList {
                                    '\u{e73e}'
                                } else {
                                    '\u{e8fd}'
                                }
                            );
                        }
                        MenuCommand::SetIconSize(sz) => {
                            if layout != LayoutMode::IconGrid || sz != 1 {
                                assert_eq!(item.icon, '\u{e80a}');
                            } else {
                                assert_eq!(item.icon, '\u{e73e}');
                            }
                        }
                        _ => {}
                    }
                });
                assert!(found_labels && found_tile && found_regular && found_compact);
            }
        }
    }

    #[test]
    fn item_menus_omit_inapplicable_actions_for_virtual_and_url_entries() {
        for entry_kind in 0..=7 {
            let ctx = MenuContext {
                target: Some(MenuEntry { kind: entry_kind }),
                groups: vec![MenuNode {
                    id: 1,
                    name: "Common".into(),
                }],
                destinations: vec![MenuDestination {
                    id: 2,
                    name: "Default".into(),
                    parent: 1,
                    holds_entry: false,
                    linked: false,
                }],
                ..Default::default()
            };
            let menu = build_for_locale(MenuKind::Entry, &ctx, crate::i18n::Locale::EnUs);
            let mut cmds = Vec::new();
            walk(&menu.items, &mut |item| {
                if let Some(cmd) = menu.resolve(item.command) {
                    cmds.push(cmd);
                }
            });
            if matches!(entry_kind, 6 | 7) {
                assert!(!cmds.contains(&MenuCommand::OpenEntryLocation));
                assert!(!cmds.contains(&MenuCommand::CopyEntryTarget));
                assert!(!cmds.contains(&MenuCommand::RunEntryAsAdmin));
                assert!(!cmds.contains(&MenuCommand::NativeContextMenu));
                assert!(!cmds.contains(&MenuCommand::CreateDesktopShortcut));
                assert!(!cmds.contains(&MenuCommand::RefreshEntryIcon));
            }
            assert_eq!(
                cmds.contains(&MenuCommand::RunEntryAsAdmin),
                matches!(entry_kind, 0 | 4)
            );
        }
    }

    #[test]
    fn linked_category_and_item_menus_enforce_readonly_mirror() {
        let ctx = MenuContext {
            target: Some(MenuEntry { kind: 0 }),
            linked_target: true,
            groups: vec![MenuNode {
                id: 1,
                name: "Common".into(),
            }],
            destinations: vec![
                MenuDestination {
                    id: 2,
                    name: "Normal".into(),
                    parent: 1,
                    holds_entry: false,
                    linked: false,
                },
                MenuDestination {
                    id: 3,
                    name: "Linked".into(),
                    parent: 1,
                    holds_entry: true,
                    linked: true,
                },
            ],
            ..Default::default()
        };
        for kind in [MenuKind::Entry, MenuKind::Category, MenuKind::Blank] {
            let menu = build_for_locale(kind, &ctx, crate::i18n::Locale::EnUs);
            let mut cmds = Vec::new();
            walk(&menu.items, &mut |item| {
                if let Some(cmd) = menu.resolve(item.command) {
                    cmds.push(cmd);
                }
            });
            match kind {
                MenuKind::Entry => {
                    for forbidden in [
                        MenuCommand::EditEntry,
                        MenuCommand::ConvertEntryPath { relative: true },
                        MenuCommand::ConvertEntryPath { relative: false },
                        MenuCommand::ReorderEntry(-1),
                        MenuCommand::ReorderEntry(1),
                        MenuCommand::DeleteEntry,
                        MenuCommand::RelocateEntry,
                        MenuCommand::MoveEntryTo(2),
                    ] {
                        assert!(!cmds.contains(&forbidden));
                    }
                    assert!(cmds.contains(&MenuCommand::OpenEntry));
                    assert!(cmds.contains(&MenuCommand::OpenEntryLocation));
                    assert!(cmds.contains(&MenuCommand::NativeContextMenu));
                    assert!(cmds.contains(&MenuCommand::RefreshEntryIcon));
                    assert!(cmds.contains(&MenuCommand::CopyEntryTo(2)));
                }
                MenuKind::Category => {
                    for expected in [
                        MenuCommand::LinkFolder,
                        MenuCommand::RefreshLinkedFolder,
                        MenuCommand::OpenLinkedFolder,
                        MenuCommand::UnlinkFolder,
                    ] {
                        assert!(cmds.contains(&expected));
                    }
                }
                MenuKind::Blank => {
                    assert!(cmds.contains(&MenuCommand::RefreshLinkedFolder));
                    assert!(cmds.contains(&MenuCommand::OpenLinkedFolder));
                    assert!(!cmds.contains(&MenuCommand::AddItem));
                    assert!(!cmds.contains(&MenuCommand::ToggleBatchMode));
                }
                _ => unreachable!(),
            }
        }
    }

    #[test]
    fn delete_label_single_line_toggle_and_collection_icon_commands_follow_context() {
        let mut ctx = MenuContext {
            target: Some(MenuEntry { kind: 0 }),
            layout: LayoutMode::IconGrid,
            show_icon_labels: true,
            single_line_icon_labels: true,
            skip_entry_delete_confirm: false,
            has_collection_icon: false,
            ..Default::default()
        };

        // Delete entry ellipsis reflects skip_entry_delete_confirm.
        let label_of = |kind, ctx: &MenuContext, want| {
            let menu = build_for_locale(kind, ctx, crate::i18n::Locale::EnUs);
            let mut found = None;
            walk(&menu.items, &mut |item| {
                if menu.resolve(item.command) == Some(want) {
                    found = Some((item.label.clone(), item.enabled, item.icon));
                }
            });
            found
        };
        assert_eq!(
            label_of(MenuKind::Entry, &ctx, MenuCommand::DeleteEntry)
                .unwrap()
                .0,
            "Delete…"
        );
        ctx.skip_entry_delete_confirm = true;
        assert_eq!(
            label_of(MenuKind::Entry, &ctx, MenuCommand::DeleteEntry)
                .unwrap()
                .0,
            "Delete"
        );

        // Single-line icon labels enabled only in IconGrid when show_icon_labels is true.
        let (lbl, enabled, icon) = label_of(
            MenuKind::More,
            &ctx,
            MenuCommand::ToggleSingleLineIconLabels,
        )
        .unwrap();
        assert_eq!(lbl, "Single-Line Icon Labels");
        assert!(enabled);
        assert_eq!(icon, '\u{e73e}');

        ctx.show_icon_labels = false;
        assert!(
            !label_of(
                MenuKind::More,
                &ctx,
                MenuCommand::ToggleSingleLineIconLabels
            )
            .unwrap()
            .1
        );
        ctx.show_icon_labels = true;
        ctx.layout = LayoutMode::Tile;
        assert!(
            !label_of(
                MenuKind::More,
                &ctx,
                MenuCommand::ToggleSingleLineIconLabels
            )
            .unwrap()
            .1
        );

        // Collection icon menu items.
        for kind in [MenuKind::Group, MenuKind::Category] {
            ctx.has_collection_icon = false;
            assert!(label_of(kind, &ctx, MenuCommand::SetCollectionIcon).is_some());
            assert!(label_of(kind, &ctx, MenuCommand::ClearCollectionIcon).is_none());
            ctx.has_collection_icon = true;
            assert!(label_of(kind, &ctx, MenuCommand::ClearCollectionIcon).is_some());
        }
    }
}
