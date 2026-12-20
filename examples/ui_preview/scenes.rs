use crate::compose::RgbBuffer;
use crate::demo::{PreviewData, PreviewItem};
use raptim::{
    model::SystemAction,
    raptim_cpui::{
        cpui::{Bitmap, IconName, Sizing, Ui},
        icons::IconStore,
        offscreen,
        theme::FluentPalette,
        ui_helpers::{
            callout_box, centered_modal_card, confirm_footer, editor_card, field_row, hairline_h,
            hairline_v, icon_button, modal_header, overlay_card, section_card, setting_row,
            text_styled, text_truncate,
        },
    },
};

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

fn fallback_icon(kind: i32) -> IconName {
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

fn draw_item_icon(ui: &mut Ui<'_>, icon: &Option<Bitmap>, kind: i32, size: f32, p: &FluentPalette) {
    if let Some(bmp) = icon {
        ui.image(bmp).size(size, size);
    } else {
        ui.icon(fallback_icon(kind))
            .size(size * 0.72)
            .text_color(p.accent);
    }
}

fn draw_titlebar(ui: &mut Ui<'_>, p: &FluentPalette, en: bool, pinned: bool) {
    let t = |zh, en_s| if en { en_s } else { zh };
    ui.row()
        .w_fill()
        .h(36)
        .px(10)
        .gap(6)
        .bg(p.canvas)
        .items_center()
        .children(|ui| {
            ui.icon(IconName::Rocket).size(15).text_color(p.accent);
            text_styled(ui, "Raptim", 13.0, true, p.foreground);
            ui.row().w(Sizing::FILL);
            let _ = icon_button(ui, IconName::Search, t("搜索", "Search"), true, true, false);
            let _ = icon_button(
                ui,
                IconName::Plus,
                t("添加项目", "Add item"),
                true,
                true,
                false,
            );
            let _ = icon_button(
                ui,
                IconName::Pin,
                t("置顶窗口", "Pin window"),
                true,
                !pinned,
                false,
            );
            let _ = icon_button(ui, IconName::More, t("更多", "More"), true, true, false);
            let _ = icon_button(ui, IconName::Close, t("关闭", "Close"), true, true, false);
        });
    hairline_h(ui, p, p.subtle_stroke);
}

fn draw_group_bar(ui: &mut Ui<'_>, p: &FluentPalette, data: &PreviewData) {
    ui.row()
        .w_fill()
        .h(32)
        .px(8)
        .gap(4)
        .bg(p.navigation)
        .items_center()
        .children(|ui| {
            for g in &data.groups {
                let active = g.id == data.active_group;
                let bg = if active { p.elevated } else { p.navigation };
                let color = if active { p.accent } else { p.foreground };
                let mut tab = ui.row().h(24).px(10).bg(bg).rounded(p.radius_sm).center();
                if active {
                    tab = tab.border(p.hairline, p.subtle_stroke);
                }
                tab.children(|ui| {
                    text_styled(ui, &g.name, 12.0, active, color);
                });
            }
            ui.row().w(Sizing::FILL);
            let _ = icon_button(ui, IconName::Plus, "+", true, true, false);
        });
    hairline_h(ui, p, p.subtle_stroke);
}

fn draw_category_rail(
    ui: &mut Ui<'_>,
    p: &FluentPalette,
    categories: &[crate::demo::NavItem],
    active_cat: i32,
) {
    ui.column()
        .w(88)
        .h_fill()
        .p(6)
        .gap(3)
        .bg(p.navigation)
        .children(|ui| {
            for c in categories {
                let active = c.id == active_cat;
                let bg = if active { p.selection } else { p.navigation };
                let color = if active { p.accent } else { p.foreground };
                ui.row()
                    .w_fill()
                    .h(28)
                    .px(7)
                    .gap(4)
                    .bg(bg)
                    .rounded(p.radius_sm)
                    .items_center()
                    .children(|ui| {
                        if c.linked {
                            ui.icon(IconName::Folder).size(12).text_color(color);
                        }
                        text_truncate(ui, &c.name, 12.0, active, color);
                    });
            }
        });
    hairline_v(ui, p, p.subtle_stroke);
}

fn draw_grid_items(
    ui: &mut Ui<'_>,
    p: &FluentPalette,
    items: &[PreviewItem],
    cols: usize,
    show_labels: bool,
    selected_id: i32,
    batch_mode: bool,
) {
    ui.column().fill().p(8).gap(6).bg(p.canvas).children(|ui| {
        for chunk in items.chunks(cols.max(1)) {
            ui.row().w_fill().gap(6).children(|ui| {
                for item in chunk {
                    let is_selected = item.id == selected_id || (batch_mode && item.checked);
                    let bg = if is_selected { p.selection } else { p.surface };
                    let border = if is_selected {
                        p.accent
                    } else {
                        p.subtle_stroke
                    };
                    let tile_h = if show_labels { 76.0 } else { 48.0 };
                    ui.column()
                        .w(Sizing::FILL)
                        .h(tile_h)
                        .p(6)
                        .gap(4)
                        .bg(bg)
                        .border(p.hairline, border)
                        .rounded(p.radius_md)
                        .center()
                        .children(|ui| {
                            if batch_mode {
                                ui.row()
                                    .w_fill()
                                    .justify_between()
                                    .items_center()
                                    .children(|ui| {
                                        let mut ck = item.checked;
                                        let _ = ui.checkbox(&mut ck, "");
                                        draw_item_icon(ui, &item.icon, item.kind, 28.0, p);
                                        ui.row().w(8);
                                    });
                            } else {
                                draw_item_icon(ui, &item.icon, item.kind, 32.0, p);
                            }
                            if show_labels {
                                text_truncate(ui, &item.name, 11.5, false, p.foreground);
                            }
                        });
                }
                for _ in chunk.len()..cols {
                    ui.column().w(Sizing::FILL);
                }
            });
        }
    });
}

fn draw_list_items(
    ui: &mut Ui<'_>,
    p: &FluentPalette,
    items: &[PreviewItem],
    compact: bool,
    selected_id: i32,
) {
    ui.column()
        .fill()
        .p(8)
        .gap(if compact { 3.0 } else { 5.0 })
        .bg(p.canvas)
        .children(|ui| {
            for item in items.iter().take(if compact { 12 } else { 8 }) {
                let selected = item.id == selected_id;
                let bg = if selected { p.selection } else { p.surface };
                let border = if selected { p.accent } else { p.subtle_stroke };
                ui.row()
                    .w_fill()
                    .h(if compact { 30.0 } else { 46.0 })
                    .px(8)
                    .gap(8)
                    .bg(bg)
                    .border(p.hairline, border)
                    .rounded(p.radius_md)
                    .items_center()
                    .children(|ui| {
                        draw_item_icon(
                            ui,
                            &item.icon,
                            item.kind,
                            if compact { 18.0 } else { 26.0 },
                            p,
                        );
                        ui.column().w(Sizing::FILL).gap(1).children(|ui| {
                            text_truncate(ui, &item.name, 12.5, selected, p.foreground);
                            if !compact {
                                text_truncate(ui, &item.detail, 11.0, false, p.muted);
                            }
                        });
                    });
            }
        });
}

struct MainShellOpts<'a> {
    en: bool,
    pinned: bool,
    hide_rail: bool,
    categories_override: Option<(&'a [crate::demo::NavItem], i32)>,
}

fn draw_main_shell(
    ui: &mut Ui<'_>,
    p: &FluentPalette,
    data: &PreviewData,
    opts: MainShellOpts<'_>,
    body: &mut dyn FnMut(&mut Ui<'_>),
) {
    ui.column().fill().bg(p.canvas).children(|ui| {
        draw_titlebar(ui, p, opts.en, opts.pinned);
        draw_group_bar(ui, p, data);
        ui.row().fill().children(|ui| {
            if !opts.hide_rail {
                let (cats, active) = opts
                    .categories_override
                    .unwrap_or((&data.categories, data.active_category));
                draw_category_rail(ui, p, cats, active);
            }
            ui.column().fill().children(|ui| body(ui));
        });
    });
}

fn draw_main_scene(scene_id: &str, data: &PreviewData, dark: bool, en: bool, ui: &mut Ui<'_>) {
    let p = FluentPalette::for_mode(dark, 1.0);
    let t = |zh, en_s| if en { en_s } else { zh };

    match scene_id {
        "main-grid" => {
            let first_id = data.grid_items.first().map_or(0, |i| i.id);
            draw_main_shell(
                ui,
                &p,
                data,
                MainShellOpts {
                    en,
                    pinned: false,
                    hide_rail: false,
                    categories_override: None,
                },
                &mut |ui| {
                    draw_grid_items(ui, &p, &data.grid_items, 3, true, first_id, false);
                },
            );
        }
        "main-icon-only" => {
            let first_id = data.grid_items.first().map_or(0, |i| i.id);
            draw_main_shell(
                ui,
                &p,
                data,
                MainShellOpts {
                    en,
                    pinned: false,
                    hide_rail: false,
                    categories_override: None,
                },
                &mut |ui| {
                    draw_grid_items(ui, &p, &data.grid_items, 5, false, first_id, false);
                },
            );
        }
        "main-waterfall" => {
            let titles = if en {
                ["Daily apps", "More tools", "Documents", "Empty"]
            } else {
                ["日常应用", "其他工具", "常用文档", "待整理"]
            };
            draw_main_shell(
                ui,
                &p,
                data,
                MainShellOpts {
                    en,
                    pinned: false,
                    hide_rail: true,
                    categories_override: None,
                },
                &mut |ui| {
                    ui.column().fill().p(8).gap(8).bg(p.canvas).children(|ui| {
                        // Expanded section 1
                        ui.row().w_fill().gap(4).items_center().children(|ui| {
                            ui.icon(IconName::ChevronDown).size(12).text_color(p.muted);
                            text_styled(ui, titles[0], 12.0, true, p.foreground);
                        });
                        ui.row().w_fill().gap(6).children(|ui| {
                            for item in data.grid_items.iter().take(4) {
                                ui.column()
                                    .w(Sizing::FILL)
                                    .h(72)
                                    .p(5)
                                    .gap(4)
                                    .bg(p.surface)
                                    .border(p.hairline, p.subtle_stroke)
                                    .rounded(p.radius_md)
                                    .center()
                                    .children(|ui| {
                                        draw_item_icon(ui, &item.icon, item.kind, 30.0, &p);
                                        text_truncate(ui, &item.name, 11.0, false, p.foreground);
                                    });
                            }
                        });
                        // Collapsed section 2
                        ui.row()
                            .w_fill()
                            .h(26)
                            .px(6)
                            .gap(4)
                            .bg(p.navigation)
                            .rounded(p.radius_sm)
                            .items_center()
                            .children(|ui| {
                                ui.icon(IconName::ChevronRight).size(12).text_color(p.muted);
                                text_styled(ui, titles[1], 12.0, true, p.muted);
                                ui.row().w(Sizing::FILL);
                                text_styled(ui, "3", 11.0, false, p.muted);
                            });
                        // Expanded section 3
                        ui.row().w_fill().gap(4).items_center().children(|ui| {
                            ui.icon(IconName::ChevronDown).size(12).text_color(p.muted);
                            text_styled(ui, titles[2], 12.0, true, p.foreground);
                        });
                        ui.row().w_fill().gap(6).children(|ui| {
                            for item in data.grid_items.iter().skip(4).take(4) {
                                ui.column()
                                    .w(Sizing::FILL)
                                    .h(72)
                                    .p(5)
                                    .gap(4)
                                    .bg(p.surface)
                                    .border(p.hairline, p.subtle_stroke)
                                    .rounded(p.radius_md)
                                    .center()
                                    .children(|ui| {
                                        draw_item_icon(ui, &item.icon, item.kind, 30.0, &p);
                                        text_truncate(ui, &item.name, 11.0, false, p.foreground);
                                    });
                            }
                        });
                        // Empty section 4
                        ui.row().w_fill().gap(4).items_center().children(|ui| {
                            ui.icon(IconName::ChevronDown).size(12).text_color(p.muted);
                            text_styled(ui, titles[3], 12.0, true, p.muted);
                        });
                        callout_box(
                            ui,
                            &p,
                            t(
                                "空分类 — 拖入文件或点击添加",
                                "Empty section — drop files or click Add",
                            ),
                            11.5,
                            false,
                            p.muted,
                            true,
                        );
                    });
                },
            );
        }
        "main-linked-folder" => {
            let linked_path = r"D:\Workspace\Tools";
            let mut categories = data.categories.clone();
            if let Some(second) = categories.get_mut(1) {
                second.name = t("工具目录", "Tools Dir").into();
                second.linked = true;
                second.linked_path = linked_path.into();
            }
            let active_linked = categories.get(1).map_or(data.active_category, |c| c.id);
            let pick = |idx: usize| data.grid_items.get(idx).and_then(|i| i.icon.clone());
            let mirrored = vec![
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
            ];
            draw_main_shell(
                ui,
                &p,
                data,
                MainShellOpts {
                    en,
                    pinned: false,
                    hide_rail: false,
                    categories_override: Some((&categories, active_linked)),
                },
                &mut |ui| {
                    ui.row()
                        .w_fill()
                        .px(10)
                        .py(6)
                        .gap(6)
                        .bg(p.navigation)
                        .items_center()
                        .children(|ui| {
                            ui.icon(IconName::Folder).size(13).text_color(p.accent);
                            text_truncate(ui, linked_path, 11.5, false, p.muted);
                            ui.badge(t("只读镜像", "Read-only"));
                        });
                    hairline_h(ui, &p, p.subtle_stroke);
                    draw_grid_items(ui, &p, &mirrored, 3, true, 0, false);
                },
            );
        }
        "main-list" | "main-list-compact" => {
            let compact = scene_id == "main-list-compact";
            let first_id = data.list_items.first().map_or(0, |i| i.id);
            draw_main_shell(
                ui,
                &p,
                data,
                MainShellOpts {
                    en,
                    pinned: true,
                    hide_rail: false,
                    categories_override: None,
                },
                &mut |ui| {
                    draw_list_items(ui, &p, &data.list_items, compact, first_id);
                },
            );
        }
        "main-search" => {
            ui.stack().fill().children(|ui| {
                draw_main_shell(
                    ui,
                    &p,
                    data,
                    MainShellOpts {
                        en,
                        pinned: false,
                        hide_rail: false,
                        categories_override: None,
                    },
                    &mut |ui| {
                        draw_grid_items(ui, &p, &data.grid_items, 3, true, 0, false);
                    },
                );
                overlay_card(ui, &p, None, &mut |ui| {
                    let mut q = data.search_query.clone();
                    ui.row().w_fill().gap(6).items_center().children(|ui| {
                        ui.icon(IconName::Search).size(14).text_color(p.accent);
                        let _ = ui.text_input(&mut q).w_fill();
                        let _ =
                            icon_button(ui, IconName::Close, t("关闭", "Close"), true, true, false);
                    });
                    let mut scope = 0usize;
                    ui.segmented(&mut scope).small().children(|g| {
                        g.item(0, t("全部", "All"));
                        g.item(1, t("当前分组", "Group"));
                        g.item(2, t("当前分类", "Category"));
                    });
                    hairline_h(ui, &p, p.subtle_stroke);
                    for (idx, item) in data.search_results.iter().enumerate() {
                        let sel = idx == 0;
                        ui.row()
                            .w_fill()
                            .h(44)
                            .px(8)
                            .gap(8)
                            .bg(if sel { p.selection } else { p.surface })
                            .border(p.hairline, if sel { p.accent } else { p.subtle_stroke })
                            .rounded(p.radius_md)
                            .items_center()
                            .children(|ui| {
                                draw_item_icon(ui, &item.icon, item.kind, 24.0, &p);
                                ui.column().w(Sizing::FILL).gap(1).children(|ui| {
                                    text_truncate(ui, &item.name, 13.0, sel, p.foreground);
                                    text_truncate(ui, &item.detail, 11.0, false, p.muted);
                                });
                            });
                    }
                });
            });
        }
        "main-batch" => {
            let checked_count = data.grid_items.iter().filter(|i| i.checked).count() + 2;
            ui.column().fill().bg(p.canvas).children(|ui| {
                draw_titlebar(ui, &p, en, false);
                draw_group_bar(ui, &p, data);
                ui.row().fill().children(|ui| {
                    draw_category_rail(ui, &p, &data.categories, data.active_category);
                    draw_grid_items(ui, &p, &data.grid_items, 3, true, 0, true);
                });
                hairline_h(ui, &p, p.elevated_stroke);
                ui.row()
                    .w_fill()
                    .h(44)
                    .px(10)
                    .gap(6)
                    .bg(p.elevated)
                    .items_center()
                    .children(|ui| {
                        let count_label = if en {
                            format!("{checked_count} selected (2 hidden)")
                        } else {
                            format!("已选 {checked_count} 项（含 2 项跨分类）")
                        };
                        text_truncate(ui, &count_label, 12.0, true, p.foreground);
                        let _ = ui.button(t("移动", "Move")).outline().small();
                        let _ = ui.button(t("复制", "Copy")).outline().small();
                        let _ = ui.button(t("删除", "Delete")).danger().small();
                    });
            });
        }
        "main-batch-target" => {
            ui.stack().fill().children(|ui| {
                draw_main_shell(
                    ui,
                    &p,
                    data,
                    MainShellOpts {
                        en,
                        pinned: false,
                        hide_rail: false,
                        categories_override: None,
                    },
                    &mut |ui| {
                        draw_grid_items(ui, &p, &data.grid_items, 3, true, 0, true);
                    },
                );
                centered_modal_card(ui, &p, 320.0, &mut |ui| {
                    let _ = modal_header(ui, &p, t("选择目标分类", "Choose destination"));
                    callout_box(
                        ui,
                        &p,
                        t(
                            "目标位置：常用 / 日常应用",
                            "Destination: Common / Daily Apps",
                        ),
                        12.0,
                        false,
                        p.accent,
                        true,
                    );
                    for (idx, node) in data.batch_nodes.iter().take(6).enumerate() {
                        let is_child = node.parent != 0;
                        let sel = idx == 1;
                        ui.row()
                            .w_fill()
                            .h(26)
                            .px(if is_child { 22.0 } else { 8.0 })
                            .gap(6)
                            .bg(if sel { p.selection } else { p.elevated })
                            .rounded(p.radius_sm)
                            .items_center()
                            .children(|ui| {
                                if !is_child {
                                    ui.icon(if node.expanded {
                                        IconName::ChevronDown
                                    } else {
                                        IconName::ChevronRight
                                    })
                                    .size(12)
                                    .text_color(p.muted);
                                }
                                text_truncate(ui, &node.name, 12.5, sel, p.foreground);
                            });
                    }
                    let _ = confirm_footer(
                        ui,
                        t("取消", "Cancel"),
                        t("移动到此处", "Move here"),
                        true,
                        false,
                        true,
                    );
                });
            });
        }
        "main-discover" => {
            ui.stack().fill().children(|ui| {
                draw_main_shell(
                    ui,
                    &p,
                    data,
                    MainShellOpts {
                        en,
                        pinned: false,
                        hide_rail: false,
                        categories_override: None,
                    },
                    &mut |ui| {
                        draw_grid_items(ui, &p, &data.grid_items, 3, true, 0, false);
                    },
                );
                overlay_card(ui, &p, None, &mut |ui| {
                    let _ = modal_header(ui, &p, t("扫描导入软件", "Scan & Import Apps"));
                    let mut filter = String::new();
                    let _ = ui
                        .text_input(&mut filter)
                        .placeholder(t("筛选应用名称或路径…", "Filter app name or path..."))
                        .w_fill();
                    for item in data.discover_items.iter().take(6) {
                        let mut ck = item.checked;
                        ui.row()
                            .w_fill()
                            .py(4)
                            .px(6)
                            .gap(8)
                            .bg(p.surface)
                            .rounded(p.radius_sm)
                            .items_center()
                            .children(|ui| {
                                let _ = ui.checkbox(&mut ck, "");
                                ui.column().w(Sizing::FILL).gap(1).children(|ui| {
                                    text_truncate(ui, &item.name, 12.5, true, p.foreground);
                                    text_truncate(ui, &item.detail, 11.0, false, p.muted);
                                });
                            });
                    }
                    let _ = confirm_footer(
                        ui,
                        t("取消", "Cancel"),
                        t("导入所选 (3)", "Import selected (3)"),
                        true,
                        false,
                        true,
                    );
                });
            });
        }
        "main-broken" => {
            ui.stack().fill().children(|ui| {
                draw_main_shell(
                    ui,
                    &p,
                    data,
                    MainShellOpts {
                        en,
                        pinned: false,
                        hide_rail: false,
                        categories_override: None,
                    },
                    &mut |ui| {
                        draw_grid_items(ui, &p, &data.grid_items, 3, true, 0, false);
                    },
                );
                overlay_card(ui, &p, None, &mut |ui| {
                    let _ = modal_header(ui, &p, t("失效项目检查", "Broken Item Check"));
                    for item in &data.broken_items {
                        ui.column()
                            .w_fill()
                            .p(8)
                            .gap(4)
                            .bg(p.surface)
                            .border(p.hairline, p.subtle_stroke)
                            .rounded(p.radius_md)
                            .children(|ui| {
                                text_truncate(ui, &item.name, 13.0, true, p.foreground);
                                text_truncate(ui, &item.target, 11.0, false, p.muted);
                                text_truncate(ui, &item.reason, 11.5, false, p.danger);
                                ui.row().w_fill().gap(6).justify_end().children(|ui| {
                                    if item.relocatable {
                                        let _ =
                                            ui.button(t("重定位", "Relocate")).outline().small();
                                    }
                                    let _ = ui.button(t("编辑", "Edit")).outline().small();
                                    let _ = ui.button(t("移除", "Remove")).danger().small();
                                });
                            });
                    }
                });
            });
        }
        "main-convert" => {
            ui.stack().fill().children(|ui| {
                draw_main_shell(
                    ui,
                    &p,
                    data,
                    MainShellOpts {
                        en,
                        pinned: false,
                        hide_rail: false,
                        categories_override: None,
                    },
                    &mut |ui| {
                        draw_grid_items(ui, &p, &data.grid_items, 3, true, 0, false);
                    },
                );
                overlay_card(ui, &p, None, &mut |ui| {
                    let _ = modal_header(ui, &p, t("批量路径转换", "Batch Path Conversion"));
                    let mut mode = 0usize;
                    ui.segmented(&mut mode).small().children(|g| {
                        g.item(0, t("转为相对路径", "To Relative"));
                        g.item(1, t("转为绝对路径", "To Absolute"));
                    });
                    for node in data.conversion_scopes.iter().take(6) {
                        let mut ck = node.state > 0;
                        ui.row()
                            .w_fill()
                            .px(if node.depth > 0 { 18.0 } else { 4.0 })
                            .py(2)
                            .children(|ui| {
                                let _ = ui.checkbox(&mut ck, &node.label);
                            });
                    }
                    callout_box(
                        ui,
                        &p,
                        t(
                            "可转换 14 项路径（跳过 2 项跨驱动器，3 项不适用）",
                            "14 convertible paths (2 cross-drive skipped, 3 N/A)",
                        ),
                        11.5,
                        false,
                        p.foreground,
                        true,
                    );
                    let _ = confirm_footer(
                        ui,
                        t("取消", "Cancel"),
                        t("执行转换", "Apply conversion"),
                        true,
                        false,
                        true,
                    );
                });
            });
        }
        "main-empty" => {
            draw_main_shell(
                ui,
                &p,
                data,
                MainShellOpts {
                    en,
                    pinned: false,
                    hide_rail: false,
                    categories_override: None,
                },
                &mut |ui| {
                    ui.column()
                        .fill()
                        .p(20)
                        .gap(10)
                        .center()
                        .bg(p.canvas)
                        .children(|ui| {
                            ui.icon(IconName::Folder).size(32).text_color(p.muted);
                            text_styled(
                                ui,
                                t("此分类暂无项目", "No items in this category"),
                                14.0,
                                true,
                                p.foreground,
                            );
                            text_styled(
                                ui,
                                t(
                                    "拖入文件、文件夹或网址，或从下方开始添加",
                                    "Drop files, folders, or URLs here, or add below",
                                ),
                                12.0,
                                false,
                                p.muted,
                            );
                            ui.row().gap(8).children(|ui| {
                                let _ = ui.button(t("添加项目", "Add item")).primary();
                                let _ = ui.button(t("扫描导入软件", "Scan apps")).outline();
                            });
                        });
                },
            );
        }
        "main-rename" => {
            ui.stack().fill().children(|ui| {
                draw_main_shell(
                    ui,
                    &p,
                    data,
                    MainShellOpts {
                        en,
                        pinned: false,
                        hide_rail: false,
                        categories_override: None,
                    },
                    &mut |ui| {
                        draw_grid_items(ui, &p, &data.grid_items, 3, true, 0, false);
                    },
                );
                centered_modal_card(ui, &p, 300.0, &mut |ui| {
                    let _ = modal_header(ui, &p, t("重命名分类", "Rename category"));
                    let mut name = t("日常应用", "Daily Apps").to_string();
                    let _ = ui.text_input(&mut name).w_fill();
                    let _ = confirm_footer(
                        ui,
                        t("取消", "Cancel"),
                        t("确定", "Confirm"),
                        true,
                        false,
                        true,
                    );
                });
            });
        }
        "main-delete" => {
            ui.stack().fill().children(|ui| {
                draw_main_shell(
                    ui,
                    &p,
                    data,
                    MainShellOpts {
                        en,
                        pinned: false,
                        hide_rail: false,
                        categories_override: None,
                    },
                    &mut |ui| {
                        draw_grid_items(ui, &p, &data.grid_items, 3, true, 0, false);
                    },
                );
                centered_modal_card(ui, &p, 320.0, &mut |ui| {
                    let _ = modal_header(ui, &p, t("删除分类", "Delete category"));
                    callout_box(
                        ui,
                        &p,
                        t("常用 / 临时工具", "Common / Temp Tools"),
                        12.5,
                        true,
                        p.foreground,
                        true,
                    );
                    text_styled(
                        ui,
                        t(
                            "该分类下仍有项目，请选择迁移目标：",
                            "This category still contains items. Choose a migration target:",
                        ),
                        12.0,
                        false,
                        p.muted,
                    );
                    let mut idx = 0usize;
                    let options = if en {
                        [
                            (0, "Common / Daily Apps"),
                            (1, "Common / Dev Tools"),
                            (2, "Dev / Editors & IDEs"),
                        ]
                    } else {
                        [
                            (0, "常用 / 日常应用"),
                            (1, "常用 / 开发工具"),
                            (2, "开发 / 编辑器与 IDE"),
                        ]
                    };
                    let _ = ui.select(&mut idx, &options).w_fill();
                    let _ = confirm_footer(
                        ui,
                        t("取消", "Cancel"),
                        t("迁移并删除", "Migrate & Delete"),
                        true,
                        true,
                        true,
                    );
                });
            });
        }
        _ => {}
    }
}

fn draw_editor_scene(scene_id: &str, data: &PreviewData, dark: bool, en: bool, ui: &mut Ui<'_>) {
    let p = FluentPalette::for_mode(dark, 1.0);
    let t = |zh, en_s| if en { en_s } else { zh };
    let label_w = if en { 76.0 } else { 68.0 };

    let kind_labels = if en {
        [
            (0, "Program"),
            (1, "File"),
            (2, "Folder"),
            (3, "Web URL"),
            (4, "Shortcut"),
            (5, "Installed App"),
            (6, "System Action"),
            (7, "Keystroke"),
        ]
    } else {
        [
            (0, "本地程序"),
            (1, "本地文件"),
            (2, "本地文件夹"),
            (3, "网页地址"),
            (4, "快捷方式"),
            (5, "已安装应用"),
            (6, "系统功能"),
            (7, "快捷键"),
        ]
    };

    let (title, mut kind, mut name, icon_bmp, cat_label) = match scene_id {
        "editor-url" => (
            t("添加项目", "Add item"),
            3usize,
            "GitHub".to_string(),
            data.editor_url_icon.clone(),
            t("常用 / 在线文档", "Common / Web Docs"),
        ),
        "editor-system-action" => {
            let store = IconStore::new(|| {});
            let bmp = store.get_system_action_bitmap(SystemAction::Calculator, 48);
            (
                t("编辑项目", "Edit item"),
                6usize,
                SystemAction::Calculator.label().to_string(),
                Some(bmp),
                t("常用 / 工具", "Common / Tools"),
            )
        }
        "editor-keystroke" => (
            t("编辑项目", "Edit item"),
            7usize,
            t("显示桌面", "Show desktop").to_string(),
            None,
            t("常用 / 工具", "Common / Tools"),
        ),
        "editor-keystroke-add" => (
            t("添加项目", "Add item"),
            7usize,
            String::new(),
            None,
            t("常用 / 工具", "Common / Tools"),
        ),
        "editor-app-picker" => (
            t("添加项目", "Add item"),
            5usize,
            t("Windows 终端", "Windows Terminal").to_string(),
            None,
            t("常用 / 日常应用", "Common / Daily Apps"),
        ),
        _ => (
            t("编辑项目", "Edit item"),
            0usize,
            "VS Code".to_string(),
            data.editor_program_icon.clone(),
            t("常用 / 日常应用", "Common / Daily Apps"),
        ),
    };

    ui.stack().fill().children(|ui| {
        ui.column().fill().bg(p.canvas).children(|ui| {
            ui.row()
                .w_fill()
                .h(38)
                .px(14)
                .items_center()
                .justify_between()
                .children(|ui| {
                    text_styled(ui, title, 14.0, true, p.foreground);
                    let _ = icon_button(ui, IconName::Close, t("关闭", "Close"), true, true, false);
                });
            hairline_h(ui, &p, p.subtle_stroke);

            ui.column().fill().p(12).gap(8).children(|ui| {
                editor_card(ui, &p, t("基本信息", "Basics"), &mut |ui| {
                    field_row(ui, &p, label_w, t("名称", "Name"), &mut |ui| {
                        let _ = ui
                            .text_input(&mut name)
                            .placeholder(t("项目名称", "Item name"))
                            .w_fill();
                    });
                    field_row(ui, &p, label_w, t("图标", "Icon"), &mut |ui| {
                        ui.row().w_fill().gap(6).items_center().children(|ui| {
                            ui.column()
                                .size(34, 34)
                                .bg(p.elevated)
                                .border(p.hairline, p.subtle_stroke)
                                .rounded(p.radius_sm)
                                .center()
                                .children(|ui| {
                                    draw_item_icon(ui, &icon_bmp, kind as i32, 24.0, &p);
                                });
                            let _ = ui.button(t("选择文件", "File")).outline().small();
                            let _ = ui.button(t("图标库", "Library")).outline().small();
                            let _ = ui.button(t("默认", "Default")).outline().small();
                        });
                    });
                    field_row(ui, &p, label_w, t("类型", "Type"), &mut |ui| {
                        let _ = ui.select(&mut kind, &kind_labels).w_fill();
                    });
                    field_row(ui, &p, label_w, t("所属分类", "Category"), &mut |ui| {
                        callout_box(ui, &p, cat_label, 12.0, false, p.foreground, true);
                    });
                });

                editor_card(
                    ui,
                    &p,
                    t("目标与参数", "Target & Launch"),
                    &mut |ui| match kind {
                        3 => {
                            let mut url = "https://github.com".to_string();
                            field_row(ui, &p, label_w, t("网址", "URL"), &mut |ui| {
                                let _ = ui.text_input(&mut url).w_fill();
                            });
                            let mut aliases = t("gh, git, 代码托管", "gh, git, repos").to_string();
                            field_row(ui, &p, label_w, t("别名", "Aliases"), &mut |ui| {
                                let _ = ui.text_input(&mut aliases).w_fill();
                            });
                        }
                        6 => {
                            let mut act_idx = 0usize;
                            let labels = [(0, SystemAction::Calculator.dropdown_label())];
                            field_row(ui, &p, label_w, t("系统功能", "Action"), &mut |ui| {
                                let _ = ui.select(&mut act_idx, &labels).w_fill();
                            });
                        }
                        7 => {
                            let is_set = scene_id == "editor-keystroke";
                            field_row(ui, &p, label_w, t("修饰键", "Modifiers"), &mut |ui| {
                                ui.row().gap(4).children(|ui| {
                                    let _ = ui.button("Ctrl").outline().small();
                                    let _ = ui.button("Alt").outline().small();
                                    let _ = ui.button("Shift").outline().small();
                                    let win = ui.button("Win").small();
                                    let _ = if is_set { win.primary() } else { win.outline() };
                                });
                            });
                            let mut key = if is_set {
                                "D".to_string()
                            } else {
                                String::new()
                            };
                            field_row(ui, &p, label_w, t("主键", "Key"), &mut |ui| {
                                let _ = ui
                                    .text_input(&mut key)
                                    .placeholder(t("例如 D / F5 / Space", "e.g. D / F5 / Space"))
                                    .w_fill();
                            });
                        }
                        _ => {
                            let mut target =
                                r"C:\Program Files\Microsoft VS Code\Code.exe".to_string();
                            let mut args = "--reuse-window".to_string();
                            let mut cwd = r"D:\Workspace\Projects".to_string();
                            let mut elevated = false;
                            field_row(ui, &p, label_w, t("目标路径", "Path"), &mut |ui| {
                                let _ = ui.text_input(&mut target).w_fill();
                            });
                            field_row(ui, &p, label_w, t("启动参数", "Args"), &mut |ui| {
                                let _ = ui.text_input(&mut args).w_fill();
                            });
                            field_row(ui, &p, label_w, t("工作目录", "Work dir"), &mut |ui| {
                                let _ = ui.text_input(&mut cwd).w_fill();
                            });
                            field_row(
                                ui,
                                &p,
                                label_w,
                                t("管理员运行", "Elevated"),
                                &mut |ui| {
                                    let _ = ui.switch(&mut elevated, "");
                                },
                            );
                        }
                    },
                );
            });

            hairline_h(ui, &p, p.subtle_stroke);
            ui.row().w_fill().px(14).py(10).children(|ui| {
                let _ = confirm_footer(
                    ui,
                    t("取消", "Cancel"),
                    t("保存", "Save"),
                    true,
                    false,
                    false,
                );
            });
        });

        // Editor overlays
        match scene_id {
            "editor-icon-picker" => {
                overlay_card(ui, &p, None, &mut |ui| {
                    let _ = modal_header(
                        ui,
                        &p,
                        t("从 EXE / DLL 选择图标", "Pick icon from EXE / DLL"),
                    );
                    callout_box(
                        ui,
                        &p,
                        r"C:\Windows\System32\shell32.dll",
                        11.5,
                        false,
                        p.muted,
                        true,
                    );
                    ui.row().w_fill().gap(4).children(|ui| {
                        let _ = ui.button(t("当前目标", "Target")).outline().small();
                        let _ = ui.button("shell32.dll").primary().small();
                        let _ = ui.button("imageres.dll").outline().small();
                    });
                    for row_items in data.grid_items.chunks(4).take(3) {
                        ui.row().w_fill().gap(6).children(|ui| {
                            for (idx, item) in row_items.iter().enumerate() {
                                let sel = item.id == 2 && idx == 1;
                                ui.column()
                                    .w(Sizing::FILL)
                                    .h(52)
                                    .bg(if sel { p.selection } else { p.surface })
                                    .border(
                                        p.hairline,
                                        if sel { p.accent } else { p.subtle_stroke },
                                    )
                                    .rounded(p.radius_md)
                                    .center()
                                    .children(|ui| {
                                        draw_item_icon(ui, &item.icon, item.kind, 32.0, &p);
                                    });
                            }
                        });
                    }
                    let _ = confirm_footer(
                        ui,
                        t("取消", "Cancel"),
                        t("使用所选图标", "Use icon"),
                        true,
                        false,
                        true,
                    );
                });
            }
            "editor-app-picker" => {
                overlay_card(ui, &p, None, &mut |ui| {
                    let _ = modal_header(ui, &p, t("选择已安装应用", "Choose installed app"));
                    let mut q = String::new();
                    let _ = ui
                        .text_input(&mut q)
                        .placeholder(t("搜索应用名称或 AUMID…", "Search app name or AUMID..."))
                        .w_fill();
                    for (idx, app_opt) in data.picker_apps.iter().take(5).enumerate() {
                        let sel = idx == 0;
                        ui.column()
                            .w_fill()
                            .p(6)
                            .gap(1)
                            .bg(if sel { p.selection } else { p.surface })
                            .border(p.hairline, if sel { p.accent } else { p.subtle_stroke })
                            .rounded(p.radius_sm)
                            .children(|ui| {
                                text_truncate(ui, &app_opt.name, 12.5, sel, p.foreground);
                                text_truncate(ui, &app_opt.aumid, 10.5, false, p.muted);
                            });
                    }
                    let _ = confirm_footer(
                        ui,
                        t("取消", "Cancel"),
                        t("确定", "Select"),
                        true,
                        false,
                        true,
                    );
                });
            }
            "editor-collection-tree" => {
                centered_modal_card(ui, &p, 320.0, &mut |ui| {
                    let _ = modal_header(ui, &p, t("选择所属分类", "Choose category"));
                    for (idx, node) in data.batch_nodes.iter().take(6).enumerate() {
                        let is_child = node.parent != 0;
                        let sel = idx == 1;
                        ui.row()
                            .w_fill()
                            .h(26)
                            .px(if is_child { 22.0 } else { 8.0 })
                            .gap(6)
                            .bg(if sel { p.selection } else { p.elevated })
                            .rounded(p.radius_sm)
                            .items_center()
                            .children(|ui| {
                                if !is_child {
                                    ui.icon(if node.expanded {
                                        IconName::ChevronDown
                                    } else {
                                        IconName::ChevronRight
                                    })
                                    .size(12)
                                    .text_color(p.muted);
                                }
                                text_truncate(ui, &node.name, 12.5, sel, p.foreground);
                            });
                    }
                    let _ = confirm_footer(
                        ui,
                        t("取消", "Cancel"),
                        t("确定", "Confirm"),
                        true,
                        false,
                        true,
                    );
                });
            }
            _ => {}
        }
    });
}

fn draw_settings_scene(scene_id: &str, data: &PreviewData, dark: bool, en: bool, ui: &mut Ui<'_>) {
    let p = FluentPalette::for_mode(dark, 1.0);
    let t = |zh, en_s| if en { en_s } else { zh };

    let active_page = match scene_id {
        "settings-general" => 0usize,
        "settings-summon" | "settings-edge" => 1usize,
        "settings-protection" => 2usize,
        _ => 3usize,
    };

    ui.stack().fill().children(|ui| {
        ui.column().fill().bg(p.canvas).children(|ui| {
            // Header + tabs
            ui.row()
                .w_fill()
                .h(42)
                .px(14)
                .items_center()
                .justify_between()
                .children(|ui| {
                    text_styled(ui, t("设置", "Settings"), 15.0, true, p.foreground);
                    let mut tab = active_page;
                    ui.segmented(&mut tab).small().children(|g| {
                        g.item(0, t("常规", "General"));
                        g.item(1, t("呼出与窗口", "Summon"));
                        g.item(2, t("游戏勿扰", "Game DND"));
                        g.item(3, t("数据与关于", "Data & About"));
                    });
                });
            hairline_h(ui, &p, p.subtle_stroke);

            ui.column().fill().p(14).gap(12).children(|ui| match active_page {
                0 => {
                    section_card(ui, &p, t("外观与语言", "Appearance & Language"), None, 0.0, 0.0, &mut |ui| {
                        let mut theme_idx = if dark { 2usize } else { 1usize };
                        let themes = if en {
                            [(0, "Follow system"), (1, "Light"), (2, "Dark")]
                        } else {
                            [(0, "跟随系统"), (1, "浅色"), (2, "深色")]
                        };
                        setting_row(ui, &p, t("主题外观", "Theme"), None, true, &mut |ui| {
                            let _ = ui.select(&mut theme_idx, &themes).w(128);
                        });
                        let mut lang_idx = if en { 2usize } else { 1usize };
                        let langs = if en {
                            [(0, "Follow system"), (1, "简体中文"), (2, "English")]
                        } else {
                            [(0, "跟随系统"), (1, "简体中文"), (2, "English")]
                        };
                        setting_row(ui, &p, t("界面语言", "Language"), None, true, &mut |ui| {
                            let _ = ui.select(&mut lang_idx, &langs).w(128);
                        });
                        let mut scale_pct = 100u16;
                        setting_row(ui, &p, t("界面大小", "UI Scale"), None, true, &mut |ui| {
                            let _ = ui.slider(&mut scale_pct, 80..=150).step(5).w(88);
                            let _ = ui.button("100%").outline().small().w(48);
                        });
                        let mut show_labels = true;
                        setting_row(
                            ui,
                            &p,
                            t("显示图标名称（图标模式）", "Show icon labels (grid view)"),
                            None,
                            false,
                            &mut |ui| {
                                let _ = ui.switch(&mut show_labels, "");
                            },
                        );
                    });

                    section_card(ui, &p, t("启动与交互", "Launch & Interaction"), None, 0.0, 0.0, &mut |ui| {
                        let mut autostart = true;
                        setting_row(ui, &p, t("开机自动启动", "Start with Windows"), None, true, &mut |ui| {
                            let _ = ui.switch(&mut autostart, "");
                        });
                        let mut type_search = true;
                        setting_row(ui, &p, t("键入即搜索", "Type to search"), None, true, &mut |ui| {
                            let _ = ui.switch(&mut type_search, "");
                        });
                        let mut hover_switch = true;
                        setting_row(
                            ui,
                            &p,
                            t("悬停切换分组/分类", "Hover to switch group/category"),
                            Some(t("悬停 350 ms 后自动切换", "Switches automatically after 350 ms")),
                            false,
                            &mut |ui| {
                                let _ = ui.switch(&mut hover_switch, "");
                            },
                        );
                    });
                }
                1 => {
                    let edge_mode = scene_id == "settings-edge";
                    section_card(ui, &p, t("呼出方式", "Summon Triggers"), None, 0.0, 0.0, &mut |ui| {
                        let mut hk_on = !edge_mode;
                        setting_row(
                            ui,
                            &p,
                            t("全局快捷键", "Global hotkey"),
                            Some(raptim::hotkey::DEFAULT),
                            true,
                            &mut |ui| {
                                let _ = ui.button(raptim::hotkey::DEFAULT).outline().small();
                                let _ = ui.switch(&mut hk_on, "");
                            },
                        );
                        let mut mid = false;
                        setting_row(
                            ui,
                            &p,
                            t("鼠标中键呼出", "Middle-click summon"),
                            Some(t("仅桌面与任务栏生效", "Desktop & taskbar only")),
                            false,
                            &mut |ui| {
                                let _ = ui.switch(&mut mid, "");
                            },
                        );
                    });
                    section_card(ui, &p, t("贴边收纳与窗口", "Edge Auto-Hide & Window"), None, 0.0, 0.0, &mut |ui| {
                        let mut edge_hide = true;
                        setting_row(ui, &p, t("贴边自动收纳", "Edge auto-hide"), None, true, &mut |ui| {
                            let _ = ui.switch(&mut edge_hide, "");
                        });
                        let mut strip = true;
                        setting_row(
                            ui,
                            &p,
                            t("显示露边指示条", "Show edge strip"),
                            Some(if edge_mode {
                                t("露边宽度 3 px · 呼出 120 ms · 收起 250 ms", "Strip 3 px · Reveal 120 ms · Collapse 250 ms")
                            } else {
                                t("鼠标贴边悬停即可展开", "Hover screen edge to reveal")
                            }),
                            true,
                            &mut |ui| {
                                let _ = ui.switch(&mut strip, "");
                            },
                        );
                        let mut hide_blur = false;
                        setting_row(ui, &p, t("失焦自动隐藏", "Hide on focus loss"), None, false, &mut |ui| {
                            let _ = ui.switch(&mut hide_blur, "");
                        });
                    });
                }
                2 => {
                    section_card(ui, &p, t("全屏与游戏勿扰", "Fullscreen & Game DND"), None, 0.0, 0.0, &mut |ui| {
                        let mut fs_prot = true;
                        setting_row(
                            ui,
                            &p,
                            t("全屏应用自动勿扰", "Fullscreen protection"),
                            Some(t("检测独占全屏与无边框全屏游戏", "Detects exclusive & borderless fullscreen games")),
                            true,
                            &mut |ui| {
                                let _ = ui.switch(&mut fs_prot, "");
                            },
                        );
                        let mut bypass = false;
                        setting_row(ui, &p, t("本次会话临时旁路", "Temporary session bypass"), None, true, &mut |ui| {
                            let _ = ui.switch(&mut bypass, "");
                        });
                        let mut log = false;
                        setting_row(ui, &p, t("记录脱敏判定日志", "Redacted decision log"), None, false, &mut |ui| {
                            let _ = ui.switch(&mut log, "");
                        });
                    });
                    section_card(
                        ui,
                        &p,
                        t("严格保护程序列表", "Strict-Protected Apps"),
                        Some("2 / 100"),
                        10.0,
                        6.0,
                        &mut |ui| {
                            for app_path in &data.protected_apps {
                                ui.row()
                                    .w_fill()
                                    .px(8)
                                    .py(5)
                                    .bg(p.surface)
                                    .rounded(p.radius_sm)
                                    .items_center()
                                    .justify_between()
                                    .children(|ui| {
                                        text_truncate(ui, app_path, 11.5, false, p.foreground);
                                        let _ = icon_button(
                                            ui,
                                            IconName::Close,
                                            t("移除", "Remove"),
                                            true,
                                            true,
                                            false,
                                        );
                                    });
                            }
                            ui.row().w_fill().justify_end().children(|ui| {
                                let _ = ui.button(t("添加程序", "Add program")).outline().small();
                            });
                        },
                    );
                }
                _ => {
                    section_card(ui, &p, t("数据与备份", "Data & Backup"), None, 0.0, 0.0, &mut |ui| {
                        setting_row(
                            ui,
                            &p,
                            t("数据目录", "Data directory"),
                            Some(&data.data_path),
                            true,
                            &mut |ui| {
                                let _ = ui.button(t("打开目录", "Open")).outline().small();
                            },
                        );
                        let mut rel = true;
                        setting_row(ui, &p, t("优先使用相对路径", "Prefer relative paths"), None, true, &mut |ui| {
                            let _ = ui.switch(&mut rel, "");
                        });
                        setting_row(ui, &p, t("SQLite 备份与恢复", "SQLite backup & restore"), None, false, &mut |ui| {
                            let _ = ui.button(t("备份", "Backup")).outline().small();
                            let _ = ui.button(t("恢复", "Restore")).outline().small();
                        });
                    });
                    let meta = format!(
                        "v{} · Rust {}",
                        env!("CARGO_PKG_VERSION"),
                        env!("RAPTIM_RUST_VERSION")
                    );
                    section_card(ui, &p, t("关于 Raptim", "About Raptim"), Some(&meta), 10.0, 8.0, &mut |ui| {
                        text_styled(
                            ui,
                            t(
                                "开源协议：GNU GPL-3.0-only · 本地离线优先 · 基于 Rust 与 CPUI 构建",
                                "License: GNU GPL-3.0-only · Offline-first · Built with Rust and CPUI",
                            ),
                            12.0,
                            false,
                            p.muted,
                        );
                        ui.row().gap(6).children(|ui| {
                            let _ = ui.button(t("检查更新", "Check updates")).outline().small();
                            let _ = ui.button(t("许可证", "License")).outline().small();
                            let _ = ui.button(t("第三方组件", "Third-party notices")).outline().small();
                        });
                    });
                }
            });
        });

        if scene_id == "settings-notices" {
            overlay_card(ui, &p, None, &mut |ui| {
                let _ = modal_header(ui, &p, t("第三方组件说明", "Third-Party Notices"));
                for item in data.notice_items.iter().take(6) {
                    ui.column()
                        .w_fill()
                        .p(8)
                        .gap(2)
                        .bg(p.surface)
                        .border(p.hairline, p.subtle_stroke)
                        .rounded(p.radius_sm)
                        .children(|ui| {
                            ui.row().w_fill().justify_between().items_center().children(|ui| {
                                text_styled(ui, &item.name, 12.5, true, p.foreground);
                                text_styled(
                                    ui,
                                    &format!("{} · {}", item.version, item.license),
                                    11.0,
                                    false,
                                    p.accent,
                                );
                            });
                            text_truncate(ui, &item.detail, 11.5, false, p.muted);
                        });
                }
            });
        }
    });
}

/// Renders one scene offscreen via CPUI's software renderer (`cpui::Offscreen`) without creating
/// an OS window or stealing foreground focus.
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
    let scene_id = scene.id;
    let preview = data.clone();
    let (w, h, rgb) =
        offscreen::render_rgb(scene.width, scene.height, scale, dark, en, move |ui| {
            if scene_id.starts_with("main-") {
                draw_main_scene(scene_id, &preview, dark, en, ui);
            } else if scene_id.starts_with("editor-") {
                draw_editor_scene(scene_id, &preview, dark, en, ui);
            } else if scene_id.starts_with("settings-") {
                draw_settings_scene(scene_id, &preview, dark, en, ui);
            }
        })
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
}
