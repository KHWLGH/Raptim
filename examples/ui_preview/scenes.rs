use crate::compose::RgbBuffer;
use crate::demo::{PreviewData, PreviewItem};
use raptim::{
    commands,
    model::{Collection, CollectionIcon, Entry, LinkedFolder, Settings, SystemAction, Target},
    platform::DiscoveredApp,
    raptim_cpui::{
        cpui::Bitmap,
        offscreen,
        state::CpuiApp,
        views::{
            editor_view,
            main_view::{self, BatchAction, InlineEdit},
            settings_view,
            tools_view::BrokenItem,
        },
    },
    session::SearchScope,
};
use std::{collections::HashSet, path::PathBuf};

#[derive(Clone, Copy)]
pub struct SceneSpec {
    pub id: &'static str,
    pub group: &'static str,
    pub group_en: &'static str,
    pub title: &'static str,
    pub title_en: &'static str,
    pub description: &'static str,
    pub description_en: &'static str,
    pub in_showcase: bool,
    pub width: f32,
    pub height: f32,
}

impl SceneSpec {
    pub fn group_for(self, en: bool) -> &'static str {
        if en { self.group_en } else { self.group }
    }

    pub fn title_for(self, en: bool) -> &'static str {
        if en { self.title_en } else { self.title }
    }

    pub fn description_for(self, en: bool) -> &'static str {
        if en {
            self.description_en
        } else {
            self.description
        }
    }
}

pub const SCENES: &[SceneSpec] = &[
    SceneSpec {
        id: "main-waterfall",
        group: "主窗口",
        group_en: "Main Window",
        title: "可折叠分类",
        title_en: "Collapsible categories",
        description: "瀑布流中的展开、折叠与空分类。",
        description_en: "Expanded, folded and empty sections in waterfall view.",
        in_showcase: false,
        width: 396.,
        height: 540.,
    },
    SceneSpec {
        id: "main-linked-folder",
        group: "主窗口",
        group_en: "Main Window",
        title: "主窗口 · 关联本地文件夹",
        title_en: "Main Window · Folder-Linked Subcategory",
        description: "子分类关联本地文件夹作为只读镜像，自动加载其中的子文件夹、文件与快捷方式。",
        description_en: "Read-only folder-linked subcategory automatically loading direct subfolders, files, and shortcuts.",
        in_showcase: false,
        width: 396.0,
        height: 540.0,
    },
    SceneSpec {
        id: "main-grid",
        group: "主窗口",
        group_en: "Main Window",
        title: "主窗口 · 网格视图",
        title_en: "Main Window · Grid View",
        description: "包含横向分组栏、左侧分类导航与多列项目网格，支持图标缩放与键盘焦点定位。",
        description_en: "Top group tabs, left category sidebar, and multi-column item grid with icon sizing and keyboard navigation.",
        in_showcase: true,
        width: 396.0,
        height: 540.0,
    },
    SceneSpec {
        id: "main-typography",
        group: "主窗口",
        group_en: "Main Window",
        title: "主窗口 · 文字大小与分类居中",
        title_en: "Main Window · Text Size and Centered Categories",
        description: "列表视图使用自选字体和 115% 的文字大小，左侧分类名称居中。",
        description_en: "List view with a custom font, 115% text size and centered sidebar category names.",
        in_showcase: false,
        width: 396.0,
        height: 520.0,
    },
    SceneSpec {
        id: "main-icon-only",
        group: "主窗口",
        group_en: "Main Window",
        title: "主窗口 · 纯图标网格",
        title_en: "Main Window · Icon-Only Grid",
        description: "图标模式下隐藏名称，紧凑网格自动增加每行列数并保留悬停 Tooltip。",
        description_en: "Hiding labels in icon mode compacts rows and fits more columns while keeping hover tooltips.",
        in_showcase: false,
        width: 396.0,
        height: 540.0,
    },
    SceneSpec {
        id: "main-single-line-icons",
        group: "主窗口",
        group_en: "Main Window",
        title: "主窗口 · 单行名称与分类图标",
        title_en: "Main Window · Single-Line Labels & Category Icons",
        description: "开启单行图标名称统一紧凑行高，并为分组与分类配置内置矢量预设图标（侧栏自动扩宽至 92 DIP）。",
        description_en: "Compact single-line icon labels paired with built-in preset icons on group tabs and the widened 92 DIP category rail.",
        in_showcase: false,
        width: 396.0,
        height: 540.0,
    },
    SceneSpec {
        id: "main-collection-icon-picker",
        group: "主窗口",
        group_en: "Main Window",
        title: "主窗口 · 分类图标选择",
        title_en: "Main Window · Category Icon Picker",
        description: "右键分组或分类后打开图标选择器，可挑选 24 项内置预设、导入本地自定义图标或清除图标。",
        description_en: "Right-click a group or category to pick from 24 built-in presets, import a custom icon, or clear the icon.",
        in_showcase: false,
        width: 396.0,
        height: 540.0,
    },
    SceneSpec {
        id: "main-tiles",
        group: "主窗口",
        group_en: "Main Window",
        title: "主窗口 · 平铺卡片",
        title_en: "Main Window · Tile Cards",
        description: "左图右文多列卡片视图，宽窗下展示更多应用名称与更大点击热区。",
        description_en: "Multi-column icon-plus-label tile cards with wider click targets and clearer names.",
        in_showcase: false,
        width: 720.0,
        height: 540.0,
    },
    SceneSpec {
        id: "main-list",
        group: "主窗口",
        group_en: "Main Window",
        title: "主窗口 · 列表视图",
        title_en: "Main Window · List View",
        description: "单列双行列表，展示项目名称及备注，无备注时显示目标。",
        description_en: "Two-line list rows show item names and notes, with targets as the fallback.",
        in_showcase: true,
        width: 396.0,
        height: 540.0,
    },
    SceneSpec {
        id: "main-list-compact",
        group: "主窗口",
        group_en: "Main Window",
        title: "主窗口 · 紧凑列表",
        title_en: "Main Window · Compact List",
        description: "单行列表，集中展示项目图标和名称。",
        description_en: "Single-line list rows show item icons and names.",
        in_showcase: true,
        width: 396.0,
        height: 540.0,
    },
    SceneSpec {
        id: "main-search",
        group: "主窗口",
        group_en: "Main Window",
        title: "主窗口 · 搜索浮层",
        title_en: "Main Window · Live Search",
        description: "支持按全部/当前分组/当前分类过滤，结合中文全拼、首字母与备注快速定位项目。",
        description_en: "Scoped filtering across All/Group/Category with instant matching over names, aliases, Pinyin, and notes.",
        in_showcase: true,
        width: 396.0,
        height: 540.0,
    },
    SceneSpec {
        id: "main-search-wide",
        group: "主窗口",
        group_en: "Main Window",
        title: "主窗口 · 宽窗搜索",
        title_en: "Main Window · Wide Search",
        description: "宽窗口下搜索框与结果浮层限宽居中，保留添加与临时固定按钮。",
        description_en: "Centered width-bounded search bar and results card on wide windows while keeping Add and Pin visible.",
        in_showcase: false,
        width: 820.0,
        height: 540.0,
    },
    SceneSpec {
        id: "main-file-drop",
        group: "主窗口",
        group_en: "Main Window",
        title: "主窗口 · 拖放打开文件",
        title_en: "Main Window · Drop to Open",
        description: "把文件拖到程序图标上，绿框和提示条会显示松开后使用的程序。",
        description_en: "A green outline and a hint show which program will open the dropped files.",
        in_showcase: false,
        width: 396.0,
        height: 540.0,
    },
    SceneSpec {
        id: "main-batch",
        group: "主窗口",
        group_en: "Main Window",
        title: "主窗口 · 多选整理",
        title_en: "Main Window · Batch Selection",
        description: "勾选多个项目后在底部浮现悬浮操作栏，支持批量移动、复制或移除记录。",
        description_en: "Select multiple items to open the bottom action bar for batch move, copy, or removal.",
        in_showcase: true,
        width: 396.0,
        height: 540.0,
    },
    SceneSpec {
        id: "main-batch-target",
        group: "主窗口",
        group_en: "Main Window",
        title: "主窗口 · 批量目标选择",
        title_en: "Main Window · Batch Destination Picker",
        description: "批量移动或复制时展开分组/分类树形选择器，支持键盘导航与重复目标预检。",
        description_en: "Expandable group/category tree picker with keyboard navigation and duplicate clash pre-check.",
        in_showcase: false,
        width: 396.0,
        height: 540.0,
    },
    SceneSpec {
        id: "main-discover",
        group: "主窗口",
        group_en: "Main Window",
        title: "主窗口 · 扫描导入软件",
        title_en: "Main Window · Scan & Import Apps",
        description: "后台扫描系统开始菜单与已安装应用列表，支持关键词筛选并勾选批量导入。",
        description_en: "Background scan of Start Menu shortcuts and installed Store/UWP apps with filter and batch import.",
        in_showcase: true,
        width: 396.0,
        height: 540.0,
    },
    SceneSpec {
        id: "main-broken",
        group: "主窗口",
        group_en: "Main Window",
        title: "主窗口 · 失效项目检查",
        title_en: "Main Window · Broken Item Check",
        description: "巡检本地路径与已安装应用有效性，针对异常条目提供重定位、编辑或移除入口。",
        description_en: "Audit local paths and installed apps and relocate, edit, or remove missing targets in one place.",
        in_showcase: true,
        width: 396.0,
        height: 540.0,
    },
    SceneSpec {
        id: "main-convert",
        group: "主窗口",
        group_en: "Main Window",
        title: "主窗口 · 批量路径转换",
        title_en: "Main Window · Batch Path Conversion",
        description: "支持三态勾选分组/分类树与转换预览，以数据目录为基准批量切换相对或绝对路径。",
        description_en: "Tri-state scope tree and conversion preview to batch-toggle relative and absolute paths.",
        in_showcase: false,
        width: 396.0,
        height: 540.0,
    },
    SceneSpec {
        id: "main-import",
        group: "主窗口",
        group_en: "Main Window",
        title: "主窗口 · 导入外部数据",
        title_en: "Main Window · Import External Data",
        description: "纯文字卡片式外部启动器导入浮层，支持 Rolan 1.x 与 Maye / Maye Lite 配置解析、同名分组落库与后台图标回填。",
        description_en: "Pure-text external launcher importer overlay supporting Rolan 1.x and Maye / Maye Lite configs, source-group mapping, and background icon backfill.",
        in_showcase: true,
        width: 396.0,
        height: 540.0,
    },
    SceneSpec {
        id: "main-empty",
        group: "主窗口",
        group_en: "Main Window",
        title: "主窗口 · 空分类引导",
        title_en: "Main Window · Empty Category",
        description: "空分类下提供添加项目、扫描导入与拖入提示，降低新用户的初次配置门槛。",
        description_en: "Onboarding actions for empty categories: add items, scan installed apps, or drop files and URLs.",
        in_showcase: false,
        width: 396.0,
        height: 540.0,
    },
    SceneSpec {
        id: "main-rename",
        group: "主窗口",
        group_en: "Main Window",
        title: "主窗口 · 窗内名称编辑",
        title_en: "Main Window · Inline Rename",
        description: "新建分组、新建子分类或重命名时弹出居中浮层输入框，避免额外窗口切换。",
        description_en: "Centered inline prompt for creating groups/categories or renaming without extra dialogs.",
        in_showcase: false,
        width: 396.0,
        height: 540.0,
    },
    SceneSpec {
        id: "main-delete",
        group: "主窗口",
        group_en: "Main Window",
        title: "主窗口 · 分类删除与迁移",
        title_en: "Main Window · Delete & Migrate Category",
        description: "删除非空分类时可选择将原有项目与子分类安全迁移到其他位置，或直接清理。",
        description_en: "Safely migrate items and subcategories to another destination before deleting a container.",
        in_showcase: false,
        width: 396.0,
        height: 540.0,
    },
    SceneSpec {
        id: "editor-program",
        group: "编辑窗口",
        group_en: "Editor",
        title: "编辑项目 · 本地程序",
        title_en: "Editor · Local Program",
        description: "支持配置程序路径、启动参数、工作目录、管理员提权、打开方式、别名与备注。",
        description_en: "Configure executable path, arguments, working directory, elevation, run mode, aliases, and notes.",
        in_showcase: true,
        width: 472.0,
        height: 492.0,
    },
    SceneSpec {
        id: "editor-icon-picker",
        group: "编辑窗口",
        group_en: "Editor",
        title: "编辑项目 · EXE / DLL 图标库",
        title_en: "Editor · EXE / DLL Icon Library",
        description: "窗内 Fluent 图标网格浮层，支持一键切换当前目标、shell32.dll、imageres.dll 或浏览自定义图标库。",
        description_en: "In-window Fluent icon grid overlay with quick switches for the current target, shell32.dll, imageres.dll, or browsing another binary.",
        in_showcase: false,
        width: 472.0,
        height: 492.0,
    },
    SceneSpec {
        id: "editor-system-action",
        group: "编辑窗口",
        group_en: "Editor",
        title: "编辑项目 · 系统功能",
        title_en: "Editor · System Action",
        description: "系统功能及其内置矢量图标。",
        description_en: "A Windows action with its built-in vector icon.",
        in_showcase: false,
        width: 472.0,
        height: 492.0,
    },
    SceneSpec {
        id: "editor-keystroke-add",
        group: "编辑窗口",
        group_en: "Editor",
        title: "添加项目 · 快捷键",
        title_en: "Add item · Keystroke",
        description: "含键帽一键录制、可搜索按键选择面板与双向修饰键开关的空快捷键表单。",
        description_en: "An empty keystroke form with a keycap recorder, searchable key picker, and bi-directional modifier toggles.",
        in_showcase: false,
        width: 472.0,
        height: 492.0,
    },
    SceneSpec {
        id: "editor-keystroke",
        group: "编辑窗口",
        group_en: "Editor",
        title: "编辑项目 · 快捷键",
        title_en: "Editor · Keystroke",
        description: "通过键帽录制/选择按键与修饰键开关设置显示桌面（Win+D）。",
        description_en: "Show Desktop configured as Win+D via the keycap recorder, key picker, and modifier toggles.",
        in_showcase: false,
        width: 472.0,
        height: 492.0,
    },
    SceneSpec {
        id: "editor-url",
        group: "编辑窗口",
        group_en: "Editor",
        title: "编辑项目 · 网页地址",
        title_en: "Editor · Web URL",
        description: "针对网址类型自动精简表单字段，支持抓取网站图标与省略协议自动补全。",
        description_en: "Streamlined URL form with automatic HTTPS completion and on-demand favicon fetching.",
        in_showcase: false,
        width: 472.0,
        height: 492.0,
    },
    SceneSpec {
        id: "editor-app-link",
        group: "编辑窗口",
        group_en: "Editor",
        title: "添加项目 · Steam 游戏链接",
        title_en: "Add Item · Steam Game Link",
        description: "拖入 Steam 快捷方式或粘贴游戏链接，保存前可修改名称和别名。",
        description_en: "Drop a Steam shortcut or paste a game link, then edit the name and aliases before saving.",
        in_showcase: false,
        width: 472.0,
        height: 492.0,
    },
    SceneSpec {
        id: "editor-app-picker",
        group: "编辑窗口",
        group_en: "Editor",
        title: "编辑项目 · 已安装应用选择",
        title_en: "Editor · Installed App Picker",
        description: "在编辑窗口内直接搜索并回填本机 Store / UWP 应用 AUMID，无需手动记忆标识。",
        description_en: "Search and select Store/UWP applications inside the editor to populate their AUMID.",
        in_showcase: false,
        width: 472.0,
        height: 492.0,
    },
    SceneSpec {
        id: "editor-collection-tree",
        group: "编辑窗口",
        group_en: "Editor",
        title: "编辑项目 · 所属分类树",
        title_en: "Editor · Category Tree Picker",
        description: "通过可折叠分组树为项目选择归属分类，键盘方向键与回车即可快速确认。",
        description_en: "Collapsible hierarchy picker with arrow-key and Enter navigation for assigning item category.",
        in_showcase: false,
        width: 472.0,
        height: 492.0,
    },
    SceneSpec {
        id: "settings-general",
        group: "设置窗口",
        group_en: "Settings",
        title: "设置 · 常规",
        title_en: "Settings · General",
        description: "按外观、视图、启动与系统及搜索与鼠标分卡展示主题、语言、缩放、默认视图与交互选项。",
        description_en: "Grouped cards for Appearance, View, Launch & System, and Search & Mouse covering theme, language, UI scale, default views, and interaction options.",
        in_showcase: true,
        width: 472.0,
        height: 492.0,
    },
    SceneSpec {
        id: "settings-typography",
        group: "设置窗口",
        group_en: "Settings",
        title: "设置 · 界面字体与文字大小",
        title_en: "Settings · UI Font and Text Size",
        description: "界面大小保持 100%，单独放大文字并将分类名称设为居中。",
        description_en: "Select a font, enlarge text and center category names at 100% UI scale.",
        in_showcase: false,
        width: 472.0,
        height: 440.0,
    },
    SceneSpec {
        id: "settings-summon",
        group: "设置窗口",
        group_en: "Settings",
        title: "设置 · 呼出与窗口",
        title_en: "Settings · Summon & Window",
        description: "一页集中配置全局热键、鼠标中键/双击桌面与任务栏呼出、呼出位置、贴边收纳与窗口置顶/失焦行为。",
        description_en: "Configure global hotkey, middle-click and desktop/taskbar double-click summon, summon position, edge docking, and window behavior.",
        in_showcase: true,
        width: 472.0,
        height: 492.0,
    },
    SceneSpec {
        id: "settings-edge",
        group: "设置窗口",
        group_en: "Settings",
        title: "设置 · 贴边收纳展开态",
        title_en: "Settings · Edge Auto-Hide",
        description: "设置四角停靠呼出范围、露边宽度和悬停呼出与收起延迟。",
        description_en: "Choose the corner reveal area, strip width, and hover and collapse delays.",
        in_showcase: false,
        width: 472.0,
        height: 536.0,
    },
    SceneSpec {
        id: "settings-protection",
        group: "设置窗口",
        group_en: "Settings",
        title: "设置 · 游戏勿扰",
        title_en: "Settings · Game DND",
        description: "管理全屏保护、临时旁路开关、脱敏判定日志与最多 100 项严格保护程序列表。",
        description_en: "Manage fullscreen protection, session bypass, redacted decision logs, and up to 100 strict-protected apps.",
        in_showcase: true,
        width: 472.0,
        height: 492.0,
    },
    SceneSpec {
        id: "settings-about",
        group: "设置窗口",
        group_en: "Settings",
        title: "设置 · 数据与关于",
        title_en: "Settings · Data & About",
        description: "管理数据目录、相对路径偏好、SQLite 备份恢复与版本、更新检查、Apache-2.0 许可及技术归属。",
        description_en: "Manage data folder, relative paths, SQLite backup/restore, version, update checks, Apache-2.0 license, and attribution.",
        in_showcase: true,
        width: 472.0,
        height: 492.0,
    },
    SceneSpec {
        id: "settings-notices",
        group: "设置窗口",
        group_en: "Settings",
        title: "设置 · 第三方组件说明",
        title_en: "Settings · Third-Party Notices",
        description: "窗内离线浏览所有直接依赖 crate 的版本、开源协议与用途说明。",
        description_en: "Inspect versions, licenses, and roles of all direct crate dependencies offline.",
        in_showcase: false,
        width: 472.0,
        height: 492.0,
    },
];

fn target_from_kind(kind: i32, detail: &str) -> Target {
    match kind {
        1 => Target::File {
            path: detail.to_string(),
        },
        2 => Target::Folder {
            path: detail.to_string(),
        },
        3 => Target::Url {
            url: detail.to_string(),
        },
        4 => Target::Shortcut {
            path: detail.to_string(),
            show: Default::default(),
        },
        5 => Target::App {
            aumid: detail.to_string(),
        },
        6 => Target::SystemAction {
            action: SystemAction::Calculator,
        },
        7 => Target::Keystroke {
            keys: detail.to_string(),
        },
        _ => Target::Program {
            path: detail.to_string(),
            arguments: String::new(),
            working_dir: String::new(),
            elevated: false,
            show: Default::default(),
        },
    }
}

fn entry_from_preview(item: &PreviewItem, collection_id: i64, position: i64) -> Entry {
    Entry {
        id: i64::from(item.id),
        collection_id,
        name: item.name.clone(),
        aliases: String::new(),
        notes: item.tooltip_notes.clone(),
        target: target_from_kind(item.kind, &item.detail),
        position,
        icon: Vec::new(),
    }
}

fn push_preview_entries(
    app: &mut CpuiApp,
    items: &[PreviewItem],
    collection_id: i64,
    start_pos: i64,
) {
    for (offset, item) in items.iter().enumerate() {
        let entry = entry_from_preview(item, collection_id, start_pos + offset as i64);
        if let Some(bmp) = &item.icon {
            app.icon_store.insert_preview_bitmap(entry.id, bmp.clone());
        }
        app.entries.push(entry);
    }
}

/// Builds a standard multi-group, multi-category library in `app` from `PreviewData`.
fn seed_base_library(app: &mut CpuiApp, data: &PreviewData, en: bool) {
    let t = |zh, en_s| if en { en_s } else { zh };
    let active_group = i64::from(data.active_group);
    let active_category = i64::from(data.active_category);

    app.collections.clear();
    for (idx, g) in data.groups.iter().enumerate() {
        app.collections.push(Collection {
            id: i64::from(g.id),
            parent_id: None,
            name: g.name.clone(),
            position: idx as i64,
        });
    }
    for (idx, c) in data.categories.iter().enumerate() {
        app.collections.push(Collection {
            id: i64::from(c.id),
            parent_id: Some(active_group),
            name: c.name.clone(),
            position: idx as i64,
        });
    }

    // Add child categories for non-active groups so tree pickers (batch target, editor category
    // tree, path conversion) always display realistic multi-group hierarchies.
    let mut next_cat_id = app.collections.iter().map(|c| c.id).max().unwrap_or(100) + 10;
    let extra_groups: Vec<i64> = data
        .groups
        .iter()
        .map(|g| i64::from(g.id))
        .filter(|&gid| gid != active_group)
        .collect();
    if let Some(&second_gid) = extra_groups.first() {
        for (pos, name) in [
            t("编辑器与 IDE", "Editors & IDEs"),
            t("命令行与调试", "CLI & Debug"),
        ]
        .into_iter()
        .enumerate()
        {
            app.collections.push(Collection {
                id: next_cat_id,
                parent_id: Some(second_gid),
                name: name.into(),
                position: pos as i64,
            });
            next_cat_id += 1;
        }
    }
    if let Some(&third_gid) = extra_groups.get(1) {
        app.collections.push(Collection {
            id: next_cat_id,
            parent_id: Some(third_gid),
            name: t("效率工具", "Productivity").into(),
            position: 0,
        });
    }

    app.group = active_group;
    app.collection = active_category;
}

fn preview_typography(settings: &mut Settings, en: bool) {
    settings.font_family = if en { "Arial" } else { "Microsoft YaHei" }.into();
    settings.list_view = true;
    settings.text_scale_percent = 115;
    settings.center_category_names = true;
}

fn build_main_app(
    scene_id: &str,
    data: &PreviewData,
    dark: bool,
    en: bool,
) -> Result<CpuiApp, String> {
    let t = |zh, en_s| if en { en_s } else { zh };
    let mut app = CpuiApp::new_headless_for_preview(PathBuf::from(&data.data_path), dark, en)?;
    seed_base_library(&mut app, data, en);
    app.settings.list_view = false;
    app.settings.compact_list = false;
    app.settings.tile_view = false;
    app.settings.show_icon_labels = true;
    app.settings.hide_category_rail = false;
    app.settings.icon_size = 1;

    let active_group = app.group;
    let active_category = app.collection;
    let second_category = app
        .collections
        .iter()
        .filter(|c| c.parent_id == Some(active_group))
        .nth(1)
        .map_or(active_category, |c| c.id);

    match scene_id {
        "main-grid" => {
            push_preview_entries(&mut app, &data.grid_items, active_category, 0);
            app.main_view.selected_id = data.grid_items.first().map_or(0, |i| i64::from(i.id));
            app.main_view.keyboard_focus = true;
        }
        "main-icon-only" => {
            push_preview_entries(&mut app, &data.grid_items, active_category, 0);
            app.settings.show_icon_labels = false;
            app.main_view.selected_id = data.grid_items.first().map_or(0, |i| i64::from(i.id));
            app.main_view.keyboard_focus = true;
        }
        "main-single-line-icons" | "main-collection-icon-picker" => {
            let mut items = data.grid_items.clone();
            if let Some(first) = items.first_mut() {
                first.name = t("笔记", "Notes").into();
            }
            if let Some(second) = items.get_mut(1) {
                second.name =
                    t("超长应用标题演示_2026_PRO", "VeryLongAppTitleDemo_2026_PRO").into();
            }
            if let Some(third) = items.get_mut(2) {
                third.name = t("统计", "Stats").into();
            }
            push_preview_entries(&mut app, &items, active_category, 0);
            app.settings.single_line_icon_labels = true;
            let group_presets = ["apps", "terminal", "media"];
            for (idx, g) in data.groups.iter().enumerate() {
                if let Some(&preset) = group_presets.get(idx) {
                    app.settings.collection_icons.insert(
                        i64::from(g.id),
                        CollectionIcon::Preset { id: preset.into() },
                    );
                }
            }
            let cat_presets = [
                "desktop", "folder", "settings", "network", "display", "audio",
            ];
            for (idx, c) in data.categories.iter().enumerate() {
                if let Some(&preset) = cat_presets.get(idx) {
                    app.settings.collection_icons.insert(
                        i64::from(c.id),
                        CollectionIcon::Preset { id: preset.into() },
                    );
                }
            }
            if scene_id == "main-collection-icon-picker" {
                let cat_name = app
                    .collections
                    .iter()
                    .find(|c| c.id == active_category)
                    .map_or_else(|| t("常用", "Common").to_string(), |c| c.name.clone());
                app.main_view
                    .open_preview_collection_icon_picker(active_category, cat_name);
            } else {
                app.main_view.selected_id = items.first().map_or(0, |i| i64::from(i.id));
                app.main_view.keyboard_focus = true;
            }
        }
        "main-tiles" => {
            push_preview_entries(&mut app, &data.grid_items, active_category, 0);
            app.settings.tile_view = true;
            app.main_view.selected_id = data.grid_items.first().map_or(0, |i| i64::from(i.id));
            app.main_view.keyboard_focus = true;
        }
        "main-list" | "main-list-compact" | "main-typography" => {
            if scene_id == "main-typography" {
                preview_typography(&mut app.settings, en);
                // Vary the sample label lengths to show the alignment within the rail.
                let labels = [
                    t("应用", "Apps"),
                    t("开发", "Dev"),
                    t("文件夹", "Folders"),
                    t("文档", "Docs"),
                ];
                for (category, label) in app
                    .collections
                    .iter_mut()
                    .filter(|c| c.parent_id == Some(active_group))
                    .zip(labels)
                {
                    category.name = label.into();
                }
            }
            let items = if data.list_items.is_empty() {
                &data.grid_items
            } else {
                &data.list_items
            };
            push_preview_entries(&mut app, items, active_category, 0);
            app.settings.list_view = true;
            app.settings.compact_list = scene_id == "main-list-compact";
            app.main_view.pinned = true;
            app.main_view.selected_id = items.first().map_or(0, |i| i64::from(i.id));
            app.main_view.keyboard_focus = true;
        }
        "main-waterfall" => {
            app.settings.hide_category_rail = true;
            let titles = if en {
                ["Daily apps", "More tools", "Documents", "Empty"]
            } else {
                ["日常应用", "其他工具", "常用文档", "待整理"]
            };
            // Replace active group's categories with the 4 showcase waterfall sections:
            // expanded (5), collapsed (3), expanded (5), empty (0).
            app.collections
                .retain(|c| c.parent_id != Some(active_group));
            let cat_ids = [101i64, 102, 103, 104];
            for (pos, (&cid, &title)) in cat_ids.iter().zip(titles.iter()).enumerate() {
                app.collections.push(Collection {
                    id: cid,
                    parent_id: Some(active_group),
                    name: title.into(),
                    position: pos as i64,
                });
            }
            app.collection = cat_ids[0];
            app.browsing.collapsed.insert(cat_ids[1]);

            let sec1: Vec<PreviewItem> = data.grid_items.iter().take(5).cloned().collect();
            push_preview_entries(&mut app, &sec1, cat_ids[0], 0);

            // Collapsed section with 3 items (so count badge shows "3")
            for (idx, item) in data.grid_items.iter().skip(9).take(3).enumerate() {
                let mut cloned = item.clone();
                cloned.id = 300 + idx as i32;
                let entry = entry_from_preview(&cloned, cat_ids[1], idx as i64);
                app.entries.push(entry);
            }

            let sec3: Vec<PreviewItem> = data.grid_items.iter().skip(5).take(5).cloned().collect();
            push_preview_entries(&mut app, &sec3, cat_ids[2], 0);
        }
        "main-linked-folder" => {
            let linked_path = r"D:\Workspace\Tools";
            if let Some(cat) = app.collections.iter_mut().find(|c| c.id == second_category) {
                cat.name = t("工具目录", "Tools Dir").into();
            }
            app.settings.linked_folders.push(LinkedFolder {
                collection_id: second_category,
                path: linked_path.into(),
            });
            app.collection = second_category;

            let pick = |idx: usize| data.grid_items.get(idx).and_then(|i| i.icon.clone());
            let mirrored = [
                PreviewItem {
                    checked: false,
                    id: 201,
                    name: t("脚本目录", "Scripts").into(),
                    detail: r"D:\Workspace\Tools\Scripts".into(),
                    tooltip_notes: String::new(),
                    kind: 2,
                    icon: None,
                },
                PreviewItem {
                    checked: false,
                    id: 202,
                    name: t("配置备份", "Configs").into(),
                    detail: r"D:\Workspace\Tools\Configs".into(),
                    tooltip_notes: String::new(),
                    kind: 2,
                    icon: None,
                },
                PreviewItem {
                    checked: false,
                    id: 203,
                    name: t("发布产物", "Releases").into(),
                    detail: r"D:\Workspace\Tools\Releases".into(),
                    tooltip_notes: String::new(),
                    kind: 2,
                    icon: None,
                },
                PreviewItem {
                    checked: false,
                    id: 204,
                    name: "Terminal".into(),
                    detail: r"D:\Workspace\Tools\Terminal.lnk".into(),
                    tooltip_notes: String::new(),
                    kind: 4,
                    icon: pick(1),
                },
                PreviewItem {
                    checked: false,
                    id: 205,
                    name: "Everything".into(),
                    detail: r"D:\Workspace\Tools\Everything.exe".into(),
                    tooltip_notes: String::new(),
                    kind: 0,
                    icon: pick(2),
                },
                PreviewItem {
                    checked: false,
                    id: 206,
                    name: "Notes.md".into(),
                    detail: r"D:\Workspace\Tools\Notes.md".into(),
                    tooltip_notes: String::new(),
                    kind: 1,
                    icon: pick(6),
                },
                PreviewItem {
                    checked: false,
                    id: 207,
                    name: "sync-env.vbs".into(),
                    detail: r"D:\Workspace\Tools\sync-env.vbs".into(),
                    tooltip_notes: String::new(),
                    kind: 1,
                    icon: pick(0),
                },
                PreviewItem {
                    checked: false,
                    id: 208,
                    name: t("取色工具", "Color Picker").into(),
                    detail: r"D:\Workspace\Tools\ColorPicker.exe".into(),
                    tooltip_notes: String::new(),
                    kind: 0,
                    icon: pick(10),
                },
            ];
            push_preview_entries(&mut app, &mirrored, second_category, 0);
        }
        "main-search" | "main-search-wide" => {
            push_preview_entries(&mut app, &data.grid_items, active_category, 0);
            let cat_ids: Vec<i64> = app
                .collections
                .iter()
                .filter(|c| c.parent_id == Some(active_group))
                .map(|c| c.id)
                .collect();
            let mut result_ids = Vec::with_capacity(data.search_results.len());
            for (idx, item) in data.search_results.iter().enumerate() {
                let target_cat = cat_ids.get(idx).copied().unwrap_or(active_category);
                if target_cat == active_category
                    && data
                        .grid_items
                        .iter()
                        .any(|grid_item| grid_item.id == item.id)
                {
                    result_ids.push(i64::from(item.id));
                    continue;
                }
                // Keep synthetic results outside the grid's i32 ID range.
                let result_id = i64::from(i32::MAX) + 1 + idx as i64;
                let mut entry = entry_from_preview(item, target_cat, idx as i64);
                entry.id = result_id;
                // Give realistic alias/notes matches for showcase entries so real `match_hint`
                // accurately reflects name, alias, and notes search rather than a fallback hint.
                if idx == 1 && !entry.name.to_lowercase().contains(&data.search_query) {
                    entry.notes = t("PowerShell 与 Code 终端", "PowerShell & Code terminal").into();
                } else if idx == 2 && !entry.name.to_lowercase().contains(&data.search_query) {
                    entry.notes =
                        t("本地源码与 code 仓库", "Local source code repositories").into();
                } else if idx == 3 && !entry.name.to_lowercase().contains(&data.search_query) {
                    entry.aliases = "code, git".into();
                }
                if let Some(bmp) = &item.icon {
                    app.icon_store.insert_preview_bitmap(result_id, bmp.clone());
                }
                app.entries.push(entry);
                result_ids.push(result_id);
            }
            app.main_view.search_open = true;
            app.main_view.search_query = data.search_query.clone();
            app.main_view.search_scope = SearchScope::All;
            app.search_results = result_ids.clone();
            app.main_view.selected_id = result_ids.first().copied().unwrap_or(0);
        }
        "main-batch" | "main-batch-target" => {
            push_preview_entries(&mut app, &data.grid_items, active_category, 0);
            for item in &data.grid_items {
                if item.checked {
                    app.browsing.selected.insert(i64::from(item.id));
                }
            }
            // Add 2 selected items in another category so the batch pill shows "5 · 2 hidden".
            for (idx, name) in [t("脚本工具", "Scripts"), t("日志查看器", "Log Viewer")]
                .into_iter()
                .enumerate()
            {
                let hidden_id = 900 + idx as i64;
                app.entries.push(Entry {
                    id: hidden_id,
                    collection_id: second_category,
                    name: name.into(),
                    aliases: String::new(),
                    notes: String::new(),
                    target: Target::Program {
                        path: format!(r"D:\Tools\hidden_{idx}.exe"),
                        arguments: String::new(),
                        working_dir: String::new(),
                        elevated: false,
                        show: Default::default(),
                    },
                    position: idx as i64,
                    icon: Vec::new(),
                });
                app.browsing.selected.insert(hidden_id);
            }
            app.main_view.batch_mode = true;
            if scene_id == "main-batch-target" {
                let mut expanded = HashSet::new();
                for g in data.groups.iter().take(2) {
                    expanded.insert(i64::from(g.id));
                }
                app.main_view.open_preview_batch_target(
                    BatchAction::Move,
                    expanded,
                    active_category,
                    1,
                );
            }
        }
        "main-discover" => {
            push_preview_entries(&mut app, &data.grid_items, active_category, 0);
            let apps: Vec<DiscoveredApp> = data
                .discover_items
                .iter()
                .map(|d| DiscoveredApp {
                    name: d.name.clone(),
                    detail: d.detail.clone(),
                    target: if d.detail.contains('!') {
                        Target::App {
                            aumid: d.detail.clone(),
                        }
                    } else {
                        Target::Program {
                            path: d.detail.clone(),
                            arguments: String::new(),
                            working_dir: String::new(),
                            elevated: false,
                            show: Default::default(),
                        }
                    },
                    icon_source: None,
                })
                .collect();
            let checked: Vec<bool> = data.discover_items.iter().map(|d| d.checked).collect();
            app.tools_state
                .open_preview_discover(active_category, apps, checked);
        }
        "main-broken" => {
            push_preview_entries(&mut app, &data.grid_items, active_category, 0);
            let items: Vec<BrokenItem> = data
                .broken_items
                .iter()
                .enumerate()
                .map(|(idx, b)| BrokenItem {
                    id: 700 + idx as i64,
                    name: b.name.clone(),
                    target: b.target.clone(),
                    reason: b.reason.clone(),
                    relocatable: b.relocatable,
                })
                .collect();
            app.tools_state.open_preview_broken(items);
        }
        "main-convert" => {
            push_preview_entries(&mut app, &data.grid_items, active_category, 0);
            let mut scope = HashSet::new();
            let mut expanded = HashSet::new();
            for g in data.groups.iter().take(2) {
                expanded.insert(i64::from(g.id));
            }
            for c in app
                .collections
                .iter()
                .filter(|c| c.parent_id == Some(active_group))
            {
                scope.insert(c.id);
            }
            if let Some(first_second_cat) = app
                .collections
                .iter()
                .find(|c| c.parent_id.is_some() && c.parent_id != Some(active_group))
            {
                scope.insert(first_second_cat.id);
            }
            let preview = commands::conversion_preview(&app.entries, &scope, &app.data_dir, true);
            app.tools_state
                .open_preview_conversion(true, scope, expanded, preview);
        }
        "main-import" => {
            push_preview_entries(&mut app, &data.grid_items, active_category, 0);
            app.tools_state.open_preview_import();
        }
        "main-empty" => {
            // Keep active category empty so real empty-category onboarding renders.
        }
        "main-rename" => {
            push_preview_entries(&mut app, &data.grid_items, active_category, 0);
            app.main_view.inline_edit = Some(InlineEdit::RenameCollection(active_category));
            app.main_view.inline_text = data
                .categories
                .first()
                .map(|c| c.name.clone())
                .unwrap_or_else(|| t("日常应用", "Daily Apps").into());
        }
        "main-delete" => {
            push_preview_entries(&mut app, &data.grid_items, active_category, 0);
            let destinations = vec![
                (
                    active_category,
                    t("常用 / 日常应用", "Common / Daily Apps").into(),
                ),
                (
                    second_category,
                    t("常用 / 开发工具", "Common / Dev Tools").into(),
                ),
                (999, t("开发 / 编辑器与 IDE", "Dev / Editors & IDEs").into()),
            ];
            app.main_view.open_preview_delete_collection(
                888,
                t("常用 / 临时工具", "Common / Temp Tools").into(),
                false,
                destinations,
            );
        }
        _ => {
            push_preview_entries(&mut app, &data.grid_items, active_category, 0);
        }
    }

    app.sync_preview_indices();
    Ok(app)
}

fn build_editor_app(
    scene_id: &str,
    data: &PreviewData,
    dark: bool,
    en: bool,
) -> Result<CpuiApp, String> {
    let t = |zh, en_s| if en { en_s } else { zh };
    let mut app = CpuiApp::new_headless_for_preview(PathBuf::from(&data.data_path), dark, en)?;
    seed_base_library(&mut app, data, en);

    // Ensure a dedicated "Tools" subcategory exists under active group for system-action/keystroke.
    let tools_cat_id = 199i64;
    app.collections.push(Collection {
        id: tools_cat_id,
        parent_id: Some(app.group),
        name: t("工具", "Tools").into(),
        position: 99,
    });
    let active_cat = app.collection;
    let web_cat = app
        .collections
        .iter()
        .filter(|c| c.parent_id == Some(app.group))
        .nth(3)
        .map_or(active_cat, |c| c.id);

    app.editor_state.open = true;
    app.editor_state.generation = 1;
    app.editor_state.collection_id = active_cat;

    match scene_id {
        "editor-url" => {
            app.editor_state.editing_id = 0;
            app.editor_state.kind = 3;
            app.editor_state.name = "GitHub".into();
            app.editor_state.target = "https://github.com".into();
            app.editor_state.aliases = t("gh, git, 代码托管", "gh, git, repos").into();
            app.editor_state.collection_id = web_cat;
            app.editor_state.icon_bitmap = data.editor_url_icon.clone();
            if app.editor_state.icon_bitmap.is_some() {
                app.editor_state.icon_bytes = vec![1];
            }
        }
        "editor-app-link" => {
            app.editor_state.kind = 3;
            app.editor_state.name = "Counter-Strike 2".into();
            app.editor_state.target = "steam://run/730".into();
            app.editor_state.aliases = "CS2".into();
        }
        "editor-system-action" => {
            app.editor_state.editing_id = 1;
            app.editor_state.name = SystemAction::Calculator.label().into();
            app.editor_state.collection_id = tools_cat_id;
            app.editor_state
                .set_preview_system_action(SystemAction::Calculator);
        }
        "editor-keystroke-add" => {
            app.editor_state.editing_id = 0;
            app.editor_state.name.clear();
            app.editor_state.collection_id = tools_cat_id;
            app.editor_state
                .set_preview_keystroke(false, false, false, false, String::new());
        }
        "editor-keystroke" => {
            app.editor_state.editing_id = 1;
            app.editor_state.name = t("显示桌面", "Show desktop").into();
            app.editor_state.collection_id = tools_cat_id;
            app.editor_state
                .set_preview_keystroke(true, false, false, false, "D".into());
        }
        "editor-app-picker" => {
            app.editor_state.editing_id = 0;
            app.editor_state.kind = 5;
            app.editor_state.name = t("Windows 终端", "Windows Terminal").into();
            let apps: Vec<(String, String)> = data
                .picker_apps
                .iter()
                .map(|a| (a.aumid.clone(), a.name.clone()))
                .collect();
            app.editor_state.open_preview_app_picker(apps, 0);
        }
        "editor-icon-picker" => {
            app.editor_state.editing_id = 1;
            app.editor_state.kind = 0;
            app.editor_state.name = "VS Code".into();
            app.editor_state.target = r"C:\Windows\explorer.exe".into();
            app.editor_state.set_preview_program_fields(
                "--reuse-window".into(),
                r"D:\Workspace\Projects".into(),
                false,
                0,
            );
            app.editor_state.icon_bitmap = data.editor_program_icon.clone();
            if app.editor_state.icon_bitmap.is_some() {
                app.editor_state.icon_bytes = vec![1];
            }
            let icons: Vec<(i32, Bitmap)> = data
                .grid_items
                .iter()
                .enumerate()
                .filter_map(|(idx, item)| item.icon.clone().map(|bmp| (idx as i32, bmp)))
                .collect();
            app.editor_state.open_preview_icon_picker(
                PathBuf::from(r"C:\Windows\System32\shell32.dll"),
                icons,
                1,
            );
        }
        "editor-collection-tree" => {
            app.editor_state.editing_id = 1;
            app.editor_state.kind = 0;
            app.editor_state.name = "VS Code".into();
            app.editor_state.target = r"C:\Program Files\Microsoft VS Code\Code.exe".into();
            app.editor_state.icon_bitmap = data.editor_program_icon.clone();
            if app.editor_state.icon_bitmap.is_some() {
                app.editor_state.icon_bytes = vec![1];
            }
            let mut expanded = HashSet::new();
            for g in data.groups.iter().take(2) {
                expanded.insert(i64::from(g.id));
            }
            app.editor_state.open_preview_collection_tree(expanded, 1);
        }
        _ => {
            // `editor-program`
            app.editor_state.editing_id = 1;
            app.editor_state.kind = 0;
            app.editor_state.name = "VS Code".into();
            app.editor_state.target = r"C:\Program Files\Microsoft VS Code\Code.exe".into();
            app.editor_state.set_preview_program_fields(
                "--reuse-window".into(),
                r"D:\Workspace\Projects".into(),
                false,
                0,
            );
            app.editor_state.icon_bitmap = data.editor_program_icon.clone();
            if app.editor_state.icon_bitmap.is_some() {
                app.editor_state.icon_bytes = vec![1];
            }
        }
    }

    app.editor_state.mark_preview_hydrated();
    app.sync_preview_indices();
    Ok(app)
}

fn build_settings_app(
    scene_id: &str,
    data: &PreviewData,
    dark: bool,
    en: bool,
) -> Result<CpuiApp, String> {
    let mut app = CpuiApp::new_headless_for_preview(PathBuf::from(&data.data_path), dark, en)?;
    seed_base_library(&mut app, data, en);
    app.settings_state.open = true;

    app.settings.theme_mode = if dark { 2 } else { 1 };
    app.settings.language = if en { 2 } else { 1 };
    app.settings.ui_scale_percent = 100;
    app.settings.show_icon_labels = true;
    app.settings.hide_category_rail = false;
    app.settings.double_click = false;
    app.settings.hide_after_launch = false;
    app.settings.launch_on_cursor_screen = false;
    app.settings.autostart = false;
    app.settings.hotkey_enabled = true;
    app.settings.hotkey = raptim::hotkey::DEFAULT.into();
    app.settings.middle_click_summon = false;
    app.settings.summon_position = Some(Settings::SUMMON_POSITION_CURSOR_SCREEN);
    app.settings.edge_hide = true;
    app.settings.edge_strip_visible = true;
    app.settings.edge_strip_width_px = 1;
    app.settings.edge_hover_reveal = true;
    app.settings.edge_reveal_delay_ms = Settings::DEFAULT_EDGE_REVEAL_DELAY_MS;
    app.settings.edge_collapse_delay_ms = Settings::DEFAULT_EDGE_COLLAPSE_DELAY_MS;
    app.settings.fullscreen_protection = true;
    app.settings.protection_log = false;
    app.settings.protected_apps = data.protected_apps.clone();
    app.settings.relative_paths = true;

    match scene_id {
        "settings-general" | "settings-typography" => {
            if scene_id == "settings-typography" {
                preview_typography(&mut app.settings, en);
            }
            app.settings_state.page = 0;
            app.settings_state.show_preview_saved();
        }
        "settings-summon" => {
            app.settings_state.page = 1;
        }
        "settings-edge" => {
            app.settings_state.page = 1;
            app.settings.hotkey_enabled = true;
            app.settings.edge_hide = true;
            app.settings.edge_strip_visible = true;
            app.settings.edge_strip_width_px = 3;
            app.settings.edge_hover_reveal = true;
            app.settings.edge_reveal_delay_ms = 120;
            app.settings.edge_collapse_delay_ms = Settings::DEFAULT_EDGE_COLLAPSE_DELAY_MS;
        }
        "settings-protection" => {
            app.settings_state.page = 2;
        }
        "settings-about" => {
            app.settings_state.page = 3;
        }
        "settings-notices" => {
            app.settings_state.page = 3;
            app.settings_state.open_preview_legal(1);
        }
        _ => {
            app.settings_state.page = 0;
        }
    }

    app.sync_preview_indices();
    Ok(app)
}

/// Renders one scene offscreen using the **REAL** `raptim_cpui::views::{main,editor,settings}_view`
/// inside `cpui::Offscreen` without creating an OS window or stealing foreground focus.
pub fn render_scene(
    scene: &SceneSpec,
    data: &PreviewData,
    dark: bool,
    scale: f32,
    en: bool,
) -> Result<RgbBuffer, String> {
    if !SCENES.iter().any(|s| s.id == scene.id) {
        return Err(format!("未知预览场景：{}", scene.id));
    }

    let (w, h, rgb) = if scene.id.starts_with("main-") {
        let app = build_main_app(scene.id, data, dark, en)?;
        offscreen::render_app_rgb(
            app,
            scene.width,
            scene.height,
            scale,
            dark,
            en,
            if scene.id == "main-file-drop" {
                main_view::render_preview_file_drop
            } else {
                main_view::render
            },
        )
    } else if scene.id.starts_with("editor-") {
        let app = build_editor_app(scene.id, data, dark, en)?;
        offscreen::render_app_rgb(
            app,
            scene.width,
            scene.height,
            scale,
            dark,
            en,
            editor_view::render,
        )
    } else if scene.id.starts_with("settings-") {
        let app = build_settings_app(scene.id, data, dark, en)?;
        let scroll_y = if scene.id == "settings-edge" {
            296.0
        } else {
            0.0
        };
        offscreen::render_app_rgb_scrolled(
            app,
            scene.width,
            scene.height,
            scale,
            dark,
            en,
            scroll_y,
            settings_view::render,
        )
    } else {
        return Err(format!("未知预览场景分组：{}", scene.id));
    }
    .map_err(|e| format!("离屏渲染场景 {} 失败：{e}", scene.id))?;

    RgbBuffer::from_raw(w, h, rgb).ok_or_else(|| "转换 RGB 图像缓冲失败".to_string())
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::HashSet;

    #[test]
    fn scene_ids_are_unique_kebab_case_and_sized() {
        let mut seen = HashSet::new();
        for s in SCENES {
            assert!(!s.id.is_empty());
            assert!(
                s.id.bytes()
                    .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'-'),
                "invalid scene id: {}",
                s.id
            );
            assert!(seen.insert(s.id), "duplicate scene id: {}", s.id);
            assert!(
                !s.group_en.is_empty() && !s.title_en.is_empty() && !s.description_en.is_empty()
            );
            assert!(s.width > 0.0 && s.height > 0.0);
        }
    }

    #[test]
    fn showcase_preset_covers_every_window_group() {
        let groups: HashSet<&str> = SCENES
            .iter()
            .filter(|s| s.in_showcase)
            .map(|s| s.group)
            .collect();
        assert!(groups.contains("主窗口"));
        assert!(groups.contains("编辑窗口"));
        assert!(groups.contains("设置窗口"));

        let groups_en: HashSet<&str> = SCENES
            .iter()
            .filter(|s| s.in_showcase)
            .map(|s| s.group_en)
            .collect();
        assert!(groups_en.contains("Main Window"));
        assert!(groups_en.contains("Editor"));
        assert!(groups_en.contains("Settings"));
    }

    #[test]
    fn offscreen_scene_renders_and_encodes_png_via_wic() {
        let data = crate::demo::demo_data(true);
        let spec = SCENES.iter().find(|s| s.id == "main-grid").unwrap();
        let raw = render_scene(spec, &data, false, 1.0, true).expect("render main-grid");
        assert_eq!(raw.width(), spec.width as u32);
        assert_eq!(raw.height(), spec.height as u32);
        let framed =
            crate::compose::frame_screenshot(&raw, false, 1.0, crate::compose::FrameStyle::Raw);
        let png = raptim::icons::encode_png(framed.width(), framed.height(), framed.as_raw())
            .expect("WIC PNG encode");
        assert!(png.starts_with(b"\x89PNG\r\n\x1a\n"));
        assert!(png.len() > 256);
    }

    #[test]
    fn real_views_render_all_scenes_without_panic() {
        let data = crate::demo::demo_data(false);
        for spec in SCENES {
            let raw = render_scene(spec, &data, false, 1.0, false)
                .unwrap_or_else(|e| panic!("failed to render {}: {e}", spec.id));
            assert_eq!(raw.width(), spec.width as u32);
            assert_eq!(raw.height(), spec.height as u32);
        }
    }
}
