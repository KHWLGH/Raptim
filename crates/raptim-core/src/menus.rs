//! Owned Fluent popup trees; native tracking keeps keyboard and monitor placement reliable.
//!
//! Trees are built here, from plain data, so their contents are provable without a window: a real
//! popup needs an HWND (`fluent_menu::show` bails when `native_handle` returns `None`), so this is
//! the only place the menu can be inspected by a test.

/// A context menu row that shows a contact card is a bug, not a default: every action must name
/// its own glyph. Kept as a constant so tests can forbid it.
const DEFAULT_ICON: char = '\u{e8a5}';

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct MenuItem {
    pub label: String,
    pub command: u32,
    pub enabled: bool,
    pub children: Vec<MenuItem>,
    pub icon: char,
    /// A thin rule between sections. Drawn by us rather than `MFT_SEPARATOR` so it follows the
    /// Fluent palette, and kept disabled so menu tracking skips it.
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

/// A group, or a group-level row in a cascade.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct MenuNode {
    pub id: i32,
    pub name: String,
}

/// One selectable destination. `id` order is the command numbering for 移动到/复制到, so the caller
/// must hand these over in the same order it publishes them as `destinations`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct MenuDestination {
    pub id: i32,
    pub name: String,
    pub parent: i32,
    /// The entry this menu is about already lives here, so moving or copying to it is a no-op.
    pub holds_entry: bool,
    /// Destination category is a read-only linked folder mirror.
    pub linked: bool,
}

/// The project a context menu was opened on. `kind` is `Target::kind_index`: 0 program, 1 file,
/// 2 folder, 3 url, 4 shortcut, 5 packaged app.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct MenuEntry {
    pub kind: i32,
}

/// Everything a tree needs, read off the UI before the menu opens. Deliberately free of Slint
/// types: the binary snapshots its state into this, then holds no borrow while the popup is built.
#[derive(Clone, Debug, Default)]
pub struct MenuContext {
    pub target: Option<MenuEntry>,
    pub list_view: bool,
    pub compact_list: bool,
    pub tile_view: bool,
    pub show_icon_labels: bool,
    pub hide_category_rail: bool,
    pub icon_size: i32,
    /// An editor session, an import or a file dialog is open, so batch mode cannot start.
    pub batch_blocked: bool,
    /// Boundaries mirroring `Store::move_entry` for the row this menu targets: the item menu
    /// resolves them against same-collection siblings, the collection menu against siblings under
    /// the same parent. Moving past either end is a silent no-op in storage, so the menu says no.
    pub can_move_up: bool,
    pub can_move_down: bool,
    /// True when the targeted category (kind 3 / 4) or item's category (kind 1) is a read-only
    /// linked folder mirror.
    pub linked_target: bool,
    pub groups: Vec<MenuNode>,
    pub destinations: Vec<MenuDestination>,
}

/// Command bases. `region` and `tree` are the only places allowed to spell these out.
const BATCH_BASE: u32 = 30;
const VIEW_BASE: u32 = 40;
pub const MOVE_BASE: u32 = 100;
pub const COPY_BASE: u32 = MOVE_BASE + crate::storage::MAX_COLLECTIONS as u32;

/// Which dispatch arm of `ui_commands` handles a command. A tree may only emit ids its kind's
/// region accepts; the test over both directions is what keeps the two menus built here from
/// drifting away from the router in the binary.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Region {
    /// Shared with the empty-space menu: batch mode, add, view and sort.
    Manage,
    /// Whole-application commands that only the title-bar 更多 menu offers.
    App,
    /// Commands about one project.
    Item,
    /// Commands about a group or category.
    Collection,
}

pub fn region(kind: i32, command: u32) -> Option<Region> {
    match kind {
        0 => {
            if command == BATCH_BASE
                || (VIEW_BASE..VIEW_BASE + 13).contains(&command)
                || command == VIEW_BASE + 15
                || command == VIEW_BASE + 16
            {
                Some(Region::Manage)
            } else if (1..=10).contains(&command) {
                Some(Region::App)
            } else {
                None
            }
        }
        4 => (command == BATCH_BASE || (VIEW_BASE..VIEW_BASE + 17).contains(&command))
            .then_some(Region::Manage),
        1 => ((1..=4).contains(&command) || (6..=15).contains(&command) || command >= MOVE_BASE)
            .then_some(Region::Item),
        2 => matches!(command, 1..=6).then_some(Region::Collection),
        3 => (matches!(command, 1..=10) || command >= MOVE_BASE).then_some(Region::Collection),
        _ => None,
    }
}

/// The popup tree for `kind`: 0 title-bar 更多, 1 project, 2 group, 3 category, 4 empty project
/// area. Any other kind opens nothing.
pub fn tree(kind: i32, ctx: &MenuContext) -> Vec<MenuItem> {
    tree_for_locale(kind, ctx, crate::i18n::locale())
}

fn view_submenu(ctx: &MenuContext, locale: crate::i18n::Locale) -> MenuItem {
    let s = |zh, en| crate::i18n::t_for(locale, zh, en);
    let check = |active: bool, fallback: char| if active { '\u{e73e}' } else { fallback };
    let grid = !ctx.list_view && !ctx.tile_view;
    let mut options = vec![
        MenuItem::action(s("小图标", "Small Icons"), VIEW_BASE + 2)
            .icon(check(grid && ctx.icon_size == 0, '\u{e80a}')),
        MenuItem::action(s("中图标", "Medium Icons"), VIEW_BASE + 3)
            .icon(check(grid && ctx.icon_size == 1, '\u{e80a}')),
        MenuItem::action(s("大图标", "Large Icons"), VIEW_BASE + 4)
            .icon(check(grid && ctx.icon_size == 2, '\u{e80a}')),
        MenuItem::action(s("显示图标名称", "Show Icon Labels"), VIEW_BASE + 15)
            .icon(check(ctx.show_icon_labels, '\u{e8d2}'))
            .disabled(ctx.list_view || ctx.tile_view),
        MenuItem::separator(),
        MenuItem::action(s("平铺卡片 · 多列", "Tile Cards · Grid"), VIEW_BASE + 16)
            .icon(check(!ctx.list_view && ctx.tile_view, '\u{eca5}')),
        MenuItem::action(
            s("常规列表 · 双行", "Standard List · 2 Lines"),
            VIEW_BASE + 5,
        )
        .icon(check(ctx.list_view && !ctx.compact_list, '\u{e8fd}')),
        MenuItem::action(s("紧凑列表 · 单行", "Compact List · 1 Line"), VIEW_BASE + 8)
            .icon(check(ctx.list_view && ctx.compact_list, '\u{e8fd}')),
        MenuItem::separator(),
        MenuItem::action(
            s("隐藏左侧分类栏（瀑布流）", "Hide Sidebar (Waterfall)"),
            VIEW_BASE + 9,
        )
        .icon(check(ctx.hide_category_rail, '\u{e8a9}')),
    ];
    if ctx.hide_category_rail {
        options.push(
            MenuItem::action(s("展开全部分类", "Expand All Categories"), VIEW_BASE + 11)
                .icon('\u{e70d}'),
        );
        options.push(
            MenuItem::action(s("折叠全部分类", "Collapse All Categories"), VIEW_BASE + 12)
                .icon('\u{e70e}'),
        );
    }
    MenuItem::submenu(s("视图", "View"), options).icon('\u{e80a}')
}

fn add_items(ctx: &MenuContext, locale: crate::i18n::Locale) -> Vec<MenuItem> {
    let s = |zh, en| crate::i18n::t_for(locale, zh, en);
    let mut items = vec![
        MenuItem::action(s("添加项目…", "Add Item…"), VIEW_BASE).icon('\u{e710}'),
        MenuItem::action(s("添加文件…", "Add Files…"), VIEW_BASE + 1).icon('\u{e8b7}'),
        MenuItem::action(s("扫描导入软件…", "Scan Installed Apps…"), VIEW_BASE + 7)
            .icon('\u{e773}'),
    ];
    if ctx.hide_category_rail {
        items.push(MenuItem::separator());
        items.push(
            MenuItem::action(s("新建子分类", "New Category"), VIEW_BASE + 10).icon('\u{e8f4}'),
        );
    }
    items
}

fn tree_for_locale(kind: i32, ctx: &MenuContext, locale: crate::i18n::Locale) -> Vec<MenuItem> {
    let s = |zh, en| crate::i18n::t_for(locale, zh, en);
    match kind {
        0 => vec![
            MenuItem::submenu(s("添加", "Add"), add_items(ctx, locale)).icon('\u{e710}'),
            MenuItem::action(s("多选整理", "Select Multiple"), BATCH_BASE)
                .icon('\u{e73a}')
                .disabled(ctx.batch_blocked),
            MenuItem::action(s("按名称排序", "Sort by Name"), VIEW_BASE + 6).icon('\u{e8cb}'),
            view_submenu(ctx, locale),
            MenuItem::separator(),
            MenuItem::submenu(
                s("数据与维护", "Data & Tools"),
                vec![
                    MenuItem::action(s("备份数据库…", "Back up Database…"), 1).icon('\u{e74e}'),
                    MenuItem::action(s("恢复备份…", "Restore Backup…"), 2).icon('\u{e8e5}'),
                    MenuItem::action(s("导入数据…", "Import Data…"), 10).icon('\u{e8b5}'),
                    MenuItem::separator(),
                    MenuItem::action(s("检查失效项目…", "Check Broken Items…"), 3).icon('\u{e9ce}'),
                    MenuItem::action(s("转换为相对路径…", "Convert to Relative Paths…"), 6)
                        .icon('\u{e8ab}'),
                    MenuItem::action(s("转换为绝对路径…", "Convert to Absolute Paths…"), 7)
                        .icon('\u{e8ab}'),
                    MenuItem::separator(),
                    MenuItem::action(s("打开数据目录", "Open Data Folder"), 4).icon('\u{e8b7}'),
                ],
            )
            .icon('\u{e81e}'),
            MenuItem::action(s("恢复窗口位置", "Restore Window Position"), 5).icon('\u{e8a7}'),
            MenuItem::action(s("设置…", "Settings…"), 8).icon('\u{e713}'),
            MenuItem::separator(),
            MenuItem::action(s("退出", "Quit"), 9).icon('\u{f3b1}'),
        ],
        1 => item_menu(ctx, locale),
        2 | 3 => collection_menu(ctx, kind, locale),
        4 => {
            if ctx.linked_target {
                let mut items = vec![
                    MenuItem::action(s("刷新关联文件夹", "Refresh Linked Folder"), VIEW_BASE + 13)
                        .icon('\u{e72c}'),
                    MenuItem::action(s("打开关联文件夹", "Open Linked Folder"), VIEW_BASE + 14)
                        .icon('\u{e8da}'),
                ];
                if ctx.hide_category_rail {
                    items.push(MenuItem::separator());
                    items.push(
                        MenuItem::action(s("新建子分类", "New Category"), VIEW_BASE + 10)
                            .icon('\u{e8f4}'),
                    );
                }
                items.extend([MenuItem::separator(), view_submenu(ctx, locale)]);
                items
            } else {
                let mut items = add_items(ctx, locale);
                items.extend([
                    MenuItem::separator(),
                    MenuItem::action(s("多选整理", "Select Multiple"), BATCH_BASE)
                        .icon('\u{e73a}')
                        .disabled(ctx.batch_blocked),
                    MenuItem::action(s("按名称排序", "Sort by Name"), VIEW_BASE + 6)
                        .icon('\u{e8cb}'),
                    MenuItem::separator(),
                    view_submenu(ctx, locale),
                ]);
                items
            }
        }
        _ => vec![],
    }
}

/// Destinations under `parent`, numbered by their index in `ctx.destinations` so the binary can
/// resolve a command back to the same row it published. A group with nothing in it gets no row at
/// all: an owner-draw submenu with no children would just close the menu.
fn cascade(
    ctx: &MenuContext,
    label: &str,
    icon: char,
    base: u32,
    disabled: impl Fn(&MenuDestination) -> bool,
) -> MenuItem {
    let groups: Vec<_> = ctx
        .groups
        .iter()
        .map(|group| {
            let children: Vec<_> = ctx
                .destinations
                .iter()
                .enumerate()
                .filter(|(_, d)| d.parent == group.id)
                .map(|(index, d)| {
                    MenuItem::action(d.name.clone(), base + index as u32)
                        // A destination is a name to pick, not an operation: the gutter stays
                        // empty rather than repeating a folder glyph down the whole column.
                        .icon(' ')
                        .disabled(disabled(d))
                })
                .collect();
            MenuItem::submenu(group.name.clone(), children)
        })
        .filter(|item| !item.children.is_empty())
        .collect();
    MenuItem::submenu(label, groups).icon(icon)
}

fn item_menu(ctx: &MenuContext, locale: crate::i18n::Locale) -> Vec<MenuItem> {
    let s = |zh, en| crate::i18n::t_for(locale, zh, en);
    let kind = ctx.target.as_ref().map(|entry| entry.kind).unwrap_or(0);
    let file = !matches!(kind, 3 | 5 | 6 | 7);
    let virtual_action = matches!(kind, 6 | 7);
    let run_as_admin = matches!(kind, 0 | 4);
    let copy_label = match kind {
        3 => s("复制网址", "Copy URL"),
        5 => s("复制应用标识", "Copy App ID"),
        _ => s("复制路径", "Copy Path"),
    };

    let mut items = vec![MenuItem::action(s("打开", "Open"), 1).icon('\u{e768}')];
    if run_as_admin {
        items.push(
            MenuItem::action(s("使用管理员打开", "Run as Administrator"), 12).icon('\u{e7ef}'),
        );
    }
    if file {
        items.push(MenuItem::action(s("打开所在位置", "Open File Location"), 2).icon('\u{e8b7}'));
    }
    if !virtual_action {
        items.push(MenuItem::action(copy_label, 3).icon('\u{e8c8}'));
    }

    items.push(MenuItem::separator());
    if ctx.linked_target {
        items.push(cascade(
            ctx,
            s("复制到", "Copy to"),
            '\u{e8c8}',
            COPY_BASE,
            |d| d.holds_entry || d.linked,
        ));
    } else {
        items.extend([
            MenuItem::action(s("编辑…", "Edit…"), 4).icon('\u{e70f}'),
            cascade(ctx, s("移动到", "Move to"), '\u{e8de}', MOVE_BASE, |d| {
                d.holds_entry || d.linked
            }),
            cascade(ctx, s("复制到", "Copy to"), '\u{e8c8}', COPY_BASE, |d| {
                d.holds_entry || d.linked
            }),
            MenuItem::submenu(
                s("排序", "Reorder"),
                vec![
                    MenuItem::action(s("前移", "Move Earlier"), 8)
                        .icon('\u{e70e}')
                        .disabled(!ctx.can_move_up),
                    MenuItem::action(s("后移", "Move Later"), 9)
                        .icon('\u{e70d}')
                        .disabled(!ctx.can_move_down),
                ],
            )
            .icon('\u{e8cb}'),
        ]);
    }

    if !virtual_action {
        let mut tools = Vec::new();
        if file {
            tools.push(
                MenuItem::action(s("Windows 原生菜单", "Windows Context Menu"), 13)
                    .icon('\u{e700}'),
            );
            if !ctx.linked_target {
                tools.push(MenuItem::action(s("重新定位…", "Relocate…"), 11).icon('\u{e8b7}'));
            }
        }
        tools.push(
            MenuItem::action(s("创建桌面快捷方式", "Create Desktop Shortcut"), 14).icon('\u{e8a7}'),
        );
        tools.push(MenuItem::action(s("刷新图标缓存", "Refresh Icon"), 15).icon('\u{e72c}'));
        if file && !ctx.linked_target {
            tools.push(MenuItem::separator());
            tools.push(MenuItem::action(s("转为相对路径", "Make Relative"), 6).icon('\u{e8ab}'));
            tools.push(MenuItem::action(s("转为绝对路径", "Make Absolute"), 7).icon('\u{e8ab}'));
        }
        items.push(MenuItem::separator());
        items.push(MenuItem::submenu(s("更多操作", "More Actions"), tools).icon('\u{e712}'));
    }

    if !ctx.linked_target {
        items.extend([
            MenuItem::separator(),
            MenuItem::action(s("删除…", "Delete…"), 10).icon('\u{e74d}'),
        ]);
    }
    items
}

fn collection_menu(ctx: &MenuContext, kind: i32, locale: crate::i18n::Locale) -> Vec<MenuItem> {
    let s = |zh, en| crate::i18n::t_for(locale, zh, en);
    let mut items = vec![
        MenuItem::action(
            if kind == 2 {
                s("新建分组", "New Group")
            } else {
                s("新建子分类", "New Category")
            },
            1,
        )
        .icon('\u{e710}'),
    ];
    if kind == 2 {
        items.push(MenuItem::action(s("新建子分类", "New Category"), 2).icon('\u{e8f4}'));
    }
    items.extend([
        MenuItem::separator(),
        MenuItem::action(s("重命名…", "Rename…"), 3).icon('\u{e70f}'),
        MenuItem::submenu(
            s("排序", "Reorder"),
            vec![
                MenuItem::action(s("前移", "Move Earlier"), 4)
                    .icon('\u{e70e}')
                    .disabled(!ctx.can_move_up),
                MenuItem::action(s("后移", "Move Later"), 5)
                    .icon('\u{e70d}')
                    .disabled(!ctx.can_move_down),
            ],
        )
        .icon('\u{e8cb}'),
    ]);
    if kind == 3 {
        let groups = ctx
            .groups
            .iter()
            .enumerate()
            .map(|(index, group)| {
                MenuItem::action(group.name.clone(), MOVE_BASE + index as u32).icon(' ')
            })
            .collect();
        items.push(MenuItem::submenu(s("移动到分组", "Move to Group"), groups).icon('\u{e8de}'));
        items.push(MenuItem::separator());
        if ctx.linked_target {
            items.push(
                MenuItem::action(s("刷新关联文件夹", "Refresh Linked Folder"), 8).icon('\u{e72c}'),
            );
            items.push(
                MenuItem::action(s("打开关联文件夹", "Open Linked Folder"), 9).icon('\u{e8da}'),
            );
            items.push(
                MenuItem::action(s("更改关联文件夹…", "Change Linked Folder…"), 7).icon('\u{e8b7}'),
            );
            items.push(MenuItem::action(s("取消关联文件夹", "Unlink Folder"), 10).icon('\u{e711}'));
        } else {
            items.push(MenuItem::action(s("关联文件夹…", "Link Folder…"), 7).icon('\u{e8b7}'));
        }
    }
    items.extend([
        MenuItem::separator(),
        MenuItem::action(s("删除…", "Delete…"), 6)
            .icon('\u{e74d}')
            .disabled(kind == 2 && ctx.groups.len() == 1),
    ]);
    items
}

#[cfg(test)]
mod tests {
    use super::*;

    fn walk<'a>(items: &'a [MenuItem], visit: &mut impl FnMut(&'a MenuItem)) {
        for item in items {
            visit(item);
            walk(&item.children, visit);
        }
    }

    #[test]
    fn actionable_commands_are_unique_and_routed() {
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
            for kind in 0..=4 {
                let items = tree_for_locale(kind, &ctx, locale);
                let mut seen = Vec::new();
                walk(&items, &mut |item| {
                    if !item.separator && item.children.is_empty() {
                        assert_ne!(item.command, 0);
                        assert!(region(kind, item.command).is_some());
                        seen.push(item.command);
                    }
                    if locale == crate::i18n::Locale::EnUs
                        && item.command < MOVE_BASE
                        && !item.separator
                        && !matches!(item.label.as_str(), "常用" | "工作" | "默认分类" | "工具")
                    {
                        assert!(
                            !item
                                .label
                                .chars()
                                .any(|c| ('\u{4e00}'..='\u{9fff}').contains(&c)),
                            "unexpected CJK in English menu: {}",
                            item.label
                        );
                    }
                });
                let total = seen.len();
                seen.sort_unstable();
                seen.dedup();
                assert_eq!(seen.len(), total);
            }
        }
    }

    #[test]
    fn move_and_copy_commands_are_disjoint_at_library_capacity() {
        let count = crate::storage::MAX_COLLECTIONS - 1;
        let ctx = MenuContext {
            groups: vec![MenuNode {
                id: 1,
                name: "root".into(),
            }],
            destinations: (0..count)
                .map(|index| MenuDestination {
                    id: index as i32 + 2,
                    parent: 1,
                    name: index.to_string(),
                    holds_entry: false,
                    linked: false,
                })
                .collect(),
            ..Default::default()
        };
        let items = tree(1, &ctx);
        let mut commands = std::collections::HashSet::new();
        walk(&items, &mut |item| {
            if item.command >= MOVE_BASE {
                assert!(commands.insert(item.command));
                let base = if item.command >= COPY_BASE {
                    COPY_BASE
                } else {
                    MOVE_BASE
                };
                assert_eq!(
                    ctx.destinations[(item.command - base) as usize].name,
                    item.label
                );
            }
        });
        assert_eq!(commands.len(), count * 2);
    }

    #[test]
    fn manage_menus_check_only_the_active_list_mode() {
        for kind in [0, 4] {
            assert_eq!(region(kind, VIEW_BASE + 5), Some(Region::Manage));
            assert_eq!(region(kind, VIEW_BASE + 8), Some(Region::Manage));
            assert_eq!(region(kind, VIEW_BASE + 9), Some(Region::Manage));
            assert_eq!(region(kind, VIEW_BASE + 10), Some(Region::Manage));
            assert_eq!(region(kind, VIEW_BASE + 12), Some(Region::Manage));
            assert_eq!(
                region(kind, VIEW_BASE + 13),
                if kind == 4 {
                    Some(Region::Manage)
                } else {
                    None
                }
            );
            assert_eq!(region(kind, VIEW_BASE + 15), Some(Region::Manage));
            assert_eq!(region(kind, VIEW_BASE + 16), Some(Region::Manage));
            assert_eq!(region(kind, VIEW_BASE + 17), None);
            for (list_view, compact_list, tile_view, show_icon_labels, checked) in [
                (false, false, false, true, None),
                (false, true, false, false, None),
                (false, false, true, true, Some(VIEW_BASE + 16)),
                (true, false, false, true, Some(VIEW_BASE + 5)),
                (true, true, true, false, Some(VIEW_BASE + 8)),
            ] {
                let ctx = MenuContext {
                    list_view,
                    compact_list,
                    tile_view,
                    show_icon_labels,
                    ..Default::default()
                };
                let items = tree_for_locale(kind, &ctx, crate::i18n::Locale::EnUs);
                let view_children = &items
                    .iter()
                    .find(|item| {
                        item.children
                            .iter()
                            .any(|child| child.command == VIEW_BASE + 5)
                    })
                    .unwrap()
                    .children;
                let labels_item = view_children
                    .iter()
                    .find(|child| child.command == VIEW_BASE + 15)
                    .unwrap();
                assert_eq!(labels_item.enabled, !list_view && !tile_view);
                assert_eq!(
                    labels_item.icon,
                    if show_icon_labels {
                        '\u{e73e}'
                    } else {
                        '\u{e8d2}'
                    }
                );
                let tile_item = view_children
                    .iter()
                    .find(|child| child.command == VIEW_BASE + 16)
                    .unwrap();
                assert_eq!(
                    tile_item.icon,
                    if Some(VIEW_BASE + 16) == checked {
                        '\u{e73e}'
                    } else {
                        '\u{eca5}'
                    }
                );
                let list_modes: Vec<_> = view_children
                    .iter()
                    .filter(|child| matches!(child.command, c if c == VIEW_BASE + 5 || c == VIEW_BASE + 8))
                    .collect();
                assert_eq!(list_modes.len(), 2);
                assert_eq!(list_modes[0].command, VIEW_BASE + 5);
                assert_eq!(list_modes[1].command, VIEW_BASE + 8);
                for mode in list_modes {
                    let expected = if Some(mode.command) == checked {
                        '\u{e73e}'
                    } else {
                        '\u{e8fd}'
                    };
                    assert_eq!(mode.icon, expected);
                }
                for size_cmd in [VIEW_BASE + 2, VIEW_BASE + 3, VIEW_BASE + 4] {
                    let size_item = view_children
                        .iter()
                        .find(|child| child.command == size_cmd)
                        .unwrap();
                    if tile_view || list_view {
                        assert_eq!(size_item.icon, '\u{e80a}');
                    }
                }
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
            let items = tree_for_locale(1, &ctx, crate::i18n::Locale::EnUs);
            let mut commands = Vec::new();
            walk(&items, &mut |item| {
                if !item.separator && item.children.is_empty() {
                    assert!(region(1, item.command).is_some());
                    commands.push(item.command);
                }
            });
            // Virtual actions (SystemAction=6, Keystroke=7) never show file/copy/shortcut clutter.
            if matches!(entry_kind, 6 | 7) {
                assert!(!commands.contains(&2));
                assert!(!commands.contains(&3));
                assert!(!commands.contains(&12));
                assert!(!commands.contains(&13));
                assert!(!commands.contains(&14));
                assert!(!commands.contains(&15));
            }
            // Program/Shortcut (0, 4) show Run as Administrator (12); others do not.
            assert_eq!(commands.contains(&12), matches!(entry_kind, 0 | 4));
        }
    }

    #[test]
    fn linked_category_and_item_menus_enforce_readonly_mirror_and_unique_commands() {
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
        for kind in [1, 3, 4] {
            let items = tree_for_locale(kind, &ctx, crate::i18n::Locale::EnUs);
            let mut commands = Vec::new();
            walk(&items, &mut |item| {
                if !item.separator && item.children.is_empty() {
                    assert!(
                        region(kind, item.command).is_some(),
                        "unrouted kind={kind} cmd={}",
                        item.command
                    );
                    commands.push(item.command);
                }
            });
            let total = commands.len();
            commands.sort_unstable();
            commands.dedup();
            assert_eq!(commands.len(), total);

            if kind == 1 {
                // Linked mirror item omits Edit/Move/Reorder/Relocate/Convert/Delete.
                for forbidden in [4, 6, 7, 8, 9, 10, 11] {
                    assert!(!commands.contains(&forbidden));
                }
                assert!(commands.contains(&1));
                assert!(commands.contains(&2));
                assert!(commands.contains(&13));
                assert!(commands.contains(&15));
                assert!(commands.contains(&COPY_BASE));
                assert!(!commands.contains(&MOVE_BASE));
            } else if kind == 3 {
                // Linked subcategory menu offers Change (7), Refresh (8), Open (9), Unlink (10).
                for expected in [7, 8, 9, 10] {
                    assert!(commands.contains(&expected));
                }
            } else if kind == 4 {
                assert!(commands.contains(&(VIEW_BASE + 13)));
                assert!(commands.contains(&(VIEW_BASE + 14)));
                assert!(!commands.contains(&VIEW_BASE));
                assert!(!commands.contains(&BATCH_BASE));
            }
        }
    }
}
