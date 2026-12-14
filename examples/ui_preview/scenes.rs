use crate::PlatformHandle;
use crate::demo::PreviewData;
use raptim::model::SystemAction;
use raptim::{
    EditorWindow, GridRow, I18n, Item, MainWindow, PeIconOption, SettingsWindow, WaterfallSection,
};
use slint::{ComponentHandle, ModelRc, SharedString, VecModel};
use std::rc::Rc;

fn set_main_grid_rows(ui: &MainWindow, count: usize, cols: usize, row_height: i32, batch: bool) {
    let layout = raptim::session::GridLayout::build(
        &[(ui.get_category_id() as i64, "", count)],
        cols,
        row_height,
        30,
        false,
        batch,
    );
    set_layout(ui, layout);
}

fn set_layout(ui: &MainWindow, layout: raptim::session::GridLayout) {
    ui.set_has_waterfall_headers(layout.has_headers);
    ui.set_grid_content_height(layout.total_height as f32);
    let sections: Vec<WaterfallSection> = layout
        .sections
        .into_iter()
        .map(|s| WaterfallSection {
            category_id: s.category_id as i32,
            title: s.title.into(),
            collapsed: s.collapsed,
            empty: s.empty,
            select_state: 0,
            selected_count: 0,
            total_count: s.section_count as i32,
            y_start: s.y_start as f32,
            y_end: s.y_end as f32,
            linked: false,
            linked_path: "".into(),
        })
        .collect();
    let rows: Vec<GridRow> = layout
        .rows
        .into_iter()
        .filter(|r| !r.is_header)
        .map(|r| GridRow {
            y_start: r.y_start as f32,
            height: (r.y_end - r.y_start) as f32,
            empty_slot: r.empty_slot,
            spacer: r.spacer,
            category_id: r.category_id as i32,
            item_start: r.item_start as i32,
            item_count: r.item_count as i32,
            linked: false,
        })
        .collect();
    ui.set_waterfall_sections(Rc::new(VecModel::from(sections)).into());
    ui.set_grid_rows(Rc::new(VecModel::from(rows)).into());
}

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
        width: 400.0,
        height: 448.0,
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
        width: 400.0,
        height: 448.0,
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
        width: 400.0,
        height: 448.0,
    },
    SceneSpec {
        id: "editor-keystroke-add",
        group: "编辑窗口",
        group_en: "Editor",
        title: "添加项目 · 快捷键",
        title_en: "Add item · Keystroke",
        description: "可点选修饰键并输入主键的空表单。",
        description_en: "An empty keystroke form with modifier buttons and a key field.",
        in_showcase: false,
        width: 400.0,
        height: 448.0,
    },
    SceneSpec {
        id: "editor-keystroke",
        group: "编辑窗口",
        group_en: "Editor",
        title: "编辑项目 · 快捷键",
        title_en: "Editor · Keystroke",
        description: "通过 Win 按钮和主键 D 设置显示桌面。",
        description_en: "Show Desktop configured with the Win button and the D key.",
        in_showcase: false,
        width: 400.0,
        height: 448.0,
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
        width: 400.0,
        height: 448.0,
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
        width: 400.0,
        height: 448.0,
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
        width: 400.0,
        height: 448.0,
    },
    SceneSpec {
        id: "settings-general",
        group: "设置窗口",
        group_en: "Settings",
        title: "设置 · 常规",
        title_en: "Settings · General",
        description: "配置主题、语言、界面大小缩放、开机启动与项目启动方式，按需展开更多交互选项。",
        description_en: "Configure theme, language, UI scale, startup, and launch clicks, with extra interaction options folded on demand.",
        in_showcase: true,
        width: 472.0,
        height: 492.0,
    },
    SceneSpec {
        id: "settings-summon",
        group: "设置窗口",
        group_en: "Settings",
        title: "设置 · 呼出与窗口",
        title_en: "Settings · Summon & Window",
        description: "一页集中配置全局热键、鼠标中键呼出、呼出位置、贴边收纳与窗口置顶/失焦行为。",
        description_en: "Configure global hotkey, middle-click summon, summon position, edge docking, and window behavior in one view.",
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
        description: "展示贴边收纳开启后的露边宽度、呼出/收起延迟与窗口设置。",
        description_en: "Configure edge strip width, reveal/collapse delays, and window behavior with auto-hide enabled.",
        in_showcase: false,
        width: 472.0,
        height: 492.0,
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
        description: "管理数据目录、相对路径偏好、SQLite 备份恢复与版本、更新检查、GPL-3.0 许可及技术归属。",
        description_en: "Manage data folder, relative paths, SQLite backup/restore, version, update checks, GPL-3.0 license, and attribution.",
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

fn model<T: Clone + 'static>(items: Vec<T>) -> ModelRc<T> {
    Rc::new(VecModel::from(items)).into()
}

fn strings(values: &[String]) -> ModelRc<SharedString> {
    let items: Vec<SharedString> = values
        .iter()
        .map(|s| SharedString::from(s.as_str()))
        .collect();
    Rc::new(VecModel::from(items)).into()
}

fn configure_main(ui: &MainWindow, data: &PreviewData, batch_checked: bool, en: bool) {
    ui.global::<I18n>().set_en(en);
    ui.set_groups(model(data.groups.clone()));
    ui.set_categories(model(data.categories.clone()));
    ui.set_group_id(data.active_group);
    ui.set_category_id(data.active_category);
    ui.set_icon_size(1);
    ui.set_list_view(false);
    ui.set_compact_list(false);
    let items: Vec<Item> = data
        .grid_items
        .iter()
        .cloned()
        .map(|mut item| {
            if !batch_checked {
                item.checked = false;
            }
            item
        })
        .collect();
    let count = items.len();
    ui.set_items(model(items));
    set_main_grid_rows(ui, count, 4, 92, batch_checked);
}

fn configure_settings(ui: &SettingsWindow, data: &PreviewData, dark: bool, en: bool) {
    ui.global::<I18n>().set_en(en);
    ui.set_app_version(env!("CARGO_PKG_VERSION").into());
    ui.set_rust_version(env!("RAPTIM_RUST_VERSION").into());
    ui.set_theme_mode(if dark { 2 } else { 1 });
    ui.set_language_mode(if en { 2 } else { 1 });
    ui.set_data_path(data.data_path.clone().into());
    ui.set_license_lines(strings(&data.license_lines));
    ui.set_notice_items(model(data.notice_items.clone()));
    ui.set_protected_apps(strings(&data.protected_apps));
}

/// Renders one scene offscreen via Slint's software renderer without creating an OS window.
pub fn render_scene(
    scene: &SceneSpec,
    data: &PreviewData,
    dark: bool,
    scale: f32,
    en: bool,
    platform: &PlatformHandle,
) -> Result<image::RgbImage, String> {
    match scene.id {
        "main-waterfall" => {
            let ui = MainWindow::new().map_err(|error| error.to_string())?;
            configure_main(&ui, data, false, en);
            ui.set_hide_category_rail(true);
            let titles = if en {
                ["Daily apps", "More tools", "Documents", "Empty"]
            } else {
                ["日常应用", "其他工具", "常用文档", "待整理"]
            };
            let count = data.grid_items.len().min(10);
            let sections = [
                (1, titles[0], count.min(5)),
                (2, titles[1], 3),
                (3, titles[2], count.saturating_sub(5)),
                (4, titles[3], 0),
            ];
            set_layout(
                &ui,
                raptim::session::GridLayout::build_folded(
                    &sections,
                    5,
                    92,
                    30,
                    true,
                    false,
                    &[2].into(),
                ),
            );
            platform.render_component(&ui, dark, scale, scene.width, scene.height)
        }
        "main-linked-folder" => {
            let ui = MainWindow::new().map_err(|e| e.to_string())?;
            configure_main(&ui, data, false, en);
            let linked_path = r"D:\Workspace\Tools";
            let mut categories = data.categories.clone();
            if let Some(second) = categories.get_mut(1) {
                second.name = if en { "Tools Dir" } else { "工具目录" }.into();
                second.linked = true;
                second.linked_path = linked_path.into();
            }
            let active_linked = categories.get(1).map_or(data.active_category, |c| c.id);
            ui.set_categories(model(categories));
            ui.set_category_id(active_linked);
            ui.set_current_category_linked(true);
            ui.set_current_category_linked_path(linked_path.into());

            let mk_item = |id: i32, name: &str, path: &str, kind: i32, icon: slint::Image| Item {
                checked: false,
                id,
                name: name.into(),
                detail: path.into(),
                tooltip_path: path.into(),
                tooltip_notes: "".into(),
                kind,
                icon: icon.clone(),
                drag_icon: icon,
                linked: true,
            };
            let pick_icon = |idx: usize| {
                data.grid_items
                    .get(idx)
                    .map(|i| i.icon.clone())
                    .unwrap_or_default()
            };
            let mirrored = vec![
                mk_item(
                    201,
                    if en { "Scripts" } else { "脚本目录" },
                    r"D:\Workspace\Tools\Scripts",
                    2,
                    slint::Image::default(),
                ),
                mk_item(
                    202,
                    if en { "Configs" } else { "配置备份" },
                    r"D:\Workspace\Tools\Configs",
                    2,
                    slint::Image::default(),
                ),
                mk_item(
                    203,
                    if en { "Releases" } else { "发布产物" },
                    r"D:\Workspace\Tools\Releases",
                    2,
                    slint::Image::default(),
                ),
                mk_item(
                    204,
                    "Terminal",
                    r"D:\Workspace\Tools\Terminal.lnk",
                    4,
                    pick_icon(1),
                ),
                mk_item(
                    205,
                    "Everything",
                    r"D:\Workspace\Tools\Everything.exe",
                    0,
                    pick_icon(2),
                ),
                mk_item(
                    206,
                    "Notes.md",
                    r"D:\Workspace\Tools\Notes.md",
                    1,
                    pick_icon(6),
                ),
                mk_item(
                    207,
                    "sync-env.vbs",
                    r"D:\Workspace\Tools\sync-env.vbs",
                    1,
                    pick_icon(0),
                ),
                mk_item(
                    208,
                    if en { "Palette" } else { "取色工具" },
                    r"D:\Workspace\Tools\Palette.exe",
                    0,
                    pick_icon(10),
                ),
            ];
            let count = mirrored.len();
            ui.set_items(model(mirrored));
            let layout = raptim::session::GridLayout::build(
                &[(i64::from(active_linked), "", count)],
                4,
                92,
                30,
                false,
                false,
            );
            let rows: Vec<GridRow> = layout
                .rows
                .into_iter()
                .filter(|r| !r.is_header)
                .map(|r| GridRow {
                    y_start: r.y_start as f32,
                    height: (r.y_end - r.y_start) as f32,
                    empty_slot: r.empty_slot,
                    spacer: r.spacer,
                    category_id: r.category_id as i32,
                    item_start: r.item_start as i32,
                    item_count: r.item_count as i32,
                    linked: true,
                })
                .collect();
            ui.set_has_waterfall_headers(false);
            ui.set_grid_content_height(layout.total_height as f32);
            ui.set_waterfall_sections(ModelRc::default());
            ui.set_grid_rows(model(rows));
            platform.render_component(&ui, dark, scale, scene.width, scene.height)
        }
        "main-grid" => {
            let ui = MainWindow::new().map_err(|e| e.to_string())?;
            configure_main(&ui, data, false, en);
            if let Some(first) = data.grid_items.first() {
                ui.set_selected_id(first.id);
                ui.set_keyboard_focus(true);
            }
            platform.render_component(&ui, dark, scale, scene.width, scene.height)
        }
        "main-icon-only" => {
            let ui = MainWindow::new().map_err(|e| e.to_string())?;
            configure_main(&ui, data, false, en);
            ui.set_show_icon_labels(false);
            set_main_grid_rows(&ui, data.grid_items.len(), 5, 54, false);
            if let Some(first) = data.grid_items.first() {
                ui.set_selected_id(first.id);
                ui.set_keyboard_focus(true);
            }
            platform.render_component(&ui, dark, scale, scene.width, scene.height)
        }
        "main-list" | "main-list-compact" => {
            let ui = MainWindow::new().map_err(|e| e.to_string())?;
            configure_main(&ui, data, false, en);
            ui.set_list_view(true);
            ui.set_compact_list(scene.id == "main-list-compact");
            ui.set_pinned(true);
            let items = data.list_items.iter().cloned().map(|mut item| {
                item.checked = false;
                item
            });
            let list: Vec<Item> = items.collect();
            let count = list.len();
            ui.set_items(model(list));
            set_main_grid_rows(
                &ui,
                count,
                1,
                if scene.id == "main-list-compact" {
                    30
                } else {
                    48
                },
                false,
            );
            if let Some(first) = data.list_items.first() {
                ui.set_selected_id(first.id);
            }
            platform.render_component(&ui, dark, scale, scene.width, scene.height)
        }
        "main-search" => {
            let ui = MainWindow::new().map_err(|e| e.to_string())?;
            configure_main(&ui, data, false, en);
            ui.on_highlight(|name, query| raptim::search::highlight(&name, &query));
            ui.set_search_open(true);
            ui.set_search_scope(0);
            ui.set_query(data.search_query.clone().into());
            ui.set_results(model(data.search_results.clone()));
            if let Some(first) = data.search_results.first() {
                ui.set_selected_id(first.id);
            }
            platform.render_component(&ui, dark, scale, scene.width, scene.height)
        }
        "main-batch" => {
            let ui = MainWindow::new().map_err(|e| e.to_string())?;
            configure_main(&ui, data, true, en);
            let checked_count = data.grid_items.iter().filter(|i| i.checked).count() as i32;
            ui.set_batch_mode(true);
            ui.set_batch_count(checked_count + 2);
            ui.set_batch_hidden(2);
            ui.set_batch_all_selected(
                checked_count > 0 && checked_count == data.grid_items.len() as i32,
            );
            platform.render_component(&ui, dark, scale, scene.width, scene.height)
        }
        "main-batch-target" => {
            let ui = MainWindow::new().map_err(|e| e.to_string())?;
            configure_main(&ui, data, true, en);
            let checked_count = data.grid_items.iter().filter(|i| i.checked).count() as i32;
            ui.set_batch_mode(true);
            ui.set_batch_count(checked_count.max(1));
            ui.set_batch_target_open(true);
            ui.set_batch_action(0);
            ui.set_batch_nodes(model(data.batch_nodes.clone()));
            ui.set_batch_destination(data.active_category);
            ui.set_batch_tree_index(1);
            ui.set_batch_target_name(
                if en {
                    "Destination: Common / Daily Apps"
                } else {
                    "目标位置：常用 / 日常应用"
                }
                .into(),
            );
            platform.render_component(&ui, dark, scale, scene.width, scene.height)
        }
        "main-discover" => {
            let ui = MainWindow::new().map_err(|e| e.to_string())?;
            configure_main(&ui, data, false, en);
            let selected = data.discover_items.iter().filter(|d| d.checked).count() as i32;
            ui.set_discover_open(true);
            ui.set_discover_loading(false);
            ui.set_discover_target_name(
                if en {
                    "Common / Daily Apps"
                } else {
                    "常用 / 日常应用"
                }
                .into(),
            );
            ui.set_discover_items(model(data.discover_items.clone()));
            ui.set_discover_selected_count(selected);
            platform.render_component(&ui, dark, scale, scene.width, scene.height)
        }
        "main-broken" => {
            let ui = MainWindow::new().map_err(|e| e.to_string())?;
            configure_main(&ui, data, false, en);
            ui.set_broken_open(true);
            ui.set_broken_loading(false);
            ui.set_broken_items(model(data.broken_items.clone()));
            platform.render_component(&ui, dark, scale, scene.width, scene.height)
        }
        "main-convert" => {
            let ui = MainWindow::new().map_err(|e| e.to_string())?;
            configure_main(&ui, data, false, en);
            ui.set_conversion_open(true);
            ui.set_conversion_relative(true);
            ui.set_scopes(model(data.conversion_scopes.clone()));
            ui.set_scope_selected(true);
            ui.set_conversion_summary(
                if en {
                    "14 convertible paths (2 cross-drive skipped, 3 URL/app entries N/A)"
                } else {
                    "可转换 14 项路径（跳过 2 项跨驱动器，3 项网页/应用不适用）"
                }
                .into(),
            );
            ui.set_conversion_details(
                if en {
                    "Skipped: Steam Library (on another drive E:\\)"
                } else {
                    "跳过：Steam 游戏库（位于不同驱动器 E:\\）"
                }
                .into(),
            );
            platform.render_component(&ui, dark, scale, scene.width, scene.height)
        }
        "main-empty" => {
            let ui = MainWindow::new().map_err(|e| e.to_string())?;
            configure_main(&ui, data, false, en);
            ui.set_items(ModelRc::default());
            set_main_grid_rows(&ui, 0, 4, 92, false);
            platform.render_component(&ui, dark, scale, scene.width, scene.height)
        }
        "main-rename" => {
            let ui = MainWindow::new().map_err(|e| e.to_string())?;
            configure_main(&ui, data, false, en);
            ui.set_inline_kind(1);
            ui.set_inline_text(if en { "Daily Apps" } else { "日常应用" }.into());
            platform.render_component(&ui, dark, scale, scene.width, scene.height)
        }
        "main-delete" => {
            let ui = MainWindow::new().map_err(|e| e.to_string())?;
            configure_main(&ui, data, false, en);
            ui.set_collection_delete(true);
            ui.set_delete_is_group(false);
            ui.set_delete_name(
                if en {
                    "Common / Temp Tools"
                } else {
                    "常用 / 临时工具"
                }
                .into(),
            );
            ui.set_delete_has_content(true);
            ui.set_delete_discard(false);
            ui.set_delete_names(if en {
                strings(&[
                    "Common / Daily Apps".into(),
                    "Common / Dev Tools".into(),
                    "Dev / Editors & IDEs".into(),
                ])
            } else {
                strings(&[
                    "常用 / 日常应用".into(),
                    "常用 / 开发工具".into(),
                    "开发 / 编辑器与 IDE".into(),
                ])
            });
            ui.set_delete_target(0);
            platform.render_component(&ui, dark, scale, scene.width, scene.height)
        }
        "editor-program" => {
            let ui = EditorWindow::new().map_err(|e| e.to_string())?;
            ui.global::<I18n>().set_en(en);
            ui.set_editing(true);
            ui.set_kind(0);
            ui.set_entry_name("VS Code".into());
            ui.set_entry_icon(data.editor_program_icon.clone());
            ui.set_collection_id(data.active_category);
            ui.set_collection_name(
                if en {
                    "Common / Daily Apps"
                } else {
                    "常用 / 日常应用"
                }
                .into(),
            );
            ui.set_target(r"C:\Program Files\Microsoft VS Code\Code.exe".into());
            ui.set_arguments("--reuse-window".into());
            ui.set_working_dir(r"D:\Workspace\Projects".into());
            ui.set_elevated(false);
            ui.set_show_mode(0);
            ui.set_aliases(
                if en {
                    "vscode, code, editor"
                } else {
                    "vscode, code, 编辑器"
                }
                .into(),
            );
            ui.set_notes(
                if en {
                    "Primary code editor with launch flags and custom working directory."
                } else {
                    "主力代码编辑器，支持命令行参数与独立工作目录。"
                }
                .into(),
            );
            platform.render_component(&ui, dark, scale, scene.width, scene.height)
        }
        "editor-icon-picker" => {
            let ui = EditorWindow::new().map_err(|e| e.to_string())?;
            ui.global::<I18n>().set_en(en);
            ui.set_editing(true);
            ui.set_kind(0);
            ui.set_entry_name("VS Code".into());
            ui.set_entry_icon(data.editor_program_icon.clone());
            ui.set_collection_id(data.active_category);
            ui.set_collection_name(
                if en {
                    "Common / Daily Apps"
                } else {
                    "常用 / 日常应用"
                }
                .into(),
            );
            ui.set_target(r"C:\Program Files\Microsoft VS Code\Code.exe".into());
            let icons: Vec<PeIconOption> = data
                .grid_items
                .iter()
                .take(12)
                .enumerate()
                .map(|(idx, item)| PeIconOption {
                    index: idx as i32,
                    image: item.icon.clone(),
                })
                .collect();
            ui.set_icon_picker_items(model(icons));
            ui.set_icon_picker_source(r"C:\Windows\System32\shell32.dll".into());
            ui.set_icon_picker_has_target(true);
            ui.set_icon_picker_loading(false);
            ui.set_icon_picker_selected(1);
            ui.set_icon_picker_open(true);
            platform.render_component(&ui, dark, scale, scene.width, scene.height)
        }
        "editor-system-action" | "editor-keystroke" | "editor-keystroke-add" => {
            let ui = EditorWindow::new().map_err(|error| error.to_string())?;
            ui.global::<I18n>().set_en(en);
            ui.set_editing(scene.id != "editor-keystroke-add");
            ui.set_collection_name(
                if en {
                    "Common / Tools"
                } else {
                    "常用 / 工具"
                }
                .into(),
            );
            if scene.id == "editor-system-action" {
                let action = SystemAction::Calculator;
                ui.set_kind(6);
                ui.set_entry_name(action.label().into());
                ui.set_system_action_names(model(
                    SystemAction::ALL
                        .iter()
                        .map(|action| action.dropdown_label().into())
                        .collect(),
                ));
                ui.set_system_action_icons(model(
                    SystemAction::ALL
                        .iter()
                        .copied()
                        .map(raptim::icons::system_action_icon)
                        .collect(),
                ));
                ui.set_system_action_index(action.index() as i32);
            } else {
                ui.set_kind(7);
                ui.set_entry_name(if en { "Show desktop" } else { "显示桌面" }.into());
                if scene.id == "editor-keystroke" {
                    ui.set_key_win(true);
                    ui.set_key_input("D".into());
                }
            }
            platform.render_component(&ui, dark, scale, scene.width, scene.height)
        }
        "editor-url" => {
            let ui = EditorWindow::new().map_err(|e| e.to_string())?;
            ui.global::<I18n>().set_en(en);
            ui.set_editing(false);
            ui.set_kind(3);
            ui.set_entry_name("GitHub".into());
            ui.set_entry_icon(data.editor_url_icon.clone());
            ui.set_collection_id(data.active_category);
            ui.set_collection_name(
                if en {
                    "Common / Web Docs"
                } else {
                    "常用 / 在线文档"
                }
                .into(),
            );
            ui.set_target("https://github.com".into());
            ui.set_aliases(
                if en {
                    "gh, git, repos"
                } else {
                    "gh, git, 代码托管"
                }
                .into(),
            );
            ui.set_notes(
                if en {
                    "Open-source repositories and issue tracking."
                } else {
                    "开源代码仓库与问题跟踪主页。"
                }
                .into(),
            );
            platform.render_component(&ui, dark, scale, scene.width, scene.height)
        }
        "editor-app-picker" => {
            let ui = EditorWindow::new().map_err(|e| e.to_string())?;
            ui.global::<I18n>().set_en(en);
            ui.set_editing(false);
            ui.set_kind(5);
            ui.set_collection_id(data.active_category);
            ui.set_collection_name(
                if en {
                    "Common / Daily Apps"
                } else {
                    "常用 / 日常应用"
                }
                .into(),
            );
            ui.set_picker_open(true);
            ui.set_picker_shown(model(data.picker_apps.clone()));
            if let Some(first) = data.picker_apps.first() {
                ui.set_picker_aumid(first.aumid.clone());
                ui.set_picker_name(first.name.clone());
            }
            platform.render_component(&ui, dark, scale, scene.width, scene.height)
        }
        "editor-collection-tree" => {
            let ui = EditorWindow::new().map_err(|e| e.to_string())?;
            ui.global::<I18n>().set_en(en);
            ui.set_editing(true);
            ui.set_kind(0);
            ui.set_entry_name("VS Code".into());
            ui.set_entry_icon(data.editor_program_icon.clone());
            ui.set_collection_id(data.active_category);
            ui.set_collection_name(
                if en {
                    "Common / Daily Apps"
                } else {
                    "常用 / 日常应用"
                }
                .into(),
            );
            ui.set_collection_open(true);
            ui.set_collection_nodes(model(data.batch_nodes.clone()));
            ui.set_collection_cursor(1);
            platform.render_component(&ui, dark, scale, scene.width, scene.height)
        }
        "settings-general" => {
            let ui = SettingsWindow::new().map_err(|e| e.to_string())?;
            configure_settings(&ui, data, dark, en);
            ui.set_page(0);
            ui.set_hover_switch(true);
            ui.set_hover_delay(350);
            ui.set_type_to_search(true);
            ui.set_hide_after_launch(false);
            ui.set_double_click(false);
            ui.invoke_saved();
            platform.render_component(&ui, dark, scale, scene.width, scene.height)
        }
        "settings-summon" => {
            let ui = SettingsWindow::new().map_err(|e| e.to_string())?;
            configure_settings(&ui, data, dark, en);
            ui.set_page(1);
            ui.set_hotkey_text(raptim::hotkey::DEFAULT.into());
            ui.set_hotkey_enabled(true);
            ui.set_middle_click_summon(false);
            ui.set_middle_click_long_press(true);
            ui.set_middle_click_scope(0);
            ui.set_summon_position(1);
            ui.set_edge_hide(true);
            ui.set_keep_topmost(false);
            ui.set_hide_on_focus_loss(false);
            platform.render_component(&ui, dark, scale, scene.width, scene.height)
        }
        "settings-edge" => {
            let ui = SettingsWindow::new().map_err(|e| e.to_string())?;
            configure_settings(&ui, data, dark, en);
            ui.set_page(1);
            ui.set_hotkey_enabled(false);
            ui.set_edge_hide(true);
            ui.set_edge_strip_visible(true);
            ui.set_edge_strip_width(3);
            ui.set_edge_hover_reveal(false);
            ui.set_edge_reveal_delay(120);
            ui.set_edge_collapse_delay(250);
            ui.set_keep_topmost(false);
            ui.set_hide_on_focus_loss(false);
            platform.render_component(&ui, dark, scale, scene.width, scene.height)
        }
        "settings-protection" => {
            let ui = SettingsWindow::new().map_err(|e| e.to_string())?;
            configure_settings(&ui, data, dark, en);
            ui.set_page(2);
            ui.set_fullscreen_protection(true);
            ui.set_protection_bypass(false);
            ui.set_protection_log(false);
            platform.render_component(&ui, dark, scale, scene.width, scene.height)
        }
        "settings-about" => {
            let ui = SettingsWindow::new().map_err(|e| e.to_string())?;
            configure_settings(&ui, data, dark, en);
            ui.set_page(3);
            ui.set_relative_paths(true);
            ui.set_has_error_log(true);
            ui.set_restore_confirm(false);
            ui.set_legal_open(false);
            platform.render_component(&ui, dark, scale, scene.width, scene.height)
        }
        "settings-notices" => {
            let ui = SettingsWindow::new().map_err(|e| e.to_string())?;
            configure_settings(&ui, data, dark, en);
            ui.set_page(3);
            ui.set_legal_open(true);
            ui.set_legal_tab(1);
            platform.render_component(&ui, dark, scale, scene.width, scene.height)
        }
        other => Err(format!("未知预览场景：{other}")),
    }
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
}
